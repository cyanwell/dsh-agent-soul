//! 换气过程熔断（逐语义移植电脑端 2.5.0 `src/agent/process-guard.mjs` 的 `createProcessGuard`，判据 v3）。
//!
//! 流式推理（reasoning）每来一段就 [`ProcessGuard::push`]；累计每满 200 字符查一次尾部 800 字符的窗口：
//! 窗口里 12-gram 的重复占比到了阈值（窗口不满 800 时 0.85，满了 0.72）就判「在复读」，回合掐断这次请求。
//! 流结束时再 [`ProcessGuard::finalize`] 补判一次尾部（push 只在满 200 字符时判，短推理的尾巴会漏）。
//!
//! 长度一律按 UTF-16 码元计（同 JS 的 `.length`、`.slice`），n-gram 也按码元切。
//! 电脑端已删掉的「连续窗口没有新 n-gram」判据这里同样不做（`new_ratio` 恒为 1、`streak_no_new` 恒为 0，只留作字段）。

use std::collections::HashSet;

/// 判据参数（默认值同电脑端 `createProcessGuard` 的 `c`）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GuardOptions {
    /// 每累计这么多字符查一次（200：310 字的样本在 400 时一次都没被查过）。
    pub check_every_chars: usize,
    /// 尾部窗口长度。
    pub window_chars: usize,
    /// 窗口至少这么长才判（不看总量）。
    pub min_window_chars: usize,
    pub gram_size: usize,
    /// 满窗口的阈值。
    pub window_repeat_warn: f64,
    /// 短窗口要更高的重复密度。
    pub window_repeat_warn_short: f64,
}

impl Default for GuardOptions {
    fn default() -> Self {
        Self {
            check_every_chars: 200,
            window_chars: 800,
            min_window_chars: 260,
            gram_size: 12,
            window_repeat_warn: 0.72,
            window_repeat_warn_short: 0.85,
        }
    }
}

/// 一次判定（电脑端 `lastVerdict`）。
#[derive(Debug, Clone, PartialEq)]
pub struct GuardVerdict {
    pub should_break: bool,
    /// `尾部 N 字符里重复 n-gram 占 x.x%（阈值 y%）`。
    pub reason: String,
    /// 判定时累计的推理长度。
    pub chars: usize,
    /// 窗口长度（落帧时写成 `tailSpan`）。
    pub win_chars: usize,
    /// 窗口重复率，保留三位小数（落帧时写成 `repeatRatio`）。
    pub window_repeat: f64,
    pub new_ratio: f64,
    pub streak_no_new: u32,
    pub fires: u32,
    /// 是不是流结束时补判出来的。
    pub is_final: bool,
}

/// 过程熔断器。每次请求一个。
#[derive(Debug, Clone)]
pub struct ProcessGuard {
    c: GuardOptions,
    reasoning: Vec<u16>,
    checked_at: usize,
    fires: u32,
    last: Option<GuardVerdict>,
}

impl Default for ProcessGuard {
    fn default() -> Self {
        Self::new(GuardOptions::default())
    }
}

/// JS 数字的默认字符串形式（整数不带小数点）。
fn js_num(x: f64) -> String {
    format!("{x}")
}

impl ProcessGuard {
    pub fn new(c: GuardOptions) -> Self {
        Self { c, reasoning: Vec::new(), checked_at: 0, fires: 0, last: None }
    }

    /// 尾部窗口的重复率与阈值；窗口不够长或 n-gram 不足 8 个就不判。
    fn window_ratio(&self) -> Option<(usize, f64, f64)> {
        if self.reasoning.len() < self.c.min_window_chars {
            return None;
        }
        let win = &self.reasoning[self.reasoning.len().saturating_sub(self.c.window_chars)..];
        if win.len() < self.c.min_window_chars {
            return None;
        }
        let g = self.c.gram_size.max(1);
        if win.len() < g {
            return None;
        }
        let total = win.len() + 1 - g;
        if total < 8 {
            return None;
        }
        let mut seen: HashSet<&[u16]> = HashSet::with_capacity(total);
        let mut dup = 0usize;
        for gram in win.windows(g) {
            if !seen.insert(gram) {
                dup += 1;
            }
        }
        let rr = dup as f64 / total as f64;
        let th = if win.len() < self.c.window_chars { self.c.window_repeat_warn_short } else { self.c.window_repeat_warn };
        Some((win.len(), rr, th))
    }

    fn verdict(&mut self, win_len: usize, rr: f64, th: f64, is_final: bool) -> GuardVerdict {
        self.fires += 1;
        let v = GuardVerdict {
            should_break: true,
            reason: format!("尾部 {win_len} 字符里重复 n-gram 占 {:.1}%（阈值 {}%）", rr * 100.0, js_num(th * 100.0)),
            chars: self.reasoning.len(),
            win_chars: win_len,
            window_repeat: (rr * 1000.0).round() / 1000.0,
            new_ratio: 1.0,
            streak_no_new: 0,
            fires: self.fires,
            is_final,
        };
        self.last = Some(v.clone());
        v
    }

    /// 推一段推理增量；该掐断时返回判定。
    pub fn push(&mut self, delta: &str) -> Option<GuardVerdict> {
        if delta.is_empty() {
            return None;
        }
        self.reasoning.extend(delta.encode_utf16());
        if self.reasoning.len() - self.checked_at < self.c.check_every_chars {
            return None;
        }
        self.checked_at = self.reasoning.len();
        let (win_len, rr, th) = self.window_ratio()?;
        if rr < th {
            self.last = None;
            return None;
        }
        Some(self.verdict(win_len, rr, th, false))
    }

    /// 流结束时调一次（电脑端 `final()`）：之前判过就返回那次的判定，否则对尾部补判一次。
    pub fn finalize(&mut self) -> Option<GuardVerdict> {
        if let Some(v) = &self.last {
            return Some(v.clone());
        }
        let (win_len, rr, th) = self.window_ratio()?;
        if rr < th {
            return None;
        }
        Some(self.verdict(win_len, rr, th, true))
    }

    /// 累计的推理原文。
    pub fn text(&self) -> String {
        String::from_utf16_lossy(&self.reasoning)
    }

    /// (累计字符数, 触发次数)。
    pub fn stats(&self) -> (usize, u32) {
        (self.reasoning.len(), self.fires)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一段不复读的正常中文推理（每句都不一样）。
    fn normal_text(n: usize) -> String {
        let mut s = String::new();
        let mut i = 0u64;
        while s.encode_utf16().count() < n {
            // 用线性同余生成不重复的数字，避免 12-gram 撞车
            i = i.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            s.push_str(&format!("第{}步检查模块{:x}的返回值，", s.len(), i >> 40));
        }
        s
    }

    /// 窗口复读：同一句反复说，推满 200 字符就会判到。
    #[test]
    fn repeating_window_breaks() {
        let mut g = ProcessGuard::default();
        let unit = "好的，我现在开始写这个文件。";
        let mut hit = None;
        for _ in 0..200 {
            if let Some(v) = g.push(unit) {
                hit = Some(v);
                break;
            }
        }
        let v = hit.expect("复读应当被判到");
        assert!(v.should_break && !v.is_final);
        assert!(v.window_repeat >= 0.72, "{v:?}");
        assert!(v.reason.starts_with("尾部 ") && v.reason.contains("重复 n-gram 占"), "{}", v.reason);
        assert!(v.chars >= 260 && v.win_chars <= 800);
        assert_eq!(v.fires, 1);
    }

    /// 正常推理一路推到几千字也不判；final 也不判。
    #[test]
    fn normal_text_never_breaks() {
        let mut g = ProcessGuard::default();
        let text = normal_text(5000);
        let chars: Vec<char> = text.chars().collect();
        for chunk in chars.chunks(37) {
            assert_eq!(g.push(&chunk.iter().collect::<String>()), None);
        }
        assert_eq!(g.finalize(), None);
        assert_eq!(g.stats().1, 0);
    }

    /// 短推理：push 最后一次只查到 200 字，尾巴靠 final 补判（电脑端 A3 / A7 的漏判）。
    #[test]
    fn final_catches_short_tail() {
        let mut g = ProcessGuard::default();
        // 推到 230（满 200 查一次，但不足 260 不判），之后再推 80，不满下一个 200 → push 判不到
        assert_eq!(g.push(&"写。".repeat(115)), None);
        assert_eq!(g.push(&"写。".repeat(40)), None);
        assert_eq!(g.stats().0, 310);
        let v = g.finalize().expect("final 补判尾部");
        assert!(v.is_final && v.should_break);
        assert!(v.win_chars < 800 && v.window_repeat >= 0.0);
    }

    /// 阈值：窗口不满 800 用 85%，满 800 用 72%。
    #[test]
    fn threshold_depends_on_window_fill() {
        let mut g = ProcessGuard::default();
        let unit = "执行。";
        let mut v = None;
        for _ in 0..400 {
            if let Some(x) = g.push(unit) {
                v = Some(x);
                break;
            }
        }
        let v = v.unwrap();
        assert!(v.reason.contains("阈值 85%"), "{}", v.reason);
        // 先推 900 字正常文本（不判），再接复读：窗口满 800，阈值 72%
        let mut g = ProcessGuard::default();
        let t = normal_text(900);
        assert_eq!(g.push(&t), None);
        let mut v = None;
        for _ in 0..400 {
            if let Some(x) = g.push(unit) {
                v = Some(x);
                break;
            }
        }
        assert!(v.unwrap().reason.contains("阈值 72%"));
    }

    #[test]
    fn empty_delta_is_ignored_and_text_kept() {
        let mut g = ProcessGuard::default();
        assert_eq!(g.push(""), None);
        g.push("你好");
        assert_eq!(g.text(), "你好");
        assert_eq!(g.stats(), (2, 0));
    }
}
