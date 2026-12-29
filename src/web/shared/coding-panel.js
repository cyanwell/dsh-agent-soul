// src/web/shared/coding-panel.js
// AgentSoul v4 Wave 6.5 — Codex 风格「编码」设置区前端模块（零构建 ES Module）
// 对齐 docs/v4/wave6-harness-v4-spec.md DS9：
//   - 标签切换：偏好设置 / 审查智能体 / 钩子 / Git & Worktrees
//   - 支持自动代码审查开关、触发条件选择、全面审查直到无新问题循环开关、Worktree 状态卡片与一键清理
//   - 严禁硬编码颜色字面量，100% 使用 AgentSoul 主题 CSS 变量令牌，兼容三系主题与降低动效

import { apiGet as defaultApiGet, apiPost as defaultApiPost, apiFetch as defaultApiFetch } from './api.js';

export const CODING_PANEL_STYLE_ID = 'as-coding-panel-styles';

export const CODING_PANEL_TABS = Object.freeze([
  { id: 'preferences', label: '偏好设置' },
  { id: 'review', label: '审查智能体' },
  { id: 'hooks', label: '钩子' },
  { id: 'git-worktrees', label: 'Git & Worktrees' },
]);

const TRIGGER_ITEMS = Object.freeze([
  { key: 'onPrUpdate', label: 'PR 创建或更新' },
  { key: 'beforeGitCommit', label: 'Git 提交前' },
  { key: 'afterWaveComplete', label: 'Wave 完成后' },
]);

const SEVERITY_LEVELS = Object.freeze(['P0', 'P1', 'P2', 'P3']);

const WORKTREE_POLICIES = Object.freeze([
  { value: 'isolated', label: '隔离 Worktree（推荐）' },
  { value: 'shared', label: '共享当前工作区' },
  { value: 'ask', label: '每次启动前询问' },
]);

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

export function normalizeCodingConfig(raw) {
  const src = raw && typeof raw === 'object' ? raw : {};
  const pref = src.preferences && typeof src.preferences === 'object' ? src.preferences : {};
  const rev = src.review && typeof src.review === 'object' ? src.review : {};
  const trig = rev.triggers && typeof rev.triggers === 'object' ? rev.triggers : {};
  return {
    revision: Number.isInteger(Number(src.revision)) ? Number(src.revision) : 1,
    preferences: {
      worktreePolicy: ['isolated', 'shared', 'ask'].includes(pref.worktreePolicy) ? pref.worktreePolicy : 'isolated',
      autoSaveCheckpoint: pref.autoSaveCheckpoint !== false,
      maxConcurrentSubtasks: Math.min(16, Math.max(1, Number(pref.maxConcurrentSubtasks) || 4)),
      commandTimeoutMs: Math.min(600000, Math.max(1000, Number(pref.commandTimeoutMs) || 60000)),
      compactFindingsView: Boolean(pref.compactFindingsView),
      gitCommitTemplate: typeof pref.gitCommitTemplate === 'string' ? pref.gitCommitTemplate : 'feat(scope): summary',
      requireCleanTreeBeforeMerge: pref.requireCleanTreeBeforeMerge !== false,
    },
    review: {
      autoReview: rev.autoReview !== false,
      reviewModel: typeof rev.reviewModel === 'string' && rev.reviewModel.trim() ? rev.reviewModel.trim() : 'independent-default',
      reviewPreset: typeof rev.reviewPreset === 'string' && rev.reviewPreset.trim() ? rev.reviewPreset.trim() : 'Engineering Reviewer',
      triggers: {
        onPrUpdate: trig.onPrUpdate !== false,
        beforeGitCommit: trig.beforeGitCommit !== false,
        afterWaveComplete: trig.afterWaveComplete !== false,
      },
      reviewUntilClean: Boolean(rev.reviewUntilClean),
      blockingSeverities: Array.isArray(rev.blockingSeverities)
        ? rev.blockingSeverities.filter((s) => SEVERITY_LEVELS.includes(s))
        : ['P0', 'P1'],
      maxFixRounds: Math.min(20, Math.max(1, Number(rev.maxFixRounds) || 5)),
    },
  };
}

function injectCodingPanelStyles() {
  if (typeof document === 'undefined') return;
  if (document.getElementById(CODING_PANEL_STYLE_ID)) return;
  const style = document.createElement('style');
  style.id = CODING_PANEL_STYLE_ID;
  style.textContent = `
.cp-root {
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
.cp-header {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 16px 20px;
  background: var(--bg-surface);
  border: var(--surface-border-width, 1px) solid var(--border-subtle);
  border-radius: var(--radius-lg);
  box-shadow: var(--shadow-glass);
}
.cp-title {
  margin: 0;
  font-size: 20px;
  font-weight: 700;
  color: var(--text-primary);
}
.cp-sub {
  font-size: 12px;
  color: var(--text-secondary);
  margin-top: 4px;
}
.cp-layout {
  display: grid;
  grid-template-columns: 210px minmax(0, 1fr);
  gap: 16px;
  align-items: start;
}
.cp-nav {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 12px;
  background: var(--bg-surface);
  border: var(--surface-border-width, 1px) solid var(--border-subtle);
  border-radius: var(--radius-lg);
}
.cp-nav-btn {
  text-align: left;
  padding: 9px 12px;
  border-radius: var(--radius-sm);
  border: 1px solid transparent;
  background: transparent;
  color: var(--text-secondary);
  font-size: 13px;
  font-weight: 600;
  cursor: pointer;
  transition: background var(--dur-fast) var(--ease-out), color var(--dur-fast) var(--ease-out), border-color var(--dur-fast) var(--ease-out);
}
.cp-nav-btn:hover {
  background: var(--bg-hover);
  color: var(--text-primary);
}
.cp-nav-btn[aria-selected="true"] {
  background: var(--bg-active);
  color: var(--text-primary);
  border-color: var(--accent-ice);
}
.cp-nav-btn:focus-visible,
.cp-btn:focus-visible,
.cp-input:focus-visible,
.cp-select:focus-visible {
  outline: 2px solid var(--focus-ring, var(--accent-ice));
  outline-offset: 2px;
}
.cp-card {
  background: var(--bg-surface);
  border: var(--surface-border-width, 1px) solid var(--border-subtle);
  border-radius: var(--radius-lg);
  box-shadow: var(--shadow-glass);
  padding: 18px 20px;
  display: flex;
  flex-direction: column;
  gap: 14px;
}
.cp-subcard {
  background: var(--bg-elevated);
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-md);
  padding: 14px 16px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.cp-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
}
.cp-between {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}
.cp-field-row {
  display: grid;
  grid-template-columns: minmax(160px, 220px) minmax(0, 1fr);
  gap: 12px;
  align-items: center;
}
.cp-label {
  font-size: 13px;
  font-weight: 600;
  color: var(--text-primary);
}
.cp-help {
  font-size: 12px;
  color: var(--text-muted);
}
.cp-mono {
  font-family: var(--font-mono);
}
.cp-input,
.cp-select {
  width: 100%;
  box-sizing: border-box;
  padding: 8px 12px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-default);
  background: var(--bg-input);
  color: var(--text-primary);
  font-size: 13.5px;
}
.cp-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  padding: 7px 13px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-default);
  background: var(--bg-elevated);
  color: var(--text-primary);
  font-size: 13px;
  font-weight: 600;
  cursor: pointer;
  transition: background var(--dur-fast) var(--ease-out), border-color var(--dur-fast) var(--ease-out), opacity var(--dur-fast) var(--ease-out);
}
.cp-btn:hover:not(:disabled) {
  background: var(--bg-hover);
  border-color: var(--border-glow);
}
.cp-btn:disabled {
  opacity: 0.48;
  cursor: not-allowed;
}
.cp-btn-primary {
  background: var(--accent-ice);
  border-color: var(--accent-ice);
  color: var(--on-accent, var(--bg-void));
}
.cp-btn-danger {
  color: var(--status-bad);
  border-color: var(--status-bad-border);
  background: var(--status-bad-bg);
}
.cp-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 3px 10px;
  border-radius: var(--radius-pill);
  font-size: 12px;
  font-weight: 600;
  border: 1px solid var(--border-subtle);
  background: var(--bg-input);
  color: var(--text-secondary);
}
.cp-chip[data-tone="ok"] {
  color: var(--status-ok);
  background: var(--status-ok-bg);
  border-color: var(--status-ok-border);
}
.cp-chip[data-tone="warn"] {
  color: var(--status-warn);
  background: var(--status-warn-bg);
  border-color: var(--status-warn-border);
}
.cp-chip[data-tone="bad"] {
  color: var(--status-bad);
  background: var(--status-bad-bg);
  border-color: var(--status-bad-border);
}
.cp-chip[data-tone="info"] {
  color: var(--status-info);
  background: var(--status-info-bg);
  border-color: var(--status-info-border);
}
.cp-sev-btn {
  padding: 5px 12px;
  border-radius: var(--radius-pill);
  border: 1px solid var(--border-default);
  background: var(--bg-input);
  color: var(--text-secondary);
  font-family: var(--font-mono);
  font-size: 12px;
  font-weight: 700;
  cursor: pointer;
}
.cp-sev-btn[aria-pressed="true"] {
  background: var(--status-bad-bg);
  color: var(--status-bad);
  border-color: var(--status-bad-border);
}
.cp-kv-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(140px, 1fr));
  gap: 10px;
}
.cp-kv {
  padding: 10px 12px;
  border-radius: var(--radius-sm);
  background: var(--bg-input);
  border: 1px solid var(--border-subtle);
}
.cp-kv-k {
  font-size: 11.5px;
  color: var(--text-muted);
}
.cp-kv-v {
  font-size: 14px;
  font-weight: 700;
  color: var(--text-primary);
  margin-top: 4px;
}
.cp-status {
  padding: 9px 12px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  background: var(--bg-elevated);
  font-size: 12.5px;
  color: var(--text-secondary);
}
.cp-status[data-tone="ok"] {
  border-color: var(--status-ok-border);
  background: var(--status-ok-bg);
  color: var(--status-ok);
}
.cp-status[data-tone="bad"] {
  border-color: var(--status-bad-border);
  background: var(--status-bad-bg);
  color: var(--status-bad);
}

/* 三系主题适配（零硬编码色值） */
[data-surface-style="double-rim"] .cp-card,
[data-surface-style="double-rim"] .cp-header {
  box-shadow: var(--shadow-glass), inset 0 0 0 var(--double-rim-inset, 5px) transparent, inset 0 0 0 calc(var(--double-rim-inset, 5px) + 1px) var(--border-subtle);
}
[data-theme^="p3r-"] .cp-nav-btn[aria-selected="true"] {
  border-left: 3px solid var(--accent-ice);
  border-radius: 2px;
}

@media (max-width: 760px) {
  .cp-layout {
    grid-template-columns: 1fr;
  }
  .cp-nav {
    flex-direction: row;
    flex-wrap: wrap;
  }
  .cp-field-row {
    grid-template-columns: 1fr;
  }
}

@media (prefers-reduced-motion: reduce) {
  .cp-root *,
  .cp-root *::before,
  .cp-root *::after {
    animation-duration: 0.01ms !important;
    animation-iteration-count: 1 !important;
    transition-duration: 90ms !important;
    transform: none !important;
  }
}
[data-motion="reduced"] .cp-root *,
[data-motion="zen"] .cp-root * {
  animation: none !important;
  transition-duration: 90ms !important;
  transform: none !important;
}
`;
  document.head.appendChild(style);
}

export function mountCodingPanel(rootEl, deps = {}) {
  if (!rootEl) {
    return { refresh: async () => {}, destroy: () => {}, getState: () => null };
  }
  injectCodingPanelStyles();

  const apiGet = typeof deps.apiGet === 'function' ? deps.apiGet : defaultApiGet;
  const apiPost = typeof deps.apiPost === 'function' ? deps.apiPost : defaultApiPost;
  const apiPut = typeof deps.apiPut === 'function'
    ? deps.apiPut
    : (url, body) => defaultApiFetch(url, { method: 'PUT', body });
  const toast = typeof deps.toast === 'function' ? deps.toast : () => {};
  const onOpenWorkbench = typeof deps.onOpenWorkbench === 'function' ? deps.onOpenWorkbench : null;

  const state = {
    activeTab: 'review',
    busy: false,
    config: normalizeCodingConfig(null),
    hooks: [],
    reviewRuns: [],
    latestSummary: { P0: 0, P1: 0, P2: 0, P3: 0 },
    selectedReviewId: null,
    gitStatus: null,
    worktrees: [],
    totalDiskBytes: 0,
    runs: [],
    statusTone: 'info',
    statusText: 'Coding 控制面已就绪。',
  };

  let destroyed = false;

  function setStatus(text, tone = 'info') {
    state.statusText = String(text || '');
    state.statusTone = tone;
  }

  async function refreshAll() {
    state.busy = true;
    render();
    const [cfgRes, hookRes, revRes, gitRes, wtRes, runRes] = await Promise.all([
      apiGet('/api/coding/config'),
      apiGet('/api/coding/hooks'),
      apiGet('/api/coding/review/runs'),
      apiGet('/api/coding/git/status'),
      apiGet('/api/coding/worktrees'),
      apiGet('/api/coding/runs'),
    ]);
    state.busy = false;
    if (destroyed) return;
    if (cfgRes && cfgRes.ok && cfgRes.config) state.config = normalizeCodingConfig(cfgRes.config);
    if (hookRes && hookRes.ok && Array.isArray(hookRes.hooks)) state.hooks = hookRes.hooks;
    if (revRes && revRes.ok) {
      state.reviewRuns = Array.isArray(revRes.runs) ? revRes.runs : [];
      if (revRes.latestSummary) state.latestSummary = revRes.latestSummary;
    }
    if (gitRes && gitRes.ok) state.gitStatus = gitRes;
    if (wtRes && wtRes.ok) {
      state.worktrees = Array.isArray(wtRes.worktrees) ? wtRes.worktrees : [];
      state.totalDiskBytes = Number(wtRes.totalDiskBytes) || 0;
    }
    if (runRes && runRes.ok && Array.isArray(runRes.runs)) state.runs = runRes.runs;
    render();
  }

  async function saveConfig() {
    state.busy = true;
    setStatus('正在保存编码配置…', 'info');
    render();
    const res = await apiPut('/api/coding/config', {
      expectedRevision: state.config.revision,
      preferences: state.config.preferences,
      review: state.config.review,
    });
    state.busy = false;
    if (destroyed) return;
    if (res && res.ok && res.config) {
      state.config = normalizeCodingConfig(res.config);
      setStatus(`配置已保存（版本 #${state.config.revision}）。`, 'ok');
      toast('Coding 配置已保存', 'ok');
    } else {
      setStatus((res && res.error) || '保存配置失败', 'bad');
    }
    render();
  }

  async function triggerReviewNow() {
    state.busy = true;
    setStatus('正在触发独立代码审查…', 'info');
    render();
    const res = await apiPost('/api/coding/review/trigger', {
      trigger: 'manual',
      preset: state.config.review.reviewPreset,
      model: state.config.review.reviewModel,
      reviewUntilClean: state.config.review.reviewUntilClean,
      maxRounds: state.config.review.maxFixRounds,
    });
    state.busy = false;
    if (destroyed) return;
    if (res && res.ok && res.run) {
      state.reviewRuns = [res.run, ...state.reviewRuns.filter((r) => r.id !== res.run.id)];
      state.latestSummary = res.run.counts;
      state.selectedReviewId = res.run.id;
      setStatus(`审查完成：${res.run.counts.P0} P0 · ${res.run.counts.P1} P1 · ${res.run.counts.P2} P2`, res.run.blocking ? 'bad' : 'ok');
      toast('代码审查已完成', 'ok');
    } else {
      setStatus((res && res.error) || '触发审查失败', 'bad');
    }
    render();
  }

  async function toggleHook(hookId, enabled) {
    const res = await apiPost('/api/coding/hooks', { id: hookId, enabled: Boolean(enabled) });
    if (destroyed) return;
    if (res && res.ok && res.hook) {
      state.hooks = state.hooks.map((h) => (h.id === hookId ? res.hook : h));
      setStatus(`已${res.hook.enabled ? '启用' : '停用'}钩子 ${hookId}。`, 'ok');
    } else {
      setStatus((res && res.error) || '更新钩子失败', 'bad');
    }
    render();
  }

  async function testHookNow(hookId) {
    state.busy = true;
    setStatus(`正在受控测试钩子 ${hookId}…`, 'info');
    render();
    const res = await apiPost('/api/coding/hooks/test', { id: hookId });
    state.busy = false;
    if (destroyed) return;
    if (res && res.ok) {
      setStatus(`钩子 ${hookId} 测试${res.passed ? '通过' : '失败'}（${res.durationMs} ms）：${res.message}`, res.passed ? 'ok' : 'bad');
      const hookRes = await apiGet('/api/coding/hooks');
      if (!destroyed && hookRes && hookRes.ok && Array.isArray(hookRes.hooks)) state.hooks = hookRes.hooks;
    } else {
      setStatus((res && res.error) || '测试钩子失败', 'bad');
    }
    render();
  }

  async function cleanupWorktree(worktreeId, force = false) {
    state.busy = true;
    setStatus(`正在安全回收 Worktree ${worktreeId}…`, 'info');
    render();
    const res = await apiPost(`/api/coding/worktrees/${encodeURIComponent(worktreeId)}/cleanup`, { force });
    state.busy = false;
    if (destroyed) return;
    if (res && res.ok) {
      state.worktrees = state.worktrees.filter((w) => w.id !== worktreeId);
      setStatus(res.metadataOnly ? '已移除登记，没有删除项目文件。' : `已回收 Worktree ${worktreeId}（释放 ${formatBytes(res.reclaimedBytes)}）。`, 'ok');
      toast(res.metadataOnly ? '已移除登记' : 'Worktree 已清理', 'ok');
    } else {
      setStatus((res && res.error) || '清理 Worktree 失败', 'bad');
    }
    render();
  }

  async function integrateWorktree(worktreeId) {
    state.busy = true;
    render();
    const res = await apiPost(`/api/coding/worktrees/${encodeURIComponent(worktreeId)}/integrate`, {});
    state.busy = false;
    if (destroyed) return;
    if (res && res.ok && res.worktree && res.integrated && res.mergedSha) {
      state.worktrees = state.worktrees.map((w) => (w.id === worktreeId ? res.worktree : w));
      setStatus(res.noOp ? '工作区没有待整合的差异。' : `已整合到提交 ${String(res.mergedSha).slice(0,12)}。`, 'ok');
    } else {
      setStatus((res && res.error) || '整合 Worktree 失败', 'bad');
    }
    render();
  }

  function renderPreferencesTab() {
    const p = state.config.preferences;
    return `
      <div class="cp-card" data-cp-panel="preferences">
        <div class="cp-between">
          <div>
            <strong style="font-size:16px">偏好设置</strong>
            <div class="cp-sub">配置默认工作区隔离、检查点与并行子任务上限</div>
          </div>
          <button type="button" class="cp-btn cp-btn-primary" data-cp-action="save-config" ${state.busy ? 'disabled' : ''}>保存配置</button>
        </div>

        <div class="cp-field-row">
          <label class="cp-label">默认 Worktree 策略</label>
          <select class="cp-select" data-cp-pref="worktreePolicy">
            ${WORKTREE_POLICIES.map((o) => `<option value="${o.value}" ${p.worktreePolicy === o.value ? 'selected' : ''}>${escapeHtml(o.label)}</option>`).join('')}
          </select>
        </div>

        <div class="cp-field-row">
          <label class="cp-label">最大并发子任务数</label>
          <input class="cp-input cp-mono" type="number" min="1" max="16" data-cp-pref="maxConcurrentSubtasks" value="${escapeHtml(p.maxConcurrentSubtasks)}" />
        </div>

        <div class="cp-field-row">
          <label class="cp-label">命令执行超时 (ms)</label>
          <input class="cp-input cp-mono" type="number" min="1000" max="600000" step="1000" data-cp-pref="commandTimeoutMs" value="${escapeHtml(p.commandTimeoutMs)}" />
        </div>

        <div class="cp-field-row">
          <label class="cp-label">自动保存检查点</label>
          <label class="cp-row" style="cursor:pointer">
            <input type="checkbox" data-cp-pref="autoSaveCheckpoint" ${p.autoSaveCheckpoint ? 'checked' : ''} />
            <span class="cp-help">每轮工程步骤完成后自动记录断点以便断线恢复</span>
          </label>
        </div>

        <div class="cp-field-row">
          <label class="cp-label">整合前要求净树</label>
          <label class="cp-row" style="cursor:pointer">
            <input type="checkbox" data-cp-pref="requireCleanTreeBeforeMerge" ${p.requireCleanTreeBeforeMerge ? 'checked' : ''} />
            <span class="cp-help">Worktree 含未提交更改时阻止直接整合</span>
          </label>
        </div>

        <div class="cp-subcard">
          <div class="cp-between">
            <strong style="font-size:13.5px">最近工程任务 (${state.runs.length})</strong>
            <span class="cp-help">RunStep 统一进度投影</span>
          </div>
          ${state.runs.length === 0 ? '<div class="cp-help">当前暂无运行中的持久工程任务。</div>' : state.runs.slice(0, 3).map((r) => `
            <div class="cp-between">
              <div>
                <strong>${escapeHtml(r.title)}</strong>
                <div class="cp-help cp-mono">${escapeHtml(r.branch)} · Checkpoint #${escapeHtml(r.checkpointSeq)} · ${r.steps.length} 步</div>
              </div>
              <span class="cp-chip" data-tone="${r.status === 'running' ? 'ok' : (r.status === 'aborted' ? 'bad' : 'info')}">${escapeHtml(r.status)}</span>
            </div>
          `).join('')}
        </div>
      </div>
    `;
  }

  function renderReviewTab() {
    const r = state.config.review;
    const sum = state.latestSummary || { P0: 0, P1: 0, P2: 0 };
    const selectedRun = state.reviewRuns.find((item) => item.id === state.selectedReviewId) || state.reviewRuns[0] || null;

    return `
      <div class="cp-card" data-cp-panel="review">
        <div class="cp-between">
          <div>
            <strong style="font-size:16px">Code Review Agent · 审查智能体</strong>
            <div class="cp-sub">配置自动代码审查、触发条件与循环审查直到无新问题策略</div>
          </div>
          <div class="cp-row">
            <button type="button" class="cp-btn" data-cp-action="trigger-review" ${state.busy ? 'disabled' : ''}>立即触发审查</button>
            <button type="button" class="cp-btn cp-btn-primary" data-cp-action="save-config" ${state.busy ? 'disabled' : ''}>保存</button>
          </div>
        </div>

        <div class="cp-field-row">
          <label class="cp-label">自动代码审查</label>
          <label class="cp-row" style="cursor:pointer">
            <input type="checkbox" data-cp-review="autoReview" ${r.autoReview ? 'checked' : ''} />
            <span class="cp-help">${r.autoReview ? '已开启：命中触发条件时自动调度独立审查' : '已关闭：仅手动触发审查'}</span>
          </label>
        </div>

        <div class="cp-field-row">
          <label class="cp-label">审查模型</label>
          <input class="cp-input cp-mono" data-cp-review="reviewModel" value="${escapeHtml(r.reviewModel)}" placeholder="independent-default" />
        </div>

        <div class="cp-field-row">
          <label class="cp-label">审查预设</label>
          <input class="cp-input" data-cp-review="reviewPreset" value="${escapeHtml(r.reviewPreset)}" placeholder="Engineering Reviewer" />
        </div>

        <div class="cp-field-row">
          <label class="cp-label">自动触发条件</label>
          <div class="cp-row">
            ${TRIGGER_ITEMS.map((t) => `
              <label class="cp-row" style="cursor:pointer">
                <input type="checkbox" data-cp-trigger="${t.key}" ${r.triggers[t.key] ? 'checked' : ''} />
                <span>${escapeHtml(t.label)}</span>
              </label>
            `).join('')}
          </div>
        </div>

        <div class="cp-field-row">
          <label class="cp-label">全面审查直到无新问题</label>
          <label class="cp-row" style="cursor:pointer">
            <input type="checkbox" data-cp-review="reviewUntilClean" ${r.reviewUntilClean ? 'checked' : ''} />
            <span class="cp-help">开启后在最大修复轮数上限内循环复审，直到无新增阻断级问题</span>
          </label>
        </div>

        <div class="cp-field-row">
          <label class="cp-label">阻断级别</label>
          <div class="cp-row">
            ${SEVERITY_LEVELS.map((sev) => `
              <button type="button" class="cp-sev-btn" data-cp-severity="${sev}" aria-pressed="${r.blockingSeverities.includes(sev) ? 'true' : 'false'}">${sev}</button>
            `).join('')}
          </div>
        </div>

        <div class="cp-field-row">
          <label class="cp-label">最大修复轮数</label>
          <input class="cp-input cp-mono" type="number" min="1" max="20" data-cp-review="maxFixRounds" value="${escapeHtml(r.maxFixRounds)}" style="max-width:120px" />
        </div>

        <div class="cp-subcard">
          <div class="cp-between">
            <div class="cp-row">
              <strong style="font-size:13.5px">最近审查</strong>
              <span class="cp-chip cp-mono" data-tone="${(sum.P0 > 0 || sum.P1 > 0) ? 'bad' : 'ok'}">${escapeHtml(sum.P0 || 0)} P0 · ${escapeHtml(sum.P1 || 0)} P1 · ${escapeHtml(sum.P2 || 0)} P2</span>
            </div>
            ${selectedRun ? `<span class="cp-help cp-mono">${escapeHtml(selectedRun.id)} · 第 ${escapeHtml(selectedRun.round)}/${escapeHtml(selectedRun.maxRounds)} 轮</span>` : '<span class="cp-help">尚无历史审查记录</span>'}
          </div>
          ${selectedRun && selectedRun.findings && selectedRun.findings.length ? selectedRun.findings.map((f) => `
            <div class="cp-between">
              <span class="cp-mono" style="font-size:12px">[${escapeHtml(f.severity)}] ${escapeHtml(f.file || '—')}${f.line ? ':' + escapeHtml(f.line) : ''} — ${escapeHtml(f.title)}</span>
              <span class="cp-chip">${escapeHtml(f.status)}</span>
            </div>
          `).join('') : '<div class="cp-help">最近一次审查未发现待修复问题。</div>'}
        </div>
      </div>
    `;
  }

  function renderHooksTab() {
    return `
      <div class="cp-card" data-cp-panel="hooks">
        <div class="cp-between">
          <div>
            <strong style="font-size:16px">Hooks · 生命周期钩子</strong>
            <div class="cp-sub">仅展示受控钩子脱敏元数据与最近演练状态，不暴露本机命令原文</div>
          </div>
          <button type="button" class="cp-btn" data-cp-action="refresh-all" ${state.busy ? 'disabled' : ''}>刷新</button>
        </div>

        ${state.hooks.length === 0 ? '<div class="cp-help">暂无已注册的编码钩子。</div>' : state.hooks.map((h) => `
          <div class="cp-subcard" data-cp-hook="${escapeHtml(h.id)}">
            <div class="cp-between">
              <div>
                <strong>${escapeHtml(h.name)}</strong>
                <span class="cp-chip cp-mono" data-tone="info" style="margin-left:8px">${escapeHtml(h.lifecycle)}</span>
                <span class="cp-chip" data-tone="${h.trusted ? 'ok' : 'warn'}" style="margin-left:6px">${h.trusted ? '可信' : '未受信任'}</span>
              </div>
              <div class="cp-row">
                <label class="cp-row" style="cursor:pointer;font-size:12.5px">
                  <input type="checkbox" data-cp-hook-toggle="${escapeHtml(h.id)}" ${h.enabled ? 'checked' : ''} />
                  <span>${h.enabled ? '已启用' : '已停用'}</span>
                </label>
                <button type="button" class="cp-btn" data-cp-hook-test="${escapeHtml(h.id)}" ${(!h.trusted || state.busy) ? 'disabled' : ''}>测试运行</button>
              </div>
            </div>
            <div class="cp-help">${escapeHtml(h.summary)} · 超时 ${escapeHtml(h.timeoutMs)} ms · 最近状态：${escapeHtml(h.lastStatus)}</div>
          </div>
        `).join('')}
      </div>
    `;
  }

  function renderGitWorktreesTab() {
    const g = state.gitStatus || {};
    return `
      <div class="cp-card" data-cp-panel="git-worktrees">
        <div class="cp-between">
          <div>
            <strong style="font-size:16px">Git &amp; Worktrees</strong>
            <div class="cp-sub">仓库脱敏状态、提交模板与隔离 Worktree 状态卡片</div>
          </div>
          <button type="button" class="cp-btn" data-cp-action="refresh-all" ${state.busy ? 'disabled' : ''}>刷新状态</button>
        </div>

        <div class="cp-kv-grid">
          <div class="cp-kv"><div class="cp-kv-k">当前分支</div><div class="cp-kv-v cp-mono">${escapeHtml(g.branch || '—')}</div></div>
          <div class="cp-kv"><div class="cp-kv-k">Ahead / Behind</div><div class="cp-kv-v cp-mono">+${escapeHtml(g.ahead ?? 0)} / -${escapeHtml(g.behind ?? 0)}</div></div>
          <div class="cp-kv"><div class="cp-kv-k">暂存 / 未暂存 / 未跟踪</div><div class="cp-kv-v cp-mono">${escapeHtml(g.stagedCount ?? 0)} / ${escapeHtml(g.unstagedCount ?? 0)} / ${escapeHtml(g.untrackedCount ?? 0)}</div></div>
          <div class="cp-kv"><div class="cp-kv-k">Worktrees 总占用</div><div class="cp-kv-v cp-mono">${escapeHtml(formatBytes(state.totalDiskBytes))}</div></div>
        </div>

        <div class="cp-field-row">
          <label class="cp-label">提交信息模板</label>
          <div class="cp-row">
            <input class="cp-input cp-mono" style="flex:1" data-cp-pref="gitCommitTemplate" value="${escapeHtml(state.config.preferences.gitCommitTemplate)}" />
            <button type="button" class="cp-btn cp-btn-primary" data-cp-action="save-config" ${state.busy ? 'disabled' : ''}>保存模板</button>
          </div>
        </div>

        <div class="cp-between" style="margin-top:4px">
          <strong style="font-size:14px">Worktree 状态卡片 (${state.worktrees.length})</strong>
          <span class="cp-help">已脱敏相对标识，锁定项受清理保护</span>
        </div>

        ${state.worktrees.length === 0 ? '<div class="cp-subcard"><div class="cp-help">当前没有活跃的隔离 Worktree。</div></div>' : state.worktrees.map((wt) => `
          <div class="cp-subcard" data-cp-worktree="${escapeHtml(wt.id)}">
            <div class="cp-between">
              <div>
                <strong class="cp-mono">${escapeHtml(wt.branch)}</strong>
                <span class="cp-help cp-mono" style="margin-left:8px">基线 ${escapeHtml(wt.baseRef)} · ${escapeHtml(wt.workspaceRel)}</span>
              </div>
              <div class="cp-row">
                <span class="cp-chip" data-tone="${wt.metadataOnly || wt.dirty ? 'warn' : 'ok'}">${wt.metadataOnly ? '仅登记' : wt.dirty ? '有未提交更改' : '净树'}</span>
                ${wt.locked ? '<span class="cp-chip" data-tone="bad">已锁定</span>' : ''}
                <span class="cp-chip cp-mono">${escapeHtml(formatBytes(wt.diskBytes))}</span>
              </div>
            </div>
            <div class="cp-between">
              <span class="cp-help">任务归属：${escapeHtml(wt.taskId || '未绑定')} · 状态：${escapeHtml(wt.status)}</span>
              <div class="cp-row">
                <button type="button" class="cp-btn" data-cp-wt-integrate="${escapeHtml(wt.id)}" ${wt.metadataOnly || state.busy ? 'disabled' : ''}>${wt.metadataOnly ? '未建工作区' : '整合'}</button>
                <button type="button" class="cp-btn cp-btn-danger" data-cp-wt-cleanup="${escapeHtml(wt.id)}" ${(wt.locked || state.busy) ? 'disabled' : ''}>${wt.metadataOnly ? '移除登记' : '一键清理'}</button>
              </div>
            </div>
          </div>
        `).join('')}
      </div>
    `;
  }

  function render() {
    if (destroyed) return;
    let bodyHtml = '';
    if (state.activeTab === 'preferences') bodyHtml = renderPreferencesTab();
    else if (state.activeTab === 'review') bodyHtml = renderReviewTab();
    else if (state.activeTab === 'hooks') bodyHtml = renderHooksTab();
    else bodyHtml = renderGitWorktreesTab();

    rootEl.innerHTML = `
      <div class="cp-root" data-component="CodingPanel">
        <div class="cp-header">
          <div>
            <h2 class="cp-title">编码 · Coding</h2>
            <div class="cp-sub">Codex 风格工程控制面：偏好设置、自动审查智能体、生命周期钩子与隔离 Worktree 治理</div>
          </div>
          <div class="cp-row">
            <span class="cp-chip cp-mono" data-tone="info">rev #${escapeHtml(state.config.revision)}</span>
            ${onOpenWorkbench ? '<button type="button" class="cp-btn" data-cp-action="open-workbench">开发者工作台 →</button>' : ''}
          </div>
        </div>

        <div class="cp-layout">
          <nav class="cp-nav" role="tablist" aria-label="Coding 设置分区">
            ${CODING_PANEL_TABS.map((t) => `
              <button type="button" class="cp-nav-btn" role="tab" data-cp-tab="${t.id}" aria-selected="${state.activeTab === t.id ? 'true' : 'false'}">
                ${escapeHtml(t.label)}
              </button>
            `).join('')}
          </nav>
          <div>${bodyHtml}</div>
        </div>

        <div class="cp-status" role="status" aria-live="polite" data-tone="${state.statusTone}">
          ${escapeHtml(state.statusText)}
        </div>
      </div>
    `;
  }

  function onClick(ev) {
    const target = ev.target && ev.target.closest ? ev.target.closest('button') : null;
    if (!target) return;

    const tab = target.getAttribute('data-cp-tab');
    if (tab) {
      state.activeTab = tab;
      render();
      return;
    }

    const sev = target.getAttribute('data-cp-severity');
    if (sev && SEVERITY_LEVELS.includes(sev)) {
      const list = state.config.review.blockingSeverities;
      const idx = list.indexOf(sev);
      if (idx >= 0) list.splice(idx, 1);
      else list.push(sev);
      render();
      return;
    }

    const hookTest = target.getAttribute('data-cp-hook-test');
    if (hookTest) { testHookNow(hookTest); return; }

    const wtCleanup = target.getAttribute('data-cp-wt-cleanup');
    if (wtCleanup) { cleanupWorktree(wtCleanup, false); return; }

    const wtIntegrate = target.getAttribute('data-cp-wt-integrate');
    if (wtIntegrate) { integrateWorktree(wtIntegrate); return; }

    const action = target.getAttribute('data-cp-action');
    if (action === 'save-config') saveConfig();
    else if (action === 'trigger-review') triggerReviewNow();
    else if (action === 'refresh-all') refreshAll();
    else if (action === 'open-workbench' && onOpenWorkbench) onOpenWorkbench();
  }

  function onInputOrChange(ev) {
    const el = ev.target;
    if (!el || !el.getAttribute) return;

    const prefKey = el.getAttribute('data-cp-pref');
    if (prefKey) {
      if (el.type === 'checkbox') state.config.preferences[prefKey] = Boolean(el.checked);
      else if (el.type === 'number') state.config.preferences[prefKey] = Number(el.value) || 0;
      else state.config.preferences[prefKey] = el.value;
      return;
    }

    const revKey = el.getAttribute('data-cp-review');
    if (revKey) {
      if (el.type === 'checkbox') {
        state.config.review[revKey] = Boolean(el.checked);
        render();
      } else if (el.type === 'number') {
        state.config.review[revKey] = Number(el.value) || 1;
      } else {
        state.config.review[revKey] = el.value;
      }
      return;
    }

    const trigKey = el.getAttribute('data-cp-trigger');
    if (trigKey) {
      state.config.review.triggers[trigKey] = Boolean(el.checked);
      return;
    }

    const hookToggle = el.getAttribute('data-cp-hook-toggle');
    if (hookToggle) {
      toggleHook(hookToggle, Boolean(el.checked));
    }
  }

  rootEl.addEventListener('click', onClick);
  rootEl.addEventListener('input', onInputOrChange);
  rootEl.addEventListener('change', onInputOrChange);

  render();
  refreshAll();

  return {
    refresh: refreshAll,
    getState: () => ({ ...state }),
    destroy() {
      destroyed = true;
      rootEl.removeEventListener('click', onClick);
      rootEl.removeEventListener('input', onInputOrChange);
      rootEl.removeEventListener('change', onInputOrChange);
    },
  };
}
