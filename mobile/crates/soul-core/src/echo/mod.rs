//! ECHO：2-gram 分片索引（[`ngram`]）、门牌回取（[`open`]）与 SELF 装配（[`self_asm`]）。
//! 带门牌的压缩（`echo-compactor` 槽位）还没有落地，见 DESIGN.md §0.3「P4 实测后的修正」。

pub mod ngram;
pub mod open;
pub mod self_asm;
