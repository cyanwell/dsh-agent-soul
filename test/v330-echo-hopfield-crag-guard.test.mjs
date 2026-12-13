// test/v330-echo-hopfield-crag-guard.test.mjs
// Wave 4 · 独立第 5 路 Hopfield 实时多跳灰度通道与 4 条 CRAG 零污染铁律验收测试
// 覆盖：
//   1. 默认关闭（enableHopfield=false / 未设 AGENT_SOUL_ECHO_HOPFIELD）与灰度开关优先级
//   2. 严格前置触发门控：种子 < 0.55 不触发、exact_symbol 严格禁开、1-hop 已高覆盖满足不触发
//   3. Modern Hopfield 一步扩展数学精度 + 跨会话未建图 2-hop 语义桥记忆拉起
//   4. 4 条 CRAG 零污染铁律：
//      - 独立通道 channels: ['hopfield']
//      - vectorScore === rawQueryCos（绝非 cos(q_hop, v_k)），扩展相似度另存 hopfieldScore
//      - hopfieldWeight = 0.14 (< bridgeWeight = 0.22)，绝不计入 independentSources 多路共振
//      - evaluateCragGate 绝不给 hopfield 任何 OOV 硬锁豁免与 confidence 托底加分

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';

import { openMetaStore } from '../src/db/index.mjs';
import { buildSearchText } from '../src/db/search.mjs';
import { registerEchoVectorModel } from '../src/db/echo-vectors.mjs';
import { putWindowVectors } from '../src/db/echo-windows.mjs';
import {
  echoHybridSearch,
  classifyQueryIntent,
  fuseHybridCandidates,
  evaluateCragGate,
  computeHopfieldExpandedQuery,
  isHopfieldEnabled,
  DEFAULT_HOPFIELD_BETA,
  DEFAULT_HOPFIELD_LAMBDA,
  DEFAULT_HOPFIELD_WEIGHT,
  DEFAULT_HOPFIELD_MIN_SEED_SCORE,
} from '../src/db/echo-hybrid-search.mjs';

const sha256 = (s) => crypto.createHash('sha256').update(String(s), 'utf8').digest('hex');

function normalizeVec(arr) {
  const v = Float32Array.from(arr);
  let sq = 0;
  for (let i = 0; i < v.length; i += 1) sq += v[i] * v[i];
  const inv = 1 / Math.sqrt(sq || 1);
  for (let i = 0; i < v.length; i += 1) v[i] *= inv;
  return v;
}

function dot(a, b) {
  let s = 0;
  for (let i = 0; i < a.length; i += 1) s += a[i] * b[i];
  return s;
}

/**
 * 构造在 64 维空间中几何关系精确可控的跨会话语料库：
 *   - 轴 0 (e0): 原始查询主轴
 *   - 轴 1 (e1): 隐含跨会话语义桥轴（种子与 2-hop 目标共享，但原始查询在轴 1 上为 0）
 *   - 轴 2 (e2): 干扰主题轴（40 条高干扰但与查询有微弱余弦 0.36..0.44 的噪音句窗，确保 2-hop 目标落在 1-hop Top-20 之外）
 *   - 轴 3..63: 各自正交分量
 */
function buildSyntheticHopfieldDb({ dim = 64 } = {}) {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-v330-hopfield-'));
  const dbPath = path.join(tmpDir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  store.migrate();
  const db = store.db;
  const now = '2026-12-11T12:00:00.000Z';
  const sourceId = 'src-hopfield-v330';

  const model = registerEchoVectorModel(db, {
    modelId: 'test-hopfield-64',
    revision: '1.0',
    modelSha256: 'a'.repeat(64),
    tokenizerSpec: 'unit-test-v1',
    preprocessSpec: 'sentence-window:v1:225/35',
    poolingSpec: 'cls',
    normalize: true,
    dimension: dim,
    maxSeqLength: 512,
  });
  const modelKey = model.modelKey;

  const docs = [];

  // 1. 3 条高质量 1-hop 语义锚点（会话 A）：与 q (e0) 余弦分别为 0.64 / 0.60 / 0.57，同时强投影在隐藏桥轴 e1 上
  //    文案刻意只覆盖极少查询字面，避免 top1WeightedLex >= 0.45 提前拦截
  const seedSpecs = [
    {
      wordOrd: 0,
      session: 'sess-alpha-1',
      text: '晨会随笔记录：冬天把北方暖气片改接到独立循环管路后，卧室夜里不再忽冷忽热。',
      c0: 0.64,
      c1: 0.74,
      extraAxis: 10,
    },
    {
      wordOrd: 1,
      session: 'sess-alpha-2',
      text: '旧笔记摘录：地暖分水器在寒潮前做过一次放气平衡，水压维持在稳定区间。',
      c0: 0.60,
      c1: 0.76,
      extraAxis: 11,
    },
    {
      wordOrd: 2,
      session: 'sess-alpha-3',
      text: '物业巡检备忘：采暖季前检查过热交换器阀门与循环泵静默运行状态。',
      c0: 0.57,
      c1: 0.78,
      extraAxis: 12,
    },
  ];
  for (const sp of seedSpecs) {
    const arr = new Float32Array(dim);
    arr[0] = sp.c0;
    arr[1] = sp.c1;
    const rem = Math.max(0.01, 1 - sp.c0 * sp.c0 - sp.c1 * sp.c1);
    arr[sp.extraAxis] = Math.sqrt(rem);
    docs.push({
      wordOrd: sp.wordOrd,
      session: sp.session,
      seq: 10 + sp.wordOrd,
      text: sp.text,
      vec: normalizeVec(arr),
    });
  }

  // 2a. 跨会话 B 的「未建图 2-hop 语义桥目标（残余词 + 语义桥）」：
  //     与原始查询 q (e0) 的真实余弦仅为 0.24（排在 1-hop Top-20 之外完全漏检！）
  //     在隐藏语义桥轴 e1 上高达 0.96，经 Hopfield 扩展 q_hop 后被拉入第 5 路；
  //     携带少量属性词“供暖/温度”使其在 OFF 时排在 Top-5 之外，ON 时借 Hopfield 补位跃入 Top-5！
  const bridgeTargetArr = new Float32Array(dim);
  bridgeTargetArr[0] = 0.24;
  bridgeTargetArr[1] = 0.96;
  bridgeTargetArr[15] = Math.sqrt(Math.max(0.01, 1 - 0.24 * 0.24 - 0.96 * 0.96));
  const bridgeTargetVec = normalizeVec(bridgeTargetArr);
  docs.push({
    wordOrd: 3,
    session: 'sess-beta-unlinked',
    seq: 88,
    text: '跨会话深度复盘：冬季供暖系统最终敲定夜间回水恒温四十二度并加装旁通阀。',
    vec: bridgeTargetVec,
  });

  // 2b. 跨会话 C 的「纯语义零词面 2-hop 目标」（无任何查询 bigram，验证纯 channels: ['hopfield']）
  const pureBridgeArr = new Float32Array(dim);
  pureBridgeArr[0] = 0.22;
  pureBridgeArr[1] = 0.95;
  pureBridgeArr[16] = Math.sqrt(Math.max(0.01, 1 - 0.22 * 0.22 - 0.95 * 0.95));
  const pureBridgeVec = normalizeVec(pureBridgeArr);
  docs.push({
    wordOrd: 4,
    session: 'sess-gamma-pure-hop',
    seq: 99,
    text: '锅炉房技师手记：加装压差旁通阀后循环水路彻底平稳，再也没有水锤异响。',
    vec: pureBridgeVec,
  });

  // 3. 一条高覆盖直达句窗（用于测试 1-hop 已直接高覆盖满足时 Hopfield 不触发）
  const directHitArr = new Float32Array(dim);
  directHitArr[20] = 0.99;
  directHitArr[0] = 0.05;
  const directHitVec = normalizeVec(directHitArr);
  docs.push({
    wordOrd: 5,
    session: 'sess-direct',
    seq: 5,
    text: '排查 EADDRINUSE 端口冲突的根本原因背后是旧守护进程未释放锁文件。',
    vec: directHitVec,
  });

  // 4. 36 条中低相关干扰项（余弦 0.30..0.44，且在桥轴 e1 上为 0），把 wordOrd=3/4 挤出 1-hop Top-20
  for (let i = 0; i < 36; i += 1) {
    const wordOrd = 6 + i;
    const c0 = 0.30 + (i / 36) * 0.14; // 0.30 .. 0.436
    const arr = new Float32Array(dim);
    arr[0] = c0;
    arr[22 + (i % 38)] = Math.sqrt(1 - c0 * c0);
    docs.push({
      wordOrd,
      session: `sess-noise-${i}`,
      seq: 100 + i,
      text: `日常杂记归档条目第 ${i} 号：讨论咖啡豆烘焙湿度与午后读书清单安排。`,
      vec: normalizeVec(arr),
    });
  }

  // 写入 echo_index_sources / echo_words / echo_words_fts / echo_word_windows
  db.prepare(`
    INSERT INTO echo_index_sources
      (echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json,
       words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer)
    VALUES (?, '/virtual/hopfield', 'echo-index/1', 'log', 1, 'committed', ?, ?, ?, 0, 0, ?, 4096, ?, ?, 'test')
  `).run(sourceId, docs.length, JSON.stringify({ seq: docs.length }), docs.length, 'e'.repeat(64), now, now);

  const insertWord = db.prepare(`
    INSERT INTO echo_words (
      echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,
      role, kind, len, truncated, text, content_hash, content_class
    ) VALUES (?, ?, ?, ?, ?, 'ws-hop', ?, 1, 'hop.jsonl', 'assistant', 'message', ?, 0, ?, ?, 'dialogue')
  `);
  const insertFts = db.prepare(
    'INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?, ?)',
  );

  const winRows = [];
  for (const d of docs) {
    const hash = sha256(d.text);
    const rid = Number(insertWord.run(sourceId, d.wordOrd, d.wordOrd + 1, now, d.session, d.seq, d.text.length, d.text, hash).lastInsertRowid);
    const built = buildSearchText(d.text);
    insertFts.run(rid, built.searchText, d.text, sourceId, d.wordOrd, d.session, d.seq);
    winRows.push({
      wordOrd: d.wordOrd,
      windowOrd: 0,
      charStart: 0,
      charEnd: d.text.length,
      text: d.text,
      sourceContentHash: hash,
      vector: d.vec,
    });
  }
  putWindowVectors(db, sourceId, modelKey, dim, winRows, { mode: 'replace', preferMetaOnly: true });

  const qPrimary = new Float32Array(dim);
  qPrimary[0] = 1.0;

  return {
    tmpDir,
    dbPath,
    store,
    db,
    sourceId,
    modelKey,
    dim,
    qPrimary,
    bridgeTargetVec,
    pureBridgeVec,
    directHitVec,
    cleanup() {
      try { store.close(); } catch {}
      try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch {}
    },
  };
}

test('1. 常量与灰度开关契约：默认关闭，AGENT_SOUL_ECHO_HOPFIELD=on 可开，显式 enableHopfield:false 优先关', () => {
  assert.equal(DEFAULT_HOPFIELD_BETA, 16.0);
  assert.equal(DEFAULT_HOPFIELD_LAMBDA, 0.30);
  assert.equal(DEFAULT_HOPFIELD_WEIGHT, 0.14);
  assert.equal(DEFAULT_HOPFIELD_MIN_SEED_SCORE, 0.55);

  const orig = process.env.AGENT_SOUL_ECHO_HOPFIELD;
  try {
    delete process.env.AGENT_SOUL_ECHO_HOPFIELD;
    assert.equal(isHopfieldEnabled({}), false, '默认必须关闭');
    assert.equal(isHopfieldEnabled({ enableHopfield: true }), true);

    process.env.AGENT_SOUL_ECHO_HOPFIELD = 'on';
    assert.equal(isHopfieldEnabled({}), true);
    assert.equal(isHopfieldEnabled({ enableHopfield: false }), false, '显式 false 必须优先关闭');

    process.env.AGENT_SOUL_ECHO_HOPFIELD = 'off';
    assert.equal(isHopfieldEnabled({}), false);
  } finally {
    if (orig === undefined) delete process.env.AGENT_SOUL_ECHO_HOPFIELD;
    else process.env.AGENT_SOUL_ECHO_HOPFIELD = orig;
  }
});

test('2. Modern Hopfield 一步数学公式精确性：softmax(beta=16) + lambda=0.30 归一化', () => {
  const q = normalizeVec([1, 0, 0, 0]);
  const v1 = normalizeVec([0.65, 0.76, 0, 0]);
  const v2 = normalizeVec([0.55, 0.835, 0, 0]);
  const v3 = normalizeVec([0.50, 0, 0.866, 0]);

  const res = computeHopfieldExpandedQuery(q, [v1, v2, v3], { beta: 16.0, lambda: 0.30 });
  assert.ok(res);
  // 验证 softmax 权重和为 1 且最高余弦种子获得最大聚焦权重
  const wSum = res.weights.reduce((a, b) => a + b, 0);
  assert.ok(Math.abs(wSum - 1) < 1e-9);
  assert.ok(res.weights[0] > res.weights[1] && res.weights[1] > res.weights[2]);
  // 验证输出 qHop 严格单位化
  const normSq = dot(res.qHop, res.qHop);
  assert.ok(Math.abs(normSq - 1) < 1e-6);
  // 验证 qHop 在隐藏桥轴 e1 上获得了显著正向投影
  assert.ok(res.qHop[1] > 0.18, `qHop[1] should gain bridge projection, got ${res.qHop[1]}`);
});

test('3. 严格前置门控与跨会话未建图 2-hop 语义桥拉起（含 vectorScore === rawQueryCos 铁律验证）', async () => {
  const env = buildSyntheticHopfieldDb();
  const origEnv = process.env.AGENT_SOUL_ECHO_HOPFIELD;
  delete process.env.AGENT_SOUL_ECHO_HOPFIELD;

  try {
    const query = '怎么处理冬天家里供暖温度忽高忽低的现象';
    const intent = classifyQueryIntent(query);
    assert.equal(intent.intent, 'semantic');

    // 3a. 默认关闭：不触发 Hopfield，且纯语义 2-hop 桥（wordOrd=4）不在候选里，wordOrd=3 不在 Top-5
    const resOff = await echoHybridSearch(env.db, query, {
      limit: 30,
      vectorCandidateLimit: 20,
      queryVector: env.qPrimary,
      modelKey: env.modelKey,
      echoSourceId: env.sourceId,
      preferMetaOnly: true,
      disableTernary: true,
    });
    assert.equal(resOff.channels.hopfield.enabled, false);
    assert.equal(resOff.channels.hopfield.triggered, false);
    assert.equal(resOff.channels.hopfield.reason, 'disabled');
    assert.equal(
      resOff.results.some((r) => r.wordOrd === 4),
      false,
      '关闭 Hopfield 时，纯语义跨会话 2-hop 目标（wordOrd=4）排在 1-hop Top-20 之外完全漏检',
    );
    const rank3Off = resOff.results.findIndex((r) => r.wordOrd === 3);

    // 3b. 开启 enableHopfield=true：拉起跨会话未建图 2-hop 记忆（wordOrd=3 排名拉升，wordOrd=4 纯 hopfield 拉起），并严守 vectorScore === rawQueryCos
    const resOn = await echoHybridSearch(env.db, query, {
      limit: 30,
      vectorCandidateLimit: 20,
      queryVector: env.qPrimary,
      modelKey: env.modelKey,
      echoSourceId: env.sourceId,
      preferMetaOnly: true,
      disableTernary: true,
      enableHopfield: true,
    });
    assert.equal(resOn.channels.hopfield.enabled, true);
    assert.equal(resOn.channels.hopfield.triggered, true);
    assert.ok(resOn.channels.hopfield.seedCount >= 3 && resOn.channels.hopfield.seedCount <= 5);
    assert.ok(resOn.channels.hopfield.count >= 2);

    const hitPureHop = resOn.results.find((r) => r.wordOrd === 4);
    assert.ok(hitPureHop, '开启 Hopfield 后必须拉起纯语义跨会话未建图 2-hop 记忆（wordOrd=4）');
    assert.deepEqual(hitPureHop.channels, ['hopfield'], '纯 2-hop 语义桥候选必须归属独立通道 [\"hopfield\"]');

    const expectedPureRawCos = dot(env.qPrimary, env.pureBridgeVec);
    assert.ok(
      Math.abs(hitPureHop.vectorScore - expectedPureRawCos) < 1e-5,
      `铁律 2 违背：vectorScore 必须等于原始查询余弦 ${expectedPureRawCos.toFixed(6)}，实际 ${hitPureHop.vectorScore}`,
    );
    assert.ok(
      typeof hitPureHop.hopfieldScore === 'number' && hitPureHop.hopfieldScore > hitPureHop.vectorScore + 0.15,
      `hopfieldScore (${hitPureHop.hopfieldScore}) 应独立记录扩展相似度且显著高于 rawQueryCos (${hitPureHop.vectorScore})`,
    );

    const hitHybridHop = resOn.results.find((r) => r.wordOrd === 3);
    assert.ok(hitHybridHop, '跨会话未建图 2-hop 记忆（wordOrd=3）应被召回');
    assert.ok(hitHybridHop.channels.includes('hopfield'), 'wordOrd=3 应挂上 hopfield 通道');
    assert.equal(hitHybridHop.channels.includes('vector'), false, 'wordOrd=3 未命中 1-hop vector，绝不可伪装为 vector');
    const expectedBridgeRawCos = dot(env.qPrimary, env.bridgeTargetVec);
    assert.ok(
      Math.abs(hitHybridHop.vectorScore - expectedBridgeRawCos) < 1e-5,
      `wordOrd=3 的 vectorScore 必须为 rawQueryCos=${expectedBridgeRawCos.toFixed(6)}，实际 ${hitHybridHop.vectorScore}`,
    );
    const rank3On = resOn.results.findIndex((r) => r.wordOrd === 3);
    assert.ok(rank3On >= 0 && (rank3Off < 0 || rank3On <= rank3Off), `开启 Hopfield 应拉升 wordOrd=3 排名 (OFF=${rank3Off}, ON=${rank3On})`);

    // 3c. 门控：种子 Top-1 余弦 < 0.55 时严禁触发（即使开启 enableHopfield=true）
    const weakQueryVec = new Float32Array(env.dim);
    weakQueryVec[0] = 0.45;
    weakQueryVec[60] = Math.sqrt(1 - 0.45 * 0.45);
    const resWeakSeed = await echoHybridSearch(env.db, '如何改善室内冷热不均的舒适度体验', {
      limit: 10,
      vectorCandidateLimit: 20,
      queryVector: normalizeVec(weakQueryVec),
      modelKey: env.modelKey,
      echoSourceId: env.sourceId,
      preferMetaOnly: true,
      disableTernary: true,
      enableHopfield: true,
    });
    assert.equal(resWeakSeed.channels.hopfield.triggered, false, '种子 Top-1 余弦 < 0.55 时严禁触发 Hopfield');
    assert.equal(resWeakSeed.channels.hopfield.reason, 'seed_score_below_threshold');
    assert.ok(resWeakSeed.channels.hopfield.seedTop1Score < 0.55);

    // 3d. 门控：强符号 exact_symbol 查询（哪怕含多跳关系词“背后是”）严格禁开
    const resExact = await echoHybridSearch(env.db, 'EADDRINUSE 端口冲突的根本原因背后是什么', {
      limit: 10,
      vectorCandidateLimit: 20,
      queryVector: env.qPrimary,
      modelKey: env.modelKey,
      echoSourceId: env.sourceId,
      preferMetaOnly: true,
      disableTernary: true,
      enableHopfield: true,
    });
    assert.equal(resExact.intent.type, 'exact_symbol');
    assert.equal(resExact.channels.hopfield.triggered, false, 'exact_symbol 必须严格禁开 Hopfield');
    assert.equal(resExact.channels.hopfield.reason, 'exact_symbol_blocked');

    // 3e. 门控：1-hop Top-1 余弦 >= 0.72（已高覆盖满足）时不触发
    const highCovQ = normalizeVec(env.directHitVec);
    const resHighOneHop = await echoHybridSearch(env.db, '家里旧设备为什么会出现持续异常', {
      limit: 10,
      vectorCandidateLimit: 20,
      queryVector: highCovQ,
      modelKey: env.modelKey,
      echoSourceId: env.sourceId,
      preferMetaOnly: true,
      disableTernary: true,
      enableHopfield: true,
    });
    assert.equal(resHighOneHop.channels.hopfield.triggered, false, '1-hop 已高覆盖直接满足时不得空转触发');
    assert.equal(resHighOneHop.channels.hopfield.reason, 'one_hop_sufficient');
  } finally {
    if (origEnv === undefined) delete process.env.AGENT_SOUL_ECHO_HOPFIELD;
    else process.env.AGENT_SOUL_ECHO_HOPFIELD = origEnv;
    env.cleanup();
  }
});

test('4. CRAG 零污染铁律：不计入 independentSources、不豁免 OOV 硬锁、不给 confidence 托底加分', async () => {
  const intent = classifyQueryIntent('超导量子比特低温稀释制冷机微扰校准方案');

  // 4a. 铁律 3：fts + hopfield 绝不触发 1.15x 多路共振，仅增加克制的 hopfieldWeight / (k + 1)
  const baseFtsItem = {
    key: 'w:src:10',
    kind: 'echo_word',
    ptr: 'log:s1#seq=10',
    text: '低温设备常规维护记录',
    vectorScore: null,
    overlap: {
      exactSymbolCoverage: 0,
      matchedSymbols: [],
      weakSymbolCoverage: 0,
      matchedWeakSymbols: [],
      lexicalCoverage: 0.25,
      weightedLexicalCoverage: 0.25,
      onlyGenericHits: false,
      negationMatched: false,
    },
  };
  const hopItemSameKey = {
    ...baseFtsItem,
    vectorScore: 0.22,
    hopfieldScore: 0.85,
  };

  const weights = { fts: 0.25, vector: 0.55, ledger: 0.20 };
  const fusedFtsOnly = fuseHybridCandidates({
    ftsItems: [baseFtsItem],
    weights,
    intent,
  });
  const fusedFtsPlusHop = fuseHybridCandidates({
    ftsItems: [baseFtsItem],
    hopfieldItems: [hopItemSameKey],
    weights,
    intent,
  });

  const sFtsOnly = fusedFtsOnly[0].score;
  const sFtsPlusHop = fusedFtsPlusHop[0].score;
  // 期望仅增量 RRF：0.14 * (0.50 + 0.22) / 61 ≈ 0.001652（如果是 weightedLex>=0.18 则 hopMod=1.0 -> 0.14 / 61 ≈ 0.002295）
  // 如果误计入 independentSources>=2，会额外乘以 1.15 倍！
  const expectedNoResonance = (0.25 / 61) + (DEFAULT_HOPFIELD_WEIGHT / 61);
  assert.ok(
    Math.abs(sFtsPlusHop - expectedNoResonance) < 1e-5,
    `fts + hopfield 不得触发 1.15x 多路共振！expected=${expectedNoResonance.toFixed(6)}, got=${sFtsPlusHop}`,
  );
  assert.ok(sFtsPlusHop < expectedNoResonance * 1.05, '绝无隐式共振乘数');
  assert.ok(sFtsPlusHop > sFtsOnly);

  // 4b. 铁律 4a：evaluateCragGate 中 hopfield 不给 confidence 托底加分（multiChannelHits 忽略 hopfield）
  const candFts = {
    ...baseFtsItem,
    score: sFtsOnly,
    vectorScore: 0.22,
    channels: ['fts'],
  };
  const candFtsHop = {
    ...baseFtsItem,
    score: sFtsOnly,
    vectorScore: 0.22,
    hopfieldScore: 0.91,
    channels: ['fts', 'hopfield'],
  };
  const cragFts = evaluateCragGate({ query: '常规冷却管路维护检查', intent: classifyQueryIntent('常规冷却管路维护检查'), candidates: [candFts] });
  const cragFtsHop = evaluateCragGate({ query: '常规冷却管路维护检查', intent: classifyQueryIntent('常规冷却管路维护检查'), candidates: [candFtsHop] });
  assert.equal(cragFtsHop.signals.multiChannelHits, 1, 'hopfield 不得将 multiChannelHits 虚增为 2');
  assert.equal(cragFtsHop.confidence, cragFts.confidence, 'hopfield 不得给 confidence 任何托底加分');

  // 4c. 铁律 4b：evaluateCragGate 中 hopfield 不给任何 OOV 硬锁豁免（即使 rawQueryCos >= 0.50 且蹭中 1 个领域词）
  const oovQuery = '脉冲激光沉积薄膜外延生长速率与衬底退火温度如何控制';
  const oovIntent = classifyQueryIntent(oovQuery);
  const hopOovCand = {
    key: 'w:src:99',
    kind: 'echo_word',
    ptr: 'log:oov#seq=99',
    text: '实验室讨论了普通风扇的控制方式', // 仅蹭中 1 项“控制”，其余领域专词全缺失（domainTerms=3, 覆盖=33.3%<35%, 缺失=2）
    score: 0.01,
    vectorScore: 0.56,
    hopfieldScore: 0.89,
    channels: ['hopfield'],
    overlap: {
      exactSymbolCoverage: 0,
      matchedSymbols: [],
      weakSymbolCoverage: 0,
      matchedWeakSymbols: [],
      lexicalCoverage: 0.18,
      weightedLexicalCoverage: 0.18,
      onlyGenericHits: false,
      negationMatched: false,
    },
  };
  const cragOov = evaluateCragGate({
    query: oovQuery,
    intent: oovIntent,
    candidates: [hopOovCand],
  });
  assert.equal(cragOov.verdict, 'abstain', 'hopfield 候选绝不可豁免 CRAG OOV 专词硬锁');
  assert.equal(cragOov.abstained, true);
  const rerankedHopfield = evaluateCragGate({
    query: oovQuery, intent: oovIntent,
    candidates: [{ ...hopOovCand, reranked: true, rerankProb: 0.95 }],
  });
  assert.equal(rerankedHopfield.locks.oovLock, true);
  assert.equal(rerankedHopfield.verdict, 'abstain');

  // 对照验证（Wave 2 双锁 CRAG 收紧）：无精排时 1-hop 裸向量也不得绕过 OOV 硬锁；
  // 只有 1-hop vector 同时具备高置信精排（rerankProb >= 0.85）才可豁免，而 hopfield 即使带高分也绝不豁免
  const cragVecNoRerank = evaluateCragGate({
    query: oovQuery,
    intent: oovIntent,
    candidates: [{ ...hopOovCand, channels: ['vector'] }],
  });
  assert.equal(cragVecNoRerank.verdict, 'abstain', 'Wave 2 双锁 CRAG：无精排时 1-hop vector 同样受 OOV 专词硬锁约束');
  const cragVecWithRerank = evaluateCragGate({
    query: oovQuery,
    intent: oovIntent,
    candidates: [{ ...hopOovCand, channels: ['vector'], rerankProb: 0.90, rerankScore: 0.90 }],
    rerankerApplied: true,
  });
  assert.notEqual(cragVecWithRerank.verdict, 'abstain', '对照组：1-hop vector 在高置信精排（>= 0.85）下可豁免 OOV 硬锁');

  // 4d. 端到端 echoHybridSearch：OOV 无答案问句即使开启 enableHopfield=true 仍必须 100% 诚实弃权
  const env = buildSyntheticHopfieldDb();
  try {
    const resOovE2e = await echoHybridSearch(env.db, '脉冲激光沉积薄膜外延生长速率与衬底退火温度如何控制', {
      limit: 10,
      vectorCandidateLimit: 20,
      queryVector: env.qPrimary, // 刻意传能触发 1-hop 种子 >= 0.55 的向量，压力测试最坏 OOV 场景！
      modelKey: env.modelKey,
      echoSourceId: env.sourceId,
      preferMetaOnly: true,
      disableTernary: true,
      enableHopfield: true,
    });
    assert.equal(resOovE2e.channels.hopfield.triggered, true, '压力测试：确认 Hopfield 在最坏情况下真实触发了');
    assert.equal(resOovE2e.verdict, 'abstain', '即使 Hopfield 被压力触发，OOV 无答案问句仍必须 100% 诚实弃权');
    assert.equal(resOovE2e.abstained, true);
    assert.equal(resOovE2e.results.length, 0);
  } finally {
    env.cleanup();
  }
});
