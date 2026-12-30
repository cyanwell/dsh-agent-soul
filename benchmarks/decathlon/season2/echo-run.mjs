// The two ECHO revisions use the same production hybrid search, store API and
// query vector transport. Only sealed input records enter this in-memory DB.
import {DatabaseSync} from 'node:sqlite';
import {pathToFileURL} from 'node:url';
import path from 'node:path';
import assert from 'node:assert/strict';
import {sha} from './generate.mjs';
export async function echoRunner(root,{windows=false}={}) {
 const at=f=>import(pathToFileURL(path.join(root,'src/db',f+'.mjs')));
 const {echoHybridSearch}=await at('echo-hybrid-search');
 const {migrate}=await at('migrate');
 const {openEchoPtr}=await at('echo');
 const native=windows?await at('echo-windows'):null;
 const {buildSearchText,registerEchoVectorModel,putEchoSourceVectors,searchEchoSourceVectors}=await at('index');
 return async ({documents,queries,defaultTopK,bgeHub})=>{
  const started=performance.now();
  const db=new DatabaseSync(':memory:');
  const source='relay-readonly',byPtr=new Map();
  const options={echoSourceId:source,viewer:{role:'owner',scene:'direct'},preferMetaOnly:true,includeCold:false,includeNonDialogue:false,includeV4Fallback:false};
  try {
   migrate(db);
   const stamp=documents.at(-1).timestamp;
   db.prepare('INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)').run(
      source,'/opaque/relay-scope','echo-index/1','log',1,'committed',documents.length,JSON.stringify({seq:documents.length}),documents.length,0,0,sha(documents[0].scope),documents.reduce((n,v)=>n+v.text.length,0),stamp,stamp,'decathlon');
   const insert=db.prepare('INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)');
   const fts=db.prepare('INSERT INTO echo_words_fts (search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?)');
   db.exec('BEGIN');
   const vectors=[];
   for(const [i,d] of documents.entries()){
     const seq=i%50+1,hash=sha(d.text);
     insert.run(source,i,i+1,d.timestamp,d.session,d.scope,seq,seq,'log','user','say',d.text.length,0,d.text,hash,'dialogue');
     fts.run(buildSearchText(d.text).searchText,d.text,source,i,d.session,seq);
     byPtr.set('log:'+d.session+'#seq='+seq,d);
     vectors.push({wordOrd:i,contentHash:hash,vector:Float32Array.from(d.vector)});
   }
   db.exec('COMMIT');
   const spec=bgeHub.shared.modelSpec;
   const model=registerEchoVectorModel(db,spec,{preferMetaOnly:true});
   if(windows){
     // Isolated reproduction of the normal single-window ingestion and
     // adaptive/hybrid HTTP search path, without an injected vector callback.
     const rows=vectors.map(({wordOrd,contentHash,vector})=>{
       const text=documents[wordOrd].text;
       const ranges=native.windowsOf(text);
       assert.equal(ranges.length,1);
       const [one]=ranges;
       assert.equal(one.text,text);
       assert.equal(one.start,0);
       assert.equal(one.end,text.length);
       return {wordOrd,windowOrd:one.index,charStart:one.start,charEnd:one.end,text,
         sourceContentHash:contentHash,vector};
     });
     native.putWindowVectors(db,source,model.modelKey,spec.dimension,rows,{mode:'replace',preferMetaOnly:true});
   }else{
     putEchoSourceVectors(db,source,spec,vectors,{mode:'replace',preferMetaOnly:true});
   }
   const indexMs=performance.now()-started,results=[],diag={vectors:0,fts:0,abstained:0,continuation:0,changes:0};
   const activeNow=Date.parse(stamp)+60000;
   for(const q of queries){
     const t=performance.now();
     const vec=Float32Array.from(q.vector);
     const answer=await echoHybridSearch(db,q.query,{...options,limit:defaultTopK,offload:false,nowMs:activeNow,queryVector:vec,
       ...(windows?{modelKey:model.modelKey,evidenceRoute:'adaptive'}:{
         vectorSearchFn:(_query,ctx)=>searchEchoSourceVectors(db,vec,{...options,modelKey:model.modelKey,limit:ctx.limit}),
       }),
     });
     assert.equal(answer.ok,true);
     if(windows&&answer.channels?.vector?.degraded)throw Error('Local windows unavailable: '+answer.channels.vector.reason);
     if(answer.counts.vector)diag.vectors++;
     if(answer.counts.fts)diag.fts++;
     if(answer.abstained)diag.abstained++;
     if(answer.continuation?.active)diag.continuation++;
     if(answer.continuation?.changed)diag.changes++;
     const hits=answer.results.map(h=>{
       const src=byPtr.get(h.ptr),reopened=openEchoPtr(db,h.ptr,{...options,contextRadius:0});
       assert(src&&reopened.ok&&src.text===reopened.word?.text&&src.scope===q.scope&&reopened.word.role==='user','Unresolved original');
       assert(!h.superseded,'superseded');
       return {id:src.id};
     });
     if(answer.abstained)assert.equal(hits.length,0);
     results.push({queryId:q.id,hits,latencyMs:performance.now()-t});
   }
   return {results,diagnostics:diag,indexMs,elapsedMs:performance.now()-started};
  }finally{db.close();}
 };
}
