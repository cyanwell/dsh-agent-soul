//! 回合结束后要做的事：工具在回合里登记，运行时在这个回合跑完以后取出来执行。
//!
//! 为什么要延后：有些动作会改当前会话的帧（比如压缩写检查点帧），回合进行中回合循环还在往同一个会话里写，
//! 当场做会和它抢。所以工具只登记，回合收尾时再做（soul-ffi `turns.rs` 在回合结束、增量索引之前取）。
//!
//! 约定：
//! - 按会话登记；同一个会话同一种动作只登记一次（去重）；
//! - 运行时用 [`PostTurnQueue::take`] 取完即清，不管回合是正常结束、取消还是失败；
//! - 取出来以后，执行方自己按「会话忙不忙」判断能不能做（压缩照手动换气的忙碌判定，忙就跳过）。
//! - 没有运行时来取（比如单元测试、别的宿主）时，登记的东西就留在队列里，不会自己执行。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::compact::CompactOptions;

/// 回合结束后要做的一件事。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PostTurn {
    /// 用规则压缩这个会话（不调模型），选项见 [`compact_options`]。
    CompactRules,
}

/// 按会话排队的「回合结束后要做的事」。克隆出来的是同一个队列（工具环境和运行时各拿一份）。
#[derive(Debug, Clone, Default)]
pub struct PostTurnQueue(Arc<Mutex<HashMap<String, Vec<PostTurn>>>>);

impl PostTurnQueue {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Vec<PostTurn>>> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// 登记一件事。已经登记过同一件就不再加，返回 false。
    pub fn push(&self, session_id: &str, action: PostTurn) -> bool {
        let mut m = self.lock();
        let v = m.entry(session_id.to_string()).or_default();
        if v.contains(&action) {
            return false;
        }
        v.push(action);
        true
    }

    /// 取走这个会话登记的全部事情（按登记顺序），取完即清。
    pub fn take(&self, session_id: &str) -> Vec<PostTurn> {
        self.lock().remove(session_id).unwrap_or_default()
    }

    /// 看一眼这个会话登记了什么（不取走）。
    pub fn pending(&self, session_id: &str) -> Vec<PostTurn> {
        self.lock().get(session_id).cloned().unwrap_or_default()
    }
}

/// 工具登记的压缩，帧里记的触发原因。
pub const COMPACT_REASON: &str = "tool-soul-compact";

/// 回合结束后规则压缩的选项：照手动换气（压缩比例、热尾帧数取换气设置，帧数不够也压），只是不调模型、原因不同。
pub fn compact_options(ratio: f64, keep_tail_frames: usize) -> CompactOptions {
    CompactOptions { reason: COMPACT_REASON.into(), ratio, keep_tail_frames, force: true, model_fill: false, ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_dedups_per_session_and_take_clears() {
        let q = PostTurnQueue::default();
        let shared = q.clone();
        assert!(q.push("s1", PostTurn::CompactRules));
        assert!(!shared.push("s1", PostTurn::CompactRules), "同一件事只登记一次，克隆出来的是同一个队列");
        assert!(q.push("s2", PostTurn::CompactRules));
        assert_eq!(q.pending("s1"), vec![PostTurn::CompactRules]);
        assert_eq!(shared.take("s1"), vec![PostTurn::CompactRules]);
        assert!(q.take("s1").is_empty(), "取完即清");
        assert_eq!(q.pending("s2"), vec![PostTurn::CompactRules], "别的会话不受影响");
    }

    #[test]
    fn compact_options_follow_manual_huanqi() {
        let o = compact_options(0.6, 8);
        assert_eq!((o.reason.as_str(), o.ratio, o.keep_tail_frames, o.force, o.model_fill), (COMPACT_REASON, 0.6, 8, true, false));
        let d = CompactOptions::default();
        assert_eq!((o.max_frames, o.timeline_token_budget, o.keep_relational), (d.max_frames, d.timeline_token_budget, d.keep_relational), "其余同默认");
    }
}
