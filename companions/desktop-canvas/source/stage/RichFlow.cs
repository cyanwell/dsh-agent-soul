using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Text;
using System.Globalization;
using System.Linq;
using System.Text.RegularExpressions;
using Map=System.Collections.Generic.Dictionary<string,object>;

namespace DesktopCanvas {
    // Interpret only typographic markup. No HTML, commands or active URLs.
    // Reflow the unfinished paragraph on a delta and retain the reading position.
    sealed class RichFlow {
        enum Face { Body, Strong, Heading, Code, Inline, Quote, Bullet, Cell, Header }
        sealed class Typeface:IDisposable {
            internal readonly Dictionary<Face,Font> Set=new Dictionary<Face,Font>();
            internal readonly StringFormat Format=new StringFormat(StringFormat.GenericTypographic);
            internal Typeface(float size){
                foreach(Face f in Enum.GetValues(typeof(Face))){
                    bool mono=f==Face.Code||f==Face.Inline;
                    bool bold=f==Face.Heading||f==Face.Strong||f==Face.Bullet||f==Face.Header;
                    float ratio=f==Face.Heading?1.23f:mono?.96f:f==Face.Cell||f==Face.Header?.91f:1;
                    Set[f]=new Font(mono?"Consolas":"Microsoft YaHei UI",size*ratio,
                                    bold?FontStyle.Bold:FontStyle.Regular,GraphicsUnit.Pixel);
                }
                Format.FormatFlags=StringFormatFlags.MeasureTrailingSpaces|StringFormatFlags.NoWrap|StringFormatFlags.NoClip;
                Format.Trimming=StringTrimming.None;
            }
            public void Dispose(){foreach(var f in Set.Values)f.Dispose();Format.Dispose();}
        }
        sealed class Run {internal float X,W;internal Face Style;internal string Text;}
        sealed class Row {
            internal readonly List<Run> Runs=new List<Run>();
            internal float Height,Gap;
            internal bool Code,Quote,Rule;
        }
        readonly List<Row> lines=new List<Row>();
        readonly List<int> starts=new List<int>{0};
        readonly Map node;
        readonly RectangleF cell;
        readonly float em;
        bool follow=true,code,head;
        int page,stableIndex,stableRows;
        string source="";
        float[] columns;
        internal int Count {get{return starts.Count;}}
        internal float Bottom{get{return Count>1?float.MaxValue:cell.Y+lines.Sum(row=>row.Height+row.Gap);}}
        internal string Caption {get{return (page+1)+" / "+Count;}}
        internal RichFlow(Map part){
            node=part;em=part.F("size",16,5,330);cell=part.Box("rect");
            follow=node.Str("start","tail")=="tail";
        }
        internal object Info(){
            return new{slot=node.Str("text").Substring(1),rich=true,following=follow,page=page+1,pages=Count,
                       lines=lines.Count,characters=source.Length};
        }
        internal bool Navigate(string command){
            if(command=="page_first"){page=0;follow=false;}
            else if(command=="page_prev"){page=Math.Max(0,page-1);follow=false;}
            else if(command=="page_next"){page=Math.Min(Count-1,page+1);follow=false;}
            else if(command=="page_tail"){page=Count-1;follow=true;}
            else return false;
            return true;
        }
        static readonly Regex order=new Regex(@"^(\d{1,4}[.)、]|[-*+])\s+");
        static readonly Regex heading=new Regex(@"^#{1,6}\s+");
        static readonly Regex cellLine=new Regex(@"^:?-{2,}:?$");
        static readonly Regex inline=new Regex(@"(\*\*[^*\n]+\*\*|`[^`\n]+`)");
        const string EndMarks="。，：；、？！…）】》”’」』,.?!:;%)]";
        void Place(Graphics g,Typeface f,List<Row> rows,ref float x,float left,float right,string value,Face face,float height){
            Font font=f.Set[face];int pos=0;
            while(pos<value.Length){
                float inset=face==Face.Inline?em*.23f:0;
                float available=right-x-2*inset;
                if(available<em*.86f&&x>left){rows.Add(new Row{Height=height});x=left;continue;}
                int take=Math.Min(256,value.Length-pos);
                if(pos+take<value.Length&&char.IsLowSurrogate(value[pos+take]))take--;
                string slice=value.Substring(pos,take);
                float w=g.MeasureString(slice,font,PointF.Empty,f.Format).Width;
                bool wraps=w>available;
                // Keep a short emphasised term and its punctuation together.
                if(wraps&&pos==0&&x>left&&(face==Face.Strong||face==Face.Inline)&&w<.55f*(right-left)){
                    rows.Add(new Row{Height=height});x=left;continue;
                }
                if(w>available){
                    int[] bounds=StringInfo.ParseCombiningCharacters(slice);
                    int a=0,b=bounds.Length;
                    while(a+1<b){
                        int mid=(a+b)/2;
                        if(g.MeasureString(slice.Substring(0,bounds[mid]),font,PointF.Empty,f.Format).Width<=available)a=mid;
                        else b=mid;
                    }
                    if(a==0&&x>left){rows.Add(new Row{Height=height});x=left;continue;}
                    if(a==0)take=bounds.Length>1?bounds[1]:slice.Length;
                    else{
                        if(a>1&&EndMarks.IndexOf(slice[bounds[a]])>=0)a--;
                        if(face!=Face.Code && a>2 && char.IsLetterOrDigit(slice[bounds[a]])&&slice[bounds[a]]<128){
                            int cut=a;
                            while(cut>0&&a-cut<16&&slice[bounds[cut-1]]<128&&char.IsLetterOrDigit(slice[bounds[cut-1]]))cut--;
                            if(cut>0&&cut>=a/2)a=cut;
                        }
                        take=bounds[a];
                    }
                    slice=slice.Substring(0,take);
                    w=g.MeasureString(slice,font,PointF.Empty,f.Format).Width;
                }
                rows[rows.Count-1].Runs.Add(new Run{Text=slice,X=x+inset,W=w,Style=face});
                x+=w+2*inset;pos+=take;
                if(pos<value.Length&&(wraps||right-x<em*1.32f)){rows.Add(new Row{Height=height});x=left;}
            }
        }
        static bool TableRow(string s){
            return s.TrimStart().StartsWith("|",StringComparison.Ordinal)&&s.IndexOf('|',s.IndexOf('|')+1)>=0;
        }
        float[] TableWidths(Graphics g,Typeface f,string input,int start){
            float[] best=null;int row=0;
            while(start<input.Length&&row<96){
                int end=input.IndexOf('\n',start,Math.Min(4096,input.Length-start));
                if(end<0)end=Math.Min(input.Length,start+4096);
                string s=input.Substring(start,end-start);
                if(!TableRow(s))break;
                string[] cells=s.Trim().Trim('|').Split('|');
                if(cells.Length<2||cells.Length>6)break;
                if(best==null)best=new float[cells.Length];
                if(cells.Length!=best.Length)break;
                for(int i=0;i<cells.Length;i++){
                    string t=cells[i].Trim().Replace("**","");
                    if(!cellLine.IsMatch(t)){
                        float n=g.MeasureString(t,f.Set[row==0?Face.Header:Face.Cell],PointF.Empty,f.Format).Width;
                        best[i]=Math.Max(best[i],Math.Min(cell.Width,n+em*.85f));
                    }
                }
                start=end+1;row++;
            }
            if(best==null)return null;
            float min=Math.Min(em*3.15f,cell.Width/best.Length);
            float free=cell.Width-best.Length*min;
            float need=best.Sum(w=>Math.Max(0,w-min));
            for(int i=0;i<best.Length;i++)
                best[i]=min+Math.Max(0,best[i]-min)*Math.Min(1,free/Math.Max(1,need))+Math.Max(0,free-need)/best.Length;
            return best;
        }
        void Block(Graphics g,Typeface f,string s,ref bool fenced,ref bool header){
            s=s.TrimEnd('\r').Replace("\t","    ");
            if(s.TrimStart().StartsWith("```",StringComparison.Ordinal)){fenced=!fenced;header=false;return;}
            if(!fenced&&string.IsNullOrWhiteSpace(s)){
                if(lines.Count>0&&lines.Last().Runs.Count!=0)lines.Add(new Row{Height=em*.54f});
                header=false;return;
            }
            if(!fenced&&TableRow(s)){
                string[] cells=s.Trim().Trim('|').Split('|').Select(t=>t.Trim()).ToArray();
                if(cells.All(t=>cellLine.IsMatch(t))){header=true;return;}
                if(cells.Length>=2&&cells.Length<=6&&cell.Width/cells.Length>em*3.2f){
                    float offset=0;
                    var table=new List<Row>();
                    for(int k=0;k<cells.Length;k++){
                        float width=columns!=null&&columns.Length==cells.Length?columns[k]:cell.Width/cells.Length;
                        float left=offset+.15f*em,x=left;
                        offset+=width;
                        var col=new List<Row>{new Row{Height=1.55f*em}};
                        Place(g,f,col,ref x,left,offset-em*.28f,cells[k].Replace("**",""),header?Face.Cell:Face.Header,1.55f*em);
                        for(int i=0;i<col.Count;i++){
                            if(table.Count<=i)table.Add(new Row{Height=1.55f*em});
                            table[i].Runs.AddRange(col[i].Runs);
                        }
                    }
                    table.Last().Rule=true;lines.AddRange(table);header=true;return;
                }
            }
            header=false;
            Match title=heading.Match(s),bullet=order.Match(s);
            bool label=!fenced&&title.Success;
            bool quote=!fenced&&s.StartsWith("> ",StringComparison.Ordinal);
            bool listed=!fenced&&bullet.Success;
            if(label)s=s.Substring(title.Length);
            if(quote)s=s.Substring(2);
            float indent=listed?(bullet.Groups[1].Length==1?1.3f:Math.Max(2,bullet.Groups[1].Length*.7f))*em:
                         fenced||quote?.76f*em:0;
            float cursor=indent;
            float h=em*(label?1.92f:fenced?1.49f:1.68f);
            float edge=cell.Width-(fenced?.75f:.18f)*em;
            var rows=new List<Row>{new Row{Height=h,Gap=label?.26f*em:listed?.12f*em:0}};
            if(listed){
                string tag=bullet.Groups[1].Value;
                rows[0].Runs.Add(new Run{Style=Face.Bullet,Text=tag.Length==1?"•":tag,X=0});
                s=s.Substring(bullet.Length);
            }
            if(fenced)Place(g,f,rows,ref cursor,indent,edge,s,Face.Code,h);
            else{
              var tokens=inline.Split(s);
              for(int index=0;index<tokens.Length;index++){
                var token=tokens[index];
                if(token.Length==0)continue;
                bool strong=token.Length>=5&&token.StartsWith("**",StringComparison.Ordinal)&&token.EndsWith("**",StringComparison.Ordinal);
                bool mono=token.Length>=3&&token[0]=='`'&&token[token.Length-1]=='`';
                int pad=strong?2:mono?1:0;
                string value=token.Substring(pad,token.Length-2*pad);
                if(pad>0&&index+1<tokens.Length){
                    string next=tokens[index+1];int end=0;
                    while(end<next.Length&&EndMarks.IndexOf(next[end])>=0)end++;
                    if(end>0){value+=next.Substring(0,end);tokens[index+1]=next.Substring(end);}
                }
                Place(g,f,rows,ref cursor,indent,edge,value,
                      mono?Face.Inline:label?Face.Heading:strong?Face.Strong:quote?Face.Quote:Face.Body,h);
              }
            }
            foreach(Row r in rows){r.Code=fenced;r.Quote=quote;}
            lines.AddRange(rows);
        }
        internal void Update(string text){
            if(source==text)return;
            if(!text.StartsWith(source,StringComparison.Ordinal)){
                lines.Clear();stableIndex=stableRows=page=0;code=head=false;follow=node.Str("start","tail")=="tail";
            }
            if(lines.Count>stableRows)lines.RemoveRange(stableRows,lines.Count-stableRows);
            int pos=stableIndex,tableRows=0;
            bool inCode=code,inTable=head;
            using(var bmp=new Bitmap(1,1))
            using(var g=Graphics.FromImage(bmp))
            using(var f=new Typeface(em)){
                g.PageUnit=GraphicsUnit.Pixel;g.TextRenderingHint=TextRenderingHint.AntiAliasGridFit;
                while(pos<text.Length){
                    int end=text.IndexOf('\n',pos,Math.Min(text.Length-pos,4096));
                    bool newline=end>=0;
                    if(!newline)end=Math.Min(text.Length,pos+4096);
                    if(end<text.Length&&char.IsLowSurrogate(text[end]))end--;
                    string piece=text.Substring(pos,end-pos);
                    bool table=!inCode&&TableRow(piece);
                    if(table&&tableRows++==0)columns=TableWidths(g,f,text,pos);
                    if(!table)tableRows=0;
                    Block(g,f,piece,ref inCode,ref inTable);
                    pos=end+(newline?1:0);
                    if((newline||pos<text.Length)&&(!table||tableRows>=96)){
                        stableIndex=pos;stableRows=lines.Count;code=inCode;head=inTable;
                        tableRows=0;
                    }
                }
            }
            starts.Clear();starts.Add(0);
            // Pay for the navigation strip only when a second page really exists.
            float total=lines.Sum(row=>row.Height+row.Gap)-(lines.Count>0?lines[0].Gap:0);
            float limit=cell.Height-(total>cell.Height+.1f?node.F("footer",0,0,cell.Height):0);
            float y=0;
            for(int i=0;i<lines.Count;i++){
                Row row=lines[i];
                if(row.Runs.Count==0&&!row.Code&&y==0)continue;
                float gap=y==0?0:row.Gap;
                if(y>0&&y+gap+row.Height>limit+.1f){
                    if(row.Runs.Count==0&&!row.Code)continue;
                    starts.Add(i);y=gap=0;
                }
                y+=gap+row.Height;
            }
            source=text;page=follow?Count-1:Math.Min(page,Count-1);
        }
        internal void Draw(Graphics g,Look look){
            var state=g.Save();
            try{
                g.SetClip(cell,CombineMode.Intersect);float y=cell.Y;
                Color fg=look.BrushColor(node,"color","@text"),accent=look.BrushColor(node,"accent","@accent");
                Color soft=look.BrushColor(node,"soft","@soft"),line=look.BrushColor(node,"rule","@line");
                using(var f=new Typeface(em)){
                    int stop=page+1<Count?starts[page+1]:lines.Count;
                    for(int i=starts[page];i<stop;i++){
                        var row=lines[i];
                        if(y==cell.Y&&row.Runs.Count==0&&!row.Code)continue;
                        if(y>cell.Y)y+=row.Gap;
                        if(row.Code)PaintUI.Fill(g,new RectangleF(cell.X,y,cell.Width,row.Height+.2f),0,soft);
                        if(row.Quote)PaintUI.Fill(g,new RectangleF(cell.X,y,2,row.Height),1,accent);
                        if(row.Rule)PaintUI.Fill(g,new RectangleF(cell.X,y+row.Height-1,cell.Width,.65f),0,line);
                        foreach(var run in row.Runs){
                            var font=f.Set[run.Style];
                            float top=y+(row.Height-font.GetHeight(g))/2;
                            if(run.Style==Face.Inline)PaintUI.Fill(g,new RectangleF(cell.X+run.X-em*.18f,y+.16f*em,
                                run.W+.36f*em,row.Height-.32f*em),.26f*em,soft);
                            bool colored=run.Style==Face.Bullet||run.Style==Face.Strong||run.Style==Face.Header||run.Style==Face.Inline;
                            using(var brush=new SolidBrush(colored?accent:fg))
                                g.DrawString(run.Text,font,brush,new PointF(cell.X+run.X,top),f.Format);
                        }
                        y+=row.Height;
                    }
                }
            }finally{g.Restore(state);}
        }
    }
}
