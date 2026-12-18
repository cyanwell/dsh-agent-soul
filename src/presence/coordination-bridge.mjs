// src/presence/coordination-bridge.mjs —— AgentSoul v4 Wave 8 六层深度协同桥接（硬安全与真实 Outbox 对接版）
// ============================================================================
// 核心保障：
//   1. P1-07 Layer 2 <-> Layer 3 陪伴评估：
//      身份域省略默认 social_isolated（fail-closed）；策略、安静时段、预算上限与时钟一律由服务端配置与系统时钟派生；
//      打扰预算按 (channelId, targetId) 持久化落盘，重启不清零；
//   2. P1-06 Layer 3 <-> Layer 4/5 Waker + Wave 7 双闸审批：
//      未知域/社会隔离域硬拒；缺失 Waker 核验器或 Wave 7 验签器立即 fail-closed 拒绝（绝不采信自报布尔值）；
//      派发前同步原子占位（dispatching）防并发重入，仅在明确回执 { ok: true, receiptId } 时置 dispatched；
//   3. P1-12 & P0-04 Layer 3 <-> 真实 Core Outbox 适配器：
//      按 src/adapters/outbox.mjs 真实签名 send(chatId, segments, opts) 与 act(action, params, opts) 调用；
//      发送前先持久化稳定 commandId，维护动作/消息 unconfirmed 墓碑防重复联网；
//      严禁凭未知 ok:true 谎报 sent，严禁无外部回执证据篡改终态，严禁在公开记录透出自由文本预览或底层路径。

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  PRIVATE_FILE_MODE,
  atomicWriteJson,
  presenceDirOf,
} from './config.mjs';

export const MAX_OUTBOUND_IMAGE_BASE64_BYTES = 4 * 1024 * 1024;

function resolveLocalImageFilePath(rawFile) {
  const s = String(rawFile || '').trim();
  if (!s) return '';
  if (/^(?:base64:\/\/|data:|https?:\/\/)/i.test(s)) return '';
  if (/^file:\/\//i.test(s)) {
    try {
      return fileURLToPath(s);
    } catch {
      return s.replace(/^file:\/\/\/?/i, '');
    }
  }
  if (/^[A-Za-z]:[\\/]/.test(s) || s.startsWith('/')) return s;
  return '';
}

/**
 * 将 OneBot 消息段中的本机图片路径（file:// 或绝对路径）安全编码为 base64:// 并施加体积护栏：
 * - 若图片体积超过 maxBytes（默认 4MB），优先调用可选 compressImage 回调压小；
 * - 仍超限时返回明确错误 IMAGE_PAYLOAD_TOO_LARGE（绝不静默丢弃图片）；
 * - 纯文本 / http(s) / 已有 base64:// 段原样透传。
 */
export async function prepareOutboundImageSegments(segments, {
  maxBytes = MAX_OUTBOUND_IMAGE_BASE64_BYTES,
  compressImage = null,
} = {}) {
  if (!Array.isArray(segments) || segments.length === 0) {
    return { ok: true, convertedCount: 0, segments: [] };
  }
  const limit = Math.max(1024, Number(maxBytes) || MAX_OUTBOUND_IMAGE_BASE64_BYTES);
  const out = [];
  let convertedCount = 0;

  for (const seg of segments) {
    if (!seg || typeof seg !== 'object' || seg.type !== 'image' || !seg.data || typeof seg.data !== 'object') {
      out.push(seg);
      continue;
    }
    const localPath = resolveLocalImageFilePath(seg.data.file);
    if (!localPath) {
      out.push(seg);
      continue;
    }
    let st;
    try {
      st = fs.lstatSync(localPath);
      if (!st.isFile() || st.isSymbolicLink()) {
        return { ok: false, code: 'IMAGE_FILE_INVALID', error: '本地图片不是有效普通文件', convertedCount };
      }
    } catch {
      return { ok: false, code: 'IMAGE_FILE_MISSING', error: '本地图片文件不存在或不可读', convertedCount };
    }
    let buf;
    try {
      buf = fs.readFileSync(localPath);
    } catch {
      return { ok: false, code: 'IMAGE_READ_FAILED', error: '读取本地图片字节失败', convertedCount };
    }
    if (buf.length === 0) {
      return { ok: false, code: 'IMAGE_FILE_EMPTY', error: '本地图片文件为空', convertedCount };
    }
    if (buf.length > limit) {
      if (typeof compressImage === 'function') {
        try {
          const compressed = await compressImage(buf, { maxBytes: limit, filePath: localPath });
          if (Buffer.isBuffer(compressed) && compressed.length > 0) {
            buf = compressed;
          }
        } catch {
          return { ok: false, code: 'IMAGE_COMPRESS_FAILED', error: '图片超限且压缩失败', convertedCount };
        }
      }
      if (buf.length > limit) {
        return {
          ok: false,
          code: 'IMAGE_PAYLOAD_TOO_LARGE',
          error: `图片体积 (${buf.length}B) 超过 base64 安全上限 (${limit}B)`,
          convertedCount,
        };
      }
    }
    convertedCount += 1;
    out.push({
      ...seg,
      data: {
        ...seg.data,
        file: `base64://${buf.toString('base64')}`,
      },
    });
  }

  return { ok: true, convertedCount, segments: out };
}

export const RECOMMENDED_HOSTS = Object.freeze(['codex', 'antigravity', 'native']);
const HOST_SET = new Set(RECOMMENDED_HOSTS);

export const OUTBOX_RECORD_STATES = Object.freeze([
  'queued',
  'sent',
  'unconfirmed',
  'failed',
]);

const EXECUTABLE_DOMAINS = new Set(['owner_private', 'internal_federation']);
const VALID_CHAT_ID_RE = /^(?:group|private):[a-zA-Z0-9._-]{1,64}$/;
const HOUR_MS = 60 * 60 * 1000;
const MAX_OUTBOX_HISTORY = 500;
const MAX_PROPOSALS_HISTORY = 200;

function sanitizeCodeTag(raw, fallback = '') {
  const s = String(raw == null ? '' : raw).trim().slice(0, 64);
  return /^[a-zA-Z0-9._:-]+$/.test(s) ? s : fallback;
}

function getHourInTimezone(nowMs, timezone = 'UTC') {
  try {
    const fmt = new Intl.DateTimeFormat('en-US', {
      hour: 'numeric',
      hour12: false,
      timeZone: timezone || 'UTC',
    });
    const h = Number(fmt.format(new Date(nowMs)));
    if (Number.isInteger(h)) return h % 24;
  } catch { /* fallback UTC */ }
  return new Date(nowMs).getUTCHours();
}

export function isWithinQuietHours(hour, quietHours = { start: 23, end: 8 }) {
  const start = Number(quietHours && quietHours.start);
  const end = Number(quietHours && quietHours.end);
  if (!Number.isInteger(start) || !Number.isInteger(end)) return false;
  if (start === end) return false;
  if (start < end) return hour >= start && hour < end;
  return hour >= start || hour < end;
}

export function recommendTargetHost({
  summary = '',
  requestedAction = '',
  preferredHost = null,
  availableHosts = RECOMMENDED_HOSTS,
  hostCapabilities = {},
} = {}) {
  const available = Array.isArray(availableHosts)
    ? availableHosts.map((h) => String(h || '').trim().toLowerCase()).filter((h) => HOST_SET.has(h))
    : [...RECOMMENDED_HOSTS];
  const pool = available.length > 0 ? available : [...RECOMMENDED_HOSTS];

  const pref = preferredHost ? String(preferredHost).trim().toLowerCase() : '';
  if (pref && pool.includes(pref)) {
    return { host: pref, rationale: '匹配优先宿主配置' };
  }

  const text = `${summary} ${requestedAction}`.toLowerCase();
  const wantsCoding = /(?:code|patch|commit|repo|refactor|test|ci|bug|pr|git|代码|修复|重构|测试)/i.test(text);
  const wantsLocalUi = /(?:desktop|live2d|window|local|theme|presence|桌面|主题|本地|原生)/i.test(text);

  if (wantsCoding) {
    if (pool.includes('codex')) return { host: 'codex', rationale: '涉及代码与仓库任务，推荐 codex 宿主' };
    if (pool.includes('antigravity')) return { host: 'antigravity', rationale: '涉及工程协作，推荐 antigravity 宿主' };
  }
  if (wantsLocalUi && pool.includes('native')) {
    return { host: 'native', rationale: '涉及原生桌面交互，推荐 native 宿主' };
  }

  for (const h of ['antigravity', 'codex', 'native']) {
    const caps = hostCapabilities && hostCapabilities[h];
    if (pool.includes(h) && caps && caps.available !== false) {
      return { host: h, rationale: `宿主 ${h} 在线且可用` };
    }
  }
  return { host: pool[0], rationale: `选择首个候选宿主 ${pool[0]}` };
}

export function assertOutboxGateway(gateway) {
  if (!gateway || typeof gateway !== 'object') return false;
  return (
    typeof gateway.send === 'function'
    || typeof gateway.act === 'function'
    || typeof gateway.poke === 'function'
  );
}

function normalizeOutboxChatId(chatId, targetId, targetType) {
  const direct = String(chatId || '').trim();
  if (VALID_CHAT_ID_RE.test(direct)) return direct;
  const tid = String(targetId || '').trim();
  if (VALID_CHAT_ID_RE.test(tid)) return tid;
  const tt = String(targetType || '').trim().toLowerCase();
  if ((tt === 'group' || tt === 'private') && /^[a-zA-Z0-9._-]{1,64}$/.test(tid)) {
    return `${tt}:${tid}`;
  }
  return '';
}

function normalizeOutboxSegments(segments, content) {
  if (Array.isArray(segments) && segments.length > 0) {
    return segments;
  }
  const text = String(content == null ? '' : content);
  if (!text) return [];
  return [{ type: 'text', data: { text } }];
}

export function createPresenceCoordinationBridge({
  dataDir = null,
  coreOutbox = null,
  getCoreOutbox = null,
  waker = null,
  federation = null,
  cognitive = null,
  now = () => Date.now(),
  persist = true,
  imageDelivery = null,
} = {}) {
  const useDisk = Boolean(persist && dataDir);
  const budgetBuckets = new Map(); // `${channelId}:${targetId}` -> number[] (emit timestamps)
  const proposals = new Map(); // proposalId -> proposal record
  const consumedApprovalIds = new Set();
  const outboxRecords = [];
  const outboxById = new Map();
  const unconfirmedByKey = new Map(); // idempotencyKey -> recordId（防未确认重复联网）

  function resolveActiveOutbox() {
    if (typeof getCoreOutbox === 'function') {
      try {
        const dynamic = getCoreOutbox();
        if (dynamic) return dynamic;
      } catch { /* fallback */ }
    }
    return coreOutbox;
  }

  function bridgeFilePath(name) {
    if (!useDisk) return null;
    return path.join(presenceDirOf(dataDir), name);
  }

  function persistBridgeState() {
    const p = bridgeFilePath('bridge-state.json');
    if (!p) return;
    atomicWriteJson(p, {
      schema: 'agentsoul.presence.bridge/v1',
      updatedAt: new Date(now()).toISOString(),
      proposals: Array.from(proposals.values()).slice(-MAX_PROPOSALS_HISTORY),
      outboxRecords: outboxRecords.slice(-MAX_OUTBOX_HISTORY),
      consumedApprovalIds: Array.from(consumedApprovalIds).slice(-500),
      unconfirmedByKey: Object.fromEntries(unconfirmedByKey.entries()),
    }, { mode: PRIVATE_FILE_MODE, durable: false });
  }

  function persistBudgetState() {
    const p = bridgeFilePath('companion-budget.json');
    if (!p) return;
    const buckets = {};
    for (const [k, arr] of budgetBuckets.entries()) {
      if (Array.isArray(arr) && arr.length > 0) buckets[k] = arr;
    }
    atomicWriteJson(p, {
      schema: 'agentsoul.presence.companion-budget/v1',
      updatedAt: new Date(now()).toISOString(),
      buckets,
    }, { mode: PRIVATE_FILE_MODE });
  }

  function loadPersistedState() {
    const bp = bridgeFilePath('bridge-state.json');
    if (bp && fs.existsSync(bp)) {
      try {
        const raw = JSON.parse(fs.readFileSync(bp, 'utf8').replace(/^\uFEFF/, ''));
        if (Array.isArray(raw.proposals)) {
          for (const item of raw.proposals) {
            if (item && item.proposalId) proposals.set(item.proposalId, item);
          }
        }
        if (Array.isArray(raw.outboxRecords)) {
          for (const rec of raw.outboxRecords) {
            if (rec && rec.recordId) {
              outboxRecords.push(rec);
              outboxById.set(rec.recordId, rec);
            }
          }
        }
        if (Array.isArray(raw.consumedApprovalIds)) {
          for (const aid of raw.consumedApprovalIds) consumedApprovalIds.add(String(aid));
        }
        if (raw.unconfirmedByKey && typeof raw.unconfirmedByKey === 'object') {
          for (const [k, v] of Object.entries(raw.unconfirmedByKey)) {
            unconfirmedByKey.set(String(k), String(v));
          }
        }
      } catch { /* ignore unreadable optional state */ }
    }

    const compPath = bridgeFilePath('companion-budget.json');
    if (compPath && fs.existsSync(compPath)) {
      try {
        const raw = JSON.parse(fs.readFileSync(compPath, 'utf8').replace(/^\uFEFF/, ''));
        if (raw && raw.buckets && typeof raw.buckets === 'object') {
          for (const [k, arr] of Object.entries(raw.buckets)) {
            if (Array.isArray(arr)) {
              budgetBuckets.set(k, arr.map(Number).filter(Number.isFinite));
            }
          }
        }
      } catch { /* ignore unreadable budget file */ }
    }
  }

  // ═════════════════════════════════════════════════════════════════════════
  // 联动 1：Layer 2 <-> Layer 3 陪伴评估（P1-07：服务端策略派生 + 按目标持久化预算）
  // ═════════════════════════════════════════════════════════════════════════
  function evaluateCompanionIntent({
    channelId = 'default',
    targetId = '',
    mood = {},
    intentHints = [],
    recentInteractionMs = Infinity,
    // 以下策略参数仅接受服务端显式传入的 serverPolicy；省略安全域默认 social_isolated！
    serverPolicy = null,
    serverSafetyDomain = null,
    serverCognitiveState = null,
    consumeBudget = true,
  } = {}) {
    // 始终使用服务端系统时钟 now()，绝不采信请求体伪造的 nowMs
    const nowMs = now();
    const cleanChannel = sanitizeCodeTag(channelId, 'default');
    const cleanTarget = sanitizeCodeTag(targetId, 'anonymous');
    const bucketKey = `${cleanChannel}:${cleanTarget}`;

    // 省略身份域一律 fail-closed 为 social_isolated
    const effectiveDomain = serverSafetyDomain === 'owner_private' ? 'owner_private' : 'social_isolated';

    const policy = (serverPolicy && typeof serverPolicy === 'object') ? serverPolicy : {};
    const enabled = policy.enabled === true;
    const timezone = typeof policy.timezone === 'string' && policy.timezone.trim() ? policy.timezone.trim() : 'UTC';
    const quietHours = (policy.quietHours && typeof policy.quietHours === 'object')
      ? policy.quietHours
      : { start: 23, end: 8 };
    const limitPerHour = Number.isFinite(Number(policy.disturbBudgetPerHour))
      ? Math.max(0, Math.min(30, Math.floor(Number(policy.disturbBudgetPerHour))))
      : 2;
    const minIntervalMs = Number.isFinite(Number(policy.minIntervalMs))
      ? Math.max(60_000, Math.floor(Number(policy.minIntervalMs)))
      : 30 * 60 * 1000;

    // 认知态由服务端 cognitiveHub 派生，绝不采信客户端伪造
    let resolvedCognitiveState = serverCognitiveState || 'idle';
    if (!serverCognitiveState && cognitive && typeof cognitive.getState === 'function') {
      try {
        const snap = cognitive.getState();
        resolvedCognitiveState = (snap && snap.state) || 'idle';
      } catch {
        resolvedCognitiveState = 'idle';
      }
    }
    resolvedCognitiveState = String(resolvedCognitiveState || 'idle').trim().toLowerCase();

    const arr = (budgetBuckets.get(bucketKey) || []).filter((ts) => (nowMs - ts) < HOUR_MS);
    budgetBuckets.set(bucketKey, arr);

    const moodVal = Number.isFinite(Number(mood && mood.value)) ? Math.max(0, Math.min(1, Number(mood.value))) : 0.6;
    const hintsCount = Array.isArray(intentHints) ? Math.min(10, intentHints.filter((h) => typeof h === 'string' && h.trim()).length) : 0;
    const localHour = getHourInTimezone(nowMs, timezone);
    const quietHourActive = isWithinQuietHours(localHour, quietHours);
    const usedInWindow = arr.length;
    const remaining = Math.max(0, limitPerHour - usedInWindow);

    const candidate = {
      candidateId: `cmp_${crypto.randomBytes(6).toString('hex')}`,
      channelId: cleanChannel,
      cognitiveState: resolvedCognitiveState,
      moodValue: moodVal,
      intentHintCount: hintsCount,
      generatedAt: new Date(nowMs).toISOString(),
    };

    let score = 0.45 + moodVal * 0.25 + Math.min(0.25, hintsCount * 0.12);
    const reasons = [];
    if (resolvedCognitiveState === 'focused') {
      score -= 0.4;
      reasons.push('COGNITIVE_FOCUSED_PENALTY');
    } else if (resolvedCognitiveState === 'recall_ready' || resolvedCognitiveState === 'idle') {
      score += 0.12;
      reasons.push(`COGNITIVE_${resolvedCognitiveState.toUpperCase()}_BOOST`);
    }
    score = Math.max(0, Math.min(1, Number(score.toFixed(4))));

    const budget = {
      scope: bucketKey,
      usedInWindow,
      limitPerHour,
      remaining,
      windowMs: HOUR_MS,
    };

    if (!enabled) {
      return { ok: true, decision: 'suppress', shouldEmit: false, code: 'COMPANION_DISABLED', score, quietHourActive, localHour, reasons: [...reasons, 'COMPANION_DISABLED'], budget, candidate };
    }
    if (effectiveDomain !== 'owner_private') {
      return { ok: true, decision: 'suppress', shouldEmit: false, code: 'SOCIAL_ISOLATED_PROACTIVE_BLOCKED', score, quietHourActive, localHour, reasons: [...reasons, 'SOCIAL_ISOLATED_PROACTIVE_BLOCKED'], budget, candidate };
    }
    if (quietHourActive) {
      return { ok: true, decision: 'defer', shouldEmit: false, code: 'QUIET_HOURS_ACTIVE', score, quietHourActive, localHour, reasons: [...reasons, 'QUIET_HOURS_ACTIVE'], budget, candidate };
    }
    if (remaining <= 0) {
      return { ok: true, decision: 'suppress', shouldEmit: false, code: 'DISTURB_BUDGET_EXHAUSTED', score, quietHourActive, localHour, reasons: [...reasons, 'DISTURB_BUDGET_EXHAUSTED'], budget, candidate };
    }
    if (Number.isFinite(Number(recentInteractionMs)) && Number(recentInteractionMs) < minIntervalMs) {
      return { ok: true, decision: 'defer', shouldEmit: false, code: 'MIN_INTERVAL_NOT_ELAPSED', score, quietHourActive, localHour, reasons: [...reasons, 'MIN_INTERVAL_NOT_ELAPSED'], budget, candidate };
    }
    if (score < 0.55) {
      return { ok: true, decision: 'defer', shouldEmit: false, code: 'SCORE_BELOW_THRESHOLD', score, quietHourActive, localHour, reasons: [...reasons, 'SCORE_BELOW_THRESHOLD'], budget, candidate };
    }

    if (consumeBudget) {
      arr.push(nowMs);
      budgetBuckets.set(bucketKey, arr);
      try { persistBudgetState(); } catch { /* surface error on strict storage if needed */ }
    }

    return {
      ok: true,
      decision: 'emit',
      shouldEmit: true,
      code: 'COMPANION_EMIT_APPROVED',
      score,
      quietHourActive,
      localHour,
      reasons: [...reasons, 'BUDGET_AND_POLICY_PASSED'],
      budget: {
        scope: bucketKey,
        usedInWindow: arr.length,
        limitPerHour,
        remaining: Math.max(0, limitPerHour - arr.length),
        windowMs: HOUR_MS,
      },
      candidate,
    };
  }

  // ═════════════════════════════════════════════════════════════════════════
  // 联动 2：Layer 3 <-> Layer 4/5 Waker + Wave 7 双闸审批（P1-06）
  // ═════════════════════════════════════════════════════════════════════════
  function proposeUrgentWake(input = {}) {
    const normalizedInput = (
      input
      && typeof input === 'object'
      && !input.envelope
      && (input.schema === 'agentsoul.presence.envelope/v1' || (input.eventId && input.channelKind))
    )
      ? { envelope: input }
      : (input && typeof input === 'object' ? input : {});
    const {
      envelope,
      urgency = 'high',
      summary = '',
      requestedAction = '',
      availableHosts = RECOMMENDED_HOSTS,
      hostCapabilities = {},
      preferredHost = null,
    } = normalizedInput;
    if (!envelope || typeof envelope !== 'object') {
      return { ok: false, code: 'INVALID_ENVELOPE', error: '缺少规范 Presence Envelope' };
    }

    const nowMs = now();
    const proposalId = `wkp_${crypto.randomBytes(8).toString('hex')}`;
    const domain = String(envelope.identityDomain || envelope.domain || 'social_isolated').trim();
    // 只有白名单内可执行域才具备后续双闸审批资格；social_isolated 与任何未知域一律不可执行
    const executionEligible = EXECUTABLE_DOMAINS.has(domain);

    const recHost = recommendTargetHost({
      summary: String(summary || envelope.content || ''),
      requestedAction: String(requestedAction || ''),
      preferredHost,
      availableHosts,
      hostCapabilities,
    });

    const charter = executionEligible ? 'ask' : 'block';
    const wakerKey = `presence:${sanitizeCodeTag(envelope.channelId, 'ch')}:${sanitizeCodeTag(envelope.eventId, proposalId)}`;
    const actionDigest = crypto.createHash('sha256')
      .update(`${proposalId}|${recHost.host}|${String(requestedAction || '')}`, 'utf8')
      .digest('hex')
      .slice(0, 32);

    const proposal = {
      proposalId,
      wakerKey,
      eventId: sanitizeCodeTag(envelope.eventId, ''),
      channelId: sanitizeCodeTag(envelope.channelId, ''),
      channelKind: sanitizeCodeTag(envelope.channelKind, ''),
      domain,
      urgency: sanitizeCodeTag(urgency, 'high').toLowerCase(),
      recommendedHost: recHost.host,
      hostRationale: recHost.rationale,
      actionDigest,
      executionEligible,
      status: 'pending_approval', // pending_approval | dispatching | dispatched | failed | rejected
      charter,
      dispatched: false,
      originDecisionVerified: false,
      receiptId: null,
      createdAt: new Date(nowMs).toISOString(),
      decidedAt: null,
      dispatchedAt: null,
      approvalId: null,
    };

    proposals.set(proposalId, proposal);

    if (waker && typeof waker.ingest === 'function') {
      try {
        waker.ingest({
          key: wakerKey,
          t: proposal.createdAt,
          title: `[灵犀:${proposal.recommendedHost}] 提案 ${proposalId}`,
          from: `presence:${proposal.channelKind}`,
          tier: proposal.urgency,
          stage: executionEligible ? 'pending' : 'blocked',
          charter,
          charterNote: executionEligible
            ? `等待人工审批与 Wave 7 签名决策（目标宿主: ${proposal.recommendedHost}）`
            : '非授权域来源，禁止提权本机执行',
        });
      } catch { /* keep fail-closed local proposal */ }
    }

    persistBridgeState();
    return { ok: true, proposal: { ...proposal }, autoDispatched: false };
  }

  /**
   * 核验 Waker 权威台账决策（绝不采信调用方自报决策）。
   */
  async function verifyWakerLedgerApproval(proposal) {
    if (!waker || typeof waker !== 'object') {
      return { ok: false, statusCode: 503, code: 'WAKER_VERIFIER_UNAVAILABLE', error: '缺少 Waker 审批台账核验器，fail-closed 拒绝派发' };
    }
    if (typeof waker.verifyApproval === 'function') {
      const vr = await waker.verifyApproval(proposal.wakerKey, proposal);
      if (vr && vr.ok === true && vr.approved === true && vr.charter === 'pass') {
        return { ok: true };
      }
      return { ok: false, statusCode: 403, code: 'WAKER_APPROVAL_REQUIRED', error: 'Waker 台账核验未通过批准' };
    }
    let rec = null;
    if (typeof waker.getRecord === 'function') {
      rec = await waker.getRecord(proposal.wakerKey);
    } else if (typeof waker.read === 'function') {
      const ledger = await waker.read();
      const list = ledger && Array.isArray(ledger.events) ? ledger.events : [];
      rec = list.find((ev) => ev && ev.key === proposal.wakerKey) || null;
    } else {
      return { ok: false, statusCode: 503, code: 'WAKER_VERIFIER_UNAVAILABLE', error: 'Waker 缺少只读台账查询接口，fail-closed 拒绝派发' };
    }

    if (!rec || rec.decision !== 'resume' || rec.charter !== 'pass' || rec.stage === 'blocked') {
      return { ok: false, statusCode: 403, code: 'WAKER_APPROVAL_REQUIRED', error: 'Waker 台账尚未对该提案给出 resume + pass 批准' };
    }
    return { ok: true };
  }

  /**
   * 双闸审批派发（P1-06）：
   *   1. 严格校验 domain 属于 EXECUTABLE_DOMAINS（未知域与 social_isolated 一律硬拒）；
   *   2. 强制要求真实的 Waker 台账核验器与 Wave 7 签名验签器（绝不采信自报布尔值）；
   *   3. 派发前同步原子占位 status='dispatching' 防并发重入；
   *   4. 仅在 dispatchFn 返回明确 { ok: true, receiptId } 时置 dispatched，否则置 failed。
   */
  async function approveAndDispatchProposal({
    proposalId,
    federationDecision = null,
    dispatchFn = null,
  } = {}) {
    const proposal = proposals.get(String(proposalId || ''));
    if (!proposal) {
      return { ok: false, statusCode: 404, code: 'PROPOSAL_NOT_FOUND', error: '未找到指定 Waker 提案', dispatched: false };
    }
    if (proposal.status === 'dispatching') {
      return { ok: false, statusCode: 409, code: 'PROPOSAL_DISPATCH_IN_PROGRESS', error: '提案正在派发中，拒绝并发重入', dispatched: false };
    }
    if (proposal.status !== 'pending_approval') {
      return { ok: false, statusCode: 409, code: 'PROPOSAL_ALREADY_FINALIZED', error: '提案已终结，禁止重复派发', dispatched: false };
    }

    if (!proposal.executionEligible || !EXECUTABLE_DOMAINS.has(proposal.domain)) {
      return { ok: false, statusCode: 403, code: 'DISPATCH_DOMAIN_FORBIDDEN', error: '社会隔离域或未知身份域禁止派发本机执行', dispatched: false };
    }

    // 闸门 1：Wave 7 真实签名验证器必须存在（绝不接受调用方自报 signatureVerified: true）
    if (!federation || typeof federation.verifyDecision !== 'function') {
      return { ok: false, statusCode: 503, code: 'FEDERATION_VERIFIER_UNAVAILABLE', error: '缺少 Wave 7 签名验证器，fail-closed 拒绝派发', dispatched: false };
    }
    const fd = federationDecision && typeof federationDecision === 'object' ? federationDecision : null;
    if (!fd || !fd.approvalId || !fd.expiresAt) {
      return { ok: false, statusCode: 403, code: 'FEDERATION_ORIGIN_SIGNATURE_REQUIRED', error: '缺少 Wave 7 签名审批决策参数', dispatched: false };
    }

    const approvalId = String(fd.approvalId).trim();
    if (!approvalId || consumedApprovalIds.has(approvalId)) {
      return { ok: false, statusCode: 409, code: 'APPROVAL_REPLAY_BLOCKED', error: '审批 ID 已被消费，阻断重放', dispatched: false };
    }
    const expMs = Date.parse(String(fd.expiresAt));
    if (!Number.isFinite(expMs) || now() >= expMs) {
      return { ok: false, statusCode: 403, code: 'APPROVAL_EXPIRED', error: 'Wave 7 签名审批已过期或期限非法', dispatched: false };
    }
    if (fd.proposalId && fd.proposalId !== proposal.proposalId) {
      return { ok: false, statusCode: 403, code: 'APPROVAL_BINDING_MISMATCH', error: '签名审批与提案 ID 不匹配', dispatched: false };
    }
    if (fd.targetHost && String(fd.targetHost).trim().toLowerCase() !== proposal.recommendedHost) {
      return { ok: false, statusCode: 403, code: 'APPROVAL_BINDING_MISMATCH', error: '签名审批与目标宿主不匹配', dispatched: false };
    }

    if (typeof dispatchFn !== 'function') {
      return { ok: false, statusCode: 503, code: 'DISPATCH_HANDLER_UNAVAILABLE', error: '未提供受控宿主派发函数', dispatched: false };
    }

    // 并发防重入原子占位（必须在任何 await 之前同步置位！）
    proposal.status = 'dispatching';
    persistBridgeState();

    try {
      // 闸门 2：从 Waker 台账核验人工批准
      const wakerCheck = await verifyWakerLedgerApproval(proposal);
      if (!wakerCheck.ok) {
        proposal.status = 'pending_approval';
        persistBridgeState();
        return { ...wakerCheck, dispatched: false };
      }

      // 闸门 3：执行真实 Wave 7 密码学验签
      const vr = await federation.verifyDecision(fd, {
        proposalId: proposal.proposalId,
        wakerKey: proposal.wakerKey,
        targetHost: proposal.recommendedHost,
        actionDigest: proposal.actionDigest,
      });
      if (!vr || vr.ok !== true || vr.verified !== true) {
        proposal.status = 'pending_approval';
        persistBridgeState();
        return { ok: false, statusCode: 403, code: 'FEDERATION_ORIGIN_SIGNATURE_REQUIRED', error: 'Wave 7 签名决策验签失败', dispatched: false };
      }

      // 双闸均过：一次性消费 approvalId，执行派发并校验明确 receiptId 回执
      consumedApprovalIds.add(approvalId);
      proposal.originDecisionVerified = true;
      proposal.charter = 'pass';
      proposal.approvalId = approvalId;
      proposal.decidedAt = new Date(now()).toISOString();
      persistBridgeState();

      const dispatchResult = await dispatchFn({
        proposalId: proposal.proposalId,
        targetHost: proposal.recommendedHost,
        actionDigest: proposal.actionDigest,
        approvalId,
      });

      const receiptId = dispatchResult && typeof dispatchResult === 'object'
        ? sanitizeCodeTag(dispatchResult.receiptId, '')
        : '';

      if (dispatchResult && dispatchResult.ok === true && receiptId) {
        proposal.status = 'dispatched';
        proposal.dispatched = true;
        proposal.receiptId = receiptId;
        proposal.dispatchedAt = new Date(now()).toISOString();
        persistBridgeState();
        return { ok: true, dispatched: true, receiptId, proposal: { ...proposal } };
      }

      proposal.status = 'failed';
      proposal.dispatched = false;
      proposal.receiptId = null;
      persistBridgeState();
      return {
        ok: false,
        statusCode: 502,
        code: 'DISPATCH_RECEIPT_MISSING_OR_FAILED',
        error: '宿主派发返回失败或缺少明确 receiptId 回执',
        dispatched: false,
        proposal: { ...proposal },
      };
    } catch {
      proposal.status = 'failed';
      proposal.dispatched = false;
      persistBridgeState();
      return {
        ok: false,
        statusCode: 502,
        code: 'DISPATCH_EXECUTION_ERROR',
        error: '宿主派发执行异常',
        dispatched: false,
      };
    }
  }

  // ═════════════════════════════════════════════════════════════════════════
  // 联动 3：Layer 3 <-> 真实 Core Outbox 适配器（P1-12 + P0-04）
  // ═════════════════════════════════════════════════════════════════════════
  async function dispatchOutbound({
    channelId = 'default',
    chatId = '',
    targetId = '',
    targetType = '',
    kind = 'message', // 'message' | 'onebot_action'
    segments = null,
    content = '',
    action = '',
    params = null,
    idempotencyKey = '',
    correlation = null,
    timeoutMs = undefined,
    directBypassAttempt = false,
    rawTransport = null,
    onebotClient = null,
  } = {}) {
    const gateway = resolveActiveOutbox();
    if (directBypassAttempt === true || rawTransport != null || onebotClient != null || !assertOutboxGateway(gateway)) {
      return {
        ok: false,
        statusCode: 403,
        code: 'OUTBOX_BYPASS_FORBIDDEN',
        error: '所有出站消息与 OneBot 动作必须经由唯一 Core Outbox 网关发送，禁止直连绕过',
        delivered: false,
      };
    }

    const cleanKind = kind === 'onebot_action' ? 'onebot_action' : 'message';
    const cleanChannel = sanitizeCodeTag(channelId, 'default');
    const cleanAction = sanitizeCodeTag(action || (cleanKind === 'message' ? 'send_message' : ''), 'unknown_action');
    const actionParams = params && typeof params === 'object' && !Array.isArray(params) ? params : {};
    let normalizedChatId = '';
    let normalizedSegments = null;
    let pokeUserId = '';

    if (cleanKind === 'message') {
      normalizedChatId = normalizeOutboxChatId(chatId, targetId, targetType);
      if (!normalizedChatId) {
        return {
          ok: false,
          statusCode: 400,
          code: 'INVALID_OUTBOX_TARGET',
          error: '出站目标必须为规范 group:<id> 或 private:<id>',
          delivered: false,
        };
      }
      normalizedSegments = normalizeOutboxSegments(segments, content);
      if (normalizedSegments.length === 0) {
        return { ok: false, statusCode: 400, code: 'EMPTY_OUTBOX_MESSAGE', error: '出站消息内容为空', delivered: false };
      }
    } else if (!action || !String(action).trim()) {
      return { ok: false, statusCode: 400, code: 'INVALID_OUTBOX_ACTION', error: '缺少 OneBot 动作名', delivered: false };
    } else if (cleanAction === 'send_poke') {
      const derivedChat = actionParams.group_id != null && String(actionParams.group_id).trim() !== ''
        ? `group:${String(actionParams.group_id).trim()}`
        : (actionParams.user_id != null && String(actionParams.user_id).trim() !== ''
          ? `private:${String(actionParams.user_id).trim()}`
          : '');
      normalizedChatId = normalizeOutboxChatId(chatId || derivedChat, targetId, targetType);
      pokeUserId = String(
        actionParams.user_id != null
          ? actionParams.user_id
          : (actionParams.userId != null
            ? actionParams.userId
            : (normalizedChatId.startsWith('private:') ? normalizedChatId.slice('private:'.length) : targetId || '')),
      ).trim();
      if (!normalizedChatId || !pokeUserId) {
        return {
          ok: false,
          statusCode: 400,
          code: 'INVALID_OUTBOX_TARGET',
          error: 'send_poke 必须提供规范目标会话与 user_id',
          delivered: false,
        };
      }
    }

    const nowMs = now();
    const commandId = `cmd_${crypto.randomBytes(8).toString('hex')}`;
    const effectiveIdemKey = String(idempotencyKey || `${cleanChannel}:${cleanAction}:${commandId}`).trim();

    // 未确认墓碑拦截：对消息与 OneBot 动作统一阻断处于 unconfirmed 的重发（0 次联网）
    const existingUncId = unconfirmedByKey.get(effectiveIdemKey);
    if (existingUncId) {
      const existingRec = outboxById.get(existingUncId);
      if (existingRec && existingRec.state === 'unconfirmed') {
        return {
          ok: false,
          statusCode: 409,
          code: 'OUTBOX_UNCONFIRMED_BLOCKED',
          error: '该幂等键存在未确认的出站墓碑，禁止自动重发，请先人工核对',
          state: 'unconfirmed',
          delivered: false,
          needsReconcile: true,
          commandId: existingRec.commandId,
        };
      }
      unconfirmedByKey.delete(effectiveIdemKey);
    }

    // P0-04：零自由文本预览；发送前先落盘稳定 commandId（状态严格 queued, delivered=false）
    const record = {
      recordId: commandId,
      commandId,
      channelId: cleanChannel,
      kind: cleanKind,
      action: cleanAction,
      state: 'queued',
      delivered: false,
      needsReconcile: false,
      externalMessageId: null,
      errorCode: null,
      createdAt: new Date(nowMs).toISOString(),
      updatedAt: new Date(nowMs).toISOString(),
    };

    outboxRecords.push(record);
    outboxById.set(commandId, record);
    if (outboxRecords.length > MAX_OUTBOX_HISTORY) {
      const old = outboxRecords.shift();
      if (old) outboxById.delete(old.recordId);
    }
    persistBridgeState();

    const applyGatewayResult = (res) => {
      const r = res && typeof res === 'object' ? res : {};
      const reportedState = String(r.state || r.deliveryState || r.status || '').trim().toLowerCase();

      if (r.unconfirmed === true || r.uncertain === true || reportedState === 'unconfirmed' || reportedState === 'uncertain') {
        record.state = 'unconfirmed';
        record.delivered = false;
        record.needsReconcile = true;
        record.errorCode = 'OUTBOX_DELIVERY_UNCONFIRMED';
        unconfirmedByKey.set(effectiveIdemKey, record.recordId);
      } else if (r.queued === true || reportedState === 'queued' || reportedState === 'pending') {
        record.state = 'queued';
        record.delivered = false;
        record.needsReconcile = false;
      } else if (r.ok === true) {
        // P1-12：严禁凭模糊 ok:true 谎报 sent；必须存在明确送达回执证据
        const hasExplicitReceipt = (
          (r.messageId != null && String(r.messageId).trim() !== '')
          || (r.externalMessageId != null && String(r.externalMessageId).trim() !== '')
          || (r.confirmed === true && reportedState === 'sent')
          || (cleanKind === 'onebot_action' && r.retcode === 0 && r.data !== undefined)
          || (r.retcode === 0 && r.poked != null)
        );
        if (hasExplicitReceipt) {
          record.state = 'sent';
          record.delivered = true;
          record.needsReconcile = false;
          record.errorCode = null;
          record.externalMessageId = r.messageId != null
            ? String(r.messageId)
            : (r.externalMessageId != null ? String(r.externalMessageId) : `ack_${commandId}`);
        } else {
          // 缺少明确送达证据，诚实保留为 unconfirmed 等待核对
          record.state = 'unconfirmed';
          record.delivered = false;
          record.needsReconcile = true;
          record.errorCode = 'OUTBOX_RECEIPT_AMBIGUOUS';
          unconfirmedByKey.set(effectiveIdemKey, record.recordId);
        }
      } else {
        record.state = 'failed';
        record.delivered = false;
        record.needsReconcile = false;
        record.errorCode = sanitizeCodeTag(r.code, 'OUTBOX_GATEWAY_REJECTED');
      }
    };

    try {
      let res;
      if (cleanKind === 'onebot_action') {
        if (cleanAction === 'send_poke') {
          if (typeof gateway.poke !== 'function') {
            throw Object.assign(new Error('OUTBOX_POKE_UNSUPPORTED'), { code: 'OUTBOX_POKE_UNSUPPORTED' });
          }
          // 按 src/adapters/outbox.mjs 真实签名 poke(chatId, userId, opts) 调用
          res = await gateway.poke(normalizedChatId, pokeUserId, {
            timeoutMs,
          });
        } else {
          if (typeof gateway.act !== 'function') {
            throw Object.assign(new Error('OUTBOX_ACTION_UNSUPPORTED'), { code: 'OUTBOX_ACTION_UNSUPPORTED' });
          }
          // 按 src/adapters/outbox.mjs 真实签名 act(action, params, opts) 调用
          res = await gateway.act(cleanAction, actionParams, {
            timeoutMs,
          });
        }
      } else {
        if (typeof gateway.send !== 'function') {
          throw Object.assign(new Error('OUTBOX_SEND_UNSUPPORTED'), { code: 'OUTBOX_SEND_UNSUPPORTED' });
        }
        // 按 src/adapters/outbox.mjs 真实签名 send(chatId, segments, opts) 调用
        res = await gateway.send(normalizedChatId, normalizedSegments, {
          idempotencyKey: effectiveIdemKey,
          correlation,
          timeoutMs,
        });
      }

      applyGatewayResult(res);

      // 本机路径发图明确被网关拒绝（failed 且非 unconfirmed 墓碑）时，自动执行 1 次受控 base64://（含 4MB 体积护栏）回退重投
      const hasLocalImageSegment = cleanKind === 'message'
        && Array.isArray(normalizedSegments)
        && normalizedSegments.some((s) => s && s.type === 'image' && s.data && resolveLocalImageFilePath(s.data.file));
      if (record.state === 'failed' && hasLocalImageSegment && typeof gateway.send === 'function') {
        const prepared = await prepareOutboundImageSegments(normalizedSegments, {
          maxBytes: imageDelivery?.maxBytes ?? MAX_OUTBOUND_IMAGE_BASE64_BYTES,
          compressImage: imageDelivery?.compressImage ?? null,
        });
        if (!prepared.ok) {
          record.errorCode = sanitizeCodeTag(prepared.code, 'IMAGE_BASE64_FALLBACK_FAILED');
        } else if (prepared.convertedCount > 0) {
          const retryRes = await gateway.send(normalizedChatId, prepared.segments, {
            idempotencyKey: `${effectiveIdemKey}:b64`,
            correlation,
            timeoutMs,
          });
          applyGatewayResult(retryRes);
          if (record.state === 'sent' || record.state === 'queued') {
            record.deliveryFallback = 'base64';
          }
        }
      }
    } catch (e) {
      const code = String((e && e.code) || '').toUpperCase();
      const isAmbiguous = code === 'ETIMEDOUT' || code === 'ECONNRESET' || code === 'EPIPE' || code === 'ABORT_ERR';
      if (isAmbiguous) {
        record.state = 'unconfirmed';
        record.delivered = false;
        record.needsReconcile = true;
        record.errorCode = 'OUTBOX_TRANSPORT_AMBIGUOUS';
        unconfirmedByKey.set(effectiveIdemKey, record.recordId);
      } else {
        record.state = 'failed';
        record.delivered = false;
        record.needsReconcile = false;
        record.errorCode = sanitizeCodeTag(code, 'OUTBOX_DISPATCH_FAILED');
      }
    }

    record.updatedAt = new Date(now()).toISOString();
    persistBridgeState();

    const parsedNumericMsgId = (
      record.externalMessageId != null && /^\d+$/.test(String(record.externalMessageId))
    ) ? Number(record.externalMessageId) : null;
    const safeMessageId = Number.isSafeInteger(parsedNumericMsgId) ? parsedNumericMsgId : null;

    return {
      ok: record.state === 'sent' || record.state === 'queued',
      commandId: record.commandId,
      state: record.state,
      delivered: record.delivered,
      needsReconcile: record.needsReconcile,
      externalMessageId: record.externalMessageId || null,
      messageId: safeMessageId,
      code: record.errorCode || null,
      record: { ...record },
    };
  }

  /**
   * 严格人工核对接口（P1-12）：
   * - 仅允许对处于 unconfirmed 状态的记录核对，绝不篡改已终结记录；
   * - 若核对为 sent，必须提供非空外部网关证据 externalMessageId。
   */
  function reconcileOutboxRecord(recordId, { state, externalMessageId = null } = {}) {
    const rec = outboxById.get(String(recordId || ''));
    if (!rec) {
      return { ok: false, code: 'OUTBOX_RECORD_NOT_FOUND', error: '未找到出站记录' };
    }
    if (rec.state !== 'unconfirmed') {
      return { ok: false, code: 'OUTBOX_NOT_UNCONFIRMED', error: '仅允许对 unconfirmed 记录执行人工对账' };
    }
    const nextState = String(state || '').trim().toLowerCase();
    if (nextState !== 'sent' && nextState !== 'failed') {
      return { ok: false, code: 'INVALID_RECONCILE_STATE', error: '对账终态只允许 sent 或 failed' };
    }
    if (nextState === 'sent') {
      const extId = String(externalMessageId == null ? '' : externalMessageId).trim();
      if (!extId) {
        return { ok: false, code: 'EXTERNAL_RECEIPT_REQUIRED', error: '核对为 sent 必须提供外部网关回执 ID' };
      }
      rec.externalMessageId = extId.slice(0, 80);
    }

    rec.state = nextState;
    rec.delivered = nextState === 'sent';
    rec.needsReconcile = false;
    rec.updatedAt = new Date(now()).toISOString();
    for (const [k, rid] of unconfirmedByKey.entries()) {
      if (rid === rec.recordId) unconfirmedByKey.delete(k);
    }
    persistBridgeState();
    return { ok: true, record: { ...rec } };
  }

  function listOutboxRecords({ limit = 50, state = '' } = {}) {
    const cleanState = String(state || '').trim().toLowerCase();
    const filtered = cleanState
      ? outboxRecords.filter((r) => r.state === cleanState)
      : outboxRecords;
    const cap = Math.max(1, Math.min(200, Number(limit) || 50));
    const counts = { queued: 0, sent: 0, unconfirmed: 0, failed: 0 };
    for (const r of outboxRecords) {
      if (Object.prototype.hasOwnProperty.call(counts, r.state)) counts[r.state] += 1;
    }
    return {
      total: outboxRecords.length,
      counts,
      items: filtered.slice(-cap).reverse().map((r) => ({ ...r })),
    };
  }

  function listProposals({ status = '' } = {}) {
    const cleanStatus = String(status || '').trim().toLowerCase();
    const all = Array.from(proposals.values());
    const filtered = cleanStatus ? all.filter((p) => p.status === cleanStatus) : all;
    return filtered.slice().reverse().map((p) => ({ ...p }));
  }

  function getProposal(proposalId) {
    const p = proposals.get(String(proposalId || ''));
    return p ? { ...p } : null;
  }

  loadPersistedState();

  return {
    evaluateCompanionIntent,
    proposeUrgentWake,
    approveAndDispatchProposal,
    dispatchOutbound,
    reconcileOutboxRecord,
    listOutboxRecords,
    listProposals,
    getProposal,
  };
}
