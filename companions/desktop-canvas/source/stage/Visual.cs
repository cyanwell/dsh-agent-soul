using System;
using System.IO;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using Map=System.Collections.Generic.Dictionary<string,object>;

namespace DesktopCanvas {
    // A visual owns a single replaceable image. No browser handle or script crosses this boundary.
    sealed class Visual:Layer {
        Bitmap image;
        bool interactive=true;
        int sequence;
        internal override string Kind{get{return "visual";}}
        internal Visual(Engine owner,Map p):base(owner,p){
            Replace(p,1);BuildHits();
        }
        internal override void BuildHits(){
            Buttons.Clear();
            if(interactive)Buttons.Add(new Hit(this,Box,Radius));
            Owner.Reorder=true;
        }
        internal void Freeze(){
            interactive=false;
            BuildHits();
        }
        float Radius{get{return Math.Min(Math.Min(Box.Width,Box.Height)/4f,12f*Box.Width/Requested.Width);}}
        internal override object Detail(){return new{interactive=interactive,sequence=sequence,width=image.Width,height=image.Height};}
        static int Number(byte[] b,int i){return b[i]*16777216+b[i+1]*65536+b[i+2]*256+b[i+3];}
        internal void Replace(Map p,int index){
            V.Need(interactive && index>sequence,"inactive or stale visual");
            var bytes=Convert.FromBase64String(p.Str("png",null,3000000));
            V.Need(bytes.Length>32&&bytes[0]==137&&Number(bytes,1)==0x504e470d&&Number(bytes,12)==0x49484452,"invalid visual PNG");
            int w=Number(bytes,16),h=Number(bytes,20);
            V.Need(w>=1&&w<=3200&&h>=1&&h<=2200&&(long)w*h<=2400000,"invalid visual dimensions");
            V.Need(image==null||(image.Width==w&&image.Height==h),"visual dimensions changed");
            using(var stream=new MemoryStream(bytes,false))
            using(var src=Image.FromStream(stream,false,true)){
                V.Need(src.RawFormat.Guid==ImageFormat.Png.Guid&&src.Width==w&&src.Height==h,"visual requires PNG");
                var next=new Bitmap(w,h,PixelFormat.Format32bppPArgb);
                try{using(var g=Graphics.FromImage(next))g.DrawImageUnscaled(src,0,0);}
                catch{next.Dispose();throw;}
                if(image!=null)image.Dispose();
                image=next;sequence=index;Dirty=true;
            }
        }
        internal void Pointer(string kind,Point screen,int delta=0){
            if(!interactive||Owner.Paused)return;
            Layer current;
            if(!Owner.Items.TryGetValue(Id,out current)||current!=this)return;
            screen=ToBase(screen);
            var x=Math.Min(1,Math.Max(0,(screen.X+.5-Box.Left)/Box.Width));
            var y=Math.Min(1,Math.Max(0,(screen.Y+.5-Box.Top)/Box.Height));
            Owner.Signal(new{ev="pointer",epoch=Owner.Epoch,id=Id,serial=Serial,kind=kind,x=x,y=y,delta=delta});
        }
        internal override void Paint(Graphics g,long now){
            float r=Radius*2;
            using(var path=new GraphicsPath()){
                path.AddArc(0,0,r,r,180,90);path.AddArc(Box.Width-r,0,r,r,270,90);
                path.AddArc(Box.Width-r,Box.Height-r,r,r,0,90);path.AddArc(0,Box.Height-r,r,r,90,90);
                path.CloseFigure();g.SetClip(path);
            }
            if(image.Width==Box.Width&&image.Height==Box.Height)g.DrawImageUnscaled(image,0,0);
            else using(var attr=new ImageAttributes()){
                attr.SetWrapMode(WrapMode.TileFlipXY);
                g.DrawImage(image,new Rectangle(0,0,Box.Width,Box.Height),0,0,image.Width,image.Height,GraphicsUnit.Pixel,attr);
            }
        }
        public override void Dispose(){
            interactive=false;
            if(image!=null){image.Dispose();image=null;}
            base.Dispose();
        }
    }
}
