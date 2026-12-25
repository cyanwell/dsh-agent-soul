using System;
using System.Collections.Generic;
using System.Drawing;
using System.Linq;
using System.Drawing.Imaging;
using System.Drawing.Drawing2D;
using System.Drawing.Text;
using Map=System.Collections.Generic.Dictionary<string,object>;

namespace DesktopCanvas {
    abstract class Layer:IDisposable {
        internal string Id;
        internal int Z;
        internal long Serial,Expires;
        internal int Generation;
        internal bool Raw;
        internal float Opacity;
        internal Display Screen;
        internal Rectangle Box;
        // Box stays in the host's original observation. Raster, text layout,
        // hit shapes and in-flight strokes never need to be rewritten by a scroll.
        internal Point Travel;
        internal Rectangle Viewport;
        internal string FollowState;
        internal Rectangle Position{get{var box=Box;box.Offset(Travel);return box;}}
        internal Rectangle Painted{get{return FollowState==null?Box:Rectangle.Intersect(Position,Viewport);}}
        internal Point ToBase(Point point){point.Offset(-Travel.X,-Travel.Y);return point;}
        internal void Place(Point travel,Rectangle clip,string state){
            if(Travel==travel&&clip==Viewport&&state==FollowState)return;
            var before=Painted;Travel=travel;Viewport=clip;FollowState=state;
            if(before==Painted&&before.Width<=0)return;
            Owner.Damage(Screen,before);Owner.Damage(Screen,Painted);Owner.Reorder=true;
        }
        internal RectangleF Requested;
        internal Bitmap Raster;
        internal bool Dirty=true;
        internal readonly List<Hit> Buttons=new List<Hit>();
        internal readonly Engine Owner;
        internal abstract string Kind {get;}
        internal virtual bool Busy {get{return false;}}
        internal virtual int PathPoints{get{return 0;}}
        internal virtual object Detail(){return null;}
        internal long Area{get{return (long)Box.Width*Box.Height;}}
        internal long Draws;
        internal Layer(Engine engine,Map packet){
            Owner=engine;Id=packet.Key("id");Serial=++engine.Serial;
            Generation=1;ReadBox(packet,true);
        }
        void ReadBox(Map p,bool first){
            var display=Owner.Displays[p.I("display",first?0:Screen.Id,0,Owner.Displays.Length-1)];
            var units=p.Choice("units",first?"dip":Raw?"px":"dip","dip px");
            var rect=p.Has("rect")?p.Box("rect"):Requested;
            var box=display.Pixels(rect,units=="px");
            var z=p.I("z",first?0:Z,-200,200);
            float opacity=p.F("opacity",first?1:Opacity,.12f,1);
            int ttl=Owner.Dialogue?0:p.I("ttl",first?60000:-1,0,600000);
            V.Need(ttl<=0||ttl>=400,"ttl must be zero or 400..600000");
            Owner.Reserve(Id,(long)box.Width*box.Height);
            if(!first)ValidateBox(box);
            if(!first){
                Owner.Damage(Screen,Painted);
                if(box.Size!=Box.Size)FreeRaster();
            }
            Box=box;Raw=units=="px";Requested=rect;Screen=display;Z=z;Opacity=opacity;
            if(ttl>=0)Expires=ttl==0?long.MaxValue:V.Now+ttl;
            Dirty=true;Owner.Reorder=true;
        }
        internal virtual void ValidateBox(Rectangle box){}
        internal void Move(Map p){
            var old=Box;ReadBox(p,false);
            if(old!=Box)BuildHits();
            Generation++;
        }
        internal virtual void BuildHits(){Buttons.Clear();}
        void FreeRaster(){if(Raster!=null){Raster.Dispose();Raster=null;}}
        internal virtual void Tick(long now){}
        internal abstract void Paint(Graphics g,long now);
        internal void Draw(long now){
            if(!Dirty)return;
            Dirty=false;
            if(Raster==null)Raster=new Bitmap(Box.Width,Box.Height,PixelFormat.Format32bppPArgb);
            using(var g=Graphics.FromImage(Raster)){
                g.PageUnit=GraphicsUnit.Pixel;g.Clear(Color.Transparent);
                g.TextRenderingHint=TextRenderingHint.AntiAliasGridFit;
                g.SmoothingMode=SmoothingMode.AntiAlias;
                g.InterpolationMode=InterpolationMode.HighQualityBicubic;
                g.PixelOffsetMode=PixelOffsetMode.HighQuality;
                g.CompositingQuality=CompositingQuality.HighSpeed;
                Paint(g,now);
            }
            Owner.Damage(Screen,Painted);Draws++;
        }
        internal object Status(){
            return new{id=Id,kind=Kind,display=Screen.Id,box=V.Rect(Position),z=Z,rev=Generation,serial=Serial,
                follow=FollowState,paint=V.Rect(Painted),base_box=V.Rect(Box),
                expires_ms=Expires==long.MaxValue?0:Math.Max(0,Expires-V.Now),retained=Expires==long.MaxValue,busy=Busy,frames=Draws,detail=Detail()};
        }
        public virtual void Dispose(){Buttons.Clear();FreeRaster();}
    }
}
