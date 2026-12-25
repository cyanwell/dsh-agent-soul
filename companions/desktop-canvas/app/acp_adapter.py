"""ACP v1 adapters. A connection lives for one discovery or prompt. No model is called for discovery."""
from __future__ import annotations
import asyncio, contextlib, json, uuid
import soul_pair
from soul_pair import HostError

def fail(note):raise HostError(note)
def wire(obj):
    return json.dumps(obj,ensure_ascii=False,allow_nan=False,separators=(",",":"))

def root_for(host):
    root=soul_pair.home()/("Workspace-"+host)
    root.mkdir(exist_ok=True)
    return str(root)

class Soul:
    """AgentSoul v4.5.1 / v4.6.1. The token is scoped to one loopback WebSocket handshake."""
    async def __aenter__(self):
        import aiohttp
        port,device=soul_pair.config()
        self.client=soul_pair.http()
        try:
            self.ws=await self.client.ws_connect("ws://127.0.0.1:"+str(port)+"/api/acp/ws",
                headers={"Authorization":"Bearer "+device},heartbeat=20,autoping=True,max_msg_size=1<<20)
        except BaseException as e:
            await self.client.close()
            if isinstance(e,asyncio.CancelledError):raise
            if isinstance(e,aiohttp.WSServerHandshakeError):
                if e.status==401:fail("AgentSoul 配对已失效，请重新配对。")
                if e.status==403:fail("AgentSoul 未允许此设备连接，请核对远程 ACP 设置。")
            fail("AgentSoul 未连接，请核对版本、本机端口和配对状态。")
        return self
    async def __aexit__(self,*exc):
        try:await asyncio.wait_for(self.ws.close(),2)
        except (OSError,asyncio.TimeoutError):pass
        finally:await self.client.close()
    async def write(self,text):
        if len(text.encode("utf-8"))>1<<20:fail("消息超过本机 ACP 的单帧上限。请缩短附件内容。")
        await self.ws.send_str(text)
    async def read(self):
        import aiohttp
        msg=await self.ws.receive()
        if msg.type!=aiohttp.WSMsgType.TEXT:fail("AgentSoul 连接已断开。请核对原会话，消息不会自动重发。")
        return json.loads(msg.data)

class Rpc:
    def __init__(self,host,link,status=lambda _text:None):
        self.host=host;self.link=link;self.n=0;self.status=status;self.permission=False
    async def connect(self):
        hello=await self.call("initialize",dict(protocolVersion=1,clientCapabilities={},
                        clientInfo=dict(name="desktop-canvas",version="3.7.0")))
        if hello.get("protocolVersion")!=1:fail("宿主未提供 ACP v1。")
        self.cap=hello.get("agentCapabilities",{})
        self.support=self.cap.get("sessionCapabilities",{})
        if self.host=="agentsoul" and (hello.get("agentInfo",{}).get("name")!="agentsoul" or
                not self.cap.get("_meta",{}).get("dev.agentsoul/ext")):
            fail("当前端口未返回 AgentSoul 的 ACP 扩展信息。")
        return hello
    async def call(self,method,params,*,stream=None,timeout=36):
        self.n+=1;n=self.n
        await self.link.write(wire(dict(jsonrpc="2.0",id=n,method=method,params=params)))
        async def receive():
            while True:
                msg=await self.link.read()
                if not isinstance(msg,dict) or msg.get("jsonrpc")!="2.0":fail("ACP 数据格式不匹配。")
                if "method" in msg:
                    if "id" in msg:
                        response=dict(jsonrpc="2.0",id=msg["id"])
                        if msg["method"]=="session/request_permission":
                            # A renderer cannot approve a host action. AgentSoul keeps the question on the PC.
                            response["result"]={"outcome":{"outcome":"cancelled"}}
                            self.permission=True
                            self.status("需要授权，请在宿主确认。桌面不会自动批准。")
                        else:response["error"]=dict(code=-32601,message="Capability not offered")
                        await self.link.write(wire(response))
                    elif msg["method"]=="session/update" and stream:stream(msg.get("params",{}))
                    continue
                if msg.get("id")!=n:continue
                if "error" in msg:
                    issue=msg["error"] or {}
                    code=(issue.get("data") or {}).get("code") if isinstance(issue.get("data"),dict) else None
                    if code=="SESSION_BUSY" or issue.get("code")==-32001:fail("宿主当前会话正忙，请等本轮结束。没有自动重发。")
                    if code in ("AUTH_REQUIRED","AUTH_BACKEND_REQUIRED") or issue.get("code")==-32000:
                        fail("宿主需要登录或配置模型，请在宿主窗口处理。")
                    if issue.get("code")==-32002:fail("这条会话已不可用，请刷新后重选。")
                    if issue.get("code")==-32601:fail("宿主版本暂不支持该会话操作。")
                    fail("宿主未接受本次操作，请核对原会话。不会自动重发。")
                result=msg.get("result")
                if not isinstance(result,dict):fail("宿主响应不完整，请核对原会话。")
                return result
        return await asyncio.wait_for(receive(),timeout)
    async def listing(self,cursor=None):
        if "list" not in self.support:fail("当前宿主未开放 ACP 会话列表。")
        result=await self.call("session/list",{"cursor":cursor} if cursor else {})
        rows=result.get("sessions",[])
        if not isinstance(rows,list):fail("宿主会话列表格式不兼容。")
        return rows,result.get("nextCursor")
    async def attach(self,room):
        cwd=room.cwd or root_for(self.host)
        params=dict(cwd=cwd,mcpServers=[])
        if not room.sid:
            created=await self.call("session/new",params)
            sid=created.get("sessionId")
            if not isinstance(sid,str) or not sid or len(sid)>400:fail("宿主没能创建可用的会话。")
            return sid
        if "resume" in self.support:method="session/resume"
        elif self.cap.get("loadSession"):method="session/load"
        else:fail("此宿主不支持恢复已有会话。")
        # No stream sink here. A backend can replay an old transcript, but it will never reach the canvas.
        response=await self.call(method,dict(params,sessionId=room.sid))
        if response.get("sessionId",room.sid)!=room.sid:fail("会话标识已经改变，请重新选择。")
        return room.sid
    def content(self,question):
        items=[dict(type="text",text=question["question"])]
        for file in question.get("attachments",[]):
            if file["type"]=="text":
                items.append(dict(type="text",text="\n\n"+file["text"]))
            elif file["type"]=="image" and self.cap.get("promptCapabilities",{}).get("image"):
                header,data=file["url"].split(",",1)
                items.append(dict(type="image",mimeType=header.split(";")[0][5:],data=data))
            else:fail("这条宿主连接不接收此附件，正文也未发送。")
        return items
    async def prompt(self,sid,parts,output,request_id):
        def update(params):
            if not isinstance(params,dict) or params.get("sessionId")!=sid:return
            event=params.get("update")
            if not isinstance(event,dict) or event.get("sessionUpdate")!="agent_message_chunk":return
            ext=event.get("_meta",{})
            if isinstance(ext,dict) and ext.get("dev.agentsoul/requestId",request_id)!=request_id:return
            content=event.get("content") or {}
            if isinstance(content,dict) and content.get("type")=="text":
                text=content.get("text")
                if isinstance(text,str) and text:output.add(text,event.get("messageId"))
        payload=dict(sessionId=sid,prompt=parts)
        if self.host=="agentsoul":payload["_meta"]={"dev.agentsoul/requestId":request_id}
        result=await self.call("session/prompt",payload,stream=update,timeout=7200)
        output.flush()
        stop=result.get("stopReason")
        if stop not in ("end_turn","completed"):
            if self.permission:fail("宿主需要确认权限，桌面没有代为授权。请查看原窗口。")
            if stop in ("max_tokens","max_turn_requests"):fail("已到宿主本轮上限，以上内容可能不完整。")
            fail("宿主已停止本轮。请在原会话查看状态。")

def transport(host):
    if host=="agentsoul":return Soul()
    raise HostError("没有可用的 ACP 连接。")

async def listing(host,cursor):
    async with transport(host) as link:
        rpc=Rpc(host,link);await rpc.connect()
        return await rpc.listing(cursor)

async def run(host,room,question,output):
    async with transport(host) as link:
        rpc=Rpc(host,link,output.status)
        await rpc.connect()
        parts=rpc.content(question)
        sid=await rpc.attach(room)
        output.connected(sid)
        await rpc.prompt(sid,parts,output,uuid.uuid4().hex)
