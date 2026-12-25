using System;
using System.Drawing;
using System.Linq;
using System.Globalization;
using System.Collections.Generic;
using Map=System.Collections.Generic.Dictionary<string,object>;

namespace DesktopCanvas {
    sealed class Ink:Layer {
        readonly List<Trail> trails=new List<Trail>();
        readonly float W,H;
        internal override string Kind {get{return "ink";}}
        internal override int PathPoints{get{return trails.Sum(t=>t.Points);}}
        internal override bool Busy{get{return trails.Any(t=>t.Open||!t.Announced);}}
        internal Ink(Engine owner,Map packet):base(owner,packet){
            float[] space=packet.Has("canvas")?packet.Size("canvas"):new[]{Requested.Width,Requested.Height};
            W=space[0];H=space[1];
        }
        internal override object Detail(){
            return new{canvas=new[]{W,H},paths=trails.Count,strokes=trails.Sum(t=>t.Lines.Count),
              points=PathPoints,fallback=trails.Sum(t=>t.Fallback),open=trails.Where(t=>t.Open).Select(t=>t.Key).ToArray()};
        }
        Trail Get(string key){return trails.FirstOrDefault(t=>t.Key==key);}
        static string Pen(Map p,string def){return p.Choice("brush",def,"gel marker brush highlight");}
        void Limit(int added,int count,bool fresh){
            V.Need((!fresh || trails.Count<600) && Owner.PointCount+added<=100000 && trails.Sum(t=>t.Lines.Count)+count<=4200,
                "stroke budget reached; erase or start a new board");
        }
        void Touch(Trail t){Generation++;Dirty=true;t.Announced=false;t.AtTip=false;}
        internal void Remove(Map p){
            var done=p.Has("path")?Get(p.Key("path")):trails.LastOrDefault();
            V.Need(done!=null,"unknown path");
            trails.Remove(done);done.Dispose();Dirty=true;Generation++;
        }
        internal void AddPoints(Map p){
            string phase=p.Choice("phase","all","all begin more end");
            bool first=phase=="all"||phase=="begin";
            string key=p.Key("path");Trail run=Get(key);
            V.Need(first?run==null:run!=null&&run.Open,"path already exists, is missing, or has ended");
            V.Need(first||!(p.Has("brush")||p.Has("color")||p.Has("width")||p.Has("smooth")),"set pen on begin only");
            var pts=p.Has("points")?p.List("points",phase=="end"?0:1,3500):new object[0];
            V.Need(phase=="end"||pts.Length>0,"points required");
            Limit(pts.Length,first?1:0,first);
            var line=first?new Stroke(p.F("width",4,.25f,160),V.ColorOf(p.Str("color","#116553",9)),Pen(p,"gel"),p.F("smooth",.76f,0,1)):run.Lines[0];
            bool timed=pts.Any(u=>V.Array(u,2,4).Length==4);
            V.Need(!(timed && p.Has("ms")),"choose total ms or per-point deltas");
            int ms=p.I("ms",0,0,40000);
            var now=V.Now;long t0=(first?now:Math.Max(now,line.End))+p.I("delay_ms",0,0,30000);
            long time=t0;
            var next=new List<Sample>();
            foreach(var raw in pts){
                var a=V.Array(raw,2,4);
                float x=V.Num(a[0],0,W,"x"),y=V.Num(a[1],0,H,"y");
                float pressure=a.Length>2?V.Num(a[2],0,1,"pressure"):.82f;
                if(a.Length>3)time+=(int)V.Num(a[3],0,5000,"dt");
                next.Add(new Sample(x,y,pressure,time));
            }
            if(!timed && ms>0 && next.Count>0){
                float length=0;Sample last=first?next[0]:line.Raw.Last();
                var dists=new float[next.Count];
                for(int i=0;i<next.Count;i++){length+=Sample.Distance(last,next[i]);dists[i]=length;last=next[i];}
                if(length>.001f)for(int i=0;i<next.Count;i++){
                    var sample=next[i];sample.T=t0+(long)(ms*dists[i]/length);next[i]=sample;time=sample.T;
                }
            }
            V.Need(time-now<=60000,"path queue exceeds 60 seconds");
            if(first){run=new Trail(key);run.Lines.Add(line);trails.Add(run);}
            line.Open=phase=="begin"||phase=="more";line.Raw.AddRange(next);line.Invalidate();
            Touch(run);
        }
        static float Extent(PointF[] points){
            float len=0;
            for(int i=1;i<points.Length;i++){
                float dx=points[i].X-points[i-1].X,dy=points[i].Y-points[i-1].Y;
                len+=(float)Math.Sqrt(dx*dx+dy*dy);
            }
            return Math.Max(.1f,len);
        }
        static double Drift(int k,int seed){
            double v=Math.Sin((k+1)*45.228+(seed+1)*13.481)*4534.132;
            return v-Math.Floor(v)-.5;
        }
        // Text continuation keeps pen settings and cursor position across host chunks.
        internal void Write(Map p){
            string key=p.Key("path");
            Trail prior=Get(key);
            V.Need(prior==null||prior.Writing,"path already used for a freehand stroke");
            string text=p.Str("text",null,320);
            V.Need(text.Length>0,"text required");
            var run=new Trail(key){Writing=true};
            if(prior!=null){
                V.Need(!new[]{"x","y","size","width","lean","color","brush","cps","tracking","max_width"}.Any(p.Has),"continue the same path with text only");
                run.CopyPosition(prior);
            }else{
                run.X=run.Start=p.F("x",0,0,W);run.Y=p.F("y",0,0,H);
                run.EndX=run.X+p.F("max_width",W-run.X,1,W-run.X);
                run.Em=p.F("size",38,9,420);run.Thickness=p.F("width",Math.Max(1,run.Em*.058f),.2f,90);
                run.Lean=p.F("lean",.06f,-.4f,.4f);
                run.Step=p.F("tracking",.045f,-.15f,.8f);
                run.Color=V.ColorOf(p.Str("color","#125D57",9));run.Brush=Pen(p,"brush");
                run.Speed=p.F("cps",4,0,140);
                V.Need(run.Speed==0||run.Speed>=.01f,"cps must be zero or at least .01");
            }
            var now=V.Now;long cursor=Math.Max(now,run.Ready)+p.I("delay_ms",0,0,30000);
            var chars=StringInfo.GetTextElementEnumerator(text.Replace("\r",""));
            while(chars.MoveNext()){
                string c=chars.GetTextElement();
                if(c=="\n"){run.X=run.Start;run.Y+=run.Em*1.25f;continue;}
                V.Need(!char.IsControl(c[0]),"unsupported control character");
                bool space=string.IsNullOrWhiteSpace(c);
                FormGlyph shape=space?null:Owner.Glyphs.Find(c);
                float w=space?.38f:shape==null?1:shape.Width;
                if(run.X>run.Start && run.X+w*run.Em>run.EndX+.1f){
                    run.X=run.Start;run.Y+=run.Em*1.25f;
                }
                V.Need(run.Y+run.Em<=H+.2f && run.X+w*run.Em<=run.EndX+.2f,"handwriting does not fit canvas; extend it or reduce size");
                int k=run.Letter++;
                long duration=run.Speed==0?0:(long)(1000f/run.Speed*Math.Max(.38f,w)*(1+.09*Drift(k,3)));
                float dy=run.Em*(float)Drift(k,41)*.045f;
                float dx=run.Em*(float)Drift(k,83)*.02f;
                float size=run.Em*(1+(float)Drift(k,26)*.043f);
                if(!space&&shape!=null){
                    var spans=shape.Lines.Select(x=>Extent(x)+.18f).ToArray();float sum=spans.Sum(),spent=0;
                    for(int j=0;j<shape.Lines.Length;j++){
                        var row=shape.Lines[j];if(row.Length==0)continue;
                        var line=new Stroke(run.Thickness,run.Color,run.Brush,c[0]<128?.91f:.52f);
                        float length=Math.Max(.1f,spans[j]-.18f);
                        float distance=0;
                        for(int n=0;n<row.Length;n++){
                            var v=row[n];
                            if(n>0){
                                var a=row[n-1];float vx=v.X-a.X,vy=v.Y-a.Y;
                                distance+=(float)Math.Sqrt(vx*vx+vy*vy);
                            }
                            float pressure=.50f+.39f*(float)Math.Sin(Math.PI*distance/length)+.12f*(float)Drift(n+j,k);
                            float xx=run.X+dx+(v.X+(.48f-v.Y)*run.Lean)*size;
                            float yy=run.Y+dy+v.Y*size;
                            line.Raw.Add(new Sample(xx,yy,V.Clamp(pressure),cursor+(long)((spent+distance)*duration/sum)));
                        }
                        spent+=spans[j];run.Lines.Add(line);
                    }
                }else if(!space){
                    var line=new Stroke(run.Thickness,run.Color,run.Brush,0){Literal=c,Em=size};
                    line.Raw.Add(new Sample(run.X,run.Y,1,cursor));line.Raw.Add(new Sample(run.X,run.Y,1,cursor+duration));
                    run.Lines.Add(line);run.Fallback++;
                }
                run.X+=run.Em*(w+run.Step);cursor+=duration;
            }
            V.Need(cursor-now<=90000,"writing queue exceeds 90 seconds");
            run.Ready=cursor;Limit(run.Points,run.Lines.Count,prior==null);
            if(prior==null){trails.Add(run);Touch(run);}
            else{
                prior.Lines.AddRange(run.Lines);prior.Fallback+=run.Fallback;prior.CopyPosition(run);Touch(prior);
            }
        }
        internal override void Tick(long now){
            foreach(var t in trails){
                if(t.Announced)continue;
                if(t.End>now){Dirty=true;continue;}
                if(t.Open){if(!t.AtTip){Dirty=true;t.AtTip=true;}continue;}
                Dirty=true;t.Announced=true;
                Owner.Signal(new{ev="complete",id=Id,path=t.Key,fallback=t.Fallback,rev=Generation});
            }
        }
        internal override void Paint(Graphics g,long now){
            g.ScaleTransform(Box.Width/W,Box.Height/H);
            foreach(var t in trails)foreach(var stroke in t.Lines)stroke.Draw(g,now);
        }
        public override void Dispose(){
            foreach(var t in trails)t.Dispose();
            trails.Clear();base.Dispose();
        }
    }
}
