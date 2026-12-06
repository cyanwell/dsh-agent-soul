//! `todo_write` / `todo_read`：每个会话一份待办，存 `sessions/<sid>/todo.json`（原子写）。

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::{Tool, ToolCtx, ToolOutput};
use crate::capability::Level;

pub const TODO_FILE: &str = "todo.json";
pub const MAX_TODOS: usize = 100;
const STATUSES: [&str; 3] = ["pending", "in_progress", "completed"];

fn render(todos: &[Value]) -> String {
    if todos.is_empty() {
        return "（还没有待办）".into();
    }
    todos
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let mark = match t["status"].as_str() {
                Some("completed") => "[x]",
                Some("in_progress") => "[~]",
                _ => "[ ]",
            };
            format!("{}. {mark} {}", i + 1, t["content"].as_str().unwrap_or(""))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn load(ctx: &ToolCtx<'_>) -> Result<Vec<Value>, ToolOutput> {
    let dir = ctx.env.sessions.dir(ctx.session_id).map_err(|e| ToolOutput::fail(e.to_string()))?;
    match std::fs::read_to_string(dir.join(TODO_FILE)) {
        Ok(s) => {
            let v: Value = serde_json::from_str(&s).map_err(|e| ToolOutput::fail(format!("待办文件坏了：{e}")))?;
            Ok(v["todos"].as_array().cloned().unwrap_or_default())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(ToolOutput::fail(format!("读不到待办：{e}"))),
    }
}

pub struct TodoWrite;
impl Tool for TodoWrite {
    fn name(&self) -> &'static str {
        "todo_write"
    }
    fn description(&self) -> &'static str {
        "整体替换这个会话的待办清单。每项 {content, status}，status 是 pending / in_progress / completed。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {"todos": {"type": "array", "items": {"type": "object", "properties": {
            "content": {"type": "string"},
            "status": {"type": "string", "enum": STATUSES}
        }, "required": ["content", "status"]}}}, "required": ["todos"]})
    }
    fn level(&self) -> Level {
        Level::L1
    }
    fn run<'a>(&'a self, args: &'a Value, ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput> {
        Box::pin(async move {
            let Some(list) = args.get("todos").and_then(Value::as_array) else { return ToolOutput::fail("缺少 todos") };
            if list.len() > MAX_TODOS {
                return ToolOutput::fail(format!("待办最多 {MAX_TODOS} 项"));
            }
            let mut todos = Vec::new();
            for (i, t) in list.iter().enumerate() {
                let content = t.get("content").and_then(Value::as_str).map(str::trim).unwrap_or("");
                let status = t.get("status").and_then(Value::as_str).unwrap_or("pending");
                if content.is_empty() {
                    return ToolOutput::fail(format!("第 {} 项没有 content", i + 1));
                }
                if !STATUSES.contains(&status) {
                    return ToolOutput::fail(format!("第 {} 项的 status 不认识：{status}", i + 1));
                }
                todos.push(json!({"content": content, "status": status}));
            }
            let dir = match ctx.env.sessions.dir(ctx.session_id) {
                Ok(d) => d,
                Err(e) => return ToolOutput::fail(e.to_string()),
            };
            let body = json!({"updatedAt": crate::clock::now_local_iso(), "todos": todos});
            match crate::fsx::atomic_write(&dir.join(TODO_FILE), serde_json::to_string_pretty(&body).unwrap_or_default().as_bytes()) {
                Ok(()) => ToolOutput::ok(render(&todos)),
                Err(e) => ToolOutput::fail(format!("写不进待办：{e}")),
            }
        })
    }
}

pub struct TodoRead;
impl Tool for TodoRead {
    fn name(&self) -> &'static str {
        "todo_read"
    }
    fn description(&self) -> &'static str {
        "读这个会话的待办清单。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {}})
    }
    fn level(&self) -> Level {
        Level::L1
    }
    fn parallel_safe(&self, _: &Value) -> bool {
        true
    }
    fn read_only_ok(&self, _: &Value) -> bool {
        true
    }
    fn run<'a>(&'a self, _args: &'a Value, ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput> {
        Box::pin(async move {
            match load(ctx) {
                Ok(t) => ToolOutput::ok(render(&t)),
                Err(e) => e,
            }
        })
    }
}
