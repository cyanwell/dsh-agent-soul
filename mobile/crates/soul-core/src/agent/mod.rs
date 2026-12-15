//! 回合循环、包尾与上下文（DESIGN.md §2.10、§2.12、§6.1）。
//!
//! - [`runtime_tail`]：包尾 `<runtime_tail>`，逐行移植仓库 `runtime-tail.mjs`；
//! - [`context`]：帧 → 正文消息、活跃窗口、token 估算、前缀指纹（移植 `context-manager.mjs`）；
//! - [`budget`]：六槽位拼装与预算裁剪（包尾模式）；
//! - [`tail`]：包尾提供者与每一步的分段顺序；
//! - [`backend`]：对 LLM 的唯一依赖（trait）与脚本化的模拟 LLM；
//! - [`io`]：回合与界面之间的接口；
//! - [`turn`]：中断与「发出后结果不明」的判定、处理记录；
//! - [`run`]：回合循环本身；
//! - [`window`]：按模型窗口算预算与水位（FFI 8）；
//! - [`fold`]：过往回合工具结果折叠（turn-fold + digest，移植 `digest-protocol.mjs` / `projectTurnFoldFrames`）；
//! - [`guard`]：换气过程熔断（移植 `process-guard.mjs`）；
//! - [`stall`]：换气停滞检测（FFI 17，移植 `organs/huanqi.mjs` 的 `HuanqiDetector`）；
//! - [`recall`]：主动想起（FFI 17，电脑端 HMM 主动联想的 2-gram 降级版）。

pub mod backend;
pub mod budget;
pub mod context;
pub mod exec_journal;
pub mod fold;
pub mod guard;
pub mod io;
pub mod focus;
pub mod manifest;
pub mod recall;
pub mod run;
pub mod runtime_tail;
pub mod stall;
pub mod tail;
pub mod turn;
pub mod watchdog;
pub mod window;

pub use backend::{LlmBackend, LlmDelta, LlmFailure, LlmReply, LlmRequest, LlmUsage, Script, ScriptedLlm, StepProfile, ToolCallReq};
pub use io::{
    ApprovalAsk, ApprovalReply, AskReply, AskRequest, NullIo, Phase, REASON_EXEC_DUPLICATE_SUSPECT, REASON_EXEC_DUPLICATE_SUSPECT_TEXT, RecallNote, ToolNote, ToolPhase, TurnIo,
};
pub use run::{AgentLoop, ContextSample, LoopConfig, LoopStats, Outcome, RecallConfig, StallConfig, SystemPrompt, TurnInput, TurnResult};
pub use turn::{Pending, PendingKind, Resolution};
