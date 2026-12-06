//! 单写者锁（DESIGN.md §6.1，对应仓库 `db/meta-lock.mjs`）。
//!
//! - 用 `File::try_lock`（操作系统级锁），不靠 pid 判断持有者是否还活着：Android 会复用 pid。
//! - 锁文件里写 `{pid, owner, acquiredAt, nonce}`，只供 doctor 显示，不参与判定。
//! - 拿不到锁时由调用方决定：引擎打开时进入「整体只读」。

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::Path;

use serde::Serialize;

/// 写进锁文件的信息（只供显示）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockInfo {
    pub pid: u32,
    pub owner: String,
    pub acquired_at: String,
    pub nonce: String,
}

#[derive(Debug, thiserror::Error)]
pub enum LockError {
    /// 已被别的打开者持有。
    #[error("单写锁已被占用")]
    Busy,
    #[error("单写锁 IO 错误：{0}")]
    Io(#[from] io::Error),
}

/// 持有期间独占数据根的写入权；Drop 时释放。
#[derive(Debug)]
pub struct SingleWriterLock {
    file: File,
    info: LockInfo,
}

impl SingleWriterLock {
    pub fn acquire(path: &Path, owner: &str, now: &str) -> Result<Self, LockError> {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(LockError::Busy),
            Err(TryLockError::Error(e)) => return Err(LockError::Io(e)),
        }
        let info = LockInfo {
            pid: std::process::id(),
            owner: owner.to_string(),
            acquired_at: now.to_string(),
            nonce: uuid::Uuid::new_v4().to_string(),
        };
        file.set_len(0)?;
        file.seek(SeekFrom::Start(0))?;
        serde_json::to_writer(&mut file, &info).map_err(io::Error::other)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        Ok(Self { file, info })
    }

    pub fn info(&self) -> &LockInfo {
        &self.info
    }
}

impl Drop for SingleWriterLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_acquire_is_busy_until_first_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".lock");
        let first = SingleWriterLock::acquire(&path, "test-a", "t0").unwrap();
        assert_eq!(first.info().owner, "test-a");
        assert!(matches!(SingleWriterLock::acquire(&path, "test-b", "t1"), Err(LockError::Busy)));
        drop(first);
        let again = SingleWriterLock::acquire(&path, "test-b", "t2").unwrap();
        assert_eq!(again.info().owner, "test-b");
    }
}
