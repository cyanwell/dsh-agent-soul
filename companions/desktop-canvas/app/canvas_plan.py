"""Compose independent objects on one board. No frame, toolbar, layout family or application type is required."""
from __future__ import annotations
import math,heapq
import numpy as np
from space import Space,box,check,center,name,number,vec,inside,expand

LAYOUT={"id","size","rect","near","zone","priority","min_scale","gap","inset","max_busy","overlap","side","align","clearance","follow"}
CONTENT={"part","parts","module","values","skin","ink","opacity","ttl","z","design","append","reading","art","layers","visual"}
def token(d,k,default):
    return d[k] if k in d else default
def short(num):return round(float(num),2)
def crop_rect(points,pad,w,h):
    l=max(0,math.floor(min(p[0] for p in points)-pad))
    t=max(0,math.floor(min(p[1] for p in points)-pad))
    r=min(w,math.ceil(max(p[0] for p in points)+pad))
    b=min(h,math.ceil(max(p[1] for p in points)+pad))
    check(r-l>=3 and b-t>=3,"mark is outside screenshot")
    return [l,t,r-l,b-t]
def boundary(rect,dest,offset=0):
    if len(rect)==2:return list(rect)
    x,y,w,h=rect;cx,cy=center(rect);dx,dy=dest[0]-cx,dest[1]-cy
    t=min((w*.5+offset)/max(.0001,abs(dx)),(h*.5+offset)/max(.0001,abs(dy)))
    return [cx+dx*t,cy+dy*t]
def route(surface,start,end,occupied):
    """Shorten a link while discouraging crossing visible text and already placed objects."""
    w,h=surface.cols,surface.rows;c=surface.step
    def index(p):return (min(w-1,max(0,int(p[0]//c))),min(h-1,max(0,int(p[1]//c))))
    def pixel(p):return [(p[0]+.5)*c,(p[1]+.5)*c]
    a=index(start);b=index(end)
    if math.dist(a,b)<4:return [start,end]
    hard=surface.hard;weight=1+hard.astype(float)*18+surface.soft*5+surface.locked*22
    for rect in occupied:surface.fill(weight,rect,36)
    def clear(p,q):
        n=max(1,int(math.dist(p,q)*2))
        for j in range(1,n):
            x=round(p[0]+(q[0]-p[0])*j/n);y=round(p[1]+(q[1]-p[1])*j/n)
            if weight[y,x]>10:return False
        return True
    if clear(a,b):return [start,end]
    # Avoid doglegs around a one-cell table rule at the end of a short leader.
    if math.dist(start,end)<84:
        steps=max(2,math.ceil(math.dist(a,b)*3))
        line={index([start[0]+(end[0]-start[0])*j/steps,start[1]+(end[1]-start[1])*j/steps])
              for j in range(1,steps)}-{a,b}
        if not any(surface.locked[y,x] or weight[y,x]>=35 for x,y in line) and sum(hard[y,x] for x,y in line)<=2:
            return [start,end]
    queue=[(math.dist(a,b),0,a)]
    dist={a:0};prev={};n=0
    while queue and n<16500:
        _,cost,p=heapq.heappop(queue)
        if p==b:break
        if dist[p]<cost:continue
        n+=1;x,y=p
        for dx,dy in ((1,0),(0,1),(-1,0),(0,-1),(-1,-1),(1,1),(1,-1),(-1,1)):
            q=(x+dx,y+dy)
            if not (0<=q[0]<w and 0<=q[1]<h):continue
            alt=cost+(1.414 if dx and dy else 1)*weight[q[1],q[0]]
            if alt>=dist.get(q,1e18):continue
            dist[q]=alt;prev[q]=p;heapq.heappush(queue,(alt+math.dist(q,b),alt,q))
    if b not in prev:return [start,end]
    path=[b]
    while path[-1]!=a:path.append(prev[path[-1]])
    path.reverse();out=[start];pos=0
    while pos<len(path)-1:
        nextpos=min(len(path)-1,pos+70)
        while nextpos>pos+1 and not clear(path[pos],path[nextpos]):nextpos-=1
        if nextpos<len(path)-2:out.append(pixel(path[nextpos]))
        pos=nextpos
    return out+[end]

def mark_geometry(surface,item,targets,occupied):
    kind=item.get("kind","ring")
    check(set(item)<={"id","kind","target","from","width","color","padding","ms","z","ttl","brush","bend","route","opacity","follow"},"unknown mark property")
    def source(value):
        if isinstance(value,str):
            check(value in targets,"unknown target id")
            return targets[value]
        return vec(value,2) if type(value) in (list,tuple) and len(value)==2 else box(value)
    dest=source(item.get("target"))
    check(inside([0,0,surface.w,surface.h],dest if len(dest)==4 else [*dest,.01,.01]),"mark target outside view")
    pad=number(item.get("padding",5),0,90)
    cx,cy=center(dest)
    if len(dest)==2:dest=[cx-11,cy-11,22,22]
    x,y,w,h=expand(dest,pad)
    if kind=="ring":
        path=[]
        for j in range(39):
            t=-1.34+j*math.tau/35.5
            path.append([cx+(.5*w)*math.cos(t)+.024*h*math.sin(3*t),cy+.5*h*math.sin(t)-.035*h*math.cos(t),
                         .16+.69*math.sin(math.pi*j/38)])
        lines=[path]
    elif kind=="underline":
        by=y+h
        lines=[[[x,by+1,.12],[x+w*.2,by-1,.73],[x+w*.74,by+.5,.91],[x+w,by,.09]]]
    elif kind in ("arrow","link"):
        origin=source(item.get("from"))
        src=boundary(origin,[cx,cy],4)
        end=boundary(dest,src,pad) if len(source(item["target"]))==4 else [cx,cy]
        pts=route(surface,src,end,occupied) if item.get("route",True) else [src,end]
        # A short arrow should not hook around a one-pixel table border.
        if len(pts)>2 and math.dist(src,end)<210:
            path_len=sum(math.dist(u,v) for u,v in zip(pts,pts[1:]))
            if path_len>math.dist(src,end)*1.17:pts=[src,end]
        if len(pts)==2:
            dx,dy=end[0]-src[0],end[1]-src[1];extent=max(math.hypot(dx,dy),1)
            bend=number(item.get("bend",min(extent*.078,12)),-120,120)
            pts=[src,[(src[0]+end[0])/2-dy*bend/extent,(src[1]+end[1])/2+dx*bend/extent],end]
        lines=[[[*p,.24+.66*math.sin((k/(len(pts)-1))*.88*math.pi)] for k,p in enumerate(pts)]]
        if kind=="arrow":
            angle=math.atan2(end[1]-pts[-2][1],end[0]-pts[-2][0])
            r=min(17,max(7,math.dist(src,end)*.23))
            wing=lambda a:[end[0]-math.cos(a)*r,end[1]-math.sin(a)*r,.19]
            lines.append([wing(angle-.48),[*end,.96],wing(angle+.48)])
    else:raise ValueError("mark kind must be ring, underline, link or arrow")
    for line in lines:
        for point in line:
            point[0]=min(max(float(point[0]),0),surface.w);point[1]=min(max(float(point[1]),0),surface.h)
    width=number(item.get("width",3.2),.25,80)
    rect=crop_rect([p for line in lines for p in line],width*2+3,surface.w,surface.h)
    tracks=[]
    for idx,line in enumerate(lines):
        points=[[short(px-rect[0]),short(py-rect[1]),short(p)] for px,py,p in line]
        tracks.append(dict(op="stroke",points=points,path="line"+str(idx),width=width,color=item.get("color","#C2582E"),
                           ms=item.get("ms",410),smooth=.35 if idx else .84,brush=item.get("brush","brush")))
    return dict(id=item["id"],rect=rect,ink=tracks,z=item.get("z",30),opacity=item.get("opacity",1),ttl=item.get("ttl",0))

def materialize(piece,where,display,index,offset=(0,0)):
    key=piece["id"];r=where["rect"];dx,dy=offset
    if "art" in piece or "reading" in piece:
        from reading import specialize
        piece=specialize(piece,where)
    rect=[short(r[0]+dx),short(r[1]+dy),r[2],r[3]]
    settings=dict(id=key,rect=rect,display=display,z=piece.get("z",0),
                  opacity=piece.get("opacity",1),ttl=piece.get("ttl",0))
    if "visual" in piece:
        from visual_worker import VisualWorker
        view=piece["visual"]
        check(isinstance(view,VisualWorker) and view.ident==key and view.first,"prepare a live visual before placement")
        where["visual"]=dict(view.info)
        return [dict(op="visual",png=view.first,**settings)]
    design=vec(piece.get("design",piece.get("size",r[2:])),2)
    check(sum(k in piece for k in ("part","parts","module","ink"))==1,"choose exactly one of part, parts, module or ink")
    under=[];over=[]
    if "layers" in piece:
        from decorations import layers
        if "ink" in piece:
            _,groups=layers(piece,design)
            where["companions"]=[]
            for suffix,images,bindings in groups:
                ident=name(key+"."+suffix)
                obj=dict(id=ident,parts=images,design=design,values=bindings,**{k:piece[k] for k in ("opacity","z","ttl","skin") if k in piece})
                (under if suffix=="under" else over).extend(materialize(obj,where,display,str(index)+suffix,offset))
                where["companions"].append(ident)
        else:
            design,images,bindings=layers(piece,design)
            piece={**piece,"parts":images,"values":bindings}
            piece.pop("module",None);piece.pop("part",None)
    if "ink" in piece:
        check(type(piece["ink"]) is list and len(piece["ink"])<=90,"ink must be an array")
        commands=[dict(op="ink",canvas=design,**settings)]
        for idx,op in enumerate(piece["ink"]):
            check(type(op)is dict and op.get("op") in ("write","stroke") and not ({"n","id"}&set(op)),"ink requires write or stroke operations without id")
            commands.append({"path":"p"+str(idx),**op,"id":key})
        return under+commands+over
    commands=[]
    values=piece.get("values",{})
    check(isinstance(values,dict),"values must be an object")
    if "module" in piece:module=piece["module"]
    else:
        module="temp.unit"+str(index)
        if "part" in piece:
            p=piece["part"]
            check(type(p)is dict,"part must be an object")
            parts=[{"rect":[0,0,*design],**p}]
        else:parts=piece["parts"]
        commands.append(dict(op="define",id=module,spec=dict(size=design,defaults=values,parts=parts)))
    theme=piece.get("skin","dusk" if where.get("tone")=="dark" else "jade")
    commands.append(dict(op="ui",module=module,skin=theme,values=values,**settings))
    if "append" in piece:
        data=piece["append"]
        check(type(data) is dict and set(data)<={"slot","text","cps"} and "text" in data,"append needs slot/text and optional cps")
        commands.append({"op":"append","id":key,"slot":"body",**data})
    return commands

class Design:
    def __init__(self,surface,display=0,offset=(0,0)):
        self.surface=surface;self.display=display;self.offset=offset
    def arrange(self,pieces,marks=(),avoid=(),occupied=(),anchors=None,serial=0):
        check(type(pieces)is list and len(pieces)<=56,"pieces must be a list of up to 56 objects")
        check(type(marks) in (list,tuple) and len(marks)+len(pieces)<=56,"object budget exceeded")
        prior=anchors or {}
        excluded=list(avoid)
        for p in pieces:
            check(type(p)is dict and set(p)<=LAYOUT|CONTENT,"unrecognized piece field")
            if type(p.get("near")) in (list,tuple):
                r=p["near"]
                if len(r)==4:excluded.append(expand(box(r),number(p.get("clearance",8),0,190)))
                elif len(r)==2:
                    pad=number(p.get("clearance",14),1,190);excluded.append([r[0]-pad,r[1]-pad,2*pad,2*pad])
        for m in marks:
            check(type(m)is dict,"invalid mark")
            target=m.get("target")
            if type(target) in (list,tuple):
                if len(target)==4:excluded.append(expand(box(target),number(m.get("padding",5),0,90)+5))
                elif len(target)==2:excluded.append([target[0]-12,target[1]-12,24,24])
        placement=self.surface.suggest(pieces,occupied=occupied,avoid=excluded,anchors=prior)
        targets={**prior,**{r["id"]:r["rect"] for r in placement["placed"]}}
        omitted={r["id"] for r in placement["omitted"]}
        mapping={r["id"]:r for r in pieces}
        ids=set(mapping)|set(prior)
        objects=[(mapping[row["id"]],row) for row in placement["placed"]]
        for m in marks:
            ident=name(m.get("id"));check(ident not in ids,"duplicate mark or piece");ids.add(ident)
            if any(isinstance(m.get(k),str) and m[k] in omitted for k in ("from","target")):
                placement["omitted"].append(dict(id=ident,reason="unplaced endpoint"));omitted.add(ident);continue
            node=mark_geometry(self.surface,m,targets,list(targets.values()))
            where={"id":ident,"rect":node["rect"],"placement":"mark"}
            placement["placed"].append(where);objects.append((node,where))
        live=[];local=[]
        for index,(piece,status) in enumerate(objects,serial):
            live.extend(materialize(piece,status,self.display,index,self.offset))
            local.extend(materialize(piece,status,0,index))
            for ident in status.get("companions",[]):
                check(ident not in ids,"art layer name collision");ids.add(ident)
        check(len(prior)+sum(op["op"] in ("ink","ui","visual") for op in live)<=56,"visible object limit including artwork")
        check(len(live)<=240,"too many drawing steps")
        return placement,live,local

