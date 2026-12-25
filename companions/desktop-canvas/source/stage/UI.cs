using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Globalization;
using System.Linq;
using Map=System.Collections.Generic.Dictionary<string,object>;

namespace DesktopCanvas {
    sealed class Look {
        internal readonly Map Values;
        internal readonly string Theme;
        readonly Map palette;
        readonly Library lib;
        internal Look(Library library,Definition module,Map slots,string theme){
            lib=library;Theme=theme;
            V.Need(lib.Skins.ContainsKey(theme),"unknown skin "+theme);
            palette=lib.Skins[theme];
            Values=new Map(module.Values);V.Merge(Values,slots);
            Definition.CheckValues(Values);
            foreach(var key in Values.Keys){
                V.Need(module.Slots.Contains(key),"unknown slot "+key);
                if(Values[key] is string&&((string)Values[key]).Length>6000)
                    V.Need(module.Paged!=null&&module.Paged.Str("text")=="$"+key,"long text requires a paged slot");
            }
            foreach(var part in module.Parts){
                foreach(string k in new[]{"color","line","fill","tint"})if(part.Has(k))BrushColor(part,k,"#000000");
                string t=part.Str("type");
                if(t=="image")ImageFor(part);
                if(t=="text" || t=="button")Label(part);
                if(t=="bar"){Num(part,"value",0,-10000000);Num(part,"max",1,.00001f);}
            }
        }
        internal object Resolve(Map part,string key,object def){
            if(!part.Has(key))return def;
            object v=part[key];string s=v as string;
            if(s!=null&&s.StartsWith("$"))return Values.Val(s.Substring(1));
            return v;
        }
        internal string PageNumber;
        internal string Label(Map p){
            if(p.Str("text","")=="@pages" && PageNumber!=null)return PageNumber;
            return Convert.ToString(Resolve(p,"text",""),CultureInfo.InvariantCulture);
        }
        internal float Num(Map p,string k,float fallback,float min){return V.Num(Resolve(p,k,fallback),min,10000000,k);}
        internal Color BrushColor(Map p,string key,string fallback){
            string text=Resolve(p,key,fallback) as string;V.Need(text!=null,"color expected");
            if(text.StartsWith("@"))text=palette.Str(text.Substring(1),null,9);
            return V.ColorOf(text);
        }
        internal static string Reference(string id,string theme){
            if(id==null||!id.StartsWith("@",StringComparison.Ordinal))return id;
            V.Need(id=="@paper"||id=="@stamp"||id=="@scene"||id=="@frame"||id=="@rule","unknown art role");
            return theme+"."+id.Substring(1);
        }
        internal Bitmap ImageFor(Map p){
            string id=Reference(Resolve(p,"src","") as string,Theme);
            V.Need(id!=null && lib.Images.ContainsKey(id),"unknown image id");
            return lib.Images[id].Value;
        }
    }

    static class PaintUI {
        internal static GraphicsPath Rounded(RectangleF r,float radius){
            var path=new GraphicsPath();
            float d=Math.Min(radius*2,Math.Min(r.Width,r.Height));
            if(d<.5f){path.AddRectangle(r);return path;}
            path.AddArc(r.Left,r.Top,d,d,180,90);path.AddArc(r.Right-d,r.Top,d,d,270,90);
            path.AddArc(r.Right-d,r.Bottom-d,d,d,0,90);path.AddArc(r.Left,r.Bottom-d,d,d,90,90);path.CloseFigure();
            return path;
        }
        internal static void Fill(Graphics g,RectangleF r,float round,Color color){
            if(r.Width<.1f||r.Height<.1f)return;
            using(var brush=new SolidBrush(color))using(var path=Rounded(r,round))g.FillPath(brush,path);
        }
        static void ImageAt(Graphics g,Bitmap bm,RectangleF r,Map p){
            string fit=p.Str("fit","cover");
            if(fit=="tile"){
                using(var brush=new TextureBrush(bm,WrapMode.Tile)){brush.TranslateTransform(r.X,r.Y);g.FillRectangle(brush,r);}
                return;
            }
            if(fit=="nine"){
                float m=Math.Min(p.F("inset",10,1,500),Math.Min(bm.Width,bm.Height)*.49f);
                float d=Math.Min(m,Math.Min(r.Width,r.Height)*.49f);
                float[] sx=new[]{0f,m,bm.Width-m,bm.Width},sy=new[]{0f,m,bm.Height-m,bm.Height};
                float[] dx=new[]{r.X,r.X+d,r.Right-d,r.Right},dy=new[]{r.Y,r.Y+d,r.Bottom-d,r.Bottom};
                for(int y=0;y<3;y++)for(int x=0;x<3;x++){
                    var dest=RectangleF.FromLTRB(dx[x],dy[y],dx[x+1],dy[y+1]);
                    g.DrawImage(bm,dest,RectangleF.FromLTRB(sx[x],sy[y],sx[x+1],sy[y+1]),GraphicsUnit.Pixel);
                }
                return;
            }
            if(fit=="stretch"){g.DrawImage(bm,r);return;}
            float ratio=fit=="cover"?Math.Max(r.Width/bm.Width,r.Height/bm.Height):Math.Min(r.Width/bm.Width,r.Height/bm.Height);
            float w=bm.Width*ratio,h=bm.Height*ratio;
            g.DrawImage(bm,new RectangleF(r.X+(r.Width-w)/2,r.Y+(r.Height-h)/2,w,h));
        }
        static StringAlignment Align(string v){return v=="center"?StringAlignment.Center:(v=="right"||v=="bottom")?StringAlignment.Far:StringAlignment.Near;}
        internal static Font Face(Map p,bool button){
            string face=p.Str("face","ui");
            string name=face=="mono"?"Consolas":face=="serif"?"SimSun":face=="brush"?"华文行楷":"Microsoft YaHei UI";
            float em=p.F("size",14,5,330);
            return new Font(name,em,p.B("bold",button)?FontStyle.Bold:FontStyle.Regular,GraphicsUnit.Pixel);
        }
        static void Text(Graphics g,Look look,Map p,RectangleF rect,bool button){
            string s=look.Label(p);
            if(s.Length==0)return;
            using(var font=Face(p,button))
            using(var brush=new SolidBrush(look.BrushColor(p,"color",button?"@onAccent":"@text")))
            using(var fmt=new StringFormat(StringFormat.GenericTypographic)){
                fmt.Alignment=Align(p.Str("align",button?"center":"left"));
                fmt.LineAlignment=Align(p.Str("valign","center"));
                fmt.Trimming=StringTrimming.EllipsisCharacter;
                fmt.FormatFlags=StringFormatFlags.LineLimit;
                if(!p.B("wrap",false))fmt.FormatFlags|=StringFormatFlags.NoWrap;
                var state=g.Save();
                try{
                    g.SetClip(rect,CombineMode.Intersect);
                    if(button)rect.Inflate(-3,0);
                    g.DrawString(s,font,brush,rect,fmt);
                }finally{g.Restore(state);}
            }
        }
        internal static void Part(Graphics g,Look look,Map p,RectangleF rect,bool hover=false,bool down=false){
            string type=p.Str("type");float radius=p.F("radius",0,0,512);
            if(type=="text"){Text(g,look,p,rect,false);return;}
            if(type=="image"){
                var state=g.Save();
                try{using(var path=Rounded(rect,radius))g.SetClip(path,CombineMode.Intersect);
                    ImageAt(g,look.ImageFor(p),rect,p);
                    if(p.Has("tint"))Fill(g,rect,0,look.BrushColor(p,"tint","#00000000"));
                }finally{g.Restore(state);}
                return;
            }
            if(type=="bar"){
                float ratio=V.Clamp(look.Num(p,"value",0,-10000000)/look.Num(p,"max",1,.00001f));
                Fill(g,rect,radius,look.BrushColor(p,"fill","@soft"));
                rect.Width*=ratio;Fill(g,rect,radius,look.BrushColor(p,"color","@accent"));return;
            }
            if(type=="plot"){
                PointF[] pts=p.List("points",2,320).Select(row=>{
                    var pair=V.Array(row,2,2);return new PointF(rect.Left+rect.Width*V.Num(pair[0],0,1),rect.Top+rect.Height*V.Num(pair[1],0,1));
                }).ToArray();
                using(var pen=new Pen(look.BrushColor(p,"color","@accent"),p.F("thickness",2,.1f,96))){
                    pen.StartCap=pen.EndCap=LineCap.Round;pen.LineJoin=LineJoin.Round;g.DrawLines(pen,pts);
                }
                return;
            }
            bool button=type=="button";
            using(var path=type=="oval"?new GraphicsPath():Rounded(rect,radius)){
                if(type=="oval")path.AddEllipse(rect);
                using(var brush=new SolidBrush(look.BrushColor(p,"fill",button?"@accent":"@paper")))g.FillPath(brush,path);
                if(p.Has("line"))using(var pen=new Pen(look.BrushColor(p,"line","@line"),p.F("thickness",1,.1f,96)))g.DrawPath(pen,path);
                if(hover||down)using(var tint=new SolidBrush(Color.FromArgb(down?38:18,0,0,0)))g.FillPath(tint,path);
            }
            if(button)Text(g,look,p,rect,true);
        }
    }

    sealed class Widget:Layer {
        sealed class Feed {
            internal string Full,Prefix;
            internal int[] Starts;
            internal long Begin;
            internal float Rate;
            internal bool Read(long t,out string value){
                int count=(int)Math.Floor((t-Begin)*Rate/1000);
                if(count>=Starts.Length){value=Prefix+Full;return true;}
                value=Prefix+Full.Substring(0,Starts[Math.Max(0,count)]);return false;
            }
        }
        bool multiple;
        bool Visible(Map p){return multiple || p.Str("when","always")=="always";}
        readonly Dictionary<string,Feed> streams=new Dictionary<string,Feed>();
        internal readonly Definition Template;
        internal readonly PageFlow Reader;
        internal readonly RichFlow Article;
        Map values,overrideValues;
        string skin,swap;
        long restore;
        internal override string Kind{get{return "ui";}}
        internal override bool Busy{get{return streams.Count!=0;}}
        internal Widget(Engine owner,Map p,Definition layout=null):base(owner,p){
            var name=p.Key("module");
            V.Need(Owner.Lib.Modules.ContainsKey(name),"unknown module "+name);
            Template=layout??Owner.Lib.Modules[name];ValidateBox(Box);
            if(Template.Paged!=null){
                if(Template.Paged.B("rich"))Article=new RichFlow(Template.Paged);
                else Reader=new PageFlow(Template.Paged);
            }
            values=new Map(Template.Values);V.Merge(values,p.Sub("values"));
            skin=p.Key("skin","jade");Check(Owner.Lib);BuildHits();
        }
        static Rectangle ButtonLocation(Rectangle box,RectangleF r,float sx,float sy){
            return Rectangle.FromLTRB(box.Left+(int)Math.Round(r.Left*sx),box.Top+(int)Math.Round(r.Top*sy),
                        box.Left+(int)Math.Round(r.Right*sx),box.Top+(int)Math.Round(r.Bottom*sy));
        }
        internal override void ValidateBox(Rectangle box){
            foreach(var p in Template.Parts.Where(p=>p.Str("type")=="button")){
                var pos=ButtonLocation(box,p.Box("rect",.1f),box.Width/Template.W,box.Height/Template.H);
                V.Need(pos.Width>=8 && pos.Height>=8,"button too small; increase module rect");
            }
        }
        internal override void BuildHits(){
            Buttons.Clear();
            float sx=Box.Width/Template.W,sy=Box.Height/Template.H;
            foreach(var p in Template.Parts.Where(t=>t.Str("type")=="button"&&Visible(t))){
                var pos=ButtonLocation(Box,p.Box("rect",.1f),sx,sy);
                Buttons.Add(new Hit(this,p.Str("action"),pos,p.F("radius",0,0,512)*Math.Min(sx,sy)));
            }
            Owner.Reorder=true;
        }
        Map Merged(Map basis){
            if(overrideValues==null)return basis;
            var v=new Map(basis);V.Merge(v,overrideValues);return v;
        }
        internal void Check(Library lib){
            new Look(lib,Template,values,skin);
            if(restore>0)new Look(lib,Template,Merged(values),swap);
        }
        internal bool Uses(string s){
            return values.Values.Contains(s)|| (overrideValues!=null&&overrideValues.Values.Contains(s)) ||
                Template.Parts.Any(p=>p.Str("type")=="image"&&p.Str("src")==s);
        }
        internal void Edit(Map packet){
            var next=packet.Sub("values");var theme=packet.Key("skin",skin);
            int ms=packet.I("for_ms",0,0,120000);
            if(ms>0){
                var preview=new Map(values);V.Merge(preview,next);
                new Look(Owner.Lib,Template,preview,theme);
                overrideValues=new Map(next);swap=theme;restore=V.Now+ms;
            }else{
                var merged=new Map(values);V.Merge(merged,next);
                new Look(Owner.Lib,Template,merged,theme);
                foreach(string k in next.Keys)streams.Remove(k);
                values=merged;skin=theme;
                restore=0;overrideValues=null;swap=null;
            }
            Generation++;Dirty=true;
        }
        internal void Append(Map packet){
            string key=packet.Key("slot");
            V.Need(Template.Parts.Any(p=>(p.Str("type")=="text"||p.Str("type")=="button")&&p.Str("text","")=="$"+key),
                "stream into a bound text or button slot");
            string add=packet.Str("text",null,3600);var rate=packet.F("cps",0,0,4000);
            int limit=Template.Paged!=null&&Template.Paged.Str("text")=="$"+key?262144:6000;
            string current=values.Str(key,"",limit);
            Feed f;bool active=streams.TryGetValue(key,out f);
            string prefix=active?f.Prefix:current;
            string rest=(active?f.Full:"")+add;
            V.Need(prefix.Length+rest.Length<=limit,"text slot limit");
            var tmp=new Map(values);tmp[key]=prefix+rest;new Look(Owner.Lib,Template,tmp,skin);
            if(rate<=0){values[key]=prefix+rest;streams.Remove(key);}
            else streams[key]=new Feed{Prefix=prefix,Full=rest,Rate=active?f.Rate:rate,
                Begin=active?f.Begin:V.Now,Starts=StringInfo.ParseCombiningCharacters(rest)};
            Generation++;Dirty=true;
        }
        internal override void Tick(long now){
            if(restore>0 && now>=restore){
                overrideValues=null;swap=null;restore=0;Dirty=true;
                Owner.Signal(new{ev="restored",id=Id,rev=Generation});
            }
            if(streams.Count!=0)foreach(var pair in streams.ToArray()){
                string s;bool done=pair.Value.Read(now,out s);
                if(values.Str(pair.Key,"",262144)!=s){values[pair.Key]=s;Dirty=true;}
                if(done){streams.Remove(pair.Key);Owner.Signal(new{ev="complete",id=Id,slot=pair.Key,rev=Generation});}
            }
        }
        internal override object Detail(){
            return new{module=Template.Name,skin=swap??skin,temporary=restore>0,reader=Article!=null?Article.Info():Reader==null?null:Reader.Info(),
                images=Template.Parts.Where(p=>p.Str("type")=="image").Select(p=>{
                    string a=p.Str("src");return Look.Reference(a.StartsWith("$")?(string)Merged(values)[a.Substring(1)]:a,swap??skin);
                }).ToArray(),
                actions=Buttons.Select(p=>p.Key).ToArray(),
                buttons=Buttons.Select(p=>V.Rect(p.Bounds)).ToArray(),slots=values.Where(p=>p.Value is string).ToDictionary(p=>p.Key,p=>((string)p.Value).Length)};
        }
        internal void LocalAction(string action){
            if(Reader!=null && Reader.Navigate(action)){Dirty=true;Generation++;}
            if(Article!=null && Article.Navigate(action)){Dirty=true;Generation++;}
        }
        internal Look MakeStyle(){
            var style=new Look(Owner.Lib,Template,Merged(values),swap??skin);
            if(Article!=null){
                Article.Update(style.Label(Template.Paged));
                if(multiple!=(Article.Count>1)){multiple=Article.Count>1;BuildHits();}
                style.PageNumber=Article.Caption;
            }
            if(Reader!=null){
                Reader.Update(style.Label(Template.Paged));
                if(multiple!=(Reader.Count>1)){multiple=Reader.Count>1;BuildHits();}
                style.Values[Reader.Slot]=Reader.Visible();style.PageNumber=Reader.Caption;
            }
            return style;
        }
        internal override void Paint(Graphics g,long now){
            Look style=MakeStyle();
            float sx=Box.Width/Template.W,sy=Box.Height/Template.H;
            g.ScaleTransform(sx,sy);
            int b=0;
            foreach(var p in Template.Parts){
                if(!Visible(p))continue;
                RectangleF r=p.Box("rect",.1f);
                if(Article!=null&&(p.B("contract")||(p.Str("type")=="box"&&p.Str("fit","")=="reading"))){
                    if(Article.Bottom<=Template.Paged.Box("rect").Y)continue;
                    r.Height=Math.Min(r.Height,Article.Bottom+11-r.Top);
                    if(r.Height<=0)continue;
                }
                if(Article!=null&&p==Template.Paged)Article.Draw(g,style);
                else if(p.Str("type")!="button")PaintUI.Part(g,style,p,r);
                else{
                    var item=Buttons[b++];
                    PaintUI.Part(g,style,p,r,item.Hover,item.Down);
                }
            }
        }
    }
}
