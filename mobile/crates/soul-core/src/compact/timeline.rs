//! 「线索 × 时间」两段式检查点：骨架、模型填写与严格校验、分级预算、固化、渲染
//! （移植电脑端 2.5.0 `src/agent/checkpoint-timeline.mjs`，规格 §7-§10）。
//!
//! 时间和门牌全部由代码写入；模型只能改 kind / fact / relation / 标题 / 状态 / 翻转 / 未决项，
//! 每个字段过禁词（日期、时刻、裸相对时间词）和字数上限，不合格的字段退回规则版。

use std::time::Duration;

use serde::Serialize;
use serde_json::{Map, Value, json};

use super::CheckpointFiller;
use super::text::{
    DialogFrame, RE_PENDING, RE_PROBLEM, build_rule_thread_title, classify_episode_by_rules, clean_dialog_frame_text, cmp16, collapse_ws, detect_forbidden_time, field,
    format_abs_full, format_abs_span, format_gap_label, js_number, js_string, js_string_truthy, js_trim, js_truthy, pad_end16, sanitize_rule_text, shifted_parts, slice16,
};
use super::threads::{SEED_BOOST, StateHist, ThreadMeta, ThreadState, flush_candidates, ingest, record_milestone};
use super::tokens::estimate_segmented_tokens;
use crate::session::Frame;

pub const FORMAT: &str = "thread-timeline-v1";
pub const EVENT_KINDS: [&str; 7] = ["决定", "否决/翻转", "约定", "完成", "发现", "互动/情绪", "问题"];
pub const MAX_INACTIVE_THREADS: usize = 8;
pub const MAX_FACT_CHARS: usize = 40;
pub const MAX_RELATION_CHARS: usize = 30;
pub const MAX_STATE_CHARS: usize = 60;
pub const MAX_TITLE_CHARS: usize = 14;
/// 模型填写的输出上限。电脑端对强制思考模型（reasoner / r1 / o1 / o3 / o4 / gemini-2.5-pro）放宽到 6144，
/// 手机端没做这个分档（规格 §15.3 第 8 条）：只接非强制思考模型时行为一致。
pub const MODEL_FILL_MAX_TOKENS: u32 = 3200;
pub const MODEL_FILL_SYSTEM: &str = "你是严格遵守 JSON 契约的会话时间轴检查点提炼器，只输出合法 JSON，不编造时间。";

fn priority_of(kind: &str) -> u8 {
    match kind {
        "决定" => 7,
        "否决/翻转" => 6,
        "约定" => 5,
        "完成" => 4,
        "发现" => 3,
        "互动/情绪" => 2,
        _ => 1,
    }
}

fn is_milestone_kind(kind: &str) -> bool {
    matches!(kind, "决定" | "完成" | "否决/翻转")
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Snippet {
    pub seq: i64,
    /// `用户` / `助手`
    pub role: String,
    pub text: String,
}

/// 本段新片段（骨架里，给模型看的额外字段 medoidText / snippets / toolNames 固化时丢掉）。
#[derive(Debug, Clone, PartialEq)]
pub struct NewEpisode {
    pub episode_id: String,
    pub thread_id: String,
    pub thread_title: String,
    pub tier: String,
    pub t_start: i64,
    pub t_end: i64,
    pub seq_from: i64,
    pub seq_to: i64,
    pub medoid_seq: i64,
    pub medoid_text: String,
    pub snippets: Vec<Snippet>,
    pub tool_names: Vec<String>,
    pub kind: String,
    pub decider: Option<String>,
    pub fact: String,
    pub relation: String,
    pub merged_count: i64,
}

/// 时间轴上的一条事件（timelineState.events 的一项）。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub episode_id: String,
    pub thread_id: String,
    pub thread_title: String,
    pub tier: String,
    pub t_start: i64,
    pub t_end: i64,
    pub seq_from: i64,
    pub seq_to: i64,
    pub medoid_seq: i64,
    pub kind: String,
    pub decider: Option<String>,
    pub fact: String,
    pub relation: String,
    pub merged_count: i64,
    pub inherited: bool,
}

fn num_i64(v: Option<&Value>) -> i64 {
    let x = js_number(v);
    if x.is_finite() { x as i64 } else { 0 }
}

impl Event {
    /// 从前序检查点的 timelineState.events 读一项。
    pub fn from_value(v: &Value) -> Event {
        Event {
            episode_id: js_string_truthy(v.get("episodeId")),
            thread_id: js_string_truthy(v.get("threadId")),
            thread_title: js_string_truthy(v.get("threadTitle")),
            tier: js_string_truthy(v.get("tier")),
            t_start: num_i64(v.get("tStart")),
            t_end: num_i64(v.get("tEnd")),
            seq_from: num_i64(v.get("seqFrom")),
            seq_to: num_i64(v.get("seqTo")),
            medoid_seq: num_i64(v.get("medoidSeq")),
            kind: js_string_truthy(v.get("kind")),
            decider: js_truthy(v.get("decider")).then(|| js_string(&v["decider"])),
            fact: js_string_truthy(v.get("fact")),
            relation: js_string_truthy(v.get("relation")),
            merged_count: num_i64(v.get("mergedCount")),
            inherited: js_truthy(v.get("inherited")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Flip {
    pub thread_id: String,
    pub episode_id: String,
    pub at_ms: i64,
    pub seq: Option<i64>,
    pub summary: String,
}

impl Flip {
    pub fn from_value(v: &Value) -> Flip {
        Flip {
            thread_id: js_string_truthy(v.get("threadId")),
            episode_id: js_string_truthy(v.get("episodeId")),
            at_ms: num_i64(v.get("atMs")),
            seq: v.get("seq").filter(|s| !s.is_null()).map(|s| num_i64(Some(s))),
            summary: js_string_truthy(v.get("summary")),
        }
    }
}

/// 未决项：规则版带 seq，模型版没有。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenItem {
    pub thread_id: String,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seq: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolStat {
    pub name: String,
    pub calls: u64,
    pub ok: u64,
    pub fail: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStats {
    pub total_calls: u64,
    pub by_tool: Vec<ToolStat>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Rejected {
    pub field: String,
    pub reason: String,
    pub sample: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFillMeta {
    pub used_model: bool,
    pub degraded: bool,
    pub degrade_reason: Option<String>,
    pub rejected_fields: u64,
    pub rejected_details: Vec<Rejected>,
}

/// 第一段的产物。
#[derive(Debug, Clone, PartialEq)]
pub struct Skeleton {
    pub session_id: String,
    pub reason: String,
    pub generated_at_ms: i64,
    pub tz_offset_minutes: i64,
    pub gap_ms: i64,
    pub keep_relational: bool,
    pub covered_from_seq: i64,
    pub covered_to_seq: i64,
    pub tail_start_seq: Option<i64>,
    pub covered_start_ms: i64,
    pub covered_end_ms: i64,
    pub active_thread_id: String,
    pub threads: Vec<ThreadMeta>,
    pub inherited_events: Vec<Event>,
    pub new_episodes: Vec<NewEpisode>,
    pub flips: Vec<Flip>,
    pub open_items: Vec<OpenItem>,
    pub next_steps: Vec<String>,
    pub tool_stats: ToolStats,
    pub working_thread_state: ThreadState,
    pub model_fill_meta: ModelFillMeta,
}

/// 固化后的 timelineState（写进 summary 帧，下次压缩时继承）。字段顺序即电脑端键序。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineState {
    pub version: u64,
    pub format: String,
    pub session_id: String,
    pub reason: String,
    pub generated_at_ms: i64,
    pub tz_offset_minutes: i64,
    pub gap_ms: i64,
    pub keep_relational: bool,
    pub covered_from_seq: i64,
    pub covered_to_seq: i64,
    pub tail_start_seq: Option<i64>,
    pub covered_start_ms: i64,
    pub covered_end_ms: i64,
    pub active_thread_id: String,
    pub threads: Vec<ThreadMeta>,
    pub events: Vec<Event>,
    pub flips: Vec<Flip>,
    pub open_items: Vec<OpenItem>,
    pub next_steps: Vec<String>,
    pub tool_stats: ToolStats,
    pub model_fill_meta: ModelFillMeta,
}

/// 骨架的输入。
pub struct SkeletonInput<'a> {
    pub session_id: &'a str,
    pub to_compact: &'a [&'a Frame],
    pub covered_from_seq: i64,
    pub covered_to_seq: i64,
    pub tail_start_seq: Option<i64>,
    pub reason: &'a str,
    pub thread_state: Option<&'a ThreadState>,
    pub generated_at_ms: i64,
    pub keep_relational: bool,
    pub tz_offset_minutes: i64,
    pub gap_ms: i64,
}

fn is_failed_tool_result(f: &Frame) -> bool {
    if f.fields.get("ok") == Some(&Value::Bool(false)) {
        return true;
    }
    let v = ["inlineContent", "pointerText", "content"].iter().find_map(|k| f.fields.get(*k).filter(|v| !v.is_null()));
    v.map(js_string).unwrap_or_default().starts_with("[失败]")
}

/// `summarizeToolStats(freshFrames)`
pub fn summarize_tool_stats(frames: &[&Frame]) -> ToolStats {
    let mut stats: Vec<(String, ToolStat)> = Vec::new();
    let mut total = 0;
    for f in frames {
        let is_call = f.kind == "tool_call";
        if !is_call && f.kind != "tool_result" {
            continue;
        }
        let name = if js_truthy(f.fields.get("name")) { js_string(&f.fields["name"]) } else { "unknown".into() };
        let idx = match stats.iter().position(|(n, _)| *n == name) {
            Some(i) => i,
            None => {
                stats.push((name.clone(), ToolStat { name, calls: 0, ok: 0, fail: 0 }));
                stats.len() - 1
            }
        };
        let s = &mut stats[idx].1;
        if is_call {
            s.calls += 1;
            total += 1;
        } else if is_failed_tool_result(f) {
            s.fail += 1;
        } else {
            s.ok += 1;
        }
    }
    stats.sort_by(|a, b| b.1.calls.cmp(&a.1.calls).then_with(|| if cmp16(&a.0, &b.0).is_lt() { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater }));
    ToolStats { total_calls: total, by_tool: stats.into_iter().take(12).map(|(_, s)| s).collect() }
}

fn snippets_of(frames: &[DialogFrame]) -> Vec<Snippet> {
    frames
        .iter()
        .take(6)
        .map(|d| Snippet { seq: d.seq, role: if d.role == "user" { "用户" } else { "助手" }.into(), text: slice16(&d.clean_text, 180) })
        .collect()
}

/// `buildTimelineSkeleton`（第一段：确定性骨架，不调模型）。
pub fn build_skeleton(inp: SkeletonInput<'_>) -> Skeleton {
    let sid = if inp.session_id.is_empty() { "unknown" } else { inp.session_id }.to_string();
    let list = inp.to_compact;
    let generated = inp.generated_at_ms;

    // 1. 前序检查点
    let first = list.first().copied();
    let mut prev_state: Option<&Value> = None;
    let mut inherited_events: Vec<Event> = Vec::new();
    let mut inherited_threads: Vec<ThreadMeta> = Vec::new();
    let mut inherited_flips: Vec<Flip> = Vec::new();
    let mut fresh: &[&Frame] = list;
    if let Some(f) = first
        && f.kind == "summary"
        && f.sub_kind() != Some("dejavu-continuity")
    {
        fresh = &list[1..];
        let ts = f.fields.get("timelineState").filter(|v| (v.is_object() || v.is_array()) && f.str_field("format") == Some(FORMAT));
        if let Some(ps) = ts {
            prev_state = Some(ps);
            let arr = |k: &str| ps.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
            inherited_events = arr("events").iter().map(Event::from_value).collect();
            inherited_threads = arr("threads").iter().map(ThreadMeta::from_value).collect();
            inherited_flips = arr("flips").iter().map(Flip::from_value).collect();
        } else {
            let fin = |k: &str| Some(js_number(field(f, k))).filter(|x| x.is_finite()).map(|x| x as i64);
            let p_from = fin("coveredFromSeq").unwrap_or(inp.covered_from_seq);
            let p_to = fin("coveredToSeq").unwrap_or(if f.seq != 0 { f.seq as i64 } else { inp.covered_from_seq });
            let p_time = if f.t != 0 {
                f.t as i64
            } else {
                fresh.first().map(|x| x.t as i64).filter(|t| *t != 0).unwrap_or(generated)
            };
            inherited_events.push(Event {
                episode_id: format!("LEGACY_{p_from}_{p_to}"),
                thread_id: "T0".into(),
                thread_title: "历史承接".into(),
                tier: "L2".into(),
                t_start: p_time,
                t_end: p_time,
                seq_from: p_from,
                seq_to: p_to,
                medoid_seq: p_from,
                kind: "发现".into(),
                decider: None,
                fact: "前序旧格式检查点承接（原文见门牌）".into(),
                relation: String::new(),
                merged_count: 0,
                inherited: true,
            });
        }
    }

    // 2. 线索状态：深拷贝后再追平本段、收口候选池
    let mut working = inp.thread_state.cloned().unwrap_or_else(|| ThreadState::empty(&sid, generated));
    ingest(&mut working, fresh, inp.gap_ms, generated);
    flush_candidates(&mut working, inp.gap_ms);

    let mut dialog: Vec<DialogFrame> = Vec::new();
    for f in fresh {
        let clean = clean_dialog_frame_text(f);
        if clean.is_empty() {
            continue;
        }
        dialog.push(DialogFrame {
            seq: f.seq as i64,
            t: if f.t != 0 { f.t as i64 } else { generated },
            role: if f.kind == "user" { "user" } else { "assistant" },
            is_continuity: f.sub_kind() == Some("dejavu-continuity"),
            clean_text: clean,
        });
    }
    let prev_covered_to = first.map(|f| js_number(field(f, "coveredToSeq"))).filter(|x| x.is_finite()).map(|x| x as i64).unwrap_or(-1);
    let fresh_min: Option<i64> = fresh.iter().map(|f| f.seq as i64).min();
    let fresh_max: i64 = fresh.iter().map(|f| f.seq as i64).max().unwrap_or(-1);

    // 3. 合并线索元数据，收集落在本次区间里的新片段
    let mut metas: Vec<ThreadMeta> = inherited_threads.clone();
    let inherited_ids: Vec<String> = inherited_events.iter().map(|e| e.episode_id.clone()).collect();
    let mut new_eps: Vec<NewEpisode> = Vec::new();
    for th in &working.threads {
        let prev = inherited_threads.iter().find(|p| p.thread_id == th.thread_id);
        let merged = ThreadMeta {
            thread_id: th.thread_id.clone(),
            title: match prev {
                Some(p) if p.title_locked_by_model => p.title.clone(),
                _ => th.title.clone(),
            },
            title_locked_by_model: prev.is_some_and(|p| p.title_locked_by_model) || th.title_locked_by_model,
            status: if th.status.is_empty() { "active".into() } else { th.status.clone() },
            weight: th.weight,
            last_milestone_weight: prev.map(|p| p.last_milestone_weight).unwrap_or(th.last_milestone_weight),
            state: prev.map(|p| p.state.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| th.state.clone()),
            state_updated_at: [prev.map(|p| p.state_updated_at).unwrap_or(0), th.state_updated_at, th.last_activity_at].into_iter().find(|x| *x != 0).unwrap_or(generated),
            state_history: match prev {
                Some(p) => p.state_history.clone(),
                None => th.state_history.clone(),
            },
            last_activity_at: prev.map(|p| p.last_activity_at).unwrap_or(0).max(th.last_activity_at),
        };
        let title = merged.title.clone();
        match metas.iter_mut().find(|m| m.thread_id == th.thread_id) {
            Some(m) => *m = merged,
            None => metas.push(merged),
        }

        for ep in &th.episodes {
            if ep.seq_to <= prev_covered_to || (fresh_max >= 0 && ep.seq_from > fresh_max) {
                continue;
            }
            let from = fresh_min.map(|m| ep.seq_from.max(m)).unwrap_or(ep.seq_from);
            let to = if fresh_max >= 0 { ep.seq_to.min(fresh_max) } else { ep.seq_to };
            let ep_dialog: Vec<DialogFrame> = dialog.iter().filter(|d| d.seq >= from && d.seq <= to).cloned().collect();
            if ep_dialog.is_empty() {
                continue;
            }
            let medoid = ep_dialog.iter().find(|d| d.is_continuity).or_else(|| ep_dialog.iter().find(|d| d.seq == ep.medoid_seq)).unwrap_or(&ep_dialog[0]);
            let rule = classify_episode_by_rules(&ep_dialog, &medoid.clean_text, &ep.tool_names);
            let episode_id = if inherited_ids.contains(&ep.episode_id) { format!("{}_c{from}", ep.episode_id) } else { ep.episode_id.clone() };
            new_eps.push(NewEpisode {
                episode_id,
                thread_id: th.thread_id.clone(),
                thread_title: title.clone(),
                tier: "L0".into(),
                t_start: ep_dialog[0].t,
                t_end: ep_dialog[ep_dialog.len() - 1].t,
                seq_from: from,
                seq_to: to,
                medoid_seq: medoid.seq,
                medoid_text: slice16(&medoid.clean_text, 220),
                snippets: snippets_of(&ep_dialog),
                tool_names: ep.tool_names.clone(),
                kind: rule.kind.into(),
                decider: rule.decider.map(str::to_string),
                fact: rule.fact,
                relation: if inp.keep_relational { rule.relation } else { String::new() },
                merged_count: 0,
            });
        }
    }

    // 兜底片段
    if new_eps.is_empty() && !dialog.is_empty() {
        let (d0, dl) = (&dialog[0], &dialog[dialog.len() - 1]);
        let rule = classify_episode_by_rules(&dialog, &d0.clean_text, &[]);
        let tid = working.threads.first().map(|t| t.thread_id.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "T1".into());
        if !metas.iter().any(|m| m.thread_id == tid) {
            metas.push(ThreadMeta {
                thread_id: tid.clone(),
                title: build_rule_thread_title(&[], &[], &d0.clean_text),
                title_locked_by_model: false,
                status: "active".into(),
                weight: SEED_BOOST,
                last_milestone_weight: SEED_BOOST,
                state: rule.fact.clone(),
                state_updated_at: dl.t,
                state_history: Vec::new(),
                last_activity_at: dl.t,
            });
        }
        let title = metas.iter().find(|m| m.thread_id == tid).map(|m| m.title.clone()).unwrap_or_default();
        new_eps.push(NewEpisode {
            episode_id: format!("E_FALLBACK_{}", d0.seq),
            thread_id: tid,
            thread_title: title,
            tier: "L0".into(),
            t_start: d0.t,
            t_end: dl.t,
            seq_from: d0.seq,
            seq_to: dl.seq,
            medoid_seq: d0.seq,
            medoid_text: slice16(&d0.clean_text, 220),
            snippets: snippets_of(&dialog),
            tool_names: Vec::new(),
            kind: rule.kind.into(),
            decider: rule.decider.map(str::to_string),
            fact: rule.fact,
            relation: if inp.keep_relational { rule.relation } else { String::new() },
            merged_count: 0,
        });
    }

    new_eps.sort_by(|a, b| a.t_start.cmp(&b.t_start).then(a.seq_from.cmp(&b.seq_from)));

    // 规则兜底状态与里程碑
    for ep in &new_eps {
        let Some(th) = metas.iter_mut().find(|m| m.thread_id == ep.thread_id) else { continue };
        let milestone = is_milestone_kind(&ep.kind);
        if ep.kind == "完成" {
            th.status = "closed".into();
        }
        let ptr = format!("v4log:{sid}#seq={}", ep.medoid_seq);
        record_milestone(th, &ep.fact, ep.t_end, if milestone { &ep.kind } else { "weight-milestone" }, &ptr, milestone);
        th.last_activity_at = th.last_activity_at.max(ep.t_end);
    }

    // 规则版未决项（本段用户诉求的最后 3 条）
    let pending: Vec<&DialogFrame> = dialog.iter().filter(|d| d.role == "user" && (RE_PROBLEM.is_match(&d.clean_text) || RE_PENDING.is_match(&d.clean_text))).collect();
    let open_items: Vec<OpenItem> = pending[pending.len().saturating_sub(3)..]
        .iter()
        .map(|u| OpenItem {
            thread_id: new_eps
                .iter()
                .find(|e| u.seq >= e.seq_from && u.seq <= e.seq_to)
                .map(|e| e.thread_id.clone())
                .or_else(|| working.active_thread_id.clone().filter(|s| !s.is_empty()))
                .unwrap_or_else(|| "T1".into()),
            text: sanitize_rule_text(&u.clean_text, 60),
            seq: Some(u.seq),
        })
        .collect();

    let new_flips = new_eps.iter().filter(|e| e.kind == "否决/翻转").map(|e| Flip {
        thread_id: e.thread_id.clone(),
        episode_id: e.episode_id.clone(),
        at_ms: e.t_end,
        seq: Some(e.medoid_seq),
        summary: e.fact.clone(),
    });
    let mut flips: Vec<Flip> = inherited_flips.into_iter().chain(new_flips).collect();
    flips.drain(..flips.len().saturating_sub(8));

    let tool_stats = summarize_tool_stats(fresh);
    let covered_start_ms = match prev_state.map(|p| js_number(p.get("coveredStartMs"))) {
        Some(x) if x > 0.0 => x as i64,
        _ => list.iter().find(|f| f.t > 0).map(|f| f.t as i64).unwrap_or(generated),
    };
    let covered_end_ms = list.iter().rev().find(|f| f.t > 0).map(|f| f.t as i64).unwrap_or(generated);
    let active_thread_id = working
        .active_thread_id
        .clone()
        .filter(|s| !s.is_empty())
        .or_else(|| new_eps.last().map(|e| e.thread_id.clone()))
        .unwrap_or_else(|| "T1".into());

    Skeleton {
        session_id: sid,
        reason: inp.reason.to_string(),
        generated_at_ms: generated,
        tz_offset_minutes: inp.tz_offset_minutes,
        gap_ms: inp.gap_ms,
        keep_relational: inp.keep_relational,
        covered_from_seq: inp.covered_from_seq,
        covered_to_seq: inp.covered_to_seq,
        tail_start_seq: inp.tail_start_seq,
        covered_start_ms,
        covered_end_ms,
        active_thread_id,
        threads: metas,
        inherited_events,
        new_episodes: new_eps,
        flips,
        open_items,
        next_steps: Vec::new(),
        tool_stats,
        working_thread_state: working,
        model_fill_meta: ModelFillMeta::default(),
    }
}

// —— 第二段：模型填写 ——

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ThreadPayload<'a> {
    thread_id: &'a str,
    current_title: &'a str,
    status: &'a str,
    prev_state: &'a str,
    is_active: bool,
}

#[derive(Serialize)]
struct SnippetPayload {
    role: String,
    text: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EpisodePayload<'a> {
    episode_id: &'a str,
    thread_id: &'a str,
    abs_time: String,
    rule_kind: &'a str,
    medoid: String,
    snippets: Vec<SnippetPayload>,
    tools: Vec<&'a str>,
}

/// `buildModelFillPrompt(skeleton)`（只送最后 16 个新片段）。
pub fn build_model_fill_prompt(sk: &Skeleton) -> String {
    let tz = if sk.tz_offset_minutes != 0 { sk.tz_offset_minutes } else { 480 };
    let eps = &sk.new_episodes[sk.new_episodes.len().saturating_sub(16)..];
    let ep_payload: Vec<EpisodePayload> = eps
        .iter()
        .map(|ep| EpisodePayload {
            episode_id: &ep.episode_id,
            thread_id: &ep.thread_id,
            abs_time: format_abs_span(ep.t_start, ep.t_end, tz),
            rule_kind: &ep.kind,
            medoid: slice16(&ep.medoid_text, 140),
            snippets: ep.snippets.iter().take(4).map(|s| SnippetPayload { role: s.role.clone(), text: slice16(&s.text, 110) }).collect(),
            tools: ep.tool_names.iter().take(6).map(String::as_str).collect(),
        })
        .collect();
    let th_payload: Vec<ThreadPayload> = sk
        .threads
        .iter()
        .map(|t| ThreadPayload { thread_id: &t.thread_id, current_title: &t.title, status: &t.status, prev_state: &t.state, is_active: t.thread_id == sk.active_thread_id })
        .collect();
    let rule5 = if sk.keep_relational {
        "5. 若某片段含用户情绪、分享、闲聊或陪伴互动，请如实填写 relation（≤30字），纯技术片段则 relation 填 \"\"。"
    } else {
        "5. 用户已关闭关系面记录，请把所有 relation 固定填 \"\"，不要总结情绪或私人互动细节。"
    };
    let th_json = serde_json::to_string(&th_payload).expect("一定能序列化");
    let ep_json = serde_json::to_string(&ep_payload).expect("一定能序列化");
    [
        "你正在执行会话检查点语义提炼。请严格基于下方给出的骨架片段（不要参考未给出的内容），输出一个合法 JSON 对象，禁止输出任何 Markdown 代码块以外的解释文字。",
        "",
        "【硬性铁律（违者该字段将被系统自动驳回）】",
        "1. 严禁在任何文本字段中写出日期、时刻（如 2026-12-08、10:30、12月8日）或相对时间词（如 刚才、之前、昨天、今天、上次、稍早、刚刚）；时间完全由系统代码自动拼接。",
        "2. episodeId 必须原样取自下方骨架，严禁编造新的 episodeId。",
        "3. kind 只能取以下 7 个值之一：决定、否决/翻转、约定、完成、发现、互动/情绪、问题。若 kind=\"决定\"，必须填写 decider（\"用户\" 或 \"助手\"）。",
        "4. 严格字数上限：fact ≤ 40 字；relation ≤ 30 字；thread.title ≤ 14 字（若 currentTitle 为文件名或词频拼接，请改写为清晰的主题名）；thread.state ≤ 60 字；每条 openItem / nextStep ≤ 50 字。",
        rule5,
        "6. 仅当确实发生方案推翻/改弦更张时才填写 flips；没有则填 []。",
        "",
        "【严格输出 JSON 结构】",
        "{",
        "  \"threads\": [{\"threadId\":\"T1\",\"title\":\"<=14字短标题\",\"status\":\"active|dormant|closed\",\"state\":\"<=60字当前状态\"}],",
        "  \"episodes\": [{\"episodeId\":\"E1\",\"kind\":\"发现\",\"decider\":null,\"fact\":\"<=40字核心事实\",\"relation\":\"\"}],",
        "  \"flips\": [{\"threadId\":\"T1\",\"episodeId\":\"E2\",\"summary\":\"<=55字：原方案 -> 原因 -> 新方案\"}],",
        "  \"openItems\": [{\"threadId\":\"T1\",\"text\":\"<=50字未决事项\"}],",
        "  \"nextSteps\": [\"<=50字建议下一步\"]",
        "}",
        "",
        "【线索清单】",
        th_json.as_str(),
        "",
        "【本次待提炼新片段】",
        ep_json.as_str(),
    ]
    .join("\n")
}

/// 发给模型的两条消息（system + user，规格 §15.3 第 7 条：不复用前一步的缓存消息）。
pub fn model_fill_messages(sk: &Skeleton) -> Vec<Value> {
    vec![json!({"role": "system", "content": MODEL_FILL_SYSTEM}), json!({"role": "user", "content": build_model_fill_prompt(sk)})]
}

static FENCE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(&format!(r"(?i)```(?:json)?{}*((?s:.)*?)```", super::text::JS_WS)).expect("围栏正则")
});

/// `extractFirstJsonObject`：去掉 ```json 围栏后解析；失败时取第一个 `{` 到最后一个 `}` 再试。只收对象。
pub fn extract_first_json_object(raw: &str) -> Option<Map<String, Value>> {
    let s = js_trim(raw);
    if s.is_empty() {
        return None;
    }
    let body = match FENCE.captures(s) {
        Some(c) => js_trim(c.get(1).map(|m| m.as_str()).unwrap_or("")).to_string(),
        None => s.to_string(),
    };
    let parse = |t: &str| match serde_json::from_str::<Value>(t) {
        Ok(Value::Object(m)) => Some(Some(m)),
        Ok(_) => Some(None),
        Err(_) => None,
    };
    if let Some(r) = parse(&body) {
        return r;
    }
    let (start, end) = (body.find('{')?, body.rfind('}')?);
    if end > start { parse(&body[start..=end]).flatten() } else { None }
}

/// `effectiveCharUnits`：ASCII 码元记 0.5，其余记 1，向上取整。
fn effective_char_units(s: &str) -> u64 {
    let units: f64 = s.encode_utf16().map(|u| if u <= 0x7F { 0.5 } else { 1.0 }).sum();
    units.ceil() as u64
}

/// `validateAndMergeModelFill(skeleton, raw)`：逐字段校验后合入骨架；不合格的字段保留规则版。
pub fn validate_and_merge_model_fill(sk: &mut Skeleton, raw: &str) {
    let Some(parsed) = extract_first_json_object(raw) else {
        sk.model_fill_meta = ModelFillMeta {
            used_model: false,
            degraded: true,
            degrade_reason: Some("invalid-json".into()),
            rejected_fields: 1,
            rejected_details: vec![Rejected { field: "root".into(), reason: "invalid-json".into(), sample: slice16(raw, 60) }],
        };
        return;
    };
    fn reject(rejected: &mut Vec<Rejected>, field: String, reason: String, sample: &str) {
        rejected.push(Rejected { field, reason, sample: slice16(sample, 48) });
    }
    /// `checkCleanText`：不是字符串时静默返回 None；命中禁词或超过硬上限（字数 × 1.4）时记驳回。通过时不截断。
    fn check(rejected: &mut Vec<Rejected>, val: Option<&Value>, max_len: usize, name: String) -> Option<String> {
        let s = val.and_then(Value::as_str)?;
        let trimmed = js_trim(&collapse_ws(s)).to_string();
        if trimmed.is_empty() {
            return None;
        }
        if let Some((reason, m)) = detect_forbidden_time(&trimmed) {
            reject(rejected, name, reason.into(), &format!("{m} in {trimmed}"));
            return None;
        }
        let units = effective_char_units(&trimmed);
        let hard = (max_len as f64 * 1.4).ceil() as u64;
        if units > hard {
            reject(rejected, name, format!("exceeds-max-len({units}>{hard})"), &trimmed);
            return None;
        }
        Some(trimmed)
    }
    let mut rejected: Vec<Rejected> = Vec::new();
    let keep_rel = sk.keep_relational;
    let id_of = |v: &Value, k: &str| js_trim(&js_string_truthy(v.get(k))).to_string();

    // 1. episodes
    if let Some(eps) = parsed.get("episodes").and_then(Value::as_array) {
        for m in eps.iter().filter(|m| m.is_object()) {
            let eid = id_of(m, "episodeId");
            let Some(ti) = sk.new_episodes.iter().position(|e| e.episode_id == eid) else {
                let label = if eid.is_empty() { "?" } else { &eid };
                reject(&mut rejected, format!("episode:{label}"), "unknown-episode-id".into(), &eid);
                continue;
            };
            match m.get("kind") {
                Some(Value::String(k)) if EVENT_KINDS.contains(&js_trim(k)) => {
                    let k = js_trim(k).to_string();
                    let t = &mut sk.new_episodes[ti];
                    if k == "决定" {
                        let dec = js_trim(&js_string_truthy(m.get("decider"))).to_string();
                        if dec == "用户" || dec == "助手" {
                            t.kind = k;
                            t.decider = Some(dec);
                        } else {
                            reject(&mut rejected, format!("episode:{eid}.decider"), "missing-decider-for-decision".into(), &dec);
                            t.kind = k;
                            if t.decider.as_deref().is_none_or(str::is_empty) {
                                t.decider = Some("用户".into());
                            }
                        }
                    } else {
                        t.kind = k;
                        t.decider = None;
                    }
                }
                None | Some(Value::Null) => {}
                Some(other) => {
                    let sample = if js_truthy(Some(other)) { js_string(other) } else { String::new() };
                    reject(&mut rejected, format!("episode:{eid}.kind"), "invalid-kind".into(), &sample);
                }
            }
            if let Some(fact) = check(&mut rejected, m.get("fact"), MAX_FACT_CHARS, format!("episode:{eid}.fact")) {
                sk.new_episodes[ti].fact = fact;
            }
            if !keep_rel {
                sk.new_episodes[ti].relation = String::new();
            } else {
                match m.get("relation") {
                    Some(Value::String(r)) if !js_trim(r).is_empty() => {
                        if let Some(rel) = check(&mut rejected, m.get("relation"), MAX_RELATION_CHARS, format!("episode:{eid}.relation")) {
                            sk.new_episodes[ti].relation = rel;
                        }
                    }
                    Some(Value::String(r)) if r.is_empty() => sk.new_episodes[ti].relation = String::new(),
                    _ => {}
                }
            }
        }
    }

    // 2. threads（标题 + 里程碑状态）
    if let Some(ths) = parsed.get("threads").and_then(Value::as_array) {
        for m in ths.iter().filter(|m| m.is_object()) {
            let tid = id_of(m, "threadId");
            let Some(ti) = sk.threads.iter().position(|t| t.thread_id == tid) else {
                let label = if tid.is_empty() { "?" } else { &tid };
                reject(&mut rejected, format!("thread:{label}"), "unknown-thread-id".into(), &tid);
                continue;
            };
            if let Some(title) = check(&mut rejected, m.get("title"), MAX_TITLE_CHARS, format!("thread:{tid}.title")) {
                sk.threads[ti].title = title.clone();
                sk.threads[ti].title_locked_by_model = true;
                for ep in sk.new_episodes.iter_mut().filter(|e| e.thread_id == tid) {
                    ep.thread_title = title.clone();
                }
                if let Some(wt) = sk.working_thread_state.threads.iter_mut().find(|t| t.thread_id == tid) {
                    wt.title = title;
                    wt.title_locked_by_model = true;
                }
            }
            if let Some(Value::String(st)) = m.get("status")
                && matches!(st.as_str(), "active" | "dormant" | "closed")
            {
                sk.threads[ti].status = st.clone();
            }
            if let Some(state) = check(&mut rejected, m.get("state"), MAX_STATE_CHARS, format!("thread:{tid}.state")) {
                let has_milestone = sk.new_episodes.iter().any(|e| e.thread_id == tid && is_milestone_kind(&e.kind));
                let at = if sk.covered_end_ms != 0 { sk.covered_end_ms } else { sk.generated_at_ms };
                let ptr = format!("v4log:{}#seq={}", sk.session_id, sk.covered_to_seq);
                let force = has_milestone || sk.threads[ti].state.is_empty() || tid == sk.active_thread_id;
                record_milestone(&mut sk.threads[ti], &state, at, if has_milestone { "model-milestone" } else { "weight-milestone" }, &ptr, force);
            }
        }
    }

    // 3. flips
    if let Some(fls) = parsed.get("flips").and_then(Value::as_array).filter(|a| !a.is_empty()) {
        let mut ok: Vec<Flip> = Vec::new();
        for fl in fls.iter().filter(|f| f.is_object()) {
            let eid = id_of(fl, "episodeId");
            let Some(ep) = sk.new_episodes.iter().find(|e| e.episode_id == eid) else {
                let label = if eid.is_empty() { "?" } else { &eid };
                reject(&mut rejected, format!("flip:{label}"), "unknown-episode-id".into(), &eid);
                continue;
            };
            let Some(summary) = check(&mut rejected, fl.get("summary"), 60, format!("flip:{eid}.summary")) else { continue };
            ok.push(Flip { thread_id: ep.thread_id.clone(), episode_id: eid, at_ms: ep.t_end, seq: Some(ep.medoid_seq), summary });
        }
        if !ok.is_empty() {
            let mut all: Vec<Flip> = sk.flips.iter().filter(|x| !sk.new_episodes.iter().any(|e| e.episode_id == x.episode_id)).cloned().collect();
            all.extend(ok);
            all.drain(..all.len().saturating_sub(8));
            sk.flips = all;
        }
    }

    // 4. openItems / nextSteps
    if let Some(ois) = parsed.get("openItems").and_then(Value::as_array) {
        let active = if sk.active_thread_id.is_empty() { "T1".to_string() } else { sk.active_thread_id.clone() };
        let mut ok: Vec<OpenItem> = Vec::new();
        for oi in ois.iter().take(6).filter(|o| o.is_object()) {
            let raw_tid = if js_truthy(oi.get("threadId")) { js_string(&oi["threadId"]) } else { active.clone() };
            let tid = js_trim(&raw_tid).to_string();
            if let Some(text) = check(&mut rejected, oi.get("text"), 55, format!("openItem:{tid}")) {
                let thread_id = if sk.threads.iter().any(|t| t.thread_id == tid) { tid } else { active.clone() };
                ok.push(OpenItem { thread_id, text, seq: None });
            }
        }
        if !ok.is_empty() || ois.is_empty() {
            sk.open_items = ok;
        }
    }
    if let Some(nss) = parsed.get("nextSteps").and_then(Value::as_array) {
        let mut ok: Vec<String> = Vec::new();
        for ns in nss.iter().take(4) {
            let v = if ns.is_string() { Some(ns) } else { ns.get("text") };
            if let Some(t) = check(&mut rejected, v, 55, "nextStep".into()) {
                ok.push(t);
            }
        }
        if !ok.is_empty() {
            sk.next_steps = ok;
        }
    }

    sk.model_fill_meta = ModelFillMeta {
        used_model: true,
        degraded: false,
        degrade_reason: None,
        rejected_fields: rejected.len() as u64,
        rejected_details: rejected.into_iter().take(12).collect(),
    };
}

/// `fillTimelineWithModel`：调一次模型（硬超时），成功就校验合并，超时或出错只记降级原因、骨架不动（退回规则版）。
/// 没有新片段时不调模型。用户中止本轮不打断这次调用，只有超时会（同电脑端）。
pub async fn fill_with_model(sk: &mut Skeleton, filler: &dyn CheckpointFiller, timeout_ms: u64) {
    if sk.new_episodes.is_empty() {
        return;
    }
    let hard = if timeout_ms == 0 { 25_000 } else { timeout_ms }.max(1000);
    let call = filler.fill(model_fill_messages(sk), MODEL_FILL_MAX_TOKENS);
    let degrade = |reason: String| ModelFillMeta { used_model: false, degraded: true, degrade_reason: Some(reason), rejected_fields: 0, rejected_details: Vec::new() };
    match tokio::time::timeout(Duration::from_millis(hard), call).await {
        Err(_) => sk.model_fill_meta = degrade("timeout".into()),
        Ok(Err(e)) => sk.model_fill_meta = degrade(slice16(if e.is_empty() { "llm-error" } else { &e }, 120)),
        Ok(Ok(text)) => validate_and_merge_model_fill(sk, js_trim(&text)),
    }
}

// —— 分级预算与渲染 ——

fn merge_event_bucket(bucket: &[Event], tier: &str) -> Event {
    let mut sorted = bucket.to_vec();
    sorted.sort_by(|a, b| a.t_start.cmp(&b.t_start).then(a.seq_from.cmp(&b.seq_from)));
    let mut best = &sorted[0];
    for e in &sorted {
        let (pe, pb) = (priority_of(&e.kind), priority_of(&best.kind));
        if pe > pb || (pe == pb && e.t_end >= best.t_end) {
            best = e;
        }
    }
    let extra = sorted.iter().map(|e| 1 + e.merged_count).sum::<i64>() - 1;
    Event {
        episode_id: best.episode_id.clone(),
        thread_id: best.thread_id.clone(),
        thread_title: best.thread_title.clone(),
        tier: tier.into(),
        t_start: sorted[0].t_start,
        t_end: sorted.iter().map(|e| if e.t_end != 0 { e.t_end } else { e.t_start }).max().unwrap_or(0),
        seq_from: sorted.iter().map(|e| e.seq_from).min().unwrap_or(0),
        seq_to: sorted.iter().map(|e| e.seq_to).max().unwrap_or(0),
        medoid_seq: best.medoid_seq,
        kind: best.kind.clone(),
        decider: best.decider.clone().filter(|d| !d.is_empty()),
        fact: best.fact.clone(),
        relation: best.relation.clone(),
        merged_count: extra,
        inherited: true,
    }
}

fn format_event_line(ev: &Event, sid: &str, tz: i64, keep_rel: bool) -> String {
    let span = format_abs_span(ev.t_start, ev.t_end, tz);
    let tag = match ev.decider.as_deref() {
        Some(d) if ev.kind == "决定" && !d.is_empty() => format!("[决定·{d}]"),
        _ => format!("[{}]", if ev.kind.is_empty() { "发现" } else { &ev.kind }),
    };
    let ptr = if ev.seq_from == ev.seq_to { format!("v4log:{sid}#seq={}", ev.seq_from) } else { format!("v4log:{sid}#seq={}-{}", ev.seq_from, ev.seq_to) };
    let relational_only = ev.kind == "互动/情绪";
    let body = if !keep_rel && relational_only {
        "（互动内容已按设置省略）".to_string()
    } else if ev.merged_count > 0 {
        format!("{}（另 {} 件）", ev.fact, ev.merged_count)
    } else {
        ev.fact.clone()
    };
    let main = format!("  {} {} {}  {tag} {body}  {ptr}", pad_end16(&span, 20), ev.thread_id, ev.thread_title);
    if keep_rel && !ev.relation.is_empty() && !relational_only { format!("{main}\n{}· 互动：{}", " ".repeat(23), ev.relation) } else { main }
}

fn render_timeline_lines(events: &[Event], sid: &str, tz: i64, gap_ms: i64, keep_rel: bool) -> Vec<String> {
    let mut lines = Vec::new();
    for (i, ev) in events.iter().enumerate() {
        if i > 0 {
            let prev = &events[i - 1];
            let prev_end = if prev.t_end != 0 { prev.t_end } else { prev.t_start };
            let gap = ev.t_start - prev_end;
            if gap >= gap_ms {
                lines.push(format!("  {}", format_gap_label(gap)));
            }
        }
        lines.push(format_event_line(ev, sid, tz, keep_rel));
    }
    lines
}

/// `applyTierBudget`：超预算时按 L0→L1（同线索同小时）→L2（同线索同天）→最早两条反复合并，直到达标。
/// 不调模型，不改写任何一条事件的文本。
pub fn apply_tier_budget(events: &[Event], sid: &str, tz: i64, gap_ms: i64, keep_rel: bool, budget: u64) -> Vec<Event> {
    let mut list = events.to_vec();
    list.sort_by(|a, b| a.t_start.cmp(&b.t_start).then(a.seq_from.cmp(&b.seq_from)));
    let measure = |arr: &[Event]| estimate_segmented_tokens(&render_timeline_lines(arr, sid, tz, gap_ms, keep_rel).join("\n"));
    if measure(&list) <= budget {
        return list;
    }
    let coarsen = |arr: Vec<Event>, tier: &str, key: &dyn Fn(&Event) -> String, eligible: &dyn Fn(&Event) -> bool| -> Vec<Event> {
        let mut out: Vec<Event> = Vec::new();
        let mut i = 0;
        while i < arr.len() {
            let cur = &arr[i];
            if !eligible(cur) {
                out.push(cur.clone());
                i += 1;
                continue;
            }
            let k = key(cur);
            let mut j = i + 1;
            while j < arr.len() && eligible(&arr[j]) && key(&arr[j]) == k {
                j += 1;
            }
            if j - i > 1 {
                out.push(merge_event_bucket(&arr[i..j], tier));
                let mut joined = out.clone();
                joined.extend_from_slice(&arr[j..]);
                if measure(&joined) <= budget {
                    return joined;
                }
            } else {
                let mut e = cur.clone();
                e.tier = tier.into();
                out.push(e);
            }
            i = j;
        }
        out
    };
    let tier_of = |e: &Event| if e.tier.is_empty() { "L0".to_string() } else { e.tier.clone() };
    list = coarsen(list, "L1", &|e: &Event| format!("{}|{}", e.thread_id, shifted_parts(e.t_start, tz).hour_key), &|e: &Event| tier_of(e) == "L0");
    if measure(&list) <= budget {
        return list;
    }
    list = coarsen(list, "L2", &|e: &Event| format!("{}|{}", e.thread_id, shifted_parts(e.t_start, tz).ymd), &|e: &Event| tier_of(e) != "L2");
    if measure(&list) <= budget {
        return list;
    }
    while list.len() > 6 && measure(&list) > budget {
        let head: Vec<Event> = list.drain(..2).collect();
        let mut merged = merge_event_bucket(&head, "L2");
        if head[0].thread_id != head[1].thread_id {
            merged.thread_title = "早期事件合集".into();
        }
        list.insert(0, merged);
    }
    list
}

/// `finalizeTimelineState`：继承事件 + 本段新片段 → 分级预算 → 清洗线索。
pub fn finalize(sk: &Skeleton, timeline_token_budget: u64) -> TimelineState {
    let mut combined = sk.inherited_events.clone();
    combined.extend(sk.new_episodes.iter().map(|ep| Event {
        episode_id: ep.episode_id.clone(),
        thread_id: ep.thread_id.clone(),
        thread_title: ep.thread_title.clone(),
        tier: if ep.tier.is_empty() { "L0".into() } else { ep.tier.clone() },
        t_start: ep.t_start,
        t_end: ep.t_end,
        seq_from: ep.seq_from,
        seq_to: ep.seq_to,
        medoid_seq: ep.medoid_seq,
        kind: ep.kind.clone(),
        decider: ep.decider.clone().filter(|d| !d.is_empty()),
        fact: ep.fact.clone(),
        relation: if sk.keep_relational { ep.relation.clone() } else { String::new() },
        merged_count: ep.merged_count,
        inherited: false,
    }));
    let events = apply_tier_budget(&combined, &sk.session_id, sk.tz_offset_minutes, sk.gap_ms, sk.keep_relational, timeline_token_budget);
    let threads = sk
        .threads
        .iter()
        .map(|t| {
            let title = slice16(&t.title, MAX_TITLE_CHARS);
            let hist: &[StateHist] = &t.state_history[t.state_history.len().saturating_sub(8)..];
            ThreadMeta {
                thread_id: t.thread_id.clone(),
                title: if title.is_empty() { t.thread_id.clone() } else { title },
                title_locked_by_model: t.title_locked_by_model,
                status: if t.status.is_empty() { "active".into() } else { t.status.clone() },
                weight: t.weight,
                last_milestone_weight: t.last_milestone_weight,
                state: slice16(&t.state, MAX_STATE_CHARS),
                state_updated_at: [t.state_updated_at, t.last_activity_at].into_iter().find(|x| *x != 0).unwrap_or(sk.generated_at_ms),
                state_history: hist.to_vec(),
                last_activity_at: if t.last_activity_at != 0 { t.last_activity_at } else { sk.generated_at_ms },
            }
        })
        .collect();
    let tail = |v: &[Flip]| v[v.len().saturating_sub(8)..].to_vec();
    TimelineState {
        version: 1,
        format: FORMAT.into(),
        session_id: sk.session_id.clone(),
        reason: sk.reason.clone(),
        generated_at_ms: sk.generated_at_ms,
        tz_offset_minutes: sk.tz_offset_minutes,
        gap_ms: sk.gap_ms,
        keep_relational: sk.keep_relational,
        covered_from_seq: sk.covered_from_seq,
        covered_to_seq: sk.covered_to_seq,
        tail_start_seq: sk.tail_start_seq,
        covered_start_ms: sk.covered_start_ms,
        covered_end_ms: sk.covered_end_ms,
        active_thread_id: sk.active_thread_id.clone(),
        threads,
        events,
        flips: tail(&sk.flips),
        open_items: sk.open_items[sk.open_items.len().saturating_sub(6)..].to_vec(),
        next_steps: sk.next_steps.iter().take(4).cloned().collect(),
        tool_stats: sk.tool_stats.clone(),
        model_fill_meta: sk.model_fill_meta.clone(),
    }
}

/// `renderTimelineCheckpoint`：纯函数，同样的输入逐字节同样的输出。
pub fn render(st: &TimelineState) -> String {
    let sid = if st.session_id.is_empty() { "unknown" } else { &st.session_id };
    let tz = if st.tz_offset_minutes != 0 { st.tz_offset_minutes } else { 480 };
    let keep_rel = st.keep_relational;
    let span_ptr = format!("v4log:{sid}#seq={}-{}", st.covered_from_seq, st.covered_to_seq);
    let reason = if st.reason.is_empty() { "watermark" } else { &st.reason };
    let mut lines: Vec<String> = vec![
        format!("> ⛬ 会话检查点（内嵌 Harness 检查点摘要 · 原因：{reason} · 生成于 {} · 覆盖 {span_ptr}）", format_abs_full(st.generated_at_ms, tz)),
        "> 时间均为绝对时间（UTC+8）；判断“多久以前”请以包尾里的当前时间换算。".into(),
        String::new(),
        "【时间-事件轴】".into(),
    ];
    let gap = if st.gap_ms != 0 { st.gap_ms } else { super::threads::DEFAULT_GAP_MS };
    let ev_lines = render_timeline_lines(&st.events, sid, tz, gap, keep_rel);
    if ev_lines.is_empty() {
        lines.push(format!("  {}  （本段无对话事件）  {span_ptr}", format_abs_span(st.covered_start_ms, st.covered_end_ms, tz)));
    } else {
        lines.extend(ev_lines);
    }

    if !st.threads.is_empty() {
        lines.push(String::new());
        lines.push("【线索现状】".into());
        let ai = st.threads.iter().position(|t| t.thread_id == st.active_thread_id).unwrap_or(0);
        let mut others: Vec<&ThreadMeta> = st.threads.iter().enumerate().filter(|(i, _)| *i != ai).map(|(_, t)| t).collect();
        others.sort_by(|a, b| b.last_activity_at.cmp(&a.last_activity_at).then(b.weight.partial_cmp(&a.weight).unwrap_or(std::cmp::Ordering::Equal)));
        let label = |st: &str, is_act: bool| {
            if is_act && st != "closed" {
                "活跃"
            } else if st == "closed" {
                "已结"
            } else if st == "dormant" {
                "搁置"
            } else {
                "活跃"
            }
        };
        let line = |th: &ThreadMeta, is_act: bool| {
            let x = if th.state_updated_at != 0 { th.state_updated_at } else { th.last_activity_at };
            let body = if th.state.is_empty() { &th.title } else { &th.state };
            format!("  {}（{}）{}：{body}  自 {} 起", th.thread_id, label(&th.status, is_act), th.title, format_abs_span(x, x, tz))
        };
        lines.push(line(&st.threads[ai], true));
        for th in others.iter().take(MAX_INACTIVE_THREADS) {
            lines.push(line(th, false));
        }
        if others.len() > MAX_INACTIVE_THREADS {
            lines.push(format!("  另有 {} 条已搁置线索（原文均保留在 {span_ptr}）", others.len() - MAX_INACTIVE_THREADS));
        }
    }

    if !st.flips.is_empty() {
        lines.push(String::new());
        lines.push("【决策翻转】".into());
        for fl in &st.flips {
            let at = if fl.at_ms != 0 { format!("（{}）", format_abs_span(fl.at_ms, fl.at_ms, tz)) } else { String::new() };
            let ptr = fl.seq.map(|s| format!(" v4log:{sid}#seq={s}")).unwrap_or_default();
            lines.push(format!("  {}{at}：{}{ptr}", fl.thread_id, fl.summary));
        }
    }

    lines.push(String::new());
    lines.push("【工具与事实证据】".into());
    if st.tool_stats.by_tool.is_empty() {
        lines.push("  · 本段未执行工具调用（其中表述仅属讨论，未经工具实证）。".into());
    } else {
        for t in &st.tool_stats.by_tool {
            lines.push(format!("  · {} ×{}（成功 {} / 失败 {}）", t.name, t.calls, t.ok, t.fail));
        }
    }

    if !st.open_items.is_empty() || !st.next_steps.is_empty() || st.tail_start_seq.is_some() {
        lines.push(String::new());
        lines.push("【未决与下一步】".into());
        for oi in &st.open_items {
            let tag = oi.seq.map(|s| format!(" (seq={s})")).unwrap_or_default();
            lines.push(format!("  · {}{tag}：{}", oi.thread_id, oi.text));
        }
        for ns in &st.next_steps {
            lines.push(format!("  · 下一步：{ns}"));
        }
        if let Some(t) = st.tail_start_seq {
            lines.push(format!("  · 下方紧接未压缩热尾（自 seq={t} 起），请无缝延续当前任务。"));
        }
    }

    lines.push(String::new());
    lines.push(format!("【回取】任一行可凭门牌用 soul_frame / soul_query / tool_log_read 回取原文（总范围 {span_ptr}）。"));
    lines.join("\n")
}
