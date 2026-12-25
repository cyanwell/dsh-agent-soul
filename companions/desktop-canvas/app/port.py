"""One local named pipe, installed only while the user selects the external host.
No listener on the network. One request per connection, JSON in both directions."""
from __future__ import annotations
import contextlib,ctypes,json,os,sys,threading,time
from pathlib import Path
import win32api,win32security,win32file,win32pipe,win32con,pywintypes
from stage import BASE
from canvas_client import identity,address,read_message

def permissions():
    attrs=pywintypes.SECURITY_ATTRIBUTES()
    sid,_=identity()
    acl=win32security.ACL()
    acl.AddAccessAllowedAce(win32security.ACL_REVISION,win32con.GENERIC_ALL,sid)
    attrs.SECURITY_DESCRIPTOR.SetSecurityDescriptorDacl(1,acl,0)
    attrs.bInheritHandle=False
    return attrs

class LocalPort:
    def __init__(self,callback,name=None):
        self.call=callback;self.name=name or address()
        self.done=threading.Event()
        self.handle=win32pipe.CreateNamedPipe(self.name,win32pipe.PIPE_ACCESS_DUPLEX|0x80000,
              win32pipe.PIPE_TYPE_MESSAGE|win32pipe.PIPE_READMODE_MESSAGE|8,1,131072,131072,400,permissions())
        self.thread=threading.Thread(target=self.listen,name="desktop-host-port",daemon=True)
        self.thread.start()
    def listen(self):
        h=self.handle
        try:
            while not self.done.is_set():
                try:
                    try:win32pipe.ConnectNamedPipe(h,None)
                    except pywintypes.error as e:
                        if e.winerror!=535:raise
                    if self.done.is_set():break
                    try:
                        raw=read_message(h,3350000)
                        request=json.loads(raw)
                        if self.done.is_set():break
                        data=self.call(request)
                        if self.done.is_set():break
                        response={"ok":True,"data":data}
                    except Exception as e:response={"ok":False,"error":str(e)[:280] or "本轮已结束"}
                    win32file.WriteFile(h,json.dumps(response,ensure_ascii=False,separators=(",",":")).encode("utf-8"))
                    win32file.FlushFileBuffers(h)
                except pywintypes.error:
                    if self.done.is_set():break
                finally:
                    with contextlib.suppress(pywintypes.error):win32pipe.DisconnectNamedPipe(h)
        finally:h.Close()
    def close(self):
        self.done.set()
        # ConnectNamedPipe and ReadFile here are synchronous on this one worker.
        # Never call DisconnectNamedPipe from the UI while a connect is blocking.
        for _ in range(4):
            if not self.thread.is_alive():return
            with contextlib.suppress(Exception):
                task=win32api.OpenThread(1,False,self.thread.native_id)
                try:ctypes.windll.kernel32.CancelSynchronousIo(ctypes.c_void_p(int(task)))
                finally:task.Close()
            self.thread.join(.07)
            if not self.thread.is_alive():return
            with contextlib.suppress(Exception):
                p=win32file.CreateFile(self.name,win32con.GENERIC_READ|win32con.GENERIC_WRITE,0,None,win32con.OPEN_EXISTING,0x100000,None)
                p.Close()
            self.thread.join(.05)
