import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';

import { openMetaStore, buildSearchText } from '../src/db/index.mjs';
import {
  GRAPH_WEIGHTS,
  GRAPH_EDGE_WEIGHTS,
  MO_GRAPH_SID,
  ensureGraphSchema,
  encodeEdgeTarget,
  decodeEdgeTarget,
  recordGraphNoiseDamping,
  getGraphTopologySample,
} from '../src/db/echo-graph.mjs';
import {
  extractStrongEntities,
  buildEchoGraphBridges,
  enrichEchoGraphFiles,
} from '../src/db/echo-graph-builder.mjs';
import { createEchoGraphHmmTracker } from '../src/db/echo-graph-hmm.mjs';
import { createHmmActiveDispatcher } from '../src/organs/hmm-active-dispatcher.mjs';
import { createLedgerService, SYSTEM_SEED_SESSION_ID } from '../src/organs/ledger-service.mjs';
import {
  handleEchoQueryHttp,
  isEchoQueryPath,
  ECHO_QUERY_ROUTES,
} from '../src/web/echo-query-http.mjs';

const sha256 = (text) => createHash('sha256').update(String(text), 'utf8').digest('hex');

function float32Blob(arr) {
  const f32 = new Float32Array(arr);
  return Buffer.from(f32.buffer, f32.byteOffset, f32.byteLength);
}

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
      timeout: 6000,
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
 * 构造隔离的跨平台双源（DSH ⇄ Antigravity）真实 meta.sqlite + echo-graph.db 固件：
 *   - 源 A（echo-src-dsh, namespace='log'）
 *   - 源 B（echo-src-antigravity, namespace='v4log'）
 *   - 内置 mo_ledger 记录、echo_vector_models + echo_word_vectors / echo_word_windows、
 *     以及含共享强工程实体的跨会话/跨平台词节点。
 */
function buildCrossPlatformFixture(rootDir) {
  const metaDbPath = path.join(rootDir, 'meta.sqlite');
  const graphDbPath = path.join(rootDir, 'echo-graph.db');
  const sidA = 'echo-src-dsh';
  const sidB = 'echo-src-antigravity';
  const modelKey = sha256('synth-bge-model-v20');
  const baseTime = Date.parse('2026-12-01T10:00:00.000Z');
  const nowIso = '2026-12-02T12:00:00.000Z';

  // 4 维单位向量：主题 X（星图渲染）方向 ~[1,0,0,0]，主题 Y（加密同步）方向 ~[0,1,0,0]，无关噪声 ~[0,0,1,0]
  const vecTopicX_A = [0.99, 0.12, 0.05, 0.02]; // cos ~ 0.993 with vecTopicX_B
  const vecTopicX_B = [0.98, 0.16, 0.08, 0.03];
  const vecTopicX_B2 = [0.97, 0.18, 0.12, 0.04]; // 另一条跨平台高相似
  const vecTopicY_A = [0.04, 0.99, 0.06, 0.02];
  const vecNoise = [0.01, 0.02, 0.99, 0.05];

  const wordsA = [
    {
      wordOrd: 0,
      session: 'dsh-sess-gpu',
      seq: 1,
      t: new Date(baseTime + 1000).toISOString(),
      text: '在 DSH 排查星河渲染管线：StarfieldRenderer 与 echo-graph-builder.mjs 需要对接 WebGPU 顶点缓冲。',
      vec: vecTopicX_A,
    },
    {
      wordOrd: 1,
      session: 'dsh-sess-gpu',
      seq: 2,
      t: new Date(baseTime + 2000).toISOString(),
      text: '普通相邻上下文节点，仅记录一次临时日志排查步骤。',
      vec: vecNoise,
    },
    {
      wordOrd: 2,
      session: 'dsh-sess-sync',
      seq: 1,
      t: new Date(baseTime + 3000).toISOString(),
      text: '排查跨进程锁冲突：meta_write_lock 与 EchoGraphHmmTracker 在并发写入时触发重试。',
      vec: vecTopicY_A,
    },
    {
      wordOrd: 3,
      session: 'dsh-sess-noise',
      seq: 1,
      t: new Date(baseTime + 4000).toISOString(),
      text: '无关的咖啡机清洗与日常闲聊备忘，不涉及工程模块。',
      vec: [0.0, 0.0, 0.05, 0.998],
    },
  ];

  const wordsB = [
    {
      wordOrd: 0,
      session: 'agy-sess-3d',
      seq: 1,
      t: new Date(baseTime + 5000).toISOString(),
      text: 'Antigravity 端实测确认：StarfieldRenderer 配合 echo-graph-builder.mjs 的 WebGPU 实例化绘制稳定 60FPS。',
      vec: vecTopicX_B,
    },
    {
      wordOrd: 1,
      session: 'agy-sess-3d',
      seq: 2,
      t: new Date(baseTime + 6000).toISOString(),
      text: 'Antigravity 星河拓扑进一步优化了跨平台节点发光脉冲与帧率预算。',
      vec: vecTopicX_B2,
    },
    {
      wordOrd: 2,
      session: 'agy-sess-lock',
      seq: 1,
      t: new Date(baseTime + 7000).toISOString(),
      text: '在 Antigravity 复现了 meta_write_lock 与 EchoGraphHmmTracker 锁等待并补齐了退避逻辑。',
      vec: [0.05, 0.98, 0.12, 0.03],
    },
  ];

  const meta = openMetaStore({ path: metaDbPath, mode: 'readwrite' });
  try {
    meta.migrate();
    const db = meta.db;

    const insSource = db.prepare(
      'INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)' +
      ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
    );
    insSource.run(sidA, '/synthetic/dsh/echo/index', 'v1', 'log', 1, 'committed', 4, JSON.stringify({ seq: 4 }), wordsA.length, 0, 0, sha256('src-a'), 1024, nowIso, nowIso, 'v20-test');
    insSource.run(sidB, '/synthetic/antigravity/echo/index', 'v1', 'v4log', 1, 'committed', 3, JSON.stringify({ seq: 3 }), wordsB.length, 0, 0, sha256('src-b'), 1024, nowIso, nowIso, 'v20-test');

    const insWord = db.prepare(
      'INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)' +
      ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
    );
    const insWordFts = db.prepare(
      'INSERT INTO echo_words_fts (search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?)'
    );

    const writeWords = (sid, list) => {
      for (const w of list) {
        const hash = sha256(w.text);
        w.hash = hash;
        insWord.run(sid, w.wordOrd, w.wordOrd + 1, w.t, w.session, 'ws', w.seq, w.seq, 'synth.jsonl', 'assistant', 'chat', Array.from(w.text).length, 0, w.text, hash, 'dialogue');
        insWordFts.run(buildSearchText(w.text).searchText, w.text, sid, w.wordOrd, w.session, w.seq);
      }
    };
    writeWords(sidA, wordsA);
    writeWords(sidB, wordsB);

    // 注册向量模型：源 A 写 echo_word_vectors，源 B 写 echo_word_windows（同时验证双向量表跨平台统一桥接！）
    db.prepare(
      'INSERT INTO echo_vector_models (model_key,model_id,model_revision,model_sha256,tokenizer_spec,preprocess_spec,pooling_spec,normalize,dimension,max_seq_length,spec_sha256,created_at)' +
      ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?)'
    ).run(modelKey, 'bge-small-synth', 'rev1', sha256('weights'), 'tok', 'pre', 'cls', 1, 4, 512, sha256('spec'), nowIso);

    const insWordVec = db.prepare(
      'INSERT INTO echo_word_vectors (echo_source_id,word_ord,model_key,source_content_hash,vector_dimension,vector_blob,vector_sha256,created_at)' +
      ' VALUES (?,?,?,?,?,?,?,?)'
    );
    for (const w of wordsA) {
      const blob = float32Blob(w.vec);
      insWordVec.run(sidA, w.wordOrd, modelKey, w.hash, 4, blob, sha256(blob), nowIso);
    }

    const insWinVec = db.prepare(
      'INSERT INTO echo_word_windows (echo_source_id,word_ord,window_ord,model_key,char_start,char_end,window_text_sha256,source_content_hash,vector_dimension,vector_blob,vector_sha256,created_at)' +
      ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?)'
    );
    for (const w of wordsB) {
      const blob = float32Blob(w.vec);
      insWinVec.run(sidB, w.wordOrd, 0, modelKey, 0, Math.max(1, w.text.length), sha256(w.text), w.hash, 4, blob, sha256(blob), nowIso);
    }

    // 写入 1 条《墨》fact 锚点，ref 指向 DSH 节点，正文关键词同时覆盖 DSH 与 Antigravity 的 StarfieldRenderer + WebGPU
    meta.appendLedger(
      {
        type: 'fact',
        text: 'StarfieldRenderer 与 echo-graph-builder.mjs 的 WebGPU 星河渲染管线已在 DSH 与 Antigravity 双端稳定跑通 60FPS',
        ref: 'log:dsh-sess-gpu#seq=1',
        feel: '跨端打通星图非常顺畅',
        t: nowIso,
      },
      { sessionId: SYSTEM_SEED_SESSION_ID }
    );
  } finally {
    meta.close();
  }

  // 初始化只有基础节点与同会话 adjacent 边的旧版 echo-graph.db（跨平台边为 0）
  const graph = openMetaStore({ path: graphDbPath, mode: 'readwrite' });
  try {
    ensureGraphSchema(graph.db);
    const insNode = graph.db.prepare('INSERT INTO gn (sid, node_id, kind, session, seq, t_ms, calls) VALUES (?,?,?,?,?,?,0)');
    for (const w of wordsA) insNode.run(sidA, 'w:' + w.wordOrd, 'word', w.session, w.seq, Date.parse(w.t));
    for (const w of wordsB) insNode.run(sidB, 'w:' + w.wordOrd, 'word', w.session, w.seq, Date.parse(w.t));
    const insEdge = graph.db.prepare('INSERT INTO ge (sid, src, dst, kind, weight) VALUES (?,?,?,?,?)');
    insEdge.run(sidA, 'w:0', 'w:1', 'adjacent', 1.0);
    insEdge.run(sidB, 'w:0', 'w:1', 'adjacent', 1.0);
  } finally {
    graph.close();
  }

  return { metaDbPath, graphDbPath, sidA, sidB, modelKey };
}

test('1. 三类异构桥边构建（mo_anchor / semantic_bridge / co_entity）与跨平台连通 + 幂等 + 只读 0 写盘', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v20-build-'));
  try {
    const { metaDbPath, graphDbPath, sidA, sidB } = buildCrossPlatformFixture(dir);

    // 1a. 强实体提取器校验：单路径不自凑 >=2，且正确识别文件/CamelCase/snake_case/专名
    const ents = extractStrongEntities('修复 src/db/echo-graph-builder.mjs 中的 StarfieldRenderer 与 meta_write_lock（WebGPU）');
    assert.ok(ents.some((e) => e.includes('echo-graph-builder.mjs')));
    assert.ok(ents.some((e) => e.includes('starfieldrenderer')));
    assert.ok(ents.some((e) => e.includes('meta_write_lock')));
    assert.ok(ents.some((e) => e.includes('webgpu')));
    const singlePathEnts = extractStrongEntities('只提了一个路径 src/db/echo-graph-builder.mjs 没别的');
    assert.equal(singlePathEnts.length, 1, '单个路径绝不能拆成 2 个实体自凑 >=2 门槛');

    // 1b. readonly 模式硬拒 SOUL_READONLY 且严格 0 写盘
    const sizeBefore = fs.statSync(graphDbPath).size;
    const roRes = enrichEchoGraphFiles({ metaDbPath, graphDbPath, readonly: true });
    assert.equal(roRes.ok, false);
    assert.equal(roRes.code, 'SOUL_READONLY');
    assert.equal(roRes.written, false);
    assert.equal(fs.statSync(graphDbPath).size, sizeBefore);

    // 1c. dryRun 模式只计算不写盘
    const dryRes = enrichEchoGraphFiles({ metaDbPath, graphDbPath, dryRun: true });
    assert.equal(dryRes.ok, true);
    assert.equal(dryRes.dryRun, true);
    assert.equal(dryRes.written, false);
    assert.ok(dryRes.moAnchor.edgesUpserted > 0);
    assert.ok(dryRes.semanticBridge.edgesUpserted > 0);
    assert.ok(dryRes.coEntity.edgesUpserted > 0);

    const checkDry = openMetaStore({ path: graphDbPath, mode: 'readonly' });
    try {
      const nonAdjAfterDry = checkDry.db.prepare("SELECT COUNT(*) AS n FROM ge WHERE kind != 'adjacent'").get().n;
      assert.equal(Number(nonAdjAfterDry), 0, 'dryRun 期间绝不向 echo-graph.db 写入任何桥边');
    } finally {
      checkDry.close();
    }

    // 1d. 真实执行三类桥边增量构建
    const built = enrichEchoGraphFiles({ metaDbPath, graphDbPath, maxSemanticNodes: 200 });
    assert.equal(built.ok, true);
    assert.equal(built.written, true);
    assert.ok(built.moAnchor.nodesUpserted >= 1, '应注册 mo:1 恒星节点');
    assert.ok(built.moAnchor.edgesUpserted >= 2, '应建立双向 mo_anchor 边');
    assert.ok(built.semanticBridge.crossPlatformEdges >= 2, '应打通源 A ⇄ 源 B 跨平台 semantic_bridge 边');
    assert.ok(built.coEntity.crossPlatformEdges >= 2, '应打通源 A ⇄ 源 B 跨平台 co_entity 边');
    assert.ok(built.totals.crossPlatformEdges >= 6);

    // 核验 echo-graph.db 真实落库数据与边权规范
    const g = openMetaStore({ path: graphDbPath, mode: 'readwrite' });
    try {
      const moNode = g.db.prepare("SELECT * FROM gn WHERE sid = 'mo' AND node_id = 'mo:1'").get();
      assert.ok(moNode && moNode.kind === 'mo', 'gn 中必须存在 kind=mo 的恒星节点 mo:1');

      const moEdges = g.db.prepare("SELECT * FROM ge WHERE kind = 'mo_anchor'").all();
      assert.ok(moEdges.length >= 4, 'mo_anchor 应包含双向边连接双平台，实际 ' + moEdges.length);
      assert.ok(moEdges.every((e) => Math.abs(Number(e.weight) - 0.90) < 1e-4), 'mo_anchor 边权应为 0.90');

      const semEdges = g.db.prepare("SELECT * FROM ge WHERE kind = 'semantic_bridge'").all();
      assert.ok(semEdges.length >= 2);
      assert.ok(semEdges.every((e) => Number(e.weight) >= 0.78 && Number(e.weight) <= 1.0), 'semantic_bridge 边权应等于余弦相似度 >= 0.78');
      assert.ok(semEdges.some((e) => e.sid === sidA && decodeEdgeTarget(e.sid, e.dst).sid === sidB), '应存在 DSH -> Antigravity 语义桥');
      assert.ok(semEdges.some((e) => e.sid === sidB && decodeEdgeTarget(e.sid, e.dst).sid === sidA), '应存在 Antigravity -> DSH 反向语义桥');
      // 噪声节点（w:3）不应连到高相似语义桥
      assert.ok(!semEdges.some((e) => e.sid === sidA && e.src === 'w:3'), '低余弦相似度噪声节点不应建 semantic_bridge');

      const coEdges = g.db.prepare("SELECT * FROM ge WHERE kind = 'co_entity'").all();
      assert.ok(coEdges.length >= 2);
      assert.ok(coEdges.every((e) => Math.abs(Number(e.weight) - 0.42) < 1e-4), 'co_entity 初始边权应为 0.42');
      assert.ok(coEdges.some((e) => e.sid === sidA && e.src === 'w:2' && decodeEdgeTarget(e.sid, e.dst).sid === sidB), 'meta_write_lock + EchoGraphHmmTracker 应跨平台连边');

      // 模拟已有 calls=5，验证 forceRebuild 幂等且不抹掉 calls
      g.db.prepare("UPDATE gn SET calls = 5 WHERE sid = 'mo' AND node_id = 'mo:1'").run();
      const totalEdgesBefore = Number(g.db.prepare('SELECT COUNT(*) AS n FROM ge').get().n);
      g.close();

      // 增量再跑一次：水位已齐应自动跳过
      const rerunSkip = enrichEchoGraphFiles({ metaDbPath, graphDbPath });
      assert.equal(rerunSkip.ok, true);
      assert.equal(rerunSkip.moAnchor.skipped, true);
      assert.equal(rerunSkip.semanticBridge.skipped, true);
      assert.equal(rerunSkip.coEntity.skipped, true);

      // 强制重跑：幂等不增冗余边且保留 calls=5
      const rerunForce = enrichEchoGraphFiles({ metaDbPath, graphDbPath, forceRebuild: true });
      assert.equal(rerunForce.ok, true);

      const g2 = openMetaStore({ path: graphDbPath, mode: 'readonly' });
      try {
        const totalEdgesAfter = Number(g2.db.prepare('SELECT COUNT(*) AS n FROM ge').get().n);
        assert.equal(totalEdgesAfter, totalEdgesBefore, '重复构建必须完全幂等不膨胀边数');
        const moCalls = Number(g2.db.prepare("SELECT calls FROM gn WHERE sid = 'mo' AND node_id = 'mo:1'").get().calls);
        assert.equal(moCalls, 5, '增量/重跑绝不能抹除 gn.calls');
      } finally {
        g2.close();
      }
    } finally {
      try { if (!g.closed) g.close(); } catch {}
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('2. HMM 异构边权传导 & 2 跳跨平台召回（源 A 种子 -> 桥边 -> 源 B 目标 + reasoningTrace 跨平台标注）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v20-hmm-xplat-'));
  try {
    // 验证异构边权口径严格对齐规格
    assert.equal(GRAPH_EDGE_WEIGHTS.mo_anchor, 1.25);
    assert.equal(GRAPH_EDGE_WEIGHTS.semantic_bridge, 1.10);
    assert.equal(GRAPH_EDGE_WEIGHTS.block_chain, 0.95);
    assert.equal(GRAPH_EDGE_WEIGHTS.co_entity, 0.72);
    assert.equal(GRAPH_EDGE_WEIGHTS.adjacent, 0.55);
    assert.equal(GRAPH_WEIGHTS.edges.mo_anchor, 1.25);

    const metaDbPath = path.join(dir, 'meta.sqlite');
    const graphDbPath = path.join(dir, 'echo-graph.db');
    const sidA = 'echo-src-dsh';
    const sidB = 'echo-src-antigravity';
    const nowIso = '2026-12-03T08:00:00.000Z';

    // 构造隔离的 2 跳跨平台测试图：
    //   源 A (w:0, 含词「晶体衍射」「精修参数」)
    //     --(adjacent, w=1.0)--> 源 A (w:1, 同会话相邻干扰节点)
    //     --(mo_anchor, w=0.90)--> mo:1 (《墨》恒星锚点) --(mo_anchor, w=0.90)--> 源 B (w:0, 含异词「点阵常数」「残差收敛」, 不被种子直接命中!)
    //     --(semantic_bridge, w=0.92)--> 源 B (w:0)
    // 这样当用户只说源 A 的词「晶体衍射」「精修参数」时：
    //   1) 源 B 的 w:0 只能经异构跨平台边（1 跳 semantic_bridge + 2 跳 mo_anchor）被激活；
    //   2) 源 B 的 w:0 得到的扩散增量必须显著高于源 A 同会话的 adjacent 节点 w:1！
    const meta = openMetaStore({ path: metaDbPath, mode: 'readwrite' });
    try {
      meta.migrate();
      const db = meta.db;
      const insSrc = db.prepare(
        'INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)' +
        ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
      );
      insSrc.run(sidA, '/synthetic/dsh/xplat', 'v1', 'log', 1, 'committed', 2, '{"seq":2}', 2, 0, 0, sha256('xa'), 512, nowIso, nowIso, 'v20');
      insSrc.run(sidB, '/synthetic/antigravity/xplat', 'v1', 'v4log', 1, 'committed', 1, '{"seq":1}', 1, 0, 0, sha256('xb'), 512, nowIso, nowIso, 'v20');

      const insW = db.prepare(
        'INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)' +
        ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
      );
      const insF = db.prepare(
        'INSERT INTO echo_words_fts (search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?)'
      );
      const addWord = (sid, ord, sess, seq, txt) => {
        insW.run(sid, ord, ord + 1, nowIso, sess, 'ws', seq, seq, 'x.jsonl', 'assistant', 'chat', Array.from(txt).length, 0, txt, sha256(txt), 'dialogue');
        insF.run(buildSearchText(txt).searchText, txt, sid, ord, sess, seq);
      };
      addWord(sidA, 0, 'dsh-xrd-01', 1, '晶体衍射实验初始精修参数排查，准备核对晶胞模型。');
      addWord(sidA, 1, 'dsh-xrd-01', 2, '同会话旁白：等待仪器冷却后的空白对照记录。');
      addWord(sidB, 0, 'agy-xrd-99', 1, 'Antigravity 结论：Rietveld 拟合点阵常数与残差收敛最优方案来自 GSAS-II 约束。');

      meta.appendLedger(
        {
          type: 'gain',
          text: '晶体衍射精修结论锚点：Rietveld 点阵常数约束避免发散',
          ref: 'log:dsh-xrd-01#seq=1',
          t: nowIso,
        },
        { sessionId: SYSTEM_SEED_SESSION_ID }
      );
    } finally {
      meta.close();
    }

    const graph = openMetaStore({ path: graphDbPath, mode: 'readwrite' });
    try {
      ensureGraphSchema(graph.db);
      const tMs = Date.parse(nowIso);
      const insN = graph.db.prepare('INSERT INTO gn (sid, node_id, kind, session, seq, t_ms, calls) VALUES (?,?,?,?,?,?,0)');
      insN.run(sidA, 'w:0', 'word', 'dsh-xrd-01', 1, tMs);
      insN.run(sidA, 'w:1', 'word', 'dsh-xrd-01', 2, tMs);
      insN.run(MO_GRAPH_SID, 'mo:1', 'mo', 'mo_ledger', 1, tMs);
      insN.run(sidB, 'w:0', 'word', 'agy-xrd-99', 1, tMs);

      const insE = graph.db.prepare('INSERT INTO ge (sid, src, dst, kind, weight) VALUES (?,?,?,?,?)');
      // 同会话 adjacent 边
      insE.run(sidA, 'w:0', 'w:1', 'adjacent', 1.0);
      // 2 跳跨平台 mo_anchor 链：sidA w:0 -> mo:1 -> sidB w:0
      insE.run(sidA, 'w:0', encodeEdgeTarget(sidA, MO_GRAPH_SID, 'mo:1'), 'mo_anchor', 0.90);
      insE.run(MO_GRAPH_SID, 'mo:1', encodeEdgeTarget(MO_GRAPH_SID, sidB, 'w:0'), 'mo_anchor', 0.90);
      // 1 跳跨平台 semantic_bridge 边：sidA w:0 -> sidB w:0
      insE.run(sidA, 'w:0', encodeEdgeTarget(sidA, sidB, 'w:0'), 'semantic_bridge', 0.92);
    } finally {
      graph.close();
    }

    const metaRo = openMetaStore({ path: metaDbPath, mode: 'readonly' });
    const graphRo = openMetaStore({ path: graphDbPath, mode: 'readonly' });
    try {
      const tracker = createEchoGraphHmmTracker({ pushThreshold: 0.50, minTurnsForPush: 2, enableFastTrack: false, seedBoost: 0.36, stayDecay: 0.82 });
      const baseMs = Date.parse('2026-12-03T09:00:00.000Z');

      // 第 1 轮：只提源 A 词项
      const r1 = tracker.observeTurn({
        sessionId: 'sess-xplat',
        text: '核对晶体衍射实验的初始精修参数',
        metaDb: metaRo.db,
        graphDb: graphRo.db,
        nowMs: baseMs,
      });
      assert.equal(r1.ok, true);
      const candB1 = r1.topCandidates.find((c) => c.sid === sidB && c.nodeId === 'w:0');
      const candAdj1 = r1.topCandidates.find((c) => c.sid === sidA && c.nodeId === 'w:1');
      assert.ok(candB1, '仅提源 A 关键词即应通过跨平台桥边激活源 B 节点');
      assert.ok(candAdj1, '同会话 adjacent 节点也应被激活');
      assert.ok(
        candB1.ephemeralWeight > candAdj1.ephemeralWeight,
        `异构跨平台桥边权重(${candB1.ephemeralWeight})必须显著压过同会话 adjacent(${candAdj1.ephemeralWeight})`
      );

      // 第 2 轮：话题自然推进至下游概念（点阵常数与残差收敛，完全不复读源 A 词项！）
      // 正是因为第 1 轮跨平台桥边提前激活了源 B 子图，本轮判定为同话题延续（topicShifted=false）并直接胜出推送源 B！
      const r2 = tracker.observeTurn({
        sessionId: 'sess-xplat',
        text: '核对 Rietveld 拟合的点阵常数与残差收敛约束',
        metaDb: metaRo.db,
        graphDb: graphRo.db,
        nowMs: baseMs + 1000,
      });
      assert.equal(r2.ok, true);
      assert.equal(r2.topicShifted, false, '虽全换为源 B 侧下游词项，仍应通过跨平台活跃子图重合识别为同话题延续');
      assert.ok(r2.pushed, '第 2 轮应触发 Top-1 推送');
      assert.equal(r2.pushed.sid, sidB, '最强推送节点应为跨平台汇聚的源 B（Antigravity）节点');
      assert.equal(r2.pushed.crossPlatform, true, '推送对象应标注 crossPlatform=true');
      assert.equal(r2.pushed.crossSession, true, '推送对象应标注 crossSession=true');
      assert.ok(Array.isArray(r2.pushed.reasoningTrace) && r2.pushed.reasoningTrace.length >= 2);
      assert.ok(
        r2.pushed.reasoningTrace.some((s) => s.crossPlatform === true && (s.viaEdge === 'mo_anchor' || s.viaEdge === 'semantic_bridge')),
        'reasoningTrace 必须包含 crossPlatform=true 与跨平台 viaEdge 标注'
      );
      assert.ok(
        r2.pushed.reasoningTrace.some((s) => s.turn === 1 && s.kind === 'seed' && s.sid === sidA),
        'reasoningTrace 必须跨平台回溯到第 1 轮源 A（DSH）触发种子'
      );
      assert.ok(
        r2.pushed.reasoningTrace.some((s) => s.viaEdge === 'mo_anchor' && (s.nodeId === 'mo:1' || s.fromNodeId === 'mo:1')),
        'reasoningTrace 必须可追溯到经 mo:1 的 2 跳 mo_anchor 跨平台推理链'
      );
      assert.ok(typeof r2.pushed.snippet === 'string' && r2.pushed.snippet.includes('Rietveld'));
    } finally {
      graphRo.close();
      metaRo.close();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('3. 无打扰 MCP 增量回执（consumePendingMcpDelta）：loaded/updated 单次消费，held/unloaded 严格返回 null', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v20-mcp-delta-'));
  try {
    const { metaDbPath, graphDbPath } = buildCrossPlatformFixture(dir);
    enrichEchoGraphFiles({ metaDbPath, graphDbPath });

    const meta = openMetaStore({ path: metaDbPath, mode: 'readonly' });
    const graph = openMetaStore({ path: graphDbPath, mode: 'readonly' });
    try {
      const tracker = createEchoGraphHmmTracker({ pushThreshold: 0.65, minTurnsForPush: 2, enableFastTrack: false });
      const dispatcher = createHmmActiveDispatcher({ tracker });
      const baseMs = Date.parse('2026-12-03T10:00:00.000Z');

      // 轮 1（observing）→ 严格 null
      const t1 = await dispatcher.observeAndDeliver({
        sessionId: 'mcp-sess-1',
        text: '排查 StarfieldRenderer 星河渲染管线与 WebGPU 缓冲',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseMs,
      });
      assert.equal(t1.chainAction, 'observing');
      assert.equal(dispatcher.consumePendingMcpDelta('mcp-sess-1'), null, 'observing 态必须返回 null');

      // 轮 2（loaded v1）→ 首次返回紧凑 JSON，二次调用返回 null
      const t2 = await dispatcher.observeAndDeliver({
        sessionId: 'mcp-sess-1',
        text: '继续核对 StarfieldRenderer 在 WebGPU 下的实例化绘制与 60FPS',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseMs + 1000,
      });
      assert.equal(t2.chainAction, 'loaded');
      const d1 = dispatcher.consumePendingMcpDelta('mcp-sess-1');
      assert.ok(d1 && typeof d1 === 'object', '刚进入 loaded 必须返回紧凑增量回执');
      assert.equal(d1.action, 'loaded');
      assert.equal(d1.stageVersion, 1);
      assert.ok(typeof d1.primaryPtr === 'string' && d1.primaryPtr.length > 0);
      assert.equal(dispatcher.consumePendingMcpDelta('mcp-sess-1'), null, '同版本已消费后再次调用必须返回 null');

      // 轮 3 & 轮 4（held 静默驻留）→ 严格返回 null（0 字节不占上下文）且稳定块不变
      const blockV1 = dispatcher.getLoadedChainBlock('mcp-sess-1');
      const t3 = await dispatcher.observeAndDeliver({
        sessionId: 'mcp-sess-1',
        text: '再看一下 WebGPU 渲染帧率细节',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseMs + 2000,
      });
      assert.equal(t3.chainAction, 'held');
      assert.equal(dispatcher.consumePendingMcpDelta('mcp-sess-1'), null, 'held 态必须严格返回 null');
      assert.equal(dispatcher.getLoadedChainBlock('mcp-sess-1'), blockV1);

      // 轮 5（updated v2，阶段性成果）→ 返回 v2 增量并自动提炼候选《墨》
      const t4 = await dispatcher.observeAndDeliver({
        sessionId: 'mcp-sess-1',
        text: '阶段验证完成：WebGPU 星河渲染管线优化通过压测，稳定在 60FPS',
        milestone: true,
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseMs + 3000,
      });
      assert.equal(t4.chainAction, 'updated');
      assert.equal(t4.stageVersion, 2);
      assert.ok(t4.extractedCandidate && t4.extractedCandidate.type === 'gain', 'updated 阶段成果应自动提炼候选《墨》');
      const d2 = dispatcher.consumePendingMcpDelta('mcp-sess-1');
      assert.ok(d2 && d2.action === 'updated' && d2.stageVersion === 2, 'updated 态必须返回 v2 紧凑增量');
      assert.equal(dispatcher.consumePendingMcpDelta('mcp-sess-1'), null);

      // 轮 6（若未消费就进入 held，也严格返回 null）& 切话题 unloaded → null
      const t5 = await dispatcher.observeAndDeliver({
        sessionId: 'mcp-sess-1',
        text: '换个完全无关的话题：无关的咖啡机清洗与日常闲聊备忘',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseMs + 4000,
      });
      assert.equal(t5.chainAction, 'unloaded');
      assert.equal(dispatcher.consumePendingMcpDelta('mcp-sess-1'), null, 'unloaded 态必须严格返回 null');
    } finally {
      graph.close();
      meta.close();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('4. 隐式采纳正反馈（gn.calls + 1 & 边权强化）与连续 3 轮无视软阻尼（永不删原文，仅降触发优先级）', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v20-feedback-'));
  try {
    const { metaDbPath, graphDbPath } = buildCrossPlatformFixture(dir);
    enrichEchoGraphFiles({ metaDbPath, graphDbPath });

    const meta = openMetaStore({ path: metaDbPath, mode: 'readonly' });
    const graph = openMetaStore({ path: graphDbPath, mode: 'readwrite' });
    try {
      const tracker = createEchoGraphHmmTracker({ pushThreshold: 0.65, minTurnsForPush: 2, enableFastTrack: false });
      const dispatcher = createHmmActiveDispatcher({ tracker });
      const baseMs = Date.parse('2026-12-03T11:00:00.000Z');

      // 4a. 隐式采纳正反馈：触发 activeChain 后，助手回复显式引用 primaryPtr → calls + 1 且边权强化
      await dispatcher.observeAndDeliver({
        sessionId: 'sess-adopt',
        text: '排查 StarfieldRenderer 与 echo-graph-builder.mjs 的 WebGPU 顶点缓冲',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseMs,
      });
      const r2 = await dispatcher.observeAndDeliver({
        sessionId: 'sess-adopt',
        text: '继续核对 StarfieldRenderer 与 echo-graph-builder.mjs 的 WebGPU 60FPS 实测',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseMs + 1000,
      });
      assert.equal(r2.chainAction, 'loaded');
      const ac = r2.activeChain;
      assert.ok(ac && ac.primaryPtr);

      const callsBefore = Number(graph.db.prepare('SELECT calls FROM gn WHERE sid = ? AND node_id = ?').get(ac.primarySid, ac.primaryNodeId).calls);
      // 找到推理链里一条真实存在的 ge 边记录其初始权重
      const traceEdge = (ac.reasoningTrace || []).find((st) => st.fromNodeId && st.viaEdge);
      let edgeWeightBefore = null;
      if (traceEdge) {
        const srcSid = traceEdge.fromSid || traceEdge.sid || ac.primarySid;
        const dstSid = traceEdge.sid || ac.primarySid;
        const encodedDst = encodeEdgeTarget(srcSid, dstSid, traceEdge.nodeId);
        const rowE = graph.db.prepare('SELECT weight FROM ge WHERE sid = ? AND src = ? AND dst = ? AND kind = ?')
          .get(srcSid, traceEdge.fromNodeId, encodedDst, traceEdge.viaEdge);
        if (rowE) edgeWeightBefore = Number(rowE.weight);
      }

      const adoptRes = dispatcher.evaluateImplicitAdoption({ verifiedHumanAction: true,
        sessionId: 'sess-adopt',
        assistantText: `结合历史门牌 ${ac.primaryPtr} 的实测结论，建议直接复用实例化顶点缓冲方案。`,
        graphDb: graph.db,
      });
      assert.equal(adoptRes.ok, true);
      assert.equal(adoptRes.adopted, true);
      assert.equal(adoptRes.outcome, 'adopted');
      assert.equal(adoptRes.reason, 'primary-ptr');
      assert.equal(adoptRes.callsUpdated, 1);

      const callsAfter = Number(graph.db.prepare('SELECT calls FROM gn WHERE sid = ? AND node_id = ?').get(ac.primarySid, ac.primaryNodeId).calls);
      assert.equal(callsAfter, callsBefore + 1, '隐式采纳必须使 gn.calls 精准 +1');
      if (traceEdge && edgeWeightBefore !== null && edgeWeightBefore < 1.0) {
        assert.ok(adoptRes.edgesReinforced >= 1, '隐式采纳应强化推理链经过的边权');
        const srcSid = traceEdge.fromSid || traceEdge.sid || ac.primarySid;
        const dstSid = traceEdge.sid || ac.primarySid;
        const encodedDst = encodeEdgeTarget(srcSid, dstSid, traceEdge.nodeId);
        const edgeWeightAfter = Number(graph.db.prepare('SELECT weight FROM ge WHERE sid = ? AND src = ? AND dst = ? AND kind = ?')
          .get(srcSid, traceEdge.fromNodeId, encodedDst, traceEdge.viaEdge).weight);
        assert.ok(edgeWeightAfter > edgeWeightBefore, `边权应被强化: ${edgeWeightBefore} -> ${edgeWeightAfter}`);
      }

      // 4b. 连续 3 轮无视 → 触发软阻尼写入 gdamp，永不删原文/节点，且降触发优先级
      await dispatcher.observeAndDeliver({
        sessionId: 'sess-ignore',
        text: '排查 meta_write_lock 与 EchoGraphHmmTracker 并发锁冲突',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseMs + 2000,
      });
      const igLoad = await dispatcher.observeAndDeliver({
        sessionId: 'sess-ignore',
        text: '复现 meta_write_lock 与 EchoGraphHmmTracker 锁等待退避逻辑',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseMs + 3000,
      });
      assert.equal(igLoad.chainAction, 'loaded');
      const igChain = igLoad.activeChain;

      const ig1 = dispatcher.evaluateImplicitAdoption({ verifiedHumanAction: true, sessionId: 'sess-ignore', assistantText: '今天天气不错，午饭可以吃面。', graphDb: graph.db });
      assert.equal(ig1.outcome, 'ignored');
      assert.equal(ig1.damped, false);
      assert.equal(ig1.ignoredStreak, 1);

      const ig2 = dispatcher.evaluateImplicitAdoption({ verifiedHumanAction: true, sessionId: 'sess-ignore', assistantText: '顺便整理一下桌面壁纸。', graphDb: graph.db });
      assert.equal(ig2.outcome, 'ignored');
      assert.equal(ig2.damped, false);
      assert.equal(ig2.ignoredStreak, 2);

      const ig3 = dispatcher.evaluateImplicitAdoption({ verifiedHumanAction: true, sessionId: 'sess-ignore', assistantText: '晚上准备散步半小时。', graphDb: graph.db });
      assert.equal(ig3.outcome, 'damped');
      assert.equal(ig3.damped, true);
      assert.equal(ig3.ignoredStreak, 3);
      assert.ok(ig3.damping < 1.0 && ig3.damping >= 0.25, '第 3 次连续无视后 damping 应下降，实际 ' + ig3.damping);
      assert.equal(ig3.persistedDamping, true);

      // 核实：gdamp 已记录，但 gn 节点与 meta.sqlite 原文一条都没删！
      const dampRow = graph.db.prepare('SELECT * FROM gdamp WHERE sid = ? AND node_id = ?').get(igChain.primarySid, igChain.primaryNodeId);
      assert.ok(dampRow && Number(dampRow.ignore_streak) === 3 && Number(dampRow.damping) < 1.0);
      const stillInGn = graph.db.prepare('SELECT * FROM gn WHERE sid = ? AND node_id = ?').get(igChain.primarySid, igChain.primaryNodeId);
      assert.ok(stillInGn, '软阻尼永不删除 gn 节点');
      const wordCountMeta = Number(meta.db.prepare('SELECT COUNT(*) AS n FROM echo_words').get().n);
      assert.equal(wordCountMeta, 7, '软阻尼永不删除 meta.sqlite 任何原文');

      // 新会话观测同一节点时，持久化软阻尼使该节点有效触发权重降低（不会轻易破阈值刷屏）
      const probeTracker = createEchoGraphHmmTracker({ useLegacyImplicitFitness: true, pushThreshold: 0.65, minTurnsForPush: 2 });
      probeTracker.observeTurn({ sessionId: 'sess-after-damp', text: 'meta_write_lock 与 EchoGraphHmmTracker', metaDb: meta.db, graphDb: graph.db, nowMs: baseMs + 4000 });
      const probe2 = probeTracker.observeTurn({ sessionId: 'sess-after-damp', text: 'meta_write_lock 锁等待退避逻辑', metaDb: meta.db, graphDb: graph.db, nowMs: baseMs + 5000 });
      const dampedCand = probe2.topCandidates.find((c) => c.sid === igChain.primarySid && c.nodeId === igChain.primaryNodeId);
      assert.ok(dampedCand, '被软阻尼节点仍可见于候选榜');
      assert.ok(dampedCand.damping < 1.0 && dampedCand.effectiveWeight < dampedCand.ephemeralWeight, '被软阻尼节点的有效权重应被压低');
    } finally {
      graph.close();
      meta.close();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('5. HTTP 端到端闭环：/graph/enrich + /graph/topology + /hmm/candidates & /decide（鉴权 / 只读守卫 / promise 硬拒 / SQLite 落库）', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v20-http-'));
  const { metaDbPath, graphDbPath } = buildCrossPlatformFixture(dir);
  const tracker = createEchoGraphHmmTracker({ pushThreshold: 0.65, minTurnsForPush: 2, enableFastTrack: false });
  const dispatcher = createHmmActiveDispatcher({ tracker });
  const ledgerService = createLedgerService({
    dbPath: metaDbPath,
    readonly: false,
    defaultSessionId: SYSTEM_SEED_SESSION_ID,
  });

  const TEST_TOKEN = 'test-token-v20-echo-graph-suite';
  const auth = {
    ok(req, url) {
      const h = (req.headers && (req.headers['x-soul-token'] || req.headers.authorization)) || '';
      const val = String(h).replace(/^Bearer\s+/i, '').trim() || String(url.searchParams.get('token') || '').trim();
      return val === TEST_TOKEN;
    },
  };

  // 验证路由清单与路径判定
  assert.equal(isEchoQueryPath('/api/echo/graph/topology'), true);
  assert.equal(isEchoQueryPath('/api/echo/graph/enrich'), true);
  assert.equal(isEchoQueryPath('/api/echo/hmm/candidates'), true);
  assert.equal(isEchoQueryPath('/api/echo/hmm/candidates/decide'), true);
  assert.ok(ECHO_QUERY_ROUTES.includes('GET /api/echo/graph/topology'));
  assert.ok(ECHO_QUERY_ROUTES.includes('POST /api/echo/graph/enrich'));
  assert.ok(ECHO_QUERY_ROUTES.includes('GET /api/echo/hmm/candidates'));
  assert.ok(ECHO_QUERY_ROUTES.includes('POST /api/echo/hmm/candidates/decide'));

  let serverReadonly = false;
  const server = http.createServer(async (req, res) => {
    const handled = await handleEchoQueryHttp(req, res, {
      metaDbPath,
      graphDbPath,
      hmmTracker: tracker,
      hmmDispatcher: dispatcher,
      ledgerService,
      auth,
      readonly: serverReadonly,
    });
    if (!handled) {
      res.writeHead(404, { 'Content-Type': 'application/json; charset=utf-8' });
      res.end(JSON.stringify({ ok: false, error: 'not-handled' }));
    }
  });

  const port = await pickFreePort();
  await new Promise((resolve) => server.listen(port, '127.0.0.1', resolve));

  try {
    const authHeaders = { 'x-soul-token': TEST_TOKEN };

    // 5a. POST /api/echo/graph/enrich 鉴权 + 只读守卫 + dryRun + 真实构建
    const rEnrichNoAuth = await httpReq(port, 'POST', '/api/echo/graph/enrich', { body: {} });
    assert.equal(rEnrichNoAuth.status, 401);
    assert.equal(rEnrichNoAuth.json.code, 'AUTH_REQUIRED');

    serverReadonly = true;
    const rEnrichRo = await httpReq(port, 'POST', '/api/echo/graph/enrich', { headers: authHeaders, body: {} });
    assert.equal(rEnrichRo.status, 403);
    assert.equal(rEnrichRo.json.code, 'SOUL_READONLY');
    assert.equal(rEnrichRo.json.reason, 'UNAVAILABLE');
    serverReadonly = false;

    const rEnrichDry = await httpReq(port, 'POST', '/api/echo/graph/enrich', { headers: authHeaders, body: { dryRun: true } });
    assert.equal(rEnrichDry.status, 200);
    assert.equal(rEnrichDry.json.ok, true);
    assert.equal(rEnrichDry.json.dryRun, true);
    assert.equal(rEnrichDry.json.written, false);

    const rEnrich = await httpReq(port, 'POST', '/api/echo/graph/enrich', { headers: authHeaders, body: { maxSemanticNodes: 200 } });
    assert.equal(rEnrich.status, 200);
    assert.equal(rEnrich.json.ok, true);
    assert.equal(rEnrich.json.written, true);
    assert.ok(rEnrich.json.totals.crossPlatformEdges >= 6);
    assert.ok(!rEnrich.text.includes(dir), 'HTTP 响应绝不能泄漏本机绝对路径');
    assert.ok(!rEnrich.text.includes(TEST_TOKEN), 'HTTP 响应绝不能回显 token');

    // 5b. 先通过 /api/echo/hmm/observe 激活会话脉冲并触发候选《墨》提炼
    await httpReq(port, 'POST', '/api/echo/hmm/observe', {
      headers: authHeaders,
      body: { sessionId: 'http-v20-s1', text: '排查 StarfieldRenderer 与 echo-graph-builder.mjs 的 WebGPU 顶点缓冲' },
    });
    const obs2 = await httpReq(port, 'POST', '/api/echo/hmm/observe', {
      headers: authHeaders,
      body: { sessionId: 'http-v20-s1', text: '继续核对 StarfieldRenderer 在 WebGPU 下的 60FPS 实例化绘制' },
    });
    assert.equal(obs2.status, 200);
    assert.equal(obs2.json.chainAction, 'loaded');

    const obs3 = await httpReq(port, 'POST', '/api/echo/hmm/observe', {
      headers: authHeaders,
      body: {
        sessionId: 'http-v20-s1',
        text: '阶段验证完成：WebGPU 3D 星图拓扑 API 压测达标并稳定 60FPS',
        milestone: true,
      },
    });
    assert.equal(obs3.status, 200);
    assert.equal(obs3.json.chainAction, 'updated');
    assert.ok(obs3.json.extractedCandidate && obs3.json.extractedCandidate.id);

    // 再显式提炼第二条候选供测试 dismiss
    const ext2 = dispatcher.extractCandidate({
      sessionId: 'http-v20-s1',
      type: 'loss',
      text: '测试教训：未限制实体文档频率会导致高频停用词产生枢纽爆炸',
      ref: 'log:dsh-sess-gpu#seq=1',
    });
    assert.equal(ext2.ok, true);

    // 显式提炼 promise 必须硬拒
    const extPromise = dispatcher.extractCandidate({
      sessionId: 'http-v20-s1',
      type: 'promise',
      text: '我承诺绝不自动生成承诺',
    });
    assert.equal(extPromise.ok, false);
    assert.equal(extPromise.code, 'PROMISE_HUMAN_REQUIRED');

    // 5c. GET /api/echo/graph/topology（免 token 只读返回 3D 星图节点/异构边/脉冲/统计）
    const rTopo = await httpReq(port, 'GET', '/api/echo/graph/topology?limitNodes=100&limitEdges=200&session=http-v20-s1');
    assert.equal(rTopo.status, 200);
    assert.equal(rTopo.json.ok, true);
    assert.equal(rTopo.json.graphReady, true);
    assert.ok(rTopo.json.nodes.length >= 6);
    assert.ok(rTopo.json.edges.length >= 4);
    // 验证零悬空边
    const nodeIdSet = new Set(rTopo.json.nodes.map((n) => n.id));
    assert.ok(rTopo.json.edges.every((e) => nodeIdSet.has(e.src) && nodeIdSet.has(e.dst)), '3D 拓扑绝不能输出悬空边');
    assert.ok(rTopo.json.nodes.some((n) => n.kind === 'mo' && n.source === 'mo'));
    assert.ok(rTopo.json.nodes.some((n) => n.source === 'dsh'));
    assert.ok(rTopo.json.nodes.some((n) => n.source === 'antigravity'));
    assert.ok(rTopo.json.nodes.every((n) => typeof n.label === 'string' && typeof n.ptr === 'string' && typeof n.weight === 'number' && typeof n.activePulse === 'number'));
    assert.ok(rTopo.json.stats.crossPlatformEdges >= 6);
    assert.ok(rTopo.json.stats.activePulseNodes > 0, '传入 session=http-v20-s1 时应标亮活跃脉冲节点');
    assert.ok(rTopo.json.stats.edgesByKind.mo_anchor && rTopo.json.stats.edgesByKind.mo_anchor.count > 0);
    assert.ok(rTopo.json.stats.edgesByKind.semantic_bridge && rTopo.json.stats.edgesByKind.semantic_bridge.count > 0);
    assert.ok(rTopo.json.stats.edgesByKind.co_entity && rTopo.json.stats.edgesByKind.co_entity.count > 0);
    assert.ok(!rTopo.text.includes(dir), 'topology 响应绝不能泄漏本机绝对路径');
    assert.ok(!rTopo.text.includes(TEST_TOKEN), 'topology 响应绝不能回显 token');

    // 5d. GET /api/echo/hmm/candidates（只读免 token）
    const rCands = await httpReq(port, 'GET', '/api/echo/hmm/candidates');
    assert.equal(rCands.status, 200);
    assert.equal(rCands.json.ok, true);
    assert.equal(rCands.json.pendingCount, 2);
    const acceptCandId = obs3.json.extractedCandidate.id;
    const dismissCandId = ext2.candidate.id;

    // 5e. POST /api/echo/hmm/candidates/decide：鉴权 / 只读守卫 / promise 硬拒 / accept 入 SQLite / dismiss 忽略
    const rDecNoAuth = await httpReq(port, 'POST', '/api/echo/hmm/candidates/decide', {
      body: { id: acceptCandId, decision: 'accept' },
    });
    assert.equal(rDecNoAuth.status, 401);

    serverReadonly = true;
    const rDecRo = await httpReq(port, 'POST', '/api/echo/hmm/candidates/decide', {
      headers: authHeaders,
      body: { id: acceptCandId, decision: 'accept' },
    });
    assert.equal(rDecRo.status, 403);
    assert.equal(rDecRo.json.code, 'SOUL_READONLY');
    serverReadonly = false;

    const rDecPromise = await httpReq(port, 'POST', '/api/echo/hmm/candidates/decide', {
      headers: authHeaders,
      body: { id: acceptCandId, decision: 'accept', type: 'promise' },
    });
    assert.equal(rDecPromise.status, 403);
    assert.equal(rDecPromise.json.code, 'PROMISE_HUMAN_REQUIRED');

    const beforeLedgerTotal = ledgerService.stats().total;
    const rAccept = await httpReq(port, 'POST', '/api/echo/hmm/candidates/decide', {
      headers: authHeaders,
      body: { id: acceptCandId, decision: 'accept', feel: '人工审核确认入库' },
    });
    assert.equal(rAccept.status, 200);
    assert.equal(rAccept.json.ok, true);
    assert.equal(rAccept.json.decision, 'accept');
    assert.equal(rAccept.json.candidate.status, 'accepted');
    assert.ok(rAccept.json.ledgerRow && rAccept.json.ledgerRow.rowId > 0);
    assert.equal(ledgerService.stats().total, beforeLedgerTotal + 1, 'accept 必须真实写入 SQLite mo_ledger');
    const persistedRow = ledgerService.getByRowId(rAccept.json.ledgerRow.rowId);
    assert.ok(persistedRow && persistedRow.text.includes('WebGPU 3D 星图拓扑 API'));
    assert.equal(persistedRow.feel, '人工审核确认入库');

    const rDismiss = await httpReq(port, 'POST', '/api/echo/hmm/candidates/decide', {
      headers: authHeaders,
      body: { id: dismissCandId, decision: 'dismiss' },
    });
    assert.equal(rDismiss.status, 200);
    assert.equal(rDismiss.json.ok, true);
    assert.equal(rDismiss.json.decision, 'dismiss');
    assert.equal(rDismiss.json.candidate.status, 'dismissed');
    assert.equal(ledgerService.stats().total, beforeLedgerTotal + 1, 'dismiss 绝不写入 SQLite mo_ledger');

    const rCandsAfter = await httpReq(port, 'GET', '/api/echo/hmm/candidates?status=pending');
    assert.equal(rCandsAfter.status, 200);
    assert.equal(rCandsAfter.json.pendingCount, 0);

    // 补充验证 recordGraphNoiseDamping 在旧库（无 gdamp 表）上的向后兼容自动建表
    const legacyGraphPath = path.join(dir, 'legacy-graph.db');
    const lg = openMetaStore({ path: legacyGraphPath, mode: 'readwrite' });
    try {
      lg.db.exec('CREATE TABLE gn (sid TEXT NOT NULL, node_id TEXT NOT NULL, kind TEXT NOT NULL, session TEXT NOT NULL, seq INTEGER NOT NULL DEFAULT 0, t_ms INTEGER NOT NULL DEFAULT 0, calls INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (sid, node_id)) WITHOUT ROWID');
      lg.db.exec('CREATE TABLE ge (sid TEXT NOT NULL, src TEXT NOT NULL, dst TEXT NOT NULL, kind TEXT NOT NULL, weight REAL NOT NULL DEFAULT 1.0, PRIMARY KEY (sid, src, dst, kind)) WITHOUT ROWID');
      lg.db.prepare('INSERT INTO gn VALUES (?,?,?,?,?,?,0)').run('s1', 'w:0', 'word', 'sess', 1, Date.now());
      const dr = recordGraphNoiseDamping(lg.db, { sid: 's1', nodeId: 'w:0', ignoreStreak: 3 });
      assert.equal(dr.ok, true);
      assert.equal(dr.damped, true);
      const topoLegacy = getGraphTopologySample(lg.db, null, { limitNodes: 20, limitEdges: 20 });
      assert.equal(topoLegacy.ok, true);
      assert.equal(topoLegacy.stats.dampedNodes, 1);
    } finally {
      lg.close();
    }
  } finally {
    ledgerService.close();
    await new Promise((resolve) => server.close(resolve));
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
