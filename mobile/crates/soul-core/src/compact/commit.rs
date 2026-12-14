//! 压缩计划与落盘（移植电脑端 2.5.0 `src/agent/context-manager.mjs` 的 `selectActiveWindowFrames`、
//! `findSafeCutIndex`、`planNativeCompaction`、`commitNativeCompaction`，规格 §4、§5、§11）。
//!
//! 只追加，不改旧帧：先写 sidecar，再追加 summary 帧，再追加 event 帧；三步之间没有事务，中途失败时前面写的保留（同电脑端）。
//! 键序说明：帧字段经 `SessionStore::append` 进 `serde_json::Map`，本工作区没开 `preserve_order`，
//! 落盘时 `seq / t / type` 之后的键按字母序排，和电脑端的插入序不同；字段与取值一致，读回不受影响。

use std::io;

use serde_json::{Map, Value, json};

use super::CompactOutcome;
use super::text::{field, js_number};
use super::threads::{SIDECAR_FILE, ThreadState, save_sidecar};
use super::timeline::{FORMAT, TimelineState};
use super::tokens::{estimate_segmented_tokens, frame_tokens};
use crate::session::{Frame, FrameType, SessionStore};

const DIALOG_FRAME_TYPES: [&str; 6] = ["user", "assistant", "tool_call", "tool_result", "system", "summary"];

fn is_dialog_type(f: &Frame) -> bool {
    DIALOG_FRAME_TYPES.contains(&f.kind.as_str())
}

fn is_checkpoint(f: &Frame) -> bool {
    f.kind == "summary" && f.sub_kind() != Some("dejavu-continuity")
}

/// `selectActiveWindowFrames`：从最近一个检查点起的活跃窗口（检查点放在首位），去掉开头孤立的 tool_result。
pub fn select_active_window<'a>(frames: &[&'a Frame]) -> Vec<&'a Frame> {
    let list: Vec<&Frame> = frames.iter().copied().filter(|f| f.kind != "session").collect();
    let Some(ci) = list.iter().rposition(|f| is_checkpoint(f)) else {
        return list.into_iter().filter(|f| is_dialog_type(f)).collect();
    };
    let cp = list[ci];
    let covered_to = js_number(field(cp, "coveredToSeq"));
    let mut after: Vec<&Frame> = if covered_to.is_finite() {
        list.iter()
            .enumerate()
            .filter(|(i, f)| *i != ci && f.kind != "summary" && (f.seq as f64) > covered_to && is_dialog_type(f))
            .map(|(_, f)| *f)
            .collect()
    } else {
        list[ci + 1..].iter().copied().filter(|f| is_dialog_type(f)).collect()
    };
    let lead = after.iter().take_while(|f| f.kind == "tool_result").count();
    after.drain(..lead);
    std::iter::once(cp).chain(after).collect()
}

/// `findSafeCutIndex`：不把 tool_call 和它的 tool_result 拆开，热尾不以孤立的 tool_result 开头。
pub fn find_safe_cut_index(active: &[&Frame], target_cut: usize, min_tail: usize) -> usize {
    let n = active.len();
    let hi = (n as i64 - min_tail as i64).max(1);
    let cut = (target_cut as i64).min(hi).max(1) as usize;
    if cut < n && active[cut].kind == "tool_result" {
        let mut back = cut;
        while back > 0 && matches!(active[back].kind.as_str(), "tool_result" | "tool_call") {
            back -= 1;
        }
        if back > 0 {
            let cand = back + 1;
            if cand >= 1 && cand < n && active[cand].kind != "tool_result" {
                return cand;
            }
        }
        let mut fwd = cut;
        while fwd < n && active[fwd].kind == "tool_result" {
            fwd += 1;
        }
        if fwd < n {
            return fwd;
        }
    }
    cut
}

/// 一次压缩的计划。
pub struct Plan<'a> {
    pub sid: String,
    pub active: Vec<&'a Frame>,
    pub cut: usize,
    pub covered_from_seq: i64,
    pub covered_to_seq: i64,
    pub tail_start_seq: Option<i64>,
    pub before_tokens: u64,
    pub tail_tokens: u64,
    pub reason: String,
}

impl<'a> Plan<'a> {
    pub fn to_compact(&self) -> &[&'a Frame] {
        &self.active[..self.cut]
    }

    pub fn tail_kept(&self) -> &[&'a Frame] {
        &self.active[self.cut..]
    }
}

pub enum Planned<'a> {
    /// 不压：`below-min-frames` / `no-safe-cut-point`。
    Skip(CompactOutcome),
    Ready(Plan<'a>),
}

fn skip(reason: &str, keep_tail: usize) -> Planned<'static> {
    Planned::Skip(CompactOutcome { reason: reason.into(), kept_tail_frames: keep_tail as u32, ..CompactOutcome::default() })
}

/// `planNativeCompaction`（不含读帧）。`keep_tail_frames` 为 0 按 12 算（JS 的 `|| 12`），`ratio` 为 0 / NaN 按 0.5 算。
pub fn plan<'a>(sid: &str, raw: &[&'a Frame], reason: &str, keep_tail_frames: usize, ratio: f64, force: bool) -> Planned<'a> {
    let active = select_active_window(raw);
    let total = active.len();
    let mut keep_tail = (if keep_tail_frames == 0 { 12 } else { keep_tail_frames }).max(2);
    if force && total >= 4 && total <= keep_tail {
        keep_tail = (total / 2).max(2);
    }
    if total <= keep_tail {
        return skip("below-min-frames", keep_tail);
    }
    let r = if ratio == 0.0 || ratio.is_nan() { 0.5 } else { ratio };
    let safe_ratio = if r.is_finite() { r.clamp(0.2, 0.85) } else { 0.2 };
    let desired = ((total - keep_tail) as f64).min((total as f64 * safe_ratio).ceil()).max(1.0) as usize;
    let cut = find_safe_cut_index(&active, desired, keep_tail.min((total - 1).max(1)));
    if cut == 0 || cut >= total {
        return skip("no-safe-cut-point", keep_tail);
    }
    let (first, last) = (active[0], active[cut - 1]);
    let fin = |f: &Frame, k: &str| Some(js_number(field(f, k))).filter(|x| x.is_finite()).map(|x| x as i64);
    let covered_from_seq = if first.kind == "summary" { fin(first, "coveredFromSeq") } else { None }.unwrap_or(first.seq as i64);
    let covered_to_seq = if last.kind == "summary" { fin(last, "coveredToSeq") } else { None }.unwrap_or(last.seq as i64);
    let tail_start_seq = active.get(cut).map(|f| f.seq as i64);
    let before_tokens = active.iter().map(|f| frame_tokens(f)).sum();
    let tail_tokens = active[cut..].iter().map(|f| frame_tokens(f)).sum();
    Planned::Ready(Plan {
        sid: sid.to_string(),
        active,
        cut,
        covered_from_seq,
        covered_to_seq,
        tail_start_seq,
        before_tokens,
        tail_tokens,
        reason: if reason.is_empty() { "manual".into() } else { reason.to_string() },
    })
}

fn iso_utc(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).unwrap_or_default().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// `commitNativeCompaction`：写 sidecar → 追加 summary 帧 → 追加 event 帧。
pub fn commit(store: &SessionStore, plan: &Plan<'_>, summary_text: &str, ts: &TimelineState, working: &ThreadState, now_ms: i64) -> io::Result<CompactOutcome> {
    let summary_tokens = estimate_segmented_tokens(summary_text);
    let after_tokens = summary_tokens + plan.tail_tokens;
    let saved_tokens = plan.before_tokens.saturating_sub(after_tokens);
    let ptr = format!("v4log:{}#seq={}-{}", plan.sid, plan.covered_from_seq, plan.covered_to_seq);
    let meta = &ts.model_fill_meta;
    let telemetry = json!({
        "format": FORMAT,
        "threadCount": ts.threads.len(),
        "eventCount": ts.events.len(),
        "flipCount": ts.flips.len(),
        "usedModel": meta.used_model,
        "degraded": meta.degraded,
        "degradeReason": meta.degrade_reason.clone().filter(|r| !r.is_empty()),
        "rejectedFields": meta.rejected_fields,
        "summaryTokens": summary_tokens,
    });
    let (compacted, kept) = (plan.to_compact().len(), plan.tail_kept().len());

    // ① sidecar：写不进去只告警（电脑端同样吞掉错误）
    let sidecar = store.dir(&plan.sid)?.join(SIDECAR_FILE);
    if let Err(e) = save_sidecar(&sidecar, working, now_ms) {
        tracing::warn!("会话 {} 的线索 sidecar 写不进去：{e}", plan.sid);
    }

    // ② summary 帧
    let mut s = Map::new();
    s.insert("text".into(), json!(summary_text));
    s.insert("kind".into(), json!("native-checkpoint"));
    s.insert("format".into(), json!(FORMAT));
    s.insert("reason".into(), json!(plan.reason));
    s.insert("coveredFromSeq".into(), json!(plan.covered_from_seq));
    s.insert("coveredToSeq".into(), json!(plan.covered_to_seq));
    s.insert("coveredEndMs".into(), json!(ts.covered_end_ms));
    s.insert("tailStartSeq".into(), json!(plan.tail_start_seq));
    s.insert("compactedFrames".into(), json!(compacted));
    s.insert("keptTailFrames".into(), json!(kept));
    s.insert("beforeTokens".into(), json!(plan.before_tokens));
    s.insert("afterTokens".into(), json!(after_tokens));
    s.insert("savedTokens".into(), json!(saved_tokens));
    s.insert("ptr".into(), json!(ptr));
    s.insert("timelineState".into(), serde_json::to_value(ts).map_err(io::Error::other)?);
    s.insert("createdAt".into(), json!(iso_utc(now_ms)));
    let summary = store.append(&plan.sid, FrameType::Summary, s)?;

    // ③ event 帧（text 末尾的「检查点 seq=」是 summary 帧的 seq）
    let mut e = Map::new();
    e.insert("kind".into(), json!("huanqi-native-compact"));
    e.insert("reason".into(), json!(plan.reason));
    e.insert("format".into(), json!(FORMAT));
    e.insert("summarySeq".into(), json!(summary.seq));
    e.insert("coveredFromSeq".into(), json!(plan.covered_from_seq));
    e.insert("coveredToSeq".into(), json!(plan.covered_to_seq));
    e.insert("tailStartSeq".into(), json!(plan.tail_start_seq));
    e.insert("compactedFrames".into(), json!(compacted));
    e.insert("keptTailFrames".into(), json!(kept));
    e.insert("beforeTokens".into(), json!(plan.before_tokens));
    e.insert("afterTokens".into(), json!(after_tokens));
    e.insert("savedTokens".into(), json!(saved_tokens));
    e.insert("ptr".into(), json!(ptr));
    e.insert("telemetry".into(), telemetry);
    e.insert(
        "text".into(),
        Value::String(format!("[换气检查点压缩] reason={} 压缩 {compacted} 帧 ({ptr})，节省约 {saved_tokens} tokens，检查点 seq={}", plan.reason, summary.seq)),
    );
    let event = store.append(&plan.sid, FrameType::Event, e)?;

    let to_u64 = |x: i64| u64::try_from(x).ok();
    Ok(CompactOutcome {
        compacted: true,
        reason: plan.reason.clone(),
        summary_seq: Some(summary.seq),
        event_seq: Some(event.seq),
        covered_from_seq: to_u64(plan.covered_from_seq),
        covered_to_seq: to_u64(plan.covered_to_seq),
        tail_start_seq: plan.tail_start_seq.and_then(to_u64),
        compacted_frames: compacted as u32,
        kept_tail_frames: kept as u32,
        before_tokens: plan.before_tokens,
        after_tokens,
        saved_tokens,
        used_model: meta.used_model,
        degraded: meta.degraded,
        degrade_reason: meta.degrade_reason.clone(),
    })
}
