"""Pure placement on a pixel map. The solver is unaware of module names, apps and languages."""
from __future__ import annotations
import math,re
import numpy as np

NAMES=re.compile(r"[A-Za-z][A-Za-z0-9_.-]{0,62}\Z")
def check(condition,error):
    if not condition:raise ValueError(error)
def name(key):
    check(isinstance(key,str) and NAMES.fullmatch(key) and '..' not in key,"invalid piece id")
    return key
def number(x,lo=-50000,hi=50000):
    check(type(x) in (int,float) and lo<=x<=hi,"expected a finite number in range")
    return x
def vec(values,n):
    check(isinstance(values,(list,tuple)) and len(values)==n,"expected "+str(n)+" coordinates")
    return [number(x) for x in values]
def box(values):
    x,y,w,h=vec(values,4)
    check(w>0 and h>0,"width and height must be positive")
    return [x,y,w,h]
def inside(a,b):
    x,y,w,h=a;u,v,r,s=b
    return u>=x and v>=y and u+r<=x+w+.01 and v+s<=y+h+.01
def center(r):
    if len(r)==2:return tuple(r)
    x,y,w,h=r
    return x+w*.5,y+h*.5
def overlap(r,b):
    x,y,w,h=r;u,v,s,t=b
    return max(0,min(x+w,u+s)-max(x,u))*max(0,min(y+h,v+t)-max(y,v))
def expand(rect,p):
    x,y,w,h=rect
    return [x-p,y-p,w+2*p,h+2*p]
def prefix(a):
    return np.pad(a.astype(np.float32).cumsum(axis=0).cumsum(axis=1),((1,0),(1,0)))
def sums(P,n,m):
    return P[m:,n:]-P[:-m,n:]-P[m:,:-n]+P[:-m,:-n]
def maxima(grid):
    """Largest axis-aligned empty rectangle, grid indexed as [row,column]."""
    width=grid.shape[1]
    heights=np.zeros(width,dtype=np.int32)
    best=(0,None)
    for y,used in enumerate(grid):
        heights+=1;heights[used]=0
        stack=[]
        for col,h in enumerate(heights.tolist()+[0]):
            start=col
            while stack and stack[-1][1]>h:
                start,n=stack.pop();area=n*(col-start)
                if area>best[0]:best=(area,(start,y-n+1,col-start,n))
            if h and (not stack or stack[-1][1]<h):stack.append((start,h))
    return best[1]

class Space:
    """Bitmap-derived occupancy and color statistics. No screenshot needs to survive construction."""
    def __init__(self,image,work=None,avoid=(),step=8):
        self.w,self.h=image.size
        check(32<=self.w<=8192 and 32<=self.h<=8192 and self.w*self.h<=16500000,"unsupported page size")
        self.step=int(number(step,5,28))
        self.work=box(work or [0,0,self.w,self.h])
        check(inside([0,0,self.w,self.h],self.work),"work area must fit page")
        c=self.step;rows=self.h//c;cols=self.w//c
        self.rows=rows;self.cols=cols
        a=np.asarray(image.convert("RGB"),dtype=np.uint8)[:rows*c,:cols*c]
        # Local edges catch text baselines, toolbar icons, selection outlines and photo detail.
        # Low contrast texture uses a soft cost. Flat tinted areas remain eligible.
        lum=(a[:,:,1].astype(np.uint16)*150+a[:,:,0].astype(np.uint16)*77+a[:,:,2].astype(np.uint16)*29)>>8
        lum=lum.astype(np.int16)
        dy=np.zeros_like(lum)
        dy[1:]=np.abs(lum[1:]-lum[:-1])
        dy[:,1:]=np.maximum(dy[:,1:],np.abs(lum[:,1:]-lum[:,:-1]))
        reshape=lambda arr:arr.reshape(rows,c,cols,c)
        contrast=reshape(lum).max(axis=(1,3))-reshape(lum).min(axis=(1,3))
        edge_hits=reshape(dy>16).sum(axis=(1,3))
        soft_hits=reshape(dy>6).sum(axis=(1,3))
        r=a.reshape(rows,c,cols,c,3)
        chroma=(r.max(axis=(1,3))-r.min(axis=(1,3))).max(axis=2)
        self.mean=r.mean(axis=(1,3),dtype=np.float32)
        self.hard=(edge_hits>=2)|(contrast>=32)|(chroma>=46)
        self.soft=np.minimum(1,(soft_hits/(c*c)*2.6+contrast/145)).astype(np.float32)
        self.locked=np.zeros_like(self.hard)
        self.reserve_outside(self.locked,self.work)
        check(isinstance(avoid,(list,tuple)) and len(avoid)<=128,"too many keep-clear regions")
        self.avoid=[box(rect) for rect in avoid]
        for rect in self.avoid:self.fill(self.locked,rect,True)
        self.importance=prefix(self.hard);self.effort=prefix(self.soft)
        self.free_ratio=round(float((~(self.locked|self.hard)).sum()/max(1,(~self.locked).sum())),4)

    def bounds(self,r):
        x,y,w,h=r;c=self.step
        sx,sy=min(self.cols,max(0,math.floor(x/c))),min(self.rows,max(0,math.floor(y/c)))
        if x<self.w and sx==self.cols:sx-=1
        if y<self.h and sy==self.rows:sy-=1
        return (sx,sy,
                min(self.cols,max(0,math.ceil((x+w)/c))),min(self.rows,max(0,math.ceil((y+h)/c))))
    def fill(self,grid,r,value):
        x,y,x1,y1=self.bounds(r);grid[y:y1,x:x1]=value
    def reserve_outside(self,grid,r):
        x,y,w,h=r;c=self.step
        grid[:max(0,math.ceil(y/c)),:]=True
        grid[max(0,math.floor((y+h)/c)):,:]=True
        grid[:,:max(0,math.ceil(x/c))]=True
        grid[:,max(0,math.floor((x+w)/c)):]=True
    def stats(self,r):
        x,y,x1,y1=self.bounds(r);rg=np.s_[y:y1,x:x1]
        check(x<x1 and y<y1,"empty sample")
        color=self.mean[rg].mean(axis=(0,1))
        energy=sum(v*t for v,t in zip(color,[.213,.715,.072]))
        return {"busy":round(float(self.hard[rg].mean()),4),
                "texture":round(float(self.soft[rg].mean()),4),"backdrop":"#%02X%02X%02X"%tuple(map(int,color)),
                "tone":"dark" if energy<139 else "light"}
    def spaces(self,count=7):
        mask=self.locked|self.hard
        result=[];c=self.step
        for _ in range(int(number(count,0,16))):
            best=maxima(mask)
            if not best:break
            x,y,w,h=best
            mask[y:y+h,x:x+w]=True
            if w*h<56:break
            if min(w,h)*c<27:continue
            rect=[x*c+3,y*c+3,w*c-6,h*c-6]
            result.append({"rect":rect,**self.stats(rect)})
        return result
    def suggest(self,regions,occupied=(),avoid=(),anchors=None):
        """Place arbitrary rectangles. Explicit coordinates always remain under host control."""
        check(type(regions)is list and len(regions)<=56,"pieces must be an array with at most 56 entries")
        mask=self.locked.copy()
        check(len(avoid)<=128 and len(occupied)<=100,"too many exclusions")
        for r in avoid:
            self.fill(mask,box(r),True)
        for r in occupied:self.fill(mask,box(r),True)
        prior=anchors or {}
        protected=self.avoid+list(avoid)+list(occupied)
        rows=[];keys=set(prior)
        for i,item in enumerate(regions):
            check(type(item)is dict,"each piece needs an id")
            key=name(item.get("id"));check(key not in keys,"duplicate piece id");keys.add(key)
            if "rect" in item:
                r=box(item["rect"])
                check(inside([0,0,self.w,self.h],r),"exact rect outside the snapshot")
            else:
                w,h=vec(item.get("size"),2)
                check(3<=w<=16384 and 3<=h<=16384,"invalid desired size")
            rows.append((item,i))
        rows.sort(key=lambda item:(int("rect" not in item[0]),-number(item[0].get("priority",0),-5000,5000),item[1]))
        chosen={k:{"rect":v} for k,v in prior.items()};skipped={};c=self.step
        while rows:
            handled=False
            for item,i in list(rows):
                key=item["id"];near=item.get("near")
                if type(near)is str and near not in chosen and near in keys and near not in skipped and "rect" not in item:continue
                rows.remove((item,i));handled=True
                if type(near)is str:
                    check(near in keys,"unknown neighbor id")
                    if near not in chosen and "rect" not in item:skipped[key]="unplaced neighbor";continue
                    near=chosen[near]["rect"] if near in chosen else None
                if near is not None:near=vec(near,2) if isinstance(near,(list,tuple)) and len(near)==2 else box(near)
                gap=number(item.get("gap",9),0,150)
                if "rect" in item:
                    r=box(item["rect"]);scale=1
                    conflicts=not inside(self.work,r) or any(overlap(r,b)>0 for b in protected)
                    if conflicts and item.get("overlap") is not True:
                        skipped[key]="exact rect intersects a reserved area or another piece";continue
                    mode="exact"
                else:
                    zone=box(item["zone"]) if "zone" in item else self.work
                    check(inside([0,0,self.w,self.h],zone),"zone outside snapshot")
                    found=self.choose(mask,item,near,zone)
                    if not found:skipped[key]="no suitable rectangle";continue
                    r,scale,mode=found
                    conflicts=False
                self.fill(mask,expand(r,gap),True)
                protected.append(r)
                chosen[key]={"id":key,"rect":r,"scale":round(float(scale),4),"placement":mode,
                    "reserved_overlap":conflicts,**self.stats(r)}
            if not handled:raise ValueError("cyclic placement dependency")
        return {"placed":[chosen[i["id"]] for i in regions if i["id"] in chosen],
                "omitted":[{"id":k,"reason":v} for k,v in skipped.items()]}
    def choose(self,mask,item,near,zone):
        w,h=vec(item["size"],2);c=self.step
        side=item.get("side","auto");align=item.get("align","center")
        check(side in ("auto","right","left","above","below") and align in ("start","center","end"),"invalid side or alignment")
        shrink=number(item.get("min_scale",1),.3,1)
        options=[1.]
        if shrink<1:
            options+=sorted({k for k in (.92,.82,.72,shrink) if shrink<=k<1},reverse=True)
        gap=number(item.get("inset",6),0,96)
        edge=expand(zone,-gap)
        if edge[2]<4 or edge[3]<4:return None
        local=mask.copy();self.reserve_outside(local,edge)
        blocked=prefix(local);final=None
        cover=number(item.get("max_busy",0),0,1)
        for scale in options:
            width,height=round(w*scale),round(h*scale)
            n=math.ceil(width/c);m=math.ceil(height/c)
            if n>self.cols or m>self.rows or min(width,height)<3:continue
            filled=np.maximum(0,sums(self.importance,n,m))/(m*n)
            allowed=(sums(blocked,n,m)<.5)&(filled<=cover+.00001)
            if not allowed.any():continue
            yy,xx=np.nonzero(allowed)
            texture=np.maximum(0,sums(self.effort,n,m)[yy,xx])/(m*n)
            busy=filled[yy,xx]
            ax=xx*c+width*.5;ay=yy*c+height*.5
            if near is None:
                x,y,zw,zh=zone
                # Favor a quiet neighborhood, not a fixed edge or a particular screen quadrant.
                margin=np.minimum.reduce([ax-x-width*.5,x+zw-ax-width*.5,ay-y-height*.5,y+zh-ay-height*.5])
                preference=.14*np.hypot((ax-x)/zw-.5,(ay-y)/zh-.45)+.18*np.maximum(0,1-margin/35)
            else:
                tx,ty=center(near)
                dx=np.abs(ax-tx);dy=np.abs(ay-ty)
                preference=(np.hypot(np.maximum(0,dx-width*.5),np.maximum(0,dy-height*.5))+
                            .16*np.hypot(dx,dy))/max(1,math.hypot(self.w,self.h))*3.2
                if side!="auto":
                    a,b,nw,nh=near if len(near)==4 else [*near,0,0]
                    off=number(item.get("gap",9),0,150)+4
                    f={"start":0,"center":.5,"end":1}[align]
                    if side in ("right","left"):
                        preferred_x=a+nw+off if side=="right" else a-width-off
                        preferred_y=b+(nh-height)*f
                    else:
                        preferred_y=b+nh+off if side=="below" else b-height-off
                        preferred_x=a+(nw-width)*f
                    preference+=np.minimum(1.7,np.hypot((ax-width*.5)-preferred_x,(ay-height*.5)-preferred_y)/190)
            # Extra clearance from text matters, even when the requested rectangle is empty.
            x0=np.maximum(0,xx-2);y0=np.maximum(0,yy-2)
            x1=np.minimum(self.cols,xx+n+2);y1=np.minimum(self.rows,yy+m+2)
            P=self.importance
            fringe=(P[y1,x1]+P[y0,x0]-P[y0,x1]-P[y1,x0])/np.maximum(1,(x1-x0)*(y1-y0))
            xx0=np.maximum(0,xx-7);yy0=np.maximum(0,yy-7)
            xx1=np.minimum(self.cols,xx+n+7);yy1=np.minimum(self.rows,yy+m+7)
            reach=(P[yy1,xx1]+P[yy0,xx0]-P[yy0,xx1]-P[yy1,xx0])/np.maximum(1,(xx1-xx0)*(yy1-yy0))
            score=busy*26+texture*.45+fringe*.92+reach*.47+preference+(1-scale)*2.1
            index=np.argmin(score)
            cost=float(score[index])
            if final is None or cost<final[0]:
                rect=[int(xx[index])*c,int(yy[index])*c,width,height]
                final=(cost,rect,scale,"quiet" if busy[index]<.00001 else "least_busy")
            if busy[index]<.00001 and (near is None or cost<.12):break
        return final[1:] if final else None

