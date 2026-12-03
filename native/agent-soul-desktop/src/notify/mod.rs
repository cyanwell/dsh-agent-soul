//! 智能体提示音与语音播报（原生桌面端）。
//!
//! 对接内核 `/api/notify/*` 接口（约定 v1，内核实现与挂钩点说明见 `docs/notify-api.md`）：
//! - [`service`]：后台线程订阅 `GET /api/notify/stream?client=native`（SSE），断线指数退避重连，
//!   连不上事件流时退回轮询 `/api/notify/recent`；只处理 `sink` 为 `native` 或 `all` 的事件；
//! - [`wav`] + [`player`]：按 `audio.url` 取 WAV，按事件音量缩放 16-bit PCM，经 winmm `PlaySoundW` 异步播放；
//! - [`panel`]：设置页「提示音与语音播报」子页与界面右下角不打扰的事件提示；
//! - [`models`] / [`sse`]：接口数据的宽容解析与增量 SSE 解析。

pub mod models;
pub mod panel;
pub mod player;
pub mod service;
pub mod sse;
pub mod wav;

#[cfg(test)]
mod tests;

use player::PlaybackBackend;
use service::{NotifyOptions, NotifyService};
use std::sync::OnceLock;

static SERVICE: OnceLock<NotifyService> = OnceLock::new();

/// 启动全局提示音服务，开始订阅内核事件流。
///
/// ★ 只在主窗口创建时调用一次；`--self-check` 无头自检与单元测试都不会调用，保证零网络请求、不出声。
pub fn init(base_url: &str, token: Option<String>, ctx: egui::Context) {
    if SERVICE.get().is_some() {
        return;
    }
    match NotifyService::start(
        base_url,
        token,
        Some(ctx),
        PlaybackBackend::System,
        NotifyOptions::default(),
    ) {
        Ok(svc) => {
            let _ = SERVICE.set(svc);
        }
        Err(e) => eprintln!("[notify] 提示音服务启动失败: {e}"),
    }
}

/// 全局提示音服务；未启动（自检、测试）时为 `None`，界面据此降级显示。
pub fn service() -> Option<&'static NotifyService> {
    SERVICE.get()
}

/// 应用退出时调用：停掉后台线程与正在放的声音（幂等，最多等 1.5 秒）。
///
/// ★ 服务放在 `static` 里，Rust 不会替静态变量调用 Drop，所以要由主窗口的 `on_exit` 显式关闭；
///   否则事件流连接与后台线程只能等进程被系统回收。
/// ★ 退出时还在排队的事件提示音直接丢弃、正在放的也停掉：窗口都关了，再响一声只会让人困惑；
///   在进程退出前主动停掉 `PlaySoundW`，也免得系统在卸载 winmm 时还在读播放缓冲。
pub fn shutdown() {
    if let Some(svc) = SERVICE.get() {
        svc.shutdown();
    }
}
