/**
 * AgentSoul v4 Shared API & UI Utility Module
 * Zero-build ES Module shared by all AgentSoul v4 web workspaces.
 */

export function getToken() {
  try {
    return typeof window !== 'undefined' && typeof window.__SOUL_TOKEN === 'string'
      ? window.__SOUL_TOKEN.trim()
      : '';
  } catch {
    return '';
  }
}

let _tokenRefreshInFlight = null;

/**
 * 同源回环页面安全自愈刷新内联 token：
 * 绝不依赖裸 /api/token 接口，而是通过同源 GET /setup（受 hostAllowed + isLoopbackReq 严格保护，
 * 浏览器同源策略阻止跨站读取）提取最新内联的 window.__SOUL_TOKEN，解决服务重启或 token 轮换后的 401。
 */
export async function refreshInjectedToken({ fetchImpl = null } = {}) {
  if (_tokenRefreshInFlight) return _tokenRefreshInFlight;
  const doFetch = fetchImpl || (typeof fetch === 'function' ? fetch : null);
  if (!doFetch) return '';
  _tokenRefreshInFlight = (async () => {
    try {
      const res = await doFetch('/setup', {
        method: 'GET',
        cache: 'no-store',
        credentials: 'same-origin',
        headers: { Accept: 'text/html' },
      });
      if (!res || !res.ok) return '';
      const html = await res.text();
      const m = /window\.__SOUL_TOKEN\s*=\s*("(?:[^"\\]|\\.)*")/.exec(html);
      if (!m) return '';
      const fresh = String(JSON.parse(m[1]) || '').trim();
      if (fresh && typeof window !== 'undefined') {
        window.__SOUL_TOKEN = fresh;
      }
      return fresh;
    } catch {
      return '';
    } finally {
      _tokenRefreshInFlight = null;
    }
  })();
  return _tokenRefreshInFlight;
}

export async function apiFetch(url, opts = {}) {
  const {
    timeoutMs = 8000,
    headers: customHeaders = {},
    signal: externalSignal,
    body: rawBody,
    _retriedAuth = false,
    ...rest
  } = opts || {};

  const headers = new Headers(customHeaders);
  let token = getToken();
  const reqMethod = String((rest && rest.method) || 'GET').toUpperCase();
  const isProtectedPath = typeof url === 'string' && (
    url.startsWith('/api/setup')
    || url.startsWith('/api/echo/embedder')
    || url.startsWith('/api/echo/reranker')
    || reqMethod !== 'GET'
  );
  if (!token && isProtectedPath && !_retriedAuth && typeof window !== 'undefined') {
    token = await refreshInjectedToken();
  }
  if (token && !headers.has('X-Soul-Token')) {
    headers.set('X-Soul-Token', token);
  }
  if (!headers.has('Accept')) {
    headers.set('Accept', 'application/json');
  }

  let body = rawBody;
  if (
    body !== undefined &&
    body !== null &&
    typeof body === 'object' &&
    !(body instanceof FormData) &&
    !(body instanceof Blob) &&
    !(body instanceof ArrayBuffer) &&
    !(body instanceof URLSearchParams)
  ) {
    if (!headers.has('Content-Type')) {
      headers.set('Content-Type', 'application/json; charset=utf-8');
    }
    body = JSON.stringify(body);
  }

  const controller = new AbortController();
  let timedOut = false;
  let timer = null;

  if (Number.isFinite(timeoutMs) && timeoutMs > 0) {
    timer = setTimeout(() => {
      timedOut = true;
      controller.abort();
    }, timeoutMs);
  }

  const onExternalAbort = () => controller.abort();
  if (externalSignal) {
    if (externalSignal.aborted) {
      controller.abort();
    } else {
      externalSignal.addEventListener('abort', onExternalAbort, { once: true });
    }
  }

  try {
    const res = await fetch(url, {
      cache: 'no-store',
      ...rest,
      headers,
      body,
      signal: controller.signal,
    });

    if (res.status === 401 && !_retriedAuth && typeof window !== 'undefined') {
      const fresh = await refreshInjectedToken();
      if (fresh && fresh !== token) {
        const nextHeaders = new Headers(customHeaders);
        nextHeaders.set('X-Soul-Token', fresh);
        return apiFetch(url, {
          ...opts,
          headers: nextHeaders,
          _retriedAuth: true,
        });
      }
    }

    const ct = String(res.headers.get('content-type') || '').toLowerCase();
    let parsed = null;
    let rawText = '';

    try {
      rawText = await res.text();
      if (rawText && (ct.includes('json') || rawText.trim().startsWith('{') || rawText.trim().startsWith('['))) {
        parsed = JSON.parse(rawText);
      }
    } catch {
      parsed = null;
    }

    if (!res.ok) {
      const errMsg =
        (parsed && typeof parsed === 'object' && (parsed.error || parsed.message || parsed.hint)) ||
        (rawText && rawText.slice(0, 180)) ||
        `HTTP ${res.status}`;
      return {
        ok: false,
        status: res.status,
        error: String(errMsg),
        hint: parsed && typeof parsed === 'object' && parsed.hint ? String(parsed.hint) : undefined,
        data: parsed,
      };
    }

    if (parsed !== null && typeof parsed === 'object') {
      return parsed;
    }
    return {
      ok: true,
      status: res.status,
      text: rawText,
    };
  } catch (err) {
    const isAbort = Boolean(err && (err.name === 'AbortError' || controller.signal.aborted));
    return {
      ok: false,
      status: 0,
      aborted: isAbort,
      timeout: timedOut,
      error: timedOut
        ? `请求超时 (${timeoutMs}ms)`
        : isAbort
          ? '请求已取消'
          : String((err && err.message) || err || '网络请求失败'),
    };
  } finally {
    if (timer !== null) clearTimeout(timer);
    if (externalSignal) {
      try { externalSignal.removeEventListener('abort', onExternalAbort); } catch {}
    }
  }
}

export function apiGet(url, opts = {}) {
  return apiFetch(url, { ...opts, method: 'GET' });
}

export function apiPost(url, body = {}, opts = {}) {
  return apiFetch(url, { ...opts, method: 'POST', body });
}

export function apiPatch(url, body = {}, opts = {}) {
  return apiFetch(url, { ...opts, method: 'PATCH', body });
}

export function apiDelete(url, opts = {}) {
  return apiFetch(url, { ...opts, method: 'DELETE' });
}

/**
 * Visibility-aware non-overlapping poller.
 * Automatically pauses when document is hidden/minimized and triggers once when visible again.
 */
export function createPoller(fn, intervalMs = 10000, opts = {}) {
  const {
    immediate = true,
    pauseOnHidden = true,
  } = opts || {};

  const safeInterval = Math.max(500, Number(intervalMs) || 10000);
  let active = false;
  let running = false;
  let timer = null;
  let lastRunAt = 0;
  let boundVisibility = false;

  const isHidden = () =>
    pauseOnHidden && typeof document !== 'undefined' && document.visibilityState === 'hidden';

  const clearTimer = () => {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
  };

  const scheduleNext = () => {
    clearTimer();
    if (!active || isHidden()) return;
    timer = setTimeout(() => {
      timer = null;
      trigger();
    }, safeInterval);
  };

  async function trigger() {
    if (running) return;
    running = true;
    clearTimer();
    lastRunAt = Date.now();
    try {
      await fn();
    } catch {
      // Poller itself never crashes unhandled; caller handles errors via return values.
    } finally {
      running = false;
      if (active) scheduleNext();
    }
  }

  function onVisibilityChange() {
    if (!active) return;
    if (isHidden()) {
      clearTimer();
    } else {
      const elapsed = Date.now() - lastRunAt;
      if (elapsed >= Math.min(safeInterval, 2000) || lastRunAt === 0) {
        trigger();
      } else {
        scheduleNext();
      }
    }
  }

  function start() {
    if (active) return api;
    active = true;
    if (pauseOnHidden && !boundVisibility && typeof document !== 'undefined') {
      document.addEventListener('visibilitychange', onVisibilityChange);
      boundVisibility = true;
    }
    if (!isHidden()) {
      if (immediate) trigger();
      else scheduleNext();
    }
    return api;
  }

  function stop() {
    active = false;
    clearTimer();
    if (boundVisibility && typeof document !== 'undefined') {
      document.removeEventListener('visibilitychange', onVisibilityChange);
      boundVisibility = false;
    }
    return api;
  }

  const api = {
    start,
    stop,
    trigger,
    isRunning: () => active,
  };
  return api;
}

export function formatBytes(n) {
  const num = Number(n);
  if (!Number.isFinite(num) || num < 0) return '—';
  if (num < 1024) return `${Math.round(num)} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let val = num / 1024;
  let i = 0;
  while (val >= 1024 && i < units.length - 1) {
    val /= 1024;
    i++;
  }
  return `${val >= 100 ? val.toFixed(0) : val >= 10 ? val.toFixed(1) : val.toFixed(2)} ${units[i]}`;
}

export function formatNum(n) {
  const num = Number(n);
  if (!Number.isFinite(num)) return '—';
  return num.toLocaleString('en-US');
}

export function formatDuration(sec) {
  const s = Number(sec);
  if (!Number.isFinite(s) || s < 0) return '—';
  const total = Math.floor(s);
  if (total < 60) return `${total} 秒`;
  const m = Math.floor(total / 60);
  const remS = total % 60;
  if (m < 60) return remS ? `${m} 分 ${remS} 秒` : `${m} 分钟`;
  const h = Math.floor(m / 60);
  const remM = m % 60;
  if (h < 24) return remM ? `${h} 小时 ${remM} 分` : `${h} 小时`;
  const d = Math.floor(h / 24);
  const remH = h % 24;
  return remH ? `${d} 天 ${remH} 小时` : `${d} 天`;
}

function pad2(n) {
  return n < 10 ? `0${n}` : String(n);
}

/**
 * 健壮格式化时间为可读字符串。
 * 支持 Unix 毫秒/秒时间戳、纯数字时间戳字符串、Date 对象、ISO-8601 字符串。
 * 无效值（null/undefined/NaN/非日期）统一返回 fallback（默认 '—'）。
 *
 * @param {number|string|Date|null|undefined} input
 * @param {{ relative?: boolean, withSeconds?: boolean, fallback?: string, now?: number }} [opts]
 */
export function formatTime(input, opts = {}) {
  const {
    relative = false,
    withSeconds,
    fallback = '—',
    now = Date.now(),
  } = opts || {};

  if (input === null || input === undefined || input === '') return fallback;

  let date = null;
  if (input instanceof Date) {
    date = input;
  } else if (typeof input === 'number') {
    if (!Number.isFinite(input) || input <= 0) return fallback;
    const ms = input < 1e11 ? input * 1000 : input;
    date = new Date(ms);
  } else if (typeof input === 'string') {
    const trimmed = input.trim();
    if (!trimmed) return fallback;
    if (/^\d{9,16}(?:\.\d+)?$/.test(trimmed)) {
      const num = Number(trimmed);
      if (!Number.isFinite(num) || num <= 0) return fallback;
      const ms = num < 1e11 ? num * 1000 : num;
      date = new Date(ms);
    } else {
      date = new Date(trimmed);
    }
  } else {
    return fallback;
  }

  const ts = date.getTime();
  if (!Number.isFinite(ts)) return fallback;

  if (relative) {
    const diffMs = Number(now) - ts;
    if (diffMs >= -5000) {
      const diffSec = Math.max(0, Math.floor(diffMs / 1000));
      if (diffSec < 45) return '刚刚';
      if (diffSec < 3600) return `${Math.floor(diffSec / 60)} 分钟前`;
      if (diffSec < 86400) return `${Math.floor(diffSec / 3600)} 小时前`;
      if (diffSec < 7 * 86400) return `${Math.floor(diffSec / 86400)} 天前`;
    }
  }

  const ref = new Date(now);
  const y = date.getFullYear();
  const m = pad2(date.getMonth() + 1);
  const d = pad2(date.getDate());
  const hh = pad2(date.getHours());
  const mm = pad2(date.getMinutes());
  const ss = pad2(date.getSeconds());

  const sameYear = y === ref.getFullYear();
  const sameDay = sameYear && date.getMonth() === ref.getMonth() && date.getDate() === ref.getDate();

  if (sameDay) {
    return withSeconds === false ? `${hh}:${mm}` : `${hh}:${mm}:${ss}`;
  }
  if (sameYear) {
    return withSeconds === true ? `${m}-${d} ${hh}:${mm}:${ss}` : `${m}-${d} ${hh}:${mm}`;
  }
  return withSeconds === true ? `${y}-${m}-${d} ${hh}:${mm}:${ss}` : `${y}-${m}-${d} ${hh}:${mm}`;
}

const HTML_ESC_MAP = {
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
  "'": '&#39;',
};

export function escapeHtml(s) {
  return String(s == null ? '' : s).replace(/[&<>"']/g, (ch) => HTML_ESC_MAP[ch]);
}

export async function copyText(text) {
  const str = String(text == null ? '' : text);
  if (!str) return false;
  try {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
      await navigator.clipboard.writeText(str);
      return true;
    }
  } catch {
    // Fallback below
  }
  try {
    const ta = document.createElement('textarea');
    ta.value = str;
    ta.setAttribute('readonly', '');
    ta.style.cssText = 'position:fixed;left:-9999px;top:-9999px;opacity:0;';
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand('copy');
    document.body.removeChild(ta);
    return Boolean(ok);
  } catch {
    return false;
  }
}

const _animState = new WeakMap();

export function animateNumber(el, to, opts = {}) {
  if (!el) return;
  const target = Number(to);
  if (!Number.isFinite(target)) {
    el.textContent = opts.fallback != null ? String(opts.fallback) : '—';
    return;
  }

  const {
    duration = 320,
    decimals = 0,
    prefix = '',
    suffix = '',
    format = null,
  } = opts || {};

  const renderVal = (v) => {
    if (typeof format === 'function') return String(format(v));
    const fixed = decimals > 0 ? v.toFixed(decimals) : Math.round(v).toLocaleString('en-US');
    return `${prefix}${fixed}${suffix}`;
  };

  const prev = _animState.get(el);
  if (prev && prev.raf) cancelAnimationFrame(prev.raf);

  const reduced =
    typeof window !== 'undefined' &&
    window.matchMedia &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  const fromVal =
    opts.from !== undefined && Number.isFinite(Number(opts.from))
      ? Number(opts.from)
      : prev && Number.isFinite(prev.value)
        ? prev.value
        : (() => {
            const parsed = parseFloat(String(el.textContent || '').replace(/[^\d.-]/g, ''));
            return Number.isFinite(parsed) ? parsed : target;
          })();

  if (reduced || duration <= 0 || Math.abs(target - fromVal) < 1e-6) {
    el.textContent = renderVal(target);
    _animState.set(el, { raf: 0, value: target });
    return;
  }

  const startTime = performance.now();
  const state = { raf: 0, value: fromVal };
  _animState.set(el, state);

  function tick(now) {
    const t = Math.min(1, (now - startTime) / duration);
    // Ease-out cubic
    const ease = 1 - Math.pow(1 - t, 3);
    const cur = fromVal + (target - fromVal) * ease;
    state.value = cur;
    el.textContent = renderVal(cur);
    if (t < 1) {
      state.raf = requestAnimationFrame(tick);
    } else {
      state.raf = 0;
      state.value = target;
      el.textContent = renderVal(target);
    }
  }

  state.raf = requestAnimationFrame(tick);
}
