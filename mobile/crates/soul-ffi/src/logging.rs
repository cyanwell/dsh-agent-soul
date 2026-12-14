//! 日志接到各平台的系统日志（标签 `AgentSoulCore`），以及 panic 钩子。
//!
//! - 安卓：logcat（android_logger）。
//! - iOS：stderr，Xcode 控制台里能看到。不为它引入新依赖。
//! - 鸿蒙 NEXT：hilog（`OH_LOG_Print`，libhilog_ndk.z.so）。
//! - 主机（测试、桌面）：不装 logger，和以前一样。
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

        #[cfg(any(target_os = "ios", target_env = "ohos"))]
        platform::install();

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

/// iOS 和鸿蒙 NEXT 的 logger：级别和安卓一样只到 Info。
#[cfg(any(target_os = "ios", target_env = "ohos"))]
mod platform {
    use log::{Level, LevelFilter, Log, Metadata, Record};

    struct PlatformLogger;

    static LOGGER: PlatformLogger = PlatformLogger;

    pub(super) fn install() {
        // 宿主已经装过别的 logger（例如测试框架）就不抢
        if log::set_logger(&LOGGER).is_ok() {
            log::set_max_level(LevelFilter::Info);
        }
    }

    impl Log for PlatformLogger {
        fn enabled(&self, metadata: &Metadata) -> bool {
            metadata.level() <= Level::Info
        }

        fn log(&self, record: &Record) {
            if self.enabled(record.metadata()) {
                write(record.level(), record.target(), &record.args().to_string());
            }
        }

        fn flush(&self) {}
    }

    /// iOS：stderr，一行一条。
    #[cfg(target_os = "ios")]
    fn write(level: Level, target: &str, message: &str) {
        use std::io::Write;
        let _ = writeln!(std::io::stderr().lock(), "[AgentSoulCore] {level} {target}: {message}");
    }

    /// 鸿蒙 NEXT：hilog。参数用 `%{public}s` 传：hilog 默认把 `%s` 参数当隐私打码；
    /// 我们的日志按规矩本来就不含密钥和正文（见模块文档），所以可以公开。
    #[cfg(target_env = "ohos")]
    fn write(level: Level, target: &str, message: &str) {
        use std::ffi::{CString, c_char, c_int, c_uint};

        #[link(name = "hilog_ndk.z")]
        unsafe extern "C" {
            fn OH_LOG_Print(kind: c_int, level: c_int, domain: c_uint, tag: *const c_char, fmt: *const c_char, ...) -> c_int;
        }
        /// `LOG_APP`：应用日志。
        const LOG_APP: c_int = 0;
        /// 业务领域，应用自选（0x0–0xFFFF）。
        const DOMAIN: c_uint = 0xA5C0;
        let lvl: c_int = match level {
            Level::Error => 6,
            Level::Warn => 5,
            Level::Info => 4,
            Level::Debug | Level::Trace => 3,
        };
        // 正文里的 NUL 会截断 C 字符串：换成空格，所以 CString::new 不会失败
        let line = CString::new(format!("{target}: {message}").replace('\0', " ")).unwrap_or_default();
        // SAFETY: tag、fmt、line 都是以 NUL 结尾的有效 C 字符串，在调用期间一直有效；
        // fmt 只有一个 %{public}s，对应唯一的变参 line。
        unsafe {
            OH_LOG_Print(LOG_APP, lvl, DOMAIN, c"AgentSoulCore".as_ptr(), c"%{public}s".as_ptr(), line.as_ptr());
        }
    }
}
