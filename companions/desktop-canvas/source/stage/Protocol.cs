using System;
using System.Collections;
using System.Collections.Generic;
using System.Collections.Concurrent;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;
using System.IO;
using System.Threading;
using System.Drawing;
using System.Web.Script.Serialization;
using System.Diagnostics;
using Map=System.Collections.Generic.Dictionary<string,object>;

namespace DesktopCanvas {
    // The trusted local host names objects. No platform handles, file paths or
    // scripts are ever accepted over the presentation channel.
    sealed class Bad:Exception {internal Bad(string what):base(what){}}
    static class V {
#if OFFLINE
        internal static long Now=1000;
#else
        internal static long Now {get{return (long)(Stopwatch.GetTimestamp()*(1000d/Stopwatch.Frequency));}}
#endif
        internal static readonly string Base=AppDomain.CurrentDomain.BaseDirectory;
        internal const int MaxLine=3400000;
        static readonly Regex Id=new Regex(@"^[a-zA-Z][a-zA-Z0-9_.-]{0,62}\z",RegexOptions.CultureInvariant);
        static readonly Regex Hex=new Regex(@"^#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?\z",RegexOptions.CultureInvariant);
        internal static JavaScriptSerializer Json(){return new JavaScriptSerializer{MaxJsonLength=MaxLine,RecursionLimit=28};}
        internal static void Need(bool valid,string issue){if(!valid)throw new Bad(issue);}
        internal static Map Load(string s){
            Need(s!=null && s.Length<=MaxLine && (!s.Contains("__type")||
                !Regex.IsMatch(s,@"[,{]\s*[""']?__type[""']?\s*:")),"invalid JSON envelope");
            return Obj(Json().DeserializeObject(s));
        }
        internal static Map Obj(object v){Need(v is Map,"object expected");return (Map)v;}
        internal static Map Sub(this Map d,string k){return d.Has(k)?Obj(d[k]):new Map();}
        internal static object[] Array(object v,int lo,int hi){
            var a=v as IList;Need(a!=null && a.Count>=lo && a.Count<=hi,"array length "+lo+".."+hi+" expected");
            return a.Cast<object>().ToArray();
        }
        internal static object[] List(this Map d,string k,int lo,int hi){
            return Array(d.Val(k),lo,hi);
        }
        internal static void Known(this Map d,string allowed){
            var keys=allowed.Split(' ');foreach(string k in d.Keys)Need(keys.Contains(k),"unknown field: "+k.Substring(0,Math.Min(k.Length,32)));
        }
        internal static bool Has(this Map d,string k){return d.ContainsKey(k);}
        internal static object Val(this Map d,string k){
            object v;Need(d.TryGetValue(k,out v),"missing "+k);return v;
        }
        internal static string Str(this Map d,string k,string fallback=null,int cap=5000){
            if(!d.Has(k) && fallback!=null)return fallback;
            var s=d.Val(k) as string;Need(s!=null && s.Length<=cap && !s.Contains("\0"),k+": invalid text");return s;
        }
        internal static string Key(this Map d,string k,string fallback=null){
            var s=d.Str(k,fallback,64);Need(Id.IsMatch(s) && !s.Contains(".."),k+": use a short ASCII name");return s;
        }
        internal static string Choice(this Map d,string k,string fallback,string valid){
            var s=d.Str(k,fallback,48);Need(valid.Split(' ').Contains(s),k+": "+valid);return s;
        }
        internal static float Num(object v,float lo,float hi,string name="value"){
            Need(v is int||v is long||v is decimal||v is double||v is float,name+": number expected");
            double f=Convert.ToDouble(v);Need(f>=lo && f<=hi,name+" outside "+lo+".."+hi);return (float)f;
        }
        internal static float F(this Map d,string k,float def,float lo,float hi){
            return d.Has(k)?Num(d[k],lo,hi,k):def;
        }
        internal static int I(this Map d,string k,int def,int lo,int hi){
            if(!d.Has(k))return def;float f=Num(d[k],lo,hi,k);Need(f==(int)f,k+": integer expected");return (int)f;
        }
        internal static bool B(this Map d,string k,bool def=false){
            if(!d.Has(k))return def;Need(d[k] is bool,k+": boolean expected");return (bool)d[k];
        }
        internal static RectangleF Box(this Map d,string key,float smallest=1){
            var a=d.List(key,4,4);
            return new RectangleF(Num(a[0],-32000,32000,key),Num(a[1],-32000,32000,key),Num(a[2],smallest,32768,key),Num(a[3],smallest,32768,key));
        }
        internal static float[] Size(this Map d,string key){
            return d.List(key,2,2).Select(x=>Num(x,1,16384,key)).ToArray();
        }
        internal static int[] Rect(Rectangle r){return new[]{r.X,r.Y,r.Width,r.Height};}
        internal static float Clamp(float x,float lo=0,float hi=1){return Math.Max(lo,Math.Min(hi,x));}
        internal static Color ColorOf(string source){
            Need(Hex.IsMatch(source),"color must be #RRGGBB or #RRGGBBAA");
            string v=source.Substring(1);
            return Color.FromArgb(v.Length==8?Convert.ToInt32(v.Substring(6),16):255,
                Convert.ToInt32(v.Substring(0,2),16),Convert.ToInt32(v.Substring(2,2),16),Convert.ToInt32(v.Substring(4,2),16));
        }
        internal static void Merge(Map target,Map add){foreach(var kv in add)target[kv.Key]=kv.Value;}
    }

    sealed class Channel:IDisposable {
        readonly BlockingCollection<string> tx=new BlockingCollection<string>(260);
        readonly Action<string> line;
        readonly Action stop;
        volatile bool closed;
        Thread writer;
        internal Channel(Action<string> onLine,Action onEnd){line=onLine;stop=onEnd;}
        internal void Start(){
            writer=new Thread(Write){IsBackground=true,Name="DesktopCanvas replies"};writer.Start();
            new Thread(Read){IsBackground=true,Name="DesktopCanvas input"}.Start();
        }
        internal void Emit(object data){
            if(closed)return;
            if(!tx.TryAdd(V.Json().Serialize(data)))stop();
        }
        internal static string One(TextReader r){
            int c;var sb=new StringBuilder(256);
            while((c=r.Read())>=0){
                if(c==10)return sb.ToString().TrimEnd('\r');
                if(sb.Length>=V.MaxLine)throw new Bad("line too long");
                sb.Append((char)c);
            }
            return null;
        }
        void Read(){
            try{using(var r=new StreamReader(Console.OpenStandardInput(),new UTF8Encoding(false,true),false,16384)){
                string s;while(!closed && (s=One(r))!=null)line(s);
            }}catch(Exception){}finally{if(!closed)stop();}
        }
        void Write(){
            try{using(var w=new StreamWriter(Console.OpenStandardOutput(),new UTF8Encoding(false),8192){AutoFlush=true})
                foreach(var msg in tx.GetConsumingEnumerable())w.WriteLine(msg);
            }catch(Exception){if(!closed)stop();}
        }
        public void Dispose(){closed=true;tx.CompleteAdding();if(writer!=null)writer.Join(250);}
    }
}
