//! soul-ffi —— Agent Soul 的 UniFFI 桥（DESIGN.md v0.2 §5）。
//!
//! 原则（§5.1）：
//! - 薄桥：只做类型映射、线程与回调调度、错误映射，**不含任何灵魂语义**；
//! - 一个进程一个引擎；同一个数据根重复 `open` 返回 `Busy`；
//! - 入口即身份：通过 UniFFI 进来的调用都算用户在界面上的操作；
//! - 推送走回调，所有回调都在专门的 `soul-ui-dispatch` 线程上按 FIFO 执行（§5.2）。
//!
//! 已实现的范围见 §8：P0 的 `open`、`info` 和运行期开关控制的调试接口（`debug_*`）；
//! P1 的 `status`、`bootstrap_report`、`ledger_page`、`ledger_append`、`run_doctor`、`debug_stress_ledger`；
//! P2 的 `providers`、`save_provider`、`remove_provider`、`set_api_key`、`clear_api_key`、`select_model`、
//! `probe_models`、`test_provider`；
//! P3 的会话（`list_sessions`、`create_session`、`frames`、`context_stats`、`frame_image`）与回合
//! （`start_turn`、`active_turns`、`attach_observer`、`pending_resolutions`、`resolve_interrupted`，
//! `TurnHandle` 的 `steer`、`answer`、`approve`）。

uniffi::setup_scaffolding!();

pub mod appcfg;
pub mod ark;
pub mod backend;
pub mod blindspot_ffi;
pub mod callbacks;
pub mod components;
pub mod control;
pub mod dispatch;
pub mod echo_ffi;
pub mod emotion_ffi;
pub mod engine;
pub mod error;
pub mod feedback;
pub mod focus_ffi;
pub mod harness;
pub mod hygiene_ffi;
pub mod insight;
pub mod link;
mod logging;
pub mod manifest_ffi;
pub mod memsync;
pub mod notify;
pub mod p4;
pub mod p5;
pub mod permission;
pub mod providers;
pub mod pull;
pub mod remote;
pub mod timetravel;
pub mod turn;
pub mod turns;
pub mod types;
pub mod usage;

pub use blindspot_ffi::{BlindspotOverview, BlindspotView};
pub use callbacks::{EngineEvents, SecretCipher, TurnObserver};
pub use engine::SoulEngine;
pub use error::{CipherError, SendPhase, SoulError, UiCallbackError};
pub use feedback::{FeedbackCategory, FeedbackDraft, FeedbackInput};
pub use link::{LinkCheck, LinkItem, LinkKind, LinkRecent, LinkSendResult, LinkStatus, LinkTarget};
pub use memsync::{MemorySyncMode, MemorySyncPreview, MemorySyncReport, MemorySyncStatus, SyncSample, SyncSide, SyncSkip};
pub use harness::{CompactReport, ContextLevel, ContextVitals, HuanqiSettings, ModelOverride, ModelProfileView, ToolLogSlice, VitalsView, WindowSource};
pub use emotion_ffi::{EmotionPoint, EmotionPresetInfo, EmotionStateView};
pub use hygiene_ffi::{HygieneCounts, HygieneEntry, HygienePurifyResult, HygieneRestoreResult, HygieneSample, HygieneScan};
pub use focus_ffi::{FocusConstraint, FocusFile, FocusGoal, FocusNote, FocusPinInput, FocusPinKind, FocusStateView, FocusStep};
pub use manifest_ffi::CompileManifestView;
pub use permission::{PermissionMode, PermissionModeInfo, SessionPermission};
pub use pull::{EngineEvent, EngineEventQueue, TurnEvent, TurnEventQueue, memory_key_cipher};
pub use remote::{RemoteEvent, RemoteEventQueue, RemoteObserver};
pub use remote::types::*;
pub use timetravel::{CheckpointDiff, CheckpointInfo, CheckpointStat, DiffPreview, RewindMark, RewindPreview, RewindResult};
pub use turn::TurnHandle;
pub use types::*;

/// FFI 接口版本：改接口就加 1（§5.7）。P0 为 1；P1 加了账本、首装报告和快检接口，为 2；
/// P2 加了供应商与密钥接口、`EngineStatus.llm`，为 3；P3 加了会话与回合接口、`EngineStatus` 的回合计数，为 4；
/// P4 加了能力、续接、收件箱、诊断、心跳、自主接口和 `EngineStatus.unread_inbox`，为 5；
/// P5 加了归档 / 恢复 / 删除、首启、导出接口，`start_turn` 收图片，为 6；
/// 账本展示名（`ledger_name`、`set_ledger_name`、`EngineStatus.ledger_name`、`OnboardingAnswers.ledger_name`）为 7；
/// 提示音与语音播报（`notify_*`、`set_tts_key`、`clear_tts_key`）为 8；
/// 对齐电脑端 2.5.0 期 A（`model_profile`、`set_model_override`、`clear_model_override`、`context_vitals`，
/// `start_turn` 的图片门禁 `MODEL_NO_VISION`）为 9；
/// 期 B 换气检查点压缩（`compact_session`）为 10；
/// 期 D 换气设置、VITAL、工具原文分页（`huanqi_settings`、`set_huanqi_settings`、`vitals`、`tool_log_slice`）为 11；
/// `NotifyStatus` 加 `api_key_needs_reentry`、`breezeblue_key_needs_reentry`（密钥解不开时提示重新输入）为 12；
/// 连接电脑：局域网配对（`link_status`、`link_pair`、`link_check`、`link_recent`、`link_send`、`link_unpair`）为 13；
/// 反馈 / 提 Issue（`feedback_draft`）为 14；
/// 记忆同步与独立（`memory_sync_status`、`set_memory_sync_mode`、`memory_sync_reset_peer`、`memory_sync_preview`、
/// `memory_sync_run`，`LedgerEntryView.origin`）为 15；
/// 拉取式事件队列与内存密钥加密器（`memory_key_cipher`、`TurnEventQueue`、`EngineEventQueue`，给鸿蒙 NEXT 用）为 16；
/// 检索与门牌、回合控制与会话级模型、用量与价格、导出与还原、账本与洞察、引擎关闭，
/// 以及 `TurnObserver.on_memory_recall`（破坏性）为 17（UI-CONTRACT §1.17）；
/// 远程灵魂（ACP：`remote_*`、`RemoteObserver`、`RemoteEventQueue`，`LinkTarget.url` / `pin`）为 18（§1.18）；
/// 时间旅行、检索白盒、上下文体征、远程档位、会话权限档、上下文窗设置为 19（§1.19）；
/// FocusState 置顶、盲区总览、检索内容面开关、编译清单读取、远程同步间隔为 20（§1.20）；
/// 可逆自净（治理页）、情绪状态、审批原因为 21（§1.21）。
pub const FFI_API_VERSION: u32 = 21;
/// 锁死的 UniFFI 版本，和 Cargo.toml 的 `=0.33.0` 保持一致。
pub const UNIFFI_VERSION: &str = "0.33.0";
