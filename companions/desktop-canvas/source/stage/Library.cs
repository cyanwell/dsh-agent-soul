using System;
using System.Collections.Generic;
using System.Linq;
using System.IO;
using System.Text;
using System.Drawing;
using System.Drawing.Imaging;
using Map=System.Collections.Generic.Dictionary<string,object>;

namespace DesktopCanvas {
    sealed class Definition {
        internal readonly float W,H;
        internal readonly Map[] Parts;
        internal readonly Map Values;
        internal readonly string Name,Description;
        internal readonly Map Paged;
        internal readonly HashSet<string> Slots=new HashSet<string>();
        internal Definition(string name,Map raw){
            Name=name;Description=raw.Str("description","",180);
            raw.Known("size parts defaults description");
            var sz=raw.Size("size");W=sz[0];H=sz[1];
            Values=raw.Sub("defaults");CheckValues(Values);
            Parts=raw.List("parts",1,60).Select(V.Obj).ToArray();
            var actions=new HashSet<string>();
            float buttonArea=0;
            foreach(string key in Values.Keys)Slots.Add(key);
            foreach(var part in Parts){
                part.Known("type rect fill color line thickness radius text size bold align valign face fit src value max action points tint inset wrap paged when rich footer start contract");
                if(part.B("contract"))V.Need(part.Str("type")=="image","contract applies to a reading image");
                if(part.Has("start")){
                    V.Need(part.B("rich"),"start requires rich text");
                    part.Choice("start","tail","tail first");
                }
                var kind=part.Choice("type",null,"box oval text image button bar plot");
                var r=part.Box("rect",.1f);
                V.Need(r.Left>=0 && r.Top>=0 && r.Right<=W+.01 && r.Bottom<=H+.01,"parts must fit template size");
                part.F("radius",0,0,512);part.F("thickness",1,.1f,96);part.F("size",14,5,330);
                part.B("bold");part.B("wrap");
                part.Choice("when","always","always multipage");
                if(part.B("rich"))V.Need(part.B("paged"),"rich requires a paged text slot");
                if(part.B("paged")){
                    float size=part.F("size",14,5,330);
                    V.Need(!part.Has("when")||part.Str("when")=="always","paged body must stay visible");
                    V.Need(Paged==null&&kind=="text"&&part.B("wrap")&&part.Str("text").StartsWith("$"),"one bound wrapped text area can have pages");
                    V.Need(r.Width>=size*5+4 && r.Height>=size*2+3,"paged box too small");
                    part.F("footer",0,0,r.Height-size*1.95f);
                    Paged=part;
                }
                part.Choice("align","left","left center right");part.Choice("valign","center","top center bottom");
                part.Choice("face","ui","ui mono brush serif");
                foreach(string key in new[]{"text","fill","color","line","src","value","max","tint"}){
                    if(!part.Has(key))continue;
                    string value=part[key] as string;
                    if(value!=null&&value.StartsWith("$")){
                        var slot=value.Substring(1);
                        Slots.Add(new Map{{"slot",slot}}.Key("slot"));
                    }
                }
                if(kind=="button"){
                    buttonArea+=r.Width*r.Height;
                    V.Need(buttonArea<=W*H*1.001,"total button area exceeds module area");
                    var action=part.Key("action");
                    V.Need(actions.Add(action)&&actions.Count<=8,"up to 8 distinct actions per module");
                }
                if(kind=="plot"){
                    foreach(var point in part.List("points",2,320)){
                        var xy=V.Array(point,2,2);V.Num(xy[0],0,1);V.Num(xy[1],0,1);
                    }
                }
                if(kind=="image"){
                    part.Choice("fit","cover","cover contain stretch tile nine");
                    part.F("inset",10,1,500);part.Str("src",null,96);
                }
            }
            V.Need(Paged!=null||!Parts.Any(p=>p.Str("when","always")=="multipage"),"multipage conditions need a paged body");
        }
        internal static void CheckValues(Map values){
            V.Need(values.Count<=80,"too many values");
            foreach(var pair in values){
                V.Need(pair.Key.Length>0&&pair.Key.Length<=48,"invalid slot name");
                if(pair.Value is string)values.Str(pair.Key,null,262144);
                else if(!(pair.Value is bool))V.Num(pair.Value,-10000000,10000000,pair.Key);
            }
        }
        internal object Meta(){
            return new{name=Name,description=Description,size=new[]{W,H},slots=Slots.ToArray(),
                append=Parts.Where(p=>(p.Str("type")=="text"||p.Str("type")=="button")&&p.Str("text","").StartsWith("$")).Select(p=>p.Str("text").Substring(1)).Distinct().ToArray(),
                buttons=Parts.Where(x=>x.Str("type")=="button").Select(x=>x.Str("action")).ToArray()};
        }
    }

    sealed class Library:IDisposable {
        internal readonly Dictionary<string,Definition> Modules=new Dictionary<string,Definition>();
        internal readonly Dictionary<string,Map> Skins=new Dictionary<string,Map>();
        internal readonly Dictionary<string,Lazy<Bitmap>> Images=new Dictionary<string,Lazy<Bitmap>>();
        internal readonly HashSet<string> Dynamic=new HashSet<string>();
        internal readonly HashSet<string> TempModules=new HashSet<string>();
        long pixels;
        static Map FileData(string path){
            var f=new FileInfo(path);V.Need(f.Length<=150000 && (f.Attributes&FileAttributes.ReparsePoint)==0,"invalid module file");
            return V.Load(File.ReadAllText(path,new UTF8Encoding(false,true)));
        }
        static string Name(string s){return new Map{{"id",s}}.Key("id");}
        static void Real(string folder){
            var dir=new DirectoryInfo(folder);V.Need(dir.Exists && (dir.Attributes&FileAttributes.ReparsePoint)==0,"missing or redirected local directory");
        }
        internal void Load(){
            string modules=Path.Combine(V.Base,"modules"),skins=Path.Combine(V.Base,"skins"),assets=Path.Combine(V.Base,"assets");
            Real(modules);Real(skins);Real(assets);
            foreach(string path in Directory.GetFiles(modules,"*.json").OrderBy(v=>v)){
                var name=Name(Path.GetFileNameWithoutExtension(path));
                Modules.Add(name,new Definition(name,FileData(path)));
            }
            foreach(string path in Directory.GetFiles(skins,"*.json").OrderBy(v=>v)){
                var name=Name(Path.GetFileNameWithoutExtension(path));var map=FileData(path);
                V.Need(map.Count<=55,"too many color tokens");
                foreach(var k in map.Keys)V.ColorOf(map.Str(k,null,9));
                Skins.Add(name,map);
            }
            foreach(string dir in Directory.GetDirectories(assets).OrderBy(v=>v)){
                Real(dir);
                string pack=Name(Path.GetFileName(dir));
                foreach(string path in Directory.GetFiles(dir).OrderBy(v=>v)){
                    var ext=Path.GetExtension(path).ToLowerInvariant();
                    if(ext!=".png" && ext!=".jpeg" && ext!=".jpg")continue;
                    var file=new FileInfo(path);
                    V.Need(file.Length<=12000000&&(file.Attributes&FileAttributes.ReparsePoint)==0,"invalid local image");
                    string id=Name(pack+"."+Name(Path.GetFileNameWithoutExtension(path)));
                    AddImage(id,File.ReadAllBytes(path),false);
                }
            }
            V.Need(Modules.Count<=128 && Skins.Count<=64 && Skins.ContainsKey("jade"),"module or skin collection invalid");
        }
        static int Be(byte[] b,int i){return b[i]*16777216+b[i+1]*65536+b[i+2]*256+b[i+3];}
        static Bitmap Decode(byte[] data,bool temp,long remaining){
            using(var stream=new MemoryStream(data,false))
            using(var src=Image.FromStream(stream,false,true)){
                V.Need(src.RawFormat.Guid==ImageFormat.Png.Guid || (!temp&&src.RawFormat.Guid==ImageFormat.Jpeg.Guid),"PNG or JPEG required");
                int width=src.Width,height=src.Height;
                V.Need((long)width*height<=Math.Min(12000000L,remaining),"image budget exceeded");
                var image=new Bitmap(width,height,PixelFormat.Format32bppPArgb);
                try{using(var g=Graphics.FromImage(image))g.DrawImage(src,0,0,width,height);}
                catch{image.Dispose();throw;}
                return image;
            }
        }
        internal void AddImage(string id,byte[] data,bool temp){
            V.Need(!Images.ContainsKey(id)&&Images.Count<100,"image id must be new");
            V.Need(data.Length>30 && data.Length<=(temp?2300000:12000000),"image payload too large");
            if(temp){
                V.Need(id.StartsWith("temp.") && Dynamic.Count<18,"temporary image names start with temp.");
                V.Need(data[0]==137 && data[1]==80 && data[2]==78 && data[3]==71 && Be(data,12)==0x49484452,"PNG expected");
                int w=Be(data,16),h=Be(data,20);
                V.Need(w>=1 && h>=1 && w<=3072 && h<=3072 && (long)w*h<=5000000,"temporary PNG dimensions");
            }
            long remaining=28000000-pixels;
            var bitmap=new Lazy<Bitmap>(()=>Decode(data,temp,remaining));
            long add=(long)bitmap.Value.Width*bitmap.Value.Height;
            Images.Add(id,bitmap);pixels+=add;
            if(temp)Dynamic.Add(id);
        }
        internal void RemoveImage(string id){
            V.Need(Dynamic.Remove(id),"temporary image not found");
            var image=Images[id].Value;Images.Remove(id);pixels-=(long)image.Width*image.Height;image.Dispose();
        }
        internal void Forget(){
            foreach(var id in Dynamic.ToArray())RemoveImage(id);
            foreach(var id in TempModules)Modules.Remove(id);
            TempModules.Clear();
        }
        internal void Define(string id,Map document){
            V.Need(id.StartsWith("temp.") && !Modules.ContainsKey(id)&&TempModules.Count<56,"new temp. module id required");
            var d=new Definition(id,document);Modules.Add(id,d);TempModules.Add(id);
        }
        internal object Catalog(){
            return new{modules=Modules.Values.Select(t=>t.Meta()).ToArray(),images=Images.Keys.ToArray(),skins=Skins.Keys.ToArray()};
        }
        public void Dispose(){
            foreach(var item in Images.Values)if(item.IsValueCreated)item.Value.Dispose();Images.Clear();pixels=0;
        }
    }
}
