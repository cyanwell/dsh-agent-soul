import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';

import { openMetaStore, buildSearchText } from '../src/db/index.mjs';
import { ensureGraphSchema, echoGraphSearch, ackGraphCalls } from '../src/db/echo-graph.mjs';
import {
  extractTopicTerms,
  computeTopicSimilarity,
  createEchoGraphHmmTracker,
} from '../src/db/echo-graph-hmm.mjs';
import { handleEchoQueryHttp, isEchoQueryPath, clampInt } from '../src/web/echo-query-http.mjs';
import { classifyOnnxLoadError, createBgeEmbedder, buildModelFingerprint } from '../tools/echo-embed.mjs';

const sha256 = (text) => createHash('sha256').update(String(text), 'utf8').digest('hex');

function pickFreePort() {
  return new Promise((resolve, reject) => {
    const s = http.createServer();
    s.listen(0, '127.0.0.1', () => {
      const p = s.address().port;
      s.close(() => resolve(p));
    });
    s.on('error', reject);
  });
}

function httpReq(port, method, reqPath, { body = null, headers = {} } = {}) {
  return new Promise((resolve, reject) => {
    const payload = body === null ? null : Buffer.from(JSON.stringify(body), 'utf8');
    const reqHeaders = Object.assign({}, headers);
    if (payload) {
      reqHeaders['Content-Type'] = 'application/json; charset=utf-8';
      reqHeaders['Content-Length'] = payload.length;
    }
    const req = http.request({
      hostname: '127.0.0.1',
      port,
      path: reqPath,
      method,
      headers: reqHeaders,
      timeout: 5000,
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch {}
        resolve({ status: res.statusCode, text, json });
      });
    });
    req.on('error', reject);
    req.on('timeout', () => { try { req.destroy(); } catch {} reject(new Error('timeout ' + reqPath)); });
    if (payload) req.write(payload);
    req.end();
  });
}

/**
 * 在 os.tmpdir() 构造完全隔离的双话题真实 meta.sqlite + echo-graph.db 测试固件：
 *   - 话题 A（session-silicone-lab）：硅胶发泡工艺 / 辊压 / 硬度 / 热收缩 链网
 *   - 话题 B（session-rust-proxy）：Rust 内核 / 反向代理 / LRU 缓存 链网
 *   - 另在 frame_index / frame_fts 植入一条仅存在于帧库的哨兵词，验证 /api/echo/search 绝不冒充帧库。
 */
function buildTwoTopicFixture(rootDir) {
  const metaDbPath = path.join(rootDir, 'meta.sqlite');
  const graphDbPath = path.join(rootDir, 'echo-graph.db');
  const sid = 'echo-synth-hmm-001';
  const baseTime = Date.parse('2026-12-01T08:00:00.000Z');

  const words = [
    // ── 话题 A：硅胶发泡工艺链网 ──
    {
      wordOrd: 0,
      session: 'session-silicone-lab',
      seq: 1,
      t: new Date(baseTime + 1000).toISOString(),
      text: '硅胶发泡工艺第一步：设定辊压间隙为 1.2mm，保持混炼辊压压力平稳。',
    },
    {
      wordOrd: 1,
      session: 'session-silicone-lab',
      seq: 2,
      t: new Date(baseTime + 2000).toISOString(),
      text: '辊压后抽检邵氏硬度，当前批次硬度偏高达 48A，需要排查硫化曲线。',
    },
    {
      wordOrd: 2,
      session: 'session-silicone-lab',
      seq: 3,
      t: new Date(baseTime + 3000).toISOString(),
      text: '实测结论：邵氏硬度偏高会引发二次硫化热收缩率超标，应将辊压温度降至 85 度并延长熟化时间。',
    },
    {
      wordOrd: 3,
      session: 'session-silicone-lab',
      seq: 4,
      t: new Date(baseTime + 4000).toISOString(),
      text: '调整后热收缩复测合格，硅胶发泡泡孔均匀，良率稳定在 98%。',
    },
    // ── 话题 B：Rust 反向代理 LRU 缓存链网（与话题 A 完全隔离） ──
    {
      wordOrd: 4,
      session: 'session-rust-proxy',
      seq: 1,
      t: new Date(baseTime + 5000).toISOString(),
      text: 'Rust 内核启动本地反向代理模块，监听回环端口并接管静态资产路由。',
    },
    {
      wordOrd: 5,
      session: 'session-rust-proxy',
      seq: 2,
      t: new Date(baseTime + 6000).toISOString(),
      text: '反向代理内置 64MB 容量的 LRU 缓存池，用于加速热点文件回源。',
    },
    {
      wordOrd: 6,
      session: 'session-rust-proxy',
      seq: 3,
      t: new Date(baseTime + 7000).toISOString(),
      text: '调优方案：当 LRU 缓存命中率跌破 75% 时，扩展 Rust 内核工作线程并执行冷槽位淘汰。',
    },
    {
      wordOrd: 7,
      session: 'session-rust-proxy',
      seq: 4,
      t: new Date(baseTime + 8000).toISOString(),
      text: '压测数据：Rust 反向代理开启 LRU 缓存后 P99 响应从 42ms 降至 4ms。',
    },
  ];

  const summaries = [
    {
      cmpId: 'cmp-silicone-01',
      ord: 0,
      session: 'session-silicone-lab',
      t: new Date(baseTime + 4500).toISOString(),
      summary: '压缩摘要：硅胶发泡工艺中辊压温度、硬度与热收缩率的核心控制结论。',
      srcSeqs: [1, 2, 3, 4],
    },
    {
      cmpId: 'cmp-rust-01',
      ord: 1,
      session: 'session-rust-proxy',
      t: new Date(baseTime + 8500).toISOString(),
      summary: '压缩摘要：Rust 内核反向代理与 LRU 缓存调优压测记录。',
      srcSeqs: [1, 2, 3, 4],
    },
  ];

  const meta = openMetaStore({ path: metaDbPath, mode: 'readwrite' });
  try {
    meta.migrate();
    const db = meta.db;
    const totalSrcSeqs = summaries.reduce((acc, s) => acc + s.srcSeqs.length, 0);
    const cursorJson = JSON.stringify({ seq: 8 });
    const srcSha = sha256('synth-manifest-v1');
    const nowIso = '2026-12-01T09:00:00.000Z';

    db.prepare(
      'INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)' +
      ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
    ).run(sid, '/synthetic/echo/hmm-lab/index', 'v1', 'log', 1, 'committed', 8, cursorJson, words.length, summaries.length, totalSrcSeqs, srcSha, 1024, nowIso, nowIso, 'v15-test');

    db.prepare(
      'INSERT INTO echo_source_builds (echo_source_id,generation,source_sha256,source_bytes,words_count,summaries_count,src_seq_count,cursor_seq,cursor_json,built_at,imported_at,importer)' +
      ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?)'
    ).run(sid, 1, srcSha, 1024, words.length, summaries.length, totalSrcSeqs, 8, cursorJson, nowIso, nowIso, 'v15-test');

    const insWord = db.prepare(
      'INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)' +
      ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
    );
    const insWordFts = db.prepare(
      'INSERT INTO echo_words_fts (search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?)'
    );
    for (const w of words) {
      const len = Array.from(w.text).length;
      insWord.run(sid, w.wordOrd, w.wordOrd + 1, w.t, w.session, 'lab', w.seq, w.seq, 'synth.jsonl', 'assistant', 'chat', len, 0, w.text, sha256(w.text), 'dialogue');
      insWordFts.run(buildSearchText(w.text).searchText, w.text, sid, w.wordOrd, w.session, w.seq);
    }

    const insSum = db.prepare(
      'INSERT INTO echo_summaries (echo_source_id,cmp_id,ord,src_line,t,session,ws,log,shadowed_tokens,shadowed_chars,provider,model,status,summary,full_json,src_seq_count,content_hash)' +
      ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
    );
    const insSumFts = db.prepare(
      'INSERT INTO echo_summaries_fts (search_text,raw_text,echo_source_id,cmp_id) VALUES (?,?,?,?)'
    );
    const insSrcSeq = db.prepare(
      'INSERT INTO echo_summary_src_seqs (echo_source_id,cmp_id,ord,seq) VALUES (?,?,?,?)'
    );
    for (const s of summaries) {
      const fullJson = JSON.stringify(s);
      insSum.run(sid, s.cmpId, s.ord, s.ord + 1, s.t, s.session, 'lab', 'synth.jsonl', 400, 1200, 'test', 'synth', 'active', s.summary, fullJson, s.srcSeqs.length, sha256(fullJson));
      insSumFts.run(buildSearchText(s.summary).searchText, s.summary, sid, s.cmpId);
      s.srcSeqs.forEach((sq, idx) => insSrcSeq.run(sid, s.cmpId, idx, sq));
    }

    // 额外在 frame_index / frame_fts 写入一条「仅帧库存在」的记录，用来验证 /api/echo/search 绝不冒充帧库
    meta.ingest({
      source: {
        sourceId: 'frame-only-src',
        kind: 'v4-mirror',
        rawPath: '/synthetic/frames',
        pathKind: 'dir',
        namespace: 'v4log',
        authority: 'mirror',
      },
      session: { sessionId: 'session-frame-only', containerId: null },
      frame: {
        seq: 1,
        rawPath: '/synthetic/frames/session-frame-only/frames.jsonl',
        frameOrdinal: 0,
        authority: 'mirror',
        snippet: 'FRAME_ONLY_SENTINEL_令牌 仅存在于帧库，不在 ECHO 派生索引里',
        contentHash: sha256('frame-only-1'),
        type: 'assistant',
        eventAt: nowIso,
      },
    });
  } finally {
    meta.close();
  }

  const graph = openMetaStore({ path: graphDbPath, mode: 'readwrite' });
  try {
    ensureGraphSchema(graph.db);
    const insNode = graph.db.prepare(
      'INSERT INTO gn (sid, node_id, kind, session, seq, t_ms, calls) VALUES (?,?,?,?,?,?,0)'
    );
    for (const w of words) {
      insNode.run(sid, 'w:' + w.wordOrd, 'word', w.session, w.seq, Date.parse(w.t));
    }
    for (const s of summaries) {
      insNode.run(sid, 's:' + s.cmpId, 'summary', s.session, 0, Date.parse(s.t));
    }
    const insEdge = graph.db.prepare(
      'INSERT INTO ge (sid, src, dst, kind, weight) VALUES (?,?,?,?,?)'
    );
    // 话题 A 链网（adjacent + same_block）
    insEdge.run(sid, 'w:0', 'w:1', 'adjacent', 1.0);
    insEdge.run(sid, 'w:1', 'w:2', 'adjacent', 1.0);
    insEdge.run(sid, 'w:0', 'w:2', 'same_block', 0.92);
    insEdge.run(sid, 'w:1', 'w:2', 'same_block', 0.95);
    insEdge.run(sid, 'w:2', 'w:3', 'adjacent', 0.85);
    insEdge.run(sid, 'w:2', 's:cmp-silicone-01', 'same_block', 0.78);
    // 话题 B 链网（与话题 A 零连边）
    insEdge.run(sid, 'w:4', 'w:5', 'adjacent', 1.0);
    insEdge.run(sid, 'w:5', 'w:6', 'adjacent', 1.0);
    insEdge.run(sid, 'w:4', 'w:6', 'same_block', 0.90);
    insEdge.run(sid, 'w:5', 'w:6', 'same_block', 0.96);
    insEdge.run(sid, 'w:6', 'w:7', 'adjacent', 0.88);
    insEdge.run(sid, 'w:6', 's:cmp-rust-01', 'same_block', 0.78);
  } finally {
    graph.close();
  }

  return { metaDbPath, graphDbPath, sid };
}

test('1. 词项提取与话题连贯度计算：轻量快速且区分延续与切换', () => {
  // 预热一次消除首调 JIT 抖动
  extractTopicTerms('预热硅胶发泡工艺');
  const t0 = Date.now();
  let termsA1 = [];
  for (let i = 0; i < 100; i += 1) {
    termsA1 = extractTopicTerms('我们继续看硅胶发泡工艺的辊压间隙和硬度参数');
  }
  const elapsed = Date.now() - t0;
  assert.ok(elapsed < 100, '100 次词项提取（平均 < 1ms/次）应极快完成，实际 ' + elapsed + 'ms');
  assert.ok(termsA1.includes('硅胶'));
  assert.ok(termsA1.includes('发泡'));
  assert.ok(termsA1.includes('辊压'));
  assert.ok(termsA1.includes('硬度'));
  assert.ok(!termsA1.includes('我们'));

  const termsA2 = extractTopicTerms('辊压后的硬度偏高怎么办');
  const simSame = computeTopicSimilarity(termsA2, termsA1);
  assert.ok(simSame.similarity >= 0.20, '同话题短追问应保持高连贯度: ' + simSame.similarity);

  const termsB = extractTopicTerms('换个话题，聊聊 Rust 内核反向代理和 LRU 缓存');
  assert.ok(termsB.includes('rust'));
  assert.ok(termsB.includes('lru'));
  assert.ok(termsB.includes('缓存'));
  const simDiff = computeTopicSimilarity(termsB, termsA1);
  assert.equal(simDiff.similarity, 0, '无关新话题相似度应为 0');
});

test('2. HMM 临时权重多轮累积 → Top-1 专注主动推送 + 完整推理链 + 冷却保护 + 零污染 gn.calls', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-hmm-push-'));
  try {
    const { metaDbPath, graphDbPath, sid } = buildTwoTopicFixture(dir);
    const meta = openMetaStore({ path: metaDbPath, mode: 'readonly' });
    const graph = openMetaStore({ path: graphDbPath, mode: 'readwrite' });
    try {
      const tracker = createEchoGraphHmmTracker();
      const nowMs = Date.parse('2026-12-02T00:00:00.000Z');

      // 第 1 轮：仅提「辊压」—— 种子权重与 1-2 跳扩散抬升，但尚未突破阈值 0.72
      const r1 = tracker.observeTurn({
        sessionId: 'sess-hmm-1',
        text: '查一下辊压间隙参数',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs,
      });
      assert.equal(r1.ok, true);
      assert.equal(r1.turn, 1);
      assert.equal(r1.topicShifted, false);
      assert.equal(r1.pushed, null, '第 1 轮单次提及不应过早触发推送');
      assert.ok(r1.activeNodeCount >= 3, '应沿图边扩散激活至少 3 个节点，实际 ' + r1.activeNodeCount);
      assert.ok(r1.topCandidates.length > 0 && r1.topCandidates.length <= 5);

      // 第 2 轮：围绕同话题推进（硬度 + 热收缩）—— 沿 adjacent/same_block 边汇聚突破阈值，严格只推 1 条最强节点！
      const r2 = tracker.observeTurn({
        sessionId: 'sess-hmm-1',
        text: '邵氏硬度偏高，担心二次硫化热收缩率异常',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: nowMs + 1000,
      });
      assert.equal(r2.ok, true);
      assert.equal(r2.turn, 2);
      assert.equal(r2.topicShifted, false, '虽换了同链网下游词，仍应通过活跃子图重合识别为同话题延续');
      assert.ok(r2.pushed && typeof r2.pushed === 'object' && !Array.isArray(r2.pushed), 'pushed 必须是单条最强对象而非数组');
      assert.equal(r2.pushed.session, 'session-silicone-lab');
      assert.ok(r2.pushed.ephemeralWeight >= tracker.config.pushThreshold, '推送节点临时权重应达阈值');
      assert.ok(typeof r2.pushed.ptr === 'string' && r2.pushed.ptr.startsWith('log:session-silicone-lab#seq='));
      assert.ok(typeof r2.pushed.snippet === 'string' && r2.pushed.snippet.length > 10, '推送应附带原文精简片段');

      // 验证 reasoningTrace 完整可追溯：包含第 1 轮种子 + 沿图边（adjacent / same_block）传播 + ptr + snippet
      const trace = r2.pushed.reasoningTrace;
      assert.ok(Array.isArray(trace) && trace.length >= 2, '推理溯源链应至少包含 2 步');
      assert.ok(trace.some((step) => step.turn === 1 && step.kind === 'seed'), '溯源链必须能回溯到第 1 轮触发种子');
      assert.ok(trace.some((step) => step.viaEdge === 'adjacent' || step.viaEdge === 'same_block'), '溯源链必须标明扩散经过的图边类型');
      assert.ok(trace.every((step) => typeof step.nodeId === 'string' && typeof step.ptr === 'string'), '每步必须带 nodeId 与 ptr');
      assert.ok(trace.some((step) => typeof step.snippet === 'string' && step.snippet.length > 0), '溯源节点应附带原文片段');

      // 确认 observeTurn 全程绝不篡改持久化 gn.calls
      const callsBeforeAck = graph.db.prepare('SELECT SUM(calls) AS s FROM gn').get().s;
      assert.equal(Number(callsBeforeAck), 0, 'observeTurn 召回期间绝不允许给 gn.calls + 1');

      // 第 3 轮：冷却保护 —— 继续围绕同一节点提问，同一 ptr 4 轮内不重复轰炸推送
      const pushedPtr = r2.pushed.ptr;
      const r3 = tracker.observeTurn({
        sessionId: 'sess-hmm-1',
        text: '再确认一下热收缩和硬度的辊压温度结论',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: nowMs + 2000,
      });
      assert.notEqual(r3.pushed && r3.pushed.ptr, pushedPtr, '冷却窗口内同一节点/ptr 绝不重复推送');
      const cooledCand = r3.topCandidates.find((c) => c.ptr === pushedPtr);
      if (cooledCand) assert.equal(cooledCand.cooledDown, true, '候选榜应明确标记该节点处于冷却中');

      // 第 4 轮：显式采纳确认（acknowledgePush）后，gn.calls 才精准 +1
      const ack = tracker.acknowledgePush({
        verifiedHumanAction: true,
        sessionId: 'sess-hmm-1',
        ptr: pushedPtr,
        graphDb: graph.db,
        metaDb: meta.db,
      });
      assert.equal(ack.ok, true);
      assert.equal(ack.acknowledged, true);
      assert.equal(ack.updated, 1);
      const targetCalls = graph.db.prepare('SELECT calls FROM gn WHERE sid = ? AND node_id = ?').get(sid, r2.pushed.nodeId).calls;
      const totalCalls = graph.db.prepare('SELECT SUM(calls) AS s FROM gn').get().s;
      assert.equal(Number(targetCalls), 1, '被采纳节点 calls 应精准 +1');
      assert.equal(Number(totalCalls), 1, '其它未被采纳节点 calls 必须保持 0');
    } finally {
      graph.close();
      meta.close();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('3. 话题切换自动回收旧权重 + 新话题独立建立链网并触发新 Top-1 推送 + LRU/空闲回收', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-hmm-shift-'));
  try {
    const { metaDbPath, graphDbPath } = buildTwoTopicFixture(dir);
    const meta = openMetaStore({ path: metaDbPath, mode: 'readonly' });
    const graph = openMetaStore({ path: graphDbPath, mode: 'readwrite' });
    try {
      const tracker = createEchoGraphHmmTracker({ maxSessions: 3 });
      const nowMs = Date.parse('2026-12-02T01:00:00.000Z');

      // 建立话题 A 热度
      tracker.observeTurn({ sessionId: 'sess-shift', text: '硅胶发泡工艺的辊压间隙', metaDb: meta.db, graphDb: graph.db, nowMs });
      const rA2 = tracker.observeTurn({ sessionId: 'sess-shift', text: '邵氏硬度偏高与热收缩率控制', metaDb: meta.db, graphDb: graph.db, nowMs: nowMs + 1000 });
      assert.ok(rA2.pushed && rA2.pushed.session === 'session-silicone-lab');

      // 突然切换到完全无关的话题 B（Rust 反向代理）
      const rB1 = tracker.observeTurn({
        sessionId: 'sess-shift',
        text: '换个话题，看一下 Rust 内核本地反向代理模块',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: nowMs + 2000,
      });
      assert.equal(rB1.topicShifted, true, '切换到 Rust 话题必须触发 topicShifted=true');
      assert.ok(rB1.reclaimedCount > 0, '话题切换必须立即回收低于底线的旧话题节点，实际 ' + rB1.reclaimedCount);
      assert.equal(rB1.pushed, null, '新话题第 1 轮尚未累积达标，且绝不残留推送旧话题');

      const stAfterShift = tracker.getSessionState('sess-shift');
      assert.equal(stAfterShift.topicShifts, 1);
      assert.ok(stAfterShift.totalReclaimedNodes > 0);
      // 任何残留的旧话题节点权重都已被大幅衰减（<= 0.20）并标记 shiftedOut
      for (const hn of stAfterShift.hotNodes) {
        if (hn.session === 'session-silicone-lab') {
          assert.equal(hn.shiftedOut, true);
          assert.ok(hn.ephemeralWeight < 0.25, '旧话题节点应被急速回收衰减: ' + hn.ephemeralWeight);
        }
      }

      // 话题 B 第 2 轮推进 → 干净触发话题 B 自己的 Top-1 推送！
      const rB2 = tracker.observeTurn({
        sessionId: 'sess-shift',
        text: '反向代理的 LRU 缓存命中率怎么调优和冷槽位淘汰',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: nowMs + 3000,
      });
      assert.equal(rB2.topicShifted, false);
      assert.ok(rB2.pushed && rB2.pushed.session === 'session-rust-proxy', '新话题应独立累积并推送话题 B 节点');
      assert.ok(rB2.pushed.reasoningTrace.every((step) => step.ptr.includes('session-rust-proxy')), '新话题推理链不应混入旧话题残留');

      // 测试 echoGraphSearch 叠加会话级临时权重且不改 gn.calls
      const ewMap = tracker.getEphemeralWeightsMap('sess-shift');
      assert.ok(ewMap.size > 0);
      const gPlain = echoGraphSearch(meta.db, graph.db, '反向代理', { limit: 5, nowMs: nowMs + 3000 });
      const gBoost = echoGraphSearch(meta.db, graph.db, '反向代理', { limit: 5, nowMs: nowMs + 3000, ephemeralWeights: ewMap });
      assert.equal(gPlain.ok, true);
      assert.equal(gBoost.ok, true);
      assert.ok(gBoost.results[0].score > gPlain.results[0].score, '叠加临时权重后图检索综合分应温和抬升');
      assert.ok(gBoost.results[0].ephemeralWeight > 0);
      assert.equal(Number(graph.db.prepare('SELECT SUM(calls) AS s FROM gn').get().s), 0, 'echoGraphSearch 绝不写入 gn.calls');

      // 测试 maxSessions LRU 上限与 pruneIdleSessions 空闲回收
      tracker.observeTurn({ sessionId: 'sess-2', text: '辊压', metaDb: meta.db, graphDb: graph.db, nowMs: nowMs + 4000 });
      tracker.observeTurn({ sessionId: 'sess-3', text: '缓存', metaDb: meta.db, graphDb: graph.db, nowMs: nowMs + 5000 });
      tracker.observeTurn({ sessionId: 'sess-4', text: '硬度', metaDb: meta.db, graphDb: graph.db, nowMs: nowMs + 6000 });
      assert.equal(tracker.listSessions().count, 3, '超过 maxSessions=3 时应自动 LRU 淘汰最旧会话');
      assert.equal(tracker.getSessionState('sess-shift').exists, false);

      const pruned = tracker.pruneIdleSessions(1500, nowMs + 6000);
      assert.equal(pruned.prunedCount, 1);
      assert.deepEqual(pruned.prunedSessionIds, ['sess-2']);

      const resetRes = tracker.resetSession('sess-3');
      assert.equal(resetRes.existed, true);
      assert.equal(tracker.getSessionState('sess-3').exists, false);
    } finally {
      graph.close();
      meta.close();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('4. handleEchoQueryHttp 全套 HTTP 契约：真实 ECHO 检索与帧库分离 + 图检索 + 原文上下文 + HMM 鉴权闭环', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-echo-http-'));
  const { metaDbPath, graphDbPath } = buildTwoTopicFixture(dir);
  const tracker = createEchoGraphHmmTracker();
  const TEST_TOKEN = 'test-token-echo-hmm-contract';
  const auth = {
    ok(req, url) {
      const h = (req.headers && (req.headers['x-soul-token'] || req.headers.authorization)) || '';
      const val = String(h).replace(/^Bearer\s+/i, '').trim() || String(url.searchParams.get('token') || '').trim();
      return val === TEST_TOKEN;
    },
  };

  // 先验证路由守卫不与既有 /api/echo、/api/echo/authority-view 冲突
  assert.equal(isEchoQueryPath('/api/echo'), false);
  assert.equal(isEchoQueryPath('/api/echo/authority-view'), false);
  assert.equal(isEchoQueryPath('/api/echo/search'), true);
  assert.equal(isEchoQueryPath('/api/echo/graph'), true);
  assert.equal(isEchoQueryPath('/api/echo/open'), true);
  assert.equal(isEchoQueryPath('/api/echo/hmm/state'), true);
  assert.equal(isEchoQueryPath('/api/echo/hmm/observe'), true);
  assert.equal(isEchoQueryPath('/api/echo/hmm/ack'), true);
  assert.equal(isEchoQueryPath('/api/echo/hmm/reset'), true);

  const server = http.createServer(async (req, res) => {
    const handled = await handleEchoQueryHttp(req, res, {
      metaDbPath,
      graphDbPath,
      hmmTracker: tracker,
      auth,
      readonly: false,
    });
    if (!handled) {
      res.writeHead(404, { 'Content-Type': 'application/json; charset=utf-8' });
      res.end(JSON.stringify({ ok: false, error: 'not-handled' }));
    }
  });

  const port = await pickFreePort();
  await new Promise((resolve) => server.listen(port, '127.0.0.1', resolve));

  try {
    // 4a. GET /api/echo/search —— 真走 echo_words_fts / echo_summaries_fts，绝不拿 frame_fts 冒充！
    const checkFrame = openMetaStore({ path: metaDbPath, mode: 'readonly' });
    try {
      const frameHits = checkFrame.search('FRAME_ONLY_SENTINEL_令牌');
      assert.equal(frameHits.results.length, 1, '前提核实：哨兵词确实存在于 frame_fts 帧库');
    } finally {
      checkFrame.close();
    }

    const rSentinel = await httpReq(port, 'GET', '/api/echo/search?q=' + encodeURIComponent('FRAME_ONLY_SENTINEL_令牌'));
    assert.equal(rSentinel.status, 200);
    assert.equal(rSentinel.json.ok, true);
    assert.equal(rSentinel.json.engine, 'echo-fts');
    assert.equal(rSentinel.json.results.length, 0, '/api/echo/search 绝不能命中仅在 frame_fts 里的记录');

    // 4a-0. P0 回归锁定：clampInt(null/''/0/负数) 不得把默认 limit 夹成 1，且 min=0 允许显式传 '0'
    assert.equal(clampInt(null, 20, 1, 100), 20);
    assert.equal(clampInt(undefined, 10, 1, 50), 10);
    assert.equal(clampInt('', 20, 1, 100), 20);
    assert.equal(clampInt('   ', 20, 1, 100), 20);
    assert.equal(clampInt('abc', 20, 1, 100), 20);
    assert.equal(clampInt('0', 20, 1, 100), 20);
    assert.equal(clampInt('-5', 20, 1, 100), 20);
    assert.equal(clampInt('12', 20, 1, 100), 12);
    assert.equal(clampInt('999', 20, 1, 100), 100);
    assert.equal(clampInt(null, 3, 0, 10), 3);
    assert.equal(clampInt('', 3, 0, 10), 3);
    assert.equal(clampInt('0', 3, 0, 10), 0);

    // 不传 limit 请求 /api/echo/search：必须返回全部多条命中（3 条 words + 1 条 summary = 4），绝不静默截断成 1 条
    const rDefaultAll = await httpReq(port, 'GET', '/api/echo/search?q=' + encodeURIComponent('辊压'));
    assert.equal(rDefaultAll.status, 200);
    assert.equal(rDefaultAll.json.ok, true);
    assert.equal(rDefaultAll.json.counts.words, 3, '不传 limit 时 words 应返回全部 3 条命中');
    assert.equal(rDefaultAll.json.counts.summaries, 1, '不传 limit 时 summaries 应返回全部 1 条命中');
    assert.equal(rDefaultAll.json.counts.total, 4, '不传 limit 时 total 必须等于全部命中数 4（> 1）');
    assert.equal(rDefaultAll.json.results.length, 4, '不传 limit 时 results.length 必须等于全部命中数 4（> 1）');

    for (const badLimit of ['', '0', '-3', 'abc']) {
      const rFallback = await httpReq(
        port,
        'GET',
        '/api/echo/search?q=' + encodeURIComponent('辊压') + '&surface=words&limit=' + encodeURIComponent(badLimit),
      );
      assert.equal(rFallback.status, 200);
      assert.equal(rFallback.json.counts.total, 3, `limit=${JSON.stringify(badLimit)} 应回退默认并返回全部 3 条`);
      assert.equal(rFallback.json.results.length, 3);
    }

    const rWords = await httpReq(port, 'GET', '/api/echo/search?q=' + encodeURIComponent('辊压') + '&surface=words&limit=10');
    assert.equal(rWords.status, 200);
    assert.equal(rWords.json.ok, true);
    assert.equal(rWords.json.engine, 'echo-fts');
    assert.ok(rWords.json.counts.words >= 3);
    assert.equal(rWords.json.counts.summaries, 0);
    assert.ok(rWords.json.results.every((x) => x.surface === 'words' && x.ptr.startsWith('log:')));

    const rBoth = await httpReq(port, 'GET', '/api/echo/search?q=' + encodeURIComponent('热收缩') + '&surface=both&limit=10');
    assert.equal(rBoth.status, 200);
    assert.ok(rBoth.json.counts.words >= 2);
    assert.equal(rBoth.json.counts.summaries, 1);
    assert.ok(rBoth.json.results.some((x) => x.surface === 'summaries' && x.ptr === 'idx:cmp-silicone-01'));

    const rBadSurf = await httpReq(port, 'GET', '/api/echo/search?q=x&surface=frames');
    assert.equal(rBadSurf.status, 400);
    assert.equal(rBadSurf.json.code, 'INVALID_INPUT');

    // 4b. GET /api/echo/graph —— 不传 limit 时必须返回全部多条命中（> 1），绝不再被 clampInt(null) 截断成 1 条
    const rGraphDefault = await httpReq(port, 'GET', '/api/echo/graph?q=' + encodeURIComponent('硅胶发泡'));
    assert.equal(rGraphDefault.status, 200);
    assert.equal(rGraphDefault.json.ok, true);
    assert.equal(rGraphDefault.json.engine, 'echo-graph');
    assert.ok(rGraphDefault.json.results.length >= 2, '不传 limit 时 /api/echo/graph 必须返回多条命中，实际 ' + rGraphDefault.json.results.length);

    const rGraph = await httpReq(port, 'GET', '/api/echo/graph?q=' + encodeURIComponent('硅胶发泡') + '&limit=5');
    assert.equal(rGraph.status, 200);
    assert.equal(rGraph.json.ok, true);
    assert.equal(rGraph.json.engine, 'echo-graph');
    assert.equal(rGraph.json.graphReady, true);
    assert.ok(rGraph.json.results.length >= 2);
    assert.ok(rGraph.json.results.every((x) => typeof x.ptr === 'string' && typeof x.edgeWeight === 'number'));
    assert.ok(rGraph.json.results.some((x) => typeof x.snippet === 'string' && x.snippet.includes('硅胶')));

    // 4c. GET /api/echo/open —— 真调 echoOpen + 缺省 context=3 vs 显式 context=0 + ack 鉴权守护
    const rOpenDefaultCtx = await httpReq(port, 'GET', '/api/echo/open?ptr=' + encodeURIComponent('log:session-silicone-lab#seq=3'));
    assert.equal(rOpenDefaultCtx.status, 200);
    assert.equal(rOpenDefaultCtx.json.ok, true);
    assert.equal(rOpenDefaultCtx.json.context.before.length, 2, '不传 context 时默认半径 3 应返回前 2 条邻居，而非 0');
    assert.equal(rOpenDefaultCtx.json.context.after.length, 1, '不传 context 时默认半径 3 应返回后 1 条邻居，而非 0');

    const rOpenZeroCtx = await httpReq(port, 'GET', '/api/echo/open?ptr=' + encodeURIComponent('log:session-silicone-lab#seq=3') + '&context=0');
    assert.equal(rOpenZeroCtx.status, 200);
    assert.equal(rOpenZeroCtx.json.context.before.length, 0, '显式传 context=0 必须合法返回 0 条邻居');
    assert.equal(rOpenZeroCtx.json.context.after.length, 0, '显式传 context=0 必须合法返回 0 条邻居');

    const rOpenWord = await httpReq(port, 'GET', '/api/echo/open?ptr=' + encodeURIComponent('log:session-silicone-lab#seq=3') + '&context=2');
    assert.equal(rOpenWord.status, 200);
    assert.equal(rOpenWord.json.ok, true);
    assert.equal(rOpenWord.json.kind, 'word');
    assert.ok(rOpenWord.json.word.text.includes('热收缩率超标'));
    assert.equal(rOpenWord.json.context.before.length, 2);
    assert.equal(rOpenWord.json.context.after.length, 1);

    const rOpenSum = await httpReq(port, 'GET', '/api/echo/open?ptr=' + encodeURIComponent('idx:cmp-silicone-01'));
    assert.equal(rOpenSum.status, 200);
    assert.equal(rOpenSum.json.kind, 'summary');
    assert.equal(rOpenSum.json.opensFrame, false);
    assert.deepEqual(rOpenSum.json.srcSeqs, [1, 2, 3, 4]);

    // 未鉴权带 ack=1 时跳过写入，保证无鉴权 GET 绝不写库
    const rOpenUnauthAck = await httpReq(port, 'GET', '/api/echo/open?ptr=' + encodeURIComponent('log:session-silicone-lab#seq=3') + '&ack=1');
    assert.equal(rOpenUnauthAck.status, 200);
    assert.equal(rOpenUnauthAck.json.acknowledged, false);
    assert.equal(rOpenUnauthAck.json.ackSkipped, 'human-confirmation-required');

    // 4d. POST /api/echo/hmm/* 鉴权拦截 + 完整 observe → state → graph boost → ack → reset 闭环
    const rNoAuth = await httpReq(port, 'POST', '/api/echo/hmm/observe', { body: { sessionId: 'http-s1', text: '辊压' } });
    assert.equal(rNoAuth.status, 401);
    assert.equal(rNoAuth.json.code, 'AUTH_REQUIRED');

    const authHeaders = { 'x-soul-token': TEST_TOKEN };
    const obs1 = await httpReq(port, 'POST', '/api/echo/hmm/observe', {
      headers: authHeaders,
      body: { sessionId: 'http-s1', text: '硅胶发泡工艺的辊压参数设定' },
    });
    assert.equal(obs1.status, 200);
    assert.equal(obs1.json.pushed, null);

    const obs2 = await httpReq(port, 'POST', '/api/echo/hmm/observe', {
      headers: authHeaders,
      body: { sessionId: 'http-s1', text: '邵氏硬度偏高与二次硫化热收缩率异常' },
    });
    assert.equal(obs2.status, 200);
    assert.ok(obs2.json.pushed && obs2.json.pushed.ptr, 'HTTP 第 2 轮应触发 Top-1 主动推送');
    assert.ok(Array.isArray(obs2.json.pushed.reasoningTrace) && obs2.json.pushed.reasoningTrace.length >= 2);

    const stateRes = await httpReq(port, 'GET', '/api/echo/hmm/state?session=http-s1');
    assert.equal(stateRes.status, 200);
    assert.equal(stateRes.json.exists, true);
    assert.equal(stateRes.json.totalPushes, 1);
    assert.ok(stateRes.json.hotNodes.length > 0);

    // /api/echo/graph 带 session=http-s1 自动融合该会话的 HMM 临时权重
    const gWithHmm = await httpReq(port, 'GET', '/api/echo/graph?q=' + encodeURIComponent('硬度') + '&session=http-s1');
    assert.equal(gWithHmm.status, 200);
    assert.ok(gWithHmm.json.hmmActiveNodes > 0);
    assert.ok(gWithHmm.json.results.some((x) => typeof x.ephemeralWeight === 'number' && x.ephemeralWeight > 0));

    // POST /api/echo/hmm/ack 精准写入 gn.calls + 1
    const ackRes = await httpReq(port, 'POST', '/api/echo/hmm/ack', {
      headers: authHeaders,
      body: { sessionId: 'http-s1', ptr: obs2.json.pushed.ptr, verifiedHumanAction: true },
    });
    assert.equal(ackRes.status, 200);
    assert.equal(ackRes.json.ok, true);
    assert.equal(ackRes.json.acknowledged, true);
    assert.equal(ackRes.json.updated, 1);

    // 核实 echo-graph.db 真实计数
    const gCheck = openMetaStore({ path: graphDbPath, mode: 'readonly' });
    try {
      const c = gCheck.db.prepare('SELECT calls FROM gn WHERE sid = ? AND node_id = ?').get(obs2.json.pushed.sid, obs2.json.pushed.nodeId).calls;
      assert.equal(Number(c), 1);
    } finally {
      gCheck.close();
    }

    // POST /api/echo/hmm/reset 立即清空会话临时权重
    const resetRes = await httpReq(port, 'POST', '/api/echo/hmm/reset', {
      headers: authHeaders,
      body: { sessionId: 'http-s1' },
    });
    assert.equal(resetRes.status, 200);
    assert.equal(resetRes.json.existed, true);
    const stateAfterReset = await httpReq(port, 'GET', '/api/echo/hmm/state?session=http-s1');
    assert.equal(stateAfterReset.json.exists, false);
    assert.equal(stateAfterReset.json.activeNodeCount, 0);
  } finally {
    await new Promise((resolve) => server.close(resolve));
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('5. 无库降级安全（无 500 崩溃、无本机路径泄漏）与跨平台 ONNX 绑定报错分类', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-echo-missing-'));
  const missingMeta = path.join(dir, 'nope-meta.sqlite');
  const server = http.createServer(async (req, res) => {
    await handleEchoQueryHttp(req, res, { metaDbPath: missingMeta, graphDbPath: path.join(dir, 'nope-graph.db') });
  });
  const port = await pickFreePort();
  await new Promise((resolve) => server.listen(port, '127.0.0.1', resolve));
  try {
    const r = await httpReq(port, 'GET', '/api/echo/search?q=' + encodeURIComponent('测试'));
    assert.equal(r.status, 503);
    assert.equal(r.json.ok, false);
    assert.equal(r.json.code, 'ECHO_INDEX_MISSING');
    assert.equal(r.json.degraded, true);
    assert.ok(!r.text.includes(dir), 'HTTP 错误响应绝不能泄漏本机绝对路径');
    assert.equal(fs.existsSync(missingMeta), false, '只读探测绝不能建出空数据库文件');
  } finally {
    await new Promise((resolve) => server.close(resolve));
    fs.rmSync(dir, { recursive: true, force: true });
  }

  // 跨平台 ONNX 绑定报错分类验证
  const rawErr = Object.assign(
    new Error("Cannot find module '../bin/napi-v6/linux/x64/onnxruntime_binding.node'"),
    { code: 'MODULE_NOT_FOUND' }
  );
  const classified = classifyOnnxLoadError(rawErr, { platform: 'linux', arch: 'x64' });
  assert.equal(classified.code, 'MODEL_PLATFORM_UNSUPPORTED');
  assert.equal(classified.platform, 'linux');
  assert.equal(classified.arch, 'x64');
  assert.match(classified.message, /win32\/x64/);
  assert.match(classified.message, /FTS|图记忆/);

  const unrelated = new Error('MODEL_FINGERPRINT_MISMATCH:modelSha256');
  assert.equal(classifyOnnxLoadError(unrelated, { platform: 'linux', arch: 'x64' }), unrelated);

  // 通过 createBgeEmbedder 注入触发原样绑定错误的 pipelineFactory，验证向外抛出 MODEL_PLATFORM_UNSUPPORTED
  const mDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-embed-plat-'));
  try {
    const w = Buffer.from('synthetic-weights');
    const tok = Buffer.from('{}');
    const cfg = Buffer.from('{}');
    fs.mkdirSync(path.join(mDir, 'onnx'), { recursive: true });
    fs.writeFileSync(path.join(mDir, 'onnx', 'model_quantized.onnx'), w);
    fs.writeFileSync(path.join(mDir, 'tokenizer.json'), tok);
    fs.writeFileSync(path.join(mDir, 'config.json'), cfg);
    const fp = buildModelFingerprint({ modelDir: mDir, modelBytes: w, tokenizerBytes: tok, configBytes: cfg, transformersVersion: '4.3.2' });
    await assert.rejects(
      () => createBgeEmbedder({
        modelDir: mDir,
        expectedModelFingerprint: fp,
        transformersVersion: '4.3.2',
        platform: 'darwin',
        arch: 'arm64',
        pipelineFactory: async () => { throw rawErr; },
      }),
      (err) => err && err.code === 'MODEL_PLATFORM_UNSUPPORTED' && /darwin\/arm64/.test(err.message)
    );
  } finally {
    fs.rmSync(mDir, { recursive: true, force: true });
  }

  // ackGraphCalls 在空句柄下安全降级不抛错
  const safeAck = ackGraphCalls(null, 'sid-x', ['w:0'], { verifiedHumanAction: true });
  assert.equal(safeAck.ok, false);
  assert.equal(safeAck.code, 'GRAPH_UNAVAILABLE');
  assert.equal(safeAck.updated, 0);
});
