//! 数据根与缓存根。
//!
//! Android 上数据根是 `filesDir/agentsoul/`，缓存根是 `cacheDir/agentsoul/`，都由 Kotlin 传入（DESIGN.md §3.2）。
//! 所有落盘都必须在数据根之下；完整的沙盒校验（拒绝 `..`、符号链接、越界）在 P1 的 `SandboxRoot` 落地。

use std::io;
use std::path::{Path, PathBuf};

/// 数据根与缓存根。
#[derive(Debug, Clone)]
pub struct Paths {
    root: PathBuf,
    cache: PathBuf,
}

impl Paths {
    /// 两个路径都必须是绝对路径；不存在就创建。
    pub fn new(root: impl Into<PathBuf>, cache: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        let cache = cache.into();
        for p in [&root, &cache] {
            if !p.is_absolute() {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "数据根和缓存根都必须是绝对路径"));
            }
        }
        std::fs::create_dir_all(&root)?;
        std::fs::create_dir_all(&cache)?;
        Ok(Self { root, cache })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn cache(&self) -> &Path {
        &self.cache
    }

    /// 安装标记 `install.json`。
    pub fn install_marker(&self) -> PathBuf {
        self.root.join("install.json")
    }

    /// 单写者锁 `.lock`。
    pub fn lock_file(&self) -> PathBuf {
        self.root.join(".lock")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_relative_paths() {
        assert!(Paths::new("relative/root", "relative/cache").is_err());
    }

    #[test]
    fn creates_missing_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let p = Paths::new(tmp.path().join("a/b"), tmp.path().join("c")).unwrap();
        assert!(p.root().is_dir());
        assert!(p.cache().is_dir());
        assert_eq!(p.install_marker(), tmp.path().join("a/b/install.json"));
    }
}
