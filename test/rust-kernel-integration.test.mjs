import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { fileURLToPath } from 'node:url';

import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { createKernelClient, findKernelBinary } from '../src/native/kernel-client.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

test('findKernelBinary finds agent-soul-kernel.exe when built and createKernelClient serves fast overview/search/diagnose', async (t) => {
  const bin = findKernelBinary({ root: REPO_ROOT });
  if (!bin) {
    t.skip('agent-soul-kernel.exe not built yet');
    return;
  }
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-rust-kernel-'));
  const kernel = createKernelClient({ binPath: bin, dataDir: dir });
  try {
    const store = new SessionStore(dir);
    const h = store.create(dir, 'test');
    store.append(h.id, FRAME.USER, { text: '你好 反重力 RUST 内核 测试关键词' });
    for (let i = 0; i < 4; i++) {
      store.append(h.id, FRAME.TOOL_CALL, { callId: 'c' + i, name: 'read_file', args: { p: 'x' }, meta: { seq: 10 + i } });
      store.append(h.id, FRAME.TOOL_RESULT, { callId: 'c' + i, name: 'read_file', content: 'Error: ENOENT not found', meta: { seq: 11 + i } });
    }
    store.append(h.id, FRAME.ASSISTANT, { text: '好的。', meta: { seq: 20 } });
    store.buildIndex();
    store.saveIndexCache();

    const started = await kernel.start(5000);
    assert.equal(started, true);
    assert.equal(kernel.isReady(), true);

    const hl = await kernel.health();
    assert.equal(hl.ok, true);
    assert.equal(hl.engine, 'rust');

    const ov = await kernel.overview(true);
    assert.equal(ov.ok, true);
    assert.equal(ov.sessions, 1);
    assert.ok(ov.indexRows >= 1);

    const sr = await kernel.search({ q: '反重力', limit: 10 });
    assert.equal(sr.ok, true);
    assert.ok(sr.hits.length >= 1);
    assert.match(sr.hits[0].text, /反重力/);

    // Incremental pushRow should be immediately searchable without cache rewrite
    kernel.pushRow(h.id, { seq: 99, t: Date.now(), type: 'user', text: '增量推送词 ZetaKernel' });
    const sr2 = await kernel.search({ q: 'ZetaKernel', limit: 10 });
    assert.equal(sr2.hits.length, 1);

    const dg = await kernel.diagnose({ session: h.id, cached: false });
    assert.equal(dg.ok, true);
    assert.ok(dg.total >= 1);
    assert.equal(dg.items[0].kind, 'spin');

    const rc = await kernel.recent(h.id, 3);
    assert.equal(rc.ok, true);
    assert.equal(rc.frames.length, 3);
  } finally {
    await kernel.stop();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
