"""Pair and project through the upstream WebSocket/runner with a deterministic local model."""
import asyncio, os, json, sys, time, subprocess, threading, tempfile
from dataclasses import replace
from pathlib import Path
from unittest.mock import patch
from types import SimpleNamespace
import queue,contextlib
sys.path.insert(0,str(Path(__file__).resolve().parent))
from fake import ROOT,W,H,D,Replay
from PIL import Image
from dialogue import Dialogue
from desktop import Desktop
import acp_adapter,host_routes,soul_pair

def check(ref):
    with tempfile.TemporaryDirectory(prefix="canvas-acp-test-") as folder,patch.dict(os.environ,{"LOCALAPPDATA":folder}):
        os.environ.pop("CANVAS_SOUL_TOKEN",None)
        p=subprocess.Popen(["node",str(Path(__file__).with_name("agentsoul-server.mjs")),str(ref.resolve()),folder],
                    cwd=folder,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            line=p.stdout.readline()
            if not line:raise RuntimeError(p.stderr.read(1000).decode("utf-8","replace"))
            startup=json.loads(line)
            token=asyncio.run(soul_pair.pair(startup["port"],startup["code"]))
            soul_pair.save(startup["port"],token)
            assert (soul_pair.home()/"soul-device.bin").read_bytes().find(token.encode())<0
            assert soul_pair.config()==(startup["port"],token)
            client=host_routes.Directory("agentsoul")
            rows,index,more=client.list()
            assert len(rows)==2 and not more
            room=index[startup["sid"]]
            new=next(r for r in index.values() if not r.sid)
            async def extra():
                async with acp_adapter.Soul() as link:
                    rpc=acp_adapter.Rpc("agentsoul",link)
                    await rpc.connect()
                    assert not rpc.cap["promptCapabilities"]["image"]
                    new_id=await rpc.attach(new)
                    assert new_id and new_id!=room.sid
                    await rpc.attach(room)
                    out=host_routes.PublicOutput(room,lambda *a:None,threading.Event())
                    for _ in range(2):
                        await rpc.prompt(room.sid,[dict(type="text",text="测试幂等")],out,"same-prompt")
            asyncio.run(extra())
            log=[]
            f=SimpleNamespace(send=lambda k,**m:log.append((k,m)),revoked=threading.Event(),
                         q=queue.Queue(),at_output=lambda:contextlib.nullcontext(None))
            class Stage(Replay):
                base=ROOT
                def events(self,**options):return dict(events=[],closed=False)
            with Desktop(Stage()) as ui,patch("desktop.acquire",return_value=(Image.new("RGB",(W,H),"#fffef4"),None,[0,0,W,H],D["work"])) as grab:
                app=Dialogue(ui,f)
                app.input(dict(ev="mode",host="agentsoul",enabled=True))
                app.process(app.messages.get(timeout=10))
                assert room.thread in app.targets
                app.switch_target(room.thread)
                args=dict(ev="input",seq=1,host="agentsoul",thread=room.thread,text="本地样例 25",files=[],pointer=[1,2],display_point=[2,4])
                app.input(args)
                stop=time.monotonic()+30
                while app.current.busy and time.monotonic()<stop:app.step()
                assert not app.current.busy and app.current.out.transcript=="**画层已连接**\n\n本地样例 25",str(log[-2:])
                assert grab.call_count==1 and not app.current.out.disclosed
                assert app.current.out.chunks>1
                assert ui.stage.png and ui.stage.state["objects"][0]["detail"]["reader"]["characters"]>0
                n=app.current.out.chunks
                app.mode(None,False)
                assert not app.current and not app.room and not app.targets
        finally:
            p.stdin.close()
            try:p.wait(timeout=6)
            except subprocess.TimeoutExpired:p.terminate();p.wait(timeout=3)
            tail=p.stdout.readline()
            p.stdout.close();p.stderr.close()
        assert json.loads(tail)["runs"]==2,"same request was repeated or the real prompt did not reach the fixture"
        print(json.dumps(dict(version=startup["version"],pair=True,local_storage="DPAPI",new=True,resume=True,
                         sessions=True,model="fixture",turns=2,duplicate_filtered=True,
                         public_chunks=n,observations=1,transmitted_pixels=0,native_preview=True)))
if __name__=="__main__":check(Path(sys.argv[1]))
