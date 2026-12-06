//! 「实际在用的实现」登记表（DESIGN.md §7.2，SANDBOX 判据「装了不等于生效，要验身份」）。
//!
//! 实现名不手写，用 `std::any::type_name_of_val` 从函数本身取——「工具不许编造」。
//! 引擎的 `info()` 原样返回这张表。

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
    vec![
        Component::new("atomic-write", std::any::type_name_of_val(&crate::fsx::atomic_write), "1"),
        Component::new("orphan-cleanup", std::any::type_name_of_val(&crate::fsx::cleanup_orphans), "1"),
        Component::new(
            "single-writer-lock",
            std::any::type_name_of_val(&crate::fsx::SingleWriterLock::acquire),
            "1",
        ),
        Component::new("install-marker", std::any::type_name_of_val(&crate::install_marker::touch), "1"),
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_come_from_real_functions() {
        let all = super::components();
        let atomic = all.iter().find(|c| c.slot == "atomic-write").unwrap();
        assert!(atomic.implementation.ends_with("atomic_write"), "{}", atomic.implementation);
        assert!(atomic.implementation.starts_with("soul_core::"), "{}", atomic.implementation);
        let mut slots: Vec<_> = all.iter().map(|c| c.slot).collect();
        slots.sort_unstable();
        slots.dedup();
        assert_eq!(slots.len(), all.len(), "槽位不能重复");
    }
}
