#if OFFLINE
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Drawing.Drawing2D;
using System.Drawing.Text;
using System.IO;
using System.Linq;
using System.Text;
using System.Collections.Generic;
using Map=System.Collections.Generic.Dictionary<string,object>;
namespace DesktopCanvas {
    // Separate executable. No screen DC, hotkeys, window handles or arbitrary file output.
    static class Preview {
        static void Advance(Engine engine,int ms){
            V.Now=1000L+ms;
            foreach(var layer in engine.Items.Values.ToArray()){
                if(layer.Expires<=V.Now){
                    engine.Items.Remove(layer.Id);layer.Dispose();
                }else layer.Tick(V.Now);
            }
        }
        static void Render(Engine engine,int w,int h,Stream stream){
            using(var bitmap=new Bitmap(w,h,PixelFormat.Format32bppPArgb))
            using(var scene=Graphics.FromImage(bitmap)){
                scene.Clear(Color.Transparent);
                foreach(var layer in engine.Items.Values.OrderBy(x=>x.Z).ThenBy(x=>x.Serial)){
                    var area=layer.Box;
                    using(var part=new Bitmap(area.Width,area.Height,PixelFormat.Format32bppPArgb)){
                        using(var g=Graphics.FromImage(part)){
                            g.PageUnit=GraphicsUnit.Pixel;g.Clear(Color.Transparent);
                            g.TextRenderingHint=TextRenderingHint.AntiAliasGridFit;
                            g.SmoothingMode=SmoothingMode.AntiAlias;
                            g.InterpolationMode=InterpolationMode.HighQualityBicubic;
                            g.PixelOffsetMode=PixelOffsetMode.HighQuality;
                            layer.Paint(g,V.Now);
                        }
                        if(layer.Opacity>=.9999f)scene.DrawImageUnscaled(part,area.X,area.Y);
                        else using(var attrs=new ImageAttributes()){
                            var matrix=new ColorMatrix();matrix.Matrix33=layer.Opacity;attrs.SetColorMatrix(matrix);
                            scene.DrawImage(part,area,0,0,part.Width,part.Height,GraphicsUnit.Pixel,attrs);
                        }
                        layer.Draws++;
                    }
                }
                scene.Flush();
                using(var payload=new MemoryStream()){
                    bitmap.Save(payload,ImageFormat.Png);
                    Head(stream,new{ok=true,width=w,height=h,state=engine.State()});
                    payload.WriteTo(stream);
                }
            }
        }
        static void Head(Stream stream,object obj){
            var head=Encoding.UTF8.GetBytes(V.Json().Serialize(obj)+"\n");
            stream.Write(head,0,head.Length);
        }
        [STAThread] static int Main(){
            if(!Console.IsInputRedirected||!Console.IsOutputRedirected)return 2;
            int index=-1;
            using(var stream=Console.OpenStandardOutput()){
                try{
                    string line;
                    using(var r=new StreamReader(Console.OpenStandardInput(),new UTF8Encoding(false,true),false,16384))line=Channel.One(r);
                    var body=V.Load(line);body.Known("width height scale frame_ms actions");
                    int w=body.I("width",960,32,8192),h=body.I("height",540,32,8192);
                    V.Need((long)w*h<=10500000,"preview pixel budget exceeded");
                    int ms=body.I("frame_ms",7500,0,600000);
                    var display=new Display(w,h,body.F("scale",1,.5f,4));
                    using(var e=new Engine(display,ignored=>{})){
                        int last=0;
                        foreach(var item in body.List("actions",1,250)){
                            index++;
                            var p=V.Obj(item);
                            int at=p.I("at_ms",last,last,600000);p.Remove("at_ms");
                            V.Need(at<=ms,"actions must be scheduled at or before frame_ms");
                            if(at!=last)Advance(e,at);
                            last=at;
                            V.Need(new[]{"ui","ink","visual","visual_frame","visual_stop","reflow","move","patch","append","write","stroke","undo","remove","clear","asset","define","release"}.Contains(p.Key("op")),"invalid preview op");
                            e.Dispatch(p);
                        }
                        Advance(e,ms);Render(e,w,h,stream);
                    }
                    return 0;
                }catch(Exception ex){
                    Head(stream,new{ok=false,index=index,error=ex is Bad?ex.Message:ex.GetType().Name});
                    return 1;
                }
            }
        }
    }
}
#endif

