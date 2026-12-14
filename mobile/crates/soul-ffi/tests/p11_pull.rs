//! FFI 16 拉取式事件队列与内存密钥加密器的合同测试。契约见 `UI-CONTRACT.md` §1.16。
//!
//! 鸿蒙 NEXT 的用法：引擎用 `memory_key_cipher` + `EngineEventQueue::events()` 打开，
//! 回合把 `TurnEventQueue::observer()` 交进去，App 循环 `next_batch` 拉事件。这里整套走一遍，全程不联网。

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use soul_ffi::engine::DEMO_TEXT;
use soul_ffi::*;

const KEY: &str = "fake-EXAMPLE-provider-key-for-test-0016";

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
}

fn open_with_key(dir: &std::path::Path, key_byte: u8) -> (Arc<SoulEngine>, Arc<EngineEventQueue>) {
    let events = EngineEventQueue::new();
    let cipher = memory_key_cipher(vec![key_byte; 32]).unwrap();
    let engine = SoulEngine::open(config(dir, true), cipher, events.clone().events()).unwrap();
    (engine, events)
}

fn key_state(engine: &SoulEngine) -> KeyState {
    engine.providers().into_iter().find(|p| p.id == "deepseek-official").unwrap().key_state
}

/// 演示回合整个走拉取队列：文字按顺序、拼起来就是演示文本、Finished 恰好一次且在最后；引擎事件也排进队列。
#[test]
fn demo_turn_through_pull_queues() {
    let dir = tempfile::tempdir().unwrap();
    let rt = rt();
    let (engine, engine_events) = open_with_key(dir.path(), 0x5a);
    assert_eq!(engine.info().ffi_api_version, FFI_API_VERSION);

    let turns = TurnEventQueue::new();
    let handle = engine.debug_demo_turn(turns.clone().observer()).unwrap();
    let started = Instant::now();
    let mut got = Vec::new();
    rt.block_on(async {
        loop {
            assert!(started.elapsed() < Duration::from_secs(20), "演示回合应在 20 秒内结束");
            let batch = turns.next_batch(64, 1_000).await;
            let done = batch.iter().any(|e| matches!(e, TurnEvent::Finished { .. }));
            got.extend(batch);
            if done {
                break;
            }
        }
    });

    // 文字：seq 从 0 连续，拼起来就是演示文本
    let texts: Vec<&TextChunk> = got.iter().filter_map(|e| if let TurnEvent::Text { chunk, .. } = e { Some(chunk) } else { None }).collect();
    assert!(texts.len() >= 2, "应分多批推送：{}", texts.len());
    assert!(texts.iter().enumerate().all(|(i, c)| c.seq == i as u64), "seq 应从 0 连续");
    assert_eq!(texts.iter().map(|c| c.text.as_str()).collect::<String>(), DEMO_TEXT);
    // 第一条是状态，最后一条是 Finished，且只有一条
    assert!(matches!(got.first(), Some(TurnEvent::State { .. })), "{:?}", got.first());
    let Some(TurnEvent::Finished { turn_id, summary }) = got.last() else { panic!("最后一条应是 Finished：{:?}", got.last()) };
    assert_eq!(summary.outcome, TurnOutcome::Completed);
    assert_eq!(got.iter().filter(|e| matches!(e, TurnEvent::Finished { .. })).count(), 1);
    assert!(got.iter().all(|e| match e {
        TurnEvent::State { turn_id: t, .. } | TurnEvent::Text { turn_id: t, .. } | TurnEvent::Finished { turn_id: t, .. } => t == turn_id,
        _ => true,
    }));
    assert!(turns.is_finished() && handle.is_finished());
    assert_eq!(turns.dropped_after_finish(), 0);

    // 取完以后：立即返回空，不等满 wait_ms
    let t = Instant::now();
    assert!(rt.block_on(turns.next_batch(64, 10_000)).is_empty());
    assert!(t.elapsed() < Duration::from_secs(2));

    // 引擎事件：这个回合的 TurnStarted 在 TurnFinished 前面
    let mut engine_got = Vec::new();
    rt.block_on(async {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            engine_got.extend(engine_events.next_batch(64, 500).await);
            if engine_got.iter().any(|e| matches!(e, EngineEvent::TurnFinished { turn_id: t, .. } if t == turn_id)) {
                break;
            }
        }
    });
    let pos = |pred: &dyn Fn(&EngineEvent) -> bool| engine_got.iter().position(pred);
    let s = pos(&|e| matches!(e, EngineEvent::TurnStarted { brief } if &brief.turn_id == turn_id)).expect("应有 TurnStarted");
    let f = pos(&|e| matches!(e, EngineEvent::TurnFinished { turn_id: t, outcome: TurnOutcome::Completed } if t == turn_id)).expect("应有 TurnFinished");
    assert!(s < f);
    assert_eq!(engine_events.dropped(), 0);
}

/// 取消也走得通：Finished 的结果是 Cancelled，之后不再有事件。
#[test]
fn cancelled_demo_turn_finishes_once() {
    let dir = tempfile::tempdir().unwrap();
    let rt = rt();
    let (engine, _events) = open_with_key(dir.path(), 0x5a);
    let turns = TurnEventQueue::new();
    let handle = engine.debug_demo_turn(turns.clone().observer()).unwrap();
    std::thread::sleep(Duration::from_millis(120));
    handle.cancel();
    handle.cancel();
    let mut got = Vec::new();
    rt.block_on(async {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !turns.is_finished() && Instant::now() < deadline {
            got.extend(turns.next_batch(256, 500).await);
        }
        got.extend(turns.next_batch(256, 0).await);
    });
    let Some(TurnEvent::Finished { summary, .. }) = got.last() else { panic!("最后一条应是 Finished：{:?}", got.last()) };
    assert_eq!(summary.outcome, TurnOutcome::Cancelled);
    std::thread::sleep(Duration::from_millis(200));
    assert!(rt.block_on(turns.next_batch(8, 0)).is_empty());
    assert_eq!(turns.dropped_after_finish(), 0);
}

/// 内存密钥加密器给引擎用：key 不落明文；同一个数据密钥重开能解开；换了数据密钥就要求重新输入。
#[test]
fn memory_key_cipher_seals_api_key_across_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open_with_key(dir.path(), 1);
    assert!(engine.debug_cipher_roundtrip("fake-EXAMPLE-roundtrip".into()).unwrap());
    engine.set_api_key("deepseek-official".into(), KEY.into()).unwrap();
    assert_eq!(key_state(&engine), KeyState::Stored);
    for (path, bytes) in snapshot(&data_root(dir.path())) {
        assert!(!bytes.windows(KEY.len()).any(|w| w == KEY.as_bytes()), "明文落在了 {path}");
    }
    drop(engine);

    let (engine, _e) = open_with_key(dir.path(), 1);
    assert_eq!(key_state(&engine), KeyState::Stored);
    assert!(engine.status().llm.ready);
    drop(engine);

    // 数据密钥丢了，重新生成了一把：解不开，提示重新输入；重新输入就恢复
    let (engine, _e) = open_with_key(dir.path(), 2);
    assert_eq!(key_state(&engine), KeyState::NeedsReentry);
    assert!(!engine.status().llm.ready);
    engine.set_api_key("deepseek-official".into(), KEY.into()).unwrap();
    assert_eq!(key_state(&engine), KeyState::Stored);
}

#[test]
fn memory_key_cipher_rejects_wrong_length() {
    for len in [0usize, 16, 31, 33, 64] {
        let r = memory_key_cipher(vec![9; len]);
        assert!(
            matches!(&r, Err(SoulError::Invalid { code, field, .. }) if code == "CIPHER_KEY_LENGTH" && field == "dataKey"),
            "长度 {len} 应报 CIPHER_KEY_LENGTH"
        );
    }
}
