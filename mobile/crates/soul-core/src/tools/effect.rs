//! 工具副作用分类（H-03，对应电脑端 v4.2.4 `src/harness/tool-policy.mjs` 的 effect / concurrentSafe / replaySafe）。
//!
//! - 分类：`read` / `write` / `exec` / `network` / `destructive`，认不出的是 `unknown`；
//! - `concurrent_safe`：能和别的只读调用同批并发；
//! - `replay_safe`：回合中断恢复后再跑一遍不会多出副作用（H-08 执行键据此决定要不要去重）。
//!
//! 怎么定（[`super::ToolRegistry::effect`]）：
//! 1. 工具自己给了（[`super::Tool::effect`]）就用它：`ask_user` 重放会把同一个问题再问一遍，`soul_guard` 配了判官会联网；
//! 2. 否则按工具已经登记的规则推：
//!    - 整体只读时还能用（`read_only_ok`）→ `read`，可重放，能否并发照 `parallel_safe`；
//!    - 其余一律 → `write`，不能并发、不能重放；
//! 3. 没注册的工具 → `unknown`，不能并发、不能重放（同电脑端 fail-closed）。
//!
//! 手机端没有 shell、网页抓取和删除类工具，所以目前没有工具会落到 `exec` / `destructive`；分类照电脑端全列，后面加工具时直接用。

use serde::Serialize;

/// 一种副作用。顺序就是风险从低到高（同电脑端 `EFFECT_SEVERITY`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Effect {
    Read,
    Write,
    Network,
    Exec,
    Destructive,
    Unknown,
}

impl Effect {
    pub fn as_str(self) -> &'static str {
        match self {
            Effect::Read => "read",
            Effect::Write => "write",
            Effect::Network => "network",
            Effect::Exec => "exec",
            Effect::Destructive => "destructive",
            Effect::Unknown => "unknown",
        }
    }
}

/// 一次调用的副作用分类。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolEffect {
    /// 去重、按风险从低到高排好；至少一项。
    pub effects: Vec<Effect>,
    pub concurrent_safe: bool,
    pub replay_safe: bool,
}

impl ToolEffect {
    /// 由一组副作用构造（去重、排序；空的当 `unknown`）。
    pub fn new(effects: &[Effect], concurrent_safe: bool, replay_safe: bool) -> Self {
        let mut e: Vec<Effect> = effects.to_vec();
        e.sort();
        e.dedup();
        if e.is_empty() {
            e.push(Effect::Unknown);
        }
        Self { effects: e, concurrent_safe, replay_safe }
    }

    /// 只读：不能并发的也算（`ask_user`）。
    pub fn read(concurrent_safe: bool) -> Self {
        Self::new(&[Effect::Read], concurrent_safe, true)
    }

    /// 写操作：不能并发、不能重放。
    pub fn write() -> Self {
        Self::new(&[Effect::Write], false, false)
    }

    /// 认不出的工具（fail-closed）。
    pub fn unknown() -> Self {
        Self::new(&[Effect::Unknown], false, false)
    }

    /// 风险最高的一项。
    pub fn highest(&self) -> Effect {
        self.effects.iter().copied().max().unwrap_or(Effect::Unknown)
    }

    /// 只有 `read`。
    pub fn is_read_only(&self) -> bool {
        self.effects == [Effect::Read]
    }

    pub fn is_unknown(&self) -> bool {
        self.effects.contains(&Effect::Unknown)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::tools::ToolRegistry;

    #[test]
    fn construction_and_order() {
        let e = ToolEffect::new(&[Effect::Write, Effect::Read, Effect::Write], false, false);
        assert_eq!((e.effects.clone(), e.highest()), (vec![Effect::Read, Effect::Write], Effect::Write));
        assert!(!e.is_read_only() && !e.is_unknown());
        assert!(ToolEffect::new(&[], true, true).is_unknown(), "空的当 unknown");
        assert_eq!(serde_json::to_value(ToolEffect::read(true)).unwrap(), json!({"effects": ["read"], "concurrentSafe": true, "replaySafe": true}));
        assert!(Effect::Read < Effect::Write && Effect::Write < Effect::Network && Effect::Exec < Effect::Destructive && Effect::Destructive < Effect::Unknown);
    }

    /// 标准工具集：每个都认得出；读的可重放，写的不能；和已有的只读、并发登记一致；没注册的 fail-closed。
    #[test]
    fn standard_registry_classification() {
        let r = ToolRegistry::standard();
        let none = Value::Null;
        for name in r.names() {
            let t = r.get(name).unwrap();
            let e = r.effect(name, &json!({}));
            assert!(!e.is_unknown(), "{name} 认不出");
            if e.concurrent_safe {
                assert!(e.is_read_only() || e.effects.iter().all(|x| matches!(x, Effect::Read | Effect::Network)), "{name}：能并发的不能有写");
            }
            if !t.read_only_ok(&json!({})) {
                assert_eq!(e, ToolEffect::write(), "{name}：只读时不能用的都按写算");
            }
        }
        let eff = |name: &str, args: Value| r.effect(name, &args);
        for name in ["read_file", "read_file_range", "list_dir", "glob", "grep", "tool_log_read", "soul_echo_search", "soul_echo_open", "soul_recall", "todo_read"] {
            let e = eff(name, json!({"path": "a.md", "pattern": "x", "query": "x"}));
            assert!(e.is_read_only() && e.replay_safe, "{name}: {e:?}");
        }
        for name in ["write_file", "edit_file", "patch_file", "todo_write", "soul_ledger_append", "soul_compact"] {
            assert_eq!(eff(name, json!({})), ToolEffect::write(), "{name}");
        }
        // 按动作分：soul_waker 只看状态是读，别的是写
        assert!(eff("soul_waker", json!({"action": "state"})).is_read_only());
        assert_eq!(eff("soul_waker", json!({"action": "ack"})), ToolEffect::write());
        // 工具自己给的
        assert_eq!(eff("ask_user", json!({"question": "?"})), ToolEffect::new(&[Effect::Read], false, false), "问用户不能重放");
        let g = eff("soul_guard", json!({"text": "x"}));
        assert_eq!((g.effects.clone(), g.replay_safe), (vec![Effect::Read, Effect::Network], true), "配了判官会联网，判定本身没有副作用");
        // 没注册的
        assert_eq!(eff("run_shell", none.clone()), ToolEffect::unknown());
    }
}
