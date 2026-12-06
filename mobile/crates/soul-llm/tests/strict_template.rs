//! 严格聊天模板兜底（DESIGN.md §2.11；对照仓库 `v20-harness-tail.test.mjs` 第 15 条）。

mod mock;

use mock::*;
use serde_json::{Value, json};
use soul_llm::body::{ChatRequest, TailMode};
use soul_llm::http::Timeouts;
use soul_llm::{CallOpts, LlmError};
use tokio_util::sync::CancellationToken;

const TAIL: &str = "<runtime_tail>现在：2026-12-06 10:00</runtime_tail>";
const REJECT: &str = r#"{"object":"error","type":"BadRequestError","message":"After the optional system message, conversation roles must alternate user/assistant/user/assistant/..."}"#;

fn after_tools() -> ChatRequest {
    ChatRequest {
        messages: vec![
            json!({"role": "system", "content": "S"}),
            json!({"role": "user", "content": "查一下"}),
            json!({"role": "assistant", "content": null, "tool_calls": [{"id": "c2", "type": "function", "function": {"name": "grep", "arguments": "{}"}}]}),
            json!({"role": "tool", "tool_call_id": "c2", "content": "{\"hits\":2}"}),
        ],
        tools: vec![json!({"type": "function", "function": {"name": "grep", "parameters": {"type": "object"}}})],
        tail: Some(TAIL.into()),
    }
}

/// 最后一条是 user、前一条是 tool 就拒（严格模板的行为）。
fn strict_server(req: &Captured) -> Option<Reply> {
    let j = req.json();
    let msgs = j["messages"].as_array().cloned().unwrap_or_default();
    let n = msgs.len();
    if n >= 2 && msgs[n - 1]["role"] == "user" && msgs[n - 2]["role"] == "tool" {
        return Some(Reply::Status { status: 400, content_type: "application/json", body: REJECT.as_bytes().to_vec(), extra: vec![] });
    }
    None
}

fn msgs(b: &Value) -> Vec<Value> {
    b["messages"].as_array().cloned().unwrap_or_default()
}

#[tokio::test]
async fn remembered_per_base_model() {
    let keys = MapKeys::with(&[("keystore:deepseek-official", "mock-k")]);
    let cancel = CancellationToken::new();

    // ① 被拒一次 → 并进工具结果重发 → 成功并按「地址 + 模型」记住
    let srv = start(|req, _| strict_server(req).unwrap_or_else(|| sse_text(&["好的"]))).await;
    let cli = client(&srv.url, "deepseek-official", "mistral-small", true, keys.clone(), Timeouts::default());
    let out = cli.chat_retry(&after_tools(), &CallOpts::default(), &mut |_| {}, &cancel, 3).await.unwrap();
    assert_eq!(out.text, "好的");
    let b = srv.bodies();
    assert_eq!(b.len(), 2, "被拒一次 + 并进工具结果重发一次");
    let (rejected, fixed) = (msgs(&b[0]), msgs(&b[1]));
    assert_eq!(rejected.last().unwrap()["role"], "user", "第一次照常是独立一条 user");
    let last = fixed.last().unwrap();
    assert_eq!((last["role"].as_str(), last["tool_call_id"].as_str()), (Some("tool"), Some("c2")), "重发时工具结果之后不再多接一条 user");
    assert_eq!(last["content"], format!("{{\"hits\":2}}\n\n{TAIL}"), "包尾接在工具结果原文之后");
    assert_eq!(fixed[..fixed.len() - 1], rejected[..rejected.len() - 2], "包尾之前的正文逐条不变");
    assert!(b[1].get("stream_options").is_some(), "只挪包尾，扩展字段不动");

    // 记住了：同一地址 + 模型的下一次请求直接并，不再先吃一次 400
    let out2 = cli.chat_retry(&after_tools(), &CallOpts::default(), &mut |_| {}, &cancel, 3).await.unwrap();
    assert_eq!((out2.text.as_str(), srv.count()), ("好的", 3));
    let prof = cli.resolve_profile(&CallOpts::default()).unwrap();
    let direct = cli.build_body(&after_tools(), &prof);
    let meta = direct.tail.unwrap();
    let TailMode::MergedTool { offset } = meta.mode else { panic!("应直接并进工具结果：{meta:?}") };
    assert_eq!(meta.wire_index, after_tools().messages.len() - 1);
    assert_eq!(&direct.body["messages"][meta.wire_index]["content"].as_str().unwrap()[offset..], TAIL, "按记下的起点切出来的就是包尾");
    // 不受影响的：没有包尾的请求、正文末是 user 的请求、别的模型
    let no_tail = ChatRequest { tail: None, ..after_tools() };
    assert!(!cli.build_body(&no_tail, &prof).body.to_string().contains("runtime_tail"));
    let at_user = ChatRequest { messages: vec![json!({"role": "user", "content": "问"})], tools: vec![], tail: Some(TAIL.into()) };
    assert_eq!(cli.build_body(&at_user, &prof).tail.unwrap().mode, TailMode::MergedText { offset: "问\n\n".len() });
    let other_model = cli.resolve_profile(&CallOpts { model: Some("other-model".into()), ..Default::default() }).unwrap();
    assert_eq!(cli.build_body(&after_tools(), &other_model).tail.unwrap().mode, TailMode::Message, "记忆按地址 + 模型分开");

    // ② 不是角色顺序的报错：不挪包尾，照旧走降级与报错
    let srv2 = start(|_, _| json_reply(400, json!({"error": {"message": "model not found"}}))).await;
    let cli = client(&srv2.url, "deepseek-official", "mistral-small", true, keys.clone(), Timeouts::default());
    let err = cli.chat_retry(&after_tools(), &CallOpts::default(), &mut |_| {}, &cancel, 3).await.unwrap_err();
    assert!(matches!(&err, LlmError::Http { status: 400, excerpt } if excerpt.contains("model not found")), "{err}");
    assert_eq!(srv2.count(), 2, "原样一次 + 去掉扩展字段一次；400 不重试");
    for b in srv2.bodies() {
        assert_eq!(msgs(&b).last().unwrap()["role"], "user", "包尾位置不动");
    }

    // ③ 并进工具结果也没用（还是被拒）：不记住，下一次照常发独立的包尾
    let srv3 = start(|_, _| Reply::Status { status: 400, content_type: "application/json", body: REJECT.as_bytes().to_vec(), extra: vec![] }).await;
    let cli = client(&srv3.url, "deepseek-official", "gemma", true, keys, Timeouts::default());
    assert!(matches!(cli.chat_retry(&after_tools(), &CallOpts::default(), &mut |_| {}, &cancel, 3).await, Err(LlmError::Http { status: 400, .. })));
    assert_eq!(msgs(&srv3.bodies()[1]).last().unwrap()["role"], "tool", "确实并进工具结果试过一次");
    let prof = cli.resolve_profile(&CallOpts::default()).unwrap();
    assert_eq!(cli.build_body(&after_tools(), &prof).tail.unwrap().mode, TailMode::Message, "没成功就不记住");
}
