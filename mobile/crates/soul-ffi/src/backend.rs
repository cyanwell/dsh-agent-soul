//! 用 soul-llm 实现 soul-core 的 `LlmBackend`（只做类型与错误映射）。
//!
//! - 重试走 `chat_retry`（3 次，同仓库 `loop.mjs` 的 `chatRetry(…, 3, …)`）：只重试发出前的网络失败、429 和 5xx；
//! - **发出后结果不明**（等响应超时、连接重置、响应读到一半断开）→ `Unconfirmed`，不重试；
//!   响应收到了却解析不了（`Decode`）同样当作结果不明：服务商很可能已经处理并计费，重发会重复。

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use soul_core::agent::{LlmBackend, LlmDelta, LlmFailure, LlmReply, LlmRequest, LlmUsage, ToolCallReq};
use soul_llm::body::ChatRequest;
use soul_llm::error::safe_error_text;
use soul_llm::sse::Delta;
use soul_llm::{CallOpts, LlmError};
use tokio_util::sync::CancellationToken;

use crate::providers::Llm;

pub const CHAT_TRIES: u32 = 3;

tokio::task_local! {
    /// 当前这次回合（或手动换气）属于哪个会话：会话级模型按它取（FFI 17）。
    /// `LlmBackend` 的接口不带会话 id，所以由开回合的地方用 [`in_session`] 圈出作用域。
    static TURN_SESSION: String;
}

/// 在某个会话的作用域里跑 `f`：期间每一步的请求、窗口和检查点填写都按这个会话的模型（会话级模型 > 全局）。
pub(crate) async fn in_session<F: Future>(sid: String, f: F) -> F::Output {
    TURN_SESSION.scope(sid, f).await
}

/// 作用域里的会话；不在任何会话作用域里（如体检、心跳裁判）是 None，跟随全局模型。
fn turn_session() -> Option<String> {
    TURN_SESSION.try_with(Clone::clone).ok()
}

pub struct SoulLlm {
    pub llm: Arc<Llm>,
}

pub fn map_failure(e: LlmError) -> LlmFailure {
    match e {
        LlmError::Cancelled => LlmFailure::Cancelled,
        e if e.unconfirmed() => LlmFailure::Unconfirmed { detail: safe_error_text(&e.to_string()) },
        LlmError::Decode(d) => LlmFailure::Unconfirmed { detail: safe_error_text(&format!("响应收到了但解析不了：{d}")) },
        LlmError::Http { status, excerpt } => LlmFailure::Failed { code: format!("HTTP_{status}"), detail: safe_error_text(&excerpt) },
        other => LlmFailure::Failed { code: other.code().to_string(), detail: safe_error_text(&other.to_string()) },
    }
}

fn usage(u: soul_llm::usage::Usage) -> LlmUsage {
    LlmUsage {
        prompt_tokens: u.input_tokens.unwrap_or(0),
        completion_tokens: u.output_tokens.unwrap_or(0),
        cached_tokens: u.cache_read_tokens,
        reasoning_tokens: u.reasoning_tokens.unwrap_or(0),
        cache_write_tokens: u.cache_write_tokens,
        cache_miss_tokens: u.cache_miss_tokens.unwrap_or(0),
    }
}

impl LlmBackend for SoulLlm {
    /// 每一步按当前选中的模型算预算（FFI 8）；会话设了自己的模型就按它（FFI 17）。
    fn step_profile(&self) -> Option<soul_core::agent::StepProfile> {
        Some(self.llm.step_profile_for(turn_session().as_deref()))
    }

    /// 检查点模型填写（FFI 10）：同电脑端 fillTimelineWithModel 的调用参数——温度 0.1、关思考、不带工具，
    /// 只发一次（不重试：失败就退回规则版）。用户取消回合不会打断它，只有压缩那边的硬超时会。
    fn checkpoint_fill<'a>(&'a self, messages: Vec<serde_json::Value>, max_tokens: u32) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        Box::pin(async move {
            let req = ChatRequest { messages, tools: vec![], tail: None };
            let base = self.llm.session_call_opts(turn_session().as_deref());
            let opts = CallOpts { reasoning_effort: Some("off".into()), max_tokens: Some(max_tokens), temperature: Some(0.1), ..base };
            let cancel = CancellationToken::new();
            // 用量记账（FFI 17）：发一次记一行
            match crate::usage::chat_logged(&self.llm, &req, &opts, &mut |_| {}, &cancel).await {
                Ok(r) => Ok(r.text.trim().to_string()),
                Err(e) => Err(safe_error_text(&e.to_string()).chars().take(120).collect()),
            }
        })
    }

    fn chat<'a>(
        &'a self,
        req: &'a LlmRequest,
        on_delta: &'a mut (dyn FnMut(LlmDelta) + Send),
        cancel: &'a CancellationToken,
    ) -> Pin<Box<dyn Future<Output = Result<LlmReply, LlmFailure>> + Send + 'a>> {
        Box::pin(async move {
            let creq = ChatRequest { messages: req.messages.clone(), tools: req.tools.clone(), tail: req.tail.clone() };
            let mut cb = |d: Delta| match d {
                Delta::Text(t) => on_delta(LlmDelta::Text(t)),
                Delta::Reasoning(r) => on_delta(LlmDelta::Reasoning(r)),
            };
            // 会话级模型（FFI 17）：按作用域里的会话取；用量记账（FFI 17）：重试策略同 chat_retry，
            // 每一次实际发出的请求各记一行，供应商和模型按这份 opts 解析，会话级模型也记对
            let opts = self.llm.session_call_opts(turn_session().as_deref());
            match crate::usage::chat_retry_logged(&self.llm, &creq, &opts, &mut cb, cancel, CHAT_TRIES).await {
                Ok(r) => Ok(LlmReply {
                    text: r.text,
                    reasoning: r.reasoning,
                    tool_calls: r.tool_calls.into_iter().map(|c| ToolCallReq { id: c.id, name: c.name, args: c.args }).collect(),
                    usage: r.usage.map(usage),
                    thinking: r.thinking,
                }),
                Err(e) => Err(map_failure(e)),
            }
        })
    }
}
