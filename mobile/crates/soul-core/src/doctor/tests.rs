//! SANDBOX 判据「判据本身要先被验证」（DESIGN.md §7.2）：每个已实现的检查项都有一对样本，
//! 好样本必须判 ok，坏样本必须判 warn 或 error 并带上证据或说明。

use super::*;
use crate::ledger::SeedInfo;
use crate::ops;

struct Fixture {
    _dir: tempfile::TempDir,
    paths: Paths,
    ledger: Ledger,
    secrets: SecretsHealth,
    llm: LlmSummary,
}

impl Fixture {
    fn ctx(&self) -> Context<'_> {
        let mut ctx = Context::new(&self.paths, Some(&self.ledger));
        ctx.secrets = Some(self.secrets.clone());
        ctx.llm = Some(self.llm.clone());
        ctx
    }
}

fn good() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::new(dir.path().join("data"), dir.path().join("cache")).unwrap();
    let mut ledger = Ledger::open(&paths.ledger_dir(), &paths.import_batches()).unwrap();
    let seed = SeedInfo { device_model: "fixture".into(), platform: "android/x86_64".into(), android_api: 35, app_version: "0.1.0".into() };
    ops::ensure(&paths, &mut ledger, &seed, "0.1.0", "t").unwrap();
    let secrets = SecretsHealth { slots: 1, unreadable: vec![] };
    let llm = LlmSummary { provider: "deepseek-official".into(), model: "deepseek-flash".into(), ready: true, keyless: false, reason: None };
    Fixture { _dir: dir, paths, ledger, secrets, llm }
}

fn status_of(f: &Fixture, id: &str, mode: Mode, thresholds: Option<(u64, u64)>) -> CheckItem {
    let mut ctx = f.ctx();
    if let Some(t) = thresholds {
        ctx.storage_thresholds = t;
    }
    run(&ctx, mode).checks.into_iter().find(|c| c.id == id).unwrap()
}

fn assert_bad(item: &CheckItem) {
    assert!(matches!(item.status, Status::Warn | Status::Error), "{} 的坏样本没有被判出来：{:?}", item.id, item.status);
    assert!(!item.detail.is_empty(), "{} 的坏样本没有说明", item.id);
}

/// 每个已实现检查项的坏样本：把好样本破坏成这个检查项应该发现的样子。
fn break_for(id: &str, f: &mut Fixture) {
    let root = f.paths.root().to_path_buf();
    match id {
        "paths" => fs::remove_dir_all(root.join("soul/20-档案")).unwrap(),
        "atomic" => fs::create_dir_all(root.join(".atomic-probe").join("blocker")).unwrap(),
        "install" => fs::write(root.join("install.json"), b"{ not json").unwrap(),
        "assets" => fs::remove_file(root.join("soul/GLOSSARY.md")).unwrap(),
        "mo" => f.ledger.set_read_only("测试：账本被篡改"),
        "authority" => fs::write(root.join("hub/stray.txt"), b"x").unwrap(),
        "storage" => {} // 用阈值制造：见下面的测试
        "secrets" => f.secrets.unreadable = vec!["deepseek-official".into()],
        "net" => {
            f.llm.ready = false;
            f.llm.reason = Some("还没有填 API Key".into());
        }
        "sessions" => {
            let d = root.join("sessions/s_0123456789abcdef");
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("frames.jsonl"), b"{ broken header\n").unwrap();
        }
        "sandbox" => fs::write(root.join("workspace"), b"not a dir").map(|_| ()).unwrap_or_else(|_| {
            fs::remove_dir_all(root.join("workspace")).unwrap();
            fs::write(root.join("workspace"), b"not a dir").unwrap();
        }),
        "loop" => {
            let s = crate::session::SessionStore::new(f.paths.clone());
            let sid = s.create(None).unwrap().id;
            let mut m = serde_json::Map::new();
            m.insert("kind".into(), serde_json::json!("loop-repeat-break"));
            s.append(&sid, crate::session::FrameType::Event, m).unwrap();
        }
        "clock" => {
            let st = serde_json::json!({"schema": 1, "lastBeatWallMs": crate::session::frame::now_ms() + 3_600_000, "runsToday": 1});
            fs::create_dir_all(root.join("hub/heartbeat")).unwrap();
            fs::write(root.join("hub/heartbeat/state.json"), st.to_string()).unwrap();
        }
        "index" => {
            let s = crate::session::SessionStore::new(f.paths.clone());
            crate::echo::ngram::update(&f.paths, &s).unwrap();
            let shard = root.join("hub/index/ngram/ledger/seg-000001.idx");
            fs::write(shard, b"tampered\n").unwrap();
        }
        "self" => fs::write(root.join("hub/SELF.src.md"), "很长".repeat(5000)).unwrap(),
        "heartbeat" => {
            let st = serde_json::json!({"schema": 1, "runsToday": 1, "lastResult": {"ok": false, "atMs": 1, "failed": ["S4"]}});
            fs::create_dir_all(root.join("hub/heartbeat")).unwrap();
            fs::write(root.join("hub/heartbeat/state.json"), st.to_string()).unwrap();
        }
        "events" => {
            fs::create_dir_all(root.join("events")).unwrap();
            fs::write(root.join("events/errors.jsonl"), "{\"source\":\"lead-relay\",\"queueLine\":3,\"why\":\"解析不了\"}\n").unwrap();
        }
        "vital" => fs::remove_file(root.join("soul/30-状态/VITAL.md")).unwrap(),
        other => panic!("检查项 {other} 没有坏样本"),
    }
}

const WITH_FIXTURES: &[&str] = &[
    "paths", "atomic", "install", "assets", "mo", "authority", "storage", "secrets", "net", "sessions", "sandbox", "loop", "clock", "index", "self", "heartbeat",
    "events", "vital",
];

/// SANDBOX 判据⑤「负结论也要写下来」：每个 error / warn 都带 evidence，并且有诊断（说了什么、意味着什么、在哪、怎么修）。
#[test]
fn failures_carry_evidence() {
    for id in WITH_FIXTURES.iter().filter(|id| **id != "storage") {
        let mut f = good();
        break_for(id, &mut f);
        let item = status_of(&f, id, Mode::Fast, None);
        assert_bad(&item);
        assert!(!item.evidence.is_empty(), "{id} 的 {:?} 没带证据：{}", item.status, item.detail);
        let d = diagnose(&item).unwrap_or_else(|| panic!("{id} 没有诊断"));
        assert!(!d.says.is_empty() && !d.means.is_empty() && !d.fix.is_empty() && !d.look_at.is_empty(), "{id} 的诊断不全");
        assert_eq!(d.locations, item.evidence);
    }
    // 注册表里每一项都有诊断文本
    for c in REGISTRY {
        assert!(p4::diagnosis_text(c.id).is_some(), "{} 没有诊断文本", c.id);
    }
}

#[test]
fn every_check_has_good_and_bad_fixture() {
    let mut implemented: Vec<&str> = REGISTRY.iter().filter(|c| c.run.is_some()).map(|c| c.id).collect();
    let mut covered = WITH_FIXTURES.to_vec();
    implemented.sort_unstable();
    covered.sort_unstable();
    assert_eq!(implemented, covered, "已实现的检查项与有样本的检查项必须一一对应");
}

#[test]
fn good_fixture_is_ok() {
    let f = good();
    let report = run(&f.ctx(), Mode::Deep);
    for c in report.checks.iter().filter(|c| WITH_FIXTURES.contains(&c.id.as_str())) {
        assert!(matches!(c.status, Status::Ok | Status::Info), "好样本上 {} 判成了 {:?}：{} {:?}", c.id, c.status, c.detail, c.evidence);
    }
    assert_eq!(report.overall, Status::Ok);
}

#[test]
fn bad_fixtures_are_caught_with_evidence() {
    for id in WITH_FIXTURES.iter().filter(|id| **id != "storage") {
        let mut f = good();
        break_for(id, &mut f);
        let item = status_of(&f, id, Mode::Fast, None);
        assert_bad(&item);
        if matches!(*id, "paths" | "assets" | "authority" | "atomic" | "install" | "mo" | "secrets" | "net") {
            assert!(!item.evidence.is_empty(), "{id} 的坏样本要带证据（负结论也要写下来）");
        }
    }
}

/// `net` 不计入总判定；`secrets` 计入。证据里只有槽位名，不会有密钥内容。
#[test]
fn net_not_in_overall_secrets_is() {
    let mut f = good();
    break_for("net", &mut f);
    let r = run(&f.ctx(), Mode::Fast);
    assert_eq!(r.checks.iter().find(|c| c.id == "net").unwrap().status, Status::Warn);
    assert_eq!(r.overall, Status::Ok, "net 不计入总判定");
    break_for("secrets", &mut f);
    let r = run(&f.ctx(), Mode::Fast);
    assert_eq!(r.overall, Status::Error);
    assert_eq!(r.checks.iter().find(|c| c.id == "secrets").unwrap().evidence, ["槽位 deepseek-official"]);
    // 没带状态（soul-core 单独跑体检时）：如实报 info，不冒充 ok
    let bare = run(&Context::new(&f.paths, Some(&f.ledger)), Mode::Fast);
    for id in ["secrets", "net"] {
        assert_eq!(bare.checks.iter().find(|c| c.id == id).unwrap().status, Status::Info, "{id}");
    }
}

#[test]
fn storage_thresholds_are_enforced() {
    let f = good();
    let item = status_of(&f, "storage", Mode::Fast, Some((u64::MAX, u64::MAX)));
    if cfg!(unix) {
        assert_eq!(item.status, Status::Error, "阈值设到最大时必须判 error");
    } else {
        assert_eq!(item.status, Status::Info, "主机平台不检查时如实报 info");
    }
}

#[test]
fn deep_check_rereads_ledger_from_disk() {
    let f = good();
    // 磁盘上把活动段改掉一个字节：快检看内存（ok），深检从磁盘重读（error）
    let seg = f.paths.ledger_dir().join("seg-000001.jsonl");
    let text = fs::read_to_string(&seg).unwrap().replacen("首装容器登记", "首装容器登记X", 1);
    fs::write(&seg, text).unwrap();
    assert_eq!(status_of(&f, "mo", Mode::Fast, None).status, Status::Ok);
    let deep = status_of(&f, "mo", Mode::Deep, None);
    assert_eq!(deep.status, Status::Error);
    assert!(!deep.evidence.is_empty());
}

#[test]
fn unimplemented_checks_are_pending_not_ok() {
    let f = good();
    let report = run(&Context::new(&f.paths, Some(&f.ledger)), Mode::Fast);
    let todo = REGISTRY.iter().filter(|c| c.run.is_none()).count() as u32;
    assert_eq!(report.counts.pending, todo, "跳过不等于通过：未实现的都是 pending");
    for c in report.checks.iter().filter(|c| c.status == Status::Pending) {
        assert!(!c.detail.is_empty());
    }
}

/// 整体只读时一个字节都不写：写探针跳过并报 pending，数据根前后逐字节一致。
#[test]
fn read_only_context_writes_nothing() {
    let f = good();
    let snapshot = |root: &Path| -> Vec<(String, Vec<u8>)> {
        authority::list_files(root).unwrap().into_iter().map(|rel| (rel.clone(), fs::read(root.join(&rel)).unwrap())).collect()
    };
    let before = snapshot(f.paths.root());
    let report = run(&Context::new(&f.paths, Some(&f.ledger)).read_only(), Mode::Deep);
    assert_eq!(snapshot(f.paths.root()), before);
    for id in ["paths", "atomic"] {
        let c = report.checks.iter().find(|c| c.id == id).unwrap();
        assert_eq!(c.status, Status::Pending, "{id}：{}", c.detail);
    }
    assert_eq!(report.overall, Status::Ok);
}

#[test]
fn report_json_shape() {
    let f = good();
    let v = serde_json::to_value(run(&Context::new(&f.paths, Some(&f.ledger)), Mode::Fast)).unwrap();
    for k in ["at", "mode", "overall", "counts", "ms", "checks"] {
        assert!(v.get(k).is_some(), "缺字段 {k}");
    }
    for k in ["ok", "warn", "error", "pending", "info"] {
        assert!(v["counts"].get(k).is_some(), "counts 缺 {k}");
    }
    let c = &v["checks"][0];
    for k in ["id", "label", "status", "detail", "evidence", "deep"] {
        assert!(c.get(k).is_some(), "check 缺字段 {k}");
    }
    assert_eq!(v["mode"], "fast");
}
