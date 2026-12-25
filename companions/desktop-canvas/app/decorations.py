"""Compile independent image slots into the same native templates as text and controls."""
from __future__ import annotations
import json,re
from pathlib import Path
from space import check,name,box,vec,inside
from themes import art_asset

ROOT=Path(__file__).resolve().parent
FIELDS={"src","slot","position","rect","fit","inset","radius","tint"}
STYLE={"color","fill","line","tint"}
def inventory():
    return {p.stem:p for p in (ROOT/"modules").glob("*.json") if not p.is_symlink()}

def template(piece,design):
    if "module" in piece:
        path=inventory().get(name(piece["module"]))
        check(path is not None,"art layers require an installed module")
        spec=json.loads(path.read_text("utf-8-sig"))
        defaults=spec.get("defaults",{})
        design=vec(spec["size"],2)
        parts=spec["parts"]
        check(set(piece.get("values",{}))<=set(defaults)|set(bindings(parts)),"unknown module slot")
    else:
        parts=piece.get("parts")
        if "part" in piece:parts=[{"rect":[0,0,*design],**piece["part"]}]
        check(type(parts)is list and all(type(p)is dict for p in parts),"provide a UI part or parts")
        defaults={}
    return design,[dict(p) for p in parts],{**defaults,**piece.get("values",{})}

def bindings(parts):
    result={}
    for p in parts:
        for field,value in p.items():
            if isinstance(value,str) and value.startswith("$"):
                result.setdefault(value[1:],set()).add(field)
    return result

def layers(piece,design):
    items=piece.get("layers")
    check(type(items)is list and 1<=len(items)<=12 and all(type(a)is dict for a in items),"layers takes 1..12 image objects")
    check(type(piece.get("values",{}))is dict,"values must be a map")
    ink="ink" in piece
    if ink:
        parts=[];values={}
    else:design,parts,values=template(piece,design)
    w,h=design
    used=set(values)|set(bindings(parts))|{"body"}
    behind=[];paper=[];front=[];at={}
    for i,item in enumerate(items):
        check(not set(item)-FIELDS,"unsupported artwork field")
        slot=name(item.get("slot","art"+str(i)))
        check(len(slot)<=48 and slot not in used,"image slot already used or too long")
        used.add(slot)
        values[slot]=art_asset(item.get("src"))
        pos=item.get("position","back" if ink else "front")
        rect=box(item.get("rect",[0,0,w,h]))
        check(inside([0,0,w,h],rect),"layer rect must fit the design")
        image={"type":"image","src":"$"+slot,"rect":rect,"fit":item.get("fit","cover" if pos=="paper" else "contain")}
        if rect==[0,0,w,h] and any(p.get("rich") for p in parts) and (pos=="paper" or slot=="themeFrame"):
            image["contract"]=True
        for field in ("radius","tint","inset"):
            if field in item:image[field]=item[field]
        if pos=="back":behind.append(image)
        elif pos=="paper":paper.append(image)
        elif pos=="front":front.append(image)
        else:
            check(not ink and type(pos)is int and 0<=pos<=len(parts),"use back, paper, front or a valid UI part index")
            at.setdefault(pos,[]).append(image)
    if ink:
        return design,[(suffix,group,{p["src"][1:]:values[p["src"][1:]] for p in group}) for suffix,group in
                       (("under",behind+paper),("over",front)) if group]
    # Preserve controls, reading and hit regions. Replace only full-size background fills.
    if paper:
        for p in parts:
            if p.get("type") not in ("box","button"):continue
            x,y,a,b=box(p["rect"])
            if a>=w*.93 and b>=h*.93:
                p["fill"]="#00000000"
                if "radius" in p:
                    for img in paper:img.setdefault("radius",p["radius"])
    final=behind+paper
    for i,part in enumerate(parts):
        final.extend(at.get(i,[]));final.append(part)
    final.extend(at.get(len(parts),[]));final.extend(front)
    check(len(final)<=60,"a module with artwork supports 60 parts")
    return design,final,values

def views(piece):
    """Declarative per-piece image/style switching, never shell or web commands."""
    mapping=piece.pop("views",{})
    check(type(mapping)is dict and len(mapping)<=8,"views maps up to eight button actions")
    if not mapping:return {}
    parts=piece.get("parts")
    check(type(parts)is list and all(type(p)is dict for p in parts),"views require explicit parts")
    fields=bindings(parts)
    buttons={p.get("action") for p in parts if p.get("type")=="button"}
    table={}
    for key,row in mapping.items():
        check(name(key).startswith("view.") and key in buttons,"a view needs its own view.* button")
        check(type(row)is dict and 1<=len(row)<=20,"view needs image or style slots")
        for k,value in row.items():
            targets=fields.get(k)
            check(targets and k!="body" and type(value)is str,"view must bind an existing image or style slot")
            if targets=={"src"}:art_asset(value)
            else:
                check(targets<=STYLE and re.fullmatch(r"(@[A-Za-z][\w.-]{0,40}|#[0-9A-Fa-f]{6}([0-9A-Fa-f]{2})?)",value),
                      "view may only change image and color slots")
        table[(name(piece.get("id")),key)]=dict(row)
    return table
