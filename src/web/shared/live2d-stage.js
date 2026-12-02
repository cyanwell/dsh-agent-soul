/**
 * AgentSoul v4 Self-Developed 2.5D Live2D Mesh Deformation & Stage Engine
 * ----------------------------------------------------------------------------
 * Zero heavy external dependencies, 60fps Canvas 2D 36-strip elastic skeletal
 * mesh deformation + 4-expression pixel-aligned compositing + 6-dimension
 * one-shot cinematic camera choreography + Cubism .model3.json adapter hook.
 *
 * External Cubism Adapter Protocol:
 *   If window.AgentSoulLive2DAdapter?.mount(canvas, avatar, hooks) is present
 *   and avatar.kind === 'cubism-model3', rendering delegates seamlessly while
 *   forwarding focusDimension / setMood / setPointer / setStatus / pause / resume.
 */

const STRIPS = 36;

const DEFAULT_RIG = Object.freeze({
  headPivotY: 0.31,
  neckY: 0.34,
  shoulderY: 0.43,
  waistY: 0.62,
  eyeY: 0.215,
  eyeLeftX: 0.44,
  eyeRightX: 0.56,
  mouthY: 0.275,
  breathAmp: 0.016,
  swayAmp: 0.014,
  hairWaveAmp: 0.012,
});

const STATUS_RGB = Object.freeze({
  ok: [61, 217, 179],       // #3DD9B3
  warn: [245, 184, 65],     // #F5B841
  bad: [248, 113, 113],     // #F87171
  busy: [167, 139, 250],    // #A78BFA
  info: [118, 169, 250],    // #76A9FA
});

// One-shot cinematic camera presets shared with the 6 galaxy arms
const DIM_CAMERA = Object.freeze({
  overview:   { x: -0.075, y: 0.02,  scale: 1.00, tilt: 0.00,  rgb: [118, 169, 250], ringSpeed: 0.35 },
  echo:       { x: -0.135, y: 0.01,  scale: 1.06, tilt: -0.02, rgb: [118, 169, 250], ringSpeed: 0.85 },
  vital:      { x: -0.085, y: 0.145, scale: 1.24, tilt: 0.00,  rgb: [61, 217, 179],  ringSpeed: 0.55 },
  capability: { x: -0.045, y: 0.02,  scale: 1.04, tilt: 0.02,  rgb: [167, 139, 250], ringSpeed: 0.62 },
  archive:    { x: -0.105, y: 0.045, scale: 1.08, tilt: -0.01, rgb: [196, 212, 255], ringSpeed: 0.28 },
  ops:        { x: -0.105, y: 0.015, scale: 1.05, tilt: 0.01,  rgb: [61, 217, 179],  ringSpeed: 0.72 },
  events:     { x: -0.130, y: 0.02,  scale: 1.06, tilt: 0.015, rgb: [167, 139, 250], ringSpeed: 0.78 },
});

function clamp(v, lo, hi) {
  return v < lo ? lo : v > hi ? hi : v;
}

function lerp(a, b, k) {
  return a + (b - a) * k;
}

function smoothstep(edge0, edge1, x) {
  const denom = edge1 - edge0;
  if (Math.abs(denom) < 1e-6) return x >= edge1 ? 1 : 0;
  const t = clamp((x - edge0) / denom, 0, 1);
  return t * t * (3 - 2 * t);
}

function rgba(rgb, a) {
  return `rgba(${Math.round(rgb[0])},${Math.round(rgb[1])},${Math.round(rgb[2])},${clamp(a, 0, 1).toFixed(3)})`;
}

function normalizeDimId(dimId) {
  if (!dimId) return 'overview';
  const k = String(dimId).toLowerCase();
  if (k === 'cap' || k === 'capability') return 'capability';
  if (DIM_CAMERA[k]) return k;
  return 'overview';
}

function loadImage(url) {
  return new Promise((resolve) => {
    if (!url) return resolve(null);
    const img = new Image();
    img.crossOrigin = 'anonymous';
    img.onload = () => resolve(img);
    img.onerror = () => resolve(null);
    img.src = url;
  });
}

function drawButterfly(ctx, x, y, size, angle, flap, rgb, alpha) {
  if (alpha <= 0.01) return;
  ctx.save();
  ctx.translate(x, y);
  ctx.rotate(angle);
  const wingX = Math.max(0.22, Math.abs(Math.cos(flap)));
  ctx.globalAlpha = clamp(alpha, 0, 1);

  // Soft glow behind butterfly
  const grad = ctx.createRadialGradient(0, 0, 0, 0, 0, size * 2.1);
  grad.addColorStop(0, rgba(rgb, 0.55));
  grad.addColorStop(1, rgba(rgb, 0));
  ctx.fillStyle = grad;
  ctx.beginPath();
  ctx.arc(0, 0, size * 2.1, 0, Math.PI * 2);
  ctx.fill();

  ctx.scale(wingX, 1);
  // Upper wings
  ctx.fillStyle = rgba(rgb, 0.92);
  ctx.beginPath();
  ctx.moveTo(0, 0);
  ctx.bezierCurveTo(-size * 1.15, -size * 0.95, -size * 1.35, size * 0.15, -size * 0.15, size * 0.25);
  ctx.moveTo(0, 0);
  ctx.bezierCurveTo(size * 1.15, -size * 0.95, size * 1.35, size * 0.15, size * 0.15, size * 0.25);
  ctx.fill();

  // Lower wings
  ctx.fillStyle = rgba([167, 139, 250], 0.85);
  ctx.beginPath();
  ctx.moveTo(0, size * 0.08);
  ctx.bezierCurveTo(-size * 0.85, size * 0.22, -size * 0.72, size * 1.02, -size * 0.05, size * 0.52);
  ctx.moveTo(0, size * 0.08);
  ctx.bezierCurveTo(size * 0.85, size * 0.22, size * 0.72, size * 1.02, size * 0.05, size * 0.52);
  ctx.fill();

  // Bright core dot
  ctx.fillStyle = 'rgba(238, 243, 255, 0.95)';
  ctx.beginPath();
  ctx.arc(0, size * 0.05, Math.max(1, size * 0.16), 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();
}

export function createLive2DStage(canvas, opts = {}) {
  const ctx = canvas.getContext('2d');
  const onSpeech = typeof opts.onSpeech === 'function' ? opts.onSpeech : () => {};
  const onInteract = typeof opts.onInteract === 'function' ? opts.onInteract : () => {};

  const reducedMotion = Boolean(
    typeof window !== 'undefined' &&
      window.matchMedia &&
      window.matchMedia('(prefers-reduced-motion: reduce)').matches
  );

  // Offscreen expression compositor buffer
  const compCanvas = document.createElement('canvas');
  const compCtx = compCanvas.getContext('2d');

  // Engine state
  let width = 1;
  let height = 1;
  let dpr = 1;
  let running = false;
  let paused = false;
  let destroyed = false;
  let rafId = 0;
  let lastTs = 0;
  let elapsed = 0;
  let frameCount = 0;

  // External Cubism adapter delegation
  let externalAdapter = null;

  // Avatar & image layers
  let avatar = null;
  let rig = { ...DEFAULT_RIG };
  let loadSeq = 0;
  let imgs = { base: null, eyesClosed: null, mouthOpen: null, alert: null };
  let compDirty = true;
  let lastCompState = { blink: -1, mouth: -1, alert: -1 };

  // Layout awareness (drawer open shifts center slightly left; closed centers character)
  let drawerOpen = opts.drawerOpen !== false;

  // Live telemetry status & mood
  let mood = 'ok'; // ok | warn | bad | busy
  let statusData = {
    watermarkPct: null,
    hostsConnected: 0,
    harnesses: [],
    healthy: true,
    warnCount: 0,
    badCount: 0,
    openQuestions: 0,
  };

  // Cinematic camera spring state
  let activeDim = 'overview';
  const cam = {
    x: DIM_CAMERA.overview.x,
    y: DIM_CAMERA.overview.y,
    scale: DIM_CAMERA.overview.scale,
    tilt: 0,
    rgb: [...DIM_CAMERA.overview.rgb],
    ringSpeed: DIM_CAMERA.overview.ringSpeed,
  };

  // Dimension visual weights (smoothly cross-faded 0..1)
  const dimWeights = {
    echo: 0,
    vital: 0,
    capability: 0,
    archive: 0,
    ops: 0,
    events: 0,
  };

  // Pointer & spring physics
  let targetPtrX = 0;
  let targetPtrY = 0;
  let lookX = 0;
  let lookY = 0;
  let lagX = 0;
  let patTilt = 0;
  let patVel = 0;
  let bounce = 0;
  let bounceVel = 0;
  let blushAlpha = 0;

  // Blinking & lip-sync state
  let blinkVal = 0;
  let blinkTimer = 2.4;
  let blinkPhase = 0; // 0 = idle, >0 animating
  let blinkDur = 0.15;
  let doubleBlinkQueued = false;

  let mouthVal = 0;
  let talkUntil = 0;
  let alertMix = 0;

  // Computed portrait hit rect on screen (CSS pixels)
  let lastDrawRect = { x: 0, y: 0, w: 0, h: 0, valid: false };

  // Ambient + interactive particles
  const ambientButterflies = Array.from({ length: 7 }, (_, i) => ({
    angle: (i / 7) * Math.PI * 2,
    radius: 0.27 + (i % 3) * 0.065,
    yOff: -0.18 + (i % 4) * 0.13,
    speed: 0.22 + (i % 3) * 0.09,
    size: 5.5 + (i % 3) * 2.2,
    flapPhase: i * 1.4,
    rgb: i % 2 === 0 ? [118, 169, 250] : [167, 139, 250],
  }));

  const burstParticles = [];
  const pulseWaves = [];
  const stardust = Array.from({ length: 28 }, (_, i) => ({
    x: (i * 0.371) % 1,
    y: (i * 0.618) % 1,
    vy: 0.015 + (i % 5) * 0.008,
    size: 1.5 + (i % 3) * 1.1,
    phase: i * 0.9,
  }));

  const eventGuides = Array.from({ length: 9 }, (_, i) => ({
    t: i / 9,
    yBase: 0.24 + (i % 5) * 0.12,
    amp: 0.03 + (i % 3) * 0.015,
    size: 4.5 + (i % 3) * 1.6,
    speed: 0.18 + (i % 3) * 0.05,
  }));

  function resize() {
    if (destroyed) return;
    const rect = canvas.getBoundingClientRect();
    const cssW = Math.max(1, Math.round(rect.width || window.innerWidth || 800));
    const cssH = Math.max(1, Math.round(rect.height || window.innerHeight || 600));
    dpr = Math.min(2, window.devicePixelRatio || 1);
    width = cssW;
    height = cssH;
    const bufW = Math.round(cssW * dpr);
    const bufH = Math.round(cssH * dpr);
    if (canvas.width !== bufW || canvas.height !== bufH) {
      canvas.width = bufW;
      canvas.height = bufH;
    }
    if (externalAdapter && typeof externalAdapter.resize === 'function') {
      try { externalAdapter.resize(cssW, cssH, dpr); } catch {}
    }
  }

  function unmountExternal() {
    if (!externalAdapter) return;
    try {
      if (typeof externalAdapter.destroy === 'function') externalAdapter.destroy();
    } catch {}
    externalAdapter = null;
  }

  async function setAvatar(nextAvatar) {
    const seq = ++loadSeq;
    avatar = nextAvatar || null;
    rig = { ...DEFAULT_RIG, ...(avatar && avatar.rig ? avatar.rig : {}) };

    // External Cubism .model3.json adapter hook
    if (
      avatar &&
      avatar.kind === 'cubism-model3' &&
      typeof window !== 'undefined' &&
      window.AgentSoulLive2DAdapter &&
      typeof window.AgentSoulLive2DAdapter.mount === 'function'
    ) {
      unmountExternal();
      try {
        externalAdapter = await window.AgentSoulLive2DAdapter.mount(canvas, avatar, {
          onSpeech,
          onInteract,
        });
        if (externalAdapter) {
          if (typeof externalAdapter.focusDimension === 'function') externalAdapter.focusDimension(activeDim);
          if (typeof externalAdapter.setMood === 'function') externalAdapter.setMood(mood);
          if (typeof externalAdapter.setStatus === 'function') externalAdapter.setStatus(statusData);
          if (typeof externalAdapter.resize === 'function') externalAdapter.resize(width, height, dpr);
          return { ok: true, engine: 'cubism-adapter' };
        }
      } catch {
        externalAdapter = null;
      }
    } else {
      unmountExternal();
    }

    const layers = (avatar && avatar.layers) || {};
    const baseUrl = layers.base || (avatar && avatar.previewUrl) || null;
    const [baseImg, eyesImg, mouthImg, alertImg] = await Promise.all([
      loadImage(baseUrl),
      loadImage(layers.eyesClosed || null),
      loadImage(layers.mouthOpen || null),
      loadImage(layers.alert || null),
    ]);

    if (seq !== loadSeq || destroyed) return { ok: false, stale: true };

    imgs = {
      base: baseImg,
      eyesClosed: eyesImg,
      mouthOpen: mouthImg,
      alert: alertImg,
    };

    if (baseImg && baseImg.naturalWidth > 0 && baseImg.naturalHeight > 0) {
      const maxH = 1024;
      const scale = baseImg.naturalHeight > maxH ? maxH / baseImg.naturalHeight : 1;
      compCanvas.width = Math.max(2, Math.round(baseImg.naturalWidth * scale));
      compCanvas.height = Math.max(2, Math.round(baseImg.naturalHeight * scale));
    }
    compDirty = true;
    lastCompState = { blink: -1, mouth: -1, alert: -1 };
    return { ok: true, engine: baseImg ? 'mesh-2.5d' : 'procedural-rig' };
  }

  function setMood(nextMood) {
    const valid = ['ok', 'warn', 'bad', 'busy'];
    mood = valid.includes(nextMood) ? nextMood : 'ok';
    if (externalAdapter && typeof externalAdapter.setMood === 'function') {
      try { externalAdapter.setMood(mood); } catch {}
    }
  }

  function setStatus(data = {}) {
    statusData = { ...statusData, ...(data || {}) };
    if (data && data.mood) {
      setMood(data.mood);
    } else if (statusData.badCount > 0) {
      setMood('bad');
    } else if (statusData.warnCount > 0 || (statusData.watermarkPct != null && statusData.watermarkPct >= 75)) {
      setMood('warn');
    } else if (statusData.busy) {
      setMood('busy');
    } else {
      setMood('ok');
    }
    if (externalAdapter && typeof externalAdapter.setStatus === 'function') {
      try { externalAdapter.setStatus(statusData); } catch {}
    }
  }

  function focusDimension(dimId) {
    activeDim = normalizeDimId(dimId);
    if (externalAdapter && typeof externalAdapter.focusDimension === 'function') {
      try { externalAdapter.focusDimension(activeDim); } catch {}
    }
  }

  function setPointer(nx, ny) {
    targetPtrX = clamp(Number(nx) || 0, -1, 1);
    targetPtrY = clamp(Number(ny) || 0, -1, 1);
    if (externalAdapter && typeof externalAdapter.setPointer === 'function') {
      try { externalAdapter.setPointer(targetPtrX, targetPtrY); } catch {}
    }
  }

  function setLayout({ drawerOpen: open } = {}) {
    if (typeof open === 'boolean') drawerOpen = open;
  }

  function speak(text, durationMs = 2800, level = 'info') {
    const dur = Math.max(900, Number(durationMs) || 2800);
    talkUntil = Math.max(talkUntil, elapsed + dur / 1000);
    if (text) onSpeech(String(text), level);
  }

  function spawnButterflyBurst(cx, cy, count = 12) {
    for (let i = 0; i < count; i++) {
      const a = -Math.PI * 0.85 + Math.random() * Math.PI * 0.7 - Math.PI * 0.08;
      const spd = 45 + Math.random() * 95;
      burstParticles.push({
        x: cx + (Math.random() - 0.5) * 32,
        y: cy + (Math.random() - 0.5) * 20,
        vx: Math.cos(a) * spd + (Math.random() - 0.5) * 35,
        vy: Math.sin(a) * spd - 24,
        life: 0,
        maxLife: 1.5 + Math.random() * 1.1,
        size: 5 + Math.random() * 4.5,
        flap: Math.random() * Math.PI * 2,
        rgb: i % 3 === 0 ? [61, 217, 179] : (i % 2 === 0 ? [118, 169, 250] : [167, 139, 250]),
      });
    }
  }

  function triggerInteraction(zone, screenX, screenY) {
    const cx = screenX != null ? screenX : lastDrawRect.x + lastDrawRect.w * 0.5;
    const cy = screenY != null ? screenY : lastDrawRect.y + lastDrawRect.h * 0.3;

    if (zone === 'head') {
      patVel += (Math.random() > 0.5 ? 1 : -1) * 1.25;
      bounceVel += 1.0;
      spawnButterflyBurst(cx, cy, 12);
      const lines = [
        '月光刚好，今天也一起稳稳推进吧 ✦',
        '星辉蝶羽已就位，随时听候调遣。',
        statusData.hostsConnected > 0
          ? `当前已有 ${statusData.hostsConnected} 台宿主在线协同中 ✦`
          : '正在静候宿主接入，记忆引擎保持待命。',
      ];
      speak(lines[Math.floor(Math.random() * lines.length)], 3000, 'info');
    } else if (zone === 'cheek') {
      blushAlpha = 1.0;
      blinkPhase = 0.001;
      blinkDur = 0.13;
      doubleBlinkQueued = true;
      patVel += (targetPtrX >= 0 ? 0.55 : -0.55);
      speak('嗯？我在认真听着呢～', 2400, 'info');
    } else if (zone === 'heart') {
      const waveRgb = STATUS_RGB[mood] || STATUS_RGB.ok;
      pulseWaves.push({ x: cx, y: cy, r: 10, maxR: Math.min(width, height) * 0.34, life: 0, maxLife: 1.15, rgb: waveRgb });
      pulseWaves.push({ x: cx, y: cy, r: 4, maxR: Math.min(width, height) * 0.24, life: -0.14, maxLife: 1.05, rgb: [118, 169, 250] });
      bounceVel += 0.55;
      const wmTxt = statusData.watermarkPct != null ? `本会话水位 ${Math.round(statusData.watermarkPct)}%` : '水位暂未接入';
      const healthTxt = statusData.badCount > 0
        ? `发现 ${statusData.badCount} 项异常，建议关注右侧抽屉`
        : statusData.warnCount > 0
          ? `有 ${statusData.warnCount} 项需要注意`
          : '全部核心体征健康运行中';
      speak(`${wmTxt} · ${healthTxt}`, 3400, mood === 'bad' ? 'bad' : mood === 'warn' ? 'warn' : 'ok');
    }

    onInteract({ zone, x: cx, y: cy });
  }

  function triggerFederationButterfly(info = {}) {
    const cx = lastDrawRect.valid ? lastDrawRect.x + lastDrawRect.w * 0.5 : width * 0.5;
    const cy = lastDrawRect.valid ? lastDrawRect.y + lastDrawRect.h * 0.28 : height * 0.36;
    spawnButterflyBurst(cx, cy, 18);
    pulseWaves.push({ x: cx, y: cy, r: 8, maxR: Math.min(width, height) * 0.36, life: 0, maxLife: 1.25, rgb: [167, 139, 250] });
    pulseWaves.push({ x: cx, y: cy, r: 4, maxR: Math.min(width, height) * 0.25, life: -0.14, maxLife: 1.05, rgb: [61, 217, 179] });
    patVel += (Math.random() > 0.5 ? 1 : -1) * 0.9;
    bounceVel += 0.72;
    blinkPhase = 0.001;
    blinkDur = 0.14;
    const from = String((info && (info.from || info.fromPeer || info.peer)) || '外部平台').slice(0, 28);
    const topic = String((info && info.topic) || '').trim().slice(0, 32);
    const preview = String((info && (info.preview || info.body || info.summary)) || '').trim().slice(0, 44);
    const msg = topic
      ? `🦋 收到来自 ${from} 的跨平台协作消息 [${topic}]`
      : (preview ? `🦋 收到来自 ${from} 的信使：${preview}` : `🦋 收到来自 ${from} 的跨平台协作消息 ✦`);
    speak(msg, 3800, 'info');
    if (externalAdapter && typeof externalAdapter.triggerFederationButterfly === 'function') {
      try { externalAdapter.triggerFederationButterfly(info); } catch {}
    }
  }

  function handleCanvasClick(ev) {
    if (!lastDrawRect.valid || externalAdapter) return;
    const rect = canvas.getBoundingClientRect();
    const x = ev.clientX - rect.left;
    const y = ev.clientY - rect.top;
    const r = lastDrawRect;
    if (x < r.x || x > r.x + r.w || y < r.y || y > r.y + r.h) return;

    const nx = (x - r.x) / r.w;
    const ny = (y - r.y) / r.h;
    if (nx < 0.14 || nx > 0.86) return;

    if (ny < rig.eyeY - 0.015) {
      triggerInteraction('head', x, y);
    } else if (ny < rig.mouthY + 0.065) {
      triggerInteraction('cheek', x, y);
    } else if (ny < rig.waistY + 0.08) {
      triggerInteraction('heart', x, y);
    } else {
      spawnButterflyBurst(x, y, 7);
      patVel += (nx < 0.5 ? -0.35 : 0.35);
    }
  }

  function onPointerMove(ev) {
    if (!ev || typeof ev.clientX !== 'number') return;
    const w = window.innerWidth || 1;
    const h = window.innerHeight || 1;
    setPointer((ev.clientX / w - 0.5) * 2, (ev.clientY / h - 0.5) * 2);
  }

  function onPointerLeave() {
    setPointer(0, 0);
  }

  function onVisibilityChange() {
    if (document.visibilityState === 'hidden') {
      if (rafId) {
        cancelAnimationFrame(rafId);
        rafId = 0;
      }
      if (externalAdapter && typeof externalAdapter.pause === 'function') {
        try { externalAdapter.pause(); } catch {}
      }
    } else if (running && !paused && !destroyed) {
      lastTs = 0;
      if (externalAdapter && typeof externalAdapter.resume === 'function') {
        try { externalAdapter.resume(); } catch {}
      }
      if (!rafId) rafId = requestAnimationFrame(loop);
    }
  }

  canvas.addEventListener('click', handleCanvasClick);
  window.addEventListener('pointermove', onPointerMove, { passive: true });
  window.addEventListener('pointerleave', onPointerLeave);
  window.addEventListener('blur', onPointerLeave);
  document.addEventListener('visibilitychange', onVisibilityChange);

  // ── Expression compositor (cached offscreen canvas) ────────────────────────
  function updateCompositor() {
    if (!imgs.base) return;
    const needUpdate =
      compDirty ||
      Math.abs(blinkVal - lastCompState.blink) > 0.015 ||
      Math.abs(mouthVal - lastCompState.mouth) > 0.018 ||
      Math.abs(alertMix - lastCompState.alert) > 0.015;

    if (!needUpdate) return;
    compDirty = false;
    lastCompState = { blink: blinkVal, mouth: mouthVal, alert: alertMix };

    const cw = compCanvas.width;
    const ch = compCanvas.height;
    compCtx.clearRect(0, 0, cw, ch);

    // Layer 0: Base portrait
    compCtx.globalAlpha = 1;
    compCtx.drawImage(imgs.base, 0, 0, cw, ch);

    // Layer 1: Alert / focused expression blend (full-face aligned)
    if (alertMix > 0.01 && imgs.alert) {
      compCtx.save();
      compCtx.globalAlpha = clamp(alertMix, 0, 1);
      compCtx.drawImage(imgs.alert, 0, 0, cw, ch);
      compCtx.restore();
    }

    // Layer 2: Pixel-aligned Eyes Closed clipped to eye band (so blinking never hides open mouth!)
    if (blinkVal > 0.01 && imgs.eyesClosed) {
      compCtx.save();
      compCtx.beginPath();
      compCtx.ellipse(cw * 0.5, ch * rig.eyeY, cw * 0.28, ch * 0.056, 0, 0, Math.PI * 2);
      compCtx.clip();
      compCtx.globalAlpha = clamp(blinkVal, 0, 1);
      compCtx.drawImage(imgs.eyesClosed, 0, 0, cw, ch);
      compCtx.restore();
    }

    // Layer 3: Pixel-aligned Mouth Open clipped to mouth band (works seamlessly with alert & blink)
    if (mouthVal > 0.01 && imgs.mouthOpen) {
      compCtx.save();
      compCtx.beginPath();
      compCtx.ellipse(cw * 0.5, ch * rig.mouthY, cw * 0.13, ch * 0.044, 0, 0, Math.PI * 2);
      compCtx.clip();
      compCtx.globalAlpha = clamp(mouthVal, 0, 1);
      compCtx.drawImage(imgs.mouthOpen, 0, 0, cw, ch);
      compCtx.restore();
    }
  }

  // ── Background lunar halo & dimension orbital stage ────────────────────────
  function drawStageBackdrop(cx, cy, radius, t, auraRgb) {
    // 1. Soft lunar halo behind avatar
    const halo = ctx.createRadialGradient(cx, cy * 0.96, radius * 0.08, cx, cy * 0.96, radius * 1.18);
    halo.addColorStop(0, rgba(auraRgb, 0.22));
    halo.addColorStop(0.45, rgba([167, 139, 250], 0.10));
    halo.addColorStop(1, 'rgba(0,0,0,0)');
    ctx.fillStyle = halo;
    ctx.beginPath();
    ctx.arc(cx, cy * 0.96, radius * 1.18, 0, Math.PI * 2);
    ctx.fill();

    // 2. Primary delicate lunar celestial ring
    ctx.save();
    ctx.translate(cx, cy * 0.98);
    ctx.rotate(t * 0.08 * cam.ringSpeed + cam.tilt * 0.4);
    ctx.strokeStyle = rgba(auraRgb, 0.24);
    ctx.lineWidth = 1.25;
    ctx.beginPath();
    ctx.ellipse(0, 0, radius * 0.86, radius * 0.86, 0, 0, Math.PI * 2);
    ctx.stroke();

    // Dashed inner starlight ring
    ctx.setLineDash([4, 10]);
    ctx.strokeStyle = rgba([167, 139, 250], 0.26);
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.ellipse(0, 0, radius * 0.72, radius * 0.72, 0, 0, Math.PI * 2);
    ctx.stroke();
    ctx.setLineDash([]);

    // Small orbital star gems on ring
    for (let i = 0; i < 6; i++) {
      const a = (i / 6) * Math.PI * 2 + t * 0.16;
      const rx = Math.cos(a) * radius * 0.86;
      const ry = Math.sin(a) * radius * 0.86;
      ctx.fillStyle = i % 2 === 0 ? rgba(auraRgb, 0.85) : rgba([238, 243, 255], 0.75);
      ctx.beginPath();
      ctx.arc(rx, ry, i % 2 === 0 ? 2.4 : 1.7, 0, Math.PI * 2);
      ctx.fill();
    }
    ctx.restore();

    // 3. Dimension: ECHO — multi-layer tilted memory glyph orbits
    if (dimWeights.echo > 0.02) {
      const w = dimWeights.echo;
      for (let k = 0; k < 3; k++) {
        ctx.save();
        ctx.translate(cx, cy * 0.96);
        ctx.rotate((k - 1) * 0.42 + t * (0.14 + k * 0.08) * (k % 2 === 0 ? 1 : -1));
        ctx.strokeStyle = rgba([118, 169, 250], (0.28 - k * 0.05) * w);
        ctx.lineWidth = 1.3;
        ctx.beginPath();
        ctx.ellipse(0, 0, radius * (0.76 + k * 0.16), radius * (0.30 + k * 0.06), 0, 0, Math.PI * 2);
        ctx.stroke();

        // Memory node pulse travelling along orbit
        const a = t * (0.7 + k * 0.25) + k * 2.1;
        const px = Math.cos(a) * radius * (0.76 + k * 0.16);
        const py = Math.sin(a) * radius * (0.30 + k * 0.06);
        ctx.fillStyle = rgba([61, 217, 179], 0.9 * w);
        ctx.beginPath();
        ctx.arc(px, py, 3.2, 0, Math.PI * 2);
        ctx.fill();
        ctx.restore();
      }
    }

    // 4. Dimension: CAPABILITY — 5-platform host constellation orbit
    if (dimWeights.capability > 0.02) {
      const w = dimWeights.capability;
      const hosts = statusData.harnesses && statusData.harnesses.length
        ? statusData.harnesses.slice(0, 5)
        : [
            { name: 'DSH', connected: statusData.hostsConnected > 0, installed: true },
            { name: 'Antigravity', connected: false, installed: true },
            { name: 'Claude Code', connected: false, installed: false },
            { name: 'Codex', connected: false, installed: false },
            { name: 'ZCode', connected: false, installed: false },
          ];
      const pts = [];
      for (let i = 0; i < hosts.length; i++) {
        const a = -Math.PI * 0.5 + (i / hosts.length) * Math.PI * 2 + t * 0.14;
        const px = cx + Math.cos(a) * radius * 0.94;
        const py = cy * 0.92 + Math.sin(a) * radius * 0.56;
        pts.push({ x: px, y: py, h: hosts[i] });
      }
      ctx.save();
      ctx.strokeStyle = rgba([167, 139, 250], 0.24 * w);
      ctx.lineWidth = 1;
      ctx.beginPath();
      pts.forEach((p, idx) => (idx === 0 ? ctx.moveTo(p.x, p.y) : ctx.lineTo(p.x, p.y)));
      ctx.closePath();
      ctx.stroke();

      ctx.font = '500 11px "Segoe UI", system-ui, sans-serif';
      ctx.textAlign = 'center';
      for (const p of pts) {
        const col = p.h.connected ? [61, 217, 179] : p.h.installed ? [118, 169, 250] : [148, 163, 184];
        ctx.fillStyle = rgba(col, 0.92 * w);
        ctx.beginPath();
        ctx.arc(p.x, p.y, p.h.connected ? 5.2 : 3.6, 0, Math.PI * 2);
        ctx.fill();
        ctx.fillStyle = rgba([238, 243, 255], 0.82 * w);
        ctx.fillText(String(p.h.name || p.h.id || '').slice(0, 12), p.x, p.y - 10);
      }
      ctx.restore();
    }

    // 5. Dimension: ARCHIVE — soft drifting silver-white scroll stardust
    if (dimWeights.archive > 0.02) {
      const w = dimWeights.archive;
      ctx.save();
      for (const s of stardust) {
        const sx = cx + (s.x - 0.5) * radius * 2.1 + Math.sin(t * 0.6 + s.phase) * 14;
        const sy = ((s.y + t * s.vy) % 1) * height;
        const tw = 0.45 + 0.55 * Math.sin(t * 1.8 + s.phase);
        ctx.fillStyle = rgba([224, 236, 255], 0.58 * tw * w);
        ctx.translate(sx, sy);
        ctx.rotate(Math.PI / 4);
        ctx.fillRect(-s.size, -s.size, s.size * 2, s.size * 2);
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      }
      ctx.restore();
    }

    // 6. Dimension: OPS — gentle emerald energy scan ring
    if (dimWeights.ops > 0.02) {
      const w = dimWeights.ops;
      const scanY = cy - radius * 0.65 + ((Math.sin(t * 1.2) * 0.5 + 0.5) * radius * 1.3);
      ctx.save();
      ctx.strokeStyle = rgba([61, 217, 179], 0.42 * w);
      ctx.lineWidth = 1.6;
      ctx.beginPath();
      ctx.ellipse(cx, scanY, radius * 0.68, radius * 0.12, 0, 0, Math.PI * 2);
      ctx.stroke();
      ctx.restore();
    }
  }

  // ── 36-Strip Elastic Skeletal Mesh Portrait Renderer ───────────────────────
  function drawDeformedPortrait(t, auraRgb) {
    const imgW = compCanvas.width;
    const imgH = compCanvas.height;
    const aspect = imgW / imgH;

    // Fit nicely inside viewport respecting topbar and bottom rail
    const isFullBody = aspect < 0.52;
    const baseHeightFrac = isFullBody ? 0.88 : 0.85;
    let drawH = height * baseHeightFrac * cam.scale;
    let drawW = drawH * aspect;
    const maxW = width * 0.72 * cam.scale;
    if (drawW > maxW) {
      drawW = maxW;
      drawH = drawW / aspect;
    }

    const offsetX = drawerOpen && width > 820 ? cam.x * width : cam.x * width * 0.22;
    const baseX = width * 0.5 + offsetX - drawW * 0.5;
    const baseY = height * 0.535 + cam.y * height - drawH * 0.5;

    lastDrawRect = { x: baseX, y: baseY, w: drawW, h: drawH, valid: true };

    const breathSpeed = mood === 'busy' ? 2.4 : (mood === 'bad' ? 2.15 : 1.55);
    const breath = reducedMotion ? 0 : Math.sin(t * breathSpeed);
    const totalTilt = reducedMotion ? 0 : (lookX * 0.036 + patTilt * 0.068 + cam.tilt);

    const headPivotY = rig.headPivotY ?? DEFAULT_RIG.headPivotY;
    const shoulderY = rig.shoulderY ?? DEFAULT_RIG.shoulderY;
    const waistY = rig.waistY ?? DEFAULT_RIG.waistY;
    const breathAmp = rig.breathAmp ?? DEFAULT_RIG.breathAmp;
    const swayAmp = rig.swayAmp ?? DEFAULT_RIG.swayAmp;
    const hairAmp = rig.hairWaveAmp ?? DEFAULT_RIG.hairWaveAmp;

    // Helper to compute strip displacement at normalized Y (reused for eye catchlights & heart ring)
    function sampleOffset(ny) {
      const headW = smoothstep(shoulderY + 0.04, headPivotY - 0.05, ny);
      const chestW = smoothstep(waistY + 0.14, shoulderY - 0.02, ny);
      const hairW = smoothstep(headPivotY - 0.06, waistY + 0.14, ny) * (1 - 0.32 * smoothstep(waistY + 0.24, 1.0, ny));
      const skirtW = smoothstep(waistY - 0.02, 1.0, ny);

      const wave = reducedMotion
        ? 0
        : Math.sin(t * 1.45 - ny * 5.2) * 0.65 + Math.sin(t * 2.35 - ny * 8.4 + 1.15) * 0.35;

      const dxHead = (headPivotY - ny) * totalTilt * drawH + headW * lookX * drawW * 0.015;
      const dxWave = (hairW * hairAmp + skirtW * swayAmp) * drawW * wave;
      const dxLag = -(hairW * 0.48 + skirtW * 0.88) * lagX * drawW * 0.022;

      const dyBreath = breath * chestW * breathAmp * drawH;
      const dyLook = headW * lookY * drawH * 0.009;
      const dyBounce = -bounce * drawH * 0.018;

      const scaleX =
        1 +
        breath * (chestW * (1 - headW * 0.85)) * 0.0085 +
        (reducedMotion ? 0 : skirtW * Math.sin(t * 1.3 - ny * 4.0) * 0.0055);

      return {
        dx: dxHead + dxWave + dxLag,
        dy: dyBreath + dyLook + dyBounce,
        scaleX,
      };
    }

    const srcStep = imgH / STRIPS;
    const dstStep = drawH / STRIPS;
    const overlap = 1.35;

    ctx.save();
    // Subtle ground rim glow under avatar
    const rimGrad = ctx.createRadialGradient(
      baseX + drawW * 0.5,
      baseY + drawH * 0.42,
      drawW * 0.15,
      baseX + drawW * 0.5,
      baseY + drawH * 0.42,
      drawW * 0.68
    );
    rimGrad.addColorStop(0, rgba(auraRgb, 0.14));
    rimGrad.addColorStop(1, 'rgba(0,0,0,0)');
    ctx.fillStyle = rimGrad;
    ctx.fillRect(baseX - drawW * 0.25, baseY - drawH * 0.1, drawW * 1.5, drawH * 1.2);

    for (let i = 0; i < STRIPS; i++) {
      const ny = (i + 0.5) / STRIPS;
      const off = sampleOffset(ny);
      const sw = drawW * off.scaleX;
      const sx = baseX + (drawW - sw) * 0.5 + off.dx;
      const sy = baseY + i * dstStep + off.dy;
      const sh = dstStep + (i < STRIPS - 1 ? overlap : 0);
      const srcY = i * srcStep;
      const srcH = i < STRIPS - 1 ? Math.min(imgH - srcY, srcStep + 1) : imgH - srcY;

      ctx.drawImage(compCanvas, 0, srcY, imgW, srcH, sx, sy, sw, sh);
    }

    // Dynamic eye starlight catchlights (follows pointer smoothly when eyes are open)
    if (blinkVal < 0.52) {
      const eyeY = rig.eyeY ?? DEFAULT_RIG.eyeY;
      const eyeLX = rig.eyeLeftX ?? DEFAULT_RIG.eyeLeftX;
      const eyeRX = rig.eyeRightX ?? DEFAULT_RIG.eyeRightX;
      const eyeOff = sampleOffset(eyeY);
      const sw = drawW * eyeOff.scaleX;
      const originX = baseX + (drawW - sw) * 0.5 + eyeOff.dx;
      const py = baseY + eyeY * drawH + eyeOff.dy + lookY * 2.2;
      const pxShift = lookX * 2.6;
      const eyeAlpha = (1 - blinkVal / 0.52) * (0.48 + 0.18 * Math.sin(t * 2.6));
      const dotR = Math.max(1.4, drawW * 0.0055);

      for (const exNorm of [eyeLX, eyeRX]) {
        const px = originX + exNorm * sw + pxShift;
        const g = ctx.createRadialGradient(px, py - dotR * 0.4, 0, px, py - dotR * 0.4, dotR * 2.6);
        g.addColorStop(0, `rgba(255, 255, 255, ${eyeAlpha.toFixed(3)})`);
        g.addColorStop(0.45, rgba([167, 139, 250], eyeAlpha * 0.42));
        g.addColorStop(1, 'rgba(255,255,255,0)');
        ctx.fillStyle = g;
        ctx.beginPath();
        ctx.arc(px, py - dotR * 0.4, dotR * 2.6, 0, Math.PI * 2);
        ctx.fill();
      }
    }

    // Single-image graceful blink fallback (when avatar lacks eyesClosed.png)
    if (!imgs.eyesClosed && blinkVal > 0.12) {
      const eyeY = rig.eyeY ?? DEFAULT_RIG.eyeY;
      const eyeLX = rig.eyeLeftX ?? DEFAULT_RIG.eyeLeftX;
      const eyeRX = rig.eyeRightX ?? DEFAULT_RIG.eyeRightX;
      const eyeOff = sampleOffset(eyeY);
      const sw = drawW * eyeOff.scaleX;
      const originX = baseX + (drawW - sw) * 0.5 + eyeOff.dx;
      const py = baseY + eyeY * drawH + eyeOff.dy;
      const ew = Math.max(6, sw * 0.036);
      ctx.strokeStyle = `rgba(38, 34, 62, ${(blinkVal * 0.65).toFixed(3)})`;
      ctx.lineWidth = Math.max(1.6, drawW * 0.0045);
      ctx.lineCap = 'round';
      for (const exNorm of [eyeLX, eyeRX]) {
        const px = originX + exNorm * sw;
        ctx.beginPath();
        ctx.arc(px, py - ew * 0.25, ew, Math.PI * 0.18, Math.PI * 0.82);
        ctx.stroke();
      }
    }

    // Cheek blush glow on cheek interaction
    if (blushAlpha > 0.02) {
      const cheekY = (rig.eyeY + rig.mouthY) * 0.52;
      const off = sampleOffset(cheekY);
      const sw = drawW * off.scaleX;
      const ox = baseX + (drawW - sw) * 0.5 + off.dx;
      const cy = baseY + cheekY * drawH + off.dy;
      const r = Math.max(10, sw * 0.055);
      for (const cxNorm of [rig.eyeLeftX - 0.015, rig.eyeRightX + 0.015]) {
        const gx = ox + cxNorm * sw;
        const g = ctx.createRadialGradient(gx, cy, 0, gx, cy, r);
        g.addColorStop(0, `rgba(251, 146, 178, ${(0.36 * blushAlpha).toFixed(3)})`);
        g.addColorStop(1, 'rgba(251, 146, 178, 0)');
        ctx.fillStyle = g;
        ctx.beginPath();
        ctx.arc(gx, cy, r, 0, Math.PI * 2);
        ctx.fill();
      }
    }

    // Dimension: VITAL — soft heartbeat & watermark ring floating over heart core
    if (dimWeights.vital > 0.02) {
      const w = dimWeights.vital;
      const heartY = (shoulderY + waistY) * 0.50;
      const off = sampleOffset(heartY);
      const hx = baseX + drawW * 0.5 + off.dx;
      const hy = baseY + heartY * drawH + off.dy;
      const hr = Math.max(30, drawW * 0.13);
      const beat = 1 + 0.055 * Math.pow(Math.max(0, Math.sin(t * 2.8)), 4);
      const pct = statusData.watermarkPct != null ? clamp(Number(statusData.watermarkPct), 0, 100) : null;
      const ringCol = pct == null ? [118, 169, 250] : pct >= 80 ? STATUS_RGB.bad : pct >= 60 ? STATUS_RGB.warn : STATUS_RGB.ok;

      ctx.save();
      ctx.translate(hx, hy);
      ctx.scale(beat, beat);
      // Track
      ctx.strokeStyle = rgba([238, 243, 255], 0.18 * w);
      ctx.lineWidth = 4;
      ctx.beginPath();
      ctx.arc(0, 0, hr, 0, Math.PI * 2);
      ctx.stroke();

      // Active arc
      const arcSpan = pct != null ? (pct / 100) * Math.PI * 2 : Math.PI * 1.25;
      ctx.strokeStyle = rgba(ringCol, 0.92 * w);
      ctx.lineWidth = 4.5;
      ctx.lineCap = 'round';
      ctx.beginPath();
      ctx.arc(0, 0, hr, -Math.PI * 0.5, -Math.PI * 0.5 + arcSpan);
      ctx.stroke();

      // Center glass pill
      ctx.fillStyle = `rgba(11, 16, 29, ${(0.58 * w).toFixed(3)})`;
      ctx.beginPath();
      ctx.arc(0, 0, hr - 5, 0, Math.PI * 2);
      ctx.fill();

      ctx.fillStyle = rgba([238, 243, 255], 0.95 * w);
      ctx.font = '600 14px "Cascadia Code", Consolas, monospace';
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      ctx.fillText(pct != null ? `${Math.round(pct)}%` : 'VITAL', 0, -2);
      ctx.fillStyle = rgba(ringCol, 0.85 * w);
      ctx.font = '500 9.5px "Segoe UI", system-ui, sans-serif';
      ctx.fillText('心核水位', 0, 13);
      ctx.restore();
    }

    ctx.restore();
    return { cx: baseX + drawW * 0.5, cy: baseY + drawH * 0.45, radius: Math.max(drawW, drawH) * 0.46 };
  }

  // ── Built-in Procedural Vector Spirit Fallback (zero-asset full motion) ────
  function drawProceduralSpirit(t, auraRgb) {
    const offsetX = drawerOpen && width > 820 ? cam.x * width : cam.x * width * 0.22;
    const cx = width * 0.5 + offsetX;
    const cy = height * 0.52 + cam.y * height;
    const baseR = Math.min(width, height) * 0.22 * cam.scale;
    const breath = reducedMotion ? 0 : Math.sin(t * 1.7);
    const bob = breath * 8 - bounce * 16;

    lastDrawRect = {
      x: cx - baseR * 1.1,
      y: cy - baseR * 1.35,
      w: baseR * 2.2,
      h: baseR * 2.5,
      valid: true,
    };

    ctx.save();
    ctx.translate(cx + lookX * 14, cy + bob + lookY * 9);
    ctx.rotate(lookX * 0.06 + patTilt * 0.14);

    // Translucent butterfly-moon energy wings
    const wingFlap = reducedMotion ? 0 : Math.sin(t * 2.1) * 0.08;
    for (const side of [-1, 1]) {
      ctx.save();
      ctx.scale(side * (1 - wingFlap), 1);
      const wg = ctx.createLinearGradient(0, -baseR * 0.6, baseR * 1.15, baseR * 0.4);
      wg.addColorStop(0, rgba(auraRgb, 0.48));
      wg.addColorStop(0.55, rgba([167, 139, 250], 0.34));
      wg.addColorStop(1, rgba(auraRgb, 0.04));
      ctx.fillStyle = wg;
      ctx.beginPath();
      ctx.moveTo(baseR * 0.12, -baseR * 0.08);
      ctx.bezierCurveTo(baseR * 0.95, -baseR * 1.05, baseR * 1.48, -baseR * 0.12, baseR * 0.26, baseR * 0.28);
      ctx.closePath();
      ctx.fill();

      ctx.beginPath();
      ctx.moveTo(baseR * 0.1, baseR * 0.14);
      ctx.bezierCurveTo(baseR * 0.92, baseR * 0.22, baseR * 0.78, baseR * 1.08, baseR * 0.06, baseR * 0.54);
      ctx.closePath();
      ctx.fill();
      ctx.restore();
    }

    // Core crystal silhouette
    const coreGrad = ctx.createRadialGradient(0, -baseR * 0.12, baseR * 0.06, 0, 0, baseR * 0.66);
    coreGrad.addColorStop(0, 'rgba(238, 243, 255, 0.92)');
    coreGrad.addColorStop(0.42, rgba(auraRgb, 0.72));
    coreGrad.addColorStop(1, rgba([167, 139, 250], 0.16));
    ctx.fillStyle = coreGrad;
    ctx.beginPath();
    ctx.arc(0, -baseR * 0.04, baseR * (0.48 + breath * 0.02), 0, Math.PI * 2);
    ctx.fill();

    // Expressive eyes (tracking + blinking)
    const eyeY = -baseR * 0.08 + lookY * 6;
    const eyeOpen = Math.max(0.08, 1 - blinkVal);
    for (const sx of [-baseR * 0.16, baseR * 0.16]) {
      ctx.save();
      ctx.translate(sx + lookX * 7, eyeY);
      ctx.scale(1, eyeOpen);
      ctx.fillStyle = '#182138';
      ctx.beginPath();
      ctx.ellipse(0, 0, baseR * 0.072, baseR * 0.092, 0, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillStyle = rgba([167, 139, 250], 0.95);
      ctx.beginPath();
      ctx.arc(0, baseR * 0.015, baseR * 0.045, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillStyle = '#FFFFFF';
      ctx.beginPath();
      ctx.arc(-baseR * 0.022, -baseR * 0.032, baseR * 0.022, 0, Math.PI * 2);
      ctx.fill();
      ctx.restore();
    }

    // Gentle mouth
    ctx.strokeStyle = 'rgba(238, 243, 255, 0.85)';
    ctx.lineWidth = 2;
    ctx.lineCap = 'round';
    ctx.beginPath();
    if (mouthVal > 0.15) {
      ctx.ellipse(lookX * 5, baseR * 0.12, baseR * 0.05, baseR * (0.025 + mouthVal * 0.045), 0, 0, Math.PI * 2);
    } else {
      ctx.arc(lookX * 5, baseR * 0.09, baseR * 0.055, Math.PI * 0.18, Math.PI * 0.82);
    }
    ctx.stroke();

    ctx.restore();
    return { cx, cy, radius: baseR * 1.45 };
  }

  // ── Main Frame Loop ────────────────────────────────────────────────────────
  function step(dt) {
    elapsed += dt;
    frameCount++;

    // Smooth camera spring toward active dimension
    const goal = DIM_CAMERA[activeDim] || DIM_CAMERA.overview;
    const moodRgb = STATUS_RGB[mood] || STATUS_RGB.ok;
    const goalRgb = [
      lerp(goal.rgb[0], moodRgb[0], mood === 'ok' ? 0.25 : 0.65),
      lerp(goal.rgb[1], moodRgb[1], mood === 'ok' ? 0.25 : 0.65),
      lerp(goal.rgb[2], moodRgb[2], mood === 'ok' ? 0.25 : 0.65),
    ];

    const camK = reducedMotion ? 1 : 1 - Math.exp(-dt * 5.2);
    cam.x = lerp(cam.x, goal.x, camK);
    cam.y = lerp(cam.y, goal.y, camK);
    cam.scale = lerp(cam.scale, goal.scale, camK);
    cam.tilt = lerp(cam.tilt, goal.tilt, camK);
    cam.ringSpeed = lerp(cam.ringSpeed, goal.ringSpeed, camK);
    for (let i = 0; i < 3; i++) cam.rgb[i] = lerp(cam.rgb[i], goalRgb[i], camK);

    // Cross-fade dimension visual overlays
    const dimK = reducedMotion ? 1 : 1 - Math.exp(-dt * 4.5);
    for (const k of Object.keys(dimWeights)) {
      dimWeights[k] = lerp(dimWeights[k], activeDim === k ? 1 : 0, dimK);
    }

    // Pointer tracking + secondary lag
    const ptrK = reducedMotion ? 1 : 1 - Math.exp(-dt * 7.5);
    const lagK = reducedMotion ? 1 : 1 - Math.exp(-dt * 2.8);
    lookX = lerp(lookX, targetPtrX, ptrK);
    lookY = lerp(lookY, targetPtrY, ptrK);
    lagX = lerp(lagX, lookX, lagK);

    // Interactive spring dynamics (head tilt & bounce)
    patVel += (-26 * patTilt - 5.2 * patVel) * dt;
    patTilt += patVel * dt;
    bounceVel += (-34 * bounce - 6.8 * bounceVel) * dt;
    bounce = Math.max(-0.2, bounce + bounceVel * dt);
    blushAlpha = Math.max(0, blushAlpha - dt * 0.45);

    // Natural random blinking (with occasional charming double-blink)
    if (reducedMotion) {
      blinkVal = 0;
    } else if (blinkPhase > 0) {
      blinkPhase += dt / blinkDur;
      if (blinkPhase >= 1) {
        blinkPhase = 0;
        blinkVal = 0;
        if (doubleBlinkQueued) {
          doubleBlinkQueued = false;
          blinkTimer = 0.14;
        } else {
          blinkTimer = 2.6 + Math.random() * 2.6;
        }
      } else {
        blinkVal = Math.sin(blinkPhase * Math.PI);
      }
    } else {
      blinkTimer -= dt;
      if (blinkTimer <= 0) {
        blinkPhase = 0.001;
        blinkDur = 0.10 + Math.random() * 0.045;
        if (!doubleBlinkQueued && Math.random() < 0.18) {
          doubleBlinkQueued = true;
        }
      }
    }

    // Natural lip-sync oscillation while speaking
    if (elapsed < talkUntil && !reducedMotion) {
      const targetMouth =
        0.48 +
        0.36 * Math.sin(elapsed * 15.5) +
        0.16 * Math.sin(elapsed * 26.0 + 0.9);
      mouthVal = lerp(mouthVal, clamp(targetMouth, 0.05, 1), 1 - Math.exp(-dt * 24));
    } else {
      mouthVal = lerp(mouthVal, 0, 1 - Math.exp(-dt * 14));
    }

    // Mood-driven alert expression weight
    const targetAlert = mood === 'warn' ? 0.72 : mood === 'bad' ? 1.0 : 0;
    alertMix = lerp(alertMix, targetAlert, 1 - Math.exp(-dt * 4.2));

    // Update burst butterflies
    for (let i = burstParticles.length - 1; i >= 0; i--) {
      const p = burstParticles[i];
      p.life += dt;
      if (p.life >= p.maxLife) {
        burstParticles.splice(i, 1);
        continue;
      }
      p.vx *= Math.exp(-dt * 1.1);
      p.vy -= dt * 16; // gentle upward float
      p.x += p.vx * dt + Math.sin(elapsed * 5 + p.flap) * 14 * dt;
      p.y += p.vy * dt;
      p.flap += dt * 14;
    }

    // Update heart pulse waves
    for (let i = pulseWaves.length - 1; i >= 0; i--) {
      const wv = pulseWaves[i];
      wv.life += dt;
      if (wv.life >= wv.maxLife) {
        pulseWaves.splice(i, 1);
      }
    }
  }

  function render() {
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);

    const t = reducedMotion ? 0 : elapsed;
    const auraRgb = cam.rgb;

    const offsetX = drawerOpen && width > 820 ? cam.x * width : cam.x * width * 0.22;
    const stageCx = width * 0.5 + offsetX;
    const stageCy = height * 0.52 + cam.y * height;
    const stageR = Math.min(width, height) * 0.34 * cam.scale;

    drawStageBackdrop(stageCx, stageCy, stageR, t, auraRgb);

    let anchor;
    if (imgs.base) {
      updateCompositor();
      anchor = drawDeformedPortrait(t, auraRgb);
    } else {
      anchor = drawProceduralSpirit(t, auraRgb);
    }

    // Ambient orbiting lunar butterflies
    for (const b of ambientButterflies) {
      const a = b.angle + t * b.speed * (mood === 'busy' ? 1.55 : 1.0);
      const bx = anchor.cx + Math.cos(a) * anchor.radius * (0.95 + b.radius);
      const by = anchor.cy + b.yOff * anchor.radius * 1.2 + Math.sin(a * 1.8) * 18;
      const depthAlpha = 0.42 + 0.44 * (Math.sin(a) * 0.5 + 0.5);
      const rot = Math.atan2(Math.cos(a * 1.8) * 0.4, -Math.sin(a)) * 0.3;
      drawButterfly(ctx, bx, by, b.size, rot, t * 7.5 + b.flapPhase, b.rgb, depthAlpha);
    }

    // Dimension: EVENTS — guiding butterfly ribbon flowing toward right drawer
    if (dimWeights.events > 0.02) {
      const ew = dimWeights.events;
      const startX = anchor.cx + anchor.radius * 0.2;
      const endX = Math.max(startX + 120, width - (drawerOpen ? 390 : 40));
      for (const g of eventGuides) {
        const prog = (g.t + t * g.speed) % 1;
        const gx = lerp(startX, endX, prog);
        const gy = height * g.yBase + Math.sin(prog * Math.PI * 2 + t * 2) * height * g.amp;
        const alpha = Math.sin(prog * Math.PI) * 0.85 * ew;
        drawButterfly(ctx, gx, gy, g.size, 0.18, t * 10 + g.t * 12, [167, 139, 250], alpha);
      }
    }

    // Interactive burst butterflies
    for (const p of burstParticles) {
      const k = p.life / p.maxLife;
      const alpha = k < 0.15 ? k / 0.15 : Math.pow(1 - k, 1.3);
      drawButterfly(ctx, p.x, p.y, p.size, Math.atan2(p.vy, p.vx) * 0.25, p.flap, p.rgb, alpha);
    }

    // Heartbeat pulse waves
    for (const wv of pulseWaves) {
      if (wv.life < 0) continue;
      const k = clamp(wv.life / wv.maxLife, 0, 1);
      const ease = 1 - Math.pow(1 - k, 3);
      const r = lerp(wv.r, wv.maxR, ease);
      ctx.save();
      ctx.strokeStyle = rgba(wv.rgb, (1 - k) * 0.72);
      ctx.lineWidth = Math.max(1, 3.2 * (1 - k));
      ctx.beginPath();
      ctx.arc(wv.x, wv.y, r, 0, Math.PI * 2);
      ctx.stroke();
      ctx.restore();
    }
  }

  function loop(ts) {
    rafId = 0;
    if (!running || paused || destroyed) return;
    if (document.visibilityState === 'hidden') return;
    if (externalAdapter) return;

    const dt = lastTs ? Math.min(0.05, Math.max(0.001, (ts - lastTs) / 1000)) : 0.016;
    lastTs = ts;
    step(dt);
    render();
    rafId = requestAnimationFrame(loop);
  }

  function start() {
    if (destroyed) return;
    running = true;
    paused = false;
    lastTs = 0;
    resize();
    if (externalAdapter && typeof externalAdapter.resume === 'function') {
      try { externalAdapter.resume(); } catch {}
    } else if (!rafId && document.visibilityState !== 'hidden') {
      rafId = requestAnimationFrame(loop);
    }
  }

  function pause() {
    paused = true;
    if (rafId) {
      cancelAnimationFrame(rafId);
      rafId = 0;
    }
    if (externalAdapter && typeof externalAdapter.pause === 'function') {
      try { externalAdapter.pause(); } catch {}
    }
  }

  function resume() {
    if (destroyed) return;
    paused = false;
    running = true;
    lastTs = 0;
    resize();
    if (externalAdapter && typeof externalAdapter.resume === 'function') {
      try { externalAdapter.resume(); } catch {}
    } else if (!rafId && document.visibilityState !== 'hidden') {
      rafId = requestAnimationFrame(loop);
    }
  }

  function destroy() {
    destroyed = true;
    running = false;
    paused = true;
    if (rafId) {
      cancelAnimationFrame(rafId);
      rafId = 0;
    }
    unmountExternal();
    canvas.removeEventListener('click', handleCanvasClick);
    window.removeEventListener('pointermove', onPointerMove);
    window.removeEventListener('pointerleave', onPointerLeave);
    window.removeEventListener('blur', onPointerLeave);
    document.removeEventListener('visibilitychange', onVisibilityChange);
  }

  resize();

  return {
    start,
    pause,
    resume,
    resize,
    setAvatar,
    setMood,
    setStatus,
    focusDimension,
    setPointer,
    setLayout,
    speak,
    triggerInteraction,
    triggerFederationButterfly,
    destroy,
    getDiag: () => ({
      running,
      paused,
      frameCount,
      activeDim,
      mood,
      avatarId: avatar ? avatar.id : null,
      engine: externalAdapter ? 'cubism-adapter' : (imgs.base ? 'mesh-2.5d' : 'procedural-rig'),
      hasBase: Boolean(imgs.base),
      hasEyesClosed: Boolean(imgs.eyesClosed),
      hasMouthOpen: Boolean(imgs.mouthOpen),
      hasAlert: Boolean(imgs.alert),
    }),
  };
}
