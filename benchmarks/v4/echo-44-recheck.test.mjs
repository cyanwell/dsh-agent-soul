import test from 'node:test';
import assert from 'node:assert/strict';
import {tmpdir} from 'node:os';
import {mkdtempSync,mkdirSync,rmSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {createHash} from 'node:crypto';

test('a weak first pass can be checked once through the real agent loop and original source',async()=>{
 const root=mkdtempSync(join(tmpdir(),'as44-live-'));
 const dataDir=join(root,'data');mkdirSync(dataDir);
 const dbPath=join(dataDir,'meta.sqlite');
 const settings={AGENT_SOUL_HOME:root,AGENT_SOUL_DATA:dataDir,AGENT_SOUL_META_DB:dbPath,
   AGENT_SOUL_WORKSPACE:root,AGENT_SOUL_SOUL_ROOT:join(root,'soul'),AGENT_SOUL_NO_UPDATE_CHECK:'1',AGENT_SOUL_SYNTHETIC_TEST:'1'};
 const before=new Map(Object.keys(settings).map(k=>[k,process.env[k]]));
 const saved=globalThis.__echoKernel;
 let close;
 try {
  Object.assign(process.env,settings);
  writeFileSync(join(root,'config.json'),JSON.stringify({dataDir,__managedTemp:true,workspace:root,memory:{libraryDir:dataDir,indexFile:'meta.sqlite'}}));
  const {openMetaStore}=await import('../../src/db/index.mjs');
  const tools=await import('../../src/adapters/mcp-tools.mjs');
  close=tools.closeEchoReaders;
  assert.equal(tools.metaDbPath().replaceAll('\\','/'),dbPath.replaceAll('\\','/'));
  const meta=openMetaStore({path:dbPath,mode:'readwrite'});
  try {
   meta.migrate();
   const {buildSearchText}=await import('../../src/db/index.mjs');
   const t='2026-12-01T00:00:00Z',s='lab-44',text='由林岚把收据交给江澄。';
   const hash=createHash('sha256').update(text).digest('hex');
   meta.db.prepare("INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer) VALUES (?,?,?,?,1,'committed',1,'{}',1,0,1,?,4096,?,?,'synthetic')").run(s,'/example/'+s,'echo-index/1','v4log',hash,t,t);
   meta.db.prepare("INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES (?,0,1,?,'stage','ws',1,1,'sample','user','human',?,0,?,?,'dialogue')").run(s,t,text.length,text,hash);
   meta.db.prepare('INSERT INTO echo_words_fts(search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES(?,?,?,0,?,1)').run(buildSearchText(text).searchText,text,s,'stage');
  }finally{meta.close();}
  const {createEchoMemoryKernel}=await import('../../src/memory/echo-kernel.mjs');
  const {SessionStore}=await import('../../src/session/store.mjs');
  const {AgentLoop}=await import('../../src/agent/loop.mjs');
  const {ToolRegistry}=await import('../../src/tools/registry.mjs');
  const {registerSoulToolsBridge}=await import('../../src/harness/soul-tools-bridge.mjs');
  const store=new SessionStore(dataDir);
  const sid=store.create(root,'work').id,ask='收据由谁递出？';
  const kernel=createEchoMemoryKernel({dataDir,resolveMetaPath:()=>dbPath,enableVector:false,l1BudgetMs:6000});
  globalThis.__echoKernel=kernel;
  try{
    const registry=new ToolRegistry();
    registerSoulToolsBridge(registry);
    const traces=[];
    const llm={provider:'local',model:'mock',protocol:'openai',async chatRetry(messages,specs,onDelta,n,options){
      const tail=options.runtimeTail?.text??'';
      traces.push({body:JSON.stringify(messages),tail});
      if(traces.length===1) {
        const traceId=tail.match(/traceId=([a-zA-Z0-9_-]+)/u)?.[1];
        const ptr=tail.match(/v4log:stage#seq=1/u)?.[0];
        assert(ptr&&traceId);
        return {text:'',toolCalls:[{id:'probe-1',name:'soul_echo_pulse',args:{action:'recheck',issue:'role',sid:'lab-44',sessionId:sid,traceId,ptr}}]};
      }
      return {text:'核验已完成。',toolCalls:[]};
    }};
    const loop=new AgentLoop({store,llm,tools:registry,config:{huanqi:{processGuard:false},persona:{files:[]},context:{maxTokens:80000}}});
    loop.__echoKernel=kernel;
    store.append(sid,'user',{text:ask});
    const out=await loop.turn(sid,()=>{},{maxSteps:3,approvedTools:['soul_echo_pulse']});
    assert.equal(out.error,undefined);
    assert.equal(traces.length,2);
    assert(!traces[0].tail.includes('林岚'));
    assert(!traces[1].tail.includes('v4log:stage#seq=1'));
    assert(kernel.getRecentTraces(1)[0].delivery.rechecked);
    assert(traces[1].body.includes('林岚'));
    assert(traces[1].body.includes('rechecked-excerpt'));
  }finally{kernel.close();store.closeAll();}
 }finally{close?.();globalThis.__echoKernel=saved;rmSync(root,{recursive:true,force:true,maxRetries:5,retryDelay:50});}
});
