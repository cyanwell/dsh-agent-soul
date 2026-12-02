import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { resourceView, dirSize } from '../src/web/resources.mjs';
import { vectorCacheCapMB } from '../src/db/echo-vector-cache.mjs';

test('dirSize counts bytes, stops at the file cap and says so', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-res-'));
  try {
    for (let i = 0; i < 5; i++) fs.writeFileSync(path.join(dir, 'f' + i), 'x'.repeat(100));
    const all = dirSize(dir);
    assert.equal(all.files, 5);
    assert.equal(all.bytes, 500);
    assert.equal(all.truncated, false);
    const cut = dirSize(dir, 2);
    assert.equal(cut.files, 2);
    assert.equal(cut.truncated, true);
    assert.equal(dirSize(path.join(dir, 'nope')).exists, false);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('resourceView reports sizes only (no contents) and the vector cache cap', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-res-'));
  const prev = process.env.AGENT_SOUL_ECHO_VECTOR_CACHE_MAX_MB;
  try {
    fs.mkdirSync(path.join(dir, 'sessions', 's1'), { recursive: true });
    fs.writeFileSync(path.join(dir, 'sessions', 's1', 'frames.jsonl'), '{"text":"secret words"}\n');
    process.env.AGENT_SOUL_ECHO_VECTOR_CACHE_MAX_MB = '256';
    assert.equal(vectorCacheCapMB(), 256);
    const v = resourceView({ config: { dataDir: dir }, dbPath: path.join(dir, 'meta.sqlite') });
    assert.equal(v.ok, true);
    assert.equal(v.vectorCache.capMB, 256);
    assert.equal(v.disk.metaDb.mb, null, 'missing db reported as null, not 0');
    assert.equal(v.disk.sessions.files, 1);
    assert.ok(!JSON.stringify(v).includes('secret words'));
    process.env.AGENT_SOUL_ECHO_VECTOR_CACHE_MAX_MB = 'abc';
    assert.equal(vectorCacheCapMB(), 0, 'garbage means no cap (previous behaviour)');
  } finally {
    if (prev === undefined) delete process.env.AGENT_SOUL_ECHO_VECTOR_CACHE_MAX_MB; else process.env.AGENT_SOUL_ECHO_VECTOR_CACHE_MAX_MB = prev;
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
