//! 回合循环对 LLM 只依赖这一个 trait（soul-core 不依赖 soul-llm）。
//!
//! - soul-ffi 用 soul-llm 实现它：发出前失败按策略重试；**发出后结果不明一律报 [`LlmFailure::Unconfirmed`]，不重试**；
//! - 测试和基准用 [`ScriptedLlm`]：按脚本回复，并记下收到的每一次请求。

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

/// 一次请求：正文 + 工具表 + 包尾（包尾由客户端在报文组装时接在最后）。
#[derive(Debug, Clone, PartialEq)]
pub struct LlmRequest {
    pub messages: Vec<Value>,
    pub tools: Vec<Value>,
    pub tail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlmDelta {
    Text(String),
    Reasoning(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolCallReq {
    pub id: String,
    pub name: String,
    pub args: Value,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LlmUsage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    /// 服务端报的缓存命中（读）。
    pub cached_tokens: u64,
    pub reasoning_tokens: u64,
    /// 服务端报的缓存写入（anthropic 的 `cache_creation_input_tokens` 之类；FFI 17 给 `ContextStats` 和 `UsageView`）。没报为 0。
    pub cache_write_tokens: u64,
    /// 缓存未命中（FFI 17，soul-llm 已按协议算好）。
    pub cache_miss_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LlmReply {
    pub text: String,
    pub reasoning: String,
    pub tool_calls: Vec<ToolCallReq>,
    pub usage: Option<LlmUsage>,
    /// 协议原样的思考载荷（期 C）：`{"protocol":"anthropic","blocks":[…]}`、`{"protocol":"gemini","parts":[…]}` 等。
    /// 回合循环把它挂在这一步的工具调用上，后续各步原样回传；不落盘。
    pub thinking: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlmFailure {
    Cancelled,
    /// 请求发出后结果不明（超时、中止、连接重置、响应读到一半断开）：**永远不自动重试**，交给用户选。
    Unconfirmed { detail: String },
    /// 其余失败（发出前就确定失败且重试用完、HTTP 4xx、未配置……）。
    Failed { code: String, detail: String },
}

impl LlmFailure {
    pub fn code(&self) -> &str {
        match self {
            LlmFailure::Cancelled => "CANCELLED",
            LlmFailure::Unconfirmed { .. } => "UNCONFIRMED",
            LlmFailure::Failed { code, .. } => code,
        }
    }

    pub fn detail(&self) -> &str {
        match self {
            LlmFailure::Cancelled => "已取消",
            LlmFailure::Unconfirmed { detail } | LlmFailure::Failed { detail, .. } => detail,
        }
    }
}

/// 下一次请求会用哪个模型、多大窗口（FFI 8：每一步按当前模型重算预算）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepProfile {
    /// 供应商 + 模型 + 思考挡位。变了就清空轮内思考回传（同电脑端 `currentProfileKey`）。
    pub key: String,
    /// `openai` / `anthropic` / `gemini`。
    pub protocol: String,
    pub context_window: u64,
    /// 请求里的 `max_tokens`，算输出预留用。
    pub max_output: u64,
}

pub trait LlmBackend: Send + Sync {
    fn chat<'a>(
        &'a self,
        req: &'a LlmRequest,
        on_delta: &'a mut (dyn FnMut(LlmDelta) + Send),
        cancel: &'a CancellationToken,
    ) -> BoxFuture<'a, Result<LlmReply, LlmFailure>>;

    /// 当前模型。不知道就返回 None：预算退回 `LoopConfig.max_tokens`，也不做轮内思考回传。
    fn step_profile(&self) -> Option<StepProfile> {
        None
    }

    /// 检查点压缩的模型填写（FFI 10）：用当前模型发一次 messages，温度 0.1、关思考、不带工具、
    /// 输出上限 `max_tokens`，返回模型原文。不支持就报 `llm-unavailable`，压缩会退回规则版。
    fn checkpoint_fill<'a>(&'a self, messages: Vec<Value>, max_tokens: u32) -> BoxFuture<'a, Result<String, String>> {
        let _ = (messages, max_tokens);
        Box::pin(async { Err("llm-unavailable".to_string()) })
    }
}

/// 把回合用的 LLM 后端当作检查点填写器（压缩模块只认 [`crate::compact::CheckpointFiller`]）。
pub struct BackendFiller<'a>(pub &'a dyn LlmBackend);

impl crate::compact::CheckpointFiller for BackendFiller<'_> {
    fn fill<'b>(&'b self, messages: Vec<Value>, max_tokens: u32) -> BoxFuture<'b, Result<String, String>> {
        self.0.checkpoint_fill(messages, max_tokens)
    }
}

/// 脚本里的一步。
#[derive(Debug, Clone)]
pub enum Script {
    Reply { reply: LlmReply, delay_ms: u64 },
    Fail(LlmFailure),
    /// 一直等到被取消（模拟请求发出后卡住）。
    Hang,
    /// 推理分块推送（模拟流式思考）：每推一块前看一次取消，被取消就立刻报 `Cancelled`，后面的块不再推；
    /// 推完后照 `Reply` 推正文。`reply.reasoning` 为空时回复里的思考就是各块拼起来。
    ReasoningChunks { chunks: Vec<String>, reply: LlmReply },
}

impl Script {
    pub fn text(t: &str) -> Self {
        Script::Reply { reply: LlmReply { text: t.into(), ..Default::default() }, delay_ms: 0 }
    }

    pub fn tools(calls: Vec<ToolCallReq>) -> Self {
        Script::Reply { reply: LlmReply { tool_calls: calls, ..Default::default() }, delay_ms: 0 }
    }

    pub fn call(id: &str, name: &str, args: Value) -> ToolCallReq {
        ToolCallReq { id: id.into(), name: name.into(), args }
    }
}

/// 按脚本回复的模拟 LLM。脚本用完以后用 `fallback`（没有就回一句固定的话）。
pub struct ScriptedLlm {
    queue: Mutex<VecDeque<Script>>,
    fallback: Option<Script>,
    requests: Mutex<Vec<LlmRequest>>,
    profile: Mutex<Option<StepProfile>>,
    /// 检查点填写的回答（按顺序用，用完就报 llm-unavailable），以及收到过的填写请求。
    fills: Mutex<VecDeque<Result<String, String>>>,
    fill_requests: Mutex<Vec<Vec<Value>>>,
}

impl ScriptedLlm {
    pub fn new(steps: impl IntoIterator<Item = Script>) -> Self {
        Self {
            queue: Mutex::new(steps.into_iter().collect()),
            fallback: None,
            requests: Mutex::new(Vec::new()),
            profile: Mutex::new(None),
            fills: Mutex::new(VecDeque::new()),
            fill_requests: Mutex::new(Vec::new()),
        }
    }

    /// 排一条检查点填写的回答。
    pub fn push_fill(&self, r: Result<String, String>) {
        self.fills.lock().unwrap_or_else(|p| p.into_inner()).push_back(r);
    }

    /// 收到过的检查点填写请求（messages）。
    pub fn fill_requests(&self) -> Vec<Vec<Value>> {
        self.fill_requests.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// 模拟「当前模型」：之后每一步都按它算预算、决定轮内思考回传。
    pub fn set_profile(&self, p: Option<StepProfile>) {
        *self.profile.lock().unwrap_or_else(|p| p.into_inner()) = p;
    }

    pub fn with_fallback(mut self, s: Script) -> Self {
        self.fallback = Some(s);
        self
    }

    pub fn push(&self, s: Script) {
        self.queue.lock().unwrap_or_else(|p| p.into_inner()).push_back(s);
    }

    /// 到目前为止收到的全部请求。
    pub fn requests(&self) -> Vec<LlmRequest> {
        self.requests.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    pub fn calls(&self) -> usize {
        self.requests.lock().unwrap_or_else(|p| p.into_inner()).len()
    }
}

impl LlmBackend for ScriptedLlm {
    fn step_profile(&self) -> Option<StepProfile> {
        self.profile.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn checkpoint_fill<'a>(&'a self, messages: Vec<Value>, _max_tokens: u32) -> BoxFuture<'a, Result<String, String>> {
        self.fill_requests.lock().unwrap_or_else(|p| p.into_inner()).push(messages);
        let r = self.fills.lock().unwrap_or_else(|p| p.into_inner()).pop_front().unwrap_or_else(|| Err("llm-unavailable".to_string()));
        Box::pin(async move { r })
    }

    fn chat<'a>(
        &'a self,
        req: &'a LlmRequest,
        on_delta: &'a mut (dyn FnMut(LlmDelta) + Send),
        cancel: &'a CancellationToken,
    ) -> BoxFuture<'a, Result<LlmReply, LlmFailure>> {
        Box::pin(async move {
            self.requests.lock().unwrap_or_else(|p| p.into_inner()).push(req.clone());
            let step = self.queue.lock().unwrap_or_else(|p| p.into_inner()).pop_front();
            let step = step.or_else(|| self.fallback.clone()).unwrap_or_else(|| Script::text("（脚本用完了）"));
            let (reply, delay_ms, chunks) = match step {
                Script::Fail(f) => return Err(f),
                Script::Hang => {
                    cancel.cancelled().await;
                    return Err(LlmFailure::Cancelled);
                }
                Script::Reply { reply, delay_ms } => {
                    let chunks = if reply.reasoning.is_empty() { vec![] } else { vec![reply.reasoning.clone()] };
                    (reply, delay_ms, chunks)
                }
                Script::ReasoningChunks { chunks, mut reply } => {
                    if reply.reasoning.is_empty() {
                        reply.reasoning = chunks.concat();
                    }
                    (reply, 0, chunks)
                }
            };
            // 思考逐块推，每块前看一次取消（被过程熔断掐断时后面的块不再推）
            for c in chunks {
                if cancel.is_cancelled() {
                    return Err(LlmFailure::Cancelled);
                }
                on_delta(LlmDelta::Reasoning(c));
            }
            // 文本分两块推出来，模拟流式
            let chars: Vec<char> = reply.text.chars().collect();
            let mid = chars.len() / 2;
            for part in [&chars[..mid], &chars[mid..]] {
                if part.is_empty() {
                    continue;
                }
                if delay_ms > 0 {
                    tokio::select! {
                        _ = cancel.cancelled() => return Err(LlmFailure::Cancelled),
                        _ = tokio::time::sleep(Duration::from_millis(delay_ms / 2)) => {}
                    }
                }
                on_delta(LlmDelta::Text(part.iter().collect()));
            }
            if cancel.is_cancelled() {
                return Err(LlmFailure::Cancelled);
            }
            Ok(reply)
        })
    }
}
