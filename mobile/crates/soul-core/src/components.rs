//! 「实际在用的实现」登记表（DESIGN.md §7.2，SANDBOX 判据「装了不等于生效，要验身份」）。
//!
//! - 实现名不手写，用 `std::any::type_name_of_val` 从函数本身取——「工具不许编造」。
//!   没有真函数就报不出实现名，所以没做的东西冒报不了。
//! - 槽位名只在 [`slot`] 里写一次，每个槽位在 [`SLOTS`] 里登记它在哪个阶段落地；
//!   别处一律引用这里的常量（源码检查见 `tests/source_check.rs`）。
//! - 引擎的 `info()` 原样返回这张表，再加上 soul-ffi 那一层自己的几项。

/// 分阶段交付（DESIGN.md §8）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    P0,
    P1,
    P2,
    P3,
    P4,
    P5,
    P6,
}

/// 这个构建要交付的阶段：登记在这一阶段及之前的槽位必须都有实现（见测试和 sandbox 判据测试）。
pub const BUILD_PHASE: Phase = Phase::P5;

/// 槽位由哪一层报告。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// soul-core 的 [`components()`]。
    Core,
    /// soul-ffi 的 `info()` 另外加上的几项。
    Ffi,
}

/// 槽位名。只在这里写一次。
pub mod slot {
    pub const ATOMIC_WRITE: &str = "atomic-write";
    pub const ORPHAN_CLEANUP: &str = "orphan-cleanup";
    pub const SINGLE_WRITER_LOCK: &str = "single-writer-lock";
    pub const INSTALL_MARKER: &str = "install-marker";
    pub const FRAME_LOG: &str = "frame-log";
    pub const LEDGER: &str = "ledger";
    pub const LEDGER_GATE: &str = "ledger-gate";
    pub const REDACT: &str = "redact";
    pub const PTR: &str = "ptr";
    pub const BOOTSTRAP: &str = "bootstrap";
    pub const PLANNER: &str = "planner";
    pub const DOCTOR: &str = "doctor";
    pub const TLS: &str = "tls";
    pub const UI_DISPATCH: &str = "ui-dispatch";
    pub const ASYNC_RUNTIME: &str = "async-runtime";
    pub const PROVIDER_STORE: &str = "provider-store";
    pub const LLM_CLIENT: &str = "llm-client";
    pub const SSE_PARSER: &str = "sse-parser";
    pub const PROVIDER_PRESETS: &str = "provider-presets";
    pub const MODEL_PROBE: &str = "model-probe";
    pub const KEY_VAULT: &str = "key-vault";
    pub const RUNTIME_TAIL: &str = "runtime-tail";
    pub const SESSION_STORE: &str = "session-store";
    pub const AGENT_LOOP: &str = "agent-loop";
    pub const CAPABILITY_GATE: &str = "capability-gate";
    pub const APPROVAL_TICKETS: &str = "approval-tickets";
    pub const ECHO_COMPACTOR: &str = "echo-compactor";
    pub const VITAL_BUDGET: &str = "vital-budget";
    pub const VITAL_GOAL: &str = "vital-goal";
    pub const ECHO_INDEX: &str = "echo-index";
    pub const SELF_ASSEMBLER: &str = "self-assembler";
    pub const ONBOARDING: &str = "onboarding";
}

/// 一个槽位：名字、哪个阶段落地、由哪一层报告。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotDef {
    pub name: &'static str,
    pub phase: Phase,
    pub owner: Owner,
}

const fn def(name: &'static str, phase: Phase, owner: Owner) -> SlotDef {
    SlotDef { name, phase, owner }
}

/// 全部槽位。还没落地的也登记在这里，但只有名字和阶段，没有实现，所以 `components()` 里没有它们。
pub const SLOTS: &[SlotDef] = &[
    def(slot::ATOMIC_WRITE, Phase::P0, Owner::Core),
    def(slot::ORPHAN_CLEANUP, Phase::P0, Owner::Core),
    def(slot::SINGLE_WRITER_LOCK, Phase::P0, Owner::Core),
    def(slot::INSTALL_MARKER, Phase::P0, Owner::Core),
    def(slot::TLS, Phase::P0, Owner::Ffi),
    def(slot::UI_DISPATCH, Phase::P0, Owner::Ffi),
    def(slot::ASYNC_RUNTIME, Phase::P0, Owner::Ffi),
    def(slot::FRAME_LOG, Phase::P1, Owner::Core),
    def(slot::LEDGER, Phase::P1, Owner::Core),
    def(slot::LEDGER_GATE, Phase::P1, Owner::Core),
    def(slot::REDACT, Phase::P1, Owner::Core),
    def(slot::PTR, Phase::P1, Owner::Core),
    def(slot::BOOTSTRAP, Phase::P1, Owner::Core),
    def(slot::PLANNER, Phase::P1, Owner::Core),
    def(slot::DOCTOR, Phase::P1, Owner::Core),
    def(slot::PROVIDER_STORE, Phase::P2, Owner::Core),
    def(slot::LLM_CLIENT, Phase::P2, Owner::Ffi),
    def(slot::SSE_PARSER, Phase::P2, Owner::Ffi),
    def(slot::PROVIDER_PRESETS, Phase::P2, Owner::Ffi),
    def(slot::MODEL_PROBE, Phase::P2, Owner::Ffi),
    def(slot::KEY_VAULT, Phase::P2, Owner::Ffi),
    def(slot::RUNTIME_TAIL, Phase::P3, Owner::Core),
    def(slot::SESSION_STORE, Phase::P3, Owner::Core),
    def(slot::AGENT_LOOP, Phase::P3, Owner::Core),
    def(slot::CAPABILITY_GATE, Phase::P3, Owner::Core),
    def(slot::APPROVAL_TICKETS, Phase::P3, Owner::Core),
    // BudgetMeter（六槽位预算）与 LoopGuard（步数上限、死循环熔断）都在回合循环里
    def(slot::VITAL_BUDGET, Phase::P3, Owner::Core),
    // 压缩（带门牌的检查点）2026-12-06 夜挪出 P4；期 B（FFI 10）已经落地，两段式加防空压（FFI 17 之后），这里登记到 P5。
    // goal 工具 / VITAL.md 还没做，仍在 P6（待办 todo_write 已有，但 goal 和 VITAL.md 没有）
    def(slot::ECHO_COMPACTOR, Phase::P5, Owner::Core),
    def(slot::VITAL_GOAL, Phase::P6, Owner::Core),
    def(slot::ECHO_INDEX, Phase::P4, Owner::Core),
    def(slot::SELF_ASSEMBLER, Phase::P4, Owner::Core),
    def(slot::ONBOARDING, Phase::P5, Owner::Core),
];

/// 按名字查槽位登记。
pub fn slot_def(name: &str) -> Option<&'static SlotDef> {
    SLOTS.iter().find(|d| d.name == name)
}

/// 一个槽位当前由谁实现。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    pub slot: &'static str,
    pub implementation: String,
    pub version: &'static str,
}

impl Component {
    pub fn new(slot: &'static str, implementation: impl Into<String>, version: &'static str) -> Self {
        Self { slot, implementation: implementation.into(), version }
    }
}

/// soul-core 这一层当前实际在用的实现。
pub fn components() -> Vec<Component> {
    use std::any::type_name_of_val as name;
    vec![
        Component::new(slot::ATOMIC_WRITE, name(&crate::fsx::atomic_write), "1"),
        Component::new(slot::ORPHAN_CLEANUP, name(&crate::fsx::cleanup_orphans), "1"),
        Component::new(slot::SINGLE_WRITER_LOCK, name(&crate::fsx::SingleWriterLock::acquire), "1"),
        Component::new(slot::INSTALL_MARKER, name(&crate::install_marker::touch), "1"),
        Component::new(slot::FRAME_LOG, name(&crate::fsx::AppendLog::open), "1"),
        Component::new(slot::LEDGER, name(&crate::ledger::Ledger::open), "segmented-jsonl/1"),
        Component::new(slot::LEDGER_GATE, name(&crate::ledger::Ledger::append), "repo-80b532a"),
        Component::new(slot::REDACT, name(&crate::redact::redact_before_persist), "repo-80b532a"),
        Component::new(slot::PTR, name(&crate::ptr::parse_frame_ptr), "1"),
        Component::new(slot::BOOTSTRAP, name(&crate::ops::ensure), "skeleton/1"),
        Component::new(slot::PLANNER, name(&crate::ops::plan::next_step), "plan.mjs/1"),
        Component::new(slot::DOCTOR, name(&crate::doctor::run), "1"),
        Component::new(slot::PROVIDER_STORE, name(&crate::config::save_llm_settings), "providers.json/1"),
        Component::new(slot::RUNTIME_TAIL, name(&crate::agent::runtime_tail::build), "runtime-tail.mjs/1"),
        Component::new(slot::SESSION_STORE, name(&crate::session::SessionStore::append), "frames+index/1"),
        Component::new(slot::AGENT_LOOP, name(&crate::agent::AgentLoop::run), "loop.mjs/1"),
        Component::new(slot::CAPABILITY_GATE, name(&crate::capability::evaluate), "explicit-levels/1"),
        Component::new(slot::APPROVAL_TICKETS, name(&crate::capability::TicketGate::consume), "guard.mjs/1"),
        Component::new(slot::VITAL_BUDGET, name(&crate::agent::budget::assemble), "six-slot-budget+loop-guard/1"),
        Component::new(slot::ECHO_INDEX, name(&crate::echo::ngram::update), "2gram-shards+receipts/1"),
        Component::new(slot::ECHO_COMPACTOR, name(&crate::compact::compact_session), "native-checkpoint+model-fill+anti-empty/1"),
        Component::new(slot::SELF_ASSEMBLER, name(&crate::echo::self_asm::assemble), "self-asm/12288"),
        Component::new(slot::ONBOARDING, name(&crate::placeholder::fill), "self-src-fill/1"),
    ]
}

/// 组件表里有没有这个槽位。
pub fn has(components: &[Component], slot: &str) -> bool {
    components.iter().any(|c| c.slot == slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_real_functions() {
        let all = components();
        let atomic = all.iter().find(|c| c.slot == slot::ATOMIC_WRITE).unwrap();
        assert!(atomic.implementation.ends_with("atomic_write"), "{}", atomic.implementation);
        assert!(atomic.implementation.starts_with("soul_core::"), "{}", atomic.implementation);
        let ledger = all.iter().find(|c| c.slot == slot::LEDGER).unwrap();
        assert!(ledger.implementation.contains("Ledger"), "{}", ledger.implementation);
        let mut slots: Vec<_> = all.iter().map(|c| c.slot).collect();
        slots.sort_unstable();
        slots.dedup();
        assert_eq!(slots.len(), all.len(), "槽位不能重复");
    }

    /// 到了阶段的槽位必须有实现；有实现的必须登记过（不许冒出登记表里没有的东西）。
    #[test]
    fn components_match_slot_phases() {
        let all = components();
        for d in SLOTS.iter().filter(|d| d.owner == Owner::Core && d.phase <= BUILD_PHASE) {
            assert!(has(&all, d.name), "{} 登记在 {:?}，但 {:?} 构建里没有实现", d.name, d.phase, BUILD_PHASE);
        }
        for c in &all {
            let d = slot_def(c.slot).unwrap_or_else(|| panic!("{} 没有在 SLOTS 里登记", c.slot));
            assert_eq!(d.owner, Owner::Core, "{} 应由 soul-core 报告", c.slot);
        }
        let mut names: Vec<_> = SLOTS.iter().map(|d| d.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), SLOTS.len(), "槽位登记不能重复");
    }
}
