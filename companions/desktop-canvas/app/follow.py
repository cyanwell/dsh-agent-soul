"""Translate optional page targets from the host's one DIP observation to physical points.
The renderer privately resolves them. No element, handle, page text or pixels return to the host.
"""
from space import name,vec,box,center,inside,check

LIMIT=16

def targets(pieces,marks,placed,prior,display,crop):
    rows={r["id"]:r for r in placed}
    nodes={p["id"]:p for p in [*pieces,*marks] if p["id"] in rows}
    annotations={m["id"] for m in marks}
    pending=set()
    cache={}
    def point(value):
        r=vec(value,2) if len(value)==2 else box(value)
        if len(r)==4:check(inside([0,0,*crop[2:]],r),"follow rectangle must fit the observed page")
        u,v=center(r)
        check(0<=u<crop[2] and 0<=v<crop[3],"follow target outside observation")
        x,y,w,h=display["physical"];k=display["scale"]
        return (x+min(w-1,round((u+crop[0])*k)),y+min(h-1,round((v+crop[1])*k)))
    def find(key):
        if key in cache:return cache[key]
        if key in prior:return prior[key]
        check(key in nodes,"unknown or unplaced follow target")
        check(key not in pending,"circular follow reference")
        pending.add(key)
        obj=nodes[key]
        mark=key in annotations
        dest=obj.get("target" if mark else "near")
        # Anchors that point only to other overlay UI are screen-fixed by default.
        value=obj.get("follow",mark and isinstance(dest,(tuple,list)))
        if value is True:
            if dest is None:dest=rows[key]["rect"]
            value=dest
        if value is False:result=None
        elif isinstance(value,(tuple,list)):result=point(value)
        else:
            result=find(name(value))
            check(result is not None,"referenced object has no page target")
        cache[key]=result
        pending.remove(key)
        return result
    for key in nodes:find(key)
    result={k:v for k,v in cache.items() if v is not None}
    check(len(set(result.values())|set(prior.values()))<=LIMIT,"at most 16 distinct page targets")
    return result

def bind_items(mapping,placed,objects):
    owners={o["id"]:o["serial"] for o in objects}
    return [dict(id=key,serial=owners[key],point=mapping[row["id"]])
            for row in placed if row["id"] in mapping
            for key in [row["id"],*row.get("companions",())]]
