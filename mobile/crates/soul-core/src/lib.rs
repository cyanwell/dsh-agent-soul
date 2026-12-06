//! soul-core —— Agent Soul 灵魂引擎（纯 Rust）。
//!
//! 完整设计见 `android-port/DESIGN.md`（v0.2）§2。P0 只落地地基里最先用到的几块：
//! - [`paths`]：数据根与缓存根；
//! - [`fsx`]：原子写（带崩溃注入）、孤儿临时文件清理、单写者锁；
//! - [`install_marker`]：安装标记 `install.json`；
//! - [`components`]：「实际在用的实现」登记表，供 SANDBOX 判据「验身份」；
//! - [`clock`]：本地时间。

pub mod clock;
pub mod components;
pub mod fsx;
pub mod install_marker;
pub mod paths;

/// soul-core 的版本号（随 workspace）。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
