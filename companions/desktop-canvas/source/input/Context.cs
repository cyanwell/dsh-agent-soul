using System;
using System.IO;
using System.Drawing;
using System.Text;
using System.Globalization;
using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;
using System.Security.Cryptography;
using System.Runtime.InteropServices;
using System.Windows.Forms;
using Map=System.Collections.Generic.Dictionary<string,object>;

namespace DesktopCanvas {
    // Only a salted application identifier, normalized coordinates and the chosen theme persist.
    static class Placement {
        [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window,out uint id);
        [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint access,bool inherit,uint id);
        [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)]
        static extern bool QueryFullProcessImageName(IntPtr process,uint flags,StringBuilder path,ref uint length);
        [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
        internal static string Folder{
            get{return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"DesktopCanvas-AgentSoul","positions");}
        }
        internal static string AppKey(IntPtr window,string root,bool create){
            if(window==IntPtr.Zero||(!create&&!Directory.Exists(root)))return "";
            uint id;
            if(GetWindowThreadProcessId(window,out id)==0||id==(uint)Process.GetCurrentProcess().Id)return "";
            IntPtr h=OpenProcess(0x1000,false,id);
            if(h==IntPtr.Zero)return "";
            try{
                var path=new StringBuilder(32768);uint length=(uint)path.Capacity;
                if(!QueryFullProcessImageName(h,0,path,ref length))return "";
                string key=Path.Combine(root,"key.dat");
                if(create&&!File.Exists(key)){
                    Directory.CreateDirectory(root);
                    var bytes=new byte[32];using(var random=RandomNumberGenerator.Create())random.GetBytes(bytes);
                    using(var f=File.Open(key,FileMode.CreateNew,FileAccess.Write,FileShare.None))f.Write(bytes,0,bytes.Length);
                }
                if(!File.Exists(key)||new FileInfo(key).Length!=32)return "";
                using(var mac=new HMACSHA256(File.ReadAllBytes(key))){
                    return BitConverter.ToString(mac.ComputeHash(Encoding.UTF8.GetBytes(path.ToString().ToUpperInvariant()))).Replace("-","");
                }
            }catch{return "";}finally{CloseHandle(h);}
        }
        static int Normalize(int n,int max){
            return max<=0?0:Math.Max(0,Math.Min(10000,(int)Math.Round(10000.0*n/max)));
        }
        internal static string Serialize(Rectangle b,Rectangle work,string theme){
            int x=Normalize(b.Left-work.Left,work.Width-b.Width),y=Normalize(b.Top-work.Top,work.Height-b.Height);
            return V.Json().Serialize(new{x=x,y=y,theme=theme??""});
        }
        internal static Point Restore(string data,Rectangle work,Size size,out string theme){
            var obj=V.Load(data);
            theme=obj.Str("theme","",64);
            return new Point(work.Left+(int)Math.Round(Math.Max(0,work.Width-size.Width)*obj.I("x",5000,0,10000)/10000.0),
                             work.Top+(int)Math.Round(Math.Max(0,work.Height-size.Height)*obj.I("y",10000,0,10000)/10000.0));
        }
    }
    sealed partial class Composer {
        readonly Dictionary<string,string> themes=ReadThemes();
        static Dictionary<string,string> ReadThemes(){
            var result=new Dictionary<string,string>{{"","自动"}};
            try{
                var data=File.ReadAllText(Path.Combine(V.Base,"themes.json"));
                foreach(var row in V.Load("{\"items\":"+data+"}").List("items",0,32).Select(V.Obj))
                    result[row.Key("id")]=row.Str("label",null,30);
            }catch{}
            return result;
        }
        string activeApp="",defaultTheme="",layoutTheme="";
        Point freeLocation;
        bool hasFreeLocation;
        internal string Theme{get{return layoutTheme;}}
        string LayoutFile{get{return Path.Combine(Placement.Folder,activeApp+".json");}}
        void ContextOpen(Rectangle area){
            if(activeApp.Length==0&&custom){freeLocation=Location;hasFreeLocation=true;}
            activeApp="";layoutTheme=defaultTheme;
            string selected=Placement.AppKey(previous,Placement.Folder,false);
            if(selected.Length>0){
                string file=Path.Combine(Placement.Folder,selected+".json");
                try{
                    if(File.Exists(file)&&new FileInfo(file).Length<=1024){
                        string skin;
                        Location=Fit(Placement.Restore(File.ReadAllText(file),area,Size,out skin),Size,area);
                        activeApp=selected;layoutTheme=themes.ContainsKey(skin)?skin:defaultTheme;
                        return;
                    }
                }catch{}
            }
            if(hasFreeLocation&&area.Contains(new Point(freeLocation.X+Width/2,freeLocation.Y+Height/2)))
                Location=Fit(freeLocation,Size,area);
            else Location=Fit(new Point(area.Left+(area.Width-Width)/2,area.Bottom-Height-P(64)),Size,area);
        }
        void PersistLayout(){
            if(activeApp.Length==0){freeLocation=Location;hasFreeLocation=custom;return;}
            try{
                var area=Screen.FromControl(this).WorkingArea;
                string tmp=LayoutFile+"."+Guid.NewGuid().ToString("N")+".tmp";
                try{
                    File.WriteAllText(tmp,Placement.Serialize(Bounds,area,layoutTheme));
                    if(File.Exists(LayoutFile))File.Replace(tmp,LayoutFile,null);
                    else File.Move(tmp,LayoutFile);
                }finally{if(File.Exists(tmp))File.Delete(tmp);}
            }catch{activeApp="";Note("未能保存这份布局，本次仍然可用。");}
        }
        void ToggleLayout(){
            if(activeApp.Length!=0){
                try{File.Delete(LayoutFile);}
                catch{Note("未能移除这份布局，请检查目录权限。");return;}
                activeApp="";layoutTheme=defaultTheme;custom=hasFreeLocation;
                if(custom)Location=Fit(freeLocation,Size,Screen.FromControl(this).WorkingArea);
                Note("已移除此应用的偏好。");return;
            }
            activeApp=Placement.AppKey(previous,Placement.Folder,true);
            if(activeApp.Length==0){Note("请先切到目标应用，再用快捷键呼出输入框。");return;}
            PersistLayout();
            if(activeApp.Length!=0)Note("已记住这个应用的输入框位置与画笺。拖动上沿可更新位置。");
        }
        void ChangeTheme(string key){
            if(!themes.ContainsKey(key))return;
            layoutTheme=key;
            if(activeApp.Length==0)defaultTheme=key;
            else PersistLayout();
            Note("下次输出使用「"+themes[key]+"」。宿主仍可为单个模块改换画笺。");
        }
        void ContextOptions(){
            var theme=new ToolStripMenuItem("默认画笺    ·    "+themes[layoutTheme]);
            foreach(var entry in themes){
                string key=entry.Key;
                theme.DropDownItems.Add(new ToolStripMenuItem(entry.Value,null,(s,e)=>ChangeTheme(key)){Checked=layoutTheme==key});
            }
            string gallery=Path.Combine(V.Base,"gallery.html");
            if(File.Exists(gallery)){
                theme.DropDownItems.Add(new ToolStripSeparator());
                theme.DropDownItems.Add(new ToolStripMenuItem("浏览素材和调用示例 ↗",null,(s,e)=>{
                    try{Process.Start(new ProcessStartInfo(gallery){UseShellExecute=true});}
                    catch{Note("无法打开素材册，请检查默认浏览器。");}
                }));
            }
            menu.Items.Add(theme);
            var pin=new ToolStripMenuItem(activeApp.Length>0?"忘记此应用的布局":"为当前应用记住位置和画笺",null,(s,e)=>ToggleLayout()){
                ToolTipText="按呼出前的应用保存。只在本机保留带随机密钥的应用摘要、相对位置和画笺，不记录标题。"};
            menu.Items.Add(pin);
            MemoOptions();
        }

        readonly List<string> notes=new List<string>();
        readonly Stopwatch since=new Stopwatch();
        string mediaNote="";
        int mediaId,mediaWait;
        void ClearMemos(){
            notes.Clear();mediaNote="";mediaWait=0;since.Reset();
        }
        string SelectedNote(){
            var value=draft.SelectedText.Trim();
            if(value.Length>700){Note("每条手记最多 700 字，请缩短选区。");return null;}
            return value;
        }
        void KeepNote(string stamp,string text){
            if(text==null)return;
            if(notes.Count>=20){Note("已经有 20 条手记，请整理到草稿后再清空。");return;}
            string entry="["+stamp+"]"+(text.Length>0?" "+text:"");
            notes.Add(entry);
            Note("已记下 "+stamp+"   ·   在「随手记」中插入草稿，断开连接后清空。");
        }
        void TakeNote(){
            if(!active||draft.Composing||picker)return;
            var t=since.Elapsed;
            string stamp=since.IsRunning?"+"+((int)t.TotalHours).ToString("00")+t.ToString(@"\:mm\:ss"):DateTime.Now.ToString("HH:mm:ss");
            KeepNote(stamp,SelectedNote());
        }
        void RequestTime(){
            if(!active||draft.Composing||picker||mediaWait!=0)return;
            var text=SelectedNote();if(text==null)return;
            mediaNote=text;mediaWait=++mediaId;
            link.Emit(new{ev="media_mark",seq=mediaWait});
            Note("读取一次系统当前播放时间…");
        }
        void MediaResult(Map data){
            if(!active||mediaWait==0||data.I("seq",0,1,int.MaxValue)!=mediaWait)return;
            string text=mediaNote;mediaNote="";mediaWait=0;
            var stamp=data.Str("stamp","",32);
            if(stamp.Length==0){Note("此播放器没有可用的时间轴，可改用手动计时。");return;}
            KeepNote("播放 "+stamp,text);
        }
        void InsertNote(string text){
            if(!active||picker||draft.ReadOnly||draft.Composing)return;
            int at=draft.SelectionStart+draft.SelectionLength;
            string value=(at>0&&draft.Text[at-1]!='\n'?Environment.NewLine:"")+text+Environment.NewLine;
            if(draft.TextLength+value.Length>draft.MaxLength){Note("草稿空间不足，请分次插入。");return;}
            draft.Select(at,0);Insert(value);draft.ScrollToCaret();
        }
        void MemoOptions(){
            var list=new ToolStripMenuItem("随手记    ·    "+notes.Count){Enabled=active};
            list.ToolTipText="只保存在本次桌面连接中。点选后插入草稿，发送前可修改。";
            list.DropDownItems.Add(new ToolStripMenuItem("记下选区或时间    Ctrl+Shift+J",null,(s,e)=>TakeNote()));
            list.DropDownItems.Add(new ToolStripMenuItem("记下播放时间    Ctrl+Shift+M",null,(s,e)=>RequestTime()){
                Enabled=mediaWait==0,ToolTipText="仅此一次读取系统当前播放器的进度，不取标题、画面和音频。"});
            list.DropDownItems.Add(new ToolStripMenuItem(since.IsRunning?"结束手动计时":"从现在开始计时",null,(s,e)=>{
                if(since.IsRunning){since.Reset();Note("已结束手动计时。");}
                else{since.Restart();Note("已开始计时。按 Ctrl+Shift+J 记下经过时间。");}
            }));
            if(notes.Count>0){
                list.DropDownItems.Add(new ToolStripSeparator());
                list.DropDownItems.Add(new ToolStripMenuItem("全部插入草稿",null,(s,e)=>InsertNote(string.Join(Environment.NewLine,notes))));
                foreach(string item in notes){
                    string text=item.Replace('\r',' ').Replace('\n',' ');
                    if(text.Length>34)text=text.Substring(0,char.IsHighSurrogate(text[33])?33:34)+"…";
                    list.DropDownItems.Add(new ToolStripMenuItem(text.Replace("&","&&"),null,(s,e)=>InsertNote(item)));
                }
                list.DropDownItems.Add(new ToolStripSeparator());
                list.DropDownItems.Add(new ToolStripMenuItem("清空手记并停止计时",null,(s,e)=>{ClearMemos();Note("手记已清空。");}));
            }
            menu.Items.Add(list);
        }
    }
}
