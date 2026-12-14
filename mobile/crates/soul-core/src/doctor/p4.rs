//! P3/P4 落地的检查项，以及 `diagnose`（把问题翻译成「说了什么 / 意味着什么 / 在哪里 / 怎么修 / 去看哪」）。

use std::fs;
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

use super::{Context, Mode, Outcome, Status, out};
use crate::echo::{ngram, self_asm};
use crate::paths::Paths;
use crate::session::SessionStore;

pub fn check_sessions(ctx: &Context<'_>, _: Mode) -> Outcome {
    let store = SessionStore::new(ctx.paths.clone());
    let list = match store.list() {
        Ok(l) => l,
        Err(e) => return out(Status::Error, "列不出会话", vec![e.to_string()]),
    };
    let root = ctx.paths.sessions();
    let mut bad = Vec::new();
    if let Ok(rd) = fs::read_dir(&root) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !crate::session::frame::is_session_id(&name) {
                continue;
            }
            match store.header(&name) {
                Err(err) => bad.push(format!("v4log:{name}#seq=0：会话头读不出来（{err}）")),
                Ok(_) => {
                    if let Err(err) = store.index(&name) {
                        bad.push(format!("v4log:{name}：索引重建不了（{err}）"));
                    }
                }
            }
        }
    }
    if bad.is_empty() {
        out(Status::Ok, format!("{} 个会话，会话头和索引都对得上", list.len()), vec![])
    } else {
        out(Status::Error, format!("{} 个会话坏了", bad.len()), bad)
    }
}

pub fn check_sandbox(ctx: &Context<'_>, _: Mode) -> Outcome {
    let ws = ctx.paths.workspace();
    match fs::symlink_metadata(&ws) {
        Err(_) => out(Status::Info, "工作区还没建（第一次用文件工具时建）", vec![]),
        Ok(m) if m.file_type().is_symlink() => out(Status::Error, "工作区本身是符号链接：沙盒会被绕出去", vec![ws.display().to_string()]),
        Ok(m) if !m.is_dir() => out(Status::Error, "工作区不是目录", vec![ws.display().to_string()]),
        Ok(_) => out(Status::Ok, "工作区是普通目录；文件工具拒绝 ..、绝对路径和途经的符号链接", vec![]),
    }
}

pub fn check_loop(ctx: &Context<'_>, _: Mode) -> Outcome {
    let store = SessionStore::new(ctx.paths.clone());
    let mut hits = Vec::new();
    for m in store.list().unwrap_or_default().into_iter().take(20) {
        for f in store.recent(&m.id, 200).unwrap_or_default() {
            if f.kind == "event" && f.sub_kind() == Some("loop-repeat-break") {
                hits.push(format!("v4log:{}#seq={}", m.id, f.seq));
            }
        }
    }
    if hits.is_empty() {
        out(Status::Ok, "最近的会话里没有死循环熔断", vec![])
    } else {
        out(Status::Warn, format!("最近有 {} 次死循环熔断（同参数反复调用工具）", hits.len()), hits)
    }
}

pub fn check_index(ctx: &Context<'_>, _: Mode) -> Outcome {
    let meta_path = ctx.paths.hub().join("index").join(ngram::META_FILE);
    if !meta_path.exists() {
        return out(Status::Info, "索引还没建（心跳 S2 会建）", vec![]);
    }
    let meta = ngram::load_meta(ctx.paths);
    let mut bad = Vec::new();
    let mut shards = 0;
    for (source, sm) in &meta.sources {
        for s in &sm.shards {
            shards += 1;
            let p = ctx.paths.hub().join("index").join("ngram").join(source).join(format!("{}.idx", s.name));
            let ok = fs::read(&p).map(|b| crate::agent::context::sha256_hex(&String::from_utf8_lossy(&b)) == s.sha256).unwrap_or(false);
            if !ok {
                bad.push(format!("hub/index/ngram/{source}/{}.idx：缺失或 sha256 对不上", s.name));
            }
        }
    }
    if bad.is_empty() {
        out(Status::Ok, format!("{} 个来源、{shards} 个分片，sha256 全对", meta.sources.len()), vec![])
    } else {
        out(Status::Error, format!("{} 个分片坏了（下次心跳会重建）", bad.len()), bad)
    }
}

// —— SELF 体检的三条判据（照电脑端 `src/tools/self.mjs` 的 checkSelf；`soul_self` 工具与体检项 `self` 共用）——

/// 活体段标记：它之前是手写不变量，之后应当是自动生成的。
pub const SELF_LIVE_MARK: &str = "## 活体";

/// 判据①的正则，与电脑端一字不差（改一个字就是换判据）。
static SELF_LINK_LIKE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(详见|参见|见\s*`?[^`\s]+\.(md|json|txt)|参考\s*`?[^`\s]+\.(md|json))").expect("合法正则"));
static SELF_LIVE_AUTO: LazyLock<Regex> = LazyLock::new(|| Regex::new("自动生成|自动装配").expect("合法正则"));

const WHY_EXISTS: &str = "读不到这一页，三条判据一条都验不了：而「没验」和「没问题」看起来一模一样。";
const WHY_LINKS: &str = "指向一个可能会静默消失的地方，等于没有指向。";
const WHY_BUDGET: &str = "超了会被截，而截了是无声的：你不会知道少了哪一段。";
const WHY_LIVE: &str = "时钟、未结这类每轮在变的东西必须自动生成；手写的那一段迟早会和事实不一致，而且不一致时你不会知道。";

/// 一条判据的结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SelfCheck {
    pub id: &'static str,
    pub title: &'static str,
    pub ok: bool,
    pub why: &'static str,
    pub detail: Vec<String>,
}

/// SELF 体检报告。`code`：`OK` / `MISSING`（三份源文件装配出来是空的）/ `ISSUES`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SelfAudit {
    pub ok: bool,
    pub code: &'static str,
    pub bytes: usize,
    pub budget: usize,
    pub pct: u64,
    pub checks: Vec<SelfCheck>,
    pub failed: Vec<&'static str>,
    /// 没检查的判据（没检查不等于通过）。
    pub skipped: Vec<&'static str>,
    pub hint: String,
}

/// 按第一个活体标记切成「骨架 / 活体」两段；没有标记时活体为空、`cut` 为 `None`。
pub fn split_live(text: &str) -> (&str, &str, Option<usize>) {
    match text.find(SELF_LIVE_MARK) {
        Some(i) => (&text[..i], &text[i..], Some(i)),
        None => (text, "", None),
    }
}

/// 对装配出来的 SELF 正文跑三条判据（纯函数）。`budget` 只能往严里调：超过装配上限 12288 时按 12288 算。
///
/// 与电脑端的偏离：手机端的 SELF 里本来没有活体段，时间、未结等每轮在变的信息由回合包尾自动生成
/// （`agent/tail.rs` 的运行时上下文）。所以判据③改成：**有手写的「## 活体」段而且没标自动生成 / 自动装配**才算不过；
/// 没有活体段算过（电脑端没有活体段就判不过）。
pub fn audit_self_text(text: &str, budget: usize) -> SelfAudit {
    let budget = if budget == 0 { self_asm::SELF_BUDGET_BYTES } else { budget.min(self_asm::SELF_BUDGET_BYTES) };
    let bytes = text.len();
    let pct = ((bytes as f64 / budget as f64) * 100.0).round() as u64;
    let mut checks = Vec::new();
    if text.trim().is_empty() {
        checks.push(SelfCheck {
            id: "exists",
            title: "⓪ 这一页在哪",
            ok: false,
            why: WHY_EXISTS,
            detail: vec!["hub/SELF.src.md、USER.md、MEMORY.md 装配出来是空的".into()],
        });
        return SelfAudit {
            ok: false,
            code: "MISSING",
            bytes,
            budget,
            pct,
            checks,
            failed: vec!["exists"],
            skipped: vec!["links", "budget", "live"],
            hint: "先写一页「不变量」：我是谁 / 不能做什么 / 约束分几级 / 要查东西时去哪。这个检查不会替你写它：那一页只能是你的。".into(),
        };
    }
    checks.push(SelfCheck { id: "exists", title: "⓪ 这一页在哪", ok: true, why: WHY_EXISTS, detail: vec!["hub/SELF.md（由 SELF.src.md + USER.md + MEMORY.md 装配）".into()] });
    let (bone, live, cut) = split_live(text);
    let links: Vec<String> = bone
        .lines()
        .enumerate()
        .filter(|(_, l)| SELF_LINK_LIKE.is_match(l))
        .map(|(i, l)| format!("{}: {}", i + 1, l.trim().chars().take(76).collect::<String>()))
        .collect();
    checks.push(SelfCheck { id: "links", title: "① 没有「详见某某」的指向", ok: links.is_empty(), why: WHY_LINKS, detail: links });
    checks.push(SelfCheck {
        id: "budget",
        title: "② 没超预算",
        ok: bytes <= budget,
        why: WHY_BUDGET,
        detail: vec![format!("{bytes} / {budget} 字节（{pct}%）")],
    });
    let (live_ok, live_detail) = match cut {
        None => (true, "没有手写的「## 活体」段：时间、未结等每轮在变的信息由回合包尾自动生成".to_string()),
        Some(i) => {
            // 同电脑端 `text.slice(0, cut).split('\n').length`
            let line_no = text[..i].split('\n').count();
            if SELF_LIVE_AUTO.is_match(live) {
                (true, format!("标记在，第 {line_no} 行起"))
            } else {
                (false, format!("「{SELF_LIVE_MARK}」段（第 {line_no} 行起）既没写「自动生成」也没写「自动装配」"))
            }
        }
    };
    checks.push(SelfCheck { id: "live", title: "③ 活体段是自动生成的", ok: live_ok, why: WHY_LIVE, detail: vec![live_detail] });
    let failed: Vec<&'static str> = checks.iter().filter(|c| !c.ok).map(|c| c.id).collect();
    let hint = if failed.is_empty() {
        "三条全过。这一页守住了它该守的东西。".to_string()
    } else {
        format!("逐条修：{}。这三条不是风格要求：它们各自对应一种「无声的坏」。", failed.join(" / "))
    };
    SelfAudit { ok: failed.is_empty(), code: if failed.is_empty() { "OK" } else { "ISSUES" }, bytes, budget, pct, checks, failed, skipped: vec![], hint }
}

/// 装配当前的 SELF 并跑三条判据（只读，不写 SELF.md）。
pub fn audit_self(paths: &Paths, budget: usize) -> SelfAudit {
    audit_self_text(&self_asm::render(paths), budget)
}

pub fn check_self(ctx: &Context<'_>, _: Mode) -> Outcome {
    let text = self_asm::render(ctx.paths);
    if text.len() > self_asm::SELF_BUDGET_BYTES {
        return out(
            Status::Error,
            format!("SELF 装配后 {} 字节，超过上限 {}：判 error，不截断", text.len(), self_asm::SELF_BUDGET_BYTES),
            vec!["hub/SELF.src.md".into(), "hub/USER.md".into(), "hub/MEMORY.md".into()],
        );
    }
    // 判据①③：有「详见某某」的指向、或手写的活体段，报 warn（判据②就是上面的超预算）
    let audit = audit_self_text(&text, self_asm::SELF_BUDGET_BYTES);
    let soft: Vec<&SelfCheck> = audit.checks.iter().filter(|c| !c.ok && (c.id == "links" || c.id == "live")).collect();
    if !soft.is_empty() {
        let evidence = soft.iter().flat_map(|c| c.detail.iter().map(move |d| format!("{}：{d}", c.title))).collect();
        return out(Status::Warn, format!("SELF 有 {} 条判据没过（{}）", soft.len(), soft.iter().map(|c| c.title).collect::<Vec<_>>().join("、")), evidence);
    }
    match fs::read(ctx.paths.hub().join("SELF.md")) {
        Err(_) => out(Status::Info, format!("还没装配（心跳 S3 会装配），预计 {} 字节", text.len()), vec![]),
        Ok(b) if b == text.as_bytes() => out(Status::Ok, format!("SELF.md {} 字节，和源文件一致", b.len()), vec![]),
        Ok(_) => out(Status::Warn, "SELF.md 落后于源文件（下次心跳 S3 会重新装配）", vec!["hub/SELF.md".into()]),
    }
}

pub fn check_heartbeat(ctx: &Context<'_>, _: Mode) -> Outcome {
    let st = crate::heartbeat::load_state(ctx.paths);
    if let Some(r) = &st.current_run {
        return out(Status::Warn, format!("上次心跳停在 {}（被杀或到了截止时间），下次接着跑", r.step_cursor), vec![format!("runId={}", r.run_id)]);
    }
    match &st.last_result {
        None => out(Status::Info, "还没跑过心跳", vec![]),
        Some(r) if !r.ok => out(Status::Warn, format!("上次心跳有 {} 步失败", r.failed.len()), r.failed.iter().map(|s| format!("步骤 {s}")).collect()),
        Some(_) => out(Status::Ok, format!("上次心跳全部成功，今天跑了 {} 次", st.runs_today), vec![]),
    }
}

pub fn check_events(ctx: &Context<'_>, _: Mode) -> Outcome {
    let errs: Vec<String> = fs::read_to_string(crate::events::errors_path(ctx.paths))
        .map(|s| s.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).map(|v| format!("事件队列第 {} 行：{}", v["queueLine"], v["why"].as_str().unwrap_or(""))).collect())
        .unwrap_or_default();
    if errs.is_empty() {
        out(Status::Ok, "事件队列没有坏行", vec![])
    } else {
        out(Status::Warn, format!("事件队列有 {} 个坏行（已跳过，记在 events/errors.jsonl）", errs.len()), errs.into_iter().rev().take(10).collect())
    }
}

pub fn check_clock(ctx: &Context<'_>, _: Mode) -> Outcome {
    let st = crate::heartbeat::load_state(ctx.paths);
    let now = crate::session::frame::now_ms();
    match st.last_beat_wall_ms {
        Some(last) if last > now + 60_000 => out(
            Status::Warn,
            format!("系统时间比上次心跳还早 {} 分钟：时间被往回调过", (last - now) / 60_000),
            vec![format!("lastBeatWallMs={last}"), format!("now={now}")],
        ),
        _ => out(Status::Ok, "时钟没有回拨", vec![]),
    }
}

pub fn check_vital(ctx: &Context<'_>, _: Mode) -> Outcome {
    let p = ctx.paths.soul().join("30-状态").join("VITAL.md");
    match fs::read_to_string(&p) {
        Ok(s) if !s.trim().is_empty() => out(Status::Ok, format!("VITAL.md {} 字节", s.len()), vec![]),
        Ok(_) => out(Status::Warn, "VITAL.md 是空的：方向与预算没有权威源", vec!["soul/30-状态/VITAL.md".into()]),
        Err(_) => out(Status::Error, "VITAL.md 不见了：方向与预算没有权威源", vec!["soul/30-状态/VITAL.md".into()]),
    }
}

/// 诊断：说了什么 / 意味着什么 / 在哪里 / 怎么修 / 去看哪。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnosis {
    pub check_id: String,
    pub says: String,
    pub means: String,
    pub locations: Vec<String>,
    pub fix: String,
    pub look_at: String,
}

/// 每个检查项的诊断文本（注册表里的每一项都要有）。
pub fn diagnosis_text(id: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match id {
        "paths" => ("数据根缺目录或写不进去", "所有落盘都会失败", "重新打开 App 会补齐骨架；仍然失败就检查存储空间和权限"),
        "atomic" => ("原子写探针失败", "写到一半被杀时可能留下坏文件", "检查存储空间；仍然失败请导出诊断给开发者"),
        "install" => ("安装标记缺失或损坏", "升级迁移判断不了版本", "重新打开 App 会重写 install.json"),
        "assets" => ("骨架文件不全", "书房地图、宪章等门面文件缺了", "重新打开 App 会补齐（不会覆盖你改过的文件）"),
        "mo" => ("账本校验没通过或只读", "账本不能再写，只能读校验通过的前缀", "不要手改账本；导出诊断，按证据里的行号排查"),
        "authority" => ("数据根里有没登记的文件", "可能长出了第二个真源", "看证据里的路径，确认是不是该删的临时文件"),
        "storage" => ("存储空间不足", "账本会转为只读，回合可能写不进帧", "清理手机空间"),
        "secrets" => ("有密钥解不开", "对应的供应商用不了", "到设置里重新输入 API Key"),
        "net" => ("当前供应商还不能用", "发不了对话", "到设置里填 Key 或换一个免 key 的本机服务"),
        "sessions" => ("有会话的头或索引坏了", "这个会话翻不了页或续不上", "索引是衍生物，删掉会自动重建；会话头坏了请导出诊断"),
        "tools" => ("工具与守卫检查还没落地", "—", "—"),
        "sandbox" => ("工作区不是普通目录", "文件工具的沙盒可能被绕出去", "删掉 workspace 让 App 重建"),
        "loop" => ("最近有死循环熔断", "模型反复用同样的参数调同一个工具", "换个说法让它换策略；看证据里的门牌回看原文"),
        "clock" => ("系统时间被往回调过", "心跳只跑廉价步骤，日期相关的判断可能错", "把手机时间改回自动"),
        "doorsign" => ("压缩检查点的回取链断了", "压缩前的原文按门牌取不回来，模型以为还能找", "看证据里的检查点门牌；帧文件只追加，原文丢了多半是文件被手动改过，导出诊断给开发者"),
        "compaction" => ("压缩检查点的结构不完整", "这一段压缩的时间轴和覆盖范围不可信，续接可能漏东西", "看证据里的检查点；在会话里手动换气一次会写一个新的完整检查点"),
        "index" => ("检索索引的分片缺失或损坏", "记忆检索会漏结果", "下次心跳会按两阶段回执自动重建；也可以在体检页手动心跳"),
        "self" => ("SELF 超预算或落后于源文件", "超预算时自我层推不进上下文", "精简 hub/SELF.src.md、USER.md、MEMORY.md 到 12288 字节以内"),
        "heartbeat" => ("心跳停在半路或有步骤失败", "索引、SELF、事件层可能没更新", "看证据里的步骤；在体检页点「立即心跳」重跑"),
        "hot" => ("热记忆快把 SELF 预算占满了", "人格和用户画像会被挤得推不进上下文", "精简 hub/MEMORY.md，把不常用的挪进书房或账本"),
        "identity" => ("身份判据对不上", "谁是当前主导、能不能写 promise 可能判错", "看证据里的 lead 行；世代号要一代代往上走，ref 要指得到会话或账本行"),
        "anchor" => ("有门牌取不回原文", "引用这些门牌的地方回取会失败", "看证据里的门牌；指向删掉的会话的属于正常现象，其余导出诊断给开发者"),
        "events" => ("事件队列有坏行", "那几条上报没进收件箱", "看证据里的行号，修好上报方；坏行不会被重读"),
        "vital" => ("VITAL.md 缺失或为空", "方向与预算没有权威源", "重新打开 App 会从模板补回（不会覆盖已有内容）"),
        "archive" | "migrate" => ("这一项还没落地", "—", "—"),
        _ => return None,
    })
}

pub fn diagnose(item: &super::CheckItem) -> Option<Diagnosis> {
    let (says, means, fix) = diagnosis_text(&item.id)?;
    Some(Diagnosis {
        check_id: item.id.clone(),
        says: format!("{}：{}", says, item.detail),
        means: means.into(),
        locations: item.evidence.clone(),
        fix: fix.into(),
        look_at: format!("体检页「{}」一项的证据", item.label),
    })
}

#[cfg(test)]
mod self_audit_tests {
    use super::*;

    #[test]
    fn clean_self_passes_all_three() {
        let a = audit_self_text("# 我\n我叫小墨，住在手机里。\n", 0);
        assert!(a.ok, "{a:?}");
        assert_eq!(a.code, "OK");
        assert_eq!(a.budget, self_asm::SELF_BUDGET_BYTES);
        assert!(a.checks.iter().all(|c| c.ok));
        assert!(a.checks.iter().find(|c| c.id == "live").unwrap().detail[0].contains("回合包尾自动生成"));
    }

    #[test]
    fn links_in_bone_fail_but_not_in_auto_live() {
        let text = "# 我\n规矩详见 rules.md\n\n## 活体（自动生成）\n未结的事参见 todo.md\n";
        let a = audit_self_text(text, 0);
        assert_eq!(a.failed, vec!["links"]);
        let links = a.checks.iter().find(|c| c.id == "links").unwrap();
        assert_eq!(links.detail, vec!["2: 规矩详见 rules.md".to_string()], "活体段里的「参见」不算手写指向");
        assert_eq!(a.code, "ISSUES");
        assert!(a.hint.contains("links"));
    }

    #[test]
    fn handwritten_live_section_fails() {
        let a = audit_self_text("# 我\n\n## 活体\n现在是早上八点。\n", 0);
        assert_eq!(a.failed, vec!["live"]);
        assert!(a.checks.iter().find(|c| c.id == "live").unwrap().detail[0].contains("第 3 行起"));
        let ok = audit_self_text("# 我\n\n## 活体（自动装配）\n", 0);
        assert!(ok.ok, "认「自动装配」");
    }

    #[test]
    fn budget_only_tightens_and_empty_is_missing() {
        let text = "字".repeat(100);
        assert!(audit_self_text(&text, 100).failed.contains(&"budget"));
        assert_eq!(audit_self_text(&text, 999_999).budget, self_asm::SELF_BUDGET_BYTES, "只能往严里调");
        let m = audit_self_text("  \n", 0);
        assert_eq!((m.code, m.ok), ("MISSING", false));
        assert_eq!(m.skipped, vec!["links", "budget", "live"]);
    }

    #[test]
    fn doctor_self_check_warns_on_links() {
        let d = tempfile::tempdir().unwrap();
        let p = Paths::new(d.path().join("data"), d.path().join("cache")).unwrap();
        fs::create_dir_all(p.hub()).unwrap();
        fs::write(p.hub().join("SELF.src.md"), "# 我\n怎么做事详见 handbook.md\n").unwrap();
        let ctx = Context::new(&p, None);
        let o = check_self(&ctx, Mode::Fast);
        assert_eq!(o.status, Status::Warn, "{} {:?}", o.detail, o.evidence);
        assert!(o.evidence[0].contains("handbook.md"), "{:?}", o.evidence);
        fs::write(p.hub().join("SELF.src.md"), "# 我\n干干净净。\n").unwrap();
        assert_eq!(check_self(&ctx, Mode::Fast).status, Status::Info, "没装配过：维持原来的 info");
    }
}
