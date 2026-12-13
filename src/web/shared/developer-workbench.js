// src/web/shared/developer-workbench.js
// AgentSoul v4 Wave 6.5 — 统一开发者工作台前端模块（零构建 ES Module）
// 严格遵循 v4-arch-ui-blueprint.md B 节：
//   - 组件树：AccountStrip / DeviceAuthorizationPanel / WorkbenchTabs
//     (SubmissionWizard 4 步向导 / SubmissionHistory + DetailDrawer / LocalObservatory) / InlineStatusRegion
//   - 零硬编码色值，100% 复用 AgentSoul 主题 CSS 变量令牌，适配 Porcelain / Liquid Glass / P3R 三系主题与明暗态
//   - 支持 prefers-reduced-motion、data-motion="reduced" 与 data-motion="zen"
//   - 严禁将云端令牌写入浏览器本地存储，全部凭据由 Core 代理托管

import { apiGet as defaultApiGet, apiPost as defaultApiPost } from './api.js';

export const DEVELOPER_WORKBENCH_STYLE_ID = 'as-developer-workbench-styles';

export const SUBMISSION_KINDS = Object.freeze([
  {
    kind: 'pr-draft',
    label: 'PR 草稿',
    hint: '变更目的、补丁与测试说明（作为审核 PR 提交至开发仓）',
    defaultFile: 'patch-notes.md',
  },
  {
    kind: 'issue',
    label: 'Issue',
    hint: '作为问题报告提交审核：包含复现步骤、预期结果与实际结果（默认不勾选诊断附件）',
    defaultFile: 'issue-report.md',
  },
  {
    kind: 'plugin',
    label: 'Plugin',
    hint: '插件清单、版本、能力权限与兼容版本说明',
    defaultFile: 'plugin.json',
  },
  {
    kind: 'theme',
    label: 'Theme',
    hint: '主题包、来源说明、预览与主题完整性检查',
    defaultFile: 'manifest.json',
  },
  {
    kind: 'code',
    label: 'Code Pack',
    hint: '文件目录、入口、用途、依赖及运行说明',
    defaultFile: 'README.md',
  },
]);

export const WORKBENCH_STEPS = Object.freeze([
  { index: 1, key: 'artifact', code: '01', label: '选择产物' },
  { index: 2, key: 'declaration', code: '02', label: '声明' },
  { index: 3, key: 'preflight', code: '03', label: '隐私预检' },
  { index: 4, key: 'receipt', code: '04', label: '提交回执' },
]);

const ORIGINALITY_OPTIONS = Object.freeze([
  { value: 'original', label: '本人原创' },
  { value: 'adapted', label: '基于开源二次创作（附来源）' },
  { value: 'third-party', label: '含第三方授权素材（附许可范围）' },
]);

const LICENSE_OPTIONS = Object.freeze(['MIT', 'Apache-2.0', 'BSD-3-Clause', 'CC-BY-4.0']);

function escapeHtml(value) {
  return String(value == null ? '' : value)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&apos;');
}

function formatBytes(bytes) {
  const n = Number(bytes);
  if (!Number.isFinite(n) || n < 0) return '—';
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / (1024 * 1024)).toFixed(2)} MB`;
}

function formatCountdown(sec) {
  const s = Math.max(0, Math.floor(Number(sec) || 0));
  const mm = String(Math.floor(s / 60)).padStart(2, '0');
  const ss = String(s % 60).padStart(2, '0');
  return `${mm}:${ss}`;
}

function formatUserCode(code) {
  const clean = String(code || '').replace(/[^A-Za-z0-9]/g, '').toUpperCase();
  if (clean.length === 8) return `${clean.slice(0, 4)} — ${clean.slice(4)}`;
  return String(code || '———— ————');
}

function formatNumberOrDash(val, digits = 2) {
  if (val === null || val === undefined || val === '') return '—';
  const n = Number(val);
  if (!Number.isFinite(n)) return '—';
  return n.toFixed(digits);
}

/**
 * 纯函数：根据蓝图 B6 规则格式化 Isotropy Inspector 显示模型。
 * 绝不把空值绘制成 0；raw / unavailable 模式下 Z 必须显示 "—"。
 */
export function formatIsotropyView(raw) {
  const data = raw && typeof raw === 'object' ? raw : {};
  const mode = String(data.state || data.mode || 'unavailable').toLowerCase();
  const isUnavailable = mode === 'unavailable' || !data.frameId && mode !== 'raw';
  const isRaw = mode === 'raw';

  const statusMetaMap = {
    softwhite: { label: 'Softwhite', tone: 'ok', note: '白化几何帧已启用，可用于投影与 Z 评分' },
    raw: { label: 'Raw 回退', tone: 'warn', note: String(data.fallbackReason || '当前回退至原始余弦，未启用白化投影') },
    rebuild_pending: { label: '待重建', tone: 'warn', note: String(data.driftReason || '旧帧仍在服务，检测到语料或均值漂移') },
    incompatible: { label: '不兼容', tone: 'bad', note: String(data.mismatchReason || '模型、维度或语料代不匹配') },
    unavailable: { label: '未校准', tone: 'muted', note: '尚未建立几何校准帧（空值不作零分处理）' },
  };
  const meta = statusMetaMap[mode] || statusMetaMap.unavailable;

  return {
    mode: statusMetaMap[mode] ? mode : 'unavailable',
    statusLabel: meta.label,
    tone: meta.tone,
    note: meta.note,
    frameId: data.frameId ? String(data.frameId) : '—',
    modelKey: data.modelKey ? String(data.modelKey) : '—',
    dim: Number.isFinite(Number(data.dim)) && Number(data.dim) > 0 ? String(Number(data.dim)) : '—',
    sampleCount: Number.isFinite(Number(data.sampleCount)) ? String(Number(data.sampleCount)) : '—',
    corpusCount: Number.isFinite(Number(data.corpusCount)) ? String(Number(data.corpusCount)) : '—',
    whitenK: Number.isFinite(Number(data.whitenK)) ? String(Number(data.whitenK)) : '—',
    whitenEps: data.whitenEps != null && Number.isFinite(Number(data.whitenEps)) ? String(data.whitenEps) : '—',
    rawScore: isUnavailable ? '—' : formatNumberOrDash(data.rawScore, 2),
    vectorScore: (isUnavailable || isRaw) ? '—' : formatNumberOrDash(data.vectorScore, 2),
    zScore: (isUnavailable || isRaw) ? '—' : formatNumberOrDash(data.zScore, 2),
    noiseMean: isUnavailable ? '—' : formatNumberOrDash(data.noiseMean, 3),
    noiseStd: isUnavailable ? '—' : formatNumberOrDash(data.noiseStd, 3),
    projectionReady: Boolean(data.projectionReady),
    deployApproved: Boolean(data.deployApproved),
    computed: Boolean(data.computed || (!isUnavailable && data.frameId)),
  };
}

/**
 * 纯函数：实时生成将写入 CONTRIBUTION.json 的公开声明预览结构。
 */
export function buildContributionPreview(draft, user) {
  const files = Array.isArray(draft.files) ? draft.files : [];
  const totalBytes = files.reduce((acc, f) => acc + new TextEncoder().encode(String(f.content || '')).length, 0);
  return {
    schemaVersion: 1,
    kind: draft.kind || 'pr-draft',
    project: draft.project || '',
    title: draft.title || '',
    author: user ? (user.githubHandle ? `@${user.githubHandle}` : user.displayName) : '由服务端认证身份生成',
    declaration: {
      originality: draft.originality || 'original',
      license: draft.license || 'MIT',
      description: draft.description || '',
    },
    fileCount: files.length,
    totalBytes,
  };
}

function injectWorkbenchStyles() {
  if (typeof document === 'undefined') return;
  if (document.getElementById(DEVELOPER_WORKBENCH_STYLE_ID)) return;
  const style = document.createElement('style');
  style.id = DEVELOPER_WORKBENCH_STYLE_ID;
  style.textContent = `
.dw-root {
  max-width: 1120px;
  width: 100%;
  margin: 0 auto;
  padding: 20px 24px;
  display: flex;
  flex-direction: column;
  gap: 16px;
  color: var(--text-primary);
  font-family: var(--font-sans);
  box-sizing: border-box;
}
.dw-card {
  background: var(--bg-surface);
  border: var(--surface-border-width, 1px) solid var(--border-subtle);
  border-radius: var(--radius-lg);
  box-shadow: var(--shadow-glass);
  padding: 18px 20px;
  transition: border-color var(--dur-base) var(--ease-out), background var(--dur-base) var(--ease-out);
}
.dw-card-strong {
  background: var(--bg-surface-strong);
  border: var(--surface-border-width, 1px) solid var(--border-default);
  border-radius: var(--radius-lg);
  padding: 16px 18px;
}
.dw-strip {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}
.dw-title {
  font-size: 20px;
  font-weight: 700;
  color: var(--text-primary);
  margin: 0;
  line-height: 1.3;
}
.dw-subtitle {
  font-size: 12px;
  color: var(--text-secondary);
  margin-top: 4px;
}
.dw-mono {
  font-family: var(--font-mono);
}
.dw-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
}
.dw-col {
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.dw-badge {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 3px 10px;
  border-radius: var(--radius-pill);
  font-size: 12px;
  font-weight: 600;
  border: 1px solid var(--border-subtle);
  background: var(--bg-elevated);
  color: var(--text-secondary);
}
.dw-badge[data-tone="ok"] {
  color: var(--status-ok);
  background: var(--status-ok-bg);
  border-color: var(--status-ok-border);
}
.dw-badge[data-tone="warn"] {
  color: var(--status-warn);
  background: var(--status-warn-bg);
  border-color: var(--status-warn-border);
}
.dw-badge[data-tone="bad"] {
  color: var(--status-bad);
  background: var(--status-bad-bg);
  border-color: var(--status-bad-border);
}
.dw-badge[data-tone="info"] {
  color: var(--status-info);
  background: var(--status-info-bg);
  border-color: var(--status-info-border);
}
.dw-tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  border-bottom: 1px solid var(--border-subtle);
  padding-bottom: 10px;
}
.dw-tab {
  padding: 7px 14px;
  border-radius: var(--radius-pill);
  border: 1px solid var(--border-subtle);
  background: transparent;
  color: var(--text-secondary);
  font-size: 13px;
  font-weight: 600;
  cursor: pointer;
  transition: background var(--dur-fast) var(--ease-out), color var(--dur-fast) var(--ease-out), border-color var(--dur-fast) var(--ease-out);
}
.dw-tab:hover {
  background: var(--bg-hover);
  color: var(--text-primary);
}
.dw-tab[aria-selected="true"] {
  background: var(--bg-active);
  color: var(--text-primary);
  border-color: var(--accent-ice);
}
.dw-tab:focus-visible,
.dw-btn:focus-visible,
.dw-input:focus-visible,
.dw-textarea:focus-visible,
.dw-select:focus-visible,
.dw-seg-btn:focus-visible {
  outline: 2px solid var(--focus-ring, var(--accent-ice));
  outline-offset: 2px;
}
.dw-stepper {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  padding: 10px 14px;
  border-radius: var(--radius-md);
  background: var(--bg-elevated);
  border: 1px solid var(--border-subtle);
}
.dw-step-pill {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 5px 10px;
  border-radius: var(--radius-pill);
  font-size: 12px;
  font-weight: 600;
  color: var(--text-muted);
  border: 1px solid transparent;
  background: transparent;
  cursor: pointer;
}
.dw-step-pill[data-active="true"] {
  color: var(--text-primary);
  background: var(--bg-active);
  border-color: var(--accent-ice);
}
.dw-step-pill[data-done="true"] {
  color: var(--status-ok);
}
.dw-split {
  display: grid;
  grid-template-columns: minmax(0, 64fr) minmax(0, 36fr);
  gap: 16px;
  align-items: start;
}
.dw-seg-group {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}
.dw-seg-btn {
  padding: 8px 12px;
  border-radius: var(--radius-md);
  border: 1px solid var(--border-subtle);
  background: var(--bg-input);
  color: var(--text-secondary);
  font-size: 13px;
  font-weight: 600;
  cursor: pointer;
  transition: border-color var(--dur-fast) var(--ease-out), background var(--dur-fast) var(--ease-out), color var(--dur-fast) var(--ease-out);
}
.dw-seg-btn[aria-pressed="true"] {
  border-color: var(--accent-ice);
  background: var(--bg-active);
  color: var(--text-primary);
}
.dw-field {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.dw-label {
  font-size: 12px;
  font-weight: 600;
  color: var(--text-secondary);
}
.dw-input,
.dw-select,
.dw-textarea {
  width: 100%;
  box-sizing: border-box;
  padding: 9px 12px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-default);
  background: var(--bg-input);
  color: var(--text-primary);
  font-family: var(--font-sans);
  font-size: 14px;
}
.dw-textarea {
  min-height: 92px;
  resize: vertical;
  font-family: var(--font-mono);
  font-size: 12.5px;
}
.dw-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  padding: 8px 14px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-default);
  background: var(--bg-elevated);
  color: var(--text-primary);
  font-size: 13px;
  font-weight: 600;
  cursor: pointer;
  transition: background var(--dur-fast) var(--ease-out), border-color var(--dur-fast) var(--ease-out), opacity var(--dur-fast) var(--ease-out);
}
.dw-btn:hover:not(:disabled) {
  background: var(--bg-hover);
  border-color: var(--border-glow);
}
.dw-btn:disabled {
  opacity: 0.48;
  cursor: not-allowed;
}
.dw-btn-primary {
  background: var(--accent-ice);
  border-color: var(--accent-ice);
  color: var(--on-accent, var(--bg-void));
}
.dw-btn-primary:hover:not(:disabled) {
  opacity: 0.92;
  background: var(--accent-ice);
}
.dw-btn-danger {
  color: var(--status-bad);
  border-color: var(--status-bad-border);
  background: var(--status-bad-bg);
}
.dw-device-box {
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;
  gap: 12px;
  padding: 20px 16px;
  border-radius: var(--radius-md);
  border: 1px solid var(--border-default);
  background: var(--bg-elevated);
}
.dw-user-code {
  font-family: var(--font-mono);
  font-size: 26px;
  font-weight: 700;
  letter-spacing: 0.14em;
  color: var(--text-primary);
  padding: 8px 18px;
  border-radius: var(--radius-md);
  border: 1px solid var(--border-glow);
  background: var(--bg-input);
}
.dw-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 12.5px;
}
.dw-table th,
.dw-table td {
  text-align: left;
  padding: 8px 10px;
  border-bottom: 1px solid var(--border-subtle);
}
.dw-table th {
  color: var(--text-muted);
  font-weight: 600;
}
.dw-kv-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
  gap: 10px;
}
.dw-kv-item {
  padding: 10px 12px;
  border-radius: var(--radius-sm);
  background: var(--bg-elevated);
  border: 1px solid var(--border-subtle);
}
.dw-kv-k {
  font-size: 11.5px;
  color: var(--text-muted);
}
.dw-kv-v {
  font-size: 14px;
  font-weight: 600;
  color: var(--text-primary);
  margin-top: 4px;
  word-break: break-all;
}
.dw-status-region {
  padding: 10px 14px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  background: var(--bg-elevated);
  font-size: 12.5px;
  color: var(--text-secondary);
}
.dw-status-region[data-tone="ok"] {
  border-color: var(--status-ok-border);
  background: var(--status-ok-bg);
  color: var(--status-ok);
}
.dw-status-region[data-tone="warn"] {
  border-color: var(--status-warn-border);
  background: var(--status-warn-bg);
  color: var(--status-warn);
}
.dw-status-region[data-tone="bad"] {
  border-color: var(--status-bad-border);
  background: var(--status-bad-bg);
  color: var(--status-bad);
}
.dw-pre {
  margin: 0;
  padding: 10px 12px;
  border-radius: var(--radius-sm);
  background: var(--bg-input);
  border: 1px solid var(--border-subtle);
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--text-secondary);
  overflow-x: auto;
  white-space: pre-wrap;
  word-break: break-word;
}
.dw-action-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding-top: 12px;
  border-top: 1px solid var(--border-subtle);
}

/* 三系主题精准微调（严格零硬编码色值，仅引用令牌） */
[data-surface-style="double-rim"] .dw-card {
  box-shadow: var(--shadow-glass), inset 0 0 0 var(--double-rim-inset, 5px) transparent, inset 0 0 0 calc(var(--double-rim-inset, 5px) + 1px) var(--border-subtle);
}
[data-theme^="p3r-"] .dw-tab[aria-selected="true"],
[data-theme^="p3r-"] .dw-seg-btn[aria-pressed="true"] {
  border-left: 3px solid var(--accent-ice);
  border-radius: 2px;
}

/* 响应式断点（严格对齐蓝图 B2） */
@media (max-width: 899px) {
  .dw-split {
    grid-template-columns: 1fr;
  }
}
@media (max-width: 679px) {
  .dw-root {
    padding: 14px 12px 72px;
  }
  .dw-action-bar {
    position: sticky;
    bottom: 0;
    background: var(--bg-surface-strong);
    padding: 10px 12px;
    border-radius: var(--radius-md);
    border: 1px solid var(--border-default);
  }
}

/* 降低动效与禅意降级 */
@media (prefers-reduced-motion: reduce) {
  .dw-root *,
  .dw-root *::before,
  .dw-root *::after {
    animation-duration: 0.01ms !important;
    animation-iteration-count: 1 !important;
    transition-duration: 90ms !important;
    transform: none !important;
  }
}
[data-motion="reduced"] .dw-root *,
[data-motion="zen"] .dw-root * {
  animation: none !important;
  transition-duration: 90ms !important;
  transform: none !important;
}
`;
  document.head.appendChild(style);
}

export function mountDeveloperWorkbench(rootEl, deps = {}) {
  if (!rootEl) {
    return { refresh: async () => {}, destroy: () => {}, getState: () => null };
  }
  injectWorkbenchStyles();

  const apiGet = typeof deps.apiGet === 'function' ? deps.apiGet : defaultApiGet;
  const apiPost = typeof deps.apiPost === 'function' ? deps.apiPost : defaultApiPost;
  const toast = typeof deps.toast === 'function' ? deps.toast : () => {};
  const enableLocalObservatory = deps.enableLocalObservatory !== false;
  const onOpenExternal = typeof deps.openExternal === 'function'
    ? deps.openExternal
    : (href) => {
      if (typeof window !== 'undefined' && href) window.open(href, '_blank', 'noopener,noreferrer');
    };

  const state = {
    authenticated: false,
    accountState: 'idle',
    developerModeEnabled: false,
    user: null,
    flow: null,
    activeTab: 'wizard',
    step: 1,
    busy: false,
    statusTone: 'info',
    statusMessage: '就绪。连接开发者账号后可提交产物或查看提交历史。',
    draft: {
      kind: 'pr-draft',
      project: 'agent-soul',
      title: '',
      originality: 'original',
      license: 'MIT',
      description: '',
      includeDiagnostics: false,
      files: [
        { path: 'patch-notes.md', content: '# 变更说明\n\n- 变更目的：\n- 测试验证：\n' },
      ],
    },
    preflight: null,
    preflightStale: false,
    receipt: null,
    submissions: [],
    selectedSubmissionId: null,
    observatory: {
      vaultStatus: null,
      vaultHistory: [],
      vaultProposals: [],
      isotropy: null,
      loaded: false,
    },
  };

  let pollTimer = null;
  let countdownTimer = null;
  let observatoryTimer = null;
  let destroyed = false;

  function clearPollTimers() {
    if (pollTimer) { clearTimeout(pollTimer); pollTimer = null; }
    if (countdownTimer) { clearInterval(countdownTimer); countdownTimer = null; }
  }

  function clearObservatoryTimer() {
    if (observatoryTimer) { clearTimeout(observatoryTimer); observatoryTimer = null; }
  }

  function setStatus(msg, tone = 'info') {
    state.statusMessage = String(msg || '');
    state.statusTone = tone;
  }

  function invalidatePreflight() {
    if (state.preflight) {
      state.preflight = null;
      state.preflightStale = true;
    }
  }

  async function loadAccountStatus() {
    const res = await apiGet('/api/dev-account/status');
    if (destroyed) return;
    if (res && res.ok) {
      state.authenticated = Boolean(res.authenticated);
      state.accountState = String(res.state || 'idle');
      state.developerModeEnabled = Boolean(res.developerModeEnabled);
      state.user = res.user || null;
      state.flow = res.flow && res.flow.flowId ? res.flow : null;
      if (state.authenticated) {
        const meRes = await apiGet('/api/dev-account/me');
        if (!destroyed && meRes && meRes.ok && meRes.user) {
          state.user = meRes.user;
          state.accountState = String(meRes.state || 'authorized');
        } else if (!destroyed && meRes && meRes.state === 'revoked') {
          state.authenticated = false;
          state.accountState = 'revoked';
          setStatus(meRes.error || '账号已被吊销，提交能力已冻结', 'bad');
        }
      }
    }
    render();
  }

  async function startDeviceLogin() {
    if (state.busy) return;
    clearPollTimers();
    state.busy = true;
    setStatus('正在向开发者账号服务申请设备码…', 'info');
    render();

    const res = await apiPost('/api/dev-account/device/start', { client: 'webui' });
    state.busy = false;
    if (destroyed) return;

    if (!res || !res.ok) {
      setStatus((res && res.error) || '申请设备码失败，请稍后重试', 'bad');
      render();
      return;
    }

    state.accountState = String(res.state || 'pending_user_code');
    state.flow = {
      flowId: res.flowId,
      userCode: res.userCode,
      verificationUri: res.verificationUri,
      verificationUriComplete: res.verificationUriComplete || null,
      intervalSec: Number(res.interval) || 5,
      expiresAt: Number(res.expiresAt) || (Date.now() + (Number(res.expiresIn) || 600) * 1000),
      remainingSec: Number(res.expiresIn) || 600,
    };
    setStatus('请在浏览器中输入设备码并确认本设备授权。', 'info');
    render();
    scheduleDevicePoll(state.flow.flowId, state.flow.intervalSec * 1000);
    startCountdownTick();
  }

  function startCountdownTick() {
    if (countdownTimer) clearInterval(countdownTimer);
    countdownTimer = setInterval(() => {
      if (destroyed || !state.flow) {
        if (countdownTimer) { clearInterval(countdownTimer); countdownTimer = null; }
        return;
      }
      const remain = Math.max(0, Math.ceil((state.flow.expiresAt - Date.now()) / 1000));
      state.flow.remainingSec = remain;
      const el = rootEl.querySelector('[data-dw-countdown]');
      if (el) el.textContent = `剩余 ${formatCountdown(remain)}`;
      if (remain <= 0) {
        clearPollTimers();
        state.accountState = 'expired';
        state.flow = null;
        setStatus('设备码已过期，请重新获取。', 'warn');
        render();
      }
    }, 1000);
  }

  // 非重叠单次异步轮询（严格避免 setInterval 造成并发重叠）
  function scheduleDevicePoll(flowId, delayMs) {
    if (pollTimer) clearTimeout(pollTimer);
    if (destroyed || !state.flow || state.flow.flowId !== flowId) return;
    pollTimer = setTimeout(async () => {
      pollTimer = null;
      if (destroyed || !state.flow || state.flow.flowId !== flowId) return;
      const res = await apiPost('/api/dev-account/device/poll', { flowId });
      if (destroyed || !state.flow || state.flow.flowId !== flowId) return;

      if (res && res.ok && res.authenticated) {
        clearPollTimers();
        state.authenticated = true;
        state.accountState = 'authorized';
        state.user = res.user || null;
        state.flow = null;
        setStatus('开发者账号已连接。', 'ok');
        toast('开发者账号已连接', 'ok');
        render();
        return;
      }
      if (res && res.pending) {
        state.accountState = 'polling';
        const nextInterval = Math.max(2, Number(res.interval) || state.flow.intervalSec || 5);
        state.flow.intervalSec = nextInterval;
        if (res.code === 'slow_down') {
          setStatus('服务繁忙，已自动延长轮询间隔。', 'warn');
          render();
        }
        scheduleDevicePoll(flowId, nextInterval * 1000);
        return;
      }
      if (res && res.retryable) {
        const backoff = Math.min(30, (state.flow.intervalSec || 5) * 2);
        state.flow.intervalSec = backoff;
        setStatus(res.error || '网络中断，保留剩余时间等待重试。', 'warn');
        render();
        scheduleDevicePoll(flowId, backoff * 1000);
        return;
      }

      clearPollTimers();
      state.accountState = String((res && res.state) || 'idle');
      state.flow = null;
      const tone = state.accountState === 'expired' ? 'warn' : 'bad';
      setStatus((res && res.error) || '设备码授权已终止', tone);
      render();
    }, Math.max(1000, Number(delayMs) || 5000));
  }

  async function cancelDeviceLogin() {
    clearPollTimers();
    await apiPost('/api/dev-account/device/cancel', {});
    if (destroyed) return;
    state.flow = null;
    state.accountState = 'idle';
    setStatus('已取消设备码登录。', 'info');
    render();
  }

  async function handleLogout() {
    clearPollTimers();
    state.busy = true;
    render();
    await apiPost('/api/dev-account/logout', {});
    state.busy = false;
    if (destroyed) return;
    state.authenticated = false;
    state.accountState = 'idle';
    state.user = null;
    state.flow = null;
    state.submissions = [];
    state.selectedSubmissionId = null;
    setStatus('已退出开发者账号并清理本地受保护会话。', 'info');
    toast('已退出开发者账号', 'info');
    render();
  }

  async function toggleDeveloperMode(enabled) {
    const res = await apiPost('/api/dev-account/developer-mode', { enabled: Boolean(enabled) });
    if (destroyed) return;
    if (res && res.ok) {
      state.developerModeEnabled = Boolean(res.developerModeEnabled);
      setStatus(state.developerModeEnabled ? '开发者模式已开启。' : '开发者模式已关闭。', 'ok');
    } else {
      setStatus((res && res.error) || '切换开发者模式失败', 'bad');
    }
    render();
  }

  async function runPreflight(autoSanitizeCopy = false) {
    state.busy = true;
    setStatus(autoSanitizeCopy ? '正在生成脱敏副本并重新检查…' : '正在执行隐私预检与 Manifest 校验…', 'info');
    render();
    const res = await apiPost('/api/dev-account/submissions/preflight', {
      kind: state.draft.kind,
      project: state.draft.project,
      title: state.draft.title,
      declaration: {
        originality: state.draft.originality,
        license: state.draft.license,
        description: state.draft.description,
      },
      files: state.draft.files,
      autoSanitizeCopy,
    });
    state.busy = false;
    if (destroyed) return;
    if (!res || !res.ok) {
      state.preflight = null;
      setStatus((res && res.error) || '隐私预检失败，请补全必填项', 'bad');
      render();
      return;
    }
    state.preflight = res;
    state.preflightStale = false;
    if (res.clean) {
      setStatus(`隐私预检已通过（${res.fileCount} 个文件 · ${formatBytes(res.totalBytes)}）。`, 'ok');
    } else {
      setStatus(`隐私预检发现 ${res.findings.length} 处待处理命中，提交已锁定。`, 'warn');
    }
    render();
  }

  async function submitToDevRepo() {
    if (!state.preflight || !state.preflight.clean || state.preflightStale) {
      setStatus('提交已锁定：请先通过最新隐私预检。', 'warn');
      render();
      return;
    }
    state.busy = true;
    setStatus('正在冻结本地包并提交至开发仓审核…', 'info');
    render();
    const res = await apiPost('/api/dev-account/submissions', {
      preflightToken: state.preflight.preflightToken,
      expectedPackageSha256: state.preflight.manifest && state.preflight.manifest.packageSha256,
      idempotencyKey: `ui-${state.preflight.preflightToken}`,
    });
    state.busy = false;
    if (destroyed) return;
    if (!res || !res.ok) {
      setStatus((res && res.error) || '提交失败', 'bad');
      render();
      return;
    }
    state.receipt = res;
    state.step = 4;
    setStatus(`提交已送入审核队列（状态：${res.status}）。`, 'ok');
    toast('已提交至开发仓审核', 'ok');
    render();
  }

  async function loadSubmissions() {
    if (!state.authenticated) return;
    const res = await apiGet('/api/dev-account/submissions');
    if (destroyed) return;
    if (res && res.ok) {
      state.submissions = Array.isArray(res.submissions) ? res.submissions : [];
      render();
    } else if (res && res.error) {
      setStatus(res.error, 'warn');
      render();
    }
  }

  async function loadLocalObservatory() {
    if (!enableLocalObservatory) return;
    const [vStatus, vHist, vProps, iso] = await Promise.all([
      apiGet('/api/echo/vault/status'),
      apiGet('/api/echo/vault/history'),
      apiGet('/api/echo/vault/proposals'),
      apiGet('/api/echo/isotropy/status'),
    ]);
    if (destroyed) return;
    state.observatory = {
      vaultStatus: vStatus && vStatus.ok !== false ? vStatus : null,
      vaultHistory: (vHist && Array.isArray(vHist.history)) ? vHist.history : [],
      vaultProposals: (vProps && Array.isArray(vProps.proposals)) ? vProps.proposals : [],
      isotropy: iso && iso.ok !== false ? iso : null,
      loaded: true,
    };
    render();
    scheduleObservatoryRefresh();
  }

  function scheduleObservatoryRefresh() {
    clearObservatoryTimer();
    if (destroyed || !enableLocalObservatory || state.activeTab !== 'observatory') return;
    if (typeof document !== 'undefined' && document.visibilityState === 'hidden') return;
    observatoryTimer = setTimeout(() => {
      if (!destroyed && state.activeTab === 'observatory') {
        loadLocalObservatory();
      }
    }, 5000);
  }

  function renderAccountStrip() {
    const roleLabel = state.user ? `${state.user.displayName} · ${state.user.role}` : '未连接开发者账号';
    const badgeTone = state.authenticated ? 'ok' : (state.accountState === 'revoked' ? 'bad' : 'info');
    const badgeText = state.authenticated
      ? `已连接 · ${state.user ? state.user.role : 'developer'}`
      : (state.accountState === 'revoked' ? '受限 / 已吊销' : '未登录');

    return `
      <div class="dw-card dw-strip" data-component="AccountStrip">
        <div>
          <h2 class="dw-title">开发者工作台</h2>
          <div class="dw-subtitle">${escapeHtml(roleLabel)} · 云端投稿身份与本地记忆治理权限独立隔离</div>
        </div>
        <div class="dw-row">
          <span class="dw-badge" data-component="IdentityBadge" data-tone="${badgeTone}">${escapeHtml(badgeText)}</span>
          <label class="dw-row" data-component="DeveloperModeSwitch" style="cursor:pointer;font-size:13px">
            <input type="checkbox" data-dw-action="toggle-dev-mode" ${state.developerModeEnabled ? 'checked' : ''} />
            <span>开发者模式</span>
          </label>
          <div class="dw-row" data-component="AccountMenu">
            <button type="button" class="dw-btn" data-dw-action="refresh-account">刷新</button>
            ${state.authenticated ? '<button type="button" class="dw-btn dw-btn-danger" data-dw-action="logout">退出账号</button>' : ''}
          </div>
        </div>
      </div>
    `;
  }

  function renderDeviceAuthorizationPanel() {
    if (state.authenticated) return '';
    const hasFlow = Boolean(state.flow && state.flow.userCode);
    const verifyComplete = state.flow && state.flow.verificationUriComplete;
    return `
      <section class="dw-card" data-component="DeviceAuthorizationPanel">
        <div class="dw-device-box">
          <div style="font-size:16px;font-weight:700">连接已获批准的开发者账号</div>
          <div class="dw-subtitle">在浏览器中确认本设备，即可提交和管理自己的作品。令牌由 Core 受保护代理托管，不落盘明文。</div>
          ${hasFlow ? `
            <div class="dw-user-code" data-dw-user-code>${escapeHtml(formatUserCode(state.flow.userCode))}</div>
            <div class="dw-mono" style="font-size:13px;color:var(--accent-ice)">${escapeHtml(state.flow.verificationUri || 'agentsoul.ink/device')}</div>
            <div class="dw-subtitle dw-mono" data-dw-countdown>剩余 ${escapeHtml(formatCountdown(state.flow.remainingSec))}</div>
            <div class="dw-row">
              <button type="button" class="dw-btn" data-dw-action="copy-code">复制设备码</button>
              ${verifyComplete ? '<button type="button" class="dw-btn dw-btn-primary" data-dw-action="open-verify">打开浏览器确认</button>' : ''}
              <button type="button" class="dw-btn" data-dw-action="cancel-device">取消</button>
            </div>
          ` : `
            <div class="dw-row">
              <button type="button" class="dw-btn dw-btn-primary" data-dw-action="start-device" ${state.busy ? 'disabled' : ''}>
                ${state.busy ? '正在获取设备码…' : '连接开发者账号（设备码登录）'}
              </button>
            </div>
            <div class="dw-subtitle">尚未获得资格？请前往 agentsoul.ink 申请参与共创。</div>
          `}
        </div>
      </section>
    `;
  }

  function renderManifestPreview() {
    const preview = buildContributionPreview(state.draft, state.user);
    const pf = state.preflight;
    const scanText = !pf
      ? (state.preflightStale ? '草稿已修改，需重新预检' : '尚未执行隐私预检')
      : (pf.clean ? '已通过（0 命中）' : `已阻断（${pf.findings.length} 处命中）`);
    const scanTone = !pf ? 'warn' : (pf.clean ? 'ok' : 'bad');

    return `
      <aside class="dw-card-strong dw-col" data-component="ManifestPreview">
        <div class="dw-strip">
          <strong style="font-size:14px">交付预览</strong>
          <span class="dw-badge" data-tone="${scanTone}">${escapeHtml(scanText)}</span>
        </div>
        <div class="dw-kv-grid">
          <div class="dw-kv-item">
            <div class="dw-kv-k">产物类型</div>
            <div class="dw-kv-v dw-mono">${escapeHtml(preview.kind)}</div>
          </div>
          <div class="dw-kv-item">
            <div class="dw-kv-k">项目与许可证</div>
            <div class="dw-kv-v">${escapeHtml(preview.project || '—')} · ${escapeHtml(preview.declaration.license)}</div>
          </div>
          <div class="dw-kv-item">
            <div class="dw-kv-k">文件清单与体积</div>
            <div class="dw-kv-v">${preview.fileCount} 个文件 · ${escapeHtml(formatBytes(preview.totalBytes))}</div>
          </div>
          <div class="dw-kv-item">
            <div class="dw-kv-k">Manifest 摘要</div>
            <div class="dw-kv-v dw-mono">${pf && pf.manifest ? escapeHtml(pf.manifest.packageSha256.slice(0, 16) + '…') : '待预检生成'}</div>
          </div>
        </div>
      </aside>
    `;
  }

  function renderWizardBody() {
    const kindMeta = SUBMISSION_KINDS.find((k) => k.kind === state.draft.kind) || SUBMISSION_KINDS[0];
    let leftHtml = '';

    if (state.step === 1) {
      leftHtml = `
        <div class="dw-card dw-col" data-component="ArtifactPicker">
          <div class="dw-label">选择产物类型</div>
          <div class="dw-seg-group" role="group" aria-label="产物类型">
            ${SUBMISSION_KINDS.map((k) => `
              <button type="button" class="dw-seg-btn" data-dw-kind="${escapeHtml(k.kind)}" aria-pressed="${state.draft.kind === k.kind ? 'true' : 'false'}">
                ${escapeHtml(k.label)}
              </button>
            `).join('')}
          </div>
          <div class="dw-subtitle">${escapeHtml(kindMeta.hint)}</div>

          <div class="dw-strip" style="margin-top:6px">
            <div class="dw-label">产物文件列表（仅允许相对路径）</div>
            <button type="button" class="dw-btn" data-dw-action="add-file">+ 添加文件</button>
          </div>
          <div class="dw-col">
            ${state.draft.files.map((f, idx) => `
              <div class="dw-card-strong dw-col" data-dw-file-idx="${idx}">
                <div class="dw-row">
                  <input class="dw-input dw-mono" style="flex:1" data-dw-file-path="${idx}" value="${escapeHtml(f.path)}" placeholder="相对路径，例如 theme.json" />
                  <button type="button" class="dw-btn dw-btn-danger" data-dw-remove-file="${idx}" ${state.draft.files.length <= 1 ? 'disabled' : ''}>移除</button>
                </div>
                <textarea class="dw-textarea" data-dw-file-content="${idx}" placeholder="文件内容…">${escapeHtml(f.content)}</textarea>
              </div>
            `).join('')}
          </div>
          ${state.draft.kind === 'issue' ? `
            <label class="dw-row" style="font-size:12.5px;color:var(--text-secondary);cursor:pointer">
              <input type="checkbox" data-dw-field="includeDiagnostics" ${state.draft.includeDiagnostics ? 'checked' : ''} />
              <span>附带脱敏诊断摘要（默认不勾选）</span>
            </label>
          ` : ''}
        </div>
      `;
    } else if (state.step === 2) {
      const contribPreview = buildContributionPreview(state.draft, state.user);
      leftHtml = `
        <div class="dw-card dw-col" data-component="DeclarationEditor">
          <div class="dw-field">
            <label class="dw-label">所属项目 (project)</label>
            <input class="dw-input dw-mono" data-dw-field="project" value="${escapeHtml(state.draft.project)}" placeholder="例如 agent-soul / theme-studio" />
          </div>
          <div class="dw-field">
            <label class="dw-label">提交标题 (title)</label>
            <input class="dw-input" data-dw-field="title" value="${escapeHtml(state.draft.title)}" placeholder="简明描述本次产物贡献" />
          </div>
          <div class="dw-row">
            <div class="dw-field" style="flex:1;min-width:180px">
              <label class="dw-label">原创性与来源声明</label>
              <select class="dw-select" data-dw-field="originality">
                ${ORIGINALITY_OPTIONS.map((o) => `<option value="${o.value}" ${state.draft.originality === o.value ? 'selected' : ''}>${escapeHtml(o.label)}</option>`).join('')}
              </select>
            </div>
            <div class="dw-field" style="flex:1;min-width:140px">
              <label class="dw-label">开源许可证</label>
              <select class="dw-select" data-dw-field="license">
                ${LICENSE_OPTIONS.map((lic) => `<option value="${lic}" ${state.draft.license === lic ? 'selected' : ''}>${escapeHtml(lic)}</option>`).join('')}
              </select>
            </div>
          </div>
          <div class="dw-field">
            <label class="dw-label">贡献说明（第三方素材请写明来源与授权范围）</label>
            <textarea class="dw-textarea" data-dw-field="description" placeholder="说明设计意图、兼容性与测试验证…">${escapeHtml(state.draft.description)}</textarea>
          </div>
          <div class="dw-field">
            <div class="dw-label">CONTRIBUTION.json 实时预览</div>
            <pre class="dw-pre">${escapeHtml(JSON.stringify(contribPreview, null, 2))}</pre>
          </div>
        </div>
      `;
    } else if (state.step === 3) {
      const pf = state.preflight;
      leftHtml = `
        <div class="dw-card dw-col" data-component="PrivacyScanReview">
          <div class="dw-strip">
            <div>
              <strong style="font-size:15px">隐私预检与 Manifest</strong>
              <div class="dw-subtitle">仅展示安全相对路径、行号与规则类型，绝不展示或回传敏感命中原文。</div>
            </div>
            <div class="dw-row">
              <button type="button" class="dw-btn" data-dw-action="run-preflight" ${state.busy ? 'disabled' : ''}>重新检查</button>
              <button type="button" class="dw-btn dw-btn-primary" data-dw-action="run-sanitize-preflight" ${state.busy ? 'disabled' : ''}>生成脱敏副本并重新检查</button>
            </div>
          </div>
          ${pf ? `
            <div class="dw-kv-grid">
              <div class="dw-kv-item">
                <div class="dw-kv-k">文件格式与大小</div>
                <div class="dw-kv-v">${pf.checks.formatAndSize.passed ? '已通过' : '超限'} · ${escapeHtml(formatBytes(pf.totalBytes))}</div>
              </div>
              <div class="dw-kv-item">
                <div class="dw-kv-k">密钥与凭据</div>
                <div class="dw-kv-v">${pf.checks.secrets.passed ? '未发现' : `${pf.checks.secrets.count} 处阻断`}</div>
              </div>
              <div class="dw-kv-item">
                <div class="dw-kv-k">本机路径</div>
                <div class="dw-kv-v">${pf.checks.localPaths.passed ? '未发现' : `${pf.checks.localPaths.count} 处待处理`}</div>
              </div>
              <div class="dw-kv-item">
                <div class="dw-kv-k">敏感账号标识</div>
                <div class="dw-kv-v">${pf.checks.sensitiveIds.passed ? '未发现' : `${pf.checks.sensitiveIds.count} 处待处理`}</div>
              </div>
            </div>
            ${pf.findings && pf.findings.length ? `
              <table class="dw-table">
                <thead><tr><th>相对路径</th><th>行号</th><th>类别</th><th>规则</th><th>操作</th></tr></thead>
                <tbody>
                  ${pf.findings.map((h) => `
                    <tr>
                      <td class="dw-mono">${escapeHtml(h.file)}</td>
                      <td class="dw-mono">${escapeHtml(h.line)}</td>
                      <td>${escapeHtml(h.category)}</td>
                      <td>${escapeHtml(h.rule)}</td>
                      <td>
                        ${h.file !== 'CONTRIBUTION.json'
                          ? `<button type="button" class="dw-btn" data-dw-exclude-file="${escapeHtml(h.file)}">排除文件</button>`
                          : '<span class="dw-subtitle">请修改声明</span>'}
                      </td>
                    </tr>
                  `).join('')}
                </tbody>
              </table>
            ` : '<div class="dw-badge" data-tone="ok">全部隐私门禁已通过，可进入第 4 步提交审核。</div>'}
          ` : '<div class="dw-subtitle">点击「重新检查」执行本地隐私预检并生成 Manifest 摘要。</div>'}
        </div>
      `;
    } else {
      const rec = state.receipt;
      const canSubmit = Boolean(state.authenticated && state.user && state.user.canSubmit && state.preflight && state.preflight.clean && !state.preflightStale);
      leftHtml = `
        <div class="dw-card dw-col" data-component="SubmissionReceipt">
          <strong style="font-size:15px">确认与提交回执</strong>
          <div class="dw-subtitle">流程：冻结本地包与 Manifest → 创建 submission → 预签名上传 → finalize → 服务端复检 → GitHub App 创建审核 PR</div>
          ${rec ? `
            <div class="dw-kv-grid">
              <div class="dw-kv-item"><div class="dw-kv-k">Submission ID</div><div class="dw-kv-v dw-mono">${escapeHtml(rec.submissionId)}</div></div>
              <div class="dw-kv-item"><div class="dw-kv-k">审核状态</div><div class="dw-kv-v dw-mono">${escapeHtml(rec.status)}</div></div>
              <div class="dw-kv-item"><div class="dw-kv-k">上传阶段</div><div class="dw-kv-v dw-mono">${escapeHtml(rec.uploadStage)}</div></div>
              <div class="dw-kv-item"><div class="dw-kv-k">Package SHA-256</div><div class="dw-kv-v dw-mono">${escapeHtml(String(rec.packageSha256 || '').slice(0, 18))}…</div></div>
            </div>
            ${rec.prUrl ? `<div class="dw-row"><button type="button" class="dw-btn dw-btn-primary" data-dw-open-url="${escapeHtml(rec.prUrl)}">查看审核 PR</button></div>` : ''}
          ` : `
            <div class="dw-row">
              <button type="button" class="dw-btn dw-btn-primary" data-dw-action="submit-artifact" ${(!canSubmit || state.busy) ? 'disabled' : ''}>
                ${state.busy ? '正在提交…' : '提交至开发仓审核'}
              </button>
              ${!state.authenticated ? '<span class="dw-subtitle">需先连接已激活的开发者账号</span>' : ''}
            </div>
          `}
        </div>
      `;
    }

    return `
      <div class="dw-col" data-component="SubmissionWizard">
        <div class="dw-stepper" role="tablist" aria-label="投稿步骤">
          ${WORKBENCH_STEPS.map((s) => `
            <button type="button" class="dw-step-pill" data-dw-step="${s.index}" data-active="${state.step === s.index}" data-done="${state.step > s.index}">
              <span class="dw-mono">${s.code}</span>
              <span>${escapeHtml(s.label)}</span>
            </button>
          `).join('')}
        </div>
        <div class="dw-split">
          ${leftHtml}
          ${renderManifestPreview()}
        </div>
        <div class="dw-action-bar">
          <button type="button" class="dw-btn" data-dw-action="prev-step" ${state.step <= 1 ? 'disabled' : ''}>上一步</button>
          <div class="dw-row">
            ${state.step < 4 ? `<button type="button" class="dw-btn dw-btn-primary" data-dw-action="next-step">${state.step === 2 ? '继续至隐私预检 →' : '下一步 →'}</button>` : ''}
          </div>
        </div>
      </div>
    `;
  }

  function renderSubmissionHistory() {
    const selected = state.submissions.find((s) => s.id === state.selectedSubmissionId) || null;
    return `
      <div class="dw-card dw-col" data-component="SubmissionHistory">
        <div class="dw-strip">
          <div>
            <strong style="font-size:15px">我的提交</strong>
            <div class="dw-subtitle">状态流转：received → scanning → rejected_scan / pr_opened → merged / closed</div>
          </div>
          <button type="button" class="dw-btn" data-dw-action="refresh-submissions" ${!state.authenticated ? 'disabled' : ''}>刷新列表</button>
        </div>
        ${!state.authenticated ? '<div class="dw-subtitle">连接开发者账号后可查看本人提交历史。</div>' : (
          state.submissions.length === 0
            ? '<div class="dw-subtitle">暂无提交记录。</div>'
            : `
              <table class="dw-table">
                <thead><tr><th>ID</th><th>类型</th><th>项目</th><th>标题</th><th>状态</th><th>详情</th></tr></thead>
                <tbody>
                  ${state.submissions.map((item) => `
                    <tr>
                      <td class="dw-mono">${escapeHtml(item.id)}</td>
                      <td class="dw-mono">${escapeHtml(item.kind)}</td>
                      <td class="dw-mono">${escapeHtml(item.project)}</td>
                      <td>${escapeHtml(item.title)}</td>
                      <td><span class="dw-badge" data-tone="${item.status === 'merged' || item.status === 'pr_opened' ? 'ok' : (item.status === 'rejected_scan' ? 'bad' : 'info')}">${escapeHtml(item.status)}</span></td>
                      <td><button type="button" class="dw-btn" data-dw-select-sub="${escapeHtml(item.id)}">查看</button></td>
                    </tr>
                  `).join('')}
                </tbody>
              </table>
            `
        )}
        ${selected ? `
          <div class="dw-card-strong dw-col" data-component="SubmissionDetailDrawer">
            <div class="dw-strip">
              <strong style="font-size:14px">提交详情 · ${escapeHtml(selected.id)}</strong>
              <button type="button" class="dw-btn" data-dw-action="close-sub-detail">关闭</button>
            </div>
            <div class="dw-kv-grid">
              <div class="dw-kv-item"><div class="dw-kv-k">项目 / 类型</div><div class="dw-kv-v dw-mono">${escapeHtml(selected.project)} / ${escapeHtml(selected.kind)}</div></div>
              <div class="dw-kv-item"><div class="dw-kv-k">状态</div><div class="dw-kv-v dw-mono">${escapeHtml(selected.status)}</div></div>
              <div class="dw-kv-item"><div class="dw-kv-k">PR 链接</div><div class="dw-kv-v">${selected.prUrl ? `<button type="button" class="dw-btn" data-dw-open-url="${escapeHtml(selected.prUrl)}">打开 PR</button>` : '尚未生成'}</div></div>
            </div>
          </div>
        ` : ''}
      </div>
    `;
  }

  function renderLocalObservatory() {
    if (!enableLocalObservatory) return '';
    const v = state.observatory.vaultStatus || {};
    const iso = formatIsotropyView(state.observatory.isotropy);
    return `
      <div class="dw-col" data-component="LocalObservatory">
        <div class="dw-card dw-col" data-component="GeneVaultInspector">
          <div class="dw-strip">
            <div>
              <strong style="font-size:15px">GeneVault 本地检查器（只读观测）</strong>
              <div class="dw-subtitle">禁止从云端开发者面板直接发布活跃基因；仅展示脱敏聚合元数据。</div>
            </div>
            <div class="dw-row">
              <span class="dw-badge" data-tone="${v.verified ? 'ok' : 'info'}">${escapeHtml(v.activeVersion ? `Active · ${v.activeVersion}` : '只读就绪')}</span>
              <button type="button" class="dw-btn" data-dw-action="refresh-observatory">刷新观测</button>
            </div>
          </div>
          <div class="dw-kv-grid">
            <div class="dw-kv-item"><div class="dw-kv-k">当前版本</div><div class="dw-kv-v dw-mono">${escapeHtml(v.activeVersion || '—')}</div></div>
            <div class="dw-kv-item"><div class="dw-kv-k">父版本</div><div class="dw-kv-v dw-mono">${escapeHtml(v.parentVersion || '—')}</div></div>
            <div class="dw-kv-item"><div class="dw-kv-k">几何帧</div><div class="dw-kv-v dw-mono">${escapeHtml(v.frameId || '—')}</div></div>
            <div class="dw-kv-item"><div class="dw-kv-k">语料代</div><div class="dw-kv-v dw-mono">${v.corpusGen != null ? escapeHtml(v.corpusGen) : '—'}</div></div>
            <div class="dw-kv-item"><div class="dw-kv-k">发布票</div><div class="dw-kv-v">${escapeHtml(v.ticketStatus || '—')}</div></div>
            <div class="dw-kv-item"><div class="dw-kv-k">主体签认</div><div class="dw-kv-v">${escapeHtml(v.ownerSignoff || '—')}</div></div>
          </div>
          <div class="dw-subtitle">版本记录：${state.observatory.vaultHistory.length} 条 · 离线候选提案：${state.observatory.vaultProposals.length} 条</div>
        </div>

        <div class="dw-card dw-col" data-component="IsotropyInspector">
          <div class="dw-strip">
            <div>
              <strong style="font-size:15px">Isotropy 几何校准检查器（只读）</strong>
              <div class="dw-subtitle">${escapeHtml(iso.note)}</div>
            </div>
            <span class="dw-badge" data-tone="${iso.tone}">${escapeHtml(iso.statusLabel)}</span>
          </div>
          <div class="dw-kv-grid">
            <div class="dw-kv-item"><div class="dw-kv-k">模型 / 维度</div><div class="dw-kv-v dw-mono">${escapeHtml(iso.modelKey)} · ${escapeHtml(iso.dim)}</div></div>
            <div class="dw-kv-item"><div class="dw-kv-k">帧标识 (frameId)</div><div class="dw-kv-v dw-mono">${escapeHtml(iso.frameId)}</div></div>
            <div class="dw-kv-item"><div class="dw-kv-k">样本 / 语料总数</div><div class="dw-kv-v dw-mono">${escapeHtml(iso.sampleCount)} / ${escapeHtml(iso.corpusCount)}</div></div>
            <div class="dw-kv-item"><div class="dw-kv-k">白化秩 K / ε</div><div class="dw-kv-v dw-mono">${escapeHtml(iso.whitenK)} / ${escapeHtml(iso.whitenEps)}</div></div>
            <div class="dw-kv-item"><div class="dw-kv-k">原始余弦</div><div class="dw-kv-v dw-mono">${escapeHtml(iso.rawScore)}</div></div>
            <div class="dw-kv-item"><div class="dw-kv-k">白化余弦</div><div class="dw-kv-v dw-mono">${escapeHtml(iso.vectorScore)}</div></div>
            <div class="dw-kv-item"><div class="dw-kv-k">无量纲 Z</div><div class="dw-kv-v dw-mono">${escapeHtml(iso.zScore)}</div></div>
            <div class="dw-kv-item"><div class="dw-kv-k">背景均值 μ / σ</div><div class="dw-kv-v dw-mono">${escapeHtml(iso.noiseMean)} / ${escapeHtml(iso.noiseStd)}</div></div>
          </div>
        </div>
      </div>
    `;
  }

  function render() {
    if (destroyed) return;
    const tabs = [
      { id: 'wizard', label: '提交产物' },
      { id: 'history', label: '我的提交' },
    ];
    if (enableLocalObservatory) {
      tabs.push({ id: 'observatory', label: '本地观测' });
    }

    let tabBody = '';
    if (state.activeTab === 'wizard') tabBody = renderWizardBody();
    else if (state.activeTab === 'history') tabBody = renderSubmissionHistory();
    else if (state.activeTab === 'observatory') tabBody = renderLocalObservatory();

    rootEl.innerHTML = `
      <div class="dw-root" data-component="DeveloperWorkbench">
        ${renderAccountStrip()}
        ${renderDeviceAuthorizationPanel()}
        <div class="dw-tabs" role="tablist" data-component="WorkbenchTabs">
          ${tabs.map((t) => `
            <button type="button" class="dw-tab" role="tab" data-dw-tab="${t.id}" aria-selected="${state.activeTab === t.id ? 'true' : 'false'}">
              ${escapeHtml(t.label)}
            </button>
          `).join('')}
        </div>
        ${tabBody}
        <div class="dw-status-region" role="status" aria-live="polite" data-component="InlineStatusRegion" data-tone="${state.statusTone}">
          ${escapeHtml(state.statusMessage)}
        </div>
      </div>
    `;
  }

  function onClick(ev) {
    const target = ev.target && ev.target.closest ? ev.target.closest('button, [data-dw-action]') : null;
    if (!target) return;

    const tab = target.getAttribute('data-dw-tab');
    if (tab) {
      state.activeTab = tab;
      clearObservatoryTimer();
      render();
      if (tab === 'history') loadSubmissions();
      if (tab === 'observatory') loadLocalObservatory();
      return;
    }

    const stepAttr = target.getAttribute('data-dw-step');
    if (stepAttr) {
      const next = Number(stepAttr);
      if (next >= 1 && next <= 4) {
        state.step = next;
        render();
      }
      return;
    }

    const kindAttr = target.getAttribute('data-dw-kind');
    if (kindAttr) {
      const found = SUBMISSION_KINDS.find((k) => k.kind === kindAttr);
      if (found) {
        state.draft.kind = found.kind;
        invalidatePreflight();
        render();
      }
      return;
    }

    const rmIdx = target.getAttribute('data-dw-remove-file');
    if (rmIdx !== null) {
      const i = Number(rmIdx);
      if (state.draft.files.length > 1 && i >= 0 && i < state.draft.files.length) {
        state.draft.files.splice(i, 1);
        invalidatePreflight();
        render();
      }
      return;
    }

    const excludeFile = target.getAttribute('data-dw-exclude-file');
    if (excludeFile) {
      state.draft.files = state.draft.files.filter((f) => f.path !== excludeFile);
      if (state.draft.files.length === 0) {
        state.draft.files.push({ path: 'README.md', content: '' });
      }
      invalidatePreflight();
      setStatus(`已排除文件 ${excludeFile}，请重新运行隐私预检。`, 'info');
      render();
      return;
    }

    const selectSub = target.getAttribute('data-dw-select-sub');
    if (selectSub) {
      state.selectedSubmissionId = selectSub;
      render();
      return;
    }

    const openUrl = target.getAttribute('data-dw-open-url');
    if (openUrl) {
      onOpenExternal(openUrl);
      return;
    }

    const action = target.getAttribute('data-dw-action');
    if (action === 'refresh-account') loadAccountStatus();
    else if (action === 'start-device') startDeviceLogin();
    else if (action === 'cancel-device') cancelDeviceLogin();
    else if (action === 'logout') handleLogout();
    else if (action === 'copy-code' && state.flow && state.flow.userCode) {
      if (typeof navigator !== 'undefined' && navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(state.flow.userCode).catch(() => {});
      }
      setStatus('设备码已复制到剪贴板。', 'ok');
      toast('设备码已复制', 'ok');
      render();
    } else if (action === 'open-verify' && state.flow && state.flow.verificationUriComplete) {
      onOpenExternal(state.flow.verificationUriComplete);
    } else if (action === 'add-file') {
      state.draft.files.push({ path: `file-${state.draft.files.length + 1}.txt`, content: '' });
      invalidatePreflight();
      render();
    } else if (action === 'prev-step') {
      if (state.step > 1) { state.step -= 1; render(); }
    } else if (action === 'next-step') {
      if (state.step < 4) {
        state.step += 1;
        render();
        if (state.step === 3 && !state.preflight) runPreflight(false);
      }
    } else if (action === 'run-preflight') runPreflight(false);
    else if (action === 'run-sanitize-preflight') runPreflight(true);
    else if (action === 'submit-artifact') submitToDevRepo();
    else if (action === 'refresh-submissions') loadSubmissions();
    else if (action === 'close-sub-detail') { state.selectedSubmissionId = null; render(); }
    else if (action === 'refresh-observatory') loadLocalObservatory();
  }

  function onInputOrChange(ev) {
    const el = ev.target;
    if (!el || !el.getAttribute) return;

    if (el.getAttribute('data-dw-action') === 'toggle-dev-mode') {
      toggleDeveloperMode(Boolean(el.checked));
      return;
    }

    const field = el.getAttribute('data-dw-field');
    if (field) {
      state.draft[field] = el.type === 'checkbox' ? Boolean(el.checked) : el.value;
      invalidatePreflight();
      return;
    }

    const filePathIdx = el.getAttribute('data-dw-file-path');
    if (filePathIdx !== null) {
      const idx = Number(filePathIdx);
      if (state.draft.files[idx]) {
        state.draft.files[idx].path = el.value;
        invalidatePreflight();
      }
      return;
    }

    const fileContentIdx = el.getAttribute('data-dw-file-content');
    if (fileContentIdx !== null) {
      const idx = Number(fileContentIdx);
      if (state.draft.files[idx]) {
        state.draft.files[idx].content = el.value;
        invalidatePreflight();
      }
    }
  }

  rootEl.addEventListener('click', onClick);
  rootEl.addEventListener('input', onInputOrChange);
  rootEl.addEventListener('change', onInputOrChange);

  render();
  loadAccountStatus();

  return {
    refresh: loadAccountStatus,
    getState: () => ({ ...state }),
    destroy() {
      destroyed = true;
      clearPollTimers();
      clearObservatoryTimer();
      rootEl.removeEventListener('click', onClick);
      rootEl.removeEventListener('input', onInputOrChange);
      rootEl.removeEventListener('change', onInputOrChange);
    },
  };
}
