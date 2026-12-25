"""Desktop Canvas local RPC client. For Windows processes belonging to the active user."""
from __future__ import annotations
import argparse,base64,ctypes,json,os,sys,time
import win32api,win32security,win32file,win32pipe,win32con,pywintypes
from pathlib import Path
def identity():
    token=win32security.OpenProcessToken(win32api.GetCurrentProcess(),win32con.TOKEN_QUERY)
    try:sid=win32security.GetTokenInformation(token,win32security.TokenUser)[0]
    finally:token.Close()
    n=ctypes.c_ulong()
    if not ctypes.windll.kernel32.ProcessIdToSessionId(os.getpid(),ctypes.byref(n)):raise OSError("session unavailable")
    return sid,n.value
def address():
    sid,n=identity()
    return "\\\\.\\pipe\\DesktopCanvas.Dialogue."+str(n)+"."+win32security.ConvertSidToStringSid(sid)

def read_message(handle,cap):
    blocks=[];size=0
    while True:
        status,piece=win32file.ReadFile(handle,65536)
        size+=len(piece)
        if size>cap:raise ValueError("消息过大")
        blocks.append(piece)
        if not status:return b"".join(blocks)
        if status!=234:raise OSError("管道读取失败")

def ask(op="status",turn=None,args=None,*,endpoint=None):
    name=endpoint or address()
    request=json.dumps({"op":op,"turn":turn,"args":args or {}},ensure_ascii=False,allow_nan=False).encode("utf-8")
    if len(request)>3350000:raise ValueError("单次请求不能超过 3.35 MB")
    try:
        for attempt in range(5):
            try:
                pipe=win32file.CreateFile(name,win32con.GENERIC_READ|win32con.GENERIC_WRITE,0,None,win32con.OPEN_EXISTING,
                                           0x00100000,None)
                break
            except pywintypes.error as ex:
                if ex.winerror!=231 or attempt==4:raise
                win32pipe.WaitNamedPipe(name,1200)
        try:
            win32pipe.SetNamedPipeHandleState(pipe,win32pipe.PIPE_READMODE_MESSAGE,None,None)
            win32file.WriteFile(pipe,request)
            result=json.loads(read_message(pipe,65000000))
        finally:pipe.Close()
    except pywintypes.error as ex:
        if op=="status" and ex.winerror in (2,3,231):return {"enabled":False,"pending":False}
        raise RuntimeError("请检查独立输入框是否已选择并开启「外接宿主」。") from None
    if not result.get("ok"):raise RuntimeError(result.get("error","调用未完成"))
    return result["data"]

# The JavaScript SDK invokes this process once per call. No message or frame is on the command line.
if __name__=="__main__":
    try:
        data=json.loads(sys.stdin.buffer.read(3_400_001))
        if type(data)is not dict or not set(data)<={"op","turn","args"}:raise ValueError("Invalid request")
        payload=dict(ok=True,result=ask(**data))
    except (ValueError,RuntimeError) as err:payload=dict(ok=False,error=str(err)[:240])
    except Exception:payload=dict(ok=False,error="Desktop Canvas connection failed")
    sys.stdout.buffer.write(json.dumps(payload,ensure_ascii=False,separators=(",",":")).encode("utf-8"))
