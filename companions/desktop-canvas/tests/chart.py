"""Optional local browser integration. No live desktop, server or credentials."""
import contextlib,io,base64,sys,time
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parent))
from unittest.mock import patch
from fake import ROOT,Replay,frame,composer
from desktop import Desktop
from surface import Output
from visual_worker import VisualWorker
from PIL import Image
from stage import StageError

@contextlib.contextmanager
def live(visual):
    v=VisualWorker(dict(id="view",size=[440,300],visual=visual),1)
    try:
        v.wait(lambda:None)
        initial=v.first
        v.bind(5,18)
        yield v,initial
    finally:
        v.close()
        assert v.done.wait(7) and v.child.poll() is not None

def changed(v,initial):
    until=time.monotonic()+6
    while time.monotonic()<until:
        if v.latest and v.latest["png"]!=initial:return True
        time.sleep(.04)
    return False

def data(values):
    return dict(kind="bar",title="试验样本",labels=["甲","乙","丙"],series=[dict(name="样本",values=values)])

def native_update():
    # Exercise the public chart route all the way to the native tile.
    stage=Replay()
    with Desktop(stage) as ui,patch("desktop.acquire",side_effect=frame) as snap:
        ui.enable()
        out=Output(ui,composer([]),ui.submit(),{})
        out.begin(False)
        out.draw(dict(pieces=[dict(id="trend",size=[440,300],visual=dict(chart=data([2,6,9])))]))
        first=stage.png
        view=ui.visuals["trend"]
        out.change(dict(actions=[dict(op="data",id="trend",data=data([19,2,7]))]))
        until=time.monotonic()+8
        while time.monotonic()<until and stage.png==first:
            assert not ui.pump_visuals() and "trend" in ui.visuals
            time.sleep(.04)
        assert stage.png!=first and stage.state["objects"][0]["detail"]["sequence"]>=2
        assert snap.call_count==1
        packet=next(a for a in reversed(stage.actions) if a["op"]=="visual_frame")
        for epoch,serial in ((stage.epoch+1,view.serial),(stage.epoch,view.serial+1),(stage.epoch,view.serial)):
            try:stage.send(**{**packet,"epoch":epoch,"serial":serial})
            except StageError:pass
            else:raise AssertionError("stale chart frame accepted")
        out.finish()
        ui.stop_visuals(freeze=True)
        assert not stage.state["objects"][0]["detail"]["interactive"]
        assert view.done.wait(7) and view.child.poll() is not None
    print("PASS   native chart refresh, stale frame rejection and final freeze")

def test():
    native_update()
    with live(dict(chart=data([2,6,9]))) as (view,raw):
        assert view.info["engine"]=="portable" and view.info["plot"]
        with Image.open(io.BytesIO(base64.b64decode(raw))) as image:assert image.size==(440,300)
        view.update(data([19,2,7]))
        assert changed(view,raw),"data refresh"
    fragment=('<button style="width:100vw;height:100vh" onclick="this.style.background='
              "'#018559'"+'">更新</button>')
    with live(dict(html=fragment)) as (view,raw):
        for kind in ("down","up"):
            view.pointer(dict(id=view.ident,epoch=5,serial=18,kind=kind,x=.5,y=.5,delta=0))
        assert changed(view,raw),"click"
    try:
        with live(dict(html='<img src="https://example.invalid/missing.png">')):raise AssertionError("network content")
    except StageError:pass
    print("PASS   local chart, data refresh, HTML click, remote-resource rejection, process cleanup")

if __name__=="__main__":test()
