//! 日志接到 logcat（标签 `AgentSoulCore`），以及 panic 钩子。
//!
//! 脱敏规矩（DESIGN.md §7.1 第 4 条）：日志里不出现密钥、提示词和回复正文，只出现长度和哈希。
//! P0 的 panic 钩子只记位置和截断到 200 字的消息；P1 起接入统一的脱敏过滤。

use std::sync::Once;

static INIT: Once = Once::new();

pub(crate) fn init() {
    INIT.call_once(|| {
        #[cfg(target_os = "android")]
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Info)
                .with_tag("AgentSoulCore"),
        );

        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let location = info
                .location()
                .map(|l| format!("{}:{}", l.file(), l.line()))
                .unwrap_or_else(|| "?".into());
            let payload = info
                .payload()
                .downcast_ref::<&str>()
                .map(|s| (*s).to_string())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_default();
            let short: String = payload.chars().take(200).collect();
            log::error!("panic at {location}: {short}");
            previous(info);
        }));
    });
}
