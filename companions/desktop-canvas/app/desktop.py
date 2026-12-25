"""One observation per output. Content and screen analysis are host choices.
No image is written to disk, and no image is sent to the renderer."""
from __future__ import annotations
import io,threading,time,uuid,contextlib
from stage import StageError,preview
from deskframe import acquire,display_at
from space import Space,check,box,name,inside,expand
from canvas_plan import Design
from follow import targets,bind_items

class StaleFrame(StageError):pass

class Desktop:
    """One live conversation canvas. The submit boundary belongs to the input process."""
    def __init__(self,stage):
        self.stage=stage;self.lock=threading.RLock()
        self.message=None;self.observations=0;self.captures=0;self.assets={}
        self.enabled=False;self.epoch=None;self.attempted=False;self.visuals={}
        self.follow_mode="system";self.supports_follow=False
        self._forget()
    def _forget(self,reason=None):
        self.stop_visuals()
        self.key=self.surface=self.display=None;self.published=False;self.message=reason
        self.assets.clear();self.serial=0;self.companions={};self.targets={}
    def set_follow(self,mode):
        check(mode in ("fixed","system","local"),"unknown follow mode")
        if mode!=self.follow_mode:
            self.stage.send("follow_mode",mode=mode)
            self.follow_mode=mode;self.targets.clear()
    def freeze_follow(self):
        if self.supports_follow and self.targets and self.epoch is not None:
            with contextlib.suppress(StageError):self.stage.send("follow_freeze",epoch=self.epoch)
        self.targets.clear()
    def stop_visuals(self,freeze=False):
        for view in self.visuals.values():
            if freeze:view.freeze(self.stage)
            else:view.close()
        self.visuals.clear()
    def pump_visuals(self):
        """The dialogue owner is the only writer, including after delivery."""
        issues=[]
        for ident,view in list(self.visuals.items()):
            try:
                if view.stamp==self.epoch and not view.stop.is_set():
                    view.present(self.stage)
                    continue
            except StageError:pass
            self.visuals.pop(ident)
            view.freeze(self.stage)
            if view.error:issues.append(view.error)
        return issues
    def enable(self):
        with self.lock:
            if not self.enabled:
                self.stage.send("dialogue",enabled=True)
                self.enabled=True
    def submit(self):
        with self.lock:
            if not self.enabled:raise StaleFrame("desktop interaction disabled")
            state=self.stage.send("submit")
            self.epoch=state["epoch"];self._forget();self.attempted=False
            return self.epoch
    def retire(self):
        """Revoke the turn without erasing a stopped partial reply."""
        with self.lock:
            self.freeze_follow()
            self.epoch=None;self._forget("turn ended")
    def close(self):
        with self.lock:
            self.retire()
            if self.enabled and not self.stage.done:
                with contextlib.suppress(StageError):self.stage.send("dialogue",enabled=False)
            self.enabled=False
    def __enter__(self):return self
    def __exit__(self,*args):self.close()
    def _check(self,frame,require_new=False):
        if not self.enabled or self.epoch is None or self.key is None or frame!=self.key:
            raise StaleFrame(self.message or "turn ended")
        if require_new and self.published:raise StaleFrame("use update for additional pieces")
    def _live(self):
        if not self.enabled or self.epoch is None:raise StaleFrame("no active input")
        state=self.stage.send("state")
        if state["paused"] or state["epoch"]!=self.epoch:raise StaleFrame("turn cleared")
    def observe(self,display=None,crop=None,avoid=None,include_image=False,count=6,expected=None):
        """One attempt per drawing epoch. Only a new input or a user's page clear renews it."""
        with self.lock:
            self._live()
            if self.attempted:raise StaleFrame("one observation per turn")
            info=self.stage.send("info")
            self.supports_follow=bool(info.get("page_follow"))
            if info["paused"] or not info.get("desktop_ready"):raise StaleFrame("desktop unavailable")
            if display is None:display=display_at(info)
            check(type(display)is int and 0<=display<len(info["displays"]),"unknown display")
            d=info["displays"][display]
            check(type(include_image)is bool,"include_image must be a boolean")
            check(type(count)is int and 0<=count<=12,"count must be in 0..12")
            check(avoid is None or isinstance(avoid,list),"avoid must be an array of boxes")
            self.attempted=True
            start=time.perf_counter()
            image,_,src,work=acquire(d,crop,expected)
            self.captures+=1
            try:
                space=Space(image,work,avoid or [])
                areas=space.spaces(count)
                png=None
                if include_image:
                    with io.BytesIO() as stream:
                        image.save(stream,format="PNG",compress_level=3)
                        png=stream.getvalue()
            finally:image.close()
            self._live()
            self.key=uuid.uuid4().hex;self.display=d;self.surface=space
            self.crop=src;self.observations+=1
            meta=dict(frame=self.key,display=display,size=[space.w,space.h],origin=src[:2],work=work,scale=d["scale"],
                units="snapshot pixels, 1 pixel = 1 DIP, rect = [x,y,w,h]",free_tiles=space.free_ratio,spaces=areas,
                observation=self.observations,elapsed_ms=round(1000*(time.perf_counter()-start),1))
            return meta,png
    def _active(self):
        if not self.published:return {}
        state=self.stage.send("state")
        if state["paused"] or state["epoch"]!=self.epoch:raise StaleFrame("turn cleared")
        x0,y0=self.display["physical"][:2];k=self.display["scale"]
        result={}
        for obj in state["objects"]:
            left,top,w,h=obj.get("paint",obj["box"])
            x=(left-x0)/k-self.crop[0];y=(top-y0)/k-self.crop[1]
            u=max(0,x);v=max(0,y)
            width=min(x+w/k,self.surface.w)-u;height=min(y+h/k,self.surface.h)-v
            if width>0 and height>0:result[obj["id"]]=[u,v,width,height]
            else:result[obj["id"]]=None
        return result

    def _plan(self,pieces,marks,avoid,assets=None,*,reader=None):
        anchors=self._active()
        if reader:
            check(reader in anchors and reader not in self.targets and reader not in self.companions
                  and reader not in self.visuals,"only a stationary, independent reader can reflow")
            anchors.pop(reader)
        occupied=[expand(r,5) for r in anchors.values() if r]
        hidden={key for key,r in anchors.items() if r is None}
        anchors={key:r for key,r in anchors.items() if r}
        data,live,virtual=Design(self.surface,self.display["id"],self.crop[:2]).arrange(
            pieces,marks or [],avoid or [],occupied,anchors,self.serial)
        check(not any(o["id"] in hidden for o in live if o["op"] in ("ink","ui","visual")),"duplicate hidden object")
        check(sum(o["op"] in ("ink","ui","visual") for o in live)+len(anchors)+len(hidden)<=56,"visible object limit")
        new=assets if assets is not None else {}
        check(type(new)is dict and len(self.assets)+len(new)<=18,"assets must be an object of up to 18 images")
        check(not self.assets.keys()&new.keys(),"asset id already exists")
        def make(mapping):
            items=[]
            for key,png in mapping.items():
                check(name(key).startswith("temp.") and isinstance(png,str) and 0<len(png)<=3200000,"expected temp.name and a base64 PNG")
                items.append(dict(op="asset",id=key,png=png))
            return items
        if not live:return data,[],[]
        setup=make(new)
        check(len(self.assets)+len(setup)+len(virtual)<=250,"layout validation exceeds action limit")
        def strings(obj):
            if type(obj)is dict:
                for v in obj.values():yield from strings(v)
            elif type(obj)in(list,tuple):
                for v in obj:yield from strings(v)
            elif type(obj)is str:yield obj
        referenced=set(strings(virtual))
        return data,setup+live,make({k:v for k,v in self.assets.items() if k in referenced})+setup+virtual

    def plan(self,frame,pieces,marks=None,avoid=None,render=False,frame_ms=6000,assets=None):
        """Preflight an initial or additional set of objects. The optional PNG only contains the new foreground."""
        with self.lock:
            self._check(frame,not self.published)
            data,ops,virtual=self._plan(pieces,marks,avoid,assets)
            targets(pieces,marks or [],data["placed"],self.targets,self.display,self.crop)
            png=None
            if render and virtual:
                png,extra=preview(virtual,self.surface.w,self.surface.h,base=self.stage.base,frame_ms=frame_ms)
                data["status"]=extra["state"]
            data.update(frame=frame,additional=self.published)
            return data,png
    def _commit(self,frame,pieces,marks,avoid,assets,additional,*,reader=None):
        self._check(frame,not additional)
        if additional and not self.published:raise StaleFrame("present this frame before extending it")
        data,ops,virtual=self._plan(pieces,marks,avoid,assets,reader=reader)
        data.update(frame=frame,display=self.display["id"],additional=additional)
        if not ops:return data
        if reader:
            check(len(ops)==2 and ops[0]["op"]=="define" and ops[1]["op"]=="ui" and
                  ops[1]["id"]==reader,"reflow takes a single reading layout")
            row=next((o for o in self.stage.send("state")["objects"] if o["id"]==reader),None)
            check(row and (row["detail"].get("reader") or {}).get("slot")=="body","missing reader")
            ops=[dict(ops[1],op="reflow",module=row["detail"]["module"],spec=ops[0]["spec"])]
        bound=targets(pieces,marks or [],data["placed"],self.targets,self.display,self.crop)
        # Preflight only the foreground pixels.
        preview(virtual,self.surface.w,self.surface.h,base=self.stage.base,frame_ms=0)
        self._live()
        self._check(frame,not additional)
        self.published=True
        try:
            tracking=bound and self.supports_follow and self.follow_mode!="fixed"
            if tracking:
                self.stage.send("follow_prepare",epoch=self.epoch,display=self.display["id"],points=sorted(set(bound.values())))
            for i in range(0,len(ops),100):
                self._check(frame)
                self.stage.apply(ops[i:i+100])
            self._check(frame)
            status=self.stage.send("state")
            shown={item["id"] for item in status["objects"]}
            check(all(obj["id"] in shown for obj in data["placed"]) and len(status["canvases"])==1,"presentation incomplete")
            if tracking:
                self.stage.send("follow",epoch=self.epoch,items=bind_items(bound,data["placed"],status["objects"]))
            self.targets.update(bound)
            for row in data["placed"]:
                if row["id"] in bound:row["follow"]="requested" if tracking else "fixed"
            for p in pieces:
                if "visual" in p and p["id"] in shown:
                    item=next(o for o in status["objects"] if o["id"]==p["id"])
                    view=p["visual"];view.bind(self.epoch,item["serial"]);self.visuals[p["id"]]=view
            self.assets.update(assets or {});self.serial+=len(data["placed"])
            self.companions.update({row["id"]:row["companions"] for row in data["placed"] if row.get("companions")})
            data["canvases"]=status["canvases"];data["operations"]=len(ops)
            data["source_copies"]=self.captures
            return data
        except Exception:
            self.serial+=len(data['placed'])
            raise
    def present(self,frame,pieces,marks=None,avoid=None,assets=None):
        with self.lock:return self._commit(frame,pieces,marks,avoid,assets,False)

    def reflow(self,frame,piece,avoid):
        """Measure again against the same observation, leaving all other pieces intact."""
        with self.lock:
            check("reading" in piece and not piece.get("follow"),"stationary reader required")
            return self._commit(frame,[piece],[],avoid,None,True,reader=piece["id"])

    def update(self,frame,actions=None,*,pieces=None,marks=None,avoid=None,assets=None):
        with self.lock:
            self._check(frame)
            if not self.published:raise StaleFrame("present this frame before updating objects")
            if pieces is not None or marks is not None:
                check(actions is None,"send either new pieces/marks or incremental actions")
                return self._commit(frame,[] if pieces is None else pieces,marks,avoid,assets,True)
            check(assets is None and avoid is None,"use the asset action or include new pieces")
            check(isinstance(actions,list) and 1<=len(actions)<=100 and all(type(o)is dict and o.get("op") in
                {"append","patch","move","write","stroke","undo","remove","asset","release"} for o in actions),"update individual objects only")
            ops=[]
            for command in actions:
                op=command.copy()
                if op["op"]=="move":
                    check(op.get("display",self.display["id"])==self.display["id"] and op.get("units","dip")=="dip",
                          "move on the observed display in snapshot coordinates")
                    if "rect" in op:
                        r=box(op["rect"])
                        check(inside([0,0,self.surface.w,self.surface.h],r),"move must stay inside the observed area")
                        op["rect"]=[r[0]+self.crop[0],r[1]+self.crop[1],r[2],r[3]]
                ops.append(op)
                if op["op"] in ("move","remove"):
                    ops.extend(dict(op,id=k) for k in self.companions.get(op["id"],()))
            receipts=[]
            for i,op in enumerate(ops):
                self._check(frame)
                try:receipts.append(self.stage.send(**op))
                except (StageError,TypeError,ValueError) as exc:raise StageError(f"index {i}, {i} applied: {exc}") from exc
                if op["op"]=="asset":self.assets[op["id"]]=op["png"]
                if op["op"]=="release":self.assets.pop(op["id"],None)
                if op["op"]=="remove" and op["id"] in self.visuals:self.visuals.pop(op["id"]).close()
                if op["op"]=="remove":
                    self.targets.pop(op["id"],None);self.companions.pop(op["id"],None)
            self._check(frame)
            return {"applied":len(receipts),"receipts":receipts}

