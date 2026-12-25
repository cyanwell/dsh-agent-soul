"""The host-facing output boundary. One observation per user-authorized page."""
from __future__ import annotations
import contextlib, json, math, time, uuid
from canvas_plan import LAYOUT
from deskframe import display_at,focus_stamp,frame_geometry
from desktop import StaleFrame
from stage import StageError
from space import name,number,vec,check,box,inside,overlap,expand
from reading import ART,DARK
from illustrations import paw,sparkle
from decorations import views
import adaptive, themes

def composer_area(display,crop,bounds):
    if not bounds:return None
    _,(sx,sy,sw,sh),_=frame_geometry(display,crop)
    x,y,w,h=box(bounds);k=display["scale"]
    l=max(x,sx);t=max(y,sy);r=min(x+w,sx+sw);b=min(y+h,sy+sh)
    if l>=r or t>=b:return None
    return [round(n/k,2)for n in (l-sx,t-sy,r-l,b-t)]

class Output:
    def __init__(self,desktop,composer,epoch,data,*,crop=None,guard=None):
        self.ui=desktop;self.front=composer;self.epoch=epoch;self.input=data
        self.crop=crop;self.guard=guard;self.frame=None;self.meta=None
        self.disclosed=False;self.deferred=None;self.progress=False;self.drawn=[];self.transcript="";self.caption={}
        self.dest=None;self.length=0;self.blocks=0;self.chunks=0;self.omitted=[]
        self.phase=None;self.automatic=False;self.measure=0;self.level=-1;self.reader_layout=None;self.offset=0
        self.preference=data.get("theme") if data.get("theme") in themes.BOOK else None
        self.actions={};self.cats={};self.pet=False;self.custom={};self.mark_avoid=[];self.views={}
        self.start=time.monotonic();self.at=None;self.ended=False
    def alive(self):
        if self.epoch!=self.ui.epoch or not self.ui.enabled or self.front.revoked.is_set():raise StaleFrame("turn no longer active")
        self.ui._live()
    def status(self,label):
        if not self.progress:self.front.send("state",busy=True,label=label,copy=bool(self.transcript))
    def begin(self,image=True,*,defer=False):
        self.alive()
        if self.meta is not None:
            if self.deferred is not None and not defer:
                png=self.deferred if image else None
                self.deferred=None;self.disclosed=png is not None
                return self.meta,png
            return {**self.meta,"already_observed":True},None
        self.status("正在取景")
        self.at=time.monotonic()
        info=self.ui.stage.send("info")
        screen=display_at(info,self.input.get("display_point"))
        with self.front.at_output() as bounds:
            self.alive()
            reserved=composer_area(info["displays"][screen],self.crop,bounds)
            avoid=[expand(reserved,6)] if reserved else []
            stamp=None
            if self.guard:
                check(self.guard(),"test backdrop changed");stamp=focus_stamp()
            meta,png=self.ui.observe(display=screen,crop=self.crop,include_image=image or defer,expected=stamp,avoid=avoid)
            if self.guard:check(self.guard(),"test backdrop changed")
        self.alive()
        self.frame=meta["frame"]
        self.meta={k:meta[k] for k in ("work","size","scale","units","spaces")}
        if reserved:
            self.meta["composer"]=reserved
            self.mark_avoid.extend(avoid)
        self.meta["library"]={"skins":info["library"]["skins"],"images":info["library"]["images"],
            "themes":themes.available(info["library"]),"roles":list(themes.ROLES),"preferred_theme":self.preference,
            "page_follow":{"mode":self.ui.follow_mode if self.ui.supports_follow else "fixed","limit":16,"automatic":"marks with numeric target"},
            "layers":{"positions":["back","paper","front","index"],"slots":12},"views":8,
            "visual":{"limit":2,"engines":["auto","portable"],"input":["click","hover","drag","wheel","data"]},
            "art":{key:size for key,(size,_) in ART.items()},
            "modules":[{k:m[k] for k in ("name","size","slots")} for m in info["library"]["modules"] if m["name"] not in ("postcard","rail")]}
        if "pointer" in self.input:
            physical=self.ui.display["physical"]
            point=[round((v-a)/meta["scale"]-b) for v,a,b in zip(self.input["pointer"],physical,meta["origin"])]
            if all(0<=n<lim for n,lim in zip(point,meta["size"])):self.meta["pointer_at_open"]=point
        if defer:self.deferred=png;png=None
        self.status("正在排版")
        self.disclosed=png is not None
        return self.meta,png
    def ensure(self):
        if self.frame is None:self.begin(False)
        self.alive()
    def place(self,pieces,marks,avoid,assets):
        call=self.ui.update if self.ui.published else self.ui.present
        result=call(self.frame,pieces=pieces,marks=marks,avoid=avoid,assets=assets)
        self.drawn.extend(result["placed"]);self.omitted.extend(result["omitted"])
        return {k:result[k] for k in ("placed","omitted")}
    def reply(self,layout):
        check(type(layout)is dict and not set(layout)-LAYOUT-{"skin","theme","trim","reading","z","opacity","layers"},"reply takes a position object or paged piece id")
        p={"id":"response","priority":100,"min_scale":1,"reading":{},**layout}
        if "rect" not in p:p.setdefault("size",[420,208])
        w,h=box(p["rect"])[2:] if "rect" in p else vec(p["size"],2)
        check(w>=186 and h>=96,"reply needs at least 186 x 96 pixels")
        p["min_scale"]=max(number(p["min_scale"],.3,1),186/w,96/h)
        return p
    def draw(self,args,local=False):
        self.ensure()
        check(type(args)is dict and not set(args)-{"pieces","marks","reply","avoid","choices","assets","follow","theme"},"unexpected surface_draw field")
        theme=args.get("theme",self.preference)
        if theme is not None and theme is not False:themes.validate(theme)
        pieces=args.get("pieces",[]);marks=args.get("marks",[]);avoid=args.get("avoid",[])
        check(isinstance(pieces,list) and all(type(p)is dict for p in pieces),"pieces must be an array")
        check(isinstance(marks,list) and all(type(m)is dict for m in marks),"marks must be an array")
        check(isinstance(avoid,list) and len(avoid)<=100,"avoid must be an array of rectangles")
        choices=args.get("choices",{})
        check(type(choices)is dict and len(choices)<=20 and all(name(k).startswith("ask.") and
            isinstance(v,str) and 1<=len(v.strip())<=300 for k,v in choices.items()),"choices maps ask.name to an editable follow-up")
        assets=args.get("assets")
        check(not assets or local,"temporary PNGs require the local host interface")
        parts=[];table={}
        for source in pieces:
            p={**source,"ttl":0}
            links=views(p)
            table.update(links)
            if "art" in p and "rect" not in p and "size" not in p:
                check(p["art"] in ART,"unknown illustration");p["size"]=ART[p["art"]][0]
            if not local:
                check(p.get("module") not in {"rail","postcard"},"use independent parts instead of a demo toolbar")
            for part in [p["part"]] if "part" in p else p.get("parts",[]):
                if part.get("type")=="button":
                    action=part.get("action")
                    if not local or str(action).startswith("view."):
                        check(action in {"copy","edit","page_first","page_prev","page_next","page_tail","pet"} or action in choices or
                              (p.get("id"),action) in links,"unbound button")
            parts.append(themes.dress(p,theme))
        reply=args.get("reply")
        if type(reply)is dict:
            node=themes.dress(self.reply(reply),theme);parts.append(node);reply=node["id"]
        if reply is not None:name(reply)
        marks=[dict(m,ttl=0) for m in marks]
        if "follow" in args:
            for obj in parts+marks:obj.setdefault("follow",args["follow"])
        if not parts and not marks:
            check(self.drawn,"no surface elements to place");out={"placed":[],"omitted":[]}
        elif any("visual" in p for p in parts):
            out=self.place_visuals(parts,marks,avoid,assets)
        else:out=self.place(parts,marks,avoid,assets)
        self.mark_avoid.extend([box(a) for a in avoid if len(a)==4][:20])
        self.mark_avoid=self.mark_avoid[-64:]
        self.actions.update(choices)
        shown={o["id"]:o for o in out["placed"]}
        self.views.update({k:v for k,v in table.items() if k[0] in shown})
        for p in parts:
            ident=p.get("id")
            if ident not in shown:continue
            if p.get("art")=="cat":self.cats[ident]=shown[ident].get("tone")
            self.remember_labels(p)
        if reply and reply!="none":
            objs=self.ui.stage.send("state")["objects"]
            ref=next((t for t in objs if t["id"]==reply),None)
            if ref:
                reader=ref["detail"].get("reader") or {}
                check(reader.get("slot")=="body","reply requires a paged $body text slot")
                self.dest=reply;self.length=ref["detail"]["slots"].get("body",0)
                self.reader_layout=next((p for p in parts if p.get("id")==reply and "reading" in p),None)
                self.offset=len(self.transcript);self.automatic=False
            else:out["reply_fallback"]=True
        return out
    def place_visuals(self,parts,marks,avoid,assets):
        from visual_worker import VisualWorker
        batch=[p for p in parts if "visual" in p]
        check(len(batch)+len(self.ui.visuals)<=2,"一页最多两张实时图。")
        created=[]
        try:
            for p in batch:
                check(set(p)<=LAYOUT|{"visual","z","opacity","ttl"},"实时图独立排版，请把其他元素分开放置。")
                check(name(p.get("id")) not in self.ui.visuals,"实时图标识已存在。")
                v=VisualWorker(p,self.meta["scale"])
                created.append(v);p["visual"]=v
            for v in created:v.wait(self.alive)
            self.alive()
            result=self.place(parts,marks,avoid,assets)
            for v in created:
                if v.serial is not None:self.caption[v.ident]="["+v.label+"]"
            return result
        finally:
            for v in created:
                if v.serial is None:v.close()
    def remember_labels(self,p):
        labels=[]
        for item in (p.get("parts") or [p.get("part",{})])+p.get("ink",[]):
            if item.get("type")=="button":continue
            label=item.get("text")
            if isinstance(label,str) and label.startswith("$"):label=p.get("values",{}).get(label[1:])
            if isinstance(label,str) and label.strip() and label!="@pages":labels.append(label)
        if not labels and p.get("module"):
            labels=[v for v in p.get("values",{}).values() if type(v)is str]
        if p.get("art"):labels.append("[笔画 "+p["art"]+"]")
        if labels:self.caption[p["id"]]="\n".join(labels)[:6000]
    def change(self,args,local=False):
        self.ensure()
        check(type(args)is dict and set(args)=={"actions"} and type(args["actions"])is list,"expected actions")
        ops=[]
        for cmd in args["actions"]:
            if type(cmd)is dict and cmd.get("op")=="theme":
                check(set(cmd)<={"id","op","theme","for_ms","images"},"unexpected theme field")
                slots=cmd.get("images",{})
                check(type(slots)is dict and len(slots)<=12 and "body" not in slots,"images takes up to 12 image slots")
                cmd=dict(op="patch",id=name(cmd.get("id")),skin=themes.validate(cmd.get("theme")),
                         values={name(k):themes.art_asset(v) for k,v in slots.items()},for_ms=cmd.get("for_ms",0))
            ops.append(cmd)
        if len(ops)==1 and type(ops[0])is dict and ops[0].get("op")=="reflow":
            op=ops[0]
            check(set(op)=={"op","id","layout"} and self.dest and op["id"]==self.dest and self.reader_layout,
                  "reflow needs the active independent reading id and a layout")
            layout=op["layout"]
            check(type(layout)is dict and set(layout)<={"rect","size","reading","zone","max_busy","inset","skin"}
                  and ("rect" in layout)!=("size" in layout),"specify a size or a rect")
            keep={k:v for k,v in self.reader_layout.items() if k in ("skin","reading","z","opacity","layers")}
            check(not self.reader_layout.get("follow"),"page-tracked text cannot be rearranged")
            next_layout=self.reply({**keep,**layout,"id":self.dest})
            if not self.reflow(next_layout,False):return dict(applied=0,reason="no space")
            self.automatic=False
            return dict(applied=1,placed=next(p for p in self.drawn if p["id"]==self.dest))
        if len(ops)==1 and type(ops[0])is dict and ops[0].get("op")=="data":
            op=ops[0]
            check(set(op)=={"id","op","data"} and name(op["id"]) in self.ui.visuals,"请指定本页正在运行的图表。")
            self.ui.visuals[op["id"]].update(op["data"])
            return dict(applied=1,queued=True)
        allow={"append","patch","move","write","stroke","undo"}
        if local:allow|={"asset","release"}
        check(all(type(o)is dict and o.get("op") in allow for o in ops),"only incremental edits for the active turn")
        check(not any(o.get("id")==self.dest and o["op"] in ("append","patch") and
                  (o.get("slot")=="body" or "body" in o.get("values",{})) for o in ops),"use the text stream for the reserved reply")
        for op in ops:
            if op["op"]=="move":op.pop("ttl",None)
            if op["op"]=="release":
                check(not any(op.get("id") in row.values() for row in self.views.values()),"image reserved by a local view")
        result=self.ui.update(self.frame,ops)
        for op in ops:
            if op["op"]=="patch" and op.get("id")==self.dest and self.reader_layout and not op.get("for_ms"):
                if "skin" in op:self.reader_layout["skin"]=op["skin"]
                if "layers" in self.reader_layout:
                    self.reader_layout["layers"]=[dict(layer,src=op.get("values",{}).get(layer.get("slot","art"+str(i)),layer["src"]))
                        for i,layer in enumerate(self.reader_layout["layers"])]
            if op["op"] in ("write","append") and op.get("text"):
                key=op["id"];self.caption[key]=(self.caption.get(key,"")+op["text"])[:6000]
        return dict(applied=result["applied"])
    def reflow(self,p,reset):
        body="" if reset else self.transcript[self.offset:]
        check(reset or len(body.encode("utf-16-le"))//2==self.length,"reader includes nonstreamed content")
        result=self.ui.reflow(self.frame,dict(p,values={"body":body}),self.mark_avoid)
        if not result["placed"]:return False
        self.drawn[:]=[result["placed"][0] if r["id"]==self.dest else r for r in self.drawn]
        self.reader_layout=p
        return True
    def auto(self,level,*,replace=False,reset=False,first=False):
        active=self.ui._active()
        if replace:key=self.dest
        else:
            self.blocks+=1
            key=("progress" if self.progress else "reply")+str(self.blocks)
            while key in active or any(o["id"]==key for o in self.drawn):key+="x"
        where=adaptive.choose(self.ui.surface,key,active,self.mark_avoid,level,fresh=reset)
        if where is None:return False
        p=self.reply({"id":key,"rect":where,"overlap":True,
                      "reading":{"start":"first" if first else "tail"}})
        if replace and self.reader_layout:
            p.update({k:v for k,v in self.reader_layout.items() if k in ("layers","skin")})
            if "layers" in p:p["reading"]["paper"]="wash"
        else:p=themes.dress(p,self.preference)
        p["ttl"]=0
        if replace:
            if not self.reflow(p,reset):return False
        else:
            self.place([p],[],self.mark_avoid,None)
            self.dest=key;self.reader_layout=p;self.offset=len(self.transcript);self.length=0
        self.automatic=True;self.level=level
        return True
    def text(self,value,cps=0,*,phase=None,complete=False):
        check(type(value)is str,"text must be a string")
        if not value:return {"characters":len(self.transcript)}
        self.ensure()
        if self.chunks==0:self.status("正在书写")
        value=value.replace("\0","\uFFFD")
        phase=phase or ("progress" if self.progress else self.phase)
        reset=self.automatic and self.phase=="progress" and phase=="answer"
        if reset:value=value.lstrip("\r\n")
        cells=(0 if reset else self.measure)+adaptive.weight(value)
        level=adaptive.tier(cells,phase)
        first=phase!="progress" and (complete or (self.chunks==0 and level>1))
        if reset:
            # A followed turn has no host skill call of its own. Retire only its
            # progress reader, keep other objects, page identity and original pixels.
            self.auto(level,replace=True,reset=True,first=first)
            self.transcript="";self.offset=0;self.length=0;self.chunks=0
            self.status("正在显示正文")
        elif self.automatic and self.dest and level>self.level and self.length<8192:
            state=self.ui.stage.send("state")
            reader=next(o["detail"]["reader"] for o in state["objects"] if o["id"]==self.dest)
            if reader["following"] or reader["pages"]<=1:
                self.auto(level,replace=True,first=first)
            # At most one attempt per threshold. A manually selected page stays put.
            self.level=level
        self.phase=phase;self.measure=cells
        i=0
        while i<len(value):
            if not self.dest or self.length>=262142:self.auto(level,first=first)
            end=i+min(1700,(262144-self.length)//2)
            block=value[i:end]
            self.ui.update(self.frame,[dict(op="append",id=self.dest,slot="body",text=block,cps=cps)])
            self.length+=len(block.encode("utf-16-le"))//2;self.transcript+=block;i+=len(block)
        self.chunks+=1
        return {"characters":len(self.transcript),"piece":self.dest}
    def finish(self,summary=""):
        self.ensure()
        self.deferred=None
        if not self.transcript.strip() and (not self.drawn or self.dest and all(r["id"]==self.dest for r in self.drawn) and not self.caption):
            self.text("本轮没有收到可展示的回答。请再发一次，或换一个模型。")
        self.ended=True
        return {"characters":len(self.transcript),"objects":len(self.drawn),"chunks":self.chunks}
    def copy_text(self):
        return "\n\n".join(t for t in [*self.caption.values(),self.transcript] if t.strip())
    def button(self,action,piece=None):
        if (piece,action) in self.views:
            self.alive()
            self.ui.update(self.frame,[dict(op="patch",id=piece,values=self.views[piece,action])])
        elif action=="edit":self.front.send("show")
        elif action in self.actions:self.front.send("show",draft=self.actions[action])
        elif action=="copy":
            text=self.copy_text()
            if text:self.front.send("copy",text=text[:750000])
        elif action=="pet" and self.cats:
            self.alive()
            self.pet=not self.pet
            key=next(iter(self.cats));stroke=paw(1 if self.pet else 0)
            stroke["color"]=DARK.get(stroke["color"],stroke["color"]) if self.cats[key]=="dark" else stroke["color"]
            ops=[dict(op="undo",id=key,path="paw"),dict(stroke,id=key,ms=130)]
            ops.append(dict(sparkle("hit",194,172,12),id=key) if self.pet else dict(op="undo",id=key,path="hit"))
            self.ui.update(self.frame,ops)
