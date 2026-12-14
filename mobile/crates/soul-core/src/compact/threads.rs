//! 会话内线索归类（移植电脑端 2.5.0 `src/agent/session-threads.mjs`，规格 §6）。
//!
//! 只移植压缩路径实际走的分支：电脑端压缩用的同步版从不带向量，所以这里没有 cosine / 质心计算，
//! 打分固定是「词项 0.65 + 实体 0.35」，`vecSaysDiff` 恒为真（规格 §15.3 第 1 条）。
//! sidecar `threads.json` 的格式、裁剪（每片段只留 6 个样本、不存 nextTurnOrdinal 和候选的 turnOrdinal）照抄，
//! 因为它们会影响后续代表帧的选择。

use std::fmt;
use std::io;
use std::path::Path;

use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use super::text::{
    build_rule_thread_title, clean_dialog_frame_text, collapse_ws, compute_topic_similarity, extract_strong_entities, extract_topic_terms, is_dialogue_like, js_trim,
    len16, round4, slice16,
};
use crate::session::Frame;

pub const SIDECAR_FILE: &str = "threads.json";
pub const SIDECAR_VERSION: u64 = 1;

/// THREAD_DEFAULTS 里压缩路径用得到的那些。
pub const TAU_TERM: f64 = 0.14;
pub const DEFAULT_GAP_MS: i64 = 7_200_000;
pub const CANDIDATE_MIN_FRAMES: usize = 3;
pub const CANDIDATE_MIN_TURNS: usize = 2;
pub const SEED_BOOST: f64 = 0.36;
pub const MAX_TURN_BOOST: f64 = 0.56;
pub const STAY_DECAY: f64 = 0.82;
pub const SHIFT_RECLAIM: f64 = 0.12;
pub const EVICT_FLOOR: f64 = 0.06;
pub const MAX_WEIGHT: f64 = 1.50;
pub const MILESTONE_DELTA: f64 = 0.22;
pub const MAX_TOPIC_TERMS: usize = 36;
pub const MAX_ENTITIES: usize = 32;
const MAX_SAMPLES: usize = 24;
const SIDECAR_SAMPLES: usize = 6;
const MAX_CANDIDATES: usize = 8;
/// 候选未转正时 lastRoutedThreadId 的占位值（电脑端原样）。
pub const CANDIDATE_MARK: &str = "__candidate__";

/// 序列化 f64 时整数不带小数点（同 `JSON.stringify`）。
pub fn ser_num<S: Serializer>(x: &f64, s: S) -> Result<S::Ok, S::Error> {
    if x.is_finite() && x.fract() == 0.0 && x.abs() < 9.0e15 { s.serialize_i64(*x as i64) } else { s.serialize_f64(*x) }
}

/// 保持插入序的词频表（JS 普通对象）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bag(pub Vec<(String, u64)>);

impl Bag {
    pub fn keys(&self) -> Vec<String> {
        self.0.iter().map(|(k, _)| k.clone()).collect()
    }

    /// `updateTopicBag(bag, terms, max)`：计数 +1；超过上限时按计数降序稳定排序、保留前 max 个并**按排序后的顺序重建**。
    pub fn updated(&self, terms: &[String], max: usize) -> Bag {
        let mut next = self.0.clone();
        for t in terms.iter().filter(|t| !t.is_empty()) {
            match next.iter_mut().find(|(k, _)| k == t) {
                Some(e) => e.1 += 1,
                None => next.push((t.clone(), 1)),
            }
        }
        if next.len() > max {
            next.sort_by_key(|a| std::cmp::Reverse(a.1));
            next.truncate(max);
        }
        Bag(next)
    }
}

impl Serialize for Bag {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut m = s.serialize_map(Some(self.0.len()))?;
        for (k, v) in &self.0 {
            m.serialize_entry(k, v)?;
        }
        m.end()
    }
}

impl<'de> Deserialize<'de> for Bag {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Bag;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("词频表（JSON 对象）")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Bag, A::Error> {
                // 按文件里的顺序收（serde_json 的 Map 没开 preserve_order，不能先转 Value）
                let mut out: Vec<(String, u64)> = Vec::new();
                while let Some((k, v)) = map.next_entry::<String, Value>()? {
                    let n = super::text::js_number(Some(&v));
                    let n = if n.is_finite() && n > 0.0 { n as u64 } else { 0 };
                    match out.iter_mut().find(|(x, _)| *x == k) {
                        Some(e) => e.1 = n,
                        None => out.push((k, n)),
                    }
                }
                Ok(Bag(out))
            }
            fn visit_unit<E>(self) -> Result<Bag, E> {
                Ok(Bag::default())
            }
        }
        d.deserialize_any(V)
    }
}

/// 片段里的样本（代表帧候选）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    pub seq: i64,
    pub t: i64,
    pub role: String,
    pub clean_text: String,
    #[serde(default)]
    pub terms: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Episode {
    pub episode_id: String,
    pub thread_id: String,
    pub t_start: i64,
    pub t_end: i64,
    pub seq_from: i64,
    pub seq_to: i64,
    pub medoid_seq: i64,
    #[serde(default)]
    pub medoid_text: String,
    #[serde(default)]
    pub medoid_role: String,
    #[serde(default)]
    pub frame_count: u64,
    #[serde(default)]
    pub tool_names: Vec<String>,
    #[serde(rename = "_samples", default)]
    pub samples: Vec<Sample>,
}

/// 线索里程碑状态的历史版本。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StateHist {
    pub text: String,
    #[serde(default)]
    pub valid_from: i64,
    #[serde(default)]
    pub valid_until: i64,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub ptr: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub thread_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub title_locked_by_model: bool,
    #[serde(default)]
    pub status: String,
    #[serde(default, serialize_with = "ser_num")]
    pub weight: f64,
    #[serde(default, serialize_with = "ser_num")]
    pub last_milestone_weight: f64,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub state_updated_at: i64,
    #[serde(default)]
    pub state_history: Vec<StateHist>,
    /// 向量质心：压缩路径恒为 null（只为 sidecar 格式一致）。
    #[serde(default)]
    pub centroid: Value,
    #[serde(default)]
    pub centroid_count: u64,
    #[serde(default)]
    pub topic_bag: Bag,
    #[serde(default)]
    pub entities: Vec<String>,
    #[serde(default)]
    pub last_activity_at: i64,
    #[serde(default)]
    pub last_seq: i64,
    #[serde(default)]
    pub episodes: Vec<Episode>,
}

/// 一条对话帧归类时的条目（也用作回合探针）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub seq: i64,
    pub t: i64,
    pub role: String,
    pub clean_text: String,
    #[serde(default)]
    pub terms: Vec<String>,
    #[serde(default)]
    pub entities: Vec<String>,
    #[serde(default)]
    pub tool_names: Vec<String>,
    /// 回合序号：内存里有，sidecar 不存（重新加载后为空，同电脑端）。
    #[serde(skip)]
    pub turn_ordinal: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    #[serde(default)]
    pub items: Vec<Item>,
    #[serde(default)]
    pub turn_tags: Vec<i64>,
    #[serde(default)]
    pub centroid: Value,
    #[serde(default)]
    pub centroid_count: u64,
    #[serde(default)]
    pub topic_bag: Bag,
    #[serde(default)]
    pub entities: Vec<String>,
    #[serde(default)]
    pub last_activity_at: i64,
}

/// 线索状态（sidecar 的内容）。字段顺序即 `serializeThreadState` 的键序。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadState {
    pub version: u64,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub last_seq: i64,
    #[serde(default = "one")]
    pub next_thread_num: u64,
    #[serde(default = "one")]
    pub next_episode_num: u64,
    #[serde(default)]
    pub active_thread_id: Option<String>,
    #[serde(default)]
    pub last_routed_thread_id: Option<String>,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub threads: Vec<Thread>,
    #[serde(default)]
    pub candidates: Vec<Candidate>,
    /// 内存里有，sidecar 不存。
    #[serde(skip)]
    pub next_turn_ordinal: Option<i64>,
}

fn one() -> u64 {
    1
}

/// JS 里「非空字符串才是真值」。
fn truthy(s: &Option<String>) -> Option<&str> {
    s.as_deref().filter(|x| !x.is_empty())
}

impl ThreadState {
    /// `createEmptyThreadState(sid)`
    pub fn empty(sid: &str, now_ms: i64) -> Self {
        ThreadState {
            version: SIDECAR_VERSION,
            session_id: sid.to_string(),
            last_seq: 0,
            next_thread_num: 1,
            next_episode_num: 1,
            active_thread_id: None,
            last_routed_thread_id: None,
            updated_at: now_ms,
            threads: Vec::new(),
            candidates: Vec::new(),
            next_turn_ordinal: Some(1),
        }
    }

    /// `serializeThreadState` 的 JSON（每片段只留最近 6 个样本）。
    pub fn to_sidecar_json(&self, now_ms: i64) -> String {
        let mut s = self.clone();
        if s.updated_at == 0 {
            s.updated_at = now_ms;
        }
        for th in &mut s.threads {
            for ep in &mut th.episodes {
                let n = ep.samples.len();
                ep.samples.drain(..n.saturating_sub(SIDECAR_SAMPLES));
            }
        }
        serde_json::to_string(&s).expect("线索状态一定能序列化")
    }
}

/// 读 sidecar：不存在、`version != 1`、`threads` 不是数组或解析不了时返回 `None`。
pub fn load_sidecar(path: &Path) -> Option<ThreadState> {
    let text = std::fs::read_to_string(path).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    if v.get("version").and_then(Value::as_u64) != Some(SIDECAR_VERSION) || !v.get("threads").is_some_and(Value::is_array) {
        return None;
    }
    serde_json::from_str::<ThreadState>(&text).ok()
}

/// 写 sidecar（原子写：临时文件 + 改名）。
pub fn save_sidecar(path: &Path, state: &ThreadState, now_ms: i64) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::fsx::atomic_write(path, state.to_sidecar_json(now_ms).as_bytes())
}

fn merge_entities(existing: &[String], incoming: &[String], max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in existing.iter().chain(incoming) {
        if x.is_empty() || out.contains(x) {
            continue;
        }
        out.push(x.clone());
        if out.len() >= max {
            break;
        }
    }
    out
}

/// `jaccardSet(a, b)` → (score, shared)
fn jaccard_set(a: &[String], b: &[String]) -> (f64, Vec<String>) {
    let sa = super::text::dedupe(a);
    let sb = super::text::dedupe(b);
    if sa.is_empty() || sb.is_empty() {
        return (0.0, Vec::new());
    }
    let shared: Vec<String> = sa.iter().filter(|x| sb.contains(x)).cloned().collect();
    if shared.is_empty() {
        return (0.0, shared);
    }
    let union = (sa.len() + sb.len() - shared.len()) as f64;
    (if union > 0.0 { shared.len() as f64 / union } else { 0.0 }, shared)
}

struct Eval {
    score: f64,
    term_sim: f64,
    shared_entities: Vec<String>,
}

/// `scoreItemAgainstThread`（无向量降级：词项 0.65 + 实体 0.35）。
fn score_against(item: &Item, bag: &Bag, entities: &[String]) -> Eval {
    let (term, _) = compute_topic_similarity(&item.terms, &bag.keys());
    let (ent, shared) = jaccard_set(&item.entities, entities);
    Eval { score: round4(0.65 * term + 0.35 * ent), term_sim: round4(term), shared_entities: shared }
}

/// `pickMedoidFrame`：优先用户帧；分数 = 词项覆盖 + 长度微调；严格大于才换。
fn pick_medoid(samples: &[Sample], bag: &Bag) -> Option<usize> {
    if samples.is_empty() {
        return None;
    }
    let cands: Vec<usize> = (0..samples.len()).filter(|&i| len16(&samples[i].clean_text) >= 2).collect();
    if cands.is_empty() {
        return Some(0);
    }
    let users: Vec<usize> = cands.iter().copied().filter(|&i| samples[i].role == "user").collect();
    let pool = if users.is_empty() { cands } else { users };
    let keys = bag.keys();
    let mut best = pool[0];
    let mut best_score = -1.0;
    for &i in &pool {
        let it = &samples[i];
        let score = if !keys.is_empty() && !it.terms.is_empty() { compute_topic_similarity(&it.terms, &keys).0 } else { 0.0 };
        let total = score + (len16(&it.clean_text).min(80) as f64 / 1000.0).min(0.08);
        if total > best_score {
            best_score = total;
            best = i;
        }
    }
    Some(best)
}

/// `createThreadObj(state, seed)`
fn create_thread(next_thread_num: &mut u64, seed: &Item) -> Thread {
    let thread_id = format!("T{next_thread_num}");
    *next_thread_num += 1;
    let topic_bag = Bag::default().updated(&seed.terms, MAX_TOPIC_TERMS);
    let entities = merge_entities(&[], &seed.entities, MAX_ENTITIES);
    let title = build_rule_thread_title(&topic_bag.0, &entities, &seed.clean_text);
    Thread {
        thread_id,
        title,
        title_locked_by_model: false,
        status: "active".into(),
        weight: round4(SEED_BOOST),
        last_milestone_weight: round4(SEED_BOOST),
        state: String::new(),
        state_updated_at: seed.t,
        state_history: Vec::new(),
        centroid: Value::Null,
        centroid_count: 0,
        topic_bag,
        entities,
        last_activity_at: seed.t,
        last_seq: seed.seq,
        episodes: Vec::new(),
    }
}

fn sample_of(item: &Item) -> Sample {
    Sample { seq: item.seq, t: item.t, role: item.role.clone(), clean_text: slice16(&item.clean_text, 220), terms: item.terms.iter().take(16).cloned().collect() }
}

/// `appendItemToThreadEpisode`
fn append_item(next_episode_num: &mut u64, th: &mut Thread, item: &Item, gap_ms: i64, force_new: bool) {
    let need_new = match th.episodes.last() {
        None => true,
        Some(prev) => force_new || item.t - prev.t_end >= gap_ms,
    };
    if need_new {
        let ep = Episode {
            episode_id: format!("E{next_episode_num}"),
            thread_id: th.thread_id.clone(),
            t_start: item.t,
            t_end: item.t,
            seq_from: item.seq,
            seq_to: item.seq,
            medoid_seq: item.seq,
            medoid_text: slice16(&item.clean_text, 180),
            medoid_role: item.role.clone(),
            frame_count: 1,
            tool_names: item.tool_names.clone(),
            samples: vec![sample_of(item)],
        };
        *next_episode_num += 1;
        th.episodes.push(ep);
    } else {
        let prev = th.episodes.last_mut().expect("上面判过有片段");
        prev.t_end = prev.t_end.max(item.t);
        prev.seq_to = prev.seq_to.max(item.seq);
        prev.frame_count += 1;
        for tn in &item.tool_names {
            if !prev.tool_names.contains(tn) {
                prev.tool_names.push(tn.clone());
            }
        }
        if prev.samples.len() < MAX_SAMPLES {
            prev.samples.push(sample_of(item));
        }
    }
    th.topic_bag = th.topic_bag.updated(&item.terms, MAX_TOPIC_TERMS);
    th.entities = merge_entities(&th.entities, &item.entities, MAX_ENTITIES);
    th.last_activity_at = th.last_activity_at.max(item.t);
    th.last_seq = th.last_seq.max(item.seq);
    if !th.title_locked_by_model {
        th.title = build_rule_thread_title(&th.topic_bag.0, &th.entities, &item.clean_text);
    }
    let bag = th.topic_bag.clone();
    let cur = th.episodes.last_mut().expect("刚加过");
    if let Some(i) = pick_medoid(&cur.samples, &bag) {
        let m = cur.samples[i].clone();
        cur.medoid_seq = m.seq;
        cur.medoid_text = slice16(&m.clean_text, 180);
        cur.medoid_role = m.role;
    }
}

/// 候选按 (seq, t) 排好后逐个挂到线索上：首个、或和上一个之间隔了别的回合时新开片段。
fn append_sorted(next_episode_num: &mut u64, th: &mut Thread, items: &[Item], gap_ms: i64) {
    let mut sorted = items.to_vec();
    sorted.sort_by(|a, b| a.seq.cmp(&b.seq).then(a.t.cmp(&b.t)));
    for i in 0..sorted.len() {
        let interleaved = i > 0
            && matches!((sorted[i].turn_ordinal, sorted[i - 1].turn_ordinal), (Some(c), Some(p)) if c > p + 1);
        append_item(next_episode_num, th, &sorted[i], gap_ms, i == 0 || interleaved);
    }
}

struct Turn {
    items: Vec<Item>,
    tool_names: Vec<String>,
}

/// `ingestFramesIntoThreadStateSync(state, frames, {gapMs})`：把 seq 大于 `lastSeq` 的帧按回合增量归类。
pub fn ingest(state: &mut ThreadState, frames: &[&Frame], gap_ms: i64, now_ms: i64) {
    if frames.is_empty() {
        return;
    }
    let mut ordered: Vec<&Frame> = frames.iter().copied().filter(|f| f.kind != "session" && f.seq as i64 > state.last_seq).collect();
    if ordered.is_empty() {
        return;
    }
    ordered.sort_by_key(|f| f.seq);

    let mut turns: Vec<Turn> = Vec::new();
    let mut cur = Turn { items: Vec::new(), tool_names: Vec::new() };
    for f in ordered {
        let seq = f.seq as i64;
        if f.kind == "tool_call" && super::text::js_truthy(f.fields.get("name")) {
            cur.tool_names.push(super::text::js_string(&f.fields["name"]));
            state.last_seq = state.last_seq.max(seq);
            continue;
        }
        if !is_dialogue_like(f) {
            state.last_seq = state.last_seq.max(seq);
            continue;
        }
        let clean = clean_dialog_frame_text(f);
        state.last_seq = state.last_seq.max(seq);
        if clean.is_empty() {
            continue;
        }
        if f.kind == "user" && !cur.items.is_empty() {
            turns.push(std::mem::replace(&mut cur, Turn { items: Vec::new(), tool_names: Vec::new() }));
        }
        cur.items.push(Item {
            seq,
            t: if f.t != 0 { f.t as i64 } else { now_ms },
            role: if f.kind == "user" { "user" } else { "assistant" }.into(),
            terms: extract_topic_terms(&clean, 24),
            entities: extract_strong_entities(&clean, 16),
            clean_text: clean,
            tool_names: Vec::new(),
            turn_ordinal: None,
        });
    }
    if !cur.items.is_empty() {
        turns.push(cur);
    }
    state.updated_at = now_ms;

    for mut turn in turns {
        let ord = state.next_turn_ordinal.unwrap_or(0) + 1;
        state.next_turn_ordinal = Some(ord);
        for it in &mut turn.items {
            it.turn_ordinal = Some(ord);
        }
        if !turn.tool_names.is_empty() {
            let names = super::text::dedupe(&turn.tool_names);
            turn.items.last_mut().expect("回合里至少一条").tool_names = names;
        }
        let first = &turn.items[0];
        let mut terms: Vec<String> = Vec::new();
        let mut ents: Vec<String> = Vec::new();
        for it in &turn.items {
            terms.extend(it.terms.iter().cloned());
            ents.extend(it.entities.iter().cloned());
        }
        let probe = Item {
            seq: first.seq,
            t: first.t,
            role: first.role.clone(),
            clean_text: slice16(&turn.items.iter().map(|x| x.clean_text.as_str()).collect::<Vec<_>>().join(" "), 400),
            terms: super::text::dedupe(&terms).into_iter().take(32).collect(),
            entities: super::text::dedupe(&ents).into_iter().take(20).collect(),
            tool_names: Vec::new(),
            turn_ordinal: None,
        };

        let mut touched: Vec<(String, usize)> = Vec::new();
        let prev_active = state.active_thread_id.clone();
        let mut target = prev_active.clone();
        let short = probe.terms.len() < 2 && probe.entities.is_empty();

        if state.threads.is_empty() {
            let mut th = create_thread(&mut state.next_thread_num, &probe);
            for (i, it) in turn.items.iter().enumerate() {
                append_item(&mut state.next_episode_num, &mut th, it, gap_ms, i == 0);
            }
            let id = th.thread_id.clone();
            state.threads.push(th);
            state.active_thread_id = Some(id.clone());
            state.last_routed_thread_id = Some(id.clone());
            touched.push((id.clone(), turn.items.len()));
            target = Some(id);
        } else if short {
            let want = truthy(&state.last_routed_thread_id).or(truthy(&state.active_thread_id)).map(str::to_string);
            let idx = state.threads.iter().position(|t| Some(&t.thread_id) == want.as_ref()).unwrap_or(0);
            let th = &mut state.threads[idx];
            for it in &turn.items {
                append_item(&mut state.next_episode_num, th, it, gap_ms, false);
            }
            touched.push((th.thread_id.clone(), turn.items.len()));
            target = Some(th.thread_id.clone());
        } else {
            let mut best: Option<(usize, Eval)> = None;
            for (i, th) in state.threads.iter().enumerate() {
                let ev = score_against(&probe, &th.topic_bag, &th.entities);
                if best.as_ref().is_none_or(|(_, b)| ev.score > b.score) {
                    best = Some((i, ev));
                }
            }
            let (bi, be) = best.expect("至少有一条线索");
            let all_different = be.term_sim < TAU_TERM && be.shared_entities.is_empty();
            if !all_different {
                let bid = state.threads[bi].thread_id.clone();
                let returned = truthy(&state.last_routed_thread_id).is_some_and(|r| r != bid);
                let th = &mut state.threads[bi];
                for (i, it) in turn.items.iter().enumerate() {
                    append_item(&mut state.next_episode_num, th, it, gap_ms, i == 0 && returned);
                }
                state.last_routed_thread_id = Some(bid.clone());
                touched.push((bid.clone(), turn.items.len()));
                target = Some(bid);
            } else {
                let mut best_cand: Option<usize> = None;
                let mut best_sim = -1.0;
                for (ci, c) in state.candidates.iter().enumerate() {
                    let ev = score_against(&probe, &c.topic_bag, &c.entities);
                    if ev.score > best_sim && (ev.term_sim >= TAU_TERM || !ev.shared_entities.is_empty()) {
                        best_cand = Some(ci);
                        best_sim = ev.score;
                    }
                }
                let tag = turn.items[0].seq;
                let last_t = turn.items.last().expect("回合里至少一条").t;
                let ci = match best_cand {
                    None => {
                        state.candidates.push(Candidate {
                            items: turn.items.clone(),
                            turn_tags: vec![tag],
                            centroid: Value::Null,
                            centroid_count: 0,
                            topic_bag: Bag::default().updated(&probe.terms, MAX_TOPIC_TERMS),
                            entities: merge_entities(&[], &probe.entities, MAX_ENTITIES),
                            last_activity_at: last_t,
                        });
                        if state.candidates.len() > MAX_CANDIDATES {
                            state.candidates.remove(0);
                        }
                        state.candidates.len() - 1
                    }
                    Some(ci) => {
                        let c = &mut state.candidates[ci];
                        c.items.extend(turn.items.iter().cloned());
                        if !c.turn_tags.contains(&tag) {
                            c.turn_tags.push(tag);
                        }
                        c.topic_bag = c.topic_bag.updated(&probe.terms, MAX_TOPIC_TERMS);
                        c.entities = merge_entities(&c.entities, &probe.entities, MAX_ENTITIES);
                        c.last_activity_at = last_t;
                        ci
                    }
                };
                let c = &state.candidates[ci];
                if c.items.len() >= CANDIDATE_MIN_FRAMES || c.turn_tags.len() >= CANDIDATE_MIN_TURNS {
                    let c = state.candidates.remove(ci);
                    let mut sorted = c.items.clone();
                    sorted.sort_by(|a, b| a.seq.cmp(&b.seq).then(a.t.cmp(&b.t)));
                    let mut th = create_thread(&mut state.next_thread_num, &sorted[0]);
                    append_sorted(&mut state.next_episode_num, &mut th, &sorted, gap_ms);
                    let id = th.thread_id.clone();
                    state.threads.push(th);
                    state.last_routed_thread_id = Some(id.clone());
                    touched.push((id.clone(), sorted.len()));
                    target = Some(id);
                } else {
                    state.last_routed_thread_id = Some(CANDIDATE_MARK.into());
                }
            }
        }

        // 回合级权重更新
        let hit = |id: &str| touched.iter().find(|(t, _)| t == id).map(|(_, n)| *n).unwrap_or(0);
        let shifted = match (truthy(&prev_active), truthy(&target)) {
            (Some(p), Some(t)) => p != t && hit(t) > 0,
            _ => false,
        };
        for th in &mut state.threads {
            let n = hit(&th.thread_id);
            if n > 0 {
                let boost = MAX_TURN_BOOST.min(SEED_BOOST + 0.05 * (n.saturating_sub(1)) as f64);
                th.weight = round4(MAX_WEIGHT.min(th.weight + boost));
                if th.status == "dormant" {
                    th.status = "active".into();
                }
            } else if shifted && Some(th.thread_id.as_str()) == truthy(&prev_active) {
                th.weight = round4(th.weight * SHIFT_RECLAIM);
            } else {
                th.weight = round4(th.weight * STAY_DECAY);
            }
            if th.status != "closed" && th.weight < EVICT_FLOOR {
                th.status = "dormant".into();
            }
        }
        let mut top: Option<usize> = None;
        for (i, th) in state.threads.iter().enumerate() {
            let better = match top {
                None => true,
                Some(t) => {
                    let tt = &state.threads[t];
                    th.weight > tt.weight || (th.weight == tt.weight && th.last_activity_at > tt.last_activity_at)
                }
            };
            if better {
                top = Some(i);
            }
        }
        if let Some(t) = top {
            state.active_thread_id = Some(state.threads[t].thread_id.clone());
            if state.threads[t].status == "dormant" {
                state.threads[t].status = "active".into();
            }
        }
    }
    state.updated_at = now_ms;
}

/// `flushCandidatesForCompaction`：候选池全部挂到活跃线索（没有就第一条；一条都没有就新建）的新片段上。不更新权重。
pub fn flush_candidates(state: &mut ThreadState, gap_ms: i64) {
    if state.candidates.is_empty() {
        return;
    }
    let pending = std::mem::take(&mut state.candidates);
    for cand in pending {
        if cand.items.is_empty() {
            continue;
        }
        let idx = match state.threads.iter().position(|t| Some(&t.thread_id) == state.active_thread_id.as_ref()) {
            Some(i) => i,
            None if !state.threads.is_empty() => 0,
            None => {
                let th = create_thread(&mut state.next_thread_num, &cand.items[0]);
                state.active_thread_id = Some(th.thread_id.clone());
                state.threads.push(th);
                state.threads.len() - 1
            }
        };
        let th = &mut state.threads[idx];
        append_sorted(&mut state.next_episode_num, th, &cand.items, gap_ms);
        th.episodes.sort_by(|a, b| a.seq_from.cmp(&b.seq_from).then(a.t_start.cmp(&b.t_start)));
    }
}

/// 检查点里每条线索的元数据（`mergedTh` / timelineState.threads 的一项）。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadMeta {
    pub thread_id: String,
    pub title: String,
    pub title_locked_by_model: bool,
    pub status: String,
    #[serde(serialize_with = "ser_num")]
    pub weight: f64,
    #[serde(serialize_with = "ser_num")]
    pub last_milestone_weight: f64,
    pub state: String,
    pub state_updated_at: i64,
    pub state_history: Vec<StateHist>,
    pub last_activity_at: i64,
}

impl ThreadMeta {
    /// 从前序检查点的 timelineState.threads 读一项（宽松：缺什么按 JS 的假值处理）。
    pub fn from_value(v: &Value) -> ThreadMeta {
        use super::text::{js_number, js_string_truthy, js_truthy};
        let n = |k: &str| {
            let x = js_number(v.get(k));
            if x.is_finite() { x } else { 0.0 }
        };
        ThreadMeta {
            thread_id: js_string_truthy(v.get("threadId")),
            title: js_string_truthy(v.get("title")),
            title_locked_by_model: js_truthy(v.get("titleLockedByModel")),
            status: js_string_truthy(v.get("status")),
            weight: n("weight"),
            last_milestone_weight: n("lastMilestoneWeight"),
            state: js_string_truthy(v.get("state")),
            state_updated_at: n("stateUpdatedAt") as i64,
            state_history: v
                .get("stateHistory")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|h| serde_json::from_value::<StateHist>(h.clone()).ok()).collect())
                .unwrap_or_default(),
            last_activity_at: n("lastActivityAt") as i64,
        }
    }
}

/// `recordThreadMilestoneState`：决定 / 完成 / 翻转（force）、首次、或权重净增 ≥ 0.22 时写新版本，旧版本进历史（最多 20 条）。
pub fn record_milestone(th: &mut ThreadMeta, text: &str, at_ms: i64, reason: &str, ptr: &str, force: bool) -> bool {
    if text.is_empty() {
        return false;
    }
    let clean = slice16(js_trim(&collapse_ws(text)), 60);
    if clean.is_empty() {
        return false;
    }
    let gain = th.weight - th.last_milestone_weight;
    if !(force || th.state.is_empty() || gain >= MILESTONE_DELTA) {
        return false;
    }
    if !th.state.is_empty() && th.state != clean {
        let valid_from = if th.state_updated_at != 0 {
            th.state_updated_at
        } else if th.last_activity_at != 0 {
            th.last_activity_at
        } else {
            at_ms
        };
        th.state_history.push(StateHist {
            text: th.state.clone(),
            valid_from,
            valid_until: at_ms,
            reason: reason.to_string(),
            ptr: (!ptr.is_empty()).then(|| ptr.to_string()),
        });
        if th.state_history.len() > 20 {
            th.state_history.remove(0);
        }
    }
    th.state = clean;
    th.state_updated_at = at_ms;
    th.last_milestone_weight = th.weight;
    true
}

/// `syncSessionThreadsSync({persist:false})`：读 sidecar（无效、或 lastSeq 超过现有最大 seq 时重建），再追平到最新帧。
pub fn sync_threads(sidecar: &Path, sid: &str, frames: &[&Frame], gap_ms: i64, now_ms: i64) -> ThreadState {
    let max_seq = frames.iter().map(|f| f.seq as i64).max().unwrap_or(0).max(0);
    let mut state = match load_sidecar(sidecar) {
        Some(s) if s.last_seq <= max_seq => s,
        _ => ThreadState::empty(sid, now_ms),
    };
    ingest(&mut state, frames, gap_ms, now_ms);
    state
}
