using System;
using System.Linq;
using System.Drawing;
using System.Drawing.Imaging;
using System.Drawing.Drawing2D;
using System.Windows.Forms;
using System.Collections.Generic;

namespace DesktopCanvas {
    // A hit target has only geometry and a user action. No control or child HWND.
    sealed class Hit {
        internal readonly Widget Item;
        internal readonly Visual View;
        internal readonly Rectangle Bounds;
        internal readonly string Key;
        internal readonly float Radius;
        internal bool Hover,Down;
        internal Layer Parent{get{return (Layer)Item??View;}}
        internal Hit(Widget item,string key,Rectangle box,float radius){
            Item=item;Key=key;Bounds=box;
            Radius=Math.Min(radius,.5f*Math.Min(box.Width,box.Height));
        }
        internal Hit(Visual item,Rectangle box,float radius){
            View=item;Bounds=box;Radius=radius;
        }
        internal bool Contains(Point p){
            if(!Parent.Painted.Contains(p))return false;
            p=Parent.ToBase(p);
            if(!Bounds.Contains(p))return false;
            float dx=Math.Max(0,Math.Abs(p.X+.5f-Bounds.Left-Bounds.Width*.5f)-(Bounds.Width*.5f-Radius));
            float dy=Math.Max(0,Math.Abs(p.Y+.5f-Bounds.Top-Bounds.Height*.5f)-(Bounds.Height*.5f-Radius));
            return dx*dx+dy*dy<=Radius*Radius;
        }
        internal void Set(bool hover,bool down){
            if(hover==Hover&&down==Down)return;
            Hover=hover;Down=down;if(Item!=null)Item.Dirty=true;
        }
    }

    // This is the only visible window for all output on a given monitor. The
    // desktop stays behind the transparent surface and is never its texture.
    sealed class CanvasWindow:NativeWindow,IDisposable {
        readonly Display monitor;
        readonly Engine owner;
        readonly Buffer buffer;
        bool visible,dead,interactive;
        Hit hover,pressed;
        Layer[] order=new Layer[0];
        long frames,pixels,partial;
        internal CanvasWindow(Engine engine,Display screen){
            V.Need(screen.Bounds.Width>0&&screen.Bounds.Height>0&&(long)screen.Bounds.Width*screen.Bounds.Height<=38000000,"display too large");
            owner=engine;monitor=screen;buffer=new Buffer(screen.Bounds.Size);
            var box=screen.Bounds;buffer.Start();
            try{
                CreateHandle(new CreateParams{Caption="Desktop Canvas · 透明画布 "+screen.Id,X=box.Left,Y=box.Top,
                    Width=box.Width,Height=box.Height,Style=unchecked((int)0x80000000),ExStyle=0x00080000|0x08000000|0x80|0x8|0x20});
            }catch{buffer.Dispose();throw;}
        }
        internal object Status(){
            return new{display=monitor.Id,box=V.Rect(monitor.Bounds),objects=order.Length,windows=visible?1:0,
                hit_regions=order.Sum(t=>t.Buttons.Count(b=>t.Painted.IntersectsWith(Shift(b)))),frames=frames,partial_updates=partial,updated_pixels=pixels};
        }
        static Rectangle Shift(Hit b){var r=b.Bounds;r.Offset(b.Parent.Travel);return r;}
        internal void Order(Layer[] layers){
            order=layers;
            if(pressed!=null&&pressed.View!=null&&(!order.Any(o=>o.Buttons.Contains(pressed))||
                !pressed.Parent.Painted.IntersectsWith(Shift(pressed))))ReleaseVisual(true);
            Track();
        }
        Hit At(Point p){
            if(!monitor.Bounds.Contains(p))return null;
            for(int i=order.Length-1;i>=0;i--){
                var layer=order[i];
                if(!layer.Painted.Contains(p))continue;
                for(int j=layer.Buttons.Count-1;j>=0;j--){
                    var hit=layer.Buttons[j];if(hit.Contains(p))return hit;
                }
            }
            return null;
        }
        void SetInput(bool active){
            if(dead||Handle==IntPtr.Zero||interactive==active)return;
            int style=Win.ReadStyle(Handle,-20);
            Win.Style(Handle,-20,active?style&~0x20:style|0x20);
            interactive=(Win.ReadStyle(Handle,-20)&0x20)==0;
            if(interactive!=active)throw new Bad("canvas input mode failed");
        }
        internal void Track(){
            if(dead)return;
            var pos=Cursor.Position;
            if(pressed!=null&&pressed.View!=null){
                if(pressed.Contains(pos)||(Control.MouseButtons&MouseButtons.Left)!=0){SetInput(true);return;}
                ReleaseVisual(true);
            }
            Hit next=order.Any(o=>o.Buttons.Count>0)?At(pos):null;
            if(next!=hover){
                if(hover!=null){
                    hover.Set(false,false);
                    if(hover.View!=null)hover.View.Pointer("leave",pos);
                }
                hover=next;
                if(pressed!=next)pressed=null;
                if(hover!=null){
                    hover.Set(true,false);
                    if(hover.View!=null)hover.View.Pointer("move",pos);
                }
            }
            SetInput(next!=null);
        }
        void ReleaseVisual(bool cancel){
            var target=pressed;
            if(target==null||target.View==null)return;
            pressed=null;
            if(cancel)target.View.Pointer("cancel",Point.Empty);
            if(Win.GetCapture()==Handle)Win.ReleaseCapture();
        }
        Point LocationOf(Message m){
            long v=m.LParam.ToInt64();
            var point=new Point((short)v,(short)(v>>16));
            if(m.Msg!=0x20A)point.Offset(monitor.Bounds.Location);
            return point;
        }
        internal void Present(Rectangle damage){
            if(!visible)damage=monitor.Bounds;
            damage=Rectangle.Intersect(monitor.Bounds,damage);
            if(damage.Width<=0||damage.Height<=0)return;
            damage.Offset(-monitor.Bounds.X,-monitor.Bounds.Y);
            var g=buffer.G;
            g.ResetTransform();g.ResetClip();g.SetClip(damage);
            g.CompositingMode=CompositingMode.SourceCopy;
            using(var empty=new SolidBrush(Color.Transparent))g.FillRectangle(empty,damage);
            g.CompositingMode=CompositingMode.SourceOver;
            foreach(var item in order){
                var rect=item.Position;rect.Offset(-monitor.Bounds.X,-monitor.Bounds.Y);
                var clip=item.Painted;clip.Offset(-monitor.Bounds.X,-monitor.Bounds.Y);
                if(clip.Width<=0||clip.Height<=0||!damage.IntersectsWith(clip)||item.Raster==null)continue;
                g.SetClip(Rectangle.Intersect(clip,damage));
                if(item.Opacity>=.9999f)g.DrawImageUnscaled(item.Raster,rect.X,rect.Y);
                else using(var attrs=new ImageAttributes()){
                    var m=new ColorMatrix();m.Matrix33=item.Opacity;attrs.SetColorMatrix(m);
                    g.DrawImage(item.Raster,rect,0,0,rect.Width,rect.Height,GraphicsUnit.Pixel,attrs);
                }
            }
            g.ResetClip();
            if(visible&&damage.Size!=monitor.Bounds.Size&&buffer.SendRegion(Handle,monitor.Bounds.Location,damage)){
                partial++;pixels+=(long)damage.Width*damage.Height;
            }else{
                buffer.Send(Handle,monitor.Bounds.Location,255);
                pixels+=(long)monitor.Bounds.Width*monitor.Bounds.Height;
            }
            frames++;
            if(!visible){
                Win.SetWindowPos(Handle,new IntPtr(-1),0,0,0,0,0x10|0x40|0x1|0x2|0x200);
                visible=true;
            }
        }
        protected override void WndProc(ref Message m){
            if(m.Msg==0x21){m.Result=new IntPtr(3);return;}
            if(!dead&&order!=null){
                if(m.Msg==0x84){
                    if(pressed!=null&&pressed.View!=null){m.Result=new IntPtr(1);return;}
                    var hit=At(Cursor.Position);
                    m.Result=new IntPtr(hit==null?-1:1);
                    if(hit==null&&interactive)SetInput(false);
                    return;
                }
                if(m.Msg==0x20&&At(Cursor.Position)!=null){Cursor.Current=Cursors.Hand;m.Result=new IntPtr(1);return;}
                if(m.Msg==0x215||m.Msg==0x1F)ReleaseVisual(true);
                if(m.Msg==0x200||m.Msg==0x20A||m.Msg==0x201||m.Msg==0x203||m.Msg==0x202){
                    var p=LocationOf(m);
                    var hit=pressed!=null&&pressed.View!=null?pressed:At(p);
                    if(hit!=null&&hit.View!=null&&(pressed==null||pressed.View!=null)){
                        if(m.Msg==0x200)hit.View.Pointer("move",p);
                        else if(m.Msg==0x20A)hit.View.Pointer("wheel",p,(short)(m.WParam.ToInt64()>>16));
                        else if(m.Msg==0x202){
                            if(pressed==hit){
                                hit.View.Pointer(hit.Contains(p)?"up":"cancel",p);
                                ReleaseVisual(false);
                            }
                        }else{
                            pressed=hit;Win.SetCapture(Handle);hit.View.Pointer("down",p);
                        }
                        return;
                    }
                }
                if(m.Msg==0x201||m.Msg==0x203){
                    Track();pressed=hover;if(pressed!=null)pressed.Set(true,true);return;
                }
                if(m.Msg==0x202){
                    var target=pressed;pressed=null;
                    if(target!=null){
                        var hit=At(Cursor.Position);target.Set(hit==target,false);
                        if(hit==target)owner.Action(target.Item,target.Key);
                    }
                    return;
                }
            }
            base.WndProc(ref m);
        }
        public void Dispose(){
            if(dead)return;dead=true;visible=false;
            ReleaseVisual(false);
            order=new Layer[0];pressed=hover=null;
            if(Handle!=IntPtr.Zero)DestroyHandle();buffer.Dispose();
        }
    }
}

