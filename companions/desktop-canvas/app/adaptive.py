"""Bounded reader growth. Estimates only affect placement. The renderer paginates actual glyphs."""
from __future__ import annotations
import math
from space import check, expand, overlap

def weight(text):
    # Measure the current chunk, never rescan all previous chunks. Budget in CJK cells.
    return sum(18 if c=="\n" else 1 if ord(c)>255 else .54 for c in text[:4096])

def tier(cells,phase):
    if phase=="progress":
        return 0 if cells<=82 else 1 if cells<=260 else 2
    return 1 if cells<=160 else 2 if cells<=420 else 3

# Maximum logical dimensions. A short progress note never claims the long-form area.
IDEAL=((350,152),(438,258),(620,392),(794,554))
def choose(surface,key,active,avoid,level,*,fresh=False):
    """Return one measured rect. Protect other pieces and the composer before considering busy pixels."""
    x,y,ww,wh=surface.work
    blocked=[expand(r,5) for k,r in active.items() if r and k!=key]
    anchors={k:r for k,r in active.items() if r and k!=key}
    w,h=IDEAL[level]
    w=min(w,max(320,int(ww*.63)));h=min(h,max(186,int(wh*.68)))
    # Prefer real whitespace, then allow a wash on a moderately busy area. Keep a
    # readable minimum on dense pages instead of always choosing the tiniest gap.
    sizes=[(w,h),(round(w*.86),round(h*.84)),(round(w*.73),round(h*.71))]
    previous=active.get(key)
    seen=set()
    for scale,busy in ((0,.003),(1,.003),(0,.055),(2,.01),(1,.16),(0,.24),(1,1),(2,1),(3,1),(4,1)):
        bw,bh=(sizes+[(320,158),(216,110)])[scale]
        bw,bh=min(bw,math.floor(ww)-26),min(bh,math.floor(wh)-26)
        if bw<186 or bh<96 or (bw,bh,busy) in seen:continue
        seen.add((bw,bh,busy))
        if previous and not fresh and (bw*bh<previous[2]*previous[3]*1.16 or bh<previous[3]):continue
        spec=dict(id=key,size=[bw,bh],inset=10,max_busy=busy)
        if previous and not fresh:
            # The former centre is a tie breaker, never a forbidden zone.
            spec["near"]=[previous[0]+previous[2]/2,previous[1]+previous[3]/2]
        found=surface.suggest([spec],occupied=blocked,avoid=avoid,anchors=anchors)["placed"]
        if found:return found[0]["rect"]
    if previous:return previous if fresh else None
    # Very small displays / fully covered surfaces. Minimize overlap, preferring
    # the input and explicitly protected regions over ordinary content.
    bw,bh=min(310,ww),min(152,wh)
    check(bw>=186 and bh>=96,"可用显示区域太小，正文至少需要 186 × 96。")
    candidates=[[x+int((ww-bw)*a/10),y+int((wh-bh)*b/9),bw,bh] for a in range(11) for b in range(10)]
    def cost(rect):
        return (sum(overlap(rect,k) for k in [*surface.avoid,*avoid]),sum(overlap(rect,k) for k in blocked),
                surface.stats(rect)["busy"])
    return min(candidates,key=cost)
