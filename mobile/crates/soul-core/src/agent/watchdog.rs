//! 回合内的行为监督（照电脑端 `src/harness/watchdog.mjs` 的 v4.2 版，Issue #40；差距清单 H-01）。
//!
//! 现有的死循环守卫（`run.rs`）只认「参数完全相同、结果完全相同」。这里补两类它拦不住的：
//! - **模糊错误循环**（error_loop）：最近连续 N 次工具失败，报错去掉时间戳、耗时、行列号、长十六进制以后，
//!   两两 4-gram 包含度都不低于阈值（默认 3 次、0.78）。换个参数、报错只差几个字的重试也算。
//!   中间夹一次成功就清零（同电脑端）。
//! - **无进展**（no_progress）：连续 N 步（默认 8）没有任何进展。进展是：这一步有一个成功的工具结果，它的
//!   「工具 + 参数 + 结果」这一回合里没见过；或者有一次成功的写操作。最近有过成功写操作时宽限
//!   `active_write_step_bonus` 步（默认 5，同电脑端 activeWriteStepBonus）。
//!
//! 发现异常先**轻推**：提示经包尾进下一步，落 `watchdog-nudge` 事件。两次轻推之间至少隔 `cooldown_min_steps` 步
//! （默认 3）；冷却期内的异常只记不推。轻推满 `max_nudges` 次（默认 2）以后还有异常，就**停止本回合**
//! （`watchdog-break` 事件，回合以 LoopFused 结束）。
//!
//! 和电脑端的不同（手机没有 shell、不跑测试）：
//! - 不做「重复跑测试」三模式和命令归一化，没有可测的命令；
//! - 冷却只按步数、不按墙钟（电脑端是 60 秒或 3 步取先到），回合内的步本来就是用户可感知的节奏，测试也好写；
//! - 无进展到线也先走轻推，不像电脑端直接停（手机的回合短、步数上限小，先给模型一次换思路的机会）。

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::stall::{GRAM_SIZE, containment, grams};
use crate::agent::context::canonical_json;

#[derive(Debug, Clone, PartialEq)]
pub struct WatchdogConfig {
    pub enabled: bool,
    /// 连续几次相似失败算错误循环（不小于 2）。
    pub max_repeated_errors: u32,
    /// 报错两两之间的 4-gram 包含度阈值。
    pub error_containment_min: f64,
    /// 连续几步没有进展算无进展（0 关闭这一项）。
    pub no_progress_step_limit: u32,
    /// 最近有过成功写操作时，无进展的步数再宽限多少。
    pub active_write_step_bonus: u32,
    /// 两次轻推之间至少隔几步。
    pub cooldown_min_steps: u32,
    /// 最多轻推几次（不小于 1）。
    pub max_nudges: u32,
    /// 轻推满额以后还有异常就停止本回合。
    pub auto_break: bool,
}

impl Default for WatchdogConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_repeated_errors: 3,
            error_containment_min: 0.78,
            no_progress_step_limit: 8,
            active_write_step_bonus: 5,
            cooldown_min_steps: 3,
            max_nudges: 2,
            auto_break: true,
        }
    }
}

/// 一次工具调用的结果（看门狗只需要这些）。
#[derive(Debug, Clone)]
pub struct ToolObservation<'a> {
    pub name: &'a str,
    pub args: &'a Value,
    pub ok: bool,
    /// 成功时是正文，失败时是原因。
    pub content: &'a str,
    /// 会写东西（文件、账本、待办……）：由调用方按工具登记判断。
    pub is_write: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalKind {
    ErrorLoop,
    NoProgress,
}

impl SignalKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            SignalKind::ErrorLoop => "error_loop",
            SignalKind::NoProgress => "no_progress",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Signal {
    pub kind: SignalKind,
    /// 给模型和界面看的一句话。
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WatchdogVerdict {
    /// 没事，或者在冷却期（`cooling` 为真时 `signal` 是被压下的那条）。
    Quiet { cooling: Option<Signal> },
    /// 轻推：`hint` 经包尾进下一步。
    Nudge { count: u32, max: u32, signal: Signal, hint: String },
    /// 停止本回合。
    Break { count: u32, signal: Signal, reason: String },
}

static RE_ISO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}(?:\.\d+)?Z?\b").unwrap());
static RE_DUR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b\d+(?:\.\d+)?\s*(?:ms|s)\b").unwrap());
static RE_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r":\d+:\d+").unwrap());
static RE_EPOCH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b\d{10,13}\b").unwrap());
static RE_HEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b0x[0-9a-fA-F]{6,}\b").unwrap());
static RE_WS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

/// 报错去掉易变的部分（同电脑端 normalizeBehaviorErrorText），最多 1200 字。
pub fn normalize_error(text: &str) -> String {
    let s = RE_ISO.replace_all(text, "<TS>");
    let s = RE_DUR.replace_all(&s, "<dur>");
    let s = RE_LINE.replace_all(&s, ":<line>");
    let s = RE_EPOCH.replace_all(&s, "<ts>");
    let s = RE_HEX.replace_all(&s, "<HEX>");
    let s = RE_WS.replace_all(&s, " ");
    s.trim().chars().take(1200).collect()
}

struct ErrorEntry {
    text: String,
    grams: HashSet<[char; GRAM_SIZE]>,
}

/// 一个回合的监督数字（给体征用；回合结束后由 `AgentLoop::watchdog_stats` 按会话留着最近一个回合的）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WatchdogStats {
    pub enabled: bool,
    pub nudge_count: u32,
    pub max_nudges: u32,
    pub no_progress_steps: u32,
    /// 最近一次发现的异常（含冷却期里只记不推的）：`error_loop` / `no_progress`。
    pub last_signal: Option<String>,
    pub last_summary: Option<String>,
    /// 这个回合是不是被行为监督停掉的。
    pub broke: bool,
}

/// 一个回合一份。
pub struct Watchdog {
    cfg: WatchdogConfig,
    step: u32,
    recent_errors: Vec<ErrorEntry>,
    seen_results: HashSet<String>,
    no_progress_steps: u32,
    writes: u32,
    nudges: u32,
    last_nudge_step: Option<u32>,
    last_signal: Option<Signal>,
    broke: bool,
}

impl Watchdog {
    pub fn new(cfg: &WatchdogConfig) -> Self {
        Self {
            cfg: cfg.clone(),
            step: 0,
            recent_errors: Vec::new(),
            seen_results: HashSet::new(),
            no_progress_steps: 0,
            writes: 0,
            nudges: 0,
            last_nudge_step: None,
            last_signal: None,
            broke: false,
        }
    }

    pub fn stats(&self) -> WatchdogStats {
        WatchdogStats {
            enabled: self.cfg.enabled,
            nudge_count: self.nudges,
            max_nudges: self.cfg.max_nudges.max(1),
            no_progress_steps: self.no_progress_steps,
            last_signal: self.last_signal.as_ref().map(|s| s.kind.as_str().to_string()),
            last_summary: self.last_signal.as_ref().map(|s| s.summary.clone()),
            broke: self.broke,
        }
    }

    pub fn nudges(&self) -> u32 {
        self.nudges
    }

    pub fn no_progress_steps(&self) -> u32 {
        self.no_progress_steps
    }

    /// 观察一步（一批工具调用的结果），给出判定。
    pub fn observe_step(&mut self, outs: &[ToolObservation<'_>]) -> WatchdogVerdict {
        if !self.cfg.enabled || outs.is_empty() {
            return WatchdogVerdict::Quiet { cooling: None };
        }
        self.step += 1;
        let mut progressed = false;
        for o in outs {
            if o.ok {
                // 中间有一次成功，相似报错链就断了（同电脑端）
                self.recent_errors.clear();
                if o.is_write {
                    self.writes += 1;
                    progressed = true;
                }
                let key = format!("{}\u{1}{}\u{1}{}", o.name, canonical_json(o.args), o.content);
                if self.seen_results.insert(key) {
                    progressed = true;
                }
            } else {
                let text = normalize_error(if o.content.trim().is_empty() { o.name } else { o.content });
                let g = grams(&text);
                self.recent_errors.push(ErrorEntry { text, grams: g });
                if self.recent_errors.len() > 32 {
                    self.recent_errors.remove(0);
                }
            }
        }
        if progressed {
            self.no_progress_steps = 0;
        } else {
            self.no_progress_steps += 1;
        }

        let Some(signal) = self.error_loop().or_else(|| self.no_progress()) else {
            return WatchdogVerdict::Quiet { cooling: None };
        };
        self.last_signal = Some(signal.clone());
        let v = self.escalate(signal);
        if matches!(v, WatchdogVerdict::Break { .. }) {
            self.broke = true;
        }
        v
    }

    fn error_loop(&self) -> Option<Signal> {
        let n = self.cfg.max_repeated_errors.max(2) as usize;
        if self.recent_errors.len() < n {
            return None;
        }
        let tail = &self.recent_errors[self.recent_errors.len() - n..];
        let mut min_sim = 1.0f64;
        for w in tail.windows(2) {
            let sim = if w[0].grams.is_empty() && w[1].grams.is_empty() {
                if !w[0].text.is_empty() && w[0].text == w[1].text { 1.0 } else { 0.0 }
            } else {
                containment(&w[0].grams, &w[1].grams)
            };
            if sim < self.cfg.error_containment_min {
                return None;
            }
            min_sim = min_sim.min(sim);
        }
        let sample: String = tail[n - 1].text.chars().take(80).collect();
        Some(Signal {
            kind: SignalKind::ErrorLoop,
            summary: format!("连续 {n} 次工具调用报了高度相似的错误（相似度 {:.0}%）：{sample}", min_sim * 100.0),
        })
    }

    fn no_progress(&self) -> Option<Signal> {
        if self.cfg.no_progress_step_limit == 0 {
            return None;
        }
        let bonus = if self.writes > 0 { self.cfg.active_write_step_bonus } else { 0 };
        let limit = self.cfg.no_progress_step_limit + bonus;
        (self.no_progress_steps >= limit).then(|| Signal {
            kind: SignalKind::NoProgress,
            summary: format!("连续 {} 步没有新的进展（工具结果都是见过的，也没有成功写入）", self.no_progress_steps),
        })
    }

    fn escalate(&mut self, signal: Signal) -> WatchdogVerdict {
        let max = self.cfg.max_nudges.max(1);
        if let Some(last) = self.last_nudge_step
            && self.step - last < self.cfg.cooldown_min_steps.max(1)
        {
            return WatchdogVerdict::Quiet { cooling: Some(signal) };
        }
        if self.nudges >= max && self.cfg.auto_break {
            let reason = format!("行为监督在 {}/{max} 次提醒后仍未收敛（{}：{}），已停止本回合。", self.nudges, signal.kind.as_str(), signal.summary);
            return WatchdogVerdict::Break { count: self.nudges, signal, reason };
        }
        if self.nudges >= max {
            return WatchdogVerdict::Quiet { cooling: Some(signal) };
        }
        self.nudges += 1;
        self.last_nudge_step = Some(self.step);
        // 轻推之后重新计无进展，免得下一步马上又踩线
        if signal.kind == SignalKind::NoProgress {
            self.no_progress_steps = 0;
        }
        let last_word = if self.nudges >= max && self.cfg.auto_break { "这是最后一次提醒，再不收敛会停止本回合。" } else { "" };
        let hint = format!(
            "[行为监督 {}/{max}] 检测到异常（{}）：{}。请换一个思路：换工具或换参数、先核对前提，或者直接基于已有结果总结，不要沿着同一条路继续试。{last_word}",
            self.nudges,
            signal.kind.as_str(),
            signal.summary
        );
        WatchdogVerdict::Nudge { count: self.nudges, max, signal, hint }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fail<'a>(name: &'a str, args: &'a Value, msg: &'a str) -> ToolObservation<'a> {
        ToolObservation { name, args, ok: false, content: msg, is_write: false }
    }
    fn ok<'a>(name: &'a str, args: &'a Value, content: &'a str, is_write: bool) -> ToolObservation<'a> {
        ToolObservation { name, args, ok: true, content, is_write }
    }

    #[test]
    fn normalizes_volatile_parts() {
        let a = normalize_error("2026-12-14T08:00:01.123Z read_file 失败：src/a.rs:12:7 找不到，耗时 35ms，句柄 0xdeadbeef01，时间 1765699200123");
        let b = normalize_error("2026-12-14T09:30:59Z read_file 失败：src/a.rs:48:2 找不到，耗时 2.5 s，句柄 0xabcdef9876，时间 1765699999999");
        assert_eq!(a, b);
        assert!(a.contains("<TS>") && a.contains(":<line>") && a.contains("<dur>") && a.contains("<HEX>") && a.contains("<ts>"), "{a}");
    }

    #[test]
    fn similar_errors_with_different_args_nudge_then_break() {
        let mut w = Watchdog::new(&WatchdogConfig::default());
        let errs = [
            "读取失败：沙盒里没有 notes/2026-12-01.md 这个文件（路径不存在）",
            "读取失败：沙盒里没有 notes/2026-12-02.md 这个文件（路径不存在）",
            "读取失败：沙盒里没有 notes/2026-12-03.md 这个文件（路径不存在）",
        ];
        let args: Vec<Value> = (1..=12).map(|i| json!({"path": format!("notes/2026-12-{i:02}.md")})).collect();
        assert_eq!(w.observe_step(&[fail("read_file", &args[0], errs[0])]), WatchdogVerdict::Quiet { cooling: None });
        assert_eq!(w.observe_step(&[fail("read_file", &args[1], errs[1])]), WatchdogVerdict::Quiet { cooling: None });
        // 第 3 次：参数都不一样，旧守卫拦不住；报错相似 → 第一次轻推
        match w.observe_step(&[fail("read_file", &args[2], errs[2])]) {
            WatchdogVerdict::Nudge { count: 1, max: 2, signal, hint } => {
                assert_eq!(signal.kind, SignalKind::ErrorLoop);
                assert!(hint.starts_with("[行为监督 1/2]") && hint.contains("error_loop"), "{hint}");
            }
            other => panic!("应该轻推：{other:?}"),
        }
        // 冷却期（3 步）内只记不推
        for a in &args[3..5] {
            assert!(matches!(w.observe_step(&[fail("read_file", a, errs[2])]), WatchdogVerdict::Quiet { cooling: Some(_) }));
        }
        // 冷却过了：第二次轻推，带「最后一次」
        match w.observe_step(&[fail("read_file", &args[5], errs[2])]) {
            WatchdogVerdict::Nudge { count: 2, hint, .. } => assert!(hint.contains("最后一次"), "{hint}"),
            other => panic!("应该第二次轻推：{other:?}"),
        }
        for a in &args[6..8] {
            assert!(matches!(w.observe_step(&[fail("read_file", a, errs[2])]), WatchdogVerdict::Quiet { cooling: Some(_) }));
        }
        // 满额以后还在循环：停止
        match w.observe_step(&[fail("read_file", &args[8], errs[2])]) {
            WatchdogVerdict::Break { count: 2, signal, reason } => {
                assert_eq!(signal.kind, SignalKind::ErrorLoop);
                assert!(reason.contains("2/2") && reason.contains("停止本回合"), "{reason}");
            }
            other => panic!("应该停止：{other:?}"),
        }
    }

    #[test]
    fn different_errors_or_a_success_in_between_do_not_count() {
        let mut w = Watchdog::new(&WatchdogConfig::default());
        let a = json!({});
        assert!(matches!(w.observe_step(&[fail("grep", &a, "正则写错了：缺右括号")]), WatchdogVerdict::Quiet { .. }));
        assert!(matches!(w.observe_step(&[fail("read_file", &a, "文件太大，超过 2 MB 的读取上限")]), WatchdogVerdict::Quiet { .. }));
        assert!(matches!(w.observe_step(&[fail("soul_query", &a, "账本还没建好，请先写一条")]), WatchdogVerdict::Quiet { .. }), "三次报错互不相似");
        let mut w = Watchdog::new(&WatchdogConfig::default());
        let e = "读取失败：沙盒里没有这个文件（路径不存在）";
        w.observe_step(&[fail("read_file", &a, e)]);
        w.observe_step(&[fail("read_file", &a, e)]);
        w.observe_step(&[ok("list_dir", &a, "a.md\nb.md", false)]);
        assert!(matches!(w.observe_step(&[fail("read_file", &a, e)]), WatchdogVerdict::Quiet { cooling: None }), "中间成功一次就断链");
    }

    #[test]
    fn no_progress_counts_seen_results_and_writes_extend_the_limit() {
        let cfg = WatchdogConfig { no_progress_step_limit: 3, active_write_step_bonus: 2, ..Default::default() };
        let mut w = Watchdog::new(&cfg);
        let a = json!({"q": "日志"});
        // 第一次看到这个结果：算进展
        assert!(matches!(w.observe_step(&[ok("soul_query", &a, "三条", false)]), WatchdogVerdict::Quiet { cooling: None }));
        // 之后同样的结果：不算进展，第 3 步到线
        w.observe_step(&[ok("soul_query", &a, "三条", false)]);
        w.observe_step(&[ok("soul_query", &a, "三条", false)]);
        match w.observe_step(&[ok("soul_query", &a, "三条", false)]) {
            WatchdogVerdict::Nudge { signal, .. } => assert_eq!(signal.kind, SignalKind::NoProgress),
            other => panic!("应该因无进展轻推：{other:?}"),
        }
        assert_eq!(w.no_progress_steps(), 0, "轻推以后重新计");

        // 有过成功写入：线放宽到 3 + 2
        let mut w = Watchdog::new(&cfg);
        let p = json!({"path": "a.md"});
        w.observe_step(&[ok("write_file", &p, "已写入", true)]);
        for _ in 0..4 {
            assert!(matches!(w.observe_step(&[ok("write_file", &p, "已写入", true)]), WatchdogVerdict::Quiet { cooling: None }), "成功写入本身就算进展");
        }
        let q = json!({});
        for _ in 0..4 {
            w.observe_step(&[ok("list_dir", &q, "a.md", false)]);
        }
        assert_eq!(w.no_progress_steps(), 3);
        assert!(matches!(w.observe_step(&[ok("list_dir", &q, "a.md", false)]), WatchdogVerdict::Quiet { cooling: None }), "4 步还在宽限里");
        assert!(matches!(w.observe_step(&[ok("list_dir", &q, "a.md", false)]), WatchdogVerdict::Nudge { .. }), "第 5 步到线");
    }

    #[test]
    fn disabled_or_no_auto_break() {
        let a = json!({});
        let e = "读取失败：沙盒里没有这个文件（路径不存在）";
        let mut off = Watchdog::new(&WatchdogConfig { enabled: false, ..Default::default() });
        for _ in 0..10 {
            assert_eq!(off.observe_step(&[fail("read_file", &a, e)]), WatchdogVerdict::Quiet { cooling: None });
        }
        let mut soft = Watchdog::new(&WatchdogConfig { auto_break: false, cooldown_min_steps: 1, ..Default::default() });
        let verdicts: Vec<_> = (0..8).map(|_| soft.observe_step(&[fail("read_file", &a, e)])).collect();
        assert_eq!(verdicts.iter().filter(|v| matches!(v, WatchdogVerdict::Nudge { .. })).count(), 2);
        assert!(!verdicts.iter().any(|v| matches!(v, WatchdogVerdict::Break { .. })), "不自动停时，满额以后只记不推");
    }
}
