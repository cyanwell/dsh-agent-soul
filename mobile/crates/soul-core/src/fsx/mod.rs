//! 文件系统的「写完即可提交」原语（DESIGN.md §6.1）。
//!
//! 前提：Android 杀进程用 SIGKILL，Drop 不会执行，`BufWriter` 也来不及刷盘。
//! 所以任何落盘都不能依赖退出时的收尾。

pub mod applog;
pub mod atomic;
pub mod failpoint;
pub mod lock;

pub use applog::{AppendLog, RepairReport};
pub use atomic::{TMP_MARK, atomic_write, cleanup_orphans, sync_dir};
pub use lock::{LockError, LockInfo, SingleWriterLock};
