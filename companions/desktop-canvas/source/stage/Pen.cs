using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Linq;

namespace DesktopCanvas {
    internal struct Sample {
        internal float X,Y,P;
        internal long T;
        internal Sample(float x,float y,float pressure,long time){X=x;Y=y;P=pressure;T=time;}
        internal PointF Point {get{return new PointF(X,Y);}}
        internal static float Distance(Sample a,Sample b){float x=b.X-a.X,y=b.Y-a.Y;return (float)Math.Sqrt(x*x+y*y);}
        internal static Sample Between(Sample a,Sample b,float k){
            return new Sample(a.X+(b.X-a.X)*k,a.Y+(b.Y-a.Y)*k,a.P+(b.P-a.P)*k,a.T+(long)((b.T-a.T)*k));
        }
    }
    // Time-parametrized variable pressure strokes. The center line is smoothed
    // first, then the two sides of the nib are offset from its local tangent.
    sealed class Stroke:IDisposable {
        internal readonly List<Sample> Raw=new List<Sample>();
        internal readonly float Width;
        internal readonly Color Tone;
        internal readonly string Brush;
        internal readonly float Smooth;
        internal bool Open;
        internal string Literal;
        internal float Em;
        internal long Begin{get{return Raw[0].T;}}
        internal long End{get{return Raw[Raw.Count-1].T;}}
        List<Sample> curve;
        GraphicsPath finalShape;
        internal Stroke(float width,Color color,string brush,float bend){
            Width=width;Tone=brush=="highlight"?Color.FromArgb(Math.Min((int)color.A,98),color):color;
            Brush=brush;Smooth=bend;
        }
        internal void Invalidate(){
            curve=null;if(finalShape!=null)finalShape.Dispose();finalShape=null;
        }
        static float Interpolate(float a,float b,float c,float d,float k,float smooth){
            float smoothPos=.5f*(2*b+(c-a)*k+(2*a-5*b+4*c-d)*k*k+(-a+3*b-3*c+d)*k*k*k);
            return (b+(c-b)*k)*(1-smooth)+smoothPos*smooth;
        }
        void Generate(){
            curve=new List<Sample>(Raw.Count*3);curve.Add(Raw[0]);
            for(int i=1;i<Raw.Count;i++){
                Sample a=Raw[Math.Max(0,i-2)],b=Raw[i-1],c=Raw[i],d=Raw[Math.Min(Raw.Count-1,i+1)];
                int steps=Math.Min(14,Math.Max(1,(int)Math.Ceiling(Sample.Distance(b,c)/3.0)));
                for(int j=1;j<=steps;j++){
                    float f=(float)j/steps;
                    Sample u=Sample.Between(b,c,f);
                    u.X=Interpolate(a.X,b.X,c.X,d.X,f,Smooth);u.Y=Interpolate(a.Y,b.Y,c.Y,d.Y,f,Smooth);
                    if(Sample.Distance(curve[curve.Count-1],u)>.032f)curve.Add(u);
                }
            }
        }
        float Radius(Sample p,float phase,float nx,float ny){
            float pressure=.18f+.82f*(float)Math.Sqrt(p.P);
            if(Brush=="highlight")return Width*.5f;
            if(Brush=="marker")return Width*(.34f+.16f*pressure);
            float taper=1;
            if(Brush=="brush"){
                float rise=V.Clamp(phase*5),fall=Open?1:V.Clamp((1-phase)*4);
                taper=(.57f+.43f*rise)*(.16f+.84f*fall);
                float nib=.68f+.51f*Math.Abs(nx*.62f+ny*.78f);
                return Width*.61f*pressure*taper*nib;
            }
            if(!Open)taper=.67f+.33f*V.Clamp((1-phase)*7);
            return Width*.5f*pressure*taper;
        }
        GraphicsPath Shape(long time){
            if(curve==null)Generate();
            int n=0;while(n<curve.Count&&curve[n].T<=time)n++;
            bool partial=n>0&&n<curve.Count;
            Sample last=curve[Math.Max(n-1,0)];
            if(partial){
                var next=curve[n];
                last=Sample.Between(last,next,V.Clamp((float)(time-last.T)/Math.Max(1,next.T-last.T)));
            }
            var path=new GraphicsPath(FillMode.Winding);
            int count=n+(partial?1:0);
            if(count<2){
                float rs=Width*.5f*(.38f+.62f*last.P);path.AddEllipse(last.X-rs,last.Y-rs,rs*2,rs*2);return path;
            }
            var strip=new PointF[count*2];float startR=0,endR=0;
            for(int i=0;i<count;i++){
                var here=i==count-1?last:curve[i];
                var prev=i==0?here:curve[i-1];
                var next=i+1>=count-1?last:curve[i+1];
                float dx=next.X-prev.X,dy=next.Y-prev.Y;
                float len=(float)Math.Sqrt(dx*dx+dy*dy);
                if(len<.0001f){dx=1;dy=0;len=1;}
                float nx=-dy/len,ny=dx/len;
                float r=Radius(here,Math.Min(1f,(float)i/Math.Max(1,curve.Count-1)),nx,ny);
                if(i==0)startR=r;if(i==count-1)endR=r;
                strip[i]=new PointF(here.X-r*nx,here.Y-r*ny);
                strip[count*2-1-i]=new PointF(here.X+r*nx,here.Y+r*ny);
            }
            path.AddPolygon(strip);
            var from=curve[0];
            path.AddEllipse(from.X-startR,from.Y-startR,2*startR,2*startR);
            path.AddEllipse(last.X-endR,last.Y-endR,2*endR,2*endR);
            return path;
        }
        internal void Draw(Graphics g,long now){
            if(now<Begin)return;
            using(var b=new SolidBrush(Tone)){
                if(Literal!=null){
                    float pct=V.Clamp((float)(now-Begin)/Math.Max(1,End-Begin));
                    var pos=Raw[0];var state=g.Save();
                    try{
                        g.SetClip(new RectangleF(pos.X-1,pos.Y-1,Em*1.1f*pct+1,Em*1.25f),CombineMode.Intersect);
                        using(var face=new Font("KaiTi",Em*.89f,FontStyle.Regular,GraphicsUnit.Pixel))
                            g.DrawString(Literal,face,b,pos.Point,StringFormat.GenericTypographic);
                    }finally{g.Restore(state);}
                }else if(now>=End){
                    if(finalShape==null)finalShape=Shape(End);
                    g.FillPath(b,finalShape);
                }else using(var path=Shape(now))g.FillPath(b,path);
            }
        }
        public void Dispose(){Invalidate();}
    }
    sealed class Trail:IDisposable {
        internal readonly string Key;
        internal readonly List<Stroke> Lines=new List<Stroke>();
        internal int Points {get{return Lines.Sum(p=>p.Raw.Count);}}
        internal int Fallback;
        internal bool Announced,AtTip;
        internal bool Writing;
        internal float X,Y,Start,EndX,Em,Step,Thickness,Lean;
        internal int Letter;
        internal Color Color;
        internal string Brush;
        internal float Speed;
        internal long Ready;
        internal long End{get{return Lines.Count==0?0:Lines[Lines.Count-1].End;}}
        internal bool Open{get{return Lines.Count>0&&Lines[Lines.Count-1].Open;}}
        internal Trail(string key){Key=key;}
        internal void CopyPosition(Trail x){
            X=x.X;Y=x.Y;Start=x.Start;EndX=x.EndX;Em=x.Em;Step=x.Step;Thickness=x.Thickness;Lean=x.Lean;Letter=x.Letter;
            Color=x.Color;Brush=x.Brush;Speed=x.Speed;Ready=x.Ready;Writing=x.Writing;
        }
        public void Dispose(){foreach(var s in Lines)s.Dispose();Lines.Clear();}
    }
}
