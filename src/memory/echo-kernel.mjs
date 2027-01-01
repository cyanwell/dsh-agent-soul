// src/memory/echo-kernel.mjs —— AgentSoul v3.0 统一记忆神经总线（EchoMemoryKernel）
// ============================================================================
// 将 ECHO v3.0 全栈子引擎收编为唯一中枢，彻底消除孤立模块与重复查库：
//   1. L0 脊髓反射弧 (<5ms) + L1 四路混合直觉 (FTS5/Vector/Ledger/Bridge-2Hop + CRAG) + L2 海马体深潜 (ONNX Reranker)；
//   2. 与换气 v3.0 双向契约：自动避让当前热工作集 activePtrs（零重复灌入），优先回页刚被换出的 pagedOutPtrs；
//   3. observeOutcome() 记录回合引用诊断，人工治理独立执行。
//   4. 宏观 Darwin-ECHO 权重竞争进化 + LLM 判官双序盲评（默认关闭自动烧额度，仅手动触发或用户显式开启每周开关，强脱敏、单轮 ≤ 20 题、20 代一键回滚）；
//   5. 统一 echo_trace 实时遥测环形缓冲，供桌面端与 Web 端「ECHO 神经观测台」毫秒级可视化。

import fs from 'node:fs';
import { reviewDelivery, explainDeliveryGap, describeAnswerCaution } from './echo-answer-chain.mjs';
import { createPulseReview } from './echo-pulse-review.mjs';
import { createDecisionShadow } from './echo-decision-shadow.mjs';
import { createDecisionGate, DEFAULT_ERB1_ENABLED } from './echo-decision-bridge.mjs';
import { createTurnRecheck } from './echo-recheck.mjs';
import {createContextScope} from './echo-context-scheduler.mjs';
import { proofKey, evaluateAsideSurfaceValue } from './echo-proof.mjs';
import { eventDiagnosticsForRecall } from './echo-event-sidecar.mjs';
import { buildReadOnlyEvolutionTimeline } from './echo-event-worlds.mjs';
import path from 'node:path';
import crypto from 'node:crypto';
import { openMetaStore } from '../db/index.mjs';
import { configureConnection, openDatabase } from '../db/engine.mjs';
import { resolveMetaDbPath } from '../db/meta-path.mjs';
import { resolveVectorsDbForMetaDb } from '../db/vectors-store.mjs';
import { awaitEchoAbortable, buildEchoL0InWorker, emptyEchoRecall, isEchoReadLocked, withShortEchoReadTimeout } from '../db/echo-query-worker.mjs';
import {
  echoHybridSearch,
  evaluateCragGate, CRAG_STATES,
  setDefaultEchoGenome,
  getDefaultEchoGenome,
} from '../db/echo-hybrid-search.mjs';
import { createReflexArcEngine, REFLEX_MODES } from '../db/echo-reflex.mjs';
import { createFitnessRecallView, createMemoryFitnessStore, FITNESS_TIERS } from '../db/echo-fitness.mjs';
import {
  DEFAULT_ECHO_GENOME,
  HARD_LLM_JUDGE_MAX_CASES,
  loadActiveGenome,
  rollbackGenome,
  runEvolutionCycle,
  inspectDarwinEmbedder,
  loadDarwinOnnxEmbedder,
  createOpenAiCompatibleLlmJudge,
  getGenomeFilePath,
  diffGenomes,
} from '../db/echo-evolution.mjs';
import { needsFrameRebuild, loadActiveIsotropyFrame } from '../db/echo-isotropy.mjs';
import {
  openGeneVault,
  toRecallSnapshotData,
  computeGenomeSha256,
  defaultFrameContentHash,
  sha256Hex,
  canonicalJson,
  GENE_VAULT_SCHEMA_VERSION,
  DEFAULT_GRAPH_POLICY_VERSION,
  DEFAULT_FITNESS_POLICY_VERSION,
  MIN_VERIFIED_COMPATIBLE_VERSIONS,
} from './echo-gene-vault.mjs';
import { getDefaultRerankerManager, createOnnxReranker } from '../db/echo-reranker.mjs';
import {
  classifyEchoText,
  isInjectedText,
  isSecondhandTranscript,
  stripPromptWrappers,
} from '../db/echo-injection-guard.mjs';
import {
  scanEchoHygiene,
  purifyEchoHygiene,
  restoreEchoHygiene,
  getHygieneSummary,
} from './echo-hygiene.mjs';
import {
  listLedgerConditions,
  setLedgerCondition,
} from './echo-conditions.mjs';
import { createBlindspotStore } from './echo-blindspot.mjs';
import { createDefaultDarwinEvaluator } from './darwin-evaluator.mjs';
import {
  getDefaultEmbedderManager,
  hasWindowVectorsForTier,
} from './echo-embedder-manager.mjs';
import { createEchoEmbedder, getEmbedderProfile } from './echo-embed-core.mjs';
import { compileEvidenceQuery, compileAnswerRequirement, answerRequirement, compileDeliveryRequirement, missingDeliveryEvidence, focusedVectorBudget, REFLEX_EXCERPT_CHARS } from './echo-evidence-policy.mjs';
import { matchesRegisteredSpace } from '../db/echo-vector-space.mjs';
import { readonlyEnabled } from '../security/write-manifest.mjs';
import { estimateTokens } from '../agent/context-budget.mjs';
import {
  createPtrResolutionRecord,
  computePtrContentHash,
  parseBoundPtr,
  verifyPtrEpochBinding,
} from '../vctx/corpus-ptr.mjs';

export const ECHO_ASIDE_MARKER = '<!-- memory-system:echo-aside -->';

export function isEchoAsideText(text) {
  const raw = String(text ?? '');
  if (!raw.trim()) return false;
  if (raw.includes(ECHO_ASIDE_MARKER)) return true;
  if (/\[ECHO\s+(?:L[012]|ASIDE)\b/i.test(raw)) return true;
  return isInjectedText(raw);
}

export { stripPromptWrappers, classifyEchoText, isInjectedText, isSecondhandTranscript };

function openRecallReader(filePath) {
  const db = openDatabase(filePath, { readOnly: true });
  try {
    // Set the timeout before configureConnection reads the journal mode.
    configureConnection(db, { readOnly: true, timeoutMs: 0 });
    return db;
  } catch (err) {
    db.close();
    throw err;
  }
}

function withRecallReadSnapshot(db, read) {
  return withShortEchoReadTimeout(db, () => {
    const ownsTransaction = !db.isTransaction;
    if (ownsTransaction) db.exec('BEGIN DEFERRED');
    try {
      // Pin a readable SQLite snapshot before helpers that treat read errors as misses.
      db.prepare('SELECT name FROM sqlite_schema LIMIT 1').get();
      return read();
    } finally {
      if (ownsTransaction) db.exec('ROLLBACK');
    }
  });
}

const MAX_RECENT_TRACES = 60;
const MAX_PENDING_TRACES = 128;
const RECALL_READER_IDLE_MS = 30_000;
const DEFAULT_L1_BUDGET_MS = 2500;
export const DEFAULT_QQ_L1_BUDGET_MS = 1500;
const RECALL_DEDUP_TTL_MS = 60_000;
const RECALL_DEDUP_MAX_ENTRIES = 128;
const DEFAULT_MODEL_IDLE_MS = 12 * 60 * 1000;
const DAY_MS = 24 * 60 * 60 * 1000;

function resolveModelIdleMs(override) {
  if (override !== undefined && override !== null && override !== '') {
    const n = Number(override);
    if (Number.isFinite(n)) return n <= 0 ? 0 : Math.max(1, Math.floor(n));
  }
  const raw = process.env.AGENT_SOUL_MODEL_IDLE_MS;
  if (raw === undefined || raw === '') return DEFAULT_MODEL_IDLE_MS;
  const n = Number(raw);
  if (!Number.isFinite(n)) return DEFAULT_MODEL_IDLE_MS;
  return n <= 0 ? 0 : Math.max(1, Math.floor(n));
}
const DEFAULT_WEEKLY_INTERVAL_DAYS = 7;
const MIN_WEEKLY_INTERVAL_DAYS = 1;
const MAX_WEEKLY_INTERVAL_DAYS = 90;
const WEEKLY_INTERVAL_MS = DEFAULT_WEEKLY_INTERVAL_DAYS * DAY_MS;
const DEFAULT_AUTO_STARTUP_DELAY_MS = 60 * 1000;
const DEFAULT_AUTO_CHECK_INTERVAL_MS = 60 * 60 * 1000;
const DARWIN_POLICY_SCHEMA_VERSION = 1;
export const DARWIN_POLICY_FILENAME = 'echo-darwin-policy.json';

export function getDarwinPolicyFilePath(dataDir) {
  if (!dataDir || typeof dataDir !== 'string') {
    throw new TypeError('dataDir must be a non-empty directory path');
  }
  return path.join(path.resolve(dataDir), DARWIN_POLICY_FILENAME);
}

function nowIso() {
  return new Date().toISOString();
}

function parseTimestampMs(val) {
  if (val === null || val === undefined || val === '') return null;
  if (typeof val === 'number') return Number.isFinite(val) && val > 0 ? val : null;
  const ms = Date.parse(String(val));
  return Number.isFinite(ms) ? ms : null;
}

function normalizeIsoTimestamp(val) {
  const ms = parseTimestampMs(val);
  return ms === null ? null : new Date(ms).toISOString();
}

function clampWeeklyIntervalDays(val, fallback = DEFAULT_WEEKLY_INTERVAL_DAYS) {
  const num = Number(val);
  if (!Number.isFinite(num) || num <= 0) return fallback;
  return Math.min(MAX_WEEKLY_INTERVAL_DAYS, Math.max(MIN_WEEKLY_INTERVAL_DAYS, Math.trunc(num)));
}

function clampMaxJudgeCases(val, fallback = HARD_LLM_JUDGE_MAX_CASES) {
  const num = Number(val);
  if (!Number.isFinite(num) || num <= 0) return fallback;
  return Math.min(HARD_LLM_JUDGE_MAX_CASES, Math.max(1, Math.trunc(num)));
}

function atomicWriteJsonSync(filePath, payload) {
  const resolved = path.resolve(String(filePath));
  fs.mkdirSync(path.dirname(resolved), { recursive: true });
  const tmpPath = `${resolved}.tmp.${process.pid}.${Date.now()}.${crypto.randomBytes(4).toString('hex')}`;
  const serialized = JSON.stringify(payload, null, 2) + '\n';
  const fd = fs.openSync(tmpPath, 'w', 0o600);
  try {
    fs.writeSync(fd, serialized, 0, 'utf8');
    try { fs.fsyncSync(fd); } catch { /* ignore on filesystems without fsync */ }
  } finally {
    fs.closeSync(fd);
  }
  let lastErr = null;
  for (let attempt = 0; attempt < 3; attempt += 1) {
    try {
      fs.renameSync(tmpPath, resolved);
      return;
    } catch (err) {
      lastErr = err;
      if (attempt === 2) break;
    }
  }
  try { fs.unlinkSync(tmpPath); } catch {}
  throw lastErr;
}

function safeId(prefix = 'etr') {
  return `${prefix}_${Date.now().toString(36)}_${crypto.randomBytes(4).toString('hex')}`;
}

function normalizePtr(ptr) {
  return String(ptr || '').trim();
}

/**
 * 保留完整命名空间的精确门牌键（P0-07）：绝不把 `v4log:` 与 `log:` 混为一谈！
 */
function exactPtrKey(ptr) {
  const s = normalizePtr(ptr);
  if (!s) return '';
  const colonIdx = s.indexOf(':');
  if (colonIdx > 0) {
    return s.slice(0, colonIdx).toLowerCase() + s.slice(colonIdx);
  }
  return s;
}

/**
 * 仅用于热工作集 `activePtrs` 保守避让去重（避免库内 `log:` 镜像重复灌入已有 `v4log:` 热帧）；
 * 严禁用于冷回页绑定匹配或授权校验！
 */
function activeAvoidancePtrKey(ptr) {
  // Active aliases affect resident payloads only.
  const s = exactPtrKey(ptr);
  if (!s) return '';
  return s.replace(/^(?:v4log|log):/i, 'log:');
}

function evidenceIdentity(item) {
  return JSON.stringify([String(item?.echoSourceId || item?.sourceId || ''), exactPtrKey(item?.ptr || item?.key)]);
}

function mentionsPointer(text, ptr) {
  if (!ptr) return false;
  let from = 0;
  for (;;) {
    const at = text.indexOf(ptr, from);
    if (at < 0) return false;
    const next = text[at + ptr.length] || '';
    const prev = text[at - 1] || '';
    if (!/[\w:.-]/u.test(prev) && !/[\w:#-]/u.test(next)
      && !text.startsWith('..',at+ptr.length)) return true;
    from = at + ptr.length;
  }
}

function canonicalPtrKey(ptr) {
  return exactPtrKey(ptr);
}

function compactForOverlap(text) {
  return String(text || '')
    .toLowerCase()
    .replace(/[\s\u3000`*_~>#|[\]()（）「」『』【】""''.,!?;:，。！？；：、\-—]/g, '');
}

/**
 * 判定召回条目是否属于「自我引用回声室 / 注入面 / 二手合帧转录污染（Self-Echo / Wrapper Pollution）」：
 *   1. 复用 echo-injection-guard.mjs 单一真相源拦截注入面与二手跨会话群聊转录（权威《墨》除外）；
 *   2. 属于普通对话日志且与本轮 query 正文高度重合（如刚贴入/刚复述的同一段话）。
 */
function repetitionKind(item, queryText) {
  if (!item) return null;
  if (item.echoAside === true || item.autoInjected === true) return 'protected';
  const raw = String(item.snippet || item.text || '').trim();
  if (!raw) return null;
  if (raw.includes(ECHO_ASIDE_MARKER) || /\[ECHO\s+ASIDE\b/i.test(raw)) return 'protected';

  const ptr = normalizePtr(item.ptr || item.key);
  const isLedger = /^(?:墨:|mo:|ledger:)/i.test(ptr) || item.source === 'ledger' || item.kind === 'mo_ledger';

  // 即使在任何日志/摘要面，ECHO 注入块头也绝不喂回
  const cls = classifyEchoText(raw);
  if (cls.kind === 'injection' && (!isLedger || /\[ECHO\s+L[012]/.test(raw))) {
    return 'protected';
  }

  // 权威《墨》规则与台账永不按字面复述或包装特征误杀
  if (isLedger) return null;

  // 二手跨会话群聊/私聊合帧转录不作为一手回声喂回
  if (cls.kind === 'secondhand_transcript') {
    return 'protected';
  }

  const qNorm = compactForOverlap(stripPromptWrappers(queryText, { forQuery: true }));
  const sNorm = compactForOverlap(stripPromptWrappers(raw));
  if (qNorm.length < 24 || sNorm.length < 18) return null;

  // Keep literal questions and pasted passages separate from mere overlap.
  if (qNorm.length <= 240 && sNorm.includes(qNorm)) return 'protected';
  const probeLen = Math.min(32, sNorm.length);
  if (probeLen >= 20 && qNorm.includes(sNorm.slice(0, probeLen)))return qNorm.includes(sNorm)?'protected':'overlap';

  // 4-gram Jaccard / containment 判定（专抓粘贴半段分析或刚复述文本）
  const qGrams = new Set();
  for (let i = 0; i <= qNorm.length - 4; i += 1) qGrams.add(qNorm.slice(i, i + 4));
  if (qGrams.size < 8) return null;
  let hits = 0;
  const sGramsCount = Math.max(1, sNorm.length - 3);
  const sampleStep = sGramsCount > 120 ? Math.floor(sGramsCount / 120) : 1;
  let sampled = 0;
  for (let i = 0; i <= sNorm.length - 4; i += sampleStep) {
    sampled += 1;
    if (qGrams.has(sNorm.slice(i, i + 4))) hits += 1;
  }
  return sampled >= 8 && (hits / sampled) >= 0.6 ? 'overlap' : null;
}

export function isSelfEchoMemory(item, queryText) {
  return Boolean(repetitionKind(item,queryText));
}

// Repetition of a long label is not repetition of the requested value.
// Reconsider only an otherwise empty lexical-overlap result. This cannot
// replace a survivor, revive a literal paste, or promote a pointer/cold page.
const valueHole=/(?:哪一?年|哪一?天|什么时候|何时|几点(?:钟)?|几月|几号|多少(?:钱)?|多久|哪个端口|哪个版本|\b(?:(?:in |at )?(?:what|which) (?:year|time|date|port|version)|when)\s*(?:(?:was|were|is|are|did|does|do)\b)?)/iu;
function typedResidual(item,q,sessionId){
  const key=String(item.ptr||'');
  if(!/^(?:v4log|log):.+#seq=\d+$/u.test(key)||!item.echoSourceId||!item.session
    ||item.session===sessionId||item.hintOnly||item.superseded||item.pagedInFromCold)return null;
  const text=String(item.snippet||item.text||'').trim().normalize('NFKC');
  if(!text || text.length>REFLEX_EXCERPT_CHARS || /[?？\n]|(?:[。!；;]|\.(?=\s))\s*\S/u.test(text))return null;
  const query=String(q).normalize('NFKC').trim();
  if(!/[?？]$/u.test(query)||/[?？。\n；;]/u.test(query.slice(0,-1))||
    /(?:原文|原话|核实|引用|回放|exact wording|quote|verbatim|verify)/iu.test(query))return null;
  const request=compileAnswerRequirement(query);
  if(!request||answerRequirement(request,text)?.state!=='witness')return null;
  const hole=valueHole.exec(query);
  if(!hole)return null;
  const digits=/(?<!\d)\d+(?:[.:/-]\d+)*(?!\d)/gu;
  const supplied=new Set(query.match(digits)??[]);
  const fresh=new Set();
  const masked=text.replace(digits,n=>{
    if(supplied.has(n))return n;
    fresh.add(n);
    return '□';
  });
  if(masked===text||answerRequirement(request,masked)?.state!=='missing')return null;
  // The new value is necessary. To admit the body, the fixed sides of the
  // question must also occur on this same assertion in the same order.
  const parts=[query.slice(0,hole.index),query.slice(hole.index+hole[0].length)]
    .map(compactForOverlap).filter(Boolean);
  let cursor=0;
  const target=compactForOverlap(text);
  const aligned=parts.length&&parts.every(part=>{
    const start=target.indexOf(part,cursor);
    if(start<0)return false;
    cursor=start+part.length;
    return true;
  });
  if(!aligned||fresh.size!==1||item.answerCaution||/(?:计划|拟于|预计|可能|没有|禁止|未能|从未|并非|不再|暂定|\b(?:not|maybe|might|proposed|scheduled|planned|would)\b)/iu.test(text))return {kind:'review'};
  return {kind:'bound',value:[...fresh][0]};
}

const CITE_EN_STOP = new Set([
  'the', 'and', 'for', 'with', 'that', 'this', 'from', 'have', 'been', 'will',
  'your', 'into', 'about', 'more', 'some', 'when', 'what', 'where', 'which',
  'should', 'would', 'could', 'there', 'their', 'http', 'https', 'json', 'true',
  'false', 'null', 'undefined', 'error', 'config', 'status', 'default', 'check',
  'file', 'line', 'code', 'data', 'test', 'mode', 'user', 'system', 'info',
]);

const CITE_ZH_STOP_CHUNKS = new Set([
  '以下内容', '需要注意', '可以参考', '建议检查', '已经完成', '没有问题', '排查记录',
  '配置说明', '注意事项', '系统运行', '默认配置', '相关记忆', '历史记录', '目前状态',
]);

function extractReplyTokens(text) {
  const s = String(text || '').toLowerCase();
  const out = new Set();
  for (const m of s.matchAll(/[a-z0-9_./:-]{3,}/g)) {
    const tok = m[0];
    if (!CITE_EN_STOP.has(tok)) out.add(tok);
  }
  return out;
}

/**
 * 判定一条记忆在助手回复中是否被实际采纳引用（v3.2.0 校准：排除停用词与提问词泄漏）：
 *   - 显式包含门牌 ptr，或
 *   - 命中该记忆中（且非用户提问已自带泄漏的）精确符号，或
 *   - 命中该记忆相对用户提问新增的 >= 2 个高区分度技术词或中文实词短语。
 */
export function isMemoryCitedInReply(item, replyText, replyTokens = null, queryText = '') {
  const reply = String(replyText || '');
  if (!reply || !item) return false;
  const replyLow = reply.toLowerCase();
  const ptr = normalizePtr(item.ptr);
  if (mentionsPointer(reply, ptr)) return true;

  const qRaw = String(queryText || '');
  const qLow = qRaw.toLowerCase();
  const qToks = qRaw ? extractReplyTokens(qRaw) : new Set();

  const syms = Array.isArray(item.exactSymbolsMatched) ? item.exactSymbolsMatched : [];
  for (const sym of syms) {
    const clean = String(sym || '').replace(/~$/, '').toLowerCase();
    if (clean.length >= 3 && !CITE_EN_STOP.has(clean) && !qLow.includes(clean) && replyLow.includes(clean)) {
      return true;
    }
  }

  const snippet = String(item.snippet || item.text || '').trim();
  if (!snippet) return false;
  const rToks = replyTokens || extractReplyTokens(reply);
  const itemToks = extractReplyTokens(snippet);
  let sharedTech = 0;
  for (const t of itemToks) {
    if (t.length >= 4 && !CITE_EN_STOP.has(t) && !qToks.has(t) && !qLow.includes(t) && rToks.has(t)) {
      sharedTech += 1;
      if (sharedTech >= 2) return true;
    }
  }

  // 中文实词片段检查：排除提问词泄漏与通用停用短语，切出 >= 4 连续汉字短语，合并新增技术词+中文实词命中 >= 2 即判采纳
  const zhChunks = snippet.match(/[\u4e00-\u9fff]{4,10}/g) || [];
  let zhHits = 0;
  for (const ch of zhChunks.slice(0, 12)) {
    const probe = ch.slice(0, 4);
    if (CITE_ZH_STOP_CHUNKS.has(probe)) continue;
    if (qRaw && qRaw.includes(probe)) continue;
    if (reply.includes(probe)) {
      zhHits += 1;
      if (sharedTech + zhHits >= 2) return true;
    }
  }
  return false;
}

/**
 * 渲染注入 <runtime_tail> 的紧凑 ECHO 反射弧记忆段（不污损前缀缓存）。
 * 当 `opts.excludeStagedColdPageIns === true` 时（AgentLoop 单一代际预算账户模式，P0-05），
 * 冷回页条目仅走 `stagedPageIns` 统一预算结算通道，不经由固定 ECHO 尾段重复注入。
 */
// Validity and permission are independent. A retired item may still have
// a readable historical pointer, but must never donate its old body.
function inaccessibleEvidence(item) {
  return !item || item.allowed===false || item.accessDenied===true || item.readable===false ||
    item.deleted===true || item.redacted===true || item.revoked===true || item.expired===true ||
    item.withdrawn===true || ['withdrawn','revoked','expired'].includes(item.status);
}
function retiredEvidence(item) {
  return item.superseded===true || item.current===false ||
    ['superseded','stale_implicit','historical'].includes(item.status);
}

export function formatReflexTailSection(recallResult, opts = {}) {
  if (!recallResult) return null;
  const naturalAside = opts?.naturalAside === true || recallResult.naturalAside === true || recallResult.stage === 'ASIDE';
  if (recallResult.abstained) {
    if (!naturalAside && recallResult.blindspotAdvisory) {
      return {
        id: 'echo-reflex-kernel',
        title: 'ECHO v3.1 认知盲区自检',
        echoAside: true,
        autoInjected: true,
        marker: ECHO_ASIDE_MARKER,
        text: `[ECHO L1 认知盲区自检 · ${Number(recallResult.ms || 0)}ms] ${String(recallResult.blindspotAdvisory)}\n${ECHO_ASIDE_MARKER}`,
      };
    }
    return null;
  }
  const incoming = Array.isArray(recallResult.results) ? recallResult.results : [];
  const rawResults = incoming.filter(it=>!inaccessibleEvidence(it));
  const masked = new Set(incoming.filter(it=>it && (inaccessibleEvidence(it)||retiredEvidence(it)))
    .map(it=>it.ptr||it.key).filter(Boolean));
  const stateSplit=rawResults.some(retiredEvidence);
  const excludeCold = opts && opts.excludeStagedColdPageIns === true;
  const stagedPtrSet = excludeCold && Array.isArray(recallResult.stagedPageIns)
    ? new Set(recallResult.stagedPageIns.map((p) => exactPtrKey(p?.ptr)).filter(Boolean))
    : null;
  const eligibleResults = excludeCold
    ? rawResults.filter((it) => !(it && (it.pagedInFromCold === true || it.stagedColdPageIn === true || (stagedPtrSet && stagedPtrSet.has(exactPtrKey(it.ptr))))))
    : rawResults;
  if (eligibleResults.length === 0) {
    return null;
  }
  const stage = recallResult.stage || 'L1';
  const verdict = recallResult.verdict || 'high';

  // P0-B 宁返 null：自然联想/旁注置信度不足或 Top-2 分差过近时静默返回 null，绝不硬凑旁注。
  // 注意：Top-2 分差门控仅在 naturalAside 或显式传入 minMargin/minMarginRatio/enforceMargin===true 时启用，
  // 避免在默认 L1/high 主路径上误杀合法的 RRF（如 1/61 vs 1/62 相对分差仅 1.61%）高置信多条命中。
  if (stage !== 'L0') {
    const hasConfidence = Number.isFinite(Number(recallResult.confidence)) && recallResult.confidence !== null && recallResult.confidence !== undefined;
    const minConfidence = opts?.minConfidence != null
      ? Number(opts.minConfidence)
      : (naturalAside ? 0.62 : 0.35);
    if (naturalAside && verdict === 'ambiguous') return null;
    if (hasConfidence && (naturalAside || verdict === 'high' || opts?.minConfidence != null)) {
      if (Number(recallResult.confidence) < minConfidence) return null;
    } else if (naturalAside && !hasConfidence) {
      return null;
    }
    const explicitMarginGate = opts?.enforceMargin === true || opts?.minMargin != null || opts?.minMarginRatio != null;
    const enforceMargin = opts?.enforceMargin !== false && (naturalAside || explicitMarginGate);
    if (enforceMargin && eligibleResults.length >= 2) {
      const s1 = Number(eligibleResults[0]?.score);
      const s2 = Number(eligibleResults[1]?.score);
      if (Number.isFinite(s1) && Number.isFinite(s2) && s1 > 0 && s2 >= 0) {
        const absGap = s1 - s2;
        const relGap = absGap / s1;
        if (opts?.minMargin != null && absGap < Number(opts.minMargin)) return null;
        const minMarginRatio = opts?.minMarginRatio != null
          ? Number(opts.minMarginRatio)
          : (naturalAside ? 0.05 : 0.02);
        if (relGap < minMarginRatio) return null;
      }
    }
  }

  const topLimit=verdict==='ambiguous'?2:3;
  // Preserve the original order among eligible live readings. Retired
  // locators may occupy spare slots only. No score or index mutation.
  const rawTopItems = (stateSplit
    ? [...eligibleResults.filter(x=>!retiredEvidence(x)),...eligibleResults.filter(retiredEvidence)]
    : eligibleResults).slice(0,topLimit);
  const evolutionTimeline = (!stateSplit && verdict !== 'ambiguous' && stage !== 'L0' && rawTopItems.length >= 2)
    ? buildReadOnlyEvolutionTimeline(rawTopItems)
    : null;
  const hasStrictEventOrder = Boolean(
    Array.isArray(recallResult.eventDiagnostics?.annotations)
    && recallResult.eventDiagnostics.annotations.some((a) => a && (a.order === 'before' || a.order === 'after')),
  );
  const useChronologicalRender = Boolean(
    evolutionTimeline
    && (evolutionTimeline.hasTransition || hasStrictEventOrder)
    && Array.isArray(evolutionTimeline.orderedIndices)
    && evolutionTimeline.orderedIndices.length === rawTopItems.length,
  );
  const topItems = useChronologicalRender
    ? evolutionTimeline.orderedIndices.map((idx) => rawTopItems[idx])
    : rawTopItems;
  const lines = [];
  if (stateSplit) {
    lines.push('[ECHO 更新核对] 当前候选仍需核对出处。已废止条目仅供追溯，禁止据此恢复旧值。');
  } else if (stage === 'L0') {
    lines.push(`[ECHO L0 脊髓反射 · ${recallResult.ms}ms] 以下高确定性约束/记忆已自动短路唤起：`);
  } else if (verdict === 'ambiguous') {
    lines.push(`[ECHO ${stage} 弱相关门牌线索 · ${recallResult.ms}ms] 仅附门牌不灌正文，如需核实请调用 soul_echo_open：`);
  } else {
    lines.push(`[ECHO ${stage} 神经召回 · ${recallResult.ms}ms · conf=${Number(recallResult.confidence || 0).toFixed(2)}] 历史片段只作线索。分数表示检索匹配度。引用前核对人物、时间和原文，缺证时说明未知。`);
  }

  for (let i = 0; i < topItems.length; i += 1) {
    const it = topItems[i];
    const flags = [];
    if (it.pagedInFromCold) flags.push('冷库回页');
    if (it.answerCaution) flags.push('待核实 · '+describeAnswerCaution(it.answerCaution));
    if (retiredEvidence(it)) flags.push('SUPERSEDED_STATE · 已废止旧结论');
    else if(stateSplit)flags.push(it.current===true?'CURRENT_STATE · 当前候选':'待核对候选');
    if (it.bridgedVia && it.bridgedVia.length) flags.push('2-hop:' + it.bridgedVia[0]);
    if (it.fitnessTier === FITNESS_TIERS.L0) flags.push('L0金牌');
    const originId=it.echoSourceId||it.sourceId;
    if(opts.allowRecheck&&originId&&/^[a-z0-9_.:-]{1,128}$/i.test(originId)&&!it.hintOnly)flags.push('来源 '+originId);
    const tag = flags.length ? ` [${flags.join(' · ')}]` : '';
    const hint = retiredEvidence(it) || it.hintOnly || (verdict === 'ambiguous' && stage !== 'L0');
    if (hint) {
      const sid = it.echoSourceId || it.sourceId || '';
      const source = /^[a-z0-9_.:-]{1,128}$/i.test(sid) ? ' 来源 ' + sid : '';
      lines.push(`  ${i + 1}. 门牌 ${it.ptr || it.key}${source}${tag}（score=${Number(it.score || 0).toFixed(4)}）`);
    } else {
      const cleanedSnip = stripPromptWrappers(it.snippet || it.text || '');
      const snip = String(cleanedSnip || it.snippet || it.text || '').replace(/\s+/g, ' ').slice(0, REFLEX_EXCERPT_CHARS);
      lines.push(`  ${i + 1}. ${it.ptr || it.key}${tag}: ${snip}`);
    }
    if (Array.isArray(opts?.evidenceOut)) opts.evidenceOut.push({
      ptr: exactPtrKey(it.ptr || it.key),
      sourceId: it.echoSourceId || it.sourceId || null,
      body: !hint && Boolean(String(it.snippet || it.text || '').trim()),
      rendered: lines.at(-1).trim(),
    });
  }

  const MAX_STRUCTURED_ASIDE_LINES = 2;
  const MAX_ASIDE_LINE_CHARS = 180;
  const clampAsideLine = (line) => (line.length > MAX_ASIDE_LINE_CHARS ? line.slice(0, MAX_ASIDE_LINE_CHARS - 1) + '…' : line);
  let structuredAsideLines = 0;

  if (useChronologicalRender && evolutionTimeline && evolutionTimeline.entries.length >= 2 && structuredAsideLines < MAX_STRUCTURED_ASIDE_LINES) {
    const statusLabel = {
      active: '有效',
      historical: '历史',
      withdrawn: '已撤销/废止',
      unresolved: '冲突/未决',
      ambiguous: '同刻冲突，待核对',
    };
    const transitionLabel = {
      establish: '确立',
      revise: '变更',
      withdraw: '撤销',
      conflict: '冲突',
      none: '',
    };
    const chainSummary = evolutionTimeline.entries.map((e) => {
      const tLbl = transitionLabel[e.transition] || '';
      const sLbl = statusLabel[e.status] || e.status;
      const badge = tLbl ? `${tLbl}/${sLbl}` : sLbl;
      return `${e.ptr}[${badge}]`;
    }).join(' -> ');
    const termLbl = statusLabel[evolutionTimeline.terminalStatus] || evolutionTimeline.terminalStatus;
    lines.push(clampAsideLine(`  [时序演进旁注 · 只读] ${chainSummary}（当前终态线索：${termLbl}；以原件为准）`));
    structuredAsideLines += 1;
  }

  // Codex Issue 02 只读对话约束旁注（增量互斥：已有演进旁注时仅在 conflict 追加，总结构旁注 <= 2 行、单行 <= 180 字）。
  if (!opts?.contrastAsideMode && verdict !== 'ambiguous' && stage !== 'L0' && structuredAsideLines < MAX_STRUCTURED_ASIDE_LINES) {
    const dc = recallResult.eventDiagnostics?.dialogueConstraints;
    const compState = dc?.comparison?.state ?? null;
    const hasSuspended = Array.isArray(dc?.suspended) && dc.suspended.length > 0;
    const allowState = structuredAsideLines > 0
      ? compState === 'conflict'
      : (compState === 'same' || compState === 'apart' || compState === 'conflict');
    if (dc && dc.state === 'conditional' && allowState && !hasSuspended) {
      const mSame = dc.comparison.minSame;
      const mApart = dc.comparison.minApart;
      let dcText = '';
      if (compState === 'same') {
        dcText = `两处提及在字面读法下仅容同一次动作（m_==${mSame}, m_≠=${mApart}；前提未独立核实）`;
      } else if (compState === 'apart') {
        dcText = `相对日界/约束排除同一次动作（m_≠=${mApart}；以原件为准）`;
      } else if (compState === 'conflict') {
        dcText = `计数上限与提及存在冲突（需核对是否改口或跨范围；以原件为准）`;
      }
      if (dcText) {
        lines.push(clampAsideLine(`  [对话约束旁注 · 只读] ${dcText}`));
        structuredAsideLines += 1;
      }
    }
  }

  if (opts.allowRecheck && recallResult.traceId && opts.evidenceOut?.some(x=>x.sourceId)) {
    lines.push('若所引角色、版本或摘录有疑问，可使用 soul_echo_pulse 的 recheck 核对一次原件。traceId='+recallResult.traceId);
  }
  if (recallResult.deonticGuard?.triggered === true && !masked.has(recallResult.deonticGuard.evidencePtr)) {
    const dg = recallResult.deonticGuard;
    const tgt = Array.isArray(dg.targets) && dg.targets.length ? dg.targets.join(',') : '相关对象';
    lines.push(clampAsideLine(`  [约束守卫:${dg.mode || 'prohibit'}|对象:${tgt}${dg.evidencePtr ? '|依据:' + dg.evidencePtr : ''}] ${dg.instruction || '遵守既有约束，勿违背或臆造。'}`));
  }
  if (recallResult.epistemicHint && typeof recallResult.epistemicHint === 'object' && recallResult.epistemicHint.guidance &&
      !masked.has(recallResult.epistemicHint.evidencePtr)) {
    const eh = recallResult.epistemicHint;
    lines.push(clampAsideLine(`  [证人核验:${eh.status || 'unknown'}|槽位:${eh.slotType || 'general'}${eh.evidencePtr ? '|依据:' + eh.evidencePtr : ''}] ${eh.guidance}`));
  }
  if (Array.isArray(recallResult.supersededWarnings) && recallResult.supersededWarnings.length > 0) {
    lines.push(masked.size?'  ⚠ 存在已失效记录，请核对当前原件。':'  ⚠ 废止告警：' + recallResult.supersededWarnings.slice(0, 2).join('；'));
  }
  lines.push(ECHO_ASIDE_MARKER);

  return {
    id: 'echo-reflex-kernel',
    title: 'ECHO v3 神经记忆反射',
    echoAside: true,
    autoInjected: true,
    marker: ECHO_ASIDE_MARKER,
    text: lines.join('\n'),
  };
}

export { evaluateAsideSurfaceValue };

/**
 * P0-B + Codex Issue 07 §9 自然联想/旁注门控：
 * 1) 硬前置过滤无权/过期/已撤回/自回声/同源副本；
 * 2) 争议态禁用单侧推送，优先按保守净收益 L_m 决定输出独占 [双侧对照旁注 · 只读] 或静默返回 null；
 * 3) 置信度不足、分差过近或 L_m <= 0 时严格返回 null。
 */
export function selectNaturalAside(recallResult, opts = {}) {
  if (!recallResult || recallResult.abstained) return null;
  const queryText = String(opts?.query ?? recallResult.query ?? '');
  const raw = Array.isArray(recallResult.results) ? recallResult.results : [];
  const seenOrigin = new Set();
  const clean = [];
  for (const item of raw) {
    if (!item || typeof item !== 'object') continue;
    // Codex Issue 07 §9 硬前置过滤：无权/过期/已撤回条目绝不因高分获得旁注资格。
    if (inaccessibleEvidence(item) || retiredEvidence(item)) continue;
    if (isSelfEchoMemory(item, queryText)) continue;
    const src = String(item.echoSourceId || item.sourceId || '').trim();
    const body = String(item.snippet || item.text || '').normalize('NFKC').replace(/\s+/g, ' ').trim().toLowerCase();
    const ptrKey = exactPtrKey(item.ptr || item.key);
    const originPtr = src && ptrKey ? `${src}\u0000p:${ptrKey}` : '';
    const originBody = src && body.length >= 16 ? `${src}\u0000b:${body}` : '';
    if ((originPtr && seenOrigin.has(originPtr)) || (originBody && seenOrigin.has(originBody))) continue;
    if (originPtr) seenOrigin.add(originPtr);
    if (originBody) seenOrigin.add(originBody);
    clean.push(item);
  }
  if (clean.length === 0) return null;

  const evoCheck = clean.length >= 2 ? buildReadOnlyEvolutionTimeline(clean.slice(0, 3)) : null;
  const isDisputed = Boolean(
    opts?.disputed === true
    || recallResult.topicCard?.state === 'conflict'
    || (Array.isArray(recallResult.supersededWarnings) && recallResult.supersededWarnings.length > 0)
    || evoCheck?.terminalStatus === 'unresolved',
  );
  const useSurfaceModel = isDisputed
    || opts?.relevance != null
    || opts?.disturbance != null
    || opts?.asideInterval != null
    || opts?.asideUtility != null;

  if (useSurfaceModel) {
    const conf = Number.isFinite(Number(recallResult.confidence))
      ? Math.max(0, Math.min(1, Number(recallResult.confidence)))
      : 0;
    const relevance = opts?.relevance != null ? Number(opts.relevance) : conf;
    const interval = Array.isArray(opts?.asideInterval) ? opts.asideInterval : [conf, 1];
    const disturbance = opts?.disturbance != null ? Number(opts.disturbance) : 0;
    const available = [];
    if (clean.length >= 2) available.push('contrast');
    if (!isDisputed && clean.length >= 1) available.push('single');
    let surfaceDecision;
    try {
      surfaceDecision = evaluateAsideSurfaceValue({
        relevance,
        interval,
        disturbance,
        available,
        disputed: isDisputed,
        utility: opts?.asideUtility ?? null,
      });
    } catch {
      return null;
    }
    if (surfaceDecision.choice === 'quiet') return null;
    if (surfaceDecision.choice === 'contrast') {
      const pair = clean.slice(0, 2);
      const pairLines = [
        `[双侧对照旁注 · 只读] 检测到多份有效原件存在分歧或修订，以下双侧原件并列供核对（不预设结论）：`,
      ];
      for (let i = 0; i < pair.length; i++) {
        const it = pair[i];
        const cleanedSnip = stripPromptWrappers(it.snippet || it.text || '');
        const snip = String(cleanedSnip || it.snippet || it.text || '').replace(/\s+/g, ' ').slice(0, 140);
        pairLines.push(`  ${i + 1}. ${it.ptr || it.key}: ${snip}`);
      }
      pairLines.push(ECHO_ASIDE_MARKER);
      return {
        id: 'echo-reflex-kernel',
        title: 'ECHO v4 双侧对照旁注',
        echoAside: true,
        autoInjected: true,
        contrastAside: true,
        surfaceDecision,
        marker: ECHO_ASIDE_MARKER,
        text: pairLines.join('\n'),
      };
    }
  }

  return formatReflexTailSection(
    { ...recallResult, results: clean },
    { minConfidence: 0.62, minMarginRatio: 0.05, ...opts, naturalAside: true },
  );
}

// ── v4.5.0：最近真实回合三段回执（retrieved / injected / cited + eventDiagnostics）进程内只读缓冲 ──
const MAX_SESSION_RECEIPTS = 32;
const MAX_RECEIPT_ITEMS = 20;
const RECEIPT_TEXT_MAX_CHARS = 180;
let _lastTurnEchoReceipt = null;
const _lastTurnEchoReceiptBySession = new Map();

function sanitizeReceiptText(raw, maxChars = RECEIPT_TEXT_MAX_CHARS) {
  if (raw === null || raw === undefined) return '';
  let s = String(raw).replace(/\s+/g, ' ').trim();
  if (!s) return '';
  s = s
    .replace(/\bBearer\s+[A-Za-z0-9._~+/=-]{12,}/gi, 'Bearer <REDACTED>')
    .replace(/\b(?:sk|pk|rk)-[A-Za-z0-9_-]{16,}\b/g, '<REDACTED_KEY>')
    .replace(/\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{20,}\b/g, '<REDACTED_TOKEN>')
    .replace(/[A-Za-z]:\\(?:Users|Documents)\\[^\s"',;)]+/gi, '<local-path>')
    .replace(/\/(?:Users|home)\/[^\s"',;)]+/g, '<local-path>');
  return s.length > maxChars ? s.slice(0, maxChars) + '…' : s;
}

function sanitizeReceiptEntry(entry, { includeSnippet = true } = {}) {
  if (!entry || typeof entry !== 'object') return null;
  if (entry.allowed === false) return null;
  const ptr = String(entry.ptr || entry.key || entry.id || '').trim();
  if (!ptr) return null;
  const out = {
    ptr,
    sourceId: entry.echoSourceId || entry.sourceId || null,
  };
  if (Number.isFinite(Number(entry.score))) out.score = Number(entry.score);
  if (typeof entry.surface === 'string' && entry.surface.trim()) out.surface = entry.surface.trim();
  if (entry.ts != null || entry.t != null) out.ts = entry.ts ?? entry.t;
  if (typeof entry.body === 'boolean') out.body = entry.body;
  if (includeSnippet && !entry.hintOnly) {
    const rawSnip = entry.snippet ?? entry.excerpt ?? entry.text ?? '';
    const cleaned = sanitizeReceiptText(stripPromptWrappers(String(rawSnip || '')) || rawSnip);
    if (cleaned) out.snippet = cleaned;
  }
  return out;
}

function sanitizeEventDiagnosticsSnapshot(diag) {
  if (!diag || typeof diag !== 'object' || Array.isArray(diag)) return null;
  try {
    const cloned = structuredClone(diag);
    const dc = cloned.dialogueConstraints && typeof cloned.dialogueConstraints === 'object'
      ? {
        state: typeof cloned.dialogueConstraints.state === 'string' ? cloned.dialogueConstraints.state : null,
        comparisonState: typeof cloned.dialogueConstraints.comparison?.state === 'string'
          ? cloned.dialogueConstraints.comparison.state
          : null,
        minSame: Number.isFinite(cloned.dialogueConstraints.comparison?.minSame)
          ? cloned.dialogueConstraints.comparison.minSame
          : null,
        minApart: Number.isFinite(cloned.dialogueConstraints.comparison?.minApart)
          ? cloned.dialogueConstraints.comparison.minApart
          : null,
        requiredSpeechDayGap: Number.isFinite(cloned.dialogueConstraints.requiredSpeechDayGap)
          ? cloned.dialogueConstraints.requiredSpeechDayGap
          : null,
        frameCount: Array.isArray(cloned.dialogueConstraints.frames) ? cloned.dialogueConstraints.frames.length : 0,
        suspendedCount: Array.isArray(cloned.dialogueConstraints.suspended) ? cloned.dialogueConstraints.suspended.length : 0,
      }
      : null;
    return {
      scope: typeof cloned.scope === 'string' ? cloned.scope : 'unresolved',
      annotations: Array.isArray(cloned.annotations) ? cloned.annotations.slice(0, 64) : [],
      demand: cloned.demand && typeof cloned.demand === 'object' ? cloned.demand : null,
      causalBounds: cloned.causalBounds && typeof cloned.causalBounds === 'object' ? cloned.causalBounds : null,
      dialogueConstraints: dc,
      readOnly: true,
      affectsRecall: false,
    };
  } catch {
    return null;
  }
}

export function recordLastTurnEchoReceipt(receipt = {}) {
  if (!receipt || typeof receipt !== 'object') return null;
  const retrieved = Array.isArray(receipt.retrieved)
    ? receipt.retrieved.map((e) => sanitizeReceiptEntry(e, { includeSnippet: true })).filter(Boolean).slice(0, MAX_RECEIPT_ITEMS)
    : [];
  const injected = Array.isArray(receipt.injected)
    ? receipt.injected.map((e) => sanitizeReceiptEntry(e, { includeSnippet: false })).filter(Boolean).slice(0, MAX_RECEIPT_ITEMS)
    : [];
  const cited = Array.isArray(receipt.cited)
    ? receipt.cited.map((e) => sanitizeReceiptEntry(e, { includeSnippet: true })).filter(Boolean).slice(0, MAX_RECEIPT_ITEMS)
    : [];
  const normalized = {
    available: true,
    turnId: receipt.turnId ? String(receipt.turnId) : null,
    ts: receipt.ts ? String(receipt.ts) : nowIso(),
    sessionId: receipt.sessionId ? String(receipt.sessionId) : null,
    query: sanitizeReceiptText(receipt.query || '', 180),
    retrieved,
    injected,
    cited,
    eventDiagnostics: sanitizeEventDiagnosticsSnapshot(receipt.eventDiagnostics),
    recallStage: receipt.recallStage ? String(receipt.recallStage) : null,
    ms: Number.isFinite(Number(receipt.ms)) ? Math.max(0, Number(receipt.ms)) : 0,
    ...(typeof receipt.asideSelected === 'boolean' ? { asideSelected: receipt.asideSelected } : {}),
  };
  _lastTurnEchoReceipt = normalized;
  if (normalized.sessionId) {
    _lastTurnEchoReceiptBySession.delete(normalized.sessionId);
    _lastTurnEchoReceiptBySession.set(normalized.sessionId, normalized);
    if (_lastTurnEchoReceiptBySession.size > MAX_SESSION_RECEIPTS) {
      const oldest = _lastTurnEchoReceiptBySession.keys().next().value;
      if (oldest !== undefined) _lastTurnEchoReceiptBySession.delete(oldest);
    }
  }
  return structuredClone(normalized);
}

export function getLastTurnEchoReceipt(opts = {}) {
  const sid = opts && typeof opts.sessionId === 'string' ? opts.sessionId.trim() : '';
  const hit = sid ? _lastTurnEchoReceiptBySession.get(sid) : _lastTurnEchoReceipt;
  if (!hit) {
    return { available: false, reason: 'no_turn_recorded' };
  }
  return structuredClone(hit);
}

export function clearLastTurnEchoReceipt() {
  _lastTurnEchoReceipt = null;
  _lastTurnEchoReceiptBySession.clear();
}

/**
 * 创建统一记忆神经总线实例（EchoMemoryKernel）。
 */
export function createEchoMemoryKernel(options = {}) {
  const isReadonly = options.readonly === true || readonlyEnabled();
  const effectiveReadonly = () => isReadonly || readonlyEnabled();
  const dataDir = isReadonly ? null : (options.dataDir || null);
  const pulseReview = createPulseReview({dataDir:options.dataDir || null,readonly:effectiveReadonly});
  const config = options.config || {};
  const metaPathResolver = typeof options.resolveMetaPath === 'function'
    ? options.resolveMetaPath
    : () => options.metaDbPath || resolveMetaDbPath(config);
  const fitnessPath = isReadonly ? null : (options.fitnessPath || (dataDir ? path.join(dataDir, 'echo-fitness.json') : null));
  const genomeDir = isReadonly ? null : (options.genomeDir || dataDir || null);
  const darwinPolicyReadPath = options.darwinPolicyPath
    ? path.resolve(String(options.darwinPolicyPath))
    : (options.dataDir ? getDarwinPolicyFilePath(options.dataDir) : null);
  const darwinPolicyWritePath = isReadonly
    ? null
    : (options.darwinPolicyPath
      ? path.resolve(String(options.darwinPolicyPath))
      : (dataDir ? getDarwinPolicyFilePath(dataDir) : null));
  const modelsRoot = options.modelsRoot
    || (config?.memory?.modelsRoot)
    || (options.dataDir ? path.join(path.dirname(options.dataDir), 'models') : null);

  // 1. 初始化微观适应度持久化仓库 & ECHO v3.1 独立元认知盲区地图（只读模式下零写盘）
  const fitnessStore = options.fitnessStore || createMemoryFitnessStore({
    filePath: fitnessPath,
    inMemory: isReadonly || !fitnessPath,
  });
  const blindspotStore = options.blindspotStore || createBlindspotStore({
    dataDir: isReadonly ? null : dataDir,
    filePath: isReadonly ? null : (options.blindspotPath || null),
  });
  const embedderManager = options.embedderManager
    || (dataDir ? getDefaultEmbedderManager(dataDir, { modelsRoot, resolveDbPath: metaPathResolver }) : null);
  const embedderFactory = typeof options.embedderFactory === 'function'
    ? options.embedderFactory
    : (tier,spec = {}) => createEchoEmbedder({ tier, dataDir, modelsRoot, ...spec });
  const cachedEmbedderByTier = new Map();
  let lastHygieneScan = null;
  let recentNegativeConditionExcluded = 0;

  // 2. 加载并热注入活跃 Darwin 基因组与 GeneVault 只追加版本仓（A5 不可变 RecallSnapshot 版本束）
  let activeGenomeState = {
    genome: { ...DEFAULT_ECHO_GENOME },
    generation: 0,
    history: [],
    source: 'default',
  };
  let geneVault = options.geneVault || null;
  if (!geneVault && genomeDir && !isReadonly) {
    try {
      geneVault = openGeneVault({
        dataDir: genomeDir,
        corpusCompatEpoch: options.corpusCompatEpoch ?? 1,
        indexEpoch: options.indexEpoch ?? 1,
      });
    } catch { /* 若目录不可写则回退至传统/默认基因 */ }
  }
  if (genomeDir) {
    try {
      const loaded = loadActiveGenome(genomeDir);
      if (loaded && loaded.genome) {
        activeGenomeState = { ...loaded, source: loaded.exists ? 'disk' : 'default' };
        setDefaultEchoGenome(loaded.genome);
      }
    } catch { /* 保持默认基因 */ }
  }
  if (geneVault && !activeGenomeState.exists) {
    try {
      const snap = geneVault.getActiveSnapshot();
      if (snap && snap.genomeParams) {
        activeGenomeState = {
          ...activeGenomeState,
          genome: snap.genomeParams,
          source: 'vault',
          versionId: snap.versionId,
          activationEpoch: snap.activationEpoch,
        };
        setDefaultEchoGenome(snap.genomeParams);
      }
    } catch { /* 保持默认基因 */ }
  }

  // ── P0-08 真实几何帧不可变深拷贝与内容哈希 + P1-02 响应脱敏工具 ────────────
  function cloneAndHashIsotropyFrame(frame) {
    if (!frame || typeof frame !== 'object') return null;
    const muCopy = frame.mu instanceof Float32Array
      ? new Float32Array(frame.mu)
      : (Array.isArray(frame.mu) ? Float32Array.from(frame.mu) : null);
    const eigvalsCopy = Array.isArray(frame.eigvals) ? Object.freeze([...frame.eigvals]) : null;
    const eigvecsCopy = Array.isArray(frame.eigvecs)
      ? Object.freeze(frame.eigvecs.map((u) => (u instanceof Float32Array ? new Float32Array(u) : Float32Array.from(u || []))))
      : null;
    const alphaCopy = frame.alpha instanceof Float32Array
      ? new Float32Array(frame.alpha)
      : (Array.isArray(frame.alpha) ? Float32Array.from(frame.alpha) : null);
    const frameId = String(frame.frameId || 'frame-inline-v1');
    const contentHash = sha256Hex(canonicalJson({
      frameId,
      modelKey: frame.modelKey ?? null,
      source: frame.source ?? null,
      dim: frame.dim ?? (muCopy ? muCopy.length : null),
      whitenK: frame.whitenK ?? null,
      whitenEps: frame.whitenEps ?? null,
      eps: frame.eps ?? frame.whitenEps ?? null,
      noiseMean: frame.noiseMean ?? null,
      noiseStd: frame.noiseStd ?? null,
      corpusFingerprint: frame.corpusFingerprint ?? null,
      mu: muCopy ? Array.from(muCopy, (v) => Number(v.toFixed(6))) : null,
      eigvals: eigvalsCopy ? eigvalsCopy.map((v) => Number(Number(v).toFixed(6))) : null,
      eigvecs: eigvecsCopy ? eigvecsCopy.map((u) => Array.from(u, (v) => Number(v.toFixed(6)))) : null,
      alpha: alphaCopy ? Array.from(alphaCopy, (v) => Number(v.toFixed(6))) : null,
    }));
    const frozenFrame = Object.freeze({
      ...frame,
      frameId,
      ...(muCopy ? { mu: muCopy } : {}),
      ...(eigvalsCopy ? { eigvals: eigvalsCopy } : {}),
      ...(eigvecsCopy ? { eigvecs: eigvecsCopy } : {}),
      ...(alphaCopy ? { alpha: alphaCopy } : {}),
      frameContentHash: contentHash,
    });
    return { frameSnapshot: frozenFrame, frameId, frameContentHash: contentHash, modelKey: frame.modelKey ?? null };
  }

  function sanitizePublicToken(val, maxLen = 96) {
    if (val === null || val === undefined) return null;
    let s = String(val)
      .replace(/[A-Za-z]:[\\/][^\s"'`<>|)\]},;]+/g, '<REDACTED_PATH>')
      .replace(/(?:^|[\s"'`(=:])\/(?:Users|home|var|tmp|etc|opt|mnt)\/[^\s"'`<>|)\]},;]+/g, ' <REDACTED_PATH>')
      .replace(/\[\s*-?\d+(?:\.\d+)?(?:\s*,\s*-?\d+(?:\.\d+)?){3,}\s*\]/g, '[REDACTED_VECTOR]')
      .replace(/[\r\n\t]+/g, ' ')
      .trim();
    if (s.length > maxLen) s = s.slice(0, maxLen) + '…';
    return s || null;
  }

  function sanitizeSplitFingerprints(obj) {
    if (!obj || typeof obj !== 'object' || Array.isArray(obj)) return null;
    const out = {};
    let count = 0;
    for (const key of ['dev', 'holdout', 'forward', 'adversarial']) {
      const val = obj[key];
      if (typeof val === 'string' && /^[a-f0-9]{64}$/u.test(val)) {
        out[key] = val;
        count += 1;
      }
    }
    return count > 0 ? out : null;
  }

  function acquireRecallSnapshot(sessionId = 'default', { isotropyFrame = null } = {}) {
    const pinnedGeo = isotropyFrame ? cloneAndHashIsotropyFrame(isotropyFrame) : null;

    if (geneVault && typeof geneVault.acquireReadSnapshot === 'function') {
      const vaultSnap = geneVault.acquireReadSnapshot(sessionId);
      if (!pinnedGeo) return vaultSnap;
      const mergedFrameId = pinnedGeo.frameId;
      const mergedFrameHash = pinnedGeo.frameContentHash;
      const mergedModelKey = pinnedGeo.modelKey ?? vaultSnap.modelKey ?? null;
      return Object.freeze({
        ...vaultSnap,
        geometryFrameId: mergedFrameId,
        frameId: mergedFrameId,
        frameContentHash: mergedFrameHash,
        frameSnapshot: pinnedGeo.frameSnapshot,
        modelKey: mergedModelKey,
        toWorkerData: () => toRecallSnapshotData({
          ...vaultSnap,
          geometryFrameId: mergedFrameId,
          frameId: mergedFrameId,
          frameContentHash: mergedFrameHash,
          modelKey: mergedModelKey,
        }),
      });
    }

    const baseGenome = activeGenomeState.genome || getDefaultEchoGenome() || DEFAULT_ECHO_GENOME;
    const genomeSha256 = computeGenomeSha256(baseGenome);
    const frameId = pinnedGeo ? pinnedGeo.frameId : String(options.geometryFrameId || 'frame-default-v1');
    const frameHash = pinnedGeo ? pinnedGeo.frameContentHash : defaultFrameContentHash(frameId);
    const snapData = Object.freeze({
      schemaVersion: GENE_VAULT_SCHEMA_VERSION,
      versionId: activeGenomeState.versionId || `gen-${activeGenomeState.generation || 0}`,
      activationEpoch: activeGenomeState.activationEpoch || 1,
      activeEpoch: activeGenomeState.activationEpoch || 1,
      genomeParams: Object.freeze(structuredClone(baseGenome)),
      genomeDigest: genomeSha256,
      genomeSha256,
      geometryFrameId: frameId,
      frameId,
      frameContentHash: frameHash,
      frameSnapshot: pinnedGeo ? pinnedGeo.frameSnapshot : null,
      modelKey: pinnedGeo?.modelKey ?? null,
      corpusCompatEpoch: options.corpusCompatEpoch ?? 1,
      indexEpoch: options.indexEpoch ?? 1,
      graphPolicyVersion: DEFAULT_GRAPH_POLICY_VERSION,
      fitnessPolicyVersion: DEFAULT_FITNESS_POLICY_VERSION,
      contentSha256: genomeSha256,
      sha256: genomeSha256,
    });
    let released = false;
    return Object.freeze({
      ...snapData,
      snapshotId: `mem-snap-${safeId('rs')}`,
      sessionId: String(sessionId || 'default'),
      acquiredAt: nowIso(),
      toWorkerData: () => toRecallSnapshotData(snapData),
      isReleased: () => released,
      release: () => { released = true; },
    });
  }

  // 3. 初始化 L0/L1/L2 反射弧引擎（不持久化短暂打开随后关闭的 readonly db 句柄）
  const reflexEngines = new Map();
  const neutralFitness = createFitnessRecallView(fitnessStore);
  let lastDbPath = null;
  let cachedOnnxReranker = null;
  let cachedOnnxTier = null;
  let cachedOnnxLastUsedAt = 0;
  let modelIdleTimer = null;

  function disposeModelSafely(instance) {
    if (!instance) return;
    try {
      if (typeof instance.dispose === 'function') {
        Promise.resolve(instance.dispose()).catch(() => {});
      } else if (typeof instance.release === 'function') {
        Promise.resolve(instance.release()).catch(() => {});
      }
    } catch { /* ignore */ }
  }

  function clearModelIdleTimer() {
    if (modelIdleTimer) {
      clearTimeout(modelIdleTimer);
      modelIdleTimer = null;
    }
  }

  function sweepIdleModels() {
    modelIdleTimer = null;
    const ttl = resolveModelIdleMs(options.modelIdleMs);
    if (ttl <= 0) return;
    const now = Date.now();
    let earliestNext = Infinity;

    for (const [tier, entry] of Array.from(cachedEmbedderByTier.entries())) {
      const elapsed = now - (entry.lastUsedAt || 0);
      if (elapsed >= ttl) {
        entry.evicted = true;
        cachedEmbedderByTier.delete(tier);
        if (entry.instance) {
          const inst = entry.instance;
          entry.instance = null;
          disposeModelSafely(inst);
        }
      } else {
        earliestNext = Math.min(earliestNext, Math.max(1, ttl - elapsed));
      }
    }

    if (cachedOnnxReranker) {
      const elapsed = now - cachedOnnxLastUsedAt;
      if (elapsed >= ttl) {
        const prev = cachedOnnxReranker;
        cachedOnnxReranker = null;
        cachedOnnxTier = null;
        cachedOnnxLastUsedAt = 0;
        disposeModelSafely(prev);
      } else {
        earliestNext = Math.min(earliestNext, Math.max(1, ttl - elapsed));
      }
    }

    if (Number.isFinite(earliestNext)) {
      modelIdleTimer = setTimeout(sweepIdleModels, earliestNext);
      if (modelIdleTimer && typeof modelIdleTimer.unref === 'function') modelIdleTimer.unref();
    }
  }

  function scheduleModelIdleSweep() {
    clearModelIdleTimer();
    const ttl = resolveModelIdleMs(options.modelIdleMs);
    if (ttl <= 0) return;
    const now = Date.now();
    let earliestNext = Infinity;
    for (const entry of cachedEmbedderByTier.values()) {
      earliestNext = Math.min(earliestNext, Math.max(1, ttl - (now - (entry.lastUsedAt || now))));
    }
    if (cachedOnnxReranker) {
      earliestNext = Math.min(earliestNext, Math.max(1, ttl - (now - (cachedOnnxLastUsedAt || now))));
    }
    if (Number.isFinite(earliestNext)) {
      modelIdleTimer = setTimeout(sweepIdleModels, earliestNext);
      if (modelIdleTimer && typeof modelIdleTimer.unref === 'function') modelIdleTimer.unref();
    }
  }

  // 4. 实时可观测统计与追踪缓冲
  const recentTraces = [];
  const decision = options.decisionShadow ? createDecisionShadow(options.decisionShadow) : null;
  const configDecisionGate = (config && config.echo && config.echo.decisionGate && typeof config.echo.decisionGate === 'object')
    ? config.echo.decisionGate
    : {};
  const decisionGateCfg = (options.decisionGate && typeof options.decisionGate === 'object')
    ? { ...configDecisionGate, ...options.decisionGate }
    : configDecisionGate;
  const decisionGate = createDecisionGate({
    ...decisionGateCfg,
    erb1Enabled: decisionGateCfg.erb1Enabled === true ? true : DEFAULT_ERB1_ENABLED,
  });
  const outcomeDiagnostics = [];
  const pendingTraces = new Map();
  const recallDedupCache = new Map();
  const turnRecheck = createTurnRecheck(pendingTraces);

  function clearRecallCache() {
    decision?.clear();
    recallDedupCache.clear();
  }

  const handles = new WeakMap();
  let nextHandle=0;
  function getRecallDbVersionTag(dbHandle) {
    // data_version is comparable only across reads on the same connection.
    // A failed probe, user transaction or invalid counter is never a cache hit.
    if (!dbHandle || typeof dbHandle.prepare!=='function')return null;
    try {
      if(dbHandle.isTransaction)return null;
      const dv=Number(dbHandle.prepare('PRAGMA data_version').get()?.data_version);
      const tc=Number(dbHandle.prepare('SELECT total_changes() AS c').get()?.c);
      if(!Number.isSafeInteger(dv)||!Number.isSafeInteger(tc)||dv<1||tc<0)return null;
      if(!handles.has(dbHandle))handles.set(dbHandle,++nextHandle);
      return [handles.get(dbHandle),dv,tc].join('/');
    } catch {return null}
  }

  function rememberDelivery(traceId,sessionId,query,items,conflict) {
    pendingTraces.set(traceId,{traceId,sessionId:String(sessionId),query,items,conflict:Boolean(conflict),at:Date.now()});
    if(pendingTraces.size>MAX_PENDING_TRACES) pendingTraces.delete(pendingTraces.keys().next().value);
  }
  const counters = {
    totalRecalls: 0,
    l0ShortCircuits: 0,
    l1Recalls: 0,
    l2DeepRecalls: 0,
    cragHigh: 0,
    cragAmbiguous: 0,
    cragAbstain: 0,
    dedupedByActivePtrs: 0,
    selfEchoFiltered: 0,
    coldPageIns: 0,
    acceptedEchoItems: 0,
    stagedColdPageIns: 0,
    committedColdPageIns: 0,
    revokedColdPageIns: 0,
    rejectedColdPageIns: 0,
    ptrFlipCount: 0,
    duplicateInjectionCount: 0,
    rerankerApplied: 0,
    outcomesObserved: 0,
    citationsRecorded: 0,
    ignoresRecorded: 0,
    promotionsToL0: 0,
    demotionsToDormant: 0,
    hygieneFilteredTotal: 0,
    negativeConditionExcluded: 0,
    blindspotHits: 0,
  };

  // Darwin-ECHO 策略配置（严格默认关闭自动烧额度，遵循用户拍板的选项 A）
  // 持久化落盘：<dataDir>/echo-darwin-policy.json（重启自动恢复 + 跨关机到期补跑）
  const configDarwin = (config && config.echo && config.echo.darwin && typeof config.echo.darwin === 'object')
    ? config.echo.darwin
    : {};
  const schedulerCfg = (options.darwinScheduler && typeof options.darwinScheduler === 'object')
    ? options.darwinScheduler
    : {};
  const nowMsFn = typeof schedulerCfg.nowFn === 'function' ? schedulerCfg.nowFn : () => Date.now();
  const startupDelayMs = Number.isFinite(Number(schedulerCfg.startupDelayMs))
    ? Math.max(0, Math.trunc(Number(schedulerCfg.startupDelayMs)))
    : DEFAULT_AUTO_STARTUP_DELAY_MS;
  const checkIntervalMs = Number.isFinite(Number(schedulerCfg.checkIntervalMs))
    ? Math.max(10, Math.trunc(Number(schedulerCfg.checkIntervalMs)))
    : DEFAULT_AUTO_CHECK_INTERVAL_MS;
  const overrideIntervalMs = Number.isFinite(Number(schedulerCfg.intervalMs)) && Number(schedulerCfg.intervalMs) > 0
    ? Math.trunc(Number(schedulerCfg.intervalMs))
    : null;
  const autoEvolveOptions = (schedulerCfg.evolveOptions && typeof schedulerCfg.evolveOptions === 'object')
    ? schedulerCfg.evolveOptions
    : null;

  const darwinPolicy = {
    autoWeeklyEnabled: Boolean(configDarwin.autoWeeklyEnabled === true),
    weeklyIntervalDays: clampWeeklyIntervalDays(configDarwin.weeklyIntervalDays, DEFAULT_WEEKLY_INTERVAL_DAYS),
    maxJudgeCases: clampMaxJudgeCases(configDarwin.maxJudgeCases, HARD_LLM_JUDGE_MAX_CASES),
    lastEvolutionAt: null,
    lastEvolutionSummary: null,
    autoEnabledAt: null,
    lastAutoAttemptAt: null,
    lastAutoError: null,
    running: false,
  };

  let darwinPolicyLoadedFromDisk = false;
  if (darwinPolicyReadPath && fs.existsSync(darwinPolicyReadPath)) {
    try {
      const raw = fs.readFileSync(darwinPolicyReadPath, 'utf8').replace(/^\uFEFF/, '');
      const parsed = JSON.parse(raw);
      if (parsed && typeof parsed === 'object') {
        darwinPolicyLoadedFromDisk = true;
        if (typeof parsed.autoWeeklyEnabled === 'boolean') {
          darwinPolicy.autoWeeklyEnabled = parsed.autoWeeklyEnabled;
        }
        if (parsed.weeklyIntervalDays !== undefined) {
          darwinPolicy.weeklyIntervalDays = clampWeeklyIntervalDays(
            parsed.weeklyIntervalDays,
            darwinPolicy.weeklyIntervalDays,
          );
        }
        if (parsed.maxJudgeCases !== undefined) {
          darwinPolicy.maxJudgeCases = clampMaxJudgeCases(
            parsed.maxJudgeCases,
            darwinPolicy.maxJudgeCases,
          );
        }
        if (parsed.lastEvolutionAt !== undefined) {
          darwinPolicy.lastEvolutionAt = normalizeIsoTimestamp(parsed.lastEvolutionAt);
        }
        if (parsed.lastEvolutionSummary && typeof parsed.lastEvolutionSummary === 'object') {
          darwinPolicy.lastEvolutionSummary = parsed.lastEvolutionSummary;
        }
        if (parsed.autoEnabledAt !== undefined) {
          darwinPolicy.autoEnabledAt = normalizeIsoTimestamp(parsed.autoEnabledAt);
        }
        if (parsed.lastAutoAttemptAt !== undefined) {
          darwinPolicy.lastAutoAttemptAt = normalizeIsoTimestamp(parsed.lastAutoAttemptAt);
        }
        if (typeof parsed.lastAutoError === 'string' || parsed.lastAutoError === null) {
          darwinPolicy.lastAutoError = parsed.lastAutoError;
        }
      }
    } catch { /* 策略文件损坏时安全回退至配置默认值，不阻断启动 */ }
  }

  // 若尚未记录 lastEvolutionAt，但存在离线/自动进化生成的基因组文件，则同步对齐最近进化时间戳
  if (!darwinPolicy.lastEvolutionAt && activeGenomeState && activeGenomeState.exists) {
    const latestHist = Array.isArray(activeGenomeState.history) && activeGenomeState.history.length > 0
      ? activeGenomeState.history[activeGenomeState.history.length - 1]
      : null;
    const alignedTs = normalizeIsoTimestamp(activeGenomeState.updatedAt)
      || normalizeIsoTimestamp(latestHist?.promotedAt);
    if (alignedTs) {
      darwinPolicy.lastEvolutionAt = alignedTs;
    }
  }

  function persistDarwinPolicy() {
    if (effectiveReadonly() || !darwinPolicyWritePath) return false;
    const payload = {
      schemaVersion: DARWIN_POLICY_SCHEMA_VERSION,
      updatedAt: new Date(nowMsFn()).toISOString(),
      autoWeeklyEnabled: Boolean(darwinPolicy.autoWeeklyEnabled),
      weeklyIntervalDays: darwinPolicy.weeklyIntervalDays,
      maxJudgeCases: darwinPolicy.maxJudgeCases,
      lastEvolutionAt: darwinPolicy.lastEvolutionAt,
      lastEvolutionSummary: darwinPolicy.lastEvolutionSummary,
      autoEnabledAt: darwinPolicy.autoEnabledAt,
      lastAutoAttemptAt: darwinPolicy.lastAutoAttemptAt,
      lastAutoError: darwinPolicy.lastAutoError,
    };
    atomicWriteJsonSync(darwinPolicyWritePath, payload);
    return true;
  }

  // 若通过静态 config.echo.darwin.autoWeeklyEnabled=true 首次开启且尚无基准时间戳，记录开启时间以供跨关机 7 天到期判据
  if (darwinPolicy.autoWeeklyEnabled && !darwinPolicy.lastEvolutionAt && !darwinPolicy.autoEnabledAt) {
    darwinPolicy.autoEnabledAt = new Date(nowMsFn()).toISOString();
    if (!darwinPolicyLoadedFromDisk) {
      try { persistDarwinPolicy(); } catch {}
    }
  }

  let weeklyStartupTimer = null;
  let weeklyCheckTimer = null;
  let cachedReadonlyStore = null;
  let cachedReadonlyDbPath = null;
  let recallReader = null;

  function closeRecallReader(reader = recallReader) {
    if (!reader) return;
    if (reader === recallReader) recallReader = null;
    clearTimeout(reader.idle);
    reader.retired = true;
    if (reader.users === 0) try { reader.db.close(); } catch {}
  }

  function borrowRecallReader(dbPath) {
    const stat = fs.statSync(dbPath, { bigint: true });
    const identity = `${stat.dev}:${stat.ino}:${stat.birthtimeNs}`;
    if (recallReader && (recallReader.path !== dbPath || recallReader.identity !== identity)) closeRecallReader();
    if (!recallReader) {
      recallReader = { db: openRecallReader(dbPath), path: dbPath, identity, users: 0 };
    }
    clearTimeout(recallReader.idle);
    recallReader.users += 1;
    return recallReader;
  }

  function releaseRecallReader(reader, cancel) {
    reader.users -= 1;
    if (cancel || reader.retired) closeRecallReader(reader);
    else if (reader.users === 0) {
      reader.idle = setTimeout(() => closeRecallReader(reader), RECALL_READER_IDLE_MS).unref();
    }
  }

  function getWeeklyIntervalMs() {
    return overrideIntervalMs || (darwinPolicy.weeklyIntervalDays * DAY_MS) || WEEKLY_INTERVAL_MS;
  }

  function getDueAnchorMs() {
    return parseTimestampMs(darwinPolicy.lastEvolutionAt)
      ?? parseTimestampMs(darwinPolicy.autoEnabledAt);
  }

  function computeNextDueAtIso() {
    if (!darwinPolicy.autoWeeklyEnabled) return null;
    const anchorMs = getDueAnchorMs();
    if (anchorMs === null) return null;
    return new Date(anchorMs + getWeeklyIntervalMs()).toISOString();
  }

  function isWeeklySchedulerActive() {
    return Boolean(weeklyStartupTimer || weeklyCheckTimer);
  }

  function isAutoEvolutionDue(currentMs = nowMsFn()) {
    if (!darwinPolicy.autoWeeklyEnabled || effectiveReadonly()) return false;
    const anchorMs = getDueAnchorMs();
    if (anchorMs === null) return false;
    return (currentMs - anchorMs) >= getWeeklyIntervalMs();
  }

  function getDarwinPolicySnapshot() {
    return {
      ...darwinPolicy,
      schedulerActive: isWeeklySchedulerActive(),
      nextDueAt: computeNextDueAtIso(),
      persistedPath: darwinPolicyWritePath || darwinPolicyReadPath || null,
    };
  }

  function stopWeeklyScheduler() {
    if (weeklyStartupTimer) {
      clearTimeout(weeklyStartupTimer);
      weeklyStartupTimer = null;
    }
    if (weeklyCheckTimer) {
      clearInterval(weeklyCheckTimer);
      weeklyCheckTimer = null;
    }
  }

  function closeCachedReadonlyStore() {
    if (cachedReadonlyStore) {
      try { cachedReadonlyStore.close(); } catch {}
      cachedReadonlyStore = null;
      cachedReadonlyDbPath = null;
    }
  }

  function withReadonlyDb(fn) {
    if (options.db) return fn(options.db);
    const dbPath = metaPathResolver();
    if (!dbPath || !fs.existsSync(dbPath)) {
      closeCachedReadonlyStore();
      return null;
    }
    if (cachedReadonlyStore && cachedReadonlyDbPath !== dbPath) {
      closeCachedReadonlyStore();
    }
    if (!cachedReadonlyStore) {
      cachedReadonlyStore = openMetaStore({ path: dbPath, mode: 'readonly' });
      cachedReadonlyDbPath = dbPath;
    }
    try {
      return fn(cachedReadonlyStore.db, dbPath);
    } catch (err) {
      // 若底层连接异常（如外部重建替换文件导致句柄失效），关闭后重试一次新鲜连接
      closeCachedReadonlyStore();
      if (fs.existsSync(dbPath)) {
        cachedReadonlyStore = openMetaStore({ path: dbPath, mode: 'readonly' });
        cachedReadonlyDbPath = dbPath;
        return fn(cachedReadonlyStore.db, dbPath);
      }
      throw err;
    }
  }

  function withReadwriteDb(fn) {
    if (options.db) return fn(options.db, lastDbPath);
    const dbPath = metaPathResolver();
    if (!dbPath || !fs.existsSync(dbPath)) {
      throw Object.assign(new Error('ECHO 索引库尚未建立（meta.sqlite 不存在）'), { code: 'ECHO_INDEX_MISSING' });
    }
    const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
    try {
      return fn(store.db, dbPath);
    } finally {
      try { store.close(); } catch {}
    }
  }

  // A sixty-second age bound alone cannot authorize a promise. Recheck the
  // two append-only tables on a database revision, including commits from a
  // second connection. A sparse insertion can change COUNT without changing
  // MAX, while an unrelated conversation/embedding write changes neither.
  const ledgerRevisions = new WeakMap();
  function ledgerRevision(db) {
    const tag = getRecallDbVersionTag(db);
    const memo = tag && ledgerRevisions.get(db);
    if (memo?.tag === tag && tag) return memo.value;
    const value = withRecallReadSnapshot(db, () => {
      const tables = db.prepare("SELECT name FROM sqlite_schema WHERE type='table' AND name IN ('mo_ledger','mo_ledger_supersede')").all();
      const known = new Set(tables.map(r=>r.name));
      const schema = Number(db.prepare('PRAGMA schema_version').get()?.schema_version);
      const ledger = known.has('mo_ledger')
        ? db.prepare('SELECT (SELECT COUNT(*) FROM mo_ledger) AS n, (SELECT MAX(row_id) FROM mo_ledger) AS last').get() : null;
      const edits = known.has('mo_ledger_supersede')
        ? db.prepare('SELECT (SELECT COUNT(*) FROM mo_ledger_supersede) AS n, (SELECT MAX(id) FROM mo_ledger_supersede) AS last').get() : null;
      const location = db.location?.();
      let identity = 'connection';
      if (location) {
        const s=fs.statSync(location,{bigint:true});
        identity=[s.dev,s.ino,s.birthtimeNs].join('/');
      }
      return { key:JSON.stringify([identity,schema,ledger?.n,ledger?.last,edits?.n,edits?.last]),
        empty:ledger?.n===0 };
    });
    if (tag) ledgerRevisions.set(db,{tag,value});
    return value;
  }

  async function ensureReflexEngine(db, dbPath, signal, legacy, revision) {
    const isFresh = (entry) => entry && !db.isTransaction && entry.ledgerKey===revision.key &&
      (!dbPath || entry.path === dbPath) && Date.now()-entry.lastRefreshAt<=60_000;
    const cached = reflexEngines.get(legacy);
    const retainDb = Boolean(options.db);
    if (isFresh(cached)) return { engine:cached.engine };
    const filePath = !db.isTransaction && db.location?.();
    let ledgerIndex;
    signal?.throwIfAborted();
    const emptyLedger=revision.empty;
    if (emptyLedger) {
      // This index contains no DB rows. refreshL0Index still applies
      // configured rules and pinned fitness entries on the owning engine.
      ledgerIndex = createReflexArcEngine({autoSyncFitness:false}).getL0IndexSnapshot();
    } else if (filePath) {
      const result = await buildEchoL0InWorker(filePath, signal);
      if (!result.l0Index) return { degradeReason: result.abstainReason };
      ledgerIndex = result.l0Index;
    }
    signal?.throwIfAborted();
    const latest = reflexEngines.get(legacy);
    if (isFresh(latest)) return { engine: latest.engine };
    if (ledgerRevision(db).key!==revision.key) return {degradeReason:'ECHO_LEDGER_CHANGED'};
    let { engine: reflexEngine, lastRefreshAt = 0 } = latest || {};
    if (!reflexEngine || (dbPath && dbPath !== latest.path)) {
      if (reflexEngine && typeof reflexEngine.dispose === 'function') {
        try { reflexEngine.dispose(); } catch {}
      }
      reflexEngine = createReflexArcEngine({
        db: retainDb ? db : null,
        ledgerIndex: retainDb ? ledgerIndex : undefined,
        fitnessStore: legacy ? fitnessStore : neutralFitness,
        l0Mode: options.l0Mode,
        l0BypassThreshold: options.l0BypassThreshold,
        defaultSearchOptions: {
          genome: activeGenomeState.genome || getDefaultEchoGenome() || DEFAULT_ECHO_GENOME,
        },
      });
      if (!retainDb && db && typeof reflexEngine.refreshL0Index === 'function') {
        reflexEngine.refreshL0Index(db, undefined, { retainDb: false, ledgerIndex });
      }
      lastDbPath = dbPath || lastDbPath;
      lastRefreshAt = Date.now();
    } else {
      try {
        if (typeof reflexEngine.refreshL0Index === 'function') {
          const updated=reflexEngine.refreshL0Index(db, undefined, { retainDb, ledgerIndex });
          if (updated?.ok===false) return { degradeReason:'ECHO_QUERY_BUSY' };
        }
        lastRefreshAt = Date.now();
      } catch (err) {
        if (isEchoReadLocked(err)) throw err;
        return { degradeReason:'ECHO_QUERY_WORKER_UNAVAILABLE' };
      }
    }
    reflexEngines.set(legacy, { engine: reflexEngine, path: dbPath, lastRefreshAt,
      ledgerKey:db.isTransaction ? null : revision.key });
    return { engine: reflexEngine };
  }

  async function resolveOptionalRerankerFn(stage, verdict) {
    if (typeof options.rerankerFn === 'function') return options.rerankerFn;
    if (stage !== 'L2' && verdict !== 'ambiguous') return null;
    try {
      const rerankDataDir = dataDir || (modelsRoot ? path.dirname(modelsRoot) : null);
      if (!options.rerankerManager && !rerankDataDir) return null;
      const mgr = options.rerankerManager || getDefaultRerankerManager(rerankDataDir);
      const status = await mgr.getStatus({ forceRefreshHardware: false });
      const installedTier = status && status.activeInstalledTier && status.activeInstalledTier !== 'off'
        ? status.activeInstalledTier
        : null;
      if (!installedTier) return null;
      if (!cachedOnnxReranker || cachedOnnxTier !== installedTier) {
        if (cachedOnnxReranker && typeof cachedOnnxReranker.dispose === 'function') {
          try { await cachedOnnxReranker.dispose(); } catch {}
        }
        cachedOnnxReranker = createOnnxReranker({
          dataDir: rerankDataDir || mgr.dataDir,
          preferredTier: installedTier,
          idleMs: options.modelIdleMs,
        });
        cachedOnnxTier = installedTier;
      }
      cachedOnnxLastUsedAt = Date.now();
      scheduleModelIdleSweep();
      const onnx = cachedOnnxReranker;
      if (!onnx || typeof onnx.rerank !== 'function') return null;
      return async (q, cands) => {
        if (cachedOnnxReranker === onnx) {
          cachedOnnxLastUsedAt = Date.now();
          scheduleModelIdleSweep();
        }
        const rr = await onnx.rerank(q, cands);
        if (cachedOnnxReranker === onnx) {
          cachedOnnxLastUsedAt = Date.now();
          scheduleModelIdleSweep();
        }
        if (!rr || !rr.reranked || !Array.isArray(rr.items)) return [];
        return rr.items.map((it) => ({
          index: Number.isInteger(it.index)
            ? it.index
            : (Number.isInteger(it.originalRank) ? it.originalRank - 1 : undefined),
          key: it.key,
          ptr: it.ptr,
          score: Number(it.rerankScore !== undefined ? it.rerankScore : it.score),
        }));
      };
    } catch {
      return null;
    }
  }

  function encoderSelection(tier, hasVecs) {
    const spec=embedderManager?.getSearchOptions?.(tier) || {};
    const cacheKey=JSON.stringify([tier,spec.subtier||null,spec.dimension||null]);
    return {tier,hasVecs,spec,cacheKey};
  }

  function selectEmbedderTier(db, vectorDb) {
    if (!embedderManager) return { tier: null, hasVecs: false };
    const tier = embedderManager.getEffectiveSearchTier(db, { vectorDb });
    return encoderSelection(tier,tier==='qwen3-0.6b' || tier==='echo-qwen3-elastic' || hasWindowVectorsForTier(db,'bge-small-zh',{vectorDb}));
  }

  async function resolveActiveEmbedder(db, explicitEmbedder, vectorDb = null, selection = null) {
    if (explicitEmbedder) return { embedder: explicitEmbedder, tier: explicitEmbedder.tier || null };
    if (!embedderManager) return { embedder: null, tier: null };
    try {
      const { tier: effectiveTier, hasVecs, spec, cacheKey } = selection ?? selectEmbedderTier(db, vectorDb);
      if (!hasVecs) return { embedder: null, tier: effectiveTier };
      let entry = cachedEmbedderByTier.get(cacheKey);
      if (!entry) {
        const created = { promise: null, instance: null, lastUsedAt: Date.now(), evicted: false };
        created.promise = Promise.resolve().then(() => embedderFactory(effectiveTier,spec)).then((inst) => {
          if (created.evicted || cachedEmbedderByTier.get(cacheKey) !== created) {
            disposeModelSafely(inst);
            return null;
          }
          created.instance = inst || null;
          created.lastUsedAt = Date.now();
          scheduleModelIdleSweep();
          return inst;
        });
        cachedEmbedderByTier.set(cacheKey, created);
        created.promise.catch(() => {
          if (cachedEmbedderByTier.get(cacheKey) === created) {
            cachedEmbedderByTier.delete(cacheKey);
          }
        });
        entry = created;
      } else {
        entry.lastUsedAt = Date.now();
        scheduleModelIdleSweep();
      }
      const loaded = await entry.promise;
      if (cachedEmbedderByTier.get(cacheKey) === entry) {
        entry.lastUsedAt = Date.now();
        scheduleModelIdleSweep();
      }
      return { embedder: loaded || null, tier: effectiveTier };
    } catch {
      return { embedder: null, tier: null };
    }
  }

  /**
   * 后台非阻塞预热向量模型（不阻塞事件循环与首轮用户发言）。
   * 预热完成后模型常驻 `cachedEmbedderByTier`，后续 L1 召回直接零等待复用。
   */
  function warmupEmbedder({ db = null, vectorDb = null, tier = null } = {}) {
    if (options.embedder) {
      return { started: false, alreadyWarm: true, tier: options.embedder.tier || null, promise: Promise.resolve(options.embedder) };
    }
    if (!embedderManager) {
      return { started: false, alreadyWarm: false, tier: null, reason: 'no_embedder_manager', promise: Promise.resolve(null) };
    }
    let selection = null;
    if (tier) {
      selection = encoderSelection(String(tier), true);
    } else if (db) {
      try { selection = selectEmbedderTier(db, vectorDb ?? db); } catch { selection = null; }
    } else {
      try {
        const probed = withReadonlyDb((roDb) => {
          let vdb = vectorDb;
          let ownedVec = null;
          try {
            if (!vdb) {
              const splitPath = resolveVectorsDbForMetaDb(roDb);
              if (splitPath && fs.existsSync(splitPath)) {
                ownedVec = openRecallReader(splitPath);
                vdb = ownedVec;
              }
            }
            return selectEmbedderTier(roDb, vdb ?? roDb);
          } finally {
            try { ownedVec?.close(); } catch {}
          }
        });
        selection = probed || null;
      } catch {
        selection = null;
      }
    }
    if (!selection || !selection.tier || !selection.hasVecs) {
      return { started: false, alreadyWarm: false, tier: selection?.tier ?? null, reason: 'no_vectors_for_tier', promise: Promise.resolve(null) };
    }
    const existing = cachedEmbedderByTier.get(selection.cacheKey);
    if (existing && existing.instance) {
      existing.lastUsedAt = Date.now();
      scheduleModelIdleSweep();
      return { started: false, alreadyWarm: true, tier: selection.tier, promise: Promise.resolve(existing.instance) };
    }
    const bgPromise = resolveActiveEmbedder(db, null, vectorDb, selection)
      .then((res) => res?.embedder || null)
      .catch(() => null);
    return { started: true, alreadyWarm: false, tier: selection.tier, promise: bgPromise };
  }

  if (options.prewarmEmbedder === true || options.warmupEmbedder === true) {
    const prewarmTimer = setTimeout(() => {
      try { warmupEmbedder(); } catch {}
    }, 0);
    if (typeof prewarmTimer.unref === 'function') prewarmTimer.unref();
  }

  // ── RFC v4.3 §1.3 ECHO × 换气 4 步 Round-Trip 抖动遥测状态 ──────────────────
  const thrashWindowMs = Number.isFinite(Number(options.thrashWindowMs)) && Number(options.thrashWindowMs) > 0
    ? Number(options.thrashWindowMs)
    : 5 * 60 * 1000;
  const thrashBySession = new Map();
  function ensureThrashState(sid) {
    const key = String(sid || 'default');
    let st = thrashBySession.get(key);
    if (!st) {
      st = {
        acceptedEchoItems: 0,
        pagedInFromCold: 0,
        pageInCount: 0,
        pageOutCount: 0,
        ptrFlipCount: 0,
        duplicateInjectionCount: 0,
        flipsByPtr: new Map(),
        lastEventByPtr: new Map(),
        events: [],
        tokenCostSamples: [],
      };
      thrashBySession.set(key, st);
    }
    return st;
  }
  function pushThrashEvent(st, kind, ptr) {
    const canon = canonicalPtrKey(ptr);
    if (!canon) return;
    const prev = st.lastEventByPtr.get(canon);
    if (prev && prev !== kind) {
      st.ptrFlipCount += 1;
      counters.ptrFlipCount += 1;
      st.flipsByPtr.set(canon, (st.flipsByPtr.get(canon) || 0) + 1);
    }
    st.lastEventByPtr.set(canon, kind);
    st.events.push({ kind, canon, ptr, at: nowMsFn() });
    if (st.events.length > 2000) st.events.splice(0, st.events.length - 2000);
  }
  function computePercentile(vals, q) {
    if (!Array.isArray(vals) || vals.length === 0) return 0;
    const sorted = vals.slice().sort((a, b) => a - b);
    const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil(sorted.length * q) - 1));
    return sorted[idx];
  }
  function recordPageOut({ sessionId = 'default', ptrs = [] } = {}) {
    const st = ensureThrashState(sessionId);
    let count = 0;
    for (const p of Array.isArray(ptrs) ? ptrs : []) {
      const s = normalizePtr(typeof p === 'object' && p !== null ? p.ptr : p);
      if (!s) continue;
      pushThrashEvent(st, 'pageOut', s);
      st.pageOutCount += 1;
      count += 1;
    }
    return count;
  }
  function getThrashDiagnostics(sessionId = null, { windowMs = thrashWindowMs } = {}) {
    const win = Math.max(1, Number(windowMs) || thrashWindowMs);
    const cutoff = nowMsFn() - win;
    const targetStates = sessionId != null
      ? (thrashBySession.has(String(sessionId)) ? [thrashBySession.get(String(sessionId))] : [])
      : Array.from(thrashBySession.values());

    let acceptedEchoItems = 0;
    let pagedInFromCold = 0;
    let pageInCount = 0;
    let pageOutCount = 0;
    let ptrFlipCount = 0;
    let duplicateInjectionCount = 0;
    const flipsByPtr = {};
    const recentIn = new Set();
    const recentOut = new Set();
    let windowPageIns = 0;
    const allCosts = [];

    for (const st of targetStates) {
      acceptedEchoItems += st.acceptedEchoItems;
      pagedInFromCold += st.pagedInFromCold;
      pageInCount += st.pageInCount;
      pageOutCount += st.pageOutCount;
      ptrFlipCount += st.ptrFlipCount;
      duplicateInjectionCount += st.duplicateInjectionCount;
      for (const [k, v] of st.flipsByPtr.entries()) {
        flipsByPtr[k] = (flipsByPtr[k] || 0) + v;
      }
      for (const ev of st.events) {
        if (ev.at < cutoff) continue;
        if (ev.kind === 'pageIn') {
          recentIn.add(ev.canon);
          windowPageIns += 1;
        } else if (ev.kind === 'pageOut') {
          recentOut.add(ev.canon);
        }
      }
      for (const c of st.tokenCostSamples) allCosts.push(c);
    }

    let repagedPtrCount = 0;
    for (const p of recentIn) {
      if (recentOut.has(p)) repagedPtrCount += 1;
    }

    const r_cold = pagedInFromCold / Math.max(1, acceptedEchoItems);
    const r_repage = repagedPtrCount / Math.max(1, windowPageIns || pageInCount);
    return {
      sessionId: sessionId != null ? String(sessionId) : null,
      r_cold: Number(r_cold.toFixed(6)),
      r_repage: Number(r_repage.toFixed(6)),
      pagedInFromCold,
      acceptedEchoItems,
      pageInCount,
      pageOutCount,
      repagedPtrCount,
      ptrFlipCount,
      flipsByPtr,
      duplicateInjectionCount,
      tokenCosts: {
        p50: computePercentile(allCosts, 0.50),
        p95: computePercentile(allCosts, 0.95),
        samples: allCosts.length,
      },
    };
  }
  function commitPageIns({
    sessionId = 'default',
    generationId = null,
    settlement = null,
    workingSetRegistry = null,
    acceptedEchoItems = null,
  } = {}) {
    const sid = String(sessionId || 'default');
    if (!settlement || typeof settlement !== 'object' || Array.isArray(settlement) || settlement.ok !== true) {
      const revoked = Array.isArray(settlement?.revokedPageIns) ? settlement.revokedPageIns.length : 0;
      counters.revokedColdPageIns += revoked;
      return {
        committed: false,
        code: settlement?.code || 'INFEASIBLE_HARD_BUDGET',
        generationId: settlement?.generationId ?? generationId,
        committedPtrs: [],
      };
    }
    if (settlement.sessionId != null && String(settlement.sessionId) !== '' && String(settlement.sessionId) !== sid) {
      return {
        committed: false,
        code: 'SESSION_MISMATCH',
        generationId: settlement.generationId ?? generationId,
        committedPtrs: [],
      };
    }
    if (generationId && settlement.generationId && String(generationId) !== String(settlement.generationId)) {
      return {
        committed: false,
        code: 'GENERATION_MISMATCH',
        generationId: settlement.generationId,
        committedPtrs: [],
      };
    }

    let registryRes = null;
    if (workingSetRegistry && typeof workingSetRegistry.commitActivePtrs === 'function') {
      registryRes = workingSetRegistry.commitActivePtrs(sid, settlement, {
        generationId: settlement.generationId ?? generationId,
        acceptedEchoItems: acceptedEchoItems ?? undefined,
      });
      if (!registryRes || registryRes.committed !== true) {
        return {
          committed: false,
          code: registryRes?.code || 'REGISTRY_COMMIT_REJECTED',
          generationId: settlement.generationId ?? generationId,
          committedPtrs: [],
          registryResult: registryRes,
        };
      }
    }

    const st = ensureThrashState(sid);
    const pages = Array.isArray(settlement.committedPageIns) ? settlement.committedPageIns : [];
    const committedPtrs = [];
    for (const p of pages) {
      const ptr = normalizePtr(typeof p === 'object' && p !== null ? p.ptr : p);
      if (!ptr) continue;
      committedPtrs.push(ptr);
      st.pageInCount += 1;
      counters.committedColdPageIns += 1;
      pushThrashEvent(st, 'pageIn', ptr);
    }
    if (Array.isArray(settlement.revokedPageIns)) {
      counters.revokedColdPageIns += settlement.revokedPageIns.length;
    }
    if (Number.isFinite(Number(settlement.costs?.total))) {
      st.tokenCostSamples.push(Number(settlement.costs.total));
      if (st.tokenCostSamples.length > 500) st.tokenCostSamples.shift();
    }
    return {
      committed: true,
      generationId: settlement.generationId ?? generationId,
      committedPtrs,
      registryResult: registryRes,
    };
  }

  function recordTrace(trace, ticket, diagnostic) {
    decision?.record(ticket, trace, diagnostic);
    recentTraces.unshift(trace);
    if (recentTraces.length > MAX_RECENT_TRACES) recentTraces.length = MAX_RECENT_TRACES;
  }

  /**
   * 统一神经召回入口：L0 (<5ms) -> L1 (四路 RRF + CRAG) -> (按需 L2 + P1 Reranker)
   * 同时执行换气 v3 双向契约（过滤已在热窗的 activePtrs、标记刚换出的 pagedOutPtrs）。
   */
  async function recall({
    sessionId = 'default',
    query = '',
    stage = 'auto',
    mode,
    evidenceRoute = options.evidenceRoute ?? options.config?.memory?.evidenceRoute ?? process.env.AGENT_SOUL_ECHO_ROUTE,
    enableVector = options.enableVector !== false,
    l0Mode = options.l0Mode,
    l0BypassThreshold = options.l0BypassThreshold,
    useIsotropy = options.useIsotropy,
    isotropyFrame = options.isotropyFrame,
    limit = 6,
    activePtrs = [],
    pagedOutPtrs = [],
    generationId = null,
    budgetGeneration = null,
    activePtrSnapshot = null,
    pagedOutPtrSnapshot = null,
    pagedOutBindings = null,
    aclScope = null,
    embedder = options.embedder || null,
    vectorDb = options.vectorDb || null,
    viewer = undefined,
    forceDeep = false,
    useLegacyImplicitFitness = options.useLegacyImplicitFitness === true,
    channel = options.channel ?? null,
    budgetMs = undefined,
    signal,
  } = {}) {
    const legacyFitness = useLegacyImplicitFitness === true;
    const recallFitness = legacyFitness ? fitnessStore : neutralFitness;
    const rawQ = String(query || '').trim();
    const q = stripPromptWrappers(rawQ, { forQuery: true }) || rawQ;
    const t0 = Date.now();
    const traceId = safeId('etr');
    const ticket = decision?.begin(sessionId);

    if (!q) {
      return {
        ok: true,
        traceId,
        stage: 'NONE',
        verdict: 'abstain',
        abstained: true,
        abstainReason: 'empty_query',
        confidence: 0,
        results: [],
        supersededWarnings: [],
        ms: 0,
      };
    }

    counters.totalRecalls += 1;
    const effectiveGenId = (generationId != null && String(generationId).trim() !== '')
      ? String(generationId).trim()
      : (budgetGeneration?.generationId ?? null);
    const effectiveActiveInput = Array.isArray(activePtrSnapshot)
      ? activePtrSnapshot
      : (Array.isArray(budgetGeneration?.activePtrSnapshot) ? budgetGeneration.activePtrSnapshot : activePtrs);
    const effectivePagedOutInput = Array.isArray(pagedOutPtrSnapshot)
      ? pagedOutPtrSnapshot
      : (Array.isArray(budgetGeneration?.pagedOutPtrSnapshot) ? budgetGeneration.pagedOutPtrSnapshot : pagedOutPtrs);
    // 热工作集避让去重（允许 v4log:/log: 保守避让，防止同帧重复灌入）
    const activeExactSet = new Set();
    const activeAvoidSet = new Set();
    for (const x of Array.isArray(effectiveActiveInput) ? effectiveActiveInput : []) {
      const raw = typeof x === 'object' && x !== null ? x.ptr : x;
      const ex = exactPtrKey(raw);
      const av = activeAvoidancePtrKey(raw);
      if (ex) activeExactSet.add(ex);
      if (av) activeAvoidSet.add(av);
    }
    const activeSet = activeAvoidSet;
    // 冷回页匹配严格保留命名空间（P0-07：绝不把 v4log: 与 log: 混为一谈）
    const pagedOutExactSet = new Set();
    for (const x of Array.isArray(effectivePagedOutInput) ? effectivePagedOutInput : []) {
      const raw = typeof x === 'object' && x !== null ? x.ptr : x;
      const ex = exactPtrKey(raw);
      if (ex) pagedOutExactSet.add(ex);
    }
    const bindingByExactPtr = new Map();
    const bindingByCrossNsProbe = new Map();
    const hasExplicitBindings = Array.isArray(pagedOutBindings) && pagedOutBindings.length > 0;
    for (const b of Array.isArray(pagedOutBindings) ? pagedOutBindings : []) {
      if (!b || typeof b !== 'object' || !b.ptr) continue;
      const rec = createPtrResolutionRecord(b);
      const ex = exactPtrKey(rec.ptr);
      if (ex) {
        bindingByExactPtr.set(ex, rec);
        pagedOutExactSet.add(ex);
      }
      const probe = activeAvoidancePtrKey(rec.ptr);
      if (probe && !bindingByCrossNsProbe.has(probe)) {
        bindingByCrossNsProbe.set(probe, rec);
      }
    }
    const requestedAcl = aclScope != null && String(aclScope).trim() !== '' ? String(aclScope).trim() : null;
    const thrashState = ensureThrashState(sessionId);
    // A5 & P0-08 不变量：在首个异步操作前同步获取不可变 RecallSnapshot 版本束（含深拷贝冻结的真实几何帧），确保整轮召回零混读
    let initialPinnedFrame = isotropyFrame || null;
    if (!initialPinnedFrame && useIsotropy === true && options.db) {
      try {
        const dbHandle = options.db.db ?? options.db;
        const tbl = dbHandle?.prepare?.("SELECT name FROM sqlite_master WHERE type='table' AND name='echo_isotropy_frames'")?.get?.();
        if (tbl) {
          const activeRow = dbHandle.prepare('SELECT source, model_key, dim FROM echo_isotropy_frames WHERE is_active = 1 ORDER BY created_at DESC LIMIT 1').get();
          if (activeRow) {
            initialPinnedFrame = loadActiveIsotropyFrame(dbHandle, activeRow.source, activeRow.model_key, activeRow.dim);
          }
        }
      } catch { /* 回退默认帧 */ }
    }
    const recallSnapshot = acquireRecallSnapshot(sessionId, { isotropyFrame: initialPinnedFrame });
    const recallSnapshotMeta = recallSnapshot.toWorkerData();
    const pinnedIsotropyFrame = recallSnapshot.frameSnapshot || null;
    const genome = recallSnapshot.genomeParams;

    let embedStageStart=null,embedStageDuration=null;
    let embedderDeferredToBackground=false;
    let selectedWarmKey=null;
    const backgroundAtStart=new Set([...cachedEmbedderByTier].filter(([,x])=>x?.promise&&!x?.instance).map(([k])=>k));
    const degradedRecall = (reason, extra = {}) => {
      const ms=Math.max(0,Date.now()-t0);
      const timedOut=reason==='ECHO_L1_TIMEOUT';
      const warming=selectedWarmKey!=null && (backgroundAtStart.has(selectedWarmKey) ||
        (cachedEmbedderByTier.get(selectedWarmKey)?.promise && !cachedEmbedderByTier.get(selectedWarmKey)?.instance));
      return {
        ok:true,traceId,stage:'DEGRADED',verdict:'abstain',abstained:true,
        abstainReason:reason,confidence:0,results:[],supersededWarnings:[],ms,timedOut,
        embedderDeferredToBackground:Boolean(embedderDeferredToBackground || (timedOut && warming)),
        stageTimings:{totalMs:ms,embedderStarted:embedStageStart!==null,
          embedderResolveMs:embedStageDuration??(embedStageStart===null?0:Math.max(0,performance.now()-embedStageStart)),
          partial:true,timedOut},
        ...extra,
      };
    };
    const normalizedChannel = typeof channel === 'string' ? channel.trim().toLowerCase() : '';
    const isQqChannel = normalizedChannel === 'qq' || normalizedChannel.startsWith('qq:') || normalizedChannel.startsWith('qq-');
    const explicitBudget = budgetMs !== undefined && budgetMs !== null && Number.isFinite(Number(budgetMs)) && Number(budgetMs) > 0
      ? Math.trunc(Number(budgetMs))
      : null;
    const configuredDefaultBudget = Number.isFinite(Number(options.l1BudgetMs)) && Number(options.l1BudgetMs) > 0
      ? Math.trunc(Number(options.l1BudgetMs))
      : DEFAULT_L1_BUDGET_MS;
    const effectiveL1BudgetMs = explicitBudget !== null
      ? explicitBudget
      : (isQqChannel ? Math.min(configuredDefaultBudget, DEFAULT_QQ_L1_BUDGET_MS) : configuredDefaultBudget);
    const isDeepRequest = forceDeep || stage === 'L2' || mode === REFLEX_MODES.DEEP;
    const enforceHardDeadline = !isDeepRequest && (isQqChannel || explicitBudget !== null);

    // Preserve case, punctuation and exact boundaries of symbols. Cache
    // scope includes route, limits, channel and selection policy; it must
    // never cross model adapters or change an explicit hybrid request.
    const dedupCacheKey = JSON.stringify([String(sessionId??''),q,String(stage),String(mode??''),
      String(evidenceRoute??''),!!enableVector,String(l0Mode??''),String(l0BypassThreshold??''),
      !!useIsotropy,String(limit),legacyFitness,normalizedChannel,effectiveL1BudgetMs]);
    const cacheEligible = !isDeepRequest && !hasExplicitBindings && !viewer && !requestedAcl &&
      !signal?.aborted && activeExactSet.size===0 && pagedOutExactSet.size===0 &&
      effectiveGenId==null && !budgetGeneration && !vectorDb && !isotropyFrame && !useIsotropy &&
      !legacyFitness && !embedder && String(evidenceRoute??'').toLowerCase()!=='hybrid';
    let preDbVersionTag=null;
    let canUseDedupCache=false;
    const allowVector = enableVector !== false && String(evidenceRoute||'').trim().toLowerCase() !== 'lexical'
      && (forceDeep || (stage !== 'L0' && mode !== REFLEX_MODES.REFLEX_ONLY));
    let vectorOnDemand = false;
    let overlapLoad = false;
    const execRecall = async (db, engine, selectedVectorDb, selection, activeSignal, revision) => {
      const effectiveMode = forceDeep || stage === 'L2' || mode === REFLEX_MODES.DEEP
        ? REFLEX_MODES.DEEP
        : (stage === 'L0' || mode === REFLEX_MODES.REFLEX_ONLY ? REFLEX_MODES.REFLEX_ONLY : REFLEX_MODES.AUTO);

      activeSignal?.throwIfAborted();
      const reflexOnly = effectiveMode === REFLEX_MODES.REFLEX_ONLY;
      const isDeep = effectiveMode === REFLEX_MODES.DEEP;
      const rerankerFn = reflexOnly ? null : await awaitEchoAbortable(resolveOptionalRerankerFn(
        isDeep ? 'L2' : 'L1',
        null,
      ), activeSignal);

      // L1 首轮保护：如果 embedder 尚未热身，不让冷加载冻住主对话超过预算；后台继续完成预热供下轮零等待复用
      const embedStartMs = performance.now();
      let resolvedEmbedder = null;
      embedStageStart=embedStartMs;
      let delayedResolveMs = 0;
      if (!reflexOnly && allowVector) {
        if (embedder) {
          resolvedEmbedder = embedder;
        } else if (isDeep) {
          const out = await awaitEchoAbortable(resolveActiveEmbedder(db, null, selectedVectorDb, selection), activeSignal);
          resolvedEmbedder = out?.embedder || null;
        } else {
          const cachedWarm = selection?.tier ? cachedEmbedderByTier.get(selection.cacheKey) : null;
          if (cachedWarm && cachedWarm.instance) {
            cachedWarm.lastUsedAt = Date.now();
            scheduleModelIdleSweep();
            resolvedEmbedder = cachedWarm.instance;
          } else if (selection?.hasVecs && !(overlapLoad && !cachedWarm)) {
            // A failed early load must not start a second model in this call.
            const loadWithinBudget = async () => {
              const elapsed = Date.now() - t0;
              // 为 FTS / Ledger / CRAG 预留至少 50%（上限 1200ms）预算，防止冷加载饿死基础召回
              const ftsLedgerReserveMs = Math.min(Math.max(50, Math.floor(effectiveL1BudgetMs * 0.50)), 1200);
              const capMs = Math.floor(effectiveL1BudgetMs * 0.35);
              const available = Math.min(effectiveL1BudgetMs - elapsed - ftsLedgerReserveMs, capMs);
              if (available <= 0) {
                const liveWarm = selection?.tier ? cachedEmbedderByTier.get(selection.cacheKey) : null;
                if (!liveWarm?.promise && !liveWarm?.instance) {
                  // 非阻塞触发后台预热，供下轮零等待复用
                  resolveActiveEmbedder(db, null, selectedVectorDb, selection).catch(() => null);
                }
                embedderDeferredToBackground = true;
                return null;
              }
              const promise = resolveActiveEmbedder(db, null, selectedVectorDb, selection);
              let timer;
              const outcome = await awaitEchoAbortable(Promise.race([
                promise.then(
                  (out) => ({ ready: true, embedder: out?.embedder || null }),
                  () => ({ ready: true, embedder: null }),
                ),
                new Promise((resolve) => { timer = setTimeout(() => resolve({ ready: false, embedder: null }), available); }),
              ]), activeSignal).finally(() => clearTimeout(timer));
              embedderDeferredToBackground = !outcome?.ready;
              return outcome?.embedder || null;
            };
            if (vectorOnDemand) {
              // The worker requests embeddings only after the scoped FTS pass
              // and L0 rule checks. The host then verifies the actual weights
              // against the exact registered model selected by that worker.
              const profile=getEmbedderProfile(selection.tier);
              resolvedEmbedder = {
                dimension:profile.dimension, modelId:profile.modelId, deferred:true,
                async embedQueries(texts,space) {
                  const start=performance.now();
                  const provider=await loadWithinBudget();
                  delayedResolveMs += performance.now()-start;
                  if (!provider || !space || !matchesRegisteredSpace(provider,space)) return [];
                  return provider.embedQueries(texts);
                },
              };
            } else {
              resolvedEmbedder=await loadWithinBudget();
            }
          }
        }
      }
      const embedderResolveMs = Number(Math.max(0, performance.now() - embedStartMs).toFixed(3));
      embedStageDuration=embedderResolveMs;
      activeSignal?.throwIfAborted();
      const vectorOptions = {
        evidenceRoute, enableVector: allowVector, forceDeep: isDeep,
        useIsotropy,
        isotropyFrame: pinnedIsotropyFrame || isotropyFrame,
        recallSnapshot: recallSnapshotMeta,
        indexEpoch: recallSnapshotMeta.indexEpoch,
        ...(selectedVectorDb ? { vectorDb: selectedVectorDb } : { preferMetaOnly: true }),
      };

      const remainingL1BudgetMs = !isDeep
        ? Math.max(50, effectiveL1BudgetMs - (Date.now() - t0))
        : undefined;

      let res;
      if (typeof engine.evokeMemory === 'function') {
        res = await engine.evokeMemory(q, {
          db,
          mode: effectiveMode,
          includeCragEvidence: true,
          l0Mode,
          l0BypassThreshold,
          signal: activeSignal,
          limit: Math.max(limit + activeSet.size, limit),
          embedder: resolvedEmbedder,
          embedderResolveMs,
          ...(remainingL1BudgetMs !== undefined ? { budgetMs: remainingL1BudgetMs } : {}),
          ...vectorOptions,
          rerankerFn,
          viewer,
          genome,
          ...(options.cragThresholds ? { cragThresholds: options.cragThresholds } : {}),
        });
      } else {
        res = await echoHybridSearch(db, q, {
          limit: Math.max(limit + activeSet.size, limit),
          embedder: resolvedEmbedder,
          ...vectorOptions,
          offload: true,
          includeCragEvidence: true,
          ...(remainingL1BudgetMs !== undefined ? { budgetMs: remainingL1BudgetMs, timeoutMs: remainingL1BudgetMs } : {}),
          signal: activeSignal,
          rerankerFn,
          viewer,
          genome,
          ...(options.cragThresholds ? { cragThresholds: options.cragThresholds } : {}),
        });
      }
      activeSignal?.throwIfAborted();

      // Step 2.3 修复：当 L1（含 L1_amygdala）判定 ambiguous 时，真正触发可选 ONNX Reranker 精排二审！
      const MIN_AMBIG_RERANK_BUDGET_MS = 50;
      const preStage = String(res?.levelUsed || res?.level || res?.stage || '').toUpperCase();
      const preVerdict = res?.verdict || res?.crag?.verdict || null;
      const hasBudgetForAmbigRerank = isDeep || (!res?.timedOut && (effectiveL1BudgetMs - (Date.now() - t0)) >= MIN_AMBIG_RERANK_BUDGET_MS);
      if (preStage.startsWith('L1') && preVerdict === 'ambiguous' && hasBudgetForAmbigRerank) {
        const ambigReranker = await awaitEchoAbortable(resolveOptionalRerankerFn('L1', 'ambiguous'), activeSignal);
        const ambigRemainingMs = !isDeep ? (effectiveL1BudgetMs - (Date.now() - t0)) : undefined;
        if (typeof ambigReranker === 'function' && (isDeep || ambigRemainingMs >= MIN_AMBIG_RERANK_BUDGET_MS)) {
          try {
            const rerankBudgetOpts = !isDeep
              ? { budgetMs: ambigRemainingMs, timeoutMs: ambigRemainingMs }
              : {};
            const rerankedL1 = await echoHybridSearch(db, q, {
              limit: Math.max(limit + activeSet.size, limit),
              embedder: resolvedEmbedder,
              ...vectorOptions,
              offload: true,
              ...rerankBudgetOpts,
              signal: activeSignal,
              rerankerFn: ambigReranker,
              l0Hits: res.l0Hits,
              l0WarningItems: res.supersededWarning?.items,
              useL0Boost: (l0Mode ?? 'boost_only') === 'boost_only',
              includeCragEvidence: true,
              rerankTopN: 14,
              viewer,
              genome,
              ...(options.cragThresholds ? { cragThresholds: options.cragThresholds } : {}),
            });
            if (rerankedL1?.abstainReason === 'ECHO_QUERY_BUSY') return degradedRecall('ECHO_QUERY_BUSY');
            const baseTimings = res?.stageTimings || res?.trace?.stageTimings || null;
            const extraTimings = rerankedL1?.stageTimings || rerankedL1?.trace?.stageTimings || null;
            const sumNum = (a, b) => Number(((Number(a) || 0) + (Number(b) || 0)).toFixed(3));
            const mergedStageTimings = (baseTimings || extraTimings) ? {
              embedderResolveMs: sumNum(baseTimings?.embedderResolveMs ?? embedderResolveMs, extraTimings?.embedderResolveMs),
              ftsMs: sumNum(baseTimings?.ftsMs, extraTimings?.ftsMs),
              vectorMs: sumNum(baseTimings?.vectorMs, extraTimings?.vectorMs),
              ledgerMs: sumNum(baseTimings?.ledgerMs, extraTimings?.ledgerMs),
              cragMs: sumNum(baseTimings?.cragMs, extraTimings?.cragMs),
              workerFallback: Boolean(baseTimings?.workerFallback || extraTimings?.workerFallback),
              timedOut: Boolean(baseTimings?.timedOut),
              ...(extraTimings?.timedOut || rerankedL1?.timedOut ? { rerankTimedOut: true } : {}),
            } : null;
            if (rerankedL1?.reranker?.applied || rerankedL1?.meta?.ledgerChanged) {
              res = {
                ...res,
                verdict: rerankedL1.verdict,
                abstained: rerankedL1.abstained,
                abstainReason: rerankedL1.abstainReason,
                confidence: rerankedL1.confidence,
                crag: rerankedL1.crag,
                cragEvidence: rerankedL1.cragEvidence,
                cragContext: rerankedL1.cragContext,
                supersededWarning: rerankedL1.supersededWarning,
                l0Hits: rerankedL1.l0Hits,
                l0BoostApplied: rerankedL1.l0BoostApplied,
                reranker: rerankedL1.reranker,
                results: rerankedL1.results,
                items: rerankedL1.items,
                meta: {
                  ...(res.meta || {}),
                  ...(rerankedL1.meta || {}),
                  ledgerChanged: Boolean(res?.meta?.ledgerChanged || rerankedL1?.meta?.ledgerChanged),
                },
                ...(mergedStageTimings ? { stageTimings: mergedStageTimings } : {}),
                trace: {
                  ...(res.trace || {}),
                  reranked: rerankedL1.reranker.applied,
                  ...(mergedStageTimings ? { stageTimings: mergedStageTimings } : {}),
                },
              };
            } else if (mergedStageTimings) {
              res = {
                ...res,
                stageTimings: mergedStageTimings,
                trace: { ...(res.trace || {}), stageTimings: mergedStageTimings },
              };
            }
          } catch { /* 精排二审异常不影响原 L1 结果 */ }
        }
      }
      activeSignal?.throwIfAborted();

      const searchReconciledLedger = !reflexOnly && Boolean(
        res?.meta?.ledgerChanged
        || res?.l2?.hybridMeta?.ledgerChanged
        || res?.l1?.hybridMeta?.ledgerChanged
      );
      const effectiveRevision = searchReconciledLedger ? ledgerRevision(db) : revision;

      const rawItems = Array.isArray(res?.results)
        ? res.results
        : (Array.isArray(res?.items) ? res.items : []);
      let deduped = 0;
      let selfEchoDropped = 0;
      let coldIns = 0;
      let dupInTurn = 0;
      const seenDeliveredPtr = new Set();
      const seenOriginBody = new Set();
      const filtered = [];
      const stagedPageIns = [];
      const rejectedColdPageIns = [];
      const recoveredValues=new Set();
      const repeats=rawItems.map(item=>repetitionKind(item,q));
      const reconsider=repeats.every(Boolean)&&!res?.abstained&&res?.verdict==='high'
        &&String(res?.levelUsed||res?.level||res?.stage||'').toUpperCase().startsWith('L1');
      for (const [position,item] of rawItems.entries()) {
        const exactP = exactPtrKey(item.ptr);
        const avoidP = activeAvoidancePtrKey(item.ptr);
        if ((exactP && activeExactSet.has(exactP)) || (avoidP && activeAvoidSet.has(avoidP))) {
          deduped += 1;
          continue;
        }
        const identity = evidenceIdentity(item);
        const srcId = String(item?.echoSourceId || item?.sourceId || '').trim();
        const normBody = String(item.text || item.snippet || '').normalize('NFKC').replace(/\s+/g, ' ').trim().toLowerCase();
        const originBodyKey = srcId && normBody.length >= 16 ? `${srcId}\u0000${normBody}` : '';
        if ((exactP && seenDeliveredPtr.has(identity)) || (originBodyKey && seenOriginBody.has(originBodyKey))) {
          dupInTurn += 1;
          continue;
        }
        let residual=null;
        if (repeats[position]) {
          if(reconsider&&repeats[position]==='overlap'&&exactP&&
             !bindingByExactPtr.has(exactP)&&!pagedOutExactSet.has(exactP)&&!bindingByCrossNsProbe.has(avoidP)){
            residual=typedResidual(item,q,sessionId);
          }
          if(!residual){
            selfEchoDropped += 1;
            continue;
          }
        }

        // P0-07: 以服务端原始绑定为唯一基准强制执行 verifyPtrEpochBinding() 校验
        const rawBinding = exactP ? (bindingByExactPtr.get(exactP) || null) : null;
        if (!rawBinding && avoidP && bindingByCrossNsProbe.has(avoidP)) {
          // 命中跨命名空间同会话同 seq（例如服务端绑定为 v4log: 而召回为 log:）-> 严禁混用，拒绝作为冷回页！
          const crossBind = bindingByCrossNsProbe.get(avoidP);
          rejectedColdPageIns.push({
            ptr: item.ptr,
            code: 'NAMESPACE_MISMATCH',
            reason: 'namespace_mismatch',
            expectedNamespace: crossBind.namespace,
            actualNamespace: parseBoundPtr(item.ptr)?.namespace ?? null,
          });
          counters.rejectedColdPageIns += 1;
          continue;
        }

        const pagedInFromCold = Boolean(rawBinding || (exactP && pagedOutExactSet.has(exactP)));
        const rawBody = String(item.text || item.snippet || '');
        let verifiedBinding = null;
        if (pagedInFromCold) {
          if (rawBinding) {
            if (requestedAcl && rawBinding.aclScope && rawBinding.aclScope !== requestedAcl) {
              rejectedColdPageIns.push({
                ptr: item.ptr,
                code: 'ACL_SCOPE_MISMATCH',
                reason: 'acl_scope_mismatch',
                expectedAclScope: rawBinding.aclScope,
                actualAclScope: requestedAcl,
              });
              counters.rejectedColdPageIns += 1;
              continue;
            }
            const parsedItemPtr = parseBoundPtr(item.ptr);
            const candidateForVerify = {
              ptr: item.ptr,
              namespace: item.namespace ?? parsedItemPtr?.namespace ?? null,
              sourceId: item.echoSourceId ?? item.sourceId ?? null,
              aclScope: item.aclScope ?? requestedAcl ?? rawBinding.aclScope ?? 'default',
              contentEpoch: item.contentEpoch !== undefined && item.contentEpoch !== null
                ? item.contentEpoch
                : (parsedItemPtr?.contentEpoch !== null && parsedItemPtr?.contentEpoch !== undefined
                  ? parsedItemPtr.contentEpoch
                  : rawBinding.contentEpoch),
              seqStart: item.seqStart ?? item.seq ?? parsedItemPtr?.seqStart ?? null,
              seqEnd: item.seqEnd ?? item.seq ?? parsedItemPtr?.seqEnd ?? null,
              byteStart: item.byteStart !== undefined ? item.byteStart : null,
              byteEnd: item.byteEnd !== undefined ? item.byteEnd : null,
              ...(item.contentHash !== undefined && item.contentHash !== null ? { contentHash: item.contentHash } : {}),
              content: rawBody,
            };
            const verifyRes = verifyPtrEpochBinding(candidateForVerify, rawBinding);
            if (!verifyRes.ok) {
              rejectedColdPageIns.push({
                ptr: item.ptr,
                code: verifyRes.code,
                reason: verifyRes.reason,
              });
              counters.rejectedColdPageIns += 1;
              continue;
            }
            verifiedBinding = rawBinding;
          } else if (hasExplicitBindings) {
            // 调用方提供了显式服务端绑定表，但该冷页缺少对应绑定记录 -> fail-closed 拒收
            rejectedColdPageIns.push({
              ptr: item.ptr,
              code: 'MISSING_SERVER_BINDING',
              reason: 'missing_server_binding',
            });
            counters.rejectedColdPageIns += 1;
            continue;
          } else {
            // 纯旧式无绑定表的只读回页兼容路径（如 v300 旧单测仅传裸 pagedOutPtrs）
            verifiedBinding = createPtrResolutionRecord({
              ptr: item.ptr,
              sourceId: item.echoSourceId ?? item.sourceId ?? null,
              contentEpoch: item.contentEpoch ?? 1,
              sessionId: item.session ?? String(sessionId),
              seqStart: item.seqStart ?? item.seq ?? null,
              seqEnd: item.seqEnd ?? item.seq ?? null,
              aclScope: requestedAcl ?? item.aclScope ?? 'default',
              contentHash: rawBody ? computePtrContentHash(rawBody) : null,
            });
          }
        }

        if (exactP) seenDeliveredPtr.add(identity);
        if (originBodyKey) seenOriginBody.add(originBodyKey);
        const tokenReservation = Math.max(1, estimateTokens(rawBody || String(item.ptr || '')));
        if (pagedInFromCold && verifiedBinding) {
          coldIns += 1;
          stagedPageIns.push({
            id: item.key || item.id || item.ptr,
            ptr: verifiedBinding.ptr || item.ptr,
            namespace: verifiedBinding.namespace,
            contentEpoch: verifiedBinding.contentEpoch,
            contentHash: verifiedBinding.contentHash,
            seqStart: verifiedBinding.seqStart,
            seqEnd: verifiedBinding.seqEnd,
            byteStart: verifiedBinding.byteStart,
            byteEnd: verifiedBinding.byteEnd,
            aclScope: verifiedBinding.aclScope,
            sourceId: verifiedBinding.sourceId,
            generationId: effectiveGenId,
            tokens: tokenReservation,
            tokenReservation,
            text: rawBody,
            pagedInFromCold: true,
          });
        }
        const fitEntry = recallFitness.get?.(item.ptr || item.key);
        if(residual?.kind==='bound')recoveredValues.add(residual.value);
        filtered.push({
          ...item,
          ...(residual?{typedResidual:residual.kind}:{}),
          pagedInFromCold,
          ...(pagedInFromCold && verifiedBinding ? {
            stagedColdPageIn: true,
            namespace: verifiedBinding.namespace,
            contentEpoch: verifiedBinding.contentEpoch,
            contentHash: verifiedBinding.contentHash,
            aclScope: verifiedBinding.aclScope,
            tokenReservation,
            generationId: effectiveGenId,
          } : {}),
          fitnessScore: fitEntry ? fitEntry.fitness : (item.fitness?.score ?? item.fitnessScore ?? 0.5),
          fitnessTier: fitEntry ? fitEntry.tier : (item.fitness?.tier || item.fitnessTier || FITNESS_TIERS.L1),
        });
        if (filtered.length >= limit) break;
      }

      counters.dedupedByActivePtrs += deduped;
      counters.selfEchoFiltered += selfEchoDropped;
      counters.duplicateInjectionCount += dupInTurn;
      thrashState.duplicateInjectionCount += dupInTurn;

      const resolvedStage = String(res?.levelUsed || res?.level || res?.stage || (effectiveMode === REFLEX_MODES.DEEP ? 'L2' : 'L1')).toUpperCase();
      if (resolvedStage.startsWith('L0')) counters.l0ShortCircuits += 1;
      else if (resolvedStage.startsWith('L2')) counters.l2DeepRecalls += 1;
      else counters.l1Recalls += 1;

      // Both Reflex paths can truncate before rawItems reaches the kernel.
      // Recheck the delivered order against the full evidence behind each
      // pointer, even when no further deduplication was necessary here.
      const dropped = filtered.length < rawItems.length;
      let crag = res?.crag;
      if (!res?.abstained && (dropped || Array.isArray(res?.cragEvidence))) {
        const evidence = new Map(res?.cragEvidence?.map(c => [c.key, c]));
        crag = evaluateCragGate({
          query: q,
          candidates: filtered.map(c => ({ ...evidence.get(c.key), ...c })),
          ...res?.cragContext,
        });
        // A downgrade must also remove any text that only a high verdict could deliver.
        if (crag.verdict === 'ambiguous' && !resolvedStage.startsWith('L2')) {
          for (const item of filtered) {
            delete item.text;
            delete item.snippet;
            delete item.hitWindowText;
            item.hintOnly = true;
            item.verificationHint = crag.verificationHint;
          }
        }
      }
      let rechecked = crag !== res?.crag;
      let verdict = (rechecked ? crag.verdict : res?.verdict ?? crag?.verdict)
        ?? (filtered.length > 0 ? 'high' : 'abstain');
      const abstained = Boolean(res?.abstained || verdict === 'abstain' || filtered.length === 0);
      let deliveryReview=res?.deliveryReview || res?.l1?.deliveryReview || null;
      // Check each automatic excerpt, not just the highest-scoring record.
      // A value beyond the rendered text is not evidence the model will see.
      if (verdict === 'high' && !resolvedStage.startsWith('L0')
          && res?.cragContext?.evidenceRoute !== 'hybrid') {
        const sources=new Map((res?.cragEvidence??[]).map(it=>[it.key,it]));
        const reviewed=reviewDelivery(q,filtered,{limit:REFLEX_EXCERPT_CHARS,lookup:it=>sources.get(it.key),
          verifyPremise:!isDeep&&!resolvedStage.startsWith('L2')});
        filtered.splice(0,filtered.length,...reviewed.items);
        for (const item of filtered) {
          if(!item.typedResidual||item.hintOnly)continue;
          const conflict=recoveredValues.size>1;
          if(item.typedResidual==='bound'&&!item.answerCaution&&!conflict)continue;
          const reason=conflict?'conflict':'unbound-value';
          reviewed.report.held++;
          reviewed.report.reasons[reason]=(reviewed.report.reasons[reason]||0)+1;
          if(conflict)reviewed.report.conflict=true;
          item.hintOnly=true;
          item.verificationHint='记录含有新的数值，但与所问关系尚未对齐。请回查原文。';
          delete item.snippet;delete item.text;delete item.hitWindowText;
        }
        deliveryReview={...reviewed.report,
          repaired:Math.max(reviewed.report.repaired,deliveryReview?.repaired||0),
          held:Math.max(reviewed.report.held,deliveryReview?.held||0),
          reasons:{...deliveryReview?.reasons,...reviewed.report.reasons},
          advisories:{...deliveryReview?.advisories,...reviewed.report.advisories},
          conflict:reviewed.report.conflict||Boolean(deliveryReview?.conflict)};
        const requested = compileDeliveryRequirement(q);
        if (requested) {
          for (const item of filtered) {
            if (item.hintOnly) continue;
            const body = item.snippet || item.text || '';
            const excerpt = String(stripPromptWrappers(body) || body).replace(/\s+/g,' ').slice(0,REFLEX_EXCERPT_CHARS);
            if (!missingDeliveryEvidence(requested,excerpt,{
              sourceLength:Math.max(body.length, item.text?.length ?? 0, item.hitWindowText?.length ?? 0),
              dispersed:res?.cragContext?.dispersedEvidence,
            })) continue;
            item.hintOnly = true;
            item.verificationHint = requested.kind === 'open'
              ? '当前摘录对问题的覆盖不足，请核对原文。' : '当前摘录没有所问的具体值，请核对原文。';
            if (!resolvedStage.startsWith('L2')) {
              delete item.text;
              delete item.snippet;
              delete item.hitWindowText;
            }
          }
        }
      }
      if (!abstained && verdict === 'high' && filtered.every(item => item.hintOnly)) {
        // A strong full record can still become a weak *excerpt*. Report
        // that distinction to clients and never clear a blind spot for it.
        verdict = 'ambiguous';
        rechecked = true;
        crag = {
          ...crag, verdict, decision:verdict, cragState:CRAG_STATES.NEEDS_VERIFICATION,
          confidence:Math.min(.49, Number(crag?.confidence ?? .49) || 0),
          needsVerification:true, abstained:false, abstainReason:null,
          verificationHint:explainDeliveryGap(deliveryReview)||(filtered.some(x=>x.typedResidual)?'记录有新数值，但与所问关系尚未对齐。请回查原文。':'当前只有相关线索，需打开原文核实。'),
        };
      }
      // Staging precedes the final CRAG decision. An ambiguous result can
      // expose a pointer, never a cold payload via the independent budget path.
      if (stagedPageIns.length && (abstained || verdict === 'ambiguous' || filtered.some(c=>c.hintOnly))) {
        const held = new Set(filtered.filter(c=>abstained || verdict === 'ambiguous' || c.hintOnly).map(evidenceIdentity));
        for (let i=stagedPageIns.length-1; i>=0; i--) {
          const page=stagedPageIns[i];
          if (!abstained && verdict !== 'ambiguous' && !held.has(evidenceIdentity(page))) continue;
          rejectedColdPageIns.push({ptr:page.ptr,sourceId:page.sourceId,code:'EVIDENCE_NOT_CONFIRMED',reason:'missing_body_authority'});
          stagedPageIns.splice(i,1);
        }
        for (const item of filtered) if (held.has(evidenceIdentity(item)) && item.pagedInFromCold) {
          item.pagedInFromCold=false;
          item.stagedColdPageIn=false;
          item.hintOnly=true;
          delete item.text; delete item.snippet; delete item.hitWindowText;
        }
        coldIns = stagedPageIns.length;
      }
      counters.coldPageIns += coldIns;
      counters.stagedColdPageIns += stagedPageIns.length;
      if (abstained) counters.cragAbstain += 1;
      else if (verdict === 'ambiguous') counters.cragAmbiguous += 1;
      else counters.cragHigh += 1;

      const acceptedCountThisTurn = abstained ? 0 : filtered.length;
      if (acceptedCountThisTurn > 0) {
        counters.acceptedEchoItems += acceptedCountThisTurn;
        thrashState.acceptedEchoItems += acceptedCountThisTurn;
        thrashState.pagedInFromCold += coldIns;
      }
      const turnThrashDiag = getThrashDiagnostics(sessionId);

      const resolvedReranker = res?.reranker || res?.l2?.reranker || null;
      if (resolvedReranker?.applied || res?.trace?.reranked) counters.rerankerApplied += 1;

      let resolvedChannels = res?.channels || res?.l1?.hybridMeta?.channels || res?.l2?.hybridMeta?.channels || null;
      if (embedderDeferredToBackground && resolvedChannels?.vector?.reason==='no_vector_provider') {
        resolvedChannels={...resolvedChannels,vector:{...resolvedChannels.vector,
          reason:'embedder_deferred',deferredToBackground:true}};
      }
      const v31HygieneTotal = Number(resolvedChannels?.v31?.hygieneFiltered?.total ?? res?.meta?.hygieneFiltered?.total ?? 0);
      const v31NegExcluded = Number(
        resolvedChannels?.v31?.excludedByNegativeConditionCount
        ?? (Array.isArray(res?.meta?.excludedByNegativeCondition) ? res.meta.excludedByNegativeCondition.length : 0),
      );
      if (v31HygieneTotal > 0) counters.hygieneFilteredTotal += v31HygieneTotal;
      if (v31NegExcluded > 0) {
        counters.negativeConditionExcluded += v31NegExcluded;
        recentNegativeConditionExcluded += v31NegExcluded;
      }

      const resolvedConfidence = Number(
        (rechecked ? crag.confidence : res?.confidence)
        ?? res?.l1?.confidence
        ?? res?.l2?.confidence
        ?? res?.crag?.confidence
        ?? (resolvedStage.startsWith('L0') && !abstained ? Math.min(1, Number(res?.l0?.hits?.[0]?.score) || 0.95) : 0),
      );
      const resolvedAbstainReason = rechecked ? crag.abstainReason : (
        res?.abstainReason || res?.l1?.abstainReason || res?.l2?.abstainReason || crag?.abstainReason || null
      );

      // ECHO v3.1 元认知盲区闭环：弃权自动记录并自检，高置信命中自动解盲
      let blindspotCheck = null;
      let blindspotAdvisory = null;
      if (abstained) {
        const preCheck = blindspotStore.selfCheck(q);
        blindspotStore.recordAbstain({
          query: q,
          reason: resolvedAbstainReason || 'abstain',
          sessionId: String(sessionId),
          confidence: resolvedConfidence,
        });
        blindspotCheck = blindspotStore.selfCheck(q);
        if (preCheck.hitBlindspot || (blindspotCheck && blindspotCheck.abstainCount >= 2)) {
          counters.blindspotHits += 1;
          blindspotAdvisory = blindspotCheck.advisory;
        }
      } else if (verdict === 'high' && filtered.length > 0 && !filtered[0].hintOnly && !filtered[0].answerCaution && resolvedConfidence >= 0.55) {
        blindspotStore.markResolvedByRecall({
          query: q,
          topPtr: filtered[0]?.ptr || filtered[0]?.key || null,
          confidence: resolvedConfidence,
        });
      }

      const ms = Date.now() - t0;
      const rawStageTimings = res?.stageTimings || res?.trace?.stageTimings || null;
      const timedOut = Boolean(res?.timedOut || rawStageTimings?.timedOut || resolvedAbstainReason === 'ECHO_L1_TIMEOUT');
      const stageTimings = {
        embedderResolveMs: Number(((rawStageTimings?.embedderResolveMs ?? embedderResolveMs)+delayedResolveMs).toFixed(3)),
        ftsMs: rawStageTimings?.ftsMs ?? 0,
        vectorMs: rawStageTimings?.vectorMs ?? 0,
        ledgerMs: rawStageTimings?.ledgerMs ?? 0,
        cragMs: rawStageTimings?.cragMs ?? 0,
        totalMs: ms,
        workerFallback: Boolean(rawStageTimings?.workerFallback || embedderDeferredToBackground || timedOut),
        timedOut,
      };
      const supersededWarnings = Array.isArray(res?.supersededWarnings)
        ? res.supersededWarnings
        : (res?.supersededWarning && res.supersededWarning.message ? [res.supersededWarning.message] : []);
      const deonticGuard = res?.deonticGuard ?? res?.l1?.deonticGuard ?? null;
      const epistemicHint = res?.epistemicHint ?? res?.crag?.epistemicHint ?? crag?.epistemicHint ?? null;
      const trace = {
        traceId,
        at: nowIso(),
        sessionId: String(sessionId),
        queryPreview: q.length > 96 ? q.slice(0, 96) + '…' : q,
        stage: resolvedStage,
        verdict: abstained ? 'abstain' : verdict,
        confidence: resolvedConfidence,
        abstained,
        abstainReason: resolvedAbstainReason,
        timedOut,
        embedderDeferredToBackground,
        stageTimings,
        blindspotTopic: blindspotCheck && blindspotCheck.hitBlindspot ? blindspotCheck.topic : null,
        returnedCount: abstained ? 0 : filtered.length,
        vectorRole: resolvedChannels?.vector?.role ?? null,
        routeReason: resolvedChannels?.vector?.routingReason ?? null,
        dedupedByActivePtrs: deduped,
        coldPageIns: coldIns,
        deliveryReview,
        l0Bypassed: Boolean(res?.l0Bypassed),
        l0BoostApplied: Boolean(res?.l0BoostApplied),
        rerankerApplied: Boolean(resolvedReranker?.applied || res?.trace?.reranked),
        channels: resolvedChannels ? {
          fts: resolvedChannels.fts?.count || 0,
          vector: resolvedChannels.vector?.count || 0,
          ledger: resolvedChannels.ledger?.count || 0,
          bridge: resolvedChannels.bridge?.count || 0,
        } : null,
        returnedPtrs: abstained ? [] : filtered.map((x) => x.ptr || x.key),
        supersededWarnings,
        deonticGuard: deonticGuard ? { triggered: Boolean(deonticGuard.triggered), mode: deonticGuard.mode || null, targets: Array.isArray(deonticGuard.targets) ? deonticGuard.targets.slice(0, 6) : [] } : null,
        epistemicHint: epistemicHint ? { status: epistemicHint.status || null, slotType: epistemicHint.slotType || null } : null,
        recallSnapshot: {
          versionId: recallSnapshotMeta.versionId,
          activationEpoch: recallSnapshotMeta.activationEpoch,
          activeEpoch: recallSnapshotMeta.activationEpoch,
          genomeDigest: recallSnapshotMeta.genomeDigest,
          geometryFrameId: recallSnapshotMeta.geometryFrameId,
          frameId: recallSnapshotMeta.frameId,
          frameContentHash: recallSnapshotMeta.frameContentHash,
          modelKey: recallSnapshotMeta.modelKey,
          corpusCompatEpoch: recallSnapshotMeta.corpusCompatEpoch,
          indexEpoch: recallSnapshotMeta.indexEpoch,
          contentSha256: recallSnapshotMeta.contentSha256,
        },
        ms,
      };
      // Online Zero-False-Reject echo-decision Gate (hard-evidence veto vs soft-evidence Fail-Open)
      // P1-02 / P1-03: In live-guarded mode, `decisionGate.apply` always enforces mandatory
      // permission/revocation exclusions (even on degraded evaluation), and the exact survivor
      // set is enforced across ALL delivery channels including `stagedPageIns`.
      let decisionGateResult = null;
      if (decisionGate.mode !== 'off' && !abstained && filtered.length > 0) {
        decisionGateResult = await decisionGate.apply(filtered, {
          nowMs: Date.now(),
          permit: decisionGateCfg.permit,
          knownRevokedRoots: decisionGateCfg.knownRevokedRoots,
          stamp: ticket?.issued ?? null,
        });
        if (decisionGate.mode === 'live-guarded' && (decisionGateResult.diagnostics?.applied || decisionGateResult.diagnostics?.mandatoryExclusionsApplied)) {
          filtered.splice(0, filtered.length, ...decisionGateResult.items);
        }
      }
      if (stagedPageIns.length > 0 && decisionGate.mode === 'live-guarded' && decisionGateResult) {
        // P1-03: Match staged cold pages by source-qualified `evidenceIdentity()` (never bare ptr/id).
        const survivingIds = new Set(filtered.map(evidenceIdentity));
        for (let i = stagedPageIns.length - 1; i >= 0; i -= 1) {
          const sp = stagedPageIns[i];
          if (!survivingIds.has(evidenceIdentity(sp))) {
            rejectedColdPageIns.push({ ptr: sp.ptr, sourceId: sp.sourceId, code: 'ECHO_DECISION_VETOED', reason: 'decision_gate_excluded' });
            stagedPageIns.splice(i, 1);
          }
        }
        coldIns = stagedPageIns.length;
      }
      const finalAbstained = Boolean(abstained || (decisionGate.mode === 'live-guarded' && filtered.length === 0 && (decisionGateResult?.diagnostics?.applied || decisionGateResult?.diagnostics?.mandatoryExclusionsApplied)));
      if (decisionGateResult && (decisionGateResult.diagnostics?.applied || decisionGateResult.diagnostics?.mandatoryExclusionsApplied)) {
        trace.verdict = finalAbstained ? 'abstain' : verdict;
        trace.abstained = finalAbstained;
        trace.returnedCount = finalAbstained ? 0 : filtered.length;
        if (finalAbstained && !trace.abstainReason && decisionGateResult.vetoed?.length) {
          trace.abstainReason = 'ECHO_DECISION_HARD_VETO';
        }
      }

      // Do not emit or credit a stale result when a correction arrives
      // during model warmup, retrieval or reranking.
      if (ledgerRevision(db).key!==effectiveRevision.key) return degradedRecall('ECHO_LEDGER_CHANGED');
      recordTrace(trace, ticket, decision ? { rawCandidates: rawItems.length, selfEchoDropped } : undefined);

      // Empty and abstained requests are opportunities too. Keep the local
      // trace (no evidence credited) rather than selecting only successful hits.
      if (!finalAbstained && filtered.length > 0) {
        rememberDelivery(traceId,sessionId,q,filtered,deliveryReview?.conflict);
      }

      return {
        ok: true,
        traceId,
        stage: resolvedStage,
        verdict: finalAbstained ? 'abstain' : verdict,
        confidence: trace.confidence,
        abstained: finalAbstained,
        abstainReason: finalAbstained ? (trace.abstainReason || (decisionGateResult?.vetoed?.length ? 'ECHO_DECISION_HARD_VETO' : null)) : trace.abstainReason,
        timedOut,
        embedderDeferredToBackground,
        stageTimings,
        blindspot: blindspotCheck,
        blindspotAdvisory,
        dedupedByActivePtrs: deduped,
        coldPageIns: coldIns,
        generationId: effectiveGenId,
        stagedPageIns: finalAbstained ? [] : stagedPageIns,
        rejectedColdPageIns,
        atomicGroups: res?.meta?.relational?.atomicGroups ?? res?.l1?.hybridMeta?.relational?.atomicGroups ?? null,
        pairCouplings: res?.meta?.relational?.pairCouplings ?? res?.l1?.hybridMeta?.relational?.pairCouplings ?? null,
        thrashDiagnostics: turnThrashDiag,
        supersededWarnings,
        deonticGuard,
        epistemicHint,
        crag,
        verdictSemantics: {
          verdict: finalAbstained ? 'abstain' : verdict,
          meaning: finalAbstained
            ? 'abstained_insufficient_or_vetoed_evidence'
            : (verdict === 'high'
              ? 'retrieval_confidence_high_not_verified_truth'
              : 'needs_origin_verification'),
          citedThresholdNote: '0.22 is the CRAG lexical/confidence floor or abstain cap, not a reply-citation probability',
          isVerifiedAnswer: false,
        },
        deliveryReview,
        decisionGate: decisionGateResult
          ? {
            ...decisionGateResult.diagnostics,
            vetoed: decisionGateResult.vetoed,
            advisory: decisionGateResult.advisory,
            foldedDuplicatesDropped: decisionGateResult.foldedDuplicatesDropped,
          }
          : { mode: decisionGate.mode, erb1Enabled: decisionGate.erb1Enabled, applied: false, degraded: false },
        supersededWarning: res?.supersededWarning ?? null,
        l0Hits: res?.l0Hits ?? [],
        l0Bypassed: trace.l0Bypassed,
        l0BoostApplied: trace.l0BoostApplied,
        channels: resolvedChannels,
        reranker: resolvedReranker,
        recallSnapshot: trace.recallSnapshot,
        results: finalAbstained ? [] : filtered,
        ...eventDiagnosticsForRecall({ results: finalAbstained ? [] : filtered }, [], { question: q }),
        trace,
        ms,
      };
    };

    let ownedDb;
    let ownedVectorDb;
    let borrowedReader;
    const deadlineController = enforceHardDeadline ? new AbortController() : null;
    const effectiveSignal = deadlineController ? deadlineController.signal : signal;
    let timedOutByHardCap = false;
    let deadlineTimer = null;
    const onExternalAbort = deadlineController ? () => { deadlineController.abort(); } : null;
    if (deadlineController && signal) {
      if (signal.aborted) {
        deadlineController.abort();
      } else {
        signal.addEventListener('abort', onExternalAbort, { once: true });
      }
    }
    try {
      effectiveSignal?.throwIfAborted();
      const dbPath = options.db ? lastDbPath : metaPathResolver();
      if (!options.db && (!dbPath || !fs.existsSync(dbPath))) return degradedRecall('meta_db_unavailable');
      const db = options.db ? (options.db.db ?? options.db)
        : (embedder || embedderManager)
          ? (borrowedReader = borrowRecallReader(dbPath)).db
          : (ownedDb = openRecallReader(dbPath));
      // Resolve the real reader before attempting a hit. An ephemeral
      // handle cannot validate a previous handle's data_version. A split
      // store needs independent versioning so is not cached as one database.
      // P1-03: Never serve stale dedup-cache hits when guarded permission/revocation dependencies are active.
      const guardedBypassCache = decisionGate.mode === 'live-guarded'
        || typeof decisionGateCfg.permit === 'function'
        || (Array.isArray(decisionGateCfg.knownRevokedRoots) && decisionGateCfg.knownRevokedRoots.length > 0);
      if(!guardedBypassCache && cacheEligible && (options.db || borrowedReader) && !(allowVector && resolveVectorsDbForMetaDb(db))){
        preDbVersionTag=getRecallDbVersionTag(db);
        canUseDedupCache=Boolean(preDbVersionTag);
      }
      if(canUseDedupCache){
        const cached=recallDedupCache.get(dedupCacheKey);
        if(cached){
          recallDedupCache.delete(dedupCacheKey);
          const age=Date.now()-cached.at;
          if(age>=0 && age<RECALL_DEDUP_TTL_MS && cached.dbVersionTag===preDbVersionTag &&
              cached.snapshotSha===recallSnapshotMeta.contentSha256){
            recallDedupCache.set(dedupCacheKey,cached);
            const hit=structuredClone(cached.result),ms=Math.max(0,Date.now()-t0);
            const trace={...hit.trace,traceId,at:nowIso(),cacheHit:true,ms};
            delete trace.delivery;
            recordTrace(trace, ticket);
            rememberDelivery(traceId,sessionId,q,hit.results,hit.deliveryReview?.conflict);
            return {...hit,trace,traceId,cacheHit:true,ms};
          }
        }
      }
      const runCore = async () => {
        let selectedVectorDb = allowVector ? vectorDb?.db ?? vectorDb : null;
        const selection = withRecallReadSnapshot(db, () => {
          if (!allowVector) return {tier:null,hasVecs:false};
          if (!selectedVectorDb) {
            const splitPath = resolveVectorsDbForMetaDb(db);
            if (splitPath) {
              try { selectedVectorDb = ownedVectorDb = openRecallReader(splitPath); }
              catch (err) { if (isEchoReadLocked(err)) throw err; }
            }
          }
          const prepareSelection = () => {
            let selection = { tier: null, hasVecs: false };
            if (!embedder) {
              // The database paths were already resolved. Passing meta explicitly when
              // there is no split prevents the model manager from reopening it implicitly.
              try { selection = selectEmbedderTier(db, selectedVectorDb ?? db); }
              catch (err) { if (isEchoReadLocked(err)) throw err; }
            }
            return selection;
          };
          return selectedVectorDb && selectedVectorDb !== db
            ? withRecallReadSnapshot(selectedVectorDb, prepareSelection)
            : prepareSelection();
        });
        selectedWarmKey=selection?.cacheKey??null;
        // Release the read snapshots before any model loading or worker dispatch.
        // A fuzzy search that already requires an embedding can prepare its
        // model while a cold L0 worker builds the ledger index. Never submit
        // text here. Delay typed requests until the lexical result is known.
        effectiveSignal?.throwIfAborted();
        if (allowVector && !embedder && !isDeepRequest && selection?.hasVecs) {
          vectorOnDemand = (!evidenceRoute || evidenceRoute==='adaptive')
            && ['qwen3-0.6b','bge-small-zh'].includes(selection.tier)
            && (focusedVectorBudget() || compileEvidenceQuery(q).constrained);
          const ttl = resolveModelIdleMs(options.modelIdleMs);
          if (!vectorOnDemand && !enforceHardDeadline && !db.isTransaction &&
              (ttl===0 || ttl>=effectiveL1BudgetMs) && !cachedEmbedderByTier.has(selectedWarmKey)) {
            overlapLoad=true;
            void resolveActiveEmbedder(db,null,selectedVectorDb,selection).catch(()=>null);
          }
        }
        const revision=ledgerRevision(db);
        const { engine, degradeReason } = await ensureReflexEngine(db, dbPath, effectiveSignal, legacyFitness, revision);
        if (!engine) return degradedRecall(degradeReason);
        return await execRecall(db, engine, selectedVectorDb, selection, effectiveSignal, revision);
      };

      let result;
      if (deadlineController && effectiveL1BudgetMs > 0) {
        const remainingDeadlineMs = Math.max(1, effectiveL1BudgetMs - (Date.now() - t0));
        const corePromise = runCore();
        corePromise.catch(() => {});
        const deadlinePromise = new Promise((resolve) => {
          deadlineTimer = setTimeout(() => {
            timedOutByHardCap = true;
            deadlineController.abort();
            resolve(degradedRecall('ECHO_L1_TIMEOUT', { timedOut: true }));
          }, remainingDeadlineMs);
          if (deadlineTimer && typeof deadlineTimer.unref === 'function') deadlineTimer.unref();
        });
        result = await Promise.race([corePromise, deadlinePromise]);
      } else {
        result = await runCore();
      }

      if (
        canUseDedupCache
        && result
        && result.ok === true
        && !result.timedOut
        && !timedOutByHardCap
        && !signal?.aborted
        && result.abstainReason !== 'ECHO_L1_TIMEOUT'
        && result.abstainReason !== 'ECHO_QUERY_ABORTED'
        && result.abstainReason !== 'ECHO_QUERY_BUSY'
        && result.abstainReason !== 'ECHO_LEDGER_CHANGED'
      ) {
        const tag=getRecallDbVersionTag(db);
        if (tag && tag===preDbVersionTag && !result.abstained && result.results?.length &&
            !result.embedderDeferredToBackground && !result.stagedPageIns?.length) {
          let snapshot;
          try {snapshot=structuredClone(result)} catch { /* non-serializable extra data is not cacheable */ }
          if(snapshot){
            recallDedupCache.delete(dedupCacheKey);
            recallDedupCache.set(dedupCacheKey,{at:Date.now(),snapshotSha:recallSnapshotMeta.contentSha256,
              dbVersionTag:tag,result:snapshot});
            if(recallDedupCache.size>RECALL_DEDUP_MAX_ENTRIES)
              recallDedupCache.delete(recallDedupCache.keys().next().value);
          }
        }
      }
      return result;
    } catch (err) {
      if (signal?.aborted) return degradedRecall('ECHO_QUERY_ABORTED');
      if (timedOutByHardCap) return degradedRecall('ECHO_L1_TIMEOUT', { timedOut: true });
      if (isEchoReadLocked(err)) {
        emptyEchoRecall('ECHO_QUERY_BUSY');
        return degradedRecall('ECHO_QUERY_BUSY');
      }
      return {
        ok: false,
        traceId,
        stage: 'ERROR',
        verdict: 'abstain',
        abstained: true,
        abstainReason: String((err && err.message) || err).slice(0, 160),
        confidence: 0,
        results: [],
        supersededWarnings: [],
        ms: Date.now() - t0,
      };
    } finally {
      if (deadlineTimer) clearTimeout(deadlineTimer);
      if (signal && onExternalAbort) {
        try { signal.removeEventListener('abort', onExternalAbort); } catch {}
      }
      try { recallSnapshot.release(); } catch {}
      try { ownedVectorDb?.close(); } catch {}
      try { ownedDb?.close(); } catch {}
      if (borrowedReader) releaseRecallReader(borrowedReader, signal?.aborted || timedOutByHardCap);
    }
  }

  /** Record end-of-turn citation diagnostics without changing ranking state. */
  function observeOutcome({
    traceId = null,
    sessionId = null,
    replyText = '',
    usedIds = null,
    ignoredIds = null,
    deliveredIds = null,
    deliveredEvidence = null,
    diagnosticOnly = true,
    verifiedHumanAction = false,
  } = {}) {
    const diagnostic = diagnosticOnly !== false || verifiedHumanAction !== true || effectiveReadonly();
    let pending = traceId ? pendingTraces.get(traceId) : null;
    if (!traceId && sessionId) {
      // Fall back only when the caller did not supply an explicit trace.
      for (const [k, v] of pendingTraces.entries()) {
        if (v.sessionId === String(sessionId)) pending = v;
      }
    }
    if (!pending) {
      return { ok: true, observed: false, diagnosticOnly: diagnostic, reason: 'no_pending_trace' };
    }
    if (sessionId != null && String(sessionId) !== pending.sessionId) {
      return { ok: true, observed: false, diagnosticOnly: diagnostic, reason: 'trace_session_mismatch' };
    }
    const deliveredKeys = Array.isArray(deliveredEvidence) ? new Set(deliveredEvidence.map(evidenceIdentity)) : null;
    const delivered = Array.isArray(deliveredIds) ? new Set(deliveredIds.map(exactPtrKey).filter(Boolean)) : null;
    pendingTraces.delete(pending.traceId);
    counters.outcomesObserved += 1;
    clearRecallCache();

    const explicitUsed = Array.isArray(usedIds) ? new Set(usedIds.map(String)) : null;
    const explicitIgnored = Array.isArray(ignoredIds) ? new Set(ignoredIds.map(String)) : null;
    const replyTokens = replyText ? extractReplyTokens(replyText) : null;
    const queryText = pending.query || '';

    const shifts = [];
    const observations = [];
    const runBatchUpdate = () => {
      for (const item of pending.items) {
        const memId = String(item.ptr || item.key || '');
        if (!memId || (deliveredKeys ? !deliveredKeys.has(evidenceIdentity(item)) :
          delivered && !delivered.has(exactPtrKey(memId)))) continue;

        let cited = false;
        if (explicitUsed) cited = explicitUsed.has(memId);
        else if (explicitIgnored && explicitIgnored.has(memId)) cited = false;
        else cited = isMemoryCitedInReply(item, replyText, replyTokens, queryText);

        const disputed=pending.heldKey===proofKey(item);
        observations.push({ id: memId, source: disputed ? 'rechecked' : cited ? 'cited' : 'ignored' });
        if (disputed) continue;
        if (cited) counters.citationsRecorded += 1;
        else counters.ignoresRecorded += 1;
        if (diagnostic) continue;

        const beforeTier = fitnessStore.get?.(memId)?.tier || FITNESS_TIERS.L1;
        let updated = null;
        if (cited) {
          if (typeof fitnessStore.recordReward === 'function') {
            // v3.2.0 在线反馈：温和调权 [0.88, 1.12]，不再自动晋升 L0
            updated = fitnessStore.recordReward(memId, {
              source: 'cited',
              diagnosticOnly: false,
              verifiedHumanAction: true,
              weight: 1.0,
              allowAutoPromoteL0: false,
              meta: { ptr: item.ptr, kind: item.kind, snippet: String(item.snippet || '').slice(0, 120) },
            });
          }
        } else {
          if (typeof fitnessStore.recordPenalty === 'function') {
            // v3.2.0 在线反馈：温和降权，不再 3 次未引用即封杀 L2_dormant
            updated = fitnessStore.recordPenalty(memId, {
              source: 'ignored',
              diagnosticOnly: false,
              verifiedHumanAction: true,
              allowAutoDormantOnIgnored: false,
              meta: { ptr: item.ptr, kind: item.kind },
            });
          }
        }

        const afterTier = updated?.tier || beforeTier;
        if (afterTier !== beforeTier) {
          if (afterTier === FITNESS_TIERS.L0) counters.promotionsToL0 += 1;
          if (afterTier === FITNESS_TIERS.L2) counters.demotionsToDormant += 1;
          shifts.push({ id: memId, from: beforeTier, to: afterTier, fitness: updated?.fitness ?? null });
        }
      }
    };
    if (!diagnostic && typeof fitnessStore.batch === 'function') fitnessStore.batch(runBatchUpdate);
    else runBatchUpdate();

    if (shifts.length > 0) refreshFitnessIndexes();
    const settledTrace=recentTraces.find(t=>t.traceId===pending.traceId);
    if(settledTrace)settledTrace.delivery={observed:observations.length,rechecked:!!pending.reviewed,
      notDelivered:Math.max(0,pending.items.length-observations.length)};
    outcomeDiagnostics.push({ traceId: pending.traceId, at: Date.now(), observations });
    if (outcomeDiagnostics.length > 256) outcomeDiagnostics.shift();

    return {
      ok: true,
      observed: true,
      traceId: pending.traceId,
      itemCount: observations.length,
      notDeliveredCount: pending.items.length - observations.length,
      diagnosticOnly: diagnostic,
      observations: observations.map((entry) => ({ ...entry })),
      shifts,
    };
  }

  /**
   * 人工生态位干预：置顶至 L0 金牌、唤醒 L2_dormant 或手动沉降降噪（原话永不删）。
   */
  function applyFitnessAction({ id, action, note = '', verifiedHumanAction = false } = {}) {
    if (verifiedHumanAction !== true || effectiveReadonly()) {
      throw Object.assign(new Error('Fitness actions require explicit human confirmation and a writable store'), { code: 'HUMAN_CONFIRMATION_REQUIRED' });
    }
    const memId = String(id || '').trim();
    if (!memId) throw Object.assign(new Error('id is required'), { code: 'INVALID_INPUT' });
    let rec = null;
    const runAction = () => {
      if (action === 'pin') {
        // 显式人工置顶：赋予高适应度并锁定到 L0_reflex（pinnedHardRule: true）
        for (let i = 0; i < 4; i += 1) {
          rec = fitnessStore.recordReward(memId, {
            source: 'adopted',
            weight: 2.0,
            pinnedHardRule: true,
            meta: { pinned: true, note: String(note || '').slice(0, 120) },
          });
        }
      } else if (action === 'wake') {
        rec = fitnessStore.recordReward(memId, {
          source: 'adopted',
          weight: 2.0,
          allowResurrectSuperseded: true,
          meta: { woke: true, manualDormant: false },
        });
      } else if (action === 'dormant') {
        for (let i = 0; i < 4; i += 1) {
          rec = fitnessStore.recordPenalty(memId, {
            source: 'dismissed',
            meta: { manualDormant: true },
          });
        }
      } else {
        throw Object.assign(new Error('action must be pin | wake | dormant'), { code: 'INVALID_INPUT' });
      }
    };
    if (typeof fitnessStore.batch === 'function') fitnessStore.batch(runAction);
    else runAction();
    clearRecallCache();

    refreshFitnessIndexes();
    return { ok: true, id: memId, action, record: rec };
  }

  function refreshFitnessIndexes() {
    for (const { engine } of reflexEngines.values()) {
      try {
        withReadonlyDb((db) => engine.refreshL0Index(db, undefined, { retainDb: Boolean(options.db) }));
      } catch {}
    }
  }

  function hasDarwinApprovalKey() {
    const raw = String(process.env.ECHO_DARWIN_APPROVAL_KEY || '').trim();
    return /^[0-9a-f]{64}$/i.test(raw);
  }

  /**
   * Darwin-ECHO 权重竞争进化（支持离线客观分或双闸门 LLM 判官盲评）。
   * 严格执行：默认不自动烧额度；强脱敏；单轮 maxJudgeCases 硬封顶 <= 20 题；20 代原子回滚；
   * 若未配置 ECHO_DARWIN_APPROVAL_KEY 且无外部校验器/自定义评判函数，显式返回 PROPOSAL_ONLY 止空转。
   */
  async function evolveNow({
    generations = 6,
    populationSize = 8,
    seed = Date.now() & 0xffff,
    withLlmJudge = false,
    maxJudgeCases = darwinPolicy.maxJudgeCases,
    llmJudgeFn = null,
    llmEndpoint = null,
    evaluateGenomeFn = null,
    evaluateHoldoutFn = null,
    selectJudgeCasesFn = null,
    embedder = null,
    fixturePath = '',
    promoteApproved = false,
    approvalTicket = null,
    verifyApprovalTicket = options.verifyDarwinApprovalTicket,
    evaluationProvenance = null,
    dryRun = false,
  } = {}) {
    if (darwinPolicy.running) {
      return { ok: false, code: 'EVOLUTION_BUSY', error: 'Darwin-ECHO 进化任务正在运行中，请稍候' };
    }
    darwinPolicy.running = true;
    let defaultEvaluator = null;
    let ownedOnnxEmbedder = null;
    try {
      const approvalConfigured = hasDarwinApprovalKey() || typeof verifyApprovalTicket === 'function';
      const hasCustomEval = typeof evaluateGenomeFn === 'function';

      // Attempt real ONNX embedder when caller did not supply custom evaluator/embedder
      let resolvedEmbedder = embedder || options.embedder || null;
      let onnxLoadError = null;
      // Resolve eligibility before loading a model. An ineligible proposal
      // must not load ONNX weights or start background inference.
      if (approvalConfigured && !hasCustomEval && !resolvedEmbedder) {
        try {
          ownedOnnxEmbedder = await loadDarwinOnnxEmbedder({
            tier: options.darwinOnnxTier,
            modelDir: options.darwinModelDir,
          });
          resolvedEmbedder = ownedOnnxEmbedder;
        } catch (err) {
          onnxLoadError = String((err && err.message) || err).slice(0, 180);
        }
      }

      // Stop idle synthetic spinning when no approval key/verifier is configured
      if (!approvalConfigured && !hasCustomEval) {
        const nowIsoStr = new Date(nowMsFn()).toISOString();
        darwinPolicy.lastEvolutionAt = nowIsoStr;
        darwinPolicy.lastEvolutionSummary = {
          promoted: false,
          proposalOnly: true,
          status: 'PROPOSAL_ONLY',
          reason: 'DARWIN_APPROVAL_KEY_MISSING',
          baselineScore: null,
          championScore: null,
          delta: 0,
          usedLlmJudge: false,
          dryRun: true,
          blockedBySyntheticGuard: false,
          onnxAvailable: Boolean(resolvedEmbedder),
        };
        darwinPolicy.lastAutoError = null;
        if (!effectiveReadonly() && !dryRun) {
          try { persistDarwinPolicy(); } catch {}
        }
        return {
          ok: true,
          status: 'PROPOSAL_ONLY',
          proposalOnly: true,
          promoted: false,
          reason: 'DARWIN_APPROVAL_KEY_MISSING',
          promotionBlockedReason: 'DARWIN_APPROVAL_KEY_MISSING',
          blockedBySyntheticGuard: false,
          onnxAvailable: Boolean(resolvedEmbedder),
          onnxError: onnxLoadError,
          generation: activeGenomeState.generation || 0,
          baseline: null,
          champion: null,
          objectiveDelta: 0,
        };
      }

      const cappedCases = Math.min(HARD_LLM_JUDGE_MAX_CASES, Math.max(1, Number(maxJudgeCases) || HARD_LLM_JUDGE_MAX_CASES));
      let judgeFn = llmJudgeFn;
      if (withLlmJudge && !judgeFn && llmEndpoint && llmEndpoint.baseUrl && llmEndpoint.apiKey && llmEndpoint.model) {
        judgeFn = createOpenAiCompatibleLlmJudge(llmEndpoint);
      }

      let evalFn = evaluateGenomeFn;
      let holdoutFn = evaluateHoldoutFn;
      let pickJudgeCases = selectJudgeCasesFn;
      if (typeof evalFn !== 'function') {
        if (!resolvedEmbedder) {
          return {
            ok: true,
            status: 'PROPOSAL_ONLY',
            proposalOnly: true,
            promoted: false,
            reason: 'DARWIN_ONNX_UNAVAILABLE',
            promotionBlockedReason: 'DARWIN_ONNX_UNAVAILABLE',
            blockedBySyntheticGuard: false,
            onnxAvailable: false,
            onnxError: onnxLoadError,
            generation: activeGenomeState.generation || 0,
            baseline: null,
            champion: null,
            objectiveDelta: 0,
          };
        }
        defaultEvaluator = await createDefaultDarwinEvaluator({
          fixturePath,
          embedder: resolvedEmbedder,
        });
        // v3.2.0 双榜门禁：Dev 榜搜索 + Holdout 榜验真
        evalFn = defaultEvaluator.evaluateDev;
        if (typeof holdoutFn !== 'function') {
          if (!defaultEvaluator.holdoutCount) {
            return {
              ok: false, promoted: false, code: 'INSUFFICIENT_HOLDOUT',
              error: '独立留出题为空，无法验证候选效果。请补充题库后重试。',
              evaluatorSource: defaultEvaluator.source,
              queryCount: defaultEvaluator.queryCount, holdoutCount: 0,
            };
          }
          holdoutFn = defaultEvaluator.evaluateHoldout;
        }
        if (typeof pickJudgeCases !== 'function') {
          pickJudgeCases = defaultEvaluator.selectJudgeCases;
        }
      }

      const attachedEmbedder = resolvedEmbedder;
      const attachedSynthetic = attachedEmbedder && !inspectDarwinEmbedder(attachedEmbedder);
      const customProvenance = attachedSynthetic
        ? { ...evaluationProvenance, isSyntheticEmbedder: true }
        : evaluationProvenance;
      const provenance = defaultEvaluator?.evaluationProvenance || customProvenance;
      const effectiveDryRun = Boolean(dryRun || effectiveReadonly());

      const effectiveJudgeFn = (withLlmJudge && typeof judgeFn === 'function') ? judgeFn : null;
      const res = await runEvolutionCycle({
        generations: Math.max(1, Math.min(20, Number(generations) || 6)),
        populationSize: Math.max(4, Math.min(16, Number(populationSize) || 8)),
        seed,
        dataDir: genomeDir,
        dryRun: effectiveDryRun,
        promoteApproved,
        approvalTicket,
        verifyApprovalTicket,
        evaluationProvenance: provenance,
        llmJudgeFn: effectiveJudgeFn,
        llmJudgeMaxCases: cappedCases,
        evaluateGenomeFn: evalFn,
        evaluateHoldoutFn: holdoutFn || null,
        selectJudgeCasesFn: pickJudgeCases || null,
        baselineGenome: activeGenomeState.genome || DEFAULT_ECHO_GENOME,
      });

      const blockedBySyntheticGuard = res.promotionBlockedReason === 'SYNTHETIC_EVALUATOR_BLOCKED_FROM_PRODUCTION';

      darwinPolicy.lastEvolutionAt = new Date(nowMsFn()).toISOString();
      darwinPolicy.lastEvolutionSummary = {
        promoted: res.promoted,
        baselineScore: res.baseline?.objectiveScore ?? null,
        championScore: res.champion?.objectiveScore ?? null,
        delta: res.objectiveDelta ?? 0,
        usedLlmJudge: Boolean(effectiveJudgeFn),
        dryRun: effectiveDryRun,
        blockedBySyntheticGuard,
      };
      darwinPolicy.lastAutoError = null;
      if (!effectiveDryRun) {
        try { persistDarwinPolicy(); } catch {}
      }

      if (res.promoted) {
        const reloaded = loadActiveGenome(genomeDir);
        activeGenomeState = { ...reloaded, source: 'disk' };
        setDefaultEchoGenome(activeGenomeState.genome);
      }

      return {
        ok: true,
        ...res,
        blockedBySyntheticGuard,
        evaluatorSource: defaultEvaluator ? defaultEvaluator.source : 'custom',
        isSyntheticEmbedder: provenance?.isSyntheticEmbedder ?? null,
        queryCount: defaultEvaluator ? defaultEvaluator.queryCount : null,
      };
    } finally {
      if (defaultEvaluator) {
        try { defaultEvaluator.cleanup(); } catch {}
      }
      if (ownedOnnxEmbedder && typeof ownedOnnxEmbedder.dispose === 'function') {
        try { await ownedOnnxEmbedder.dispose(); } catch {}
      }
      darwinPolicy.running = false;
    }
  }

  function rollbackEvolution(targetGeneration = null, { verifyApprovalTicket = options.verifyDarwinApprovalTicket } = {}) {
    if (effectiveReadonly()) return { ok: false, code: 'SOUL_READONLY' };
    if (!genomeDir) {
      return { ok: false, code: 'NO_GENOME_DIR', error: '未配置基因组落盘目录' };
    }
    const rollbackOpts = { verifyApprovalTicket,
      ...(Number.isInteger(targetGeneration) ? { targetGeneration } : {}) };
    const res = rollbackGenome(genomeDir, rollbackOpts);
    if (res && res.ok && res.genome) {
      const reloaded = loadActiveGenome(genomeDir);
      activeGenomeState = { ...reloaded, source: reloaded.exists ? 'disk' : 'default' };
      setDefaultEchoGenome(activeGenomeState.genome);
    }
    return res;
  }

  async function checkAndRunDueAutoEvolution() {
    if (!darwinPolicy.autoWeeklyEnabled || darwinPolicy.running || effectiveReadonly()) {
      return { triggered: false, reason: 'inactive_or_busy' };
    }
    if (!hasDarwinApprovalKey() && typeof options.verifyDarwinApprovalTicket !== 'function'
      && !(autoEvolveOptions && typeof autoEvolveOptions.evaluateGenomeFn === 'function')) {
      return { triggered: false, status: 'PROPOSAL_ONLY', proposalOnly: true, reason: 'DARWIN_APPROVAL_KEY_MISSING' };
    }
    if (!isAutoEvolutionDue()) {
      return { triggered: false, reason: 'not_due' };
    }
    darwinPolicy.lastAutoAttemptAt = new Date(nowMsFn()).toISOString();
    try {
      const result = await evolveNow({
        generations: 6,
        withLlmJudge: false,
        ...(autoEvolveOptions || {}),
        promoteApproved: false,
        approvalTicket: null,
      });
      if (result && result.ok === false && result.code === 'EVOLUTION_BUSY') {
        return { triggered: false, reason: 'busy' };
      }
      if (result?.ok === false) {
        darwinPolicy.lastAutoError = result.error || result.code;
        try { persistDarwinPolicy(); } catch {}
        return { triggered: false, reason: 'error', error: darwinPolicy.lastAutoError, code: result.code };
      }
      darwinPolicy.lastAutoError = null;
      try { persistDarwinPolicy(); } catch {}
      return { triggered: true, result };
    } catch (err) {
      darwinPolicy.lastAutoError = String((err && err.message) || err).slice(0, 240);
      try { persistDarwinPolicy(); } catch {}
      return { triggered: false, reason: 'error', error: darwinPolicy.lastAutoError };
    }
  }

  function syncWeeklyScheduler({ runStartupCheck = true } = {}) {
    if (!darwinPolicy.autoWeeklyEnabled || effectiveReadonly()) {
      stopWeeklyScheduler();
      return;
    }
    if (!weeklyCheckTimer) {
      weeklyCheckTimer = setInterval(() => {
        checkAndRunDueAutoEvolution().catch(() => {});
      }, checkIntervalMs);
      if (typeof weeklyCheckTimer.unref === 'function') weeklyCheckTimer.unref();
    }
    if (runStartupCheck && !weeklyStartupTimer) {
      weeklyStartupTimer = setTimeout(() => {
        weeklyStartupTimer = null;
        checkAndRunDueAutoEvolution().catch(() => {});
      }, startupDelayMs);
      if (typeof weeklyStartupTimer.unref === 'function') weeklyStartupTimer.unref();
    }
  }

  function setAutoWeeklyPolicy({ enabled, autoWeeklyEnabled, weeklyIntervalDays, maxJudgeCases } = {}) {
    const wasEnabled = darwinPolicy.autoWeeklyEnabled;
    const nextEnabled = typeof enabled === 'boolean'
      ? enabled
      : (typeof autoWeeklyEnabled === 'boolean' ? autoWeeklyEnabled : undefined);
    if (typeof nextEnabled === 'boolean') {
      darwinPolicy.autoWeeklyEnabled = nextEnabled;
    }
    if (weeklyIntervalDays !== undefined && Number.isFinite(Number(weeklyIntervalDays))) {
      darwinPolicy.weeklyIntervalDays = clampWeeklyIntervalDays(
        weeklyIntervalDays,
        darwinPolicy.weeklyIntervalDays,
      );
    }
    if (maxJudgeCases !== undefined && Number.isFinite(Number(maxJudgeCases))) {
      darwinPolicy.maxJudgeCases = clampMaxJudgeCases(maxJudgeCases, darwinPolicy.maxJudgeCases);
    }
    if (darwinPolicy.autoWeeklyEnabled && !wasEnabled) {
      // 记录显式开启时间戳：若从未跑过进化，避免点击开关瞬间阻塞主线程，同时确保跨关机满 7 天必触发
      darwinPolicy.autoEnabledAt = new Date(nowMsFn()).toISOString();
      darwinPolicy.lastAutoError = null;
    }
    if (!darwinPolicy.autoWeeklyEnabled) {
      stopWeeklyScheduler();
    }
    persistDarwinPolicy();
    if (darwinPolicy.autoWeeklyEnabled && !effectiveReadonly()) {
      syncWeeklyScheduler({ runStartupCheck: true });
    }
    return getDarwinPolicySnapshot();
  }

  // 启动自动挂载：若持久化策略或静态配置已启用每周自动进化，启动即挂载跨关机到期检查调度器
  if (darwinPolicy.autoWeeklyEnabled && !isReadonly) {
    syncWeeklyScheduler({ runStartupCheck: true });
  }

  function getFitnessSnapshot(limit = 50) {
    const l0 = typeof fitnessStore.listByTier === 'function' ? fitnessStore.listByTier(FITNESS_TIERS.L0) : [];
    const active = typeof fitnessStore.listByTier === 'function' ? fitnessStore.listByTier(FITNESS_TIERS.L1) : [];
    const dormant = typeof fitnessStore.listByTier === 'function' ? fitnessStore.listByTier(FITNESS_TIERS.L2) : [];
    l0.sort((a, b) => (b.fitness || 0) - (a.fitness || 0));
    dormant.sort((a, b) => (a.fitness || 0) - (b.fitness || 0));
    return {
      total: l0.length + active.length + dormant.length,
      counts: {
        l0Reflex: l0.length,
        l1Active: active.length,
        l2Dormant: dormant.length,
      },
      l0Reflex: l0.slice(0, limit),
      l2Dormant: dormant.slice(0, limit),
    };
  }

  function getDarwinSnapshot() {
    let loaded = activeGenomeState;
    if (genomeDir) {
      try {
        const fresh = loadActiveGenome(genomeDir);
        if (fresh && fresh.genome) {
          loaded = { ...fresh, source: fresh.exists ? 'disk' : 'default' };
        }
      } catch {}
    }
    return {
      ok: true,
      generation: loaded.generation || 0,
      source: loaded.source || 'default',
      genomePath: genomeDir ? getGenomeFilePath(genomeDir) : null,
      policyPath: darwinPolicyWritePath || darwinPolicyReadPath || null,
      activeGenome: loaded.genome || DEFAULT_ECHO_GENOME,
      history: Array.isArray(loaded.history) ? loaded.history.slice(-20).map(({ approvalTicket, ...entry }) => ({
        ...entry, ...(approvalTicket?.approver ? { approver: approvalTicket.approver } : {}),
      })) : [],
      policy: getDarwinPolicySnapshot(),
    };
  }

  function getObservabilitySnapshot() {
    const fit = getFitnessSnapshot(20);
    return {
      ok: true,
      version: 'echo-kernel/3.0',
      counters: { ...counters },
      thrashDiagnostics: getThrashDiagnostics(),
      fitness: fit.counts,
      darwin: {
        generation: activeGenomeState.generation || 0,
        autoWeeklyEnabled: darwinPolicy.autoWeeklyEnabled,
        weeklyIntervalDays: darwinPolicy.weeklyIntervalDays,
        maxJudgeCases: darwinPolicy.maxJudgeCases,
        running: darwinPolicy.running,
        schedulerActive: isWeeklySchedulerActive(),
        lastEvolutionAt: darwinPolicy.lastEvolutionAt,
        nextDueAt: computeNextDueAtIso(),
        lastEvolutionSummary: darwinPolicy.lastEvolutionSummary,
      },
      recentTracesCount: recentTraces.length,
      latestTrace: recentTraces[0] || null,
    };
  }

  function getRecentTraces(limit = 30) {
    return recentTraces.slice(0, Math.max(1, Math.min(MAX_RECENT_TRACES, Number(limit) || 30)));
  }

  // ── ECHO v3.1 治理 / 条件负路由 / 盲区地图统一入口 ──────────────────────────
  function scanHygiene(opts = {}) {
    const res = withReadonlyDb((db) => scanEchoHygiene(db, opts));
    if (!res) {
      return {
        ok: true,
        scannedRows: 0,
        findings: { injection: 0, secondhand_transcript: 0, duplicate_mo: 0 },
        quarantinedCount: 0,
        byKind: { injection: 0, secondhand_transcript: 0, duplicate_mo: 0 },
        samples: [],
      };
    }
    lastHygieneScan = {
      at: nowIso(),
      scannedRows: res.scannedRows,
      findings: res.findings,
      quarantinedCount: res.quarantinedCount,
    };
    return res;
  }

  function purifyHygiene(opts = {}) {
    if (opts && opts.dryRun === true) {
      const res = withReadonlyDb((db) => purifyEchoHygiene(db, { ...opts, dryRun: true, fitnessStore: null }));
      return res || {
        ok: true,
        dryRun: true,
        quarantinedAdded: 0,
        totalQuarantined: 0,
        demotedCount: 0,
      };
    }
    const res = withReadwriteDb((db) => purifyEchoHygiene(db, { ...opts, dryRun: false, fitnessStore }));
    clearRecallCache();
    return res;
  }

  function restoreHygiene(opts = {}) {
    const res = withReadwriteDb((db) => restoreEchoHygiene(db, opts));
    clearRecallCache();
    return res;
  }

  function listConditions() {
    const items = withReadonlyDb((db) => listLedgerConditions(db));
    return Array.isArray(items) ? items : [];
  }

  function setCondition(opts = {}) {
    const res = withReadwriteDb((db) => setLedgerCondition(db, opts));
    clearRecallCache();
    return res;
  }

  function listBlindspots(limit = 50) {
    return blindspotStore.getBlindspotOverview(limit);
  }

  function resolveBlindspot(topic) {
    return blindspotStore.resolveBlindspot(topic);
  }

  function getV31Overview() {
    const hygieneSummary = withReadonlyDb((db) => getHygieneSummary(db)) || {
      quarantinedCount: 0,
      byKind: { injection: 0, secondhand_transcript: 0, duplicate_mo: 0 },
    };
    const conditionItems = listConditions();
    const blindspotOverview = blindspotStore.getBlindspotOverview(50);
    return {
      ok: true,
      version: 'echo/3.1',
      hygiene: {
        quarantinedCount: hygieneSummary.quarantinedCount,
        byKind: hygieneSummary.byKind,
        lastScan: lastHygieneScan,
      },
      conditions: {
        count: conditionItems.length,
        recentExcludedCount: recentNegativeConditionExcluded,
        items: conditionItems,
      },
      blindspots: {
        openCount: blindspotOverview.openCount,
        resolvedCount: blindspotOverview.resolvedCount,
        items: blindspotOverview.items,
      },
    };
  }

  function close() {
    decision?.close();
    pulseReview.close();
    clearModelIdleTimer();
    stopWeeklyScheduler();
    for (const { engine } of reflexEngines.values()) {
      try { engine.dispose(); } catch {}
    }
    reflexEngines.clear();
    if (cachedOnnxReranker) {
      const prev = cachedOnnxReranker;
      cachedOnnxReranker = null;
      cachedOnnxTier = null;
      cachedOnnxLastUsedAt = 0;
      disposeModelSafely(prev);
    }
    for (const entry of cachedEmbedderByTier.values()) {
      entry.evicted = true;
      if (entry.instance) {
        const inst = entry.instance;
        entry.instance = null;
        disposeModelSafely(inst);
      }
    }
    cachedEmbedderByTier.clear();
    clearRecallCache();
    closeCachedReadonlyStore();
    closeRecallReader();
  }

  async function getActiveEmbedder(db, { vectorDb = null } = {}) {
    const out = await resolveActiveEmbedder(db, options.embedder || null, vectorDb);
    return out ? out.embedder : null;
  }

  // ── ECHO v4 GeneVault 观测/签认/回滚与 Isotropy 几何状态查询 ────────────────
  function formatPublicSnapshot(snap) {
    if (!snap) return null;
    return {
      schemaVersion: snap.schemaVersion ?? GENE_VAULT_SCHEMA_VERSION,
      versionId: snap.versionId,
      activationEpoch: snap.activationEpoch ?? 1,
      geometryFrameId: snap.geometryFrameId,
      frameContentHash: snap.frameContentHash,
      corpusCompatEpoch: snap.corpusCompatEpoch,
      indexEpoch: snap.indexEpoch ?? 1,
      graphPolicyVersion: snap.graphPolicyVersion ?? DEFAULT_GRAPH_POLICY_VERSION,
      fitnessPolicyVersion: snap.fitnessPolicyVersion ?? DEFAULT_FITNESS_POLICY_VERSION,
      genomeSha256: snap.genomeSha256,
      contentSha256: snap.contentSha256 || snap.sha256,
      genomeParams: snap.genomeParams,
      createdAt: snap.createdAt || null,
    };
  }

  function getVaultStatus() {
    const ro = effectiveReadonly();
    if (!geneVault) {
      const memSnap = acquireRecallSnapshot('status-probe');
      const pub = formatPublicSnapshot(memSnap);
      memSnap.release();
      return {
        ok: true,
        available: false,
        mode: 'fallback_memory',
        snapshot: pub,
        audit: {
          ok: true,
          transitionChainValid: true,
          totalVersions: 1,
          verifiedCompatibleCount: 1,
          minRetentionTarget: MIN_VERIFIED_COMPATIBLE_VERSIONS,
          hasAtLeastTwoVerified: false,
        },
        compatibleFallbacks: [],
        permissions: { readonly: ro, canApprove: false, canRollback: false },
      };
    }
    const snap = geneVault.getActiveSnapshot();
    const audit = geneVault.auditVault();
    const fallbacks = geneVault.listVerifiedCompatibleVersions()
      .filter((v) => v.versionId !== snap.versionId)
      .slice(0, 5)
      .map((v) => ({
        versionId: v.versionId,
        status: v.status,
        corpusCompatEpoch: v.corpusCompatEpoch,
        geometryFrameId: v.geometryFrameId,
        contentSha256: v.contentSha256 || v.sha256,
        createdAt: v.createdAt,
        integrityOk: v.integrityOk,
        compatible: v.compatible,
      }));
    return {
      ok: true,
      available: true,
      mode: 'gene_vault',
      snapshot: formatPublicSnapshot(snap),
      audit: {
        ok: audit.ok,
        pointerOk: audit.pointerOk,
        activeVersionId: audit.activeVersionId,
        activationEpoch: audit.activationEpoch,
        transitionCount: audit.transitionCount,
        transitionChainValid: audit.transitionChainValid,
        totalVersions: audit.totalVersions,
        verifiedCompatibleCount: audit.verifiedCompatibleCount,
        minRetentionTarget: MIN_VERIFIED_COMPATIBLE_VERSIONS,
        meetsMinRetention: audit.meetsMinRetention,
        hasAtLeastTwoVerified: audit.hasAtLeastTwoVerified,
        activeReaders: audit.activeReaders,
      },
      compatibleFallbacks: fallbacks,
      permissions: {
        readonly: ro,
        canApprove: !ro,
        canRollback: !ro && fallbacks.length > 0,
      },
    };
  }

  function getVaultHistory({ limit = 20, offset = 0 } = {}) {
    const cap = Math.max(1, Math.min(100, Math.trunc(Number(limit) || 20)));
    const skip = Math.max(0, Math.trunc(Number(offset) || 0));
    if (!geneVault) {
      return {
        ok: true,
        available: false,
        totalVersions: 0,
        totalTransitions: 0,
        versions: [],
        transitions: [],
      };
    }
    const allVersions = geneVault.listVersions({ includeCorrupted: false })
      .slice()
      .reverse()
      .map((v) => ({
        versionId: v.versionId,
        parentId: v.parentId,
        status: v.status,
        wasLegitimatelyPromoted: Boolean(v.wasLegitimatelyPromoted),
        corpusCompatEpoch: v.corpusCompatEpoch,
        indexEpoch: v.indexEpoch ?? 1,
        geometryFrameId: v.geometryFrameId,
        frameContentHash: v.frameContentHash,
        modelKey: sanitizePublicToken(v.modelKey, 80),
        contentSha256: v.contentSha256 || v.sha256,
        releaseTicketId: sanitizePublicToken(v.releaseTicketId, 80),
        approver: sanitizePublicToken(v.approvalRecord?.approver, 64),
        integrityOk: v.integrityOk,
        compatible: v.compatible,
        createdAt: v.createdAt,
      }));
    const allTransitions = geneVault.getTransitions().slice().reverse().map((ev) => ({
      eventSeq: ev.eventSeq,
      timestamp: ev.timestamp,
      eventType: ev.eventType,
      txId: sanitizePublicToken(ev.txId, 64),
      txPhase: ev.txPhase ?? null,
      activationEpoch: ev.activationEpoch ?? null,
      versionId: ev.versionId ?? null,
      fromStatus: ev.fromStatus ?? null,
      toStatus: ev.toStatus ?? null,
      previousActiveVersionId: ev.previousActiveVersionId ?? null,
      nextActiveVersionId: ev.nextActiveVersionId ?? null,
      revokeVersionId: ev.revokeVersionId ?? null,
      releaseTicketId: sanitizePublicToken(ev.releaseTicketId, 80),
      actor: sanitizePublicToken(ev.actor, 64),
      reason: sanitizePublicToken(ev.reason, 96),
      entryHash: ev.entryHash,
    }));
    return {
      ok: true,
      available: true,
      limit: cap,
      offset: skip,
      totalVersions: allVersions.length,
      totalTransitions: allTransitions.length,
      versions: allVersions.slice(skip, skip + cap),
      transitions: allTransitions.slice(skip, skip + cap),
    };
  }

  function getVaultProposals({ limit = 20 } = {}) {
    const cap = Math.max(1, Math.min(100, Math.trunc(Number(limit) || 20)));
    if (!geneVault) {
      return { ok: true, available: false, activeVersionId: null, proposals: [] };
    }
    const activeSnap = geneVault.getActiveSnapshot();
    const proposals = geneVault.listVersions({ includeCorrupted: false })
      .filter((v) => v.status === 'candidate' || v.status === 'shadow' || v.status === 'failed' || v.status === 'revoked')
      .slice()
      .reverse()
      .slice(0, cap)
      .map((v) => ({
        versionId: v.versionId,
        parentId: v.parentId,
        status: v.status,
        corpusCompatEpoch: v.corpusCompatEpoch,
        geometryFrameId: v.geometryFrameId,
        frameContentHash: v.frameContentHash,
        contentSha256: v.contentSha256 || v.sha256,
        compatible: v.compatible,
        integrityOk: v.integrityOk,
        seed: v.seed ?? null,
        judgeFingerprint: sanitizePublicToken(v.judgeFingerprint, 80),
        splitFingerprints: sanitizeSplitFingerprints(v.splitFingerprints),
        approver: sanitizePublicToken(v.approvalRecord?.approver, 64),
        createdAt: v.createdAt,
        diffsVsActive: diffGenomes(activeSnap.genomeParams, v.genomeParams),
      }));
    return {
      ok: true,
      available: true,
      activeVersionId: activeSnap.versionId,
      activationEpoch: activeSnap.activationEpoch,
      total: proposals.length,
      proposals,
    };
  }

  function approveVaultVersion({
    versionId,
    releaseTicket,
    approvalRecord,
    expectedActiveEpoch,
    actor = null,
    reason = 'local_subject_approved_promotion',
    verifyTicketFn = null,
    ticketSecret = null,
  } = {}) {
    if (effectiveReadonly()) return { ok: false, code: 'SOUL_READONLY', reason: 'SOUL_READONLY' };
    if (!geneVault) return { ok: false, code: 'VAULT_UNAVAILABLE', reason: 'VAULT_UNAVAILABLE' };
    const safeReason = sanitizePublicToken(reason, 96) || 'local_subject_approved_promotion';
    const out = geneVault.promote({
      versionId,
      releaseTicket,
      approvalRecord,
      expectedActiveEpoch,
      actor: sanitizePublicToken(actor, 64),
      reason: safeReason,
      verifyTicketFn,
      ticketSecret,
    });
    if (out.ok && out.snapshot) {
      activeGenomeState = {
        ...activeGenomeState,
        genome: out.snapshot.genomeParams,
        source: 'vault',
        versionId: out.snapshot.versionId,
        activationEpoch: out.snapshot.activationEpoch,
      };
      setDefaultEchoGenome(out.snapshot.genomeParams);
      return {
        ok: true,
        txId: out.txId,
        activationEpoch: out.activationEpoch,
        activeVersionId: out.activeVersionId,
        previousActiveVersionId: out.previousActiveVersionId,
        releaseTicketId: sanitizePublicToken(out.releaseTicketId, 80),
        snapshot: formatPublicSnapshot(out.snapshot),
      };
    }
    return {
      ok: false,
      reason: out.reason,
      ...(out.expectedActiveEpoch !== undefined ? { expectedActiveEpoch: out.expectedActiveEpoch } : {}),
      ...(out.actualActiveEpoch !== undefined ? { actualActiveEpoch: out.actualActiveEpoch } : {}),
      ...(out.detail && typeof out.detail === 'string' ? { detail: sanitizePublicToken(out.detail, 96) } : {}),
    };
  }

  function rollbackVaultVersion({
    targetVersionId = null,
    expectedActiveEpoch,
    revokeCurrent = true,
    actor = 'operator',
    reason = 'local_authorized_rollback',
  } = {}) {
    if (effectiveReadonly()) return { ok: false, code: 'SOUL_READONLY', reason: 'SOUL_READONLY' };
    if (!geneVault) return { ok: false, code: 'VAULT_UNAVAILABLE', reason: 'VAULT_UNAVAILABLE' };
    const safeReason = sanitizePublicToken(reason, 96) || 'local_authorized_rollback';
    const out = geneVault.rollback({
      targetVersionId,
      expectedActiveEpoch,
      revokeCurrent,
      actor: sanitizePublicToken(actor, 64) || 'operator',
      reason: safeReason,
    });
    if (out.ok && out.snapshot) {
      activeGenomeState = {
        ...activeGenomeState,
        genome: out.snapshot.genomeParams,
        source: 'vault',
        versionId: out.snapshot.versionId,
        activationEpoch: out.snapshot.activationEpoch,
      };
      setDefaultEchoGenome(out.snapshot.genomeParams);
      return {
        ok: true,
        txId: out.txId,
        activationEpoch: out.activationEpoch,
        rolledBackFrom: out.rolledBackFrom,
        revokedVersionId: out.revokedVersionId,
        activeVersionId: out.activeVersionId,
        durationMs: out.durationMs,
        snapshot: formatPublicSnapshot(out.snapshot),
      };
    }
    return {
      ok: false,
      reason: out.reason,
      ...(out.targetVersionId ? { targetVersionId: out.targetVersionId } : {}),
      ...(out.targetStatus ? { targetStatus: out.targetStatus } : {}),
      ...(out.expectedActiveEpoch !== undefined ? { expectedActiveEpoch: out.expectedActiveEpoch } : {}),
      ...(out.actualActiveEpoch !== undefined ? { actualActiveEpoch: out.actualActiveEpoch } : {}),
    };
  }

  function getIsotropyStatus({ source = null, modelKey = null, dim = null } = {}) {
    const inspectDb = (db) => {
      if (!db) return [];
      const tbl = db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name='echo_isotropy_frames'").get();
      if (!tbl) return [];
      const clauses = [];
      const params = [];
      if (source) { clauses.push('source = ?'); params.push(String(source)); }
      if (modelKey) { clauses.push('model_key = ?'); params.push(String(modelKey)); }
      if (Number.isInteger(Number(dim)) && Number(dim) > 0) { clauses.push('dim = ?'); params.push(Number(dim)); }
      const where = clauses.length ? `WHERE ${clauses.join(' AND ')}` : '';
      const rows = db.prepare(`
        SELECT frame_id, model_key, source, dim, whiten_k, whiten_eps,
               noise_mean, noise_std, sample_count, corpus_count,
               corpus_fingerprint, is_active, created_at
        FROM echo_isotropy_frames
        ${where}
        ORDER BY is_active DESC, created_at DESC
        LIMIT 32
      `).all(...params);
      return rows.map((r) => {
        const frameMeta = {
          frameId: r.frame_id,
          modelKey: r.model_key,
          source: r.source,
          dim: Number(r.dim),
          whitenK: Number(r.whiten_k),
          whitenEps: Number(r.whiten_eps),
          noiseMean: Number(r.noise_mean),
          noiseStd: Number(r.noise_std),
          sampleCount: Number(r.sample_count),
          corpusCount: Number(r.corpus_count),
          corpusFingerprint: r.corpus_fingerprint,
          isActive: Boolean(r.is_active),
          createdAt: r.created_at,
        };
        let currentCorpusCount = frameMeta.corpusCount;
        try {
          const vecTbl = db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name='echo_source_vectors'").get();
          if (vecTbl) {
            const cnt = db.prepare('SELECT COUNT(*) AS c FROM echo_source_vectors WHERE source_id = ? AND model_key = ?')
              .get(frameMeta.source, frameMeta.modelKey);
            if (cnt && Number.isFinite(Number(cnt.c)) && Number(cnt.c) > 0) {
              currentCorpusCount = Number(cnt.c);
            }
          }
        } catch { /* ignore */ }
        const rebuildNeeded = needsFrameRebuild(frameMeta, currentCorpusCount, null);
        const state = !frameMeta.isActive
          ? 'raw'
          : (rebuildNeeded ? 'rebuild_pending' : 'softwhite');
        return {
          ...frameMeta,
          currentCorpusCount,
          rebuildNeeded,
          state,
          computed: true,
          projectable: frameMeta.whitenK > 0 && frameMeta.noiseStd >= 1e-4,
          approvedForDeploy: frameMeta.isActive,
        };
      });
    };

    let frames = [];
    try {
      const fromMeta = withReadonlyDb((db) => {
        const list = inspectDb(db);
        if (list.length > 0) return list;
        const splitPath = resolveVectorsDbForMetaDb(db);
        if (splitPath && fs.existsSync(splitPath)) {
          let vdb = null;
          try {
            vdb = openRecallReader(splitPath);
            return inspectDb(vdb);
          } finally {
            try { vdb?.close(); } catch {}
          }
        }
        return [];
      });
      if (Array.isArray(fromMeta)) frames = fromMeta;
    } catch { /* 返回 unavailable */ }

    const activeFrame = frames.find((f) => f.isActive) || null;
    const overallState = activeFrame ? activeFrame.state : (frames.length > 0 ? 'raw' : 'unavailable');
    return {
      ok: true,
      state: overallState,
      activeFrame,
      frameCount: frames.length,
      frames,
    };
  }

  // Fast health path: constant space, no fitness scan, SQL, raw query or pointers.
  function getStatus(){
    const row=recentTraces[0];
    return {version:'echo-kernel/3.0',queryCount:counters.totalRecalls,
      recentTracesCount:recentTraces.length,counters:{...counters},
      latestTrace:row?{
        returnedCount:row.returnedCount??null,
        elapsedMs:Number.isFinite(row.ms)?row.ms:null,
        verdict:row.verdict??null, stage:row.stage??null,
      }:null};
  }

  return {
    getStatus,
    ...(decision ? { reviewDecision: decision.reviewDecision } : {}),
    getDecisionGateStats: () => decisionGate.stats(),
    decisionGateMode: decisionGate.mode,
    erb1Enabled: decisionGate.erb1Enabled,
    createContextScope,
    recall,
    clearRecallCache,
    observeOutcome,
    recordPageOut,
    commitPageIns,
    getThrashDiagnostics,
    getOutcomeDiagnostics: () => structuredClone(outcomeDiagnostics),
    applyFitnessAction,
    evolveNow,
    rollbackEvolution,
    setAutoWeeklyPolicy,
    checkAndRunDueAutoEvolution,
    getFitnessSnapshot,
    getDarwinSnapshot,
    getObservabilitySnapshot,
    pulseReview,
    turnRecheck,
    getRecentTraces,
    recordLastTurnReceipt: recordLastTurnEchoReceipt,
    getLastTurnReceipt: getLastTurnEchoReceipt,
    getV31Overview,
    getGeneVault: () => geneVault,
    acquireRecallSnapshot,
    getVaultStatus,
    getVaultHistory,
    getVaultProposals,
    approveVaultVersion,
    rollbackVaultVersion,
    getIsotropyStatus,
    scanHygiene,
    purifyHygiene,
    restoreHygiene,
    listConditions,
    setCondition,
    listBlindspots,
    resolveBlindspot,
    getActiveEmbedder,
    warmupEmbedder,
    fitnessStore,
    blindspotStore,
    embedderManager,
    close,
  };
}

export default {
  createEchoMemoryKernel,
  formatReflexTailSection,
  selectNaturalAside,
  evaluateAsideSurfaceValue,
  recordLastTurnEchoReceipt,
  getLastTurnEchoReceipt,
  clearLastTurnEchoReceipt,
  ECHO_ASIDE_MARKER,
  isEchoAsideText,
  isMemoryCitedInReply,
  isSelfEchoMemory,
  stripPromptWrappers,
  classifyEchoText,
};
