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
 * ★ 同一条事件只由一个页面出声：每条事件一把 Web Lock（ifAvailable），先拿到的页面出声、攥一分钟，别的页面拿不到就不响。
 *   锁由浏览器统一管、跨页面强一致；localStorage 不是（各页面各有缓存、改动异步同步过去），只在没有 Web Locks 的短轮询那条路上用。
 *   浏览器阻止本站 Cookie 时，Web Locks 和 localStorage 一起被拒（BroadcastChannel 还能用）：各页面各自短轮询，
 *   认领后经 BroadcastChannel 广播「这一条我放了」，别的页面就不再响。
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
  var CLAIM_HOLD_MS = 60000;       // 认领到的那把锁攥多久（> STALE_MS：过了这么久的事件本来就不放了）
  var POLL_MS = 4000;
  var MAX_BUFFERS = 24;
  var AUDIO_PREFIX = '/api/notify/';
  var LEADER_LOCK = 'agentsoul-notify-leader';
  var PLAY_LOCK = 'agentsoul-notify-play';
  var CHANNEL = 'agentsoul-notify';
  var GESTURES = ['pointerdown', 'keydown', 'touchstart'];
  var ION_CONFIG_KEY = 'agentsoul.ion.uiAudioConfig.v1';
  var ION_DEFAULT_CONFIG = {
    enabled: false,
    volume: 55,
    focusMuted: false,
    dndMuted: false,
    duckOnTts: true,
  };
  var ION_CUES = {
    echo_hit: {
      id: 'echo_hit',
      label: '回声命中',
      motif: 'D4 → A4',
      durationMs: 490,
      cooldownMs: 3000,
      notes: [
        { freq: 293.66, startMs: 0, durMs: 180, gain: 0.14 },
        { freq: 440.00, startMs: 150, durMs: 320, gain: 0.16 },
      ],
    },
    memory_write: {
      id: 'memory_write',
      label: '记忆写入',
      motif: 'F4 → D4',
      durationMs: 510,
      cooldownMs: 4500,
      notes: [
        { freq: 349.23, startMs: 0, durMs: 200, gain: 0.14 },
        { freq: 293.66, startMs: 170, durMs: 320, gain: 0.15 },
      ],
    },
    stage_complete: {
      id: 'stage_complete',
      label: '阶段完成',
      motif: 'D4 → F4 → A4 → D5',
      durationMs: 840,
      cooldownMs: 5000,
      notes: [
        { freq: 293.66, startMs: 0, durMs: 180, gain: 0.12 },
        { freq: 349.23, startMs: 150, durMs: 180, gain: 0.13 },
        { freq: 440.00, startMs: 300, durMs: 200, gain: 0.14 },
        { freq: 587.33, startMs: 460, durMs: 360, gain: 0.16 },
      ],
    },
    task_delivered: {
      id: 'task_delivered',
      label: '任务交付',
      motif: 'D4-F4-A4-C5-E5-D5',
      durationMs: 1560,
      cooldownMs: 12000,
      notes: [
        { freq: 293.66, startMs: 0, durMs: 200, gain: 0.11 },
        { freq: 349.23, startMs: 180, durMs: 200, gain: 0.12 },
        { freq: 440.00, startMs: 360, durMs: 220, gain: 0.13 },
        { freq: 523.25, startMs: 560, durMs: 240, gain: 0.14 },
        { freq: 659.25, startMs: 800, durMs: 280, gain: 0.15 },
        { freq: 587.33, startMs: 1080, durMs: 460, gain: 0.16 },
      ],
    },
    soft_reminder: {
      id: 'soft_reminder',
      label: '柔和提醒',
      motif: 'E4 → D4',
      durationMs: 1130,
      cooldownMs: 30000,
      notes: [
        { freq: 329.63, startMs: 0, durMs: 440, gain: 0.12 },
        { freq: 293.66, startMs: 420, durMs: 680, gain: 0.12 },
      ],
    },
  };

  var state = {
    role: 'starting',              // leader（连事件流）/ follower（听领头页转发）/ poll（各自短轮询）
    ctx: null,
    lastSeq: 0,
    lastTs: 0,
    synced: false,                 // 和内核对上过（事件流连上过 / 轮询成功过一次）：之前的旧事件不补放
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
    ionConfig: null,
    ttsHoldUntil: 0,
    cuePlayingUntil: 0,
    cueLastAt: {},
    ionCuesPlayed: 0,
  };

  var hasLocks = false;
  try { hasLocks = Boolean(navigator.locks && typeof navigator.locks.request === 'function'); } catch (e) { hasLocks = false; }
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

  function normalizeIonConfig(raw) {
    var src = raw && typeof raw === 'object' ? raw : {};
    var vol = Number(src.volume);
    if (!isFinite(vol)) vol = ION_DEFAULT_CONFIG.volume;
    vol = Math.max(0, Math.min(100, Math.round(vol)));
    return {
      enabled: src.enabled === true,
      volume: vol,
      focusMuted: src.focusMuted === true,
      dndMuted: src.dndMuted === true,
      duckOnTts: src.duckOnTts !== false,
    };
  }

  function loadIonConfig() {
    if (state.ionConfig) return state.ionConfig;
    var parsed = null;
    try {
      var raw = window.localStorage.getItem(ION_CONFIG_KEY);
      if (raw) parsed = JSON.parse(raw);
    } catch (e) { parsed = null; }
    state.ionConfig = normalizeIonConfig(parsed);
    return state.ionConfig;
  }

  function saveIonConfig(next) {
    var cfg = normalizeIonConfig(next);
    state.ionConfig = cfg;
    try { window.localStorage.setItem(ION_CONFIG_KEY, JSON.stringify(cfg)); } catch (e) { /* ignore storage errors */ }
    if (bc) {
      try { bc.postMessage({ t: 'ionAudioConfig', cfg: cfg }); } catch (e) { /* ignore */ }
    }
    return cfg;
  }

  function setIonAudioConfig(patch) {
    var cur = loadIonConfig();
    var merged = {
      enabled: cur.enabled,
      volume: cur.volume,
      focusMuted: cur.focusMuted,
      dndMuted: cur.dndMuted,
      duckOnTts: cur.duckOnTts,
    };
    if (patch && typeof patch === 'object') {
      if (typeof patch.enabled === 'boolean') merged.enabled = patch.enabled;
      if (patch.volume !== undefined) merged.volume = patch.volume;
      if (typeof patch.focusMuted === 'boolean') merged.focusMuted = patch.focusMuted;
      if (typeof patch.dndMuted === 'boolean') merged.dndMuted = patch.dndMuted;
      if (typeof patch.duckOnTts === 'boolean') merged.duckOnTts = patch.duckOnTts;
    }
    return saveIonConfig(merged);
  }

  function holdTts(durationMs) {
    var ms = Number(durationMs);
    if (!isFinite(ms) || ms <= 0) ms = 3000;
    ms = Math.min(30000, ms);
    var until = Date.now() + ms;
    if (until > state.ttsHoldUntil) state.ttsHoldUntil = until;
    return state.ttsHoldUntil;
  }

  function readDomGuards() {
    var focus = false;
    var dnd = false;
    var lowPower = false;
    try {
      var rootEl = typeof document !== 'undefined' ? document.documentElement : null;
      var bodyEl = typeof document !== 'undefined' ? document.body : null;
      var attr = function (name) {
        return (rootEl && typeof rootEl.getAttribute === 'function' && rootEl.getAttribute(name))
          || (bodyEl && typeof bodyEl.getAttribute === 'function' && bodyEl.getAttribute(name))
          || '';
      };
      var winMode = String(attr('data-window-mode') || attr('data-ion-mode') || '').toLowerCase();
      if (winMode === 'focus') focus = true;
      if (String(attr('data-dnd') || '').toLowerCase() === 'true') dnd = true;
      var mot = String(attr('data-motion-mode') || '').toLowerCase();
      if (mot === 'low-power-lite' || mot === 'lowpowerlite') lowPower = true;
    } catch (e) { /* ignore */ }
    return { focus: focus, dnd: dnd, lowPower: lowPower };
  }

  function inspectIonAudioGate(cueId, opts) {
    var o = opts && typeof opts === 'object' ? opts : {};
    var cue = ION_CUES[String(cueId || '')];
    if (!cue) return { ok: false, reason: 'unknown_cue', cue: null };
    var cfg = loadIonConfig();
    var dom = readDomGuards();
    var audition = o.audition === true;
    var now = Date.now();

    if (!audition && !cfg.enabled) return { ok: false, reason: 'disabled_by_default', cue: cue };
    if (cfg.focusMuted || dom.focus) return { ok: false, reason: 'focus_muted', cue: cue };
    if (cfg.dndMuted || dom.dnd) return { ok: false, reason: 'dnd_muted', cue: cue };
    if (!audition && dom.lowPower) return { ok: false, reason: 'low_power_lite', cue: cue };
    if (cfg.duckOnTts !== false && now < state.ttsHoldUntil) {
      return { ok: false, reason: 'tts_play_hold', retryAfterMs: state.ttsHoldUntil - now, cue: cue };
    }
    if (!audition && now < state.cuePlayingUntil) {
      return { ok: false, reason: 'overlap_guard', retryAfterMs: state.cuePlayingUntil - now, cue: cue };
    }
    if (!audition) {
      var last = state.cueLastAt[cue.id] || 0;
      if (last && now - last < cue.cooldownMs) {
        return { ok: false, reason: 'cooldown', retryAfterMs: cue.cooldownMs - (now - last), cue: cue };
      }
    }
    return { ok: true, reason: 'allowed', cue: cue, volume: o.volume !== undefined ? o.volume : cfg.volume };
  }

  function synthesizeIonCue(ctx, cue, volume) {
    if (!ctx || typeof ctx.createOscillator !== 'function' || typeof ctx.createGain !== 'function') {
      return false;
    }
    var volScale = gainOf(volume);
    if (volScale <= 0) return false;
    var baseTime = typeof ctx.currentTime === 'number' ? ctx.currentTime : 0;
    for (var i = 0; i < cue.notes.length; i += 1) {
      var n = cue.notes[i];
      var t0 = baseTime + n.startMs / 1000;
      var tDur = Math.max(0.04, n.durMs / 1000);
      var tEnd = t0 + tDur;
      var peak = Math.max(0.0001, Math.min(0.45, n.gain * volScale));

      var osc = ctx.createOscillator();
      var g = ctx.createGain();
      osc.type = 'sine';
      osc.frequency.setValueAtTime(n.freq, t0);

      g.gain.setValueAtTime(0.0001, t0);
      g.gain.linearRampToValueAtTime(peak, t0 + Math.min(0.018, tDur * 0.25));
      g.gain.exponentialRampToValueAtTime(0.0001, tEnd);

      osc.connect(g);
      g.connect(ctx.destination);
      osc.start(t0);
      osc.stop(tEnd + 0.01);

      // Subtle harmonic shimmer (triangle 2x overtone, purely procedural DSP)
      var harm = ctx.createOscillator();
      var hg = ctx.createGain();
      harm.type = 'triangle';
      harm.frequency.setValueAtTime(n.freq * 2, t0);
      hg.gain.setValueAtTime(0.0001, t0);
      hg.gain.linearRampToValueAtTime(Math.max(0.0001, peak * 0.16), t0 + 0.012);
      hg.gain.exponentialRampToValueAtTime(0.0001, tEnd);
      harm.connect(hg);
      hg.connect(ctx.destination);
      harm.start(t0);
      harm.stop(tEnd + 0.01);
    }
    return true;
  }

  function triggerIonCue(cueId, opts) {
    var gate = inspectIonAudioGate(cueId, opts);
    if (!gate.ok) return Promise.resolve({ ok: false, reason: gate.reason, played: false });
    var cue = gate.cue;
    var ctx = audioCtx();
    if (!ctx) return Promise.resolve({ ok: false, reason: 'no_audio_context', played: false });
    var audition = Boolean(opts && opts.audition === true);
    var ready = ctx.state === 'running' ? Promise.resolve(true) : (audition ? unlock(400) : Promise.resolve(false));
    return ready.then(function (ok) {
      if (!ok) return { ok: false, reason: 'autoplay_locked', played: false };
      var recheck = inspectIonAudioGate(cueId, opts);
      if (!recheck.ok) return { ok: false, reason: recheck.reason, played: false };
      var synthOk = synthesizeIonCue(ctx, cue, gate.volume);
      if (!synthOk) return { ok: false, reason: 'synth_unavailable', played: false };
      var now = Date.now();
      state.cuePlayingUntil = now + cue.durationMs;
      if (!audition) state.cueLastAt[cue.id] = now;
      state.ionCuesPlayed += 1;
      return { ok: true, reason: 'played', played: true, cueId: cue.id, durationMs: cue.durationMs };
    }).catch(function () { return { ok: false, reason: 'synth_error', played: false }; });
  }

  function triggerIonCueBatch(cueId, count, opts) {
    var n = Number(count);
    if (!isFinite(n) || n <= 0) return Promise.resolve({ ok: false, reason: 'empty_batch', played: false });
    return triggerIonCue(cueId, opts);
  }

  function play(url, volume) {
    if (!safeUrl(url)) return Promise.resolve(false);
    if (url.indexOf('/api/tts/') === 0 || url.indexOf('/api/notify/audio/') === 0) {
      holdTts(4000);
    }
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

  // 别的页面经 BroadcastChannel 说过「这一条我放了」的（只在没有 Web Locks 时用；只留最近几十条）
  var bcClaims = [];
  function noteBcClaim(d) {
    if (!d || typeof d.seq !== 'number') return;
    bcClaims.push({ seq: d.seq, ts: d.ts });
    if (bcClaims.length > 50) bcClaims.shift();
  }
  function claimedViaBc(seq, ts) {
    return bcClaims.some(function (c) { return c.seq === seq && c.ts === ts; });
  }

  /**
   * 没有 Web Locks 时的认领（短轮询那条路）：localStorage 里记最后认领的那一条，并经 BroadcastChannel 告诉别的页面。
   * ★ 浏览器「阻止 Cookie」时 localStorage 和 Web Locks 一起被拒（2026-12 用无界面 Edge 实测：两者都 SecurityError，
   *   BroadcastChannel 照常能用）—— 各页面各自短轮询，只有这条广播能让它们知道「别的页面已经放过了」。
   *   各页面轮询的时刻是错开的（打开的时间不同），先拿到的那个认领并广播，后拿到的就不再响。
   */
  function claimWithoutLocks(seq, ts) {
    if (claimedViaBc(seq, ts) || claimedAlready(readClaim(), seq, ts)) return false;
    try { window.localStorage.setItem(CLAIM_KEY, JSON.stringify({ seq: seq, ts: ts, at: Date.now() })); } catch (e) { /* 存不了就靠下面的广播 */ }
    noteBcClaim({ seq: seq, ts: ts });
    if (bc) { try { bc.postMessage({ t: 'claimed', seq: seq, ts: ts }); } catch (e) { /* 广播不出去就算了 */ } }
    return true;
  }

  /**
   * 认领一条事件：认领到的页面才出声。
   * ★ 有 Web Locks：每条事件一把锁（名字带 seq 与 ts），ifAvailable —— 拿到的页面出声并攥 CLAIM_HOLD_MS，
   *   其余页面拿不到（回调收到 null）就不响。锁的归属由浏览器统一判，跨页面强一致。
   *   以前是「一把锁排队 + 锁里读写 localStorage」：localStorage 在页面之间不是强一致的
   *   （Chromium 各渲染进程各有一份缓存、别的页面的改动异步同步过来；Firefox 一个任务里读的是快照），
   *   两个都已解锁、当场认领的页面可能都读到「还没人认领」，一条响两遍；浏览器禁了 localStorage 时
   *   只能退成「只让领头页出声」，领头页没被点过就谁都不响。
   */
  function claim(seq, ts) {
    if (typeof seq !== 'number') return Promise.resolve(true);
    if (!hasLocks) return Promise.resolve(claimWithoutLocks(seq, ts));
    return new Promise(function (resolve) {
      var name = PLAY_LOCK + ':' + seq + ':' + (typeof ts === 'number' ? ts : '');
      try {
        navigator.locks.request(name, { ifAvailable: true }, function (lock) {
          if (!lock) { resolve(false); return false; }
          resolve(true);
          return new Promise(function (r) { setTimeout(r, CLAIM_HOLD_MS); });
        }).catch(function () { resolve(claimWithoutLocks(seq, ts)); });
      } catch (e) { resolve(claimWithoutLocks(seq, ts)); }
    });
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

  function markSeen(ev) {
    if (!ev || ev.type !== 'notify') return;
    if (typeof ev.seq === 'number') state.lastSeq = ev.seq;
    if (typeof ev.ts === 'number' && ev.ts > state.lastTs) state.lastTs = ev.ts;
  }

  // —— 事件 ——
  function handleEvent(ev) {
    if (!ev || ev.type !== 'notify') return;
    if (seenBefore(ev)) return;
    markSeen(ev);
    state.lastEvent = ev;
    state.listeners.slice().forEach(function (fn) { try { fn(ev); } catch (e) { /* 监听者的错不影响播放 */ } });
    if (ev.sink !== 'web' && ev.sink !== 'all') return;
    if (typeof ev.ts === 'number' && Math.abs(Date.now() - ev.ts) > STALE_MS) return;
    if (ev.audio && (ev.audio.mode === 'tts' || ev.audio.mode === 'phrase')) {
      holdTts(4500);
    }
    if (!ev.audio || !safeUrl(ev.audio.url)) {
      if (ev.ionCue) triggerIonCue(ev.ionCue);
      return;
    }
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
    // clearTimeout / clearInterval 清的是同一张表：错开相位的那个一次性定时器也清得掉
    if (state.pollTimer) { clearTimeout(state.pollTimer); clearInterval(state.pollTimer); state.pollTimer = null; }
  }

  function startPolling() {
    if (state.pollTimer) return;
    var tick = function () {
      fetch('/api/notify/recent?client=web&after=' + state.lastSeq, { cache: 'no-store', headers: headers(), credentials: 'same-origin' })
        .then(function (r) { return r.ok ? r.json() : null; })
        .then(function (j) {
          if (!j || !Array.isArray(j.items)) return;
          // ★ 页面刚打开、还没和内核对上过：第一次只记下进度，不把打开之前的旧事件（30 秒内的）补放一遍 ——
          //   和事件流不带 after 时一致。以前每开一个页面，就把半分钟内响过的提示音再放一遍。
          if (!state.synced) {
            state.synced = true;
            j.items.forEach(markSeen);
            if (typeof j.seq === 'number' && j.seq > state.lastSeq) state.lastSeq = j.seq;
            return;
          }
          j.items.forEach(dispatch);
        })
        .catch(function () { /* 内核没起来时不吵，下一轮再试 */ });
    };
    tick();
    // ★ 每个页面的轮询相位随机错开：同时打开的几个页面（浏览器恢复会话）不会一直在同一毫秒拿到同一条、同时认领
    state.pollTimer = setTimeout(function () {
      if (!state.pollTimer) return;
      tick();
      state.pollTimer = setInterval(tick, POLL_MS);
    }, Math.floor(Math.random() * POLL_MS));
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
    es.onopen = function () { state.retry = 0; state.synced = true; stopPolling(); };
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
    if (bc) {
      bc.onmessage = function (m) {
        var d = m && m.data;
        if (!d) return;
        if (d.t === 'event') handleEvent(d.ev);
        else if (d.t === 'claimed') noteBcClaim(d);
        else if (d.t === 'ionAudioConfig' && d.cfg) state.ionConfig = normalizeIonConfig(d.cfg);
      };
    }
    if (!hasLocks || !bc) {
      state.role = 'poll';
      startPolling();
      return;
    }
    state.role = 'follower';
    // ★ 拿到锁就一直攥着（回调返回一个永远不完成的 Promise），页面关掉时浏览器自动放锁，排队的下一个页面接手
    navigator.locks.request(LEADER_LOCK, function () {
      state.role = 'leader';
      connect();
      return new Promise(function () {});
    }).catch(function () {
      // 锁被拒（浏览器阻止了本站的存储）：之后认领也不再去试锁
      hasLocks = false;
      state.role = 'poll';
      startPolling();
    });
  }

  window.AgentSoulNotify = {
    version: 1,
    ION_AUDIO_CUES: Object.keys(ION_CUES).map(function (k) {
      var c = ION_CUES[k];
      return { id: c.id, label: c.label, motif: c.motif, durationMs: c.durationMs, cooldownMs: c.cooldownMs };
    }),
    /** 设置页试听用：只接受 /api/notify/ 下的地址；volume 是 0–100。 */
    play: function (url, volume) { return play(url, volume); },
    unlock: function () { return unlock(800); },
    holdTts: function (durationMs) { return holdTts(durationMs); },
    getIonAudioConfig: function () { return Object.assign({}, loadIonConfig()); },
    setIonAudioConfig: function (patch) { return Object.assign({}, setIonAudioConfig(patch)); },
    inspectIonAudioGate: function (cueId, opts) { return inspectIonAudioGate(cueId, opts); },
    triggerIonCue: function (cueId, opts) { return triggerIonCue(cueId, opts); },
    triggerIonCueBatch: function (cueId, count, opts) { return triggerIonCueBatch(cueId, count, opts); },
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
        ionAudio: Object.assign({ cuesPlayed: state.ionCuesPlayed, ttsHoldActive: Date.now() < state.ttsHoldUntil }, loadIonConfig()),
      };
    },
  };

  if (typeof window.addEventListener === 'function') {
    window.addEventListener('agentsoul:tts-hold', function (e) {
      var ms = e && e.detail && typeof e.detail.durationMs === 'number' ? e.detail.durationMs : 4000;
      holdTts(ms);
    });
    window.addEventListener('storage', function (e) {
      if (e && e.key === ION_CONFIG_KEY) {
        state.ionConfig = null;
        loadIonConfig();
      }
    });
  }

  hookGestures();
  start();
})();
