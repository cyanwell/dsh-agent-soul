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
if(!target) throw Error('node echo-44-paired.mjs dev-v2.0.json checkout output.json [--freeze]');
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
  manifest:sha(JSON.stringify(rows)),engine:'reflexL1 / lexical / one source per passage / limit 3',
  measurement:'AgentLoop successful local model transport (no generation), exact normalized reference span in exposed body; no-answer body exposure',
  protocol:sha(readFileSync(new URL(import.meta.url)))};
const save=v=>writeFileSync(target,JSON.stringify(v,null,2)+'\n',{flag:'wx'});
if (process.argv.includes('--freeze')){
  save({policy,ids:rows.map(({id,cluster,source,missing})=>({id,cluster,source,missing}))});
  console.log(policy);process.exit(0);
}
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
    result.push({id:r.id,cluster:r.cluster,source:r.source,missing:r.missing,received:lines.length>0,
      hint:!lines.length&&hit.items.length>0,correct,verdict:hit.verdict,bodyChars:exposure.length,ms:+ms.toFixed(2)});
    if(result.length%50===0) console.log('audited',result.length);
  }
  save({policy,rows:result});console.log('completed',result.length);
} finally {
  arc?.dispose();meta?.close();store?.closeAll();
  rmSync(work,{recursive:true,force:true});
}
