//! 门牌回取类工具：`soul_frame`、`soul_echo_open`、`soul_ledger_trace`。
//!
//! 三个工具都走 [`crate::echo::open::open_ptr`]（FFI 的 `echoOpen` 也用它），模型和界面看到的是同一份原文。
//! 都是只读、可并发，整体只读时也能用。
//!
//! - **`soul_frame`**（电脑端 `soul_frame`）：取会话帧原文。收 `session` + `seq`（电脑端的写法），或者一个门牌 `ptr`：
//!   `v4log:<会话>#seq=<n>`、范围门牌 `v4log:<会话>#seq=<起>-<止>`（压缩检查点和时间线给的就是这种，最多 50 帧）、
//!   当前会话的简写 `#seq=<n>`；也认 `墨:<行>` 和 `file:<书房路径>:<行>`。`context` 前后各带几帧（0–20）。
//!   上下文里两处提示（超长工具结果的门牌截断、压缩时间线的「回取」行）叫模型用的就是这个工具。
//! - **`soul_echo_open`**（电脑端同名）：打开 ECHO 门牌。手机端的门牌就是 `v4log:` / `墨:` / `file:` 三种，
//!   电脑端的 `log:`（DSH 原始日志）和 `idx:`（L4 摘要）在手机上没有数据，明确报 `ECHO_NO_SOURCE`，不做尽力而为的解析。
//! - **`soul_ledger_trace`**（电脑端同名）：按行号读账本一条，解析它 `ref` 里的门牌，逐个回取原文和前后文（默认 2，上限 10）。
//!
//! 与电脑端的偏离：
//! - 电脑端 `soul_frame` 回整帧 JSON，带 `toolPtr` 的工具帧从 Domain 5 分卷库水合；手机端工具原文本来就在会话帧里，
//!   不需要水合（`expandToolLog` 照收、不起作用）。回的是按帧类型排好版的正文（[`crate::echo::open::frame_text`]），
//!   单段最多 12000 字、合计 40000 字，被截时提示用 `tool_log_read` 按单帧门牌分页 / grep 读全文——
//!   一次把十几万字塞回上下文，下一轮会被同一个超长截断再截一次；
//! - 电脑端 `soul_frame` 只收 session + seq；手机端另收门牌（含范围门牌），因为手机端自己的提示给的就是门牌；
//! - 门牌畸形、会话不存在都回 `ok: false` 和稳定的 `code`（`INVALID_PTR` / `NOT_FOUND` / `IO`）。

use std::sync::LazyLock;

use futures_util::future::BoxFuture;
use regex::Regex;
use serde_json::{Value, json};

use super::{Tool, ToolCtx, ToolOutput, arg_str};
use crate::capability::Level;
use crate::echo::open::{MAX_CONTEXT, OpenError, Opened, OpenedKind, open_ptr};
use crate::session::frame::is_session_id;

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

fn kind_str(k: &OpenedKind) -> &'static str {
    match k {
        OpenedKind::Frames => "frames",
        OpenedKind::Ledger => "ledger",
        OpenedKind::File => "file",
    }
}

/// 回取结果的 JSON 形状（三个工具共用）。
pub(crate) fn opened_json(o: &Opened) -> Value {
    let segments: Vec<Value> = o.segments.iter().map(|s| json!({"ptr": s.ptr, "label": s.label, "focus": s.focus, "text": s.text})).collect();
    let mut v = json!({
        "ok": true,
        "readonly": true,
        "ptr": o.ptr,
        "kind": kind_str(&o.kind),
        "source": o.source,
        "archived": o.archived,
        "truncated": o.truncated,
        "segments": segments,
    });
    if o.truncated && matches!(o.kind, OpenedKind::Frames) {
        v["hint"] = json!("原文较长、这里截断了：用 tool_log_read 按单帧门牌（如 segments 里 focus=true 那一段的 ptr）分页（mode=slice）或 grep 读全文。");
    }
    v
}

pub(crate) fn open_error_json(e: &OpenError) -> Value {
    let (code, why) = match e {
        OpenError::Invalid(m) => ("INVALID_PTR", m.as_str()),
        OpenError::NotFound(m) => ("NOT_FOUND", m.as_str()),
        OpenError::Io(m) => ("IO", m.as_str()),
    };
    json!({"ok": false, "code": code, "why": why})
}

fn context_arg(args: &Value, key: &str, default: usize, max: usize) -> usize {
    args.get(key)
        .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
        .filter(|f| f.is_finite())
        .map(|f| f.floor().clamp(0.0, max as f64) as usize)
        .unwrap_or(default)
}

fn seq_arg(args: &Value) -> Option<u64> {
    match args.get("seq")? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// 把 `soul_frame` 的参数规整成一个门牌。
fn frame_ptr(args: &Value, current_sid: &str) -> Result<String, String> {
    if let Some(p) = arg_str(args, "ptr").map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(rest) = p.strip_prefix("#seq=") {
            return Ok(format!("v4log:{current_sid}#seq={rest}"));
        }
        return Ok(p.to_string());
    }
    let Some(seq) = seq_arg(args) else { return Err("要么给 ptr（门牌），要么给 session + seq（seq 是非负整数）".into()) };
    let sid = arg_str(args, "session").map(str::trim).filter(|s| !s.is_empty()).unwrap_or(current_sid);
    if !is_session_id(sid) {
        return Err(format!("session 不合法：{sid}（s_ 加 16 位十六进制）"));
    }
    Ok(format!("v4log:{sid}#seq={seq}"))
}

pub struct SoulFrame;
impl Tool for SoulFrame {
    fn name(&self) -> &'static str {
        "soul_frame"
    }
    fn description(&self) -> &'static str {
        "取会话帧原文（只读）。给 session + seq，或给门牌 ptr：v4log:<会话>#seq=<n>、范围门牌 v4log:<会话>#seq=<起>-<止>（压缩检查点、时间线给的就是这种，最多 50 帧）、当前会话简写 #seq=<n>；也认 墨:<行> 和 file:<书房路径>:<行>。context 前后各带几帧（0–20，默认 0）。单段最多 12000 字，被截时用 tool_log_read 按单帧门牌分页或 grep 读全文。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "session": {"type": "string", "description": "会话 id（不给 = 当前会话）"},
            "seq": {"type": "integer", "minimum": 0},
            "ptr": {"type": "string", "description": "门牌：v4log:<会话>#seq=<n> / v4log:<会话>#seq=<起>-<止> / #seq=<n> / 墨:<行> / file:<书房路径>:<行>"},
            "context": {"type": "integer", "minimum": 0, "maximum": MAX_CONTEXT, "description": "前后各带几帧（默认 0）"},
            "expandToolLog": {"type": "boolean", "description": "兼容电脑端：手机端工具原文本来就在帧里，不需要水合"}
        }})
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
    fn run<'a>(&'a self, args: &'a Value, ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput> {
        Box::pin(async move {
            let ptr = match frame_ptr(args, ctx.session_id) {
                Ok(p) => p,
                Err(why) => return ToolOutput::fail(pretty(&json!({"ok": false, "code": "INVALID_INPUT", "why": why}))),
            };
            let context = context_arg(args, "context", 0, MAX_CONTEXT);
            let env = ctx.env;
            let ledger = env.ledger();
            match open_ptr(&env.paths, &env.sessions, &ledger, &ptr, context) {
                Ok(o) => ToolOutput::ok(pretty(&opened_json(&o))),
                Err(e) => ToolOutput::fail(pretty(&open_error_json(&e))),
            }
        })
    }
}

static ECHO_PTR_PREFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(log|idx|echo):").expect("合法正则"));

pub struct SoulEchoOpen;
impl Tool for SoulEchoOpen {
    fn name(&self) -> &'static str {
        "soul_echo_open"
    }
    fn description(&self) -> &'static str {
        "打开 ECHO 门牌（只读）：v4log:<会话>#seq=<n>（或范围 #seq=<起>-<止>）开会话帧，墨:<行> 开账本一行，file:<书房路径>:<行> 开书房一行；context 前后各带几条（默认 0）。电脑端的 log:（DSH 原始日志）和 idx:（摘要）在手机上没有数据，会明确报 ECHO_NO_SOURCE。门牌畸形、找不到都显式报码，不做尽力而为的解析。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "ptr": {"type": "string", "description": "v4log:<会话>#seq=<n> / 墨:<行> / file:<书房路径>:<行>"},
            "context": {"type": "integer", "minimum": 0, "maximum": MAX_CONTEXT}
        }, "required": ["ptr"]})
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
    fn run<'a>(&'a self, args: &'a Value, ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput> {
        Box::pin(async move {
            let Some(ptr) = arg_str(args, "ptr").map(str::trim).filter(|s| !s.is_empty()) else {
                return ToolOutput::fail(pretty(&json!({"ok": false, "code": "INVALID_INPUT", "why": "缺少 ptr"})));
            };
            if ECHO_PTR_PREFIX.is_match(ptr) {
                return ToolOutput::fail(pretty(&json!({
                    "ok": false,
                    "code": "ECHO_NO_SOURCE",
                    "ptr": ptr,
                    "why": "手机端没有这类门牌的数据：log: 是电脑端 DSH 的原始日志，idx: / echo: 是电脑端 ECHO 库里的摘要。手机端会话帧请用 v4log: 门牌（soul_echo_search 的结果里就是）。",
                })));
            }
            let context = context_arg(args, "context", 0, MAX_CONTEXT);
            let env = ctx.env;
            let ledger = env.ledger();
            match open_ptr(&env.paths, &env.sessions, &ledger, ptr, context) {
                Ok(o) => ToolOutput::ok(pretty(&opened_json(&o))),
                Err(e) => ToolOutput::fail(pretty(&open_error_json(&e))),
            }
        })
    }
}

/// `ref` 里能认出的门牌：手机端能回取的三种；账本还允许 `session:<id>`（只到会话、没有帧号），
/// 以及电脑端的 `log:` / `echo:` / `idx:`（手机上没有这些数据，如实报）。
static REF_PTR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(v4log:[A-Za-z0-9._~-]+#seq=\d+(?:-\d+)?|墨:\d+|file:[^\s，,；;）)]+|(?:log|idx|echo|session):[^\s，,；;）)]+)").expect("合法正则")
});

/// 从 `ref` 文本里按出现顺序取门牌（去重）。
pub(crate) fn ref_ptrs(reference: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for m in REF_PTR.find_iter(reference) {
        let p = m.as_str().to_string();
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

pub struct SoulLedgerTrace;
impl Tool for SoulLedgerTrace {
    fn name(&self) -> &'static str {
        "soul_ledger_trace"
    }
    fn description(&self) -> &'static str {
        "账本门牌溯源（只读）：按行号读账本一条，解析它 ref 里的门牌（v4log: / 墨: / file:），回取一手原文和前后文。contextRadius 前后各带几条（默认 2，上限 10）。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "rowId": {"type": "integer", "minimum": 1, "description": "账本行号（墨:<行号> 里的那个数）"},
            "contextRadius": {"type": "integer", "minimum": 0, "maximum": 10, "description": "前后各带几条（默认 2）"}
        }, "required": ["rowId"]})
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
    fn run<'a>(&'a self, args: &'a Value, ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput> {
        Box::pin(async move {
            let row = match args.get("rowId") {
                Some(Value::Number(n)) => n.as_u64(),
                Some(Value::String(s)) => s.trim().parse().ok(),
                _ => None,
            }
            .filter(|r| *r > 0);
            let Some(row) = row else {
                return ToolOutput::fail(pretty(&json!({"ok": false, "code": "INVALID_INPUT", "message": "rowId 必须是正整数"})));
            };
            let radius = context_arg(args, "contextRadius", 2, 10);
            let env = ctx.env;
            let ledger = env.ledger();
            let Some(entry) = ledger.get(row).cloned() else {
                return ToolOutput::fail(pretty(&json!({"ok": false, "code": "NOT_FOUND", "message": format!("账本没有第 {row} 行（共 {} 行）", ledger.len())})));
            };
            let reference = entry.reference.clone().unwrap_or_default();
            let refs: Vec<Value> = ref_ptrs(&reference)
                .into_iter()
                .map(|p| {
                    if ECHO_PTR_PREFIX.is_match(&p) {
                        return json!({"ptr": p, "ok": false, "code": "ECHO_NO_SOURCE", "why": "电脑端的门牌，手机端没有这份数据"});
                    }
                    if p.starts_with("session:") {
                        return json!({"ptr": p, "ok": false, "code": "NOT_A_FRAME", "why": "session: 门牌只指到会话，没有帧号：用 soul_sessions 找会话，再用 soul_frame 给 session + seq 读"});
                    }
                    match open_ptr(&env.paths, &env.sessions, &ledger, &p, radius) {
                        Ok(o) => opened_json(&o),
                        Err(e) => {
                            let mut v = open_error_json(&e);
                            v["ptr"] = json!(p);
                            v
                        }
                    }
                })
                .collect();
            let note = if reference.trim().is_empty() {
                Some("这一条没有 ref：无可溯源的门牌")
            } else if refs.is_empty() {
                Some("ref 里没有能认出的门牌（v4log: / 墨: / file:），原样给出")
            } else {
                None
            };
            let mut out = json!({
                "ok": true,
                "readonly": true,
                "row": {"rowId": entry.row_id, "t": entry.t, "type": entry.entry_type, "by": entry.by, "text": entry.text, "ref": entry.reference, "feel": entry.feel, "imported": !entry.is_local()},
                "contextRadius": radius,
                "refs": refs,
            });
            if let Some(n) = note {
                out["note"] = json!(n);
            }
            ToolOutput::ok(pretty(&out))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::{Map, json};
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::agent::io::NullIo;
    use crate::agent::tail::NoteSink;
    use crate::ledger::AppendRequest;
    use crate::session::FrameType;
    use crate::tools::ToolEnv;
    use crate::tools::files::tests::env;

    async fn call(t: &dyn Tool, env: &ToolEnv, sid: &str, args: Value) -> ToolOutput {
        let (io, notes, cancel) = (NullIo, NoteSink::default(), CancellationToken::new());
        let ctx = ToolCtx { session_id: sid, call_id: "c", env, io: &io, notes: &notes, cancel: &cancel, approved: false };
        t.run(&args, &ctx).await
    }

    fn say(env: &ToolEnv, sid: &str, kind: FrameType, text: &str) {
        let mut m = Map::new();
        m.insert("text".into(), json!(text));
        env.sessions.append(sid, kind, m).unwrap();
    }

    fn parse(out: &ToolOutput) -> Value {
        serde_json::from_str(&out.content).unwrap_or_else(|e| panic!("不是 JSON（{e}）：{}", out.content))
    }

    fn focus_texts(v: &Value) -> Vec<String> {
        v["segments"].as_array().unwrap().iter().filter(|s| s["focus"] == json!(true)).map(|s| s["text"].as_str().unwrap().to_string()).collect()
    }

    #[tokio::test]
    async fn frame_by_session_seq_by_ptr_and_short_form() {
        let (_d, env) = env();
        let sid = env.sessions.create(None).unwrap().id;
        say(&env, &sid, FrameType::User, "第一句");
        say(&env, &sid, FrameType::Assistant, "第二句");
        say(&env, &sid, FrameType::User, "第三句");
        let a = parse(&call(&SoulFrame, &env, &sid, json!({"session": sid, "seq": 2})).await);
        assert_eq!(a["ptr"], json!(format!("v4log:{sid}#seq=2")));
        assert!(focus_texts(&a)[0].contains("第二句"), "{a}");
        let b = parse(&call(&SoulFrame, &env, &sid, json!({"ptr": format!("v4log:{sid}#seq=2"), "context": 1})).await);
        assert_eq!(b["segments"].as_array().unwrap().len(), 3, "前后各一帧：{b}");
        // 当前会话简写，以及只给 seq
        let c = parse(&call(&SoulFrame, &env, &sid, json!({"ptr": "#seq=3"})).await);
        assert!(focus_texts(&c)[0].contains("第三句"));
        let d = parse(&call(&SoulFrame, &env, &sid, json!({"seq": 1})).await);
        assert!(focus_texts(&d)[0].contains("第一句"));
    }

    /// 压缩时间线给的范围门牌 `v4log:<sid>#seq=a-b`：tool_log_read 解析不了，soul_frame 要能读。
    #[tokio::test]
    async fn frame_reads_range_ptr_from_compaction_timeline() {
        let (_d, env) = env();
        let sid = env.sessions.create(None).unwrap().id;
        for i in 1..=4 {
            say(&env, &sid, FrameType::User, &format!("句子{i}"));
        }
        let v = parse(&call(&SoulFrame, &env, &sid, json!({"ptr": format!("v4log:{sid}#seq=2-3")})).await);
        let texts = focus_texts(&v);
        assert_eq!(texts.len(), 2, "{v}");
        assert!(texts[0].contains("句子2") && texts[1].contains("句子3"), "{texts:?}");
    }

    /// 上下文里两处提示叫模型调 soul_frame / soul_query：这两个工具必须真的注册了。
    #[test]
    fn hinted_tools_are_registered() {
        let reg = crate::tools::ToolRegistry::standard();
        for name in ["soul_frame", "soul_query", "tool_log_read"] {
            assert!(reg.get(name).is_some(), "提示里点名的 {name} 没注册");
        }
    }

    #[tokio::test]
    async fn frame_errors_are_explicit() {
        let (_d, env) = env();
        let sid = env.sessions.create(None).unwrap().id;
        let bad = call(&SoulFrame, &env, &sid, json!({})).await;
        assert!(!bad.ok);
        assert_eq!(parse(&bad)["code"], json!("INVALID_INPUT"));
        let nf = call(&SoulFrame, &env, &sid, json!({"session": "s_ffffffffffffffff", "seq": 1})).await;
        assert!(!nf.ok);
        assert_eq!(parse(&nf)["code"], json!("NOT_FOUND"), "{}", nf.content);
        let inv = call(&SoulFrame, &env, &sid, json!({"session": "../etc", "seq": 1})).await;
        assert!(!inv.ok);
    }

    #[tokio::test]
    async fn echo_open_rejects_desktop_only_ptrs_and_opens_ledger_and_file() {
        let (_d, env) = env();
        let sid = env.sessions.create(None).unwrap().id;
        for p in ["log:session-x#seq=12", "idx:cmp-0001"] {
            let out = call(&SoulEchoOpen, &env, &sid, json!({"ptr": p})).await;
            assert!(!out.ok);
            assert_eq!(parse(&out)["code"], json!("ECHO_NO_SOURCE"));
        }
        let req = AppendRequest { entry_type: "fact".into(), text: "他喜欢喝茶".into(), session_id: Some("11111111-1111-4111-8111-111111111111".into()), ..Default::default() };
        let row = env.ledger().append(req).unwrap().row_id;
        let v = parse(&call(&SoulEchoOpen, &env, &sid, json!({"ptr": format!("墨:{row}")})).await);
        assert_eq!(v["kind"], json!("ledger"));
        assert!(focus_texts(&v)[0].contains("他喜欢喝茶"));
        fs::create_dir_all(env.paths.soul()).unwrap();
        fs::write(env.paths.soul().join("笔记.md"), "第一行\n第二行\n").unwrap();
        let f = parse(&call(&SoulEchoOpen, &env, &sid, json!({"ptr": "file:soul/笔记.md:2"})).await);
        assert_eq!(f["kind"], json!("file"));
        assert!(focus_texts(&f)[0].contains("第二行"), "{f}");
        // 书房以外不给
        let out = call(&SoulEchoOpen, &env, &sid, json!({"ptr": "file:config/link.json:1"})).await;
        assert!(!out.ok);
    }

    #[tokio::test]
    async fn ledger_trace_follows_ref_ptrs() {
        let (_d, env) = env();
        let sid = env.sessions.create(None).unwrap().id;
        say(&env, &sid, FrameType::User, "我们定了传输层拆分");
        say(&env, &sid, FrameType::Assistant, "好，记下了");
        // 账本的 ref 只收一个合法门牌
        let append_ref = |text: &str, r: String| {
            let req = AppendRequest {
                entry_type: "fact".into(),
                text: text.into(),
                session_id: Some("11111111-1111-4111-8111-111111111111".into()),
                reference: Some(r),
                ..Default::default()
            };
            env.ledger().append(req).unwrap().row_id
        };
        let row = append_ref("传输层拆分已定", format!("v4log:{sid}#seq=1"));
        let v = parse(&call(&SoulLedgerTrace, &env, &sid, json!({"rowId": row, "contextRadius": 1})).await);
        assert_eq!(v["row"]["text"], json!("传输层拆分已定"));
        let refs = v["refs"].as_array().unwrap();
        assert_eq!(refs.len(), 1, "{v}");
        assert!(focus_texts(&refs[0])[0].contains("传输层拆分"));
        let ctx_texts: Vec<&str> = refs[0]["segments"].as_array().unwrap().iter().filter(|s| s["focus"] == json!(false)).filter_map(|s| s["text"].as_str()).collect();
        assert!(ctx_texts.contains(&"好，记下了"), "前后文 1 要带上后一帧：{ctx_texts:?}");
        // 电脑端的 log: 门牌（同步进来的行会带）：如实报没有数据
        let desk = append_ref("电脑上记的", "log:s_0123456789abcdef#seq=9".into());
        let d = parse(&call(&SoulLedgerTrace, &env, &sid, json!({"rowId": desk})).await);
        assert_eq!(d["refs"][0]["code"], json!("ECHO_NO_SOURCE"));
        let sess = append_ref("只指到会话", format!("session:{sid}"));
        let s = parse(&call(&SoulLedgerTrace, &env, &sid, json!({"rowId": sess})).await);
        assert_eq!(s["refs"][0]["code"], json!("NOT_A_FRAME"));
        // 没有 ref、行号不对
        let req = AppendRequest { entry_type: "fact".into(), text: "无出处".into(), session_id: Some("11111111-1111-4111-8111-111111111111".into()), ..Default::default() };
        let bare = env.ledger().append(req).unwrap().row_id;
        let b = parse(&call(&SoulLedgerTrace, &env, &sid, json!({"rowId": bare})).await);
        assert!(b["note"].as_str().unwrap().contains("没有 ref"));
        assert!(!call(&SoulLedgerTrace, &env, &sid, json!({"rowId": 0})).await.ok);
        assert!(!call(&SoulLedgerTrace, &env, &sid, json!({"rowId": 9999})).await.ok);
    }

    #[test]
    fn ref_ptrs_extracts_in_order_without_dups() {
        let got = ref_ptrs("见 v4log:s_0123456789abcdef#seq=3-5，墨:12；file:soul/a.md:4 和 墨:12");
        assert_eq!(got, vec!["v4log:s_0123456789abcdef#seq=3-5", "墨:12", "file:soul/a.md:4"]);
        assert!(ref_ptrs("随便写的出处").is_empty());
    }
}
