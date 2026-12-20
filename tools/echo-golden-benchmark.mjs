#!/usr/bin/env node
/**
 * ECHO Golden Benchmark Runner
 *
 * Loads the 80-question synthetic benchmark fixture into an isolated temporary
 * SQLite database (using the real AgentSoul v14 meta schema + FTS5 + vectors),
 * evaluates retrieval across 5 real failure modes, and reports 6 core metrics:
 *   - Recall@5
 *   - MRR@10
 *   - StaleFactSuppressionRate
 *   - NegationTop1Acc
 *   - AbstainPrecision
 *   - P95LatencyMs
 *
 * CLI usage:
 *   node tools/echo-golden-benchmark.mjs --mode=legacy
 *   node tools/echo-golden-benchmark.mjs --mode=hybrid
 *   node tools/echo-golden-benchmark.mjs --mode=compare [--json]
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { performance } from 'node:perf_hooks';
import { fileURLToPath, pathToFileURL } from 'node:url';

import {
  openMetaStore,
  buildSearchText,
  registerEchoVectorModel,
  putEchoSourceVectors,
  searchEchoSourceVectors,
} from '../src/db/index.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');
const DEFAULT_FIXTURE_PATH = path.join(REPO_ROOT, 'test', 'fixtures', 'echo-golden-benchmark.json');
const REAL_HYBRID_MODULE_PATH = path.join(REPO_ROOT, 'src', 'db', 'echo-hybrid-search.mjs');
const REAL_LEDGER_SERVICE_PATH = path.join(REPO_ROOT, 'src', 'db', 'ledger-service.mjs');

const BENCH_SOURCE_ID = 'echo-golden-bench-src';
const BENCH_DIM = 128;

const sha256 = (text) => createHash('sha256').update(String(text), 'utf8').digest('hex');

// ============================================================================
// Linguistic & Symbol Helpers (General-purpose, zero dataset hardcoding)
// ============================================================================

const NEGATION_QUERY_RE = /(不要|禁止|严禁|绝对不能|绝不允许|不允许|绝不|不可|不得|切勿|不应|别自动|不要自动)/;
const NEGATION_DOC_RE = /(不要|禁止|严禁|绝对不能|绝不允许|不允许|绝不|不可|不得|切勿|不应|禁令|红线|拒绝写入|拦截|中止事务)/;
const POSITIVE_ONLY_DOC_RE = /(允许|可以|支持|正常|指南|指引|能力|方便|便利|规则|配置)/;

// High-frequency Chinese functional/generic words that carry low discriminative signal
const GENERIC_ZH_STOP = new Set([
  '日志', '报错', '配置', '修改', '界面', '加载', '处理', '怎么', '如何', '排查',
  '什么', '原因', '步骤', '优化', '问题', '系统', '文件', '当前', '现在', '默认',
  '方式', '方案', '方法', '情况', '时候', '建议', '需要', '进行', '使用', '通过',
  '一个', '哪些', '哪个', '哪类', '多少', '是否', '以及', '或者', '如果', '关于',
  '已经', '可以', '能够', '应该', '必须', '这个', '那个', '这里', '那里', '常规',
  '日常', '记录', '说明', '相关', '出现', '发生', '导致', '影响', '解决', '修复',
  '怎么办', '怎么解', '怎么判', '是什么', '是多少', '在哪里', '有哪些', '为什么',
]);

// Extract high-precision engineering symbols (versions, error codes, CLI flags, APIs, identifiers)
export function extractExactSymbols(text) {
  const src = String(text || '');
  const found = new Set();
  const patterns = [
    /\bv\d+\.\d+(?:\.\d+)?(?:-[A-Za-z0-9.]+)?\b/g,
    /\b[A-Z][A-Z0-9]{1,}(?:_[A-Z0-9]+){1,}\b/g,
    /\bE[A-Z]{4,}(?:\s+\d{2,5})?\b/g,
    /(?:^|[\s(「"'`])(--[a-z][a-z0-9-]{2,})\b/gi,
    /\/api\/[a-z0-9_/-]+/gi,
    /\bHTTP\s+\d{3}(?:\s+[A-Za-z-]+)?\b/g,
    /\bPRAGMA\s+[a-z_]+(?:\s*=\s*[A-Za-z0-9_]+)?\b/gi,
    /\b[a-z]+(?:[A-Z][a-z0-9]+){1,}\b/g,
    /\b[A-Z][a-z0-9]+(?:[A-Z][A-Za-z0-9]*){1,}\b/g,
    /\b[a-z][a-z0-9]*(?:_[a-z0-9]+){1,}\b/g,
    /\b[a-z0-9_.-]+\.(?:mjs|js|ts|json|sqlite|db|md|rs|toml)\b/gi,
    /\b[a-z]+(?:\.[a-z][A-Za-z0-9]+)+\b/g,
    /\b[A-Z][a-zA-Z0-9]+-[A-Z0-9]+\b/g,
  ];
  for (const re of patterns) {
    re.lastIndex = 0;
    let m;
    while ((m = re.exec(src)) !== null) {
      const val = (m[1] || m[0]).trim();
      if (val.length >= 3) found.add(val);
    }
  }
  return Array.from(found);
}

// Extract Latin technical terms (e.g., PostgreSQL, Kubernetes, Redis, Stripe)
function extractLatinTechTerms(text) {
  const src = String(text || '');
  const out = new Set();
  const matches = src.match(/[A-Za-z][A-Za-z0-9_.-]{2,}/g) || [];
  const trivial = new Set(['the', 'and', 'for', 'with', 'from', 'that', 'this', 'api', 'http', 'sql', 'cli', 'src', 'log', 'req', 'min']);
  for (const m of matches) {
    const low = m.toLowerCase();
    if (!trivial.has(low)) out.add(low);
  }
  return Array.from(out);
}

// Extract Chinese 2-char bigrams & quoted entity names
function extractQuotedEntities(text) {
  const src = String(text || '');
  const out = [];
  const re = /[“"「『]([^”"」』]{2,24})[”"」』]/g;
  let m;
  while ((m = re.exec(src)) !== null) {
    out.push(m[1].trim());
  }
  return out;
}

function extractCjkBigrams(text) {
  const src = String(text || '');
  const runs = src.match(/[\u4e00-\u9fff]{2,}/g) || [];
  const out = [];
  for (const run of runs) {
    for (let i = 0; i + 1 < run.length; i += 1) {
      out.push(run.slice(i, i + 2));
    }
  }
  return out;
}

function extractInformativeTokens(text) {
  const bigrams = extractCjkBigrams(text).filter((bg) => !GENERIC_ZH_STOP.has(bg));
  const latin = extractLatinTechTerms(text);
  const quoted = extractQuotedEntities(text);
  return { bigrams, latin, quoted };
}

// ============================================================================
// Deterministic Offline Embedder (Simulates realistic dense embedding traits)
// ============================================================================

function fnv1a32(str, seed = 2166136261) {
  let h = seed >>> 0;
  for (let i = 0; i < str.length; i += 1) {
    h ^= str.charCodeAt(i);
    h = Math.imul(h, 16777619) >>> 0;
  }
  return h;
}

function addHashedFeature(vec, key, weight) {
  const h1 = fnv1a32(key, 2166136261);
  const h2 = fnv1a32(key, 33554467);
  const i1 = h1 % vec.length;
  const i2 = h2 % vec.length;
  const s1 = (h1 & 1) === 0 ? 1 : -1;
  const s2 = (h2 & 1) === 0 ? 1 : -1;
  vec[i1] += s1 * weight;
  vec[i2] += s2 * weight * 0.5;
}

function l2Normalize(vec) {
  let sq = 0;
  for (let i = 0; i < vec.length; i += 1) sq += vec[i] * vec[i];
  if (sq <= 1e-12) {
    vec[0] = 1;
    return vec;
  }
  const inv = 1 / Math.sqrt(sq);
  for (let i = 0; i < vec.length; i += 1) vec[i] *= inv;
  return vec;
}

function cosineSim(a, b) {
  let dot = 0;
  const n = Math.min(a.length, b.length);
  for (let i = 0; i < n; i += 1) dot += a[i] * b[i];
  return dot;
}

/**
 * Deterministic 128-dim offline embedder that reproduces real-world dense-vector
 * strengths and weaknesses:
 *  - Strong topical clustering on Chinese bigrams & coarse English stems
 *  - Weak precision on exact versions/error-codes/numbers (blurred sub-tokens)
 *  - Near-blindness to negation polarity ("不要开启" vs "允许开启")
 *  - Over-activates on generic dev words ("日志", "配置", "报错", "排查")
 */
export function createDeterministicEmbedder(dimension = BENCH_DIM) {
  const modelId = 'bench/deterministic-dense-v1';
  const revision = 'r1';
  const modelSpec = {
    modelId,
    revision,
    modelSha256: sha256(`${modelId}:${revision}:${dimension}`),
    tokenizerSpec: sha256('deterministic-bigram-coarse-stem-v1'),
    preprocessSpec: JSON.stringify({
      queryPrefix: 'query: ',
      documentPrefix: 'doc: ',
      maxInputChars: 1024,
      truncation: 'slice',
    }),
    poolingSpec: 'mean',
    normalize: true,
    dimension,
    maxSeqLength: 512,
  };

  function embed(text) {
    const vec = new Float32Array(dimension);
    const src = String(text || '');

    // 1. Chinese bigrams (topic clustering; negation bigrams heavily downweighted like real dense models)
    const bigrams = extractCjkBigrams(src);
    for (const bg of bigrams) {
      const isNeg = NEGATION_DOC_RE.test(bg);
      const weight = isNeg ? 0.08 : 1.0;
      addHashedFeature(vec, `zh:${bg}`, weight);
    }

    // 2. Coarse English stems (blurring digits & splitting symbols simulates dense symbol confusion)
    const asciiWords = src.toLowerCase().match(/[a-z0-9]+/g) || [];
    for (const w of asciiWords) {
      if (/^\d+$/.test(w)) {
        // Dense models weakly distinguish port/version digits like 3002 vs 7310 or 2.6.1 vs 2.5.0
        addHashedFeature(vec, 'num:generic', 0.25);
        continue;
      }
      if (w.length <= 2) continue;
      // Split camel/prefix roughly into 4-char coarse stem
      const stem = w.slice(0, Math.min(w.length, 5));
      addHashedFeature(vec, `en:${stem}`, 0.55);
      // Slight shared bucket for common prefixes (echo_, meta_, migration, etc.)
      if (w.length >= 4) addHashedFeature(vec, `en3:${w.slice(0, 3)}`, 0.35);
    }

    // 3. Shared generic dev-topic anchor (makes generic negative queries look deceptively similar)
    const devTopicTerms = ['日志', '报错', '配置', '修改', '界面', '加载', '数据库', '索引', '排查', '超时', '内存', '缓存', '流水线', '集群', '服务', '端口', '权限'];
    for (const t of devTopicTerms) {
      if (src.includes(t)) addHashedFeature(vec, `topic:${t}`, 0.85);
    }

    return l2Normalize(vec);
  }

  return {
    kind: 'deterministic',
    isSynthetic: true,
    modelId,
    dimension,
    modelSpec,
    async embedQuery(text) { return embed(text); },
    async embedDocument(text) { return embed(text); },
  };
}

/**
 * Optional HTTP embedder for real local/remote embedding endpoints
 * (Ollama /api/embeddings or OpenAI-compatible /v1/embeddings).
 */
export function createHttpEmbedder({ url, model, apiKey = '' }) {
  if (!url || !model) {
    throw new Error('HTTP embedder requires both url and model');
  }
  let detectedDim = null;
  async function callEmbed(text) {
    const headers = { 'content-type': 'application/json' };
    if (apiKey) headers.authorization = `Bearer ${apiKey}`;
    const isOllama = /\/api\/embeddings\b/i.test(url);
    const body = isOllama ? { model, prompt: text } : { model, input: text };
    const res = await fetch(url, { method: 'POST', headers, body: JSON.stringify(body) });
    if (!res.ok) throw new Error(`HTTP embedder failed (${res.status}): ${await res.text()}`);
    const data = await res.json();
    const arr = isOllama ? data.embedding : data?.data?.[0]?.embedding;
    if (!Array.isArray(arr) || arr.length === 0) throw new Error('HTTP embedder returned empty embedding');
    detectedDim = arr.length;
    return l2Normalize(Float32Array.from(arr));
  }
  return {
    kind: 'http',
    modelId: `http/${model}`,
    get dimension() { return detectedDim || BENCH_DIM; },
    async init() {
      await callEmbed('probe');
      this.modelSpec = {
        modelId: `http/${model}`,
        revision: 'live',
        modelSha256: sha256(`http:${url}:${model}:${detectedDim}`),
        tokenizerSpec: sha256(`http-tok:${model}`),
        preprocessSpec: JSON.stringify({ queryPrefix: '', documentPrefix: '', maxInputChars: 2048, truncation: 'slice' }),
        poolingSpec: 'cls',
        normalize: true,
        dimension: detectedDim,
        maxSeqLength: 512,
      };
    },
    embedQuery: callEmbed,
    embedDocument: callEmbed,
  };
}

// ============================================================================
// Fixture Loader & Temporary SQLite Environment Builder
// ============================================================================

export function loadBenchmarkFixture(fixturePath = DEFAULT_FIXTURE_PATH) {
  const abs = path.resolve(fixturePath);
  const raw = fs.readFileSync(abs, 'utf8').replace(/^\uFEFF/, '');
  const data = JSON.parse(raw);
  if (!data || typeof data !== 'object' || !data.corpus || !Array.isArray(data.queries)) {
    throw new Error(`Invalid benchmark fixture format: ${abs}`);
  }
  return { path: abs, data };
}

export async function buildBenchmarkEnv(fixture, embedder, options = {}) {
  if (typeof embedder.init === 'function') await embedder.init();
  const { words = [], moLedger = [], supersedes = [], graphEdges = [] } = fixture.corpus;
  // Batch ONNX document encoding. The baseline and candidate share this exact index.
  const documents = [...words, ...moLedger];
  const preencoded = new Map();
  if (typeof embedder.embedDocuments === 'function') {
    for (let i = 0; i < documents.length; i += 16) {
      const batch = documents.slice(i, i + 16);
      const vectors = await embedder.embedDocuments(batch.map((d) => d.text));
      batch.forEach((d, j) => preencoded.set(d, vectors[j].vector || vectors[j]));
    }
  }
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-golden-bench-'));
  const metaPath = path.join(tmpDir, 'meta.sqlite');
  const store = openMetaStore({ path: metaPath, mode: 'readwrite' });
  store.migrate();
  const db = store.db;

  const now = '2026-12-10T00:00:00.000Z';

  // 1. Seed authoritative echo_index_sources
  db.prepare([
    'INSERT INTO echo_index_sources',
    '(echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json,',
    ' words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer)',
    'VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
  ].join(' ')).run(
    BENCH_SOURCE_ID,
    '/synthetic/echo/golden-benchmark',
    'echo-index/1',
    'log',
    1,
    'committed',
    words.length,
    JSON.stringify({ seq: words.length }),
    words.length,
    0,
    0,
    sha256('echo-golden-benchmark-source'),
    JSON.stringify(words).length,
    now,
    now,
    'echo-golden-benchmark',
  );

  // 2. Auxiliary benchmark metadata tables (supersedes, graph edges, mo FTS, unified doc map)
  db.exec(`
    CREATE TABLE bench_docs (
      doc_id TEXT PRIMARY KEY,
      source_kind TEXT NOT NULL,
      word_ord INTEGER,
      mo_row_id INTEGER,
      session_id TEXT,
      t TEXT NOT NULL,
      text TEXT NOT NULL,
      tags_json TEXT NOT NULL
    );
    CREATE VIRTUAL TABLE bench_mo_fts USING fts5(
      search_text,
      raw_text,
      doc_id UNINDEXED,
      tokenize='unicode61 remove_diacritics 0'
    );
    CREATE TABLE bench_supersedes (
      id TEXT PRIMARY KEY,
      newer_id TEXT NOT NULL,
      older_id TEXT NOT NULL,
      reason TEXT NOT NULL,
      effective_at TEXT NOT NULL
    );
    CREATE TABLE bench_graph_edges (
      id TEXT PRIMARY KEY,
      src_id TEXT NOT NULL,
      dst_id TEXT NOT NULL,
      kind TEXT NOT NULL,
      weight REAL NOT NULL,
      bridge_entity TEXT
    );
    CREATE INDEX idx_bench_edges_src ON bench_graph_edges (src_id);
    CREATE INDEX idx_bench_edges_dst ON bench_graph_edges (dst_id);
    CREATE INDEX idx_bench_supersedes_older ON bench_supersedes (older_id);
    CREATE INDEX idx_bench_supersedes_newer ON bench_supersedes (newer_id);
  `);

  const insWord = db.prepare([
    'INSERT INTO echo_words',
    '(echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class)',
    'VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
  ].join(' '));
  const insWordFts = db.prepare(
    'INSERT INTO echo_words_fts (search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?,?,?,?,?,?)',
  );
  const insMo = db.prepare(
    'INSERT INTO mo_ledger (t, type, text, by, actor_session, ref, feel, by_user) VALUES (?,?,?,?,?,?,?,?)',
  );
  const insMoFts = db.prepare(
    'INSERT INTO bench_mo_fts (search_text, raw_text, doc_id) VALUES (?,?,?)',
  );
  const insDoc = db.prepare(
    'INSERT INTO bench_docs (doc_id, source_kind, word_ord, mo_row_id, session_id, t, text, tags_json) VALUES (?,?,?,?,?,?,?,?)',
  );

  const docMap = new Map();
  const wordOrdToDocId = new Map();
  const ptrToDocId = new Map();
  const moRowIdToDocId = new Map();
  const docIdToMoRowId = new Map();
  const vectorRows = [];
  const allDocVectors = new Map();

  for (let i = 0; i < words.length; i += 1) {
    const w = words[i];
    const wordOrd = i;
    const contentHash = sha256(`${BENCH_SOURCE_ID}|${wordOrd}|${w.text}`);
    insWord.run(
      BENCH_SOURCE_ID,
      wordOrd,
      i + 1,
      w.t,
      w.sessionId,
      'bench-ws',
      w.seq,
      i,
      'log',
      w.role || 'assistant',
      w.kind || 'dialogue',
      w.text.length,
      0,
      w.text,
      contentHash,
      'dialogue',
    );
    const { searchText } = buildSearchText(w.text);
    insWordFts.run(searchText, w.text, BENCH_SOURCE_ID, wordOrd, w.sessionId, w.seq);
    insDoc.run(w.id, 'word', wordOrd, null, w.sessionId, w.t, w.text, JSON.stringify(w.tags || []));

    const vec = preencoded.get(w) || await embedder.embedDocument(w.text);
    vectorRows.push({ wordOrd, contentHash, vector: vec });
    allDocVectors.set(w.id, vec);
    wordOrdToDocId.set(wordOrd, w.id);
    ptrToDocId.set(`log:${w.sessionId}#seq=${w.seq}`, w.id);
    docMap.set(w.id, {
      id: w.id,
      sourceKind: 'word',
      wordOrd,
      sessionId: w.sessionId,
      t: w.t,
      tMs: Date.parse(w.t) || 0,
      text: w.text,
      lowerText: w.text.toLowerCase(),
      tags: w.tags || [],
      symbols: extractExactSymbols(w.text),
    });
  }

  // Register real ECHO vector model and store real word vectors in SQLite
  const regModel = registerEchoVectorModel(db, embedder.modelSpec, { preferMetaOnly: true });
  putEchoSourceVectors(db, BENCH_SOURCE_ID, embedder.modelSpec, vectorRows, {
    mode: 'replace',
    preferMetaOnly: true,
  });

  // Insert mo_ledger records + vectors
  for (let i = 0; i < moLedger.length; i += 1) {
    const m = moLedger[i];
    const info = insMo.run(
      m.t,
      m.type || 'fact',
      m.text,
      m.by || 'bench-architect',
      'bench-session-0001',
      m.ref || null,
      null,
      0,
    );
    const moRowId = Number(info.lastInsertRowid);
    const { searchText } = buildSearchText(m.text);
    insMoFts.run(searchText, m.text, m.id);
    insDoc.run(m.id, 'mo', null, moRowId, 'mo', m.t, m.text, JSON.stringify(m.tags || []));

    const vec = preencoded.get(m) || await embedder.embedDocument(m.text);
    allDocVectors.set(m.id, vec);
    moRowIdToDocId.set(moRowId, m.id);
    docIdToMoRowId.set(m.id, moRowId);
    ptrToDocId.set(`墨:${moRowId}`, m.id);
    docMap.set(m.id, {
      id: m.id,
      sourceKind: 'mo',
      moRowId,
      sessionId: 'mo',
      t: m.t,
      tMs: Date.parse(m.t) || 0,
      text: m.text,
      lowerText: m.text.toLowerCase(),
      tags: m.tags || [],
      symbols: extractExactSymbols(m.text),
    });
  }

  // Insert supersedes (both benchmark table AND real mo_ledger_supersede if available)
  let realLedgerSvc = null;
  if (fs.existsSync(REAL_LEDGER_SERVICE_PATH)) {
    try {
      realLedgerSvc = await import(pathToFileURL(REAL_LEDGER_SERVICE_PATH).href);
      if (typeof realLedgerSvc.ensureSupersedeTable === 'function') {
        realLedgerSvc.ensureSupersedeTable(db);
      }
    } catch {
      realLedgerSvc = null;
    }
  }

  const insSup = db.prepare(
    'INSERT INTO bench_supersedes (id, newer_id, older_id, reason, effective_at) VALUES (?,?,?,?,?)',
  );
  const supersededByMap = new Map();
  const supersedesMap = new Map();
  for (const s of supersedes) {
    insSup.run(s.id, s.newerId, s.olderId, s.reason || '', s.effectiveAt || now);
    supersededByMap.set(s.olderId, s.newerId);
    if (!supersedesMap.has(s.newerId)) supersedesMap.set(s.newerId, []);
    supersedesMap.get(s.newerId).push(s.olderId);

    // Wire real bitemporal supersede chain for mo_ledger pairs
    const oldMoId = docIdToMoRowId.get(s.olderId);
    const newMoId = docIdToMoRowId.get(s.newerId);
    if (oldMoId && newMoId && realLedgerSvc && typeof realLedgerSvc.supersedeLedgerEntry === 'function') {
      realLedgerSvc.supersedeLedgerEntry(db, {
        oldMoId,
        newMoId,
        reason: s.reason || '',
        validUntil: s.effectiveAt || now,
        createdAt: s.effectiveAt || now,
      });
    }
  }

  const insEdge = db.prepare(
    'INSERT INTO bench_graph_edges (id, src_id, dst_id, kind, weight, bridge_entity) VALUES (?,?,?,?,?,?)',
  );
  const adjacency = new Map();
  const addAdj = (u, v, edge) => {
    if (!adjacency.has(u)) adjacency.set(u, []);
    adjacency.get(u).push({ dstId: v, kind: edge.kind, weight: edge.weight, bridgeEntity: edge.bridgeEntity });
  };
  for (const e of graphEdges) {
    insEdge.run(e.id, e.srcId, e.dstId, e.kind, e.weight ?? 1.0, e.bridgeEntity || null);
    addAdj(e.srcId, e.dstId, e);
    addAdj(e.dstId, e.srcId, { ...e, weight: (e.weight ?? 1.0) * 0.7 });
  }

  // Compute corpus-level IDF statistics over CJK bigrams & Latin terms for generic abstain gating
  const df = new Map();
  const totalDocs = docMap.size;
  for (const doc of docMap.values()) {
    const seen = new Set();
    for (const bg of extractCjkBigrams(doc.text)) seen.add(`zh:${bg}`);
    for (const en of extractLatinTechTerms(doc.text)) seen.add(`en:${en}`);
    for (const tok of seen) df.set(tok, (df.get(tok) || 0) + 1);
  }
  const idf = (key) => {
    const n = df.get(key) || 0;
    return Math.log((totalDocs + 1) / (n + 1)) + 1;
  };

  return {
    tmpDir,
    metaPath,
    store,
    db,
    embedder,
    modelKey: regModel.modelKey,
    docMap,
    wordOrdToDocId,
    ptrToDocId,
    moRowIdToDocId,
    docIdToMoRowId,
    allDocVectors,
    supersededByMap,
    supersedesMap,
    adjacency,
    idf,
    keepDb: Boolean(options.keepDb),
    cleanup() {
      try { store.close(); } catch {}
      if (!options.keepDb) {
        try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch {}
      }
    },
  };
}

// ============================================================================
// Retrieval Engines: Legacy (pure dense baseline) & Hybrid (real or fallback)
// ============================================================================

/**
 * Legacy baseline: single-channel dense vector search via real echo-vectors
 * (plus mo_ledger vector scan), with no FTS5/symbol fusion, no supersede
 * suppression, no negation reranking, no 2-hop graph expansion, and no abstain gate.
 */
async function runLegacySearch(env, query, limit = 10) {
  const qVec = await env.embedder.embedQuery(query);

  // Use the real SQLite vector search for echo_words
  const vecRes = searchEchoSourceVectors(env.db, qVec, {
    modelKey: env.modelKey,
    echoSourceId: BENCH_SOURCE_ID,
    limit: Math.max(limit * 3, 30),
    preferMetaOnly: true,
  });

  const scored = [];
  const seen = new Set();
  for (const hit of vecRes.results || []) {
    const docId = env.ptrToDocId.get(hit.ptr);
    if (!docId || seen.has(docId)) continue;
    seen.add(docId);
    scored.push({ docId, score: hit.score, source: 'vector' });
  }

  // Also score mo_ledger docs in the same vector space
  for (const [docId, doc] of env.docMap.entries()) {
    if (doc.sourceKind !== 'mo' || seen.has(docId)) continue;
    const dVec = env.allDocVectors.get(docId);
    if (!dVec) continue;
    scored.push({ docId, score: cosineSim(qVec, dVec), source: 'vector-mo' });
  }

  scored.sort((a, b) => b.score - a.score || a.docId.localeCompare(b.docId));
  return {
    abstained: false,
    abstainReason: null,
    results: scored.slice(0, limit).map((r) => ({
      docId: r.docId,
      score: Number(r.score.toFixed(6)),
      superseded: false,
    })),
  };
}

/**
 * Detect optional real src/db/echo-hybrid-search.mjs module if present in repo.
 */
async function detectRealHybridModule() {
  if (!fs.existsSync(REAL_HYBRID_MODULE_PATH)) {
    return { available: false, module: null, fnName: null };
  }
  try {
    const mod = await import(pathToFileURL(REAL_HYBRID_MODULE_PATH).href);
    const candidates = ['hybridSearchEcho', 'searchEchoHybrid', 'echoHybridSearch', 'searchHybrid', 'default'];
    for (const name of candidates) {
      if (typeof mod[name] === 'function') {
        return { available: true, module: mod, fnName: name };
      }
    }
    return { available: false, module: mod, fnName: null, reason: 'No recognized search export found' };
  } catch (err) {
    return { available: false, module: null, fnName: null, reason: String(err?.message || err) };
  }
}

/**
 * Query FTS5 tables (echo_words_fts + bench_mo_fts) using OR over informative tokens.
 */
function runFts5Recall(env, query, limit = 30) {
  const built = buildSearchText(query);
  const rawTokens = Array.from(new Set(built.tokens.map((x) => x.t)))
    .filter((t) => t.length >= 2 && !GENERIC_ZH_STOP.has(t));

  if (rawTokens.length === 0) return new Map();

  // Build safe FTS5 OR query (each token double-quoted)
  const expr = rawTokens.slice(0, 24).map((t) => '"' + t.replace(/"/g, '""') + '"').join(' OR ');
  const scores = new Map();

  try {
    const wordHits = env.db.prepare(
      'SELECT word_ord, bm25(echo_words_fts) AS rank FROM echo_words_fts WHERE echo_words_fts MATCH ? ORDER BY rank LIMIT ?',
    ).all(expr, limit);
    wordHits.forEach((row, idx) => {
      const docId = env.wordOrdToDocId.get(row.word_ord);
      if (docId) scores.set(docId, { ftsRank: idx + 1, bm25: -Number(row.rank || 0) });
    });
  } catch {
    // Fallback gracefully if expression has no indexed tokens
  }

  try {
    const moHits = env.db.prepare(
      'SELECT doc_id, bm25(bench_mo_fts) AS rank FROM bench_mo_fts WHERE bench_mo_fts MATCH ? ORDER BY rank LIMIT ?',
    ).all(expr, limit);
    moHits.forEach((row, idx) => {
      if (row.doc_id && !scores.has(row.doc_id)) {
        scores.set(row.doc_id, { ftsRank: idx + 1, bm25: -Number(row.rank || 0) });
      }
    });
  } catch {
    // ignore
  }

  return scores;
}

/**
 * Reference Hybrid Engine (used when src/db/echo-hybrid-search.mjs is absent or
 * does not accept benchmark context):
 *   1. FTS5 + Exact Symbol matching (catches versions, error codes, identifiers)
 *   2. Dense Vector similarity (RRF fusion with lexical channel)
 *   3. 2-Hop Graph Expansion along bench_graph_edges
 *   4. Negation Polarity Alignment reranking
 *   5. Supersedes Chain suppression & automatic current-truth promotion
 *   6. Evidence-Sufficiency Abstain Gate (honest abstention on negative queries)
 */
async function runReferenceHybridSearch(env, query, limit = 10) {
  const qVec = await env.embedder.embedQuery(query);
  const qLower = query.toLowerCase();
  const qSymbols = extractExactSymbols(query);
  const qLatin = extractLatinTechTerms(query);
  const qQuoted = extractQuotedEntities(query);
  const qInfo = extractInformativeTokens(query);
  const isNegQuery = NEGATION_QUERY_RE.test(query);

  // 1. Dense vector ranking across all docs
  const vecList = [];
  for (const [docId, vec] of env.allDocVectors.entries()) {
    vecList.push({ docId, sim: cosineSim(qVec, vec) });
  }
  vecList.sort((a, b) => b.sim - a.sim || a.docId.localeCompare(b.docId));
  const vecRankMap = new Map();
  const vecSimMap = new Map();
  vecList.forEach((item, idx) => {
    vecRankMap.set(item.docId, idx + 1);
    vecSimMap.set(item.docId, item.sim);
  });

  // 2. FTS5 lexical recall
  const ftsMap = runFts5Recall(env, query, 40);

  // 3. Score every candidate via RRF + exact symbol + IDF token coverage + negation alignment
  const candidateScores = new Map();
  const candidateEvidence = new Map();
  const K_RRF = 60;

  const qInfoBigrams = Array.from(new Set(qInfo.bigrams));
  const totalQueryIdf = qInfoBigrams.reduce((acc, bg) => acc + env.idf(`zh:${bg}`), 0)
    + qLatin.reduce((acc, en) => acc + env.idf(`en:${en}`) * 1.4, 0);

  for (const [docId, doc] of env.docMap.entries()) {
    const vRank = vecRankMap.get(docId) || 999;
    const vSim = vecSimMap.get(docId) || 0;
    const fts = ftsMap.get(docId);

    let score = (vRank <= 40 ? 1 / (K_RRF + vRank) : 0) * 1.0;
    if (fts) score += (1 / (K_RRF + fts.ftsRank)) * 1.35;

    // Exact symbol match & conflict penalty
    let exactHits = 0;
    let exactConflicts = 0;
    for (const sym of qSymbols) {
      if (doc.lowerText.includes(sym.toLowerCase())) {
        exactHits += 1;
      } else if (doc.symbols.length > 0) {
        // Check if doc carries a sibling symbol of same family (e.g. v2.5.0 vs v2.6.1)
        exactConflicts += 1;
      }
    }
    if (exactHits > 0) score += exactHits * 0.12;
    if (qSymbols.length > 0 && exactHits === 0 && exactConflicts > 0) score *= 0.45;

    // Quoted entity exact match (critical for codenames / 2-hop seeds)
    let quotedHits = 0;
    for (const qEnt of qQuoted) {
      if (doc.text.includes(qEnt)) {
        quotedHits += 1;
        score += 0.14;
      }
    }

    // Informative token IDF coverage
    let matchedIdf = 0;
    let matchedLatin = 0;
    let matchedBigramCount = 0;
    for (const bg of qInfoBigrams) {
      if (doc.text.includes(bg)) {
        matchedIdf += env.idf(`zh:${bg}`);
        matchedBigramCount += 1;
      }
    }
    for (const en of qLatin) {
      if (doc.lowerText.includes(en)) {
        matchedIdf += env.idf(`en:${en}`) * 1.4;
        matchedLatin += 1;
      }
    }
    const idfCoverage = totalQueryIdf > 0 ? matchedIdf / totalQueryIdf : 0;
    score += idfCoverage * 0.09;

    // Negation polarity alignment
    if (isNegQuery) {
      const docHasNeg = NEGATION_DOC_RE.test(doc.text);
      const docOnlyPos = !docHasNeg && POSITIVE_ONLY_DOC_RE.test(doc.text);
      if (docHasNeg) score += 0.055;
      else if (docOnlyPos) score -= 0.045;
    }

    candidateScores.set(docId, score);
    candidateEvidence.set(docId, {
      exactHits,
      quotedHits,
      matchedLatin,
      matchedBigramCount,
      idfCoverage,
      vSim,
      viaGraph: false,
    });
  }

  // 4. 2-Hop Graph Expansion from top strong seeds
  const seedList = Array.from(candidateScores.entries())
    .sort((a, b) => b[1] - a[1])
    .slice(0, 5);

  for (const [seedId, seedScore] of seedList) {
    const seedEv = candidateEvidence.get(seedId);
    if (!seedEv) continue;
    const isStrongSeed = seedEv.quotedHits > 0 || seedEv.exactHits > 0 || seedEv.idfCoverage >= 0.28;
    if (!isStrongSeed) continue;

    const edges = env.adjacency.get(seedId) || [];
    for (const edge of edges) {
      const dstDoc = env.docMap.get(edge.dstId);
      if (!dstDoc) continue;
      const dstEv = candidateEvidence.get(edge.dstId);
      // Measure how well the neighbor answers the rest of the query (e.g. attribute words)
      const bridgeBonus = (seedScore * 0.92 + 0.045) * Math.min(edge.weight, 1.3);
      const attrOverlap = dstEv ? dstEv.idfCoverage * 0.08 : 0;
      const propagated = bridgeBonus + attrOverlap;
      if (propagated > (candidateScores.get(edge.dstId) || 0)) {
        candidateScores.set(edge.dstId, propagated);
        candidateEvidence.set(edge.dstId, {
          ...dstEv,
          viaGraph: true,
          seedId,
          seedCoverage: Math.max(seedEv.idfCoverage, seedEv.quotedHits > 0 ? 0.65 : 0),
        });
      }
    }
  }

  // 5. Supersedes chain: demote superseded stale facts & promote current authoritative replacements
  const supersededFlags = new Set();
  for (const [olderId, newerId] of env.supersededByMap.entries()) {
    const oldScore = candidateScores.get(olderId) || 0;
    const newScore = candidateScores.get(newerId) || 0;
    if (oldScore > 0 || newScore > 0) {
      supersededFlags.add(olderId);
      // Promote newer replacement to at least exceed the stale fact's score + margin
      const promoted = Math.max(newScore, oldScore + 0.035);
      candidateScores.set(newerId, promoted);
      const oldEv = candidateEvidence.get(olderId);
      const newEv = candidateEvidence.get(newerId);
      if (oldEv && newEv) {
        candidateEvidence.set(newerId, {
          ...newEv,
          idfCoverage: Math.max(newEv.idfCoverage, oldEv.idfCoverage),
          vSim: Math.max(newEv.vSim, oldEv.vSim),
        });
      }
      // Strongly suppress the obsolete record
      candidateScores.set(olderId, oldScore * 0.22);
    }
  }

  // 6. Rank final candidates
  const ranked = Array.from(candidateScores.entries())
    .map(([docId, score]) => ({
      docId,
      score,
      superseded: supersededFlags.has(docId),
      evidence: candidateEvidence.get(docId),
    }))
    .sort((a, b) => b.score - a.score || a.docId.localeCompare(b.docId));

  // 7. Evidence-Sufficiency Abstain Gate
  const top = ranked[0];
  let abstained = false;
  let abstainReason = null;

  if (!top) {
    abstained = true;
    abstainReason = 'empty_candidates';
  } else {
    const ev = top.evidence || {};
    const effectiveCoverage = ev.viaGraph
      ? Math.max(ev.idfCoverage || 0, ev.seedCoverage || 0)
      : (ev.idfCoverage || 0);

    // Gate A: Query specifies Latin tech entities (e.g. PostgreSQL, Kubernetes, Redis),
    // but none of them exist in Top-1 (nor via graph bridge)
    if (qLatin.length > 0 && ev.matchedLatin === 0 && ev.exactHits === 0 && !ev.viaGraph) {
      abstained = true;
      abstainReason = 'unmatched_technical_entity';
    }
    // Gate B: Query contains almost exclusively generic dev stop-words (no informative anchor tokens)
    else if (qInfoBigrams.length === 0 && qLatin.length === 0 && qSymbols.length === 0 && qQuoted.length === 0) {
      abstained = true;
      abstainReason = 'query_too_generic_no_anchor';
    }
    // Gate C: Low informative IDF coverage + zero exact/quoted hits + weak dense similarity
    else if (ev.exactHits === 0 && ev.quotedHits === 0 && effectiveCoverage < 0.22 && (ev.vSim || 0) < 0.62) {
      abstained = true;
      abstainReason = 'insufficient_evidence_coverage';
    }
  }

  if (abstained) {
    return {
      abstained: true,
      abstainReason,
      results: [],
    };
  }

  return {
    abstained: false,
    abstainReason: null,
    results: ranked.slice(0, limit).map((r) => ({
      docId: r.docId,
      score: Number(r.score.toFixed(6)),
      superseded: r.superseded,
    })),
  };
}

/**
 * Adapter that uses real src/db/echo-hybrid-search.mjs when available,
 * falling back transparently to runReferenceHybridSearch if absent or incompatible.
 */
async function createHybridExecutor(options = {}) {
  const probe = await detectRealHybridModule();
  if (probe.available && probe.module && probe.fnName) {
    const fn = probe.module[probe.fnName];
    return {
      implementation: `real:src/db/echo-hybrid-search.mjs#${probe.fnName}`,
      async search(env, query, limit) {
        const vectorSearchFn = async (q, ctx) => {
          const qVec = await env.embedder.embedQuery(q);
          const vecLimit = Math.max(20, Number(ctx?.limit) || 40);
          const vecRes = searchEchoSourceVectors(env.db, qVec, {
            modelKey: env.modelKey,
            echoSourceId: BENCH_SOURCE_ID,
            limit: vecLimit,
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
        };

        const out = await fn(env.db, query, {
          ...(options.evidenceRoute ? { evidenceRoute: options.evidenceRoute } : {}),
          limit,
          echoSourceId: BENCH_SOURCE_ID,
          preferMetaOnly: true,
          vectorSearchFn,
        });

        const rawItems = Array.isArray(out?.results) ? out.results : [];
        const mapped = [];
        for (const r of rawItems) {
          let docId = null;
          if (r.ptr && env.ptrToDocId.has(r.ptr)) docId = env.ptrToDocId.get(r.ptr);
          else if (r.kind === 'mo_ledger' && r.rowId != null) docId = env.moRowIdToDocId.get(Number(r.rowId)) || null;
          else if (r.wordOrd != null) docId = env.wordOrdToDocId.get(Number(r.wordOrd)) || null;
          if (!docId) continue;
          mapped.push({
            docId,
            score: Number(r.score || 0),
            superseded: Boolean(r.superseded),
          });
        }
        return {
          abstained: Boolean(out?.abstained),
          abstainReason: out?.abstainReason || null,
          results: mapped.slice(0, limit),
          evidencePlan: out?.evidencePlan || null,
        };
      },
    };
  }
  return {
    implementation: 'reference-fallback (src/db/echo-hybrid-search.mjs not found)',
    search: runReferenceHybridSearch,
  };
}

// ============================================================================
// Metric Computation (6 Core Metrics + 5-Category Breakdown)
// ============================================================================

function percentile(values, p) {
  if (!values.length) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1));
  return sorted[idx];
}

function round4(n) {
  return Number(Number(n || 0).toFixed(4));
}

function round3(n) {
  return Number(Number(n || 0).toFixed(3));
}

export async function evaluateMode(env, fixture, mode, options = {}) {
  const topK = Math.max(10, Number(options.topK) || 10);
  const hybridExec = mode === 'hybrid' ? await createHybridExecutor(options) : null;
  const implementation = mode === 'legacy'
    ? 'legacy:pure-vector-baseline'
    : hybridExec.implementation;

  const perQuery = [];
  const latencies = [];

  for (const q of fixture.queries) {
    const t0 = performance.now();
    const res = mode === 'legacy'
      ? await runLegacySearch(env, q.query, topK)
      : await hybridExec.search(env, q.query, topK);
    const latencyMs = performance.now() - t0;
    latencies.push(latencyMs);

    const rankedIds = (res.results || []).map((r) => r.docId);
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
      const hitsIn5 = q.expectedIds.filter((id) => top5.includes(id)).length;
      recallAt5 = q.expectedIds.length > 0 ? hitsIn5 / q.expectedIds.length : 0;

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
      shouldAbstain: isAbstainCase,
      abstained: Boolean(res.abstained) || rankedIds.length === 0,
      abstainReason: res.abstainReason || null,
      topIds: rankedIds.slice(0, 5),
      ...(res.evidencePlan ? {evidencePlan: res.evidencePlan} : {}),
      recallAt5,
      rrAt10,
      top1Hit,
      staleSuppressed,
      abstainCorrect,
      falseAbstain,
      latencyMs: round3(latencyMs),
    });
  }

  const positive = perQuery.filter((x) => !x.shouldAbstain);
  const staleCases = perQuery.filter((x) => x.category === 'stale_fact_override');
  const negationCases = perQuery.filter((x) => x.category === 'negation_constraint');
  const abstainCases = perQuery.filter((x) => x.shouldAbstain);

  const avg = (arr) => (arr.length ? arr.reduce((a, b) => a + b, 0) / arr.length : 0);

  // P1-18: Strict separation of Abstention Recall (TP / (TP + FN)) and Abstention Precision (TP / (TP + FP)).
  // Zero denominator (TP + FP === 0) reports null (N/A), never fabricated 0 or 1.
  const abstentionTp = abstainCases.filter((x) => x.abstained).length;
  const abstentionFn = abstainCases.length - abstentionTp;
  const abstentionFp = positive.filter((x) => x.abstained).length;
  const abstentionTn = positive.length - abstentionFp;
  const abstentionRecall = (abstentionTp + abstentionFn) > 0
    ? round4(abstentionTp / (abstentionTp + abstentionFn))
    : null;
  const abstentionPrecision = (abstentionTp + abstentionFp) > 0
    ? round4(abstentionTp / (abstentionTp + abstentionFp))
    : null;

  const metrics = {
    RecallAt5: round4(avg(positive.map((x) => x.recallAt5))),
    MRRAt10: round4(avg(positive.map((x) => x.rrAt10))),
    StaleFactSuppressionRate: round4(avg(staleCases.map((x) => (x.staleSuppressed ? 1 : 0)))),
    NegationTop1Acc: round4(avg(negationCases.map((x) => (x.top1Hit ? 1 : 0)))),
    // True abstention metrics:
    abstentionRecall,
    abstentionPrecision,
    // Backward-compatible legacy alias (historical name for TP / (TP + FN) = abstentionRecall):
    AbstainPrecision: abstentionRecall ?? 0,
    P95LatencyMs: round3(percentile(latencies, 95)),
  };

  const diagnostics = {
    totalQueries: perQuery.length,
    positiveQueries: positive.length,
    abstainQueries: abstainCases.length,
    OverallTop1Acc: round4(avg(positive.map((x) => (x.top1Hit ? 1 : 0)))),
    FalseAbstainRate: round4(avg(positive.map((x) => (x.falseAbstain ? 1 : 0)))),
    AbstainRate: round4(avg(perQuery.map((x) => Number(x.abstained)))),
    abstentionCounts: { tp: abstentionTp, fp: abstentionFp, fn: abstentionFn, tn: abstentionTn },
    abstentionRecall,
    abstentionPrecision,
    legacyAbstainPrecisionAlias: 'metrics.AbstainPrecision is a backward-compatible alias for abstentionRecall (TP/(TP+FN)); true precision TP/(TP+FP) is metrics.abstentionPrecision (null when TP+FP=0).',
    AvgLatencyMs: round3(avg(latencies)),
  };

  const categories = fixture.categories || [
    'exact_symbol',
    'stale_fact_override',
    'negation_constraint',
    'multihop_2hop',
    'negative_abstain',
  ];
  const byCategory = {};
  for (const cat of categories) {
    const rows = perQuery.filter((x) => x.category === cat);
    const catLats = rows.map((x) => x.latencyMs);
    if (cat === 'negative_abstain') {
      const catRec = round4(avg(rows.map((x) => (x.abstainCorrect ? 1 : 0))));
      byCategory[cat] = {
        count: rows.length,
        RecallAt5: null,
        MRRAt10: null,
        Top1Acc: null,
        abstentionRecall: catRec,
        abstentionPrecision,
        AbstainPrecision: catRec,
        AvgLatencyMs: round3(avg(catLats)),
        P95LatencyMs: round3(percentile(catLats, 95)),
      };
    } else {
      const entry = {
        count: rows.length,
        RecallAt5: round4(avg(rows.map((x) => x.recallAt5))),
        MRRAt10: round4(avg(rows.map((x) => x.rrAt10))),
        Top1Acc: round4(avg(rows.map((x) => (x.top1Hit ? 1 : 0)))),
        FalseAbstainRate: round4(avg(rows.map((x) => (x.falseAbstain ? 1 : 0)))),
        AvgLatencyMs: round3(avg(catLats)),
        P95LatencyMs: round3(percentile(catLats, 95)),
      };
      if (cat === 'stale_fact_override') {
        entry.StaleFactSuppressionRate = round4(avg(rows.map((x) => (x.staleSuppressed ? 1 : 0))));
      }
      byCategory[cat] = entry;
    }
  }

  return {
    mode,
    implementation,
    metrics,
    diagnostics,
    byCategory,
    perQuery: options.includePerQuery ? perQuery : undefined,
  };
}

export const SYNTHETIC_WARNING = '[DIAGNOSTIC_SYNTHETIC_EMBEDDER]';

export function isSyntheticBenchmarkEmbedder(embedder) {
  return embedder.isSynthetic === true || embedder.isSyntheticEmbedder === true || embedder.kind === 'deterministic'
    || /synthetic|deterministic|sha256|hash[-_/ ]?(?:embed|vector)|mock|diagnostic/i
      .test(embedder.modelId || embedder.modelSpec?.modelId || embedder.fingerprint?.modelId || '');
}

export async function resolveBenchmarkEmbedder(options = {}) {
  if (options.embedder && typeof options.embedder === 'object') return options.embedder;
  const mode = options.embedderMode || options.embedder || 'auto';
  if (!['auto', 'real', 'synthetic'].includes(mode)) throw new Error('Expected --embedder=real|auto|synthetic');
  if (mode === 'synthetic') return createDeterministicEmbedder(BENCH_DIM);
  if (options.embedUrl && options.embedModel) {
    return createHttpEmbedder({ url: options.embedUrl, model: options.embedModel, apiKey: options.embedApiKey });
  }

  const { resolveEmbedderModelDir, isEmbedderDirReady } = await import('./echo-embed.mjs');
  const failures = [];
  for (const tier of ['bge-small-zh', 'qwen3-0.6b']) {
    const roots = [options.modelsRoot || process.env.ECHO_MODELS_ROOT, path.join(REPO_ROOT, 'models')];
    for (const modelsRoot of new Set(roots)) {
      const dataDir = options.dataDir || process.env.AGENT_SOUL_DATA_DIR || process.env.AGENT_SOUL_DATA
        || path.join(REPO_ROOT, 'data');
      const modelDir = resolveEmbedderModelDir(tier, { dataDir, modelsRoot });
      if (!modelDir || !isEmbedderDirReady(modelDir, tier)) continue;
      try {
        const { loadDarwinOnnxEmbedder } = await import('../src/db/echo-evolution.mjs');
        return await loadDarwinOnnxEmbedder({ tier, modelDir });
      } catch (err) {
        failures.push(`${tier}: ${err.code || err.name || 'load failed'}`);
      }
    }
  }
  if (mode === 'real') {
    throw new Error(`No usable local ONNX embedder (bge-small-zh or qwen3)${failures.length ? ` [${failures.join(', ')}]` : ''}`);
  }
  return createDeterministicEmbedder(BENCH_DIM);
}

// Add operationally plausible documents with overlapping topics and independent identifiers.
function scaleFixture(fixture, scale) {
  if (scale === 1) return fixture;
  const corpus = fixture.corpus;
  const { words: seedWords = [], moLedger = [], sessions: seedSessions = [] } = corpus;
  const distractorCount = (seedWords.length + moLedger.length) * (scale - 1);
  const topics = [
    ['发布流水线', '检查镜像摘要与滚动更新日志', '先保留旧版本，再在预发布环境验证'],
    ['数据库索引', '抽样检查查询计划和慢查询计数', '低峰时间重建索引并比对行数'],
    ['缓存回收', '记录工作进程内存和重试队列', '继续观察两个采样周期后决定是否回滚'],
    ['权限审计', '确认服务账号和工作区策略', '保留审计原件并安排独立复核'],
    ['并发故障', '统计超时响应和连接池水位', '使用隔离工作负载复现故障'],
    ['构建配置', '核对输入版本、测试清单和部署参数', '由值班人员复查环境差异'],
  ];
  const words = [...seedWords];
  const sessions = [...seedSessions];
  const usedSessions = new Set(sessions.map((s) => s.id));
  const usedDocIds = new Set([...words, ...moLedger].map((doc) => doc.id));
  let sessionId;
  for (let i = 0; i < distractorCount; i += 1) {
    const seq = i % 8 + 1;
    if (seq === 1) {
      sessionId = `golden-scale-audit-${Math.floor(i / 8)}`;
      while (usedSessions.has(sessionId)) sessionId += '-extra';
      usedSessions.add(sessionId);
      sessions.push({ id: sessionId, title: '运维复核记录' });
    }
    let id = `${sessionId}-${seq}`;
    while (usedDocIds.has(id)) id += '-extra';
    usedDocIds.add(id);
    const [topic, observation, action] = topics[i % topics.length];
    words.push({
      id, sessionId, seq, role: seq % 2 ? 'user' : 'assistant',
      t: new Date(Date.UTC(2026, 10, 1, 0, i)).toISOString(),
      text: `变更记录 OPS-${51000 + i} · ${topic}。在测试区 node-${i % 23} ${observation}。${action}。当前结果仅适用于该节点。`,
    });
  }
  return { ...fixture, corpus: { ...corpus, sessions, words } };
}

function parseScales(value) {
  if (value === undefined) return [1];
  const scales = (Array.isArray(value) ? value : String(value).split(',')).map(Number);
  if (!scales.length || scales.some((v) => !Number.isInteger(v) || v < 1 || v > 100)
    || new Set(scales).size !== scales.length) throw new Error('Scale curve requires unique integer factors from 1 to 100');
  return scales;
}

export async function runBenchmark(options = {}) {
  const loaded = (options.fixture && typeof options.fixture === 'object')
    ? { path: options.fixtureSourceLabel || 'in-memory-frozen-fixture', data: options.fixture, isInMemory: true }
    : { ...loadBenchmarkFixture(options.fixturePath || DEFAULT_FIXTURE_PATH), isInMemory: false };
  const { path: fixturePath, data: fixture, isInMemory } = loaded;
  const scales = parseScales(options.scaleCurve);
  const embedder = await resolveBenchmarkEmbedder(options);
  const diagnosticSyntheticEmbedder = isSyntheticBenchmarkEmbedder(embedder);
  if (diagnosticSyntheticEmbedder && options.embedderMode === 'real') {
    throw new Error('Requested real embedder resolved to a synthetic source');
  }
  const warning = diagnosticSyntheticEmbedder
    ? `${SYNTHETIC_WARNING} Synthetic vectors are for diagnostics only. No production certification.`
    : null;
  if (warning) (options.warn || console.error)(`\x1b[31m${warning}\x1b[0m`);
  const runs = [];
  for (const scale of scales) {
    runs.push(await runAtScale(options, fixturePath, scaleFixture(fixture, scale), embedder, { isInMemory }));
  }
  const main = runs[scales.indexOf(1) >= 0 ? scales.indexOf(1) : 0];
  return {
    ...main,
    diagnosticSyntheticEmbedder,
    productionCertified: false,
    warnings: warning ? [warning] : [],
    ...(options.scaleCurve === undefined ? {} : {
      scaleCurve: runs.map((run, i) => {
        const metrics = (r) => ({
          RecallAt5: r.metrics.RecallAt5, MRRAt10: r.metrics.MRRAt10,
          AbstainRate: r.diagnostics.AbstainRate, P95LatencyMs: r.metrics.P95LatencyMs,
          embedder: run.embedder,
        });
        return {
          scale: scales[i],
          corpusDocuments: run.corpus.words + run.corpus.moLedger,
          distractorDocuments: run.corpus.words - (fixture.corpus.words?.length || 0),
          ...(run.mode === 'compare' ? { legacy: metrics(run.legacy), hybrid: metrics(run.hybrid) }
            : { [run.mode]: metrics(run) }),
        };
      }),
    }),
  };
}

async function runAtScale(options, fixturePath, fixture, embedder, { isInMemory = false } = {}) {
  const mode = options.mode || 'compare';
  if (!['legacy', 'hybrid', 'compare'].includes(mode)) {
    throw new Error(`Unsupported --mode=${mode}. Expected legacy | hybrid | compare`);
  }
  const env = await buildBenchmarkEnv(fixture, embedder, { keepDb: Boolean(options.keepDb) });
  try {
    const baseMeta = {
      benchmark: fixture.name,
      version: fixture.version,
      fixturePath: isInMemory ? String(fixturePath) : path.relative(REPO_ROOT, fixturePath).replace(/\\/g, '/'),
      embedder: embedder.modelId || embedder.modelSpec?.modelId || embedder.fingerprint?.modelId,
      embedderModel: {
        kind: embedder.kind || 'external',
        dimension: embedder.dimension ?? embedder.modelSpec?.dimension ?? null,
        revision: embedder.modelSpec?.revision ?? null,
        sha256: embedder.modelSpec?.modelSha256 ?? null,
        device: typeof embedder.device === 'function' ? embedder.device() : null,
      },
      corpus: {
        sessions: fixture.corpus.sessions?.length || 0,
        words: fixture.corpus.words?.length || 0,
        moLedger: fixture.corpus.moLedger?.length || 0,
        supersedes: fixture.corpus.supersedes?.length || 0,
        graphEdges: fixture.corpus.graphEdges?.length || 0,
      },
      totalQueries: fixture.queries.length,
    };

    if (mode === 'legacy' || mode === 'hybrid') {
      const run = await evaluateMode(env, fixture, mode, options);
      return { ...baseMeta, mode, ...run };
    }

    const legacy = await evaluateMode(env, fixture, 'legacy', options);
    const hybrid = await evaluateMode(env, fixture, 'hybrid', options);
    const delta = {
      RecallAt5: round4(hybrid.metrics.RecallAt5 - legacy.metrics.RecallAt5),
      MRRAt10: round4(hybrid.metrics.MRRAt10 - legacy.metrics.MRRAt10),
      StaleFactSuppressionRate: round4(hybrid.metrics.StaleFactSuppressionRate - legacy.metrics.StaleFactSuppressionRate),
      NegationTop1Acc: round4(hybrid.metrics.NegationTop1Acc - legacy.metrics.NegationTop1Acc),
      abstentionRecall: (hybrid.metrics.abstentionRecall != null && legacy.metrics.abstentionRecall != null)
        ? round4(hybrid.metrics.abstentionRecall - legacy.metrics.abstentionRecall)
        : null,
      abstentionPrecision: (hybrid.metrics.abstentionPrecision != null && legacy.metrics.abstentionPrecision != null)
        ? round4(hybrid.metrics.abstentionPrecision - legacy.metrics.abstentionPrecision)
        : null,
      AbstainPrecision: round4(hybrid.metrics.AbstainPrecision - legacy.metrics.AbstainPrecision),
      P95LatencyMs: round3(hybrid.metrics.P95LatencyMs - legacy.metrics.P95LatencyMs),
    };

    return {
      ...baseMeta,
      mode: 'compare',
      legacy,
      hybrid,
      delta,
    };
  } finally {
    env.cleanup();
  }
}

// ============================================================================
// Human-Readable Formatter & CLI Entrypoint
// ============================================================================

const pct = (v) => (v === null || v === undefined ? '  n/a ' : `${(v * 100).toFixed(1).padStart(5)}%`);
const deltaPct = (v) => {
  const sign = v >= 0 ? '+' : '';
  return `${sign}${(v * 100).toFixed(1)}pp`;
};

export function formatBenchmarkReport(report) {
  const lines = [];
  lines.push('========================================================================');
  lines.push(`ECHO Golden Benchmark (${report.benchmark} v${report.version})`);
  lines.push(`Fixture: ${report.fixturePath} | Queries: ${report.totalQueries} | Embedder: ${report.embedder}`);
  lines.push(`Corpus : ${report.corpus.sessions} sessions, ${report.corpus.words} words, ${report.corpus.moLedger} moLedger, ${report.corpus.supersedes} supersedes, ${report.corpus.graphEdges} edges`);
  lines.push('========================================================================');

  if (report.mode === 'compare') {
    lines.push(`Legacy Impl: ${report.legacy.implementation}`);
    lines.push(`Hybrid Impl: ${report.hybrid.implementation}`);
    lines.push('');
    lines.push('Core 6 Metrics (Legacy vs Hybrid):');
    lines.push('  Metric                     | Legacy  | Hybrid  | Delta');
    lines.push('  ---------------------------+---------+---------+----------');
    lines.push(`  Recall@5                   | ${pct(report.legacy.metrics.RecallAt5)}  | ${pct(report.hybrid.metrics.RecallAt5)}  | ${deltaPct(report.delta.RecallAt5)}`);
    lines.push(`  MRR@10                     | ${pct(report.legacy.metrics.MRRAt10)}  | ${pct(report.hybrid.metrics.MRRAt10)}  | ${deltaPct(report.delta.MRRAt10)}`);
    lines.push(`  StaleFactSuppressionRate   | ${pct(report.legacy.metrics.StaleFactSuppressionRate)}  | ${pct(report.hybrid.metrics.StaleFactSuppressionRate)}  | ${deltaPct(report.delta.StaleFactSuppressionRate)}`);
    lines.push(`  NegationTop1Acc            | ${pct(report.legacy.metrics.NegationTop1Acc)}  | ${pct(report.hybrid.metrics.NegationTop1Acc)}  | ${deltaPct(report.delta.NegationTop1Acc)}`);
    const pctOrNa = (v) => (v === null || v === undefined || !Number.isFinite(v)) ? '    N/A' : pct(v);
    const deltaPctOrNa = (a, b) => (a === null || a === undefined || b === null || b === undefined || !Number.isFinite(a) || !Number.isFinite(b)) ? '     N/A' : deltaPct(b - a);
    lines.push(`  AbstentionRecall           | ${pct(report.legacy.metrics.abstentionRecall ?? report.legacy.metrics.AbstainPrecision)}  | ${pct(report.hybrid.metrics.abstentionRecall ?? report.hybrid.metrics.AbstainPrecision)}  | ${deltaPct((report.hybrid.metrics.abstentionRecall ?? report.hybrid.metrics.AbstainPrecision) - (report.legacy.metrics.abstentionRecall ?? report.legacy.metrics.AbstainPrecision))} (legacy recall alias: AbstainPrecision)`);
    lines.push(`  AbstentionPrecision        | ${pctOrNa(report.legacy.metrics.abstentionPrecision)}  | ${pctOrNa(report.hybrid.metrics.abstentionPrecision)}  | ${deltaPctOrNa(report.legacy.metrics.abstentionPrecision, report.hybrid.metrics.abstentionPrecision)}`);
    lines.push(`  P95LatencyMs               | ${String(report.legacy.metrics.P95LatencyMs + 'ms').padStart(7)} | ${String(report.hybrid.metrics.P95LatencyMs + 'ms').padStart(7)} | ${(report.delta.P95LatencyMs >= 0 ? '+' : '') + report.delta.P95LatencyMs}ms`);
    lines.push(`  (Diag) FalseAbstainRate    | ${pct(report.legacy.diagnostics.FalseAbstainRate)}  | ${pct(report.hybrid.diagnostics.FalseAbstainRate)}  | ${deltaPct(report.hybrid.diagnostics.FalseAbstainRate - report.legacy.diagnostics.FalseAbstainRate)}`);
    lines.push('');
    lines.push('5-Category Breakdown (Legacy -> Hybrid):');
    lines.push('  Category              | N  | Recall@5          | MRR@10            | Top1 / AbstRec');
    lines.push('  ----------------------+----+-------------------+-------------------+-------------------');
    for (const cat of Object.keys(report.legacy.byCategory)) {
      const l = report.legacy.byCategory[cat];
      const h = report.hybrid.byCategory[cat];
      const primary = cat === 'negative_abstain'
        ? `${pct(l.abstentionRecall ?? l.AbstainPrecision)} -> ${pct(h.abstentionRecall ?? h.AbstainPrecision)}`
        : `${pct(l.Top1Acc)} -> ${pct(h.Top1Acc)}`;
      lines.push(`  ${cat.padEnd(21)} | ${String(l.count).padStart(2)} | ${pct(l.RecallAt5)} -> ${pct(h.RecallAt5)} | ${pct(l.MRRAt10)} -> ${pct(h.MRRAt10)} | ${primary}`);
    }
  } else {
    const pctOrNa = (v) => (v === null || v === undefined || !Number.isFinite(v)) ? 'N/A' : pct(v);
    lines.push(`Mode: ${report.mode} | Impl: ${report.implementation}`);
    lines.push('');
    lines.push('Core Metrics:');
    lines.push(`  Recall@5                 : ${pct(report.metrics.RecallAt5)} (${report.metrics.RecallAt5})`);
    lines.push(`  MRR@10                   : ${pct(report.metrics.MRRAt10)} (${report.metrics.MRRAt10})`);
    lines.push(`  StaleFactSuppressionRate : ${pct(report.metrics.StaleFactSuppressionRate)} (${report.metrics.StaleFactSuppressionRate})`);
    lines.push(`  NegationTop1Acc          : ${pct(report.metrics.NegationTop1Acc)} (${report.metrics.NegationTop1Acc})`);
    lines.push(`  AbstentionRecall         : ${pct(report.metrics.abstentionRecall ?? report.metrics.AbstainPrecision)} (${report.metrics.abstentionRecall ?? report.metrics.AbstainPrecision}) [legacy alias: AbstainPrecision]`);
    lines.push(`  AbstentionPrecision      : ${pctOrNa(report.metrics.abstentionPrecision)} (${report.metrics.abstentionPrecision ?? 'N/A'})`);
    lines.push(`  P95LatencyMs             : ${report.metrics.P95LatencyMs} ms`);
    lines.push(`  (Diag) FalseAbstainRate  : ${pct(report.diagnostics.FalseAbstainRate)}`);
    lines.push('');
    lines.push('5-Category Breakdown:');
    lines.push('  Category              | N  | Recall@5 | MRR@10  | Top1/AbstRec | P95ms');
    lines.push('  ----------------------+----+----------+---------+--------------+--------');
    for (const [cat, row] of Object.entries(report.byCategory)) {
      const third = cat === 'negative_abstain' ? pct(row.abstentionRecall ?? row.AbstainPrecision) : pct(row.Top1Acc);
      lines.push(`  ${cat.padEnd(21)} | ${String(row.count).padStart(2)} | ${pct(row.RecallAt5)}   | ${pct(row.MRRAt10)}  | ${third.padStart(12)} | ${String(row.P95LatencyMs).padStart(6)}`);
    }
  }
  lines.push('========================================================================');
  if (report.warnings?.length) lines.push(...report.warnings.map((warning) => `\x1b[31m${warning}\x1b[0m`));
  if (report.scaleCurve) {
    lines.push('Scale | Corpus | Mode   | Recall@5 | MRR@10 | Abstain | P95 ms');
    for (const row of report.scaleCurve) {
      for (const mode of ['legacy', 'hybrid']) {
        const r = row[mode];
        if (r) lines.push(`x${row.scale} | ${row.corpusDocuments} | ${mode} | ${pct(r.RecallAt5)} | ${pct(r.MRRAt10)} | ${pct(r.AbstainRate)} | ${r.P95LatencyMs}`);
      }
    }
  }
  return lines.join('\n');
}

export function parseCliArgs(argv) {
  const opts = {
    mode: 'compare',
    json: false,
    fixturePath: DEFAULT_FIXTURE_PATH,
    topK: 10,
    keepDb: false,
    includePerQuery: false,
    embedUrl: process.env.ECHO_BENCH_EMBED_URL || '',
    embedModel: process.env.ECHO_BENCH_EMBED_MODEL || '',
    embedApiKey: process.env.ECHO_BENCH_EMBED_API_KEY || '',
    help: false,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--help' || arg === '-h') opts.help = true;
    else if (arg === '--json') opts.json = true;
    else if (arg === '--keep-db') opts.keepDb = true;
    else if (arg === '--per-query') opts.includePerQuery = true;
    else if (arg.startsWith('--mode=')) opts.mode = arg.slice('--mode='.length);
    else if (arg === '--mode') opts.mode = argv[++i];
    else if (arg.startsWith('--fixture=')) opts.fixturePath = arg.slice('--fixture='.length);
    else if (arg === '--fixture') opts.fixturePath = argv[++i];
    else if (arg.startsWith('--top-k=')) opts.topK = Number(arg.slice('--top-k='.length));
    else if (arg === '--top-k') opts.topK = Number(argv[++i]);
    else if (arg.startsWith('--embedder=')) opts.embedderMode = arg.slice('--embedder='.length);
    else if (arg.startsWith('--scale-curve=')) opts.scaleCurve = parseScales(arg.slice('--scale-curve='.length));
    else if (arg.startsWith('--evidence-route=')) {
      opts.evidenceRoute = arg.slice('--evidence-route='.length);
      if (!['hybrid','lexical','proposal','adaptive'].includes(opts.evidenceRoute)) throw new Error('Unknown evidence route');
    }
    else if (arg.startsWith('--models-root=')) opts.modelsRoot = arg.slice('--models-root='.length);
    else if (arg.startsWith('--embed-url=')) opts.embedUrl = arg.slice('--embed-url='.length);
    else if (arg.startsWith('--embed-model=')) opts.embedModel = arg.slice('--embed-model='.length);
    else throw new Error(`Unknown CLI option: ${arg}`);
  }
  return opts;
}

function isDirectRun() {
  if (!process.argv[1]) return false;
  const self = fileURLToPath(import.meta.url);
  const norm = (p) => {
    let r = p;
    try { r = fs.realpathSync.native(p); } catch { r = path.resolve(p); }
    return process.platform === 'win32' ? r.toLowerCase() : r;
  };
  return norm(process.argv[1]) === norm(self);
}

if (isDirectRun()) {
  try {
    const opts = parseCliArgs(process.argv.slice(2));
    if (opts.help) {
      console.log('Usage: node tools/echo-golden-benchmark.mjs [--mode=legacy|hybrid|compare] [--json] [--fixture=<path>] [--top-k=10] [--per-query] [--embedder=real|auto|synthetic] [--scale-curve=1,10,30] [--models-root=<dir>]');
      process.exit(0);
    }
    const report = await runBenchmark(opts);
    if (opts.json) {
      process.stdout.write(JSON.stringify(report, null, 2) + '\n');
    } else {
      console.log(formatBenchmarkReport(report));
    }
  } catch (err) {
    console.error(`[echo-golden-benchmark] fatal: ${err?.stack || err}`);
    process.exit(1);
  }
}
