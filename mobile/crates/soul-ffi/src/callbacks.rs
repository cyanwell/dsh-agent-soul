//! 由 Kotlin（以后也由 Swift）实现、Rust 调用的接口（DESIGN.md §5.3）。
//!
//! 回调方法一律返回 `Result<(), UiCallbackError>`：Kotlin 那边抛异常，到 Rust 这边变成 `Err`，
//! 只记日志后继续，绝不 panic、不打断回合与落盘（§5.2）。

use crate::error::{CipherError, UiCallbackError};
use crate::types::*;

/// 密钥加解密。Android 上由 Kotlin 用 AndroidKeyStore 的 AES-256-GCM 实现（§6.5）。
#[uniffi::export(with_foreign)]
pub trait SecretCipher: Send + Sync {
    fn encrypt(&self, alias: String, plaintext: Vec<u8>) -> Result<Vec<u8>, CipherError>;
    fn decrypt(&self, alias: String, ciphertext: Vec<u8>) -> Result<Vec<u8>, CipherError>;
}

/// 一个回合的事件流。同一回合的事件严格按顺序到达；`on_finished` 恰好一次且最后一次。
#[uniffi::export(with_foreign)]
pub trait TurnObserver: Send + Sync {
    fn on_state(&self, turn_id: String, state: TurnState) -> Result<(), UiCallbackError>;
    fn on_text(&self, turn_id: String, chunk: TextChunk) -> Result<(), UiCallbackError>;
    fn on_reasoning(&self, turn_id: String, chunk: TextChunk) -> Result<(), UiCallbackError>;
    fn on_tool(&self, turn_id: String, event: ToolEvent) -> Result<(), UiCallbackError>;
    fn on_ask_user(&self, turn_id: String, request: AskUserRequest) -> Result<(), UiCallbackError>;
    fn on_approval(&self, turn_id: String, request: ApprovalRequest) -> Result<(), UiCallbackError>;
    fn on_usage(&self, turn_id: String, usage: UsageView) -> Result<(), UiCallbackError>;
    /// 主动想起把一条旧记忆放进了这一轮的包尾（FFI 17）：每个回合至多一次，在 `on_finished` 之前。
    fn on_memory_recall(&self, turn_id: String, recall: MemoryRecall) -> Result<(), UiCallbackError>;
    fn on_finished(&self, turn_id: String, summary: TurnSummary) -> Result<(), UiCallbackError>;
}

/// 引擎级事件。
#[uniffi::export(with_foreign)]
pub trait EngineEvents: Send + Sync {
    /// 回合开始：Kotlin 据此在前台时启动 TurnService（§6.3）。
    fn on_turn_started(&self, brief: TurnBrief) -> Result<(), UiCallbackError>;
    /// 回合结束：没有在跑的回合时 TurnService 停止。
    fn on_turn_finished(&self, turn_id: String, outcome: TurnOutcome) -> Result<(), UiCallbackError>;
    fn on_doctor_report(&self, report: DoctorReport) -> Result<(), UiCallbackError>;
    fn on_heartbeat(&self, outcome: HeartbeatOutcome) -> Result<(), UiCallbackError>;
    fn on_inbox_changed(&self, unread: u32) -> Result<(), UiCallbackError>;
    fn on_read_only(&self, state: Option<ReadOnlyState>) -> Result<(), UiCallbackError>;
    /// ask_user 或审批在后台等着：Kotlin 只负责发通知，不做判断。
    fn on_attention(&self, item: AttentionItem) -> Result<(), UiCallbackError>;
}
