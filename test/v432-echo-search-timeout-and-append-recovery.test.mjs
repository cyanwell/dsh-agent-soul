import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { EventEmitter } from 'node:events';

import { openMetaStore } from '../src/db/index.mjs';
import { searchEcho } from '../src/db/echo.mjs';
import {
  echoIndexInfo,
  analyzeEchoIntegrity,
  getEchoIndexInfoMetrics,
  resetEchoIndexInfoMetrics,
  clearEchoIndexInfoCache,
} from '../src/db/echo-integrity.mjs';
import {
  queryFtsInWorker,
  disposeFtsWorkerPool,
  FTS_DEFAULT_TIMEOUT_MS,
  FTS_MAX_TIMEOUT_MS,
} from '../src/db/echo-query-worker.mjs';
import {
  handleEchoQueryHttp,
  resolveFtsSearchTimeoutMs,
  ECHO_FTS_DEFAULT_TIMEOUT_MS,
  ECHO_FTS_MAX_TIMEOUT_MS,
  ECHO_FTS_MIN_TIMEOUT_MS,
} from '../src/web/echo-query-http.mjs';
import { TOOLS } from '../src/adapters/mcp-tools.mjs';
import { buildSearchText } from '../src/db/search.mjs';
import { runV4EchoSync } from '../tools/echo-v4-sync.mjs';
import { createEchoLive, receiptFileOf } from '../src/organs/echo-live.mjs';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function sha256(text) {
  return createHash('sha256').update(String(text)).digest('hex');
}

function seedSyntheticEchoDb(dbPath, { wordCount = 5000, summaryCount = 20, sourceId = 'echo-synthetic-large' } = {}) {
  const store = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: true });
  const db = store.db;
  const now = '2026-12-18T10:00:00.000Z';
  const sha = sha256('gen-1-' + sourceId);

  db.exec('BEGIN IMMEDIATE');
  try {
    db.prepare(
      'INSERT INTO echo_index_sources (echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json, words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer) ' +
      'VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)'
    ).run(
      sourceId, 'D:/synthetic/large', 'echo-index/1', 'log', 1, 'committed',
      wordCount, JSON.stringify({ seq: wordCount }),
      wordCount, summaryCount, summaryCount * 2, sha, 1024, now, now, 'test-fixture',
    );
    db.prepare(
      'INSERT INTO echo_source_builds (echo_source_id, generation, source_sha256, source_bytes, words_count, summaries_count, src_seq_count, cursor_seq, cursor_json, built_at, imported_at, importer) ' +
      'VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)'
    ).run(
      sourceId, 1, sha, 1024, wordCount, summaryCount, summaryCount * 2,
      wordCount, JSON.stringify({ seq: wordCount }), now, now, 'test-fixture',
    );

    const insWord = db.prepare(
      'INSERT INTO echo_words (echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class) ' +
      'VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)'
    );
    const insWordFts = db.prepare(
      'INSERT INTO echo_words_fts (search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?)'
    );

    for (let i = 0; i < wordCount; i++) {
      const text = i % 500 === 0
        ? `核心检索锚点 read_image 分段压缩 记录编号 ${i}`
        : `常规对话内容测试消息 序号 ${i} 属于合成语料样本`;
      const st = buildSearchText(text).searchText;
      insWord.run(sourceId, i, i + 1, now, 'sess-large', 'ws-large', i + 1, i + 1, null, 'user', 'human', text.length, 0, text, sha256(text), 'dialogue');
      insWordFts.run(st, text, sourceId, i, 'sess-large', i + 1);
    }

    const insSummary = db.prepare(
      'INSERT INTO echo_summaries (echo_source_id, cmp_id, ord, src_line, t, session, ws, log, shadowed_tokens, shadowed_chars, provider, model, status, summary, full_json, src_seq_count, content_hash) ' +
      'VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)'
    );
    const insSummaryFts = db.prepare(
      'INSERT INTO echo_summaries_fts (search_text, raw_text, echo_source_id, cmp_id) VALUES (?, ?, ?, ?)'
    );
    const insSeq = db.prepare(
      'INSERT INTO echo_summary_src_seqs (echo_source_id, cmp_id, ord, seq) VALUES (?, ?, ?, ?)'
    );

    for (let j = 0; j < summaryCount; j++) {
      const cmpId = `cmp-large-${j}`;
      const summary = j % 5 === 0
        ? `摘要包含 read_image 分段压缩 关键结论 ${j}`
        : `常规阶段总结摘要 ${j}`;
      const st = buildSearchText(summary).searchText;
      insSummary.run(sourceId, cmpId, j, j + 1, now, 'sess-large', 'ws-large', null, 100, 300, 'test', 'test', 'active', summary, '{}', 2, sha256(summary));
      insSummaryFts.run(st, summary, sourceId, cmpId);
      insSeq.run(sourceId, cmpId, 0, j * 2 + 1);
      insSeq.run(sourceId, cmpId, 1, j * 2 + 2);
    }
    db.exec('COMMIT');
  } catch (e) {
    try { db.exec('ROLLBACK'); } catch {}
    store.close();
    throw e;
  }
  return store;
}

function makeMockRes() {
  const res = {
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
  return res;
}

function writeV4Session(sessionsRoot, sid, frames) {
  const dir = path.join(sessionsRoot, sid);
  fs.mkdirSync(dir, { recursive: true });
  const file = path.join(dir, 'frames.jsonl');
  const lines = [
    JSON.stringify({ type: 'session', seq: 0, t: Date.parse('2026-12-18T08:00:00.000Z') }),
    ...frames.map((f) => JSON.stringify(f)),
  ];
  fs.writeFileSync(file, lines.join('\n') + '\n', 'utf8');
  return file;
}

test('1. searchEcho(surface="both") invokes alignment check only ONCE and reuses it across words & summaries', () => {
  const dir = makeTmpDir('v432-align-once-');
  const dbPath = path.join(dir, 'meta.sqlite');
  let store;
  try {
    store = seedSyntheticEchoDb(dbPath, { wordCount: 600, summaryCount: 10 });
    clearEchoIndexInfoCache(store.db);
    resetEchoIndexInfoMetrics();

    const res = searchEcho(store.db, { terms: '分段压缩', surface: 'both', limit: 5 });
    const metrics = getEchoIndexInfoMetrics();

    assert.equal(res.ok, true);
    assert.equal(res.surface, 'both');
    assert.ok(res.words.results.length > 0, 'words surface should return hits');
    assert.ok(res.summaries.results.length > 0, 'summaries surface should return hits');
    assert.equal(metrics.calls, 1, `surface="both" must invoke echoIndexInfo exactly ONCE (got ${metrics.calls})`);
    assert.equal(metrics.fastPathHits, 1, 'healthy DB should use fast _docsize alignment path on first check');
    assert.equal(metrics.exactScans, 0, 'healthy DB should not run full FTS5 GROUP BY scan');
  } finally {
    try { store?.close(); } catch {}
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('2. Fast alignment cache stays < 50ms on large synthetic DB and invalidates properly on generation/data_version/FTS mutation', () => {
  const dir = makeTmpDir('v432-fast-cache-');
  const dbPath = path.join(dir, 'meta.sqlite');
  let reader;
  let writer;
  try {
    reader = seedSyntheticEchoDb(dbPath, { wordCount: 6000, summaryCount: 30 });
    clearEchoIndexInfoCache(reader.db);
    resetEchoIndexInfoMetrics();

    // 2a. First call (cold WeakMap, fast _docsize path) must be < 50ms
    const t0 = performance.now();
    const info1 = echoIndexInfo(reader.db);
    const firstMs = performance.now() - t0;
    assert.equal(info1.aligned, true);
    assert.equal(info1.words, 6000);
    assert.equal(info1.summaries, 30);
    assert.ok(firstMs < 50, `fast alignment check on 6000-word DB took ${firstMs.toFixed(1)}ms (expected < 50ms)`);

    // 2b. Second hot call hits WeakMap cache
    const t1 = performance.now();
    const info2 = echoIndexInfo(reader.db);
    const cachedMs = performance.now() - t1;
    assert.equal(info2.aligned, true);
    assert.ok(cachedMs < 20, `cached alignment check took ${cachedMs.toFixed(1)}ms`);
    const mAfterHit = getEchoIndexInfoMetrics();
    assert.equal(mAfterHit.cacheHits, 1, 'second call on unchanged db must hit WeakMap cache');

    // 2c. Cross-connection generation bump (data_version + generation change) invalidates cache
    writer = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: false });
    writer.db.prepare('UPDATE echo_index_sources SET generation = generation + 1').run();
    const info3 = echoIndexInfo(reader.db);
    assert.equal(info3.aligned, true);
    const mAfterCross = getEchoIndexInfoMetrics();
    assert.equal(mAfterCross.cacheHits, 1, 'cross-connection generation bump must invalidate cache');
    assert.equal(mAfterCross.fastPathHits, 2, 're-validated via fast path after invalidation');

    // 2d. Orphan FTS row (C6): _docsize differs from echo_words sum -> falls back to exact GROUP BY, keeps aligned=true, analyzeEchoIntegrity catches orphan
    writer.db.prepare(
      "INSERT INTO echo_words_fts (search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES ('ghost', 'ghost', 'echo-ghost-orphan', 0, 'sess-ghost', 1)"
    ).run();
    const infoOrphan = echoIndexInfo(reader.db);
    assert.equal(infoOrphan.aligned, true, 'orphan FTS row must not falsely fail per-source aligned');
    assert.equal(getEchoIndexInfoMetrics().exactScans, 1, 'docsize mismatch from orphan must trigger exact GROUP BY fallback');
    const deepAudit = analyzeEchoIntegrity(reader.db);
    assert.equal(deepAudit.aligned, true);
    assert.equal(deepAudit.ok, false);
    assert.equal(deepAudit.orphanFts.words, 1);

    // Clean orphan, then test real missing FTS row -> must immediately invalidate & throw ECHO_INDEX_STALE
    writer.db.prepare("DELETE FROM echo_words_fts WHERE echo_source_id = 'echo-ghost-orphan'").run();
    assert.equal(echoIndexInfo(reader.db).aligned, true);

    // Same-connection delete of an FTS row (total_changes + _docsize change)
    reader.db.prepare('DELETE FROM echo_words_fts WHERE word_ord = 0').run();
    const infoStale = echoIndexInfo(reader.db);
    assert.equal(infoStale.aligned, false, 'deleting an FTS row on same connection must invalidate cache and report aligned=false');
    assert.throws(
      () => searchEcho(reader.db, { terms: '分段压缩', surface: 'both', limit: 5 }),
      (err) => err && err.code === 'ECHO_INDEX_STALE',
    );
  } finally {
    try { writer?.close(); } catch {}
    try { reader?.close(); } catch {}
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('3. Default /api/echo/search, worker, and MCP soul_echo_search timeout configs & clamping up to 30s', async () => {
  // 3a. Exported constants & MCP schema bounds
  assert.equal(FTS_DEFAULT_TIMEOUT_MS, 10_000);
  assert.equal(FTS_MAX_TIMEOUT_MS, 30_000);
  assert.equal(ECHO_FTS_DEFAULT_TIMEOUT_MS, 10_000);
  assert.equal(ECHO_FTS_MAX_TIMEOUT_MS, 30_000);
  assert.equal(ECHO_FTS_MIN_TIMEOUT_MS, 50);

  const mcpDef = TOOLS.find((t) => t.name === 'soul_echo_search');
  assert.ok(mcpDef, 'soul_echo_search tool definition must exist');
  assert.match(mcpDef.inputSchema.properties.timeoutMs.description, /10000/);
  assert.match(mcpDef.inputSchema.properties.timeoutMs.description, /30000/);

  // 3b. Query param clamping helper
  assert.equal(resolveFtsSearchTimeoutMs(new URL('http://localhost/api/echo/search?q=test'), {}), 10_000);
  assert.equal(resolveFtsSearchTimeoutMs(new URL('http://localhost/api/echo/search?q=test&timeoutMs=18500'), {}), 18_500);
  assert.equal(resolveFtsSearchTimeoutMs(new URL('http://localhost/api/echo/search?q=test&timeoutMs=999999'), {}), 30_000);
  assert.equal(resolveFtsSearchTimeoutMs(new URL('http://localhost/api/echo/search?q=test&timeoutMs=5'), {}), 50);
  assert.equal(resolveFtsSearchTimeoutMs(new URL('http://localhost/api/echo/search?q=test&timeoutMs=abc'), {}), 10_000);
  assert.equal(resolveFtsSearchTimeoutMs(new URL('http://localhost/api/echo/search?q=test'), { workerTimeoutMs: 15000 }), 15_000);

  // 3c. End-to-end HTTP /api/echo/search passes clamped timeoutMs to worker and succeeds on real synthetic DB
  const dir = makeTmpDir('v432-http-timeout-');
  const dbPath = path.join(dir, 'meta.sqlite');
  let store;
  try {
    store = seedSyntheticEchoDb(dbPath, { wordCount: 3000, summaryCount: 15 });
    store.close();
    store = null;

    const observedTimeouts = [];
    const req1 = new EventEmitter();
    req1.method = 'GET';
    req1.url = '/api/echo/search?q=read_image&limit=5&timeoutMs=45000';
    const res1 = makeMockRes();
    await handleEchoQueryHttp(req1, res1, {
      metaDbPath: dbPath,
      queryFtsInWorker: async (opts) => {
        observedTimeouts.push(opts.timeoutMs);
        return queryFtsInWorker(opts);
      },
    });
    assert.equal(res1.statusCode, 200);
    const body1 = JSON.parse(res1.body);
    assert.equal(body1.ok, true);
    assert.equal(body1.timedOut, false);
    assert.ok(body1.counts.total > 0, 'real FTS worker search must return hits without timing out');
    assert.equal(observedTimeouts[0], 30_000, 'timeoutMs=45000 must be clamped to 30000ms');

    // Default timeout (no timeoutMs param) must be 10000ms
    const req2 = new EventEmitter();
    req2.method = 'GET';
    req2.url = '/api/echo/search?q=%E5%88%86%E6%AE%B5%E5%8E%8B%E7%BC%A9&limit=5';
    const res2 = makeMockRes();
    await handleEchoQueryHttp(req2, res2, {
      metaDbPath: dbPath,
      queryFtsInWorker: async (opts) => {
        observedTimeouts.push(opts.timeoutMs);
        return queryFtsInWorker(opts);
      },
    });
    assert.equal(res2.statusCode, 200);
    const body2 = JSON.parse(res2.body);
    assert.equal(body2.ok, true);
    assert.equal(body2.timedOut, false);
    assert.ok(body2.counts.total > 0);
    assert.equal(observedTimeouts[1], 10_000, 'default HTTP FTS timeout must be 10000ms');
  } finally {
    try { store?.close(); } catch {}
    disposeFtsWorkerPool();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('4. APPEND_COUNT_MISMATCH & session deletion auto-recover cleanly for single source without touching sibling sources', () => {
  const dir = makeTmpDir('v432-append-recover-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const sessionsRoot = path.join(dir, 'sessions');
  fs.mkdirSync(sessionsRoot, { recursive: true });

  const boot = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: true });
  boot.close();

  try {
    // Seed two v4 prefixes: agy- (two sessions) and ab- (sibling source that must remain untouched)
    const keepFrames = [
      { type: 'user', seq: 1, t: Date.parse('2026-12-18T08:01:00Z'), text: 'agy 保留会话第一句' },
      { type: 'assistant', seq: 2, t: Date.parse('2026-12-18T08:01:05Z'), text: 'agy 保留会话第二句' },
      { type: 'user', seq: 3, t: Date.parse('2026-12-18T08:01:10Z'), text: 'agy 保留会话第三句' },
    ];
    const deletedFrames = Array.from({ length: 9 }, (_, i) => ({
      type: i % 2 === 0 ? 'user' : 'assistant',
      seq: i + 1,
      t: Date.parse('2026-12-18T08:02:00Z') + i * 1000,
      text: `即将被删除会话 ce642e39 的第 ${i + 1} 帧`,
    }));
    const abFrames = [
      { type: 'user', seq: 1, t: Date.parse('2026-12-18T08:03:00Z'), text: 'ab 兄弟源第一句 绝不能受影响' },
      { type: 'assistant', seq: 2, t: Date.parse('2026-12-18T08:03:05Z'), text: 'ab 兄弟源第二句 绝不能受影响' },
    ];

    writeV4Session(sessionsRoot, 'agy-keep', keepFrames);
    writeV4Session(sessionsRoot, 'agy-ce642e39', deletedFrames);
    writeV4Session(sessionsRoot, 'ab-sibling', abFrames);

    const rAgy1 = runV4EchoSync({ db: dbPath, sessionsRoot, prefix: 'agy-' });
    const rAb1 = runV4EchoSync({ db: dbPath, sessionsRoot, prefix: 'ab-' });
    assert.equal(rAgy1.ok, true);
    assert.equal(rAgy1.counts.words, 12);
    assert.equal(rAb1.ok, true);
    assert.equal(rAb1.counts.words, 2);

    // 4a. Case A: User deletes session agy-ce642e39 (9 frames) and appends 2 new frames to agy-keep
    fs.rmSync(path.join(sessionsRoot, 'agy-ce642e39'), { recursive: true, force: true });
    keepFrames.push(
      { type: 'user', seq: 4, t: Date.parse('2026-12-18T08:05:00Z'), text: '删会话后的新增第四句' },
      { type: 'assistant', seq: 5, t: Date.parse('2026-12-18T08:05:05Z'), text: '删会话后的新增第五句' },
    );
    writeV4Session(sessionsRoot, 'agy-keep', keepFrames);

    const rAgy2 = runV4EchoSync({ db: dbPath, sessionsRoot, prefix: 'agy-' });
    assert.equal(rAgy2.ok, true, 'deletion recovery must succeed');
    assert.equal(rAgy2.recovered, true);
    assert.equal(rAgy2.mode, 'full-recovery');
    assert.equal(rAgy2.counts.words, 5, 'agy- word count must match remaining 5 frames on disk');
    assert.equal(rAgy2.generation, 2);

    // 4b. Case B: Simulate pre-existing legacy DB corruption where cursor_json.tail.files has fewer words than DB (exact production APPEND_COUNT_MISMATCH trigger!)
    const tamper = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: false });
    try {
      const row = tamper.db.prepare('SELECT cursor_json FROM echo_index_sources WHERE echo_source_id = ?').get(rAgy2.echoSourceId);
      const cur = JSON.parse(row.cursor_json);
      const fileKey = Object.keys(cur.tail.files)[0];
      // Lower cursor declared words by 2 so in-db(5) + delta(1) = 6 != declared(3+1=4) -> triggers APPEND_COUNT_MISMATCH
      cur.tail.files[fileKey].words = 3;
      tamper.db.prepare('UPDATE echo_index_sources SET cursor_json = ? WHERE echo_source_id = ?')
        .run(JSON.stringify(cur), rAgy2.echoSourceId);
    } finally {
      tamper.close();
    }

    keepFrames.push({ type: 'user', seq: 6, t: Date.parse('2026-12-18T08:06:00Z'), text: '触发历史 APPEND_COUNT_MISMATCH 自愈的新增第六句' });
    writeV4Session(sessionsRoot, 'agy-keep', keepFrames);

    const rAgy3 = runV4EchoSync({ db: dbPath, sessionsRoot, prefix: 'agy-' });
    assert.equal(rAgy3.ok, true, 'caught APPEND_COUNT_MISMATCH must auto-recover via full rebuild');
    assert.equal(rAgy3.recovered, true);
    assert.equal(rAgy3.recoveryReason, 'APPEND_COUNT_MISMATCH');
    assert.equal(rAgy3.mode, 'full-recovery');
    assert.equal(rAgy3.counts.words, 6);
    assert.equal(rAgy3.generation, 3);

    // Verify full integrity AND sibling ab- source remained untouched at generation 1 with 2 words
    const verify = openMetaStore({ path: dbPath, mode: 'readonly', migrateOnOpen: false });
    try {
      const audit = analyzeEchoIntegrity(verify.db);
      assert.equal(audit.aligned, true, 'DB must be aligned after recovery');
      assert.equal(audit.ok, true, `DB integrity must be ok after recovery: ${JSON.stringify(audit.problems)}`);
      const abRow = verify.db.prepare('SELECT generation, words_count FROM echo_index_sources WHERE echo_source_id = ?').get(rAb1.echoSourceId);
      assert.equal(Number(abRow.generation), 1, 'sibling ab- source generation must be untouched');
      assert.equal(Number(abRow.words_count), 2, 'sibling ab- source words must be untouched');
    } finally {
      verify.close();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('5. echo-live per-source isolation (bySource) never lets healthy ab- mask errored agy-, and loop-guard blocks infinite recovery spin', async () => {
  const dir = makeTmpDir('v432-live-isolation-');
  const dataDir = path.join(dir, 'data');
  const sourceRoot = path.join(dir, 'dsh-sessions');
  const v4SessionsRoot = path.join(dataDir, 'sessions');
  const dbPath = path.join(dataDir, 'meta.sqlite');
  fs.mkdirSync(sourceRoot, { recursive: true });
  fs.mkdirSync(path.join(v4SessionsRoot, 'agy-s1'), { recursive: true });
  fs.mkdirSync(path.join(v4SessionsRoot, 'ab-s1'), { recursive: true });
  fs.writeFileSync(path.join(v4SessionsRoot, 'agy-s1', 'frames.jsonl'), '{"type":"user","seq":1,"text":"hi"}\n', 'utf8');
  fs.writeFileSync(path.join(v4SessionsRoot, 'ab-s1', 'frames.jsonl'), '{"type":"user","seq":1,"text":"ok"}\n', 'utf8');

  const boot = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: true });
  boot.close();

  const stateFile = path.join(dir, 'mock-state.json');
  const writeState = (st) => fs.writeFileSync(stateFile, JSON.stringify(st), 'utf8');
  writeState({ agyMode: 'fail-always', agyRebuildCalls: 0 });

  // Mock DSH script: always succeeds UNCHANGED
  const mockDshScript = path.join(dir, 'mock-dsh.mjs');
  fs.writeFileSync(mockDshScript, `
import fs from 'node:fs';
const args = process.argv.slice(2);
const rfIdx = args.indexOf('--receipt-file');
const rec = { ok: true, code: 'UNCHANGED', wrote: false, generation: 1, counts: { words: 10, summaries: 0 }, tail: { bytesRead: 0, appended: 0, skippedUnchanged: 1 } };
if (rfIdx >= 0 && args[rfIdx + 1]) fs.writeFileSync(args[rfIdx + 1], JSON.stringify(rec), 'utf8');
console.log(JSON.stringify(rec));
`, 'utf8');

  // Mock v4 script: controls agy- failure/recovery and keeps ab- always healthy
  const mockV4Script = path.join(dir, 'mock-v4.mjs');
  fs.writeFileSync(mockV4Script, `
import fs from 'node:fs';
const args = process.argv.slice(2);
const prefix = args[args.indexOf('--prefix') + 1];
const isFullRebuild = args.includes('--full-rebuild');
const statePath = ${JSON.stringify(stateFile)};
const st = JSON.parse(fs.readFileSync(statePath, 'utf8'));

if (prefix === 'ab-') {
  console.log(JSON.stringify({ ok: true, code: 'IMPORTED', wrote: true, generation: 5, tail: { skippedUnchanged: 0, appended: 1, words: 2, summaries: 0 }, ms: 3 }));
  process.exit(0);
}

if (prefix === 'agy-') {
  if (isFullRebuild) {
    st.agyRebuildCalls = (st.agyRebuildCalls || 0) + 1;
    fs.writeFileSync(statePath, JSON.stringify(st), 'utf8');
  }
  if (st.agyMode === 'fail-always') {
    console.log(JSON.stringify({ ok: false, code: 'APPEND_COUNT_MISMATCH', error: 'in-db 3314+244 != declared 3549', ms: 4 }));
    process.exit(1);
  }
  if (st.agyMode === 'recover-on-rebuild') {
    if (!isFullRebuild) {
      console.log(JSON.stringify({ ok: false, code: 'APPEND_COUNT_MISMATCH', error: 'in-db 3314+244 != declared 3549', ms: 4 }));
      process.exit(1);
    }
    console.log(JSON.stringify({ ok: true, code: 'IMPORTED', wrote: true, generation: 6, mode: 'full-recovery', recovered: true, tail: { skippedUnchanged: 0, appended: 1, words: 12, summaries: 0 }, ms: 5 }));
    process.exit(0);
  }
}
console.log(JSON.stringify({ ok: true, code: 'UNCHANGED', wrote: false, ms: 1 }));
`, 'utf8');

  let now = 1_760_000_000_000;
  const organ = createEchoLive({
    dataDir,
    dbPath,
    sourceRoot,
    scriptPath: mockDshScript,
    v4ScriptPath: mockV4Script,
    v4SessionsRoot,
    v4Prefixes: ['agy-', 'ab-'],
    syncGraph: false,
    enableWalReceipts: false,
    nowFn: () => now,
    appendRecoveryCooldownMs: 60_000,
    appendRecoveryMaxPerSig: 1,
  });

  try {
    // Round 1: agy- fails APPEND_COUNT_MISMATCH (and fails 1 auto-recovery rebuild); ab- succeeds right after!
    const r1 = await organ.runOnce('manual');
    assert.equal(r1.ok, false, 'top-level result MUST be ok=false when agy- failed even though ab- succeeded');
    assert.equal(r1.v4.ok, false, 'v4 summary MUST be ok=false when agy- failed');
    assert.equal(r1.bySource['agy-'].ok, false);
    assert.match(r1.bySource['agy-'].lastError, /3314\+244/);
    assert.equal(r1.bySource['ab-'].ok, true);
    assert.ok(r1.bySource['ab-'].lastSuccessAt, 'healthy ab- must record lastSuccessAt');
    assert.equal(r1.health.ok, false);
    assert.equal(r1.health.failedSources.length, 1);
    assert.equal(r1.health.failedSources[0].source, 'agy-');

    // Disk echo-live.json and organ.view() must NOT mask the agy- failure!
    const diskRec1 = JSON.parse(fs.readFileSync(receiptFileOf(dataDir), 'utf8'));
    assert.equal(diskRec1.ok, false, 'echo-live.json top-level ok must be false');
    assert.equal(diskRec1.bySource['agy-'].ok, false);
    assert.equal(diskRec1.bySource['ab-'].ok, true);
    assert.equal(organ.view().ok, false);
    assert.equal(organ.view().bySource['agy-'].ok, false);

    // Exactly 1 rebuild attempted on Round 1
    assert.equal(JSON.parse(fs.readFileSync(stateFile, 'utf8')).agyRebuildCalls, 1);

    // Round 2 (within cooldown window, same dir signature): loop-guard MUST block another --full-rebuild spin!
    now += 10_000;
    const r2 = await organ.runOnce('manual');
    assert.equal(r2.ok, false);
    assert.equal(r2.v4.failedSources[0].recoveryBlocked, 'loop-guard');
    assert.equal(JSON.parse(fs.readFileSync(stateFile, 'utf8')).agyRebuildCalls, 1, 'loop-guard must prevent repeated rebuild spin');

    // Round 3 (after cooldown expires, agy- can now recover on --full-rebuild)
    now += 70_000;
    writeState({ agyMode: 'recover-on-rebuild', agyRebuildCalls: 1 });
    const r3 = await organ.runOnce('manual');
    assert.equal(r3.ok, true, 'after agy- self-heals, top-level ok must become true');
    assert.equal(r3.v4.ok, true);
    assert.equal(r3.bySource['agy-'].ok, true);
    assert.equal(r3.bySource['agy-'].lastError, null);
    assert.ok(r3.bySource['agy-'].recoveredAt, 'recoveredAt must be recorded for recovered agy- source');
    assert.equal(r3.bySource['ab-'].ok, true);
    assert.equal(r3.health.ok, true);
    assert.equal(organ.view().ok, true);

    const diskRec3 = JSON.parse(fs.readFileSync(receiptFileOf(dataDir), 'utf8'));
    assert.equal(diskRec3.ok, true);
    assert.ok(diskRec3.bySource['agy-'].recoveredAt);
  } finally {
    organ.stop('done');
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
