//! 安装标记 `install.json`（对应 v4 `src/portable.mjs` 的 `writeInstallMarker`）。
//!
//! 记录「哪一版程序建的库」，供升级时判断要不要迁移。`firstInstalledAt` 一旦写下永不改写；
//! 其余字段每次打开刷新。原子写。读到坏文件时先另存一份 `install.json.corrupt-<毫秒>`，不静默覆盖。

use std::io;

use serde::{Deserialize, Serialize};

use crate::fsx::atomic_write;
use crate::paths::Paths;

/// 数据根的结构版本。
pub const SCHEMA_VERSION: u32 = 1;
/// 骨架模板版本（P1 起为 1）。模板有变动就加 1，迁移时据此判断（DESIGN.md §3.4）。
pub const SKELETON_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstallMarker {
    pub schema_version: u32,
    pub skeleton_version: u32,
    pub first_installed_at: String,
    pub app_version: String,
    pub last_opened_at: String,
}

/// 读取（如有）并刷新安装标记。
pub fn touch(paths: &Paths, app_version: &str, now: &str) -> io::Result<InstallMarker> {
    let path = paths.install_marker();
    let prev = match std::fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice::<InstallMarker>(&bytes) {
            Ok(m) => Some(m),
            Err(_) => {
                let keep = paths.root().join(format!(
                    "install.json.corrupt-{}",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis())
                        .unwrap_or(0)
                ));
                std::fs::copy(&path, keep)?;
                None
            }
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let next = InstallMarker {
        schema_version: SCHEMA_VERSION,
        skeleton_version: prev
            .as_ref()
            .map(|p| p.skeleton_version.max(SKELETON_VERSION))
            .unwrap_or(SKELETON_VERSION),
        first_installed_at: prev
            .as_ref()
            .map(|p| p.first_installed_at.clone())
            .unwrap_or_else(|| now.to_string()),
        app_version: app_version.to_string(),
        last_opened_at: now.to_string(),
    };
    let mut bytes = serde_json::to_vec_pretty(&next).map_err(io::Error::other)?;
    bytes.push(b'\n');
    atomic_write(&path, &bytes)?;
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let p = Paths::new(dir.path().join("root"), dir.path().join("cache")).unwrap();
        (dir, p)
    }

    #[test]
    fn first_installed_at_is_never_rewritten() {
        let (_d, p) = paths();
        let a = touch(&p, "0.1.0", "2026-12-06T10:00:00.000+08:00").unwrap();
        let b = touch(&p, "0.2.0", "2026-12-07T10:00:00.000+08:00").unwrap();
        assert_eq!(a.first_installed_at, b.first_installed_at);
        assert_eq!(b.app_version, "0.2.0");
        assert_eq!(b.last_opened_at, "2026-12-07T10:00:00.000+08:00");
    }

    #[test]
    fn corrupt_marker_is_kept_aside_not_silently_overwritten() {
        let (_d, p) = paths();
        std::fs::write(p.install_marker(), b"{ not json").unwrap();
        touch(&p, "0.1.0", "t").unwrap();
        let kept = std::fs::read_dir(p.root())
            .unwrap()
            .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("install.json.corrupt-"))
            .count();
        assert_eq!(kept, 1);
    }
}
