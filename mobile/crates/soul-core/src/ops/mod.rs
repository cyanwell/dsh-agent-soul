//! 第 Ⅴ 层「运维」：让前四层持续跑下去（DESIGN.md §2.2）。
//!
//! - [`bootstrap`]：首次启动时初始化骨架（§3.2）；
//! - [`plan`]：引导器，只给出下一件该做的事（§2.7）。

pub mod bootstrap;
pub mod plan;

pub use bootstrap::{ensure, BootstrapReport};
