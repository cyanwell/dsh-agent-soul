using System;
using System.Drawing;
using System.Linq;
using System.Collections.Generic;
using System.Windows.Forms;
using Map=System.Collections.Generic.Dictionary<string,object>;
namespace DesktopCanvas {
    sealed partial class Composer {
        string thread="",threadLabel="";
        bool selecting,loadingThreads,picker,hasNext;
        int activeSeq;
        readonly List<Map> directory=new List<Map>();
        Draft search;
        ListBox sessions;
        Label sessionInfo;
        Choice refreshThreads,moreThreads,backToDraft;
        string listIssue="";
        Font rowFace,rowSmall;
        static string Suffix(string id){return id.Length>6?id.Substring(id.Length-6):id;}
        Map FindThread(string id){return directory.FirstOrDefault(x=>x.Str("id")==id);}
        void InitSessions(){
            search=new Draft{Multiline=false,WordWrap=false,BorderStyle=BorderStyle.None,MaxLength=120,Font=Face(16),
                ForeColor=Ink,BackColor=Paper,AccessibleName="搜索会话",Ghost="搜索会话名、项目或编号",Visible=false};
            sessions=new ListBox{DrawMode=DrawMode.OwnerDrawFixed,ItemHeight=P(51),IntegralHeight=false,BorderStyle=BorderStyle.None,
                BackColor=Paper,ForeColor=Ink,AccessibleName="AgentSoul 会话列表",Visible=false};
            sessionInfo=new Label{ForeColor=Mild,BackColor=Paper,Font=Face(12),TextAlign=ContentAlignment.MiddleLeft,AutoEllipsis=true,Visible=false};
            Controls.AddRange(new Control[]{search,sessions,sessionInfo});
            rowFace=Face(14,true);rowSmall=Face(12);
            sessions.Disposed+=(s,e)=>{rowFace.Dispose();rowSmall.Dispose();};
            refreshThreads=Add("刷新","刷新宿主会话列表");
            moreThreads=Add("加载更多","读取下一页会话");
            backToDraft=Add("返回输入","保留原会话和草稿");
            refreshThreads.Visible=moreThreads.Visible=backToDraft.Visible=false;
            refreshThreads.Click+=(s,e)=>RequestThreads(false);
            moreThreads.Click+=(s,e)=>RequestThreads(true);
            backToDraft.Click+=(s,e)=>CloseSessions();
            search.TextChanged+=(s,e)=>FilterThreads();
            sessions.DrawItem+=PaintRow;
            sessions.MouseClick+=(s,e)=>{
                int idx=sessions.IndexFromPoint(e.Location);
                if(e.Button==MouseButtons.Left&&idx>=0){sessions.SelectedIndex=idx;ChooseThread();}
            };
        }
        void PaintRow(object sender,DrawItemEventArgs e){
            if(e.Index<0||e.Index>=sessions.Items.Count)return;
            var row=(Map)sessions.Items[e.Index];
            bool current=thread==row.Str("id");
            bool chosen=e.Index==sessions.SelectedIndex;
            var bg=chosen?Mint:Paper;
            using(var b=new SolidBrush(bg))e.Graphics.FillRectangle(b,e.Bounds);
            int y=e.Bounds.Top,w=e.Bounds.Width;
            var flags=TextFormatFlags.Left|TextFormatFlags.VerticalCenter|TextFormatFlags.NoPadding|TextFormatFlags.EndEllipsis|TextFormatFlags.SingleLine|TextFormatFlags.NoPrefix;
            TextRenderer.DrawText(e.Graphics,row.Str("title"),rowFace,new Rectangle(P(13),y+P(4),w-P(177),P(23)),current?Accent:Ink,flags);
            string place=row.Str("project");
            string sub=row.B("create")?place:(place==""?"":place+"    /    ")+Suffix(row.Str("id"));
            TextRenderer.DrawText(e.Graphics,sub,rowSmall,new Rectangle(P(13),y+P(26),w-P(155),P(20)),Mild,flags);
            var right=flags|TextFormatFlags.Right;
            if(current||row.B("live")||row.B("recent")){
                string tag=current?"✓  已连接":row.B("live")?"进行中":"近期更新";
                TextRenderer.DrawText(e.Graphics,tag,rowSmall,new Rectangle(w-P(151),y+P(5),P(136),P(21)),current?Accent:Mild,right);
            }
            TextRenderer.DrawText(e.Graphics,row.Str("time"),rowSmall,new Rectangle(w-P(151),y+P(26),P(136),P(19)),Mild,right);
        }
        void RequestThreads(bool moreRows){
            if(loadingThreads||selecting||!active||!HasList)return;
            loadingThreads=true;listIssue="";
            if(!moreRows){
                hasNext=false;directory.Clear();sessions.Items.Clear();
            }
            PickerNote();
            link.Emit(new{ev="sessions",more=moreRows});
        }
        void PickerNote(){
            if(search==null)return;
            refreshThreads.Enabled=moreThreads.Enabled=!loadingThreads&&!selecting;
            backToDraft.Enabled=!selecting;
            moreThreads.Visible=picker&&hasNext;
            sessionInfo.Text=loadingThreads?"正在读取 AgentSoul 会话…":selecting?"正在连接…":
                listIssue.Length>0?listIssue:
                sessions.Items.Count==0&&search.Text.Trim().Length>0?"已加载的会话没有匹配项，试试其他关键词。":
                sessions.Items.Count==0?"暂无可选会话，请核对配对状态再刷新。":
                "共 "+sessions.Items.Count+" 条   ·   点击连接，或按 ↑ ↓ 选择后回车"+(busy?"   ·   切换会停止当前桌面输出":"");
        }
        void FilterThreads(bool preserve=false){
            if(search==null)return;
            string query=search.Text.Trim();
            var selectedRow=preserve?sessions.SelectedItem as Map:null;
            string wanted=selectedRow!=null?selectedRow.Str("id"):thread;
            sessions.BeginUpdate();
            try{
                sessions.Items.Clear();
                foreach(Map item in directory){
                    string key=item.Str("title")+" "+item.Str("project")+" "+item.Str("id");
                    if(query.Length==0||key.IndexOf(query,StringComparison.OrdinalIgnoreCase)>=0)sessions.Items.Add(item);
                }
                var row=FindThread(wanted);
                if(sessions.Items.Count>0)sessions.SelectedIndex=row!=null&&sessions.Items.Contains(row)?sessions.Items.IndexOf(row):selectedRow!=null?-1:0;
                if(sessions.SelectedIndex>=0)sessions.TopIndex=Math.Max(0,sessions.SelectedIndex-1);
            }finally{sessions.EndUpdate();}
            PickerNote();
        }
        void OpenSessions(){
            if(!active||!HasList||awaiting!=0||waiting||held||speech.Active)return;
            picker=true;notice="";search.Clear();FilterThreads();LayoutInput();RefreshState();search.Focus();
            if(!loadingThreads)RequestThreads(false);
        }
        void CloseSessions(){
            if(!picker)return;
            picker=false;LayoutInput();RefreshState();draft.Focus();
        }
        void ChooseThread(){
            if(selecting||loadingThreads||!picker||sessions.SelectedIndex<0)return;
            string id=((Map)sessions.SelectedItem).Str("id");
            // Re-selecting the same ID also confirms the host's current working directory.
            selecting=true;PickerNote();RefreshState();
            link.Emit(new{ev="select",id=id});
        }
        bool PickerKey(Keys key){
            if(search.Composing)return false;
            if(key==Keys.Escape){if(!selecting)CloseSessions();return true;}
            if(key==Keys.Enter){ChooseThread();return true;}
            if(key==Keys.Down||key==Keys.Up){
                if(sessions.Items.Count>0)sessions.SelectedIndex=Math.Max(0,Math.Min(sessions.Items.Count-1,sessions.SelectedIndex+(key==Keys.Down?1:-1)));
                return true;
            }
            return false;
        }
        void LayoutSessions(int height){
            search.Visible=sessions.Visible=sessionInfo.Visible=refreshThreads.Visible=backToDraft.Visible=picker;
            moreThreads.Visible=picker&&hasNext;
            draft.Visible=plus.Visible=provider.Visible=voice.Visible=send.Visible=hint.Visible=!picker;
            foreach(var chip in chips)chip.Visible=!picker;
            if(!picker)return;
            int x=170;
            keyHint.Bounds=Rect(x,9,Math.Max(1,width-86-x),28);
            search.Bounds=Rect(23,54,width-226,28);
            refreshThreads.Bounds=Rect(width-192,49,66,30);
            backToDraft.Bounds=Rect(width-123,49,104,30);backToDraft.BackColor=Mint;backToDraft.ForeColor=Accent;
            sessions.Bounds=Rect(15,92,width-30,height-139);
            sessionInfo.Bounds=Rect(22,height-37,width-149,32);
            moreThreads.Bounds=Rect(width-115,height-36,96,30);moreThreads.ForeColor=Accent;
        }
        bool ThreadCommand(Map p,string op){
            if(op=="target"){
                string id=p.Str("id","");
                selecting=false;
                if(p.B("error")){
                    listIssue=notice=p.Str("text","请刷新后重选。");PickerNote();RefreshState();return true;
                }
                if(id!=thread){cursor=0;history.Clear();pendingDraft="";hasReply=false;busy=false;lastResult="";pulse.Stop();elapsed.Reset();}
                thread=id;var row=FindThread(id);threadLabel=row==null?"":row.Str("title");
                if(row!=null&&p.Has("project"))row["project"]=p.Str("project");
                notice=p.Str("text","");CloseSessions();
            }else if(op=="loading"){loadingThreads=true;listIssue="";PickerNote();}
            else if(op=="sessions"){
                loadingThreads=false;listIssue=p.Str("text","");
                if(!p.B("append")){directory.Clear();threadLabel="";}
                foreach(var v in p.List("items",0,100).Select(V.Obj)){
                    var id=v.Str("id");if(FindThread(id)==null)directory.Add(v);
                }
                var cur=FindThread(thread);
                if(cur!=null)threadLabel=cur.Str("title");
                hasNext=p.B("more");FilterThreads(picker);
                if(!picker&&listIssue.Length>0)notice=listIssue;
            }else return false;
            LayoutInput();RefreshState();
            return true;
        }
    }
}
