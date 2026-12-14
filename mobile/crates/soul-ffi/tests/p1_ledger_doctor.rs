//! P1 的 FFI 合同测试（主机上跑）：首装与种子、账本读写与闸门、快检，以及两种只读。

mod common;

use common::*;
use soul_ffi::*;

const USER: &str = "11111111-1111-4111-8111-111111111111";
const OTHER: &str = "22222222-2222-4222-8222-222222222222";

fn draft(entry_type: &str, text: &str, actor: &str) -> LedgerDraft {
    LedgerDraft {
        entry_type: entry_type.into(),
        text: text.into(),
        ledger_ref: None,
        feel: None,
        actor_uuid: actor.into(),
        audience: None,
        scene: None,
    }
}

fn gate_code<T: std::fmt::Debug>(r: Result<T, SoulError>) -> String {
    match r {
        Err(SoulError::Gate { code, .. }) => code,
        other => panic!("应被闸门拦下，实际 {other:?}"),
    }
}

fn read_only_code<T: std::fmt::Debug>(r: Result<T, SoulError>) -> String {
    match r {
        Err(SoulError::ReadOnly { code, .. }) => code,
        other => panic!("应返回 ReadOnly，实际 {other:?}"),
    }
}

#[test]
fn fresh_open_bootstraps_and_seeds_once() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), true);
    let b = engine.bootstrap_report();
    assert!(b.created.iter().any(|c| c == "soul/00-书房地图.md"), "{:?}", b.created);
    assert!(b.created.iter().any(|c| c == "dir:soul/10-宪章"), "{:?}", b.created);
    // 账本目录在打开账本时就建好了，首装时记为跳过
    assert!(b.skipped.iter().any(|c| c == "dir:ledger/02-墨"), "{:?}", b.skipped);
    assert_eq!(b.seeded_rows, [1, 2], "首装种子：container + fact");
    assert!(b.seed_error.is_none());
    let s = engine.status();
    assert_eq!((s.ledger_rows, s.read_only.clone(), s.current_lead.clone(), s.onboarding_done), (2, None, None, false));

    drop(engine);
    let (engine, _events) = open(dir.path(), true);
    let b = engine.bootstrap_report();
    assert!(b.created.is_empty(), "第二次打开不应再建任何东西：{:?}", b.created);
    assert!(b.seeded_rows.is_empty(), "种子只写一次");
    assert_eq!(engine.status().ledger_rows, 2);
}

#[test]
fn ledger_append_is_human_signed_and_gated() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), true);

    let e = engine.ledger_append(draft("fact", "第一条", USER)).unwrap();
    assert_eq!((e.row_id, e.by_user, e.imported), (3, true, false));
    assert_eq!((e.audience.as_str(), e.scene.as_str()), ("self", "direct"), "没给受众就回落到最严的 self");
    assert_eq!(e.actor_session.as_deref(), Some(USER));

    // 写前脱敏
    let s = engine.ledger_append(draft("fact", "密钥sk-abcdefgh12345678在这里", USER)).unwrap();
    assert_eq!(s.text, "密钥sk-***在这里");

    // 闸门：错误码与仓库一致
    assert_eq!(gate_code(engine.ledger_append(draft("nope", "x", USER))), "BAD_TYPE");
    assert_eq!(gate_code(engine.ledger_append(draft("fact", "   ", USER))), "EMPTY");
    assert_eq!(gate_code(engine.ledger_append(draft("fact", "x", ""))), "LEDGER_IDENTITY_REQUIRED");
    assert_eq!(gate_code(engine.ledger_append(draft("promise", "答应你", USER))), "MO_NO_LEAD");
    let mut lead = draft("lead", "我来主导", USER);
    lead.ledger_ref = Some("墨:1".into());
    assert_eq!(gate_code(engine.ledger_append(lead.clone())), "MO_LEAD_GENERATION_REQUIRED");
    lead.text = "我是第 1 代主导".into();
    engine.ledger_append(lead).unwrap();
    assert_eq!(engine.status().current_lead.map(|l| l.actor_session), Some(Some(USER.to_string())));

    // 从界面进来就是人签：当前主导写 promise 能过，别的身份不行
    let p = engine.ledger_append(draft("promise", "答应你周末一起整理书房", USER)).unwrap();
    assert!(!p.by_user, "promise 落盘时 by_user 取「代写」标记，界面写的不是代写");
    assert_eq!(gate_code(engine.ledger_append(draft("promise", "我也答应", OTHER))), "MO_NOT_CURRENT_LEAD");

    let mut bad_ref = draft("fact", "x", USER);
    bad_ref.ledger_ref = Some("idx:cmp_1".into());
    assert_eq!(gate_code(engine.ledger_append(bad_ref)), "INVALID_REF");
}

#[test]
fn ledger_page_walks_every_row() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), true);
    assert_eq!(engine.debug_stress_ledger(50).unwrap(), 50);
    let mut seen = Vec::new();
    let mut after = 0;
    loop {
        let page = engine.ledger_page(LedgerQuery { after_row: after, limit: 20, entry_type: None, keyword: None }).unwrap();
        assert_eq!(page.total, 52);
        seen.extend(page.entries.iter().map(|e| e.row_id));
        if !page.has_more {
            break;
        }
        after = page.entries.last().unwrap().row_id;
    }
    assert_eq!(seen, (1..=52).collect::<Vec<u64>>());
    assert_eq!(engine.ledger_page(LedgerQuery { after_row: 0, limit: 0, entry_type: None, keyword: None }).unwrap().entries.len(), 1, "limit 至少 1");
    assert_eq!(engine.ledger_page(LedgerQuery { after_row: 0, limit: 100_000, entry_type: None, keyword: None }).unwrap().entries.len(), 52);
    let tail = engine.ledger_page(LedgerQuery { after_row: 52, limit: 20, entry_type: None, keyword: None }).unwrap();
    assert!(tail.entries.is_empty() && !tail.has_more);
}

#[tokio::test]
async fn run_doctor_fast_is_clean_and_pushed() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, events) = open(dir.path(), true);
    let r = engine.run_doctor(DoctorMode::Fast).await;
    assert_ne!(r.overall, CheckStatus::Error, "{:#?}", r.checks);
    let item = |id: &str| r.checks.iter().find(|c| c.id == id).unwrap().clone();
    assert_eq!(item("mo").status, CheckStatus::Ok);
    assert_eq!(item("paths").status, CheckStatus::Ok);
    assert_eq!(item("authority").status, CheckStatus::Ok, "{:?}", item("authority").evidence);
    assert!(r.counts.pending > 0, "没实现的检查项必须是 pending");
    let pushed = events.wait_reports(1);
    assert_eq!(pushed[0], r, "推给界面的和返回的是同一份");
}

#[tokio::test]
async fn lock_held_elsewhere_opens_whole_read_only_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    drop(open(dir.path(), true));
    let root = data_root(dir.path());
    let _other = soul_core::fsx::SingleWriterLock::acquire(&root.join(".lock"), "另一个进程", "t").unwrap();
    let before = snapshot(&root);

    let (engine, events) = open(dir.path(), true);
    let state = engine.read_only_state().expect("应为只读");
    assert_eq!((state.level, state.code.as_str()), (ReadOnlyLevel::Whole, "SOUL_READONLY"));
    assert_eq!(events.wait_read_only(1)[0].as_ref().map(|s| s.level), Some(ReadOnlyLevel::Whole));
    assert!(engine.bootstrap_report().seed_error.is_some());

    assert_eq!(read_only_code(engine.ledger_append(draft("fact", "x", USER))), "SOUL_READONLY");
    assert_eq!(read_only_code(engine.debug_stress_ledger(3)), "SOUL_READONLY");
    assert_eq!(engine.ledger_page(LedgerQuery { after_row: 0, limit: 10, entry_type: None, keyword: None }).unwrap().total, 2, "只读也能读");
    let r = engine.run_doctor(DoctorMode::Deep).await;
    for id in ["paths", "atomic"] {
        let c = r.checks.iter().find(|c| c.id == id).unwrap();
        assert_eq!(c.status, CheckStatus::Pending, "{id}：只读时不做写探针，报 pending");
    }

    assert_eq!(snapshot(&root), before, "整体只读：一个字节都不能写");
}

#[test]
fn tampered_ledger_opens_ledger_only_read_only() {
    let dir = tempfile::tempdir().unwrap();
    {
        let (engine, _events) = open(dir.path(), true);
        engine.ledger_append(draft("fact", "第一条", USER)).unwrap();
    }
    let seg = data_root(dir.path()).join("ledger/02-墨/seg-000001.jsonl");
    let text = std::fs::read_to_string(&seg).unwrap().replacen("第一条", "第二条", 1);
    std::fs::write(&seg, text).unwrap();

    let (engine, events) = open(dir.path(), true);
    let state = engine.read_only_state().expect("账本被改过，应转为只读");
    assert_eq!(state.level, ReadOnlyLevel::LedgerOnly);
    assert_eq!(events.wait_read_only(1)[0].as_ref().map(|s| s.level), Some(ReadOnlyLevel::LedgerOnly));
    assert_eq!(read_only_code(engine.ledger_append(draft("fact", "x", USER))), "READONLY");
    assert!(engine.status().read_only.is_some());
    // 只读时照样能读，但只给校验通过的前缀：被改过的第 3 行不会被当真
    let page = engine.ledger_page(LedgerQuery { after_row: 0, limit: 10, entry_type: None, keyword: None }).unwrap();
    assert_eq!(page.entries.iter().map(|e| e.row_id).collect::<Vec<_>>(), [1, 2]);
    assert!(page.entries.iter().all(|e| !e.text.contains("第二条")));
}

/// 首装没做完（这里用一个挡路的文件模拟）：引擎照样打开，账本只读并推给界面；挡路的东西去掉后再开，接着补齐。
#[test]
fn failed_bootstrap_opens_ledger_read_only_and_recovers() {
    let dir = tempfile::tempdir().unwrap();
    let blocker = data_root(dir.path()).join("soul").join("20-档案");
    std::fs::create_dir_all(blocker.parent().unwrap()).unwrap();
    std::fs::write(&blocker, b"not a dir").unwrap();
    {
        let (engine, events) = open(dir.path(), true);
        let state = engine.read_only_state().expect("首装没做完，账本应只读");
        assert_eq!(state.level, ReadOnlyLevel::LedgerOnly);
        assert_eq!(events.wait_read_only(1)[0].as_ref().map(|s| s.level), Some(ReadOnlyLevel::LedgerOnly));
        assert!(engine.bootstrap_report().seed_error.is_some_and(|e| e.starts_with("首装没做完")));
        assert_eq!(read_only_code(engine.ledger_append(draft("fact", "x", USER))), "READONLY");
        assert_eq!(engine.ledger_page(LedgerQuery { after_row: 0, limit: 10, entry_type: None, keyword: None }).unwrap().total, 0, "只读也能读");
    }
    std::fs::remove_file(&blocker).unwrap();
    let (engine, _events) = open(dir.path(), true);
    assert!(engine.read_only_state().is_none());
    assert_eq!(engine.bootstrap_report().seeded_rows, [1, 2], "补齐时种子照常写入");
    assert!(data_root(dir.path()).join("soul/20-档案").is_dir());
}

#[test]
fn stress_needs_debug_tools() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), false);
    match engine.debug_stress_ledger(1) {
        Err(SoulError::Invalid { code, .. }) => assert_eq!(code, "DEBUG_TOOLS_DISABLED"),
        other => panic!("{other:?}"),
    }
}
