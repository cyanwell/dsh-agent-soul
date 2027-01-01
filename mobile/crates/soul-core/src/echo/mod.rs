//! ECHO：2-gram 分片索引（[`ngram`]）、门牌回取（[`open`]）与 SELF 装配（[`self_asm`]）。
//! 带门牌的压缩（`echo-compactor` 槽位）在 [`crate::compact`]：两段式检查点（规则骨架 + 模型填写），期 B（FFI 10）落地。

/// Opt-in for the host library only. No JNI endpoint or background collection.
#[cfg(feature = "echo-decision")]
pub use echo_decision as decision;

#[cfg(all(test, feature = "echo-decision"))]
mod decision_contract;

pub mod blindspot;
pub mod content_class;
pub mod crag;
pub mod hygiene;
pub mod ngram;
pub mod open;
pub mod self_asm;
pub mod symbols;
pub mod temporal;
