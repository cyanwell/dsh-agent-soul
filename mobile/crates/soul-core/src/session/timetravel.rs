//! 检查点时间旅行（FFI 19 §1.19 A，移植电脑端 v4.2.1 `src/agent/checkpoint-timeline.mjs` 的
//! `listCheckpoints` / `createCheckpoint` / `diffCheckpoints` / `rewindToCheckpoint`，对齐 v4.2.4 差距 K-03）。
//!
//! 全忆永不删：书签、回溯都是**只追加**的事件帧，原始对话帧一帧不删不改。回溯只移动「活跃视图」：
//! - 书签：`event` 帧，`kind = checkpoint-control`，记下当时的活跃头（targetSeq）和当时所在的分支（branchBase / branchStart）；
//! - 回溯：`event` 帧，`kind = checkpoint-rewind`，记下目标检查点的 targetSeq 和分支；
//! - 视图（同电脑端 `checkpointFrames`）：看最近一次回溯 R，帧可见当且仅当 `seq > R.seq`（回溯以后的新帧），
//!   或者 `seq <= R.targetSeq` 而且不在 R 记下的那段被跳过的分支里。
//!
//! 最近一次回溯另存一份侧车 `rewind.json`（会话目录里，跟着会话归档、删除），每一步读上下文时不用翻整份帧文件找它；
//! 事件帧才是记录，侧车只是它的缓存。
//!
//! 换气压缩出来的检查点（summary 帧）也算时间轴上的点，可以回溯过去；会话一个书签都没有时，另给一个「会话开头」。

use std::collections::{BTreeMap, HashSet};
use std::io;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::frame::FrameType;
use super::store::{IndexLine, SessionStore};

pub const CONTROL_KIND: &str = "checkpoint-control";
pub const REWIND_KIND: &str = "checkpoint-rewind";
/// 侧车：最近一次回溯。
pub const REWIND_FILE: &str = "rewind.json";
/// 回溯前自动打的保护书签的原因。
pub const SAFETY_REASON: &str = "pre-rewind-safety";

/// 一次回溯（侧车 `rewind.json` 的形状）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rewind {
    /// 回溯事件帧自己的 seq。
    pub seq: u64,
    pub target_seq: u64,
    #[serde(default)]
    pub branch_base_seq: u64,
    #[serde(default)]
    pub branch_start_seq: u64,
}

impl Rewind {
    /// 这一帧在回溯以后的活跃视图里吗（同电脑端 `checkpointFrames` 的 visible）。
    pub fn visible(&self, seq: u64) -> bool {
        seq > self.seq || (seq <= self.target_seq && (self.branch_start_seq == 0 || seq <= self.branch_base_seq || seq >= self.branch_start_seq))
    }
}

/// 帧在当前活跃视图里吗：没回溯过就都在。
pub fn is_visible(rw: Option<&Rewind>, seq: u64) -> bool {
    rw.is_none_or(|r| r.visible(seq))
}

/// 最近一次回溯（读侧车；没有、坏了都当没回溯过）。
pub fn current(store: &SessionStore, sid: &str) -> Option<Rewind> {
    let dir = store.dir(sid).ok()?;
    let bytes = std::fs::read(dir.join(REWIND_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// 当前活跃视图里最后 `n` 条索引行（没回溯过就是 `index_tail`）。
pub fn visible_tail_lines(store: &SessionStore, sid: &str, n: usize) -> io::Result<Vec<IndexLine>> {
    match current(store, sid) {
        None => store.index_tail(sid, n),
        Some(r) => {
            let v: Vec<IndexLine> = store.index(sid)?.into_iter().filter(|l| l.seq == 0 || r.visible(l.seq)).collect();
            let k = v.len().saturating_sub(n);
            Ok(v[k..].to_vec())
        }
    }
}

/// 活跃视图里「从最后一个压缩检查点起」的索引行（K-20，同电脑端 v4.1 `readActiveFramesPaged`）：
/// 检查点那一行加上 seq 大于它 `coveredToSeq` 的各行（没写 coveredToSeq 时取检查点之后的）；没有检查点就是整个会话。
/// 续接帧（`dejavu-continuity`）不算检查点。不含会话头（seq 0）。只读索引和候选 summary 帧，不整读帧文件。
pub fn active_epoch_lines(store: &SessionStore, sid: &str) -> io::Result<Vec<IndexLine>> {
    let rw = current(store, sid);
    let lines: Vec<IndexLine> = store.index(sid)?.into_iter().filter(|l| l.seq != 0 && is_visible(rw.as_ref(), l.seq)).collect();
    for l in lines.iter().rev().filter(|l| l.kind == "summary") {
        let Some(f) = store.read_frames(sid, std::slice::from_ref(l), super::store::ImagePolicy::Stub)?.into_iter().next() else { continue };
        if f.sub_kind() == Some("dejavu-continuity") {
            continue;
        }
        let cp = l.seq;
        let covered = f.fields.get("coveredToSeq").and_then(Value::as_f64);
        return Ok(lines
            .into_iter()
            .filter(|x| x.seq == cp || covered.map_or(x.seq > cp, |c| x.seq as f64 > c))
            .collect());
    }
    Ok(lines)
}

/// 时间轴上的一个点。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint {
    /// `cp_…`（书签）/ `compact:<seq>`（压缩检查点）/ `base`（会话开头）。
    pub id: String,
    /// 这个检查点对应的帧号（活跃头）。
    pub seq: u64,
    pub branch_base_seq: u64,
    pub branch_start_seq: u64,
    /// 毫秒时间戳。
    pub t: u64,
    /// `bookmark` / `safety` / `compaction` / `base`。
    pub kind: &'static str,
    pub reason: String,
    pub label: String,
    pub frame_count: u32,
    pub estimated_tokens: u64,
    pub current: bool,
}

/// 统计：对话帧数和粗估 token（帧的 JSON 字节数 ÷ 4；不读帧文件）。会话头、事件帧不算。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stat {
    pub frame_count: u32,
    pub estimated_tokens: u64,
}

fn dialog(l: &IndexLine) -> bool {
    l.seq != 0 && l.kind != "event" && l.kind != "session"
}

fn stat<'a>(lines: impl Iterator<Item = &'a IndexLine>) -> Stat {
    let mut s = Stat::default();
    for l in lines.filter(|l| dialog(l)) {
        s.frame_count += 1;
        s.estimated_tokens += l.len / 4;
    }
    s
}

/// 某个检查点的视图：`seq` 以前、去掉它记下的那段被跳过的分支。
fn in_view(cp_seq: u64, base: u64, start: u64, seq: u64) -> bool {
    seq <= cp_seq && (start == 0 || seq <= base || seq >= start)
}

/// 脱敏：Bearer、`sk-…`、`gh?_…`、`token=…` 之类，空白压成一个，截到 `max` 字。
pub fn redact(text: &str, max: usize) -> String {
    use std::sync::LazyLock;
    static BEARER: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?i)bearer\s+[A-Za-z0-9._~+/-]+=*").expect("正则写错了"));
    static KEYS: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\b(?:sk-[A-Za-z0-9_-]{12,}|gh[pousr]_[A-Za-z0-9_]{12,}|xox[baprs]-[A-Za-z0-9-]{10,})\b").expect("正则写错了"));
    static PAIRS: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?i)\b(api[_-]?key|token|secret|password)\s*[:=]\s*[^\s,;]+").expect("正则写错了"));
    let s = BEARER.replace_all(text, "Bearer [REDACTED]");
    let s = KEYS.replace_all(&s, "[REDACTED]");
    let s = PAIRS.replace_all(&s, "$1=[REDACTED]");
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    s.chars().take(max).collect()
}

fn str_of(f: &Map<String, Value>, k: &str) -> String {
    f.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn u64_of(f: &Map<String, Value>, k: &str) -> u64 {
    f.get(k).and_then(Value::as_u64).unwrap_or(0)
}

/// 读出全部控制帧（书签）和压缩检查点。只读事件帧和 summary 帧，其余只看索引。
fn scan(store: &SessionStore, sid: &str) -> io::Result<(Vec<IndexLine>, Vec<Checkpoint>)> {
    let lines = store.index(sid)?;
    let mut cps = Vec::new();
    for l in lines.iter().filter(|l| l.kind == "event" || l.kind == "summary") {
        let Ok(f) = store.read_frame_at(sid, l) else { continue };
        let sub = f.sub_kind().unwrap_or_default().to_string();
        if l.kind == "event" && sub == CONTROL_KIND {
            let safety = f.fields.get("isAutoSafetySnapshot").and_then(Value::as_bool).unwrap_or(false);
            cps.push(Checkpoint {
                id: str_of(&f.fields, "checkpointId"),
                seq: u64_of(&f.fields, "targetSeq"),
                branch_base_seq: u64_of(&f.fields, "branchBaseSeq"),
                branch_start_seq: u64_of(&f.fields, "branchStartSeq"),
                t: f.t,
                kind: if safety { "safety" } else { "bookmark" },
                reason: str_of(&f.fields, "reason"),
                label: str_of(&f.fields, "label"),
                frame_count: 0,
                estimated_tokens: 0,
                current: false,
            });
        } else if l.kind == "summary" && sub != "dejavu-continuity" {
            cps.push(Checkpoint {
                id: format!("compact:{}", l.seq),
                seq: l.seq,
                branch_base_seq: 0,
                branch_start_seq: 0,
                t: f.t,
                kind: "compaction",
                reason: f.fields.get("reason").and_then(Value::as_str).unwrap_or("compact").to_string(),
                label: redact(&l.preview, 180),
                frame_count: 0,
                estimated_tokens: 0,
                current: false,
            });
        }
    }
    if !cps.iter().any(|c| c.kind == "bookmark" || c.kind == "safety")
        && let Some(first) = lines.iter().find(|l| dialog(l))
    {
        cps.push(Checkpoint {
            id: "base".into(),
            seq: first.seq,
            branch_base_seq: 0,
            branch_start_seq: 0,
            t: 0,
            kind: "base",
            reason: "derived-base".into(),
            label: "会话开头".into(),
            frame_count: 0,
            estimated_tokens: 0,
            current: false,
        });
    }
    Ok((lines, cps))
}

/// 时间轴（时间升序）。每个点带它那一刻活跃视图的统计；`current` 恰好标一个：当前视图里最近的那个点。
pub fn list(store: &SessionStore, sid: &str) -> io::Result<Vec<Checkpoint>> {
    let (lines, mut cps) = scan(store, sid)?;
    let rw = current(store, sid);
    for c in &mut cps {
        let s = stat(lines.iter().filter(|l| in_view(c.seq, c.branch_base_seq, c.branch_start_seq, l.seq)));
        c.frame_count = s.frame_count;
        c.estimated_tokens = s.estimated_tokens;
    }
    // 当前：活跃视图里看得见的点里 seq 最大的；同 seq 取后打的
    let cur = cps.iter().enumerate().filter(|(_, c)| is_visible(rw.as_ref(), c.seq)).max_by_key(|(i, c)| (c.seq, *i)).map(|(i, _)| i);
    if let Some(i) = cur {
        cps[i].current = true;
    }
    cps.sort_by_key(|c| (c.t, c.seq));
    Ok(cps)
}

/// 当前活跃头：活跃视图里最后一条对话帧的 seq。
fn head(lines: &[IndexLine], rw: Option<&Rewind>) -> u64 {
    lines.iter().filter(|l| dialog(l) && is_visible(rw, l.seq)).map(|l| l.seq).max().unwrap_or(0)
}

fn new_id() -> String {
    format!("cp_{}_{}", super::frame::now_ms(), &uuid::Uuid::new_v4().simple().to_string()[..8])
}

/// 在当前活跃头打一个书签。返回新书签（统计已算好）。
pub fn create(store: &SessionStore, sid: &str, label: &str, reason: &str, safety: bool) -> io::Result<Checkpoint> {
    let lines = store.index(sid)?;
    let rw = current(store, sid);
    let id = new_id();
    let (base, start) = rw.map(|r| (r.target_seq, r.seq + 1)).unwrap_or((0, 0));
    let fields = json!({
        "kind": CONTROL_KIND,
        "checkpointId": id,
        "targetSeq": head(&lines, rw.as_ref()),
        "branchBaseSeq": base,
        "branchStartSeq": start,
        "reason": redact(reason, 64),
        "label": redact(label, 180),
        "isAutoSafetySnapshot": safety,
    });
    store.append(sid, FrameType::Event, fields.as_object().cloned().unwrap_or_default())?;
    list(store, sid)?.into_iter().find(|c| c.id == id).ok_or_else(|| io::Error::other("书签写进去了却读不回来"))
}

/// 找一个检查点；`current` 表示当前活跃视图。
fn find(store: &SessionStore, sid: &str, id: &str) -> io::Result<Option<Checkpoint>> {
    Ok(scan(store, sid)?.1.into_iter().find(|c| c.id == id))
}

/// 两个视图的差异。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diff {
    pub from: Stat,
    pub to: Stat,
    pub added_kinds: BTreeMap<String, u32>,
    pub removed_kinds: BTreeMap<String, u32>,
    /// (seq, 帧类型, 脱敏预览)，最多 20 条。
    pub added_previews: Vec<(u64, String, String)>,
}

/// 比较两个检查点（或检查点和当前，id 写 `current`）。找不到的报 `NotFound`。
pub fn diff(store: &SessionStore, sid: &str, from: &str, to: &str) -> io::Result<Diff> {
    let lines = store.index(sid)?;
    let rw = current(store, sid);
    let view = |id: &str| -> io::Result<HashSet<u64>> {
        if id == "current" {
            return Ok(lines.iter().filter(|l| dialog(l) && is_visible(rw.as_ref(), l.seq)).map(|l| l.seq).collect());
        }
        let c = find(store, sid, id)?.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("没有这个检查点：{id}")))?;
        Ok(lines.iter().filter(|l| dialog(l) && in_view(c.seq, c.branch_base_seq, c.branch_start_seq, l.seq)).map(|l| l.seq).collect())
    };
    let (a, b) = (view(from)?, view(to)?);
    let mut d = Diff {
        from: stat(lines.iter().filter(|l| a.contains(&l.seq))),
        to: stat(lines.iter().filter(|l| b.contains(&l.seq))),
        added_kinds: BTreeMap::new(),
        removed_kinds: BTreeMap::new(),
        added_previews: Vec::new(),
    };
    for l in lines.iter().filter(|l| dialog(l)) {
        match (a.contains(&l.seq), b.contains(&l.seq)) {
            (false, true) => {
                *d.added_kinds.entry(l.kind.clone()).or_default() += 1;
                if d.added_previews.len() < 20 {
                    d.added_previews.push((l.seq, l.kind.clone(), redact(&l.preview, 160)));
                }
            }
            (true, false) => *d.removed_kinds.entry(l.kind.clone()).or_default() += 1,
            _ => {}
        }
    }
    Ok(d)
}

/// 回溯预览：会跳过多少帧、多少 token，以及当前活跃头（确认令牌绑定它）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub target_seq: u64,
    pub hidden: Stat,
    pub head: u64,
    pub label: String,
}

pub fn preview(store: &SessionStore, sid: &str, id: &str) -> io::Result<Preview> {
    let lines = store.index(sid)?;
    let rw = current(store, sid);
    let c = find(store, sid, id)?.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("没有这个检查点：{id}")))?;
    let hidden = stat(lines.iter().filter(|l| is_visible(rw.as_ref(), l.seq) && !in_view(c.seq, c.branch_base_seq, c.branch_start_seq, l.seq)));
    Ok(Preview { target_seq: c.seq, hidden, head: head(&lines, rw.as_ref()), label: if c.label.is_empty() { c.id.clone() } else { c.label.clone() } })
}

/// 回溯的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewindOutcome {
    pub safety_id: String,
    pub active_frames: u32,
    pub rewind: Rewind,
}

/// 回溯：先在当前活跃头打保护书签，再落回溯事件帧、写侧车。对保护书签再回溯一次就是撤销。
pub fn rewind(store: &SessionStore, sid: &str, id: &str) -> io::Result<RewindOutcome> {
    let target = find(store, sid, id)?.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("没有这个检查点：{id}")))?;
    let pv = preview(store, sid, id)?;
    let safety = create(store, sid, "回溯前自动保护", SAFETY_REASON, true)?;
    let fields = json!({
        "kind": REWIND_KIND,
        "targetCheckpointId": target.id,
        "targetSeq": target.seq,
        "branchBaseSeq": target.branch_base_seq,
        "branchStartSeq": target.branch_start_seq,
        "safetyCheckpointId": safety.id,
        "label": pv.label,
        "hiddenFrames": pv.hidden.frame_count,
        "reason": "manual-rewind",
        "preservedOriginalFrames": true,
    });
    let f = store.append(sid, FrameType::Event, fields.as_object().cloned().unwrap_or_default())?;
    let r = Rewind { seq: f.seq, target_seq: target.seq, branch_base_seq: target.branch_base_seq, branch_start_seq: target.branch_start_seq };
    let mut bytes = serde_json::to_vec_pretty(&r).map_err(io::Error::other)?;
    bytes.push(b'\n');
    crate::fsx::atomic_write(&store.dir(sid)?.join(REWIND_FILE), &bytes)?;
    let lines = store.index(sid)?;
    let active = stat(lines.iter().filter(|l| r.visible(l.seq)));
    Ok(RewindOutcome { safety_id: safety.id, active_frames: active.frame_count, rewind: r })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::Paths;

    fn say(store: &SessionStore, sid: &str, kind: FrameType, text: &str) -> u64 {
        let mut m = Map::new();
        m.insert("text".into(), json!(text));
        store.append(sid, kind, m).unwrap().seq
    }

    fn visible_texts(store: &SessionStore, sid: &str) -> Vec<String> {
        let lines = visible_tail_lines(store, sid, 1000).unwrap();
        lines.iter().filter(|l| dialog(l)).map(|l| l.preview.clone()).collect()
    }

    /// 打书签、回溯、撤销、再撤销：原话一帧不删，活跃视图来回移动；时间轴恰好一个 current。
    #[test]
    fn bookmark_rewind_and_undo() {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::new(d.path().join("data"), d.path().join("cache")).unwrap();
        let store = SessionStore::new(paths);
        let sid = store.create(None).unwrap().id;
        say(&store, &sid, FrameType::User, "一");
        say(&store, &sid, FrameType::Assistant, "答一");
        let base = list(&store, &sid).unwrap();
        assert_eq!((base.len(), base[0].kind, base[0].current), (1, "base", true), "没有书签时有「会话开头」");

        let bm = create(&store, &sid, "第一轮结束 token=abcdef", "manual", false).unwrap();
        assert_eq!((bm.kind, bm.frame_count, bm.label.as_str()), ("bookmark", 2, "第一轮结束 token=[REDACTED]"));
        say(&store, &sid, FrameType::User, "二");
        say(&store, &sid, FrameType::Assistant, "答二");
        let total_before = store.index(&sid).unwrap().len();

        let pv = preview(&store, &sid, &bm.id).unwrap();
        assert_eq!(pv.hidden.frame_count, 2);
        let d1 = diff(&store, &sid, &bm.id, "current").unwrap();
        assert_eq!((d1.from.frame_count, d1.to.frame_count), (2, 4));
        assert_eq!(d1.added_kinds.get("user"), Some(&1));
        assert_eq!(d1.added_previews.len(), 2);

        let r = rewind(&store, &sid, &bm.id).unwrap();
        assert_eq!(visible_texts(&store, &sid), ["一", "答一"], "回溯以后只看得见第一轮");
        assert_eq!(r.active_frames, 2);
        assert_eq!(store.index(&sid).unwrap().len(), total_before + 2, "只追加了保护书签和回溯帧，一帧没删");
        say(&store, &sid, FrameType::User, "三");
        assert_eq!(visible_texts(&store, &sid), ["一", "答一", "三"], "回溯以后的新话接着往下");
        let tl = list(&store, &sid).unwrap();
        assert_eq!(tl.iter().filter(|c| c.current).count(), 1);
        assert_eq!(tl.iter().find(|c| c.current).unwrap().id, bm.id, "当前视图里最近的点是被回溯到的书签");

        // 撤销：回溯到保护书签，回到回溯前的视图；回溯以后说的「三」被跳过
        let undo = rewind(&store, &sid, &r.safety_id).unwrap();
        assert_eq!(visible_texts(&store, &sid), ["一", "答一", "二", "答二"]);
        // 再撤销：回到「三」那条分支
        rewind(&store, &sid, &undo.safety_id).unwrap();
        assert_eq!(visible_texts(&store, &sid), ["一", "答一", "三"]);
        assert!(matches!(preview(&store, &sid, "cp_nope"), Err(e) if e.kind() == io::ErrorKind::NotFound));
    }

    #[test]
    fn redact_masks_secrets() {
        // 假值带 FAKE 标记（推送前的隐私扫描按这个放行）
        let s = redact("用 Bearer FAKE.abc-123 和 sk-FAKE-ABCDEFGHIJKLMNOP 还有 password: FAKE-hunter2\n换行", 200);
        assert_eq!(s, "用 Bearer [REDACTED] 和 [REDACTED] 还有 password=[REDACTED] 换行");
        assert_eq!(redact("一二三四五", 3), "一二三");
    }
}
