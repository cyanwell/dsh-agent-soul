"""Appearance is computed for each placed object, not for the application."""
from __future__ import annotations
import math
from illustrations import brush, cat, sparkle, BLUE, GREEN, GOLD, ROSE, WARM
from space import check, number

DARK={BLUE:"#BFE6ED",GREEN:"#80DFCA",GOLD:"#FFCF78",ROSE:"#FF9C90",WARM:"#FFB079"}
MOON=[brush("crescent",[[43,11,.14],[26,17,.6],[16,32,.75],[20,49,.83],[36,58,.79],
              [51,56,.75],[61,46,.46],[45,47,.68],[33,39,.79],[31,25,.56],[43,11,.2]],GOLD,3.8,660),
              sparkle("shine",59,20,7)]
FLIGHT=[brush("wind1",[[9,85,.18],[34,95,.66],[61,92,.74],[72,79,.72],[60,74,.46],[56,88,.58],
            [80,95,.48],[112,70,.18]],GREEN,2.9,450),
        brush("fold",[[120,59,.35],[79,47,.87],[201,12,.86],[160,94,.81],[135,70,.3]],
            BLUE,3.4,500),
        brush("tail",[[121,59,.46],[197,15,.87],[132,68,.57],[120,87,.76],[121,59,.14]],BLUE,3,340),
        sparkle("star",77,18,7)]
ART={"cat":([232,235],cat),"moon":([80,74],MOON),"flight":([218,112],FLIGHT)}

def contrast(color):
    def channel(x):
        t=int(x,16)/255
        return t/12.92 if t<=.04045 else ((t+.055)/1.055)**2.4
    return sum(channel(color[i:i+2])*a for i,a in [(1,.2126),(3,.7152),(5,.0722)])

def rich_parts(w,h,where,options):
    check(isinstance(options,dict) and set(options)<={"size","paper","color","start"},"reading takes size, paper, color and start")
    start=options.get("start","tail")
    check(start in ("first","tail"),"start must be first or tail")
    check(w>=186 and h>=96,"reply needs at least 186 x 96 logical pixels")
    font=number(options.get("size",17 if w>=320 else 15),12,min(27,(h-50)/2.1))
    surface=options.get("paper","auto")
    check(surface in ("auto","wash","bare"),"paper must be auto, bare or wash")
    light=contrast(where["backdrop"])
    dark=where["tone"]=="dark"
    backed=surface=="wash" or surface=="auto" and (where["busy"]>.001 or where["texture"]>.04 or .12<light<.46)
    inset=14 if backed and w>=320 else 8 if backed else 3
    y=9 if backed else 1
    pieces=[]
    if backed:
        # The backing contracts with a short answer. It carries no frame or title bar.
        pieces.append(dict(type="box",rect=[0,0,w,h],fill="#122B36F5" if dark else "#F9FCF9F7",radius=16,fit="reading"))
    pieces.append(dict(type="text",rect=[inset,y,w-2*inset,h-2*y],text="$body",size=font,footer=40-y,
                       wrap=True,paged=True,rich=True,start=start,color=options.get("color","@text"),valign="top"))
    y=h-34
    def control(x,width,caption,action,size=12):
        pieces.append(dict(type="button",text=caption,rect=[x,y,width,27],action=action,size=size,bold=False,
                        fill="@soft",color="@text",when="multipage",radius=13))
    x=inset
    if w>314:control(x,45,"首页","page_first");x+=51
    control(x,28,"‹","page_prev",20);x+=29
    tag=max(46,min(85,w-x-inset-82))
    pieces.append(dict(type="text",text="@pages",rect=[x,y,tag,27],color="@muted",align="center",size=12,when="multipage"))
    x+=tag+1;control(x,28,"›","page_next",20);x+=34
    control(x,45,"跟随","page_tail")
    if w-x-inset>=111:control(w-inset-54,54,"复制","copy")
    return pieces

def specialize(piece,where):
    p=dict(piece);dark=where["tone"]=="dark"
    check(not set(p).intersection({"part","parts","module","ink"}) and not("art" in p and "reading" in p),
          "select one expression per piece")
    if "art" in p:
        key=p.pop("art");check(key in ART,"art must be cat, moon or flight")
        design,strokes=ART[key];p["design"]=design
        items=[];delay=0
        for item in strokes:
            color=item["color"]
            items.append(dict(item,color=DARK.get(color,color) if dark else color,delay_ms=delay))
            delay+=int(item.get("ms",140)*.71)
        p["ink"]=items
    else:
        w,h=where["rect"][2:]
        p.update(parts=rich_parts(w,h,where,p.pop("reading")),design=[w,h],values={"body":"",**p.get("values",{})})
    return p
