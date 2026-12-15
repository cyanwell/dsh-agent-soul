/**
 * Maintainable Emotion Engine for `always-on-intent` (v2.5.0).
 *
 * Design principles:
 * - 100% schema-compatible with AgentSoul Desktop `EmotionTuningProfile` (`emotion-profile.json`)
 *   and `TuningBiasPreset` (`balanced` / `lively` / `gentle` / `tsundere` / `calm`).
 * - Fully user-maintainable at EVERY stage:
 *   1. Initial calibration bias config (`biasPreset`, per-emotion `sensitivityOverrides`, `sampleLimit`,
 *      `autoDampDominant`) — editable anytime and re-runnable against local Soul session history.
 *   2. Active emotion parameters (`emotionSensitivities`, thresholds, `globalAmpScale`, decay constants,
 *      `antiRepeatDecay`) — directly editable, safely clamped, and import/export compatible.
 *   3. Per-rule emotion pools (`ruleEmotionPools[ruleId]`) — visible, editable, lockable (`locked: true`
 *      protects user-tuned pools from SM-C 12h Audit overwrite), and governed by:
 *      - 5 orthogonal text-pragmatic clusters (prevents synonym-cluster collapse),
 *      - Dual-axis `antiRepeatDecay` (penalizes BOTH global recent-2 AND per-rule last emotion),
 *      - Urgent-alert & engineering threshold guardrails (`sensor:gpu_vram_high` / `error_dialog`
 *        strictly allow only `think` / `shock` / `neutral`).
 * - Zero external dependencies, zero upstream private imports (HPA v1.2 Invariant #1 compliant),
 *   and fast startup (< 2ms synchronous state read; heavy calibration runs only on explicit request).
 */

import fs from 'node:fs';
import path from 'node:path';

export const EMOTION_KINDS = Object.freeze([
  'neutral', 'happy', 'tease', 'warm', 'think', 'curious', 'shock', 'shy', 'pout', 'sleepy',
]);

export const NON_NEUTRAL_EMOTIONS = Object.freeze([
  'happy', 'tease', 'warm', 'think', 'curious', 'shock', 'shy', 'pout', 'sleepy',
]);

export const EMOTION_CLUSTERS = Object.freeze({
  C_WARM:       { id: 'C_WARM',       zh: '温和陈述', desc: '自然接住当下、克制不追问', emotions: ['warm', 'neutral'] },
  C_TEASE:      { id: 'C_TEASE',      zh: '调侃吐槽', desc: '熟人打趣、机灵吐槽与反差', emotions: ['tease', 'pout'] },
  C_CURIOUS:    { id: 'C_CURIOUS',    zh: '明快轻问', desc: '兴致上扬或随口递话头', emotions: ['curious', 'happy'] },
  C_ANALYTIC:   { id: 'C_ANALYTIC',   zh: '冷静排障', desc: '专注思索或干脆利落告警', emotions: ['think', 'shock'] },
  C_SOFT_QUIET: { id: 'C_SOFT_QUIET', zh: '轻柔留白', desc: '害羞反差或极简轻声留白', emotions: ['shy', 'sleepy'] },
});

export const EMOTION_META = Object.freeze({
  neutral: { code: 'neutral', cluster: 'C_WARM',       zh: '平静',     posture: '平淡简洁陈述，极克制，点到即止' },
  warm:    { code: 'warm',    cluster: 'C_WARM',       zh: '温柔关切', posture: '用陈述句温和接住当下，自然松弛，不反问' },
  tease:   { code: 'tease',   cluster: 'C_TEASE',      zh: '调侃坏笑', posture: '熟人间的机灵调侃与善意打趣，带明显反差与促狭感，不端着' },
  pout:    { code: 'pout',    cluster: 'C_TEASE',      zh: '轻嗔吐槽', posture: '带点灵动小吐槽或嘴硬关切，鲜活有反差，点到即止绝不说教催睡' },
  curious: { code: 'curious', cluster: 'C_CURIOUS',    zh: '好奇倾听', posture: '围绕当前画面随口抛一个鲜活轻问句，把话头递出去' },
  happy:   { code: 'happy',   cluster: 'C_CURIOUS',    zh: '开心',     posture: '语调明快上扬，带由衷兴致或眼前一亮的小赞叹，鲜活不油腻' },
  think:   { code: 'think',   cluster: 'C_ANALYTIC',   zh: '专注思索', posture: '冷静专业直指技术排查切入点，干脆利落，零闲聊废话' },
  shock:   { code: 'shock',   cluster: 'C_ANALYTIC',   zh: '干脆告警', posture: '利落点出突发高压或异常风险并立刻给可执行动作，不拖泥带水' },
  shy:     { code: 'shy',     cluster: 'C_SOFT_QUIET', zh: '害羞反差', posture: '嘴上轻描淡写却默默在乎的小反差感，短促克制不黏糊' },
  sleepy:  { code: 'sleepy',  cluster: 'C_SOFT_QUIET', zh: '慵懒留白', posture: '极简轻声、留白感强，不打扰不追问也绝不催睡' },
});

export const EMOTION_VA_ANCHORS = Object.freeze({
  neutral: { v: 0.0,   a: 0.15 },
  happy:   { v: 0.78,  a: 0.72 },
  tease:   { v: 0.52,  a: 0.64 },
  warm:    { v: 0.65,  a: 0.34 },
  think:   { v: 0.08,  a: 0.42 },
  curious: { v: 0.38,  a: 0.58 },
  shock:   { v: -0.35, a: 0.88 },
  shy:     { v: 0.32,  a: 0.54 },
  pout:    { v: -0.45, a: 0.62 },
  sleepy:  { v: 0.05,  a: 0.12 },
});

const MAX_EMOTION_TIMELINE = 24;

export const BIAS_PRESETS = Object.freeze({
  balanced: {
    code: 'balanced',
    zh: '均衡自然',
    desc: '日常陪伴与工程任务兼顾，情绪分配与表达张力最稳健',
    targetHitBand: [0.38, 0.62],
    baseTriggerThreshold: 0.40,
    globalAmpScale: 1.00,
    arousalDecaySec: 6.0,
    valenceDecaySec: 22.0,
    sensitivities: { happy: 1.0, tease: 1.0, warm: 1.0, think: 1.0, curious: 1.0, shock: 1.0, shy: 1.0, pout: 1.0, sleepy: 1.0 },
  },
  lively: {
    code: 'lively',
    zh: '活泼外向',
    desc: '强互动活力风格，放大开心/调侃/惊讶/好奇灵敏度与表达张力',
    targetHitBand: [0.48, 0.72],
    baseTriggerThreshold: 0.37,
    globalAmpScale: 1.12,
    arousalDecaySec: 5.5,
    valenceDecaySec: 20.0,
    sensitivities: { happy: 1.35, tease: 1.28, warm: 1.05, think: 0.90, curious: 1.20, shock: 1.25, shy: 1.05, pout: 1.10, sleepy: 0.85 },
  },
  gentle: {
    code: 'gentle',
    zh: '温柔治愈',
    desc: '轻声松弛陪伴，放大温柔/害羞/慵懒灵敏度，收敛突兀情绪',
    targetHitBand: [0.35, 0.58],
    baseTriggerThreshold: 0.41,
    globalAmpScale: 0.92,
    arousalDecaySec: 7.2,
    valenceDecaySec: 26.0,
    sensitivities: { happy: 1.08, tease: 0.85, warm: 1.38, think: 1.05, curious: 1.00, shock: 0.72, shy: 1.22, pout: 0.80, sleepy: 1.18 },
  },
  tsundere: {
    code: 'tsundere',
    zh: '灵动傲娇',
    desc: '爱接梗吐槽与反差感，突出调侃/轻嗔/害羞的灵动表现',
    targetHitBand: [0.44, 0.68],
    baseTriggerThreshold: 0.38,
    globalAmpScale: 1.08,
    arousalDecaySec: 5.8,
    valenceDecaySec: 21.0,
    sensitivities: { happy: 1.05, tease: 1.38, warm: 0.95, think: 0.92, curious: 1.05, shock: 1.12, shy: 1.32, pout: 1.35, sleepy: 0.85 },
  },
  calm: {
    code: 'calm',
    zh: '沉静克制',
    desc: '高专注效率搭档，整体收敛波动，突出思索与温和关切',
    targetHitBand: [0.25, 0.45],
    baseTriggerThreshold: 0.46,
    globalAmpScale: 0.82,
    arousalDecaySec: 7.5,
    valenceDecaySec: 24.0,
    sensitivities: { happy: 0.88, tease: 0.78, warm: 1.12, think: 1.22, curious: 1.05, shock: 0.62, shy: 0.75, pout: 0.72, sleepy: 0.92 },
  },
});

// Patch 2 guardrails: strict isolation for urgent alerts & exploratory technical tasks
export const TASK_URGENT_SAFE = new Set(['think', 'shock', 'neutral']);
export const TASK_EXPLORATORY_SAFE = new Set(['think', 'shock', 'curious', 'neutral']);
export const URGENT_TRIGGER_KINDS = new Set([
  'sensor:gpu_vram_high',
  'error_dialog',
  'sensor:disk_full',
  'sensor:thermal_high',
  'sensor:oom_risk',
]);

// Lexicon patterns faithful to `stage_director.rs` / `emotion_calibrator.rs` for zero-dep calibration
const LEXICON_RULES = [
  { emotion: 'happy',   re: /哈哈|开心|太棒|太好了|耶|好耶|nice|awesome|棒极了|真香|爽|漂亮|厉害|搞定了|终于通了|赞|喜翻/i, w: 0.46 },
  { emotion: 'tease',   re: /嘿嘿|笑死|嘴硬|手痒|又来|算你|捉到|偷懒|摸鱼|吃醋|调侃|坏笑|剁手|扩建|哟[，, ]/i, w: 0.48 },
  { emotion: 'warm',    re: /辛苦了|抱抱|慢慢|陪你|放心|没事|我在|稳住|别急|暖|照顾好|茶|歇口气|松口气|舒服|治愈/i, w: 0.44 },
  { emotion: 'think',   re: /分析|原因|排查|思路|架构|方案|原理|验证|实验|推演|拆解|对比|逻辑|边界|条件|权重|指标/i, w: 0.40 },
  { emotion: 'curious', re: /好奇|什么意思|怎么回事|为啥|为什么|哪款|哪个|怎么看|要不要|试试看|展开说说|有意思/i, w: 0.44 },
  { emotion: 'shock',   re: /卧槽|离谱|竟然|居然|炸了|崩了|爆了|顶满|95%|OOM|惊了|吓|怎么会|没想到|暴涨/i, w: 0.50 },
  { emotion: 'shy',     re: /害羞|不好意思|才不是|脸红|略尴尬|咳咳|别夸|怪不好|才没/i, w: 0.48 },
  { emotion: 'pout',    re: /哼[，,!！。]?|气死|不理你|烦死了|讨厌|吐槽|无语|坑爹|破防|翻车|头大|太糙了|离大谱/i, w: 0.46 },
  { emotion: 'sleepy',  re: /困了|好困|打哈欠|犯困|慵懒|发呆|放空|夜深|凌晨|迷糊/i, w: 0.45 },
];

const INLINE_TAG_RE = /\[e:([a-z_]+)\]/i;
const CODE_FENCE_RE = /```[\s\S]*?```/g;
const SYSTEM_NOISE_RE = /^(?:\[SYSTEM|<SYSTEM_MESSAGE|<runtime_tail|\[TOOL_RESULT|^\s*\{[\s\S]*"(?:cmd|ok|tool|schema)")/i;
const ENG_CONTEXT_RE = /(?:```|src\/|\.mjs|\.rs|\.json|HTTP\s*\d{3}|Error:|TypeError|cargo\s+test|git\s+|PR\b|API\b|token|shader|VRAM|OOM|E\d{4})/i;

function clamp(v, lo, hi, fallback) {
  const n = Number(v);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(lo, Math.min(hi, n));
}

function round2(v) {
  return Math.round(Number(v) * 100) / 100;
}

function round3(v) {
  return Math.round(Number(v) * 1000) / 1000;
}

function readJsonSafe(file) {
  try {
    if (!file || !fs.existsSync(file)) return null;
    return JSON.parse(fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
  } catch {
    return null;
  }
}

function writeJsonAtomic(file, obj) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const tmp = file + '.tmp';
  fs.writeFileSync(tmp, JSON.stringify(obj, null, 2), 'utf8');
  fs.renameSync(tmp, file);
}

export function normalizePresetCode(raw) {
  const s = String(raw || '').trim().toLowerCase();
  if (s === 'lively' || s === 'energetic' || s === 'vtuber' || s === '活泼' || s === '活泼外向') return 'lively';
  if (s === 'gentle' || s === 'warm' || s === 'soft' || s === '温柔' || s === '温柔治愈') return 'gentle';
  if (s === 'tsundere' || s === 'playful' || s === '傲娇' || s === '灵动傲娇') return 'tsundere';
  if (s === 'calm' || s === 'quiet' || s === 'focus' || s === '沉静' || s === '沉静克制') return 'calm';
  return 'balanced';
}

export function createProfileFromPreset(presetRaw = 'balanced') {
  const code = normalizePresetCode(presetRaw);
  const p = BIAS_PRESETS[code] || BIAS_PRESETS.balanced;
  return {
    version: 1,
    preset: p.code,
    emotionSensitivities: { ...p.sensitivities },
    baseTriggerThreshold: p.baseTriggerThreshold,
    engineeringTriggerThreshold: 0.65,
    listenerIntensityCap: 0.35,
    prosodyFallbackCap: 0.30,
    globalAmpScale: p.globalAmpScale,
    arousalDecaySec: p.arousalDecaySec,
    valenceDecaySec: p.valenceDecaySec,
    antiRepeatDecay: 0.12,
  };
}

export function normalizeEmotionProfile(raw, fallbackPreset = 'balanced') {
  const preset = normalizePresetCode(raw?.preset || fallbackPreset);
  const base = createProfileFromPreset(preset);
  const src = raw && typeof raw === 'object' ? raw : {};
  const srcSens = (src.emotionSensitivities && typeof src.emotionSensitivities === 'object')
    ? src.emotionSensitivities
    : {};
  const emotionSensitivities = {};
  for (const em of NON_NEUTRAL_EMOTIONS) {
    emotionSensitivities[em] = round2(clamp(srcSens[em], 0.30, 2.00, base.emotionSensitivities[em]));
  }
  const baseTriggerThreshold = round2(clamp(src.baseTriggerThreshold, 0.24, 0.72, base.baseTriggerThreshold));
  const engineeringTriggerThreshold = round2(
    clamp(src.engineeringTriggerThreshold, Math.max(0.48, baseTriggerThreshold), 0.92, base.engineeringTriggerThreshold)
  );
  return {
    version: 1,
    preset,
    emotionSensitivities,
    baseTriggerThreshold,
    engineeringTriggerThreshold,
    listenerIntensityCap: round2(clamp(src.listenerIntensityCap, 0.20, 0.52, base.listenerIntensityCap)),
    prosodyFallbackCap: round2(clamp(src.prosodyFallbackCap, 0.18, 0.50, base.prosodyFallbackCap)),
    globalAmpScale: round2(clamp(src.globalAmpScale, 0.65, 1.35, base.globalAmpScale)),
    arousalDecaySec: round2(clamp(src.arousalDecaySec, 2.5, 16.0, base.arousalDecaySec)),
    valenceDecaySec: round2(clamp(src.valenceDecaySec, 8.0, 45.0, base.valenceDecaySec)),
    antiRepeatDecay: round2(clamp(src.antiRepeatDecay, 0.05, 0.40, base.antiRepeatDecay)),
  };
}

export function normalizeSensitivityOverrides(raw) {
  const out = {};
  if (!raw || typeof raw !== 'object') return out;
  for (const em of NON_NEUTRAL_EMOTIONS) {
    const v = raw[em];
    if (v === null || v === undefined || v === '') continue;
    const n = Number(v);
    if (Number.isFinite(n)) out[em] = round2(clamp(n, 0.30, 2.00, 1.0));
  }
  return out;
}

export function isUrgentAlertRule(rule, triggerKind = null) {
  const kinds = Array.isArray(rule?.when?.triggerKind) ? rule.when.triggerKind : [];
  if (triggerKind && URGENT_TRIGGER_KINDS.has(String(triggerKind))) return true;
  if (kinds.some((k) => URGENT_TRIGGER_KINDS.has(String(k)))) return true;
  const idStr = String(rule?.id || '').toLowerCase();
  if (idStr.includes('vram') || idStr.includes('oom') || idStr.includes('error_dialog')) return true;
  return false;
}

/**
 * Validate and normalize a rule's emotion pool:
 * - Enforces valid EmotionKind values & positive weights
 * - Enforces Urgent-Alert guardrail (think/shock/neutral only) & strict engineering task guardrail
 * - Enforces 5-cluster orthogonal uniqueness (max 1 item per cluster, up to 3 items total)
 * - Normalizes weights to sum to 1.0
 */
export function validateRuleEmotionPool(rawItems, rule, emotionProfile, stats = null) {
  const warnings = [];
  if (!Array.isArray(rawItems) || !rawItems.length) {
    return { items: [], warnings: ['empty_pool'] };
  }
  const isTask = rule?.domain === 'task';
  const isUrgent = isUrgentAlertRule(rule);
  const strictEng = Number(emotionProfile?.engineeringTriggerThreshold ?? 0.65) >= 0.70;

  const validRaw = rawItems
    .map((item) => ({
      emotion: String(item?.emotion || '').trim().toLowerCase(),
      weight: clamp(item?.weight, 0.05, 1.0, 0.3),
    }))
    .filter((x) => Boolean(EMOTION_META[x.emotion]));

  if (!validRaw.length) return { items: [], warnings: ['no_valid_emotions'] };

  if (stats) {
    stats.rawPoolsEvaluated += 1;
    stats.rawTotalItems += validRaw.length;
  }

  const domainFiltered = [];
  for (const item of validRaw) {
    if (isUrgent && !TASK_URGENT_SAFE.has(item.emotion)) {
      warnings.push(`urgent_blocked:${item.emotion}`);
      if (stats) {
        if (item.emotion === 'curious') stats.urgentAlertCuriousBlocked += 1;
        else stats.taskEmotionLeakagesBlocked += 1;
      }
      continue;
    }
    if (isTask && strictEng && !TASK_EXPLORATORY_SAFE.has(item.emotion)) {
      warnings.push(`task_blocked:${item.emotion}`);
      if (stats) stats.taskEmotionLeakagesBlocked += 1;
      continue;
    }
    domainFiltered.push(item);
  }

  const byCluster = new Map();
  for (const item of domainFiltered) {
    const cluster = EMOTION_META[item.emotion].cluster;
    if (byCluster.has(cluster)) {
      warnings.push(`cluster_collision:${cluster}:${item.emotion}`);
      if (stats) stats.synonymClusterCollisions += 1;
      if (item.weight > byCluster.get(cluster).weight) {
        byCluster.set(cluster, { ...item, cluster });
      }
    } else {
      byCluster.set(cluster, { ...item, cluster });
    }
  }

  let deduped = [...byCluster.values()].sort((a, b) => b.weight - a.weight).slice(0, 3);
  if (!deduped.length) {
    if (isUrgent) {
      deduped = [{ emotion: 'think', cluster: 'C_ANALYTIC', weight: 0.65 }, { emotion: 'neutral', cluster: 'C_WARM', weight: 0.35 }];
    } else if (isTask) {
      deduped = [{ emotion: 'think', cluster: 'C_ANALYTIC', weight: 0.7 }, { emotion: 'neutral', cluster: 'C_WARM', weight: 0.3 }];
    } else {
      deduped = buildDynamicFallbackPool('life', null, emotionProfile);
    }
  }

  const sum = deduped.reduce((a, b) => a + b.weight, 0) || 1;
  const items = deduped.map((x) => ({
    emotion: x.emotion,
    cluster: x.cluster,
    weight: round2(x.weight / sum),
  }));
  if (stats) stats.postGuardrailTotalItems += items.length;
  return { items, warnings };
}

/** Build a profile-aware fallback pool when a rule has no explicit pool yet. */
export function buildDynamicFallbackPool(domain, triggerKind, emotionProfile) {
  const sens = emotionProfile?.emotionSensitivities || {};
  const s = (em) => Number(sens[em] ?? 1.0);
  if (URGENT_TRIGGER_KINDS.has(String(triggerKind || ''))) {
    const useShock = s('shock') >= 1.25;
    return [
      { emotion: useShock ? 'shock' : 'think', cluster: 'C_ANALYTIC', weight: useShock ? 0.55 : 0.65 },
      { emotion: 'neutral', cluster: 'C_WARM', weight: useShock ? 0.45 : 0.35 },
    ];
  }
  if (domain === 'task') {
    return [
      { emotion: 'think', cluster: 'C_ANALYTIC', weight: 0.60 },
      { emotion: 'curious', cluster: 'C_CURIOUS', weight: 0.25 },
      { emotion: 'neutral', cluster: 'C_WARM', weight: 0.15 },
    ];
  }
  // Life / mixed: dynamically pick highest-sensitivity representative from top 3 orthogonal clusters
  const candidates = [
    { cluster: 'C_TEASE',      pick: s('tease') >= s('pout') ? 'tease' : 'pout',         score: Math.max(s('tease'), s('pout')) },
    { cluster: 'C_CURIOUS',    pick: s('happy') >= s('curious') ? 'happy' : 'curious',   score: Math.max(s('happy'), s('curious')) },
    { cluster: 'C_SOFT_QUIET', pick: s('shy') >= s('sleepy') ? 'shy' : 'sleepy',         score: Math.max(s('shy'), s('sleepy')) },
    { cluster: 'C_WARM',       pick: 'warm',                                             score: s('warm') },
  ].sort((a, b) => b.score - a.score).slice(0, 3);

  const rawSum = candidates.reduce((a, b) => a + b.score, 0) || 1;
  return candidates.map((c) => ({
    emotion: c.pick,
    cluster: c.cluster,
    weight: round2(c.score / rawSum),
  }));
}

/**
 * Dual-axis anti-repeat emotion sampling (Patch 1 + Patch 2):
 * Penalizes BOTH global recent-2 emitted emotions AND the same rule's last emitted emotion.
 */
export function selectEmotionForEvent({
  ruleId,
  rule,
  domain,
  triggerKind,
  ruleEmotionPools,
  emotionProfile,
  recentEmotions = [],
  lastEmotionByRule = {},
  rng = Math.random,
}) {
  const ruleKey = ruleId || `domain:${domain || 'mixed'}`;
  const stored = ruleId && ruleEmotionPools?.[ruleId]?.items?.length ? ruleEmotionPools[ruleId].items : null;
  let pool = stored ? stored.map((x) => ({ ...x })) : buildDynamicFallbackPool(domain, triggerKind, emotionProfile);

  // Runtime Patch 2 safety belt for urgent triggers
  if (isUrgentAlertRule(rule, triggerKind)) {
    const safe = pool.filter((x) => TASK_URGENT_SAFE.has(x.emotion));
    pool = safe.length
      ? safe
      : [
          { emotion: Number(emotionProfile?.emotionSensitivities?.shock || 1) >= 1.25 ? 'shock' : 'think', cluster: 'C_ANALYTIC', weight: 0.65 },
          { emotion: 'neutral', cluster: 'C_WARM', weight: 0.35 },
        ];
  }

  const sens = emotionProfile?.emotionSensitivities || {};
  const decay = clamp(emotionProfile?.antiRepeatDecay, 0.05, 0.40, 0.12);
  const recent2 = recentEmotions.slice(-2);
  const ruleLast = lastEmotionByRule[ruleKey] || null;

  const scored = pool.map((item) => {
    let eff = Math.max(0.05, Number(item.weight) || 0.3);
    const s = Number(sens[item.emotion] ?? 1.0);
    if (Number.isFinite(s) && s > 0) eff *= Math.pow(s, 0.55);
    if (recent2.includes(item.emotion)) eff *= decay;
    if (ruleLast && ruleLast === item.emotion && pool.length > 1) {
      eff *= decay * 0.75;
    }
    return { ...item, eff: Math.max(0.005, eff) };
  });

  const total = scored.reduce((a, b) => a + b.eff, 0) || 1;
  let r = rng() * total;
  let chosen = scored[scored.length - 1];
  for (const item of scored) {
    r -= item.eff;
    if (r <= 0) {
      chosen = item;
      break;
    }
  }

  const meta = EMOTION_META[chosen.emotion] || EMOTION_META.neutral;
  const ampScale = clamp(emotionProfile?.globalAmpScale, 0.65, 1.35, 1.0);
  const rawSens = Number(sens[chosen.emotion] ?? 1.0);
  const expressionIntensity = round2(Math.min(1.5, Math.max(0.45, rawSens * ampScale * 0.68)));

  return {
    ruleKey,
    emotion: chosen.emotion,
    zh: meta.zh,
    cluster: meta.cluster,
    posture: meta.posture,
    expressionIntensity,
    poolSource: stored ? (ruleEmotionPools[ruleId]?.source || 'pool') : 'profile_default',
    poolSnapshot: pool.map((x) => `${x.emotion}:${x.weight}`),
  };
}

/** Tail-read small line slice from a session's `index.jsonl` without loading huge files into RAM. */
function readTailLines(filePath, maxBytes = 64 * 1024, maxLines = 40) {
  let fd;
  try {
    fd = fs.openSync(filePath, 'r');
    const st = fs.fstatSync(fd);
    if (!st.size) return [];
    const len = Math.min(st.size, maxBytes);
    const start = Math.max(0, st.size - len);
    const buf = Buffer.alloc(len);
    const n = fs.readSync(fd, buf, 0, len, start);
    if (n <= 0) return [];
    let str = buf.subarray(0, n).toString('utf8');
    if (start > 0) {
      const nl = str.indexOf('\n');
      if (nl >= 0) str = str.slice(nl + 1);
    }
    const lines = str.split('\n').map((l) => l.trim()).filter(Boolean);
    return lines.slice(-maxLines);
  } catch {
    return [];
  } finally {
    if (fd !== undefined) {
      try { fs.closeSync(fd); } catch {}
    }
  }
}

/** Read recent natural-language chat samples from Soul's `dataDir/sessions` (read-only, capped). */
export function collectLocalSessionSamples(dataDir, limit = 120) {
  const cap = Math.round(clamp(limit, 20, 500, 120));
  if (!dataDir) return { samples: [], sourceDesc: '无本地数据目录（零语料预设模式）' };
  const sessionsRoot = path.join(dataDir, 'sessions');
  if (!fs.existsSync(sessionsRoot)) {
    return { samples: [], sourceDesc: '本地暂无历史会话目录（零语料预设模式）' };
  }
  let dirs = [];
  try {
    dirs = fs.readdirSync(sessionsRoot, { withFileTypes: true })
      .filter((d) => d.isDirectory())
      .map((d) => {
        const idx = path.join(sessionsRoot, d.name, 'index.jsonl');
        try {
          const st = fs.statSync(idx);
          return { name: d.name, idx, mtimeMs: st.mtimeMs };
        } catch {
          return null;
        }
      })
      .filter(Boolean)
      .sort((a, b) => b.mtimeMs - a.mtimeMs)
      .slice(0, 18);
  } catch {
    return { samples: [], sourceDesc: '会话目录读取受限' };
  }

  const collected = [];
  for (const d of dirs) {
    if (collected.length >= cap) break;
    const lines = readTailLines(d.idx, 48 * 1024, 30);
    for (let i = lines.length - 1; i >= 0 && collected.length < cap; i--) {
      try {
        const row = JSON.parse(lines[i]);
        const role = row.type === 'user' || row.type === 'assistant' ? row.type : null;
        const text = String(row.text || '').trim();
        if (!role || text.length < 2) continue;
        collected.push({ role, text: text.slice(0, 480), sessionId: d.name });
      } catch {}
    }
  }
  return {
    samples: collected.reverse(),
    sourceDesc: collected.length
      ? `本机 AgentSoul 历史会话（采样 ${dirs.length} 个近期会话，共 ${collected.length} 条消息）`
      : '本机近期会话无可用文本消息（零语料预设模式）',
  };
}

/** Score one message against an EmotionTuningProfile (pure, deterministic, mirrors stage_director.rs). */
function evaluateSample(sample, profile) {
  const raw = String(sample?.text || '').trim();
  if (!raw || SYSTEM_NOISE_RE.test(raw)) {
    return { kind: 'noise', emotion: 'neutral', inlineTag: false, codeBlocks: 0 };
  }
  const codeBlocks = (raw.match(CODE_FENCE_RE) || []).length;
  const cleaned = raw.replace(CODE_FENCE_RE, ' ').replace(/\s+/g, ' ').trim();
  if (cleaned.length < 3) {
    return { kind: 'noise', emotion: 'neutral', inlineTag: false, codeBlocks };
  }

  const inlineMatch = cleaned.match(INLINE_TAG_RE);
  if (inlineMatch && EMOTION_META[inlineMatch[1].toLowerCase()]) {
    return { kind: 'active', emotion: inlineMatch[1].toLowerCase(), inlineTag: true, codeBlocks };
  }

  const isEng = codeBlocks > 0 || ENG_CONTEXT_RE.test(raw);
  const threshold = isEng ? profile.engineeringTriggerThreshold : profile.baseTriggerThreshold;

  let bestEmo = 'neutral';
  let bestScore = 0;
  for (const rule of LEXICON_RULES) {
    if (rule.re.test(cleaned)) {
      const sens = Number(profile.emotionSensitivities?.[rule.emotion] ?? 1.0);
      const score = rule.w * sens;
      if (score > bestScore) {
        bestScore = score;
        bestEmo = rule.emotion;
      }
    }
  }

  // Prosody fallback when no lexicon match crossed threshold
  if (bestScore < threshold) {
    const prosCap = Number(profile.prosodyFallbackCap ?? 0.30);
    if (/[！!]/.test(cleaned)) {
      const s = Math.min(prosCap + 0.14, 0.56) * Number(profile.emotionSensitivities?.happy ?? 1.0);
      if (s >= threshold && s > bestScore) { bestScore = s; bestEmo = 'happy'; }
    } else if (/[？?]/.test(cleaned)) {
      const s = Math.min(prosCap + 0.12, 0.52) * Number(profile.emotionSensitivities?.curious ?? 1.0);
      if (s >= threshold && s > bestScore) { bestScore = s; bestEmo = 'curious'; }
    } else if (/[~～]/.test(cleaned)) {
      const s = Math.min(prosCap + 0.12, 0.52) * Number(profile.emotionSensitivities?.warm ?? 1.0);
      if (s >= threshold && s > bestScore) { bestScore = s; bestEmo = 'warm'; }
    }
  }

  return {
    kind: 'active',
    emotion: bestScore >= threshold ? bestEmo : 'neutral',
    inlineTag: false,
    codeBlocks,
  };
}

function evaluateCorpus(samples, profile) {
  const dist = {};
  for (const e of EMOTION_KINDS) dist[e] = 0;
  let active = 0, noise = 0, nonNeutral = 0, assistantSamples = 0, inlineTagHits = 0, totalCodeBlocks = 0;
  for (const s of samples) {
    const r = evaluateSample(s, profile);
    totalCodeBlocks += r.codeBlocks;
    if (r.kind === 'noise') {
      noise += 1;
      continue;
    }
    active += 1;
    if (s.role === 'assistant') assistantSamples += 1;
    if (r.inlineTag) inlineTagHits += 1;
    dist[r.emotion] = (dist[r.emotion] || 0) + 1;
    if (r.emotion !== 'neutral') nonNeutral += 1;
  }
  let domEmo = null, domCnt = 0;
  for (const em of NON_NEUTRAL_EMOTIONS) {
    if ((dist[em] || 0) > domCnt) {
      domCnt = dist[em] || 0;
      domEmo = em;
    }
  }
  return {
    totalSamples: samples.length,
    activeSamples: active,
    noiseSamples: noise,
    noiseRatio: samples.length ? round3(noise / samples.length) : 0,
    assistantSamples,
    inlineTagHits,
    inlineTagRate: assistantSamples ? round3(inlineTagHits / assistantSamples) : 0,
    totalCodeBlocks,
    nonNeutralHits: nonNeutral,
    activeHitRate: active ? round3(nonNeutral / active) : 0,
    dominantEmotion: domEmo,
    dominantCount: domCnt,
    dominantShare: nonNeutral ? round3(domCnt / nonNeutral) : 0,
    distribution: dist,
  };
}

/**
 * Pure calibration algorithm faithful to `emotion_calibrator.rs`:
 * baseline audit -> corpus diagnosis -> preset + user-locked sensitivity overrides
 * -> prosody cap -> engineering threshold -> 2-round threshold closure -> dominant-emotion damping.
 */
export function runCalibrationOnSamples({
  samples = [],
  sourceDesc = '',
  baselineProfile = null,
  biasPreset = 'balanced',
  sensitivityOverrides = {},
  autoDampDominant = true,
}) {
  const presetCode = normalizePresetCode(biasPreset);
  const presetMeta = BIAS_PRESETS[presetCode] || BIAS_PRESETS.balanced;
  const baseline = normalizeEmotionProfile(baselineProfile || createProfileFromPreset('balanced'));
  const overrides = normalizeSensitivityOverrides(sensitivityOverrides);

  const before = evaluateCorpus(samples, baseline);
  const [targetLo, targetHi] = presetMeta.targetHitBand;

  const candidate = createProfileFromPreset(presetCode);
  const adjustments = [];

  if (presetCode !== baseline.preset) {
    adjustments.push({
      param: 'preset',
      before: BIAS_PRESETS[baseline.preset]?.zh || baseline.preset,
      after: presetMeta.zh,
      reason: `按初始化倾向切换为「${presetMeta.zh}」，同步更新 9 类情绪基础灵敏度与表达张力`,
    });
  }

  for (const [em, val] of Object.entries(overrides)) {
    const oldVal = baseline.emotionSensitivities[em];
    candidate.emotionSensitivities[em] = val;
    adjustments.push({
      param: `sensitivity.${em}`,
      before: `${oldVal.toFixed(2)}x`,
      after: `${val.toFixed(2)}x（用户锁定）`,
      reason: `按你设定的「${EMOTION_META[em]?.zh || em}」初始倾向系数锁定，校准期不自动回调`,
    });
  }

  if (before.activeSamples >= 5) {
    // 1. Prosody fallback cap adaptation
    if (before.assistantSamples >= 3 && before.inlineTagRate < 0.05) {
      const oldCap = candidate.prosodyFallbackCap;
      const newCap = (presetCode === 'lively' || presetCode === 'tsundere') ? 0.38 : (presetCode === 'calm' ? 0.28 : 0.35);
      if (Math.abs(newCap - oldCap) >= 0.02) {
        candidate.prosodyFallbackCap = newCap;
        adjustments.push({
          param: 'prosodyFallbackCap',
          before: oldCap.toFixed(2),
          after: newCap.toFixed(2),
          reason: '近期助手历史回复未含 [e:...] 句内标签，适度放宽韵律兜底上限以保持活人质感',
        });
      }
    } else if (before.inlineTagRate >= 0.25) {
      const oldCap = candidate.prosodyFallbackCap;
      candidate.prosodyFallbackCap = 0.24;
      if (Math.abs(0.24 - oldCap) >= 0.02) {
        adjustments.push({
          param: 'prosodyFallbackCap',
          before: oldCap.toFixed(2),
          after: '0.24',
          reason: '检测到历史回复已稳定携带句内微标记，收紧韵律兜底以免干扰主表达',
        });
      }
    }

    // 2. Engineering threshold tightening for high-code/high-noise corpora
    if (before.noiseRatio >= 0.35 || before.totalCodeBlocks >= 4) {
      const oldEng = candidate.engineeringTriggerThreshold;
      const newEng = round2(Math.min(0.78, oldEng + 0.06));
      if (newEng > oldEng + 0.005) {
        candidate.engineeringTriggerThreshold = newEng;
        adjustments.push({
          param: 'engineeringTriggerThreshold',
          before: oldEng.toFixed(2),
          after: newEng.toFixed(2),
          reason: `历史语料中工程/代码占比较高（噪声 ${Math.round(before.noiseRatio * 100)}%，含 ${before.totalCodeBlocks} 段代码块），抬高工程语境门槛保持技术排障冷静克制`,
        });
      }
    }

    // 3. Up to 2 closed-loop rounds tuning baseTriggerThreshold into preset target hit band
    const origThresh = candidate.baseTriggerThreshold;
    for (let round = 0; round < 2; round++) {
      const trial = evaluateCorpus(samples, candidate);
      if (trial.activeHitRate < targetLo) {
        const gap = Math.min(0.30, targetLo - trial.activeHitRate);
        const step = clamp(gap * 0.35, 0.03, 0.09, 0.05);
        const next = round2(Math.max(0.26, candidate.baseTriggerThreshold - step));
        if (Math.abs(next - candidate.baseTriggerThreshold) < 0.005) break;
        candidate.baseTriggerThreshold = next;
      } else if (trial.activeHitRate > targetHi) {
        const excess = Math.min(0.30, trial.activeHitRate - targetHi);
        const step = clamp(excess * 0.40, 0.03, 0.10, 0.05);
        const next = round2(Math.min(0.66, candidate.baseTriggerThreshold + step));
        if (Math.abs(next - candidate.baseTriggerThreshold) < 0.005) break;
        candidate.baseTriggerThreshold = next;
      } else {
        break;
      }
    }
    if (Math.abs(candidate.baseTriggerThreshold - origThresh) >= 0.01) {
      adjustments.push({
        param: 'baseTriggerThreshold',
        before: origThresh.toFixed(2),
        after: candidate.baseTriggerThreshold.toFixed(2),
        reason: candidate.baseTriggerThreshold < origThresh
          ? `历史语料表达偏克制（命中率 ${(before.activeHitRate * 100).toFixed(1)}% < ${Math.round(targetLo * 100)}%），下调基础触发门槛提升鲜活度`
          : `历史语料情绪词很密集（命中率 ${(before.activeHitRate * 100).toFixed(1)}% > ${Math.round(targetHi * 100)}%），适度抬高门槛避免过密`,
      });
    }

    // 4. Optional anti-monopolization damping (>48% single emotion & not user-locked)
    if (autoDampDominant) {
      const mid = evaluateCorpus(samples, candidate);
      if (mid.dominantEmotion && mid.dominantCount >= 6 && mid.dominantShare > 0.48 && overrides[mid.dominantEmotion] === undefined) {
        const oldS = candidate.emotionSensitivities[mid.dominantEmotion];
        const newS = round2(Math.max(0.55, oldS * 0.80));
        if (oldS - newS >= 0.04) {
          candidate.emotionSensitivities[mid.dominantEmotion] = newS;
          adjustments.push({
            param: `sensitivity.${mid.dominantEmotion}`,
            before: `${oldS.toFixed(2)}x`,
            after: `${newS.toFixed(2)}x`,
            reason: `历史语料中「${EMOTION_META[mid.dominantEmotion]?.zh}」占比达 ${Math.round(mid.dominantShare * 100)}%（${mid.dominantCount} 条），轻度回调避免单一情绪刷屏`,
          });
        }
      }
    }
  }

  const recommendedProfile = normalizeEmotionProfile(candidate, presetCode);
  const after = evaluateCorpus(samples, recommendedProfile);

  let corpusStyleZh = '均衡自然日常型';
  if (before.activeSamples === 0) corpusStyleZh = '零语料 / 预设初始化模式（可随时按历史会话重新校准）';
  else if (before.noiseRatio >= 0.35 && before.activeHitRate < targetLo) corpusStyleZh = '高工程代码混合 + 内敛克制表达型';
  else if (before.noiseRatio >= 0.35) corpusStyleZh = '高工程代码与日常杂谈混合型';
  else if (before.activeHitRate < targetLo) corpusStyleZh = '内敛克制型（口语感叹与显式情绪词偏少）';
  else if (before.activeHitRate > targetHi) corpusStyleZh = '热烈高表达型（口语感叹与情绪词密度高）';

  const allocationTable = NON_NEUTRAL_EMOTIONS.map((em) => ({
    emotion: em,
    emotionZh: EMOTION_META[em].zh,
    cluster: EMOTION_META[em].cluster,
    sensitivity: recommendedProfile.emotionSensitivities[em],
    userLocked: overrides[em] !== undefined,
    beforeHits: before.distribution[em] || 0,
    afterHits: after.distribution[em] || 0,
  }));

  return {
    ok: true,
    calibratedAt: new Date().toISOString(),
    sourceDesc: sourceDesc || (samples.length ? `采样 ${samples.length} 条消息` : '零语料预设初始化'),
    selectedBias: presetCode,
    selectedBiasZh: presetMeta.zh,
    diagnostics: {
      totalSamples: before.totalSamples,
      activeSamples: before.activeSamples,
      noiseRatio: before.noiseRatio,
      baselineHitRate: before.activeHitRate,
      afterHitRate: after.activeHitRate,
      targetHitRateMin: targetLo,
      targetHitRateMax: targetHi,
      dominantEmotion: before.dominantEmotion,
      dominantEmotionZh: before.dominantEmotion ? EMOTION_META[before.dominantEmotion]?.zh : null,
      dominantShare: before.dominantShare,
      corpusStyleZh,
    },
    adjustments,
    allocationTable,
    recommendedProfile,
  };
}

/**
 * Stateful, disk-persisted Emotion Engine controller owned by the plugin runtime.
 */
export function createEmotionEngine({ pluginDataDir, dataDir = '', onStateChanged = null, log = () => {} } = {}) {
  const statePath = path.join(pluginDataDir, 'emotion-state.json');
  const profileCompatPath = path.join(pluginDataDir, 'emotion-profile.json');
  let stateChangedCb = typeof onStateChanged === 'function' ? onStateChanged : null;

  const saved = readJsonSafe(statePath);
  const compatProfile = !saved ? readJsonSafe(profileCompatPath) : null;

  const savedLive = (saved?.liveState && typeof saved.liveState === 'object') ? saved.liveState : {};
  const initDom = EMOTION_META[savedLive.dominantEmotion] ? savedLive.dominantEmotion : 'neutral';

  const state = {
    version: 1,
    enabled: saved?.enabled !== false,
    calibrationConfig: {
      biasPreset: normalizePresetCode(saved?.calibrationConfig?.biasPreset || compatProfile?.preset || 'balanced'),
      sensitivityOverrides: normalizeSensitivityOverrides(saved?.calibrationConfig?.sensitivityOverrides || {}),
      sampleLimit: Math.round(clamp(saved?.calibrationConfig?.sampleLimit, 20, 500, 120)),
      autoDampDominant: saved?.calibrationConfig?.autoDampDominant !== false,
    },
    profile: normalizeEmotionProfile(saved?.profile || compatProfile || createProfileFromPreset('balanced')),
    ruleEmotionPools: {},
    recentEmotions: Array.isArray(saved?.recentEmotions) ? saved.recentEmotions.slice(-10) : [],
    lastEmotionByRule: (saved?.lastEmotionByRule && typeof saved.lastEmotionByRule === 'object') ? { ...saved.lastEmotionByRule } : {},
    byRuleEmotionWindow: (saved?.byRuleEmotionWindow && typeof saved.byRuleEmotionWindow === 'object') ? { ...saved.byRuleEmotionWindow } : {},
    liveState: {
      dominantEmotion: initDom,
      moodValence: round3(clamp(savedLive.moodValence, -1, 1, 0.0)),
      moodArousal: round3(clamp(savedLive.moodArousal, 0, 1, 0.15)),
      intensity: round3(clamp(savedLive.intensity, 0, 1, 0.2)),
      lastSource: String(savedLive.lastSource || 'init'),
      lastReason: String(savedLive.lastReason || ''),
      lastUpdatedAtMs: Number.isFinite(Number(savedLive.lastUpdatedAtMs)) ? Number(savedLive.lastUpdatedAtMs) : Date.now(),
    },
    emotionTimeline: Array.isArray(saved?.emotionTimeline) ? saved.emotionTimeline.slice(-MAX_EMOTION_TIMELINE) : [],
    guardStats: Object.assign(
      {
        rawPoolsEvaluated: 0,
        rawTotalItems: 0,
        postGuardrailTotalItems: 0,
        synonymClusterCollisions: 0,
        taskEmotionLeakagesBlocked: 0,
        urgentAlertCuriousBlocked: 0,
      },
      saved?.guardStats || {}
    ),
    lastCalibrationReport: saved?.lastCalibrationReport || null,
    updatedAt: saved?.updatedAt || new Date().toISOString(),
  };

  if (saved?.ruleEmotionPools && typeof saved.ruleEmotionPools === 'object') {
    for (const [rid, entry] of Object.entries(saved.ruleEmotionPools)) {
      if (entry && Array.isArray(entry.items) && entry.items.length) {
        state.ruleEmotionPools[rid] = {
          items: entry.items,
          locked: Boolean(entry.locked),
          source: String(entry.source || 'audit'),
          updatedAt: entry.updatedAt || state.updatedAt,
        };
      }
    }
  }

  function persist() {
    state.updatedAt = new Date().toISOString();
    try {
      writeJsonAtomic(statePath, state);
      writeJsonAtomic(profileCompatPath, state.profile);
    } catch (e) {
      log(`保存情绪引擎状态失败：${String(e?.message || e)}`, 'warn');
    }
  }

  function setEnabled(enabled) {
    state.enabled = Boolean(enabled);
    persist();
    return { ok: true, enabled: state.enabled };
  }

  function updateCalibrationConfig(patch = {}) {
    if (patch.biasPreset !== undefined) {
      state.calibrationConfig.biasPreset = normalizePresetCode(patch.biasPreset);
    }
    if (patch.sensitivityOverrides !== undefined) {
      state.calibrationConfig.sensitivityOverrides = normalizeSensitivityOverrides(patch.sensitivityOverrides);
    }
    if (patch.sampleLimit !== undefined) {
      state.calibrationConfig.sampleLimit = Math.round(clamp(patch.sampleLimit, 20, 500, 120));
    }
    if (typeof patch.autoDampDominant === 'boolean') {
      state.calibrationConfig.autoDampDominant = patch.autoDampDominant;
    }
    persist();
    return { ok: true, calibrationConfig: { ...state.calibrationConfig } };
  }

  function calibrate({
    biasPreset,
    sensitivityOverrides,
    sampleLimit,
    autoDampDominant,
    customSamples = null,
    sourceDesc = null,
  } = {}) {
    updateCalibrationConfig({ biasPreset, sensitivityOverrides, sampleLimit, autoDampDominant });
    let samples = [];
    let desc = sourceDesc || '';
    if (Array.isArray(customSamples)) {
      samples = customSamples;
      desc = desc || `外部传入语料（${samples.length} 条）`;
    } else {
      const col = collectLocalSessionSamples(dataDir, state.calibrationConfig.sampleLimit);
      samples = col.samples;
      desc = col.sourceDesc;
    }

    const report = runCalibrationOnSamples({
      samples,
      sourceDesc: desc,
      baselineProfile: state.profile,
      biasPreset: state.calibrationConfig.biasPreset,
      sensitivityOverrides: state.calibrationConfig.sensitivityOverrides,
      autoDampDominant: state.calibrationConfig.autoDampDominant,
    });
    state.profile = report.recommendedProfile;
    state.lastCalibrationReport = report;
    persist();
    return { ok: true, report, profile: state.profile, calibrationConfig: { ...state.calibrationConfig } };
  }

  function updateProfile(patch = {}) {
    if (patch.applyPreset) {
      const pCode = normalizePresetCode(patch.applyPreset);
      state.calibrationConfig.biasPreset = pCode;
      state.profile = createProfileFromPreset(pCode);
      persist();
      return { ok: true, profile: state.profile, appliedPreset: pCode };
    }
    if (patch.importProfile && typeof patch.importProfile === 'object') {
      state.profile = normalizeEmotionProfile(patch.importProfile);
      state.calibrationConfig.biasPreset = state.profile.preset;
      persist();
      return { ok: true, profile: state.profile, imported: true };
    }
    const merged = {
      ...state.profile,
      ...patch,
      emotionSensitivities: {
        ...state.profile.emotionSensitivities,
        ...(patch.emotionSensitivities || {}),
      },
    };
    state.profile = normalizeEmotionProfile(merged, state.profile.preset);
    persist();
    return { ok: true, profile: state.profile };
  }

  function upsertRulePool({ ruleId, items, locked = null, rule = null }) {
    const rid = String(ruleId || '').trim();
    if (!rid) return { ok: false, error: 'ruleId 不能为空' };
    const validated = validateRuleEmotionPool(items, rule, state.profile, null);
    if (!validated.items.length) {
      return { ok: false, error: '至少需要 1 个有效情绪项', warnings: validated.warnings };
    }
    const prevLocked = Boolean(state.ruleEmotionPools[rid]?.locked);
    state.ruleEmotionPools[rid] = {
      items: validated.items,
      locked: typeof locked === 'boolean' ? locked : prevLocked,
      source: 'user_edited',
      updatedAt: new Date().toISOString(),
    };
    persist();
    return { ok: true, ruleId: rid, pool: state.ruleEmotionPools[rid], warnings: validated.warnings };
  }

  function notifyStateChanged(rules = []) {
    if (!stateChangedCb) return;
    try {
      stateChangedCb(getStatusSnapshot(rules));
    } catch {}
  }

  function setOnStateChanged(fn) {
    stateChangedCb = typeof fn === 'function' ? fn : null;
  }

  function toggleRulePoolLock(ruleId, locked, rule = null) {
    const rid = String(ruleId || '').trim();
    if (!rid) return { ok: false, error: 'ruleId 不能为空' };
    let existing = state.ruleEmotionPools[rid];
    if (!existing) {
      if (!rule || typeof rule !== 'object') {
        return { ok: false, error: '该规则尚未配置情绪池且未提供规则定义，无法锁定' };
      }
      const fallbackItems = buildDynamicFallbackPool(
        rule.domain || 'mixed',
        Array.isArray(rule.when?.triggerKind) ? (rule.when.triggerKind[0] || null) : null,
        state.profile
      );
      const validated = validateRuleEmotionPool(fallbackItems, rule, state.profile, null);
      const items = validated.items.length ? validated.items : fallbackItems;
      existing = {
        items,
        locked: Boolean(locked),
        source: 'user_locked_default',
        updatedAt: new Date().toISOString(),
      };
      state.ruleEmotionPools[rid] = existing;
      persist();
      return { ok: true, ruleId: rid, pool: existing, materializedDefault: true };
    }
    existing.locked = Boolean(locked);
    existing.updatedAt = new Date().toISOString();
    persist();
    return { ok: true, ruleId: rid, pool: existing };
  }

  function resetRulePool(ruleId) {
    const rid = String(ruleId || '').trim();
    if (!rid) return { ok: false, error: 'ruleId 不能为空' };
    delete state.ruleEmotionPools[rid];
    delete state.lastEmotionByRule[rid];
    delete state.byRuleEmotionWindow[rid];
    persist();
    return { ok: true, ruleId: rid, reset: true };
  }

  function pruneDeletedRules(aliveRuleIds) {
    const alive = new Set(aliveRuleIds || []);
    let pruned = 0;
    for (const rid of Object.keys(state.ruleEmotionPools)) {
      if (!alive.has(rid)) {
        delete state.ruleEmotionPools[rid];
        delete state.lastEmotionByRule[rid];
        delete state.byRuleEmotionWindow[rid];
        pruned += 1;
      }
    }
    if (pruned > 0) persist();
    return pruned;
  }

  function pickForEvent({ ruleId, rule, domain, triggerKind, rng = Math.random }) {
    if (!state.enabled) return null;
    return selectEmotionForEvent({
      ruleId,
      rule,
      domain,
      triggerKind,
      ruleEmotionPools: state.ruleEmotionPools,
      emotionProfile: state.profile,
      recentEmotions: state.recentEmotions,
      lastEmotionByRule: state.lastEmotionByRule,
      rng,
    });
  }

  function applyDecayToLiveState(nowMs) {
    const prevMs = Number(state.liveState.lastUpdatedAtMs) || nowMs;
    const dtSec = Math.max(0, (nowMs - prevMs) / 1000);
    const vTau = Math.max(1.0, Number(state.profile.valenceDecaySec) || 22.0);
    const aTau = Math.max(1.0, Number(state.profile.arousalDecaySec) || 6.0);
    const vFactor = Math.exp(-dtSec / vTau);
    const aFactor = Math.exp(-dtSec / aTau);
    const baseArousal = EMOTION_VA_ANCHORS.neutral.a;
    const decayedValence = state.liveState.moodValence * vFactor;
    const decayedArousal = baseArousal + (state.liveState.moodArousal - baseArousal) * aFactor;
    const decayedIntensity = 0.2 + (state.liveState.intensity - 0.2) * aFactor;
    return {
      dtSec,
      moodValence: round3(clamp(decayedValence, -1, 1, 0.0)),
      moodArousal: round3(clamp(decayedArousal, 0, 1, baseArousal)),
      intensity: round3(clamp(decayedIntensity, 0, 1, 0.2)),
    };
  }

  function pushTimelinePoint(point) {
    state.emotionTimeline.push(point);
    if (state.emotionTimeline.length > MAX_EMOTION_TIMELINE) {
      state.emotionTimeline.splice(0, state.emotionTimeline.length - MAX_EMOTION_TIMELINE);
    }
  }

  /**
   * 真实对话流驱动的连续情绪状态演化（Valence-Arousal + 指数时间衰减 + 共情/表达双侧分析）。
   */
  function observeConversationTurn({
    sessionId = '',
    userText = '',
    assistantText = '',
    isEngineering = null,
    source = 'conversation',
    nowMs = Date.now(),
  } = {}) {
    if (!state.enabled) {
      return { ok: true, skipped: 'disabled', liveState: { ...state.liveState } };
    }
    const ts = Number.isFinite(Number(nowMs)) ? Number(nowMs) : Date.now();
    const uStr = String(userText || '').trim();
    const aStr = String(assistantText || '').trim();
    if (!uStr && !aStr) {
      return { ok: true, skipped: 'empty', liveState: { ...state.liveState } };
    }

    const decayed = applyDecayToLiveState(ts);
    const eng = typeof isEngineering === 'boolean'
      ? isEngineering
      : (ENG_CONTEXT_RE.test(uStr) || ENG_CONTEXT_RE.test(aStr) || CODE_FENCE_RE.test(uStr) || CODE_FENCE_RE.test(aStr));

    const aEval = aStr ? evaluateSample({ role: 'assistant', text: aStr }, state.profile) : { kind: 'noise', emotion: 'neutral', inlineTag: false };
    const uEval = uStr ? evaluateSample({ role: 'user', text: uStr }, state.profile) : { kind: 'noise', emotion: 'neutral', inlineTag: false };

    let chosen = 'neutral';
    let driveWeight = 0.25;
    let reason = '平稳对话衰减';

    if (aEval.kind === 'active' && aEval.emotion !== 'neutral') {
      chosen = aEval.emotion;
      driveWeight = aEval.inlineTag ? 0.85 : 0.65;
      reason = aEval.inlineTag
        ? `助手句内标签 [e:${chosen}] 显式触发`
        : `助手回复语义触发「${EMOTION_META[chosen]?.zh || chosen}」`;
    } else if (uEval.kind === 'active' && uEval.emotion !== 'neutral') {
      // 倾听共情映射：用户情绪触发伴随式回应（强度受 listenerIntensityCap 约束）
      const empathyMap = {
        happy: 'happy',
        tease: 'tease',
        warm: 'warm',
        think: 'think',
        curious: 'curious',
        shock: eng ? 'think' : 'shock',
        shy: 'warm',
        pout: 'warm',
        sleepy: 'warm',
      };
      chosen = empathyMap[uEval.emotion] || uEval.emotion;
      const cap = clamp(state.profile.listenerIntensityCap, 0.20, 0.52, 0.35);
      driveWeight = Math.min(0.65, cap + 0.22);
      reason = `共情响应用户情绪「${EMOTION_META[uEval.emotion]?.zh || uEval.emotion}」→「${EMOTION_META[chosen]?.zh || chosen}」`;
    } else if (eng) {
      chosen = 'think';
      driveWeight = 0.38;
      reason = '工程/代码语境保持冷静专注';
    } else if (decayed.dtSec < Math.max(10, state.profile.valenceDecaySec) && Math.abs(decayed.moodValence) >= 0.15) {
      chosen = state.liveState.dominantEmotion;
      driveWeight = 0.12;
      reason = '延续上一轮余温并自然衰减';
    }

    const anchor = EMOTION_VA_ANCHORS[chosen] || EMOTION_VA_ANCHORS.neutral;
    const sens = chosen === 'neutral' ? 1.0 : Number(state.profile.emotionSensitivities?.[chosen] ?? 1.0);
    const amp = clamp(state.profile.globalAmpScale, 0.65, 1.35, 1.0);
    const effGain = clamp(driveWeight * Math.pow(Math.max(0.3, sens), 0.45) * amp, 0.12, 0.92, 0.5);

    const nextValence = round3(clamp(decayed.moodValence * (1 - effGain) + anchor.v * effGain, -1, 1, 0.0));
    const nextArousal = round3(clamp(decayed.moodArousal * (1 - effGain) + anchor.a * effGain, 0, 1, 0.15));
    const mag = Math.sqrt(nextValence * nextValence * 0.6 + nextArousal * nextArousal * 0.4);
    const nextIntensity = round3(clamp(chosen === 'neutral' ? Math.max(0.15, mag * 0.65) : Math.max(0.30, mag * amp), 0, 1, 0.2));

    state.liveState = {
      dominantEmotion: chosen,
      moodValence: nextValence,
      moodArousal: nextArousal,
      intensity: nextIntensity,
      lastSource: String(source || 'conversation'),
      lastReason: reason,
      lastUpdatedAtMs: ts,
    };

    if (chosen !== 'neutral') {
      state.recentEmotions.push(chosen);
      if (state.recentEmotions.length > 10) state.recentEmotions.shift();
    }

    const meta = EMOTION_META[chosen] || EMOTION_META.neutral;
    const entry = {
      atMs: ts,
      at: new Date(ts).toISOString(),
      sessionId: String(sessionId || ''),
      emotion: chosen,
      emotionZh: meta.zh,
      cluster: meta.cluster,
      moodValence: nextValence,
      moodArousal: nextArousal,
      intensity: nextIntensity,
      source: String(source || 'conversation'),
      reason,
    };
    pushTimelinePoint(entry);
    persist();
    notifyStateChanged();
    return {
      ok: true,
      liveState: { ...state.liveState },
      entry,
    };
  }

  function recordEmittedEmotion(ruleKey, emotion) {
    if (!state.enabled || !emotion) return;
    const ts = Date.now();
    state.recentEmotions.push(emotion);
    if (state.recentEmotions.length > 10) state.recentEmotions.shift();
    if (ruleKey) state.lastEmotionByRule[ruleKey] = emotion;

    const clean = EMOTION_META[emotion] ? emotion : 'neutral';
    const decayed = applyDecayToLiveState(ts);
    const anchor = EMOTION_VA_ANCHORS[clean] || EMOTION_VA_ANCHORS.neutral;
    const amp = clamp(state.profile.globalAmpScale, 0.65, 1.35, 1.0);
    const gain = 0.6;
    const nextValence = round3(clamp(decayed.moodValence * (1 - gain) + anchor.v * gain, -1, 1, 0.0));
    const nextArousal = round3(clamp(decayed.moodArousal * (1 - gain) + anchor.a * gain, 0, 1, 0.15));
    const nextIntensity = round3(clamp(Math.max(0.35, Math.sqrt(nextValence * nextValence * 0.6 + nextArousal * nextArousal * 0.4) * amp), 0, 1, 0.35));
    state.liveState = {
      dominantEmotion: clean,
      moodValence: nextValence,
      moodArousal: nextArousal,
      intensity: nextIntensity,
      lastSource: 'proactive_outreach',
      lastReason: `主动触达规则(${ruleKey || 'rule'})触发「${EMOTION_META[clean]?.zh || clean}」`,
      lastUpdatedAtMs: ts,
    };
    pushTimelinePoint({
      atMs: ts,
      at: new Date(ts).toISOString(),
      sessionId: '',
      emotion: clean,
      emotionZh: EMOTION_META[clean]?.zh || clean,
      cluster: EMOTION_META[clean]?.cluster || 'C_WARM',
      moodValence: nextValence,
      moodArousal: nextArousal,
      intensity: nextIntensity,
      source: 'proactive_outreach',
      reason: state.liveState.lastReason,
    });
    persist();
    notifyStateChanged();
  }

  function recordEmotionFeedback(ruleId, emotion, action) {
    if (!state.enabled || !ruleId || !emotion) return;
    if (!state.byRuleEmotionWindow[ruleId]) state.byRuleEmotionWindow[ruleId] = {};
    if (!state.byRuleEmotionWindow[ruleId][emotion]) {
      state.byRuleEmotionWindow[ruleId][emotion] = { hits: 0, helpful: 0, harmful: 0 };
    }
    const slot = state.byRuleEmotionWindow[ruleId][emotion];
    slot.hits += 1;
    const act = String(action || '').toLowerCase();
    if (act === 'accept' || act === 'ambient_escalated') slot.helpful += 1;
    else if (act.includes('reject') || act.includes('dismiss')) slot.harmful += 1;
    persist();
  }

  function applyAuditEmotionPools(rawPools, rulesAfterCommit) {
    const ruleMap = new Map((rulesAfterCommit || []).map((r) => [r.id, r]));
    let updatedCount = 0;
    let skippedLockedCount = 0;

    if (rawPools && typeof rawPools === 'object') {
      for (const [ruleId, rawArr] of Object.entries(rawPools)) {
        if (!Array.isArray(rawArr) || !rawArr.length) continue;
        const rule = ruleMap.get(ruleId);
        if (!rule || rule.then?.outreach === 'OUT_SILENT') continue;
        if (state.ruleEmotionPools[ruleId]?.locked) {
          skippedLockedCount += 1;
          continue;
        }
        const res = validateRuleEmotionPool(rawArr, rule, state.profile, state.guardStats);
        if (res.items.length) {
          state.ruleEmotionPools[ruleId] = {
            items: res.items,
            locked: false,
            source: 'audit',
            updatedAt: new Date().toISOString(),
          };
          updatedCount += 1;
        }
      }
    }

    const aliveIds = (rulesAfterCommit || []).map((r) => r.id);
    const prunedCount = pruneDeletedRules(aliveIds);
    state.byRuleEmotionWindow = {};
    persist();
    return {
      updatedCount,
      skippedLockedCount,
      prunedCount,
      guardStats: { ...state.guardStats },
    };
  }

  function compileJudgingStaticBlock() {
    if (!state.enabled) return '';
    const p = state.profile;
    const presetMeta = BIAS_PRESETS[p.preset] || BIAS_PRESETS.balanced;
    const entries = Object.entries(p.emotionSensitivities || {}).sort((a, b) => b[1] - a[1]);
    const topHigh = entries.filter(([, v]) => v >= 1.20).slice(0, 5);
    const lowSup = entries.filter(([, v]) => v <= 0.78);
    const topStr = topHigh.map(([k, v]) => `${k}(${EMOTION_META[k]?.zh || k}:${v}x)`).join('、') || '均衡自然';
    const lowStr = lowSup.map(([k, v]) => `${k}(${EMOTION_META[k]?.zh || k}:${v}x)`).join('、') || '无明显收敛项';

    return [
      '[CALIBRATED EMOTION ENGINE PROFILE (ACTIVE TEMPERAMENT ANCHOR)]',
      `- 当前人格情绪档案：${p.preset}（${presetMeta.zh}：${presetMeta.desc}）| 基础门槛=${p.baseTriggerThreshold} | 表达张力=${p.globalAmpScale}x | 工程门槛=${p.engineeringTriggerThreshold}`,
      `- 高灵敏度优势情绪（优先自然展现其辨识度与性格色彩）：${topStr}`,
      `- 低灵敏度收敛情绪（减少温吞套话）：${lowStr}`,
      '- 表达纪律：严格按本轮 `selectedEmotion`、`expressionIntensity` 与 `pragmaticPosture` 写 15~28 字极具活人辨识度的自然短句，绝不自报情绪名、绝不催睡说教、工程紧急告警保持干脆利落。',
    ].join('\n');
  }

  function compileJudgingEmotionCue(pick) {
    if (!state.enabled || !pick) return '';
    return `\n[STATE-MACHINE SELECTED EMOTION FOR THIS EVENT]\n${JSON.stringify({
      selectedEmotion: pick.emotion,
      emotionZh: pick.zh,
      pragmaticCluster: pick.cluster,
      expressionIntensity: pick.expressionIntensity,
      pragmaticPosture: pick.posture,
    })}\nIf outreach != OUT_SILENT, write shortMessage (<=28 Chinese chars) embodying pragmaticPosture & expressionIntensity without naming the emotion.`;
  }

  function compileAuditEmotionBlock(rules = []) {
    if (!state.enabled) return '';
    const p = state.profile;
    const presetMeta = BIAS_PRESETS[p.preset] || BIAS_PRESETS.balanced;
    const entries = Object.entries(p.emotionSensitivities || {}).sort((a, b) => b[1] - a[1]);
    const topHigh = entries.filter(([, v]) => v >= 1.20).slice(0, 5).map(([k, v]) => `${k}:${v}x`);
    const lowSup = entries.filter(([, v]) => v <= 0.78).map(([k, v]) => `${k}:${v}x`);

    const lockedRuleIds = Object.entries(state.ruleEmotionPools)
      .filter(([, v]) => v?.locked)
      .map(([rid]) => rid);

    const compactPools = {};
    for (const r of rules || []) {
      if (r.then?.outreach === 'OUT_SILENT') continue;
      const stored = state.ruleEmotionPools[r.id];
      if (stored?.items?.length) {
        compactPools[r.id] = {
          locked: Boolean(stored.locked),
          items: stored.items.map((x) => ({ emotion: x.emotion, weight: x.weight })),
        };
      }
    }

    return [
      '[CALIBRATED EMOTION ENGINE PROFILE & ORTHOGONAL EMOTION POOL SPEC]',
      JSON.stringify({
        preset: p.preset,
        presetDescription: presetMeta.zh,
        baseTriggerThreshold: p.baseTriggerThreshold,
        engineeringTriggerThreshold: p.engineeringTriggerThreshold,
        globalAmpScale: p.globalAmpScale,
        antiRepeatDecay: p.antiRepeatDecay,
        emotionSensitivities: p.emotionSensitivities,
        highSensitivityPriorities: topHigh,
        lowSensitivitySuppressed: lowSup,
        lockedRuleEmotionPoolIds: lockedRuleIds,
      }),
      'EMOTION POOL ASSIGNMENT RULES (top-level key "ruleEmotionPools"):',
      '- Output top-level key "ruleEmotionPools": { "<rule_id>": [ { "emotion": "...", "weight": 0.1..1.0 }, ... ] } for every active non-silent rule (DO NOT modify rules listed in lockedRuleEmotionPoolIds).',
      '- Allowed 10 EmotionKind values grouped into 5 ORTHOGONAL PRAGMATIC CLUSTERS:',
      '  * C_WARM (gentle statement, no question): "warm", "neutral"',
      '  * C_TEASE (playful banter / light complaint): "tease", "pout"',
      '  * C_CURIOUS (light question / cheerful spark): "curious", "happy"',
      '  * C_ANALYTIC (calm technical help / crisp alert): "think", "shock"',
      '  * C_SOFT_QUIET (shy contrast / ultra-brief space): "shy", "sleepy"',
      '- TEMPERAMENT & GUARDRAIL RULES:',
      '  1) FOLLOW THE USER EMOTION PROFILE WEIGHTS! Make highSensitivityPriorities the PRIMARY weights on life/companion rules and reduce lowSensitivitySuppressed emotions.',
      '  2) ANTI-SYNONYM-COLLAPSE: Each rule pool has 1~3 items from STRICTLY DIFFERENT clusters (NEVER pair two emotions from the same cluster).',
      '  3) URGENT ALERT GUARDRAIL: For urgent task alerts (sensor:gpu_vram_high, error_dialog), use ONLY "think", "shock", or "neutral" (NEVER "curious", "tease", "pout", "happy", "shy", "sleepy").',
      '  4) EXPLORATORY TASK GUARDRAIL: For exploratory tasks (github_long, stuck_bounce), use ONLY "think", "shock", "curious", or "neutral".',
      '  5) Inspect byRuleEmotionFeedback below to keep/boost helpful emotions and prune harmful ones.',
      '',
      '[CURRENT RULE EMOTION POOLS & PER-EMOTION WINDOW FEEDBACK]',
      JSON.stringify({
        currentRuleEmotionPools: compactPools,
        byRuleEmotionFeedback: state.byRuleEmotionWindow,
      }),
    ].join('\n');
  }

  function getStatusSnapshot(rules = []) {
    const effectiveRulePools = {};
    for (const r of rules || []) {
      if (r.then?.outreach === 'OUT_SILENT') continue;
      const stored = state.ruleEmotionPools[r.id];
      const urgent = isUrgentAlertRule(r);
      const isTask = r.domain === 'task';
      const fallback = buildDynamicFallbackPool(r.domain || 'mixed', r.when?.triggerKind?.[0] || null, state.profile);
      effectiveRulePools[r.id] = {
        ruleId: r.id,
        title: r.title || r.id,
        domain: r.domain || 'mixed',
        outreach: r.then?.outreach || 'OUT_AMBIENT',
        isUrgent: urgent,
        isTask,
        locked: Boolean(stored?.locked),
        source: stored?.items?.length ? stored.source : 'profile_default',
        items: stored?.items?.length ? stored.items : fallback,
        updatedAt: stored?.updatedAt || null,
        lastEmittedEmotion: state.lastEmotionByRule[r.id] || null,
        windowFeedback: state.byRuleEmotionWindow[r.id] || {},
      };
    }

    return {
      enabled: state.enabled,
      dominantEmotion: state.liveState.dominantEmotion,
      moodValence: state.liveState.moodValence,
      moodArousal: state.liveState.moodArousal,
      intensity: state.liveState.intensity,
      liveState: { ...state.liveState },
      emotionTimeline: state.emotionTimeline.slice(-MAX_EMOTION_TIMELINE),
      profilePath: profileCompatPath,
      calibrationConfig: { ...state.calibrationConfig },
      profile: { ...state.profile, emotionSensitivities: { ...state.profile.emotionSensitivities } },
      ruleEmotionPools: state.ruleEmotionPools,
      effectiveRulePools,
      recentEmotions: [...state.recentEmotions],
      lastEmotionByRule: { ...state.lastEmotionByRule },
      byRuleEmotionWindow: state.byRuleEmotionWindow,
      guardStats: { ...state.guardStats },
      lastCalibrationReport: state.lastCalibrationReport,
      presetsMeta: BIAS_PRESETS,
      emotionsMeta: EMOTION_META,
      clustersMeta: EMOTION_CLUSTERS,
      updatedAt: state.updatedAt,
    };
  }

  return {
    isEnabled: () => state.enabled,
    setEnabled,
    setOnStateChanged,
    updateCalibrationConfig,
    calibrate,
    updateProfile,
    upsertRulePool,
    toggleRulePoolLock,
    resetRulePool,
    pruneDeletedRules,
    pickForEvent,
    observeConversationTurn,
    recordEmittedEmotion,
    recordEmotionFeedback,
    applyAuditEmotionPools,
    compileJudgingStaticBlock,
    compileJudgingEmotionCue,
    compileAuditEmotionBlock,
    getStatusSnapshot,
  };
}
