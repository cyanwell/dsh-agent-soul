// src/llm/token-estimate.mjs —— 按字符类别分段 token 估算 + 上游真实 usage 动态校准（Design §8.1.2）
//
// 为什么替换单一的「字符数 / 2.2」：
//   - 纯英文/代码文本实际约 3.5–4.0 字符/token，按 /2.2 会高估 ~60–80%，导致过早触发检查点压缩；
//   - 纯中文约 1.4–1.8 字符/token，CJK 标点与全角符号约 1 token/字；
//   - 按字符类别分段估算后再叠加基于上游真实 usage.inputTokens 的有界 EMA 校准因子，
//     兼顾「宁略偏高不低估」的安全网属性与中英代码混排精度。

export const SEGMENT_WEIGHTS = Object.freeze({
  cjk: 0.68,           // 中日韩统一表意文字（实际 BPE 约 0.55–0.70 tok/字）
  cjkPunct: 0.90,      // 中文全角标点（、。，！？：；（）等）
  asciiAlnum: 0.27,    // 英文单词与数字（约 3.7 字符/tok）
  asciiSymbol: 0.42,   // 代码运算符、JSON 括号引号与标点
  whitespace: 0.18,    // 空格、缩进、换行
  other: 0.85,         // 其余 Unicode / Emoji / 代理对
});

export const DEFAULT_CALIBRATOR_OPTS = Object.freeze({
  alpha: 0.35,         // EMA 平滑系数
  minFactor: 0.72,     // 防止低估的安全下限
  maxFactor: 1.45,     // 防止异常噪声拉飞上限
  minSampleTokens: 128,
});

/**
 * 统计字符串各类字符数量并返回分段原始估算 token 数（未乘校准因子）。
 */
export function estimateTokensBreakdown(text) {
  const s = String(text == null ? '' : text);
  if (!s) {
    return { tokens: 0, cjk: 0, cjkPunct: 0, asciiAlnum: 0, asciiSymbol: 0, whitespace: 0, other: 0 };
  }

  let cjk = 0;
  let cjkPunct = 0;
  let asciiAlnum = 0;
  let asciiSymbol = 0;
  let whitespace = 0;
  let other = 0;

  for (let i = 0; i < s.length; i++) {
    const code = s.charCodeAt(i);
    // 快速 ASCII 路径（占 JSON / 代码 / 英文绝大多数）
    if (code < 0x80) {
      if (code === 0x20 || code === 0x0a || code === 0x0d || code === 0x09) {
        whitespace++;
      } else if (
        (code >= 0x30 && code <= 0x39) ||
        (code >= 0x41 && code <= 0x5a) ||
        (code >= 0x61 && code <= 0x7a)
      ) {
        asciiAlnum++;
      } else {
        asciiSymbol++;
      }
      continue;
    }
    // 代理对（Emoji / 扩展汉字）按单字符计
    if (code >= 0xd800 && code <= 0xdbff && i + 1 < s.length) {
      const next = s.charCodeAt(i + 1);
      if (next >= 0xdc00 && next <= 0xdfff) {
        i++;
        other++;
        continue;
      }
    }
    if (
      (code >= 0x4e00 && code <= 0x9fff) ||
      (code >= 0x3400 && code <= 0x4dbf) ||
      (code >= 0xf900 && code <= 0xfaff)
    ) {
      cjk++;
    } else if (
      (code >= 0x3000 && code <= 0x303f) ||
      (code >= 0xff00 && code <= 0xffef)
    ) {
      cjkPunct++;
    } else {
      other++;
    }
  }

  return {
    tokens: tokensFromSegmentCounts({cjk,cjkPunct,asciiAlnum,asciiSymbol,whitespace,other}),
    cjk,
    cjkPunct,
    asciiAlnum,
    asciiSymbol,
    whitespace,
    other,
  };
}

// Round once, only after combining the six integer counts. This makes
// concatenation across newline-delimited fragments exactly additive.
export function tokensFromSegmentCounts({cjk,cjkPunct,asciiAlnum,asciiSymbol,whitespace,other}) {
  const raw = cjk*SEGMENT_WEIGHTS.cjk + cjkPunct*SEGMENT_WEIGHTS.cjkPunct +
    asciiAlnum*SEGMENT_WEIGHTS.asciiAlnum + asciiSymbol*SEGMENT_WEIGHTS.asciiSymbol +
    whitespace*SEGMENT_WEIGHTS.whitespace + other*SEGMENT_WEIGHTS.other;
  return raw>0 ? Math.max(1,Math.ceil(raw)) : 0;
}

/**
 * 分段估算字符串 token 数，可选乘以动态校准因子。
 */
export function estimateSegmentedTokens(text, opts = {}) {
  const s = String(text == null ? '' : text);
  if (!s) return 0;
  const base = estimateTokensBreakdown(s).tokens;
  const factor = Number.isFinite(Number(opts.calibrationFactor)) && Number(opts.calibrationFactor) > 0
    ? Number(opts.calibrationFactor)
    : 1;
  return factor === 1 ? base : Math.max(1, Math.ceil(base * factor));
}

/**
 * 按消息对象估算 token（兼容 string、多模态数组、tool_calls）。
 */
export function estimateMessageSegmentedTokens(msg, opts = {}) {
  if (!msg || typeof msg !== 'object') return 0;
  let total = 4; // 消息角色与信封固定开销
  if (typeof msg.content === 'string') {
    total += estimateSegmentedTokens(msg.content, opts);
  } else if (Array.isArray(msg.content)) {
    for (const part of msg.content) {
      if (!part) continue;
      if (typeof part === 'string') total += estimateSegmentedTokens(part, opts);
      else if (typeof part.text === 'string') total += estimateSegmentedTokens(part.text, opts);
      else if (part.type === 'image' || part.type === 'image_url') total += 1024;
      else {
        try { total += estimateSegmentedTokens(JSON.stringify(part), opts); } catch { /* ignore */ }
      }
    }
  }
  if (Array.isArray(msg.tool_calls)) {
    for (const tc of msg.tool_calls) {
      total += 8;
      if (tc && tc.function) {
        total += estimateSegmentedTokens(tc.function.name || '', opts);
        total += estimateSegmentedTokens(tc.function.arguments || '', opts);
      }
    }
  }
  return total;
}

/**
 * 按上下文消息数组估算总 token（可选使用真实上一步 usage 校准器）。
 */
export function estimateContextSegmentedTokens(messages, opts = {}) {
  const list = Array.isArray(messages) ? messages : [];
  let sum = 0;
  for (const m of list) sum += estimateMessageSegmentedTokens(m, opts);
  return sum;
}

/**
 * 基于上游真实 usage.inputTokens 的有界 EMA 动态校准器。
 * - 按 modelKey 隔离（不同模型 tokenizer 系数略有差异）；
 * - 也记录最近一次真实 inputTokens 与估算基线，供下一步精确叠加增量。
 */
export function createTokenUsageCalibrator(opts = {}) {
  const alpha = Number.isFinite(Number(opts.alpha)) ? Number(opts.alpha) : DEFAULT_CALIBRATOR_OPTS.alpha;
  const minFactor = Number.isFinite(Number(opts.minFactor)) ? Number(opts.minFactor) : DEFAULT_CALIBRATOR_OPTS.minFactor;
  const maxFactor = Number.isFinite(Number(opts.maxFactor)) ? Number(opts.maxFactor) : DEFAULT_CALIBRATOR_OPTS.maxFactor;
  const minSampleTokens = Number.isFinite(Number(opts.minSampleTokens))
    ? Number(opts.minSampleTokens)
    : DEFAULT_CALIBRATOR_OPTS.minSampleTokens;

  const byModel = new Map();
  const lastActualBySession = new Map();

  function keyOf(modelId) {
    return String(modelId || 'default').trim().toLowerCase() || 'default';
  }

  return {
    getFactor(modelId) {
      const st = byModel.get(keyOf(modelId));
      return st ? st.factor : 1;
    },

    observe({ modelId = 'default', sessionId = '', estimatedTokens = 0, actualInputTokens = 0 } = {}) {
      const est = Number(estimatedTokens);
      const act = Number(actualInputTokens);
      if (!Number.isFinite(est) || !Number.isFinite(act) || est < minSampleTokens || act < minSampleTokens) {
        return null;
      }
      const ratio = Math.min(maxFactor, Math.max(minFactor, act / est));
      const k = keyOf(modelId);
      const prev = byModel.get(k);
      const nextFactor = prev
        ? prev.factor * (1 - alpha) + ratio * alpha
        : ratio;
      const clamped = Math.min(maxFactor, Math.max(minFactor, nextFactor));
      const entry = {
        factor: Math.round(clamped * 10000) / 10000,
        samples: (prev ? prev.samples : 0) + 1,
        lastEstimated: est,
        lastActual: act,
        updatedAt: Date.now(),
      };
      byModel.set(k, entry);
      if (sessionId) {
        lastActualBySession.set(String(sessionId), {
          estimated: est,
          actual: act,
          modelKey: k,
          at: entry.updatedAt,
        });
      }
      return entry;
    },

    /**
     * 结合最近一次上游真实 inputTokens 修正当前估算（Design §8.1.2）。
     * 若本会话刚收到过同一模型的真实回传且当前估算相对上次仅增量增长，用真实值 + 校准后增量。
     */
    refineEstimate({ modelId = 'default', sessionId = '', rawEstimated = 0 } = {}) {
      const raw = Math.max(0, Math.round(Number(rawEstimated) || 0));
      const k = keyOf(modelId);
      const factor = this.getFactor(k);
      if (sessionId) {
        const last = lastActualBySession.get(String(sessionId));
        if (last && last.modelKey === k && raw >= last.estimated && (Date.now() - last.at) < 10 * 60_000) {
          const delta = raw - last.estimated;
          return Math.max(1, Math.round(last.actual + delta * factor));
        }
      }
      return Math.max(0, Math.ceil(raw * factor));
    },

    snapshot() {
      const models = {};
      for (const [k, v] of byModel.entries()) models[k] = { ...v };
      return { models };
    },
  };
}
