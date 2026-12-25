"""Actual local named pipe and Node.js client, paired with a fictional desktop and native renderer."""
import contextlib,subprocess,sys,time
from pathlib import Path
from unittest.mock import patch
sys.path.insert(0,str(Path(__file__).resolve().parent))
from fake import ROOT,frame,composer,Replay
from desktop import Desktop
from dialogue import Dialogue

def test():
    events=[]
    with Desktop(Replay()) as ui,patch("desktop.acquire",side_effect=frame) as snap:
        app=Dialogue(ui,composer(events))
        app.mode("bridge",True)
        try:
            app.input(dict(ev="input",seq=1,host="bridge",text="握手测试",theme="river",files=[]))
            proc=subprocess.Popen(["node",str(ROOT.parent/"sdk/example.mjs")],cwd=ROOT.parent,
                creationflags=subprocess.CREATE_NO_WINDOW,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
            try:
                until=time.monotonic()+35
                while proc.poll() is None and time.monotonic()<until:app.step()
                assert proc.poll() is not None,"timeout"
                log,err=proc.communicate()
                assert proc.returncode==0 and b"done" in log,err.decode("utf-8","replace")[-500:]
            finally:
                if proc.poll() is None:proc.kill();proc.wait()
            job=app.current
            assert job.claimed and not job.busy and not job.out.disclosed
            assert "画层已连接" in job.out.transcript and snap.call_count==1
            assert any(item["op"]=="patch" for item in ui.stage.actions)
            assert any(item["op"]=="write" for item in ui.stage.actions)
            app.input(dict(ev="input",seq=2,host="bridge",text="下一轮",files=[]))
            try:app.call_external(dict(op="text",turn=job.token,args={"text":"过时"}))
            except ValueError:pass
            else:raise AssertionError("stale turn accepted")
            assert snap.call_count==1 and not app.current.out.transcript
        finally:app.mode(None,False)
    print("PASS   Windows pipe, Node client, ink, theme override, one fictional frame, old turns rejected")
if __name__=="__main__":test()
