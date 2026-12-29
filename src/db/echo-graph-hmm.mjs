/**
 * ECHO 图记忆会话级临时权重引擎（HMM 隐状态驻留/转移 + 激活扩散 + Top-1 专注主动推送）。
 *
 * 设计原则：
 *   1. 纯内存会话态、零污染持久化：observeTurn 仅对 meta.sqlite / echo-graph.db 做只读 SELECT，
 *      所有临时权重驻留内存 Map；更换话题或会话空闲后自动衰减清理回收。
 *   2. 话题连贯度评估（HMM 隐状态驻留 vs 转移）：
 *      同时评估词项重叠度（Jaccard + Overlap 混合）与活跃子图重合率，避免同链网跨词误判切换，
 *      而在真实切换话题时立即乘以 shiftReclaimFactor 并清理低于 evictFloor 的旧话题节点。
 *   3. 阈值触发 + Top-1 专注推送 + 冷却保护：
 *      累积临时权重达到 pushThreshold 后，每轮严格只推送 1 条最强相关记忆（非数组轰炸），
 *      并附带从最早种子到目标节点的完整可追溯推理链（reasoningTrace）与门牌原文片段。
 *   4. 采纳记分隔离：仅在调用方明确核验人工操作时，才对 echo-graph.db 执行 gn.calls + 1，
 *      消除「召回即加权」的正反馈污染。
 */

import {
  GRAPH_WEIGHTS,
  GRAPH_EDGE_WEIGHTS,
  MO_GRAPH_SID,
  decodeEdgeTarget,
  formatNodePtr,
  timeScore,
  callScore,
  inspectGraphHealth,
  ackGraphCalls,
  recordGraphNoiseDamping,
  readGraphDampingMap,
  reinforceGraphEdges,
} from './echo-graph.mjs';
import { extractStrongEntities } from './echo-graph-builder.mjs';
import { parsePtr } from './ptr.mjs';
import { speakerEvidence, conflictingSpeaker } from '../memory/echo-speaker-evidence.mjs';
import { compileLocalQuestion, inspectExcerpt } from '../memory/echo-answer-chain.mjs';
import { compileSelectors, checkSelectors, compileEvidenceQuery, assessEvidence, directionalAdjustment, evidenceRoute, compileDeliveryRequirement, missingDeliveryEvidence, LONG_EVIDENCE_CHARS, HMM_DELTA_CHARS, HMM_BLOCK_CHARS } from '../memory/echo-evidence-policy.mjs';
import { isInjectedText } from './echo-injection-guard.mjs';
import { TOOL_REF_RE, loadBatchTemplateSignatures, isBatchTemplateItem } from './echo-tool-compact.mjs';
import { makeChainDeltaLedger, treeCosts, beginSweep } from '../memory/echo-pulse-math.mjs';

export const DEFAULT_HMM_CONFIG = Object.freeze({
  topicShiftThreshold: 0.10,
  stayDecay: 0.86,
  shiftReclaimFactor: 0.35,
  staleFastDecay: 0.45,
  evictFloor: 0.06,
  seedBoost: 0.42,
  hopDecay: 0.52,
  maxHops: 2,
  hopLimit: 240,
  seedLimitPerTerm: 12,
  maxTermsPerTurn: 8,
  maxSpreadPerTurn: 0.36,
  maxTurnDelta: 0.56,
  enableFastTrack: true,
  fastTrackThreshold: 0.44,
  fastTrackMoThreshold: 0.38,
  fastTrackMaxTurnDelta: 0.62,
  maxWeight: 1.5,
  pushThreshold: 0.50,
  minTurnsForPush: 2,
  cooldownTurns: 4,
  milestoneDeltaThreshold: 0.22,
  chainSwitchMargin: 0.08,
  topCandidatesLimit: 5,
  maxSessions: 64,
  maxNodesPerSession: 256,
  maxTopicTerms: 36,
  maxTraceEntries: 16,
  maxPushHistory: 12,
  maxDeliveryHistory: 20,
  idleTtlMs: 30 * 60 * 1000,
  snippetMaxChars: 320,
  halfLifeDays: 180,
});

// 轻量中文功能词/会话寒暄停用词（过滤高频无信息 bigram）
const ZH_STOPWORDS = new Set([
  '我们', '你们', '他们', '她们', '它们', '这个', '那个', '这些', '那些',
  '什么', '怎么', '怎样', '为何', '为啥', '可以', '不能', '能够', '应该',
  '已经', '正在', '一下', '一些', '一个', '一样', '一直', '一起', '一般',
  '因为', '所以', '但是', '不过', '如果', '然后', '接着', '现在', '目前',
  '今天', '明天', '昨天', '刚才', '这里', '那里', '哪里', '需要', '想要',
  '知道', '觉得', '认为', '看看', '看下', '帮我', '请问', '麻烦', '问题',
  '时候', '地方', '东西', '事情', '就是', '还是', '或者', '不是', '没有',
  '非常', '比较', '稍微', '继续', '开始', '进行', '关于', '通过', '使用',
  '还有', '好的', '谢谢', '你好', '您好', '话题', '换个', '聊聊', '说说',
  '讲讲', '顺便', '顺带', '问下', '问一', '如何', '是否', '不要', '之后',
  '之前', '以后', '以前', '可能', '帮忙', '查下',
  '能否', '有没有', '为什么', '怎么样',
]);

// 多字功能短语（长度降序排列）：在单字虚词切分前先替换为空格，彻底消灭 '个代'/'为什'/'者米' 等错位碎片
const ZH_MULTI_STOP_PHRASES = [
  '为什么', '怎么样', '有没有', '能不能', '是不是', '要不要', '怎么办', '怎么搞', '怎么弄', '查一下', '看一下',
  '我们', '你们', '他们', '她们', '它们', '这个', '那个', '这些', '那些',
  '什么', '怎么', '怎样', '如何', '为何', '为啥', '或者', '一下', '一些', '一个', '一样', '一直', '一起', '一般',
  '可以', '不能', '能够', '应该', '已经', '正在', '不要', '没有', '还是', '之后', '之前', '以后', '以前',
  '因为', '所以', '如果', '但是', '不过', '然后', '接着', '刚才', '现在', '目前',
  '今天', '明天', '昨天', '这里', '那里', '哪里', '帮我', '帮忙', '看看', '看下', '查下',
  '觉得', '认为', '需要', '想要', '知道', '可能', '请问', '麻烦', '不是', '就是', '还有',
  '非常', '比较', '稍微', '继续', '开始', '进行', '关于', '通过', '使用',
  '好的', '谢谢', '你好', '您好', '话题', '换个', '聊聊', '说说', '讲讲', '顺便', '顺带', '问下', '是否', '能否',
];
const ZH_MULTI_STOP_RE = new RegExp(ZH_MULTI_STOP_PHRASES.join('|'), 'g');

// 高频开发/日常泛词黑名单（在全库文档数 >= 200 的生产大库中过滤，避免高频泛词污染种子召回；小测试库保留以兼容旧单测）
const ZH_GENERIC_DEV_LIST = [
  '代码', '文件', '配置', '设置', '日志', '报错', '测试', '问题', '系统', '接口',
  '数据', '缓存', '服务', '启动', '重启', '界面', '效果', '运行', '结果', '处理',
  '文档', '项目', '进度', '功能', '方法', '逻辑', '内容', '信息', '情况', '方式',
  '时间', '状态', '修改', '更新', '检查', '排查', '确认', '优化', '实现', '支持',
  '默认', '当前', '相关', '部分', '所有', '其他', '里面', '外面', '感觉', '时候',
  '地方', '事情', '东西', '分析', '解决', '方案', '原因', '异常',
];
const ZH_GENERIC_DEV_WORDS = new Set(ZH_GENERIC_DEV_LIST);
const ZH_GENERIC_STRIP_RE = new RegExp(ZH_GENERIC_DEV_LIST.join('|'), 'g');

// 运行期注入/系统模板标记（绝不进入 HMM 种子检索或作为推送正文）
const RUNTIME_INJECTION_MARKERS = Object.freeze([
  'Current runtime context',
  'MNEMON RUNTIME MEMORY SNAPSHOT',
  '<runtime_tail>',
  '<system-reminder>',
  'background job ',
  '[Plugin context',
  '[既视感]',
  '===== ECHO ',
]);

const LARGE_CORPUS_THRESHOLD = 200;
const CORPUS_STATS_TTL_MS = 60 * 1000;
const MAX_DF_RATIO = 0.03;
const MAX_DF_ABS = 4000;
const NOISE_HUB_DEGREE_LIMIT = 40;
const corpusStatsCache = new WeakMap();

export function isRuntimeInjectionText(text) {
  const raw = String(text == null ? '' : text);
  if (!raw) return false;
  const trimmed = raw.trimStart();
  const lower = trimmed.slice(0, 1200).toLowerCase();
  for (const marker of RUNTIME_INJECTION_MARKERS) {
    if (trimmed.includes(marker) || lower.includes(marker.toLowerCase())) return true;
  }
  return false;
}

export function isShortGreetingOrNoise(text) {
  const raw = String(text == null ? '' : text).trim();
  if (!raw) return true;
  const effective = raw.replace(/[\s\p{P}\p{S}]+/gu, '');
  if (effective.length >= 6) return false;
  return extractStrongEntities(raw, { maxEntities: 4 }).length === 0;
}

function normalizeSessionIdForCompare(sid) {
  return String(sid == null ? '' : sid).trim().replace(/^(?:agy-|session-)/i, '').toLowerCase();
}

function getMetaCorpusStats(metaDb, nowMs, source = '') {
  if (!metaDb || typeof metaDb.prepare !== 'function') {
    return { totalWordCount: 0, hasContentClass: false, hasLen: false };
  }
  let scopes = corpusStatsCache.get(metaDb);
  if (!scopes) corpusStatsCache.set(metaDb, scopes = new Map());
  const cached = scopes.get(source);
  if (cached && nowMs >= cached.at && (nowMs - cached.at) < CORPUS_STATS_TTL_MS) {
    return cached;
  }
  let totalWordCount = 0;
  let hasContentClass = false;
  let hasLen = false;
  try {
    const row = source
      ? metaDb.prepare('SELECT COUNT(*) AS n FROM echo_words WHERE echo_source_id = ?').get(source)
      : metaDb.prepare('SELECT COUNT(*) AS n FROM echo_words').get();
    totalWordCount = Number(row && row.n) || 0;
  } catch {}
  try {
    const cols = new Set(metaDb.prepare('PRAGMA table_info(echo_words)').all().map((c) => String(c.name)));
    hasContentClass = cols.has('content_class');
    hasLen = cols.has('len');
  } catch {}
  const stats = { totalWordCount, hasContentClass, hasLen, at: nowMs };
  if (!scopes.has(source) && scopes.size >= 32) scopes.delete(scopes.keys().next().value);
  scopes.set(source, stats);
  return stats;
}

function queryTermDfEstimate(metaDb, term, dfCap, source) {
  const expr = '"' + String(term).replace(/"/g, '""') + '"';
  try {
    const row = metaDb.prepare(
      'SELECT COUNT(*) AS df FROM (SELECT 1 FROM echo_words_fts WHERE echo_words_fts MATCH ?' +
      (source ? ' AND echo_source_id = ?' : '') + ' LIMIT ?)'
    ).get(...(source ? [expr, source, dfCap] : [expr, dfCap]));
    return Number(row && row.df) || 0;
  } catch {
    return 0;
  }
}

function computeIdfWeight(totalWordCount, df) {
  const N = Math.max(1, Number(totalWordCount) || 1);
  const d = Math.max(0, Number(df) || 0);
  const denom = Math.log(1 + N / 5);
  if (!Number.isFinite(denom) || denom <= 0) return 1.0;
  const raw = Math.log(1 + N / (1 + d)) / denom;
  return Math.min(1.0, Math.max(0.30, raw));
}

function fetchOutDegrees(graphDb, sid, nodeIds) {
  const out = new Map();
  if (!graphDb || typeof graphDb.prepare !== 'function' || !Array.isArray(nodeIds) || nodeIds.length === 0) {
    return out;
  }
  const unique = Array.from(new Set(nodeIds));
  const ph = unique.map(() => '?').join(',');
  try {
    const stmt = graphDb.prepare(
      'SELECT src, COUNT(*) AS deg FROM ge WHERE sid = ? AND src IN (' + ph + ') GROUP BY src'
    );
    const rows = stmt.all.apply(stmt, [sid].concat(unique));
    for (const r of rows) out.set(String(r.src), Number(r.deg) || 0);
  } catch {}
  return out;
}

function extractStrongEntityTokens(entities) {
  const out = new Set();
  for (const ent of entities || []) {
    const bare = String(ent || '').replace(/^(?:file|sym|id|dom):/, '').toLowerCase();
    if (!bare) continue;
    out.add(bare);
    const leaf = bare.includes('/') ? bare.split('/').pop() : bare;
    if (leaf) out.add(leaf);
    const stem = leaf.replace(/\.[a-z0-9]{1,8}$/i, '');
    if (stem && stem.length >= 2) out.add(stem);
    for (const part of stem.split(/[-_.]+/)) {
      if (part.length >= 2 && !EN_STOPWORDS.has(part)) out.add(part);
    }
  }
  return out;
}

const EN_STOPWORDS = new Set([
  'the', 'and', 'for', 'that', 'this', 'with', 'from', 'have', 'not', 'are',
  'was', 'were', 'will', 'can', 'could', 'should', 'would', 'about', 'into',
  'then', 'than', 'what', 'when', 'where', 'which', 'how', 'why', 'please',
  'help', 'make', 'need', 'want', 'just', 'also', 'some', 'more', 'only',
  'very', 'here', 'there', 'they', 'them', 'your', 'our', 'their', 'been',
  'being', 'does', 'did', 'has', 'had', 'but', 'all', 'any', 'out', 'off',
  'over', 'under', 'again', 'let', 'lets', 'talk', 'topic', 'switch',
]);

// 句法虚词分隔符：切开无实义连接字，避免拼出跨词噪声 bigram（保留实义单字如 内/外/上/下/中/高/低）
const ZH_PARTICLE_SPLIT_RE = /[的了着过吗呢吧啊呀哦嘛啦么把被给让是在有也都就又很太这那我你他她它们和与及或跟]+/g;
const CJK_RUN_RE = /[\u3400-\u4dbf\u4e00-\u9fff]+/g;
const ASCII_TOKEN_RE = /[A-Za-z][A-Za-z0-9_-]{1,31}/g;

function round4(n) {
  return Math.round((Number(n) || 0) * 10000) / 10000;
}

function round6(n) {
  return Math.round((Number(n) || 0) * 1000000) / 1000000;
}

function clampEdgeWeight(w) {
  const n = Number(w);
  if (!Number.isFinite(n) || n <= 0) return 0.5;
  return Math.min(2.0, Math.max(0.1, n));
}

function nodeKeyOf(sid, nodeId) {
  return sid + '\u0000' + nodeId;
}

function makePtrFor(ns, nodeId, session, seq) {
  return formatNodePtr(ns, nodeId, session, seq);
}

/**
 * 轻量高频词项提取器（< 1ms）：
 * - 提取英文/技术标识符（如 rust / lru / gsas-ii）；
 * - 对中文连续实词片段提取 2-gram，并优先排列「不重叠主干 2-gram」以便有限 FTS 预算覆盖整句；
 * - 去除停用词与重复项。
 */
export function extractTopicTerms(text, opts = {}) {
  const raw = String(text == null ? '' : text).slice(0, 2000).trim();
  if (!raw) return [];
  const maxTerms = Number.isFinite(Number(opts.maxTerms)) && Number(opts.maxTerms) > 0
    ? Math.floor(Number(opts.maxTerms))
    : 64;
  const filterGeneric = Boolean(opts.filterGeneric);

  const primary = [];
  const secondary = [];
  const seen = new Set();

  const pushUnique = (target, term) => {
    if (!term || seen.has(term)) return;
    if (filterGeneric && ZH_GENERIC_DEV_WORDS.has(term)) return;
    seen.add(term);
    target.push(term);
  };

  // 1. 英文与技术标识符（通常区分度最高，置入主干序列）
  ASCII_TOKEN_RE.lastIndex = 0;
  let am;
  while ((am = ASCII_TOKEN_RE.exec(raw)) !== null) {
    const tok = am[0].toLowerCase().replace(/^[-_]+|[-_]+$/g, '');
    if (tok.length < 2 || EN_STOPWORDS.has(tok) || /^\d+$/.test(tok)) continue;
    pushUnique(primary, tok);
  }

  // 2. 中文片段：先剥除多字功能短语（大库模式同步剥除泛词短语，消灭跨泛词边界碎片如 '置文'/'动日'/'码文'），再按单字虚词切块
  CJK_RUN_RE.lastIndex = 0;
  let cm;
  while ((cm = CJK_RUN_RE.exec(raw)) !== null) {
    let stripped = cm[0].replace(ZH_MULTI_STOP_RE, ' ');
    if (filterGeneric) stripped = stripped.replace(ZH_GENERIC_STRIP_RE, ' ');
    const segments = stripped.split(/\s+/);
    for (const seg of segments) {
      if (!seg || seg.length < 2) continue;
      const clauses = seg.split(ZH_PARTICLE_SPLIT_RE);
      for (const clause of clauses) {
        if (clause.length < 2) continue;
        const chars = Array.from(clause);
        if (chars.length < 2) continue;
        for (let i = 0; i + 1 < chars.length; i += 2) {
          const bg = chars[i] + chars[i + 1];
          if (!ZH_STOPWORDS.has(bg)) pushUnique(primary, bg);
        }
        if (chars.length % 2 === 1 && chars.length >= 3) {
          const tailBg = chars[chars.length - 2] + chars[chars.length - 1];
          if (!ZH_STOPWORDS.has(tailBg)) pushUnique(primary, tailBg);
        }
        for (let i = 1; i + 1 < chars.length; i += 2) {
          const bg = chars[i] + chars[i + 1];
          if (!ZH_STOPWORDS.has(bg)) pushUnique(secondary, bg);
        }
      }
    }
  }

  return primary.concat(secondary).slice(0, maxTerms);
}

/**
 * 评估本轮观测词集与历史滑动话题词包的连贯度。
 * 结合 Jaccard 与 Overlap（Szymkiewicz–Simpson）系数，避免短追问误判为话题切换。
 */
export function computeTopicSimilarity(currentTerms, topicBag) {
  const curSet = currentTerms instanceof Set ? currentTerms : new Set(Array.isArray(currentTerms) ? currentTerms : []);
  const bagSet = topicBag instanceof Map
    ? new Set(topicBag.keys())
    : (topicBag instanceof Set ? topicBag : new Set(Array.isArray(topicBag) ? topicBag : []));

  if (curSet.size === 0 || bagSet.size === 0) {
    return { similarity: 0, jaccard: 0, overlap: 0, sharedTerms: [] };
  }

  const sharedTerms = [];
  for (const t of curSet) {
    if (bagSet.has(t)) sharedTerms.push(t);
  }
  const inter = sharedTerms.length;
  if (inter === 0) {
    return { similarity: 0, jaccard: 0, overlap: 0, sharedTerms };
  }
  const union = curSet.size + bagSet.size - inter;
  const minSize = Math.min(curSet.size, bagSet.size);
  const jaccard = union > 0 ? inter / union : 0;
  const overlap = minSize > 0 ? inter / minSize : 0;
  const similarity = 0.4 * jaccard + 0.6 * overlap;
  return {
    similarity: round6(similarity),
    jaccard: round6(jaccard),
    overlap: round6(overlap),
    sharedTerms,
  };
}

function queryTermSeeds(metaDb, term, limit, echoSourceId, opts = {}) {
  const expr = '"' + String(term).replace(/"/g, '""') + '"';
  const hasContentClass = Boolean(opts.hasContentClass);
  const hasLen = Boolean(opts.hasLen);
  const minLen = Number.isFinite(Number(opts.minLen)) && Number(opts.minLen) > 0 ? Math.floor(Number(opts.minLen)) : 0;
  const fetchLimit = Math.max(limit, Math.min(64, limit * 3));

  // 两段极速查询：先纯 FTS5 bm25 取 Top-K，再按主键点查 echo_words 校验 content_class / len / 漏标注入模板（避免大库 FTS5+JOIN 扫全表）
  let ftsRows = [];
  try {
    ftsRows = metaDb.prepare(
      'SELECT f.rowid AS rid, f.echo_source_id AS sid, f.word_ord AS word_ord,' +
      ' f.session AS session, f.seq AS seq, bm25(echo_words_fts) AS bm25' +
      ' FROM echo_words_fts f WHERE echo_words_fts MATCH ?' +
      (echoSourceId ? ' AND f.echo_source_id = ?' : '') +
      ' ORDER BY bm25(echo_words_fts), f.rowid LIMIT ?'
    ).all(...(echoSourceId ? [expr, echoSourceId, fetchLimit] : [expr, fetchLimit]));
  } catch (e) {
    if (/no such column/i.test(String((e && e.message) || e))) {
      try {
        return metaDb.prepare(
          'SELECT rowid AS rid, bm25(echo_words_fts) AS bm25' +
          ' FROM echo_words_fts WHERE echo_words_fts MATCH ?' +
          ' ORDER BY bm25(echo_words_fts) LIMIT ?'
        ).all(expr, limit);
      } catch {
        return [];
      }
    }
    return [];
  }

  // Apply source restrictions before truncating the ranked list; otherwise
  // globally frequent matches can crowd out the only answer in this source.
  if (ftsRows.length === 0) return [];

  // 批量按 (echo_source_id, word_ord) 主键回表点查（O(K) 微秒级）
  const bySid = new Map();
  for (const r of ftsRows) {
    if (r.sid == null || r.word_ord == null) continue;
    const sid = String(r.sid);
    if (!bySid.has(sid)) bySid.set(sid, new Set());
    bySid.get(sid).add(Number(r.word_ord));
  }

  const wordDetailMap = new Map();
  const selectCols = 'word_ord, t, substr(text, 1, 1200) AS text_head'
    + (hasContentClass ? ', content_class' : '')
    + (hasLen ? ', len' : '');
  for (const [sid, ordSet] of bySid) {
    const ords = Array.from(ordSet);
    if (!ords.length) continue;
    const ph = ords.map(() => '?').join(',');
    try {
      const stmt = metaDb.prepare(
        'SELECT ' + selectCols + ' FROM echo_words WHERE echo_source_id = ? AND word_ord IN (' + ph + ')'
      );
      const rows = stmt.all.apply(stmt, [sid].concat(ords));
      for (const w of rows) {
        wordDetailMap.set(sid + '\u0000' + Number(w.word_ord), w);
      }
    } catch {}
  }

  const filtered = [];
  for (const r of ftsRows) {
    if (r.sid == null || r.word_ord == null) continue;
    const sid = String(r.sid);
    const ord = Number(r.word_ord);
    const detail = wordDetailMap.get(sid + '\u0000' + ord);
    if (detail) {
      if (hasContentClass && detail.content_class && detail.content_class !== 'dialogue') continue;
      if (minLen > 0 && hasLen && detail.len != null && Number(detail.len) < minLen) continue;
      if (detail.text_head && (isRuntimeInjectionText(detail.text_head) || isInjectedText(detail.text_head) || TOOL_REF_RE.test(String(detail.text_head).trimStart()))) continue;
      filtered.push({
        ...r,
        text_head: detail.text_head || '',
        word_t: detail.t || '',
      });
    }
    if (filtered.length >= limit) break;
  }
  return filtered;
}

function readNamespaceMap(metaDb) {
  const nsMap = new Map();
  if (!metaDb || typeof metaDb.prepare !== 'function') return nsMap;
  try {
    const rows = metaDb.prepare('SELECT echo_source_id AS sid, namespace FROM echo_index_sources').all();
    for (const r of rows) nsMap.set(String(r.sid), String(r.namespace || 'log'));
  } catch {}
  return nsMap;
}

function fetchWordMetaByPairs(metaDb, pairs) {
  const out = new Map();
  if (!metaDb || typeof metaDb.prepare !== 'function' || pairs.length === 0) return out;
  const bySid = new Map();
  for (const p of pairs) {
    if (!bySid.has(p.sid)) bySid.set(p.sid, new Set());
    bySid.get(p.sid).add(p.wordOrd);
  }
  for (const [sid, ordSet] of bySid) {
    const ords = Array.from(ordSet);
    if (!ords.length) continue;
    const ph = ords.map(() => '?').join(',');
    try {
      const stmt = metaDb.prepare(
        'SELECT echo_source_id AS sid, word_ord, session, seq, t, text' +
        ' FROM echo_words WHERE echo_source_id = ? AND word_ord IN (' + ph + ')'
      );
      const rows = stmt.all.apply(stmt, [sid].concat(ords));
      for (const w of rows) {
        const nid = 'w:' + Number(w.word_ord);
        out.set(nodeKeyOf(String(w.sid), nid), {
          sid: String(w.sid),
          nodeId: nid,
          kind: 'word',
          session: String(w.session || ''),
          seq: Number(w.seq || 0),
          tMs: Date.parse(w.t) || 0,
          text: String(w.text || ''),
        });
      }
    } catch {}
  }
  return out;
}

function fetchSnippetsForNodes(metaDb, nodes, maxChars) {
  const snippets = new Map();
  if (!metaDb || typeof metaDb.prepare !== 'function' || !nodes.length) return snippets;

  const wordsBySid = new Map();
  const sumsBySid = new Map();
  const moRowIds = new Set();
  for (const n of nodes) {
    if (!n || !n.sid || !n.nodeId) continue;
    const sid = String(n.sid);
    const nid = String(n.nodeId);
    if (nid.startsWith('mo:')) {
      const rowId = Number(nid.slice(3));
      if (Number.isInteger(rowId) && rowId > 0) moRowIds.add(rowId);
    } else if (nid.startsWith('w:')) {
      const ord = Number(nid.slice(2));
      if (Number.isInteger(ord) && ord >= 0) {
        if (!wordsBySid.has(sid)) wordsBySid.set(sid, new Set());
        wordsBySid.get(sid).add(ord);
      }
    } else if (nid.startsWith('s:')) {
      const cmpId = nid.slice(2);
      if (cmpId) {
        if (!sumsBySid.has(sid)) sumsBySid.set(sid, new Set());
        sumsBySid.get(sid).add(cmpId);
      }
    }
  }

  if (moRowIds.size > 0) {
    const arr = Array.from(moRowIds);
    const ph = arr.map(() => '?').join(',');
    try {
      const stmt = metaDb.prepare('SELECT row_id, type, text FROM mo_ledger WHERE row_id IN (' + ph + ')');
      for (const r of stmt.all.apply(stmt, arr)) {
        const prefix = r.type ? '[' + String(r.type) + '] ' : '';
        const txt = (prefix + String(r.text || '')).trim();
        snippets.set(nodeKeyOf(MO_GRAPH_SID, 'mo:' + Number(r.row_id)), txt.length > maxChars ? txt.slice(0, maxChars) + '…' : txt);
      }
    } catch {}
  }

  for (const [sid, ordSet] of wordsBySid) {
    const ords = Array.from(ordSet);
    const ph = ords.map(() => '?').join(',');
    try {
      const stmt = metaDb.prepare(
        'SELECT word_ord, text FROM echo_words WHERE echo_source_id = ? AND word_ord IN (' + ph + ')'
      );
      const rows = stmt.all.apply(stmt, [sid].concat(ords));
      for (const r of rows) {
        const txt = String(r.text || '').trim();
        snippets.set(nodeKeyOf(sid, 'w:' + Number(r.word_ord)), txt.length > maxChars ? txt.slice(0, maxChars) + '…' : txt);
      }
    } catch {}
  }

  for (const [sid, cmpSet] of sumsBySid) {
    const cmps = Array.from(cmpSet);
    const ph = cmps.map(() => '?').join(',');
    try {
      const stmt = metaDb.prepare(
        'SELECT cmp_id, summary FROM echo_summaries WHERE echo_source_id = ? AND cmp_id IN (' + ph + ')'
      );
      const rows = stmt.all.apply(stmt, [sid].concat(cmps));
      for (const r of rows) {
        const txt = String(r.summary || '').trim();
        snippets.set(nodeKeyOf(sid, 's:' + String(r.cmp_id)), txt.length > maxChars ? txt.slice(0, maxChars) + '…' : txt);
      }
    } catch {}
  }

  return snippets;
}

function resolvePtrToGraphNode(metaDb, ptr, explicitSid) {
  if (!metaDb || typeof metaDb.prepare !== 'function' || typeof ptr !== 'string' || !ptr.trim()) return null;
  const raw = ptr.trim();
  const moMatch = /^墨:([1-9]\d{0,11})$/.exec(raw);
  if (moMatch) {
    return { sid: MO_GRAPH_SID, nodeId: 'mo:' + Number(moMatch[1]), ptr: raw };
  }
  if (raw.startsWith('idx:')) {
    const cmpId = raw.slice(4);
    try {
      const row = explicitSid
        ? metaDb.prepare('SELECT echo_source_id AS sid, cmp_id FROM echo_summaries WHERE echo_source_id = ? AND cmp_id = ?').get(explicitSid, cmpId)
        : metaDb.prepare('SELECT echo_source_id AS sid, cmp_id FROM echo_summaries WHERE cmp_id = ? ORDER BY echo_source_id LIMIT 1').get(cmpId);
      if (row) return { sid: String(row.sid), nodeId: 's:' + String(row.cmp_id), ptr: raw };
    } catch {}
    return null;
  }
  let parsed;
  try {
    parsed = parsePtr(raw);
  } catch {
    return null;
  }
  if (parsed.namespace !== 'log' && parsed.namespace !== 'v4log') return null;
  const ns = parsed.namespace;
  const sess = parsed.sessionId;
  const seq = parsed.seq;
  try {
    const row = explicitSid
      ? metaDb.prepare(
          'SELECT w.echo_source_id AS sid, w.word_ord FROM echo_words w' +
          ' JOIN echo_index_sources s ON s.echo_source_id = w.echo_source_id' +
          ' WHERE w.echo_source_id = ? AND s.namespace = ? AND w.session = ? AND w.seq = ? LIMIT 1'
        ).get(explicitSid, ns, sess, seq)
      : metaDb.prepare(
          'SELECT w.echo_source_id AS sid, w.word_ord FROM echo_words w' +
          ' JOIN echo_index_sources s ON s.echo_source_id = w.echo_source_id' +
          ' WHERE s.namespace = ? AND w.session = ? AND w.seq = ? ORDER BY w.echo_source_id LIMIT 1'
        ).get(ns, sess, seq);
    if (row) return { sid: String(row.sid), nodeId: 'w:' + Number(row.word_ord), ptr: raw };
  } catch {}
  return null;
}

function normalizeConfig(opts) {
  const o = opts && typeof opts === 'object' ? opts : {};
  const merged = Object.assign({}, DEFAULT_HMM_CONFIG);
  for (const key of Object.keys(DEFAULT_HMM_CONFIG)) {
    if (typeof DEFAULT_HMM_CONFIG[key] === 'boolean') {
      if (o[key] !== undefined) merged[key] = Boolean(o[key]);
    } else if (o[key] !== undefined && Number.isFinite(Number(o[key]))) {
      merged[key] = Number(o[key]);
    }
  }
  merged.topicShiftThreshold = Math.max(0.01, Math.min(0.95, merged.topicShiftThreshold));
  merged.stayDecay = Math.max(0.1, Math.min(0.99, merged.stayDecay));
  merged.shiftReclaimFactor = Math.max(0.0, Math.min(0.5, merged.shiftReclaimFactor));
  merged.evictFloor = Math.max(0.001, Math.min(0.5, merged.evictFloor));
  merged.seedBoost = Math.max(0.05, Math.min(1.0, merged.seedBoost));
  merged.hopDecay = Math.max(0.05, Math.min(0.95, merged.hopDecay));
  merged.maxHops = Math.max(1, Math.min(2, Math.floor(merged.maxHops)));
  merged.hopLimit = Math.max(10, Math.min(2000, Math.floor(merged.hopLimit)));
  merged.seedLimitPerTerm = Math.max(1, Math.min(50, Math.floor(merged.seedLimitPerTerm)));
  merged.maxTermsPerTurn = Math.max(1, Math.min(24, Math.floor(merged.maxTermsPerTurn)));
  merged.maxWeight = Math.max(0.5, Math.min(5.0, merged.maxWeight));
  merged.pushThreshold = Math.max(0.1, Math.min(merged.maxWeight, merged.pushThreshold));
  merged.maxTurnDelta = Math.max(0.1, Math.min(merged.maxWeight, merged.maxTurnDelta));
  merged.fastTrackThreshold = Math.max(0.1, Math.min(merged.maxWeight, merged.fastTrackThreshold));
  merged.fastTrackMaxTurnDelta = Math.max(merged.maxTurnDelta, Math.min(merged.maxWeight, merged.fastTrackMaxTurnDelta));
  merged.minTurnsForPush = Math.max(1, Math.min(10, Math.floor(merged.minTurnsForPush)));
  merged.cooldownTurns = Math.max(1, Math.min(50, Math.floor(merged.cooldownTurns)));
  merged.milestoneDeltaThreshold = Math.max(0.05, Math.min(1.5, merged.milestoneDeltaThreshold));
  merged.chainSwitchMargin = Math.max(0.01, Math.min(1.0, merged.chainSwitchMargin));
  merged.maxSessions = Math.max(1, Math.min(512, Math.floor(merged.maxSessions)));
  merged.maxNodesPerSession = Math.max(8, Math.min(2048, Math.floor(merged.maxNodesPerSession)));
  merged.maxDeliveryHistory = Math.max(4, Math.min(100, Math.floor(merged.maxDeliveryHistory)));
  return Object.freeze(merged);
}

/**
 * 组装从最早触发种子沿图边汇聚到目标节点的完整可追溯推理链。
 */
export function buildReasoningTrace(session, targetKey, snippetsMap, maxEntries = 16) {
  const collected = [];
  const visitedKeys = new Set();
  const stepDedup = new Set();

  const walk = (key, depth) => {
    if (!key || depth > 4 || visitedKeys.has(key)) return;
    visitedKeys.add(key);
    const act = session.weights.get(key) || session.traceArchive.get(key);
    if (!act || !Array.isArray(act.traces)) return;

    for (const tr of act.traces) {
      // An archived predecessor can still be reachable through a shared edge.
      if (tr.turn < (session.topicStartedTurn ?? 0)) continue;
      const sig = [tr.turn, act.sid, tr.nodeId, tr.kind, tr.fromSid || '', tr.fromNodeId || '', tr.viaEdge || ''].join('|');
      if (!stepDedup.has(sig)) {
        stepDedup.add(sig);
        const k = nodeKeyOf(act.sid, tr.nodeId);
        collected.push({
          turn: tr.turn,
          sid: act.sid,
          nodeId: tr.nodeId,
          ptr: tr.ptr || act.ptr,
          kind: tr.kind,
          fromSid: tr.fromSid || null,
          fromNodeId: tr.fromNodeId || null,
          fromPtr: tr.fromPtr || null,
          viaEdge: tr.viaEdge || null,
          crossSession: Boolean(tr.crossSession),
          crossPlatform: Boolean(tr.crossPlatform),
          edgeWeight: tr.edgeWeight != null ? round4(tr.edgeWeight) : null,
          delta: round4(tr.delta),
          terms: Array.isArray(tr.terms) ? tr.terms.slice(0, 6) : [],
          snippet: snippetsMap ? (snippetsMap.get(k) || null) : null,
          _order: tr.kind === 'seed' ? 0 : (tr.hop || 1),
        });
      }
      if (tr.fromKey && tr.fromKey !== key) {
        walk(tr.fromKey, depth + 1);
      }
    }
  };

  walk(targetKey, 0);

  collected.sort((a, b) => {
    if (a.turn !== b.turn) return a.turn - b.turn;
    if (a._order !== b._order) return a._order - b._order;
    return b.delta - a.delta;
  });

  const trimmed = collected.length > maxEntries
    ? collected.slice(collected.length - maxEntries)
    : collected;

  return trimmed.map((x) => ({
    turn: x.turn,
    sid: x.sid,
    nodeId: x.nodeId,
    ptr: x.ptr,
    kind: x.kind,
    fromSid: x.fromSid,
    fromNodeId: x.fromNodeId,
    fromPtr: x.fromPtr,
    viaEdge: x.viaEdge,
    crossSession: x.crossSession,
    crossPlatform: x.crossPlatform,
    edgeWeight: x.edgeWeight,
    delta: x.delta,
    terms: x.terms,
    snippet: x.snippet,
  }));
}

export function createEchoGraphHmmTracker(opts = {}) {
  const cfg = normalizeConfig(opts);
  const sessions = new Map();

  function disposeSessionResources(s) {
    if (!s) return;
    if (s.chainDeltaLedger && typeof s.chainDeltaLedger.clear === 'function') {
      s.chainDeltaLedger.clear();
    }
    if (s.coldSweepCursor && typeof s.coldSweepCursor.invalidate === 'function') {
      s.coldSweepCursor.invalidate();
    }
    s.chainDeltaLedger = null;
    s.chainDeltaScope = '';
    s.coldSweepCursor = null;
  }

  function touchSession(sessionId, nowMs) {
    const id = String(sessionId == null ? '' : sessionId).trim() || 'default';
    let s = sessions.get(id);
    if (s) {
      // LRU 刷新
      sessions.delete(id);
      sessions.set(id, s);
      s.lastActiveAt = nowMs;
      return s;
    }
    while (sessions.size >= cfg.maxSessions) {
      const oldestKey = sessions.keys().next().value;
      if (oldestKey === undefined) break;
      disposeSessionResources(sessions.get(oldestKey));
      sessions.delete(oldestKey);
    }
    s = {
      sessionId: id,
      host: null,
      workspace: null,
      turn: 0,
      topicEpoch: 1,
      topicStartedTurn: 1,
      topicShifts: 0,
      totalPushes: 0,
      totalAcks: 0,
      totalReclaimedNodes: 0,
      createdAt: nowMs,
      lastActiveAt: nowMs,
      topicBag: new Map(),      // term -> lastSeenTurn
      topicStrongEntities: new Set(), // 当前话题周期内命中的强工程实体
      lastUserTerms: new Set(),       // 最近一轮用户输入词（用于隐式采纳排除假阳性）
      lastUserEntities: new Set(),    // 最近一轮用户输入强实体（用于隐式采纳排除假阳性）
      weights: new Map(),       // nodeKey -> NodeActivation
      traceArchive: new Map(),  // 近期被回收但仍可能被上游边引用的最小溯源缓存（有界）
      pushedCooldown: new Map(), // nodeKey / ptrKey -> lastPushedTurn
      ignoreStreaks: new Map(), // nodeKey -> 连续无视轮数
      dampedNodes: new Map(),   // nodeKey -> 软阻尼系数 (0.15 ~ 1.0)
      windowState: 'observing', // 'observing' | 'loaded' | 'held' | 'updated' | 'unloaded'
      activeChain: null,        // 当前装载到该会话的最强动态推理链（同话题无进展时静默驻留）
      lastUnloadedChain: null,  // 最近一次因话题切换被卸载的链条摘要
      deliveryHistory: [],      // 真实投递历史（由调度器记账，有界）
      lastPushed: null,
      pushHistory: [],
      chainDeltaLedger: null,   // Codex 03 有界增量半链台账 (maxRoots=512, maxBuckets=256, maxUnpairedPerKey=64)
      chainDeltaScope: '',
      coldSweepCursor: null,    // Codex 03 独立冷轮转配额游标 (<= 4096)
    };
    sessions.set(id, s);
    return s;
  }

  function snapshotActiveChain(chain) {
    if (!chain) return null;
    return {
      ...chain,
      reasoningTrace: Array.isArray(chain.reasoningTrace) ? chain.reasoningTrace.map((s) => ({ ...s })) : [],
      sourceTerms: Array.isArray(chain.sourceTerms) ? chain.sourceTerms.slice() : [],
      viaEdges: Array.isArray(chain.viaEdges) ? chain.viaEdges.slice() : [],
    };
  }

  function appendTrace(act, entry) {
    if (!Array.isArray(act.traces)) act.traces = [];
    act.traces.push(entry);
    if (act.traces.length > cfg.maxTraceEntries) {
      act.traces.splice(0, act.traces.length - cfg.maxTraceEntries);
    }
  }

  function archiveForTrace(session, key, act) {
    session.traceArchive.set(key, {
      sid: act.sid,
      nodeId: act.nodeId,
      session: act.session,
      ptr: act.ptr,
      traces: Array.isArray(act.traces) ? act.traces.slice(-6) : [],
    });
    while (session.traceArchive.size > cfg.maxNodesPerSession) {
      const oldest = session.traceArchive.keys().next().value;
      if (oldest === undefined) break;
      session.traceArchive.delete(oldest);
    }
  }

  function formatCandidate(act, session, nowMs) {
    const damping = Number.isFinite(act.damping) ? Math.max(0.15, Math.min(1.0, act.damping)) : 1.0;
    const baseScore = GRAPH_WEIGHTS.time * timeScore(act.tMs, nowMs, cfg.halfLifeDays)
      + GRAPH_WEIGHTS.calls * callScore(act.calls);
    const effectiveEphemeralWeight = round6(act.ephemeralWeight * damping);
    const totalScore = Math.min(cfg.maxWeight + 0.4, effectiveEphemeralWeight + baseScore * 0.25 * damping);
    const lastKeyPush = session.pushedCooldown.get(act.key);
    const lastPtrPush = session.pushedCooldown.get('ptr:' + act.ptr);
    const cooledByKey = lastKeyPush !== undefined && (session.turn - lastKeyPush) < cfg.cooldownTurns;
    const cooledByPtr = lastPtrPush !== undefined && (session.turn - lastPtrPush) < cfg.cooldownTurns;
    return {
      key: act.key,
      nodeId: act.nodeId,
      sid: act.sid,
      session: act.session,
      seq: act.seq,
      ptr: act.ptr,
      kind: act.kind,
      ephemeralWeight: round6(act.ephemeralWeight),
      effectiveWeight: effectiveEphemeralWeight,
      damping: round4(damping),
      baseScore: round6(baseScore),
      totalScore: round6(totalScore),
      turnsAccumulated: act.turnsAccumulated,
      lastActivatedTurn: act.lastActivatedTurn,
      shiftedOut: Boolean(act.shiftedOut),
      cooledDown: cooledByKey || cooledByPtr,
    };
  }

  function hydratePushForCandidate(session, cand, metaDb, tsNow, turn, { chainId, stageVersion, chainAction, triggerTrack = 'dwell' }) {
    const rawTrace = buildReasoningTrace(session, cand.key, null, cfg.maxTraceEntries);
    const snippetTargets = [{ sid: cand.sid, nodeId: cand.nodeId }];
    for (const step of rawTrace) {
      const stepSid = step.sid || cand.sid;
      snippetTargets.push({ sid: stepSid, nodeId: step.nodeId });
    }
    const snippetsMap = fetchSnippetsForNodes(metaDb, snippetTargets, cfg.snippetMaxChars);
    const reasoningTrace = buildReasoningTrace(session, cand.key, snippetsMap, cfg.maxTraceEntries);
    const crossSession = reasoningTrace.some((s) => s.crossSession === true);
    const crossPlatform = reasoningTrace.some((s) => s.crossPlatform === true);
    const viaEdges = Array.from(new Set(reasoningTrace.map((s) => s.viaEdge).filter(Boolean)));
    return {
      chainId,
      stageVersion,
      chainAction,
      triggerTrack,
      nodeId: cand.nodeId,
      sid: cand.sid,
      session: cand.session,
      seq: cand.seq,
      ptr: cand.ptr,
      kind: cand.kind,
      ephemeralWeight: cand.ephemeralWeight,
      effectiveWeight: cand.effectiveWeight,
      damping: cand.damping,
      baseScore: cand.baseScore,
      totalScore: cand.totalScore,
      ...(cand.directedSupport != null ? {directedSupport:cand.directedSupport} : {}),
      turnsAccumulated: cand.turnsAccumulated,
      crossSession,
      crossPlatform,
      viaEdges,
      ...(cand.answerCaution ? {answerCaution:cand.answerCaution} : {}),
      snippet: cand.verifiedExcerpt || snippetsMap.get(cand.key) || null,
      reasoningTrace,
      pushedAt: new Date(tsNow).toISOString(),
      turn,
      acknowledged: false,
    };
  }

  // A graph edge can outlive the decision it referenced. Check current
  // authority using the indexed ledger key, including on a held turn.
  function isCurrentLedgerNode(db, nodeId) {
    if (!nodeId || !String(nodeId).startsWith('mo:')) return true;
    const id = Number(String(nodeId).slice(3));
    if (!db || !Number.isSafeInteger(id) || id <= 0) return false;
    try {
      return !!db.prepare('SELECT 1 FROM mo_ledger WHERE row_id = ? AND NOT EXISTS (' +
        'SELECT 1 FROM mo_ledger_supersede WHERE old_mo_id = ?)').get(id, id);
    } catch (error) {
      if (!/no such table: (?:main\.)?mo_ledger_supersede/i.test(String(error?.message))) return false;
      try { return !!db.prepare('SELECT 1 FROM mo_ledger WHERE row_id = ?').get(id); } catch { return false; }
    }
  }

  function observeTurn({
    sessionId,
    text,
    metaDb = null,
    graphDb = null,
    nowMs = Date.now(),
    echoSourceId = null,
    milestone = false,
    useLegacyImplicitFitness = opts.useLegacyImplicitFitness === true,
    host = null,
    workspace = null,
  } = {}) {
    const t0 = Date.now();
    const tsNow = Number.isFinite(Number(nowMs)) ? Number(nowMs) : Date.now();
    const id = String(sessionId ?? '').trim() || 'default';
    const source = String(echoSourceId ?? '').trim();
    const prior = sessions.get(id);
    // A heartbeat or delivery receipt must not keep yesterday's topic alive.
    // Use the observation clock (optionally supplied by a replay), not wall time.
    const resetReason = prior && prior.lastObservationMs != null && (
      (cfg.idleTtlMs > 0 && tsNow - prior.lastObservationMs >= cfg.idleTtlMs) ? 'idle' :
      (prior.sourceScope !== source) ? 'source-changed' :
      !isCurrentLedgerNode(metaDb, prior.activeChain?.primaryNodeId) ? 'evidence-revoked' : null
    );
    if (resetReason) {
      disposeSessionResources(prior);
      sessions.delete(id);
    }
    const session = touchSession(id, tsNow);
    session.lastObservationMs = tsNow;
    session.sourceScope = source;
    if (host) session.host = String(host).trim();
    if (workspace) session.workspace = String(workspace).trim();
    session.turn += 1;
    const turn = session.turn;

    const hasMeta = Boolean(metaDb && typeof metaDb.prepare === 'function');
    const legacyFitness = useLegacyImplicitFitness === true;
    // Stored edge strengths mix static weights with historical implicit reinforcement.
    const edgeWeight = (edge) => legacyFitness ? clampEdgeWeight(edge.weight) : 1;
    const edgeOrder = legacyFitness ? 'weight DESC, src, dst, kind' : 'src, dst, kind';
    const graphHealth = graphDb ? inspectGraphHealth(graphDb) : { schemaReady: false, hasNodes: false, ready: false, nodes: 0 };
    const corpusStats = hasMeta ? getMetaCorpusStats(metaDb, tsNow, source) : { totalWordCount: 0, hasContentClass: false, hasLen: false };
    const totalWordCount = corpusStats.totalWordCount;
    const isLargeCorpus = totalWordCount >= LARGE_CORPUS_THRESHOLD;
    const curSessionNorm = normalizeSessionIdForCompare(session.sessionId);

    // 第 1 层：运行期注入 / 过短寒暄预过滤（绝不注入噪音种子，也不误切已有话题）
    const isInjectionInput = isRuntimeInjectionText(text);
    const isShortNoiseInput = !isInjectionInput && isShortGreetingOrNoise(text);
    if (isInjectionInput || isShortNoiseInput) {
      const keepAction = session.activeChain ? 'held' : 'observing';
      session.windowState = keepAction;
      return {
        ok: true,
        sessionId: session.sessionId,
        host: session.host,
        workspace: session.workspace,
        turn,
        terms: [],
        topicEpoch: session.topicEpoch,
        topicShifted: false,
        topicSimilarity: 0,
        subgraphOverlap: 0,
        reclaimedCount: 0,
        activeNodeCount: session.weights.size,
        graphReady: graphHealth.ready,
        ...(hasMeta ? {} : { degraded: 'meta-unavailable' }),
        ...(resetReason ? { resetReason } : {}),
        skippedReason: isInjectionInput ? 'runtime-injection' : 'short-or-greeting',
        windowState: session.windowState,
        chainAction: keepAction,
        shouldDeliver: false,
        stageVersion: session.activeChain ? session.activeChain.stageVersion : 0,
        updateReason: null,
        activeChain: snapshotActiveChain(session.activeChain),
        unloadedChain: null,
        topCandidates: [],
        pushed: null,
        ms: Date.now() - t0,
      };
    }

    const turnStrongEntities = extractStrongEntities(text, { maxEntities: 24 });
    const turnStrongEntityTokenSet = extractStrongEntityTokens(turnStrongEntities);
    const terms = extractTopicTerms(text, { filterGeneric: isLargeCorpus });
    const queryTerms = terms.slice(0, cfg.maxTermsPerTurn);

    session.lastUserTerms = new Set(terms);
    session.lastUserEntities = new Set(turnStrongEntities);

    // 第 2 层：从 metaDb 只读提取本轮种子（DF 截断 + IDF 缩放 + dialogue 过滤 + 排除自身会话 + 克隆去重）
    const seedHits = new Map();
    const termIdfMap = new Map();
    if (hasMeta && queryTerms.length > 0) {
      const dfCap = isLargeCorpus
        ? Math.min(MAX_DF_ABS + 1, Math.floor(totalWordCount * MAX_DF_RATIO) + 2)
        : 0;
      const seedQueryOpts = {
        hasContentClass: corpusStats.hasContentClass,
        hasLen: corpusStats.hasLen,
        minLen: isLargeCorpus ? 20 : 0,
      };

      for (const term of queryTerms) {
        let idfWeight = 1.0;
        if (isLargeCorpus) {
          const df = queryTermDfEstimate(metaDb, term, dfCap, source);
          if (df > MAX_DF_ABS || (totalWordCount > 0 && (df / totalWordCount) > MAX_DF_RATIO)) {
            continue;
          }
          idfWeight = computeIdfWeight(totalWordCount, df);
        }
        termIdfMap.set(term, idfWeight);

        const rows = queryTermSeeds(metaDb, term, cfg.seedLimitPerTerm, source, seedQueryOpts);
        for (const r of rows) {
          if (r.sid === undefined || r.sid === null || r.word_ord === undefined || r.word_ord === null) continue;
          const rowSession = String(r.session || '');
          // 绝不自推当前会话自身
          if (curSessionNorm && rowSession && normalizeSessionIdForCompare(rowSession) === curSessionNorm) {
            continue;
          }
          const sid = String(r.sid);
          const wordOrd = Number(r.word_ord);
          const nodeId = 'w:' + wordOrd;
          const key = nodeKeyOf(sid, nodeId);
          const textHead = r.text_head ? String(r.text_head) : '';
          const wordTMs = r.word_t ? (Date.parse(r.word_t) || 0) : 0;
          let hit = seedHits.get(key);
          if (!hit) {
            hit = {
              key,
              sid,
              nodeId,
              wordOrd,
              session: rowSession,
              seq: Number(r.seq || 0),
              textHead,
              tMs: wordTMs,
              terms: new Set(),
              idfSum: 0,
              idfMax: 0,
              bestBm25: Number(r.bm25 || 0),
            };
            seedHits.set(key, hit);
          }
          if (!hit.terms.has(term)) {
            hit.terms.add(term);
            hit.idfSum += idfWeight;
            if (idfWeight > hit.idfMax) hit.idfMax = idfWeight;
          }
          if (Number(r.bm25) < hit.bestBm25) hit.bestBm25 = Number(r.bm25);
        }
      }

      // 跨会话同文克隆去重：对相同 (seq, 正文前 80 字指纹) 只留最新 1 条，防 3 倍克隆能量刷分
      if (seedHits.size > 1) {
        const cloneWinnerByFp = new Map();
        const duplicateKeys = [];
        for (const hit of seedHits.values()) {
          const headTrim = String(hit.textHead || '').trim();
          if (headTrim.length < 10) continue;
          const fp = String(hit.seq) + '\u0000' + headTrim.slice(0, 80);
          const prev = cloneWinnerByFp.get(fp);
          if (!prev) {
            cloneWinnerByFp.set(fp, hit);
          } else {
            const isNewer = hit.tMs > prev.tMs || (hit.tMs === prev.tMs && hit.wordOrd > prev.wordOrd);
            const winner = isNewer ? hit : prev;
            const loser = isNewer ? prev : hit;
            for (const lt of loser.terms) {
              if (!winner.terms.has(lt)) {
                const wIdf = termIdfMap.get(lt) ?? 1.0;
                winner.terms.add(lt);
                winner.idfSum += wIdf;
                if (wIdf > winner.idfMax) winner.idfMax = wIdf;
              }
            }
            if (loser.bestBm25 < winner.bestBm25) winner.bestBm25 = loser.bestBm25;
            cloneWinnerByFp.set(fp, winner);
            duplicateKeys.push(loser.key);
          }
        }
        for (const dk of duplicateKeys) seedHits.delete(dk);
      }

      // 补全同文档多词共现：避免因单词 seedLimitPerTerm 截断漏计该文档实际同时命中的其它本轮有效查询词
      if (isLargeCorpus && seedHits.size > 0 && termIdfMap.size > 1) {
        const passedTerms = Array.from(termIdfMap.entries());
        for (const hit of seedHits.values()) {
          const headLower = String(hit.textHead || '').toLowerCase();
          if (!headLower) continue;
          for (const [qt, qIdf] of passedTerms) {
            if (hit.terms.has(qt)) continue;
            if (headLower.includes(qt)) {
              hit.terms.add(qt);
              hit.idfSum += qIdf;
              if (qIdf > hit.idfMax) hit.idfMax = qIdf;
            }
          }
        }
      }

      // 计算每个种子的连续 IDF 缩放因子（多词命中取最强专有词 idfMax，避免高 IDF 罕见词被同句较常见词拉低）
      for (const hit of seedHits.values()) {
        hit.idfScale = isLargeCorpus ? Math.min(1.0, Math.max(0.30, hit.idfMax || 1.0)) : 1.0;
      }
    }

    const nsMap = readNamespaceMap(metaDb);

    // Bounded graph expansion with inverse-degree penalties and hub skipping.
    const hop1Steps = [];
    const hop2Steps = [];
    const hop1Targets = new Set();
    const allTouchedBySid = new Map();
    const registerTouched = (sid, nid) => {
      if (!allTouchedBySid.has(sid)) allTouchedBySid.set(sid, new Set());
      allTouchedBySid.get(sid).add(nid);
    };

    const seedsBySid = new Map();
    for (const hit of seedHits.values()) {
      registerTouched(hit.sid, hit.nodeId);
      if (!seedsBySid.has(hit.sid)) seedsBySid.set(hit.sid, []);
      seedsBySid.get(hit.sid).push(hit);
    }

    if (graphDb && graphHealth.schemaReady && seedsBySid.size > 0) {
      // 按目标 sid 分组收集第 2 跳前沿，支持任意跨平台 2 跳扩散（例如 DSH -> mo -> Antigravity）
      const hop2FrontierBySid = new Map(); // frontierSid -> Map<frontierNodeId, strongestStep>

      for (const [sid, sHits] of seedsBySid) {
        const seedNodeIds = sHits.map((h) => h.nodeId);
        const seedOutDeg = fetchOutDegrees(graphDb, sid, seedNodeIds);
        const eligibleSeedIds = seedNodeIds.filter((nid) => {
          const deg = seedOutDeg.get(nid) || 0;
          if (isLargeCorpus && deg > NOISE_HUB_DEGREE_LIMIT && !nid.startsWith('mo:')) return false;
          return true;
        });
        if (eligibleSeedIds.length === 0) continue;

        const seedHitByNid = new Map(sHits.map((h) => [h.nodeId, h]));
        const ph1 = eligibleSeedIds.map(() => '?').join(',');
        let edges1 = [];
        try {
          const stmt1 = graphDb.prepare(
            'SELECT src, dst, kind, weight FROM ge WHERE sid = ? AND src IN (' + ph1 + ') ORDER BY ' + edgeOrder + ' LIMIT ?'
          );
          edges1 = stmt1.all.apply(stmt1, [sid].concat(eligibleSeedIds, [cfg.hopLimit]));
        } catch {
          edges1 = [];
        }

        for (const e of edges1) {
          const src = String(e.src);
          const parentSeed = seedHitByNid.get(src);
          if (!parentSeed) continue;
          const deg = seedOutDeg.get(src) || 1;
          if (isLargeCorpus && deg > NOISE_HUB_DEGREE_LIMIT && !src.startsWith('mo:')) continue;
          const degPenalty = 1 / Math.sqrt(Math.max(1, deg / 4));

          const target = decodeEdgeTarget(sid, e.dst);
          if (!target.nodeId) continue;
          const dstSid = target.sid;
          if (source && dstSid !== source && dstSid !== MO_GRAPH_SID) continue;
          const dst = target.nodeId;
          if (dstSid === sid && dst === src) continue;

          const ew = edgeWeight(e);
          const viaKind = String(e.kind || 'adjacent');
          const kindMul = GRAPH_EDGE_WEIGHTS[viaKind] ?? 0.55;
          const seedTermsArr = Array.from(parentSeed.terms);
          const seedMultiBonus = isLargeCorpus
            ? (1 + 0.28 * Math.min(3, seedTermsArr.length - 1))
            : (1 + 0.15 * Math.min(2, seedTermsArr.length - 1));
          const seedDelta = cfg.seedBoost * seedMultiBonus * (parentSeed.idfScale ?? 1.0);
          const rawDelta = cfg.hopDecay * ew * kindMul * seedDelta * degPenalty;
          if (rawDelta < 0.005) continue;

          const dstKey = nodeKeyOf(dstSid, dst);
          hop1Targets.add(dstKey);
          registerTouched(dstSid, dst);
          const step = {
            hop: 1,
            fromSid: sid,
            sid: dstSid,
            fromKey: parentSeed.key,
            fromNodeId: src,
            toKey: dstKey,
            toNodeId: dst,
            viaKind,
            crossPlatform: Boolean(target.crossPlatform || dstSid !== sid),
            edgeWeight: ew,
            rawDelta,
            terms: seedTermsArr,
          };
          hop1Steps.push(step);

          if (!hop2FrontierBySid.has(dstSid)) hop2FrontierBySid.set(dstSid, new Map());
          const fMap = hop2FrontierBySid.get(dstSid);
          const prevF = fMap.get(dst);
          if (!prevF || prevF.rawDelta < rawDelta) fMap.set(dst, step);
        }
      }

      // Second hop uses the same deterministic edge order and inverse-degree penalty.
      if (cfg.maxHops >= 2 && hop2FrontierBySid.size > 0) {
        for (const [frontierSid, fMap] of hop2FrontierBySid) {
          const rawFrontierIds = Array.from(fMap.entries())
            .sort((a, b) => b[1].rawDelta - a[1].rawDelta)
            .slice(0, 60)
            .map(([nid]) => nid);
          if (rawFrontierIds.length === 0) continue;
          const frontierOutDeg = fetchOutDegrees(graphDb, frontierSid, rawFrontierIds);
          const frontierIds = rawFrontierIds.filter((nid) => {
            const deg = frontierOutDeg.get(nid) || 0;
            if (isLargeCorpus && deg > NOISE_HUB_DEGREE_LIMIT && !nid.startsWith('mo:')) return false;
            return true;
          });
          if (frontierIds.length === 0) continue;

          const ph2 = frontierIds.map(() => '?').join(',');
          let edges2 = [];
          try {
            const stmt2 = graphDb.prepare(
              'SELECT src, dst, kind, weight FROM ge WHERE sid = ? AND src IN (' + ph2 + ') ORDER BY ' + edgeOrder + ' LIMIT ?'
            );
            edges2 = stmt2.all.apply(stmt2, [frontierSid].concat(frontierIds, [cfg.hopLimit]));
          } catch {
            edges2 = [];
          }
          for (const e of edges2) {
            const src = String(e.src);
            const parentStep = fMap.get(src);
            if (!parentStep) continue;
            const deg = frontierOutDeg.get(src) || 1;
            if (isLargeCorpus && deg > NOISE_HUB_DEGREE_LIMIT && !src.startsWith('mo:')) continue;
            const degPenalty = 1 / Math.sqrt(Math.max(1, deg / 4));

            const target = decodeEdgeTarget(frontierSid, e.dst);
            if (!target.nodeId) continue;
            const dstSid = target.sid;
            if (source && dstSid !== source && dstSid !== MO_GRAPH_SID) continue;
            const dst = target.nodeId;
            const dstKey = nodeKeyOf(dstSid, dst);
            if (dstKey === parentStep.toKey || dstKey === parentStep.fromKey) continue;
            // 斩断 2-hop 回声自激：目标已是本轮种子时，严禁 2-hop 回声再叠加分数！
            if (seedHits.has(dstKey)) continue;

            const ew = edgeWeight(e);
            const viaKind = String(e.kind || 'adjacent');
            const kindMul = GRAPH_EDGE_WEIGHTS[viaKind] ?? 0.55;
            const rawDelta = cfg.hopDecay * ew * kindMul * parentStep.rawDelta * degPenalty;
            if (rawDelta < 0.008) continue;

            registerTouched(dstSid, dst);
            hop2Steps.push({
              hop: 2,
              fromSid: frontierSid,
              sid: dstSid,
              fromKey: parentStep.toKey,
              fromNodeId: src,
              toKey: dstKey,
              toNodeId: dst,
              viaKind,
              crossPlatform: Boolean(target.crossPlatform || dstSid !== frontierSid || parentStep.crossPlatform),
              edgeWeight: ew,
              rawDelta,
              terms: parentStep.terms,
            });
          }
        }
      }
    }

    // 3. HMM 话题连贯度判定（强实体续接保护 + 词项重叠度 + 活跃子图重合率 < 0.08 触发切换）
    const hadActiveTopic = session.weights.size > 0 && session.topicBag.size > 0;
    const simInfo = computeTopicSimilarity(terms, session.topicBag);

    const touchedForOverlap = new Set([...seedHits.keys(), ...hop1Targets]);
    let overlapCount = 0;
    for (const k of touchedForOverlap) {
      const existing = session.weights.get(k);
      if (existing && !existing.shiftedOut && existing.ephemeralWeight > cfg.evictFloor) {
        overlapCount += 1;
      }
    }
    const subgraphOverlap = touchedForOverlap.size > 0 ? overlapCount / touchedForOverlap.size : 0;

    // v4.2.9 强实体续接保护：当前轮与上一话题周期共享至少 1 个强实体时，强制不误切题
    const hasStrongEntityContinuity = turnStrongEntities.some((ent) => session.topicStrongEntities.has(ent));

    const topicShifted = !hasStrongEntityContinuity
      && hadActiveTopic
      && terms.length > 0
      && simInfo.similarity < cfg.topicShiftThreshold
      && subgraphOverlap < 0.08;

    // 4. 驻留衰减或话题切换自动卸载旧推理链 + 回收旧临时权重
    let reclaimedCount = 0;
    let unloadedChain = null;
    if (topicShifted) {
      session.topicShifts += 1;
      session.topicEpoch += 1;
      session.topicStartedTurn = turn;
      session.topicBag.clear();
      session.topicStrongEntities.clear();
      if (session.activeChain) {
        unloadedChain = {
          chainId: session.activeChain.chainId,
          stageVersion: session.activeChain.stageVersion,
          primaryNodeId: session.activeChain.primaryNodeId,
          primaryPtr: session.activeChain.primaryPtr,
          turnsHeld: session.activeChain.turnsHeld,
          unloadedAtTurn: turn,
          unloadedAt: new Date(tsNow).toISOString(),
          reason: 'topic-shifted',
        };
        session.lastUnloadedChain = unloadedChain;
        session.activeChain = null;
      }
      for (const [k, act] of Array.from(session.weights.entries())) {
        act.ephemeralWeight = round6(act.ephemeralWeight * cfg.shiftReclaimFactor);
        act.shiftedOut = true;
        if (act.matchedTerms instanceof Set) act.matchedTerms.clear();
        if (act.matchedStrongEntities instanceof Set) act.matchedStrongEntities.clear();
        if (act.ephemeralWeight <= cfg.evictFloor) {
          archiveForTrace(session, k, act);
          session.weights.delete(k);
          reclaimedCount += 1;
        }
      }
      session.totalReclaimedNodes += reclaimedCount;
    } else if (session.weights.size > 0) {
      for (const [k, act] of Array.from(session.weights.entries())) {
        const factor = act.shiftedOut ? cfg.staleFastDecay : cfg.stayDecay;
        act.ephemeralWeight = round6(act.ephemeralWeight * factor);
        if (act.ephemeralWeight <= cfg.evictFloor) {
          archiveForTrace(session, k, act);
          session.weights.delete(k);
          reclaimedCount += 1;
        }
      }
      session.totalReclaimedNodes += reclaimedCount;
    }

    // 更新滑动话题词包与强实体集合（LRU 截断至 maxTopicTerms）
    for (const t of terms) {
      if (session.topicBag.has(t)) session.topicBag.delete(t);
      session.topicBag.set(t, turn);
    }
    for (const ent of turnStrongEntities) {
      session.topicStrongEntities.add(ent);
    }
    while (session.topicBag.size > cfg.maxTopicTerms) {
      const oldestTerm = session.topicBag.keys().next().value;
      if (oldestTerm === undefined) break;
      session.topicBag.delete(oldestTerm);
    }

    // 5. 批量读取本轮触及节点元数据（gn + echo_words 回补）
    const nodeMeta = new Map();
    if (graphDb && graphHealth.schemaReady) {
      for (const [sid, nidSet] of allTouchedBySid) {
        const nids = Array.from(nidSet);
        if (!nids.length) continue;
        const ph = nids.map(() => '?').join(',');
        try {
          const stmt = graphDb.prepare(
            'SELECT node_id, kind, session, seq, t_ms, calls FROM gn WHERE sid = ? AND node_id IN (' + ph + ')'
          );
          const rows = stmt.all.apply(stmt, [sid].concat(nids));
          for (const n of rows) {
            const nid = String(n.node_id);
            nodeMeta.set(nodeKeyOf(sid, nid), {
              sid,
              nodeId: nid,
              kind: String(n.kind || (nid.startsWith('s:') ? 'summary' : 'word')),
              session: String(n.session || ''),
              seq: Number(n.seq || 0),
              tMs: Number(n.t_ms || 0),
              calls: legacyFitness ? Number(n.calls || 0) : 0,
            });
          }
        } catch {}
      }
    }

    // 对图库未命中的词节点从 echo_words 补齐基础元数据
    const missingWordPairs = [];
    for (const hit of seedHits.values()) {
      if (!nodeMeta.has(hit.key)) {
        missingWordPairs.push({ sid: hit.sid, wordOrd: hit.wordOrd });
      }
    }
    if (missingWordPairs.length > 0 && hasMeta) {
      const wMeta = fetchWordMetaByPairs(metaDb, missingWordPairs);
      for (const [k, wm] of wMeta) {
        if (!nodeMeta.has(k)) {
          nodeMeta.set(k, {
            sid: wm.sid,
            nodeId: wm.nodeId,
            kind: 'word',
            session: wm.session,
            seq: wm.seq,
            tMs: wm.tMs,
            calls: 0,
          });
        }
      }
    }

    // 批量只读读取持久化软阻尼（兼容无 gdamp 表的旧库，绝不写库）
    const touchedPairsForDamp = [];
    for (const [sid, nidSet] of allTouchedBySid) {
      for (const nid of nidSet) touchedPairsForDamp.push({ sid, nodeId: nid });
    }
    const persistedDampMap = legacyFitness && graphDb && graphHealth.schemaReady
      ? readGraphDampingMap(graphDb, touchedPairsForDamp)
      : new Map();

    const resolveNodeDamping = (key) => {
      const memD = session.dampedNodes.has(key) ? session.dampedNodes.get(key) : 1.0;
      const dbRec = persistedDampMap.get(key);
      const dbD = dbRec ? dbRec.damping : 1.0;
      return Math.min(memD, dbD);
    };

    const ensureNodeActivation = (sid, nodeId, fallbackHit) => {
      const key = nodeKeyOf(sid, nodeId);
      let act = session.weights.get(key);
      const m = nodeMeta.get(key);
      const ns = nsMap.get(sid) || 'log';
      const curDamp = resolveNodeDamping(key);
      if (!act) {
        const sessName = m ? m.session : (fallbackHit ? fallbackHit.session : (nodeId.startsWith('mo:') ? 'mo_ledger' : ''));
        const seqNum = m ? m.seq : (fallbackHit ? fallbackHit.seq : (nodeId.startsWith('mo:') ? Number(nodeId.slice(3)) || 0 : 0));
        const kind = m ? m.kind : (nodeId.startsWith('mo:') ? 'mo' : (nodeId.startsWith('s:') ? 'summary' : 'word'));
        act = {
          key,
          sid,
          nodeId,
          ns,
          kind,
          session: sessName,
          seq: seqNum,
          ptr: makePtrFor(ns, nodeId, sessName, seqNum),
          tMs: m ? m.tMs : 0,
          calls: m ? m.calls : 0,
          damping: curDamp,
          ephemeralWeight: 0,
          turnsAccumulated: 0,
          lastActivatedTurn: 0,
          shiftedOut: false,
          matchedTerms: new Set(),
          matchedStrongEntities: new Set(),
          traces: [],
        };
        session.weights.set(key, act);
      } else {
        if (m) {
          // 同步最新 calls / tMs（例如上次采纳后 calls 已更新）
          act.calls = m.calls;
          if (m.tMs) act.tMs = m.tMs;
        }
        if (!(act.matchedTerms instanceof Set)) act.matchedTerms = new Set();
        if (!(act.matchedStrongEntities instanceof Set)) act.matchedStrongEntities = new Set();
        act.damping = curDamp;
      }
      return act;
    };

    // Dormant mass is useful to the inspector, but 1.5 * .35 = .525
    // already exceeds dwell's .50. On the first admitted seed or edge
    // in a new epoch, cold-start the evidence, keeping cooldown and damping.
    // A rejected edge must not revive a node or consume this transition.
    const acceptEvidence = (act, termList) => {
      if (act.shiftedOut) {
        act.ephemeralWeight = 0;
        act.turnsAccumulated = 0;
        act.traces = [];
        act.shiftedOut = false;
      }
      if (!Array.isArray(termList)) return;
      for (const t of termList) {
        if (!t) continue;
        act.matchedTerms.add(t);
        if (turnStrongEntityTokenSet.has(String(t).toLowerCase())) {
          act.matchedStrongEntities.add(String(t).toLowerCase());
        }
      }
    };

    const activatedThisTurn = new Set();
    const turnDeltaByKey = new Map();

    // 6. 注入本轮种子临时权重（受单轮最大增幅 maxTurnDelta / fastTrackMaxTurnDelta + 连续 IDF 缩放约束）
    for (const hit of seedHits.values()) {
      const act = ensureNodeActivation(hit.sid, hit.nodeId, hit);
      const matchedTerms = Array.from(hit.terms);
      acceptEvidence(act, matchedTerms);
      const hasStrongResonance = matchedTerms.length >= 2
        && matchedTerms.some((t) => turnStrongEntityTokenSet.has(String(t).toLowerCase()));
      const turnCap = hasStrongResonance ? cfg.fastTrackMaxTurnDelta : cfg.maxTurnDelta;
      const multiTermBonus = isLargeCorpus
        ? (1 + 0.28 * Math.min(3, matchedTerms.length - 1))
        : (1 + 0.15 * Math.min(2, matchedTerms.length - 1));
      const rawDelta = cfg.seedBoost * multiTermBonus * (hit.idfScale ?? 1.0);
      const delta = Math.min(turnCap, rawDelta);
      act.ephemeralWeight = round6(Math.min(cfg.maxWeight, act.ephemeralWeight + delta));
      turnDeltaByKey.set(act.key, (turnDeltaByKey.get(act.key) || 0) + delta);
      if (!activatedThisTurn.has(act.key)) {
        act.turnsAccumulated += 1;
        act.lastActivatedTurn = turn;
        activatedThisTurn.add(act.key);
      }
      appendTrace(act, {
        turn,
        hop: 0,
        nodeId: act.nodeId,
        ptr: act.ptr,
        kind: 'seed',
        fromSid: null,
        fromKey: null,
        fromNodeId: null,
        fromPtr: null,
        viaEdge: null,
        crossSession: false,
        crossPlatform: false,
        edgeWeight: 1.0,
        delta: round4(delta),
        terms: matchedTerms,
      });
    }

    // 7. 合并 1–2 跳扩散权重（共享同一单轮预算，斩断 2-hop 回声自激，并精确记录跨会话/跨平台溯源边）
    const allSpreadSteps = hop1Steps.concat(hop2Steps);
    if (allSpreadSteps.length > 0) {
      const byTarget = new Map();
      for (const st of allSpreadSteps) {
        // 斩断 2-hop 回声自激（双重护栏）
        if (st.hop === 2 && seedHits.has(st.toKey)) continue;
        if (!byTarget.has(st.toKey)) byTarget.set(st.toKey, []);
        byTarget.get(st.toKey).push(st);
      }
      for (const [toKey, list] of byTarget) {
        list.sort((a, b) => (a.hop - b.hop) || (b.rawDelta - a.rawDelta));
        const usedSoFar = turnDeltaByKey.get(toKey) || 0;
        const primaryStep = list[0];
        const isMoTarget = String(primaryStep.toNodeId || '').startsWith('mo:');
        const spreadCap = isMoTarget ? Math.max(cfg.maxSpreadPerTurn, cfg.fastTrackMaxTurnDelta) : cfg.maxSpreadPerTurn;
        const turnDeltaCap = isMoTarget ? cfg.fastTrackMaxTurnDelta : cfg.maxTurnDelta;
        let budgetLeft = Math.max(0, Math.min(spreadCap, turnDeltaCap - usedSoFar));
        const act = ensureNodeActivation(primaryStep.sid, primaryStep.toNodeId, null);
        let addedTotal = 0;
        const seenFromThisTurn = new Set();
        let acceptedEdges = 0;

        for (const st of list) {
          if (acceptedEdges >= 3 || budgetLeft <= 0.005) break;
          if (st.hop === 2 && seedHits.has(toKey)) continue;
          const pairSig = st.fromKey + '\u0000' + st.viaKind;
          if (seenFromThisTurn.has(pairSig)) continue;
          seenFromThisTurn.add(pairSig);

          const diminish = acceptedEdges === 0 ? 1.0 : (acceptedEdges === 1 ? 0.5 : 0.25);
          const applied = Math.min(budgetLeft, st.rawDelta * diminish);
          if (applied <= 0.005) continue;
          budgetLeft -= applied;
          addedTotal += applied;
          acceptedEdges += 1;
          acceptEvidence(act, st.terms);

          const fromAct = session.weights.get(st.fromKey) || session.traceArchive.get(st.fromKey);
          const fromMeta = nodeMeta.get(st.fromKey);
          const fromSid = st.fromSid || (fromAct ? fromAct.sid : st.sid);
          const fromSession = (fromAct && fromAct.session) || (fromMeta && fromMeta.session) || '';
          const fromPtr = fromAct
            ? fromAct.ptr
            : makePtrFor(nsMap.get(fromSid) || 'log', st.fromNodeId, fromSession, fromMeta ? fromMeta.seq : 0);
          const isCrossPlatform = Boolean(st.crossPlatform || (fromSid && fromSid !== act.sid));
          const isCrossSession = Boolean(
            isCrossPlatform
            || (fromSession && act.session && fromSession !== act.session)
            || st.viaKind === 'mo_anchor'
            || st.viaKind === 'semantic_bridge'
            || st.viaKind === 'co_entity'
          );

          appendTrace(act, {
            turn,
            hop: st.hop,
            nodeId: act.nodeId,
            ptr: act.ptr,
            kind: st.hop === 1 ? 'spread-1hop' : 'spread-2hop',
            fromSid,
            fromKey: st.fromKey,
            fromNodeId: st.fromNodeId,
            fromPtr,
            viaEdge: st.viaKind,
            crossSession: isCrossSession,
            crossPlatform: isCrossPlatform,
            edgeWeight: st.edgeWeight,
            delta: round4(applied),
            terms: st.terms,
          });
        }

        if (addedTotal > 0) {
          act.ephemeralWeight = round6(Math.min(cfg.maxWeight, act.ephemeralWeight + addedTotal));
          turnDeltaByKey.set(toKey, usedSoFar + addedTotal);
          if (!activatedThisTurn.has(act.key)) {
            act.turnsAccumulated += 1;
            act.lastActivatedTurn = turn;
            activatedThisTurn.add(act.key);
          }
        }
      }
    }

    // 8. 会话单表容量保护（超过 maxNodesPerSession 时淘汰权重最低节点）
    if (session.weights.size > cfg.maxNodesPerSession) {
      const sortedAll = Array.from(session.weights.values()).sort((a, b) => a.ephemeralWeight - b.ephemeralWeight);
      const excess = session.weights.size - cfg.maxNodesPerSession;
      for (let i = 0; i < excess; i += 1) {
        const drop = sortedAll[i];
        archiveForTrace(session, drop.key, drop);
        session.weights.delete(drop.key);
        reclaimedCount += 1;
        session.totalReclaimedNodes += 1;
      }
    }

    // 9. 计算候选热度榜与严格 Top-1 主动推送判决（软阻尼降低优先级但永不删节点）
    const ranked = Array.from(session.weights.values())
      .filter((act) => !act.shiftedOut)
      .map((act) => formatCandidate(act, session, tsNow))
      .sort((a, b) => {
        if (b.totalScore !== a.totalScore) return b.totalScore - a.totalScore;
        if (b.effectiveWeight !== a.effectiveWeight) return b.effectiveWeight - a.effectiveWeight;
        if (b.turnsAccumulated !== a.turnsAccumulated) return b.turnsAccumulated - a.turnsAccumulated;
        return a.nodeId.localeCompare(b.nodeId);
      });

    // Integrate I(query -> evidence) into the graph decoder, not its
    // persistent weights. History, cooldowns and stage thresholds stay intact.
    // Projection is bounded and read-only. An explicit contradiction cannot
    // self-promote as a direct fact by accumulating visits.
    const routed = evidenceRoute(opts);
    const answerSlot = routed === 'hybrid' ? null : compileDeliveryRequirement(text);
    if (hasMeta && ranked.length && routed !== 'hybrid') {
      const q = compileEvidenceQuery(text, {}, opts);
      const head = ranked.slice(0, Math.min(12, Math.max(6, cfg.topCandidatesLimit)));
      const fragmentChars = answerSlot?.kind === 'open' ? LONG_EVIDENCE_CHARS : 480;
      const fragments = fetchSnippetsForNodes(metaDb, head, Math.min(1200, Math.max(cfg.snippetMaxChars, fragmentChars)));
      const selectors=compileSelectors(text);
      const speakers = speakerEvidence(text,head.map(c=>fragments.get(c.key)));
      const localQuestion=compileLocalQuestion(text);
      const bindings=new Set();
      let unresolved=false;
      for (const [index,c] of head.entries()) {
        const fragment = fragments.get(c.key);
        if (!fragment || isRuntimeInjectionText(fragment) || isInjectedText(fragment)) continue;
        const e = assessEvidence(q, fragment);
        const multiplier = e.typed > 0 && !q.historical
          ? directionalAdjustment(e)
          : 1 + e.support * 0.20;
        c.directedSupport = round6(e.support);
        // Both the short MCP delta and the larger host block must carry
        // the supporting value. Hidden text cannot authorize a delivery.
        const limit=Math.min(cfg.snippetMaxChars,HMM_DELTA_CHARS,HMM_BLOCK_CHARS);
        const check=inspectExcerpt(localQuestion,fragment,limit);
        if(check.state==='supported'){
          c.verifiedExcerpt=check.excerpt;
          if(check.binding)bindings.add(check.binding);
        }else if(check.state==='advisory'){
          c.answerCaution=check.reason;
        }else if(check.state!=='ordinary'){
          c.missingAnswerKind=check.reason;
          if(check.state==='conflict')unresolved=true;
        }
        const visible = c.verifiedExcerpt || fragment.slice(0,limit);
        if (missingDeliveryEvidence(answerSlot, visible, {sourceLength:fragment.length})) {
          c.missingAnswerKind = answerSlot.kind;
        }
        c.directedContradiction = (!q.historical && e.contradiction && e.correction === 0)
          || conflictingSpeaker([speakers[index]]) || Boolean(checkSelectors(selectors,{text:fragment,ptr:c.ptr})?.conflict);
        c.totalScore = round6(c.totalScore * multiplier);
      }
      if(unresolved || bindings.size>1) for(const c of head)c.directedContradiction=true;
      head.sort((a,b)=>b.totalScore-a.totalScore||b.effectiveWeight-a.effectiveWeight
        || b.turnsAccumulated-a.turnsAccumulated || a.key.localeCompare(b.key));
      ranked.splice(0, head.length, ...head);
    }

    const topCandidates = ranked.slice(0, cfg.topCandidatesLimit).map((c) => ({
      nodeId: c.nodeId,
      sid: c.sid,
      session: c.session,
      seq: c.seq,
      ptr: c.ptr,
      kind: c.kind,
      ephemeralWeight: c.ephemeralWeight,
      effectiveWeight: c.effectiveWeight,
      damping: c.damping,
      baseScore: c.baseScore,
      totalScore: c.totalScore,
      ...(c.directedSupport != null ? {directedSupport:c.directedSupport, directedContradiction:c.directedContradiction} : {}),
      ...(c.missingAnswerKind ? {missingAnswerKind:c.missingAnswerKind} : {}),
      ...(c.answerCaution ? {answerCaution:c.answerCaution} : {}),
      turnsAccumulated: c.turnsAccumulated,
      cooledDown: c.cooledDown,
    }));

    // 9b. 每个活跃会话的动态推理链窗口 5 态决策：
    //   observing（未达阈值）→ loaded（首次装载最强链条）→ held（话题维持中静默驻留、绝不重复注入）
    //   → updated（显式 milestone / 跃迁更高权新证据 / 权重净增达 milestoneDeltaThreshold）→ unloaded（话题切换卸载）
    let pushed = null;
    let chainAction = 'observing';
    let shouldDeliver = false;
    let updateReason = null;
    let triggerTrack = null;

    const recordPushForSession = (cand, nextChainId, nextStageVersion, actionName, sourceTermsList, track = 'dwell') => {
      session.pushedCooldown.set(cand.key, turn);
      session.pushedCooldown.set('ptr:' + cand.ptr, turn);
      session.totalPushes += 1;
      const p = hydratePushForCandidate(session, cand, metaDb, tsNow, turn, {
        chainId: nextChainId,
        stageVersion: nextStageVersion,
        chainAction: actionName,
        triggerTrack: track,
      });
      session.lastPushed = p;
      session.pushHistory.push(p);
      if (session.pushHistory.length > cfg.maxPushHistory) {
        session.pushHistory.splice(0, session.pushHistory.length - cfg.maxPushHistory);
      }
      const prevDeliveredCount = session.activeChain ? session.activeChain.deliveredCount : 0;
      const prevLoadedAtTurn = session.activeChain && actionName === 'updated' ? session.activeChain.loadedAtTurn : turn;
      const prevLoadedAt = session.activeChain && actionName === 'updated' ? session.activeChain.loadedAt : p.pushedAt;
      session.activeChain = {
        chainId: nextChainId,
        topicEpoch: session.topicEpoch,
        stageVersion: nextStageVersion,
        triggerTrack: track,
        primaryNodeId: cand.nodeId,
        primaryPtr: cand.ptr,
        primarySid: cand.sid,
        primarySession: cand.session,
        primarySeq: cand.seq,
        loadedWeight: cand.effectiveWeight,
        currentWeight: cand.effectiveWeight,
        damping: cand.damping,
        totalScore: cand.totalScore,
        turnsAccumulated: cand.turnsAccumulated,
        crossSession: p.crossSession,
        crossPlatform: p.crossPlatform,
        viaEdges: p.viaEdges,
        loadedAtTurn: prevLoadedAtTurn,
        lastUpdatedTurn: turn,
        turnsHeld: 0,
        ignoredStreak: session.ignoreStreaks.get(cand.key) || 0,
        adoptedCount: 0,
        snippet: p.snippet,
        ...(p.answerCaution ? {answerCaution:p.answerCaution} : {}),
        reasoningTrace: p.reasoningTrace,
        sourceTerms: sourceTermsList,
        deliveredCount: prevDeliveredCount + 1,
        loadedAt: prevLoadedAt,
        updatedAt: p.pushedAt,
      };
      return p;
    };

    // 第 4 层：推送终审“宁缺毋滥”守卫（净度守卫：拒绝非 dialogue/注入/[TOOL_REF/批量模板；大库校验多词/强实体/真实重叠/时效性）
    const snippetAuditCache = new Map();
    const wordAuditCache = new Map();
    let batchTemplateSigs = null;
    const ensureBatchTemplateSigs = () => {
      if (batchTemplateSigs === null) {
        batchTemplateSigs = hasMeta
          ? loadBatchTemplateSignatures(metaDb, { echoSourceId: echoSourceId ? String(echoSourceId) : null })
          : new Set();
      }
      return batchTemplateSigs;
    };
    const readWordAuditRow = (sid, nodeId) => {
      const cacheKey = nodeKeyOf(sid, nodeId);
      if (wordAuditCache.has(cacheKey)) return wordAuditCache.get(cacheKey);
      let row = null;
      if (hasMeta && String(nodeId || '').startsWith('w:')) {
        const ord = Number(String(nodeId).slice(2));
        if (Number.isInteger(ord) && ord >= 0) {
          try {
            const cols = corpusStats.hasContentClass
              ? 'content_class, substr(text, 1, 1200) AS text_head'
              : 'substr(text, 1, 1200) AS text_head';
            row = metaDb.prepare('SELECT ' + cols + ' FROM echo_words WHERE echo_source_id = ? AND word_ord = ?').get(sid, ord) || null;
          } catch { row = null; }
        }
      }
      wordAuditCache.set(cacheKey, row);
      return row;
    };
    const isDirtyNoiseText = (rawStr, seqVal, kindVal) => {
      const s = String(rawStr || '');
      if (!s) return false;
      if (isRuntimeInjectionText(s) || isInjectedText(s)) return true;
      if (TOOL_REF_RE.test(s.trimStart()) || s.includes('[TOOL_REF')) return true;
      const sigs = ensureBatchTemplateSigs();
      if (sigs && sigs.size > 0 && isBatchTemplateItem({ seq: seqVal, text: s, kind: kindVal }, sigs)) return true;
      return false;
    };

    const verifyPushCandidate = (cand) => {
      if (!cand || cand.directedContradiction || cand.missingAnswerKind || !isCurrentLedgerNode(metaDb, cand.nodeId)) return false;
      // A weak unverified tail cannot bypass the bounded evidence checks.
      if (hasMeta && routed !== 'hybrid' && cand.directedSupport == null) return false;
      // ② 排除当前会话自身
      if (curSessionNorm && cand.session && normalizeSessionIdForCompare(cand.session) === curSessionNorm) {
        return false;
      }
      const act = session.weights.get(cand.key);
      if (!act) return false;

      // 净度守卫（无论大小库一律拦截非 dialogue、注入块、[TOOL_REF 与批量模板）
      if (hasMeta && cand.kind === 'word' && String(cand.nodeId || '').startsWith('w:')) {
        const auditRow = readWordAuditRow(cand.sid, cand.nodeId);
        if (!auditRow) return false;
        {
          if (corpusStats.hasContentClass && auditRow.content_class && auditRow.content_class !== 'dialogue') {
            return false;
          }
          if (auditRow.text_head && isDirtyNoiseText(auditRow.text_head, cand.seq, cand.kind)) {
            return false;
          }
        }
      }

      if (!isLargeCorpus) {
        if (hasMeta) {
          let snip = snippetAuditCache.get(cand.key);
          if (snip === undefined) {
            const sm = fetchSnippetsForNodes(metaDb, [{ sid: cand.sid, nodeId: cand.nodeId }], cfg.snippetMaxChars);
            snip = sm.get(cand.key) || '';
            snippetAuditCache.set(cand.key, snip);
          }
          if (snip && isDirtyNoiseText(snip, cand.seq, cand.kind)) return false;
        }
        return true;
      }

      // ④ 时效性：最近 1 轮内被真实激活，绝不推送沉睡老节点
      if ((turn - (act.lastActivatedTurn || 0)) > 1) return false;

      // ① 有效命中词项数 >= 2，或命中强专有实体且 >= 1，或为 mo 恒星锚点
      const mTermsCount = act.matchedTerms instanceof Set ? act.matchedTerms.size : 0;
      const mStrongCount = act.matchedStrongEntities instanceof Set ? act.matchedStrongEntities.size : 0;
      if (cand.kind !== 'mo' && mTermsCount < 2 && !(mTermsCount >= 1 && mStrongCount >= 1)) {
        return false;
      }

      // ③ 取回原文 snippet 验证长度 >= 20、非注入/模板、且与当前 topicBag / 强实体存在真实重叠
      if (!hasMeta) return false;
      let snip = snippetAuditCache.get(cand.key);
      if (snip === undefined) {
        const sm = fetchSnippetsForNodes(metaDb, [{ sid: cand.sid, nodeId: cand.nodeId }], cfg.snippetMaxChars);
        snip = sm.get(cand.key) || '';
        snippetAuditCache.set(cand.key, snip);
      }
      const cleanSnip = String(snip || '').trim();
      if (cleanSnip.length < 20) return false;
      if (isDirtyNoiseText(cleanSnip, cand.seq, cand.kind)) return false;

      const snipEntities = extractStrongEntities(cleanSnip, { maxEntities: 24 });
      const hasEntityOverlap = snipEntities.some((e) => session.topicStrongEntities.has(e));
      if (hasEntityOverlap) return true;

      const snipTerms = extractTopicTerms(cleanSnip, { filterGeneric: true, maxTerms: 48 });
      let termOverlapCount = 0;
      for (const st of snipTerms) {
        if (session.topicBag.has(st)) termOverlapCount += 1;
      }
      if (termOverlapCount >= 2) return true;
      if (termOverlapCount >= 1 && mTermsCount >= 2) return true;
      if (cand.kind === 'mo' && termOverlapCount >= 1) return true;
      return false;
    };

    // v4.2.9 双轨触发判定（均须通过 verifyPushCandidate 与 cooldownTurns: 4）：
    //   轨 A (dwell):      effectiveWeight >= pushThreshold (0.50) && turnsAccumulated >= minTurnsForPush (2)
    //   轨 B (fast-track): (effectiveWeight >= fastTrackThreshold (0.44) && matchedTerms.size >= 2 && matchedStrongEntities.size >= 1)
    //                      || (kind === 'mo' && effectiveWeight >= 0.38)
    // A new explicit contradiction, a deleted primary word or a new
    // content class retires a resident slot before a milestone can reuse it.
    if (session.activeChain && hasMeta) {
      const active = session.activeChain;
      const key = nodeKeyOf(active.primarySid, active.primaryNodeId);
      const resident = ranked.find(c=>c.key===key);
      let revoked = Boolean(resident?.directedContradiction || resident?.missingAnswerKind);
      // Do not recycle a previous answer if the requested value changed,
      // including resident sources outside the current verification window.
      if (answerSlot && resident?.directedSupport == null) revoked = true;
      // A stable pointer can carry several phases. A new excerpt verified
      // elsewhere on the page does not validate the previously resident one.
      if (resident?.verifiedExcerpt && active.snippet !== resident.verifiedExcerpt) revoked = true;
      // A cached excerpt cannot silently inherit a new qualification. Retire
      // the former interpretation without invalidating the indexed original.
      const qualifyAgain=Boolean(resident?.answerCaution && resident.answerCaution!==active.answerCaution);
      if (String(active.primaryNodeId).startsWith('w:')) {
        const row = readWordAuditRow(active.primarySid,active.primaryNodeId);
        revoked ||= !row || (row.content_class && row.content_class!=='dialogue')
          || isDirtyNoiseText(row.text_head,active.primarySeq,'word');
      }
      if (revoked || qualifyAgain) {
        unloadedChain = {
          chainId:active.chainId, stageVersion:active.stageVersion, primaryPtr:active.primaryPtr,
          primaryNodeId:active.primaryNodeId, turnsHeld:active.turnsHeld, unloadedAtTurn:turn,
          unloadedAt:new Date(tsNow).toISOString(), reason:revoked?'evidence-revoked':'evidence-qualification',
        };
        session.lastUnloadedChain=unloadedChain;
        session.activeChain=null;
        if(revoked)session.weights.delete(key);
      }
    }

    const evaluateTriggerTrack = (cand) => {
      if (!cand || cand.cooledDown) return null;
      const act = session.weights.get(cand.key);
      if (!act) return null;
      if (cand.effectiveWeight >= cfg.pushThreshold && cand.turnsAccumulated >= cfg.minTurnsForPush) {
        return 'dwell';
      }
      // 刚因切话题卸载旧链的当轮，优先干净落回 unloaded 态；显式关闭 fast-track 时直接跳过轨 B
      if (unloadedChain || cfg.enableFastTrack === false) return null;
      const mTerms = act.matchedTerms instanceof Set ? act.matchedTerms.size : 0;
      const mStrong = act.matchedStrongEntities instanceof Set ? act.matchedStrongEntities.size : 0;
      const moThresh = Number.isFinite(cfg.fastTrackMoThreshold) ? cfg.fastTrackMoThreshold : 0.38;
      if (
        (cand.effectiveWeight >= cfg.fastTrackThreshold && mTerms >= 2 && mStrong >= 1)
        || (cand.kind === 'mo' && cand.effectiveWeight >= moThresh)
      ) {
        return 'fast-track';
      }
      return null;
    };

    if (!session.activeChain) {
      let best = null;
      let bestTrack = null;
      for (const c of ranked) {
        const track = evaluateTriggerTrack(c);
        if (!track) continue;
        if (!verifyPushCandidate(c)) continue;
        best = c;
        bestTrack = track;
        break;
      }
      if (best) {
        chainAction = 'loaded';
        shouldDeliver = true;
        triggerTrack = bestTrack;
        updateReason = bestTrack === 'fast-track' ? 'fast-track-resonance' : 'threshold-reached';
        const chainId = `chain-e${session.topicEpoch}-${best.nodeId}`;
        pushed = recordPushForSession(best, chainId, 1, 'loaded', Array.from(new Set(terms)).slice(0, 12), bestTrack);
      } else if (unloadedChain) {
        chainAction = 'unloaded';
        shouldDeliver = false;
      } else {
        chainAction = 'observing';
        shouldDeliver = false;
      }
    } else {
      // 话题维持中且已装载 activeChain：仅在阶段性成果 / 显著演进时动态更新，否则保持静默驻留（held，零重复注入！）
      const curChain = session.activeChain;
      const curKey = nodeKeyOf(curChain.primarySid, curChain.primaryNodeId);
      const curCand = ranked.find((c) => c.key === curKey) || null;
      const curWeight = curCand
        ? curCand.effectiveWeight
        : round6((session.weights.get(curKey) && session.weights.get(curKey).ephemeralWeight * (session.weights.get(curKey).damping ?? 1.0)) || 0);
      const curTotalScore = curCand ? curCand.totalScore : curWeight;
      curChain.currentWeight = curWeight;
      const weightDelta = round6(curWeight - curChain.loadedWeight);

      let altBest = null;
      let altBestTrack = null;
      for (const c of ranked) {
        if (c.key === curKey) continue;
        const track = evaluateTriggerTrack(c);
        if (!track) continue;
        if (!verifyPushCandidate(c)) continue;
        altBest = c;
        altBestTrack = track;
        break;
      }

      let updateTarget = null;
      let updateTrack = curChain.triggerTrack || 'dwell';
      if (milestone === true) {
        if (altBest && altBest.totalScore >= curTotalScore) {
          updateTarget = altBest;
          updateTrack = altBestTrack || 'dwell';
          updateReason = 'explicit-milestone-promoted';
        } else if (curCand && verifyPushCandidate(curCand)) {
          updateTarget = curCand;
          updateReason = 'explicit-milestone';
        } else {
          const topValid = ranked.find((c) => verifyPushCandidate(c)) || null;
          if (topValid) {
            updateTarget = topValid;
            updateReason = 'explicit-milestone-top';
          }
        }
      } else if (altBest && altBest.totalScore >= round6(curTotalScore + cfg.chainSwitchMargin)) {
        updateTarget = altBest;
        updateTrack = altBestTrack || 'dwell';
        updateReason = 'stronger-node-promotion';
      } else if (curCand && !curCand.cooledDown && curWeight >= cfg.pushThreshold && weightDelta >= cfg.milestoneDeltaThreshold && verifyPushCandidate(curCand)) {
        updateTarget = curCand;
        updateReason = 'weight-milestone-delta';
      }

      if (updateTarget) {
        chainAction = 'updated';
        shouldDeliver = true;
        triggerTrack = updateTrack;
        const nextStage = curChain.stageVersion + 1;
        const mergedTerms = Array.from(new Set([...(curChain.sourceTerms || []), ...terms])).slice(0, 16);
        pushed = recordPushForSession(updateTarget, curChain.chainId, nextStage, 'updated', mergedTerms, updateTrack);
      } else {
        // 维持期间绝不反复重复注入：保持 activeChain 原文本与版本稳定驻留！
        chainAction = 'held';
        shouldDeliver = false;
        triggerTrack = curChain.triggerTrack || null;
        pushed = null;
        curChain.turnsHeld += 1;
      }
    }

    session.windowState = chainAction;

    return {
      ok: true,
      sessionId: session.sessionId,
      host: session.host,
      workspace: session.workspace,
      turn,
      terms,
      topicEpoch: session.topicEpoch,
      topicShifted,
      ...(resetReason ? { resetReason } : {}),
      topicSimilarity: round4(simInfo.similarity),
      subgraphOverlap: round4(subgraphOverlap),
      reclaimedCount,
      activeNodeCount: session.weights.size,
      graphReady: graphHealth.ready,
      ...(hasMeta ? {} : { degraded: 'meta-unavailable' }),
      windowState: session.windowState,
      chainAction,
      triggerTrack,
      shouldDeliver,
      stageVersion: session.activeChain ? session.activeChain.stageVersion : 0,
      updateReason,
      activeChain: snapshotActiveChain(session.activeChain),
      unloadedChain,
      topCandidates,
      pushed,
      ms: Date.now() - t0,
    };
  }

  function getSessionState(sessionId, nowMs = Date.now()) {
    const id = String(sessionId == null ? '' : sessionId).trim() || 'default';
    const session = sessions.get(id);
    if (!session) {
      return {
        exists: false,
        sessionId: id,
        host: null,
        workspace: null,
        turn: 0,
        topicEpoch: 0,
        topicShifts: 0,
        totalPushes: 0,
        totalAcks: 0,
        totalReclaimedNodes: 0,
        windowState: 'observing',
        stageVersion: 0,
        activeChain: null,
        lastUnloadedChain: null,
        deliveryHistory: [],
        activeTopicTerms: [],
        activeNodeCount: 0,
        hotNodes: [],
        lastPushed: null,
        pushHistory: [],
        lastActiveAt: null,
      };
    }

    const tsNow = Number.isFinite(Number(nowMs)) ? Number(nowMs) : Date.now();
    const hotNodes = Array.from(session.weights.values())
      .map((act) => formatCandidate(act, session, tsNow))
      .sort((a, b) => b.totalScore - a.totalScore)
      .slice(0, 12)
      .map((c) => ({
        nodeId: c.nodeId,
        sid: c.sid,
        session: c.session,
        seq: c.seq,
        ptr: c.ptr,
        kind: c.kind,
        ephemeralWeight: c.ephemeralWeight,
        baseScore: c.baseScore,
        totalScore: c.totalScore,
        turnsAccumulated: c.turnsAccumulated,
        shiftedOut: c.shiftedOut,
        cooledDown: c.cooledDown,
      }));

    return {
      exists: true,
      sessionId: session.sessionId,
      host: session.host,
      workspace: session.workspace,
      turn: session.turn,
      topicEpoch: session.topicEpoch,
      topicShifts: session.topicShifts,
      totalPushes: session.totalPushes,
      totalAcks: session.totalAcks,
      totalReclaimedNodes: session.totalReclaimedNodes,
      windowState: session.windowState,
      stageVersion: session.activeChain ? session.activeChain.stageVersion : 0,
      activeChain: snapshotActiveChain(session.activeChain),
      lastUnloadedChain: session.lastUnloadedChain ? { ...session.lastUnloadedChain } : null,
      deliveryHistory: session.deliveryHistory.slice(-cfg.maxDeliveryHistory),
      activeTopicTerms: Array.from(session.topicBag.keys()),
      activeNodeCount: session.weights.size,
      hotNodes,
      lastPushed: session.lastPushed,
      pushHistory: session.pushHistory.slice(-5),
      lastActiveAt: new Date(session.lastActiveAt).toISOString(),
    };
  }

  function getActiveChain(sessionId) {
    const id = String(sessionId == null ? '' : sessionId).trim() || 'default';
    const session = sessions.get(id);
    return session ? snapshotActiveChain(session.activeChain) : null;
  }

  function setSessionMeta(sessionId, { host, workspace } = {}, nowMs = Date.now()) {
    const tsNow = Number.isFinite(Number(nowMs)) ? Number(nowMs) : Date.now();
    const session = touchSession(sessionId, tsNow);
    if (host !== undefined && host !== null && String(host).trim()) session.host = String(host).trim();
    if (workspace !== undefined && workspace !== null && String(workspace).trim()) session.workspace = String(workspace).trim();
    return { sessionId: session.sessionId, host: session.host, workspace: session.workspace };
  }

  function recordDelivery(sessionId, deliveryRecord = {}, nowMs = Date.now()) {
    const tsNow = Number.isFinite(Number(nowMs)) ? Number(nowMs) : Date.now();
    const session = touchSession(sessionId, tsNow);
    const entry = {
      ...deliveryRecord,
      recordedAt: deliveryRecord.recordedAt || new Date(tsNow).toISOString(),
    };
    session.deliveryHistory.push(entry);
    if (session.deliveryHistory.length > cfg.maxDeliveryHistory) {
      session.deliveryHistory.splice(0, session.deliveryHistory.length - cfg.maxDeliveryHistory);
    }
    return entry;
  }

  function getEphemeralWeightsMap(sessionId) {
    const out = new Map();
    const id = String(sessionId == null ? '' : sessionId).trim();
    if (!id) return out;
    const session = sessions.get(id);
    if (!session) return out;
    for (const [k, act] of session.weights) {
      if (!act.shiftedOut && act.ephemeralWeight > 0) {
        out.set(k, act.ephemeralWeight);
      }
    }
    return out;
  }

  function listSessions() {
    const items = [];
    for (const s of sessions.values()) {
      items.push({
        sessionId: s.sessionId,
        host: s.host,
        workspace: s.workspace,
        turn: s.turn,
        topicEpoch: s.topicEpoch,
        topicShifts: s.topicShifts,
        totalPushes: s.totalPushes,
        totalAcks: s.totalAcks,
        totalReclaimedNodes: s.totalReclaimedNodes,
        windowState: s.windowState,
        stageVersion: s.activeChain ? s.activeChain.stageVersion : 0,
        activeChain: snapshotActiveChain(s.activeChain),
        deliveryHistory: s.deliveryHistory.slice(-5),
        activeNodeCount: s.weights.size,
        activeTopicTerms: Array.from(s.topicBag.keys()).slice(0, 10),
        lastPushedPtr: s.lastPushed ? s.lastPushed.ptr : null,
        lastActiveAt: new Date(s.lastActiveAt).toISOString(),
      });
    }
    items.sort((a, b) => Date.parse(b.lastActiveAt) - Date.parse(a.lastActiveAt));
    return {
      ok: true,
      count: items.length,
      maxSessions: cfg.maxSessions,
      sessions: items,
    };
  }

  function acknowledgePush({ sessionId = null, ptr = null, nodeId = null, sid = null, graphDb = null, metaDb = null, verifiedHumanAction = false } = {}) {
    const s = sessionId ? sessions.get(String(sessionId).trim()) : null;
    let resolvedSid = sid ? String(sid).trim() : '';
    let resolvedNodeId = nodeId ? String(nodeId).trim() : '';
    let resolvedPtr = ptr ? String(ptr).trim() : '';

    // 1. 优先从会话历史或活跃节点补全 (sid, nodeId)
    if ((!resolvedSid || !resolvedNodeId) && s) {
      if (resolvedPtr) {
        const hist = [...s.pushHistory].reverse().find((h) => h.ptr === resolvedPtr);
        if (hist) {
          resolvedSid = resolvedSid || hist.sid;
          resolvedNodeId = resolvedNodeId || hist.nodeId;
        }
        if (!resolvedSid || !resolvedNodeId) {
          for (const act of s.weights.values()) {
            if (act.ptr === resolvedPtr) {
              resolvedSid = resolvedSid || act.sid;
              resolvedNodeId = resolvedNodeId || act.nodeId;
              break;
            }
          }
        }
      } else if (s.lastPushed) {
        resolvedSid = resolvedSid || s.lastPushed.sid;
        resolvedNodeId = resolvedNodeId || s.lastPushed.nodeId;
        resolvedPtr = resolvedPtr || s.lastPushed.ptr;
      }
    }

    // 2. 若仍缺 (sid, nodeId) 但给了 ptr 且 metaDb 可用，从主库只读反查门牌对应图节点
    if ((!resolvedSid || !resolvedNodeId) && resolvedPtr && metaDb) {
      const looked = resolvePtrToGraphNode(metaDb, resolvedPtr, resolvedSid || null);
      if (looked) {
        resolvedSid = resolvedSid || looked.sid;
        resolvedNodeId = resolvedNodeId || looked.nodeId;
      }
    }

    if (!resolvedSid || !resolvedNodeId) {
      return {
        ok: false,
        code: 'ACK_TARGET_NOT_FOUND',
        updated: 0,
        sessionId: s ? s.sessionId : (sessionId || null),
        ptr: resolvedPtr || null,
        error: '无法解析要采纳确认的图节点（请提供 sid + nodeId 或有效的 ptr）',
      };
    }

    if (verifiedHumanAction !== true) {
      return { ok: true, diagnosticOnly: true, acknowledged: false, updated: 0,
        sessionId: s?.sessionId || sessionId, sid: resolvedSid, nodeId: resolvedNodeId, ptr: resolvedPtr || null };
    }
    const ackRes = ackGraphCalls(graphDb, resolvedSid, [resolvedNodeId], { verifiedHumanAction: true });
    if (s && ackRes.ok) {
      s.totalAcks += 1;
      const nowIso = new Date().toISOString();
      for (const h of s.pushHistory) {
        if ((resolvedPtr && h.ptr === resolvedPtr) || (h.sid === resolvedSid && h.nodeId === resolvedNodeId)) {
          h.acknowledged = true;
          h.acknowledgedAt = nowIso;
        }
      }
      const nk = nodeKeyOf(resolvedSid, resolvedNodeId);
      const act = s.weights.get(nk);
      if (act && ackRes.updated > 0) {
        act.calls += 1;
        act.damping = 1.0;
      }
      s.ignoreStreaks.delete(nk);
      s.dampedNodes.delete(nk);
    }
    if (graphDb && ackRes.updated > 0) {
      try {
        const dampRes = recordGraphNoiseDamping(graphDb, { sid: resolvedSid, nodeId: resolvedNodeId, reset: true });
        if (dampRes && dampRes.ok === false && !ackRes.dampingResetWarning) {
          ackRes.dampingResetWarning = dampRes.error || dampRes.code || 'damping_reset_failed';
        }
      } catch (err) {
        ackRes.dampingResetWarning = String((err && err.message) || err);
      }
    }

    return {
      ok: ackRes.ok,
      code: ackRes.code || null,
      acknowledged: Boolean(ackRes.ok && ackRes.updated > 0),
      updated: ackRes.updated,
      sid: resolvedSid,
      nodeId: resolvedNodeId,
      ptr: resolvedPtr || null,
      sessionId: s ? s.sessionId : (sessionId || null),
      ...(ackRes.error ? { error: ackRes.error } : {}),
      ...(ackRes.dampingResetWarning ? { dampingResetWarning: ackRes.dampingResetWarning } : {}),
    };
  }

  /** Assistant text produces diagnostics. Verified human actions may update graph state. */
  function evaluateImplicitAdoption({
    sessionId,
    assistantText,
    graphDb = null,
    readonly = false,
    verifiedHumanAction = false,
    edgeReinforceDelta = 0.05,
    ignoreThreshold = 3,
    nowMs = Date.now(),
  } = {}) {
    const id = String(sessionId == null ? '' : sessionId).trim() || 'default';
    const session = sessions.get(id);
    if (!session || !session.activeChain) {
      return {
        ok: true,
        evaluated: false,
        diagnosticOnly: verifiedHumanAction !== true || readonly,
        sessionId: id,
        outcome: 'no-active-chain',
        adopted: false,
        damped: false,
        ignoredStreak: 0,
        damping: 1.0,
      };
    }

    const chain = session.activeChain;
    const nodeKey = nodeKeyOf(chain.primarySid, chain.primaryNodeId);
    const reply = String(assistantText == null ? '' : assistantText).trim();
    const threshold = Number.isFinite(Number(ignoreThreshold)) && Number(ignoreThreshold) >= 1
      ? Math.floor(Number(ignoreThreshold))
      : 3;

    // 1. 收集当前 activeChain 的可核验信号
    let matchedReason = null;
    const matchedSignals = [];

    if (reply) {
      // 信号 A：显式引用 primaryPtr 或 primaryNodeId
      if (chain.primaryPtr && reply.includes(chain.primaryPtr)) {
        matchedReason = 'primary-ptr';
        matchedSignals.push(chain.primaryPtr);
      } else if (chain.primaryNodeId && chain.primaryNodeId.length >= 4 && reply.includes(chain.primaryNodeId)) {
        matchedReason = 'primary-ptr';
        matchedSignals.push(chain.primaryNodeId);
      }

      // 信号 B：显式引用来源会话名 primarySession（排除通用名 mo_ledger）
      if (!matchedReason && chain.primarySession && chain.primarySession !== 'mo_ledger' && chain.primarySession.length >= 4) {
        if (reply.includes(chain.primarySession)) {
          matchedReason = 'primary-session';
          matchedSignals.push(chain.primarySession);
        }
      }

      // 信号 C：高重叠关键工程实体 / 高区分度主题词（仅使用 chain.snippet 独有词/实体，排除 chain.sourceTerms 与当前用户问句词，杜绝假阳性）
      if (!matchedReason) {
        const snippetOnly = String(chain.snippet || '');
        const excludeTerms = new Set([
          ...(Array.isArray(chain.sourceTerms) ? chain.sourceTerms : []),
          ...(session.lastUserTerms instanceof Set ? session.lastUserTerms : []),
        ]);
        const excludeEntities = new Set(session.lastUserEntities instanceof Set ? session.lastUserEntities : []);

        const chainEntities = new Set(
          extractStrongEntities(snippetOnly, { maxEntities: 24 }).filter((e) => !excludeEntities.has(e))
        );
        const replyEntities = extractStrongEntities(reply, { maxEntities: 24 });
        const sharedEntities = replyEntities.filter((e) => chainEntities.has(e));

        if (
          sharedEntities.length >= 2
          || (sharedEntities.length === 1 && chainEntities.size > 0 && chainEntities.size <= 2)
        ) {
          matchedReason = 'entity-overlap';
          matchedSignals.push(...sharedEntities.slice(0, 6));
        } else {
          // 中文场景降级到高区分度主题词高重叠检测（仅取 snippet 独有非泛词，严禁混入 sourceTerms）
          const chainTermSet = new Set(
            extractTopicTerms(snippetOnly, { maxTerms: 24, filterGeneric: true }).filter((t) => !excludeTerms.has(t))
          );
          if (chainTermSet.size > 0) {
            const replyTerms = extractTopicTerms(reply, { maxTerms: 32, filterGeneric: true });
            const sim = computeTopicSimilarity(replyTerms, chainTermSet);
            if (sim.sharedTerms.length >= 3 && sim.overlap >= 0.35) {
              matchedReason = 'entity-overlap';
              matchedSignals.push(...sim.sharedTerms.slice(0, 6));
            }
          }
        }
      }
    }

    if (verifiedHumanAction !== true || readonly) {
      return {
        ok: true,
        evaluated: true,
        diagnosticOnly: true,
        sessionId: id,
        outcome: matchedReason ? 'adopted' : 'ignored',
        adopted: Boolean(matchedReason),
        damped: false,
        callsUpdated: 0,
        edgesReinforced: 0,
        persistedDamping: false,
        ignoredStreak: session.ignoreStreaks.get(nodeKey) || 0,
        damping: session.dampedNodes.get(nodeKey) ?? 1,
        reason: matchedReason,
        matchedSignals,
        chainId: chain.chainId,
        primaryPtr: chain.primaryPtr,
        sid: chain.primarySid,
        nodeId: chain.primaryNodeId,
      };
    }

    // 2. 命中隐式采纳 → 正反馈（calls + 1 + 强化推理链边权 + 解除软阻尼）
    if (matchedReason) {
      session.ignoreStreaks.set(nodeKey, 0);
      session.dampedNodes.delete(nodeKey);
      chain.ignoredStreak = 0;
      chain.adoptedCount = (chain.adoptedCount || 0) + 1;
      chain.damping = 1.0;
      session.totalAcks += 1;

      const act = session.weights.get(nodeKey);
      if (act) {
        act.calls += 1;
        act.damping = 1.0;
      }

      let callsUpdated = 0;
      let edgesReinforced = 0;
      let persistCode = null;
      if (!readonly && graphDb) {
        const ackRes = ackGraphCalls(graphDb, chain.primarySid, [chain.primaryNodeId], { verifiedHumanAction: true });
        if (ackRes.ok) callsUpdated = ackRes.updated;
        else persistCode = ackRes.code || 'GRAPH_ACK_FAILED';

        const traceEdges = [];
        if (Array.isArray(chain.reasoningTrace)) {
          for (const st of chain.reasoningTrace) {
            if (!st || !st.fromNodeId || !st.viaEdge) continue;
            traceEdges.push({
              srcSid: st.fromSid || st.sid || chain.primarySid,
              srcNodeId: st.fromNodeId,
              dstSid: st.sid || chain.primarySid,
              dstNodeId: st.nodeId,
              kind: st.viaEdge,
            });
          }
        }
        if (traceEdges.length > 0) {
          const rf = reinforceGraphEdges(graphDb, traceEdges, { delta: edgeReinforceDelta, maxWeight: 1.0 });
          if (rf.ok) edgesReinforced = rf.updated;
        }
        try {
          recordGraphNoiseDamping(graphDb, {
            sid: chain.primarySid,
            nodeId: chain.primaryNodeId,
            reset: true,
            nowMs,
          });
        } catch {}
      }

      const nowIso = new Date(Number.isFinite(Number(nowMs)) ? Number(nowMs) : Date.now()).toISOString();
      for (const h of session.pushHistory) {
        if (h.chainId === chain.chainId || (h.sid === chain.primarySid && h.nodeId === chain.primaryNodeId)) {
          h.acknowledged = true;
          h.acknowledgedAt = nowIso;
          h.implicitAdoption = matchedReason;
        }
      }

      return {
        ok: true,
        evaluated: true,
        diagnosticOnly: false,
        sessionId: id,
        outcome: 'adopted',
        adopted: true,
        damped: false,
        reason: matchedReason,
        matchedSignals,
        callsUpdated,
        edgesReinforced,
        ...(persistCode ? { persistCode } : {}),
        ignoredStreak: 0,
        damping: 1.0,
        chainId: chain.chainId,
        primaryPtr: chain.primaryPtr,
        sid: chain.primarySid,
        nodeId: chain.primaryNodeId,
      };
    }

    // 3. 完全无视 → 累计无视计数，连续 >= 3 轮触发软阻尼（永不删原文，仅降触发优先级）
    const nextStreak = (session.ignoreStreaks.get(nodeKey) || 0) + 1;
    session.ignoreStreaks.set(nodeKey, nextStreak);
    chain.ignoredStreak = nextStreak;

    if (nextStreak >= threshold) {
      const prevDamp = session.dampedNodes.get(nodeKey) ?? 1.0;
      const nextDamp = prevDamp >= 0.99 ? 0.55 : Math.max(0.25, round4(prevDamp * 0.8));
      session.dampedNodes.set(nodeKey, nextDamp);
      chain.damping = nextDamp;

      const act = session.weights.get(nodeKey);
      if (act) act.damping = nextDamp;

      let persistedDamping = false;
      let persistCode = null;
      if (!readonly && graphDb) {
        const dr = recordGraphNoiseDamping(graphDb, {
          sid: chain.primarySid,
          nodeId: chain.primaryNodeId,
          ignoreStreak: nextStreak,
          damping: nextDamp,
          nowMs,
        });
        persistedDamping = Boolean(dr && dr.ok);
        if (!persistedDamping && dr) persistCode = dr.code || null;
      }

      // 触发软阻尼后自动卸载当前 activeChain，防止被反复无视的错误推理链死驻上下文
      const tsUnload = Number.isFinite(Number(nowMs)) ? Number(nowMs) : Date.now();
      session.lastUnloadedChain = {
        chainId: chain.chainId,
        stageVersion: chain.stageVersion,
        primaryNodeId: chain.primaryNodeId,
        primaryPtr: chain.primaryPtr,
        turnsHeld: chain.turnsHeld,
        unloadedAtTurn: session.turn,
        unloadedAt: new Date(tsUnload).toISOString(),
        reason: 'ignored-damped',
      };
      session.activeChain = null;
      session.windowState = 'unloaded';

      return {
        ok: true,
        evaluated: true,
        diagnosticOnly: false,
        sessionId: id,
        outcome: 'damped',
        adopted: false,
        damped: true,
        unloaded: true,
        ignoredStreak: nextStreak,
        damping: nextDamp,
        persistedDamping,
        ...(persistCode ? { persistCode } : {}),
        chainId: chain.chainId,
        primaryPtr: chain.primaryPtr,
        sid: chain.primarySid,
        nodeId: chain.primaryNodeId,
      };
    }

    const curDamp = session.dampedNodes.get(nodeKey) ?? 1.0;
    return {
      ok: true,
      evaluated: true,
      diagnosticOnly: false,
      sessionId: id,
      outcome: 'ignored',
      adopted: false,
      damped: false,
      ignoredStreak: nextStreak,
      damping: curDamp,
      chainId: chain.chainId,
      primaryPtr: chain.primaryPtr,
      sid: chain.primarySid,
      nodeId: chain.primaryNodeId,
    };
  }

  function ensureSessionDeltaLedger(session, scope) {
    const sc = String(scope || '').trim();
    if (!sc) return null;
    if (!session.chainDeltaLedger || session.chainDeltaScope !== sc) {
      if (session.chainDeltaLedger) session.chainDeltaLedger.clear();
      session.chainDeltaLedger = makeChainDeltaLedger(sc, {
        maxRoots: 512,
        maxBuckets: 256,
        maxUnpairedPerKey: 64,
      });
      session.chainDeltaScope = sc;
    }
    return session.chainDeltaLedger;
  }

  function recordStructuralDelta({
    sessionId,
    scope,
    id,
    rev,
    role,
    name = null,
    current = true,
    allowed = true,
    nowMs = Date.now(),
  } = {}) {
    const tsNow = Number.isFinite(Number(nowMs)) ? Number(nowMs) : Date.now();
    const session = touchSession(sessionId, tsNow);
    const ledger = ensureSessionDeltaLedger(session, scope);
    if (!ledger) return { ok: false, state: 'invalid-scope', autoPush: false };
    const res = ledger.update({ scope: session.chainDeltaScope, id, rev, role, name, current, allowed });
    return {
      ok: true,
      ...res,
      status: ledger.status(),
      route: name ? ledger.route(name) : null,
      stats: ledger.stats(),
      automaticPush: false,
    };
  }

  function planStructuralBridge({
    sessionId,
    bags,
    edges,
    readBudget = 16,
    maxRows = 512,
    nowMs = Date.now(),
  } = {}) {
    const tsNow = Number.isFinite(Number(nowMs)) ? Number(nowMs) : Date.now();
    touchSession(sessionId, tsNow);
    const boundedRows = Number.isSafeInteger(maxRows) && maxRows > 0 ? Math.min(512, maxRows) : 512;
    const boundedRead = Number.isSafeInteger(readBudget) && readBudget > 0 ? Math.min(64, readBudget) : 16;
    const result = treeCosts(bags, edges, { complete: true, maxRows: boundedRows, readBudget: boundedRead });
    const structuralBridgeCandidates = result.status === 'candidate'
      ? result.plan.slice(0, 2).map((rootId, bagIndex) => ({
        rootId,
        bagIndex,
        totalCost: result.through.get(rootId) ?? result.minimum,
        automaticPush: false,
        conclusion: 'unverified',
      }))
      : [];
    return {
      ok: result.status === 'candidate',
      status: result.status,
      minimum: result.minimum,
      probes: result.probes,
      visited: result.visited,
      structuralBridgeCandidates,
      automaticPush: false,
      conclusion: 'unverified',
      write: false,
    };
  }

  function stepColdSweep({
    sessionId,
    origins = null,
    stamp,
    restart = false,
    limit = 16,
    reopen,
    nowMs = Date.now(),
  } = {}) {
    const tsNow = Number.isFinite(Number(nowMs)) ? Number(nowMs) : Date.now();
    const session = touchSession(sessionId, tsNow);
    // Re-supplying the same snapshot each turn must not starve the tail.
    // A new stamp requires a new list, never a fictitiously complete empty one.
    if (restart===true || !session.coldSweepCursor || session.coldSweepCursor.stats().stamp !== stamp) {
      if (session.coldSweepCursor) session.coldSweepCursor.invalidate();
      session.coldSweepCursor=null;
      if(!Array.isArray(origins)||typeof stamp!=='string'||!stamp) {
        return {ok:false,state:'invalidated',reason:'snapshot-required',examined:0,refs:[],automaticPush:false};
      }
      session.coldSweepCursor = beginSweep(origins, stamp, { maxOrigins: 4096 });
    }
    const stepLimit = Number.isSafeInteger(limit) && limit > 0 ? Math.min(64, limit) : 16;
    const res = session.coldSweepCursor.step(stepLimit, stamp, reopen);
    return {
      ok: res.state !== 'invalidated',
      ...res,
      stats: session.coldSweepCursor.stats(),
      automaticPush: false,
    };
  }

  function resetSession(sessionId) {
    if (sessionId === '*') {
      let total = 0;
      for (const s of sessions.values()) {
        total += s.weights.size;
        disposeSessionResources(s);
      }
      const clearedSessions = sessions.size;
      sessions.clear();
      return { ok: true, sessionId: '*', existed: clearedSessions > 0, clearedSessions, reclaimedCount: total };
    }
    const id = String(sessionId == null ? '' : sessionId).trim() || 'default';
    const existing = sessions.get(id);
    if (!existing) {
      return { ok: true, sessionId: id, existed: false, reclaimedCount: 0 };
    }
    const reclaimedCount = existing.weights.size;
    disposeSessionResources(existing);
    sessions.delete(id);
    return { ok: true, sessionId: id, existed: true, reclaimedCount };
  }

  function pruneIdleSessions(maxIdleMs = cfg.idleTtlMs, nowMs = Date.now()) {
    const ttl = Number.isFinite(Number(maxIdleMs)) ? Math.max(0, Number(maxIdleMs)) : cfg.idleTtlMs;
    const tsNow = Number.isFinite(Number(nowMs)) ? Number(nowMs) : Date.now();
    const prunedSessionIds = [];
    for (const [id, s] of Array.from(sessions.entries())) {
      if (tsNow - s.lastActiveAt >= ttl) {
        disposeSessionResources(s);
        sessions.delete(id);
        prunedSessionIds.push(id);
      }
    }
    return {
      ok: true,
      prunedCount: prunedSessionIds.length,
      prunedSessionIds,
      remainingCount: sessions.size,
    };
  }

  return {
    config: cfg,
    observeTurn,
    getSessionState,
    getActiveChain,
    setSessionMeta,
    recordDelivery,
    getEphemeralWeightsMap,
    listSessions,
    acknowledgePush,
    evaluateImplicitAdoption,
    recordStructuralDelta,
    planStructuralBridge,
    stepColdSweep,
    resetSession,
    pruneIdleSessions,
  };
}

export class EchoGraphHmmTracker {
  constructor(opts = {}) {
    Object.assign(this, createEchoGraphHmmTracker(opts));
  }
}
