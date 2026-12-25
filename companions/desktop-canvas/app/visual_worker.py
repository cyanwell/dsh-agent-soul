"""A page-owned, offscreen chart worker. Screen capture is deliberately outside this module."""
from __future__ import annotations
import collections,contextlib,json,math,os,shutil,subprocess,threading,time
from pathlib import Path
from space import box,vec,check,name
from stage import StageError,encode

ROOT=Path(__file__).resolve().parent
SCRIPTS=ROOT/"visual"
_WORKERS=set()
_GUARD=threading.Lock()

def _job(child):
    """Tie the private browser tree to this process, even on abnormal host exit."""
    import win32job,uuid
    job=win32job.CreateJobObject(None,"Local\\CanvasChart-"+uuid.uuid4().hex)
    try:
        key=win32job.JobObjectExtendedLimitInformation
        info=win32job.QueryInformationJobObject(job,key)
        info["BasicLimitInformation"]["LimitFlags"]|=win32job.JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        win32job.SetInformationJobObject(job,key,info)
        win32job.AssignProcessToJobObject(job,int(child._handle))
    except BaseException:
        job.Close()
        raise
    return job

def drain(timeout=4):
    until=time.monotonic()+timeout
    with _GUARD:pending=list(_WORKERS)
    for worker in pending:worker.done.wait(max(0,until-time.monotonic()))

def dimensions(piece):
    check(("rect" in piece)^("size" in piece),"请为实时图表选择 rect 或 size。")
    w,h=box(piece["rect"])[2:] if "rect" in piece else vec(piece["size"],2)
    check(w==int(w) and h==int(h) and 200<=w<=1600 and 60<=h<=1100,"实时图表尺寸范围是 200 × 60 至 1600 × 1100，使用整数。")
    return int(w),int(h)

def chart_fragment(chart):
    def text(s,n):return type(s)is str and 0<len(s.strip())<=n and "\0" not in s
    check(type(chart)is dict and {"labels","series","title"}<=set(chart)<={"kind","title","unit","labels","series"},
          "chart 需要 title、labels、series，可选 kind 和 unit。")
    check(chart.get("kind","line") in ("line","bar","area") and text(chart["title"],64)
        and (chart.get("unit","")=="" or text(chart["unit"],12)),"请检查图表类型、标题和单位。")
    labels=chart["labels"];series=chart["series"]
    check(type(labels)is list and 1<=len(labels)<=180 and all(text(s,28) for s in labels)
        and len(set(labels))==len(labels),"需要 1 到 180 个不同的横轴标签。")
    check(type(series)is list and 1<=len(series)<=4,"图表支持一到四个系列。")
    for row in series:
        check(type(row)is dict and set(row)=={"name","values"} and text(row["name"],16),"每个系列要有 name 和 values。")
        a=row["values"]
        check(type(a)is list and len(a)==len(labels) and
            all(type(v) in (float,int) and abs(v)<=1e15 and math.isfinite(v) for v in a),"数值需要与标签逐个对应。")
    check(len(set(r["name"] for r in series))==len(series),"系列名不能重复。")
    payload=json.dumps(chart,ensure_ascii=False,allow_nan=False,separators=(",",":")).replace("<",r"\u003c")
    return (SCRIPTS/"chart.html").read_text("utf-8").replace("<!--DATA-->",payload,1)

def prepare_spec(piece,dpi):
    ident=name(piece.get("id"))
    spec=piece["visual"]
    check(type(spec)is dict and set(spec)<={"html","chart","engine","theme","label","scale"} and
        (("html" in spec)^("chart" in spec)),"请选择 visual.html 或 visual.chart，不能加载路径或网址。")
    html=chart_fragment(spec["chart"]) if "chart" in spec else spec["html"]
    check(type(html)is str and html.strip() and len(html.encode("utf-8"))<1000000,"请传小于 1 MB 的本地图表片段。")
    theme=spec.get("theme","light");engine=spec.get("engine","auto")
    check(theme in ("dark","light") and engine in ("auto","portable"),"请检查渲染器和主题。")
    label=spec.get("label",spec.get("chart",{}).get("title","交互图"))
    check(type(label)is str and 0<len(label.strip())<=160,"图表描述过长或为空。")
    w,h=dimensions(piece)
    if "chart" in spec:check(w>=320 and h>=210,"数据图至少需要 320 × 210。")
    scales=[s for s in (1,1.5,2) if w*h*s*s<=2400000]
    scale=spec.get("scale",next((s for s in scales if s>=dpi),scales[-1]))
    check(type(scale) in (int,float) and scale in scales,"请降低图表像素比例或减小尺寸。")
    return ident,label,dict(fragment=html,engine=engine,options=dict(width=w,height=h,scale=scale,theme=theme,settle=100))

class VisualWorker:
    def __init__(self,piece,dpi):
        self.ident,self.label,params=prepare_spec(piece,dpi)
        self.chart="chart" in piece["visual"]
        self.done=threading.Event();self.stop=threading.Event();self.ready=threading.Event()
        self.gate=threading.Condition();self.commands=collections.deque([params])
        self.first=None;self.latest=None;self.error=None;self.serial=None;self.stamp=None;self.published=0
        self.start=time.monotonic()
        node=shutil.which("node.exe")
        if not node and os.environ.get("ProgramFiles"):
            default=Path(os.environ["ProgramFiles"])/"nodejs/node.exe"
            if default.is_file():node=str(default)
        check(node,"本机需要 Node.js 才能运行实时图，仍可用原生笔迹和静态图片。")
        self.child=subprocess.Popen([node,str(SCRIPTS/"visualize.mjs"),"--live"],cwd=SCRIPTS,
            stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,creationflags=subprocess.CREATE_NO_WINDOW)
        try:self.job=_job(self.child)
        except Exception:
            self.child.kill();self.child.wait()
            self.child.stdin.close();self.child.stdout.close()
            raise StageError("无法建立独立图表进程，已取消显示。") from None
        with _GUARD:_WORKERS.add(self)
        for task in (self._write,self._read,self._cleanup):
            threading.Thread(target=task,name="visual-"+task.__name__,daemon=True).start()
    def close(self):
        self.stop.set()
        with self.gate:self.gate.notify_all()
    def _cleanup(self):
        self.stop.wait()
        try:
            with contextlib.suppress(subprocess.TimeoutExpired):self.child.wait(3.1)
            self.job.Close()
            with contextlib.suppress(subprocess.TimeoutExpired):self.child.wait(1)
        finally:
            with _GUARD:_WORKERS.discard(self)
            self.done.set()
    def _write(self):
        try:
            with self.child.stdin as sink:
                while not self.stop.is_set():
                    with self.gate:
                        self.gate.wait_for(lambda:self.commands or self.stop.is_set())
                        if self.stop.is_set():break
                        command=self.commands.popleft()
                    sink.write(encode(command));sink.flush()
        except (ValueError,OSError):pass
        finally:self.close()
    def _read(self):
        try:
            with self.child.stdout as pipe:
                while not self.stop.is_set():
                    data=pipe.readline(3100001)
                    if not data or len(data)>3100000:break
                    packet=json.loads(data)
                    if packet.get("error"):
                        self.error=str(packet["error"])[:240];break
                    if not (type(packet.get("png"))is str and len(packet["png"])<=3000000 and type(packet.get("n"))is int):break
                    if not self.ready.is_set():
                        if not packet.get("ready"):break
                        self.first=packet.pop("png")
                        self.info={**packet,"start_ms":round(1000*(time.monotonic()-self.start))}
                        self.ready.set()
                    else:
                        with self.gate:self.latest=packet
        except (ValueError,TypeError,OSError):pass
        finally:
            if not self.stop.is_set() and not self.error:self.error="可视化进程已退出。"
            self.close();self.ready.set()
    def wait(self,guard):
        while not self.ready.wait(.1):
            guard()
            if time.monotonic()-self.start>10:raise StageError("图表启动超时，请精简内容或改用静态图。")
        if self.stop.is_set() or not self.first:raise StageError(self.error or "实时图表未就绪。")
    def bind(self,epoch,serial):
        self.stamp=epoch;self.serial=serial;self.first=None;self.published=1
    def _send(self,msg):
        if self.stop.is_set():return False
        with self.gate:
            if msg["kind"]=="move" and self.commands and self.commands[-1].get("kind")=="move":self.commands.pop()
            if len(self.commands)>=96:
                if msg["kind"]=="move":return True
                self.error="图表暂时无法响应。";self.close();return False
            self.commands.append(msg);self.gate.notify()
        return True
    def pointer(self,ev):
        if self.stamp!=ev.get("epoch") or self.serial!=ev.get("serial") or self.ident!=ev.get("id"):return
        if ev.get("kind") not in ("move","up","down","cancel","leave","wheel"):return
        self._send({k:ev[k] for k in ("kind","x","y","delta")})
    def update(self,data):
        check(len(encode(data))<=65537,"一次实时图表更新不得超过 64 KiB。")
        if self.chart:chart_fragment(data)
        check(self._send(dict(kind="data",data=data)),"图表已停止。")
    def present(self,stage):
        with self.gate:packet=self.latest;self.latest=None
        if packet and not self.stop.is_set() and packet["n"]>self.published:
            stage.send("visual_frame",id=self.ident,serial=self.serial,epoch=self.stamp,index=packet["n"],png=packet["png"])
            self.published=packet["n"]
    def freeze(self,stage):
        self.close()
        if self.serial is not None:
            with contextlib.suppress(StageError):stage.send("visual_stop",id=self.ident,serial=self.serial,epoch=self.stamp)
