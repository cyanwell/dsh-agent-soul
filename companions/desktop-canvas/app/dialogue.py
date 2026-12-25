"""Desktop Canvas | Windows owner loop. One selected provider and one visible turn."""
from __future__ import annotations
import base64,contextlib,ctypes,queue,sys,threading,time,uuid
from concurrent.futures import Future,TimeoutError as FutureTimeout
from pathlib import Path

BASE=Path(__file__).resolve().parent
if str(BASE) not in sys.path:sys.path.insert(0,str(BASE))
from attachments import collect
from composer import Composer
from desktop import Desktop,StaleFrame
from host_routes import Directory,NativeTurn,HostError,Room,bind_new
from space import check
from stage import Stage,StageError
from surface import Output
import themes

FEATURES=["refresh","layers","views","live_visual","page_follow","themes","reflow"]

class Turn:
    def __init__(self,question,seq,output):
        self.request=question
        self.seq=seq
        self.out=output
        self.token=uuid.uuid4().hex
        self.claimed=False
        self.cancel=threading.Event()
        self.page=0
        self.muted=False
        self.relayout=False
        self.busy=True
        self.hidden_id=None
        self.last_id=None
        self.epoch=output.epoch

class Dialogue:
    def __init__(self,ui,front,*,bridge_name=None):
        self.ui=ui
        self.stage=ui.stage
        self.front=front
        self.bridge_name=bridge_name
        self.serving=True
        self.host=None
        self.directory=self.room=self.current=self.pipe=None
        self.generation=0
        self.targets={}
        self.loading=False
        self.messages=queue.Queue(128)
        self.workers=set()
        self.shortcut=""
        self.clear_mode="page"

    def launch(self,work):
        self.workers={t for t in self.workers if t.is_alive()}
        task=threading.Thread(target=work,daemon=True)
        self.workers.add(task)
        task.start()

    def mode(self,host,enabled):
        if not enabled:
            self.generation+=1
            self.stop(erase=True,notify=False)
            if self.directory:self.directory.close()
            if self.pipe:self.pipe.close()
            self.directory=self.room=self.host=self.pipe=None
            self.targets.clear()
            self.loading=False
            self.ui.close()
            return
        check(not self.host and host in ("agentsoul","practice","bridge"),"请选择可用的连接。")
        self.ui.enable()
        try:
            if host=="agentsoul":self.directory=Directory(host)
            if host=="bridge":
                from port import LocalPort
                self.pipe=LocalPort(self.external,self.bridge_name)
            self.host=host
            self.generation+=1
        except Exception:
            self.ui.close()
            raise

    def load_sessions(self,more=False):
        if self.loading or not self.directory:return
        gen=self.generation
        directory=self.directory
        self.loading=True
        def load():
            try:result=directory.list(more)
            except HostError as e:result=str(e)
            except Exception:result="未能读取 AgentSoul 会话，请核对版本和本机配对。"
            self.messages.put(("list",gen,(more,result),None))
        self.launch(load)

    def switch_target(self,ident):
        target=self.targets.get(ident)
        if self.loading or not self.directory or not isinstance(target,Room):
            self.front.send("target",error=True,text="请刷新列表后再选择会话。")
            return
        if self.room!=target:
            self.stop(erase=True,notify=False)
            self.stage.send("clear")
        self.room=target
        self.front.send("target",id=target.thread,text="已选择 AgentSoul 会话。截图留在本机用于排版。")

    def stop(self,erase=False,notify=True):
        job=self.current
        if not job:return
        job.cancel.set()
        job.busy=False
        self.ui.stop_visuals(freeze=not erase)
        self.ui.freeze_follow()
        if erase:
            self.ui.retire()
            self.current=None
        if notify:
            self.front.send("state",busy=False,copy=not erase and bool(job.out.copy_text()),
                            text="已清空画面" if erase else "已停止桌面显示，请在宿主查看本轮状态。")

    def erase(self,mode):
        job=self.current
        if not job or not self.ui.enabled:return
        if not job.busy:
            self.stage.send("clear")
            self.stop(erase=True)
            return
        theme=job.out.preference
        job.page+=1
        job.hidden_id=job.last_id
        if mode=="turn" or job.muted:
            self.stage.send("clear")
            self.ui.retire()
            job.muted=True
            note="已静默本轮，新一轮恢复。"
        else:
            job.epoch=self.ui.submit()
            job.relayout=True
            note="已清空，下一条新消息会按新画面排版。"
        job.out=Output(self.ui,self.front,job.epoch,{"theme":theme})
        self.front.send("state",busy=True,copy=False,label=note,text=note)

    def accept(self,msg):
        seq=msg["seq"]
        try:
            check(self.host and msg["host"]==self.host and self.ui.enabled,"请先开启桌面交互。")
            check(self.host!="practice" or not msg.get("files"),"本机试写只接收文字。")
            if self.directory:
                check(self.room and msg.get("thread")==self.room.thread,"请先选择目标会话。")
                check(not self.current or not self.current.busy,"当前请求尚未结束，草稿已保留。")
            if self.host=="bridge" and self.current and self.current.busy:
                check(self.current.claimed,"请等外接宿主领取当前问题。")
            request=collect(msg)
            if self.directory:self.directory.validate(self.room,request)
            epoch=self.ui.submit()
        except Exception as exc:
            self.front.send("reject",seq=seq,text=str(exc)[:140] if isinstance(exc,ValueError) else "请检查桌面状态与资料。")
            return
        if self.current:self.current.cancel.set()
        layout={k:msg[k] for k in ("theme","display_point","pointer") if k in msg}
        job=self.current=Turn(request,seq,Output(self.ui,self.front,epoch,layout))
        label={"agentsoul":"连接 AgentSoul","bridge":"等待外接宿主领取","practice":"准备试写"}[self.host]
        self.front.send("accepted",seq=seq,label=label,follow=False)
        if self.host=="bridge":return
        room=self.room
        def send(op,args):
            if job.cancel.is_set():raise StaleFrame("turn retired")
            return self.post(op,job,args)
        def work():
            try:
                if room:NativeTurn(room,job.cancel).run(request,send)
                else:practice(request["question"],send)
            except (HostError,StageError,ValueError) as e:
                note=str(e) if isinstance(e,HostError) else "显示未完成，请检查本机环境或原会话。"
            except Exception:note="连接已断开。请检查原会话，不会自动重发。"
            else:return
            if not job.cancel.is_set():
                with contextlib.suppress(Exception):send("watch_end",dict(message=note))
        self.launch(work)

    def post(self,op,job,args):
        generation=self.generation
        promise=Future()
        self.messages.put((op,job,args,promise),timeout=2)
        while self.serving and self.generation==generation and (job is None or not job.cancel.is_set()):
            try:return promise.result(timeout=.1)
            except FutureTimeout:
                if promise.done():return promise.result()
        raise StaleFrame("connection closed")

    def external(self,payload):
        return self.post("external",None,(self.generation,payload))

    def call_external(self,payload):
        check(self.host=="bridge" and not self.front.revoked.is_set(),"尚未开启外接宿主。")
        op=payload["op"]
        args=payload.get("args",{})
        check(type(args)is dict,"args must be an object")
        job=self.current
        if op=="status":
            return dict(enabled=True,pending=bool(job and job.busy and not job.claimed),
                        busy=bool(job and job.busy),shortcut=self.shortcut)
        check(job and job.busy and not job.cancel.is_set(),"当前没有待处理的输入。")
        if op=="take":
            check(not job.claimed,"这轮输入已被领取。")
            job.claimed=True
            job.out.status("外接宿主已领取")
            return dict(turn=job.token,features=FEATURES,**job.request)
        check(job.claimed and payload.get("turn")==job.token,"输入已换轮。")
        if op=="check":return dict(page=job.page,muted=job.muted,needs_layout=job.relayout)
        check(op in ("begin_output","surface_draw","surface_change","text","finish"),"不支持的操作。")
        result=self.invoke(job,op,args)
        if op!="begin_output":return result
        meta,png=result
        return dict(geometry=meta,image="data:image/png;base64,"+base64.b64encode(png).decode() if png else None)

    def done(self,job,message=""):
        job.busy=False
        self.front.send("state",busy=False,copy=bool(job.out.copy_text()),text=message)
        if message:self.front.send("note",open=False,text=message)

    def invoke(self,job,op,args):
        if (job is not self.current or not job.busy or job.cancel.is_set() or not self.ui.enabled
                or self.front.revoked.is_set()):raise StaleFrame("turn retired")
        out=job.out
        if op=="host_bound":
            old=args["room"]
            if self.room is old:
                self.room=bind_new(old,args["sid"])
                self.targets[self.room.thread]=self.room
                self.front.send("bound",seq=job.seq,id=self.room.thread,title="新对话 · "+args["sid"][-6:])
            return {}
        cleared=dict(cleared=True,muted=job.muted,needs_layout=not job.muted,applied=0,page=job.page)
        if job.muted:
            if op in ("finish","watch_end"):self.done(job)
            return (cleared,None) if op=="begin_output" else cleared
        if op=="host_status":
            out.status(args["text"])
            return {}
        if op=="watch_end":
            self.done(job,args["message"])
            return {}
        if op=="begin_output":
            include=args.get("image",False)
            check(type(include)is bool,"image must be a boolean")
            meta,png=out.begin(include)
            meta["page"]=job.page
            job.relayout=False
            return meta,png
        if op in ("surface_draw","surface_change"):
            if job.relayout:return cleared
            check(out.frame is not None,"请先调用 begin_output。")
            return (out.draw if op=="surface_draw" else out.change)(args,local=True)
        if op=="text":
            ident=args.get("message_id")
            if ident:
                check(type(ident)is str and len(ident)<=128,"invalid message identifier")
                if ident==job.hidden_id:return cleared
                job.last_id=ident
            text=args.get("text")
            speed=args.get("cps",0)
            check(type(text)is str and len(text)<=262144,"invalid text")
            check(type(speed)in(int,float) and 0<=speed<=4000,"cps 0..4000")
            if job.relayout and text:
                self.invoke(job,"begin_output",{"image":False})
            if job.page and not out.transcript:text=text.lstrip("\r\n")
            return out.text(text,speed,phase=args.get("phase","answer"),complete=args.get("complete") is True)
        if op=="finish":
            result=cleared if job.page and not out.drawn and not out.transcript else out.finish()
            self.done(job)
            return result
        raise ValueError("unsupported operation")

    def input(self,msg):
        op=msg["ev"]
        if op in ("exit","closed","raised"):self.serving=False
        elif op=="ready":
            self.shortcut=msg["shortcut"]
            self.clear_mode=msg.get("clearMode","page")
        elif op=="mode":
            try:
                self.mode(msg["host"],msg["enabled"])
                self.front.send("mode",enabled=bool(self.host),thread="")
                if self.directory:self.load_sessions()
            except Exception:
                self.front.send("mode",enabled=bool(self.host),text="请检查热键占用、桌面或已有连接。")
        elif op=="suspended":
            if self.current:
                self.stop(erase=True)
                self.stage.send("clear")
        elif op=="sessions":self.load_sessions(msg.get("more",False))
        elif op=="select":self.switch_target(msg["id"])
        elif op=="input":self.accept(msg)
        elif op=="copy" and self.current:self.current.out.button("copy")
        elif op=="stop":self.stop()
        elif op=="erase" and self.current and self.current.seq==msg.get("seq"):self.erase(msg["mode"])
        elif op=="clear_mode":self.clear_mode=msg["mode"]
        elif op=="page_follow":self.ui.set_follow(msg["mode"])
        elif op=="media_mark" and self.host:
            generation=self.generation
            def mark():
                import marker
                self.messages.put(("mark",generation,dict(seq=msg["seq"],stamp=marker.once()),None))
            self.launch(mark)

    def stage_events(self):
        batch=self.stage.events(limit=128)
        if batch["closed"]:raise StageError("画层连接已断开。")
        for event in batch["events"]:
            job=self.current
            if not job or event.get("epoch")!=job.epoch:continue
            op=event.get("ev")
            if op=="paused":
                if event.get("reason")=="user":self.erase(self.clear_mode)
                else:self.stop(erase=True)
            elif op=="follow_unavailable" and not job.muted and not job.cancel.is_set():
                self.front.send("note",text="部分标注无法随动，可在「标注随动」中选择局部比对。")
            elif op=="pointer" and not job.muted and not job.cancel.is_set():
                view=self.ui.visuals.get(event.get("id"))
                if view:view.pointer(event)
            elif op=="action" and event.get("id") in {item["id"] for item in job.out.drawn}:
                with contextlib.suppress(StaleFrame,ValueError,StageError):
                    job.out.button(event.get("action"),event["id"])

    def process(self,packet):
        op,job,args,promise=packet
        if op=="list":
            if job!=self.generation or not self.directory:return
            self.loading=False
            more,result=args
            if type(result)is str:
                self.front.send("sessions",items=[],append=more,more=False,text=result)
                return
            rows,targets,has_next=result
            if not more:self.targets.clear()
            self.targets.update(targets)
            self.front.send("sessions",items=rows,append=more,more=has_next)
            return
        if op=="mark":
            if self.host and job==self.generation:self.front.send("media_mark",**args)
            return
        try:
            if op=="external":
                check(args[0]==self.generation,"connection closed")
                result=self.call_external(args[1])
            else:result=self.invoke(job,op,args)
        except Exception as error:
            owner=self.current
            page=owner.page if owner else None
            if isinstance(error,StageError) and owner:self.stage_events()
            if owner and self.current is owner and owner.page!=page:
                result=dict(cleared=True,needs_layout=not owner.muted,muted=owner.muted,applied=0,page=owner.page)
                action=args[1].get("op") if op=="external" else op
                if action=="begin_output":result=dict(geometry=result,image=None) if op=="external" else (result,None)
                if action=="finish":self.done(owner)
            else:
                promise.set_exception(error)
                return
        promise.set_result(result)

    def step(self):
        self.stage_events()
        for _ in range(12):
            try:msg=self.front.q.get_nowait()
            except queue.Empty:break
            self.input(msg)
            if not self.serving:return
        if self.ui.visuals:
            for reason in self.ui.pump_visuals():self.front.send("note",text=reason[:100])
        try:self.process(self.messages.get(timeout=.012 if self.ui.visuals else .04))
        except queue.Empty:pass

    def run(self):
        try:
            while self.serving:self.step()
        finally:
            self.serving=False
            self.mode(None,False)
            from visual_worker import drain
            drain()
            deadline=time.monotonic()+4
            for thread in self.workers:thread.join(max(0,deadline-time.monotonic()))

def practice(question,send):
    """No model or network. Free text is displayed literally."""
    meta,_=send("begin_output",{"image":False})
    if question.startswith("/画笺"):
        want=question[3:].strip() or meta.get("library",{}).get("preferred_theme") or "river"
        key=next((k for k,v in themes.BOOK.items() if want in (k,v["label"])),None)
        if key:
            send("surface_draw",themes.packet(key))
            question="**"+themes.BOOK[key]["label"]+"**\n\n这是本机示例。可在「默认画笺」里切换风格。"
        else:question="可选画笺有 "+"、".join(r["label"] for r in themes.BOOK.values())+"。"
    send("text",dict(text=question,cps=34 if len(question)<300 else 0,complete=True))
    send("finish",{})

def main(mode,tray=False):
    with Composer(BASE,mode,tray) as front, Stage(BASE) as stage, Desktop(stage) as desktop:
        Dialogue(desktop,front).run()

if __name__=="__main__":
    try:main(sys.argv[1] if len(sys.argv)>1 else "agentsoul","--tray" in sys.argv)
    except Exception:
        if sys.stderr is not None:raise
        ctypes.windll.user32.MessageBoxW(None,"请检查依赖、桌面状态与完整的 app 文件夹。","Desktop Canvas",0x30)
        raise SystemExit(1)
