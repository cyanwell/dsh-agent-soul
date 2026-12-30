import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import assert from 'node:assert/strict';
import {sha} from './generate.mjs';
export const spec=JSON.parse(readFileSync(new URL('protocol.json',import.meta.url)));
export const norm=v=>String(v??'').normalize('NFKC').trim().toLowerCase().replace(/[\s。]+$/u,'').replace(/\s+/g,'');
// Only strip a conventional unit when the answer field is numeric.
// Extra prose, alternative assertions and reordered fields remain failures.
function canonical(x,gold){
 const v=norm(x);
 if(!/^\d+(?:\.\d+)?$/.test(gold))return v;
 const m=v.match(/^(?:第)?(\d+(?:\.\d+)?)(?:号|日|格|层|人|位|份|箱|件|克|毫升|ml|g)?$/u);
 return m?String(Number(m[1])):v;
}
export function correctTuple(expected,output){
 const values=Array.isArray(output)?output:(typeof output==='string'?output.split('|'):[]);
 return values.length===expected.length&&values.every((x,i)=>['string','number'].includes(typeof x)&&canonical(x,expected[i])===norm(expected[i]));
}
export function loadFile(root,name){
 const raw=readFileSync(join(root,name+'.jsonl'),'utf8').replaceAll('\r\n','\n');
 assert.equal(sha(raw),spec.hashes[name],'Unexpected input '+name);
 return raw.trimEnd().split('\n').map(x=>JSON.parse(x));
}
export function proofComplete(key,ids){
 const visible=new Set(ids);
 return [key.required,...key.alternatives||[]].some(set=>set.length>0&&set.every(x=>visible.has(x)));
}
export function canonicalEvidence(query,ids,docs){
 assert(Array.isArray(ids)&&ids.length<=spec.evidenceBudget.topK&&new Set(ids).size===ids.length,'invalid retrieval budget');
 const rows=ids.map(id=>docs.get(id));
 assert(rows.every(d=>d&&d.scope===query.scope&&d.text.length<=spec.evidenceBudget.perRecordChars),'invalid origin');
 return rows.sort((a,b)=>a.order-b.order);
}
export function grade(key,ids,answer){
 const proof=proofComplete(key,ids),hit=correctTuple(key.answer,answer);
 return {proof,hit,ok:proof&&hit};
}
export function renderTask(q,rows){
 return JSON.stringify({q:q.query,e:rows.map(d=>[d.order,d.text])});
}
export function answerIdentity(q,rows,mode){
 return sha(JSON.stringify([spec.schema,mode,q.id,renderTask(q,rows)]));
}
