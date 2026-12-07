/**
 * AgentSoul v4 Self-Developed 2.5D Live2D Secondary-Spring & Choreographed Stage Engine
 * -------------------------------------------------------------------------------------
 * Zero heavy external dependencies, 60fps Canvas 2D:
 *   1. Coupled 7-node Secondary Spring Chain (headYaw / headPitch / headRoll /
 *      bodySway / breathDepth / hairLag / skirtLag) + bodyLift / poseScale springs
 *      with Anticipation -> Action Peak -> Follow-Through motion envelopes.
 *   2. 36-strip anatomically layered mesh deformation + cross-fade & Scale Spring
 *      + velocity-driven translucent lunar Motion Trails & Guided Bezier Butterflies.
 *   3. Choreographed multi-stage motion sequence engine:
 *        - proactive_memory (HMM Top-1 proactive recall combo)
 *        - layer_inspect    (Soul L1-L6 one-shot cinematic inspection combo)
 *        - headpat_combo    (damped head-press -> blush -> playful head-shake combo)
 *        - hairpin_summon   (left-temple hairpin reveal -> double-helix butterfly swarm)
 *        - deep_focus_cruise (holographic orbital tick rings + rhythmic focus cruise)
 *   4. Full backward compatibility + Cubism .model3.json adapter hook.
 */

const STRIPS = 36;

export const LIVE2D_ACTIONS = Object.freeze([
  { id: 'idle',      label: '待机', icon: '✦', desc: '星眸随动 · 轻盈呼吸' },
  { id: 'happy',     label: '挥手', icon: '✧', desc: '开心挥手 · 星光粒子' },
  { id: 'think',     label: '思考', icon: '◌', desc: '托腮沉思 · 灵感星环' },
  { id: 'focus',     label: '专注', icon: '◎', desc: '星轨运算 · 全息数据环' },
  { id: 'butterfly', label: '蝶讯', icon: '🦋', desc: '掌托晶蝶 · 联邦涟漪' },
  { id: 'alert',     label: '警觉', icon: '⚡', desc: '体征警戒 · 故障监测' },
  { id: 'sleepy',    label: '小憩', icon: '☾', desc: '静谧小憩 · 缓息眠星' },
]);

export const LIVE2D_SEQUENCES = Object.freeze([
  { id: 'proactive_memory',  label: '记忆蝶讯', icon: '✦', desc: 'HMM 主动记忆推送连招（凝神→振翅→展颜）' },
  { id: 'hairpin_summon',    label: '晶蝶唤醒', icon: '🦋', desc: '轻偏头露发饰 · 双螺旋蝶阵环绕' },
  { id: 'headpat_combo',     label: '摸头互动', icon: '♡', desc: '阻尼微压回弹 · 绯红眨眼晃发饰' },
  { id: 'deep_focus_cruise', label: '深度巡航', icon: '◎', desc: '全息星轨刻度环 · 凝神巡航' },
  { id: 'layer_inspect',     label: '六层巡检', icon: '◈', desc: 'Soul 六层状态一镜到底巡检连招' },
]);

const VALID_ACTIONS = new Set(['idle', 'happy', 'think', 'focus', 'butterfly', 'alert', 'sleepy', 'shy']);

const DEFAULT_RIG = Object.freeze({
  headPivotY: 0.31,
  neckY: 0.34,
  shoulderY: 0.43,
  waistY: 0.62,
  eyeY: 0.215,
  eyeLeftX: 0.44,
  eyeRightX: 0.56,
  mouthY: 0.275,
  hairpinLeftX: 0.33,
  hairpinLeftY: 0.165,
  breathAmp: 0.0155,
  swayAmp: 0.0135,
  hairWaveAmp: 0.0125,
});

const STATUS_RGB = Object.freeze({
  ok: [61, 217, 179],       // #3DD9B3
  warn: [245, 184, 65],     // #F5B841
  bad: [248, 113, 113],     // #F87171
  busy: [167, 139, 250],    // #A78BFA
  info: [118, 169, 250],    // #76A9FA
});

// Per-action bespoke skeletal motion profile & aura tint
const ACTION_PROFILES = Object.freeze({
  idle: {
    breathSpeed: 1.48,
    breathMul: 1.0,
    hairMul: 1.0,
    swayMul: 1.0,
    yawBias: 0,
    pitchBias: 0,
    rollBias: 0,
    tiltOscAmp: 0.06,
    tiltOscFreq: 0.85,
    bounceAmp: 0,
    bounceFreq: 0,
    auraRgb: null,
    suppressBlink: false,
    allowOverlayExpressions: true,
  },
  happy: {
    breathSpeed: 2.25,
    breathMul: 1.24,
    hairMul: 1.36,
    swayMul: 1.32,
    yawBias: -0.08,
    pitchBias: -0.09,
    rollBias: -0.18,
    tiltOscAmp: 0.18,
    tiltOscFreq: 2.45,
    bounceAmp: 0.010,
    bounceFreq: 3.0,
    auraRgb: [118, 214, 255],
    suppressBlink: false,
    allowOverlayExpressions: false,
  },
  think: {
    breathSpeed: 1.15,
    breathMul: 0.90,
    hairMul: 0.82,
    swayMul: 0.72,
    yawBias: 0.14,
    pitchBias: 0.12,
    rollBias: 0.34,
    tiltOscAmp: 0.08,
    tiltOscFreq: 0.72,
    bounceAmp: 0,
    bounceFreq: 0,
    auraRgb: [167, 139, 250],
    suppressBlink: false,
    allowOverlayExpressions: false,
  },
  focus: {
    breathSpeed: 1.76,
    breathMul: 0.86,
    hairMul: 1.16,
    swayMul: 0.78,
    yawBias: -0.04,
    pitchBias: 0.04,
    rollBias: -0.06,
    tiltOscAmp: 0.045,
    tiltOscFreq: 1.32,
    bounceAmp: 0,
    bounceFreq: 0,
    auraRgb: [61, 217, 179],
    suppressBlink: false,
    allowOverlayExpressions: false,
  },
  butterfly: {
    breathSpeed: 1.42,
    breathMul: 1.08,
    hairMul: 1.56,
    swayMul: 1.38,
    yawBias: 0.12,
    pitchBias: -0.08,
    rollBias: -0.16,
    tiltOscAmp: 0.13,
    tiltOscFreq: 1.35,
    bounceAmp: 0.005,
    bounceFreq: 1.45,
    auraRgb: [147, 165, 255],
    suppressBlink: false,
    allowOverlayExpressions: false,
  },
  alert: {
    breathSpeed: 2.38,
    breathMul: 1.16,
    hairMul: 1.24,
    swayMul: 0.80,
    yawBias: 0.04,
    pitchBias: -0.06,
    rollBias: 0.10,
    tiltOscAmp: 0.06,
    tiltOscFreq: 3.6,
    bounceAmp: 0,
    bounceFreq: 0,
    auraRgb: [245, 184, 65],
    suppressBlink: false,
    allowOverlayExpressions: true,
  },
  sleepy: {
    breathSpeed: 0.76,
    breathMul: 1.36,
    hairMul: 0.55,
    swayMul: 0.56,
    yawBias: 0.06,
    pitchBias: 0.18,
    rollBias: 0.26,
    tiltOscAmp: 0.10,
    tiltOscFreq: 0.42,
    bounceAmp: 0,
    bounceFreq: 0,
    auraRgb: [129, 140, 248],
    suppressBlink: true,
    allowOverlayExpressions: false,
  },
  shy: {
    breathSpeed: 2.02,
    breathMul: 1.12,
    hairMul: 1.32,
    swayMul: 1.16,
    yawBias: -0.10,
    pitchBias: 0.15,
    rollBias: 0.28,
    tiltOscAmp: 0.19,
    tiltOscFreq: 3.0,
    bounceAmp: 0.007,
    bounceFreq: 2.7,
    auraRgb: [244, 158, 198],
    suppressBlink: false,
    allowOverlayExpressions: false,
  },
});

const ACTION_LINES = Object.freeze({
  idle: [
    '月光刚好，今天也一起稳稳推进吧 ✦',
    '星辉蝶羽已就位，随时听候调遣。',
  ],
  happy: [
    '你好呀！今天也充满能量地一起前进吧 ✧',
    '看到一切平稳运转，心情也跟着明朗起来了～',
  ],
  think: [
    '嗯……让我想想最优的方案和上下文结构 ◌',
    '正在梳理记忆图谱中的关联脉络，稍等片刻～',
  ],
  focus: [
    '星轨运算阵列展开，进入高精度专注模式 ◎',
    '双核遥测与索引流对齐中，全力执行当前任务。',
  ],
  butterfly: [
    '🦋 晶蝶展翼——跨平台联邦信使已听候差遣 ✦',
    '蓝紫晶蝶轻舞而起，星图链路畅通无阻。',
  ],
  alert: [
    '⚡ 侦测到状态波动，已切换至警觉监护姿态！',
    '保持警戒，随时准备排查体征或对端异常。',
  ],
  sleepy: [
    '☾ 诸事平稳，先在月影星海里安静小憩一会儿……',
    '低功耗静谧守望中，有需要随时唤我～',
  ],
  shy: [
    '呀、别突然摸头啦……我会不好意思的 (>///<)',
    '嗯呜……既然是你，多摸两下也不是不行啦 ✦',
    '发饰都要被揉歪了啦～不过感觉还挺安心的。',
  ],
});

// Soul L1-L6 cinematic camera + dedicated spectral palette + signature pose
const DIM_CAMERA = Object.freeze({
  overview:   { x: -0.075, y: 0.020, scale: 1.00, tilt: 0.000, rgb: [118, 169, 250], ringSpeed: 0.35, action: 'idle',      label: '总览核球' },
  echo:       { x: -0.132, y: 0.012, scale: 1.07, tilt: -0.022, rgb: [118, 169, 250], ringSpeed: 0.85, action: 'think',     label: 'Ⅰ ECHO · 记忆与HMM脉冲' },
  vital:      { x: -0.088, y: 0.138, scale: 1.22, tilt: 0.000, rgb: [61, 217, 179],  ringSpeed: 0.56, action: 'focus',     label: 'Ⅱ VITAL · 呼吸与换气' },
  capability: { x: -0.048, y: 0.018, scale: 1.05, tilt: 0.020, rgb: [167, 139, 250], ringSpeed: 0.64, action: 'happy',     label: 'Ⅲ 能力 · 宿主与插件' },
  archive:    { x: -0.104, y: 0.042, scale: 1.08, tilt: -0.012, rgb: [196, 212, 255], ringSpeed: 0.30, action: 'idle',      label: 'Ⅳ 档案 · 《墨》SQLite 与日记' },
  ops:        { x: -0.106, y: 0.015, scale: 1.06, tilt: 0.012, rgb: [52, 211, 153],  ringSpeed: 0.74, action: 'focus',     label: 'Ⅴ 运维 · Rust内核与双核' },
  events:     { x: -0.128, y: 0.018, scale: 1.07, tilt: 0.016, rgb: [192, 132, 252], ringSpeed: 0.80, action: 'butterfly', label: 'Ⅵ 事件 · 联邦与唤醒' },
});

const LAYER_SPEECH = Object.freeze({
  overview:   '已回到核球总览，六层星轨同频巡航中 ✦',
  echo:       'Ⅰ ECHO 层就位：记忆图谱与 HMM 激活脉络清晰可溯 ◌',
  vital:      'Ⅱ VITAL 层聚焦：呼吸节律与换气水位实时监护中 ◎',
  capability: 'Ⅲ 能力星阵展开：多宿主通道、技能与插件编排就绪 ✧',
  archive:    'Ⅳ 档案库已对齐：《墨》SQLite 权威账本与日记静待查阅 ✦',
  ops:        'Ⅴ 运维巡检启动：Rust 双核与哨兵遥测稳态运行 ◎',
  events:     'Ⅵ 事件星轨贯通：联邦晶蝶信使与唤醒台账在线监听 🦋',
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

function cubicBezier(p0, p1, p2, p3, t) {
  const u = 1 - t;
  return u * u * u * p0 + 3 * u * u * t * p1 + 3 * u * t * t * p2 + t * t * t * p3;
}

function rgba(rgb, a) {
  return `rgba(${Math.round(rgb[0])},${Math.round(rgb[1])},${Math.round(rgb[2])},${clamp(a, 0, 1).toFixed(3)})`;
}

function normalizeDimId(dimId) {
  if (!dimId) return 'overview';
  const k = String(dimId).trim().toLowerCase();
  if (k === 'cap' || k === 'capability' || k === 'l3') return 'capability';
  if (k === 'l1') return 'echo';
  if (k === 'l2') return 'vital';
  if (k === 'l4') return 'archive';
  if (k === 'l5') return 'ops';
  if (k === 'l6') return 'events';
  if (k === 'l0' || k === 'all' || k === 'core') return 'overview';
  if (DIM_CAMERA[k]) return k;
  return 'overview';
}

function normalizeActionName(name) {
  const k = String(name || '').trim().toLowerCase();
  if (k === 'open' || k === 'base' || k === 'default') return 'idle';
  if (k === 'headpat') return 'shy';
  if (VALID_ACTIONS.has(k)) return k;
  return 'idle';
}

function pickLine(action) {
  const arr = ACTION_LINES[action] || ACTION_LINES.idle;
  return arr[Math.floor(Math.random() * arr.length)];
}

function loadImage(url) {
  return new Promise((resolve) => {
    if (!url) return resolve(null);
    const img = new Image();
    img.crossOrigin = 'anonymous';
    img.onload = () => resolve(img.naturalWidth > 0 ? img : null);
    img.onerror = () => resolve(null);
    img.src = url;
  });
}

// ── Explicit Damped Spring Solver (2-substep semi-implicit Euler) ────────────
function createSpring(stiffness, damping, min = -2, max = 2, initial = 0) {
  return {
    value: initial,
    velocity: 0,
    target: initial,
    stiffness,
    damping,
    min,
    max,
  };
}

function stepSpring(sp, dt, reducedMotion = false) {
  if (reducedMotion) {
    sp.value = clamp(sp.target, sp.min, sp.max);
    sp.velocity = 0;
    return sp.value;
  }
  const sub = 2;
  const h = dt / sub;
  for (let i = 0; i < sub; i++) {
    const force = (sp.target - sp.value) * sp.stiffness - sp.velocity * sp.damping;
    sp.velocity += force * h;
    sp.value += sp.velocity * h;
    if (sp.value < sp.min) {
      sp.value = sp.min;
      if (sp.velocity < 0) sp.velocity *= -0.25;
    } else if (sp.value > sp.max) {
      sp.value = sp.max;
      if (sp.velocity > 0) sp.velocity *= -0.25;
    }
  }
  return sp.value;
}

function impulseSpring(sp, dv) {
  if (!sp || !Number.isFinite(dv)) return;
  sp.velocity += dv;
}

function drawButterfly(ctx, x, y, size, angle, flap, rgb, alpha) {
  if (alpha <= 0.01) return;
  ctx.save();
  ctx.translate(x, y);
  ctx.rotate(angle);
  const wingX = Math.max(0.20, Math.abs(Math.cos(flap)));
  ctx.globalAlpha = clamp(alpha, 0, 1);

  const grad = ctx.createRadialGradient(0, 0, 0, 0, 0, size * 2.25);
  grad.addColorStop(0, rgba(rgb, 0.58));
  grad.addColorStop(1, rgba(rgb, 0));
  ctx.fillStyle = grad;
  ctx.beginPath();
  ctx.arc(0, 0, size * 2.25, 0, Math.PI * 2);
  ctx.fill();

  ctx.scale(wingX, 1);
  ctx.fillStyle = rgba(rgb, 0.94);
  ctx.beginPath();
  ctx.moveTo(0, 0);
  ctx.bezierCurveTo(-size * 1.15, -size * 0.95, -size * 1.35, size * 0.15, -size * 0.15, size * 0.25);
  ctx.moveTo(0, 0);
  ctx.bezierCurveTo(size * 1.15, -size * 0.95, size * 1.35, size * 0.15, size * 0.15, size * 0.25);
  ctx.fill();

  ctx.fillStyle = rgba([167, 139, 250], 0.86);
  ctx.beginPath();
  ctx.moveTo(0, size * 0.08);
  ctx.bezierCurveTo(-size * 0.85, size * 0.22, -size * 0.72, size * 1.02, -size * 0.05, size * 0.52);
  ctx.moveTo(0, size * 0.08);
  ctx.bezierCurveTo(size * 0.85, size * 0.22, size * 0.72, size * 1.02, size * 0.05, size * 0.52);
  ctx.fill();

  ctx.fillStyle = 'rgba(238, 243, 255, 0.96)';
  ctx.beginPath();
  ctx.arc(0, size * 0.05, Math.max(1, size * 0.16), 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();
}

function drawHeart(ctx, x, y, size, rot, rgb, alpha) {
  if (alpha <= 0.01) return;
  ctx.save();
  ctx.translate(x, y);
  ctx.rotate(rot);
  ctx.globalAlpha = clamp(alpha, 0, 1);
  ctx.fillStyle = rgba(rgb, 0.92);
  ctx.beginPath();
  const s = size * 0.6;
  ctx.moveTo(0, s * 0.55);
  ctx.bezierCurveTo(-s * 1.35, -s * 0.35, -s * 0.85, -s * 1.35, 0, -s * 0.45);
  ctx.bezierCurveTo(s * 0.85, -s * 1.35, s * 1.35, -s * 0.35, 0, s * 0.55);
  ctx.fill();
  ctx.restore();
}

function drawSparkleStar(ctx, x, y, size, rot, rgb, alpha) {
  if (alpha <= 0.01) return;
  ctx.save();
  ctx.translate(x, y);
  ctx.rotate(rot);
  ctx.globalAlpha = clamp(alpha, 0, 1);
  ctx.fillStyle = rgba(rgb, 0.95);
  ctx.beginPath();
  for (let i = 0; i < 8; i++) {
    const r = i % 2 === 0 ? size : size * 0.28;
    const a = (i * Math.PI) / 4;
    if (i === 0) ctx.moveTo(Math.cos(a) * r, Math.sin(a) * r);
    else ctx.lineTo(Math.cos(a) * r, Math.sin(a) * r);
  }
  ctx.closePath();
  ctx.fill();
  ctx.restore();
}

export function createLive2DStage(canvas, opts = {}) {
  const ctx = canvas.getContext('2d');
  const onSpeech = typeof opts.onSpeech === 'function' ? opts.onSpeech : () => {};
  const onInteract = typeof opts.onInteract === 'function' ? opts.onInteract : () => {};
  const onActionChange = typeof opts.onActionChange === 'function' ? opts.onActionChange : () => {};
  const onSequenceEvent = typeof opts.onSequenceEvent === 'function' ? opts.onSequenceEvent : () => {};

  const reducedMotion = Boolean(
    typeof window !== 'undefined' &&
      window.matchMedia &&
      window.matchMedia('(prefers-reduced-motion: reduce)').matches
  );

  // Theme-synchronized companion palette & motion discipline
  const themePalette = {
    themeId: 'obsidian-starlight',
    motif: 'butterfly',
    primaryRgb: [118, 169, 250],
    secondaryRgb: [167, 139, 250],
    goldRgb: [245, 184, 65],
    greetingLines: null,
    motionMode: 'normal',
  };

  function parseRgbTriplet(val, fallback) {
    if (!val) return fallback;
    if (Array.isArray(val) && val.length >= 3) {
      const r = Number(val[0]);
      const g = Number(val[1]);
      const b = Number(val[2]);
      if (Number.isFinite(r) && Number.isFinite(g) && Number.isFinite(b)) {
        return [clamp(Math.round(r), 0, 255), clamp(Math.round(g), 0, 255), clamp(Math.round(b), 0, 255)];
      }
    }
    const str = String(val).trim();
    const hm = str.match(/^#([0-9a-f]{3}|[0-9a-f]{6})$/i);
    if (hm) {
      const h = hm[1].length === 3 ? hm[1].split('').map((c) => c + c).join('') : hm[1];
      return [parseInt(h.slice(0, 2), 16), parseInt(h.slice(2, 4), 16), parseInt(h.slice(4, 6), 16)];
    }
    const nums = str.match(/(\d+(?:\.\d+)?)\s*,\s*(\d+(?:\.\d+)?)\s*,\s*(\d+(?:\.\d+)?)/);
    if (nums) {
      return [
        clamp(Math.round(Number(nums[1])), 0, 255),
        clamp(Math.round(Number(nums[2])), 0, 255),
        clamp(Math.round(Number(nums[3])), 0, 255),
      ];
    }
    return fallback;
  }

  function isZenMode() {
    if (themePalette.motionMode === 'zen') return true;
    if (typeof document !== 'undefined' && document.documentElement.getAttribute('data-motion') === 'zen') return true;
    return false;
  }

  function isEffectiveReduced() {
    if (reducedMotion || isZenMode()) return true;
    if (themePalette.motionMode === 'reduced') return true;
    if (typeof document !== 'undefined' && document.documentElement.getAttribute('data-motion') === 'reduced') return true;
    return false;
  }

  function pickThemeAwareLine(action) {
    if (action === 'idle' && Array.isArray(themePalette.greetingLines) && themePalette.greetingLines.length) {
      return themePalette.greetingLines[Math.floor(Math.random() * themePalette.greetingLines.length)];
    }
    return pickLine(action);
  }

  function applyTheme(detail) {
    const src = detail && detail.theme
      ? detail
      : (typeof window !== 'undefined' && window.asThemeEngine && typeof window.asThemeEngine.getActive === 'function'
          ? window.asThemeEngine.getActive()
          : null);

    if (src && src.theme) {
      const t = src.theme;
      const cp = t.companion || {};
      const pa = (t.palette && t.palette.accent) || {};
      const ov = src.overrides || {};
      themePalette.themeId = t.id || 'obsidian-starlight';
      themePalette.motif = cp.badgeMotif || (t.id === 'gemini-starcat' || (t.meta && t.meta.characterId === 'starcat') ? 'starcat' : 'butterfly');
      themePalette.primaryRgb = parseRgbTriplet(ov.accentColor || cp.stageAuraRgb || pa.primary, [118, 169, 250]);
      themePalette.secondaryRgb = parseRgbTriplet(cp.stageSecondaryRgb || pa.secondary, [167, 139, 250]);
      themePalette.goldRgb = parseRgbTriplet(cp.stageGoldRgb, [245, 184, 65]);
      themePalette.greetingLines = Array.isArray(cp.greetingLines) && cp.greetingLines.length ? cp.greetingLines : null;
      themePalette.motionMode = src.motionMode || (t.motion && t.motion.defaultMode) || 'normal';
    } else if (typeof document !== 'undefined') {
      const root = document.documentElement;
      const cs = getComputedStyle(root);
      themePalette.themeId = root.getAttribute('data-theme') || 'obsidian-starlight';
      themePalette.motif = themePalette.themeId === 'gemini-starcat' ? 'starcat' : 'butterfly';
      themePalette.primaryRgb = parseRgbTriplet(cs.getPropertyValue('--companion-aura-rgb') || cs.getPropertyValue('--accent-ice'), [118, 169, 250]);
      themePalette.secondaryRgb = parseRgbTriplet(cs.getPropertyValue('--companion-secondary-rgb') || cs.getPropertyValue('--accent-violet'), [167, 139, 250]);
      themePalette.goldRgb = parseRgbTriplet(cs.getPropertyValue('--companion-gold-rgb'), [245, 184, 65]);
      themePalette.motionMode = root.getAttribute('data-motion') || 'normal';
    }

    // Recolor ambient orbiting butterflies to follow active theme triad
    if (Array.isArray(ambientButterflies)) {
      for (let i = 0; i < ambientButterflies.length; i++) {
        ambientButterflies[i].rgb = i % 3 === 0
          ? [...themePalette.primaryRgb]
          : (i % 3 === 1 ? [...themePalette.secondaryRgb] : [...themePalette.goldRgb]);
      }
    }
  }

  function onThemeChangeEvent(ev) {
    applyTheme(ev && ev.detail ? ev.detail : null);
  }

  // Offscreen expression & action compositor buffer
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

  // Avatar & 9-state image layers
  let avatar = null;
  let rig = { ...DEFAULT_RIG };
  let loadSeq = 0;
  let imgs = {
    base: null,
    eyesClosed: null,
    mouthOpen: null,
    alert: null,
    happy: null,
    think: null,
    focus: null,
    butterfly: null,
    sleepy: null,
  };
  let compDirty = true;
  let lastCompState = {
    blink: -1,
    mouth: -1,
    alert: -1,
    action: '',
    prevAction: '',
    blend: -1,
  };

  // Multi-action state machine
  let currentAction = 'idle';
  let prevAction = 'idle';
  let actionBlend = 1; // 0 -> 1 cross-fade from prevAction to currentAction
  let actionRevertAt = 0;
  let lockedAction = null;
  let autoSystemAction = 'idle';
  let lastBodyGreetIdx = -1;
  let transitionShimmer = 0;

  // Layout awareness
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
    busy: false,
    llmBusy: false,
    activeTurns: 0,
    idleSec: 0,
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

  // Secondary Spring Chain (7 coupled physics nodes + lift/scale/camera impulses)
  const springs = {
    headYaw:     createSpring(112, 13.5, -1.5, 1.5, 0),
    headPitch:   createSpring(124, 14.2, -1.3, 1.5, 0),
    headRoll:    createSpring(92,  11.2, -1.5, 1.5, 0),
    bodySway:    createSpring(50,  8.2,  -1.4, 1.4, 0),
    breathDepth: createSpring(40,  7.0,  -1.6, 1.6, 0),
    hairLag:     createSpring(32,  5.0,  -1.9, 1.9, 0),
    skirtLag:    createSpring(22,  4.1,  -1.9, 1.9, 0),
    bodyLift:    createSpring(132, 12.8, -1.0, 1.4, 0),
    poseScale:   createSpring(155, 14.5, -0.08, 0.08, 0),
    camKickX:    createSpring(78,  12.0, -0.15, 0.15, 0),
    camKickY:    createSpring(78,  12.0, -0.15, 0.15, 0),
    camKickS:    createSpring(85,  13.0, -0.12, 0.16, 0),
  };

  let motionEnergy = 0; // 0..1 aggregate kinetic energy driving lunar motion trails
  const motionTrail = []; // Ring buffer of subtle lunar motion trail frames
  let trailSampleTimer = 0;

  // Choreographed Sequence State Machine
  let activeSequence = null; // { name, steps, idx, stepTime, meta, prevLocked, restoreAction }
  let seqTargetOverrides = {
    yaw: 0,
    pitch: 0,
    roll: 0,
    sway: 0,
    lift: 0,
    camDx: 0,
    camDy: 0,
    camDs: 0,
    holdBlink: false,
    holoTicks: 0,
    convergeProgress: 0,
    convergeActive: false,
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

  // Action FX weights (smoothly cross-faded 0..1)
  const fxWeights = {
    happy: 0,
    think: 0,
    focus: 0,
    butterfly: 0,
    alert: 0,
    sleepy: 0,
    shy: 0,
  };

  // Pointer & physiological state
  let targetPtrX = 0;
  let targetPtrY = 0;
  let lookX = 0;
  let lookY = 0;
  let blushAlpha = 0;
  let breathPhase = 0;
  let holoTicksWeight = 0;

  // Blinking & lip-sync state
  let blinkVal = 0;
  let blinkTimer = 2.4;
  let blinkPhase = 0;
  let blinkDur = 0.15;
  let doubleBlinkQueued = false;

  let mouthVal = 0;
  let talkUntil = 0;
  let alertMix = 0;

  // Computed portrait hit rect on screen (CSS pixels) & live hairpin world anchor
  let lastDrawRect = { x: 0, y: 0, w: 0, h: 0, valid: false };
  let lastHairpinPos = { x: 0, y: 0, valid: false };

  // Ambient + interactive + choreographed particles
  const ambientButterflies = Array.from({ length: 8 }, (_, i) => ({
    angle: (i / 8) * Math.PI * 2,
    radius: 0.25 + (i % 3) * 0.068,
    yOff: -0.20 + (i % 4) * 0.13,
    speed: 0.22 + (i % 3) * 0.09,
    size: 5.5 + (i % 3) * 2.2,
    flapPhase: i * 1.4,
    rgb: i % 2 === 0 ? [118, 169, 250] : [167, 139, 250],
  }));

  const burstParticles = [];
  const fxParticles = [];
  const pulseWaves = [];
  const bezierButterflies = []; // Guided Bezier messenger butterflies with luminous trail
  const spiralButterflies = []; // Double-helix orbital butterflies for hairpin_summon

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

  function resolveLayerMap(av) {
    const layers = (av && av.layers && typeof av.layers === 'object') ? av.layers : {};
    const actions = (av && av.actions && typeof av.actions === 'object') ? av.actions : {};
    const pick = (...keys) => {
      for (const k of keys) {
        if (typeof layers[k] === 'string' && layers[k]) return layers[k];
        if (typeof actions[k] === 'string' && actions[k]) return actions[k];
      }
      return null;
    };
    const isDefault = av && av.id === 'default';
    const defUrl = (file) => (isDefault ? `/api/avatars/asset/default/${file}` : null);
    return {
      base: pick('base', 'open', 'idle') || (av && av.previewUrl) || defUrl('base.png'),
      eyesClosed: pick('eyesClosed', 'blink') || defUrl('eyesClosed.png'),
      mouthOpen: pick('mouthOpen', 'talk') || defUrl('mouthOpen.png'),
      alert: pick('alert') || defUrl('alert.png'),
      happy: pick('happy') || defUrl('happy.png'),
      think: pick('think') || defUrl('think.png'),
      focus: pick('focus') || defUrl('focus.png'),
      butterfly: pick('butterfly') || defUrl('butterfly.png'),
      sleepy: pick('sleepy') || defUrl('sleepy.png'),
    };
  }

  async function setAvatar(nextAvatar) {
    const seq = ++loadSeq;
    avatar = nextAvatar || null;
    rig = { ...DEFAULT_RIG, ...(avatar && avatar.rig ? avatar.rig : {}) };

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
          onActionChange,
        });
        if (externalAdapter) {
          if (typeof externalAdapter.focusDimension === 'function') externalAdapter.focusDimension(activeDim);
          if (typeof externalAdapter.setMood === 'function') externalAdapter.setMood(mood);
          if (typeof externalAdapter.setAction === 'function') externalAdapter.setAction(currentAction);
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

    const urls = resolveLayerMap(avatar);
    const [
      baseImg,
      eyesImg,
      mouthImg,
      alertImg,
      happyImg,
      thinkImg,
      focusImg,
      butterflyImg,
      sleepyImg,
    ] = await Promise.all([
      loadImage(urls.base),
      loadImage(urls.eyesClosed),
      loadImage(urls.mouthOpen),
      loadImage(urls.alert),
      loadImage(urls.happy),
      loadImage(urls.think),
      loadImage(urls.focus),
      loadImage(urls.butterfly),
      loadImage(urls.sleepy),
    ]);

    if (seq !== loadSeq || destroyed) return { ok: false, stale: true };

    imgs = {
      base: baseImg,
      eyesClosed: eyesImg,
      mouthOpen: mouthImg,
      alert: alertImg,
      happy: happyImg,
      think: thinkImg,
      focus: focusImg,
      butterfly: butterflyImg,
      sleepy: sleepyImg,
    };

    if (baseImg && baseImg.naturalWidth > 0 && baseImg.naturalHeight > 0) {
      const maxH = 1024;
      const scale = baseImg.naturalHeight > maxH ? maxH / baseImg.naturalHeight : 1;
      compCanvas.width = Math.max(2, Math.round(baseImg.naturalWidth * scale));
      compCanvas.height = Math.max(2, Math.round(baseImg.naturalHeight * scale));
    }
    compDirty = true;
    lastCompState = { blink: -1, mouth: -1, alert: -1, action: '', prevAction: '', blend: -1 };
    // Gentle entrance spring bloom
    impulseSpring(springs.poseScale, -0.22);
    impulseSpring(springs.bodyLift, 0.8);
    return {
      ok: true,
      engine: baseImg ? 'mesh-2.5d-spring-chain' : 'procedural-rig',
      loadedActions: getLoadedActions(),
    };
  }

  function getLoadedActions() {
    return {
      base: Boolean(imgs.base),
      eyesClosed: Boolean(imgs.eyesClosed),
      mouthOpen: Boolean(imgs.mouthOpen),
      alert: Boolean(imgs.alert),
      happy: Boolean(imgs.happy),
      think: Boolean(imgs.think),
      focus: Boolean(imgs.focus),
      butterfly: Boolean(imgs.butterfly),
      sleepy: Boolean(imgs.sleepy),
    };
  }

  function resolveActionImage(act) {
    if (act === 'happy') return imgs.happy || imgs.base;
    if (act === 'think') return imgs.think || imgs.base;
    if (act === 'focus') return imgs.focus || imgs.base;
    if (act === 'butterfly') return imgs.butterfly || imgs.base;
    if (act === 'alert') return imgs.alert || imgs.base;
    if (act === 'sleepy') return imgs.sleepy || imgs.eyesClosed || imgs.base;
    if (act === 'shy') return imgs.happy || imgs.base;
    return imgs.base;
  }

  function isFallbackToBase(act) {
    if (act === 'idle' || act === 'alert') return true;
    if (act === 'happy' && !imgs.happy) return true;
    if (act === 'think' && !imgs.think) return true;
    if (act === 'focus' && !imgs.focus) return true;
    if (act === 'butterfly' && !imgs.butterfly) return true;
    if (act === 'shy' && !imgs.happy) return true;
    return false;
  }

  function getHairpinScreenPos() {
    if (lastHairpinPos.valid) return { x: lastHairpinPos.x, y: lastHairpinPos.y };
    if (lastDrawRect.valid) {
      return {
        x: lastDrawRect.x + lastDrawRect.w * (rig.hairpinLeftX ?? DEFAULT_RIG.hairpinLeftX),
        y: lastDrawRect.y + lastDrawRect.h * (rig.hairpinLeftY ?? DEFAULT_RIG.hairpinLeftY),
      };
    }
    return { x: width * 0.36, y: height * 0.28 };
  }

  function getCapsuleTargetPos(meta = {}) {
    if (meta && Number.isFinite(meta.targetX) && Number.isFinite(meta.targetY)) {
      return { x: meta.targetX, y: meta.targetY };
    }
    const rightGap = drawerOpen && width > 820 ? Math.min(372, width - 28) + 140 : 165;
    return {
      x: clamp(width - rightGap, width * 0.56, width - 84),
      y: Math.max(88, height * 0.16),
    };
  }

  function spawnActionBurst(act, cx, cy) {
    const x = cx != null ? cx : (lastDrawRect.valid ? lastDrawRect.x + lastDrawRect.w * 0.5 : width * 0.5);
    const y = cy != null ? cy : (lastDrawRect.valid ? lastDrawRect.y + lastDrawRect.h * 0.34 : height * 0.42);
    if (act === 'butterfly') {
      spawnButterflyBurst(x, y, 14);
      pulseWaves.push({ x, y, r: 8, maxR: Math.min(width, height) * 0.34, life: 0, maxLife: 1.2, rgb: [167, 139, 250] });
      pulseWaves.push({ x, y, r: 4, maxR: Math.min(width, height) * 0.24, life: -0.14, maxLife: 1.05, rgb: [118, 169, 250] });
      impulseSpring(springs.bodyLift, 1.35);
      impulseSpring(springs.headRoll, -1.6);
      impulseSpring(springs.hairLag, 2.2);
    } else if (act === 'happy') {
      spawnSparkleBurst(x, y, 14, [[118, 214, 255], [250, 204, 21], [167, 139, 250]]);
      impulseSpring(springs.bodyLift, 2.4);
      impulseSpring(springs.headRoll, (Math.random() > 0.5 ? 1 : -1) * 2.1);
      impulseSpring(springs.poseScale, 0.24);
    } else if (act === 'shy') {
      blushAlpha = 1.0;
      impulseSpring(springs.headPitch, 2.6);
      impulseSpring(springs.headRoll, (Math.random() > 0.5 ? 1 : -1) * 2.8);
      impulseSpring(springs.bodyLift, -1.5);
      impulseSpring(springs.poseScale, -0.26);
      spawnHeartBurst(x, y - 16, 10);
      spawnSparkleBurst(x, y, 8, [[251, 146, 178], [244, 180, 255], [238, 243, 255]]);
    } else if (act === 'focus') {
      pulseWaves.push({ x, y: y + 24, r: 10, maxR: Math.min(width, height) * 0.28, life: 0, maxLife: 0.95, rgb: [61, 217, 179] });
      impulseSpring(springs.headPitch, 0.9);
      impulseSpring(springs.poseScale, -0.12);
    } else if (act === 'think') {
      spawnSparkleBurst(x + 26, y - 24, 7, [[167, 139, 250], [196, 212, 255]]);
      impulseSpring(springs.headRoll, 1.9);
      impulseSpring(springs.headPitch, 1.0);
    } else if (act === 'alert') {
      pulseWaves.push({ x, y, r: 12, maxR: Math.min(width, height) * 0.30, life: 0, maxLife: 0.9, rgb: [245, 184, 65] });
      impulseSpring(springs.bodyLift, 1.6);
      impulseSpring(springs.headPitch, -1.2);
      impulseSpring(springs.poseScale, 0.16);
    }
  }

  function applyPoseTransition(act, { silentBurst = false, cx = null, cy = null } = {}) {
    const changed = act !== currentAction;
    if (changed) {
      prevAction = currentAction;
      currentAction = act;
      actionBlend = reducedMotion ? 1 : 0;
      transitionShimmer = reducedMotion ? 0 : 1;
      compDirty = true;
      // Subtle anticipation-like scale compression -> elastic bloom on pose change
      if (!reducedMotion) {
        impulseSpring(springs.poseScale, -0.18);
        impulseSpring(springs.hairLag, (act === 'butterfly' || act === 'happy' ? 1.5 : -0.9));
      }
    }
    if (act === 'shy') blushAlpha = Math.max(blushAlpha, 1.0);
    if (!silentBurst) spawnActionBurst(act, cx, cy);
    return changed;
  }

  function setAction(nextAction, optsArg = {}) {
    const act = normalizeActionName(nextAction);
    const {
      durationMs = 0,
      lock = false,
      silent = false,
      speakText = '',
      level = 'info',
      cx = null,
      cy = null,
      keepSequence = false,
    } = optsArg || {};

    if (!keepSequence && activeSequence) {
      stopSequence(true);
    }

    if (lock) {
      lockedAction = act === 'idle' ? null : act;
    }

    const changed = applyPoseTransition(act, { silentBurst: false, cx, cy });

    if (durationMs > 0) {
      actionRevertAt = elapsed + Math.max(600, Number(durationMs)) / 1000;
    } else if (lock || act === 'idle') {
      actionRevertAt = 0;
    }

    if (!silent) {
      const text = speakText || (changed || lock ? pickThemeAwareLine(act) : '');
      if (text) {
        const msgLv = act === 'alert' ? 'warn' : (act === 'happy' || act === 'focus' ? 'ok' : level);
        speak(text, Math.max(2400, Math.min(4400, durationMs || 3000)), msgLv);
      }
    }

    onActionChange({ action: currentAction, locked: Boolean(lockedAction), prev: prevAction });

    if (externalAdapter && typeof externalAdapter.setAction === 'function') {
      try { externalAdapter.setAction(currentAction, optsArg); } catch {}
    }
    return currentAction;
  }

  function setMood(nextMood) {
    const valid = ['ok', 'warn', 'bad', 'busy'];
    mood = valid.includes(nextMood) ? nextMood : 'ok';
    if (externalAdapter && typeof externalAdapter.setMood === 'function') {
      try { externalAdapter.setMood(mood); } catch {}
    }
  }

  function computeSystemAction() {
    if (statusData.badCount > 0 || mood === 'bad') return 'alert';
    if (statusData.warnCount > 0 || (statusData.watermarkPct != null && statusData.watermarkPct >= 80)) return 'alert';
    if (statusData.llmBusy || statusData.busy || Number(statusData.activeTurns || 0) > 0 || mood === 'busy') return 'focus';
    if (Number(statusData.idleSec || 0) >= 180 && Number(statusData.hostsConnected || 0) === 0) return 'sleepy';
    return 'idle';
  }

  function setStatus(data = {}) {
    statusData = { ...statusData, ...(data || {}) };
    if (data && data.mood) {
      setMood(data.mood);
    } else if (statusData.badCount > 0) {
      setMood('bad');
    } else if (statusData.warnCount > 0 || (statusData.watermarkPct != null && statusData.watermarkPct >= 75)) {
      setMood('warn');
    } else if (statusData.llmBusy || statusData.busy || Number(statusData.activeTurns || 0) > 0) {
      setMood('busy');
    } else {
      setMood('ok');
    }

    const desired = computeSystemAction();
    const prevAuto = autoSystemAction;
    autoSystemAction = desired;

    if (!activeSequence && !lockedAction && (actionRevertAt === 0 || elapsed >= actionRevertAt) && desired !== currentAction) {
      const announce = prevAuto !== desired && (desired === 'alert' || desired === 'focus');
      setAction(desired, {
        silent: !announce,
        speakText: desired === 'alert'
          ? '⚡ 侦测到运行体征波动，已进入警觉态监护。'
          : (desired === 'focus' ? '◎ 检测到推理或会话活跃，已切换至星轨专注运算态。' : ''),
      });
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

  // ── Particle Spawners (Burst, Hearts, Sparkles, Guided Bezier, Double-Helix) ─
  function spawnButterflyBurst(cx, cy, count = 12) {
    for (let i = 0; i < count; i++) {
      const a = -Math.PI * 0.85 + Math.random() * Math.PI * 0.7 - Math.PI * 0.08;
      const spd = 45 + Math.random() * 98;
      burstParticles.push({
        x: cx + (Math.random() - 0.5) * 34,
        y: cy + (Math.random() - 0.5) * 22,
        vx: Math.cos(a) * spd + (Math.random() - 0.5) * 35,
        vy: Math.sin(a) * spd - 26,
        life: 0,
        maxLife: 1.55 + Math.random() * 1.15,
        size: 5 + Math.random() * 4.5,
        flap: Math.random() * Math.PI * 2,
        rgb: i % 3 === 0 ? [61, 217, 179] : (i % 2 === 0 ? [118, 169, 250] : [167, 139, 250]),
      });
    }
  }

  function spawnHeartBurst(cx, cy, count = 9) {
    for (let i = 0; i < count; i++) {
      fxParticles.push({
        kind: 'heart',
        x: cx + (Math.random() - 0.5) * 56,
        y: cy + (Math.random() - 0.5) * 22,
        vx: (Math.random() - 0.5) * 36,
        vy: -34 - Math.random() * 46,
        rot: (Math.random() - 0.5) * 0.45,
        vRot: (Math.random() - 0.5) * 1.2,
        size: 6.5 + Math.random() * 4.5,
        life: 0,
        maxLife: 1.35 + Math.random() * 0.75,
        rgb: i % 2 === 0 ? [251, 146, 178] : [232, 121, 249],
      });
    }
  }

  function spawnSparkleBurst(cx, cy, count = 12, palette = [[118, 169, 250], [167, 139, 250], [238, 243, 255]]) {
    for (let i = 0; i < count; i++) {
      const a = Math.random() * Math.PI * 2;
      const spd = 28 + Math.random() * 72;
      fxParticles.push({
        kind: 'sparkle',
        x: cx + (Math.random() - 0.5) * 36,
        y: cy + (Math.random() - 0.5) * 32,
        vx: Math.cos(a) * spd,
        vy: Math.sin(a) * spd - 16,
        rot: Math.random() * Math.PI,
        vRot: (Math.random() - 0.5) * 3.5,
        size: 3.5 + Math.random() * 4.2,
        life: 0,
        maxLife: 0.95 + Math.random() * 0.75,
        rgb: palette[i % palette.length],
      });
    }
  }

  function spawnBezierMemoryButterflies(meta = {}) {
    const start = getHairpinScreenPos();
    const end = getCapsuleTargetPos(meta);
    const dx = end.x - start.x;
    const dy = end.y - start.y;
    const count = 5;
    for (let i = 0; i < count; i++) {
      const spread = (i - (count - 1) * 0.5) * 34;
      const c1x = start.x + dx * 0.24 - 45 + spread * 0.6;
      const c1y = Math.min(start.y, end.y) - 65 - i * 16;
      const c2x = start.x + dx * 0.74 + spread * 0.45;
      const c2y = end.y - 42 + (i % 2 === 0 ? -24 : 26);
      bezierButterflies.push({
        p0x: start.x + (i - 2) * 5,
        p0y: start.y + (i - 2) * 4,
        p1x: c1x,
        p1y: c1y,
        p2x: c2x,
        p2y: c2y,
        p3x: end.x + (i - 2) * 10,
        p3y: end.y + (i - 2) * 6,
        delay: i * 0.085,
        life: -i * 0.085,
        duration: 0.88 + i * 0.05,
        size: i === 0 ? 10.5 : 6.8 + (i % 3) * 1.4,
        flap: i * 1.3,
        rgb: i % 2 === 0 ? [118, 186, 255] : [167, 139, 250],
        trail: [],
        arrivedBurst: false,
      });
    }
  }

  function spawnDoubleHelixButterflies(count = 14) {
    for (let i = 0; i < count; i++) {
      const strand = i % 2; // 0 or 1 -> opposite phase double helix
      spiralButterflies.push({
        strand,
        baseAngle: strand * Math.PI + (i * 0.45),
        life: -i * 0.055,
        duration: 2.35 + (i % 3) * 0.28,
        yStart: 0.36 - (i % 4) * 0.06,
        yEnd: -0.58 - (i % 3) * 0.08,
        radiusMul: 0.62 + (i % 3) * 0.14,
        size: 6.2 + (i % 3) * 2.1,
        flap: i * 1.2,
        rgb: strand === 0 ? [118, 178, 255] : [175, 139, 255],
      });
    }
  }

  // ── Choreographed Multi-Stage Motion Sequences ─────────────────────────────
  function buildSequenceSteps(name, meta = {}) {
    if (name === 'proactive_memory') {
      const snippet = String(meta.snippet || meta.summary || '').trim().replace(/\s+/g, ' ');
      const shortPreview = snippet
        ? (snippet.length > 34 ? snippet.slice(0, 34) + '…' : snippet)
        : '捕捉到一条高关联上下文记忆';
      const ptrTxt = meta.ptr ? ` [${String(meta.ptr).slice(0, 26)}]` : '';
      return [
        {
          // Stage 1: 0.45s Anticipation — side-tilt contemplation + ring converges toward hairpin
          duration: 0.45,
          action: 'think',
          silentBurst: true,
          targets: { yaw: 0.16, pitch: 0.18, roll: 0.36, sway: 0.10, lift: -0.10, camDx: -0.015, camDy: 0.008, camDs: 0.03 },
          impulse: { headRoll: 1.6, headPitch: 1.2, poseScale: -0.20, hairLag: -1.3 },
          blink: 'single',
          fx: 'convergeRing',
          event: 'proactive:think',
        },
        {
          // Stage 2: 0.95s Action Peak — crystal butterflies arc along Bezier curve to top-right capsule
          duration: 0.95,
          action: 'butterfly',
          silentBurst: true,
          targets: { yaw: 0.24, pitch: -0.18, roll: -0.22, sway: -0.14, lift: 0.28, camDx: -0.028, camDy: -0.01, camDs: 0.055 },
          impulse: { headYaw: 1.8, headPitch: -1.9, headRoll: -2.1, bodyLift: 2.2, hairLag: 2.8, skirtLag: 1.4, poseScale: 0.22 },
          fx: 'bezierButterflyToCapsule',
          event: 'proactive:launch',
        },
        {
          // Stage 3: 0.85s Resolution — happy bloom + speak summary + highlight capsule
          duration: 0.85,
          action: 'happy',
          silentBurst: false,
          targets: { yaw: -0.14, pitch: -0.10, roll: -0.14, sway: 0.12, lift: 0.22, camDx: -0.01, camDy: 0, camDs: 0.025 },
          impulse: { headRoll: -1.5, bodyLift: 2.0, poseScale: 0.24, hairLag: -1.6 },
          speech: { text: `✦ 主动联想命中：${shortPreview}${ptrTxt}`, durationMs: 3800, level: 'ok' },
          fx: 'happySparkles',
          event: 'proactive:reveal',
        },
        {
          // Stage 4: 0.55s Follow-Through — silky settle to idle / system pose
          duration: 0.55,
          action: 'restore',
          silentBurst: true,
          targets: { yaw: 0, pitch: 0, roll: 0, sway: 0, lift: 0, camDx: 0, camDy: 0, camDs: 0 },
          impulse: { bodyLift: -0.45, hairLag: 0.65 },
          event: 'proactive:settle',
        },
      ];
    }

    if (name === 'layer_inspect') {
      const dimKey = normalizeDimId(meta.layerKey || activeDim);
      const preset = DIM_CAMERA[dimKey] || DIM_CAMERA.overview;
      const targetAct = preset.action || 'idle';
      const customSpeech = meta.speechText || LAYER_SPEECH[dimKey] || `${preset.label} 已切入 ✦`;
      return [
        {
          // Stage 1: 0.24s Anticipation — gentle nod & subtle forward lean
          duration: 0.24,
          action: null,
          silentBurst: true,
          targets: { yaw: 0, pitch: 0.30, roll: preset.tilt * 4.0, sway: 0.06, lift: -0.14, camDs: -0.015 },
          impulse: { headPitch: 2.2, bodyLift: -1.2, poseScale: -0.18 },
          blink: 'single',
          event: 'layer:anticipation',
        },
        {
          // Stage 2: 1.65s Layer Signature Pose + Spectral Orbit Halo + One-Shot Camera Push
          duration: 1.65,
          action: targetAct,
          silentBurst: false,
          targets: {
            yaw: dimKey === 'echo' ? 0.18 : (dimKey === 'capability' ? -0.16 : 0.06),
            pitch: dimKey === 'vital' ? 0.06 : -0.10,
            roll: preset.tilt * 7.5,
            sway: dimKey === 'events' ? -0.14 : 0.08,
            lift: 0.18,
            camDs: 0.032,
          },
          impulse: {
            headPitch: -1.8,
            headRoll: (preset.tilt >= 0 ? 1 : -1) * 1.9,
            bodyLift: 1.8,
            hairLag: 2.2,
            skirtLag: 1.1,
            poseScale: 0.22,
          },
          fx: 'layerHaloExpand',
          speech: meta.silent ? null : { text: customSpeech, durationMs: 3000, level: meta.level || 'info' },
          event: 'layer:peak',
        },
        {
          // Stage 3: 0.45s Follow-Through — settle gracefully while keeping layer focus
          duration: 0.45,
          action: 'restore',
          silentBurst: true,
          targets: { yaw: 0, pitch: 0, roll: 0, sway: 0, lift: 0, camDx: 0, camDy: 0, camDs: 0 },
          impulse: { hairLag: -0.7 },
          event: 'layer:settle',
        },
      ];
    }

    if (name === 'headpat_combo') {
      const dir = Math.random() > 0.5 ? 1 : -1;
      return [
        {
          // Stage 1: 0.30s Impact — damped head compress + eyes closed + cheek blush & hearts
          duration: 0.30,
          action: 'shy',
          silentBurst: true,
          targets: { yaw: -0.10 * dir, pitch: 0.48, roll: 0.36 * dir, sway: 0.14 * dir, lift: -0.28, camDs: 0.025 },
          impulse: { headPitch: 3.6, headRoll: 2.8 * dir, bodyLift: -2.4, poseScale: -0.34, hairLag: -2.4 * dir },
          holdBlink: true,
          blush: 1.0,
          fx: 'heartBlush',
          event: 'headpat:press',
        },
        {
          // Stage 2: 0.95s Rebound — look up, double-blink, playful hairpin sway + line
          duration: 0.95,
          action: 'shy',
          silentBurst: true,
          targets: { yaw: 0.14 * dir, pitch: -0.14, roll: -0.32 * dir, sway: -0.12 * dir, lift: 0.22, camDs: 0.015 },
          impulse: { headPitch: -2.6, headRoll: -3.4 * dir, bodyLift: 2.2, poseScale: 0.28, hairLag: 3.2 * dir, skirtLag: 1.5 * dir },
          blink: 'double',
          blush: 0.96,
          speech: { text: meta.speakText || pickLine('shy'), durationMs: 3400, level: 'info' },
          event: 'headpat:shake',
        },
        {
          // Stage 3: 1.45s Lingering Shy Follow-Through
          duration: 1.45,
          action: 'shy',
          silentBurst: true,
          targets: { yaw: -0.06 * dir, pitch: 0.06, roll: 0.14 * dir, sway: 0.05 * dir, lift: 0.04, camDs: 0 },
          impulse: { headRoll: 1.2 * dir, hairLag: -1.4 * dir },
          blush: 0.72,
          event: 'headpat:linger',
        },
        {
          // Stage 4: 0.55s Soft Return
          duration: 0.55,
          action: 'restore',
          silentBurst: true,
          targets: { yaw: 0, pitch: 0, roll: 0, sway: 0, lift: 0, camDs: 0 },
          event: 'headpat:settle',
        },
      ];
    }

    if (name === 'hairpin_summon') {
      return [
        {
          // Stage 1: 0.34s Anticipation — tilt head right to reveal left-temple butterfly hairpin
          duration: 0.34,
          action: null,
          silentBurst: true,
          targets: { yaw: 0.34, pitch: -0.08, roll: -0.36, sway: -0.10, lift: -0.08, camDx: 0.018, camDs: 0.045 },
          impulse: { headYaw: 2.4, headRoll: -2.6, poseScale: -0.16, hairLag: 2.1 },
          blink: 'single',
          fx: 'hairpinCharge',
          event: 'hairpin:reveal',
        },
        {
          // Stage 2: 1.85s Butterfly Summon — double-helix orbital butterfly swarm rises around avatar
          duration: 1.85,
          action: 'butterfly',
          silentBurst: false,
          targets: { yaw: 0.14, pitch: -0.14, roll: -0.18, sway: 0.12, lift: 0.24, camDx: -0.012, camDs: 0.035 },
          impulse: { headRoll: 1.6, bodyLift: 2.3, poseScale: 0.24, hairLag: -2.6, skirtLag: -1.5 },
          fx: 'spiralButterflies',
          speech: {
            text: meta.speakText || '🦋 左鬓晶蝶被唤醒！双螺旋蝶阵正沿月辉星轨翩跹而起 ✦',
            durationMs: 4000,
            level: 'info',
          },
          event: 'hairpin:summon',
        },
        {
          // Stage 3: 1.10s Stardust Float & Follow-Through
          duration: 1.10,
          action: 'butterfly',
          silentBurst: true,
          targets: { yaw: -0.06, pitch: 0, roll: 0.08, sway: -0.05, lift: 0.08, camDs: 0.01 },
          impulse: { hairLag: 1.2 },
          event: 'hairpin:drift',
        },
        {
          // Stage 4: 0.55s Graceful Settle
          duration: 0.55,
          action: 'restore',
          silentBurst: true,
          targets: { yaw: 0, pitch: 0, roll: 0, sway: 0, lift: 0, camDx: 0, camDy: 0, camDs: 0 },
          event: 'hairpin:settle',
        },
      ];
    }

    if (name === 'deep_focus_cruise') {
      return [
        {
          // Stage 1: 0.26s Anticipation — gather focus
          duration: 0.26,
          action: null,
          silentBurst: true,
          targets: { yaw: 0, pitch: 0.18, roll: 0, sway: 0, lift: -0.10, camDs: 0.02 },
          impulse: { headPitch: 1.7, poseScale: -0.16 },
          blink: 'single',
          event: 'focus:gather',
        },
        {
          // Stage 2: 1.90s Holographic Tick Rings Expand + Deep Calculation Cruise
          duration: 1.90,
          action: 'focus',
          silentBurst: false,
          targets: { yaw: -0.10, pitch: 0.05, roll: -0.08, sway: -0.06, lift: 0.10, camDs: 0.045 },
          impulse: { headPitch: -1.1, bodyLift: 1.2, poseScale: 0.18, hairLag: 1.4 },
          holoTicks: 1,
          speech: {
            text: meta.speakText || '◎ 星轨刻度环已锁相，进入深度运算巡航态。',
            durationMs: 3600,
            level: 'ok',
          },
          event: 'focus:cruiseA',
        },
        {
          // Stage 3: 1.90s Rhythmic Focus Blink & Slight Counter-Pan
          duration: 1.90,
          action: 'focus',
          silentBurst: true,
          targets: { yaw: 0.12, pitch: 0.02, roll: 0.07, sway: 0.06, lift: 0.06, camDs: 0.035 },
          impulse: { headYaw: 1.2, hairLag: -1.2 },
          blink: 'double',
          holoTicks: 1,
          event: 'focus:cruiseB',
        },
        {
          // Stage 4: 0.55s Smooth Settle
          duration: 0.55,
          action: 'restore',
          silentBurst: true,
          targets: { yaw: 0, pitch: 0, roll: 0, sway: 0, lift: 0, camDs: 0 },
          holoTicks: 0,
          event: 'focus:settle',
        },
      ];
    }

    return null;
  }

  function enterSequenceStep(seq, idx) {
    const step = seq.steps[idx];
    if (!step) return;
    seq.idx = idx;
    seq.stepTime = 0;

    // Reset step-scoped override targets smoothly
    const tg = step.targets || {};
    seqTargetOverrides.yaw = tg.yaw || 0;
    seqTargetOverrides.pitch = tg.pitch || 0;
    seqTargetOverrides.roll = tg.roll || 0;
    seqTargetOverrides.sway = tg.sway || 0;
    seqTargetOverrides.lift = tg.lift || 0;
    seqTargetOverrides.camDx = tg.camDx || 0;
    seqTargetOverrides.camDy = tg.camDy || 0;
    seqTargetOverrides.camDs = tg.camDs || 0;
    seqTargetOverrides.holdBlink = Boolean(step.holdBlink);
    seqTargetOverrides.holoTicks = step.holoTicks || 0;
    seqTargetOverrides.convergeActive = step.fx === 'convergeRing';
    seqTargetOverrides.convergeProgress = 0;

    // Apply pose transition if specified
    if (step.action === 'restore') {
      const targetAct = seq.restoreAction || lockedAction || autoSystemAction || 'idle';
      applyPoseTransition(targetAct, { silentBurst: true });
      onActionChange({ action: currentAction, locked: Boolean(lockedAction), prev: prevAction });
    } else if (step.action) {
      const act = normalizeActionName(step.action);
      applyPoseTransition(act, { silentBurst: Boolean(step.silentBurst), cx: seq.meta?.cx, cy: seq.meta?.cy });
      onActionChange({ action: currentAction, locked: Boolean(lockedAction), prev: prevAction });
    }

    // Inject spring impulses for crisp anticipation / peak / follow-through
    if (step.impulse && !reducedMotion) {
      for (const [key, dv] of Object.entries(step.impulse)) {
        if (springs[key]) impulseSpring(springs[key], dv);
      }
    }

    if (step.blush != null) {
      blushAlpha = Math.max(blushAlpha, step.blush);
    }

    if (step.blink === 'single') {
      blinkPhase = 0.001;
      blinkDur = 0.13;
    } else if (step.blink === 'double') {
      blinkPhase = 0.001;
      blinkDur = 0.12;
      doubleBlinkQueued = true;
    }

    // Trigger bespoke choreographed visual FX
    const hp = getHairpinScreenPos();
    const cx = lastDrawRect.valid ? lastDrawRect.x + lastDrawRect.w * 0.5 : width * 0.5;
    const cy = lastDrawRect.valid ? lastDrawRect.y + lastDrawRect.h * 0.34 : height * 0.42;

    if (step.fx === 'convergeRing') {
      pulseWaves.push({ x: hp.x, y: hp.y, r: Math.min(width, height) * 0.24, maxR: 6, life: 0, maxLife: 0.46, rgb: [167, 139, 250] });
      spawnSparkleBurst(hp.x, hp.y, 7, [[167, 139, 250], [196, 212, 255]]);
    } else if (step.fx === 'bezierButterflyToCapsule') {
      spawnBezierMemoryButterflies(seq.meta);
      pulseWaves.push({ x: hp.x, y: hp.y, r: 6, maxR: Math.min(width, height) * 0.26, life: 0, maxLife: 0.95, rgb: [118, 169, 250] });
    } else if (step.fx === 'happySparkles') {
      const cap = getCapsuleTargetPos(seq.meta);
      spawnSparkleBurst(cap.x, cap.y, 10, [[118, 214, 255], [167, 139, 250], [61, 217, 179]]);
    } else if (step.fx === 'heartBlush') {
      spawnHeartBurst(cx, cy - 18, 12);
      spawnSparkleBurst(cx, cy - 4, 8, [[251, 146, 178], [244, 180, 255]]);
    } else if (step.fx === 'hairpinCharge') {
      pulseWaves.push({ x: hp.x, y: hp.y, r: 4, maxR: 72, life: 0, maxLife: 0.42, rgb: [167, 139, 250] });
      spawnSparkleBurst(hp.x, hp.y, 9, [[118, 169, 250], [167, 139, 250], [238, 243, 255]]);
    } else if (step.fx === 'spiralButterflies') {
      spawnDoubleHelixButterflies(14);
      pulseWaves.push({ x: cx, y: cy + 16, r: 10, maxR: Math.min(width, height) * 0.36, life: 0, maxLife: 1.25, rgb: [167, 139, 250] });
    } else if (step.fx === 'layerHaloExpand') {
      const dimPreset = DIM_CAMERA[normalizeDimId(seq.meta?.layerKey || activeDim)] || DIM_CAMERA.overview;
      pulseWaves.push({ x: cx, y: cy + 18, r: 10, maxR: Math.min(width, height) * 0.36, life: 0, maxLife: 1.15, rgb: dimPreset.rgb });
      pulseWaves.push({ x: cx, y: cy + 18, r: 4, maxR: Math.min(width, height) * 0.24, life: -0.14, maxLife: 1.0, rgb: [238, 243, 255] });
    }

    if (step.speech && step.speech.text) {
      speak(step.speech.text, step.speech.durationMs || 3200, step.speech.level || 'info');
    }

    if (step.event) {
      onSequenceEvent({ sequence: seq.name, event: step.event, stepIdx: idx, meta: seq.meta });
    }
  }

  function stopSequence(interrupted = false) {
    if (!activeSequence) return;
    const ended = activeSequence;
    activeSequence = null;
    seqTargetOverrides = {
      yaw: 0,
      pitch: 0,
      roll: 0,
      sway: 0,
      lift: 0,
      camDx: 0,
      camDy: 0,
      camDs: 0,
      holdBlink: false,
      holoTicks: 0,
      convergeProgress: 0,
      convergeActive: false,
    };
    if (!interrupted && ended.meta && typeof ended.meta.onComplete === 'function') {
      try { ended.meta.onComplete(ended.name); } catch {}
    }
    onSequenceEvent({ sequence: ended.name, event: interrupted ? 'interrupted' : 'complete', meta: ended.meta });
  }

  function playSequence(sequenceName, meta = {}) {
    const steps = buildSequenceSteps(sequenceName, meta || {});
    if (!steps || !steps.length) return false;

    if (activeSequence) stopSequence(true);
    actionRevertAt = 0;

    activeSequence = {
      name: sequenceName,
      steps,
      idx: 0,
      stepTime: 0,
      meta: meta || {},
      restoreAction: meta && meta.restoreAction ? normalizeActionName(meta.restoreAction) : null,
    };
    enterSequenceStep(activeSequence, 0);

    if (externalAdapter && typeof externalAdapter.playSequence === 'function') {
      try { externalAdapter.playSequence(sequenceName, meta); } catch {}
    }
    return true;
  }

  function triggerProactiveMemory(pushPayload = {}) {
    const payload = pushPayload && typeof pushPayload === 'object' ? pushPayload : {};
    lockedAction = null;
    playSequence('proactive_memory', {
      ...payload,
      restoreAction: autoSystemAction || 'idle',
    });
    if (externalAdapter && typeof externalAdapter.triggerProactiveMemory === 'function') {
      try { externalAdapter.triggerProactiveMemory(payload); } catch {}
    }
    return true;
  }

  function focusSoulLayer(layerKey, layerData = {}) {
    const norm = normalizeDimId(layerKey);
    focusDimension(norm);
    const data = layerData && typeof layerData === 'object' ? layerData : {};
    const dimPreset = DIM_CAMERA[norm] || DIM_CAMERA.overview;
    const silent = Boolean(data.silent);
    const customSpeech = data.speechText || (data.summary ? `${dimPreset.label}：${data.summary}` : '');

    // Trigger choreographed layer inspection sequence (nod anticipation -> layer pose & spectral ring)
    playSequence('layer_inspect', {
      layerKey: norm,
      layerData: data,
      silent,
      speechText: customSpeech,
      level: data.level || 'info',
      restoreAction: norm === 'overview' ? (lockedAction || autoSystemAction || 'idle') : dimPreset.action,
    });

    if (externalAdapter && typeof externalAdapter.focusSoulLayer === 'function') {
      try { externalAdapter.focusSoulLayer(norm, data); } catch {}
    }
    return norm;
  }

  function triggerInteraction(zone, screenX, screenY) {
    const cx = screenX != null ? screenX : lastDrawRect.x + lastDrawRect.w * 0.5;
    const cy = screenY != null ? screenY : lastDrawRect.y + lastDrawRect.h * 0.3;

    if (zone === 'hairpin' || zone === 'butterfly') {
      lockedAction = null;
      playSequence('hairpin_summon', { cx, cy });
    } else if (zone === 'head' || zone === 'headpat') {
      lockedAction = null;
      playSequence('headpat_combo', { cx, cy });
    } else if (zone === 'cheek') {
      blushAlpha = 1.0;
      blinkPhase = 0.001;
      blinkDur = 0.13;
      doubleBlinkQueued = true;
      const dir = targetPtrX >= 0 ? 1 : -1;
      impulseSpring(springs.headRoll, 2.2 * dir);
      impulseSpring(springs.headYaw, -1.6 * dir);
      impulseSpring(springs.hairLag, -2.0 * dir);
      spawnSparkleBurst(cx, cy, 6, [[251, 146, 178], [238, 243, 255]]);
      speak('嗯？戳脸颊的话，我会更认真听你说话的～', 2600, 'info');
    } else if (zone === 'body' || zone === 'shoulder') {
      lockedAction = null;
      const pool = ['happy', 'think', 'focus'];
      lastBodyGreetIdx = (lastBodyGreetIdx + 1) % pool.length;
      const nextAct = pool[lastBodyGreetIdx];
      if (nextAct === 'focus') {
        playSequence('deep_focus_cruise', { cx, cy });
      } else {
        setAction(nextAct, { durationMs: 4200, cx, cy });
      }
    } else if (zone === 'heart') {
      const waveRgb = STATUS_RGB[mood] || STATUS_RGB.ok;
      pulseWaves.push({ x: cx, y: cy, r: 10, maxR: Math.min(width, height) * 0.34, life: 0, maxLife: 1.15, rgb: waveRgb });
      pulseWaves.push({ x: cx, y: cy, r: 4, maxR: Math.min(width, height) * 0.24, life: -0.14, maxLife: 1.05, rgb: [118, 169, 250] });
      impulseSpring(springs.bodyLift, 1.5);
      impulseSpring(springs.poseScale, 0.22);
      const wmTxt = statusData.watermarkPct != null ? `本会话水位 ${Math.round(statusData.watermarkPct)}%` : '水位暂未接入';
      const hostTxt = statusData.hostsConnected > 0 ? `${statusData.hostsConnected} 台宿主在线` : '当前 0 宿主连入通道';
      const healthTxt = statusData.badCount > 0
        ? `发现 ${statusData.badCount} 项异常，建议关注右侧抽屉`
        : statusData.warnCount > 0
          ? `有 ${statusData.warnCount} 项需要注意`
          : '全部核心体征健康运行中';
      speak(`${wmTxt} · ${hostTxt} · ${healthTxt}`, 3600, mood === 'bad' ? 'bad' : mood === 'warn' ? 'warn' : 'ok');
    }

    onInteract({ zone, action: currentAction, x: cx, y: cy });
  }

  function triggerFederationButterfly(info = {}) {
    const cx = lastDrawRect.valid ? lastDrawRect.x + lastDrawRect.w * 0.5 : width * 0.5;
    const cy = lastDrawRect.valid ? lastDrawRect.y + lastDrawRect.h * 0.28 : height * 0.36;
    lockedAction = null;
    const from = String((info && (info.from || info.fromPeer || info.peer)) || '外部平台').slice(0, 28);
    const topic = String((info && info.topic) || '').trim().slice(0, 32);
    const preview = String((info && (info.preview || info.body || info.summary)) || '').trim().slice(0, 44);
    const msg = topic
      ? `🦋 收到来自 ${from} 的跨平台协作消息 [${topic}]`
      : (preview ? `🦋 收到来自 ${from} 的信使：${preview}` : `🦋 收到来自 ${from} 的跨平台协作消息 ✦`);

    playSequence('hairpin_summon', { cx, cy, speakText: msg });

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
    if (nx < 0.12 || nx > 0.88) return;

    // 1. Left-temple butterfly hairpin hotspot
    const hx = rig.hairpinLeftX ?? DEFAULT_RIG.hairpinLeftX;
    const hy = rig.hairpinLeftY ?? DEFAULT_RIG.hairpinLeftY;
    const hpDist = Math.hypot((nx - hx) / 0.13, (ny - hy) / 0.095);
    if (hpDist <= 1.0) {
      triggerInteraction('hairpin', x, y);
      return;
    }

    // 2. Top of head -> headpat_combo
    if (ny < rig.eyeY - 0.012) {
      triggerInteraction('headpat', x, y);
      return;
    }

    // 3. Cheek zone
    if (ny < rig.mouthY + 0.065) {
      triggerInteraction('cheek', x, y);
      return;
    }

    // 4. Heart core vs shoulder/body greeting
    const heartY = (rig.shoulderY + rig.waistY) * 0.5;
    if (Math.abs(nx - 0.5) < 0.13 && Math.abs(ny - heartY) < 0.09) {
      triggerInteraction('heart', x, y);
    } else if (ny < rig.waistY + 0.18) {
      triggerInteraction('body', x, y);
    } else {
      spawnButterflyBurst(x, y, 8);
      impulseSpring(springs.skirtLag, nx < 0.5 ? -2.2 : 2.2);
      impulseSpring(springs.bodySway, nx < 0.5 ? -0.9 : 0.9);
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
  window.addEventListener('as-theme-change', onThemeChangeEvent);
  applyTheme(null);

  // ── 9-State Expression & Action Compositor (cached offscreen canvas) ───────
  function updateCompositor() {
    if (!imgs.base) return;
    const needUpdate =
      compDirty ||
      Math.abs(blinkVal - lastCompState.blink) > 0.015 ||
      Math.abs(mouthVal - lastCompState.mouth) > 0.018 ||
      Math.abs(alertMix - lastCompState.alert) > 0.015 ||
      currentAction !== lastCompState.action ||
      prevAction !== lastCompState.prevAction ||
      Math.abs(actionBlend - lastCompState.blend) > 0.012;

    if (!needUpdate) return;
    compDirty = false;
    lastCompState = {
      blink: blinkVal,
      mouth: mouthVal,
      alert: alertMix,
      action: currentAction,
      prevAction,
      blend: actionBlend,
    };

    const cw = compCanvas.width;
    const ch = compCanvas.height;
    compCtx.clearRect(0, 0, cw, ch);

    const curImg = resolveActionImage(currentAction) || imgs.base;
    const oldImg = resolveActionImage(prevAction) || imgs.base;
    const smoothK = smoothstep(0, 1, actionBlend);

    // Layer 0: Silky optical cross-fade with slight complementary scale easing
    if (smoothK < 0.992 && oldImg && oldImg !== curImg) {
      const oldScale = 1 + (1 - smoothK) * 0.004;
      const newScale = 1 + (1 - smoothK) * -0.006;
      compCtx.save();
      compCtx.globalAlpha = 1 - smoothK;
      compCtx.translate(cw * 0.5, ch * 0.5);
      compCtx.scale(oldScale, oldScale);
      compCtx.drawImage(oldImg, -cw * 0.5, -ch * 0.5, cw, ch);
      compCtx.restore();

      compCtx.save();
      compCtx.globalAlpha = smoothK;
      compCtx.translate(cw * 0.5, ch * 0.5);
      compCtx.scale(newScale, newScale);
      compCtx.drawImage(curImg, -cw * 0.5, -ch * 0.5, cw, ch);
      compCtx.restore();
    } else {
      compCtx.globalAlpha = 1;
      compCtx.drawImage(curImg, 0, 0, cw, ch);
    }

    // Layer 1: Mood-driven alert blend when in idle base pose
    if (currentAction === 'idle' && alertMix > 0.01 && imgs.alert) {
      compCtx.save();
      compCtx.globalAlpha = clamp(alertMix, 0, 1);
      compCtx.drawImage(imgs.alert, 0, 0, cw, ch);
      compCtx.restore();
    }

    // Layer 2 & 3: Pixel-aligned blink & lip-sync overlays on base-aligned poses
    const profile = ACTION_PROFILES[currentAction] || ACTION_PROFILES.idle;
    const canOverlay = profile.allowOverlayExpressions || isFallbackToBase(currentAction);

    if (canOverlay && !profile.suppressBlink && blinkVal > 0.01 && imgs.eyesClosed) {
      compCtx.save();
      compCtx.beginPath();
      compCtx.ellipse(cw * 0.5, ch * rig.eyeY, cw * 0.28, ch * 0.056, 0, 0, Math.PI * 2);
      compCtx.clip();
      compCtx.globalAlpha = clamp(blinkVal, 0, 1);
      compCtx.drawImage(imgs.eyesClosed, 0, 0, cw, ch);
      compCtx.restore();
    }

    if (canOverlay && mouthVal > 0.01 && imgs.mouthOpen) {
      compCtx.save();
      compCtx.beginPath();
      compCtx.ellipse(cw * 0.5, ch * rig.mouthY, cw * 0.13, ch * 0.044, 0, 0, Math.PI * 2);
      compCtx.clip();
      compCtx.globalAlpha = clamp(mouthVal, 0, 1);
      compCtx.drawImage(imgs.mouthOpen, 0, 0, cw, ch);
      compCtx.restore();
    }
  }

  // ── Background lunar halo, dimension orbits & holographic rings ────────────
  function drawStageBackdrop(cx, cy, radius, t, auraRgb) {
    const sleepyDim = 1 - fxWeights.sleepy * 0.35;

    // 1. Soft lunar halo behind avatar (follows theme companion primary & secondary)
    const zenFade = isZenMode() ? 0.62 : 1;
    const halo = ctx.createRadialGradient(cx, cy * 0.96, radius * 0.08, cx, cy * 0.96, radius * 1.24);
    halo.addColorStop(0, rgba(auraRgb, (0.23 + transitionShimmer * 0.08) * sleepyDim * zenFade));
    halo.addColorStop(0.48, rgba(themePalette.secondaryRgb, 0.12 * sleepyDim * zenFade));
    halo.addColorStop(1, 'rgba(0,0,0,0)');
    ctx.fillStyle = halo;
    ctx.beginPath();
    ctx.arc(cx, cy * 0.96, radius * 1.24, 0, Math.PI * 2);
    ctx.fill();

    // 1b. Starcat Motif Special Stage Layer (Cat-ear prism halo + meteor cat-tail + heterochromia twin arcs)
    if (themePalette.motif === 'starcat' || themePalette.themeId === 'gemini-starcat') {
      const zenScale = isZenMode() ? 0.55 : 1;
      const earBob = isZenMode() ? 0 : Math.sin(t * 2.1) * 3.5;
      const tailWag = isZenMode() ? 0 : Math.sin(t * 1.85) * radius * 0.09 + springs.bodySway.value * 18;
      const ringR = radius * 0.88;

      ctx.save();
      ctx.translate(cx, cy * 0.98);

      // Heterochromia twin spectral arcs (left ice-cyan, right star-pink/gold)
      ctx.lineWidth = 2.0;
      ctx.strokeStyle = rgba(themePalette.primaryRgb, 0.52 * sleepyDim * zenScale);
      ctx.beginPath();
      ctx.arc(0, 0, ringR * 1.04, Math.PI * 0.62, Math.PI * 1.38);
      ctx.stroke();

      ctx.strokeStyle = rgba(themePalette.secondaryRgb, 0.52 * sleepyDim * zenScale);
      ctx.beginPath();
      ctx.arc(0, 0, ringR * 1.04, -Math.PI * 0.38, Math.PI * 0.38);
      ctx.stroke();

      // Delicate holographic cat-ear prism crests on upper-left & upper-right of halo
      for (const side of [-1, 1]) {
        const earCol = side < 0 ? themePalette.primaryRgb : themePalette.secondaryRgb;
        const innerCol = side < 0 ? themePalette.secondaryRgb : themePalette.goldRgb;
        const baseAng = -Math.PI * 0.5 + side * 0.44;
        const bx = Math.cos(baseAng) * ringR;
        const by = Math.sin(baseAng) * ringR + earBob * 0.5;
        const tipX = Math.cos(baseAng + side * 0.06) * (ringR + radius * 0.20);
        const tipY = Math.sin(baseAng + side * 0.06) * (ringR + radius * 0.20) + earBob;
        const p1x = Math.cos(baseAng - 0.14) * ringR;
        const p1y = Math.sin(baseAng - 0.14) * ringR;
        const p2x = Math.cos(baseAng + 0.14) * ringR;
        const p2y = Math.sin(baseAng + 0.14) * ringR;

        const earGrad = ctx.createLinearGradient(bx, by, tipX, tipY);
        earGrad.addColorStop(0, rgba(earCol, 0.06 * zenScale));
        earGrad.addColorStop(1, rgba(earCol, 0.34 * zenScale));
        ctx.fillStyle = earGrad;
        ctx.strokeStyle = rgba(earCol, 0.58 * sleepyDim * zenScale);
        ctx.lineWidth = 1.4;
        ctx.beginPath();
        ctx.moveTo(p1x, p1y);
        ctx.lineTo(tipX, tipY);
        ctx.lineTo(p2x, p2y);
        ctx.closePath();
        ctx.fill();
        ctx.stroke();

        // Inner ear prism shimmer
        ctx.strokeStyle = rgba(innerCol, 0.42 * sleepyDim * zenScale);
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.moveTo(lerp(p1x, bx, 0.42), lerp(p1y, by, 0.42));
        ctx.lineTo(lerp(bx, tipX, 0.68), lerp(by, tipY, 0.68));
        ctx.lineTo(lerp(p2x, bx, 0.42), lerp(p2y, by, 0.42));
        ctx.stroke();
      }

      // Luminous meteor cat-tail ribbon sweeping gracefully from lower-left
      const tStartX = -radius * 0.48;
      const tStartY = radius * 0.56;
      const tCtrlX = -radius * 0.96;
      const tCtrlY = radius * 0.44 + tailWag * 0.6;
      const tEndX = -radius * 1.06 + tailWag * 0.25;
      const tEndY = radius * 0.06 + tailWag;
      const tailGrad = ctx.createLinearGradient(tStartX, tStartY, tEndX, tEndY);
      tailGrad.addColorStop(0, rgba(themePalette.secondaryRgb, 0.04));
      tailGrad.addColorStop(0.55, rgba(themePalette.primaryRgb, 0.36 * sleepyDim * zenScale));
      tailGrad.addColorStop(1, rgba(themePalette.goldRgb, 0.68 * sleepyDim * zenScale));
      ctx.strokeStyle = tailGrad;
      ctx.lineWidth = 2.6;
      ctx.lineCap = 'round';
      ctx.beginPath();
      ctx.moveTo(tStartX, tStartY);
      ctx.quadraticCurveTo(tCtrlX, tCtrlY, tEndX, tEndY);
      ctx.stroke();

      drawSparkleStar(ctx, tEndX, tEndY, 5.2, t * 1.4, themePalette.goldRgb, 0.82 * sleepyDim * zenScale);
      ctx.restore();
    }

    // 2. Primary delicate lunar celestial ring
    ctx.save();
    ctx.translate(cx, cy * 0.98);
    ctx.rotate(t * 0.08 * cam.ringSpeed * (1 + fxWeights.focus * 0.95) + cam.tilt * 0.4);
    ctx.strokeStyle = rgba(auraRgb, 0.25 * sleepyDim * zenFade);
    ctx.lineWidth = 1.25;
    ctx.beginPath();
    ctx.ellipse(0, 0, radius * 0.86, radius * 0.86, 0, 0, Math.PI * 2);
    ctx.stroke();

    ctx.setLineDash([4, 10]);
    ctx.strokeStyle = rgba(themePalette.secondaryRgb, 0.26 * sleepyDim * zenFade);
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.ellipse(0, 0, radius * 0.72, radius * 0.72, 0, 0, Math.PI * 2);
    ctx.stroke();
    ctx.setLineDash([]);

    for (let i = 0; i < 6; i++) {
      const a = (i / 6) * Math.PI * 2 + t * 0.16;
      const rx = Math.cos(a) * radius * 0.86;
      const ry = Math.sin(a) * radius * 0.86;
      ctx.fillStyle = i % 2 === 0 ? rgba(auraRgb, 0.85 * sleepyDim) : rgba([238, 243, 255], 0.75 * sleepyDim);
      ctx.beginPath();
      ctx.arc(rx, ry, i % 2 === 0 ? 2.4 : 1.7, 0, Math.PI * 2);
      ctx.fill();
    }
    ctx.restore();

    // 2b. Action FX: FOCUS / deep_focus_cruise — holographic orbital rings + precision tick dial
    const focusFx = Math.max(fxWeights.focus, holoTicksWeight);
    if (focusFx > 0.02) {
      const fw = focusFx;
      ctx.save();
      ctx.translate(cx, cy * 0.94);

      // Precision celestial tick ring (rotates crisply in deep_focus_cruise)
      ctx.save();
      ctx.rotate(t * 0.14);
      const tickR = radius * 0.94;
      for (let i = 0; i < 48; i++) {
        const a = (i / 48) * Math.PI * 2;
        const major = i % 4 === 0;
        const r0 = tickR - (major ? 7 : 3.5);
        const r1 = tickR + (major ? 3 : 0);
        ctx.strokeStyle = rgba(major ? [61, 217, 179] : [147, 197, 253], (major ? 0.52 : 0.24) * fw);
        ctx.lineWidth = major ? 1.5 : 1;
        ctx.beginPath();
        ctx.moveTo(Math.cos(a) * r0, Math.sin(a) * r0);
        ctx.lineTo(Math.cos(a) * r1, Math.sin(a) * r1);
        ctx.stroke();
      }
      ctx.restore();

      for (let k = 0; k < 2; k++) {
        ctx.save();
        ctx.rotate((k === 0 ? 0.34 : -0.34) + t * (k === 0 ? 0.36 : -0.28));
        ctx.strokeStyle = rgba(k === 0 ? [61, 217, 179] : [118, 169, 250], 0.48 * fw);
        ctx.lineWidth = 1.5;
        ctx.setLineDash(k === 0 ? [10, 6, 3, 6] : [18, 10]);
        ctx.beginPath();
        ctx.ellipse(0, 0, radius * (0.94 + k * 0.12), radius * (0.34 + k * 0.05), 0, 0, Math.PI * 2);
        ctx.stroke();
        ctx.setLineDash([]);
        for (let g = 0; g < 3; g++) {
          const ga = t * (0.9 + k * 0.35) + (g * Math.PI * 2) / 3;
          const gx = Math.cos(ga) * radius * (0.94 + k * 0.12);
          const gy = Math.sin(ga) * radius * (0.34 + k * 0.05);
          ctx.fillStyle = rgba([238, 243, 255], 0.9 * fw);
          ctx.beginPath();
          ctx.arc(gx, gy, 2.8, 0, Math.PI * 2);
          ctx.fill();
        }
        ctx.restore();
      }
      ctx.restore();
    }

    // 2c. Action FX: THINK — floating contemplation halo ring (+ proactive memory convergence)
    if (fxWeights.think > 0.02 || seqTargetOverrides.convergeActive) {
      const tw = Math.max(fxWeights.think, seqTargetOverrides.convergeActive ? 0.9 : 0);
      const hp = getHairpinScreenPos();
      const conv = seqTargetOverrides.convergeActive ? smoothstep(0, 1, seqTargetOverrides.convergeProgress) : 0;
      const baseTx = cx + radius * 0.38;
      const baseTy = cy - radius * 0.56 + Math.sin(t * 1.4) * 5;
      const tx = lerp(baseTx, hp.x, conv);
      const ty = lerp(baseTy, hp.y, conv);
      const ringR = Math.max(12, lerp(Math.max(18, radius * 0.14), 10, conv));
      ctx.save();
      ctx.translate(tx, ty);
      ctx.rotate(t * (0.25 + conv * 2.2));
      ctx.strokeStyle = rgba([167, 139, 250], (0.45 + conv * 0.38) * tw);
      ctx.lineWidth = 1.4 + conv * 0.6;
      ctx.setLineDash([5, 7]);
      ctx.beginPath();
      ctx.arc(0, 0, ringR, 0, Math.PI * 2);
      ctx.stroke();
      ctx.setLineDash([]);
      ctx.fillStyle = rgba([196, 212, 255], 0.72 * tw);
      ctx.beginPath();
      ctx.arc(Math.cos(t * 2.1) * ringR, Math.sin(t * 2.1) * ringR, 2.5, 0, Math.PI * 2);
      ctx.fill();
      ctx.restore();
    }

    // 2d. Action FX: ALERT — amber/crimson pulsing warning ring
    if (fxWeights.alert > 0.02) {
      const aw = fxWeights.alert;
      const pulse = 0.55 + 0.45 * Math.sin(t * 4.2);
      ctx.save();
      ctx.strokeStyle = rgba(mood === 'bad' ? STATUS_RGB.bad : STATUS_RGB.warn, 0.38 * pulse * aw);
      ctx.lineWidth = 2;
      ctx.beginPath();
      ctx.arc(cx, cy * 0.96, radius * (0.90 + 0.04 * pulse), 0, Math.PI * 2);
      ctx.stroke();
      ctx.restore();
    }

    // 2e. Action FX: SLEEPY — gentle twilight veil
    if (fxWeights.sleepy > 0.02) {
      const sw = fxWeights.sleepy;
      const nightGrad = ctx.createRadialGradient(cx, cy * 0.92, radius * 0.25, cx, cy * 0.92, radius * 1.35);
      nightGrad.addColorStop(0, rgba([99, 102, 241], 0.09 * sw));
      nightGrad.addColorStop(1, rgba([5, 8, 18], 0.26 * sw));
      ctx.fillStyle = nightGrad;
      ctx.beginPath();
      ctx.arc(cx, cy * 0.92, radius * 1.35, 0, Math.PI * 2);
      ctx.fill();
    }

    // 3. Dimension: ECHO — multi-layer tilted memory glyph orbits
    if (dimWeights.echo > 0.02) {
      const w = dimWeights.echo;
      for (let k = 0; k < 3; k++) {
        ctx.save();
        ctx.translate(cx, cy * 0.96);
        ctx.rotate((k - 1) * 0.42 + t * (0.14 + k * 0.08) * (k % 2 === 0 ? 1 : -1));
        ctx.strokeStyle = rgba([118, 169, 250], (0.30 - k * 0.05) * w);
        ctx.lineWidth = 1.3;
        ctx.beginPath();
        ctx.ellipse(0, 0, radius * (0.76 + k * 0.16), radius * (0.30 + k * 0.06), 0, 0, Math.PI * 2);
        ctx.stroke();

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

    // 5. Dimension: ARCHIVE — drifting silver-white scroll stardust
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

    // 6. Dimension: OPS — emerald energy scan ring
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

  // ── Velocity-Driven Translucent Lunar Motion Trail Renderer ────────────────
  function drawMotionTrails(t, auraRgb) {
    if (reducedMotion || motionTrail.length === 0) return;

    // 1. Luminous ribbon arc following hair & shoulder inertia when kinetic energy is elevated
    if (motionTrail.length >= 2) {
      ctx.save();
      ctx.lineCap = 'round';
      for (let i = 1; i < motionTrail.length; i++) {
        const prev = motionTrail[i - 1];
        const curr = motionTrail[i];
        const lifeFrac = clamp(1 - curr.age / 0.34, 0, 1);
        const alpha = lifeFrac * curr.energy * 0.26;
        if (alpha <= 0.01) continue;
        ctx.strokeStyle = rgba(curr.rgb || auraRgb, alpha);
        ctx.lineWidth = Math.max(1.2, (1 - curr.age / 0.34) * 5.2 * curr.energy);
        ctx.beginPath();
        ctx.moveTo(prev.arcX, prev.arcY);
        ctx.lineTo(curr.arcX, curr.arcY);
        ctx.stroke();
      }
      ctx.restore();
    }

    // 2. Subtle translucent lunar silhouette afterimages during brisk pose/sequence motion
    if (imgs.base && motionEnergy > 0.16) {
      ctx.save();
      for (let i = 0; i < motionTrail.length; i++) {
        const tr = motionTrail[i];
        const lifeFrac = clamp(1 - tr.age / 0.28, 0, 1);
        const ghostAlpha = lifeFrac * lifeFrac * tr.energy * 0.11;
        if (ghostAlpha <= 0.008) continue;
        ctx.save();
        ctx.globalAlpha = ghostAlpha;
        ctx.translate(tr.cx, tr.cy);
        ctx.rotate(tr.roll * 0.045);
        ctx.drawImage(compCanvas, -tr.w * 0.5, -tr.h * 0.5, tr.w, tr.h);
        ctx.restore();
      }
      ctx.restore();
    }
  }

  // ── 36-Strip Anatomically Layered Spring Mesh Portrait Renderer ────────────
  function drawDeformedPortrait(t, auraRgb) {
    const imgW = compCanvas.width;
    const imgH = compCanvas.height;
    const aspect = imgW / imgH;

    const isFullBody = aspect < 0.52;
    const baseHeightFrac = isFullBody ? 0.88 : 0.85;
    const dynScale = cam.scale + springs.camKickS.value;
    const springZoom = 1 + springs.poseScale.value;

    let drawH = height * baseHeightFrac * dynScale * springZoom;
    let drawW = drawH * aspect;
    const maxW = width * 0.72 * dynScale;
    if (drawW > maxW) {
      drawW = maxW;
      drawH = drawW / aspect;
    }

    const offsetX = drawerOpen && width > 820
      ? (cam.x + springs.camKickX.value) * width
      : (cam.x + springs.camKickX.value) * width * 0.22;
    const baseX = width * 0.5 + offsetX - drawW * 0.5;
    // Anchor bottom slightly so scale spring feels grounded rather than floating
    const baseY = height * 0.535 + (cam.y + springs.camKickY.value) * height - drawH * 0.5 - springs.poseScale.value * drawH * 0.22;

    lastDrawRect = { x: baseX, y: baseY, w: drawW, h: drawH, valid: true };

    const prof = ACTION_PROFILES[currentAction] || ACTION_PROFILES.idle;
    const headPivotY = rig.headPivotY ?? DEFAULT_RIG.headPivotY;
    const shoulderY = rig.shoulderY ?? DEFAULT_RIG.shoulderY;
    const waistY = rig.waistY ?? DEFAULT_RIG.waistY;
    const breathAmp = (rig.breathAmp ?? DEFAULT_RIG.breathAmp) * prof.breathMul;
    const swayAmp = (rig.swayAmp ?? DEFAULT_RIG.swayAmp) * prof.swayMul;
    const hairAmp = (rig.hairWaveAmp ?? DEFAULT_RIG.hairWaveAmp) * prof.hairMul;

    // Extract coupled secondary spring outputs
    const sYaw = springs.headYaw.value;
    const sPitch = springs.headPitch.value;
    const sRoll = springs.headRoll.value;
    const sSway = springs.bodySway.value;
    const sBreath = springs.breathDepth.value;
    const sHair = springs.hairLag.value;
    const sSkirt = springs.skirtLag.value;
    const sLift = springs.bodyLift.value;

    const actionBounce = reducedMotion || !prof.bounceAmp
      ? 0
      : Math.abs(Math.sin(t * prof.bounceFreq)) * prof.bounceAmp;
    const talkBob = (!reducedMotion && !prof.allowOverlayExpressions && mouthVal > 0.08)
      ? mouthVal * 0.0042
      : 0;

    function sampleOffset(ny) {
      // Anatomical layered influence masks
      const headW = smoothstep(shoulderY + 0.04, headPivotY - 0.06, ny);
      const chestW = smoothstep(waistY + 0.14, shoulderY - 0.02, ny);
      const hairW = smoothstep(headPivotY - 0.06, waistY + 0.16, ny) * (1 - 0.30 * smoothstep(waistY + 0.24, 1.0, ny));
      const skirtW = smoothstep(waistY - 0.03, 1.0, ny);
      const upperBodyW = 1 - skirtW * 0.72;

      // Phase-delayed secondary wave traveling down hair -> skirt
      const hairPhaseWave = reducedMotion
        ? 0
        : Math.sin(t * 1.42 - ny * 5.6 + sHair * 0.65) * 0.62 +
          Math.sin(t * 2.28 - ny * 8.8 + 1.1) * 0.38;
      const skirtPhaseWave = reducedMotion
        ? 0
        : Math.sin(t * 1.15 - ny * 4.4 + sSkirt * 0.72) * 0.68 +
          Math.sin(t * 1.95 - ny * 7.2 + 0.8) * 0.32;

      // 1. Head region: headRoll around headPivotY + headYaw 2.5D perspective shift + pointer eye bias
      const headRollRad = sRoll * 0.088 + cam.tilt;
      const dxHead =
        (headPivotY - ny) * headRollRad * drawH * (0.45 + 0.55 * headW) +
        headW * sYaw * drawW * 0.024;

      // 2. Torso sway
      const dxBody = upperBodyW * sSway * drawW * 0.014;

      // 3. Secondary spring lag for long hair & skirt hem (opposite inertia + phase delay)
      const dxHair = hairW * (sHair * drawW * 0.026 + hairPhaseWave * hairAmp * drawW);
      const dxSkirt = skirtW * (sSkirt * drawW * 0.032 + skirtPhaseWave * swayAmp * drawW);

      // Vertical displacement: physiological breath expansion + headPitch + spring lift/bounce
      const dyBreath = -sBreath * chestW * breathAmp * drawH;
      const dyPitch = headW * sPitch * drawH * 0.015;
      const dyLift = -(sLift * 0.019 + actionBounce + talkBob) * drawH;

      // Subtle 2.5D width breathing & head yaw perspective compression
      const yawForeshorten = 1 - Math.abs(sYaw) * headW * 0.014;
      const chestExpand = sBreath * (chestW * (1 - headW * 0.82)) * 0.0095;
      const skirtFlare = skirtW * (Math.abs(sSkirt) * 0.008 + skirtPhaseWave * 0.0052 * prof.swayMul);

      return {
        dx: dxHead + dxBody + dxHair + dxSkirt,
        dy: dyBreath + dyPitch + dyLift,
        scaleX: yawForeshorten + chestExpand + skirtFlare,
      };
    }

    // Draw velocity-driven lunar motion trails right behind the character
    drawMotionTrails(t, auraRgb);

    const srcStep = imgH / STRIPS;
    const dstStep = drawH / STRIPS;
    const overlap = 1.4;

    ctx.save();

    // Soft rim glow & optical cross-fade aura behind avatar
    const rimGrad = ctx.createRadialGradient(
      baseX + drawW * 0.5,
      baseY + drawH * 0.42,
      drawW * 0.14,
      baseX + drawW * 0.5,
      baseY + drawH * 0.42,
      drawW * 0.70
    );
    rimGrad.addColorStop(0, rgba(auraRgb, 0.16 + transitionShimmer * 0.12));
    rimGrad.addColorStop(1, 'rgba(0,0,0,0)');
    ctx.fillStyle = rimGrad;
    ctx.fillRect(baseX - drawW * 0.25, baseY - drawH * 0.1, drawW * 1.5, drawH * 1.2);

    // 36-strip elastic skeletal draw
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

    // Dynamic eye starlight catchlights
    const eyesOpenPose = !prof.suppressBlink && blinkVal < 0.52;
    if (eyesOpenPose && (prof.allowOverlayExpressions || isFallbackToBase(currentAction))) {
      const eyeY = rig.eyeY ?? DEFAULT_RIG.eyeY;
      const eyeLX = rig.eyeLeftX ?? DEFAULT_RIG.eyeLeftX;
      const eyeRX = rig.eyeRightX ?? DEFAULT_RIG.eyeRightX;
      const eyeOff = sampleOffset(eyeY);
      const sw = drawW * eyeOff.scaleX;
      const originX = baseX + (drawW - sw) * 0.5 + eyeOff.dx;
      const py = baseY + eyeY * drawH + eyeOff.dy + lookY * 2.4 + sPitch * 1.5;
      const pxShift = lookX * 2.9 + sYaw * 1.6;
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

    // Single-image graceful blink / sleepy fallback
    if (!imgs.eyesClosed && ((blinkVal > 0.12 && !prof.suppressBlink) || (currentAction === 'sleepy' && !imgs.sleepy))) {
      const eyeY = rig.eyeY ?? DEFAULT_RIG.eyeY;
      const eyeLX = rig.eyeLeftX ?? DEFAULT_RIG.eyeLeftX;
      const eyeRX = rig.eyeRightX ?? DEFAULT_RIG.eyeRightX;
      const eyeOff = sampleOffset(eyeY);
      const sw = drawW * eyeOff.scaleX;
      const originX = baseX + (drawW - sw) * 0.5 + eyeOff.dx;
      const py = baseY + eyeY * drawH + eyeOff.dy;
      const ew = Math.max(6, sw * 0.036);
      const alpha = currentAction === 'sleepy' ? 0.72 : blinkVal * 0.65;
      ctx.strokeStyle = `rgba(38, 34, 62, ${alpha.toFixed(3)})`;
      ctx.lineWidth = Math.max(1.6, drawW * 0.0045);
      ctx.lineCap = 'round';
      for (const exNorm of [eyeLX, eyeRX]) {
        const px = originX + exNorm * sw;
        ctx.beginPath();
        ctx.arc(px, py - ew * 0.25, ew, Math.PI * 0.18, Math.PI * 0.82);
        ctx.stroke();
      }
    }

    // Left butterfly hairpin shimmer + live screen anchor cache
    {
      const hpX = rig.hairpinLeftX ?? DEFAULT_RIG.hairpinLeftX;
      const hpY = rig.hairpinLeftY ?? DEFAULT_RIG.hairpinLeftY;
      const hpOff = sampleOffset(hpY);
      const sw = drawW * hpOff.scaleX;
      const ox = baseX + (drawW - sw) * 0.5 + hpOff.dx;
      const gx = ox + hpX * sw;
      const gy = baseY + hpY * drawH + hpOff.dy;
      lastHairpinPos = { x: gx, y: gy, valid: true };
      const boost = seqTargetOverrides.convergeActive ? 0.42 : 0;
      const pulse = 0.24 + 0.20 * Math.sin(t * 2.5) + fxWeights.butterfly * 0.46 + boost;
      const r = Math.max(12, drawW * (0.045 + boost * 0.03));
      const g = ctx.createRadialGradient(gx, gy, 0, gx, gy, r);
      g.addColorStop(0, rgba([167, 139, 250], clamp(pulse, 0, 0.95)));
      g.addColorStop(0.55, rgba([118, 169, 250], clamp(pulse * 0.42, 0, 0.7)));
      g.addColorStop(1, 'rgba(0,0,0,0)');
      ctx.fillStyle = g;
      ctx.beginPath();
      ctx.arc(gx, gy, r, 0, Math.PI * 2);
      ctx.fill();
    }

    // Cheek blush glow on cheek / headpat (shy) interaction
    const effBlush = Math.max(blushAlpha, fxWeights.shy * 0.92);
    if (effBlush > 0.02) {
      const cheekY = (rig.eyeY + rig.mouthY) * 0.52;
      const off = sampleOffset(cheekY);
      const sw = drawW * off.scaleX;
      const ox = baseX + (drawW - sw) * 0.5 + off.dx;
      const cy = baseY + cheekY * drawH + off.dy;
      const r = Math.max(11, sw * 0.058);
      for (const cxNorm of [rig.eyeLeftX - 0.015, rig.eyeRightX + 0.015]) {
        const gx = ox + cxNorm * sw;
        const g = ctx.createRadialGradient(gx, cy, 0, gx, cy, r);
        g.addColorStop(0, `rgba(251, 146, 178, ${(0.44 * effBlush).toFixed(3)})`);
        g.addColorStop(1, 'rgba(251, 146, 178, 0)');
        ctx.fillStyle = g;
        ctx.beginPath();
        ctx.arc(gx, cy, r, 0, Math.PI * 2);
        ctx.fill();
      }
    }

    // Action FX: HAPPY ambient starlight sparkles
    if (fxWeights.happy > 0.05 && !reducedMotion) {
      const hw = fxWeights.happy;
      for (let i = 0; i < 6; i++) {
        const a = t * 0.9 + (i * Math.PI * 2) / 6;
        const sx = baseX + drawW * 0.5 + Math.cos(a) * drawW * 0.44;
        const sy = baseY + drawH * 0.34 + Math.sin(a * 1.4) * drawH * 0.22;
        const tw = 0.45 + 0.55 * Math.sin(t * 4.2 + i * 1.7);
        drawSparkleStar(ctx, sx, sy, 5 + (i % 3) * 1.8, t + i, i % 2 === 0 ? [250, 204, 21] : [118, 214, 255], tw * 0.85 * hw);
      }
    }

    // Action FX: SLEEPY gentle floating z/star sparks
    if (fxWeights.sleepy > 0.05 && !reducedMotion) {
      const sw = fxWeights.sleepy;
      ctx.save();
      ctx.font = '600 13px "Segoe UI", system-ui, sans-serif';
      ctx.textAlign = 'center';
      for (let i = 0; i < 3; i++) {
        const prog = (t * 0.28 + i * 0.33) % 1;
        const zx = baseX + drawW * 0.64 + Math.sin(prog * Math.PI * 2 + i) * 10 + prog * 24;
        const zy = baseY + drawH * 0.24 - prog * 54;
        const alpha = Math.sin(prog * Math.PI) * 0.78 * sw;
        ctx.fillStyle = rgba([165, 180, 252], alpha);
        ctx.fillText(i === 0 ? 'z' : (i === 1 ? 'Z' : '✦'), zx, zy);
      }
      ctx.restore();
    }

    // Dimension: VITAL — heartbeat & watermark ring floating over heart core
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
      ctx.strokeStyle = rgba([238, 243, 255], 0.18 * w);
      ctx.lineWidth = 4;
      ctx.beginPath();
      ctx.arc(0, 0, hr, 0, Math.PI * 2);
      ctx.stroke();

      const arcSpan = pct != null ? (pct / 100) * Math.PI * 2 : Math.PI * 1.25;
      ctx.strokeStyle = rgba(ringCol, 0.92 * w);
      ctx.lineWidth = 4.5;
      ctx.lineCap = 'round';
      ctx.beginPath();
      ctx.arc(0, 0, hr, -Math.PI * 0.5, -Math.PI * 0.5 + arcSpan);
      ctx.stroke();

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
    const offsetX = drawerOpen && width > 820
      ? (cam.x + springs.camKickX.value) * width
      : (cam.x + springs.camKickX.value) * width * 0.22;
    const cx = width * 0.5 + offsetX;
    const cy = height * 0.52 + (cam.y + springs.camKickY.value) * height;
    const baseR = Math.min(width, height) * 0.22 * (cam.scale + springs.camKickS.value) * (1 + springs.poseScale.value);
    const prof = ACTION_PROFILES[currentAction] || ACTION_PROFILES.idle;
    const bob = -springs.breathDepth.value * 9 - springs.bodyLift.value * 16;

    lastDrawRect = {
      x: cx - baseR * 1.1,
      y: cy - baseR * 1.35,
      w: baseR * 2.2,
      h: baseR * 2.5,
      valid: true,
    };
    lastHairpinPos = { x: cx - baseR * 0.36, y: cy - baseR * 0.44, valid: true };

    ctx.save();
    ctx.translate(cx + springs.headYaw.value * 18, cy + bob + springs.headPitch.value * 12);
    ctx.rotate(springs.headRoll.value * 0.16 + cam.tilt);

    const wingFlap = reducedMotion ? 0 : Math.sin(t * (2.1 + fxWeights.butterfly * 2.5)) * (0.08 + fxWeights.butterfly * 0.08);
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

    const coreGrad = ctx.createRadialGradient(0, -baseR * 0.12, baseR * 0.06, 0, 0, baseR * 0.66);
    coreGrad.addColorStop(0, 'rgba(238, 243, 255, 0.92)');
    coreGrad.addColorStop(0.42, rgba(auraRgb, 0.72));
    coreGrad.addColorStop(1, rgba([167, 139, 250], 0.16));
    ctx.fillStyle = coreGrad;
    ctx.beginPath();
    ctx.arc(0, -baseR * 0.04, baseR * (0.48 + springs.breathDepth.value * 0.025), 0, Math.PI * 2);
    ctx.fill();

    const eyeY = -baseR * 0.08 + lookY * 6;
    const eyeOpen = prof.suppressBlink ? 0.1 : Math.max(0.08, 1 - blinkVal);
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

  // ── Main Frame Physics & State Step ────────────────────────────────────────
  function step(dt) {
    elapsed += dt;
    frameCount++;

    // 1. Advance choreographed motion sequence
    if (activeSequence) {
      const curStep = activeSequence.steps[activeSequence.idx];
      activeSequence.stepTime += dt;
      if (seqTargetOverrides.convergeActive && curStep && curStep.duration > 0) {
        seqTargetOverrides.convergeProgress = clamp(activeSequence.stepTime / curStep.duration, 0, 1);
      }
      if (!curStep || activeSequence.stepTime >= curStep.duration) {
        const nextIdx = activeSequence.idx + 1;
        if (nextIdx < activeSequence.steps.length) {
          enterSequenceStep(activeSequence, nextIdx);
        } else {
          stopSequence(false);
        }
      }
    }

    // 2. Auto-revert timed interactive actions when not in a sequence
    if (!activeSequence && actionRevertAt > 0 && elapsed >= actionRevertAt) {
      actionRevertAt = 0;
      const fallbackAct = lockedAction || autoSystemAction || 'idle';
      if (fallbackAct !== currentAction) {
        applyPoseTransition(fallbackAct, { silentBurst: true });
        onActionChange({ action: currentAction, locked: Boolean(lockedAction), prev: prevAction });
      }
    }

    // 3. Optical cross-fade progress (~300ms smooth transition)
    if (actionBlend < 1) {
      actionBlend = reducedMotion ? 1 : Math.min(1, actionBlend + dt / 0.30);
    }
    transitionShimmer = Math.max(0, transitionShimmer - dt * 2.2);

    // 4. Smooth camera & spectral palette interpolation (blends active theme companion aura)
    const effReduced = isEffectiveReduced();
    const goal = DIM_CAMERA[activeDim] || DIM_CAMERA.overview;
    const moodRgb = STATUS_RGB[mood] || STATUS_RGB.ok;
    const prof = ACTION_PROFILES[currentAction] || ACTION_PROFILES.idle;
    const dimOrThemeRgb = activeDim === 'overview'
      ? themePalette.primaryRgb
      : [
          lerp(goal.rgb[0], themePalette.primaryRgb[0], 0.38),
          lerp(goal.rgb[1], themePalette.primaryRgb[1], 0.38),
          lerp(goal.rgb[2], themePalette.primaryRgb[2], 0.38),
        ];
    const baseGoalRgb = [
      lerp(dimOrThemeRgb[0], moodRgb[0], mood === 'ok' ? 0.18 : 0.62),
      lerp(dimOrThemeRgb[1], moodRgb[1], mood === 'ok' ? 0.18 : 0.62),
      lerp(dimOrThemeRgb[2], moodRgb[2], mood === 'ok' ? 0.18 : 0.62),
    ];
    const goalRgb = prof.auraRgb
      ? [
          lerp(baseGoalRgb[0], prof.auraRgb[0], 0.46),
          lerp(baseGoalRgb[1], prof.auraRgb[1], 0.46),
          lerp(baseGoalRgb[2], prof.auraRgb[2], 0.46),
        ]
      : baseGoalRgb;

    const camK = effReduced ? 1 : 1 - Math.exp(-dt * 4.8);
    cam.x = lerp(cam.x, goal.x, camK);
    cam.y = lerp(cam.y, goal.y, camK);
    cam.scale = lerp(cam.scale, goal.scale, camK);
    cam.tilt = lerp(cam.tilt, goal.tilt, camK);
    cam.ringSpeed = lerp(cam.ringSpeed, goal.ringSpeed, camK);
    for (let i = 0; i < 3; i++) cam.rgb[i] = lerp(cam.rgb[i], goalRgb[i], camK);

    // 5. Cross-fade dimension & action FX overlays
    const dimK = reducedMotion ? 1 : 1 - Math.exp(-dt * 4.5);
    for (const k of Object.keys(dimWeights)) {
      dimWeights[k] = lerp(dimWeights[k], activeDim === k ? 1 : 0, dimK);
    }
    for (const k of Object.keys(fxWeights)) {
      fxWeights[k] = lerp(fxWeights[k], currentAction === k ? 1 : 0, dimK);
    }
    holoTicksWeight = lerp(holoTicksWeight, seqTargetOverrides.holoTicks, dimK);

    // 6. Pointer tracking
    const ptrK = reducedMotion ? 1 : 1 - Math.exp(-dt * 7.8);
    lookX = lerp(lookX, targetPtrX, ptrK);
    lookY = lerp(lookY, targetPtrY, ptrK);

    // 7. Coupled 7-Node Secondary Spring Chain Update
    const breathSpeed = prof.breathSpeed || (mood === 'busy' ? 2.2 : (mood === 'bad' ? 2.05 : 1.48));
    if (!reducedMotion) breathPhase += dt * breathSpeed;
    // Asymmetric physiological breathing curve (gentle inhale swell + soft exhale pause)
    const rawBreath = reducedMotion ? 0 : (Math.pow(0.5 + 0.5 * Math.sin(breathPhase), 1.38) * 2 - 1);
    const oscTilt = reducedMotion ? 0 : Math.sin(elapsed * prof.tiltOscFreq) * prof.tiltOscAmp;
    const microIdleYaw = reducedMotion ? 0 : Math.sin(elapsed * 0.62) * 0.055;

    // Head targets (pointer + pose bias + choreographed sequence overrides)
    springs.headYaw.target   = lookX * 0.56 + (prof.yawBias || 0) + microIdleYaw + seqTargetOverrides.yaw;
    springs.headPitch.target = lookY * 0.42 + (prof.pitchBias || 0) + seqTargetOverrides.pitch;
    springs.headRoll.target  = lookX * 0.24 + (prof.rollBias || 0) + oscTilt + seqTargetOverrides.roll;

    stepSpring(springs.headYaw, dt, reducedMotion);
    stepSpring(springs.headPitch, dt, reducedMotion);
    stepSpring(springs.headRoll, dt, reducedMotion);

    // Body sway follows head orientation softly
    springs.bodySway.target =
      springs.headYaw.value * 0.38 +
      springs.headRoll.value * 0.30 +
      (reducedMotion ? 0 : Math.sin(elapsed * 0.75 + 0.6) * 0.06 * prof.swayMul) +
      seqTargetOverrides.sway;
    stepSpring(springs.bodySway, dt, reducedMotion);

    // Physiological breath depth spring
    springs.breathDepth.target = rawBreath * prof.breathMul;
    stepSpring(springs.breathDepth, dt, reducedMotion);

    // Hair secondary spring lag: lags behind head motion & opposes head angular velocity
    springs.hairLag.target =
      -springs.headYaw.value * 0.42 -
      springs.headRoll.value * 0.52 -
      springs.headYaw.velocity * 0.095 -
      springs.headRoll.velocity * 0.11;
    stepSpring(springs.hairLag, dt, reducedMotion);

    // Skirt tertiary spring lag: coupled to torso sway + hair inertia for layered wave cascade
    springs.skirtLag.target =
      -springs.bodySway.value * 0.58 +
      springs.hairLag.value * 0.34 -
      springs.bodySway.velocity * 0.12;
    stepSpring(springs.skirtLag, dt, reducedMotion);

    // Lift, scale & camera micro-kick springs
    springs.bodyLift.target = seqTargetOverrides.lift;
    springs.poseScale.target = 0;
    springs.camKickX.target = seqTargetOverrides.camDx;
    springs.camKickY.target = seqTargetOverrides.camDy;
    springs.camKickS.target = seqTargetOverrides.camDs;
    stepSpring(springs.bodyLift, dt, reducedMotion);
    stepSpring(springs.poseScale, dt, reducedMotion);
    stepSpring(springs.camKickX, dt, reducedMotion);
    stepSpring(springs.camKickY, dt, reducedMotion);
    stepSpring(springs.camKickS, dt, reducedMotion);

    // Compute aggregate kinetic energy for lunar motion trails
    const rawEnergy =
      Math.abs(springs.headYaw.velocity) * 0.36 +
      Math.abs(springs.headRoll.velocity) * 0.42 +
      Math.abs(springs.bodySway.velocity) * 0.48 +
      Math.abs(springs.bodyLift.velocity) * 0.44 +
      Math.abs(springs.hairLag.velocity) * 0.22;
    const targetEnergy = clamp((rawEnergy - 0.35) * 0.38, 0, 1);
    motionEnergy = lerp(motionEnergy, targetEnergy, reducedMotion ? 1 : 1 - Math.exp(-dt * 10));

    // Sample motion trail snapshots when kinetic energy is noticeable
    for (let i = motionTrail.length - 1; i >= 0; i--) {
      motionTrail[i].age += dt;
      if (motionTrail[i].age >= 0.34) motionTrail.splice(i, 1);
    }
    trailSampleTimer += dt;
    if (!reducedMotion && lastDrawRect.valid && motionEnergy > 0.12 && trailSampleTimer >= 0.038) {
      trailSampleTimer = 0;
      const r = lastDrawRect;
      motionTrail.push({
        age: 0,
        energy: motionEnergy,
        cx: r.x + r.w * 0.5 + springs.headYaw.value * 9,
        cy: r.y + r.h * 0.5 - springs.bodyLift.value * 8,
        w: r.w,
        h: r.h,
        roll: springs.headRoll.value,
        arcX: r.x + r.w * 0.5 + springs.hairLag.value * r.w * 0.14 + springs.headYaw.value * 16,
        arcY: r.y + r.h * 0.34 - springs.bodyLift.value * 14 + springs.headPitch.value * 10,
        rgb: [...cam.rgb],
      });
      if (motionTrail.length > 7) motionTrail.shift();
    }

    blushAlpha = Math.max(0, blushAlpha - dt * (currentAction === 'shy' ? 0.14 : 0.45));

    // 8. Natural blinking (respects sequence holdBlink and sleepy)
    if (reducedMotion || prof.suppressBlink) {
      blinkVal = 0;
    } else if (seqTargetOverrides.holdBlink) {
      blinkVal = lerp(blinkVal, 1, 1 - Math.exp(-dt * 26));
    } else if (blinkPhase > 0) {
      blinkPhase += dt / blinkDur;
      if (blinkPhase >= 1) {
        blinkPhase = 0;
        blinkVal = 0;
        if (doubleBlinkQueued) {
          doubleBlinkQueued = false;
          blinkTimer = 0.13;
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

    // 9. Natural lip-sync oscillation while speaking
    if (elapsed < talkUntil && !reducedMotion) {
      const targetMouth =
        0.48 +
        0.36 * Math.sin(elapsed * 15.5) +
        0.16 * Math.sin(elapsed * 26.0 + 0.9);
      mouthVal = lerp(mouthVal, clamp(targetMouth, 0.05, 1), 1 - Math.exp(-dt * 24));
    } else {
      mouthVal = lerp(mouthVal, 0, 1 - Math.exp(-dt * 14));
    }

    // 10. Mood-driven alert expression weight
    const targetAlert = mood === 'warn' ? 0.72 : mood === 'bad' ? 1.0 : 0;
    alertMix = lerp(alertMix, targetAlert, 1 - Math.exp(-dt * 4.2));

    // 11. Update particle systems
    for (let i = burstParticles.length - 1; i >= 0; i--) {
      const p = burstParticles[i];
      p.life += dt;
      if (p.life >= p.maxLife) {
        burstParticles.splice(i, 1);
        continue;
      }
      p.vx *= Math.exp(-dt * 1.1);
      p.vy -= dt * 16;
      p.x += p.vx * dt + Math.sin(elapsed * 5 + p.flap) * 14 * dt;
      p.y += p.vy * dt;
      p.flap += dt * 14;
    }

    for (let i = fxParticles.length - 1; i >= 0; i--) {
      const p = fxParticles[i];
      p.life += dt;
      if (p.life >= p.maxLife) {
        fxParticles.splice(i, 1);
        continue;
      }
      p.vx *= Math.exp(-dt * 1.4);
      p.x += p.vx * dt + (p.kind === 'heart' ? Math.sin(elapsed * 4.2 + i) * 12 * dt : 0);
      p.y += p.vy * dt;
      p.rot += p.vRot * dt;
    }

    for (let i = pulseWaves.length - 1; i >= 0; i--) {
      const wv = pulseWaves[i];
      wv.life += dt;
      if (wv.life >= wv.maxLife) pulseWaves.splice(i, 1);
    }

    // Guided Bezier memory butterflies
    for (let i = bezierButterflies.length - 1; i >= 0; i--) {
      const b = bezierButterflies[i];
      b.life += dt;
      if (b.life < 0) continue;
      const u = clamp(b.life / b.duration, 0, 1);
      const easeU = u < 0.5 ? 2 * u * u : 1 - Math.pow(-2 * u + 2, 2) / 2;
      const bx = cubicBezier(b.p0x, b.p1x, b.p2x, b.p3x, easeU);
      const by = cubicBezier(b.p0y, b.p1y, b.p2y, b.p3y, easeU);
      b.x = bx;
      b.y = by;
      b.flap += dt * 18;
      b.trail.push({ x: bx, y: by });
      if (b.trail.length > 14) b.trail.shift();

      if (u >= 0.96 && !b.arrivedBurst) {
        b.arrivedBurst = true;
        spawnSparkleBurst(b.p3x, b.p3y, 4, [[118, 214, 255], [167, 139, 250]]);
      }
      if (b.life >= b.duration + 0.18) {
        bezierButterflies.splice(i, 1);
      }
    }

    // Double-helix orbital butterflies
    for (let i = spiralButterflies.length - 1; i >= 0; i--) {
      const sb = spiralButterflies[i];
      sb.life += dt;
      if (sb.life >= sb.duration) {
        spiralButterflies.splice(i, 1);
        continue;
      }
      sb.flap += dt * 16;
    }
  }

  function render() {
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);

    const zen = isZenMode();
    const effRed = isEffectiveReduced();
    const t = effRed ? 0 : elapsed;
    const auraRgb = cam.rgb;

    const offsetX = drawerOpen && width > 820
      ? (cam.x + springs.camKickX.value) * width
      : (cam.x + springs.camKickX.value) * width * 0.22;
    const stageCx = width * 0.5 + offsetX;
    const stageCy = height * 0.52 + (cam.y + springs.camKickY.value) * height;
    const stageR = Math.min(width, height) * 0.34 * (cam.scale + springs.camKickS.value);

    drawStageBackdrop(stageCx, stageCy, stageR, t, auraRgb);

    let anchor;
    if (imgs.base) {
      updateCompositor();
      anchor = drawDeformedPortrait(t, auraRgb);
    } else {
      anchor = drawProceduralSpirit(t, auraRgb);
    }

    // Ambient orbiting lunar butterflies (suppressed in Zen tranquil mode)
    const bfBoost = 1 + fxWeights.butterfly * 0.95;
    const sleepyFade = 1 - fxWeights.sleepy * 0.5;
    if (!zen) {
      for (const b of ambientButterflies) {
        const a = b.angle + t * b.speed * (mood === 'busy' ? 1.55 : 1.0) * bfBoost;
        const radMul = (0.95 + b.radius) * (1 - fxWeights.butterfly * 0.16);
        const bx = anchor.cx + Math.cos(a) * anchor.radius * radMul;
        const by = anchor.cy + b.yOff * anchor.radius * 1.2 + Math.sin(a * 1.8) * (18 + fxWeights.butterfly * 10);
        const depthAlpha = (0.42 + 0.44 * (Math.sin(a) * 0.5 + 0.5)) * sleepyFade * (1 + fxWeights.butterfly * 0.22);
        const rot = Math.atan2(Math.cos(a * 1.8) * 0.4, -Math.sin(a)) * 0.3;
        drawButterfly(ctx, bx, by, b.size * (1 + fxWeights.butterfly * 0.22), rot, t * (7.5 + fxWeights.butterfly * 5) + b.flapPhase, b.rgb, depthAlpha);
      }
    }

    // Double-helix orbital butterfly swarm (hairpin_summon)
    for (const sb of spiralButterflies) {
      if (sb.life < 0) continue;
      const k = clamp(sb.life / sb.duration, 0, 1);
      const ang = sb.baseAngle + k * Math.PI * 3.4;
      const rad = anchor.radius * sb.radiusMul * (0.72 + 0.45 * Math.sin(k * Math.PI));
      const bx = anchor.cx + Math.cos(ang) * rad;
      const by = anchor.cy + lerp(sb.yStart, sb.yEnd, k) * anchor.radius * 1.45;
      const depthAlpha = Math.sin(k * Math.PI) * (0.52 + 0.48 * (Math.sin(ang) * 0.5 + 0.5));
      const rot = -Math.sin(ang) * 0.28;
      drawButterfly(ctx, bx, by, sb.size * (0.8 + 0.35 * Math.sin(k * Math.PI)), rot, sb.flap, sb.rgb, depthAlpha);
    }

    // Guided Bezier memory butterflies + luminous ribbon trail (proactive_memory)
    for (const b of bezierButterflies) {
      if (b.life < 0 || b.x == null) continue;
      const u = clamp(b.life / b.duration, 0, 1);
      const fade = u < 0.12 ? u / 0.12 : (u > 0.88 ? Math.max(0, (1 - (b.life - b.duration * 0.88) / (b.duration * 0.30))) : 1);

      // Luminous stardust ribbon along trail
      if (b.trail.length >= 2) {
        ctx.save();
        ctx.lineCap = 'round';
        for (let i = 1; i < b.trail.length; i++) {
          const frac = i / b.trail.length;
          ctx.strokeStyle = rgba(b.rgb, frac * 0.55 * fade);
          ctx.lineWidth = Math.max(1, frac * 3.2);
          ctx.beginPath();
          ctx.moveTo(b.trail[i - 1].x, b.trail[i - 1].y);
          ctx.lineTo(b.trail[i].x, b.trail[i].y);
          ctx.stroke();
        }
        ctx.restore();
      }
      const prev = b.trail.length >= 2 ? b.trail[b.trail.length - 2] : { x: b.x - 1, y: b.y };
      const angle = Math.atan2(b.y - prev.y, b.x - prev.x) * 0.32;
      drawButterfly(ctx, b.x, b.y, b.size, angle, b.flap, b.rgb, fade);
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

    // Interactive hearts & sparkles
    for (const p of fxParticles) {
      const k = p.life / p.maxLife;
      const alpha = k < 0.15 ? k / 0.15 : Math.pow(1 - k, 1.25);
      if (p.kind === 'heart') {
        drawHeart(ctx, p.x, p.y, p.size, p.rot, p.rgb, alpha);
      } else {
        drawSparkleStar(ctx, p.x, p.y, p.size, p.rot, p.rgb, alpha);
      }
    }

    // Heartbeat, convergence & spectral layer pulse waves
    for (const wv of pulseWaves) {
      if (wv.life < 0) continue;
      const k = clamp(wv.life / wv.maxLife, 0, 1);
      const ease = 1 - Math.pow(1 - k, 3);
      const r = Math.max(1, lerp(wv.r, wv.maxR, ease));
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
    window.removeEventListener('as-theme-change', onThemeChangeEvent);
  }

  resize();

  return {
    start,
    pause,
    resume,
    resize,
    setAvatar,
    applyTheme,
    setMood,
    setAction,
    getAction: () => currentAction,
    getAvailableActions: () => LIVE2D_ACTIONS,
    getAvailableSequences: () => LIVE2D_SEQUENCES,
    setStatus,
    focusDimension,
    focusSoulLayer,
    playSequence,
    stopSequence,
    triggerProactiveMemory,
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
      action: currentAction,
      lockedAction,
      activeSequence: activeSequence ? { name: activeSequence.name, step: activeSequence.idx } : null,
      motionEnergy: Math.round(motionEnergy * 1000) / 1000,
      physics: {
        headYaw: Math.round(springs.headYaw.value * 1000) / 1000,
        headPitch: Math.round(springs.headPitch.value * 1000) / 1000,
        headRoll: Math.round(springs.headRoll.value * 1000) / 1000,
        bodySway: Math.round(springs.bodySway.value * 1000) / 1000,
        breathDepth: Math.round(springs.breathDepth.value * 1000) / 1000,
        hairLag: Math.round(springs.hairLag.value * 1000) / 1000,
        skirtLag: Math.round(springs.skirtLag.value * 1000) / 1000,
      },
      avatarId: avatar ? avatar.id : null,
      engine: externalAdapter ? 'cubism-adapter' : (imgs.base ? 'mesh-2.5d-spring-chain' : 'procedural-rig'),
      hasBase: Boolean(imgs.base),
      hasEyesClosed: Boolean(imgs.eyesClosed),
      hasMouthOpen: Boolean(imgs.mouthOpen),
      hasAlert: Boolean(imgs.alert),
      loadedActions: getLoadedActions(),
    }),
  };
}
