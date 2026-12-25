using System;
using System.Drawing;
using System.Windows.Forms;
using System.Collections.Generic;
using System.Linq;
using System.IO;
using Map=System.Collections.Generic.Dictionary<string,object>;
namespace DesktopCanvas {
    sealed partial class Composer {
        static string ClearPath{
            get{return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"DesktopCanvas-AgentSoul","clear-mode.txt");}
        }
        internal static string LoadClearMode(){
            try{return File.Exists(ClearPath)&&File.ReadAllText(ClearPath).Trim()=="turn"?"turn":"page";}
            catch{return "page";}
        }
        internal string ClearMode=LoadClearMode();
        internal string PageFollow="system";
        void SetPageFollow(string mode){
            if(mode==PageFollow)return;
            PageFollow=mode;
            link.Emit(new{ev="page_follow",mode=mode});
            Note(mode=="fixed"?"已固定现有画面，停止随动。":
                mode=="system"?"新标注将跟随系统元素。已停止局部比对。":
                "新标注将比对附近图案，仅在本机内存使用。退出程序后恢复系统跟随。");
        }
        void SetClearMode(string mode){
            ClearMode=mode;
            link.Emit(new{ev="clear_mode",mode=mode});
            try{
                Directory.CreateDirectory(Path.GetDirectoryName(ClearPath));
                File.WriteAllText(ClearPath,mode);
                Note("已记住清屏键设置。"+(mode=="page"?"下条消息抵达时重新取景。":"清屏后本轮不再显示。"));
            }catch{Note("清屏设置仅本次生效，无法保存。");}
        }
        internal void Erase(string mode){
            if(active&&!waiting&&awaiting==0)link.Emit(new{ev="erase",mode=mode,seq=activeSeq});
        }
        internal void Note(string text){
            if(closed||IsDisposed)return;
            if(InvokeRequired){BeginInvoke((Action<string>)Note,text);return;}
            notice=text??"";RefreshState();
        }
        void Insert(string text){
            if(closed||IsDisposed)return;
            if(InvokeRequired){BeginInvoke((Action<string>)Insert,text);return;}
            if(draft.TextLength-draft.SelectionLength+text.Length>draft.MaxLength){Note("一次最多输入 32,000 字符");return;}
            draft.SelectedText=text;draft.Focus();
        }
        void StartVoice(){
            if(held||awaiting>0||Win.GetForegroundWindow()!=Handle||!Win.Normal())return;
            held=true;speech.Start();
        }
        void EndVoice(){held=false;if(speech!=null)speech.Stop();}
        void RevealFiles(){
            foreach(var c in chips){Controls.Remove(c);tip.SetToolTip(c,null);c.Dispose();}
            chips.Clear();
            foreach(var file in extras.Files){
                string name=file.Str("name"),title=name.Length>14?name.Substring(0,7)+"…"+name.Substring(name.Length-6):name;
                var chip=Add(title+"    ×","移除  "+name,12);chip.BackColor=Mint;
                chip.Click+=(s,e)=>{if(awaiting==0){extras.Files.Remove(file);RevealFiles();draft.Focus();}};
                chips.Add(chip);
            }
            LayoutInput();RefreshState();
        }
        void Pick(){
            if(awaiting>0)return;
            using(var dialog=new OpenFileDialog{Multiselect=true,RestoreDirectory=true,Filter=Extras.Filter,Title="添加附件"}){
                if(dialog.ShowDialog(this)==DialogResult.OK)AddFiles(dialog.FileNames);
            }
            draft.Focus();
        }
        void AddFiles(string[] paths){
            if(awaiting>0)return;
            try{notice="";foreach(var file in paths)extras.AddFile(file);}
            catch(Exception ex){Note(ex is ArgumentException?ex.Message:"无法添加文件");}
            RevealFiles();
        }
        void PasteExtra(){
            if(awaiting>0)return;
            try{
                if(Clipboard.ContainsFileDropList()){AddFiles(Clipboard.GetFileDropList().Cast<string>().ToArray());return;}
                if(!Clipboard.ContainsImage())return;
                notice="";using(var img=Clipboard.GetImage())extras.AddImage(img);RevealFiles();
            }catch(Exception ex){Note(ex is ArgumentException?ex.Message:"没有读到剪贴板中的图片");}
        }
        void Dragging(object sender,DragEventArgs e){
            e.Effect=awaiting==0&&e.Data.GetDataPresent(DataFormats.FileDrop)?DragDropEffects.Copy:DragDropEffects.None;
        }
        void Dropped(object sender,DragEventArgs e){
            if(e.Data.GetDataPresent(DataFormats.FileDrop))AddFiles((string[])e.Data.GetData(DataFormats.FileDrop));
        }
        void Travel(int delta){
            if(history.Count==0||awaiting!=0)return;
            if(cursor==history.Count)pendingDraft=draft.Text;
            cursor=Math.Max(0,Math.Min(history.Count,cursor+delta));
            internalEdit=true;draft.Text=cursor<history.Count?history[cursor]:pendingDraft;
            internalEdit=false;draft.Select(draft.TextLength,0);draft.Focus();
        }
        void NewChat(){
            if(!fresh.Enabled)return;
            history.Clear();cursor=0;hasReply=false;pendingDraft="";link.Emit(new{ev="new"});
            Note("已开启新对话，草稿保留。发送后替换画面");draft.Focus();
        }
        void Choose(string title,Action act,bool current=false){
            var entry=new ToolStripMenuItem(title){Checked=current};
            entry.Click+=(s,e)=>{act();RefreshState();draft.Focus();};menu.Items.Add(entry);
        }
        void BeginOptions(){
            if(menu!=null)menu.Dispose();
            menu=new ContextMenuStrip{ShowCheckMargin=true,ShowImageMargin=false,Font=Face(13),BackColor=Paper,ForeColor=Ink};
        }
        void Pop(Choice b){menu.Show(b,new Point(0,-2),ToolStripDropDownDirection.AboveRight);}
        void Options(){BuildOptions();Pop(more);}
        internal ContextMenuStrip BuildOptions(){
            BeginOptions();
            if(history.Count>0)Choose("取回上条输入      Alt+↑",()=>Travel(-1));
            if(hasReply)Choose("复制本轮完整回答",()=>link.Emit(new{ev="copy"}));
            Choose("添加图片或文件    Ctrl+O",Pick);
            Choose("Shift+Enter 换行  ·  Esc 隐藏",()=>Note("拖动上沿可以移动输入框。按住 F4 听写，松开后可修改"));
            menu.Items.Add(new ToolStripSeparator());
            if(active){
                Choose("只清当前画面",()=>Erase("page"));
                Choose("清屏并静默本轮",()=>Erase("turn"));
            }
            var behavior=new ToolStripMenuItem("清屏键    Ctrl+Alt+Backspace");
            behavior.DropDownItems.Add(new ToolStripMenuItem("只清画面，下条消息重新排版",null,(s,e)=>SetClearMode("page")){Checked=ClearMode=="page"});
            behavior.DropDownItems.Add(new ToolStripMenuItem("清屏后本轮不再显示",null,(s,e)=>SetClearMode("turn")){Checked=ClearMode=="turn"});
            menu.Items.Add(behavior);
            var motion=new ToolStripMenuItem("标注随动");
            motion.DropDownItems.Add(new ToolStripMenuItem("跟随系统元素",null,(s,e)=>SetPageFollow("system")){Checked=PageFollow=="system"});
            motion.DropDownItems.Add(new ToolStripMenuItem("本机局部比对（持续读取标注附近像素）",null,(s,e)=>SetPageFollow("local")){
                Checked=PageFollow=="local",ToolTipText="适用于自绘页面和快速滚动。仅在本机比对，不存图，不发给宿主。"});
            motion.DropDownItems.Add(new ToolStripMenuItem("固定在屏幕上",null,(s,e)=>SetPageFollow("fixed")){Checked=PageFollow=="fixed"});
            menu.Items.Add(motion);
            menu.Items.Add(new ToolStripSeparator());
            ContextOptions();
            return menu;
        }
        void Providers(){
            if(active)return;
            BeginOptions();
            foreach(string name in ProvidersAvailable){
                Choose(ProviderTitle(name),()=>{
                    host=name;notice="";thread="";threadLabel="";listIssue="";
                    draft.Ghost=DraftHint();
                    draft.Invalidate();LayoutInput();
                },name==host);
            }
            Pop(provider);
        }
        internal void Switch(){
            if(waiting||awaiting>0||selecting)return;
            CloseSessions();
            waiting=true;notice="";RefreshState();
            link.Emit(new{ev="mode",enabled=!active,host=host});
        }
        internal void Cancel(){
            if(!busy)return;link.Emit(new{ev="stop"});
        }
        void Submit(){
            SubmitWithGesture(false);
        }
        void SubmitWithGesture(bool reverse){
            if(!active){Note("请先开启桌面交互");return;}
            if(picker||selecting)return;
            if(HasList&&thread.Length==0){OpenSessions();return;}
            if(awaiting>0||waiting||held||speech.Active||draft.Composing||Win.GetForegroundWindow()!=Handle||!Win.Normal())return;
            string value=draft.Text;
            if(value.Length>draft.MaxLength||(value.Trim().Length==0&&extras.Files.Count==0))return;
            var dest=new Point(Left+Width/2,Top+Height/2);
            awaiting=++counter;notice="";RefreshState();
            link.Emit(new{ev="input",seq=awaiting,text=value,host=host,thread=thread,
                theme=Theme,files=extras.Files.ToArray(),display_point=new[]{dest.X,dest.Y},pointer=new[]{opening.X,opening.Y}});
        }
        protected override bool ProcessCmdKey(ref Message m,Keys key){
            if(picker)return PickerKey(key)||base.ProcessCmdKey(ref m,key);
            if(draft.Composing)return base.ProcessCmdKey(ref m,key);
            if(active&&key==(Keys.Control|Keys.Shift|Keys.J)){TakeNote();return true;}
            if(active&&key==(Keys.Control|Keys.Shift|Keys.M)){RequestTime();return true;}
            if(HasList&&key==(Keys.Control|Keys.L)){OpenSessions();return true;}
            if(key==Keys.F4){StartVoice();return true;}
            if(key==Keys.Escape){Conceal();return true;}
            if(key==(Keys.Control|Keys.N)){NewChat();return true;}
            if(key==(Keys.Control|Keys.O)){Pick();return true;}
            if(key==(Keys.Alt|Keys.Up)||key==(Keys.Up)&&draft.TextLength==0){Travel(-1);return true;}
            if(key==(Keys.Alt|Keys.Down)){Travel(1);return true;}
            if(key==(Keys.Control|Keys.V)&&draft.Focused){
                try{if(Clipboard.ContainsFileDropList()||Clipboard.ContainsImage()){PasteExtra();return true;}}
                catch{Note("剪贴板正在使用中");return true;}
            }
            if((key==Keys.Enter||key==(Keys.Control|Keys.Enter))&&draft.Focused){SubmitWithGesture(key==(Keys.Control|Keys.Enter));return true;}
            if(key==(Keys.Shift|Keys.Enter)&&draft.Focused){if(!draft.ReadOnly)Insert(Environment.NewLine);return true;}
            return base.ProcessCmdKey(ref m,key);
        }
        internal void Command(Map p){
            var op=p.Key("op");
            if(op=="media_mark"){MediaResult(p);return;}
            if(ThreadCommand(p,op))return;
            if(op=="bound"){
                if(active&&Native&&p.I("seq",0,1,int.MaxValue)==activeSeq){
                    thread=p.Str("id",thread);threadLabel=p.Str("title","");
                    var current=FindThread(thread);
                    if(current!=null)threadLabel=current.Str("title",threadLabel);
                    if(picker)FilterThreads(false);
                    RefreshState();
                }
                return;
            }
            if(op=="show"){if(p.Has("draft"))CloseSessions();Open();if(p.Has("draft"))Insert(p.Str("draft","",32000));return;}
            if(op=="note"){Note(p.Str("text","",512));if(p.B("open"))Open();return;}
            if(op=="mode"){
                waiting=false;active=p.B("enabled");busy=false;notice=p.Str("text","",512);
                lastResult="";elapsed.Reset();pulse.Stop();
                if(active&&HasList){thread=p.Str("thread","");listIssue="";}
                if(!active){thread=threadLabel="";directory.Clear();sessions.Items.Clear();search.Clear();loadingThreads=false;hasNext=false;selecting=false;}
                if(!active){history.Clear();cursor=0;hasReply=false;pendingDraft="";ClearMemos();}
                draft.Focus();
            }
            if(op=="reject"||op=="accepted"){
                if(p.I("seq",0,1,int.MaxValue)!=awaiting)return;
                awaiting=0;notice=p.Str("text","",512);
                if(op=="accepted"){
                    // The user owns the visibility of the composer, including while the host reads the screen.
                    lastResult="";elapsed.Restart();pulse.Start();
                    activeSeq=counter;
                    if(draft.TextLength>0){history.Add(draft.Text);if(history.Count>64)history.RemoveAt(0);}
                    cursor=history.Count;pendingDraft="";busy=true;activity=p.Str("label","思考中");
                    hasReply=false;
                    {draft.Clear();extras.Files.Clear();RevealFiles();}
                    if(Visible&&Win.GetForegroundWindow()==Handle)draft.Focus();
                }else{Open();draft.Focus();}
            }
            if(op=="state"){
                busy=p.B("busy");activity=p.Str("label","");notice=p.Str("text","",512);
                // An explicitly continued, already submitted turn can precede the first local draft.
                if(!busy){
                    lastResult=notice.Length==0?"回答完成":"";
                    elapsed.Stop();pulse.Stop();
                }
                hasReply=p.B("copy",hasReply);
            }
            if(op=="prepare"){
                link.Emit(new{ev="prepared",ticket=p.Key("ticket"),bounds=Visible?new[]{Left,Top,Width,Height}:null});
                return;
            }
            if(op=="restore")return;
            if(op=="copy"){
                try{Clipboard.SetText(p.Str("text",null,750000));Note("完整回答已复制");}
                catch{Note("剪贴板不可用，请稍后再试");}
                return;
            }
            if(op=="close"){Quit();return;}
            LayoutInput();RefreshState();
        }
    }
}
