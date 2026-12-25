using System;
using System.Text;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Windows.Forms;
using System.Runtime.InteropServices;
using System.Threading;
namespace DesktopCanvas {
    sealed class ComposerSession:ApplicationContext {
        readonly Channel pipe;
        readonly KeyPrompt key;
        readonly Control owner=new Control();
        readonly Composer form;
        readonly NotifyIcon tray;
        readonly Icon on,off;
        readonly EventWaitHandle raise;
        readonly System.Windows.Forms.Timer timer=new System.Windows.Forms.Timer{Interval=200};
        readonly ToolStripMenuItem mode,stop,page,mute;
        bool closed;
        [DllImport("user32.dll")] static extern bool DestroyIcon(IntPtr icon);
        static Icon TrayIcon(bool live){
            using(var bmp=new Bitmap(48,48))
            using(var g=Graphics.FromImage(bmp)){
                g.SmoothingMode=SmoothingMode.AntiAlias;
                using(var b=new SolidBrush(live?Color.FromArgb(14,116,102):Color.FromArgb(81,103,114))){
                    g.FillEllipse(b,0,0,47,47);g.FillEllipse(Brushes.White,9,9,28,28);
                    g.FillEllipse(b,17,4,25,25);g.FillEllipse(Brushes.Gold,30,12,7,7);
                }
                IntPtr raw=bmp.GetHicon();
                try{using(var src=Icon.FromHandle(raw))return (Icon)src.Clone();}
                finally{DestroyIcon(raw);}
            }
        }
        internal ComposerSession(EventWaitHandle signal,string host,bool trayOnly){
            raise=signal;var handle=owner.Handle;
            pipe=new Channel(s=>Post(()=>{try{form.Command(V.Load(s));}catch{form.Note("输入控制消息未能执行");}}),()=>Post(Finish));
            key=new KeyPrompt(()=>form.Open());
            form=new Composer(pipe,key.Shortcut,host);
            form.Disposed+=(s,e)=>Post(Finish);
            on=TrayIcon(true);off=TrayIcon(false);
            var menu=new ContextMenuStrip();
            menu.Items.Add("输入消息    "+key.Shortcut,null,(s,e)=>form.Open());
            mode=new ToolStripMenuItem("开启桌面交互",null,(s,e)=>{if(!form.ActiveMode)form.Open();else form.Switch();});
            stop=new ToolStripMenuItem("停止当前输出",null,(s,e)=>form.Cancel());
            page=new ToolStripMenuItem("只清当前画面",null,(s,e)=>form.Erase("page"));
            mute=new ToolStripMenuItem("清屏并静默本轮",null,(s,e)=>form.Erase("turn"));
            menu.Items.Add(mode);menu.Items.Add(page);menu.Items.Add(mute);menu.Items.Add(stop);menu.Items.Add(new ToolStripSeparator());
            menu.Items.Add("退出桌面对话",null,(s,e)=>form.Quit());
            tray=new NotifyIcon{Icon=off,ContextMenuStrip=menu,Text="Desktop Canvas",Visible=true};
            tray.MouseClick+=(s,e)=>{if(e.Button==MouseButtons.Left)form.Open();};
            form.StateChange+=Sync;Sync();
            pipe.Start();pipe.Emit(new{ev="ready",shortcut=key.Shortcut,host=host,clearMode=form.ClearMode});
            timer.Tick+=(s,e)=>{
                bool normal=Win.Normal();
                form.DesktopChanged(normal);
                if(raise.WaitOne(0)&&normal)form.Open();
            };
            timer.Start();if(!trayOnly||key.Shortcut.Length==0)Post(form.Open);
        }
        void Sync(){
            if(closed)return;
            var icon=form.ActiveMode?on:off;
            if(tray.Icon!=icon)tray.Icon=icon;
            string title="Canvas · "+form.HostName+" · "+form.Status;
            if(title.Length>59)title=title.Substring(0,59);
            if(tray.Text!=title)tray.Text=title;
            mode.Text=form.ActiveMode?"关闭桌面交互":"打开输入框并选择宿主";
            stop.Visible=form.Generating;
            page.Visible=mute.Visible=form.ActiveMode;
            page.ShortcutKeyDisplayString=form.ClearMode=="page"?"Ctrl+Alt+Backspace":"";
            mute.ShortcutKeyDisplayString=form.ClearMode=="turn"?"Ctrl+Alt+Backspace":"";
        }
        void Post(Action f){
            try{if(!closed)owner.BeginInvoke((MethodInvoker)(()=>{if(!closed)f();}));}catch(InvalidOperationException){}
        }
        void Finish(){
            if(closed)return;closed=true;timer.Stop();timer.Dispose();
            form.Dispose();key.Dispose();tray.Visible=false;tray.ContextMenuStrip.Dispose();tray.Dispose();
            on.Dispose();off.Dispose();pipe.Dispose();owner.Dispose();ExitThread();
        }
    }
    static class ComposerEntry {
        [STAThread] static int Main(string[] args){
            if(!Console.IsInputRedirected||!Console.IsOutputRedirected||args.Length<2||args.Length>3||args[0]!="--stdio"||
                !Composer.Supports(args[1]))return 2;
            Win.SetProcessDpiAwarenessContext(new IntPtr(-4));
            Application.EnableVisualStyles();Application.SetCompatibleTextRenderingDefault(false);
            if(!Win.Normal())return 3;
            bool created;
            string name=@"Local\DesktopCanvas3.Composer."+Application.StartupPath.ToUpperInvariant().GetHashCode().ToString("X8");
            using(var raise=new EventWaitHandle(false,EventResetMode.AutoReset,name,out created)){
                if(!created){
                    raise.Set();
                    using(var output=new System.IO.StreamWriter(Console.OpenStandardOutput(),new UTF8Encoding(false)))output.WriteLine("{\"ev\":\"raised\"}");
                    return 0;
                }
                Application.Run(new ComposerSession(raise,args[1],args.Length==3&&args[2]=="--tray"));return 0;
            }
        }
    }
}
