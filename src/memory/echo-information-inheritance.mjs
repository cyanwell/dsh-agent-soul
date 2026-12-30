// src/memory/echo-information-inheritance.mjs
// ============================================================================
// ECHO Mathematical Kernel — Directed Information Inheritance & Density
//
// Core Mathematical Theorems:
//   1. Directed Information Inheritance (Asymmetric Containment):
//        I(A -> B) = (sum_{i=1..n} w_i * e_i(B)) / (sum_{i=1..n} w_i)
//      where w_i > 0 is the salience weight of atomic information unit u_i in A,
//      and e_i(B) in [0, 1] is B's support level for u_i:
//        - 1.0   : supported (full support)
//        - (0,1) : partial   (partial lexical/qualifier/precision support)
//        - 0.0   : missing   (absent in B)
//        - 0.0*  : contradicted | corrected | superseded (tracked INDEPENDENTLY!)
//
//   2. Independent Conflict / Correction / Supersession Accounting:
//      Contradictions, explicit corrections, and supersessions are NEVER
//      collapsed into `missing`. Every unit in A is partitioned into 6 mutually
//      exclusive states:
//        supported | partial | missing | contradicted | corrected | superseded
//      Yielding exact conservation of source information mass:
//        I(A -> B) + P_loss(A -> B) + M(A -> B) + C(A -> B) = 1
//      where C(A -> B) = (sum_{i in conflict/correction/supersession} w_i) / W(A).
//
//   3. Natural Language Information Density & Huanqi Compression Efficiency:
//        rho(X) = (sum_{i in unique(X)} w_i) / max(1, estTokens(X))
//        retention(orig -> sum) = I(orig -> sum)
//        densityRatio = rho(sum) / rho(orig)
//        netCompressionGain = retention * densityRatio
//
// Zero external dependencies. Deterministic. Fast (< 5ms per typical ECHO pair).
// ============================================================================

import { compileDemand, demandGap } from './echo-demand.mjs';

export const UNIT_STATUS = Object.freeze({
  SUPPORTED: 'supported',
  PARTIAL: 'partial',
  MISSING: 'missing',
  CONTRADICTED: 'contradicted',
  CORRECTED: 'corrected',
  SUPERSEDED: 'superseded',
});

export const CONFLICT_STATUSES = Object.freeze(new Set([
  UNIT_STATUS.CONTRADICTED,
  UNIT_STATUS.CORRECTED,
  UNIT_STATUS.SUPERSEDED,
]));
const VALID_UNIT_STATUSES = new Set(Object.values(UNIT_STATUS));

export const DEFAULT_UNIT_WEIGHTS = Object.freeze({
  file_path: 2.6,
  negation_rule: 2.5,
  port_binding: 2.5,
  clock_binding: 2.5,
  preference: 2.4,
  permission: 2.5,
  identity_name: 2.5,
  boolean_state: 2.4,
  metric: 2.4,
  version: 2.4,
  date: 2.3,
  identifier: 2.2,
  kv_fact: 1.8,
  proposition: 1.2,
  entity: 1.0,
});

export const DEFAULT_OPTIONS = Object.freeze({
  equalWeights: false,
  criticalWeightThreshold: 2.0,
  fullSupportThreshold: 0.92,
  partialSupportMin: 0.35,
  maxTextChars: 120_000,
  dedupThreshold: 0.85,
  conflictPenalty: 0.65,
  supersessionBonus: 0.0,
  minRetention: 0.75,
  minCriticalRetention: 0.85,
  minDensityGain: 1.0,
  minNetEfficiency: 1.0,
  requireCompression: true,
  maxConflicts: 0,
  selfInformationCoefficient: 0.1,
  structuralEntropyCoefficient: 0.1,
});

const MAX_UNIT_WEIGHT = 1_000_000;
const MAX_TEXT_CHARS = 120_000;
const MAX_PREBUILT_UNITS = 100_000;
const MAX_SAFE_TOKEN_ESTIMATE = 1_000_000_000;

// ── Stop words & filler lists (Bilingual EN + ZH) ────────────────────────────
const EN_STOP_WORDS = new Set([
  'a', 'an', 'the', 'and', 'or', 'but', 'if', 'then', 'else', 'when', 'while',
  'as', 'at', 'by', 'for', 'from', 'in', 'into', 'of', 'on', 'onto', 'to', 'with',
  'about', 'above', 'after', 'before', 'between', 'during', 'through', 'under',
  'is', 'am', 'are', 'was', 'were', 'be', 'been', 'being', 'has', 'have', 'had',
  'do', 'does', 'did', 'will', 'would', 'shall', 'should', 'can', 'could', 'may',
  'might', 'must', 'this', 'that', 'these', 'those', 'it', 'its', 'they', 'them',
  'their', 'we', 'our', 'you', 'your', 'i', 'me', 'my', 'he', 'him', 'his', 'she',
  'her', 'so', 'very', 'really', 'just', 'actually', 'basically', 'literally',
  'well', 'like', 'also', 'too', 'here', 'there', 'some', 'any', 'each', 'every',
  'all', 'both', 'few', 'more', 'most', 'other', 'such', 'only', 'own', 'same',
  'than', 'very', 'please', 'thanks', 'thank', 'hello', 'hi', 'hey', 'okay', 'ok',
  'sure', 'yeah', 'yes', 'umm', 'uh', 'hmm', 'kind', 'sort', 'thing', 'things',
  'stuff', 'way', 'maybe', 'perhaps', 'probably', 'anyway', 'however', 'therefore',
  'meanwhile', 'furthermore', 'moreover', 'generally', 'typically', 'usually',
  'simply', 'merely', 'quite', 'rather', 'somewhat', 'almost', 'nearly', 'already',
  'still', 'yet', 'again', 'once', 'often', 'sometimes', 'always', 'ever',
  'say', 'said', 'saying', 'tell', 'told', 'talk', 'talking', 'think', 'thought',
  'know', 'knew', 'want', 'wanted', 'make', 'made', 'get', 'got', 'go', 'going',
  'went', 'come', 'came', 'see', 'saw', 'look', 'looking', 'seem', 'seems',
  'note', 'noted', 'notes', 'mention', 'mentioned', 'let', 'us', 'regarding',
]);

const ZH_STOP_WORDS = new Set([
  '的', '了', '和', '是', '在', '我', '你', '他', '她', '它', '们', '这', '那',
  '个', '一', '也', '就', '都', '而', '及', '与', '着', '或', '一个', '没有',
  '我们', '你们', '他们', '自己', '什么', '怎么', '如何', '为什么', '因为',
  '所以', '但是', '不过', '然后', '接着', '其实', '反正', '大概', '可能',
  '应该', '好像', '感觉', '觉得', '就是', '那个', '这个', '嗯', '啊', '呢',
  '吧', '呀', '哦', '哈', '哈哈', '哈哈哈', '好的', '好吧', '行吧', '谢谢',
  '你好', '请问', '顺便', '另外', '总之', '总而言之', '换句话说', '比如说',
  '比如', '例如', '一般来说', '通常来说', '实际上', '事实上', '基本上',
  '差不多', '有点', '一些', '很多', '非常', '特别', '比较', '稍微', '稍微有点',
  '今天', '刚才', '一下', '这里', '那里', '大家', '可以', '需要', '进行',
  '相关', '情况', '方面', '内容', '东西', '事情', '问题', '目前来说', '老实说',
  '说实话', '坦白讲', '简单来说', '总的来说', '顺带一提', '随便聊聊', '聊一下',
]);

const GENERIC_SUBJECT_WORDS = new Set([
  'it', 'this', 'that', 'they', 'we', 'you', 'i', 'system', 'service', 'app',
  'server', 'config', 'setting', 'value', 'item', 'thing', 'field', 'status',
  'state', 'option', 'mode', 'default', 'current', 'new', 'old', 'the', 'a', 'an',
  '系统', '服务', '配置', '设置', '状态', '模式', '当前', '现在', '目前', '原来',
  '之前', '以后', '默认', '参数', '选项', '这个', '那个', '它', '其',
]);

// ── Precompiled Regexes ──────────────────────────────────────────────────────
const CJK_CHAR_RE = /[\u4e00-\u9fff]/;
const CJK_RUN_RE = /[\u4e00-\u9fff]{2,}/g;
const ASCII_WORD_RE = /[A-Za-z][A-Za-z0-9_.-]{1,}/g;

// Explicit transition / correction / supersession cues
const SUPERSEDE_CUE_RE = /\b(?:deprecated|superseded|obsolete|retired|decommissioned|replaced\s+by|superseded\s+by|no\s+longer\s+supported|end\s+of\s+life|eol)\b|(?:已废弃|废弃|已废止|废止|已淘汰|淘汰|已停用|停用原|不再使用|已被.{0,12}(?:取代|替代)|取代原|替代原)/iu;
const CORRECTION_CUE_RE = /\b(?:changed\s+(?:from\s+\S+\s+)?to|updated\s+(?:from\s+\S+\s+)?to|switched\s+(?:from\s+\S+\s+)?to|migrated\s+(?:from\s+\S+\s+)?to|moved\s+(?:from\s+\S+\s+)?to|renamed\s+(?:from\s+\S+\s+)?to|corrected\s+to|fixed\s+to|reassigned\s+to|now\s+uses|instead\s+of|rather\s+than)\b|(?:从.{1,24}(?:改为|改成|变更为|调整为|修改为|更新为|切换为|改名为|更名为|改叫)|(?:已)?(?:改为|改成|变更为|调整为|修改为|更新为|修正为|切换为|改名为|更名为|改叫)|不再(?:叫|使用|是).{1,24}(?:改为|改叫|而是)|(?:->|→|=>))/iu;

const ARROW_SPLIT_RE = /\s*(?:->|→|=>|➜|➡)\s*/;

// Structured entity & fact extractors
const WIN_PATH_RE = /\b[A-Za-z]:\\(?:[^\s"'`,;!?()（）[\]【】<>]+\\)*[^\s"'`,;!?()（）[\]【】<>]+\.[A-Za-z0-9]{1,8}\b/g;
const UNIX_PATH_RE = /(?:^|[\s(`"'【（:,=])((?:\.{0,2}\/)?(?:[A-Za-z0-9._-]+\/)+[A-Za-z0-9._-]+(?:\.[A-Za-z0-9]{1,8})?)(?=$|[\s)`"',;!?！？。，）】])/g;
const BARE_FILE_RE = /\b([A-Za-z0-9._-]+\.(?:mjs|cjs|js|ts|tsx|jsx|json|sqlite|sql|md|rs|py|toml|yaml|yml|html|css|sh|ps1|txt|csv|xml|env|cfg|ini|log))\b/gi;

const VERSION_RE = /\b(v\d+(?:\.\d+){1,3}(?:-[A-Za-z0-9._-]+)?)\b/gi;
const CLOCK_EVENT_ROLES = new Map([
  ['开场', 'start'], ['开始', 'start'], ['开演', 'start'], ['开幕', 'start'], ['starts', 'start'],
  ['入场', 'admission'], ['签到', 'checkin'], ['报到', 'checkin'], ['登记入场', 'checkin'],
  ['散场', 'end'], ['结束', 'end'], ['ends', 'end'], ['截止', 'deadline'],
  ['出发', 'departure'], ['发车', 'departure'], ['到达', 'arrival'], ['集合', 'meet'],
  ['started','start'], ['begin','start'], ['begins','start'], ['began','start'],
  ['ended','end'], ['finish','end'], ['finishes','end'], ['finished','end'],
  ['depart','departure'], ['departs','departure'], ['departed','departure'],
  ['arrive','arrival'], ['arrives','arrival'], ['arrived','arrival'], ['checkedin','checkin'],
]);
const EVENT_LABEL = String.raw`(?:登记入场|开场|开始|开演|开幕|入场|签到|报到|散场|结束|截止|出发|发车|到达|集合|\b(?:check(?:ed)?[ -]?in|start(?:s|ed)?|begins?|began|end(?:s|ed)?|finish(?:es|ed)?|deadline|depart(?:ure|s|ed)?|arriv(?:al|e|es|ed)|admission|meet)\b)`;
const EVENT_CLOCK = String.raw`(?<![\d:：])(?:[01]?\d|2[0-3])[:：][0-5]\d(?![\d:：])`;

// Shared event vocabulary for timestamp inheritance and answer-type checks.
export function clockEventRoles(text) {
  const events = new RegExp(EVENT_LABEL, 'giu');
  const roles = new Set();
  for (const [label] of String(text || '').matchAll(events)) {
    const key = label.toLowerCase().replace(/[ -]/g, '');
    roles.add(CLOCK_EVENT_ROLES.get(key) || key);
  }
  return [...roles];
}

const CLOCK_EVENT_RE = new RegExp(
  '(' + EVENT_LABEL + ')\\s*(?:时间|时刻)?\\s*(?:在|为|于|是|改为|改到|定在|at|[:：=])?\\s*(' + EVENT_CLOCK + ')' +
  '|(' + EVENT_CLOCK + ')\\s*(?:准时|正式|进行)?\\s*(' + EVENT_LABEL + ')', 'gi',
);

export function boundClockRoles(text) {
  const bound = new Set();
  for (const hit of String(text || '').matchAll(new RegExp(CLOCK_EVENT_RE.source, 'giu'))) {
    const key = (hit[1] || hit[4]).toLowerCase().replace(/[ -]/g, '');
    bound.add(CLOCK_EVENT_ROLES.get(key) || key);
  }
  return [...bound];
}

const DATE_ISO_RE = /\b(\d{4})[-/](\d{1,2})(?:[-/](\d{1,2}))?\b/g;
const DATE_ZH_RE = /(\d{4})年(\d{1,2})月(?:(\d{1,2})日?)?/g;

const PORT_RE = /(?:(?:listen(?:s|ing)?\s+on\s+)?(?:port|端口|localhost:|127\.0\.0\.1:)\s*(?:is|was|=|:|为|在|号为)?\s*)(\d{2,5})\b/gi;
const PORT_TRANSITION_RE = /(?:port|端口)\s*(?:从|from)?\s*(\d{2,5})\s*(?:->|→|=>|to|改为|改成|变更为|更新为|切换为|changed\s+to|updated\s+to|switched\s+to)\s*(?:(?:changed|updated|switched|migrated|moved)\s+to\s+)?(?:port\s+|端口\s*)?(\d{2,5})\b/gi;

const NAME_TRANSITION_EN_RE = /(?:call\s+me|name(?:d)?|called|alias)\s+([A-Za-z\u4e00-\u9fff][A-Za-z0-9_\u4e00-\u9fff-]{1,24})\s*(?:->|→|=>|,|;)?\s*(?:renamed|changed|updated|switched)\s+to\s+([A-Za-z\u4e00-\u9fff][A-Za-z0-9_\u4e00-\u9fff-]{1,24})/gi;
const NAME_TRANSITION_ZH_RE = /(?:原名|原来叫|之前叫|不再叫|叫我|称呼为)\s*([A-Za-z\u4e00-\u9fff][A-Za-z0-9_\u4e00-\u9fff-]{0,16})[，,\s]*(?:现|现在|已)?(?:改名为|更名为|改叫|改为|renamed\s+to)\s*([A-Za-z\u4e00-\u9fff][A-Za-z0-9_\u4e00-\u9fff-]{0,16})/gi;
const NAME_BIND_EN_RE = /\b(?:call\s+me|my\s+name\s+is|named|renamed\s+to|called|alias\s+(?:is|=|:))\s+([A-Za-z\u4e00-\u9fff][A-Za-z0-9_\u4e00-\u9fff-]{1,24})\b/gi;
const NAME_BIND_ZH_RE = /(?:叫我|名字(?:是|为|叫)|改名为|更名为|改叫|称呼为)\s*([A-Za-z\u4e00-\u9fff][A-Za-z0-9_\u4e00-\u9fff-]{1,16})/gi;

const METRIC_RE = /\b([A-Za-z][A-Za-z0-9_.-]{1,28})\s*(<=|>=|==|=|:|<|>|is|was)\s*(-?\d+(?:\.\d+)?)(?:\s*(%|ms|sec|s|min|hr|h|kb|mb|gb|tb|tokens?|tok|px|hz|khz|mhz|ghz|k|m))?(?![A-Za-z0-9_])/gi;
const METRIC_ZH_RE = /([\u4e00-\u9fffA-Za-z][A-Za-z0-9_\u4e00-\u9fff-]{1,16})\s*(?:为|是|=|:|<=|>=|<|>|达|达到|小于|大于|不超过|至少|约)?\s*(-?\d+(?:\.\d+)?)\s*(%|ms|毫秒|秒|s|分钟|小时|KB|MB|GB|TB|tokens?|条|个|次|轮|帧|元)(?![A-Za-z0-9_])/gi;

const CODE_ID_RE = /\b(?:[A-Z][A-Z0-9]{1,}(?:_[A-Z0-9]+)+|[a-z][a-z0-9]*(?:_[a-z0-9]+)+|[a-z]+[A-Z][A-Za-z0-9]*|[A-Z][a-z]+[A-Z][A-Za-z0-9]*|0x[0-9a-fA-F]{2,})\b/g;
const PTR_RE = /\b(?:v4log|log|idx|mem|墨):[^\s,，。；;!?！？()（）[\]]+/g;
const CLI_FLAG_RE = /(?:^|[\s(`"'【（])(--[A-Za-z][A-Za-z0-9-]{1,})/g;

// Polarity / Boolean state detection
const POSITIVE_STATES = Object.freeze({
  enabled: 'enabled',
  enable: 'enabled',
  active: 'enabled',
  activated: 'enabled',
  on: 'enabled',
  true: 'enabled',
  allowed: 'allowed',
  allow: 'allowed',
  permitted: 'allowed',
  required: 'required',
  supported: 'enabled',
  open: 'enabled',
  开启: 'enabled',
  启用: 'enabled',
  已开启: 'enabled',
  已启用: 'enabled',
  打开: 'enabled',
  激活: 'enabled',
  允许: 'allowed',
  支持: 'enabled',
  保留: 'enabled',
  必须: 'required',
});

const NEGATIVE_STATES = Object.freeze({
  disabled: 'disabled',
  disable: 'disabled',
  inactive: 'disabled',
  deactivated: 'disabled',
  off: 'disabled',
  false: 'disabled',
  forbidden: 'forbidden',
  forbid: 'forbidden',
  prohibited: 'forbidden',
  disallowed: 'forbidden',
  blocked: 'forbidden',
  deprecated: 'deprecated',
  superseded: 'deprecated',
  obsolete: 'deprecated',
  removed: 'disabled',
  deleted: 'disabled',
  关闭: 'disabled',
  禁用: 'disabled',
  已关闭: 'disabled',
  已禁用: 'disabled',
  停用: 'disabled',
  已停用: 'disabled',
  废弃: 'deprecated',
  已废弃: 'deprecated',
  废止: 'deprecated',
  已废止: 'deprecated',
  淘汰: 'deprecated',
  禁止: 'forbidden',
  严禁: 'forbidden',
  不允许: 'forbidden',
  绝不: 'forbidden',
  不要: 'forbidden',
  不得: 'forbidden',
  移除: 'disabled',
  删除: 'disabled',
});

const STATE_WORD_LIST = [
  ...Object.keys(POSITIVE_STATES),
  ...Object.keys(NEGATIVE_STATES),
].sort((a, b) => b.length - a.length);

const EN_STATE_WORDS_RE = /\b(enabled|enable|active|activated|allowed|allow|permitted|required|disabled|disable|inactive|deactivated|forbidden|forbid|prohibited|disallowed|blocked|deprecated|superseded|obsolete|removed|deleted|true|false|on|off)\b/gi;
const ZH_STATE_WORDS_RE = /(已开启|已启用|已关闭|已禁用|已停用|已废弃|已废止|不允许|开启|启用|打开|激活|允许|关闭|禁用|停用|废弃|废止|淘汰|禁止|严禁|绝不|不要|不得|移除|删除)/g;

const EN_NEGATION_PREFIX_RE = /\b(?:never|must\s+not|do\s+not|don't|cannot|can't|should\s+not|shouldn't|avoid|forbid|forbidden|prohibit|prohibited|not\s+allowed|no\s+longer|without|disable|disallow)\b/i;
const ZH_NEGATION_PREFIX_RE = /(?:禁止|严禁|绝不允许|绝不|绝对不能|不能|不要|不可|不得|不准|不应|不允许|切勿|切忌|避免|不再使用|不再|禁用|停用|关闭)/;

// ── Utility helpers ──────────────────────────────────────────────────────────

function clamp01(v) {
  if (!Number.isFinite(v)) return 0;
  if (v <= 0) return 0;
  if (v >= 1) return 1;
  return v;
}

function safeNumber(value) {
  try {
    const number = Number(value);
    return Number.isFinite(number) ? number : null;
  } catch {
    return null;
  }
}

function boundedOption(options, key, fallback, min = 0, max = 1) {
  const value = safeNumber(options?.[key]);
  return value !== null ? Math.max(min, Math.min(max, value)) : fallback;
}

function round6(v) {
  if (!Number.isFinite(v)) return 0;
  return Math.round(v * 1e6) / 1e6;
}

/**
 * Lightweight zero-dependency bilingual token estimator.
 * Matches AgentSoul's segmented token budget philosophy (CJK + ASCII + symbols).
 */
export function estimateTokensLite(text) {
  const s = String(text ?? '');
  if (!s.trim()) return 0;
  let cjk = 0;
  let asciiWordChars = 0;
  let numbers = 0;
  let symbols = 0;
  for (let i = 0; i < s.length; i++) {
    const code = s.charCodeAt(i);
    if (code >= 0x4e00 && code <= 0x9fff) {
      cjk += 1;
    } else if ((code >= 65 && code <= 90) || (code >= 97 && code <= 122)) {
      asciiWordChars += 1;
    } else if (code >= 48 && code <= 57) {
      numbers += 1;
    } else if (code > 32) {
      symbols += 1;
    }
  }
  const est = cjk * 0.65 + asciiWordChars * 0.25 + numbers * 0.35 + symbols * 0.45;
  return Math.max(1, Math.ceil(est));
}

function normalizeStemEn(word) {
  const w = word.toLowerCase();
  if (w.length <= 3) return w;
  // Preserve snake_case / identifiers / technical tokens with punctuation
  if (/[_./:\\-]/.test(w)) return w;
  if (w.endsWith('ies') && w.length > 4) return w.slice(0, -3) + 'y';
  if (w.endsWith('ing') && w.length > 5) return w.slice(0, -3);
  if (w.endsWith('ed') && w.length > 4) return w.slice(0, -2);
  if (w.endsWith('es') && w.length > 4 && !w.endsWith('ses')) return w.slice(0, -2);
  if (w.endsWith('s') && w.length > 3 && !w.endsWith('ss') && !w.endsWith('us') && !w.endsWith('is')) {
    return w.slice(0, -1);
  }
  return w;
}

function normalizePath(raw) {
  return String(raw || '').trim().replace(/\\/g, '/').replace(/^\.\//, '').toLowerCase();
}

function pathBasename(normPath) {
  const idx = normPath.lastIndexOf('/');
  return idx >= 0 ? normPath.slice(idx + 1) : normPath;
}

function normalizeStateToken(raw) {
  const key = String(raw || '').trim().toLowerCase();
  if (Object.hasOwn(POSITIVE_STATES, key)) return { state: POSITIVE_STATES[key], polarity: 1, raw: key };
  if (Object.hasOwn(NEGATIVE_STATES, key)) return { state: NEGATIVE_STATES[key], polarity: -1, raw: key };
  const exact = String(raw || '').trim();
  if (Object.hasOwn(POSITIVE_STATES, exact)) return { state: POSITIVE_STATES[exact], polarity: 1, raw: exact };
  if (Object.hasOwn(NEGATIVE_STATES, exact)) return { state: NEGATIVE_STATES[exact], polarity: -1, raw: exact };
  return null;
}

function normalizeSubject(raw) {
  const s = String(raw || '')
    .replace(/[`"'“”‘’「」『』()（）[\]【】]/g, ' ')
    .replace(/\s+/g, ' ')
    .trim()
    .toLowerCase();
  if (!s) return '';
  // Strip leading filler words in English/Chinese
  const cleaned = s
    .replace(/^(?:the|a|an|this|that|our|my|your|their|please|note\s+that|currently|now|originally|previously)\s+/i, '')
    .replace(/^(?:目前|现在|当前|原来|之前|此前|默认|系统|请|把|将)/, '')
    .replace(/(?:的|是|为|了|已|已经|被|将|会|要)$/, '')
    .trim();
  return cleaned;
}

export function extractContentTerms(text) {
  const s = String(text || '');
  const terms = [];
  const seen = new Set();

  // English & alphanumeric tokens
  ASCII_WORD_RE.lastIndex = 0;
  let m;
  while ((m = ASCII_WORD_RE.exec(s))) {
    const raw = m[0];
    const low = raw.toLowerCase();
    if (EN_STOP_WORDS.has(low)) continue;
    const norm = /[A-Z]/.test(raw.slice(1)) || /[_/\\:-]/.test(raw) ? low : normalizeStemEn(low);
    if (norm.length < 2 || EN_STOP_WORDS.has(norm)) continue;
    if (!seen.has(norm)) {
      seen.add(norm);
      terms.push(norm);
    }
  }

  // Standalone numbers
  const numRe = /\b\d+(?:\.\d+)?\b/g;
  while ((m = numRe.exec(s))) {
    const tok = m[0];
    if (!seen.has(tok)) {
      seen.add(tok);
      terms.push(tok);
    }
  }

  // Chinese runs -> extract meaningful 2-char bigrams (skipping stop words)
  CJK_RUN_RE.lastIndex = 0;
  while ((m = CJK_RUN_RE.exec(s))) {
    const run = m[0];
    if (ZH_STOP_WORDS.has(run)) continue;
    if (run.length <= 3) {
      if (!seen.has(run)) {
        seen.add(run);
        terms.push(run);
      }
    } else {
      // Sliding 2-char bigrams for deterministic CJK matching without external segmenter
      for (let i = 0; i < run.length - 1; i++) {
        const bg = run.slice(i, i + 2);
        if (ZH_STOP_WORDS.has(bg)) continue;
        if (!seen.has(bg)) {
          seen.add(bg);
          terms.push(bg);
        }
      }
    }
  }

  return terms;
}

function splitIntoClauses(text) {
  const raw = String(text || '').replace(/\r\n/g, '\n').trim();
  if (!raw) return [];

  // Protect file paths, decimals, versions, and URLs before splitting on '.'
  const lines = raw.split(/\n+/);
  const clauses = [];

  for (const line of lines) {
    const trimmed = line.replace(/^\s*(?:[-*•·]|\d+[.)、])\s+/, '').trim();
    if (!trimmed) continue;

    // Split by Chinese sentence boundaries or semicolon/exclamation/question, or English ". " followed by space+uppercase/CJK or EOL
    let buf = '';
    for (let i = 0; i < trimmed.length; i++) {
      const ch = trimmed[i];
      if (ch === '。' || ch === '！' || ch === '？' || ch === '；' || ch === ';' || ch === '!' || ch === '?') {
        if (buf.trim()) clauses.push(buf.trim());
        buf = '';
        continue;
      }
      if (ch === '.') {
        const prev = i > 0 ? trimmed[i - 1] : '';
        const next = i + 1 < trimmed.length ? trimmed[i + 1] : '';
        const next2 = i + 2 < trimmed.length ? trimmed[i + 2] : '';
        // Do NOT split decimals (3.14), versions (v4.3.2), file extensions (foo.mjs), or ellipsis
        const isDecimalOrVer = /\d/.test(prev) && /\d/.test(next);
        const isExt = /[A-Za-z0-9_-]/.test(prev) && /[A-Za-z]/.test(next);
        const isDotDot = prev === '.' || next === '.';
        const isSentenceEnd = !isDecimalOrVer && !isExt && !isDotDot && (next === '' || (/\s/.test(next) && (!next2 || /[A-Z\u4e00-\u9fff0-9「『"“(-]/.test(next2))));
        if (isSentenceEnd) {
          if (buf.trim()) clauses.push(buf.trim());
          buf = '';
          continue;
        }
      }
      buf += ch;
    }
    if (buf.trim()) clauses.push(buf.trim());
  }

  return clauses;
}

function inferSubjectBefore(clause, matchIndex, fallback = '') {
  const before = clause.slice(Math.max(0, matchIndex - 64), matchIndex);
  // Take trailing segment after last comma/colon/conjunction
  const tail = before.split(/[,，:：;；/]|(?:\b(?:and|or|but|with|that|which)\b)/i).pop() || '';
  const norm = normalizeSubject(tail);
  if (norm && !GENERIC_SUBJECT_WORDS.has(norm) && norm.length <= 42) {
    // Keep at most last 3 words for English or last 8 chars for Chinese
    const words = norm.split(/\s+/).filter((w) => w && !EN_STOP_WORDS.has(w));
    if (words.length > 0) {
      const candidate = words.slice(-3).join(' ');
      if (candidate && !GENERIC_SUBJECT_WORDS.has(candidate)) return candidate;
    }
  }
  return fallback;
}

function detectTransitionKind(clause) {
  if (SUPERSEDE_CUE_RE.test(clause)) return UNIT_STATUS.SUPERSEDED;
  if (CORRECTION_CUE_RE.test(clause)) return UNIT_STATUS.CORRECTED;
  return null;
}

function detectPolarity(clause) {
  if (EN_NEGATION_PREFIX_RE.test(clause) || ZH_NEGATION_PREFIX_RE.test(clause)) {
    return -1;
  }
  return 1;
}

function literalPolarity(clause, index, length) {
  // A numeric assignment does not inherit negation from a later independent
  // predicate. Keep local prohibitions directly attached to the assignment.
  const before = clause.slice(Math.max(0, index - 48), index).split(/[,，;；\n]/u).pop();
  return detectPolarity(before + clause.slice(index, index + length));
}

function normalizeUnitWeight(type, customWeights, equalWeights) {
  if (equalWeights) return 1.0;
  const custom = safeNumber(customWeights?.[type]);
  if (customWeights && custom !== null && custom > 0) {
    return Math.min(MAX_UNIT_WEIGHT, custom);
  }
  const fallback = Number(DEFAULT_UNIT_WEIGHTS[type] ?? 1.0);
  return Number.isFinite(fallback) && fallback > 0 ? Math.min(MAX_UNIT_WEIGHT, fallback) : 1.0;
}

function normalizePrebuiltUnit(u, idx, opts) {
  const input = u && typeof u === 'object' ? u : {};
  const equalWeights = opts.equalWeights === true;
  const type = String(input.type || 'proposition');
  const explicitWeight = safeNumber(input.weight);
  const rawSelfInformation = safeNumber(input.selfInformation);
  const rawStructuralEntropy = safeNumber(input.structuralEntropy);
  const selfInformation = rawSelfInformation !== null ? Math.max(0, rawSelfInformation) : 0;
  const structuralEntropy = rawStructuralEntropy !== null ? Math.max(0, rawStructuralEntropy) : 0;
  const selfInformationCoefficient = boundedOption(opts, 'selfInformationCoefficient', DEFAULT_OPTIONS.selfInformationCoefficient, 0, 100);
  const structuralEntropyCoefficient = boundedOption(opts, 'structuralEntropyCoefficient', DEFAULT_OPTIONS.structuralEntropyCoefficient, 0, 100);
  const priorWeight = normalizeUnitWeight(type, opts.weights, false);
  const weight = equalWeights
    ? 1.0
    : (explicitWeight !== null && explicitWeight > 0
      ? Math.min(MAX_UNIT_WEIGHT, explicitWeight)
      : Math.min(MAX_UNIT_WEIGHT, priorWeight * (1 + selfInformationCoefficient * selfInformation + structuralEntropyCoefficient * structuralEntropy)));
  const raw = String(input.raw ?? input.text ?? input.value ?? input.key ?? '');
  const subject = normalizeSubject(input.subject ?? input.key ?? '');
  const predicate = String(input.predicate ?? type).toLowerCase();
  const value = input.value !== undefined && input.value !== null ? String(input.value).trim().toLowerCase() : '';
  const fromValue = input.fromValue !== undefined && input.fromValue !== null ? String(input.fromValue).trim().toLowerCase() : null;
  const polarity = input.polarity === -1 ? -1 : 1;
  const terms = Array.isArray(input.terms) && input.terms.length > 0
    ? input.terms.map((t) => String(t).toLowerCase())
    : extractContentTerms(raw || `${subject} ${value}`);
  const key = String(input.key || `${type}:${subject}:${predicate}:${value || terms.slice(0, 4).join('_')}`);
  return {
    id: String(input.id ?? `u_${idx}`),
    key,
    type,
    subject,
    predicate,
    value,
    fromValue,
    polarity,
    weight,
    selfInformation,
    structuralEntropy,
    raw,
    terms,
    transitionKind: input.transitionKind || null,
    clauseIndex: Number.isFinite(Number(input.clauseIndex)) ? Number(input.clauseIndex) : idx,
    isHistoricalSource: input.isHistoricalSource === true,
  };
}

/**
 * Extract deterministic, bilingual, weighted atomic information units from text
 * (or normalize a pre-structured unit list).
 *
 * Returns:
 *   {
 *     units: Array<InformationUnit>,
 *     totalWeight: number,
 *     estimatedTokens: number,
 *     density: number,        // rho(X) = totalWeight / max(1, estTokens)
 *     clauses: string[],
 *   }
 */
export function extractInformationUnits(input, opts = {}) {
  return extractUnits(input, opts, null);
}

// Exact-clause reuse is scoped to one directed comparison or one shortlist.
// Never cache evidence, user text or scores across requests or viewers.
function extractUnits(input, opts, sharedClauses) {
  const options = { ...DEFAULT_OPTIONS, ...opts };
  const tokenFn = typeof options.estimateTokens === 'function' ? options.estimateTokens : estimateTokensLite;
  const configuredMaxTextChars = safeNumber(options.maxTextChars);
  const maxTextChars = configuredMaxTextChars !== null
    ? Math.max(0, Math.min(2_000_000, Math.floor(configuredMaxTextChars)))
    : MAX_TEXT_CHARS;
  const configuredMaxUnits = safeNumber(options.maxUnits);
  const maxUnits = configuredMaxUnits !== null
    ? Math.max(1, Math.min(MAX_PREBUILT_UNITS, Math.floor(configuredMaxUnits)))
    : MAX_PREBUILT_UNITS;

  // Support passing pre-extracted { units } or raw Array<unit> directly for exact mathematical evaluation
  if (Array.isArray(input)) {
    const deduped = new Map();
    input.slice(0, maxUnits).forEach((u, idx) => {
      const unit = normalizePrebuiltUnit(u, idx, options);
      const prev = deduped.get(unit.key);
      if (!prev || unit.weight > prev.weight) deduped.set(unit.key, unit);
    });
    const units = [...deduped.values()];
    const totalWeight = units.reduce((acc, u) => acc + u.weight, 0);
    const inferredTokens = units.reduce((acc, u) => acc + Math.max(1, estimateTokensLite(u.raw || u.key)), 0);
    const suppliedTokens = safeNumber(options.estimatedTokens);
    const estTok = suppliedTokens !== null && suppliedTokens > 0
      ? Math.min(MAX_SAFE_TOKEN_ESTIMATE, suppliedTokens)
      : Math.min(MAX_SAFE_TOKEN_ESTIMATE, inferredTokens);
    return {
      units,
      totalWeight: round6(totalWeight),
      estimatedTokens: estTok,
      density: round6(totalWeight / Math.max(1, estTok)),
      clauses: units.map((u) => u.raw),
    };
  }

  if (input && typeof input === 'object' && Array.isArray(input.units)) {
    return extractInformationUnits(input.units, {
      ...options,
      estimatedTokens: input.estimatedTokens ?? options.estimatedTokens,
    });
  }

  const rawText = typeof input === 'object' && input !== null
    ? String(input.text ?? input.content ?? '')
    : String(input ?? '');
  const text = rawText.length > maxTextChars ? rawText.slice(0, maxTextChars) : rawText;
  let estimatedTokens = safeNumber(tokenFn(text));
  if (estimatedTokens === null || estimatedTokens < 0) estimatedTokens = estimateTokensLite(text);
  estimatedTokens = Math.min(MAX_SAFE_TOKEN_ESTIMATE, estimatedTokens);

  if (!text.trim()) {
    return {
      units: [],
      totalWeight: 0,
      estimatedTokens: 0,
      density: 0,
      clauses: [],
    };
  }

  const clauses = splitIntoClauses(text);
  const unitMap = new Map();
  let seq = 0;

  let recording = null;
  const addUnit = (draft, position = draft.clauseIndex) => {
    const weight = normalizeUnitWeight(draft.type, options.weights, options.equalWeights);
    const unit = {
      id: `u_${seq++}`,
      key: draft.key,
      type: draft.type,
      subject: draft.subject || '',
      predicate: draft.predicate || draft.type,
      value: draft.value ?? '',
      fromValue: draft.fromValue ?? null,
      polarity: draft.polarity === -1 ? -1 : 1,
      weight,
      raw: draft.raw || '',
      terms: draft.terms && draft.terms.length ? draft.terms : extractContentTerms(draft.raw || `${draft.subject || ''} ${draft.value || ''}`),
      transitionKind: draft.transitionKind || null,
      clauseIndex: position ?? 0,
      isHistoricalSource: draft.isHistoricalSource === true,
    };
    if (recording) recording.push(unit);
    const prev = unitMap.get(unit.key);
    if (!prev) {
      unitMap.set(unit.key, unit);
    } else if (
      (unit.transitionKind && !prev.transitionKind) ||
      (unit.weight > prev.weight)
    ) {
      unitMap.set(unit.key, unit);
    }
  };

  const scanClause = (clause, clauseIndex) => {
    const transitionKind = detectTransitionKind(clause);
    // A machine receipt carries an explicit truth value and an operation.
    // Two different tools can both fail for different reasons. A generic
    // "digest" label must not tie their outcomes to the same subject.
    const outcome = /(?:^|[|:：]\s*)\s*(ok|success|passed|ready)\s*=\s*(false|true)\b/iu.exec(clause);
    const operation = outcome && /\btool\s+["']([a-z][a-z0-9_.:-]{0,80})["']/iu.exec(clause);
    const clausePolarity = outcome ? (outcome[2].toLowerCase()==='false' ? -1 : 1) : detectPolarity(clause);
    const coveredSpans = [];
    let structuredCount = 0;

    const markCovered = (textFrag) => {
      if (textFrag) coveredSpans.push(textFrag.toLowerCase());
    };

    // ── 0. Explicit Arrow Transition Shorthand: "LEFT -> RIGHT" ───────────────
    if (ARROW_SPLIT_RE.test(clause)) {
      const parts = clause.split(ARROW_SPLIT_RE).map((p) => p.trim()).filter(Boolean);
      if (parts.length >= 2) {
        const left = parts[0];
        const right = parts.slice(1).join(' -> ');
        const arrowKind = SUPERSEDE_CUE_RE.test(clause) ? UNIT_STATUS.SUPERSEDED : UNIT_STATUS.CORRECTED;

        // 0a. Port transition via arrow: "port 7310 -> changed to 8080"
        const leftPort = /(?:port|端口)?\s*(\d{2,5})\b/i.exec(left);
        const rightPort = /(\d{2,5})\b/.exec(right);
        if (leftPort && rightPort && /(?:port|端口|localhost|127\.0\.0\.1)/i.test(clause) && leftPort[1] !== rightPort[1]) {
          addUnit({
            key: `port_binding:port:${rightPort[1]}`,
            type: 'port_binding',
            subject: 'port',
            predicate: 'port',
            value: rightPort[1],
            fromValue: leftPort[1],
            polarity: 1,
            raw: clause,
            transitionKind: arrowKind,
            clauseIndex,
          });
          structuredCount++;
          markCovered(clause);
          return;
        }

        // 0b. Identity rename via arrow: "call me Xiaolu -> renamed to Ayao"
        const leftName = /(?:call\s+me|name(?:d)?|called|叫我|原名|名字(?:是|为)?)\s*([A-Za-z\u4e00-\u9fff][A-Za-z0-9_\u4e00-\u9fff-]{1,24})/i.exec(left);
        const rightName = /(?:renamed\s+to|changed\s+to|call\s+me|to|改名为|更名为|改叫|改为)\s*([A-Za-z\u4e00-\u9fff][A-Za-z0-9_\u4e00-\u9fff-]{1,24})/i.exec(right)
          || /^([A-Za-z\u4e00-\u9fff][A-Za-z0-9_\u4e00-\u9fff-]{1,24})$/.exec(right);
        if (leftName && rightName && leftName[1].toLowerCase() !== rightName[1].toLowerCase()) {
          addUnit({
            key: `identity_name:name:${rightName[1].toLowerCase()}`,
            type: 'identity_name',
            subject: 'name',
            predicate: 'called',
            value: rightName[1].toLowerCase(),
            fromValue: leftName[1].toLowerCase(),
            polarity: 1,
            raw: clause,
            transitionKind: arrowKind,
            clauseIndex,
          });
          structuredCount++;
          markCovered(clause);
          return;
        }

        // 0c. Boolean / state transition via arrow: "enabled -> disabled / deprecated"
        const leftStateMatch = left.match(EN_STATE_WORDS_RE) || left.match(ZH_STATE_WORDS_RE);
        const rightStateMatch = right.match(EN_STATE_WORDS_RE) || right.match(ZH_STATE_WORDS_RE);
        if (leftStateMatch && rightStateMatch) {
          const fromSt = normalizeStateToken(leftStateMatch[leftStateMatch.length - 1]);
          const toSt = normalizeStateToken(rightStateMatch[0]);
          if (fromSt && toSt && (fromSt.state !== toSt.state || fromSt.polarity !== toSt.polarity)) {
            const subj = normalizeSubject(left.replace(leftStateMatch[leftStateMatch.length - 1], '')) || 'state';
            addUnit({
              key: `boolean_state:${subj}:${toSt.state}`,
              type: 'boolean_state',
              subject: subj,
              predicate: 'state',
              value: toSt.state,
              fromValue: fromSt.state,
              polarity: toSt.polarity,
              raw: clause,
              transitionKind: SUPERSEDE_CUE_RE.test(right) || toSt.state === 'deprecated' ? UNIT_STATUS.SUPERSEDED : arrowKind,
              clauseIndex,
            });
            structuredCount++;
            markCovered(clause);
            return;
          }
        }
      }
    }

    // ── 1. Explicit Port Transition (non-arrow) ──────────────────────────────
    // Every numeric grammar below requires an ASCII digit, even for
    // Chinese units. Non-numeric clauses can bypass those scans exactly.
    const hasDigit = /\d/.test(clause);
    let portHandled = false;
    PORT_TRANSITION_RE.lastIndex = 0;
    let m;
    while (hasDigit && (m = PORT_TRANSITION_RE.exec(clause))) {
      const fromP = m[1];
      const toP = m[2];
      if (fromP !== toP) {
        addUnit({
          key: `port_binding:port:${toP}`,
          type: 'port_binding',
          subject: 'port',
          predicate: 'port',
          value: toP,
          fromValue: fromP,
          polarity: 1,
          raw: m[0],
          transitionKind: transitionKind || UNIT_STATUS.CORRECTED,
          clauseIndex,
        });
        structuredCount++;
        portHandled = true;
        markCovered(m[0]);
      }
    }

    if (!portHandled) {
      PORT_RE.lastIndex = 0;
      while (hasDigit && (m = PORT_RE.exec(clause))) {
        const portVal = m[1];
        const subj = inferSubjectBefore(clause, m.index, 'port');
        const effectiveSubj = subj && subj !== 'port' ? `${subj}:port` : 'port';
        addUnit({
          key: `port_binding:${effectiveSubj}:${portVal}`,
          type: 'port_binding',
          subject: 'port',
          predicate: 'port',
          value: portVal,
          polarity: clausePolarity,
          raw: m[0].trim(),
          transitionKind,
          clauseIndex,
        });
        structuredCount++;
        markCovered(m[0]);
      }
    }

    // ── 2. Explicit Identity / Name Transition & Binding ─────────────────────
    let nameHandled = false;
    for (const re of [NAME_TRANSITION_EN_RE, NAME_TRANSITION_ZH_RE]) {
      re.lastIndex = 0;
      while ((m = re.exec(clause))) {
        const oldN = m[1].trim().toLowerCase();
        const newN = m[2].trim().toLowerCase();
        if (oldN && newN && oldN !== newN) {
          addUnit({
            key: `identity_name:name:${newN}`,
            type: 'identity_name',
            subject: 'name',
            predicate: 'called',
            value: newN,
            fromValue: oldN,
            polarity: 1,
            raw: m[0].trim(),
            transitionKind: SUPERSEDE_CUE_RE.test(clause) ? UNIT_STATUS.SUPERSEDED : UNIT_STATUS.CORRECTED,
            clauseIndex,
          });
          structuredCount++;
          nameHandled = true;
          markCovered(m[0]);
        }
      }
    }
    if (!nameHandled) {
      for (const re of [NAME_BIND_EN_RE, NAME_BIND_ZH_RE]) {
        re.lastIndex = 0;
        while ((m = re.exec(clause))) {
          const nm = m[1].trim().toLowerCase();
          if (!nm || EN_STOP_WORDS.has(nm) || ZH_STOP_WORDS.has(nm)) continue;
          addUnit({
            key: `identity_name:name:${nm}`,
            type: 'identity_name',
            subject: 'name',
            predicate: 'called',
            value: nm,
            polarity: clausePolarity,
            raw: m[0].trim(),
            transitionKind,
            clauseIndex,
          });
          structuredCount++;
          markCovered(m[0]);
        }
      }
    }

    // ── 3. File Paths & Filenames ────────────────────────────────────────────
    const seenBasenames = new Set();
    const hasBackslash = clause.includes('\\');
    WIN_PATH_RE.lastIndex = 0;
    while (hasBackslash && (m = WIN_PATH_RE.exec(clause))) {
      const norm = normalizePath(m[0]);
      seenBasenames.add(pathBasename(norm));
      addUnit({
        key: `file_path:${norm}`,
        type: 'file_path',
        subject: pathBasename(norm),
        predicate: 'path',
        value: norm,
        polarity: clausePolarity,
        raw: m[0].trim(),
        transitionKind,
        clauseIndex,
      });
      structuredCount++;
      markCovered(m[0]);
    }
    const hasSlash = clause.includes('/');
    UNIX_PATH_RE.lastIndex = 0;
    while (hasSlash && (m = UNIX_PATH_RE.exec(clause))) {
      const candidate = m[1];
      if (/^\d{4}\/\d{1,2}/.test(candidate)) continue; // skip dates like 2026/12/18
      // Transfer sizes and line ranges in a tool receipt are not file names.
      if (/^(?:\d+(?:[kmg]i?)?b\/\d+l|l\d+(?:-\d+)?\/\d+|\d+\/\d+)$/i.test(candidate)) continue;
      const norm = normalizePath(candidate);
      seenBasenames.add(pathBasename(norm));
      addUnit({
        key: `file_path:${norm}`,
        type: 'file_path',
        subject: pathBasename(norm),
        predicate: 'path',
        value: norm,
        polarity: clausePolarity,
        raw: candidate.trim(),
        transitionKind,
        clauseIndex,
      });
      structuredCount++;
      markCovered(candidate);
    }
    const hasDot = clause.includes('.');
    BARE_FILE_RE.lastIndex = 0;
    while (hasDot && (m = BARE_FILE_RE.exec(clause))) {
      const norm = normalizePath(m[1]);
      if (seenBasenames.has(norm)) continue;
      addUnit({
        key: `file_path:${norm}`,
        type: 'file_path',
        subject: norm,
        predicate: 'path',
        value: norm,
        polarity: clausePolarity,
        raw: m[1].trim(),
        transitionKind,
        clauseIndex,
      });
      structuredCount++;
      markCovered(m[1]);
    }

    // ── 4. Versions & Dates ──────────────────────────────────────────────────
    VERSION_RE.lastIndex = 0;
    while (hasDigit && (m = VERSION_RE.exec(clause))) {
      const ver = m[1].toLowerCase();
      const subj = inferSubjectBefore(clause, m.index, 'version');
      addUnit({
        key: `version:${subj}:${ver}`,
        type: 'version',
        subject: subj || 'version',
        predicate: 'version',
        value: ver,
        polarity: clausePolarity,
        raw: m[0],
        transitionKind,
        clauseIndex,
      });
      structuredCount++;
      markCovered(m[0]);
    }

    DATE_ISO_RE.lastIndex = 0;
    while (hasDigit && (m = DATE_ISO_RE.exec(clause))) {
      const y = m[1];
      const mo = m[2].padStart(2, '0');
      const d = m[3] ? m[3].padStart(2, '0') : null;
      const dateStr = d ? `${y}-${mo}-${d}` : `${y}-${mo}`;
      const subj = inferSubjectBefore(clause, m.index, 'date');
      addUnit({
        key: `date:${subj}:${dateStr}`,
        type: 'date',
        subject: subj || 'date',
        predicate: 'date',
        value: dateStr,
        polarity: clausePolarity,
        raw: m[0],
        transitionKind,
        clauseIndex,
      });
      structuredCount++;
      markCovered(m[0]);
    }
    DATE_ZH_RE.lastIndex = 0;
    while (hasDigit && (m = DATE_ZH_RE.exec(clause))) {
      const y = m[1];
      const mo = m[2].padStart(2, '0');
      const d = m[3] ? m[3].padStart(2, '0') : null;
      const dateStr = d ? `${y}-${mo}-${d}` : `${y}-${mo}`;
      const subj = inferSubjectBefore(clause, m.index, 'date');
      addUnit({
        key: `date:${subj}:${dateStr}`,
        type: 'date',
        subject: subj || 'date',
        predicate: 'date',
        value: dateStr,
        polarity: clausePolarity,
        raw: m[0],
        transitionKind,
        clauseIndex,
      });
      structuredCount++;
      markCovered(m[0]);
    }

    // A time belongs to an event. A reminder at 09:10 is not a meeting at
    // 09:10. Require a nearby label so log timestamps, ports and ratios do
    // not silently become scheduled events. Keep ordinary proposition units.
    if (/[0-9][:：][0-9]/.test(clause)) {
      CLOCK_EVENT_RE.lastIndex = 0;
      for (const hit of clause.matchAll(CLOCK_EVENT_RE)) {
        const role = (hit[1] || hit[4]).toLowerCase().replace(/[ -]/g, '');
        const clock = (hit[2] || hit[3]).replace('：', ':').padStart(5, '0');
        const subject = CLOCK_EVENT_ROLES.get(role) || role;
        addUnit({
          key: 'clock_binding:' + subject + ':' + clock, type: 'clock_binding',
          subject, predicate: 'at', value: clock, raw: hit[0].trim(),
          polarity: detectPolarity(hit[0]), transitionKind, clauseIndex,
        });
      }
    }

    // ── 5. Numeric Metrics / Thresholds ──────────────────────────────────────
    METRIC_RE.lastIndex = 0;
    while (hasDigit && (m = METRIC_RE.exec(clause))) {
      const metricKey = normalizeSubject(m[1]);
      if (!metricKey || metricKey === 'port' || EN_STOP_WORDS.has(metricKey)) continue;
      const op = m[2].toLowerCase();
      const numVal = m[3];
      const unitSuffix = (m[4] || '').toLowerCase();
      const valStr = `${numVal}${unitSuffix}`;
      addUnit({
        key: `metric:${metricKey}:${valStr}`,
        type: 'metric',
        subject: metricKey,
        predicate: op === 'is' || op === 'was' || op === ':' || op === '=' ? 'metric' : op,
        value: valStr,
        polarity: literalPolarity(clause, m.index, m[0].length),
        raw: m[0].trim(),
        transitionKind,
        clauseIndex,
      });
      structuredCount++;
      markCovered(m[0]);
    }
    METRIC_ZH_RE.lastIndex = 0;
    while (hasDigit && (m = METRIC_ZH_RE.exec(clause))) {
      const metricKey = normalizeSubject(m[1]);
      if (!metricKey || metricKey === '端口' || metricKey === 'port' || ZH_STOP_WORDS.has(metricKey)) continue;
      // An ordinal such as 第 8 轮 is sequence context, not a threshold.
      // Leave it in the proposition instead of contradicting 第 7 轮.
      if (/第$/.test(m[1]) && /^(?:轮|条|个|次|帧)$/.test(m[3])) continue;
      const valStr = `${m[2]}${(m[3] || '').toLowerCase()}`;
      addUnit({
        key: `metric:${metricKey}:${valStr}`,
        type: 'metric',
        subject: metricKey,
        predicate: 'metric',
        value: valStr,
        polarity: literalPolarity(clause, m.index, m[0].length),
        raw: m[0].trim(),
        transitionKind,
        clauseIndex,
      });
      structuredCount++;
      markCovered(m[0]);
    }

    // Keep the object attached to the predicate. "不喜欢香菜" and "喜欢香菜"
    // share a topic, but do not support each other. Do not conflate people.
    for (const part of clause.split(/[,，、]/u)) {
      const claim = part.trim().match(/^(?:(我|本人|用户|他|她|我们|管理员|访客)\s*)?(?:现在|目前|已经|明确|默认)?(不再喜欢|不喜欢|喜欢|偏爱|讨厌|严禁|不允许|禁止|允许)\s*([^?？,，。;；]{1,56})$/u);
      if (!claim || /(?:吗|么|是否|能否|为什么|如何|哪些|还是|或者)/.test(claim[3])) continue;
      const type = /喜欢|偏爱|讨厌/.test(claim[2]) ? 'preference' : 'permission';
      const subject = (claim[1] || '') + '/' + claim[3].toLowerCase().replace(/\s+/g, ' ').replace(/[了的]$/, '');
      const polarity = /^(?:不|讨厌|严禁|禁止)/.test(claim[2]) ? -1 : 1;
      addUnit({ key: type + ':' + subject + ':' + polarity, type, subject,
        predicate:type, value:String(polarity), polarity, raw:claim[0], transitionKind, clauseIndex });
      structuredCount++;
    }

    // ── 6. Boolean / Feature / Deprecation State ─────────────────────────────
    const stateMatches = [];
    EN_STATE_WORDS_RE.lastIndex = 0;
    while ((m = EN_STATE_WORDS_RE.exec(clause))) {
      const st = normalizeStateToken(m[1]);
      if (st) stateMatches.push({ ...st, index: m.index, rawMatch: m[0] });
    }
    ZH_STATE_WORDS_RE.lastIndex = 0;
    while ((m = ZH_STATE_WORDS_RE.exec(clause))) {
      const st = normalizeStateToken(m[1]);
      if (st) stateMatches.push({ ...st, index: m.index, rawMatch: m[0] });
    }
    stateMatches.sort((a, b) => a.index - b.index);
    // "forbid enabling X" is not an evolution from forbidden to enabled.
    // A modal controls its adjacent action; independent clauses stay separate.
    for (let i=stateMatches.length-1;i>0;i--) {
      const modal=stateMatches[i-1], action=stateMatches[i];
      if ((modal.state==='forbidden'||modal.state==='allowed') &&
          (action.state==='enabled'||action.state==='disabled'||action.state===modal.state) &&
          /^(?:\s|自动|默认|重新|直接|立即|再次|主动|随意|擅自|automatically|directly)*$/iu.test(
            clause.slice(modal.index+modal.rawMatch.length,action.index))) stateMatches.splice(i,1);
    }

    if (stateMatches.length > 0) {
      // Check if clause expresses transition between two opposite states (e.g. "changed from enabled to disabled")
      const firstSt = stateMatches[0];
      const lastSt = stateMatches[stateMatches.length - 1];
      const isStateTransition = stateMatches.length >= 2 && (firstSt.state !== lastSt.state || firstSt.polarity !== lastSt.polarity)
        && (Boolean(transitionKind) || /(?:→|->|\bto\b|改为|转为|变为|随后|换成)/i.test(clause));
      const primarySt = isStateTransition ? lastSt : firstSt;
      const fromSt = isStateTransition ? firstSt : null;
      const subj = outcome && /^(?:true|false)$/i.test(firstSt.rawMatch)
        ? ((operation ? operation[1].toLowerCase()+'.' : '') + outcome[1].toLowerCase())
        : inferSubjectBefore(clause, firstSt.index, '');

      // Avoid spurious "on" preposition matches unless clearly a boolean state (e.g. "cache: on" / "telemetry is on")
      const isAmbiguousOn = primarySt.raw === 'on' && !/(?:is|was|=|:|set\s+to|switched|turned)\s+on\b/i.test(clause);
      if (!isAmbiguousOn) {
        // Check if negated in front ("not enabled" -> disabled)
        const preWindow = clause.slice(Math.max(0, primarySt.index - 16), primarySt.index);
        let effState = primarySt.state;
        let effPolarity = primarySt.polarity;
        if (/\b(?:not|never|no\s+longer)\s+$/i.test(preWindow) || /(?:未|不|没有|不再)$/.test(preWindow)) {
          effPolarity = -effPolarity;
          if (effState === 'enabled') effState = 'disabled';
          else if (effState === 'allowed') effState = 'forbidden';
          else if (effState === 'disabled') effState = 'enabled';
        }
        const effectiveSubj = subj || (extractContentTerms(clause).find((t) => !Object.hasOwn(POSITIVE_STATES, t) && !Object.hasOwn(NEGATIVE_STATES, t)) || 'state');
        const stKind = (effState === 'deprecated' || SUPERSEDE_CUE_RE.test(clause))
          ? UNIT_STATUS.SUPERSEDED
          : (isStateTransition ? UNIT_STATUS.CORRECTED : transitionKind);
        addUnit({
          key: `boolean_state:${effectiveSubj}:${effState}`,
          type: 'boolean_state',
          subject: effectiveSubj,
          predicate: 'state',
          value: effState,
          fromValue: fromSt ? fromSt.state : null,
          polarity: effPolarity,
          raw: clause,
          transitionKind: stKind,
          clauseIndex,
        });
        structuredCount++;
        markCovered(primarySt.rawMatch);
      }
    }

    // ── 7. Pointers, CLI Flags & Technical Identifiers ───────────────────────
    PTR_RE.lastIndex = 0;
    while ((m = PTR_RE.exec(clause))) {
      const ptrVal = m[0].toLowerCase();
      addUnit({
        key: `identifier:ptr:${ptrVal}`,
        type: 'identifier',
        subject: ptrVal,
        predicate: 'ptr',
        value: ptrVal,
        polarity: clausePolarity,
        raw: m[0],
        transitionKind,
        clauseIndex,
      });
      structuredCount++;
      markCovered(m[0]);
    }
    const hasFlagPrefix = clause.includes('--');
    CLI_FLAG_RE.lastIndex = 0;
    while (hasFlagPrefix && (m = CLI_FLAG_RE.exec(clause))) {
      const flag = m[1].toLowerCase();
      addUnit({
        key: `identifier:flag:${flag}`,
        type: 'identifier',
        subject: flag,
        predicate: 'flag',
        value: flag,
        polarity: clausePolarity,
        raw: m[1],
        transitionKind,
        clauseIndex,
      });
      structuredCount++;
      markCovered(m[1]);
    }
    CODE_ID_RE.lastIndex = 0;
    while ((m = CODE_ID_RE.exec(clause))) {
      const ident = m[0];
      const low = ident.toLowerCase();
      if (coveredSpans.some((sp) => sp.includes(low))) continue;
      if (EN_STOP_WORDS.has(low)) continue;
      addUnit({
        key: `identifier:${low}`,
        type: 'identifier',
        subject: low,
        predicate: 'identifier',
        value: low,
        polarity: clausePolarity,
        raw: ident,
        transitionKind,
        clauseIndex,
      });
      structuredCount++;
      markCovered(ident);
    }

    // ── 8. Negation / Constraint Rules ───────────────────────────────────────
    if (clausePolarity === -1 && structuredCount === 0) {
      const terms = extractContentTerms(clause);
      if (terms.length >= 2) {
        const coreSubject = terms.slice(0, 3).join('_');
        addUnit({
          key: `negation_rule:${coreSubject}`,
          type: 'negation_rule',
          subject: coreSubject,
          predicate: 'forbid',
          value: terms.join(' '),
          polarity: -1,
          raw: clause,
          terms,
          transitionKind,
          clauseIndex,
        });
        structuredCount++;
        return;
      }
    }

    // ── 9. Key-Value / Declarative Fact ("X is Y", "X: Y", "X 是 Y") ─────────
    if (structuredCount === 0) {
      const kvEn = /^([A-Za-z][A-Za-z0-9_\s-]{1,36}?)\s*(?::|=|\bis\b|\bwas\b|\buses\b|\breturns\b|\bequals\b)\s*(.+)$/i.exec(clause);
      const kvZh = /^([\u4e00-\u9fffA-Za-z0-9_-]{2,20})\s*(?:：|:|是|为|采用|使用)\s*(.+)$/.exec(clause);
      const kv = kvEn || kvZh;
      if (kv) {
        const subj = normalizeSubject(kv[1]);
        const valRaw = kv[2].trim();
        const valTerms = extractContentTerms(valRaw);
        if (subj && !GENERIC_SUBJECT_WORDS.has(subj) && valTerms.length > 0) {
          const valNorm = valTerms.join(' ');
          addUnit({
            key: `kv_fact:${subj}:${valNorm}`,
            type: 'kv_fact',
            subject: subj,
            predicate: 'value',
            value: valNorm,
            polarity: clausePolarity,
            raw: clause,
            terms: [...new Set([...extractContentTerms(subj), ...valTerms])],
            transitionKind,
            clauseIndex,
          });
          structuredCount++;
          return;
        }
      }
    }

    // ── 10. Residual Proposition / Entity Unit (Subsumption-aware) ───────────
    // Only emit a residual proposition if no structured unit already captured
    // this clause, OR if there are >= 3 substantial uncovered content terms.
    const allTerms = extractContentTerms(clause);
    if (allTerms.length === 0) return;

    if (structuredCount === 0) {
      // Filter pure filler clauses (single weak term)
      if (allTerms.length === 1 && allTerms[0].length < 3 && !CJK_CHAR_RE.test(allTerms[0])) return;
      const type = allTerms.length >= 2 ? 'proposition' : 'entity';
      const sig = allTerms.slice(0, 6).join('_');
      addUnit({
        key: `${type}:${sig}`,
        type,
        subject: allTerms[0],
        predicate: type,
        value: allTerms.join(' '),
        polarity: clausePolarity,
        raw: clause,
        terms: allTerms,
        transitionKind,
        clauseIndex,
      });
    } else {
      const uncovered = allTerms.filter((t) => !coveredSpans.some((sp) => sp.includes(t)));
      // Skip emitting extra proposition on explicit transition clauses so old-value tokens don't leak partial support
      if (!transitionKind && uncovered.length >= 3) {
        const sig = uncovered.slice(0, 6).join('_');
        addUnit({
          key: `proposition:${sig}`,
          type: 'proposition',
          subject: uncovered[0],
          predicate: 'proposition',
          value: uncovered.join(' '),
          polarity: clausePolarity,
          raw: clause,
          terms: uncovered,
          transitionKind: null,
          clauseIndex,
        });
      }
    }
  };

  if (!sharedClauses) {
    clauses.forEach(scanClause);
  } else {
    // Capture *before* deduplication. A repeated clause in a new position
    // must consume the original sequence numbers even for discarded units.
    for (let i = 0; i < clauses.length; i++) {
      const clause = clauses[i];
      const cached = sharedClauses.get(clause);
      if (cached) {
        for (const draft of cached) addUnit(draft, i);
        continue;
      }
      // Bound temporary storage only. All clauses still get evaluated.
      if (sharedClauses.size < 256 && clause.length <= 512) {
        recording = [];
        scanClause(clause, i);
        sharedClauses.set(clause, recording);
        recording = null;
      } else {
        scanClause(clause, i);
      }
    }
  }

  const units = [...unitMap.values()];
  const totalWeight = units.reduce((acc, u) => acc + u.weight, 0);
  const density = totalWeight / Math.max(1, estimatedTokens);

  return {
    units,
    totalWeight: round6(totalWeight),
    estimatedTokens,
    density: round6(density),
    clauses,
  };
}

// ── Fast Inverted Index for Target Units ─────────────────────────────────────

function buildTargetIndex(extractedB, exactIndex = null) {
  const byKey = exactIndex || new Map();
  const byTypeSubject = new Map();
  const bySubject = new Map();
  const byType = new Map();
  const byTerm = new Map();
  const byBasename = new Map();
  const allTerms = new Set();

  for (const u of extractedB.units) {
    if (!exactIndex) byKey.set(u.key, u);

    const tsKey = `${u.type}\u0000${u.subject}`;
    if (!byTypeSubject.has(tsKey)) byTypeSubject.set(tsKey, []);
    byTypeSubject.get(tsKey).push(u);

    if (u.subject) {
      if (!bySubject.has(u.subject)) bySubject.set(u.subject, []);
      bySubject.get(u.subject).push(u);
    }

    if (!byType.has(u.type)) byType.set(u.type, []);
    byType.get(u.type).push(u);

    if (u.type === 'file_path') {
      const bn = pathBasename(u.value);
      if (!byBasename.has(bn)) byBasename.set(bn, []);
      byBasename.get(bn).push(u);
    }

    for (const t of u.terms) {
      allTerms.add(t);
      if (!byTerm.has(t)) byTerm.set(t, []);
      byTerm.get(t).push(u);
    }
  }

  return { byKey, byTypeSubject, bySubject, byType, byTerm, byBasename, allTerms, clauses: extractedB.clauses };
}

function classifyConflictStatus(targetUnit, targetClauses) {
  if (targetUnit.transitionKind === UNIT_STATUS.SUPERSEDED) return UNIT_STATUS.SUPERSEDED;
  if (targetUnit.transitionKind === UNIT_STATUS.CORRECTED) return UNIT_STATUS.CORRECTED;
  if (targetUnit.value === 'deprecated') return UNIT_STATUS.SUPERSEDED;
  const rawClause = targetClauses[targetUnit.clauseIndex] || targetUnit.raw || '';
  if (SUPERSEDE_CUE_RE.test(rawClause)) return UNIT_STATUS.SUPERSEDED;
  if (CORRECTION_CUE_RE.test(rawClause)) return UNIT_STATUS.CORRECTED;
  return UNIT_STATUS.CONTRADICTED;
}

function subjectsCompatible(subjA, subjB) {
  if (!subjA || !subjB) return false;
  if (subjA === subjB) return true;
  if (GENERIC_SUBJECT_WORDS.has(subjA) || GENERIC_SUBJECT_WORDS.has(subjB)) return false;
  // Containment on multi-word subject (e.g. "hopfield reranker" vs "hopfield")
  if (subjA.length >= 4 && subjB.length >= 4) {
    if (subjA.includes(subjB) || subjB.includes(subjA)) return true;
  }
  return false;
}

function evaluateUnitAgainstTarget(unitA, targetIdx, options) {
  // 1. Exact key hit — check polarity & whether target actually marks this value as historical `fromValue`
  const exact = targetIdx.byKey.get(unitA.key);
  if (exact) {
    // Negation of an action does not negate a literal identifier in a
    // neutral search. Checkpoint comparisons remain polarity-sensitive.
    const neutralIdentity = options.neutralQueryPropositions === true &&
      (unitA.type === 'file_path' || unitA.type === 'identifier' || unitA.type === 'version');
    if (exact.polarity === unitA.polarity || neutralIdentity) {
      return {
        status: UNIT_STATUS.SUPPORTED,
        support: 1.0,
        matchedUnitId: exact.id,
        conflict: null,
      };
    }
    const status = classifyConflictStatus(exact, targetIdx.clauses);
    return {
      status,
      support: 0.0,
      matchedUnitId: exact.id,
      conflict: {
        unitId: unitA.id,
        type: unitA.type,
        subject: unitA.subject,
        status,
        sourceValue: unitA.value,
        targetValue: exact.value,
        sourcePolarity: unitA.polarity,
        targetPolarity: exact.polarity,
        sourceRaw: unitA.raw,
        targetRaw: exact.raw,
        reason: 'polarity_flip',
      },
    };
  }

  // 2. Check explicit transitions in B where `fromValue` matches unitA.value
  const sameTypeUnits = targetIdx.byType.get(unitA.type) || [];
  for (const cand of sameTypeUnits) {
    if (cand.fromValue && cand.fromValue === unitA.value) {
      const subjOk = unitA.subject === cand.subject
        || unitA.type === 'port_binding'
        || unitA.type === 'identity_name'
        || cand.subject === 'state'
        || unitA.subject === 'state'
        || subjectsCompatible(unitA.subject, cand.subject);
      if (subjOk) {
        const status = classifyConflictStatus(cand, targetIdx.clauses);
        return {
          status,
          support: 0.0,
          matchedUnitId: cand.id,
          conflict: {
            unitId: unitA.id,
            type: unitA.type,
            subject: unitA.subject || cand.subject,
            status,
            sourceValue: unitA.value,
            targetValue: cand.value,
            sourceRaw: unitA.raw,
            targetRaw: cand.raw,
            reason: `explicit_transition:${cand.fromValue}->${cand.value}`,
          },
        };
      }
    }
  }

  // 3. Type-specific structured matching & conflict detection
  if (unitA.type === 'file_path') {
    const bn = pathBasename(unitA.value);
    const matches = targetIdx.byBasename.get(bn) || [];
    for (const cand of matches) {
      if (cand.value === unitA.value || cand.value.endsWith('/' + unitA.value) || unitA.value.endsWith('/' + cand.value)) {
        if (cand.polarity !== unitA.polarity) {
          const status = classifyConflictStatus(cand, targetIdx.clauses);
          return {
            status,
            support: 0.0,
            matchedUnitId: cand.id,
            conflict: {
              unitId: unitA.id,
              type: unitA.type,
              subject: unitA.subject,
              status,
              sourceValue: unitA.value,
              targetValue: cand.value,
              sourceRaw: unitA.raw,
              targetRaw: cand.raw,
              reason: 'path_polarity_flip',
            },
          };
        }
        // Full path in A vs basename-only in B -> partial support (0.7)
        const isCoarserInB = unitA.value.includes('/') && !cand.value.includes('/');
        return {
          status: isCoarserInB ? UNIT_STATUS.PARTIAL : UNIT_STATUS.SUPPORTED,
          support: isCoarserInB ? 0.7 : 1.0,
          matchedUnitId: cand.id,
          conflict: null,
        };
      }
    }
    return { status: UNIT_STATUS.MISSING, support: 0.0, matchedUnitId: null, conflict: null };
  }

  if (unitA.type === 'port_binding' || unitA.type === 'identity_name') {
    for (const cand of sameTypeUnits) {
      if (cand.value === unitA.value) {
        if (cand.polarity !== unitA.polarity) {
          const status = classifyConflictStatus(cand, targetIdx.clauses);
          return {
            status,
            support: 0.0,
            matchedUnitId: cand.id,
            conflict: {
              unitId: unitA.id,
              type: unitA.type,
              subject: unitA.subject,
              status,
              sourceValue: unitA.value,
              targetValue: cand.value,
              sourceRaw: unitA.raw,
              targetRaw: cand.raw,
              reason: `${unitA.type}_polarity_flip`,
            },
          };
        }
        return { status: UNIT_STATUS.SUPPORTED, support: 1.0, matchedUnitId: cand.id, conflict: null };
      }
    }
    // Same type exists in B with a DIFFERENT value -> contradiction / correction / supersession!
    if (sameTypeUnits.length > 0) {
      const cand = sameTypeUnits.find((c) => c.subject === unitA.subject) || sameTypeUnits[0];
      const status = classifyConflictStatus(cand, targetIdx.clauses);
      return {
        status,
        support: 0.0,
        matchedUnitId: cand.id,
        conflict: {
          unitId: unitA.id,
          type: unitA.type,
          subject: unitA.subject,
          status,
          sourceValue: unitA.value,
          targetValue: cand.value,
          sourceRaw: unitA.raw,
          targetRaw: cand.raw,
          reason: `${unitA.type}_value_change`,
        },
      };
    }
    return { status: UNIT_STATUS.MISSING, support: 0.0, matchedUnitId: null, conflict: null };
  }

  if (unitA.type === 'boolean_state') {
    const candidates = sameTypeUnits.filter((c) =>
      c.subject === unitA.subject ||
      c.subject === 'state' ||
      unitA.subject === 'state' ||
      subjectsCompatible(unitA.subject, c.subject),
    );
    // Exact state + polarity match first
    for (const cand of candidates) {
      if (cand.value === unitA.value && cand.polarity === unitA.polarity) {
        return { status: UNIT_STATUS.SUPPORTED, support: 1.0, matchedUnitId: cand.id, conflict: null };
      }
    }
    // Opposite polarity or incompatible state -> conflict/correction/supersession
    for (const cand of candidates) {
      if (cand.polarity !== unitA.polarity || cand.value !== unitA.value) {
        const status = classifyConflictStatus(cand, targetIdx.clauses);
        return {
          status,
          support: 0.0,
          matchedUnitId: cand.id,
          conflict: {
            unitId: unitA.id,
            type: unitA.type,
            subject: unitA.subject,
            status,
            sourceValue: unitA.value,
            targetValue: cand.value,
            sourcePolarity: unitA.polarity,
            targetPolarity: cand.polarity,
            sourceRaw: unitA.raw,
            targetRaw: cand.raw,
            reason: 'boolean_state_flip',
          },
        };
      }
    }
    return { status: UNIT_STATUS.MISSING, support: 0.0, matchedUnitId: null, conflict: null };
  }

  if (unitA.type === 'version' || unitA.type === 'date') {
    const candidates = sameTypeUnits.filter((c) =>
      c.subject === unitA.subject ||
      c.subject === unitA.type ||
      unitA.subject === unitA.type ||
      subjectsCompatible(unitA.subject, c.subject),
    );
    for (const cand of candidates) {
      if (cand.value === unitA.value) {
        return { status: UNIT_STATUS.SUPPORTED, support: 1.0, matchedUnitId: cand.id, conflict: null };
      }
    }
    // Coarser prefix precision in B (e.g. A: v4.3.2, B: v4.3; or A: 2026-12-18, B: 2026-12) -> partial!
    for (const cand of candidates) {
      if (unitA.value.startsWith(cand.value + '.') || unitA.value.startsWith(cand.value + '-')) {
        return { status: UNIT_STATUS.PARTIAL, support: 0.65, matchedUnitId: cand.id, conflict: null };
      }
      if (cand.value.startsWith(unitA.value + '.') || cand.value.startsWith(unitA.value + '-')) {
        return { status: UNIT_STATUS.SUPPORTED, support: 1.0, matchedUnitId: cand.id, conflict: null };
      }
    }
    if (candidates.length > 0) {
      const cand = candidates[0];
      const status = classifyConflictStatus(cand, targetIdx.clauses);
      return {
        status,
        support: 0.0,
        matchedUnitId: cand.id,
        conflict: {
          unitId: unitA.id,
          type: unitA.type,
          subject: unitA.subject,
          status,
          sourceValue: unitA.value,
          targetValue: cand.value,
          sourceRaw: unitA.raw,
          targetRaw: cand.raw,
          reason: `${unitA.type}_mismatch`,
        },
      };
    }
    return { status: UNIT_STATUS.MISSING, support: 0.0, matchedUnitId: null, conflict: null };
  }

  if (unitA.type === 'clock_binding' || unitA.type === 'preference' || unitA.type === 'permission') {
    const other = targetIdx.byTypeSubject.get(unitA.type + '\u0000' + unitA.subject)?.[0];
    if (!other) return { status: UNIT_STATUS.MISSING, support: 0, matchedUnitId: null, conflict: null };
    const status = classifyConflictStatus(other, targetIdx.clauses);
    return { status, support: 0, matchedUnitId: other.id, conflict: {
      type: unitA.type, unitId: unitA.id, subject: unitA.subject, status,
      sourceValue: unitA.value, targetValue: other.value, sourceRaw: unitA.raw,
      targetRaw: other.raw, reason: unitA.type === 'clock_binding' ? 'clock_role_mismatch' : 'predicate_polarity_flip',
    } };
  }
  if (unitA.type === 'metric' || unitA.type === 'kv_fact') {
    const candidates = sameTypeUnits.filter((c) => subjectsCompatible(unitA.subject, c.subject));
    for (const cand of candidates) {
      if (cand.value === unitA.value && cand.polarity === unitA.polarity) {
        return { status: UNIT_STATUS.SUPPORTED, support: 1.0, matchedUnitId: cand.id, conflict: null };
      }
    }
    if (candidates.length > 0) {
      // For kv_fact, check partial value overlap before declaring contradiction
      if (unitA.type === 'kv_fact') {
        const aValTerms = extractContentTerms(unitA.value);
        let bestOverlap = 0;
        let bestCand = null;
        for (const cand of candidates) {
          const bValSet = new Set(extractContentTerms(cand.value));
          let hit = 0;
          for (const t of aValTerms) if (bValSet.has(t)) hit++;
          const ratio = aValTerms.length ? hit / aValTerms.length : 0;
          if (ratio > bestOverlap) {
            bestOverlap = ratio;
            bestCand = cand;
          }
        }
        if (bestCand && bestCand.polarity === unitA.polarity) {
          if (bestOverlap >= options.fullSupportThreshold) {
            return { status: UNIT_STATUS.SUPPORTED, support: 1.0, matchedUnitId: bestCand.id, conflict: null };
          }
          if (bestOverlap >= options.partialSupportMin) {
            return { status: UNIT_STATUS.PARTIAL, support: round6(bestOverlap), matchedUnitId: bestCand.id, conflict: null };
          }
        }
      }
      const cand = candidates[0];
      const status = classifyConflictStatus(cand, targetIdx.clauses);
      return {
        status,
        support: 0.0,
        matchedUnitId: cand.id,
        conflict: {
          unitId: unitA.id,
          type: unitA.type,
          subject: unitA.subject,
          status,
          sourceValue: unitA.value,
          targetValue: cand.value,
          sourceRaw: unitA.raw,
          targetRaw: cand.raw,
          reason: `${unitA.type}_value_conflict`,
        },
      };
    }
    // Check if subject itself is mentioned in B without exact metric value -> partial support
    if (unitA.type === 'metric' && unitA.subject && targetIdx.allTerms.has(unitA.subject)) {
      return { status: UNIT_STATUS.PARTIAL, support: 0.35, matchedUnitId: null, conflict: null };
    }
    return { status: UNIT_STATUS.MISSING, support: 0.0, matchedUnitId: null, conflict: null };
  }

  if (unitA.type === 'identifier') {
    if (targetIdx.allTerms.has(unitA.value)) {
      const hittingUnits = targetIdx.byTerm.get(unitA.value) || [];
      const flipped = hittingUnits.find((c) => c.polarity !== unitA.polarity && c.terms.length <= unitA.terms.length + 3);
      if (flipped && unitA.polarity === -1) {
        const status = classifyConflictStatus(flipped, targetIdx.clauses);
        return {
          status,
          support: 0.0,
          matchedUnitId: flipped.id,
          conflict: {
            unitId: unitA.id,
            type: unitA.type,
            subject: unitA.subject,
            status,
            sourceValue: unitA.value,
            targetValue: flipped.value,
            sourceRaw: unitA.raw,
            targetRaw: flipped.raw,
            reason: 'identifier_polarity_flip',
          },
        };
      }
      return { status: UNIT_STATUS.SUPPORTED, support: 1.0, matchedUnitId: hittingUnits[0]?.id ?? null, conflict: null };
    }
    return { status: UNIT_STATUS.MISSING, support: 0.0, matchedUnitId: null, conflict: null };
  }

  // 4. Negation rule / Proposition / Entity lexical-semantic matching via inverted term index
  const termsA = unitA.terms;
  if (!termsA || termsA.length === 0) {
    return { status: UNIT_STATUS.MISSING, support: 0.0, matchedUnitId: null, conflict: null };
  }

  // Gather candidate units in B that share at least one term with unitA
  const candCounts = new Map();
  for (const t of termsA) {
    const list = targetIdx.byTerm.get(t);
    if (!list) continue;
    for (const cand of list) {
      candCounts.set(cand, (candCounts.get(cand) || 0) + 1);
    }
  }

  let bestCand = null;
  let bestScore = 0;
  let bestOppositeCand = null;
  let bestOppositeScore = 0;
  const allowNegativeAnswer = options.neutralQueryPropositions === true
    && unitA.type === 'proposition';

  for (const [cand, overlapCount] of candCounts.entries()) {
    const ratio = overlapCount / termsA.length;
    if (allowNegativeAnswer || cand.polarity === unitA.polarity) {
      if (ratio > bestScore) {
        bestScore = ratio;
        bestCand = cand;
      }
    } else if (ratio > bestOppositeScore) {
      bestOppositeScore = ratio;
      bestOppositeCand = cand;
    }
  }

  // High overlap with opposite polarity -> contradiction / correction / supersession!
  if (!allowNegativeAnswer && bestOppositeCand && bestOppositeScore >= 0.55 && bestOppositeScore >= bestScore) {
    const status = classifyConflictStatus(bestOppositeCand, targetIdx.clauses);
    return {
      status,
      support: 0.0,
      matchedUnitId: bestOppositeCand.id,
      conflict: {
        unitId: unitA.id,
        type: unitA.type,
        subject: unitA.subject,
        status,
        sourceValue: unitA.value,
        targetValue: bestOppositeCand.value,
        sourcePolarity: unitA.polarity,
        targetPolarity: bestOppositeCand.polarity,
        sourceRaw: unitA.raw,
        targetRaw: bestOppositeCand.raw,
        reason: 'proposition_polarity_flip',
      },
    };
  }

  // Also compute union term coverage across B (handles a single proposition in A split across 2 sentences in B)
  let unionHits = 0;
  for (const t of termsA) {
    if (targetIdx.allTerms.has(t)) unionHits++;
  }
  const unionRatio = unionHits / termsA.length;
  // Use single-unit match if strong, or blend when multi-clause target covers all terms of a non-negated proposition
  const effectiveRatio = (unitA.polarity === -1 && !allowNegativeAnswer)
    ? bestScore
    : Math.max(bestScore, unionRatio >= options.fullSupportThreshold ? unionRatio : (bestScore * 0.7 + unionRatio * 0.3));

  if (effectiveRatio >= options.fullSupportThreshold) {
    return {
      status: UNIT_STATUS.SUPPORTED,
      support: 1.0,
      matchedUnitId: bestCand?.id ?? null,
      conflict: null,
    };
  }
  if (effectiveRatio >= options.partialSupportMin) {
    return {
      status: UNIT_STATUS.PARTIAL,
      support: round6(effectiveRatio),
      matchedUnitId: bestCand?.id ?? null,
      conflict: null,
    };
  }

  return { status: UNIT_STATUS.MISSING, support: 0.0, matchedUnitId: null, conflict: null };
}

function evaluateOneWay(extractedA, extractedB, options, targetIndexes = null) {
  const unitsA = extractedA.units;
  const totalWeightA = extractedA.totalWeight;
  const criticalWeightThreshold = boundedOption(options, 'criticalWeightThreshold', DEFAULT_OPTIONS.criticalWeightThreshold, 0, MAX_UNIT_WEIGHT);
  if (unitsA.length === 0 || totalWeightA <= 0) {
    return {
      inheritance: 0,
      conflictRate: 0,
      missingRate: 0,
      partialLossRate: 0,
      unitBreakdown: [],
      missingCritical: [],
      conflicts: [],
      counts: {
        total: 0,
        supported: 0,
        partial: 0,
        missing: 0,
        contradicted: 0,
        corrected: 0,
        superseded: 0,
      },
    };
  }

  const customResolver = typeof options.supportResolver === 'function' ? options.supportResolver : null;
  // Exact matches (including negated ones) need only the key and original
  // clause. Defer the other five indexes until the first miss. External
  // resolvers always receive the same complete index as before.
  let targetIdx = targetIndexes?.get(extractedB);
  if (customResolver) {
    targetIdx = buildTargetIndex(extractedB);
  } else if (!targetIdx) {
    const byKey = new Map();
    for (const u of extractedB.units) byKey.set(u.key, u);
    targetIdx = { byKey, clauses: extractedB.clauses };
    targetIndexes?.set(extractedB, targetIdx);
  }

  let weightedSupport = 0;
  let weightedConflict = 0;
  let weightedMissing = 0;
  let weightedPartialLoss = 0;

  const unitBreakdown = [];
  const missingCritical = [];
  const conflicts = [];
  const counts = {
    total: unitsA.length,
    supported: 0,
    partial: 0,
    missing: 0,
    contradicted: 0,
    corrected: 0,
    superseded: 0,
  };

  for (const unitA of unitsA) {
    if (!customResolver && !targetIdx.byType && !targetIdx.byKey.has(unitA.key)) {
      targetIdx = buildTargetIndex(extractedB, targetIdx.byKey);
      targetIndexes?.set(extractedB, targetIdx);
    }
    const rawEvalRes = customResolver
      ? customResolver(unitA, extractedB, targetIdx)
      : evaluateUnitAgainstTarget(unitA, targetIdx, options);
    const evalRes = rawEvalRes && typeof rawEvalRes === 'object' ? rawEvalRes : {};
    let status = VALID_UNIT_STATUSES.has(evalRes.status) ? evalRes.status : UNIT_STATUS.MISSING;
    const rawSupport = safeNumber(evalRes.support);
    let support = CONFLICT_STATUSES.has(status) || status === UNIT_STATUS.MISSING
      ? 0.0
      : rawSupport === null ? 0.0 : clamp01(rawSupport);
    if (status === UNIT_STATUS.SUPPORTED && support < 1) status = UNIT_STATUS.PARTIAL;
    if (status === UNIT_STATUS.PARTIAL && support <= 0) status = UNIT_STATUS.MISSING;

    if (Object.hasOwn(counts, status)) counts[status] += 1;

    weightedSupport += unitA.weight * support;
    if (CONFLICT_STATUSES.has(status)) {
      weightedConflict += unitA.weight;
      conflicts.push(evalRes.conflict || {
        unitId: unitA.id,
        type: unitA.type,
        subject: unitA.subject,
        status,
        sourceValue: unitA.value,
        targetValue: null,
        sourceRaw: unitA.raw,
        targetRaw: '',
        reason: 'conflict',
      });
    } else if (status === UNIT_STATUS.MISSING) {
      weightedMissing += unitA.weight;
       if (unitA.weight >= criticalWeightThreshold) {
        missingCritical.push({
          unitId: unitA.id,
          type: unitA.type,
          subject: unitA.subject,
          value: unitA.value,
          weight: unitA.weight,
          raw: unitA.raw,
        });
      }
    } else if (status === UNIT_STATUS.PARTIAL) {
      weightedPartialLoss += unitA.weight * (1 - support);
    }

    unitBreakdown.push({
      unitId: unitA.id,
      key: unitA.key,
      type: unitA.type,
      subject: unitA.subject,
      predicate: unitA.predicate,
      value: unitA.value,
      polarity: unitA.polarity,
      weight: unitA.weight,
      support: round6(support),
      status,
      matchedUnitId: evalRes.matchedUnitId ?? null,
      raw: unitA.raw,
    });
  }

  return {
    inheritance: round6(weightedSupport / totalWeightA),
    conflictRate: round6(weightedConflict / totalWeightA),
    missingRate: round6(weightedMissing / totalWeightA),
    partialLossRate: round6(weightedPartialLoss / totalWeightA),
    unitBreakdown,
    missingCritical,
    conflicts,
    counts,
  };
}

// Use the same unique key intersection for both symmetric diagnostics.
function symmetricBaselines(extractedA, extractedB) {
  const keysA = new Set(extractedA.units.map(unit => unit.key));
  const keysB = new Set(extractedB.units.map(unit => unit.key));
  let intersection = 0;
  for (const key of keysA) if (keysB.has(key)) intersection += 1;
  const union = keysA.size + keysB.size - intersection;
  return {
    symmetricCosine: intersection ? round6(intersection / Math.sqrt(keysA.size * keysB.size)) : 0,
    symmetricJaccard: union ? round6(intersection / union) : 1,
  };
}

function summarizeConflictMeasure(unitBreakdown, totalWeight) {
  const masses = {
    contradicted: 0,
    corrected: 0,
    superseded: 0,
  };
  for (const unit of unitBreakdown) {
    if (Object.hasOwn(masses, unit.status)) masses[unit.status] += unit.weight;
  }
  const denominator = Number.isFinite(totalWeight) && totalWeight > 0 ? totalWeight : 0;
  const rates = Object.fromEntries(Object.entries(masses).map(([status, weight]) => [
    status,
    denominator > 0 ? round6(weight / denominator) : 0,
  ]));
  return {
    ...rates,
    total: round6(rates.contradicted + rates.corrected + rates.superseded),
    weights: Object.fromEntries(Object.entries(masses).map(([status, weight]) => [status, round6(weight)])),
  };
}

/** Return de-duplicated information mass per estimated token for a text or unit set. */
export function computeInformationDensity(input, opts = {}) {
  const extracted = extractInformationUnits(input, opts);
  const density = Number.isFinite(extracted.density) && extracted.density > 0 ? extracted.density : 0;
  return {
    density,
    rho: density,
    effectiveInformationMass: Number.isFinite(extracted.totalWeight) ? extracted.totalWeight : 0,
    totalWeight: Number.isFinite(extracted.totalWeight) ? extracted.totalWeight : 0,
    estimatedTokens: Number.isFinite(extracted.estimatedTokens) ? extracted.estimatedTokens : 0,
    unitCount: extracted.units.length,
    units: extracted.units,
  };
}

/**
 * Compute Directed Information Inheritance I(A -> B), Reverse I(B -> A),
 * independent conflict/correction/supersession rate C(A -> B), and
 * natural-language information densities rho(A), rho(B).
 */
export function computeDirectedInheritance(sourceA, targetB, opts = {}) {
  const options = { ...DEFAULT_OPTIONS, ...opts };
  // User-supplied resolvers can inspect and mutate units. Preserve their
  // independent object identities, including nested term arrays.
  const shared = typeof options.supportResolver !== 'function' &&
    typeof sourceA === 'string' && typeof targetB === 'string' ? new Map() : null;
  return scorePreparedInheritance(extractUnits(sourceA, options, shared), targetB, options, shared);
}

function scorePreparedInheritance(extractedA, targetB, options, shared = null) {
  const extractedB = extractUnits(targetB, options, shared);

  const forward = evaluateOneWay(extractedA, extractedB, options);
  const reverse = options.skipReverse === true
    ? { inheritance: 0, conflictRate: 0 }
    : evaluateOneWay(extractedB, extractedA, options);

  const densityA = extractedA.density;
  const densityB = extractedB.density;
  const densityRatio = densityA > 0
    ? round6(Math.min(1_000_000_000, densityB / densityA))
    : 0;
  const asymmetry = round6(forward.inheritance - reverse.inheritance);
  const {symmetricCosine, symmetricJaccard} = symmetricBaselines(extractedA, extractedB);
  const conflictMeasure = summarizeConflictMeasure(forward.unitBreakdown, extractedA.totalWeight);

  return {
    inheritance: forward.inheritance,
    reverseInheritance: reverse.inheritance,
    asymmetry,
    conflictRate: forward.conflictRate,
    C: conflictMeasure,
    missingRate: forward.missingRate,
    partialLossRate: forward.partialLossRate,
    conservationSum: round6(forward.inheritance + forward.partialLossRate + forward.missingRate + forward.conflictRate),
    densityA,
    densityB,
    densityRatio,
    tokensA: extractedA.estimatedTokens,
    tokensB: extractedB.estimatedTokens,
    totalWeightA: extractedA.totalWeight,
    totalWeightB: extractedB.totalWeight,
    unitCountA: extractedA.units.length,
    unitCountB: extractedB.units.length,
    symmetricCosine,
    symmetricJaccard,
    counts: forward.counts,
    unitBreakdown: forward.unitBreakdown,
    missingCritical: forward.missingCritical,
    conflicts: forward.conflicts,
  };
}

/**
 * Asymmetric query containment scorer I(Q -> D) for ECHO retrieval.
 * Rescues short queries buried inside long passages where symmetric cosine/Jaccard
 * similarity is diluted by unrelated extra content in D.
 */
export function scoreQueryCoverage(query, candidateText, opts = {}) {
  const options = { ...DEFAULT_OPTIONS, ...opts };
  return coverageFromInheritance(computeDirectedInheritance(query, candidateText, options), options);
}

// Query normalization, including deduplication, happens once per shortlist.
// The closure never retains target documents or crosses viewer boundaries.
export function compileQueryCoverage(query, opts = {}) {
  const options = { ...DEFAULT_OPTIONS, ...opts };
  const source = extractInformationUnits(query, options);
  return target => coverageFromInheritance(scorePreparedInheritance(source, target, options), options);
}

/**
 * One retrieval, one immutable shortlist. Keep the full directed comparison's
 * normalization and rounding, including the handling of clause positions.
 * Pairwise revision checks consume only forward support and the conflict vector.
 * No caller-provided resolver or weight table is shared across candidates.
 */
export function compileShortlistScorers(query, neutralQueryPropositions = false) {
  const clauses = new Map();
  const revisionUnits = new WeakMap();
  const targetIndexes = new WeakMap();
  const revisionOptions = { ...DEFAULT_OPTIONS, skipReverse: true, maxTextChars: 1200 };
  const coverageOptions = { ...DEFAULT_OPTIONS, skipReverse: true, maxTextChars: 12_000, neutralQueryPropositions };
  const source = extractInformationUnits(query, coverageOptions);
  const normalize = (record) => {
    const previous = revisionUnits.get(record);
    const text = String(record.text ?? '');
    if (previous?.text === text) return previous.units;
    const extracted = extractUnits(text, revisionOptions, clauses);
    // Mirrors computeDirectedInheritance(extractedOlder, extractedNewer).
    const units = extractInformationUnits(extracted, revisionOptions);
    revisionUnits.set(record, { text, units });
    return units;
  };
  return {
    coverage(text) {
      const result = scorePreparedInheritance(source, text, coverageOptions, clauses);
      return coverageFromInheritance(result, coverageOptions);
    },
    revision(older, newer) {
      const first = normalize(older);
      const forward = evaluateOneWay(first, normalize(newer), revisionOptions, targetIndexes);
      return {
        inheritance: forward.inheritance,
        C: summarizeConflictMeasure(forward.unitBreakdown, first.totalWeight),
      };
    },
  };
}

function coverageFromInheritance(result, options) {
  const hasSupersessionOrCorrection = result.conflicts.some(
    (c) => c.status === UNIT_STATUS.SUPERSEDED || c.status === UNIT_STATUS.CORRECTED,
  );
  const hasPureContradiction = result.conflicts.some(
    (c) => c.status === UNIT_STATUS.CONTRADICTED,
  );

  // Conflict-aware effective retrieval score:
  //   - Pure support boosts effectiveScore directly via I(Q -> D)
  //   - Pure contradiction penalizes effectiveScore
  //   - Explicit correction/supersession records (e.g. "port 7310 -> 8080") may receive
  //     a configurable supersession awareness adjustment instead of blind erasure.
  let effectiveScore = result.inheritance;
  if (result.conflictRate > 0) {
    if (hasSupersessionOrCorrection && !hasPureContradiction && options.supersessionBonus > 0) {
      effectiveScore = clamp01(result.inheritance + options.supersessionBonus * result.conflictRate);
    } else {
      effectiveScore = clamp01(result.inheritance * (1 - options.conflictPenalty * result.conflictRate));
    }
  }

  return {
    coverage: result.inheritance,
    reverseCoverage: result.reverseInheritance,
    asymmetry: result.asymmetry,
    conflictRate: result.conflictRate,
    C: result.C,
    effectiveScore: round6(effectiveScore),
    symmetricCosine: result.symmetricCosine,
    asymmetryRescueGain: round6(Math.max(0, result.inheritance - result.symmetricCosine)),
    densityCandidate: result.densityB,
    hasConflicts: result.conflicts.length > 0,
    hasSupersessionOrCorrection,
    hasPureContradiction,
    conflicts: result.conflicts,
    missingCritical: result.missingCritical,
    unitBreakdown: result.unitBreakdown,
  };
}

function finiteUnitInterval(value) {
  const number = safeNumber(value);
  return number !== null ? clamp01(number) : 0;
}

function readConflictRates(value) {
  const rates = value && typeof value === 'object' ? value : {};
  return {
    contradicted: finiteUnitInterval(rates.contradicted ?? rates.contradictionRate),
    corrected: finiteUnitInterval(rates.corrected ?? rates.correctionRate),
    superseded: finiteUnitInterval(rates.superseded ?? rates.supersessionRate),
  };
}

/**
 * Join normalized retrieval evidence, directed query coverage, temporal status,
 * and an optional Huanqi audit without adding duplicate inheritance features.
 *
 * Input shape:
 *   { query, document, graph: { W_j, I_j, R_j }, temporal: { C, state, direction },
 *     compression: { originalText, summaryText }, oldDocument, newDocument }
 * W_j, I_j, R_j are mapped to [0, 1]. Query coverage is merged into I_j with
 * max(), then S_j = W_j + max(I_j, R_j) is normalized by its upper bound 2.
 */
export function computeUnifiedEchoHuanqiScore(input = {}, opts = {}) {
  const payload = input && typeof input === 'object' ? input : {};
  const options = { ...DEFAULT_OPTIONS, ...opts };
  const graph = payload.graph && typeof payload.graph === 'object' ? payload.graph : payload;
  const temporal = payload.temporal && typeof payload.temporal === 'object' ? payload.temporal : {};
  const query = String(payload.query ?? '');
  const document = String(payload.document ?? payload.candidate?.text ?? payload.candidate?.content ?? '');
  const graphW = finiteUnitInterval(graph.W_j ?? graph.W ?? payload.W_j ?? payload.baseScore);
  const graphI = finiteUnitInterval(graph.I_j ?? graph.I ?? payload.I_j);
  const graphR = finiteUnitInterval(graph.R_j ?? graph.R ?? payload.R_j);
  const queryCoverage = query.trim() && document.trim()
    ? scoreQueryCoverage(query, document, options)
    : null;
  const directedCoverage = finiteUnitInterval(queryCoverage?.coverage);

  // Directed query coverage and inherited graph activation express overlapping
  // support, so max() selects the stronger observation once.
  const inheritedEvidence = Math.max(graphI, directedCoverage);
  const graphRaw = graphW + Math.max(inheritedEvidence, graphR);
  const graphScore = finiteUnitInterval(graphRaw / 2);
  const rates = readConflictRates(temporal.C ?? payload.C);
  const currentQuery = temporal.isCurrentQuery === true || temporal.direction === 'latest';
  const contradictionPenalty = finiteUnitInterval(options.unifiedContradictionPenalty ?? 0.5);
  const supersessionPenalty = finiteUnitInterval(options.unifiedSupersessionPenalty ?? 0.5);
  const unresolvedPenalty = finiteUnitInterval(options.unifiedUnresolvedPenalty ?? 0.5);
  const temporalConflict = rates.contradicted * contradictionPenalty;
  const temporalEvolution = currentQuery
    ? rates.superseded * supersessionPenalty
      + (temporal.isOlderVersion === true ? rates.corrected * supersessionPenalty : 0)
    : 0;
  const unresolved = temporal.state === 'CONFLICT_UNRESOLVED' || temporal.conflictUnresolved === true;
  const temporalFactor = finiteUnitInterval(1 - temporalConflict - temporalEvolution - (unresolved ? unresolvedPenalty : 0));

  let queryConflictFactor = 1;
  if (queryCoverage?.hasConflicts) {
    const penalty = finiteUnitInterval(options.conflictPenalty);
    queryConflictFactor = finiteUnitInterval(1 - penalty * finiteUnitInterval(queryCoverage.conflictRate));
  }
  let score = finiteUnitInterval(graphScore * temporalFactor * queryConflictFactor);

  const compression = payload.compression && typeof payload.compression === 'object' ? payload.compression : {};
  const originalText = compression.originalText ?? payload.originalText;
  const summaryText = compression.summaryText ?? payload.summaryText;
  const compressionAudit = originalText != null && summaryText != null
    ? auditHuanqiCompression(originalText, summaryText, options)
    : null;
  if (compressionAudit && !compressionAudit.pass) score = 0;

  let contextFold = null;
  const oldDocument = payload.oldDocument ?? payload.oldText;
  const newDocument = payload.newDocument ?? payload.newText;
  if (oldDocument != null && newDocument != null) {
    const inheritance = computeDirectedInheritance(oldDocument, newDocument, options);
    const temporalRates = readConflictRates(temporal.C ?? payload.C);
    const oldMetadata = payload.oldMetadata ?? (oldDocument && typeof oldDocument === 'object' ? oldDocument : null);
    const newMetadata = payload.newMetadata ?? (newDocument && typeof newDocument === 'object' ? newDocument : null);
    const metadataRelation = explicitTemporalRelation(
      { id: resolvePassageId(oldMetadata, 0), order: 0, rawItem: oldMetadata, text: resolvePassageText(oldDocument) },
      { id: resolvePassageId(newMetadata, 1), order: 1, rawItem: newMetadata, text: resolvePassageText(newDocument) },
    );
    const temporalConflictFree = Object.values(temporalRates).every((rate) => rate === 0)
      && temporal.conflictUnresolved !== true
      && temporal.state !== 'CONFLICT_UNRESOLVED'
      && metadataRelation === null;
    const thresholdValue = safeNumber(options.foldThreshold ?? options.dedupThreshold);
    const threshold = thresholdValue !== null ? clamp01(thresholdValue) : DEFAULT_OPTIONS.dedupThreshold;
    contextFold = {
      inheritance: inheritance.inheritance,
      threshold,
      semanticC: inheritance.C,
      temporalC: temporalRates,
      metadataRelation,
      eligible: inheritance.inheritance >= threshold
        && inheritance.C.total === 0
        && temporalConflictFree,
    };
  }

  return {
    score,
    graphScore,
    graphRaw,
    graphComponents: {
      W_j: graphW,
      I_j: graphI,
      R_j: graphR,
      queryCoverage: directedCoverage,
      mergedInheritance: inheritedEvidence,
    },
    queryCoverage,
    temporal: {
      state: temporal.state ?? 'UNSPECIFIED',
      C: rates,
      factor: temporalFactor,
      unresolved,
    },
    compressionAudit,
    contextFold,
  };
}

function resolvePassageText(item) {
  if (typeof item === 'string') return item;
  if (item && typeof item === 'object') {
    return String(item.text ?? item.content ?? item.snippet ?? item.summary ?? '');
  }
  return '';
}

function resolvePassageId(item, idx) {
  if (item && typeof item === 'object') {
    const id = item.id ?? item.ptr ?? item.key ?? item.rowId;
    if (id !== undefined && id !== null) return String(id);
  }
  return `p_${idx}`;
}

function resolvePassageOrder(item, idx) {
  if (item && typeof item === 'object') {
    const rawTime = item.ts ?? item.recordedAt ?? item.createdAt ?? item.seq ?? item.ordinal;
    const ts = safeNumber(rawTime);
    if (ts !== null) return ts;
    const parsed = Date.parse(rawTime == null ? '' : String(rawTime));
    if (Number.isFinite(parsed)) return parsed;
  }
  return idx;
}

function passageIdentitySet(item, fallbackId) {
  const ids = new Set([String(fallbackId)]);
  if (item && typeof item === 'object') {
    for (const value of [item.id, item.ptr, item.key, item.rowId, item.moId, item.ref]) {
      if (value !== undefined && value !== null && String(value).trim()) ids.add(String(value).trim());
    }
  }
  return ids;
}

function explicitTemporalRelation(older, newer) {
  const oldIds = passageIdentitySet(older.rawItem, older.id);
  const newIds = passageIdentitySet(newer.rawItem, newer.id);
  const oldItem = older.rawItem && typeof older.rawItem === 'object' ? older.rawItem : {};
  const newItem = newer.rawItem && typeof newer.rawItem === 'object' ? newer.rawItem : {};
  const pointsTo = (value, ids) => (Array.isArray(value) ? value : value == null ? [] : [value])
    .some((id) => ids.has(String(id).trim()));
  const correctionState = [oldItem, newItem].some((item) =>
    item.corrected === true || item.isCorrected === true
      || /^(?:corrected|correction)$/i.test(String(item.temporalStatus ?? item.evolution ?? '')),
  );
  const supersessionState = oldItem.superseded === true || oldItem.isSuperseded === true
    || newItem.superseded === true || newItem.isSuperseded === true
    || oldItem.validUntil != null || oldItem.validTo != null
    || pointsTo(oldItem.supersededBy, newIds)
    || pointsTo(newItem.supersedesId ?? newItem.supersedesIds, oldIds)
    || pointsTo(newItem.supersedes, oldIds)
    || [oldItem, newItem].some((item) => /^(?:superseded|supersession|retired)$/i.test(String(item.temporalStatus ?? item.evolution ?? '')));
  if (correctionState) return UNIT_STATUS.CORRECTED;
  if (supersessionState) return UNIT_STATUS.SUPERSEDED;
  if ([oldItem, newItem].some((item) => item.temporalConflict === true || item.conflictUnresolved === true)) {
    return UNIT_STATUS.CONTRADICTED;
  }
  return null;
}

/**
 * Directed Subsumption Filter for ECHO / Huanqi Context Packing.
 *
 * Folds an older/smaller passage P_old into P_new ONLY WHEN:
 *   1. I(P_old -> P_new) >= threshold (default 0.85)
 *   2. conflicts.length === 0 (NEVER silently folds contradicted/corrected/superseded history!)
 *
 * When conflicts exist between P_old and P_new, BOTH are kept and linked via
 * `supersessionChains[]` so downstream packers (e.g. Blume-Capel dSB state -1)
 * can emit counterfactual warnings rather than silently erasing history.
 */
export function deduplicateContextByInheritance(passages, opts = {}) {
  const options = { ...DEFAULT_OPTIONS, ...opts };
  const thresholdValue = safeNumber(options.threshold);
  const threshold = clamp01(thresholdValue !== null ? thresholdValue : options.dedupThreshold);
  const list = Array.isArray(passages) ? passages : [];
  if (list.length === 0) {
    return { kept: [], folded: [], supersessionChains: [], stats: { inputCount: 0, keptCount: 0, foldedCount: 0, conflictLinks: 0 } };
  }

  // Pre-extract all passages once -> O(N) extraction
  const prepared = list.map((rawItem, idx) => {
    const text = resolvePassageText(rawItem);
    const extracted = extractInformationUnits(text, options);
    return {
      idx,
      id: resolvePassageId(rawItem, idx),
      order: resolvePassageOrder(rawItem, idx),
      rawItem,
      text,
      extracted,
    };
  });

  const foldedBy = new Map();       // oldIdx -> { intoIdx, intoId, inheritance, reverseInheritance }
  const foldedInto = new Map();     // newIdx -> Array<{ foldedId, inheritance }>
  const supersessionChains = [];
  const conflictLinksByIdx = new Map();

  for (let i = 0; i < prepared.length; i++) {
    for (let j = i + 1; j < prepared.length; j++) {
      const a = prepared[i];
      const b = prepared[j];

      // Determine chronological older -> newer ordering (tie-break by index)
      const older = a.order <= b.order ? a : b;
      const newer = older === a ? b : a;

      const fwd = evaluateOneWay(older.extracted, newer.extracted, options);
      const rev = evaluateOneWay(newer.extracted, older.extracted, options);
      const metadataRelation = explicitTemporalRelation(older, newer);

      // Independent conflict/correction/supersession guard: NEVER silently fold!
      const allConflicts = [...fwd.conflicts, ...rev.conflicts];
      if (allConflicts.length > 0 || metadataRelation) {
        const primaryStatus = fwd.conflicts[0]?.status || rev.conflicts[0]?.status || metadataRelation || UNIT_STATUS.CONTRADICTED;
        const preservedConflicts = fwd.conflicts.length > 0
          ? fwd.conflicts
          : rev.conflicts.length > 0
            ? rev.conflicts
            : [{ status: metadataRelation, reason: 'explicit_bitemporal_metadata', sourceRaw: older.text, targetRaw: newer.text }];
        const chain = {
          oldId: older.id,
          newId: newer.id,
          relation: primaryStatus,
          conflictRate: fwd.conflictRate || rev.conflictRate,
          inheritanceOldToNew: fwd.inheritance,
          inheritanceNewToOld: rev.inheritance,
          semanticC: summarizeConflictMeasure(fwd.unitBreakdown, older.extracted.totalWeight),
          temporalRelation: metadataRelation,
          conflicts: preservedConflicts,
        };
        supersessionChains.push(chain);
        if (!conflictLinksByIdx.has(older.idx)) conflictLinksByIdx.set(older.idx, []);
        if (!conflictLinksByIdx.has(newer.idx)) conflictLinksByIdx.set(newer.idx, []);
        conflictLinksByIdx.get(older.idx).push({ peerId: newer.id, role: 'superseded_or_older', relation: primaryStatus });
        conflictLinksByIdx.get(newer.idx).push({ peerId: older.id, role: 'superseder_or_newer', relation: primaryStatus });
        continue;
      }

      // Clean subsumption check (zero conflicts)
      const oldSubsumedByNew = fwd.inheritance >= threshold && older.extracted.units.length > 0;
      const newSubsumedByOld = rev.inheritance >= threshold && newer.extracted.units.length > 0;

      if (oldSubsumedByNew && !foldedBy.has(older.idx) && !foldedBy.has(newer.idx)) {
        // Fold older into newer (even on mutual equivalence, prefer newer/larger)
        foldedBy.set(older.idx, {
          foldedId: older.id,
          intoId: newer.id,
          intoIdx: newer.idx,
          inheritance: fwd.inheritance,
          reverseInheritance: rev.inheritance,
        });
        if (!foldedInto.has(newer.idx)) foldedInto.set(newer.idx, []);
        foldedInto.get(newer.idx).push({ foldedId: older.id, inheritance: fwd.inheritance });
      } else if (newSubsumedByOld && !oldSubsumedByNew && !foldedBy.has(newer.idx) && !foldedBy.has(older.idx)) {
        // Newer is strictly a subset of older with zero conflicts -> fold newer into richer older
        foldedBy.set(newer.idx, {
          foldedId: newer.id,
          intoId: older.id,
          intoIdx: older.idx,
          inheritance: rev.inheritance,
          reverseInheritance: fwd.inheritance,
        });
        if (!foldedInto.has(older.idx)) foldedInto.set(older.idx, []);
        foldedInto.get(older.idx).push({ foldedId: newer.id, inheritance: rev.inheritance });
      }
    }
  }

  // Collapse transitive fold chains onto retained roots, then re-check each
  // original passage directly against that root. Pairwise transitivity alone
  // does not prove that a multi-step summary retained every source unit.
  const findFoldRoot = (start) => {
    const path = [];
    const position = new Map();
    let current = start;
    while (foldedBy.has(current)) {
      if (position.has(current)) {
        const cycle = path.slice(position.get(current));
        const root = cycle.map((idx) => prepared[idx]).sort((a, b) =>
          b.order - a.order || b.idx - a.idx,
        )[0]?.idx ?? current;
        foldedBy.delete(root);
        return root;
      }
      position.set(current, path.length);
      path.push(current);
      current = foldedBy.get(current).intoIdx;
    }
    return current;
  };
  for (const [sourceIdx, metadata] of [...foldedBy.entries()]) {
    const rootIdx = findFoldRoot(metadata.intoIdx);
    if (rootIdx === sourceIdx) {
      foldedBy.delete(sourceIdx);
      continue;
    }
    const source = prepared[sourceIdx];
    const root = prepared[rootIdx];
    if (!source || !root) {
      foldedBy.delete(sourceIdx);
      continue;
    }
    const direct = evaluateOneWay(source.extracted, root.extracted, options);
    const reverse = evaluateOneWay(root.extracted, source.extracted, options);
    if (direct.conflicts.length > 0 || direct.inheritance < threshold) {
      foldedBy.delete(sourceIdx);
      continue;
    }
    metadata.intoIdx = rootIdx;
    metadata.intoId = root.id;
    metadata.inheritance = direct.inheritance;
    metadata.reverseInheritance = reverse.inheritance;
  }

  foldedInto.clear();
  for (const metadata of foldedBy.values()) {
    if (!foldedInto.has(metadata.intoIdx)) foldedInto.set(metadata.intoIdx, []);
    foldedInto.get(metadata.intoIdx).push({
      foldedId: metadata.foldedId,
      inheritance: metadata.inheritance,
    });
  }

  const kept = [];
  const folded = [];

  for (const item of prepared) {
    const foldMeta = foldedBy.get(item.idx);
    if (foldMeta) {
      folded.push({
        foldedId: foldMeta.foldedId,
        intoId: foldMeta.intoId,
        inheritance: foldMeta.inheritance,
        reverseInheritance: foldMeta.reverseInheritance,
      });
      continue;
    }
    const mergedChildren = foldedInto.get(item.idx) || [];
    const conflictLinks = conflictLinksByIdx.get(item.idx) || [];
    if (typeof item.rawItem === 'string') {
      kept.push({
        id: item.id,
        text: item.text,
        density: item.extracted.density,
        foldedIds: mergedChildren.map((c) => c.foldedId),
        conflictLinks,
      });
    } else {
      kept.push({
        ...item.rawItem,
        id: item.id,
        density: item.extracted.density,
        foldedIds: mergedChildren.map((c) => c.foldedId),
        conflictLinks,
      });
    }
  }

  return {
    kept,
    folded,
    supersessionChains,
    stats: {
      inputCount: list.length,
      keptCount: kept.length,
      foldedCount: folded.length,
      conflictLinks: supersessionChains.length,
    },
  };
}

/**
 * Mathematical Quality Gate for Huanqi (换气) Compaction.
 * Evaluates retention I(original -> summary), critical-unit retention,
 * information density gain rho(summary)/rho(original), net compression efficiency,
 * lost critical units, and hallucinated flips/contradictions.
 */
export function auditHuanqiCompression(originalText, summaryText, opts = {}) {
  return createHuanqiAuditor(originalText, opts)(summaryText);
}

/** A repair runs several times against the same immutable source. Compile
 * its information units once, preserving their original clauses, then evaluate
 * only A -> summary. The compression gate never consumes the reverse score. */
export function createHuanqiAuditor(originalText, opts = {}) {
  const options = { ...DEFAULT_OPTIONS, ...opts };
  const source = extractInformationUnits(originalText, options);
  return (summaryText) => {
    const target = extractInformationUnits(summaryText, options);
    const forward = evaluateOneWay(source, target, options);
    return evaluateCompressionResult({
      ...forward,
      C: summarizeConflictMeasure(forward.unitBreakdown, source.totalWeight),
      densityA: source.density, densityB: target.density,
      tokensA: source.estimatedTokens, tokensB: target.estimatedTokens,
    }, options);
  };
}

function countAnonymousByType(items) {
  const counts = {};
  if (!Array.isArray(items)) return counts;
  for (const item of items) {
    const rawType = item && typeof item === 'object' ? String(item.type || 'unknown') : 'unknown';
    const typeKey = rawType.replace(/[^A-Za-z0-9_-]/g, '_').slice(0, 48) || 'unknown';
    counts[typeKey] = (counts[typeKey] || 0) + 1;
  }
  const sorted = {};
  for (const k of Object.keys(counts).sort()) sorted[k] = counts[k];
  return sorted;
}

function evaluateCompressionResult(result, options) {
  const criticalWeightThreshold = boundedOption(options, 'criticalWeightThreshold', DEFAULT_OPTIONS.criticalWeightThreshold, 0, MAX_UNIT_WEIGHT);
  const minRetention = boundedOption(options, 'minRetention', DEFAULT_OPTIONS.minRetention);
  const minCriticalRetention = boundedOption(options, 'minCriticalRetention', DEFAULT_OPTIONS.minCriticalRetention);
  const minDensityGain = boundedOption(options, 'minDensityGain', DEFAULT_OPTIONS.minDensityGain, 0, 1_000_000_000);
  const minNetEfficiency = boundedOption(options, 'minNetEfficiency', DEFAULT_OPTIONS.minNetEfficiency, 0, 1_000_000_000);
  const maxConflictsValue = safeNumber(options.maxConflicts);
  const maxConflicts = maxConflictsValue !== null ? Math.max(0, Math.floor(maxConflictsValue)) : DEFAULT_OPTIONS.maxConflicts;

  const criticalUnits = result.unitBreakdown.filter((u) => u.weight >= criticalWeightThreshold);
  const criticalTotalW = criticalUnits.reduce((acc, u) => acc + u.weight, 0);
  const criticalSupportedW = criticalUnits.reduce((acc, u) => acc + u.weight * u.support, 0);
  const criticalRetention = criticalTotalW > 0 ? round6(criticalSupportedW / criticalTotalW) : 1.0;
  const restoreRequired = criticalUnits
    .filter((u) => u.status !== UNIT_STATUS.SUPPORTED || u.support < 1)
    .map((u) => ({
      unitId: u.unitId,
      key: u.key,
      type: u.type,
      value: u.value,
      weight: u.weight,
      support: u.support,
      status: u.status,
      raw: u.raw,
      action: 'restore_exact_unit_or_keep_source_frame',
    }));

  const retention = result.inheritance;
  const densityBefore = result.densityA;
  const densityAfter = result.densityB;
  const densityGain = densityBefore > 0 ? round6(densityAfter / densityBefore) : 0;
  const compressionRatio = result.tokensA > 0 ? round6(result.tokensB / result.tokensA) : 1;
  const netEfficiency = round6(retention * densityGain);

  const reasons = [];
  if (retention < minRetention) {
    reasons.push(`retention_below_threshold:${retention}<${minRetention}`);
  }
  if (criticalRetention < minCriticalRetention) {
    reasons.push(`critical_retention_below_threshold:${criticalRetention}<${minCriticalRetention}`);
  }
  if (restoreRequired.length > 0) {
    reasons.push(`critical_units_require_exact_restore:${restoreRequired.length}`);
  }
  if (result.conflicts.length > maxConflicts) {
    reasons.push(`conflicts_detected:${result.conflicts.length}>${maxConflicts}`);
  }
  if (densityGain < minDensityGain) {
    reasons.push(`density_gain_below_threshold:${densityGain}<${minDensityGain}`);
  }
  if (options.requireCompression !== false && compressionRatio >= 1) {
    reasons.push(`compression_ratio_not_below_one:${compressionRatio}`);
  }
  if (netEfficiency < minNetEfficiency) {
    reasons.push(`net_efficiency_below_threshold:${netEfficiency}<${minNetEfficiency}`);
  }

  const pass = reasons.length === 0;

  const missingCriticalCount = result.missingCritical.length;
  const exactRestoreRequiredCount = restoreRequired.length;
  const missingCriticalByType = countAnonymousByType(result.missingCritical);
  const conflictByType = countAnonymousByType(result.conflicts);

  return {
    pass,
    reasons,
    retention,
    criticalRetention,
    hardPinnedPassed: exactRestoreRequiredCount === 0,
    restoreRequired,
    exactRestoreRequiredCount,
    missingCriticalCount,
    missingCriticalByType,
    conflictByType,
    densityBefore,
    densityAfter,
    densityGain,
    densityRatio: densityGain,
    netEfficiency,
    netCompressionGain: netEfficiency,
    compressionRatio,
    paretoAdmissible: pass,
    paretoCertified: false,
    thresholds: {
      criticalWeightThreshold,
      minRetention,
      minCriticalRetention,
      minDensityGain,
      minNetEfficiency,
      maxConflicts,
      requireCompression: options.requireCompression !== false,
    },
    tokensBefore: result.tokensA,
    tokensAfter: result.tokensB,
    conflictRate: result.conflictRate,
    C: result.C,
    missingRate: result.missingRate,
    missingCritical: result.missingCritical,
    missingCriticalUnits: result.missingCritical,
    conflicts: result.conflicts,
    contradictedUnits: result.conflicts,
    counts: result.counts,
    unitBreakdown: result.unitBreakdown,
  };
}

/**
 * Topic coverage stays available for candidate ordering. A structural gap
 * limits automatic delivery. No gap is NOT proof; existing checks still apply.
 */
export function compileAnswerInheritance(question, {
  enabled=true, project=true, guard=process.env.AGENT_SOUL_ANSWER_GUARD,
}={}) {
  const demand=enabled?compileDemand(question,{project}):null;
  return {
    constrained:!!demand,
    inspect(visible, original=visible) {
      const reason=demandGap(demand,visible,original);
      // The trust ceiling is about direct answer authority, not physical
      // delivery. A qualified counterexample can be useful to its reader.
      // Natural language can omit a premise, paraphrase it or correct it.
      // A diagnostic is not an authorization to discard its source.
      const veto=guard==='experimental'&&reason&&!['polarity','modality','proposed','projection'].includes(reason);
      return {state:reason?'reopen':'defer',reason,deliveryCeiling:reason?0:1,
        action:veto?'withhold':reason?'qualify':'defer'};
    },
  };
}

export function evaluateAnswerInheritance(question, visible, original=visible) {
  const raw=scoreQueryCoverage(question,visible);
  const gate=compileAnswerInheritance(question).inspect(visible,original);
  return {topic:raw,...gate,eligibleMass:gate.deliveryCeiling*raw.effectiveScore};
}
