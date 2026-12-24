/* AgentSoul 双轨更新检测中心前端模块 (src/web/public/update-center.js)
 *
 * 自包含零依赖前端组件，为 Web 控制台设置页提供：
 *   1. 「版本与更新检测」独立设置区块（当前版本、稳定版/预览版徽章、
 *      「启用预览版（Preview）更新检测与通知」开关默认 false、
 *      启动自动检查开关默认 true、「立即检查更新」、「忽略此版本」）；
 *   2. 非侵入式右下角更新通知浮卡（清晰标注 [稳定版] / [预览版]、更新亮点、
 *      一键打开/下载 Release 页面、「忽略此版本」与「稍后提醒」）。
 *
 * 挂载方式：
 *   <script src="/public/update-center.js" defer></script>
 *   window.AgentSoulUpdateCenter.mountSettingsSection(document.getElementById('updateSettingsMount'));
 *   window.AgentSoulUpdateCenter.initAutoCheck();
 */
(function (root) {
  'use strict';

  const API_PREFS = '/api/update/prefs';
  const API_CHECK = '/api/update/check';
  const API_DISMISS = '/api/update/dismiss';
  const STYLE_ID = 'agentsoul-update-center-style';
  const POPUP_ID = 'agentsoul-update-center-popup';

  const state = {
    currentVersion: '—',
    prefs: {
      channel: 'stable',
      enablePreviewUpdates: false,
      autoCheckOnStartup: true,
      dismissedVersion: null,
      lastCheckedAt: null,
    },
    lastCheck: null,
    checking: false,
    saving: false,
    popupShownThisSession: false,
    mountedContainers: new Set(),
  };

  function escapeHtml(raw) {
    return String(raw == null ? '' : raw)
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;')
      .replace(/'/g, '&#39;');
  }

  function safeUrl(raw) {
    const s = String(raw || '').trim();
    return /^https?:\/\//i.test(s) ? s : '';
  }

  async function requestJson(url, options) {
    const controller = new AbortController();
    const timeoutMs = (options && options.timeoutMs) || 12000;
    const timer = setTimeout(() => controller.abort(), timeoutMs);
    try {
      const fetchOpts = Object.assign({}, options || {}, { signal: controller.signal });
      delete fetchOpts.timeoutMs;
      const method = String(fetchOpts.method || 'GET').toUpperCase();
      const token = (typeof root !== 'undefined' && typeof root.__SOUL_TOKEN === 'string')
        ? root.__SOUL_TOKEN.trim()
        : '';
      if (token && method !== 'GET' && method !== 'HEAD') {
        const hdrs = Object.assign({}, fetchOpts.headers || {});
        if (!hdrs['X-Soul-Token'] && !hdrs['x-soul-token']) {
          hdrs['X-Soul-Token'] = token;
        }
        fetchOpts.headers = hdrs;
      }
      const res = await fetch(url, fetchOpts);
      const data = await res.json().catch(() => ({ ok: false, error: `HTTP ${res.status}` }));
      return data;
    } catch (err) {
      return { ok: false, error: (err && err.message) || String(err) };
    } finally {
      clearTimeout(timer);
    }
  }

  function ensureStyles() {
    if (typeof document === 'undefined' || document.getElementById(STYLE_ID)) return;
    const style = document.createElement('style');
    style.id = STYLE_ID;
    style.textContent = `
      .as-uc-card {
        padding: 16px 18px;
        border-radius: 14px;
        background: var(--bg-elevated, rgba(22, 27, 38, 0.92));
        border: 1px solid var(--border-subtle, rgba(148, 163, 184, 0.22));
        color: var(--text-primary, #e2e8f0);
        display: flex;
        flex-direction: column;
        gap: 12px;
        font-family: inherit;
      }
      .as-uc-head {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 10px;
        flex-wrap: wrap;
      }
      .as-uc-title-row {
        display: flex;
        align-items: center;
        gap: 8px;
        flex-wrap: wrap;
      }
      .as-uc-title {
        font-size: 15px;
        font-weight: 600;
        margin: 0;
      }
      .as-uc-badge {
        display: inline-flex;
        align-items: center;
        padding: 2px 9px;
        border-radius: 999px;
        font-size: 11.5px;
        font-weight: 600;
        border: 1px solid currentColor;
        line-height: 1.4;
      }
      .as-uc-badge.stable { color: var(--status-ok, #34d399); background: rgba(52, 211, 153, 0.12); }
      .as-uc-badge.preview { color: var(--status-warn, #f5b971); background: rgba(245, 185, 113, 0.14); }
      .as-uc-badge.version { color: var(--accent-secondary, #7dd3fc); background: rgba(125, 211, 252, 0.12); font-family: var(--font-mono, ui-monospace, SFMono-Regular, Menlo, monospace); }
      .as-uc-sub {
        font-size: 12px;
        color: var(--text-secondary, #94a3b8);
        line-height: 1.55;
      }
      .as-uc-toggles {
        display: flex;
        flex-direction: column;
        gap: 8px;
      }
      .as-uc-check-row {
        display: flex;
        align-items: center;
        gap: 9px;
        font-size: 13px;
        cursor: pointer;
        user-select: none;
      }
      .as-uc-check-row input[type="checkbox"] {
        width: 16px;
        height: 16px;
        accent-color: var(--accent-primary, #60a5fa);
        cursor: pointer;
      }
      .as-uc-tracks {
        display: flex;
        gap: 14px;
        flex-wrap: wrap;
        padding: 10px 12px;
        border-radius: 10px;
        background: var(--bg-input, rgba(15, 23, 42, 0.55));
        border: 1px solid var(--border-subtle, rgba(148, 163, 184, 0.16));
        font-size: 12px;
      }
      .as-uc-actions {
        display: flex;
        gap: 8px;
        flex-wrap: wrap;
        align-items: center;
      }
      .as-uc-btn {
        appearance: none;
        border-radius: 9px;
        padding: 6px 13px;
        font-size: 12.5px;
        font-weight: 500;
        cursor: pointer;
        border: 1px solid var(--border-subtle, rgba(148, 163, 184, 0.28));
        background: transparent;
        color: var(--text-primary, #e2e8f0);
        text-decoration: none;
        display: inline-flex;
        align-items: center;
        gap: 6px;
      }
      .as-uc-btn:disabled { opacity: 0.55; cursor: not-allowed; }
      .as-uc-btn.primary {
        background: var(--accent-primary, #3b82f6);
        border-color: var(--accent-primary, #3b82f6);
        color: #ffffff;
      }
      .as-uc-btn.warn {
        background: var(--status-warn, #d97706);
        border-color: var(--status-warn, #d97706);
        color: #111827;
      }
      .as-uc-err {
        font-size: 12px;
        color: var(--status-bad, #f87171);
      }
      .as-uc-popup {
        position: fixed;
        right: 20px;
        bottom: 24px;
        width: min(420px, calc(100vw - 32px));
        z-index: 9999;
        border-radius: 14px;
        padding: 15px 16px;
        background: var(--bg-elevated, #151b26);
        border: 1px solid var(--accent-primary, rgba(96, 165, 250, 0.5));
        box-shadow: 0 18px 42px rgba(0, 0, 0, 0.42);
        color: var(--text-primary, #f1f5f9);
        display: flex;
        flex-direction: column;
        gap: 10px;
      }
      .as-uc-popup.is-preview {
        border-color: var(--status-warn, rgba(245, 185, 113, 0.6));
      }
      .as-uc-highlights {
        margin: 0;
        padding-left: 18px;
        font-size: 12px;
        line-height: 1.55;
        color: var(--text-secondary, #cbd5e1);
        max-height: 140px;
        overflow: auto;
      }
    `;
    document.head.appendChild(style);
  }

  async function fetchPrefs() {
    const res = await requestJson(API_PREFS, { method: 'GET', timeoutMs: 6000 });
    if (res && res.ok && res.prefs) {
      state.prefs = Object.assign({}, state.prefs, res.prefs);
      if (res.currentVersion) state.currentVersion = res.currentVersion;
    }
    rerenderAll();
    return res;
  }

  async function savePrefs(patch) {
    state.saving = true;
    rerenderAll();
    const res = await requestJson(API_PREFS, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(patch || {}),
      timeoutMs: 8000,
    });
    state.saving = false;
    if (res && res.ok && res.prefs) {
      state.prefs = Object.assign({}, state.prefs, res.prefs);
      if (res.currentVersion) state.currentVersion = res.currentVersion;
    }
    rerenderAll();
    return res;
  }

  async function dismissVersion(version) {
    const payload = version === null ? { clear: true, version: null } : { version };
    const res = await requestJson(API_DISMISS, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
      timeoutMs: 8000,
    });
    if (res && res.ok && res.prefs) {
      state.prefs = Object.assign({}, state.prefs, res.prefs);
      if (state.lastCheck) {
        state.lastCheck.dismissedVersion = res.dismissedVersion;
        const recVer = state.lastCheck.recommendedRelease && state.lastCheck.recommendedRelease.version;
        const same = Boolean(res.dismissedVersion && recVer && String(res.dismissedVersion).toLowerCase() === String(recVer).toLowerCase());
        state.lastCheck.dismissed = same;
        state.lastCheck.shouldPopup = Boolean(state.lastCheck.hasUpdate && !same);
      }
      if (version !== null) closeUpdateNotification();
    }
    rerenderAll();
    return res;
  }

  async function checkUpdates(options) {
    const force = Boolean(options && options.force);
    const allowPopup = options && typeof options.allowPopup === 'boolean' ? options.allowPopup : true;
    state.checking = true;
    rerenderAll();
    const res = await requestJson(`${API_CHECK}?force=${force ? '1' : '0'}`, {
      method: 'GET',
      timeoutMs: 12000,
    });
    state.checking = false;
    state.lastCheck = res;
    if (res && res.currentVersion) state.currentVersion = res.currentVersion;
    if (res && typeof res.enablePreviewUpdates === 'boolean') {
      state.prefs.enablePreviewUpdates = res.enablePreviewUpdates;
      state.prefs.channel = res.activeChannel || (res.enablePreviewUpdates ? 'preview' : 'stable');
    }
    if (res && Object.prototype.hasOwnProperty.call(res, 'dismissedVersion')) {
      state.prefs.dismissedVersion = res.dismissedVersion;
    }
    rerenderAll();

    if (allowPopup && res && res.ok && res.hasUpdate && res.recommendedRelease) {
      if (force || (res.shouldPopup && !state.popupShownThisSession)) {
        state.popupShownThisSession = true;
        showUpdateNotification(res);
      }
    }
    return res;
  }

  function closeUpdateNotification() {
    if (typeof document === 'undefined') return;
    const existing = document.getElementById(POPUP_ID);
    if (existing) existing.remove();
  }

  function showUpdateNotification(checkResult) {
    if (typeof document === 'undefined') return;
    const res = checkResult || state.lastCheck;
    if (!res || !res.hasUpdate || !res.recommendedRelease) return;
    ensureStyles();
    closeUpdateNotification();

    const rel = res.recommendedRelease;
    const isPreview = rel.channel === 'preview' || rel.prerelease === true;
    const tagText = rel.channelTag || (isPreview ? '[预览版]' : '[稳定版]');
    const url = safeUrl(rel.downloadUrl || rel.releaseUrl);
    const releasePageUrl = safeUrl(rel.releaseUrl);
    const highlights = Array.isArray(rel.highlights) ? rel.highlights.slice(0, 5) : [];

    const popup = document.createElement('aside');
    popup.id = POPUP_ID;
    popup.className = `as-uc-popup${isPreview ? ' is-preview' : ''}`;
    popup.setAttribute('role', 'dialog');
    popup.setAttribute('aria-label', 'AgentSoul 新版本更新通知');

    popup.innerHTML = `
      <div class="as-uc-head">
        <div class="as-uc-title-row">
          <span class="as-uc-badge ${isPreview ? 'preview' : 'stable'}">${escapeHtml(tagText)}</span>
          <strong style="font-size:14px">发现新版本 v${escapeHtml(rel.version)}</strong>
        </div>
        <button type="button" class="as-uc-btn" data-uc-close style="padding:2px 8px">关闭</button>
      </div>
      <div class="as-uc-sub">
        当前版本 <code>v${escapeHtml(res.currentVersion || state.currentVersion)}</code> → 最新版本 <code>v${escapeHtml(rel.version)}</code>
        ${rel.publishedAt ? ` · ${escapeHtml(String(rel.publishedAt).slice(0, 10))}` : ''}
      </div>
      ${rel.name ? `<div style="font-size:12.5px;font-weight:600">${escapeHtml(rel.name)}</div>` : ''}
      ${highlights.length ? `<ul class="as-uc-highlights">${highlights.map((h) => `<li>${escapeHtml(h)}</li>`).join('')}</ul>` : ''}
      <div class="as-uc-actions">
        ${url ? `<a class="as-uc-btn ${isPreview ? 'warn' : 'primary'}" href="${escapeHtml(url)}" target="_blank" rel="noopener noreferrer">一键下载 / 获取新版</a>` : ''}
        ${releasePageUrl && releasePageUrl !== url ? `<a class="as-uc-btn" href="${escapeHtml(releasePageUrl)}" target="_blank" rel="noopener noreferrer">查看发布说明</a>` : ''}
        <button type="button" class="as-uc-btn" data-uc-dismiss="${escapeHtml(rel.version)}">忽略此版本</button>
      </div>
    `;

    popup.addEventListener('click', (ev) => {
      const target = ev.target;
      if (!(target instanceof Element)) return;
      if (target.closest('[data-uc-close]')) {
        closeUpdateNotification();
        return;
      }
      const dismissBtn = target.closest('[data-uc-dismiss]');
      if (dismissBtn) {
        const ver = dismissBtn.getAttribute('data-uc-dismiss');
        if (ver) dismissVersion(ver);
      }
    });

    document.body.appendChild(popup);
  }

  function renderSettingsSectionInto(container) {
    if (!container) return;
    ensureStyles();

    const isPreview = Boolean(state.prefs.enablePreviewUpdates);
    const channelBadgeText = isPreview ? '预览版' : '稳定版';
    const check = state.lastCheck;
    const rec = check && check.hasUpdate ? check.recommendedRelease : null;
    const stableVer = check && check.latestStable ? `v${check.latestStable.version}` : '未检测';
    const previewVer = check && check.latestPreview ? `v${check.latestPreview.version}` : '未检测';

    container.innerHTML = `
      <div class="as-uc-card" data-uc-section>
        <div class="as-uc-head">
          <div class="as-uc-title-row">
            <h3 class="as-uc-title">版本与更新检测</h3>
            <span class="as-uc-badge version">当前 v${escapeHtml(state.currentVersion)}</span>
            <span class="as-uc-badge ${isPreview ? 'preview' : 'stable'}">${escapeHtml(channelBadgeText)}</span>
          </div>
          ${state.prefs.lastCheckedAt ? `<span class="as-uc-sub">上次检测：${escapeHtml(String(state.prefs.lastCheckedAt).slice(0, 19).replace('T', ' '))}</span>` : ''}
        </div>

        <div class="as-uc-sub">
          ${isPreview
            ? '已开启双轨更新检测：同时检测稳定正式版（ASstable）与预览版（v4main）；当同版本号正式版已发布时优先推荐稳定版。'
            : '默认仅检测稳定正式版（ASstable）并自动忽略预览版；开启下方预览版选项后才会接收 [预览版] 更新通知。'}
        </div>

        <div class="as-uc-toggles">
          <label class="as-uc-check-row">
            <input type="checkbox" data-uc-preview ${isPreview ? 'checked' : ''} ${state.saving ? 'disabled' : ''}>
            <span>启用预览版（Preview）更新检测与通知</span>
          </label>
          <label class="as-uc-check-row">
            <input type="checkbox" data-uc-autocheck ${state.prefs.autoCheckOnStartup ? 'checked' : ''} ${state.saving ? 'disabled' : ''}>
            <span>启动时自动检查更新</span>
          </label>
        </div>

        <div class="as-uc-tracks">
          <span>稳定版最新：<strong>${escapeHtml(stableVer)}</strong></span>
          <span>预览版最新：<strong>${escapeHtml(previewVer)}</strong></span>
          ${state.prefs.dismissedVersion ? `<span>已忽略版本：<strong>v${escapeHtml(state.prefs.dismissedVersion)}</strong></span>` : ''}
          ${rec ? `<span>可更新：<strong class="as-uc-badge ${rec.channel === 'preview' ? 'preview' : 'stable'}">${escapeHtml(rec.channelTag || (rec.channel === 'preview' ? '[预览版]' : '[稳定版]'))} v${escapeHtml(rec.version)}</strong></span>` : ''}
        </div>

        ${check && check.ok === false && check.error ? `<div class="as-uc-err">检测失败：${escapeHtml(check.error)}</div>` : ''}

        <div class="as-uc-actions">
          <button type="button" class="as-uc-btn primary" data-uc-check-now ${state.checking ? 'disabled' : ''}>
            ${state.checking ? '检查中…' : '立即检查更新'}
          </button>
          ${rec ? `<button type="button" class="as-uc-btn" data-uc-open-popup>打开更新通知</button>` : ''}
          ${rec && !(state.prefs.dismissedVersion && String(state.prefs.dismissedVersion).toLowerCase() === String(rec.version).toLowerCase())
            ? `<button type="button" class="as-uc-btn" data-uc-dismiss-btn="${escapeHtml(rec.version)}">忽略此版本</button>`
            : ''}
          ${state.prefs.dismissedVersion
            ? `<button type="button" class="as-uc-btn" data-uc-clear-dismiss>恢复已忽略版本提醒</button>`
            : ''}
        </div>
      </div>
    `;

    const previewCb = container.querySelector('[data-uc-preview]');
    if (previewCb) {
      previewCb.addEventListener('change', async () => {
        await savePrefs({ enablePreviewUpdates: previewCb.checked });
        await checkUpdates({ force: false, allowPopup: false });
      });
    }

    const autoCb = container.querySelector('[data-uc-autocheck]');
    if (autoCb) {
      autoCb.addEventListener('change', async () => {
        await savePrefs({ autoCheckOnStartup: autoCb.checked });
      });
    }

    const checkBtn = container.querySelector('[data-uc-check-now]');
    if (checkBtn) {
      checkBtn.addEventListener('click', () => {
        checkUpdates({ force: true, allowPopup: true });
      });
    }

    const openPopupBtn = container.querySelector('[data-uc-open-popup]');
    if (openPopupBtn) {
      openPopupBtn.addEventListener('click', () => {
        showUpdateNotification(state.lastCheck);
      });
    }

    const dismissBtn = container.querySelector('[data-uc-dismiss-btn]');
    if (dismissBtn) {
      dismissBtn.addEventListener('click', () => {
        const ver = dismissBtn.getAttribute('data-uc-dismiss-btn');
        if (ver) dismissVersion(ver);
      });
    }

    const clearBtn = container.querySelector('[data-uc-clear-dismiss]');
    if (clearBtn) {
      clearBtn.addEventListener('click', () => {
        dismissVersion(null);
      });
    }
  }

  function rerenderAll() {
    for (const el of state.mountedContainers) {
      if (el && el.isConnected) {
        renderSettingsSectionInto(el);
      } else {
        state.mountedContainers.delete(el);
      }
    }
  }

  async function mountSettingsSection(container) {
    if (!container) return null;
    state.mountedContainers.add(container);
    renderSettingsSectionInto(container);
    await fetchPrefs();
    return state;
  }

  async function initAutoCheck(delayMs) {
    const wait = Number.isFinite(Number(delayMs)) ? Number(delayMs) : 2500;
    await fetchPrefs();
    if (!state.prefs.autoCheckOnStartup) return null;
    return new Promise((resolve) => {
      setTimeout(async () => {
        const res = await checkUpdates({ force: false, allowPopup: true });
        resolve(res);
      }, Math.max(0, wait));
    });
  }

  const api = {
    state,
    fetchPrefs,
    savePrefs,
    checkUpdates,
    dismissVersion,
    showUpdateNotification,
    closeUpdateNotification,
    mountSettingsSection,
    initAutoCheck,
  };

  if (typeof root !== 'undefined') {
    root.AgentSoulUpdateCenter = api;
  }
  if (typeof module !== 'undefined' && module.exports) {
    module.exports = api;
  }
})(typeof window !== 'undefined' ? window : globalThis);
