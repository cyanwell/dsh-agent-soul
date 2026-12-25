using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows.Forms;
using System.Drawing;
using System.Threading;
using System.Text;
using Map=System.Collections.Generic.Dictionary<string,object>;

namespace DesktopCanvas {
    sealed class Engine:IDisposable {
        internal readonly Dictionary<string,Layer> Items=new Dictionary<string,Layer>();
        readonly Dictionary<int,CanvasWindow> boards=new Dictionary<int,CanvasWindow>();
        readonly Dictionary<int,Rectangle> changes=new Dictionary<int,Rectangle>();
        internal readonly Motion Motion=new Motion();
        internal bool Reorder;
        internal bool HasActions{get{return Items.Values.Any(layer=>layer.Buttons.Count>0);}}
        internal void Damage(Display display,Rectangle box){
            if(box.Width<=0||box.Height<=0)return;
            Rectangle old;
            changes[display.Id]=changes.TryGetValue(display.Id,out old)?Rectangle.Union(old,box):box;
        }
        internal long Serial;
        internal Display[] Displays;
        internal Library Lib;
        internal Book Glyphs;
        readonly Action<object> eventOut;
        readonly EscapeKey escape;
        readonly List<string> retire=new List<string>();
        long nextDesktopCheck;
        bool disposed;
        internal bool Paused{get;private set;}
        internal bool Dialogue{get;private set;}
        long epoch=0;
        internal long Epoch{get{return epoch;}}
        internal int PointCount{get{return Items.Values.Sum(t=>t.PathPoints);}}
#if OFFLINE
        internal Engine(Display space,Action<object> emit){
            eventOut=emit;Displays=new[]{space};Lib=new Library();Lib.Load();Glyphs=new Book();
        }
#endif
        internal Engine(Action<object> emit,bool localPalette=false){
            eventOut=emit;Displays=Display.Read();Lib=new Library();Lib.Load();Glyphs=new Book();
            // The standalone pointer trial has its own visible Clear/Close controls
            // and two independent shortcuts. The dialogue entry always owns Erase.
            if(!localPalette)escape=new EscapeKey(()=>Pause("user"));
        }
        internal void Reserve(string id,long size){
            V.Need(Items.Count<56||Items.ContainsKey(id),"limit of 56 visible objects");
            long total=Items.Values.Where(k=>k.Id!=id).Sum(t=>t.Area)+size;
            V.Need(total<=23500000,"visible pixel budget exceeded");
        }
        internal void Signal(object packet){if(!disposed)eventOut(packet);}
        internal void Action(Widget item,string key){
            Layer active;
            if(!Items.TryGetValue(item.Id,out active)||item!=active||Paused)return;
            item.LocalAction(key);
            Signal(new{ev="action",id=item.Id,action=key,rev=item.Generation,serial=item.Serial,epoch=epoch});
            if(!Dialogue&&key=="dismiss")retire.Add(item.Id);
            if(!Dialogue&&key=="dismiss_all")retire.Add("*");
        }
        internal void Pause(string why){
            Clear();Paused=true;Signal(new{ev="paused",reason=why,epoch=epoch});
        }
        internal void Clear(){
            Motion.Clear();
            foreach(var board in boards.Values)board.Dispose();boards.Clear();changes.Clear();Reorder=false;
            foreach(var layer in Items.Values)layer.Dispose();Items.Clear();retire.Clear();if(escape!=null&&!Dialogue)escape.Disable();Lib.Forget();
        }
        void Drop(string id){
            Motion.Drop(id);
            var layer=Items[id];Damage(layer.Screen,layer.Painted);Items.Remove(id);layer.Dispose();Reorder=true;
            if(Items.Count==0&&escape!=null&&!Dialogue)escape.Disable();
        }
        void SyncOrder(){
#if !OFFLINE
            if(Reorder){
                Reorder=false;
                foreach(var id in boards.Keys.ToArray()){
                    if(!Items.Values.Any(t=>t.Screen.Id==id)){
                        boards[id].Dispose();boards.Remove(id);changes.Remove(id);
                    }
                }
                foreach(var group in Items.Values.GroupBy(t=>t.Screen.Id)){
                    CanvasWindow board;
                    if(!boards.TryGetValue(group.Key,out board)){
                        board=new CanvasWindow(this,Displays[group.Key]);boards.Add(group.Key,board);
                    }
                    board.Order(group.OrderBy(t=>t.Z).ThenBy(t=>t.Serial).ToArray());
                }
            }
            foreach(var kv in changes){
                CanvasWindow board;
                if(boards.TryGetValue(kv.Key,out board))board.Present(kv.Value);
            }
            changes.Clear();
#else
            Reorder=false;changes.Clear();
#endif
        }
        void SyncOrPause(){
            try{SyncOrder();}
            catch(Exception e){Pause("render");Signal(new{ev="error",error=e is Bad?e.Message:"canvas update failed"});}
        }
        internal void Frame(){
            long now=V.Now;
            Retire();
            if(Items.Count==0){SyncOrPause();return;}
            if(now>=nextDesktopCheck){
                nextDesktopCheck=now+400;
                if(!Win.Normal()){Pause("desktop");return;}
            }
            Motion.Present(Items);
            if(!Reorder)foreach(var board in boards.Values)board.Track();
            foreach(var layer in Items.Values.ToArray()){
                if(now>=layer.Expires){
                    Drop(layer.Id);Signal(new{ev="expired",id=layer.Id,serial=layer.Serial});continue;
                }
                try{layer.Tick(now);layer.Draw(now);}
                catch(Exception e){
                    Drop(layer.Id);Signal(new{ev="error",id=layer.Id,error=e is Bad?e.Message:"paint failed"});
                }
            }
            SyncOrPause();
        }
        void Retire(){
            foreach(var id in retire.ToArray()){
                if(id=="*"){Clear();break;}
                if(Items.ContainsKey(id))Drop(id);
            }
            retire.Clear();
        }
        internal object Info(){
            return new{version="desktop-canvas/3",surface="single transparent canvas per display",desktop_ready=Win.Normal(),displays=Displays.Select(s=>s.Status()).ToArray(),
                units="dip or px, relative to display top left; rect = [x,y,width,height]",library=Lib.Catalog(),hanzi=Glyphs.Count,
                pens=new[]{"gel","brush","marker","highlight"},panic="Ctrl+Alt+Backspace",paused=Paused,page_follow=true};
        }
        internal object State(){
            return new{count=Items.Count,canvases=boards.Values.Select(b=>b.Status()).ToArray(),paused=Paused,dialogue=Dialogue,epoch=epoch,escape_registered=escape!=null&&escape.Active,
                pixels=Items.Values.Sum(t=>t.Area),busy=Items.Values.Any(t=>t.Busy),objects=Items.Values.Select(v=>v.Status()).ToArray()};
        }
        internal void Install(Layer layer){
            try{
                int buttons=Items.Values.OfType<Widget>().Sum(t=>t.Template.Parts.Count(p=>p.Str("type")=="button"));
                if(layer is Widget){
                    var t=(Widget)layer;
                    buttons+=t.Template.Parts.Count(p=>p.Str("type")=="button");
                }
                V.Need(buttons<=80,"too many interactive controls");
#if OFFLINE
                Items.Add(layer.Id,layer);
#else
                V.Need(Win.Normal(),"desktop unavailable; unlock or return to the interactive Windows desktop");
                if(escape!=null){
                    escape.Enable();V.Need(escape.Active,"Ctrl+Alt+Backspace is in use; clear the other canvas or close the conflicting shortcut");
                }
                layer.Draw(V.Now);Items.Add(layer.Id,layer);Reorder=true;SyncOrder();
#endif
            }catch{
                if(Items.ContainsKey(layer.Id)){Drop(layer.Id);SyncOrPause();}
                else layer.Dispose();
                if(Items.Count==0&&escape!=null&&!Dialogue)escape.Disable();
                throw;
            }
        }
        void Reload(){
            var next=new Library();
            try{
                V.Need(Lib.Dynamic.Count==0&&Lib.TempModules.Count==0,"clear temporary resources before reload");
                next.Load();
                foreach(var t in Items.Values.OfType<Widget>())t.Check(next);
            }catch{next.Dispose();throw;}
            var old=Lib;Lib=next;old.Dispose();
            foreach(var t in Items.Values)t.Dirty=true;
        }
        internal object Dispatch(Map p){
            if(retire.Count!=0){Retire();SyncOrPause();}
            const string common="n op id if_rev ";
            string op=p.Key("op");
            if(op=="info"){p.Known("n op");return Info();}
            if(op=="state"){p.Known("n op");Frame();return State();}
#if FIXTURE_KEY
            if(op=="motion_metrics")return Motion.Metrics();
#endif
            if(op=="clear"){p.Known("n op");Clear();return State();}
#if !OFFLINE
            // Reserve the eraser while thinking, even before the first pixel. A
            // hotkey pauses the writer atomically. The controller grants a fresh
            // drawing epoch for a new input or a user-authorized page clear.
            if(op=="dialogue"){
                p.Known("n op enabled");
                if(p.B("enabled")){
                    V.Need(Win.Normal(),"desktop unavailable");
                    escape.Enable();
                    V.Need(escape.Active,"Ctrl+Alt+Backspace is in use");
                    Dialogue=true;
                }else{Dialogue=false;Clear();Paused=false;epoch++;}
                return State();
            }
            if(op=="follow"||op=="follow_prepare"||op=="follow_freeze"){
                V.Need(Dialogue&&!Paused&&epoch==p.I("epoch",-1,0,16000000),"stale page");
                if(op=="follow_prepare")return Motion.Prepare(this,p);
                if(op=="follow_freeze"){
                    p.Known("n op epoch");Motion.Freeze(Items);SyncOrPause();return State();
                }
                return Motion.Attach(this,p);
            }
            if(op=="follow_mode"){
                p.Known("n op mode");
                Motion.Configure(p.Choice("mode","system","system fixed local"),Items);
                SyncOrPause();return new{mode=Motion.Mode};
            }
            if(op=="submit"){
                p.Known("n op");V.Need(Dialogue&&Win.Normal(),"dialogue unavailable");
                var current=Display.Read();
                Clear();Displays=current;Paused=false;epoch++;
                return State();
            }
#endif
            V.Need(!Dialogue||op!="resume","use submit in dialogue mode");
            if(op=="resume"){p.Known("n op");V.Need(Win.Normal(),"desktop unavailable; unlock or return to the interactive Windows desktop");Paused=false;Displays=Display.Read();return State();}
            V.Need(!Paused,"canvas paused; explicit resume required");
            if(op=="reload"){p.Known("n op");Reload();return Lib.Catalog();}
            string id=p.Key("id");
            if(op=="asset"){
                p.Known("n op id png");byte[] bytes=Convert.FromBase64String(p.Str("png",null,3200000));
                Lib.AddImage(id,bytes,true);var loaded=Lib.Images[id].Value;return new{image=id,width=loaded.Width,height=loaded.Height};
            }
            if(op=="release"){
                p.Known("n op id");V.Need(!Items.Values.OfType<Widget>().Any(t=>t.Uses(id)),"image still used");
                Lib.RemoveImage(id);return new{released=id};
            }
            if(op=="define"){
                p.Known("n op id spec");Lib.Define(id,p.Sub("spec"));return Lib.Modules[id].Meta();
            }
            if(op=="visual"){
                p.Known("n op id display units rect z ttl opacity png");
                V.Need(!Items.ContainsKey(id)&&Items.Values.OfType<Visual>().Count()<2,"limit of two live visuals");
                var tile=new Visual(this,p);Install(tile);return tile.Status();
            }
            if(op=="reflow"){
                // Repaint one reader in place. Validate and draw the new widget before
                // touching the live one. No empty frame and no growing module registry.
                p.Known("n op id display units rect z ttl opacity module values skin spec");
                Layer prior;
                V.Need(Items.TryGetValue(id,out prior),"reader missing");
                var previous=prior as Widget;
                V.Need(previous!=null&&previous.Article!=null&&previous.FollowState==null,
                       "only a stationary rich reader can reflow");
                var name=previous.Template.Name;
                V.Need(name==p.Key("module")&&Lib.TempModules.Contains(name),"wrong reader template");
                var next=new Widget(this,p,new Definition(name,p.Sub("spec")));
                try{
                    V.Need(next.Article!=null&&next.Template.Paged.Str("text")=="$body","replacement must be a reader");
                    int buttons=Items.Values.OfType<Widget>().Where(w=>w.Id!=id).Concat(new[]{next})
                        .Sum(t=>t.Template.Parts.Count(part=>part.Str("type")=="button"));
                    V.Need(buttons<=80,"too many interactive controls");
                    next.Generation=previous.Generation+1;
                    next.Draw(V.Now);
                }catch{next.Dispose();throw;}
                Damage(previous.Screen,previous.Painted);
                Items[id]=next;previous.Dispose();Reorder=true;
                SyncOrPause();return next.Status();
            }
            if(op=="ui"||op=="ink"){
                V.Need(!Items.ContainsKey(id),"id already live; use patch/move or remove first");
                p.Known("n op id display units rect z ttl opacity "+(op=="ui"?"module values skin":"canvas"));
                Layer fresh=op=="ui"?(Layer)new Widget(this,p):new Ink(this,p);Install(fresh);return fresh.Status();
            }
            Layer layer;
            V.Need(Items.TryGetValue(id,out layer),"object does not exist or expired");
            if(p.Has("if_rev"))V.Need(layer.Generation==p.I("if_rev",0,1,9999999),"stale object revision");
            var view=layer as Widget;var ink=layer as Ink;
            if(op=="visual_frame"||op=="visual_stop"){
                p.Known(common+"epoch serial"+(op=="visual_frame"?" index png":""));
                var tile=layer as Visual;
                V.Need(tile!=null&&epoch==p.I("epoch",-1,0,int.MaxValue)&&tile.Serial==p.I("serial",-1,0,int.MaxValue),"stale visual owner");
                if(op=="visual_frame")tile.Replace(p,p.I("index",-1,2,int.MaxValue));
                else tile.Freeze();
                return new{id=id,serial=tile.Serial};
            }
            switch(op){
                case "remove":p.Known(common);Drop(id);SyncOrPause();return new{removed=id};
                case "move":p.Known(common+"rect display units z opacity ttl");layer.Move(p);break;
                case "patch":p.Known(common+"skin values for_ms");V.Need(view!=null,"ui target required");view.Edit(p);break;
                case "append":p.Known(common+"slot text cps");V.Need(view!=null,"ui target required");view.Append(p);break;
                case "stroke":p.Known(common+"path phase points width brush color smooth ms delay_ms");V.Need(ink!=null,"ink target required");ink.AddPoints(p);break;
                case "write":p.Known(common+"path text x y width color brush size lean cps tracking max_width delay_ms");V.Need(ink!=null,"ink target required");ink.Write(p);break;
                case "undo":p.Known(common+"path");V.Need(ink!=null,"ink target required");ink.Remove(p);break;
                default:throw new Bad("unknown operation "+op);
            }
            return new{id=id,rev=layer.Generation,serial=layer.Serial,busy=layer.Busy};
        }
        public void Dispose(){
            if(disposed)return;disposed=true;Clear();Lib.Dispose();Glyphs.Dispose();if(escape!=null)escape.Dispose();
        }
    }

    sealed class StageContext:ApplicationContext {
        readonly Control ui=new Control();
        readonly System.Windows.Forms.Timer timer=new System.Windows.Forms.Timer{Interval=15};
        readonly Channel pipe;
        readonly Engine engine;
        volatile bool closed;
        int previous;
        internal StageContext(){
            var h=ui.Handle;
            pipe=new Channel(s=>{if(!closed)ui.Invoke((MethodInvoker)(()=>Receive(s)));},()=>{
                try{if(!closed)ui.BeginInvoke((MethodInvoker)Stop);}catch(InvalidOperationException){}
            });
            engine=new Engine(pipe.Emit);
            Microsoft.Win32.SystemEvents.DisplaySettingsChanged+=Displays;
            Microsoft.Win32.SystemEvents.SessionSwitch+=Session;
            timer.Tick+=(s,e)=>{if(!closed){engine.Frame();PlanNextFrame();}};
            pipe.Start();
        }
        void PlanNextFrame(){
            if(engine.Items.Count==0){timer.Stop();return;}
            int next=engine.HasActions||engine.Motion.Active?10:engine.Items.Values.Any(t=>t.Dirty || t.Busy)?15:55;
            if(timer.Interval!=next)timer.Interval=next;
            if(!timer.Enabled)timer.Start();
        }
        void Displays(object s,EventArgs e){
            try{if(!closed)ui.BeginInvoke((MethodInvoker)(()=>{if(closed)return;
                var current=Display.Read();
                if(engine.Dialogue){
                    if(V.Json().Serialize(engine.Displays.Select(d=>d.Status()).ToArray())==V.Json().Serialize(current.Select(d=>d.Status()).ToArray()))return;
                    engine.Pause("display");
                }else engine.Clear();
                engine.Displays=current;engine.Signal(new{ev="display_changed"});
            }));}catch(InvalidOperationException){}
        }
        void Session(object s,Microsoft.Win32.SessionSwitchEventArgs e){
            if(e.Reason!=Microsoft.Win32.SessionSwitchReason.SessionLock&&e.Reason!=Microsoft.Win32.SessionSwitchReason.RemoteDisconnect)return;
            try{if(!closed)ui.BeginInvoke((MethodInvoker)(()=>{if(!closed)engine.Pause("session");}));}catch(InvalidOperationException){}
        }
        void Receive(string line){
            if(closed)return;
            int n=0;
            try{
                var p=V.Load(line);n=p.I("n",0,1,16000000);V.Need(n>previous,"n must increase per connection");previous=n;
                if(p.Str("op")=="quit"){pipe.Emit(new{n=n,ok=true,data=new{closed=true}});ui.BeginInvoke((MethodInvoker)Stop);return;}
                object data=engine.Dispatch(p);
                PlanNextFrame();
                pipe.Emit(new{n=n,ok=true,data=data});
            }catch(Exception e){pipe.Emit(new{n=n,ok=false,error=e is Bad?e.Message:"bad request: "+e.GetType().Name});}
        }
        void Stop(){
            if(closed)return;closed=true;
            Microsoft.Win32.SystemEvents.DisplaySettingsChanged-=Displays;
            Microsoft.Win32.SystemEvents.SessionSwitch-=Session;
            timer.Stop();timer.Dispose();engine.Dispose();pipe.Dispose();ui.Dispose();ExitThread();
        }
    }
    static class Program {
        [STAThread] static int Main(string[] args){
            Win.SetProcessDpiAwarenessContext(new IntPtr(-4));
            Application.EnableVisualStyles();Application.SetCompatibleTextRenderingDefault(false);
#if !OFFLINE
            if(args.Length==1&&args[0]=="--follow-trial"){
                if(!Win.Normal())return 3;
                using(var palette=new FollowTrial())Application.Run(palette);
                return 0;
            }
#endif
            if(args.Length!=1 || args[0]!="--stdio" || !Console.IsInputRedirected || !Console.IsOutputRedirected){
                MessageBox.Show("这是由桌面宿主调用的透明画层。请双击上一级的「DesktopCanvas」。","Desktop Canvas");return 2;
            }
            try{Application.Run(new StageContext());return 0;}
            catch(Exception e){
                try{using(var w=new System.IO.StreamWriter(Console.OpenStandardOutput(),new UTF8Encoding(false))){
                    w.WriteLine(V.Json().Serialize(new{n=0,ok=false,error=e is Bad?e.Message:"startup: "+e.GetType().Name}));
                }}catch{}
                return 1;
            }
        }
    }
}
