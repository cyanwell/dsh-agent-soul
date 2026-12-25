#if !OFFLINE
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Linq;
using System.Windows.Forms;
using Map=System.Collections.Generic.Dictionary<string,object>;

namespace DesktopCanvas {
    // A local controller for trying the production motion and paint paths
    // alongside an older tray. No conversation, capture request, model or IPC.
    sealed class FollowTrial:Form {
        readonly Engine engine;
        readonly Timer tick=new Timer{Interval=18};
        readonly Label message=new Label();
        readonly CheckBox local=new CheckBox();
        readonly Button add=new Button(),clear=new Button();
        readonly string[] colors={"#E05A2C","#068475","#3B65B1","#A44783","#91500B","#136D82"};
        bool markKey,clearKey;
        long due,refresh;
        int count;
        string latest;
        float scale;
        int S(double n){return (int)Math.Round(n*scale);}
        protected override bool ShowWithoutActivation{get{return true;}}
        internal FollowTrial(){
            engine=new Engine(p=>{},true);
            var monitor=Screen.FromPoint(Cursor.Position);
            scale=engine.Displays.First(d=>d.Bounds==monitor.Bounds).Scale;
            AutoScaleMode=AutoScaleMode.None;FormBorderStyle=FormBorderStyle.FixedToolWindow;
            Text="Canvas  ·  试用标注随动";TopMost=true;MaximizeBox=MinimizeBox=false;
            BackColor=Color.FromArgb(247,250,249);ForeColor=Color.FromArgb(23,53,59);
            Font=new Font("Microsoft YaHei UI",S(13),FontStyle.Regular,GraphicsUnit.Pixel);
            StartPosition=FormStartPosition.Manual;ClientSize=new Size(S(342),S(172));
            Location=new Point(monitor.WorkingArea.Right-Width-S(24),monitor.WorkingArea.Top+S(60));
            var title=new Label{Text="将鼠标移到文字或图标上",AutoSize=false,Font=new Font(Font,FontStyle.Bold)};
            title.SetBounds(S(16),S(12),S(314),S(22));
            message.SetBounds(S(16),S(37),S(312),S(42));message.ForeColor=Color.FromArgb(64,91,99);
            local.SetBounds(S(16),S(81),S(317),S(29));
            local.Text="本机局部比对（持续读取标注附近像素）";
            add.SetBounds(S(16),S(120),S(150),S(36));clear.SetBounds(S(176),S(120),S(150),S(36));
            foreach(var button in new[]{add,clear}){
                button.FlatStyle=FlatStyle.Flat;button.FlatAppearance.BorderSize=0;button.Cursor=Cursors.Hand;
            }
            add.Text="3 秒后标注";add.ForeColor=Color.White;add.BackColor=Color.FromArgb(10,111,95);
            clear.Text="清除试用标注";clear.BackColor=Color.FromArgb(226,236,234);
            Controls.AddRange(new Control[]{title,message,local,add,clear});
            add.Click+=(s,e)=>{due=due==0?V.Now+3000:0;add.Text=due==0?"3 秒后标注":"取消倒计时";refresh=0;};
            clear.Click+=(s,e)=>Erase();
            local.CheckedChanged+=(s,e)=>{
                Erase();engine.Motion.Configure(local.Checked?"local":"system",engine.Items);
                Say(local.Checked?"图案仅在本机内存中比对。新标注生效，关闭试用即停止。":"已改用系统元素，停止局部比对。");
            };
            Shown+=(s,e)=>{
                markKey=Win.RegisterHotKey(Handle,101,0x4003,(uint)Keys.D8);
                clearKey=Win.RegisterHotKey(Handle,102,0x4003,(uint)Keys.D9);
                Say(HelpText());tick.Start();
            };
            tick.Tick+=(s,e)=>UpdateTrial();
            Microsoft.Win32.SystemEvents.SessionSwitch+=SuspendTrial;
            Microsoft.Win32.SystemEvents.DisplaySettingsChanged+=ChangeMonitors;
        }
        string HelpText(){
            return (markKey?"Ctrl + Alt + 8 画圈。":"点「3 秒后标注」，再移到目标。")+
                (clearKey?"Ctrl + Alt + 9 清除。":"点击按钮可清除。")+"\n只在本机运行，不连接会话。";
        }
        void SuspendTrial(object sender,Microsoft.Win32.SessionSwitchEventArgs e){
            if(e.Reason!=Microsoft.Win32.SessionSwitchReason.SessionLock&&e.Reason!=Microsoft.Win32.SessionSwitchReason.RemoteDisconnect)return;
            ChangeMonitors(sender,e);
        }
        void ChangeMonitors(object sender,EventArgs e){
            try{if(IsHandleCreated&&!IsDisposed)BeginInvoke((Action)Close);}catch(InvalidOperationException){}
        }
        void Say(string text){message.Text=text;refresh=V.Now+1700;}
        void Erase(){
            latest=null;count=0;due=0;add.Text="3 秒后标注";engine.Clear();Say(HelpText());
        }
        void UpdateTrial(){
            if(due!=0){
                long left=due-V.Now;
                if(left<=0)Mark(Cursor.Position);
                else message.Text="请将鼠标停在目标上，"+((left+999)/1000)+" 秒后画圈。";
            }
            tick.Interval=engine.Items.Count>0?15:80;
            if(engine.Items.Count>0)engine.Frame();
            if(engine.Paused){Close();return;}
            if(V.Now<refresh||due!=0)return;
            refresh=V.Now+220;
            Layer last;
            if(latest==null||!engine.Items.TryGetValue(latest,out last)){message.Text=HelpText();return;}
            string status;
            switch(last.FollowState){
                case "element":status="已绑定系统元素";break;
                case "scroll":status="已绑定滚动区域";break;
                case "local":status="本机比对中";break;
                case "lost":status="目标已失效，请重新标注";break;
                case "fixed":case "window":status="只能定位窗口，可换个目标";break;
                case "finding":status="正在定位";break;
                default:status="目标暂时不可见，已隐藏";break;
            }
            message.Text=count+" 处标注　·　"+status+"\n"+(markKey?"Ctrl + Alt + 8 继续标注。":"使用倒计时继续标注。")+
                (clearKey?"Ctrl + Alt + 9 清除。":"");
        }
        void Mark(Point p){
            due=0;add.Text="3 秒后标注";
            if(!Win.Normal()){Close();return;}
            if(Bounds.Contains(p)){Say("鼠标还在试用框上。请移到页面内容再标注。");return;}
            var screen=engine.Displays.FirstOrDefault(d=>d.Bounds.Contains(p));
            if(screen==null)return;
            if(count>=16){Say("已有 16 处标注，请先清除。");return;}
            var b=screen.Bounds;
            int x=Math.Min((int)(60*screen.Scale),Math.Min(p.X-b.Left,b.Right-p.X-1));
            int y=Math.Min((int)(23*screen.Scale),Math.Min(p.Y-b.Top,b.Bottom-p.Y-1));
            if(x<12||y<10){Say("目标靠近屏幕边缘，请移到文字中间。");return;}
            var pt=new[]{p.X,p.Y};
            var id="sample"+(count+1);
            try{
                engine.Motion.Prepare(engine,new Map{{"display",screen.Id},{"points",new[]{pt}}});
                engine.Dispatch(new Map{{"op","ink"},{"id",id},{"units","px"},{"display",screen.Id},{"ttl",0},
                    {"rect",new[]{p.X-b.Left-x,p.Y-b.Top-y,x*2,y*2}}});
                var points=new List<double[]>();
                for(int i=0;i<=44;i++){
                    double theta=-1.28+i*Math.PI/21;
                    points.Add(new[]{x+.919*x*Math.Cos(theta),y+.853*y*Math.Sin(theta)-.028*y*Math.Cos(theta),.27+.55*Math.Sin(i*Math.PI/44)});
                }
                engine.Dispatch(new Map{{"op","stroke"},{"id",id},{"path","circle"},{"points",points},{"width",3.5*screen.Scale},
                    {"brush","brush"},{"color",colors[count%colors.Length]},{"ms",265}});
                var obj=engine.Items[id];
                var item=new Map{{"id",id},{"serial",obj.Serial},{"point",pt}};
                engine.Motion.Attach(engine,new Map{{"items",new[]{item}}});
                count++;latest=id;refresh=0;
            }catch{
                if(engine.Items.ContainsKey(id))engine.Dispatch(new Map{{"op","remove"},{"id",id}});
                Say("此处暂时无法标注，请换个目标。");
            }
        }
        protected override void WndProc(ref Message m){
            if(m.Msg==0x312){
                if(markKey&&m.WParam.ToInt32()==101){Mark(Cursor.Position);return;}
                if(clearKey&&m.WParam.ToInt32()==102){Erase();return;}
            }
#if FIXTURE_KEY
            if(m.Msg==0x8311){
                var p=new Point(m.WParam.ToInt32(),m.LParam.ToInt32());
                if(Track.OwnedFixture(p))Mark(p);
                return;
            }
#endif
            base.WndProc(ref m);
        }
        protected override void OnFormClosed(FormClosedEventArgs e){
            Microsoft.Win32.SystemEvents.SessionSwitch-=SuspendTrial;
            Microsoft.Win32.SystemEvents.DisplaySettingsChanged-=ChangeMonitors;
            tick.Stop();tick.Dispose();
            if(markKey)Win.UnregisterHotKey(Handle,101);
            if(clearKey)Win.UnregisterHotKey(Handle,102);
            engine.Dispose();base.OnFormClosed(e);
        }
    }
}
#endif
