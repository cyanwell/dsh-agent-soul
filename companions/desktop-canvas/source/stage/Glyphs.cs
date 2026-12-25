using System;
using System.IO;
using System.IO.Compression;
using System.Collections.Generic;
using System.Linq;
using System.Globalization;
using System.Drawing;
using System.Text;

namespace DesktopCanvas {
    sealed class FormGlyph {
        internal float Width;
        internal PointF[][] Lines;
        internal FormGlyph(float advance,PointF[][] lines){Width=advance;Lines=lines;}
    }
    sealed class Book:IDisposable {
        readonly Dictionary<string,FormGlyph> basic=new Dictionary<string,FormGlyph>();
        readonly Dictionary<string,FormGlyph> cache=new Dictionary<string,FormGlyph>();
        ZipArchive pack;
        internal int Count {get{return pack==null?0:pack.Entries.Count(x=>x.Name.Length==6 && x.Name.EndsWith(".json"));}}
        internal Book(){
            var path=Path.Combine(V.Base,"glyphs","hanzi.zip");
            if(File.Exists(path))pack=ZipFile.OpenRead(path);
            string table=File.ReadAllText(Path.Combine(V.Base,"glyphs","latin.txt"),Encoding.UTF8);
            foreach(var source in table.Split('\n')){
                string row=source.Trim();
                if(row.Length<3||row[0]=='#')continue;
                string[] parts=row.Split(new[]{' '},3);
                var lines=parts[2].Split('|').Select(s=>s.Trim().Split(' ').Select(token=>{
                    var xy=token.Split(',');
                    return new PointF(float.Parse(xy[0],CultureInfo.InvariantCulture)/12f,float.Parse(xy[1],CultureInfo.InvariantCulture)/12f);
                }).ToArray()).ToArray();
                var glyph=new FormGlyph(float.Parse(parts[1],CultureInfo.InvariantCulture)/12f,lines);
                foreach(char letter in parts[0])basic.Add(letter.ToString(),glyph);
            }
        }
        internal FormGlyph Find(string unit){
            FormGlyph v;
            if(basic.TryGetValue(unit,out v)||cache.TryGetValue(unit,out v))return v;
            if(pack==null || unit.Length!=1 || unit[0]<0x3000)return null;
            var item=pack.GetEntry(unit+".json");if(item==null || item.Length>140000)return null;
            using(var reader=new StreamReader(item.Open(),Encoding.UTF8)){
                var raw=V.Load(reader.ReadToEnd());
                var glyph=raw.List("medians",1,80).Select(s=>V.Array(s,1,800).Select(x=>{
                    var a=V.Array(x,2,2);
                    return new PointF(V.Num(a[0],-4096,4096)/1024,(900f-V.Num(a[1],-4096,4096))/1024);
                }).ToArray()).ToArray();
                v=new FormGlyph(1f,glyph);
                if(cache.Count>=600)cache.Clear();
                cache[unit]=v;
                return v;
            }
        }
        public void Dispose(){if(pack!=null)pack.Dispose();pack=null;}
    }
}
