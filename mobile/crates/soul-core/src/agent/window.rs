//! 按模型窗口算预算与水位（移植电脑端 2.5.0 `src/llm/context-window.mjs` 的 `computeEffectiveContextBudget`，
//! 以及 `src/web/server.mjs` 里 `GET /api/context/vitals` 的口径）。
//!
//! - 有效预算（对齐电脑端 v2.6.1 `15e5f0c`）：`窗口 × 比例（默认 0.90，设置里的 budgetRatio）− 输出预留 − 安全余量（≤ 窗口 20%，默认 4096）`，
//!   不低于 `min(窗口 × 50%, 4096)`，再和上下文上限取小。
//!   - 输出预留：`min(窗口 × 15%, maxOutput, 窗口 ≥ 512000 时 32768 否则 16384)`；报不出 maxOutput 时 `min(窗口 × 15%, 4096)`。
//!     以前是 `min(窗口 × 35%, maxOutput)`，大输出上限的模型会被砍掉一大截预算。
//!   - 上下文上限：**手机端默认仍是 40000**（电脑端 v2.6.1 改成了不封顶）。手机用户按 token 付费，默认不封顶风险太大，
//!     使用者 12-10 拍板保留；设置里填 0 就取消上限，只按窗口算。
//! - 水位：从最后一个 summary 帧起累加每帧 `text` / `args` / `content` / `message` 的估算 token，
//!   界面的体征（`contextVitals`）再加系统前缀、除以预算（FFI 17 起，见 soul-ffi `harness.rs`）；上限 1.5；按三档水位线定级。

use crate::session::Frame;

/// 预算比例的默认值（电脑端 v2.6.1 起 0.90，以前 0.80）。
pub const BUDGET_RATIO: f64 = 0.90;
/// 改之前的默认比例：老配置迁移时认它（soul-ffi `harness.rs`）。
pub const LEGACY_BUDGET_RATIO: f64 = 0.80;
pub const SAFETY_MARGIN: u64 = 4096;
/// 上下文上限的默认值（手机端保留 40000，见模块文档）。
pub const DEFAULT_CONTEXT_CAP: u64 = 40_000;
/// 输出预留占窗口的比例上限。
pub const OUTPUT_RESERVE_RATIO_PCT: u64 = 15;
/// 输出预留的硬上限：窗口不到 512000 时 16384，到了 32768。
pub const OUTPUT_RESERVE_CAP: u64 = 16_384;
pub const OUTPUT_RESERVE_CAP_LARGE: u64 = 32_768;
pub const LARGE_WINDOW: u64 = 512_000;
pub const MAX_USAGE_RATIO: f64 = 1.5;
/// 报不出模型窗口时按它算（同窗口解析的默认值）。
pub const DEFAULT_WINDOW: u64 = 1_048_576;
/// 报不出模型输出上限时按它算（请求里默认的 `max_tokens`）。
pub const DEFAULT_MAX_OUTPUT: u64 = 4096;

/// 某个模型这一步可用的上下文预算（比例用默认的 0.90）。`cap` 为 0 表示不设上限（只按窗口算）。
pub fn effective_budget(window: u64, max_output: u64, cap: u64) -> u64 {
    effective_budget_with(window, max_output, cap, BUDGET_RATIO)
}

/// 输出预留（电脑端 v2.6.1）：`min(窗口 × 15%, maxOutput, 16K 或 32K)`；报不出 maxOutput 时 `min(窗口 × 15%, 4096)`。
pub fn output_reserve(window: u64, max_output: u64) -> u64 {
    let win = window.max(1);
    let pct = win / 100 * OUTPUT_RESERVE_RATIO_PCT + win % 100 * OUTPUT_RESERVE_RATIO_PCT / 100;
    let hard = if win >= LARGE_WINDOW { OUTPUT_RESERVE_CAP_LARGE } else { OUTPUT_RESERVE_CAP };
    if max_output > 0 { pct.min(max_output.min(hard)) } else { pct.min(DEFAULT_MAX_OUTPUT) }
}

/// 同 [`effective_budget`]，比例由设置给（FFI 17 的 `budgetRatio`，设置层校验 0.40..=0.95）。
/// 比例不是正的有限数时按默认（0.90），大于 1 时按 1。
pub fn effective_budget_with(window: u64, max_output: u64, cap: u64, ratio: f64) -> u64 {
    let ratio = if ratio.is_finite() && ratio > 0.0 { ratio.min(1.0) } else { BUDGET_RATIO };
    let win = window.max(1);
    let out_reserve = output_reserve(win, max_output);
    let margin = SAFETY_MARGIN.min(win / 100 * 20 + win % 100 * 20 / 100);
    let raw = ((win as f64 * ratio).floor() as u64).saturating_sub(out_reserve).saturating_sub(margin);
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

/// 一帧占多少 token（电脑端 `frameTokens`）：`text`、`args`（按 JSON）、`content`、`message` 都算，
/// 分段估算口径（期 B 起，同电脑端 `estimateSegmentedTokens`），见 [`crate::compact::frame_tokens`]。
pub fn frame_tokens(f: &Frame) -> u64 {
    crate::compact::frame_tokens(f)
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
    use serde_json::{Map, Value, json};

    fn frame(seq: u64, kind: &str, fields: Value) -> Frame {
        Frame { seq, t: 0, kind: kind.into(), fields: fields.as_object().cloned().unwrap_or_else(Map::new) }
    }

    /// 对照电脑端 v2.6.1 `computeEffectiveContextBudget` 的算式（比例 0.90，输出预留 15% / 16K / 32K）。
    #[test]
    fn budget_matches_desktop_formula() {
        // 1M 窗口：窗口预算很大，被手机端保留的 40000 上限封住
        assert_eq!(effective_budget(1_048_576, 4096, DEFAULT_CONTEXT_CAP), 40_000);
        // 不封顶：floor(1048576 × 0.9) − 4096 − 4096，和电脑端 935526 一致
        assert_eq!(effective_budget(1_048_576, 4096, 0), 935_526);
        // 64K：floor(65536 × 0.9) − 4096 − 4096 = 50790，仍被 40000 封住
        assert_eq!(effective_budget(65_536, 4096, DEFAULT_CONTEXT_CAP), 40_000);
        // 32K 本地模型：29491 − 4096 − 4096 = 21299
        assert_eq!(effective_budget(32_768, 4096, DEFAULT_CONTEXT_CAP), 21_299);
        // 8K：输出预留封顶 15%（1228），余量封顶 20%（1638）：7372 − 1228 − 1638 = 4506
        assert_eq!(effective_budget(8192, 8192, DEFAULT_CONTEXT_CAP), 4506);
        // 2K 极小窗口：1843 − 307 − 409 = 1127，高于保底 min(1024, 4096)
        assert_eq!(effective_budget(2048, 4096, DEFAULT_CONTEXT_CAP), 1127);
    }

    /// 输出预留不再按 maxOutput 全额扣：128K + 64K 输出上限，电脑端算出 97484（以前 35% 封顶时只剩约 5.4 万）。
    #[test]
    fn output_reserve_is_capped_like_desktop() {
        assert_eq!(output_reserve(131_072, 65_536), OUTPUT_RESERVE_CAP);
        assert_eq!(effective_budget(131_072, 65_536, 0), 97_484);
        assert_eq!(effective_budget(131_072, 65_536, DEFAULT_CONTEXT_CAP), 40_000);
        // 窗口 ≥ 512000 时硬上限 32K
        assert_eq!(output_reserve(1_048_576, 65_536), OUTPUT_RESERVE_CAP_LARGE);
        assert_eq!(effective_budget(1_048_576, 65_536, 0), 943_718 - 32_768 - 4096);
        // 报不出 maxOutput：min(15%, 4096)
        assert_eq!(output_reserve(1_048_576, 0), 4096);
        assert_eq!(output_reserve(8192, 0), 1228);
    }

    /// FFI 17：比例由设置给；不合法的比例按默认 0.90。
    #[test]
    fn budget_ratio_from_settings() {
        // 32K：floor(32768 × 0.5) − 4096 − 4096 = 8192
        assert_eq!(effective_budget_with(32_768, 4096, DEFAULT_CONTEXT_CAP, 0.5), 8192);
        assert_eq!(effective_budget_with(32_768, 4096, DEFAULT_CONTEXT_CAP, 0.9), effective_budget(32_768, 4096, DEFAULT_CONTEXT_CAP));
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(effective_budget_with(32_768, 4096, DEFAULT_CONTEXT_CAP, bad), 21_299, "{bad}");
        }
        // 1M 窗口不设上限：floor(1048576 × 0.95) − 4096 − 4096
        assert_eq!(effective_budget_with(1_048_576, 4096, 0, 0.95), 996_147 - 8192);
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
        assert_eq!(frame_tokens(&frames[4]), crate::compact::estimate_segmented_tokens("{\"q\":\"x\"}"), "args 按 JSON 算，分段估算");
        // 续接帧也是 summary：从它开始算（同电脑端），但它不算压缩检查点
        let u2 = window_usage(&frames);
        assert_eq!((u2.frame_count, u2.last_checkpoint_seq), (1, Some(2)));
        // 没有 summary：从头算，去掉会话头
        assert_eq!(window_usage(&frames[..2]).frame_count, 1);
    }
}
