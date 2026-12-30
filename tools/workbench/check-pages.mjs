// Page reachability uses the real HTTP dispatcher with a temporary home.
// Inline scripts and static modules are parsed, not executed. Interactive
// coverage is a separate check in tools/ui/check-web.py.
import '../ui/loopback-only.cjs';
import {Script,SourceTextModule} from 'node:vm';
import {once} from 'node:events';
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import {fileURLToPath} from 'node:url';
const home=fs.mkdtempSync(path.join(os.tmpdir(),'ags-pages-'));
const web=fileURLToPath(new URL('../../src/web/',import.meta.url));
const initial=process.cwd();
for(const k of Object.keys(process.env))if(!/^(?:SystemRoot|windir|path|pathext|comspec|ProgramFiles(?:\(x86\))?|OS|SystemDrive|PROCESSOR_ARCHITECTURE|NUMBER_OF_PROCESSORS)$/i.test(k))delete process.env[k];
Object.assign(process.env,{HOME:home,USERPROFILE:home,AGENT_SOUL_HOME:home,TEMP:home,TMP:home,APPDATA:home,LOCALAPPDATA:home,
  AGENT_SOUL_DISABLE_DESKTOP_WATCH:'1',AGENT_SOUL_DISABLE_CONTROL_WATCH:'1',AGENT_SOUL_DISABLE_AGY_WATCH:'1',AGENT_SOUL_SYNC:'off',
  AGENT_SOUL_NO_UPDATE_CHECK:'1'});
process.chdir(home);
const {DEFAULTS}=await import('../../src/config.mjs');
const {SessionStore}=await import('../../src/session/store.mjs');
const {ToolRegistry}=await import('../../src/tools/registry.mjs');
const {createServer}=await import('../../src/web/server.mjs');
const {AgentLoop}=await import('../../src/agent/loop.mjs');
const config={...structuredClone(DEFAULTS),quiet:true,dataDir:home,workspace:home,port:0,__managedTemp:true};
config.memory={libraryDir:home};config.soul={root:''};
config.llm={model:'offline',provider:'local',apiKey:'',baseUrl:'http://127.0.0.1:1'};
const llm={ready:()=>false,stats:()=>({ready:false})},tools=new ToolRegistry(),store=new SessionStore(home);
const loop=new AgentLoop({store,tools,llm,config});
const server=createServer({store,loop,config,tools,llm,echoKernel:null});
const routes={shell:'/chat',lumen:'/lumen-classic','memory-decathlon':'/memory-decathlon',params:'/params'};
const outputs=[],problems=[],modules=new Set(),assets=new Set();
async function get(p){
  const response=await fetch('http://127.0.0.1:'+server.address().port+p,
    {redirect:'manual',signal:AbortSignal.timeout(15000)});
  const body=await response.text();
  return {body,code:response.status,type:response.headers.get('content-type'),location:response.headers.get('location')};
}
function check(m,body,module){
  try{if(module)new SourceTextModule(body,{identifier:m});else new Script(body,{filename:m});}
  catch(e){problems.push({path:m,code:'syntax',message:String(e.message).slice(0,96)});}
}
try{
  server.listen(0,'127.0.0.1');await once(server,'listening');
  for(const file of fs.readdirSync(web).filter(p=>p.endsWith('.html')).sort()){
    const name=file.replace(/\.html$/,'');
    const url=routes[name]||'/'+name;
    const res=await get(url);
    const legacy=name==='params';
    if(legacy?!(res.code===302&&res.location==='/settings'):
      !(res.code===200&&/^text\/html/i.test(res.type||'')&&/<(?:!doctype|html)\b/i.test(res.body))){
      problems.push({path:url,code:res.code,location:res.location||null});
    }
    const src=fs.readFileSync(path.join(web,file),'utf8');
    let count=0;
    for(const [,header,body] of src.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script\s*>/gi)){
      if(!body.trim()||/\bsrc\s*=/.test(header))continue;
      const type=header.match(/\btype=["']([\w./+-]+)["']/)?.[1];
      if(type&&!['module','text/javascript','application/javascript'].includes(type))continue;
      check(file+'#'+(++count),body,type==='module');
    }
    for(const x of src.matchAll(/(?:src|href)=["'](\/shared\/[^?"'#]+)/g))assets.add(x[1]);
    outputs.push({url,file,status:res.code,redirect:res.location,inline:count});
  }
  for(const file of fs.readdirSync(path.join(web,'shared')).filter(f=>/\.(?:js|css)$/.test(f))){
    const url='/shared/'+file;
    assets.add(url);
    if(file.endsWith('.js')){
      modules.add(file);check(file,fs.readFileSync(path.join(web,url),'utf8'),true);
    }
  }
  for(const url of assets){
    const asset=await get(url);
    if(asset.code!==200||!asset.body.trim()||/text\/html/.test(asset.type||''))problems.push({path:url,code:asset.code});
  }
  const summary={ok:problems.length===0,routes:outputs.length,html:outputs.filter(x=>x.status===200).length,
    redirects:outputs.filter(x=>x.status===302).length,assets:assets.size,modules:modules.size,outputs,problems};
  console.log(JSON.stringify(summary,null,2));
  if(!summary.ok)process.exitCode=1;
}finally{
  server.closeAllConnections();await new Promise(r=>server.close(r));store.closeAll();
  process.chdir(initial);
  if(path.basename(home).startsWith('ags-pages-'))fs.rmSync(home,{recursive:true,force:true,maxRetries:4});
}
