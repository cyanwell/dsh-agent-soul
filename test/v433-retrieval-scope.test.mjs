import test from 'node:test';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {openMetaStore,buildSearchText} from '../src/db/index.mjs';
import {compileSingleDocumentBm25f,scoreDualFieldBm25f} from '../src/db/echo-adaptive-fusion.mjs';
import {createReflexArcEngine} from '../src/db/echo-reflex.mjs';
import {formatReflexTailSection} from '../src/memory/echo-kernel.mjs';
import {echoHybridSearch} from '../src/db/echo-hybrid-search.mjs';

test('precompiled single-document BM25F exactly equals batch scoring for individual comparisons',()=>{
 let seed=185;
 const rand=n=>((seed=(Math.imul(seed,1103515245)+12345)>>>0)>>>5)%n;
 const words=['的','Time','reacting','Reacting','REACTING','react','turns','turned','Going','there','CITY','Cities','city','my','u/src/App.js','s0','报告','上海','15:10','a','the','hello','🌟','可不可以','0.1','v4.3.3','DOG','running','RUN','stop','TIDE_R2'];
 const seq=n=>Array.from({length:n},()=>words[rand(words.length)]).join(' ');
 for(let i=0;i<115;i++){
   const q=i===0?Array.from({length:300},(_,j)=>'id_'+j).join(' '):seq(rand(31));
   const f=compileSingleDocumentBm25f(q);
   for(let k=0;k<6;k++){
     const doc=k===0?q:seq(rand(50));
     assert.equal(f(doc),scoreDualFieldBm25f(q,[doc])[0].score);
   }
 }
});

test('source and time filters precede FTS truncation and apply to injected candidates',async()=>{
 const dir=mkdtempSync(join(tmpdir(),'echo-scope-'));
 const meta=openMetaStore({path:join(dir,'meta.sqlite'),mode:'readwrite'});
 const hash=text=>createHash('sha256').update(text).digest('hex');
 const time='2026-12-18T11:00:00Z';
 try{
  meta.migrate();
 const db=meta.db;
 const insertSource=db.prepare("INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer) VALUES (?,?,?,?,1,'committed',?,'{}',?,0,0,?,4096,?,?,'synthetic')");
 const add=db.prepare("INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES (?,?,?,?,?,'ws',?,1,'demo.jsonl','assistant','chat',?,0,?,?,?)");
 const fts=db.prepare("INSERT INTO echo_words_fts(search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES(?,?,?,?,?,?)");

  for(const sid of ['north','south']){
    insertSource.run(sid,'/demo/'+sid,'echo-index/1','v4log',95,95,hash(sid),time,time);
    for(let i=0;i<95;i++){
      const session='same-'+i;
      const good=sid==='south' && i===94;
      const text=good?'LunarPilot.qml 修正了周六蓝湾放映会的开放时间，现场签到需要提前十五分钟。':'LunarPilot.qml';
      add.run(sid,i,i+1,good?time:'2026-10-13T00:00:00Z',session,1,text.length,text,hash(sid+text+i),'dialogue');
      fts.run(buildSearchText(text).searchText,text,sid,i,session,1);
    }
  }
  const options={limit:3,echoSourceId:'south',since:'2026-12-01',until:'2026-12-31',preferMetaOnly:true,ftsCandidateLimit:30,returnAbstainedCandidates:true};
  let injected=0;
  const q=await echoHybridSearch(db,'LunarPilot.qml',{...options,evidenceRoute:'proposal',vectorSearchFn:async()=>{
   injected++;
   return [{echoSourceId:'north',wordOrd:94,score:1},{echoSourceId:'south',wordOrd:0,score:.99}];
  }});
  assert.equal(injected,1);
  assert.equal(q.channels.vector.count,0);
  assert.equal(q.channels.fts.count,1);
  assert.equal(q.results.length,1);
  assert.equal(q.results[0].echoSourceId,'south');
  assert.match(q.results[0].ptr,/:same-94#seq=1$/);
  const onlyLex=await echoHybridSearch(db,'LunarPilot.qml',{...options,enableVector:false,vectorSearchFn:()=>{injected++;return []}});
  assert.equal(injected,1);
  assert.equal(onlyLex.results[0].ptr,q.results[0].ptr);
  const probes={...options,evidenceRoute:'adaptive',vectorSearchFn:()=>{injected++;return []}};
  const quote='「蓝湾放映会」的现场签到';
  const standard=await echoHybridSearch(db,quote,{...probes,vectorBudget:'normal'});
  assert.equal(standard.channels.vector.routingReason,'named-subject-located');
  assert.equal(injected,2);
  const focused=await echoHybridSearch(db,quote,{...probes,vectorBudget:'focused'});
  assert.equal(focused.channels.vector.routingReason,'named-subject-budget');
  assert.equal(focused.results[0].ptr,standard.results[0].ptr);
  assert.equal(injected,2);
  await echoHybridSearch(db,quote,{...probes,forceDeep:true,vectorBudget:'focused'});
  assert.equal(injected,3);
  const late='Nadia displayed her paintings at the gallery. The gallery is by the harbor. '.repeat(14)+' The opening schedule included four jazz performances.';
  const put='south';
  add.run(put,95,96,time,'poster',1,late.length,late,hash(late),'dialogue');
  fts.run(buildSearchText(late).searchText,late,put,95,'poster',1);
  const ask='What was the opening schedule for the jazz performances at the gallery?';
  const opt={...options,offload:false,budgetMs:3500,enableVector:false};
  const raw=await echoHybridSearch(db,ask,opt);
  assert.equal(raw.verdict,'high');
  const arc=createReflexArcEngine({db});
  const res=await arc.reflexL1(ask,opt);
  assert.equal(res.verdict,'ambiguous');
  assert.equal(res.action,'pointer_hints_only');
  assert.ok(res.items.length>0 && res.items.every(i=>i.hintOnly&&!i.text&&!i.snippet));
  const drawn=[];
  const tail=formatReflexTailSection({...res,results:res.items,stage:'L1'},{evidenceOut:drawn});
  assert.match(tail.text,/来源 south/);
  assert.doesNotMatch(tail.text,/Nadia|jazz/);
  assert.ok(drawn.length && drawn.every(i=>!i.body));
 }finally{meta.close();rmSync(dir,{recursive:true,force:true})}
});
