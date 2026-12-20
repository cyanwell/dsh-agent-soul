// Public, reproducible delivery audit. Requires the original SQuAD 2.0 dev
// JSON (CC BY-SA 4.0, https://rajpurkar.github.io/SQuAD-explorer/).
// No dataset text is bundled or emitted. A supplied paragraph is the scope;
// this is NOT a chat score, an answer F1 or a measurement of human utility.
import {createHash} from 'node:crypto';
import {mkdtempSync,readFileSync,writeFileSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {pathToFileURL} from 'node:url';

const sha=x=>createHash('sha256').update(x).digest('hex');
const file=process.argv[2],root=resolve(process.argv[3]||'.'),target=process.argv[4];
if(!target) throw Error('node echo-44-kernel-audit.mjs dev-v2.0.json checkout output.json [--freeze]');
const raw=readFileSync(file), fingerprint=sha(raw);
if(fingerprint!=='80a5225e94905956a6446d296ca1093975c4d3b3260f1d6c8f68bc2ab77182d8')throw Error('unexpected dev file');
const seed='echov44-passage-pairs-r1';
function order(xs,key){return [...xs].sort((a,b)=>sha(seed+key(a)).localeCompare(sha(seed+key(b))));}
const rows=[];
for (const article of JSON.parse(raw).data){
  const cluster=sha(article.title).slice(0,16);
  const paired=article.paragraphs.filter(p=>[true,false].every(flag=>p.qas.some(q=>q.is_impossible===flag)));
  for (const p of order(paired,x=>x.context).slice(0,4)){
    const source='article-'+sha(p.context).slice(0,18);
    for(const missing of [false,true]){
      const q=order(p.qas.filter(a=>a.is_impossible===missing),a=>a.id)[0];
      rows.push({id:q.id,cluster,source,missing,text:p.context,question:q.question,answers:q.answers.map(x=>x.text)});
    }
  }
}
if(rows.length<200)throw Error('insufficient paired coverage');
const policy={seed,fingerprint,n:rows.length,clusters:new Set(rows.map(x=>x.cluster)).size,
  manifest:sha(JSON.stringify(rows)),engine:'production kernel / lexical / independent one-paragraph database per question',
  measurement:'AgentLoop successful local model transport (no generation), exact normalized reference span in exposed body; no-answer body exposure',
  protocol:sha(readFileSync(new URL(import.meta.url)))};
const save=v=>writeFileSync(target,JSON.stringify(v,null,2)+'\n',{flag:'wx'});
if (process.argv.includes('--freeze')){
  save({policy,ids:rows.map(({id,cluster,source,missing})=>({id,cluster,source,missing}))});
  console.log(policy);process.exit(0);
}
// A separate end-to-end transport check. No injected search responses,
// no shared passages between sessions, and no model answer generation.
const isolated=mkdtempSync(join(tmpdir(),'echo-bus-audit-'));
try{
  Object.assign(process.env,{
    AGENT_SOUL_HOME:isolated, AGENT_SOUL_DATA:isolated, AGENT_SOUL_WORKSPACE:isolated,
    AGENT_SOUL_META_DB:join(isolated,'unused.sqlite'), AGENT_SOUL_NO_UPDATE_CHECK:'1',
    AGENT_SOUL_SYNTHETIC_TEST:'1', AGENT_SOUL_ECHO_ROUTE:'lexical',
    SOUL_ECHO_GRAPH:join(isolated,'empty-graph.sqlite'),
  });
  if(process.env.AGENT_SOUL_ANSWER_GUARD==='experimental'||process.env.AGENT_SOUL_EXCERPT_REPAIR==='experimental')
    throw Error('default policy only');
  const load=file=>import(pathToFileURL(join(root,'src',file)).href);
  const {openMetaStore,buildSearchText}=await load('db/index.mjs');
  const {createEchoMemoryKernel}=await load('memory/echo-kernel.mjs');
  const {AgentLoop}=await load('agent/loop.mjs');
  const {SessionStore}=await load('session/store.mjs');
  const {ToolRegistry}=await load('tools/registry.mjs');
  const {FRAME}=await load('session/frame.mjs');
  const normal=s=>s.normalize('NFKC').toLowerCase().replace(/\s+/gu,' ').trim();
  const time='2026-12-10T10:00:00Z',result=[];
  for(const r of rows){
    const workspace=mkdtempSync(join(isolated,'case-'));
    let meta,kernel,store;
    try{
      const dbPath=join(workspace,'meta.sqlite');
      meta=openMetaStore({path:dbPath,mode:'readwrite'});
      meta.migrate();
      const db=meta.db;
      const source=db.prepare("INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer) VALUES (?,?,?,?,1,'committed',1,'{}',1,0,1,?,4096,?,?,'synthetic')");
      const word=db.prepare("INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES (?,0,1,?,?,'ws',1,1,'demo.jsonl','assistant','chat',?,0,?,?,'dialogue')");
      const fts=db.prepare("INSERT INTO echo_words_fts(search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES(?,?,?,0,?,1)");
      const sid=r.source,text=r.text;
      source.run(sid,'/example/'+sid,'echo-index/1','v4log',sha(text),time,time);
      word.run(sid,time,sid,text.length,text,sha(text));
      fts.run(buildSearchText(text).searchText,text,sid,sid);
      store=new SessionStore(join(workspace,'turns'));
      kernel=createEchoMemoryKernel({
        dataDir:workspace,db,resolveMetaPath:()=>dbPath,enableVector:false,l1BudgetMs:8000
      });
      const conversation=store.create(workspace,'audit').id;
      let tail=null;
      const loop=new AgentLoop({store,llm:{provider:'local',model:'counter',protocol:'openai',
        async chatRetry(messages,specs,onDelta,tries,options){
          tail=String(options?.runtimeTail?.text||'');
          return {text:'OK',toolCalls:[]};
        }
      },tools:new ToolRegistry(),config:{huanqi:{processGuard:false},persona:{files:[]},context:{maxTokens:80000}}});
      loop.__echoKernel=kernel;
      store.append(conversation,FRAME.USER,{text:r.question});
      const start=performance.now();
      const reply=await loop.turn(conversation,()=>{},{maxSteps:1});
      const ms=performance.now()-start;
      if(reply?.error||tail==null)throw Error('missing turn at '+result.length);
      const trace=kernel.getRecentTraces(1)[0];
      if(!trace||trace.timedOut)throw Error('incomplete kernel call at '+result.length);
      const pointer='v4log:'+sid+'#seq=1';
      const echoLines=tail.split('\n').filter(line=>line.includes(pointer));
      const excerpts=echoLines.filter(line=>line.includes(': ')).map(line=>line.slice(line.indexOf(': ')+2));
      const exposure=normal(excerpts.join(' '));
      if(excerpts.length>1)throw Error('duplicate body');
      result.push({id:r.id,cluster:r.cluster,source:r.source,missing:r.missing,received:!!exposure,
        correct:!r.missing&&r.answers.some(ans=>normal(ans)&&exposure.includes(normal(ans))),
        bodyChars:exposure.length,hint:!exposure&&echoLines.length>0,stage:trace.stage,verdict:trace.verdict,
        qualified:echoLines.some(line=>line.includes('待核实 · ')),digest:sha(JSON.stringify(excerpts)),
        trimmedDigest:sha(JSON.stringify(excerpts.map(t=>t.trimEnd()))),normalizedDigest:sha(exposure),
        selfEcho:kernel.getObservabilitySnapshot().counters.selfEchoFiltered,ms:+ms.toFixed(2)});
      if(result.length%25===0)console.log('checked',result.length);
    }finally{
      kernel?.close();store?.closeAll();meta?.close();
      rmSync(workspace,{recursive:true,force:true,maxRetries:5,retryDelay:50});
    }
  }
  save({policy,rows:result});console.log('complete',result.length);
}finally{
  rmSync(isolated,{recursive:true,force:true,maxRetries:5,retryDelay:50});
}
