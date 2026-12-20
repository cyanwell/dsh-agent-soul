import test from 'node:test';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {tmpdir} from 'node:os';
import {openMetaStore} from '../src/db/index.mjs';
import {reviewColdOrigins} from '../src/memory/echo-cold-review.mjs';

test('cold pages re-open scoped originals in index order, exclude questions and never accept an obsolete cursor',t=>{
 const dir=fs.mkdtempSync(path.join(tmpdir(),'cold44-'));
 const store=openMetaStore({path:path.join(dir,'meta.sqlite'),mode:'readwrite'});
 t.after(()=>{store.close();fs.rmSync(dir,{recursive:true,force:true});});
 store.migrate();
 const time='2026-12-20T00:00:00Z',db=store.db;
 const hash=text=>createHash('sha256').update(text).digest('hex');
  const insertSource=db.prepare("INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer) VALUES (?,?,?,?,1,'committed',?,'{}',?,0,0,?,4096,?,?,'synthetic')");
 const add=db.prepare("INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES (?,?,?,?,?,'ws',?,1,'demo.jsonl',?,'human',?,0,?,?,?)");
 for (const s of ['archive','other']){
   insertSource.run(s,'/test/'+s,'echo-index/1','v4log',46,46,hash(s),time,time);
   for(let i=1;i<=46;i++){
     const text=(i===1?'下次需要什么？':'下次请记得核实场地资料 ')+i+' '+s;
     add.run(s,i,i,time,i===45?'different':'shared',i,i===5?'assistant':'user',text.length,text,hash(text),'dialogue');
   }
 }
 const anchor={ptr:'v4log:shared#seq=1',sourceId:'archive'};
 const first=reviewColdOrigins(store,anchor);
 assert.equal(first.items.length,8);
 let result=first, seen=new Set();
 while(true){
  for(const item of result.items){
   assert.match(item.clause,/archive/);
   assert(!seen.has(item.ptr));
   seen.add(item.ptr);
  }
  if(result.next===null)break;
  result=reviewColdOrigins(store,{...anchor,cursor:result.next,epoch:result.epoch});
 }
 assert.equal(seen.size,43);
 assert(!seen.has('v4log:shared#seq=1'));assert(!seen.has('v4log:shared#seq=5'));
 db.prepare("UPDATE echo_index_sources SET generation=2 WHERE echo_source_id='archive'").run();
 assert.throws(()=>reviewColdOrigins(store,{...anchor,cursor:first.next,epoch:first.epoch}),{code:'COLD_SOURCE_CHANGED'});
});
