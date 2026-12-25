"""AgentSoul directory and public output. All model interaction stays inside the paired host."""
from __future__ import annotations
import asyncio,contextlib,datetime,time,uuid
from dataclasses import dataclass,replace
import acp_adapter
from soul_pair import HostError

PAGE=80
@dataclass(frozen=True)
class Room:
    host:str
    thread:str
    sid:str
    cwd:str
    label:str

def bind_new(old,sid):
    key=thread_key(old.host,sid)
    return replace(old,sid=sid,thread=key,label="新对话",cwd=old.cwd or acp_adapter.root_for("agentsoul"))

def thread_key(host,sid):
    return uuid.uuid5(uuid.NAMESPACE_OID,host+sid).hex if len(sid)>180 else sid

def visible(value,limit):
    return " ".join(str(value or "").replace("\0","").split())[:limit]

def timestamp(when):
    try:
        stamp=(datetime.datetime.fromisoformat(when.replace("Z","+00:00")) if isinstance(when,str)
               else datetime.datetime.fromtimestamp(when/(1000 if when>1e11 else 1)))
        return stamp.astimezone().strftime("%m-%d %H:%M")
    except (ValueError,TypeError,AttributeError,OverflowError,OSError):return ""

async def interruptible(task,signal):
    worker=asyncio.create_task(task)
    try:
        while not worker.done():
            if signal.is_set():
                worker.cancel()
                with contextlib.suppress(asyncio.CancelledError,Exception):await worker
                raise HostError("已停止桌面连接。")
            await asyncio.wait([worker],timeout=.12)
        return await worker
    finally:
        if not worker.done():worker.cancel()

class Directory:
    def __init__(self,host="agentsoul"):
        from threading import Event
        if host!="agentsoul":raise HostError("请先选择 AgentSoul。")
        self.host=host
        self.cancel=Event()
        self.reset()

    def reset(self):
        self.pending=[]
        self.seen=set()
        self.cursors=set()
        self.cursor=None

    def close(self):self.cancel.set()

    def list(self,more=False):
        if not more:self.reset()
        if not self.pending and (not more or self.cursor):
            rows,nxt=asyncio.run(interruptible(acp_adapter.listing(self.host,self.cursor),self.cancel))
            if not more:
                self.pending.append((Room(self.host,"new-"+uuid.uuid4().hex,"","","新建对话"),"首次发送时创建",""))
            for row in rows:
                if type(row)is not dict:continue
                sid=row.get("sessionId")
                if not isinstance(sid,str) or not 1<=len(sid)<=400 or any(ord(c)<32 for c in sid) or sid in self.seen:continue
                self.seen.add(sid)
                cwd=row.get("cwd") or ""
                if type(cwd)is not str or len(cwd)>32766 or "\0" in cwd:continue
                title=visible(row.get("title"),130) or "未命名会话"
                key=thread_key(self.host,sid)
                item=Room(self.host,key,sid,cwd,title)
                self.pending.append((item,visible(row.get("project") or "AgentSoul",52),timestamp(row.get("updatedAt"))))
            self.cursor=nxt if type(nxt)is str and 0<len(nxt)<=4096 and nxt not in self.cursors else None
            if self.cursor:self.cursors.add(self.cursor)
        batch=self.pending[:PAGE]
        del self.pending[:PAGE]
        records={r.thread:r for r,p,t in batch}
        display=[dict(id=r.thread,title=r.label,project=p,time=t,live=False,recent=False,create=not r.sid) for r,p,t in batch]
        return display,records,bool(self.pending or self.cursor)

    def validate(self,room,q):
        if not room or room.host!=self.host:raise HostError("请选择当前宿主中的会话。")
        if any(f["type"]!="text" for f in q.get("attachments",[])):
            raise HostError("此连接只接收文字和文本资料，正文也未发送。")

class PublicOutput:
    """Batch visible fragments. A new message ID is the boundary after a user clears the page."""
    def __init__(self,room,send,cancel):
        self.room=room
        self.send=send
        self.cancel=cancel
        self.parts=[]
        self.epoch=0
        self.message=None
        self.count=0
        self.last=0
        self.began=False

    def status(self,text):
        if not self.cancel.is_set():self.send("host_status",{"text":text})

    def connected(self,sid):
        if not self.room.sid:self.send("host_bound",{"sid":sid,"room":self.room})

    def add(self,text,ident=None):
        if not text or not isinstance(text,str) or self.cancel.is_set():return
        if ident and isinstance(ident,str):
            if self.message and self.message!=ident:
                self.flush()
                self.epoch+=1
                self.parts.append("\n\n")
            self.message=ident
        self.count+=len(text)
        if self.count>500000:raise HostError("公开回复超过本轮显示上限，请在 AgentSoul 查看完整内容。")
        self.parts.append(text)
        if time.monotonic()-self.last>.075 or len(self.parts)>72 or len(text)>1600:self.flush()

    def flush(self):
        if not self.parts or self.cancel.is_set():return
        text="".join(self.parts)
        self.parts=[]
        if not self.began:
            self.send("begin_output",{"image":False})
            self.began=True
        for i in range(0,len(text),3200):
            self.send("text",dict(text=text[i:i+3200],phase="answer",message_id="reply-"+str(self.epoch)))
        self.last=time.monotonic()

class NativeTurn:
    def __init__(self,room,cancel):
        self.room=room
        self.cancel=cancel

    def run(self,question,send):
        out=PublicOutput(self.room,send,self.cancel)
        try:
            task=acp_adapter.run(self.room.host,self.room,question,out)
            asyncio.run(interruptible(task,self.cancel))
        finally:
            if not self.cancel.is_set():out.flush()
        if self.cancel.is_set():return
        if out.began:send("finish",{})
        else:send("watch_end",{"message":"未收到可显示的公开回复，请查看原会话。"})
