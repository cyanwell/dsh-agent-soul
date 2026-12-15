//! 工具执行日志与防重复写入（H-08，对应电脑端 v4.2.4 `src/harness/tool-executor.mjs` 的 execKey / argsHash 和 RunStore 的执行记录）。
//!
//! 为什么要：回合中断（进程被结束）后用户选续跑，悬空的工具调用原来一律补一条「结果没保存下来，需要的话请重新调用」。
//! 可要是写操作其实已经做完了（只是结果帧没来得及写），模型照着重调一次，账本就多记一条、文件就多写一次。
//!
//! 做法（只记不能重放的调用，即 [`crate::tools::effect::ToolEffect::replay_safe`] 为假的写操作；读操作不记）：
//! - 执行前记 `start`，执行完记 `done`（带落进结果帧的内容），都刷盘，写在会话目录的 `exec.jsonl`；
//! - 续跑时对账悬空的调用（[`reconcile`]）：
//!   - 有 `done`：把当时的真实结果补回去（[`Reconciled::Completed`]）；
//!   - 只有 `start`：结果不明，告诉模型先核对现状，并把「同一工具 + 同样参数」记成可疑（`suspect`）；
//!   - 没有记录：根本没开始执行，照旧补「需要的话请重新调用」；
//! - 之后同一会话里再来一次和可疑记录「同一工具 + 同样参数」的调用（[`is_suspect`]）：交互回合要用户确认，自主回合直接拒绝；
//!   确认后真执行完了才清掉可疑标记（`cleared`）。
//!
//! 执行键 `execKey = sha256(会话 id \0 callId \0 工具名 \0 argsHash)`：手机端没有 runId / turnId / attempt，
//! 而且从不自动重发同一个 callId，所以用会话 + callId 定位一次调用；`argsHash` 同审批票据的 `scope_hash`（按键排序的 JSON 的 sha256）。

use std::collections::HashMap;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::agent::context::sha256_hex;
use crate::capability::scope_hash;
use crate::fsx::applog::AppendLog;
use crate::session::frame::now_ms;

/// 会话目录下的执行日志。
pub const EXEC_FILE: &str = "exec.jsonl";
/// `done` 记录里结果内容的上限（字节）：写操作的结果一般很短，超长的截断（补回时会注明）。
pub const RESULT_MAX_BYTES: usize = 256 * 1024;

/// 一次调用的参数摘要（同审批票据的 `scope_hash`）。
pub fn args_hash(args: &serde_json::Value) -> String {
    scope_hash(args)
}

/// 执行键。
pub fn exec_key(session_id: &str, call_id: &str, name: &str, args_hash: &str) -> String {
    sha256_hex(&format!("{session_id}\0{call_id}\0{name}\0{args_hash}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Phase {
    Start,
    Done,
    Suspect,
    Cleared,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rec {
    phase: Phase,
    t: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    exec_key: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    call_id: String,
    name: String,
    args_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ok: Option<bool>,
    /// 落进结果帧的内容（`ToolOutput::frame_content`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content: Option<String>,
}

fn append(dir: &Path, rec: &Rec) -> io::Result<()> {
    let line = serde_json::to_string(rec).map_err(io::Error::other)?;
    let (mut log, _) = AppendLog::open(&dir.join(EXEC_FILE))?;
    log.append_line(&line)?;
    log.commit()
}

fn read(dir: &Path) -> Vec<Rec> {
    match std::fs::read_to_string(dir.join(EXEC_FILE)) {
        Ok(text) => text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect(),
        Err(_) => Vec::new(),
    }
}

/// 执行前：记下要执行的写操作。
pub fn record_start(dir: &Path, session_id: &str, call_id: &str, name: &str, args_hash: &str) -> io::Result<()> {
    let exec_key = exec_key(session_id, call_id, name, args_hash);
    append(dir, &Rec { phase: Phase::Start, t: now_ms(), exec_key, call_id: call_id.into(), name: name.into(), args_hash: args_hash.into(), ok: None, content: None })
}

/// 执行完：记下结果（落进结果帧的内容，超长截断）。
pub fn record_done(dir: &Path, session_id: &str, call_id: &str, name: &str, args_hash: &str, ok: bool, content: &str) -> io::Result<()> {
    let exec_key = exec_key(session_id, call_id, name, args_hash);
    let content = clip_bytes(content, RESULT_MAX_BYTES);
    append(dir, &Rec { phase: Phase::Done, t: now_ms(), exec_key, call_id: call_id.into(), name: name.into(), args_hash: args_hash.into(), ok: Some(ok), content: Some(content) })
}

/// 确认后真执行完了：清掉「同一工具 + 同样参数」的可疑标记。
pub fn record_cleared(dir: &Path, name: &str, args_hash: &str) -> io::Result<()> {
    append(dir, &Rec { phase: Phase::Cleared, t: now_ms(), exec_key: String::new(), call_id: String::new(), name: name.into(), args_hash: args_hash.into(), ok: None, content: None })
}

fn clip_bytes(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…（结果过长，执行日志里只留了前 {max} 字节）", &s[..end])
}

/// 「同一工具 + 同样参数」现在是不是可疑（中断时结果不明，还没被确认重做过）。
pub fn is_suspect(dir: &Path, name: &str, args_hash: &str) -> bool {
    let mut suspect = false;
    for r in read(dir).iter().filter(|r| r.name == name && r.args_hash == args_hash) {
        match r.phase {
            Phase::Suspect => suspect = true,
            Phase::Cleared => suspect = false,
            _ => {}
        }
    }
    suspect
}

/// 一个悬空调用的对账结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reconciled {
    /// 中断前已经执行完：`content` 是当时落进结果帧的内容。
    Completed { ok: bool, content: String },
    /// 开始执行了、没有结果：可能已经执行了一部分或全部。已记成可疑。
    Unknown,
    /// 没有开始执行的记录（读操作，或者还没走到执行）。
    NotStarted,
}

/// 续跑前对账悬空的调用（按 callId）：有 `done` 补真实结果；只有 `start` 记成可疑。
pub fn reconcile(dir: &Path, call_id: &str) -> io::Result<Reconciled> {
    let recs = read(dir);
    let mine: Vec<&Rec> = recs.iter().filter(|r| r.call_id == call_id).collect();
    if let Some(d) = mine.iter().rev().find(|r| r.phase == Phase::Done) {
        return Ok(Reconciled::Completed { ok: d.ok.unwrap_or(false), content: d.content.clone().unwrap_or_default() });
    }
    let Some(s) = mine.iter().rev().find(|r| r.phase == Phase::Start) else { return Ok(Reconciled::NotStarted) };
    append(dir, &Rec { phase: Phase::Suspect, t: now_ms(), exec_key: s.exec_key.clone(), call_id: call_id.into(), name: s.name.clone(), args_hash: s.args_hash.clone(), ok: None, content: None })?;
    Ok(Reconciled::Unknown)
}

/// 调试和诊断用：每个 callId 最后一条记录的阶段。
pub fn phases(dir: &Path) -> HashMap<String, &'static str> {
    let mut out = HashMap::new();
    for r in read(dir).into_iter().filter(|r| !r.call_id.is_empty()) {
        let p = match r.phase {
            Phase::Start => "start",
            Phase::Done => "done",
            Phase::Suspect => "suspect",
            Phase::Cleared => "cleared",
        };
        out.insert(r.call_id, p);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use serde_json::json;

    use super::*;

    #[test]
    fn keys_reconcile_and_suspects() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path();
        let h = args_hash(&json!({"b": 1, "a": "x"}));
        assert_eq!(h, args_hash(&json!({"a": "x", "b": 1})), "按键排序，顺序不影响");
        assert_ne!(exec_key("s1", "c1", "write_file", &h), exec_key("s1", "c2", "write_file", &h));

        // 没有记录
        assert_eq!(reconcile(dir, "c0").unwrap(), Reconciled::NotStarted);
        // 执行完了：补真实结果，不记可疑
        record_start(dir, "s1", "c1", "soul_ledger_append", &h).unwrap();
        record_done(dir, "s1", "c1", "soul_ledger_append", &h, true, "已记下第 42 行").unwrap();
        assert_eq!(reconcile(dir, "c1").unwrap(), Reconciled::Completed { ok: true, content: "已记下第 42 行".into() });
        assert!(!is_suspect(dir, "soul_ledger_append", &h));
        // 只开始了：结果不明，记可疑；换个参数不算
        record_start(dir, "s1", "c2", "soul_ledger_append", &h).unwrap();
        assert_eq!(reconcile(dir, "c2").unwrap(), Reconciled::Unknown);
        assert!(is_suspect(dir, "soul_ledger_append", &h));
        assert!(!is_suspect(dir, "soul_ledger_append", &args_hash(&json!({"a": "y"}))));
        assert!(!is_suspect(dir, "write_file", &h), "工具不同不算");
        assert_eq!(phases(dir).get("c2"), Some(&"suspect"));
        // 确认重做之后清掉
        record_cleared(dir, "soul_ledger_append", &h).unwrap();
        assert!(!is_suspect(dir, "soul_ledger_append", &h));
        // 写了一半的末行：打开时修掉，前面的记录照读
        std::fs::OpenOptions::new().append(true).open(dir.join(EXEC_FILE)).unwrap().write_all(b"{\"phase\":\"sta").unwrap();
        record_start(dir, "s1", "c3", "write_file", &h).unwrap();
        assert_eq!(phases(dir).get("c3"), Some(&"start"));
        assert_eq!(phases(dir).get("c1"), Some(&"done"));
    }

    #[test]
    fn long_results_are_clipped_on_char_boundary() {
        let s = "字".repeat(RESULT_MAX_BYTES);
        let c = clip_bytes(&s, RESULT_MAX_BYTES);
        assert!(c.len() < s.len() && c.contains("结果过长"));
        assert_eq!(clip_bytes("短", 10), "短");
    }
}
