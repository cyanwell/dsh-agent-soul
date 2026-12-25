"""Synthetic desktop tests use the shipping renderer with no display capture."""
import os,sys,threading,contextlib,time,queue
from types import SimpleNamespace
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]/"app"
sys.path.insert(0,str(ROOT))
from stage import preview,StageError
from PIL import Image
W,H=1240,720
D=dict(id=0,size=[W,H],scale=1,work=[0,0,W,H],physical=[0,0,W,H])

def frame(*args,**kwargs):return Image.new("RGB",(W,H),"#fffef9"),None,[0,0,W,H],D["work"]
def composer(log):
    return SimpleNamespace(send=lambda k,**m:log.append((k,m)),revoked=threading.Event(),
        q=queue.Queue(),at_output=lambda:contextlib.nullcontext(None))

class Replay:
    done=False
    base=ROOT
    def __init__(self):
        self.epoch=0
        self.reset()
    def reset(self):
        self.actions=[]
        self.png=None
        self.state={"objects":[]}
    def events(self,**options):return dict(events=[],closed=False)
    def send(self,op,**kw):
        if op=="info":
            return dict(displays=[D],desktop_ready=True,paused=False,library=dict(
                skins=[p.stem for p in (ROOT/"skins").glob("*.json")],
                images=[p.parent.name+"."+p.stem for p in (ROOT/"assets").glob("*/*.png")],modules=[]))
        if op in ("dialogue","submit","clear"):
            self.reset()
            if op=="submit":self.epoch+=1
        if op in ("dialogue","submit","state","clear"):
            return {**self.state,"epoch":self.epoch,"paused":False,"canvases":[{}]}
        if op in ("visual_frame","visual_stop"):
            if kw.get("epoch")!=self.epoch:raise StageError("stale preview page")
            # Preview replays one page at a time. Native validation still
            # checks ownership, serial, index, dimensions and frozen state.
            kw["epoch"]=0
        return self.apply([dict(op=op,**kw)])
    def apply(self,ops):
        actions=self.actions+ops
        image,info=preview(actions,W,H,base=ROOT,frame_ms=60000)
        self.actions=actions
        self.state=info["state"]
        self.png=image
        return {}

def settle(app,timeout=30):
    stop=time.monotonic()+timeout
    while app.current.busy and time.monotonic()<stop:app.step()
    assert not app.current.busy
