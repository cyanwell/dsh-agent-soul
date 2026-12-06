//! P3/P4 落地的检查项，以及 `diagnose`（把问题翻译成「说了什么 / 意味着什么 / 在哪里 / 怎么修 / 去看哪」）。

use std::fs;

use super::{Context, Mode, Outcome, Status, out};
use crate::echo::{ngram, self_asm};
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

pub fn check_self(ctx: &Context<'_>, _: Mode) -> Outcome {
    let text = self_asm::render(ctx.paths);
    if text.len() > self_asm::SELF_BUDGET_BYTES {
        return out(
            Status::Error,
            format!("SELF 装配后 {} 字节，超过上限 {}：判 error，不截断", text.len(), self_asm::SELF_BUDGET_BYTES),
            vec!["hub/SELF.src.md".into(), "hub/USER.md".into(), "hub/MEMORY.md".into()],
        );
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
        "mo" => ("《墨》账本校验没通过或只读", "账本不能再写，只能读校验通过的前缀", "不要手改账本；导出诊断，按证据里的行号排查"),
        "authority" => ("数据根里有没登记的文件", "可能长出了第二个真源", "看证据里的路径，确认是不是该删的临时文件"),
        "storage" => ("存储空间不足", "账本会转为只读，回合可能写不进帧", "清理手机空间"),
        "secrets" => ("有密钥解不开", "对应的供应商用不了", "到设置里重新输入 API Key"),
        "net" => ("当前供应商还不能用", "发不了对话", "到设置里填 Key 或换一个免 key 的本机服务"),
        "sessions" => ("有会话的头或索引坏了", "这个会话翻不了页或续不上", "索引是衍生物，删掉会自动重建；会话头坏了请导出诊断"),
        "tools" => ("工具与守卫检查还没落地", "—", "—"),
        "sandbox" => ("工作区不是普通目录", "文件工具的沙盒可能被绕出去", "删掉 workspace 让 App 重建"),
        "loop" => ("最近有死循环熔断", "模型反复用同样的参数调同一个工具", "换个说法让它换策略；看证据里的门牌回看原文"),
        "clock" => ("系统时间被往回调过", "心跳只跑廉价步骤，日期相关的判断可能错", "把手机时间改回自动"),
        "doorsign" => ("门牌回取链检查还没落地", "—", "—"),
        "compaction" => ("压缩产物检查还没落地", "—", "—"),
        "index" => ("检索索引的分片缺失或损坏", "记忆检索会漏结果", "下次心跳会按两阶段回执自动重建；也可以在体检页手动心跳"),
        "self" => ("SELF 超预算或落后于源文件", "超预算时自我层推不进上下文", "精简 hub/SELF.src.md、USER.md、MEMORY.md 到 12288 字节以内"),
        "heartbeat" => ("心跳停在半路或有步骤失败", "索引、SELF、事件层可能没更新", "看证据里的步骤；在体检页点「立即心跳」重跑"),
        "hot" => ("热记忆上限检查还没落地", "—", "—"),
        "identity" => ("身份判据检查还没落地", "—", "—"),
        "anchor" => ("门牌可回取检查还没落地", "—", "—"),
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
