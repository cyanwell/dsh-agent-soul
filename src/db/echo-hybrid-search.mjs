// src/db/echo-hybrid-search.mjs —— AgentSoul ECHO P0 混合记忆检索与事实可靠性引擎
// ============================================================================
// 4 项零模型体积增量（增量延迟 < 30ms）核心增强：
//   1. 动态意图路由 + 三路动态权重 RRF（k = 60）：FTS5 词面 + 句窗语义向量 + 《墨》结构化账本；
//   2. 精确符号/代码标识符/版本号/错误码加权 + 否定/约束词对齐 + 时态偏好识别；
//   3. 《墨》双时态旁路废止链（mo_ledger_supersede）：现行有效《墨》享权威度加权，
//      已废止旧《墨》自动标注 superseded/supersededBy/validUntil 并降权 ×0.25（且自动拉升新结论防诈尸）；
//   4. CRAG 三态自纠偏门控（high / ambiguous / abstain）：宁缺毋滥，终结 Top-K 强推噪音；
//   5. 预留可选 rerankerFn(query, candidates) 插件槽，供 P1 ONNX Cross-Encoder 精排无缝直插。

import { embeddingIdentity, matchesRegisteredSpace, getFallbackProvider } from './echo-vector-space.mjs';
import { buildSearchText, isCjkChar } from './search.mjs';
import { stripPromptWrappers } from './echo-injection-guard.mjs';
import { continueFromStore } from '../memory/echo-continuation.mjs';
import { computeZScore } from './echo-isotropy.mjs';
import {
  EXTENDED_EN_STOP_WORDS,
  computeChannelSharpness,
  adaptChannelWeights,
  normalizeEnglishStemLite,
  scoreMonotonicBm25Coord,
  scoreDualFieldBm25f,
  compileSingleDocumentBm25f,
  computeDirectedInheritanceLift,
} from './echo-adaptive-fusion.mjs';
import {
  extractInformationUnits,
  compileShortlistScorers,
  deduplicateContextByInheritance,
  computeInformationDensity,
  estimateTokensLite,
} from '../memory/echo-information-inheritance.mjs';
import { speakerEvidence, conflictingSpeaker } from '../memory/echo-speaker-evidence.mjs';
import { compileSelectors, checkSelectors, compileEvidenceQuery, planVectorUse, guardVectorContrast, assessEvidence, directionalAdjustment, evidenceRoute, answerRequirement } from '../memory/echo-evidence-policy.mjs';
import * as echoTemporal from './echo-temporal.mjs';
const { extractTemporalQuerySpec, filterByOrdinalVisibility, computeBitemporalBoost, computeBitemporalConflictProvenance, extractScopedAliases } = echoTemporal;
import { buildReadOnlyEvolutionTimeline } from '../memory/echo-event-worlds.mjs';
const resolveBitemporalOptional = typeof echoTemporal.resolveBitemporal === 'function'
  ? echoTemporal.resolveBitemporal
  : null;
import { getSupersededMap, resolveSupersedeTarget } from './ledger-service.mjs';
import {
  buildNormalizedLaplacianCSR,
  coherentInterferenceRerank,
  selfDrivingRelationalRerank,
  projectUnitSoftWhiteDirection,
} from './echo-math-kernel.mjs';
import { runEchoRelationalOperator } from './echo-relational-operator.mjs';
import {
  computeOrthogonalResidualQuery,
  scoreResidualSecondHop,
  calibrateEvidenceFeatures,
  extractRareTermsFromText,
  extractExactSymbolsFromText,
  extractUncoveredQueryTerms,
} from './echo-residual-hop.mjs';
import { loadHistoricalBridgeEdges } from './echo-graph.mjs';
import {
  signedEdgeRerank,
  buildExactSupersedeEdges,
  linearizeExactSupersessionOrder,
  normalizeExactPtr,
  parseExactScopedPtr,
} from './echo-signed-rerank.mjs';
import {
  extractDocumentStructuralFields,
  createStructuralBm25fIndex,
  reconstructOrderBeam2Opt,
} from './echo-structural-anchors.mjs';
import { searchWindowVectors, searchWindowVectorsAsync } from './echo-window-search.mjs';
import { resolveVectorsDbForMetaDb, openVectorsStore } from './vectors-store.mjs';
import { makePtr } from './ptr.mjs';
import { isMainThread } from 'node:worker_threads';
import { awaitEchoAbortable, emptyEchoRecall, isEchoReadLocked, queryHybridInWorker, withShortEchoReadTimeout } from './echo-query-worker.mjs';
import { classifyEchoText } from './echo-injection-guard.mjs';
import { expandChineseLexical, extractChineseExpansionGrams, lexicalExpandEnabled } from './echo-lexical-expansion.mjs';
import { buildScopedHomophoneIndex, findScopedHomophoneMatches } from './echo-zh-homophone.mjs';
import { classifyExternalDelivery } from '../adapters/outbox.mjs';
import {
  isToolFrame,
  lookupToolSymbolFollowupDialogue,
  loadBatchTemplateSignatures,
  isBatchTemplateItem,
} from './echo-tool-compact.mjs';
import { loadActiveQuarantinedSet } from '../memory/echo-hygiene.mjs';
import {
  getConditionsByMoId,
  extractInlineNegativeConditions,
  evaluateNegativeCondition,
} from '../memory/echo-conditions.mjs';
import {
  allowed,
  isPrivilegedViewer,
  redactForViewer,
  resolveViewerOrDefault,
  inferAudienceFromStorageRow,
} from '../security/audience-policy.mjs';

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

function listWindowModelRows(targetDb) {
  if (!targetDb || !tableExists(targetDb, 'echo_vector_models', true)) return [];
  try {
    return targetDb
      .prepare("SELECT * FROM echo_vector_models WHERE preprocess_spec LIKE '%sentence-window%' ORDER BY created_at DESC")
      .all()
      .map((r) => ({
        space: embeddingIdentity(r),
        modelKey: String(r.model_key || ''),
        modelId: String(r.model_id || ''),
        dimension: Number(r.dimension) || 0,
        createdAt: String(r.created_at || ''),
      }))
      .filter((r) => Boolean(r.modelKey));
  } catch (err) {
    if (isEchoReadLocked(err)) throw err;
    return [];
  }
}

function probeWindowVectorPresence(targetDb, sourceIds, modelKey) {
  const present = new Set();
  if (!targetDb || !modelKey || !Array.isArray(sourceIds) || sourceIds.length === 0) return present;
  if (!tableExists(targetDb, 'echo_word_windows', true)) return present;
  try {
    const stmt = targetDb.prepare('SELECT 1 AS x FROM echo_word_windows WHERE echo_source_id = ? AND model_key = ? LIMIT 1');
    for (const sid of sourceIds) {
      if (stmt.get(sid, modelKey)) present.add(sid);
    }
  } catch (err) { if (isEchoReadLocked(err)) throw err; }
  return present;
}

function countWindowVectorsForModel(targetDb, sourceIds, modelKey) {
  if (!targetDb || !modelKey || !Array.isArray(sourceIds) || sourceIds.length === 0) return 0;
  if (!tableExists(targetDb, 'echo_word_windows', true)) return 0;
  let total = 0;
  try {
    const stmt = targetDb.prepare('SELECT COUNT(*) AS n FROM echo_word_windows WHERE echo_source_id = ? AND model_key = ?');
    for (const sid of sourceIds) {
      const r = stmt.get(sid, modelKey);
      total += Number(r && r.n) || 0;
    }
  } catch (err) { if (isEchoReadLocked(err)) throw err; }
  return total;
}

function extractEmbedderHints(opts, qVecOverride = null) {
  const vec = qVecOverride || (opts && opts.queryVector) || null;
  const emb = opts && opts.embedder ? opts.embedder : null;
  let wantDimension = null;
  if (vec && Number.isFinite(Number(vec.length)) && Number(vec.length) > 0) {
    wantDimension = Number(vec.length);
  } else if (emb) {
    const d = Number(emb.dimension || (emb.fingerprint && emb.fingerprint.dimension) || (emb.modelSpec && emb.modelSpec.dimension) || 0);
    if (Number.isFinite(d) && d > 0) wantDimension = d;
  }
  const wantModelId = String(
    (opts && opts.modelId)
    || (emb && emb.fingerprint && emb.fingerprint.modelId)
    || (emb && emb.modelSpec && emb.modelSpec.modelId)
    || (emb && emb.modelId)
    || '',
  ).trim() || null;
  return { wantDimension, wantModelId };
}

function resolveWindowSearchPlan(metaDb, candidateSourceIds, explicitModelKey, opts, qVecOverride = null) {
  const probeDbs = [];
  let ownedExtStore = null;
  try {
    if (opts.vectorDb) {
      probeDbs.push(opts.vectorDb);
    } else if (opts.preferMetaOnly !== true) {
      const vecPath = resolveVectorsDbForMetaDb(metaDb);
      if (vecPath) {
        try {
          ownedExtStore = openVectorsStore(vecPath, { readOnly: true });
          if (ownedExtStore && ownedExtStore.db) probeDbs.push(ownedExtStore.db);
        } catch (err) { if (isEchoReadLocked(err)) throw err; }
      }
    }
    probeDbs.push(metaDb);

    const { wantDimension, wantModelId } = extractEmbedderHints(opts, qVecOverride);
    const provider = opts.queryVectorFingerprint || opts.embedder;
    let modelMismatch = false;

    const hasFallbackProvider = Boolean(
      (opts && typeof opts.resolveEmbedderForModel === 'function')
      || (opts && opts.fallbackEmbedders && (
        (opts.fallbackEmbedders instanceof Map && opts.fallbackEmbedders.size > 0)
        || (typeof opts.fallbackEmbedders === 'object' && Object.keys(opts.fallbackEmbedders).length > 0)
      )),
    );

    const buildPerSourceFallbackPlans = (emptySources, allWindowModels, excludeModelKey, primaryDim) => {
      if (!Array.isArray(emptySources) || emptySources.length === 0) return [];
      if (!Array.isArray(allWindowModels) || allWindowModels.length === 0) return [];
      const plans = [];
      for (const sid of emptySources) {
        let best = null;
        for (const m of allWindowModels) {
          if (!m || !m.modelKey) continue;
          if (excludeModelKey && m.modelKey === excludeModelKey) continue;
          const mDim = Number(m.dimension) || 0;
          const sameDim = Boolean(primaryDim && primaryDim > 0 && mDim === primaryDim);
          // A second key may use different weights even at identical dimensions.
          if (!hasFallbackProvider) continue;
          let rowCount = 0;
          for (const pdb of probeDbs) {
            rowCount = Math.max(rowCount, countWindowVectorsForModel(pdb, [sid], m.modelKey));
          }
          if (rowCount <= 0) continue;
          if (
            !best
            || (sameDim && !best.sameDim)
            || (sameDim === best.sameDim && (
              rowCount > best.rowCount
              || (rowCount === best.rowCount && String(m.createdAt || '') > String(best.createdAt || ''))
            ))
          ) {
            best = {
              echoSourceId: sid,
              modelKey: m.modelKey,
              modelId: m.modelId || null,
              dimension: mDim || null,
              rowCount,
              sameDim,
              space: m.space,
              allowDimensionLookup: allWindowModels.filter(x=>x.dimension===mDim).length===1,
              createdAt: m.createdAt || '',
            };
          }
        }
        if (best) plans.push(best);
      }
      return plans;
    };

    // 1. 收集候选窗口模型（显式优先，否则收集外部向量分库 + meta.sqlite 全部 sentence-window 模型）
    let allWindowModels = [];
    let candidateModels = [];
    let filteredByDimension = false;
    if (explicitModelKey) {
      const mk = String(explicitModelKey);
      let meta = null;
      for (const pdb of probeDbs) {
        const hit = listWindowModelRows(pdb).find((r) => r.modelKey === mk);
        if (hit) { meta = hit; break; }
      }
      candidateModels = [meta || { modelKey: mk, modelId: '', dimension: 0, createdAt: '' }];
      // BUG-08 修复：显式传 modelKey 时仍严格执行维度门禁校验，绝不跨维度强查
      if (wantDimension && wantDimension > 0) {
        const before = candidateModels.length;
        candidateModels = candidateModels.filter((m) => !m.dimension || Number(m.dimension) === wantDimension);
        if (before > 0 && candidateModels.length === 0) filteredByDimension = true;
      }
    } else {
      const seenModels = new Set();
      for (const pdb of probeDbs) {
        for (const row of listWindowModelRows(pdb)) {
          if (!seenModels.has(row.modelKey)) {
            seenModels.add(row.modelKey);
            allWindowModels.push(row);
          }
        }
      }
      candidateModels = allWindowModels.slice();
      // ★ v3.1.1 精准维度门禁：已知查询向量/底座维度时，严格过滤维度一致的模型，绝不拿 1024d 去查 512d 矩阵！
      if (wantDimension && wantDimension > 0) {
        const before = candidateModels.length;
        candidateModels = candidateModels.filter((m) => Number(m.dimension) === wantDimension);
        if (before > 0 && candidateModels.length === 0) filteredByDimension = true;
      }
    }

    if (candidateModels.length) {
      candidateModels = candidateModels.filter(m =>
        (!wantModelId || m.modelId===wantModelId) && matchesRegisteredSpace(provider,m.space));
      // Callers with just a vector or dimension cannot disambiguate two
      // different spaces. Require a key or a more specific fingerprint.
      if (!explicitModelKey && candidateModels.length>1) {
        const visible = candidateModels.filter(m=>probeDbs.some(pdb=>
          probeWindowVectorPresence(pdb,candidateSourceIds,m.modelKey).size>0));
        if (new Set(visible.map(m=>JSON.stringify(m.space))).size>1) candidateModels=[];
        else if (visible.length) candidateModels=visible;
      }
      modelMismatch = candidateModels.length===0;
    }
    if (candidateModels.length === 0) {
      // 仅当未显式指定 modelKey 且调用方显式提供了跨维 fallback embedder 时，尝试为源规划安全跨维回落
      const fallbackPlans = (!explicitModelKey && hasFallbackProvider)
        ? buildPerSourceFallbackPlans(candidateSourceIds, allWindowModels, null, wantDimension)
        : [];
      return {
        modelKey: null,
        modelId: null,
        dimension: null,
        dimensionMismatch: filteredByDimension,
        modelMismatch,
        activeSources: [],
        skippedEmptySources: candidateSourceIds.slice(),
        fallbackPlans,
      };
    }

    // 2. 为每个候选模型做 O(log N) 点查，优先匹配对应 model_id 且有非空窗口向量的最新 model_key
    let chosenModel = candidateModels[0];
    let chosenActiveSet = new Set();
    let bestModelIdMatch = false;
    let bestActiveCount = -1;
    let bestRowCount = -1;
    let bestCreatedAt = '';

    for (const m of candidateModels) {
      const mk = m.modelKey;
      const activeSet = new Set();
      for (const pdb of probeDbs) {
        const hitSet = probeWindowVectorPresence(pdb, candidateSourceIds, mk);
        for (const sid of hitSet) activeSet.add(sid);
      }
      if (activeSet.size === 0) continue;

      if (candidateModels.length === 1) {
        chosenModel = m;
        chosenActiveSet = activeSet;
        bestActiveCount = activeSet.size;
        break;
      }

      const isModelIdMatch = Boolean(wantModelId && m.modelId === wantModelId);
      let rowCount = 0;
      const activeList = Array.from(activeSet);
      for (const pdb of probeDbs) {
        rowCount = Math.max(rowCount, countWindowVectorsForModel(pdb, activeList, mk));
      }

      // 优先规则：
      //   1) 精确匹配 wantModelId 的非空模型优先；
      //   2) 同匹配级别下，若 wantModelId 命中则优先最新 createdAt（再按 rowCount 破平）；
      //      否则沿用最大覆盖窗口数 rowCount（再按 activeSet.size 破平）。
      const better = bestActiveCount < 0
        || (isModelIdMatch && !bestModelIdMatch)
        || (isModelIdMatch === bestModelIdMatch && (
          isModelIdMatch
            ? (m.createdAt > bestCreatedAt || (m.createdAt === bestCreatedAt && (rowCount > bestRowCount || activeSet.size > bestActiveCount)))
            : (rowCount > bestRowCount || (rowCount === bestRowCount && activeSet.size > bestActiveCount))
        ));
      if (better) {
        chosenModel = m;
        chosenActiveSet = activeSet;
        bestModelIdMatch = isModelIdMatch;
        bestActiveCount = activeSet.size;
        bestRowCount = rowCount;
        bestCreatedAt = m.createdAt || '';
      }
    }

    const activeSources = candidateSourceIds.filter((sid) => chosenActiveSet.has(sid));
    const skippedEmptySources = candidateSourceIds.filter((sid) => !chosenActiveSet.has(sid));
    const fallbackPlans = (!explicitModelKey && skippedEmptySources.length > 0)
      ? buildPerSourceFallbackPlans(
        skippedEmptySources,
        allWindowModels,
        chosenModel.modelKey,
        wantDimension || chosenModel.dimension || null,
      )
      : [];
    return {
      modelKey: chosenModel.modelKey,
      space: chosenModel.space,
      modelId: chosenModel.modelId || null,
      dimension: chosenModel.dimension || null,
      activeSources,
      skippedEmptySources,
      fallbackPlans,
    };
  } finally {
    if (ownedExtStore) {
      try { ownedExtStore.close(); } catch {}
    }
  }
}

// ── 路 2：句窗语义向量检索（优雅降级，永不阻断）───────────────────────────────
async function searchVectorChannel(db, query, intent, units, opts, viewerCtx, hygieneCtx) {
  const status = { available: false, degraded: false, count: 0, reason: null, mode: null };
  if (opts.enableVector === false) {
    status.reason = 'disabled';
    return { items: [], status };
  }

  const vecLimit = Math.max(20, Math.min(80, Number(opts.vectorCandidateLimit) || (opts.limit * 4)));
  const vecFetchLimit = vecLimit;
  const includeNonDialogue = opts.includeNonDialogue === true || opts.includeInjected === true;
  let rawHits = null;
  let resolvedSourceId = opts.echoSourceId || null;
  let hopfieldContext = null;
  const projectedRefsBySource = new Map();
  let relationalContext = null;


  try {
    if (typeof opts.vectorSearchFn === 'function') {
      status.mode = 'injected';
      const out = await awaitEchoAbortable(opts.vectorSearchFn(query, {
        db,
        limit: vecLimit,
        echoSourceId: resolvedSourceId,
        intent,
        includeNonDialogue,
      }), opts.signal);
      rawHits = Array.isArray(out) ? out : (out && Array.isArray(out.results) ? out.results : []);
      status.geometry = out?.geometry ?? opts.geometry;
      status.available = true;
      if (out && out._projectedRef && resolvedSourceId) {
        projectedRefsBySource.set(String(resolvedSourceId), out._projectedRef);
      }
      if (opts.queryVector || (out && (out.queryVector || out._projectedRef))) {
        const injectedQVec = opts.queryVector || out?.queryVector || null;
        relationalContext = {
          qVec: injectedQVec,
          dimension: injectedQVec ? injectedQVec.length : null,
          projectedRefsBySource,
          activeFrame: opts.isotropyFrame || out?._projectedRef?.activeFrame || null,
        };
      }
    } else if (
      opts.queryVector
      || (opts.embedder && typeof opts.embedder.embedQueries === 'function')
      || typeof opts.resolveEmbedderForModel === 'function'
      || Boolean(opts.fallbackEmbedders)
    ) {
      if (!tableExists(db, 'echo_index_sources', true)) {
        status.degraded = true;
        status.reason = 'vector_tables_missing';
        return { items: [], status };
      }

      const candidateSourceIds = resolvedSourceId
        ? [String(resolvedSourceId)]
        : db
            .prepare("SELECT echo_source_id FROM echo_index_sources WHERE state = 'committed' ORDER BY generation DESC, echo_source_id ASC")
            .all()
            .map((r) => String(r.echo_source_id))
            .filter(Boolean);

      if (candidateSourceIds.length === 0) {
        status.degraded = true;
        status.reason = 'no_committed_source';
        return { items: [], status };
      }

      let qVec = opts.queryVector || null;
      const preHints = extractEmbedderHints(opts, qVec);
      let plan = null;
      if (preHints.wantDimension || opts.modelKey) {
        plan = resolveWindowSearchPlan(db, candidateSourceIds, opts.modelKey || null, opts, qVec);
        const hasFallbackPlans = Array.isArray(plan.fallbackPlans) && plan.fallbackPlans.length > 0;
        if (!plan.modelKey && !hasFallbackPlans) {
          status.degraded = true;
          status.reason = plan.dimensionMismatch ? 'dimension_mismatch' : plan.modelMismatch ? 'vector_space_mismatch' : 'window_model_not_found';
          return { items: [], status };
        }
        if (plan.activeSources.length === 0 && !hasFallbackPlans) {
          status.degraded = true;
          status.reason = 'ECHO_WINDOW_SOURCE_EMPTY';
          status.coveredSources = [];
          status.skippedEmptySources = plan.skippedEmptySources;
          return { items: [], status };
        }
      }

      if (!qVec && opts.embedder && typeof opts.embedder.embedQueries === 'function') {
        const needPrimaryEmbed = !plan || plan.activeSources.length > 0;
        if (needPrimaryEmbed) {
          const request = opts.embedder.deferred
            ? opts.embedder.embedQueries([query],plan?.space)
            : opts.embedder.embedQueries([query]);
          const embedded = await awaitEchoAbortable(request, opts.signal);
          opts.signal?.throwIfAborted();
          opts.checkCancelled?.();
          qVec = embedded && embedded[0] ? embedded[0].vector : null;
        }
      }

      if (!plan) {
        plan = resolveWindowSearchPlan(db, candidateSourceIds, opts.modelKey || null, opts, qVec);
        const hasFallbackPlans = Array.isArray(plan.fallbackPlans) && plan.fallbackPlans.length > 0;
        if (!plan.modelKey && !hasFallbackPlans) {
          status.degraded = true;
          status.reason = plan.dimensionMismatch ? 'dimension_mismatch' : plan.modelMismatch ? 'vector_space_mismatch' : 'window_model_not_found';
          return { items: [], status };
        }
        if (plan.activeSources.length === 0 && !hasFallbackPlans) {
          status.degraded = true;
          status.reason = 'ECHO_WINDOW_SOURCE_EMPTY';
          status.coveredSources = [];
          status.skippedEmptySources = plan.skippedEmptySources;
          return { items: [], status };
        }
      }

      if (!qVec && plan.activeSources.length > 0) {
        status.degraded = true;
        status.reason = 'query_embedding_unavailable';
        return { items: [], status };
      }

      const modelKey = plan.modelKey;
      status.mode = 'window-vectors';
      if (modelKey) status.modelKey = modelKey;
      if (plan.dimension || qVec) status.dimension = plan.dimension || (qVec ? qVec.length : null);
      if (plan.modelId) status.modelId = plan.modelId;
      const mergedHits = [];
      const coveredSources = [];
      const skippedEmptySet = new Set(plan.skippedEmptySources || []);
      const fallbackSources = [];
      let lastError = null;
      let primaryActiveFrame = null;

      if (modelKey && qVec && plan.activeSources.length > 0) {
        for (const srcId of plan.activeSources) {
          opts.checkCancelled?.();
          opts.signal?.throwIfAborted();
          try {
            const res = await searchWindowVectorsAsync(db, qVec, {
              modelKey,
              echoSourceId: srcId,
              limit: vecFetchLimit,
              includeNonDialogue,
              isotropyFrame: opts.isotropyFrame,
              useIsotropy: opts.useIsotropy,
              vectorDb: opts.vectorDb || null,
              preferMetaOnly: opts.preferMetaOnly === true,
              kernelEndpoint: opts.ternaryEndpoint || opts.kernelEndpoint || null,
              disableTernary: opts.disableTernary === true,
            });
            coveredSources.push(srcId);
            if (res && res._projectedRef) {
              projectedRefsBySource.set(srcId, res._projectedRef);
              if (!primaryActiveFrame && res._projectedRef.activeFrame) {
                primaryActiveFrame = res._projectedRef.activeFrame;
              }
            }
            const rows = Array.isArray(res && res.results) ? res.results : [];
            for (const hit of rows) {
              mergedHits.push({
                ...hit,
                geometry: res.geometry,
                echoSourceId: hit.echoSourceId || srcId,
              });
            }
          } catch (srcErr) {
            if (isEchoReadLocked(srcErr)) throw srcErr;
            if (srcErr && srcErr.code === 'ECHO_WINDOW_SOURCE_EMPTY') {
              skippedEmptySet.add(srcId);
            } else {
              lastError = srcErr;
            }
          }
        }
      }

      // Encode once per registered model key. No shared query buffer across model keys.
      const fallbackPlans = Array.isArray(plan.fallbackPlans) ? plan.fallbackPlans : [];
      if (fallbackPlans.length > 0) {
        const resolveFallbackQueryVec = async (fp) => {
          const targetDim = Number(fp.dimension) || 0;
          const modelMeta = {
            modelKey: fp.modelKey,
            modelId: fp.modelId || null,
            dimension: targetDim || null,
            echoSourceId: fp.echoSourceId,
            space: fp.space,
            allowDimensionLookup: fp.allowDimensionLookup,
          };
          let provider = getFallbackProvider(opts.fallbackEmbedders, modelMeta);
          if (!provider && typeof opts.resolveEmbedderForModel === 'function') {
            try {
              provider = await awaitEchoAbortable(opts.resolveEmbedderForModel(modelMeta), opts.signal);
              opts.signal?.throwIfAborted();
              opts.checkCancelled?.();
            } catch (fbErr) {
              if (isEchoReadLocked(fbErr)) throw fbErr;
              provider = null;
            }
          }
          if (!provider || !matchesRegisteredSpace(provider.embedder || provider, fp.space)) return null;

          let vec = null;
          if (Array.isArray(provider) || ArrayBuffer.isView(provider)) {
            vec = provider;
          } else if (provider.vector && (Array.isArray(provider.vector) || ArrayBuffer.isView(provider.vector))) {
            vec = provider.vector;
          } else {
            const embObj = typeof provider.embedQueries === 'function'
              ? provider
              : (provider.embedder && typeof provider.embedder.embedQueries === 'function' ? provider.embedder : null);
            if (embObj) {
              const embedded = await awaitEchoAbortable(embObj.embedQueries([query]), opts.signal);
              opts.signal?.throwIfAborted();
              opts.checkCancelled?.();
              vec = embedded && embedded[0] ? embedded[0].vector : null;
            }
          }

          // 严格维度校验：绝不拿不匹配维度的向量强查矩阵
          if (!vec || (targetDim > 0 && vec.length !== targetDim)) {
            return null;
          }
          return vec;
        };

        const plansByModel = new Map();
        for (const fp of fallbackPlans) {
          if (!plansByModel.has(fp.modelKey)) plansByModel.set(fp.modelKey, []);
          plansByModel.get(fp.modelKey).push(fp);
        }
        for (const group of plansByModel.values()) {
          const sample = group[0];
          const fbVec = await resolveFallbackQueryVec(sample);
          if (!fbVec) continue;
          for (const fp of group) {
            opts.checkCancelled?.();
            opts.signal?.throwIfAborted();
            const srcId = fp.echoSourceId;
            if (coveredSources.includes(srcId)) continue;
            try {
              const res = await searchWindowVectorsAsync(db, fbVec, {
                modelKey: fp.modelKey,
                echoSourceId: srcId,
                limit: vecFetchLimit,
                includeNonDialogue,
                isotropyFrame: undefined,
                useIsotropy: opts.useIsotropy,
                vectorDb: opts.vectorDb || null,
                preferMetaOnly: opts.preferMetaOnly === true,
                kernelEndpoint: opts.ternaryEndpoint || opts.kernelEndpoint || null,
                disableTernary: opts.disableTernary === true,
              });
              coveredSources.push(srcId);
              skippedEmptySet.delete(srcId);
              fallbackSources.push({
                echoSourceId: srcId,
                modelKey: fp.modelKey,
                modelId: fp.modelId || null,
                dimension: fp.dimension || fbVec.length,
                fallbackFromModelKey: modelKey || null,
              });
              // Do not share projections or centering across distinct encoders.
              const rows = Array.isArray(res && res.results) ? res.results : [];
              for (const hit of rows) {
                mergedHits.push({
                  ...hit,
                  geometry: res.geometry,
                  echoSourceId: hit.echoSourceId || srcId,
                  fallbackFromModelKey: modelKey || null,
                });
              }
            } catch (srcErr) {
              if (isEchoReadLocked(srcErr)) throw srcErr;
              if (srcErr && srcErr.code === 'ECHO_WINDOW_SOURCE_EMPTY') {
                skippedEmptySet.add(srcId);
              } else {
                lastError = srcErr;
              }
            }
          }
        }
      }

      const skippedEmptySources = Array.from(skippedEmptySet);

      if (coveredSources.length === 0) {
        status.available = false;
        status.degraded = true;
        status.reason = (lastError && lastError.code) || (plan.dimensionMismatch ? 'dimension_mismatch' : 'ECHO_WINDOW_SOURCE_EMPTY');
        status.coveredSources = [];
        status.skippedEmptySources = skippedEmptySources;
        return { items: [], status };
      }

      if (!status.modelKey && fallbackSources.length > 0) {
        status.modelKey = fallbackSources[0].modelKey;
        status.dimension = fallbackSources[0].dimension;
        if (fallbackSources[0].modelId) status.modelId = fallbackSources[0].modelId;
      }
      if (fallbackSources.length > 0) {
        status.fallbackSources = fallbackSources;
      }

      const bySimilarity = (a, b) => {
        const sa = Number(a.score !== undefined ? a.score : a.similarity) || 0;
        const sb = Number(b.score !== undefined ? b.score : b.similarity) || 0;
        if (sb !== sa) return sb - sa;
        return String(a.ptr || '').localeCompare(String(b.ptr || ''));
      };
      if (!fallbackSources.length) {
        rawHits = mergedHits.sort(bySimilarity).slice(0, vecFetchLimit);
      } else {
        // Cosine magnitudes are not comparable across embedding spaces.
        // Interleave local ranks, then require independent text support.
        const spaces = new Map();
        const keyOf = new Map(fallbackSources.map(f=>[f.echoSourceId,f.modelKey]));
        for (const hit of mergedHits) {
          const key = keyOf.get(hit.echoSourceId) || modelKey;
          if (!spaces.has(key)) spaces.set(key,[]);
          spaces.get(key).push(hit);
        }
        for (const list of spaces.values()) list.sort(bySimilarity);
        status.spaceCount = spaces.size;
        rawHits = [];
        for (let i=0; rawHits.length < Math.min(vecFetchLimit, mergedHits.length); i++) {
          for (const list of spaces.values()) {
            if (list[i]) rawHits.push(list[i]);
            if (rawHits.length === vecFetchLimit) break;
          }
        }
      }
      resolvedSourceId = coveredSources[0];
      status.available = true;
      status.coveredSources = coveredSources;
      status.skippedEmptySources = skippedEmptySources;
      hopfieldContext = (qVec && modelKey)
        ? {
          qVec,
          modelKey,
          coveredSources: coveredSources.filter((sid) => !fallbackSources.some((f) => f.echoSourceId === sid)),
          dimension: plan.dimension || qVec.length,
        }
        : null;
      relationalContext = {
        qVec: qVec || null,
        dimension: qVec ? qVec.length : (status.dimension || null),
        projectedRefsBySource,
        activeFrame: opts.isotropyFrame || primaryActiveFrame || null,
      };
    } else {
      status.degraded = true;
      status.reason = 'no_vector_provider';
      return { items: [], status };
    }
  } catch (err) {
    if (isEchoReadLocked(err)) throw err;
    status.available = false;
    status.degraded = true;
    status.reason = (err && err.code) || 'vector_search_failed';
    return { items: [], status };
  }

  if (!Array.isArray(rawHits) || rawHits.length === 0) {
    status.count = 0;
    return { items: [], status };
  }

  // 按 wordOrd 批量水合原文、元数据与真实命名空间（BUG-08：绝不硬编码 'log'）
  const sourceNsById = new Map();
  if (tableExists(db, 'echo_index_sources', true)) {
    try {
      for (const s of db.prepare('SELECT echo_source_id, namespace FROM echo_index_sources').all()) {
        sourceNsById.set(String(s.echo_source_id), String(s.namespace || 'log'));
      }
    } catch (err) { if (isEchoReadLocked(err)) throw err; }
  }
  const hasWordsTable = tableExists(db, 'echo_words', true);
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
      } catch (err) { if (isEchoReadLocked(err)) throw err; }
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

    const realNs = (sid && sourceNsById.get(String(sid)))
      || (h.namespace ? String(h.namespace) : null)
      || (h.ptr && String(h.ptr).includes(':') ? String(h.ptr).split(':', 1)[0] : 'log');
    const ptr = h.ptr || (hydrated ? makePtr(realNs, hydrated.session, Number(hydrated.seq)) : null);
    if (!shouldKeepByHygiene(ptr, fullText || windowText, hygieneCtx)) continue;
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
      namespace: realNs,
      wordOrd: ord,
      windowOrd: h.windowOrd !== undefined && h.windowOrd !== null ? Number(h.windowOrd) : null,
      charStart,
      charEnd,
      hitWindowText: safeWindowText,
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
      geometry: h.geometry ?? status.geometry,
      rawScore: h.rawScore ?? score,
      zScore: h.zScore ?? null,
      ...(h.fallbackFromModelKey !== undefined ? { fallbackFromModelKey: h.fallbackFromModelKey } : {}),
      ...(h.projectedVector ? { projectedVector: h.projectedVector } : {}),
      ...(h.vector ? { vector: h.vector } : {}),
      overlap,
    });
  }

  out.sort((a, b) => b.vectorScore - a.vectorScore);
  const cappedOut = out.slice(0, vecLimit);
  status.count = cappedOut.length;
  status.geometry = effectiveCragGeometry(cappedOut);
  return { items: cappedOut, status, hopfieldContext, relationalContext };
}

// ── 路 5（灰度实验）：Modern Hopfield 一步实时多跳通道 + 4 条 CRAG 零污染铁律 ───
function decodeFloat32Blob(blob, expectedDim) {
  if (!blob || !Number.isInteger(expectedDim) || expectedDim <= 0) return null;
  const bytes = blob instanceof Uint8Array
    ? blob
    : (ArrayBuffer.isView(blob) ? new Uint8Array(blob.buffer, blob.byteOffset, blob.byteLength) : null);
  if (!bytes || bytes.byteLength < expectedDim * 4) return null;
  const out = new Float32Array(expectedDim);
  const dv = new DataView(bytes.buffer, bytes.byteOffset, expectedDim * 4);
  for (let i = 0; i < expectedDim; i += 1) {
    const v = dv.getFloat32(i * 4, true);
    if (!Number.isFinite(v)) return null;
    out[i] = v;
  }
  return out;
}

function l2NormalizeCopy(vec) {
  if (!vec || !Number.isFinite(Number(vec.length)) || vec.length <= 0) return null;
  const n = vec.length;
  const out = new Float32Array(n);
  let sq = 0;
  for (let i = 0; i < n; i += 1) {
    const v = Number(vec[i]);
    if (!Number.isFinite(v)) return null;
    out[i] = v;
    sq += v * v;
  }
  if (sq <= 1e-12) return null;
  const inv = 1 / Math.sqrt(sq);
  for (let i = 0; i < n; i += 1) out[i] *= inv;
  return out;
}

function dotProductF32(a, b) {
  const n = Math.min(a.length, b.length);
  let sum = 0;
  for (let i = 0; i < n; i += 1) sum += a[i] * b[i];
  return sum;
}

/**
 * Modern Hopfield 一步查询扩展（纯函数）：
 *   w_s = softmax(beta * cos(q, v_s))
 *   q_hop = norm((1 - lambda) * q + lambda * sum_s(w_s * v_s))
 */
export function computeHopfieldExpandedQuery(queryVector, seedVectors, options = {}) {
  const qUnit = l2NormalizeCopy(queryVector);
  if (!qUnit || !Array.isArray(seedVectors) || seedVectors.length === 0) return null;
  const dim = qUnit.length;
  const beta = Number.isFinite(Number(options.beta)) ? Number(options.beta) : DEFAULT_HOPFIELD_BETA;
  const rawLambda = Number.isFinite(Number(options.lambda)) ? Number(options.lambda) : DEFAULT_HOPFIELD_LAMBDA;
  const lambda = Math.max(0, Math.min(1, rawLambda));

  const normSeeds = [];
  const cosines = [];
  for (const rawSeed of seedVectors) {
    if (!rawSeed || rawSeed.length !== dim) continue;
    const unitSeed = l2NormalizeCopy(rawSeed);
    if (!unitSeed) continue;
    normSeeds.push(unitSeed);
    cosines.push(dotProductF32(qUnit, unitSeed));
  }
  if (normSeeds.length === 0) return null;

  let maxLogit = -Infinity;
  const logits = cosines.map((c) => {
    const lg = beta * c;
    if (lg > maxLogit) maxLogit = lg;
    return lg;
  });
  let sumExp = 0;
  const exps = logits.map((lg) => {
    const e = Math.exp(lg - maxLogit);
    sumExp += e;
    return e;
  });
  const weights = sumExp > 0 ? exps.map((e) => e / sumExp) : exps.map(() => 1 / exps.length);

  const combined = new Float32Array(dim);
  const keepWeight = 1 - lambda;
  for (let i = 0; i < dim; i += 1) {
    combined[i] = keepWeight * qUnit[i];
  }
  for (let s = 0; s < normSeeds.length; s += 1) {
    const w = lambda * weights[s];
    const sv = normSeeds[s];
    for (let i = 0; i < dim; i += 1) {
      combined[i] += w * sv[i];
    }
  }
  const qHop = l2NormalizeCopy(combined);
  if (!qHop) return null;
  return { qUnit, qHop, weights, seedCosines: cosines };
}

function loadExactWindowVectors(metaDb, extVecDb, modelKey, expectedDim, targets) {
  const out = new Map();
  if (!modelKey || !Array.isArray(targets) || targets.length === 0) return out;
  const probeDbs = [];
  if (extVecDb && tableExists(extVecDb, 'echo_word_windows')) probeDbs.push(extVecDb);
  if (metaDb && metaDb !== extVecDb && tableExists(metaDb, 'echo_word_windows')) probeDbs.push(metaDb);
  if (probeDbs.length === 0) return out;

  const stmts = probeDbs.map((pdb) => ({
    exact: pdb.prepare(
      'SELECT vector_dimension, vector_blob FROM echo_word_windows WHERE echo_source_id = ? AND word_ord = ? AND window_ord = ? AND model_key = ?',
    ),
    firstWin: pdb.prepare(
      'SELECT vector_dimension, vector_blob FROM echo_word_windows WHERE echo_source_id = ? AND word_ord = ? AND model_key = ? ORDER BY window_ord ASC LIMIT 1',
    ),
  }));

  for (const t of targets) {
    if (!t || !t.echoSourceId || !Number.isInteger(t.wordOrd) || t.wordOrd < 0) continue;
    const winOrd = Number.isInteger(t.windowOrd) && t.windowOrd >= 0 ? t.windowOrd : null;
    const mapKey = `${t.echoSourceId}\u0000${t.wordOrd}\u0000${winOrd !== null ? winOrd : '*'}`;
    if (out.has(mapKey)) continue;
    for (const st of stmts) {
      let row = null;
      try {
        row = winOrd !== null
          ? st.exact.get(t.echoSourceId, t.wordOrd, winOrd, modelKey)
          : st.firstWin.get(t.echoSourceId, t.wordOrd, modelKey);
      } catch {
        row = null;
      }
      if (!row || !row.vector_blob) continue;
      const rowDim = Number(row.vector_dimension) || expectedDim;
      if (rowDim !== expectedDim) continue;
      const decoded = decodeFloat32Blob(row.vector_blob, expectedDim);
      const unit = decoded ? l2NormalizeCopy(decoded) : null;
      if (unit) {
        out.set(mapKey, unit);
        break;
      }
    }
  }
  return out;
}

async function searchHopfieldTwoHopChannel(db, query, intent, units, vecRes, ftsRes, ledgerRes, opts, viewerCtx, hygieneCtx) {
  const t0 = Date.now();
  const beta = Number.isFinite(Number(opts.hopfieldBeta)) ? Number(opts.hopfieldBeta) : DEFAULT_HOPFIELD_BETA;
  const lambda = Number.isFinite(Number(opts.hopfieldLambda)) ? Number(opts.hopfieldLambda) : DEFAULT_HOPFIELD_LAMBDA;
  const minSeedScore = Number.isFinite(Number(opts.hopfieldMinSeedScore))
    ? Number(opts.hopfieldMinSeedScore)
    : DEFAULT_HOPFIELD_MIN_SEED_SCORE;
  const seedLimit = Math.max(3, Math.min(5, Number.isFinite(Number(opts.hopfieldSeedCount))
    ? Math.trunc(Number(opts.hopfieldSeedCount))
    : DEFAULT_HOPFIELD_SEED_COUNT));
  const scanLimit = Math.max(8, Math.min(32, Number.isFinite(Number(opts.hopfieldScanLimit))
    ? Math.trunc(Number(opts.hopfieldScanLimit))
    : DEFAULT_HOPFIELD_SCAN_LIMIT));
  const maxKeep = Math.max(1, Math.min(12, Number.isFinite(Number(opts.hopfieldMaxKeep))
    ? Math.trunc(Number(opts.hopfieldMaxKeep))
    : DEFAULT_HOPFIELD_MAX_KEEP));

  const status = {
    enabled: false,
    available: false,
    triggered: false,
    degraded: false,
    count: 0,
    seedCount: 0,
    seedTop1Score: null,
    scanned: 0,
    rawKept: 0,
    beta,
    lambda,
    reason: null,
    ms: 0,
  };

  // 0. 灰度开关门控（默认 false）
  if (!isHopfieldEnabled(opts)) {
    status.reason = 'disabled';
    return { items: [], status };
  }
  status.enabled = true;

  // 1. 强符号查询严格禁开 + 仅允许 semantic 或显式多跳关系词触发
  if (intent.intent === 'exact_symbol' || intent.hasExactSymbols) {
    status.reason = 'exact_symbol_blocked';
    return { items: [], status };
  }
  const hasMultiHopCue = MULTIHOP_REL_RE.test(query);
  if (intent.intent !== 'semantic' && !hasMultiHopCue) {
    status.reason = 'intent_not_eligible';
    return { items: [], status };
  }

  // 检查 1-hop 窗口向量上下文可用性
  const hCtx = vecRes && vecRes.hopfieldContext ? vecRes.hopfieldContext : null;
  const vecItems = Array.isArray(vecRes && vecRes.items) ? vecRes.items : [];
  if (
    !vecRes?.status?.available
    || !hCtx
    || !hCtx.qVec
    || !hCtx.modelKey
    || !Array.isArray(hCtx.coveredSources)
    || hCtx.coveredSources.length === 0
    || vecItems.length === 0
  ) {
    status.reason = 'one_hop_vector_unavailable';
    return { items: [], status };
  }

  const seedTop1 = vecItems[0];
  const top1VecScore = Number(seedTop1.rawScore ?? seedTop1.vectorScore);
  status.seedTop1Score = Number.isFinite(top1VecScore) ? Number(top1VecScore.toFixed(6)) : null;

  // 2. 1-hop 尚未高覆盖直接满足门控：top1WeightedLex < 0.45 && top1VecScore < 0.72
  const top1FtsLex = ftsRes?.items?.[0]?.overlap?.weightedLexicalCoverage ?? ftsRes?.items?.[0]?.overlap?.lexicalCoverage ?? 0;
  const top1VecLex = seedTop1?.overlap?.weightedLexicalCoverage ?? seedTop1?.overlap?.lexicalCoverage ?? 0;
  const top1LedgerLex = (ledgerRes?.items?.[0] && !ledgerRes.items[0].superseded)
    ? (ledgerRes.items[0].overlap?.weightedLexicalCoverage ?? ledgerRes.items[0].overlap?.lexicalCoverage ?? 0)
    : 0;
  const top1WeightedLex = Math.max(top1FtsLex, top1VecLex, top1LedgerLex);
  if (!(top1WeightedLex < 0.45 && top1VecScore < 0.72)) {
    status.reason = 'one_hop_sufficient';
    return { items: [], status };
  }

  // 3. 高质量种子硬门槛：seedTop1.vectorScore >= 0.55
  if (!Number.isFinite(top1VecScore) || top1VecScore < minSeedScore) {
    status.reason = 'seed_score_below_threshold';
    return { items: [], status };
  }

  let ownedExtStore = null;
  let extVecDb = null;
  try {
    if (opts.vectorDb) {
      extVecDb = opts.vectorDb;
    } else if (opts.preferMetaOnly !== true) {
      const vecPath = resolveVectorsDbForMetaDb(db);
      if (vecPath) {
        try {
          ownedExtStore = openVectorsStore(vecPath, { readOnly: true, timeoutMs: 0 });
          extVecDb = ownedExtStore.db;
        } catch (err) {
          if (isEchoReadLocked(err)) throw err;
          extVecDb = null;
        }
      }
    }

    // 取 1-hop 去重 word_ord 后的 Top-S (S in [3, 5]) 精确向量
    const seedTargets = [];
    const seenSeedWords = new Set();
    for (const item of vecItems) {
      if (!item || !item.echoSourceId || !Number.isInteger(item.wordOrd) || item.wordOrd < 0) continue;
      const wKey = `${item.echoSourceId}\u0000${item.wordOrd}`;
      if (seenSeedWords.has(wKey)) continue;
      seenSeedWords.add(wKey);
      seedTargets.push({
        echoSourceId: item.echoSourceId,
        wordOrd: item.wordOrd,
        windowOrd: Number.isInteger(item.windowOrd) && item.windowOrd >= 0 ? item.windowOrd : null,
      });
      if (seedTargets.length >= seedLimit) break;
    }

    const dim = Number(hCtx.dimension) || hCtx.qVec.length;
    const seedVecMap = loadExactWindowVectors(db, extVecDb, hCtx.modelKey, dim, seedTargets);
    const seedVectors = [];
    for (const st of seedTargets) {
      const k = `${st.echoSourceId}\u0000${st.wordOrd}\u0000${st.windowOrd !== null ? st.windowOrd : '*'}`;
      const v = seedVecMap.get(k);
      if (v) seedVectors.push(v);
    }
    if (seedVectors.length === 0) {
      status.degraded = true;
      status.reason = 'seed_vectors_missing';
      status.ms = Date.now() - t0;
      return { items: [], status };
    }

    const expanded = computeHopfieldExpandedQuery(hCtx.qVec, seedVectors, { beta, lambda });
    if (!expanded) {
      status.degraded = true;
      status.reason = 'hopfield_expansion_failed';
      status.ms = Date.now() - t0;
      return { items: [], status };
    }

    status.available = true;
    status.triggered = true;
    status.seedCount = seedVectors.length;

    // 复扫 searchWindowVectorsAsync 取 Top-16
    const mergedHopHits = [];
    for (const srcId of hCtx.coveredSources) {
      try {
        const res = await searchWindowVectorsAsync(db, expanded.qHop, {
          modelKey: hCtx.modelKey,
          echoSourceId: srcId,
          limit: scanLimit,
          includeNonDialogue: opts.includeNonDialogue === true || opts.includeInjected === true,
          // Hopfield expands raw seeds and recomputes original-query cosines in raw space.
          useIsotropy: false,
          vectorDb: opts.vectorDb || null,
          preferMetaOnly: opts.preferMetaOnly === true,
          kernelEndpoint: opts.ternaryEndpoint || opts.kernelEndpoint || null,
          disableTernary: opts.disableTernary === true,
        });
        status.scanned += Number(res && res.scanned) || 0;
        const rows = Array.isArray(res && res.results) ? res.results : [];
        for (const hit of rows) {
          mergedHopHits.push({
            ...hit,
            echoSourceId: hit.echoSourceId || srcId,
          });
        }
      } catch (err) {
        if (isEchoReadLocked(err)) throw err;
        // 单源异常不阻断主流程
      }
    }

    mergedHopHits.sort((a, b) => {
      const sa = Number(a.score !== undefined ? a.score : a.similarity) || 0;
      const sb = Number(b.score !== undefined ? b.score : b.similarity) || 0;
      if (sb !== sa) return sb - sa;
      return String(a.ptr || '').localeCompare(String(b.ptr || ''));
    });

    // 剔除 1-hop 已命中 word_ord，同 word 去重后保留最多 Top-8
    const oneHopWordKeys = new Set();
    for (const it of vecItems) {
      if (it && it.echoSourceId && Number.isInteger(it.wordOrd)) {
        oneHopWordKeys.add(`${it.echoSourceId}\u0000${it.wordOrd}`);
      }
    }

    const keptHits = [];
    const seenNewWords = new Set();
    for (const h of mergedHopHits.slice(0, scanLimit)) {
      const sid = h.echoSourceId || hCtx.coveredSources[0] || null;
      const ord = h.wordOrd !== undefined && h.wordOrd !== null ? Number(h.wordOrd) : null;
      if (!sid || !Number.isInteger(ord) || ord < 0) continue;
      const wKey = `${sid}\u0000${ord}`;
      if (oneHopWordKeys.has(wKey) || seenNewWords.has(wKey)) continue;
      seenNewWords.add(wKey);
      keptHits.push({
        ...h,
        echoSourceId: sid,
        wordOrd: ord,
        windowOrd: h.windowOrd !== undefined && h.windowOrd !== null ? Number(h.windowOrd) : null,
      });
      if (keptHits.length >= maxKeep) break;
    }

    status.rawKept = keptHits.length;
    if (keptHits.length === 0) {
      status.reason = 'no_novel_candidates';
      status.ms = Date.now() - t0;
      return { items: [], status };
    }

    // 点查这最多 8 条候选的精确向量，严格用原始查询向量 q 计算 rawQueryCos = dot(q, v_k)
    const candVecMap = loadExactWindowVectors(db, extVecDb, hCtx.modelKey, dim, keptHits);

    // 水合 echo_words 与真实 namespace
    const sourceNsById = new Map();
    if (tableExists(db, 'echo_index_sources')) {
      try {
        for (const s of db.prepare('SELECT echo_source_id, namespace FROM echo_index_sources').all()) {
          sourceNsById.set(String(s.echo_source_id), String(s.namespace || 'log'));
        }
      } catch (err) {
        if (isEchoReadLocked(err)) throw err;
      }
    }
    const wordMetaByKey = new Map();
    if (tableExists(db, 'echo_words')) {
      const audCols = optionalAudienceCols(db, 'echo_words', 'w');
      const bySource = new Map();
      for (const h of keptHits) {
        if (!bySource.has(h.echoSourceId)) bySource.set(h.echoSourceId, new Set());
        bySource.get(h.echoSourceId).add(h.wordOrd);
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
            wordMetaByKey.set(`${sid}\u0000${Number(r.word_ord)}`, r);
          }
        } catch (err) {
        if (isEchoReadLocked(err)) throw err;
      }
      }
    }

    const out = [];
    for (const h of keptHits) {
      const hopScore = Number(h.score !== undefined ? h.score : h.similarity);
      if (!Number.isFinite(hopScore)) continue;
      const winKey = `${h.echoSourceId}\u0000${h.wordOrd}\u0000${Number.isInteger(h.windowOrd) && h.windowOrd >= 0 ? h.windowOrd : '*'}`;
      const candVec = candVecMap.get(winKey);
      // 铁律 2：拿不到精确候选向量就宁可放弃，严禁把 cos(q_hop, v_k) 填入 vectorScore！
      if (!candVec) continue;
      const rawQueryCos = dotProductF32(expanded.qUnit, candVec);
      if (!Number.isFinite(rawQueryCos)) continue;

      const hydrated = wordMetaByKey.get(`${h.echoSourceId}\u0000${h.wordOrd}`) || null;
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
      const realNs = sourceNsById.get(String(h.echoSourceId))
        || (h.namespace ? String(h.namespace) : null)
        || (h.ptr && String(h.ptr).includes(':') ? String(h.ptr).split(':', 1)[0] : 'log');
      const ptr = h.ptr || (hydrated ? makePtr(realNs, hydrated.session, Number(hydrated.seq)) : null);
      if (!shouldKeepByHygiene(ptr, fullText || windowText, hygieneCtx)) continue;

      const overlap = evaluateTextOverlap(safeFullText || safeWindowText, intent, units);
      out.push({
        key: `w:${h.echoSourceId}:${h.wordOrd}`,
        kind: 'echo_word',
        surface: 'hopfield_2hop',
        ptr,
        echoSourceId: h.echoSourceId,
        namespace: realNs,
        wordOrd: h.wordOrd,
        windowOrd: h.windowOrd,
        charStart,
        charEnd,
        hitWindowText: safeWindowText,
        session: hydrated ? hydrated.session : (h.session || null),
        seq: hydrated ? Number(hydrated.seq) : (h.seq !== undefined ? Number(h.seq) : null),
        t: hydrated ? hydrated.t : (h.t || null),
        role: hydrated ? (hydrated.role || null) : (h.role || null),
        text: safeFullText,
        snippet: safeWindowText.length > 280 ? safeWindowText.slice(0, 280) + '…' : safeWindowText,
        authority: 'echo_hopfield_2hop',
        superseded: false,
        supersededBy: null,
        validUntil: null,
        vectorScore: rawQueryCos,
        hopfieldScore: hopScore,
        overlap,
      });
    }

    out.sort((a, b) => {
      if (b.hopfieldScore !== a.hopfieldScore) return b.hopfieldScore - a.hopfieldScore;
      return b.vectorScore - a.vectorScore;
    });

    status.count = out.length;
    status.ms = Date.now() - t0;
    return { items: out, status };
  } catch (err) {
    if (isEchoReadLocked(err)) throw err;
    status.degraded = true;
    status.reason = (err && err.code) || 'hopfield_search_failed';
    status.ms = Date.now() - t0;
    return { items: [], status };
  } finally {
    if (ownedExtStore) {
      try { ownedExtStore.close(); } catch { /* ignore */ }
    }
  }
}

// ── 路 5b：正交残差二跳检索（Blueprint §2.1）+ 同源实体闭合构造 ─────────────────
async function runResidualSecondHopStage(
  db,
  query,
  intent,
  units,
  rankedCandidates,
  vecRes,
  opts,
  viewerCtx,
  hygieneCtx,
  conditionCtx,
) {
  const anchorLimit = Math.max(1, Math.min(8, Number(opts.residualAnchorLimit) || 4));
  const scanLimit = Math.max(8, Math.min(48, Number(opts.residualScanLimit) || 24));
  const maxBridged = Math.max(1, Math.min(16, Number(opts.residualMaxBridged) || 8));
  const minBridgeScore = Number.isFinite(Number(opts.residualMinBridgeScore))
    ? Number(opts.residualMinBridgeScore)
    : 0.10;
  const residualOpts = opts.residualHopOpts && typeof opts.residualHopOpts === 'object' ? opts.residualHopOpts : {};

  const relCtx = vecRes?.relationalContext || null;
  const hCtx = vecRes?.hopfieldContext || null;
  const qVec = relCtx?.qVec || hCtx?.qVec || opts.queryVector || null;
  const dim = qVec && Number.isFinite(Number(qVec.length)) ? Number(qVec.length) : 0;
  const modelKey = hCtx?.modelKey || vecRes?.status?.modelKey || opts.modelKey || null;
  const projRefs = relCtx?.projectedRefsBySource || null;

  let ownedExtStore = null;
  let extVecDb = null;

  const residualScoreByKey = new Map();
  const entityClosureByPair = new Map();
  const bridgeEdges = [];

  try {
    if (opts.vectorDb) {
      extVecDb = opts.vectorDb;
    } else if (opts.preferMetaOnly !== true && modelKey) {
      const vecPath = resolveVectorsDbForMetaDb(db);
      if (vecPath) {
        try {
          ownedExtStore = openVectorsStore(vecPath, { readOnly: true, timeoutMs: 0 });
          extVecDb = ownedExtStore.db;
        } catch (err) {
          if (isEchoReadLocked(err)) throw err;
          extVecDb = null;
        }
      }
    }

    // 1. Collect Top-M first-hop anchors (preferring candidates with non-empty echoSourceId)
    const anchorCandidates = [];
    for (const c of rankedCandidates) {
      if (!c) continue;
      if (anchorCandidates.length >= anchorLimit) break;
      anchorCandidates.push(c);
    }

    // Load exact window vectors for top-48 candidates when not already attached (enables accurate residual scoring & peer redundancy)
    const poolLookupTargets = [];
    for (const c of rankedCandidates.slice(0, 48)) {
      if (c && c.echoSourceId && Number.isInteger(c.wordOrd) && c.wordOrd >= 0) {
        poolLookupTargets.push({
          echoSourceId: c.echoSourceId,
          wordOrd: c.wordOrd,
          windowOrd: Number.isInteger(c.windowOrd) && c.windowOrd >= 0 ? c.windowOrd : null,
        });
      }
    }
    const anchorVecMap = (modelKey && dim > 0 && poolLookupTargets.length > 0)
      ? loadExactWindowVectors(db, extVecDb, modelKey, dim, poolLookupTargets)
      : new Map();
    const candidateVectorsByKey = new Map();
    for (const c of rankedCandidates.slice(0, 48)) {
      if (!c) continue;
      const scope = String(c.echoSourceId || '').trim();
      const k = String(c.key || c.ptr || '');
      if (!k || dim <= 0) continue;
      let vec = (c.vector && c.vector.length === dim)
        ? c.vector
        : ((c.projectedVector && c.projectedVector.length === dim) ? c.projectedVector : null);
      if (!vec && scope && Number.isInteger(c.wordOrd)) {
        const wKey = `${scope}\u0000${c.wordOrd}\u0000${Number.isInteger(c.windowOrd) && c.windowOrd >= 0 ? c.windowOrd : '*'}`;
        vec = anchorVecMap.get(wKey) || null;
      }
      if (vec) candidateVectorsByKey.set(k, vec);
    }

    const anchorVectors = [];
    const anchorRecords = [];
    const anchorScopes = new Set();
    for (let i = 0; i < anchorCandidates.length; i += 1) {
      const a = anchorCandidates[i];
      const scope = String(a.echoSourceId || '').trim();
      if (scope) anchorScopes.add(scope);

      let vec = null;
      if (dim > 0) {
        if (a.vector && a.vector.length === dim) vec = a.vector;
        else if (a.projectedVector && a.projectedVector.length === dim) vec = a.projectedVector;
        else if (scope && Number.isInteger(a.wordOrd)) {
          const wKey = `${scope}\u0000${a.wordOrd}\u0000${Number.isInteger(a.windowOrd) && a.windowOrd >= 0 ? a.windowOrd : '*'}`;
          vec = anchorVecMap.get(wKey) || null;
          if (!vec && projRefs && Number.isInteger(a.windowOrd)) {
            const ref = projRefs.get(scope);
            if (ref && typeof ref.lookup === 'function') {
              try {
                const looked = ref.lookup(a.wordOrd, a.windowOrd);
                if (looked && looked.length === dim) vec = looked;
              } catch { /* ignore */ }
            }
          }
        }
      }
      if (vec) anchorVectors.push(vec);
      anchorRecords.push({
        id: String(a.key || a.ptr || `anchor-${i}`),
        key: String(a.key || a.ptr || `anchor-${i}`),
        ptr: a.ptr || null,
        echoSourceId: scope || null,
        text: String(a.text || a.snippet || ''),
        vector: vec,
      });
    }

    // 2. Compute orthogonal residual query via Modified Gram-Schmidt
    const residualState = computeOrthogonalResidualQuery(qVec, anchorVectors, residualOpts);

    // 3. Gather novel same-source candidates using residual vector (or FTS fallback when degenerate)
    const existingWordKeys = new Set();
    const existingKeys = new Set();
    const existingPtrs = new Set();
    for (const c of rankedCandidates) {
      if (c?.key) existingKeys.add(String(c.key));
      if (c?.ptr) existingPtrs.add(String(c.ptr));
      if (c?.echoSourceId && Number.isInteger(c.wordOrd)) {
        existingWordKeys.add(`${String(c.echoSourceId).trim()}\u0000${c.wordOrd}`);
      }
    }

    const novelRawHits = [];
    let scannedCount = 0;
    const seenNovelWords = new Set();

    // Path A: non-degenerate orthogonal residual vector scan strictly within same non-empty anchor sources
    if (!residualState.degenerate && residualState.residualVec && modelKey && anchorScopes.size > 0) {
      const residualQueryF32 = Float32Array.from(residualState.residualVec);
      for (const srcId of anchorScopes) {
        try {
          const res = await searchWindowVectorsAsync(db, residualQueryF32, {
            modelKey,
            echoSourceId: srcId,
            limit: scanLimit,
            includeNonDialogue: opts.includeNonDialogue === true || opts.includeInjected === true,
            useIsotropy: false,
            vectorDb: opts.vectorDb || null,
            preferMetaOnly: opts.preferMetaOnly === true,
            kernelEndpoint: opts.ternaryEndpoint || opts.kernelEndpoint || null,
            disableTernary: opts.disableTernary === true,
          });
          scannedCount += Number(res?.scanned) || 0;
          const rows = Array.isArray(res?.results) ? res.results : [];
          for (const hit of rows) {
            const sid = String(hit.echoSourceId || srcId).trim();
            const ord = hit.wordOrd !== undefined && hit.wordOrd !== null ? Number(hit.wordOrd) : null;
            if (!sid || !anchorScopes.has(sid) || !Number.isInteger(ord) || ord < 0) continue;
            const wk = `${sid}\u0000${ord}`;
            if (existingWordKeys.has(wk) || seenNovelWords.has(wk)) continue;
            seenNovelWords.add(wk);
            novelRawHits.push({
              echoSourceId: sid,
              wordOrd: ord,
              windowOrd: hit.windowOrd !== undefined && hit.windowOrd !== null ? Number(hit.windowOrd) : null,
              charStart: hit.charStart !== undefined && hit.charStart !== null ? Number(hit.charStart) : null,
              charEnd: hit.charEnd !== undefined && hit.charEnd !== null ? Number(hit.charEnd) : null,
              ptr: hit.ptr || null,
              namespace: hit.namespace || null,
              session: hit.session || null,
              seq: hit.seq,
              t: hit.t || null,
              role: hit.role || null,
              text: hit.text || hit.snippet || '',
            });
          }
        } catch (err) {
          if (isEchoReadLocked(err)) throw err;
        }
      }
    }

    // Path B: degenerate fallback or lexical bridge supplement strictly within same non-empty anchor sources
    if ((residualState.degenerate || novelRawHits.length === 0) && anchorScopes.size > 0 && tableExists(db, 'echo_words_fts', true)) {
      const anchorTexts = anchorRecords.map((a) => a.text);
      const uncoveredTerms = extractUncoveredQueryTerms(query, anchorTexts);
      const bridgeQueryTokens = new Set(uncoveredTerms);
      for (const a of anchorRecords) {
        for (const s of extractExactSymbolsFromText(a.text)) bridgeQueryTokens.add(s);
        for (const r of extractRareTermsFromText(a.text)) {
          if (bridgeQueryTokens.size < 16) bridgeQueryTokens.add(r);
        }
      }
      const clauses = [];
      for (const tok of bridgeQueryTokens) {
        if (clauses.length >= 12) break;
        const built = buildSearchText(tok);
        if (built.tokens.length === 1) {
          clauses.push(quoteFtsToken(built.tokens[0].t));
        } else if (built.tokens.length >= 2 && built.tokens.length <= 4) {
          clauses.push('(' + built.tokens.map((x) => quoteFtsToken(x.t)).join(' AND ') + ')');
        }
      }
      if (clauses.length > 0) {
        const ftsExpr = clauses.join(' OR ');
        for (const srcId of anchorScopes) {
          try {
            const ftsRows = db.prepare(
              'SELECT echo_source_id, word_ord, session, seq, raw_text FROM echo_words_fts '
              + 'WHERE echo_words_fts MATCH ? AND echo_source_id = ? LIMIT ?',
            ).all(ftsExpr, srcId, scanLimit);
            scannedCount += ftsRows.length;
            for (const row of ftsRows) {
              const sid = String(row.echo_source_id || srcId).trim();
              const ord = Number(row.word_ord);
              if (!sid || !anchorScopes.has(sid) || !Number.isInteger(ord) || ord < 0) continue;
              const wk = `${sid}\u0000${ord}`;
              if (existingWordKeys.has(wk) || seenNovelWords.has(wk)) continue;
              seenNovelWords.add(wk);
              novelRawHits.push({
                echoSourceId: sid,
                wordOrd: ord,
                windowOrd: null,
                charStart: null,
                charEnd: null,
                ptr: null,
                namespace: null,
                session: row.session || null,
                seq: row.seq,
                t: null,
                role: null,
                text: String(row.raw_text || ''),
              });
            }
          } catch (err) {
            if (isEchoReadLocked(err)) throw err;
          }
        }
      }
    }

    // Hydrate novel same-source candidates and load their exact vectors
    const novelCandVecMap = (modelKey && dim > 0 && novelRawHits.length > 0)
      ? loadExactWindowVectors(db, extVecDb, modelKey, dim, novelRawHits)
      : new Map();
    const sourceNsById = new Map();
    if (novelRawHits.length > 0 && tableExists(db, 'echo_index_sources', true)) {
      try {
        for (const s of db.prepare('SELECT echo_source_id, namespace FROM echo_index_sources').all()) {
          sourceNsById.set(String(s.echo_source_id), String(s.namespace || 'log'));
        }
      } catch (err) {
        if (isEchoReadLocked(err)) throw err;
      }
    }
    const wordMetaByKey = new Map();
    if (novelRawHits.length > 0 && tableExists(db, 'echo_words', true)) {
      const audCols = optionalAudienceCols(db, 'echo_words', 'w');
      const bySource = new Map();
      for (const h of novelRawHits) {
        if (!bySource.has(h.echoSourceId)) bySource.set(h.echoSourceId, new Set());
        bySource.get(h.echoSourceId).add(h.wordOrd);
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
            wordMetaByKey.set(`${sid}\u0000${Number(r.word_ord)}`, r);
          }
        } catch (err) {
          if (isEchoReadLocked(err)) throw err;
        }
      }
    }

    const qUnit = qVec ? l2NormalizeCopy(qVec) : null;
    const hydratedNovel = [];
    for (const h of novelRawHits) {
      const hydrated = wordMetaByKey.get(`${h.echoSourceId}\u0000${h.wordOrd}`) || null;
      if (hydrated && viewerCtx.hasExplicitViewer && !allowed(inferAudienceFromStorageRow(hydrated), viewerCtx.viewer)) {
        continue;
      }
      const fullText = hydrated ? String(hydrated.text || '') : String(h.text || '');
      let windowText = fullText;
      if (
        fullText
        && h.charStart !== null
        && h.charEnd !== null
        && h.charStart >= 0
        && h.charEnd > h.charStart
        && h.charEnd <= fullText.length
      ) {
        windowText = fullText.slice(h.charStart, h.charEnd);
      }
      const safeFullText = viewerCtx.nonOwner ? redactForViewer(fullText, viewerCtx.viewer) : fullText;
      const safeWindowText = viewerCtx.nonOwner ? redactForViewer(windowText, viewerCtx.viewer) : windowText;
      const realNs = sourceNsById.get(String(h.echoSourceId))
        || (h.namespace ? String(h.namespace) : null)
        || (h.ptr && String(h.ptr).includes(':') ? String(h.ptr).split(':', 1)[0] : 'log');
      const ptr = h.ptr || (hydrated ? makePtr(realNs, hydrated.session, Number(hydrated.seq)) : null);
      if (ptr && existingPtrs.has(ptr)) continue;
      if (!shouldKeepByHygiene(ptr, fullText || windowText, hygieneCtx)) continue;
      if (checkNegativeConditionForCandidate(ptr || '', null, fullText || windowText, query, conditionCtx)) continue;
      if (opts.bitemporalCut && hydrated && typeof echoTemporal.visibleAt === 'function' && !echoTemporal.visibleAt(hydrated, opts.bitemporalCut)) {
        continue;
      }

      const winKey = `${h.echoSourceId}\u0000${h.wordOrd}\u0000${Number.isInteger(h.windowOrd) && h.windowOrd >= 0 ? h.windowOrd : '*'}`;
      const candVec = novelCandVecMap.get(winKey) || null;
      const rawQueryCos = (qUnit && candVec && qUnit.length === candVec.length)
        ? dotProductF32(qUnit, candVec)
        : null;
      const key = `w:${h.echoSourceId}:${h.wordOrd}`;
      if (existingKeys.has(key)) continue;

      hydratedNovel.push({
        key,
        kind: 'echo_word',
        surface: 'residual_2hop',
        ptr,
        echoSourceId: h.echoSourceId,
        namespace: realNs,
        wordOrd: h.wordOrd,
        windowOrd: h.windowOrd,
        charStart: h.charStart,
        charEnd: h.charEnd,
        hitWindowText: safeWindowText,
        session: hydrated ? hydrated.session : (h.session || null),
        seq: hydrated ? Number(hydrated.seq) : (h.seq !== undefined ? Number(h.seq) : null),
        t: hydrated ? hydrated.t : (h.t || null),
        role: hydrated ? (hydrated.role || null) : (h.role || null),
        text: safeFullText,
        snippet: safeWindowText.length > 280 ? safeWindowText.slice(0, 280) + '…' : safeWindowText,
        authority: 'echo_residual_2hop',
        superseded: false,
        supersededBy: null,
        validUntil: null,
        vectorScore: Number.isFinite(rawQueryCos) ? Number(rawQueryCos.toFixed(6)) : null,
        rawScore: Number.isFinite(rawQueryCos) ? Number(rawQueryCos.toFixed(6)) : null,
        rerankScore: null,
        overlap: evaluateTextOverlap(safeFullText || safeWindowText, intent, units),
        channels: ['residual_second_hop'],
        ranks: { fts: null, vector: null, ledger: null, bridge: null, hopfield: null },
        retrievalRole: 'residual_bridge',
        ...(candVec ? { vector: candVec } : {}),
        _isNovelResidual: true,
      });
    }

    // 4. Score both existing pool and hydrated novel candidates via pure scoreResidualSecondHop
    const existingPoolForScore = rankedCandidates.slice(0, 48).map((c, idx) => {
      const scope = String(c.echoSourceId || '').trim();
      let vec = c.vector || c.projectedVector || null;
      if (!vec && dim > 0 && scope && Number.isInteger(c.wordOrd)) {
        const wKey = `${scope}\u0000${c.wordOrd}\u0000${Number.isInteger(c.windowOrd) && c.windowOrd >= 0 ? c.windowOrd : '*'}`;
        vec = anchorVecMap.get(wKey) || null;
      }
      return {
        id: String(c.key || c.ptr || `cand-${idx}`),
        key: String(c.key || c.ptr || `cand-${idx}`),
        ptr: c.ptr || null,
        echoSourceId: scope || null,
        text: String(c.text || c.snippet || ''),
        vector: vec,
        _isNovelResidual: false,
      };
    });

    const combinedPool = [
      ...existingPoolForScore,
      ...hydratedNovel.map((c) => ({
        id: c.key,
        key: c.key,
        ptr: c.ptr,
        echoSourceId: c.echoSourceId,
        text: c.text,
        vector: c.vector || null,
        _isNovelResidual: true,
      })),
    ];

    const scoreOut = scoreResidualSecondHop(combinedPool, residualState, anchorRecords, {
      queryText: query,
      requireSameNonEmptyScope: true,
      ...residualOpts,
    });

    for (const rec of scoreOut.items) {
      residualScoreByKey.set(rec.id, rec);
    }

    const maxExistingScore = rankedCandidates.reduce((m, c) => Math.max(m, Number(c?.score) || 0), 0);
    const baseBridgeScale = maxExistingScore > 0 ? maxExistingScore : (1 / (RRF_K + 1));

    const scoredNovel = [];
    for (const cand of hydratedNovel) {
      const rec = residualScoreByKey.get(cand.key);
      if (!rec || !rec.sameScope || !(rec.score > minBridgeScore)) continue;
      const normS2 = Math.max(0.05, Math.min(0.95, rec.score));
      const bridgeScore = Number((baseBridgeScale * (0.45 + 0.45 * normS2)).toFixed(6));
      scoredNovel.push({
        ...cand,
        rrfScore: bridgeScore,
        score: bridgeScore,
        evidenceScore: bridgeScore,
        rankScore: bridgeScore,
        residualSecondHopScore: Number(rec.score.toFixed(6)),
        residualCosine: Number(rec.residualCosine.toFixed(6)),
        residualERare: Number(rec.eRare.toFixed(6)),
        residualSExact: Number(rec.sExact.toFixed(6)),
        _residualSort: rec.score,
      });
    }
    scoredNovel.sort((a, b) => (b._residualSort - a._residualSort) || String(a.key).localeCompare(String(b.key)));
    const bridgedItems = scoredNovel.slice(0, maxBridged).map(({ _residualSort, _isNovelResidual, ...rest }) => rest);
    for (const bi of bridgedItems) {
      if (bi.vector && bi.key) candidateVectorsByKey.set(String(bi.key), bi.vector);
    }

    // 5. Compute same-source entity closure for queryConditioning and anchor -> residual bridge edges
    const anchorMeta = anchorRecords.map((a) => ({
      key: a.key,
      ptr: a.ptr,
      scope: String(a.echoSourceId || '').trim().toLowerCase(),
      rare: extractRareTermsFromText(a.text),
      exact: extractExactSymbolsFromText(a.text),
    }));

    const computePairClosure = (metaA, metaB) => {
      if (!metaA.scope || !metaB.scope || metaA.scope !== metaB.scope) return 0;
      let sharedRare = 0;
      const minRare = Math.min(metaA.rare.size, metaB.rare.size);
      if (minRare > 0) {
        for (const t of metaA.rare) if (metaB.rare.has(t)) sharedRare += 1;
      }
      let sharedExact = 0;
      const minExact = Math.min(metaA.exact.size, metaB.exact.size);
      if (minExact > 0) {
        for (const s of metaA.exact) if (metaB.exact.has(s)) sharedExact += 1;
      }
      const rareRatio = minRare > 0 ? sharedRare / minRare : 0;
      const exactRatio = minExact > 0 ? sharedExact / minExact : 0;
      return Math.max(0, Math.min(1, 0.6 * rareRatio + 0.4 * exactRatio));
    };

    const anchorKeySet = new Set(anchorMeta.map((a) => a.key));
    const existingTailTargets = rankedCandidates
      .slice(anchorLimit, 48)
      .filter((c) => {
        const k = String(c?.key || c?.ptr || '');
        if (!k || anchorKeySet.has(k)) return false;
        const rec = residualScoreByKey.get(k);
        return Boolean(rec && rec.sameScope && rec.score > minBridgeScore);
      })
      .map((b) => ({
        key: String(b.key || b.ptr || ''),
        ptr: b.ptr || null,
        scope: String(b.echoSourceId || '').trim().toLowerCase(),
        rare: extractRareTermsFromText(b.text || b.snippet || ''),
        exact: extractExactSymbolsFromText(b.text || b.snippet || ''),
      }));

    const allClosureNodes = [
      ...anchorMeta,
      ...bridgedItems.map((b) => ({
        key: String(b.key || b.ptr || ''),
        ptr: b.ptr || null,
        scope: String(b.echoSourceId || '').trim().toLowerCase(),
        rare: extractRareTermsFromText(b.text || b.snippet || ''),
        exact: extractExactSymbolsFromText(b.text || b.snippet || ''),
      })),
      ...existingTailTargets,
    ];

    for (let i = 0; i < anchorMeta.length; i += 1) {
      const a = anchorMeta[i];
      if (!a.scope) continue;
      for (let j = anchorMeta.length; j < allClosureNodes.length; j += 1) {
        const b = allClosureNodes[j];
        if (!b.scope || a.scope !== b.scope || a.key === b.key) continue;
        const closure = computePairClosure(a, b);
        const resRec = residualScoreByKey.get(b.key);
        const s2 = resRec ? resRec.score : 0;
        if (closure > 0 || s2 > minBridgeScore) {
          entityClosureByPair.set(`${a.key}\u0000${b.key}`, closure);
          bridgeEdges.push({
            fromKey: a.key,
            fromPtr: a.ptr,
            toKey: b.key,
            toPtr: b.ptr,
            directed: true,
            echoSourceId: b.scope,
            weight: Number(Math.max(0.55, Math.min(0.95, 0.55 + 0.40 * Math.max(closure, Math.max(0, s2)))).toFixed(6)),
            entityClosure: closure,
            relationMatch: Math.max(0, Math.min(1, s2)),
          });
        }
      }
    }

    return {
      bridgedItems,
      residualScoreByKey,
      entityClosureByPair,
      bridgeEdges,
      candidateVectorsByKey,
      diagnostics: {
        enabled: true,
        basisRank: residualState.basisRank,
        residualNorm: Number(residualState.residualNorm.toFixed(6)),
        coveredEnergyRatio: Number(residualState.coveredEnergyRatio.toFixed(6)),
        degenerate: Boolean(residualState.degenerate),
        fallbackMode: residualState.fallbackMode ?? null,
        anchorCount: anchorRecords.length,
        anchorVectorCount: anchorVectors.length,
        scannedCount,
        bridgedCount: bridgedItems.length,
        blockedCrossScopeCount: scoreOut.blockedCrossScopeCount,
        sameScopeScoredCount: scoreOut.sameScopeScoredCount,
      },
    };
  } catch (err) {
    if (isEchoReadLocked(err)) throw err;
    return {
      bridgedItems: [],
      residualScoreByKey,
      entityClosureByPair,
      bridgeEdges,
      candidateVectorsByKey: new Map(),
      diagnostics: {
        enabled: true,
        basisRank: 0,
        residualNorm: 0,
        coveredEnergyRatio: 0,
        degenerate: true,
        fallbackMode: 'error_fallback',
        anchorCount: 0,
        anchorVectorCount: 0,
        scannedCount: 0,
        bridgedCount: 0,
        blockedCrossScopeCount: 0,
        sameScopeScoredCount: 0,
        error: String(err?.code || err?.message || 'residual_hop_failed'),
      },
    };
  } finally {
    if (ownedExtStore) {
      try { ownedExtStore.close(); } catch { /* ignore */ }
    }
  }
}

// ── 路 3：《墨》结构化账本检索 + 双时态废止链压制 + 条件级负路由 ──────────────
function searchLedgerChannel(db, query, intent, units, opts, viewerCtx, hygieneCtx, conditionCtx) {
  const status = { available: false, degraded: false, count: 0, supersededCount: 0, reason: null };
  if (!tableExists(db, 'mo_ledger')) {
    status.reason = 'mo_ledger_missing';
    return { items: [], status, supersededMap: new Map() };
  }

  status.available = true;
  const supersededMap = getSupersededMap(db);
  const hasVis = tableExists(db, 'mo_ledger_visibility');
  let hasMutCol = false;
  try {
    hasMutCol = db.prepare('PRAGMA table_info(mo_ledger)').all().some((c) => String(c.name) === 'mutability');
  } catch { /* ignore */ }
  const mutSelect = hasMutCol ? ', m.mutability' : '';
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
    ? `SELECT m.row_id, m.t, m.type, m.text, m.by, m.ref, m.feel, m.by_user${mutSelect}, v.audience, v.scene FROM mo_ledger m LEFT JOIN mo_ledger_visibility v ON v.row_id = m.row_id`
      + (where.length ? ' WHERE ' + where.join(' AND ') : '')
      + ' ORDER BY m.row_id DESC'
    : `SELECT m.row_id, m.t, m.type, m.text, m.by, m.ref, m.feel, m.by_user${mutSelect} FROM mo_ledger m`
      + (where.length ? ' WHERE ' + where.join(' AND ') : '')
      + ' ORDER BY m.row_id DESC';

  const select = db.prepare(sql);
  // Only replacement chains need random access. Keep the common path
  // sequential and do not allocate a second full per-row lookup table.
  const needsReplacement = supersededMap.size > 0;
  const rows = !needsReplacement && typeof select.iterate === 'function'
    ? select.iterate(...params) : select.all(...params);
  const rowById = new Map();
  if (needsReplacement) for (const r of rows) rowById.set(Number(r.row_id), r);

  const matchedById = new Map();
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
    const effectiveScore = rawScore * typeBonus * negBonus * (isSup ? opts.supersededPenalty : 1.0);

    const promotedFromText = promotedFrom && rowById.has(Number(promotedFrom))
      ? String(rowById.get(Number(promotedFrom)).text || '')
      : '';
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
      mutability: isAppendOnlyLedgerRow(row) ? 'append_only' : (row.mutability || 'mutable'),
      superseded: isSup,
      supersededBy: supRec ? resolveSupersedeTarget(supersededMap, rowId) : null,
      validUntil: supRec ? supRec.validUntil : null,
      supersedeReason: supRec ? supRec.reason : null,
      ...(isAppendOnlyLedgerRow(row) && supersededMap.has(rowId) ? { appendOnlySupersedeBlocked: true } : {}),
      promotedFromSupersede: promotedFrom,
      promotedFromText,
      overlap,
      ledgerScore: effectiveScore,
      rawLedgerScore: rawScore,
    };
  };

  const activeMoRefs = new Set();
  for (const row of rows) {
    // Preserve all live shared anchors in the same order as the SELECT,
    // including ones that do not match the current request.
    if (row.ref && (!supersededMap.has(Number(row.row_id)) || isAppendOnlyLedgerRow(row))) {
      const norm = normalizeAnchorPtr(row.ref);
      if (norm) activeMoRefs.add(norm);
    }
    if (viewerCtx.hasExplicitViewer) {
      const policy = {
        audience: row.audience || 'self',
        scene: row.scene || 'direct',
      };
      if (!allowed(policy, viewerCtx.viewer)) continue;
    }

    const rowId = Number(row.row_id);
    const moPtr = '墨:' + rowId;
    if (hygieneCtx && !hygieneCtx.includeQuarantined && hygieneCtx.quarantinedSet && hygieneCtx.quarantinedSet.has(moPtr)) {
      hygieneCtx.filtered.quarantined += 1;
      hygieneCtx.filtered.total += 1;
      continue;
    }
    if (checkNegativeConditionForCandidate(moPtr, rowId, String(row.text || ''), query, conditionCtx)) {
      continue;
    }
    const rawSupRec = supersededMap.get(rowId) || null;
    // P0-2 / A1 invariant #4: append_only ledger entries (e.g. diary/experience/feeling) are physically immune to supersede.
    const supRec = isAppendOnlyLedgerRow(row) ? null : rawSupRec;
    if (supRec && opts.excludeSuperseded === true) {
      // 即使排除旧条，仍探测它是否命中以便把它的新替代条目拉上来
      const probeText = String(row.text || '') + (row.feel ? ' ' + String(row.feel) : '');
      const probeOverlap = overlapForRetrieval(probeText,intent,units,retirementAdmits);
      if (probeOverlap) {
        const finalTargetId = resolveSupersedeTarget(supersededMap, rowId);
        if (finalTargetId && rowById.has(finalTargetId) && !matchedById.has(finalTargetId)) {
          const targetRow = rowById.get(finalTargetId);
          if (checkNegativeConditionForCandidate('墨:' + finalTargetId, finalTargetId, String(targetRow.text || ''), query, conditionCtx)) {
            continue;
          }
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
    const overlap = overlapForRetrieval(combinedText,intent,units,ledgerAdmits);
    if (!overlap) continue;

    const rawScore = (overlap.exactSymbolCoverage * 4.0) + (overlap.lexicalCoverage * 2.2);
    matchedById.set(rowId, makeLedgerItem(row, overlap, rawScore, supRec, null));

    // 若命中了已废止的旧《墨》，自动将其最终生效替代条目拉进候选并确保新结论分高于旧结论
    if (supRec) {
      status.supersededCount += 1;
      const finalTargetId = resolveSupersedeTarget(supersededMap, rowId);
      if (finalTargetId && rowById.has(finalTargetId)) {
        const targetRow = rowById.get(finalTargetId);
        if (
          !checkNegativeConditionForCandidate('墨:' + finalTargetId, finalTargetId, String(targetRow.text || ''), query, conditionCtx)
          && (!viewerCtx.hasExplicitViewer || allowed({ audience: targetRow.audience || 'self', scene: targetRow.scene || 'direct' }, viewerCtx.viewer))
        ) {
          const tText = String(targetRow.text || '') + (targetRow.feel ? ' ' + String(targetRow.feel) : '');
          const tOverlap = evaluateTextOverlap(tText, intent, units);
          const existing = matchedById.get(finalTargetId);
          const boostedRaw = Math.max(
            existing ? existing.rawLedgerScore : 0,
            (tOverlap.exactSymbolCoverage * 4.0) + (tOverlap.lexicalCoverage * 2.2),
            rawScore * 1.05,
          );
          matchedById.set(finalTargetId, makeLedgerItem(targetRow, tOverlap, boostedRaw, null, (existing && existing.promotedFromSupersede) || rowId));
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

  // 供跨表级联废止传播使用：返回每一条废止关系的旧/新《墨》行文本、锚点 ref 与时间边界（跳过 append_only）
  const supersedeChains = [];
  for (const [oldId, supRec] of supersededMap.entries()) {
    const oldRow = rowById.get(oldId);
    if (!oldRow || isAppendOnlyLedgerRow(oldRow)) continue;
    const finalNewId = resolveSupersedeTarget(supersededMap, oldId);
    const newRow = finalNewId ? rowById.get(finalNewId) : null;
    if (oldRow && newRow) {
      supersedeChains.push({
        oldId,
        newId: finalNewId,
        oldRef: normalizeAnchorPtr(oldRow.ref),
        oldText: String(oldRow.text || ''),
        newText: String(newRow.text || ''),
        validUntil: supRec.validUntil || null,
        oldRow,
        newRow,
      });
    }
  }

  const cap = Math.max(20, Math.min(80, Number(opts.ledgerCandidateLimit) || (opts.limit * 4)));
  status.count = out.length;
  return { items: out.slice(0, cap), status, supersededMap, supersedeChains, activeMoRefs, rowById, makeLedgerItem };
}

const APPEND_ONLY_LEDGER_TYPES = new Set(['diary', 'experience', 'feeling']);

function isAppendOnlyLedgerRow(row) {
  if (!row || typeof row !== 'object') return false;
  if (row.mutability === 'append_only') return true;
  const tp = String(row.type ?? row.ledgerType ?? '').trim().toLowerCase();
  return APPEND_ONLY_LEDGER_TYPES.has(tp);
}

function loadAppendOnlyMoIds(db) {
  const out = new Set();
  if (!db || !tableExists(db, 'mo_ledger', true)) return out;
  try {
    const cols = db.prepare('PRAGMA table_info(mo_ledger)').all();
    const hasMut = cols.some((c) => String(c.name) === 'mutability');
    const sql = hasMut
      ? "SELECT row_id FROM mo_ledger WHERE mutability = 'append_only' OR LOWER(COALESCE(type,'')) IN ('diary','experience','feeling')"
      : "SELECT row_id FROM mo_ledger WHERE LOWER(COALESCE(type,'')) IN ('diary','experience','feeling')";
    for (const r of db.prepare(sql).all()) {
      const rid = Number(r.row_id);
      if (Number.isInteger(rid) && rid > 0) out.add(rid);
    }
  } catch (err) {
    if (isEchoReadLocked(err)) throw err;
  }
  return out;
}

/**
 * P0-1 / A1 invariant #1: Check in SQLite whether an unqualified (namespace, session, seq) pointer
 * collides across >1 distinct `echo_source_id` in the database (even when the current query filters
 * to a single `echoSourceId`).
 */
function isPointerAmbiguousInDb(db, rawOrNormPtr, cache = null) {
  if (!db || !rawOrNormPtr) return false;
  const parsed = parseExactScopedPtr(rawOrNormPtr);
  if (!parsed || parsed.kind !== 'word') return false;
  const key = `${parsed.namespace}:${parsed.session}#${parsed.seq}`;
  if (cache && cache.has(key)) return cache.get(key);

  let ambiguous = false;
  try {
    if (tableExists(db, 'echo_words', true)) {
      if (tableExists(db, 'echo_index_sources', true)) {
        const row = db.prepare(
          'SELECT COUNT(DISTINCT w.echo_source_id) AS n' +
          ' FROM echo_words w JOIN echo_index_sources s ON s.echo_source_id = w.echo_source_id' +
          ' WHERE LOWER(s.namespace) = ? AND LOWER(w.session) = ? AND w.seq = ?'
        ).get(parsed.namespace, parsed.session, parsed.seq);
        if (row && Number(row.n) > 1) ambiguous = true;
      } else {
        const row = db.prepare(
          'SELECT COUNT(DISTINCT echo_source_id) AS n FROM echo_words WHERE LOWER(session) = ? AND seq = ?'
        ).get(parsed.session, parsed.seq);
        if (row && Number(row.n) > 1) ambiguous = true;
      }
    }
  } catch (err) {
    if (isEchoReadLocked(err)) throw err;
  }
  if (cache) cache.set(key, ambiguous);
  return ambiguous;
}

function normalizeAnchorPtr(rawPtr) {
  // Preserve namespace (v4log: vs log:) per A1 invariant #1 to prevent cross-namespace collisions.
  return normalizeExactPtr(rawPtr);
}

// ── 跨表级联废止传播（v3.2.0 重构：前置 query 相关性 + oldRow.ref 精确锚点优先 + 严收词面兜底 + 防多主题株连）─
function extractDistinctiveTokens(text) {
  const s = String(text || '');
  const tokens = new Set();
  for (const m of s.matchAll(/[A-Za-z0-9_./:-]{2,}/g)) {
    const low = String(m[0]).toLowerCase();
    if (!EN_STOP_WORDS.has(low)) tokens.add(low);
  }
  const built = buildSearchText(s);
  for (const tk of built.tokens) {
    if (tk.t && tk.t.length >= 2 && !GENERIC_ZH_BIGRAMS.has(tk.t)) {
      tokens.add(tk.t);
    }
  }
  return tokens;
}

// 去掉新《墨》中“替代原 XXX / 废止原 XXX”之后的旧值尾部，避免旧值错误混入 shared 导致 oldOnly 为空
function stripReplacedOldTail(text) {
  return String(text || '').replace(/(?:替代原|取代原|废弃原|废止原|不再使用|淘汰原)[^，。；;\n]*/g, ' ');
}

function applyCascadingSupersede(ftsItems, vectorItems, ledgerItems, supersedeChains, intent, units, makeLedgerItem, activeMoRefs = new Set(), hopfieldItems = [], db = null) {
  if (!Array.isArray(supersedeChains) || supersedeChains.length === 0) {
    return { cascadedWords: 0, lexicalDiagnostics: 0, skippedAmbiguousCrossSource: 0, promotedLedgers: 0 };
  }

  // 1. 前置当前 query 相关性过滤：与当前问句无关的废止链绝不跨表扫描或插队
  const relevantChains = [];
  for (const ch of supersedeChains) {
    const oldOv = evaluateTextOverlap(ch.oldText, intent, units);
    const newOv = evaluateTextOverlap(ch.newText, intent, units);
    const maxSym = Math.max(oldOv.exactSymbolCoverage, newOv.exactSymbolCoverage);
    const maxLex = Math.max(oldOv.weightedLexicalCoverage, newOv.weightedLexicalCoverage);
    if (maxSym <= 0 && maxLex < 0.16) continue;
    relevantChains.push({ ...ch, oldOv, newOv });
  }
  if (relevantChains.length === 0) return { cascadedWords: 0, promotedLedgers: 0 };

  // 2. 预计算每条相关废止链的 oldOnly / newOnly / shared 特征
  const sigs = relevantChains.map((ch) => {
    const oldSet = extractDistinctiveTokens(ch.oldText);
    const newSetClean = extractDistinctiveTokens(stripReplacedOldTail(ch.newText));
    const oldOnly = [];
    const newOnly = [];
    const shared = [];
    for (const t of oldSet) {
      if (newSetClean.has(t)) shared.push(t);
      else oldOnly.push(t);
    }
    for (const t of newSetClean) {
      if (!oldSet.has(t)) newOnly.push(t);
    }
    return { ...ch, oldSet, newSet: newSetClean, oldOnly, newOnly, shared };
  });

  const existingLedgerIds = new Set(ledgerItems.map((x) => x.rowId).filter((x) => x != null));
  let cascadedWords = 0;
  let lexicalDiagnostics = 0;
  let skippedAmbiguousCrossSource = 0;
  let promotedLedgers = 0;
  const dbAmbigCache = new Map();

  // Detect ambiguous multi-source pointers sharing identical (namespace, session, seq) per A1 invariant #1
  const ptrSources = new Map();
  for (const list of [ftsItems, vectorItems, hopfieldItems]) {
    if (!Array.isArray(list)) continue;
    for (const it of list) {
      if (!it || it.kind === 'mo_ledger') continue;
      const np = normalizeAnchorPtr(it.ptr);
      const sid = it.echoSourceId ? String(it.echoSourceId).trim().toLowerCase() : null;
      if (!np || !sid) continue;
      let set = ptrSources.get(np);
      if (!set) {
        set = new Set();
        ptrSources.set(np, set);
      }
      set.add(sid);
    }
  }

  const promoteNewLedger = (sig) => {
    if (existingLedgerIds.has(sig.newId) || typeof makeLedgerItem !== 'function') return;
    const newText = String(sig.newRow.text || '') + (sig.newRow.feel ? ' ' + String(sig.newRow.feel) : '');
    const tOverlap = evaluateTextOverlap(newText, intent, units);
    // 删除 1.6 暴力插队保底分：严格按真实重叠度 + 废止链关联相关性评分
    const realRaw = (tOverlap.exactSymbolCoverage * 4.0) + (tOverlap.lexicalCoverage * 2.2);
    const oldRaw = (sig.oldOv.exactSymbolCoverage * 4.0) + (sig.oldOv.lexicalCoverage * 2.2);
    const rawScore = Math.max(realRaw, oldRaw * 0.92);
    if (rawScore <= 0) return;
    ledgerItems.unshift(makeLedgerItem(sig.newRow, tOverlap, rawScore, null, sig.oldId));
    existingLedgerIds.add(sig.newId);
    promotedLedgers += 1;
  };

  const inspectWord = (item) => {
    if (!item || item.kind === 'mo_ledger') return;
    const txt = String(item.text || item.snippet || '');
    if (!txt) return;
    const normItemPtr = normalizeAnchorPtr(item.ptr);
    const isSharedActiveAnchor = Boolean(normItemPtr && activeMoRefs && activeMoRefs.has(normItemPtr));
    const itemMs = item.t ? Date.parse(item.t) : NaN;
    const wordHasNegVoice = SUPERSEDE_NEG_VOICE_RE.test(txt);
    const wordSet = extractDistinctiveTokens(txt);

    for (const sig of sigs) {
      // 时间守卫：明显晚于废止生效时间（> 1 天）的新记录不是旧《墨》的同期历史原文帧
      const validUntilMs = sig.validUntil ? Date.parse(sig.validUntil) : NaN;
      if (Number.isFinite(itemMs) && Number.isFinite(validUntilMs) && itemMs > validUntilMs + 86_400_000) {
        continue;
      }

      // 否定/废止语态守卫：若该原文是在反对/废止旧值（而旧《墨》本身并非否定约束），绝不误判为旧结论帧
      if (wordHasNegVoice && !SUPERSEDE_NEG_VOICE_RE.test(sig.oldText)) {
        continue;
      }

      // 路径 A：仅沿 oldRow.ref 精确锚点压制（严格区分 namespace + DB 级防跨源歧义 + 防 append_only + 不株连共享活跃锚点）
      const anchorExactMatch = Boolean(sig.oldRef && normItemPtr && sig.oldRef === normItemPtr);
      if (anchorExactMatch) {
        if (isSharedActiveAnchor) continue;
        if (item.mutability === 'append_only' || isAppendOnlyLedgerRow(sig.oldRow)) {
          continue;
        }
        const distinctSids = ptrSources.get(normItemPtr);
        const dbAmbiguous = !sig.oldEchoSourceId && isPointerAmbiguousInDb(db, sig.oldRef, dbAmbigCache);
        if (dbAmbiguous || (distinctSids && distinctSids.size > 1 && !sig.oldEchoSourceId)) {
          // A1 invariant #1 / P0-1: refuse ambiguous cross-source suppression even under single-source query filter
          skippedAmbiguousCrossSource += 1;
          continue;
        }
        if (sig.oldEchoSourceId && item.echoSourceId && String(item.echoSourceId).trim().toLowerCase() !== String(sig.oldEchoSourceId).trim().toLowerCase()) {
          continue;
        }
        item.superseded = true;
        item.supersededBy = sig.newId;
        item.validUntil = sig.validUntil;
        item.authority = 'echo_word_superseded';
        item.cascadedFromMoId = sig.oldId;
        item.cascadeMatchMode = 'anchor_ref';
        cascadedWords += 1;
        promoteNewLedger(sig);
        break;
      }

      // 若该原话已是其他现行活跃《墨》的权威锚点，跳过后续词面诊断
      if (isSharedActiveAnchor) continue;

      // 路径 B（Wave 3 W3-A + A1 不变量 #4）：词面匹配降级为纯诊断字段，绝不连坐降权无精确指针的同主题原话
      if (sig.oldOnly.length === 0 || sig.shared.length === 0) continue;

      let sharedHits = 0;
      for (const t of sig.shared) if (wordSet.has(t)) sharedHits += 1;
      const sharedRatio = sharedHits / sig.shared.length;

      let oldOnlyHits = 0;
      for (const t of sig.oldOnly) if (wordSet.has(t)) oldOnlyHits += 1;
      const oldOnlyRatio = oldOnlyHits / sig.oldOnly.length;

      let newOnlyHits = 0;
      for (const t of sig.newOnly) if (wordSet.has(t)) newOnlyHits += 1;
      const newOnlyRatio = sig.newOnly.length > 0 ? newOnlyHits / sig.newOnly.length : 0;

      const oldRelatedCount = sharedHits + oldOnlyHits;
      const multiTopicSafe = txt.length <= 420 || (wordSet.size > 0 && (oldRelatedCount / wordSet.size) >= 0.30);
      const strictOldMatch = (oldOnlyHits >= 2 && oldOnlyRatio >= 0.50)
        || (sig.oldOnly.length === 1 && oldOnlyHits === 1 && oldOnlyRatio === 1.0);
      if (
        sharedHits >= 3
        && sharedRatio >= 0.60
        && strictOldMatch
        && newOnlyRatio < 0.25
        && multiTopicSafe
      ) {
        item.lexicalSupersedeDiagnostic = {
          mode: 'lexical_diagnostic_only',
          matchedOldMoId: sig.oldId,
          newMoId: sig.newId,
        };
        lexicalDiagnostics += 1;
        promoteNewLedger(sig);
        break;
      }
    }
  };

  for (const item of ftsItems) inspectWord(item);
  for (const item of vectorItems) inspectWord(item);
  for (const item of hopfieldItems) inspectWord(item);
  return { cascadedWords, lexicalDiagnostics, skippedAmbiguousCrossSource, promotedLedgers };
}

// ── 路 4：轻量 2-Hop 实体桥接展开（v3.2.0 治理：门控防空转 + 书名号/路径末两段 + DF>60 剔除 + bridgeWeight=0.22）
const BRIDGE_ENTITY_RE = /\b(?:[A-Z][a-z0-9]+(?:[A-Z][A-Za-z0-9]*)+|[a-z]+[A-Z][A-Za-z0-9]{2,}|[A-Z][A-Z0-9]{2,}(?:_[A-Z0-9]+)+|[A-Za-z0-9._-]+\.(?:mjs|js|ts|rs|py|json|sqlite|md))\b/g;

function extractQuotedEntities(text) {
  const src = String(text || '');
  const out = [];
  for (const re of [QUOTED_ENTITY_RE, BOOK_TITLE_ENTITY_RE]) {
    re.lastIndex = 0;
    let m;
    while ((m = re.exec(src)) !== null) {
      const val = String(m[1] || '').trim();
      if (val && !out.includes(val)) out.push(val);
    }
  }
  return out;
}

function probeBridgeEntityDocFreq(db, entity, maxDf = 60) {
  const built = buildSearchText(entity);
  if (!built.tokens.length) return maxDf + 1;
  const expr = built.tokens.length === 1
    ? quoteFtsToken(built.tokens[0].t)
    : '(' + built.tokens.map((x) => quoteFtsToken(x.t)).join(' AND ') + ')';
  try {
    const row = db.prepare(
      'SELECT COUNT(*) AS n FROM (SELECT rowid FROM echo_words_fts WHERE echo_words_fts MATCH ? LIMIT ?)',
    ).get(expr, maxDf + 1);
    return Number(row && row.n) || 0;
  } catch {
    return 0;
  }
}

function extractBridgeEntities(seedItems, query, quotedEntities = []) {
  const qLow = String(query || '').toLowerCase();
  const ordered = seedItems.slice(0, 6).map((seed, idx) => {
    const txt = String((seed && (seed.text || seed.snippet)) || '');
    const hasQuoted = quotedEntities.length > 0 && quotedEntities.some((qe) => txt.includes(qe));
    const seedLex = seed?.overlap?.weightedLexicalCoverage ?? seed?.overlap?.lexicalCoverage ?? 0;
    return { seed, txt, hasQuoted, seedRank: idx + 1, seedLex };
  });
  if (quotedEntities.length > 0) {
    ordered.sort((a, b) => (a.hasQuoted === b.hasQuoted ? a.seedRank - b.seedRank : (a.hasQuoted ? -1 : 1)));
  }

  const bridges = new Map();
  const addBridge = (ent, seed, seedRank, seedLex, hasQuoted, entityKind = 'code') => {
    const clean = String(ent || '').trim();
    const low = clean.toLowerCase();
    if (clean.length < 2 || qLow.includes(low) || EN_STOP_WORDS.has(low) || GENERIC_EN_TECH_TERMS.has(low)) return;
    let rec = bridges.get(low);
    if (!rec) {
      rec = { entity: clean, entityKind, sources: [], sourceKeys: new Set() };
      bridges.set(low, rec);
    } else if (rec.entityKind === 'book' && entityKind !== 'book') {
      rec.entityKind = entityKind;
    }
    if (!rec.sourceKeys.has(seed.key)) {
      rec.sourceKeys.add(seed.key);
      rec.sources.push({ key: seed.key, seedRank, seedLex, hasQuoted });
    }
  };

  for (const item of ordered) {
    const { seed, txt, hasQuoted, seedRank, seedLex } = item;
    if (!txt) continue;

    // 1) 代码标识符 / 驼峰 / 大写常量 / 文件名（硬核跳板实体）
    BRIDGE_ENTITY_RE.lastIndex = 0;
    let m;
    while ((m = BRIDGE_ENTITY_RE.exec(txt)) !== null) {
      if (String(m[0]).length >= 4) addBridge(m[0], seed, seedRank, seedLex, hasQuoted, 'code');
    }
    // 2) 路径末两段（如 db/echo-reflex.mjs，硬核跳板实体）
    PATH_TWO_SEG_RE.lastIndex = 0;
    while ((m = PATH_TWO_SEG_RE.exec(txt)) !== null) {
      if (m[1]) addBridge(m[1], seed, seedRank, seedLex, hasQuoted, 'path');
    }
    // 3) 书名号中文专名（《...》：弱叙事跳板，仅轻量补充绝不抢强语义 Top-1）
    BOOK_TITLE_ENTITY_RE.lastIndex = 0;
    while ((m = BOOK_TITLE_ENTITY_RE.exec(txt)) !== null) {
      const val = String(m[1] || '').trim();
      if (val.length >= 2 && val.length <= 20) addBridge(val, seed, seedRank, seedLex, hasQuoted, 'book');
    }
  }
  return Array.from(bridges.values()).slice(0, 8);
}

function searchBridgeTwoHopChannel(db, query, intent, units, seedItems, opts, viewerCtx, hygieneCtx) {
  const status = { available: false, degraded: false, count: 0, bridges: [], skippedHighDf: [], reason: null };
  if (opts.enableBridgeTwoHop === false || !tableExists(db, 'echo_words') || !tableExists(db, 'echo_words_fts')) {
    return { items: [], status };
  }
  if (!Array.isArray(seedItems) || seedItems.length === 0) return { items: [], status };

  const quotedEntities = extractQuotedEntities(query);
  const hasExplicitMultiHopCue = MULTIHOP_REL_RE.test(query);
  const top1Seed = seedItems[0];
  const top1WeightedLex = top1Seed?.overlap?.weightedLexicalCoverage ?? top1Seed?.overlap?.lexicalCoverage ?? 0;
  const top1SymCov = top1Seed?.overlap?.exactSymbolCoverage ?? 0;
  const isWeakOneHop = top1WeightedLex < 0.35 && top1SymCov < 0.50;

  // 路 4 触发门控：仅在引号/书名号专名、显式多跳关系词或 1-hop 弱命中时触发（消灭 65% 空转）
  if (quotedEntities.length === 0 && !hasExplicitMultiHopCue && !isWeakOneHop) {
    status.reason = 'bridge_gate_not_needed';
    return { items: [], status };
  }

  // 若 1-hop Top-1 已经直接高覆盖回答了原问句（无需多跳），跳过桥接避免次生干扰
  if (top1Seed && (top1Seed.overlap?.lexicalCoverage || 0) >= 0.58 && quotedEntities.length === 0) {
    status.reason = 'top1_direct_sufficient';
    return { items: [], status };
  }

  // 仅当 1-hop 种子确实具备实质词面重合（不是纯泛词噪音）且携带着新桥接实体时触发 2-hop
  const validSeeds = seedItems.slice(0, 5).filter((s) => (s.overlap?.weightedLexicalCoverage || 0) >= 0.14);
  if (validSeeds.length === 0) return { items: [], status };

  const seedInfoByKey = new Map();
  validSeeds.forEach((s, idx) => {
    const txt = String(s.text || s.snippet || '');
    seedInfoByKey.set(s.key, {
      seedRank: idx + 1,
      seedLex: s.overlap?.weightedLexicalCoverage ?? s.overlap?.lexicalCoverage ?? 0,
      hasQuoted: quotedEntities.length > 0 && quotedEntities.some((qe) => txt.includes(qe)),
      text: txt,
    });
  });

  const rawBridges = extractBridgeEntities(validSeeds, query, quotedEntities);
  if (rawBridges.length === 0) return { items: [], status };

  // FTS 文档频次 > 60 泛实体剔除（防止高频通用类名/文件名把 2-hop 变全库噪音广播）
  const maxBridgeDf = Number.isFinite(Number(opts.maxBridgeDocFreq)) ? Number(opts.maxBridgeDocFreq) : 60;
  const bridges = [];
  for (const b of rawBridges) {
    const df = probeBridgeEntityDocFreq(db, b.entity, maxBridgeDf);
    if (df > maxBridgeDf) {
      status.skippedHighDf.push(b.entity);
      continue;
    }
    bridges.push(b);
    if (bridges.length >= 6) break;
  }
  if (bridges.length === 0) {
    status.reason = 'all_bridges_too_generic';
    return { items: [], status };
  }

  status.available = true;
  status.bridges = bridges.map((b) => b.entity);

  const sources = new Map();
  try {
    for (const s of db.prepare("SELECT echo_source_id, namespace, source_version FROM echo_index_sources WHERE state='committed'").all()) {
      sources.set(s.echo_source_id, { namespace: s.namespace || 'log', sourceVersion: s.source_version || null });
    }
  } catch { /* ignore */ }

  const clauses = [];
  for (const b of bridges) {
    const built = buildSearchText(b.entity);
    if (built.tokens.length === 1) clauses.push(quoteFtsToken(built.tokens[0].t));
    else if (built.tokens.length >= 2) clauses.push('(' + built.tokens.map((x) => quoteFtsToken(x.t)).join(' AND ') + ')');
  }
  if (clauses.length === 0) return { items: [], status };

  const expr = clauses.join(' OR ');
  const results = [];
  const seenKeys = new Set();

  try {
    const ftsRows = scopedFtsRows(db, true, expr, 24, opts);
    if (ftsRows.length > 0) {
      const rids = ftsRows.map((r) => Number(r.rid));
      const audCols = optionalAudienceCols(db, 'echo_words', 'w');
      const rows = db.prepare(
        'SELECT w.rowid AS rid, w.echo_source_id, w.word_ord, w.session, w.ws, w.seq, w.t, w.role, w.kind, w.content_class, w.text' + audCols
        + ' FROM echo_words w WHERE w.rowid IN (' + rids.map(() => '?').join(',') + ')',
      ).all(...rids);

      for (const row of rows) {
        const src = sources.get(row.echo_source_id);
        if (!src) continue;
        if (!opts.includeNonDialogue && row.content_class && row.content_class !== 'dialogue') continue;
        if (viewerCtx.hasExplicitViewer && !allowed(inferAudienceFromStorageRow(row), viewerCtx.viewer)) continue;
        const key = 'w:' + row.echo_source_id + ':' + Number(row.word_ord);
        if (seenKeys.has(key)) continue;

        const rawText = String(row.text || '');
        const bridgePtr = makePtr(src.namespace, row.session, Number(row.seq));
        if (!shouldKeepByHygiene(bridgePtr, rawText, hygieneCtx)) continue;
        const low = rawText.toLowerCase();
        const rowHasQuoted = quotedEntities.length > 0 && quotedEntities.some((qe) => rawText.includes(qe));
        const candSeed = seedInfoByKey.get(key) || null;

        // Forward-Only 2-hop 守卫：只接受来自“非自身”源种子的正向桥接跳转，
        // 严禁从高覆盖属性答案文档反向跳回引号主体起跳句或更低覆盖的 1-hop 种子。
        const hitBridges = [];
        for (const b of bridges) {
          if (!low.includes(b.entity.toLowerCase())) continue;
          const validSources = b.sources.filter((s) => {
            if (s.key === key) return false;
            if (quotedEntities.length > 0 && rowHasQuoted && !s.hasQuoted) return false;
            if (candSeed && !s.hasQuoted && s.seedRank < candSeed.seedRank && s.seedLex > candSeed.seedLex + 0.10) return false;
            return true;
          });
          if (validSources.length > 0) {
            validSources.sort((a, c) => (a.hasQuoted === c.hasQuoted ? a.seedRank - c.seedRank : (a.hasQuoted ? -1 : 1)));
            hitBridges.push({ entity: b.entity, entityKind: b.entityKind || 'code', bestSource: validSources[0] });
          }
        }
        if (hitBridges.length === 0) continue;

        seenKeys.add(key);
        const overlap = evaluateTextOverlap(rawText, intent, units);
        // 第 2 跳闭合强度：命中高排名种子的桥接实体 + 与原问句残余属性词（如阈值/心跳/周期/策略）的覆盖
        const bestBridge = hitBridges[0].bestSource;
        const hopScore = (1.5 / bestBridge.seedRank) + (overlap.weightedLexicalCoverage * 3.0) + (overlap.lexicalCoverage * 1.5);
        const safeText = viewerCtx.nonOwner ? redactForViewer(rawText, viewerCtx.viewer) : rawText;

        results.push({
          key,
          kind: 'echo_word',
          surface: 'bridge_2hop',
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
          authority: 'echo_bridge_2hop',
          superseded: false,
          supersededBy: null,
          validUntil: null,
          bridgedVia: hitBridges.map((b) => b.entity),
          bridgeHardEntity: hitBridges.some((b) => b.entityKind !== 'book'),
          bridgedFromQuoted: Boolean(bestBridge.hasQuoted && !rowHasQuoted),
          bridgeSeedText: (seedInfoByKey.get(bestBridge.key) && seedInfoByKey.get(bestBridge.key).text) || '',
          overlap,
          hopScore,
        });
      }
    }
  } catch (err) {
    status.degraded = true;
    status.reason = String((err && err.message) || err).slice(0, 120);
  }

  results.sort((a, b) => b.hopScore - a.hopScore);
  status.count = results.length;
  return { items: results.slice(0, 12), status };
}

function originPtrKey(item) {
  const ptr = String(item?.ptr || '').trim();
  if (!ptr) return '';
  const idx = ptr.indexOf(':');
  return idx > 0 ? ptr.slice(0, idx).toLowerCase() + ptr.slice(idx) : ptr;
}

function hasExplicitVersionRelation(item) {
  if (!item || typeof item !== 'object') return false;
  return Boolean(
    item.superseded === true
    || item.supersededBy
    || item.supersedesId
    || item.supersedesIds
    || item.supersedesPtr
    || item.supersedesPtrs
    || item.supersedes
    || item.conflictsWith,
  );
}

function originContentFingerprint(item) {
  if (!item || typeof item !== 'object') return '';
  if (hasExplicitVersionRelation(item)) return '';
  if (typeof item.contentHash === 'string' && item.contentHash.trim()) {
    return 'h:' + item.contentHash.trim().toLowerCase();
  }
  const raw = String(item.text ?? item.snippet ?? item.hitWindowText ?? '')
    .normalize('NFKC')
    .replace(/\s+/g, ' ')
    .trim()
    .toLowerCase();
  return raw.length >= 16 ? 't:' + raw : '';
}

function isExcludedExternalAttempt(item, includeAttempts = false) {
  if (includeAttempts === true || !item || typeof item !== 'object') return false;
  if (item.speechState === 'attempt') return true;
  if (item.delivery && typeof item.delivery === 'object') {
    return !classifyExternalDelivery(item.delivery).searchableByDefault;
  }
  return false;
}

/**
 * P0-B 同出处副本按源去重不增票：
 * 同一 echoSourceId 下的相同门牌或相同正文副本仅保留首位，不产生额外排名票数；
 * 不同 echoSourceId 的独立来源记录原样保留，绝不跨源合并。
 */
export function dedupeSameOriginCandidates(candidates, { includeAttempts = false } = {}) {
  return dedupeBySource(candidates,includeAttempts,originContentFingerprint);
}

function dedupeBySource(candidates,includeAttempts,fingerprint) {
  const list = Array.isArray(candidates) ? candidates : [];
  if (list.length === 0) return [];
  const out = [];
  const seenPtrBySource = new Set();
  const seenContentBySource = new Set();
  for (const item of list) {
    if (!item || typeof item !== 'object') continue;
    if (item.echoAside === true || item.autoInjected === true) continue;
    if (isExcludedExternalAttempt(item, includeAttempts)) continue;
    const src = String(item.echoSourceId || item.sourceId || '').trim();
    if (!src) {
      out.push(item);
      continue;
    }
    const ptrK = originPtrKey(item);
    const bodyK = fingerprint(item);
    const fullPtrKey = ptrK ? src + '\u0000p:' + ptrK : '';
    const fullBodyKey = bodyK ? src + '\u0000b:' + bodyK : '';
    if (fullPtrKey && seenPtrBySource.has(fullPtrKey)) continue;
    if (fullBodyKey && seenContentBySource.has(fullBodyKey)) continue;
    if (fullPtrKey) seenPtrBySource.add(fullPtrKey);
    if (fullBodyKey) seenContentBySource.add(fullBodyKey);
    out.push(item);
  }
  return out;
}

// ── 五路动态权重 RRF 融合（FTS5 + Vector + Ledger + Bridge-2Hop + Hopfield灰度, k = 60）───────
export function fuseHybridCandidates({
  ftsItems = [],
  vectorItems = [],
  ledgerItems = [],
  bridgeItems = [],
  hopfieldItems = [],
  weights,
  intent,
  supersededMap = new Map(),
  supersededPenalty = DEFAULT_SUPERSEDED_PENALTY,
  k = RRF_K,
  ledgerNormFloor = 0.65,
  ledgerNormSlope = 0.45,
  exactSymbolBoost = 0.65,
  negationBoost = 1.25,
  bridgeWeight = 0.22,
  hopfieldWeight = DEFAULT_HOPFIELD_WEIGHT,
  batchTemplateSignatures = null,
  query = intent?.query || '',
  temporalSpec = null,
  enableBitemporalConflictProvenance = true,
  adaptiveFusion = true,
  selectionLimit = 10,
  enableDirectedInheritance = undefined,
  disableDirectedInheritance = false,
  directedInheritanceTopN = DEFAULT_DIRECTED_INHERITANCE_TOP_N,
  directedInheritanceOpts = null,
  directedInheritanceSummaryOut = null,
  evidencePlan = null,
  includeAttempts = false,
}) {
  // P0-B / P1-B: 同源副本按源去重不增票，并默认排除外部未确认 attempt 与自动旁注。
  // Each candidate object is immutable for the duration of this synchronous
  // fusion pass. Reuse only its normalization; the source namespace remains
  // part of every comparison and no preference or score escapes this call.
  const keys=new WeakMap();
  const fingerprint=item=>{
    let key=keys.get(item);
    if(key===undefined){key=originContentFingerprint(item);keys.set(item,key);}
    return key;
  };
  ftsItems=dedupeBySource(ftsItems,includeAttempts,fingerprint);
  vectorItems=dedupeBySource(vectorItems,includeAttempts,fingerprint);
  ledgerItems=dedupeBySource(ledgerItems,includeAttempts,fingerprint);
  bridgeItems=dedupeBySource(bridgeItems,includeAttempts,fingerprint);
  hopfieldItems=dedupeBySource(hopfieldItems,includeAttempts,fingerprint);
  let missingUnits;
  const fallbackOverlap=text=>{
    if(!missingUnits){
      missingUnits=extractQueryUnits(query,intent||{});
      overlapState.set(missingUnits,{score:compileSingleDocumentBm25f(intent?.query||''),memo:new Map()});
    }
    return evaluateTextOverlap(text,intent,missingUnits);
  };
  evidencePlan = guardVectorContrast(evidencePlan, vectorItems);
  // In proposal mode geometry can open a door to a missing document but
  // cannot vote for its truth, supply a margin or count twice as a channel.
  const proposals = evidencePlan?.role === 'proposal' ? vectorItems : [];
  if (evidencePlan?.role === 'off' || evidencePlan?.role === 'proposal') {
    vectorItems = [];
    hopfieldItems = [];
  }
  let baseWeights = weights || intent?.weights || INTENT_WEIGHTS[intent?.intent] || INTENT_WEIGHTS.balanced;
  if (evidencePlan?.role === 'proposal' || evidencePlan?.role === 'off') {
    baseWeights = normalizeWeightsForChannels(baseWeights, {
      fts: ftsItems.length > 0, ledger: ledgerItems.length > 0, vector: false,
    });
  }
  const channelLists = { fts: ftsItems, vector: vectorItems, ledger: ledgerItems, bridge: bridgeItems, hopfield: hopfieldItems };
  const channelScores = {
    fts: ftsItems.map((item, index) => Number.isFinite(Number(item?.channelScore))
      ? Number(item.channelScore)
      : Number.isFinite(Number(item?.overlap?.weightedLexicalCoverage))
        ? Number(item.overlap.weightedLexicalCoverage)
        : Number.isFinite(Number(item?.bm25)) ? Math.log1p(Math.max(0, -Number(item.bm25))) : 1 / (index + 1)),
    vector: vectorItems.map((item, index) => Number(item?.vectorScore ?? item?.cosine ?? item?.score ?? (1 / (index + 1)))),
    ledger: ledgerItems.map((item, index) => Number(item?.ledgerScore ?? item?.channelScore ?? item?.score ?? (1 / (index + 1)))),
    bridge: bridgeItems.map((item, index) => Number(item?.channelScore ?? item?.score ?? (1 / (index + 1)))),
    hopfield: hopfieldItems.map((item, index) => Number(item?.hopfieldScore ?? item?.score ?? (1 / (index + 1)))),
  };
  const channelStats = Object.fromEntries(Object.entries(channelScores).map(([name, values]) => [name, computeChannelSharpness(values)]));
  const activePriors = Object.fromEntries(['fts', 'vector', 'ledger']
    .filter((name) => channelLists[name].length > 0)
    .map((name) => [name, baseWeights[name] ?? 0]));
  const adaptive = adaptChannelWeights(activePriors, channelStats, { topK: selectionLimit, maxRadiusFactor: 4 });
  const extraChannels = ['bridge', 'hopfield'].filter((name) => channelLists[name].length > 0);
  const extraRadii = extraChannels.length > 0
    ? adaptChannelWeights(Object.fromEntries(extraChannels.map((name) => [name, 1])), channelStats, {
      topK: selectionLimit,
      maxRadiusFactor: 4,
    }).radii
    : {};
  const activePriorTotal = Object.values(activePriors).reduce((sum, weight) =>
    sum + (Number.isFinite(Number(weight)) ? Math.max(0, Number(weight)) : 0), 0);
  const calibratedWeights = Object.fromEntries(Object.entries(adaptive.weights)
    .map(([name, weight]) => [name, weight * activePriorTotal]));
  const activeLists = Object.fromEntries(Object.keys(channelLists).map((name) => [
    name,
    adaptiveFusion ? channelLists[name].slice(0, adaptive.radii[name] ?? extraRadii[name] ?? channelLists[name].length) : channelLists[name],
  ]));
  const activeWeights = adaptiveFusion ? { ...baseWeights, ...calibratedWeights } : baseWeights;
  const effectiveBridgeWeight = bridgeWeight;
  const effectiveHopfieldWeight = hopfieldWeight;
  const map = new Map();
  const originKeyMap = new Map();

  const resolveCanonicalEntryKey = (item) => {
    if (map.has(item.key)) return item.key;
    const src = String(item?.echoSourceId || item?.sourceId || '').trim();
    if (!src) return item.key;
    const ptrK = originPtrKey(item);
    if (ptrK) {
      const pk = src + '\u0000p:' + ptrK;
      if (originKeyMap.has(pk)) return originKeyMap.get(pk);
    }
    const bodyK = fingerprint(item);
    if (bodyK) {
      const bk = src + '\u0000b:' + bodyK;
      if (originKeyMap.has(bk)) return originKeyMap.get(bk);
    }
    return item.key;
  };

  const registerOriginKeys = (item, canonicalKey) => {
    const src = String(item?.echoSourceId || item?.sourceId || '').trim();
    if (!src) return;
    const ptrK = originPtrKey(item);
    if (ptrK) originKeyMap.set(src + '\u0000p:' + ptrK, canonicalKey);
    const bodyK = fingerprint(item);
    if (bodyK) originKeyMap.set(src + '\u0000b:' + bodyK, canonicalKey);
  };

  const touch = (item, channelName, rank) => {
    const entryKey = resolveCanonicalEntryKey(item);
    let entry = map.get(entryKey);
    if (!entry) {
      entry = {
        ...item,
        channels: [],
        ranks: { fts: null, vector: null, ledger: null, bridge: null, hopfield: null },
        rrfScore: 0,
        vectorScore: item.vectorScore !== undefined ? item.vectorScore : null,
        proposalVectorScore: null,
        hopfieldScore: item.hopfieldScore !== undefined ? item.hopfieldScore : null,
        bm25: item.bm25 !== undefined ? item.bm25 : null,
        ledgerScore: item.ledgerScore !== undefined ? item.ledgerScore : null,
      };
      map.set(entryKey, entry);
      registerOriginKeys(item, entryKey);
    } else {
      if (item.vectorScore !== undefined && item.vectorScore !== null) {
        if (channelName === 'vector' || entry.vectorScore === null) {
          entry.vectorScore = item.vectorScore;
          entry.rawScore = item.rawScore;
          entry.zScore = item.zScore;
          entry.geometry = item.geometry;
        }
      }
      if (item.hopfieldScore !== undefined && item.hopfieldScore !== null) {
        entry.hopfieldScore = entry.hopfieldScore === null ? item.hopfieldScore : Math.max(entry.hopfieldScore, item.hopfieldScore);
      }
      if (item.charStart !== undefined && item.charStart !== null && entry.charStart == null) {
        entry.charStart = item.charStart;
        entry.charEnd = item.charEnd;
        entry.windowOrd = item.windowOrd;
      } else if (item.windowOrd !== undefined && item.windowOrd !== null && entry.windowOrd == null) {
        entry.windowOrd = item.windowOrd;
      }
      if (item.projectedVector && !entry.projectedVector) {
        entry.projectedVector = item.projectedVector;
      }
      if (item.vector && !entry.vector) {
        entry.vector = item.vector;
      }
      if (item.fallbackFromModelKey !== undefined && entry.fallbackFromModelKey === undefined) {
        entry.fallbackFromModelKey = item.fallbackFromModelKey;
      }
      if (item.hitWindowText && !entry.hitWindowText) {
        entry.hitWindowText = item.hitWindowText;
      }
      if (item.bm25 !== undefined && item.bm25 !== null && entry.bm25 == null) {
        entry.bm25 = item.bm25;
      }
      if (item.superseded && !entry.superseded) {
        entry.superseded = true;
        entry.supersededBy = item.supersededBy ?? entry.supersededBy;
        entry.validUntil = item.validUntil ?? entry.validUntil;
        entry.authority = item.authority || entry.authority;
      }
      if (item.bridgedVia && !entry.bridgedVia) {
        entry.bridgedVia = item.bridgedVia;
      }
      if (item.bridgedFromQuoted && !entry.bridgedFromQuoted) {
        entry.bridgedFromQuoted = true;
      }
      if (item.bridgeHardEntity !== undefined && entry.bridgeHardEntity !== true) {
        entry.bridgeHardEntity = Boolean(item.bridgeHardEntity);
      }
      if (item.bridgeSeedText && !entry.bridgeSeedText) {
        entry.bridgeSeedText = item.bridgeSeedText;
      }
      if (item.overlap) {
        entry.overlap = {
          exactSymbolCoverage: Math.max(entry.overlap?.exactSymbolCoverage || 0, item.overlap.exactSymbolCoverage || 0),
          matchedSymbols: Array.from(new Set([...(entry.overlap?.matchedSymbols || []), ...(item.overlap.matchedSymbols || [])])),
          weakSymbolCoverage: Math.max(entry.overlap?.weakSymbolCoverage || 0, item.overlap.weakSymbolCoverage || 0),
          matchedWeakSymbols: Array.from(new Set([...(entry.overlap?.matchedWeakSymbols || []), ...(item.overlap.matchedWeakSymbols || [])])),
          lexicalCoverage: Math.max(entry.overlap?.lexicalCoverage || 0, item.overlap.lexicalCoverage || 0),
          weightedLexicalCoverage: Math.max(entry.overlap?.weightedLexicalCoverage || 0, item.overlap.weightedLexicalCoverage || 0),
          exactAsciiMatched: Math.max(entry.overlap?.exactAsciiMatched || 0, item.overlap.exactAsciiMatched || 0),
          stemAsciiMatched: Math.max(entry.overlap?.stemAsciiMatched || 0, item.overlap.stemAsciiMatched || 0),
          dualFieldBm25fScore: Math.max(entry.overlap?.dualFieldBm25fScore || 0, item.overlap.dualFieldBm25fScore || 0),
          onlyGenericHits: Boolean((entry.overlap?.onlyGenericHits ?? true) && (item.overlap.onlyGenericHits ?? true)),
          negationMatched: Boolean(entry.overlap?.negationMatched || item.overlap.negationMatched),
        };
      }
    }

    if (!entry.channels.includes(channelName)) entry.channels.push(channelName);
    if (entry.ranks[channelName] === null || rank < entry.ranks[channelName]) {
      entry.ranks[channelName] = rank;
    }
  };

  activeLists.fts.forEach((item, idx) => touch(item, 'fts', idx + 1));
  activeLists.vector.forEach((item, idx) => touch(item, 'vector', idx + 1));
  activeLists.ledger.forEach((item, idx) => touch(item, 'ledger', idx + 1));
  activeLists.bridge.forEach((item, idx) => touch(item, 'bridge', idx + 1));
  activeLists.hopfield.forEach((item, idx) => touch(item, 'hopfield', idx + 1));
  for (const proposal of proposals) {
    if (!proposal?.key) continue;
    const canonicalKey = resolveCanonicalEntryKey(proposal);
    if (map.has(canonicalKey)) {
      const existing = map.get(canonicalKey);
      if (proposal.fallbackFromModelKey !== undefined) {
        existing.fallbackFromModelKey = proposal.fallbackFromModelKey;
      }
      // v4.5.1: In proposal mode, attach read-only proposalVectorScore strictly to
      // already-retrieved FTS entries without mutating channels, vectorScore, or rrfScore.
      if (evidencePlan?.role === 'proposal' && existing.channels.includes('fts')) {
        const pScore = Number(proposal.rawScore ?? proposal.vectorScore);
        if (Number.isFinite(pScore)) {
          existing.proposalVectorScore = existing.proposalVectorScore == null
            ? pScore
            : Math.max(existing.proposalVectorScore, pScore);
        }
      }
      continue;
    }
    const text = proposal.text || proposal.hitWindowText || proposal.snippet || '';
    if (!text.trim()) continue;
    const overlap = proposal.overlap || fallbackOverlap(text);
    map.set(proposal.key, {
      ...proposal, overlap, semanticProposal: true, channels: [],
      ranks: { fts: null, vector: null, ledger: null, bridge: null, hopfield: null },
      vectorScore: null, rawScore: null, geometry: null, zScore: null, hopfieldScore: null,
      proposalVectorScore: null,
    });
  }

  // 预计算候选时间范围（供 temporalBias === 'latest' 与 ECHO-4.7-A temporalExtreme === 'earliest' 使用）
  const isEarliestExtremal = intent?.temporalExtreme === 'earliest';
  let minTs = Infinity;
  let maxTs = -Infinity;
  const extremalBoundsBySource = new Map();
  const extremalTimestampsBySource = new Map();
  if (intent.hasTemporal && intent.temporalBias === 'latest') {
    for (const entry of map.values()) {
      const ms = entry.t ? Date.parse(entry.t) : NaN;
      if (Number.isFinite(ms)) {
        if (ms < minTs) minTs = ms;
        if (ms > maxTs) maxTs = ms;
      }
    }
  } else if (isEarliestExtremal) {
    for (const entry of map.values()) {
      const lex = entry.overlap ? Number(entry.overlap.lexicalCoverage || 0) : 0;
      const wLex = entry.overlap && entry.overlap.weightedLexicalCoverage !== undefined
        ? Number(entry.overlap.weightedLexicalCoverage)
        : lex;
      const sCov = entry.overlap ? Number(entry.overlap.exactSymbolCoverage || 0) : 0;
      if (!((wLex >= 0.16 || sCov > 0) && !entry.overlap?.onlyGenericHits)) continue;
      const ms = entry.t ? Date.parse(entry.t) : NaN;
      if (!Number.isFinite(ms)) continue;
      const srcKey = String(entry.echoSourceId || '__default__');
      let b = extremalBoundsBySource.get(srcKey);
      if (!b) {
        b = { min: ms, max: ms };
        extremalBoundsBySource.set(srcKey, b);
      } else {
        if (ms < b.min) b.min = ms;
        if (ms > b.max) b.max = ms;
      }
      let arr = extremalTimestampsBySource.get(srcKey);
      if (!arr) { arr = []; extremalTimestampsBySource.set(srcKey, arr); }
      arr.push(ms);
    }
    for (const arr of extremalTimestampsBySource.values()) {
      arr.sort((a, b) => a - b);
    }
  }
  const tsSpan = maxTs > minTs ? (maxTs - minTs) : 0;
  // ECHO-4.7-B: compute query object terms lazily at most once per fusion call (only if a candidate matches DEONTIC_FAST_RE)
  let cachedDeonticQueryTerms = null;

  const fused = [];
  for (const entry of map.values()) {
    if (!entry.overlap && (entry.text || entry.snippet || entry.hitWindowText)) {
      entry.overlap = fallbackOverlap(entry.text || entry.snippet || entry.hitWindowText);
    }
    const lexCov = entry.overlap ? Number(entry.overlap.lexicalCoverage || 0) : 0;
    const weightedLex = entry.overlap && entry.overlap.weightedLexicalCoverage !== undefined
      ? Number(entry.overlap.weightedLexicalCoverage)
      : lexCov;
    const symCov = entry.overlap ? Number(entry.overlap.exactSymbolCoverage || 0) : 0;
    const vectorRankZ = entry.ranks.vector !== null
      ? (Number.isFinite(entry.zScore) ? entry.zScore : channelStats.vector?.candidateZScores?.[entry.ranks.vector - 1] ?? 0)
      : 0;

    const isHardQuotedTwoHop = Boolean(
      entry.ranks.bridge !== null
      && entry.bridgedFromQuoted
      && entry.bridgeHardEntity !== false
      && (weightedLex >= 0.05 || lexCov >= 0.06),
    );

    let rrf = entry.semanticProposal ? Math.max(symCov, weightedLex) / (k + 1) : 0;
    if (entry.ranks.fts !== null) {
      // 相关性调制 RRF：压制纯靠 FTS OR 宽召回擦边进来的极低词面重叠噪声（硬核 2-hop 闭合保留原 FTS 权重）
      const ftsMod = (symCov > 0 || weightedLex >= 0.22 || isHardQuotedTwoHop)
        ? 1.0
        : (0.35 + 2.95 * Math.max(0, weightedLex));
      const safeFtsMod = !adaptiveFusion || entry.overlap || weightedLex > 0 || symCov > 0 ? ftsMod : 1.0;
      rrf += ((activeWeights.fts ?? 0) * safeFtsMod) / (k + entry.ranks.fts);
    }
    if (entry.ranks.vector !== null) {
      const vecScore = entry.geometry?.mode === 'softwhite'
        ? (entry.zScore ?? computeZScore(entry.vectorScore, entry.geometry)) / DEFAULT_CRAG_THRESHOLDS.highZMin
        : Number(entry.vectorScore ?? 0);
      const vecMod = adaptiveFusion
        ? channelStats.vector.count < 3
          ? 1.0
          : (symCov > 0 || weightedLex >= 0.18 || vectorRankZ >= 1.5)
            ? 1.0 : (0.45 + 0.35 * Math.max(0, Math.min(1, vectorRankZ / 1.5)))
        : (symCov > 0 || weightedLex >= 0.18 || vecScore >= 0.50)
          ? 1.0 : (0.45 + 1.10 * Math.max(0, vecScore));
      rrf += ((activeWeights.vector ?? 0) * vecMod) / (k + entry.ranks.vector);
    }
    if (entry.ranks.bridge !== null) {
      // bridge 仅对「硬核代码/路径实体从引号专名起跳」的真 2-hop 闭合赋予高提权；
      // 弱叙事书名号跳板仅做轻量补充，严禁抢占强语义向量 Top-1。
      if (isHardQuotedTwoHop) {
         rrf += (effectiveBridgeWeight * 3.2) / (k + entry.ranks.bridge);
      } else if (entry.ranks.fts === null) {
        const bBoost = entry.bridgeHardEntity === false
          ? (weightedLex >= 0.14 ? 0.75 : 0.45)
          : (weightedLex >= 0.08 ? 1.15 : 0.75);
         rrf += (effectiveBridgeWeight * bBoost) / (k + entry.ranks.bridge);
      } else {
         rrf += (effectiveBridgeWeight * 0.20) / (k + entry.ranks.bridge);
      }
    }
    if (entry.ranks.hopfield !== null) {
      // CRAG 铁律 3：独立第 5 路权重严格克制在 hopfieldWeight=0.14（低于 bridgeWeight=0.22），
      // 仅按原始查询余弦 rawQueryCos 温和调制，且绝不计入 independentSources 多路共振。
      const hopRankZ = channelStats.hopfield?.candidateZScores?.[entry.ranks.hopfield - 1] ?? 0;
      const rawCos = entry.rawScore ?? entry.vectorScore ?? 0;
      const hopMod = adaptiveFusion
        ? (symCov > 0 || weightedLex >= 0.18 || hopRankZ >= 1.5)
          ? 1.0 : (0.50 + 0.10 * Math.max(0, Math.min(1.5, hopRankZ)))
        : (symCov > 0 || weightedLex >= 0.18 || rawCos >= 0.45)
          ? 1.0 : (0.50 + 1.00 * Math.max(0, rawCos));
      rrf += (effectiveHopfieldWeight * hopMod) / (k + entry.ranks.hopfield);
    }
    if (entry.ranks.ledger !== null) {
      let ledgerW = activeWeights.ledger ?? 0;
      if (entry.kind === 'mo_ledger' && !entry.superseded) {
        const matchStrength = (symCov > 0 && !entry.promotedFromSupersede)
          ? Math.min(1, 0.55 * lexCov + 0.45 * symCov)
          : Math.max(lexCov, symCov);
        if (matchStrength >= 0.25 || entry.promotedFromSupersede) {
          const dualSpan = (activeWeights.fts || 0) + (activeWeights.vector || 0);
          const normWeight = dualSpan * (ledgerNormFloor + ledgerNormSlope * Math.min(1, matchStrength));
          ledgerW = Math.max(ledgerW, normWeight);
        }
      }
      rrf += ledgerW / (k + entry.ranks.ledger);
    }

    let multiplier = 1.0;

    // 1. 多路共振加权：按独立证据源计数（fts 与弱 bridge 同属词面域，hopfield 派生自 vector 严禁计入独立源）
    const independentSources =
      ((entry.ranks.fts !== null || entry.ranks.bridge !== null) ? 1 : 0)
      + (entry.ranks.vector !== null ? 1 : 0)
      + (entry.ranks.ledger !== null ? 1 : 0)
      + ((isHardQuotedTwoHop && entry.ranks.fts !== null) ? 1 : 0);
    const resonantSources = [
      ['fts', entry.ranks.fts],
      ['vector', entry.ranks.vector],
      ['ledger', entry.ranks.ledger],
      ['bridge', entry.ranks.bridge],
    ].filter(([name, rank]) => rank !== null
      && (channelStats[name]?.candidateZScores?.[rank - 1] ?? 0) >= 1.5).length;
    const hasSubstantialRelevance = symCov > 0
      || weightedLex >= 0.16
      || vectorRankZ >= 1.5
      || entry.kind === 'mo_ledger'
      || Boolean(entry.bridgedVia && entry.bridgedVia.length > 0);
    if (independentSources >= 2 && (!adaptiveFusion || resonantSources >= 2) && hasSubstantialRelevance) {
      multiplier *= independentSources >= 3 ? 1.28 : 1.15;
    }

    // 2. 精确符号加权 / 多符号全命中增强 / 缺失衰减（根治稠密向量专有名词失明）
    if (intent.hasExactSymbols) {
      if (symCov > 0) {
        let symMult = 1 + exactSymbolBoost * symCov;
        if ((intent.exactSymbols || []).length >= 2) {
          symMult *= symCov >= 0.99 ? 1.30 : 0.82;
        }
        multiplier *= symMult;
      } else if (!entry.promotedFromSupersede) {
        multiplier *= 0.60;
      }
    }
    // 弱符号（如端口号）仅在已有强符号或实质语义命中时做区分加权（同错误码不同端口），绝不单独免检
    const weakSymCov = entry.overlap ? Number(entry.overlap.weakSymbolCoverage || 0) : 0;
    if ((intent.weakSymbols || []).length > 0 && (symCov > 0 || weightedLex >= 0.16)) {
      multiplier *= weakSymCov > 0 ? (1 + 0.45 * weakSymCov) : 0.72;
    }

    // 2b. Layer 0 批量子智能体模板降权（seq <= 25 前 65 字跨 >= 3 会话碰撞 -> ×0.55，零删除）
    let batchTemplateDemoted = false;
    if (batchTemplateSignatures && batchTemplateSignatures.size > 0 && isBatchTemplateItem(entry, batchTemplateSignatures)) {
      multiplier *= 0.55;
      batchTemplateDemoted = true;
    }

    // 3. 否定/约束词对齐加权（严禁不带否定约束的 bridge / hopfield 二跳文档插队到真实红线前面）
    if (intent.hasNegation) {
      if (entry.overlap && entry.overlap.negationMatched) {
        multiplier *= negationBoost;
      } else if ((entry.channels.includes('bridge') || entry.channels.includes('hopfield')) && entry.channels.length === 1) {
        multiplier *= 0.45;
      } else {
        multiplier *= 0.78;
      }
    } else if (!entry.superseded && !(entry.overlap && entry.overlap.onlyGenericHits)) {
      // ECHO-4.7-B: Orthogonal clause-level deontic binding lift on affirmative queries
      // (does not alter negationBoost or intent.hasNegation path; lazy fast-path regex gate)
      const entryTextForDeontic = entry.text || entry.snippet || entry.hitWindowText || '';
      if (entryTextForDeontic && DEONTIC_FAST_RE.test(entryTextForDeontic)) {
        if (cachedDeonticQueryTerms === null) cachedDeonticQueryTerms = extractQueryObjectTerms(query, intent);
        const dBind = computeDeonticBindingForItem(query, entry, intent, cachedDeonticQueryTerms);
        if (dBind.binding >= 0.55) {
          multiplier *= (1 + 0.14 * dBind.binding);
        }
      }
    }

    // 4. 权威度加权、跨表级联废止压制与最新/最早极值时态偏置（受相关性门控约束，防无关文档抢跑）
    let temporalRole = null;
    let historyOrderRank = null;
    if (isEarliestExtremal) {
      const isRelForExtremal = (weightedLex >= 0.16 || symCov > 0) && !entry.overlap?.onlyGenericHits;
      // AGM justification preservation: relax superseded penalty during earliest queries,
      // strictly preserving entry.superseded === true and validUntil honest markers!
      if (entry.superseded) {
        multiplier *= 0.92;
      }
      if (isRelForExtremal) {
        const ms = entry.t ? Date.parse(entry.t) : NaN;
        const srcKey = String(entry.echoSourceId || '__default__');
        const bounds = extremalBoundsBySource.get(srcKey);
        if (bounds && Number.isFinite(ms)) {
          const span = bounds.max - bounds.min;
          if (span > 0) {
            const antiquity = (bounds.max - ms) / span; // 1 (oldest) .. 0 (newest)
            const txt = String(entry.text || entry.snippet || '');
            const initCue = EARLIEST_INIT_CUE_RE.test(txt) ? 1 : 0;
            multiplier *= (0.86 + 0.34 * Math.pow(antiquity, 1.25)) * (1 + 0.12 * initCue);
          }
          const ordered = extremalTimestampsBySource.get(srcKey) || [];
          const rankIdx = ordered.indexOf(ms);
          if (rankIdx >= 0) historyOrderRank = rankIdx + 1;
          if (span === 0 || ms === bounds.min) temporalRole = 'earliest_origin';
          else if (ms === bounds.max) temporalRole = 'latest_revision';
          else temporalRole = 'intermediate';
        }
      }
    } else if (entry.superseded) {
      multiplier *= supersededPenalty;
    } else if (entry.kind === 'mo_ledger') {
      const temporalBoost = (intent.hasTemporal && intent.temporalBias !== 'past') ? 1.40 : 1.22;
      const supersedeBoost = entry.promotedFromSupersede ? 1.35 : 1.0;
      multiplier *= temporalBoost * supersedeBoost;
    } else if (intent.hasTemporal && intent.temporalBias === 'latest' && (weightedLex >= 0.16 || symCov > 0)) {
      const ms = entry.t ? Date.parse(entry.t) : NaN;
      if (tsSpan > 0 && Number.isFinite(ms)) {
        const recency = (ms - minTs) / tsSpan; // 0 (oldest) .. 1 (newest)
        multiplier *= (0.88 + 0.26 * recency);
      }
      const txt = String(entry.text || entry.snippet || '');
      if (/(?:最新调整|最新升级|现行|已改为|已改|替代原|不再使用|废弃原|废弃|升级为|更新为)/.test(txt)) {
        multiplier *= 1.16;
      }
    }

    const tBoost = temporalSpec ? computeBitemporalBoost(entry, temporalSpec) : 0;
    const score = rrf * multiplier * (1 + tBoost);
    const channelZScores = {};
    for (const channelName of ['fts', 'vector', 'ledger', 'bridge', 'hopfield']) {
      const rank = entry.ranks[channelName];
      if (rank === null) continue;
      const z = channelStats[channelName]?.candidateZScores?.[rank - 1];
      if (Number.isFinite(z)) channelZScores[channelName] = z;
    }
    if (entry.geometry?.mode === 'softwhite' && Number.isFinite(entry.zScore)) {
      channelZScores.vector = entry.zScore;
    }
    fused.push({
      ...entry,
      channelZScores,
      rrfScore: Number(rrf.toFixed(6)),
      score: Number(score.toFixed(6)),
      batchTemplateDemoted,
      temporalBoost: tBoost,
      ...(temporalRole ? { temporalRole } : {}),
      ...(historyOrderRank !== null ? { historyOrderRank } : {}),
      reranked: false,
      rerankScore: null,
    });
  }

  // Bitemporal provenance is an in-memory ranking adjustment. Preserve the
  // retrieval score as evidenceScore and attach bounded diagnostics before sorting.
  if (enableBitemporalConflictProvenance && temporalSpec?.hasTemporal) {
    const provenance = computeBitemporalConflictProvenance(fused, temporalSpec);
    for (let i = 0; i < fused.length; i++) {
      const item = fused[i];
      const temporalProvenance = provenance[i];
      item.evidenceScore = item.score;
      item.temporalProvenance = temporalProvenance;
      item.temporalConflictDelta = temporalProvenance.delta;
      item.temporalRankScore = item.score * (1 + temporalProvenance.delta);
    }
  }

  // 不变量保障：同一条废止链的新《墨》严格高于被它废止的旧《墨》以及级联旧原文帧
  // ECHO-4.7-A: earliest 极值查询跳过“新《墨》强压旧《墨》”强制抬升，但保留 item.superseded 诚实标记
  if (!isEarliestExtremal) {
    const byRowId = new Map();
    for (const item of fused) {
      if (item.kind === 'mo_ledger' && item.rowId != null) byRowId.set(item.rowId, item);
    }
    for (const item of fused) {
      if (item.superseded) {
        const refOldId = item.kind === 'mo_ledger' ? item.rowId : item.cascadedFromMoId;
        const finalNewId = refOldId != null ? resolveSupersedeTarget(supersededMap, refOldId) : item.supersededBy;
        const newer = finalNewId ? byRowId.get(finalNewId) : null;
        if (newer && newer.score <= item.score) {
          newer.score = Number((item.score * 1.40 + 0.001).toFixed(6));
        }
      }
    }
  }

  fused.sort((a, b) => {
    if (Number.isFinite(b.temporalRankScore) && Number.isFinite(a.temporalRankScore)
      && b.temporalRankScore !== a.temporalRankScore) return b.temporalRankScore - a.temporalRankScore;
    if (b.score !== a.score) return b.score - a.score;
    if (a.superseded !== b.superseded) return a.superseded ? 1 : -1;
    return String(a.ptr || '').localeCompare(String(b.ptr || ''));
  });

  // v4.3.2 Directed Information Inheritance I(Q -> D) + three-state C shortlist rerank (toggleable for A0 ablation)
  const directedEnabled = isDirectedInheritanceEnabled({
    enableDirectedInheritance,
    disableDirectedInheritance,
  });
  let finalFused = fused;
  if (directedEnabled && fused.length > 0 && String(query || '').trim()) {
    const dirRes = applyDirectedInheritanceShortlistRerank(fused, query, intent, {
      topN: directedInheritanceTopN,
      evidencePlan,
      supersededMap,
      ...(directedInheritanceOpts && typeof directedInheritanceOpts === 'object' ? directedInheritanceOpts : {}),
    });
    finalFused = dirRes.candidates;
    if (directedInheritanceSummaryOut && typeof directedInheritanceSummaryOut === 'object') {
      Object.assign(directedInheritanceSummaryOut, dirRes.summary);
    }
  } else if (directedInheritanceSummaryOut && typeof directedInheritanceSummaryOut === 'object') {
    Object.assign(directedInheritanceSummaryOut, {
      enabled: directedEnabled,
      applied: false,
      shortlistCount: 0,
      rescuedCount: 0,
      conflictTaggedCount: 0,
      evolutionTaggedCount: 0,
      elapsedMs: 0,
    });
  }

  return applySessionDiversityQuota(finalFused, { query, limit: selectionLimit });
}

const DIRECTED_FOCUS_THRESHOLD_CHARS = 1000;
const DIRECTED_FOCUS_MAX_CHARS = 1200;
const DIRECTED_FOCUS_MAX_FRAGMENTS = 16;
const DIRECTED_WINDOW_CHARS = 600;
const DIRECTED_PAIRWISE_MAX_SCAN = 10;
const EVOLUTION_OVERRIDE_CUE_RE = /(?:最新升级|最新定案|最新调整|现行|已改为|已改|改将|替代原|取代原|不再使用|不再推进|废弃原|废弃|废止|淘汰|升级为|更新为|\b(?:superseded|deprecated|replaced\s+by|no\s+longer|migrated\s+to|switched\s+to|changed\s+to|updated\s+to)\b)/iu;

function collectQueryFocusNeedles(extractedQ) {
  const needles = new Set();
  for (const u of (extractedQ?.units || [])) {
    if (u.value && u.value.length >= 2) {
      needles.add(u.value.toLowerCase());
      if (u.type === 'file_path') {
        const slash = u.value.lastIndexOf('/');
        if (slash >= 0 && u.value.length - slash - 1 >= 3) {
          needles.add(u.value.slice(slash + 1).toLowerCase());
        }
      }
    }
    if (u.subject && u.subject.length >= 2 && u.subject !== 'state') {
      needles.add(u.subject.toLowerCase());
    }
    if (Array.isArray(u.terms)) {
      for (const t of u.terms) {
        if (t && t.length >= 2) needles.add(String(t).toLowerCase());
      }
    }
    if (u.type === 'port_binding') {
      needles.add('port');
      needles.add('端口');
    } else if (u.type === 'identity_name') {
      needles.add('renamed');
      needles.add('call me');
      needles.add('改名');
      needles.add('更名');
      needles.add('改叫');
    }
  }
  return Array.from(needles);
}

/**
 * Query-anchored tight-window focusing for medium/long passages (> 1,000 chars).
 * 1) Finds the highest-concentration local window (<= 600 chars) around the best anchor match
 *    so scattered single-word hits across multi-KB passages do not fabricate fake high coverage.
 * 2) Caps the focused slice to <= 1,200 chars, slashing O(|D|) extraction cost while preserving
 *    100% of concentrated query-bearing clauses and restoring full-document dilution scaling.
 */
function focusCandidateTextForQuery(candidateText, needles) {
  const text = String(candidateText || '');
  if (text.length <= DIRECTED_FOCUS_THRESHOLD_CHARS || needles.length === 0) {
    return { text, fullLengthScale: 1, focused: false, matchedAny: true, windowConcentration: 1 };
  }
  const fragments = text.split(/(?<=[。！？；;!?\n])|\.(?=\s+[A-Za-z\u4e00-\u9fff0-9])/);
  const hits = [];
  const allMatchedNeedles = new Set();
  let offset = 0;
  for (let i = 0; i < fragments.length; i += 1) {
    const frag = fragments[i];
    const start = offset;
    offset += frag.length + 1;
    if (!frag || !frag.trim()) continue;
    const low = frag.toLowerCase();
    const matched = [];
    for (let k = 0; k < needles.length; k += 1) {
      if (low.includes(needles[k])) {
        matched.push(k);
        allMatchedNeedles.add(k);
      }
    }
    if (matched.length > 0) {
      hits.push({ idx: i, start, end: start + frag.length, matched });
    }
  }
  if (hits.length === 0) {
    return { text: '', fullLengthScale: 1, focused: true, matchedAny: false, windowConcentration: 0 };
  }

  // Sliding local window (<= DIRECTED_WINDOW_CHARS) to find best concentrated anchor region
  let bestWinCount = 0;
  let bestWinSpan = Infinity;
  let bestWinStartHit = 0;
  let bestWinEndHit = 0;
  let right = 0;
  const winNeedleFreq = new Map();
  for (let left = 0; left < hits.length; left += 1) {
    if (right < left) {
      right = left;
      winNeedleFreq.clear();
    }
    while (right < hits.length && (hits[right].end - hits[left].start) <= DIRECTED_WINDOW_CHARS) {
      for (const nk of hits[right].matched) {
        winNeedleFreq.set(nk, (winNeedleFreq.get(nk) || 0) + 1);
      }
      right += 1;
    }
    const endIdx = Math.max(left, right - 1);
    const distinct = winNeedleFreq.size;
    const span = hits[endIdx].end - hits[left].start;
    if (distinct > bestWinCount || (distinct === bestWinCount && span < bestWinSpan)) {
      bestWinCount = distinct;
      bestWinSpan = span;
      bestWinStartHit = left;
      bestWinEndHit = endIdx;
    }
    // Also ensure single-fragment hit longer than DIRECTED_WINDOW_CHARS is considered
    if (right === left) {
      const singleDistinct = hits[left].matched.length;
      if (singleDistinct > bestWinCount) {
        bestWinCount = singleDistinct;
        bestWinSpan = hits[left].end - hits[left].start;
        bestWinStartHit = left;
        bestWinEndHit = left;
      }
    } else {
      for (const nk of hits[left].matched) {
        const nextC = (winNeedleFreq.get(nk) || 0) - 1;
        if (nextC <= 0) winNeedleFreq.delete(nk);
        else winNeedleFreq.set(nk, nextC);
      }
    }
  }

  const totalMatchedDistinct = Math.max(1, allMatchedNeedles.size);
  let windowConcentration = bestWinCount / totalMatchedDistinct;
  if (bestWinCount <= 1 && needles.length >= 2) {
    windowConcentration = Math.min(windowConcentration, 1 / Math.min(needles.length, 3));
  }

  // Build focused slice anchored strictly around the best concentrated window first
  const keepIndices = new Set();
  const addWithNeighbors = (fragIdx) => {
    if (fragIdx > 0 && keepIndices.size < DIRECTED_FOCUS_MAX_FRAGMENTS) keepIndices.add(fragIdx - 1);
    if (keepIndices.size < DIRECTED_FOCUS_MAX_FRAGMENTS) keepIndices.add(fragIdx);
    if (fragIdx + 1 < fragments.length && keepIndices.size < DIRECTED_FOCUS_MAX_FRAGMENTS) keepIndices.add(fragIdx + 1);
  };
  for (let h = bestWinStartHit; h <= bestWinEndHit && keepIndices.size < DIRECTED_FOCUS_MAX_FRAGMENTS; h += 1) {
    addWithNeighbors(hits[h].idx);
  }
  // If budget remains and another hit carries multiple distinct needles, include top secondary anchor
  if (keepIndices.size < DIRECTED_FOCUS_MAX_FRAGMENTS) {
    let secondaryHit = null;
    for (let h = 0; h < hits.length; h += 1) {
      if (h >= bestWinStartHit && h <= bestWinEndHit) continue;
      if (hits[h].matched.length >= 2 && (!secondaryHit || hits[h].matched.length > secondaryHit.matched.length)) {
        secondaryHit = hits[h];
      }
    }
    if (secondaryHit) addWithNeighbors(secondaryHit.idx);
  }

  const ordered = Array.from(keepIndices).sort((a, b) => a - b);
  let focusedText = '';
  for (const idx of ordered) {
    const piece = fragments[idx].trim();
    if (!piece) continue;
    if (focusedText.length + piece.length + 1 > DIRECTED_FOCUS_MAX_CHARS && focusedText.length > 0) break;
    focusedText = focusedText ? `${focusedText} ${piece}` : piece;
  }
  const fullTokens = Math.max(1, estimateTokensLite(text));
  const focusedTokens = Math.max(1, estimateTokensLite(focusedText));
  const fullLengthScale = Math.max(1, fullTokens / focusedTokens);
  return {
    text: focusedText,
    fullLengthScale,
    focused: true,
    matchedAny: true,
    windowConcentration: Number(windowConcentration.toFixed(6)),
  };
}

function parseCandidateTimestampMs(item) {
  if (!item || typeof item !== 'object') return NaN;
  if (Number.isFinite(Number(item.ts))) return Number(item.ts);
  if (item.t) {
    const ms = Date.parse(String(item.t));
    if (Number.isFinite(ms)) return ms;
  }
  return NaN;
}

function detectShortlistPairwiseSuperseded(head, revision, temporalBias = 'none', temporalExtreme = 'none') {
  const supersededIndices = new Set();
  const scanCount = Math.min(DIRECTED_PAIRWISE_MAX_SCAN, head.length);
  if (scanCount < 2) return supersededIndices;

  const meta = [];
  for (let i = 0; i < scanCount; i += 1) {
    const item = head[i];
    if (!item || typeof item !== 'object') {
      meta.push(null);
      continue;
    }
    const text = String(item.text || item.hitWindowText || item.snippet || '');
    const ts = parseCandidateTimestampMs(item);
    const id = String(item.id ?? item.rowId ?? item.ptr ?? item.key ?? '');
    meta.push({
      idx: i,
      item,
      id,
      ts,
      text,
      hasEvoCue: EVOLUTION_OVERRIDE_CUE_RE.test(text),
    });
  }

  for (let i = 0; i < scanCount; i += 1) {
    const a = meta[i];
    if (!a || !a.text.trim()) continue;
    for (let j = i + 1; j < scanCount; j += 1) {
      const b = meta[j];
      if (!b || !b.text.trim()) continue;

      // Explicit metadata supersession link inside shortlist
      if ((a.item.supersededBy && String(a.item.supersededBy) === b.id) || (b.item.supersedesId && String(b.item.supersedesId) === a.id)) {
        supersededIndices.add(i);
        continue;
      }
      if ((b.item.supersededBy && String(b.item.supersededBy) === a.id) || (a.item.supersedesId && String(a.item.supersedesId) === b.id)) {
        supersededIndices.add(j);
        continue;
      }

      if (!Number.isFinite(a.ts) || !Number.isFinite(b.ts) || a.ts === b.ts) continue;
      const older = a.ts < b.ts ? a : b;
      const newer = a.ts < b.ts ? b : a;
      if (supersededIndices.has(older.idx)) continue;
      if (older.item.superseded === true || newer.item.superseded === true) continue;

      // Never semantically suppress older historical records when query explicitly asks about past/earliest history
      if (temporalBias === 'past' || temporalExtreme === 'earliest') continue;

      // Only run pairwise semantic supersession check when query asks for latest state or newer item carries explicit evolution cues
      const checkPair = temporalBias === 'latest' || (temporalBias !== 'transition' && newer.hasEvoCue && older.item.kind === 'mo_ledger');
      if (!checkPair) continue;

      const pair = revision(older, newer);
      const cVec = pair?.C || {};
      const hasExplicitCorrectionOrSupersede = (cVec.corrected || 0) > 0 || (cVec.superseded || 0) > 0;
      const hasLatestOverride = temporalBias === 'latest'
        && newer.hasEvoCue
        && ((cVec.contradicted || 0) > 0 || (pair.inheritance || 0) >= 0.45);

      if (hasExplicitCorrectionOrSupersede || hasLatestOverride) {
        supersededIndices.add(older.idx);
      }
    }
  }
  return supersededIndices;
}

/**
 * Run bounded Directed Information Inheritance I(Q -> D) + three-state C reranking
 * strictly over the top-K shortlisted candidates (default 20, max 40).
 */
export function applyDirectedInheritanceShortlistRerank(candidates, query, intent = null, opts = {}) {
  const list = Array.isArray(candidates) ? candidates : [];
  const t0 = performance.now();
  const requestedTopN = Number(opts.topN ?? opts.directedInheritanceTopN);
  const topN = Math.min(
    list.length,
    Number.isFinite(requestedTopN) && requestedTopN > 0
      ? Math.max(1, Math.min(MAX_DIRECTED_INHERITANCE_TOP_N, Math.trunc(requestedTopN)))
      : DEFAULT_DIRECTED_INHERITANCE_TOP_N,
  );
  const summary = {
    enabled: true,
    applied: false,
    shortlistCount: topN,
    rescuedCount: 0,
    conflictTaggedCount: 0,
    evolutionTaggedCount: 0,
    pairwiseSupersededCount: 0,
    elapsedMs: 0,
  };
  if (topN === 0 || !String(query || '').trim()) {
    summary.elapsedMs = Number((performance.now() - t0).toFixed(4));
    return { candidates: list, summary };
  }

  const extractedQ = extractInformationUnits(String(query || ''), { maxTextChars: 4000 });
  if (!extractedQ.units.length) {
    summary.elapsedMs = Number((performance.now() - t0).toFixed(4));
    return { candidates: list, summary };
  }

  const needles = collectQueryFocusNeedles(extractedQ);
  const head = list.slice(0, topN);
  const tail = list.slice(topN);

  const temporalBias = intent?.temporalBias || 'none';
  const temporalExtreme = intent?.temporalExtreme || 'none';
  const hasExactSymbols = Boolean(intent?.hasExactSymbols);
  const strongNegationTerms = Array.isArray(intent?.negationTerms)
    ? intent.negationTerms.filter((t) => String(t || '').trim().toLowerCase() !== 'without')
    : [];
  const neutralQueryPropositions = strongNegationTerms.length === 0;
  const selectors = opts.evidencePlan && opts.evidencePlan.route !== 'hybrid' ? compileSelectors(query) : [];
  const actors = opts.evidencePlan && opts.evidencePlan.route !== 'hybrid'
    ? speakerEvidence(query, head) : [];
  const { coverage: scoreCoverage, revision } = compileShortlistScorers(extractedQ, neutralQueryPropositions);
  const pairwiseSupersededSet = detectShortlistPairwiseSuperseded(head, revision, temporalBias, temporalExtreme);
  summary.pairwiseSupersededCount = pairwiseSupersededSet.size;

  // Anchor score = highest base score among active non-stale shortlist candidates
  let anchorScore = 0;
  for (let i = 0; i < head.length; i += 1) {
    const item = head[i];
    if (!item || item.superseded || item.isStale || item.temporalSuperseded || Number(item.stalePenalty || 0) > 0 || String(item.status || '').toLowerCase() === 'superseded' || pairwiseSupersededSet.has(i)) continue;
    const sc = Number(item.score || 0);
    if (Number.isFinite(sc) && sc > anchorScore) anchorScore = sc;
  }

  let anyChanged = false;

  const updatedHead = head.map((item, idx) => {
    if (!item || typeof item !== 'object') return item;
    const rawText = String(item.text || item.hitWindowText || item.snippet || '');
    if (!rawText.trim()) return item;

    const focused = focusCandidateTextForQuery(rawText, needles);
    let covRes;
    if (!focused.matchedAny) {
      covRes = {
        coverage: 0,
        reverseCoverage: 0,
        asymmetry: 0,
        conflictRate: 0,
        C: { contradicted: 0, corrected: 0, superseded: 0, total: 0 },
        effectiveScore: 0,
        symmetricCosine: 0,
        asymmetryRescueGain: 0,
        hasConflicts: false,
        hasSupersessionOrCorrection: false,
        hasPureContradiction: false,
      };
    } else {
      covRes = scoreCoverage(focused.text);
      if (focused.focused && focused.fullLengthScale > 1) {
        const scaledSymCos = Number((covRes.symmetricCosine / Math.sqrt(focused.fullLengthScale)).toFixed(6));
        const rescueGain = Number(Math.max(0, covRes.coverage - scaledSymCos).toFixed(6));
        const reverseApprox = Number(Math.min(1, covRes.coverage / focused.fullLengthScale).toFixed(6));
        covRes = {
          ...covRes,
          symmetricCosine: scaledSymCos,
          asymmetryRescueGain: rescueGain,
          reverseCoverage: reverseApprox,
          asymmetry: Number((covRes.coverage - reverseApprox).toFixed(6)),
        };
      } else if (covRes.coverage > 0) {
        // Approximate reverse coverage cheaply from token ratio when skipReverse=true
        const qTok = Math.max(1, extractedQ.estimatedTokens || 1);
        const dTok = Math.max(1, estimateTokensLite(rawText));
        const revApprox = Math.min(1, (covRes.coverage * qTok) / dTok);
        covRes = {
          ...covRes,
          reverseCoverage: Number(revApprox.toFixed(6)),
          asymmetry: Number((covRes.coverage - revApprox).toFixed(6)),
        };
      }
    }

    const baseScore = Number(item.score || 0);
    const lift = computeDirectedInheritanceLift(covRes, {
      ...opts,
      baseScore,
      anchorScore,
      superseded: Boolean(item.superseded),
      isStale: Boolean(item.isStale),
      stalePenalty: Number(item.stalePenalty || 0),
      temporalSuperseded: Boolean(item.temporalSuperseded),
      status: item.status || '',
      pairwiseSuperseded: pairwiseSupersededSet.has(idx),
      candidateCharLength: rawText.length,
      windowConcentration: focused.windowConcentration,
      onlyGenericHits: Boolean(item.overlap?.onlyGenericHits),
      hasExactSymbols,
      exactSymbolCoverage: Number(item.overlap?.exactSymbolCoverage || 0),
      promotedFromSupersede: Boolean(item.promotedFromSupersede),
      temporalBias,
    });

    if (lift.rescued) summary.rescuedCount += 1;
    if (lift.C.contradicted > 0) summary.conflictTaggedCount += 1;
    if (lift.evolutionAware) summary.evolutionTaggedCount += 1;
    if (lift.applied) anyChanged = true;

    const constraint = opts.evidencePlan?.constrained && !opts.evidencePlan.historical
      ? assessEvidence({units:extractedQ}, focused.text, covRes) : null;
    let adjustment = constraint && !item.promotedFromSupersede
      ? directionalAdjustment(constraint) : 1;
    const selector=checkSelectors(selectors,item);
    if (selector?.conflict && !item.promotedFromSupersede) adjustment *= .4;
    const speaker = actors[idx];
    if (speaker && !item.promotedFromSupersede) {
      // A speaker label may occur in every chunk of a dialogue. Do not
      // promote an unrelated chunk merely because that participant talked.
      if (speaker.self) adjustment *= 1 + .10 * speaker.direct;
    }
    if (item.superseded || item.isStale || item.temporalSuperseded || item.stalePenalty > 0
      || pairwiseSupersededSet.has(idx) || !covRes.coverage || (hasExactSymbols && !item.overlap?.exactSymbolCoverage)) {
      adjustment = Math.min(adjustment,1);
    }
    if (adjustment !== 1) anyChanged = true;
    const nextScore = Number((lift.adjustedScore * adjustment).toFixed(6));
    const nextItem = {
      ...item,
      preInheritanceScore: baseScore,
      // The temporal, graph and relational deltas are rank-only. Directed
      // query coverage is computed on the unmodified document evidence.
      evidenceScore: nextScore,
      score: nextScore,
      ...(speaker ? {speakerSupport:speaker} : {}),
      ...(selector ? {selectorSupport:selector} : {}),
      ...(constraint ? { directedTypedSupport: constraint.support, directedContradiction: constraint.contradiction } : {}),
      directedCoverage: Number(lift.coverage.toFixed(6)),
      directedAsymmetry: Number(lift.asymmetry.toFixed(6)),
      directedRescueGain: Number(lift.asymmetryRescueGain.toFixed(6)),
      directedConflictRate: Number(lift.conflictRate.toFixed(6)),
      directedConflictC: {
        contradicted: Number(lift.C.contradicted.toFixed(6)),
        corrected: Number(lift.C.corrected.toFixed(6)),
        superseded: Number(lift.C.superseded.toFixed(6)),
        total: Number(lift.C.total.toFixed(6)),
      },
      directedLift: Number(lift.delta.toFixed(6)),
      directedState: lift.state,
      ...(lift.rescued ? { directedRescued: true } : {}),
      ...(lift.evolutionAware ? { directedEvolutionAware: true } : {}),
    };
    if (Number.isFinite(item.temporalRankScore)) {
      const tDelta = Number.isFinite(item.temporalConflictDelta) ? item.temporalConflictDelta : 0;
      nextItem.temporalRankScore = Number((nextScore * (1 + tDelta)).toFixed(6));
    }
    return nextItem;
  });

  // Preserve supersession chain invariant: active newer ledger strictly above superseded old item
  // ECHO-4.7-A: skip forced newest>oldest push when temporalExtreme === 'earliest'
  const supMap = opts.supersededMap instanceof Map ? opts.supersededMap : null;
  if (supMap && supMap.size > 0 && temporalExtreme !== 'earliest') {
    const byRowId = new Map();
    for (const item of updatedHead) {
      if (item.kind === 'mo_ledger' && item.rowId != null) byRowId.set(item.rowId, item);
    }
    for (const item of updatedHead) {
      if (item.superseded) {
        const refOldId = item.kind === 'mo_ledger' ? item.rowId : item.cascadedFromMoId;
        const finalNewId = refOldId != null ? resolveSupersedeTarget(supMap, refOldId) : item.supersededBy;
        const newer = finalNewId ? byRowId.get(finalNewId) : null;
        if (newer && newer.score <= item.score) {
          newer.score = Number((item.score * 1.40 + 0.001).toFixed(6));
          if (Number.isFinite(newer.temporalRankScore)) {
            const tDelta = Number.isFinite(newer.temporalConflictDelta) ? newer.temporalConflictDelta : 0;
            newer.temporalRankScore = Number((newer.score * (1 + tDelta)).toFixed(6));
          }
        }
      }
    }
  }

  updatedHead.sort((a, b) => {
    if (Number.isFinite(b.temporalRankScore) && Number.isFinite(a.temporalRankScore)
      && b.temporalRankScore !== a.temporalRankScore) return b.temporalRankScore - a.temporalRankScore;
    if (b.score !== a.score) return b.score - a.score;
    if (a.superseded !== b.superseded) return a.superseded ? 1 : -1;
    return String(a.ptr || '').localeCompare(String(b.ptr || ''));
  });

  summary.applied = anyChanged;
  summary.elapsedMs = Number((performance.now() - t0).toFixed(4));
  return {
    candidates: [...updatedHead, ...tail],
    summary,
  };
}

/**
 * Pack recalled ECHO evidence snippets with Directed Information Inheritance deduplication,
 * atomic contradiction/bitemporal supersession chain preservation, and density efficiency accounting.
 *
 * Toggleable via `disableDirectedInheritance: true` / `enableDirectedInheritance: false` for A0 baseline comparison.
 */
export function packEchoEvidenceWithInheritance(candidates, opts = {}) {
  const list = Array.isArray(candidates) ? candidates : [];
  const enabled = isDirectedInheritanceEnabled(opts);
  const rawBudget = Number(opts.tokenBudget ?? opts.budget);
  const hasBudget = Number.isFinite(rawBudget) && rawBudget > 0;
  const tokenBudget = hasBudget ? Math.max(1, Math.floor(rawBudget)) : Infinity;

  const textOf = (item) => (typeof item === 'string'
    ? item
    : String(item?.text ?? item?.content ?? item?.hitWindowText ?? item?.snippet ?? ''));
  const combinedBefore = list.map(textOf).filter(Boolean).join('\n');
  const densityBeforeInfo = computeInformationDensity(combinedBefore);
  const tokensBefore = list.reduce((sum, item) => sum + estimateTokensLite(textOf(item)), 0);

  if (list.length === 0) {
    return {
      enabled,
      kept: [],
      folded: [],
      droppedByBudget: [],
      supersessionChains: [],
      stats: {
        inputCount: 0,
        keptCount: 0,
        foldedCount: 0,
        droppedByBudgetCount: 0,
        conflictLinks: 0,
        atomicChainsPreserved: 0,
        tokensBefore: 0,
        tokensAfter: 0,
        tokensSaved: 0,
        densityBefore: 0,
        densityAfter: 0,
        densityGain: 1,
      },
    };
  }

  // A0 baseline mode: preserve input order without inheritance folding
  if (!enabled) {
    const kept = [];
    const droppedByBudget = [];
    let usedTokens = 0;
    for (const item of list) {
      const tok = estimateTokensLite(textOf(item));
      if (usedTokens + tok <= tokenBudget || kept.length === 0 && !hasBudget) {
        kept.push(item);
        usedTokens += tok;
      } else {
        droppedByBudget.push(item);
      }
    }
    const combinedAfter = kept.map(textOf).filter(Boolean).join('\n');
    const densityAfterInfo = computeInformationDensity(combinedAfter);
    const densityGain = densityBeforeInfo.density > 0
      ? Number((densityAfterInfo.density / densityBeforeInfo.density).toFixed(6))
      : 1;
    return {
      enabled: false,
      kept,
      folded: [],
      droppedByBudget,
      supersessionChains: [],
      stats: {
        inputCount: list.length,
        keptCount: kept.length,
        foldedCount: 0,
        droppedByBudgetCount: droppedByBudget.length,
        conflictLinks: 0,
        atomicChainsPreserved: 0,
        tokensBefore,
        tokensAfter: usedTokens,
        tokensSaved: Math.max(0, tokensBefore - usedTokens),
        densityBefore: densityBeforeInfo.density,
        densityAfter: densityAfterInfo.density,
        densityGain,
      },
    };
  }

  const dedup = deduplicateContextByInheritance(list, {
    threshold: opts.threshold ?? opts.dedupThreshold ?? 0.85,
    equalWeights: opts.equalWeights === true,
  });

  // Group linked contradiction / supersession chains into atomic units so budget packing
  // NEVER splits a conflict or supersession pair in half.
  const idToItem = new Map();
  const idOrder = new Map();
  dedup.kept.forEach((item, idx) => {
    idToItem.set(item.id, item);
    idOrder.set(item.id, idx);
  });

  const itemIdentitySet = (item) => {
    const ids = new Set();
    if (item && typeof item === 'object') {
      for (const v of [item.id, item.ptr, item.key, item.rowId, item.moId, item.ref]) {
        if (v !== undefined && v !== null && String(v).trim()) ids.add(String(v).trim());
      }
    }
    return ids;
  };
  const pointsToAny = (val, idSet) => (Array.isArray(val) ? val : val == null ? [] : [val])
    .some((x) => idSet.has(String(x).trim()));
  const hasExplicitPairLink = (oldItem, newItem) => {
    const oldIds = itemIdentitySet(oldItem);
    const newIds = itemIdentitySet(newItem);
    return pointsToAny(oldItem?.supersededBy, newIds)
      || pointsToAny(newItem?.supersedesId ?? newItem?.supersedesIds ?? newItem?.supersedes, oldIds)
      || pointsToAny(oldItem?.conflictWithIds, newIds)
      || pointsToAny(newItem?.conflictWithIds, oldIds);
  };

  const adjacency = new Map();
  for (const chain of dedup.supersessionChains) {
    if (!idToItem.has(chain.oldId) || !idToItem.has(chain.newId)) continue;
    const oldItem = idToItem.get(chain.oldId);
    const newItem = idToItem.get(chain.newId);
    const hasSemanticConflict = Number(chain.semanticC?.total || 0) > 0
      || (Array.isArray(chain.conflicts) && chain.conflicts.some((c) => c && c.reason !== 'explicit_bitemporal_metadata'));
    const hasExplicitLink = hasExplicitPairLink(oldItem, newItem);
    if (!hasSemanticConflict && !hasExplicitLink) continue;
    if (!adjacency.has(chain.oldId)) adjacency.set(chain.oldId, new Set());
    if (!adjacency.has(chain.newId)) adjacency.set(chain.newId, new Set());
    adjacency.get(chain.oldId).add(chain.newId);
    adjacency.get(chain.newId).add(chain.oldId);
  }

  const visited = new Set();
  const atomicGroups = [];
  for (const item of dedup.kept) {
    if (visited.has(item.id)) continue;
    const queue = [item.id];
    visited.add(item.id);
    const members = [];
    while (queue.length > 0) {
      const curId = queue.shift();
      const curItem = idToItem.get(curId);
      if (curItem) members.push(curItem);
      const peers = adjacency.get(curId);
      if (peers) {
        for (const p of peers) {
          if (!visited.has(p)) {
            visited.add(p);
            queue.push(p);
          }
        }
      }
    }
    members.sort((a, b) => (idOrder.get(a.id) ?? 0) - (idOrder.get(b.id) ?? 0));
    const groupTokens = members.reduce((sum, m) => sum + estimateTokensLite(textOf(m)), 0);
    const firstOrder = Math.min(...members.map((m) => idOrder.get(m.id) ?? 0));
    atomicGroups.push({
      members,
      tokens: groupTokens,
      isConflictChain: members.length > 1,
      firstOrder,
    });
  }
  atomicGroups.sort((a, b) => a.firstOrder - b.firstOrder);

  const kept = [];
  const droppedByBudget = [];
  let usedTokens = 0;
  let atomicChainsPreserved = 0;

  for (const group of atomicGroups) {
    if (usedTokens + group.tokens <= tokenBudget) {
      for (const m of group.members) kept.push(m);
      usedTokens += group.tokens;
      if (group.isConflictChain) atomicChainsPreserved += 1;
    } else {
      for (const m of group.members) droppedByBudget.push(m);
    }
  }

  const combinedAfter = kept.map(textOf).filter(Boolean).join('\n');
  const densityAfterInfo = computeInformationDensity(combinedAfter);
  const densityGain = densityBeforeInfo.density > 0
    ? Number((densityAfterInfo.density / densityBeforeInfo.density).toFixed(6))
    : 1;

  return {
    enabled: true,
    kept,
    folded: dedup.folded,
    droppedByBudget,
    supersessionChains: dedup.supersessionChains,
    stats: {
      inputCount: list.length,
      keptCount: kept.length,
      foldedCount: dedup.folded.length,
      droppedByBudgetCount: droppedByBudget.length,
      conflictLinks: dedup.supersessionChains.length,
      atomicChainsPreserved,
      tokensBefore,
      tokensAfter: usedTokens,
      tokensSaved: Math.max(0, tokensBefore - usedTokens),
      densityBefore: densityBeforeInfo.density,
      densityAfter: densityAfterInfo.density,
      densityGain,
    },
  };
}

function isHopfieldWithoutVector(candidate) {
  return candidate.isHopfieldOnly === true
    || (Array.isArray(candidate.channels) && candidate.channels.includes('hopfield')
      && !candidate.channels.includes('vector'));
}

// Use provenance on surviving evidence. Channel metadata describes pre-fusion
// retrieval and must never decide how a surviving candidate is scored.
function effectiveCragGeometry(candidates, fallback) {
  return candidates?.find(c => c && !c.superseded && !isHopfieldWithoutVector(c) && c.geometry)?.geometry ?? fallback;
}

export const CRAG_STATES = Object.freeze({
  ANSWER: 'ANSWER',
  NEEDS_VERIFICATION: 'NEEDS_VERIFICATION',
  ABSTAIN_NO_EVIDENCE: 'ABSTAIN_NO_EVIDENCE',
  CONFLICT_UNRESOLVED: 'CONFLICT_UNRESOLVED',
});

function pickDefinedValue(...vals) {
  for (const v of vals) {
    if (v !== undefined && v !== null && v !== '') return v;
  }
  return null;
}

function extractFourTimeMeta(cand) {
  if (!cand || typeof cand !== 'object') {
    return {
      eventTime: { validFrom: null, validUntil: null },
      utteredAt: null,
      knownAt: null,
      governanceVersion: null,
    };
  }
  const validFrom = pickDefinedValue(cand.validFrom, cand.validFromMs, cand.valid_from_ms, cand.eventTime, cand.eventAt, cand.t);
  const validUntil = pickDefinedValue(cand.validUntil, cand.validUntilMs, cand.valid_until_ms, cand.validTo);
  const utteredAt = pickDefinedValue(cand.utteredAt, cand.utteredAtMs, cand.uttered_at_ms, cand.t, cand.eventAt);
  const knownAt = pickDefinedValue(cand.knownAt, cand.knownAtMs, cand.recordedAt, cand.recordedAtMs, cand.recorded_at_ms, cand.t);
  const rawGov = pickDefinedValue(cand.governanceVersion, cand.governance_version);
  const governanceVersion = rawGov !== null ? rawGov : 1;
  return {
    eventTime: { validFrom, validUntil },
    utteredAt,
    knownAt,
    governanceVersion,
  };
}

function normalizeConflictSourceId(raw) {
  if (raw === undefined || raw === null) return null;
  const s = String(raw).trim();
  return s ? s : null;
}

function lookupConflictCandidate(ref, sourceId, candByScopedKey, candByKey) {
  if (ref === undefined || ref === null || ref === '') return null;
  const key = String(ref);
  const normSrc = sourceId ? String(sourceId).trim().toLowerCase() : '';
  if (normSrc && candByScopedKey) {
    const scopedHits = candByScopedKey.get(`${normSrc}\u0000${key}`);
    if (Array.isArray(scopedHits) && scopedHits.length === 1) return scopedHits[0];
    return null;
  }
  const globalHits = candByKey.get(key);
  if (Array.isArray(globalHits)) {
    return globalHits.length === 1 ? globalHits[0] : null;
  }
  return globalHits || null;
}

function normalizeConflictMember(rawMember, fallbackSourceId, fallbackSccId, candByScopedKey, candByKey) {
  if (!rawMember || typeof rawMember !== 'object') return null;
  const declaredSource = normalizeConflictSourceId(
    rawMember.echoSourceId ?? rawMember.sourceId ?? rawMember.scope ?? fallbackSourceId,
  );
  const cand = lookupConflictCandidate(rawMember.ptr, declaredSource, candByScopedKey, candByKey)
    || lookupConflictCandidate(rawMember.id ?? rawMember.key, declaredSource, candByScopedKey, candByKey)
    || null;
  const echoSourceId = declaredSource
    ?? normalizeConflictSourceId(cand?.echoSourceId ?? cand?.sourceId ?? cand?.scope)
    ?? null;
  const ptr = rawMember.ptr ?? cand?.ptr ?? null;
  const id = rawMember.id ?? rawMember.key ?? cand?.id ?? cand?.key ?? null;
  const sccId = rawMember.sccId ?? fallbackSccId ?? null;
  const mergedForTime = cand ? { ...cand, ...rawMember } : rawMember;
  return {
    ptr,
    id,
    echoSourceId,
    sccId,
    fourTime: extractFourTimeMeta(mergedForTime),
  };
}

function normalizeConflictEntry(raw, candByScopedKey, candByKey) {
  if (!raw || typeof raw !== 'object') return null;
  const rawSourceId = normalizeConflictSourceId(raw.echoSourceId ?? raw.sourceId ?? raw.scope);
  const sccId = raw.sccId ?? raw.cycleId ?? null;
  const reason = String(raw.reason || 'mutually_exclusive_unresolved');
  const claimKey = raw.claimKey ?? null;

  // P1-07: Full adapter supporting both `items: [...]` (from resolveBitemporal / SCC cycles) and `left/right/a/b`
  if (Array.isArray(raw.items) && raw.items.length > 0) {
    const members = raw.items
      .map((item) => normalizeConflictMember(item, rawSourceId, sccId, candByScopedKey, candByKey))
      .filter(Boolean);
    if (members.length === 0) return null;
    const first = members[0] || null;
    const second = members[1] || null;
    const entrySourceId = rawSourceId ?? first?.echoSourceId ?? second?.echoSourceId ?? null;
    return {
      ptrA: first?.ptr ?? null,
      ptrB: second?.ptr ?? null,
      idA: first?.id ?? null,
      idB: second?.id ?? null,
      echoSourceId: entrySourceId,
      sccId,
      ...(claimKey !== null ? { claimKey } : {}),
      reason,
      items: members,
      fourTimeA: first ? first.fourTime : extractFourTimeMeta(null),
      fourTimeB: second ? second.fourTime : extractFourTimeMeta(null),
    };
  }

  const srcA = normalizeConflictSourceId(raw.echoSourceIdA ?? raw.sourceIdA ?? raw.a?.echoSourceId ?? raw.left?.echoSourceId ?? rawSourceId);
  const srcB = normalizeConflictSourceId(raw.echoSourceIdB ?? raw.sourceIdB ?? raw.b?.echoSourceId ?? raw.right?.echoSourceId ?? rawSourceId);
  const candA = raw.a || raw.left
    || lookupConflictCandidate(raw.idA, srcA, candByScopedKey, candByKey)
    || lookupConflictCandidate(raw.ptrA ?? raw.leftPtr, srcA, candByScopedKey, candByKey);
  const candB = raw.b || raw.right
    || lookupConflictCandidate(raw.idB, srcB, candByScopedKey, candByKey)
    || lookupConflictCandidate(raw.ptrB ?? raw.rightPtr, srcB, candByScopedKey, candByKey);

  const memberA = normalizeConflictMember({
    ...(candA || {}),
    ...(raw.metaA || {}),
    ptr: raw.ptrA ?? candA?.ptr ?? raw.leftPtr ?? null,
    id: raw.idA ?? candA?.id ?? candA?.key ?? null,
    echoSourceId: srcA ?? candA?.echoSourceId ?? candA?.sourceId ?? null,
    sccId: raw.sccIdA ?? sccId,
  }, rawSourceId, sccId, candByScopedKey, candByKey);

  const hasB = Boolean(candB || raw.ptrB != null || raw.idB != null || raw.rightPtr != null || raw.metaB);
  const memberB = hasB ? normalizeConflictMember({
    ...(candB || {}),
    ...(raw.metaB || {}),
    ptr: raw.ptrB ?? candB?.ptr ?? raw.rightPtr ?? null,
    id: raw.idB ?? candB?.id ?? candB?.key ?? null,
    echoSourceId: srcB ?? candB?.echoSourceId ?? candB?.sourceId ?? null,
    sccId: raw.sccIdB ?? sccId,
  }, rawSourceId, sccId, candByScopedKey, candByKey) : null;

  const members = [memberA, memberB].filter((m) => m && (m.ptr !== null || m.id !== null));
  const entrySourceId = rawSourceId ?? memberA?.echoSourceId ?? memberB?.echoSourceId ?? null;
  return {
    ptrA: memberA?.ptr ?? null,
    ptrB: memberB?.ptr ?? null,
    idA: memberA?.id ?? null,
    idB: memberB?.id ?? null,
    echoSourceId: entrySourceId,
    sccId,
    ...(claimKey !== null ? { claimKey } : {}),
    reason,
    items: members,
    fourTimeA: memberA ? memberA.fourTime : extractFourTimeMeta(null),
    fourTimeB: memberB ? memberB.fourTime : extractFourTimeMeta(null),
  };
}

function resolveBitemporalEvidencePool(candidates, opts = {}) {
  const list = Array.isArray(candidates) ? candidates : [];
  if (opts.bitemporalResolution && typeof opts.bitemporalResolution === 'object') {
    if (opts.bitemporalResolution.failed === true) {
      return {
        active: true,
        failed: true,
        state: null,
        evidence: [],
        conflicts: [],
        error: String(opts.bitemporalResolution.error || 'bitemporal_resolution_failed'),
        resolution: opts.bitemporalResolution,
      };
    }
    const evidence = Array.isArray(opts.bitemporalResolution.evidence)
      ? opts.bitemporalResolution.evidence
      : list;
    return {
      active: true,
      failed: false,
      state: opts.bitemporalResolution.state ?? null,
      evidence,
      conflicts: Array.isArray(opts.bitemporalResolution.conflicts) ? opts.bitemporalResolution.conflicts : [],
      error: null,
      resolution: opts.bitemporalResolution,
    };
  }

  if (opts.bitemporalCut) {
    const resolver = typeof opts.bitemporalResolver === 'function'
      ? opts.bitemporalResolver
      : resolveBitemporalOptional;
    if (typeof resolver !== 'function') {
      return {
        active: true,
        failed: true,
        state: null,
        evidence: [],
        conflicts: [],
        error: 'bitemporal_resolver_unavailable',
        resolution: null,
      };
    }
    try {
      const res = resolver(list, Array.isArray(opts.bitemporalEdges) ? opts.bitemporalEdges : [], opts.bitemporalCut);
      if (!res || typeof res !== 'object') {
        throw new Error('invalid_bitemporal_resolution_result');
      }
      return {
        active: true,
        failed: false,
        state: res.state || null,
        evidence: Array.isArray(res.evidence) ? res.evidence : [],
        conflicts: Array.isArray(res.conflicts) ? res.conflicts : [],
        error: null,
        resolution: res,
      };
    } catch (err) {
      return {
        active: true,
        failed: true,
        state: null,
        evidence: [],
        conflicts: [],
        error: String(err?.message || err || 'bitemporal_resolution_threw'),
        resolution: null,
      };
    }
  }

  return {
    active: false,
    failed: false,
    state: null,
    evidence: list,
    conflicts: [],
    error: null,
    resolution: null,
  };
}

function detectUnresolvedConflicts(candidates, opts = {}) {
  const list = Array.isArray(candidates) ? candidates : [];
  const candByScopedKey = new Map();
  const candByKey = new Map();
  const pushMap = (map, k, item) => {
    let bucket = map.get(k);
    if (!bucket) { bucket = []; map.set(k, bucket); }
    if (!bucket.includes(item)) bucket.push(item);
  };
  for (const c of list) {
    if (!c || typeof c !== 'object') continue;
    const normSrc = String(c.echoSourceId ?? c.sourceId ?? c.scope ?? '').trim().toLowerCase();
    for (const k of [c.id, c.key, c.ptr]) {
      if (k === undefined || k === null || k === '') continue;
      const ks = String(k);
      if (normSrc) pushMap(candByScopedKey, `${normSrc}\u0000${ks}`, c);
      pushMap(candByKey, ks, c);
    }
  }

  const out = [];
  const seen = new Set();
  const pushConflict = (entry) => {
    const norm = normalizeConflictEntry(entry, candByScopedKey, candByKey);
    if (!norm) return;
    const entrySrc = String(norm.echoSourceId ?? '').trim().toLowerCase();
    const memberTokens = Array.isArray(norm.items) && norm.items.length > 0
      ? norm.items
        .map((m) => `${String(m.echoSourceId ?? entrySrc).trim().toLowerCase()}#${String(m.ptr ?? m.id ?? '')}`)
        .sort()
      : [
        `${entrySrc}#${String(norm.ptrA ?? norm.idA ?? '')}`,
        `${entrySrc}#${String(norm.ptrB ?? norm.idB ?? '')}`,
      ].sort();
    const key = `${entrySrc}|${String(norm.sccId ?? '')}|${memberTokens.join('|')}`;
    if (seen.has(key)) return;
    seen.add(key);
    out.push(norm);
  };

  // 1. Explicit unresolved conflicts or pre-computed bitemporalResolution
  if (Array.isArray(opts.unresolvedConflicts)) {
    for (const item of opts.unresolvedConflicts) pushConflict(item);
  }
  if (Array.isArray(opts.conflicts)) {
    for (const item of opts.conflicts) pushConflict(item);
  }
  if (opts.bitemporalResolution?.state === CRAG_STATES.CONFLICT_UNRESOLVED
    && Array.isArray(opts.bitemporalResolution.conflicts)) {
    for (const item of opts.bitemporalResolution.conflicts) pushConflict(item);
  }

  const bitemporalState = opts.bitemporalResolution?.state ?? null;

  // 2. Candidate-level unresolved mutual-exclusion flags (same scope, both active / not superseded)
  for (let i = 0; i < list.length; i += 1) {
    const c = list[i];
    if (!c || c.superseded) continue;
    if (c.conflictState === CRAG_STATES.CONFLICT_UNRESOLVED || c.unresolvedConflict === true) {
      const peers = Array.isArray(c.unresolvedConflictWith)
        ? c.unresolvedConflictWith
        : (Array.isArray(c.conflictWithIds) ? c.conflictWithIds : (c.conflictPeer ? [c.conflictPeer] : []));
      if (peers.length === 0) {
        pushConflict({ a: c, b: null, reason: c.conflictReason || 'candidate_marked_unresolved_conflict' });
      } else {
        const sidA = normalizeConflictSourceId(c.echoSourceId ?? c.sourceId ?? c.scope);
        for (const pRef of peers) {
          const peer = lookupConflictCandidate(pRef, sidA, candByScopedKey, candByKey);
          if (peer && peer.superseded) continue;
          const sidB = normalizeConflictSourceId(peer?.echoSourceId ?? peer?.sourceId ?? peer?.scope);
          if (peer && sidA && sidB && sidA.toLowerCase() !== sidB.toLowerCase()) continue;
          pushConflict({
            a: c,
            b: peer,
            ptrB: peer?.ptr ?? null,
            idB: peer?.id ?? String(pRef),
            echoSourceId: sidA ?? sidB ?? null,
            reason: c.conflictReason || 'same_scope_active_mutual_exclusion',
          });
        }
      }
    }
  }

  return { conflicts: out, bitemporalState };
}

function finalizeCragResult(payload, cragState, conflicts = []) {
  return {
    ...payload,
    decision: payload.verdict,
    cragState,
    conflicts,
  };
}

// ── CRAG 四态自纠偏门控（ANSWER / NEEDS_VERIFICATION / ABSTAIN_NO_EVIDENCE / CONFLICT_UNRESOLVED）──
// 同时严格保留旧版三态字段 `verdict` / `decision`: 'high' | 'ambiguous' | 'abstain' 向后兼容。
export function evaluateCragGate({
  query,
  intent = classifyQueryIntent(query),
  candidates = [],
  channels = {},
  evidenceRoute: policy = 'hybrid',
  geometry: geometryFallback,
  rerankerApplied = false,
  thresholds = {},
  k = RRF_K,
  temporalSpec = null,
  unresolvedConflicts,
  conflicts: explicitConflicts,
  bitemporalCut,
  bitemporalEdges,
  bitemporalResolution,
  bitemporalResolver,
}) {
  const th = Object.assign({}, DEFAULT_CRAG_THRESHOLDS, thresholds || {});

  // P0-09: Resolve (v, tau, g) bitemporal slice FIRST to produce the single filtered visible evidence pool.
  const bitemp = resolveBitemporalEvidencePool(candidates, {
    bitemporalCut,
    bitemporalEdges,
    bitemporalResolution,
    bitemporalResolver,
  });

  if (bitemp.failed) {
    const locks = {
      oovLock: false,
      geometryZLock: false,
      rerankLock: false,
      bitemporalErrorLock: true,
      bitemporalError: bitemp.error,
      topZScore: null,
      geometryMode: 'raw',
    };
    return finalizeCragResult({
      verdict: 'ambiguous',
      confidence: 0,
      abstained: false,
      abstainReason: null,
      needsVerification: true,
      verificationHint: `双时态切片解析异常，已拒绝强答并降级为人工核验：${bitemp.error}`,
      locks,
      bitemporalDiagnostics: {
        active: true,
        failed: true,
        error: bitemp.error,
      },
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
    }, CRAG_STATES.NEEDS_VERIFICATION, []);
  }

  const effectiveCandidates = bitemp.active ? bitemp.evidence : (Array.isArray(candidates) ? candidates : []);

  const geometry = effectiveCragGeometry(effectiveCandidates, geometryFallback);
  const geometryFor = c => c?.geometry ?? geometryFallback ?? geometry;
  const soft = geometryFor(effectiveCandidates?.[0])?.mode === 'softwhite';
  const rawVectorCandidates = effectiveCandidates.filter((candidate) =>
    !candidate?.superseded
    && !isHopfieldWithoutVector(candidate)
    && (Number.isFinite(candidate?.vectorScore)
      || (Array.isArray(candidate?.channels) && candidate.channels.includes('vector') && Number.isFinite(candidate?.rawScore))),
  );
  const rawVectorStats = computeChannelSharpness(rawVectorCandidates.map((candidate) => candidate.vectorScore ?? candidate.rawScore));
  const rawVectorZByCandidate = new Map(rawVectorCandidates.map((candidate, index) => [candidate, rawVectorStats.candidateZScores[index]]));
  const rawVectorCalibrationAvailable = rawVectorCandidates.length >= 3;
  const locks = { oovLock: false, geometryZLock: false, rerankLock: false,
    topZScore: null, geometryMode: soft ? 'softwhite' : 'raw' };
  function zFor(c) {
    if (!c || c.superseded || isHopfieldWithoutVector(c)) return null;
    const g = geometryFor(c);
    if (g?.mode !== 'softwhite') return null;
    if (Number.isFinite(c.zScore)) return c.zScore;
    if (Number.isFinite(c.vectorScore) && Number.isFinite(g.noiseMean) && g.noiseStd > 0) {
      return computeZScore(c.vectorScore, g);
    }
    return null;
  }
  for (const c of effectiveCandidates) {
    const z = zFor(c);
    if (z !== null && (locks.topZScore === null || z > locks.topZScore)) locks.topZScore = z;
  }

  const conflictCheck = detectUnresolvedConflicts(effectiveCandidates, {
    unresolvedConflicts,
    conflicts: explicitConflicts,
    bitemporalResolution: bitemp.resolution,
  });

  if (conflictCheck.conflicts.length > 0 || conflictCheck.bitemporalState === CRAG_STATES.CONFLICT_UNRESOLVED) {
    locks.conflictLock = true;
    const top1 = effectiveCandidates?.[0] || null;
    return finalizeCragResult({
      verdict: 'abstain',
      confidence: 0,
      abstained: true,
      abstainReason: `检测到 ${Math.max(1, conflictCheck.conflicts.length)} 组同作用域未决冲突，已拒绝强答并透传冲突门牌与四时间元数据`,
      needsVerification: true,
      verificationHint: '存在同作用域同有效时间的互斥证据且缺乏唯一合法废止决议，请人工核对冲突双方门牌。',
      locks,
      signals: {
        top1Score: Number(top1?.score || 0),
        top1Norm: 0,
        lexicalCoverage: Number(top1?.overlap?.lexicalCoverage || 0),
        exactSymbolCoverage: Number(top1?.overlap?.exactSymbolCoverage || 0),
        vectorCosine: null,
        rerankScore: null,
        margin: 0,
        multiChannelHits: 0,
        top1Superseded: Boolean(top1?.superseded),
        unresolvedConflictCount: conflictCheck.conflicts.length,
      },
    }, CRAG_STATES.CONFLICT_UNRESOLVED, conflictCheck.conflicts);
  }

  if (!effectiveCandidates || effectiveCandidates.length === 0 || conflictCheck.bitemporalState === CRAG_STATES.ABSTAIN_NO_EVIDENCE) {
    return finalizeCragResult({
      verdict: 'abstain',
      confidence: 0,
      abstained: true,
      abstainReason: conflictCheck.bitemporalState === CRAG_STATES.ABSTAIN_NO_EVIDENCE || bitemp.active
        ? '当前双时态 (v, τ, g) 切片内无可见原文证据，已弃权不强推'
        : '三路检索均未命中任何相关记忆证据（零召回），已弃权不强推',
      needsVerification: false,
      verificationHint: null,
      locks,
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
    }, CRAG_STATES.ABSTAIN_NO_EVIDENCE, []);
  }

  const top1 = effectiveCandidates[0];
  const top2 = effectiveCandidates.length > 1 ? effectiveCandidates[1] : null;
  const maxTheoreticalRrf = 1 / (k + 1);
  const top1Norm = Math.min(1.5, top1.score / maxTheoreticalRrf);
  // Explicit L0 results can reach the kernel without a hybrid overlap record.
  const overlap = top1.overlap ?? (top1.category && top1.text
    ? evaluateTextOverlap(top1.text, intent, extractQueryUnits(query, intent)) : null);
  const lexicalCoverage = Number(overlap?.lexicalCoverage ?? 0);
  const weightedLexicalCoverage = Number(overlap?.weightedLexicalCoverage ?? lexicalCoverage);
  const onlyGenericHits = Boolean(overlap?.onlyGenericHits);
  const exactSymbolCoverage = Number(overlap?.exactSymbolCoverage ?? 0);
  const vectorCosine = soft ? top1.vectorScore ?? null : top1.rawScore ?? top1.vectorScore ?? null;
  const rawVectorZ = rawVectorZByCandidate.get(top1) ?? null;
  const verifiedRerank = top1.reranked === true || (top1.reranked !== false && rerankerApplied === true);
  const rerankProb = verifiedRerank && Number.isFinite(top1.rerankProb) && top1.rerankProb >= 0 && top1.rerankProb <= 1
    ? top1.rerankProb : null;
  const rerankScore = rerankProb ?? (Number.isFinite(top1.rerankScore) ? top1.rerankScore : null);
  const topZ = zFor(top1);
  const highVector = soft ? topZ !== null && topZ >= th.highZMin
    : rawVectorCalibrationAvailable ? rawVectorZ !== null && rawVectorZ >= th.highZMin
      : vectorCosine !== null && vectorCosine >= th.highVectorMin;
  const margin = top2 && top1.score > 0
    ? Math.max(0, (top1.score - top2.score) / top1.score)
    : 1;
  const rawChannels = Array.isArray(top1.channels) ? top1.channels : [];
  // CRAG 铁律 3/4：hopfield 派生自 vector，不计入独立多路共振也不给 confidence 托底加分
  const nonHopfieldChannels = rawChannels.filter((c) => c !== 'hopfield');
  const multiChannelHits = nonHopfieldChannels.length > 0 ? nonHopfieldChannels.length : 1;
  const top1Superseded = Boolean(top1.superseded);
  const top1BridgeHit = Boolean(top1.bridgedVia && top1.bridgedVia.length > 0);
  const softMultichannelSupport = !verifiedRerank
    && nonHopfieldChannels.length >= 2
    && !top1Superseded
    && (exactSymbolCoverage >= 0.5 || extractQueryDomainTerms(query, intent).length > 0 || Boolean(top1.temporalBoost > 0))
    && (lexicalCoverage >= 0.12
      || exactSymbolCoverage >= 0.5
      || Boolean(top1.temporalBoost > 0)
      || (top1BridgeHit && weightedLexicalCoverage >= 0.05));
  const top1PromotedLedger = Boolean(
    top1.kind === 'mo_ledger'
    && !top1.superseded
    && !onlyGenericHits
    && (top1.promotedFromSupersede || lexicalCoverage >= 0.22 || exactSymbolCoverage >= 0.5),
  );

  // 综合信心分 [0, 1]（使用去泛词加权覆盖率防止泛化问句靠通用词虚高）
  const lexPart = weightedLexicalCoverage;
  const symPart = intent.hasExactSymbols ? exactSymbolCoverage : weightedLexicalCoverage;
  const vecPart = soft || rawVectorCalibrationAvailable
    ? Math.max(0, Math.min(1, ((soft ? topZ : rawVectorZ) ?? 0) / th.highZMin))
    : Math.max(0, Math.min(1, vectorCosine));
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
  } else if (top1PromotedLedger) {
    confidence = Math.max(confidence + 0.22, 0.52);
  } else if (top1.kind === 'mo_ledger' && (lexicalCoverage >= 0.35 || exactSymbolCoverage >= 0.5)) {
    confidence += 0.12;
  } else if (top1BridgeHit && (weightedLexicalCoverage >= 0.12 || lexicalCoverage >= 0.16)) {
    // v3.2.0：取消 top1BridgeHit 无条件 0.45 托底，仅在 2-hop 命中具备实质属性词重合时温和加分
    confidence = Math.min(1, confidence + 0.16);
  }
  confidence = Number(Math.max(0, Math.min(1, confidence)).toFixed(4));

  // v3.2.0 / v4.5.0 CRAG OOV 专词覆盖率硬锁计算（单调保真：先用 4.4 基线 domainTerms 评估；
  // 仅当基线触发 OOV 硬锁且存在独立语义向量/时序切点/同源别名锚点时，才执行框架词剥离二次挽救，
  // 数学上严禁将原本 high/ambiguous 的结果反杀为 abstain！）
  const domainTerms = extractQueryDomainTerms(query, intent);
  const scopedAliasMap = extractScopedAliases(effectiveCandidates.slice(0, 6));
  let usedScopedAlias = false;
  const matchesTermWithScopedAlias = (dt, lowText, cand) => {
    if (matchesDomainTerm(dt, lowText)) return true;
    if (dt.kind !== 'zh_domain' && dt.kind !== 'en_domain') return false;
    const srcKey = cand?.echoSourceId || cand?.sourceId || (cand?.session ? `session:${String(cand.session)}` : '__default__');
    const srcAliases = scopedAliasMap.get(srcKey);
    if (!srcAliases) return false;
    const peers = srcAliases.get(dt.low);
    if (!peers) return false;
    for (const peer of peers) {
      const pLow = String(peer).toLowerCase();
      if (pLow && pLow !== dt.low && lowText.includes(pLow)) {
        usedScopedAlias = true;
        return true;
      }
    }
    return false;
  };
  let top3DomainBestCov = 1;
  let top3DomainMinMissing = 0;
  let inheritedDomainMatches = 0;
  const top3UnionMatchedSet = new Set();
  if (domainTerms.length >= 2) {
    top3DomainBestCov = 0;
    top3DomainMinMissing = domainTerms.length;
    for (const cand of effectiveCandidates.slice(0, 3)) {
      if (!cand) continue;
      const low = String(cand.text || cand.snippet || '').toLowerCase();
      let matched = 0;
      const canJoinUnion = !cand.superseded && !isHopfieldWithoutVector(cand);
      for (const dt of domainTerms) {
        if (matchesTermWithScopedAlias(dt, low, cand)) {
          matched += 1;
          if (canJoinUnion) top3UnionMatchedSet.add(dt.low);
        }
      }
      // A live, verified replacement may have dropped the subject in prose.
      // The old subject is only a locator. A value, negation or identifier
      // from the predecessor must never pass the evidence gate by inheritance.
      if (policy !== 'hybrid' && cand.kind === 'mo_ledger' && cand.authority === 'ledger_active'
          && !cand.superseded && cand.promotedFromSupersede && cand.promotedFromText
          && !intent.hasNegation && intent.temporalBias !== 'past' && matched > 0) {
        const before = String(cand.promotedFromText).toLowerCase();
        const locators = domainTerms.filter(dt => dt.kind === 'zh_domain' || dt.kind === 'en_domain');
        const extra = locators.filter(dt => !matchesDomainTerm(dt, low) && matchesDomainTerm(dt, before));
        inheritedDomainMatches = Math.max(inheritedDomainMatches, extra.length);
        matched += extra.length;
        for (const dt of extra) top3UnionMatchedSet.add(dt.low);
      }
      const cov = matched / domainTerms.length;
      const missing = domainTerms.length - matched;
      if (cov > top3DomainBestCov) top3DomainBestCov = cov;
      if (missing < top3DomainMinMissing) top3DomainMinMissing = missing;
    }
  }
  const top3UnionMatchedCount = top3UnionMatchedSet.size;
  const top3UnionDomainCov = domainTerms.length >= 2 ? top3UnionMatchedCount / domainTerms.length : 1;

  const hasSemanticVectorChannel = effectiveCandidates.slice(0, 3).some((c) => {
    if (!c || c.superseded || isHopfieldWithoutVector(c)) return false;
    const ch = Array.isArray(c.channels) ? c.channels : [];
    const rawVec = Number(c.rawScore ?? c.vectorScore ?? 0);
    return ch.includes('vector') && Number.isFinite(rawVec) && rawVec >= 0.50;
  });
  const hasTemporalOrdinalCut = Boolean(temporalSpec?.ordinalAnchor);
  const hasIndependentAnchorForRescue = hasSemanticVectorChannel || hasTemporalOrdinalCut || usedScopedAlias;

  const signals = {
    top1Score: top1.score,
    top1Norm: Number(top1Norm.toFixed(4)),
    lexicalCoverage: Number(lexicalCoverage.toFixed(4)),
    weightedLexicalCoverage: Number(weightedLexicalCoverage.toFixed(4)),
    onlyGenericHits,
    exactSymbolCoverage: Number(exactSymbolCoverage.toFixed(4)),
    domainTermCount: domainTerms.length,
    inheritedDomainMatches,
    top3DomainCoverage: Number(top3DomainBestCov.toFixed(4)),
    top3DomainMissing: top3DomainMinMissing,
    vectorCosine: vectorCosine !== null ? Number(vectorCosine.toFixed(4)) : null,
    vectorZScore: rawVectorZ !== null ? Number(rawVectorZ.toFixed(4)) : null,
    rerankScore: rerankScore !== null ? Number(rerankScore.toFixed(4)) : null,
    margin: Number(margin.toFixed(4)),
    multiChannelHits,
    top1Superseded,
    top1BridgeHit,
  };

  // Only a Cross-Encoder probability can release the OOV lock.
  const strongSymbol = intent.hasExactSymbols && exactSymbolCoverage >= 0.99
    && (intent.strongSymbols ?? intent.exactSymbols ?? []).some((sym) =>
      !isBareNumericTerm(sym) && (/[0-9._:/\\-]/u.test(sym) || /^[A-Z]{3,}$/u.test(sym)
        || ((String(sym).match(/[A-Z]/gu) || []).length >= 3 && /[a-z]/u.test(sym)))
      && String(top1.text || top1.snippet || '').toLowerCase().includes(String(sym).toLowerCase()));
  // Only the retrieved, verified bridge evidence can release this lock. A quote
  // in user text alone is insufficient.
  const verifiedQuotedBridge = top1BridgeHit && /["“”‘’「」『』]/u.test(String(query || ''));
  const isMultiHopOrEvolution = MULTIHOP_REL_RE.test(String(query || '')) || MULTI_SESSION_AGG_RE.test(String(query || ''));

  // 单调二次框架词剥离校验（仅在具备独立语义向量/时序切点/同源别名锚点，或纯中文长口语问句 FTS 命中核心非泛实体时计算；
  // 绝不放行英文/代码符号/短 OOV 探测/无关闲聊）
  const isLongColloquialZhFts = !intent.hasExactSymbols
    && !top1Superseded
    && !onlyGenericHits
    && !isHopfieldWithoutVector(top1)
    && Array.from(String(query || '').trim()).length >= 14
    && nonHopfieldChannels.some((c) => c === 'fts' || c === 'ledger')
    && domainTerms.length >= 2
    && domainTerms.every((dt) => dt.kind === 'zh_domain');
  const statusEnumStripped = hasMultiChoiceStatusEnum(query);
  let calibratedTerms = [];
  let calBestCov = 0;
  let calMinMissing = Infinity;
  let calUnionMatchedCount = 0;
  let calUnionDomainCov = 0;
  let calibratedTermCount = 0;
  let framingCalibratedRescue = false;
  if ((hasIndependentAnchorForRescue || isLongColloquialZhFts) && domainTerms.length >= 2) {
    calibratedTerms = extractQueryDomainTerms(query, intent, { stripFraming: true });
    calibratedTermCount = calibratedTerms.length;
    if (calibratedTerms.length >= 1 && calibratedTerms.length < domainTerms.length) {
      calMinMissing = calibratedTerms.length;
      const calUnionSet = new Set();
      let hasNonGenericHit = false;
      for (const cand of effectiveCandidates.slice(0, 3)) {
        if (!cand || cand.superseded || isHopfieldWithoutVector(cand)) continue;
        const low = String(cand.text || cand.snippet || '').toLowerCase();
        let matched = 0;
        for (const dt of calibratedTerms) {
          if (matchesTermWithScopedAlias(dt, low, cand)) {
            matched += 1;
            calUnionSet.add(dt.low);
          }
        }
        if (matched > 0 && !cand.overlap?.onlyGenericHits) hasNonGenericHit = true;
        const cov = matched / calibratedTerms.length;
        const missing = calibratedTerms.length - matched;
        if (cov > calBestCov) calBestCov = cov;
        if (missing < calMinMissing) calMinMissing = missing;
      }
      calUnionMatchedCount = calUnionSet.size;
      calUnionDomainCov = calUnionMatchedCount / calibratedTerms.length;
      if (hasNonGenericHit) {
        if (hasIndependentAnchorForRescue) {
          if (calibratedTerms.length === 1) {
            // Multi-choice status enum stripping down to 1 entity must never unlock rescue alone.
            framingCalibratedRescue = !statusEnumStripped && calBestCov >= 0.99;
          } else {
            framingCalibratedRescue = (calBestCov >= 0.35 || calMinMissing < 2)
              || (isMultiHopOrEvolution && effectiveCandidates.length >= 2 && calBestCov > 0 && calUnionMatchedCount >= 2 && calUnionDomainCov >= 0.50);
          }
        } else if (isLongColloquialZhFts && !statusEnumStripped) {
          // Strict FTS-only pure Chinese colloquial rescue:
          // requires the stripped core entity(ies) to genuinely hit in top-3 (calBestCov >= 0.50 for >=2 terms, 1.0 for 1 term)
          framingCalibratedRescue = calibratedTerms.length === 1
            ? calBestCov >= 0.99
            : calBestCov >= 0.50;
        }
      }
    }
  }

  const allowCalibratedCov = calibratedTermCount > 0 && !(statusEnumStripped && calibratedTermCount === 1);
  const effectiveCalibratedCov = allowCalibratedCov ? calBestCov : top3DomainBestCov;
  const queryHasZhDomain = domainTerms.some((dt) => dt.kind === 'zh_domain') || /[\u4e00-\u9fff]/u.test(String(query || ''));
  const queryHasEnOrSymDomain = domainTerms.some((dt) => dt.kind === 'en_domain' || dt.kind === 'symbol') || /[a-zA-Z]{3,}/.test(String(query || ''));
  const calibratedCrossChannelSupport = effectiveCandidates.slice(0, 3).some((candidate) => {
    if (!candidate || candidate.superseded || isHopfieldWithoutVector(candidate)) return false;
    const channels = new Set((Array.isArray(candidate?.channels) ? candidate.channels : [])
      .filter((name) => name === 'fts' || name === 'vector' || name === 'ledger'));
    const overlap = candidate?.overlap;
    const weightedLex = Number(overlap?.weightedLexicalCoverage ?? overlap?.lexicalCoverage ?? 0);
    const channelZScores = candidate?.channelZScores || {};
    const sharpIndependentChannel = Array.from(channels).some((name) => Number(channelZScores[name]) >= 1.5);
    if (channels.size >= 2 && weightedLex >= 0.22 && !overlap?.onlyGenericHits && sharpIndependentChannel) {
      return true;
    }
    const rawVec = Number(candidate?.rawScore ?? candidate?.vectorScore ?? 0);
    if (channels.has('fts') && channels.has('vector') && !overlap?.onlyGenericHits) {
      if (weightedLex >= 0.25 && rawVec >= 0.54 && (effectiveCalibratedCov >= 0.20 || (calibratedTermCount === 0 && domainTerms.length <= 2))) {
        return true;
      }
      if (rawVec >= 0.58 && weightedLex >= 0.12 && effectiveCalibratedCov >= 0.35) {
        return true;
      }
    }
    // v4.5.1: Read-only proposalVectorScore endorsement (strict per-candidate self-anchor;
    // never borrows top3DomainBestCov across candidates and never unlocks hasSemanticVectorChannel).
    const proposalVec = Number(candidate?.proposalVectorScore);
    if (
      !channels.has('vector')
      && channels.has('fts')
      && !overlap?.onlyGenericHits
      && !(candidate?.selectorSupport?.conflict > 0)
      && Number.isFinite(proposalVec)
      && proposalVec >= 0.60
      && weightedLex >= 0.24
    ) {
      const candLow = String(candidate.text || candidate.snippet || '').toLowerCase();
      let candDomainMatched = 0;
      let candZhEntityMatched = 0;
      for (const dt of domainTerms) {
        if (matchesTermWithScopedAlias(dt, candLow, candidate)) {
          candDomainMatched += 1;
          if (dt.kind === 'zh_domain' && Array.from(dt.term).length >= 2) {
            candZhEntityMatched += 1;
          }
        }
      }
      const candDomainCov = domainTerms.length > 0 ? candDomainMatched / domainTerms.length : 1;
      const hasEnSelfAnchor = Number(overlap?.exactAsciiMatched ?? 0) >= 1 || Number(overlap?.exactSymbolCoverage ?? 0) > 0;
      const hasZhSelfAnchor = candZhEntityMatched >= 1;
      const hasSelfAnchor = (queryHasZhDomain && !queryHasEnOrSymDomain)
        ? hasZhSelfAnchor
        : (queryHasEnOrSymDomain && !queryHasZhDomain)
          ? hasEnSelfAnchor
          : (hasEnSelfAnchor || hasZhSelfAnchor);
      const meetsLargeQueryFloor = domainTerms.length < 4 || candDomainMatched >= 2 || weightedLex >= 0.35;
      if (hasSelfAnchor && candDomainCov >= 0.25 && meetsLargeQueryFloor) {
        return true;
      }
    }
    return false;
  });
  const multiHopUnionDomainSupport = hasIndependentAnchorForRescue
    && isMultiHopOrEvolution
    && effectiveCandidates.length >= 2
    && top3DomainBestCov > 0
    && top3UnionMatchedCount >= 2
    && top3UnionDomainCov >= 0.50
    && effectiveCandidates.slice(0, 3).some((c) => c && !c.superseded && !isHopfieldWithoutVector(c) && !c.overlap?.onlyGenericHits);
  const hybridDensePoolDualSupport = Boolean(
    hasIndependentAnchorForRescue
    && !top1Superseded
    && !isHopfieldWithoutVector(top1)
    && !onlyGenericHits
    && nonHopfieldChannels.includes('fts')
    && nonHopfieldChannels.includes('vector')
    && (vectorCosine ?? 0) >= 0.58
    && (weightedLexicalCoverage >= 0.10 || lexicalCoverage >= 0.10)
    && (hasTemporalOrdinalCut || effectiveCandidates.length >= 12)
    && ((effectiveCalibratedCov >= 0.35 && !(statusEnumStripped && calibratedTermCount === 1))
      || (domainTerms.length === 1 && top3DomainBestCov >= 0.99)),
  );
  const top1ProposalVec = Number(top1?.proposalVectorScore);
  let proposalDensePoolDualSupport = false;
  if (
    !hybridDensePoolDualSupport
    && !top1Superseded
    && !isHopfieldWithoutVector(top1)
    && !onlyGenericHits
    && !(top1?.selectorSupport?.conflict > 0)
    && nonHopfieldChannels.includes('fts')
    && !nonHopfieldChannels.includes('vector')
    && Number.isFinite(top1ProposalVec)
    && top1ProposalVec >= 0.60
    && (weightedLexicalCoverage >= 0.10 || lexicalCoverage >= 0.10)
    && (hasTemporalOrdinalCut || effectiveCandidates.length >= 12)
  ) {
    const top1CalTerms = calibratedTerms.length > 0
      ? calibratedTerms
      : extractQueryDomainTerms(query, intent, { stripFraming: true });
    if (top1CalTerms.length >= 2) {
      const top1Low = String(top1.text || top1.snippet || '').toLowerCase();
      let top1CalMatched = 0;
      let top1ZhMatched = 0;
      for (const dt of top1CalTerms) {
        if (matchesTermWithScopedAlias(dt, top1Low, top1)) {
          top1CalMatched += 1;
          if (dt.kind === 'zh_domain' && Array.from(dt.term).length >= 2) top1ZhMatched += 1;
        }
      }
      const top1CalCov = top1CalMatched / top1CalTerms.length;
      const top1EnAnchor = Number(overlap?.exactAsciiMatched ?? 0) >= 1 || Number(overlap?.exactSymbolCoverage ?? 0) > 0;
      const top1SelfAnchor = (queryHasZhDomain && !queryHasEnOrSymDomain)
        ? top1ZhMatched >= 1
        : (queryHasEnOrSymDomain && !queryHasZhDomain)
          ? top1EnAnchor
          : (top1EnAnchor || top1ZhMatched >= 1);
      if (top1SelfAnchor && top1CalMatched >= 2 && top1CalCov >= 0.50) {
        proposalDensePoolDualSupport = true;
      }
    }
  }
  const densePoolDualEntitySupport = hybridDensePoolDualSupport || proposalDensePoolDualSupport;
  const effectiveSoftMultichannelSupport = softMultichannelSupport || densePoolDualEntitySupport;

  // S2 Root-Cause 1 fix (decoupled literal term gate):
  //   Allow semantic paraphrase / distributed multi-hop / multi-fragment proofs whose non-Hopfield
  //   Top-6 already holds verified same-source evidence consensus, while strictly preserving the OOV
  //   hard-lock for: negation/conflict/bitemporal queries, Hopfield-only candidates, pure missing
  //   exact-symbol probes, and zero-anchor OOV queries (D07 refusal & LoCoMo Cat-5 non-regression).
  const top1SrcId = top1.echoSourceId ?? top1.sourceId ?? null;
  const canEvalOovRelief = !top1Superseded
    && !isHopfieldWithoutVector(top1)
    && !intent.hasNegation
    && !bitemp.active
    && conflictCheck.conflicts.length === 0
    && !(intent.hasExactSymbols && exactSymbolCoverage === 0)
    && domainTerms.length >= 2;
  let top6DistributedUnionSupport = false;
  let semanticParaphraseConsensus = false;
  if (canEvalOovRelief) {
    const top6SameSrc = effectiveCandidates.slice(0, 6).filter((c) => {
      if (!c || c.superseded || isHopfieldWithoutVector(c)) return false;
      const cSrc = c.echoSourceId ?? c.sourceId ?? null;
      return !top1SrcId || !cSrc || cSrc === top1SrcId;
    });
    const activeTermList = calibratedTerms.length >= 2 ? calibratedTerms : domainTerms;
    const unionMatched = new Set();
    let groundedDocs = 0;
    let strongVecDocs = 0;
    let top1AnchorMatched = false;
    for (let idx = 0; idx < top6SameSrc.length; idx += 1) {
      const c = top6SameSrc[idx];
      const ch = Array.isArray(c.channels) ? c.channels : [];
      const hasFts = ch.includes('fts') || ch.includes('ledger');
      const rawVec = Number(c.rawScore ?? c.vectorScore ?? 0);
      const hasVec = ch.includes('vector') && Number.isFinite(rawVec) && rawVec >= 0.48;
      if (hasVec && rawVec >= 0.56) strongVecDocs += 1;
      if (!hasFts && !hasVec) continue;
      const low = String(c.text || c.snippet || '').toLowerCase();
      let docHits = 0;
      for (const dt of activeTermList) {
        if (matchesTermWithScopedAlias(dt, low, c)) {
          unionMatched.add(dt.low);
          docHits += 1;
        }
      }
      if (docHits > 0 && !c.overlap?.onlyGenericHits) groundedDocs += 1;
      if (idx === 0 && c === top1 && (docHits > 0 || (c.overlap?.exactSymbolCoverage ?? 0) > 0)) {
        top1AnchorMatched = true;
      }
    }
    const unionCov = activeTermList.length > 0 ? unionMatched.size / activeTermList.length : 0;
    top6DistributedUnionSupport = top1AnchorMatched
      && groundedDocs >= 2
      && unionMatched.size >= 2
      && unionCov >= 0.45;
    const top1HasVec = nonHopfieldChannels.includes('vector');
    const top1RawVec = Number(top1.rawScore ?? top1.vectorScore ?? 0);
    const top1Z = rawVectorZ !== null ? rawVectorZ : (soft ? topZ : null);
    semanticParaphraseConsensus = top1AnchorMatched
      && top1HasVec
      && !onlyGenericHits
      && Number.isFinite(top1RawVec)
      && top1RawVec >= 0.58
      && (top1Z === null || top1Z >= Math.max(1.5, th.abstainZMin))
      && strongVecDocs >= 2
      && (nonHopfieldChannels.includes('fts') || unionCov >= 0.25 || top3DomainBestCov >= 0.20);
  }

  const baseOovLock = domainTerms.length >= 2 && top3DomainBestCov < 0.35 && top3DomainMinMissing >= 2
    && !(rerankProb >= 0.85 && !isHopfieldWithoutVector(top1))
    && !strongSymbol && !verifiedQuotedBridge && !calibratedCrossChannelSupport
    && !multiHopUnionDomainSupport && !densePoolDualEntitySupport
    && !top6DistributedUnionSupport && !semanticParaphraseConsensus;
  locks.oovLock = baseOovLock && !framingCalibratedRescue;
  locks.rerankLock = !strongSymbol && verifiedRerank && Number.isFinite(rerankScore) && rerankScore < 0.10;
  locks.geometryZLock = soft && !strongSymbol && (locks.topZScore ?? -Infinity) < th.abstainZMin
    && (onlyGenericHits || weightedLexicalCoverage < th.minLexicalForKeep)
    && !(rerankProb >= th.highRerankMin)
    && !(densePoolDualEntitySupport && (locks.topZScore ?? -Infinity) >= 1.2);
  const strongest=effectiveCandidates.slice(0,5);
  const conflictSelectors = policy!=='hybrid' && !top1PromotedLedger && !top1BridgeHit
    && strongest.some(c=>c.selectorSupport?.conflict>0)
    && !strongest.some(c=>c.selectorSupport?.matched>0 && !c.selectorSupport.conflict);
  if (conflictSelectors && top1.selectorSupport?.conflict>0) {
    return finalizeCragResult({
      verdict:'abstain',confidence:Math.min(.24,confidence),abstained:true,
      abstainReason:'候选只提到了不同的版本、序号或带单位的数值',
      needsVerification:false,verificationHint:null,signals:{...signals,selectorMismatch:true},locks,
    },CRAG_STATES.ABSTAIN_NO_EVIDENCE,[]);
  }
  if (policy !== 'hybrid' && !top1PromotedLedger && !top1BridgeHit
      && top1.speakerSupport && !effectiveCandidates.slice(0,3).some(c=>c.authority==='ledger_active')
      && conflictingSpeaker(effectiveCandidates.slice(0,5).map(c=>c.speakerSupport))) {
    return finalizeCragResult({
      verdict: 'abstain', confidence: Math.min(.24, confidence), abstained: true,
      abstainReason: '对话主题相符，但相关陈述属于另一位说话人',
      needsVerification: false, verificationHint: null, signals: {...signals, speakerMismatch:true}, locks,
    }, CRAG_STATES.ABSTAIN_NO_EVIDENCE, []);
  }
  if (policy !== 'hybrid' && domainTerms.length === 0 && !intent.hasExactSymbols
      && !top1BridgeHit && !top1PromotedLedger && !intent.hasTemporal
      && weightedLexicalCoverage < th.genericSingleChannelMinWeightedLex
      && !(nonHopfieldChannels.length >= 2 && !onlyGenericHits && weightedLexicalCoverage >= 0.22 && (vectorCosine ?? 0) >= 0.54)
      && !(verifiedRerank && rerankProb >= th.highRerankMin)) {
    return finalizeCragResult({
      verdict: 'abstain', confidence: Math.min(.24, confidence), abstained: true,
      abstainReason: '没有可定位的主题词，原文也未充分支持问题',
      needsVerification: false, verificationHint: null, signals, locks,
    }, CRAG_STATES.ABSTAIN_NO_EVIDENCE, []);
  }
  if (locks.oovLock) {
    return finalizeCragResult({
      verdict: 'abstain',
      confidence: Math.min(confidence, 0.22),
      abstained: true,
      abstainReason: `CRAG OOV 专词覆盖率硬锁触发：查询含 ${domainTerms.length} 个领域专词，Top-3 覆盖率 ${(top3DomainBestCov * 100).toFixed(1)}% (<35%) 且缺失 ${top3DomainMinMissing} 项，已强制弃权`,
      needsVerification: false,
      verificationHint: null,
      signals, locks,
    }, CRAG_STATES.ABSTAIN_NO_EVIDENCE, []);
  }

  if (locks.geometryZLock || locks.rerankLock) {
    return finalizeCragResult({ verdict: 'abstain', confidence: Math.min(confidence, 0.22), abstained: true,
      abstainReason: locks.rerankLock ? 'CRAG 精排概率低于 0.10' : 'CRAG Z-score 与词面证据不足',
      needsVerification: false, verificationHint: null, signals, locks }, CRAG_STATES.ABSTAIN_NO_EVIDENCE, []);
  }

  // 1. 判定 abstain（宁缺毋滥，阻断低重叠/全泛词噪音强推；同时检查 Top-3 防止单条噪声占住 Top-1 导致误弃权）
  const hasStrongTop3Support = effectiveCandidates.slice(1, 3).some((c) => {
    if (!c || c.superseded) return false;
    const cLex = c.overlap && c.overlap.weightedLexicalCoverage !== undefined
      ? Number(c.overlap.weightedLexicalCoverage)
      : Number(c.overlap?.lexicalCoverage || 0);
    const cSym = Number(c.overlap?.exactSymbolCoverage || 0);
    if (c.overlap && c.overlap.onlyGenericHits) return false;
    if (c.kind === 'mo_ledger' && (c.promotedFromSupersede || cLex >= 0.26 || cSym >= 0.5)) return true;
    if (intent.hasExactSymbols && cSym >= 0.5 && cLex >= 0.25) return true;
    // Secondary hits can come from a different source and geometry than Top-1.
    if (isHopfieldWithoutVector(c)) return false;
    if (geometryFor(c)?.mode === 'softwhite') return (zFor(c) ?? -Infinity) >= th.abstainZMin;
    const score = c.rawScore ?? c.vectorScore;
    if (rawVectorCalibrationAvailable && rawVectorZByCandidate.has(c)) {
      return rawVectorZByCandidate.get(c) >= th.abstainZMin && (cLex >= 0.12 || rawVectorZByCandidate.get(c) >= th.highZMin);
    }
    return score >= 0.52 && (cLex >= 0.12 || score >= 0.60);
  });

  const top1CalEntityMatch = Boolean(
    framingCalibratedRescue
    && isLongColloquialZhFts
    && !onlyGenericHits
    && !top1Superseded
    && calibratedTerms.length > 0
    && (() => {
      const tLow = String(top1.text || top1.snippet || '').toLowerCase();
      const matched = calibratedTerms.filter((dt) => matchesTermWithScopedAlias(dt, tLow, top1)).length;
      return matched >= 1 && (matched / calibratedTerms.length) >= 0.50;
    })(),
  );
  const noLexical = weightedLexicalCoverage < th.minLexicalForKeep && !top1PromotedLedger && !top1BridgeHit && !top1CalEntityMatch;
  const zeroLexical = lexicalCoverage === 0 && exactSymbolCoverage === 0 && !top1PromotedLedger && !top1BridgeHit;
  const effectiveVecMin = zeroLexical ? Math.max(th.abstainVectorMin, 0.62) : th.abstainVectorMin;
  const noStrongVector = soft ? locks.topZScore < th.abstainZMin
    : rawVectorCalibrationAvailable && rawVectorZByCandidate.has(top1)
      ? rawVectorZ < th.abstainZMin
      : vectorCosine === null || vectorCosine < effectiveVecMin;
  const noStrongRerank = rerankScore === null || rerankScore < th.abstainRerankMin;

  if (noLexical && noStrongVector && noStrongRerank && !hasStrongTop3Support && !effectiveSoftMultichannelSupport) {
    return finalizeCragResult({
      verdict: 'abstain',
      confidence,
      abstained: true,
      abstainReason: 'Top-1 候选去泛词重叠过低且无足够语义/精排证据支撑，触发 CRAG 弃权（避免强推噪音）',
      needsVerification: false,
      verificationHint: null,
      signals, locks,
    }, CRAG_STATES.ABSTAIN_NO_EVIDENCE, []);
  }

  // 全泛词问句护栏（如“日志报错了怎么处理”“配置修改后界面加载慢怎么办”）：零专有实体且无高语义/精排支撑 → 果断弃权
  if (
    onlyGenericHits
    && !top1PromotedLedger
    && !top1BridgeHit
    && !hasStrongTop3Support
    && !effectiveSoftMultichannelSupport
    && !highVector
    && (rerankScore === null || rerankScore < th.highRerankMin)
  ) {
    return finalizeCragResult({
      verdict: 'abstain',
      confidence: Math.min(confidence, 0.24),
      abstained: true,
      abstainReason: '查询仅触发通用开发泛词且缺乏专有实体与高语义区分度，触发 CRAG 宁缺毋滥弃权',
      needsVerification: false,
      verificationHint: null,
      signals, locks,
    }, CRAG_STATES.ABSTAIN_NO_EVIDENCE, []);
  }

  if (
    intent.hasExactSymbols
    && exactSymbolCoverage === 0
    && !top1PromotedLedger
    && !top1BridgeHit
    && !hasStrongTop3Support
    && weightedLexicalCoverage < 0.30
    && !highVector
    && (rerankScore === null || rerankScore < th.highRerankMin)
  ) {
    return finalizeCragResult({
      verdict: 'abstain',
      confidence,
      abstained: true,
      abstainReason: '查询包含精确符号（' + intent.exactSymbols.slice(0, 3).join(', ') + '），但候选均未命中该符号且语义支撑不足，已弃权',
      needsVerification: false,
      verificationHint: null,
      signals, locks,
    }, CRAG_STATES.ABSTAIN_NO_EVIDENCE, []);
  }

  if (confidence < th.abstainConfidence && !hasStrongTop3Support && !effectiveSoftMultichannelSupport && !(top1CalEntityMatch && top1Norm >= 0.50)) {
    return finalizeCragResult({
      verdict: 'abstain',
      confidence,
      abstained: true,
      abstainReason: '综合证据置信度（' + confidence + '）低于弃权阈值（' + th.abstainConfidence + '），已弃权',
      needsVerification: false,
      verificationHint: null,
      signals, locks,
    }, CRAG_STATES.ABSTAIN_NO_EVIDENCE, []);
  }

  if (policy!=='hybrid' && !top1PromotedLedger && !top1BridgeHit) {
    const speakers=strongest.map(c=>c.speakerSupport).filter(Boolean);
    const direct=Math.max(0,...speakers.map(s=>s.direct));
    const rival=Math.max(0,...speakers.map(s=>s.competing));
    if (conflictSelectors || top1.selectorSupport?.conflict || (rival>=.4 && rival>direct)) {
      return finalizeCragResult({
        verdict:'ambiguous',confidence:Math.min(.49,confidence),abstained:false,abstainReason:null,
        needsVerification:true,verificationHint:rival>direct?'需核实是哪位说话人的陈述':'需核实原文中的版本、序号或数量',
        signals:{...signals,needsAttributionCheck:true},locks,
      },CRAG_STATES.NEEDS_VERIFICATION,[]);
    }
  }
  // 2. 判定 high（高置信直出 -> ANSWER）
  const strongExactHit = intent.hasExactSymbols && exactSymbolCoverage >= 0.5 && lexicalCoverage >= 0.35;
  const strongMultiChannel = multiChannelHits >= 2 && (lexicalCoverage >= 0.45
    || (soft || rawVectorCalibrationAvailable ? highVector : vectorCosine >= 0.62));
  const strongSingleChannel = lexicalCoverage >= th.highLexicalMin
    || highVector
    || (rerankScore !== null && rerankScore >= th.highRerankMin);

  const confidenceHigh = confidence >= th.highConfidence && (!soft || weightedLexicalCoverage >= th.minLexicalForKeep);
  if (!top1Superseded && (strongExactHit || strongMultiChannel || strongSingleChannel || confidenceHigh)) {
    // A missing witness can downgrade a result but a match never promotes it.
    // A semantic neighbour, a repeated question or the wrong event clock
    // cannot become an assertion just by receiving several high scores.
    const required = policy === 'hybrid' ? null : answerRequirement(query, top1);
    // ECHO-4.7-C Part 1: Read-only epistemic slot-witness hint attached on high/ambiguous verdicts
    // (never alters verdict / decision / confidence / abstained / cragState / locks!)
    if (required?.state === 'missing') {
      const res = finalizeCragResult({
        verdict:'ambiguous', confidence:Math.min(.49,confidence), abstained:false,
        abstainReason:null, needsVerification:true,
        verificationHint:'找到了相关主题，尚未核实问题所要求的具体值。请打开原文。',
        signals:{...signals,missingAnswerKind:required.kind}, locks,
      }, CRAG_STATES.NEEDS_VERIFICATION, []);
      const eh = computeEpistemicHint(query, res, effectiveCandidates);
      if (eh) res.epistemicHint = eh;
      return res;
    }
    const highRes = finalizeCragResult({
      verdict: 'high',
      confidence,
      abstained: false,
      abstainReason: null,
      needsVerification: false,
      verificationHint: null,
      signals, locks,
    }, CRAG_STATES.ANSWER, []);
    const highEh = computeEpistemicHint(query, highRes, effectiveCandidates);
    if (highEh) highRes.epistemicHint = highEh;
    return highRes;
  }

  // 3. 判定 ambiguous（弱相关或仅剩已废止旧结论 -> NEEDS_VERIFICATION）
  const verificationHint = top1Superseded
    ? '最接近的历史记录已被双时态废止链标记为失效（validUntil=' + (top1.validUntil || 'unknown') + '），建议核实最新状态。'
    : '命中证据相关度中等（confidence=' + confidence + '），建议打开原门牌核实上下文或补充精确关键词。';

  const ambRes = finalizeCragResult({
    verdict: 'ambiguous',
    confidence,
    abstained: false,
    abstainReason: null,
    needsVerification: true,
    verificationHint,
    signals, locks,
  }, CRAG_STATES.NEEDS_VERIFICATION, []);
  const ambEh = computeEpistemicHint(query, ambRes, effectiveCandidates);
  if (ambEh) ambRes.epistemicHint = ambEh;
  return ambRes;
}

// ── 默认关闭的轻量派生线索层（derivedClueLayer，RFC §3.3）────────────────────────
// 铁律：认识卡/派生线索只作门牌候选路由提示，绝不替代原文交付；必须经 ECHO 按门牌取回原文。

function estimateRoughTokens(text) {
  const s = String(text || '');
  if (!s) return 0;
  let cjk = 0;
  let other = 0;
  for (let i = 0; i < s.length; i += 1) {
    const c = s.charCodeAt(i);
    if (c >= 0x4e00 && c <= 0x9fff) cjk += 1;
    else other += 1;
  }
  return Math.ceil(cjk * 0.65 + other * 0.28);
}

function cluePassesTimeCut(clue, cut = {}) {
  const vMs = cut.validAtMs != null && Number.isFinite(Number(cut.validAtMs)) ? Number(cut.validAtMs) : null;
  const kMs = cut.knownAtMs != null && Number.isFinite(Number(cut.knownAtMs)) ? Number(cut.knownAtMs) : null;
  const gVer = cut.governanceVersion != null && Number.isFinite(Number(cut.governanceVersion)) ? Number(cut.governanceVersion) : null;

  const toMs = (x) => {
    if (x == null) return null;
    if (typeof x === 'number' && Number.isFinite(x)) return x;
    const p = Date.parse(String(x));
    return Number.isFinite(p) ? p : null;
  };

  if (kMs !== null) {
    const known = toMs(clue.knownAt ?? clue.known_at ?? clue.updated_at);
    if (known !== null && known > kMs) return false;
  }
  if (gVer !== null) {
    const gv = Number(clue.governanceVersion ?? clue.governance_version ?? 1);
    if (Number.isFinite(gv) && gv > gVer) return false;
  }
  if (vMs !== null) {
    const vf = toMs(clue.validFrom ?? clue.valid_from);
    const vu = toMs(clue.validUntil ?? clue.valid_until);
    if (vf !== null && vf > vMs) return false;
    if (vu !== null && vMs >= vu) return false;
  }
  return true;
}

function loadBeliefCardClues(clueDb, limit = 128) {
  if (!clueDb || typeof clueDb.prepare !== 'function') return [];
  if (!tableExists(clueDb, 'belief_cards')) return [];
  try {
    const rows = clueDb.prepare(
      "SELECT card_id, topic, scope, updated_at, evidence_ptrs, status FROM belief_cards WHERE status = 'active' ORDER BY updated_at DESC LIMIT ?"
    ).all(limit);
    const out = [];
    for (const r of rows) {
      let ptrs = [];
      try {
        const parsed = JSON.parse(String(r.evidence_ptrs || '[]'));
        if (Array.isArray(parsed)) ptrs = parsed.map((p) => String(p || '').trim()).filter(Boolean);
      } catch {}
      if (ptrs.length === 0) continue;
      out.push({
        clueId: `card:${r.card_id}`,
        cardId: String(r.card_id),
        queryTerms: [String(r.topic || ''), String(r.scope || '')].filter(Boolean),
        evidencePtrs: ptrs,
        validFrom: null,
        validUntil: null,
        utteredAt: r.updated_at || null,
        knownAt: r.updated_at || null,
        cardVersion: 1,
        governanceVersion: 1,
        contentHash: null,
      });
    }
    return out;
  } catch {
    return [];
  }
}

function resolveOriginalByPtrOnDb(db, rawPtr, opts = {}) {
  const ptr = String(rawPtr || '').trim();
  if (!ptr || !db || typeof db.prepare !== 'function') return null;

  // 1. Ledger pointer: 墨:<row_id>
  const moMatch = /^墨:([1-9]\d{0,11})$/.exec(ptr);
  if (moMatch && tableExists(db, 'mo_ledger')) {
    const rowId = Number(moMatch[1]);
    try {
      const row = db.prepare('SELECT row_id, t, type, text, ref FROM mo_ledger WHERE row_id = ?').get(rowId);
      if (!row || !row.text) return null;
      return {
        key: `mo:${row.row_id}`,
        kind: 'mo_ledger',
        ptr: `墨:${row.row_id}`,
        rowId: Number(row.row_id),
        ledgerType: row.type || null,
        ref: row.ref || null,
        t: row.t || null,
        text: String(row.text),
        snippet: String(row.text).slice(0, 280),
        echoSourceId: 'mo',
        session: 'mo_ledger',
        seq: Number(row.row_id),
      };
    } catch {
      return null;
    }
  }

  // 2. Log/v4log pointer: <ns>:<session>#seq=<seq>
  const parsed = parseExactScopedPtr(ptr);
  if (!parsed || !tableExists(db, 'echo_words')) return null;
  try {
    const hasSources = tableExists(db, 'echo_index_sources');
    let row = null;
    if (hasSources) {
      const rows = db.prepare(
        'SELECT w.echo_source_id, w.word_ord, w.t, w.session, w.ws, w.seq, w.text, s.namespace' +
        ' FROM echo_words w JOIN echo_index_sources s ON s.echo_source_id = w.echo_source_id' +
        ' WHERE LOWER(s.namespace) = ? AND LOWER(w.session) = ? AND w.seq = ? LIMIT 4'
      ).all(parsed.namespace.toLowerCase(), parsed.session.toLowerCase(), parsed.seq);
      const filtered = opts.echoSourceId
        ? rows.filter((r) => String(r.echo_source_id) === String(opts.echoSourceId))
        : rows;
      const distinctSids = new Set(filtered.map((r) => String(r.echo_source_id)));
      // Fail-closed on cross-source ambiguity
      if (distinctSids.size === 1) row = filtered[0];
    } else {
      const rows = db.prepare(
        'SELECT echo_source_id, word_ord, t, session, ws, seq, text FROM echo_words WHERE LOWER(session) = ? AND seq = ? LIMIT 4'
      ).all(parsed.session.toLowerCase(), parsed.seq);
      const filtered = opts.echoSourceId
        ? rows.filter((r) => String(r.echo_source_id) === String(opts.echoSourceId))
        : rows;
      const distinctSids = new Set(filtered.map((r) => String(r.echo_source_id)));
      if (distinctSids.size === 1) row = filtered[0];
    }
    if (!row || !row.text) return null;
    const ns = row.namespace || parsed.namespace || 'log';
    const canonicalPtr = makePtr(ns, row.session, row.seq);
    return {
      key: `${row.echo_source_id}:w:${row.word_ord}`,
      kind: 'word',
      ptr: canonicalPtr,
      echoSourceId: String(row.echo_source_id),
      namespace: ns,
      wordOrd: Number(row.word_ord),
      session: String(row.session || ''),
      seq: Number(row.seq || 0),
      t: row.t || null,
      text: String(row.text),
      snippet: String(row.text).slice(0, 280),
      ws: row.ws || null,
    };
  } catch {
    return null;
  }
}

/**
 * 可选轻派生线索层（默认关闭，RFC §3.3）：
 *   认识卡/只读线索召回 -> 按规范门牌回源 ECHO 取回原文 -> 返回原文候选与节流诊断。
 *   绝不把派生线索摘要正文作为交付内容，仅输出 ECHO 真实原文。
 */
export function resolveDerivedClueLayer(dbOrStore, query, opts = {}) {
  const db = dbOrStore ? unwrapDb(dbOrStore) : null;
  const rawQuery = String(query || '').trim();
  const intent = opts.intent || classifyQueryIntent(rawQuery);
  const units = extractQueryUnits(rawQuery, intent);
  const maxCluePtrs = Number.isInteger(opts.maxCluePtrs) && opts.maxCluePtrs > 0 ? opts.maxCluePtrs : 24;
  const clueDb = opts.clueDb || opts.graphDb || db;

  const rawClues = [];
  if (Array.isArray(opts.derivedClues)) {
    for (const c of opts.derivedClues) {
      if (c && typeof c === 'object') rawClues.push(c);
    }
  }
  if (clueDb && opts.readBeliefCards !== false) {
    for (const c of loadBeliefCardClues(clueDb)) rawClues.push(c);
  }

  const timeCut = {
    validAtMs: opts.validAtMs ?? opts.bitemporalCut?.validAt ?? null,
    knownAtMs: opts.knownAtMs ?? opts.bitemporalCut?.knownAt ?? null,
    governanceVersion: opts.governanceVersion ?? opts.bitemporalCut?.governanceVersion ?? null,
  };

  const qLow = rawQuery.toLowerCase();
  const qTokens = [
    ...(intent.exactSymbols || []).map((s) => s.toLowerCase()),
    ...(units.asciiWords || []),
    ...(units.zhBigrams || []),
  ];

  const matchedClues = [];
  for (const clue of rawClues) {
    if (!cluePassesTimeCut(clue, timeCut)) continue;
    const ptrs = Array.isArray(clue.evidencePtrs) ? clue.evidencePtrs.map((p) => String(p || '').trim()).filter(Boolean) : [];
    if (ptrs.length === 0) continue;
    const terms = Array.isArray(clue.queryTerms)
      ? clue.queryTerms.map((t) => String(t || '').trim().toLowerCase()).filter(Boolean)
      : (typeof clue.topic === 'string' ? [clue.topic.trim().toLowerCase()] : []);
    let hits = 0;
    for (const t of terms) {
      if (qLow.includes(t)) hits += 2;
      else if (qTokens.some((qt) => t.includes(qt) || qt.includes(t))) hits += 1;
    }
    if (hits > 0) {
      matchedClues.push({
        clueId: String(clue.clueId ?? clue.cardId ?? `clue-${matchedClues.length}`),
        cardId: clue.cardId ?? null,
        hits,
        ptrs,
      });
    }
  }

  matchedClues.sort((a, b) => b.hits - a.hits || a.clueId.localeCompare(b.clueId));

  const ptrToClueIds = new Map();
  const routedPtrs = [];
  for (const mc of matchedClues) {
    for (const ptr of mc.ptrs) {
      if (!ptrToClueIds.has(ptr)) {
        if (routedPtrs.length >= maxCluePtrs) break;
        ptrToClueIds.set(ptr, []);
        routedPtrs.push(ptr);
      }
      ptrToClueIds.get(ptr).push(mc.clueId);
    }
    if (routedPtrs.length >= maxCluePtrs) break;
  }

  const resolvedOriginals = [];
  const unresolvedPtrs = [];
  const hasExplicitViewer = Object.prototype.hasOwnProperty.call(opts, 'viewer') && opts.viewer !== undefined;
  const viewer = resolveViewerOrDefault(opts.viewer);
  const nonOwner = hasExplicitViewer && !isPrivilegedViewer(viewer);

  for (const ptr of routedPtrs) {
    const orig = typeof opts.resolveOriginalFn === 'function'
      ? opts.resolveOriginalFn(ptr)
      : resolveOriginalByPtrOnDb(db, ptr, opts);
    if (!orig || !orig.text) {
      unresolvedPtrs.push(ptr);
      continue;
    }
    if (hasExplicitViewer) {
      const rec = inferAudienceFromStorageRow(orig);
      if (!allowed(rec, viewer)) {
        unresolvedPtrs.push(ptr);
        continue;
      }
    }
    const text = nonOwner ? redactForViewer(orig.text, viewer) : orig.text;
    const overlap = evaluateTextOverlap(text, intent, units);
    resolvedOriginals.push({
      ...orig,
      text,
      snippet: text.slice(0, 280),
      overlap,
      channels: ['derived_clue_routed'],
      routedFromClueIds: ptrToClueIds.get(ptr) || [],
      deliveredFromOriginal: true,
    });
  }

  const clueFocusedTokens = resolvedOriginals.reduce((acc, it) => acc + estimateRoughTokens(it.text), 0);
  const baselineTokens = Number.isFinite(Number(opts.baselineInjectedTokens))
    ? Math.max(0, Math.round(Number(opts.baselineInjectedTokens)))
    : clueFocusedTokens;
  const clueTokensSaved = Math.max(0, baselineTokens - clueFocusedTokens);
  const clueOriginalResolutionRate = routedPtrs.length > 0
    ? Number((resolvedOriginals.length / routedPtrs.length).toFixed(4))
    : 1;

  return {
    enabled: true,
    deliveredOriginalsOnly: true,
    cluesScanned: rawClues.length,
    cluesMatched: matchedClues.length,
    routedPtrCount: routedPtrs.length,
    resolvedOriginalCount: resolvedOriginals.length,
    unresolvedPtrCount: unresolvedPtrs.length,
    unresolvedPtrs,
    clueOriginalResolutionRate,
    baselineInjectedTokens: baselineTokens,
    clueFocusedTokens,
    clueTokensSaved,
    items: resolvedOriginals,
  };
}

// ── 30ms 强符号高置信快轨（Step 2.3）─────────────────────────────────────────
/**
 * 判定当前检索是否可直接跳过重型 ONNX Cross-Encoder 精排 30ms 直出：
 *   - 含强符号（strongSymbols > 0）
 *   - 非否定（!hasNegation）且非演化/时态（!hasTemporal）
 *   - Top-1 未废止且完整命中全部强符号（exactSymbolCoverage >= 0.99）
 *   - 具备强向量（vectorScore >= 0.72）或双路高分差（multiChannelHits >= 2 && margin >= 0.25）
 */
export function canFastTrackSkipRerank(intent, candidates = []) {
  if (!intent || !Array.isArray(candidates) || candidates.length === 0) {
    return { skip: false, reason: 'no_candidates' };
  }
  if (intent.hasNegation) return { skip: false, reason: 'has_negation' };
  if (intent.hasTemporal || intent.temporalSpec?.hasTemporal || intent.multiSessionAggregate
      || MULTIHOP_REL_RE.test(String(intent.query || '')) || MULTI_SESSION_AGG_RE.test(String(intent.query || ''))) {
    return { skip: false, reason: 'complex_temporal_or_aggregate' };
  }

  const top1 = candidates[0];
  if (!top1 || top1.superseded) return { skip: false, reason: 'top1_superseded' };
  const strongSyms = intent.strongSymbols || intent.exactSymbols || [];
  const symCov = Number(top1.overlap?.exactSymbolCoverage || 0);
  const lexicalCov = Number(top1.overlap?.weightedLexicalCoverage ?? top1.overlap?.lexicalCoverage ?? 0);

  const vecScore = top1.vectorScore !== null && top1.vectorScore !== undefined ? Number(top1.vectorScore) : null;
  const vectorCandidates = candidates.filter((candidate) => Number.isFinite(candidate?.vectorScore));
  const vectorSharpness = computeChannelSharpness(vectorCandidates.map((candidate) => candidate.vectorScore));
  const vectorIndex = vectorCandidates.indexOf(top1);
  const vectorZ = vectorIndex >= 0 ? vectorSharpness.candidateZScores[vectorIndex] : null;
  const vectorCalibrationAvailable = vectorCandidates.length >= 3;
  const multiCh = Array.isArray(top1.channels) ? top1.channels.filter((c) => c !== 'hopfield').length : 1;
  const top2 = candidates.length > 1 ? candidates[1] : null;
  const margin = top2 && top1.score > 0 ? Math.max(0, (top1.score - top2.score) / top1.score) : 1;
  const hasConflict = candidates.some((c) => c && (c.superseded || c.suppressedBy || c.conflict === true
    || c.supersedesId || c.supersedesIds || c.supersedesPtr || c.supersedesPtrs || c.supersededBy));
  if (hasConflict || top1.signedDelta < 0) return { skip: false, reason: 'signed_conflict' };

  const highVector = top1.geometry?.mode === 'softwhite'
    ? top1.zScore >= DEFAULT_CRAG_THRESHOLDS.highZMin
    : vectorCalibrationAvailable ? vectorZ !== null && vectorZ >= DEFAULT_CRAG_THRESHOLDS.highZMin
      : vecScore >= DEFAULT_CRAG_THRESHOLDS.highVectorMin;
  if ((strongSyms.length > 0 && symCov >= 0.99 && (highVector || (multiCh >= 2 && margin >= 0.25)))
      || (strongSyms.length === 0 && !intent.hasTemporal && !intent.multiSessionAggregate && multiCh >= 2 && margin >= 0.38 && lexicalCov >= 0.5
        && (vecScore === null || (vectorCalibrationAvailable ? vectorZ >= DEFAULT_CRAG_THRESHOLDS.abstainZMin : vecScore >= 0.62)))) {
    return {
      skip: true,
      reason: strongSyms.length ? (highVector ? 'strong_symbol_high_vector_fast_track' : 'strong_symbol_dual_channel_margin_fast_track') : 'safe_single_peak_fast_track',
    };
  }
  return { skip: false, reason: 'confidence_needs_rerank' };
}

// ── P1 Cross-Encoder 精排插件槽 ──────────────────────────────────────────────
async function collectRerankScores(query, candidates, rerankerFn, options = {}) {
  const meta = { enabled: false, applied: false, degraded: false, fastTracked: false, skipReason: null, topN: 0, error: null };
  if (typeof rerankerFn !== 'function' || candidates.length === 0) {
    return { meta };
  }

  meta.enabled = true;
  if (options.forceRerank !== true && options.intent) {
    const ft = canFastTrackSkipRerank(options.intent, candidates);
    if (ft.skip && !evaluateCragGate({ query, intent: options.intent, candidates }).locks.oovLock) {
      meta.fastTracked = true;
      meta.skipReason = ft.reason;
      return { meta };
    }
  }

  const topN = Math.max(1, Math.min(candidates.length, Number(options.rerankTopN) || 14));
  meta.topN = topN;
  const head = candidates.slice(0, topN);

  try {
    const response = await awaitEchoAbortable(rerankerFn(query, head.map((c, idx) => ({
      index: idx,
      key: c.key,
      ptr: c.ptr,
      kind: c.kind,
      ledgerType: c.ledgerType || null,
      t: c.t || null,
      charStart: c.charStart !== undefined ? c.charStart : null,
      charEnd: c.charEnd !== undefined ? c.charEnd : null,
      hitWindowText: c.hitWindowText || null,
      text: c.text || c.snippet || '',
      snippet: c.snippet || '',
      rrfScore: c.rrfScore,
      score: c.score,
      superseded: c.superseded,
    }))), options.signal);

    if (response?.reranked === false) {
      meta.skipReason = 'reranker_not_applied';
      return { meta };
    }
    const rawOut = Array.isArray(response) ? response : response?.items;
    if (!Array.isArray(rawOut) || rawOut.length === 0) {
      meta.degraded = true;
      meta.error = 'reranker_empty_output';
      return { meta };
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
        if (!item || typeof item !== 'object' || item.reranked === false) continue;
        const sc = item.rerankProb ?? item.rerankScore ?? item.score;
        if (!Number.isFinite(sc)) continue;
        const index = item.index ?? (Number.isInteger(item.originalRank) ? item.originalRank - 1 : null);
        if (Number.isInteger(index)) scoreByIndex.set(index, sc);
        if (typeof item.key === 'string') scoreByKey.set(item.key, sc);
        if (typeof item.ptr === 'string') scoreByPtr.set(item.ptr, sc);
      }
    }

    const scores = head.map((c, idx) => scoreByIndex.get(idx) ?? scoreByKey.get(c.key) ?? scoreByPtr.get(c.ptr));
    meta.applied = scores.some(Number.isFinite);
    if (!meta.applied) meta.skipReason = 'reranker_not_applied';
    return { scores, meta };
  } catch (err) {
    if (options.failOnRerankerError === true) throw err;
    meta.degraded = true;
    meta.error = String((err && err.message) || err).slice(0, 160);
    return { meta };
  }
}

// Keep the submitted order until each score is attached. Ledger validity and
// L0 boosts must already reflect the snapshot taken after the model returned.
function applyRerankScores(candidates, { scores, meta }, penalty) {
  if (!meta.applied) return candidates;
  const head = candidates.slice(0, meta.topN);
  const safePenalty = Number.isFinite(penalty) && penalty > 0 ? penalty : DEFAULT_SUPERSEDED_PENALTY;
  // Recover pre-penalty RRF scale for already-penalized items so penalty is strictly idempotent (A3)
  const unpenalized = head.map((c) => (c.superseded && safePenalty > 0 ? c.score / safePenalty : c.score));
  const maxRrf = Math.max(1e-9, ...unpenalized);
  const ranked = head.map((c, idx) => {
    const rs = scores[idx];
    if (!Number.isFinite(rs)) return c;
    const clampedRs = Math.max(0, Math.min(1, rs));
    const normRrf = Math.min(1, unpenalized[idx] / maxRrf);
    const fusedScore = (0.70 * clampedRs + 0.30 * normRrf) * (c.superseded ? safePenalty : 1);
    return {
      ...c,
      reranked: true,
      rerankScore: Number(clampedRs.toFixed(6)),
      // Out-of-range plug-in scores may rank, but cannot release a hard lock.
      rerankProb: rs >= 0 && rs <= 1 ? rs : null,
      supersededPenaltyApplied: Boolean(c.superseded),
      score: Number(fusedScore.toFixed(6)),
    };
  });
  ranked.sort((a, b) => {
    if (b.score !== a.score) return b.score - a.score;
    if (a.superseded !== b.superseded) return a.superseded ? 1 : -1;
    return b.rrfScore - a.rrfScore;
  });
  return [...ranked, ...candidates.slice(meta.topN)];
}

function mathKernelNodeId(candidate, index) {
  return String(candidate._mathKernelNodeId ?? candidate.key ?? candidate.ptr ?? `cand-${index}`);
}

function applyCoherentInterferenceRerank(candidates, edges, options) {
  const enabled = options.enableMathKernelRerank !== false;
  const requestedTopN = Number(options.mathKernelTopN);
  const configuredTopN = Number.isSafeInteger(requestedTopN) && requestedTopN > 0
    ? Math.min(48, requestedTopN)
    : 2;
  const candidateCount = Math.min(configuredTopN, candidates.length);
  const summary = {
    enabled,
    applied: false,
    status: enabled ? 'skipped' : 'disabled',
    orderingMode: options.mathKernelRankAll === true
      ? 'full_shortlist'
      : (options.mathKernelTieBreak === true ? 'stable_score_ties' : 'diagnostics_only'),
    candidateCount,
    topN: candidateCount,
    order: null,
    samples: null,
    edgeCount: 0,
    constructiveGainTotal: 0,
    destructivePenaltyTotal: 0,
    elapsedMs: 0,
  };
  if (!enabled || candidateCount < 2) {
    return { candidates, summary };
  }
  if (edges.length === 0) {
    summary.status = 'no_coherent_edges';
    return { candidates, summary };
  }

  const startedAt = process.hrtime.bigint();
  try {
    const shortlist = candidates.slice(0, candidateCount);
    const nodeById = new Map();
    const nodeIds = shortlist.map((candidate, index) => {
      const id = mathKernelNodeId(candidate, index);
      nodeById.set(id, index);
      return id;
    });
    const graphEdges = [];
    for (const edge of edges) {
      const from = nodeById.get(String(edge.fromId));
      const to = nodeById.get(String(edge.toId));
      const weight = Number(edge.weight);
      if (from === undefined || to === undefined || from === to || !Number.isFinite(weight) || weight === 0) continue;
      graphEdges.push({ u: from, v: to, weight });
    }
    if (graphEdges.length === 0) {
      summary.status = 'no_coherent_edges';
      summary.elapsedMs = Number(process.hrtime.bigint() - startedAt) / 1e6;
      return { candidates, summary };
    }
    const graph = buildNormalizedLaplacianCSR(shortlist.length, graphEdges);
    const kernelCandidates = shortlist.map((candidate, index) => {
      const rankScore = Number(candidate.rankScore ?? candidate.signedScore ?? candidate.score ?? candidate.evidenceScore ?? 0);
      if (!Number.isFinite(rankScore)) throw new RangeError('candidate rank score must be finite');
      const temporalConflict = Number(candidate.temporalConflictDelta);
      const verifiedConflict = Boolean(candidate.superseded)
        || (Number.isFinite(candidate.signedDelta) && candidate.signedDelta < 0)
        || (Number.isFinite(temporalConflict) && temporalConflict < 0);
      return {
        id: nodeIds[index],
        node: index,
        score: rankScore,
        rankScore,
        superseded: Boolean(candidate.superseded),
        stale: Boolean(candidate.superseded),
        verifiedConflict,
      };
    });
    const requestedT = Number(options.mathKernelT);
    const requestedOrder = Number(options.mathKernelOrder);
    const kernelOrder = Number.isSafeInteger(requestedOrder) && requestedOrder >= 0
      ? Math.min(12, requestedOrder)
      : 1;
    const defaultSamples = kernelOrder + 1;
    const requestedSamples = Number(options.mathKernelSamples);
    const requestedConstructiveWeight = Number(options.mathKernelConstructiveWeight);
    const requestedDestructiveWeight = Number(options.mathKernelDestructiveWeight);
    const reranked = coherentInterferenceRerank(kernelCandidates, graph, {
      t: Number.isFinite(requestedT) && requestedT >= 0 ? Math.min(2, requestedT) : 0.35,
      order: kernelOrder,
      samples: Number.isSafeInteger(requestedSamples) && requestedSamples >= kernelOrder + 1
        ? Math.min(128, requestedSamples)
        : defaultSamples,
      signedEdges: graph.hasSignedEdges,
      constructiveWeight: Number.isFinite(requestedConstructiveWeight) && requestedConstructiveWeight >= 0
        ? requestedConstructiveWeight
        : 0.05,
      destructiveWeight: Number.isFinite(requestedDestructiveWeight) && requestedDestructiveWeight >= 0
        ? requestedDestructiveWeight
        : 0.05,
    });
    const byOriginalIndex = new Map(reranked.map((item) => [item.originalIndex, item]));
    const partitions = [
      shortlist.map((candidate, index) => ({ candidate, index })).filter(({ candidate }) => !candidate.superseded).map(({ index }) => index),
      shortlist.map((candidate, index) => ({ candidate, index })).filter(({ candidate }) => candidate.superseded).map(({ index }) => index),
    ];
    const order = [];
    for (const partition of partitions) {
      if (options.mathKernelRankAll === true) {
        partition.sort((left, right) => {
          const scoreDiff = byOriginalIndex.get(right).score - byOriginalIndex.get(left).score;
          return scoreDiff || left - right;
        });
        order.push(...partition);
        continue;
      }
      if (options.mathKernelTieBreak !== true) {
        order.push(...partition);
        continue;
      }
      for (let cursor = 0; cursor < partition.length;) {
        const firstIndex = partition[cursor];
        const firstScore = kernelCandidates[firstIndex].rankScore;
        let end = cursor + 1;
        while (end < partition.length && kernelCandidates[partition[end]].rankScore === firstScore) end += 1;
        const tied = partition.slice(cursor, end);
        tied.sort((left, right) => {
          const scoreDiff = byOriginalIndex.get(right).score - byOriginalIndex.get(left).score;
          return scoreDiff || left - right;
        });
        order.push(...tied);
        cursor = end;
      }
    }

    const orderedHead = order.map((originalIndex, outputIndex) => {
      const item = byOriginalIndex.get(originalIndex);
      const base = shortlist[originalIndex];
      const baseRankScore = Number(kernelCandidates[originalIndex].rankScore);
      const provenance = {
        applied: true,
        algorithm: 'chebyshev_coherent_interference',
        shortlistRank: originalIndex + 1,
        rerankedRank: outputIndex + 1,
        inputRankScore: baseRankScore,
        suggestedRankScore: item.score,
        constructiveGain: item.constructiveGain,
        destructivePenalty: item.destructivePenalty,
        interferenceDelta: item.interferenceDelta,
        coherentScore: item.coherentScore,
        incoherentScore: item.incoherentScore,
      };
      summary.constructiveGainTotal += item.constructiveGain;
      summary.destructivePenaltyTotal += item.destructivePenalty;
      return { ...base, mathKernelProvenance: provenance };
    });
    summary.applied = true;
    summary.status = 'applied';
    summary.order = kernelOrder;
    summary.samples = Number.isSafeInteger(requestedSamples) && requestedSamples >= kernelOrder + 1
      ? Math.min(128, requestedSamples)
      : defaultSamples;
    summary.edgeCount = graphEdges.length;
    summary.elapsedMs = Number(process.hrtime.bigint() - startedAt) / 1e6;
    return {
      candidates: [...orderedHead, ...candidates.slice(shortlist.length)],
      summary,
    };
  } catch (error) {
    summary.status = 'degraded';
    summary.errorCode = String(error?.code || error?.name || 'MATH_KERNEL_ERROR').slice(0, 64);
    summary.elapsedMs = Number(process.hrtime.bigint() - startedAt) / 1e6;
    return { candidates, summary };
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
  const db = unwrapDb(dbOrStore);
  options.signal?.throwIfAborted();
  const rawQ = String(query == null ? '' : query).trim();
  const q = stripPromptWrappers(rawQ, { forQuery: true }) || rawQ;
  if (!q) {
    throw Object.assign(new Error('query must be a non-empty string'), { code: 'INVALID_INPUT' });
  }
  if (isMainThread && (options.offload === true || db.__readOnly === true)) {
    const inWorker = queryHybridInWorker(db, q, options, defaultEchoGenome);
    if (inWorker) return inWorker;
    let vectorDb = options.vectorDb?.db ?? options.vectorDb;
    if (db.location?.() || vectorDb?.location?.()) {
      // Connection-local transactions and callback-injected searches need their original connection.
      let ownedVectors;
      try {
        return await withShortEchoReadTimeout(db, () => {
          db.prepare('SELECT name FROM sqlite_schema LIMIT 1').get();
          if (!vectorDb && options.preferMetaOnly !== true) {
            const splitPath = resolveVectorsDbForMetaDb(db);
            if (splitPath) {
              try {
                ownedVectors = openVectorsStore(splitPath, { readOnly: true, timeoutMs: 0 });
                vectorDb = ownedVectors.db;
              } catch (err) { if (isEchoReadLocked(err)) throw err; }
            }
          }
          const opts = { ...options, vectorDb, preferMetaOnly: !vectorDb };
          if (!vectorDb || vectorDb === db) return searchHybridOnConnection(db, q, opts);
          return withShortEchoReadTimeout(vectorDb, () => {
            vectorDb.prepare('SELECT name FROM sqlite_schema LIMIT 1').get();
            return searchHybridOnConnection(db, q, opts);
          });
        });
      } catch (err) {
        if (isEchoReadLocked(err)) return emptyEchoRecall('ECHO_QUERY_BUSY');
        throw err;
      } finally {
        ownedVectors?.close();
      }
    }
  }
  if (isMainThread) {
    try {
      return await searchHybridOnConnection(db, q, options);
    } catch (err) {
      if (isEchoReadLocked(err)) return emptyEchoRecall('ECHO_QUERY_BUSY');
      throw err;
    }
  }
  return searchHybridOnConnection(db, q, options);
}

function ledgerIdForPrior(hit) {
  for (const value of [hit.ptr, hit.key, hit.id]) {
    const match = /^(?:墨|mo|ledger):(\d+)$/i.exec(value ?? '');
    if (match) return Number(match[1]);
  }
  const id = Number(hit.moId ?? hit.rowId);
  return Number.isSafeInteger(id) && id > 0 ? id : null;
}

function refreshLedgerEvidence(db, hits, warningItems, fused, opts, viewerCtx, hygiene) {
  // Vector expansion and reranking can each yield. Resolve both candidates
  // and advisories against one live map at each boundary.
  const supersededMap = getSupersededMap(db);
  const visible = tableExists(db, 'mo_ledger_visibility', true);
  const ledgerExists = tableExists(db, 'mo_ledger', true);
  const read = ledgerExists ? db.prepare(visible
    ? 'SELECT m.*,v.audience,v.scene FROM mo_ledger m LEFT JOIN mo_ledger_visibility v ON v.row_id=m.row_id WHERE m.row_id=?'
    : 'SELECT * FROM mo_ledger WHERE row_id=?') : null;
  const rows = new Map();
  function load(id) {
    if (!id || !read) return null;
    if (!rows.has(id)) rows.set(id, read.get(id));
    const row = rows.get(id);
    return row && (!opts.since || row.t >= opts.since) && (!opts.until || row.t <= opts.until) ? row : null;
  }
  const warnings = new Map();
  const resolved = new Map();
  function keep(hit) {
    const key = hit.ptr ?? hit.key ?? hit.id;
    if (!resolved.has(key) || hit.score > resolved.get(key).score) resolved.set(key, hit);
  }
  function liveEligible(row) {
    return row && (!viewerCtx.hasExplicitViewer || allowed({
      audience: row.audience || 'self', scene: row.scene || 'direct',
    }, viewerCtx.viewer)) && shouldKeepByHygiene('墨:' + row.row_id, row.text, hygiene);
  }
  function replacementFor(id) {
    const targetId = resolveSupersedeTarget(supersededMap, id);
    const row = supersededMap.has(targetId) ? null : load(targetId);
    return liveEligible(row) ? row : null;
  }
  function recordWarning(item, rec, target) {
    const id = item.rowId;
    if (warnings.has(id) || viewerCtx.nonOwner) return;
    warnings.set(id, {
      oldRowId: id, oldPtr: item.ptr, oldText: item.text,
      newRowId: target?.row_id ?? null, newPtr: target ? '墨:' + target.row_id : null,
      newText: target?.text ?? null, validUntil: rec.validUntil, reason: rec.reason,
      matchedSymbols: item.matchedSymbols, score: item.score,
    });
  }
  const appendOnlyMoIds = loadAppendOnlyMoIds(db);
  const dbAmbigCache = new Map();
  // Warnings are independently matched in L0 and can survive an L0 hit cap.
  const warningHits = warningItems.map(w => ({
    ptr: w.oldPtr, rowId: w.oldRowId, superseded: true, matchedSymbols: w.matchedSymbols, score: w.score,
  }));
  for (const hit of [...hits, ...warningHits]) {
    const id = ledgerIdForPrior(hit);
    if (id === null) {
      keep(hit);
      continue;
    }
    const row = load(id);
    if (!liveEligible(row)) continue;
    const ptr = '墨:' + id;
    const text = String(row.text || '');
    const isAppendOnly = appendOnlyMoIds.has(id) || isAppendOnlyLedgerRow(row);
    const current = { ...hit, key: 'mo:' + id, ptr, rowId: id, text, snippet: text.slice(0, 280),
      t: row.t, ledgerType: row.type, kind: 'mo_ledger',
      mutability: isAppendOnly ? 'append_only' : (row.mutability || 'mutable') };
    const rec = isAppendOnly ? null : supersededMap.get(id);
    if (!rec) {
      if (!hit.superseded) keep({ ...current, superseded: false, supersededBy: null });
      continue;
    }
    const target = replacementFor(id);
    const newRowId = target?.row_id ?? null;
    const newPtr = target ? '墨:' + newRowId : null;
    const newText = target ? String(target.text || '') : null;
    recordWarning(current, rec, target);
    const historical = { ...current, category: 'superseded_warning', authority: 'ledger_superseded',
      superseded: true, supersededBy: newRowId, validUntil: rec.validUntil, supersedeReason: rec.reason,
      replacement: target ? { rowId: newRowId, ptr: newPtr, text: newText } : null };
    delete historical.l0Boost;
    keep(historical);
    if (target) keep({
      id: 'supersede-replacement:mo:' + newRowId, key: 'mo:' + newRowId, ptr: newPtr,
      rowId: newRowId, text: newText, snippet: newText.slice(0, 280), t: target.t, ledgerType: target.type,
      kind: 'mo_ledger', category: 'supersede_replacement', authority: 'ledger_active',
      superseded: false, supersededBy: null, promotedFromSupersede: id,
      score: hit.score, matchedSymbols: hit.matchedSymbols,
    });
  }
  // Build live ref-anchor index so original log frames explicitly cited by a newly superseded ledger entry
  // are also retired immediately (while preserving shared anchors, append_only refs, and DB-ambiguous cross-source refs).
  const liveActiveMoRefs = new Set();
  const liveSupersededRefToMoId = new Map();
  if (supersededMap.size > 0 && tableExists(db, 'mo_ledger')) {
    try {
      const refRows = db.prepare("SELECT row_id, ref FROM mo_ledger WHERE ref IS NOT NULL AND ref != ''").all();
      for (const r of refRows) {
        const rid = Number(r.row_id);
        const norm = normalizeAnchorPtr(r.ref);
        if (!norm) continue;
        if (!supersededMap.has(rid) || appendOnlyMoIds.has(rid)) liveActiveMoRefs.add(norm);
      }
      for (const r of refRows) {
        const rid = Number(r.row_id);
        if (!supersededMap.has(rid) || appendOnlyMoIds.has(rid)) continue;
        const norm = normalizeAnchorPtr(r.ref);
        if (!norm || liveActiveMoRefs.has(norm)) continue;
        // P0-1: check DB-level cross-source ambiguity even when current query filters to one echoSourceId
        if (isPointerAmbiguousInDb(db, r.ref, dbAmbigCache)) continue;
        if (!liveSupersededRefToMoId.has(norm)) liveSupersededRefToMoId.set(norm, rid);
      }
    } catch (err) {
      if (isEchoReadLocked(err)) throw err;
    }
  }
  // Detect multi-source pointer collisions within fused candidates to avoid cross-source retirement (A1)
  const fusedPtrSources = new Map();
  for (const item of fused) {
    if (!item || item.kind === 'mo_ledger' || !item.ptr || !item.echoSourceId) continue;
    const norm = normalizeAnchorPtr(item.ptr);
    if (!norm) continue;
    let sset = fusedPtrSources.get(norm);
    if (!sset) {
      sset = new Set();
      fusedPtrSources.set(norm, sset);
    }
    sset.add(String(item.echoSourceId).trim().toLowerCase());
  }

  let ledgerChanged = false;
  for (const item of fused) {
    if (item.mutability === 'append_only' || isAppendOnlyLedgerRow(item)) continue;
    let id = item.kind === 'mo_ledger' ? item.rowId : item.cascadedFromMoId;
    if (id == null && item.kind !== 'mo_ledger' && item.ptr) {
      const normPtr = normalizeAnchorPtr(item.ptr);
      const sset = normPtr ? fusedPtrSources.get(normPtr) : null;
      if ((!sset || sset.size <= 1) && !isPointerAmbiguousInDb(db, item.ptr, dbAmbigCache)) {
        const refMoId = normPtr ? liveSupersededRefToMoId.get(normPtr) : null;
        if (refMoId != null && !appendOnlyMoIds.has(refMoId)) {
          id = refMoId;
          item.cascadedFromMoId = refMoId;
          item.cascadeMatchMode = 'anchor_ref';
        }
      }
    }
    if (appendOnlyMoIds.has(id)) continue;
    const rec = supersededMap.get(id);
    if (!rec) continue;
    const target = replacementFor(id);
    const newRowId = target?.row_id ?? null;
    if (item.superseded && item.supersededBy === newRowId && item.validUntil === rec.validUntil
        && !item.l0Boost) continue;
    ledgerChanged = true;
    if (!item.superseded && !item.supersededPenaltyApplied) {
      item.score = Math.max(0, item.score - (item.l0Boost ?? 0)) * opts.supersededPenalty;
      item.supersededPenaltyApplied = true;
    }
    delete item.l0Boost;
    item.superseded = true;
    item.supersededBy = newRowId;
    item.validUntil = rec.validUntil;
    item.supersedeReason = rec.reason;
    if (item.kind !== 'mo_ledger') {
      const oldRow = load(id);
      if (oldRow) recordWarning({ rowId: id, ptr: '墨:' + id, text: String(oldRow.text || ''), matchedSymbols: item.matchedSymbols, score: item.score }, rec, target);
      continue;
    }
    item.authority = 'ledger_superseded';
    recordWarning(item, rec, target);
  }
  const items = [...warnings.values()];
  const primary = items[0];
  const supersededWarning = primary ? {
    triggered: true, count: items.length, items,
    message: `⚠️ 命中已废止旧事实 ${primary.oldPtr}，请切勿沿用旧结论。`
      + (primary.newPtr ? `现行有效结论为 ${primary.newPtr}：${primary.newText}` : ''),
  } : null;
  return { l0Hits: [...resolved.values()].sort((a, b) => b.score - a.score), supersededWarning, ledgerChanged };
}

// Priors are not an independent retrieval channel. Match by pointer as well as
// key (fitness records can use either), and never revive superseded evidence.
function mergeL0Priors(candidates, hits, intent, units, hygiene, k) {
  let boosted = 0;
  for (const hit of hits) {
    if (hit.superseded || !hit.text || !Number.isFinite(hit.score) || hit.score <= 0) continue;
    let item = candidates.find(c => c.key === hit.key || (hit.ptr && c.ptr === hit.ptr));
    if (item?.superseded || item?.l0Boost) continue;
    if (!item) {
      if (!shouldKeepByHygiene(hit.ptr, hit.text, hygiene)) continue;
      item = { ...hit, surface: 'l0', channels: ['l0'], ranks: {}, score: 0, rrfScore: 0,
        vectorScore: null, rerankScore: null, overlap: evaluateTextOverlap(hit.text, intent, units) };
      candidates.push(item);
    }
    item.l0Boost = Math.min(1, hit.score) * 0.08 / (k + 1);
    item.score = Number((item.score + item.l0Boost).toFixed(6));
    boosted++;
  }
  if (boosted) candidates.sort((a, b) => b.score - a.score);
}

async function searchHybridOnConnection(db, q, options) {
  const t0 = Date.now();
  const perfT0 = performance.now();
  const roundStageMs = (ms) => Number(Math.max(0, Number(ms) || 0).toFixed(3));
  const liveStageTimings = {
    ftsMs: 0,
    vectorMs: 0,
    ledgerMs: 0,
    cragMs: 0,
    totalMs: 0,
    workerFallback: false,
    timedOut: false,
  };
  const emitStageTimings = () => {
    liveStageTimings.totalMs = roundStageMs(performance.now() - perfT0);
    if (options.stageTimingsRef && typeof options.stageTimingsRef === 'object') {
      Object.assign(options.stageTimingsRef, liveStageTimings);
    }
    if (typeof options.onStageTimings === 'function') {
      try { options.onStageTimings({ ...liveStageTimings }); } catch {}
    }
  };
  const limit = Math.max(1, Math.min(50, Number.isFinite(Number(options.limit)) ? Math.trunc(Number(options.limit)) : 10));
  const genome = (options.genome && typeof options.genome === 'object') ? options.genome : defaultEchoGenome;
  const effRrfK = Number.isFinite(Number(genome?.rrfK)) ? Math.round(Number(genome.rrfK)) : RRF_K;
  const effSupersededPenalty = options.supersededPenalty !== undefined
    ? options.supersededPenalty
    : (Number.isFinite(Number(genome?.supersededPenalty)) ? Number(genome.supersededPenalty) : undefined);
  const effNegationBoost = Number.isFinite(Number(genome?.negationBoost)) ? Number(genome.negationBoost) : 1.25;
  const supersededPenalty = Number.isFinite(Number(effSupersededPenalty))
    ? Math.max(0.01, Math.min(0.99, Number(effSupersededPenalty))) : DEFAULT_SUPERSEDED_PENALTY;
  const opts = { ...options, limit, supersededPenalty, negationBoost: effNegationBoost };

  const hasExplicitViewer = Object.prototype.hasOwnProperty.call(opts, 'viewer') && opts.viewer !== undefined;
  const viewer = resolveViewerOrDefault(opts.viewer);
  const nonOwner = hasExplicitViewer && !isPrivilegedViewer(viewer);
  const viewerCtx = { hasExplicitViewer, viewer, nonOwner };

  // 1. 意图识别与特征提取
  const intent = classifyQueryIntent(q);
  const temporalSpec = extractTemporalQuerySpec(q, Number(opts.nowMs) || Date.now());
  intent.temporalSpec = temporalSpec;
  intent.multiSessionAggregate = MULTI_SESSION_AGG_RE.test(q);
  if (genome && genome.intentWeights) {
    const gKey = intent.intent === 'ledger_temporal' ? 'temporal' : intent.intent;
    const gw = genome.intentWeights[gKey] || genome.intentWeights[intent.intent];
    if (gw && Number.isFinite(Number(gw.fts)) && Number.isFinite(Number(gw.vector)) && Number.isFinite(Number(gw.ledger))) {
      intent.weights = { fts: Number(gw.fts), vector: Number(gw.vector), ledger: Number(gw.ledger) };
    }
  }
  const units = extractQueryUnits(q, intent);
  overlapState.set(units, {score:compileSingleDocumentBm25f(q), memo:new Map()});

  // 1b. ECHO v3.1 卫生治理上下文 + 条件级负路由上下文
  const hygieneCtx = {
    includeInjected: opts.includeInjected === true,
    includeTranscripts: opts.includeTranscripts === true,
    includeQuarantined: opts.includeQuarantined === true,
    quarantinedSet: opts.includeQuarantined === true ? new Set() : loadActiveQuarantinedSet(db),
    filtered: {
      total: 0,
      injection: 0,
      secondhand_transcript: 0,
      quarantined: 0,
    },
  };
  const conditionCtx = {
    context: opts.context !== undefined ? opts.context : (opts.conditionContext || ''),
    conditionsByMoId: getConditionsByMoId(db),
    excluded: [],
    seenExcludedPtrs: new Set(),
  };

  // 2. 三路独立召回 + 独立第 5 路 Hopfield 灰度扩展 + Layer 0 工具强符号回溯 + 跨表级联废止传播 + 第 4 路实体桥接 2-Hop 展开
  const ftsT0 = performance.now();
  const ftsRes = searchFtsChannel(db, q, intent, units, opts, viewerCtx, hygieneCtx);
  const ftsMs = roundStageMs(performance.now() - ftsT0);
  if (ftsRes?.status) ftsRes.status.ms = ftsMs;
  liveStageTimings.ftsMs = ftsMs;
  emitStageTimings();

  const ledgerT0 = performance.now();
  const ledgerRes = searchLedgerChannel(db, q, intent, units, opts, viewerCtx, hygieneCtx, conditionCtx);
  const ledgerMs = roundStageMs(performance.now() - ledgerT0);
  if (ledgerRes?.status) ledgerRes.status.ms = ledgerMs;
  liveStageTimings.ledgerMs = ledgerMs;
  emitStageTimings();

  const mode = isDirectedInheritanceEnabled(opts) ? evidenceRoute(opts) : 'hybrid';
  const evidencePlan = mode === 'hybrid'
    ? {route:mode, role:opts.enableVector === false ? 'off' : 'hybrid', reason:'compatibility'}
    : planVectorUse(compileEvidenceQuery(q, intent, opts), ftsRes.items, ledgerRes.items, opts);
  const vectorOpts = evidencePlan.role === 'off' ? {...opts, enableVector:false} : opts;
  const vecT0 = performance.now();
  const vecRes = await searchVectorChannel(db, q, intent, units, vectorOpts, viewerCtx, hygieneCtx);
  const vecWallMs = roundStageMs(performance.now() - vecT0);
  const vectorMs = roundStageMs(vecRes?.status?.ms ?? vecWallMs);
  if (vecRes?.status && vecRes.status.ms === undefined) vecRes.status.ms = vectorMs;
  liveStageTimings.vectorMs = vectorMs;
  emitStageTimings();
  opts.checkCancelled?.();
  opts.signal?.throwIfAborted();
  vecRes.items = vecRes.items.filter(item => withinRetrievalScope(item, opts));
  vecRes.status.count = vecRes.items.length;
  if (vecRes.status.spaceCount > 1) {
    evidencePlan.role = 'proposal';
    evidencePlan.reason = 'multiple-vector-spaces';
  }
  const geometricVote = evidencePlan.role === 'hybrid';
  const hopOpts = geometricVote ? opts : {...opts,enableHopfield:false};
  const hopfieldRes = await searchHopfieldTwoHopChannel(db, q, intent, units, vecRes, ftsRes, ledgerRes, hopOpts, viewerCtx, hygieneCtx);
  opts.checkCancelled?.();
  opts.signal?.throwIfAborted();

  // Layer 0 强符号兜底回溯：当查询含强符号且对话主召回稀缺时，从 tool_symbol_index 回溯同会话后 12 帧对话
  let toolSymbolFollowups = 0;
  if (intent.hasExactSymbols && (ftsRes.items.length + (geometricVote ? vecRes.items.length : 0)) < 2) {
    const followups = lookupToolSymbolFollowupDialogue(db, intent.strongSymbols || intent.exactSymbols, {
      echoSourceId: opts.echoSourceId || null,
      windowFrames: 12,
      limit: 6,
    });
    const seenFtsKeys = new Set(ftsRes.items.map((x) => x.key));
    for (const fu of followups) {
      if (seenFtsKeys.has(fu.key) || !shouldKeepByHygiene(fu.ptr, fu.text, hygieneCtx)) continue;
      seenFtsKeys.add(fu.key);
      const safeText = viewerCtx.nonOwner ? redactForViewer(fu.text, viewerCtx.viewer) : fu.text;
      // 将工具关联强符号拼入重叠校验上下文（但交付原文仍是真实对话帧）
      const overlap = evaluateTextOverlap(safeText + ' ' + fu.viaToolSymbol, intent, units);
      ftsRes.items.push({
        key: fu.key,
        kind: 'echo_word',
        surface: 'tool_symbol_followup',
        ptr: fu.ptr,
        echoSourceId: fu.echoSourceId,
        namespace: fu.namespace,
        wordOrd: fu.wordOrd,
        session: fu.session,
        seq: fu.seq,
        t: fu.t,
        role: fu.role,
        text: safeText,
        snippet: safeText.length > 280 ? safeText.slice(0, 280) + '…' : safeText,
        authority: 'echo_tool_followup',
        superseded: false,
        supersededBy: null,
        validUntil: null,
        viaToolPtr: fu.viaToolPtr,
        viaToolSymbol: fu.viaToolSymbol,
        bm25: -1,
        overlap,
        channelScore: (overlap.exactSymbolCoverage * 3.2) + (overlap.lexicalCoverage * 1.6),
      });
      toolSymbolFollowups += 1;
    }
    if (toolSymbolFollowups > 0) {
      ftsRes.status.available = true;
      ftsRes.status.count = ftsRes.items.length;
    }
  }

  // v4.5.0 同源实体改名别名闭环：严守 echoSourceId 隔离，仅在同一来源内补召回改名前/后记录
  try {
    const aliasSeedPool = [...ftsRes.items.slice(0, 10), ...vecRes.items.slice(0, 6)];
    const aliasBySource = extractScopedAliases(aliasSeedPool);
    if (aliasBySource.size > 0 && tableExists(db, 'echo_words_fts') && tableExists(db, 'echo_words')) {
      const qLow = q.toLowerCase();
      const existingKeys = new Set(ftsRes.items.map((it) => String(it.key || it.ptr || '')));
      const sourceNsMap = new Map();
      try {
        for (const s of db.prepare("SELECT echo_source_id, namespace FROM echo_index_sources WHERE state='committed'").all()) {
          sourceNsMap.set(String(s.echo_source_id), String(s.namespace || 'log'));
        }
      } catch { /* ignore */ }
      const audCols = optionalAudienceCols(db, 'echo_words', 'w');
      let aliasAdded = 0;
      for (const [srcKey, aliasMap] of aliasBySource.entries()) {
        if (!srcKey || srcKey === '__default__' || srcKey.startsWith('session:')) continue;
        if (opts.echoSourceId && String(opts.echoSourceId) !== String(srcKey)) continue;
        const srcNs = sourceNsMap.get(srcKey) || 'log';
        const extraAliases = new Set();
        for (const [aliasLow, peers] of aliasMap.entries()) {
          if (aliasLow.length >= 2 && qLow.includes(aliasLow)) {
            for (const peer of peers) {
              const pStr = String(peer).trim();
              if (pStr.length >= 2 && !qLow.includes(pStr.toLowerCase())) {
                extraAliases.add(pStr);
              }
            }
          }
        }
        for (const aliasTerm of Array.from(extraAliases).slice(0, 3)) {
          const built = buildSearchText(aliasTerm);
          const toks = built.tokens.map((x) => quoteFtsToken(x.t));
          const clause = toks.length === 1 ? toks[0] : (toks.length >= 2 ? '(' + toks.join(' AND ') + ')' : '');
          if (!clause) continue;
          let ftsRows = [];
          try {
            ftsRows = scopedFtsRows(db, true, clause, 6, { ...opts, echoSourceId: srcKey });
          } catch {
            ftsRows = [];
          }
          if (ftsRows.length === 0) continue;
          const rids = ftsRows.map((r) => Number(r.rid));
          const bm25ByRid = new Map(ftsRows.map((r) => [Number(r.rid), Number(r.bm25_score)]));
          const rows = db.prepare([
            'SELECT w.rowid AS rid, w.echo_source_id, w.word_ord, w.session, w.ws, w.seq, w.t, w.role, w.kind, w.content_class, w.text' + audCols,
            'FROM echo_words w',
            'WHERE w.rowid IN (' + rids.map(() => '?').join(',') + ') AND w.echo_source_id = ?',
          ].join(' ')).all(...rids, srcKey);
          for (const r of rows) {
            if (!opts.includeNonDialogue && r.content_class && r.content_class !== 'dialogue') continue;
            if (viewerCtx.hasExplicitViewer && !allowed(inferAudienceFromStorageRow(r), viewerCtx.viewer)) continue;
            const key = `w:${r.echo_source_id}:${Number(r.word_ord)}`;
            if (existingKeys.has(key)) continue;
            const rawText = String(r.text || '');
            const ptr = makePtr(srcNs, r.session, Number(r.seq));
            if (!shouldKeepByHygiene(ptr, rawText, hygieneCtx)) continue;
            const safeText = viewerCtx.nonOwner ? redactForViewer(rawText, viewerCtx.viewer) : rawText;
            const overlap = evaluateTextOverlap(safeText, intent, units);
            const bm25 = bm25ByRid.get(Number(r.rid)) ?? 0;
            const candidate = {
              key,
              kind: 'echo_word',
              surface: 'words',
              ptr,
              echoSourceId: r.echo_source_id,
              namespace: srcNs,
              wordOrd: Number(r.word_ord),
              session: r.session,
              seq: Number(r.seq),
              t: r.t,
              role: r.role || null,
              kindRaw: r.kind,
              text: safeText,
              snippet: safeText.length > 280 ? safeText.slice(0, 280) + '…' : safeText,
              authority: 'echo_word',
              superseded: false,
              supersededBy: null,
              validUntil: null,
              viaScopedAlias: aliasTerm,
              bm25,
              overlap,
              channelScore: Math.max(0.35, (overlap.exactSymbolCoverage * 3.0) + (overlap.lexicalCoverage * 1.8) + 0.35),
            };
            if (!withinRetrievalScope(candidate, opts)) continue;
            ftsRes.items.push(candidate);
            existingKeys.add(key);
            aliasAdded += 1;
          }
        }
      }
      if (aliasAdded > 0) {
        ftsRes.status.available = true;
        ftsRes.status.count = ftsRes.items.length;
        ftsRes.status.scopedAliasAdded = aliasAdded;
      }
    }
  } catch { /* 同源别名补召回异常绝不阻断主检索 */ }

  // ECHO-4.7-C Part 2: Strictly gated zero/low-recall 1-char homophone proper-noun rescue.
  // Skips completely (0.00ms) when exact symbols are present or primary recall has >= 2 hits.
  // Only matches REAL existing terms inside retrieval scope; NEVER unlocks CRAG oovLock.
  if (!intent.hasExactSymbols && ftsRes.items.length < 2 && tableExists(db, 'echo_words') && tableExists(db, 'echo_words_fts')) {
    try {
      const candidateZhTerms = [];
      const seenCandZh = new Set();
      const rawSegPool = [];
      for (const dt of extractQueryDomainTerms(q, intent)) {
        if (dt.kind === 'zh_domain') rawSegPool.push(String(dt.term || '').trim());
      }
      for (const seg of units.zhSegments || []) {
        rawSegPool.push(String(seg || '').trim());
      }
      const ftsTextLow = ftsRes.items.map((it) => String(it.text || it.snippet || '').toLowerCase()).join('\n');
      for (const seg of rawSegPool) {
        const chars = Array.from(seg);
        if (chars.length >= 2 && chars.length <= 4 && !GENERIC_ZH_BIGRAMS.has(seg) && !seenCandZh.has(seg)) {
          if (ftsRes.items.length < 2 || !ftsTextLow.includes(seg.toLowerCase())) {
            seenCandZh.add(seg);
            candidateZhTerms.push(seg);
          }
        } else if (chars.length > 4 && (ftsRes.items.length < 2 || !ftsTextLow.includes(seg.toLowerCase()))) {
          // Slide 2-char windows for missing sub-names inside longer Chinese phrases
          for (let i = 0; i + 1 < chars.length && candidateZhTerms.length < 8; i += 1) {
            const bg = chars[i] + chars[i + 1];
            if (!GENERIC_ZH_BIGRAMS.has(bg) && !seenCandZh.has(bg) && !ftsTextLow.includes(bg.toLowerCase())) {
              seenCandZh.add(bg);
              candidateZhTerms.push(bg);
            }
          }
        }
      }
      if (candidateZhTerms.length > 0 && (ftsRes.items.length < 2 || candidateZhTerms.some((t) => !ftsTextLow.includes(t.toLowerCase())))) {
        const targetLengths = new Set(candidateZhTerms.map((t) => Array.from(t).length));
        const scopedVocab = new Set();
        const vocabWhere = [];
        const vocabParams = [];
        if (opts.echoSourceId) { vocabWhere.push('echo_source_id = ?'); vocabParams.push(opts.echoSourceId); }
        const vocabSql = 'SELECT text FROM echo_words' + (vocabWhere.length ? ' WHERE ' + vocabWhere.join(' AND ') : '') + ' ORDER BY word_ord DESC LIMIT 600';
        const vocabRows = db.prepare(vocabSql).all(...vocabParams);
        for (const vr of vocabRows) {
          const vt = String(vr.text || '');
          for (const m of vt.matchAll(/[\u4e00-\u9fff]{2,8}/gu)) {
            const run = m[0];
            const rChars = Array.from(run);
            for (const len of targetLengths) {
              if (rChars.length < len) continue;
              for (let i = 0; i + len <= rChars.length; i += 1) {
                const slice = rChars.slice(i, i + len).join('');
                if (!GENERIC_ZH_BIGRAMS.has(slice)) scopedVocab.add(slice);
                if (scopedVocab.size >= 4096) break;
              }
              if (scopedVocab.size >= 4096) break;
            }
            if (scopedVocab.size >= 4096) break;
          }
          if (scopedVocab.size >= 4096) break;
        }
        if (tableExists(db, 'mo_ledger')) {
          try {
            const lRows = db.prepare('SELECT text FROM mo_ledger ORDER BY row_id DESC LIMIT 200').all();
            for (const lr of lRows) {
              if (scopedVocab.size >= 4096) break;
              const lt = String(lr.text || '');
              for (const m of lt.matchAll(/[\u4e00-\u9fff]{2,8}/gu)) {
                const rChars = Array.from(m[0]);
                for (const len of targetLengths) {
                  if (rChars.length < len) continue;
                  for (let i = 0; i + len <= rChars.length; i += 1) {
                    const slice = rChars.slice(i, i + len).join('');
                    if (!GENERIC_ZH_BIGRAMS.has(slice)) scopedVocab.add(slice);
                    if (scopedVocab.size >= 4096) break;
                  }
                  if (scopedVocab.size >= 4096) break;
                }
              }
            }
          } catch { /* ignore */ }
        }
        if (scopedVocab.size > 0) {
          const hpIndex = buildScopedHomophoneIndex(scopedVocab, 4096);
          const sourceNsMap = new Map();
          try {
            for (const s of db.prepare("SELECT echo_source_id, namespace FROM echo_index_sources WHERE state='committed'").all()) {
              sourceNsMap.set(String(s.echo_source_id), String(s.namespace || 'log'));
            }
          } catch { /* ignore */ }
          const existingKeys = new Set(ftsRes.items.map((it) => String(it.key || it.ptr || '')));
          const audCols = optionalAudienceCols(db, 'echo_words', 'w');
          let hpAdded = 0;
          for (const qTerm of candidateZhTerms.slice(0, 4)) {
            const matches = findScopedHomophoneMatches(qTerm, hpIndex, 3);
            for (const mTerm of matches) {
              if (mTerm === qTerm) continue;
              const built = buildSearchText(mTerm);
              const toks = built.tokens.map((x) => quoteFtsToken(x.t));
              const clause = toks.length === 1 ? toks[0] : (toks.length >= 2 ? '(' + toks.join(' AND ') + ')' : '');
              if (!clause) continue;
              let hpFtsRows = [];
              try {
                hpFtsRows = scopedFtsRows(db, true, clause, 6, opts);
              } catch { hpFtsRows = []; }
              if (hpFtsRows.length === 0) continue;
              const rids = hpFtsRows.map((r) => Number(r.rid));
              const bm25ByRid = new Map(hpFtsRows.map((r) => [Number(r.rid), Number(r.bm25_score)]));
              const rows = db.prepare([
                'SELECT w.rowid AS rid, w.echo_source_id, w.word_ord, w.session, w.ws, w.seq, w.t, w.role, w.kind, w.content_class, w.text' + audCols,
                'FROM echo_words w',
                'WHERE w.rowid IN (' + rids.map(() => '?').join(',') + ')',
              ].join(' ')).all(...rids);
              for (const r of rows) {
                const srcNs = sourceNsMap.get(String(r.echo_source_id)) || 'log';
                if (!opts.includeNonDialogue && r.content_class && r.content_class !== 'dialogue') continue;
                if (viewerCtx.hasExplicitViewer && !allowed(inferAudienceFromStorageRow(r), viewerCtx.viewer)) continue;
                const key = `w:${r.echo_source_id}:${Number(r.word_ord)}`;
                if (existingKeys.has(key)) {
                  // Annotate existing primary-recall hit that lacked literal qTerm with homophone link metadata
                  // (never unlocks oovLock or exactSymbolCoverage)
                  const prev = ftsRes.items.find((it) => String(it.key || '') === key);
                  if (prev && !prev.viaHomophoneFrom && !String(prev.text || '').includes(qTerm)) {
                    prev.viaHomophoneFrom = qTerm;
                    prev.viaHomophoneTo = mTerm;
                  }
                  continue;
                }
                const rawText = String(r.text || '');
                const ptr = makePtr(srcNs, r.session, Number(r.seq));
                if (!shouldKeepByHygiene(ptr, rawText, hygieneCtx)) continue;
                const safeText = viewerCtx.nonOwner ? redactForViewer(rawText, viewerCtx.viewer) : rawText;
                const baseOverlap = evaluateTextOverlap(safeText, intent, units);
                const subOverlap = evaluateTextOverlap(safeText + ' ' + qTerm, intent, units);
                // Discount lexical score by 0.88; NEVER promote exactSymbolCoverage!
                const discountedLex = Number((Math.max(baseOverlap.lexicalCoverage, subOverlap.lexicalCoverage * 0.88)).toFixed(6));
                const discountedWLex = Number((Math.max(baseOverlap.weightedLexicalCoverage, subOverlap.weightedLexicalCoverage * 0.88)).toFixed(6));
                const overlap = {
                  ...baseOverlap,
                  lexicalCoverage: Math.min(1, discountedLex),
                  weightedLexicalCoverage: Math.min(1, discountedWLex),
                  onlyGenericHits: false,
                };
                // Gate: require weightedLex >= 0.25 or co-occurrence with another non-generic term
                if (overlap.weightedLexicalCoverage < 0.25 && baseOverlap.weightedLexicalCoverage <= 0) continue;
                const bm25 = bm25ByRid.get(Number(r.rid)) ?? 0;
                const candidate = {
                  key,
                  kind: 'echo_word',
                  surface: 'words',
                  ptr,
                  echoSourceId: r.echo_source_id,
                  namespace: srcNs,
                  wordOrd: Number(r.word_ord),
                  session: r.session,
                  seq: Number(r.seq),
                  t: r.t,
                  role: r.role || null,
                  kindRaw: r.kind,
                  text: safeText,
                  snippet: safeText.length > 280 ? safeText.slice(0, 280) + '…' : safeText,
                  authority: 'echo_word',
                  superseded: false,
                  supersededBy: null,
                  validUntil: null,
                  viaHomophoneFrom: qTerm,
                  viaHomophoneTo: mTerm,
                  bm25,
                  overlap,
                  channelScore: Math.max(0.30, (overlap.weightedLexicalCoverage * 1.8) + 0.25),
                };
                if (!withinRetrievalScope(candidate, opts)) continue;
                ftsRes.items.push(candidate);
                existingKeys.add(key);
                hpAdded += 1;
              }
            }
          }
          if (hpAdded > 0) {
            ftsRes.status.available = true;
            ftsRes.status.count = ftsRes.items.length;
            ftsRes.status.homophoneRescued = hpAdded;
          }
        }
      }
    } catch { /* 同音专名回退异常绝不阻断主检索 */ }
  }

  if (temporalSpec.ordinalAnchor) {
    const visibilityOptions = {
      topK: Number.MAX_SAFE_INTEGER,
      keepUnknown: opts.strictOrdinalCut !== true,
    };
    ftsRes.items = filterByOrdinalVisibility(ftsRes.items, temporalSpec, visibilityOptions);
    vecRes.items = filterByOrdinalVisibility(vecRes.items, temporalSpec, visibilityOptions);
    ledgerRes.items = filterByOrdinalVisibility(ledgerRes.items, temporalSpec, visibilityOptions);
    hopfieldRes.items = filterByOrdinalVisibility(hopfieldRes.items, temporalSpec, visibilityOptions);
  }

  const cascadeStats = applyCascadingSupersede(
    ftsRes.items,
    vecRes.items,
    ledgerRes.items,
    ledgerRes.supersedeChains,
    intent,
    units,
    ledgerRes.makeLedgerItem,
    ledgerRes.activeMoRefs,
    hopfieldRes.items,
    db,
  );
  if (cascadeStats.promotedLedgers > 0) {
    ledgerRes.status.count = ledgerRes.items.length;
  }

  const seedForBridge = [...ftsRes.items.slice(0, 4), ...(geometricVote ? vecRes.items.slice(0, 2) : [])];
  const bridgeRes = searchBridgeTwoHopChannel(db, q, intent, units, seedForBridge, opts, viewerCtx, hygieneCtx);
  if (temporalSpec.ordinalAnchor) {
    bridgeRes.items = filterByOrdinalVisibility(bridgeRes.items, temporalSpec, {
      topK: Number.MAX_SAFE_INTEGER,
      keepUnknown: opts.strictOrdinalCut !== true,
    });
  }

  const activeFlags = {
    fts: ftsRes.status.available,
    vector: vecRes.status.available && evidencePlan.role === 'hybrid',
    ledger: ledgerRes.status.available,
  };
  const effectiveWeights = normalizeWeightsForChannels(intent.weights, activeFlags);

  const effBridgeWeight = (intent.intent === 'ledger_temporal' || intent.hasTemporal)
    ? Math.min(0.15, Number.isFinite(Number(genome?.bridgeWeight)) ? Number(genome.bridgeWeight) : 0.15)
    : (Number.isFinite(Number(genome?.bridgeWeight)) ? Math.min(0.35, Number(genome.bridgeWeight)) : 0.22);

  const batchTemplateSignatures = opts.disableBatchTemplateDemote === true
    ? new Set()
    : loadBatchTemplateSignatures(db, { echoSourceId: opts.echoSourceId || null });

  const effHopfieldWeight = Number.isFinite(Number(opts.hopfieldWeight))
    ? Math.max(0.01, Math.min(0.20, Number(opts.hopfieldWeight)))
    : DEFAULT_HOPFIELD_WEIGHT;

  // 3. 五路动态权重 RRF 融合（k = effRrfK）+ v4.3.2 Shortlist 有向信息继承重排
  const directedInheritanceSummary = {};
  const rawFusedCandidates = fuseHybridCandidates({
    ftsItems: ftsRes.items,
    vectorItems: vecRes.items,
    ledgerItems: ledgerRes.items,
    bridgeItems: bridgeRes.items,
    hopfieldItems: hopfieldRes.items,
    weights: effectiveWeights,
    intent,
    query: q,
    temporalSpec,
    selectionLimit: limit,
    supersededMap: ledgerRes.supersededMap,
    supersededPenalty: opts.supersededPenalty,
    k: effRrfK,
    ledgerNormFloor: Number.isFinite(Number(genome?.ledgerNormFloor)) ? Number(genome.ledgerNormFloor) : 0.65,
    ledgerNormSlope: Number.isFinite(Number(genome?.ledgerNormSlope)) ? Number(genome.ledgerNormSlope) : 0.45,
    exactSymbolBoost: Number.isFinite(Number(genome?.exactSymbolBoost)) ? Number(genome.exactSymbolBoost) : 0.65,
    negationBoost: effNegationBoost,
    bridgeWeight: effBridgeWeight,
    hopfieldWeight: effHopfieldWeight,
    batchTemplateSignatures,
    enableDirectedInheritance: opts.enableDirectedInheritance,
    disableDirectedInheritance: opts.disableDirectedInheritance === true,
    directedInheritanceTopN: opts.directedInheritanceTopN,
    directedInheritanceOpts: opts.directedInheritanceOpts || null,
    directedInheritanceSummaryOut: directedInheritanceSummary,
    evidencePlan,
    includeAttempts: opts.includeAttempts === true,
  });

  const priors = !nonOwner && Array.isArray(opts.l0Hits) ? opts.l0Hits : [];
  const warnings = !nonOwner && Array.isArray(opts.l0WarningItems) ? opts.l0WarningItems : [];
  let liveL0 = priors.length || warnings.length
    ? refreshLedgerEvidence(db, priors, warnings, rawFusedCandidates, opts, viewerCtx, hygieneCtx) : null;
  let ledgerChanged = liveL0?.ledgerChanged ?? false;
  if (ledgerChanged) rawFusedCandidates.sort((a, b) => b.score - a.score);
  if (liveL0 && opts.useL0Boost !== false) {
    mergeL0Priors(rawFusedCandidates, liveL0.l0Hits, intent, units, hygieneCtx, effRrfK);
  }

  // 3b. 融合后对全渠道候选补扫内联负路由条件（保证含内联 "不适用于:" 的对话/级联晋升条目也严格遵守条件级负路由）
  let fusedCandidates = rawFusedCandidates.filter((item) => {
    const ptr = item.ptr || item.key || '';
    const moId = item.kind === 'mo_ledger' ? item.rowId : null;
    return withinRetrievalScope(item, opts) && !checkNegativeConditionForCandidate(ptr, moId, String(item.text || item.snippet || ''), q, conditionCtx);
  });

  // 3c. 可选轻派生线索层（默认关闭；仅作门牌路由提示，必须按门牌回源 ECHO 原文，绝不替代原文交付）
  let derivedClueLayerDiag = null;
  if (opts.enableDerivedClueLayer === true) {
    const baselineTokens = fusedCandidates.reduce((acc, c) => acc + estimateRoughTokens(c.text || c.snippet || ''), 0);
    const clueRes = resolveDerivedClueLayer(db, q, {
      ...opts,
      intent,
      baselineInjectedTokens: baselineTokens,
    });
    const existingByPtr = new Map();
    for (const c of fusedCandidates) {
      if (c.ptr) existingByPtr.set(normalizeAnchorPtr(c.ptr) || c.ptr, c);
    }
    const maxFusedScore = fusedCandidates.reduce((m, c) => Math.max(m, Number(c.score) || 0), 0);
    const clueBaseScore = maxFusedScore > 0 ? Number((maxFusedScore * 0.85).toFixed(6)) : Number((1 / (effRrfK + 1)).toFixed(6));
    let injectedNewOriginals = 0;
    for (const orig of clueRes.items) {
      if (!withinRetrievalScope(orig, opts)) continue;
      const normP = normalizeAnchorPtr(orig.ptr) || orig.ptr;
      if (existingByPtr.has(normP)) {
        const cur = existingByPtr.get(normP);
        if (Array.isArray(cur.channels) && !cur.channels.includes('derived_clue_routed')) {
          cur.channels = [...cur.channels, 'derived_clue_routed'];
        }
        cur.routedFromClueIds = orig.routedFromClueIds;
      } else if (shouldKeepByHygiene(orig.ptr, orig.text, hygieneCtx)
        && !checkNegativeConditionForCandidate(orig.ptr, orig.rowId ?? null, orig.text, q, conditionCtx)) {
        fusedCandidates.push({
          ...orig,
          surface: 'derived_clue_original',
          ranks: { fts: null, vector: null, ledger: null, bridge: null, hopfield: null },
          rrfScore: clueBaseScore,
          score: clueBaseScore,
          vectorScore: null,
          rerankScore: null,
        });
        existingByPtr.set(normP, fusedCandidates[fusedCandidates.length - 1]);
        injectedNewOriginals += 1;
      }
    }
    if (injectedNewOriginals > 0) {
      fusedCandidates.sort((a, b) => (Number(b.score) || 0) - (Number(a.score) || 0));
    }
    derivedClueLayerDiag = {
      enabled: true,
      deliveredOriginalsOnly: true,
      cluesScanned: clueRes.cluesScanned,
      cluesMatched: clueRes.cluesMatched,
      routedPtrCount: clueRes.routedPtrCount,
      resolvedOriginalCount: clueRes.resolvedOriginalCount,
      unresolvedPtrCount: clueRes.unresolvedPtrCount,
      injectedNewOriginals,
      clueOriginalResolutionRate: clueRes.clueOriginalResolutionRate,
      baselineInjectedTokens: clueRes.baselineInjectedTokens,
      clueFocusedTokens: clueRes.clueFocusedTokens,
      clueTokensSaved: clueRes.clueTokensSaved,
    };
  }

  if (temporalSpec.ordinalAnchor) {
    const keepUnknown = opts.strictOrdinalCut !== true;
    // Preserve full visible candidate pool before rerank & CRAG within-query Z calibration;
    // final slice to `limit` runs cleanly after CRAG & signed rerank.
    const ordinalFiltered = filterByOrdinalVisibility(fusedCandidates, temporalSpec, {
      topK: Number.MAX_SAFE_INTEGER,
      keepUnknown,
    });
    if (ordinalFiltered.length > 0 || fusedCandidates.length === 0 || opts.strictOrdinalCut === true) {
      fusedCandidates = ordinalFiltered;
    }
  }

  // 4. 可选 P1 Cross-Encoder 精排插件槽（含 30ms 强符号高置信快轨）
  const rerankOut = await collectRerankScores(q, fusedCandidates, opts.rerankerFn, { ...opts, intent });
  opts.checkCancelled?.();
  opts.signal?.throwIfAborted();
  // A declined or failed reranker may also have yielded to a ledger writer.
  if (rerankOut.meta.topN > 0 && (liveL0 || fusedCandidates.some(c => c.kind === 'mo_ledger' || c.cascadedFromMoId || c.ptr))) {
    liveL0 = refreshLedgerEvidence(db, liveL0?.l0Hits ?? [], liveL0?.supersededWarning?.items ?? [],
      fusedCandidates, opts, viewerCtx, hygieneCtx);
    ledgerChanged ||= liveL0.ledgerChanged;
  }
  let rankedCandidates = applyRerankScores(fusedCandidates, rerankOut, supersededPenalty);
  if (ledgerChanged) {
    // Keep newly historical items behind active evidence, even across the rerank cutoff.
    rankedCandidates = opts.excludeSuperseded === true ? rankedCandidates.filter(c => !c.superseded)
      : rankedCandidates.sort((a, b) => Number(Boolean(a.superseded)) - Number(Boolean(b.superseded)));
  }

  // 4d. P0-09: When (v, tau, g) bitemporal cut / resolution is enabled, produce the single
  //     visible, non-superseded effective evidence pool BEFORE CRAG, signed rerank, expansion, and final slice.
  let bitemporalDiagnostics = null;
  let resolvedBitemporalForCrag = opts.bitemporalResolution ?? null;
  if (opts.bitemporalCut || opts.bitemporalResolution) {
    const bitempPool = resolveBitemporalEvidencePool(rankedCandidates, {
      bitemporalCut: opts.bitemporalCut,
      bitemporalEdges: opts.bitemporalEdges,
      bitemporalResolution: opts.bitemporalResolution,
      bitemporalResolver: opts.bitemporalResolver,
    });
    if (bitempPool.failed) {
      bitemporalDiagnostics = {
        active: true,
        failed: true,
        error: bitempPool.error,
        inputCount: rankedCandidates.length,
        visibleCount: 0,
      };
      rankedCandidates = [];
      resolvedBitemporalForCrag = { failed: true, error: bitempPool.error };
    } else {
      bitemporalDiagnostics = {
        active: true,
        failed: false,
        state: bitempPool.state,
        inputCount: rankedCandidates.length,
        visibleCount: bitempPool.evidence.length,
        conflictCount: bitempPool.conflicts.length,
      };
      rankedCandidates = bitempPool.evidence;
      resolvedBitemporalForCrag = bitempPool.resolution;
    }
  }

  // 5. CRAG 三态自纠偏门控 — STRICT A3 / P0-4 INVARIANT:
  //   Evaluated strictly on PRE-SIGNED-RERANK ordering & raw evidence (rerankProb / vectorScore / zScore / FTS).
  //   Graph scores or signed reordering MUST NEVER unlock OOV hard-lock or flip CRAG verdict/confidence/abstained!
  const channels = {
    fts: ftsRes.status,
    vector: { ...vecRes.status, role: evidencePlan.role, routingReason: evidencePlan.reason },
    ledger: ledgerRes.status,
    bridge: bridgeRes.status,
    hopfield: hopfieldRes.status,
    cascade: cascadeStats,
    v31: {
      hygieneFiltered: { ...hygieneCtx.filtered },
      excludedByNegativeConditionCount: conditionCtx.excluded.length,
    },
  };
  const genomeCrag = genome ? {
    ...(Number.isFinite(Number(genome.cragHighConf)) ? { highConfidence: Number(genome.cragHighConf) } : {}),
    ...(Number.isFinite(Number(genome.cragAbstainConf)) ? { abstainConfidence: Number(genome.cragAbstainConf) } : {}),
    ...(Number.isFinite(Number(genome.cragMinLexical)) ? { minLexicalForKeep: Number(genome.cragMinLexical) } : {}),
  } : null;
  const cragContext = {
    evidenceRoute: mode,
    dispersedEvidence: evidencePlan.reason === 'long-context-ambiguity',
    thresholds: { ...genomeCrag, ...opts.cragThresholds },
    k: effRrfK,
    temporalSpec,
    ...(opts.unresolvedConflicts ? { unresolvedConflicts: opts.unresolvedConflicts } : {}),
    ...(opts.bitemporalCut ? { bitemporalCut: opts.bitemporalCut } : {}),
    ...(opts.bitemporalEdges ? { bitemporalEdges: opts.bitemporalEdges } : {}),
    ...(resolvedBitemporalForCrag ? { bitemporalResolution: resolvedBitemporalForCrag } : {}),
    ...(typeof opts.bitemporalResolver === 'function' ? { bitemporalResolver: opts.bitemporalResolver } : {}),
  };
  const preSignedCandidates = rankedCandidates;
  const geometry = effectiveCragGeometry(preSignedCandidates);
  const cragT0 = performance.now();
  const crag = evaluateCragGate({ query: q, intent, candidates: preSignedCandidates, geometry, ...cragContext });
  liveStageTimings.cragMs = roundStageMs(performance.now() - cragT0);
  emitStageTimings();

  // 5b. Top-48 Directed Signed-Edge Rerank (W3-B + A1/A2/A3):
  //   - Runs strictly AFTER CRAG verdict & OOV lock are finalized (cannot alter CRAG or evidence fields).
  //   - Skips append_only rows and their referenced frames (P0-2) and DB-ambiguous cross-source pointers (P0-1).
  //   - Preserves full IEEE-754 precision for score/signedScore + explicit signedRank (P0-3).
  //   - `opts.enableSignedRerank === false` disables graph reranking while keeping exact supersede protection intact.
  const enableSignedRerank = opts.enableSignedRerank !== false;
  const relationalMode = resolveRelationalMode(opts);
  let signedRerankSummary = {
    enabled: enableSignedRerank,
    applied: false,
    topN: 0,
    posEdgesApplied: 0,
    negEdgesApplied: 0,
    suppressedCount: 0,
    projectedCount: 0,
    skippedAppendOnly: 0,
    skippedAmbiguousCrossSource: 0,
    elapsedMs: 0,
  };
  let mathKernelEdges = [];
  let signedEdgesById = [];
  if (enableSignedRerank && rankedCandidates.length > 1 && intent?.temporalExtreme !== 'earliest') {
    const topN = Math.min(48, rankedCandidates.length);
    const head = rankedCandidates.slice(0, topN);
    const tail = rankedCandidates.slice(topN);
    const nowMs = Date.now();

    const liveSupMap = getSupersededMap(db);
    const appendOnlyMoIds = loadAppendOnlyMoIds(db);
    const dbAmbigCache = new Map();
    const enrichedSupMap = new Map();
    const refByOldId = new Map();
    for (const ch of (ledgerRes.supersedeChains || [])) {
      if (ch && ch.oldId != null && ch.oldRef && !appendOnlyMoIds.has(ch.oldId)) {
        refByOldId.set(ch.oldId, ch.oldRef);
      }
    }
    if (liveSupMap.size > 0 && tableExists(db, 'mo_ledger', true)) {
      try {
        const refRows = db.prepare("SELECT row_id, ref FROM mo_ledger WHERE ref IS NOT NULL AND ref != ''").all();
        for (const r of refRows) {
          const rid = Number(r.row_id);
          if (liveSupMap.has(rid) && !appendOnlyMoIds.has(rid) && !refByOldId.has(rid)) {
            refByOldId.set(rid, normalizeAnchorPtr(r.ref));
          }
        }
      } catch (err) {
        if (isEchoReadLocked(err)) throw err;
      }
    }
    let skippedAppendOnlyMap = 0;
    let skippedAmbiguousMap = 0;
    for (const [oldId, rec] of liveSupMap.entries()) {
      // P0-2: NEVER emit negative supersede edge targeting an append_only entry or its referenced frame
      if (appendOnlyMoIds.has(oldId)) {
        skippedAppendOnlyMap += 1;
        continue;
      }
      let safeOldRef = refByOldId.get(oldId) ?? null;
      // P0-1: NEVER emit negative edge for an unqualified ref that collides across >1 source in DB
      if (safeOldRef && isPointerAmbiguousInDb(db, safeOldRef, dbAmbigCache)) {
        safeOldRef = null;
        skippedAmbiguousMap += 1;
      }
      enrichedSupMap.set(oldId, {
        supersededBy: rec.newMoId ?? null,
        oldRef: safeOldRef,
      });
    }

    const rerankInputs = head.map((c, idx) => {
      const parsedTs = c.t ? Date.parse(c.t) : NaN;
      const ageHours = Number.isFinite(parsedTs) ? Math.max(0, (nowMs - parsedTs) / 3_600_000) : 0;
      const normPtr = normalizeAnchorPtr(c.ptr);
      const isSharedActiveAnchor = Boolean(
        c.kind !== 'mo_ledger' && normPtr && ledgerRes.activeMoRefs && ledgerRes.activeMoRefs.has(normPtr)
      );
      const isAppendOnlyItem = c.mutability === 'append_only'
        || isAppendOnlyLedgerRow(c)
        || (c.kind === 'mo_ledger' && appendOnlyMoIds.has(c.rowId));
      return {
        id: c.key || c.ptr || `cand-${idx}`,
        key: c.key,
        rowId: c.rowId,
        kind: c.kind,
        ptr: c.ptr,
        ref: c.ref,
        echoSourceId: c.echoSourceId || null,
        namespace: c.namespace || null,
        session: c.session || null,
        seq: c.seq,
        baseScore: c.score,
        ageHours,
        mutability: isAppendOnlyItem ? 'append_only' : (c.mutability || null),
        ledgerType: c.ledgerType || null,
        isSuperseded: Boolean(c.superseded),
        supersededBy: c.supersededBy ?? null,
        isSharedActiveAnchor,
      };
    });

    const edgeDiag = {};
    const signedEdges = buildExactSupersedeEdges(rerankInputs, enrichedSupMap, { diagnostics: edgeDiag });

    // Optional positive cooperative edges between an active mo_ledger row and its exact active anchor word
    const activeLedgerIdxByRef = new Map();
    for (let i = 0; i < head.length; i++) {
      const c = head[i];
      if (c.kind === 'mo_ledger' && !c.superseded && c.ref) {
        const np = normalizeAnchorPtr(c.ref);
        if (np) activeLedgerIdxByRef.set(np, i);
      }
    }
    for (let i = 0; i < head.length; i++) {
      const c = head[i];
      if (c.kind === 'mo_ledger' || c.superseded || !c.ptr) continue;
      const np = normalizeAnchorPtr(c.ptr);
      const moIdx = np ? activeLedgerIdxByRef.get(np) : undefined;
      if (moIdx !== undefined && moIdx !== i) {
        signedEdges.push({ fromIdx: moIdx, toIdx: i, kind: 'mo_anchor', polarity: 1, weight: 0.45 });
      }
    }
    if (Array.isArray(opts.signedPositiveEdges)) {
      for (const pe of opts.signedPositiveEdges) {
        if (pe && pe.polarity === 1) signedEdges.push(pe);
      }
    }
    signedEdgesById = signedEdges.map((edge) => ({
      fromId: rerankInputs[edge.fromIdx]?.id,
      toId: rerankInputs[edge.toIdx]?.id,
      kind: edge.kind,
      polarity: edge.polarity,
      weight: Number(edge.weight),
      source: edge.source || null,
      echoSourceId: rerankInputs[edge.fromIdx]?.echoSourceId || rerankInputs[edge.toIdx]?.echoSourceId || null,
    }));
    mathKernelEdges = signedEdges.map((edge) => ({
      fromId: rerankInputs[edge.fromIdx]?.id,
      toId: rerankInputs[edge.toIdx]?.id,
      weight: Number(edge.weight) * (edge.polarity === -1 ? -1 : 1),
    }));

    if (signedEdges.length > 0) {
      const srRes = signedEdgeRerank(rerankInputs, signedEdges, opts.signedRerankOpts || {});
      const hasEffectiveEdges = srRes.stats.posEdgesApplied > 0 || srRes.stats.negEdgesApplied > 0;
      signedRerankSummary = {
        enabled: true,
        applied: hasEffectiveEdges,
        topN,
        posEdgesApplied: srRes.stats.posEdgesApplied,
        negEdgesApplied: srRes.stats.negEdgesApplied,
        suppressedCount: srRes.stats.suppressedCount,
        projectedCount: srRes.stats.projectedCount,
        skippedAppendOnly: skippedAppendOnlyMap + (edgeDiag.skippedAppendOnly || 0) + (srRes.stats.skippedAppendOnly || 0),
        skippedAmbiguousCrossSource: skippedAmbiguousMap + (edgeDiag.skippedAmbiguousCrossSource || 0),
        elapsedMs: Number(srRes.stats.elapsedMs.toFixed(4)),
      };
      if (hasEffectiveEdges) {
        // P0-3: Preserve full IEEE-754 precision on rankScore/signedScore + explicit signedRank so
        // tiny positive scores (e.g. 5e-8 vs 2.5e-8) NEVER collapse equal under 6-decimal rounding.
        const reorderedHead = srRes.items.map((srItem) => {
          const orig = head[srItem.originalIdx];
          const nextRankScore = srItem.rankScore;
          return {
            ...orig,
            _mathKernelNodeId: String(rerankInputs[srItem.originalIdx]?.id ?? `cand-${srItem.originalIdx}`),
            evidenceScore: orig.evidenceScore ?? orig.score,
            rankScore: nextRankScore,
            signedScore: nextRankScore,
            signedDelta: nextRankScore - orig.score,
            signedRank: srItem.signedRank,
            suppressionTier: srItem.suppressionTier,
            suppressedBy: srItem.suppressedBy ?? orig.suppressedBy ?? null,
            score: orig.score,
          };
        });
        if (ledgerChanged) {
          reorderedHead.sort((a, b) => {
            const supDiff = Number(Boolean(a.superseded)) - Number(Boolean(b.superseded));
            if (supDiff !== 0) return supDiff;
            const rankA = Number.isFinite(a.rankScore) ? a.rankScore : a.score;
            const rankB = Number.isFinite(b.rankScore) ? b.rankScore : b.score;
            if (rankB !== rankA) return rankB - rankA;
            return (a.signedRank ?? 0) - (b.signedRank ?? 0);
          });
        }
        rankedCandidates = [...reorderedHead, ...tail];
      }
    } else {
      signedRerankSummary.skippedAppendOnly = skippedAppendOnlyMap + (edgeDiag.skippedAppendOnly || 0);
      signedRerankSummary.skippedAmbiguousCrossSource = skippedAmbiguousMap + (edgeDiag.skippedAmbiguousCrossSource || 0);
    }
  }

  // 5b-residual: ECHO v4.3 Orthogonal Residual Second-Hop Retrieval (默认关闭，显式或联动开启)
  const residualSecondHopEnabled = geometricVote && isResidualSecondHopEnabled(opts, intent, q);
  let residualHopDiagnostics = null;
  let residualScoreByKey = new Map();
  let residualEntityClosureByPair = new Map();
  let residualBridgeEdges = [];
  let residualCandidateVectorsByKey = new Map();

  if (residualSecondHopEnabled && rankedCandidates.length > 0) {
    const resStage = await runResidualSecondHopStage(
      db,
      q,
      intent,
      units,
      rankedCandidates,
      vecRes,
      opts,
      viewerCtx,
      hygieneCtx,
      conditionCtx,
    );
    residualHopDiagnostics = resStage.diagnostics;
    residualScoreByKey = resStage.residualScoreByKey;
    residualEntityClosureByPair = resStage.entityClosureByPair;
    residualBridgeEdges = resStage.bridgeEdges;
    residualCandidateVectorsByKey = resStage.candidateVectorsByKey || new Map();

    if (resStage.bridgedItems.length > 0) {
      // Keep direct top-1 anchor intact while placing high-scoring residual bridges inside the relational head window
      const insertAt = Math.min(rankedCandidates.length, Math.max(1, Number(opts.residualAnchorLimit) || 4));
      rankedCandidates = [
        ...rankedCandidates.slice(0, insertAt),
        ...resStage.bridgedItems,
        ...rankedCandidates.slice(insertAt),
      ];
    }
    // Annotate existing candidates with residual score metadata (non-mutating copy)
    if (residualScoreByKey.size > 0) {
      rankedCandidates = rankedCandidates.map((item) => {
        const key = String(item.key || item.ptr || '');
        const rec = residualScoreByKey.get(key);
        if (!rec) return item;
        return {
          ...item,
          residualSecondHopScore: Number(rec.score.toFixed(6)),
          residualCosine: Number(rec.residualCosine.toFixed(6)),
          residualERare: Number(rec.eRare.toFixed(6)),
          residualSExact: Number(rec.sExact.toFixed(6)),
        };
      });
    }
  }

  // 5b-rel: ECHO v4.3 Self-Driving Relational Rerank & Independent Non-Backtracking Operator (默认灰度 'off'，零行为变更)
  // S2 Root-Cause 2 fix (D08 causal multi-hop): only promote relationalMode='off' to 'on' on
  // EXPLICIT residual opt-in (enableResidualSecondHop:true / AGENT_SOUL_ECHO_RESIDUAL_HOP=on),
  // never from implicit causal/evolution keyword detection (recovered +204/-1 BGE, +348/-11 window).
  const explicitResidualOptIn = opts.enableResidualSecondHop === true
    || ['on', '1', 'true'].includes(String(process.env.AGENT_SOUL_ECHO_RESIDUAL_HOP || '').trim().toLowerCase());
  const effectiveRelationalMode = (relationalMode === 'off' && explicitResidualOptIn && opts.relationalMode !== 'off')
    ? 'on'
    : relationalMode;
  let relationalRerankSummary = {
    mode: effectiveRelationalMode,
    applied: false,
    candidateCount: 0,
    expandedSubgraphNodes: 0,
    historicalBridgeEdgesLoaded: 0,
    vectorizedCount: 0,
    hops: 0,
    rounds: 0,
    rho: 0,
    gamma: 0.70,
    residual: 0,
    deltaL1: 0,
    certifiedErrorBound: 0,
    errorBound: 0,
    directionStatsSource: null,
    orderChangeRate: 0,
    top10Displacement: 0,
    legacyGlobalScaleC: 1,
    globalVsLocalDiffRatio: 0,
    lowDegreeCollateralFree: true,
    gateClosedRate: 0,
    implicitEdgesDisabled: false,
    implicitDisableReason: null,
    atomicGroupCount: 0,
    pairCouplingCount: 0,
    top1Changed: false,
    orderChanged: false,
    elapsedMs: 0,
  };
  if ((effectiveRelationalMode === 'shadow' || effectiveRelationalMode === 'on') && rankedCandidates.length > 0) {
    const relT0 = performance.now();
    const relTopN = Math.min(48, rankedCandidates.length);
    let relHead = rankedCandidates.slice(0, relTopN);
    const relTail = rankedCandidates.slice(relTopN);
    const relCtx = geometricVote ? vecRes.relationalContext : null;
    const relQueryVec = geometricVote ? (relCtx?.qVec || opts.queryVector || null) : null;
    const relQueryDim = relQueryVec && Number.isFinite(Number(relQueryVec.length)) ? Number(relQueryVec.length) : 0;
    const projRefs = relCtx?.projectedRefsBySource || null;
    const rawActiveFrame = opts.isotropyFrame || relCtx?.activeFrame || null;
    const activeFrame = (rawActiveFrame && rawActiveFrame.mu && relQueryDim > 0 && rawActiveFrame.mu.length === relQueryDim)
      ? rawActiveFrame
      : null;

    // 48 -> 320 local subgraph expansion along authorized historical_bridge edges (when graphDb or historicalBridgeEdges supplied)
    const maxSubgraphNodes = Math.max(48, Math.min(320, Number(opts.relationalOpts?.maxSubgraphNodes) || 320));
    let bridgeEdgesRaw = Array.isArray(opts.historicalBridgeEdges) ? opts.historicalBridgeEdges.slice() : [];
    const seedPtrs = relHead.map((c) => c.ptr).filter(Boolean);
    if (opts.graphDb && seedPtrs.length > 0) {
      const dbBridges = loadHistoricalBridgeEdges(opts.graphDb, {
        echoSourceId: opts.echoSourceId || null,
        ptrs: seedPtrs,
        validAtMs: opts.bitemporalCut?.validAt ?? opts.validAtMs ?? null,
        knownAtMs: opts.bitemporalCut?.knownAt ?? opts.knownAtMs ?? null,
        governanceVersion: opts.bitemporalCut?.governanceVersion ?? opts.governanceVersion ?? null,
        limit: 640,
      });
      if (dbBridges.length > 0) bridgeEdgesRaw = bridgeEdgesRaw.concat(dbBridges);
    }

    const headPtrIndex = new Map();
    for (let i = 0; i < relHead.length; i += 1) {
      if (relHead[i]?.ptr) headPtrIndex.set(String(relHead[i].ptr), i);
    }
    const expandedHead = relHead.slice();
    const expandedBridgeEdges = [];
    for (const be of bridgeEdgesRaw) {
      if (!be || typeof be !== 'object') continue;
      const fPtr = String(be.fromPtr ?? be.from_ptr ?? '').trim();
      const tPtr = String(be.toPtr ?? be.to_ptr ?? '').trim();
      if (!fPtr || !tPtr || fPtr === tPtr) continue;
      const ensurePtrInSubgraph = (ptr) => {
        if (headPtrIndex.has(ptr)) return headPtrIndex.get(ptr);
        if (expandedHead.length >= maxSubgraphNodes) return undefined;
        const orig = resolveOriginalByPtrOnDb(db, ptr, { echoSourceId: be.echoSourceId || opts.echoSourceId || null });
        if (!orig || !withinRetrievalScope(orig, opts)) return undefined;
        if (opts.bitemporalCut && typeof echoTemporal.visibleAt === 'function' && !echoTemporal.visibleAt(orig, opts.bitemporalCut)) {
          return undefined;
        }
        if (hasExplicitViewer && !allowed(inferAudienceFromStorageRow(orig), viewer)) return undefined;
        if (!shouldKeepByHygiene(orig.ptr, orig.text, hygieneCtx)) return undefined;
        const nextIdx = expandedHead.length;
        const text = nonOwner ? redactForViewer(orig.text, viewer) : orig.text;
        expandedHead.push({
          ...orig,
          text,
          snippet: text.slice(0, 280),
          overlap: evaluateTextOverlap(text, intent, units),
          channels: ['historical_bridge_expanded'],
          ranks: { fts: null, vector: null, ledger: null, bridge: null, hopfield: null },
          rrfScore: 0,
          score: 0,
          evidenceScore: 0,
          rankScore: 0,
          vectorScore: null,
          rerankScore: null,
        });
        headPtrIndex.set(ptr, nextIdx);
        return nextIdx;
      };
      const fIdx = ensurePtrInSubgraph(fPtr);
      const tIdx = ensurePtrInSubgraph(tPtr);
      if (fIdx !== undefined && tIdx !== undefined && fIdx !== tIdx) {
        expandedBridgeEdges.push({
          fromIdx: fIdx,
          toIdx: tIdx,
          kind: String(be.edgeKind ?? be.edge_kind ?? 'historical_bridge'),
          polarity: 1,
          weight: Number.isFinite(Number(be.weight)) ? Number(be.weight) : 0.70,
          echoSourceId: be.echoSourceId ?? be.echo_source_id ?? null,
        });
      }
    }
    const expandedSubgraphNodes = expandedHead.length - relHead.length;
    if (expandedSubgraphNodes > 0) relHead = expandedHead;

    relationalRerankSummary.candidateCount = relHead.length;
    relationalRerankSummary.expandedSubgraphNodes = expandedSubgraphNodes;
    relationalRerankSummary.historicalBridgeEdgesLoaded = expandedBridgeEdges.length;

    const useOperatorPrimary = opts.useRelationalOperator === true
      || opts.relationalOpts?.operatorMode === 'non_backtracking'
      || residualSecondHopEnabled
      || (expandedBridgeEdges.length > 0 && (!relQueryVec || relQueryDim === 0));

    if ((relQueryVec && relQueryDim > 0) || useOperatorPrimary) {
      const idToRelIdx = new Map();
      const usedScopedKeys = new Set();
      let vectorizedCount = 0;
      const headForRel = relHead.map((c, idx) => {
        const baseId = String(c._mathKernelNodeId ?? c.key ?? c.ptr ?? `cand-${idx}`);
        if (!idToRelIdx.has(baseId)) idToRelIdx.set(baseId, idx);
        if (c.key && !idToRelIdx.has(String(c.key))) idToRelIdx.set(String(c.key), idx);
        if (c.ptr && !idToRelIdx.has(String(c.ptr))) idToRelIdx.set(String(c.ptr), idx);
        const sidStr = String(c.echoSourceId || '');
        let uniqueId = baseId;
        while (usedScopedKeys.has(`${sidStr}\u0000${uniqueId}`)) {
          uniqueId = `${baseId}#${idx}`;
        }
        usedScopedKeys.add(`${sidStr}\u0000${uniqueId}`);

        let projVec = null;
        let rawVec = null;
        if (relQueryDim > 0 && projRefs && c.echoSourceId && Number.isInteger(c.wordOrd) && Number.isInteger(c.windowOrd)) {
          const ref = projRefs.get(c.echoSourceId);
          if (ref && typeof ref.lookup === 'function') {
            try {
              const looked = ref.lookup(c.wordOrd, c.windowOrd);
              if (looked && looked.length === relQueryDim) projVec = looked;
            } catch { /* ignore */ }
          }
        }
        if (relQueryDim > 0 && !projVec && c.projectedVector && c.projectedVector.length === relQueryDim) {
          projVec = c.projectedVector;
        }
        if (relQueryDim > 0 && !projVec && c.vector && c.vector.length === relQueryDim) {
          rawVec = c.vector;
        }
        if (relQueryDim > 0 && !projVec && !rawVec && c.key && residualCandidateVectorsByKey.has(String(c.key))) {
          const cached = residualCandidateVectorsByKey.get(String(c.key));
          if (cached && cached.length === relQueryDim) rawVec = cached;
        }
        if (projVec || rawVec) vectorizedCount += 1;

        const baseRankScore = Number.isFinite(c.rankScore) ? c.rankScore : Number(c.score || 0);
        return {
          id: uniqueId,
          key: c.key || uniqueId,
          ptr: c.ptr || null,
          echoSourceId: c.echoSourceId || null,
          wordOrd: c.wordOrd,
          mutability: c.mutability || null,
          ledgerType: c.ledgerType || null,
          score: baseRankScore,
          evidenceScore: c.evidenceScore ?? c.score,
          ...(projVec ? { projectedVector: projVec } : {}),
          ...(rawVec ? { vector: rawVec } : {}),
        };
      });

      relationalRerankSummary.vectorizedCount = vectorizedCount;

      const hasResidualGraphSignal = residualSecondHopEnabled && (residualBridgeEdges.length > 0 || residualScoreByKey.size > 0);
      if (vectorizedCount >= 2 || (useOperatorPrimary && (expandedBridgeEdges.length > 0 || hasResidualGraphSignal))) {
        const posEdges = [...expandedBridgeEdges];
        const negEdges = [];
        const resolveRelIdx = (rawId) => (rawId !== undefined && rawId !== null ? idToRelIdx.get(String(rawId)) : undefined);
        for (const rbe of residualBridgeEdges) {
          const fIdx = resolveRelIdx(rbe.fromKey) ?? resolveRelIdx(rbe.fromPtr);
          const tIdx = resolveRelIdx(rbe.toKey) ?? resolveRelIdx(rbe.toPtr);
          if (fIdx !== undefined && tIdx !== undefined && fIdx !== tIdx) {
            posEdges.push({
              fromIdx: fIdx,
              toIdx: tIdx,
              directed: rbe.directed === true,
              kind: 'residual_bridge',
              polarity: 1,
              weight: rbe.weight,
              echoSourceId: rbe.echoSourceId,
              entityClosure: rbe.entityClosure,
              relationMatch: rbe.relationMatch ?? 0,
            });
          }
        }
        for (const e of signedEdgesById) {
          const fromIdx = resolveRelIdx(e.fromId);
          const toIdx = resolveRelIdx(e.toId);
          if (fromIdx === undefined || toIdx === undefined || fromIdx === toIdx) continue;
          if (e.polarity === -1) {
            negEdges.push({
              fromIdx,
              toIdx,
              newIndex: fromIdx,
              oldIndex: toIdx,
              kind: 'supersedes',
              polarity: -1,
              weight: Number.isFinite(e.weight) && e.weight > 0 ? e.weight : 1.0,
              echoSourceId: e.echoSourceId || null,
            });
          } else if (e.polarity === 1) {
            posEdges.push({
              fromIdx,
              toIdx,
              kind: e.kind || 'positive',
              polarity: 1,
              weight: Number.isFinite(e.weight) && e.weight > 0 ? e.weight : 0.45,
              echoSourceId: e.echoSourceId || null,
            });
          }
        }
        if (Array.isArray(opts.signedPositiveEdges) && signedEdgesById.length === 0) {
          for (const pe of opts.signedPositiveEdges) {
            if (!pe || pe.polarity !== 1) continue;
            const fIdx = Number.isInteger(pe.fromIdx) ? pe.fromIdx : resolveRelIdx(pe.fromId ?? pe.fromKey);
            const tIdx = Number.isInteger(pe.toIdx) ? pe.toIdx : resolveRelIdx(pe.toId ?? pe.toKey);
            if (fIdx !== undefined && tIdx !== undefined && fIdx >= 0 && fIdx < relHead.length && tIdx >= 0 && tIdx < relHead.length && fIdx !== tIdx) {
              posEdges.push({ fromIdx: fIdx, toIdx: tIdx, kind: pe.kind || 'positive', polarity: 1, weight: Number(pe.weight) || 0.45 });
            }
          }
        }

        // Build queryConditioning for runEchoRelationalOperator when residual second-hop is enabled
        let queryConditioning = opts.relationalOpts?.queryConditioning ?? null;
        if (residualSecondHopEnabled && !queryConditioning) {
          const residualScoreArr = new Float64Array(relHead.length);
          for (let i = 0; i < relHead.length; i += 1) {
            const c = relHead[i];
            const k = String(c.key || c.ptr || '');
            const rec = residualScoreByKey.get(k);
            residualScoreArr[i] = rec
              ? rec.score
              : (Number.isFinite(Number(c.residualSecondHopScore)) ? Number(c.residualSecondHopScore) : 0);
          }
          const closureMap = new Map();
          for (const [pairKey, closureVal] of residualEntityClosureByPair.entries()) {
            const [kA, kB] = pairKey.split('\u0000');
            const idxA = resolveRelIdx(kA);
            const idxB = resolveRelIdx(kB);
            if (idxA !== undefined && idxB !== undefined && idxA !== idxB) {
              const lo = Math.min(idxA, idxB);
              const hi = Math.max(idxA, idxB);
              closureMap.set(`${lo}:${hi}`, closureVal);
            }
          }
          queryConditioning = {
            residualScores: residualScoreArr,
            entityClosure: closureMap,
            relationMatch: opts.relationalOpts?.relationMatch ?? null,
          };
        }

        try {
          // Run pure-function v4.3 non-backtracking relational operator for full shadow diagnostics & bundle extraction
          const opQueryStats = opts.relationalOpts?.queryStats ?? (activeFrame && Number.isFinite(activeFrame.noiseMean) && Number.isFinite(activeFrame.noiseStd)
            ? { mean: activeFrame.noiseMean, std: activeFrame.noiseStd, sampleCount: activeFrame.sampleCount || 32, statsSource: 'isotropy_frame' }
            : null);
          const opRes = runEchoRelationalOperator({
            nodes: headForRel,
            edges: posEdges,
            queryStats: opQueryStats,
            ...(queryConditioning ? { queryConditioning } : {}),
            opts: {
              ...(opts.relationalOpts || {}),
              isotropyFrame: activeFrame,
              maxSubgraphNodes,
              ...(queryConditioning ? { queryConditioning } : {}),
            },
          });
          const opDiag = opRes?.diagnostics || {};

          const relRes = useOperatorPrimary
            ? {
              status: opRes.status,
              ranked: opRes.ranked,
              diagnostics: {
                hops: opDiag.rounds ?? 0,
                rho: opDiag.gamma ?? 0.70,
                residual: opDiag.deltaL1 ?? 0,
                certifiedErrorBound: opDiag.errorBound ?? 0,
                directionStatsSource: opDiag.hardNegativeStats?.statsSource ?? 'query_pool_hard_negatives',
              },
            }
            : selfDrivingRelationalRerank({
              queryVec: relQueryVec,
              candidates: headForRel,
              edges: posEdges,
              supersedes: negEdges,
              isotropyFrame: activeFrame,
              opts: opts.relationalOpts || {},
            });

          if (relRes && relRes.status === 'ok' && Array.isArray(relRes.ranked) && relRes.ranked.length === relHead.length) {
            // 终态精确替代 Kahn 线性化（复用 echo-signed-rerank.linearizeExactSupersessionOrder）
            const posByOrigIdx = new Map();
            relRes.ranked.forEach((item, pos) => posByOrigIdx.set(item.originalIndex, pos));
            const kahnEdges = [];
            for (const ne of negEdges) {
              const newPos = posByOrigIdx.get(ne.fromIdx);
              const oldPos = posByOrigIdx.get(ne.toIdx);
              if (newPos !== undefined && oldPos !== undefined && newPos !== oldPos) {
                kahnEdges.push({
                  newIdx: newPos,
                  oldIdx: oldPos,
                  kind: 'supersedes',
                  polarity: -1,
                  echoSourceId: ne.echoSourceId || null,
                });
              }
            }
            const linRes = linearizeExactSupersessionOrder(relRes.ranked, kahnEdges);
            const finalRelItems = linRes.items;
            const finalOrigOrder = finalRelItems.map((it) => it.originalIndex);
            const top1Changed = finalOrigOrder.length > 0 && finalOrigOrder[0] !== 0;
            const orderChanged = finalOrigOrder.some((origIdx, pos) => origIdx !== pos);
            const diag = relRes.diagnostics || {};

            const cleanAtomicGroups = Array.isArray(opRes?.bundles?.atomicGroups)
              ? opRes.bundles.atomicGroups.map((g) => ({
                groupId: String(g.groupId),
                memberIndices: g.memberIndices.slice(),
                memberIds: g.memberIds.slice(),
                kind: String(g.kind),
                isHard: Boolean(g.isHard),
                couplingWeight: Number(g.couplingWeight || 0),
              }))
              : [];
            const cleanPairCouplings = Array.isArray(opRes?.bundles?.pairCouplings)
              ? opRes.bundles.pairCouplings.map((p) => ({
                uIdx: p.uIdx,
                vIdx: p.vIdx,
                uId: String(p.uId),
                vId: String(p.vId),
                weight: Number(p.weight || 0),
                kind: String(p.kind || 'explicit'),
              }))
              : [];

            relationalRerankSummary = {
              mode: effectiveRelationalMode,
              applied: effectiveRelationalMode === 'on',
              operatorPrimary: useOperatorPrimary,
              queryConditioned: Boolean(opDiag.queryConditioned),
              subStochasticRowNorm: Boolean(opDiag.subStochasticRowNorm ?? true),
              candidateCount: relHead.length,
              expandedSubgraphNodes,
              historicalBridgeEdgesLoaded: expandedBridgeEdges.length,
              vectorizedCount,
              hops: Number(diag.hops ?? opDiag.rounds ?? 0),
              rounds: Number(opDiag.rounds ?? 0),
              rho: Number(diag.rho ?? opDiag.gamma ?? 0),
              gamma: Number(opDiag.gamma ?? 0.70),
              residual: Number(diag.residual ?? opDiag.deltaL1 ?? 0),
              deltaL1: Number(opDiag.deltaL1 ?? 0),
              certifiedErrorBound: Number(diag.certifiedErrorBound ?? opDiag.errorBound ?? 0),
              errorBound: Number(opDiag.errorBound ?? 0),
              directionStatsSource: diag.directionStatsSource ?? opDiag.hardNegativeStats?.statsSource ?? null,
              orderChangeRate: Number(opDiag.orderChangeRate ?? 0),
              top10Displacement: Number(opDiag.top10Displacement ?? 0),
              legacyGlobalScaleC: Number(opDiag.legacyGlobalScaleC ?? 1),
              globalVsLocalDiffRatio: Number(opDiag.globalVsLocalDiffRatio ?? 0),
              lowDegreeCollateralFree: Boolean(opDiag.lowDegreeCollateralFree ?? true),
              gateClosedRate: Number(opDiag.gateClosedRate ?? 0),
              implicitEdgesDisabled: Boolean(opDiag.implicitEdgesDisabled),
              implicitDisableReason: opDiag.implicitDisableReason ?? null,
              atomicGroupCount: cleanAtomicGroups.length,
              pairCouplingCount: cleanPairCouplings.length,
              bundles: {
                atomicGroups: cleanAtomicGroups,
                pairCouplings: cleanPairCouplings,
              },
              top1Changed,
              orderChanged,
              elapsedMs: Number((performance.now() - relT0).toFixed(4)),
            };

            if (effectiveRelationalMode === 'on') {
              const reorderedRelHead = finalRelItems.map((relItem) => {
                const orig = relHead[relItem.originalIndex];
                // 严格保留 evidenceScore 与 score 不被覆盖，所有关系重排诊断字段纯 JSON 可克隆
                const cleanProv = relItem.relationalProvenance ? {
                  retrievalRole: relItem.relationalProvenance.retrievalRole,
                  hops: Number(relItem.relationalProvenance.hops ?? relItem.relationalProvenance.rounds ?? 0),
                  rho: Number(relItem.relationalProvenance.rho ?? relItem.relationalProvenance.gamma ?? 0),
                  certifiedErrorBound: Number(relItem.relationalProvenance.certifiedErrorBound ?? relItem.relationalProvenance.errorBound ?? 0),
                  propagatedZ: Number(relItem.relationalProvenance.propagatedZ ?? relItem.propagatedZ ?? 0),
                  topContributors: Array.isArray(relItem.relationalProvenance.topContributors)
                    ? relItem.relationalProvenance.topContributors.map((tc) => ({
                      fromIndex: tc.fromIndex,
                      fromId: tc.fromId ?? null,
                      weight: Number(tc.weight ?? 0),
                      contribution: Number(tc.contribution ?? 0),
                    }))
                    : [],
                } : null;
                return {
                  ...orig,
                  evidenceScore: orig.evidenceScore ?? orig.score,
                  score: orig.score,
                  rankScore: relItem.rankScore,
                  retrievalRole: orig.retrievalRole === 'residual_bridge' ? 'residual_bridge' : (relItem.retrievalRole || 'direct'),
                  ...(cleanProv ? { relationalProvenance: cleanProv } : {}),
                };
              });
              if (ledgerChanged) {
                const activePart = reorderedRelHead.filter((x) => !x.superseded);
                const supPart = reorderedRelHead.filter((x) => x.superseded);
                rankedCandidates = [...activePart, ...supPart, ...relTail];
              } else {
                rankedCandidates = [...reorderedRelHead, ...relTail];
              }
            }
          }
        } catch {
          relationalRerankSummary.elapsedMs = Number((performance.now() - relT0).toFixed(4));
        }
      }
    }
  }

  // 5b-cal: Unified 6-D Evidence Feature Vector & Calibration Scale (active when residualSecondHop or explicit calibration requested)
  const emitEvidenceCalibration = residualSecondHopEnabled || opts.includeEvidenceCalibration === true || Boolean(opts.calibrationProfile);
  let calibrationScale = null;
  if (emitEvidenceCalibration) {
    const calProfile = opts.calibrationProfile || null;
    const probeCal = calibrateEvidenceFeatures([0, 0, 0, 0, 0, 0], calProfile);
    calibrationScale = probeCal.scale;
    rankedCandidates = rankedCandidates.map((item) => {
      const lexicalFeat = Math.max(
        0,
        Math.min(1, Math.max(
          Number(item.overlap?.weightedLexicalCoverage ?? item.overlap?.lexicalCoverage ?? 0) || 0,
          Number(item.overlap?.exactSymbolCoverage ?? 0) || 0,
        )),
      );
      const rawSem = item.rerankScore ?? item.vectorScore ?? item.rawScore ?? 0;
      const semanticFeat = Math.max(0, Math.min(1, Number.isFinite(Number(rawSem)) ? Number(rawSem) : 0));
      const rawGraph = item.relationalProvenance?.propagatedZ
        ?? (Array.isArray(item.channels) && (item.channels.includes('bridge') || item.channels.includes('historical_bridge_expanded')) ? 0.5 : 0);
      const graphFeat = Math.max(0, Math.min(1, Number.isFinite(Number(rawGraph)) ? Number(rawGraph) : 0));
      const key = String(item.key || item.ptr || '');
      const rawRes = item.residualSecondHopScore ?? residualScoreByKey.get(key)?.score ?? 0;
      const residualFeat = Math.max(-1, Math.min(1, Number.isFinite(Number(rawRes)) ? Number(rawRes) : 0));
      const temporalFeat = item.superseded
        ? -0.5
        : Math.max(-1, Math.min(1, Number.isFinite(Number(item.temporalBoost)) ? Number(item.temporalBoost) : 0));
      const hasGroundedProvenance = Boolean(item.echoSourceId && item.ptr);
      const provenanceFeat = item.kind === 'mo_ledger'
        ? (item.superseded ? 0.15 : 0.95)
        : (hasGroundedProvenance ? 0.70 : 0.30);

      const cal = calibrateEvidenceFeatures(
        [lexicalFeat, semanticFeat, graphFeat, residualFeat, temporalFeat, provenanceFeat],
        calProfile,
      );
      return {
        ...item,
        evidenceFeatures: cal.features.map((x) => Number(x.toFixed(6))),
        evidenceLogOddsNats: Number(cal.logOddsNats.toFixed(6)),
        evidenceProb: Number(cal.prob.toFixed(6)),
        calibrationScale: cal.scale,
      };
    });
  }

  const mathKernelOut = applyCoherentInterferenceRerank(rankedCandidates, mathKernelEdges, opts);
  rankedCandidates = mathKernelOut.candidates;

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
    rawScore: item.rawScore,
    zScore: item.zScore,
    geometry: item.geometry,
    rerankProb: item.rerankProb,
    l0Boost: item.l0Boost,
    ...(item.hopfieldScore !== undefined && item.hopfieldScore !== null ? { hopfieldScore: Number(item.hopfieldScore.toFixed(6)) } : {}),
    channels: Array.isArray(item.channels) ? item.channels : [],
    ranks: item.ranks,
    authority: item.authority,
    superseded: Boolean(item.superseded),
    supersededBy: item.supersededBy ?? null,
    suppressedBy: item.suppressedBy ?? null,
    temporalBoost: Number.isFinite(item.temporalBoost) ? item.temporalBoost : 0,
    ...(item.temporalRole ? { temporalRole: item.temporalRole } : {}),
    ...(item.historyOrderRank !== undefined ? { historyOrderRank: item.historyOrderRank } : {}),
    ...(item.temporalProvenance ? { temporalProvenance: item.temporalProvenance } : {}),
    ...(Number.isFinite(item.temporalConflictDelta) ? { temporalConflictDelta: item.temporalConflictDelta } : {}),
    signedDelta: Number.isFinite(item.signedDelta) ? item.signedDelta : null,
    crag: item.crag || null,
    ...(item.mathKernelProvenance ? { mathKernelProvenance: item.mathKernelProvenance } : {}),
    ...(item.evidenceScore !== undefined ? { evidenceScore: item.evidenceScore } : {}),
    ...(item.rankScore !== undefined ? { rankScore: item.rankScore } : {}),
    ...(item.retrievalRole ? { retrievalRole: item.retrievalRole } : {}),
    ...(item.continuationAnchor ? { continuationAnchor: item.continuationAnchor } : {}),
    ...(item.relationalProvenance ? { relationalProvenance: item.relationalProvenance } : {}),
    ...(item.residualSecondHopScore !== undefined ? { residualSecondHopScore: item.residualSecondHopScore } : {}),
    ...(item.residualCosine !== undefined ? { residualCosine: item.residualCosine } : {}),
    ...(item.residualERare !== undefined ? { residualERare: item.residualERare } : {}),
    ...(item.residualSExact !== undefined ? { residualSExact: item.residualSExact } : {}),
    ...(Array.isArray(item.evidenceFeatures) ? { evidenceFeatures: item.evidenceFeatures } : {}),
    ...(item.evidenceLogOddsNats !== undefined ? { evidenceLogOddsNats: item.evidenceLogOddsNats } : {}),
    ...(item.evidenceProb !== undefined ? { evidenceProb: item.evidenceProb } : {}),
    ...(item.calibrationScale ? { calibrationScale: item.calibrationScale } : {}),
    ...(item.fallbackFromModelKey !== undefined ? { fallbackFromModelKey: item.fallbackFromModelKey } : {}),
    ...(item.signedScore !== undefined ? { signedScore: item.signedScore, signedDelta: item.signedDelta } : {}),
    ...(item.signedRank !== undefined ? { signedRank: item.signedRank } : {}),
    ...(item.suppressionTier !== undefined ? { suppressionTier: item.suppressionTier } : {}),
    ...(item.appendOnlySupersedeBlocked ? { appendOnlySupersedeBlocked: true } : {}),
    ...(item.cascadeMatchMode ? { cascadeMatchMode: item.cascadeMatchMode } : {}),
    ...(item.lexicalSupersedeDiagnostic ? { lexicalSupersedeDiagnostic: item.lexicalSupersedeDiagnostic } : {}),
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
    ...(item.hitWindowText ? { hitWindowText: item.hitWindowText } : {}),
    ...(item.batchTemplateDemoted ? { batchTemplateDemoted: true } : {}),
    ...(item.viaToolPtr ? { viaToolPtr: item.viaToolPtr, viaToolSymbol: item.viaToolSymbol } : {}),
    ...(item.viaHomophoneFrom ? { viaHomophoneFrom: item.viaHomophoneFrom, viaHomophoneTo: item.viaHomophoneTo } : {}),
    ...(item.deonticGuard ? { deonticGuard: item.deonticGuard } : {}),
    rowId: item.rowId !== undefined ? item.rowId : null,
    ledgerType: item.ledgerType || null,
    ref: item.ref || null,
    snippet: item.snippet || '',
    exactSymbolsMatched: item.overlap ? item.overlap.matchedSymbols : [],
    lexicalCoverage: item.overlap ? Number(item.overlap.lexicalCoverage.toFixed(4)) : 0,
    weightedLexicalCoverage: item.overlap ? Number((item.overlap.weightedLexicalCoverage ?? item.overlap.lexicalCoverage ?? 0).toFixed(4)) : 0,
    onlyGenericHits: Boolean(item.overlap && item.overlap.onlyGenericHits),
    ...(item.semanticProposal ? { semanticProposal:true } : {}),
    ...(item.speakerSupport ? {speakerSupport:item.speakerSupport} : {}),
    ...(item.selectorSupport ? {selectorSupport:item.selectorSupport} : {}),
    ...(item.directedTypedSupport !== undefined ? { directedTypedSupport:item.directedTypedSupport, directedContradiction:item.directedContradiction } : {}),
    ...(item.directedCoverage !== undefined ? { directedCoverage: item.directedCoverage } : {}),
    ...(item.directedAsymmetry !== undefined ? { directedAsymmetry: item.directedAsymmetry } : {}),
    ...(item.directedRescueGain !== undefined ? { directedRescueGain: item.directedRescueGain } : {}),
    ...(item.directedConflictRate !== undefined ? { directedConflictRate: item.directedConflictRate } : {}),
    ...(item.directedConflictC ? { directedConflictC: item.directedConflictC } : {}),
    ...(item.directedLift !== undefined ? { directedLift: item.directedLift } : {}),
    ...(item.directedState ? { directedState: item.directedState } : {}),
    ...(item.directedRescued ? { directedRescued: true } : {}),
    ...(item.directedEvolutionAware ? { directedEvolutionAware: true } : {}),
  });

  // ECHO-4.7-B: Read-only deonticGuard (never alters CRAG verdict or negationBoost)
  const deonticGuard = !crag.abstained
    ? evaluateDeonticGuard(q, rankedCandidates.slice(0, 12), intent)
    : null;
  if (deonticGuard && deonticGuard.triggered && deonticGuard.evidencePtr) {
    for (const item of rankedCandidates) {
      if ((item.ptr || item.key) === deonticGuard.evidencePtr) {
        item.deonticGuard = deonticGuard;
        break;
      }
    }
  }

  // ECHO-4.7-C Part 1: Reuse read-only epistemicHint computed inside evaluateCragGate
  // (strictly NEVER mutates crag.verdict / confidence / abstained / cragState / locks!)
  const epistemicHint = crag?.epistemicHint ?? computeEpistemicHint(q, crag, preSignedCandidates);

  // Post-gate only. Keep scope, authority, temporal cuts and top-1 intact.
  const continuation = continueFromStore(db, q, rankedCandidates, {
    limit: Number.isSafeInteger(opts.continuationLimit)
      ? Math.max(1, Math.min(limit, opts.continuationLimit)) : limit,
    protectedPtr: deonticGuard?.evidencePtr,
    trusted: hasExplicitViewer && !nonOwner && opts.viewer?.role === 'owner' &&
      viewer?.role === 'owner' && viewer.scene === 'direct',
    disabled: crag.abstained || crag.conflicts?.length > 0 || opts.continuation === false ||
      opts.includeQuarantined === true || opts.includeTranscripts === true ||
      !!opts.bitemporalCut || !!opts.bitemporalResolution || !!opts.unresolvedConflicts?.length ||
      process.env.AGENT_SOUL_ECHO_CONTINUATION === '0' || !!temporalSpec.ordinalAnchor ||
      opts.includeNonDialogue === true || !!opts.rerankerFn || opts.includeInjected === true,
    // Reuse the authorised local FTS path, never the embedder, the LLM or
    // the external reranker. A child query may only narrow the parent.
    lookup: opts.enableBridgeTwoHop === false || opts.continuationLookup === false ||
      opts.signal?.aborted || !!opts.bitemporalEdges?.length || intent.hasNegation ||
      deonticGuard?.triggered || opts.includeAttempts === true ? null : (label, anchor, _scope, accepts) => {
      const probe = { ...opts, echoSourceId: anchor.echoSourceId, ftsCandidateLimit: 30, limit: 8 };
      const child = classifyQueryIntent(label);
      const parts = extractQueryUnits(label, child);
      overlapState.set(parts, { score: compileSingleDocumentBm25f(label), memo: new Map() });
      const hygiene = { ...hygieneCtx, quarantinedSet: loadActiveQuarantinedSet(db),
        filtered: { total: 0, injection: 0, secondhand_transcript: 0, quarantined: 0 } };
      const found = searchFtsChannel(db, label, child, parts, probe, viewerCtx, hygiene);
      if (!found.status.available || found.status.degraded || found.items.length >= probe.limit) return [];
      const filtered = found.items.filter(item => withinRetrievalScope(item, probe) &&
        accepts(item) && !checkNegativeConditionForCandidate(item.ptr, null, item.text, q, conditionCtx));
      if (filtered.length < 2 || filtered.length > 6) return [];
      const collisions = new Map();
      if (filtered.some(r => isPointerAmbiguousInDb(db, r.ptr, collisions))) return [];
      const pool = fuseHybridCandidates({
        ftsItems: filtered, weights: { fts: 1, vector: 0, ledger: 0 }, query: label, intent: child,
        selectionLimit: probe.limit, k: effRrfK, supersededMap: ledgerRes.supersededMap,
        supersededPenalty: opts.supersededPenalty, batchTemplateSignatures,
      });
      refreshLedgerEvidence(db, [], [], pool, probe, viewerCtx, hygiene);
      if (pool.length !== filtered.length || pool.some(row => row.superseded || row.suppressedBy)) return [];
      const gate = evaluateCragGate({ query: label, intent: child, candidates: pool,
        geometry: effectiveCragGeometry(pool), thresholds: cragContext.thresholds, k: effRrfK });
      if (gate.abstained || gate.conflicts?.length) return [];
      // Do not export rank, confidence or matched lexical spans from the
      // implicit label as if the caller had explicitly asked about it.
      return filtered.map(item => ({
        key: item.key, kind: item.kind, surface: item.surface, ptr: item.ptr, session: item.session,
        seq: item.seq, t: item.t, role: item.role, wordOrd: item.wordOrd, echoSourceId: item.echoSourceId,
        text: item.text, snippet: item.snippet, channels: ['fts'], ranks: {}, authority: 'echo_word',
        score: 0, rrfScore: 0, overlap: evaluateTextOverlap(item.text, intent, units),
      }));
    },
  });
  rankedCandidates = continuation.items;
  const finalResults = crag.abstained
    ? []
    : rankedCandidates.slice(0, limit).map((item) => cleanResultItem({
      ...item,
      crag: { verdict: crag.verdict, confidence: crag.confidence, abstained: crag.abstained, needsVerification: crag.needsVerification },
    }));

  let evidencePack = null;
  if (opts.packByInheritance === true && !crag.abstained && finalResults.length > 0) {
    const rawForPack = rankedCandidates.slice(0, limit).map((item, idx) => ({
      ...finalResults[idx],
      text: item.text || item.hitWindowText || item.snippet || '',
    }));
    evidencePack = packEchoEvidenceWithInheritance(rawForPack, {
      enableDirectedInheritance: opts.enableDirectedInheritance,
      disableDirectedInheritance: opts.disableDirectedInheritance === true,
      ...(opts.inheritancePackOpts && typeof opts.inheritancePackOpts === 'object' ? opts.inheritancePackOpts : {}),
    });
  }

  const deliveredResults = (opts.replaceResultsWithPacked === true && evidencePack)
    ? evidencePack.kept
    : finalResults;

  // Read-only structural anchor overlay (feature-gated, OFF by default, fault-isolated)
  let structuralAnchors = null;
  if (isStructuralAnchorsEnabled(opts) && !crag.abstained && deliveredResults.length > 0) {
    try {
      const anchorDocs = deliveredResults.map((item, idx) => {
        const text = String(item.hitWindowText || item.snippet || item.text || '');
        const id = String(item.ptr || item.key || item.id || `doc_${idx}`);
        const fields = extractDocumentStructuralFields({ id, text });
        return { id, text, fields };
      });
      const anchorIndex = createStructuralBm25fIndex(anchorDocs.map((d) => ({ id: d.id, text: d.text })));
      const anchorScores = anchorIndex.scoreQuery(q, { limit: Math.min(20, anchorDocs.length) });
      let orderedIds = anchorDocs.map((d) => d.id);
      let orderDiagnostics = null;
      if (anchorDocs.length >= 2) {
        const orderRes = reconstructOrderBeam2Opt(anchorDocs.map((d) => ({ id: d.id, text: d.text })));
        orderedIds = orderRes.orderedIds;
        orderDiagnostics = orderRes.diagnostics || null;
      }
      structuralAnchors = {
        enabled: true,
        ok: true,
        readOnly: true,
        docCount: anchorDocs.length,
        topMatches: anchorScores.map((s) => ({ id: s.id, score: Number((s.score || 0).toFixed(4)), anchorSelected: Boolean(s.anchorSelected) })),
        orderedIds,
        orderDiagnostics,
      };
    } catch (err) {
      structuralAnchors = {
        enabled: true,
        ok: false,
        readOnly: true,
        error: String((err && err.message) || err).slice(0, 180),
      };
    }
  }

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
      temporalExtreme: intent.temporalExtreme || 'none',
    },
    weights: {
      base: intent.weights,
      effective: effectiveWeights,
      rrfK: effRrfK,
    },
    channels,
    geometry,
    ...(opts.includeCragEvidence ? { cragContext, cragEvidence: preSignedCandidates.slice(0, limit) } : {}),
    l0Hits: liveL0?.l0Hits ?? [],
    supersededWarning: liveL0?.supersededWarning ?? null,
    l0BoostApplied: rankedCandidates.some(c => c.l0Boost > 0),
    reranker: rerankOut.meta,
    signedRerank: signedRerankSummary,
    directedInheritance: directedInheritanceSummary,
    evidencePlan,
    ...(evidencePack ? { evidencePack } : {}),
    ...(effectiveRelationalMode !== 'off' || opts.includeRelationalDiagnostics === true ? { relationalRerank: relationalRerankSummary } : {}),
    ...(residualHopDiagnostics ? { residualHopDiagnostics } : {}),
    ...(calibrationScale ? { calibrationScale } : {}),
    ...(derivedClueLayerDiag ? { derivedClueLayer: derivedClueLayerDiag } : {}),
    ...(bitemporalDiagnostics ? { bitemporalDiagnostics } : {}),
    ...(structuralAnchors ? { structuralAnchors } : {}),
    ...(continuation.summary.active ? { continuation: continuation.summary } : {}),
    mathKernelProvenance: mathKernelOut.summary,
    crag,
    ...(deonticGuard ? { deonticGuard } : {}),
    ...(epistemicHint ? { epistemicHint } : {}),
    verdict: crag.verdict,
    decision: crag.decision ?? crag.verdict,
    cragState: crag.cragState,
    conflicts: crag.conflicts || [],
    confidence: crag.confidence,
    abstained: crag.abstained,
    abstainReason: crag.abstainReason,
    counts: {
      returned: deliveredResults.length,
      fused: rankedCandidates.length,
      fts: ftsRes.status.count,
      vector: vecRes.status.count,
      ledger: ledgerRes.status.count,
      hopfield: hopfieldRes.status.count,
      suppressed: crag.abstained ? rankedCandidates.length : Math.max(0, rankedCandidates.length - deliveredResults.length),
    },
    results: deliveredResults,
    items: deliveredResults,
    meta: {
      ledgerChanged,
      hygieneFiltered: { ...hygieneCtx.filtered },
      excludedByNegativeCondition: conditionCtx.excluded,
      evolution: deliveredResults.length > 0 ? buildReadOnlyEvolutionTimeline(deliveredResults) : null,
    },
    stageTimings: {
      ...liveStageTimings,
      totalMs: roundStageMs(performance.now() - perfT0),
    },
    ms: Date.now() - t0,
  };

  if (opts.returnAbstainedCandidates === true && crag.abstained) {
    payload.rawCandidates = rankedCandidates.slice(0, limit).map(cleanResultItem);
  }

  return payload;
}
