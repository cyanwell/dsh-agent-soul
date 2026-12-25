"""Only explicit user selections enter the question. They are independent of the screen capture."""
from __future__ import annotations
import base64,io,json,zipfile,os,re
from pathlib import Path
from PIL import Image,ImageOps
from xml.etree import ElementTree as XML
from space import check

IMAGES=set("png jpg jpeg webp gif bmp".split())
TEXT=set("txt text md rst mdx log json jsonl toml yaml yml csv tsv py pyw js jsx mjs cjs ts tsx c cs cc h hpp cpp go rs java kt html css scss xml sql sh ps1 cmd bat ini cfg lua r tex rb php vue swift dart srt vtt svg".split())
def picture(raw):
    with Image.open(io.BytesIO(raw)) as source:
        check(source.width*source.height<=50000000,"图片尺寸太大，请先缩小。")
        image=ImageOps.exif_transpose(source)
        image.thumbnail((2048,2048),Image.Resampling.LANCZOS)
        if "A" in image.getbands() or "transparency" in image.info:
            rgba=image.convert("RGBA")
            rgb=Image.new("RGB",image.size,"white");rgb.paste(rgba,mask=rgba.getchannel("A"));image=rgb
        else:image=image.convert("RGB")
        image.info.clear()
        buf=io.BytesIO();image.save(buf,"PNG",compress_level=3)
        kind="png"
        if buf.tell()>2300000:
            buf=io.BytesIO();image.save(buf,"JPEG",quality=90);kind="jpeg"
        return "data:image/"+kind+";base64,"+base64.b64encode(buf.getvalue()).decode("ascii")
def office(raw,ext):
    with zipfile.ZipFile(io.BytesIO(raw)) as z:
        check(len(z.infolist())<3000 and sum(v.file_size for v in z.infolist())<=48000000,"文档解压后太大。")
        def xml(f):
            b=z.read(f)
            check(len(b)<=12000000 and b"<!DOCTYPE" not in b.upper(),"无法解析文档结构。")
            return XML.fromstring(b)
        text=lambda node:"".join(s.text or "" for s in node.iter() if s.tag.endswith("}t"))
        if ext=="docx":
            doc=xml("word/document.xml")
            return "\n".join(text(p) for p in doc.iter() if p.tag.endswith("}p"))
        strings=[]
        if "xl/sharedStrings.xml" in z.namelist():strings=[text(s) for s in xml("xl/sharedStrings.xml")]
        sheets=sorted(f for f in z.namelist() if re.fullmatch(r"xl/worksheets/sheet[0-9]+\.xml",f))
        rows=[]
        for sheet in sheets:
            rows.append(Path(sheet).stem)
            for row in xml(sheet).iter():
                if not row.tag.endswith("}row"):continue
                items=[]
                for item in row:
                    if not item.tag.endswith("}c"):continue
                    v=next((i.text or "" for i in item if i.tag.endswith("}v")),"")
                    if item.get("t")=="s" and v.isdigit():v=strings[int(v)]
                    if item.get("t")=="inlineStr":v=text(item)
                    if v:items.append(item.get("r","")+"="+v)
                if items:rows.append("  ".join(items))
        return "\n".join(rows)
def readtext(raw,ext):
    if ext in ("docx","xlsx"):return office(raw,ext)
    if ext=="pdf":
        from pypdf import PdfReader
        doc=PdfReader(io.BytesIO(raw),strict=False)
        check(not doc.is_encrypted and len(doc.pages)<=60,"支持未加密、60 页以内的文字 PDF。")
        return "\n\n".join(page.extract_text() or "" for page in doc.pages)
    check(ext in TEXT,"暂不支持此格式，请用图片、文本、代码、文字 PDF、DOCX 或 XLSX。")
    if raw.startswith((b"\xff\xfe",b"\xfe\xff")):return raw.decode("utf-16")
    try:return raw.decode("utf-8-sig")
    except UnicodeDecodeError:return raw.decode("gb18030")

def collect(data):
    question=data.get("text","").replace("\r\n","\n").replace("\r","\n").strip()
    check(len(question)<=32000,"输入过长，请拆分发送。")
    files=data.get("files",[])
    check(type(files)is list and len(files)<=6 and (question or files),"请先输入文字或添加附件。")
    text_length=0;bytes_read=0
    parts=[];titles=[]
    for item in files:
        try:
            if "png" in item:
                raw=base64.b64decode(item["png"],validate=True);ext="png";title=item["name"]
            else:
                path=Path(item["path"])
                check(path.is_absolute() and path.is_file(),"找不到附件，请重新选择。")
                check(path.stat().st_size<=12582912,"单个附件不能超过 12 MiB。")
                title=path.name;ext=path.suffix.lower().lstrip(".")
                with path.open("rb") as f:raw=f.read(12582913)
            bytes_read+=len(raw)
            check(len(raw)<=12582912 and bytes_read<=24000000,"附件总计最多 24 MB，每个不超过 12 MiB。")
            if ext in IMAGES:
                parts.append(dict(type="image",url=picture(raw)))
            else:
                content=readtext(raw,ext)
                check(content.strip() and "\0" not in content,"没有可提取文字，请改用截图。")
                text_length+=len(content)
                check(text_length<=80000,"附件文本共超过 80,000 字符，请选取相关部分。")
                parts.append(dict(type="text",text="用户选择的附件资料\n"+json.dumps({"name":title,"content":content},ensure_ascii=False)))
            titles.append(title)
        except Exception as ex:
            if isinstance(ex,ValueError) and any("\u4e00"<=c<="\u9fff" for c in str(ex)):raise
            raise ValueError("附件读取失败。请确认文件可用，格式正确。") from ex
    if not question:question="请看一下我附上的资料。"
    return {"question":question,"attachments":parts,"names":titles,"model":data.get("model",""),"effort":data.get("effort","")}
