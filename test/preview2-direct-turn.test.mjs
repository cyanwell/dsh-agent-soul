import test from 'node:test';
import assert from 'node:assert/strict';
import os from 'node:os';
import path from 'node:path';
import fs from 'node:fs';
import {createServer} from '../src/web/server.mjs';
import {SessionStore} from '../src/session/store.mjs';
import {ToolRegistry} from '../src/tools/registry.mjs';
import {createHarnessRuntime} from '../src/harness/session-runtime.mjs';
import {resolveTurnSecurityContext} from '../src/agent/loop.mjs';
import {continuationViewer} from '../src/memory/echo-local-turn.mjs';

test('Loopback UI to session runtime keeps an authenticated continuation scoped to that turn',async()=>{
 const dir=fs.mkdtempSync(path.join(os.tmpdir(),'echo-turn-preview-'));
 const old=new Map(['AGY','CONTROL','DESKTOP'].map(n=>'AGENT_SOUL_DISABLE_'+n+'_WATCH').map(k=>[k,process.env[k]]));
 for(const k of old.keys())process.env[k]='1';
 const config={host:'127.0.0.1',port:0,dataDir:dir,quiet:true,__managedTemp:true,
   llm:{protocol:'openai',baseUrl:'http://127.0.0.1:9',apiKey:'',model:'offline'},
   context:{maxFrames:20,windowTokens:32768}};
 const store=new SessionStore(dir),tools=new ToolRegistry(),trace=[];
 let desired='';
 const loop={config,llm:{ready:()=>false,stats:()=>({ready:false})},async turn(sessionId,emit,opts){
    const security=resolveTurnSecurityContext({sessionId,turnOpts:opts,preset:opts.preset});
    trace.push(continuationViewer(opts,security,sessionId,desired).viewer?.role??'none');
    emit({kind:'text',text:'ok'});
    return {text:'ok',steps:1,maxSteps:1};
 }};
 const harnessRuntime=createHarnessRuntime({store,loop,tools});
 const srv=createServer({store,loop,tools,config,harnessRuntime});
 try{
   await new Promise((ok,fail)=>srv.once('error',fail).listen(0,'127.0.0.1',ok));
   const base='http://127.0.0.1:'+srv.address().port;
   const key=fs.readFileSync(path.join(dir,'token.txt'),'utf8').trim();
   const sessionId=store.create(dir,null,{id:'continuation-preview-direct'}).id;
   const question='继续上次的校车排班，司机和出发地点分别是什么？';
   for(const [text,extra,result] of [[question,{},'owner'],[question,{Origin:base},'owner'],['今天开会。',{},'none']]){
     desired=text;
     const res=await fetch(base+'/api/turn',{method:'POST',
       headers:{'X-Soul-Token':key,'Content-Type':'application/json',...extra},
       body:JSON.stringify({sessionId,text}),signal:AbortSignal.timeout(30000)});
     assert.equal(res.status,200);
     assert((await res.text()).includes('"kind":"end"'));
     assert.equal(trace.at(-1),result);
   }
   assert.deepEqual(trace,['owner','owner','none']);
 }finally{
   srv.closeAllConnections?.();
   await new Promise(ok=>srv.close(ok));
   store.closeAll?.();
   for(const [k,v] of old){if(v===undefined)delete process.env[k];else process.env[k]=v}
   const resolved=fs.realpathSync(dir);
   if(path.dirname(resolved)===fs.realpathSync(os.tmpdir())&&path.basename(resolved).startsWith('echo-turn-preview-'))
     fs.rmSync(resolved,{recursive:true,force:true,maxRetries:3});
 }
});
