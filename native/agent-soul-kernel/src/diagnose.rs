use serde::de::{IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

#[derive(Clone, Debug, Serialize)]
pub struct Candidate {
    pub kind: String,
    pub from: i64,
    pub to: i64,
    pub door: Vec<String>,
    pub count: usize,
    pub why: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alive: Option<bool>,
}

#[derive(Clone, Debug, Serialize)]
pub struct DiagnoseReport {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    pub frames: usize,
    pub candidates: Vec<Candidate>,
    pub stats: DiagnoseStats,
}

#[derive(Clone, Debug, Serialize)]
pub struct DiagnoseStats {
    pub total: usize,
    #[serde(rename = "byKind")]
    pub by_kind: HashMap<String, usize>,
    pub scanned: usize,
}

struct LightFrame {
    seq: i64,
    t: Option<i64>,
    kind: String,
    meta_seq: Option<i64>,
    call_id: Option<String>,
    call_fp: Option<String>,
    failed_result: bool,
    assistant_non_ws_len: usize,
    repeat_fp: Option<String>,
    repeat_len: usize,
}

fn de_opt_string_lossy<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    struct OptStringVisitor;
    impl<'de> Visitor<'de> for OptStringVisitor {
        type Value = Option<String>;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("an optional string")
        }
        fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }
        fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
            Ok(Some(v))
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<Self::Value, D2::Error> {
            d.deserialize_any(self)
        }
        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(None)
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(None)
        }
    }
    deserializer.deserialize_any(OptStringVisitor)
}

fn de_opt_i64_lossy<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: Deserializer<'de>,
{
    struct OptI64Visitor;
    impl<'de> Visitor<'de> for OptI64Visitor {
        type Value = Option<i64>;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("an optional integer")
        }
        fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
            Ok(Some(v))
        }
        fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
            Ok(i64::try_from(v).ok())
        }
        fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
            Ok(if v.is_finite() { Some(v as i64) } else { None })
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<Self::Value, D2::Error> {
            d.deserialize_any(self)
        }
        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
            Ok(v.parse::<i64>().ok())
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(None)
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(None)
        }
    }
    deserializer.deserialize_any(OptI64Visitor)
}

#[derive(Deserialize)]
struct StreamMeta {
    #[serde(default, deserialize_with = "de_opt_i64_lossy")]
    seq: Option<i64>,
}

fn de_opt_meta_lossy<'de, D>(deserializer: D) -> Result<Option<StreamMeta>, D::Error>
where
    D: Deserializer<'de>,
{
    struct OptMetaVisitor;
    impl<'de> Visitor<'de> for OptMetaVisitor {
        type Value = Option<StreamMeta>;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("an optional meta object")
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<Self::Value, D2::Error> {
            d.deserialize_any(self)
        }
        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(None)
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut seq_val: Option<i64> = None;
            while let Some(key) = map.next_key::<Cow<'de, str>>()? {
                if key == "seq" {
                    seq_val = map.next_value::<LossyOptI64>()?.0;
                } else {
                    let _ = map.next_value::<IgnoredAny>()?;
                }
            }
            Ok(Some(StreamMeta { seq: seq_val }))
        }
    }
    deserializer.deserialize_any(OptMetaVisitor)
}

struct LossyOptI64(Option<i64>);
impl<'de> Deserialize<'de> for LossyOptI64 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        de_opt_i64_lossy(deserializer).map(LossyOptI64)
    }
}

/// Strongly-typed lightweight frame representation for streaming diagnose.
/// Unknown/heavy fields (e.g. reasoning, messages, attachments) are skipped directly
/// without allocating a `serde_json::Value` DOM tree.
#[derive(Deserialize)]
struct StreamFrame<'a> {
    #[serde(rename = "type", default, deserialize_with = "de_opt_string_lossy")]
    kind: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_lossy")]
    id: Option<String>,
    #[serde(default, deserialize_with = "de_opt_i64_lossy")]
    seq: Option<i64>,
    #[serde(default, deserialize_with = "de_opt_i64_lossy")]
    t: Option<i64>,
    #[serde(default, deserialize_with = "de_opt_meta_lossy")]
    meta: Option<StreamMeta>,
    #[serde(rename = "callId", default, deserialize_with = "de_opt_string_lossy")]
    call_id: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_lossy")]
    name: Option<String>,
    #[serde(borrow, default)]
    args: Option<&'a RawValue>,
    #[serde(default, deserialize_with = "de_opt_string_lossy")]
    content: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_lossy")]
    text: Option<String>,
}

fn extract_args_prefix(raw: Option<&RawValue>, max_chars: usize) -> String {
    let Some(rv) = raw else {
        return "{}".to_string();
    };
    let s = rv.get().trim();
    if s.is_empty() || s == "null" {
        return "{}".to_string();
    }
    if s.starts_with('"') {
        if let Ok(decoded) = serde_json::from_str::<Cow<'_, str>>(s) {
            return decoded.chars().take(max_chars).collect();
        }
    }
    s.chars().take(max_chars).collect()
}

fn looks_failed(s: &str) -> bool {
    let end = s
        .char_indices()
        .nth(400)
        .map(|(idx, _)| idx)
        .unwrap_or(s.len());
    let slice = s.get(..end).unwrap_or(s);
    for line in slice.lines() {
        let tr = line.trim_start();
        if tr.starts_with('✗')
            || tr.starts_with("Error")
            || tr.starts_with("TypeError")
            || tr.starts_with("SyntaxError")
            || tr.starts_with("ReferenceError")
            || tr.starts_with("RangeError")
        {
            return true;
        }
    }
    if let Some(pos) = slice.find("[exit code: ") {
        if let Some(rest) = slice.get(pos + 12..) {
            if let Some(ch) = rest.chars().next() {
                if ('1'..='9').contains(&ch) {
                    return true;
                }
            }
        }
    }
    for kw in [
        "Cannot find",
        "not found",
        "ENOENT",
        "EACCES",
        "is not defined",
        "is not a function",
        "失败:",
        "失败：",
        "错误:",
        "错误：",
    ] {
        if slice.contains(kw) {
            return true;
        }
    }
    false
}

/// Streaming fingerprint using O(1) memory instead of materializing the full whitespace-normalized string.
fn text_fingerprint(s: &str) -> String {
    let mut prefix = String::with_capacity(256);
    let mut prefix_chars = 0usize;
    let mut total_chars = 0usize;
    let mut first_word = true;

    for word in s.split_whitespace() {
        if !first_word {
            total_chars += 1;
            if prefix_chars < 200 {
                prefix.push(' ');
                prefix_chars += 1;
            }
        }
        first_word = false;
        for ch in word.chars() {
            total_chars += 1;
            if prefix_chars < 200 {
                prefix.push(ch);
                prefix_chars += 1;
            }
        }
    }
    format!("{}#{}", prefix, total_chars)
}

pub fn diagnose_session_file(frames_path: &Path) -> Result<DiagnoseReport, String> {
    let f = File::open(frames_path).map_err(|e| format!("打不开 frames.jsonl: {}", e))?;
    let mut reader = BufReader::with_capacity(256 * 1024, f);
    let mut sid = String::new();
    let mut frames: Vec<LightFrame> = Vec::new();
    let mut by_call: HashMap<String, bool> = HashMap::new();
    let mut line_buf = String::with_capacity(8192);

    while let Ok(n) = reader.read_line(&mut line_buf) {
        if n == 0 {
            break;
        }
        let trimmed = line_buf.trim();
        if !trimmed.is_empty() {
            if let Ok(parsed) = serde_json::from_str::<StreamFrame<'_>>(trimmed) {
                let kind = parsed.kind.unwrap_or_default();
                if sid.is_empty() && kind == "session" {
                    if let Some(id) = parsed.id {
                        sid = id;
                    }
                }
                let seq = parsed.seq.unwrap_or(frames.len() as i64);
                let t = parsed.t;
                let meta_seq = parsed.meta.and_then(|m| m.seq);

                let mut call_id = None;
                let mut call_fp = None;
                let mut failed_result = false;
                let mut assistant_non_ws_len = 0usize;
                let mut repeat_fp = None;
                let mut repeat_len = 0usize;

                if kind == "tool_call" {
                    call_id = parsed.call_id;
                    let name = parsed.name.as_deref().unwrap_or("?");
                    let prefix = extract_args_prefix(parsed.args, 200);
                    call_fp = Some(format!("{}::{}", name, prefix));
                } else if kind == "tool_result" {
                    let raw = parsed
                        .content
                        .as_deref()
                        .or(parsed.text.as_deref())
                        .unwrap_or("");
                    failed_result = looks_failed(raw);
                    if let Some(cid) = parsed.call_id {
                        by_call.insert(cid, failed_result);
                    }
                    let char_len = raw.chars().count();
                    if char_len >= 400 {
                        repeat_fp = Some(text_fingerprint(raw));
                        repeat_len = char_len;
                    }
                } else if kind == "assistant" {
                    let txt = parsed.text.as_deref().unwrap_or("");
                    assistant_non_ws_len = txt.chars().filter(|c| !c.is_whitespace()).count();
                    let char_len = txt.chars().count();
                    if char_len >= 400 {
                        repeat_fp = Some(text_fingerprint(txt));
                        repeat_len = char_len;
                    }
                }

                frames.push(LightFrame {
                    seq,
                    t,
                    kind,
                    meta_seq,
                    call_id,
                    call_fp,
                    failed_result,
                    assistant_non_ws_len,
                    repeat_fp,
                    repeat_len,
                });
            }
        }
        line_buf.clear();
    }

    if sid.is_empty() {
        if let Some(parent_name) = frames_path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
        {
            sid = parent_name.to_string();
        }
    }

    let door =
        |f: &LightFrame| -> Option<String> { f.meta_seq.map(|n| format!("log:{}#seq={}", sid, n)) };
    let mut candidates: Vec<Candidate> = Vec::new();

    // ① 绕圈
    {
        let mut run: Vec<&LightFrame> = Vec::new();
        let mut last_fp: Option<&str> = None;
        let flush =
            |run: &mut Vec<&LightFrame>, last_fp: Option<&str>, out: &mut Vec<Candidate>| {
                if run.len() >= 3 {
                    if let (Some(&first), Some(&last)) = (run.first(), run.last()) {
                        let doors = [door(first), door(last)].into_iter().flatten().collect();
                        out.push(Candidate {
                            kind: "spin".to_string(),
                            from: first.seq,
                            to: last.seq,
                            door: doors,
                            count: run.len(),
                            why: format!("同一调用连续失败 {} 次，中间没换办法", run.len()),
                            sample: last_fp.map(|s| s.chars().take(100).collect()),
                            alive: None,
                        });
                    }
                }
                run.clear();
            };
        for f in &frames {
            if f.kind != "tool_call" {
                continue;
            }
            let failed = f
                .call_id
                .as_ref()
                .and_then(|id| by_call.get(id).copied())
                .unwrap_or(false);
            let fp = f.call_fp.as_deref();
            if failed && fp.is_some() && fp == last_fp {
                run.push(f);
            } else {
                flush(&mut run, last_fp, &mut candidates);
                if failed {
                    run.push(f);
                    last_fp = fp;
                } else {
                    last_fp = None;
                }
            }
        }
        flush(&mut run, last_fp, &mut candidates);
    }

    // ② 空转
    {
        let mut run: Vec<&LightFrame> = Vec::new();
        let flush = |run: &mut Vec<&LightFrame>, out: &mut Vec<Candidate>| {
            if run.len() >= 4 {
                if let (Some(&first), Some(&last)) = (run.first(), run.last()) {
                    let doors = [door(first), door(last)].into_iter().flatten().collect();
                    out.push(Candidate {
                        kind: "empty".to_string(),
                        from: first.seq,
                        to: last.seq,
                        door: doors,
                        count: run.len(),
                        why: format!("连续 {} 条输出少于 24 字（在说话，但没在说事）", run.len()),
                        sample: None,
                        alive: None,
                    });
                }
            }
            run.clear();
        };
        for f in &frames {
            if f.kind != "assistant" {
                continue;
            }
            if f.assistant_non_ws_len > 0 && f.assistant_non_ws_len < 24 {
                run.push(f);
            } else {
                flush(&mut run, &mut candidates);
            }
        }
        flush(&mut run, &mut candidates);
    }

    // ③ 重复（先剔除重影 seq）
    let mut seq_counts: HashMap<i64, Vec<usize>> = HashMap::new();
    for (idx, f) in frames.iter().enumerate() {
        if let Some(ms) = f.meta_seq {
            seq_counts.entry(ms).or_default().push(idx);
        }
    }
    let dup_seq_set: HashSet<i64> = seq_counts
        .iter()
        .filter(|(_, idxs)| idxs.len() > 1)
        .map(|(k, _)| *k)
        .collect();

    {
        let mut seen: HashMap<&str, Vec<&LightFrame>> = HashMap::new();
        for f in &frames {
            if f.kind != "assistant" && f.kind != "tool_result" {
                continue;
            }
            if let Some(ms) = f.meta_seq {
                if dup_seq_set.contains(&ms) {
                    continue;
                }
            }
            let Some(fp) = f.repeat_fp.as_deref() else {
                continue;
            };
            seen.entry(fp).or_default().push(f);
        }
        for (fp, arr) in seen {
            if arr.len() >= 3 {
                if let (Some(&first), Some(&last)) = (arr.first(), arr.last()) {
                    let doors = [door(first), door(last)].into_iter().flatten().collect();
                    candidates.push(Candidate {
                        kind: "repeat".to_string(),
                        from: first.seq,
                        to: last.seq,
                        door: doors,
                        count: arr.len(),
                        why: format!(
                            "同一段文字出现 {} 次（各 {} 字）",
                            arr.len(),
                            first.repeat_len
                        ),
                        sample: Some(fp.chars().take(90).collect()),
                        alive: None,
                    });
                }
            }
        }
    }

    // ④ 重影
    if !dup_seq_set.is_empty() {
        let mut dup_count = 0usize;
        let mut min_dup = i64::MAX;
        let mut max_dup = i64::MIN;
        let mut max_seq = i64::MIN;
        let mut last_t = 0i64;
        let mut dup_last_t = 0i64;

        for f in &frames {
            if let Some(t) = f.t {
                if t > last_t {
                    last_t = t;
                }
            }
            if let Some(ms) = f.meta_seq {
                if ms > max_seq {
                    max_seq = ms;
                }
            }
        }
        for (ms, idxs) in &seq_counts {
            if idxs.len() > 1 {
                dup_count += idxs.len() - 1;
                if *ms < min_dup {
                    min_dup = *ms;
                }
                if *ms > max_dup {
                    max_dup = *ms;
                }
                for &idx in idxs {
                    if let Some(t) = frames.get(idx).and_then(|f| f.t) {
                        if t > dup_last_t {
                            dup_last_t = t;
                        }
                    }
                }
            }
        }
        let gap_min = if last_t > 0 && dup_last_t > 0 {
            Some(((last_t - dup_last_t) as f64 / 60000.0).round() as i64)
        } else {
            None
        };
        let alive = gap_min.map(|g| g <= 30).unwrap_or(false);
        let why = if alive {
            format!(
                "{} 帧被重复写入，且**最近 {} 分钟还有新的** —— 去查同步器",
                dup_count,
                gap_min.unwrap_or(0)
            )
        } else {
            let hrs = gap_min
                .map(|g| (g as f64 / 60.0).round() as i64)
                .unwrap_or(0);
            format!(
                "{} 帧被重复写入，但**已经止血**（最后一条重复在 {} 小时前；最大重复 seq {} / 全局 {}）—— 历史，本库只追加，清不掉也不该清",
                dup_count, hrs, max_dup, max_seq
            )
        };
        candidates.push(Candidate {
            kind: "dup".to_string(),
            from: min_dup,
            to: max_dup,
            door: vec![format!("log:{}#seq={}", sid, min_dup)],
            count: dup_count,
            why,
            sample: None,
            alive: Some(alive),
        });
    }

    let _failed_count = frames.iter().filter(|f| f.failed_result).count();
    candidates.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.from.cmp(&b.from))
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.to.cmp(&b.to))
    });

    let mut by_kind: HashMap<String, usize> = HashMap::new();
    for c in &candidates {
        *by_kind.entry(c.kind.clone()).or_insert(0) += 1;
    }

    Ok(DiagnoseReport {
        session_id: sid,
        frames: frames.len(),
        stats: DiagnoseStats {
            total: candidates.len(),
            by_kind,
            scanned: frames.len(),
        },
        candidates,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn test_text_fingerprint_streaming_matches_normalized_semantics() {
        assert_eq!(
            text_fingerprint("  hello   world\n\tfoo "),
            "hello world foo#15"
        );
        assert_eq!(text_fingerprint("   "), "#0");
        let long = "a ".repeat(300);
        let fp = text_fingerprint(&long);
        assert!(fp.ends_with("#599"));
        let prefix = fp.split('#').next().unwrap_or("");
        assert_eq!(prefix.chars().count(), 200);
    }

    #[test]
    fn test_streaming_diagnose_all_kinds_and_malformed_tolerance() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "as-kernel-diag-test-{}-{}",
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let fp = dir.join("frames.jsonl");
        let mut f = File::create(&fp).expect("create");

        writeln!(
            f,
            "{{\"seq\":0,\"t\":1000,\"type\":\"session\",\"id\":\"s_diag_1\",\"extraBig\":{{\"nested\":[1,2,3]}}}}"
        )
        .expect("w");
        // Malformed line & non-string content/meta should not panic or break parsing
        writeln!(f, "{{not valid json").expect("w");
        writeln!(
            f,
            "{{\"seq\":1,\"t\":1001,\"type\":\"tool_result\",\"callId\":\"x\",\"content\":[{{\"type\":\"text\"}}],\"meta\":\"bad\"}}"
        )
        .expect("w");

        // Spin: 3 consecutive identical failing tool calls
        for i in 0..3 {
            writeln!(
                f,
                "{{\"seq\":{},\"t\":{},\"type\":\"tool_call\",\"callId\":\"c{}\",\"name\":\"read_file\",\"args\":{{\"path\":\"a.txt\"}},\"meta\":{{\"seq\":{}}}}}",
                10 + i * 2,
                2000 + i * 10,
                i,
                100 + i
            )
            .expect("w");
            writeln!(
                f,
                "{{\"seq\":{},\"t\":{},\"type\":\"tool_result\",\"callId\":\"c{}\",\"content\":\"Error: ENOENT not found\",\"meta\":{{\"seq\":{}}}}}",
                11 + i * 2,
                2005 + i * 10,
                i,
                200 + i
            )
            .expect("w");
        }

        // Empty: 4 consecutive short assistant outputs
        for i in 0..4 {
            writeln!(
                f,
                "{{\"seq\":{},\"t\":{},\"type\":\"assistant\",\"text\":\"收到。\",\"meta\":{{\"seq\":{}}}}}",
                30 + i,
                3000 + i * 10,
                300 + i
            )
            .expect("w");
        }

        // Repeat: 3 identical long assistant outputs (>= 400 chars)
        let repeated = "重复内容段落用于触发诊断检测。".repeat(35);
        for i in 0..3 {
            writeln!(
                f,
                "{{\"seq\":{},\"t\":{},\"type\":\"assistant\",\"text\":{},\"meta\":{{\"seq\":{}}}}}",
                40 + i,
                4000 + i * 10,
                serde_json::to_string(&repeated).expect("json"),
                400 + i
            )
            .expect("w");
        }

        // Dup: duplicate meta.seq = 500
        writeln!(
            f,
            "{{\"seq\":50,\"t\":5000,\"type\":\"user\",\"text\":\"dup1\",\"meta\":{{\"seq\":500}}}}"
        )
        .expect("w");
        writeln!(
            f,
            "{{\"seq\":51,\"t\":5010,\"type\":\"user\",\"text\":\"dup2\",\"meta\":{{\"seq\":500}}}}"
        )
        .expect("w");

        let rep = diagnose_session_file(&fp).expect("diagnose ok");
        assert_eq!(rep.session_id, "s_diag_1");
        assert_eq!(rep.stats.by_kind.get("spin"), Some(&1));
        assert_eq!(rep.stats.by_kind.get("empty"), Some(&1));
        assert_eq!(rep.stats.by_kind.get("repeat"), Some(&1));
        assert_eq!(rep.stats.by_kind.get("dup"), Some(&1));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
