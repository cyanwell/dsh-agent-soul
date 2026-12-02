/* ============================================================================
   aurora.js · AgentSoul v4 轻量星穹兼容层 (<script src="/aurora.js" defer>)
   · 已彻底删除旧版 24 道全屏模糊帘子与全屏色相滤镜重绘开销
   · 仅注入 2 层轻量静态渐变 (#as-sky > .as-base + .as-vig)，零重排零 GPU 掉帧
   · 保留幂等挂载与 window.asMood(level) / 主题同步兼容 API，确保所有遗留页平滑工作
   ============================================================================ */
(function () {
  var ID = 'as-sky';
  var THEME_KEY = 'as-theme';

  function syncTheme() {
    try {
      var saved = localStorage.getItem(THEME_KEY);
      if (saved === 'paper' || saved === 'dark') {
        document.documentElement.setAttribute('data-theme', saved);
      } else if (!document.documentElement.getAttribute('data-theme')) {
        document.documentElement.setAttribute('data-theme', 'dark');
      }
    } catch (_) {
      /* ignore storage restrictions */
    }
  }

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
