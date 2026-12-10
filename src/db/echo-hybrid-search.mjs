// src/db/echo-hybrid-search.mjs —— AgentSoul ECHO P0 混合记忆检索与事实可靠性引擎
// ============================================================================
// 4 项零模型体积增量（增量延迟 < 30ms）核心增强：
//   1. 动态意图路由 + 三路动态权重 RRF（k = 60）：FTS5 词面 + 句窗语义向量 + 《墨》结构化账本；
//   2. 精确符号/代码标识符/版本号/错误码加权 + 否定/约束词对齐 + 时态偏好识别；
//   3. 《墨》双时态旁路废止链（mo_ledger_supersede）：现行有效《墨》享权威度加权，
//      已废止旧《墨》自动标注 superseded/supersededBy/validUntil 并降权 ×0.25（且自动拉升新结论防诈尸）；
//   4. CRAG 三态自纠偏门控（high / ambiguous / abstain）：宁缺毋滥，终结 Top-K 强推噪音；
//   5. 预留可选 rerankerFn(query, candidates) 插件槽，供 P1 ONNX Cross-Encoder 精排无缝直插。

import { buildSearchText, isCjkChar } from './search.mjs';
import { getSupersededMap, resolveSupersedeTarget } from './ledger-service.mjs';
import { searchWindowVectors } from './echo-window-search.mjs';
import { makePtr } from './ptr.mjs';
import {
  allowed,
  isPrivilegedViewer,
  redactForViewer,
  resolveViewerOrDefault,
  inferAudienceFromStorageRow,
} from '../security/audience-policy.mjs';

export const RRF_K = 60;
export const DEFAULT_SUPERSEDED_PENALTY = 0.25;

let defaultEchoGenome = null;
export function setDefaultEchoGenome(genome) {
  defaultEchoGenome = genome && typeof genome === 'object' ? genome : null;
}
export function getDefaultEchoGenome() {
  return defaultEchoGenome;
}

export const INTENT_WEIGHTS = Object.freeze({
  exact_symbol: Object.freeze({ fts: 0.55, vector: 0.25, ledger: 0.20 }),
  semantic: Object.freeze({ fts: 0.25, vector: 0.55, ledger: 0.20 }),
  ledger_temporal: Object.freeze({ fts: 0.35, vector: 0.30, ledger: 0.35 }),
  balanced: Object.freeze({ fts: 0.40, vector: 0.40, ledger: 0.20 }),
});

export const DEFAULT_CRAG_THRESHOLDS = Object.freeze({
  highConfidence: 0.62,
  abstainConfidence: 0.26,
  minLexicalForKeep: 0.15,
  abstainVectorMin: 0.45,
  highVectorMin: 0.72,
  highLexicalMin: 0.65,
  highRerankMin: 0.70,
  abstainRerankMin: 0.35,
});

// ── 意图与特征抽取正则 ───────────────────────────────────────────────────────
const VERSION_RE = /\bv\d+(?:\.\d+){1,3}(?:-[A-Za-z0-9._-]+)?\b/gi;
const UPPER_CODE_RE = /\b[A-Z][A-Z0-9]{1,}(?:_[A-Z0-9]+)+\b/g;
const FILE_NAME_RE = /\b[A-Za-z0-9._-]+\.(?:mjs|cjs|js|ts|tsx|jsx|json|sqlite|sql|md|rs|py|toml|yaml|yml|html|css|sh|ps1)\b/gi;
const SNAKE_ID_RE = /\b[a-z][a-z0-9]*(?:_[a-z0-9]+)+\b/g;
const CAMEL_ID_RE = /\b(?:[a-z]+[A-Z][A-Za-z0-9]*|[A-Z][a-z]+[A-Z][A-Za-z0-9]*)\b/g;
const API_PATH_RE = /\/api\/[A-Za-z0-9/_-]+/g;
const PTR_RE = /(?:log|v4log|idx|墨):[^\s,，。；;!?！？()（）]+/g;
const KEBAB_TECH_RE = /\b[A-Za-z][A-Za-z0-9]*(?:-[A-Za-z0-9]+){2,}\b/g;
const HEX_CODE_RE = /\b0x[0-9a-fA-F]{2,}\b/g;

const ZH_NEGATION_TERMS = Object.freeze([
  '不要', '禁止', '不能', '不是', '避免', '严禁', '切忌', '绝不', '不得',
  '别用', '别再', '禁用', '不可', '无需', '不许', '不要用', '不再使用',
]);
const EN_NEGATION_RE = /\b(?:never|must\s+not|do\s+not|don't|cannot|can't|avoid|forbid|forbidden|prohibit|prohibited|not\s+allowed|no\s+longer|without)\b/gi;

const ZH_TEMPORAL_LATEST = Object.freeze([
  '最新', '现在', '目前', '当前', '改成', '改为', '已改', '替换', '更新为', '升级后', '废弃', '废止', '不再',
]);
const EN_TEMPORAL_LATEST_RE = /\b(?:latest|current|currently|now|replaced|updated|deprecated|superseded)\b/gi;

const ZH_TEMPORAL_PAST = Object.freeze([
  '之前', '以前', '曾经', '原来', '最初', '历史', '旧版', '原本',
]);
const EN_TEMPORAL_PAST_RE = /\b(?:before|previously|formerly|legacy|old|originally)\b/gi;

const LEDGER_HINT_TERMS = Object.freeze([
  '承诺', '铁律', '红线', '规定', '原则', '结论', '账本', '决定', '拍板', '共识', '约定',
]);

// 中文停用词/疑问词/纯时态引导词（仅用于切分检索词与覆盖率计算，不影响原始精确匹配与 intent.temporalTerms 识别）
const ZH_STOP_RE = /(?:现在|目前|当前|最新|之前|以前|曾经|原来|请问|帮我|查一下|查下|找一下|找下|看看|告诉我|什么|怎么|如何|为什么|哪儿|哪里|哪个|哪些|是否|能不能|可以|一下|已经|就是|还是|或者|以及|因为|所以|如果|但是|而且|并且|关于|针对|[的了吗呢吧啊哦嘛呀么])+/g;
const EN_STOP_WORDS = new Set([
  'the', 'a', 'an', 'is', 'are', 'was', 'were', 'be', 'been', 'being',
  'to', 'of', 'in', 'on', 'at', 'for', 'with', 'by', 'from', 'about',
  'as', 'into', 'how', 'what', 'which', 'who', 'when', 'where', 'why',
  'this', 'that', 'these', 'those', 'it', 'its', 'and', 'or', 'if', 'then',
]);

function unwrapDb(dbOrStore) {
  if (!dbOrStore) throw new TypeError('dbOrStore is required');
  if (typeof dbOrStore.prepare === 'function') return dbOrStore;
  if (dbOrStore.db && typeof dbOrStore.db.prepare === 'function') return dbOrStore.db;
  throw new TypeError('expected SQLite database handle or MetaStore instance');
}

function tableExists(db, tableName) {
  try {
    const row = db
      .prepare("SELECT name FROM sqlite_master WHERE type IN ('table', 'view') AND name = ?")
      .get(tableName);
    return Boolean(row && row.name === tableName);
  } catch {
    return false;
  }
}

function collectRegexMatches(text, regex, outSet) {
  regex.lastIndex = 0;
  let m;
  while ((m = regex.exec(text)) !== null) {
    const hit = String(m[0] || '').trim();
    if (hit) outSet.add(hit);
  }
}

/**
 * 查询意图分类与特征提取（纯函数，零 LLM 成本）：
 *   - 精确符号 / 代码标识符 / 版本号 / 错误码 / 文件名
 *   - 否定词 / 约束词（不要 / 禁止 / 不能 / 不是 / 避免 / never / must not ...）
 *   - 时态词（最新 / 现在 / 改成 / 之前 ...）
 *   - 动态三路初始权重（fts / vector / ledger）
 */
export function classifyQueryIntent(query) {
  const raw = String(query == null ? '' : query).trim();
  const lower = raw.toLowerCase();

  // 1. 精确符号抽取
  const symbolSet = new Set();
  collectRegexMatches(raw, PTR_RE, symbolSet);
  collectRegexMatches(raw, API_PATH_RE, symbolSet);
  collectRegexMatches(raw, FILE_NAME_RE, symbolSet);
  collectRegexMatches(raw, VERSION_RE, symbolSet);
  collectRegexMatches(raw, UPPER_CODE_RE, symbolSet);
  collectRegexMatches(raw, SNAKE_ID_RE, symbolSet);
  collectRegexMatches(raw, CAMEL_ID_RE, symbolSet);
  collectRegexMatches(raw, KEBAB_TECH_RE, symbolSet);
  collectRegexMatches(raw, HEX_CODE_RE, symbolSet);

  // 去重：去掉被更长精确符号完整包裹的纯子段（例如 echo-windows.mjs 已含 echo-windows）
  const rawSymbols = Array.from(symbolSet);
  const exactSymbols = rawSymbols.filter((sym) => {
    const symLow = sym.toLowerCase();
    return !rawSymbols.some((other) => other.length > sym.length && other.toLowerCase().includes(symLow));
  });

  // 2. 否定词 / 约束词抽取
  const negSet = new Set();
  for (const term of ZH_NEGATION_TERMS) {
    if (raw.includes(term)) negSet.add(term);
  }
  collectRegexMatches(raw, EN_NEGATION_RE, negSet);
  const negationTerms = Array.from(negSet);
  const hasNegation = negationTerms.length > 0;

  // 3. 时态词抽取
  const latestSet = new Set();
  const pastSet = new Set();
  for (const term of ZH_TEMPORAL_LATEST) {
    if (raw.includes(term)) latestSet.add(term);
  }
  collectRegexMatches(raw, EN_TEMPORAL_LATEST_RE, latestSet);
  for (const term of ZH_TEMPORAL_PAST) {
    if (raw.includes(term)) pastSet.add(term);
  }
  collectRegexMatches(raw, EN_TEMPORAL_PAST_RE, pastSet);

  const temporalTerms = Array.from(new Set([...latestSet, ...pastSet]));
  const hasTemporal = temporalTerms.length > 0;
  let temporalBias = 'none';
  if (latestSet.size > 0 && pastSet.size === 0) temporalBias = 'latest';
  else if (pastSet.size > 0 && latestSet.size === 0) temporalBias = 'past';
  else if (latestSet.size > 0 && pastSet.size > 0) temporalBias = 'transition';

  // 4. 账本/规则提示词
  const ledgerHints = LEDGER_HINT_TERMS.filter((t) => raw.includes(t));
  const hasLedgerHint = ledgerHints.length > 0;

  // 5. 动态意图与三路权重判定
  const cjkCount = Array.from(raw).filter((ch) => isCjkChar(ch)).length;
  const wordCount = raw.split(/\s+/).filter(Boolean).length;
  const isBroadNaturalLanguage = exactSymbols.length === 0 && (cjkCount >= 6 || wordCount >= 4);

  let intent = 'balanced';
  if (exactSymbols.length > 0) {
    intent = 'exact_symbol';
  } else if (hasTemporal || hasLedgerHint) {
    intent = 'ledger_temporal';
  } else if (isBroadNaturalLanguage) {
    intent = 'semantic';
  }

  const baseWeights = INTENT_WEIGHTS[intent] || INTENT_WEIGHTS.balanced;

  return {
    query: raw,
    intent,
    hasExactSymbols: exactSymbols.length > 0,
    exactSymbols,
    hasNegation,
    negationTerms,
    hasTemporal,
    temporalTerms,
    temporalBias,
    hasLedgerHint,
    ledgerHints,
    weights: { fts: baseWeights.fts, vector: baseWeights.vector, ledger: baseWeights.ledger },
  };
}

/**
 * 提取查询中可用于词面检索和覆盖率评估的关键单位（精确符号 + 英文实词 + 中文语义段/bigram）。
 */
function extractQueryUnits(query, intent) {
  const raw = String(query || '').trim();
  const exactLowers = (intent.exactSymbols || []).map((s) => s.toLowerCase());

  // 1. 英文/数字实词（去除停用词与单字符）
  const asciiWords = [];
  const asciiSeen = new Set();
  for (const m of raw.matchAll(/[A-Za-z0-9_.-]+/g)) {
    const tok = String(m[0] || '').replace(/^[.-]+|[.-]+$/g, '');
    const low = tok.toLowerCase();
    if (low.length < 2 || EN_STOP_WORDS.has(low) || asciiSeen.has(low)) continue;
    asciiSeen.add(low);
    asciiWords.push(low);
  }

  // 2. 中文语义段（去除停用词/疑问词与标点）
  const zhCleaned = raw
    .replace(/[A-Za-z0-9_./:@#\-]+/g, ' ')
    .replace(/[^\p{L}\p{N}\s]+/gu, ' ')
    .replace(ZH_STOP_RE, ' ');
  const zhSegments = [];
  const zhSegSeen = new Set();
  for (const seg of zhCleaned.split(/\s+/)) {
    const s = seg.trim();
    if (!s) continue;
    const chars = Array.from(s);
    if (chars.length >= 2 && !zhSegSeen.has(s)) {
      zhSegSeen.add(s);
      zhSegments.push(s);
    }
  }

  // 3. 中文重叠 bigram 集合（排除纯否定词/时态虚词本身的噪声干扰）
  const zhBigrams = [];
  const bgSeen = new Set();
  for (const seg of zhSegments) {
    const chars = Array.from(seg);
    for (let i = 0; i + 1 < chars.length; i += 1) {
      const bg = chars[i] + chars[i + 1];
      if (!bgSeen.has(bg)) {
        bgSeen.add(bg);
        zhBigrams.push(bg);
      }
    }
  }

  // 若中文停用词过滤后完全空了，退回原始查询里提取的 bigram，避免短查询丢失
  if (zhBigrams.length === 0 && asciiWords.length === 0 && exactLowers.length === 0) {
    const built = buildSearchText(raw);
    for (const tk of built.tokens) {
      if (tk.kind === 'bigram' && !bgSeen.has(tk.t)) {
        bgSeen.add(tk.t);
        zhBigrams.push(tk.t);
      } else if (tk.kind === 'word' && !asciiSeen.has(tk.t)) {
        asciiSeen.add(tk.t);
        asciiWords.push(tk.t);
      }
    }
  }

  return { exactLowers, asciiWords, zhSegments, zhBigrams };
}

function quoteFtsToken(tok) {
  return '"' + String(tok).replace(/"/g, '""') + '"';
}

/**
 * 构造安全的 FTS5 宽召回表达式（精确符号优先，多词以 OR 组合，避免长自然语言问句整串 AND 变 0 命中）。
 */
function buildHybridFtsExpression(query, intent, units) {
  const clauses = [];
  const seenClause = new Set();
  const addClause = (c) => {
    if (!c || seenClause.has(c)) return;
    seenClause.add(c);
    clauses.push(c);
  };

  // 精确符号：按 buildSearchText 的分词方式包成子短语/AND 子句
  for (const sym of intent.exactSymbols || []) {
    const built = buildSearchText(sym);
    if (built.tokens.length === 1) {
      addClause(quoteFtsToken(built.tokens[0].t));
    } else if (built.tokens.length >= 2) {
      addClause('(' + built.tokens.map((x) => quoteFtsToken(x.t)).join(' AND ') + ')');
    }
  }

  // 英文实词
  for (const w of units.asciiWords) {
    if (clauses.length >= 16) break;
    const built = buildSearchText(w);
    if (built.tokens.length === 1) {
      addClause(quoteFtsToken(built.tokens[0].t));
    } else if (built.tokens.length >= 2) {
      addClause('(' + built.tokens.map((x) => quoteFtsToken(x.t)).join(' AND ') + ')');
    }
  }

  // 中文语义段：短段（2-4字）优先整段 bigram AND，更精准；同时补关键 bigram 保证召回
  for (const seg of units.zhSegments) {
    if (clauses.length >= 20) break;
    const built = buildSearchText(seg);
    if (built.tokens.length === 1) {
      addClause(quoteFtsToken(built.tokens[0].t));
    } else if (built.tokens.length >= 2 && built.tokens.length <= 4) {
      addClause('(' + built.tokens.map((x) => quoteFtsToken(x.t)).join(' AND ') + ')');
    }
  }
  for (const bg of units.zhBigrams) {
    if (clauses.length >= 24) break;
    addClause(quoteFtsToken(bg));
  }

  if (clauses.length === 0) {
    const built = buildSearchText(query);
    for (const tk of built.tokens.slice(0, 12)) {
      addClause(quoteFtsToken(tk.t));
    }
  }

  return clauses.length > 0 ? clauses.join(' OR ') : null;
}

/**
 * 评估单条文本与查询的精确符号覆盖率、词面覆盖率及否定词对齐情况。
 */
export function evaluateTextOverlap(text, intent, units) {
  const raw = String(text || '');
  const low = raw.toLowerCase();

  // 1. 精确符号覆盖
  const exactSymbols = intent.exactSymbols || [];
  const matchedSymbols = [];
  for (const sym of exactSymbols) {
    if (low.includes(sym.toLowerCase())) matchedSymbols.push(sym);
  }
  const exactSymbolCoverage = exactSymbols.length > 0 ? matchedSymbols.length / exactSymbols.length : 0;

  // 2. 词面覆盖率（英文实词 + 中文 bigram 综合覆盖）
  let totalUnits = 0;
  let matchedUnits = 0;

  // 已被 exactSymbols 覆盖的 asciiWords 不重复计权重，但精确符号本身计高权重 2
  for (const sym of exactSymbols) {
    totalUnits += 2;
    if (low.includes(sym.toLowerCase())) matchedUnits += 2;
  }

  for (const w of units.asciiWords) {
    if (exactSymbols.some((s) => s.toLowerCase().includes(w))) continue;
    totalUnits += 1.5;
    if (low.includes(w)) matchedUnits += 1.5;
  }

  // 中文语义段整段命中可加分，否则按 bigram 算
  for (const bg of units.zhBigrams) {
    totalUnits += 1;
    if (raw.includes(bg)) matchedUnits += 1;
  }

  // 整串包含特判（短单字/双字查询）
  let lexicalCoverage = totalUnits > 0 ? Math.min(1, matchedUnits / totalUnits) : 0;
  if (intent.query && low.includes(intent.query.toLowerCase())) {
    lexicalCoverage = 1;
  }

  // 3. 否定/约束词对齐
  let negationMatched = false;
  if (intent.hasNegation) {
    for (const nt of ZH_NEGATION_TERMS) {
      if (raw.includes(nt)) { negationMatched = true; break; }
    }
    if (!negationMatched) {
      EN_NEGATION_RE.lastIndex = 0;
      negationMatched = EN_NEGATION_RE.test(raw);
    }
  }

  return {
    exactSymbolCoverage,
    matchedSymbols,
    lexicalCoverage,
    negationMatched,
  };
}

function normalizeWeightsForChannels(baseWeights, activeFlags) {
  const keys = ['fts', 'vector', 'ledger'];
  let sum = 0;
  const raw = {};
  for (const k of keys) {
    const v = activeFlags[k] ? Math.max(0, Number(baseWeights[k]) || 0) : 0;
    raw[k] = v;
    sum += v;
  }
  if (sum <= 0) return { fts: 0, vector: 0, ledger: 0 };
  return {
    fts: Number((raw.fts / sum).toFixed(4)),
    vector: Number((raw.vector / sum).toFixed(4)),
    ledger: Number((raw.ledger / sum).toFixed(4)),
  };
}

function optionalAudienceCols(db, table, alias) {
  try {
    const cols = new Set(db.prepare('PRAGMA table_info(' + table + ')').all().map((c) => c.name));
    let extra = '';
    if (cols.has('audience')) extra += ', ' + alias + '.audience AS audience';
    if (cols.has('scene')) extra += ', ' + alias + '.scene AS scene';
    return extra;
  } catch {
    return '';
  }
}

// ── 路 1：FTS5 词面检索（words + summaries）──────────────────────────────────
function searchFtsChannel(db, query, intent, units, opts, viewerCtx) {
  const status = { available: false, degraded: false, count: 0, reason: null };
  if (!tableExists(db, 'echo_words') || !tableExists(db, 'echo_words_fts')) {
    status.reason = 'echo_words_fts_missing';
    return { items: [], status };
  }

  const expr = buildHybridFtsExpression(query, intent, units);
  if (!expr) {
    status.available = true;
    status.reason = 'empty_fts_expression';
    return { items: [], status };
  }

  status.available = true;
  const candCap = Math.max(30, Math.min(120, Number(opts.ftsCandidateLimit) || (opts.limit * 4)));
  const sources = new Map();
  try {
    for (const s of db.prepare("SELECT echo_source_id, namespace, source_version FROM echo_index_sources WHERE state='committed'").all()) {
      sources.set(s.echo_source_id, { namespace: s.namespace || 'log', sourceVersion: s.source_version || null });
    }
  } catch { /* ignore */ }

  const results = [];
  const seenKeys = new Set();

  // 1a. echo_words_fts
  try {
    let ftsRows = [];
    try {
      ftsRows = db.prepare(
        'SELECT f.rowid AS rid, bm25(echo_words_fts) AS bm25_score FROM echo_words_fts f WHERE echo_words_fts MATCH ? ORDER BY bm25_score, f.rowid LIMIT ?',
      ).all(expr, candCap);
    } catch {
      ftsRows = [];
    }

    if (ftsRows.length > 0) {
      const rids = ftsRows.map((r) => Number(r.rid));
      const bm25ByRid = new Map(ftsRows.map((r) => [Number(r.rid), Number(r.bm25_score)]));
      const audCols = optionalAudienceCols(db, 'echo_words', 'w');
      const placeholders = rids.map(() => '?').join(',');
      const where = ['w.rowid IN (' + placeholders + ')'];
      const params = [...rids];
      if (opts.echoSourceId) {
        where.push('w.echo_source_id = ?');
        params.push(opts.echoSourceId);
      }
      if (opts.since) {
        where.push('julianday(w.t) >= julianday(?)');
        params.push(opts.since);
      }
      if (opts.until) {
        where.push('julianday(w.t) <= julianday(?)');
        params.push(opts.until);
      }
      const rows = db.prepare([
        'SELECT w.rowid AS rid, w.echo_source_id, w.word_ord, w.session, w.ws, w.seq, w.t, w.role, w.kind,',
        '       w.content_class, w.text' + audCols,
        'FROM echo_words w',
        'WHERE ' + where.join(' AND '),
      ].join(' ')).all(...params);

      for (const row of rows) {
        const src = sources.get(row.echo_source_id);
        if (!src) continue;
        if (!opts.includeNonDialogue && row.content_class && row.content_class !== 'dialogue') continue;
        if (viewerCtx.hasExplicitViewer && !allowed(inferAudienceFromStorageRow(row), viewerCtx.viewer)) continue;
        const rawText = String(row.text || '');
        const overlap = evaluateTextOverlap(rawText, intent, units);
        // 避免 FTS OR 误拉进零重叠噪音
        if (overlap.lexicalCoverage <= 0 && overlap.exactSymbolCoverage <= 0) continue;

        const key = 'w:' + row.echo_source_id + ':' + Number(row.word_ord);
        if (seenKeys.has(key)) continue;
        seenKeys.add(key);

        const safeText = viewerCtx.nonOwner ? redactForViewer(rawText, viewerCtx.viewer) : rawText;
        const bm25 = bm25ByRid.get(Number(row.rid)) ?? 0;
        results.push({
          key,
          kind: 'echo_word',
          surface: 'words',
          ptr: makePtr(src.namespace, row.session, Number(row.seq)),
          echoSourceId: row.echo_source_id,
          namespace: src.namespace,
          wordOrd: Number(row.word_ord),
          session: row.session,
          seq: Number(row.seq),
          t: row.t,
          role: row.role || null,
          text: safeText,
          snippet: safeText.length > 280 ? safeText.slice(0, 280) + '…' : safeText,
          authority: 'echo_word',
          superseded: false,
          supersededBy: null,
          validUntil: null,
          bm25,
          overlap,
          channelScore: (overlap.exactSymbolCoverage * 4.0) + (overlap.lexicalCoverage * 2.0) + (1 / (1 + Math.max(0, 10 + bm25))),
        });
      }
    }
  } catch (err) {
    status.degraded = true;
    status.reason = 'fts_words_error:' + String((err && err.message) || err).slice(0, 120);
  }

  // 1b. echo_summaries_fts（补充摘要面）
  if (tableExists(db, 'echo_summaries') && tableExists(db, 'echo_summaries_fts')) {
    try {
      const sumCap = Math.min(30, candCap);
      const sumFts = db.prepare(
        'SELECT f.rowid AS rid, bm25(echo_summaries_fts) AS bm25_score FROM echo_summaries_fts f WHERE echo_summaries_fts MATCH ? ORDER BY bm25_score, f.rowid LIMIT ?',
      ).all(expr, sumCap);
      if (sumFts.length > 0) {
        const rids = sumFts.map((r) => Number(r.rid));
        const bm25ByRid = new Map(sumFts.map((r) => [Number(r.rid), Number(r.bm25_score)]));
        const audCols = optionalAudienceCols(db, 'echo_summaries', 's');
        const where = ['s.rowid IN (' + rids.map(() => '?').join(',') + ')'];
        const params = [...rids];
        if (opts.echoSourceId) {
          where.push('s.echo_source_id = ?');
          params.push(opts.echoSourceId);
        }
        if (opts.since) {
          where.push('julianday(s.t) >= julianday(?)');
          params.push(opts.since);
        }
        if (opts.until) {
          where.push('julianday(s.t) <= julianday(?)');
          params.push(opts.until);
        }
        const rows = db.prepare([
          'SELECT s.rowid AS rid, s.echo_source_id, s.cmp_id, s.t, s.session, s.ws, s.status, s.summary' + audCols,
          'FROM echo_summaries s',
          'WHERE ' + where.join(' AND '),
        ].join(' ')).all(...params);

        for (const row of rows) {
          if (!sources.has(row.echo_source_id)) continue;
          if (row.status === 'void') continue;
          if (viewerCtx.hasExplicitViewer && !allowed(inferAudienceFromStorageRow(row), viewerCtx.viewer)) continue;
          const rawText = String(row.summary || '');
          const overlap = evaluateTextOverlap(rawText, intent, units);
          if (overlap.lexicalCoverage <= 0 && overlap.exactSymbolCoverage <= 0) continue;

          const key = 's:' + row.echo_source_id + ':' + String(row.cmp_id);
          if (seenKeys.has(key)) continue;
          seenKeys.add(key);

          const safeText = viewerCtx.nonOwner ? redactForViewer(rawText, viewerCtx.viewer) : rawText;
          const bm25 = bm25ByRid.get(Number(row.rid)) ?? 0;
          results.push({
            key,
            kind: 'echo_summary',
            surface: 'summaries',
            ptr: 'idx:' + String(row.cmp_id),
            echoSourceId: row.echo_source_id,
            namespace: 'idx',
            cmpId: String(row.cmp_id),
            session: row.session,
            seq: null,
            t: row.t,
            role: null,
            text: safeText,
            snippet: safeText.length > 280 ? safeText.slice(0, 280) + '…' : safeText,
            authority: 'echo_summary',
            superseded: false,
            supersededBy: null,
            validUntil: null,
            bm25,
            overlap,
            channelScore: (overlap.exactSymbolCoverage * 3.6) + (overlap.lexicalCoverage * 1.8) + (1 / (1 + Math.max(0, 10 + bm25))),
          });
        }
      }
    } catch { /* summaries FTS 可选增强，出错不阻断 words */ }
  }

  // 路内排序：精确符号命中 > 综合词面分 > BM25（越负越强）> 时间新近
  results.sort((a, b) => {
    if (b.overlap.exactSymbolCoverage !== a.overlap.exactSymbolCoverage) {
      return b.overlap.exactSymbolCoverage - a.overlap.exactSymbolCoverage;
    }
    if (b.channelScore !== a.channelScore) return b.channelScore - a.channelScore;
    if (a.bm25 !== b.bm25) return a.bm25 - b.bm25;
    return String(b.t || '').localeCompare(String(a.t || ''));
  });

  status.count = results.length;
  return { items: results.slice(0, candCap), status };
}

// ── 路 2：句窗语义向量检索（优雅降级，永不阻断）───────────────────────────────
async function searchVectorChannel(db, query, intent, units, opts, viewerCtx) {
  const status = { available: false, degraded: false, count: 0, reason: null, mode: null };
  if (opts.enableVector === false) {
    status.reason = 'disabled';
    return { items: [], status };
  }

  const vecLimit = Math.max(20, Math.min(80, Number(opts.vectorCandidateLimit) || (opts.limit * 4)));
  let rawHits = null;
  let resolvedSourceId = opts.echoSourceId || null;

  try {
    if (typeof opts.vectorSearchFn === 'function') {
      status.mode = 'injected';
      const out = await opts.vectorSearchFn(query, {
        db,
        limit: vecLimit,
        echoSourceId: resolvedSourceId,
        intent,
      });
      rawHits = Array.isArray(out) ? out : (out && Array.isArray(out.results) ? out.results : []);
      status.available = true;
    } else if (opts.queryVector || (opts.embedder && typeof opts.embedder.embedQueries === 'function')) {
      if (!tableExists(db, 'echo_index_sources') || !tableExists(db, 'echo_vector_models')) {
        status.degraded = true;
        status.reason = 'vector_tables_missing';
        return { items: [], status };
      }

      if (!resolvedSourceId) {
        const firstSrc = db
          .prepare("SELECT echo_source_id FROM echo_index_sources WHERE state = 'committed' ORDER BY generation DESC, echo_source_id ASC LIMIT 1")
          .get();
        if (firstSrc) resolvedSourceId = String(firstSrc.echo_source_id);
      }
      if (!resolvedSourceId) {
        status.degraded = true;
        status.reason = 'no_committed_source';
        return { items: [], status };
      }

      let modelKey = opts.modelKey || null;
      if (!modelKey) {
        const modelRow = db
          .prepare("SELECT model_key FROM echo_vector_models WHERE preprocess_spec LIKE '%sentence-window%' ORDER BY created_at DESC LIMIT 1")
          .get();
        if (modelRow) modelKey = String(modelRow.model_key);
      }
      if (!modelKey) {
        status.degraded = true;
        status.reason = 'window_model_not_found';
        return { items: [], status };
      }

      let qVec = opts.queryVector || null;
      if (!qVec && opts.embedder) {
        const embedded = await opts.embedder.embedQueries([query]);
        qVec = embedded && embedded[0] ? embedded[0].vector : null;
      }
      if (!qVec) {
        status.degraded = true;
        status.reason = 'query_embedding_unavailable';
        return { items: [], status };
      }

      status.mode = 'window-vectors';
      const res = searchWindowVectors(db, qVec, {
        modelKey,
        echoSourceId: resolvedSourceId,
        limit: vecLimit,
        vectorDb: opts.vectorDb || null,
        preferMetaOnly: opts.preferMetaOnly === true,
      });
      rawHits = Array.isArray(res && res.results) ? res.results : [];
      status.available = true;
    } else {
      status.degraded = true;
      status.reason = 'no_vector_provider';
      return { items: [], status };
    }
  } catch (err) {
    status.available = false;
    status.degraded = true;
    status.reason = (err && err.code) || 'vector_search_failed';
    return { items: [], status };
  }

  if (!Array.isArray(rawHits) || rawHits.length === 0) {
    status.count = 0;
    return { items: [], status };
  }

  // 按 wordOrd 批量水合原文与元数据（仅当需要且 echo_words 存在时）
  const hasWordsTable = tableExists(db, 'echo_words');
  const wordMetaByKey = new Map();
  if (hasWordsTable) {
    const audCols = optionalAudienceCols(db, 'echo_words', 'w');
    const bySource = new Map();
    for (const h of rawHits) {
      const sid = h.echoSourceId || resolvedSourceId;
      const ord = h.wordOrd !== undefined ? Number(h.wordOrd) : null;
      if (sid && Number.isInteger(ord) && ord >= 0) {
        if (!bySource.has(sid)) bySource.set(sid, new Set());
        bySource.get(sid).add(ord);
      }
    }
    for (const [sid, ordSet] of bySource) {
      const ords = Array.from(ordSet);
      const ph = ords.map(() => '?').join(',');
      try {
        const rows = db.prepare(
          'SELECT w.echo_source_id, w.word_ord, w.session, w.ws, w.seq, w.t, w.role, w.kind, w.text' + audCols
          + ' FROM echo_words w WHERE w.echo_source_id = ? AND w.word_ord IN (' + ph + ')',
        ).all(sid, ...ords);
        for (const r of rows) {
          wordMetaByKey.set(sid + '\u0000' + Number(r.word_ord), r);
        }
      } catch { /* ignore */ }
    }
  }

  const out = [];
  const seenKeys = new Set();
  for (const h of rawHits) {
    const score = Number(h.score !== undefined ? h.score : h.similarity);
    if (!Number.isFinite(score)) continue;
    const sid = h.echoSourceId || resolvedSourceId || null;
    const ord = h.wordOrd !== undefined && h.wordOrd !== null ? Number(h.wordOrd) : null;
    const hydrated = (sid && ord !== null) ? wordMetaByKey.get(sid + '\u0000' + ord) : null;

    if (hydrated && viewerCtx.hasExplicitViewer && !allowed(inferAudienceFromStorageRow(hydrated), viewerCtx.viewer)) {
      continue;
    }

    const fullText = hydrated ? String(hydrated.text || '') : String(h.text || h.snippet || '');
    const charStart = h.charStart !== undefined && h.charStart !== null ? Number(h.charStart) : null;
    const charEnd = h.charEnd !== undefined && h.charEnd !== null ? Number(h.charEnd) : null;
    let windowText = fullText;
    if (
      fullText
      && charStart !== null
      && charEnd !== null
      && charStart >= 0
      && charEnd > charStart
      && charEnd <= fullText.length
    ) {
      windowText = fullText.slice(charStart, charEnd);
    }

    const safeFullText = viewerCtx.nonOwner ? redactForViewer(fullText, viewerCtx.viewer) : fullText;
    const safeWindowText = viewerCtx.nonOwner ? redactForViewer(windowText, viewerCtx.viewer) : windowText;

    const ptr = h.ptr || (hydrated ? makePtr('log', hydrated.session, Number(hydrated.seq)) : null);
    const key = (sid && ord !== null)
      ? ('w:' + sid + ':' + ord)
      : (ptr ? ('ptr:' + ptr) : ('vec:' + out.length));

    // 同一个 word 命中多个句窗时，只保留余弦最高的那一个窗口（已按降序进来，跳过更低分窗口）
    if (seenKeys.has(key)) continue;
    seenKeys.add(key);

    const overlap = evaluateTextOverlap(safeFullText || safeWindowText, intent, units);
    out.push({
      key,
      kind: 'echo_word',
      surface: 'windows',
      ptr,
      echoSourceId: sid,
      namespace: ptr && ptr.startsWith('v4log:') ? 'v4log' : 'log',
      wordOrd: ord,
      windowOrd: h.windowOrd !== undefined && h.windowOrd !== null ? Number(h.windowOrd) : null,
      charStart,
      charEnd,
      session: hydrated ? hydrated.session : (h.session || null),
      seq: hydrated ? Number(hydrated.seq) : (h.seq !== undefined ? Number(h.seq) : null),
      t: hydrated ? hydrated.t : (h.t || null),
      role: hydrated ? (hydrated.role || null) : (h.role || null),
      text: safeFullText,
      snippet: safeWindowText.length > 280 ? safeWindowText.slice(0, 280) + '…' : safeWindowText,
      authority: 'echo_window',
      superseded: false,
      supersededBy: null,
      validUntil: null,
      vectorScore: score,
      overlap,
    });
  }

  out.sort((a, b) => b.vectorScore - a.vectorScore);
  status.count = out.length;
  return { items: out, status };
}

// ── 路 3：《墨》结构化账本检索 + 双时态废止链压制 ─────────────────────────────
function searchLedgerChannel(db, query, intent, units, opts, viewerCtx) {
  const status = { available: false, degraded: false, count: 0, supersededCount: 0, reason: null };
  if (!tableExists(db, 'mo_ledger')) {
    status.reason = 'mo_ledger_missing';
    return { items: [], status, supersededMap: new Map() };
  }

  status.available = true;
  const supersededMap = getSupersededMap(db);
  const hasVis = tableExists(db, 'mo_ledger_visibility');
  const where = [];
  const params = [];
  if (opts.since) {
    where.push('m.t >= ?');
    params.push(opts.since);
  }
  if (opts.until) {
    where.push('m.t <= ?');
    params.push(opts.until);
  }

  const sql = hasVis
    ? 'SELECT m.row_id, m.t, m.type, m.text, m.by, m.ref, m.feel, m.by_user, v.audience, v.scene FROM mo_ledger m LEFT JOIN mo_ledger_visibility v ON v.row_id = m.row_id'
      + (where.length ? ' WHERE ' + where.join(' AND ') : '')
      + ' ORDER BY m.row_id DESC'
    : 'SELECT m.row_id, m.t, m.type, m.text, m.by, m.ref, m.feel, m.by_user FROM mo_ledger m'
      + (where.length ? ' WHERE ' + where.join(' AND ') : '')
      + ' ORDER BY m.row_id DESC';

  const rows = db.prepare(sql).all(...params);
  const rowById = new Map();
  for (const r of rows) rowById.set(Number(r.row_id), r);

  const matchedById = new Map();
  const supersededPenalty = Number.isFinite(Number(opts.supersededPenalty))
    ? Math.max(0.01, Math.min(0.99, Number(opts.supersededPenalty)))
    : DEFAULT_SUPERSEDED_PENALTY;

  const makeLedgerItem = (row, overlap, rawScore, supRec, promotedFrom = null) => {
    const rowId = Number(row.row_id);
    const isSup = Boolean(supRec);
    const safeText = viewerCtx.nonOwner ? redactForViewer(String(row.text || ''), viewerCtx.viewer) : String(row.text || '');
    const safeFeel = row.feel != null
      ? (viewerCtx.nonOwner ? redactForViewer(String(row.feel), viewerCtx.viewer) : String(row.feel))
      : null;

    // 现行权威类型微加权（promise / lead / fact 为事实与承诺主轴）
    const typeBonus = (row.type === 'promise' || row.type === 'lead') ? 1.15 : (row.type === 'fact' ? 1.08 : 1.0);
    const negBoost = Number.isFinite(Number(opts.negationBoost)) ? Number(opts.negationBoost) : 1.25;
    const negBonus = (intent.hasNegation && overlap.negationMatched) ? negBoost : 1.0;
    const effectiveScore = rawScore * typeBonus * negBonus * (isSup ? supersededPenalty : 1.0);

    return {
      key: 'mo:' + rowId,
      kind: 'mo_ledger',
      surface: 'ledger',
      ptr: '墨:' + rowId,
      rowId,
      ledgerType: row.type,
      t: row.t,
      by: row.by,
      ref: row.ref || null,
      feel: safeFeel,
      byUser: Boolean(row.by_user),
      text: safeText,
      snippet: safeText.length > 280 ? safeText.slice(0, 280) + '…' : safeText,
      authority: isSup ? 'ledger_superseded' : 'ledger_active',
      superseded: isSup,
      supersededBy: supRec ? supRec.newMoId : null,
      validUntil: supRec ? supRec.validUntil : null,
      supersedeReason: supRec ? supRec.reason : null,
      promotedFromSupersede: promotedFrom,
      overlap,
      ledgerScore: effectiveScore,
      rawLedgerScore: rawScore,
    };
  };

  for (const row of rows) {
    if (viewerCtx.hasExplicitViewer) {
      const policy = {
        audience: row.audience || 'self',
        scene: row.scene || 'direct',
      };
      if (!allowed(policy, viewerCtx.viewer)) continue;
    }

    const rowId = Number(row.row_id);
    const supRec = supersededMap.get(rowId) || null;
    if (supRec && opts.excludeSuperseded === true) {
      // 即使排除旧条，仍探测它是否命中以便把它的新替代条目拉上来
      const probeText = String(row.text || '') + (row.feel ? ' ' + String(row.feel) : '');
      const probeOverlap = evaluateTextOverlap(probeText, intent, units);
      if (probeOverlap.exactSymbolCoverage > 0 || probeOverlap.lexicalCoverage >= 0.25) {
        const finalTargetId = resolveSupersedeTarget(supersededMap, rowId);
        if (finalTargetId && rowById.has(finalTargetId) && !matchedById.has(finalTargetId)) {
          const targetRow = rowById.get(finalTargetId);
          const tText = String(targetRow.text || '') + (targetRow.feel ? ' ' + String(targetRow.feel) : '');
          const tOverlap = evaluateTextOverlap(tText, intent, units);
          const promotedRaw = Math.max(
            (tOverlap.exactSymbolCoverage * 4.0) + (tOverlap.lexicalCoverage * 2.0),
            ((probeOverlap.exactSymbolCoverage * 4.0) + (probeOverlap.lexicalCoverage * 2.0)) * 0.95,
          );
          matchedById.set(finalTargetId, makeLedgerItem(targetRow, tOverlap, promotedRaw, null, rowId));
        }
      }
      continue;
    }

    const combinedText = String(row.text || '') + (row.feel ? ' ' + String(row.feel) : '') + (row.ref ? ' ' + String(row.ref) : '');
    const overlap = evaluateTextOverlap(combinedText, intent, units);
    // 门限：至少命中一个精确符号，或词面覆盖 >= 0.20（防止无关《墨》被误召回）
    if (overlap.exactSymbolCoverage <= 0 && overlap.lexicalCoverage < 0.20) continue;

    const rawScore = (overlap.exactSymbolCoverage * 4.0) + (overlap.lexicalCoverage * 2.2);
    matchedById.set(rowId, makeLedgerItem(row, overlap, rawScore, supRec, null));

    // 若命中了已废止的旧《墨》，自动将其最终生效替代条目拉进候选并确保新结论分高于旧结论
    if (supRec) {
      status.supersededCount += 1;
      const finalTargetId = resolveSupersedeTarget(supersededMap, rowId);
      if (finalTargetId && rowById.has(finalTargetId)) {
        const targetRow = rowById.get(finalTargetId);
        if (!viewerCtx.hasExplicitViewer || allowed({ audience: targetRow.audience || 'self', scene: targetRow.scene || 'direct' }, viewerCtx.viewer)) {
          const tText = String(targetRow.text || '') + (targetRow.feel ? ' ' + String(targetRow.feel) : '');
          const tOverlap = evaluateTextOverlap(tText, intent, units);
          const existing = matchedById.get(finalTargetId);
          const boostedRaw = Math.max(
            existing ? existing.rawLedgerScore : 0,
            (tOverlap.exactSymbolCoverage * 4.0) + (tOverlap.lexicalCoverage * 2.2),
            rawScore * 1.05,
          );
          matchedById.set(finalTargetId, makeLedgerItem(targetRow, tOverlap, boostedRaw, null, existing ? existing.promotedFromSupersede : rowId));
        }
      }
    }
  }

  const out = Array.from(matchedById.values());
  out.sort((a, b) => {
    // 现行有效《墨》对同分或近似分废止旧《墨》天然占优
    if (b.ledgerScore !== a.ledgerScore) return b.ledgerScore - a.ledgerScore;
    if (a.superseded !== b.superseded) return a.superseded ? 1 : -1;
    return b.rowId - a.rowId;
  });

  const cap = Math.max(20, Math.min(80, Number(opts.ledgerCandidateLimit) || (opts.limit * 4)));
  status.count = out.length;
  return { items: out.slice(0, cap), status, supersededMap };
}

// ── 三路动态权重 RRF 融合（k = 60）────────────────────────────────────────────
export function fuseHybridCandidates({
  ftsItems = [],
  vectorItems = [],
  ledgerItems = [],
  weights,
  intent,
  supersededMap = new Map(),
  supersededPenalty = DEFAULT_SUPERSEDED_PENALTY,
  k = RRF_K,
  ledgerNormFloor = 0.65,
  ledgerNormSlope = 0.45,
  exactSymbolBoost = 0.65,
  negationBoost = 1.25,
}) {
  const map = new Map();

  const touch = (item, channelName, rank) => {
    let entry = map.get(item.key);
    if (!entry) {
      entry = {
        ...item,
        channels: [],
        ranks: { fts: null, vector: null, ledger: null },
        rrfScore: 0,
        vectorScore: item.vectorScore !== undefined ? item.vectorScore : null,
        bm25: item.bm25 !== undefined ? item.bm25 : null,
        ledgerScore: item.ledgerScore !== undefined ? item.ledgerScore : null,
      };
      map.set(item.key, entry);
    } else {
      // 合流时保留更丰富的句窗定位、向量分与原文
      if (item.vectorScore !== undefined && item.vectorScore !== null) {
        entry.vectorScore = entry.vectorScore === null ? item.vectorScore : Math.max(entry.vectorScore, item.vectorScore);
      }
      if (item.charStart !== undefined && item.charStart !== null && entry.charStart == null) {
        entry.charStart = item.charStart;
        entry.charEnd = item.charEnd;
        entry.windowOrd = item.windowOrd;
      }
      if (item.bm25 !== undefined && item.bm25 !== null && entry.bm25 == null) {
        entry.bm25 = item.bm25;
      }
      if (item.overlap) {
        entry.overlap = {
          exactSymbolCoverage: Math.max(entry.overlap?.exactSymbolCoverage || 0, item.overlap.exactSymbolCoverage || 0),
          matchedSymbols: Array.from(new Set([...(entry.overlap?.matchedSymbols || []), ...(item.overlap.matchedSymbols || [])])),
          lexicalCoverage: Math.max(entry.overlap?.lexicalCoverage || 0, item.overlap.lexicalCoverage || 0),
          negationMatched: Boolean(entry.overlap?.negationMatched || item.overlap.negationMatched),
        };
      }
    }

    if (!entry.channels.includes(channelName)) entry.channels.push(channelName);
    if (entry.ranks[channelName] === null || rank < entry.ranks[channelName]) {
      entry.ranks[channelName] = rank;
    }
  };

  ftsItems.forEach((item, idx) => touch(item, 'fts', idx + 1));
  vectorItems.forEach((item, idx) => touch(item, 'vector', idx + 1));
  ledgerItems.forEach((item, idx) => touch(item, 'ledger', idx + 1));

  const fused = [];
  for (const entry of map.values()) {
    let rrf = 0;
    if (entry.ranks.fts !== null) rrf += weights.fts / (k + entry.ranks.fts);
    if (entry.ranks.vector !== null) rrf += weights.vector / (k + entry.ranks.vector);
    if (entry.ranks.ledger !== null) {
      let ledgerW = weights.ledger;
      // 跨通道可达权重归一化：现行有效《墨》仅存在于 ledger 单通道，不应因 echo_words 叠加 fts+vector 双路而被天然压低 3-4 倍
      if (entry.kind === 'mo_ledger' && !entry.superseded) {
        const lexCov = entry.overlap ? Number(entry.overlap.lexicalCoverage || 0) : 0;
        const symCov = entry.overlap ? Number(entry.overlap.exactSymbolCoverage || 0) : 0;
        const matchStrength = Math.max(lexCov, symCov);
        if (matchStrength >= 0.30 || entry.promotedFromSupersede) {
          const dualSpan = (weights.fts || 0) + (weights.vector || 0);
          const normWeight = dualSpan * (ledgerNormFloor + ledgerNormSlope * Math.min(1, matchStrength));
          ledgerW = Math.max(ledgerW, normWeight);
        }
      }
      rrf += ledgerW / (k + entry.ranks.ledger);
    }

    let multiplier = 1.0;

    // 1. 多路共振加权
    if (entry.channels.length >= 2) {
      multiplier *= entry.channels.length === 3 ? 1.25 : 1.15;
    }

    // 2. 精确符号加权 / 缺失衰减（根治稠密向量专有名词失明）
    if (intent.hasExactSymbols) {
      const symCov = entry.overlap ? entry.overlap.exactSymbolCoverage : 0;
      if (symCov > 0) {
        multiplier *= (1 + exactSymbolBoost * symCov);
      } else {
        multiplier *= 0.60;
      }
    }

    // 3. 否定/约束词对齐加权
    if (intent.hasNegation) {
      if (entry.overlap && entry.overlap.negationMatched) {
        multiplier *= negationBoost;
      } else if (entry.channels.length === 1 && entry.channels[0] === 'vector') {
        multiplier *= 0.85;
      }
    }

    // 4. 《墨》权威度加权与双时态废止压制
    if (entry.kind === 'mo_ledger') {
      if (entry.superseded) {
        multiplier *= supersededPenalty;
      } else {
        const temporalBoost = (intent.hasTemporal && intent.temporalBias !== 'past') ? 1.35 : 1.20;
        const supersedeBoost = entry.promotedFromSupersede ? 1.25 : 1.0;
        multiplier *= temporalBoost * supersedeBoost;
      }
    }

    const score = rrf * multiplier;
    fused.push({
      ...entry,
      rrfScore: Number(rrf.toFixed(6)),
      score: Number(score.toFixed(6)),
      reranked: false,
      rerankScore: null,
    });
  }

  // 不变量保障：同一条废止链的新《墨》严格高于被它废止的旧《墨》
  const byRowId = new Map();
  for (const item of fused) {
    if (item.kind === 'mo_ledger' && item.rowId != null) byRowId.set(item.rowId, item);
  }
  for (const item of fused) {
    if (item.kind === 'mo_ledger' && item.superseded && item.rowId != null) {
      const finalNewId = resolveSupersedeTarget(supersededMap, item.rowId);
      const newer = finalNewId ? byRowId.get(finalNewId) : null;
      if (newer && newer.score <= item.score) {
        newer.score = Number((item.score * 1.35 + 0.001).toFixed(6));
      }
    }
  }

  fused.sort((a, b) => {
    if (b.score !== a.score) return b.score - a.score;
    if (a.superseded !== b.superseded) return a.superseded ? 1 : -1;
    return String(a.ptr || '').localeCompare(String(b.ptr || ''));
  });

  return fused;
}

// ── CRAG 三态自纠偏门控（high / ambiguous / abstain）──────────────────────────
export function evaluateCragGate({
  query,
  intent,
  candidates = [],
  channels = {},
  thresholds = {},
  k = RRF_K,
}) {
  const th = Object.assign({}, DEFAULT_CRAG_THRESHOLDS, thresholds || {});

  if (!candidates || candidates.length === 0) {
    return {
      verdict: 'abstain',
      confidence: 0,
      abstained: true,
      abstainReason: '三路检索均未命中任何相关记忆证据（零召回），已弃权不强推',
      needsVerification: false,
      verificationHint: null,
      signals: {
        top1Score: 0,
        top1Norm: 0,
        lexicalCoverage: 0,
        exactSymbolCoverage: 0,
        vectorCosine: null,
        rerankScore: null,
        margin: 0,
        multiChannelHits: 0,
        top1Superseded: false,
      },
    };
  }

  const top1 = candidates[0];
  const top2 = candidates.length > 1 ? candidates[1] : null;
  const maxTheoreticalRrf = 1 / (k + 1);
  const top1Norm = Math.min(1.5, top1.score / maxTheoreticalRrf);
  const lexicalCoverage = top1.overlap ? Number(top1.overlap.lexicalCoverage || 0) : 0;
  const exactSymbolCoverage = top1.overlap ? Number(top1.overlap.exactSymbolCoverage || 0) : 0;
  const vectorCosine = top1.vectorScore !== null && top1.vectorScore !== undefined ? Number(top1.vectorScore) : null;
  const rerankScore = top1.rerankScore !== null && top1.rerankScore !== undefined ? Number(top1.rerankScore) : null;
  const margin = top2 && top1.score > 0
    ? Math.max(0, (top1.score - top2.score) / top1.score)
    : 1;
  const multiChannelHits = Array.isArray(top1.channels) ? top1.channels.length : 1;
  const top1Superseded = Boolean(top1.superseded);

  // 综合信心分 [0, 1]
  const lexPart = lexicalCoverage;
  const symPart = intent.hasExactSymbols ? exactSymbolCoverage : lexicalCoverage;
  const vecPart = vectorCosine !== null ? Math.max(0, Math.min(1, vectorCosine)) : 0;
  const rerankPart = rerankScore !== null ? Math.max(0, Math.min(1, rerankScore)) : 0;

  let confidence;
  if (rerankScore !== null) {
    confidence = 0.45 * rerankPart + 0.30 * Math.max(lexPart, vecPart) + 0.15 * symPart + 0.10 * Math.min(1, margin + (multiChannelHits > 1 ? 0.3 : 0));
  } else if (vectorCosine !== null) {
    confidence = intent.hasExactSymbols
      ? (0.45 * symPart + 0.25 * vecPart + 0.20 * lexPart + 0.10 * Math.min(1, margin + (multiChannelHits > 1 ? 0.3 : 0)))
      : (0.45 * vecPart + 0.35 * lexPart + 0.10 * Math.min(1, top1Norm) + 0.10 * Math.min(1, margin + (multiChannelHits > 1 ? 0.3 : 0)));
  } else {
    confidence = intent.hasExactSymbols
      ? (0.55 * symPart + 0.30 * lexPart + 0.15 * Math.min(1, top1Norm))
      : (0.70 * lexPart + 0.20 * Math.min(1, top1Norm) + 0.10 * Math.min(1, margin + (multiChannelHits > 1 ? 0.3 : 0)));
  }
  if (top1Superseded) {
    confidence *= 0.55;
  } else if (top1.kind === 'mo_ledger' && lexicalCoverage >= 0.45) {
    // 现行有效《墨》是高权威结构化结论，达实质词面重叠时享小幅权威置信增益
    confidence += 0.08;
  }
  confidence = Number(Math.max(0, Math.min(1, confidence)).toFixed(4));

  const signals = {
    top1Score: top1.score,
    top1Norm: Number(top1Norm.toFixed(4)),
    lexicalCoverage: Number(lexicalCoverage.toFixed(4)),
    exactSymbolCoverage: Number(exactSymbolCoverage.toFixed(4)),
    vectorCosine: vectorCosine !== null ? Number(vectorCosine.toFixed(4)) : null,
    rerankScore: rerankScore !== null ? Number(rerankScore.toFixed(4)) : null,
    margin: Number(margin.toFixed(4)),
    multiChannelHits,
    top1Superseded,
  };

  // 1. 判定 abstain（宁缺毋滥，阻断低重叠/低相似度强推）
  const noLexical = lexicalCoverage < th.minLexicalForKeep;
  const noStrongVector = vectorCosine === null || vectorCosine < th.abstainVectorMin;
  const noStrongRerank = rerankScore === null || rerankScore < th.abstainRerankMin;

  if (noLexical && noStrongVector && noStrongRerank) {
    return {
      verdict: 'abstain',
      confidence,
      abstained: true,
      abstainReason: 'Top-1 候选词面重叠过低且无足够语义/精排证据支撑，触发 CRAG 弃权（避免强推噪音）',
      needsVerification: false,
      verificationHint: null,
      signals,
    };
  }

  if (
    intent.hasExactSymbols
    && exactSymbolCoverage === 0
    && lexicalCoverage < 0.30
    && (vectorCosine === null || vectorCosine < th.highVectorMin)
    && (rerankScore === null || rerankScore < th.highRerankMin)
  ) {
    return {
      verdict: 'abstain',
      confidence,
      abstained: true,
      abstainReason: '查询包含精确符号（' + intent.exactSymbols.slice(0, 3).join(', ') + '），但候选均未命中该符号且语义支撑不足，已弃权',
      needsVerification: false,
      verificationHint: null,
      signals,
    };
  }

  if (confidence < th.abstainConfidence) {
    return {
      verdict: 'abstain',
      confidence,
      abstained: true,
      abstainReason: '综合证据置信度（' + confidence + '）低于弃权阈值（' + th.abstainConfidence + '），已弃权',
      needsVerification: false,
      verificationHint: null,
      signals,
    };
  }

  // 2. 判定 high（高置信直出）
  const strongExactHit = intent.hasExactSymbols && exactSymbolCoverage >= 0.5 && lexicalCoverage >= 0.35;
  const strongMultiChannel = multiChannelHits >= 2 && (lexicalCoverage >= 0.45 || (vectorCosine !== null && vectorCosine >= 0.62));
  const strongSingleChannel = lexicalCoverage >= th.highLexicalMin
    || (vectorCosine !== null && vectorCosine >= th.highVectorMin)
    || (rerankScore !== null && rerankScore >= th.highRerankMin);

  if (!top1Superseded && (strongExactHit || strongMultiChannel || strongSingleChannel || confidence >= th.highConfidence)) {
    return {
      verdict: 'high',
      confidence,
      abstained: false,
      abstainReason: null,
      needsVerification: false,
      verificationHint: null,
      signals,
    };
  }

  // 3. 判定 ambiguous（弱相关或仅剩已废止旧结论，提示二次核实）
  const verificationHint = top1Superseded
    ? '最接近的历史记录已被双时态废止链标记为失效（validUntil=' + (top1.validUntil || 'unknown') + '），建议核实最新状态。'
    : '命中证据相关度中等（confidence=' + confidence + '），建议打开原门牌核实上下文或补充精确关键词。';

  return {
    verdict: 'ambiguous',
    confidence,
    abstained: false,
    abstainReason: null,
    needsVerification: true,
    verificationHint,
    signals,
  };
}

// ── P1 Cross-Encoder 精排插件槽 ──────────────────────────────────────────────
async function applyOptionalReranker(query, candidates, rerankerFn, options = {}) {
  const meta = { enabled: false, applied: false, degraded: false, topN: 0, error: null };
  if (typeof rerankerFn !== 'function' || candidates.length === 0) {
    return { candidates, meta };
  }

  meta.enabled = true;
  const topN = Math.max(1, Math.min(candidates.length, Number(options.rerankTopN) || 30));
  meta.topN = topN;
  const head = candidates.slice(0, topN);
  const tail = candidates.slice(topN);
  const supersededPenalty = Number.isFinite(Number(options.supersededPenalty))
    ? Math.max(0.01, Math.min(0.99, Number(options.supersededPenalty)))
    : DEFAULT_SUPERSEDED_PENALTY;

  try {
    const rawOut = await rerankerFn(query, head.map((c, idx) => ({
      index: idx,
      key: c.key,
      ptr: c.ptr,
      kind: c.kind,
      text: c.text || c.snippet || '',
      snippet: c.snippet || '',
      rrfScore: c.rrfScore,
      score: c.score,
      superseded: c.superseded,
    })));

    if (!Array.isArray(rawOut) || rawOut.length === 0) {
      meta.degraded = true;
      meta.error = 'reranker_empty_output';
      return { candidates, meta };
    }

    const scoreByIndex = new Map();
    const scoreByKey = new Map();
    const scoreByPtr = new Map();

    if (typeof rawOut[0] === 'number') {
      rawOut.forEach((s, idx) => {
        if (Number.isFinite(Number(s))) scoreByIndex.set(idx, Number(s));
      });
    } else {
      for (let i = 0; i < rawOut.length; i += 1) {
        const item = rawOut[i];
        if (!item || typeof item !== 'object') continue;
        const sc = Number(item.score !== undefined ? item.score : item.rerankScore);
        if (!Number.isFinite(sc)) continue;
        if (Number.isInteger(item.index)) scoreByIndex.set(item.index, sc);
        if (typeof item.key === 'string') scoreByKey.set(item.key, sc);
        if (typeof item.ptr === 'string') scoreByPtr.set(item.ptr, sc);
      }
    }

    const maxRrf = Math.max(1e-9, ...head.map((c) => c.score));
    const rerankedHead = head.map((c, idx) => {
      let rs = scoreByIndex.has(idx) ? scoreByIndex.get(idx) : null;
      if (rs === null && scoreByKey.has(c.key)) rs = scoreByKey.get(c.key);
      if (rs === null && c.ptr && scoreByPtr.has(c.ptr)) rs = scoreByPtr.get(c.ptr);
      if (rs === null) return c;

      const normRrf = c.score / maxRrf;
      const clampedRs = Math.max(0, Math.min(1, rs));
      // 严防已废止旧《墨》借 Cross-Encoder 精排诈尸
      const fusedScore = (0.70 * clampedRs + 0.30 * normRrf) * (c.superseded ? supersededPenalty : 1.0);
      return {
        ...c,
        reranked: true,
        rerankScore: Number(clampedRs.toFixed(6)),
        score: Number(fusedScore.toFixed(6)),
      };
    });

    rerankedHead.sort((a, b) => {
      if (b.score !== a.score) return b.score - a.score;
      if (a.superseded !== b.superseded) return a.superseded ? 1 : -1;
      return b.rrfScore - a.rrfScore;
    });

    meta.applied = true;
    return { candidates: [...rerankedHead, ...tail], meta };
  } catch (err) {
    if (options.failOnRerankerError === true) throw err;
    meta.degraded = true;
    meta.error = String((err && err.message) || err).slice(0, 160);
    return { candidates, meta };
  }
}

/**
 * ECHO P0 混合记忆检索主入口。
 *
 * @param {object} dbOrStore  SQLite db 句柄或 MetaStore 实例
 * @param {string} query      用户查询串
 * @param {object} [options]
 *   - limit: number (默认 10, 1..50)
 *   - echoSourceId?: string
 *   - since?: string
 *   - until?: string
 *   - includeNonDialogue?: boolean (默认 false)
 *   - excludeSuperseded?: boolean (默认 false；false 时保留旧《墨》但降权 ×0.25 并打 superseded 标记)
 *   - supersededPenalty?: number (默认 0.25)
 *   - enableVector?: boolean (默认 true；无向量模型/向量源时自动优雅退化为 FTS5 + 《墨》两路)
 *   - vectorSearchFn?: (query, ctx) => Promise<Array|object>
 *   - queryVector?: Float32Array|number[]
 *   - embedder?: { embedQueries(texts: string[]): Promise<Array<{ vector }>> }
 *   - modelKey?: string
 *   - vectorDb?: object
 *   - preferMetaOnly?: boolean
 *   - rerankerFn?: (query, candidates) => Promise<Array|number[]>（P1 Cross-Encoder 插件槽）
 *   - rerankTopN?: number (默认 30)
 *   - cragThresholds?: object
 *   - viewer?: object（受众隔离与非 owner 脱敏）
 *   - returnAbstainedCandidates?: boolean（默认 false；true 时弃权仍在 rawCandidates 返回被抑制候选供调试）
 */
export async function echoHybridSearch(dbOrStore, query, options = {}) {
  const t0 = Date.now();
  const db = unwrapDb(dbOrStore);
  const q = String(query == null ? '' : query).trim();
  if (!q) {
    throw Object.assign(new Error('query must be a non-empty string'), { code: 'INVALID_INPUT' });
  }

  const limit = Math.max(1, Math.min(50, Number.isFinite(Number(options.limit)) ? Math.trunc(Number(options.limit)) : 10));
  const genome = (options.genome && typeof options.genome === 'object') ? options.genome : defaultEchoGenome;
  const effRrfK = Number.isFinite(Number(genome?.rrfK)) ? Math.round(Number(genome.rrfK)) : RRF_K;
  const effSupersededPenalty = options.supersededPenalty !== undefined
    ? options.supersededPenalty
    : (Number.isFinite(Number(genome?.supersededPenalty)) ? Number(genome.supersededPenalty) : undefined);
  const effNegationBoost = Number.isFinite(Number(genome?.negationBoost)) ? Number(genome.negationBoost) : 1.25;
  const opts = Object.assign({}, options, { limit, ...(effSupersededPenalty !== undefined ? { supersededPenalty: effSupersededPenalty } : {}), negationBoost: effNegationBoost });

  const hasExplicitViewer = Object.prototype.hasOwnProperty.call(opts, 'viewer') && opts.viewer !== undefined;
  const viewer = resolveViewerOrDefault(opts.viewer);
  const nonOwner = hasExplicitViewer && !isPrivilegedViewer(viewer);
  const viewerCtx = { hasExplicitViewer, viewer, nonOwner };

  // 1. 意图识别与特征提取
  const intent = classifyQueryIntent(q);
  if (genome && genome.intentWeights) {
    const gKey = intent.intent === 'ledger_temporal' ? 'temporal' : intent.intent;
    const gw = genome.intentWeights[gKey] || genome.intentWeights[intent.intent];
    if (gw && Number.isFinite(Number(gw.fts)) && Number.isFinite(Number(gw.vector)) && Number.isFinite(Number(gw.ledger))) {
      intent.weights = { fts: Number(gw.fts), vector: Number(gw.vector), ledger: Number(gw.ledger) };
    }
  }
  const units = extractQueryUnits(q, intent);

  // 2. 三路独立召回（均只读，向量缺失自动降级不报错）
  const ftsRes = searchFtsChannel(db, q, intent, units, opts, viewerCtx);
  const vecRes = await searchVectorChannel(db, q, intent, units, opts, viewerCtx);
  const ledgerRes = searchLedgerChannel(db, q, intent, units, opts, viewerCtx);

  const activeFlags = {
    fts: ftsRes.status.available,
    vector: vecRes.status.available,
    ledger: ledgerRes.status.available,
  };
  const effectiveWeights = normalizeWeightsForChannels(intent.weights, activeFlags);

  // 3. 三路动态权重 RRF 融合（k = effRrfK）
  const fusedCandidates = fuseHybridCandidates({
    ftsItems: ftsRes.items,
    vectorItems: vecRes.items,
    ledgerItems: ledgerRes.items,
    weights: effectiveWeights,
    intent,
    supersededMap: ledgerRes.supersededMap,
    supersededPenalty: opts.supersededPenalty,
    k: effRrfK,
    ledgerNormFloor: Number.isFinite(Number(genome?.ledgerNormFloor)) ? Number(genome.ledgerNormFloor) : 0.65,
    ledgerNormSlope: Number.isFinite(Number(genome?.ledgerNormSlope)) ? Number(genome.ledgerNormSlope) : 0.45,
    exactSymbolBoost: Number.isFinite(Number(genome?.exactSymbolBoost)) ? Number(genome.exactSymbolBoost) : 0.65,
    negationBoost: effNegationBoost,
  });

  // 4. 可选 P1 Cross-Encoder 精排插件槽
  const rerankOut = await applyOptionalReranker(q, fusedCandidates, opts.rerankerFn, opts);
  const rankedCandidates = rerankOut.candidates;

  // 5. CRAG 三态自纠偏门控
  const channels = {
    fts: ftsRes.status,
    vector: vecRes.status,
    ledger: ledgerRes.status,
  };
  const genomeCrag = genome ? {
    ...(Number.isFinite(Number(genome.cragHighConf)) ? { highConfidence: Number(genome.cragHighConf) } : {}),
    ...(Number.isFinite(Number(genome.cragAbstainConf)) ? { abstainConfidence: Number(genome.cragAbstainConf) } : {}),
    ...(Number.isFinite(Number(genome.cragMinLexical)) ? { minLexicalForKeep: Number(genome.cragMinLexical) } : {}),
  } : null;
  const crag = evaluateCragGate({
    query: q,
    intent,
    candidates: rankedCandidates,
    channels,
    thresholds: genomeCrag ? Object.assign({}, genomeCrag, opts.cragThresholds || {}) : opts.cragThresholds,
    k: effRrfK,
  });

  const cleanResultItem = (item) => ({
    key: item.key,
    kind: item.kind,
    surface: item.surface,
    ptr: item.ptr,
    score: item.score,
    rrfScore: item.rrfScore,
    reranked: Boolean(item.reranked),
    rerankScore: item.rerankScore,
    vectorScore: item.vectorScore,
    channels: item.channels,
    ranks: item.ranks,
    authority: item.authority,
    superseded: Boolean(item.superseded),
    supersededBy: item.supersededBy ?? null,
    validUntil: item.validUntil ?? null,
    ...(item.supersedeReason ? { supersedeReason: item.supersedeReason } : {}),
    ...(item.promotedFromSupersede ? { promotedFromSupersede: item.promotedFromSupersede } : {}),
    t: item.t || null,
    session: item.session || null,
    seq: item.seq !== undefined ? item.seq : null,
    echoSourceId: item.echoSourceId || null,
    wordOrd: item.wordOrd !== undefined ? item.wordOrd : null,
    windowOrd: item.windowOrd !== undefined ? item.windowOrd : null,
    charStart: item.charStart !== undefined ? item.charStart : null,
    charEnd: item.charEnd !== undefined ? item.charEnd : null,
    rowId: item.rowId !== undefined ? item.rowId : null,
    ledgerType: item.ledgerType || null,
    ref: item.ref || null,
    snippet: item.snippet || '',
    exactSymbolsMatched: item.overlap ? item.overlap.matchedSymbols : [],
    lexicalCoverage: item.overlap ? Number(item.overlap.lexicalCoverage.toFixed(4)) : 0,
  });

  const finalResults = crag.abstained
    ? []
    : rankedCandidates.slice(0, limit).map(cleanResultItem);

  const payload = {
    ok: true,
    engine: 'echo-hybrid-p0',
    query: q,
    intent: {
      type: intent.intent,
      hasExactSymbols: intent.hasExactSymbols,
      exactSymbols: intent.exactSymbols,
      hasNegation: intent.hasNegation,
      negationTerms: intent.negationTerms,
      hasTemporal: intent.hasTemporal,
      temporalTerms: intent.temporalTerms,
      temporalBias: intent.temporalBias,
    },
    weights: {
      base: intent.weights,
      effective: effectiveWeights,
      rrfK: effRrfK,
    },
    channels,
    reranker: rerankOut.meta,
    crag,
    verdict: crag.verdict,
    confidence: crag.confidence,
    abstained: crag.abstained,
    abstainReason: crag.abstainReason,
    counts: {
      returned: finalResults.length,
      fused: rankedCandidates.length,
      fts: ftsRes.status.count,
      vector: vecRes.status.count,
      ledger: ledgerRes.status.count,
      suppressed: crag.abstained ? rankedCandidates.length : Math.max(0, rankedCandidates.length - finalResults.length),
    },
    results: finalResults,
    items: finalResults,
    ms: Date.now() - t0,
  };

  if (opts.returnAbstainedCandidates === true && crag.abstained) {
    payload.rawCandidates = rankedCandidates.slice(0, limit).map(cleanResultItem);
  }

  return payload;
}
