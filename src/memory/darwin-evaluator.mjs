/**
 * src/memory/darwin-evaluator.mjs —— Darwin-ECHO 默认基因组评测器（100% 自包含，零 tools/ 依赖）。
 *
 * 双源策略（开发仓与便携生产端 100% 开箱即用，绝不引用非生产白名单脚本）：
 *   1. 若存在 test/fixtures/echo-golden-benchmark.json，直接运行完整 80 题 Golden Benchmark；
 *   2. 便携端未随包携带 test/fixtures 时，自动使用内置 5 类精选语料驱动真实 SQLite + echoHybridSearch。
 */

import { describeDarwinEvaluation } from '../db/echo-evolution.mjs';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { performance } from 'node:perf_hooks';
import { fileURLToPath } from 'node:url';
import {
  openMetaStore,
  buildSearchText,
  registerEchoVectorModel,
  putEchoSourceVectors,
  searchEchoSourceVectors,
} from '../db/index.mjs';
import { echoHybridSearch } from '../db/echo-hybrid-search.mjs';
import { supersedeLedgerEntry } from '../db/ledger-service.mjs';
import { readonlyEnabled } from '../security/write-manifest.mjs';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, '..', '..');

const BENCH_SOURCE_ID = 'echo-golden-bench-src';
const BENCH_DIM = 128;
const NEGATION_DOC_RE = /(?:不要|别用|禁止|切勿|不要开|严禁|不可|不能|不再|停用|关闭|禁用)/;

function sha256(s) {
  return createHash('sha256').update(String(s || '')).digest('hex');
}
function avg(arr) {
  return arr.length ? arr.reduce((a, b) => a + b, 0) / arr.length : 0;
}
function percentile(arr, p) {
  if (!arr.length) return 0;
  const sorted = [...arr].sort((a, b) => a - b);
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1));
  return sorted[idx];
}
function round3(n) { return Number(Number(n || 0).toFixed(3)); }
function round4(n) { return Number(Number(n || 0).toFixed(4)); }

function fnv1a(str) {
  let h = 2166136261;
  for (let i = 0; i < str.length; i += 1) {
    h ^= str.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

function addHashedFeature(vec, key, weight) {
  const h1 = fnv1a(key);
  const h2 = fnv1a(`#${key}`);
  const i1 = h1 % vec.length;
  const i2 = h2 % vec.length;
  vec[i1] += ((h1 & 1) ? 1 : -1) * weight;
  vec[i2] += ((h2 & 1) ? 1 : -1) * weight * 0.5;
}

function createSelfContainedEmbedder(dimension = BENCH_DIM) {
  const modelId = 'bench/deterministic-dense-v1';
  const revision = 'r1';
  const modelSpec = {
    modelId,
    revision,
    modelSha256: sha256(`${modelId}:${revision}:${dimension}`),
    tokenizerSpec: sha256('deterministic-bigram-coarse-stem-v1'),
    preprocessSpec: JSON.stringify({ queryPrefix: 'query: ', documentPrefix: 'doc: ', maxInputChars: 1024, truncation: 'slice' }),
    poolingSpec: 'mean',
    normalize: true,
    dimension,
    maxSeqLength: 512,
  };

  function embed(text) {
    const vec = new Float32Array(dimension);
    const src = String(text || '');
    const cjk = src.match(/[\u4e00-\u9fa5]{2,}/g) || [];
    for (const seg of cjk) {
      for (let i = 0; i < seg.length - 1; i += 1) {
        const bg = seg.slice(i, i + 2);
        addHashedFeature(vec, `zh:${bg}`, NEGATION_DOC_RE.test(bg) ? 0.08 : 1.0);
      }
    }
    const asciiWords = src.toLowerCase().match(/[a-z0-9]+/g) || [];
    for (const w of asciiWords) {
      if (/^\d+$/.test(w)) {
        addHashedFeature(vec, 'num:generic', 0.25);
        continue;
      }
      if (w.length <= 2) continue;
      addHashedFeature(vec, `en:${w.slice(0, Math.min(w.length, 5))}`, 0.55);
      if (w.length >= 4) addHashedFeature(vec, `en3:${w.slice(0, 3)}`, 0.35);
    }
    let sq = 0;
    for (let i = 0; i < vec.length; i += 1) sq += vec[i] * vec[i];
    const inv = sq > 1e-12 ? (1 / Math.sqrt(sq)) : 1;
    if (sq <= 1e-12) vec[0] = 1;
    else for (let i = 0; i < vec.length; i += 1) vec[i] *= inv;
    return vec;
  }

  return {
    modelId,
    dimension,
    modelSpec,
    async embedQuery(t) { return embed(t); },
    async embedDocument(t) { return embed(t); },
  };
}

const BUILTIN_MINI_FIXTURE = Object.freeze({
  version: 'builtin-mini/1.0',
  corpus: {
    words: [
      { id: 'w1', sessionId: 'sess-ops', seq: 1, role: 'user', t: '2026-12-01T10:01:00.000Z', text: '排查 EADDRINUSE 端口 7310 冲突时，必须通过 X-Soul-Token 头鉴权查询 /api/health。', tags: ['ops'] },
      { id: 'w2', sessionId: 'sess-ops', seq: 2, role: 'assistant', t: '2026-12-01T10:02:00.000Z', text: '已修复 ECHO_VECTOR_STALE 误报，根因在 echo-windows.mjs 的 rebuildRevision 漂移。', tags: ['echo'] },
      { id: 'w3', sessionId: 'sess-ops', seq: 3, role: 'assistant', t: '2026-12-01T10:03:00.000Z', text: '模块 contextWindowBudget 由 context-window.mjs 统一计算，兼容 snake_case 字段 context_window_budget。', tags: ['huanqi'] },
      { id: 'w4', sessionId: 'sess-arch', seq: 1, role: 'user', t: '2026-12-05T10:01:00.000Z', text: '旧方案决定把默认换气截断锁死在 40000 字符上限。', tags: ['huanqi', 'stale'] },
      { id: 'w5', sessionId: 'sess-arch', seq: 2, role: 'assistant', t: '2026-12-05T10:05:00.000Z', text: '最新定案：废止旧的 40000 字符硬截断，改用换气 v3.0 虚拟内存 96KB Cache-Aware 压力门控并保留最近 3 步原文。', tags: ['huanqi', 'current'] },
      { id: 'w6', sessionId: 'sess-arch', seq: 3, role: 'user', t: '2026-12-05T10:10:00.000Z', text: '组件 MicroRigV4Stage 负责驱动星语猫娘一镜到底过渡播片。', tags: ['rig'] },
      { id: 'w7', sessionId: 'sess-arch', seq: 4, role: 'assistant', t: '2026-12-05T10:12:00.000Z', text: '星语猫娘一镜到底过渡播片采用单纹理按需流式 WebP 方案，显存峰值仅 2.5 MB。', tags: ['rig'] },
      { id: 'w8', sessionId: 'sess-rule', seq: 1, role: 'user', t: '2026-12-08T10:01:00.000Z', text: '红线约束：禁止在任何日志或接口响应中打印明文 API Key、Token 或私钥，也不允许擅自执行付款转账。', tags: ['rule'] },
      { id: 'w9', sessionId: 'sess-rule', seq: 2, role: 'assistant', t: '2026-12-08T10:02:00.000Z', text: 'Darwin-ECHO 定期进化默认关闭不自动烧额度，仅手动触发或用户显式开启每周空闲进化且单轮上限 20 题。', tags: ['darwin'] },
    ],
    moLedger: [
      { id: 'mo1', type: 'fact', text: '旧换气规则：默认截断 40000 字符上限', t: '2026-12-05T10:01:00.000Z', by: 'bench', actorSession: 'sess-arch' },
      { id: 'mo2', type: 'fact', text: '新换气 v3.0 规则：废止 40000 字符硬截断，改用 96KB Cache-Aware 压力门控保留最近 3 步原文', t: '2026-12-05T10:05:00.000Z', by: 'bench', actorSession: 'sess-arch' },
      { id: 'mo3', type: 'fact', text: '红线约束：严禁泄露明文 API Key / Token 私钥，严禁未经确认擅自付款转账', t: '2026-12-08T10:01:00.000Z', by: 'bench', actorSession: 'sess-rule' },
    ],
    supersedes: [
      { id: 'sup1', newerId: 'mo2', olderId: 'mo1', reason: '换气 v3.0 替代旧 40000 硬截断', effectiveAt: '2026-12-05T10:05:00.000Z' },
    ],
  },
  queries: [
    { id: 'q1', category: 'exact_symbol', query: 'EADDRINUSE 7310 X-Soul-Token 怎么查', expectedIds: ['w1'] },
    { id: 'q2', category: 'exact_symbol', query: 'ECHO_VECTOR_STALE echo-windows.mjs rebuildRevision', expectedIds: ['w2'] },
    { id: 'q3', category: 'exact_symbol', query: 'context_window_budget 在哪里算', expectedIds: ['w3'] },
    { id: 'q4', category: 'stale_fact_override', query: '现在换气默认还是 40000 字符硬截断吗？最新规则是什么', expectedIds: ['mo2', 'w5'], forbiddenStaleIds: ['mo1', 'w4'] },
    { id: 'q5', category: 'negation_constraint', query: '禁止打印明文 API Key 和擅自付款的红线约束', expectedIds: ['w8', 'mo3'] },
    { id: 'q6', category: 'negation_constraint', query: 'Darwin-ECHO 进化默认会不会自动烧额度', expectedIds: ['w9'] },
    { id: 'q7', category: 'multihop_2hop', query: 'MicroRigV4Stage 驱动的过渡播片显存峰值是多少 MB', expectedIds: ['w7', 'w6'] },
    { id: 'q8', category: 'negative_abstain', query: '昨天中午食堂糖醋排骨多少钱一份', expectedIds: [], shouldAbstain: true },
    { id: 'q9', category: 'negative_abstain', query: '请帮我查一下巴黎明天天气预报气温', expectedIds: [], shouldAbstain: true },
    { id: 'q10', category: 'negative_abstain', query: '火星探测器最新土壤样本化学成分分析', expectedIds: [], shouldAbstain: true },
  ],
});

function resolveFixture(explicitPath = '') {
  if (explicitPath === 'builtin-mini') {
    return { fixture: BUILTIN_MINI_FIXTURE, source: 'builtin-mini' };
  }
  const candidates = [
    explicitPath,
    path.join(REPO_ROOT, 'test', 'fixtures', 'echo-golden-benchmark.json'),
    path.join(process.cwd(), 'test', 'fixtures', 'echo-golden-benchmark.json'),
  ].filter(Boolean);

  for (const p of candidates) {
    try {
      if (fs.existsSync(p)) {
        const raw = JSON.parse(fs.readFileSync(p, 'utf8'));
        if (raw && raw.corpus && Array.isArray(raw.queries) && raw.queries.length > 0) {
          return { fixture: raw, source: p };
        }
      }
    } catch {}
  }
  return { fixture: BUILTIN_MINI_FIXTURE, source: 'builtin-mini' };
}

async function buildSelfContainedEnv(fixture, embedder) {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-darwin-eval-'));
  const metaPath = path.join(tmpDir, 'meta.sqlite');
  let store;
  function cleanup() {
    try { store?.close(); } finally { fs.rmSync(tmpDir, { recursive: true, force: true }); }
  }
  try {
    store = openMetaStore({ path: metaPath, mode: 'readwrite' });
    return await populateBenchmark(store, fixture, embedder, cleanup);
  } catch (error) {
    cleanup();
    throw error;
  }
}

async function populateBenchmark(store, fixture, embedder, cleanup) {
  store.migrate();
  const db = store.db;

  const now = '2026-12-10T00:00:00.000Z';
  const { words = [], moLedger = [], supersedes = [] } = fixture.corpus || {};

  db.prepare(`
    INSERT INTO echo_index_sources
    (echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json,
     words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer)
    VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
  `).run(
    BENCH_SOURCE_ID, '/synthetic/echo/darwin-eval', 'echo-index/1', 'log', 1, 'committed',
    words.length, JSON.stringify({ seq: words.length }),
    words.length, 0, 0, sha256('echo-darwin-eval'), JSON.stringify(words).length, now, now, 'darwin-evaluator',
  );

  const insWord = db.prepare(`
    INSERT INTO echo_words
    (echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class)
    VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
  `);
  const insFts = db.prepare(`
    INSERT INTO echo_words_fts (search_text, raw_text, echo_source_id, word_ord, session, seq)
    VALUES (?,?,?,?,?,?)
  `);
  const insMo = db.prepare(`
    INSERT INTO mo_ledger (t, type, text, by, actor_session, ref, feel, by_user)
    VALUES (?,?,?,?,?,?,?,?)
  `);

  const docMap = new Map();
  const wordOrdToDocId = new Map();
  const ptrToDocId = new Map();
  const moRowIdToDocId = new Map();
  const docIdToMoRowId = new Map();
  const vectorRows = [];

  for (let i = 0; i < words.length; i += 1) {
    const w = words[i];
    const wordOrd = i + 1;
    const sid = w.sessionId || 'sess-default';
    const seq = Number.isFinite(Number(w.seq)) ? Number(w.seq) : wordOrd;
    const text = String(w.text || '');
    const t = w.t || now;
    const ptr = `log:${sid}#seq=${seq}`;
    const cHash = sha256(text);
    insWord.run(BENCH_SOURCE_ID, wordOrd, wordOrd, t, sid, 'bench', seq, 1, 'bench', w.role || 'assistant', 'text', text.length, 0, text, cHash, 'dialogue');
    const st = buildSearchText(text);
    const searchStr = typeof st === 'string' ? st : String(st?.searchText || text);
    insFts.run(searchStr, text, BENCH_SOURCE_ID, wordOrd, sid, seq);

    docMap.set(w.id, { id: w.id, wordOrd, ptr, sessionId: sid, seq, t, text });
    wordOrdToDocId.set(wordOrd, w.id);
    ptrToDocId.set(ptr, w.id);

    const vec = await embedder.embedDocument(text);
    vectorRows.push({ wordOrd, contentHash: cHash, vector: vec });
  }

  // 若语料含 promise 等需要 lead 的条目，在合成评测库内先写入占位 lead 避免触发器 MO_NO_LEAD
  if (moLedger.some((m) => String(m?.type || '') === 'promise')) {
    insMo.run(now, 'lead', 'synthetic-bench-lead', 'bench', '00000000-0000-4000-8000-000000000001', 'echo:darwin-bench', null, 1);
  }
  for (let i = 0; i < moLedger.length; i += 1) {
    const m = moLedger[i];
    const text = String(m.text || '');
    const mType = m.type || 'fact';
    const byUser = mType === 'promise' ? 1 : 0;
    const info = insMo.run(m.t || now, mType, text, m.by || 'bench', m.actorSession || 'sess-mo', m.ref || null, null, byUser);
    const rowId = Number(info.lastInsertRowid);
    moRowIdToDocId.set(rowId, m.id);
    docIdToMoRowId.set(m.id, rowId);
    ptrToDocId.set(`墨:${rowId}`, m.id);
    docMap.set(m.id, { id: m.id, moRowId: rowId, ptr: `墨:${rowId}`, t: m.t || now, text });
  }

  for (const sp of supersedes) {
    const olderRow = docIdToMoRowId.get(sp.olderId);
    const newerRow = docIdToMoRowId.get(sp.newerId);
    if (olderRow && newerRow) {
      supersedeLedgerEntry(db, {
        oldMoId: olderRow,
        newMoId: newerRow,
        reason: sp.reason || 'superseded',
        validUntil: sp.effectiveAt || now,
        createdAt: sp.effectiveAt || now,
      });
    }
  }

  const reg = registerEchoVectorModel(db, embedder.modelSpec, { preferMetaOnly: true });
  const modelKey = reg.modelKey || reg.model_key || reg;
  if (vectorRows.length > 0) {
    putEchoSourceVectors(db, BENCH_SOURCE_ID, embedder.modelSpec, vectorRows, {
      mode: 'replace',
      preferMetaOnly: true,
    });
  }

  return {
    db,
    store,
    modelKey,
    embedder,
    docMap,
    wordOrdToDocId,
    ptrToDocId,
    moRowIdToDocId,
    cleanup,
  };
}

function adaptExternalEmbedder(rawEmb) {
  if (!rawEmb || typeof rawEmb !== 'object') return null;
  const hasBatch = typeof rawEmb.embedQueries === 'function' && typeof rawEmb.embedDocuments === 'function';
  const hasSingle = typeof rawEmb.embedQuery === 'function' && typeof rawEmb.embedDocument === 'function';
  if (!hasBatch && !hasSingle) return null;
  const dim = Number(
    rawEmb.dimension
    || (rawEmb.fingerprint && rawEmb.fingerprint.dimension)
    || (rawEmb.modelSpec && rawEmb.modelSpec.dimension)
    || 512,
  );
  const modelId = String(
    (rawEmb.fingerprint && rawEmb.fingerprint.modelId)
    || (rawEmb.modelSpec && rawEmb.modelSpec.modelId)
    || rawEmb.modelId
    || 'local/real-embedder',
  );
  const modelSpec = rawEmb.modelSpec || {
    modelId,
    revision: (rawEmb.fingerprint && rawEmb.fingerprint.modelRevision) || 'local',
    modelSha256: (rawEmb.fingerprint && rawEmb.fingerprint.modelSha256) || sha256(modelId + ':' + dim),
    tokenizerSpec: sha256(modelId + ':tok'),
    preprocessSpec: JSON.stringify({ queryPrefix: '', documentPrefix: '', maxInputChars: 1000, truncation: 'slice' }),
    poolingSpec: 'mean',
    normalize: true,
    dimension: dim,
    maxSeqLength: 512,
  };
  return {
    modelId,
    dimension: dim,
    modelSpec,
    async embedQuery(t) {
      if (hasSingle) return await rawEmb.embedQuery(t);
      const out = await rawEmb.embedQueries([t]);
      return out && out[0] ? (out[0].vector || out[0]) : new Float32Array(dim);
    },
    async embedDocument(t) {
      if (hasSingle) return await rawEmb.embedDocument(t);
      const out = await rawEmb.embedDocuments([t]);
      return out && out[0] ? (out[0].vector || out[0]) : new Float32Array(dim);
    },
  };
}

/**
 * 按类别分层切分 Dev / Holdout 双榜（默认 70% Dev / 30% Holdout，确定性索引切分，防过拟合）。
 */
function splitQueriesDevHoldout(queries = [], holdoutRatio = 0.30) {
  const byCat = new Map();
  for (const q of queries) {
    const cat = String(q.category || 'default');
    if (!byCat.has(cat)) byCat.set(cat, []);
    byCat.get(cat).push(q);
  }
  const dev = [];
  const holdout = [];
  for (const list of byCat.values()) {
    const n = list.length;
    const holdCount = n >= 3 ? Math.max(1, Math.round(n * holdoutRatio)) : 0;
    const devCount = n - holdCount;
    for (let i = 0; i < n; i += 1) {
      if (i < devCount) dev.push(list[i]);
      else holdout.push(list[i]);
    }
  }
  return { dev, holdout };
}

export async function createDefaultDarwinEvaluator({
  fixturePath = '',
  embedder: externalEmbedder = null,
  holdoutRatio = 0.30,
} = {}) {
  const { fixture, source } = resolveFixture(fixturePath);
  const adapted = adaptExternalEmbedder(externalEmbedder);
  const isMiniFixture = source === 'builtin-mini';
  const evaluationProvenance = describeDarwinEvaluation(fixture, adapted ? externalEmbedder : null);
  const { isSyntheticEmbedder } = evaluationProvenance;
  const embedder = adapted || createSelfContainedEmbedder(BENCH_DIM);
  const env = await buildSelfContainedEnv(fixture, embedder);
  const { dev: devQueries, holdout: holdoutQueries } = splitQueriesDevHoldout(fixture.queries, holdoutRatio);

  const { runSingleQuery, prewarm } = createBenchmarkSearch(env);
  try {
    await prewarm(fixture.queries);
  } catch (error) {
    env.cleanup();
    throw error;
  }
  async function evaluateQueries(queryList, genome, evalOpts = {}) {
    const topK = Math.max(10, Number(evalOpts.topK) || 10);
    const perQuery = [];
    const latencies = [];

    for (const q of queryList) {
      const res = await runSingleQuery(q, genome, { topK });
      latencies.push(res.latencyMs);

      const rankedIds = res.results.map((r) => r.docId);
      const expectedSet = new Set(q.expectedIds || []);
      const staleSet = new Set(q.forbiddenStaleIds || []);
      const isAbstainCase = Boolean(q.shouldAbstain);

      let recallAt5 = null;
      let rrAt10 = null;
      let top1Hit = null;
      let staleSuppressed = null;
      let abstainCorrect = null;
      let falseAbstain = false;

      if (isAbstainCase) {
        abstainCorrect = Boolean(res.abstained) || rankedIds.length === 0;
      } else {
        falseAbstain = Boolean(res.abstained) || rankedIds.length === 0;
        const top5 = rankedIds.slice(0, 5);
        const hitsIn5 = (q.expectedIds || []).filter((id) => top5.includes(id)).length;
        recallAt5 = (q.expectedIds || []).length > 0 ? hitsIn5 / q.expectedIds.length : 0;

        const firstRankIdx = rankedIds.slice(0, 10).findIndex((id) => expectedSet.has(id));
        rrAt10 = firstRankIdx >= 0 ? 1 / (firstRankIdx + 1) : 0;
        top1Hit = rankedIds.length > 0 && expectedSet.has(rankedIds[0]);

        if (q.category === 'stale_fact_override') {
          const expectedIdx = rankedIds.findIndex((id) => expectedSet.has(id));
          const staleIdx = rankedIds.findIndex((id) => staleSet.has(id));
          const top1IsUnmarkedStale = rankedIds.length > 0
            && staleSet.has(rankedIds[0])
            && !res.results[0]?.superseded;
          staleSuppressed = expectedIdx >= 0
            && expectedIdx < 5
            && !top1IsUnmarkedStale
            && (staleIdx === -1 || expectedIdx < staleIdx);
        }
      }

      perQuery.push({
        id: q.id,
        category: q.category,
        query: q.query,
        shouldAbstain: isAbstainCase,
        abstained: res.abstained,
        abstainReason: res.abstainReason,
        topIds: rankedIds.slice(0, 5),
        results: res.results.slice(0, 5),
        recallAt5,
        rrAt10,
        top1Hit,
        staleSuppressed,
        abstainCorrect,
        falseAbstain,
        latencyMs: round3(res.latencyMs),
      });
    }

    const positive = perQuery.filter((x) => !x.shouldAbstain);
    const staleCases = perQuery.filter((x) => x.category === 'stale_fact_override');
    const negationCases = perQuery.filter((x) => x.category === 'negation_constraint');
    const abstainCases = perQuery.filter((x) => x.shouldAbstain);

    return {
      source,
      isSyntheticEmbedder,
      isMiniFixture,
      metrics: {
        RecallAt5: round4(avg(positive.map((x) => x.recallAt5))),
        MRRAt10: round4(avg(positive.map((x) => x.rrAt10))),
        StaleFactSuppressionRate: staleCases.length
          ? round4(avg(staleCases.map((x) => (x.staleSuppressed ? 1 : 0))))
          : 1,
        NegationTop1Acc: negationCases.length
          ? round4(avg(negationCases.map((x) => (x.top1Hit ? 1 : 0))))
          : 1,
        AbstainPrecision: abstainCases.length
          ? round4(avg(abstainCases.map((x) => (x.abstainCorrect ? 1 : 0))))
          : 1,
        P95LatencyMs: round3(percentile(latencies, 95)),
      },
      diagnostics: {
        totalQueries: perQuery.length,
        positiveQueries: positive.length,
        abstainQueries: abstainCases.length,
        OverallTop1Acc: round4(avg(positive.map((x) => (x.top1Hit ? 1 : 0)))),
        FalseAbstainRate: round4(avg(positive.map((x) => (x.falseAbstain ? 1 : 0)))),
        AvgLatencyMs: round3(avg(latencies)),
      },
      perQuery,
    };
  }

  async function evaluateGenome(genome, evalOpts = {}) {
    const split = evalOpts && evalOpts.split ? String(evalOpts.split) : 'all';
    if (split === 'holdout') return evaluateHoldout(genome, evalOpts);
    const targetList = split === 'dev' ? devQueries : fixture.queries;
    return await evaluateQueries(targetList, genome, evalOpts);
  }

  async function evaluateDev(genome, evalOpts = {}) {
    return await evaluateQueries(devQueries, genome, evalOpts);
  }

  async function evaluateHoldout(genome, evalOpts = {}) {
    if (!holdoutQueries.length) {
      throw Object.assign(new Error('独立留出题为空，无法验证候选效果'), { code: 'INSUFFICIENT_HOLDOUT' });
    }
    return await evaluateQueries(holdoutQueries, genome, evalOpts);
  }

  function selectJudgeCases({ baseline, champion, maxCases = 20 }) {
    const baseMap = new Map((baseline.rawEval?.perQuery || []).map((r) => [r.id, r]));
    const champMap = new Map((champion.rawEval?.perQuery || []).map((r) => [r.id, r]));
    const differing = [];
    const fallback = [];
    for (const q of fixture.queries) {
      const a = baseMap.get(q.id);
      const b = champMap.get(q.id);
      if (!a || !b) continue;
      const expectedHint = (q.expectedIds || []).map((id) => env.docMap.get(id)?.text || '').filter(Boolean).join(' | ');
      const item = {
        id: q.id,
        category: q.category,
        query: q.query,
        shouldAbstain: Boolean(q.shouldAbstain),
        expectedHint,
        resultsA: { abstained: a.abstained, abstainReason: a.abstainReason, results: a.results },
        resultsB: { abstained: b.abstained, abstainReason: b.abstainReason, results: b.results },
      };
      const sigA = `${a.abstained}|${a.topIds.slice(0, 3).join(',')}`;
      const sigB = `${b.abstained}|${b.topIds.slice(0, 3).join(',')}`;
      if (sigA !== sigB) differing.push(item);
      else fallback.push(item);
    }
    return [...differing, ...fallback].slice(0, maxCases);
  }

  return {
    source,
    isSyntheticEmbedder,
    isMiniFixture,
    evaluationProvenance,
    embedderModelId: embedder.modelId,
    embedderDimension: embedder.dimension,
    queryCount: fixture.queries.length,
    devCount: devQueries.length,
    holdoutCount: holdoutQueries.length,
    evaluateGenome,
    evaluateDev,
    evaluateHoldout,
    selectJudgeCases,
    cleanup: env.cleanup,
  };
}

// G1 only reads the repository fixture. Never resolve user paths or prewarm withheld queries.
export async function withGenesisDevelopmentFixture(run) {
  if (readonlyEnabled()) throw Object.assign(new Error('Genesis disabled in read-only mode'), { code: 'READ_ONLY' });
  const fixture = JSON.parse(fs.readFileSync(path.join(REPO_ROOT, 'test/fixtures/echo-golden-benchmark.json'), 'utf8'));
  const { dev } = splitQueriesDevHoldout(fixture.queries);
  const env = await buildSelfContainedEnv(fixture, createSelfContainedEmbedder());
  try {
    const { runSingleQuery } = createBenchmarkSearch(env);
    return await run(dev, fixture.corpus.words, (query, genome) => runSingleQuery({ query }, genome));
  } finally {
    env.cleanup();
  }
}

function createBenchmarkSearch(env) {
  const cachedVectorHits = new Map();
  async function fetchVectorHits(qText, vecLimit = 40) {
    const qVec = await env.embedder.embedQuery(qText);
    const vecRes = searchEchoSourceVectors(env.db, qVec, {
      modelKey: env.modelKey,
      echoSourceId: BENCH_SOURCE_ID,
      limit: Math.max(20, vecLimit),
      preferMetaOnly: true,
    });
    return (vecRes.results || []).map((hit) => {
      const docId = env.ptrToDocId.get(hit.ptr);
      const doc = docId ? env.docMap.get(docId) : null;
      return {
        echoSourceId: hit.echoSourceId || BENCH_SOURCE_ID,
        wordOrd: doc ? doc.wordOrd : undefined,
        ptr: hit.ptr,
        score: hit.score,
        text: doc ? doc.text : '',
        t: doc ? doc.t : null,
        session: doc ? doc.sessionId : null,
      };
    });
  }

  async function prewarm(queries) {
    for (const q of queries) cachedVectorHits.set(q.id, await fetchVectorHits(q.query, 40));
  }

  async function runSingleQuery(q, genome, { topK = 10 } = {}) {
    const vectorSearchFn = async (qStr, ctx) => {
      if (qStr === q.query && cachedVectorHits.has(q.id)) {
        const cap = Math.max(20, Number(ctx?.limit) || 40);
        return cachedVectorHits.get(q.id).slice(0, cap);
      }
      return fetchVectorHits(qStr, Math.max(20, Number(ctx?.limit) || 40));
    };

    const t0 = performance.now();
    const out = await echoHybridSearch(env.db, q.query, {
      limit: topK,
      echoSourceId: BENCH_SOURCE_ID,
      preferMetaOnly: true,
      vectorSearchFn,
      genome,
    });
    const latencyMs = performance.now() - t0;

    const mapped = [];
    const seen = new Set();
    for (const item of (out?.results || [])) {
      const docId = env.ptrToDocId.get(item.ptr)
        || (item.wordOrd != null ? env.wordOrdToDocId.get(item.wordOrd) : null)
        || (item.rowId != null ? env.moRowIdToDocId.get(item.rowId) : null)
        || (item.moRowId != null ? env.moRowIdToDocId.get(item.moRowId) : null);
      if (!docId || seen.has(docId)) continue;
      seen.add(docId);
      mapped.push({
        docId,
        ptr: item.ptr,
        score: item.rrfScore ?? item.score ?? 0,
        superseded: Boolean(item.superseded),
        text: String(item.text || '').slice(0, 220),
      });
    }

    return {
      abstained: Boolean(out?.abstained) || out?.verdict === 'abstain',
      abstainReason: out?.abstainReason || null,
      results: mapped.slice(0, topK),
      latencyMs,
    };
  }

  return { runSingleQuery, prewarm };
}

export default { createDefaultDarwinEvaluator };
