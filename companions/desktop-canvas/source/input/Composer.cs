using System;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Runtime.InteropServices;
using System.Windows.Forms;
using System.Collections.Generic;
using System.Linq;
using System.IO;
using Map=System.Collections.Generic.Dictionary<string,object>;

namespace DesktopCanvas {
    sealed partial class Composer:Form {
        [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
        [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr h);
        static readonly Color Paper=Color.FromArgb(253,254,252),Ink=Color.FromArgb(25,56,57),
                              Accent=Color.FromArgb(9,109,96),Mild=Color.FromArgb(79,104,102),Mint=Color.FromArgb(229,242,236),
                              Warning=Color.FromArgb(161,69,33);
        readonly Channel link;
        readonly Draft draft;
        readonly Choice toggle,exit,hide,fresh,plus,provider,model,effort,voice,send,stop,more;
        readonly Label hint,keyHint;
        readonly ToolTip tip=new ToolTip{InitialDelay=300,ReshowDelay=60,AutoPopDelay=6000};
        readonly List<Choice> chips=new List<Choice>();
        readonly Extras extras=new Extras();
        readonly List<string> history=new List<string>();
        readonly Talk speech;
        readonly string hotkey;
        readonly float k;
        readonly int width;
        int cursor;
        string pendingDraft="",notice="",activity="";
        int counter,awaiting;
        bool active,busy,waiting,held,dragging,internalEdit,closed,custom,hasReply,suspended;
        readonly System.Diagnostics.Stopwatch elapsed=new System.Diagnostics.Stopwatch();
        readonly Timer pulse=new Timer{Interval=1000};
        string lastResult="";
        Point dragPointer,dragWindow,opening;
        IntPtr previous;
        ContextMenuStrip menu;
        string host;
        internal string Provider{get{return host;}}
        internal event Action StateChange;
        internal bool ActiveMode{get{return active;}}
        internal bool Generating{get{return busy;}}
        internal string HostName{get{return Native?"AgentSoul":host=="practice"?"本机试写":"外接宿主";}}
        internal string Status{get{return busy?(activity.Length==0?"正在准备":activity):active?"已开启":"已关闭";}}
        void ShowProgress(){
            string duration=elapsed.Elapsed.TotalHours>=1?elapsed.Elapsed.ToString(@"h\:mm\:ss"):elapsed.Elapsed.ToString(@"mm\:ss");
            string shortcuts=(hotkey.Length==0?"双击托盘图标呼出":hotkey+"  呼出")+(active?"      Ctrl+Alt+Backspace  "+(ClearMode=="turn"?"静默本轮":"只清画面"):"");
            keyHint.Text=picker?HostName+"   ·   会话选择":busy?Status+"   ·   "+duration:
                active&&lastResult.Length>0?lastResult+"   ·   "+duration:shortcuts;
            keyHint.ForeColor=busy?Accent:Mild;
        }
        int P(float n){return (int)Math.Round(k*n);}
        Rectangle Rect(float x,float y,float w,float h){return new Rectangle(P(x),P(y),P(w),P(h));}
        Font Face(int px,bool bold=false){return new Font("Microsoft YaHei UI",P(px),bold?FontStyle.Bold:FontStyle.Regular,GraphicsUnit.Pixel);}
        static Point Fit(Point p,Size s,Rectangle work){
            return new Point(Math.Max(work.Left,Math.Min(p.X,work.Right-s.Width)),Math.Max(work.Top,Math.Min(p.Y,work.Bottom-s.Height)));
        }
        Choice Add(string text,string desc,int font=13,bool bold=false){
            var b=new Choice{Text=text,AccessibleName=desc,Radius=P(14),ScaleFactor=k,Font=Face(font,bold),
                             BackColor=Paper,ForeColor=Ink,TabIndex=Controls.Count+1};
            tip.SetToolTip(b,desc);Controls.Add(b);return b;
        }
        void AttachDrag(Control anchor){
            anchor.Cursor=Cursors.SizeAll;
            anchor.MouseDown+=(s,e)=>{
                if(e.Button!=MouseButtons.Left||held)return;
                dragging=true;dragPointer=Cursor.Position;dragWindow=Location;anchor.Capture=true;
            };
            anchor.MouseMove+=(s,e)=>{
                if(!dragging||!anchor.Capture)return;
                var p=Cursor.Position;custom=true;
                Location=Fit(new Point(dragWindow.X+p.X-dragPointer.X,dragWindow.Y+p.Y-dragPointer.Y),Size,Screen.FromPoint(p).WorkingArea);
            };
            anchor.MouseUp+=(s,e)=>{
                bool moved=dragging&&Location!=dragWindow;
                dragging=false;anchor.Capture=false;if(moved)PersistLayout();draft.Focus();
            };
            anchor.MouseCaptureChanged+=(s,e)=>{if(!anchor.Capture)dragging=false;};
        }
        internal Composer(Channel channel,string key,string mode){
            link=channel;hotkey=key;host=mode;
            Text="Desktop Canvas";BackColor=Paper;AutoScaleMode=AutoScaleMode.None;
            FormBorderStyle=FormBorderStyle.None;StartPosition=FormStartPosition.Manual;
            TopMost=true;ShowInTaskbar=false;KeyPreview=true;DoubleBuffered=true;AllowDrop=true;
            var area=Screen.FromPoint(Cursor.Position).WorkingArea;
            Location=new Point(area.Left+area.Width/2,area.Top+area.Height/2);
            k=GetDpiForWindow(Handle)/96f;
            width=Math.Min(680,(int)Math.Floor(area.Width/k)-14);
            draft=new Draft{Multiline=true,WordWrap=true,AcceptsReturn=true,BorderStyle=BorderStyle.None,MaxLength=32000,
                ImeMode=ImeMode.NoControl,BackColor=Paper,ForeColor=Ink,Font=Face(17),TabIndex=0,AccessibleName="桌面对话输入",
                Ghost=DraftHint(),AllowDrop=true};
            Controls.Add(draft);
            toggle=Add("桌面交互","开启或关闭桌面交互",13,true);toggle.Switch=true;
            fresh=Add("新对话","开始新对话   Ctrl+N");
            more=Add("···","标注随动、清屏方式和复制回答",16,true);
            hide=Add("—","隐藏并保留草稿   Esc",15);exit=Add("×","退出桌面对话",19);
            keyHint=new Label{AutoSize=false,ForeColor=Mild,BackColor=Paper,Font=Face(12),TextAlign=ContentAlignment.MiddleLeft,AutoEllipsis=true};
            hint=new Label{AutoSize=false,ForeColor=Mild,BackColor=Paper,Font=Face(12),TextAlign=ContentAlignment.MiddleLeft,AutoEllipsis=true};
            Controls.AddRange(new Control[]{keyHint,hint});
            plus=Add("＋","添加图片或文件   Ctrl+O",18);
            provider=Add("","选择桌面宿主",13,true);model=Add("","选择模型");effort=Add("","调整思考深度");
            voice=Add("按住说","按住 F4 或鼠标听写，松开只填入草稿");
            send=Add("开启","开启桌面交互",14,true);send.ForeColor=Color.White;send.BackColor=Accent;send.Roll=Color.FromArgb(7,88,79);send.Radius=P(18);
            stop=Add("停止","停止当前输出，保留已显示的部分",13,true);stop.ForeColor=Warning;
            speech=new Talk(Note,Insert);InitSessions();
            pulse.Tick+=(s,e)=>{if(Visible&&busy)ShowProgress();};
            AttachDrag(this);AttachDrag(keyHint);AttachDrag(hint);
            toggle.Click+=(s,e)=>Switch();hide.Click+=(s,e)=>Conceal();exit.Click+=(s,e)=>Quit();
            fresh.Click+=(s,e)=>NewChat();more.Click+=(s,e)=>Options();
            plus.Click+=(s,e)=>Pick();provider.Click+=(s,e)=>Providers();
            model.Click+=(s,e)=>{if(HasList)OpenSessions();};
            effort.Visible=false;
            send.Click+=(s,e)=>{if(active)Submit();else Switch();};stop.Click+=(s,e)=>Cancel();
            voice.MouseDown+=(s,e)=>{if(e.Button==MouseButtons.Left)StartVoice();};
            voice.MouseUp+=(s,e)=>EndVoice();voice.MouseCaptureChanged+=(s,e)=>{if(!voice.Capture&&held)EndVoice();};
            KeyUp+=(s,e)=>{if(e.KeyCode==Keys.F4)EndVoice();};Deactivate+=(s,e)=>EndVoice();
            draft.OnPaste=PasteExtra;
            draft.TextChanged+=(s,e)=>{if(!internalEdit){cursor=history.Count;notice="";if(!busy)lastResult="";}LayoutInput();RefreshState();};
            DragEnter+=Dragging;draft.DragEnter+=Dragging;DragDrop+=Dropped;draft.DragDrop+=Dropped;
            FormClosing+=(s,e)=>{if(!closed){e.Cancel=true;Quit();}};
            LayoutInput();RefreshState();
        }
        void LayoutInput(){
            int old=Bottom;
            int rows=1;
            draft.Width=P(width-48);
            if(draft.TextLength>0)rows=draft.IsHandleCreated?1+draft.GetLineFromCharIndex(draft.TextLength):draft.Lines.Length;
            int limit=Math.Max(2,Math.Min(9,(int)(Screen.FromPoint(Location).WorkingArea.Height/k-220)/26));
            int lines=Math.Min(limit,Math.Max(2,rows));
            if(rows>limit&&draft.ScrollBars==ScrollBars.None)draft.ScrollBars=ScrollBars.Vertical;
            if(rows<=limit&&draft.ScrollBars!=ScrollBars.None)draft.ScrollBars=ScrollBars.None;
            int attachmentRows=(chips.Count+2)/3;
            int top=49+attachmentRows*35;
            int h=Math.Max(53,(int)Math.Ceiling((lines*draft.Font.Height+7)/k));
            int y=top+h+2;
            int height=y+75;
            if(picker){
                int available=(int)(Screen.FromPoint(Location).WorkingArea.Height/k);
                int wanted=Native&&!hasNext?Math.Max(2,Math.Min(6,directory.Count)):6;
                height=139+51*Math.Max(2,Math.Min(wanted,(available-170)/51));
            }
            int bottom=Height;ClientSize=new Size(P(width),P(height));
            if(Visible&&Height!=bottom)Location=Fit(new Point(Left,old-Height),Size,Screen.FromControl(this).WorkingArea);
            if(bottom!=Height||Region==null){
                var prev=Region;
                using(var shape=PaintUI.Rounded(ClientRectangle,P(21)))Region=new Region(shape);
                if(prev!=null)prev.Dispose();
            }
            toggle.Bounds=Rect(17,9,145,28);
            keyHint.Bounds=Rect(166,9,Math.Max(1,width-(HasList?295:384)),28);
            fresh.Bounds=Rect(width-188,9,70,28);more.Bounds=Rect(width-115,9,32,28);
            hide.Bounds=Rect(width-80,9,32,28);exit.Bounds=Rect(width-46,9,31,28);
            int chipWidth=(width-51)/3;
            for(int i=0;i<chips.Count;i++)chips[i].Bounds=Rect(21+i%3*(chipWidth+4),44+i/3*35,chipWidth,29);
            draft.Bounds=Rect(24,top,width-48,h);
            plus.Bounds=Rect(15,y,34,34);
            provider.Bounds=Rect(53,y,94,34);
            int gap=busy?73:10;
            int mw=HasList?Math.Max(45,width-338-gap):Math.Max(55,Math.Min(164,width-437-gap));
            model.Bounds=Rect(151,y,mw,34);
            effort.Bounds=Rect(155+mw,y,87,34);
            voice.Bounds=Rect(width-177-gap,y,76,34);
            stop.Bounds=Rect(width-153,y,60,34);
            send.Bounds=Rect(width-90,y-1,71,36);
            hint.Bounds=Rect(23,y+40,width-46,25);
            LayoutSessions(height);
            Invalidate();
        }
        void RefreshState(){
            if(closed||speech==null)return;
            bool ready=!waiting&&awaiting==0&&!selecting;
            string label=active?"已开":"已关";
            toggle.Checked=active;toggle.Enabled=ready;toggle.Text="桌面交互  "+label;
            toggle.ForeColor=active?Accent:Ink;toggle.Invalidate();
            plus.Enabled=ready&&extras.Files.Count<Extras.Max;fresh.Enabled=ready&&!busy&&!HasList;
            fresh.Visible=!HasList;more.Visible=!picker;
            draft.ReadOnly=awaiting>0;
            provider.Enabled=ready&&!active;provider.Text=HostName+(active?"":"  ﹀");
            provider.BackColor=active?Mint:Paper;provider.ForeColor=active?Accent:Ink;
            tip.SetToolTip(provider,active?"关闭桌面交互后可切换宿主":"选择桌面宿主");
            model.Visible=!picker&&HasList;
            model.Enabled=ready&&active;
            if(HasList){
                string labelText=threadLabel.Length>0?threadLabel:thread.Length>0?"AgentSoul · "+Suffix(thread):"选择会话";
                model.Text=(labelText.Length>14?labelText.Substring(0,13)+"…":labelText)+"  ﹀";
                model.AccessibleName="选择会话";
                tip.SetToolTip(model,"选择会话   Ctrl+L\n"+labelText);
                model.ForeColor=Accent;
            }
            send.Text=waiting?"稍候":active?busy?"接着问":"发送":"开启";
            send.Enabled=ready&&!speech.Active&&(!active||((!HasList||thread.Length>0)&&(!Native||!busy)&&(draft.Text.Trim().Length>0||extras.Files.Count>0)));send.Invalidate();
            send.BackColor=send.Enabled?Accent:Mint;
            send.AccessibleName=active?"发送消息":"开启桌面交互";
            tip.SetToolTip(send,Native&&busy?"本轮结束后发送，草稿会保留。":active?(busy?(HasList?"结束上次桌面输出，将本条发到所选会话。原任务继续。":"停止上一轮并发送这条消息"):"回车发送，Shift+回车换行"):"先开启，再发送。开启本身不会截图");
            stop.Visible=busy&&!picker;stop.Enabled=ready;
            voice.Text=speech.Active?"松开":"按住说";voice.Enabled=ready;
            ShowProgress();
            hint.Text=notice!=""?notice:active?Detail():"当前关闭，未取景。"+Detail();
            if(busy&&notice=="")hint.Text="Esc 收起输入框，Ctrl+Alt+Backspace 清屏。";
            hint.ForeColor=notice==""?Mild:Warning;
            if(StateChange!=null)StateChange();
        }
        protected override void OnPaint(PaintEventArgs e){
            base.OnPaint(e);
            var g=e.Graphics;g.SmoothingMode=SmoothingMode.AntiAlias;
            using(var pen=new Pen(Color.FromArgb(125,164,156),Math.Max(1,P(.9f))))
            using(var shape=PaintUI.Rounded(new RectangleF(P(.55f),P(.55f),Width-2*P(.7f),Height-2*P(.7f)),P(21))){
                g.DrawPath(pen,shape);pen.Color=Color.FromArgb(220,231,227);
                g.DrawLine(pen,P(22),Height-P(36),Width-P(22),Height-P(36));
                pen.StartCap=pen.EndCap=LineCap.Round;pen.Width=P(2);
                g.DrawLine(pen,Width/2-P(13),P(5),Width/2+P(13),P(5));
            }
        }
        internal void DesktopChanged(bool available){
            if(closed||suspended==!available)return;
            suspended=!available;
            if(!suspended)return;
            // Keep the tray icon and hotkey registered. Unlocking cannot submit or reopen a draft.
            previous=IntPtr.Zero;
            mediaWait=0;mediaNote="";
            if(menu!=null)menu.Close();
            EndVoice();
            if(Visible)Hide();
            link.Emit(new{ev="suspended"});
        }
        internal void Open(){
            if(closed||suspended||!Win.Normal())return;
            IntPtr h=Win.GetForegroundWindow();
            if(!Visible||(h!=Handle&&h!=IntPtr.Zero&&h!=previous&&!dragging&&!picker)){
                if(h!=Handle)previous=h;
                opening=Cursor.Position;
                var area=Screen.FromPoint(opening).WorkingArea;
                ContextOpen(area);
                if(!Visible){Show();link.Emit(new{ev="opened"});}
            }
            SetForegroundWindow(Handle);Activate();if(picker)search.Focus();else draft.Focus();
        }
        internal void Conceal(){
            if(!Visible)return;
            EndVoice();bool activated=Win.GetForegroundWindow()==Handle;
            Hide();if(activated&&previous!=IntPtr.Zero)SetForegroundWindow(previous);
            link.Emit(new{ev="hidden"});
        }
        internal void Quit(){
            if(closed)return;closed=true;link.Emit(new{ev="exit"});Dispose();
        }
        protected override void Dispose(bool disposing){
            if(disposing&&!IsDisposed){
                closed=true;
                pulse.Stop();pulse.Dispose();
                if(speech!=null)speech.Dispose();
                if(menu!=null)menu.Dispose();
                tip.Dispose();
            }
            base.Dispose(disposing);
        }
    }
}
