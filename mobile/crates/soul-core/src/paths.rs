//! 数据根、缓存根与沙盒路径（DESIGN.md §3.3）。
//!
//! Android 上数据根是 `filesDir/agentsoul/`，缓存根是 `cacheDir/agentsoul/`，都由 Kotlin 传入。
//! 所有落盘都必须在数据根之下；工具读写走 [`resolve_inside`]，拒绝绝对路径、`..`、NUL 和符号链接。

use std::io;
use std::path::{Component, Path, PathBuf};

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

    /// 只读打开：不创建任何目录（整体只读时用）。
    pub fn existing(root: impl Into<PathBuf>, cache: impl Into<PathBuf>) -> Self {
        Self { root: root.into(), cache: cache.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn cache(&self) -> &Path {
        &self.cache
    }

    pub fn install_marker(&self) -> PathBuf {
        self.root.join("install.json")
    }

    pub fn lock_file(&self) -> PathBuf {
        self.root.join(".lock")
    }

    /// 书房（v3 的 SOUL）。
    pub fn soul(&self) -> PathBuf {
        self.root.join("soul")
    }

    /// 《墨》的分段目录。
    pub fn ledger_dir(&self) -> PathBuf {
        self.root.join("ledger").join("02-墨")
    }

    pub fn import_batches(&self) -> PathBuf {
        self.root.join("ledger").join("import-batches.jsonl")
    }

    pub fn hub(&self) -> PathBuf {
        self.root.join("hub")
    }

    pub fn sessions(&self) -> PathBuf {
        self.root.join("sessions")
    }

    pub fn events(&self) -> PathBuf {
        self.root.join("events")
    }

    pub fn workspace(&self) -> PathBuf {
        self.root.join("workspace")
    }

    pub fn config(&self) -> PathBuf {
        self.root.join("config")
    }

    /// 导出的临时文件放缓存根（Kotlin 用 SAF 复制到用户选的位置，复制完就删）。
    pub fn exports(&self) -> PathBuf {
        self.cache.join("exports")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("SANDBOX_VIOLATION：{0}")]
pub struct SandboxError(pub String);

/// 把相对路径解析到 `root` 之下。拒绝：空串、绝对路径（含盘符）、`..`、NUL、以及途经的任何符号链接。
pub fn resolve_inside(root: &Path, rel: &str) -> Result<PathBuf, SandboxError> {
    if rel.is_empty() {
        return Err(SandboxError("路径不能为空".into()));
    }
    if rel.contains('\0') {
        return Err(SandboxError("路径里不能有 NUL".into()));
    }
    let p = Path::new(rel);
    // 反斜杠和盘符在 Android 上虽是合法文件名字符，但几乎一定是 Windows 路径的误用，一律拒绝，两端行为一致
    let drive_like = rel.len() >= 2 && rel.as_bytes()[1] == b':';
    if p.is_absolute() || rel.starts_with('/') || rel.contains('\\') || drive_like {
        return Err(SandboxError(format!("不允许绝对路径、盘符或反斜杠：{rel}")));
    }
    let mut out = root.to_path_buf();
    for c in p.components() {
        match c {
            Component::Normal(seg) => {
                out.push(seg);
                if let Ok(meta) = std::fs::symlink_metadata(&out)
                    && meta.file_type().is_symlink()
                {
                    return Err(SandboxError(format!("路径途经符号链接：{rel}")));
                }
            }
            Component::CurDir => {}
            Component::ParentDir => return Err(SandboxError(format!("不允许 ..：{rel}"))),
            Component::Prefix(_) | Component::RootDir => return Err(SandboxError(format!("不允许绝对路径：{rel}"))),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_relative_roots() {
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

    #[test]
    fn sandbox_rejects_dotdot_absolute_nul() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        assert!(resolve_inside(root, "notes/a.md").unwrap().starts_with(root));
        for bad in ["", "../x", "a/../../x", "/etc/passwd", "\\x", "C:\\Windows", "a\0b"] {
            assert!(resolve_inside(root, bad).is_err(), "应拒绝：{bad:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn sandbox_rejects_symlink() {
        let tmp = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), tmp.path().join("link")).unwrap();
        assert!(resolve_inside(tmp.path(), "link/secret.txt").is_err());
    }
}
