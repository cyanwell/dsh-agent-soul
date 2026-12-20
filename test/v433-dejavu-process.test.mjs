import assert from 'node:assert/strict';
import test from 'node:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { setTimeout as pause } from 'node:timers/promises';
import { createDejaVuEngine, QUERY_PREFIX } from '../plugins/dejavu/lib/engine.mjs';
import { createLocalInference } from '../plugins/dejavu/lib/embedding-process.mjs';
import { VEC_DIM } from '../plugins/dejavu/lib/store.mjs';

function modelFixture(t) {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'as-bge-embed-test-'));
  t.after(() => fs.rmSync(folder, { recursive:true, force:true, maxRetries:5, retryDelay:100 }));
  const packageDir = path.join(folder, 'node_modules', '@huggingface', 'transformers');
  fs.mkdirSync(packageDir,{recursive:true});
  fs.writeFileSync(path.join(packageDir,'index.js'), `
    const fs = require('node:fs');
    const path = require('node:path');
    exports.env = {};
    exports.pipeline = async (task, model, opts) => {
      if (task !== 'feature-extraction' || opts.dtype !== 'q8' || !opts.local_files_only ||
          exports.env.allowRemoteModels !== false) throw Error('wrong model options');
      if (opts.device === 'fail') throw Error('simulated unsupported device');
      fs.appendFileSync(path.join(model,'loads.txt'),String(process.pid)+'\\n');
      return async (texts, pooling) => {
        if (!pooling.normalize || pooling.pooling !== 'cls') throw Error('invalid pooling');
        if (texts[0] === 'bad-shape') return {data:new Float32Array(423)};
        const data=new Float32Array(texts.length*${VEC_DIM});
        texts.forEach((text,i)=>{
          data[i*${VEC_DIM}] = text.length;
          data[i*${VEC_DIM}+1] = text.codePointAt(0);
        });
        return {data};
      };
    };
  `);
  return folder;
}

test('DejaVu automatic warmup skips empty stores. Inference owns one reusable process and releases it',async t=>{
  const dir=modelFixture(t);
  const loads=path.join(dir,'loads.txt');
  const engine=createDejaVuEngine({modelDir:dir,dbPath:path.join(dir,'unused.db')});
  try {
    const info=await engine.warm({ifUseful:true});
    assert.equal(info.skipped,'no-active-cards');
    assert.equal(engine.status().ready,false);
    assert.equal(fs.existsSync(loads),false);
    const [query,answers]=await Promise.all([
      engine.embedCls(['海岸'],true),
      engine.embedCls(Array.from({length:35},(_,i)=>'a'.repeat(i+1)),false),
    ]);
    assert.equal(query[0].length,VEC_DIM);
    assert.equal(query[0][0],QUERY_PREFIX.length+2);
    assert.equal(query[0][1],QUERY_PREFIX.codePointAt(0));
    assert.deepEqual(answers.map(v=>v[0]),Array.from({length:35},(_,i)=>i+1));
    const ids=fs.readFileSync(loads,'utf8').trim().split(/\r?\n/);
    assert.equal(ids.length,1);
    assert.notEqual(ids[0],String(process.pid));
    assert.equal(engine.status().ready,true);
  } finally {
    engine.close();
  }
  assert.equal(engine.status().ready,false);
  await assert.rejects(engine.embedCls(['new']),/closed/);
});

test('DejaVu error, restart, cancellation, fallback and idle cleanup stay local',async t=>{
  const dir=modelFixture(t);
  const infer = createLocalInference({modelDir:dir,device:'fail',idleMs:50});
  try {
    await assert.rejects(infer.embed(['bad-shape']),/dimensions/);
    assert.equal(infer.backend(),null);
    const vec=await infer.embed(['abc']);
    assert.equal(vec.length,VEC_DIM);
    assert.equal(infer.backend(),'cpu(fallback)');
    await pause(120);
    assert.equal(infer.backend(),null);
    const last=infer.embed(['cancel']);
    infer.close();
    await assert.rejects(last,/closed/);
    await assert.rejects(infer.embed(Array(33).fill('too many')),/batch/);
  } finally {
    infer.close();
  }
});
