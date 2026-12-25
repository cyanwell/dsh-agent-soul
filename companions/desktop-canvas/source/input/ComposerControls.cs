using System;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Runtime.InteropServices;
using System.Windows.Forms;
using System.IO;
using System.Collections.Generic;
using System.Linq;
using System.Drawing.Imaging;
using Map=System.Collections.Generic.Dictionary<string,object>;

namespace DesktopCanvas {
    sealed class Draft:TextBox {
        internal bool Composing;
        internal Action OnPaste;
        internal string Ghost;
        protected override void WndProc(ref Message m){
            if(m.Msg==0x10D)Composing=true;
            if(m.Msg==0x10E)Composing=false;
            if(m.Msg==0x302&&OnPaste!=null&&!Clipboard.ContainsText()){OnPaste();return;}
            base.WndProc(ref m);
            // WM_SETTEXT on a multiline Edit does not issue EN_CHANGE.
            if(m.Msg==12&&IsHandleCreated)OnTextChanged(EventArgs.Empty);
            if(m.Msg==15&&TextLength==0&&!Composing&&Ghost!=null){
                using(var g=Graphics.FromHwnd(Handle))
                    TextRenderer.DrawText(g,Ghost,Font,new Rectangle(4,0,Width-8,Height),Color.FromArgb(113,129,129),
                                          TextFormatFlags.NoPadding|TextFormatFlags.NoPrefix|TextFormatFlags.EndEllipsis);
            }
        }
    }
    sealed class Choice:Button {
        internal int Radius;
        internal bool Switch,Checked;
        internal float ScaleFactor;
        internal Color Active=Color.FromArgb(10,107,94);
        internal Color Roll=Color.FromArgb(232,240,238);
        internal Choice(){
            FlatStyle=FlatStyle.Flat;FlatAppearance.BorderSize=0;UseVisualStyleBackColor=false;Cursor=Cursors.Hand;
            TextAlign=ContentAlignment.MiddleCenter;UseMnemonic=false;DoubleBuffered=true;
        }
        protected override void OnPaint(PaintEventArgs e){
            var g=e.Graphics;g.SmoothingMode=SmoothingMode.AntiAlias;
            bool hover=Enabled&&ClientRectangle.Contains(PointToClient(Cursor.Position));
            int k=(int)Math.Round(ScaleFactor);
            g.Clear(Parent.BackColor);
            Color fill=hover?Roll:BackColor;
            PaintUI.Fill(g,ClientRectangle,Radius,fill);
            Rectangle r=ClientRectangle;
            if(Switch){
                float w=30*ScaleFactor,h=17*ScaleFactor,margin=2*ScaleFactor;
                float x=4*ScaleFactor,y=(Height-h)/2;
                PaintUI.Fill(g,new RectangleF(x,y,w,h),h/2,Checked?Active:Color.FromArgb(171,181,181));
                using(var b=new SolidBrush(Color.White))g.FillEllipse(b,x+margin+(Checked?w-h:0),y+margin,h-2*margin,h-2*margin);
                r.X=(int)(41*ScaleFactor);r.Width-=r.X;
            }
            TextRenderer.DrawText(g,Text,Font,r,Enabled||BackColor==Color.FromArgb(229,242,236)&&ForeColor!=Color.White?ForeColor:Color.FromArgb(125,144,140),
                TextFormatFlags.VerticalCenter|(Switch?TextFormatFlags.Left:TextFormatFlags.HorizontalCenter)|
                TextFormatFlags.EndEllipsis|TextFormatFlags.SingleLine|TextFormatFlags.NoPadding|TextFormatFlags.NoPrefix);
            if(Focused&&ShowFocusCues){
                r=ClientRectangle;r.Inflate(-2*k,-2*k);
                ControlPaint.DrawFocusRectangle(g,r,ForeColor,fill);
            }
        }
        protected override void OnMouseEnter(EventArgs e){base.OnMouseEnter(e);Invalidate();}
        protected override void OnMouseLeave(EventArgs e){base.OnMouseLeave(e);Invalidate();}
    }
    sealed class Extras {
        internal readonly List<Map> Files=new List<Map>();
        internal string[] Names {get{return Files.Select(x=>x.Str("name")).ToArray();}}
        internal const int Max=6;
        const int Payload=2900000;
        int count;
        internal const string Filter="支持的文件|*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.webp;*.pdf;*.docx;*.xlsx;*.txt;*.md;*.log;*.json;*.csv;*.py;*.js;*.html;*.ts;*.cs;*.xml;*.sql;*.yaml;*.toml|所有文件|*.*";
        internal void AddFile(string path){
            if(Files.Any(v=>v.Str("path","")==path))return;
            if(Files.Count>=Max)throw new ArgumentException("一次最多附带 6 个文件");
            if(String.IsNullOrEmpty(Path.GetFileName(path)))throw new ArgumentException("请选择文件");
            Files.Add(new Map{{"path",path},{"name",Path.GetFileName(path)}});
        }
        internal void AddImage(Image image){
            if(Files.Count>=Max)throw new ArgumentException("一次最多附带 6 个文件");
            if(image==null)throw new ArgumentException("没有读到图片");
            if((long)image.Width*image.Height>50000000)throw new ArgumentException("图片过大，请先缩小");
            int room=Payload-Files.Sum(d=>d.Str("png","",Payload).Length);
            if(room<32000)throw new ArgumentException("剪贴板图片过多，可改用文件附件");
            float factor=Math.Min(1,2048f/Math.Max(image.Width,image.Height));
            for(int attempt=0;attempt<6;attempt++){
                using(var bmp=new Bitmap(Math.Max(1,(int)(image.Width*factor)),Math.Max(1,(int)(image.Height*factor))))
                using(var g=Graphics.FromImage(bmp))
                using(var stream=new MemoryStream()){
                    g.InterpolationMode=InterpolationMode.HighQualityBicubic;
                    g.DrawImage(image,0,0,bmp.Width,bmp.Height);bmp.Save(stream,ImageFormat.Png);
                    if((stream.Length+2)/3*4<room){
                        count++;Files.Add(new Map{{"name","粘贴图片 "+count},{"png",Convert.ToBase64String(stream.ToArray())}});
                        return;
                    }
                }
                factor*=.75f;
            }
            throw new ArgumentException("剪贴板图片太大，可改用文件附件");
        }
    }
    sealed class KeyPrompt:NativeWindow,IDisposable {
        readonly Action show;
        internal string Shortcut="";
        internal KeyPrompt(Action raise){
            show=raise;
            CreateHandle(new CreateParams{Parent=new IntPtr(-3)});
            foreach(var k in new[]{Keys.U,Keys.J,Keys.H}){
                if(Win.RegisterHotKey(Handle,41,0x4003,(uint)k)){Shortcut="Ctrl+Alt+"+k;break;}
            }
        }
        protected override void WndProc(ref Message m){
            if(m.Msg==0x312&&m.WParam.ToInt32()==41){show();return;}
            base.WndProc(ref m);
        }
        public void Dispose(){if(Shortcut.Length!=0)Win.UnregisterHotKey(Handle,41);Shortcut="";DestroyHandle();}
    }
}
