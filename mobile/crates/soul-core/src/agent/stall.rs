//! 换气停滞检测（FFI 17，UI-CONTRACT §1.17 B，完整性审计 H-14）：移植电脑端 `src/organs/huanqi.mjs` 的
//! `HuanqiDetector` 与 `src/core-entry.mjs` 里挂在回合循环上的「换气」器官。
//!
//! 判据（同电脑端，两条都是结构性的）：
//! - **只有推理**（`reasoning-only`）：这一步有推理，却既没有正文、也没有工具调用；
//! - **复述材料**（`repeated-material`）：这一步的推理和上一步「有效推理」的 4-gram 包含度 ≥ `containment_min`
//!   （包含度 = 较小集合里有多大比例出现在较大集合中；卡住的模型通常是把上一步的材料重述再补一句，
//!   新集合近似是旧集合的超集，Jaccard 会被新内容稀释，包含度直接报出重复）。
//!
//! 记一次停滞；连续 `threshold` 次就中断回合（[`StallDetector::should_break`]）。回合要自然结束时这一步仍停滞，
//! 由回合循环判「废轮」再走一步（见 `run.rs`）。
//!
//! 和电脑端的差别：
//! - 电脑端每个会话一个判定器、跨回合保留；手机端**每个回合一个**：新回合的第一步不拿上一回合的推理比，
//!   免得用户换了个说法问同一件事就被当成复述。
//! - 4-gram 按 Unicode 字符切（电脑端按 UTF-16 码元切），只在 BMP 以外的字符（emoji 之类）上有差别。
//! - 电脑端算的 `repeatedSpan`（尾部周期跨度）只是诊断量，不参与判定，这里不算。

use std::collections::HashSet;

use super::run::StallConfig;

/// 切 n-gram 的长度（电脑端 `GRAM_SIZE`）。
pub const GRAM_SIZE: usize = 4;

/// 停滞原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StallReason {
    /// 只有推理，没有正文也没有工具调用。
    ReasoningOnly,
    /// 推理在复述上一步的材料。
    RepeatedMaterial,
}

impl StallReason {
    /// 落盘和日志用的代码（同电脑端 `STALL`）。
    pub fn as_str(&self) -> &'static str {
        match self {
            StallReason::ReasoningOnly => "reasoning-only",
            StallReason::RepeatedMaterial => "repeated-material",
        }
    }

    /// 给人看的说法。
    pub fn label(&self) -> &'static str {
        match self {
            StallReason::ReasoningOnly => "只有推理、没有正文和工具调用",
            StallReason::RepeatedMaterial => "推理在复述上一步的材料",
        }
    }
}

/// 观察一步的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StallVerdict {
    pub stalled: bool,
    pub reason: Option<StallReason>,
    /// 连续停滞的次数（这一步不停滞时为 0）。
    pub consecutive: u32,
}

/// 一个文本的定长窗口集合（电脑端 `grams`）。短于 `GRAM_SIZE` 返回空集。
pub fn grams(text: &str) -> HashSet<[char; GRAM_SIZE]> {
    let chars: Vec<char> = text.chars().collect();
    chars.windows(GRAM_SIZE).map(|w| [w[0], w[1], w[2], w[3]]).collect()
}

/// 包含度（电脑端 `containment`）：较小集合里有多大比例出现在较大集合中。任一为空时为 0。
pub fn containment(a: &HashSet<[char; GRAM_SIZE]>, b: &HashSet<[char; GRAM_SIZE]>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let (small, large) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    small.iter().filter(|g| large.contains(*g)).count() as f64 / small.len() as f64
}

/// 换气判定器（电脑端 `HuanqiDetector`）：每一步喂一次观察，判「这一步是不是白烧了」。
#[derive(Debug, Clone)]
pub struct StallDetector {
    containment_min: f64,
    threshold: u32,
    /// 上一步「有效推理」的 4-gram：判成复述的那一步不更新（同电脑端）。
    last_grams: Option<HashSet<[char; GRAM_SIZE]>>,
    stalled: u32,
}

impl StallDetector {
    /// 阈值至少 1；包含度阈值不是有限数时按 0.85。
    pub fn new(cfg: &StallConfig) -> Self {
        let containment_min = if cfg.containment_min.is_finite() { cfg.containment_min } else { 0.85 };
        Self { containment_min, threshold: cfg.threshold.max(1), last_grams: None, stalled: 0 }
    }

    pub fn threshold(&self) -> u32 {
        self.threshold
    }

    /// 观察一步：`has_output` 是这一步有正文或有工具调用，`reasoning` 是这一步的推理原文。
    /// 分支顺序、`last_grams` 的更新时机逐条照电脑端 `observe`。
    pub fn observe(&mut self, has_output: bool, reasoning: &str) -> StallVerdict {
        let mut reason = None;
        if !has_output && !reasoning.is_empty() {
            reason = Some(StallReason::ReasoningOnly);
        } else if !reasoning.is_empty()
            && let Some(prev) = &self.last_grams
        {
            let g = grams(reasoning);
            if !g.is_empty() && containment(prev, &g) >= self.containment_min {
                reason = Some(StallReason::RepeatedMaterial);
            } else {
                self.last_grams = Some(g);
            }
        } else if !reasoning.is_empty() {
            self.last_grams = Some(grams(reasoning));
        }
        if reason.is_some() {
            self.stalled += 1;
        } else {
            self.stalled = 0;
        }
        StallVerdict { stalled: reason.is_some(), reason, consecutive: self.stalled }
    }

    /// 连续停滞到阈值了没有（到了就中断回合）。
    pub fn should_break(&self) -> bool {
        self.stalled >= self.threshold
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn det(threshold: u32) -> StallDetector {
        StallDetector::new(&StallConfig { enabled: true, threshold, containment_min: 0.85 })
    }

    #[test]
    fn grams_and_containment() {
        assert!(grams("三个字").is_empty(), "短于 4 个字没有 gram");
        assert_eq!(grams("abcde").len(), 2);
        let a = grams("我们先看看目录结构");
        let b = grams("我们先看看目录结构，然后再读文件");
        assert_eq!(containment(&a, &b), 1.0, "旧的是新的子集：包含度 1");
        assert_eq!(containment(&b, &a), 1.0, "对称：总拿小的那个比");
        assert_eq!(containment(&a, &grams("完全不一样的另一件事情")), 0.0);
        assert_eq!(containment(&a, &HashSet::new()), 0.0);
    }

    /// 只有推理没有产出：每次都算停滞，连续到阈值就该中断；有了产出清零。
    #[test]
    fn reasoning_only_counts_until_threshold() {
        let mut d = det(3);
        for n in 1..=2 {
            let v = d.observe(false, "我想一想这件事该怎么做");
            assert_eq!((v.stalled, v.reason, v.consecutive), (true, Some(StallReason::ReasoningOnly), n));
            assert!(!d.should_break());
        }
        assert!(d.observe(false, "还是想一想").stalled);
        assert!(d.should_break(), "连续 3 次");
        let v = d.observe(true, "");
        assert_eq!((v.stalled, v.consecutive), (false, 0));
        assert!(!d.should_break());
        // 什么都没有（没推理也没产出）不算停滞（同电脑端）
        assert!(!d.observe(false, "").stalled);
    }

    /// 复述上一步：包含度够高就算停滞，而且不更新「上一步」；推进了就更新。阈值 1 时一次就断。
    #[test]
    fn repeated_material_against_last_effective_step() {
        let mut d = det(2);
        let base = "先读配置文件，再检查依赖版本，最后跑一遍测试";
        assert!(!d.observe(true, base).stalled, "第一步只记下来");
        let v = d.observe(true, &format!("{base}。嗯"));
        assert_eq!((v.reason, v.consecutive), (Some(StallReason::RepeatedMaterial), 1));
        // 推进了：换了内容，不算，并且成为新的「上一步」
        let next = "依赖版本没问题，测试有两个失败，看看失败原因";
        assert!(!d.observe(true, next).stalled);
        assert!(d.observe(true, next).stalled, "和新的上一步比");
        assert!(d.observe(true, next).stalled && d.should_break());
        // 阈值 0 当 1；包含度阈值不合法按 0.85
        let mut one = StallDetector::new(&StallConfig { enabled: true, threshold: 0, containment_min: f64::NAN });
        assert_eq!(one.threshold(), 1);
        one.observe(false, "只想不做");
        assert!(one.should_break());
    }
}
