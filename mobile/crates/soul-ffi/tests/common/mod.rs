//! P1 起的主机测试共用的模拟实现（外部 trait 用 Rust 实现来模拟 Kotlin 一侧）。
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use soul_ffi::*;

pub struct XorCipher;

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

/// 记下推送：只读状态和体检报告。
#[derive(Default)]
pub struct Events {
    pub read_only: Mutex<Vec<Option<ReadOnlyState>>>,
    pub reports: Mutex<Vec<DoctorReport>>,
    cv: Condvar,
}

impl Events {
    /// 等到收到第 n 份体检报告。
    pub fn wait_reports(&self, n: usize) -> Vec<DoctorReport> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut r = self.reports.lock().unwrap();
        while r.len() < n {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "10 秒内没有收到第 {n} 份体检报告");
            r = self.cv.wait_timeout(r, left).unwrap().0;
        }
        r.clone()
    }

    /// 等到收到第 n 次只读推送。
    pub fn wait_read_only(&self, n: usize) -> Vec<Option<ReadOnlyState>> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut r = self.read_only.lock().unwrap();
        while r.len() < n {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "10 秒内没有收到第 {n} 次只读推送");
            r = self.cv.wait_timeout(r, left).unwrap().0;
        }
        r.clone()
    }
}

impl EngineEvents for Events {
    fn on_turn_started(&self, _brief: TurnBrief) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_turn_finished(&self, _turn_id: String, _outcome: TurnOutcome) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_doctor_report(&self, report: DoctorReport) -> Result<(), UiCallbackError> {
        // 先放锁再通知，免得等待方醒来又被锁住
        self.reports.lock().unwrap().push(report);
        self.cv.notify_all();
        Ok(())
    }
    fn on_heartbeat(&self, _outcome: HeartbeatOutcome) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_inbox_changed(&self, _unread: u32) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_read_only(&self, state: Option<ReadOnlyState>) -> Result<(), UiCallbackError> {
        self.read_only.lock().unwrap().push(state);
        self.cv.notify_all();
        Ok(())
    }
    fn on_attention(&self, _item: AttentionItem) -> Result<(), UiCallbackError> {
        Ok(())
    }
}

pub fn config(dir: &Path, debug_tools: bool) -> EngineConfig {
    EngineConfig {
        data_root: data_root(dir).to_string_lossy().into_owned(),
        cache_dir: dir.join("cache").to_string_lossy().into_owned(),
        app_version: "0.1.0-test".into(),
        device_model: "host-test".into(),
        android_api: 0,
        locale: "zh-CN".into(),
        debug_tools,
    }
}

pub fn data_root(dir: &Path) -> PathBuf {
    dir.join("agentsoul")
}

pub fn open(dir: &Path, debug_tools: bool) -> (Arc<SoulEngine>, Arc<Events>) {
    let events = Arc::new(Events::default());
    let engine = SoulEngine::open(config(dir, debug_tools), Arc::new(XorCipher), events.clone()).unwrap();
    (engine, events)
}

/// 数据根下全部文件的 (相对路径, 内容)，用来证明「一个字节都没写」。
/// `.lock` 被别人锁着时 Windows 不让读（强制字节范围锁），只记长度和修改时间。
pub fn snapshot(root: &Path) -> Vec<(String, Vec<u8>)> {
    soul_core::authority::list_files(root)
        .unwrap()
        .into_iter()
        .map(|rel| {
            let p = root.join(&rel);
            let bytes = if rel == ".lock" {
                let m = std::fs::metadata(&p).unwrap();
                format!("len={} mtime={:?}", m.len(), m.modified().ok()).into_bytes()
            } else {
                std::fs::read(&p).unwrap()
            };
            (rel, bytes)
        })
        .collect()
}
