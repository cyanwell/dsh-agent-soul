// src/memory/huanqi/step-masker.mjs —— 换气 v3.0/v4.0 动态自适应折叠栈
// ============================================================================
// v4.0 四层动态自适应折叠栈：
//   Layer 1: 统一窗口占比迟滞水位机（GREEN <30% / YELLOW 30-60% / RED >=60%，回落迟滞 25% / 52%）
//   Layer 2: 回合形态先验（coding / research / general）
//   Layer 3: 运行期抖动闭环自愈（autoHotRefs 上限 4 + +4 keepRecentSteps，严格单调前缀）
//   Layer 4: 会话显式 pin 槽位注册表（上限 5 槽位 LRU + 跨 3 回合 TTL 自动过期）
//
// 兼容红线：保留 DEFAULT_STEP_MASK_CONFIG.keepRecentSteps = 3 以兼容 v3.0 fixed 模式单测与调用方。

import { FRAME } from '../../session/frame.mjs';
import {
  TOOL_FOLD_TIERS,
  extractToolDigest,
  renderToolPointer,
  resolveKnownToolDigest,
  resolveToolFoldTier,
} from '../../tools/digest-protocol.mjs';

export const DEFAULT_STEP_MASK_CONFIG = Object.freeze({
  enabled: true,
  keepRecentSteps: 3,
  minMaskChars: 1200,
  pressureChars: 96000,
  batchStride: 3,
});

// ── Layer 1: 窗口占比迟滞水位机 ──────────────────────────────────────────────

export const DEFAULT_ADAPTIVE_FOLDING_THRESHOLDS = Object.freeze({
  greenToYellow: 0.30,
  yellowToGreen: 0.25,
  yellowToRed: 0.60,
  redToYellow: 0.52,
});

export const ADAPTIVE_BAND_PARAMS = Object.freeze({
  GREEN: Object.freeze({
    band: 'GREEN',
    emoji: '🟢',
    label: '绿灯·充裕',
    keepRecentSteps: 10,
    batchStride: 10,
    minMaskCharsTier1: Infinity, // 绿灯区 Tier 1 工作集 100% 保留
    minMaskCharsTier2: 6000,     // 仅折 > 6KB 一次性大噪声
    keepPastTurnsTier1: 2,
  }),
  YELLOW: Object.freeze({
    band: 'YELLOW',
    emoji: '🟡',
    label: '黄灯·均衡',
    keepRecentSteps: 8,
    batchStride: 8,
    minMaskCharsTier1: 3200,
    minMaskCharsTier2: 2400,
    keepPastTurnsTier1: 1,
  }),
  RED: Object.freeze({
    band: 'RED',
    emoji: '🔴',
    label: '红灯·紧缩',
    keepRecentSteps: 4,
    batchStride: 4,
    minMaskCharsTier1: 2400,
    minMaskCharsTier2: 1800,
    keepPastTurnsTier1: 0,
  }),
});

/**
 * 计算带迟滞的三档水位状态（GREEN / YELLOW / RED），防止在阈值边界反复横跳击穿 KV Cache。
 */
export function resolveAdaptiveBand(usageRatio, prevBand = 'GREEN', thresholds = DEFAULT_ADAPTIVE_FOLDING_THRESHOLDS) {
  const r = Number.isFinite(Number(usageRatio)) ? Math.max(0, Number(usageRatio)) : 0;
  const g2y = Number.isFinite(Number(thresholds?.greenToYellow)) ? Number(thresholds.greenToYellow) : DEFAULT_ADAPTIVE_FOLDING_THRESHOLDS.greenToYellow;
  const y2g = Number.isFinite(Number(thresholds?.yellowToGreen)) ? Math.min(g2y, Number(thresholds.yellowToGreen)) : Math.min(g2y, DEFAULT_ADAPTIVE_FOLDING_THRESHOLDS.yellowToGreen);
  const y2r = Number.isFinite(Number(thresholds?.yellowToRed)) ? Math.max(g2y, Number(thresholds.yellowToRed)) : Math.max(g2y, DEFAULT_ADAPTIVE_FOLDING_THRESHOLDS.yellowToRed);
  const r2y = Number.isFinite(Number(thresholds?.redToYellow)) ? Math.min(y2r, Number(thresholds.redToYellow)) : Math.min(y2r, DEFAULT_ADAPTIVE_FOLDING_THRESHOLDS.redToYellow);

  const prev = (prevBand === 'RED' || prevBand === 'YELLOW' || prevBand === 'GREEN') ? prevBand : 'GREEN';
  if (prev === 'GREEN') {
    if (r >= y2r) return 'RED';
    if (r >= g2y) return 'YELLOW';
    return 'GREEN';
  }
  if (prev === 'YELLOW') {
    if (r >= y2r) return 'RED';
    if (r <= y2g) return 'GREEN';
    return 'YELLOW';
  }
  // prev === 'RED'
  if (r <= y2g) return 'GREEN';
  if (r <= r2y) return 'YELLOW';
  return 'RED';
}

// ── Layer 2: 回合形态先验 heuristic（coding / research / general）──────────────

const CODING_ARCHETYPE_TOOLS = new Set([
  'read_file', 'read_file_range', 'edit_file', 'patch_file', 'apply_patch', 'multi_edit', 'write_file', 'grep_files', 'grep',
]);

const RESEARCH_ARCHETYPE_TOOLS = new Set([
  'soul_query', 'soul_recall', 'grep_files', 'grep', 'web_search', 'web_fetch',
]);

/**
 * 基于当前回合已调用的工具分布自动判定回合形态（zero-cost 启发式）。
 */
export function detectTurnArchetype(frames, currentTurnId) {
  if (!Array.isArray(frames) || !frames.length) return 'general';
  const tid = currentTurnId ? String(currentTurnId) : '';
  let total = 0;
  let codingCount = 0;
  let researchCount = 0;

  for (let i = 0; i < frames.length; i += 1) {
    const f = frames[i];
    if (!f || f.type !== FRAME.TOOL_CALL) continue;
    if (tid && f.turnId && String(f.turnId) !== tid) continue;
    const name = String(f.name || '').trim();
    if (!name) continue;
    total += 1;
    if (CODING_ARCHETYPE_TOOLS.has(name)) codingCount += 1;
    if (RESEARCH_ARCHETYPE_TOOLS.has(name) || name.startsWith('soul_echo_')) researchCount += 1;
  }

  if (total === 0) return 'general';
  const codingRatio = codingCount / total;
  const researchRatio = researchCount / total;
  if (codingRatio >= 0.40 && codingCount >= researchCount) return 'coding';
  if (researchRatio >= 0.40) return 'research';
  return 'general';
}

/**
 * 汇总 Layer 1 水位档位 + Layer 2 回合形态 + Layer 3 抖动自愈的最终有效参数。
 */
export function resolveAdaptiveBandParams(band, archetype = 'general', feedbackState = null, overrides = {}) {
  const base = ADAPTIVE_BAND_PARAMS[band] || ADAPTIVE_BAND_PARAMS.GREEN;
  let keepRecentSteps = base.keepRecentSteps;
  let batchStride = base.batchStride;
  let minMaskCharsTier1 = base.minMaskCharsTier1;
  let minMaskCharsTier2 = base.minMaskCharsTier2;
  const keepPastTurnsTier1 = base.keepPastTurnsTier1;
  const enableSameFileSupersede = (archetype === 'coding' && band !== 'GREEN') || band === 'RED';

  // Layer 2 偏置
  if (archetype === 'coding' || archetype === 'research') {
    keepRecentSteps += 2;
  }

  // Layer 3 抖动自愈：forward-only 抬升 +4，封顶 16 步（绝不回改历史已折帧）
  const thrashBoost = feedbackState && feedbackState.boostActive ? (Number(feedbackState.keepStepsBoost) || 4) : 0;
  if (thrashBoost > 0) {
    keepRecentSteps = Math.min(16, keepRecentSteps + thrashBoost);
  }

  // 允许配置显式覆盖（但保证 Tier 1 绿灯仍不折）
  if (Number.isFinite(Number(overrides?.batchStride)) && Number(overrides.batchStride) >= 1) {
    batchStride = Math.trunc(Number(overrides.batchStride));
  }
  if (Number.isFinite(Number(overrides?.minMaskChars)) && Number(overrides.minMaskChars) >= 256) {
    const ov = Math.trunc(Number(overrides.minMaskChars));
    if (band !== 'GREEN') {
      minMaskCharsTier2 = Math.min(minMaskCharsTier2, ov);
    }
  }

  return {
    band: base.band,
    emoji: base.emoji,
    label: base.label,
    archetype,
    keepRecentSteps,
    batchStride,
    minMaskCharsTier1,
    minMaskCharsTier2,
    keepPastTurnsTier1,
    enableSameFileSupersede,
    thrashBoostActive: thrashBoost > 0,
    keepStepsBoost: thrashBoost,
  };
}

// ── Layer 3: 运行期抖动闭环自愈（Thrashing Detector）────────────────────────

export const MAX_AUTO_HOT_REFS = 4;
export const THRASH_WINDOW_STEPS = 10;
export const THRASH_KEEP_STEPS_BOOST = 4;

export function normalizeFilePathKey(rawPath) {
  const s = String(rawPath || '').trim();
  if (!s) return '';
  return s.replace(/\\/g, '/').toLowerCase();
}

export function createFoldingFeedbackState() {
  return {
    autoHotRefs: new Map(),      // key (ptr or normalized filePath) -> { kind, ref, step, reason }
    recentReads: [],             // [{ key, filePath, ptr, step, toolName }]
    boostActive: false,
    keepStepsBoost: 0,
    thrashEvents: 0,
    maskedPtrsThisTurn: new Set(),
    committedMaskedKeys: new Set(), // 单调前缀：一旦发出遮蔽，绝不原地回滚改写历史前缀
  };
}

function insertAutoHotRef(state, key, meta) {
  if (!state || !key) return;
  if (!(state.autoHotRefs instanceof Map)) state.autoHotRefs = new Map();
  if (state.autoHotRefs.has(key)) state.autoHotRefs.delete(key);
  state.autoHotRefs.set(key, meta);
  while (state.autoHotRefs.size > MAX_AUTO_HOT_REFS) {
    const oldest = state.autoHotRefs.keys().next().value;
    if (oldest === undefined) break;
    state.autoHotRefs.delete(oldest);
  }
}

/**
 * 记录一次读取事件；若同一 filePath 或 ptr 在近 10 步内被读取 >= 2 次，自动触发热保护与 +4 保留步数抬升。
 */
export function recordToolReadForFeedback(state, { filePath = '', ptr = '', step = 0, toolName = '' } = {}) {
  if (!state || typeof state !== 'object') return { triggered: false };
  const normPath = normalizeFilePathKey(filePath);
  const cleanPtr = String(ptr || '').trim();
  const s = Number.isFinite(Number(step)) ? Number(step) : 0;
  if (!normPath && !cleanPtr) return { triggered: false };

  if (!Array.isArray(state.recentReads)) state.recentReads = [];
  // 清理超过 10 步窗口的旧记录
  state.recentReads = state.recentReads.filter((r) => (s - (Number(r.step) || 0)) <= THRASH_WINDOW_STEPS);

  const hit = state.recentReads.find((r) =>
    (normPath && r.normPath && r.normPath === normPath)
    || (cleanPtr && r.ptr && r.ptr === cleanPtr)
  );
  state.recentReads.push({ normPath, ptr: cleanPtr, step: s, toolName: String(toolName || '') });

  if (hit) {
    const refKey = cleanPtr || normPath;
    insertAutoHotRef(state, refKey, {
      kind: cleanPtr ? 'ptr' : 'filePath',
      ref: cleanPtr || filePath,
      step: s,
      reason: 'repeat_read_within_10_steps',
    });
    if (normPath && cleanPtr) {
      insertAutoHotRef(state, normPath, {
        kind: 'filePath',
        ref: filePath,
        step: s,
        reason: 'repeat_read_within_10_steps',
      });
    }
    state.boostActive = true;
    state.keepStepsBoost = THRASH_KEEP_STEPS_BOOST;
    state.thrashEvents = (Number(state.thrashEvents) || 0) + 1;
    return { triggered: true, reason: 'repeat_read_within_10_steps', ref: refKey };
  }
  return { triggered: false };
}

/**
 * 当模型调用 tool_log_read(slice|grep) 回读了一个本回合刚被遮蔽的 ptr 时，触发抖动自愈。
 */
export function recordRereadOfMaskedPtr(state, ptr, filePath = '', step = 0) {
  if (!state || typeof state !== 'object') return { triggered: false };
  const cleanPtr = String(ptr || '').trim();
  const normPath = normalizeFilePathKey(filePath);
  const wasMasked = (cleanPtr && state.maskedPtrsThisTurn && state.maskedPtrsThisTurn.has(cleanPtr))
    || (cleanPtr && state.committedMaskedKeys && state.committedMaskedKeys.has(cleanPtr));
  if (!wasMasked) return { triggered: false };

  if (cleanPtr) {
    insertAutoHotRef(state, cleanPtr, {
      kind: 'ptr',
      ref: cleanPtr,
      step: Number(step) || 0,
      reason: 'reread_masked_ptr',
    });
  }
  if (normPath) {
    insertAutoHotRef(state, normPath, {
      kind: 'filePath',
      ref: filePath,
      step: Number(step) || 0,
      reason: 'reread_masked_ptr',
    });
  }
  state.boostActive = true;
  state.keepStepsBoost = THRASH_KEEP_STEPS_BOOST;
  state.thrashEvents = (Number(state.thrashEvents) || 0) + 1;
  return { triggered: true, reason: 'reread_masked_ptr', ref: cleanPtr || normPath };
}

export function isRefAutoHot(state, { ptr = '', filePath = '' } = {}) {
  if (!state || !(state.autoHotRefs instanceof Map) || state.autoHotRefs.size === 0) return false;
  const cleanPtr = String(ptr || '').trim();
  if (cleanPtr && state.autoHotRefs.has(cleanPtr)) return true;
  const normPath = normalizeFilePathKey(filePath);
  if (normPath && state.autoHotRefs.has(normPath)) return true;
  return false;
}

// ── Layer 4: 会话级显式 pin 槽位注册表（5 槽位 LRU + 3 回合 TTL）──────────────

export const MAX_PIN_SLOTS = 5;
export const DEFAULT_PIN_TTL_TURNS = 3;
export const MAX_PIN_BYTES = 24 * 1024;

export function createSessionPinRegistry({
  maxSlots = MAX_PIN_SLOTS,
  defaultTtlTurns = DEFAULT_PIN_TTL_TURNS,
  maxBytes = MAX_PIN_BYTES,
} = {}) {
  const slots = new Map(); // canonical key -> pin entry
  const cap = Math.max(1, Math.min(20, Math.floor(Number(maxSlots) || MAX_PIN_SLOTS)));
  const defTtl = Math.max(1, Math.min(3, Math.floor(Number(defaultTtlTurns) || DEFAULT_PIN_TTL_TURNS)));
  const byteCap = Math.max(1024, Math.floor(Number(maxBytes) || MAX_PIN_BYTES));

  const canonicalKey = ({ ptr = '', filePath = '' } = {}) => {
    const p = String(ptr || '').trim();
    if (p) return `ptr:${p}`;
    const fp = normalizeFilePathKey(filePath);
    if (fp) return `file:${fp}`;
    return '';
  };

  return {
    maxSlots: cap,
    maxBytes: byteCap,
    pin({ ptr = '', filePath = '', reason = '', ttlTurns = defTtl, alreadyMasked = false, appendOnlyRef = null } = {}) {
      const key = canonicalKey({ ptr, filePath });
      if (!key) return { ok: false, error: 'pin 需要 ptr 或 filePath' };
      const ttl = Math.max(1, Math.min(3, Math.floor(Number(ttlTurns) || defTtl)));
      const now = new Date().toISOString();
      const entry = {
        key,
        ptr: String(ptr || '').trim() || null,
        filePath: String(filePath || '').trim() || null,
        reason: String(reason || '').slice(0, 160),
        remainingTurns: ttl,
        ttlTurns: ttl,
        alreadyMasked: Boolean(alreadyMasked),
        appendOnlyRef: appendOnlyRef ? String(appendOnlyRef) : null,
        pinnedAt: now,
        lastUsedAt: now,
      };
      if (slots.has(key)) slots.delete(key);
      slots.set(key, entry);
      let evicted = null;
      while (slots.size > cap) {
        const oldestKey = slots.keys().next().value;
        evicted = slots.get(oldestKey) || null;
        slots.delete(oldestKey);
      }
      return {
        ok: true,
        pinned: { ...entry },
        evicted: evicted ? { ...evicted } : null,
        activePins: this.list(),
      };
    },
    unpin({ ptr = '', filePath = '', all = false } = {}) {
      if (all === true) {
        const removed = slots.size;
        slots.clear();
        return { ok: true, removed, activePins: [] };
      }
      const key = canonicalKey({ ptr, filePath });
      if (!key) return { ok: false, error: 'unpin 需要 ptr、filePath 或 all: true' };
      const existed = slots.delete(key);
      // 容错：若仅传了 filePath 而条目是以 ptr+filePath 存的，也尝试按 filePath 移除
      let extraRemoved = 0;
      if (!existed && filePath) {
        const normFp = normalizeFilePathKey(filePath);
        for (const [k, v] of slots.entries()) {
          if (v.filePath && normalizeFilePathKey(v.filePath) === normFp) {
            slots.delete(k);
            extraRemoved += 1;
          }
        }
      }
      return { ok: true, removed: (existed ? 1 : 0) + extraRemoved, activePins: this.list() };
    },
    isPinned({ ptr = '', filePath = '' } = {}) {
      if (slots.size === 0) return false;
      const cleanPtr = String(ptr || '').trim();
      const normFp = normalizeFilePathKey(filePath);
      if (cleanPtr && slots.has(`ptr:${cleanPtr}`)) return true;
      if (normFp && slots.has(`file:${normFp}`)) return true;
      if (normFp) {
        for (const v of slots.values()) {
          if (v.filePath && normalizeFilePathKey(v.filePath) === normFp) return true;
        }
      }
      return false;
    },
    touch({ ptr = '', filePath = '' } = {}) {
      const key = canonicalKey({ ptr, filePath });
      if (!key || !slots.has(key)) return false;
      const entry = slots.get(key);
      entry.lastUsedAt = new Date().toISOString();
      slots.delete(key);
      slots.set(key, entry);
      return true;
    },
    advanceTurn() {
      const expired = [];
      for (const [k, v] of slots.entries()) {
        v.remainingTurns = (Number(v.remainingTurns) || 0) - 1;
        if (v.remainingTurns <= 0) {
          expired.push({ ...v });
          slots.delete(k);
        }
      }
      return expired;
    },
    list() {
      return [...slots.values()].map((v) => ({ ...v }));
    },
    size() {
      return slots.size;
    },
    clear() {
      slots.clear();
    },
  };
}

// ── 分批步级遮蔽边界与工具波次计算 ──────────────────────────────────────────

/**
 * 计算分批遮蔽波次截止线（开区间 [0, cutoff) 内的旧波次允许遮蔽）：
 *   - batchStride === 1：退化为逐格滑窗（cutoff = max(0, totalWaves - keepRecentSteps)）；
 *   - batchStride > 1：以 batchStride 为步长阶梯跃迁，避免每步滑 1 格击穿 KV Cache。
 */
export function computeStepMaskBatchCutoff(totalWaves, {
  keepRecentSteps = DEFAULT_STEP_MASK_CONFIG.keepRecentSteps,
  batchStride = DEFAULT_STEP_MASK_CONFIG.batchStride,
} = {}) {
  const total = Math.max(0, Math.trunc(Number(totalWaves) || 0));
  const keep = Math.max(1, Math.trunc(Number(keepRecentSteps) || DEFAULT_STEP_MASK_CONFIG.keepRecentSteps));
  const stride = Math.max(1, Math.trunc(Number(batchStride) || DEFAULT_STEP_MASK_CONFIG.batchStride));
  const eligible = Math.max(0, total - keep);
  if (eligible <= 0) return 0;
  if (stride <= 1) return eligible;
  const anchor = stride - 1;
  if (eligible < anchor) return 0;
  return anchor + Math.floor((eligible - anchor) / stride) * stride;
}

const WRITE_OR_MUTATE_TOOL_RE = /(?:write|edit|patch|delete|remove|create|mkdir|rename|move|commit|push|apply|save|set_|update_|put_|post_)/i;

/**
 * 判定该工具是否属于变更/写入确认型（此类输出通常短且承载状态契约，单回合内不提前遮蔽）。
 */
export function isProtectedMutationTool(toolName) {
  const n = String(toolName || '').trim();
  if (!n) return false;
  return WRITE_OR_MUTATE_TOOL_RE.test(n);
}

/**
 * 为当前回合内的 TOOL_RESULT 帧按时间顺序划定「步波次索引（stepWaveIndex）」。
 * 同一批连续的 TOOL_RESULT（无中间 ASSISTANT/TOOL_CALL 隔断）归为同一步。
 */
export function mapCurrentTurnToolWaves(frames, currentTurnId) {
  const waveByIdx = new Map();
  if (!Array.isArray(frames) || !currentTurnId) {
    return { waveByIdx, totalWaves: 0 };
  }
  const tid = String(currentTurnId);
  let wave = -1;
  let inResultRun = false;

  for (let i = 0; i < frames.length; i += 1) {
    const f = frames[i];
    if (!f) continue;
    const isThisTurn = f.turnId && String(f.turnId) === tid;
    if (isThisTurn && f.type === FRAME.TOOL_RESULT) {
      if (!inResultRun) {
        wave += 1;
        inResultRun = true;
      }
      waveByIdx.set(i, { waveIdx: wave, wavesFromLatest: 0 });
    } else if (isThisTurn && (f.type === FRAME.TOOL_CALL || f.type === FRAME.ASSISTANT || f.type === FRAME.USER)) {
      inResultRun = false;
    }
  }

  const totalWaves = wave + 1;
  if (totalWaves > 0) {
    const latestWave = totalWaves - 1;
    for (const info of waveByIdx.values()) {
      info.wavesFromLatest = latestWave - info.waveIdx;
    }
  }
  return { waveByIdx, totalWaves };
}

/**
 * 判定当前回合内的某条 TOOL_RESULT 是否应当触发「步级无损观察遮蔽」，若触发则生成紧凑指针文本。
 * 支持单调前缀：alreadyCommittedMasked === true 时无条件维持遮蔽态，绝不回改历史前缀。
 */
export function tryStepMaskToolResult({
  frame,
  rawText,
  wavesFromLatest,
  waveIdx = null,
  totalWaves = null,
  sessionId,
  pairedArgs = {},
  isFailed = false,
  isLifecycleActive = false,
  tier = null,
  isPinned = false,
  isAutoHot = false,
  alreadyCommittedMasked = false,
  config = DEFAULT_STEP_MASK_CONFIG,
}) {
  const cfg = Object.assign({}, DEFAULT_STEP_MASK_CONFIG, config || {});
  if (cfg.enabled === false && !alreadyCommittedMasked) return { masked: false };
  if (!frame || frame.type !== FRAME.TOOL_RESULT) return { masked: false };

  const text = String(rawText || '');
  const ptr = frame.toolPtr || `v4log:${sessionId || 'unknown'}#seq=${frame.seq ?? '?'}`;

  // 单调前缀守卫：已经在先前步骤发出为遮蔽态的历史帧，保持遮蔽绝不回滚
  if (alreadyCommittedMasked) {
    let pointerText = '';
    let summary = '';
    if (typeof frame.pointerText === 'string' && frame.pointerText.trim() && frame.pointerText.length < text.length * 0.65) {
      pointerText = frame.pointerText.trim();
      summary = String(frame.digestSummary || '').trim();
    } else {
      const spec = resolveKnownToolDigest(frame.name) || { kind: 'generic', foldPolicy: 'auto' };
      const digest = extractToolDigest({ name: frame.name || 'tool', digest: spec }, pairedArgs, text, text, { ok: !isFailed });
      summary = String(digest.summary || '').trim();
      pointerText = renderToolPointer({
        ptr,
        toolName: frame.name || 'tool',
        ok: !isFailed,
        origBytes: Buffer.byteLength(text, 'utf8'),
        origLines: text ? text.split('\n').length : 0,
        targetLine: digest.targetLine,
        summary,
        highlights: digest.highlights,
      });
    }
    if (pointerText && pointerText.length < text.length) {
      const savedChars = Math.max(0, text.length - pointerText.length);
      return {
        masked: true,
        monotonicLocked: true,
        ptr,
        pointerText,
        summary,
        origChars: text.length,
        foldedChars: pointerText.length,
        savedChars,
        savedTokens: Math.ceil(savedChars / 2.2),
        wavesFromLatest,
      };
    }
  }

  const effectiveTier = tier !== null && tier !== undefined
    ? Number(tier)
    : resolveToolFoldTier(frame.name, { ok: !isFailed, isPinned, isAutoHot, foldPolicy: frame.foldPolicy });

  const keepSteps = Math.max(1, Math.trunc(Number(cfg.keepRecentSteps) || DEFAULT_STEP_MASK_CONFIG.keepRecentSteps));
  const rawMinChars = cfg.minMaskChars;
  if (rawMinChars === Infinity) return { masked: false, reason: 'tier_protected_in_band' };
  const minChars = Math.max(256, Math.trunc(Number(rawMinChars) || DEFAULT_STEP_MASK_CONFIG.minMaskChars));
  const batchStride = Math.max(1, Math.trunc(Number(cfg.batchStride) || DEFAULT_STEP_MASK_CONFIG.batchStride));

  // 白名单硬保护
  if (effectiveTier === TOOL_FOLD_TIERS.TIER_0) return { masked: false, reason: 'tier_0_protected' };
  if (isPinned) return { masked: false, reason: 'pinned_protected' };
  if (isAutoHot) return { masked: false, reason: 'auto_hot_protected' };
  if (wavesFromLatest < keepSteps) return { masked: false, reason: 'within_recent_steps' };
  if (
    batchStride > 1
    && Number.isInteger(waveIdx)
    && Number.isInteger(totalWaves)
    && totalWaves > 0
  ) {
    const cutoff = computeStepMaskBatchCutoff(totalWaves, { keepRecentSteps: keepSteps, batchStride });
    if (waveIdx >= cutoff) {
      return { masked: false, reason: 'within_batch_stride_window', batchCutoff: cutoff };
    }
  }
  if (isFailed) return { masked: false, reason: 'failed_tool_protected' };
  if (isLifecycleActive) return { masked: false, reason: 'lifecycle_active_protected' };
  if (frame.foldPolicy === 'never') return { masked: false, reason: 'fold_policy_never' };
  if (isProtectedMutationTool(frame.name)) return { masked: false, reason: 'mutation_tool_protected' };

  if (text.length < minChars) return { masked: false, reason: 'below_min_chars' };
  if (
    text.startsWith('[TOOL_REF ')
    || text.startsWith('[TOOL_SUPERSEDED ')
    || text.startsWith('[STEP_MASK ')
  ) {
    return { masked: false, reason: 'already_masked' };
  }

  let pointerText = '';
  let summary = '';

  if (typeof frame.pointerText === 'string' && frame.pointerText.trim() && frame.pointerText.length < text.length * 0.65) {
    pointerText = frame.pointerText.trim();
    summary = String(frame.digestSummary || '').trim();
  } else {
    const spec = resolveKnownToolDigest(frame.name) || { kind: 'generic', foldPolicy: 'auto' };
    const digest = extractToolDigest(
      { name: frame.name || 'tool', digest: spec },
      pairedArgs,
      text,
      text,
      { ok: true },
    );
    summary = String(digest.summary || '').trim();
    pointerText = renderToolPointer({
      ptr,
      toolName: frame.name || 'tool',
      ok: true,
      origBytes: Buffer.byteLength(text, 'utf8'),
      origLines: text ? text.split('\n').length : 0,
      targetLine: digest.targetLine,
      summary,
      highlights: digest.highlights,
    });
  }

  // 必须净省至少 35% 字符才执行遮蔽，避免无效折腾
  if (!pointerText || pointerText.length >= text.length * 0.65) {
    return { masked: false, reason: 'insufficient_savings' };
  }

  const savedChars = Math.max(0, text.length - pointerText.length);
  return {
    masked: true,
    ptr,
    pointerText,
    summary,
    origChars: text.length,
    foldedChars: pointerText.length,
    savedChars,
    savedTokens: Math.ceil(savedChars / 2.2),
    wavesFromLatest,
    tier: effectiveTier,
  };
}

export default {
  DEFAULT_STEP_MASK_CONFIG,
  DEFAULT_ADAPTIVE_FOLDING_THRESHOLDS,
  ADAPTIVE_BAND_PARAMS,
  MAX_AUTO_HOT_REFS,
  MAX_PIN_SLOTS,
  DEFAULT_PIN_TTL_TURNS,
  MAX_PIN_BYTES,
  resolveAdaptiveBand,
  detectTurnArchetype,
  resolveAdaptiveBandParams,
  normalizeFilePathKey,
  createFoldingFeedbackState,
  recordToolReadForFeedback,
  recordRereadOfMaskedPtr,
  isRefAutoHot,
  createSessionPinRegistry,
  computeStepMaskBatchCutoff,
  isProtectedMutationTool,
  mapCurrentTurnToolWaves,
  tryStepMaskToolResult,
};
