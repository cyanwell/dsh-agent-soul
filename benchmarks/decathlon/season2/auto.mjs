import {join} from 'node:path';
import {pathToFileURL} from 'node:url';
import {sha} from './generate.mjs';
export async function start({arm,base,documents}){
 const load=f=>import(pathToFileURL(join(base,'thirdparty','dsh-auto-memory','lib',f+'.js')));
 const {buildQueryPlan,lexicalSearch}=await load('shadow-retrieval');
 const {rankFusionRRFPre}=await load('recall-fusion');
 const records=documents.map(d=>({memoryId:'mem_'+sha(d.id).slice(0,32),scope:'Workspace',recordDigest:sha(d.text),sourceRef:d.session,
  sourceEpoch:1,sourceVersion:1,lineStart:d.order,lineEnd:d.order,text:d.text,bytes:Buffer.byteLength(d.text)}));
 const map=new Map(records.map((r,i)=>[r.memoryId,documents[i].id]));
 const triggerTs=Date.parse(documents.at(-1).timestamp)+60000;
 return {query:q=>{
   const plan=buildQueryPlan({trigger:{},window:[{kind:'user',text:q.query}]});
   const lex=lexicalSearch({sources:[],records},plan,{triggerTs,mode:'retrieve'});
   if(lex.dropped?.some(d=>d.stage==='corpus'))throw Error('corpus rejected');
   if(arm.endsWith('_bm25'))return lex.kept.map(d=>map.get(d.memoryId));
   // The plugin consumes pre-ranked dense similarities. All arms use the same
   // L2-normalized ONNX query/doc vectors and the plugin's own RRF function.
   const sparse=new Map(lex.kept.map(d=>[d.memoryId,d.scores.total]));
   const pairs=documents.map((d,i)=>{
    const memoryId=records[i].memoryId;
    let dense=0;for(let k=0;k<d.vector.length;k++)dense+=q.vector[k]*d.vector[k];
    return {memoryId,dense,lex:sparse.get(memoryId)};
   });
   return rankFusionRRFPre(pairs).map(d=>map.get(d.memoryId));
 }};
}
