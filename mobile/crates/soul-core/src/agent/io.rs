//! 回合循环与外界（界面）之间的接口。soul-ffi 用 `TurnObserver` 回调实现它；测试用记录型的实现。
//!
//! 事件方法都是同步、不阻塞的（实现方只投递，不在这里做重活）；`ask_user` / `request_approval` 是异步的，
//! 回合挂起在 `WaitingUser` / `WaitingApproval`，直到界面回答或回合被取消。

use futures_util::future::BoxFuture;

use super::backend::LlmUsage;
use crate::capability::Level;

/// 回合当前在做什么（对应 FFI 的 `TurnState`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    Requesting { step: u32 },
    Streaming { step: u32 },
    RunningTool { step: u32, tool: String },
    WaitingUser { ask_id: String },
    WaitingApproval { request_id: String },
    Finishing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolPhase {
    Started,
    Succeeded,
    Failed,
    Denied,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolNote {
    pub call_id: String,
    pub name: String,
    pub level: Level,
    pub phase: ToolPhase,
    pub args_preview: String,
    pub result_preview: Option<String>,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskRequest {
    pub ask_id: String,
    pub question: String,
    pub options: Vec<String>,
    pub allow_free_text: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskReply {
    Choice(u32),
    Text(String),
    Dismissed,
}

/// 审批请求。`args` 是这次调用的原始参数：批准时按它签票（scope 绑定参数）。
#[derive(Debug, Clone, PartialEq)]
pub struct ApprovalAsk {
    pub request_id: String,
    pub tool: String,
    pub level: Level,
    pub args: serde_json::Value,
    pub args_preview: String,
    pub scope_hash: String,
    pub expires_in_sec: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalReply {
    /// 用户批准，界面那边已签好票据。
    Approved { ticket_id: String },
    Denied,
}

pub trait TurnIo: Send + Sync {
    fn phase(&self, p: Phase);
    fn text(&self, t: &str);
    fn reasoning(&self, t: &str);
    fn tool(&self, n: ToolNote);
    /// 本回合累计用量。
    fn usage(&self, total: LlmUsage, calls: u32);
    fn ask_user<'a>(&'a self, req: AskRequest) -> BoxFuture<'a, AskReply>;
    fn request_approval<'a>(&'a self, req: ApprovalAsk) -> BoxFuture<'a, ApprovalReply>;
    /// 取走排队的插话纠偏（每步开头调用）。
    fn take_steers(&self) -> Vec<String>;

    /// 回合收尾时调用：**原子地**取走排队的插话；一条都没有就「关门」，之后的插话要明确报错。
    /// 默认实现只是取走（测试用的 IO 不关心关门）；界面那一侧（soul-ffi）要实现成真正原子的。
    fn close_steers(&self) -> Vec<String> {
        self.take_steers()
    }
}

/// 什么都不做的实现：问题一律当作关掉弹窗，审批一律拒绝。
pub struct NullIo;

impl TurnIo for NullIo {
    fn phase(&self, _: Phase) {}
    fn text(&self, _: &str) {}
    fn reasoning(&self, _: &str) {}
    fn tool(&self, _: ToolNote) {}
    fn usage(&self, _: LlmUsage, _: u32) {}
    fn ask_user<'a>(&'a self, _: AskRequest) -> BoxFuture<'a, AskReply> {
        Box::pin(async { AskReply::Dismissed })
    }
    fn request_approval<'a>(&'a self, _: ApprovalAsk) -> BoxFuture<'a, ApprovalReply> {
        Box::pin(async { ApprovalReply::Denied })
    }
    fn take_steers(&self) -> Vec<String> {
        Vec::new()
    }
}
