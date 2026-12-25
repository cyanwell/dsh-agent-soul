import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import { buildSearchText, openMetaStore, registerEchoVectorModel } from '../src/db/index.mjs';
import { echoHybridSearch } from '../src/db/echo-hybrid-search.mjs';
import { createReflexArcEngine } from '../src/db/echo-reflex.mjs';
import { emptyEchoRecall, queryHybridInWorker } from '../src/db/echo-query-worker.mjs';
import { loadWindowMatrix, clearVectorCache } from '../src/db/echo-vector-cache.mjs';
import { beginWindowRebuild, putWindowVectors } from '../src/db/echo-windows.mjs';
import { handleEchoQueryHttp } from '../src/web/echo-query-http.mjs';
import { handleCognitiveHttp } from '../src/cognitive/cognitive-http.mjs';
import { needsAuth } from '../src/web/auth.mjs';
import { auditMetaSqliteBloat, parseAuditArgs } from '../tools/audit-meta-sqlite-bloat.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const sha256 = (v) => createHash('sha256').update(v).digest('hex');

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function unitVec(dim, idx = 0) {
  const v = new Float32Array(dim);
  v[idx % dim] = 1;
  return v;
}

function makeMockRes() {
  return {
    statusCode: 0,
    headers: {},
    body: '',
    writableEnded: false,
    headersSent: false,
    writeHead(code, headers) {
      this.statusCode = code;
      this.headers = headers || {};
      this.headersSent = true;
    },
    end(chunk) {
      if (chunk !== undefined) this.body += Buffer.isBuffer(chunk) ? chunk.toString('utf8') : String(chunk);
      this.writableEnded = true;
    },
  };
}

function makeReq(method, urlStr, { headers = {}, remoteAddress = '127.0.0.1' } = {}) {
  const req = new EventEmitter();
  req.method = method;
  req.url = urlStr;
  req.headers = headers;
  req.socket = { remoteAddress };
  return req;
}

function seedEchoDb(dbPath, { sourceId = 'src-v462', words = [], withLedger = true, dim = 8, modelId = 'Qwen/Qwen3-Embedding-0.6B' } = {}) {
  const store = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: true });
  const db = store.db;
  const stamp = '2026-12-25T00:00:00.000Z';
  const hash = sha256(sourceId);

  db.prepare(`INSERT INTO echo_index_sources
    (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,
     summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)
    VALUES (?, ?, 'v4', 'v4log', 1, 'committed', ?, '{}', ?, 0, ?, ?, 1024, ?, ?, 'test')
  `).run(sourceId, 'D:/synthetic/' + sourceId, words.length, words.length, words.length, hash, stamp, stamp);

  const insWord = db.prepare(`INSERT INTO echo_words
    (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)
    VALUES (?,?,?,?,?,?,?,?,?,?,?,?,0,?,?,?)`);
  const insFts = db.prepare('INSERT INTO echo_words_fts (rowid,search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?,?)');

  words.forEach((w, i) => {
    const text = w.text;
    const info = insWord.run(
      sourceId, i, i + 1, stamp, w.session || 'sess-v462', 'ws-test', i + 1, i + 1,
      sourceId + '.jsonl', w.role || 'user', w.kind || 'message', text.length, text, sha256(text), w.contentClass || 'dialogue',
    );
    insFts.run(info.lastInsertRowid, buildSearchText(text).searchText, text, sourceId, i, w.session || 'sess-v462', i + 1);
  });

  if (withLedger) {
    db.prepare("INSERT INTO mo_ledger (t,type,text,by,actor_session,ref) VALUES (?, 'lead', ?, 'test', 'sess-lead', 'v4log:sess-v462#seq=1')")
      .run(stamp, '第 1 代 ECHO_PERF_TOKEN 性能稳定基线记录');
    db.prepare("INSERT INTO mo_ledger (t,type,text,by,actor_session,ref) VALUES (?, 'fact', ?, 'test', 'sess-lead', 'v4log:sess-v462#seq=1')")
      .run(stamp, 'ECHO_PERF_TOKEN 禁止盲目丢弃已完成的混合检索结果。');
  }

  const { modelKey } = registerEchoVectorModel(db, {
    modelId,
    revision: 'fixture-rev',
    modelSha256: sha256(modelId),
    dimension: dim,
    maxSeqLength: 512,
    tokenizerSpec: '{}',
    preprocessSpec: JSON.stringify({ granularity: 'sentence-window' }),
    poolingSpec: '{}',
    normalize: true,
  });

  return { store, db, modelKey, sourceId };
}

// ---------------------------------------------------------------------------
// Task 1: Real ftsMs / ledgerMs / cragMs / vectorMs + concurrent-write guard
// ---------------------------------------------------------------------------

test('Task 1A: echoHybridSearch emits real ftsMs/ledgerMs/cragMs/vectorMs stageTimings', async (t) => {
  const dir = makeTmpDir('v462-timings-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const { store, db } = seedEchoDb(dbPath, {
    words: [
      { text: 'ECHO_PERF_TOKEN 在并发 echo-live 写入时不应该触发假超时。' },
      { text: '普通闲聊消息，用于验证 FTS 与账本检索耗时统计。' },
    ],
  });
  t.after(() => {
    store.close();
    fs.rmSync(dir, { recursive: true, force: true });
  });

  const res = await echoHybridSearch(db, 'ECHO_PERF_TOKEN', { enableVector: false, limit: 5 });
  assert.equal(res.ok, true);
  assert.ok(res.stageTimings && typeof res.stageTimings === 'object', 'stageTimings must be returned');
  assert.equal(typeof res.stageTimings.ftsMs, 'number');
  assert.equal(typeof res.stageTimings.ledgerMs, 'number');
  assert.equal(typeof res.stageTimings.cragMs, 'number');
  assert.equal(typeof res.stageTimings.vectorMs, 'number');
  assert.equal(typeof res.stageTimings.totalMs, 'number');
  assert.ok(res.stageTimings.ftsMs > 0, `expected real ftsMs > 0, got ${res.stageTimings.ftsMs}`);
  assert.ok(res.stageTimings.ledgerMs > 0, `expected real ledgerMs > 0, got ${res.stageTimings.ledgerMs}`);
  assert.ok(res.stageTimings.totalMs >= res.stageTimings.ftsMs, 'totalMs must cover ftsMs');
  assert.equal(res.channels.fts.ms, res.stageTimings.ftsMs);
  assert.equal(res.channels.ledger.ms, res.stageTimings.ledgerMs);
  assert.equal(res.stageTimings.timedOut, false);
  assert.equal(res.stageTimings.workerFallback, false);
});

test('Task 1B: echo-reflex preserves real ftsMs/ledgerMs on L1 timeout and deep L2 recall', async (t) => {
  const dir = makeTmpDir('v462-reflex-timings-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const { store, db } = seedEchoDb(dbPath, {
    words: [
      { text: 'ECHO_PERF_TOKEN 需要在 L1 超时路径中保留已完成阶段的真实耗时。' },
    ],
  });
  const engine = createReflexArcEngine({ db });
  t.after(() => {
    engine.dispose();
    store.close();
    fs.rmSync(dir, { recursive: true, force: true });
  });

  // L1 timeout: slow vectorSearchFn after FTS & ledger have already finished synchronously!
  const l1Res = await engine.reflexL1('ECHO_PERF_TOKEN 慢向量测试', {
    budgetMs: 80,
    evidenceRoute: 'hybrid',
    vectorSearchFn: async () => {
      await delay(500, null, { ref: false });
      return [];
    },
  });
  assert.equal(l1Res.timedOut, true);
  assert.equal(l1Res.abstainReason, 'ECHO_L1_TIMEOUT');
  assert.ok(l1Res.stageTimings.ftsMs > 0, `timeout stageTimings.ftsMs must NOT be zeroed out, got ${l1Res.stageTimings.ftsMs}`);
  assert.ok(l1Res.stageTimings.ledgerMs > 0, `timeout stageTimings.ledgerMs must NOT be zeroed out, got ${l1Res.stageTimings.ledgerMs}`);

  // L2 deep recall propagates stageTimings into evokeMemory
  const deepRes = await engine.evokeMemory('ECHO_PERF_TOKEN', { mode: 'deep', enableVector: false });
  assert.equal(deepRes.ok, true);
  assert.equal(deepRes.levelUsed, 'L2');
  assert.ok(deepRes.l2.stageTimings.ftsMs > 0, 'deepRecallL2 must expose real ftsMs');
  assert.ok(deepRes.stageTimings.ftsMs > 0, 'evokeMemory(mode=deep) must expose real ftsMs');
  assert.ok(deepRes.stageTimings.ledgerMs > 0, 'evokeMemory(mode=deep) must expose real ledgerMs');
  assert.equal(typeof deepRes.stageTimings.cragMs, 'number');
});

test('Task 1C: emptyEchoRecall carries stageTimings when supplied; queryHybridInWorker keeps valid completed results on concurrent write', async (t) => {
  const degraded = emptyEchoRecall('ECHO_QUERY_TIMEOUT', {
    ftsMs: 12.5,
    ledgerMs: 3.1,
    vectorMs: 80,
    cragMs: 0,
    totalMs: 100,
    workerFallback: true,
    timedOut: true,
  });
  assert.equal(degraded.abstainReason, 'ECHO_QUERY_TIMEOUT');
  assert.equal(degraded.stageTimings.ftsMs, 12.5);
  assert.equal(degraded.stageTimings.ledgerMs, 3.1);
  assert.equal(degraded.stageTimings.timedOut, true);

  const plain = emptyEchoRecall('ECHO_QUERY_ABORTED');
  assert.equal('stageTimings' in plain, false, 'omitted stageTimings should keep original minimal shape');

  // Test queryHybridInWorker with a real file-backed DB and retryOnConcurrentWrite:false + concurrent write
  const dir = makeTmpDir('v462-worker-race-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const { store, sourceId, modelKey } = seedEchoDb(dbPath, {
    words: [{ text: 'ECHO_PERF_TOKEN worker 并发写不丢弃有效结果测试。' }],
  });
  putWindowVectors(store.db, sourceId, modelKey, 8, [{
    wordOrd: 0,
    windowOrd: 0,
    charStart: 0,
    charEnd: 20,
    text: 'ECHO_PERF_TOKEN work',
    sourceContentHash: sha256('ECHO_PERF_TOKEN worker 并发写不丢弃有效结果测试。'),
    vector: unitVec(8, 0),
  }]);
  const ro = openMetaStore({ path: dbPath, mode: 'readonly' });
  t.after(() => {
    ro.close();
    store.close();
    fs.rmSync(dir, { recursive: true, force: true });
  });

  const stageEvents = [];
  const res = await queryHybridInWorker(ro.db, 'ECHO_PERF_TOKEN', {
    enableVector: false,
    timeoutMs: 5000,
    retryOnConcurrentWrite: false,
    onStageTimings: (ev) => stageEvents.push(ev),
  }, null);
  assert.equal(res.ok, true);
  assert.ok(res.stageTimings.ftsMs > 0, `worker must preserve real ftsMs, got ${JSON.stringify(res.stageTimings)}`);
  assert.ok(res.stageTimings.ledgerMs > 0, `worker must preserve real ledgerMs, got ${JSON.stringify(res.stageTimings)}`);
  assert.equal(typeof res.stageTimings.cragMs, 'number');
  assert.equal(res.stageTimings.timedOut, false);
  assert.ok(stageEvents.length >= 1, 'worker must emit incremental stageTimings progress events');
});

// ---------------------------------------------------------------------------
// Task 2: Graceful ECHO_WINDOW_STALE handling under concurrent writes
// ---------------------------------------------------------------------------

test('Task 2: loadWindowMatrix survives concurrent writes without throwing ECHO_WINDOW_STALE, yet still fails closed on rebuild', async (t) => {
  const dir = makeTmpDir('v462-winstale-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const { store, sourceId, modelKey } = seedEchoDb(dbPath, {
    words: [
      { text: '第一个句窗向量样本用于验证并发写入容错。' },
      { text: '第二个句窗向量样本用于验证活跃分片召回不崩溃。' },
    ],
  });
  putWindowVectors(store.db, sourceId, modelKey, 8, [
    {
      wordOrd: 0,
      windowOrd: 0,
      charStart: 0,
      charEnd: 19,
      text: '第一个句窗向量样本用于验证并发写入容错',
      sourceContentHash: sha256('第一个句窗向量样本用于验证并发写入容错。'),
      vector: unitVec(8, 0),
    },
  ]);

  const ro = openMetaStore({ path: dbPath, mode: 'readonly' });
  t.after(() => {
    clearVectorCache();
    ro.close();
    store.close();
    fs.rmSync(dir, { recursive: true, force: true });
  });

  // 1. Warm valid cache entry
  const mat1 = loadWindowMatrix(ro.db, sourceId, modelKey);
  assert.equal(mat1.n, 1);

  // 2. Simulate continuous concurrent non-destructive writes bumping data_version during validation
  //    Hook PRAGMA data_version to simulate a concurrent echo-live writer committing mid-read.
  const origPrepare = ro.db.prepare.bind(ro.db);
  let dv = 100;
  let injectedBumps = 0;
  ro.db.prepare = (sql) => {
    const stmt = origPrepare(sql);
    if (String(sql).trim().toUpperCase() === 'PRAGMA DATA_VERSION') {
      return {
        get: () => {
          injectedBumps += 1;
          dv += 1;
          return { data_version: dv };
        },
      };
    }
    return stmt;
  };
  try {
    const matAfterRace = loadWindowMatrix(ro.db, sourceId, modelKey);
    assert.ok(injectedBumps > 2, 'test must simulate multiple concurrent data_version bumps');
    assert.equal(matAfterRace.n, 1, 'must fall back to last-good validated matrix instead of throwing ECHO_WINDOW_STALE');
  } finally {
    ro.db.prepare = origPrepare;
  }

  // 3. Fail-closed invariant MUST remain intact when rebuilding=1
  beginWindowRebuild(store.db, sourceId, modelKey);
  assert.throws(
    () => loadWindowMatrix(ro.db, sourceId, modelKey),
    (err) => err && err.code === 'ECHO_WINDOW_STALE',
    'rebuilding=1 must still fail closed with ECHO_WINDOW_STALE',
  );
});

// ---------------------------------------------------------------------------
// Task 3: Inner-handler auth P2 + needsAuth coverage
// ---------------------------------------------------------------------------

test('Task 3A: handleEchoQueryHttp enforces auth on kernel/status, darwin/status, and hmm/state', async () => {
  const routes = ['/api/echo/kernel/status', '/api/echo/darwin/status', '/api/echo/hmm/state'];
  const fakeKernel = {
    getObservabilitySnapshot: () => ({ ok: true, version: 'echo-kernel/3.0' }),
    getDarwinSnapshot: () => ({ ok: true, generation: 1, history: [] }),
  };

  for (const route of routes) {
    // No verifier -> 401 fail-closed
    const rNoVerifier = makeMockRes();
    await handleEchoQueryHttp(makeReq('GET', route), rNoVerifier, { echoKernel: fakeKernel });
    assert.equal(rNoVerifier.statusCode, 401, `${route} without auth verifier must return 401`);
    assert.equal(JSON.parse(rNoVerifier.body).code, 'AUTH_VERIFIER_REQUIRED');

    // Failing verifier -> 401 AUTH_REQUIRED
    const rBad = makeMockRes();
    await handleEchoQueryHttp(makeReq('GET', route), rBad, {
      echoKernel: fakeKernel,
      auth: { ok: () => false },
    });
    assert.equal(rBad.statusCode, 401, `${route} with invalid token must return 401`);
    assert.equal(JSON.parse(rBad.body).code, 'AUTH_REQUIRED');

    // Valid auth.ok -> 200
    const rOk = makeMockRes();
    await handleEchoQueryHttp(makeReq('GET', route), rOk, {
      echoKernel: fakeKernel,
      auth: { ok: (req) => req.headers['x-soul-token'] === 'good-tok' },
    });
    const reqGood = makeReq('GET', route, { headers: { 'x-soul-token': 'good-tok' } });
    const rGood = makeMockRes();
    await handleEchoQueryHttp(reqGood, rGood, {
      echoKernel: fakeKernel,
      auth: { ok: (req) => req.headers['x-soul-token'] === 'good-tok' },
    });
    assert.equal(rGood.statusCode, 200, `${route} with valid token must return 200`);
    assert.equal(rOk.statusCode, 401);

    // Valid auth.check compatibility -> 200
    const rCheck = makeMockRes();
    await handleEchoQueryHttp(makeReq('GET', route), rCheck, {
      echoKernel: fakeKernel,
      auth: { check: () => true },
    });
    assert.equal(rCheck.statusCode, 200, `${route} must remain compatible with auth.check`);
  }
});

test('Task 3B: handleCognitiveHttp enforces fail-closed auth on /api/cognitive/overview', async () => {
  const cognitiveHub = {
    overview: async () => ({ ok: true, hmm: { state: 'idle' } }),
  };
  const url = new URL('http://127.0.0.1/api/cognitive/overview');

  // No verifier -> 401 fail-closed
  const rNoVerifier = makeMockRes();
  await handleCognitiveHttp(makeReq('GET', '/api/cognitive/overview'), rNoVerifier, url, { cognitiveHub });
  assert.equal(rNoVerifier.statusCode, 401);
  assert.equal(JSON.parse(rNoVerifier.body).code, 'AUTH_VERIFIER_REQUIRED');

  // Bad token -> 401 AUTH_REQUIRED
  const rBad = makeMockRes();
  await handleCognitiveHttp(makeReq('GET', '/api/cognitive/overview'), rBad, url, {
    cognitiveHub,
    auth: { ok: () => false },
  });
  assert.equal(rBad.statusCode, 401);
  assert.equal(JSON.parse(rBad.body).code, 'AUTH_REQUIRED');

  // Good token -> 200
  const rGood = makeMockRes();
  await handleCognitiveHttp(
    makeReq('GET', '/api/cognitive/overview', { headers: { 'x-soul-token': 'cog-tok' } }),
    rGood,
    url,
    { cognitiveHub, auth: { ok: (req) => req.headers['x-soul-token'] === 'cog-tok' } },
  );
  assert.equal(rGood.statusCode, 200);
  assert.equal(JSON.parse(rGood.body).ok, true);
});

test('Task 3C: needsAuth guards /api/model/*, /api/echo/* status GETs, and /api/cognitive/overview', () => {
  for (const p of [
    '/api/model',
    '/api/model/global',
    '/api/model/follow-host',
    '/api/model/status',
    '/api/echo/kernel/status',
    '/api/echo/darwin/status',
    '/api/echo/hmm/state',
    '/api/echo/v31/overview',
    '/api/echo/embedder/status',
    '/api/echo/last-turn-receipt',
    '/api/echo/topic-card',
    '/api/echo/vault/status',
    '/api/echo/vault/history',
    '/api/echo/vault/proposals',
    '/api/echo/isotropy/status',
    '/api/cognitive/overview',
  ]) {
    assert.equal(needsAuth(p, 'GET'), true, `GET ${p} must require auth`);
  }
  assert.equal(needsAuth('/api/model/global', 'POST'), true);
  assert.equal(needsAuth('/api/health', 'GET'), false);
  assert.equal(needsAuth('/api/vitals', 'GET'), false);
  assert.equal(needsAuth('/api/questions', 'GET'), false);
});

// ---------------------------------------------------------------------------
// Task 4: Read-only 3FS-prep bloat inspector (tools/audit-meta-sqlite-bloat.mjs)
// ---------------------------------------------------------------------------

test('Task 4: audit-meta-sqlite-bloat reports freelist, legacy vs active model bloat, and NEVER mutates meta.sqlite', (t) => {
  const dir = makeTmpDir('v462-bloat-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const { store, sourceId, modelKey: activeKey } = seedEchoDb(dbPath, {
    words: [
      { text: '活跃模型 qwen3-0.6b 测试句一' },
      { text: '活跃模型 qwen3-0.6b 测试句二' },
    ],
    dim: 16,
    modelId: 'Qwen/Qwen3-Embedding-0.6B',
  });
  const { modelKey: legacyKey } = registerEchoVectorModel(store.db, {
    modelId: 'BAAI/bge-small-zh-v1.5',
    revision: 'legacy-rev',
    modelSha256: sha256('legacy-bge'),
    dimension: 8,
    maxSeqLength: 512,
    tokenizerSpec: '{}',
    preprocessSpec: JSON.stringify({ granularity: 'sentence-window' }),
    poolingSpec: '{}',
    normalize: true,
  });

  // Seed 2 active qwen3-0.6b windows + 4 legacy bge windows
  putWindowVectors(store.db, sourceId, activeKey, 16, [0, 1].map((i) => ({
    wordOrd: i,
    windowOrd: 0,
    charStart: 0,
    charEnd: 10,
    text: 'qwen window',
    sourceContentHash: sha256(i === 0 ? '活跃模型 qwen3-0.6b 测试句一' : '活跃模型 qwen3-0.6b 测试句二'),
    vector: unitVec(16, i),
  })));
  putWindowVectors(store.db, sourceId, legacyKey, 8, [0, 1].flatMap((i) => [0, 1].map((j) => ({
    wordOrd: i,
    windowOrd: j,
    charStart: 0,
    charEnd: 8,
    text: 'bge win',
    sourceContentHash: sha256(i === 0 ? '活跃模型 qwen3-0.6b 测试句一' : '活跃模型 qwen3-0.6b 测试句二'),
    vector: unitVec(8, i + j),
  }))));

  // Create real freelist pages by inserting and deleting a large temp table
  store.db.exec('CREATE TABLE _tmp_bloat (x BLOB);');
  const bigBlob = Buffer.alloc(64 * 1024, 0xab);
  for (let i = 0; i < 6; i += 1) store.db.prepare('INSERT INTO _tmp_bloat (x) VALUES (?)').run(bigBlob);
  store.db.exec('DROP TABLE _tmp_bloat;');
  store.db.exec('PRAGMA wal_checkpoint(TRUNCATE);');
  store.close();

  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));

  const beforeHash = sha256(fs.readFileSync(dbPath));
  const report = auditMetaSqliteBloat({ dbPath });
  const afterHash = sha256(fs.readFileSync(dbPath));

  assert.equal(afterHash, beforeHash, 'read-only audit MUST NOT alter meta.sqlite bytes');
  assert.equal(report.ok, true);
  assert.equal(report.dryRun, true);
  assert.equal(report.readOnly, true);
  assert.equal(report.usedDbstatScan, false);
  assert.ok(report.sqlite.freelistCount > 0, `expected freelist_count > 0, got ${report.sqlite.freelistCount}`);
  assert.equal(report.tableRowCounts.echo_word_windows, 6);
  assert.equal(report.tableRowCounts.echo_words, 2);
  assert.equal(report.summary.activeModelCount, 1);
  assert.equal(report.summary.legacyModelCount, 1);
  assert.equal(report.summary.activeWindowRows, 2);
  assert.equal(report.summary.legacyWindowRows, 4);
  assert.ok(report.reclaimablePlan.estimatedTotalReclaimable.bytes > 0);
  assert.equal(report.reclaimablePlan.executed, false);

  // CLI smoke check + forbidden mutation flag rejection
  const script = path.join(REPO_ROOT, 'tools', 'audit-meta-sqlite-bloat.mjs');
  const okCli = spawnSync(process.execPath, [script, '--db', dbPath, '--dry-run', '--json'], { encoding: 'utf8' });
  assert.equal(okCli.status, 0, okCli.stderr);
  const cliJson = JSON.parse(okCli.stdout);
  assert.equal(cliJson.summary.legacyWindowRows, 4);
  assert.equal(sha256(fs.readFileSync(dbPath)), beforeHash, 'CLI --dry-run must leave meta.sqlite byte-identical');

  for (const flag of ['--vacuum', '--prune', '--delete', '--write', '--no-dry-run']) {
    assert.ok(parseAuditArgs([flag]).error, `${flag} must be rejected`);
    const badCli = spawnSync(process.execPath, [script, '--db', dbPath, flag], { encoding: 'utf8' });
    assert.equal(badCli.status, 2, `${flag} must exit 2`);
  }
});
