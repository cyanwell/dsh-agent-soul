//! `ask_user`：在 App 里弹窗问用户（DESIGN.md v0.1 §2.10）。回合挂起在 `WaitingUser`，直到用户回答、关掉弹窗或回合被取消。

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::{Tool, ToolCtx, ToolOutput, arg_str};
use crate::agent::io::{AskReply, AskRequest};
use crate::capability::Level;

pub const MAX_OPTIONS: usize = 8;

pub struct AskUser;
impl Tool for AskUser {
    fn name(&self) -> &'static str {
        "ask_user"
    }
    fn description(&self) -> &'static str {
        "向用户提一个问题并等待回答。可以给几个选项；allow_free_text 为 true 时用户也可以自己填。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "question": {"type": "string"},
            "options": {"type": "array", "items": {"type": "string"}},
            "allow_free_text": {"type": "boolean"}
        }, "required": ["question"]})
    }
    fn level(&self) -> Level {
        Level::L1
    }
    fn read_only_ok(&self, _: &Value) -> bool {
        true
    }
    /// 不写东西，但重放会把同一个问题再问一遍：不能重放，也不并发。
    fn effect(&self, _: &Value) -> Option<super::effect::ToolEffect> {
        Some(super::effect::ToolEffect::new(&[super::effect::Effect::Read], false, false))
    }
    fn timeout(&self) -> Option<std::time::Duration> {
        None
    }
    fn run<'a>(&'a self, args: &'a Value, ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput> {
        Box::pin(async move {
            let Some(question) = arg_str(args, "question").map(str::trim).filter(|s| !s.is_empty()) else {
                return ToolOutput::fail("缺少 question");
            };
            let options: Vec<String> = args
                .get("options")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).take(MAX_OPTIONS).collect())
                .unwrap_or_default();
            let allow_free_text = args.get("allow_free_text").and_then(Value::as_bool).unwrap_or(options.is_empty());
            let req = AskRequest {
                ask_id: format!("ask_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]),
                question: question.to_string(),
                options: options.clone(),
                allow_free_text,
            };
            let reply = tokio::select! {
                r = ctx.io.ask_user(req) => r,
                _ = ctx.cancel.cancelled() => return ToolOutput::fail("回合已取消，问题没有得到回答"),
            };
            match reply {
                AskReply::Choice(i) => match options.get(i as usize) {
                    Some(o) => ToolOutput::ok(format!("用户选择了：{o}")),
                    None => ToolOutput::fail(format!("用户的选择超出了选项范围：{i}")),
                },
                AskReply::Text(t) => ToolOutput::ok(format!("用户回答：{t}")),
                AskReply::Dismissed => ToolOutput::ok("用户没有回答（关掉了弹窗）。不要替用户作答。"),
            }
        })
    }
}
