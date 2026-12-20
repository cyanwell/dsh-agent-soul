// Synthetic local evidence only. No host connections, no messages or model accounts.
import { mkdtempSync,rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join,dirname } from 'node:path';
import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import {fileURLToPath,pathToFileURL} from 'node:url';
const root=dirname(dirname(fileURLToPath(import.meta.url)));
const lib=(f)=>import(pathToFileURL(join(root,'src',f)));
const {openMetaStore,buildSearchText}=await lib('db/index.mjs');
const {createEchoGraphHmmTracker}=await lib('db/echo-graph-hmm.mjs');
const {ensureGraphSchema}=await lib('db/echo-graph.mjs');
const {createHmmActiveDispatcher}=await lib('organs/hmm-active-dispatcher.mjs');
const {createReflexArcEngine}=await lib('db/echo-reflex.mjs');
const {createEchoMemoryKernel,formatReflexTailSection}=await lib('memory/echo-kernel.mjs');
test('automatic reflex and graph routes mark a changed event without destroying a manual source',async t=>{
const dir=mkdtempSync(join(tmpdir(),'ion-delivery-'));
const meta=openMetaStore({path:join(dir,'meta.sqlite'),mode:'readwrite'});
const graph=openMetaStore({path:join(dir,'echo-graph.db'),mode:'readwrite'});
let now=Date.parse('2026-12-17T00:00:00Z');
const time = new Date(now).toISOString();
const hash=text=>createHash('sha256').update(text,'utf8').digest('hex');
const sample=[];
try{
 meta.migrate();ensureGraphSchema(graph.db);
 const db=meta.db;
 const insertSource=db.prepare("INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer) VALUES (?,?,?,?,1,'committed',?,'{}',?,0,0,?,4096,?,?,'synthetic')");
 const add=db.prepare("INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES (?,?,?,?,?,'ws',?,1,'demo.jsonl','assistant','chat',?,0,?,?,?)");
 const fts=db.prepare("INSERT INTO echo_words_fts(search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES(?,?,?,?,?,?)");
 const gn=graph.db.prepare("INSERT INTO gn (sid,node_id,kind,session,seq,t_ms,calls) VALUES(?,?,?,?,?,?,0)");
 const registry={};
 const addSource=(sid,rows)=>{
  insertSource.run(sid,'/demo/'+sid,'echo-index/1','v4log',rows.length,rows.length,hash(sid),time,time);
  rows.forEach(([sess,text,cls='dialogue'],i)=>{
   add.run(sid,i,i+1,time,sess,1,text.length,text,hash(text+i),cls);
   fts.run(buildSearchText(text).searchText,text,sid,i,sess,1);
   gn.run(sid,'w:'+i,'word',sess,1,now);
   registry[sess]=i;
  });
 };
 const fill=n=>Array.from({length:n},(_,i)=>['wall'+i,'普通工作记录 '+i+' 号，梳理需求、配置文件、接口日志和操作说明。']);
 const body='AuroraStageGallery 海湾舞台艺术展览馆于2016年正式关闭。';
 const later='AuroraStageGallery 海湾舞台艺术展览馆何时关闭？';
 const wrong='AuroraStageGallery 海湾舞台艺术展览馆何时成立？';
 addSource('gallery',[['curator',body],...fill(20)]);
 const background='Beacon Harbor welcomes visitors. '+
   'A black lighthouse overlooks quiet waters. Boats leave each morning and spend hours near the reef. '+
   'Sailors can stop at a small cafe. Tides are especially strong between April and June. '+
   'The old breakwater shelters wildlife. ';
 const second='The enamel team designed the mural for Beacon Harbor.';
 assert(background.length>220);
 addSource('pier',[['mural',background+second]]);
 const start=(opts={})=>{
  const tracker=createEchoGraphHmmTracker(opts);
  const d=createHmmActiveDispatcher({tracker,nowFn:()=>now});
  const turn=async(sid,text,params={})=>{
   now+=2000;
   const start=performance.now();
   const res=await d.observeAndDeliver({sessionId:sid,text,metaDb:db,graphDb:graph.db,nowMs:now,...params});
   sample.push(performance.now()-start);
   return res;
  };
  return {turn,d,tracker};
 };
 const {turn,d,tracker}=start();

 const shown=await turn('A',later);
 assert.equal(shown.pushed?.session,'curator',JSON.stringify(shown.topCandidates?.[0]));
 assert(d.consumePendingMcpDelta('A'));
 assert(d.getLoadedChainBlock('A')?.includes('2016'));
 const held=await turn('A',wrong);
 assert.equal(held.pushed?.session,undefined);
 assert.equal(held.topCandidates.find(c=>c.session==='curator')?.answerCaution,'event');
 assert(!d.getLoadedChainBlock('A'));
 assert(!d.consumePendingMcpDelta('A'));
 const arc=createReflexArcEngine({db});
 try {
   const read=(q,opts={})=>arc.reflexL1(q,{limit:3,enableVector:false,evidenceRoute:'lexical',
     echoSourceId:'gallery',preferMetaOnly:true,ftsCandidateLimit:30,budgetMs:8000,...opts});
   const decision=await read(wrong);
   assert.equal(decision.deliveryReview?.advisories.event,1,JSON.stringify(decision.items));
   assert.equal(decision.items[0].answerCaution,'event');
   assert.match(decision.items[0].verificationHint,/事件/);
   const manual=await read(wrong,{forceDeep:true});
   assert.equal(manual.items[0].ptr,decision.items[0].ptr);
   assert.equal(manual.items[0].echoSourceId,decision.items[0].echoSourceId);
   assert.match(manual.items[0].snippet,/2016/);
   assert.equal(manual.items[0].snippet,decision.items[0].snippet);
   assert.equal(manual.items[0].score,decision.items[0].score);
   assert.equal(manual.items[0].answerCaution,undefined);
   const cold=await turn('B',wrong);
   assert.equal(cold.topCandidates.find(c=>c.session==='curator')?.answerCaution,'event');
   assert.match(d.getLoadedChainBlock('B'),/待核实/);
   assert.match(d.getLoadedChainBlock('B'),/2016/);
   const ask='Which team designed the mural for Beacon Harbor?';
   const requested=await read(ask,{echoSourceId:'pier',forceDeep:true});
   const projected=await read(ask,{echoSourceId:'pier'});
   assert.equal(projected.items[0]?.ptr,requested.items[0]?.ptr);
   assert.equal(projected.items[0]?.score,requested.items[0]?.score);
   assert.equal(projected.deliveryReview?.advisories?.projection,1,JSON.stringify([projected.verdict,projected.deliveryReview]));
   assert.equal(projected.items[0].answerCaution,'projection');
   assert.equal(projected.items[0].snippet,requested.items[0].snippet);
   assert.match(requested.items[0].snippet,/Beacon Harbor/);
   const correct=await read(later);
   assert.match(correct.items[0].snippet,/2016/);
 }finally{arc.dispose();}
 const kernel=createEchoMemoryKernel({db,dataDir:dir,enableVector:false,l1BudgetMs:6000});
 try {
   const query=(text,extra={})=>kernel.recall({query:text,sessionId:'event-fixture',stage:'auto',enableVector:false,evidenceRoute:'lexical',...extra});
   const positive=await query(later);
   assert.equal(positive.verdict,'high',positive.abstainReason);
   assert.equal(positive.results[0].typedResidual,'bound');
   assert.equal(positive.results[0].snippet,body);
   const mismatch=await query(wrong);
   assert.equal(mismatch.verdict,'ambiguous');
   assert.equal(mismatch.results[0].ptr,positive.results[0].ptr);
   assert.equal(mismatch.results[0].hintOnly,true);
   assert.equal(mismatch.deliveryReview.reasons['unbound-value'],1);
   const audit=[];
   const section=formatReflexTailSection(mismatch,{evidenceOut:audit});
   assert(!section.text.includes('2016'));
   assert.equal(audit[0].body,false);
   for(const guarded of [
     await query(later,{activePtrs:[positive.results[0].ptr]}),
     await query(later,{sessionId:'curator'}),
     await query(body+' 请核对上面这段原话。'),
     await query('AuroraStageGallery 海湾舞台艺术展览馆于2016年正式关闭吗？'),
   ])assert(!guarded.results.some(x=>x.typedResidual==='bound'));
 } finally {kernel.close();}
}finally{
 meta.close();graph.close();
 rmSync(dir,{recursive:true,force:true});
}});
