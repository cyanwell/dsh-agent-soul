//! 分段 token 估算与上游 usage 的 EMA 校准（移植电脑端 2.5.0 `src/llm/token-estimate.mjs`、
//! `src/agent/context-budget.mjs` 的 `frameTokens`）。
//!
//! 和 `agent::context::estimate_tokens`（「字符数 / 2.2」口径）不是一回事：这里的分段估算只用在
//! 检查点的 frameTokens、summaryTokens 和分级预算上（规格 §13.5）。

use std::collections::HashMap;

use super::text::{js_string, js_truthy};
use crate::session::Frame;

pub const W_CJK: f64 = 0.68;
pub const W_CJK_PUNCT: f64 = 0.90;
pub const W_ASCII_ALNUM: f64 = 0.27;
pub const W_ASCII_SYMBOL: f64 = 0.42;
pub const W_WHITESPACE: f64 = 0.18;
pub const W_OTHER: f64 = 0.85;

/// 各类字符的个数与估算值（`estimateTokensBreakdown`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Breakdown {
    pub tokens: u64,
    pub cjk: u64,
    pub cjk_punct: u64,
    pub ascii_alnum: u64,
    pub ascii_symbol: u64,
    pub whitespace: u64,
    pub other: u64,
}

/// 按字符分类。按 `char` 遍历：BMP 之外的字符（扩展区汉字、emoji）记 other，等价于 JS 把合法代理对记一个 other。
pub fn estimate_breakdown(s: &str) -> Breakdown {
    let mut b = Breakdown::default();
    if s.is_empty() {
        return b;
    }
    for c in s.chars() {
        let code = c as u32;
        if code < 0x80 {
            match code {
                0x20 | 0x0A | 0x0D | 0x09 => b.whitespace += 1,
                0x30..=0x39 | 0x41..=0x5A | 0x61..=0x7A => b.ascii_alnum += 1,
                _ => b.ascii_symbol += 1,
            }
        } else if code > 0xFFFF {
            b.other += 1;
        } else if (0x4E00..=0x9FFF).contains(&code) || (0x3400..=0x4DBF).contains(&code) || (0xF900..=0xFAFF).contains(&code) {
            b.cjk += 1;
        } else if (0x3000..=0x303F).contains(&code) || (0xFF00..=0xFFEF).contains(&code) {
            b.cjk_punct += 1;
        } else {
            b.other += 1;
        }
    }
    // 求和顺序与 JS 相同，浮点结果逐位一致
    let raw = b.cjk as f64 * W_CJK
        + b.cjk_punct as f64 * W_CJK_PUNCT
        + b.ascii_alnum as f64 * W_ASCII_ALNUM
        + b.ascii_symbol as f64 * W_ASCII_SYMBOL
        + b.whitespace as f64 * W_WHITESPACE
        + b.other as f64 * W_OTHER;
    b.tokens = (raw.ceil() as u64).max(1);
    b
}

/// `estimateSegmentedTokens(text)`：空串为 0。
pub fn estimate_segmented_tokens(s: &str) -> u64 {
    if s.is_empty() { 0 } else { estimate_breakdown(s).tokens }
}

/// 乘校准因子（正有限数才乘）。
pub fn estimate_segmented_tokens_with(s: &str, factor: f64) -> u64 {
    let base = estimate_segmented_tokens(s);
    if base == 0 || !factor.is_finite() || factor <= 0.0 || factor == 1.0 {
        return base;
    }
    ((base as f64 * factor).ceil() as u64).max(1)
}

/// `frameTokens(f)`：`text`、`args`（按 JSON）、`content`、`message` 四项，字段为真值才计。summary 帧只计 text。
pub fn frame_tokens(f: &Frame) -> u64 {
    let get = |k: &str| f.fields.get(k);
    let mut total = 0;
    for key in ["text", "args", "content", "message"] {
        let v = get(key);
        if !js_truthy(v) {
            continue;
        }
        let v = v.expect("真值一定存在");
        let s = if key == "args" { serde_json::to_string(v).unwrap_or_default() } else { js_string(v) };
        total += estimate_segmented_tokens(&s);
    }
    total
}

// —— EMA 校准器（§13.4）——

pub const CALIB_ALPHA: f64 = 0.35;
pub const CALIB_MIN_FACTOR: f64 = 0.72;
pub const CALIB_MAX_FACTOR: f64 = 1.45;
pub const CALIB_MIN_SAMPLE_TOKENS: u64 = 128;
/// 会话最近一次真实回传在多久之内可以直接叠加增量（10 分钟）。
pub const CALIB_SESSION_TTL_MS: u64 = 10 * 60_000;

/// 某个模型的校准状态。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CalibEntry {
    pub factor: f64,
    pub samples: u64,
    pub last_estimated: u64,
    pub last_actual: u64,
    pub updated_at: u64,
}

#[derive(Debug, Clone, PartialEq)]
struct SessionLast {
    estimated: u64,
    actual: u64,
    model_key: String,
    at: u64,
}

/// 按模型隔离的有界 EMA 校准器（`createTokenUsageCalibrator`）。只在内存里，进程重启清零（同电脑端）。
#[derive(Debug, Default, Clone)]
pub struct TokenCalibrator {
    by_model: HashMap<String, CalibEntry>,
    last_by_session: HashMap<String, SessionLast>,
}

fn key_of(model: &str) -> String {
    let k = model.trim().to_lowercase();
    if k.is_empty() { "default".into() } else { k }
}

fn clamp_factor(x: f64) -> f64 {
    x.clamp(CALIB_MIN_FACTOR, CALIB_MAX_FACTOR)
}

impl TokenCalibrator {
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前校准因子；没有样本时为 1。
    pub fn factor(&self, model_id: &str) -> f64 {
        self.by_model.get(&key_of(model_id)).map(|e| e.factor).unwrap_or(1.0)
    }

    /// 这个模型已经记过几次真实回传（0 = 还没校准过）。
    pub fn samples(&self, model_id: &str) -> u64 {
        self.by_model.get(&key_of(model_id)).map(|e| e.samples).unwrap_or(0)
    }

    /// 记一次上游真实回传（`estimated` 是发请求前的估算，`actual` 是 usage 里的输入 token）。
    /// 任一不足 128 时不记，返回 `None`。
    pub fn observe(&mut self, model_id: &str, session_id: &str, estimated: u64, actual: u64, now_ms: u64) -> Option<CalibEntry> {
        if estimated < CALIB_MIN_SAMPLE_TOKENS || actual < CALIB_MIN_SAMPLE_TOKENS {
            return None;
        }
        let ratio = clamp_factor(actual as f64 / estimated as f64);
        let k = key_of(model_id);
        let prev = self.by_model.get(&k).copied();
        let next = match prev {
            Some(p) => p.factor * (1.0 - CALIB_ALPHA) + ratio * CALIB_ALPHA,
            None => ratio,
        };
        let entry = CalibEntry {
            factor: super::text::js_round(clamp_factor(next) * 10000.0) / 10000.0,
            samples: prev.map(|p| p.samples).unwrap_or(0) + 1,
            last_estimated: estimated,
            last_actual: actual,
            updated_at: now_ms,
        };
        self.by_model.insert(k.clone(), entry);
        if !session_id.is_empty() {
            self.last_by_session.insert(session_id.to_string(), SessionLast { estimated, actual, model_key: k, at: now_ms });
        }
        Some(entry)
    }

    /// 修正当前估算：本会话 10 分钟内收到过同一模型的真实回传、且估算只增不减时，用「真实值 + 校准后的增量」；
    /// 否则用「估算 × 因子」向上取整。
    pub fn refine_estimate(&self, model_id: &str, session_id: &str, raw_estimated: u64, now_ms: u64) -> u64 {
        let k = key_of(model_id);
        let factor = self.factor(&k);
        if !session_id.is_empty()
            && let Some(last) = self.last_by_session.get(session_id)
            && last.model_key == k
            && raw_estimated >= last.estimated
            && now_ms.saturating_sub(last.at) < CALIB_SESSION_TTL_MS
        {
            let delta = (raw_estimated - last.estimated) as f64;
            return (super::text::js_round(last.actual as f64 + delta * factor) as u64).max(1);
        }
        (raw_estimated as f64 * factor).ceil() as u64
    }
}
