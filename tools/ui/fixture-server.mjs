import fs from 'node:fs';
import path from 'node:path';
import {pathToFileURL} from 'node:url';
import {once} from 'node:events';
import {fileURLToPath} from 'node:url';
import assert from 'node:assert/strict';
const dir=path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const temp=path.resolve(process.cwd());
assert.equal(temp,path.resolve(process.env.AGENT_SOUL_HOME));
assert.match(path.basename(temp),/^ags-surface-[a-zA-Z0-9_-]+$/);
assert(!fs.existsSync(path.join(temp,'meta.sqlite')));
const channel=path.join(temp,'ready.json');
const mod=p=>import(pathToFileURL(path.join(dir,'src',p)));
const {DEFAULTS}=await mod('config.mjs');
assert(!process.env.ECHO_DOCTOR_PATH);
const {handleIndexApi,createIndexAutoSync}=await mod('organs/index-autosync.mjs');
const {createLedgerService}=await mod('organs/ledger-service.mjs');
const {handleEchoApi}=await mod('adapters/echo-http.mjs');
const {readEchoSourceStatusNonBlocking,disposeEchoAuthorityWorkers}=await mod('adapters/echo-authority-async.mjs');
const {resourceView}=await mod('web/resources.mjs');
const {handleHarnessApi}=await mod('harness/http.mjs');
const {SessionStore}=await mod('session/store.mjs');
const {ToolRegistry}=await mod('tools/registry.mjs');
const {AgentLoop}=await mod('agent/loop.mjs');
const {createServer,injectPage}=await mod('web/server.mjs');
const {createEchoMemoryKernel}=await mod('memory/echo-kernel.mjs');
const {createHarnessRuntime}=await mod('harness/session-runtime.mjs');
const {openMetaStore}=await mod('db/index.mjs');
const {syncNativeSessionToEcho}=await mod('memory/v4-self-echo-sync.mjs');
const cfg=structuredClone(DEFAULTS);
cfg.dataDir=temp;cfg.quiet=true;cfg.port=0;cfg.__managedTemp=true;cfg.workspace=temp;
cfg.memory={...cfg.memory,libraryDir:temp};cfg.soul={root:''};cfg.llm={...cfg.llm,provider:'fake',model:'offline-sim',apiKey:'',baseUrl:'http://127.0.0.1:1'};
const dbPath=path.join(temp,'meta.sqlite');
const ms=openMetaStore({path:dbPath,mode:'readwrite'});ms.migrate();ms.close();
const store=new SessionStore(temp),tools=new ToolRegistry();
let calls=0,fixtureReplies=0;
const workbench=process.argv.includes('--workbench');
cfg.composer={...cfg.composer,intentPredict:{...cfg.composer?.intentPredict,enabled:false}};
fs.writeFileSync(path.join(temp,'config.json'),JSON.stringify({dataDir:temp,workspace:temp,quiet:true,composer:cfg.composer}),{flag:'wx'});
if(workbench){
  const native=store.create(temp,null,{source:'native',title:'展陈方案'});
  store.append(native.id,'user',{text:'展陈方案先核对入口材质和照明。'});
}
const llm={ready:()=>workbench,model:'offline-sim',endpoint:()=>'',protocol:'openai',provider:'fake',stats:()=>({ready:workbench}),
 chat:()=>{calls++;throw Error('offline')},
 async chatRetry(messages,_tools,_onDelta,_retries,opts){
   if(!workbench){calls++;throw Error('offline');}
   const tail=opts?.runtimeTail?.text||'';
   const visible=JSON.stringify(messages);
   fixtureReplies++;
   let text=visible.includes('云南旅行')?'第三天从大理去丽江，傍晚可以在古城散步。':
     visible.includes('云南会议')?'会议资料单独保存在这个话题里。':'已记录在当前话题。';
   if(tail.includes('[PERSISTENT_CONTINUE]')){
     if(tail.includes('单独复核'))text='已回读你选择的引文。请核对行程与会议是否衔接。\n[PERSISTENT_DONE]';
     else if(tail.includes('大理'))text='会前留出一晚给大理，原行程保持独立。\n[PERSISTENT_DONE]';
     else text='请补充出发日期。\n[PERSISTENT_WAIT_USER]';
   }
   return {text,toolCalls:[],usage:{input_tokens:10,output_tokens:10}};
 }};
const loop=new AgentLoop({store,tools,llm,config:cfg});
const hr=createHarnessRuntime({store,loop,tools,dataDir:temp});
const indexAutoSync=createIndexAutoSync({root:dir,config:cfg,dbPath,log:()=>{}});
const ledgerService=createLedgerService({dbPath,readonly:true,retiredJsonlFiles:[]});
const echoStore=()=>({echoSourceStatusAsync:()=>readEchoSourceStatusNonBlocking(dbPath),close(){}});
const echoKernel=createEchoMemoryKernel({readonly:true,config:cfg,metaDbPath:dbPath,enableVector:false});
const server=createServer({store,loop,tools,llm,harnessRuntime:hr,config:cfg,echoStore,ledgerService,echoKernel});
// The product's core-entry also mounts the Harness before the Web server.
// Mirror its read paths using the actual adapters, with no real sources or scheduled indexing.
const delegate=server.listeners('request')[0];
server.removeListener('request',delegate);
server.on('request',(req,res)=>{
  const p=new URL(req.url,'http://127.0.0.1').pathname;
  const baseline=path.join(temp,'echo-before.html');
  if(p==='/benchmark/echo' && req.method==='GET' && req.socket.remoteAddress==='127.0.0.1' && fs.existsSync(baseline)){
    const secret=fs.readFileSync(path.join(temp,'token.txt'),'utf8').trim();
    res.writeHead(200,{'Content-Type':'text/html; charset=utf-8','Cache-Control':'no-store'});
    return res.end(injectPage(fs.readFileSync(baseline,'utf8'),'<script>window.__SOUL_TOKEN='+JSON.stringify(secret)+'</script>'));
  }
  if (req.method==='GET' && ['/api/harness/presets','/api/harness/session/preset','/api/index/status','/api/echo','/api/resources'].includes(p)) {
    if(req.headers['x-soul-token']!==fs.readFileSync(path.join(temp,'token.txt'),'utf8').trim()){
      res.writeHead(401);res.end();return;
    }
    if (p==='/api/index/status') return handleIndexApi(req,res,p,indexAutoSync);
    if (p==='/api/echo') return handleEchoApi(req,res,{log:()=>{}});
    if (p==='/api/resources') {
      res.setHeader('Content-Type','application/json');
      res.end(JSON.stringify(resourceView({config:cfg,dbPath})));
      return;
    }
    handleHarnessApi(req,res,p,{harnessRuntime:hr,dataDir:temp,workspace:temp})
      .catch(()=>{res.writeHead(500);res.end()});
    return;
  }
  delegate.call(server,req,res);
});
server.listen(0,'127.0.0.1');
await once(server,'listening');
const port=server.address().port,base='http://127.0.0.1:'+port;
const req=async(route,opts={})=>fetch(base+route,{...opts,signal:AbortSignal.timeout(30000),redirect:'manual'});
const fixture=await syncNativeSessionToEcho({dbPath,sessionsRoot:temp,sessionId:'demo-room',store:{readFrames:()=>[
 {type:'user',seq:1,text:'档案柜需要核对。',t:Date.now()-8000},
 {type:'user',seq:2,text:'档案柜停用是因为漏雨。',t:Date.now()-5000},
 {type:'user',seq:3,text:'档案柜停用时间改为周五。',t:Date.now()-1000}]}});
try{
 const token=fs.readFileSync(path.join(temp,'token.txt'),'utf8').trim();
 const report=await (await req('/memory-decathlon')).text();
 if(report.includes('__SOUL_TOKEN')||report.includes(token)||!report.includes('记忆十项全能'))throw Error('bad report');
 const input=JSON.stringify({ptr:'v4log:demo-room#seq=1',sourceId:fixture.echoSourceId,query:'档案柜为什么停用？'});
 const auth=await req('/api/echo/evidence-review',{method:'POST',headers:{'X-Soul-Token':token,'Content-Type':'application/json'},body:input});
 const a=await auth.json();
 const noAuth=await req('/api/echo/evidence-review',{method:'POST',headers:{'Content-Type':'application/json'},body:input});
 const health=await (await req('/api/health')).json();
 fs.writeFileSync(channel,JSON.stringify({port,health:health.version,sample:fixture.ok,read:auth.status,n:a.items?.length??0,
  untrusted:noAuth.status,readCode:a.code,report:report.length,hasBody:JSON.stringify(a).includes('漏雨')}));
 const close=new Promise(r=>{process.stdin.once('data',r);process.stdin.once('end',r);setTimeout(r,900000).unref()});
 await close;
}finally{
 server.closeAllConnections?.();server.close();
 await hr.close?.();
 await echoKernel.close();ledgerService.close();await disposeEchoAuthorityWorkers();
 fs.writeFileSync(channel+'.done',JSON.stringify({calls,fixtureReplies}));
 process.exitCode=calls?3:0;
}
