using System;
using System.Drawing;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using Map=System.Collections.Generic.Dictionary<string,object>;

namespace DesktopCanvas {
    // Page boundaries belong to the text box in design units. Enlarging a module
    // scales that design, so a reader doesn't jump pages on a move or a DPI change.
    sealed class PageFlow {
        internal readonly string Slot;
        readonly Map part;
        readonly List<int> starts=new List<int>{0};
        string source="";
        int page;
        bool follow=true;
        internal PageFlow(Map node){
            part=node;Slot=node.Str("text").Substring(1);
        }
        internal int Page{get{return page;}}
        internal int Count{get{return starts.Count;}}
        internal bool Follow{get{return follow;}}
        internal string Caption{get{return (page+1)+" / "+starts.Count;}}
        internal string Visible(){
            int begin=starts[page];
            int end=page+1<starts.Count?starts[page+1]:source.Length;
            return source.Substring(begin,end-begin);
        }
        internal object Info(){
            return new{slot=Slot,page=page+1,pages=starts.Count,following=follow,offset=starts[page],length=Visible().Length};
        }
        internal bool Navigate(string command){
            if(command=="page_first"){page=0;follow=false;}
            else if(command=="page_prev"){page=Math.Max(0,page-1);follow=false;}
            else if(command=="page_next"){page=Math.Min(starts.Count-1,page+1);follow=false;}
            else if(command=="page_tail"){page=starts.Count-1;follow=true;}
            else return false;
            return true;
        }
        internal void Update(string text){
            if(text==source)return;
            if(!text.StartsWith(source,StringComparison.Ordinal)){
                starts.Clear();starts.Add(0);page=0;follow=true;
            }
            int at=starts.Last();
            var cell=part.Box("rect");
            using(var image=new Bitmap(1,1))
            using(var canvas=Graphics.FromImage(image))
            using(var face=PaintUI.Face(part,false))
            using(var fmt=new StringFormat(StringFormat.GenericTypographic)){
                canvas.PageUnit=GraphicsUnit.Pixel;
                canvas.TextRenderingHint=System.Drawing.Text.TextRenderingHint.AntiAliasGridFit;
                fmt.FormatFlags=StringFormatFlags.LineLimit;fmt.Trimming=StringTrimming.None;
                var dim=new SizeF(cell.Width-3,cell.Height-2);
                var bounds=StringInfo.ParseCombiningCharacters(text);
                while(at<text.Length){
                    int fitted,lines;
                    // A bounded slice keeps a pathological long stream affordable.
                    int end=Math.Min(text.Length,at+1600);
                    if(text[at]=='\n')end=Math.Min(end,at+120);
                    if(end<text.Length && char.IsLowSurrogate(text[end]))end--;
                    canvas.MeasureString(text.Substring(at,end-at),face,dim,fmt,out fitted,out lines);
                    if(at+fitted==text.Length)break;
                    int i=Array.BinarySearch(bounds,at+fitted);
                    if(i<0)i=~i-1;
                    int next=i>=0?bounds[i]:at;
                    if(next<=at){
                        int first=Array.BinarySearch(bounds,at);
                        if(first<0||first+1>=bounds.Length)break;
                        next=bounds[first+1];
                    }
                    at=next;starts.Add(at);
                    V.Need(starts.Count<=262144,"paged text exceeds slot budget");
                }
            }
            source=text;page=follow?starts.Count-1:Math.Min(page,starts.Count-1);
        }
    }
}

