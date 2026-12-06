//! 原子写（DESIGN.md §6.1）：
//!
//! 1. 在**目标所在目录**建临时文件 `<名字>.tmp-<pid>-<序号>`（同一文件系统，rename 才是原子的）；
//! 2. `write_all`；
//! 3. `sync_all`；
//! 4. `rename` 到目标（POSIX 下是原子替换）；
//! 5. 对目录 `sync_all`，把目录项也刷盘，否则断电后改名可能丢失。
//!
//! 结果只可能是「旧版」或「新版」两种，不会出现半截。真实错误会删除临时文件；
//! 模拟崩溃（failpoint）时不清理，由启动时的 [`cleanup_orphans`] 收拾。

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::failpoint::{hit, is_simulated_crash};

/// 临时文件名里的标记。数据根里只有原子写的临时文件会带它。
pub const TMP_MARK: &str = ".tmp-";

/// 原子写的五个可注入崩溃的步骤（按顺序）。
pub const STEPS: [&str; 5] = [
    "atomic.after_create",
    "atomic.after_write",
    "atomic.after_sync",
    "atomic.after_rename",
    "atomic.after_dir_sync",
];

static SEQ: AtomicU64 = AtomicU64::new(0);

/// 把 `bytes` 原子地写到 `path`。
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "目标路径没有父目录"))?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "目标路径没有文件名"))?;
    let tmp = dir.join(format!(
        "{}{}{}-{}",
        name.to_string_lossy(),
        TMP_MARK,
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    match write_steps(&tmp, path, dir, bytes) {
        Ok(()) => Ok(()),
        Err(e) if is_simulated_crash(&e) => Err(e),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn write_steps(tmp: &Path, path: &Path, dir: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut f = OpenOptions::new().write(true).create_new(true).open(tmp)?;
    hit(STEPS[0])?;
    f.write_all(bytes)?;
    hit(STEPS[1])?;
    f.sync_all()?;
    drop(f);
    hit(STEPS[2])?;
    fs::rename(tmp, path)?;
    hit(STEPS[3])?;
    sync_dir(dir)?;
    hit(STEPS[4])?;
    Ok(())
}

/// 把目录项刷盘。
#[cfg(unix)]
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    fs::File::open(dir)?.sync_all()
}

/// Windows 不能对目录句柄做 fsync。目标平台（Android）走上面的 unix 分支；
/// 这里只为了在开发机上能跑主机测试。
#[cfg(not(unix))]
pub fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// 删除 `dir` 下（不递归）所有原子写留下的孤儿临时文件，返回删掉的路径。
/// 它们一定是没完成的写入：原子改名从来没有发生过。
pub fn cleanup_orphans(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut removed = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let path = entry.path();
        let is_tmp = path
            .file_name()
            .map(|n| n.to_string_lossy().contains(TMP_MARK))
            .unwrap_or(false);
        if is_tmp {
            fs::remove_file(&path)?;
            removed.push(path);
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_files(dir: &Path) -> Vec<PathBuf> {
        fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.file_name().unwrap().to_string_lossy().contains(TMP_MARK))
            .collect()
    }

    #[test]
    fn writes_then_overwrites_and_leaves_no_tmp() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("state.json");
        atomic_write(&target, b"old").unwrap();
        atomic_write(&target, b"new").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert!(tmp_files(dir.path()).is_empty());
    }

    #[test]
    fn cleanup_orphans_only_touches_tmp_files() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("keep.json"), b"x").unwrap();
        fs::write(dir.path().join("keep.json.tmp-1-0"), b"half").unwrap();
        let removed = cleanup_orphans(dir.path()).unwrap();
        assert_eq!(removed.len(), 1);
        assert!(dir.path().join("keep.json").exists());
    }

    /// DESIGN.md §7.3：原子写的每一步都可能被杀，恢复后只能是旧版或新版，不能是半截。
    #[cfg(feature = "failpoints")]
    #[test]
    fn kill_at_every_step_never_partial() {
        use crate::fsx::failpoint;
        for (i, step) in STEPS.iter().enumerate() {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("ledger-active.jsonl");
            let old = format!("old-{i}\n").repeat(100);
            let new = format!("new-{i}\n").repeat(200);
            atomic_write(&target, old.as_bytes()).unwrap();

            failpoint::arm(step);
            let err = atomic_write(&target, new.as_bytes()).expect_err("布防的步骤必须模拟崩溃");
            failpoint::disarm();
            assert!(failpoint::is_simulated_crash(&err), "{step}: 应是模拟崩溃，实际 {err}");

            // 「重启」：清理孤儿临时文件后读目标
            cleanup_orphans(dir.path()).unwrap();
            let got = fs::read_to_string(&target).unwrap();
            assert!(got == old || got == new, "{step}: 读到了半截内容（{} 字节）", got.len());
            // rename 之前被杀 → 旧版；之后 → 新版
            let expect_new = STEPS.iter().position(|s| s == step).unwrap() >= 3;
            assert_eq!(got == new, expect_new, "{step}: 新旧判定不符");
            assert!(tmp_files(dir.path()).is_empty(), "{step}: 清理后不应留下临时文件");
        }
    }
}
