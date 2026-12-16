//! `soul_diagnose`：换气诊断（回看），照电脑端 AgentSoul `src/adapters/mcp-tools.mjs` 的 `soul_diagnose`。
//!
//! - 判据全在 [`crate::diagnose`]（绕圈 / 空转 / 重复 / 重影），这里只做「参数 → 调用 → 输出」；
//! - 参数同电脑端：`session`（会话 id 或片段，不给 = 最近更新的那个）、`kind`（spin / empty / repeat / dup）、`limit`（默认 10，1..=100）；
//! - 输出 JSON，字段同电脑端（`ok`、`session`、`frames`、`候选`、`按类型`、`note`、`items`）；每条候选带可回取的门牌
//!   （`v4log:<会话>#seq=<n>`，跨多帧是范围门牌 `#seq=<起>-<止>`，用 `soul_frame` 读）；
//! - 只读、可并发，整体只读时也能用；只出报告，不动任何东西。
//!
//! 与电脑端的偏离：
//! - `kind` 写错时明确报错（电脑端按字符串过滤，写错就静默返回 0 条）；
//! - 会话片段对应多个会话时报歧义（电脑端取第一个）；
//! - 门牌是 `v4log:` 单帧或范围门牌（电脑端是 `log:` 门牌数组），见 [`crate::diagnose`] 文件头。

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::{Tool, ToolCtx, ToolOutput, arg_str};
use crate::capability::Level;
use crate::diagnose::{DiagKind, DiagOpts, diagnose_frames, pick_session};

pub const DIAG_DEFAULT_LIMIT: usize = 10;
pub const DIAG_MAX_LIMIT: usize = 100;

fn fail_json(v: Value) -> ToolOutput {
    ToolOutput::fail(serde_json::to_string_pretty(&v).unwrap_or_default())
}

pub struct SoulDiagnose;
impl Tool for SoulDiagnose {
    fn name(&self) -> &'static str {
        "soul_diagnose"
    }
    fn description(&self) -> &'static str {
        "换气诊断（只读）：回看一个会话，找出哪几段在污染上下文。和过程熔断不同：熔断是当下打断，这个是事后回看、只出报告不动任何东西。四类候选：spin 绕圈（同一调用连续失败，没换办法）/ empty 空转（连续几条几乎没内容）/ repeat 重复（同一大段文字反复出现）/ dup 重影（同一帧被写了多次）。每条都带门牌 v4log:<会话>#seq=<n>（跨多帧是 #seq=<起>-<止>），用 soul_frame 读原文再定。这些是值得看一眼的段落，不是判决。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "session": {"type": "string", "description": "会话 id 或片段（不给 = 最近活跃的那个）"},
            "kind": {"type": "string", "enum": ["spin", "empty", "repeat", "dup"], "description": "只看某一类"},
            "limit": {"type": "integer", "minimum": 1, "maximum": DIAG_MAX_LIMIT, "description": "返回几条候选（默认 10）"}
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
            let kind = match arg_str(args, "kind").map(str::trim).filter(|s| !s.is_empty()) {
                None => None,
                Some(k) => match DiagKind::parse(k) {
                    Some(k) => Some(k),
                    None => return ToolOutput::fail(format!("不认识的 kind：{k}（可用 spin / empty / repeat / dup）")),
                },
            };
            let limit = args
                .get("limit")
                .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
                .filter(|f| f.is_finite())
                .map(|f| f.clamp(1.0, DIAG_MAX_LIMIT as f64) as usize)
                .unwrap_or(DIAG_DEFAULT_LIMIT);
            let sessions = &ctx.env.sessions;
            let sid = match pick_session(sessions, arg_str(args, "session")) {
                Ok(s) => s,
                Err(e) => return fail_json(json!({"ok": false, "error": e.to_string()})),
            };
            let frames = match sessions.load(&sid) {
                Ok(f) => f,
                Err(e) => return fail_json(json!({"ok": false, "error": format!("这个会话读不出帧：{sid}（{e}）")})),
            };
            let report = diagnose_frames(&sid, &frames, &DiagOpts::default());
            let picked: Vec<_> = report.findings.iter().filter(|f| kind.is_none_or(|k| f.kind == k)).collect();
            let out = json!({
                "ok": true,
                "session": sid,
                "frames": report.frames,
                "候选": picked.len(),
                "按类型": report.by_kind,
                "note": "这些是「值得看一眼的段落」，不是判决。每段都给了门牌，用 soul_frame 读原文再定。",
                "items": picked.into_iter().take(limit).collect::<Vec<_>>(),
            });
            ToolOutput::ok(serde_json::to_string_pretty(&out).unwrap_or_default())
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use serde_json::{Map, json};
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::agent::io::NullIo;
    use crate::agent::tail::NoteSink;
    use crate::ledger::Ledger;
    use crate::paths::Paths;
    use crate::session::{FrameType, SessionStore};
    use crate::tools::ToolEnv;

    fn env() -> (tempfile::TempDir, ToolEnv) {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::new(d.path().join("data"), d.path().join("cache")).unwrap();
        let ledger = Ledger::open(&paths.ledger_dir(), &paths.import_batches()).unwrap();
        let env = ToolEnv { sessions: Arc::new(SessionStore::new(paths.clone())), paths, ledger: Arc::new(Mutex::new(ledger)), whole_read_only: false, charter_judge: None, post_turn: Default::default(), remote_recall: None };
        (d, env)
    }

    fn append(env: &ToolEnv, sid: &str, kind: FrameType, fields: Value) {
        let m: Map<String, Value> = fields.as_object().cloned().unwrap_or_default();
        env.sessions.append(sid, kind, m).unwrap();
    }

    async fn call(env: &ToolEnv, args: Value) -> ToolOutput {
        let (io, notes, cancel) = (NullIo, NoteSink::default(), CancellationToken::new());
        let ctx = ToolCtx { session_id: "s_0123456789abcdef", call_id: "c", env, io: &io, notes: &notes, cancel: &cancel, approved: false };
        SoulDiagnose.run(&args, &ctx).await
    }

    #[tokio::test]
    async fn reports_spin_with_range_ptr_and_filters_kind() {
        let (_d, env) = env();
        let sid = env.sessions.create(Some("诊断")).unwrap().id;
        for i in 0..3 {
            let id = format!("c{i}");
            append(&env, &sid, FrameType::ToolCall, json!({"callId": id, "name": "read_file", "args": {"path": "a.txt"}}));
            append(&env, &sid, FrameType::ToolResult, json!({"callId": id, "name": "read_file", "content": "[失败] 没有这个文件"}));
        }
        let out = call(&env, json!({"session": sid})).await;
        assert!(out.ok, "{}", out.content);
        let v: Value = serde_json::from_str(&out.content).unwrap();
        assert_eq!(v["session"], json!(sid));
        assert_eq!(v["候选"], json!(1));
        assert_eq!(v["items"][0]["kind"], json!("spin"));
        assert_eq!(v["items"][0]["ptr"], json!(format!("v4log:{sid}#seq=1-5")));
        assert_eq!(v["按类型"]["spin"], json!(1));
        let none = call(&env, json!({"session": sid, "kind": "empty"})).await;
        let v: Value = serde_json::from_str(&none.content).unwrap();
        assert_eq!(v["候选"], json!(0));
    }

    #[tokio::test]
    async fn bad_kind_and_missing_session_fail_clearly() {
        let (_d, env) = env();
        let out = call(&env, json!({})).await;
        assert!(!out.ok);
        assert!(out.content.contains("一个会话都没有"), "{}", out.content);
        let sid = env.sessions.create(None).unwrap().id;
        let out = call(&env, json!({"session": sid, "kind": "loop"})).await;
        assert!(!out.ok);
        assert!(out.content.contains("不认识的 kind"));
        let out = call(&env, json!({"session": "s_ffffffffffffffff"})).await;
        assert!(!out.ok);
        assert!(out.content.contains("找不到会话"));
    }

    #[tokio::test]
    async fn limit_is_clamped_and_default_session_is_latest() {
        let (_d, env) = env();
        let sid = env.sessions.create(None).unwrap().id;
        for _ in 0..5 {
            append(&env, &sid, FrameType::Assistant, json!({"text": "嗯"}));
        }
        let out = call(&env, json!({"limit": 0})).await;
        assert!(out.ok, "{}", out.content);
        let v: Value = serde_json::from_str(&out.content).unwrap();
        assert_eq!(v["session"], json!(sid));
        assert_eq!(v["items"].as_array().unwrap().len(), 1);
        assert_eq!(v["items"][0]["kind"], json!("empty"));
    }

    #[test]
    fn registered_as_read_only_l1() {
        assert_eq!(SoulDiagnose.level(), Level::L1);
        assert!(SoulDiagnose.read_only_ok(&json!({})));
        assert!(SoulDiagnose.parallel_safe(&json!({})));
    }
}
