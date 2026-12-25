using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Drawing;
using System.Drawing.Imaging;
using System.Drawing.Drawing2D;
using System.Drawing.Text;
using System.Linq;
using System.Windows.Forms;
using Map=System.Collections.Generic.Dictionary<string,object>;

namespace DesktopCanvas {
    static class Win {
        [StructLayout(LayoutKind.Sequential,Pack=1)] internal struct Blend {internal byte Op,Flags,Alpha,Format;}
        [StructLayout(LayoutKind.Sequential)] internal struct Info {
            internal int Size,Width,Height;
            internal ushort Planes,Bits;
            internal int Compression,ImageSize,Xppm,Yppm,Used,Important;
        }
        [DllImport("user32.dll",SetLastError=true)] internal static extern bool UpdateLayeredWindow(IntPtr window,IntPtr dc,ref Point dest,ref Size size,IntPtr src,ref Point p,int key,ref Blend blend,uint flags);
        [StructLayout(LayoutKind.Sequential)] internal struct Update {
            internal int Count;
            internal IntPtr DestDc,Dest,Extent,SourceDc,Source;
            internal int Key;
            internal IntPtr Blend;
            internal int Flags;
            internal IntPtr Dirty;
        }
        [StructLayout(LayoutKind.Sequential)] internal struct BoundsRect {internal int Left,Top,Right,Bottom;}
        [DllImport("user32.dll",SetLastError=true)] internal static extern bool UpdateLayeredWindowIndirect(IntPtr h,ref Update options);
        [DllImport("user32.dll",EntryPoint="SetWindowLongW",SetLastError=true)] internal static extern int Style(IntPtr h,int index,int value);
        [DllImport("user32.dll",EntryPoint="GetWindowLongW")] internal static extern int ReadStyle(IntPtr h,int index);
        [DllImport("gdi32.dll")] internal static extern IntPtr CreateCompatibleDC(IntPtr dc);
        [DllImport("gdi32.dll")] internal static extern IntPtr CreateDIBSection(IntPtr dc,ref Info info,uint usage,out IntPtr bits,IntPtr section,uint offset);
        [DllImport("gdi32.dll")] internal static extern IntPtr SelectObject(IntPtr dc,IntPtr obj);
        [DllImport("gdi32.dll")] internal static extern bool DeleteDC(IntPtr dc);
        [DllImport("gdi32.dll")] internal static extern bool DeleteObject(IntPtr obj);
        [DllImport("user32.dll")] internal static extern bool SetProcessDpiAwarenessContext(IntPtr v);
        [DllImport("user32.dll")] internal static extern IntPtr MonitorFromPoint(Point p,uint flags);
        [DllImport("shcore.dll")] internal static extern int GetDpiForMonitor(IntPtr monitor,int type,out uint x,out uint y);
        [DllImport("user32.dll")] internal static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int w,int t,uint flags);
        [DllImport("user32.dll")] internal static extern IntPtr GetForegroundWindow();
        [DllImport("user32.dll")] internal static extern IntPtr SetCapture(IntPtr h);
        [DllImport("user32.dll")] internal static extern IntPtr GetCapture();
        [DllImport("user32.dll")] internal static extern bool ReleaseCapture();
        [DllImport("user32.dll")] internal static extern bool RegisterHotKey(IntPtr h,int id,uint mod,uint key);
        [DllImport("user32.dll")] internal static extern bool UnregisterHotKey(IntPtr h,int id);
        [DllImport("user32.dll")] internal static extern IntPtr OpenInputDesktop(uint flags,bool inherit,uint rights);
        [DllImport("user32.dll")] internal static extern bool CloseDesktop(IntPtr h);
        [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern bool GetUserObjectInformation(IntPtr h,int index,System.Text.StringBuilder name,int size,out int needed);
        [DllImport("wtsapi32.dll",ExactSpelling=true)] static extern bool WTSQuerySessionInformationW(
            IntPtr server,int session,int kind,out IntPtr data,out int bytes);
        [DllImport("wtsapi32.dll")] static extern void WTSFreeMemory(IntPtr data);
        // x64 WTSINFOEXW level 1. The union is aligned to 8 bytes.
        static bool Unlocked(){
            IntPtr data;int bytes;
            if(!WTSQuerySessionInformationW(IntPtr.Zero,-1,25,out data,out bytes))return false;
            try{
                return data!=IntPtr.Zero&&bytes>=20&&Marshal.ReadInt32(data)==1
                    &&Marshal.ReadInt32(data,12)==0&&Marshal.ReadInt32(data,16)==1;
            }finally{if(data!=IntPtr.Zero)WTSFreeMemory(data);}
        }
        internal static bool Normal(){
            if(!Unlocked())return false;
            var h=OpenInputDesktop(0,false,1);if(h==IntPtr.Zero)return false;
            try{var s=new System.Text.StringBuilder(120);int n;return GetUserObjectInformation(h,2,s,240,out n)&&string.Equals(s.ToString(),"Default",StringComparison.OrdinalIgnoreCase);}
            finally{CloseDesktop(h);}
        }
    }
    sealed class Display {
        internal readonly int Id;
        internal readonly float Scale;
        internal readonly Rectangle Bounds,Work;
#if OFFLINE
        internal Display(int width,int height,float scale){Id=0;Scale=scale;Work=Bounds=new Rectangle(0,0,width,height);}
#endif
        internal Display(Screen s,int number){
            Id=number;Bounds=s.Bounds;Work=s.WorkingArea;
            var handle=Win.MonitorFromPoint(new Point(Bounds.X+1,Bounds.Y+1),2);
            uint x,y;Scale=Win.GetDpiForMonitor(handle,0,out x,out y)==0?x/96f:1f;
        }
        internal static Display[] Read(){
            return Screen.AllScreens.OrderByDescending(s=>s.Primary).ThenBy(s=>s.Bounds.Left).ThenBy(s=>s.Bounds.Top)
                .Select((s,i)=>new Display(s,i)).ToArray();
        }
        internal object Status(){
            return new{id=Id,scale=Scale,physical=V.Rect(Bounds),size=new[]{(int)(Bounds.Width/Scale),(int)(Bounds.Height/Scale)},
                work=new[]{(int)Math.Ceiling((Work.Left-Bounds.Left)/Scale),(int)Math.Ceiling((Work.Top-Bounds.Top)/Scale),
                    (int)Math.Floor(Work.Width/Scale),(int)Math.Floor(Work.Height/Scale)}};
        }
        internal Rectangle Pixels(RectangleF r,bool raw){
            float s=raw?1:Scale;
            var box=Rectangle.FromLTRB(Bounds.Left+(int)Math.Round(r.Left*s),Bounds.Top+(int)Math.Round(r.Top*s),
                Bounds.Left+(int)Math.Round(r.Right*s),Bounds.Top+(int)Math.Round(r.Bottom*s));
            V.Need(Bounds.Contains(box)&&box.Width>=3&&box.Height>=3,"rect must fit the chosen display, format [left,top,width,height]");
            V.Need((long)box.Width*box.Height<=10500000,"surface too large; split into smaller layers");
            return box;
        }
    }

    // One screen-sized premultiplied BGRA surface per active monitor.
    // Only this buffer has a screen-facing device context.
    sealed class Buffer:IDisposable {
        readonly IntPtr dc,dib,previous;
        readonly Bitmap canvas;
        internal readonly Graphics G;
        internal readonly Size Size;
        internal Buffer(Size size){
            Size=size;
            var info=new Win.Info{Size=Marshal.SizeOf(typeof(Win.Info)),Width=size.Width,Height=-size.Height,Planes=1,Bits=32};
            dc=Win.CreateCompatibleDC(IntPtr.Zero);
            IntPtr ptr;
            dib=Win.CreateDIBSection(dc,ref info,0,out ptr,IntPtr.Zero,0);
            if(dc==IntPtr.Zero||dib==IntPtr.Zero||ptr==IntPtr.Zero){Dispose();throw new Bad("cannot allocate layer bitmap");}
            previous=Win.SelectObject(dc,dib);
            canvas=new Bitmap(size.Width,size.Height,size.Width*4,PixelFormat.Format32bppPArgb,ptr);
            G=Graphics.FromImage(canvas);G.PageUnit=GraphicsUnit.Pixel;
            G.TextRenderingHint=TextRenderingHint.AntiAliasGridFit;
            G.SmoothingMode=SmoothingMode.AntiAlias;
            G.InterpolationMode=InterpolationMode.HighQualityBicubic;
            G.PixelOffsetMode=PixelOffsetMode.HighQuality;
            G.CompositingQuality=CompositingQuality.HighSpeed;
        }
        internal void Start(){
            G.ResetTransform();G.ResetClip();G.CompositingMode=CompositingMode.SourceOver;G.Clear(Color.Transparent);
        }
        internal unsafe bool SendRegion(IntPtr handle,Point origin,Rectangle rect){
            G.Flush(FlushIntention.Sync);
            var from=new Point(0,0);var size=Size;
            var area=new Win.BoundsRect{Left=rect.Left,Top=rect.Top,Right=rect.Right,Bottom=rect.Bottom};
            var mix=new Win.Blend{Alpha=255,Format=1};
            var update=new Win.Update{Count=Marshal.SizeOf(typeof(Win.Update)),SourceDc=dc,
                Source=(IntPtr)(&from),Dest=(IntPtr)(&origin),Extent=(IntPtr)(&size),Flags=2,Blend=(IntPtr)(&mix),Dirty=(IntPtr)(&area)};
            return Win.UpdateLayeredWindowIndirect(handle,ref update);
        }
        internal void Send(IntPtr handle,Point point,byte opacity){
            G.Flush(FlushIntention.Sync);Point from=Point.Empty;var size=Size;
            var mix=new Win.Blend{Alpha=opacity,Format=1};
            V.Need(Win.UpdateLayeredWindow(handle,IntPtr.Zero,ref point,ref size,dc,ref from,0,ref mix,2),"layer update failed");
        }
#if PROBE
        internal void Save(string file){G.Flush();canvas.Save(file,ImageFormat.Png);}
        internal Bitmap Copy(){G.Flush();return new Bitmap(canvas);}
#endif
        public void Dispose(){
            if(G!=null)G.Dispose();if(canvas!=null)canvas.Dispose();
            if(dc!=IntPtr.Zero&&previous!=IntPtr.Zero)Win.SelectObject(dc,previous);
            if(dib!=IntPtr.Zero)Win.DeleteObject(dib);if(dc!=IntPtr.Zero)Win.DeleteDC(dc);
        }
    }
    sealed class EscapeKey:NativeWindow,IDisposable {
        readonly Action dismiss;
        internal bool Active {get;private set;}
        internal EscapeKey(Action stop){
            dismiss=stop;
            var settings=new CreateParams{Parent=new IntPtr(-3)};
#if FIXTURE_KEY
            settings.Caption="DesktopCanvas.Eraser.Fixture";
#endif
            CreateHandle(settings);
        }
        internal void Enable(){
#if FIXTURE_KEY
            if(!Active)Active=Win.RegisterHotKey(Handle,59,0x4003,(uint)Keys.F23);
#else
            if(!Active)Active=Win.RegisterHotKey(Handle,59,0x4003,(uint)Keys.Back);
#endif
        }
        internal void Disable(){if(Active)Win.UnregisterHotKey(Handle,59);Active=false;}
        protected override void WndProc(ref Message m){
            if(m.Msg==0x312 && m.WParam.ToInt32()==59){dismiss();return;}base.WndProc(ref m);
        }
        public void Dispose(){Disable();DestroyHandle();}
    }
}
