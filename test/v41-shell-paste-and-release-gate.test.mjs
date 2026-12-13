import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import test from 'node:test';
import assert from 'node:assert/strict';
const root=process.cwd();
test('shell exposes complete image input contract',()=>{
 const s=fs.readFileSync('src/web/shell.html','utf8');
 for(const token of ['id="imgBar"','id="imgFile"','id="btnPickImg"','pendingImages','IMG_MAX = 6','IMG_MAX_BYTES = 4 * 1024 * 1024','function addImageFiles','function renderImgBar','clipboardItems','clipboardFiles','dataTransfer?.files','event.preventDefault()','mimeType, data','pendingImages = [];']) assert.ok(s.includes(token),`missing ${token}`);
});
test('public runner uses bundled local adapter reproducibly',()=>{
 const d=fs.mkdtempSync(path.join(os.tmpdir(),'soul-bench-'));try{
 const dataset=path.join(d,'data.json');fs.writeFileSync(dataset,JSON.stringify([{question:'garden plant',answer:'garden plant grows'}]));
 const r=spawnSync(process.execPath,['tools/bench-public-runner.mjs','--suite=hive-memory-bench',`--dataset=${dataset}`,'--write-tier=local_zero_llm'],{encoding:'utf8'});assert.equal(r.status,0,r.stderr);const report=JSON.parse(r.stdout);assert.equal(report.evaluatedCount,1);assert.equal(report.writeStage.writeLlmCalls,0);
 }finally{fs.rmSync(d,{recursive:true,force:true});}
});
test('test gate enumerates every test file and reports core/environment categories',()=>{
 const s=fs.readFileSync('tools/release/test-gate.mjs','utf8');assert.match(s,/readdirSync\(dir\).*test\.mjs/);assert.match(s,/environment-limited/);assert.match(s,/core/);assert.match(s,/ETIMEDOUT/);
 const files=fs.readdirSync('test').filter(f=>f.endsWith('.test.mjs'));assert.ok(files.length > 0);
});
