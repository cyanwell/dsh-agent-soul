"""Host-friendly art direction. Image references stay inside the local stage library."""
import json
from pathlib import Path
from space import name,check

ROOT=Path(__file__).resolve().parent
ROLES=("scene","stamp","paper","frame","rule")
BOOK={t["id"]:t for t in json.loads((ROOT/"themes.json").read_text("utf-8"))}

def available(library):
    images=set(library["images"]);skins=set(library["skins"])
    return {key:row["label"] for key,row in BOOK.items()
            if key in skins and all(key+"."+role in images for role in ROLES)}

def validate(key):
    check(type(key)is str and key in BOOK,"请选择 library.themes 中的一组美术素材。")
    return key

def dress(source,default=None):
    """Apply one palette to an independent object. Bare marks and freehand keep their own ink."""
    p=dict(source)
    key=p.pop("theme",default)
    finish=p.pop("trim",None)
    if key is None or key is False or ("skin" in p and "theme" not in source and finish is None):
        check(finish is None,"trim needs a theme")
        return p
    key=validate(key)
    check("skin" not in p,"choose either skin or theme")
    if "visual" in p:
        check(finish is None,"a live chart manages its own margin")
        if isinstance(p["visual"],dict):
            p["visual"]={"theme":"dark" if BOOK[key]["tone"]=="night" else "light",**p["visual"]}
        return p
    p["skin"]=key
    if "ink" in p or "art" in p:
        check(finish is None,"use explicit layers on freehand ink")
        return p
    if p.get("module")=="image" and "art" not in p.get("values",{}):
        p["values"]={**p.get("values",{}),"art":"@scene"}
    if finish is None:
        finish="both" if "reading" in p or p.get("module") in ("note","reader","status","compare","label","paper") else "none"
        if any(t.get("position")=="paper" for t in p.get("layers",[]) if type(t)is dict):finish="none"
    check(finish in ("paper","frame","both","none"),"trim must be paper, frame, both or none")
    if "reading" in p:
        opts=p["reading"]
        check(type(opts)is dict,"reading needs options")
        if opts.get("paper")=="bare":finish="none"
        else:p["reading"]={**opts,"paper":"wash"}
    if finish=="none":return p
    items=p.get("layers",[])
    check(type(items)is list,"layers needs an array")
    before=[];after=[]
    if finish in ("paper","both"):
        before.append(dict(slot="themePaper",src="@paper",position="paper",fit="stretch",radius=15))
    if finish in ("frame","both"):
        after.append(dict(slot="themeFrame",src="@frame",position="front",fit="nine",inset=26))
    p["layers"]=before+items+after
    return p

def art_asset(value):
    if type(value)is str and value.startswith("@"):
        check(value[1:] in ROLES,"unknown image role")
        return value
    return name(value)

def packet(theme,text=None):
    """Example with mixture of independent placements and local navigation."""
    key=validate(theme)
    return dict(theme=key,pieces=[
        dict(id="scene",size=[244,244],min_scale=.65,max_busy=.12,
             part=dict(type="image",src="@scene",radius=24)),
        dict(id="stamp",size=[104,104],min_scale=.65,max_busy=.03,
             part=dict(type="image",src="@stamp",fit="contain")),
        dict(id="rule",size=[249,25],min_scale=.7,max_busy=.03,part=dict(type="image",src="@rule",fit="contain"))
        ],reply=dict(id="letter",size=[415,215],min_scale=.82,max_busy=.38,reading={"start":"first"}))
