import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
const root=process.cwd(), dir=path.join(root,'test');
const limited={
 'rust-kernel-integration.test.mjs':'Requires the locally built agent-soul-kernel executable, which the Node test job does not build',
 'v330-echo-ternary-kernel.test.mjs':'Requires the locally built Rust kernel binary and target platform integration',
 'v15-echo-graph-hmm.test.mjs':'Requires the locally provisioned ONNX embedding model, which is not distributed in clean clones',
 'v262-echo-reranker-hardware.test.mjs':'Requires local ONNX model files and hardware specific runtime support',
 'v311-echo-qwen3-embedder.test.mjs':'Requires the locally provisioned Qwen3 ONNX model',
 'v320-echo-audit-hardening.test.mjs':'Requires local ONNX model artifacts',
 'v4-w0-reflex-nonblocking.test.mjs':'Requires local ONNX model artifacts',
};
if(process.platform!=='win32'){
 for(const f of ['pr45-hardened-backend.test.mjs','v4-w6-git-worktrees-ownership.test.mjs','v4-w7-harnesses-control.test.mjs','v4-w7-pairing-coordination.test.mjs']) limited[f]='Requires Windows platform semantics unavailable on this runner';
}

const files=fs.readdirSync(dir).filter(f=>f.endsWith('.test.mjs')).sort();
const timeout=Number(process.env.TEST_GATE_TIMEOUT_MS||120000), results=[];
const requireAll = process.argv.includes('--require-all');
if (!files.length) throw new Error('No test files found');
if (!Number.isSafeInteger(timeout) || timeout <= 0) throw new Error('Invalid TEST_GATE_TIMEOUT_MS');
if (requireAll && process.env.AGENT_SOUL_PUBLIC_CHECKOUT === '1') {
 throw new Error('A full release verification requires the external benchmark corpus');
}
if (fs.existsSync(path.join(root,'bin',process.platform==='win32'?'agent-soul-kernel.exe':'agent-soul-kernel'))) {
 delete limited['rust-kernel-integration.test.mjs'];
 delete limited['v330-echo-ternary-kernel.test.mjs'];
}
for (const file of files) {
 const start = Date.now();
 const child=spawnSync(process.execPath,['--test','--test-reporter=tap',path.join(dir,file)],{
   cwd:root, encoding:'utf8', timeout, windowsHide:true, maxBuffer:16*1024*1024,
 });
 const status=child.error?.code==='ETIMEDOUT'?'timeout':child.status===0?'pass':'fail';
 const output=[child.stdout,child.stderr,child.error?.message].filter(Boolean).join('\n');
 const skipped=output.split(/\r?\n/).filter(line=>/# SKIP/i.test(line) && /frozen.*corpus|external desktop fixture unavailable/i.test(line));
 const counts={};
 for(const m of (child.stdout||'').matchAll(/^# (tests|pass|fail|cancelled|skipped|todo) (\d+)\s*$/gm))
   counts[m[1]]=Number(m[2]);
 // Exit code alone can be zero even if every case was skipped without
 // an explanation. A strict candidate needs an actual, complete TAP footer.
 const complete=counts.tests>0 && counts.tests===counts.pass &&
   counts.fail===0 && counts.cancelled===0 && counts.skipped===0 && counts.todo===0;
 const elapsedMs=Date.now()-start;
 results.push({file,status,category:limited[file]?'environment-limited':'core',reason:limited[file]||null,
   exitCode:child.status,externalSkips:skipped.length,elapsedMs,counts,complete,output:output.slice(-5000)});
 if(process.env.TEST_GATE_PROGRESS==='1'){
   console.error(JSON.stringify({n:results.length,file,status,elapsedMs,counts,complete}));
 }
 if (skipped.length) console.error('[external fixtures]',file,skipped.length,'cases not run',skipped.map(line=>line.split(/# SKIP/i).at(-1).trim()));
}
const summary={schema:'agent-soul-test-gate/1',total:files.length,core:results.filter(x=>x.category==='core').length,environmentLimited:results.filter(x=>x.category==='environment-limited').length,passed:results.filter(x=>x.status==='pass').length,failed:results.filter(x=>x.status==='fail').length,timeouts:results.filter(x=>x.status==='timeout').length,results};
summary.incomplete=results.filter(row=>!row.complete).length;
summary.counts=Object.fromEntries(['tests','pass','fail','cancelled','skipped','todo'].map(key=>[
 key,results.reduce((total,row)=>total+(row.counts[key]||0),0)]));
console.log(JSON.stringify(summary));
console.log('\nTest gate summary\n'+results.map(x=>`${x.status.padEnd(7)} ${x.category.padEnd(19)} ${x.file}${x.reason?' — '+x.reason:''}`).join('\n'));
if (results.some(x=>(requireAll || x.category==='core') && x.status!=='pass') ||
    (requireAll && results.some(x=>!x.complete || x.externalSkips))) process.exitCode=1;
