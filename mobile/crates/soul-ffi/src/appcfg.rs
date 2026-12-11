//! 手机端自己的界面设置：`config/app.json`（首启标记、自主设置、账本展示名）。
//!
//! - `config/` 永不出包，这里的东西只在这台手机上生效。
//! - 读-改-写在进程里串行（自主设置、首启、改账本名可能同时发生），写用原子替换。
//! - **账本展示名只是给人看的叫法。** 电脑端 2.1.0 没有可配置的账本名，《墨》写死在文件名
//!   （`02-墨.jsonl`）、门牌（`墨:<行号>`）和体检项 id（`mo`）里；这些是协议，手机端照旧，
//!   改展示名不碰它们，所以门牌解析、哈希链、导入导出和电脑端互通都不受影响。

use std::fs;
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::engine::{Inner, SoulEngine};
use crate::error::SoulError;

/// 账本的默认展示名（中性，不叫《墨》）。
pub const DEFAULT_LEDGER_NAME: &str = "记忆账本";
/// 展示名最多几个字。
pub const MAX_LEDGER_NAME_CHARS: usize = 20;

static LOCK: Mutex<()> = Mutex::new(());

fn io_err(e: impl std::fmt::Display) -> SoulError {
    SoulError::Io { detail: e.to_string() }
}

/// 读 `config/app.json`；没有或坏了当作空对象。
pub(crate) fn read(inner: &Inner) -> Value {
    fs::read(inner.paths.config().join("app.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| json!({}))
}

/// 读-改-写 `config/app.json`：进程里串行，原子替换。
pub(crate) fn update(inner: &Inner, f: impl FnOnce(&mut Value)) -> Result<(), SoulError> {
    let _guard = LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut v = read(inner);
    if !v.is_object() {
        v = json!({});
    }
    f(&mut v);
    fs::create_dir_all(inner.paths.config()).map_err(io_err)?;
    let bytes = serde_json::to_string_pretty(&v).map_err(io_err)?;
    soul_core::fsx::atomic_write(&inner.paths.config().join("app.json"), bytes.as_bytes()).map_err(io_err)
}

/// 校验展示名：去掉首尾空白；空表示回到默认（返回 None）；最多 20 个字，不能有换行和控制字符。
pub fn clean_ledger_name(raw: &str) -> Result<Option<String>, SoulError> {
    let s = raw.trim();
    if s.is_empty() {
        return Ok(None);
    }
    if s.chars().count() > MAX_LEDGER_NAME_CHARS || s.chars().any(char::is_control) {
        return Err(SoulError::invalid(
            "INVALID_INPUT",
            "ledgerName",
            format!("账本名称最多 {MAX_LEDGER_NAME_CHARS} 个字，不能有换行"),
        ));
    }
    Ok(Some(s.to_string()))
}

/// 当前生效的账本展示名：用户起过就用它，没起过（或存的值不合规）就是「记忆账本」。
pub(crate) fn ledger_name(inner: &Inner) -> String {
    read(inner)["ledgerName"]
        .as_str()
        .and_then(|s| clean_ledger_name(s).ok().flatten())
        .unwrap_or_else(|| DEFAULT_LEDGER_NAME.to_string())
}

/// 把展示名写进（或移出）一份 app.json。
pub(crate) fn put_ledger_name(v: &mut Value, name: Option<&str>) {
    match name {
        Some(n) => v["ledgerName"] = json!(n),
        None => {
            if let Some(o) = v.as_object_mut() {
                o.remove("ledgerName");
            }
        }
    }
}

#[uniffi::export]
impl SoulEngine {
    /// 账本在界面上的名字（展示名）。没起过名字时是「记忆账本」。
    pub fn ledger_name(&self) -> String {
        ledger_name(&self.inner)
    }

    /// 改账本的展示名；传空串回到默认。返回生效的名字。
    /// 只改界面上的叫法：底层目录 `ledger/02-墨/`、门牌 `墨:<行号>`、体检项 id `mo` 都不变（与电脑端 2.1.0 互通）。
    pub fn set_ledger_name(&self, name: String) -> Result<String, SoulError> {
        self.inner.writable()?;
        let clean = clean_ledger_name(&name)?;
        update(&self.inner, |v| put_ledger_name(v, clean.as_deref()))?;
        self.inner.refresh_persona();
        Ok(ledger_name(&self.inner))
    }
}
