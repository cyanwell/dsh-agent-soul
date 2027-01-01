/**
 * AgentSoul v4 Global Unified AppShell (48px Floating Obsidian Glass Topbar)
 * Dual-client aligned with Rust Native Desktop (7 orthogonal domains + dynamic theme switcher + IonWindowMode + Update + GitHub Feedback).
 */

import { apiGet, apiPost, createPoller, escapeHtml, copyText } from './api.js';
import { themeEngine, classifyThemeGroup } from './theme-engine.js';
import { attachPresetUi, presetPicker } from './preset-ui.js';
import { attachWallpaper } from './wallpaper.js';

export { themeEngine };

const NAV_ITEMS = [
  {
    id: 'chat',
    href: '/chat',
    label: '对话',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15a4 4 0 0 1-4 4H8l-5 3V7a4 4 0 0 1 4-4h10a4 4 0 0 1 4 4z"/></svg>',
  },
  {
    id: 'onechat',
    href: '/onechat',
    label: 'OneChat',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="14" rx="3"/><path d="M8 21h8M9 11h6M9 8h3"/></svg>',
  },
  {
    id: 'lumen',
    href: '/lumen',
    label: '灵境',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3l2.4 5.4L20 10.5l-4.2 3.8 1 5.7L12 17.2 7.2 20l1-5.7L4 10.5l5.6-2.1L12 3Z"/></svg>',
  },
  {
    id: 'echo',
    href: '/echo',
    label: '记忆',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="7"/><line x1="21" y1="21" x2="16.65" y2="16.65"/><path d="M11 8v6M8 11h6"/></svg>',
  },
  {
    id: 'committee',
    href: '/committee',
    label: '团队',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 21v-2a4 4 0 0 1 4-4h4a4 4 0 0 1 4 4v2"/><circle cx="9" cy="7" r="3.2"/><path d="M17 21v-2a4 4 0 0 0-3-3.87"/><path d="M14.5 4.2a3.2 3.2 0 0 1 0 6.1"/></svg>',
  },
  {
    id: 'events',
    href: '/events',
    label: 'AuraBot',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="7" width="16" height="12" rx="3"/><path d="M12 3v4"/><circle cx="9.2" cy="12.8" r="1.2" fill="currentColor" stroke="none"/><circle cx="14.8" cy="12.8" r="1.2" fill="currentColor" stroke="none"/><path d="M9.5 16h5"/></svg>',
  },
  {
    id: 'plugins',
    href: '/plugins',
    label: '插件',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M14.7 4.3a2.3 2.3 0 0 1 3.3 3.3l-1.1 1.1 2.2 2.2a2 2 0 0 1 0 2.8l-5.4 5.4a2 2 0 0 1-2.8 0l-2.2-2.2-1.1 1.1a2.3 2.3 0 0 1-3.3-3.3l1.1-1.1-2.2-2.2a2 2 0 0 1 0-2.8l5.4-5.4a2 2 0 0 1 2.8 0l2.2 2.2 1.1-1.1Z"/></svg>',
  },
  {
    id: 'settings',
    href: '/settings',
    label: '设置',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.08a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51h.08a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.08a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg>',
  },
];

const ACTIVE_ALIAS_MAP = {
  vital: 'lumen',
  dejavu: 'echo',
  cognitive: 'echo',
  diary: 'echo',
  team: 'committee',
  aurabot: 'events',
  waker: 'events',
  ask: 'events',
  workshop: 'plugins',
  themes: 'settings',
  setup: 'settings',
};

const BRAND_SVG = `
<svg class="as-brand-logo" viewBox="0 0 32 32" fill="none" aria-hidden="true">
  <defs>
    <linearGradient id="asBrandGrad" x1="4" y1="4" x2="28" y2="28" gradientUnits="userSpaceOnUse">
      <stop offset="0%" stop-color="var(--accent-ice, #76A9FA)"/>
      <stop offset="55%" stop-color="var(--accent-violet, #A78BFA)"/>
      <stop offset="100%" stop-color="var(--status-ok, #3DD9B3)"/>
    </linearGradient>
  </defs>
  <path d="M16 4.5C9.6 4.5 4.5 9.6 4.5 16c0 6.4 5.1 11.5 11.5 11.5 3.6 0 6.8-1.6 8.9-4.2-1.5.5-3.2.6-4.9.1-4.8-1.4-7.6-6.4-6.2-11.2.7-2.4 2.4-4.4 4.5-5.5-.8-.2-1.5-.2-2.3-.2Z" fill="url(#asBrandGrad)" opacity="0.24"/>
  <path d="M16.2 15.8c-2.6-4.7-6.8-7.4-9.8-6.1-2.5 1.1-2.2 5.4.6 7.8 2.2 1.8 5.6 1.7 9.2-1.7Z" fill="url(#asBrandGrad)" opacity="0.92"/>
  <path d="M16.2 15.8c2.6-4.7 6.8-7.4 9.8-6.1 2.5 1.1 2.2 5.4-.6 7.8-2.2 1.8-5.6 1.7-9.2-1.7Z" fill="url(#asBrandGrad)" opacity="0.72"/>
  <path d="M16.2 16.4c-3.1 2.2-5.4 5.5-4.3 7.7 1 1.9 4.3 1.4 5.7-1.4.8-1.6.5-4.1-1.4-6.3Z" fill="var(--accent-ice, #76A9FA)" opacity="0.82"/>
  <path d="M16.2 16.4c3.1 2.2 5.4 5.5 4.3 7.7-1 1.9-4.3 1.4-5.7-1.4-.8-1.6-.5-4.1 1.4-6.3Z" fill="var(--accent-violet, #A78BFA)" opacity="0.82"/>
  <circle cx="16.2" cy="15.8" r="2.1" fill="#EEF3FF"/>
</svg>`;

const ICON_PALETTE = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2a10 10 0 0 0 0 20 2.5 2.5 0 0 0 2.5-2.5c0-.66-.25-1.26-.66-1.72-.4-.46-.64-1.05-.64-1.7 0-1.38 1.12-2.5 2.5-2.5H18a4 4 0 0 0 4-4c0-4.42-4.48-7.58-10-7.58Z"/><circle cx="7.5" cy="10.5" r="1.1" fill="currentColor" stroke="none"/><circle cx="11.5" cy="7.5" r="1.1" fill="currentColor" stroke="none"/><circle cx="16" cy="9.5" r="1.1" fill="currentColor" stroke="none"/></svg>';
const ICON_GUIDE = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><polygon points="16.24 7.76 14.12 14.12 7.76 16.24 9.88 9.88 16.24 7.76"/></svg>';
const ICON_UPDATE = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12a9 9 0 1 1-2.64-6.36"/><polyline points="21 3 21 9 15 9"/></svg>';
const ICON_FEEDBACK = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 4h16a2 2 0 0 1 2 2v11a2 2 0 0 1-2 2H9l-5 3v-3H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2Z"/><line x1="12" y1="8" x2="12" y2="12"/><circle cx="12" cy="15" r="0.8" fill="currentColor"/></svg>';
const ICON_MOON = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8Z"/></svg>';
const ICON_SUN = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/></svg>';

let _toastStack = null;
let _cardGlowBound = false;
let _activeShell = null;

function ensureToastStack() {
  if (_toastStack && document.body.contains(_toastStack)) return _toastStack;
  _toastStack = document.createElement('div');
  _toastStack.className = 'as-toast-stack';
  _toastStack.setAttribute('aria-live', 'polite');
  document.body.appendChild(_toastStack);
  return _toastStack;
}

export function toast(msg, level = 'info', durationMs = 3400) {
  if (typeof document === 'undefined' || !document.body) return;
  const stack = ensureToastStack();
  const lv = (level === 'error' || level === 'err') ? 'bad' : (['ok', 'warn', 'bad', 'info'].includes(level) ? level : 'info');
  const item = document.createElement('div');
  item.className = `as-toast ${lv}`;
  item.innerHTML = `<span class="as-dot ${lv}"></span><span>${escapeHtml(msg)}</span>`;
  stack.appendChild(item);

  while (stack.children.length > 5) {
    stack.removeChild(stack.firstChild);
  }

  let closed = false;
  const close = () => {
    if (closed) return;
    closed = true;
    item.classList.add('leaving');
    setTimeout(() => item.remove(), 220);
  };
  item.addEventListener('click', close, { once: true });
  setTimeout(close, Math.max(1200, Number(durationMs) || 3400));
}

function applyTheme(themeIdOrPolarity) {
  const target = String(themeIdOrPolarity || 'dark');
  themeEngine.applyTheme(target, {}, { persist: true }).catch(() => {});
  const cur = themeEngine.getActive();
  return cur.colorScheme === 'light' ? 'paper' : 'dark';
}

const SURFACE_SHORT = {
  glass: '玻璃',
  'liquid-glass': '液璃',
  'double-rim': '双檐',
  chamfer: '切角',
  paper: '宣纸',
  bookmark: '书签',
  solid: '素面',
  'tactical-hud': '战术',
};

const WINDOW_MODE_STORAGE_KEY = 'agentsoul.ionWindowMode';
const VALID_WINDOW_MODES = ['home', 'together', 'focus'];
const WINDOW_MODE_META = {
  home: { id: 'home', label: '回家', en: 'Home', hint: '欢迎与通透陪伴态' },
  together: { id: 'together', label: '陪伴', en: 'Together', hint: '完整三栏协作态' },
  focus: { id: 'focus', label: '专注', en: 'Focus', hint: '纯色实底零干扰专注态 (Alt+F)' },
};

export function normalizeIonWindowMode(raw) {
  if (typeof raw !== 'string') return 'together';
  const v = raw.trim().toLowerCase();
  return VALID_WINDOW_MODES.includes(v) ? v : 'together';
}

export function getIonWindowMode() {
  if (typeof document !== 'undefined' && document.documentElement?.dataset?.windowMode) {
    return normalizeIonWindowMode(document.documentElement.dataset.windowMode);
  }
  try {
    return normalizeIonWindowMode(localStorage.getItem(WINDOW_MODE_STORAGE_KEY));
  } catch {
    return 'together';
  }
}

export function setIonWindowMode(mode, { persist = true } = {}) {
  const normalized = normalizeIonWindowMode(mode);
  if (typeof document !== 'undefined' && document.documentElement) {
    document.documentElement.dataset.windowMode = normalized;
  }
  if (persist) {
    try { localStorage.setItem(WINDOW_MODE_STORAGE_KEY, normalized); } catch {}
  }
  if (typeof window !== 'undefined' && typeof CustomEvent === 'function') {
    window.dispatchEvent(new CustomEvent('as-window-mode-change', { detail: { mode: normalized } }));
  }
  return normalized;
}

export function toggleIonFocusMode() {
  const cur = getIonWindowMode();
  return setIonWindowMode(cur === 'focus' ? 'together' : 'focus');
}

function resolveDynamicThemeCount() {
  try {
    const list = themeEngine.list();
    if (Array.isArray(list) && list.length > 0) return list.length;
  } catch {}
  return 16;
}

function bindCardSpotlight() {
  if (_cardGlowBound || typeof document === 'undefined') return;
  const reduced = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  if (reduced) return;
  _cardGlowBound = true;

  let raf = 0;
  let pendingEvt = null;

  function flush() {
    raf = 0;
    const e = pendingEvt;
    pendingEvt = null;
    if (!e || !e.target || typeof e.target.closest !== 'function') return;
    const card = e.target.closest('.as-card');
    if (!card) return;
    const rect = card.getBoundingClientRect();
    card.style.setProperty('--mx', `${(e.clientX - rect.left).toFixed(1)}px`);
    card.style.setProperty('--my', `${(e.clientY - rect.top).toFixed(1)}px`);
  }

  document.addEventListener(
    'pointermove',
    (e) => {
      const policy = document.documentElement.dataset;
      if (policy.windowMode === 'focus' || ['off','zen','reduced'].includes(policy.motion) ||
          policy.uiPreset !== 'ion-star-tide' || !e.target?.closest?.('.as-card')) return;
      pendingEvt = e;
      if (!raf) raf = requestAnimationFrame(flush);
    },
    { passive: true }
  );
}

function resolveVersion() {
  if (typeof window !== 'undefined' && window.__SOUL_VERSION) {
    return String(window.__SOUL_VERSION);
  }
  const meta = document.querySelector('meta[name="agentsoul-build"]');
  const val = meta ? String(meta.getAttribute('content') || '') : '';
  return val && val !== '0.0.0' ? val : '';
}

export function initShell({
  active = '',
  title = '',
  subtitle = '',
  fullscreen = false,
  extraRightHtml = '',
} = {}) {
  if (_activeShell && typeof _activeShell.destroy === 'function') {
    _activeShell.destroy();
  }

  themeEngine.init().catch(() => {});
  if (fullscreen) {
    document.body.classList.add('as-fullscreen');
  } else {
    document.body.classList.remove('as-fullscreen');
  }
  if (title && !document.title) {
    document.title = title;
  }
  bindCardSpotlight();

  for (const oldId of ['as-topbar', 'as-theme-popover', 'as-update-modal', 'as-feedback-modal']) {
    const el = document.getElementById(oldId);
    if (el) el.remove();
  }

  const normalizedActive = ACTIVE_ALIAS_MAP[active] || active;
  const ver = resolveVersion();
  const verHtml = ver ? `<span class="as-ver">v${escapeHtml(ver)}</span>` : '';

  const navHtml = NAV_ITEMS.map((item) => {
    const isAct = normalizedActive === item.id;
    return `<a data-workspace="${item.id}" class="as-nav-item${isAct ? ' active' : ''}" href="${item.href}"${
      isAct ? ' aria-current="page"' : ''
    }>${item.icon}<span>${item.label}</span></a>`;
  }).join('');

  const topbar = document.createElement('header');
  topbar.id = 'as-topbar';
  topbar.className = 'as-topbar';
  topbar.innerHTML = `
    <div class="as-topbar-left">
      <a class="as-brand" href="/chat" title="${escapeHtml(subtitle || 'AgentSoul 控制台')}">
        ${BRAND_SVG}
        <span class="as-brand-text">AgentSoul</span>
      </a>
      ${verHtml}
    </div>
    <button type="button" id="as-nav-toggle" class="as-chip" aria-expanded="false" aria-controls="as-workspaces">
      <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.6">
        <path d="M2 3h12M2 8h9M2 13h12"/>
      </svg>
      <span>${escapeHtml(NAV_ITEMS.find(item => item.id === normalizedActive)?.label || '工作台')}</span>
    </button>
    <nav id="as-workspaces" class="as-nav" aria-label="主工作台导航">${navHtml}</nav>
    <div class="as-topbar-right">
      ${extraRightHtml ? `<div class="as-topbar-extra" id="as-topbar-extra">${extraRightHtml}</div>` : ''}
      <a id="as-chip-hosts" class="as-chip as-chip-hide-md" href="/lumen" title="正在检测宿主连接…">
        <span class="as-dot"></span><span>宿主…</span>
      </a>
      <a id="as-chip-questions" class="as-chip warn as-chip-pulse" href="/events#ask" style="display:none" title="有待回答的人工提问">
        <span class="as-dot warn"></span><span id="as-chip-q-text">0 待答</span>
      </a>
      <button type="button" id="as-theater-btn" class="as-chip" title="对称悬空液璃剧场：居中平衡（max 1120px）↔ 铺满全宽" aria-label="切换剧场宽度">
        <svg class="theater-icon" aria-hidden="true" viewBox="0 0 20 20" width="15" height="15" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.5"><path d="M2 4v12M18 4v12M5 10h10M8 7l-3 3 3 3m4-6 3 3-3 3"/></svg>
        <span id="as-theater-pill-label" class="as-chip-label-hide-sm">铺满全宽</span>
      </button>
      <button type="button" id="as-theme-btn" class="as-chip as-theme-pill${active === 'themes' ? ' info' : ''}" title="${resolveDynamicThemeCount()} 主题快切与主题中心" aria-label="主题快切" aria-haspopup="dialog" aria-expanded="false">
        <span class="as-pill-ico">${ICON_PALETTE}</span>
        <span id="as-theme-pill-label" class="as-chip-label-hide-sm">主题</span>
      </button>
      <a id="as-guide-btn" class="as-icon-btn as-guide-pill${active === 'setup' ? ' info' : ''}" href="/setup" title="新手向导（选主题 · 配模型 · 建索引 · 能力速配）" aria-label="新手向导">
        ${ICON_GUIDE}
      </a>
      <button type="button" id="as-update-btn" class="as-chip as-update-pill" title="检测版本更新" aria-label="版本更新检测">
        <span class="as-pill-ico">${ICON_UPDATE}</span>
        <span id="as-update-pill-label" class="as-chip-label-hide-sm">更新</span>
      </button>
      <button type="button" id="as-feedback-btn" class="as-icon-btn" title="GitHub 反馈 / 提 Issue（自动脱敏）" aria-label="GitHub 反馈">
        ${ICON_FEEDBACK}
      </button>
    </div>
  `;

  document.body.insertBefore(topbar, document.body.firstChild);
  const layout = attachPresetUi({report: toast});
  const wallpaper = attachWallpaper({engine:themeEngine,layout,report:toast});
  // Keep the selected destination in view without scrolling the document.
  const nav = topbar.querySelector('.as-nav');
  const activeLink = nav?.querySelector('[aria-current="page"]');
  const navToggle = topbar.querySelector('#as-nav-toggle');
  const compactNav = window.matchMedia('(max-width: 760px)');
  const navIsOpen = () => navToggle.getAttribute('aria-expanded') === 'true';
  function closeNav() { navToggle.setAttribute('aria-expanded', 'false'); }
  function leaveNav(ev) {
    if (navIsOpen() && !navToggle.contains(ev.target) && !nav.contains(ev.target)) closeNav();
  }
  function onNavToggle() {
    if (navIsOpen()) return closeNav();
    setPopoverOpen(false);
    navToggle.setAttribute('aria-expanded', 'true');
    (activeLink || nav.querySelector('a'))?.focus({preventScroll:true});
  }
  navToggle.setAttribute('aria-label', '切换工作台，当前为' + navToggle.textContent.trim());
  navToggle.addEventListener('click', onNavToggle);
  nav.addEventListener('click', closeNav);
  compactNav.addEventListener('change', closeNav);
  document.addEventListener('focusin', leaveNav);
  if (activeLink) {
    const reveal = () => {
      if (!nav.isConnected || nav.scrollWidth <= nav.clientWidth) return;
      const view = nav.getBoundingClientRect();
      const link = activeLink.getBoundingClientRect();
      if (link.left < view.left || link.right > view.right) {
        nav.scrollLeft += link.left - view.left + (link.width - view.width) / 2;
      }
    };
    requestAnimationFrame(reveal);
    document.fonts?.ready.then(reveal);
  }

  // ── 0. 全站对称悬空液璃剧场（「居中平衡 ↔ 铺满全宽」持久化开关） ──────────
  const THEATER_STORAGE_KEY = 'agentsoul.theaterMode';
  const theaterBtn = document.getElementById('as-theater-btn');
  const theaterLbl = document.getElementById('as-theater-pill-label');
  function applyTheaterMode(mode) {
    const normalized = mode === 'centered' ? 'centered' : 'full';
    document.documentElement.dataset.theater = normalized;
    if (theaterLbl) {
      theaterLbl.textContent = normalized === 'centered' ? '居中平衡' : '铺满全宽';
    }
    if (theaterBtn) {
      theaterBtn.classList.toggle('info', normalized === 'centered');
      theaterBtn.title = normalized === 'centered'
        ? '当前：居中平衡对称悬空液璃剧场（max 1120px）· 点击切换铺满全宽'
        : '当前：铺满全宽工作区 · 点击切换居中平衡液璃剧场';
    }
    try { localStorage.setItem(THEATER_STORAGE_KEY, normalized); } catch {}
  }
  let initialTheater = 'full';
  try {
    const savedTheater = localStorage.getItem(THEATER_STORAGE_KEY);
    if (savedTheater === 'centered' || savedTheater === 'full') initialTheater = savedTheater;
  } catch {}
  applyTheaterMode(initialTheater);
  if (theaterBtn) {
    theaterBtn.addEventListener('click', () => {
      const cur = document.documentElement.dataset.theater === 'centered' ? 'centered' : 'full';
      applyTheaterMode(cur === 'centered' ? 'full' : 'centered');
    });
  }

  // ── 0b. ION 三态窗口模式（Home / Together / Focus + localStorage + Alt+F） ──
  setIonWindowMode(getIonWindowMode(), { persist: false });

  // ── 1. 动态主题分组快切 Popover ─────────────────────────────────────────────
  const popover = document.createElement('div');
  popover.id = 'as-theme-popover';
  popover.className = 'as-theme-popover as-theme-popover-wide';
  popover.setAttribute('role', 'dialog');
  popover.inert = true;
  popover.hidden = true;
  popover.setAttribute('aria-label', `${resolveDynamicThemeCount()} 主题快切`);
  document.body.appendChild(popover);

  let popoverOpen = false;
  let popoverGroup = 'all';
  const themeBtn = document.getElementById('as-theme-btn');

  function updateThemePillLabel() {
    const lbl = document.getElementById('as-theme-pill-label');
    const cur = themeEngine.getActive();
    if (!cur || !cur.theme) return;
    const shortName = (cur.theme.meta && (cur.theme.meta.shortLabel || cur.theme.meta.name)) || cur.activeThemeId;
    if (lbl) lbl.textContent = shortName;
    const count = resolveDynamicThemeCount();
    popover.setAttribute('aria-label', `${count} 主题快切`);
    if (themeBtn) {
      themeBtn.title = `${count} 主题快切（当前：${(cur.theme.meta && cur.theme.meta.name) || cur.activeThemeId}）`;
    }
  }

  function renderPopover() {
    const cur = themeEngine.getActive();
    const all = themeEngine.list();
    const flagship = all.filter((t) => classifyThemeGroup(t) === 'flagship');
    const p3rChars = all.filter((t) => classifyThemeGroup(t) === 'p3r-character');
    const community = all.filter((t) => classifyThemeGroup(t) === 'community');

    const filtered = popoverGroup === 'flagship'
      ? flagship
      : popoverGroup === 'p3r'
        ? p3rChars
        : popoverGroup === 'community'
          ? community
          : all;

    const isLight = cur.colorScheme === 'light';
    const isZen = cur.motionMode === 'zen';
    const isReduced = cur.motionMode === 'reduced';
    const badgeTxt = cur.previewing
      ? `试穿 · ${(cur.theme.meta && cur.theme.meta.name) || cur.activeThemeId}`
      : ((cur.theme.meta && cur.theme.meta.name) || cur.activeThemeId);

    const groupTabs = [
      { id: 'all', label: `全部 (${all.length})` },
      { id: 'flagship', label: `旗舰 (${flagship.length})` },
      { id: 'p3r', label: `P3R 角色 (${p3rChars.length})` },
      ...(community.length ? [{ id: 'community', label: `社区 (${community.length})` }] : []),
    ];

    const swatchesHtml = filtered.map((t) => {
      const isAct = t.id === cur.activeThemeId;
      const bgVoid = (t.palette && t.palette.surface && t.palette.surface.void) || '#070A12';
      const bgCanv = (t.palette && t.palette.surface && t.palette.surface.canvas) || '#0B101D';
      const acc1 = (t.palette && t.palette.accent && (t.palette.accent.primary || t.palette.accent.ice)) || '#76A9FA';
      const acc2 = (t.palette && t.palette.accent && (t.palette.accent.secondary || t.palette.accent.violet)) || '#A78BFA';
      const okC = (t.palette && t.palette.semantic && t.palette.semantic.ok) || '#3DD9B3';
      const txtC = (t.palette && t.palette.text && t.palette.text.primary) || '#EEF3FF';
      const surfLabel = SURFACE_SHORT[(t.surface && t.surface.style) || 'glass'] || '玻璃';
      const code = (t.meta && t.meta.codeNum) ? `№${t.meta.codeNum}` : '';
      const blocked = t.auditOk === false;
      return `
        <button type="button" class="as-tp-swatch${isAct ? ' active' : ''}" data-tp-theme="${escapeHtml(t.id)}"${blocked ? ' disabled style="opacity:0.48;cursor:not-allowed"' : ''} title="${escapeHtml(blocked ? '该主题未通过三红线审核门禁，已禁止应用' : ((t.meta && t.meta.subtitle) || t.id))}">
          <div class="as-tp-preview" style="background:radial-gradient(circle at 18% 20%, ${escapeHtml(acc1)}44, transparent 62%),radial-gradient(circle at 86% 24%, ${escapeHtml(acc2)}3d, transparent 58%),linear-gradient(135deg, ${escapeHtml(bgVoid)}, ${escapeHtml(bgCanv)});color:${escapeHtml(txtC)}">
            <span class="as-tp-dots">
              <i style="background:${escapeHtml(acc1)}"></i>
              <i style="background:${escapeHtml(acc2)}"></i>
              <i style="background:${escapeHtml(okC)}"></i>
            </span>
            <span class="as-tp-code">${escapeHtml(code)}</span>
          </div>
          <div class="as-tp-name">
            <span class="as-truncate">${escapeHtml((t.meta && t.meta.name) || t.id)}</span>
            <span class="as-tp-tag">${escapeHtml(surfLabel)}</span>
          </div>
        </button>
      `;
    }).join('');

    popover.innerHTML = `
      <div class="as-tp-head">
        <span class="as-tp-title">✦ 主题快切 (${all.length})</span>
        <span class="as-tp-current-badge" title="${escapeHtml(badgeTxt)}">${escapeHtml(badgeTxt)}</span>
      </div>
      ${presetPicker()}
      <div class="as-tp-tabs" role="tablist">
        ${groupTabs.map((g) => `<button type="button" class="as-tp-tab${popoverGroup === g.id ? ' active' : ''}" data-tp-group="${g.id}">${escapeHtml(g.label)}</button>`).join('')}
      </div>
      <div class="as-tp-grid as-tp-grid-scroll">${swatchesHtml || '<div class="as-empty" style="grid-column:1/-1;padding:16px">暂无主题</div>'}</div>
      <div class="as-tp-controls">
        <button type="button" class="as-tp-ctrl-btn" data-tp-action="polarity" title="一键切换深色 / 浅色极性">
          <span style="display:inline-flex;width:13px;height:13px">${isLight ? ICON_MOON : ICON_SUN}</span>
          <span>${isLight ? '切至暗夜' : '切至浅色'}</span>
        </button>
        <button type="button" class="as-tp-ctrl-btn${isZen ? ' on' : ''}" data-tp-action="zen" title="Zen 静谧模式：关闭呼吸脉冲与微动效">
          <span>${isZen ? '◎ Zen 静谧' : (isReduced ? '◌ 弱动效' : '✦ 静谧快关')}</span>
        </button>
      </div>
      <div class="as-tp-tabs" role="group" aria-label="ION 窗口模式">
        ${VALID_WINDOW_MODES.map((wm) => {
          const meta = WINDOW_MODE_META[wm];
          const isWm = getIonWindowMode() === wm;
          return `<button type="button" class="as-tp-tab${isWm ? ' active' : ''}" data-tp-wmode="${wm}" title="${escapeHtml(meta.hint)}">${escapeHtml(meta.label)} · ${escapeHtml(meta.en)}</button>`;
        }).join('')}
      </div>
      <div class="as-tp-foot">
        <a class="as-tp-link" href="/themes">打开 4-Tab 主题中心 →</a>
      </div>
    `;
    layout.sync();
  }

  function setPopoverOpen(next) {
    popoverOpen = Boolean(next);
    if (popoverOpen) renderPopover();
    popover.inert = !popoverOpen;
    popover.hidden = !popoverOpen;
    popover.classList.toggle('open', popoverOpen);
    if (themeBtn) {
      themeBtn.classList.toggle('as-theme-btn-active', popoverOpen);
      themeBtn.setAttribute('aria-expanded', popoverOpen ? 'true' : 'false');
    }
  }

  function onThemeBtnClick(ev) {
    ev.stopPropagation();
    setPopoverOpen(!popoverOpen);
  }

  function onPopoverClick(ev) {
    const tabBtn = ev.target.closest('button[data-tp-group]');
    if (tabBtn) {
      popoverGroup = tabBtn.dataset.tpGroup || 'all';
      renderPopover();
      return;
    }
    const swatch = ev.target.closest('button[data-tp-theme]');
    if (swatch) {
      if (swatch.disabled) return;
      const id = swatch.dataset.tpTheme;
      const found = themeEngine.findTheme(id);
      themeEngine.applyTheme(id, {}, { persist: true }).then(async (res) => {
        const name = (found && found.meta && found.meta.name) || id;
        if (res && res.conflict) {
          toast(res.remoteError || '主题版本冲突（409），正在同步最新状态…', 'warn', 2800);
          await themeEngine.refresh();
        } else if (!res || res.ok === false) {
          toast((res && res.remoteError) || '该主题未通过审核门禁，已拒绝切换', 'bad', 3000);
        } else {
          toast(
            res.persisted ? `已切换并同步至「${name}」` : `已在本地切换至「${name}」`,
            res.persisted ? 'ok' : 'warn',
            2200
          );
        }
        updateThemePillLabel();
        renderPopover();
      }).catch((err) => {
        toast('切换主题失败：' + ((err && err.message) || err), 'bad', 2800);
      });
      return;
    }
    const wmodeBtn = ev.target.closest('button[data-tp-wmode]');
    if (wmodeBtn) {
      const nextMode = setIonWindowMode(wmodeBtn.dataset.tpWmode);
      toast(`已切换窗口模式：${WINDOW_MODE_META[nextMode].label} (${WINDOW_MODE_META[nextMode].en})`, 'info', 1800);
      renderPopover();
      return;
    }
    const actionBtn = ev.target.closest('button[data-tp-action]');
    if (actionBtn) {
      const act = actionBtn.dataset.tpAction;
      if (act === 'polarity') {
        themeEngine.toggleColorScheme().then(() => {
          const cur = themeEngine.getActive();
          toast(`已切至${cur.colorScheme === 'light' ? '浅色' : '暗夜'}主题「${cur.theme.meta.name}」`, 'info', 2000);
          updateThemePillLabel();
          renderPopover();
        });
      } else if (act === 'zen') {
        const cur = themeEngine.getActive();
        const nextMode = cur.motionMode === 'zen' ? (cur.theme.motion.defaultMode || 'normal') : 'zen';
        themeEngine.setMotionMode(nextMode).then(() => {
          toast(nextMode === 'zen' ? '已开启 Zen 静谧模式' : '已恢复主题标准动效', 'info', 2000);
          renderPopover();
        });
      }
    }
  }

  // ── 2. 更新检测状态胶囊与弹窗（调用 /api/update/check?force=0|1） ──────────
  const updateState = {
    last: null,
    dl: null,
    checking: false,
  };
  const updateBtn = document.getElementById('as-update-btn');

  const updateModal = document.createElement('div');
  updateModal.id = 'as-update-modal';
  updateModal.className = 'as-modal-backdrop';
  updateModal.setAttribute('role', 'dialog');
  updateModal.setAttribute('aria-modal', 'true');
  updateModal.setAttribute('aria-label', '版本更新检测');
  updateModal.innerHTML = `
    <div class="as-modal" style="width:min(540px,100%)">
      <div class="as-modal-header">
        <strong style="font-size:15px">版本更新检测</strong>
        <button type="button" class="as-icon-btn" data-upd-close aria-label="关闭">✕</button>
      </div>
      <div class="as-modal-body" id="as-upd-body">
        <div class="as-empty">正在读取版本更新状态…</div>
      </div>
      <div class="as-modal-footer">
        <button type="button" class="as-btn as-btn-ghost" id="as-upd-recheck">立即复检</button>
        <button type="button" class="as-btn as-btn-primary" id="as-upd-download" style="display:none">下载更新包</button>
        <button type="button" class="as-btn as-btn-ghost" data-upd-close>关闭</button>
      </div>
    </div>
  `;
  document.body.appendChild(updateModal);

  function renderUpdateChip() {
    const lbl = document.getElementById('as-update-pill-label');
    if (!updateBtn || !lbl) return;
    const d = updateState.last;
    if (updateState.checking) {
      updateBtn.className = 'as-chip as-update-pill info';
      lbl.textContent = '检测中…';
      return;
    }
    if (!d || d.ok === false) {
      updateBtn.className = 'as-chip as-update-pill';
      lbl.textContent = ver ? `v${ver}` : '检测更新';
      updateBtn.title = (d && d.error) ? `更新检测暂不可用：${d.error}` : '点击检测版本更新';
      return;
    }
    if (d.hasUpdate) {
      updateBtn.className = 'as-chip as-update-pill warn as-chip-pulse';
      lbl.textContent = `新版 ${d.latestVersion || ''}`;
      updateBtn.title = `发现新版本 ${d.latestVersion || ''}（当前 ${d.currentVersion || ver || '—'}），点击查看`;
    } else {
      updateBtn.className = 'as-chip as-update-pill ok';
      lbl.textContent = d.currentVersion ? `v${String(d.currentVersion).replace(/^v/i, '')}` : '已最新';
      updateBtn.title = `已是最新版本（当前 ${d.currentVersion || ver || '—'}），点击复检`;
    }
  }

  function renderUpdateModalBody() {
    const body = document.getElementById('as-upd-body');
    const dlBtn = document.getElementById('as-upd-download');
    if (!body) return;
    const d = updateState.last;
    const dl = updateState.dl;
    if (updateState.checking && !d) {
      body.innerHTML = '<div class="as-empty">正在连接更新源检查最新版本…</div>';
      if (dlBtn) dlBtn.style.display = 'none';
      return;
    }
    if (!d || d.ok === false) {
      body.innerHTML = `<div class="as-empty error"><strong>更新检测失败</strong><div style="font-size:12px">${escapeHtml((d && d.error) || '无法连接本机更新服务')}</div></div>`;
      if (dlBtn) dlBtn.style.display = 'none';
      return;
    }
    const statusCls = d.hasUpdate ? 'warn' : 'ok';
    const statusTxt = d.hasUpdate ? `发现新版本 ${d.latestVersion || ''}` : '当前已是最新版本';
    const notes = d.releaseNotes ? String(d.releaseNotes).slice(0, 900) : '';
    let dlHtml = '';
    if (dl && dl.state && dl.state !== 'idle') {
      const pct = Number.isFinite(dl.percent) ? `${Math.round(dl.percent)}%` : '';
      dlHtml = `<div class="as-kv"><span class="as-kv-label">下载状态</span><span class="as-kv-value">${escapeHtml(dl.state)} ${escapeHtml(pct)} ${escapeHtml(dl.error || '')}</span></div>`;
    }
    body.innerHTML = `
      <div style="display:flex;align-items:center;justify-content:space-between;gap:8px;margin-bottom:12px;flex-wrap:wrap">
        <span class="as-pill ${statusCls}">${escapeHtml(statusTxt)}</span>
        <span style="font-size:11.5px;color:var(--text-muted)">来源：${escapeHtml(d.source || d.repo || 'GitHub Releases')}</span>
      </div>
      <div class="as-kv"><span class="as-kv-label">当前版本</span><span class="as-kv-value as-mono">${escapeHtml(d.currentVersion || ver || '—')}</span></div>
      <div class="as-kv"><span class="as-kv-label">最新版本</span><span class="as-kv-value as-mono">${escapeHtml(d.latestVersion || d.currentVersion || '—')}</span></div>
      <div class="as-kv"><span class="as-kv-label">检测渠道</span><span class="as-kv-value">${escapeHtml(d.channel || 'stable')}${d.cached ? ' · 缓存' : ''}</span></div>
      ${dlHtml}
      ${d.releaseUrl ? `<div style="margin-top:10px"><a class="as-btn as-btn-sm as-btn-ghost" href="${escapeHtml(d.releaseUrl)}" target="_blank" rel="noopener">在 GitHub 查看 Release 说明 ↗</a></div>` : ''}
      ${notes ? `<pre style="margin:10px 0 0;padding:10px 12px;border-radius:10px;background:var(--bg-input);border:1px solid var(--border-subtle);font-size:11.5px;white-space:pre-wrap;max-height:200px;overflow:auto;color:var(--text-secondary)">${escapeHtml(notes)}</pre>` : ''}
    `;
    if (dlBtn) {
      dlBtn.style.display = d.hasUpdate ? 'inline-flex' : 'none';
    }
  }

  async function checkUpdates(force = false) {
    updateState.checking = true;
    renderUpdateChip();
    if (updateModal.classList.contains('open')) renderUpdateModalBody();
    try {
      const [res, dl] = await Promise.all([
        apiGet(`/api/update/check?force=${force ? '1' : '0'}`, { timeoutMs: 12000 }),
        apiGet('/api/update/download-status', { timeoutMs: 4000 }).catch(() => null),
      ]);
      updateState.last = res;
      if (dl && dl.ok !== false) updateState.dl = dl;
      if (force) {
        if (res && res.ok !== false) {
          toast(res.hasUpdate ? `发现新版本 ${res.latestVersion || ''}` : '当前已是最新版本', res.hasUpdate ? 'warn' : 'ok');
        } else {
          toast((res && res.error) || '更新检测失败', 'bad');
        }
      }
    } catch (err) {
      updateState.last = { ok: false, error: err.message || String(err) };
    } finally {
      updateState.checking = false;
      renderUpdateChip();
      if (updateModal.classList.contains('open')) renderUpdateModalBody();
    }
  }

  function openUpdateModal() {
    setPopoverOpen(false);
    updateModal.classList.add('open');
    renderUpdateModalBody();
    if (!updateState.last) checkUpdates(false);
  }
  function closeUpdateModal() {
    updateModal.classList.remove('open');
  }

  if (updateBtn) updateBtn.addEventListener('click', openUpdateModal);
  updateModal.addEventListener('click', (e) => {
    if (e.target === updateModal || e.target.closest('[data-upd-close]')) closeUpdateModal();
  });
  const updRecheckBtn = document.getElementById('as-upd-recheck');
  if (updRecheckBtn) updRecheckBtn.addEventListener('click', () => checkUpdates(true));
  const updDownloadBtn = document.getElementById('as-upd-download');
  if (updDownloadBtn) {
    updDownloadBtn.addEventListener('click', async () => {
      updDownloadBtn.disabled = true;
      updDownloadBtn.textContent = '启动下载中…';
      try {
        const res = await apiPost('/api/update/download', {
          version: updateState.last && updateState.last.latestVersion,
          assetKind: 'auto',
        }, { timeoutMs: 15000 });
        if (res && res.ok !== false) {
          toast('已启动更新包后台下载与 SHA-256 校验', 'ok');
          const dl = await apiGet('/api/update/download-status', { timeoutMs: 4000 }).catch(() => null);
          if (dl) updateState.dl = dl;
          renderUpdateModalBody();
        } else {
          toast((res && res.error) || '启动下载失败', 'bad');
        }
      } finally {
        updDownloadBtn.disabled = false;
        updDownloadBtn.textContent = '下载更新包';
      }
    });
  }

  // ── 3. GitHub 统一脱敏反馈弹窗（GET /api/github/status + POST /api/github/issue） ──
  const fbBtn = document.getElementById('as-feedback-btn');
  const fbModal = document.createElement('div');
  fbModal.id = 'as-feedback-modal';
  fbModal.className = 'as-modal-backdrop';
  fbModal.setAttribute('role', 'dialog');
  fbModal.setAttribute('aria-modal', 'true');
  fbModal.setAttribute('aria-label', 'GitHub 反馈与提 Issue');
  fbModal.innerHTML = `
    <div class="as-modal" style="width:min(620px,100%)">
      <div class="as-modal-header">
        <div style="display:flex;align-items:center;gap:8px">
          <strong style="font-size:15px">GitHub 反馈 / 提 Issue</strong>
          <span class="as-pill info" id="as-fb-gh-pill">探测 gh CLI…</span>
        </div>
        <button type="button" class="as-icon-btn" data-fb-close aria-label="关闭">✕</button>
      </div>
      <div class="as-modal-body" style="display:flex;flex-direction:column;gap:12px">
        <div id="as-fb-gh-note" style="font-size:12px;color:var(--text-secondary);line-height:1.55">
          所有提交内容与系统诊断包均经过服务端双重 privacy-guard 脱敏（自动抹除路径用户名、Token 与凭据）。
        </div>
        <div style="display:grid;grid-template-columns:150px minmax(0,1fr);gap:10px">
          <div class="as-field">
            <label class="as-label" for="as-fb-cat">反馈类别</label>
            <select id="as-fb-cat" class="as-select">
              <option value="bug">缺陷反馈 (Bug)</option>
              <option value="feature">功能建议 (Feature)</option>
              <option value="theme">主题与视觉 (Theme)</option>
              <option value="question">使用咨询 (Question)</option>
            </select>
          </div>
          <div class="as-field">
            <label class="as-label" for="as-fb-title">标题（1–160 字）</label>
            <input id="as-fb-title" class="as-input" type="text" maxlength="160" placeholder="一句话概括遇到的问题或建议">
          </div>
        </div>
        <div class="as-field">
          <label class="as-label" for="as-fb-body">详细描述（支持 Markdown，禁止粘贴真实 API Key / Cookie）</label>
          <textarea id="as-fb-body" class="as-textarea" rows="5" placeholder="复现步骤、预期行为、实际现象…"></textarea>
        </div>
        <div style="display:flex;align-items:center;justify-content:space-between;gap:10px;flex-wrap:wrap">
          <label style="display:inline-flex;align-items:center;gap:7px;font-size:12.5px;color:var(--text-secondary);cursor:pointer">
            <input type="checkbox" id="as-fb-diag" checked>
            附带已脱敏系统诊断摘要
          </label>
          <button type="button" class="as-btn as-btn-sm as-btn-ghost" id="as-fb-preview-diag">预览脱敏诊断包</button>
        </div>
        <pre id="as-fb-diag-box" style="display:none;margin:0;padding:10px 12px;border-radius:10px;background:var(--bg-input);border:1px solid var(--border-subtle);font-size:11.5px;white-space:pre-wrap;max-height:160px;overflow:auto;color:var(--text-secondary)"></pre>
        <div id="as-fb-result" style="display:none;padding:10px 12px;border-radius:10px;font-size:12.5px;line-height:1.55"></div>
      </div>
      <div class="as-modal-footer">
        <button type="button" class="as-btn as-btn-ghost" data-fb-close>关闭</button>
        <button type="button" class="as-btn as-btn-primary" id="as-fb-submit">脱敏校验并提交</button>
      </div>
    </div>
  `;
  document.body.appendChild(fbModal);

  async function refreshGhStatusInModal() {
    const pill = document.getElementById('as-fb-gh-pill');
    const note = document.getElementById('as-fb-gh-note');
    if (!pill || !note) return;
    pill.className = 'as-pill info';
    pill.textContent = '探测中…';
    const st = await apiGet('/api/github/status', { timeoutMs: 8000 });
    if (!st || st.ok === false) {
      pill.className = 'as-pill warn';
      pill.textContent = 'Web 预填模式';
      note.textContent = '未能探测本机 gh CLI，提交时将自动脱敏并生成 GitHub Web 预填链接。';
      return;
    }
    if (st.installed && st.authenticated) {
      pill.className = 'as-pill ok';
      pill.textContent = `gh 已登录 · ${st.account || 'OK'}`;
      note.textContent = `目标仓库 ${st.repo || ''} · 将通过本机 gh CLI 直提 Issue（提交前自动执行双重隐私脱敏）。`;
    } else if (st.installed) {
      pill.className = 'as-pill warn';
      pill.textContent = 'gh 未登录 · 降级 Web 预填';
      note.textContent = '已检测到 GitHub CLI，但尚未 OAuth 登录；提交时将自动脱敏并生成浏览器预填链接（也可在设置页一键登录）。';
    } else {
      pill.className = 'as-pill info';
      pill.textContent = '未装 gh · 降级 Web 预填';
      note.textContent = '未安装 GitHub CLI，提交时将严格脱敏并生成一键打开的 GitHub Issue 预填链接。';
    }
  }

  function openFeedbackModal() {
    setPopoverOpen(false);
    fbModal.classList.add('open');
    const resBox = document.getElementById('as-fb-result');
    if (resBox) resBox.style.display = 'none';
    refreshGhStatusInModal();
  }
  function closeFeedbackModal() {
    fbModal.classList.remove('open');
  }

  if (fbBtn) fbBtn.addEventListener('click', openFeedbackModal);
  fbModal.addEventListener('click', (e) => {
    if (e.target === fbModal || e.target.closest('[data-fb-close]')) closeFeedbackModal();
  });

  const fbPreviewBtn = document.getElementById('as-fb-preview-diag');
  if (fbPreviewBtn) {
    fbPreviewBtn.addEventListener('click', async () => {
      const box = document.getElementById('as-fb-diag-box');
      if (!box) return;
      fbPreviewBtn.disabled = true;
      try {
        const res = await apiPost('/api/github/diagnostics', {}, { timeoutMs: 8000 });
        box.style.display = 'block';
        if (res && res.ok !== false && res.markdown) {
          box.textContent = res.markdown;
        } else {
          box.textContent = (res && res.error) || '获取诊断包失败';
        }
      } finally {
        fbPreviewBtn.disabled = false;
      }
    });
  }

  const fbSubmitBtn = document.getElementById('as-fb-submit');
  if (fbSubmitBtn) {
    fbSubmitBtn.addEventListener('click', async () => {
      const titleEl = document.getElementById('as-fb-title');
      const bodyEl = document.getElementById('as-fb-body');
      const catEl = document.getElementById('as-fb-cat');
      const diagEl = document.getElementById('as-fb-diag');
      const resBox = document.getElementById('as-fb-result');
      const issueTitle = String((titleEl && titleEl.value) || '').trim();
      const issueBody = String((bodyEl && bodyEl.value) || '').trim();
      if (!issueTitle) {
        toast('请填写反馈标题', 'warn');
        if (titleEl) titleEl.focus();
        return;
      }
      fbSubmitBtn.disabled = true;
      fbSubmitBtn.textContent = '脱敏提交中…';
      try {
        const res = await apiPost('/api/github/issue', {
          category: (catEl && catEl.value) || 'bug',
          title: issueTitle,
          body: issueBody,
          includeDiagnostics: Boolean(diagEl && diagEl.checked),
        }, { timeoutMs: 25000 });

        if (!res || res.ok === false) {
          const errMsg = (res && res.error) || '提交失败';
          if (resBox) {
            resBox.style.display = 'block';
            resBox.style.background = 'var(--status-bad-bg)';
            resBox.style.border = '1px solid var(--status-bad-border)';
            resBox.style.color = 'var(--status-bad)';
            resBox.textContent = `提交未通过：${errMsg}`;
          }
          toast(errMsg, 'bad');
          return;
        }

        if (resBox) {
          resBox.style.display = 'block';
          resBox.style.background = 'var(--status-ok-bg)';
          resBox.style.border = '1px solid var(--status-ok-border)';
          resBox.style.color = 'var(--text-primary)';
          const blockedTip = res.blockedSecretsCount > 0
            ? `（已自动脱敏拦截 ${res.blockedSecretsCount} 处敏感信息）`
            : '（隐私门禁复检零泄露）';
          if (res.mode === 'gh-cli' && res.issueUrl) {
            resBox.innerHTML = `
              <div><strong>✓ Issue 已直提成功</strong> ${escapeHtml(blockedTip)}</div>
              <div style="margin-top:6px"><a class="as-btn as-btn-sm as-btn-primary" href="${escapeHtml(res.issueUrl)}" target="_blank" rel="noopener">查看已创建的 Issue ↗</a></div>
            `;
            toast('GitHub Issue 已成功创建', 'ok');
          } else {
            resBox.innerHTML = `
              <div><strong>✓ 已生成脱敏 Web 预填链接</strong> ${escapeHtml(blockedTip)}</div>
              <div style="font-size:11.5px;color:var(--text-secondary);margin-top:4px">${escapeHtml(res.hint || '')}</div>
              <div style="display:flex;gap:8px;flex-wrap:wrap;margin-top:8px">
                ${res.prefillUrl ? `<a class="as-btn as-btn-sm as-btn-primary" href="${escapeHtml(res.prefillUrl)}" target="_blank" rel="noopener">在浏览器打开预填 Issue ↗</a>` : ''}
                ${res.markdown ? '<button type="button" class="as-btn as-btn-sm as-btn-ghost" id="as-fb-copy-md">复制脱敏正文</button>' : ''}
              </div>
            `;
            const copyBtn = document.getElementById('as-fb-copy-md');
            if (copyBtn && res.markdown) {
              copyBtn.addEventListener('click', async () => {
                await copyText(res.markdown);
                toast('已复制脱敏后的 Markdown 正文', 'ok');
              });
            }
            toast('已生成脱敏 GitHub 反馈预填链接', 'ok');
          }
        }
      } finally {
        fbSubmitBtn.disabled = false;
        fbSubmitBtn.textContent = '脱敏校验并提交';
      }
    });
  }

  // ── 4. 全局事件与生命状态轮询 ───────────────────────────────────────────────
  function onDocPointerDown(ev) {
    leaveNav(ev);
    if (!popoverOpen) return;
    if (popover.contains(ev.target) || (themeBtn && themeBtn.contains(ev.target))) return;
    setPopoverOpen(false);
  }

  function onDocKeyDown(ev) {
    if (ev.altKey && !ev.ctrlKey && !ev.metaKey && !ev.shiftKey && !ev.isComposing && String(ev.key || '').toLowerCase() === 'f') {
      ev.preventDefault();
      const nextMode = toggleIonFocusMode();
      toast(nextMode === 'focus' ? '已进入专注 Focus 模式（Alt+F 切回）' : '已切回陪伴 Together 模式', 'info', 1800);
      if (popoverOpen) renderPopover();
      return;
    }
    if (ev.key === 'Escape') {
      if (fbModal.classList.contains('open')) closeFeedbackModal();
      else if (updateModal.classList.contains('open')) closeUpdateModal();
      else if (popoverOpen) { setPopoverOpen(false); themeBtn?.focus(); }
      else if (navIsOpen()) { closeNav(); navToggle.focus({preventScroll:true}); }
    }
  }

  function onWindowModeChanged() {
    if (popoverOpen) renderPopover();
  }

  function onThemeChanged() {
    updateThemePillLabel();
    if (popoverOpen) renderPopover();
  }

  if (themeBtn) themeBtn.addEventListener('click', onThemeBtnClick);
  popover.addEventListener('click', onPopoverClick);
  document.addEventListener('pointerdown', onDocPointerDown);
  document.addEventListener('keydown', onDocKeyDown);
  window.addEventListener('as-theme-change', onThemeChanged);
  window.addEventListener('as-window-mode-change', onWindowModeChanged);
  themeEngine.init().then(() => onThemeChanged()).catch(() => {});

  function renderTelemetry(health, vitals) {
    const hostChip = document.getElementById('as-chip-hosts');
    if (hostChip) {
      if (!health || health.ok === false) {
        hostChip.className = 'as-chip as-chip-hide-md bad';
        hostChip.innerHTML = '<span class="as-dot bad"></span><span>离线</span>';
        hostChip.title = `核心接口不可达：${(health && health.error) || '未知错误'}`;
      } else {
        const ctrl = health.control || {};
        const hosts = Array.isArray(ctrl.hosts) ? ctrl.hosts : [];
        const count = Number.isFinite(ctrl.hostCount) ? ctrl.hostCount : hosts.length;
        let maxFailRate = 0;
        const tipLines = [];
        for (const h of hosts) {
          const calls = Number(h.calls) || 0;
          const fails = Number(h.failures) || 0;
          const rate = calls > 0 ? fails / calls : 0;
          if (rate > maxFailRate) maxFailRate = rate;
          const sid = h.lastSessionId ? ` · sid:${String(h.lastSessionId).slice(0, 14)}` : '';
          const rateTxt = calls > 0 ? ` · 故障率 ${(rate * 100).toFixed(0)}% (${fails}/${calls})` : '';
          tipLines.push(`${h.host || h.id || 'host'}${sid}${rateTxt}`);
        }
        if (count === 0) {
          hostChip.className = 'as-chip as-chip-hide-md';
          hostChip.innerHTML = '<span class="as-dot"></span><span>0 宿主</span>';
          hostChip.title = '当前无宿主连入 /control 控制通道';
        } else if (maxFailRate > 0.2) {
          const cls = maxFailRate > 0.5 ? 'bad' : 'warn';
          hostChip.className = `as-chip as-chip-hide-md ${cls}`;
          hostChip.innerHTML = `<span class="as-dot ${cls}"></span><span>${count} 宿主 · 异常</span>`;
          hostChip.title = `宿主调用故障率偏高：\n${tipLines.join('\n')}`;
        } else {
          hostChip.className = 'as-chip as-chip-hide-md ok';
          hostChip.innerHTML = `<span class="as-dot ok pulse"></span><span>${count} 宿主</span>`;
          const lastSid = ctrl.lastState && ctrl.lastState.sessionId
            ? `\n最近会话：${ctrl.lastState.sessionId}`
            : '';
          hostChip.title = `已连控制通道宿主 (${count})：\n${tipLines.join('\n')}${lastSid}`;
        }
      }
    }

    const qChip = document.getElementById('as-chip-questions');
    const qText = document.getElementById('as-chip-q-text');
    if (qChip && qText && vitals && vitals.ok !== false) {
      const openQ = Number(vitals.openQuestions) || 0;
      if (openQ > 0) {
        qText.textContent = `${openQ} 待答`;
        qChip.style.display = 'inline-flex';
      } else {
        qChip.style.display = 'none';
      }
    }
  }

  async function refreshStatus() {
    const [health, vitals] = await Promise.all([
      apiGet('/api/health', { timeoutMs: 4000 }),
      apiGet('/api/vitals', { timeoutMs: 4000 }),
    ]);
    renderTelemetry(health, vitals);
    return { health, vitals };
  }

  const poller = createPoller(refreshStatus, 12000, { immediate: true, pauseOnHidden: true });
  poller.start();

  // 静默缓存态更新检测（不阻塞首屏）
  setTimeout(() => { checkUpdates(false); }, 1200);

  function setStageBadge(htmlOrText, opts = {}) {
    let slot = document.getElementById('as-topbar-extra');
    if (!slot) {
      const right = topbar.querySelector('.as-topbar-right');
      if (!right) return;
      slot = document.createElement('div');
      slot.id = 'as-topbar-extra';
      slot.className = 'as-topbar-extra';
      right.insertBefore(slot, right.firstChild);
    }
    if (opts.rawHtml) {
      slot.innerHTML = String(htmlOrText || '');
    } else {
      slot.textContent = String(htmlOrText || '');
    }
  }

  function destroy() {
    poller.stop();
    wallpaper.destroy();
    layout.destroy();
    navToggle.removeEventListener('click', onNavToggle);
    nav.removeEventListener('click', closeNav);
    compactNav.removeEventListener('change', closeNav);
    document.removeEventListener('focusin', leaveNav);
    if (themeBtn) themeBtn.removeEventListener('click', onThemeBtnClick);
    if (updateBtn) updateBtn.removeEventListener('click', openUpdateModal);
    if (fbBtn) fbBtn.removeEventListener('click', openFeedbackModal);
    popover.removeEventListener('click', onPopoverClick);
    document.removeEventListener('pointerdown', onDocPointerDown);
    document.removeEventListener('keydown', onDocKeyDown);
    window.removeEventListener('as-theme-change', onThemeChanged);
    window.removeEventListener('as-window-mode-change', onWindowModeChanged);
    popover.remove();
    updateModal.remove();
    fbModal.remove();
  }

  const shellApi = {
    toast,
    setStageBadge,
    refreshStatus,
    openFeedbackModal,
    openUpdateModal,
    setTheme: applyTheme,
    getTheme: () => (document.documentElement.getAttribute('data-color-scheme') === 'light' || document.documentElement.getAttribute('data-theme') === 'paper' ? 'paper' : 'dark'),
    getPreset: layout.get,
    setPreset: layout.set,
    setWallpaper: wallpaper.select,
    showAppearanceLayer: wallpaper.switchLayer,
    getIonWindowMode,
    setIonWindowMode,
    toggleIonFocusMode,
    themeEngine,
    destroy,
  };
  _activeShell = shellApi;
  return shellApi;
}
