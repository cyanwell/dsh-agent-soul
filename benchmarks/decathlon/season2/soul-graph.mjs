import {pathToFileURL} from 'node:url';
import {join} from 'node:path';
import assert from 'node:assert/strict';
export async function start({base,documents,queries,folder}){
 const lib=f=>import(pathToFileURL(join(base,'pin','dsh-soul','src',f+'.js')));
 const {Store}=await lib('store');
 const {rankedRecall}=await lib('graph-search');
 const scope=documents[0].scope, now=Date.parse(documents.at(-1).timestamp)+60000;
 const store=new Store(join(folder,'claims.sqlite'),{now:()=>now,rankedRecall:true});
 store.recordNodes(scope,{nodes:documents.map(d=>({id:d.id,kind:'fact',claim:d.text,seq:d.order,session:d.session,source:'user',valid_from:Date.parse(d.timestamp),turn:d.order}))});
 for(const d of documents)store.putNodeVec(d.id,d.vector);
 assert.equal(store.listNodeVecs(scope).length,documents.length);
 return {close:()=>store.close(),query:q=>{
   const result=rankedRecall(store,scope,q.query,{limit:6,now,allowEmbed:true,queryVec:q.vector,includeSuperseded:false,includeRetired:false});
   if(result.items.length)assert.equal(result.mode,'rrf-3ch');
   return result.items.map(x=>x.id);
 }};
}
