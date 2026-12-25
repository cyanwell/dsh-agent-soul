"""Local AgentSoul ACP pairing. Only an operator-supplied single-use code or explicit process env is used."""
from __future__ import annotations
import asyncio, getpass, json, os, re, uuid
from pathlib import Path
from urllib.parse import unquote

class HostError(ValueError):
    """Only operator-facing text, never raw server errors, process output, paths or tokens."""

def home():
    root=Path(os.environ["LOCALAPPDATA"])/"DesktopCanvas"
    root.mkdir(exist_ok=True)
    return root

def port_number(port):
    if not re.fullmatch(r"[0-9]{1,5}",str(port)) or not 1<=int(port)<=65535:
        raise HostError("请检查 AgentSoul 本机服务的端口。")
    return int(port)

def save(port,device):
    import win32crypt
    folder=home()
    contents=json.dumps({"port":port_number(port),"device":device},ensure_ascii=True).encode()
    blob=win32crypt.CryptProtectData(contents,"Desktop Canvas / AgentSoul",None,None,None,1)
    path=folder/("device-"+uuid.uuid4().hex+".tmp")
    try:
        with path.open("xb") as f:f.write(blob)
        path.replace(folder/"soul-device.bin")
    finally:
        path.unlink(missing_ok=True)

def config():
    env=os.environ.get("CANVAS_SOUL_TOKEN")
    if env:
        return port_number(os.environ.get("CANVAS_SOUL_PORT","8898")),env
    try:
        import win32crypt
        content=(home()/"soul-device.bin").read_bytes()
        state=json.loads(win32crypt.CryptUnprotectData(content,None,None,None,1)[1])
        if not isinstance(state["device"],str) or not state["device"]:raise ValueError()
        return port_number(state["port"]),state["device"]
    except Exception:
        raise HostError("请先用本机配对入口连接 AgentSoul，再刷新列表。") from None

def http():
    import aiohttp
    trace=aiohttp.TraceConfig()
    async def reject(*args):
        raise HostError("本机服务返回重定向，连接已停止。")
    trace.on_request_redirect.append(reject)
    return aiohttp.ClientSession(trust_env=False,trace_configs=[trace],
            timeout=aiohttp.ClientTimeout(total=12),cookie_jar=aiohttp.DummyCookieJar())

async def pair(port,code):
    port=port_number(port)
    if not re.fullmatch("[0-9]{6}",code):raise HostError("配对码应为六位数字。")
    try:
        async with http() as client:
            async with client.post("http://127.0.0.1:"+str(port)+"/api/pair",
                 json={"code":code,"label":"Desktop Canvas"},allow_redirects=False) as reply:
                cookie=reply.cookies.get("as_chat")
                if reply.status!=200 or not cookie or not cookie.value:
                    raise HostError("配对未完成，请在 AgentSoul 核对服务端口和新生成的配对码。")
                device=unquote(cookie.value)
                if len(device)>2048 or not all(33<=ord(c)<=126 for c in device):raise HostError("无效的配对响应。")
                return device
    except HostError:raise
    except Exception:raise HostError("无法连接本机 AgentSoul。请确认已启动并开启配对服务。") from None

def main():
    print("AgentSoul 本机配对  ·  只连接 127.0.0.1")
    print("请在 AgentSoul 中开启远程 ACP 并生成配对码。请勿输入账号密码或 API 密钥。")
    try:
        port=port_number(input("服务端口，直接回车用 8898  ").strip() or "8898")
        code=getpass.getpass("本次六位配对码  ").strip()
        device=asyncio.run(pair(port,code))
        save(port,device)
        print("配对已保存给当前 Windows 用户。现在可以在桌面输入框里刷新会话。")
    except HostError as e:print(str(e));return 1
    except (EOFError,KeyboardInterrupt):print("已取消。");return 1
    except Exception:print("无法保存设备配对。请检查本机依赖和用户目录。");return 1
    return 0
if __name__=="__main__":raise SystemExit(main())
