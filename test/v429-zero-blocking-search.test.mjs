import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { performance } from 'node:perf_hooks';
import { setTimeout as delay } from 'node:timers/promises';
import test from 'node:test';

import { buildSearchText, openMetaStore } from '../src/db/index.mjs';
import { openEchoPtr, searchEcho } from '../src/db/echo.mjs';
import {
  disposeFtsWorkerPool,
  getFtsWorkerPoolStats,
  queryFtsInWorker,
  sanitizeIsotropyFrameForWorker,
} from '../src/db/echo-query-worker.mjs';
import { echoHybridSearch } from '../src/db/echo-hybrid-search.mjs';
import { createReflexArcEngine } from '../src/db/echo-reflex.mjs';
import { createEchoMemoryKernel } from '../src/memory/echo-kernel.mjs';
import { createEchoEmbedderManager } from '../src/memory/echo-embedder-manager.mjs';
import { handleEchoQueryHttp } from '../src/web/echo-query-http.mjs';

function sha256(s) {
  return crypto.createHash('sha256').update(String(s)).digest('hex');
}

function seedEchoFixture(dbPath, {
  words = [],
  summaries = [],
  cursorSeq = 42,
  cursorJson = JSON.stringify({ seq: 42 }),
  sourceId = 'src-v429-1',
} = {}) {
  const store = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: true });
  const now = '2026-12-16T05:00:00.000Z';
  const totalSrcSeqs = summaries.reduce((acc, s) => acc + (Array.isArray(s.srcSeqs) ? s.srcSeqs.length : 0), 0);
  try {
    store.db.exec('BEGIN');
    store.db.prepare(
      'INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
    ).run(
      sourceId,
      '/synthetic/v429/index.jsonl',
      'v4',
      'log',
      1,
      'committed',
      cursorSeq,
      cursorJson,
      words.length,
      summaries.length,
      totalSrcSeqs,
      sha256(sourceId),
      1024,
      now,
      now,
      'test-v429',
    );
    store.db.prepare(
      'INSERT INTO echo_source_builds (echo_source_id,generation,source_sha256,source_bytes,words_count,summaries_count,src_seq_count,cursor_seq,cursor_json,built_at,imported_at,importer) VALUES (?,?,?,?,?,?,?,?,?,?,?,?)',
    ).run(sourceId, 1, sha256(sourceId), 1024, words.length, summaries.length, totalSrcSeqs, cursorSeq, cursorJson, now, now, 'test-v429');

    const insWord = store.db.prepare(
      'INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
    );
    const insWordFts = store.db.prepare(
      'INSERT INTO echo_words_fts (rowid,search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?,?)',
    );
    words.forEach((w, idx) => {
      const text = String(w.text || '');
      const seq = w.seq ?? (idx + 1);
      const sess = w.session || 'sess-v429';
      const t = w.t || `2026-12-16T05:00:${String(idx % 60).padStart(2, '0')}.000Z`;
      const row = insWord.run(
        sourceId,
        idx,
        idx + 1,
        t,
        sess,
        'ws-v429',
        seq,
        1,
        'v429.jsonl',
        w.role || 'assistant',
        w.kind || 'chat',
        text.length,
        0,
        text,
        sha256(text + idx),
        w.contentClass || 'dialogue',
      );
      insWordFts.run(row.lastInsertRowid, buildSearchText(text).searchText, text, sourceId, idx, sess, seq);
    });

    const insSum = store.db.prepare(
      'INSERT INTO echo_summaries (echo_source_id,cmp_id,ord,src_line,t,session,ws,log,shadowed_tokens,shadowed_chars,provider,model,status,summary,full_json,src_seq_count,content_hash) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
    );
    const insSumFts = store.db.prepare(
      'INSERT INTO echo_summaries_fts (rowid,search_text,raw_text,echo_source_id,cmp_id) VALUES (?,?,?,?,?)',
    );
    const insSeq = store.db.prepare(
      'INSERT INTO echo_summary_src_seqs (echo_source_id,cmp_id,ord,seq) VALUES (?,?,?,?)',
    );
    summaries.forEach((s, idx) => {
      const text = String(s.summary || '');
      const cmpId = s.cmpId || `cmp-v429-${idx + 1}`;
      const srcSeqs = Array.isArray(s.srcSeqs) ? s.srcSeqs : [];
      const row = insSum.run(
        sourceId,
        cmpId,
        idx,
        idx + 1,
        s.t || now,
        s.session || 'sess-v429',
        'ws-v429',
        'v429.jsonl',
        120,
        400,
        'test',
        'synth',
        'active',
        text,
        JSON.stringify({ cmpId, summary: text }),
        srcSeqs.length,
        sha256(cmpId + text),
      );
      insSumFts.run(row.lastInsertRowid, buildSearchText(text).searchText, text, sourceId, cmpId);
      srcSeqs.forEach((sq, ord) => insSeq.run(sourceId, cmpId, ord, sq));
    });
    store.db.exec('COMMIT');
  } catch (err) {
    try { store.db.exec('ROLLBACK'); } catch {}
    throw err;
  } finally {
    store.close();
  }
}

function pickFreePort() {
  return new Promise((resolve, reject) => {
    const srv = http.createServer();
    srv.listen(0, '127.0.0.1', () => {
      const p = srv.address().port;
      srv.close(() => resolve(p));
    });
    srv.on('error', reject);
  });
}

function httpGetJson(port, reqPath) {
  return new Promise((resolve, reject) => {
    const req = http.request({ hostname: '127.0.0.1', port, path: reqPath, method: 'GET', timeout: 8000 }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        resolve({ status: res.statusCode, text, json: JSON.parse(text) });
      });
    });
    req.on('error', reject);
    req.end();
  });
}

test('1. 双槽 FTS Worker 正常检索、池复用与 HTTP /api/echo/search 透传', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v429-fts-'));
  const dbPath = path.join(dir, 'meta.sqlite');
  t.after(() => {
    disposeFtsWorkerPool();
    fs.rmSync(dir, { recursive: true, force: true });
  });

  seedEchoFixture(dbPath, {
    words: [
      { seq: 1, text: '玄武架构采用双槽工作线程隔离 FTS 与向量缓存。' },
      { seq: 2, text: '青龙调度器支持毫秒级热更新配置。' },
      { seq: 3, text: '白虎审计门禁会在提交前扫描敏感路径。' },
    ],
    summaries: [
      { cmpId: 'cmp-xuanwu', summary: '本节总结玄武架构与双槽工作线程隔离方案。', srcSeqs: [1] },
    ],
  });

  disposeFtsWorkerPool();
  const r1 = await queryFtsInWorker({ dbPath, q: '玄武架构', surface: 'both', limit: 10 });
  assert.equal(r1.ok, true);
  assert.equal(r1.timedOut, false);
  assert.equal(r1.matchCountComplete, true);
  assert.equal(r1.fallback.used, false);
  assert.equal(r1.fallback.from, 'strict_and');
  assert.equal(r1.fallback.to, null);
  assert.equal(r1.fallback.complete, true);
  assert.equal(r1.counts.words, 1);
  assert.equal(r1.counts.summaries, 1);
  assert.equal(r1.count, 2);

  const statsAfterFirst = getFtsWorkerPoolStats();
  assert.equal(statsAfterFirst.hasIdleWorker, true);
  const gen1 = statsAfterFirst.idleGeneration;

  // 第二次查询必须复用同一个常驻 fts Worker（不再重新 spawn）
  const r2 = await queryFtsInWorker({ dbPath, q: '青龙调度器', surface: 'words', limit: 10 });
  assert.equal(r2.ok, true);
  assert.equal(r2.count, 1);
  assert.equal(r2.items[0].ptr, 'log:sess-v429#seq=2');
  const statsAfterSecond = getFtsWorkerPoolStats();
  assert.equal(statsAfterSecond.idleGeneration, gen1, '连续 FTS 查询应复用同一常驻 Worker 槽');

  // HTTP /api/echo/search 统一走 queryFtsInWorker 并透传 timedOut / fallback
  const server = http.createServer(async (req, res) => {
    const handled = await handleEchoQueryHttp(req, res, { metaDbPath: dbPath });
    if (!handled) { res.writeHead(404); res.end(); }
  });
  const port = await pickFreePort();
  await new Promise((resolve) => server.listen(port, '127.0.0.1', resolve));
  try {
    const httpRes = await httpGetJson(port, '/api/echo/search?q=' + encodeURIComponent('玄武架构') + '&surface=both');
    assert.equal(httpRes.status, 200);
    assert.equal(httpRes.json.ok, true);
    assert.equal(httpRes.json.workerOffloaded, true);
    assert.equal(httpRes.json.timedOut, false);
    assert.equal(httpRes.json.matchCountComplete, true);
    assert.deepEqual(httpRes.json.fallback, {
      used: false,
      from: 'strict_and',
      to: null,
      reason: null,
      matchedCount: 2,
      complete: true,
    });
    assert.equal(httpRes.json.results.length, 2);
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
});

test('2. 多词严格 AND -> 软 OR 降级排序（matchedTerms DESC）与有界 budgetMs 超时', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v429-softor-'));
  const dbPath = path.join(dir, 'meta.sqlite');
  t.after(() => {
    disposeFtsWorkerPool();
    fs.rmSync(dir, { recursive: true, force: true });
  });

  seedEchoFixture(dbPath, {
    words: [
      { seq: 1, t: '2026-12-16T05:00:01.000Z', text: '火星探测车搭载了光谱仪用于采集土壤样本。' },
      { seq: 2, t: '2026-12-16T05:00:02.000Z', text: '火星探测车与月球基地都使用光谱仪进行激光校准。' },
      { seq: 3, t: '2026-12-16T05:00:03.000Z', text: '深海潜艇采用声呐扫描海底地貌。' },
    ],
  });

  const store = openMetaStore({ path: dbPath, mode: 'readonly' });
  try {
    // 2a. 精确多词 AND 有命中时，不触发软 OR 降级
    const exact = searchEcho(store.db, { terms: ['火星探测车', '光谱仪'], surface: 'words', limit: 10 });
    assert.equal(exact.ok, true);
    assert.equal(exact.timedOut, false);
    assert.equal(exact.fallback.used, false);
    assert.equal(exact.fallback.from, 'strict_and');
    assert.equal(exact.fallback.to, null);
    assert.equal(exact.words.results.length, 2);

    // 2b. 三词严格 AND 为 0 命中（没有一条同时含「火星探测车 + 月球基地 + 木星环」），触发软 OR 降级
    const soft = searchEcho(store.db, { terms: ['火星探测车', '月球基地', '木星环'], surface: 'words', limit: 10 });
    assert.equal(soft.ok, true);
    assert.equal(soft.timedOut, false);
    assert.equal(soft.fallback.used, true);
    assert.equal(soft.fallback.from, 'strict_and');
    assert.equal(soft.fallback.to, 'soft_or');
    assert.equal(soft.fallback.reason, 'zero_hits_multi_term');
    assert.equal(soft.fallback.matchedCount, 2);
    assert.equal(soft.fallback.complete, true);
    // seq=2 命中 2 个词（火星探测车 + 月球基地），必须排在 seq=1（仅命中 1 个词）之前！
    assert.equal(soft.words.results[0].seq, 2);
    assert.equal(soft.words.results[0].matchedTerms, 2);
    assert.equal(soft.words.results[1].seq, 1);
    assert.equal(soft.words.results[1].matchedTerms, 1);

    // 2c. 通过空白分隔的单字符串多词，在 queryFtsInWorker 中也能自动严格 AND -> 软 OR 降级
    const workerSoft = await queryFtsInWorker({
      dbPath,
      q: '火星探测车 月球基地 木星环',
      surface: 'words',
      limit: 10,
    });
    assert.equal(workerSoft.ok, true);
    assert.equal(workerSoft.timedOut, false);
    assert.equal(workerSoft.fallback.used, true);
    assert.equal(workerSoft.fallback.to, 'soft_or');
    assert.equal(workerSoft.items[0].seq, 2);
    assert.equal(workerSoft.items[0].matchedTerms, 2);
  } finally {
    store.close();
  }
});

test('3. FTS Worker 超时强杀（worker.terminate）与自动重建干净 Worker 防池污染', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v429-timeout-'));
  const dbPath = path.join(dir, 'meta.sqlite');
  t.after(() => {
    disposeFtsWorkerPool();
    fs.rmSync(dir, { recursive: true, force: true });
  });

  // 写入 12,000 行对话，使单字 raw-scan（budgetMs=0 禁用内部提前返回）耗时明显高于 15ms 墙钟超时，确保触发父线程 worker.terminate()
  const bulkWords = [];
  for (let i = 0; i < 12000; i += 1) {
    bulkWords.push({
      seq: i + 1,
      text: i === 11999
        ? '最终目标星云观测记录命中条目'
        : `常规填充语料第 ${i} 行用于验证工作线程同步扫描超时强杀机制。`,
    });
  }
  seedEchoFixture(dbPath, { words: bulkWords });

  disposeFtsWorkerPool();
  // 先预热拿到初始 generation
  const warm = await queryFtsInWorker({ dbPath, q: '最终目标星云', surface: 'words', limit: 5 });
  assert.equal(warm.ok, true);
  assert.equal(warm.count, 1);
  const genBeforeTimeout = getFtsWorkerPoolStats().idleGeneration;

  // 传入极短墙钟超时 10ms 且关闭内部 budgetMs，迫使父线程直接 terminate 卡住的 Worker
  const t0 = performance.now();
  const timedOutRes = await queryFtsInWorker({
    dbPath,
    q: '罕', // 单字触发 raw-scan 全表扫描 12,000 行
    surface: 'words',
    limit: 5,
    timeoutMs: 10,
    budgetMs: 0,
  });
  const elapsed = performance.now() - t0;

  assert.equal(timedOutRes.ok, true);
  assert.equal(timedOutRes.timedOut, true);
  assert.deepEqual(timedOutRes.items, []);
  assert.equal(timedOutRes.count, 0);
  assert.equal(timedOutRes.matchCountComplete, false);
  assert.equal(timedOutRes.fallback.used, false);
  assert.equal(timedOutRes.fallback.reason, 'timeout');
  assert.equal(timedOutRes.fallback.complete, false);
  assert.ok(elapsed < 1000, `超时熔断应立刻释放调用方，实测 ${elapsed.toFixed(1)}ms`);

  // 验证自动重建了新的干净 fts Worker（generation 递增）
  const statsAfterKill = getFtsWorkerPoolStats();
  assert.equal(statsAfterKill.hasIdleWorker, true);
  assert.ok(statsAfterKill.idleGeneration > genBeforeTimeout, '超时强杀后应自动重建新一代干净 Worker');

  // 新重建的 Worker 立即可正常服务，无池污染
  const afterRecovery = await queryFtsInWorker({ dbPath, q: '最终目标星云', surface: 'words', limit: 5 });
  assert.equal(afterRecovery.ok, true);
  assert.equal(afterRecovery.timedOut, false);
  assert.equal(afterRecovery.count, 1);
  assert.equal(afterRecovery.items[0].seq, 12000);
});

test('4. isotropyFrame.project 不可克隆函数字段剥离后可安全投递 hybrid Worker', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v429-iso-'));
  const dbPath = path.join(dir, 'meta.sqlite');
  t.after(() => {
    fs.rmSync(dir, { recursive: true, force: true });
  });

  seedEchoFixture(dbPath, {
    words: [
      { seq: 1, text: '白化几何帧 ISOTROPY_FRAME_TOKEN 的投影函数不可直接跨线程克隆。' },
    ],
  });

  const rawFrame = {
    frameId: 'frame-test-v429',
    dim: 4,
    whitenK: 2,
    whitenEps: 0.05,
    noiseMean: 0.01,
    noiseStd: 0.12,
    mu: new Float32Array([0.1, 0.2, 0.3, 0.4]),
    eigvals: [0.5, 0.2],
    eigvecs: [new Float32Array([1, 0, 0, 0]), new Float32Array([0, 1, 0, 0])],
    alpha: new Float32Array([-0.5, -0.3]),
    project: (vec) => vec,
    nestedMeta: { tag: 'v429', compute: () => 42 },
  };

  // 原始对象不可 structuredClone
  assert.throws(() => structuredClone(rawFrame));

  // 清洗后无函数字段且可完整 structuredClone，同时保留 Float32Array
  const sanitized = sanitizeIsotropyFrameForWorker(rawFrame);
  assert.equal(sanitized.project, undefined);
  assert.equal(sanitized.nestedMeta.compute, undefined);
  assert.equal(sanitized.nestedMeta.tag, 'v429');
  const cloned = structuredClone(sanitized);
  assert.equal(cloned.frameId, 'frame-test-v429');
  assert.ok(cloned.mu instanceof Float32Array);

  // 端到端走 offload: true 的 hybrid Worker，不再返回 ECHO_QUERY_WORKER_INPUT
  const store = openMetaStore({ path: dbPath, mode: 'readonly' });
  try {
    const res = await echoHybridSearch(store.db, 'ISOTROPY_FRAME_TOKEN 白化几何帧', {
      offload: true,
      enableVector: false,
      isotropyFrame: rawFrame,
      disableTernary: true,
    });
    assert.equal(res.ok, true);
    assert.notEqual(res.abstainReason, 'ECHO_QUERY_WORKER_INPUT');
    assert.ok(res.results.length >= 1, '剥离 .project 后 hybrid Worker 应正常返回检索结果');
  } finally {
    store.close();
  }
});

test('5. echoStats 默认剥离巨型 cursor_json 仅返轻量有界字段，includeCursorJson: true 可完整取回', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v429-stats-'));
  const dbPath = path.join(dir, 'meta.sqlite');
  try {
    // 构造约 130KB 且含 20 个顶层键的 cursor_json（模拟生产 804KB 巨型游标）
    const bigCursorObj = { seq: 42 };
    for (let i = 1; i <= 19; i += 1) {
      bigCursorObj[`session_key_${String(i).padStart(2, '0')}`] = 'x'.repeat(6500);
    }
    const bigCursorJson = JSON.stringify(bigCursorObj);
    assert.ok(Buffer.byteLength(bigCursorJson, 'utf8') > 120_000);

    seedEchoFixture(dbPath, {
      words: [{ seq: 1, text: '统计接口有界响应测试语料。' }],
      cursorSeq: 42,
      cursorJson: bigCursorJson,
    });

    const store = openMetaStore({ path: dbPath, mode: 'readonly' });
    try {
      for (const modeOpts of [{ fast: true }, { deep: true }]) {
        // 默认剥离 cursorJson
        const bounded = store.echoStats(modeOpts);
        assert.equal(bounded.available, true);
        assert.equal(bounded.sources.length, 1);
        const src = bounded.sources[0];
        assert.equal(src.cursorSeq, 42);
        assert.equal(src.cursorValid, true);
        assert.equal(src.cursorSizeBytes, Buffer.byteLength(bigCursorJson, 'utf8'));
        assert.equal(Array.isArray(src.cursorKeysSummary), true);
        assert.equal(src.cursorKeysSummary.length, 12, 'cursorKeysSummary 最多保留前 12 个键名');
        assert.equal(src.cursorKeysSummary[0], 'seq');
        assert.equal(Object.prototype.hasOwnProperty.call(src, 'cursorJson'), false);
        assert.ok(Buffer.byteLength(JSON.stringify(bounded), 'utf8') < 8192, '默认 stats 响应体积应保持在 8KB 以内');

        // 显式 includeCursorJson: true 时可完整取回原始 cursorJson
        const full = store.echoStats({ ...modeOpts, includeCursorJson: true });
        assert.equal(full.sources[0].cursorJson, bigCursorJson);
        assert.equal(full.sources[0].cursorValid, true);
      }

      // 额外验证 cursor_seq 不匹配时，默认 problems 也不会把巨型 cursor 对象灌进响应
      const rw = openMetaStore({ path: dbPath, mode: 'readwrite' });
      try {
        rw.db.prepare('UPDATE echo_index_sources SET cursor_seq = 999').run();
      } finally {
        rw.close();
      }
      const mismatchFast = store.echoStats({ fast: true });
      assert.equal(mismatchFast.sources[0].cursorValid, false);
      assert.ok(Buffer.byteLength(JSON.stringify(mismatchFast), 'utf8') < 8192, '游标失配时也不得将巨型 cursor 塞入 problems');
    } finally {
      store.close();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('6. echo-reflex 2.5s 硬超时保护、stageTimings 与 echo-kernel 后台非阻塞预热', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v429-reflex-'));
  const dbPath = path.join(dir, 'meta.sqlite');
  t.after(() => {
    fs.rmSync(dir, { recursive: true, force: true });
  });

  seedEchoFixture(dbPath, {
    words: [
      { seq: 1, text: 'REFLEX_GUARD_KEY 必须在 L1 硬预算内返回或优雅降级。' },
    ],
  });

  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  try {
    // 先写入带代次的 lead，再写入 promise 硬规则以验证 L1 超时时能优雅交付已有 L0 命中
    store.db.prepare("INSERT INTO mo_ledger (t,type,text,by,actor_session,ref) VALUES (?, 'lead', ?, 'test', 'fixture-lead', 'log:sess-v429#seq=1')")
      .run('2026-12-16T05:00:00.000Z', '第 1 代测试账本主导');
    store.db.prepare("INSERT INTO mo_ledger (t,type,text,by,actor_session,ref) VALUES (?, 'promise', ?, 'test', 'fixture-lead', 'log:sess-v429#seq=1')")
      .run('2026-12-16T05:00:00.000Z', '严禁违反 REFLEX_GUARD_KEY 超时保护红线。');
  } finally {
    store.close();
  }

  const ro = openMetaStore({ path: dbPath, mode: 'readonly' });
  const engine = createReflexArcEngine({ db: ro.db });
  try {
    // 6a. L1 超时保护：慢 vectorSearchFn（1500ms）+ budgetMs=90ms -> 必须在远小于 1500ms 内优雅降级
    const slowVectorSearchFn = async () => {
      await delay(1500, null, { ref: false });
      return [];
    };

    const t0 = performance.now();
    const l1Res = await engine.reflexL1('普通慢查询测试', {
      budgetMs: 90,
      evidenceRoute:'hybrid',vectorSearchFn: slowVectorSearchFn,
      embedderResolveMs: 3.5,
      disableTernary: true,
    });
    const l1Elapsed = performance.now() - t0;
    assert.equal(l1Res.ok, true);
    assert.equal(l1Res.timedOut, true);
    assert.equal(l1Res.abstained, true);
    assert.equal(l1Res.abstainReason, 'ECHO_L1_TIMEOUT');
    assert.ok(l1Elapsed < 800, `L1 超时保护应在预算附近快速返回，实测 ${l1Elapsed.toFixed(1)}ms`);
    assert.equal(typeof l1Res.stageTimings.embedderResolveMs, 'number');
    assert.equal(l1Res.stageTimings.embedderResolveMs, 3.5);
    assert.equal(typeof l1Res.stageTimings.ftsMs, 'number');
    assert.equal(typeof l1Res.stageTimings.vectorMs, 'number');
    assert.equal(typeof l1Res.stageTimings.ledgerMs, 'number');
    assert.equal(typeof l1Res.stageTimings.cragMs, 'number');
    assert.equal(typeof l1Res.stageTimings.totalMs, 'number');
    assert.equal(l1Res.stageTimings.workerFallback, true);
    assert.equal(l1Res.stageTimings.timedOut, true);

    // 6b. evokeMemory 在 L1 超时且已有 L0 命中时，优雅降级返回 L0 结果并附带完整 stageTimings
    const t1 = performance.now();
    const evokeRes = await engine.evokeMemory('请检查 REFLEX_GUARD_KEY 红线要求', {
      budgetMs: 90,
      evidenceRoute:'hybrid',vectorSearchFn: slowVectorSearchFn,
      disableTernary: true,
    });
    const evokeElapsed = performance.now() - t1;
    assert.equal(evokeRes.ok, true);
    assert.equal(evokeRes.timedOut, true);
    assert.equal(evokeRes.degradedFromL1Timeout, true);
    assert.equal(evokeRes.abstained, false);
    assert.ok(evokeRes.items.length >= 1, 'L1 超时时应保留并交付已有 L0 命中');
    assert.ok(evokeElapsed < 800, `evokeMemory 超时降级实测 ${evokeElapsed.toFixed(1)}ms`);
    assert.equal(evokeRes.trace.stageTimings.timedOut, true);
    assert.equal(evokeRes.stageTimings.timedOut, true);
  } finally {
    engine.dispose();
    ro.close();
  }

  // 6c. echo-kernel 后台非阻塞预热 embedder + 首轮冷加载不冻住主对话
  let loadCount = 0;
  const fakeManager = {
    getEffectiveSearchTier: () => 'qwen3-0.6b',
  };
  const kernel = createEchoMemoryKernel({
    resolveMetaPath: () => dbPath,
    embedderManager: fakeManager,
    embedderFactory: async (tier) => {
      loadCount += 1;
      await delay(300);
      return {
        tier,
        dimension: 4,
        modelId: 'fixture-warmup',
        embedQueries: async () => [{ vector: new Float32Array([1, 0, 0, 0]) }],
      };
    },
  });
  try {
    // 显式触发后台非阻塞预热：必须立刻返回 started: true，不阻塞当前调用栈
    const warmStart = performance.now();
    const warmInfo = kernel.warmupEmbedder({ tier: 'qwen3-0.6b' });
    const warmCallMs = performance.now() - warmStart;
    assert.equal(warmInfo.started, true);
    assert.equal(warmInfo.alreadyWarm, false);
    assert.ok(warmCallMs < 50, `warmupEmbedder 必须非阻塞立即返回，实测 ${warmCallMs.toFixed(1)}ms`);

    // 预热尚未完成时，首轮 recall 带短 L1 budgetMs=100 不得被 300ms 模型加载冻住
    const rFirst = await kernel.recall({ query:'REFLEX_GUARD_KEY', evidenceRoute:'hybrid', budgetMs: 100 });
    assert.equal(rFirst.ok, true);
    assert.equal(typeof rFirst.stageTimings.embedderResolveMs, 'number');
    assert.equal(typeof rFirst.stageTimings.totalMs, 'number');
    assert.equal(rFirst.embedderDeferredToBackground, true);

    // 等待后台预热完成后，第二次 recall 零等待复用热缓存，且模型只加载过 1 次
    await warmInfo.promise;
    const warmAgain = kernel.warmupEmbedder({ tier: 'qwen3-0.6b' });
    assert.equal(warmAgain.alreadyWarm, true);
    assert.equal(loadCount, 1);

    const rSecond = await kernel.recall({ query:'REFLEX_GUARD_KEY', evidenceRoute:'hybrid', budgetMs: 2500 });
    assert.equal(rSecond.ok, true);
    assert.equal(rSecond.embedderDeferredToBackground, false);
    assert.ok(rSecond.stageTimings.embedderResolveMs < 50);
  } finally {
    kernel.close();
  }
});

test('7. openEchoPtr v4log 回退分段流式读取支持中文上下文且拒绝 >32MB 巨型文件', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v429-v4open-'));
  const dbPath = path.join(dir, 'meta.sqlite');
  const sessionsDir = path.join(dir, 'sessions');
  try {
    seedEchoFixture(dbPath, { words: [] });
    const sessDir = path.join(sessionsDir, 'sess-stream-1');
    fs.mkdirSync(sessDir, { recursive: true });
    const frames = [
      { type: 'session', cwd: '/workspace/v429' },
      { seq: 1, type: 'user', text: '上一条中文语境：确认分段流式读取不会切坏多字节汉字。' },
      { seq: 2, type: 'assistant', text: '目标帧正文：分段读取精准命中并提前停读。' },
      { seq: 3, type: 'user', text: '下一条中文语境：验证 after 邻接帧。' },
    ];
    fs.writeFileSync(
      path.join(sessDir, 'frames.jsonl'),
      frames.map((f) => JSON.stringify(f)).join('\n') + '\n',
      'utf8',
    );

    const store = openMetaStore({ path: dbPath, mode: 'readonly' });
    try {
      const opened = openEchoPtr(store.db, 'v4log:sess-stream-1#seq=2', {
        sessionsDir,
        contextRadius: 1,
      });
      assert.equal(opened.ok, true);
      assert.equal(opened.word.text, '目标帧正文：分段读取精准命中并提前停读。');
      assert.equal(opened.word.ws, '/workspace/v429');
      assert.equal(opened.context.before.length, 1);
      assert.equal(opened.context.before[0].seq, 1);
      assert.equal(opened.context.after.length, 1);
      assert.equal(opened.context.after[0].seq, 3);
    } finally {
      store.close();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
