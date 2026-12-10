//! FFI 17「账本与洞察」（UI-CONTRACT §1.17 F）的合同测试（主机上跑，不联网）：
//! 账本筛选与统计、日记、续接预览与记录、自主状态、待办、六层、SELF 预算、存储占用。

mod common;

use std::path::Path;
use std::time::{Duration, SystemTime};

use common::*;
use serde_json::{Map, json};
use soul_core::session::{FrameType, SessionStore};
use soul_ffi::insight::*;
use soul_ffi::*;

const USER: &str = "11111111-1111-4111-8111-111111111111";
const OTHER: &str = "abcdef12-3456-4789-8abc-def012345678";

fn draft(entry_type: &str, text: &str, actor: &str) -> LedgerDraft {
    LedgerDraft { entry_type: entry_type.into(), text: text.into(), ledger_ref: None, feel: None, actor_uuid: actor.into(), audience: None, scene: None }
}

fn q(after_row: u64, limit: u32, entry_type: Option<&str>, keyword: Option<&str>) -> LedgerQuery {
    LedgerQuery { after_row, limit, entry_type: entry_type.map(str::to_string), keyword: keyword.map(str::to_string) }
}

fn rows(p: &LedgerPage) -> Vec<u64> {
    p.entries.iter().map(|e| e.row_id).collect()
}

fn core_paths(dir: &Path) -> soul_core::paths::Paths {
    soul_core::paths::Paths::existing(data_root(dir), dir.join("cache"))
}

fn invalid_field<T: std::fmt::Debug>(r: Result<T, SoulError>) -> (String, String) {
    match r {
        Err(SoulError::Invalid { code, field, .. }) => (code, field),
        other => panic!("应报 Invalid，实际 {other:?}"),
    }
}

fn is_not_found<T: std::fmt::Debug>(r: Result<T, SoulError>) -> bool {
    matches!(r, Err(SoulError::NotFound { .. }))
}

// —— 账本 ——

/// 筛选时 afterRow 是账本行号（不是筛选结果里的偏移），limit 按匹配行数算，hasMore 看最后一条之后还有没有匹配行，
/// total 照旧是整本账的行数。关键字不分大小写，命中正文、感受、引用、写入者。
#[test]
fn ledger_page_filter_uses_row_cursor_and_keeps_total() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    // 首装种子是第 1 行 container、第 2 行 fact
    engine.ledger_append(draft("fact", "今天下雨", USER)).unwrap(); // 3
    engine.ledger_append(draft("gain", "买到 Coffee 豆", USER)).unwrap(); // 4
    let mut d = draft("fact", "傍晚放晴", USER);
    d.feel = Some("心情像 COFFEE 一样".into());
    engine.ledger_append(d).unwrap(); // 5
    engine.ledger_append(draft("loss", "丢了伞", OTHER)).unwrap(); // 6
    engine.ledger_append(draft("fact", "晚上读书", USER)).unwrap(); // 7
    engine.ledger_append(draft("fact", "睡前喝 coffee", USER)).unwrap(); // 8
    let mut d = draft("fact", "回头看看那包豆子", USER);
    d.ledger_ref = Some("墨:4".into());
    engine.ledger_append(d).unwrap(); // 9
    let total = engine.ledger_stats().total;
    assert_eq!(total, 9);

    // 只要 fact：2、3、5、7、8、9
    let p = engine.ledger_page(q(0, 2, Some("fact"), None)).unwrap();
    assert_eq!((rows(&p), p.total, p.has_more), (vec![2, 3], total, true));
    let p = engine.ledger_page(q(3, 2, Some("fact"), None)).unwrap();
    assert_eq!((rows(&p), p.total, p.has_more), (vec![5, 7], total, true), "afterRow 是行号：从第 3 行之后接着找");
    let p = engine.ledger_page(q(7, 2, Some("fact"), None)).unwrap();
    assert_eq!((rows(&p), p.has_more), (vec![8, 9], false), "最后一条之后没有匹配行");
    let p = engine.ledger_page(q(4, 1, Some("fact"), None)).unwrap();
    assert_eq!((rows(&p), p.has_more), (vec![5], true), "afterRow 落在不匹配的行上也照行号算");
    let p = engine.ledger_page(q(9, 5, Some("fact"), None)).unwrap();
    assert_eq!((rows(&p), p.total, p.has_more), (vec![], total, false));
    let p = engine.ledger_page(q(0, 0, Some("fact"), None)).unwrap();
    assert_eq!(rows(&p), vec![2], "limit 至少 1");

    // 关键字不分大小写：正文、感受
    let p = engine.ledger_page(q(0, 50, None, Some("coffee"))).unwrap();
    assert_eq!((rows(&p), p.total, p.has_more), (vec![4, 5, 8], total, false));
    // 引用
    assert_eq!(rows(&engine.ledger_page(q(0, 50, None, Some("墨:4"))).unwrap()), vec![9]);
    // 写入者（by 是写入者 UUID 的前 8 位）
    assert_eq!(rows(&engine.ledger_page(q(0, 50, None, Some("ABCDEF12"))).unwrap()), vec![6]);
    // 类型和关键字一起
    let p = engine.ledger_page(q(0, 1, Some("fact"), Some(" COFFEE "))).unwrap();
    assert_eq!((rows(&p), p.has_more), (vec![5], true));
    let p = engine.ledger_page(q(5, 1, Some("fact"), Some("COFFEE"))).unwrap();
    assert_eq!((rows(&p), p.has_more), (vec![8], false));
    // 没有匹配
    let p = engine.ledger_page(q(0, 50, Some("promise"), None)).unwrap();
    assert_eq!((rows(&p), p.total, p.has_more), (vec![], total, false));

    // 空串等于不筛；不带条件和原来一样
    let plain = engine.ledger_page(q(0, 3, None, None)).unwrap();
    assert_eq!((rows(&plain), plain.total, plain.has_more), (vec![1, 2, 3], total, true));
    assert_eq!(engine.ledger_page(q(0, 3, Some(""), Some("  "))).unwrap(), plain);
}

/// 统计：本机 / 导入、八种类型、首末时间、当前主导；未结 = 全部 promise + shelved（含导入行），放了 7 天以上的算陈账。
#[test]
fn ledger_stats_counts_open_and_stale() {
    let dir = tempfile::tempdir().unwrap();
    {
        let (engine, _e) = open(dir.path(), true);
        let s = engine.ledger_stats();
        assert_eq!((s.total, s.local, s.imported, s.open_promises, s.open_shelved, s.stale_open, s.current_lead_row), (2, 2, 0, 0, 0, 0, None));
        assert_eq!(s.by_type.iter().map(|t| t.entry_type.as_str()).collect::<Vec<_>>(), ["lead", "promise", "fact", "shelved", "gain", "loss", "persona", "container"]);
        let mut lead = draft("lead", "我是第 1 代主导", USER);
        lead.ledger_ref = Some("墨:1".into());
        engine.ledger_append(lead).unwrap(); // 3
        engine.ledger_append(draft("promise", "周末一起整理书房", USER)).unwrap(); // 4
        engine.ledger_append(draft("shelved", "先放一放的旅行计划", USER)).unwrap(); // 5
    }
    // 引擎关着的时候直接往账本里补几条旧的（界面写不了过去的时间）
    {
        let paths = core_paths(dir.path());
        let mut l = soul_core::ledger::Ledger::open(&paths.ledger_dir(), &paths.import_batches()).unwrap();
        let ago = |days: i64| (chrono::Local::now() - chrono::Duration::days(days)).to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
        let old = |entry_type: &str, text: &str, days: i64| soul_core::ledger::AppendRequest {
            entry_type: entry_type.into(),
            text: text.into(),
            session_id: Some(USER.into()),
            by_user: true,
            allow_promise: true,
            t: Some(ago(days)),
            ..Default::default()
        };
        l.append(old("promise", "八天前答应的事", 8)).unwrap(); // 6
        l.append(old("shelved", "六天前搁下的事", 6)).unwrap(); // 7
        l.import_legacy_jsonl("desktop.jsonl", "{\"type\":\"shelved\",\"text\":\"电脑上搁了很久的事\",\"t\":\"2025-01-01T08:00:00+08:00\"}\n".as_bytes(), "test").unwrap(); // 8
    }
    let (engine, _e) = open(dir.path(), true);
    let s = engine.ledger_stats();
    assert_eq!((s.total, s.local, s.imported), (8, 7, 1));
    let count = |t: &str| s.by_type.iter().find(|x| x.entry_type == t).unwrap().count;
    assert_eq!((count("container"), count("fact"), count("lead"), count("promise"), count("shelved"), count("loss")), (1, 1, 1, 2, 3, 0));
    assert_eq!((s.open_promises, s.open_shelved), (2, 3));
    assert_eq!(s.stale_open, 2, "八天前的承诺和电脑上的旧搁置；六天前的不算");
    assert_eq!(s.current_lead_row, Some(3));
    assert!(s.first_t.is_some());
    assert_eq!(s.last_t.as_deref(), Some("2025-01-01T08:00:00+08:00"));
    assert_eq!(engine.ledger_page(q(0, 1, None, None)).unwrap().total, s.total);
}

// —— 日记 ——

fn write_at(path: &Path, text: &str, mtime: SystemTime) {
    std::fs::write(path, text).unwrap();
    std::fs::File::options().write(true).open(path).unwrap().set_modified(mtime).unwrap();
}

/// 列出 50-日记 下的 .md（新改的在前，标题取一级标题或第一个非空行）；读只收纯文件名 + .md，防穿越。
#[test]
fn diary_list_and_read() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    assert!(engine.diary_list().is_empty(), "骨架建了目录，还没有日记");
    let d = data_root(dir.path()).join("soul").join("50-日记");
    let now = SystemTime::now();
    let old_text = "\n# 十二月一日\n\n下雨，在家读书。\n";
    write_at(&d.join("2026-12-01.md"), old_text, now - Duration::from_secs(86_400));
    write_at(&d.join("随笔.md"), "\n\n今天读完了一本书\n## 小结\n", now);
    write_at(&d.join("notes.txt"), "不是日记", now);
    std::fs::create_dir_all(d.join("子目录.md")).unwrap();
    // 日记目录之外的文件
    std::fs::write(data_root(dir.path()).join("soul").join("secret.md"), "书房里的别的文件").unwrap();

    let list = engine.diary_list();
    let brief: Vec<(&str, &str)> = list.iter().map(|e| (e.name.as_str(), e.title.as_str())).collect();
    assert_eq!(brief, [("随笔.md", "今天读完了一本书"), ("2026-12-01.md", "十二月一日")]);
    assert_eq!(list[1].bytes, old_text.len() as u64);
    assert!(list.iter().all(|e| chrono::DateTime::parse_from_rfc3339(&e.modified_at).is_ok()), "{list:?}");

    assert_eq!(engine.diary_read("2026-12-01.md".into()).unwrap(), old_text);
    assert_eq!(engine.diary_read(" 随笔.md ".into()).unwrap(), "\n\n今天读完了一本书\n## 小结\n");
    for bad in ["", "../secret.md", "..\\secret.md", "../../install.json", "a/b.md", "/etc/passwd.md", "C:\\x.md", "notes.txt", ".md", "x..md"] {
        assert_eq!(invalid_field(engine.diary_read(bad.into())), ("BAD_NAME".to_string(), "name".to_string()), "{bad:?}");
    }
    assert!(is_not_found(engine.diary_read("不存在.md".into())));
    assert!(is_not_found(engine.diary_read("子目录.md".into())), "目录不当日记读");
}

// —— 续接 ——

fn arm(mode: ContinuityMode, custom_text: Option<&str>) -> ContinuityArm {
    ContinuityArm { mode, rounds: 4, max_chars: 2400, ttl_minutes: 30, custom_text: custom_text.map(str::to_string) }
}

/// 预览和装填同一套取材，不写盘；记录新的在前，动作名是 armed / disarmed（消费、过期在 soul-core 单测里覆盖）。
#[test]
fn continuity_preview_and_history() {
    let dir = tempfile::tempdir().unwrap();
    drop(open(dir.path(), true));
    let sid = {
        let store = SessionStore::new(core_paths(dir.path()));
        let sid = store.create(Some("昨天")).unwrap().id;
        for (kind, text) in [(FrameType::User, "昨天聊到哪里了？我们说好周末去爬山。"), (FrameType::Assistant, "聊到周末去爬山，你说想早点出发，带上相机。")] {
            let mut m = Map::new();
            m.insert("text".into(), json!(text));
            store.append(&sid, kind, m).unwrap();
        }
        sid
    };
    let (engine, _e) = open(dir.path(), true);
    let p = engine.continuity_preview(arm(ContinuityMode::RecentTail, None)).unwrap();
    assert_eq!((p.mode.as_str(), p.session_id.as_deref()), ("latest_tail", Some(sid.as_str())));
    assert!(p.text.contains("用户：昨天聊到哪里了") && p.text.contains("助手：聊到周末去爬山"), "{}", p.text);
    assert_eq!(p.chars as usize, p.text.chars().count());
    assert!(!engine.continuity_status().armed, "预览不装填");
    let cont = data_root(dir.path()).join("hub").join("continuity");
    assert!(!cont.join("arm.json").exists() && !cont.join("continuity.log.jsonl").exists(), "预览一个字节都不写");
    assert!(engine.continuity_history(10).is_empty());

    let pinned = engine.continuity_preview(arm(ContinuityMode::Session { session_id: sid.clone() }, None)).unwrap();
    assert_eq!((pinned.mode.as_str(), pinned.session_id.as_deref()), ("session", Some(sid.as_str())));
    let own = "我自己写的续接正文，要够三十个字才能装填，所以这里多写几句，应该够了。";
    let custom = engine.continuity_preview(arm(ContinuityMode::RecentTail, Some(own))).unwrap();
    assert_eq!((custom.session_id, custom.text.as_str(), custom.chars as usize), (None, own, own.chars().count()));
    assert_eq!(invalid_field(engine.continuity_preview(arm(ContinuityMode::Card, None))), ("CARD_NOT_YET".to_string(), "mode".to_string()));
    assert_eq!(invalid_field(engine.continuity_preview(arm(ContinuityMode::RecentTail, Some("太短")))).0, "CONTINUITY_INVALID");
    let missing = ContinuityMode::Session { session_id: "s_00000000000000ab".into() };
    assert_eq!(invalid_field(engine.continuity_preview(arm(missing, None))).0, "CONTINUITY_INVALID");

    // 装填 → 撤销 → 再装填（指定会话）
    let a1 = engine.continuity_arm(arm(ContinuityMode::RecentTail, None)).unwrap();
    assert_eq!(a1.chars, p.chars, "装填的就是预览的");
    engine.continuity_disarm().unwrap();
    engine.continuity_arm(arm(ContinuityMode::Session { session_id: sid.clone() }, None)).unwrap();
    let h = engine.continuity_history(10);
    let brief: Vec<(&str, Option<&str>, u32)> = h.iter().map(|r| (r.action.as_str(), r.mode.as_deref(), r.chars)).collect();
    assert_eq!(brief, [("armed", Some("session"), pinned.chars), ("disarmed", Some("latest_tail"), p.chars), ("armed", Some("latest_tail"), p.chars)]);
    assert_eq!(h[2].at, a1.armed_at.clone().unwrap());
    assert_eq!(engine.continuity_history(1), h[..1].to_vec());
    assert_eq!(engine.continuity_history(0).len(), 1, "limit 至少 1");
}

// —— 自主 ——

fn autonomy(target: Option<&str>) -> AutonomySettings {
    AutonomySettings { enabled: true, idle_threshold_minutes: 15, warmup_minutes: 5, max_runs_per_day: 8, quiet_hours: None, target_session: target.map(str::to_string) }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() as u64
}

/// 自主状态：按 decide 的顺序给出判定码，干跑不落盘；今日次数、上次尝试 / 成功、目标会话读自 autonomy.json。
#[test]
fn autonomy_status_dry_runs_decide() {
    let dir = tempfile::tempdir().unwrap();
    let sid;
    {
        let (engine, _e) = open(dir.path(), true);
        let s = engine.autonomy_status();
        assert_eq!((s.enabled, s.decision.as_str(), s.daily_budget, s.runs_today), (false, "DISABLED", 8, 0));
        assert_eq!((s.last_attempt_at.clone(), s.last_success_at.clone(), s.target_session.clone()), (None, None, None));
        engine.set_autonomy(autonomy(None)).unwrap();
        assert_eq!(engine.autonomy_status().decision, "NO_CHANNEL", "还没有能用的供应商");
        // 本机 Ollama 免 key：通道就绪（不联网）
        engine.select_model(ModelSelection { provider: "ollama".into(), model: "qwen3".into(), reasoning_effort: None }).unwrap();
        assert_eq!(engine.autonomy_status().decision, "NO_TARGET", "没有固定目标，也没有本机 lead");
        sid = engine.create_session(Some("主会话".into())).unwrap().session_id;
        engine.set_autonomy(autonomy(Some(&sid))).unwrap();
        let s = engine.autonomy_status();
        assert_eq!((s.decision.as_str(), s.target_session.as_deref()), ("NO_ACTIVITY", Some(sid.as_str())));
        engine.note_user_activity(sid.clone());
        let s = engine.autonomy_status();
        assert_eq!(s.decision, "USER_PRESENT", "{s:?}");
        assert!(!s.reason.is_empty());
    }
    // 用户 30 分钟前在这个会话里说过话（运行时上报、已落盘）；今天的预算已经用完
    let hb = data_root(dir.path()).join("hub").join("heartbeat");
    std::fs::write(hb.join("activity.json"), json!({ sid.clone(): now_ms() - 30 * 60_000 }).to_string()).unwrap();
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let state = |date: &str| {
        json!({
            "runsToday": 8, "runsTodayDate": date, "lastAutonomousAt": "2026-12-09T01:00:00.000Z",
            "lastAttempt": {"at": "2026-12-09T01:00:00.000Z", "atMs": 1, "outcome": "delivered", "stage": "turn", "reason": "", "target": null, "source": null},
            "failStreak": 0
        })
        .to_string()
    };
    std::fs::write(hb.join("autonomy.json"), state(&today)).unwrap();
    let (engine, _e) = open(dir.path(), true);
    let s = engine.autonomy_status();
    assert_eq!((s.decision.as_str(), s.runs_today), ("BUDGET_EXHAUSTED", 8), "{s:?}");
    assert_eq!((s.last_attempt_at.as_deref(), s.last_success_at.as_deref()), (Some("2026-12-09T01:00:00.000Z"), Some("2026-12-09T01:00:00.000Z")));
    // 换了一天：预算重置，可以动了
    std::fs::write(hb.join("autonomy.json"), state("2000-01-01")).unwrap();
    let before = std::fs::read(hb.join("autonomy.json")).unwrap();
    let s = engine.autonomy_status();
    assert_eq!((s.decision.as_str(), s.runs_today, s.target_session.as_deref()), ("READY", 0, Some(sid.as_str())), "{s:?}");
    assert_eq!(std::fs::read(hb.join("autonomy.json")).unwrap(), before, "干跑不落盘");
    drop(engine);
    // 整体只读（单写锁在别人手里）：S8 最先看的就是这个
    let _other = soul_core::fsx::SingleWriterLock::acquire(&data_root(dir.path()).join(".lock"), "另一个进程", "t").unwrap();
    let (engine, _e) = open(dir.path(), true);
    let s = engine.autonomy_status();
    assert_eq!((s.decision.as_str(), s.enabled), ("READ_ONLY", true), "{s:?}");
}

// —— 待办 ——

/// 读会话目录里的 todo.json：没写过是空表，归档区也找，会话不存在报 NotFound，文件坏了报 Io。
#[test]
fn todos_read_from_session_dir() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let sid = engine.create_session(Some("读书".into())).unwrap().session_id;
    assert!(engine.todos(sid.clone()).unwrap().is_empty());
    let file = data_root(dir.path()).join("sessions").join(&sid).join("todo.json");
    std::fs::write(
        &file,
        json!({"updatedAt": "2026-12-09T10:00:00+08:00", "todos": [
            {"content": "读完第一章", "status": "completed"},
            {"content": "写读书笔记", "status": "in_progress", "activeForm": "正在写读书笔记"}
        ]})
        .to_string(),
    )
    .unwrap();
    let want = vec![
        TodoItem { content: "读完第一章".into(), status: "completed".into(), active_form: None },
        TodoItem { content: "写读书笔记".into(), status: "in_progress".into(), active_form: Some("正在写读书笔记".into()) },
    ];
    assert_eq!(engine.todos(sid.clone()).unwrap(), want);
    engine.archive_session(sid.clone()).unwrap();
    assert_eq!(engine.todos(sid.clone()).unwrap(), want, "归档区也找");
    assert!(is_not_found(engine.todos("s_00000000000000ab".into())));
    assert!(is_not_found(engine.todos("../config".into())));
    std::fs::write(data_root(dir.path()).join("sessions-archive").join(&sid).join("todo.json"), "{坏了").unwrap();
    assert!(matches!(engine.todos(sid), Err(SoulError::Io { .. })));
}

// —— 六层 ——

/// 六层的健康取自这个引擎最近一次体检；没体检过（含重开引擎之后）一律 Pending。
#[tokio::test]
async fn layers_follow_last_doctor_report() {
    let dir = tempfile::tempdir().unwrap();
    {
        let (engine, _e) = open(dir.path(), true);
        let ls = engine.layers_status();
        assert_eq!(ls.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["echo", "vital", "capability", "archive", "ops", "event"]);
        assert!(ls.iter().all(|l| l.health == CheckStatus::Pending && l.summary.contains("还没体检过")), "{ls:?}");
        let echo = &ls[0];
        assert!(echo.name.contains("ECHO") && echo.checks.contains(&"mo".to_string()) && echo.authority.contains(&"hub/MEMORY.md".to_string()));
        assert!(ls[2].authority.is_empty(), "能力层不进权威源");

        let r = engine.run_doctor(DoctorMode::Fast).await;
        let ls = engine.layers_status();
        for l in &ls {
            let statuses: Vec<CheckStatus> = l.checks.iter().map(|id| r.checks.iter().find(|c| &c.id == id).unwrap().status).collect();
            let want = [CheckStatus::Error, CheckStatus::Warn, CheckStatus::Ok, CheckStatus::Info]
                .into_iter()
                .find(|s| statuses.contains(s))
                .unwrap_or(CheckStatus::Pending);
            assert_eq!(l.health, want, "{}：{statuses:?}", l.id);
            assert!(l.summary.contains(&r.at), "{}", l.summary);
        }
        assert_ne!(ls[0].health, CheckStatus::Pending, "账本那一项真的跑过");
        assert_eq!(ls[3].health, CheckStatus::Pending, "档案门面还没实现");
    }
    let (engine, _e) = open(dir.path(), true);
    assert!(engine.layers_status().iter().all(|l| l.health == CheckStatus::Pending), "新引擎还没体检过");
}

// —— SELF 预算 ——

#[test]
fn self_budget_parts_sum_and_over() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let b = engine.self_budget();
    assert_eq!(b.limit_bytes, 12_288);
    assert_eq!(b.parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["SELF.src.md", "USER.md", "MEMORY.md", "分隔"]);
    assert_eq!(b.parts.iter().map(|p| p.bytes).sum::<u64>(), b.total_bytes);
    assert!(!b.over && b.total_bytes > 0, "{b:?}");
    std::fs::write(data_root(dir.path()).join("hub").join("MEMORY.md"), "记".repeat(5000)).unwrap();
    let b = engine.self_budget();
    assert!(b.over && b.total_bytes > b.limit_bytes, "{b:?}");
    assert!(b.parts[2].bytes > 15_000);
    assert_eq!(b.parts.iter().map(|p| p.bytes).sum::<u64>(), b.total_bytes);
}

// —— 存储占用 ——

#[tokio::test]
async fn storage_usage_by_top_level_dir() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    engine.create_session(Some("占个位".into())).unwrap();
    let u = engine.storage_usage().await;
    let names: Vec<&str> = u.parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["sessions", "sessions-archive", "ledger", "hub/index", "hub", "soul", "events", "config", "workspace", "cache", "other"]);
    assert_eq!(u.parts.iter().map(|p| p.bytes).sum::<u64>(), u.total_bytes);
    assert!(u.parts.iter().all(|p| p.complete), "{u:?}");
    let part = |n: &str| u.parts.iter().find(|p| p.name == n).unwrap();
    assert!(part("ledger").files >= 1 && part("ledger").bytes > 0, "{u:?}");
    assert!(part("sessions").files >= 1 && part("soul").files >= 1, "{u:?}");
    assert!(part("other").files >= 1, "install.json 在数据根下：{u:?}");
}

// —— 会话诊断 ——

/// sessionDiagnose：包 soul-core 的判据库。绕圈能认出来、带范围门牌、能用 echoOpen 打开；按类型过滤；
/// 片段 id 找会话；归档区也能诊断；没有这个会话报 NotFound；只读，一个字节都不写。
#[test]
fn session_diagnose_finds_spin_and_opens_ptr() {
    let dir = tempfile::tempdir().unwrap();
    drop(open(dir.path(), true));
    let (looping, calm) = {
        let store = SessionStore::new(core_paths(dir.path()));
        let looping = store.create(Some("绕圈的会话")).unwrap().id;
        for i in 0..3 {
            let id = format!("c{i}");
            let call: Map<_, _> = json!({"callId": id, "name": "read_file", "args": {"path": "a.txt"}}).as_object().cloned().unwrap();
            store.append(&looping, FrameType::ToolCall, call).unwrap();
            let res: Map<_, _> = json!({"callId": id, "name": "read_file", "content": "[失败] 没有这个文件"}).as_object().cloned().unwrap();
            store.append(&looping, FrameType::ToolResult, res).unwrap();
        }
        let calm = store.create(Some("平静的会话")).unwrap().id;
        let mut m = Map::new();
        m.insert("text".into(), json!("今天一切正常"));
        store.append(&calm, FrameType::User, m).unwrap();
        (looping, calm)
    };
    let (engine, _e) = open(dir.path(), true);
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let before = snapshot(&data_root(dir.path()));

    let f = rt.block_on(engine.session_diagnose(Some(looping.clone()), None, 10)).unwrap();
    let spin: Vec<&DiagFinding> = f.iter().filter(|x| x.kind == DiagKind::Spin).collect();
    assert_eq!(spin.len(), 1, "{f:#?}");
    let s = spin[0];
    assert_eq!((s.session_id.as_str(), s.count, s.alive), (looping.as_str(), 3, None));
    assert_eq!(s.ptr, format!("v4log:{looping}#seq={}-{}", s.from_seq, s.to_seq));
    assert!(s.sample.as_deref().is_some_and(|x| x.starts_with("read_file")) && !s.summary.is_empty(), "{s:?}");
    let opened = engine.echo_open(s.ptr.clone(), 0).unwrap();
    assert!(opened.segments.len() >= 5 && opened.segments.iter().any(|g| g.text.contains("没有这个文件")), "{opened:#?}");

    // 按类型过滤；平静的会话没有候选；片段 id 也找得到
    assert!(rt.block_on(engine.session_diagnose(Some(looping.clone()), Some(DiagKind::Dup), 10)).unwrap().is_empty());
    assert!(rt.block_on(engine.session_diagnose(Some(calm.clone()), None, 10)).unwrap().is_empty());
    let frag = &looping[looping.len() - 8..];
    assert_eq!(rt.block_on(engine.session_diagnose(Some(frag.into()), Some(DiagKind::Spin), 10)).unwrap().len(), 1);
    // 没有这个会话
    assert!(is_not_found(rt.block_on(engine.session_diagnose(Some("s_ffffffffffffffff".into()), None, 10))));
    // 只读
    assert_eq!(snapshot(&data_root(dir.path())), before, "诊断不写任何东西");

    // 归档区的会话照样能诊断
    engine.archive_session(looping.clone()).unwrap();
    assert_eq!(rt.block_on(engine.session_diagnose(Some(looping.clone()), Some(DiagKind::Spin), 10)).unwrap().len(), 1);
}
