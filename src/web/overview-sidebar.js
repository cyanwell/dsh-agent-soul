/* ============================================================================
   概览侧栏（设计稿 Part I）—— 零依赖、可复用的页面组件
   ----------------------------------------------------------------------------
   用法：
     <link rel="stylesheet" href="/onyx.css">
     <link rel="stylesheet" href="/overview-sidebar.css">
     <script src="/overview-sidebar.js" data-autostart defer></script>
   或手动：window.AgentSoulOverview.mount({ sessionId: () => '...', defaultOpen: false })

   ★ 数据：GET /api/powertools/live（面板展开、回合进行中每秒一次，其余 5 秒一次；页面隐藏时暂停）。
   ★ 128 粒子 3D 状态球：10 种状态，指数阻尼 k = 1 − e^(−dt·6.2)；终态收敛后退出 rAF，
     面板收起或页面隐藏时也停帧 —— 不在后台空转 CPU。
   ★ 入口：右下角常驻「概览」按钮；面板可折叠、可固定（📌，记在 localStorage）。
   ============================================================================ */
(function () {
  'use strict';
  if (window.AgentSoulOverview) return;

  var LS_PIN = 'as-overview-pinned';
  var LS_OPEN = 'as-overview-open';
  var LS_SECS = 'as-overview-sections';
  var ANIMATED = ['solving', 'searching', 'working', 'composing', 'connecting', 'breathing'];
  var reducedMotion = !!(window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches);

  function lsGet(k) { try { return localStorage.getItem(k); } catch (e) { return null; } }
  function lsSet(k, v) { try { localStorage.setItem(k, v); } catch (e) { /* 隐私模式写不了就算了 */ } }
  function esc(s) {
    return String(s == null ? '' : s).replace(/[&<>"']/g, function (c) {
      return { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c];
    });
  }
  function secs(ms) {
    if (ms == null || !isFinite(ms)) return '';
    if (ms < 10000) return (ms / 1000).toFixed(1) + 's';
    if (ms < 60000) return Math.round(ms / 1000) + 's';
    return clock(ms);
  }
  function clock(ms) {
    var s = Math.max(0, Math.floor((ms || 0) / 1000));
    var h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), r = s % 60;
    var pad = function (n) { return n < 10 ? '0' + n : String(n); };
    return h ? h + ':' + pad(m) + ':' + pad(r) : m + ':' + pad(r);
  }

  /* ==========================================================================
   * A. 128 粒子 3D Canvas 状态球（1:1 复刻 ProgressOrb）
   * ========================================================================== */
  var ORB_N = 128;
  var ORB_SEEDS = (function () {
    var out = [];
    var ga = Math.PI * (3 - Math.sqrt(5));
    var rings = 8, perRing = 16;
    for (var i = 0; i < ORB_N; i++) {
      var fy = 1 - ((i + 0.5) / ORB_N) * 2;
      var fr = Math.sqrt(Math.max(0, 1 - fy * fy));
      var fth = ga * i;
      var row = Math.floor(i / perRing), col = i % perRing;
      out.push({
        fx: Math.cos(fth) * fr, fy: fy, fz: Math.sin(fth) * fr, fth: fth,
        row: row, col: col,
        latPhi: ((row + 0.8) / (rings + 0.6)) * Math.PI,
        latTh: (col / perRing) * Math.PI * 2,
        h1: ((i * 37 + 13) % 97) / 97, h2: ((i * 53 + 29) % 89) / 89, h3: ((i * 71 + 7) % 83) / 83,
        nodePhi: Math.acos(1 - (2 * ((i % 26) + 0.5)) / 26),
        nodeTh: Math.PI * (1 + Math.sqrt(5)) * (i % 26)
      });
    }
    return out;
  })();

  function rot3(x, y, z, ax, ay) {
    var ca = Math.cos(ay), sa = Math.sin(ay);
    var x1 = x * ca + z * sa, z1 = -x * sa + z * ca;
    var cb = Math.cos(ax), sb = Math.sin(ax);
    return [x1, y * cb - z1 * sb, y * sb + z1 * cb];
  }

  function orbTarget(mode, i, t) {
    var s = ORB_SEEDS[i], p, ang, rad, visible;
    if (mode === 'complete' || mode === 'stopped' || mode === 'error') {
      ang = (i / ORB_N) * Math.PI * 2 - Math.PI / 2;
      var jitter = mode === 'error' ? (((i * 3) % 5) - 2) * 0.045 : 0;
      visible = i % 3 === 0;
      rad = 1.02 + jitter;
      p = rot3(Math.cos(ang) * rad, Math.sin(ang) * rad, 0, 0.12, -0.08);
      return { x: p[0], y: p[1], z: p[2], a: visible ? (mode === 'stopped' ? 0.52 : 0.78) : 0, r: visible ? 0.78 : 0.4 };
    }
    if (mode === 'idle') {
      ang = (i / ORB_N) * Math.PI * 2;
      visible = i % 4 === 0;
      return { x: Math.cos(ang) * 0.94, y: Math.sin(ang) * 0.94, z: 0, a: visible ? 0.42 : 0, r: 0.72 };
    }
    if (mode === 'breathing') {
      var b = Math.sin(t * 1.9);
      var outer = i < 84;
      var idx = outer ? i : i - 84, cnt = outer ? 84 : 44;
      ang = (idx / cnt) * Math.PI * 2 + (outer ? t * 0.22 : -t * 0.3);
      rad = outer ? 0.98 + b * 0.07 : 0.66 - b * 0.05;
      visible = idx % 2 === 0;
      p = rot3(Math.cos(ang) * rad, Math.sin(ang) * rad, Math.sin(ang * 2) * 0.06, 0.12, Math.sin(t * 0.5) * 0.12);
      return { x: p[0], y: p[1], z: p[2], a: visible ? (outer ? 0.82 : 0.42) : 0, r: outer ? 0.74 : 0.6 };
    }
    if (mode === 'solving') {
      var lock = Math.sin(t * 0.85);
      var rowDir = s.row % 2 === 0 ? 1 : -1;
      var twist = Math.max(0, lock) * 0.55 * rowDir;
      var th = s.latTh + t * 0.42 * rowDir + twist;
      var sp = Math.sin(s.latPhi), cp = Math.cos(s.latPhi);
      p = rot3(sp * Math.cos(th), cp, sp * Math.sin(th), 0.32, t * 0.38);
      return { x: p[0], y: p[1], z: p[2], a: 0.84, r: 0.72 };
    }
    if (mode === 'searching') {
      p = rot3(s.fx, s.fy, s.fz, 0.26, t * 0.52);
      var scan = (t * 2.1) % (Math.PI * 2);
      var a0 = (Math.atan2(p[0], p[2]) + Math.PI * 2) % (Math.PI * 2);
      var diff = Math.abs(a0 - scan);
      if (diff > Math.PI) diff = Math.PI * 2 - diff;
      var beam = Math.max(0, 1 - diff / 0.52);
      return { x: p[0], y: p[1], z: p[2], a: 0.36 + beam * 0.64, r: 0.62 + beam * 0.44 };
    }
    if (mode === 'composing') {
      var c = i % 16, rw = Math.floor(i / 16);
      var u = (c / 16) * Math.PI * 2 + t * 0.42;
      var v = ((rw + 0.6) / 8.2) * Math.PI;
      var sv = Math.sin(v), cv = Math.cos(v);
      var ripple = Math.sin(u * 2 - t * 2.8 + rw * 0.65) * 0.11 * sv;
      rad = 0.98 + ripple;
      p = rot3(sv * Math.cos(u) * rad, cv * rad, sv * Math.sin(u) * rad, 0.26, t * 0.32);
      var crest = 0.5 + 0.5 * Math.sin(u * 2 - t * 2.8 + rw * 0.65);
      return { x: p[0], y: p[1], z: p[2], a: 0.32 + crest * 0.66, r: 0.62 + crest * 0.3 };
    }
    if (mode === 'working') {
      var phi0 = Math.acos(Math.max(-1, Math.min(1, s.fy)));
      var flow = t * (0.9 + 0.55 * Math.sin(phi0 * 2 - t * 1.2));
      var wth = s.fth + flow;
      var phi = Math.max(0.14, Math.min(Math.PI - 0.14, phi0 + Math.sin(t * 1.7 + s.h1 * 6.283) * 0.16));
      var wsp = Math.sin(phi), wcp = Math.cos(phi);
      rad = 0.96 + 0.06 * Math.sin(t * 2.4 + s.h2 * 6.283);
      p = rot3(wsp * Math.cos(wth) * rad, wcp * rad, wsp * Math.sin(wth) * rad, 0.24, t * 0.45);
      var pulse = 0.5 + 0.5 * Math.sin(t * 3.2 + s.h3 * 6.283);
      return { x: p[0], y: p[1], z: p[2], a: 0.34 + pulse * 0.62, r: 0.6 + pulse * 0.34 };
    }
    // connecting：26 颗星座主节点 + 102 颗外层星尘
    if (i < 26) {
      var nphi = s.nodePhi + Math.sin(t * (0.24 + s.h1 * 0.3) + s.h2 * 6.283) * 0.22;
      var nth = s.nodeTh + t * (0.28 + s.h3 * 0.26);
      p = rot3(Math.sin(nphi) * Math.cos(nth), Math.cos(nphi), Math.sin(nphi) * Math.sin(nth), 0.22, t * 0.22);
      return { x: p[0], y: p[1], z: p[2], a: 0.94, r: 0.86 };
    }
    p = rot3(s.fx * 0.96, s.fy * 0.96, s.fz * 0.96, 0.22, t * 0.26);
    return { x: p[0], y: p[1], z: p[2], a: 0.2, r: 0.52 };
  }

  function createOrb(canvas, wrap, size, colorOf) {
    var ctx = canvas.getContext('2d');
    var dpr = Math.min(3, Math.max(2, window.devicePixelRatio || 2));
    canvas.width = Math.round(size * dpr);
    canvas.height = Math.round(size * dpr);
    var st = {
      mode: 'idle', isAnimated: false, t: 1.2,
      tiltX: 0, tiltY: 0, targetX: 0, targetY: 0,
      particles: [], channels: { edge: 0, check: 0, stop: 0, err: 0 }
    };
    for (var i = 0; i < ORB_N; i++) st.particles.push(orbTarget('idle', i, 1.2));
    var rafId = 0, lastMs = 0, paused = false;
    var mono = [244, 244, 246];

    function rgba(a) {
      return 'rgba(' + mono[0] + ',' + mono[1] + ',' + mono[2] + ',' + Math.max(0, Math.min(1, a)).toFixed(3) + ')';
    }

    function draw() {
      var cx = size / 2, cy = size / 2, R = size * 0.39, fov = 3.4, unit = size / 44;
      ctx.save();
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, size, size);
      var projected = st.particles.map(function (p, i) {
        var r3 = (st.tiltX || st.tiltY) ? rot3(p.x, p.y, p.z, st.tiltX, st.tiltY) : [p.x, p.y, p.z];
        var sc = fov / (fov - r3[2]);
        return { sx: cx + r3[0] * R * sc, sy: cy + r3[1] * R * sc, z: r3[2], s: sc, d: (r3[2] + 1) * 0.5, a: p.a, r: p.r, i: i };
      });
      if (st.channels.edge > 0.01) {
        ctx.lineWidth = Math.max(0.55, unit * 0.6);
        var active = [];
        for (var a = 0; a < 26; a++) {
          var a0 = st.particles[a], pa = projected[a];
          for (var b = a + 1; b < 26; b++) {
            var b0 = st.particles[b];
            var dist = Math.hypot(a0.x - b0.x, a0.y - b0.y, a0.z - b0.z);
            if (dist < 0.95) {
              var pb = projected[b];
              var fade = (1 - dist / 0.95) * (0.2 + 0.8 * ((pa.d + pb.d) * 0.5)) * st.channels.edge;
              ctx.strokeStyle = rgba(fade * 0.46);
              ctx.beginPath(); ctx.moveTo(pa.sx, pa.sy); ctx.lineTo(pb.sx, pb.sy); ctx.stroke();
              if (active.length < 4 && fade > 0.22) active.push([pa, pb]);
            }
          }
        }
        for (var k = 0; k < active.length; k++) {
          var e = active[k], u = (st.t * 0.85 + k * 0.33) % 1;
          ctx.fillStyle = rgba(0.9 * st.channels.edge);
          ctx.beginPath();
          ctx.arc(e[0].sx + (e[1].sx - e[0].sx) * u, e[0].sy + (e[1].sy - e[0].sy) * u, Math.max(0.75, unit * 0.95), 0, Math.PI * 2);
          ctx.fill();
        }
      }
      projected.sort(function (x, y) { return x.z - y.z; });
      for (var n = 0; n < projected.length; n++) {
        var q = projected[n];
        if (q.a < 0.015) continue;
        ctx.fillStyle = rgba(q.a * (0.16 + 0.84 * Math.pow(q.d, 1.15)) * 0.94);
        ctx.beginPath();
        ctx.arc(q.sx, q.sy, Math.max(0.45, q.r * unit * q.s), 0, Math.PI * 2);
        ctx.fill();
      }
      // 终态中心符号交叉淡入：对勾 / 圆角方块（已停止）/ 感叹号
      var ch = st.channels;
      if (ch.check > 0.02 || ch.stop > 0.02 || ch.err > 0.02) {
        ctx.save();
        ctx.lineCap = 'round'; ctx.lineJoin = 'round';
        ctx.lineWidth = Math.max(1.65, size * 0.042);
        if (ch.check > 0.02) {
          ctx.strokeStyle = rgba(0.88 * ch.check);
          ctx.beginPath();
          ctx.moveTo(cx - size * 0.12, cy + size * 0.01);
          ctx.lineTo(cx - size * 0.03, cy + size * 0.10);
          ctx.lineTo(cx + size * 0.13, cy - size * 0.09);
          ctx.stroke();
        }
        if (ch.stop > 0.02) {
          var sq = size * 0.2, rr = size * 0.05, x0 = cx - sq / 2, y0 = cy - sq / 2;
          ctx.fillStyle = rgba(0.7 * ch.stop);
          ctx.beginPath();
          ctx.moveTo(x0 + rr, y0);
          ctx.arcTo(x0 + sq, y0, x0 + sq, y0 + sq, rr);
          ctx.arcTo(x0 + sq, y0 + sq, x0, y0 + sq, rr);
          ctx.arcTo(x0, y0 + sq, x0, y0, rr);
          ctx.arcTo(x0, y0, x0 + sq, y0, rr);
          ctx.closePath();
          ctx.fill();
        }
        if (ch.err > 0.02) {
          ctx.strokeStyle = rgba(0.88 * ch.err);
          ctx.fillStyle = rgba(0.88 * ch.err);
          ctx.beginPath(); ctx.moveTo(cx, cy - size * 0.12); ctx.lineTo(cx, cy + size * 0.03); ctx.stroke();
          ctx.beginPath(); ctx.arc(cx, cy + size * 0.11, Math.max(1.1, size * 0.026), 0, Math.PI * 2); ctx.fill();
        }
        ctx.restore();
      }
      ctx.restore();
    }

    function targets() {
      return {
        edge: st.mode === 'connecting' ? 1 : 0,
        check: st.mode === 'complete' ? 1 : 0,
        stop: st.mode === 'stopped' ? 1 : 0,
        err: st.mode === 'error' ? 1 : 0
      };
    }

    function step(now) {
      rafId = 0;
      if (paused) { lastMs = 0; return; }
      var dt = lastMs ? Math.min(0.05, Math.max(0.001, (now - lastMs) / 1000)) : 0.016;
      lastMs = now;
      if (st.isAnimated) st.t += dt;
      var k = 1 - Math.exp(-dt * 6.2);
      st.tiltX += (st.targetX - st.tiltX) * Math.min(1, dt * 10);
      st.tiltY += (st.targetY - st.tiltY) * Math.min(1, dt * 10);
      var maxDelta = 0;
      for (var i = 0; i < ORB_N; i++) {
        var p = st.particles[i], tg = orbTarget(st.mode, i, st.t);
        var dx = tg.x - p.x, dy = tg.y - p.y, dz = tg.z - p.z, da = tg.a - p.a, dr = tg.r - p.r;
        p.x += dx * k; p.y += dy * k; p.z += dz * k; p.a += da * k; p.r += dr * k;
        maxDelta = Math.max(maxDelta, Math.abs(dx) + Math.abs(dy) + Math.abs(dz) + Math.abs(da));
      }
      var tg2 = targets();
      for (var key in tg2) {
        var d2 = tg2[key] - st.channels[key];
        st.channels[key] += d2 * k;
        maxDelta = Math.max(maxDelta, Math.abs(d2));
      }
      draw();
      // ★ 终态收敛 → 退出 rAF，零 CPU
      if (!st.isAnimated && maxDelta < 0.004 && Math.abs(st.tiltX) < 0.002 && Math.abs(st.tiltY) < 0.002) { lastMs = 0; return; }
      rafId = requestAnimationFrame(step);
    }

    function wake() {
      if (paused) return;
      if (reducedMotion) { snap(); return; }
      if (!rafId) rafId = requestAnimationFrame(step);
    }

    /** 减少动效：直接落到目标形态画一帧，不做连续动画。 */
    function snap() {
      for (var i = 0; i < ORB_N; i++) st.particles[i] = orbTarget(st.mode, i, st.t);
      st.channels = targets();
      draw();
    }

    wrap.addEventListener('pointermove', function (e) {
      if (!st.isAnimated || reducedMotion) return;
      var r = wrap.getBoundingClientRect();
      st.targetY = (((e.clientX - r.left) / r.width) * 2 - 1) * 0.28;
      st.targetX = -(((e.clientY - r.top) / r.height) * 2 - 1) * 0.28;
      wake();
    });
    wrap.addEventListener('pointerleave', function () { st.targetX = 0; st.targetY = 0; wake(); });

    function refreshColor() {
      var raw = String(colorOf() || '').split(',').map(function (x) { return parseInt(x, 10); });
      if (raw.length === 3 && raw.every(function (x) { return x >= 0 && x <= 255; })) mono = raw;
    }
    refreshColor();
    draw();

    return {
      setMode: function (mode) {
        if (mode === st.mode) return;
        st.mode = mode;
        st.isAnimated = ANIMATED.indexOf(mode) >= 0;
        if (!st.isAnimated) { st.targetX = 0; st.targetY = 0; }
        wake();
      },
      setPaused: function (v) {
        paused = !!v;
        if (paused) { if (rafId) cancelAnimationFrame(rafId); rafId = 0; lastMs = 0; }
        else wake();
      },
      recolor: function () { refreshColor(); draw(); },
      isRunning: function () { return rafId !== 0; }
    };
  }

  /* ==========================================================================
   * B. 侧栏 DOM
   * ========================================================================== */
  var ICON = {
    pin: '<svg class="ov-pin-svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 17v5"></path><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"></path></svg>',
    more: '<svg width="14" height="14" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><circle cx="12" cy="5" r="1.6"></circle><circle cx="12" cy="12" r="1.6"></circle><circle cx="12" cy="19" r="1.6"></circle></svg>',
    chev: '<svg class="pt-ov-chev" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="9 6 15 12 9 18"></polyline></svg>',
    dash: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><line x1="4" y1="21" x2="4" y2="14"></line><line x1="4" y1="10" x2="4" y2="3"></line><line x1="12" y1="21" x2="12" y2="12"></line><line x1="12" y1="8" x2="12" y2="3"></line><line x1="20" y1="21" x2="20" y2="16"></line><line x1="20" y1="12" x2="20" y2="3"></line><line x1="2" y1="14" x2="6" y2="14"></line><line x1="10" y1="8" x2="14" y2="8"></line><line x1="18" y1="16" x2="22" y2="16"></line></svg>',
    list: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><line x1="8" y1="6" x2="21" y2="6"></line><line x1="8" y1="12" x2="21" y2="12"></line><line x1="8" y1="18" x2="21" y2="18"></line><circle cx="4" cy="6" r="1"></circle><circle cx="4" cy="12" r="1"></circle><circle cx="4" cy="18" r="1"></circle></svg>',
    price: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M4 2v20l2-1 2 1 2-1 2 1 2-1 2 1 2-1 2 1V2l-2 1-2-1-2 1-2-1-2 1-2-1-2 1Z"></path><path d="M8 7h8M8 11h8M8 15h5"></path></svg>',
    gear: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"></circle><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06A1.65 1.65 0 0 0 4.68 15a1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06A1.65 1.65 0 0 0 9 4.68a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06A1.65 1.65 0 0 0 19.4 9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"></path></svg>'
  };

  // ★ 导航行文案两端统一（原生端侧栏同四行）：仪表盘 → 概览页签；请求事件 / 价格 → 对应页签；设置 → /settings
  var NAV = [
    { tab: 'overview', label: '仪表盘', icon: 'dash', title: '打开 Powertools 仪表盘' },
    { tab: 'requests', label: '请求事件', icon: 'list' },
    { tab: 'pricing', label: '价格', icon: 'price' },
    { href: '/settings', label: '设置', icon: 'gear', chev: true }
  ];

  var SUB_LABEL = { running: '运行中', done: '已完成', stopped: '已停止', error: '出错' };

  function section(key, title, expanded) {
    return '<section class="pt-ov-sec" data-section="' + key + '">'
      + '<button type="button" class="pt-ov-toggle" aria-expanded="' + (expanded ? 'true' : 'false') + '">'
      + '<span class="pt-ov-title">' + title + '</span><span class="pt-ov-badge" data-badge>0</span>' + ICON.chev + '</button>'
      + '<div data-body' + (expanded ? '' : ' hidden') + '></div></section>';
  }

  function buildDom(root) {
    var secState = {};
    try { secState = JSON.parse(lsGet(LS_SECS) || '{}') || {}; } catch (e) { secState = {}; }
    var open = function (k, d) { return secState[k] === undefined ? d : !!secState[k]; };
    root.innerHTML =
      '<button type="button" class="ov-launcher" aria-expanded="false" aria-controls="as-ov-panel" title="概览：任务进度与额度（点按展开）">'
      + '<span class="ov-launcher-dot" data-tone="idle"></span><span>概览</span><span class="ov-launcher-sub"></span></button>'
      + '<aside class="ov-panel" id="as-ov-panel" aria-label="概览" hidden>'
      + '<header class="ov-topbar"><span class="ov-topbar-title">概览</span><div class="ov-topbar-actions">'
      + '<button type="button" class="ov-icon-btn" data-act="pin" aria-pressed="false" title="固定概览面板">' + ICON.pin + '</button>'
      + '<button type="button" class="ov-icon-btn" data-act="more" aria-haspopup="menu" aria-expanded="false" title="更多" aria-label="更多">' + ICON.more + '</button>'
      + '<div class="ov-menu" role="menu" hidden>'
      + '<button type="button" role="menuitem" data-act="newtab">在新标签页打开 Powertools</button>'
      + '<button type="button" role="menuitem" data-act="collapse">收起概览</button>'
      + '</div></div></header>'
      + '<div class="ov-scroll">'
      + '<nav class="ov-nav" aria-label="概览快捷导航">' + NAV.map(function (n) {
        var href = n.href || ('/powertools#' + n.tab);
        return '<a class="ov-nav-row" href="' + href + '"' + (n.tab ? ' data-tab="' + n.tab + '"' : '') + (n.title ? ' title="' + n.title + '"' : '') + '>'
          + '<span class="ov-nav-icon">' + ICON[n.icon] + '</span><span class="ov-nav-label">' + n.label + '</span>'
          + (n.chev ? '<svg class="ov-nav-chev" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 6 15 12 9 18"></polyline></svg>' : '')
          + '</a>';
      }).join('') + '</nav>'
      + section('subagents', '子智能体', open('subagents', false))
      + section('background', '后台任务', open('background', false))
      + section('progress', '任务进度', open('progress', true))
      + section('quota', '当前额度', open('quota', true))
      + '<div class="ov-offline" hidden></div>'
      + '</div></aside>';

    var progBody = root.querySelector('[data-section="progress"] [data-body]');
    progBody.className = 'pt-ov-body';
    var pips = '';
    for (var i = 0; i < 20; i++) pips += '<span class="pt-dot-progress-pip" data-filled="false"></span>';
    progBody.innerHTML =
      '<div class="pt-progress-top"><div class="pt-progress-header">'
      + '<div class="pt-progress-orb" role="img" aria-label="任务进度 待命"><canvas></canvas></div>'
      + '<div class="pt-progress-heading"><div class="pt-progress-title">待命</div><div class="pt-progress-sub" hidden></div></div>'
      + '<span class="pt-progress-pct" hidden></span></div>'
      + '<div class="pt-dot-progress" data-state="running" hidden><span class="pt-dot-progress-fill" style="width:0%"><span class="pt-dot-progress-edge"></span></span>'
      + '<span class="pt-dot-progress-dots">' + pips + '</span></div></div>'
      + '<div class="pt-trail"></div>'
      + '<div class="pt-progress-foot"><span data-foot="tools">工具调用 0</span><span data-foot="elapsed"></span></div>';
    root.querySelector('[data-section="quota"] [data-body]').className = 'pt-ov-quota-body';
    root.querySelector('[data-section="subagents"] [data-body]').className = 'ov-sub-list';
    root.querySelector('[data-section="background"] [data-body]').className = 'ov-sub-list';

    root.querySelectorAll('.pt-ov-sec').forEach(function (sec) {
      var btn = sec.querySelector('.pt-ov-toggle');
      var body = sec.querySelector('[data-body]');
      btn.addEventListener('click', function () {
        var next = btn.getAttribute('aria-expanded') !== 'true';
        btn.setAttribute('aria-expanded', String(next));
        body.hidden = !next;
        secState[sec.getAttribute('data-section')] = next;
        lsSet(LS_SECS, JSON.stringify(secState));
      });
    });
  }

  /* ==========================================================================
   * C. 组件
   * ========================================================================== */
  var mounted = null;

  function mount(opts) {
    if (mounted) return mounted;
    opts = opts || {};
    var root = document.createElement('div');
    root.className = 'onyx ov-root';
    buildDom(root);
    (opts.container || document.body).appendChild(root);

    var launcher = root.querySelector('.ov-launcher');
    var panel = root.querySelector('.ov-panel');
    var pinBtn = root.querySelector('[data-act="pin"]');
    var moreBtn = root.querySelector('[data-act="more"]');
    var menu = root.querySelector('.ov-menu');
    var orbWrap = root.querySelector('.pt-progress-orb');
    var orb = createOrb(orbWrap.querySelector('canvas'), orbWrap, 40, function () {
      return getComputedStyle(root).getPropertyValue('--pt-orb-rgb');
    });

    var state = {
      open: false,
      pinned: lsGet(LS_PIN) === '1',
      data: null,
      receivedAt: 0,
      timer: 0,
      tick: 0,
      inflight: false,
      failures: 0,
      lastFocus: null
    };

    function syncOrbPause() { orb.setPaused(!state.open || document.visibilityState === 'hidden'); }

    // ★ 告诉挂载页「面板开着、有多宽」：<html data-ov-open> + --ov-panel-w。
    //   星系页的 HMM 联想浮层和面板默认停在同一个角，靠它把浮层让到面板左边，两个都看得见。
    var docEl = document.documentElement;
    function publishDock() {
      if (state.open) {
        docEl.setAttribute('data-ov-open', '');
        if (panel.offsetWidth) docEl.style.setProperty('--ov-panel-w', panel.offsetWidth + 'px');
      } else docEl.removeAttribute('data-ov-open');
    }
    try { new ResizeObserver(function () { if (state.open) publishDock(); }).observe(panel); } catch (e) { /* 老浏览器：用默认 320px */ }

    function setOpen(next, persist) {
      state.open = !!next;
      panel.hidden = !state.open;
      publishDock();
      launcher.setAttribute('aria-expanded', String(state.open));
      if (!state.open) { menu.hidden = true; moreBtn.setAttribute('aria-expanded', 'false'); }
      if (persist !== false) lsSet(LS_OPEN, state.open ? '1' : '0');
      syncOrbPause();
      if (state.open) {
        render();
        // 收起时是 5 秒一轮：展开的那一刻手里的数据可能是几秒前的，回合进行中就立刻补一轮
        if (state.data && state.data.active && Date.now() - state.receivedAt > 1000) poll();
      } else tickLauncher();
    }

    function setPinned(v) {
      state.pinned = !!v;
      pinBtn.setAttribute('aria-pressed', String(state.pinned));
      pinBtn.title = state.pinned ? '取消固定（点外面会收起）' : '固定概览面板';
      var svg = pinBtn.querySelector('svg');
      svg.setAttribute('fill', state.pinned ? 'currentColor' : 'none');
      svg.setAttribute('stroke-width', state.pinned ? '1.2' : '1.5');
      lsSet(LS_PIN, state.pinned ? '1' : '0');
    }

    launcher.addEventListener('click', function () { setOpen(!state.open); });
    pinBtn.addEventListener('click', function () { setPinned(!state.pinned); if (state.pinned) setOpen(true); });
    moreBtn.addEventListener('click', function (e) {
      e.stopPropagation();
      menu.hidden = !menu.hidden;
      moreBtn.setAttribute('aria-expanded', String(!menu.hidden));
    });
    menu.addEventListener('click', function (e) {
      var act = e.target.closest('[data-act]');
      if (!act) return;
      menu.hidden = true;
      moreBtn.setAttribute('aria-expanded', 'false');
      if (act.getAttribute('data-act') === 'newtab') window.open('/powertools', '_blank', 'noopener');
      if (act.getAttribute('data-act') === 'collapse') { setPinned(false); setOpen(false); launcher.focus(); }
    });
    // 没固定时：点面板外面 / Esc 收起
    document.addEventListener('pointerdown', function (e) {
      if (!state.open || root.contains(e.target)) return;
      if (!menu.hidden) { menu.hidden = true; moreBtn.setAttribute('aria-expanded', 'false'); }
      if (!state.pinned && !overlay.el) setOpen(false);
    });
    document.addEventListener('keydown', function (e) {
      if (e.key !== 'Escape') return;
      if (overlay.el) { closeDashboard(); return; }
      if (state.open && !state.pinned) { setOpen(false); launcher.focus(); }
    });
    root.querySelector('.ov-nav').addEventListener('click', function (e) {
      var row = e.target.closest('.ov-nav-row');
      if (!row || !row.getAttribute('data-tab')) return;
      if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return; // 修饰键：照普通链接在新标签打开
      e.preventDefault();
      openDashboard(row.getAttribute('data-tab'));
    });

    // —— 仪表盘浮窗 ——
    var overlay = { el: null, frame: null };
    function openDashboard(tab) {
      tab = tab || 'overview';
      if (overlay.el) {
        try { overlay.frame.contentWindow.location.hash = tab; } catch (e) { /* 同源，不该失败 */ }
        return;
      }
      state.lastFocus = document.activeElement;
      var back = document.createElement('div');
      back.className = 'ov-dash-backdrop';
      back.setAttribute('role', 'dialog');
      back.setAttribute('aria-modal', 'true');
      back.setAttribute('aria-label', 'Powertools 仪表盘');
      back.innerHTML = '<div class="ov-dash-frame"><iframe title="Powertools 仪表盘" src="/powertools?embed=1#' + encodeURIComponent(tab) + '"></iframe></div>';
      back.addEventListener('pointerdown', function (e) { if (e.target === back) closeDashboard(); });
      root.appendChild(back);
      overlay.el = back;
      overlay.frame = back.querySelector('iframe');
      overlay.frame.addEventListener('load', function () { try { overlay.frame.focus(); } catch (e) { /* ignore */ } });
    }
    function closeDashboard() {
      if (!overlay.el) return;
      overlay.el.remove();
      overlay.el = null;
      overlay.frame = null;
      if (state.lastFocus && state.lastFocus.focus) { try { state.lastFocus.focus(); } catch (e) { /* ignore */ } }
    }
    window.addEventListener('message', function (e) {
      if (e.origin !== location.origin || !e.data || e.data.type !== 'powertools:close') return;
      closeDashboard();
    });

    // —— 渲染 ——
    var LAUNCH_TONE = { complete: 'ok', error: 'error', breathing: 'warn', stopped: 'idle', idle: 'idle' };

    function badge(sec, text, tone) {
      var b = root.querySelector('[data-section="' + sec + '"] [data-badge]');
      b.textContent = text;
      if (tone) b.setAttribute('data-tone', tone);
      else b.removeAttribute('data-tone');
    }

    function liveElapsed(task) {
      if (!task) return 0;
      var extra = task.status === 'running' ? Date.now() - state.receivedAt : 0;
      return (task.elapsedMs || 0) + Math.max(0, extra);
    }

    function renderLauncher(d) {
      var dot = launcher.querySelector('.ov-launcher-dot');
      var sub = launcher.querySelector('.ov-launcher-sub');
      if (!d) { dot.setAttribute('data-tone', 'idle'); sub.textContent = ''; return; }
      var m = d.orb.mode;
      dot.setAttribute('data-tone', ANIMATED.indexOf(m) >= 0 && m !== 'breathing' ? 'run' : (LAUNCH_TONE[m] || 'idle'));
      var t = d.task;
      sub.textContent = !t ? '' : t.status === 'running' ? (t.headline || '') + ' ' + clock(liveElapsed(t)) : (t.headline || d.orb.label || '');
      launcher.title = '概览：' + (t ? (t.headline || '') + (t.title ? ' · ' + t.title : '') : '待命');
    }

    function renderProgress(d) {
      var t = d && d.task;
      var mode = d ? d.orb.mode : 'idle';
      orb.setMode(mode);
      orbWrap.setAttribute('aria-label', '任务进度 ' + ((d && d.orb.label) || '待命'));
      var titleEl = root.querySelector('.pt-progress-title');
      var subEl = root.querySelector('.pt-progress-sub');
      var pctEl = root.querySelector('.pt-progress-pct');
      var bar = root.querySelector('.pt-dot-progress');
      var headline = t ? t.headline : '待命';
      if (t && t.status === 'running' && (mode === 'solving' || mode === 'composing' || mode === 'connecting') && d.orb.since) {
        headline += ' (' + Math.max(0, Math.round((d.generatedAt - d.orb.since + Date.now() - state.receivedAt) / 1000)) + 's)';
      }
      titleEl.textContent = headline;
      titleEl.title = headline;
      if (mode === 'breathing') titleEl.setAttribute('data-phase', 'warning');
      else if (mode === 'error') titleEl.setAttribute('data-phase', 'error');
      else titleEl.removeAttribute('data-phase');
      var subText = t && t.status !== 'idle' ? (t.detail || t.title || '') : '还没有正在进行的任务';
      subEl.textContent = subText;
      subEl.title = subText;
      subEl.hidden = !subText;

      var prog = t && t.progress;
      if (prog && prog.total) {
        var pct = Math.round(prog.pct * 100);
        pctEl.hidden = false;
        pctEl.textContent = pct + '%';
        bar.hidden = false;
        bar.setAttribute('data-state', mode === 'error' ? 'error' : mode === 'breathing' ? 'warning' : 'running');
        var fill = bar.querySelector('.pt-dot-progress-fill');
        fill.style.width = pct + '%';
        if (pct >= 100) fill.setAttribute('data-full', 'true'); else fill.removeAttribute('data-full');
        bar.querySelector('.pt-dot-progress-edge').hidden = pct >= 100;
        bar.querySelectorAll('.pt-dot-progress-pip').forEach(function (pip, idx) {
          pip.setAttribute('data-filled', String(pct >= 100 || (pct > 0 && ((idx + 0.5) / 20) * 100 <= pct)));
        });
        bar.title = '待办 ' + prog.done + ' / ' + prog.total + (prog.current ? ' · 正在：' + prog.current : '');
      } else {
        pctEl.hidden = true;
        bar.hidden = true;
      }

      // 徽章：有待办给 完成/总数；否则给步数
      if (mode === 'breathing') badge('progress', '等待确认', 'warning');
      else if (mode === 'error') badge('progress', '错误', 'critical');
      else if (prog && prog.total) badge('progress', prog.done + '/' + prog.total, t.status === 'running' ? 'active' : null);
      else badge('progress', String(t ? t.steps || 0 : 0), t && t.status === 'running' ? 'active' : null);

      var trail = root.querySelector('.pt-trail');
      var items = (d && d.timeline) || [];
      var shown = items.slice(-6);
      var STATUS = { ok: 'complete', running: 'running', error: 'error', aborted: 'aborted' };
      trail.innerHTML = (items.length > shown.length ? '<div class="pt-trail-more">更早的 ' + (items.length - shown.length) + ' 步已折叠</div>' : '')
        + shown.map(function (e) {
          var dur = e.status === 'running' ? (secs(e.durationMs + (Date.now() - state.receivedAt)) || '执行中') : secs(e.durationMs);
          var label = esc(e.name) + (e.detail ? '<small>' + esc(e.detail) + '</small>' : '');
          return '<div class="pt-trail-node" data-status="' + (STATUS[e.status] || 'aborted') + '" title="' + esc(e.name + (e.detail ? ' · ' + e.detail : '')) + '">'
            + '<span class="pt-trail-dot-wrap" aria-hidden="true"><span class="pt-trail-dot"></span></span>'
            + '<span class="pt-trail-label">' + label + '</span><span class="pt-trail-dur">' + esc(dur) + '</span></div>';
        }).join('');
      // 待命（本进程里这个会话还没有回合）时脚标没有意义，整行收起
      root.querySelector('.pt-progress-foot').hidden = !t || t.status === 'idle';
      root.querySelector('[data-foot="tools"]').textContent = '工具调用 ' + (t ? t.toolCalls || 0 : 0);
      root.querySelector('[data-foot="elapsed"]').textContent = t && t.startedAt ? '用时 ' + clock(liveElapsed(t)) : '';
    }

    function renderList(sec, items, kind) {
      var body = root.querySelector('[data-section="' + sec + '"] [data-body]');
      var running = items.filter(function (x) { return x.status === 'running'; }).length;
      badge(sec, String(items.length), running ? 'active' : null);
      if (!items.length) {
        body.innerHTML = '<div class="ov-sub-empty">' + (kind === 'sub' ? '这个会话没有派出子代理。' : '没有后台任务。') + '</div>';
        return;
      }
      body.innerHTML = items.map(function (x) {
        var tone = x.status === 'running' ? 'run' : x.status === 'error' ? 'error' : '';
        var meta = x.status === 'running' ? clock(x.elapsedMs) : (SUB_LABEL[x.status] || x.status);
        return '<div class="ov-sub-item" title="' + esc(x.title) + '"><span class="ov-sub-name">' + esc(x.title) + '</span>'
          + '<span class="ov-sub-meta"' + (tone ? ' data-tone="' + tone + '"' : '') + '>' + esc(meta) + '</span></div>';
      }).join('');
    }

    function renderQuotas(d) {
      var body = root.querySelector('[data-section="quota"] [data-body]');
      var quotas = (d && d.quotas) || [];
      badge('quota', String(quotas.length), quotas.some(function (q) { return q.level === 'error'; }) ? 'critical'
        : quotas.some(function (q) { return q.level === 'warn'; }) ? 'warning' : null);
      var groups = [];
      var byName = {};
      quotas.forEach(function (q) {
        var g = q.group || q.label;
        if (!byName[g]) { byName[g] = []; groups.push(g); }
        byName[g].push(q);
      });
      var WIN = { context: '占用', cache: '命中' };
      var TIP = { context: '上下文占用', cache: '前缀缓存命中', spend5h: '近 5 小时花费', spendWeek: '本周花费' };
      body.innerHTML = groups.map(function (g) {
        return '<div class="pt-ov-quota-row"><span class="pt-quota-name">' + esc(g) + '</span><span class="pt-ov-quota-pills">'
          + byName[g].map(function (q) {
            var tone = q.level === 'error' ? 'critical' : q.level === 'warn' ? 'warning' : 'ok';
            var tip = (TIP[q.key] || (q.label + (q.window ? ' · ' + q.window : ''))) + '：' + q.display
              + (q.key === 'context' && q.used != null ? '（' + q.used + (q.limit ? ' / ' + q.limit : '') + ' token' + (q.model ? ' · ' + q.model : '') + '）' : '')
              + (q.key === 'context' && q.limit == null && q.used != null ? ' · 上下文窗口未知' : '')
              + (q.unpriced ? ' · 另有 ' + q.unpriced + ' 次请求未定价' : '');
            return '<span class="pt-ov-qpill" data-tone="' + tone + '" title="' + esc(tip) + '">'
              + '<span class="pt-ov-qpill-win">' + esc(q.window || WIN[q.key] || '') + '</span>'
              + '<span class="pt-ov-qpill-val">' + esc(q.display) + '</span>'
              + (q.pct != null ? '<span class="pt-ov-qpill-bar" style="width:' + Math.round(Math.max(0, Math.min(1, q.pct)) * 100) + '%"></span>' : '')
              + '</span>';
          }).join('') + '</span></div>';
      }).join('');
    }

    // 面板收起、回合进行中：入口按钮上的用时每秒本地走一跳（只改文字，不发请求）
    function tickLauncher() {
      clearTimeout(state.tick);
      state.tick = 0;
      if (state.open || document.visibilityState === 'hidden' || !state.data || !state.data.active) return;
      state.tick = setTimeout(function () { renderLauncher(state.data); tickLauncher(); }, 1000);
    }

    function render() {
      var d = state.data;
      renderLauncher(d);
      if (!state.open) {
        if (d) orb.setMode(d.orb.mode);
        tickLauncher();
        return;
      }
      renderProgress(d);
      renderList('subagents', (d && d.subagents) || [], 'sub');
      renderList('background', (d && d.background) || [], 'bg');
      renderQuotas(d);
      var off = root.querySelector('.ov-offline');
      off.hidden = state.failures < 2;
      off.textContent = state.failures >= 2 ? '暂时连不上内核，显示的是上一次的数据。' : '';
    }

    // —— 轮询：面板展开时回合进行中 1 秒、空闲 5 秒；面板收起（只剩入口按钮）一律 5 秒，
    //    与原生端细栏模式同频；页面隐藏时暂停 ——
    function nextDelay(d) {
      var p = (d && d.polling) || {};
      var idle = p.idleMs || 5000;
      return state.open && d && d.active ? (p.activeMs || 1000) : idle;
    }
    function schedule(ms) {
      clearTimeout(state.timer);
      if (document.visibilityState === 'hidden') return;
      state.timer = setTimeout(poll, ms);
    }
    function poll() {
      if (state.inflight) return;
      state.inflight = true;
      var sid = typeof opts.sessionId === 'function' ? opts.sessionId() : opts.sessionId;
      var url = '/api/powertools/live' + (sid ? '?sessionId=' + encodeURIComponent(sid) : '');
      var headers = { Accept: 'application/json' };
      var tok = window.__SOUL_TOKEN;
      if (typeof tok === 'string' && tok) headers['X-Soul-Token'] = tok;
      // ★ 内核卡住时请求可能一直不回：10 秒掐断，按失败走 5 秒后重试 —— 否则 inflight 永远是 true，轮询就停了
      var ctrl = typeof AbortController === 'function' ? new AbortController() : null;
      var killer = ctrl ? setTimeout(function () { ctrl.abort(); }, 10000) : 0;
      fetch(url, { headers: headers, cache: 'no-store', signal: ctrl ? ctrl.signal : undefined })
        .then(function (r) { if (!r.ok) throw new Error('HTTP ' + r.status); return r.json(); })
        .then(function (d) {
          state.data = d;
          state.receivedAt = Date.now();
          state.failures = 0;
          render();
          schedule(nextDelay(d));
        })
        .catch(function () {
          state.failures++;
          render();
          schedule(5000);
        })
        .then(function () { clearTimeout(killer); state.inflight = false; });
    }
    document.addEventListener('visibilitychange', function () {
      syncOrbPause();
      if (document.visibilityState === 'hidden') { clearTimeout(state.timer); clearTimeout(state.tick); state.tick = 0; }
      else poll();
    });
    // 主题切换（shell.js 改 html[data-theme]）→ 粒子换色
    try {
      new MutationObserver(function () { orb.recolor(); }).observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme', 'class'] });
    } catch (e) { /* ignore */ }

    setPinned(state.pinned);
    var startOpen = opts.defaultOpen !== undefined ? !!opts.defaultOpen : (state.pinned && lsGet(LS_OPEN) !== '0');
    setOpen(startOpen, false);
    poll();

    mounted = {
      root: root,
      open: function () { setOpen(true); },
      close: function () { setOpen(false); },
      toggle: function () { setOpen(!state.open); },
      openDashboard: openDashboard,
      refresh: poll,
      get data() { return state.data; }
    };
    return mounted;
  }

  window.AgentSoulOverview = {
    mount: mount,
    openDashboard: function (tab) { return (mounted || mount()).openDashboard(tab); },
    createOrb: createOrb
  };

  var me = document.currentScript;
  if (me && me.hasAttribute('data-autostart')) {
    var start = function () { mount({}); };
    if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start, { once: true });
    else start();
  }
})();
