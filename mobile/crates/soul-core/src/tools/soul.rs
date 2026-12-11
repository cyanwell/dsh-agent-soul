//! 灵魂自省类工具：`soul_ledger`（只读）、`soul_ledger_append`（唯一能写账本的工具）、`soul_health`（快检）。
//!
//! - `soul_ledger` 的写动作永远拒绝（仓库 `write-manifest.mjs:86-89`）；
//! - `soul_ledger_append` 登记 L2；写 promise 往严里调到 L3：必须经过审批票据（人在界面上批准）才算人签，
//!   否则账本闸门报 `PROMISE_HUMAN_REQUIRED`。写入者身份是这个会话头里的 `actorUuid`。

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::{Tool, ToolCtx, ToolOutput, arg_str};
use crate::capability::Level;
use crate::ledger::{AppendRequest, LedgerEntry};

const WRITE_ACTIONS: [&str; 5] = ["write", "append", "add", "insert", "create"];

fn action_of(args: &Value) -> String {
    arg_str(args, "action").unwrap_or("list").trim().to_lowercase()
}

fn line(e: &LedgerEntry) -> String {
    let text: String = e.text.chars().take(300).collect();
    let more = if e.text.chars().count() > 300 { "…" } else { "" };
    let imported = if e.is_local() { "" } else { "（导入）" };
    format!("#{} {} [{}] {}{}：{text}{more}", e.row_id, e.t, e.entry_type, e.by, imported)
}

pub struct SoulLedger;
impl Tool for SoulLedger {
    fn name(&self) -> &'static str {
        "soul_ledger"
    }
    fn description(&self) -> &'static str {
        "读账本（只读）。action：list（after_row、limit）、get（row）、search（query、limit）、lead（当前主导）。引用某一行写门牌 墨:<行号>。写账本请用 soul_ledger_append。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "action": {"type": "string", "enum": ["list", "get", "search", "lead"]},
            "after_row": {"type": "integer", "minimum": 0},
            "limit": {"type": "integer", "minimum": 1, "maximum": 50},
            "row": {"type": "integer", "minimum": 1},
            "query": {"type": "string"}
        }})
    }
    fn level(&self) -> Level {
        Level::L1
    }
    fn parallel_safe(&self, args: &Value) -> bool {
        !WRITE_ACTIONS.contains(&action_of(args).as_str())
    }
    fn read_only_ok(&self, args: &Value) -> bool {
        self.parallel_safe(args)
    }
    fn run<'a>(&'a self, args: &'a Value, ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput> {
        Box::pin(async move {
            let action = action_of(args);
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20).clamp(1, 50) as usize;
            let ledger = ctx.env.ledger();
            match action.as_str() {
                a if WRITE_ACTIONS.contains(&a) => ToolOutput::fail("soul_ledger 是只读的；写账本请用 soul_ledger_append"),
                "list" => {
                    let after = args.get("after_row").and_then(Value::as_u64).unwrap_or(0);
                    let page = ledger.page(after, limit);
                    if page.is_empty() {
                        return ToolOutput::ok(format!("（第 {after} 行之后没有了；共 {} 行）", ledger.len()));
                    }
                    ToolOutput::ok(format!("共 {} 行\n{}", ledger.len(), page.iter().map(line).collect::<Vec<_>>().join("\n")))
                }
                "get" => match args.get("row").and_then(Value::as_u64).and_then(|r| ledger.get(r)) {
                    Some(e) => ToolOutput::ok(serde_json::to_string_pretty(e).unwrap_or_default()),
                    None => ToolOutput::fail("没有这一行"),
                },
                "search" => {
                    let Some(q) = arg_str(args, "query").map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()) else {
                        return ToolOutput::fail("缺少 query");
                    };
                    let hits: Vec<String> =
                        ledger.entries().iter().rev().filter(|e| e.text.to_lowercase().contains(&q)).take(limit).map(line).collect();
                    ToolOutput::ok(if hits.is_empty() { "（没有找到）".to_string() } else { hits.join("\n") })
                }
                "lead" => match ledger.current_lead() {
                    Some(e) => ToolOutput::ok(line(e)),
                    None => ToolOutput::ok("（还没有本机 lead）"),
                },
                other => ToolOutput::fail(format!("不认识的 action：{other}")),
            }
        })
    }
}

pub struct SoulLedgerAppend;
impl Tool for SoulLedgerAppend {
    fn name(&self) -> &'static str {
        "soul_ledger_append"
    }
    fn description(&self) -> &'static str {
        "往账本追加一条（只追加，不能改）。type：fact / gain / loss / shelved / persona / lead / promise；ref 写门牌，如 墨:12。写 promise 需要用户在界面上批准。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "type": {"type": "string", "enum": ["fact", "gain", "loss", "shelved", "persona", "lead", "promise"]},
            "text": {"type": "string"},
            "ref": {"type": "string"},
            "feel": {"type": "string"},
            "audience": {"type": "string"},
            "scene": {"type": "string"}
        }, "required": ["type", "text"]})
    }
    fn level(&self) -> Level {
        Level::L2
    }
    fn call_level(&self, args: &Value) -> Level {
        if arg_str(args, "type").map(str::trim) == Some("promise") { Level::L3 } else { Level::L1 }
    }
    fn run<'a>(&'a self, args: &'a Value, ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput> {
        Box::pin(async move {
            let entry_type = arg_str(args, "type").unwrap_or("").trim().to_string();
            let actor = match ctx.env.sessions.actor_uuid(ctx.session_id) {
                Ok(a) => a,
                Err(e) => return ToolOutput::fail(format!("找不到这个会话的写入者身份：{e}")),
            };
            // 人签只来自审批票据；没有票据，promise 由账本闸门拦下
            let signed = ctx.approved && entry_type == "promise";
            let req = AppendRequest {
                entry_type: entry_type.clone(),
                text: arg_str(args, "text").unwrap_or("").to_string(),
                session_id: Some(actor),
                reference: arg_str(args, "ref").map(str::to_string),
                feel: arg_str(args, "feel").map(str::to_string),
                by_user: signed,
                allow_promise: signed,
                delegated: false,
                audience: arg_str(args, "audience").map(str::to_string),
                scene: arg_str(args, "scene").map(str::to_string),
                ..Default::default()
            };
            let result = ctx.env.ledger().append(req);
            match result {
                Ok(e) => ToolOutput::ok(format!("已写入账本第 {} 行（{}，门牌 墨:{}）", e.row_id, e.entry_type, e.row_id)),
                Err(e) => ToolOutput::fail(format!("{}：{}", e.code, e.message)),
            }
        })
    }
}

pub struct SoulHealth;
impl Tool for SoulHealth {
    fn name(&self) -> &'static str {
        "soul_health"
    }
    fn description(&self) -> &'static str {
        "跑一遍快检，返回整体结论和不正常的项。"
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
            use crate::doctor::{self, Status};
            let ledger = ctx.env.ledger();
            let mut dctx = doctor::Context::new(&ctx.env.paths, Some(&ledger));
            if ctx.env.whole_read_only {
                dctx = dctx.read_only();
            }
            let r = doctor::run(&dctx, doctor::Mode::Fast);
            let name = |s: Status| match s {
                Status::Ok => "ok",
                Status::Warn => "warn",
                Status::Error => "error",
                Status::Pending => "pending",
                Status::Info => "info",
            };
            let mut out = vec![format!(
                "整体：{}（ok {} / warn {} / error {} / pending {} / info {}）",
                name(r.overall),
                r.counts.ok,
                r.counts.warn,
                r.counts.error,
                r.counts.pending,
                r.counts.info
            )];
            for c in r.checks.iter().filter(|c| matches!(c.status, Status::Warn | Status::Error)) {
                out.push(format!("- [{}] {}：{}", name(c.status), c.label, c.detail));
            }
            ToolOutput::ok(out.join("\n"))
        })
    }
}
