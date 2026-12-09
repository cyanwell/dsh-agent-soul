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
//! - [`window`]：按模型窗口算预算与水位（FFI 8）。

pub mod backend;
pub mod budget;
pub mod context;
pub mod io;
pub mod run;
pub mod runtime_tail;
pub mod tail;
pub mod turn;
pub mod window;

pub use backend::{LlmBackend, LlmDelta, LlmFailure, LlmReply, LlmRequest, LlmUsage, Script, ScriptedLlm, StepProfile, ToolCallReq};
pub use io::{ApprovalAsk, ApprovalReply, AskReply, AskRequest, NullIo, Phase, ToolNote, ToolPhase, TurnIo};
pub use run::{AgentLoop, ContextSample, LoopConfig, Outcome, SystemPrompt, TurnInput, TurnResult};
pub use turn::{Pending, PendingKind, Resolution};
