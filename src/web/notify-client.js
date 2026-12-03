/*
 * AgentSoul 网页端提示音播放器（零依赖）—— src/web/notify-client.js
 *
 * ★ 做什么：订阅内核的提示事件流（/api/notify/stream?client=web），
 *   收到 sink 为 web 或 all 的事件就用 WebAudio 播放，按事件里的音量（0–100）缩放。
 * ★ 浏览器的自动播放限制：AudioContext 要在用户第一次点击 / 按键之后才能出声。
 *   这里在第一次交互时解锁；还没解锁就来了提示音 → 记下这一条，在左下角弹一个小提示
 *   「点一下页面即可开启声音」（右下角留给页面自己的 toast；一分钟最多一次、8 秒自己消失），解锁后补放（15 秒内的）。
 * ★ 一个浏览器只连一条事件流：浏览器对同一主机最多开 6 条 HTTP/1.1 连接（所有标签页合计），
 *   每个页面各挂一条长连接的话，开到第 6 个页面别的请求就全卡住了。
 *   所以用 Web Locks 选一个「领头」页面连事件流，收到的事件经 BroadcastChannel 转给同一浏览器里的其它页面；
 *   领头页关掉后，排队的下一个页面自动接手。没有 Web Locks（例如用局域网地址打开、不是安全上下文）就改用短轮询。
 * ★ 同一条事件只由一个页面出声：用 Web Locks + localStorage 跨页「认领」。
 *   已经解锁声音的页面当场认领；没解锁的等 1.1 秒以上再认领（可见的先于后台的）——
 *   后台页面的定时器会被浏览器压到约 1 秒一次，等得不够久的话，一个能出声的后台页面会输给一个出不了声的前台页面。
 * ★ 去重认 (seq, ts) 而不是只认 seq：内核的 seq 可能倒退（只读模式不落盘、state.json 丢了、写盘前崩了），
 *   只认 seq 的话，倒退之后的新事件会被当成旧的、一直不响到刷新页面为止。原生端也是这么判的。
 * ★ 令牌：读事件流和音频都是只读接口，不需要令牌；需要时按现有页面的方式取 window.__SOUL_TOKEN（服务端同源注入），
 *   放在请求头里，绝不拼进地址。
 * ★ 断线：自己重连（带上最后收到的 seq，内核补发 60 秒内错过的）；连续连不上时先用 /api/notify/recent 轮询顶着。
 * ★ 只播放 /api/notify/ 下的音频地址：事件里的 url 再怎么被篡改，也不会让页面去请求别处。
 */
(function () {
  'use strict';
  if (typeof window === 'undefined' || window.AgentSoulNotify) return;

  var STALE_MS = 30000;            // 比这更旧的事件不放（重连补发 / 轮询拿到的老事件）
  var PENDING_MS = 15000;          // 被拦下的那一条，解锁后多久之内还补放
  var LOCKED_CLAIM_DELAY_MS = 1100; // 没解锁声音的页面晚这么久再认领（> 后台定时器约 1 秒的节流）
  var CLAIM_KEY = 'agentsoul.notify.played';
  var CLAIM_FRESH_MS = 120000;
  var POLL_MS = 4000;
  var MAX_BUFFERS = 24;
  var AUDIO_PREFIX = '/api/notify/';
  var LEADER_LOCK = 'agentsoul-notify-leader';
  var PLAY_LOCK = 'agentsoul-notify-play';
  var CHANNEL = 'agentsoul-notify';
  var GESTURES = ['pointerdown', 'keydown', 'touchstart'];

  var state = {
    role: 'starting',              // leader（连事件流）/ follower（听领头页转发）/ poll（各自短轮询）
    ctx: null,
    lastSeq: 0,
    lastTs: 0,
    es: null,
    retry: 0,
    reconnectTimer: null,
    pollTimer: null,
    pending: null,
    hintEl: null,
    hintTimer: null,
    hintAt: 0,
    buffers: new Map(),
    listeners: [],
    played: 0,
    blocked: 0,
    lastEvent: null,
    gestureHooked: false,
  };

  var hasLocks = false;
  try { hasLocks = Boolean(navigator.locks && typeof navigator.locks.request === 'function'); } catch (e) { hasLocks = false; }
  // ★ 跨页认领靠 localStorage。浏览器禁了它（例如对本站「阻止所有 Cookie」）时，每个页面都会以为是自己认领到的、
  //   开几个页面就响几遍 —— 这时只让领头页出声，跟随页不出声。
  var storageOk = (function () {
    try {
      var k = CLAIM_KEY + '.probe';
      window.localStorage.setItem(k, '1');
      window.localStorage.removeItem(k);
      return true;
    } catch (e) { return false; }
  })();
  var bc = null;
  try { if (typeof BroadcastChannel === 'function') bc = new BroadcastChannel(CHANNEL); } catch (e) { bc = null; }

  function token() {
    try { return typeof window.__SOUL_TOKEN === 'string' ? window.__SOUL_TOKEN : ''; } catch (e) { return ''; }
  }

  function headers() {
    var h = { Accept: 'application/json' };
    var t = token();
    if (t) h['X-Soul-Token'] = t;
    return h;
  }

  function safeUrl(url) {
    return typeof url === 'string' && url.indexOf(AUDIO_PREFIX) === 0 && url.indexOf('..') < 0;
  }

  function gainOf(volume) {
    var v = Number(volume);
    if (!isFinite(v)) v = 70;
    return Math.max(0, Math.min(1, v / 100));
  }

  // —— 解锁 AudioContext ——
  function audioCtx() {
    if (state.ctx) return state.ctx;
    var AC = window.AudioContext || window.webkitAudioContext;
    if (!AC) return null;
    try { state.ctx = new AC(); } catch (e) { state.ctx = null; }
    return state.ctx;
  }

  function onGesture() { unlock(800); }

  function hookGestures() {
    if (state.gestureHooked) return;
    state.gestureHooked = true;
    GESTURES.forEach(function (t) { window.addEventListener(t, onGesture, { capture: true, passive: true }); });
  }

  function unhookGestures() {
    if (!state.gestureHooked) return;
    state.gestureHooked = false;
    GESTURES.forEach(function (t) { window.removeEventListener(t, onGesture, { capture: true }); });
  }

  function onUnlocked() {
    unhookGestures();
    hideHint();
    var p = state.pending;
    state.pending = null;
    if (p && Date.now() - p.at < PENDING_MS) play(p.url, p.volume);
  }

  /** 试着让 AudioContext 跑起来。★ 没有用户手势时 resume() 可能一直挂着不回 —— 等 waitMs 就按「被拦」算。 */
  function unlock(waitMs) {
    var ctx = audioCtx();
    if (!ctx) return Promise.resolve(false);
    if (ctx.state === 'running') { onUnlocked(); return Promise.resolve(true); }
    return new Promise(function (resolve) {
      var done = false;
      var finish = function () {
        if (done) return;
        done = true;
        var ok = ctx.state === 'running';
        if (ok) onUnlocked();
        resolve(ok);
      };
      try { Promise.resolve(ctx.resume()).then(finish, finish); } catch (e) { finish(); return; }
      setTimeout(finish, waitMs || 400);
    });
  }

  // —— 播放 ——
  function decode(ctx, ab) {
    return new Promise(function (resolve, reject) {
      try {
        var r = ctx.decodeAudioData(ab, resolve, reject);
        if (r && typeof r.then === 'function') r.then(resolve, reject);
      } catch (e) { reject(e); }
    });
  }

  function loadBuffer(ctx, url) {
    var hit = state.buffers.get(url);
    if (hit) return hit;
    var p = fetch(url, { credentials: 'same-origin' })
      .then(function (r) {
        if (!r.ok) throw new Error('HTTP ' + r.status);
        return r.arrayBuffer();
      })
      .then(function (ab) { return decode(ctx, ab); });
    state.buffers.set(url, p);
    p.catch(function () { state.buffers.delete(url); });
    if (state.buffers.size > MAX_BUFFERS) state.buffers.delete(state.buffers.keys().next().value);
    return p;
  }

  function blocked(url, volume) {
    state.blocked += 1;
    state.pending = { url: url, volume: volume, at: Date.now() };
    hookGestures();
    showHint();
  }

  function playWithElement(url, volume) {
    try {
      var a = new Audio(url);
      a.volume = gainOf(volume);
      var p = a.play();
      if (p && typeof p.then === 'function') {
        return p.then(function () { state.played += 1; return true; }, function () { blocked(url, volume); return false; });
      }
      state.played += 1;
      return Promise.resolve(true);
    } catch (e) {
      return Promise.resolve(false);
    }
  }

  function play(url, volume) {
    if (!safeUrl(url)) return Promise.resolve(false);
    var ctx = audioCtx();
    if (!ctx) return playWithElement(url, volume);
    var ready = ctx.state === 'running' ? Promise.resolve(true) : unlock(400);
    return ready.then(function (ok) {
      if (!ok) { blocked(url, volume); return false; }
      return loadBuffer(ctx, url).then(function (buf) {
        var src = ctx.createBufferSource();
        var g = ctx.createGain();
        g.gain.value = gainOf(volume);
        src.buffer = buf;
        src.connect(g);
        g.connect(ctx.destination);
        src.start(0);
        state.played += 1;
        return true;
      });
    }).catch(function () { return false; });
  }

  // —— 不打扰的小提示（左下角，避开页面右下角的 toast）——
  function hideHint() {
    if (state.hintTimer) { clearTimeout(state.hintTimer); state.hintTimer = null; }
    if (state.hintEl) {
      try { state.hintEl.parentNode.removeChild(state.hintEl); } catch (e) { /* ignore */ }
      state.hintEl = null;
    }
  }

  function showHint() {
    if (state.hintEl || !document.body) return;
    if (Date.now() - state.hintAt < 60000) return;
    state.hintAt = Date.now();
    var el = document.createElement('div');
    el.setAttribute('role', 'status');
    el.setAttribute('aria-live', 'polite');
    el.textContent = '有一条提示音被浏览器拦下了 —— 点一下页面任意处即可开启声音';
    el.style.cssText = [
      'position:fixed', 'left:16px', 'bottom:16px', 'z-index:2147483000', 'max-width:320px',
      'padding:8px 12px', 'border-radius:10px', 'font:12.5px/1.5 system-ui,-apple-system,"Microsoft YaHei",sans-serif',
      'color:#eef3ff', 'background:rgba(15,22,38,.92)', 'border:1px solid rgba(138,196,255,.35)',
      'box-shadow:0 8px 24px rgba(0,0,0,.35)', 'cursor:pointer', 'opacity:0', 'transition:opacity .2s ease',
    ].join(';');
    el.addEventListener('click', function () { unlock(800); hideHint(); });
    document.body.appendChild(el);
    state.hintEl = el;
    setTimeout(function () { if (state.hintEl === el) el.style.opacity = '1'; }, 16);
    state.hintTimer = setTimeout(hideHint, 8000);
  }

  // —— 跨页面认领：同一条事件只放一次 ——
  function readClaim() {
    try {
      var j = JSON.parse(window.localStorage.getItem(CLAIM_KEY) || 'null');
      return j && typeof j.seq === 'number' && Date.now() - j.at < CLAIM_FRESH_MS ? j : null;
    } catch (e) { return null; }
  }

  /** 这一条（或更新的）是不是已经有页面认领过。★ 内核 seq 倒退后的新事件 ts 更新，不算认领过。 */
  function claimedAlready(c, seq, ts) {
    if (!c || c.seq < seq) return false;
    return typeof c.ts !== 'number' || typeof ts !== 'number' || c.ts >= ts;
  }

  function claim(seq, ts) {
    if (typeof seq !== 'number') return Promise.resolve(true);
    var check = function () {
      if (claimedAlready(readClaim(), seq, ts)) return false;
      try { window.localStorage.setItem(CLAIM_KEY, JSON.stringify({ seq: seq, ts: ts, at: Date.now() })); } catch (e) { /* 存不了就当自己认领了 */ }
      return true;
    };
    if (hasLocks) {
      try { return navigator.locks.request(PLAY_LOCK, check).catch(check); } catch (e) { /* 退回无锁版本 */ }
    }
    return Promise.resolve(check());
  }

  /** 认领前等多久：已解锁声音的页面当场认领；没解锁的等 1.1 秒以上（可见的先于后台的）。 */
  function claimDelay() {
    if (state.ctx && state.ctx.state === 'running') return 0;
    return LOCKED_CLAIM_DELAY_MS + (document.visibilityState === 'hidden' ? 100 : 0);
  }

  /** 见过这一条了吗：seq 不大于最后一条、且 ts 也不比它新。seq 倒退但 ts 更新 = 内核重启过的新事件。 */
  function seenBefore(ev) {
    if (typeof ev.seq !== 'number' || ev.seq > state.lastSeq) return false;
    return !(typeof ev.ts === 'number' && ev.ts > state.lastTs);
  }

  // —— 事件 ——
  function handleEvent(ev) {
    if (!ev || ev.type !== 'notify') return;
    if (seenBefore(ev)) return;
    if (typeof ev.seq === 'number') state.lastSeq = ev.seq;
    if (typeof ev.ts === 'number' && ev.ts > state.lastTs) state.lastTs = ev.ts;
    state.lastEvent = ev;
    state.listeners.slice().forEach(function (fn) { try { fn(ev); } catch (e) { /* 监听者的错不影响播放 */ } });
    if (ev.sink !== 'web' && ev.sink !== 'all') return;
    if (typeof ev.ts === 'number' && Math.abs(Date.now() - ev.ts) > STALE_MS) return;
    if (!ev.audio || !safeUrl(ev.audio.url)) return;
    if (!storageOk && state.role === 'follower') return;
    var go = function () {
      claim(ev.seq, ev.ts).then(function (mine) { if (mine) play(ev.audio.url, ev.audio.volume); });
    };
    var wait = claimDelay();
    if (wait > 0) setTimeout(go, wait); else go();
  }

  /** 领头页收到事件：先转给同一浏览器里的其它页面，再自己处理。 */
  function dispatch(ev) {
    if (state.role === 'leader' && bc) {
      try { bc.postMessage({ t: 'event', ev: ev }); } catch (e) { /* 转发失败不影响自己处理 */ }
    }
    handleEvent(ev);
  }

  function stopPolling() {
    if (state.pollTimer) { clearInterval(state.pollTimer); state.pollTimer = null; }
  }

  function startPolling() {
    if (state.pollTimer) return;
    var tick = function () {
      fetch('/api/notify/recent?client=web&after=' + state.lastSeq, { cache: 'no-store', headers: headers(), credentials: 'same-origin' })
        .then(function (r) { return r.ok ? r.json() : null; })
        .then(function (j) { if (j && Array.isArray(j.items)) j.items.forEach(dispatch); })
        .catch(function () { /* 内核没起来时不吵，下一轮再试 */ });
    };
    tick();
    state.pollTimer = setInterval(tick, POLL_MS);
  }

  function connect() {
    if (state.reconnectTimer) { clearTimeout(state.reconnectTimer); state.reconnectTimer = null; }
    if (state.es || state.role !== 'leader') return;
    if (typeof window.EventSource !== 'function') { startPolling(); return; }
    var es;
    try {
      es = new EventSource('/api/notify/stream?client=web' + (state.lastSeq ? '&after=' + state.lastSeq : ''));
    } catch (e) {
      startPolling();
      return;
    }
    state.es = es;
    es.onopen = function () { state.retry = 0; stopPolling(); };
    es.onmessage = function (m) {
      var ev = null;
      try { ev = JSON.parse(m.data); } catch (e) { ev = null; }
      dispatch(ev);
    };
    es.onerror = function () {
      // ★ 自己重连：浏览器自带的重连会沿用旧地址（after 不更新）
      try { es.close(); } catch (e) { /* ignore */ }
      if (state.es === es) state.es = null;
      state.retry += 1;
      if (state.retry >= 3) startPolling();
      var delay = Math.min(30000, 1000 * Math.pow(2, Math.min(state.retry, 5)));
      state.reconnectTimer = setTimeout(connect, delay);
    };
  }

  function reconnectSoon() {
    if (state.role === 'leader' && !state.es) { state.retry = 0; connect(); }
  }

  window.addEventListener('online', reconnectSoon);
  document.addEventListener('visibilitychange', function () {
    if (document.visibilityState === 'visible') reconnectSoon();
  });

  function start() {
    if (!hasLocks || !bc) {
      state.role = 'poll';
      startPolling();
      return;
    }
    state.role = 'follower';
    bc.onmessage = function (m) {
      var d = m && m.data;
      if (d && d.t === 'event') handleEvent(d.ev);
    };
    // ★ 拿到锁就一直攥着（回调返回一个永远不完成的 Promise），页面关掉时浏览器自动放锁，排队的下一个页面接手
    navigator.locks.request(LEADER_LOCK, function () {
      state.role = 'leader';
      connect();
      return new Promise(function () {});
    }).catch(function () {
      state.role = 'poll';
      startPolling();
    });
  }

  window.AgentSoulNotify = {
    version: 1,
    /** 设置页试听用：只接受 /api/notify/ 下的地址；volume 是 0–100。 */
    play: function (url, volume) { return play(url, volume); },
    unlock: function () { return unlock(800); },
    /** 订阅收到的每一条事件（不管 sink 是谁）；返回取消订阅的函数。 */
    onEvent: function (fn) {
      if (typeof fn !== 'function') return function () {};
      state.listeners.push(fn);
      return function () {
        var i = state.listeners.indexOf(fn);
        if (i >= 0) state.listeners.splice(i, 1);
      };
    },
    status: function () {
      return {
        role: state.role,
        connected: Boolean(state.es && state.es.readyState === 1),
        polling: Boolean(state.pollTimer),
        audio: state.ctx ? state.ctx.state : 'idle',
        lastSeq: state.lastSeq,
        played: state.played,
        blocked: state.blocked,
        lastEvent: state.lastEvent,
      };
    },
  };

  hookGestures();
  start();
})();
