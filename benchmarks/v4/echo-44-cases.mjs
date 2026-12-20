import {createHash} from 'node:crypto';
import {mkdtempSync,writeFileSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {pathToFileURL} from 'node:url';

const sha=x=>createHash('sha256').update(x).digest('hex');
const root=resolve(process.argv[2]||'.'),target=process.argv[3];
if(!target) throw Error('node echo-44-cases.mjs checkout output.json');
const fixture=[
  ['stage-early','海岸课堂订阅试点费用是多少？','海岸课堂订阅初期试点12元，中期18元，后期24元。','12元',['18元','24元']],
  ['stage-late','海岸课堂订阅后期费用是多少？','海岸课堂订阅初期试点12元，中期18元，后期24元。','24元',['12元','18元']],
  ['stage-missing','海岸课堂订阅试点费用是多少？','海岸课堂订阅中期18元，后期24元。',null,[]],
  ['stage-negative','海岸课堂订阅试点费用是多少？','海岸课堂订阅试点不是12元。',null,[]],
  ['stage-uncertain','海岸课堂订阅试点费用是多少？','海岸课堂订阅试点价格可能是12元。',null,[]],
  ['stage-conflict','海岸课堂订阅试点费用是多少？','海岸课堂订阅试点价格12元。海岸课堂订阅试点价格18元。',null,[]],
  ['transfer','收据由谁递出？','由林岚把收据交给江澄。','林岚',[]],
  ['transfer-question','收据由谁递出？','是否由江澄把收据交给林岚？',null,[]],
  ['transfer-wrong-object','收据由谁递出？','收据待核对。由江澄把书稿交给林岚。',null,[]],
  ['transfer-cancel','收据由谁递出？','由林岚把收据交给江澄。该交接已撤回。',null,[]],
  ['time-role','月港音乐节几点签到？','月港音乐节 19:30 开场，彩排另行通知。',null,[]],
  ['time-ready','月港音乐节几点签到？','月港音乐节签到时间为 18:40。','18:40',[]],
];
const rows=fixture.map(([id,question,text,expected,excluded],i)=>({id,question,text,expected,excluded,cluster:'synthetic',source:'scope-'+i,missing:!expected,answers:expected?[expected]:[]}));
const policy={test:'diagnostic-only',n:rows.length,signature:sha(JSON.stringify(rows))};
const save=v=>writeFileSync(target,JSON.stringify(v,null,2)+'\n',{flag:'wx'});
const load=(file)=>import(pathToFileURL(join(root,'src',file)).href);
const {openMetaStore,buildSearchText}=await load('db/index.mjs');
const {createReflexArcEngine}=await load('db/echo-reflex.mjs');
const {AgentLoop}=await load('agent/loop.mjs');
const {SessionStore}=await load('session/store.mjs');
const {ToolRegistry}=await load('tools/registry.mjs');
const {FRAME}=await load('session/frame.mjs');
const normal=s=>s.normalize('NFKC').toLowerCase().replace(/\s+/g,' ').trim();
const work=mkdtempSync(join(tmpdir(),'echo-passage-'));
const time='2026-12-10T10:00:00Z';
let meta,arc,store;
const result=[];
try {
  store=new SessionStore(join(work,'turns'));
  meta=openMetaStore({path:join(work,'meta.sqlite'),mode:'readwrite'});
  meta.migrate();
  const db=meta.db;
  const source=db.prepare("INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer) VALUES (?,?,?,?,1,'committed',1,'{}',1,0,1,?,4096,?,?,'synthetic')");
  const word=db.prepare("INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES (?,0,1,?,?,'ws',1,1,'demo.jsonl','assistant','chat',?,0,?,?,'dialogue')");
  const fts=db.prepare("INSERT INTO echo_words_fts(search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES(?,?,?,0,?,1)");
  db.exec('BEGIN');
  for(const [sid,text] of new Map(rows.map(r=>[r.source,r.text]))){
    source.run(sid,'/example/'+sid,'echo-index/1','v4log',sha(text),time,time);
    word.run(sid,time,sid,text.length,text,sha(text));
    fts.run(buildSearchText(text).searchText,text,sid,sid);
  }
  db.exec('COMMIT');
  arc=createReflexArcEngine({db});
  let search, tail, receipt;
  const loop=new AgentLoop({store,llm:{provider:'local',model:'counter',protocol:'openai',
    async chatRetry(messages,specs,onDelta,tries,options){
      tail=String(options?.runtimeTail?.text||'');
      return {text:'OK',toolCalls:[]};
    }
  },tools:new ToolRegistry(),config:{huanqi:{processGuard:false},persona:{files:[]},context:{maxTokens:80000}}});
  // Fixed scope is passed to the production L1 engine before the request.
  // Adapt L1's shape to the kernel return contract. Do not simulate L0/graph.
  loop.__echoKernel={
    recall:async({query})=>{if(query!==search.question)throw Error('request drift');return search;},
    observeOutcome:o=>{receipt=o;return {observed:true}}
  };
  for(const r of rows){
    const started=performance.now();
    const hit=await arc.reflexL1(r.question,{limit:3,enableVector:false,evidenceRoute:'lexical',
      echoSourceId:r.source,preferMetaOnly:true,ftsCandidateLimit:30,budgetMs:8000});
    const ms=performance.now()-started;
    if(!hit.ok||hit.timedOut) throw Error('incomplete L1 '+r.id);
    if(hit.items.some(x=>x.echoSourceId!==r.source))throw Error('scope mismatch');
    const sid=store.create(work,'audit').id;
    tail=null;receipt=null;
    search={...hit,question:r.question,traceId:'paired-'+r.id,stage:'L1',results:hit.items};
    store.append(sid,FRAME.USER,{text:r.question});
    const reply=await loop.turn(sid,()=>{},{maxSteps:1});
    if(reply?.error||tail==null)throw Error('missing request '+r.id);
    const bodies=hit.items.filter(i=>!i.hintOnly && receipt?.deliveredEvidence.some(x=>x.ptr===i.ptr&&x.sourceId===r.source));
    const lines=tail.split('\n').filter(line=>bodies.some(b=>line.includes(b.ptr)&&line.includes(': ')))
      .map(line=>normal(line.slice(line.indexOf(': ')+2)));
    if(lines.length!==bodies.length)throw Error('receipt mismatch '+r.id);
    const exposure=lines.join(' ');
    const correct=!r.missing && r.answers.some(ans=>normal(ans)&&exposure.includes(normal(ans)));
    result.push({id:r.id,cluster:r.cluster,source:r.source,missing:r.missing,exposure,clean:r.missing?!exposure:correct&&!r.excluded.some(k=>exposure.includes(k)),received:lines.length>0,
      hint:!lines.length&&hit.items.length>0,correct,verdict:hit.verdict,bodyChars:exposure.length,ms:+ms.toFixed(2)});
    if(result.length%50===0) console.log('audited',result.length);
  }
  save({policy,rows:result});console.log('Controlled cases, first-pass criteria met:',result.filter(r=>r.clean).length,'/',result.length);
} finally {
  arc?.dispose();meta?.close();store?.closeAll();
  rmSync(work,{recursive:true,force:true});
}
