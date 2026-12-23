// src/web/shared/host-onboarding.js
// AgentSoul v4 Wave 7-C — 多宿主自接入中心与跨宿主协调队列（零构建 ES Module）
// 设计规范对齐：docs/v4/wave7-multi-host-coordination-spec.md（第 2、4、5 节）
// 严格约束：
//   - 零硬编码色值（禁止十六进制、RGB/RGBA、HSL/HSLA），100% 复用 AgentSoul CSS 变量令牌
//   - 适配 Porcelain / Liquid Glass / P3R 三系主题与明暗态、窄屏、键盘导航与降低动效
//   - 全量安全 DOM 构建（零原始 HTML 字符串注入，草稿严格按 textContent 纯文本渲染）
//   - 零浏览器持久化存储凭据，严禁展示明文令牌或私钥

import {
  apiGet as defaultApiGet,
  apiPost as defaultApiPost,
  copyText as defaultCopyText,
  formatTime,
} from './api.js';

export const HOST_ONBOARDING_STYLE_ID = 'as-host-onboarding-styles';

export const PRIMARY_HOSTS = Object.freeze([
  Object.freeze({
    platformId: 'codex',
    name: 'Codex',
    subtitle: 'Codex Desktop / CLI（两种宿主来源分开记录）',
    group: 'primary',
    defaultTransport: 'stdio / streamable-http',
  }),
  Object.freeze({
    platformId: 'claude-code',
    name: 'Claude Code',
    subtitle: 'Claude Code CLI（明确区分用户级与项目级范围）',
    group: 'primary',
    defaultTransport: 'stdio / streamable-http',
  }),
  Object.freeze({
    platformId: 'antigravity',
    name: 'Antigravity',
    subtitle: 'Antigravity Agent 宿主（仅读受验证导出或快照）',
    group: 'primary',
    defaultTransport: 'streamable-http / stdio',
  }),
  Object.freeze({
    platformId: 'opencode',
    name: 'OpenCode',
    subtitle: 'OpenCode（按实际检测到的配置 schema 合并）',
    group: 'primary',
    defaultTransport: 'streamable-http / stdio',
  }),
  Object.freeze({
    platformId: 'generic-mcp',
    name: 'Generic MCP Agent',
    subtitle: '通用 MCP 客户端（显式登记；仅支持 MCP 时可长期停留在仅 MCP 档）',
    group: 'primary',
    defaultTransport: 'streamable-http / local-stdio-relay',
  }),
]);

export const LEGACY_HOSTS = Object.freeze([
  Object.freeze({
    platformId: 'dsh',
    name: 'DSH Desktop',
    subtitle: '兼容旧宿主（保留既有控制与取消适配，套用新版门禁）',
    group: 'legacy',
    defaultTransport: 'stdio',
  }),
  Object.freeze({
    platformId: 'zcode',
    name: 'ZCode',
    subtitle: '兼容旧宿主（仅消费经验证的会话来源，套用新版门禁）',
    group: 'legacy',
    defaultTransport: 'stdio',
  }),
]);

export const PRIMARY_HOST_IDS = Object.freeze(PRIMARY_HOSTS.map((h) => h.platformId));
export const LEGACY_HOST_IDS = Object.freeze(LEGACY_HOSTS.map((h) => h.platformId));
export const ALL_HOST_IDS = Object.freeze([...PRIMARY_HOST_IDS, ...LEGACY_HOST_IDS]);

const HOST_CATALOG_MAP = new Map([...PRIMARY_HOSTS, ...LEGACY_HOSTS].map((h) => [h.platformId, h]));

export const LINK_STATE_META = Object.freeze({
  not_installed: Object.freeze({
    code: 'not_installed',
    icon: '○',
    label: '未安装 / 未登记',
    genericLabel: '尚未登记客户端',
    tone: 'muted',
    detail: '尚未发现可信安装、登记或实测证据',
  }),
  installed_unlinked: Object.freeze({
    code: 'installed_unlinked',
    icon: '◔',
    label: '已安装待接入',
    tone: 'warn',
    detail: '已发现客户端，当前实例 MCP 探针未通过或已失效',
  }),
  mcp_only: Object.freeze({
    code: 'mcp_only',
    icon: '◑',
    label: '仅 MCP 已验真',
    tone: 'info',
    detail: '已完成宿主发起的 initialize → tools/list → 一次性挑战只读调用',
  }),
  full_linked: Object.freeze({
    code: 'full_linked',
    icon: '●',
    label: '全链路已接入',
    tone: 'ok',
    detail: 'MCP + 反向控制 + ECHO + Ed25519 配对均在同一实例上新鲜验真',
  }),
  legacy_unverified: Object.freeze({
    code: 'legacy_unverified',
    icon: '⚠',
    label: '旧版状态，待验真',
    tone: 'warn',
    detail: '当前 Core 未返回 apiVersion=2 实测证据，绝不将旧 connected 布尔值视为全链路绿灯',
  }),
});

export const EVIDENCE_KEYS = Object.freeze([
  Object.freeze({ key: 'mcp', label: 'MCP' }),
  Object.freeze({ key: 'control', label: '反向控制' }),
  Object.freeze({ key: 'echo', label: 'ECHO' }),
  Object.freeze({ key: 'pairing', label: 'Ed25519 配对' }),
  Object.freeze({ key: 'isolatedDraft', label: '隔离草稿' }),
  Object.freeze({ key: 'scopedExecute', label: '受限执行' }),
  Object.freeze({ key: 'targetedCancel', label: '定点取消' }),
  Object.freeze({ key: 'receiptVerified', label: 'receipt.txt 9B' }),
]);

export const COORDINATION_FILTERS = Object.freeze([
  Object.freeze({ id: 'awaiting_origin', label: '待我审阅' }),
  Object.freeze({ id: 'awaiting_other_origin', label: '待来源审阅' }),
  Object.freeze({ id: 'executing', label: '执行中' }),
  Object.freeze({ id: 'all', label: '全部' }),
]);

const JOB_STATUS_META = Object.freeze({
  accepted: Object.freeze({ label: '已受理', tone: 'info' }),
  drafting: Object.freeze({ label: '隔离草稿中', tone: 'info' }),
  awaiting_origin: Object.freeze({ label: '待源宿主审阅', tone: 'warn' }),
  needs_scope: Object.freeze({ label: '缺少执行范围', tone: 'warn' }),
  unpaired_host: Object.freeze({ label: '宿主未配对', tone: 'err' }),
  return_unconfirmed: Object.freeze({ label: '草稿送达待确认', tone: 'warn' }),
  execution_queued: Object.freeze({ label: '已排队待执行', tone: 'info' }),
  executing: Object.freeze({ label: '执行中', tone: 'info' }),
  completed: Object.freeze({ label: '已完成', tone: 'ok' }),
  rejected: Object.freeze({ label: '已拒绝', tone: 'muted' }),
  blocked: Object.freeze({ label: '已阻断', tone: 'err' }),
  interrupted: Object.freeze({ label: '已中断 · 需先对账', tone: 'err' }),
  expired: Object.freeze({ label: '审批已过期', tone: 'muted' }),
  cancelled: Object.freeze({ label: '已定点取消', tone: 'muted' }),
});

const PAIRING_STATUS_LABELS = Object.freeze({
  unpaired: '未配对',
  pending: '待本机确认',
  active: '已配对有效',
  rotated: '已轮换',
  revoked: '已吊销',
  expired: '已过期',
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
  if (opts.text !== undefined && opts.text !== null) node.textContent = String(opts.text);
  if (opts.type && tag === 'button') node.setAttribute('type', opts.type);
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
  if (opts.checked !== undefined && tag === 'input') {
    node.checked = Boolean(opts.checked);
    if (opts.checked) node.setAttribute('checked', '');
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

/**
 * 纯函数：安全清洗 MCP 配置片段，阻止任何明文令牌意外泄露到界面或剪贴板。
 * 允许凭据引用（env:NAME / dpapi:id / ${VAR} / <header-helper>）。
 */
export function sanitizeMcpSnippet(rawSnippet) {
  const src = String(rawSnippet == null ? '' : rawSnippet);
  if (!src) return '';
  const safeRefRe = /^(?:env:[A-Za-z_][A-Za-z0-9_]*|dpapi:[A-Za-z0-9_.-]+|\$\{[A-Za-z0-9_.-]+\}|\$[A-Za-z_][A-Za-z0-9_]*|<[^>]+>)$/;
  return src.replace(
    /((?:X-Soul-Token|Authorization|AGENT_SOUL_TOKEN|SOUL_TOKEN)["']?\s*[:=]\s*["']?)([^"'\r\n,}]+)(["']?)/gi,
    (full, prefix, val, suffix) => {
      const trimmed = String(val || '').trim();
      if (!trimmed || safeRefRe.test(trimmed) || /^Bearer\s+(?:\$\{|env:|<)/i.test(trimmed)) {
        return full;
      }
      return `${prefix}<credential-ref:env:AGENT_SOUL_TOKEN>${suffix}`;
    },
  );
}

function normalizeLinkState(rawState) {
  const s = String(rawState || '').trim().toLowerCase();
  if (s === 'full_linked' || s === 'mcp_only' || s === 'installed_unlinked' || s === 'not_installed') {
    return s;
  }
  return 'not_installed';
}

function normalizeEvidenceBreakdown(rawCaps, rawEvidence) {
  const caps = rawCaps && typeof rawCaps === 'object' ? rawCaps : {};
  const list = Array.isArray(rawEvidence) ? rawEvidence : [];
  const byType = new Map();
  for (const item of list) {
    if (!item || typeof item !== 'object') continue;
    const key = String(item.type || item.capability || item.kind || '').trim();
    if (key) byType.set(key, item);
  }
  const result = {};
  for (const { key } of EVIDENCE_KEYS) {
    if (typeof caps[key] === 'boolean') {
      result[key] = caps[key] ? 'verified' : 'failed';
    } else if (typeof caps[key] === 'string') {
      const v = caps[key].toLowerCase();
      result[key] = v === 'true' || v === 'verified' || v === 'ok' || v === 'passed'
        ? 'verified'
        : (v === 'false' || v === 'failed' || v === 'error' || v === 'expired' ? 'failed' : 'unknown');
    } else if (byType.has(key)) {
      const ev = byType.get(key);
      result[key] = ev.ok === true || ev.verified === true
        ? 'verified'
        : (ev.ok === false || ev.verified === false ? 'failed' : 'unknown');
    } else {
      result[key] = 'unknown';
    }
  }
  return result;
}

function normalizeInstance(inst, platformId) {
  const src = inst && typeof inst === 'object' ? inst : {};
  const verifiedCapabilities = src.verifiedCapabilities && typeof src.verifiedCapabilities === 'object'
    ? src.verifiedCapabilities
    : {};
  const evidence = Array.isArray(src.evidence) ? src.evidence : [];
  return {
    hostInstanceId: String(src.hostInstanceId || src.instanceId || src.id || `${platformId}-unregistered`),
    protocolVersion: String(src.protocolVersion || '—'),
    connectionEpoch: src.connectionEpoch != null ? String(src.connectionEpoch) : '—',
    linkState: normalizeLinkState(src.linkState),
    updatedAt: src.updatedAt || src.verifiedAt || src.lastSeenAt || null,
    evidence,
    breakdown: normalizeEvidenceBreakdown(verifiedCapabilities, evidence),
    reasonCodes: Array.isArray(src.reasonCodes) ? src.reasonCodes.map(String) : [],
    pairing: normalizePairing(src.pairing),
  };
}

function normalizePairing(raw) {
  const src = raw && typeof raw === 'object' ? raw : {};
  const status = String(src.status || (src.paired ? 'active' : 'unpaired')).toLowerCase();
  return {
    status: PAIRING_STATUS_LABELS[status] ? status : 'unpaired',
    statusLabel: PAIRING_STATUS_LABELS[status] || PAIRING_STATUS_LABELS.unpaired,
    keyId: src.keyId ? String(src.keyId) : '—',
    fingerprint: src.fingerprint || src.publicKeyFingerprint ? String(src.fingerprint || src.publicKeyFingerprint) : '—',
    expiresAt: src.expiresAt || null,
    challengeNonce: src.challengeNonce || null,
    confirmedAt: src.confirmedAt || null,
  };
}

/**
 * 纯函数：规范化 `/api/harnesses?apiVersion=2` 或旧版 `/api/harnesses` 响应。
 * 遇到旧 Core（缺少 apiVersion=2 且无四态字段）时严格降级为 legacy_unverified（「旧版状态，待验真」），
 * 绝不把旧布尔 connected 升级为 full_linked 绿灯。
 */
export function normalizeHarnessesPayload(raw) {
  const data = raw && typeof raw === 'object' ? raw : {};
  const hasExplicitV2 = Number(data.apiVersion) === 2
    || Array.isArray(data.primary)
    || Array.isArray(data.legacy);

  const rawEntries = [];
  if (Array.isArray(data.primary)) {
    for (const item of data.primary) rawEntries.push({ ...item, _groupHint: 'primary' });
  }
  if (Array.isArray(data.legacy)) {
    for (const item of data.legacy) rawEntries.push({ ...item, _groupHint: 'legacy' });
  }
  if (Array.isArray(data.harnesses)) {
    for (const item of data.harnesses) rawEntries.push({ ...item });
  }

  const anyV2Shape = rawEntries.some((h) => h && typeof h.linkState === 'string');
  const isLegacyCore = !hasExplicitV2 && !anyV2Shape;

  const byId = new Map();
  for (const item of rawEntries) {
    if (!item || typeof item !== 'object') continue;
    const pid = String(item.platformId || item.id || '').trim().toLowerCase();
    if (!pid) continue;
    byId.set(pid, item);
  }

  function buildHostEntry(catalogItem) {
    const pid = catalogItem.platformId;
    const src = byId.get(pid) || null;
    const mcpConfig = src && src.mcpConfig && typeof src.mcpConfig === 'object' ? src.mcpConfig : {};
    const safeSnippet = sanitizeMcpSnippet(mcpConfig.snippet || '');
    const safeCli = sanitizeMcpSnippet(mcpConfig.cliCommand || '');

    if (isLegacyCore) {
      const legacyReasons = ['LEGACY_CORE_API_V1'];
      if (src && src.connected) legacyReasons.push('LEGACY_CONNECTED_BOOL_UNVERIFIED');
      if (src && src.installed) legacyReasons.push('LEGACY_PATH_DETECT_ONLY');
      return {
        platformId: pid,
        name: (src && src.name) || catalogItem.name,
        subtitle: (src && src.description) || catalogItem.subtitle,
        group: catalogItem.group,
        legacyFallback: true,
        linkState: 'legacy_unverified',
        stateMeta: LINK_STATE_META.legacy_unverified,
        legacyRawInstalled: Boolean(src && src.installed),
        legacyRawConnected: Boolean(src && src.connected),
        instances: [],
        evidence: [],
        breakdown: normalizeEvidenceBreakdown({}, []),
        reasonCodes: legacyReasons,
        requirements: Array.isArray(src && src.requirements) ? src.requirements.map(String) : [],
        pairing: normalizePairing(src && src.pairing),
        mcpConfig: {
          format: String(mcpConfig.format || 'json'),
          targetFile: String(mcpConfig.targetFile || ''),
          transport: String(mcpConfig.transport || catalogItem.defaultTransport),
          snippet: safeSnippet,
          cliCommand: safeCli,
          credentialMode: 'credential-ref',
        },
        updatedAt: (src && (src.updatedAt || src.verifiedAt)) || null,
      };
    }

    const linkState = normalizeLinkState(src && src.linkState);
    const baseMeta = LINK_STATE_META[linkState] || LINK_STATE_META.not_installed;
    const stateMeta = (pid === 'generic-mcp' && linkState === 'not_installed')
      ? { ...baseMeta, label: baseMeta.genericLabel }
      : baseMeta;

    const instances = Array.isArray(src && src.instances)
      ? src.instances.map((inst) => normalizeInstance(inst, pid))
      : [];
    const topEvidence = Array.isArray(src && src.evidence) ? src.evidence : [];
    const breakdown = normalizeEvidenceBreakdown(src && src.verifiedCapabilities, topEvidence);
    const reasonCodes = Array.isArray(src && src.reasonCodes) ? src.reasonCodes.map(String) : [];
    const topPairing = normalizePairing((src && src.pairing) || (instances[0] && instances[0].pairing));

    return {
      platformId: pid,
      name: (src && src.name) || catalogItem.name,
      subtitle: (src && src.description) || catalogItem.subtitle,
      group: catalogItem.group,
      legacyFallback: false,
      linkState,
      stateMeta,
      legacyRawInstalled: false,
      legacyRawConnected: false,
      instances,
      evidence: topEvidence,
      breakdown,
      reasonCodes,
      requirements: Array.isArray(src && src.requirements) ? src.requirements.map(String) : [],
      pairing: topPairing,
      mcpConfig: {
        format: String(mcpConfig.format || 'json'),
        targetFile: String(mcpConfig.targetFile || ''),
        transport: String(mcpConfig.transport || catalogItem.defaultTransport),
        snippet: safeSnippet,
        cliCommand: safeCli,
        credentialMode: String(mcpConfig.credentialMode || 'credential-ref'),
      },
      updatedAt: (src && (src.updatedAt || src.verifiedAt))
        || (instances[0] && instances[0].updatedAt)
        || null,
    };
  }

  const primary = PRIMARY_HOSTS.map(buildHostEntry);
  const legacy = LEGACY_HOSTS.map(buildHostEntry);
  const all = [...primary, ...legacy];

  const counts = {
    total: all.length,
    full_linked: 0,
    mcp_only: 0,
    installed_unlinked: 0,
    not_installed: 0,
    legacy_unverified: 0,
  };
  for (const h of all) {
    if (counts[h.linkState] !== undefined) counts[h.linkState] += 1;
  }

  return {
    apiVersion: isLegacyCore ? 1 : 2,
    isLegacyCore,
    coreInstanceId: data.coreInstanceId ? String(data.coreInstanceId) : '',
    primary,
    legacy,
    all,
    counts,
  };
}

/**
 * 纯函数：规范化跨宿主协调作业 DTO。
 */
export function normalizeCoordinationJob(raw) {
  const src = raw && typeof raw === 'object' ? raw : {};
  const execution = src.execution && typeof src.execution === 'object' ? src.execution : {};
  const scope = src.scope || execution.scope || {};
  const status = String(src.status || 'accepted').trim().toLowerCase();
  const statusMeta = JOB_STATUS_META[status] || { label: status || '未知状态', tone: 'muted' };
  const revisionHash = String(src.revisionHash || src.draftRevisionHash || '');
  const ref = String(src.ref || (revisionHash ? revisionHash.slice(0, 16) : '—'));
  const draftRaw = src.redactedDraft ?? src.draftText ?? src.draft ?? '';
  const draftText = typeof draftRaw === 'string'
    ? draftRaw
    : (draftRaw && typeof draftRaw === 'object' ? JSON.stringify(draftRaw, null, 2) : '');

  return {
    jobId: String(src.jobId || src.id || ''),
    status,
    statusMeta,
    title: String(src.title || src.summary || src.jobId || '未命名协调作业'),
    originInstanceId: String(src.originInstanceId || src.origin || src.peer || '—'),
    originPlatform: String(src.originPlatform || ''),
    targetInstanceId: String(src.targetInstanceId || src.target || '—'),
    targetPlatform: String(src.targetPlatform || ''),
    targetChannel: String(src.targetChannel || ''),
    workspaceAlias: String(src.workspaceAlias || execution.workspaceAlias || src.workspace || execution.workspace || '—'),
    workspaceId: String(src.workspaceId || execution.workspaceId || ''),
    operations: Array.isArray(src.operations || execution.operations)
      ? (src.operations || execution.operations).map(String)
      : [],
    scope: {
      paths: Array.isArray(scope.paths) ? scope.paths.map(String) : [],
      maxWriteBytes: scope.maxWriteBytes != null ? Number(scope.maxWriteBytes) : null,
      timeoutSec: scope.timeoutSec != null ? Number(scope.timeoutSec) : null,
      readOnlyDraft: scope.readOnlyDraft !== false,
    },
    revisionHash,
    ref,
    approvalId: String(src.approvalId || ''),
    expiresAt: src.expiresAt || null,
    createdAt: src.createdAt || null,
    updatedAt: src.updatedAt || null,
    isLocalOrigin: Boolean(src.isLocalOrigin),
    draftText,
    auditTimeline: Array.isArray(src.auditTimeline || src.audit)
      ? (src.auditTimeline || src.audit).map((ev) => ({
          at: ev && ev.at ? ev.at : null,
          event: String((ev && (ev.event || ev.type || ev.status)) || 'event'),
          actor: String((ev && (ev.actor || ev.instanceId)) || 'core'),
          auditId: String((ev && ev.auditId) || ''),
          detail: String((ev && (ev.detail || ev.reason || ev.message)) || ''),
        }))
      : [],
    reasonCodes: Array.isArray(src.reasonCodes) ? src.reasonCodes.map(String) : [],
  };
}

export function isJobMatchingOrigin(job, currentOriginInstanceId) {
  if (!job) return false;
  if (job.isLocalOrigin) return true;
  if (currentOriginInstanceId && job.originInstanceId === currentOriginInstanceId) return true;
  return false;
}

export function filterCoordinationJobs(jobs, filterId, currentOriginInstanceId = '') {
  const list = Array.isArray(jobs) ? jobs : [];
  if (filterId === 'awaiting_origin') {
    return list.filter((j) => j.status === 'awaiting_origin' && isJobMatchingOrigin(j, currentOriginInstanceId));
  }
  if (filterId === 'awaiting_other_origin') {
    return list.filter((j) => j.status === 'awaiting_origin' && !isJobMatchingOrigin(j, currentOriginInstanceId));
  }
  if (filterId === 'executing') {
    return list.filter((j) => j.status === 'executing' || j.status === 'execution_queued');
  }
  return list.slice();
}

export function formatRemainingTtl(expiresAt, nowMs = Date.now()) {
  if (!expiresAt) return { text: '未设期限', expired: false };
  const ts = typeof expiresAt === 'number' ? (expiresAt < 1e11 ? expiresAt * 1000 : expiresAt) : Date.parse(String(expiresAt));
  if (!Number.isFinite(ts)) return { text: '—', expired: false };
  const diffSec = Math.floor((ts - nowMs) / 1000);
  if (diffSec <= 0) return { text: '已过期', expired: true };
  const h = Math.floor(diffSec / 3600);
  const m = Math.floor((diffSec % 3600) / 60);
  const s = diffSec % 60;
  if (h > 0) return { text: `剩余 ${h} 小时 ${m} 分`, expired: false };
  if (m > 0) return { text: `剩余 ${m} 分 ${s} 秒`, expired: false };
  return { text: `剩余 ${s} 秒`, expired: false };
}

/**
 * 纯函数：判断当前审阅状态是否允许触发 Approve / Reject。
 * 审阅期间 revisionHash 一旦漂移，立即锁定按钮并要求重新审阅。
 */
export function evaluateDecisionGate(job, reviewState = {}, opts = {}) {
  const nowMs = opts.nowMs || Date.now();
  const currentOriginInstanceId = opts.currentOriginInstanceId || '';
  const paused = Boolean(opts.paused);

  if (!job) {
    return { canApprove: false, canReject: false, revisionDrifted: false, reason: '未选择作业' };
  }
  if (job.status !== 'awaiting_origin') {
    return { canApprove: false, canReject: false, revisionDrifted: false, reason: '当前状态不可签署审批' };
  }
  if (!isJobMatchingOrigin(job, currentOriginInstanceId)) {
    return {
      canApprove: false,
      canReject: false,
      revisionDrifted: false,
      reason: '仅来源宿主实例具备本地审阅与签署权限；目标宿主只读展示',
    };
  }
  const ttl = formatRemainingTtl(job.expiresAt, nowMs);
  if (ttl.expired) {
    return { canApprove: false, canReject: false, revisionDrifted: false, reason: '审批窗口已过期，须由源宿主重新发起' };
  }
  const reviewedHash = String(reviewState.reviewedRevisionHash || '');
  const currentHash = String(job.revisionHash || '');
  const revisionDrifted = Boolean(reviewedHash && currentHash && reviewedHash !== currentHash);
  if (revisionDrifted) {
    return {
      canApprove: false,
      canReject: false,
      revisionDrifted: true,
      reason: '草稿修订摘要（revisionHash）在审阅期间已变更，签署按钮已自动锁定，请重新审阅最新版本后再确认',
    };
  }
  if (!reviewState.confirmed) {
    return {
      canApprove: false,
      canReject: false,
      revisionDrifted: false,
      reason: '请先勾选确认已完成本地审阅（工作区、范围与草稿内容）',
    };
  }
  if (paused) {
    return {
      canApprove: false,
      canReject: true,
      revisionDrifted: false,
      reason: '全局协调已处于紧急暂停状态，暂停期间禁止批准新执行（仍可拒绝）',
    };
  }
  return { canApprove: true, canReject: true, revisionDrifted: false, reason: '' };
}

function injectHostOnboardingStyles(doc) {
  if (!doc || !doc.head) return;
  if (typeof doc.getElementById === 'function' && doc.getElementById(HOST_ONBOARDING_STYLE_ID)) return;
  const style = doc.createElement('style');
  style.id = HOST_ONBOARDING_STYLE_ID;
  style.textContent = `
.ho-root,
.cq-root {
  width: 100%;
  display: flex;
  flex-direction: column;
  gap: 16px;
  color: var(--text-primary);
  font-family: var(--font-sans);
  box-sizing: border-box;
}
.ho-toolbar,
.cq-toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 14px 16px;
  border-radius: var(--radius-lg);
  background: var(--bg-surface);
  border: var(--surface-border-width, 1px) solid var(--border-subtle);
  box-shadow: var(--shadow-glass);
}
.ho-title,
.cq-title {
  margin: 0;
  font-size: 16px;
  font-weight: 700;
  color: var(--text-primary);
}
.ho-sub,
.cq-sub {
  margin: 4px 0 0;
  font-size: 12px;
  color: var(--text-secondary);
  line-height: 1.5;
}
.ho-banner,
.cq-banner {
  padding: 11px 14px;
  border-radius: var(--radius-md);
  border: 1px solid var(--status-warn-border);
  background: var(--status-warn-bg);
  color: var(--status-warn);
  font-size: 12.5px;
  line-height: 1.55;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}
.ho-banner[data-tone="err"],
.cq-banner[data-tone="err"] {
  border-color: var(--status-err-border, var(--status-bad-border));
  background: var(--status-err-bg, var(--status-bad-bg));
  color: var(--status-err, var(--status-bad));
}
.ho-banner[data-tone="ok"],
.cq-banner[data-tone="ok"] {
  border-color: var(--status-ok-border);
  background: var(--status-ok-bg);
  color: var(--status-ok);
}
.ho-banner[data-tone="info"],
.cq-banner[data-tone="info"] {
  border-color: var(--status-info-border);
  background: var(--status-info-bg);
  color: var(--status-info);
}
.ho-group-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 10px;
  margin-bottom: 8px;
}
.ho-group-title {
  margin: 0;
  font-size: 13.5px;
  font-weight: 700;
  color: var(--text-primary);
}
.ho-group-hint {
  font-size: 11.5px;
  color: var(--text-muted);
}
.ho-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(310px, 1fr));
  gap: 14px;
}
.ho-card,
.cq-panel {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 15px 16px;
  border-radius: var(--radius-md);
  background: var(--bg-surface);
  border: var(--surface-border-width, 1px) solid var(--border-subtle);
  box-shadow: var(--shadow-glass);
  transition: border-color var(--dur-base) var(--ease-out), background var(--dur-base) var(--ease-out);
}
.ho-card:hover {
  border-color: var(--border-glow);
}
.ho-card-top {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px;
}
.ho-card-name {
  font-size: 14.5px;
  font-weight: 700;
  color: var(--text-primary);
}
.ho-card-meta {
  font-size: 11.5px;
  color: var(--text-muted);
  margin-top: 3px;
  line-height: 1.45;
}
.ho-badge,
.cq-badge {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 3px 10px;
  border-radius: var(--radius-pill);
  font-size: 11.5px;
  font-weight: 600;
  border: 1px solid var(--border-subtle);
  background: var(--bg-elevated);
  color: var(--text-secondary);
  white-space: nowrap;
}
.ho-badge[data-tone="ok"],
.cq-badge[data-tone="ok"] {
  color: var(--status-ok);
  background: var(--status-ok-bg);
  border-color: var(--status-ok-border);
}
.ho-badge[data-tone="warn"],
.cq-badge[data-tone="warn"] {
  color: var(--status-warn);
  background: var(--status-warn-bg);
  border-color: var(--status-warn-border);
}
.ho-badge[data-tone="info"],
.cq-badge[data-tone="info"] {
  color: var(--status-info);
  background: var(--status-info-bg);
  border-color: var(--status-info-border);
}
.ho-badge[data-tone="err"],
.cq-badge[data-tone="err"] {
  color: var(--status-err, var(--status-bad));
  background: var(--status-err-bg, var(--status-bad-bg));
  border-color: var(--status-err-border, var(--status-bad-border));
}
.ho-badge[data-tone="muted"],
.cq-badge[data-tone="muted"] {
  color: var(--text-muted);
  background: var(--bg-elevated);
  border-color: var(--border-subtle);
}
.ho-ev-chips {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}
.ho-ev-chip {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 2px 8px;
  border-radius: var(--radius-pill);
  font-size: 11.5px;
  font-family: var(--font-mono);
  border: 1px solid var(--border-subtle);
  background: var(--bg-elevated);
  color: var(--text-muted);
}
.ho-ev-chip[data-state="verified"] {
  color: var(--status-ok);
  background: var(--status-ok-bg);
  border-color: var(--status-ok-border);
}
.ho-ev-chip[data-state="failed"] {
  color: var(--status-err, var(--status-bad));
  background: var(--status-err-bg, var(--status-bad-bg));
  border-color: var(--status-err-border, var(--status-bad-border));
}
.ho-actions,
.cq-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}
.ho-btn,
.cq-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 5px;
  padding: 6px 11px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-default);
  background: var(--bg-elevated);
  color: var(--text-primary);
  font-size: 12px;
  font-weight: 600;
  cursor: pointer;
  transition: background var(--dur-fast) var(--ease-out), border-color var(--dur-fast) var(--ease-out), opacity var(--dur-fast) var(--ease-out);
}
.ho-btn:hover:not(:disabled),
.cq-btn:hover:not(:disabled) {
  background: var(--bg-hover);
  border-color: var(--border-glow);
}
.ho-btn:disabled,
.cq-btn:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}
.ho-btn-primary,
.cq-btn-primary {
  background: var(--accent, var(--accent-ice));
  border-color: var(--accent, var(--accent-ice));
  color: var(--on-accent, var(--bg-void));
}
.ho-btn-ok,
.cq-btn-ok {
  color: var(--status-ok);
  border-color: var(--status-ok-border);
  background: var(--status-ok-bg);
}
.ho-btn-warn,
.cq-btn-warn {
  color: var(--status-warn);
  border-color: var(--status-warn-border);
  background: var(--status-warn-bg);
}
.ho-btn-danger,
.cq-btn-danger {
  color: var(--status-err, var(--status-bad));
  border-color: var(--status-err-border, var(--status-bad-border));
  background: var(--status-err-bg, var(--status-bad-bg));
}
.ho-btn:focus-visible,
.cq-btn:focus-visible,
.cq-tab:focus-visible,
.cq-job-item:focus-visible,
.ho-checkbox:focus-visible,
.cq-checkbox:focus-visible {
  outline: 2px solid var(--focus-ring, var(--accent, var(--accent-ice)));
  outline-offset: 2px;
}
.ho-drawer,
.cq-detail-block {
  padding: 11px 12px;
  border-radius: var(--radius-sm);
  background: var(--bg-elevated);
  border: 1px solid var(--border-subtle);
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.ho-pre,
.cq-pre {
  margin: 0;
  padding: 10px 12px;
  border-radius: var(--radius-sm);
  background: var(--bg-input);
  border: 1px solid var(--border-subtle);
  font-family: var(--font-mono);
  font-size: 11.5px;
  line-height: 1.55;
  color: var(--text-primary);
  overflow-x: auto;
  white-space: pre-wrap;
  word-break: break-word;
}
.ho-mono,
.cq-mono {
  font-family: var(--font-mono);
}
.ho-kv-list,
.cq-kv-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
  gap: 8px;
}
.ho-kv,
.cq-kv {
  padding: 8px 10px;
  border-radius: var(--radius-sm);
  background: var(--bg-input);
  border: 1px solid var(--border-subtle);
}
.ho-kv-k,
.cq-kv-k {
  font-size: 11.5px;
  color: var(--text-muted);
}
.ho-kv-v,
.cq-kv-v {
  font-size: 12px;
  font-weight: 600;
  color: var(--text-primary);
  margin-top: 3px;
  word-break: break-all;
}
.cq-tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}
.cq-tab {
  padding: 6px 12px;
  border-radius: var(--radius-pill);
  border: 1px solid var(--border-subtle);
  background: transparent;
  color: var(--text-secondary);
  font-size: 12.5px;
  font-weight: 600;
  cursor: pointer;
}
.cq-tab[aria-selected="true"] {
  background: var(--bg-active);
  color: var(--text-primary);
  border-color: var(--accent, var(--accent-ice));
}
.cq-layout {
  display: grid;
  grid-template-columns: minmax(260px, 36fr) minmax(0, 64fr);
  gap: 14px;
  align-items: start;
}
.cq-job-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.cq-job-item {
  width: 100%;
  text-align: left;
  padding: 11px 12px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  background: var(--bg-elevated);
  color: var(--text-primary);
  cursor: pointer;
  display: flex;
  flex-direction: column;
  gap: 5px;
}
.cq-job-item[aria-selected="true"] {
  border-color: var(--accent, var(--accent-ice));
  background: var(--bg-active);
}
.cq-timeline {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.cq-timeline-item {
  padding: 7px 10px;
  border-radius: var(--radius-sm);
  background: var(--bg-input);
  border: 1px solid var(--border-subtle);
  font-size: 11.5px;
  color: var(--text-secondary);
}
.cq-review-box {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  font-size: 12.5px;
  color: var(--text-primary);
  cursor: pointer;
}

/* 三系主题精准适配（Porcelain / Liquid Glass / P3R，严格零硬编码色值） */
[data-surface-style="double-rim"] .ho-card,
[data-surface-style="double-rim"] .cq-panel {
  box-shadow: var(--shadow-glass), inset 0 0 0 var(--double-rim-inset, 5px) transparent, inset 0 0 0 calc(var(--double-rim-inset, 5px) + 1px) var(--border-subtle);
}
[data-surface-style="liquid-glass"] .ho-card,
[data-surface-style="liquid-glass"] .cq-panel {
  backdrop-filter: blur(var(--glass-blur-px, 16px)) saturate(var(--glass-saturate-pct, 148%));
  -webkit-backdrop-filter: blur(var(--glass-blur-px, 16px)) saturate(var(--glass-saturate-pct, 148%));
}
[data-surface-style="paper"] .ho-card,
[data-surface-style="paper"] .cq-panel {
  border-color: var(--border-default);
}
[data-theme^="p3r-"] .ho-card,
[data-theme^="p3r-"] .cq-panel,
[data-surface-style="p3r-reload"] .ho-card,
[data-surface-style="p3r-reload"] .cq-panel {
  border-radius: 2px;
  border-left: 3px solid var(--accent, var(--accent-ice));
}
[data-theme^="p3r-"] .cq-tab[aria-selected="true"] {
  border-radius: 2px;
  border-left: 3px solid var(--accent, var(--accent-ice));
}

/* 窄屏响应 */
@media (max-width: 899px) {
  .cq-layout {
    grid-template-columns: 1fr;
  }
}
@media (max-width: 679px) {
  .ho-grid {
    grid-template-columns: 1fr;
  }
  .ho-toolbar,
  .cq-toolbar {
    padding: 12px;
  }
}

/* 降低动效与禅意降级 */
@media (prefers-reduced-motion: reduce) {
  .ho-root *,
  .cq-root *,
  .ho-root *::before,
  .cq-root *::before,
  .ho-root *::after,
  .cq-root *::after {
    animation-duration: 0.01ms !important;
    animation-iteration-count: 1 !important;
    transition-duration: 90ms !important;
    transform: none !important;
  }
}
[data-motion="reduced"] .ho-root *,
[data-motion="zen"] .ho-root *,
[data-motion="reduced"] .cq-root *,
[data-motion="zen"] .cq-root * {
  animation: none !important;
  transition-duration: 90ms !important;
  transform: none !important;
}
`;
  doc.head.appendChild(style);
}

/**
 * 挂载「多宿主接入中心」复用组件（适配 settings.html #sec-harnesses 与 setup.html）。
 */
export function mountHostOnboardingCenter(container, options = {}) {
  if (!container) {
    return {
      refresh: async () => null,
      destroy: () => {},
      getState: () => null,
    };
  }

  const doc = resolveDoc(container, options);
  if (!doc) {
    return {
      refresh: async () => null,
      destroy: () => {},
      getState: () => null,
    };
  }
  injectHostOnboardingStyles(doc);

  const apiGet = typeof options.apiGet === 'function' ? options.apiGet : defaultApiGet;
  const apiPost = typeof options.apiPost === 'function' ? options.apiPost : defaultApiPost;
  const copyFn = typeof options.copyText === 'function' ? options.copyText : defaultCopyText;
  const toast = typeof options.toast === 'function' ? options.toast : () => {};
  const pollIntervalMs = Math.max(100, Number(options.pollIntervalMs) || 1500);
  const maxVerifyPolls = Math.max(1, Number(options.maxVerifyPolls) || 60);
  const selectable = Boolean(options.selectable);
  const onSelectionChange = typeof options.onSelectionChange === 'function' ? options.onSelectionChange : null;

  const state = {
    destroyed: false,
    loading: false,
    error: '',
    model: normalizeHarnessesPayload({ apiVersion: 2, primary: [], legacy: [] }),
    expandedEvidence: new Set(),
    activePanel: new Map(), // platformId -> 'prompt' | 'mcp' | 'pairing' | 'verify'
    promptBundles: new Map(), // platformId -> { loading, error, data }
    pairingState: new Map(), // platformId -> { busy, error, message, data }
    verifyState: new Map(), // platformId -> { running, verificationId, error, data, polls }
    selectedHosts: new Set(Array.isArray(options.initialSelected) ? options.initialSelected : []),
  };

  const verifyTimers = new Map();

  function stopVerifyTimer(pid) {
    const t = verifyTimers.get(pid);
    if (t !== undefined) {
      clearTimeout(t);
      verifyTimers.delete(pid);
    }
  }

  function stopAllTimers() {
    for (const pid of verifyTimers.keys()) stopVerifyTimer(pid);
  }

  function findHost(pid) {
    return state.model.all.find((h) => h.platformId === pid) || null;
  }

  async function refresh() {
    if (state.destroyed) return state.model;
    state.loading = true;
    state.error = '';
    render();
    try {
      const res = await apiGet('/api/harnesses?apiVersion=2');
      if (state.destroyed) return state.model;
      if (res && res.ok === false && res.error) {
        state.error = String(res.error);
      } else {
        state.model = normalizeHarnessesPayload(res);
      }
    } catch (err) {
      if (!state.destroyed) state.error = String((err && err.message) || err || '探测宿主失败');
    } finally {
      state.loading = false;
      if (!state.destroyed) render();
    }
    return state.model;
  }

  async function openOnboardingPrompt(pid) {
    state.activePanel.set(pid, 'prompt');
    state.promptBundles.set(pid, { loading: true, error: '', data: null });
    render();
    try {
      const res = await apiGet(`/api/harnesses/${encodeURIComponent(pid)}/onboarding-prompt`);
      if (state.destroyed) return;
      if (!res || res.ok === false) {
        state.promptBundles.set(pid, {
          loading: false,
          error: String((res && (res.error || res.message)) || '获取自接入提示词失败'),
          data: null,
        });
      } else {
        state.promptBundles.set(pid, { loading: false, error: '', data: res });
      }
    } catch (err) {
      if (!state.destroyed) {
        state.promptBundles.set(pid, {
          loading: false,
          error: String((err && err.message) || err || '获取自接入提示词失败'),
          data: null,
        });
      }
    }
    if (!state.destroyed) render();
  }

  async function runPairingAction(pid, action) {
    const allowed = new Set(['begin', 'confirm', 'rotate', 'revoke']);
    if (!allowed.has(action)) return;
    const prev = state.pairingState.get(pid) || {};
    state.activePanel.set(pid, 'pairing');
    state.pairingState.set(pid, { ...prev, busy: true, error: '', message: '' });
    render();
    try {
      const host = findHost(pid);
      const body = { action };
      if (prev.data && prev.data.challengeNonce && action === 'confirm') {
        body.challengeNonce = prev.data.challengeNonce;
      }
      if (host && host.pairing && host.pairing.keyId && host.pairing.keyId !== '—' && (action === 'rotate' || action === 'revoke')) {
        body.keyId = host.pairing.keyId;
      }
      const res = await apiPost(`/api/harnesses/${encodeURIComponent(pid)}/pair`, body);
      if (state.destroyed) return;
      if (!res || res.ok === false) {
        state.pairingState.set(pid, {
          busy: false,
          error: String((res && (res.error || res.message)) || `配对操作 ${action} 失败`),
          message: '',
          data: prev.data || null,
        });
      } else {
        const merged = normalizePairing(res.pairing || res);
        state.pairingState.set(pid, {
          busy: false,
          error: '',
          message: `已完成配对操作：${action}`,
          data: merged,
        });
        toast(`${pid} 配对操作 ${action} 已完成`, 'ok');
        await refresh();
        return;
      }
    } catch (err) {
      if (!state.destroyed) {
        state.pairingState.set(pid, {
          busy: false,
          error: String((err && err.message) || err || `配对操作 ${action} 失败`),
          message: '',
          data: prev.data || null,
        });
      }
    }
    if (!state.destroyed) render();
  }

  async function pollVerifyLoop(pid, verificationId, attempt = 1) {
    if (state.destroyed) return;
    stopVerifyTimer(pid);
    try {
      const res = await apiGet(
        `/api/harnesses/${encodeURIComponent(pid)}/verify-loop/${encodeURIComponent(verificationId)}`,
      );
      if (state.destroyed) return;
      if (!res || res.ok === false) {
        state.verifyState.set(pid, {
          running: false,
          verificationId,
          error: String((res && (res.error || res.message)) || '查询验收进度失败'),
          data: res || null,
          polls: attempt,
        });
        render();
        return;
      }
      const status = String(res.status || '').toLowerCase();
      const terminal = status === 'passed' || status === 'failed' || status === 'error' || status === 'cancelled';
      state.verifyState.set(pid, {
        running: !terminal && attempt < maxVerifyPolls,
        verificationId,
        error: status === 'failed' || status === 'error' ? String(res.failureReason || res.error || '') : '',
        data: res,
        polls: attempt,
      });
      render();
      if (terminal) {
        toast(
          status === 'passed' ? `${pid} 实测闭环验收通过（receipt.txt 9B 已核验）` : `${pid} 实测闭环验收未通过`,
          status === 'passed' ? 'ok' : 'warn',
        );
        return;
      }
      if (attempt < maxVerifyPolls) {
        const timer = setTimeout(() => pollVerifyLoop(pid, verificationId, attempt + 1), pollIntervalMs);
        verifyTimers.set(pid, timer);
      }
    } catch (err) {
      if (!state.destroyed) {
        state.verifyState.set(pid, {
          running: false,
          verificationId,
          error: String((err && err.message) || err || '查询验收进度失败'),
          data: null,
          polls: attempt,
        });
        render();
      }
    }
  }

  async function startVerifyLoop(pid) {
    stopVerifyTimer(pid);
    state.activePanel.set(pid, 'verify');
    state.verifyState.set(pid, {
      running: true,
      verificationId: '',
      error: '',
      data: { status: 'starting', stages: [] },
      polls: 0,
    });
    render();
    try {
      const res = await apiPost(`/api/harnesses/${encodeURIComponent(pid)}/verify-loop`, {
        origin: 'native',
        targetPlatform: pid,
      });
      if (state.destroyed) return;
      if (!res || res.ok === false || !res.verificationId) {
        state.verifyState.set(pid, {
          running: false,
          verificationId: '',
          error: String((res && (res.error || res.message)) || '未能启动实测闭环验收'),
          data: res || null,
          polls: 0,
        });
        render();
        return;
      }
      state.verifyState.set(pid, {
        running: true,
        verificationId: String(res.verificationId),
        error: '',
        data: res,
        polls: 0,
      });
      render();
      await pollVerifyLoop(pid, String(res.verificationId), 1);
    } catch (err) {
      if (!state.destroyed) {
        state.verifyState.set(pid, {
          running: false,
          verificationId: '',
          error: String((err && err.message) || err || '未能启动实测闭环验收'),
          data: null,
          polls: 0,
        });
        render();
      }
    }
  }

  function renderEvidenceBreakdownChips(breakdown) {
    return el(
      doc,
      'div',
      { className: 'ho-ev-chips' },
      EVIDENCE_KEYS.map(({ key, label }) => {
        const st = breakdown[key] || 'unknown';
        const sym = st === 'verified' ? '✓' : (st === 'failed' ? '✕' : '—');
        return el(doc, 'span', {
          className: 'ho-ev-chip',
          dataset: { evidenceKey: key, state: st },
          text: `${sym} ${label}`,
        });
      }),
    );
  }

  function renderEvidenceDrawer(host) {
    const bodyChildren = [];
    if (host.legacyFallback) {
      bodyChildren.push(
        el(doc, 'div', {
          className: 'ho-card-meta',
          text: `旧版探测回执：installed=${host.legacyRawInstalled ? 'true' : 'false'} · connected=${host.legacyRawConnected ? 'true' : 'false'}（未提供单实例实测证据，拒绝升档为全链路绿灯）`,
        }),
      );
    }

    if (host.instances.length > 1) {
      bodyChildren.push(
        el(doc, 'div', {
          className: 'ho-card-meta',
          text: `检测到 ${host.instances.length} 个独立实例：证据严格按单实例隔离归属，禁止跨实例拼凑绿灯。`,
        }),
      );
    }

    if (host.instances.length === 0 && !host.legacyFallback) {
      bodyChildren.push(
        el(doc, 'div', {
          className: 'ho-card-meta',
          text: '当前无已登记运行实例。完成宿主侧 MCP 实测探针或桥接握手后，将按 (hostInstanceId, protocolVersion, connectionEpoch) 展示逐项证据。',
        }),
      );
    }

    for (const inst of host.instances) {
      const instMeta = LINK_STATE_META[inst.linkState] || LINK_STATE_META.not_installed;
      const instItems = [
        el(doc, 'div', { className: 'ho-kv-list' }, [
          el(doc, 'div', { className: 'ho-kv' }, [
            el(doc, 'div', { className: 'ho-kv-k', text: 'hostInstanceId' }),
            el(doc, 'div', { className: 'ho-kv-v ho-mono', text: inst.hostInstanceId }),
          ]),
          el(doc, 'div', { className: 'ho-kv' }, [
            el(doc, 'div', { className: 'ho-kv-k', text: 'protocolVersion' }),
            el(doc, 'div', { className: 'ho-kv-v ho-mono', text: inst.protocolVersion }),
          ]),
          el(doc, 'div', { className: 'ho-kv' }, [
            el(doc, 'div', { className: 'ho-kv-k', text: '更新时间' }),
            el(doc, 'div', { className: 'ho-kv-v', text: formatTime(inst.updatedAt) }),
          ]),
          el(doc, 'div', { className: 'ho-kv' }, [
            el(doc, 'div', { className: 'ho-kv-k', text: '实例状态' }),
            el(doc, 'div', { className: 'ho-kv-v', text: `${instMeta.icon} ${instMeta.label}` }),
          ]),
        ]),
        renderEvidenceBreakdownChips(inst.breakdown),
      ];
      if (inst.reasonCodes.length > 0) {
        instItems.push(
          el(doc, 'div', {
            className: 'ho-card-meta ho-mono',
            text: `reasonCodes: ${inst.reasonCodes.join(', ')}`,
          }),
        );
      }
      bodyChildren.push(
        el(doc, 'div', { className: 'ho-drawer', dataset: { instanceId: inst.hostInstanceId } }, instItems),
      );
    }

    if (host.reasonCodes.length > 0) {
      bodyChildren.push(
        el(doc, 'div', {
          className: 'ho-card-meta ho-mono',
          text: `平台原因码 (reasonCodes): ${host.reasonCodes.join(', ')}`,
        }),
      );
    }

    if (host.requirements.length > 0) {
      bodyChildren.push(
        el(doc, 'div', {
          className: 'ho-card-meta',
          text: `前提条件：${host.requirements.join(' · ')}`,
        }),
      );
    }

    return el(doc, 'div', { className: 'ho-drawer', dataset: { drawer: 'evidence' } }, bodyChildren);
  }

  function renderActiveActionPanel(host) {
    const pid = host.platformId;
    const panel = state.activePanel.get(pid);
    if (!panel) return null;

    if (panel === 'prompt') {
      const entry = state.promptBundles.get(pid) || { loading: false, error: '', data: null };
      const children = [
        el(doc, 'div', { className: 'ho-card-top' }, [
          el(doc, 'strong', { text: 'AI 自动接入提示词预览（无明文令牌）' }),
          el(doc, 'button', {
            type: 'button',
            className: 'ho-btn',
            text: '关闭',
            on: { click: () => { state.activePanel.delete(pid); render(); } },
          }),
        ]),
      ];
      if (entry.loading) {
        children.push(el(doc, 'div', { className: 'ho-card-meta', text: '正在获取版本化接入提示词…' }));
      } else if (entry.error) {
        children.push(el(doc, 'div', { className: 'ho-banner', dataset: { tone: 'err' }, text: entry.error }));
      } else if (entry.data) {
        const d = entry.data;
        const markdown = sanitizeMcpSnippet(d.markdown || d.prompt || '');
        children.push(
          el(doc, 'div', { className: 'ho-kv-list' }, [
            el(doc, 'div', { className: 'ho-kv' }, [
              el(doc, 'div', { className: 'ho-kv-k', text: 'promptVersion / bundleVersion' }),
              el(doc, 'div', { className: 'ho-kv-v ho-mono', text: `${d.promptVersion || '—'} / ${d.bundleVersion || '—'}` }),
            ]),
            el(doc, 'div', { className: 'ho-kv' }, [
              el(doc, 'div', { className: 'ho-kv-k', text: '实际监听端点' }),
              el(doc, 'div', { className: 'ho-kv-v ho-mono', text: String(d.endpoint || d.mcpEndpoint || '—') }),
            ]),
            el(doc, 'div', { className: 'ho-kv' }, [
              el(doc, 'div', { className: 'ho-kv-k', text: '凭据方式' }),
              el(doc, 'div', { className: 'ho-kv-v', text: String(d.credentialMode || '凭据引用 / 本地受管中继') }),
            ]),
          ]),
        );
        children.push(el(doc, 'pre', { className: 'ho-pre', dataset: { preview: 'prompt-markdown' }, text: markdown }));
        children.push(
          el(doc, 'div', { className: 'ho-actions' }, [
            el(doc, 'button', {
              type: 'button',
              className: 'ho-btn ho-btn-primary',
              dataset: { action: 'copy-prompt-markdown', hostId: pid },
              text: '复制 Markdown 提示词',
              on: {
                click: async () => {
                  await copyFn(markdown);
                  toast(`已复制 ${host.name} 的 AI 自接入提示词`, 'ok');
                },
              },
            }),
          ]),
        );
      }
      return el(doc, 'div', { className: 'ho-drawer', dataset: { panel: 'prompt' } }, children);
    }

    if (panel === 'mcp') {
      const mcp = host.mcpConfig || {};
      const snippet = sanitizeMcpSnippet(
        mcp.snippet || JSON.stringify({
          mcpServers: {
            'agent-soul': {
              transport: mcp.transport || 'streamable-http',
              url: 'http://127.0.0.1:7310/mcp',
              headers: { 'X-Soul-Token': 'env:AGENT_SOUL_TOKEN' },
            },
          },
        }, null, 2),
      );
      const children = [
        el(doc, 'div', { className: 'ho-card-top' }, [
          el(doc, 'strong', { text: `MCP 安全配置片段（${mcp.format || 'json'} · 仅凭据引用）` }),
          el(doc, 'button', {
            type: 'button',
            className: 'ho-btn',
            text: '关闭',
            on: { click: () => { state.activePanel.delete(pid); render(); } },
          }),
        ]),
        el(doc, 'div', {
          className: 'ho-card-meta',
          text: `目标文件：${mcp.targetFile || '按宿主当前版本配置入口'} · 严禁写入明文令牌，请使用环境变量、受信 header helper 或本地 stdio 中继。`,
        }),
        el(doc, 'pre', { className: 'ho-pre', dataset: { preview: 'mcp-snippet' }, text: snippet }),
        el(doc, 'div', { className: 'ho-actions' }, [
          el(doc, 'button', {
            type: 'button',
            className: 'ho-btn ho-btn-primary',
            dataset: { action: 'copy-mcp-snippet', hostId: pid },
            text: '复制安全配置',
            on: {
              click: async () => {
                await copyFn(snippet);
                toast(`已复制 ${host.name} 的安全 MCP 配置`, 'ok');
              },
            },
          }),
          mcp.cliCommand
            ? el(doc, 'button', {
                type: 'button',
                className: 'ho-btn',
                dataset: { action: 'copy-mcp-cli', hostId: pid },
                text: '复制 CLI 命令',
                on: {
                  click: async () => {
                    await copyFn(mcp.cliCommand);
                    toast(`已复制 ${host.name} 的 CLI 命令`, 'ok');
                  },
                },
              })
            : null,
        ]),
      ];
      return el(doc, 'div', { className: 'ho-drawer', dataset: { panel: 'mcp' } }, children);
    }

    if (panel === 'pairing') {
      const pState = state.pairingState.get(pid) || { busy: false, error: '', message: '', data: null };
      const pairing = pState.data || host.pairing;
      const children = [
        el(doc, 'div', { className: 'ho-card-top' }, [
          el(doc, 'strong', { text: 'Ed25519 配对公钥与授权状态' }),
          el(doc, 'button', {
            type: 'button',
            className: 'ho-btn',
            text: '关闭',
            on: { click: () => { state.activePanel.delete(pid); render(); } },
          }),
        ]),
        el(doc, 'div', {
          className: 'ho-card-meta',
          text: '仅展示公钥指纹与授权状态；私钥仅保存在宿主侧受限凭据存储，永不回传或展示。',
        }),
        el(doc, 'div', { className: 'ho-kv-list' }, [
          el(doc, 'div', { className: 'ho-kv' }, [
            el(doc, 'div', { className: 'ho-kv-k', text: '授权状态' }),
            el(doc, 'div', { className: 'ho-kv-v', text: pairing.statusLabel }),
          ]),
          el(doc, 'div', { className: 'ho-kv' }, [
            el(doc, 'div', { className: 'ho-kv-k', text: 'keyId' }),
            el(doc, 'div', { className: 'ho-kv-v ho-mono', text: pairing.keyId }),
          ]),
          el(doc, 'div', { className: 'ho-kv' }, [
            el(doc, 'div', { className: 'ho-kv-k', text: '公钥短指纹' }),
            el(doc, 'div', { className: 'ho-kv-v ho-mono', text: pairing.fingerprint }),
          ]),
          el(doc, 'div', { className: 'ho-kv' }, [
            el(doc, 'div', { className: 'ho-kv-k', text: '有效期' }),
            el(doc, 'div', { className: 'ho-kv-v', text: formatTime(pairing.expiresAt) }),
          ]),
        ]),
      ];
      if (pState.error) {
        children.push(el(doc, 'div', { className: 'ho-banner', dataset: { tone: 'err' }, text: pState.error }));
      } else if (pState.message) {
        children.push(el(doc, 'div', { className: 'ho-banner', dataset: { tone: 'ok' }, text: pState.message }));
      }
      children.push(
        el(doc, 'div', { className: 'ho-actions' }, [
          el(doc, 'button', {
            type: 'button',
            className: 'ho-btn ho-btn-primary',
            disabled: pState.busy,
            dataset: { pairAction: 'begin', hostId: pid },
            text: '开始配对 (begin)',
            on: { click: () => runPairingAction(pid, 'begin') },
          }),
          el(doc, 'button', {
            type: 'button',
            className: 'ho-btn ho-btn-ok',
            disabled: pState.busy,
            dataset: { pairAction: 'confirm', hostId: pid },
            text: '确认配对 (confirm)',
            on: { click: () => runPairingAction(pid, 'confirm') },
          }),
          el(doc, 'button', {
            type: 'button',
            className: 'ho-btn ho-btn-warn',
            disabled: pState.busy,
            dataset: { pairAction: 'rotate', hostId: pid },
            text: '轮换密钥 (rotate)',
            on: { click: () => runPairingAction(pid, 'rotate') },
          }),
          el(doc, 'button', {
            type: 'button',
            className: 'ho-btn ho-btn-danger',
            disabled: pState.busy,
            dataset: { pairAction: 'revoke', hostId: pid },
            text: '吊销密钥 (revoke)',
            on: { click: () => runPairingAction(pid, 'revoke') },
          }),
        ]),
      );
      return el(doc, 'div', { className: 'ho-drawer', dataset: { panel: 'pairing' } }, children);
    }

    if (panel === 'verify') {
      const vState = state.verifyState.get(pid) || { running: false, verificationId: '', error: '', data: null };
      const d = vState.data && typeof vState.data === 'object' ? vState.data : {};
      const stages = Array.isArray(d.stages) ? d.stages : [];
      const receipt = d.receipt && typeof d.receipt === 'object' ? d.receipt : null;
      const children = [
        el(doc, 'div', { className: 'ho-card-top' }, [
          el(doc, 'strong', { text: `实测闭环验收${vState.verificationId ? ` · ${vState.verificationId}` : ''}` }),
          el(doc, 'button', {
            type: 'button',
            className: 'ho-btn',
            text: '关闭',
            on: {
              click: () => {
                stopVerifyTimer(pid);
                state.activePanel.delete(pid);
                render();
              },
            },
          }),
        ]),
        el(doc, 'div', {
          className: 'ho-card-meta',
          text: vState.running
            ? '正在轮询独立 verifier 分阶段实测证据（默认验证 native → 当前宿主实例）…'
            : `验收状态：${String(d.status || '待启动')}`,
        }),
      ];
      if (vState.error) {
        children.push(el(doc, 'div', { className: 'ho-banner', dataset: { tone: 'err' }, text: vState.error }));
      }
      if (stages.length > 0) {
        children.push(
          el(
            doc,
            'ul',
            { className: 'cq-timeline' },
            stages.map((st) => {
              const ok = st.status === 'passed' || st.ok === true;
              const bad = st.status === 'failed' || st.ok === false;
              const prefix = ok ? '✓' : (bad ? '✕' : '…');
              const ts = st.at ? ` [${formatTime(st.at)}]` : '';
              const detail = st.detail || st.reason ? ` — ${st.detail || st.reason}` : '';
              return el(doc, 'li', {
                className: 'cq-timeline-item ho-mono',
                text: `${prefix} ${st.name || st.stage || 'stage'}${ts}${detail}`,
              });
            }),
          ),
        );
      }
      if (receipt) {
        const bytesOk = Number(receipt.byteLength) === 9 && receipt.exactContent === 'BRIDGE_OK' && !receipt.hasBom && !receipt.hasNewline;
        children.push(
          el(doc, 'div', { className: 'ho-banner', dataset: { tone: bytesOk ? 'ok' : 'err' } }, [
            el(doc, 'span', {
              text: bytesOk
                ? 'receipt.txt 9 字节精确验真通过：BRIDGE_OK（9 ASCII 字节 · 无 BOM · 无换行 · 无额外产物）'
                : `receipt.txt 验真失败：byteLength=${String(receipt.byteLength ?? '—')} · hasBom=${String(Boolean(receipt.hasBom))} · hasNewline=${String(Boolean(receipt.hasNewline))}`,
            }),
          ]),
        );
        children.push(
          el(doc, 'div', { className: 'ho-kv-list' }, [
            el(doc, 'div', { className: 'ho-kv' }, [
              el(doc, 'div', { className: 'ho-kv-k', text: 'fileSha256' }),
              el(doc, 'div', { className: 'ho-kv-v ho-mono', text: String(receipt.fileSha256 || '—') }),
            ]),
            el(doc, 'div', { className: 'ho-kv' }, [
              el(doc, 'div', { className: 'ho-kv-k', text: 'approvalId / runId' }),
              el(doc, 'div', { className: 'ho-kv-v ho-mono', text: `${receipt.approvalId || '—'} / ${receipt.runId || '—'}` }),
            ]),
            el(doc, 'div', { className: 'ho-kv' }, [
              el(doc, 'div', { className: 'ho-kv-k', text: 'revisionHash' }),
              el(doc, 'div', { className: 'ho-kv-v ho-mono', text: String(receipt.revisionHash || '—') }),
            ]),
          ]),
        );
      }
      return el(doc, 'div', { className: 'ho-drawer', dataset: { panel: 'verify' } }, children);
    }

    return null;
  }

  function renderHostCard(host) {
    const pid = host.platformId;
    const expanded = state.expandedEvidence.has(pid);
    const meta = host.stateMeta;

    const titleNode = selectable
      ? el(doc, 'label', { className: 'cq-review-box' }, [
          el(doc, 'input', {
            className: 'ho-checkbox',
            attrs: { type: 'checkbox' },
            checked: state.selectedHosts.has(pid),
            dataset: { selectHost: pid },
            on: {
              change: (ev) => {
                if (ev.target && ev.target.checked) state.selectedHosts.add(pid);
                else state.selectedHosts.delete(pid);
                if (onSelectionChange) onSelectionChange(Array.from(state.selectedHosts));
              },
            },
          }),
          el(doc, 'span', { className: 'ho-card-name', text: host.name }),
        ])
      : el(doc, 'div', { className: 'ho-card-name', text: host.name });

    const cardChildren = [
      el(doc, 'div', { className: 'ho-card-top' }, [
        el(doc, 'div', {}, [
          titleNode,
          el(doc, 'div', { className: 'ho-card-meta', text: host.subtitle }),
        ]),
        el(doc, 'span', {
          className: 'ho-badge',
          dataset: { linkState: host.linkState, tone: meta.tone },
          text: `${meta.icon} ${meta.label}`,
        }),
      ]),
      renderEvidenceBreakdownChips(host.breakdown),
      el(doc, 'div', { className: 'ho-actions' }, [
        el(doc, 'button', {
          type: 'button',
          className: 'ho-btn ho-btn-primary',
          dataset: { action: 'onboarding-prompt', hostId: pid },
          text: '复制 AI 自动接入提示词',
          on: { click: () => openOnboardingPrompt(pid) },
        }),
        el(doc, 'button', {
          type: 'button',
          className: 'ho-btn',
          dataset: { action: 'copy-mcp', hostId: pid },
          text: '复制 MCP 配置',
          on: {
            click: async () => {
              state.activePanel.set(pid, 'mcp');
              render();
              if (host.mcpConfig && host.mcpConfig.snippet) {
                await copyFn(host.mcpConfig.snippet);
                toast(`已复制 ${host.name} 的安全 MCP 配置`, 'ok');
              }
            },
          },
        }),
        el(doc, 'button', {
          type: 'button',
          className: 'ho-btn',
          dataset: { action: 'pairing', hostId: pid },
          text: '配对密钥 / 状态',
          on: {
            click: () => {
              state.activePanel.set(pid, state.activePanel.get(pid) === 'pairing' ? '' : 'pairing');
              if (!state.activePanel.get(pid)) state.activePanel.delete(pid);
              render();
            },
          },
        }),
        el(doc, 'button', {
          type: 'button',
          className: 'ho-btn ho-btn-ok',
          dataset: { action: 'verify-loop', hostId: pid },
          text: '实测闭环验收',
          on: { click: () => startVerifyLoop(pid) },
        }),
        el(doc, 'button', {
          type: 'button',
          className: 'ho-btn',
          attrs: { 'aria-expanded': expanded ? 'true' : 'false' },
          dataset: { action: 'toggle-evidence', hostId: pid },
          text: expanded ? '收起实例证据' : `展开实例证据 (${host.instances.length})`,
          on: {
            click: () => {
              if (state.expandedEvidence.has(pid)) state.expandedEvidence.delete(pid);
              else state.expandedEvidence.add(pid);
              render();
            },
          },
        }),
      ]),
    ];

    if (expanded) {
      cardChildren.push(renderEvidenceDrawer(host));
    }

    const activePanelNode = renderActiveActionPanel(host);
    if (activePanelNode) {
      cardChildren.push(activePanelNode);
    }

    return el(
      doc,
      'article',
      {
        className: 'ho-card',
        dataset: {
          hostId: pid,
          hostGroup: host.group,
          linkState: host.linkState,
        },
      },
      cardChildren,
    );
  }

  function render() {
    if (state.destroyed) return;
    clearNode(container);

    const m = state.model;
    const summaryText = m.isLegacyCore
      ? '旧版 Core · 旧版状态，待验真'
      : `全链路 ${m.counts.full_linked} · 仅 MCP ${m.counts.mcp_only} · 待接入 ${m.counts.installed_unlinked} · 未安装 ${m.counts.not_installed}`;

    const rootChildren = [
      el(doc, 'div', { className: 'ho-toolbar' }, [
        el(doc, 'div', {}, [
          el(doc, 'h3', { className: 'ho-title', text: '多宿主接入中心（5 主平台 + 2 兼容宿主）' }),
          el(doc, 'p', {
            className: 'ho-sub',
            text: '四态验真按单实例归属：未安装 / 已安装待接入 / 仅 MCP 已验真 / 全链路已接入（绝不跨实例拼凑绿灯）。',
          }),
        ]),
        el(doc, 'div', { className: 'ho-actions' }, [
          el(doc, 'span', {
            className: 'ho-badge',
            dataset: { tone: m.isLegacyCore ? 'warn' : (m.counts.full_linked > 0 ? 'ok' : 'info') },
            text: state.loading ? '探测中…' : summaryText,
          }),
          el(doc, 'button', {
            type: 'button',
            className: 'ho-btn',
            disabled: state.loading,
            dataset: { action: 'refresh-hosts' },
            text: '重新探测',
            on: { click: () => refresh() },
          }),
        ]),
      ]),
    ];

    if (m.isLegacyCore) {
      rootChildren.push(
        el(doc, 'div', {
          className: 'ho-banner',
          attrs: { role: 'status', 'aria-live': 'polite' },
          dataset: { tone: 'warn', legacyFallback: 'true' },
          text: '旧版状态，待验真：当前 Core 未支持 apiVersion=2 四态实测协议，界面不会将旧版 connected 布尔值转换为全链路绿灯。',
        }),
      );
    }

    if (state.error) {
      rootChildren.push(
        el(doc, 'div', {
          className: 'ho-banner',
          attrs: { role: 'alert' },
          dataset: { tone: 'err' },
          text: `探测失败：${state.error}`,
        }),
      );
    }

    rootChildren.push(
      el(doc, 'section', { dataset: { hostSection: 'primary' } }, [
        el(doc, 'div', { className: 'ho-group-head' }, [
          el(doc, 'h4', { className: 'ho-group-title', text: '主平台宿主（5 项）' }),
          el(doc, 'span', { className: 'ho-group-hint', text: 'Codex · Claude Code · Antigravity · OpenCode · Generic MCP Agent' }),
        ]),
        el(doc, 'div', { className: 'ho-grid' }, m.primary.map(renderHostCard)),
      ]),
    );

    rootChildren.push(
      el(doc, 'section', { dataset: { hostSection: 'legacy' } }, [
        el(doc, 'div', { className: 'ho-group-head' }, [
          el(doc, 'h4', { className: 'ho-group-title', text: '兼容旧宿主（2 项）' }),
          el(doc, 'span', { className: 'ho-group-hint', text: 'DSH Desktop · ZCode（沿用相同配对、ECHO 与作业门禁）' }),
        ]),
        el(doc, 'div', { className: 'ho-grid' }, m.legacy.map(renderHostCard)),
      ]),
    );

    const root = el(
      doc,
      'div',
      {
        className: 'ho-root',
        dataset: { component: 'HostOnboardingCenter', apiVersion: String(m.apiVersion) },
      },
      rootChildren,
    );
    container.appendChild(root);
  }

  function onKeyDown(ev) {
    if (ev && ev.key === 'Escape' && state.activePanel.size > 0) {
      stopAllTimers();
      state.activePanel.clear();
      render();
    }
  }
  if (typeof container.addEventListener === 'function') {
    container.addEventListener('keydown', onKeyDown);
  }

  render();
  if (options.autoLoad !== false) {
    refresh();
  }

  return {
    refresh,
    openOnboardingPrompt,
    runPairingAction,
    startVerifyLoop,
    getState: () => ({
      apiVersion: state.model.apiVersion,
      isLegacyCore: state.model.isLegacyCore,
      counts: { ...state.model.counts },
      selectedHosts: Array.from(state.selectedHosts),
    }),
    destroy: () => {
      state.destroyed = true;
      stopAllTimers();
      if (typeof container.removeEventListener === 'function') {
        container.removeEventListener('keydown', onKeyDown);
      }
      clearNode(container);
    },
  };
}

/**
 * 挂载「跨宿主协调队列」复用组件。
 * 严格约束：
 *   - 脱敏草稿以 textContent 纯文本渲染（绝不注入 HTML）
 *   - Approve / Reject 仅在匹配来源且用户确认本地审阅时启用；审阅期间 revisionHash 变化立即锁定
 *   - 紧急暂停 / 恢复按钮始终可见，明确区分 queued / interrupted / awaiting_origin 作业
 */
export function mountCoordinationQueue(container, options = {}) {
  if (!container) {
    return {
      refresh: async () => [],
      destroy: () => {},
      getState: () => null,
    };
  }

  const doc = resolveDoc(container, options);
  if (!doc) {
    return {
      refresh: async () => [],
      destroy: () => {},
      getState: () => null,
    };
  }
  injectHostOnboardingStyles(doc);

  const apiGet = typeof options.apiGet === 'function' ? options.apiGet : defaultApiGet;
  const apiPost = typeof options.apiPost === 'function' ? options.apiPost : defaultApiPost;
  const toast = typeof options.toast === 'function' ? options.toast : () => {};
  const currentOriginInstanceId = String(options.currentOriginInstanceId || '');
  const onSignDecision = typeof options.onSignDecision === 'function' ? options.onSignDecision : null;

  const state = {
    destroyed: false,
    loading: false,
    busyAction: false,
    error: '',
    notice: '',
    paused: false,
    filter: 'awaiting_origin',
    jobs: [],
    selectedJobId: '',
    reviewByJob: new Map(), // jobId -> { reviewedRevisionHash, confirmed }
  };

  function getSelectedJob() {
    return state.jobs.find((j) => j.jobId === state.selectedJobId) || null;
  }

  function syncReviewSnapshots(nextJobs) {
    for (const job of nextJobs) {
      const existing = state.reviewByJob.get(job.jobId);
      if (existing && existing.reviewedRevisionHash && job.revisionHash && existing.reviewedRevisionHash !== job.revisionHash) {
        // 审阅期间 revisionHash 变更：立即撤销确认态，保留旧 reviewedRevisionHash 以触发显式漂移警示
        existing.confirmed = false;
      }
    }
  }

  async function refresh() {
    if (state.destroyed) return state.jobs;
    state.loading = true;
    state.error = '';
    render();
    try {
      const res = await apiGet('/api/federation/jobs');
      if (state.destroyed) return state.jobs;
      if (res && res.ok === false && res.error) {
        state.error = String(res.error);
      } else {
        const rawJobs = Array.isArray(res && res.jobs) ? res.jobs : [];
        const nextJobs = rawJobs.map(normalizeCoordinationJob);
        syncReviewSnapshots(nextJobs);
        state.paused = Boolean(res && res.paused);
        state.jobs = nextJobs;
        const visible = filterCoordinationJobs(state.jobs, state.filter, currentOriginInstanceId);
        if (!state.selectedJobId || !state.jobs.some((j) => j.jobId === state.selectedJobId)) {
          const first = visible[0] || state.jobs[0] || null;
          state.selectedJobId = first ? first.jobId : '';
          if (first && !state.reviewByJob.has(first.jobId)) {
            state.reviewByJob.set(first.jobId, {
              reviewedRevisionHash: first.revisionHash,
              confirmed: false,
            });
          }
        }
      }
    } catch (err) {
      if (!state.destroyed) state.error = String((err && err.message) || err || '加载跨宿主协调队列失败');
    } finally {
      state.loading = false;
      if (!state.destroyed) render();
    }
    return state.jobs;
  }

  function selectJob(jobId) {
    state.selectedJobId = jobId;
    const job = getSelectedJob();
    if (job && !state.reviewByJob.has(job.jobId)) {
      state.reviewByJob.set(job.jobId, {
        reviewedRevisionHash: job.revisionHash,
        confirmed: false,
      });
    }
    state.notice = '';
    render();
  }

  function acknowledgeLatestRevision(job) {
    if (!job) return;
    state.reviewByJob.set(job.jobId, {
      reviewedRevisionHash: job.revisionHash,
      confirmed: false,
    });
    state.notice = '已载入最新修订版本，请重新审阅草稿并勾选本地确认。';
    render();
  }

  async function togglePause() {
    if (state.busyAction) return;
    state.busyAction = true;
    state.error = '';
    state.notice = '';
    render();
    try {
      const nextPaused = !state.paused;
      const res = await apiPost('/api/federation/coordination/pause', { paused: nextPaused });
      if (state.destroyed) return;
      if (!res || res.ok === false) {
        state.error = String((res && (res.error || res.message)) || '切换紧急暂停状态失败');
      } else {
        state.paused = Boolean(res.paused !== undefined ? res.paused : nextPaused);
        state.notice = state.paused
          ? '已紧急暂停跨宿主协调执行（只读查看仍可用；恢复后不会自动重放审批或执行旧作业）。'
          : '已恢复跨宿主协调调度（既有等待与中断作业不会自动重放）。';
        toast(state.paused ? '已紧急暂停跨宿主协调' : '已恢复跨宿主协调', state.paused ? 'warn' : 'ok');
      }
    } catch (err) {
      if (!state.destroyed) state.error = String((err && err.message) || err || '切换紧急暂停状态失败');
    } finally {
      state.busyAction = false;
      if (!state.destroyed) render();
    }
  }

  async function submitDecision(choice) {
    const job = getSelectedJob();
    if (!job) return;
    const rev = state.reviewByJob.get(job.jobId) || { reviewedRevisionHash: job.revisionHash, confirmed: false };
    const gate = evaluateDecisionGate(job, rev, {
      currentOriginInstanceId,
      paused: state.paused,
    });
    if ((choice === 'approve' && !gate.canApprove) || (choice === 'reject' && !gate.canReject)) {
      state.error = gate.reason || '当前不满足签署条件';
      render();
      return;
    }

    state.busyAction = true;
    state.error = '';
    state.notice = '';
    render();
    try {
      let signedPayload = {
        choice,
        jobId: job.jobId,
        revisionHash: job.revisionHash,
        ref: job.ref,
        approvalId: job.approvalId,
        localReviewConfirmed: true,
      };
      if (onSignDecision) {
        const extra = await onSignDecision(job, choice);
        if (extra && typeof extra === 'object') {
          signedPayload = { ...signedPayload, ...extra };
        }
      }
      const res = await apiPost(`/api/federation/jobs/${encodeURIComponent(job.jobId)}/decision`, signedPayload);
      if (state.destroyed) return;
      if (!res || res.ok === false) {
        state.error = String((res && (res.error || res.message)) || '提交审批决定失败');
      } else {
        state.notice = `已提交 ${choice === 'approve' ? '批准' : '拒绝'} 决定${res.auditId ? `（auditId: ${res.auditId}）` : ''}。`;
        toast(choice === 'approve' ? '已提交批准签署' : '已提交拒绝决定', 'ok');
        await refresh();
        return;
      }
    } catch (err) {
      if (!state.destroyed) state.error = String((err && err.message) || err || '提交审批决定失败');
    } finally {
      state.busyAction = false;
      if (!state.destroyed) render();
    }
  }

  async function cancelJob(jobId) {
    if (state.busyAction) return;
    state.busyAction = true;
    state.error = '';
    render();
    try {
      const res = await apiPost(`/api/federation/jobs/${encodeURIComponent(jobId)}/cancel`, { jobId });
      if (state.destroyed) return;
      if (!res || res.ok === false) {
        state.error = String((res && (res.error || res.message)) || '定点取消作业失败');
      } else {
        state.notice = `已发起定点取消（jobId: ${jobId}）。`;
        toast('已发起定点取消', 'warn');
        await refresh();
        return;
      }
    } catch (err) {
      if (!state.destroyed) state.error = String((err && err.message) || err || '定点取消作业失败');
    } finally {
      state.busyAction = false;
      if (!state.destroyed) render();
    }
  }

  function renderJobDetail(job) {
    if (!job) {
      return el(doc, 'div', { className: 'cq-panel', dataset: { panel: 'job-detail' } }, [
        el(doc, 'div', { className: 'cq-sub', text: '请选择左侧作业以查看来源/目标实例、脱敏草稿、执行范围与审计时间线。' }),
      ]);
    }

    const rev = state.reviewByJob.get(job.jobId) || { reviewedRevisionHash: job.revisionHash, confirmed: false };
    const gate = evaluateDecisionGate(job, rev, {
      currentOriginInstanceId,
      paused: state.paused,
    });
    const ttl = formatRemainingTtl(job.expiresAt);

    const children = [
      el(doc, 'div', { className: 'ho-card-top' }, [
        el(doc, 'div', {}, [
          el(doc, 'h4', { className: 'ho-card-name', text: job.title }),
          el(doc, 'div', { className: 'ho-card-meta ho-mono', text: `jobId: ${job.jobId} · ref: ${job.ref}` }),
        ]),
        el(doc, 'span', {
          className: 'cq-badge',
          dataset: { jobStatus: job.status, tone: job.statusMeta.tone },
          text: job.statusMeta.label,
        }),
      ]),
      el(doc, 'div', { className: 'cq-kv-grid' }, [
        el(doc, 'div', { className: 'cq-kv' }, [
          el(doc, 'div', { className: 'cq-kv-k', text: '来源实例 (origin)' }),
          el(doc, 'div', { className: 'cq-kv-v cq-mono', text: job.originInstanceId }),
        ]),
        el(doc, 'div', { className: 'cq-kv' }, [
          el(doc, 'div', { className: 'cq-kv-k', text: '目标实例 (target)' }),
          el(doc, 'div', { className: 'cq-kv-v cq-mono', text: job.targetInstanceId }),
        ]),
        el(doc, 'div', { className: 'cq-kv' }, [
          el(doc, 'div', { className: 'cq-kv-k', text: '工作区别名 (workspace)' }),
          el(doc, 'div', { className: 'cq-kv-v cq-mono', text: job.workspaceAlias }),
        ]),
        el(doc, 'div', { className: 'cq-kv' }, [
          el(doc, 'div', { className: 'cq-kv-k', text: '审批期限 (TTL)' }),
          el(doc, 'div', { className: 'cq-kv-v', text: ttl.text }),
        ]),
        el(doc, 'div', { className: 'cq-kv' }, [
          el(doc, 'div', { className: 'cq-kv-k', text: '授权动作 (operations)' }),
          el(doc, 'div', { className: 'cq-kv-v cq-mono', text: job.operations.length ? job.operations.join(', ') : '—' }),
        ]),
        el(doc, 'div', { className: 'cq-kv' }, [
          el(doc, 'div', { className: 'cq-kv-k', text: '相对路径范围 (scope)' }),
          el(doc, 'div', {
            className: 'cq-kv-v cq-mono',
            text: job.scope.paths.length ? job.scope.paths.join(', ') : '（未声明相对路径）',
          }),
        ]),
      ]),
      el(doc, 'div', { className: 'cq-detail-block' }, [
        el(doc, 'div', { className: 'cq-kv-k', text: '完整修订摘要 (revisionHash · RFC 8785 SHA-256)' }),
        el(doc, 'div', { className: 'cq-kv-v cq-mono', dataset: { field: 'revision-hash' }, text: job.revisionHash || '—' }),
      ]),
      el(doc, 'div', { className: 'cq-detail-block' }, [
        el(doc, 'div', { className: 'cq-kv-k', text: '脱敏草稿（严格纯文本渲染，禁止 HTML 执行）' }),
        el(doc, 'pre', {
          className: 'cq-pre',
          dataset: { field: 'draft-text' },
          text: job.draftText || '（暂无草稿内容）',
        }),
      ]),
    ];

    if (gate.revisionDrifted) {
      children.push(
        el(doc, 'div', {
          className: 'cq-banner',
          attrs: { role: 'alert' },
          dataset: { tone: 'err', revisionDrift: 'true' },
        }, [
          el(doc, 'span', { text: gate.reason }),
          el(doc, 'button', {
            type: 'button',
            className: 'cq-btn cq-btn-warn',
            dataset: { action: 'ack-revision' },
            text: '重新审阅此版本',
            on: { click: () => acknowledgeLatestRevision(job) },
          }),
        ]),
      );
    }

    if (job.status === 'awaiting_origin') {
      const originMatched = isJobMatchingOrigin(job, currentOriginInstanceId);
      children.push(
        el(doc, 'div', { className: 'cq-detail-block', dataset: { section: 'decision-controls' } }, [
          el(doc, 'label', { className: 'cq-review-box' }, [
            el(doc, 'input', {
              className: 'cq-checkbox',
              attrs: { type: 'checkbox' },
              checked: Boolean(rev.confirmed),
              disabled: !originMatched || gate.revisionDrifted || ttl.expired,
              dataset: { action: 'confirm-review' },
              on: {
                change: (ev) => {
                  state.reviewByJob.set(job.jobId, {
                    reviewedRevisionHash: rev.reviewedRevisionHash || job.revisionHash,
                    confirmed: Boolean(ev.target && ev.target.checked),
                  });
                  render();
                },
              },
            }),
            el(doc, 'span', {
              text: '我已在本地核对上述脱敏草稿、工作区、操作与路径范围，确认通过本机受信签署器对此 revisionHash 执行决定。',
            }),
          ]),
          gate.reason && !gate.revisionDrifted
            ? el(doc, 'div', { className: 'ho-card-meta', text: gate.reason })
            : null,
          el(doc, 'div', { className: 'cq-actions' }, [
            el(doc, 'button', {
              type: 'button',
              className: 'cq-btn cq-btn-ok',
              disabled: state.busyAction || !gate.canApprove,
              dataset: { action: 'approve', jobId: job.jobId },
              text: 'Approve（批准并签署）',
              on: { click: () => submitDecision('approve') },
            }),
            el(doc, 'button', {
              type: 'button',
              className: 'cq-btn cq-btn-danger',
              disabled: state.busyAction || !gate.canReject,
              dataset: { action: 'reject', jobId: job.jobId },
              text: 'Reject（拒绝）',
              on: { click: () => submitDecision('reject') },
            }),
          ]),
        ]),
      );
    } else if (job.status === 'executing' || job.status === 'execution_queued') {
      children.push(
        el(doc, 'div', { className: 'cq-actions' }, [
          el(doc, 'button', {
            type: 'button',
            className: 'cq-btn cq-btn-danger',
            disabled: state.busyAction,
            dataset: { action: 'cancel-job', jobId: job.jobId },
            text: '定点取消此作业',
            on: { click: () => cancelJob(job.jobId) },
          }),
        ]),
      );
    }

    children.push(
      el(doc, 'div', { className: 'cq-detail-block' }, [
        el(doc, 'div', { className: 'cq-kv-k', text: `审计时间线（${job.auditTimeline.length} 条）` }),
        job.auditTimeline.length
          ? el(
              doc,
              'ul',
              { className: 'cq-timeline' },
              job.auditTimeline.map((ev) =>
                el(doc, 'li', {
                  className: 'cq-timeline-item cq-mono',
                  text: `[${formatTime(ev.at)}] ${ev.event} · ${ev.actor}${ev.auditId ? ` (${ev.auditId})` : ''}${ev.detail ? ` — ${ev.detail}` : ''}`,
                }),
              ),
            )
          : el(doc, 'div', { className: 'ho-card-meta', text: '暂无审计事件' }),
      ]),
    );

    return el(doc, 'div', { className: 'cq-panel', dataset: { panel: 'job-detail', jobId: job.jobId } }, children);
  }

  function render() {
    if (state.destroyed) return;
    clearNode(container);

    const queuedCount = state.jobs.filter((j) => j.status === 'execution_queued').length;
    const interruptedCount = state.jobs.filter((j) => j.status === 'interrupted').length;
    const awaitingCount = state.jobs.filter((j) => j.status === 'awaiting_origin').length;
    const visibleJobs = filterCoordinationJobs(state.jobs, state.filter, currentOriginInstanceId);
    const selectedJob = getSelectedJob();

    const rootChildren = [
      el(doc, 'div', { className: 'cq-toolbar' }, [
        el(doc, 'div', {}, [
          el(doc, 'h3', { className: 'cq-title', text: '跨宿主协调审批队列' }),
          el(doc, 'p', {
            className: 'cq-sub',
            text: `等待审阅 ${awaitingCount} · 已排队 ${queuedCount} · 已中断 ${interruptedCount}（恢复不会自动重放审批或执行旧作业）`,
          }),
        ]),
        el(doc, 'div', { className: 'cq-actions' }, [
          el(doc, 'span', {
            className: 'cq-badge',
            dataset: { tone: state.paused ? 'err' : 'ok', pauseState: state.paused ? 'paused' : 'active' },
            text: state.paused ? '已紧急暂停' : '调度运行中',
          }),
          el(doc, 'button', {
            type: 'button',
            className: state.paused ? 'cq-btn cq-btn-ok' : 'cq-btn cq-btn-danger',
            disabled: state.busyAction,
            dataset: { action: 'toggle-pause' },
            text: state.paused ? '恢复调度' : '紧急暂停',
            on: { click: () => togglePause() },
          }),
          el(doc, 'button', {
            type: 'button',
            className: 'cq-btn',
            disabled: state.loading,
            dataset: { action: 'refresh-jobs' },
            text: '刷新队列',
            on: { click: () => refresh() },
          }),
        ]),
      ]),
    ];

    if (state.paused) {
      rootChildren.push(
        el(doc, 'div', {
          className: 'cq-banner',
          attrs: { role: 'status', 'aria-live': 'polite' },
          dataset: { tone: 'err' },
          text: `协调通道已紧急暂停：已排队 ${queuedCount} 项、已中断 ${interruptedCount} 项、待源宿主确认 ${awaitingCount} 项均不会自动启动；恢复后须人工复核。`,
        }),
      );
    }

    if (state.error) {
      rootChildren.push(
        el(doc, 'div', { className: 'cq-banner', attrs: { role: 'alert' }, dataset: { tone: 'err' }, text: state.error }),
      );
    } else if (state.notice) {
      rootChildren.push(
        el(doc, 'div', { className: 'cq-banner', attrs: { role: 'status' }, dataset: { tone: 'info' }, text: state.notice }),
      );
    }

    rootChildren.push(
      el(
        doc,
        'div',
        { className: 'cq-tabs', attrs: { role: 'tablist', 'aria-label': '作业筛选' } },
        COORDINATION_FILTERS.map((f) => {
          const count = filterCoordinationJobs(state.jobs, f.id, currentOriginInstanceId).length;
          return el(doc, 'button', {
            type: 'button',
            className: 'cq-tab',
            attrs: { role: 'tab', 'aria-selected': state.filter === f.id ? 'true' : 'false' },
            dataset: { filter: f.id },
            text: `${f.label} (${count})`,
            on: {
              click: () => {
                state.filter = f.id;
                const nextVisible = filterCoordinationJobs(state.jobs, f.id, currentOriginInstanceId);
                if (nextVisible.length && !nextVisible.some((j) => j.jobId === state.selectedJobId)) {
                  selectJob(nextVisible[0].jobId);
                } else {
                  render();
                }
              },
            },
          });
        }),
      ),
    );

    const listNodes = visibleJobs.length
      ? visibleJobs.map((job) =>
          el(
            doc,
            'button',
            {
              type: 'button',
              className: 'cq-job-item',
              attrs: { 'aria-selected': selectedJob && selectedJob.jobId === job.jobId ? 'true' : 'false' },
              dataset: { jobId: job.jobId, jobStatus: job.status },
              on: { click: () => selectJob(job.jobId) },
            },
            [
              el(doc, 'div', { className: 'ho-card-top' }, [
                el(doc, 'strong', { text: job.title }),
                el(doc, 'span', {
                  className: 'cq-badge',
                  dataset: { tone: job.statusMeta.tone },
                  text: job.statusMeta.label,
                }),
              ]),
              el(doc, 'div', {
                className: 'ho-card-meta cq-mono',
                text: `${job.originInstanceId} → ${job.targetInstanceId} · ${job.workspaceAlias} · ref:${job.ref}`,
              }),
            ],
          ),
        )
      : [el(doc, 'div', { className: 'cq-panel' }, [el(doc, 'div', { className: 'cq-sub', text: '当前筛选下暂无作业。' })])];

    rootChildren.push(
      el(doc, 'div', { className: 'cq-layout' }, [
        el(doc, 'div', { className: 'cq-job-list', dataset: { section: 'job-list' } }, listNodes),
        renderJobDetail(selectedJob),
      ]),
    );

    const root = el(
      doc,
      'div',
      {
        className: 'cq-root',
        dataset: { component: 'CoordinationQueue', paused: state.paused ? 'true' : 'false' },
      },
      rootChildren,
    );
    container.appendChild(root);
  }

  render();
  if (options.autoLoad !== false) {
    refresh();
  }

  return {
    refresh,
    selectJob,
    togglePause,
    submitDecision,
    cancelJob,
    setFilter: (filterId) => {
      state.filter = filterId;
      render();
    },
    getState: () => ({
      paused: state.paused,
      filter: state.filter,
      selectedJobId: state.selectedJobId,
      jobCount: state.jobs.length,
    }),
    destroy: () => {
      state.destroyed = true;
      clearNode(container);
    },
  };
}
