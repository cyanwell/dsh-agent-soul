import path from 'node:path';
import {pathToFileURL} from 'node:url';
import assert from 'node:assert/strict';
export async function start({arm,base,folder,documents,queries,bgeHub}){
 const load=f=>import(pathToFileURL(path.join(base,'thirdparty','dsh-prime-memory','dist','store',f+'.js')));
 const {MemoryDb}=await load('sqlite');
 const {L1Store}=await load('l1');
 const hybrid=arm.endsWith('_hybrid');
 const dim=hybrid?bgeHub.dim:0;
 const db=new MemoryDb(path.join(folder,'mem.sqlite'),dim);
 db.init({provider:'local',model:bgeHub.meta.modelId,dimensions:dim});
 const caps=db.getCapabilities();
 if(!caps.ftsSearch||(hybrid&&!caps.vectorSearch)){db.close();throw Error('disabled search '+JSON.stringify(caps));}
 const provider={isReady:()=>hybrid,embed:async x=>Float32Array.from(await bgeHub.embedOne(x,true))};
 const store=new L1Store(folder,db,provider,hybrid?'hybrid':'keyword',undefined,0);
 for(const d of documents){
  const entry={id:d.id,content:d.text,type:'episodic',family:'chat',sessionId:d.session,priority:50,createdAt:d.timestamp,updatedAt:d.timestamp,scope:'global'};
  assert(db.upsertL1(entry,hybrid?Float32Array.from(d.vector):undefined),'write failed');
 }
 if(hybrid)assert.equal(db.countL1Vec(),documents.length);
 return {close:()=>db.close(),query:async q=>{
   const items=await store.search(q.query,6,{scoreThreshold:0});
   return items.map(x=>x.id||x.record?.id);
 }};
}
