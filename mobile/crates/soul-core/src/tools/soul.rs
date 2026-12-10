//! 灵魂自省类工具：`soul_ledger`（只读）、`soul_ledger_append`（唯一能写账本的工具）、`soul_health`（快检）。
//!
//! - `soul_ledger` 的写动作永远拒绝（仓库 `write-manifest.mjs:86-89`；电脑端 `mcp-tools.mjs` 的 `runLedger`
//!   回 `LEDGER_AUTH_REQUIRED`）；
//! - `soul_ledger_append` 登记 L2；写 promise 往严里调到 L3：必须经过审批票据（人在界面上批准）才算人签，
//!   否则账本闸门报 `PROMISE_HUMAN_REQUIRED`。写入者身份是这个会话头里的 `actorUuid`。
//!
//! `soul_ledger` 对照电脑端（`mcp-tools.mjs:543` 定义、`runLedger` 处理，动作只有 list / stats / write）：
//! - `stats` 的输出照电脑端：总条数（本机 / 导入）、按类型计数（计数为 0 的类型不列）、当前主导、最早 · 最近；
//! - 手机端偏离：
//!   - 多 get / search / lead 三个读动作（早先就有）；
//!   - `list` 按行号升序、配 `after_row` 翻页，每页最多 50（电脑端是最新的在前、不设上限）；行的格式也沿用手机端；
//!   - `type` 可以给多个（逗号 / 顿号 / 空白分隔的字符串，或字符串数组）；不认识的类型直接报错（电脑端是静默返回空）；
//!   - `stats` 的「当前主导」多给门牌 `墨:<行号>` 和写入时刻；只认本机 lead，导入的历史 lead 不参与（同 v8 口径）；
//!     有导入行时多一行「来自几个导入批次」，账本只读时多一行原因；
//!   - 写动作和不认识的动作回纯文本 `LEDGER_AUTH_REQUIRED：…` / `INVALID_ACTION：…`（电脑端回 JSON）。

use std::collections::BTreeSet;

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::{Tool, ToolCtx, ToolOutput, arg_str};
use crate::capability::Level;
use crate::ledger::{AppendRequest, Ledger, LedgerEntry, TYPES};

const WRITE_ACTIONS: [&str; 5] = ["write", "append", "add", "insert", "create"];
const READ_ACTIONS: [&str; 5] = ["list", "stats", "get", "search", "lead"];

fn action_of(args: &Value) -> String {
    arg_str(args, "action").unwrap_or("list").trim().to_lowercase()
}

fn line(e: &LedgerEntry) -> String {
    let text: String = e.text.chars().take(300).collect();
    let more = if e.text.chars().count() > 300 { "…" } else { "" };
    let imported = if e.is_local() { "" } else { "（导入）" };
    format!("#{} {} [{}] {}{}：{text}{more}", e.row_id, e.t, e.entry_type, e.by, imported)
}

/// 类型的中文名（电脑端 `organs/ledger.mjs` 的 `LABEL`）。
fn label(t: &str) -> &str {
    match t {
        "lead" => "主导",
        "promise" => "承诺",
        "fact" => "事实",
        "shelved" => "搁置",
        "gain" => "得",
        "loss" => "失",
        "persona" => "人格",
        "container" => "容器",
        other => other,
    }
}

/// `type` 参数：字符串（逗号、顿号、空白分隔都认）或字符串数组。返回去重后的类型表，空表示不过滤。
fn types_of(args: &Value) -> Result<Vec<String>, String> {
    let raw: Vec<String> = match args.get("type") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::String(s)) => s.split(|c: char| c == ',' || c == '，' || c == '、' || c.is_whitespace()).map(str::to_string).collect(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| v.as_str().map(str::to_string).ok_or_else(|| "type 数组里只能放字符串".to_string()))
            .collect::<Result<_, _>>()?,
        Some(_) => return Err("type 要是字符串或字符串数组".into()),
    };
    let mut out: Vec<String> = Vec::new();
    for t in raw.iter().map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()) {
        if !TYPES.contains(&t.as_str()) {
            return Err(format!("不认识的类型：{t}（只认 {}）", TYPES.join(" / ")));
        }
        if !out.contains(&t) {
            out.push(t);
        }
    }
    Ok(out)
}

/// `stats`：输出照电脑端 `runLedger` 的 stats 分支（`共 N 条（本机 / 导入）`、按类型计数、当前主导、最早 · 最近）。
fn stats_text(ledger: &Ledger) -> String {
    let entries = ledger.entries();
    let local = entries.iter().filter(|e| e.is_local()).count();
    let imported = entries.len() - local;
    let mut by_type = [0usize; TYPES.len()];
    for e in entries {
        if let Some(i) = TYPES.iter().position(|t| *t == e.entry_type) {
            by_type[i] += 1;
        }
    }
    let mut lines = vec![
        "账本《墨》（手机本机 ledger/02-墨）".to_string(),
        String::new(),
        format!("共 {} 条（本机 {local} / 导入 {imported}）", entries.len()),
    ];
    for (t, n) in TYPES.iter().zip(by_type) {
        if n > 0 {
            lines.push(format!("  {:<4} {n}", label(t)));
        }
    }
    if imported > 0 {
        let batches: BTreeSet<u64> = entries.iter().filter_map(|e| e.import_batch_id).collect();
        lines.push(format!("  导入行来自 {} 个导入批次", batches.len()));
    }
    lines.push(String::new());
    lines.push(match ledger.current_lead() {
        Some(e) => format!("当前主导：{}（墨:{}，{}）", e.by, e.row_id, e.t),
        None => {
            let old_leads = entries.iter().filter(|e| e.entry_type == "lead").count();
            if old_leads > 0 {
                format!("当前主导：（还没有本机 lead；导入的 {old_leads} 条历史 lead 不参与）")
            } else {
                "当前主导：（还没有人写过 lead）".to_string()
            }
        }
    });
    if let (Some(first), Some(last)) = (entries.first(), entries.last()) {
        let t = |s: &str| if s.trim().is_empty() { "（无时间）".to_string() } else { s.to_string() };
        lines.push(format!("最早 {} · 最近 {}", t(&first.t), t(&last.t)));
    }
    if let Some(why) = ledger.read_only() {
        lines.push(format!("账本只读：{why}"));
    }
    lines.join("\n")
}

pub struct SoulLedger;
impl Tool for SoulLedger {
    fn name(&self) -> &'static str {
        "soul_ledger"
    }
    fn description(&self) -> &'static str {
        "读账本（只读）。action：list（after_row、limit、type：按类型过滤，可多个，用逗号分隔，如 fact,gain）、stats（总条数、本机 / 导入、按类型计数、当前主导、最早 · 最近）、get（row）、search（query、limit）、lead（当前主导）。引用某一行写门牌 墨:<行号>。写账本请用 soul_ledger_append。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "action": {"type": "string", "enum": READ_ACTIONS, "description": "默认 list；全是只读动作"},
            "type": {"type": "string", "description": "仅 list：按类型过滤，可多个，用逗号分隔。类型：lead / promise / fact / shelved / gain / loss / persona / container"},
            "after_row": {"type": "integer", "minimum": 0, "description": "仅 list：从这一行之后列（翻页）"},
            "limit": {"type": "integer", "minimum": 1, "maximum": 50, "description": "list / search 返回几条（默认 20）"},
            "row": {"type": "integer", "minimum": 1, "description": "仅 get：行号"},
            "query": {"type": "string", "description": "仅 search：关键词"}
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
                a if WRITE_ACTIONS.contains(&a) => {
                    ToolOutput::fail("LEDGER_AUTH_REQUIRED：soul_ledger 是只读的，写动作一律拒绝；写账本请用 soul_ledger_append")
                }
                "list" => {
                    let after = args.get("after_row").and_then(Value::as_u64).unwrap_or(0);
                    let types = match types_of(args) {
                        Ok(t) => t,
                        Err(why) => return ToolOutput::fail(why),
                    };
                    if types.is_empty() {
                        let page = ledger.page(after, limit);
                        if page.is_empty() {
                            return ToolOutput::ok(format!("（第 {after} 行之后没有了；共 {} 行）", ledger.len()));
                        }
                        return ToolOutput::ok(format!("共 {} 行\n{}", ledger.len(), page.iter().map(line).collect::<Vec<_>>().join("\n")));
                    }
                    let wanted = |e: &&LedgerEntry| types.contains(&e.entry_type);
                    let matched = ledger.entries().iter().filter(wanted).count();
                    let hits: Vec<String> = ledger.entries().iter().filter(wanted).filter(|e| e.row_id > after).take(limit).map(line).collect();
                    let names = types.join(" / ");
                    if hits.is_empty() {
                        return ToolOutput::ok(format!("（第 {after} 行之后没有 {names} 类型的记录；共 {} 行，其中 {names} 共 {matched} 行）", ledger.len()));
                    }
                    ToolOutput::ok(format!("共 {} 行，其中 {names} 共 {matched} 行\n{}", ledger.len(), hits.join("\n")))
                }
                "stats" => ToolOutput::ok(stats_text(&ledger)),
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
                other => ToolOutput::fail(format!("INVALID_ACTION：不认识的 action：{other}（只认 {}）", READ_ACTIONS.join(" / "))),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::io::NullIo;
    use crate::agent::tail::NoteSink;
    use crate::tools::ToolEnv;
    use crate::tools::files::tests::env;
    use tokio_util::sync::CancellationToken;

    const ACTOR: &str = "11111111-1111-4111-8111-111111111111";

    async fn ledger_call(env: &ToolEnv, args: Value) -> ToolOutput {
        let (io, notes, cancel) = (NullIo, NoteSink::default(), CancellationToken::new());
        let ctx = ToolCtx { session_id: "s_0123456789abcdef", call_id: "c", env, io: &io, notes: &notes, cancel: &cancel, approved: false };
        SoulLedger.run(&args, &ctx).await
    }

    /// 本机写一行（lead 带门牌）；返回行号。
    fn add(env: &ToolEnv, ty: &str, text: &str, t: &str) -> u64 {
        let req = AppendRequest {
            entry_type: ty.into(),
            text: text.into(),
            session_id: Some(ACTOR.into()),
            reference: if ty == "lead" { Some("墨:1".to_string()) } else { None },
            t: Some(t.into()),
            ..Default::default()
        };
        env.ledger().append(req).unwrap().row_id
    }

    /// 列表正文（去掉第一行的总数）。
    fn body(r: &ToolOutput) -> Vec<String> {
        assert!(r.ok, "{r:?}");
        r.content.lines().skip(1).map(str::to_string).collect()
    }

    /// stats：空账本、只有导入行、本机加导入；计数为 0 的类型不列；当前主导带门牌、只认本机 lead；最早 · 最近按行序。
    #[tokio::test]
    async fn stats_counts_local_imported_lead_and_span() {
        let (_d, env) = env();
        let r = ledger_call(&env, json!({"action": "stats"})).await;
        assert!(r.ok, "{r:?}");
        assert!(r.content.contains("共 0 条（本机 0 / 导入 0）"), "{}", r.content);
        assert!(r.content.contains("当前主导：（还没有人写过 lead）") && !r.content.contains("最早"), "{}", r.content);

        let old = concat!(
            r#"{"type":"fact","text":"旧事","t":"2025-01-01T08:00:00+08:00","by":"abcdabcd"}"#,
            "\n",
            r#"{"type":"lead","text":"第 1 代主导（旧）","t":"2025-01-02T08:00:00+08:00","by":"abcdabcd","ref":"墨:1"}"#,
            "\n"
        );
        env.ledger().import_legacy_jsonl("old/02-墨.jsonl", old.as_bytes(), "test").unwrap();
        let c = ledger_call(&env, json!({"action": "stats"})).await.content;
        assert!(c.contains("共 2 条（本机 0 / 导入 2）") && c.contains("导入行来自 1 个导入批次"), "{c}");
        assert!(c.contains("还没有本机 lead；导入的 1 条历史 lead 不参与"), "{c}");

        add(&env, "fact", "事实一", "2026-12-01T09:00:00+08:00");
        add(&env, "gain", "得一", "2026-12-02T09:00:00+08:00");
        let lead = add(&env, "lead", "第 2 代主导", "2026-12-03T09:00:00+08:00");
        let c = ledger_call(&env, json!({"action": "stats"})).await.content;
        assert!(c.contains("共 5 条（本机 3 / 导入 2）"), "{c}");
        assert!(c.contains("  主导   2\n") && c.contains("  事实   2\n") && c.contains("  得    1\n"), "{c}");
        assert!(!c.contains("承诺") && !c.contains("搁置"), "计数为 0 的类型不列：{c}");
        assert!(c.contains(&format!("当前主导：11111111（墨:{lead}，2026-12-03T09:00:00+08:00）")), "{c}");
        assert!(c.contains("最早 2025-01-01T08:00:00+08:00 · 最近 2026-12-03T09:00:00+08:00"), "{c}");
        // action 大小写、空白不计较；stats 不看 type
        let r = ledger_call(&env, json!({"action": " STATS ", "type": "nope"})).await;
        assert!(r.ok && r.content.contains("共 5 条"), "{r:?}");
    }

    /// list 按类型过滤：单个、多个（逗号字符串 / 数组）、与 after_row / limit 叠加、过滤后为空、不认识的类型报错。
    #[tokio::test]
    async fn list_filters_by_one_or_more_types() {
        let (_d, env) = env();
        let t = "2026-12-01T09:00:00+08:00";
        let f1 = add(&env, "fact", "事实一", t);
        add(&env, "gain", "得一", t);
        let f2 = add(&env, "fact", "事实二", t);
        add(&env, "loss", "失一", t);

        let r = ledger_call(&env, json!({"action": "list", "type": "fact"})).await;
        assert!(r.content.starts_with("共 4 行，其中 fact 共 2 行\n"), "{}", r.content);
        let rows = body(&r);
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert!(rows[0].starts_with(&format!("#{f1} ")) && rows[1].starts_with(&format!("#{f2} ")), "{rows:?}");
        assert!(rows.iter().all(|l| l.contains("[fact]")));

        // 多个：逗号分隔（大小写、空白不计较）、数组（重复的去掉）都认；action 缺省就是 list
        let rows = body(&ledger_call(&env, json!({"type": "fact, GAIN"})).await);
        assert_eq!(rows.len(), 3, "{rows:?}");
        assert!(rows.iter().all(|l| l.contains("[fact]") || l.contains("[gain]")));
        let r = ledger_call(&env, json!({"type": ["loss", "gain", "loss"]})).await;
        assert!(r.content.starts_with("共 4 行，其中 loss / gain 共 2 行\n"), "{}", r.content);
        assert!(body(&r).iter().all(|l| l.contains("[loss]") || l.contains("[gain]")));

        // 与 after_row、limit 叠加
        let rows = body(&ledger_call(&env, json!({"type": "fact", "after_row": f1})).await);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert!(rows[0].starts_with(&format!("#{f2} ")));
        let rows = body(&ledger_call(&env, json!({"type": "fact,gain,loss", "limit": 1})).await);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert!(rows[0].starts_with(&format!("#{f1} ")));

        // 过滤后为空：正常返回、说清楚
        let r = ledger_call(&env, json!({"type": "promise"})).await;
        assert!(r.ok && r.content.contains("没有 promise 类型的记录"), "{r:?}");
        let r = ledger_call(&env, json!({"type": "fact", "after_row": f2})).await;
        assert!(r.ok && r.content.contains("没有 fact 类型的记录") && r.content.contains("fact 共 2 行"), "{r:?}");

        // 不认识的类型、type 不是字符串：失败
        let r = ledger_call(&env, json!({"type": "fact,nope"})).await;
        assert!(!r.ok && r.content.contains("nope"), "{r:?}");
        assert!(!ledger_call(&env, json!({"type": 3})).await.ok);
        assert!(!ledger_call(&env, json!({"type": ["fact", 1]})).await.ok);

        // 空白当不过滤；不带 type 照旧
        assert_eq!(body(&ledger_call(&env, json!({"type": " "})).await).len(), 4);
        let r = ledger_call(&env, json!({"action": "list"})).await;
        assert!(r.content.starts_with("共 4 行\n"), "{}", r.content);
        assert_eq!(body(&r).len(), 4);
    }

    /// 写动作一律拒绝、一行都不写；写动作不可并发、整体只读时不可用；读动作都可以。
    #[tokio::test]
    async fn write_actions_rejected_and_nothing_written() {
        let (_d, env) = env();
        add(&env, "fact", "事实一", "2026-12-01T09:00:00+08:00");
        for a in ["write", "append", "add", "insert", "create", " Write "] {
            let args = json!({"action": a, "type": "fact", "text": "偷偷写一行"});
            let r = ledger_call(&env, args.clone()).await;
            assert!(!r.ok && r.content.starts_with("LEDGER_AUTH_REQUIRED"), "{a}：{r:?}");
            assert!(!SoulLedger.parallel_safe(&args) && !SoulLedger.read_only_ok(&args), "{a}");
        }
        assert_eq!(env.ledger().len(), 1, "一行都没写进去");
        for a in READ_ACTIONS {
            let args = json!({"action": a});
            assert!(SoulLedger.parallel_safe(&args) && SoulLedger.read_only_ok(&args), "{a}");
        }
        let r = ledger_call(&env, json!({"action": "drop"})).await;
        assert!(!r.ok && r.content.starts_with("INVALID_ACTION"), "{r:?}");
        assert_eq!(SoulLedger.level(), Level::L1);
    }
}
