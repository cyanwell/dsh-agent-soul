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
    /// 并发批次号（FFI 17）：同一批并发执行的只读工具共用一个非零批次号（每回合内从 1 递增），单独执行的为 0。
    pub batch: u32,
}

/// 主动想起放进包尾的一条记忆（FFI 17，给界面的 `onMemoryRecall`）。
#[derive(Debug, Clone, PartialEq)]
pub struct RecallNote {
    pub ptr: String,
    /// 命中处前后截出来，不超过 200 字。
    pub snippet: String,
    pub score: f64,
    /// 检索面：`sessions` / `ledger` / `docs`。
    pub surface: String,
    /// 记忆同步进来的账本行：「来自 <电脑名>」；别的为 `None`。
    pub origin: Option<String>,
    /// 命中会话帧时：那个会话的 id 和标题。
    pub session_id: Option<String>,
    pub session_title: Option<String>,
    /// 那一条的时间（本地时区 RFC 3339）；书房条目为 `None`。
    pub t: Option<String>,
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
    /// 为什么要问（FFI 21 `ApprovalRequest.reasonCode`）：只有平时不问、这次特意升级成审批时才有。
    /// 这一版只有 [`REASON_EXEC_DUPLICATE_SUSPECT`]。有它时界面不给「本会话允许同类」。
    pub reason_code: Option<&'static str>,
    /// 给人看的说明（`ApprovalRequest.reason`），界面原样显示。
    pub reason: Option<String>,
}

/// 审批原因：上次中断时同样参数的写操作结果不明，可能已经执行过（H-08）。
pub const REASON_EXEC_DUPLICATE_SUSPECT: &str = "EXEC_DUPLICATE_SUSPECT";
/// [`REASON_EXEC_DUPLICATE_SUSPECT`] 的说明文字。
pub const REASON_EXEC_DUPLICATE_SUSPECT_TEXT: &str = "上次回合中断时，同样参数的这个操作可能已经执行过，结果不明。再执行一次可能会重复写入，确认要执行吗？";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalReply {
    /// 用户批准，界面那边已签好票据。
    Approved { ticket_id: String },
    /// 用户选了「本会话允许同类」（H-02）：这次照常核销票据；之后这个会话同一类（改动 / 特权操作）不再问，
    /// 只在内存里，换档或重开引擎就没了。
    ApprovedForSession { ticket_id: String },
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

    /// 回合以非取消的方式结束（步数上限、熔断、失败、结果不明）时调用（H-04）：**原子地**取走剩下的全部插话并关门，
    /// 之后的插话要明确报错。回合把取到的落成 `steer:true` 的 user 帧，留在会话里，下一回合自然进上下文。
    /// 默认实现只是取走；界面那一侧（soul-ffi）要实现成真正原子的。
    fn drain_steers(&self) -> Vec<String> {
        self.take_steers()
    }

    /// 主动想起把一条记忆放进了这一轮的包尾（FFI 17）。只投递，不做重活；默认什么都不做。
    fn memory_recall(&self, _recall: RecallNote) {}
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
