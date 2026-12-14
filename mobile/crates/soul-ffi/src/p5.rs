//! P5 的接口（DESIGN.md §5.3「首启」「会话」「导出」）。
//!
//! - 归档 / 恢复 / 删除：回合进行中（含 S8 自主）返回 `Busy{TURN_ACTIVE}`；删除要求把会话 id 再确认一遍。
//! - 首启：把 `hub/SELF.src.md` 里的 `{助手名称}`、`{用户称呼}` 换成答案，记 `config/app.json` 的 `onboardingDone`。
//! - 导出：白名单打包 + 全文扫密钥（常见格式 + 每个已配置 key 的原文，解出来只在内存里比，比完清零）；命中就中止。

use std::fs;
use std::sync::Arc;

use serde_json::json;
use soul_core::export::zeroize_free::Secret;
use soul_core::session::SessionStore;
use soul_core::session::store::{delete_session, move_session};

use crate::engine::{Inner, SoulEngine};
use crate::error::SoulError;
use crate::types::*;

fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn io_err(e: impl std::fmt::Display) -> SoulError {
    SoulError::Io { detail: e.to_string() }
}

fn busy_in(turns: &std::collections::HashMap<String, Arc<crate::turn::TurnCore>>, inner: &Inner, sid: &str) -> Result<(), SoulError> {
    if turns.values().any(|t| t.session_id == sid) || lock(&inner.s8_busy).contains_key(sid) {
        return Err(SoulError::busy("TURN_ACTIVE", "这个会话有回合在跑，等它结束再操作"));
    }
    if lock(&inner.compacting).contains(sid) {
        return Err(SoulError::busy("TURN_ACTIVE", "这个会话正在换气，等它结束再操作"));
    }
    Ok(())
}

/// 这个会话忙不忙（回合、S8、手动换气）。只是查一下；要「查完马上动手」用 [`while_idle`]。
pub(crate) fn busy(inner: &Inner, sid: &str) -> Result<(), SoulError> {
    busy_in(&lock(&inner.turns), inner, sid)
}

/// 持 turns 锁查忙并动手（归档、删除）：开回合、S8、换气都在 turns 锁里登记，动手期间它们放不进来。
pub(crate) fn while_idle<T>(inner: &Inner, sid: &str, f: impl FnOnce() -> Result<T, SoulError>) -> Result<T, SoulError> {
    let turns = lock(&inner.turns);
    busy_in(&turns, inner, sid)?;
    let r = f();
    drop(turns);
    r
}

/// 首启做完了没有：记过 `onboardingDone`，或者自我层里已经没有占位符了（比如从桌面迁过来的）。
pub(crate) fn onboarding_done(inner: &Inner) -> bool {
    if crate::appcfg::read(inner)["onboardingDone"].as_bool() == Some(true) {
        return true;
    }
    fs::read_to_string(inner.paths.hub().join("SELF.src.md"))
        .map(|s| soul_core::placeholder::find_placeholders(&s).is_empty())
        .unwrap_or(false)
}

/// 会话在活动区还是归档区。
pub(crate) fn store_for<'a>(inner: &'a Inner, sid: &str) -> Option<(&'a SessionStore, bool)> {
    if inner.sessions.exists(sid) {
        Some((&inner.sessions, false))
    } else if inner.archive.exists(sid) {
        Some((&inner.archive, true))
    } else {
        None
    }
}

/// 导出包标签的上限（字数）。
pub const EXPORT_LABEL_MAX_CHARS: usize = 80;

#[uniffi::export(async_runtime = "tokio")]
impl SoulEngine {
    /// 导出到缓存目录（App 经 SAF 复制到用户选的位置后删掉）。命中密钥就中止，`blocked` 列出位置。
    ///
    /// FFI 17：可以带一个标签，和每个文件的 sha256 一起写进包里最后的 `manifest.json`。
    /// 外面看到的是 `exportBundle(label: String? = null)`，Kotlin / Swift 原来不带参数的调用照样能编；
    /// Rust 里方法另起名字、用 `name` 改回 `export_bundle`，好让 Rust 侧原来的 `export_bundle()` 也不用改（见下面）。
    #[uniffi::method(name = "export_bundle", default(label = None))]
    pub async fn export_bundle_labeled(&self, label: Option<String>) -> Result<ExportReport, SoulError> {
        self.inner.alive()?;
        let label = match label.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(l) if l.chars().count() > EXPORT_LABEL_MAX_CHARS || l.chars().any(char::is_control) => {
                return Err(SoulError::invalid(
                    "INVALID_INPUT",
                    "label",
                    format!("标签不超过 {EXPORT_LABEL_MAX_CHARS} 个字，不能有换行等控制字符"),
                ));
            }
            Some(l) => Some(l.to_string()),
        };
        let meta = soul_core::export::ExportMeta { label, app_version: self.inner.config.app_version.clone() };
        let inner: Arc<Inner> = self.inner.clone();
        let task = self.inner.rt().spawn_blocking(move || {
            let keys = inner.llm.vault.reveal_all(); // Zeroizing：出了这个作用域就清零
            let secrets: Vec<Secret<'_>> = keys.iter().map(|k| Secret(k.as_str())).collect();
            soul_core::export::export_with(&inner.paths, &secrets, chrono::Local::now(), &meta)
        });
        let r = task.await.map_err(|e| SoulError::internal(format!("导出任务异常结束：{e}")))?.map_err(io_err)?;
        Ok(ExportReport {
            path: r.path.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            files: r.files,
            bytes: r.bytes,
            excluded: r.excluded,
            blocked: r.blocked.into_iter().map(|b| SecretFinding { location: b.location, kind: b.kind }).collect(),
            manifest_sha256: r.manifest_sha256,
        })
    }
}

impl SoulEngine {
    /// 不带标签导出：Rust 侧的写法，等于 `export_bundle_labeled(None)`（对外只有一个 `exportBundle`）。
    pub async fn export_bundle(&self) -> Result<ExportReport, SoulError> {
        self.export_bundle_labeled(None).await
    }
}

#[uniffi::export]
impl SoulEngine {
    pub fn archive_session(&self, session_id: String) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        while_idle(&self.inner, &session_id, || {
            move_session(&self.inner.sessions, &self.inner.archive, &session_id).map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => SoulError::NotFound { what: format!("会话 {session_id}") },
                _ => io_err(e),
            })
        })?;
        lock(&self.inner.pending_cache).take();
        Ok(())
    }

    pub fn restore_session(&self, session_id: String) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        move_session(&self.inner.archive, &self.inner.sessions, &session_id).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => SoulError::NotFound { what: format!("归档里的会话 {session_id}") },
            _ => io_err(e),
        })?;
        lock(&self.inner.pending_cache).take();
        Ok(())
    }

    /// 删除（活动区或归档区都行）。必须把会话 id 再确认一遍；回合进行中返回 Busy。
    pub fn delete_session(&self, session_id: String, confirm: DeleteConfirm) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        if confirm.session_id.trim() != session_id {
            return Err(SoulError::invalid("CONFIRM_MISMATCH", "confirm", "确认的会话 id 对不上，没有删除"));
        }
        while_idle(&self.inner, &session_id, || {
            let Some((store, _)) = store_for(&self.inner, &session_id) else {
                return Err(SoulError::NotFound { what: format!("会话 {session_id}") });
            };
            delete_session(store, &session_id).map_err(io_err)
        })?;
        lock(&self.inner.samples).remove(&session_id);
        lock(&self.inner.pending_cache).take();
        Ok(())
    }

    pub fn onboarding_defaults(&self) -> OnboardingAnswers {
        // 账本名不预填：留空就是中性的「记忆账本」
        OnboardingAnswers { assistant_name: "小墨".into(), user_call: "你".into(), ledger_name: None }
    }

    /// 首启向导做完：填自我层的占位符，记 `onboardingDone`，有账本名就记下展示名。
    pub fn complete_onboarding(&self, answers: OnboardingAnswers) -> Result<BootstrapReport, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        let name = answers.assistant_name.trim();
        let call = answers.user_call.trim();
        if name.is_empty() || call.is_empty() || name.chars().count() > 40 || call.chars().count() > 40 {
            return Err(SoulError::invalid("INVALID_INPUT", "answers", "名字和称呼都要填，各不超过 40 字"));
        }
        // 先校验账本名，不合规就整个不做（不留半截状态）
        let ledger_name = match answers.ledger_name.as_deref() {
            Some(raw) => crate::appcfg::clean_ledger_name(raw)?,
            None => None,
        };
        let path = self.inner.paths.hub().join("SELF.src.md");
        if let Ok(text) = fs::read_to_string(&path) {
            let (filled, n) = soul_core::placeholder::fill(&text, &[("{助手名称}", name), ("{用户称呼}", call)]);
            if n > 0 {
                soul_core::fsx::atomic_write(&path, filled.as_bytes()).map_err(io_err)?;
            }
        }
        crate::appcfg::update(&self.inner, |app| {
            app["onboardingDone"] = json!(true);
            app["onboardingAt"] = json!(soul_core::clock::now_local_iso());
            if ledger_name.is_some() {
                crate::appcfg::put_ledger_name(app, ledger_name.as_deref());
            }
        })?;
        // SELF.md 跟着重装配（超预算时只记日志，体检会报）；下一个回合就用新的自我层，不用重启
        if let Err(e) = soul_core::echo::self_asm::assemble(&self.inner.paths) {
            log::warn!("首启后装配 SELF 失败：{e}");
        }
        self.inner.refresh_persona();
        Ok(self.bootstrap_report())
    }
}
