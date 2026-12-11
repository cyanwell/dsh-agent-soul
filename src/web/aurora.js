/* ============================================================================
   aurora.js · AgentSoul v4 轻量星穹兼容层 (<script src="/aurora.js" defer>)
   · 已彻底删除旧版 24 道全屏模糊帘子与全屏色相滤镜重绘开销
   · 仅注入 2 层轻量静态渐变 (#as-sky > .as-base + .as-vig)，零重排零 GPU 掉帧
   · 保留幂等挂载与 window.asMood(level) / 主题同步兼容 API，确保所有遗留页平滑工作
   ============================================================================ */
(function () {
  var ID = 'as-sky';
  var THEME_KEY = 'as-theme';
  var CACHE_KEY = 'as-theme-cache-v1';
  var STYLE_ID = 'as-theme-vars';

  function injectCachedCss(cssText) {
    if (!cssText || typeof document === 'undefined') return;
    var el = document.getElementById(STYLE_ID);
    if (!el) {
      el = document.createElement('style');
      el.id = STYLE_ID;
      el.setAttribute('data-source', 'aurora-compat');
      (document.head || document.documentElement).appendChild(el);
    }
    if (el.textContent !== cssText) el.textContent = cssText;
  }

  function syncTheme() {
    var root = document.documentElement;
    try {
      var rawCache = localStorage.getItem(CACHE_KEY);
      if (rawCache) {
        var cached = JSON.parse(rawCache);
        if (cached && cached.activeThemeId) {
          if (cached.cssText) injectCachedCss(cached.cssText);
          root.setAttribute('data-theme', cached.activeThemeId);
          root.setAttribute('data-color-scheme', cached.colorScheme === 'light' ? 'light' : 'dark');
          if (cached.surfaceStyle) root.setAttribute('data-surface-style', cached.surfaceStyle);
          if (cached.motionMode) root.setAttribute('data-motion', cached.motionMode);
          root.setAttribute('data-theme-iridescent', cached.iridescent ? '1' : '0');
          return;
        }
      }
      var saved = localStorage.getItem(THEME_KEY);
      if (saved === 'paper' || saved === 'light') {
        root.setAttribute('data-theme', 'paper');
        root.setAttribute('data-color-scheme', 'light');
      } else if (saved === 'dark') {
        root.setAttribute('data-theme', 'dark');
        root.setAttribute('data-color-scheme', 'dark');
      } else if (!root.getAttribute('data-theme')) {
        root.setAttribute('data-theme', 'dark');
        root.setAttribute('data-color-scheme', 'dark');
      }
    } catch (_) {
      /* ignore storage restrictions */
    }
  }

  syncTheme();
  window.addEventListener('storage', function (ev) {
    if (ev && (ev.key === CACHE_KEY || ev.key === THEME_KEY)) syncTheme();
  });

  function mountSky() {
    syncTheme();
    if (!document.body) return;
    if (document.getElementById(ID)) return;
    var sky = document.createElement('div');
    sky.className = 'as-sky';
    sky.id = ID;
    sky.setAttribute('aria-hidden', 'true');
    sky.innerHTML = '<div class="as-base"></div><div class="as-vig"></div>';
    document.body.insertBefore(sky, document.body.firstChild);
  }

  if (document.body) {
    mountSky();
  } else {
    document.addEventListener('DOMContentLoaded', mountSky, { once: true });
  }

  // 兼容旧页情绪色温接口：用轻量 data-mood 属性切换柔和渐变，不再触发全屏 filter 重绘
  window.asMood = function (level) {
    var sky = document.getElementById(ID) || document.querySelector('.as-sky');
    if (!sky) return;
    var mood = level === 'err' || level === 'error' || level === 'bad'
      ? 'err'
      : (level === 'warn' ? 'warn' : 'ok');
    if (sky.getAttribute('data-mood') !== mood) {
      sky.setAttribute('data-mood', mood);
    }
  };
})();
