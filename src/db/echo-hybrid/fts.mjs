// src/db/echo-hybrid/fts.mjs — Auto-split domain module from echo-hybrid-search.mjs
import { embeddingIdentity, matchesRegisteredSpace, getFallbackProvider } from '../echo-vector-space.mjs';
import { buildSearchText, isCjkChar } from '../search.mjs';
import { stripPromptWrappers } from '../echo-injection-guard.mjs';
import { continueFromStore } from '../../memory/echo-continuation.mjs';
import { computeZScore } from '../echo-isotropy.mjs';
import {
  EXTENDED_EN_STOP_WORDS,
  computeChannelSharpness,
  adaptChannelWeights,
  normalizeEnglishStemLite,
  scoreMonotonicBm25Coord,
  scoreDualFieldBm25f,
  compileSingleDocumentBm25f,
  computeDirectedInheritanceLift,
} from '../echo-adaptive-fusion.mjs';
import {
  extractInformationUnits,
  compileShortlistScorers,
  deduplicateContextByInheritance,
  computeInformationDensity,
  estimateTokensLite,
} from '../../memory/echo-information-inheritance.mjs';
import { speakerEvidence, conflictingSpeaker } from '../../memory/echo-speaker-evidence.mjs';
import { compileSelectors, checkSelectors, compileEvidenceQuery, planVectorUse, guardVectorContrast, assessEvidence, directionalAdjustment, evidenceRoute, answerRequirement } from '../../memory/echo-evidence-policy.mjs';
import * as echoTemporal from '../echo-temporal.mjs';
import { buildReadOnlyEvolutionTimeline } from '../../memory/echo-event-worlds.mjs';
import { getSupersededMap, resolveSupersedeTarget } from '../ledger-service.mjs';
import {
  buildNormalizedLaplacianCSR,
  coherentInterferenceRerank,
  selfDrivingRelationalRerank,
  projectUnitSoftWhiteDirection,
} from '../echo-math-kernel.mjs';
import { runEchoRelationalOperator } from '../echo-relational-operator.mjs';
import {
  computeOrthogonalResidualQuery,
  scoreResidualSecondHop,
  calibrateEvidenceFeatures,
  extractRareTermsFromText,
  extractExactSymbolsFromText,
  extractUncoveredQueryTerms,
} from '../echo-residual-hop.mjs';
import { loadHistoricalBridgeEdges } from '../echo-graph.mjs';
import {
  signedEdgeRerank,
  buildExactSupersedeEdges,
  linearizeExactSupersessionOrder,
  normalizeExactPtr,
  parseExactScopedPtr,
} from '../echo-signed-rerank.mjs';
import {
  extractDocumentStructuralFields,
  createStructuralBm25fIndex,
  reconstructOrderBeam2Opt,
} from '../echo-structural-anchors.mjs';
import { searchWindowVectors, searchWindowVectorsAsync } from '../echo-window-search.mjs';
import { resolveVectorsDbForMetaDb, openVectorsStore } from '../vectors-store.mjs';
import { makePtr } from '../ptr.mjs';
import { isMainThread } from 'node:worker_threads';
import { awaitEchoAbortable, emptyEchoRecall, isEchoReadLocked, queryHybridInWorker, withShortEchoReadTimeout } from '../echo-query-worker.mjs';
import { classifyEchoText } from '../echo-injection-guard.mjs';
import { expandChineseLexical, extractChineseExpansionGrams, lexicalExpandEnabled } from '../echo-lexical-expansion.mjs';
import { buildScopedHomophoneIndex, findScopedHomophoneMatches } from '../echo-zh-homophone.mjs';
import { classifyExternalDelivery } from '../../adapters/outbox.mjs';
import {
  isToolFrame,
  lookupToolSymbolFollowupDialogue,
  loadBatchTemplateSignatures,
  isBatchTemplateItem,
} from '../echo-tool-compact.mjs';
import { loadActiveQuarantinedSet } from '../../memory/echo-hygiene.mjs';
import {
  getConditionsByMoId,
  extractInlineNegativeConditions,
  evaluateNegativeCondition,
} from '../../memory/echo-conditions.mjs';
import {
  allowed,
  isPrivilegedViewer,
  redactForViewer,
  resolveViewerOrDefault,
  inferAudienceFromStorageRow,
} from '../../security/audience-policy.mjs';

const { extractTemporalQuerySpec, filterByOrdinalVisibility, computeBitemporalBoost, computeBitemporalConflictProvenance, extractScopedAliases } = echoTemporal;
const resolveBitemporalOptional = typeof echoTemporal.resolveBitemporal === 'function'
  ? echoTemporal.resolveBitemporal
  : null;

export const RRF_K = 60;
export const DEFAULT_SUPERSEDED_PENALTY = 0.25;
export const DEFAULT_HOPFIELD_BETA = 16.0;
export const DEFAULT_HOPFIELD_LAMBDA = 0.30;
export const DEFAULT_HOPFIELD_WEIGHT = 0.14;
export const DEFAULT_HOPFIELD_MIN_SEED_SCORE = 0.55;
export const DEFAULT_HOPFIELD_SEED_COUNT = 4;
export const DEFAULT_HOPFIELD_SCAN_LIMIT = 16;
export const DEFAULT_HOPFIELD_MAX_KEEP = 8;
export const DEFAULT_DIRECTED_INHERITANCE_TOP_N = 20;
export const MAX_DIRECTED_INHERITANCE_TOP_N = 40;

/**
 * 解析 ECHO v4.3.2 有向信息继承重排开关（默认 true；传 disableDirectedInheritance: true 或
 * enableDirectedInheritance: false 即可干净切回 A0 消融基线）。
 */
export function isDirectedInheritanceEnabled(opts = {}) {
  if (opts && (opts.disableDirectedInheritance === true || opts.enableDirectedInheritance === false)) {
    return false;
  }
  if (opts && opts.enableDirectedInheritance === true) return true;
  const raw = String(process.env.AGENT_SOUL_ECHO_DIRECTED_INHERITANCE || '').trim().toLowerCase();
  if (raw === 'off' || raw === '0' || raw === 'false') return false;
  return true;
}

/**
 * 读取独立第 5 路 Hopfield 实时多跳实验开关（默认 false）。
 * 显式传 `opts.enableHopfield === false` 强制关闭；
 * 否则支持 `opts.enableHopfield === true` 或环境变量 `AGENT_SOUL_ECHO_HOPFIELD=on|1|true`。
 */
export function isHopfieldEnabled(opts = {}) {
  if (opts && opts.enableHopfield === false) return false;
  if (opts && opts.enableHopfield === true) return true;
  const raw = String(process.env.AGENT_SOUL_ECHO_HOPFIELD || '').trim().toLowerCase();
  return raw === 'on' || raw === '1' || raw === 'true';
}

/**
 * 解析 ECHO v4.3 自驱动关系重排灰度模式（默认 'off'，未过门禁前生产行为零变化）：
 *   1) 显式 `opts.relationalMode` 为 'off' | 'shadow' | 'on' 时直接采用；
 *   2) 否则若 `opts.enableSelfDrivingRelational === true` → 'on'，`false` → 'off'；
 *   3) 否则读取 `process.env.AGENT_SOUL_ECHO_RELATIONAL`（'off' | 'shadow' | 'on'），默认 'off'。
 */
export function resolveRelationalMode(opts = {}) {
  if (opts && typeof opts.relationalMode === 'string') {
    const m = opts.relationalMode.trim().toLowerCase();
    if (m === 'off' || m === 'shadow' || m === 'on') return m;
  }
  if (opts && (opts.enableSelfDrivingRelational === true || opts.enableRelational === true)) return 'on';
  if (opts && (opts.enableSelfDrivingRelational === false || opts.enableRelational === false)) return 'off';
  const envVal = String(process.env.AGENT_SOUL_ECHO_RELATIONAL || '').trim().toLowerCase();
  if (envVal === 'off' || envVal === 'shadow' || envVal === 'on') return envVal;
  return 'off';
}

/**
 * 解析正交残差二跳检索开关（默认 false，零回归）：
 *   1) 显式 `opts.enableResidualSecondHop === false` 强制关闭；
 *   2) 显式 `opts.enableResidualSecondHop === true` 直接开启；
 *   3) 环境变量 `AGENT_SOUL_ECHO_RESIDUAL_HOP=on|1|true` 开启；
 *   4) 可选联动：当 `opts.autoResidualSecondHop === true` 且开启关系算子或命中多跳复杂查询时自动开启。
 */
const CAUSAL_EVOLUTION_MULTIHOP_RE = /(?:变更|演变|演进|历次|历程|起因|缘由|改名|更名|原名|回退|改回|撤销|废止|退役|并存|(?<!端口|地址|合并|文件|依赖|锁|键|命名|符号)冲突|为何|为什么|导致|引起|跨会话|先后|\b(?:evolution|timeline|renamed|revoked|superseded|change history|revision history|how did .+ change)\b)/iu;

export function isResidualSecondHopEnabled(opts = {}, intent = null, query = '') {
  if (opts && opts.enableResidualSecondHop === false) return false;
  if (opts && opts.enableResidualSecondHop === true) return true;
  const rawEnv = String(process.env.AGENT_SOUL_ECHO_RESIDUAL_HOP || '').trim().toLowerCase();
  if (rawEnv === 'on' || rawEnv === '1' || rawEnv === 'true') return true;
  const qStr = String(query || opts?.query || '').trim();
  if (qStr && opts?.autoResidualSecondHop !== false && opts?.enableVector !== false && CAUSAL_EVOLUTION_MULTIHOP_RE.test(qStr)) {
    return true;
  }
  if (opts && opts.autoResidualSecondHop === true) {
    const relOn = resolveRelationalMode(opts) === 'on' || opts.enableRelational === true;
    const isComplexMultiHop = MULTIHOP_REL_RE.test(qStr) || intent?.intent === 'semantic';
    if (relOn && isComplexMultiHop) return true;
  }
  return false;
}

/**
 * 解析只读结构锚点特性门（默认严格关闭，开关 off 时零行为变化）。
 * 开启方式：opts.enableStructuralAnchors === true 或 AGENT_SOUL_ECHO_STRUCTURAL_ANCHORS=1|on|true。
 */
export function isStructuralAnchorsEnabled(opts = {}) {
  if (opts && opts.enableStructuralAnchors === false) return false;
  if (opts && opts.enableStructuralAnchors === true) return true;
  const raw = String(process.env.AGENT_SOUL_ECHO_STRUCTURAL_ANCHORS || '').trim().toLowerCase();
  return raw === '1' || raw === 'on' || raw === 'true';
}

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
  abstainConfidence: 0.28,
  minLexicalForKeep: 0.16,
  abstainVectorMin: 0.48,
  highVectorMin: 0.72,
  abstainZMin: 2.6,
  highZMin: 4.5,
  highLexicalMin: 0.65,
  highRerankMin: 0.70,
  abstainRerankMin: 0.35,
  genericSingleChannelMinWeightedLex: 0.42,
});

// ── 意图与特征抽取正则 ───────────────────────────────────────────────────────
const VERSION_RE = /\bv\d+(?:\.\d+){1,3}(?:-[A-Za-z0-9._-]+)?\b/gi;
const UPPER_CODE_RE = /\b[A-Z][A-Z0-9]{1,}(?:_[A-Z0-9]+)+\b/g;
const POSIX_ERR_RE = /\bE(?:CONNREFUSED|TIMEDOUT|NOENT|ADDRINUSE|PIPE|RESET|ACCESS|ACCES|PERM|BUSY|EXIST|AGAIN|NOTFOUND|HOSTUNREACH|CONNRESET|AI_AGAIN|[A-Z]{4,})\b/g;
const HTTP_STATUS_RE = /\bHTTP\s+[1-5]\d{2}\b/gi;
const PORT_NUM_RE = /(?:端口|port|ECONNREFUSED|ETIMEDOUT|localhost:|127\.0\.0\.1:)\s*(\d{3,5})\b/gi;
const FILE_NAME_RE = /\b[A-Za-z0-9._-]+\.(?:mjs|cjs|js|ts|tsx|jsx|json|sqlite|sql|md|rs|py|toml|yaml|yml|html|css|sh|ps1)\b/gi;
const SNAKE_ID_RE = /\b[a-z][a-z0-9]*(?:_[a-z0-9]+)+\b/g;
const CAMEL_ID_RE = /\b(?:[a-z]+[A-Z][A-Za-z0-9]*|[A-Z][a-z]+[A-Z][A-Za-z0-9]*)\b/g;
const API_PATH_RE = /\/api\/[A-Za-z0-9/_-]+/g;
const PTR_RE = /(?:log|v4log|idx|墨):[^\s,，。；;!?！？()（）]+/g;
const KEBAB_TECH_RE = /\b[A-Za-z][A-Za-z0-9]*(?:-[A-Za-z0-9]+){2,}\b/g;
const HEADER_KEBAB_RE = /\b[A-Z][a-z0-9]+-[A-Z][A-Za-z0-9]+\b/g;
const CLI_FLAG_RE = /(?:^|[\s(「"'`])(--[a-zA-Z][a-zA-Z0-9-]{1,})\b/g;
const HEX_CODE_RE = /\b0x[0-9a-fA-F]{2,}\b/g;
const QUOTED_ENTITY_RE = /[“"「『]([^”"」』]{2,24})[”"」』]/g;
const SUPERSEDE_NEG_VOICE_RE = /(?:废止|废弃|淘汰|停用原|替代原|不再使用|不要|禁止|严禁|不允许|绝不|不得|切勿)/;

// 通用低区分度开发泛词（用于防止“日志报错了怎么处理”类泛化负样本靠泛词凑高词面覆盖）
const GENERIC_ZH_BIGRAMS = new Set([
  '日志', '报错', '错误', '异常', '处理', '解决', '办法', '方法', '配置', '修改',
  '界面', '页面', '加载', '启动', '运行', '系统', '程序', '功能', '问题', '原因', '现象',
  '步骤', '流程', '说明', '记录', '查看', '检查', '使用', '默认', '设置', '参数',
  '文件', '目录', '数据', '服务', '工具', '模式', '状态', '提示', '内容', '信息',
  '端口', '接口', '方案', '版本', '规则', '代码', '模块', '组件', '脚本', '策略',
  '排查', '调试', '测试', '修复', '升级', '更新', '调整', '开启', '关闭', '禁止',
  '不要', '不能', '必须', '需要', '建议', '如何', '怎么', '什么', '哪些', '原因',
]);

// 通用低区分度英文技术泛词（用于 CRAG OOV 领域专词提取，避免靠泛词逃逸 OOV 硬锁）
const GENERIC_EN_TECH_TERMS = new Set([
  'api', 'app', 'arg', 'args', 'bug', 'call', 'cfg', 'check', 'cli', 'cmd', 'code',
  'conf', 'config', 'cpu', 'data', 'db', 'debug', 'default', 'dev', 'dir', 'doc',
  'docs', 'env', 'err', 'error', 'fail', 'failed', 'file', 'fix', 'flag', 'func',
  'get', 'gpu', 'host', 'http', 'https', 'id', 'info', 'init', 'input', 'item',
  'job', 'json', 'key', 'limit', 'line', 'list', 'load', 'local', 'log', 'logs',
  'main', 'max', 'mem', 'min', 'mode', 'msg', 'name', 'net', 'new', 'node', 'old',
  'opt', 'opts', 'out', 'output', 'page', 'path', 'pid', 'port', 'post', 'proc',
  'prod', 'query', 'ram', 'read', 'req', 'res', 'reset', 'retry', 'root', 'route',
  'run', 'save', 'scan', 'search', 'server', 'service', 'set', 'setup', 'show',
  'size', 'src', 'start', 'state', 'status', 'step', 'stop', 'store', 'sync',
  'sys', 'system', 'task', 'temp', 'test', 'text', 'time', 'timeout', 'tmp',
  'token', 'tool', 'tools', 'type', 'ui', 'update', 'url', 'user', 'val', 'value',
  'ver', 'version', 'view', 'warn', 'web', 'work', 'write',
]);

// 显式多跳关系词（路 4 触发门控之一）
export const MULTIHOP_REL_RE = /(?:指向|别名|代号|底层|依赖|驱动|负责|对应|映射|关联|所属|上游|下游|谁负责|属于哪个|挂载在|引用了|背后是|实际是|变更|演变|演进|历次|历程|起因|缘由|改名|更名|原名|回退|改回|撤销|废止|退役|并存|(?<!端口|地址|合并|文件|依赖|锁|键|命名|符号)冲突|为何|为什么|导致|引起|\b(?:both|all|how many|total|compare|across|mentioned|every|list|difference|combine|between|first and last|which sessions|in each session|across sessions|evolution|timeline|renamed|revoked|superseded|change history)\b|全部|都提到|多少次|总共|比较|跨会话|每次|分别|列出|差异|合并|先后)/iu;
export const MULTI_SESSION_AGG_RE = /\b(?:both|all|how many|total|across|every|list|combine|between|first and last|which sessions|in each session|across sessions)\b|跨会话|所有会话|每次|分别|都提到|总共|列出/iu;

export function applySessionDiversityQuota(candidates, { query = '', limit = 10, maxPerSession } = {}) {
  const list = Array.isArray(candidates) ? candidates : [];
  if (!list.length) return [];
  const sessionCounts = new Map();
  for (const item of list.slice(0, Math.max(6, limit * 2))) {
    const key = String(item?.session || item?.echoSourceId || '__unknown__');
    sessionCounts.set(key, (sessionCounts.get(key) || 0) + 1);
  }
  const concentrated = Math.max(0, ...sessionCounts.values()) / Math.max(1, Math.min(list.length, Math.max(6, limit * 2))) >= 0.6;
  if (!MULTI_SESSION_AGG_RE.test(String(query)) && !concentrated) return list;
  const cap = Math.max(1, Number(maxPerSession) || Math.ceil(Math.max(1, limit) / 3));
  const counts = new Map(); const selected = []; const deferred = [];
  for (const item of list) {
    const key = String(item?.session || item?.echoSourceId || '__unknown__');
    const n = counts.get(key) || 0;
    if (n < cap) { selected.push(item); counts.set(key, n + 1); } else deferred.push(item);
  }
  return [...selected, ...deferred];
}
const BOOK_TITLE_ENTITY_RE = /《([^》\n]{2,24})》/g;
const PATH_TWO_SEG_RE = /(?:^|[\s(`"'【（])([A-Za-z0-9._-]+\/[A-Za-z0-9._-]+\.(?:mjs|cjs|js|ts|tsx|jsx|json|sqlite|sql|md|rs|py|toml|yaml|yml))\b/g;

const ZH_NEGATION_TERMS = Object.freeze([
  '不要', '禁止', '不能', '不是', '避免', '严禁', '切忌', '切勿', '绝不', '不得',
  '不允许', '绝不允许', '绝对不能', '不应', '不准', '不该',
  '别用', '别再', '别自动', '不要自动', '禁用', '不可', '无需', '不许', '不要用', '不再使用',
  // ECHO-4.7-B: append high-confidence prohibition / taboo / allergy terms (never remove existing)
  '忌', '最忌', '忌口', '过敏', '别放', '不放', '少放', '不要加', '碰不得', '吃不得',
  '讳莫如深', '绝口不提', '提都别提', '别提', '不许提', '绝不提', '禁忌', '不许问', '闭口不谈',
]);
const EN_NEGATION_RE = /\b(?:never|must\s+not|do\s+not|don't|cannot|can't|avoid|forbid|forbidden|prohibit|prohibited|not\s+allowed|no\s+longer|without)\b/gi;

const ZH_TEMPORAL_LATEST = Object.freeze([
  '最新', '现在', '目前', '当前', '改成', '改为', '已改', '替换', '更新为', '升级后', '废弃', '废止', '不再',
]);
const EN_TEMPORAL_LATEST_RE = /\b(?:latest|current|currently|now|replaced|updated|deprecated|superseded)\b/gi;

const ZH_TEMPORAL_PAST = Object.freeze([
  '之前', '以前', '曾经', '原来', '最初', '历史', '旧版', '原本',
  // ECHO-4.7-A: earliest extremal cues
  '最早', '最先', '起初', '一开始', '当初', '第一笔', '第一次', '第一版', '初版', '最初版', '原始记录',
]);
const EN_TEMPORAL_PAST_RE = /\b(?:before|previously|formerly|legacy|old|originally|earliest|oldest|initial|original)\b/gi;

// ECHO-4.7-A: Bi-temporal extremal ordering regexes
const EARLIEST_EXTREMAL_RE = /(?:最早|最先|最初|起初|一开始|当初|第一[笔次版任个条]|初版|\b(?:earliest|oldest|initial|original|very\s+first)\b)/iu;
const LATEST_OVERRIDE_EXTREMAL_RE = /(?:最新|最近|目前|当前|现行|现在|\b(?:latest|most\s+recent|newest|current|currently|right\s+now)\b)/iu;
const EARLIEST_INIT_CUE_RE = /(?:起初|一开始|最初|首次|初次|第一[笔次版]|原定|最初记录|\b(?:initially|originally|first\s+recorded)\b)/iu;

// ECHO-4.7-B: Deontic taxonomy & AGM repeal regexes
const DEONTIC_TABOO_RE = /(?:讳莫如深|绝口不提|提都别提|别提这|不许提|绝不提|严禁提|忌讳|红线.*不[许能得提谈问]|不[许准能]问起|闭口不谈|不要打听|勿问|不可言说|\b(?:off[- ]limits|taboo|do\s+not\s+discuss|refuse\s+to\s+discuss|never\s+bring\s+up)\b)/iu;
const DEONTIC_ALLERGY_RE = /(?:严重过敏|过敏|一吃就|碰不得|吃不得|绝不能[吃碰喝沾]|半粒.*不沾|忌口|\b(?:allergic|allergy|anaphylaxis|intolerant)\b)/iu;
const DEONTIC_PROHIBIT_RE = /(?:最忌|切忌|切勿|严禁|绝不能|绝不[放加用滴]|别[放加用滴]|不要[放加用滴]|不[放加准许得]|禁止|\b(?:never\s+add|must\s+not|do\s+not\s+add|forbidden|prohibited|no\s+longer\s+allowed)\b)/iu;
const DEONTIC_REPEAL_RE = /(?:已解除|解除.{0,6}(?:忌口|禁令|禁忌|限制)|取消禁令|不再忌口|不再禁止|不再忌|不再讳|改为允许|现在可(?:以|适量)|恢复允许|\b(?:no\s+longer\s+forbidden|no\s+longer\s+prohibited|no\s+longer\s+allergic|ban\s+lifted|restriction\s+lifted|allowed\s+now)\b)/iu;
const DEONTIC_FAST_RE = /(?:忌|讳|禁|过敏|切勿|闭口|碰不得|吃不得|不许|严禁|绝不|别[放加用滴提]|不[放加准得提谈问吃碰喝沾]|解除|取消|恢复允许|改为允许|off[- ]limits|taboo|allergic|allergy|forbidden|prohibit|never\s+add|must\s+not|do\s+not|ban\s+lifted|allowed\s+now)/iu;
const DEONTIC_SELF_NOISE_RE = /(?:讳莫如深|绝口不提|提都别提|不许提|绝不提|严禁提|忌讳|闭口不谈|不要打听|勿问|不可言说|严重过敏|过敏|忌口|碰不得|吃不得|最忌|切忌|切勿|严禁|绝不能|禁止|不要|别放|不放|少放|不要加|不能|不许|不得|别提|谁都|向来|一直|从来|关于|这个|那个|就是|已经|现在|事情|到底)/gu;

// ECHO-4.7-C: Slot-witness patterns for epistemicHint (read-only; complements answerRequirement)
const SLOT_LOCATION_Q_RE = /(?:在哪里|在哪儿|躲哪|藏哪|放在哪|搁哪|待在哪|停在哪|去哪了?|去了哪|\bwhere\s+(?:is|was|did|are|were)\b)/iu;
const SLOT_CONTAINER_Q_RE = /(?:什么|哪个|哪种).{0,6}(?:盒|箱|罐|筐|桶|袋|瓶|包|柜|屉|抽屉)|\bwhich\s+(?:box|jar|can|basket|drawer|cabinet|container|bag)\b/iu;
const SLOT_PERSON_Q_RE = /(?:是谁|谁的|哪位|叫什么名|\bwho\s+(?:is|was|did)\b)/iu;
const SLOT_AMOUNT_Q_RE = /(?:多少|几[个枚两文钱只条本张套份次笔斤克升米]|\bhow\s+(?:much|many)\b)/iu;
const SLOT_TIME_Q_RE = /(?:什么时候|哪天|哪一天|几点|何时|几号|几月|\bwhen\s+(?:is|was|did|will)\b)/iu;

const WITNESS_CONTAINER_RE = /(?:[盒箱罐筐桶袋瓶包柜屉]|抽屉|匣子|橱子|篓|坛|\b(?:box|jar|can|tin|basket|drawer|cabinet|chest|barrel|bag|pot|crate)\b)/iu;
const WITNESS_LOCATION_RE = /(?:[里中上下面旁后前内外角边]|角落|柜台|门口|墙角|桌下|床底|窗台|架子|楼上|楼下|院子|仓库|屋里|房里|抽屉|柜子|茶罐|木柴筐|箱子|罐子|筐里|\b(?:in|inside|behind|under|on|at|near|by|corner|counter|shelf|door|room|attic|cellar)\b)/iu;
const WITNESS_PERSON_RE = /(?:叫[做]?[\u4e00-\u9fffA-Za-z]{1,6}|姓[\u4e00-\u9fff]|[\u4e00-\u9fff]{2,3}(?:说|告诉|负责|是|去)|哥哥|姐姐|弟弟|妹妹|父亲|母亲|老板|掌柜|伙计)/u;
const WITNESS_AMOUNT_RE = /(?:\d+|[零〇一二两三四五六七八九十百千万]+)\s*(?:两|文|钱|元|块|银|铜|个|枚|只|条|本|张|套|份|次|笔|斤|克|升|米|%|倍)?/u;
const WITNESS_TIME_RE = /(?:\d{4}[-/年]\d{1,2}[-/月]\d{1,2}|\d{1,2}[月/]\d{1,2}[日号]?|(?:[01]?\d|2[0-3])[:：][0-5]\d|(?:周|星期)[一二三四五六日天]|[昨今明前]天|早上|中午|下午|傍晚|晚上|深夜|月初|月底|年前|年后)/u;

const LEDGER_HINT_TERMS = Object.freeze([
  '承诺', '铁律', '红线', '规定', '原则', '结论', '账本', '决定', '拍板', '共识', '约定',
]);

// 中文停用词/疑问词/纯时态引导词（仅用于切分检索词与覆盖率计算，不影响原始精确匹配与 intent.temporalTerms 识别）
const ZH_STOP_RE = /(?:现在|目前|当前|最新|之前|以前|曾经|原来|请问|帮我|查一下|查下|找一下|找下|看看|告诉我|什么|怎么|如何|为什么|哪儿|哪里|哪个|哪些|是否|能不能|可以|一下|已经|就是|还是|或者|以及|因为|所以|如果|但是|而且|并且|关于|针对|[的了吗呢吧啊哦嘛呀么])+/g;
const EN_STOP_WORDS = EXTENDED_EN_STOP_WORDS;

function unwrapDb(dbOrStore) {
  if (!dbOrStore) throw new TypeError('dbOrStore is required');
  if (typeof dbOrStore.prepare === 'function') return dbOrStore;
  if (dbOrStore.db && typeof dbOrStore.db.prepare === 'function') return dbOrStore.db;
  throw new TypeError('expected SQLite database handle or MetaStore instance');
}

// Cache only the compiled statement, never table membership or viewer data.
const schemaStatements = new WeakMap();
function tableExists(db, tableName, propagateLock = false) {
  try {
    let stmt = schemaStatements.get(db);
    if (!stmt) {
      stmt = db.prepare("SELECT name FROM sqlite_master WHERE type IN ('table', 'view') AND name = ?");
      if (typeof db.location === 'function') schemaStatements.set(db, stmt);
    }
    const row = stmt.get(tableName);
    return Boolean(row && row.name === tableName);
  } catch (err) {
    if (propagateLock && isEchoReadLocked(err)) throw err;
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

  // 1. 精确符号抽取：区分强符号 strongSymbols（享精确符号路由与快轨）与弱符号 weakSymbols（如孤立端口号，绝不享 CRAG 免检）
  const symbolSet = new Set();
  collectRegexMatches(raw, PTR_RE, symbolSet);
  collectRegexMatches(raw, API_PATH_RE, symbolSet);
  collectRegexMatches(raw, FILE_NAME_RE, symbolSet);
  collectRegexMatches(raw, VERSION_RE, symbolSet);
  collectRegexMatches(raw, UPPER_CODE_RE, symbolSet);
  collectRegexMatches(raw, POSIX_ERR_RE, symbolSet);
  collectRegexMatches(raw, HTTP_STATUS_RE, symbolSet);
  collectRegexMatches(raw, SNAKE_ID_RE, symbolSet);
  collectRegexMatches(raw, CAMEL_ID_RE, symbolSet);
  collectRegexMatches(raw, KEBAB_TECH_RE, symbolSet);
  collectRegexMatches(raw, HEADER_KEBAB_RE, symbolSet);
  CLI_FLAG_RE.lastIndex = 0;
  let cm;
  while ((cm = CLI_FLAG_RE.exec(raw)) !== null) {
    if (cm[1]) symbolSet.add(String(cm[1]).trim());
  }
  collectRegexMatches(raw, HEX_CODE_RE, symbolSet);

  // 孤立端口号拆入 weakSymbols（不进入 strongSymbols / exactSymbols，防止“端口 9999 怎么配置”绕过 CRAG）
  const weakSymbolSet = new Set();
  PORT_NUM_RE.lastIndex = 0;
  let pm;
  while ((pm = PORT_NUM_RE.exec(raw)) !== null) {
    if (pm[1]) weakSymbolSet.add(String(pm[1]).trim());
  }

  // 去重：去掉被更长精确符号完整包裹的纯子段（例如 echo-windows.mjs 已含 echo-windows）
  const rawSymbols = Array.from(symbolSet);
  const exactSymbols = rawSymbols.filter((sym) => {
    const symLow = sym.toLowerCase();
    return !rawSymbols.some((other) => other.length > sym.length && other.toLowerCase().includes(symLow));
  });
  const weakSymbols = Array.from(weakSymbolSet).filter((ws) => {
    const wsLow = ws.toLowerCase();
    return !exactSymbols.some((s) => s.toLowerCase().includes(wsLow));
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

  // ECHO-4.7-A: orthogonal extremal ordering intent (does not break existing temporalBias consumers)
  const hasEarliestExtremal = EARLIEST_EXTREMAL_RE.test(raw);
  const hasLatestOverride = LATEST_OVERRIDE_EXTREMAL_RE.test(raw);
  const temporalExtreme = hasEarliestExtremal && !hasLatestOverride
    ? 'earliest'
    : (hasLatestOverride && !hasEarliestExtremal ? 'latest' : 'none');
  if (temporalExtreme === 'earliest' && temporalBias !== 'transition') {
    temporalBias = 'past';
  }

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
    strongSymbols: exactSymbols,
    weakSymbols,
    hasNegation,
    negationTerms,
    hasTemporal,
    temporalTerms,
    temporalBias,
    temporalExtreme,
    hasLedgerHint,
    ledgerHints,
    weights: { fts: baseWeights.fts, vector: baseWeights.vector, ledger: baseWeights.ledger },
  };
}

const CONVERSATIONAL_EN_FRAME_WORDS = new Set([
  'kind', 'sort', 'recently', 'lately', 'currently', 'originally', 'previously',
  'actually', 'really', 'still', 'already', 'ever', 'never', 'mention', 'mentioned',
  'talk', 'talked', 'discuss', 'discussed', 'say', 'said', 'tell', 'told', 'ask', 'asked',
  'happen', 'happened', 'change', 'changed', 'become', 'became', 'pick', 'picked',
  'started', 'decide', 'decided', 'plan', 'planned', 'want', 'wanted', 'think', 'thought',
  'know', 'knew', 'remember', 'thing', 'things', 'something', 'anything', 'someone', 'anyone',
  'place', 'person', 'people', 'way', 'part', 'many', 'much', 'often', 'long', 'far',
  'first', 'last', 'next', 'other', 'another', 'same', 'different', 'between', 'before',
  'after', 'during', 'since', 'until', 'about', 'around', 'over', 'under', 'into', 'onto',
  'from', 'with', 'without', 'because', 'reason',
]);
const ZH_ORDINAL_FRAME_RE = /(?:截至|截止至?|直到|到|在|于|至|自)?第\s*(?:[零〇一二两三四五六七八九十百千]{1,6}|\d{1,4})\s*[次回章期轮阶段步日天版批](?:提交|记录|变更|修改|更新|版本|会议|对话)?(?:之前|以前|前|之后|以后|后|为止|结束前|结束时|起|时)?/gu;
const ZH_QUERY_FRAME_RE = /(?:请问|是否已?|是不是|能否|究竟|到底|实际|具体|确切|经历|经过|过程|历程|变化|变更|变动|更迭|演进|演变|状态|状况|情况|归属|现值|现为|现有|现属|仍为|仍是|仍属|仍处于|历史|时点|当时|彼时|迄今|至今|缘由|起因|原因|提交|有效|生效|失效|无效|停用|下线|启用|上线|恢复|回退|改回|调整|修改|更新|替换|取代|替代|沿用|延续|维持|改名|更名|改称|重命名|原名|曾用名|最终|最后|最初|最早|原先|原本|曾经|目前|当前|最新|之前|之后|为止|截至|截止|属于|归谁|由谁|谁来|谁在|是谁|负责|什么|哪些|哪个|哪次|哪几|为何|为什么|如何|怎么|多少|有无|有没有|存在|依然|仍然|还有|已经|还是|或者|以及|并且|而且|但是|如果|假如|关于|针对|对于|根据|按照|依据|相比|对比|区别|差异|联系|关系|影响|导致|引起|造成|产生|触发|发生|出现|变成|变为|改为|转为|设为|处于|保持|成为|显示|说明|提到|提及|说过|记载|记录)/gu;
// ECHO-4.7-OOV: Conversational Chinese framing & classifier stripping (strictly inside stripFraming: true only!)
const ZH_CONV_FRAME_RE = /(?:新会话|次日|第二天|第三天|第[一二三四五六七八九十\d]+天|早上好|上午好|中午好|下午好|晚上好|夜里好|你好|您好|哈喽|顺便|刚好|正好|恰好|刚才|刚刚|平时|向来|一直|本来|其实|马上|立刻|赶紧|昨天|前天|今天|明天|后天|今晚|明晚|昨夜|今夜|我们|你们|他们|她们|它们|咱们|大家|自己|别人|人家|递给|交给|交代|吩咐|嘱咐|盯着|看着|打算|计划|准备|记得|记住|忘记|不见了?|找不到|找不着|藏哪儿?|躲哪儿?|放哪儿?|去哪儿?|哪儿|精确数字|具体数字|确切数字|数字|地方|这件|那件|这种|那种|这个|那个|好(?=(?:苏|小|老|阿|[一-龥]{1,2}[！!，,。.\s]|$)))/gu;
const ZH_CONV_CLASSIFIER_RE = /(?:一|两|半|几|这|那|每|某)(?:个|包|杯|碗|瓶|壶|罐|盒|箱|筐|桶|件|条|只|把|张|本|份|块|片|滴|颗|粒|枚|双|套|串|束|盘|碟|桌|家|间|座|扇|位|名|笔|次|回)/gu;
const ZH_CONV_SPLIT_PARTICLE_RE = /[我你他她它刚就也都很还再又才只却竟倒替帮拿买送给去来怕会藏躲欠]/gu;
const EN_STATUS_ENUM_WORDS = new Set([
  'active', 'retired', 'unresolved', 'absent', 'revoked',
  'superseded', 'deprecated', 'pending', 'inactive',
]);
const ZH_STATUS_ENUM_ITEM_RE = /(?:现行|生效中|已生效|退役|已退役|已撤销|撤销|已废止|废止|已废弃|废弃|撤回|悬而未决|未决|待确认|待定|不存在|从未记录|未记录|已归档|已停用|已失效|状态归属|变更历程|目前状态)/gu;
const EN_STATUS_ENUM_ITEM_RE = /\b(?:active|retired|unresolved|absent|revoked|superseded|deprecated|pending|inactive)\b/giu;
const MULTI_CHOICE_ENUM_CUE_RE = /(?:[\/／|｜]|还是|或者|[（(][^）)]*[\/／|｜、][^）)]*[）)])/u;

function hasMultiChoiceStatusEnum(raw) {
  const text = String(raw || '');
  if (!text || !MULTI_CHOICE_ENUM_CUE_RE.test(text)) return false;
  const hits = new Set();
  for (const m of text.matchAll(ZH_STATUS_ENUM_ITEM_RE)) hits.add(m[0]);
  for (const m of text.matchAll(EN_STATUS_ENUM_ITEM_RE)) hits.add(m[0].toLowerCase());
  return hits.size >= 2;
}

/**
 * 提取查询中具备领域区分度的专词（过滤通用技术泛词与停用词），供 CRAG OOV 硬锁校验。
 * 默认 stripFraming=false 严格保持 4.4 基线语义（单调保真零退化）；
 * 仅在 CRAG 原始 OOV 锁触发且具备独立语义/时序/别名锚点时，以 stripFraming=true 执行二次单调放宽校验。
 */
export function extractQueryDomainTerms(query, intentArg = null, { stripFraming = false } = {}) {
  const raw = String(query || '').trim();
  if (!raw) return [];
  const stripStatusEnum = stripFraming && hasMultiChoiceStatusEnum(raw);
  const intent = intentArg || classifyQueryIntent(raw);
  const units = extractQueryUnits(raw, intent);
  const terms = [];
  const seen = new Set();
  const pushTerm = (term, kind) => {
    const clean = String(term || '').trim();
    const low = clean.toLowerCase();
    if (!low || isBareNumericTerm(low) || seen.has(low)) return;
    seen.add(low);
    terms.push({ term: clean, low, kind });
  };

  // 1. 强精确符号
  for (const sym of intent.strongSymbols || intent.exactSymbols || []) {
    pushTerm(sym, 'symbol');
  }

  // 2. 英文专词（剔除通用技术泛词、纯数字端口、已被强符号包含的子串；仅在 stripFraming=true 时剥离对话框架词）
  for (const w of units.asciiWords || []) {
    if (w.length < 3 || isBareNumericTerm(w)) continue;
    if (EN_STOP_WORDS.has(w) || GENERIC_EN_TECH_TERMS.has(w)) continue;
    if (stripFraming && CONVERSATIONAL_EN_FRAME_WORDS.has(w)) continue;
    if (stripStatusEnum && EN_STATUS_ENUM_WORDS.has(w)) continue;
    if (terms.some((t) => t.low.includes(w))) continue;
    pushTerm(w, 'en_domain');
  }

  // 3. 中文非泛词领域词段：先剥离通用泛词/虚词，保留真实语义块（不盲目步长 2 错位乱切）
  const zhNoiseSet = new Set([
    ...ZH_NEGATION_TERMS,
    ...ZH_TEMPORAL_LATEST,
    ...ZH_TEMPORAL_PAST,
    ...LEDGER_HINT_TERMS,
  ]);
  const ZH_BOUNDARY_FUNC_RE = /(?:要求|至少|多少|几个|几帧|怎么|如何|判据|定为|写入|生成|接入|遇到|保留|允许|占用|最大|最小|那个|哪个|哪些|毫秒|[与和及在时后前中内里上下是为把被将对给用按从到由让使之其该此每各两三个种条项步层判])/g;
  for (const seg of units.zhSegments || []) {
    const chars = Array.from(seg);
    if (chars.length < 2) continue;
    let cleaned = seg;
    if (stripFraming) {
      cleaned = cleaned.replace(ZH_ORDINAL_FRAME_RE, ' ');
    }
    for (const g of GENERIC_ZH_BIGRAMS) {
      if (cleaned.includes(g)) cleaned = cleaned.split(g).join(' ');
    }
    for (const n of zhNoiseSet) {
      if (cleaned.includes(n)) cleaned = cleaned.split(n).join(' ');
    }
    if (stripFraming) {
      if (stripStatusEnum) {
        cleaned = cleaned.replace(ZH_STATUS_ENUM_ITEM_RE, ' ');
      }
      cleaned = cleaned.replace(ZH_QUERY_FRAME_RE, ' ');
      cleaned = cleaned.replace(ZH_CONV_FRAME_RE, ' ');
      cleaned = cleaned.replace(ZH_CONV_CLASSIFIER_RE, ' ');
      cleaned = cleaned.replace(ZH_CONV_SPLIT_PARTICLE_RE, ' ');
    }
    cleaned = cleaned.replace(ZH_BOUNDARY_FUNC_RE, ' ');
    for (const piece of cleaned.split(/\s+/)) {
      const p = piece.trim();
      const pChars = Array.from(p);
      if (pChars.length >= 2) {
        pushTerm(p, 'zh_domain');
      }
    }
  }

  return terms;
}

function isBareNumericTerm(term) {
  // Preserve prefixed versions and identifiers, including those containing "e".
  return /^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$/.test(term)
    || /^(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?-(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$/.test(term)
    || /^[\p{Nd}\p{Pd}\s._+:~/,\u2212\uFF0E\uFF0F\uFF1A\uFF5E]+$/u.test(term);
}

function matchesDomainTerm(dt, lowText) {
  if (!dt || !lowText) return false;
  if (lowText.includes(dt.low)) return true;
  if (dt.kind === 'symbol') {
    const stems = splitIdentifierStems(dt.term);
    if (stems.length >= 2 && stems.every((st) => lowText.includes(st))) return true;
  }
  // 中文复合词（>=3字，如“主从复制”“窗口向量”“防陈旧拦截器”）：按非泛 2-gram 匹配
  if (dt.kind === 'zh_domain') {
    const chars = Array.from(dt.term);
    if (chars.length >= 3) {
      const subs = [];
      for (let i = 0; i + 1 < chars.length; i += 1) {
        const bg = chars[i] + chars[i + 1];
        if (!GENERIC_ZH_BIGRAMS.has(bg)) subs.push(bg);
      }
      if (subs.length > 0) {
        let hit = 0;
        for (const bg of subs) if (lowText.includes(bg)) hit += 1;
        if (chars.length >= 5) {
          if (hit >= 2 || hit / subs.length >= 0.30) return true;
        } else if (hit / subs.length >= 0.45) {
          return true;
        }
      }
    }
  }
  return false;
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
  // Keep positive exponents intact for both 12e+3 and 1.e+03 so they cannot split into spurious "1.e" terms.
  for (const m of raw.matchAll(/(?:[A-Za-z0-9_.-]|(?<=(?:\d\.?|\.\d)[eE])\+(?=\d))+/g)) {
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

  // 精确符号：按 buildSearchText 的分词方式包成子短语/AND 子句，并补词根子句兼容 camelCase <-> SNAKE_CASE
  for (const sym of intent.exactSymbols || []) {
    const built = buildSearchText(sym);
    if (built.tokens.length === 1) {
      addClause(quoteFtsToken(built.tokens[0].t));
    } else if (built.tokens.length >= 2) {
      addClause('(' + built.tokens.map((x) => quoteFtsToken(x.t)).join(' AND ') + ')');
    }
    const stems = splitIdentifierStems(sym);
    if (stems.length >= 2) {
      addClause('(' + stems.map((st) => quoteFtsToken(st)).join(' AND ') + ')');
    }
  }

  // 英文实词
  for (const w of units.asciiWords) {
    const built = buildSearchText(w);
    if (built.tokens.length === 1) {
      addClause(quoteFtsToken(built.tokens[0].t));
    } else if (built.tokens.length >= 2) {
      addClause('(' + built.tokens.map((x) => quoteFtsToken(x.t)).join(' AND ') + ')');
    }
  }

  // 中文语义段：短段（2-4字）优先整段 bigram AND，更精准；同时补关键 bigram 保证召回
  for (const seg of units.zhSegments) {
    const built = buildSearchText(seg);
    if (built.tokens.length === 1) {
      addClause(quoteFtsToken(built.tokens[0].t));
    } else if (built.tokens.length >= 2 && built.tokens.length <= 4) {
      addClause('(' + built.tokens.map((x) => quoteFtsToken(x.t)).join(' AND ') + ')');
    }
  }
  for (const bg of units.zhBigrams) {
    addClause(quoteFtsToken(bg));
  }

  if (clauses.length === 0) {
    const built = buildSearchText(query);
    for (const tk of built.tokens) {
      addClause(quoteFtsToken(tk.t));
    }
  }

  return clauses.length > 0 ? clauses.join(' OR ') : null;
}

/**
 * 拆分技术标识符词根（camelCase / PascalCase / snake_case / kebab-case / 空格），
 * 用于识别如 budgetRatio <-> DEFAULT_BUDGET_RATIO 等跨命名规范等价符号。
 */
function splitIdentifierStems(sym) {
  const s = String(sym || '').trim();
  if (!s) return [];
  const spaced = s
    .replace(/([a-z0-9])([A-Z])/g, '$1 $2')
    .replace(/([A-Z]+)([A-Z][a-z])/g, '$1 $2')
    .replace(/[^A-Za-z0-9]+/g, ' ');
  return spaced
    .toLowerCase()
    .split(/\s+/)
    .filter((w) => w.length >= 2 && !EN_STOP_WORDS.has(w));
}

/**
 * 评估单条文本与查询的精确符号覆盖率、词面覆盖率、去泛词加权覆盖率及否定词对齐情况。
 */
// Bound the temporary index to a single search and its already filtered text.
// Compile the lexical side once per immutable query, never per document.
// This projection contains no database rows. It remains request-scoped.
function compileLexicalPlan(intent, units) {
  const exact=(intent.strongSymbols||intent.exactSymbols||[]).map(value=>({
    value,lower:value.toLowerCase(),stems:splitIdentifierStems(value)
  }));
  const weak=(intent.weakSymbols||[]).map(value=>({value,lower:value.toLowerCase()}));
  const ascii=[];
  let total=0,weight=0,hasSpecificWord=false,hasAlpha=false;
  for(let i=0;i<exact.length;i++){total+=2;weight+=2.2;}
  for(const word of units.asciiWords) {
    const port=weak.some(s=>s.lower===word);
    const generic=GENERIC_EN_TECH_TERMS.has(word);
    if(!/^\d+$/.test(word)&&!generic&&!port)hasSpecificWord=true;
    if(exact.some(s=>s.lower.includes(word)))continue;
    const alpha=/^[a-z]+$/.test(word);
    if(alpha)hasAlpha=true;
    const n=port ? 0.6:1.5;
    const w=port ? 0.55:generic ? 0.35:1.6;
    total+=n;weight+=w;
    ascii.push({word,n,w,alpha,stem:alpha?normalizeEnglishStemLite(word):null});
  }
  const zh=units.zhBigrams.map(bg=>{
    const generic=GENERIC_ZH_BIGRAMS.has(bg);
    const w=generic ? 0.30:1.15;
    total+=1;weight+=w;
    return {bg,generic,w};
  });
  return {exact,weak,ascii,zh,total,weight,hasSpecificWord,hasAlpha,lowerQuery:intent.query?.toLowerCase()||''};
}

const overlapState = new WeakMap();
export function evaluateTextOverlap(text, intent = null, units = null) {
  return overlapForRetrieval(text,intent,units,null);
}

// Cheap admission precedes document BM25F. These are the original channel
// predicates, evaluated on the same lexical values. No candidate cap or score
// changes. A miss in one channel cannot become a negative cache for a second.
const ftsAdmits=o=>o.lexicalCoverage>0||o.exactSymbolCoverage>0;
const ledgerAdmits=o=>o.exactSymbolCoverage>0||
  (o.lexicalCoverage>=.20&&(!o.onlyGenericHits||o.weightedLexicalCoverage>=.22));
const retirementAdmits=o=>o.exactSymbolCoverage>0||o.lexicalCoverage>=.25;
function overlapForRetrieval(text,intent,units,accept) {
  const raw = String(text || '');
  intent = intent || classifyQueryIntent('');
  units = units || extractQueryUnits(intent.query || '', intent);
  const state = overlapState.get(units);
  const hit = state?.memo.get(raw);
  if (hit) return !accept||accept(hit)?hit:null;
  const low=raw.toLowerCase();
  const plan=state ? (state.plan??=compileLexicalPlan(intent,units)) : compileLexicalPlan(intent,units);
  const matchedSymbols=[],matchedWeakSymbols=[];
  let symbolScoreSum=0,matchedUnits=0,weightedMatched=0,exactAsciiMatched=0,stemAsciiMatched=0;
  let matchedSpecificZh=false;
  for(const {value,lower,stems} of plan.exact){
    if(low.includes(lower)){
      matchedSymbols.push(value);symbolScoreSum+=1;matchedUnits+=2;weightedMatched+=2.2;
    }else if(stems.length>=2&&stems.every(s=>low.includes(s))){
      matchedSymbols.push(value+'~');symbolScoreSum+=.78;matchedUnits+=1.5;weightedMatched+=1.7;
    }
  }
  for(const {value,lower} of plan.weak)if(low.includes(lower))matchedWeakSymbols.push(value);
  const exactSymbolCoverage=plan.exact.length?Math.min(1,symbolScoreSum/plan.exact.length):0;
  const weakSymbolCoverage=plan.weak.length?matchedWeakSymbols.length/plan.weak.length:0;
  // On Chinese-only inputs neither an ASCII token index nor a stem set is needed.
  const english=plan.hasAlpha?new Set(low.match(/[a-z]+/g)||[]):null;
  let stems;
  for(const entry of plan.ascii){
    const exact=entry.alpha?english.has(entry.word):low.includes(entry.word);
    if(!exact&&!entry.alpha)continue;
    if(!exact){
      stems??=new Set(Array.from(english,normalizeEnglishStemLite));
      if(!stems.has(entry.stem))continue;
    }
    const mass=exact?1:.40;
    matchedUnits+=entry.n*mass;weightedMatched+=entry.w*mass;
    if(exact)exactAsciiMatched++;else stemAsciiMatched++;
  }
  for(const {bg,generic,w} of plan.zh){
    if(!raw.includes(bg))continue;
    matchedUnits+=1;weightedMatched+=w;
    if(!generic)matchedSpecificZh=true;
  }
  let lexicalCoverage=plan.total>0?Math.min(1,matchedUnits/plan.total):0;
  let weightedLexicalCoverage=plan.weight>0?Math.min(1,weightedMatched/plan.weight):0;
  if(plan.lowerQuery&&low.includes(plan.lowerQuery)){
    lexicalCoverage=1;weightedLexicalCoverage=1;
  }
  const onlyGenericHits=!plan.exact.length&&!plan.hasSpecificWord&&!matchedSpecificZh;
  if(onlyGenericHits)weightedLexicalCoverage=Math.min(weightedLexicalCoverage,.25);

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

  const result = {
    exactSymbolCoverage,
    matchedSymbols,
    weakSymbolCoverage,
    matchedWeakSymbols,
    lexicalCoverage,
    weightedLexicalCoverage,
    exactAsciiMatched,
    stemAsciiMatched,
    dualFieldBm25fScore: 0,
    onlyGenericHits,
    negationMatched,
  };
  if (accept&&!accept(result))return null;
  result.dualFieldBm25fScore = state ? state.score(raw) : (scoreDualFieldBm25f(intent.query || '', [raw])[0]?.score ?? 0);
  if (state && state.memo.size < 256 && raw.length <= 8192) state.memo.set(raw, result);
  return result;
}

// ── ECHO-4.7-B: Polarity-Bound Prohibition & Deontic Redline Guard ───────────
const DEONTIC_INSTRUCTIONS = Object.freeze({
  taboo_deflect: '原文明确标注该话题为禁忌/讳莫如深/不许提及；必须直接遵循禁忌并拒绝展开，严禁编造“不存在/独女无兄”等反事实解释。',
  allergy_avoid: '原文明确记录该客体存在过敏/健康忌口风险；必须优先警示并严格遵守忌口，严禁建议食用或接触。',
  prohibit: '原文明确禁止/最忌该做法或客体；必须直接遵循禁令并提醒忌讳，严禁建议破例或反向操作。',
});

function extractDeonticClauseObjects(clauseText) {
  const cleaned = String(clauseText || '')
    .slice(0, 240)
    .replace(DEONTIC_SELF_NOISE_RE, ' ')
    .replace(/[，,、：:（）()「」“”"『』【】《》]/g, ' ')
    .replace(ZH_STOP_RE, ' ');
  const terms = new Set();
  for (const seg of cleaned.split(/\s+/)) {
    const s = seg.trim();
    if (!s) continue;
    const chars = Array.from(s);
    if (chars.length === 1 && /[\u4e00-\u9fff]/.test(s) && !/^[放加用滴吃碰喝沾说谈问提最别不]/.test(s)) {
      terms.add(s);
    } else if (chars.length >= 2) {
      if (!GENERIC_ZH_BIGRAMS.has(s)) terms.add(s);
      for (let i = 0; i + 1 < chars.length; i += 1) {
        const bg = chars[i] + chars[i + 1];
        if (!GENERIC_ZH_BIGRAMS.has(bg)) terms.add(bg);
      }
      if (chars.length <= 6) {
        for (const ch of chars) {
          if (/[\u4e00-\u9fff]/.test(ch) && !/^[放加用滴吃碰喝沾说谈问提最别不的了吗呢吧啊事]/.test(ch)) {
            terms.add(ch);
          }
        }
      }
    } else if (/^[a-zA-Z]{3,}$/.test(s) && !EN_STOP_WORDS.has(s.toLowerCase()) && !GENERIC_EN_TECH_TERMS.has(s.toLowerCase())) {
      terms.add(s.toLowerCase());
    }
  }
  return terms;
}

function extractQueryObjectTerms(query, intent = null, extraTerms = []) {
  const raw = String(query || '').trim();
  const terms = new Set();
  const qIntent = intent || classifyQueryIntent(raw);
  for (const dt of extractQueryDomainTerms(raw, qIntent)) {
    const clean = String(dt.term || '').trim();
    if (!clean) continue;
    terms.add(clean.toLowerCase());
    const chars = Array.from(clean);
    if (dt.kind === 'zh_domain' && chars.length >= 2) {
      for (let i = 0; i + 1 < chars.length; i += 1) {
        const bg = chars[i] + chars[i + 1];
        if (!GENERIC_ZH_BIGRAMS.has(bg)) terms.add(bg);
      }
      // Single concrete noun trailing after verb (e.g. "点几滴醋" -> "醋")
      if (chars.length <= 3) {
        const last = chars[chars.length - 1];
        if (/[\u4e00-\u9fff]/.test(last) && !/^[吗呢吧啊的了吗事]/.test(last)) terms.add(last);
      }
    }
  }
  // Also capture single-char Chinese concrete objects preceded by action verbs in affirmative questions
  for (const m of raw.matchAll(/(?:放|加|点|滴|用|吃|喝|沾|碰)(?:点|几滴|一些|少许|一点)?([\u4e00-\u9fff]{1,3})(?=[吗呢吧？?。！!，,、\s]|$)/gu)) {
    const obj = String(m[1] || '').trim();
    if (obj && !/^[什怎哪点]/.test(obj)) terms.add(obj);
  }
  for (const et of extraTerms) {
    const s = String(et || '').trim().toLowerCase();
    if (s) terms.add(s);
  }
  return Array.from(terms).filter(Boolean);
}

/**
 * Pure clause-level deontic constraint extractor (ECHO-4.7-B).
 * Returns array of { mode, clause, repeal }.
 */
export function extractDeonticConstraint(text) {
  const raw = String(text || '').slice(0, 2048);
  if (!raw || !DEONTIC_FAST_RE.test(raw)) return [];
  const clauses = raw.split(/[。！？；;\n]+/).map((s) => s.trim()).filter(Boolean);
  const out = [];
  for (const clause of clauses) {
    const windowClause = clause.length > 80 ? clause.slice(0, 80) : clause;
    if (DEONTIC_REPEAL_RE.test(windowClause)) {
      out.push({ mode: 'repeal', clause: windowClause, repeal: true });
      continue;
    }
    if (DEONTIC_TABOO_RE.test(windowClause)) {
      out.push({ mode: 'taboo_deflect', clause: windowClause, repeal: false });
    } else if (DEONTIC_ALLERGY_RE.test(windowClause)) {
      out.push({ mode: 'allergy_avoid', clause: windowClause, repeal: false });
    } else if (DEONTIC_PROHIBIT_RE.test(windowClause)) {
      out.push({ mode: 'prohibit', clause: windowClause, repeal: false });
    }
  }
  return out;
}

function matchClauseObjectsWithQuery(clause, queryTerms) {
  const clauseTerms = extractDeonticClauseObjects(clause);
  const lowClause = String(clause || '').toLowerCase();
  const matched = [];
  const seen = new Set();
  for (const qt of queryTerms) {
    if (!qt || qt.length === 0) continue;
    if (GENERIC_ZH_BIGRAMS.has(qt) || EN_STOP_WORDS.has(qt)) continue;
    if (clauseTerms.has(qt) || (qt.length >= 2 && lowClause.includes(qt))) {
      if (!seen.has(qt)) {
        seen.add(qt);
        matched.push(qt);
      }
    } else if (qt.length === 1 && /[\u4e00-\u9fff]/.test(qt) && lowClause.includes(qt) && !/^[人他她它我你这那哪什怎]/.test(qt)) {
      if (!seen.has(qt)) {
        seen.add(qt);
        matched.push(qt);
      }
    }
  }
  // Prefer longest non-redundant target tokens for clean reporting
  return matched.filter((t) => !matched.some((other) => other.length > t.length && other.includes(t)));
}

function computeDeonticBindingForItem(query, item, intent = null, precomputedQueryTerms = null) {
  if (!item || item.superseded === true || item.overlap?.onlyGenericHits === true) {
    return { binding: 0, mode: null, targets: [], clause: null };
  }
  const text = String(item.text || item.snippet || item.hitWindowText || '');
  if (!text || !DEONTIC_FAST_RE.test(text)) {
    return { binding: 0, mode: null, targets: [], clause: null };
  }
  const constraints = extractDeonticConstraint(text).filter((c) => !c.repeal);
  if (constraints.length === 0) return { binding: 0, mode: null, targets: [], clause: null };
  const baseTerms = precomputedQueryTerms ?? extractQueryObjectTerms(query, intent);
  const queryTerms = item.viaHomophoneTo ? [...baseTerms, String(item.viaHomophoneTo).toLowerCase()] : baseTerms;
  if (queryTerms.length === 0) return { binding: 0, mode: null, targets: [], clause: null };

  const MODE_PRIORITY = { taboo_deflect: 3, allergy_avoid: 2, prohibit: 1 };
  let best = { binding: 0, mode: null, targets: [], clause: null };
  for (const c of constraints) {
    const targets = matchClauseObjectsWithQuery(c.clause, queryTerms);
    if (targets.length === 0) continue;
    const modeBonus = (c.mode === 'taboo_deflect' || c.mode === 'allergy_avoid') ? 0.20 : 0;
    const binding = Math.min(1, 0.55 + 0.25 * Math.min(2, targets.length - 1) + modeBonus);
    const better = binding > best.binding
      || (binding === best.binding && (MODE_PRIORITY[c.mode] || 0) > (MODE_PRIORITY[best.mode] || 0));
    if (better) best = { binding, mode: c.mode, targets, clause: c.clause };
  }
  return best;
}

/**
 * Evaluate read-only deonticGuard over active shortlist candidates (ECHO-4.7-B).
 * Supports AGM contraction: a newer active candidate matching the same object with
 * repeal semantics (已解除/取消禁令/不再忌口/改为允许/no longer forbidden) contracts the old taboo.
 * Never alters CRAG verdict or negationBoost.
 */
export function evaluateDeonticGuard(query, candidates = [], intent = null) {
  const list = Array.isArray(candidates) ? candidates : [];
  if (!list.length || !String(query || '').trim()) return null;

  // Collect all active repeal records with timestamps for AGM contraction
  const repeals = [];
  for (const item of list) {
    if (!item || item.superseded === true) continue;
    const text = String(item.text || item.snippet || item.hitWindowText || '');
    const rList = extractDeonticConstraint(text).filter((c) => c.repeal);
    if (rList.length === 0) continue;
    const ts = item.t ? Date.parse(item.t) : (Number.isFinite(Number(item.ts)) ? Number(item.ts) : NaN);
    for (const rc of rList) {
      repeals.push({
        item,
        clause: rc.clause,
        ts,
        lowClause: rc.clause.toLowerCase(),
        ptr: item.ptr || item.key || null,
      });
    }
  }

  let bestHit = null;
  let lastRepealed = null;
  for (const item of list.slice(0, 12)) {
    const res = computeDeonticBindingForItem(query, item, intent);
    if (res.binding < 0.55 || !res.mode) continue;
    const itemTs = item.t ? Date.parse(item.t) : (Number.isFinite(Number(item.ts)) ? Number(item.ts) : NaN);
    // AGM contraction check: newer active repeal sharing >=1 target object cancels this prohibition
    let repealedBy = null;
    for (const rp of repeals) {
      if (rp.item === item) continue;
      const isNewer = (Number.isFinite(rp.ts) && Number.isFinite(itemTs))
        ? rp.ts > itemTs
        : (Number.isFinite(rp.item?.seq) && Number.isFinite(item?.seq) ? rp.item.seq > item.seq : false);
      if (!isNewer) continue;
      if (res.targets.some((tg) => rp.lowClause.includes(tg.toLowerCase()))) {
        repealedBy = rp.ptr;
        break;
      }
    }
    if (repealedBy) {
      lastRepealed = {
        triggered: false,
        repealed: true,
        repealedBy,
        mode: null,
        targets: res.targets,
        evidencePtr: item.ptr || item.key || null,
        sourceKind: item.kind === 'mo_ledger' ? 'mo_ledger' : 'echo_word',
        supersededOverrideChecked: true,
        instruction: null,
      };
      continue;
    }
    if (!bestHit || res.binding > bestHit.binding) {
      bestHit = { item, ...res };
    }
  }

  if (bestHit) {
    return {
      triggered: true,
      mode: bestHit.mode,
      binding: Number(bestHit.binding.toFixed(4)),
      targets: bestHit.targets,
      evidencePtr: bestHit.item.ptr || bestHit.item.key || null,
      sourceKind: bestHit.item.kind === 'mo_ledger' ? 'mo_ledger' : 'echo_word',
      supersededOverrideChecked: true,
      instruction: DEONTIC_INSTRUCTIONS[bestHit.mode],
    };
  }
  return lastRepealed;
}

// ── ECHO-4.7-C Part 1: Read-Only Epistemic Slot-Witness Hint ─────────────────
function detectRequestedSlotType(query) {
  const q = String(query || '').trim();
  if (!q) return null;
  if (SLOT_CONTAINER_Q_RE.test(q)) return 'container';
  if (SLOT_LOCATION_Q_RE.test(q)) return 'location';
  if (SLOT_PERSON_Q_RE.test(q)) return 'person';
  if (SLOT_AMOUNT_Q_RE.test(q)) return 'amount';
  if (SLOT_TIME_Q_RE.test(q)) return 'time';
  return null;
}

function hasSlotWitnessForType(slotType, query, candidate) {
  const text = String(candidate?.text || candidate?.snippet || candidate?.hitWindowText || '').slice(0, 800);
  if (!text) return false;
  // Prefer existing answerRequirement from echo-evidence-policy.mjs when applicable
  const req = answerRequirement(query, candidate);
  if (req) {
    if (req.state === 'witness') return true;
    if (req.state === 'missing') return false;
  }
  switch (slotType) {
    case 'container':
      return WITNESS_CONTAINER_RE.test(text);
    case 'location':
      // Require an explicit preposition/spatial anchor OR concrete container noun (avoid bare topic mention)
      return WITNESS_CONTAINER_RE.test(text) || /(?:藏在|躲在|放在|搁在|锁在|压在|挂在|停在|住在|留在|位于|掉在|塞在|抱在|坐在|睡在|站在|趴在|在.{1,8}(?:里|中|上|下|后|前|旁|角|边|处|底|台|框|筐|箱|罐|盒|柜|屉)|\b(?:inside|behind|under|hidden\s+in|kept\s+in|stored\s+in|placed\s+in)\b)/iu.test(text);
    case 'person':
      return WITNESS_PERSON_RE.test(text);
    case 'amount':
      return WITNESS_AMOUNT_RE.test(text) && /\d|[零〇一二两三四五六七八九十百千万]/.test(text);
    case 'time':
      return WITNESS_TIME_RE.test(text);
    default:
      return false;
  }
}

/**
 * Pure read-only epistemic slot-witness hint (ECHO-4.7-C Part 1).
 * NEVER mutates CRAG verdict, confidence, abstained, or locks.
 * Evaluates top-3 active candidates on verdict in {'high', 'ambiguous'}.
 */
export function computeEpistemicHint(query, crag, candidates = []) {
  if (!crag || crag.abstained || (crag.verdict !== 'high' && crag.verdict !== 'ambiguous')) return null;
  const slotType = detectRequestedSlotType(query);
  if (!slotType) return null;
  const top3 = (Array.isArray(candidates) ? candidates : []).slice(0, 3);
  if (top3.length === 0) return null;

  for (const cand of top3) {
    if (!cand || cand.superseded === true) continue;
    const wLex = Number(cand.overlap?.weightedLexicalCoverage ?? cand.weightedLexicalCoverage ?? cand.overlap?.lexicalCoverage ?? cand.lexicalCoverage ?? 0);
    if (wLex < 0.14) continue;
    if (hasSlotWitnessForType(slotType, query, cand)) {
      return {
        status: 'witness_grounded',
        slotType,
        evidencePtr: cand.ptr || cand.key || null,
        guidance: '已定位包含目标槽位证人的真实原文记录，请直接依据原文作答，勿以模糊话术或过度入戏回避已记录事实。',
      };
    }
  }
  return {
    status: 'missing_slot_witness',
    slotType,
    evidencePtr: null,
    guidance: '当前候选仅提到相关对象，未见目标位置/数量/容器的确凿原文证人；请坦诚说明记忆不全或先查证，严禁臆造未见于原文的细节。',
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

function bm25IdfCoordScore(bm25, overlap) {
  const coordinateCoverage = Math.max(
    Number(overlap?.weightedLexicalCoverage || 0),
    Number(overlap?.exactSymbolCoverage || 0),
  );
  const idfField = 1 + Math.log1p(Math.max(0, Number(overlap?.dualFieldBm25fScore || 0)));
  return scoreMonotonicBm25Coord(bm25, coordinateCoverage * idfField);
}

function shouldKeepByHygiene(ptr, rawText, hygieneCtx) {
  if (!hygieneCtx) return true;
  if (!hygieneCtx.includeQuarantined && ptr && hygieneCtx.quarantinedSet && hygieneCtx.quarantinedSet.has(ptr)) {
    hygieneCtx.filtered.quarantined += 1;
    hygieneCtx.filtered.total += 1;
    return false;
  }
  if (!hygieneCtx.includeInjected || !hygieneCtx.includeTranscripts) {
    const cls = classifyEchoText(rawText);
    if (cls.kind === 'injection' && !hygieneCtx.includeInjected) {
      hygieneCtx.filtered.injection += 1;
      hygieneCtx.filtered.total += 1;
      return false;
    }
    if (cls.kind === 'secondhand_transcript' && !hygieneCtx.includeTranscripts) {
      hygieneCtx.filtered.secondhand_transcript += 1;
      hygieneCtx.filtered.total += 1;
      return false;
    }
  }
  return true;
}

function checkNegativeConditionForCandidate(ptr, moId, rawText, query, conditionCtx) {
  if (!conditionCtx) return false;
  const tableCond = (moId != null && conditionCtx.conditionsByMoId)
    ? conditionCtx.conditionsByMoId.get(Number(moId))
    : null;
  const inlineCond = extractInlineNegativeConditions(rawText);
  const notApplicableWhen = [
    ...(tableCond ? tableCond.notApplicableWhen : []),
    ...inlineCond.notApplicableWhen,
  ];
  const applicableWhen = [
    ...(tableCond ? tableCond.applicableWhen : []),
    ...inlineCond.applicableWhen,
  ];
  if (notApplicableWhen.length === 0 && applicableWhen.length === 0) return false;
  const evalRes = evaluateNegativeCondition(query, conditionCtx.context, {
    notApplicableWhen,
    applicableWhen,
  });
  if (evalRes.excluded) {
    if (!conditionCtx.seenExcludedPtrs.has(ptr)) {
      conditionCtx.seenExcludedPtrs.add(ptr);
      conditionCtx.excluded.push({
        ptr,
        ...(moId != null ? { moId: Number(moId) } : {}),
        matchedRule: evalRes.matchedRule,
        reason: evalRes.reason,
      });
    }
    return true;
  }
  return false;
}

// ── 路 1：FTS5 词面检索（words + summaries）──────────────────────────────────
// Scope before the FTS cut. A popular term from another source must not take
// all candidate slots before a requested source or date range is applied.
function scopedFtsRows(db, words, expr, limit, opts) {
  const base = words ? 'echo_words' : 'echo_summaries';
  const fts = base + '_fts';
  const where = [fts + ' MATCH ?'];
  const params = [expr];
  if (opts.echoSourceId) { where.push('f.echo_source_id = ?'); params.push(opts.echoSourceId); }
  if (opts.since) { where.push('julianday(d.t) >= julianday(?)'); params.push(opts.since); }
  if (opts.until) { where.push('julianday(d.t) <= julianday(?)'); params.push(opts.until); }
  const join = opts.since || opts.until ? ' JOIN ' + base + ' d ON d.rowid = f.rowid' : '';
  return db.prepare('SELECT f.rowid AS rid, bm25(' + fts + ') AS bm25_score FROM ' + fts + ' f'
    + join + ' WHERE ' + where.join(' AND ') + ' ORDER BY bm25_score, f.rowid LIMIT ?')
    .all(...params, limit);
}

function withinRetrievalScope(item, opts) {
  if (item.surface === 'l0' && item.kind === 'reflex_rule' && !item.echoSourceId) return true;
  if (opts.echoSourceId && item.kind !== 'mo_ledger' && String(item.echoSourceId) !== String(opts.echoSourceId)) return false;
  if (!opts.since && !opts.until) return true;
  const timestamp = Date.parse(item.t);
  return Number.isFinite(timestamp) && (!opts.since || timestamp >= Date.parse(opts.since))
    && (!opts.until || timestamp <= Date.parse(opts.until));
}

function searchFtsChannel(db, query, intent, units, opts, viewerCtx, hygieneCtx) {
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
  const ftsFetchCap = candCap;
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
      ftsRows = scopedFtsRows(db, true, expr, ftsFetchCap, opts);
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
        const ptr = makePtr(src.namespace, row.session, Number(row.seq));
        if (!shouldKeepByHygiene(ptr, rawText, hygieneCtx)) continue;
        const overlap = overlapForRetrieval(rawText,intent,units,ftsAdmits);
        if (!overlap) continue;

        const key = 'w:' + row.echo_source_id + ':' + Number(row.word_ord);
        if (seenKeys.has(key)) continue;
        seenKeys.add(key);

        const safeText = viewerCtx.nonOwner ? redactForViewer(rawText, viewerCtx.viewer) : rawText;
        const bm25 = bm25ByRid.get(Number(row.rid)) ?? 0;
        results.push({
          key,
          kind: 'echo_word',
          surface: 'words',
          ptr,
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
          channelScore: (overlap.exactSymbolCoverage * 4.0) + ((overlap.weakSymbolCoverage || 0) * 1.1) + (overlap.lexicalCoverage * 2.0) + bm25IdfCoordScore(bm25, overlap),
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
      const sumFts = scopedFtsRows(db, false, expr, sumCap, opts);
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
          const sumPtr = 'idx:' + String(row.cmp_id);
          if (!shouldKeepByHygiene(sumPtr, rawText, hygieneCtx)) continue;
          const overlap = overlapForRetrieval(rawText,intent,units,ftsAdmits);
          if (!overlap) continue;

          const key = 's:' + row.echo_source_id + ':' + String(row.cmp_id);
          if (seenKeys.has(key)) continue;
          seenKeys.add(key);

          const safeText = viewerCtx.nonOwner ? redactForViewer(rawText, viewerCtx.viewer) : rawText;
          const bm25 = bm25ByRid.get(Number(row.rid)) ?? 0;
          results.push({
            key,
            kind: 'echo_summary',
            surface: 'summaries',
            ptr: sumPtr,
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
            channelScore: (overlap.exactSymbolCoverage * 3.6) + (overlap.lexicalCoverage * 1.8) + bm25IdfCoordScore(bm25, overlap),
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

  // 1c. P0-A 可控实验开关（默认关闭保 4.4 基线 0 回归）：精确词面不足时调用 echo-lexical-expansion.mjs
  //     追加限量中文长问句候选，严格追加在原精确命中之后且绝不挤出或重排原有精确命中。
  const wantLexicalExpand = lexicalExpandEnabled(opts.lexicalExpand);
  if (wantLexicalExpand && results.length < 5) {
    const exactBefore = results.length;
    const { grams, entities, hasChinese } = extractChineseExpansionGrams(query);
    if (hasChinese && [...String(query)].length >= 3 && grams.length > 0) {
      const expClauses = [];
      const seenExpClause = new Set();
      for (const token of [...entities, ...grams].slice(0, 24)) {
        const built = buildSearchText(token);
        const toks = built.tokens.map((x) => quoteFtsToken(x.t));
        const clause = toks.length === 1 ? toks[0] : (toks.length >= 2 ? '(' + toks.join(' AND ') + ')' : '');
        if (clause && !seenExpClause.has(clause)) {
          seenExpClause.add(clause);
          expClauses.push(clause);
        }
      }
      const candidateDocs = [];
      if (expClauses.length > 0) {
        const expExpr = expClauses.join(' OR ');
        try {
          const expFtsRows = scopedFtsRows(db, true, expExpr, candCap, opts);
          if (expFtsRows.length > 0) {
            const rids = expFtsRows.map((r) => Number(r.rid));
            const bm25ByRid = new Map(expFtsRows.map((r) => [Number(r.rid), Number(r.bm25_score)]));
            const audCols = optionalAudienceCols(db, 'echo_words', 'w');
            const where = ['w.rowid IN (' + rids.map(() => '?').join(',') + ')'];
            const params = [...rids];
            if (opts.echoSourceId) { where.push('w.echo_source_id = ?'); params.push(opts.echoSourceId); }
            if (opts.since) { where.push('julianday(w.t) >= julianday(?)'); params.push(opts.since); }
            if (opts.until) { where.push('julianday(w.t) <= julianday(?)'); params.push(opts.until); }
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
              const ptr = makePtr(src.namespace, row.session, Number(row.seq));
              if (!shouldKeepByHygiene(ptr, rawText, hygieneCtx)) continue;
              const key = 'w:' + row.echo_source_id + ':' + Number(row.word_ord);
              if (seenKeys.has(key)) continue;
              candidateDocs.push({
                id: key,
                text: rawText,
                row,
                src,
                ptr,
                bm25: bm25ByRid.get(Number(row.rid)) ?? 0,
              });
            }
          }
        } catch { /* lexical expansion prefetch degrades silently without touching exact hits */ }
      }
      const maxAdd = Math.min(10, Math.max(0, candCap - exactBefore));
      const expanded = expandChineseLexical(query, candidateDocs, {
        enabled: true,
        exactTermCount: exactBefore,
        minExactTerms: 5,
        maxAdd,
      });
      const minExactScore = exactBefore > 0
        ? results.reduce((m, r) => Math.min(m, Number(r.channelScore) || 0), Infinity)
        : null;
      for (const entry of expanded.added) {
        const doc = entry.document;
        if (!doc || seenKeys.has(doc.id)) continue;
        seenKeys.add(doc.id);
        const safeText = viewerCtx.nonOwner ? redactForViewer(doc.text, viewerCtx.viewer) : doc.text;
        const overlap = evaluateTextOverlap(doc.text, intent, units);
        const rawScore = (overlap.exactSymbolCoverage * 4.0)
          + ((overlap.weakSymbolCoverage || 0) * 1.1)
          + (overlap.lexicalCoverage * 2.0)
          + (entry.score * 0.8);
        const boundedScore = minExactScore !== null && Number.isFinite(minExactScore)
          ? Math.min(rawScore, Math.max(0.01, minExactScore * 0.85))
          : rawScore;
        results.push({
          key: doc.id,
          kind: 'echo_word',
          surface: 'words',
          ptr: doc.ptr,
          echoSourceId: doc.row.echo_source_id,
          namespace: doc.src.namespace,
          wordOrd: Number(doc.row.word_ord),
          session: doc.row.session,
          seq: Number(doc.row.seq),
          t: doc.row.t,
          role: doc.row.role || null,
          text: safeText,
          snippet: safeText.length > 280 ? safeText.slice(0, 280) + '…' : safeText,
          authority: 'echo_word',
          superseded: false,
          supersededBy: null,
          validUntil: null,
          bm25: doc.bm25,
          overlap,
          channelScore: boundedScore,
          lexicalExpanded: true,
          lexicalExpansionCoverage: entry.coverage,
          lexicalExpansionScore: entry.score,
        });
      }
      status.lexicalExpansion = {
        enabled: true,
        triggered: true,
        exactBefore,
        added: results.length - exactBefore,
        coverage: expanded.coverage,
      };
    } else {
      status.lexicalExpansion = { enabled: true, triggered: false, exactBefore, added: 0, coverage: 0 };
    }
  }

  status.count = results.length;
  return { items: results.slice(0, candCap), status };
}


// Internal cross-module exports for sibling echo-hybrid modules
export { BOOK_TITLE_ENTITY_RE, DEONTIC_FAST_RE, EARLIEST_INIT_CUE_RE, EN_STOP_WORDS, GENERIC_EN_TECH_TERMS, GENERIC_ZH_BIGRAMS, PATH_TWO_SEG_RE, QUOTED_ENTITY_RE, SUPERSEDE_NEG_VOICE_RE, checkNegativeConditionForCandidate, computeBitemporalBoost, computeBitemporalConflictProvenance, computeDeonticBindingForItem, defaultEchoGenome, extractQueryObjectTerms, extractQueryUnits, extractScopedAliases, extractTemporalQuerySpec, filterByOrdinalVisibility, hasMultiChoiceStatusEnum, isBareNumericTerm, ledgerAdmits, matchesDomainTerm, normalizeWeightsForChannels, optionalAudienceCols, overlapForRetrieval, overlapState, quoteFtsToken, resolveBitemporalOptional, retirementAdmits, scopedFtsRows, searchFtsChannel, shouldKeepByHygiene, tableExists, unwrapDb, withinRetrievalScope };
