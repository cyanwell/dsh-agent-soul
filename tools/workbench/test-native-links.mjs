// Isolated integration gate for the five opt-in native tests.
// Supply the *test executable* emitted by cargo test --no-run. Never attach
// to the default port or an installed client. Text-to-speech is a local stub.
import '../ui/loopback-only.cjs';
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import assert from 'node:assert/strict';
import {fileURLToPath} from 'node:url';

const root=fileURLToPath(new URL('../../',import.meta.url));
const testExe=path.resolve(process.argv[2]||'');
if(!/^agentsoulnative-[a-f0-9]{12,32}(?:\.exe)?$/i.test(path.basename(testExe))||
   !fs.existsSync(testExe)||!fs.lstatSync(testExe).isFile())throw Error('Expected an AgentSoulNative cargo test executable');
const temp=fs.mkdtempSync(path.join(os.tmpdir(),'ags-wire-'));
const work=path.join(temp,'home');
const pt=path.join(temp,'pt','current'),nt=path.join(temp,'notify');
for(const dir of [work,pt,nt])fs.mkdirSync(dir,{recursive:true});
const keep=/^(SYSTEMROOT|ComSpec|USERDOMAIN_ROAMINGPROFILE|PATH|WINDIR|PATHEXT|PROCESSOR_ARCHITECTURE|PROGRAMFILES(?:\(X86\))?|SYSTEMDRIVE|NUMBER_OF_PROCESSORS)$/i;
for(const k of Object.keys(process.env))if(!keep.test(k))delete process.env[k];
Object.assign(process.env,{AGENT_SOUL_HOME:work,AGENT_SOUL_DATA:work,HOME:work,USERPROFILE:work,APPDATA:work,
  LOCALAPPDATA:work,TMP:temp,TEMP:temp,TMPDIR:temp,AGENT_SOUL_NO_UPDATE_CHECK:'1',AGENT_SOUL_SYNC:'off',
  AGENT_SOUL_DISABLE_DESKTOP_WATCH:'1',AGENT_SOUL_DISABLE_CONTROL_WATCH:'1',AGENT_SOUL_DISABLE_AGY_WATCH:'1'});
process.chdir(work);
const {createServer}=await import('../../src/web/server.mjs');
const {SessionStore}=await import('../../src/session/store.mjs');
const {ToolRegistry}=await import('../../src/tools/registry.mjs');
const {LlmClient}=await import('../../src/llm/client.mjs');
const {AgentLoop}=await import('../../src/agent/loop.mjs');
const {getRequestStore,recordRequest}=await import('../../src/powertools/telemetry.mjs');
const {installNotify,uninstallNotify}=await import('../../src/notify/index.mjs');
const {fakeLocalTts,fakeKeyStore,request,openSse,sleep}=await import('../../test/notify-helpers.mjs');
const config={host:'127.0.0.1',port:0,dataDir:work,workspace:work,quiet:true,__managedTemp:true,
  context:{maxFrames:20,windowTokens:128000},llm:{protocol:'openai',baseUrl:'http://127.0.0.1:1',model:'fixture',apiKey:''}};
const store=new SessionStore(work),tools=new ToolRegistry(),llm=new LlmClient(config.llm);
const svc=installNotify({config,keyStore:fakeKeyStore(),localTts:fakeLocalTts({ms:520})});
const loop=new AgentLoop({store,tools,llm,config});
const server=createServer({config,store,tools,llm,loop,echoKernel:null});
server.listen(0,'127.0.0.1');
await once(server,'listening');
const port=server.address().port,base='http://127.0.0.1:'+port;
const tokenFile=path.join(work,'token.txt'),token=fs.readFileSync(tokenFile,'utf8').trim();
const auth={'X-Soul-Token':token};
const call=(url,method='GET',body,headers=auth)=>request(port,method,url,{headers,body});
const record=async(name,api,body,status=200,method=body?'POST':'GET')=>{
  const r=await call('/api/notify/'+api,method,body);
  assert.equal(r.status,status,name);
  if(name)fs.writeFileSync(path.join(nt,name),r.buf);
  return r.json;
};
async function notifyFiles(){
  await record('config-default.json','config');
  await record('config-400.json','config',{volume:135},400);
  await record('config-volume55.json','config',{volume:55});
  await record(null,'config',{playOn:'auto',volume:70});
  await record('voices.json','voices');
  await record('tts.json','tts',{text:'测试一条提醒。',engine:'local'});
  const p=await record('phrase-add.json','phrases',{name:'收工',text:'任务已完成。'});
  await record('audio-phrase.wav','audio/'+p.id);
  await record(null,'phrases',{name:'新任务',text:'发现新任务。'});
  await record('phrase-update.json','phrases/'+p.id,{pinned:false});
  await record('phrases.json','phrases');
  for(const kind of ['done','attention'])await record('chime-'+kind+'.wav','chime/'+kind);
  const s=await openSse(port,'/api/notify/stream?client=native',{headers:auth});
  try{
    await s.waitFor(x=>x.comments.includes('connected'));
    await record(null,'test',{kind:'done'});
    await record('config-saved.json','config',{volume:70,events:{
      attention:{sound:{mode:'tts',text:'需要你来看一下'}},
      done:{sound:{mode:'phrase',phraseId:p.id}},
    }});
    await record(null,'test',{kind:'attention'});
    await record(null,'test',{kind:'done'});
    await record('phrase-delete.json','phrases/'+p.id,null,200,'DELETE');
    await record(null,'test',{kind:'done'});
    await s.waitFor(x=>x.events.length>=4);
    fs.writeFileSync(path.join(nt,'stream.txt'),s.raw);
  } finally {s.close();}
  for(let i=0;i<50&&svc.hub.counts().native;i++)await sleep(20);
  await record('recent.json','recent?client=native&after=0');
  await record('recent-after2.json','recent?client=native&after=2');
  await record('status-polling.json','status');
}
async function powerFiles(){
  const prefix='/api/powertools/',sid='sess-fixture-a';
  store.create(work,null,{id:sid,source:'native',title:'分组检查'});
  store.append(sid,'user',{text:'检查计量面板。'});
  await call(prefix+'live?sessionId='+sid);
  const now=Date.now();
  for(let i=0;i<8;i++) {
    recordRequest({ts:now-10000+i*600,sessionId:i===1?'sess-fixture-b':sid,source:'harness',
      model:'deepseek-chat',provider:'deepseek-official',durationMs:440,
      ...(i===6?{status:'error',httpStatus:429,error:'test rate limit'}:
        {status:'ok',inputTokens:10000,outputTokens:100,cacheReadTokens:i%2?0:9000})},getRequestStore());
  }
  const capture=async (name,rel,post=false)=>{
    const reo=await call(prefix+rel,post?'POST':'GET',post?{mode:'standard'}:undefined,post?{}:auth);
    fs.writeFileSync(path.join(pt,name+'.status'),String(reo.status));
    fs.writeFileSync(path.join(pt,name+'.body'),reo.buf);
    return reo.json;
  };
  for(const k of ['24h','7d','30d'])await capture('overview-'+k,'overview?range='+k);
  const page=await capture('events-page1','events?limit=3');
  assert.ok(page.nextBefore,'Seed data was not observed');
  await capture('events-page2','events?limit=3&before='+encodeURIComponent(page.nextBefore));
  for(const [name,rel] of Object.entries({
    'overview-badrange':'overview?range=invalid',events:'events','events-error':'events?status=error',
    'events-cachedrop':'events?cacheDrop=1','events-session':'events?sessionId='+sid,
    'events-session-drop':'events?sessionId='+sid+'&cacheDrop=1','events-badlimit':'events?limit=0',
    pricing:'pricing',live:'live','live-session':'live?sessionId='+sid,
    'live-unknown':'live?sessionId=unknown','unknown-route':'not-present',
  }))await capture(name,rel);
  await capture('pricing-post-noauth','pricing',true);
}
try{
  await notifyFiles();await powerFiles();
  const args=['--ignored','real_kernel','--test-threads=1'];
  const child=spawn(testExe,args,{cwd:work,env:{...process.env,AS_PT_FIXTURE_DIR:path.dirname(pt),
    AS_PT_BASE_URL:base,AS_PT_TOKEN:token,AS_NOTIFY_FIXTURES:nt,
    AS_NOTIFY_LIVE_BASE:base,AS_NOTIFY_LIVE_TOKEN_FILE:tokenFile},windowsHide:true,
    stdio:['ignore','pipe','pipe'],timeout:175000});
  const chunks=[];
  for(const stream of [child.stdout,child.stderr])stream.on('data',c=>chunks.push(c));
  const [code]=await once(child,'exit');
  const text=Buffer.concat(chunks).toString('utf8').replaceAll(token,'<ephemeral>').replaceAll(temp,'<fixture>');
  console.log(text.slice(0,5600));
  assert.match(text,/test result: ok\. 5 passed; 0 failed/);
  assert.equal(code,0);
} finally {
  server.closeAllConnections();await new Promise(r=>server.close(r));
  await uninstallNotify(config);store.closeAll();process.chdir(root);
  assert.equal(path.basename(temp).startsWith('ags-wire-'),true);
  fs.rmSync(temp,{recursive:true,force:true,maxRetries:5,retryDelay:180});
}
