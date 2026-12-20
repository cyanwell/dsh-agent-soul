import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { performance } from 'node:perf_hooks';
import { setTimeout as delay } from 'node:timers/promises';
import { Worker } from 'node:worker_threads';
import test from 'node:test';
import { AgentLoop } from '../src/agent/loop.mjs';
import { echoHybridSearch } from '../src/db/echo-hybrid-search.mjs';
import { createReflexArcEngine } from '../src/db/echo-reflex.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { openVectorsStore } from '../src/db/vectors-store.mjs';
import { createEchoMemoryKernel } from '../src/memory/echo-kernel.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { SessionStore } from '../src/session/store.mjs';

const query = '木槿项目校对约定';
const source = 'worker-fixture';
const stamp = '2026-12-12T00:00:00.000Z';
const deferred = () => Promise.withResolvers();

function fixture() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'wave0-audit-worker-'));
  const meta = openMetaStore({ path: path.join(dir, 'meta.sqlite') });
  meta.migrate();
  meta.db.prepare('INSERT INTO mo_ledger (t,type,text,by) VALUES (?, ?, ?, ?)')
    .run(stamp, 'fact', '木槿项目的校对约定是逐段复核。', 'fixture');
  return { dir, meta };
}

test('worker 超时取消嵌入后不得再向主线程请求精排', async (t) => {
  const { dir, meta } = fixture();
  const workerFollowup = deferred();
  const embedStarted = deferred();
  const embedding = deferred();
  let expire;
  let worker;
  let requestId;
  const on = Worker.prototype.on;
  t.mock.method(Worker.prototype, 'on', function (event, listener) {
    if (event !== 'message' || worker) return on.call(this, event, listener);
    worker = this;
    return on.call(this, event, (msg) => {
      if (msg.callback === 'embed') requestId = msg.id;
      else if (msg.id === requestId) workerFollowup.resolve(msg.callback || 'complete');
      listener(msg);
    });
  });
  const realSetTimeout = globalThis.setTimeout;
  t.mock.method(globalThis, 'setTimeout', (fn, ms, ...args) => {
    if (ms === 15_000) expire = () => fn(...args);
    return realSetTimeout(fn, ms, ...args);
  });
  try {
    const pending = echoHybridSearch(meta.db, query, {
      // Exercise the explicit embedding callback, independent of text-only routing.
      evidenceRoute:'hybrid',offload: true, echoSourceId: source, preferMetaOnly: true, disableTernary: true,
      embedder: { embedQueries() { embedStarted.resolve(); return embedding.promise; } },
      forceRerank: true, rerankerFn: async (_q, candidates) => candidates.map(() => 1),
    });
    assert.equal(await Promise.race([embedStarted.promise.then(() => 'embedded'), delay(3000, 'no embed', { ref: false })]), 'embedded');
    assert.equal(typeof expire, 'function');
    expire();
    assert.equal((await pending).abstainReason, 'ECHO_QUERY_TIMEOUT');
    const watchdog = new AbortController();
    try {
      const followup = await Promise.race([workerFollowup.promise, delay(2000, 'no follow-up', { signal: watchdog.signal })]);
      assert.notEqual(followup, 'rerank', '取消后不得发出一个主线程永远不会应答的模型回调');
    } finally {
      watchdog.abort();
    }
  } finally {
    embedding.resolve([]);
    if (worker) await worker.terminate();
    meta.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('回合中止在慢嵌入期间也须结束且不得发起 LLM 请求', async () => {
  const { dir, meta } = fixture();
  meta.db.prepare(`INSERT INTO echo_index_sources
    (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,
     summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)
    VALUES (?, ?, 'v4', 'log', 1, 'committed', 1, '{}', 0, 0, 1, ?, 1, ?, ?, 'test')`)
    .run(source, path.join(dir, 'fixture.jsonl').split(path.sep).join('/'), 'a'.repeat(64), stamp, stamp);
  const sessionStore = new SessionStore(dir);
  const { id } = sessionStore.create(dir, null, { id: 'audit-turn-abort' });
  sessionStore.append(id, FRAME.USER, { text: '请回忆木槿项目的校对约定以及我们上次确定的复核顺序。' });
  const embedStarted = deferred();
  const embedding = deferred();
  const kernel = createEchoMemoryKernel({
    resolveMetaPath: () => path.join(dir, 'meta.sqlite'),
    embedder: { embedQueries() { embedStarted.resolve(); return embedding.promise; } },
  });
  const controller = new AbortController();
  let llmCalls = 0;
  const loop = new AgentLoop({
    store: sessionStore, config: { huanqi: { processGuard: false }, persona: { files: [] } }, tools: [],
    llm: { protocol: 'openai', async chatRetry() { llmCalls += 1; return { text: 'fixture reply', toolCalls: [] }; } },
  });
  loop.__echoKernel = kernel;
  const turning = loop.turn(id, () => {}, { signal: controller.signal });
  let settledBeforeEmbedding;
  try {
    assert.equal(await Promise.race([embedStarted.promise.then(() => 'embedded'), delay(3000, 'no embed', { ref: false })]), 'embedded');
    controller.abort();
    settledBeforeEmbedding = await Promise.race([turning.then(() => 'turn ended'), delay(250, 'still awaiting recall')]);
  } finally {
    embedding.resolve([]);
    await turning;
    kernel.close();
    meta.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
  assert.equal(llmCalls, 0);
  assert.equal(settledBeforeEmbedding, 'turn ended');
});

test('事务内 L1 遇分库锁时及时降级并释放 Windows 文件句柄', async (t) => {
  const { dir, meta } = fixture();
  const vectors = openVectorsStore(path.join(dir, 'vectors.sqlite'));
  const engine = createReflexArcEngine({ db: meta.db });
  let recall;
  let elapsed;
  let cleanupError;
  try {
    vectors.db.exec('PRAGMA journal_mode = DELETE');
    const opts = { echoSourceId: source, queryVector: new Float32Array(512), disableTernary: true };
    meta.db.exec('BEGIN DEFERRED');
    vectors.db.exec('BEGIN EXCLUSIVE');
    const started = performance.now();
    const timer = delay(50).then(() => performance.now() - started);
    recall = await engine.reflexL1(query, opts);
    elapsed = await timer;
    assert.ok(vectors.db.isTransaction);
  } finally {
    if (vectors.db.isTransaction) vectors.db.exec('ROLLBACK');
    if (meta.db.isTransaction) meta.db.exec('ROLLBACK');
    engine.dispose();
    vectors.close();
    meta.close();
    try { fs.rmSync(dir, { recursive: true, force: true }); }
    catch (err) { cleanupError = err.code; }
  }
  t.diagnostic(`50 ms 定时器实际耗时 ${elapsed.toFixed(1)} ms，清理结果 ${cleanupError ?? 'ok'}`);
  assert.deepEqual({ timely: elapsed < 200, reason: recall.abstainReason, cleanupError, items: recall.items.length },
    { timely: true, reason: 'ECHO_QUERY_BUSY', cleanupError: undefined, items: 0 });
});

test('冷启动 L0 加载长账本时主线程定时器不应停转', async (t) => {
  const { dir, meta } = fixture();
  const kernel = createEchoMemoryKernel({ resolveMetaPath: () => path.join(dir, 'meta.sqlite') });
  try {
    const ledgerText = '这是一条用于测量冷启动扫描时间的账本事实。'.repeat(10);
    meta.db.prepare(`WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<100000)
      INSERT INTO mo_ledger (t,type,text,by) SELECT ?, 'fact', ?, 'fixture' FROM n`).run(stamp, ledgerText);
    await delay(10);
    const started = performance.now();
    const timer = delay(50).then(() => performance.now() - started);
    const recall = await kernel.recall({ query, stage: 'L0' });
    const elapsed = await timer;
    assert.equal(recall.ok, true);
    t.diagnostic(`10 万条账本记录，50 ms 定时器实际耗时 ${elapsed.toFixed(1)} ms`);
    assert.ok(elapsed < 200, '冷启动读取账本不得占用主线程超过 200 ms');
  } finally {
    kernel.close();
    meta.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
