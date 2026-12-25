"""Offline, non-visible health check. Neither starts the live overlay nor opens a host."""
from pathlib import Path
import sys,os,hashlib,json,tempfile,io,contextlib,zipfile
from unittest.mock import patch
sys.path.insert(0,str(Path(__file__).resolve().parent))
from fake import ROOT,Replay,composer,frame,settle
from desktop import Desktop
from stage import preview
from dialogue import Dialogue
from PIL import Image
import aiohttp,win32crypt,numpy,pypdf,soul_pair,themes
from surface import Output

def verify():
    listing=ROOT.parent/"SHA256SUMS"
    if listing.exists() and "--source" not in sys.argv:
        for row in listing.read_text("utf-8").splitlines():
            digest,path=row.split("  ",1)
            p=(ROOT.parent/path).resolve()
            assert p.is_relative_to(ROOT.parent) and hashlib.sha256(p.read_bytes()).hexdigest()==digest,path
    for name in ("DesktopCanvas.exe","app/CanvasStage.exe","app/CanvasComposer.exe","app/CanvasPreview.exe"):
        assert (ROOT.parent/name).read_bytes()[:2]==b"MZ",name
    for mod in ROOT.rglob("*.py"):compile(mod.read_bytes(),mod.name,"exec")
    with tempfile.TemporaryDirectory(prefix="canvas-check-") as folder,patch.dict(os.environ,{"LOCALAPPDATA":folder}):
        os.environ.pop("CANVAS_SOUL_TOKEN",None)
        soul_pair.save(8898,"offline-round-trip")
        assert soul_pair.config()==(8898,"offline-round-trip")
    print("PASS   Python, Windows DPAPI, native programs and package")

def ink():
    actions=[dict(op="ink",id="pin",rect=[0,0,440,196],ttl=0),
             dict(op="stroke",id="pin",path="flow",phase="begin",points=[[10,10,.5],[80,70,.8]],width=5,ms=180),
             dict(op="stroke",id="pin",path="flow",phase="end",points=[[224,84,.1]],ms=130),
             dict(op="write",id="pin",path="pen",text="你好",x=15,y=90,size=34,cps=6),
             dict(op="write",id="pin",path="pen",text=" Canvas")]
    png,status=preview(actions,440,210)
    with Image.open(io.BytesIO(png)) as image:assert image.mode=="RGBA" and image.getbbox()
    assert not status["state"]["busy"] and status["state"]["objects"][0]["detail"]["fallback"]==0
    print("PASS   streaming pen, Chinese and English handwriting")

def layouts():
    assert len(themes.BOOK)==8
    for name in themes.BOOK:
        stage=Replay()
        with Desktop(stage) as ui,patch("desktop.acquire",side_effect=frame) as snap:
            ui.enable()
            out=Output(ui,composer([]),ui.submit(),dict(theme=name))
            meta,png=out.begin(False)
            assert not png and len(meta["library"]["themes"])==8
            out.draw(themes.packet(name))
            out.text("主标题\n\n简短的正文。")
            out.finish()
            assert len(stage.state["objects"])==4 and not out.omitted and snap.call_count==1
    print("PASS   8 themes, 40 art assets and native text")

def flowing():
    log=[]
    stage=Replay()
    with Desktop(stage) as ui,patch("desktop.acquire",side_effect=frame) as snap:
        app=Dialogue(ui,composer(log))
        app.mode("practice",True)
        try:
            app.input(dict(ev="input",seq=1,host="practice",text="/画笺 青岚",files=[]))
            settle(app)
            assert app.current.out.transcript.startswith("**青岚**")
            app.mode(None,False)
            app.mode("practice",True)
            app.input(dict(ev="input",seq=2,host="practice",text="甲乙 "*1200,theme="selene",files=[]))
            settle(app)
            assert stage.state["objects"][0]["detail"]["reader"]["pages"]>1
            assert app.current.out.copy_text()=="甲乙 "*1199+"甲乙"
            assert snap.call_count==2
            app.erase("page")
            assert not app.current
        finally:app.mode(None,False)
        ui.enable()
        out=Output(ui,composer(log),ui.submit(),{"theme":"bloom"})
        out.begin(False)
        out.text("处理中",phase="progress")
        small=out.drawn[0]["rect"]
        body="这是最终回答，分段阅读。\n"*160
        out.text(body,phase="answer",complete=True)
        big=out.drawn[0]["rect"]
        info=stage.state["objects"][0]["detail"]["reader"]
        assert big[2]*big[3]>2*small[2]*small[3] and info["page"]==1 and info["pages"]>1
        assert out.copy_text()==body and snap.call_count==3
    print("PASS   short progress to full answer, page reset, pagination and reflow")

if __name__=="__main__":
    with patch("deskframe.snapshot",side_effect=AssertionError("Live screen capture is forbidden by this test")):
        verify()
        ink()
        layouts()
        flowing()
    print("OK     No account required. No live pixels or model calls.")
