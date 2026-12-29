// Contestant side. The parent supplies shuffled memory input without labels.
// The isolated SQLite store is populated first. During reconstruction the only
// available material is the ECHO retrieval and pointer-opening facade.
import fs from 'node:fs';
import path from 'node:path';
import assert from 'node:assert/strict';
import {createPaperMemorySandbox,runEchoPaperReconstruct,runWithFsReadMonitor} from '../v4/paper-reconstruct-eval.mjs';
const [scratch,forbidden]=process.argv.slice(2);
assert.ok(process.permission && !process.permission.has('fs.read',forbidden));
assert.ok(path.basename(scratch).startsWith('ags-memory-eval-') && !fs.readdirSync(scratch).length);
let data='';for await(const piece of process.stdin)data+=piece;
const job=JSON.parse(data);
assert.ok(job.chunks.every(c=>Object.keys(c).sort().join(',')==='paperId,paperTitle,text'));
const {armSandbox,evaluator}=createPaperMemorySandbox(job.chunks,{sandboxBaseDir:scratch});
try{
 const integrity=evaluator.inspectIntegrity();
 assert(!integrity.hasChunkOrdLeak&&!integrity.hasChunkIdLeak);
 let blocked=0,violation=0;
 // A synthetic path validates the guard independently of the scored work.
 try{runWithFsReadMonitor(()=>fs.readFileSync('t6_paper_negative_control'),{onAttempt:()=>blocked++})}catch{}
 assert.equal(blocked,1);
 const prediction=runWithFsReadMonitor(
   ()=>runEchoPaperReconstruct(armSandbox,{paperId:job.paperId,paperTitle:job.paperTitle,topK:8}),
   {blockedPatterns:[/.*/u],onAttempt:()=>{violation++;process.stderr.write('Unexpected file access in memory-only phase\n')}});
 assert.equal(violation,0);
 assert.equal(prediction.telemetry.sourceFileReadsAttempted,0);
 process.stdout.write(JSON.stringify({prediction,guard:{permissionDenied:true,negativeControl:blocked,
   readAttempts:violation,wordCount:integrity.wordCount,noOrderFields:true}}));
}finally{evaluator.close({cleanup:true})}
