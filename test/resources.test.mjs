import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { resourceView, dirSize, dirSizeCached } from '../src/web/resources.mjs';
import * as vectorCache from '../src/db/echo-vector-cache.mjs';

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
    const first = dirSizeCached(dir, { now: 1000 });
    fs.writeFileSync(path.join(dir, 'f9'), 'y');
    assert.equal(dirSizeCached(dir, { now: 2000 }).files, first.files, '60 秒内用缓存');
    assert.equal(dirSizeCached(dir, { now: 1000 + 61000 }).files, 6, '过期后重扫');
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('resourceView: sizes only (no contents), snapshot next to meta.sqlite, home directory hidden', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-res-'));
  try {
    const dataDir = path.join(dir, 'data');
    const lib = path.join(dir, 'library');
    fs.mkdirSync(path.join(dataDir, 'sessions', 's1'), { recursive: true });
    fs.writeFileSync(path.join(dataDir, 'sessions', 's1', 'frames.jsonl'), '{"text":"secret words"}\n');
    fs.mkdirSync(path.join(lib, 'vector-cache'), { recursive: true });
    fs.writeFileSync(path.join(lib, 'vector-cache', 'w.bin'), Buffer.alloc(2048));
    const v = resourceView({ config: { dataDir }, dbPath: path.join(lib, 'meta.sqlite') });
    assert.equal(v.ok, true);
    assert.equal(v.disk.metaDb.mb, null, 'missing db reported as null, not 0');
    assert.equal(v.disk.sessions.files, 1);
    assert.equal(v.disk.vectorSnapshot.files, 1, '快照在 meta.sqlite 同级的 vector-cache/（不是 dataDir 下）');
    assert.ok(!JSON.stringify(v).includes('secret words'));
    const home = os.homedir();
    if (dir.toLowerCase().startsWith(home.toLowerCase())) assert.ok(!JSON.stringify(v).toLowerCase().includes(home.toLowerCase().replace(/\\/g, '\\\\')), '用户目录换成 ~');
    assert.equal('capMB' in v.vectorCache, false);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('the misleading resident-matrix cap is gone', () => {
  assert.equal(typeof vectorCache.vectorCacheCapMB, 'undefined');
  assert.equal(typeof vectorCache.vectorCacheCapInfo, 'undefined');
});
