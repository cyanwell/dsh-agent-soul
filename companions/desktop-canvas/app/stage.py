"""Minimal synchronous host binding for DesktopCanvas. The renderer remains independent."""
from __future__ import annotations
import collections,contextlib,json,subprocess,threading,time
from pathlib import Path
from queue import Queue,Empty

BASE=Path(__file__).resolve().parent

class StageError(Exception):pass

def preview(actions,width=960,height=540,*,scale=1,frame_ms=7500,base=BASE):
    """Return (transparent PNG bytes, metadata). Never opens a live overlay."""
    params=encode(dict(width=width,height=height,scale=scale,frame_ms=frame_ms,actions=actions))
    if len(params)>3380000:raise StageError("preview envelope too large")
    try:
        job=subprocess.run([str(Path(base)/"CanvasPreview.exe")],cwd=base,input=params,timeout=20,
            stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,creationflags=subprocess.CREATE_NO_WINDOW)
        header,_,png=job.stdout.partition(b"\n")
        meta=json.loads(header)
    except (ValueError,subprocess.TimeoutExpired,OSError) as ex:raise StageError("preview unavailable") from ex
    if job.returncode or not meta.get("ok"):
        raise StageError("preview index %s: %s"%(meta.get("index",-1),meta.get("error","invalid scene")))
    if not png.startswith(b"\x89PNG\r\n\x1a\n"):raise StageError("preview incomplete")
    return png,meta

def encode(message):
    return json.dumps(message,ensure_ascii=False,separators=(",",":"),allow_nan=False).encode('utf-8')+b'\n'

class Stage:
    def __init__(self,base=BASE):
        self.base=Path(base)
        self.lock=threading.RLock()
        self.replies=Queue()
        self.incoming=collections.deque(maxlen=256)
        self.cv=threading.Condition()
        self.dropped=0;self.n=0;self.done=False
        self.child=subprocess.Popen([str(self.base/"CanvasStage.exe"),"--stdio"],cwd=self.base,stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,creationflags=subprocess.CREATE_NO_WINDOW)
        self.thread=threading.Thread(target=self._read,name='stage-public-events',daemon=True)
        self.thread.start()

    def _read(self):
        try:
            for line in self.child.stdout:
                packet=json.loads(line)
                if 'ev' in packet:
                    with self.cv:
                        if len(self.incoming)==self.incoming.maxlen:self.dropped+=1
                        self.incoming.append(packet);self.cv.notify_all()
                else:self.replies.put(packet)
        except (OSError,ValueError):pass
        finally:
            self.done=True;self.replies.put(None)
            with self.cv:self.cv.notify_all()

    def send(self,op,**fields):
        with self.lock:
            if 'n' in fields:raise StageError("request number belongs to the bridge")
            if self.done:raise StageError("renderer closed")
            self.n+=1
            payload=encode(dict(n=self.n,op=op,**fields))
            if len(payload)>3380000:raise StageError("message too large")
            try:
                self.child.stdin.write(payload);self.child.stdin.flush()
                packet=self.replies.get(timeout=9)
            except (Empty,OSError,ValueError) as ex:
                self.done=True
                raise StageError("missing renderer acknowledgement") from ex
            if packet is None:raise StageError("renderer disconnected")
            if not packet.get("ok"):raise StageError(packet.get("error","request refused"))
            if packet.get("n")!=self.n:raise StageError("bad renderer sequence")
            return packet["data"]

    def apply(self,actions):
        if type(actions) is not list or not 1<=len(actions)<=100:raise StageError("1 to 100 operations required")
        replies=[]
        for i,item in enumerate(actions):
            try:
                if type(item) is not dict or not isinstance(item.get("op"),str) or item["op"] in ("quit","resume"):
                    raise StageError("invalid operation")
                replies.append(self.send(**item))
            except (StageError,TypeError,ValueError) as exc:
                raise StageError(f"index {i}, {i} applied: {exc}") from exc
        return {"applied":len(replies),"receipts":replies}

    def events(self,wait_ms=0,limit=40):
        if type(wait_ms) is not int or not 0<=wait_ms<=20000 or type(limit) is not int or not 1<=limit<=128:
            raise StageError("wait_ms must be 0..20000 and limit 1..128")
        with self.cv:
            if not self.incoming and not self.done:self.cv.wait(wait_ms/1000)
            data=[self.incoming.popleft() for _ in range(min(limit,len(self.incoming)))]
            lost=self.dropped;self.dropped=0
            return dict(events=data,skipped=lost,closed=self.done)

    def settle(self,timeout=8):
        until=time.monotonic()+timeout
        while True:
            report=self.send("state")
            if not report["busy"]:return report
            if time.monotonic()>until:raise TimeoutError('animation still running')
            time.sleep(.025)

    def close(self):
        with self.lock:
            if self.child.poll() is None:
                if not self.done:
                    with contextlib.suppress(Exception):self.send("quit")
                with contextlib.suppress(OSError):self.child.stdin.close()
                try:self.child.wait(timeout=2)
                except subprocess.TimeoutExpired:self.child.terminate();self.child.wait(timeout=3)
            self.thread.join(.7)
            with contextlib.suppress(OSError):self.child.stdin.close();self.child.stdout.close()
    def __enter__(self):return self
    def __exit__(self,*args):self.close()

