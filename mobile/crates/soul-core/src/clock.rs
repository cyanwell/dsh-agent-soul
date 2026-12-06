//! 时间。账本等处的 `t` 一律记「写入时刻」，本地 ISO 时间带时区偏移（DESIGN.md §2.4）。

use chrono::{Local, SecondsFormat};

/// 当前本地时间，RFC 3339，精确到毫秒，带时区偏移，例如 `2026-12-06T21:30:05.123+08:00`。
pub fn now_local_iso() -> String {
    Local::now().to_rfc3339_opts(SecondsFormat::Millis, false)
}

#[cfg(test)]
mod tests {
    #[test]
    fn iso_has_offset() {
        let t = super::now_local_iso();
        assert!(chrono::DateTime::parse_from_rfc3339(&t).is_ok(), "不是合法的 RFC 3339：{t}");
    }
}
