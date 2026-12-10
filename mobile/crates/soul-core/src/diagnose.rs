//! 换气诊断（回看）：照电脑端 AgentSoul `src/organs/diagnose.mjs`（`soul_diagnose` 的判据库）。
//!
//! 和换气（过程熔断）不是一回事：换气是**当下**打断卡住的回合，有副作用；诊断是**事后**回看一个会话，
//! 找出「哪几段在污染上下文」，只出报告、不动任何东西。
//!
//! 四类候选（判据与阈值同电脑端）：
//! - `spin` 绕圈：同一个工具调用（工具名 + 参数前 200 字）**连续**失败 ≥ 3 次，中间没换办法；
//! - `empty` 空转：连续 ≥ 4 条助手输出，每条去掉空白后 1–23 个字；
//! - `repeat` 重复：同一大段文字（≥ 400 字的助手输出或工具结果）出现 ≥ 3 次，指纹 = 压空白后的前 200 字 + 总长；
//! - `dup` 重影：同一个 seq 被写了多次（存储层的疤）；按最后一条重复帧离最后一帧是否在 30 分钟内，分「还在发生」和「已经止血」。
//!
//! 每条候选都带能回取的门牌：`v4log:<会话>#seq=<n>`，跨多帧时写范围 `v4log:<会话>#seq=<起>-<止>`（同压缩检查点的范围门牌）。
//!
//! 与电脑端的偏离：
//! - 手机端的帧只有一套 seq（电脑端有容器 seq 与宿主 `meta.seq` 两套，门牌和重影都按宿主 seq）：这里一律用帧自己的 seq；
//! - 失败判定另认手机端工具结果的失败前缀 `[失败]`（`ToolOutput::frame_content`），其余正则同电脑端；
//! - 文本长度按 Unicode 字符数算（电脑端是 JS 的 UTF-16 长度），只影响「≥ 400 字」「< 24 字」这两个门槛在生僻字上的边界；
//! - 电脑端每条候选给一个门牌数组（首尾两帧），这里给一个范围门牌，首尾 seq 另放在 `fromSeq` / `toSeq`。
//!
//! 纯函数、只读：[`diagnose_frames`] 吃一个会话的帧；[`diagnose`] 负责挑会话和读帧（给模型工具 `soul_diagnose` 和 FFI 共用）。

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;
use serde_json::Value;

use crate::session::{Frame, SessionStore};

/// 候选类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DiagKind {
    /// 绕圈：同一件事用同样方式反复失败。
    Spin,
    /// 空转：连续几条几乎没有内容的输出。
    Empty,
    /// 重复：同一大段文字反复出现。
    Repeat,
    /// 重影：同一帧被写了多次。
    Dup,
}

impl DiagKind {
    pub fn as_str(self) -> &'static str {
        match self {
            DiagKind::Spin => "spin",
            DiagKind::Empty => "empty",
            DiagKind::Repeat => "repeat",
            DiagKind::Dup => "dup",
        }
    }

    /// 从 `spin` / `empty` / `repeat` / `dup` 解析（大小写不敏感）。
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "spin" => Some(DiagKind::Spin),
            "empty" => Some(DiagKind::Empty),
            "repeat" => Some(DiagKind::Repeat),
            "dup" => Some(DiagKind::Dup),
            _ => None,
        }
    }
}

/// 一条候选（「值得看一眼的段落」，不是判决）。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub session_id: String,
    pub kind: DiagKind,
    pub from_seq: u64,
    pub to_seq: u64,
    /// 能回取原文的门牌（单帧或范围）。
    pub ptr: String,
    /// 为什么可疑（中文一句话）。
    pub summary: String,
    /// 影响大小：等于 `count`，排序用。
    pub score: f64,
    /// 涉及几次（绕圈 / 空转 / 重复的条数，重影多写的帧数）。
    pub count: u32,
    /// 样本：绕圈是调用指纹，重复是文本指纹（截短）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample: Option<String>,
    /// 只有重影有：最近 30 分钟内还在发生。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alive: Option<bool>,
}

/// 阈值（默认值同电脑端）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiagOpts {
    /// 同一指纹连续失败几次算绕圈。
    pub spin_min: usize,
    /// 一条助手输出少于多少字算「几乎没有内容」。
    pub empty_len: usize,
    /// 连续几条空转才算一段。
    pub empty_run: usize,
    /// 同一段文字出现几次算重复。
    pub repeat_min: usize,
    /// 文本至少多少字才参与重复判定。
    pub repeat_min_chars: usize,
    /// 重影「还在发生」的时间窗（分钟）。
    pub dup_alive_minutes: u64,
}

impl Default for DiagOpts {
    fn default() -> Self {
        Self { spin_min: 3, empty_len: 24, empty_run: 4, repeat_min: 3, repeat_min_chars: 400, dup_alive_minutes: 30 }
    }
}

/// 一个会话的诊断结果。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub session_id: String,
    /// 扫了几帧。
    pub frames: usize,
    /// 全部候选（按影响大小降序、位置升序）。
    pub findings: Vec<Finding>,
    /// 各类型的候选数。
    pub by_kind: BTreeMap<&'static str, usize>,
}

static FAIL_LINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(^|\n)\s*(✗|Error|TypeError|SyntaxError|ReferenceError|RangeError)").expect("合法正则"));
static FAIL_EXIT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[exit code: [1-9]").expect("合法正则"));
static FAIL_WORD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(Cannot find|not found|ENOENT|EACCES|is not defined|is not a function)").expect("合法正则"));
static FAIL_ZH_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(失败|错误)[:：]").expect("合法正则"));

fn head_chars(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// 工具结果看起来是失败的：只看开头 400 字，避免长文本里的偶然词命中（同电脑端 `looksFailed`）；另认手机端的 `[失败]` 前缀。
pub fn looks_failed(s: &str) -> bool {
    if s.trim_start().starts_with("[失败]") {
        return true;
    }
    let t = head_chars(s, 400);
    FAIL_LINE_RE.is_match(t) || FAIL_EXIT_RE.is_match(t) || FAIL_WORD_RE.is_match(t) || FAIL_ZH_RE.is_match(t)
}

fn value_text(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

/// 工具调用指纹：工具名 + 参数前 200 字（同电脑端 `callFingerprint`）。
pub fn call_fingerprint(f: &Frame) -> String {
    let raw = match f.fields.get("args") {
        Some(Value::String(s)) => s.clone(),
        None | Some(Value::Null) => "{}".to_string(),
        Some(other) => other.to_string(),
    };
    format!("{}::{}", f.str_field("name").unwrap_or("?"), head_chars(&raw, 200))
}

/// 文本指纹：压空白后的前 200 字 + `#` + 总长（同电脑端 `textFingerprint`：开头一样不等于同一段）。
pub fn text_fingerprint(s: &str) -> String {
    let t = s.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{}#{}", head_chars(&t, 200), t.chars().count())
}

fn ptr_of(sid: &str, from: u64, to: u64) -> String {
    if from == to { format!("v4log:{sid}#seq={from}") } else { format!("v4log:{sid}#seq={from}-{to}") }
}

fn finding(sid: &str, kind: DiagKind, from: u64, to: u64, count: usize, summary: String) -> Finding {
    Finding {
        session_id: sid.to_string(),
        kind,
        from_seq: from,
        to_seq: to,
        ptr: ptr_of(sid, from, to),
        summary,
        score: count as f64,
        count: count as u32,
        sample: None,
        alive: None,
    }
}

/// 帧的正文：助手看 `text`，工具结果看 `content`（没有就退回 `text`）。
fn body_of(f: &Frame) -> String {
    match f.kind.as_str() {
        "tool_result" => {
            let c = value_text(f.fields.get("content"));
            if c.is_empty() { f.text().to_string() } else { c }
        }
        _ => f.text().to_string(),
    }
}

/// 主入口：吃一个会话的帧（按 seq 升序），吐候选污染段。纯函数。
pub fn diagnose_frames(sid: &str, frames: &[Frame], o: &DiagOpts) -> Report {
    let mut out: Vec<Finding> = Vec::new();

    // ① 绕圈：同一指纹，在工具调用序列里相邻地失败
    {
        let results: HashMap<&str, &Frame> =
            frames.iter().filter(|f| f.kind == "tool_result").filter_map(|f| f.str_field("callId").map(|id| (id, f))).collect();
        let mut run: Vec<(&Frame, String)> = Vec::new();
        let mut last_fp: Option<String> = None;
        let flush = |run: &mut Vec<(&Frame, String)>, out: &mut Vec<Finding>| {
            if run.len() >= o.spin_min {
                let (first, last) = (run[0].0, run[run.len() - 1].0);
                let mut f = finding(sid, DiagKind::Spin, first.seq, last.seq, run.len(), format!("同一调用连续失败 {} 次，中间没换办法", run.len()));
                f.sample = Some(head_chars(&run[0].1, 100).to_string());
                out.push(f);
            }
            run.clear();
        };
        for c in frames.iter().filter(|f| f.kind == "tool_call") {
            let failed = c.str_field("callId").and_then(|id| results.get(id)).is_some_and(|r| looks_failed(&body_of(r)));
            let fp = call_fingerprint(c);
            if failed && last_fp.as_deref() == Some(fp.as_str()) {
                run.push((c, fp));
            } else {
                flush(&mut run, &mut out);
                if failed {
                    last_fp = Some(fp.clone());
                    run.push((c, fp));
                } else {
                    last_fp = None;
                }
            }
        }
        flush(&mut run, &mut out);
    }

    // ② 空转：连续几条助手输出几乎没有内容
    {
        let mut run: Vec<&Frame> = Vec::new();
        let flush = |run: &mut Vec<&Frame>, out: &mut Vec<Finding>| {
            if run.len() >= o.empty_run {
                out.push(finding(
                    sid,
                    DiagKind::Empty,
                    run[0].seq,
                    run[run.len() - 1].seq,
                    run.len(),
                    format!("连续 {} 条输出少于 {} 字（在说话，但没在说事）", run.len(), o.empty_len),
                ));
            }
            run.clear();
        };
        for f in frames.iter().filter(|f| f.kind == "assistant") {
            let n = f.text().chars().filter(|c| !c.is_whitespace()).count();
            if n > 0 && n < o.empty_len {
                run.push(f);
            } else {
                flush(&mut run, &mut out);
            }
        }
        flush(&mut run, &mut out);
    }

    // 重影：同一个 seq 出现多次。先算出来，重复判定要先剔掉它们（一个病只报在根因那一档）
    let mut by_seq: BTreeMap<u64, Vec<&Frame>> = BTreeMap::new();
    for f in frames {
        by_seq.entry(f.seq).or_default().push(f);
    }
    let dup_seqs: Vec<u64> = by_seq.iter().filter(|(_, v)| v.len() > 1).map(|(s, _)| *s).collect();

    // ③ 重复：同一大段文字反复出现（短句重复是正常的）
    {
        let mut seen: BTreeMap<String, Vec<&Frame>> = BTreeMap::new();
        let mut order: Vec<String> = Vec::new();
        for f in frames.iter().filter(|f| f.kind == "assistant" || f.kind == "tool_result") {
            if dup_seqs.binary_search(&f.seq).is_ok() {
                continue;
            }
            let raw = body_of(f);
            if raw.chars().count() < o.repeat_min_chars {
                continue;
            }
            let fp = text_fingerprint(&raw);
            if !seen.contains_key(&fp) {
                order.push(fp.clone());
            }
            seen.entry(fp).or_default().push(f);
        }
        for fp in order {
            let arr = &seen[&fp];
            if arr.len() >= o.repeat_min {
                let chars = body_of(arr[0]).chars().count();
                let mut f = finding(
                    sid,
                    DiagKind::Repeat,
                    arr[0].seq,
                    arr[arr.len() - 1].seq,
                    arr.len(),
                    format!("同一段文字出现 {} 次（各 {chars} 字）", arr.len()),
                );
                f.sample = Some(head_chars(&fp, 90).to_string());
                out.push(f);
            }
        }
    }

    // ④ 重影：同一帧被写了多次。按时间分「还在发生」与「已经止血」（seq 不等于时间）
    if !dup_seqs.is_empty() {
        let dup_count: usize = dup_seqs.iter().map(|s| by_seq[s].len() - 1).sum();
        let last_t = frames.iter().map(|f| f.t).max().unwrap_or(0);
        let dup_last_t = dup_seqs.iter().flat_map(|s| by_seq[s].iter().map(|f| f.t)).max().unwrap_or(0);
        let gap_min = (last_t > 0 && dup_last_t > 0).then(|| last_t.saturating_sub(dup_last_t) / 60_000);
        let alive = gap_min.is_some_and(|g| g <= o.dup_alive_minutes);
        let (lo, hi) = (dup_seqs[0], dup_seqs[dup_seqs.len() - 1]);
        let max_seq = by_seq.keys().next_back().copied().unwrap_or(hi);
        let summary = if alive {
            format!("{dup_count} 帧被重复写入，而且最近 {} 分钟内还有新的：要查存储层", gap_min.unwrap_or(0))
        } else {
            format!(
                "{dup_count} 帧被重复写入，但已经止血（最后一条重复在约 {} 小时前；最大重复 seq {hi} / 全局 {max_seq}）：历史遗留，会话只追加，清不掉也不该清",
                gap_min.map(|g| (g + 30) / 60).unwrap_or(0)
            )
        };
        let mut f = finding(sid, DiagKind::Dup, lo, hi, dup_count, summary);
        f.alive = Some(alive);
        out.push(f);
    }

    // 排序：先按影响大小，再按位置
    out.sort_by(|a, b| b.count.cmp(&a.count).then(a.from_seq.cmp(&b.from_seq)));
    let mut by_kind: BTreeMap<&'static str, usize> = BTreeMap::new();
    for f in &out {
        *by_kind.entry(f.kind.as_str()).or_default() += 1;
    }
    Report { session_id: sid.to_string(), frames: frames.len(), findings: out, by_kind }
}

/// 挑会话：给了就先按完整 id 找，再按片段找（只认唯一的一个）；没给就挑最近更新的那个。
/// 找不到回 `Err(NotFound)`，错误信息里带最近的几个候选。
pub fn pick_session(sessions: &SessionStore, query: Option<&str>) -> io::Result<String> {
    let list = sessions.list()?;
    match query.map(str::trim).filter(|q| !q.is_empty()) {
        None => list.first().map(|m| m.id.clone()).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "一个会话都没有")),
        Some(q) => {
            if let Some(m) = list.iter().find(|m| m.id == q) {
                return Ok(m.id.clone());
            }
            let hits: Vec<&str> = list.iter().filter(|m| m.id.contains(q)).map(|m| m.id.as_str()).collect();
            match hits.as_slice() {
                [one] => Ok((*one).to_string()),
                [] => Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("找不到会话：{q}（最近的会话：{}）", list.iter().take(5).map(|m| m.id.as_str()).collect::<Vec<_>>().join("、")),
                )),
                many => Err(io::Error::new(io::ErrorKind::InvalidInput, format!("会话片段 {q} 对应多个会话：{}", many.join("、")))),
            }
        }
    }
}

/// 读一个会话并诊断，按类型过滤后取前 `limit` 条（`limit` 夹在 1..=100）。
pub fn diagnose(sessions: &SessionStore, session_id: Option<&str>, kind: Option<DiagKind>, limit: usize) -> io::Result<Vec<Finding>> {
    let sid = pick_session(sessions, session_id)?;
    let frames = sessions.load(&sid)?;
    let report = diagnose_frames(&sid, &frames, &DiagOpts::default());
    Ok(report.findings.into_iter().filter(|f| kind.is_none_or(|k| f.kind == k)).take(limit.clamp(1, 100)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Map, json};

    const SID: &str = "s_0123456789abcdef";

    fn frame(seq: u64, t: u64, kind: &str, fields: Value) -> Frame {
        let fields: Map<String, Value> = fields.as_object().cloned().unwrap_or_default();
        Frame { seq, t, kind: kind.to_string(), fields }
    }

    fn call(seq: u64, id: &str, name: &str, args: Value) -> Frame {
        frame(seq, seq * 1000, "tool_call", json!({"callId": id, "name": name, "args": args}))
    }

    fn result(seq: u64, id: &str, content: &str) -> Frame {
        frame(seq, seq * 1000, "tool_result", json!({"callId": id, "name": "x", "content": content}))
    }

    fn say(seq: u64, text: &str) -> Frame {
        frame(seq, seq * 1000, "assistant", json!({"text": text}))
    }

    #[test]
    fn looks_failed_matches_desktop_rules_and_mobile_prefix() {
        assert!(looks_failed("[失败] 没有这个文件"));
        assert!(looks_failed("Error: boom"));
        assert!(looks_failed("ok\nTypeError: x is not a function"));
        assert!(looks_failed("[exit code: 2]"));
        assert!(looks_failed("读取失败：权限不够"));
        assert!(!looks_failed("一切正常"));
        // 只看开头 400 字
        let late = format!("{}Error: 太晚了", "正".repeat(500));
        assert!(!looks_failed(&late));
    }

    #[test]
    fn spin_needs_same_fingerprint_failing_in_a_row() {
        let mut fs = vec![frame(0, 0, "session", json!({}))];
        let mut seq = 1;
        for i in 0..3 {
            let id = format!("c{i}");
            fs.push(call(seq, &id, "read_file", json!({"path": "a.txt"})));
            fs.push(result(seq + 1, &id, "[失败] 没有这个文件"));
            seq += 2;
        }
        let r = diagnose_frames(SID, &fs, &DiagOpts::default());
        let spin: Vec<_> = r.findings.iter().filter(|f| f.kind == DiagKind::Spin).collect();
        assert_eq!(spin.len(), 1, "{r:?}");
        assert_eq!((spin[0].from_seq, spin[0].to_seq, spin[0].count), (1, 5, 3));
        assert_eq!(spin[0].ptr, format!("v4log:{SID}#seq=1-5"));
        assert!(spin[0].sample.as_deref().unwrap().starts_with("read_file::"));
    }

    #[test]
    fn spin_breaks_on_success_or_changed_args() {
        let fs = vec![
            call(1, "a", "grep", json!({"q": "x"})),
            result(2, "a", "[失败] 不行"),
            call(3, "b", "grep", json!({"q": "x"})),
            result(4, "b", "找到了"),
            call(5, "c", "grep", json!({"q": "x"})),
            result(6, "c", "[失败] 不行"),
            call(7, "d", "grep", json!({"q": "y"})),
            result(8, "d", "[失败] 不行"),
            call(9, "e", "grep", json!({"q": "y"})),
            result(10, "e", "[失败] 不行"),
        ];
        let r = diagnose_frames(SID, &fs, &DiagOpts::default());
        assert!(r.findings.iter().all(|f| f.kind != DiagKind::Spin), "{r:?}");
    }

    #[test]
    fn empty_run_of_short_assistant_outputs() {
        let mut fs: Vec<Frame> = (1..=4).map(|i| say(i, "嗯")).collect();
        fs.push(say(5, &"这是一段正常长度的回答，内容足够多，说的是事。".repeat(2)));
        fs.extend((6..=8).map(|i| say(i, "好")));
        let r = diagnose_frames(SID, &fs, &DiagOpts::default());
        let empty: Vec<_> = r.findings.iter().filter(|f| f.kind == DiagKind::Empty).collect();
        assert_eq!(empty.len(), 1, "后面只有 3 条，不够一段：{r:?}");
        assert_eq!((empty[0].from_seq, empty[0].to_seq, empty[0].count), (1, 4, 4));
        // 空字符串不算「几乎没内容」（那是没说话）
        let blank: Vec<Frame> = (1..=5).map(|i| say(i, "   ")).collect();
        assert!(diagnose_frames(SID, &blank, &DiagOpts::default()).findings.is_empty());
    }

    #[test]
    fn repeat_needs_long_identical_text_three_times() {
        let long = "同一段很长的话。".repeat(60);
        let other = "另一段很长的话。".repeat(60);
        let fs = vec![say(1, &long), say(2, &other), say(3, &long), result(4, "z", &long), say(5, &format!("{long}多一个字"))];
        let r = diagnose_frames(SID, &fs, &DiagOpts::default());
        let rep: Vec<_> = r.findings.iter().filter(|f| f.kind == DiagKind::Repeat).collect();
        assert_eq!(rep.len(), 1, "{r:?}");
        assert_eq!((rep[0].from_seq, rep[0].to_seq, rep[0].count), (1, 4, 3));
        // 太短的不算
        let short: Vec<Frame> = (1..=5).map(|i| say(i, "短句重复")).collect();
        assert!(diagnose_frames(SID, &short, &DiagOpts::default()).findings.iter().all(|f| f.kind != DiagKind::Repeat));
    }

    #[test]
    fn dup_is_reported_once_and_split_alive_vs_healed() {
        let long = "重影的长文本。".repeat(80);
        // seq 3 被写了三次：重复判定要先剔掉它，只报在 dup 这一档
        let mut fs = vec![say(1, "开始"), say(2, "继续"), say(3, &long), say(3, &long), say(3, &long)];
        fs.push(frame(4, 4000, "user", json!({"text": "后来"})));
        let r = diagnose_frames(SID, &fs, &DiagOpts::default());
        assert!(r.findings.iter().all(|f| f.kind != DiagKind::Repeat), "{r:?}");
        let dup: Vec<_> = r.findings.iter().filter(|f| f.kind == DiagKind::Dup).collect();
        assert_eq!(dup.len(), 1);
        assert_eq!((dup[0].from_seq, dup[0].to_seq, dup[0].count), (3, 3, 2));
        assert_eq!(dup[0].alive, Some(true), "最后一条重复离最后一帧不到 30 分钟");
        assert_eq!(dup[0].ptr, format!("v4log:{SID}#seq=3"));
        // 两小时后才有新帧：判为已经止血
        let mut healed = fs.clone();
        healed.push(frame(5, 2 * 3_600_000 + 3000, "user", json!({"text": "两小时后"})));
        let r = diagnose_frames(SID, &healed, &DiagOpts::default());
        let d = r.findings.iter().find(|f| f.kind == DiagKind::Dup).unwrap();
        assert_eq!(d.alive, Some(false));
        assert!(d.summary.contains("已经止血"), "{}", d.summary);
    }

    #[test]
    fn findings_sorted_by_count_then_position_and_counted_by_kind() {
        let mut fs: Vec<Frame> = (1..=5).map(|i| say(i, "嗯")).collect();
        for i in 0..3u64 {
            let id = format!("c{i}");
            fs.push(call(10 + i * 2, &id, "x", json!({})));
            fs.push(result(11 + i * 2, &id, "Error: x"));
        }
        let r = diagnose_frames(SID, &fs, &DiagOpts::default());
        assert_eq!(r.findings.iter().map(|f| f.kind).collect::<Vec<_>>(), vec![DiagKind::Empty, DiagKind::Spin]);
        assert_eq!(r.by_kind.get("empty"), Some(&1));
        assert_eq!(r.by_kind.get("spin"), Some(&1));
        assert_eq!(r.frames, fs.len());
    }

    #[test]
    fn empty_input_is_fine() {
        let r = diagnose_frames(SID, &[], &DiagOpts::default());
        assert!(r.findings.is_empty());
        assert_eq!(r.frames, 0);
    }

    #[test]
    fn kind_parse_round_trips() {
        for k in [DiagKind::Spin, DiagKind::Empty, DiagKind::Repeat, DiagKind::Dup] {
            assert_eq!(DiagKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(DiagKind::parse(" SPIN "), Some(DiagKind::Spin));
        assert_eq!(DiagKind::parse("loop"), None);
    }

    mod store {
        use super::super::*;
        use crate::paths::Paths;
        use crate::session::FrameType;
        use serde_json::{Map, json};

        fn store() -> (tempfile::TempDir, SessionStore) {
            let d = tempfile::tempdir().unwrap();
            let paths = Paths::new(d.path().join("data"), d.path().join("cache")).unwrap();
            (d, SessionStore::new(paths))
        }

        fn say(s: &SessionStore, sid: &str, text: &str) {
            let mut m = Map::new();
            m.insert("text".into(), json!(text));
            s.append(sid, FrameType::Assistant, m).unwrap();
        }

        #[test]
        fn picks_latest_or_fragment_and_filters_kind() {
            let (_d, s) = store();
            assert_eq!(pick_session(&s, None).unwrap_err().kind(), io::ErrorKind::NotFound);
            let a = s.create(Some("甲")).unwrap().id;
            for _ in 0..4 {
                say(&s, &a, "嗯");
            }
            let got = diagnose(&s, Some(&a), None, 10).unwrap();
            assert_eq!(got.len(), 1);
            assert_eq!(got[0].kind, DiagKind::Empty);
            assert_eq!(got[0].session_id, a);
            // 片段
            let frag = &a[2..10];
            assert_eq!(pick_session(&s, Some(frag)).unwrap(), a);
            // 按类型过滤
            assert!(diagnose(&s, Some(&a), Some(DiagKind::Spin), 10).unwrap().is_empty());
            // 不存在
            assert_eq!(pick_session(&s, Some("s_ffffffffffffffff")).unwrap_err().kind(), io::ErrorKind::NotFound);
            // 不给会话：挑最近更新的
            assert_eq!(pick_session(&s, None).unwrap(), a);
        }
    }
}
