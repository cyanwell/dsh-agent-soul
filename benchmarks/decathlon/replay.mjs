// No provider, global user configuration, model calls or answer key.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import assert from 'node:assert/strict';
import {island,story,fingerprint} from './island.mjs';

const here=path.dirname(fileURLToPath(import.meta.url));
const read=p=>fs.readFileSync(path.join(here,p),'utf8').replaceAll('\r','');
export const recordHash='4f1ae5148a18c9406fafad16212e509ac5133abedd170baece5e6e282fc00361';
export const paperHash='563330292c0f0f26a9a54cf9ec3ed6d7239f4981bbc785f8ac455aee8c2cd860';
export function checkSeals(){
 const saved=read('records/luna-s1.jsonl');
 assert.equal(fingerprint(saved),recordHash);
 assert.equal(fingerprint(read('records/paper-s1.json')),paperHash);
 const lock=JSON.parse(read('island-lock.json'));
 const drift=Object.entries(lock.files).filter(([f,v])=>{
    const body=read('../../'+f);
    return fingerprint(body)!==v&&fingerprint(body.replaceAll('\n','\r\n'))!==v;
 }).map(([f])=>f);
 const rows=saved.trim().split('\n').map(JSON.parse);
 assert.equal(rows.length,lock.budget.turns);
 for(const [ix,record] of rows.entries()){
    assert.equal(record.turn,ix+1);assert.equal(record.model,lock.model);
    assert.equal(record.night,1+Math.floor(ix/50));
 }
 return {drift,rows};
}
export async function replay(){
 const {drift,rows}=checkSeals();
 const root=fs.mkdtempSync(path.join(os.tmpdir(),'ags-island-'));
 let arm;
 try{
   arm=await island(root);
   const changed=[],sameBase=[],sameExtra=[],samePrompt=[];
   for(const turn of story()){
     const r=rows[turn.turn-1];
     assert.equal(fingerprint(turn.text),r.scene);
     const step=await arm.prepare(turn);
     const {base,extra,digest,recent}=step.info;
     assert.deepEqual(recent,r.recent);
     if(JSON.stringify(base)===JSON.stringify(r.base))sameBase.push(r.turn);
     if(JSON.stringify(extra)===JSON.stringify(r.extra))sameExtra.push(r.turn);
     if(digest===r.digest)samePrompt.push(r.turn);
     else changed.push(r.turn);
     await step.finish(r.text);
   }
   return {drift,turns:rows.length,sameBase:sameBase.length,sameSupplement:sameExtra.length,samePrompt:samePrompt.length,changed};
 }finally{
   try{arm?.close()}finally{fs.rmSync(root,{recursive:true,force:true,maxRetries:4,retryDelay:150})}
 }
}
if(process.argv[1]&&path.resolve(process.argv[1])===fileURLToPath(import.meta.url)){
 globalThis.fetch=async()=>{throw Error('offline replay')};
 const result=await replay();
 console.log(JSON.stringify(result));
 if(result.changed.length||result.sameBase!==result.turns||result.sameSupplement!==result.turns)process.exitCode=1;
}
