// src/web/shared/presence-studio.js
// AgentSoul v4 Wave 8-B — 灵犀（Presence）原生事件与外联中心 Web UI 组件（零构建 ES Module）
// 规范对齐：docs/v4/wave8-native-event-layer-spec.md（含 R1 红队 P1-14 真实 DTO 与诚实观测修复）
// 严格约束：
//   - 零硬编码色值，100% 复用 AgentSoul CSS 变量令牌
//   - 适配 Porcelain / Liquid Glass / P3R 三系主题与明暗态、窄屏、键盘焦点与降低动效
//   - 全量安全 DOM 节点构建（纯 textContent 渲染，杜绝原始 HTML 拼接注入）
//   - 零浏览器持久化凭据存储，严禁回显任何明文令牌或密钥

import {
  apiGet as defaultApiGet,
  apiPost as defaultApiPost,
  apiFetch as defaultApiFetch,
  formatTime,
} from './api.js';

export const PRESENCE_STYLE_ID = 'as-presence-studio-styles';

export const PRESENCE_BRAND_TITLE = '灵犀 · 原生事件与外联中心';
export const LEGACY_FALLBACK_LABEL = '旧版 AuraBot 兼容视图';

export const PRESENCE_STATES = Object.freeze([
  'unconfigured',
  'offline',
  'disabled',
  'running',
  'stale',
  'error',
]);

export const PRESENCE_STATE_META = Object.freeze({
  unconfigured: Object.freeze({
    code: 'unconfigured',
    icon: '○',
    label: '未配置',
    tone: 'muted',
    detail: '尚未配置灵犀通道或数据目录，请先完成基础接入设置',
  }),
  offline: Object.freeze({
    code: 'offline',
    icon: '◌',
    label: '离线',
    tone: 'warn',
    detail: '已配置通道但当前无活跃租约或网关未连通',
  }),
  disabled: Object.freeze({
    code: 'disabled',
    icon: '⊘',
    label: '已禁用',
    tone: 'muted',
    detail: '通道开关已显式关闭或处于只读待命模式',
  }),
  running: Object.freeze({
    code: 'running',
    icon: '●',
    label: '运行中',
    tone: 'ok',
    detail: '通道在线、单租约有效且心跳与 checkedAt 均新鲜',
  }),
  stale: Object.freeze({
    code: 'stale',
    icon: '◔',
    label: '状态陈旧',
    tone: 'warn',
    detail: '快照 checkedAt 超时、心跳停滞或租约已到期，禁止视作在线绿灯',
  }),
  error: Object.freeze({
    code: 'error',
    icon: '✕',
    label: '异常错误',
    tone: 'err',
    detail: '检测到运行时错误、鉴权异常或双消费者租约冲突',
  }),
});

export const OUTBOX_STATES = Object.freeze({
  queued: Object.freeze({
    code: 'queued',
    icon: '…',
    label: '已排队（未送达）',
    shortLabel: '已排队 · 未送达',
    tone: 'info',
    delivered: false,
    needsReconcile: false,
    detail: '仅已进入 Core Outbox 等待派发，绝不等同于已送达',
  }),
  sent: Object.freeze({
    code: 'sent',
    icon: '✓',
    label: '已送达（回执确认）',
    shortLabel: '已送达',
    tone: 'ok',
    delivered: true,
    needsReconcile: false,
    detail: '已收到网关确认回执并写入 Core Outbox 审计账本',
  }),
  unconfirmed: Object.freeze({
    code: 'unconfirmed',
    icon: '?',
    label: '结果未确认（禁止自动重试）',
    shortLabel: '结果未确认',
    tone: 'warn',
    delivered: false,
    needsReconcile: true,
    detail: '请求发出后超时或中途断连，需对账核实，严禁自动重发',
  }),
  failed: Object.freeze({
    code: 'failed',
    icon: '✕',
    label: '发送失败（未送达）',
    shortLabel: '发送失败',
    tone: 'err',
    delivered: false,
    needsReconcile: false,
    detail: '连接未建立或被策略门禁明确拒绝，消息未送达',
  }),
});

export const SIX_LAYERS = Object.freeze([
  Object.freeze({
    id: 'echo',
    index: '①',
    name: 'ECHO 原文记忆',
    tokenVar: '--layer-echo',
    defaultDetail: '只读最小召回、强脱敏、社交强制 track=false',
  }),
  Object.freeze({
    id: 'cognitive',
    index: '②',
    name: '认知与意图',
    tokenVar: '--layer-vital',
    defaultDetail: 'Always-On Intent 与自然陪伴节奏决策',
  }),
  Object.freeze({
    id: 'presence',
    index: '③',
    name: '灵犀事件外联',
    tokenVar: '--layer-events',
    defaultDetail: '唯一入站 Envelope、单租约与统一 Outbox',
  }),
  Object.freeze({
    id: 'harness',
    index: '④',
    name: 'Harness 执行审核',
    tokenVar: '--layer-capability',
    defaultDetail: '仅授权主体触发，社交域零本机执行权限',
  }),
  Object.freeze({
    id: 'federation',
    index: '⑤',
    name: '联邦多宿主协调',
    tokenVar: '--layer-archive',
    defaultDetail: '跨宿主能力登记、审批与回执关联',
  }),
  Object.freeze({
    id: 'ui',
    index: '⑥',
    name: '双端交互与主题',
    tokenVar: '--layer-ops',
    defaultDetail: 'Web 与 Desktop 诚实呈现状态与审计轨迹',
  }),
]);

const LEASE_OWNER_LABELS = Object.freeze({
  core: 'Node Core 单租约持有',
  core_direct_ws: 'Node Core Direct-WS 单租约持有',
  core_ingress: 'Node Core 单租约持有',
  rust_connector: 'Rust 连接器单租约持有',
  unacquired: '未获取租约（Fail-Closed 待命）',
  unleased: '未获取租约（Fail-Closed 待命）',
  none: '无持有者（Fail-Closed 待命）',
  conflict: '双消费者租约冲突（已阻断）',
});

const WAKER_CHARTER_META = Object.freeze({
  pass: Object.freeze({ label: '宪章通过', tone: 'ok' }),
  ask: Object.freeze({ label: '需人工拍板', tone: 'warn' }),
  block: Object.freeze({ label: '宪章拦截', tone: 'err' }),
  unchecked: Object.freeze({ label: '未校验（不可自动放行）', tone: 'warn' }),
});

function resolveDoc(container, options) {
  if (options && options.document) return options.document;
  if (container && container.ownerDocument) return container.ownerDocument;
  if (typeof document !== 'undefined') return document;
  return null;
}

function clearNode(node) {
  if (!node) return;
  if (typeof node.replaceChildren === 'function') {
    node.replaceChildren();
    return;
  }
  while (node.firstChild) {
    node.removeChild(node.firstChild);
  }
}

function el(doc, tag, opts = {}, children = []) {
  const node = doc.createElement(tag);
  if (opts.className) node.className = opts.className;
  if (opts.text !== undefined && opts.text !== null) {
    node.textContent = String(opts.text);
  }
  if (opts.type && tag === 'button') {
    node.setAttribute('type', opts.type);
  }
  if (opts.attrs) {
    for (const [k, v] of Object.entries(opts.attrs)) {
      if (v === undefined || v === null || v === false) continue;
      if (v === true) node.setAttribute(k, '');
      else node.setAttribute(k, String(v));
    }
  }
  if (opts.dataset) {
    for (const [k, v] of Object.entries(opts.dataset)) {
      if (v === undefined || v === null) continue;
      const attrName = 'data-' + k.replace(/[A-Z]/g, (m) => '-' + m.toLowerCase());
      node.setAttribute(attrName, String(v));
    }
  }
  if (opts.disabled) {
    node.disabled = true;
    node.setAttribute('disabled', '');
  }
  if (opts.on) {
    for (const [evt, fn] of Object.entries(opts.on)) {
      if (typeof fn === 'function') node.addEventListener(evt, fn);
    }
  }
  const list = Array.isArray(children) ? children : [children];
  for (const child of list) {
    if (child === null || child === undefined || child === false) continue;
    if (typeof child === 'string' || typeof child === 'number') {
      node.appendChild(doc.createTextNode(String(child)));
    } else {
      node.appendChild(child);
    }
  }
  return node;
}

function isPlainObject(v) {
  return Boolean(v) && typeof v === 'object' && !Array.isArray(v);
}

function toFiniteMs(v) {
  if (typeof v === 'number' && Number.isFinite(v)) return v;
  if (typeof v === 'string' && v.trim()) {
    const n = Number(v);
    if (Number.isFinite(n)) return n;
    const parsed = Date.parse(v);
    if (Number.isFinite(parsed)) return parsed;
  }
  return 0;
}

function formatSafeTimestamp(ts) {
  if (!ts) return '—';
  try {
    const formatted = formatTime(ts);
    if (formatted) return formatted;
  } catch {
    // 忽略格式化异常，回退原始 ISO/数字展示
  }
  return String(ts);
}

/**
 * 纯函数：格式化 Core Outbox 投递状态，严格区分 queued / sent / unconfirmed / failed，
 * 绝不把“已排队”伪装成“已送达”。
 */
export function formatOutboxState(rawState) {
  const s = String(rawState == null ? '' : rawState).trim().toLowerCase();
  if (s === 'sent' || s === 'confirmed' || s === 'delivered' || s === 'ok') {
    return { ...OUTBOX_STATES.sent };
  }
  if (s === 'unconfirmed' || s === 'uncertain' || s === 'ambiguous' || s === 'timeout') {
    return { ...OUTBOX_STATES.unconfirmed };
  }
  if (s === 'failed' || s === 'error' || s === 'rejected' || s === 'denied' || s === 'blocked') {
    return { ...OUTBOX_STATES.failed };
  }
  if (s === 'queued' || s === 'pending' || s === 'accepted' || s === 'sending' || s === 'in_flight') {
    return { ...OUTBOX_STATES.queued };
  }
  return {
    code: 'unconfirmed',
    icon: '?',
    label: '状态未知（未确认送达）',
    shortLabel: '未知状态',
    tone: 'warn',
    delivered: false,
    needsReconcile: true,
    detail: '收到未识别的出站状态值，按 fail-closed 原则视为未确认送达',
  };
}

function normalizeLeaseEntry(rawLease, nowMs) {
  if (!isPlainObject(rawLease)) {
    return {
      channelId: 'onebot:default',
      owner: 'unacquired',
      runtime: 'unacquired',
      state: 'unleased',
      ownerLabel: LEASE_OWNER_LABELS.unacquired,
      leaseEpoch: 0,
      expiresAtMs: 0,
      lastHeartbeatAtMs: 0,
      active: false,
      expired: true,
      conflict: false,
      tone: 'muted',
      blockReason: 'lease_unacquired',
    };
  }
  const channelId = String(rawLease.channelId || rawLease.channel_id || 'onebot:default').trim() || 'onebot:default';
  const rawRuntime = String(rawLease.runtime || rawLease.owner || rawLease.leaseOwner || '').trim();
  const rawState = String(rawLease.state || '').trim().toLowerCase();
  const conflict = Boolean(rawLease.conflict || rawRuntime === 'conflict' || rawState === 'conflict');
  const leaseEpoch = Number(rawLease.leaseEpoch ?? rawLease.lease_epoch ?? 0) || 0;
  const expiresAtMs = toFiniteMs(rawLease.expiresAtMs ?? rawLease.expires_at_ms ?? rawLease.expiresAt);
  const lastHeartbeatAtMs = toFiniteMs(
    rawLease.lastHeartbeatAtMs
    ?? rawLease.last_heartbeat_at_ms
    ?? rawLease.lastHeartbeatAt
    ?? rawLease.acquiredAtMs
    ?? rawLease.acquiredAt,
  );

  // 兼容 Node 生产 DTO (`state: "active" | "stale" | "released" | "unleased"`) 与布尔 `active`
  const declaredActive = rawState
    ? rawState === 'active'
    : Boolean(rawLease.active);
  const clockExpired = expiresAtMs > 0 ? nowMs >= expiresAtMs : false;
  const isStaleState = rawState === 'stale' || (declaredActive && clockExpired);
  const isReleased = rawState === 'released';
  const active = declaredActive && !isStaleState && !conflict;
  const expired = isStaleState || clockExpired || !active;

  const owner = conflict
    ? 'conflict'
    : (rawRuntime || (active ? 'unknown' : 'unacquired'));
  const effectiveState = conflict
    ? 'conflict'
    : isStaleState
      ? 'stale'
      : isReleased
        ? 'released'
        : active
          ? 'active'
          : (rawState || 'unleased');

  let tone = 'muted';
  if (conflict) {
    tone = 'err';
  } else if (
    active
    && !expired
    && (owner === 'core' || owner === 'core_direct_ws' || owner === 'core_ingress' || owner === 'rust_connector')
  ) {
    tone = 'ok';
  } else if (isStaleState) {
    tone = 'warn';
  } else if (owner !== 'unacquired' && owner !== 'unleased' && owner !== 'none' && !isReleased) {
    tone = 'warn';
  }

  const blockReason = rawLease.blockReason || rawLease.block_reason || (
    conflict
      ? 'dual_consumer_conflict'
      : isStaleState
        ? 'lease_expired'
        : isReleased
          ? 'lease_released'
          : !active
            ? 'lease_unacquired'
            : ''
  );

  return {
    channelId,
    owner,
    runtime: owner,
    state: effectiveState,
    ownerLabel: LEASE_OWNER_LABELS[owner] || `持有者：${owner}`,
    leaseEpoch,
    expiresAtMs,
    lastHeartbeatAtMs,
    active,
    expired,
    conflict,
    tone,
    blockReason: String(blockReason || ''),
  };
}

function normalizeStateCode(rawState) {
  const s = String(rawState || '').trim().toLowerCase();
  if (PRESENCE_STATES.includes(s)) return s;
  if (s === 'ready' || s === 'online' || s === 'connected' || s === 'active') return 'running';
  if (s === 'off' || s === 'standby' || s === 'paused') return 'disabled';
  if (s === 'disconnected' || s === 'down' || s === 'unreachable') return 'offline';
  if (s === 'expired' || s === 'degraded') return 'stale';
  if (s === 'failed' || s === 'err' || s === 'conflict') return 'error';
  return '';
}

function normalizeSourceMeta(rawMeta, itemCount, legacyFallback) {
  if (isPlainObject(rawMeta)) {
    const st = String(rawMeta.state || '').trim().toLowerCase();
    if (st === 'error' || st === 'unmounted' || st === 'empty' || st === 'ok' || st === 'unknown') {
      return { state: st, error: String(rawMeta.error || '') };
    }
  }
  if (legacyFallback) {
    return { state: 'unknown', error: '' };
  }
  return { state: itemCount > 0 ? 'ok' : 'empty', error: '' };
}

/**
 * 纯函数：将新版 `/api/presence/status`（支持生产 `leases.items` + `checkedAt` + `runtime/state`）
 * 或旧版 `/api/aurabot` 负载归一化为诚实的 6 态灵犀模型。
 */
export function normalizePresenceStatus(raw, options = {}) {
  const nowMs = typeof options.nowMs === 'number' && Number.isFinite(options.nowMs)
    ? options.nowMs
    : Date.now();
  const staleThresholdMs = Number(options.staleThresholdMs) > 0
    ? Number(options.staleThresholdMs)
    : 120_000;
  const legacyFallback = Boolean(options.legacyFallback || (raw && raw.legacyFallback));

  if (!isPlainObject(raw)) {
    return {
      state: 'offline',
      meta: PRESENCE_STATE_META.offline,
      legacyFallback,
      legacyLabel: legacyFallback ? LEGACY_FALLBACK_LABEL : '',
      reason: '未收到灵犀状态响应',
      gateway: '',
      mode: 'unknown',
      online: false,
      enabled: false,
      dryRun: false,
      checkedAt: null,
      updatedAt: null,
      error: '',
      leases: [normalizeLeaseEntry(null, nowMs)],
      events: { items: [], recentCount: 0, total: 0 },
      waker: { pending: [], counts: { act: 0, done: 0, audit: 0, auto: 0, blocked: 0 } },
      ask: { pending: [] },
      outbox: { items: [], counts: { queued: 0, sent: 0, unconfirmed: 0, failed: 0 } },
      sources: {
        events: { state: 'unknown', error: '' },
        outbox: { state: 'unknown', error: '' },
        waker: { state: 'unknown', error: '' },
        ask: { state: 'unknown', error: '' },
      },
      partialFailures: [],
      layers: null,
      counts: {},
    };
  }

  // 解析租约列表：优先兼容生产真实结构 `leases.items`（src/presence/http.mjs:463-468）
  const rawLeases = [];
  let hasExplicitLeaseContainer = false;
  if (isPlainObject(raw.leases) && Array.isArray(raw.leases.items)) {
    hasExplicitLeaseContainer = true;
    for (const item of raw.leases.items) rawLeases.push(normalizeLeaseEntry(item, nowMs));
  } else if (Array.isArray(raw.leases)) {
    hasExplicitLeaseContainer = true;
    for (const item of raw.leases) rawLeases.push(normalizeLeaseEntry(item, nowMs));
  } else if (Array.isArray(raw.channels)) {
    hasExplicitLeaseContainer = true;
    for (const ch of raw.channels) {
      rawLeases.push(normalizeLeaseEntry(
        isPlainObject(ch && ch.lease) ? { channelId: ch.channelId || ch.id, ...ch.lease } : ch,
        nowMs,
      ));
    }
  } else if (isPlainObject(raw.presenceLease || raw.lease)) {
    hasExplicitLeaseContainer = true;
    rawLeases.push(normalizeLeaseEntry(raw.presenceLease || raw.lease, nowMs));
  } else if (raw.leaseOwner || raw.ingressOwner) {
    hasExplicitLeaseContainer = true;
    rawLeases.push(normalizeLeaseEntry({
      channelId: raw.channelId || (raw.gateway ? `onebot:${raw.gateway}` : 'onebot:default'),
      runtime: raw.leaseOwner || raw.ingressOwner,
      leaseEpoch: raw.leaseEpoch || 1,
      expiresAtMs: raw.leaseExpiresAtMs || 0,
      state: Boolean(raw.online || raw.connected) ? 'active' : 'unleased',
    }, nowMs));
  }

  const displayLeases = rawLeases.length > 0 ? rawLeases : [normalizeLeaseEntry(null, nowMs)];
  const hasConflict = rawLeases.some((l) => l.conflict);
  const hasFreshActiveLease = rawLeases.some((l) => l.active && !l.expired);
  const hasStaleLease = rawLeases.some((l) => l.state === 'stale' || (l.leaseEpoch > 0 && l.expired && l.state !== 'released'));

  const cfgObj = isPlainObject(raw.config) ? raw.config : (isPlainObject(raw.presenceConfig) ? raw.presenceConfig : {});
  const enabled = raw.enabled !== undefined
    ? Boolean(raw.enabled)
    : (cfgObj.enabled !== undefined ? Boolean(cfgObj.enabled) : raw.configExists === true);
  const dryRun = raw.dryRun !== undefined
    ? Boolean(raw.dryRun)
    : Boolean(cfgObj.dryRun);
  const gateway = String(raw.gateway || cfgObj.gateway || '').trim();
  const mode = String(raw.mode || (legacyFallback ? 'legacy-readonly' : 'unknown')).trim();
  const explicitTransportOnline = Boolean(raw.online || raw.connected || raw.ready);
  const errorText = String(raw.error || (raw.lastError && (raw.lastError.message || raw.lastError)) || '').trim();

  // P1-14：严格消费生产 `checkedAt` 时间戳判定陈旧度
  const checkedAtRaw = raw.checkedAt || raw.updatedAt || raw.snapshotAt || (raw.persisted && raw.persisted.at) || null;
  const checkedAtMs = toFiniteMs(checkedAtRaw);
  const isCheckedAtStale = checkedAtMs > 0 && (nowMs - checkedAtMs) > staleThresholdMs;
  const isSnapshotStale = Boolean(
    raw.stale
    || (raw.persisted && raw.persisted.stale)
    || isCheckedAtStale,
  );

  // 诚实 6 态状态机推导（严禁把过期租约或陈旧 checkedAt 伪装成 running）
  let state = normalizeStateCode(raw.state || raw.status || raw.summary);
  let overrideReason = '';

  if (hasConflict) {
    state = 'error';
  } else if (!state) {
    if (raw.unconfigured === true || raw.configExists === false && !errorText) {
      state = 'unconfigured';
    } else if (raw.ok === false && errorText) {
      state = 'error';
    } else if (errorText && !explicitTransportOnline) {
      state = 'error';
    } else if (raw.enabled === false || cfgObj.enabled === false || mode === 'off') {
      state = 'disabled';
    } else if (isSnapshotStale || (hasStaleLease && !hasFreshActiveLease)) {
      state = 'stale';
    } else if (legacyFallback) {
      // 旧版 /api/aurabot 仅为静态磁盘快照，无实时心跳，严禁伪造 running 绿灯
      state = enabled ? 'offline' : 'disabled';
    } else if (hasFreshActiveLease || explicitTransportOnline) {
      state = 'running';
    } else {
      state = 'offline';
    }
  } else if (state === 'running') {
    if (isSnapshotStale) {
      state = 'stale';
      overrideReason = '状态快照 checkedAt 已超过鲜活窗口，已自动降级为陈旧（stale）';
    } else if (hasStaleLease && !hasFreshActiveLease) {
      state = 'stale';
      overrideReason = '通道租约已超过 expiresAt 到期时间，已自动降级为陈旧（stale）';
    } else if (legacyFallback) {
      state = 'offline';
    } else if (hasExplicitLeaseContainer && !hasFreshActiveLease && !explicitTransportOnline) {
      state = 'offline';
      overrideReason = '当前无未过期的活跃通道租约且缺少实时连通证据，已降级为离线（offline）';
    }
  }

  // Events 归一化
  const eventsRaw = isPlainObject(raw.events) ? raw.events : {};
  const eventItems = Array.isArray(eventsRaw.items) ? eventsRaw.items : [];
  const eventsRecentCount = eventsRaw.recentCount !== undefined
    ? Number(eventsRaw.recentCount) || 0
    : eventItems.length;
  const eventsTotal = eventsRaw.total !== undefined
    ? Number(eventsRaw.total) || 0
    : Math.max(eventItems.length, eventsRecentCount);

  // Waker 待审队列归一化
  const wakerRaw = isPlainObject(raw.waker) ? raw.waker : {};
  const wakerPending = Array.isArray(wakerRaw.pending)
    ? wakerRaw.pending
    : (isPlainObject(wakerRaw.views) && Array.isArray(wakerRaw.views.act) ? wakerRaw.views.act : []);
  const wakerCounts = isPlainObject(wakerRaw.counts)
    ? {
      act: Number(wakerRaw.counts.act) || wakerPending.length,
      done: Number(wakerRaw.counts.done) || 0,
      audit: Number(wakerRaw.counts.audit) || 0,
      auto: Number(wakerRaw.counts.auto) || 0,
      blocked: Number(wakerRaw.counts.blocked) || 0,
    }
    : { act: wakerPending.length, done: 0, audit: 0, auto: 0, blocked: 0 };

  // Ask 待答问题归一化（兼容 /api/questions 返回的 open，以及 pending / items / pendingQuestions）
  const askRaw = isPlainObject(raw.ask) ? raw.ask : {};
  const askPending = Array.isArray(askRaw.open)
    ? askRaw.open
    : (Array.isArray(askRaw.pending)
      ? askRaw.pending
      : (Array.isArray(askRaw.items)
        ? askRaw.items
        : (Array.isArray(raw.pendingQuestions) ? raw.pendingQuestions : [])));

  // Outbox 投递账本归一化
  const outboxRaw = isPlainObject(raw.outbox) ? raw.outbox : {};
  const rawOutboxItems = Array.isArray(outboxRaw.items)
    ? outboxRaw.items
    : (Array.isArray(outboxRaw.recent) ? outboxRaw.recent : []);
  const outboxItems = rawOutboxItems.map((item, idx) => {
    const obj = isPlainObject(item) ? item : {};
    const fmt = formatOutboxState(obj.state || obj.status || obj.deliveryState);
    return {
      id: String(obj.commandId || obj.id || `outbox-${idx + 1}`),
      chatId: String(obj.chatId || obj.target || '—'),
      action: String(obj.action || 'send_message'),
      state: fmt.code,
      stateMeta: fmt,
      delivered: fmt.delivered,
      needsReconcile: fmt.needsReconcile,
      at: obj.at || obj.updatedAt || obj.createdAt || null,
      note: String(obj.note || obj.reason || '').slice(0, 160),
    };
  });

  const counted = { queued: 0, sent: 0, unconfirmed: 0, failed: 0 };
  for (const it of outboxItems) {
    if (Object.prototype.hasOwnProperty.call(counted, it.state)) {
      counted[it.state] += 1;
    }
  }
  const rawCounts = isPlainObject(outboxRaw.counts) ? outboxRaw.counts : {};
  const outboxCounts = {
    queued: rawCounts.queued !== undefined ? Number(rawCounts.queued) || 0 : (Number(raw.outboxDepth) || counted.queued),
    sent: rawCounts.sent !== undefined ? Number(rawCounts.sent) || 0 : (Number(rawCounts.confirmed) || counted.sent),
    unconfirmed: rawCounts.unconfirmed !== undefined ? Number(rawCounts.unconfirmed) || 0 : (Number(rawCounts.uncertain) || counted.unconfirmed),
    failed: rawCounts.failed !== undefined ? Number(rawCounts.failed) || 0 : counted.failed,
  };

  const rawSources = isPlainObject(raw.sources) ? raw.sources : {};
  const sources = {
    events: normalizeSourceMeta(rawSources.events, eventItems.length, legacyFallback),
    outbox: normalizeSourceMeta(rawSources.outbox, outboxItems.length, legacyFallback),
    waker: normalizeSourceMeta(rawSources.waker, wakerPending.length, false),
    ask: normalizeSourceMeta(rawSources.ask, askPending.length, legacyFallback),
  };

  const partialFailures = Array.isArray(raw.partialFailures)
    ? raw.partialFailures.filter(isPlainObject).map((f) => ({
      source: String(f.source || 'unknown'),
      label: String(f.label || f.source || '未知数据源'),
      error: String(f.error || '读取失败'),
    }))
    : [];

  const reason = String(
    overrideReason
    || (hasConflict ? '检测到多个运行时争抢同一通道租约，已按 fail-closed 阻断' : '')
    || raw.reason
    || errorText
    || (legacyFallback ? '当前对接旧版 Core /api/aurabot 只读快照，部分灵犀实时租约与出站回执不可用' : '')
    || PRESENCE_STATE_META[state].detail,
  );

  return {
    state,
    meta: PRESENCE_STATE_META[state],
    legacyFallback,
    legacyLabel: legacyFallback ? LEGACY_FALLBACK_LABEL : '',
    reason,
    gateway,
    mode,
    online: state === 'running' && (hasFreshActiveLease || explicitTransportOnline),
    enabled,
    dryRun,
    checkedAt: checkedAtRaw,
    updatedAt: checkedAtRaw,
    error: errorText,
    leases: displayLeases,
    events: { items: eventItems, recentCount: eventsRecentCount, total: eventsTotal },
    waker: { pending: wakerPending, counts: wakerCounts },
    ask: { pending: askPending },
    outbox: { items: outboxItems, counts: outboxCounts },
    sources,
    partialFailures,
    layers: isPlainObject(raw.layers) ? raw.layers : (isPlainObject(raw.sixLayerHealth) ? raw.sixLayerHealth : null),
    counts: isPlainObject(raw.counts) ? raw.counts : {},
  };
}

function normalizeLayerTone(rawStatus) {
  const s = String(rawStatus || '').trim().toLowerCase();
  if (s === 'ok' || s === 'healthy' || s === 'running' || s === 'ready' || s === 'active') {
    return { status: 'ok', label: '正常', tone: 'ok' };
  }
  if (s === 'warn' || s === 'degraded' || s === 'stale' || s === 'offline' || s === 'pending') {
    return { status: 'warn', label: '关注', tone: 'warn' };
  }
  if (s === 'err' || s === 'error' || s === 'bad' || s === 'blocked' || s === 'conflict') {
    return { status: 'err', label: '异常', tone: 'err' };
  }
  if (s === 'info' || s === 'readonly' || s === 'guarded') {
    return { status: 'info', label: '受控', tone: 'info' };
  }
  return { status: 'muted', label: '未接入观测', tone: 'muted' };
}

/**
 * 纯函数：汇总 AgentSoul 六层架构联动健康条（ECHO / Cognitive / Presence / Harness / Federation / UI）。
 * P1-14：仅基于显式观测结果呈现状态，绝不根据 Presence 单一字段盲推认知层或联邦层为绿色就绪。
 */
export function summarizeSixLayerHealth(raw) {
  const normalized = raw && raw.meta && raw.state ? raw : normalizePresenceStatus(raw || {});
  const explicitLayers = isPlainObject(normalized.layers) ? normalized.layers : {};
  const hasPartialFailures = Array.isArray(normalized.partialFailures) && normalized.partialFailures.length > 0;

  return SIX_LAYERS.map((layer) => {
    const rawEntry = explicitLayers[layer.id];
    if (isPlainObject(rawEntry)) {
      const t = normalizeLayerTone(rawEntry.status || rawEntry.state || rawEntry.tone);
      return {
        ...layer,
        status: t.status,
        tone: t.tone,
        badgeLabel: String(rawEntry.label || t.label),
        detail: String(rawEntry.detail || rawEntry.note || layer.defaultDetail),
      };
    }

    if (layer.id === 'presence') {
      const m = PRESENCE_STATE_META[normalized.state] || PRESENCE_STATE_META.offline;
      return {
        ...layer,
        status: m.tone,
        tone: m.tone,
        badgeLabel: m.label,
        detail: normalized.reason || layer.defaultDetail,
      };
    }
    if (layer.id === 'echo') {
      return {
        ...layer,
        status: 'info',
        tone: 'info',
        badgeLabel: '只读 track=false',
        detail: layer.defaultDetail,
      };
    }
    if (layer.id === 'harness') {
      return {
        ...layer,
        status: 'info',
        tone: 'info',
        badgeLabel: '社交隔离',
        detail: layer.defaultDetail,
      };
    }
    if (layer.id === 'ui') {
      if (hasPartialFailures) {
        return {
          ...layer,
          status: 'warn',
          tone: 'warn',
          badgeLabel: `部分读取失败 (${normalized.partialFailures.length})`,
          detail: '部分子数据源请求失败，面板已如实标注，不以空队列替代错误',
        };
      }
      return {
        ...layer,
        status: normalized.legacyFallback ? 'warn' : 'ok',
        tone: normalized.legacyFallback ? 'warn' : 'ok',
        badgeLabel: normalized.legacyFallback ? '兼容只读' : '灵犀视图',
        detail: normalized.legacyFallback
          ? '旧版 AuraBot 兼容视图（仅只读展示，不伪造送达）'
          : layer.defaultDetail,
      };
    }
    if (layer.id === 'cognitive') {
      const hasPendingInput = normalized.waker.pending.length > 0 || normalized.ask.pending.length > 0;
      if (hasPendingInput) {
        return {
          ...layer,
          status: 'warn',
          tone: 'warn',
          badgeLabel: '待人工输入',
          detail: '存在待审批唤醒或待回答 Ask 问题，等待人工拍板',
        };
      }
      return {
        ...layer,
        status: 'muted',
        tone: 'muted',
        badgeLabel: '未接入观测',
        detail: '尚未上报认知层独立探针，绝不按通道状态盲推为绿色就绪',
      };
    }
    return {
      ...layer,
      status: normalized.waker.pending.length > 0 ? 'warn' : 'muted',
      tone: normalized.waker.pending.length > 0 ? 'warn' : 'muted',
      badgeLabel: normalized.waker.pending.length > 0 ? `待审 ${normalized.waker.pending.length}` : '未接入观测',
      detail: normalized.waker.pending.length > 0
        ? '存在待人工审批的跨宿主唤醒候选'
        : '尚未上报联邦层独立探针，保持诚实待命标注',
    };
  });
}

function injectPresenceStyles(doc) {
  if (!doc || !doc.head) return;
  if (typeof doc.getElementById === 'function' && doc.getElementById(PRESENCE_STYLE_ID)) return;
  const style = doc.createElement('style');
  style.id = PRESENCE_STYLE_ID;
  style.textContent = `
.pr-root {
  width: 100%;
  display: flex;
  flex-direction: column;
  gap: 14px;
  color: var(--text-primary);
  font-family: var(--font-sans);
  box-sizing: border-box;
}
.pr-hero {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px 18px;
  border-radius: var(--radius-lg);
  background: var(--bg-surface-strong, var(--bg-surface));
  border: var(--surface-border-width, 1px) solid var(--border-subtle);
  box-shadow: var(--shadow-glass);
}
.pr-hero-top {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
}
.pr-title {
  margin: 0;
  font-size: 17px;
  font-weight: 700;
  color: var(--text-primary);
}
.pr-sub {
  margin: 4px 0 0;
  font-size: 12px;
  color: var(--text-secondary);
  line-height: 1.5;
}
.pr-badges {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}
.pr-badge {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 4px 10px;
  border-radius: var(--radius-pill);
  font-size: 11.5px;
  font-weight: 600;
  border: 1px solid var(--border-subtle);
  background: var(--bg-elevated);
  color: var(--text-secondary);
  white-space: nowrap;
}
.pr-badge[data-tone="ok"] {
  color: var(--status-ok);
  background: var(--status-ok-bg);
  border-color: var(--status-ok-border);
}
.pr-badge[data-tone="warn"] {
  color: var(--status-warn);
  background: var(--status-warn-bg);
  border-color: var(--status-warn-border);
}
.pr-badge[data-tone="err"] {
  color: var(--status-err, var(--status-bad));
  background: var(--status-err-bg, var(--status-bad-bg));
  border-color: var(--status-err-border, var(--status-bad-border));
}
.pr-badge[data-tone="info"] {
  color: var(--status-info);
  background: var(--status-info-bg);
  border-color: var(--status-info-border);
}
.pr-badge[data-tone="muted"] {
  color: var(--text-muted);
  background: var(--bg-elevated);
  border-color: var(--border-subtle);
}
.pr-banner {
  padding: 10px 14px;
  border-radius: var(--radius-md);
  border: 1px solid var(--status-warn-border);
  background: var(--status-warn-bg);
  color: var(--status-warn);
  font-size: 12.5px;
  line-height: 1.5;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.pr-banner[data-tone="err"] {
  border-color: var(--status-err-border, var(--status-bad-border));
  background: var(--status-err-bg, var(--status-bad-bg));
  color: var(--status-err, var(--status-bad));
}
.pr-banner[data-tone="info"] {
  border-color: var(--status-info-border);
  background: var(--status-info-bg);
  color: var(--status-info);
}
.pr-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  padding: 6px 12px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-default);
  background: var(--bg-elevated);
  color: var(--text-primary);
  font-size: 12px;
  font-weight: 600;
  cursor: pointer;
  transition: background var(--dur-base) var(--ease-out), border-color var(--dur-base) var(--ease-out);
}
.pr-btn:hover:not(:disabled) {
  background: var(--bg-hover);
  border-color: var(--border-glow);
}
.pr-btn:disabled {
  opacity: 0.55;
  cursor: not-allowed;
}
.pr-btn:focus-visible,
.pr-panel:focus-visible {
  outline: 2px solid var(--accent, var(--accent-ice));
  outline-offset: 2px;
}
.pr-strip {
  display: grid;
  grid-template-columns: repeat(6, minmax(0, 1fr));
  gap: 8px;
}
.pr-layer-card {
  padding: 10px 11px;
  border-radius: var(--radius-md);
  background: var(--bg-surface);
  border: 1px solid var(--border-subtle);
  border-top: 2px solid var(--accent-ice);
  display: flex;
  flex-direction: column;
  gap: 5px;
}
.pr-layer-card[data-layer="echo"] { border-top-color: var(--layer-echo); }
.pr-layer-card[data-layer="cognitive"] { border-top-color: var(--layer-vital); }
.pr-layer-card[data-layer="presence"] { border-top-color: var(--layer-events); }
.pr-layer-card[data-layer="harness"] { border-top-color: var(--layer-capability); }
.pr-layer-card[data-layer="federation"] { border-top-color: var(--layer-archive); }
.pr-layer-card[data-layer="ui"] { border-top-color: var(--layer-ops); }
.pr-layer-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  font-size: 12px;
  font-weight: 700;
  color: var(--text-primary);
}
.pr-layer-detail {
  font-size: 11.5px;
  color: var(--text-muted);
  line-height: 1.45;
}
.pr-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 14px;
}
.pr-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 14px 16px;
  border-radius: var(--radius-md);
  background: var(--bg-surface);
  border: var(--surface-border-width, 1px) solid var(--border-subtle);
  box-shadow: var(--shadow-glass);
}
.pr-panel-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.pr-panel-title {
  margin: 0;
  font-size: 14px;
  font-weight: 700;
  color: var(--text-primary);
}
.pr-panel-sub {
  font-size: 11.5px;
  color: var(--text-muted);
}
.pr-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.pr-item {
  padding: 10px 12px;
  border-radius: var(--radius-sm);
  background: var(--bg-elevated);
  border: 1px solid var(--border-subtle);
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.pr-item-top {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.pr-item-title {
  font-size: 13px;
  font-weight: 600;
  color: var(--text-primary);
  word-break: break-word;
}
.pr-item-meta {
  font-size: 11.5px;
  color: var(--text-secondary);
  font-family: var(--font-mono);
  word-break: break-word;
}
.pr-item-note {
  font-size: 12px;
  color: var(--text-secondary);
  line-height: 1.45;
  word-break: break-word;
}
.pr-item-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin-top: 2px;
}
.pr-kpi-row {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 8px;
}
.pr-kpi {
  padding: 9px 10px;
  border-radius: var(--radius-sm);
  background: var(--bg-input);
  border: 1px solid var(--border-subtle);
}
.pr-kpi-k {
  font-size: 11.5px;
  color: var(--text-muted);
}
.pr-kpi-v {
  font-family: var(--font-mono);
  font-size: 18px;
  font-weight: 700;
  color: var(--text-primary);
  margin-top: 3px;
}
.pr-empty {
  padding: 14px 12px;
  border-radius: var(--radius-sm);
  background: var(--bg-input);
  border: 1px dashed var(--border-subtle);
  color: var(--text-muted);
  font-size: 12px;
  text-align: center;
}
.pr-empty[data-source-state="error"] {
  border-color: var(--status-err-border, var(--status-bad-border));
  background: var(--status-err-bg, var(--status-bad-bg));
  color: var(--status-err, var(--status-bad));
}
.pr-empty[data-source-state="unmounted"] {
  border-color: var(--status-warn-border);
  background: var(--status-warn-bg);
  color: var(--status-warn);
}

/* 三系主题适配（Porcelain / Liquid Glass / P3R，严格零硬编码色值） */
[data-surface-style="paper"] .pr-hero,
[data-surface-style="paper"] .pr-panel,
[data-surface-style="paper"] .pr-layer-card {
  border-color: var(--border-default);
}
[data-surface-style="liquid-glass"] .pr-hero,
[data-surface-style="liquid-glass"] .pr-panel,
[data-surface-style="liquid-glass"] .pr-layer-card {
  backdrop-filter: blur(var(--glass-blur-px, 16px)) saturate(var(--glass-saturate-pct, 148%));
  -webkit-backdrop-filter: blur(var(--glass-blur-px, 16px)) saturate(var(--glass-saturate-pct, 148%));
}
[data-theme^="p3r-"] .pr-hero,
[data-theme^="p3r-"] .pr-panel,
[data-surface-style="p3r-reload"] .pr-hero,
[data-surface-style="p3r-reload"] .pr-panel {
  border-radius: 2px;
  border-left: 3px solid var(--accent, var(--accent-ice));
}

/* 窄屏响应 */
@media (max-width: 1080px) {
  .pr-strip {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
}
@media (max-width: 820px) {
  .pr-grid {
    grid-template-columns: 1fr;
  }
  .pr-strip {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .pr-kpi-row {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}

/* 降低动效与禅意降级 */
@media (prefers-reduced-motion: reduce) {
  .pr-root *,
  .pr-root *::before,
  .pr-root *::after {
    animation-duration: 0.01ms !important;
    animation-iteration-count: 1 !important;
    transition-duration: 90ms !important;
    transform: none !important;
  }
}
[data-motion="reduced"] .pr-root *,
[data-motion="zen"] .pr-root * {
  animation-duration: 0.01ms !important;
  animation-iteration-count: 1 !important;
  transition-duration: 90ms !important;
  transform: none !important;
}
`;
  doc.head.appendChild(style);
}

function shouldFallbackToLegacy(res) {
  if (!res || typeof res !== 'object') return false;
  if (res.status === 404 || res.status === 501 || res.status === 405) return true;
  return Boolean(res.legacyFallback);
}

function classifySubResponse(res, fallbackLabel) {
  if (!res || typeof res !== 'object') {
    return { kind: 'error', error: `${fallbackLabel}未返回有效对象` };
  }
  if (res.status === 404 || res.status === 501 || res.status === 405) {
    return { kind: 'unmounted', error: '' };
  }
  if (res.ok === false) {
    return {
      kind: 'error',
      error: String(res.error || (res.status ? `HTTP ${res.status}` : `${fallbackLabel}读取失败`)),
    };
  }
  return { kind: 'ok', data: res };
}

function renderEmptyOrSourceNotice(doc, sourceInfo, emptyText, unmountedText, errorPrefix) {
  const st = sourceInfo && sourceInfo.state ? sourceInfo.state : 'empty';
  if (st === 'error') {
    return el(doc, 'div', {
      className: 'pr-empty',
      dataset: { sourceState: 'error' },
      text: `${errorPrefix}：${sourceInfo.error || '请求失败'}（不可视为“空队列”）`,
    });
  }
  if (st === 'unmounted') {
    return el(doc, 'div', {
      className: 'pr-empty',
      dataset: { sourceState: 'unmounted' },
      text: unmountedText,
    });
  }
  return el(doc, 'div', {
    className: 'pr-empty',
    dataset: { sourceState: st },
    text: emptyText,
  });
}

/**
 * 挂载「灵犀 · 原生事件与外联中心」面板。
 * 支持同步拉取 `/api/presence/status` + `/api/presence/events` + `/api/presence/outbox` + Waker + Ask，
 * 在对接旧版 Core (404/501) 时优雅降级为 `/api/aurabot` 只读兼容视图，并在部分接口失败时诚实告警。
 */
export function mountPresenceCenter(container, options = {}) {
  const doc = resolveDoc(container, options);
  if (!container || !doc) {
    throw new Error('mountPresenceCenter requires a valid container and document');
  }
  injectPresenceStyles(doc);

  const apiGet = typeof options.apiGet === 'function' ? options.apiGet : defaultApiGet;
  const apiPost = typeof options.apiPost === 'function' ? options.apiPost : defaultApiPost;
  const apiPut = typeof options.apiPut === 'function'
    ? options.apiPut
    : (url, body = {}, opts = {}) => defaultApiFetch(url, { ...opts, method: 'PUT', body });
  const statusUrl = options.statusUrl || '/api/presence/status';
  const configUrl = options.configUrl || '/api/presence/config';
  const migrateUrl = options.migrateUrl || '/api/presence/migrate';
  const leasesUrl = options.leasesUrl || '/api/presence/leases';
  const leaseReleaseUrl = options.leaseReleaseUrl || '/api/presence/leases/release';
  const eventsUrl = options.eventsUrl || '/api/presence/events';
  const outboxUrl = options.outboxUrl || '/api/presence/outbox';
  const outboxDispatchUrl = options.outboxDispatchUrl || '/api/presence/outbox/dispatch';
  const proposalsUrl = options.proposalsUrl || '/api/presence/proposals';
  const companionEvalUrl = options.companionEvalUrl || '/api/presence/companion/evaluate';
  const legacyStatusUrl = options.legacyStatusUrl || '/api/aurabot';
  const wakerUrl = options.wakerUrl || '/api/waker';
  const askUrl = options.askUrl || '/api/questions';
  const onWakerDecision = typeof options.onWakerDecision === 'function' ? options.onWakerDecision : null;
  const nowFn = typeof options.now === 'function' ? options.now : () => Date.now();
  const staleThresholdMs = Number(options.staleThresholdMs) > 0 ? Number(options.staleThresholdMs) : 120_000;

  let destroyed = false;
  let loading = false;
  let currentModel = null;
  let feedbackText = '';
  let feedbackTone = 'info';
  let configState = { status: 'unloaded', exists: false, data: null, draftText: '', error: '' };
  let leasesDetail = { status: 'unloaded', items: [], error: '' };
  let proposalsState = { status: 'unloaded', items: [], error: '' };
  let migrateResult = null;
  let dispatchForm = { channelId: 'onebot:default', chatId: '', action: 'send_message', content: '', runtime: 'core', instanceId: '', leaseEpoch: '', leaseHandle: '' };
  let dispatchResult = null;
  let companionForm = { channelId: 'onebot:default', targetId: '', moodValue: '0.5', intentHints: '' };
  let companionResult = null;
  let webhookDiagChannel = 'onebot:default';
  let busyAction = '';

  const root = el(doc, 'section', {
    className: 'pr-root',
    attrs: { 'aria-label': PRESENCE_BRAND_TITLE },
    dataset: { component: 'presence-center' },
  });
  clearNode(container);
  container.appendChild(root);

  function render() {
    if (destroyed) return;
    clearNode(root);

    const model = currentModel || normalizePresenceStatus(null, { nowMs: nowFn(), staleThresholdMs });
    const layers = summarizeSixLayerHealth(model);

    // 1. 顶部主控条（品牌标题 + 6态徽章 + 通道租约徽章 + 刷新按钮）
    const badges = [
      el(doc, 'span', {
        className: 'pr-badge',
        dataset: { tone: model.meta.tone, role: 'presence-state', state: model.state },
        text: `${model.meta.icon} ${model.meta.label} (${model.state})`,
      }),
    ];
    if (model.legacyFallback) {
      badges.push(el(doc, 'span', {
        className: 'pr-badge',
        dataset: { tone: 'warn', role: 'legacy-badge' },
        text: `⚠ ${LEGACY_FALLBACK_LABEL}`,
      }));
    }
    if (model.dryRun) {
      badges.push(el(doc, 'span', {
        className: 'pr-badge',
        dataset: { tone: 'info', role: 'dry-run-badge' },
        text: '演练模式 (dryRun)',
      }));
    }
    for (const lease of model.leases) {
      const leaseText = lease.conflict
        ? `租约冲突 · ${lease.channelId} · ${lease.ownerLabel}`
        : `租约 · ${lease.channelId} · ${lease.ownerLabel}${lease.leaseEpoch > 0 ? ` #${lease.leaseEpoch}` : ''}`;
      badges.push(el(doc, 'span', {
        className: 'pr-badge',
        dataset: {
          tone: lease.tone,
          role: 'lease-badge',
          channelId: lease.channelId,
          leaseOwner: lease.owner,
          leaseState: lease.state,
        },
        text: leaseText,
      }));
    }

    const refreshBtn = el(doc, 'button', {
      className: 'pr-btn',
      type: 'button',
      disabled: loading,
      dataset: { action: 'refresh' },
      text: loading ? '刷新中…' : '刷新状态',
      on: {
        click: () => {
          void refresh();
        },
      },
    });

    const checkedMeta = model.checkedAt ? ` · 检查时间：${formatSafeTimestamp(model.checkedAt)}` : '';
    const hero = el(doc, 'div', { className: 'pr-hero' }, [
      el(doc, 'div', { className: 'pr-hero-top' }, [
        el(doc, 'div', {}, [
          el(doc, 'h2', { className: 'pr-title', text: PRESENCE_BRAND_TITLE }),
          el(doc, 'p', {
            className: 'pr-sub',
            text: `单一真相源 · 通道单租约守卫 · 诚实出站回执${model.gateway ? ` · 网关：${model.gateway}` : ''}${checkedMeta}`,
          }),
        ]),
        refreshBtn,
      ]),
      el(doc, 'div', { className: 'pr-badges' }, badges),
      el(doc, 'div', {
        className: 'pr-item-note',
        dataset: { role: 'status-reason' },
        text: model.reason,
      }),
    ]);
    root.appendChild(hero);

    // 兼容视图 / 部分子接口读取失败 / 严重错误 / 操作反馈横幅
    if (model.legacyFallback) {
      root.appendChild(el(doc, 'div', {
        className: 'pr-banner',
        dataset: { tone: 'warn', role: 'legacy-banner' },
        text: `${LEGACY_FALLBACK_LABEL}：当前 Core 尚未暴露 /api/presence/status，已自动回退至只读 /api/aurabot 快照；不伪造在线或送达状态。`,
      }));
    }
    if (model.partialFailures.length > 0) {
      const detail = model.partialFailures.map((f) => `${f.label}（${f.error}）`).join('；');
      root.appendChild(el(doc, 'div', {
        className: 'pr-banner',
        dataset: { tone: 'warn', role: 'partial-failure-banner' },
        text: `部分数据源刷新失败（未粉饰为成功或空队列）：${detail}`,
      }));
    }
    if (model.state === 'error' && model.error) {
      root.appendChild(el(doc, 'div', {
        className: 'pr-banner',
        dataset: { tone: 'err', role: 'error-banner' },
        text: `运行异常：${model.error}`,
      }));
    }
    if (feedbackText) {
      root.appendChild(el(doc, 'div', {
        className: 'pr-banner',
        dataset: { tone: feedbackTone, role: 'feedback-banner' },
        text: feedbackText,
      }));
    }

    // 2. 六层联动健康条（ECHO / Cognitive / Presence / Harness / Federation / UI）
    const strip = el(doc, 'div', {
      className: 'pr-strip',
      dataset: { role: 'six-layer-strip' },
    }, layers.map((layer) => el(doc, 'div', {
      className: 'pr-layer-card',
      dataset: { layer: layer.id, tone: layer.tone },
    }, [
      el(doc, 'div', { className: 'pr-layer-head' }, [
        el(doc, 'span', { text: `${layer.index} ${layer.name}` }),
        el(doc, 'span', {
          className: 'pr-badge',
          dataset: { tone: layer.tone },
          text: layer.badgeLabel,
        }),
      ]),
      el(doc, 'div', { className: 'pr-layer-detail', text: layer.detail }),
    ])));
    root.appendChild(strip);

    // 3. 业务面板网格：通道单租约 / Outbox 投递账本 / Waker 审批队列 / Ask 待答问题 / 最近事件元数据
    const grid = el(doc, 'div', { className: 'pr-grid' });

    // 3A. 通道单租约守卫面板
    const leaseItems = model.leases.map((lease) => el(doc, 'div', {
      className: 'pr-item',
      dataset: { role: 'lease-item', channelId: lease.channelId, leaseState: lease.state },
    }, [
      el(doc, 'div', { className: 'pr-item-top' }, [
        el(doc, 'span', { className: 'pr-item-title', text: lease.channelId }),
        el(doc, 'span', {
          className: 'pr-badge',
          dataset: { tone: lease.tone },
          text: `${lease.ownerLabel} (${lease.state})`,
        }),
      ]),
      el(doc, 'div', {
        className: 'pr-item-meta',
        text: `runtime=${lease.runtime} · state=${lease.state} · epoch=${lease.leaseEpoch} · expires=${lease.expiresAtMs ? formatSafeTimestamp(lease.expiresAtMs) : '未签发'}`,
      }),
      lease.blockReason
        ? el(doc, 'div', {
          className: 'pr-item-note',
          text: `门禁原因：${lease.blockReason}`,
        })
        : null,
    ]));

    grid.appendChild(el(doc, 'div', {
      className: 'pr-panel',
      dataset: { panel: 'leases' },
    }, [
      el(doc, 'div', { className: 'pr-panel-head' }, [
        el(doc, 'h3', { className: 'pr-panel-title', text: '通道入站单租约' }),
        el(doc, 'span', { className: 'pr-panel-sub', text: '防双消费者争抢同一网关' }),
      ]),
      el(doc, 'div', { className: 'pr-list' }, leaseItems),
    ]));

    // 3B. Outbox 投递账本面板（严格区分 queued / sent / unconfirmed / failed）
    const outboxKpis = el(doc, 'div', {
      className: 'pr-kpi-row',
      dataset: { role: 'outbox-kpis' },
    }, [
      el(doc, 'div', { className: 'pr-kpi', dataset: { outboxState: 'queued' } }, [
        el(doc, 'div', { className: 'pr-kpi-k', text: '已排队（未送达）' }),
        el(doc, 'div', { className: 'pr-kpi-v', text: String(model.outbox.counts.queued) }),
      ]),
      el(doc, 'div', { className: 'pr-kpi', dataset: { outboxState: 'sent' } }, [
        el(doc, 'div', { className: 'pr-kpi-k', text: '已送达（确认）' }),
        el(doc, 'div', { className: 'pr-kpi-v', text: String(model.outbox.counts.sent) }),
      ]),
      el(doc, 'div', { className: 'pr-kpi', dataset: { outboxState: 'unconfirmed' } }, [
        el(doc, 'div', { className: 'pr-kpi-k', text: '结果未确认' }),
        el(doc, 'div', { className: 'pr-kpi-v', text: String(model.outbox.counts.unconfirmed) }),
      ]),
      el(doc, 'div', { className: 'pr-kpi', dataset: { outboxState: 'failed' } }, [
        el(doc, 'div', { className: 'pr-kpi-k', text: '发送失败' }),
        el(doc, 'div', { className: 'pr-kpi-v', text: String(model.outbox.counts.failed) }),
      ]),
    ]);

    const outboxListChildren = model.outbox.items.length > 0
      ? model.outbox.items.map((item) => el(doc, 'div', {
        className: 'pr-item',
        dataset: {
          role: 'outbox-item',
          outboxState: item.state,
          delivered: String(item.delivered),
        },
      }, [
        el(doc, 'div', { className: 'pr-item-top' }, [
          el(doc, 'span', { className: 'pr-item-title', text: `${item.action} → ${item.chatId}` }),
          el(doc, 'span', {
            className: 'pr-badge',
            dataset: { tone: item.stateMeta.tone },
            text: `${item.stateMeta.icon} ${item.stateMeta.label}`,
          }),
        ]),
        el(doc, 'div', {
          className: 'pr-item-meta',
          text: `id=${item.id} · delivered=${item.delivered ? 'true' : 'false'} · time=${formatSafeTimestamp(item.at)}`,
        }),
        el(doc, 'div', {
          className: 'pr-item-note',
          text: item.note || item.stateMeta.detail,
        }),
      ]))
      : [
        renderEmptyOrSourceNotice(
          doc,
          model.sources.outbox,
          '暂无近期出站记录（排队记录绝不标示为已送达）',
          'Outbox 明细端点尚未挂载接入（当前仅显示状态摘要）',
          'Outbox 出站账本读取失败',
        ),
      ];

    grid.appendChild(el(doc, 'div', {
      className: 'pr-panel',
      dataset: { panel: 'outbox', sourceState: model.sources.outbox.state },
    }, [
      el(doc, 'div', { className: 'pr-panel-head' }, [
        el(doc, 'h3', { className: 'pr-panel-title', text: 'Outbox 出站投递账本' }),
        el(doc, 'span', { className: 'pr-panel-sub', text: '唯一出站回执 · queued ≠ delivered' }),
      ]),
      outboxKpis,
      el(doc, 'div', { className: 'pr-list' }, outboxListChildren),
    ]));

    // 3C. Waker 待审唤醒队列面板
    const wakerListChildren = model.waker.pending.length > 0
      ? model.waker.pending.map((item, idx) => {
        const key = String((item && item.key) || `waker-${idx + 1}`);
        const title = String((item && item.title) || '未命名唤醒候选');
        const from = String((item && item.from) || 'unknown');
        const charterCode = String((item && item.charter) || 'unchecked').toLowerCase();
        const charterMeta = WAKER_CHARTER_META[charterCode] || WAKER_CHARTER_META.unchecked;
        const note = String((item && (item.note || item.charterNote)) || '').trim();

        const actions = [];
        if (!model.legacyFallback) {
          actions.push(el(doc, 'button', {
            className: 'pr-btn',
            type: 'button',
            dataset: { action: 'waker-approve', key },
            text: '批准唤醒',
            on: { click: () => void handleWakerAction(key, 'approve') },
          }));
          actions.push(el(doc, 'button', {
            className: 'pr-btn',
            type: 'button',
            dataset: { action: 'waker-reject', key },
            text: '驳回',
            on: { click: () => void handleWakerAction(key, 'reject') },
          }));
        }

        return el(doc, 'div', {
          className: 'pr-item',
          dataset: { role: 'waker-item', key },
        }, [
          el(doc, 'div', { className: 'pr-item-top' }, [
            el(doc, 'span', { className: 'pr-item-title', text: title }),
            el(doc, 'span', {
              className: 'pr-badge',
              dataset: { tone: charterMeta.tone },
              text: charterMeta.label,
            }),
          ]),
          el(doc, 'div', {
            className: 'pr-item-meta',
            text: `key=${key} · from=${from} · stage=${String((item && item.stage) || 'woken')}`,
          }),
          note ? el(doc, 'div', { className: 'pr-item-note', text: note }) : null,
          actions.length > 0 ? el(doc, 'div', { className: 'pr-item-actions' }, actions) : null,
        ]);
      })
      : [
        renderEmptyOrSourceNotice(
          doc,
          model.sources.waker,
          '当前无待审批的 Waker 唤醒候选',
          'Waker 审批接口尚未挂载接入',
          'Waker 审批队列读取失败',
        ),
      ];

    grid.appendChild(el(doc, 'div', {
      className: 'pr-panel',
      dataset: { panel: 'waker', sourceState: model.sources.waker.state },
    }, [
      el(doc, 'div', { className: 'pr-panel-head' }, [
        el(doc, 'h3', { className: 'pr-panel-title', text: 'Waker 唤醒审批队列' }),
        el(doc, 'span', {
          className: 'pr-badge',
          dataset: {
            tone: model.sources.waker.state === 'error'
              ? 'err'
              : model.waker.pending.length > 0
                ? 'warn'
                : 'muted',
          },
          text: model.sources.waker.state === 'error' ? '读取失败' : `待审 ${model.waker.pending.length}`,
        }),
      ]),
      el(doc, 'div', { className: 'pr-list' }, wakerListChildren),
    ]));

    // 3D. Ask 待答问题面板（与 Waker 明确分治）
    const askListChildren = model.ask.pending.length > 0
      ? model.ask.pending.map((item, idx) => {
        const id = String((item && (item.id || item.questionId || item.askId)) || `ask-${idx + 1}`);
        const question = String((item && (item.question || item.text || item.prompt || item.title)) || '等待人类补充决策');
        const from = String((item && (item.from || item.source || item.sessionId)) || 'core');
        const ctx = String((item && (item.context || item.note)) || '').trim();
        return el(doc, 'div', {
          className: 'pr-item',
          dataset: { role: 'ask-item', askId: id },
        }, [
          el(doc, 'div', { className: 'pr-item-top' }, [
            el(doc, 'span', { className: 'pr-item-title', text: question }),
            el(doc, 'span', {
              className: 'pr-badge',
              dataset: { tone: 'warn' },
              text: '待人工回答',
            }),
          ]),
          el(doc, 'div', {
            className: 'pr-item-meta',
            text: `id=${id} · from=${from} · time=${formatSafeTimestamp(item && (item.createdAt || item.t))}`,
          }),
          ctx ? el(doc, 'div', { className: 'pr-item-note', text: ctx }) : null,
        ]);
      })
      : [
        renderEmptyOrSourceNotice(
          doc,
          model.sources.ask,
          '当前无等待人类回答的 Ask 问题',
          'Ask 问题端点尚未挂载接入（非“无待答问题”）',
          'Ask 待答问题读取失败',
        ),
      ];

    grid.appendChild(el(doc, 'div', {
      className: 'pr-panel',
      dataset: { panel: 'ask', sourceState: model.sources.ask.state },
    }, [
      el(doc, 'div', { className: 'pr-panel-head' }, [
        el(doc, 'h3', { className: 'pr-panel-title', text: 'Ask 人工补充问题' }),
        el(doc, 'span', {
          className: 'pr-badge',
          dataset: {
            tone: model.sources.ask.state === 'error'
              ? 'err'
              : model.sources.ask.state === 'unmounted'
                ? 'muted'
                : model.ask.pending.length > 0
                  ? 'warn'
                  : 'muted',
          },
          text: model.sources.ask.state === 'error'
            ? '读取失败'
            : model.sources.ask.state === 'unmounted'
              ? '未接入'
              : `待答 ${model.ask.pending.length}`,
        }),
      ]),
      el(doc, 'div', { className: 'pr-list' }, askListChildren),
    ]));

    root.appendChild(grid);

    // 4. 最近事件元数据面板（只展元数据，不泄正文）
    const eventListChildren = model.events.items.length > 0
      ? model.events.items.slice(0, 10).map((ev, idx) => {
        const eid = String((ev && (ev.eventId || ev.event_id || ev.id)) || `ev-${idx + 1}`);
        const ch = String((ev && (ev.channelId || ev.channel_id || ev.source)) || '—');
        const etype = String((ev && (ev.eventType || ev.event_type || ev.type)) || 'event');
        const domain = String((ev && (ev.domain || ev.privacyClass || ev.privacy_class)) || 'isolated');
        const ts = ev && (ev.receivedAt || ev.received_at || ev.createdAt || ev.created_at);
        return el(doc, 'div', {
          className: 'pr-item',
          dataset: { role: 'event-item', eventId: eid },
        }, [
          el(doc, 'div', { className: 'pr-item-top' }, [
            el(doc, 'span', { className: 'pr-item-title', text: `${etype} · ${ch}` }),
            el(doc, 'span', {
              className: 'pr-badge',
              dataset: { tone: 'info' },
              text: domain,
            }),
          ]),
          el(doc, 'div', {
            className: 'pr-item-meta',
            text: `eventId=${eid} · received=${formatSafeTimestamp(ts)}`,
          }),
        ]);
      })
      : [
        renderEmptyOrSourceNotice(
          doc,
          model.sources.events,
          `暂无近期事件元数据（累计 ${model.events.total}）`,
          '事件流端点 /api/presence/events 尚未挂载接入',
          '事件流读取失败',
        ),
      ];

    root.appendChild(el(doc, 'div', {
      className: 'pr-panel',
      dataset: { panel: 'events', sourceState: model.sources.events.state },
    }, [
      el(doc, 'div', { className: 'pr-panel-head' }, [
        el(doc, 'h3', { className: 'pr-panel-title', text: '最近入站事件元数据' }),
        el(doc, 'span', {
          className: 'pr-badge',
          dataset: { tone: model.sources.events.state === 'error' ? 'err' : 'info' },
          text: model.sources.events.state === 'error'
            ? '读取失败'
            : `近期 ${model.events.recentCount}`,
        }),
      ]),
      el(doc, 'div', { className: 'pr-list' }, eventListChildren),
    ]));

    // 5. 控制面进阶工具（覆盖其余全部 12 条 /api/presence/* 路由，零裸色值与纯 textContent 渲染）
    const advGrid = el(doc, 'div', {
      className: 'pr-grid',
      dataset: { role: 'presence-control-plane' },
    });

    // 5A. 配置读写（GET/PUT /api/presence/config）+ 旧版迁移（POST /api/presence/migrate）
    const cfgTone = configState.status === 'ready' ? 'ok' : (configState.status === 'error' ? 'err' : 'muted');
    const cfgLabel = configState.status === 'ready' ? (configState.exists ? '已加载' : '默认未落盘')
      : (configState.status === 'error' ? '读取失败' : '未加载');
    const cfgTextarea = el(doc, 'textarea', {
      className: 'as-textarea as-mono',
      attrs: { rows: '5', 'aria-label': '灵犀配置 JSON', placeholder: '{"enabled": true}' },
      dataset: { role: 'presence-config-editor' },
    });
    cfgTextarea.value = configState.draftText || '';
    cfgTextarea.addEventListener('input', () => { configState.draftText = cfgTextarea.value; });

    advGrid.appendChild(el(doc, 'div', {
      className: 'pr-panel',
      dataset: { panel: 'presence-config' },
    }, [
      el(doc, 'div', { className: 'pr-panel-head' }, [
        el(doc, 'h3', { className: 'pr-panel-title', text: '灵犀配置与旧版迁移' }),
        el(doc, 'span', { className: 'pr-badge', dataset: { tone: cfgTone }, text: cfgLabel }),
      ]),
      el(doc, 'div', { className: 'pr-item-meta', text: 'GET/PUT /api/presence/config · POST /api/presence/migrate' }),
      cfgTextarea,
      configState.error ? el(doc, 'div', { className: 'pr-item-note', text: `配置错误：${configState.error}` }) : null,
      el(doc, 'div', { className: 'pr-item-actions' }, [
        el(doc, 'button', {
          className: 'pr-btn', type: 'button', disabled: busyAction === 'cfg-load',
          dataset: { action: 'config-load' }, text: busyAction === 'cfg-load' ? '读取中…' : '读取配置',
          on: { click: () => void loadPresenceConfig() },
        }),
        el(doc, 'button', {
          className: 'pr-btn', type: 'button', disabled: busyAction === 'cfg-save',
          dataset: { action: 'config-save' }, text: busyAction === 'cfg-save' ? '保存中…' : '保存配置 (PUT)',
          on: { click: () => void savePresenceConfig() },
        }),
        el(doc, 'button', {
          className: 'pr-btn', type: 'button', disabled: busyAction === 'migrate',
          dataset: { action: 'migrate-legacy' }, text: '迁移旧版 AuraBot 配置',
          on: { click: () => void runPresenceMigrate('migrate') },
        }),
        el(doc, 'button', {
          className: 'pr-btn', type: 'button', disabled: busyAction === 'migrate-rollback',
          dataset: { action: 'migrate-rollback' }, text: '回滚迁移',
          on: { click: () => void runPresenceMigrate('rollback') },
        }),
      ]),
      migrateResult ? el(doc, 'div', {
        className: 'pr-item-note',
        dataset: { role: 'migrate-result' },
        text: `迁移回执：ok=${String(Boolean(migrateResult.ok))} · migrated=${String(Boolean(migrateResult.migrated))} · ${migrateResult.reason || migrateResult.error || migrateResult.code || 'done'}`,
      }) : null,
    ]));

    // 5B. 租约列表与释放（GET /api/presence/leases · POST /api/presence/leases/release）
    const leaseDetailChildren = leasesDetail.items.length > 0
      ? leasesDetail.items.map((ls, idx) => {
        const chId = String((ls && (ls.channelId || ls.channel_id)) || `ch-${idx + 1}`);
        const rt = String((ls && ls.runtime) || 'unknown');
        const inst = String((ls && ls.instanceId) || '');
        const ep = Number((ls && ls.leaseEpoch) || 0);
        return el(doc, 'div', {
          className: 'pr-item',
          dataset: { role: 'lease-detail-item', channelId: chId },
        }, [
          el(doc, 'div', { className: 'pr-item-top' }, [
            el(doc, 'span', { className: 'pr-item-title', text: `${chId} · ${rt}` }),
            el(doc, 'span', { className: 'pr-badge', dataset: { tone: ls && ls.expired ? 'warn' : 'ok' }, text: `epoch #${ep}` }),
          ]),
          el(doc, 'div', { className: 'pr-item-meta', text: `instance=${inst || '—'} · expiresAt=${formatSafeTimestamp(ls && ls.expiresAt)}` }),
          el(doc, 'div', { className: 'pr-item-actions' }, [
            el(doc, 'button', {
              className: 'pr-btn', type: 'button',
              dataset: { action: 'lease-release', channelId: chId },
              text: '释放此租约 (release)',
              on: { click: () => void releaseLease({ channelId: chId, runtime: rt, instanceId: inst, leaseEpoch: ep }) },
            }),
          ]),
        ]);
      })
      : [el(doc, 'div', {
        className: 'pr-empty',
        dataset: { sourceState: leasesDetail.status === 'error' ? 'error' : 'empty' },
        text: leasesDetail.status === 'error' ? `租约读取失败：${leasesDetail.error}`
          : (leasesDetail.status === 'unloaded' ? '未加载租约明细（点击「读取租约」查询）' : '当前无活跃通道租约（TrueZero）'),
      })];

    advGrid.appendChild(el(doc, 'div', {
      className: 'pr-panel',
      dataset: { panel: 'presence-leases-admin' },
    }, [
      el(doc, 'div', { className: 'pr-panel-head' }, [
        el(doc, 'h3', { className: 'pr-panel-title', text: '租约明细与手动释放' }),
        el(doc, 'button', {
          className: 'pr-btn', type: 'button', disabled: busyAction === 'leases-load',
          dataset: { action: 'leases-load' }, text: busyAction === 'leases-load' ? '读取中…' : '读取租约',
          on: { click: () => void loadLeasesDetail() },
        }),
      ]),
      el(doc, 'div', { className: 'pr-item-meta', text: 'GET /api/presence/leases · POST /api/presence/leases/release' }),
      el(doc, 'div', { className: 'pr-list' }, leaseDetailChildren),
    ]));

    // 5C. 提案队列与双闸审批（GET /api/presence/proposals · POST /api/presence/proposals/:id/approve）
    const proposalChildren = proposalsState.items.length > 0
      ? proposalsState.items.map((pr, idx) => {
        const pid = String((pr && (pr.id || pr.proposalId)) || `prop-${idx + 1}`);
        const statusTxt = String((pr && pr.status) || 'pending');
        const approved = statusTxt === 'approved' || statusTxt === 'dispatched';
        return el(doc, 'div', {
          className: 'pr-item',
          dataset: { role: 'proposal-item', proposalId: pid },
        }, [
          el(doc, 'div', { className: 'pr-item-top' }, [
            el(doc, 'span', { className: 'pr-item-title', text: String((pr && (pr.summary || pr.title)) || pid) }),
            el(doc, 'span', { className: 'pr-badge', dataset: { tone: approved ? 'ok' : 'warn' }, text: statusTxt }),
          ]),
          el(doc, 'div', { className: 'pr-item-meta', text: `id=${pid} · channel=${String((pr && pr.channelId) || '—')}` }),
          !approved ? el(doc, 'div', { className: 'pr-item-actions' }, [
            el(doc, 'button', {
              className: 'pr-btn', type: 'button',
              dataset: { action: 'proposal-approve', proposalId: pid },
              text: '双闸审批并派发',
              on: { click: () => void approveProposal(pid) },
            }),
          ]) : null,
        ]);
      })
      : [el(doc, 'div', {
        className: 'pr-empty',
        dataset: { sourceState: proposalsState.status === 'error' ? 'error' : 'empty' },
        text: proposalsState.status === 'error' ? `提案读取失败：${proposalsState.error}`
          : (proposalsState.status === 'unloaded' ? '未加载提案列表（点击「读取提案」查询）' : '当前无待审提案（Empty）'),
      })];

    advGrid.appendChild(el(doc, 'div', {
      className: 'pr-panel',
      dataset: { panel: 'presence-proposals' },
    }, [
      el(doc, 'div', { className: 'pr-panel-head' }, [
        el(doc, 'h3', { className: 'pr-panel-title', text: '外联提案双闸审批' }),
        el(doc, 'button', {
          className: 'pr-btn', type: 'button', disabled: busyAction === 'proposals-load',
          dataset: { action: 'proposals-load' }, text: busyAction === 'proposals-load' ? '读取中…' : '读取提案',
          on: { click: () => void loadProposals() },
        }),
      ]),
      el(doc, 'div', { className: 'pr-item-meta', text: 'GET /api/presence/proposals · POST /api/presence/proposals/:id/approve' }),
      el(doc, 'div', { className: 'pr-list' }, proposalChildren),
    ]));

    // 5D. Outbox 受控派发 · 陪伴意图评估 · Webhook 验签诊断
    const mkInput = (labelText, value, onInput, placeholder = '') => {
      const inp = el(doc, 'input', {
        className: 'as-input as-mono',
        attrs: { type: 'text', placeholder, 'aria-label': labelText },
      });
      inp.value = value;
      inp.addEventListener('input', () => onInput(inp.value));
      return el(doc, 'label', { className: 'pr-item-meta' }, [
        el(doc, 'span', { text: labelText }),
        inp,
      ]);
    };

    advGrid.appendChild(el(doc, 'div', {
      className: 'pr-panel',
      dataset: { panel: 'presence-dispatch-diagnostics' },
    }, [
      el(doc, 'div', { className: 'pr-panel-head' }, [
        el(doc, 'h3', { className: 'pr-panel-title', text: 'Outbox 派发 · 陪伴评估 · Webhook 诊断' }),
        el(doc, 'span', { className: 'pr-badge', dataset: { tone: 'info' }, text: '受控诊断' }),
      ]),
      el(doc, 'div', { className: 'pr-item-meta', text: 'POST /api/presence/outbox/dispatch' }),
      mkInput('通道 ID', dispatchForm.channelId, (v) => { dispatchForm.channelId = v; }, 'onebot:default'),
      mkInput('目标 chatId', dispatchForm.chatId, (v) => { dispatchForm.chatId = v; }, 'private:10001'),
      mkInput('内容 content', dispatchForm.content, (v) => { dispatchForm.content = v; }, '诊断测试消息'),
      mkInput('租约 epoch / handle', dispatchForm.leaseEpoch, (v) => { dispatchForm.leaseEpoch = v; }, '可选正整数'),
      el(doc, 'div', { className: 'pr-item-actions' }, [
        el(doc, 'button', {
          className: 'pr-btn', type: 'button', disabled: busyAction === 'dispatch',
          dataset: { action: 'outbox-dispatch' }, text: busyAction === 'dispatch' ? '派发中…' : '受控派发 (dispatch)',
          on: { click: () => void submitOutboxDispatch() },
        }),
        el(doc, 'button', {
          className: 'pr-btn', type: 'button', disabled: busyAction === 'companion-eval',
          dataset: { action: 'companion-evaluate' }, text: busyAction === 'companion-eval' ? '评估中…' : '只读陪伴评估 (evaluate)',
          on: { click: () => void runCompanionEvaluate() },
        }),
      ]),
      dispatchResult ? el(doc, 'div', {
        className: 'pr-item-note',
        dataset: { role: 'dispatch-result' },
        text: `Outbox 回执：state=${String(dispatchResult.state || dispatchResult.code || 'unknown')} · delivered=${String(Boolean(dispatchResult.delivered))} · ${dispatchResult.error || dispatchResult.commandId || ''}`,
      }) : null,
      companionResult ? el(doc, 'div', {
        className: 'pr-item-note',
        dataset: { role: 'companion-result' },
        text: `陪伴评估结果：${JSON.stringify(companionResult).slice(0, 320)}`,
      }) : null,
      el(doc, 'div', { className: 'pr-item', dataset: { role: 'webhook-diagnostics' } }, [
        el(doc, 'div', { className: 'pr-item-top' }, [
          el(doc, 'span', { className: 'pr-item-title', text: 'Webhook 入站验签契约诊断' }),
          el(doc, 'span', { className: 'pr-badge', dataset: { tone: 'ok' }, text: 'HMAC-SHA256 + 防重放' }),
        ]),
        mkInput('Webhook 通道', webhookDiagChannel, (v) => { webhookDiagChannel = v; }, 'onebot:default'),
        el(doc, 'div', {
          className: 'pr-item-meta',
          text: `端点：POST /api/presence/webhook/${encodeURIComponent(webhookDiagChannel || 'default')} · 强制校验 HMAC-SHA256 签名、时间窗与 nonce 去重（零明文密钥回显）`,
        }),
      ]),
    ]));

    root.appendChild(advGrid);
  }

  async function loadPresenceConfig() {
    busyAction = 'cfg-load';
    render();
    try {
      const res = await apiGet(configUrl);
      if (res && res.ok !== false && isPlainObject(res.config)) {
        configState = {
          status: 'ready',
          exists: Boolean(res.exists),
          data: res.config,
          draftText: JSON.stringify(res.config, null, 2),
          error: '',
        };
        feedbackTone = 'info';
        feedbackText = '已加载灵犀规范配置（脱敏视图）';
      } else {
        configState = { ...configState, status: 'error', error: String((res && (res.error || res.code)) || '读取失败') };
      }
    } catch (err) {
      configState = { ...configState, status: 'error', error: String((err && err.message) || err) };
    } finally {
      busyAction = '';
      render();
    }
  }

  async function savePresenceConfig() {
    let parsed;
    try {
      parsed = JSON.parse(configState.draftText || '{}');
    } catch {
      feedbackTone = 'err';
      feedbackText = '配置 JSON 语法错误，未发送 PUT 请求';
      render();
      return;
    }
    busyAction = 'cfg-save';
    render();
    try {
      const res = await apiPut(configUrl, parsed);
      if (!res || res.ok === false) {
        feedbackTone = 'err';
        feedbackText = `保存灵犀配置失败：${String((res && (res.error || res.code)) || '未知错误')}`;
      } else {
        configState = {
          status: 'ready',
          exists: true,
          data: res.config || parsed,
          draftText: JSON.stringify(res.config || parsed, null, 2),
          error: '',
        };
        feedbackTone = 'info';
        feedbackText = '灵犀配置已保存（PUT /api/presence/config）';
        await refresh();
      }
    } catch (err) {
      feedbackTone = 'err';
      feedbackText = `保存灵犀配置异常：${String((err && err.message) || err)}`;
    } finally {
      busyAction = '';
      render();
    }
  }

  async function runPresenceMigrate(action = 'migrate') {
    busyAction = action === 'rollback' ? 'migrate-rollback' : 'migrate';
    render();
    try {
      const res = await apiPost(migrateUrl, action === 'rollback' ? { action: 'rollback' } : { action: 'migrate' });
      migrateResult = res || { ok: false, error: '无响应' };
      feedbackTone = res && res.ok ? 'info' : 'err';
      feedbackText = res && res.ok
        ? (action === 'rollback' ? '迁移回滚完成' : '旧版 AuraBot 配置迁移已完成')
        : `迁移操作失败：${String((res && (res.error || res.code)) || '未知错误')}`;
      if (res && res.config) {
        configState = {
          status: 'ready', exists: true, data: res.config,
          draftText: JSON.stringify(res.config, null, 2), error: '',
        };
      }
    } catch (err) {
      migrateResult = { ok: false, error: String((err && err.message) || err) };
      feedbackTone = 'err';
      feedbackText = `迁移请求异常：${migrateResult.error}`;
    } finally {
      busyAction = '';
      render();
    }
  }

  async function loadLeasesDetail() {
    busyAction = 'leases-load';
    render();
    try {
      const res = await apiGet(leasesUrl);
      if (res && res.ok !== false && Array.isArray(res.items)) {
        leasesDetail = { status: 'ready', items: res.items, error: '' };
      } else {
        leasesDetail = { status: 'error', items: [], error: String((res && (res.error || res.code)) || '读取失败') };
      }
    } catch (err) {
      leasesDetail = { status: 'error', items: [], error: String((err && err.message) || err) };
    } finally {
      busyAction = '';
      render();
    }
  }

  async function releaseLease(payload) {
    busyAction = 'lease-release';
    render();
    try {
      const res = await apiPost(leaseReleaseUrl, payload);
      feedbackTone = res && res.ok ? 'info' : 'err';
      feedbackText = res && res.ok
        ? `已释放租约 ${payload.channelId} #${payload.leaseEpoch}`
        : `释放租约失败：${String((res && (res.error || res.code)) || '未知错误')}`;
      await loadLeasesDetail();
    } catch (err) {
      feedbackTone = 'err';
      feedbackText = `释放租约异常：${String((err && err.message) || err)}`;
    } finally {
      busyAction = '';
      render();
    }
  }

  async function loadProposals() {
    busyAction = 'proposals-load';
    render();
    try {
      const res = await apiGet(proposalsUrl);
      if (res && res.ok !== false && Array.isArray(res.items)) {
        proposalsState = { status: 'ready', items: res.items, error: '' };
      } else {
        proposalsState = { status: 'error', items: [], error: String((res && (res.error || res.code)) || '读取失败') };
      }
    } catch (err) {
      proposalsState = { status: 'error', items: [], error: String((err && err.message) || err) };
    } finally {
      busyAction = '';
      render();
    }
  }

  async function approveProposal(proposalId) {
    busyAction = 'proposal-approve';
    render();
    try {
      const url = `${proposalsUrl}/${encodeURIComponent(proposalId)}/approve`;
      const res = await apiPost(url, {});
      feedbackTone = res && res.ok ? 'info' : 'err';
      feedbackText = res && res.ok
        ? `提案 ${proposalId} 已通过双闸审批（dispatched=${String(Boolean(res.dispatched))}）`
        : `提案审批被拒：${String((res && (res.error || res.code)) || '未知错误')}`;
      await loadProposals();
    } catch (err) {
      feedbackTone = 'err';
      feedbackText = `提案审批异常：${String((err && err.message) || err)}`;
    } finally {
      busyAction = '';
      render();
    }
  }

  async function submitOutboxDispatch() {
    busyAction = 'dispatch';
    render();
    try {
      const body = {
        channelId: dispatchForm.channelId.trim(),
        chatId: dispatchForm.chatId.trim(),
        action: dispatchForm.action.trim() || 'send_message',
        content: dispatchForm.content,
        runtime: dispatchForm.runtime.trim() || 'core',
        ...(dispatchForm.instanceId.trim() ? { instanceId: dispatchForm.instanceId.trim() } : {}),
        ...(dispatchForm.leaseEpoch.trim() ? { leaseEpoch: Number(dispatchForm.leaseEpoch.trim()) } : {}),
        ...(dispatchForm.leaseHandle.trim() ? { leaseHandle: dispatchForm.leaseHandle.trim() } : {}),
      };
      const res = await apiPost(outboxDispatchUrl, body);
      dispatchResult = res || { ok: false, state: 'failed', error: '无响应' };
      feedbackTone = dispatchResult.delivered ? 'info' : (dispatchResult.state === 'queued' ? 'warn' : 'err');
      feedbackText = `Outbox 派发回执：${String(dispatchResult.state || dispatchResult.code || 'failed')}（delivered=${String(Boolean(dispatchResult.delivered))}）`;
    } catch (err) {
      dispatchResult = { ok: false, state: 'failed', error: String((err && err.message) || err) };
      feedbackTone = 'err';
      feedbackText = `Outbox 派发异常：${dispatchResult.error}`;
    } finally {
      busyAction = '';
      render();
    }
  }

  async function runCompanionEvaluate() {
    busyAction = 'companion-eval';
    render();
    try {
      const res = await apiPost(companionEvalUrl, {
        channelId: companionForm.channelId.trim() || 'default',
        targetId: companionForm.targetId.trim(),
        mood: { value: Number(companionForm.moodValue) || 0.5 },
        intentHints: companionForm.intentHints.split(/[,，]+/).map((s) => s.trim()).filter(Boolean),
        consumeBudget: false,
      });
      companionResult = res || { ok: false, error: '无响应' };
      feedbackTone = res && res.ok !== false ? 'info' : 'err';
      feedbackText = res && res.ok !== false ? '已完成只读陪伴意图评估（未消耗发送预算）' : `陪伴评估失败：${String((res && (res.error || res.code)) || '未知')}`;
    } catch (err) {
      companionResult = { ok: false, error: String((err && err.message) || err) };
      feedbackTone = 'err';
      feedbackText = `陪伴评估异常：${companionResult.error}`;
    } finally {
      busyAction = '';
      render();
    }
  }

  async function handleWakerAction(key, decision) {
    if (destroyed) return;
    try {
      if (onWakerDecision) {
        await onWakerDecision({ key, decision });
      } else {
        const res = await apiPost('/api/waker/decide', { key, decision });
        if (!res || res.ok === false) {
          feedbackTone = 'err';
          feedbackText = `Waker 审批提交失败：${String((res && res.error) || '未知错误')}`;
          render();
          return;
        }
      }
      feedbackTone = 'info';
      feedbackText = `已提交 Waker 决策（${decision}）并触发状态刷新`;
      await refresh();
    } catch (err) {
      feedbackTone = 'err';
      feedbackText = `Waker 审批请求异常：${String((err && err.message) || err)}`;
      render();
    }
  }

  async function safeSubGet(url, label) {
    try {
      const res = await apiGet(url);
      return classifySubResponse(res, label);
    } catch (err) {
      return { kind: 'error', error: String((err && err.message) || err || `${label}请求异常`) };
    }
  }

  async function refresh() {
    if (destroyed) return null;
    loading = true;
    render();
    try {
      let primaryRes = null;
      if (options.initialData && !currentModel) {
        primaryRes = options.initialData;
      } else {
        primaryRes = await apiGet(statusUrl);
      }

      if (shouldFallbackToLegacy(primaryRes)) {
        const legacyRes = await apiGet(legacyStatusUrl);
        const wakerSub = await safeSubGet(wakerUrl, 'Waker 审批队列');
        const mergedLegacy = isPlainObject(legacyRes)
          ? { ...legacyRes }
          : { ok: false, error: '旧版 /api/aurabot 不可用' };
        const partialFailures = [];
        const sources = {
          events: { state: 'unmounted', error: '' },
          outbox: { state: 'unmounted', error: '' },
          ask: { state: 'unmounted', error: '' },
          waker: { state: 'unmounted', error: '' },
        };
        if (wakerSub.kind === 'ok') {
          mergedLegacy.waker = wakerSub.data;
          const cnt = Array.isArray(wakerSub.data.views && wakerSub.data.views.act)
            ? wakerSub.data.views.act.length
            : (Array.isArray(wakerSub.data.pending) ? wakerSub.data.pending.length : 0);
          sources.waker = { state: cnt > 0 ? 'ok' : 'empty', error: '' };
        } else if (wakerSub.kind === 'error') {
          sources.waker = { state: 'error', error: wakerSub.error };
          partialFailures.push({ source: 'waker', label: 'Waker 审批队列', error: wakerSub.error });
        }
        mergedLegacy.sources = sources;
        mergedLegacy.partialFailures = partialFailures;
        currentModel = normalizePresenceStatus(mergedLegacy, {
          nowMs: nowFn(),
          staleThresholdMs,
          legacyFallback: true,
        });
      } else {
        const merged = isPlainObject(primaryRes)
          ? { ...primaryRes }
          : { ok: false, state: 'error', error: '灵犀状态响应异常' };

        const partialFailures = Array.isArray(merged.partialFailures) ? [...merged.partialFailures] : [];
        const sources = {
          events: { state: 'unknown', error: '' },
          outbox: { state: 'unknown', error: '' },
          waker: { state: 'unknown', error: '' },
          ask: { state: 'unknown', error: '' },
        };

        // 主状态 HTTP 失败（例如 500/401/网络断开）绝不归为旧版兼容，诚实展示错误
        if (primaryRes && primaryRes.ok === false && !primaryRes.state) {
          merged.state = 'error';
          merged.error = String(primaryRes.error || (primaryRes.status ? `HTTP ${primaryRes.status}` : '灵犀状态请求失败'));
        }

        // P1-14：同步拉取 events / outbox / waker / ask，严格区分空队列、未接入与读取失败
        const needEvents = !(isPlainObject(merged.events) && Array.isArray(merged.events.items));
        const needOutbox = !(isPlainObject(merged.outbox) && Array.isArray(merged.outbox.items));
        const needWaker = !isPlainObject(merged.waker);
        const needAsk = !isPlainObject(merged.ask);

        const [evSub, obSub, wkSub, askSub] = await Promise.all([
          needEvents ? safeSubGet(eventsUrl, '事件流') : Promise.resolve({ kind: 'inline' }),
          needOutbox ? safeSubGet(outboxUrl, 'Outbox 出站账本') : Promise.resolve({ kind: 'inline' }),
          needWaker ? safeSubGet(wakerUrl, 'Waker 审批队列') : Promise.resolve({ kind: 'inline' }),
          needAsk ? safeSubGet(askUrl, 'Ask 问题队列') : Promise.resolve({ kind: 'inline' }),
        ]);

        if (evSub.kind === 'ok') {
          const items = Array.isArray(evSub.data.items) ? evSub.data.items : [];
          merged.events = {
            ...(isPlainObject(merged.events) ? merged.events : {}),
            items,
            total: evSub.data.total ?? items.length,
            recentCount: items.length,
          };
          sources.events = { state: items.length > 0 ? 'ok' : 'empty', error: '' };
        } else if (evSub.kind === 'unmounted') {
          sources.events = { state: 'unmounted', error: '' };
        } else if (evSub.kind === 'error') {
          sources.events = { state: 'error', error: evSub.error };
          partialFailures.push({ source: 'events', label: '事件流', error: evSub.error });
        } else {
          const cnt = Array.isArray(merged.events && merged.events.items) ? merged.events.items.length : 0;
          sources.events = { state: cnt > 0 ? 'ok' : 'empty', error: '' };
        }

        if (obSub.kind === 'ok') {
          const items = Array.isArray(obSub.data.items) ? obSub.data.items : [];
          merged.outbox = {
            ...(isPlainObject(merged.outbox) ? merged.outbox : {}),
            ...obSub.data,
            items,
          };
          sources.outbox = { state: items.length > 0 ? 'ok' : 'empty', error: '' };
        } else if (obSub.kind === 'unmounted') {
          sources.outbox = { state: 'unmounted', error: '' };
        } else if (obSub.kind === 'error') {
          sources.outbox = { state: 'error', error: obSub.error };
          partialFailures.push({ source: 'outbox', label: 'Outbox 出站账本', error: obSub.error });
        } else {
          const cnt = Array.isArray(merged.outbox && merged.outbox.items) ? merged.outbox.items.length : 0;
          sources.outbox = { state: cnt > 0 ? 'ok' : 'empty', error: '' };
        }

        if (wkSub.kind === 'ok') {
          merged.waker = wkSub.data;
          const cnt = Array.isArray(wkSub.data.views && wkSub.data.views.act)
            ? wkSub.data.views.act.length
            : (Array.isArray(wkSub.data.pending) ? wkSub.data.pending.length : 0);
          sources.waker = { state: cnt > 0 ? 'ok' : 'empty', error: '' };
        } else if (wkSub.kind === 'unmounted') {
          sources.waker = { state: 'unmounted', error: '' };
        } else if (wkSub.kind === 'error') {
          sources.waker = { state: 'error', error: wkSub.error };
          partialFailures.push({ source: 'waker', label: 'Waker 审批队列', error: wkSub.error });
        } else {
          const cnt = Array.isArray(merged.waker && merged.waker.pending) ? merged.waker.pending.length : 0;
          sources.waker = { state: cnt > 0 ? 'ok' : 'empty', error: '' };
        }

        if (askSub.kind === 'ok') {
          const pending = Array.isArray(askSub.data.open)
            ? askSub.data.open
            : (Array.isArray(askSub.data.pending)
              ? askSub.data.pending
              : (Array.isArray(askSub.data.items) ? askSub.data.items : []));
          merged.ask = { pending };
          sources.ask = { state: pending.length > 0 ? 'ok' : 'empty', error: '' };
        } else if (askSub.kind === 'unmounted') {
          sources.ask = { state: 'unmounted', error: '' };
        } else if (askSub.kind === 'error') {
          sources.ask = { state: 'error', error: askSub.error };
          partialFailures.push({ source: 'ask', label: 'Ask 问题队列', error: askSub.error });
        } else {
          const cnt = Array.isArray(merged.ask && merged.ask.pending) ? merged.ask.pending.length : 0;
          sources.ask = { state: cnt > 0 ? 'ok' : 'empty', error: '' };
        }

        merged.sources = sources;
        merged.partialFailures = partialFailures;

        currentModel = normalizePresenceStatus(merged, {
          nowMs: nowFn(),
          staleThresholdMs,
          legacyFallback: Boolean(merged.legacyFallback),
        });
      }
    } catch (err) {
      currentModel = normalizePresenceStatus(
        { ok: false, state: 'error', error: String((err && err.message) || err || '请求失败') },
        { nowMs: nowFn(), staleThresholdMs },
      );
    } finally {
      loading = false;
      render();
    }
    return currentModel;
  }

  function setData(raw, opts = {}) {
    currentModel = normalizePresenceStatus(raw, { nowMs: nowFn(), staleThresholdMs, ...opts });
    render();
    return currentModel;
  }

  function destroy() {
    destroyed = true;
    clearNode(container);
  }

  if (options.autoLoad !== false) {
    void refresh();
  } else {
    render();
  }

  return {
    refresh,
    setData,
    getState: () => currentModel,
    destroy,
  };
}
