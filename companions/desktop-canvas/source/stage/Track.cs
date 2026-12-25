using System;
using System.Collections.Generic;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Windows.Automation;
using Element=System.Windows.Automation.AutomationElement;
using Kind=System.Windows.Automation.ControlType;

namespace DesktopCanvas {
    // The default provider requests geometry only. The optional local template
    // is enabled exclusively by the user's controller, never by a draw packet.
    sealed class Track {
        [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point pt);
        [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h,uint flags);
        [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out int pid);
        [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
        [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
        [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h,out Win.BoundsRect rect);
        [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h,ref Point point);
        [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr h);
        [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h,uint cmd);
        [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h,out Win.BoundsRect rect);
        static readonly int Self=System.Diagnostics.Process.GetCurrentProcess().Id;
        internal readonly Point Origin;
        internal volatile Pose Latest;
        internal bool Done;
        readonly Rectangle screen;
        readonly bool local;
        readonly List<Element> clips=new List<Element>();
        IntPtr window;
        int owner,retries,errors;
        uint dpi;
        long next,verify,systemDue,seekDue,fastUntil;
        Element source;
        ScrollPattern scroll;
        Point initialScroll;
        IntPtr scrollWindow;
        Rectangle start,frame;
        Point lastCheck;
        bool occluded,plain;
        Point? found;
        Point clientStart;
        IntPtr child;
        DetailMatch pattern;
        Pose reference;
        internal bool Fast{get{return pattern!=null&&!Done&&V.Now<fastUntil;}}
        internal volatile bool Retired;
#if FIXTURE_KEY
        internal long ReadHere,ReadSystem,ReadLocal,Calls;
        internal object Stats(){return new {Calls,ReadHere,ReadSystem,ReadLocal};}
#endif
        internal Track(Point at,Rectangle bounds,bool pixels){
            Origin=at;screen=bounds;local=pixels;
            Latest=new Pose(Point.Empty,bounds,"finding");
        }
        static int ProcessOf(IntPtr h){int id;GetWindowThreadProcessId(h,out id);return id;}
        static IntPtr Root(Point at){return GetAncestor(WindowFromPoint(at),2);}
#if FIXTURE_KEY
        internal static bool OwnedFixture(Point p){
            int id;return int.TryParse(Environment.GetEnvironmentVariable("CANVAS_MOTION_FIXTURE_PID"),out id)&&id>0&&ProcessOf(Root(p))==id;
        }
#endif
        static Rectangle Client(IntPtr h){
            Win.BoundsRect b;var at=Point.Empty;
            if(!GetClientRect(h,out b)||!ClientToScreen(h,ref at))return Rectangle.Empty;
            return new Rectangle(at.X,at.Y,b.Right,b.Bottom);
        }
        static Element At(Point p){return Element.FromPoint(new System.Windows.Point(p.X,p.Y));}
        static Rectangle Bounds(Element e){
            var b=e.Current.BoundingRectangle;
            if(b.IsEmpty||b.Width<=0||b.Height<=0||Math.Abs(b.X)>1000000||Math.Abs(b.Y)>1000000||
                b.Width>1000000||b.Height>1000000)return Rectangle.Empty;
            return new Rectangle((int)Math.Round(b.X),(int)Math.Round(b.Y),(int)Math.Round(b.Width),(int)Math.Round(b.Height));
        }
        static Element Parent(Element e){return TreeWalker.RawViewWalker.GetParent(e);}
        bool VisibleHere(Point at){
            var hit=Root(at);
            return hit==window||ProcessOf(hit)==Self;
        }
        bool Under(Point at){
            var e=At(at);
            if(e==null)return false;
            if(e.Current.ProcessId==Self)return true;
            for(int i=0;i<12&&e!=null;i++){
                if(Automation.Compare(source,e))return true;
                if(e.Current.ControlType==Kind.Window||e.Current.ControlType==Kind.Document)break;
                e=Parent(e);
            }
            return false;
        }
        void End(string reason){
            Done=true;Latest=new Pose(Latest.Delta,reason=="fixed"?screen:Rectangle.Empty,reason);Release();
        }
        internal void Release(){source=null;scroll=null;clips.Clear();pattern=null;}
        bool SafeRegion(Rectangle area){
            if(Retired||area.Width<16||area.Height<16||ProcessOf(window)!=owner||!IsWindowVisible(window)||IsIconic(window))return false;
            // Do not sample through another app. Ignore only this canvas's transparent HWND.
            int budget=200;
            for(var h=GetWindow(window,3);h!=IntPtr.Zero;h=GetWindow(h,3)){
                if(--budget<0)return false;
                Win.BoundsRect b;
                if(!IsWindowVisible(h)||IsIconic(h)||ProcessOf(h)==Self||!GetWindowRect(h,out b))continue;
                if(Rectangle.FromLTRB(b.Left,b.Top,b.Right,b.Bottom).IntersectsWith(area))return false;
            }
            return !Retired&&Win.Normal();
        }
        static Rectangle Area(Point p,Rectangle clip,int dx=0,int dy=0){
            int x=DetailMatch.RadiusX+dx,y=DetailMatch.RadiusY+dy;
            return Rectangle.Intersect(clip,new Rectangle(p.X-x,p.Y-y,x*2+1,y*2+1));
        }
        internal void Prepare(){
            window=Root(Origin);owner=ProcessOf(window);
            if(window==IntPtr.Zero||owner<=0||owner==Self){End("fixed");return;}
            frame=Client(window);dpi=GetDpiForWindow(window);
            if(!frame.Contains(Origin)){End("fixed");return;}
            child=WindowFromPoint(Origin);
            var panel=Client(child);
            if(!panel.Contains(Origin)){child=window;panel=frame;}
            clientStart=frame.Location;
            if(!local)return;
#if FIXTURE_KEY
            int allowed;
            if(!int.TryParse(Environment.GetEnvironmentVariable("CANVAS_MOTION_FIXTURE_PID"),out allowed)||allowed!=owner)return;
#endif
            try{
                var area=Area(Origin,Rectangle.Intersect(screen,Rectangle.Intersect(frame,panel)));
                if(SafeRegion(area))pattern=DetailMatch.Learn(Origin,area);
                if(pattern!=null)found=Origin;
            }catch{pattern=null;}
        }
        static int Distance(int extent,double percent,double view){
            if(percent<0||view>=100)return 0;
            if(view<.001||percent>100)throw new InvalidOperationException();
            return checked((int)Math.Round(extent*(100/view-1)*percent/100));
        }
        static Point Offset(ScrollPattern provider,Rectangle area){
            var current=provider.Current;
            return new Point(Distance(area.Width,current.HorizontalScrollPercent,current.HorizontalViewSize),
                Distance(area.Height,current.VerticalScrollPercent,current.VerticalViewSize));
        }
        Rectangle ScrollArea(Element e){
            var rect=Bounds(e);
            if(scrollWindow!=IntPtr.Zero&&GetAncestor(scrollWindow,2)==window)
                rect=Rectangle.Intersect(rect,Client(scrollWindow));
            return rect;
        }
        bool Resolve(){
            var e=At(Origin);
            if(e==null||e.Current.ProcessId==Self)return false;
            var kind=e.Current.ControlType;
            var rect=Bounds(e);
            if(rect.Width<1||rect.Height<1||!rect.Contains(Origin))return false;
            // A provider can return its outer Pane during initialisation.
            if(kind==Kind.Window||kind==Kind.ScrollBar)return false;
            if(kind==Kind.Document||kind==Kind.Pane||kind==Kind.Custom||kind==Kind.List||kind==Kind.Tree||kind==Kind.Group||kind==Kind.DataGrid){
                if(retries==0&&(kind==Kind.Pane||kind==Kind.Document))return false;
                object handle;
                if(e.TryGetCurrentPattern(ScrollPattern.Pattern,out handle)){
                    var candidate=(ScrollPattern)handle;
                    if(candidate.Current.VerticallyScrollable||candidate.Current.HorizontallyScrollable){
                        scrollWindow=new IntPtr(e.Current.NativeWindowHandle);
                        rect=ScrollArea(e);
                        if(!rect.Contains(Origin))return false;
                        initialScroll=Offset(candidate,rect);
                        scroll=candidate;
                    }
                }
                if(scroll==null&&(kind==Kind.Pane||kind==Kind.Document||kind==Kind.Custom&&rect.Size==frame.Size))
                    return false;
            }
            var parent=Parent(e);
            clips.Clear();
            for(int depth=0;parent!=null&&depth<18;depth++){
                var type=parent.Current.ControlType;
                if(type==Kind.Window)break;
                if(type==Kind.Document||type==Kind.List||type==Kind.Tree||type==Kind.DataGrid||
                    (bool)parent.GetCurrentPropertyValue(Element.IsScrollPatternAvailableProperty)){
                    var viewport=Bounds(parent);
                    if(viewport.Contains(Origin))clips.Add(parent);
                }
                if(type==Kind.Document)break;
                parent=Parent(parent);
            }
            start=rect;source=e;return true;
        }
        void Read(){
            if(window==IntPtr.Zero){Prepare();if(Done)return;}
            if(ProcessOf(window)!=owner){End("lost");return;}
            if(!IsWindowVisible(window)||IsIconic(window)||GetDpiForWindow(window)!=dpi){
                Latest=new Pose(Latest.Delta,Rectangle.Empty,"hidden");next=V.Now+95;return;
            }
            if(source==null&&!plain){
                if(!VisibleHere(Origin)){
                    Latest=new Pose(Point.Empty,Rectangle.Empty,"hidden");
                    if(++retries>=5)End("lost");else next=V.Now+70;
                    return;
                }
                if(!Resolve()){
                    if(++retries<5){next=V.Now+70;return;}
                    plain=true;
                }
            }
            var now=Client(window);
            var clip=Rectangle.Intersect(now,screen);
            if(plain){
                if(GetAncestor(child,2)!=window){End("lost");return;}
                clip=Rectangle.Intersect(clip,Client(child));
                var travel=new Point(now.X-frame.X,now.Y-frame.Y);
                var at=new Point(Origin.X+travel.X,Origin.Y+travel.Y);
                var visible=clip.Contains(at)&&VisibleHere(at);
                reference=new Pose(travel,visible?clip:Rectangle.Empty,visible?"window":"hidden");
                if(pattern==null)next=V.Now+95;
            }else if(reference==null||V.Now>=systemDue||clientStart!=now.Location){
#if FIXTURE_KEY
                long a=V.Now;
#endif
                reference=ReadElement(clip);
#if FIXTURE_KEY
                ReadSystem+=V.Now-a;
#endif
                systemDue=V.Now+(pattern==null?0:72);
            }
            if(Retired)return;
            if(pattern==null){Latest=reference;return;}
            if(found.HasValue&&clientStart!=now.Location)
                found=new Point(found.Value.X+now.X-clientStart.X,found.Value.Y+now.Y-clientStart.Y);
            clientStart=now.Location;
#if FIXTURE_KEY
            long b=V.Now;
#endif
            Compare(reference);
#if FIXTURE_KEY
            ReadLocal+=V.Now-b;
#endif
        }
        Pose ReadElement(Rectangle clip){
            foreach(var ancestor in clips){
                var r=Bounds(ancestor);
                clip=Rectangle.Intersect(clip,r);
            }
            var box=scroll==null?Bounds(source):ScrollArea(source);
            if(box.Width<=0||box.Height<=0){
                return new Pose(Latest.Delta,Rectangle.Empty,"hidden");
            }
            var shift=new Point(box.Left-start.Left,box.Top-start.Top);
            if(scroll!=null){
                var distance=Offset(scroll,box);
                shift.Offset(initialScroll.X-distance.X,initialScroll.Y-distance.Y);
                clip=Rectangle.Intersect(clip,box);
            }
            var at=new Point(Origin.X+shift.X,Origin.Y+shift.Y);
            bool hidden=!clip.Contains(at)||!box.Contains(at)||source.Current.IsOffscreen||!VisibleHere(at);
            if(scroll==null&&pattern==null&&!hidden&&(lastCheck!=at||V.Now>=verify)){
                // A sticky header can cover an item while its own rectangle
                // and IsOffscreen still say that it is in view.
                occluded=!Under(at);
                lastCheck=at;verify=V.Now+(occluded?100:315);
            }
            hidden|=occluded;
            return hidden?new Pose(shift,Rectangle.Empty,"hidden"):new Pose(shift,clip,scroll==null?"element":"scroll");
        }
        void Compare(Pose geometry){
            var clip=geometry.Clip;
            var nominal=new Point(Origin.X+geometry.Delta.X,Origin.Y+geometry.Delta.Y);
            if(clip.Width<=0||clip.Height<=0){
                Latest=geometry;found=null;return;
            }
            var p=found??nominal;
            // Reuse a single read for stationary and small-motion cases. A full
            // search is reserved for large jumps or a currently lost target.
            var small=Area(p,clip,25,42);
            if(!SafeRegion(small)){
                Latest=new Pose(Latest.Delta,Rectangle.Empty,"hidden");next=V.Now+75;return;
            }
            Point? hit=pattern.Find(p,small,true);
            if(!hit.HasValue&&V.Now>=seekDue){
                // Check the provider's current point for large page jumps, then
                // search a bounded neighbourhood for movement it has not reported.
                if(p!=nominal&&clip.Contains(nominal)){
                    var fallback=Area(nominal,clip);
                    if(SafeRegion(fallback))hit=pattern.Find(nominal,fallback,false);
                }
                var original=new Point(Origin.X+clientStart.X-frame.X,Origin.Y+clientStart.Y-frame.Y);
                if(!hit.HasValue&&p!=original&&nominal!=original&&clip.Contains(original)){
                    var fallback=Area(original,clip);
                    if(SafeRegion(fallback))hit=pattern.Find(original,fallback,false);
                }
                if(!hit.HasValue){
                    var area=Area(p,clip,228,315);
                    if(SafeRegion(area))hit=pattern.Find(p,area,true);
                }
                seekDue=V.Now+(hit.HasValue?0:75);
            }
            if(!hit.HasValue||!clip.Contains(hit.Value)||!VisibleHere(hit.Value)){
                Latest=new Pose(Latest.Delta,Rectangle.Empty,"unmatched");next=V.Now+42;return;
            }
            if(hit.Value!=p)fastUntil=V.Now+170;
            else if(!Fast)next=V.Now+40;
            found=hit.Value;
            var shift=new Point(hit.Value.X-Origin.X,hit.Value.Y-Origin.Y);
            Latest=new Pose(shift,clip,"local");
        }
        internal void Tick(){
            if(Done||V.Now<next)return;
#if FIXTURE_KEY
            long first=V.Now;Calls++;
#endif
            try{Read();errors=0;}
            catch(ElementNotAvailableException){if(source!=null)End("lost");else Retry();}
            catch(Exception){Retry();}
#if FIXTURE_KEY
            finally{ReadHere+=V.Now-first;}
#endif
        }
        void Retry(){
            if(++errors>=5){
                if(source==null&&!plain&&window!=IntPtr.Zero){plain=true;errors=0;}
                else End("lost");
            }
            else{next=V.Now+90;if(source!=null)Latest=new Pose(Latest.Delta,Rectangle.Empty,"hidden");}
        }
    }
}
