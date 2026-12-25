"""Optional host-side Windows capture. One requested rectangle, one copy, no screen recorder."""
from __future__ import annotations
import ctypes as cc
from ctypes import wintypes as wt
import time,os
from PIL import Image
from space import Space,box,inside,check

U=cc.windll.user32;G=cc.windll.gdi32;D=cc.windll.dwmapi
U.SetProcessDpiAwarenessContext(cc.c_void_p(-4))
P=cc.c_void_p;I=cc.c_int;W=cc.c_uint
for fn,args,result in [
    (U.GetDC,[P],P),(U.ReleaseDC,[P,P],I),(G.CreateCompatibleDC,[P],P),
    (G.CreateDIBSection,[P,P,W,cc.POINTER(P),P,W],P),(G.SelectObject,[P,P],P),
    (G.BitBlt,[P,I,I,I,I,P,I,I,W],I),(G.DeleteObject,[P],I),(G.DeleteDC,[P],I),
    (U.GetForegroundWindow,[],P),(U.GetWindowThreadProcessId,[P,cc.POINTER(W)],W),
    (U.GetWindowRect,[P,cc.POINTER(wt.RECT)],I),(U.IsWindowVisible,[P],I),
    (U.OpenInputDesktop,[W,I,W],P),(U.CloseDesktop,[P],I),
    (U.GetUserObjectInformationW,[P,I,P,W,cc.POINTER(W)],I)]:
    fn.argtypes=args;fn.restype=result

def normal():
    buf=P();size=W();w=cc.windll.wtsapi32
    if not w.WTSQuerySessionInformationW(0,-1,25,cc.byref(buf),cc.byref(size)):return False
    try:
        if size.value<20:return False
        a=(I*5).from_address(buf.value)
        if a[0]!=1 or a[3]!=0 or a[4]!=1:return False
    finally:w.WTSFreeMemory(buf)
    handle=U.OpenInputDesktop(0,False,1)
    if not handle:return False
    try:
        label=cc.create_unicode_buffer(128)
        return bool(U.GetUserObjectInformationW(handle,2,label,cc.sizeof(label),cc.byref(size))) and label.value.lower()=="default"
    finally:U.CloseDesktop(handle)

def focus_stamp():
    h=U.GetForegroundWindow();pid=W();r=wt.RECT()
    if not h or not U.IsWindowVisible(h) or U.IsIconic(h):return None
    tid=U.GetWindowThreadProcessId(h,cc.byref(pid))
    if not tid or not U.GetWindowRect(h,cc.byref(r)):return None
    return (int(h),pid.value,tid,r.left,r.top,r.right,r.bottom)

def pointer():
    p=wt.POINT();check(U.GetCursorPos(cc.byref(p)),"pointer unavailable")
    return [p.x,p.y]

def display_at(info,where=None):
    x,y=where or pointer()
    for d in info["displays"]:
        l,t,w,h=d["physical"]
        if l<=x<l+w and t<=y<t+h:return d["id"]
    return 0

def snapshot(rect):
    """Read only the selected pixel area from Windows. No file is opened or created."""
    x,y,w,h=rect
    check(min(w,h)>0 and w*h<=38000000,"invalid capture dimensions")
    src=dc=dib=prior=None
    try:
        src=U.GetDC(0);dc=G.CreateCompatibleDC(src)
        info=(I*11)(40,w,-h,0x200001,0,0,0,0,0,0,0)
        ptr=P();dib=G.CreateDIBSection(dc,cc.byref(info),0,cc.byref(ptr),None,0)
        check(src and dc and dib and ptr.value,"could not allocate a screen buffer")
        prior=G.SelectObject(dc,dib)
        if not G.BitBlt(dc,0,0,w,h,src,x,y,0x40CC0020):raise RuntimeError("screen capture refused")
        G.GdiFlush()
        return Image.frombytes("RGB",(w,h),cc.string_at(ptr,w*h*4),"raw","BGRX")
    finally:
        if prior:G.SelectObject(dc,prior)
        if dib:G.DeleteObject(dib)
        if dc:G.DeleteDC(dc)
        if src:U.ReleaseDC(0,src)

def frame_geometry(display,crop=None):
    dw,dh=display["size"]
    src=box(crop) if crop is not None else [0,0,dw,dh]
    check(inside([0,0,dw,dh],src),"crop must fit selected display")
    x,y,w,h=src
    check(w>=32 and h>=32 and all(v==int(v) for v in (w,h)),"use whole logical pixels for crop size")
    sx,sy=display["physical"][:2];k=display["scale"]
    rect=[sx+round(x*k),sy+round(y*k),round((x+w)*k)-round(x*k),round((y+h)*k)-round(y*k)]
    wx,wy,ww,wh=display["work"]
    x0=max(x,wx);y0=max(y,wy)
    usable=[x0-x,y0-y,min(wx+ww,x+w)-x0,min(wy+wh,y+h)-y0]
    check(min(usable[2:])>=32,"no usable working area in crop")
    return src,rect,usable

def acquire(display,crop=None,expected=None):
    """Remove the previous answer first. A visible user composer stays where it is."""
    check(normal(),"desktop unavailable")
    before=focus_stamp()
    check(expected is None or before==expected,"selected test window changed before observation")
    src,rect,work=frame_geometry(display,crop)
    D.DwmFlush();D.DwmFlush()
    check(normal() and (expected is None or focus_stamp()==expected),"desktop changed before pixel copy")
    im=snapshot(rect)
    try:
        check(normal() and (expected is None or focus_stamp()==expected),"desktop unavailable during pixel copy")
        width,height=map(int,src[2:])
        if im.size==(width,height):return im,before,src,work
        scaled=im.resize((width,height),Image.Resampling.BILINEAR)
        im.close()
        return scaled,before,src,work
    except BaseException:
        im.close()
        raise

