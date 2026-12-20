import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';
import { Worker } from 'node:worker_threads';
import { framesToDialogWithMeta, repairToolMessageProtocol } from '../src/agent/context-manager.mjs';
import { echoHybridSearch } from '../src/db/echo-hybrid-search.mjs';
import { buildSearchText, openMetaStore, registerEchoVectorModel } from '../src/db/index.mjs';
import { setTernaryKernelEndpointForTest } from '../src/db/echo-ternary-client.mjs';
import { loadWindowMatrix, setWindowObserverVersion } from '../src/db/echo-vector-cache.mjs';
import { putWindowVectors } from '../src/db/echo-windows.mjs';
import { openVectorsStore } from '../src/db/vectors-store.mjs';
import { createEchoMemoryKernel } from '../src/memory/echo-kernel.mjs';
import { FRAME } from '../src/session/frame.mjs';

const query = 'PHOTON_FIXTURE 校对约定';
const sourceId = 'reaudit-fixture';
const stamp = '2026-12-12T00:00:00.000Z';
const sha = (data) => createHash('sha256').update(data).digest('hex');
function vector(axis = 0) {
  const values = new Float32Array(512);
  values[axis] = 1;
  return values;
}

function fixture(t, { split = false } = {}) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'wave0-reaudit-'));
  const file = path.join(dir, 'meta.sqlite');
  const main = openMetaStore({ path: file });
  const splitStore = split ? openVectorsStore(path.join(dir, 'vectors.sqlite')) : null;
  main.migrate();
  const db = main.db;
  t.after(() => {
    splitStore?.close();
    main.close();
    fs.rmSync(dir, { recursive: true, force: true });
  });
  db.prepare(`INSERT INTO echo_index_sources
    (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,
     summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)
    VALUES (?, ?, 'v4', 'log', 1, 'committed', 2, '{}', 2, 0, 2, ?, 100, ?, ?, 'fixture')`)
    .run(sourceId, path.join(dir, 'fixture.jsonl').split(path.sep).join('/'), sha(sourceId), stamp, stamp);
  const rows = ['逐段复核', '逐句比对'].map((suffix, i) => {
    const text = query + '是' + suffix + '后再记录。';
    const hash = sha(text);
    const row = db.prepare(`INSERT INTO echo_words
      (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)
      VALUES (?,?,?,?,'reaudit-fixture','fixture',?,1,'fixture.jsonl','assistant','message',?,0,?,?,'dialogue')`)
      .run(sourceId, i, i + 1, stamp, i + 1, text.length, text, hash);
    db.prepare('INSERT INTO echo_words_fts (rowid,search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?,?)')
      .run(row.lastInsertRowid, buildSearchText(text).searchText, text, sourceId, i, sourceId, i + 1);
    return { wordOrd: i, windowOrd: 0, charStart: 0, charEnd: text.length, text, sourceContentHash: hash, vector: vector(i) };
  });
  const route = split ? { vectorDb: splitStore.db } : { preferMetaOnly: true };
  const { modelKey } = registerEchoVectorModel(db, {
    modelId: 'fixture-model', revision: 'fixture', modelSha256: sha('fixture model'), dimension: 512,
    maxSeqLength: 512, tokenizerSpec: '{}', preprocessSpec: '{"granularity":"sentence-window"}',
    poolingSpec: '{}', normalize: true,
  }, route);
  assert.equal(putWindowVectors(db, sourceId, modelKey, 512, rows, route).written, 2);
  return { db, file, splitStore, modelKey, rows };
}

const assistant = (turnId, text) => ({ type: FRAME.ASSISTANT, turnId, text });
const call = (turnId, callId) => ({ type: FRAME.TOOL_CALL, turnId, callId, name: 'read_file', args: {} });
const result = (turnId, callId, content, batchSize) => ({ type: FRAME.TOOL_RESULT, turnId, callId, content, batchSize });
function project(frames, turnThinkingMap) {
  return repairToolMessageProtocol(framesToDialogWithMeta(frames, { turnThinkingMap }).messages);
}

test('P1-1 向量分库在入口探测后被锁住时完整召回弃权，普通嵌入失败仍可走词面', async (t) => {
  const { file, splitStore } = fixture(t, { split: true });
  splitStore.db.exec('PRAGMA journal_mode = DELETE');
  let mode = 'lock';
  let embeddings = 0;
  const kernel = createEchoMemoryKernel({
    resolveMetaPath: () => file,
    embedder: {
      dimension: 512,
      embedQueries() {
        embeddings += 1;
        if (mode === 'lock') splitStore.db.exec('BEGIN EXCLUSIVE');
        if (mode === 'model_error') throw Object.assign(new Error('fixture model unavailable'), { code: 'FIXTURE_MODEL_UNAVAILABLE' });
        return [{ vector: vector() }];
      },
    },
  });
  const warnings = t.mock.method(console, 'warn', () => {});
  try {
    const locked = await kernel.recall({query,evidenceRoute:'hybrid'});
    assert.equal(embeddings, 1, '入口探测已成功，锁在嵌入之后才出现');
    assert.equal(splitStore.db.isTransaction, true);
    assert.equal(locked.abstainReason, 'ECHO_QUERY_BUSY');
    assert.deepEqual(locked.results, []);
    assert.equal(warnings.mock.calls.filter(({ arguments: args }) => String(args[0]).includes('ECHO_QUERY_BUSY')).length, 1);
    splitStore.db.exec('ROLLBACK');
    mode = 'model_error';
    const fallback = await kernel.recall({query,evidenceRoute:'hybrid'});
    assert.equal(fallback.abstainReason, null);
    assert.ok(fallback.results.length > 0);
    assert.equal(fallback.channels.vector.reason, 'FIXTURE_MODEL_UNAVAILABLE');
  } finally {
    if (splitStore.db.isTransaction) splitStore.db.exec('ROLLBACK');
    kernel.close();
  }
});

test('P1-2 声明的并行批已收齐调用后封口，缺结果也不能吞掉下一批正文和推理', () => {
  const thinking = new Map([['a1', { reasoningContent: '第一步思考' }], ['b1', { reasoningContent: '第二步思考' }]]);
  const messages = project([
    assistant('t', '第一步'), call('t', 'a1'), call('t', 'a2'),
    result('t', 'a1', '已读第一份', 2),
    assistant('t', '第二步'), call('t', 'b1'), call('t', 'b2'),
    result('t', 'b1', '已读第三份', 2), result('t', 'b2', '已读第四份', 2),
  ], thinking);
  assert.deepEqual(messages.filter((m) => m.tool_calls).map((m) => [
    m.content, m.__thinking?.reasoningContent, m.tool_calls.map((c) => c.id),
  ]), [['第一步', '第一步思考', ['a1', 'a2']], ['第二步', '第二步思考', ['b1', 'b2']]]);
  assert.deepEqual(messages.filter((m) => m.role === 'tool').map((m) => m.content),
    ['已读第一份', '[tool result unavailable]', '已读第三份', '已读第四份']);
});

test('P1-3 无用户帧分隔的旧历史按 turnId 隔离重复调用 ID', () => {
  const messages = project([
    assistant('t1', '旧回合'), call('t1', 'reused'),
    assistant('t2', '新回合'), call('t2', 'reused'),
    result('t2', 'reused', '新回合真实输出', 1),
  ]);
  assert.deepEqual(messages.map((m) => m.content),
    ['旧回合', '[tool result unavailable]', '新回合', '新回合真实输出']);
  const orphan = project([assistant('t1', '旧回合'), call('t1', 'reused'), result('t2', 'reused', '孤儿输出', 1)]);
  assert.deepEqual(orphan.map((m) => m.content), ['旧回合', '[tool result unavailable]']);
});

test('P1-4 取消无确认时退役旧线程，健康的同线程请求仍能完成', async (t) => {
  const { db, modelKey } = fixture(t);
  const modelA = Promise.withResolvers();
  const modelB = Promise.withResolvers();
  const startedA = Promise.withResolvers();
  const startedB = Promise.withResolvers();
  const abort = new AbortController();
  const shared = { evidenceRoute:'hybrid', offload: true, modelKey, echoSourceId: sourceId, preferMetaOnly: true, disableTernary: true };
  const sent = [];
  const post = Worker.prototype.postMessage;
  t.mock.method(Worker.prototype, 'postMessage', function (msg, ...args) {
    if (msg.query) sent.push({ query: msg.query, worker: this, id: msg.id });
    if (msg.cancel && msg.cancel === sent.find((r) => r.query.endsWith('甲'))?.id) return;
    return post.call(this, msg, ...args);
  });
  let fireWatchdog;
  const setTimer = globalThis.setTimeout;
  t.mock.method(globalThis, 'setTimeout', (fn, ms, ...args) => {
    const timer = setTimer(fn, ms, ...args);
    if (ms === 1000) fireWatchdog = () => { clearTimeout(timer); fn(...args); };
    return timer;
  });
  const a = echoHybridSearch(db, query + '甲', {
    ...shared, signal: abort.signal,
    embedder: { dimension: 512, embedQueries() { startedA.resolve(); return modelA.promise; } },
  });
  const b = echoHybridSearch(db, query + '乙', {
    ...shared, embedder: { dimension: 512, embedQueries() { startedB.resolve(); return modelB.promise; } },
  });
  try {
    const ready = Promise.all([startedA.promise, startedB.promise]).then(() => true);
    assert.equal(await Promise.race([ready, delay(3000, false, { ref: false })]), true);
    assert.equal(sent[0].worker, sent[1].worker);
    const exited = new Promise((resolve) => sent[0].worker.once('exit', resolve));
    abort.abort();
    assert.equal((await a).abstainReason, 'ECHO_QUERY_ABORTED');
    assert.equal(typeof fireWatchdog, 'function');
    fireWatchdog();
    const fresh = await echoHybridSearch(db, query + '丙', { ...shared, queryVector: vector() });
    assert.notEqual(sent[2].worker, sent[0].worker, '退役线程不再接收新请求');
    assert.equal(fresh.channels.vector.available, true);
    modelB.resolve([{ vector: vector() }]);
    const sibling = await b;
    assert.equal(sibling.channels.vector.available, true);
    assert.notEqual(await Promise.race([exited, delay(3000, 'not retired', { ref: false })]), 'not retired');
  } finally {
    abort.abort();
    modelA.resolve([]);
    modelB.resolve([{ vector: vector() }]);
    await Promise.allSettled([a, b]);
    if (sent[0]) await sent[0].worker.terminate();
  }
});

test('P1-5 主线程发现的 Rust 端点由工作线程实际使用', async (t) => {
  const { db, modelKey, rows } = fixture(t);
  const requests = [];
  const server = http.createServer((req, res) => {
    requests.push(req.url);
    req.resume();
    req.on('end', () => {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ ok: true, ready: true, results: [
        { wordOrd: 1, windowOrd: 0, charStart: 0, charEnd: rows[1].charEnd, score: 1 },
      ] }));
    });
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  setTernaryKernelEndpointForTest({ host: '127.0.0.1', port: server.address().port });
  try {
    const answer = await echoHybridSearch(db, query, {
      queryVector: vector(), modelKey, echoSourceId: sourceId, offload: true, preferMetaOnly: true, enableHopfield: false,
    });
    assert.deepEqual(requests, ['/kernel/echo/ternary/search']);
    assert.deepEqual(answer.results.filter((r) => r.vectorScore > 0).map((r) => r.ptr), ['log:reaudit-fixture#seq=2']);
  } finally {
    setTernaryKernelEndpointForTest(null);
    server.closeAllConnections();
    await new Promise((resolve) => server.close(resolve));
  }
});

test('P1-5 工作线程复用未变版本，原位 BLOB 改写和跨连接删除仍立即生效', async (t) => {
  const { db, file, modelKey } = fixture(t);
  const postedVersions = [];
  const post = Worker.prototype.postMessage;
  t.mock.method(Worker.prototype, 'postMessage', function (msg, ...args) {
    if (msg.query === query) postedVersions.push(msg.windowVersion);
    return post.call(this, msg, ...args);
  });
  // Prove that reconnecting with the same observed version takes the actual
  // non-hashing branch, independently of elapsed time and timer scheduling.
  const first = openMetaStore({ path: file, mode: 'readonly' });
  const second = openMetaStore({ path: file, mode: 'readonly' });
  try {
    setWindowObserverVersion(first.db, 'unchanged-connection-version');
    const matrix = loadWindowMatrix(first.db, sourceId, modelKey);
    setWindowObserverVersion(second.db, 'unchanged-connection-version');
    const prepare = second.db.prepare.bind(second.db);
    const verify = t.mock.method(second.db, 'prepare', (sql) => {
      assert.ok(!sql.includes('echo_window_blob_sha256('), '稳定版本不得重新哈希旧矩阵');
      return prepare(sql);
    });
    assert.equal(loadWindowMatrix(second.db, sourceId, modelKey), matrix);
    verify.mock.restore();
  } finally { second.close(); first.close(); }

  let changeDuringEmbedding;
  const kernel = createEchoMemoryKernel({
    resolveMetaPath: () => file,
    embedder: { dimension: 512, embedQueries: async () => {
      const change = changeDuringEmbedding;
      changeDuringEmbedding = null;
      change?.();
      return [{ vector: vector() }];
    } },
  });
  try {
    const best = async () => {
      const r = await kernel.recall({query,evidenceRoute:'hybrid'});
      assert.equal(r.abstainReason, null);
      return r.results.filter((entry) => entry.vectorScore > 0.99).map((entry) => entry.ptr);
    };
    assert.deepEqual(await best(), ['log:reaudit-fixture#seq=1']);
    assert.deepEqual(await best(), ['log:reaudit-fixture#seq=1']);
    assert.equal(typeof postedVersions[0], 'string');
    assert.equal(postedVersions[1], postedVersions[0]);
    for (const ord of [0, 1]) {
      db.prepare('UPDATE echo_word_windows SET vector_blob=? WHERE echo_source_id=? AND model_key=? AND word_ord=?')
        .run(Buffer.from(vector(1 - ord).buffer), sourceId, modelKey, ord);
    }
    assert.deepEqual(await best(), ['log:reaudit-fixture#seq=2']);
    assert.notEqual(postedVersions[2], postedVersions[1]);
    assert.equal(db.prepare('DELETE FROM echo_word_windows WHERE echo_source_id=? AND model_key=? AND word_ord=1')
      .run(sourceId, modelKey).changes, 1);
    assert.deepEqual(await best(), []);
    assert.notEqual(postedVersions[3], postedVersions[2]);
    const beforeRace = postedVersions.length;
    changeDuringEmbedding = () => {
      db.prepare('UPDATE echo_word_windows SET vector_blob=? WHERE echo_source_id=? AND model_key=? AND word_ord=0')
        .run(Buffer.from(vector(0).buffer), sourceId, modelKey);
    };
    assert.deepEqual(await best(), ['log:reaudit-fixture#seq=1']);
    assert.equal(postedVersions[beforeRace], postedVersions[3], '读取开始时版本未变');
    assert.equal(postedVersions[beforeRace + 1], null, '检测到中途写入后，不借用旧版本重试');
  } finally { kernel.close(); }
});

test('Hopfield 复扫阶段遇 SQLITE_BUSY 时须透传并降级为 ECHO_QUERY_BUSY', async (t) => {
  const { db, modelKey } = fixture(t);
  let rescanArmed = false;
  let injectedBusy = false;
  const rawPrepare = db.prepare.bind(db);
  const proxyDb = new Proxy(db, {
    get(target, prop, receiver) {
      if (prop === 'isTransaction') return true;
      if (prop === 'prepare') {
        return (sql) => {
          const stmt = rawPrepare(sql);
          if (typeof sql === 'string' && sql.includes('echo_word_windows') && sql.includes('word_ord = ?')) {
            return new Proxy(stmt, {
              get(sTarget, sProp) {
                if (sProp === 'get') {
                  return (...args) => {
                    rescanArmed = true;
                    return sTarget.get(...args);
                  };
                }
                const val = Reflect.get(sTarget, sProp);
                return typeof val === 'function' ? val.bind(sTarget) : val;
              },
            });
          }
          if (rescanArmed && typeof sql === 'string' && (sql.includes('PRAGMA data_version') || sql.includes('echo_word_windows'))) {
            return new Proxy(stmt, {
              get(sTarget, sProp) {
                if (sProp === 'all' || sProp === 'get') {
                  return () => {
                    injectedBusy = true;
                    const err = new Error('database is locked');
                    err.code = 'ERR_SQLITE_ERROR';
                    err.errcode = 5;
                    err.errstr = 'database is locked';
                    throw err;
                  };
                }
                const val = Reflect.get(sTarget, sProp);
                return typeof val === 'function' ? val.bind(sTarget) : val;
              },
            });
          }
          return stmt;
        };
      }
      const val = Reflect.get(target, prop, receiver);
      return typeof val === 'function' ? val.bind(target) : val;
    },
  });
  const qVec = new Float32Array(512);
  qVec[0] = 0.62;
  qVec[2] = Math.sqrt(1 - 0.62 * 0.62);
  const res = await echoHybridSearch(proxyDb, '这个架构背后关联什么设计思路', {
    modelKey,
    preferMetaOnly: true,
    disableTernary: true,
    enableHopfield: true,
    embedder: {
      dimension: 512,
      modelId: 'fixture-model',
      async embedQueries() { return [{ vector: qVec }]; },
    },
  });
  assert.equal(rescanArmed, true, '必须真实进入 Hopfield 复扫阶段: ' + JSON.stringify(res.channels));
  assert.equal(injectedBusy, true, '必须在 Hopfield 复扫阶段真实注入 SQLITE_BUSY');
  assert.equal(res.abstainReason, 'ECHO_QUERY_BUSY');
  assert.deepEqual(res.items, []);
});

test('最终协议修复时同 ID 两步且前步缺占位符，后步真实结果归属后步', () => {
  const messages = [
    { role: 'user', content: '执行两步读取' },
    {
      role: 'assistant',
      content: '第一步',
      tool_calls: [{ id: 'dup_call', type: 'function', function: { name: 'read_file', arguments: '{"p":"a"}' } }],
    },
    {
      role: 'assistant',
      content: '第二步',
      tool_calls: [{ id: 'dup_call', type: 'function', function: { name: 'read_file', arguments: '{"p":"b"}' } }],
    },
    { role: 'tool', tool_call_id: 'dup_call', content: 'step2 real output' },
  ];
  const repaired = repairToolMessageProtocol(messages);
  assert.equal(repaired.length, 5);
  assert.equal(repaired[1].content, '第一步');
  assert.equal(repaired[2].role, 'tool');
  assert.equal(repaired[2].tool_call_id, 'dup_call');
  assert.equal(repaired[2].content, '[tool result unavailable]');
  assert.equal(repaired[3].content, '第二步');
  assert.equal(repaired[4].role, 'tool');
  assert.equal(repaired[4].tool_call_id, 'dup_call');
  assert.equal(repaired[4].content, 'step2 real output');
});
