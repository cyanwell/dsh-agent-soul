/**
 * AgentSoul v4 Global Unified AppShell (48px Floating Obsidian Glass Topbar)
 * Shared across all workspaces: galaxy, chat, vital, echo, events, settings, etc.
 */

import { apiGet, createPoller, escapeHtml } from './api.js';
import { themeEngine } from './theme-engine.js';

export { themeEngine };

const NAV_ITEMS = [
  {
    id: 'galaxy',
    href: '/',
    label: '星系',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 7.5A9 6 28 1 0 4.6 16.5"/><path d="M4.6 7.5A9 6 -28 1 1 19.4 16.5"/></svg>',
  },
  {
    id: 'chat',
    href: '/chat',
    label: '对话',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15a4 4 0 0 1-4 4H8l-5 3V7a4 4 0 0 1 4-4h10a4 4 0 0 1 4 4z"/></svg>',
  },
  {
    id: 'vital',
    href: '/vital',
    label: '体征',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><polyline points="22 12 18 12 15 21 9 3 6 12 2 12"/></svg>',
  },
  {
    id: 'echo',
    href: '/echo',
    label: 'ECHO',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="7"/><line x1="21" y1="21" x2="16.65" y2="16.65"/><path d="M11 8v6M8 11h6"/></svg>',
  },
  {
    id: 'dejavu',
    href: '/dejavu',
    label: '既视感',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M2 12s3.5-6 10-6 10 6 10 6-3.5 6-10 6-10-6-10-6Z"/><circle cx="12" cy="12" r="2.8"/></svg>',
  },
  {
    id: 'events',
    href: '/events',
    label: '事件',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9"/><path d="M13.73 21a2 2 0 0 1-3.46 0"/></svg>',
  },
  {
    id: 'committee',
    href: '/committee',
    label: '委员会',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 21v-2a4 4 0 0 1 4-4h4a4 4 0 0 1 4 4v2"/><circle cx="9" cy="7" r="3.2"/><path d="M17 21v-2a4 4 0 0 0-3-3.87"/><path d="M14.5 4.2a3.2 3.2 0 0 1 0 6.1"/></svg>',
  },
  {
    id: 'plugins',
    href: '/plugins',
    label: '插件·双核',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2l3 3-3 3-3-3 3-3z"/><path d="M2 12l3-3 3 3-3 3-3-3z"/><path d="M22 12l-3-3-3 3 3 3 3-3z"/><path d="M12 22l-3-3 3-3 3 3-3 3z"/><circle cx="12" cy="12" r="2.2"/></svg>',
  },
  {
    id: 'themes',
    href: '/themes',
    label: '主题',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2a10 10 0 0 0 0 20 2.5 2.5 0 0 0 2.5-2.5c0-.66-.25-1.26-.66-1.72-.4-.46-.64-1.05-.64-1.7 0-1.38 1.12-2.5 2.5-2.5H18a4 4 0 0 0 4-4c0-4.42-4.48-7.58-10-7.58Z"/><circle cx="7.5" cy="10.5" r="1.1"/><circle cx="11.5" cy="7.5" r="1.1"/><circle cx="16" cy="9.5" r="1.1"/></svg>',
  },
  {
    id: 'settings',
    href: '/settings',
    label: '设置',
    icon: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.08a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51h.08a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.08a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg>',
  },
];

const BRAND_SVG = `
<svg class="as-brand-logo" viewBox="0 0 32 32" fill="none" aria-hidden="true">
  <defs>
    <linearGradient id="asBrandGrad" x1="4" y1="4" x2="28" y2="28" gradientUnits="userSpaceOnUse">
      <stop offset="0%" stop-color="#76A9FA"/>
      <stop offset="55%" stop-color="#A78BFA"/>
      <stop offset="100%" stop-color="#3DD9B3"/>
    </linearGradient>
  </defs>
  <path d="M16 4.5C9.6 4.5 4.5 9.6 4.5 16c0 6.4 5.1 11.5 11.5 11.5 3.6 0 6.8-1.6 8.9-4.2-1.5.5-3.2.6-4.9.1-4.8-1.4-7.6-6.4-6.2-11.2.7-2.4 2.4-4.4 4.5-5.5-.8-.2-1.5-.2-2.3-.2Z" fill="url(#asBrandGrad)" opacity="0.24"/>
  <path d="M16.2 15.8c-2.6-4.7-6.8-7.4-9.8-6.1-2.5 1.1-2.2 5.4.6 7.8 2.2 1.8 5.6 1.7 9.2-1.7Z" fill="url(#asBrandGrad)" opacity="0.92"/>
  <path d="M16.2 15.8c2.6-4.7 6.8-7.4 9.8-6.1 2.5 1.1 2.2 5.4-.6 7.8-2.2 1.8-5.6 1.7-9.2-1.7Z" fill="url(#asBrandGrad)" opacity="0.72"/>
  <path d="M16.2 16.4c-3.1 2.2-5.4 5.5-4.3 7.7 1 1.9 4.3 1.4 5.7-1.4.8-1.6.5-4.1-1.4-6.3Z" fill="#76A9FA" opacity="0.82"/>
  <path d="M16.2 16.4c3.1 2.2 5.4 5.5 4.3 7.7-1 1.9-4.3 1.4-5.7-1.4-.8-1.6-.5-4.1 1.4-6.3Z" fill="#A78BFA" opacity="0.82"/>
  <circle cx="16.2" cy="15.8" r="2.1" fill="#EEF3FF"/>
</svg>`;

const ICON_PHONE = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="6" y="2" width="12" height="20" rx="2.5"/><line x1="12" y1="18" x2="12.01" y2="18"/></svg>';
const ICON_PALETTE = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2a10 10 0 0 0 0 20 2.5 2.5 0 0 0 2.5-2.5c0-.66-.25-1.26-.66-1.72-.4-.46-.64-1.05-.64-1.7 0-1.38 1.12-2.5 2.5-2.5H18a4 4 0 0 0 4-4c0-4.42-4.48-7.58-10-7.58Z"/><circle cx="7.5" cy="10.5" r="1.1" fill="currentColor" stroke="none"/><circle cx="11.5" cy="7.5" r="1.1" fill="currentColor" stroke="none"/><circle cx="16" cy="9.5" r="1.1" fill="currentColor" stroke="none"/></svg>';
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
  const lv = level === 'error' ? 'bad' : (['ok', 'warn', 'bad', 'info'].includes(level) ? level : 'info');
  const item = document.createElement('div');
  item.className = `as-toast ${lv}`;
  item.innerHTML = `<span class="as-dot ${lv}"></span><span>${escapeHtml(msg)}</span>`;
  stack.appendChild(item);

  // Cap stack height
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

function pickPopoverThemes() {
  const all = themeEngine.list();
  if (!all.length) return [];
  const active = themeEngine.getActive();
  const recent = themeEngine.getRecentThemeIds();
  const picked = [];
  const addById = (id) => {
    if (!id || picked.length >= 4) return;
    const found = all.find((t) => t.id === id);
    if (found && !picked.some((p) => p.id === found.id)) picked.push(found);
  };
  // Always surface active theme + 星语猫娘 (gemini-starcat) + recent + at least one light theme
  addById(active.activeThemeId);
  addById('gemini-starcat');
  for (const rid of recent) addById(rid);
  const lightTheme = all.find((t) => t.meta && t.meta.colorScheme === 'light');
  if (lightTheme) addById(lightTheme.id);
  for (const t of all) {
    if (picked.length >= 4) break;
    addById(t.id);
  }
  return picked.slice(0, 4);
}

const SURFACE_SHORT = {
  glass: '玻璃',
  'double-rim': '双檐',
  chamfer: '切角',
  paper: '宣纸',
  bookmark: '书签',
};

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
  return meta ? String(meta.getAttribute('content') || '') : '';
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

  const existing = document.getElementById('as-topbar');
  if (existing) existing.remove();
  const existingPop = document.getElementById('as-theme-popover');
  if (existingPop) existingPop.remove();

  const ver = resolveVersion();
  const verHtml = ver ? `<span class="as-ver">v${escapeHtml(ver)}</span>` : '';

  const navHtml = NAV_ITEMS.map((item) => {
    const isAct = active === item.id;
    return `<a class="as-nav-item${isAct ? ' active' : ''}" href="${item.href}"${
      isAct ? ' aria-current="page"' : ''
    }>${item.icon}<span>${item.label}</span></a>`;
  }).join('');

  const topbar = document.createElement('header');
  topbar.id = 'as-topbar';
  topbar.className = 'as-topbar';
  topbar.innerHTML = `
    <div class="as-topbar-left">
      <a class="as-brand" href="/" title="${escapeHtml(subtitle || 'AgentSoul v4 控制台')}">
        ${BRAND_SVG}
        <span class="as-brand-text">AgentSoul</span>
      </a>
      ${verHtml}
    </div>
    <nav class="as-nav" aria-label="主工作台导航">${navHtml}</nav>
    <div class="as-topbar-right">
      ${extraRightHtml ? `<div class="as-topbar-extra" id="as-topbar-extra">${extraRightHtml}</div>` : ''}
      <a id="as-chip-hosts" class="as-chip" href="/vital" title="正在检测宿主连接…">
        <span class="as-dot"></span><span>宿主…</span>
      </a>
      <a id="as-chip-kernel" class="as-chip as-chip-hide-sm" href="/vital" title="内核引擎状态">
        <span>内核…</span>
      </a>
      <a id="as-chip-llm" class="as-chip as-chip-hide-md" href="/settings" title="模型接口状态">
        <span>LLM…</span>
      </a>
      <a id="as-chip-questions" class="as-chip warn as-chip-pulse" href="/events#ask" style="display:none" title="有待回答的人工提问">
        <span class="as-dot warn"></span><span id="as-chip-q-text">0 待答</span>
      </a>
      <a class="as-icon-btn" href="/pairing" title="手机配对与移动接入" aria-label="手机配对">
        ${ICON_PHONE}
      </a>
      <button type="button" id="as-theme-btn" class="as-icon-btn" title="快捷换装与主题切换" aria-label="快捷换装" aria-haspopup="dialog" aria-expanded="false">
        ${ICON_PALETTE}
      </button>
    </div>
  `;

  document.body.insertBefore(topbar, document.body.firstChild);

  // ── 快捷换装 Popover ────────────────────────────────────────────────────────
  const popover = document.createElement('div');
  popover.id = 'as-theme-popover';
  popover.className = 'as-theme-popover';
  popover.setAttribute('role', 'dialog');
  popover.setAttribute('aria-label', '快捷换装');
  document.body.appendChild(popover);

  let popoverOpen = false;
  const themeBtn = document.getElementById('as-theme-btn');

  function renderPopover() {
    const cur = themeEngine.getActive();
    const picks = pickPopoverThemes();
    const isLight = cur.colorScheme === 'light';
    const isZen = cur.motionMode === 'zen';
    const isReduced = cur.motionMode === 'reduced';
    const badgeTxt = cur.previewing
      ? `试穿 · ${cur.theme.meta.name}`
      : cur.theme.meta.name;

    const swatchesHtml = picks.map((t) => {
      const isAct = t.id === cur.activeThemeId;
      const bgVoid = (t.palette && t.palette.surface && t.palette.surface.void) || '#070A12';
      const bgCanv = (t.palette && t.palette.surface && t.palette.surface.canvas) || '#0B101D';
      const acc1 = (t.palette && t.palette.accent && (t.palette.accent.primary || t.palette.accent.ice)) || '#76A9FA';
      const acc2 = (t.palette && t.palette.accent && (t.palette.accent.secondary || t.palette.accent.violet)) || '#A78BFA';
      const okC = (t.palette && t.palette.semantic && t.palette.semantic.ok) || '#3DD9B3';
      const txtC = (t.palette && t.palette.text && t.palette.text.primary) || '#EEF3FF';
      const surfLabel = SURFACE_SHORT[(t.surface && t.surface.style) || 'glass'] || '玻璃';
      const code = (t.meta && t.meta.codeNum) ? `№${t.meta.codeNum}` : '';
      return `
        <button type="button" class="as-tp-swatch${isAct ? ' active' : ''}" data-tp-theme="${escapeHtml(t.id)}">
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
        <span class="as-tp-title">✦ 快捷换装</span>
        <span class="as-tp-current-badge" title="${escapeHtml(badgeTxt)}">${escapeHtml(badgeTxt)}</span>
      </div>
      <div class="as-tp-grid">${swatchesHtml}</div>
      <div class="as-tp-controls">
        <button type="button" class="as-tp-ctrl-btn" data-tp-action="polarity" title="一键切换深色 / 浅色极性">
          <span style="display:inline-flex;width:13px;height:13px">${isLight ? ICON_MOON : ICON_SUN}</span>
          <span>${isLight ? '切至暗夜' : '切至浅色'}</span>
        </button>
        <button type="button" class="as-tp-ctrl-btn${isZen ? ' on' : ''}" data-tp-action="zen" title="Zen 静谧模式：关闭呼吸脉冲与微动效">
          <span>${isZen ? '◎ Zen 静谧' : (isReduced ? '◌ 弱动效' : '✦ 静谧快关')}</span>
        </button>
      </div>
      <div class="as-tp-foot">
        <a class="as-tp-link" href="/themes">打开主题中心 →</a>
      </div>
    `;
  }

  function setPopoverOpen(next) {
    popoverOpen = Boolean(next);
    if (popoverOpen) renderPopover();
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
    const swatch = ev.target.closest('button[data-tp-theme]');
    if (swatch) {
      const id = swatch.dataset.tpTheme;
      const found = themeEngine.findTheme(id);
      themeEngine.applyTheme(id, {}, { persist: true }).then(() => {
        toast(`已切换至「${(found && found.meta && found.meta.name) || id}」`, 'ok', 2200);
        renderPopover();
      });
      return;
    }
    const actionBtn = ev.target.closest('button[data-tp-action]');
    if (actionBtn) {
      const act = actionBtn.dataset.tpAction;
      if (act === 'polarity') {
        themeEngine.toggleColorScheme().then(() => {
          const cur = themeEngine.getActive();
          toast(`已切至${cur.colorScheme === 'light' ? '浅色' : '暗夜'}主题「${cur.theme.meta.name}」`, 'info', 2000);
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

  function onDocPointerDown(ev) {
    if (!popoverOpen) return;
    if (popover.contains(ev.target) || (themeBtn && themeBtn.contains(ev.target))) return;
    setPopoverOpen(false);
  }

  function onDocKeyDown(ev) {
    if (ev.key === 'Escape' && popoverOpen) {
      setPopoverOpen(false);
    }
  }

  function onThemeChanged() {
    if (themeBtn) {
      const cur = themeEngine.getActive();
      themeBtn.title = `快捷换装（当前：${cur.theme.meta.name}）`;
    }
    if (popoverOpen) renderPopover();
  }

  if (themeBtn) themeBtn.addEventListener('click', onThemeBtnClick);
  popover.addEventListener('click', onPopoverClick);
  document.addEventListener('pointerdown', onDocPointerDown);
  document.addEventListener('keydown', onDocKeyDown);
  window.addEventListener('as-theme-change', onThemeChanged);
  themeEngine.init().then(() => onThemeChanged()).catch(() => {});

  function renderTelemetry(health, vitals) {
    // 1) 多宿主连接胶囊（真实故障率感知，绝不假绿）
    const hostChip = document.getElementById('as-chip-hosts');
    if (hostChip) {
      if (!health || health.ok === false) {
        hostChip.className = 'as-chip bad';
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
          hostChip.className = 'as-chip';
          hostChip.innerHTML = '<span class="as-dot"></span><span>0 宿主</span>';
          hostChip.title = '当前无宿主连入 /control 控制通道（仅检测到本机客户端安装不计入已连接宿主）';
        } else if (maxFailRate > 0.2) {
          const cls = maxFailRate > 0.5 ? 'bad' : 'warn';
          hostChip.className = `as-chip ${cls}`;
          hostChip.innerHTML = `<span class="as-dot ${cls}"></span><span>${count} 宿主 · 异常</span>`;
          hostChip.title = `宿主调用故障率偏高：\n${tipLines.join('\n')}`;
        } else {
          hostChip.className = 'as-chip ok';
          hostChip.innerHTML = `<span class="as-dot ok pulse"></span><span>${count} 宿主</span>`;
          const lastSid = ctrl.lastState && ctrl.lastState.sessionId
            ? `\n最近会话：${ctrl.lastState.sessionId}`
            : '';
          hostChip.title = `已连控制通道宿主 (${count})：\n${tipLines.join('\n')}${lastSid}`;
        }
      }
    }

    // 2) Rust 内核徽章
    const kernelChip = document.getElementById('as-chip-kernel');
    if (kernelChip) {
      const k = (health && health.kernel) || null;
      const rustReady = Boolean((k && k.ready) || (vitals && vitals.kernelReady));
      const rss =
        (vitals && Number.isFinite(vitals.kernelRssMB) ? vitals.kernelRssMB : null) ??
        (k && Number.isFinite(k.rssMb) ? k.rssMb : null);
      const nodeMem = vitals && Number.isFinite(vitals.memMB) ? vitals.memMB : null;

      if (rustReady) {
        kernelChip.className = 'as-chip as-chip-hide-sm ok';
        kernelChip.textContent = rss != null ? `⚡ Rust · ${Math.round(rss)}MB` : '⚡ Rust';
        kernelChip.title = `Rust 原生内核就绪${rss != null ? ` · RSS ${rss} MB` : ''}${nodeMem != null ? ` · Node ${nodeMem} MB` : ''}`;
      } else {
        kernelChip.className = 'as-chip as-chip-hide-sm';
        kernelChip.textContent = nodeMem != null ? `JS · ${nodeMem}MB` : 'JS';
        kernelChip.title = `纯 JS 回退引擎运行中${nodeMem != null ? ` · Node RSS ${nodeMem} MB` : ''}`;
      }
    }

    // 3) LLM 胶囊
    const llmChip = document.getElementById('as-chip-llm');
    if (llmChip && health && health.ok !== false) {
      const provider = String(health.provider || '').toLowerCase();
      const baseUrl = String(health.baseUrl || '').toLowerCase();
      const isLocalFree =
        provider === 'ollama' ||
        baseUrl.includes('127.0.0.1:11434') ||
        baseUrl.includes('localhost:11434');

      if (health.llmUsable === true) {
        llmChip.className = 'as-chip as-chip-hide-md ok';
        llmChip.textContent = isLocalFree ? '免Key本地' : 'LLM 可用';
        llmChip.title = `模型：${health.model || '未指定'} · 协议：${health.protocol || '—'}`;
      } else if (health.llmReady) {
        llmChip.className = 'as-chip as-chip-hide-md bad';
        llmChip.textContent = 'LLM 异常';
        llmChip.title = health.llmLastError
          ? `最近调用失败：${health.llmLastError}`
          : '模型已配置但最近调用失败';
      } else if (isLocalFree) {
        llmChip.className = 'as-chip as-chip-hide-md info';
        llmChip.textContent = '免Key本地';
        llmChip.title = `本地模型通道：${health.model || provider}`;
      } else {
        llmChip.className = 'as-chip as-chip-hide-md';
        llmChip.textContent = '未配置';
        llmChip.title = '尚未配置 LLM API Key（点击前往设置）';
      }
    }

    // 4) 待答提问气泡徽章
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

  // 插件扩展页静默探测：插件未安装/未启用时自动隐藏对应顶栏入口，绝不阻塞主导航启动。
  function probePluginNav(href, probeUrl, navId) {
    const link = topbar.querySelector(`.as-nav-item[href="${href}"]`);
    if (!link) return;
    let settled = false;
    let timer = null;
    const hide = () => {
      if (settled) return;
      settled = true;
      if (timer) clearTimeout(timer);
      if (active !== navId) link.style.display = 'none';
    };
    try {
      timer = setTimeout(hide, 2000);
      fetch(probeUrl, {
        method: 'GET',
        credentials: 'same-origin',
        headers: { accept: 'application/json' },
      })
        .then((res) => {
          if (!res || !res.ok) {
            hide();
            return;
          }
          settled = true;
          if (timer) clearTimeout(timer);
        })
        .catch(() => hide());
    } catch {
      hide();
    }
  }
  probePluginNav('/dejavu', '/api/p/dejavu/status', 'dejavu');
  probePluginNav('/committee', '/api/p/agent-committee/overview', 'committee');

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
    if (themeBtn) themeBtn.removeEventListener('click', onThemeBtnClick);
    popover.removeEventListener('click', onPopoverClick);
    document.removeEventListener('pointerdown', onDocPointerDown);
    document.removeEventListener('keydown', onDocKeyDown);
    window.removeEventListener('as-theme-change', onThemeChanged);
    popover.remove();
  }

  const shellApi = {
    toast,
    setStageBadge,
    refreshStatus,
    setTheme: applyTheme,
    getTheme: () => (document.documentElement.getAttribute('data-color-scheme') === 'light' || document.documentElement.getAttribute('data-theme') === 'paper' ? 'paper' : 'dark'),
    themeEngine,
    destroy,
  };
  _activeShell = shellApi;
  return shellApi;
}
