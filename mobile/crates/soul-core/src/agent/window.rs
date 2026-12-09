//! 按模型窗口算预算与水位（移植电脑端 2.5.0 `src/llm/context-window.mjs` 的 `computeEffectiveContextBudget`，
//! 以及 `src/web/server.mjs` 里 `GET /api/context/vitals` 的口径）。
//!
//! - 有效预算：`窗口 × 0.80 − 输出预留（≤ 窗口 35%）− 安全余量（≤ 窗口 20%，默认 4096）`，
//!   不低于 `min(窗口 × 50%, 4096)`，再和上下文上限（电脑端 `context.maxTokens`，默认 40000）取小。
//! - 水位：从最后一个 summary 帧起累加每帧 `text` / `args` / `content` / `message` 的估算 token，
//!   除以窗口（不是除以预算），上限 1.5；按三档水位线定级。

use serde_json::Value;

use super::context::{canonical_json, estimate_tokens};
use crate::session::Frame;

pub const BUDGET_RATIO: f64 = 0.80;
pub const SAFETY_MARGIN: u64 = 4096;
/// 上下文上限的默认值（电脑端 `context.maxTokens`）。
pub const DEFAULT_CONTEXT_CAP: u64 = 40_000;
pub const MAX_USAGE_RATIO: f64 = 1.5;

/// 某个模型这一步可用的上下文预算。`cap` 为 0 表示不设上限（只按窗口算）。
pub fn effective_budget(window: u64, max_output: u64, cap: u64) -> u64 {
    let win = window.max(1);
    let out_reserve = if max_output > 0 { max_output.min(win * 35 / 100) } else { 4096 };
    let margin = SAFETY_MARGIN.min(win * 20 / 100);
    let raw = ((win as f64 * BUDGET_RATIO).floor() as u64).saturating_sub(out_reserve).saturating_sub(margin);
    let floor = (win / 2).min(4096);
    let window_budget = raw.max(floor);
    if cap > 0 { cap.min(window_budget) } else { window_budget }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Ok,
    Warn,
    Alert,
    Emergency,
}

/// 三档水位线（占窗口的比例）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Watermarks {
    pub warn: f64,
    pub alert: f64,
    pub emergency: f64,
}

impl Default for Watermarks {
    /// 电脑端 `config.mjs` 的默认值（不是桌面设置窗里写的 0.55 / 0.75 / 0.90）。
    fn default() -> Self {
        Self { warn: 0.45, alert: 0.60, emergency: 0.80 }
    }
}

impl Watermarks {
    pub fn level(&self, ratio: f64) -> Level {
        if ratio >= self.emergency {
            Level::Emergency
        } else if ratio >= self.alert {
            Level::Alert
        } else if ratio >= self.warn {
            Level::Warn
        } else {
            Level::Ok
        }
    }
}

/// 一帧占多少 token（电脑端 `frameTokens`）：`text`、`args`（按 JSON）、`content`、`message` 都算。
pub fn frame_tokens(f: &Frame) -> u64 {
    let mut total = 0;
    let s = |v: Option<&Value>| match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => canonical_json(other),
    };
    for key in ["text", "content", "message"] {
        let t = s(f.fields.get(key));
        if !t.is_empty() {
            total += estimate_tokens(&t);
        }
    }
    if let Some(args) = f.fields.get("args").filter(|a| !a.is_null()) {
        total += estimate_tokens(&canonical_json(args));
    }
    total
}

/// 水位的原始数据：估算 token、参与估算的帧数、最近一个压缩检查点的 seq。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowUsage {
    pub estimated_tokens: u64,
    pub frame_count: u32,
    pub last_checkpoint_seq: Option<u64>,
}

/// 从最后一个 summary 帧（含）起算；没有 summary 就从头算。会话头不算。
pub fn window_usage(frames: &[Frame]) -> WindowUsage {
    let start = frames.iter().rposition(|f| f.kind == "summary").unwrap_or(0);
    let last_checkpoint_seq = frames.iter().rev().find(|f| f.kind == "summary" && f.sub_kind() != Some("dejavu-continuity")).map(|f| f.seq);
    let tail: Vec<&Frame> = frames[start..].iter().filter(|f| f.kind != "session").collect();
    WindowUsage { estimated_tokens: tail.iter().map(|f| frame_tokens(f)).sum(), frame_count: tail.len() as u32, last_checkpoint_seq }
}

/// 占窗口的比例，上限 1.5。
pub fn usage_ratio(estimated: u64, window: u64) -> f64 {
    if window == 0 { 0.0 } else { (estimated as f64 / window as f64).min(MAX_USAGE_RATIO) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Map, json};

    fn frame(seq: u64, kind: &str, fields: Value) -> Frame {
        Frame { seq, t: 0, kind: kind.into(), fields: fields.as_object().cloned().unwrap_or_else(Map::new) }
    }

    /// 对照电脑端 `computeEffectiveContextBudget` 的算式。
    #[test]
    fn budget_matches_desktop_formula() {
        // 1M 窗口：窗口预算很大，被 40000 上限封住（电脑端默认配置下的实际情况）
        assert_eq!(effective_budget(1_048_576, 4096, DEFAULT_CONTEXT_CAP), 40_000);
        assert_eq!(effective_budget(1_048_576, 4096, 0), 838_860 - 4096 - 4096);
        // 64K：floor(65536 × 0.8) − 4096 − 4096 = 44236，仍被 40000 封住
        assert_eq!(effective_budget(65_536, 4096, DEFAULT_CONTEXT_CAP), 40_000);
        // 32K 本地模型：26214 − 4096 − 4096 = 18022
        assert_eq!(effective_budget(32_768, 4096, DEFAULT_CONTEXT_CAP), 18_022);
        // 8K：输出预留封顶 35%（2867），余量封顶 20%（1638）：6553 − 2867 − 1638 = 2048，再保底 min(4096, 4096)
        assert_eq!(effective_budget(8192, 8192, DEFAULT_CONTEXT_CAP), 4096);
        // 2K 极小窗口：保底 min(1024, 4096) = 1024
        assert_eq!(effective_budget(2048, 4096, DEFAULT_CONTEXT_CAP), 1024);
    }

    #[test]
    fn levels_and_ratio() {
        let w = Watermarks::default();
        assert_eq!([w.level(0.0), w.level(0.45), w.level(0.6), w.level(0.8), w.level(1.5)], [Level::Ok, Level::Warn, Level::Alert, Level::Emergency, Level::Emergency]);
        assert_eq!(usage_ratio(30, 100), 0.3);
        assert_eq!(usage_ratio(1000, 100), MAX_USAGE_RATIO, "上限 1.5");
        assert_eq!(usage_ratio(5, 0), 0.0);
    }

    #[test]
    fn usage_counts_from_last_summary() {
        let frames = vec![
            frame(0, "session", json!({"title": "会话头不算"})),
            frame(1, "user", json!({"text": "很早以前的话，压缩之后不算".repeat(20)})),
            frame(2, "summary", json!({"text": "检查点", "coveredToSeq": 1})),
            frame(3, "user", json!({"text": "你好"})),
            frame(4, "tool_call", json!({"callId": "c1", "name": "grep", "args": {"q": "x"}})),
            frame(5, "tool_result", json!({"callId": "c1", "content": "命中 2 处"})),
            frame(6, "error", json!({"message": "出错了"})),
            frame(7, "summary", json!({"kind": "dejavu-continuity", "text": "续接"})),
        ];
        let u = window_usage(&frames[..7]);
        assert_eq!((u.frame_count, u.last_checkpoint_seq), (5, Some(2)));
        let want: u64 = frames[2..7].iter().map(frame_tokens).sum();
        assert_eq!(u.estimated_tokens, want);
        assert_eq!(frame_tokens(&frames[4]), estimate_tokens("{\"q\":\"x\"}"), "args 按 JSON 算");
        // 续接帧也是 summary：从它开始算（同电脑端），但它不算压缩检查点
        let u2 = window_usage(&frames);
        assert_eq!((u2.frame_count, u2.last_checkpoint_seq), (1, Some(2)));
        // 没有 summary：从头算，去掉会话头
        assert_eq!(window_usage(&frames[..2]).frame_count, 1);
    }
}
