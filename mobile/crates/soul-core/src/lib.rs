//! soul-core —— Agent Soul 灵魂引擎（纯 Rust）。
//!
//! 完整设计见 `android-port/DESIGN.md`（v0.2）§2。已落地：
//! - P0：[`paths`]、[`fsx`]（原子写、崩溃注入、单写锁）、[`install_marker`]、[`components`]、[`clock`]；
//! - P1：[`ledger`]（《墨》：分段存储、哈希链、照搬仓库的闸门、首装种子、导入批次）、[`ptr`]（门牌）、
//!   [`redact`]（写前脱敏）、[`audience`]（受众标签）、[`fsx::applog`]（帧日志）、[`skeleton`] 与 [`ops`]（骨架初始化、
//!   引导器）、[`placeholder`]（自我层占位符）、[`layers`]（六层与四条判据）、[`authority`]（唯一权威源）、
//!   [`doctor`]（快检）、[`manifest`]（v3 能力清单）。
//! - P3：[`session`]（会话帧与索引）、[`agent`]（回合循环、包尾、预算、中断判定）、[`tools`]（工具注册表与工具）、
//!   [`capability`]（能力闸与审批票据）。

pub mod agent;
pub mod audience;
pub mod authority;
pub mod autonomy;
pub mod capabilities;
pub mod capability;
pub mod clock;
pub mod compact;
pub mod components;
pub mod config;
pub mod continuity;
pub mod diagnose;
pub mod doctor;
pub mod echo;
pub mod emotion;
pub mod events;
pub mod export;
pub mod fsx;
pub mod heartbeat;
pub mod install_marker;
pub mod layers;
pub mod ledger;
pub mod manifest;
pub mod memsync;
pub mod ops;
pub mod paths;
pub mod permission;
pub mod persona;
pub mod placeholder;
pub mod ptr;
pub mod redact;
pub mod restore;
pub mod session;
pub mod skeleton;
pub mod storage;
pub mod tools;
pub mod usage;

/// soul-core 的版本号（随 workspace）。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
