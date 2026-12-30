// src/db/echo-reflex.mjs —— AgentSoul 三级神经反射弧记忆唤起调度器（v2.6.2）
// ============================================================================
// 核心哲学：「全忆永不删 + 三级反射弧分级唤起 + 适应度自然选择降噪」
//   - L0 · 脊髓反射弧（< 5ms，零向量、零大模型、零查询期 SQLite IO）：
//       常驻内存倒排索引：硬约束/红线、精确符号触发器、mo_ledger_supersede 废止旧事实告警热缓存、
//       以及由 fitnessStore 晋升的 L0_reflex 金牌记忆。默认提分并附带废止告警，仅完整硬规则匹配可直接返回。
//   - L1 · 类 DejaVu 杏仁核直觉反射（目标 10–35ms）：
//       复用 echoHybridSearch（三路动态 RRF + CRAG 三态门控），结合 fitnessStore 过滤 L2_dormant 吵闹记忆、
//       温和加权高适应度活跃记忆；严格执行 CRAG 宁缺毋滥（high 静默浮现 / ambiguous 仅返门牌线索 / abstain 闭嘴）。
//   - L2 · 海马体深潜回溯（按需执行，绝不阻塞常规回合）：
//       放宽候选至 Top-30，允许回捞 L2_dormant 冷全忆完整原文，接入 P1 rerankerFn Cross-Encoder 精排与证据溯源，
//       保证全忆库中任何一条历史原话永远找得到。

import { performance } from 'node:perf_hooks';
import { isPrivilegedViewer, resolveViewerOrDefault } from '../security/audience-policy.mjs';
import {
  classifyQueryIntent,
  echoHybridSearch,
  evaluateCragGate,
  CRAG_STATES,
} from './echo-hybrid-search.mjs';
import { compileDeliveryRequirement, missingDeliveryEvidence, REFLEX_EXCERPT_CHARS } from '../memory/echo-evidence-policy.mjs';
import { reviewDelivery, explainDeliveryGap } from '../memory/echo-answer-chain.mjs';
import { getSupersededMap, resolveSupersedeTarget } from './ledger-service.mjs';
import { createMemoryFitnessStore, FITNESS_TIERS } from './echo-fitness.mjs';
import { makePtr } from './ptr.mjs';
import { emptyEchoRecall, isEchoReadLocked, withShortEchoReadTimeout } from './echo-query-worker.mjs';

export const REFLEX_LEVELS = Object.freeze({
  L0: 'L0',
  L1: 'L1',
  L2: 'L2',
});

export const REFLEX_MODES = Object.freeze({
  AUTO: 'auto',
  REFLEX_ONLY: 'reflex-only',
  DEEP: 'deep',
});

export const DEFAULT_REFLEX_CONFIG = Object.freeze({
  l0MaxHits: 8,
  l0Mode: 'boost_only',
  l0BypassThreshold: 0.72,
  l1DefaultLimit: 8,
  l1BudgetMs: 2500,
  l2DefaultLimit: 30,
  l2CandidateLimit: 30,
  l2RerankTopN: 14,
});

// 硬约束/红线关键词（用于从现行《墨》中自动识别需常驻脊髓反射的条目）
const HARD_CONSTRAINT_RE = /(?:红线|铁律|硬约束|底线|绝对禁止|严禁|禁止|绝不|不得|永不|切勿|必须遵守|must\s+not|never\s+mutate|forbidden|prohibited|hard\s+rule)/i;

// L0 分词过滤用的纯虚词/停用词/纯否定词（防止「不要吃拉面」误触发含「不要」的硬约束）
const L0_ZH_STOP_RE = /(?:请问|帮我|查一下|查下|找一下|找下|看看|告诉我|一下|什么|怎么|如何|为什么|哪儿|哪里|哪个|哪些|是否|能不能|可以|已经|就是|还是|或者|以及|因为|所以|如果|但是|而且|并且|关于|针对|不要|不能|不是|禁止|严禁|绝不|不得|避免|别再|别用|不可|无需|不许|红线|铁律|规定|现在|目前|当前|最新|之前|以前|曾经|原来|今天|明天|昨天|[的了吗呢吧啊哦嘛呀么在是有和与被把给对就都也要会])/g;

const L0_EN_STOP = new Set([
  'the', 'a', 'an', 'is', 'are', 'was', 'were', 'be', 'been', 'being',
  'to', 'of', 'in', 'on', 'at', 'for', 'with', 'by', 'from', 'about',
  'as', 'into', 'how', 'what', 'which', 'who', 'when', 'where', 'why',
  'this', 'that', 'these', 'those', 'it', 'its', 'and', 'or', 'if', 'then',
  'not', 'no', 'never', 'must', 'cannot', 'dont', 'do', 'does', 'did',
  'can', 'could', 'should', 'would', 'will', 'may', 'might', 'use', 'used',
]);

function roundMs(ms) {
  return Number(Math.max(0, Number(ms) || 0).toFixed(3));
}

function buildStageTimings(opts, hybrid, { totalMs = 0, cragMs = 0, timedOut = false, workerFallback = false } = {}) {
  const hTimings = hybrid && typeof hybrid.stageTimings === 'object' ? hybrid.stageTimings : null;
  const embedderResolveMs = roundMs(opts?.embedderResolveMs ?? hTimings?.embedderResolveMs ?? 0);
  const ftsMs = roundMs(hTimings?.ftsMs ?? hybrid?.channels?.fts?.ms ?? 0);
  const vectorMs = roundMs(hTimings?.vectorMs ?? hybrid?.channels?.vector?.ms ?? 0);
  const ledgerMs = roundMs(hTimings?.ledgerMs ?? hybrid?.channels?.ledger?.ms ?? 0);
  const resolvedCragMs = roundMs((Number(hTimings?.cragMs) || 0) + (Number(cragMs) || 0));
  const isTimedOut = Boolean(
    timedOut
    || hTimings?.timedOut
    || hybrid?.timedOut
    || hybrid?.abstainReason === 'ECHO_QUERY_TIMEOUT',
  );
  const isWorkerFallback = Boolean(
    workerFallback
    || hTimings?.workerFallback
    || isTimedOut
    || (typeof hybrid?.abstainReason === 'string' && hybrid.abstainReason.startsWith('ECHO_QUERY_')),
  );
  return {
    embedderResolveMs,
    ftsMs,
    vectorMs,
    ledgerMs,
    cragMs: resolvedCragMs,
    totalMs: roundMs(totalMs),
    workerFallback: isWorkerFallback,
    timedOut: isTimedOut,
  };
}

function unwrapDbOptional(dbOrStore) {
  if (!dbOrStore) return null;
  if (typeof dbOrStore.prepare === 'function') return dbOrStore;
  if (dbOrStore.db && typeof dbOrStore.db.prepare === 'function') return dbOrStore.db;
  return null;
}

function tableExists(db, tableName) {
  if (!db) return false;
  try {
    const row = db
      .prepare("SELECT name FROM sqlite_master WHERE type IN ('table', 'view') AND name = ?")
      .get(tableName);
    return Boolean(row && row.name === tableName);
  } catch {
    return false;
  }
}

/**
 * 极速提取 L0 内存倒排索引所需的实质检索特征（零 SQLite、零向量、亚毫秒完成）。
 */
export function extractL0Features(text, explicitSymbols = [], explicitTriggers = []) {
  const raw = String(text == null ? '' : text).trim();
  const lower = raw.toLowerCase();
  const intent = classifyQueryIntent(raw);

  // 1. 精确符号集合（小写归一）
  const symbols = new Set();
  for (const s of intent.exactSymbols || []) {
    const k = String(s || '').trim().toLowerCase();
    if (k.length >= 2) symbols.add(k);
  }
  for (const s of explicitSymbols || []) {
    const k = String(s || '').trim().toLowerCase();
    if (k.length >= 2) symbols.add(k);
  }

  // 2. 显式触发短语集合（小写归一）
  const triggers = new Set();
  for (const t of explicitTriggers || []) {
    const k = String(t || '').trim().toLowerCase();
    if (k.length >= 2) triggers.add(k);
  }

  // 3. 实质 token（英文实词 + 中文去停用词后的重叠 bigram）
  const tokens = new Set();
  for (const m of raw.matchAll(/[A-Za-z0-9_.-]+/g)) {
    const tok = String(m[0] || '').replace(/^[.-]+|[.-]+$/g, '').toLowerCase();
    if (tok.length < 2 || L0_EN_STOP.has(tok)) continue;
    tokens.add(tok);
    // 拆分下划线/连字符内部实词，便于跨写法命中
    if (tok.includes('_') || tok.includes('-')) {
      for (const part of tok.split(/[_-]+/)) {
        if (part.length >= 3 && !L0_EN_STOP.has(part)) tokens.add(part);
      }
    }
  }

  const zhCleaned = raw
    .replace(/[A-Za-z0-9_./:@#\-]+/g, ' ')
    .replace(/[^\p{L}\p{N}\s]+/gu, ' ')
    .replace(L0_ZH_STOP_RE, ' ');

  for (const seg of zhCleaned.split(/\s+/)) {
    const s = seg.trim();
    if (!s) continue;
    const chars = Array.from(s);
    if (chars.length < 2) continue;
    for (let i = 0; i + 1 < chars.length; i += 1) {
      tokens.add(chars[i] + chars[i + 1]);
    }
  }

  return {
    raw,
    lower,
    intent,
    symbols: Array.from(symbols),
    triggers: Array.from(triggers),
    tokens: Array.from(tokens),
  };
}

/**
 * 适配不同形态的 P1 rerankerFn：
 *   - 函数签名 `(query, candidates) => Promise<number[] | object[]>`
 *   - 对象实例 `{ rerank(query, candidates, opts) => Promise<{ items }> }`（如 createOnnxReranker()）
 */
function adaptRerankerFn(rerankerOrFn) {
  if (!rerankerOrFn) return null;
  if (typeof rerankerOrFn === 'function') return rerankerOrFn;
  if (typeof rerankerOrFn === 'object' && typeof rerankerOrFn.rerank === 'function') {
    // Preserve the response envelope so a declined rerank cannot become scores.
    return (query, candidates) => rerankerOrFn.rerank(query, candidates);
  }
  return null;
}

/**
 * 在 fitnessStore 中按候选的多个稳定 ID（id / key / ptr）查找状态，确保跨调用口径一致。
 */
function resolveFitnessForItem(fitnessStore, item) {
  if (!fitnessStore || !item) {
    return {
      matchedId: item ? (item.key || item.ptr || item.id || null) : null,
      record: null,
      dormant: false,
      tier: FITNESS_TIERS.L1,
      fitness: 0.50,
      multiplier: 1.0,
    };
  }

  const candidateIds = [];
  if (item.id) candidateIds.push(String(item.id));
  if (item.key) candidateIds.push(String(item.key));
  if (item.ptr) candidateIds.push(String(item.ptr));

  let matchedId = null;
  let record = null;
  for (const cid of candidateIds) {
    if (fitnessStore.has && fitnessStore.has(cid)) {
      matchedId = cid;
      record = fitnessStore.get(cid);
      break;
    }
  }

  // 若任一别名被标记为 dormant，都按 dormant 处理（防止按 ptr 罚分后按 key 漏过滤）
  let dormant = false;
  for (const cid of candidateIds) {
    if (fitnessStore.isDormant && fitnessStore.isDormant(cid)) {
      dormant = true;
      if (!record && fitnessStore.get) {
        record = fitnessStore.get(cid);
        matchedId = cid;
      }
      break;
    }
  }

  const primaryId = matchedId || candidateIds[0] || null;
  const multiplier = primaryId && fitnessStore.getFitnessMultiplier
    ? fitnessStore.getFitnessMultiplier(primaryId)
    : 1.0;

  return {
    matchedId: primaryId,
    record,
    dormant,
    tier: record ? record.tier : (dormant ? FITNESS_TIERS.L2 : FITNESS_TIERS.L1),
    fitness: record ? record.fitness : 0.50,
    multiplier,
  };
}

/**
 * 从 SQLite 按需补水某条记忆的完整原文与元数据（仅用于刷新 L0 索引或 L2 深潜溯源，绝不在 reflexL0 查询期调用）。
 */
function hydrateMemoryFromDb(db, id, meta = {}) {
  const out = {
    text: meta && meta.text ? String(meta.text) : '',
    ptr: meta && meta.ptr ? String(meta.ptr) : null,
    kind: meta && meta.kind ? String(meta.kind) : 'memory',
    rowId: meta && meta.rowId != null ? Number(meta.rowId) : null,
    session: meta && meta.session ? String(meta.session) : null,
    seq: meta && meta.seq != null ? Number(meta.seq) : null,
    t: meta && meta.t ? String(meta.t) : null,
  };

  if (out.text || !db || !id) return out;
  const s = String(id).trim();

  try {
    // 1. 匹配 mo:<rowId> 或 墨:<rowId>
    const mMo = /^(?:mo:|墨:)(\d+)$/.exec(s);
    if (mMo && tableExists(db, 'mo_ledger')) {
      const row = db.prepare('SELECT row_id, t, type, text, ref, feel FROM mo_ledger WHERE row_id = ?').get(Number(mMo[1]));
      if (row) {
        out.text = String(row.text || '');
        out.ptr = '墨:' + Number(row.row_id);
        out.kind = 'mo_ledger';
        out.rowId = Number(row.row_id);
        out.t = row.t || null;
        return out;
      }
    }

    // 2. 匹配 w:<echoSourceId>:<wordOrd>
    const mWord = /^w:(.+):(\d+)$/.exec(s);
    if (mWord && tableExists(db, 'echo_words')) {
      const row = db.prepare(
        'SELECT w.echo_source_id, w.word_ord, w.session, w.seq, w.t, w.text, s.namespace FROM echo_words w LEFT JOIN echo_index_sources s ON s.echo_source_id = w.echo_source_id WHERE w.echo_source_id = ? AND w.word_ord = ?',
      ).get(mWord[1], Number(mWord[2]));
      if (row) {
        out.text = String(row.text || '');
        out.ptr = makePtr(row.namespace || 'log', row.session, Number(row.seq));
        out.kind = 'echo_word';
        out.session = row.session;
        out.seq = Number(row.seq);
        out.t = row.t || null;
        return out;
      }
    }

    // 3. 匹配 log:<session>#seq=<seq> 或 log:<session>#<seq>（同时支持 v4log:）
    const mPtr = /^(?:log|v4log):([^#]+)#(?:seq=)?(\d+)$/.exec(s);
    if (mPtr && tableExists(db, 'echo_words')) {
      const row = db.prepare(
        'SELECT echo_source_id, word_ord, session, seq, t, text FROM echo_words WHERE session = ? AND seq = ? LIMIT 1',
      ).get(mPtr[1], Number(mPtr[2]));
      if (row) {
        out.text = String(row.text || '');
        out.ptr = s;
        out.kind = 'echo_word';
        out.session = row.session;
        out.seq = Number(row.seq);
        out.t = row.t || null;
        return out;
      }
    }
  } catch {
    // 补水失败不抛出，保留现有元数据
  }
  return out;
}

/**
 * 为 L2 深潜结果批量水合完整原文（避免 280 字 snippet 截断），确保全忆库原话 100% 完整溯源。
 */
export function hydrateFullTextsForL2(db, items) {
  if (!db || !Array.isArray(items) || items.length === 0) return items;
  const hasWords = tableExists(db, 'echo_words');
  const hasLedger = tableExists(db, 'mo_ledger');
  const hasSummaries = tableExists(db, 'echo_summaries');

  const wordStmt = hasWords
    ? db.prepare('SELECT text, role, ws FROM echo_words WHERE echo_source_id = ? AND word_ord = ?')
    : null;
  const ledgerStmt = hasLedger
    ? db.prepare('SELECT text, feel, ref, by FROM mo_ledger WHERE row_id = ?')
    : null;
  const sumStmt = hasSummaries
    ? db.prepare('SELECT summary FROM echo_summaries WHERE echo_source_id = ? AND cmp_id = ?')
    : null;

  return items.map((item) => {
    let fullText = item.text || item.snippet || '';
    let extraMeta = {};
    try {
      if (item.kind === 'echo_word' && wordStmt && item.echoSourceId && item.wordOrd != null) {
        const r = wordStmt.get(item.echoSourceId, Number(item.wordOrd));
        if (r && r.text) {
          fullText = String(r.text);
          extraMeta = { role: r.role || null, ws: r.ws || null };
        }
      } else if (item.kind === 'mo_ledger' && ledgerStmt && item.rowId != null) {
        const r = ledgerStmt.get(Number(item.rowId));
        if (r && r.text) {
          fullText = String(r.text);
          extraMeta = { feel: r.feel || null, by: r.by || null };
        }
      } else if (item.kind === 'echo_summary' && sumStmt && item.echoSourceId && item.ptr && item.ptr.startsWith('idx:')) {
        const cmpId = item.ptr.slice(4);
        const r = sumStmt.get(item.echoSourceId, cmpId);
        if (r && r.summary) fullText = String(r.summary);
      }
    } catch {
      // 单条水合异常不影响整批返回
    }
    return {
      ...item,
      text: fullText,
      ...extraMeta,
    };
  });
}

function buildPointerHintItem(item, verificationHint) {
  return {
    key: item.key,
    echoSourceId: item.echoSourceId ?? item.sourceId ?? null,
    ptr: item.ptr,
    kind: item.kind,
    surface: item.surface,
    score: item.score,
    t: item.t || null,
    session: item.session || null,
    seq: item.seq ?? null,
    rowId: item.rowId ?? null,
    ledgerType: item.ledgerType || null,
    superseded: Boolean(item.superseded),
    supersededBy: item.supersededBy ?? null,
    validUntil: item.validUntil ?? null,
    l0Boost: item.l0Boost,
    hintOnly: true,
    verificationHint: verificationHint || null,
  };
}

/**
 * 创建三级神经反射弧记忆唤起引擎（L0 / L1 / L2）。
 *
 * @param {object} [options]
 * @param {object|null} [options.db] SQLite db 句柄或 MetaStore 实例
 * @param {object|null} [options.fitnessStore] 微观适应度引擎实例（未传时自动创建纯内存实例）
 * @param {Function|object|null} [options.rerankerFn] P1 Cross-Encoder 精排函数或 createOnnxReranker() 实例
 * @param {Array<object>} [options.extraRules] 额外注入 L0 的硬约束/精确符号规则
 * @param {number} [options.l0MaxHits=8]
 * @param {'boost_only'|'bypass'} [options.l0Mode='boost_only']
 * @param {number} [options.l0BypassThreshold=0.72]
 * @param {number} [options.l1DefaultLimit=8]
 * @param {number} [options.l2DefaultLimit=30]
 * @param {number} [options.l2CandidateLimit=30]
 * @param {number} [options.l2RerankTopN=30]
 * @param {boolean} [options.autoSyncFitness=true]
 * @param {object} [options.defaultSearchOptions] 透传给 echoHybridSearch 的默认参数（如 vectorSearchFn / embedder / viewer）
 */
export function createReflexArcEngine(options = {}) {
  let activeDb = unwrapDbOptional(options.db || options.store || options.dbOrStore);
  const fitnessStore = options.fitnessStore || createMemoryFitnessStore({ inMemory: true });
  const defaultRerankerFn = adaptRerankerFn(options.rerankerFn || options.reranker || null);
  const defaultSearchOptions = options.defaultSearchOptions && typeof options.defaultSearchOptions === 'object'
    ? { ...options.defaultSearchOptions }
    : {};

  const cfg = {
    l0MaxHits: Math.max(1, Math.trunc(Number(options.l0MaxHits ?? DEFAULT_REFLEX_CONFIG.l0MaxHits))),
    l0Mode: options.l0Mode === 'bypass' ? 'bypass' : DEFAULT_REFLEX_CONFIG.l0Mode,
    l0BypassThreshold: Number.isFinite(Number(options.l0BypassThreshold))
      ? Number(options.l0BypassThreshold)
      : DEFAULT_REFLEX_CONFIG.l0BypassThreshold,
    l1DefaultLimit: Math.max(1, Math.trunc(Number(options.l1DefaultLimit ?? DEFAULT_REFLEX_CONFIG.l1DefaultLimit))),
    l1BudgetMs: Number.isFinite(Number(options.l1BudgetMs)) && Number(options.l1BudgetMs) > 0
      ? Math.trunc(Number(options.l1BudgetMs))
      : DEFAULT_REFLEX_CONFIG.l1BudgetMs,
    l2DefaultLimit: Math.max(1, Math.trunc(Number(options.l2DefaultLimit ?? DEFAULT_REFLEX_CONFIG.l2DefaultLimit))),
    l2CandidateLimit: Math.max(30, Math.trunc(Number(options.l2CandidateLimit ?? DEFAULT_REFLEX_CONFIG.l2CandidateLimit))),
    l2RerankTopN: Math.max(1, Math.trunc(Number(options.l2RerankTopN ?? DEFAULT_REFLEX_CONFIG.l2RerankTopN))),
  };

  let savedExtraRules = Array.isArray(options.extraRules) ? options.extraRules.slice() : [];

  // ── L0 常驻内存倒排索引（查询期零 DB、零向量、零大模型） ──────────────────────
  let l0Index = {
    /** @type {Map<string, object>} */
    entriesById: new Map(),
    /** @type {Map<string, Set<string>>} */
    symbolIndex: new Map(),
    /** @type {Map<string, Set<string>>} */
    triggerIndex: new Map(),
    /** @type {Map<string, Set<string>>} */
    tokenIndex: new Map(),
    /** @type {Array<{ id: string, phrase: string }>} */
    explicitPhrases: [],
    lastRefreshedAt: 0,
    counts: {
      total: 0,
      hardConstraints: 0,
      exactSymbols: 0,
      supersededWarnings: 0,
      fitnessPromoted: 0,
    },
  };

  function indexAddMapSet(map, key, id) {
    let set = map.get(key);
    if (!set) {
      set = new Set();
      map.set(key, set);
    }
    set.add(id);
  }

  function indexRemoveMapSet(map, key, id) {
    const set = map.get(key);
    if (!set) return;
    set.delete(id);
    if (set.size === 0) map.delete(key);
  }

  const countCategory = {
    hard_constraint: 'hardConstraints',
    exact_symbol: 'exactSymbols',
    superseded_warning: 'supersededWarnings',
    fitness_promoted: 'fitnessPromoted',
  };

  function updateL0Counts(entry, delta) {
    l0Index.counts.total += delta;
    const key = countCategory[entry.category];
    if (Object.hasOwn(l0Index.counts, key)) l0Index.counts[key] += delta;
  }

  function removeL0Entry(entryId) {
    const existing = l0Index.entriesById.get(entryId);
    if (!existing) return false;
    for (const sym of existing.symbols) indexRemoveMapSet(l0Index.symbolIndex, sym, entryId);
    for (const trg of existing.triggers) indexRemoveMapSet(l0Index.triggerIndex, trg, entryId);
    for (const tok of existing.tokens) indexRemoveMapSet(l0Index.tokenIndex, tok, entryId);
    if (existing.triggers.length > 0) {
      l0Index.explicitPhrases = l0Index.explicitPhrases.filter((p) => p.id !== entryId);
    }
    l0Index.entriesById.delete(entryId);
    updateL0Counts(existing, -1);
    return true;
  }

  function addL0Entry(rawEntry) {
    if (!rawEntry || !rawEntry.id) return;
    const entryId = String(rawEntry.id);
    if (l0Index.entriesById.has(entryId)) {
      removeL0Entry(entryId);
    }

    const features = extractL0Features(
      rawEntry.text || '',
      rawEntry.symbols || [],
      rawEntry.triggers || [],
    );

    const entry = {
      id: entryId,
      fitnessId: rawEntry.fitnessId || entryId,
      ptr: rawEntry.ptr || null,
      kind: rawEntry.kind || 'hard_constraint',
      category: rawEntry.category || 'hard_constraint', // 'hard_constraint' | 'exact_symbol' | 'superseded_warning' | 'fitness_promoted'
      priority: Number.isFinite(Number(rawEntry.priority)) ? Number(rawEntry.priority) : 1.0,
      text: String(rawEntry.text || ''),
      textLower: features.lower,
      symbols: features.symbols,
      symbolSet: new Set(features.symbols),
      triggers: features.triggers,
      tokens: features.tokens,
      tokenSet: new Set(features.tokens),
      rowId: rawEntry.rowId ?? null,
      ledgerType: rawEntry.ledgerType || null,
      t: rawEntry.t || null,
      superseded: Boolean(rawEntry.superseded),
      supersedeInfo: rawEntry.supersedeInfo || null,
      pinnedHardRule: Boolean(rawEntry.pinnedHardRule || rawEntry.category === 'hard_constraint'),
      fitness: rawEntry.fitness ?? null,
      wins: rawEntry.wins ?? null,
    };

    l0Index.entriesById.set(entryId, entry);
    updateL0Counts(entry, 1);
    for (const sym of entry.symbols) indexAddMapSet(l0Index.symbolIndex, sym, entryId);
    for (const trg of entry.triggers) {
      indexAddMapSet(l0Index.triggerIndex, trg, entryId);
      l0Index.explicitPhrases.push({ id: entryId, phrase: trg });
    }
    for (const tok of entry.tokens) indexAddMapSet(l0Index.tokenIndex, tok, entryId);
  }

  function upsertFitnessPromotedEntry(rec) {
    // v3.2.0 L0 收窄：仅收录人工显式置顶的 pinnedHardRule（不再把自动反馈刷高的普通记忆塞入 L0）
    if (!rec || rec.tier !== FITNESS_TIERS.L0 || rec.superseded || !rec.pinnedHardRule) return;
    const entryId = 'fit:' + rec.id;
    const meta = rec.meta || {};
    const hydrated = activeDb && !meta.text
      ? withShortEchoReadTimeout(activeDb, () => hydrateMemoryFromDb(activeDb, rec.id, meta))
      : hydrateMemoryFromDb(null, rec.id, meta);
    const text = hydrated.text || (rec.meta && rec.meta.snippet) || '';
    const extraSymbols = Array.isArray(rec.meta && rec.meta.symbols) ? rec.meta.symbols : [];
    const extraTriggers = Array.isArray(rec.meta && rec.meta.triggers) ? rec.meta.triggers : [];
    if (!text && extraSymbols.length === 0 && extraTriggers.length === 0) return;

    addL0Entry({
      id: entryId,
      fitnessId: rec.id,
      ptr: hydrated.ptr || (rec.meta && rec.meta.ptr) || null,
      kind: hydrated.kind || 'hard_constraint',
      category: 'hard_constraint',
      priority: 1.15,
      text,
      symbols: extraSymbols,
      triggers: extraTriggers,
      rowId: hydrated.rowId,
      t: hydrated.t,
      fitness: rec.fitness,
      wins: rec.wins,
      pinnedHardRule: true,
    });
  }

  /**
   * 刷新/构建 L0 脊髓反射内存倒排索引：
   *   1. 从 mo_ledger 装载现行硬约束/红线与精确符号条目；
   *   2. 从 mo_ledger + mo_ledger_supersede 装载废止旧事实告警热缓存（含最终替代结论）；
   *   3. 装载外部注入的 extraRules；
   *   4. 装载 fitnessStore 中所有晋升的 L0_reflex 金牌记忆。
   */
  function refreshL0Index(dbOverride = undefined, extraRulesOverride = undefined, refreshOpts = {}) {
    const t0 = performance.now();
    const prevDb = activeDb;
    const retainDb = refreshOpts && refreshOpts.retainDb === false ? false : true;
    if (dbOverride !== undefined) {
      activeDb = unwrapDbOptional(dbOverride);
    }
    if (Array.isArray(extraRulesOverride)) {
      savedExtraRules = extraRulesOverride.slice();
    }

    let ledgerRows = [];
    let supersededMap = new Map();
    if (activeDb && !refreshOpts.ledgerIndex) {
      try {
        withShortEchoReadTimeout(activeDb, () => {
          // Probe explicitly, since tableExists intentionally absorbs SQLite errors.
          activeDb.prepare('SELECT name FROM sqlite_schema LIMIT 1').get();
          if (!tableExists(activeDb, 'mo_ledger')) return;
          supersededMap = getSupersededMap(activeDb);
          const promises = activeDb.prepare("SELECT row_id, t, type, text FROM mo_ledger WHERE type='promise' ORDER BY row_id").all();
          const selected = new Map(promises.map((row) => [Number(row.row_id), row]));
          const byId = activeDb.prepare('SELECT row_id, t, type, text FROM mo_ledger WHERE row_id=?');
          for (const oldId of supersededMap.keys()) {
            for (const id of [oldId, resolveSupersedeTarget(supersededMap, oldId)]) {
              if (id == null || selected.has(id)) continue;
              const row = byId.get(id);
              if (row) selected.set(id, row);
            }
          }
          ledgerRows = [...selected.values()].sort((a, b) => a.row_id - b.row_id);
        });
      } catch (err) {
        if (!retainDb) activeDb = prevDb;
        if (!isEchoReadLocked(err)) throw err;
        emptyEchoRecall('ECHO_QUERY_BUSY');
        return { ok: false, ms: roundMs(performance.now() - t0), counts: { ...l0Index.counts } };
      }
    }

    if (refreshOpts.ledgerIndex) l0Index = refreshOpts.ledgerIndex;
    else {
      l0Index.entriesById.clear();
      l0Index.symbolIndex.clear();
      l0Index.triggerIndex.clear();
      l0Index.tokenIndex.clear();
      l0Index.explicitPhrases = [];
      l0Index.counts = { total: 0, hardConstraints: 0, exactSymbols: 0, supersededWarnings: 0, fitnessPromoted: 0 };
    }

    // 1 & 2. 从 SQLite《墨》装载硬约束 + 精确符号 + 废止旧事实告警热缓存
    if (ledgerRows.length) {
      const rows = ledgerRows;
      const rowById = new Map();
      for (const r of rows) rowById.set(Number(r.row_id), r);

      for (const row of rows) {
        const rowId = Number(row.row_id);
        const text = String(row.text || '').trim();
        if (!text) continue;
        const ptr = '墨:' + rowId;
        const supRec = supersededMap.get(rowId) || null;

        if (supRec) {
          // 已废止旧事实：写入废止告警热缓存，并关联最终生效新结论
          const finalNewId = resolveSupersedeTarget(supersededMap, rowId);
          const newRow = finalNewId ? rowById.get(finalNewId) : null;
          addL0Entry({
            id: 'superseded:mo:' + rowId,
            fitnessId: 'mo:' + rowId,
            ptr,
            kind: 'superseded_warning',
            category: 'superseded_warning',
            priority: 1.20,
            text,
            rowId,
            ledgerType: row.type,
            t: row.t || null,
            superseded: true,
            supersedeInfo: {
              oldRowId: rowId,
              oldPtr: ptr,
              oldText: text,
              newRowId: newRow ? Number(newRow.row_id) : null,
              newPtr: newRow ? ('墨:' + Number(newRow.row_id)) : null,
              newText: newRow ? String(newRow.text || '') : null,
              newT: newRow ? (newRow.t || null) : null,
              validUntil: supRec.validUntil || null,
              reason: supRec.reason || '',
            },
          });
          continue;
        }

        // v3.2.0 L0 收窄：mo_ledger 仅收录 type === 'promise' 的人签硬红线（不再把普通 fact/lead 全量灌进 L0 导致误短路）
        if (row.type === 'promise') {
          const intent = classifyQueryIntent(text);
          addL0Entry({
            id: 'mo:' + rowId,
            fitnessId: 'mo:' + rowId,
            ptr,
            kind: 'mo_ledger',
            category: 'hard_constraint',
            priority: 1.15,
            text,
            symbols: intent.exactSymbols,
            rowId,
            ledgerType: row.type,
            t: row.t || null,
            pinnedHardRule: true,
          });
        }
      }
    }

    // 3. 装载外部显式注入的硬规则
    for (let i = 0; i < savedExtraRules.length; i += 1) {
      const rule = savedExtraRules[i];
      if (!rule || typeof rule !== 'object') continue;
      const rid = String(rule.id || ('rule:' + i));
      const isHard = rule.hardConstraint === true || rule.pinnedHardRule === true || rule.category === 'hard_constraint' || HARD_CONSTRAINT_RE.test(String(rule.text || ''));
      const category = rule.category || (isHard ? 'hard_constraint' : 'exact_symbol');
      addL0Entry({
        id: rid,
        fitnessId: rule.fitnessId || rid,
        ptr: rule.ptr || rid,
        kind: rule.kind || 'reflex_rule',
        category,
        priority: Number.isFinite(Number(rule.priority)) ? Number(rule.priority) : (isHard ? 1.18 : 1.02),
        text: String(rule.text || ''),
        symbols: Array.isArray(rule.symbols) ? rule.symbols : [],
        triggers: Array.isArray(rule.triggers) ? rule.triggers : [],
        t: rule.t || null,
        pinnedHardRule: Boolean(isHard || rule.pinnedHardRule === true),
      });
    }

    // 4. 仅装载 fitnessStore 中人工显式置顶的 pinnedHardRule L0 条目
    if (fitnessStore && typeof fitnessStore.listL0Promoted === 'function') {
      const promoted = fitnessStore.listL0Promoted();
      for (const rec of promoted) {
        if (rec && rec.pinnedHardRule) upsertFitnessPromotedEntry(rec);
      }
    }

    l0Index.lastRefreshedAt = Date.now();
    if (!retainDb) {
      activeDb = prevDb;
    }

    return {
      ok: true,
      ms: roundMs(performance.now() - t0),
      counts: { ...l0Index.counts },
    };
  }

  // 订阅 fitnessStore 实时演化：晋升瞬间进 L0，降级/沉降瞬间移出 L0！
  let unsubscribeFitness = null;
  if (options.autoSyncFitness !== false && fitnessStore && typeof fitnessStore.onChange === 'function') {
    unsubscribeFitness = fitnessStore.onChange((evt) => {
      if (!evt || !evt.id) return;
      const fitKey = 'fit:' + evt.id;
      if (evt.tier === FITNESS_TIERS.L0 && evt.record && !evt.record.superseded) {
        upsertFitnessPromotedEntry(evt.record);
      } else {
        removeL0Entry(fitKey);
        // 若非硬约束的 mo: 规则在 fitnessStore 被沉降，同步移出 L0
        const directEntry = l0Index.entriesById.get(evt.id);
        if (directEntry && directEntry.category !== 'hard_constraint' && directEntry.category !== 'superseded_warning') {
          if (evt.tier === FITNESS_TIERS.L2) removeL0Entry(evt.id);
        }
      }
    });
  }

  // 初始化时构建一次 L0 内存倒排索引
  refreshL0Index(activeDb, savedExtraRules, { ledgerIndex: options.ledgerIndex });

  /**
   * L0 · 脊髓反射弧（目标 < 5ms，实测通常 < 0.5ms；纯内存倒排索引，零 DB、零向量、零 LLM）。
   */
  function reflexL0(query, opts = {}) {
    const t0 = performance.now();
    const rawQuery = String(query == null ? '' : query).trim();
    if (!rawQuery || (opts.viewer !== undefined && !isPrivilegedViewer(resolveViewerOrDefault(opts.viewer)))) {
      return {
        ok: true,
        level: REFLEX_LEVELS.L0,
        latencyMs: roundMs(performance.now() - t0),
        hits: [],
        supersededWarning: null,
        bypassedSlowPath: false,
        stats: { indexSize: l0Index.entriesById.size, candidatesChecked: 0 },
      };
    }

    const qFeat = extractL0Features(rawQuery);
    const candidateIds = new Set();

    // 1. O(1) 精确符号倒排查表
    for (const sym of qFeat.symbols) {
      const ids = l0Index.symbolIndex.get(sym);
      if (ids) {
        for (const id of ids) candidateIds.add(id);
      }
    }

    // 2. 显式触发短语子串核对（极小集合）
    for (const item of l0Index.explicitPhrases) {
      if (qFeat.lower.includes(item.phrase)) {
        candidateIds.add(item.id);
      }
    }

    // 3. 实质 token 倒排查表（英文实词 + 中文去停用词 bigram）
    for (const tok of qFeat.tokens) {
      const ids = l0Index.tokenIndex.get(tok);
      if (ids) {
        for (const id of ids) candidateIds.add(id);
      }
    }

    const qTokenCount = qFeat.tokens.length;
    const rawHits = [];
    const warnings = [];
    const seenWarningOldIds = new Set();

    for (const cid of candidateIds) {
      const entry = l0Index.entriesById.get(cid);
      if (!entry) continue;

      // 双重保险：已沉降进 L2_dormant 的非硬约束、非废止告警条目绝不从 L0 跳出
      if (entry.category === 'fitness_promoted') {
        if (fitnessStore && (!fitnessStore.isL0(entry.fitnessId) || fitnessStore.isDormant(entry.fitnessId))) {
          continue;
        }
      } else if (entry.category === 'exact_symbol') {
        if (fitnessStore && (fitnessStore.isDormant(entry.fitnessId) || (entry.ptr && fitnessStore.isDormant(entry.ptr)))) {
          continue;
        }
      }

      // 精确符号命中
      const matchedSymbols = [];
      for (const sym of qFeat.symbols) {
        if (entry.symbolSet.has(sym) || entry.textLower.includes(sym)) {
          matchedSymbols.push(sym);
        }
      }

      // 显式触发短语命中
      const matchedTriggers = [];
      for (const trg of entry.triggers) {
        if (qFeat.lower.includes(trg)) matchedTriggers.push(trg);
      }

      // 实质 token 覆盖率（v3.2.0 删除泛 entryCov 反客为主匹配，严格仅看查询侧覆盖率 queryCov）
      let matchedTokenCount = 0;
      for (const tok of qFeat.tokens) {
        if (entry.tokenSet.has(tok)) matchedTokenCount += 1;
      }
      const queryCov = qTokenCount > 0 ? matchedTokenCount / qTokenCount : 0;
      const directSubstring = qFeat.lower.length >= 4 && entry.textLower.includes(qFeat.lower);

      const hasSymbolHit = matchedSymbols.length > 0;
      const hasTriggerHit = matchedTriggers.length > 0;
      const strongLexicalHit = directSubstring
        || (matchedTokenCount >= 2 && queryCov >= 0.55);

      if (!hasSymbolHit && !hasTriggerHit && !strongLexicalHit) {
        continue;
      }

      // 计算确定性分数 [0, 1.3]
      let score = 0;
      const matchReasons = [];
      if (hasSymbolHit) {
        score = Math.max(score, 0.90 + 0.08 * Math.min(1, matchedSymbols.length / Math.max(1, qFeat.symbols.length)));
        matchReasons.push('exact_symbol');
      }
      if (hasTriggerHit) {
        score = Math.max(score, 0.94);
        matchReasons.push('trigger_phrase');
      }
      if (directSubstring) {
        score = Math.max(score, 0.90);
        matchReasons.push('direct_substring');
      } else if (strongLexicalHit) {
        const lexScore = 0.58 + 0.30 * queryCov;
        score = Math.max(score, lexScore);
        matchReasons.push('lexical_overlap');
      }
      if (entry.category === 'hard_constraint') matchReasons.push('hard_constraint');
      if (entry.category === 'superseded_warning') matchReasons.push('superseded_fact');
      if (entry.pinnedHardRule) matchReasons.push('pinned_hard_rule');

      const weightedScore = Number(Math.min(1.5, score * entry.priority).toFixed(4));

      if (entry.category === 'superseded_warning' && entry.supersedeInfo) {
        const info = entry.supersedeInfo;
        if (!seenWarningOldIds.has(info.oldRowId)) {
          seenWarningOldIds.add(info.oldRowId);
          warnings.push({
            oldRowId: info.oldRowId,
            oldPtr: info.oldPtr,
            oldText: info.oldText,
            newRowId: info.newRowId,
            newPtr: info.newPtr,
            newText: info.newText,
            validUntil: info.validUntil,
            reason: info.reason,
            matchedSymbols,
            score: weightedScore,
          });
        }

        // 把废止旧事实告警项加入 hits，并同时把最新替代结论顶上来
        rawHits.push({
          id: entry.id,
          key: 'mo:' + info.oldRowId,
          ptr: info.oldPtr,
          kind: 'superseded_warning',
          category: 'superseded_warning',
          authority: 'ledger_superseded',
          superseded: true,
          supersededBy: info.newRowId,
          validUntil: info.validUntil,
          supersedeReason: info.reason,
          text: info.oldText,
          snippet: info.oldText.length > 280 ? info.oldText.slice(0, 280) + '…' : info.oldText,
          replacement: info.newRowId
            ? { rowId: info.newRowId, ptr: info.newPtr, text: info.newText }
            : null,
          score: weightedScore,
          matchReasons,
          matchedSymbols,
          matchedTriggers,
          lexicalCoverage: Number(queryCov.toFixed(4)),
        });

        if (info.newRowId && info.newText) {
          rawHits.push({
            id: 'supersede-replacement:mo:' + info.newRowId,
            key: 'mo:' + info.newRowId,
            rowId: info.newRowId,
            ptr: info.newPtr,
            kind: 'mo_ledger',
            category: 'supersede_replacement',
            authority: 'ledger_active',
            superseded: false,
            supersededBy: null,
            promotedFromSupersede: info.oldRowId,
            text: info.newText,
            snippet: info.newText.length > 280 ? info.newText.slice(0, 280) + '…' : info.newText,
            t: info.newT || null,
            score: Number((weightedScore + 0.05).toFixed(4)),
            matchReasons: ['supersede_replacement', ...matchReasons],
            matchedSymbols,
            matchedTriggers,
            lexicalCoverage: Number(queryCov.toFixed(4)),
          });
        }
        continue;
      }

      rawHits.push({
        id: entry.fitnessId || entry.id,
        key: entry.fitnessId || entry.id,
        ptr: entry.ptr,
        kind: entry.kind,
        category: entry.category,
        authority: entry.category === 'hard_constraint'
          ? 'l0_hard_constraint'
          : (entry.category === 'fitness_promoted' ? 'l0_fitness_promoted' : 'l0_exact_symbol'),
        superseded: false,
        supersededBy: null,
        rowId: entry.rowId,
        ledgerType: entry.ledgerType,
        t: entry.t,
        text: entry.text,
        snippet: entry.text.length > 280 ? entry.text.slice(0, 280) + '…' : entry.text,
        score: weightedScore,
        pinnedHardRule: Boolean(entry.pinnedHardRule),
        fitness: entry.fitness,
        wins: entry.wins,
        matchReasons,
        matchedSymbols,
        matchedTriggers,
        lexicalCoverage: Number(queryCov.toFixed(4)),
      });
    }

    // 去重（保留同一 key 最高分）并排序
    const dedup = new Map();
    for (const h of rawHits) {
      const dk = h.category === 'superseded_warning' ? ('warn:' + h.key) : (h.key || h.id);
      const prev = dedup.get(dk);
      if (!prev || h.score > prev.score) dedup.set(dk, h);
    }

    const hits = Array.from(dedup.values()).sort((a, b) => {
      if (b.score !== a.score) return b.score - a.score;
      if (a.superseded !== b.superseded) return a.superseded ? 1 : -1;
      return String(a.id).localeCompare(String(b.id));
    }).slice(0, Number(opts.limit) > 0 ? Math.trunc(Number(opts.limit)) : cfg.l0MaxHits);

    let supersededWarning = null;
    if (warnings.length > 0) {
      warnings.sort((a, b) => b.score - a.score);
      const primary = warnings[0];
      const replacementPart = primary.newPtr
        ? `请切勿沿用旧结论，现行有效结论为 ${primary.newPtr}：${primary.newText}`
        : '该旧结论已被标记作废，请切勿沿用。';
      const reasonPart = primary.reason ? `（废止原因：${primary.reason}）` : '';
      supersededWarning = {
        triggered: true,
        count: warnings.length,
        message: `⚠️ 命中已废止旧事实 ${primary.oldPtr}${reasonPart}，${replacementPart}`,
        items: warnings,
      };
    }

    const exactHardRule = hits.some(h => h.category === 'hard_constraint' && h.pinnedHardRule
      && h.text.trim().toLowerCase() === rawQuery.toLowerCase());
    const threshold = opts.l0BypassThreshold ?? cfg.l0BypassThreshold;
    const legacyBypass = (opts.l0Mode ?? cfg.l0Mode) === 'bypass' && hits[0]?.score >= threshold;
    const bypassedSlowPath = opts.allowBypass !== false && (exactHardRule || legacyBypass);

    return {
      ok: true,
      level: REFLEX_LEVELS.L0,
      latencyMs: roundMs(performance.now() - t0),
      hits,
      advisories: bypassedSlowPath ? [] : hits,
      supersededWarning,
      bypassedSlowPath,
      stats: {
        indexSize: l0Index.entriesById.size,
        candidatesChecked: candidateIds.size,
      },
    };
  }

  /**
   * L1 · 类 DejaVu 杏仁核直觉反射（目标 10–35ms）：
   *   - 调 echoHybridSearch（三路动态 RRF + CRAG 三态门控，零 Cross-Encoder 阻塞）
   *   - 过滤已沉降到 L2_dormant 的吵闹记忆
   *   - 对高适应度活跃条目温和加权
   *   - 严格执行 CRAG：high 静默浮现 / ambiguous 仅返门牌线索 / abstain 彻底闭嘴
   */
  async function reflexL1(query, opts = {}) {
    const t0 = performance.now();
    const rawQuery = String(query == null ? '' : query).trim();
    const limit = Math.max(1, Math.min(50, Math.trunc(Number(opts.limit || cfg.l1DefaultLimit))));
    const dbHandle = unwrapDbOptional(opts.db || opts.store || opts.dbOrStore) || activeDb;
    const budgetMs = Number.isFinite(Number(opts.budgetMs)) && Number(opts.budgetMs) > 0
      ? Math.trunc(Number(opts.budgetMs))
      : cfg.l1BudgetMs;

    if (!rawQuery || !dbHandle) {
      const latencyMs = roundMs(performance.now() - t0);
      return {
        ok: true,
        level: REFLEX_LEVELS.L1,
        latencyMs,
        verdict: 'abstain',
        action: 'silent',
        abstained: true,
        abstainReason: !rawQuery ? '空查询已静默' : '未连接全忆数据库',
        timedOut: false,
        confidence: 0,
        items: [],
        hints: [],
        filteredDormantCount: 0,
        supersededWarning: null,
        stageTimings: buildStageTimings(opts, null, { totalMs: latencyMs, timedOut: false, workerFallback: false }),
      };
    }

    const fetchLimit = Math.max(20, Math.min(50, limit * 3));
    const raceController = new AbortController();
    const forwardAbort = () => raceController.abort(opts.signal?.reason);
    if (opts.signal) {
      if (opts.signal.aborted) raceController.abort(opts.signal.reason);
      else opts.signal.addEventListener('abort', forwardAbort, { once: true });
    }

    const stageTimingsRef = { ftsMs: 0, vectorMs: 0, ledgerMs: 0, cragMs: 0 };
    const hybridOpts = {
      ...defaultSearchOptions,
      ...opts,
      limit: fetchLimit,
      continuationLimit: limit,
      budgetMs,
      timeoutMs: budgetMs,
      signal: raceController.signal,
      rerankerFn: undefined, // L1 绝不运行重型 Cross-Encoder，保持硬预算截止
      returnAbstainedCandidates: false,
      includeCragEvidence: true,
      offload: true,
      stageTimingsRef,
      onStageTimings: (timings) => {
        if (timings && typeof timings === 'object') Object.assign(stageTimingsRef, timings);
      },
    };

    let l1TimedOut = false;
    let raceTimer = null;
    const hybridPromise = Promise.resolve().then(() => echoHybridSearch(dbHandle, rawQuery, hybridOpts));
    const guardedHybrid = hybridPromise.catch((err) => {
      if (l1TimedOut) return { __l1TimedOut: true };
      throw err;
    });
    const timeoutPromise = new Promise((resolve) => {
      raceTimer = setTimeout(() => {
        l1TimedOut = true;
        try {
          raceController.abort(Object.assign(new Error('L1 reflex budget exceeded'), { code: 'ECHO_L1_TIMEOUT' }));
        } catch {}
        resolve({ __l1TimedOut: true });
      }, budgetMs);
    });

    let hybrid;
    try {
      hybrid = await Promise.race([guardedHybrid, timeoutPromise]);
    } finally {
      if (raceTimer) clearTimeout(raceTimer);
      opts.signal?.removeEventListener('abort', forwardAbort);
    }

    if (l1TimedOut || hybrid?.__l1TimedOut === true || hybrid?.abstainReason === 'ECHO_QUERY_TIMEOUT') {
      const latencyMs = roundMs(performance.now() - t0);
      const partialHybrid = hybrid?.__l1TimedOut ? null : hybrid;
      const mergedPartial = {
        ...(partialHybrid || {}),
        stageTimings: {
          ...(partialHybrid?.stageTimings || {}),
          ftsMs: Math.max(Number(partialHybrid?.stageTimings?.ftsMs || 0), Number(stageTimingsRef.ftsMs || 0)),
          vectorMs: Math.max(Number(partialHybrid?.stageTimings?.vectorMs || 0), Number(stageTimingsRef.vectorMs || 0)),
          ledgerMs: Math.max(Number(partialHybrid?.stageTimings?.ledgerMs || 0), Number(stageTimingsRef.ledgerMs || 0)),
          cragMs: Math.max(Number(partialHybrid?.stageTimings?.cragMs || 0), Number(stageTimingsRef.cragMs || 0)),
        },
      };
      const stageTimings = buildStageTimings(opts, mergedPartial, {
        totalMs: latencyMs,
        timedOut: true,
        workerFallback: true,
      });
      return {
        ok: true,
        level: REFLEX_LEVELS.L1,
        latencyMs,
        verdict: 'abstain',
        action: 'silent',
        abstained: true,
        abstainReason: 'ECHO_L1_TIMEOUT',
        timedOut: true,
        confidence: 0,
        items: [],
        hints: [],
        filteredDormantCount: 0,
        supersededWarning: null,
        l0Hits: Array.isArray(opts.l0Hits) ? opts.l0Hits : [],
        stageTimings,
        hybridMeta: null,
      };
    }

    const diagnostics = { crag: hybrid.crag, l0BoostApplied: Boolean(hybrid.l0BoostApplied),
      l0Hits: hybrid.l0Hits, cragContext: hybrid.cragContext };
    const liveWarning = hybrid.supersededWarning ?? null;
    const evidence = new Map(hybrid.cragEvidence?.map(c => [c.key, c]));

    // 若底层 CRAG 已判定弃权，立刻彻底闭嘴
    if (hybrid.abstained || !Array.isArray(hybrid.results) || hybrid.results.length === 0) {
      const latencyMs = roundMs(performance.now() - t0);
      const stageTimings = buildStageTimings(opts, hybrid, { totalMs: latencyMs });
      return {
        ok: true,
        level: REFLEX_LEVELS.L1,
        latencyMs,
        verdict: 'abstain',
        action: 'silent',
        abstained: true,
        abstainReason: hybrid.abstainReason || 'CRAG 门控判定弃权，静默不打扰',
        timedOut: stageTimings.timedOut,
        confidence: hybrid.confidence || 0,
        items: [],
        hints: [],
        filteredDormantCount: 0,
        supersededWarning: liveWarning,
        stageTimings,
        ...diagnostics,
        hybridMeta: {
          intent: hybrid.intent,
          channels: hybrid.channels,
          counts: hybrid.counts,
        },
      };
    }

    // 过滤已沉降进 L2_dormant 的吵闹记忆 + 温和适应度加权
    let filteredDormantCount = 0;
    const kept = [];
    for (const item of hybrid.results) {
      const fit = resolveFitnessForItem(fitnessStore, item);
      if (fit.dormant) {
        filteredDormantCount += 1;
        continue;
      }
      const adjustedScore = Number((Number(item.score || 0) * fit.multiplier).toFixed(6));
      kept.push({
        ...item,
        rawHybridScore: item.score,
        score: adjustedScore,
        fitness: {
          id: fit.matchedId,
          tier: fit.tier,
          score: fit.fitness,
          multiplier: fit.multiplier,
        },
      });
    }

    kept.sort((a, b) => {
      if (b.score !== a.score) return b.score - a.score;
      if (a.superseded !== b.superseded) return a.superseded ? 1 : -1;
      return String(a.ptr || '').localeCompare(String(b.ptr || ''));
    });

    // An orphaned location cannot replace a parent removed by fitness.
    if (hybrid.continuation?.linkedOriginals) {
      for (let i = kept.length - 1; i >= 0; i--) {
        const child = kept[i];
        if (child.continuationAnchor && !kept.some(p => !p.superseded &&
            p.ptr === child.continuationAnchor && p.echoSourceId === child.echoSourceId)) {
          kept.splice(i, 1);
        }
      }
    }
    // 若全部命中都是已沉降记忆 -> 过滤后彻底闭嘴（原话仍在全忆库供 L2 深潜！）
    if (kept.length === 0) {
      const latencyMs = roundMs(performance.now() - t0);
      const stageTimings = buildStageTimings(opts, hybrid, { totalMs: latencyMs });
      return {
        ok: true,
        level: REFLEX_LEVELS.L1,
        latencyMs,
        verdict: 'abstain',
        action: 'silent',
        abstained: true,
        abstainReason: `候选（${filteredDormantCount} 条）均已沉降为 L2_dormant，L1 主动唤起保持静默（可通过 L2 深潜完整回捞）`,
        timedOut: false,
        confidence: 0,
        items: [],
        hints: [],
        filteredDormantCount,
        supersededWarning: liveWarning,
        stageTimings,
        ...diagnostics,
        hybridMeta: {
          intent: hybrid.intent,
          channels: hybrid.channels,
          counts: hybrid.counts,
        },
      };
    }

    // 若有条目被过滤或顺位调整，用权威 evaluateCragGate 复核留存候选的 CRAG 裁决（保留 weightedLexicalCoverage 与 onlyGenericHits 防漏判）
    let crag = hybrid.crag;
    let cragMs = 0;
    if (filteredDormantCount > 0 || kept[0]?.key !== hybrid.results[0]?.key) {
      const cragStart = performance.now();
      crag = evaluateCragGate({
        query: rawQuery,
        candidates: kept.map(c => evidence.get(c.key) ?? c),
        ...hybrid.cragContext,
      });
      cragMs = performance.now() - cragStart;
    }

    diagnostics.crag = crag;
    // 严格执行 CRAG 三态输出语义
    if (crag.verdict === 'abstain' || crag.abstained) {
      const latencyMs = roundMs(performance.now() - t0);
      const stageTimings = buildStageTimings(opts, hybrid, { totalMs: latencyMs, cragMs });
      return {
        ok: true,
        level: REFLEX_LEVELS.L1,
        latencyMs,
        verdict: 'abstain',
        action: 'silent',
        abstained: true,
        abstainReason: crag.abstainReason || 'CRAG 门控弃权',
        timedOut: false,
        confidence: crag.confidence,
        items: [],
        hints: [],
        filteredDormantCount,
        supersededWarning: liveWarning,
        stageTimings,
        ...diagnostics,
        hybridMeta: {
          intent: hybrid.intent,
          channels: hybrid.channels,
          counts: hybrid.counts,
        },
      };
    }

    let sliced = kept.slice(0, limit);
    // The retrieval pool is deliberately wider than the delivered list.
    // A score sort would erase the cross-session order and bury every new
    // original with a zero parent score. Respect the chosen list only when
    // fitness has not displaced its leader, retired a parent, or favoured
    // another source. The CRAG and delivery checks still govern every row.
    if (hybrid.continuation?.changed) {
      const keptByKey = new Map(kept.map(row => [row.key, row]));
      const head = hybrid.results.slice(0, limit).map(row => keptByKey.get(row.key));
      const unbiased = new Set([...sliced, ...head].map(row => row?.fitness?.multiplier)).size === 1;
      const eligible = unbiased && head[0]?.key === sliced[0]?.key && head.every(row =>
        row && !row.superseded && !row.suppressedBy && (!row.continuationAnchor ||
          head.some(parent => parent && parent.ptr === row.continuationAnchor &&
            parent.echoSourceId === row.echoSourceId && !parent.superseded)));
      if (eligible) sliced = head;
      else sliced = kept.filter(row => !row.continuationAnchor).slice(0, limit);
      diagnostics.continuation = { ...hybrid.continuation, retained: Boolean(eligible) };
    }
    if (opts.includeCragEvidence) diagnostics.cragEvidence = sliced.map(c => evidence.get(c.key) ?? c);
    const supInKept = sliced.filter((x) => x.superseded);
    const supersededWarning = liveWarning ?? (supInKept.length > 0
      ? {
          triggered: true,
          count: supInKept.length,
          message: `⚠️ L1 候选包含 ${supInKept.length} 条已废止旧结论（${supInKept.map((x) => x.ptr).join(', ')}），请优先采信现行有效结论。`,
          items: supInKept.map((x) => ({
            oldRowId: x.rowId,
            oldPtr: x.ptr,
            oldText: x.snippet,
            newRowId: x.supersededBy,
            newPtr: x.supersededBy ? ('墨:' + x.supersededBy) : null,
            validUntil: x.validUntil,
            reason: x.supersedeReason || '',
          })),
        }
      : null);

    // A high primary fact does not authorize unrelated secondary facts.
    const slot = crag.verdict !== 'high' || hybrid.cragContext?.evidenceRoute === 'hybrid'
      ? null : compileDeliveryRequirement(rawQuery);
    const review=crag.verdict==='high' && hybrid.cragContext?.evidenceRoute!=='hybrid'
      ? reviewDelivery(rawQuery,sliced,{limit:REFLEX_EXCERPT_CHARS,lookup:item=>evidence.get(item.key),verifyPremise:!opts.forceDeep})
      : {items:sliced};
    if (review.report) diagnostics.deliveryReview=review.report;
    const supported = slot ? review.items.map(item => {
      if (item.hintOnly) return item;
      const source = evidence.get(item.key) ?? item;
      const body = item.snippet || item.text || '';
      const visible = String(body).replace(/\s+/g,' ').slice(0,REFLEX_EXCERPT_CHARS);
      return missingDeliveryEvidence(slot,visible,{
        dispersed:hybrid.cragContext?.dispersedEvidence,
        sourceLength:Math.max(body.length,source.text?.length ?? 0,source.hitWindowText?.length ?? 0),
      }) ? buildPointerHintItem(item,'当前摘录只有线索，请核对原文。') : item;
    }) : review.items;
    if ((slot || review.report?.role) && supported.length && supported.every(item=>item.hintOnly)) {
      crag = {...crag,verdict:'ambiguous',decision:'ambiguous',cragState:CRAG_STATES.NEEDS_VERIFICATION,
        confidence:Math.min(.49,Number(crag.confidence ?? .49) || 0),needsVerification:true,
        verificationHint:explainDeliveryGap(review.report)||'仅有相关线索，请打开原文核实。'};
      diagnostics.crag = crag;
    }

    if (crag.verdict === 'ambiguous') {
      // ambiguous：仅返回门牌线索，不直接塞正文噪音
      const hints = sliced.map((item) => buildPointerHintItem(item, crag.verificationHint));
      const latencyMs = roundMs(performance.now() - t0);
      const stageTimings = buildStageTimings(opts, hybrid, { totalMs: latencyMs, cragMs });
      return {
        ok: true,
        level: REFLEX_LEVELS.L1,
        latencyMs,
        verdict: 'ambiguous',
        action: 'pointer_hints_only',
        abstained: false,
        abstainReason: null,
        timedOut: false,
        confidence: crag.confidence,
        verificationHint: crag.verificationHint || null,
        items: hints,
        hints,
        filteredDormantCount,
        supersededWarning,
        stageTimings,
        ...diagnostics,
        hybridMeta: {
          intent: hybrid.intent,
          channels: hybrid.channels,
          counts: hybrid.counts,
          ledgerChanged: Boolean(hybrid?.meta?.ledgerChanged),
        },
      };
    }

    // verdict === 'high'：静默浮现完整高置信活跃记忆
    const latencyMs = roundMs(performance.now() - t0);
    const stageTimings = buildStageTimings(opts, hybrid, { totalMs: latencyMs, cragMs });
    return {
      ok: true,
      level: REFLEX_LEVELS.L1,
      latencyMs,
      verdict: 'high',
      action: 'surface_silently',
      abstained: false,
      abstainReason: null,
      timedOut: false,
      confidence: crag.confidence,
      items: supported,
      hints: supported.filter(item => item.hintOnly),
      filteredDormantCount,
      supersededWarning,
      stageTimings,
      ...diagnostics,
      hybridMeta: {
        intent: hybrid.intent,
        channels: hybrid.channels,
        counts: hybrid.counts,
        ledgerChanged: Boolean(hybrid?.meta?.ledgerChanged),
      },
    };
  }

  /**
   * L2 · 海马体深潜回溯（按需执行，绝不阻塞常规回合）：
   *   - 放宽候选集至 Top-30
   *   - 允许回捞 L2_dormant 冷全忆完整原文（绝不丢弃任何历史原话）
   *   - 接入 P1 rerankerFn 做 Cross-Encoder 精排与证据溯源
   */
  async function deepRecallL2(query, opts = {}) {
    const t0 = performance.now();
    const rawQuery = String(query == null ? '' : query).trim();
    const limit = Math.max(1, Math.min(50, Math.trunc(Number(opts.limit || cfg.l2DefaultLimit))));
    const candidateLimit = Math.max(30, limit, Math.trunc(Number(opts.candidateLimit || cfg.l2CandidateLimit)));
    const dbHandle = unwrapDbOptional(opts.db || opts.store || opts.dbOrStore) || activeDb;

    if (!rawQuery || !dbHandle) {
      return {
        ok: true,
        level: REFLEX_LEVELS.L2,
        latencyMs: roundMs(performance.now() - t0),
        verdict: 'abstain',
        action: 'silent',
        abstained: true,
        abstainReason: !rawQuery ? '空查询' : '未连接全忆数据库',
        confidence: 0,
        items: [],
        dormantRecoveredCount: 0,
        reranker: { enabled: false, applied: false, degraded: false, topN: 0, error: null },
      };
    }

    const activeReranker = adaptRerankerFn(opts.rerankerFn || opts.reranker) || defaultRerankerFn;

    const hybrid = await echoHybridSearch(dbHandle, rawQuery, {
      ...defaultSearchOptions,
      ...opts,
      limit: candidateLimit,
      continuationLimit: limit,
      ftsCandidateLimit: Math.max(60, candidateLimit * 2),
      vectorCandidateLimit: Math.max(40, candidateLimit * 2),
      ledgerCandidateLimit: Math.max(40, candidateLimit * 2),
      rerankerFn: activeReranker || undefined,
      rerankTopN: Math.max(1, Math.trunc(Number(opts.rerankTopN || cfg.l2RerankTopN))),
      excludeSuperseded: false, // 深潜永远允许回看历史原话与废止链
      returnAbstainedCandidates: true,
      useL0Boost: false,
      offload: true,
      workerHydrateLimit: limit,
    });
    opts.signal?.throwIfAborted();

    // 深潜模式：优先使用正常召回结果；若显式要求 includeRawOnAbstain 且有原始候选也可回捞
    let baseItems = Array.isArray(hybrid.results) ? hybrid.results : [];
    let recoveredFromAbstained = false;
    if (baseItems.length === 0 && opts.includeRawOnAbstain === true && Array.isArray(hybrid.rawCandidates) && hybrid.rawCandidates.length > 0) {
      baseItems = hybrid.rawCandidates;
      recoveredFromAbstained = true;
    }

    // 批量水合全忆库完整原文（绝不因 280 字 snippet 截断丢细节）
    const selectedItems = baseItems.slice(0, limit);
    const hydratedItems = hybrid.workerHydrated || selectedItems.length === 0
      ? selectedItems
      : withShortEchoReadTimeout(dbHandle, () => hydrateFullTextsForL2(dbHandle, selectedItems));

    let dormantRecoveredCount = 0;
    const enriched = hydratedItems.map((item) => {
      const fit = resolveFitnessForItem(fitnessStore, item);
      if (fit.dormant) dormantRecoveredCount += 1;
      return {
        ...item,
        dormantRecovered: Boolean(fit.dormant),
        fitness: {
          id: fit.matchedId,
          tier: fit.tier,
          score: fit.fitness,
          multiplier: fit.multiplier,
        },
        provenance: {
          ptr: item.ptr || null,
          kind: item.kind || null,
          surface: item.surface || null,
          echoSourceId: item.echoSourceId || null,
          session: item.session || null,
          seq: item.seq ?? null,
          wordOrd: item.wordOrd ?? null,
          rowId: item.rowId ?? null,
          t: item.t || null,
          channels: item.channels || [],
          superseded: Boolean(item.superseded),
          supersededBy: item.supersededBy ?? null,
          validUntil: item.validUntil ?? null,
        },
      };
    });

    const supInDeep = enriched.filter((x) => x.superseded);
    const supersededWarning = supInDeep.length > 0
      ? {
          triggered: true,
          count: supInDeep.length,
          message: `⚠️ 深潜结果包含 ${supInDeep.length} 条已废止历史记录（${supInDeep.map((x) => x.ptr).join(', ')}），已保留原话供溯源，请勿将其当成现行结论。`,
          items: supInDeep.map((x) => ({
            oldRowId: x.rowId,
            oldPtr: x.ptr,
            oldText: x.text || x.snippet,
            newRowId: x.supersededBy,
            newPtr: x.supersededBy ? ('墨:' + x.supersededBy) : null,
            validUntil: x.validUntil,
            reason: x.supersedeReason || '',
          })),
        }
      : null;

    const effectiveVerdict = recoveredFromAbstained ? 'ambiguous' : hybrid.verdict;
    const effectiveAbstained = !recoveredFromAbstained && Boolean(hybrid.abstained);
    const l2LatencyMs = roundMs(performance.now() - t0);
    const l2StageTimings = buildStageTimings(opts, hybrid, { totalMs: l2LatencyMs });

    return {
      ok: true,
      level: REFLEX_LEVELS.L2,
      latencyMs: l2LatencyMs,
      verdict: effectiveVerdict,
      action: effectiveAbstained ? 'silent' : 'deep_recall',
      abstained: effectiveAbstained,
      abstainReason: effectiveAbstained ? hybrid.abstainReason : null,
      confidence: hybrid.confidence,
      candidateLimit,
      dormantRecoveredCount,
      recoveredFromAbstained,
      crag: hybrid.crag,
      reranker: hybrid.reranker,
      supersededWarning: hybrid.supersededWarning ?? supersededWarning,
      l0Hits: hybrid.l0Hits,
      cragContext: hybrid.cragContext,
      cragEvidence: hybrid.cragEvidence,
      items: enriched,
      stageTimings: l2StageTimings,
      hybridMeta: {
        intent: hybrid.intent,
        channels: hybrid.channels,
        counts: hybrid.counts,
        ledgerChanged: Boolean(hybrid?.meta?.ledgerChanged),
      },
    };
  }

  /**
   * 统一唤起入口：
   *   - mode = 'reflex-only'：仅走 L0（< 5ms）
   *   - mode = 'auto'（默认）：先走 L0（< 5ms），短路则立刻返回；未短路则走 L1（10–35ms，绝不阻塞触发 L2）
   *   - mode = 'deep'：先走 L0 获取硬约束与废止告警，再走 L2 深潜回溯（Top-30 + 允许回捞 L2_dormant + P1 rerankerFn）
   */
  async function evokeMemory(query, opts = {}) {
    const totalStart = performance.now();
    const mode = opts.mode || REFLEX_MODES.AUTO;

    // 1. 任何模式都先走 L0 脊髓反射弧（亚毫秒）
    const l0 = reflexL0(query, {
      limit: opts.l0Limit,
      viewer: opts.viewer,
      l0Mode: opts.l0Mode,
      l0BypassThreshold: opts.l0BypassThreshold,
      allowBypass: mode !== REFLEX_MODES.DEEP && opts.forceL1 !== true,
    });

    const flags = {
      l0Bypassed: mode === REFLEX_MODES.REFLEX_ONLY || l0.bypassedSlowPath,
      l0BoostApplied: false,
    };

    if (flags.l0Bypassed && mode !== REFLEX_MODES.DEEP) {
      const verdict = l0.hits.length > 0 ? 'high' : 'abstain';
      const totalMs = roundMs(performance.now() - totalStart);
      const stageTimings = buildStageTimings(opts, null, { totalMs, timedOut: false, workerFallback: false });
      return {
        ok: true,
        query: String(query == null ? '' : query).trim(),
        mode,
        levelUsed: REFLEX_LEVELS.L0,
        verdict,
        action: l0.hits.length > 0 ? 'reflex_hit' : 'silent',
        abstained: l0.hits.length === 0,
        timedOut: false,
        bypassedSlowPath: true,
        supersededWarning: l0.supersededWarning,
        items: l0.hits,
        hints: [],
        l0,
        l0Hits: l0.hits,
        ...flags,
        l1: null,
        l2: null,
        stageTimings,
        trace: {
          ...flags,
          l0Ms: l0.latencyMs,
          l1Ms: 0,
          l2Ms: 0,
          totalMs,
          stageTimings,
          levelUsed: REFLEX_LEVELS.L0,
          verdict,
          bypassedSlowPath: true,
          filteredDormantCount: 0,
          dormantRecoveredCount: 0,
          reranked: false,
        },
      };
    }

    if (mode === REFLEX_MODES.DEEP) {
      const l2 = await deepRecallL2(query, { ...opts, l0Hits: l0.hits, l0WarningItems: l0.supersededWarning?.items });
      const totalMs = roundMs(performance.now() - totalStart);
      const mergedWarning = l2.supersededWarning ?? null;
      const l0Advisories = l2.l0Hits ?? [];
      const liveL0 = { ...l0, hits: l0Advisories, advisories: l0Advisories, supersededWarning: mergedWarning };
      const stageTimings = buildStageTimings(opts, { stageTimings: l2.stageTimings, channels: l2.hybridMeta?.channels, abstainReason: l2.abstainReason }, { totalMs });
      return {
        ok: true,
        query: String(query == null ? '' : query).trim(),
        mode,
        levelUsed: REFLEX_LEVELS.L2,
        verdict: l2.verdict,
        action: l2.action,
        abstained: l2.abstained,
        timedOut: stageTimings.timedOut,
        bypassedSlowPath: false,
        supersededWarning: mergedWarning,
        items: l2.items,
        hints: [],
        l0: liveL0,
        l0Hits: liveL0.hits,
        ...flags,
        l1: null,
        crag: l2.crag,
        cragContext: l2.cragContext,
        cragEvidence: l2.cragEvidence,
        l2,
        stageTimings,
        trace: {
          ...flags,
          l0Ms: l0.latencyMs,
          l1Ms: 0,
          l2Ms: l2.latencyMs,
          totalMs,
          stageTimings,
          levelUsed: REFLEX_LEVELS.L2,
          verdict: l2.verdict,
          bypassedSlowPath: false,
          filteredDormantCount: 0,
          dormantRecoveredCount: l2.dormantRecoveredCount,
          reranked: Boolean(l2.reranker && l2.reranker.applied),
        },
      };
    }

    // Merge before CRAG. Keep advisory diagnostics even if the gate abstains.
    const useL0Boost = (opts.l0Mode ?? cfg.l0Mode) === 'boost_only';
    const l1BudgetMs = Number.isFinite(Number(opts.budgetMs)) && Number(opts.budgetMs) > 0
      ? Math.trunc(Number(opts.budgetMs))
      : cfg.l1BudgetMs;
    const l1 = await reflexL1(query, {
      ...opts,
      budgetMs: l1BudgetMs,
      l0Hits: l0.hits,
      l0WarningItems: l0.supersededWarning?.items,
      useL0Boost,
    });
    flags.l0BoostApplied = Boolean(l1.l0BoostApplied);
    const totalMs = roundMs(performance.now() - totalStart);
    const stageTimings = l1.stageTimings
      ? { ...l1.stageTimings, totalMs }
      : buildStageTimings(opts, null, { totalMs, timedOut: Boolean(l1.timedOut), workerFallback: Boolean(l1.timedOut) });
    const mergedWarning = l1.supersededWarning ?? (l1.timedOut ? l0.supersededWarning : null);
    const l0Advisories = l1.l0Hits ?? [];
    const liveL0 = { ...l0, hits: l0Advisories, advisories: l0Advisories, supersededWarning: mergedWarning };

    // L1 超预算时优雅降级：若已有非废止 L0 命中则直接交付 L0，否则静默不阻塞对话首字节
    const fallbackL0Items = l1.timedOut
      ? l0.hits.filter((h) => !h.superseded)
      : [];
    const usedL0FallbackOnTimeout = l1.timedOut && fallbackL0Items.length > 0;
    const finalVerdict = usedL0FallbackOnTimeout ? 'high' : l1.verdict;
    const finalAction = usedL0FallbackOnTimeout ? 'l0_timeout_fallback' : l1.action;
    const finalAbstained = usedL0FallbackOnTimeout ? false : l1.abstained;
    const finalItems = usedL0FallbackOnTimeout ? fallbackL0Items : l1.items;

    return {
      ok: true,
      query: String(query == null ? '' : query).trim(),
      mode,
      levelUsed: usedL0FallbackOnTimeout ? REFLEX_LEVELS.L0 : REFLEX_LEVELS.L1,
      verdict: finalVerdict,
      action: finalAction,
      abstained: finalAbstained,
      abstainReason: finalAbstained ? (l1.abstainReason || (l1.timedOut ? 'ECHO_L1_TIMEOUT' : null)) : null,
      timedOut: Boolean(l1.timedOut),
      degradedFromL1Timeout: Boolean(l1.timedOut),
      bypassedSlowPath: false,
      supersededWarning: mergedWarning,
      crag: l1.crag,
      cragContext: l1.cragContext,
      cragEvidence: l1.cragEvidence,
      l0Advisories,
      items: finalItems,
      hints: l1.hints,
      l0: liveL0,
      l0Hits: liveL0.hits,
      ...flags,
      l1,
      l2: null,
      stageTimings,
      trace: {
        ...flags,
        l0Ms: l0.latencyMs,
        l1Ms: l1.latencyMs,
        l2Ms: 0,
        totalMs,
        stageTimings,
        timedOut: Boolean(l1.timedOut),
        levelUsed: usedL0FallbackOnTimeout ? REFLEX_LEVELS.L0 : REFLEX_LEVELS.L1,
        verdict: finalVerdict,
        bypassedSlowPath: false,
        l0AdvisoryCount: l0Advisories.length,
        filteredDormantCount: l1.filteredDormantCount,
        dormantRecoveredCount: 0,
        reranked: false,
      },
    };
  }

  function getL0Stats() {
    return {
      counts: { ...l0Index.counts },
      symbolsIndexed: l0Index.symbolIndex.size,
      triggersIndexed: l0Index.triggerIndex.size,
      tokensIndexed: l0Index.tokenIndex.size,
      lastRefreshedAt: l0Index.lastRefreshedAt,
    };
  }

  function dispose() {
    if (typeof unsubscribeFitness === 'function') {
      unsubscribeFitness();
      unsubscribeFitness = null;
    }
  }

  return {
    config: Object.freeze({ ...cfg }),
    fitnessStore,
    refreshL0Index,
    reflexL0,
    reflexL1,
    deepRecallL2,
    evokeMemory,
    getL0Stats,
    getL0IndexSnapshot: () => l0Index,
    dispose,
  };
}

export default {
  REFLEX_LEVELS,
  REFLEX_MODES,
  DEFAULT_REFLEX_CONFIG,
  extractL0Features,
  createReflexArcEngine,
};
