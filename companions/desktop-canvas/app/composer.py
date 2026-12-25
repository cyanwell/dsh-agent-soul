"""A single native draft, opened by the user. It never sees screen pixels."""
from __future__ import annotations
import contextlib,json,queue,subprocess,threading,uuid,os
from stage import BASE,encode

class Composer:
    def __init__(self,base=BASE,mode="agentsoul",tray=False):
        self.child=subprocess.Popen([str(base/"CanvasComposer.exe"),"--stdio",mode,*(["--tray"] if tray else [])],cwd=base,stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,creationflags=subprocess.CREATE_NO_WINDOW)
        self.q=queue.Queue()
        self.ready=threading.Event();self.ticket=None;self.bounds=None
        self.revoked=threading.Event()
        self.reader=threading.Thread(target=self.read,daemon=True);self.reader.start()
    def read(self):
        try:
            for line in self.child.stdout:
                msg=json.loads(line)
                if msg.get("ev")=="mode":
                    if msg.get("enabled"):self.revoked.clear()
                    else:self.revoked.set()
                if msg.get("ev") in ("exit","suspended"):self.revoked.set()
                if msg.get("ev")=="input":self.revoked.clear()
                if msg.get("ev")=="prepared":
                    if msg["ticket"]==self.ticket:self.bounds=msg.get("bounds");self.ready.set()
                else:self.q.put(msg)
        finally:self.revoked.set();self.q.put({"ev":"closed"})
    def send(self,op,**kw):
        self.child.stdin.write(encode(dict(op=op,**kw)));self.child.stdin.flush()
    @contextlib.contextmanager
    def at_output(self):
        self.ready.clear();self.bounds=None;self.ticket="s"+uuid.uuid4().hex
        try:
            self.send("prepare",ticket=self.ticket)
            if not self.ready.wait(3):raise RuntimeError("输入框没有准备好，已停止本次取景")
            yield self.bounds
        finally:
            self.ticket=None
    def close(self):
        with contextlib.suppress(Exception):self.child.stdin.close()
        try:self.child.wait(timeout=3)
        except subprocess.TimeoutExpired:self.child.terminate();self.child.wait(timeout=2)
        self.reader.join(.5);self.child.stdout.close()
    def __enter__(self):return self
    def __exit__(self,*args):self.close()
