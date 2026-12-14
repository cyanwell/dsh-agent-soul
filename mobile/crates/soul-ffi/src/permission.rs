//! 会话权限档（FFI 19，UI-CONTRACT §1.19 E，差距 H-02）。内核在 `soul_core::permission` 和 `AgentLoop`（dshgo），
//! 这里只做类型、持久化和「本会话允许同类」。
//!
//! - 会话档位存会话目录里的侧车 `permission.json`（同 `model.json`），跟着会话归档、删除；开回合前设回内核。
//! - 新会话的默认档存 `config/permission.json`，默认 `AcceptEdits`（主会话定：和电脑端的 `default` 有意不同，老用户行为不变）。
//! - 「本会话允许同类」只在内存里，换档、清空、重开引擎就没了（同电脑端）。**L3 不给**：手机的 L3 主要是写 promise
//!   这类人签动作，账本闸门要求每次人签（`PROMISE_HUMAN_REQUIRED`）。

use serde::{Deserialize, Serialize};
use soul_core::permission::{ActionCategory, PermissionMode as CoreMode};

use crate::engine::{Inner, SoulEngine};
use crate::error::SoulError;

/// 会话目录里的档位侧车。
pub const SESSION_FILE: &str = "permission.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PermissionMode {
    Default,
    AcceptEdits,
    Auto,
    Plan,
}

impl From<CoreMode> for PermissionMode {
    fn from(m: CoreMode) -> Self {
        match m {
            CoreMode::Default => Self::Default,
            CoreMode::AcceptEdits => Self::AcceptEdits,
            CoreMode::Auto => Self::Auto,
            CoreMode::Plan => Self::Plan,
        }
    }
}

impl From<PermissionMode> for CoreMode {
    fn from(m: PermissionMode) -> Self {
        match m {
            PermissionMode::Default => Self::Default,
            PermissionMode::AcceptEdits => Self::AcceptEdits,
            PermissionMode::Auto => Self::Auto,
            PermissionMode::Plan => Self::Plan,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PermissionModeInfo {
    pub mode: PermissionMode,
    /// `default` / `accept-edits` / `auto` / `plan`。
    pub id: String,
    pub label: String,
    pub short_label: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SessionPermission {
    pub mode: PermissionMode,
    /// 这个会话单独设过；false 表示跟随默认档。
    pub explicit: bool,
    /// 「本会话允许同类」已经放行的类别：`edit` / `execute`。
    pub grants: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModeFile {
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    updated_at: Option<String>,
}

fn io_err(e: impl std::fmt::Display) -> SoulError {
    SoulError::Io { detail: e.to_string() }
}

fn read_mode(path: &std::path::Path) -> Option<CoreMode> {
    let bytes = std::fs::read(path).ok()?;
    let f: ModeFile = serde_json::from_slice(&bytes).ok()?;
    CoreMode::parse(f.mode.as_deref()?)
}

fn write_mode(path: &std::path::Path, mode: CoreMode) -> Result<(), SoulError> {
    let f = ModeFile { mode: Some(mode.as_str().to_string()), updated_at: Some(soul_core::clock::now_local_iso()) };
    let mut bytes = serde_json::to_vec_pretty(&f).map_err(io_err)?;
    bytes.push(b'\n');
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io_err)?;
    }
    soul_core::fsx::atomic_write(path, &bytes).map_err(io_err)
}

fn default_file(paths: &soul_core::paths::Paths) -> std::path::PathBuf {
    paths.config().join("permission.json")
}

/// 引擎打开时用：新会话的默认档（没设过就是内核默认的 `AcceptEdits`）。
pub(crate) fn default_from_disk(paths: &soul_core::paths::Paths) -> CoreMode {
    read_mode(&default_file(paths)).unwrap_or(soul_core::permission::DEFAULT_MOBILE_MODE)
}

/// 开回合前：把这个会话存下的档位设回内核（没存过就跟随默认档）。值没变时内核不清同类许可。
pub(crate) fn restore_session_mode(inner: &Inner, sid: &str) {
    let mode = crate::p5::store_for(inner, sid).and_then(|(s, _)| s.dir(sid).ok()).and_then(|d| read_mode(&d.join(SESSION_FILE)));
    inner.agent.set_permission_mode(sid, mode);
}

fn info(m: CoreMode) -> PermissionModeInfo {
    PermissionModeInfo { mode: m.into(), id: m.as_str().into(), label: m.label().into(), short_label: m.short_label().into(), description: m.description().into() }
}

fn not_found(sid: &str) -> SoulError {
    SoulError::NotFound { what: format!("会话 {sid}") }
}

#[uniffi::export]
impl SoulEngine {
    /// 四个档位和界面文字（文字由内核给，三端不各写一份）。
    pub fn permission_modes(&self) -> Vec<PermissionModeInfo> {
        CoreMode::ALL.iter().copied().map(info).collect()
    }

    /// 这个会话的档位和已经放行的同类许可。
    pub fn session_permission(&self, session_id: String) -> Result<SessionPermission, SoulError> {
        self.inner.alive()?;
        if crate::p5::store_for(&self.inner, &session_id).is_none() {
            return Err(not_found(&session_id));
        }
        restore_session_mode(&self.inner, &session_id);
        let agent = &self.inner.agent;
        Ok(SessionPermission {
            mode: agent.permission_mode(&session_id).into(),
            explicit: agent.permission_mode_explicit(&session_id).is_some(),
            grants: agent.session_grants(&session_id).into_iter().map(|c: ActionCategory| c.as_str().to_string()).collect(),
        })
    }

    /// 设这个会话的档位；传 None 回到默认档。换档时清空同类许可。整体只读报 `ReadOnly`。
    pub fn set_session_permission_mode(&self, session_id: String, mode: Option<PermissionMode>) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        let Some((store, _)) = crate::p5::store_for(&self.inner, &session_id) else { return Err(not_found(&session_id)) };
        let path = store.dir(&session_id).map_err(io_err)?.join(SESSION_FILE);
        match mode {
            Some(m) => write_mode(&path, m.into())?,
            None => match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(io_err(e)),
                _ => {}
            },
        }
        self.inner.agent.set_permission_mode(&session_id, mode.map(Into::into));
        Ok(())
    }

    /// 收回这个会话「本会话允许同类」的许可。
    pub fn clear_session_grants(&self, session_id: String) -> Result<(), SoulError> {
        self.inner.alive()?;
        if crate::p5::store_for(&self.inner, &session_id).is_none() {
            return Err(not_found(&session_id));
        }
        self.inner.agent.clear_session_grants(&session_id);
        Ok(())
    }

    /// 新会话的默认档（默认 `AcceptEdits`）。
    pub fn default_permission_mode(&self) -> PermissionMode {
        self.inner.agent.config().permission_mode.into()
    }

    /// 设新会话的默认档，写进 `config/permission.json`，马上生效。整体只读报 `ReadOnly`。
    pub fn set_default_permission_mode(&self, mode: PermissionMode) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        write_mode(&default_file(&self.inner.paths), mode.into())?;
        let mut c = self.inner.agent.config();
        c.permission_mode = mode.into();
        self.inner.agent.set_config(c);
        Ok(())
    }
}
