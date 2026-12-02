use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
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

fn looks_failed(s: &str) -> bool {
    let slice: String = s.chars().take(400).collect();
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
    if slice.contains("[exit code: ") {
        if let Some(pos) = slice.find("[exit code: ") {
            if let Some(ch) = slice[pos + 12..].chars().next() {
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

fn text_fingerprint(s: &str) -> String {
    let normalized = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let prefix: String = normalized.chars().take(200).collect();
    format!("{}#{}", prefix, normalized.chars().count())
}

pub fn diagnose_session_file(frames_path: &Path) -> Result<DiagnoseReport, String> {
    let f = File::open(frames_path).map_err(|e| format!("打不开 frames.jsonl: {}", e))?;
    let reader = BufReader::with_capacity(256 * 1024, f);
    let mut sid = String::new();
    let mut frames: Vec<LightFrame> = Vec::new();
    let mut by_call: HashMap<String, bool> = HashMap::new();

    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let kind = v.get("type").and_then(|x| x.as_str()).unwrap_or("").to_string();
        if sid.is_empty() && kind == "session" {
            if let Some(id) = v.get("id").and_then(|x| x.as_str()) {
                sid = id.to_string();
            }
        }
        let seq = v.get("seq").and_then(|x| x.as_i64()).unwrap_or(frames.len() as i64);
        let t = v.get("t").and_then(|x| x.as_i64());
        let meta_seq = v.get("meta").and_then(|m| m.get("seq")).and_then(|x| x.as_i64());

        let mut call_id = None;
        let mut call_fp = None;
        let mut failed_result = false;
        let mut assistant_non_ws_len = 0usize;
        let mut repeat_fp = None;
        let mut repeat_len = 0usize;

        if kind == "tool_call" {
            call_id = v.get("callId").and_then(|x| x.as_str()).map(|s| s.to_string());
            let name = v.get("name").and_then(|x| x.as_str()).unwrap_or("?");
            let raw_args = match v.get("args") {
                Some(Value::String(s)) => s.clone(),
                Some(other) => other.to_string(),
                None => "{}".to_string(),
            };
            let prefix: String = raw_args.chars().take(200).collect();
            call_fp = Some(format!("{}::{}", name, prefix));
        } else if kind == "tool_result" {
            let cid = v.get("callId").and_then(|x| x.as_str()).map(|s| s.to_string());
            let raw = v
                .get("content")
                .or_else(|| v.get("text"))
                .and_then(|x| x.as_str())
                .unwrap_or("");
            failed_result = looks_failed(raw);
            if let Some(c) = cid {
                by_call.insert(c, failed_result);
            }
            let char_len = raw.chars().count();
            if char_len >= 400 {
                repeat_fp = Some(text_fingerprint(raw));
                repeat_len = char_len;
            }
        } else if kind == "assistant" {
            let txt = v.get("text").and_then(|x| x.as_str()).unwrap_or("");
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

    let door = |f: &LightFrame| -> Option<String> {
        f.meta_seq.map(|n| format!("log:{}#seq={}", sid, n))
    };
    let mut candidates: Vec<Candidate> = Vec::new();

    // ① 绕圈
    {
        let mut run: Vec<&LightFrame> = Vec::new();
        let mut last_fp: Option<&str> = None;
        let flush = |run: &mut Vec<&LightFrame>, last_fp: Option<&str>, out: &mut Vec<Candidate>| {
            if run.len() >= 3 {
                let first = run[0];
                let last = run[run.len() - 1];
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
                let first = run[0];
                let last = run[run.len() - 1];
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
            let Some(fp) = f.repeat_fp.as_deref() else { continue };
            seen.entry(fp).or_default().push(f);
        }
        for (fp, arr) in seen {
            if arr.len() >= 3 {
                let first = arr[0];
                let last = arr[arr.len() - 1];
                let doors = [door(first), door(last)].into_iter().flatten().collect();
                candidates.push(Candidate {
                    kind: "repeat".to_string(),
                    from: first.seq,
                    to: last.seq,
                    door: doors,
                    count: arr.len(),
                    why: format!("同一段文字出现 {} 次（各 {} 字）", arr.len(), first.repeat_len),
                    sample: Some(fp.chars().take(90).collect()),
                    alive: None,
                });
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
                if *ms < min_dup { min_dup = *ms; }
                if *ms > max_dup { max_dup = *ms; }
                for &idx in idxs {
                    if let Some(t) = frames[idx].t {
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
            format!("{} 帧被重复写入，且**最近 {} 分钟还有新的** —— 去查同步器", dup_count, gap_min.unwrap_or(0))
        } else {
            let hrs = gap_min.map(|g| (g as f64 / 60.0).round() as i64).unwrap_or(0);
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

    let _ = frames.iter().filter(|f| f.failed_result).count();
    candidates.sort_by(|a, b| b.count.cmp(&a.count).then(a.from.cmp(&b.from)));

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
