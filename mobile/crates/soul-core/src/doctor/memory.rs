//! 记忆类体检（内核#R-25）：门牌回取链、压缩产物结构、门牌抽样回取、热记忆上限、身份判据。
//!
//! 电脑端这几项靠外部的 echo-doctor / echo-sentinel，它们只在电脑上（K5）；手机端用自己的检查项，
//! 判据对着六层登记（`layers.rs`）里的失败模式写。
//!
//! - **只读**：会话存储一律标成只读（索引对不上只在内存里重建），一个字节都不写，整体只读时照样能跑。
//! - 为了不让体检拖太久，每项最多看最近更新的 [`MAX_SESSIONS`] 个会话（活动区、归档区各算），账本最多看最近
//!   [`ANCHOR_LEDGER_ROWS`] 行的引用。
//! - 状态口径：结构坏了（回取链断、检查点字段缺失）是 error；可能是用户自己操作造成的（门牌指向删掉的会话、
//!   热记忆偏多、世代号倒退）是 warn；还没有可查的东西（没检查点、没 lead）是 ok 或 info。

use std::collections::BTreeSet;

use serde_json::Value;

use super::{Context, Mode, Outcome, Status, out};
use crate::compact::threads::SIDECAR_FILE;
use crate::echo::self_asm::{self, SELF_BUDGET_BYTES};
use crate::session::store::ImagePolicy;
use crate::session::{Frame, SessionStore};

/// 每项最多看几个会话（每个区，按最近更新）。
pub const MAX_SESSIONS: usize = 50;
/// 门牌抽样：看账本最近多少行的引用。
pub const ANCHOR_LEDGER_ROWS: usize = 200;
/// 热记忆（MEMORY.md）占 SELF 预算的比例：到这个数报 warn……
pub const HOT_WARN_PCT: usize = 80;
/// ……到这个数报 error（对应电脑端 mnemon 的 80% / 90% 两档）。
pub const HOT_ERROR_PCT: usize = 90;

/// 活动区和归档区，都标成只读。
fn stores(ctx: &Context<'_>) -> [(SessionStore, bool); 2] {
    let active = SessionStore::new(ctx.paths.clone());
    active.set_read_only(true);
    let archive = SessionStore::archive(ctx.paths.clone());
    archive.set_read_only(true);
    [(active, false), (archive, true)]
}

/// 一个区里最近更新的会话 id。
fn recent_sessions(store: &SessionStore) -> Vec<String> {
    store.list().map(|l| l.into_iter().take(MAX_SESSIONS).map(|m| m.id).collect()).unwrap_or_default()
}

/// 会话里的压缩检查点帧（`summary` 且 `kind = native-checkpoint`），按 seq 升序。只读这几帧。
fn checkpoints(store: &SessionStore, sid: &str) -> std::io::Result<Vec<Frame>> {
    let idx = store.index(sid)?;
    let lines: Vec<_> = idx.into_iter().filter(|l| l.kind == "summary").collect();
    if lines.is_empty() {
        return Ok(vec![]);
    }
    Ok(store.read_frames(sid, &lines, ImagePolicy::Stub)?.into_iter().filter(|f| f.sub_kind() == Some("native-checkpoint")).collect())
}

fn num(f: &Frame, key: &str) -> Option<i64> {
    f.fields.get(key).and_then(Value::as_i64)
}

fn here(sid: &str, f: &Frame) -> String {
    format!("v4log:{sid}#seq={}", f.seq)
}

/// 压缩产物结构（深检）：每个检查点都要有正文、格式、覆盖范围（起 ≤ 止）、时间轴状态；热尾起点在覆盖范围之后；
/// 线索 sidecar 要是 JSON。
pub fn check_compaction(ctx: &Context<'_>, _: Mode) -> Outcome {
    let (mut seen, mut bad) = (0usize, Vec::new());
    for (store, _) in stores(ctx) {
        for sid in recent_sessions(&store) {
            let cps = match checkpoints(&store, &sid) {
                Ok(c) => c,
                Err(e) => {
                    bad.push(format!("{sid}：读不了检查点（{e}）"));
                    continue;
                }
            };
            for f in &cps {
                seen += 1;
                let mut why = Vec::new();
                if f.text().trim().is_empty() {
                    why.push("正文是空的");
                }
                if f.fields.get("format").and_then(Value::as_str).is_none_or(str::is_empty) {
                    why.push("缺 format");
                }
                match (num(f, "coveredFromSeq"), num(f, "coveredToSeq")) {
                    (Some(a), Some(b)) if a <= b => {
                        if num(f, "tailStartSeq").is_some_and(|t| t <= b) {
                            why.push("热尾起点不在覆盖范围之后");
                        }
                    }
                    (Some(_), Some(_)) => why.push("覆盖范围起点比终点大"),
                    _ => why.push("缺覆盖范围"),
                }
                if !f.fields.get("timelineState").is_some_and(Value::is_object) {
                    why.push("缺时间轴状态");
                }
                if !why.is_empty() {
                    bad.push(format!("{}：{}", here(&sid, f), why.join("，")));
                }
            }
            if !cps.is_empty()
                && let Ok(dir) = store.dir(&sid)
                && let Ok(text) = std::fs::read_to_string(dir.join(SIDECAR_FILE))
                && serde_json::from_str::<Value>(&text).is_err()
            {
                bad.push(format!("{sid}/{SIDECAR_FILE}：线索 sidecar 不是 JSON（下次压缩会从帧里重建）"));
            }
        }
    }
    match (seen, bad.is_empty()) {
        (0, true) => out(Status::Ok, "还没有压缩检查点", vec![]),
        (n, true) => out(Status::Ok, format!("{n} 个检查点结构完整"), vec![]),
        (n, false) => out(Status::Error, format!("{n} 个检查点里有 {} 处结构问题", bad.len()), bad),
    }
}

/// 门牌：压缩后的回取链（深检）。每个检查点的门牌要和覆盖范围一致，覆盖范围首尾两帧的原文要还在
/// （帧文件只追加，原文不该丢）；同一个会话里检查点的覆盖终点不能倒退。
pub fn check_doorsign(ctx: &Context<'_>, _: Mode) -> Outcome {
    let (mut seen, mut bad) = (0usize, Vec::new());
    for (store, _) in stores(ctx) {
        for sid in recent_sessions(&store) {
            let (Ok(cps), Ok(idx)) = (checkpoints(&store, &sid), store.index(&sid)) else {
                bad.push(format!("{sid}：读不了索引或检查点"));
                continue;
            };
            let seqs: BTreeSet<u64> = idx.iter().map(|l| l.seq).collect();
            let mut last_to: Option<i64> = None;
            for f in &cps {
                seen += 1;
                let (Some(a), Some(b)) = (num(f, "coveredFromSeq"), num(f, "coveredToSeq")) else {
                    bad.push(format!("{}：缺覆盖范围，回取链接不上", here(&sid, f)));
                    continue;
                };
                let want = format!("v4log:{sid}#seq={a}-{b}");
                let ptr = f.fields.get("ptr").and_then(Value::as_str).unwrap_or("");
                if ptr != want {
                    bad.push(format!("{}：门牌是「{ptr}」，覆盖范围是 {a}-{b}", here(&sid, f)));
                }
                for end in [a, b] {
                    if end < 0 || !seqs.contains(&(end as u64)) {
                        bad.push(format!("{}：覆盖范围的 seq {end} 取不回原文", here(&sid, f)));
                    }
                }
                if last_to.is_some_and(|p| b < p) {
                    bad.push(format!("{}：覆盖终点 {b} 比上一个检查点的 {} 还早", here(&sid, f), last_to.unwrap_or_default()));
                }
                last_to = Some(last_to.map_or(b, |p| p.max(b)));
            }
        }
    }
    match (seen, bad.is_empty()) {
        (0, true) => out(Status::Ok, "还没有压缩检查点，没有回取链要查", vec![]),
        (n, true) => out(Status::Ok, format!("{n} 个检查点的回取链都接得上"), vec![]),
        (n, false) => out(Status::Error, format!("{n} 个检查点里有 {} 处回取链断了", bad.len()), bad),
    }
}

/// 一个门牌能不能回取。`Err` 带原因。
fn resolvable(ctx: &Context<'_>, stores: &[(SessionStore, bool); 2], ptr: &str) -> Result<(), String> {
    if let Some(n) = ptr.strip_prefix("墨:") {
        let n: u64 = n.trim().parse().map_err(|_| "行号不是数字".to_string())?;
        let len = ctx.ledger.map(|l| l.len()).unwrap_or(0);
        return if n >= 1 && n <= len { Ok(()) } else { Err(format!("账本只有 {len} 行")) };
    }
    if let Some(rest) = ptr.strip_prefix("v4log:") {
        let (sid, spec) = rest.split_once("#seq=").ok_or("门牌格式不对")?;
        let first: u64 = spec.split('-').next().unwrap_or("").trim().parse().map_err(|_| "seq 不是数字".to_string())?;
        let store = stores.iter().find(|(s, _)| s.exists(sid)).map(|(s, _)| s).ok_or("会话不在了（删掉了？）")?;
        let idx = store.index(sid).map_err(|e| format!("读不了索引：{e}"))?;
        return if idx.iter().any(|l| l.seq == first) { Ok(()) } else { Err(format!("会话里没有 seq {first}")) };
    }
    if let Some(rest) = ptr.strip_prefix("file:") {
        let path = match rest.rsplit_once(':') {
            Some((p, line)) if line.chars().all(|c| c.is_ascii_digit()) && !line.is_empty() => p,
            _ => rest,
        };
        let p = crate::paths::resolve_inside(ctx.paths.root(), path).map_err(|e| format!("路径不合法：{e}"))?;
        return if p.is_file() { Ok(()) } else { Err("文件不在了".into()) };
    }
    Err("不认识的门牌".into())
}

/// 门牌可回取（快检）：抽查账本最近几行里引用的门牌（墨 / v4log / file），以及每个会话最后一个检查点的门牌，
/// 看能不能取回原文。
pub fn check_anchor(ctx: &Context<'_>, _: Mode) -> Outcome {
    let ss = stores(ctx);
    let mut ptrs: Vec<(String, String)> = Vec::new(); // (出处, 门牌)
    if let Some(l) = ctx.ledger {
        let all = l.entries();
        for e in &all[all.len().saturating_sub(ANCHOR_LEDGER_ROWS)..] {
            if let Some(r) = e.reference.as_deref().map(str::trim)
                && ["墨:", "v4log:", "file:"].iter().any(|p| r.starts_with(p))
            {
                ptrs.push((format!("墨:{}", e.row_id), r.to_string()));
            }
        }
    }
    for (store, _) in &ss {
        for sid in recent_sessions(store) {
            if let Some(f) = checkpoints(store, &sid).ok().and_then(|c| c.into_iter().last())
                && let Some(p) = f.fields.get("ptr").and_then(Value::as_str)
            {
                ptrs.push((here(&sid, &f), p.to_string()));
            }
        }
    }
    let bad: Vec<String> = ptrs.iter().filter_map(|(from, p)| resolvable(ctx, &ss, p).err().map(|why| format!("{from} → {p}：{why}"))).collect();
    match (ptrs.len(), bad.is_empty()) {
        (0, true) => out(Status::Ok, "还没有要回取的门牌", vec![]),
        (n, true) => out(Status::Ok, format!("抽查 {n} 个门牌，都取得回来"), vec![]),
        (n, false) => out(Status::Warn, format!("抽查 {n} 个门牌，{} 个取不回来", bad.len()), bad),
    }
}

/// 热记忆上限（快检）：MEMORY.md 占 SELF 预算（12288 字节）的比例。到 80% 提醒，到 90% 报错：
/// 热记忆挤满了预算，人格和用户画像就推不进上下文了。
pub fn check_hot(ctx: &Context<'_>, _: Mode) -> Outcome {
    let mem = self_asm::parts(ctx.paths).into_iter().find(|(name, _)| *name == "MEMORY.md").map(|(_, n)| n).unwrap_or(0);
    let pct = mem * 100 / SELF_BUDGET_BYTES;
    let ev = vec![format!("hub/MEMORY.md：{mem} 字节，占 SELF 预算 {SELF_BUDGET_BYTES} 字节的 {pct}%")];
    if pct >= HOT_ERROR_PCT {
        out(Status::Error, format!("热记忆占了 SELF 预算的 {pct}%（≥ {HOT_ERROR_PCT}%）"), ev)
    } else if pct >= HOT_WARN_PCT {
        out(Status::Warn, format!("热记忆占了 SELF 预算的 {pct}%（≥ {HOT_WARN_PCT}%）"), ev)
    } else {
        out(Status::Ok, format!("热记忆 {mem} 字节，占 SELF 预算的 {pct}%"), vec![])
    }
}

/// 从「第 N 代」里取出 N：认阿拉伯数字，也认一到九百九十九的中文数字。取不出来返回 None。
pub fn parse_generation(text: &str) -> Option<u32> {
    let start = text.find('第')? + '第'.len_utf8();
    let rest = &text[start..];
    let end = rest.find('代')?;
    let s = rest[..end].trim();
    if s.is_empty() {
        return None;
    }
    if s.chars().all(|c| c.is_ascii_digit()) {
        return s.parse().ok();
    }
    let digit = |c: char| "零一二三四五六七八九".chars().position(|d| d == c).map(|p| p as u32);
    let (mut total, mut cur) = (0u32, 0u32);
    for c in s.chars() {
        match c {
            '百' => {
                total += cur.max(1) * 100;
                cur = 0;
            }
            '十' => {
                total += cur.max(1) * 10;
                cur = 0;
            }
            '两' => cur = 2,
            c => cur = digit(c)?,
        }
    }
    Some(total + cur)
}

/// 身份判据（快检）：本机 lead 的世代号要一代一代往上走（不倒退、不重复）；当前主导的 ref 要指得到东西
/// （`session:<会话>` 在活动区或归档区，或者 `墨:<行>` 在账本里）。还没有本机 lead 是 info：第一次交接主导时才会写。
pub fn check_identity(ctx: &Context<'_>, _: Mode) -> Outcome {
    let Some(l) = ctx.ledger else { return out(Status::Info, "没有账本可查", vec![]) };
    let leads: Vec<_> = l.entries().iter().filter(|e| e.entry_type == "lead" && e.is_local()).collect();
    let Some(current) = leads.last() else {
        return out(Status::Info, "还没有本机 lead：第一次交接主导时会写下，在那之前不能写 promise", vec![]);
    };
    let mut bad = Vec::new();
    let mut prev: Option<(u64, u32)> = None;
    for e in &leads {
        let Some(g) = parse_generation(&e.text) else { continue };
        if let Some((row, pg)) = prev
            && g <= pg
        {
            bad.push(format!("墨:{}：第 {g} 代，没比 墨:{row} 的第 {pg} 代往上走", e.row_id));
        }
        prev = Some((e.row_id, g));
    }
    let ss = stores(ctx);
    match current.reference.as_deref().map(str::trim) {
        Some(r) if r.starts_with("session:") => {
            let sid = &r["session:".len()..];
            if !ss.iter().any(|(s, _)| s.exists(sid)) {
                bad.push(format!("墨:{}：当前主导的 ref 指向的会话 {sid} 不在了", current.row_id));
            }
        }
        Some(r) if r.starts_with("墨:") || r.starts_with("v4log:") || r.starts_with("file:") => {
            if let Err(why) = resolvable(ctx, &ss, r) {
                bad.push(format!("墨:{}：当前主导的 ref「{r}」取不回来（{why}）", current.row_id));
            }
        }
        Some(_) | None => {}
    }
    if bad.is_empty() {
        let g = parse_generation(&current.text).map(|g| format!("第 {g} 代")).unwrap_or_else(|| "世代号认不出".into());
        out(Status::Ok, format!("本机 lead {} 条，当前主导在 墨:{}（{g}）", leads.len(), current.row_id), vec![])
    } else {
        out(Status::Warn, format!("身份判据有 {} 处对不上", bad.len()), bad)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generation_parses_digits_and_chinese() {
        for (t, want) in [
            ("第 1 代主导", Some(1)),
            ("第12代", Some(12)),
            ("我是第十二代主导", Some(12)),
            ("第十代", Some(10)),
            ("第二十代", Some(20)),
            ("第一百零五代", Some(105)),
            ("第两代", Some(2)),
            ("第三位", None),
            ("第 x 代", None),
        ] {
            assert_eq!(parse_generation(t), want, "{t}");
        }
    }
}
