using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Collections.Generic;

namespace DesktopCanvas {
    // Optional, user-enabled reader for a view that has no moving UIA children.
    // The temporary DIB dies at the end of a comparison. Keep only sparse contrast
    // samples, never a screenshot. A failed or ambiguous match has no displacement.
    sealed class DetailMatch {
        internal const int RadiusX=100,RadiusY=44;
        struct Feature {
            internal int X,Y,Score;
            internal int B,C,D,E;
            internal int Color;
        }
        readonly List<Feature> features=new List<Feature>();
        static int Light(int c){return ((c>>16&255)*3+(c>>8&255)*6+(c&255))/10;}
        static Bitmap Tile(Rectangle box){
            var bitmap=new Bitmap(box.Width,box.Height,PixelFormat.Format32bppRgb);
            try{
                using(var g=Graphics.FromImage(bitmap))g.CopyFromScreen(box.Location,Point.Empty,box.Size,CopyPixelOperation.SourceCopy);
                return bitmap;
            }catch{bitmap.Dispose();throw;}
        }
        internal static DetailMatch Learn(Point origin,Rectangle region){
            using(var image=Tile(region))return Learn(origin,region,image);
        }
        internal static unsafe DetailMatch Learn(Point origin,Rectangle region,Bitmap image){
            var result=new DetailMatch();
            var bits=image.LockBits(new Rectangle(Point.Empty,image.Size),ImageLockMode.ReadOnly,PixelFormat.Format32bppRgb);
            try{
                int s=bits.Stride/4;
                int* px=(int*)bits.Scan0;
                for(int y=3;y<region.Height-3;y+=10)for(int x=3;x<region.Width-3;x+=14){
                    var best=new Feature();
                    for(int j=y;j<y+10&&j<region.Height-3;j+=2)for(int i=x;i<x+14&&i<region.Width-3;i+=2){
                        int* p=px+j*s+i;
                        int a=Light(*p),b=Light(p[-3]),c=Light(p[3]),d=Light(p[-3*s]),e=Light(p[3*s]);
                        int contrast=Math.Abs(a-b)+Math.Abs(a-c)+Math.Abs(a-d)+Math.Abs(a-e);
                        if(contrast>best.Score)best=new Feature{X=region.Left+i-origin.X,Y=region.Top+j-origin.Y,
                              Score=contrast,B=b,C=c,D=d,E=e,Color=*p};
                    }
                    if(best.Score>=52)result.features.Add(best);
                }
            }finally{image.UnlockBits(bits);}
            result.features.Sort((a,b)=>b.Score.CompareTo(a.Score));
            if(result.features.Count>60)result.features.RemoveRange(60,result.features.Count-60);
            return result.features.Count>=6?result:null;
        }
        unsafe int Quality(int* start,int stride,int w,int h,int x,int y){
            int yes=0,seen=0,miss=0;
            foreach(var f in features){
                int u=x+f.X,v=y+f.Y;
                if(u<3||u>=w-3||v<3||v>=h-3)continue;
                int* p=start+u+v*stride;
                seen++;
                if(Math.Abs((*p&255)-(f.Color&255))<=9&&Math.Abs(((*p>>8)&255)-((f.Color>>8)&255))<=9&&
                    Math.Abs(((*p>>16)&255)-((f.Color>>16)&255))<=9&&Math.Abs(Light(p[-3])-f.B)<17&&Math.Abs(Light(p[3])-f.C)<17&&
                    Math.Abs(Light(p[-stride*3])-f.D)<17&&Math.Abs(Light(p[stride*3])-f.E)<17)yes++;
                else if(++miss>=4&&miss*3>seen+3)return 0;
            }
            return seen>=Math.Max(5,features.Count*2/3)?yes*100/seen:0;
        }
        struct Best {
            internal int Score,Other;
            internal Point Point;
            internal void Add(int score,int x,int y){
                if(score==0)return;
                bool same=Math.Abs(Point.X-x)<=3&&Math.Abs(Point.Y-y)<=3;
                if(score>Score){
                    if(!same)Other=Score;
                    Point=new Point(x,y);Score=score;
                }else if(!same&&score>Other)Other=score;
            }
        }
        internal Point? Find(Point at,Rectangle region,bool search){
            using(var image=Tile(region))return Find(at,region,image,search);
        }
        internal unsafe Point? Find(Point at,Rectangle region,Bitmap image,bool search){
            var bits=image.LockBits(new Rectangle(Point.Empty,image.Size),ImageLockMode.ReadOnly,PixelFormat.Format32bppRgb);
            try{
                int s=bits.Stride/4,w=region.Width,h=region.Height;
                int* start=(int*)bits.Scan0;
                int x=at.X-region.X,y=at.Y-region.Y;
                if(x>=0&&y>=0&&x<w&&y<h&&Quality(start,s,w,h,x,y)>=86)return at;
                if(!search)return null;
                var best=new Best();
                if(x>=0&&x<w)for(int j=0;j<h;j++)best.Add(Quality(start,s,w,h,x,j),x,j);
                if(y>=0&&y<h)for(int i=0;i<w;i++)best.Add(Quality(start,s,w,h,i,y),i,y);
                // Scroll axes first. A canvas panned by hand can move diagonally.
                if(best.Score<86){
                    for(int j=Math.Max(0,y-128);j<Math.Min(h,y+129);j++)
                        for(int i=Math.Max(0,x-128);i<Math.Min(w,x+129);i++)
                            best.Add(Quality(start,s,w,h,i,j),i,j);
                }
                if(best.Score<78||best.Score-best.Other<9)return null;
                return new Point(region.Left+best.Point.X,region.Top+best.Point.Y);
            }finally{image.UnlockBits(bits);}
        }
    }
}
