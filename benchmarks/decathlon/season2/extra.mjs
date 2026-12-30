// Open-source competition adapters. No facts, inferred labels or gold IDs are
// added. Each adapter runs the unmodified retrieval code on a fresh store.
import {pathToFileURL} from 'node:url';
import {join,resolve} from 'node:path';
import {mkdtempSync,writeFileSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import assert from 'node:assert/strict';
import {sha} from './generate.mjs';
const load=f=>import(pathToFileURL(f));
const temp=()=>mkdtempSync(join(tmpdir(),'relay-'));
async function runRoom(ctx,setup) {
 const {documents,queries}=ctx,folder=temp();
 const started=performance.now();
 let engine;
 try{
   engine=await setup({...ctx,folder});
   const indexMs=performance.now()-started,results=[];
   for(const q of queries){
    const t=performance.now();
    const list=await engine.query(q);
    const ids=[...new Set(list)].slice(0,6);
    if(ids.some(id=>!id))throw Error('Unresolved plugin id');
    results.push({queryId:q.id,hits:ids.map(id=>({id})),latencyMs:performance.now()-t});
   }
   return {results,indexMs,elapsedMs:performance.now()-started};
 }finally{
   try{await engine?.close?.()}finally{
     rmSync(folder,{recursive:true,force:true,maxRetries:3,retryDelay:90});
   }
 }
}
const external=(local)=>join(process.env.BENCH_EXTERNAL_REPOS,local);
const where=(ctx,local)=>join(ctx.base,'thirdparty',local);
function whale(ctx){
 return runRoom(ctx,async p=>{
  const {searchMemory}=await load(p.arm==='whale_memory'?where(p,'whale-memory/packages/core/index.js'):external('then-later/packages/core/index.js'));
  const idMap=new Map();
  const table=p.documents.map((d,i)=>{
    const id='exp_b_'+(i+1);idMap.set(id,d.id);
    return JSON.stringify({id,at:d.timestamp,day:d.timestamp.slice(0,10),author:'self',source:'chat',chatKey:d.scope,kind:'其它',weight:'normal',then:{text:d.text,scene:'',thought:'',feeling:[]},later:[]});
  });
  writeFileSync(join(p.folder,'self-experience.jsonl'),table.join('\n')+'\n');
  return {query:q=>{
    const res=searchMemory(p.folder,q.query,{allows:()=>true,lang:/[\p{Script=Han}]/u.test(q.query)?'zh':'en',limit:6,maxChars:16000});
    assert.notEqual(res.status,'error');
    return (res.items||[]).flatMap(row=>(row.records||[]).map(rec=>idMap.get(rec.id)));
  }};
 });
}
function surf(ctx){
 return runRoom(ctx,async p=>{
  const {createVectorStore}=await load(where(p,'surfcore/kernel/memory/vector/store.js'));
  const now=Date.parse(p.documents.at(-1).timestamp)+60000;
  const store=createVectorStore({now:()=>now,modelSpace:p.bgeHub.meta.modelId});
  for(const d of p.documents)store.put({id:d.id,text:d.text,importance:50,from:{at:Date.parse(d.timestamp)}},{vector:d.vector});
  assert.equal(store.size(),p.documents.length);
  return {query:q=>store.search({text:q.query,vector:q.vector,limit:6}).map(x=>x.entry.id)};
 });
}
function fish(ctx){
 return runRoom(ctx,async p=>{
  const {__测试:api}=await load(where(p,'dsh-fish-memory/lib/index.js'));
  const now=Date.parse(p.documents.at(-1).timestamp)+60000;
  const data={policy:{baseHalfLifeDays:30,emotionHalfLifeDays:7,baselineWeight:.55,activationWeight:.25,importanceWeight:.15,emotionWeight:.05,threshold:.3,maxItems:6,maxChars:800,rarityK:.8,queryGate:.8,unknownActivation:.5,repeatWindow:0,factCap:1},memories:
    p.documents.map(d=>({id:d.id,text:d.text,at:Date.parse(d.timestamp),importance:.5,emotion:0,kind:'event',tags:[]}))};
  return {query:q=>api.recall(data,q.query,now,q.scope,{原句:q.query}).selected.map(row=>row.m.id)};
 });
}
function span(ctx){
 return runRoom(ctx,async p=>{
   const root=p.arm==='dsh_soul_span'?join(p.base,'pin/dsh-soul/src'):where(p,'dsh-soul-memory/src');
   const {Store}=await load(join(root,'store.js'));
   const {segment,searchIndex}=await load(join(root,'span-index.js'));
   const store=new Store(join(p.folder,'index.sqlite'));
   const scope=p.documents[0].scope,link=new Map();
   for(const session of new Set(p.documents.map(d=>d.session))){
    const lines=p.documents.filter(d=>d.session===session).map(d=>{
      link.set(session+':'+d.order,d.id);
      return {seq:d.order,kind:'user/message',text:d.text,indexText:segment(d.text),hash:sha(d.text),created:Date.parse(d.timestamp)};
    });
    store.putSpans(scope,session,lines);
   }
   assert.equal(store.spanCoverage(scope).spans,p.documents.length);
   return {close:()=>store.close(),query:q=>searchIndex(store,scope,q.query,{limit:6,maxBytes:8000}).spans.map(x=>link.get(x.session+':'+x.seq))};
 });
}
function memu(ctx){
 return runRoom(ctx,async p=>{
   process.env.DSH_MEMU_MEMORY_HOME=p.folder;
   const m=await load(external('dsh-memu-memory/lib/port-memory.js'));
   const libraryId=m.createLibrary({name:p.documents[0].scope,domain:'rp'}).id;
   const entries=p.documents.map(d=>({title:d.text.slice(0,64),content:d.text,source:'user_said',layer:'long_term',status:'active'}));
   const imp=await m.importMemories({libraryId,memories:entries,maxFiles:2000});
   const match=new Map(p.documents.map(d=>[d.text,d.id]));
   const lookup=new Map();
   if(imp?.ids?.length===entries.length)imp.ids.forEach((id,i)=>lookup.set(id,p.documents[i].id));
   const listed=await m.privateList({libraryId,limit:500});
   for(const item of listed.files||[]){
    const raw=item?.content||item.entry?.content,doc=match.get(raw);
    if(doc)lookup.set(item.name||item.entry?.id||item.id,doc);
   }
   assert(lookup.size,'MemU imported no records');
   return {query:async q=>{
     const res=await m.privateRecall({libraryId,query:q.query,limit:6});
     return (res.files||[]).map(f=>lookup.get(f.name||f.entry?.id||f.id)||match.get(f.content||f.entry?.content));
   }};
 });
}
const invoke=name=>async ctx=>runRoom(ctx,async p=>(await import('./'+name+'.mjs')).start(p));
export const adapters={whale_memory:whale,then_later_search:whale,surfcore:surf,dsh_fish_memory:fish,
 dsh_soul_span:span,dsh_soul_memory_span:span,dsh_memu_lexical:memu,
 dsh_prime_memory_keyword:invoke('prime'),dsh_prime_memory_hybrid:invoke('prime'),dsh_soul_hybrid:invoke('soul-graph'),
 dsh_auto_memory_bm25:invoke('auto'),dsh_auto_memory_hybrid:invoke('auto')};
