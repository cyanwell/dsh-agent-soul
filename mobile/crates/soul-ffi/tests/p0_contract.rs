//! P0 的 FFI 合同测试（主机上跑，DESIGN.md §8 P0「必须通过的测试」）。
//! 外部 trait 用 Rust 实现来模拟 Kotlin 一侧。

use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use soul_ffi::engine::DEMO_TEXT;
use soul_ffi::*;

// —— 模拟 Kotlin 侧的实现 ——

struct XorCipher;

impl SecretCipher for XorCipher {
    fn encrypt(&self, _alias: String, plaintext: Vec<u8>) -> Result<Vec<u8>, CipherError> {
        let mut out = vec![1u8];
        out.extend(plaintext.into_iter().map(|b| b ^ 0x5a));
        Ok(out)
    }
    fn decrypt(&self, _alias: String, ciphertext: Vec<u8>) -> Result<Vec<u8>, CipherError> {
        Ok(ciphertext.into_iter().skip(1).map(|b| b ^ 0x5a).collect())
    }
}

#[derive(Default)]
struct Events {
    log: Mutex<Vec<String>>,
}

impl Events {
    fn push(&self, s: String) {
        self.log.lock().unwrap().push(s);
    }
}

impl EngineEvents for Events {
    fn on_turn_started(&self, brief: TurnBrief) -> Result<(), UiCallbackError> {
        self.push(format!("started:{}", brief.turn_id));
        Ok(())
    }
    fn on_turn_finished(&self, turn_id: String, outcome: TurnOutcome) -> Result<(), UiCallbackError> {
        self.push(format!("finished:{turn_id}:{outcome:?}"));
        Ok(())
    }
    fn on_doctor_report(&self, _report: DoctorReport) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_heartbeat(&self, _outcome: HeartbeatOutcome) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_inbox_changed(&self, _unread: u32) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_read_only(&self, state: Option<ReadOnlyState>) -> Result<(), UiCallbackError> {
        self.push(format!("read_only:{:?}", state.map(|s| s.level)));
        Ok(())
    }
    fn on_attention(&self, _item: AttentionItem) -> Result<(), UiCallbackError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Ev {
    State(TurnState),
    Text(u64, String),
    Finished(TurnOutcome),
}

struct Recorder {
    evs: Mutex<Vec<Ev>>,
    cv: Condvar,
    fail_every_callback: bool,
}

impl Recorder {
    fn new(fail_every_callback: bool) -> Arc<Self> {
        Arc::new(Self { evs: Mutex::new(Vec::new()), cv: Condvar::new(), fail_every_callback })
    }

    fn push(&self, ev: Ev) -> Result<(), UiCallbackError> {
        self.evs.lock().unwrap().push(ev);
        self.cv.notify_all();
        if self.fail_every_callback {
            Err(UiCallbackError::Unexpected { detail: "测试：模拟 Kotlin 回调抛异常".into() })
        } else {
            Ok(())
        }
    }

    /// 等到出现 Finished，再多等一会儿，确认之后没有任何事件。
    fn wait_finished(&self) -> Vec<Ev> {
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut evs = self.evs.lock().unwrap();
        while !evs.iter().any(|e| matches!(e, Ev::Finished(_))) {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "回合 15 秒内没有结束");
            evs = self.cv.wait_timeout(evs, left).unwrap().0;
        }
        drop(evs);
        std::thread::sleep(Duration::from_millis(300));
        self.evs.lock().unwrap().clone()
    }
}

impl TurnObserver for Recorder {
    fn on_state(&self, _turn_id: String, state: TurnState) -> Result<(), UiCallbackError> {
        self.push(Ev::State(state))
    }
    fn on_text(&self, _turn_id: String, chunk: TextChunk) -> Result<(), UiCallbackError> {
        self.push(Ev::Text(chunk.seq, chunk.text))
    }
    fn on_reasoning(&self, _turn_id: String, _chunk: TextChunk) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_tool(&self, _turn_id: String, _event: ToolEvent) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_ask_user(&self, _turn_id: String, _request: AskUserRequest) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_approval(&self, _turn_id: String, _request: ApprovalRequest) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_usage(&self, _turn_id: String, _usage: UsageView) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_memory_recall(&self, _turn_id: String, _recall: MemoryRecall) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_finished(&self, _turn_id: String, summary: TurnSummary) -> Result<(), UiCallbackError> {
        self.push(Ev::Finished(summary.outcome))
    }
}

// —— 工具函数 ——

fn config(dir: &Path, debug_tools: bool) -> EngineConfig {
    EngineConfig {
        data_root: dir.join("agentsoul").to_string_lossy().into_owned(),
        cache_dir: dir.join("cache").to_string_lossy().into_owned(),
        app_version: "0.1.0-test".into(),
        device_model: "host-test".into(),
        android_api: 0,
        locale: "zh-CN".into(),
        debug_tools,
    }
}

fn open(dir: &Path, debug_tools: bool) -> (Arc<SoulEngine>, Arc<Events>) {
    let events = Arc::new(Events::default());
    let engine = SoulEngine::open(config(dir, debug_tools), Arc::new(XorCipher), events.clone()).unwrap();
    (engine, events)
}

fn texts(evs: &[Ev]) -> String {
    evs.iter()
        .filter_map(|e| match e {
            Ev::Text(_, t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}

// —— 测试 ——

#[test]
fn open_creates_root_and_install_marker() {
    let dir = tempfile::tempdir().unwrap();
    let (_engine, _events) = open(dir.path(), true);
    let marker = dir.path().join("agentsoul/install.json");
    let text = std::fs::read_to_string(&marker).expect("install.json 应已写入");
    let v: serde_like::Value = serde_like::parse(&text);
    assert!(v.has("firstInstalledAt") && v.has("appVersion"), "install.json 字段不全：{text}");
    assert!(dir.path().join("agentsoul/.lock").exists());
}

#[test]
fn second_open_on_same_root_is_busy() {
    let dir = tempfile::tempdir().unwrap();
    let (_engine, _events) = open(dir.path(), true);
    let again = SoulEngine::open(config(dir.path(), true), Arc::new(XorCipher), Arc::new(Events::default()));
    match again {
        Err(SoulError::Busy { code, .. }) => assert_eq!(code, "ENGINE_OPEN"),
        Err(other) => panic!("应返回 Busy，实际 {other}"),
        Ok(_) => panic!("应返回 Busy，实际打开成功"),
    }
}

#[test]
fn reopen_after_drop_works() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), true);
    drop(engine);
    let (_engine, _events) = open(dir.path(), true);
}

#[test]
fn demo_turn_order_finished_exactly_once() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, events) = open(dir.path(), true);
    let rec = Recorder::new(false);
    let handle = engine.debug_demo_turn(rec.clone()).unwrap();
    let evs = rec.wait_finished();

    assert_eq!(evs.first(), Some(&Ev::State(TurnState::Queued)), "第一个事件应是 Queued");
    assert_eq!(evs.last(), Some(&Ev::Finished(TurnOutcome::Completed)), "最后一个事件应是 Finished");
    assert_eq!(evs.iter().filter(|e| matches!(e, Ev::Finished(_))).count(), 1, "Finished 恰好一次");
    assert_eq!(texts(&evs), DEMO_TEXT, "合并后的文本应与原文一致");

    let seqs: Vec<u64> = evs.iter().filter_map(|e| if let Ev::Text(s, _) = e { Some(*s) } else { None }).collect();
    assert!(seqs.len() >= 2, "文本应分成多批推送，实际 {} 批", seqs.len());
    assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "文本批次 seq 应连续递增：{seqs:?}");
    assert!(handle.is_finished());

    let log = events.log.lock().unwrap().clone();
    assert!(log.iter().any(|l| l.starts_with("started:")), "{log:?}");
    assert!(log.iter().any(|l| l.ends_with(":Completed")), "{log:?}");
}

#[test]
fn cancel_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), true);
    let rec = Recorder::new(false);
    let handle = engine.debug_demo_turn(rec.clone()).unwrap();
    std::thread::sleep(Duration::from_millis(120));
    handle.cancel();
    handle.cancel();
    let evs = rec.wait_finished();
    handle.cancel();
    assert_eq!(evs.last(), Some(&Ev::Finished(TurnOutcome::Cancelled)));
    assert_eq!(evs.iter().filter(|e| matches!(e, Ev::Finished(_))).count(), 1);
    assert!(texts(&evs).chars().count() < DEMO_TEXT.chars().count(), "取消后不应推完全文");
}

#[test]
fn callback_error_does_not_panic() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), true);
    let rec = Recorder::new(true);
    let _handle = engine.debug_demo_turn(rec.clone()).unwrap();
    let evs = rec.wait_finished();
    assert_eq!(evs.last(), Some(&Ev::Finished(TurnOutcome::Completed)), "回调全部报错，回合也要照常结束");
    assert_eq!(texts(&evs), DEMO_TEXT);
}

#[test]
fn info_reports_components() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), true);
    let info = engine.info();
    assert_eq!(info.ffi_api_version, FFI_API_VERSION);
    assert_eq!(info.uniffi_version, "0.33.0");
    let slot = |name: &str| info.components.iter().find(|c| c.slot == name).cloned();
    let atomic = slot("atomic-write").expect("缺 atomic-write");
    assert!(atomic.implementation.ends_with("atomic_write"), "{}", atomic.implementation);
    assert!(slot("single-writer-lock").is_some());
    assert!(slot("install-marker").is_some());
    let tls = slot("tls").expect("缺 tls");
    assert!(tls.implementation.ends_with("tls_selftest"), "{}", tls.implementation);
    assert!(slot("ui-dispatch").is_some());
    assert!(slot("async-runtime").is_some());
}

#[test]
fn debug_tools_disabled_rejects() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), false);
    match engine.debug_ping() {
        Err(SoulError::Invalid { code, .. }) => assert_eq!(code, "DEBUG_TOOLS_DISABLED"),
        other => panic!("应拒绝，实际 {other:?}"),
    }
    assert!(engine.debug_demo_turn(Recorder::new(false)).is_err());
    assert!(engine.debug_panic().is_err(), "关闭调试时 debug_panic 应返回错误而不是 panic");
}

#[test]
fn cipher_roundtrip_through_foreign_trait() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), true);
    assert!(engine.debug_cipher_roundtrip("sk-测试密钥-不应以明文出现".into()).unwrap());
}

#[test]
fn tls_selftest_ok() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), true);
    let summary = engine.debug_tls_selftest().unwrap();
    assert!(summary.contains("provider=ring") && summary.contains("random=ok"), "{summary}");
}

#[test]
fn debug_fail_maps_codes() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), true);
    assert!(matches!(engine.debug_fail("READONLY".into()), Err(SoulError::ReadOnly { .. })));
    assert!(matches!(engine.debug_fail("GATE".into()), Err(SoulError::Gate { .. })));
    assert!(matches!(
        engine.debug_fail("NETWORK_AFTER_SEND".into()),
        Err(SoulError::Network { phase: SendPhase::AfterSend, .. })
    ));
    assert!(matches!(engine.debug_fail("HTTP_429".into()), Err(SoulError::Http { status: 429, .. })));
}

#[test]
fn debug_panic_unwinds_and_engine_still_works() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), true);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| engine.debug_panic()));
    assert!(r.is_err(), "debug_panic 应 panic（UniFFI 在边界上把它变成 Kotlin 异常）");
    assert!(engine.debug_ping().is_ok(), "panic 之后引擎应仍可用");
}

#[tokio::test(flavor = "multi_thread")]
async fn ping_async_runs_on_engine_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), true);
    let s = engine.debug_ping_async(20).await.unwrap();
    assert!(s.contains("soul-rt"), "应在引擎自己的运行时线程上完成：{s}");
}

/// 极简 JSON 键检查，避免为测试引入 serde_json 依赖。
mod serde_like {
    pub struct Value(String);
    pub fn parse(s: &str) -> Value {
        Value(s.to_string())
    }
    impl Value {
        pub fn has(&self, key: &str) -> bool {
            self.0.contains(&format!("\"{key}\""))
        }
    }
}
