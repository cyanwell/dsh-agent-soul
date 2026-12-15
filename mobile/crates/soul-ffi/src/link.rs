//! 连接电脑（FFI 13）：局域网配对与「电脑上的灵魂」。契约见 `UI-CONTRACT.md` §1.13。
//!
//! - 传输：`soul_llm::link`（[`DesktopLink`] trait；这一期只有局域网 [`LanLink`]，`Remote` 占位报错）。
//! - 凭证：只进密钥柜（Keystore 加密后存 `secrets.bin` 的 `link:desktop` 槽位，槽位名带冒号，不会和供应商 id 撞），
//!   不落明文、不进日志和错误文本、不返回给界面；导出扫描本来就会拿密钥柜里的全部明文比对，凭证也在其中。
//! - 本地记录：`config/link.json` 只记地址、设备 id 和名字、配对时间、是否要重配，不含凭证。

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use soul_llm::link::{DesktopLink, LanLink, LinkError, parse_lan_address};
use zeroize::Zeroizing;

use crate::engine::{Inner, SoulEngine};
use crate::error::SoulError;

/// 凭证在密钥柜里的槽位。
const SLOT: &str = "link:desktop";

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkKind {
    Lan,
    /// FFI 18 起是远程灵魂的 ACP 通道，只给 `remote_connect` 用；本节的 `link_*` 传它仍报 `LINK_REMOTE_NOT_IMPLEMENTED`。
    Remote,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LinkTarget {
    pub kind: LinkKind,
    /// `IP:端口`，IPv6 写成 `[地址]:端口`。`Remote` 时不用（传空串）。
    pub address: String,
    /// `Remote` 用（FFI 18）：`ws://IP:端口/api/acp/ws` 或 `wss://主机名/api/acp/ws`。
    #[uniffi(default = None)]
    pub url: Option<String>,
    /// `wss` 时可选的证书钉（SPKI 的 SHA-256，base64）；`ws` 时必须为空。
    #[uniffi(default = None)]
    pub pin: Option<String>,
}

impl LinkTarget {
    /// 局域网配对用的目标。
    pub fn lan(address: impl Into<String>) -> Self {
        Self { kind: LinkKind::Lan, address: address.into(), url: None, pin: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LinkStatus {
    pub paired: bool,
    pub kind: Option<LinkKind>,
    pub address: Option<String>,
    pub device_id: Option<String>,
    pub device_label: Option<String>,
    pub paired_at: Option<String>,
    /// 电脑端撤销了这台设备、或凭证解不开：要重新配对。
    pub needs_repair: bool,
    /// 局域网通道是明文 http：界面必须提示。
    pub plaintext: bool,
    pub last_ok_at: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LinkCheck {
    pub reachable: bool,
    pub service: Option<String>,
    /// 电脑端当下认不认这个凭证。
    pub paired: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LinkItem {
    pub seq: u64,
    pub t: u64,
    /// `user` / `assistant` / `error`。
    pub kind: String,
    pub text: String,
    pub truncated: bool,
    pub mine: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LinkRecent {
    pub session: Option<String>,
    pub items: Vec<LinkItem>,
    pub has_more: bool,
    pub truncated_head: bool,
    pub hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LinkSendResult {
    pub stored: bool,
    pub turned: bool,
    /// `started` / `queued`。
    pub turn: Option<String>,
    pub seq: Option<u64>,
    pub session: Option<String>,
    pub pending: Option<u32>,
    pub hint: Option<String>,
}

/// `config/link.json`（不含凭证）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinkFile {
    kind: Option<LinkKind>,
    address: Option<String>,
    device_id: Option<String>,
    device_label: Option<String>,
    paired_at: Option<String>,
    #[serde(default)]
    needs_repair: bool,
    /// 远程灵魂最近一次连上的地址和鉴权方式（FFI 18，不含凭证）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    remote: Option<RemoteFile>,
    /// 远程定时同步的间隔（秒，FFI 20 E，`setRemoteSyncInterval` 写）：放顶层，连之前就能设，`remoteForget` 也不丢。
    /// 没写时看旧位置 `remote.syncIntervalSecs`（§1.19 D）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    remote_sync_interval_secs: Option<u32>,
    /// 不认识的键（以后的版本加的）：原样留着，写回时不丢。
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
}

/// `config/link.json` 里的远程灵魂地址（不含凭证）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RemoteFile {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<String>,
    pub header: String,
    pub prefix: String,
    pub source: String,
    /// 旧位置的定时同步间隔（秒，§1.19 D）。FFI 20 起改放顶层 `remoteSyncIntervalSecs`：只读不写，
    /// 下次 `save_remote` 时挪到顶层。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_interval_secs: Option<u32>,
}

/// 只在内存里的运行态。
#[derive(Debug, Default)]
pub(crate) struct LinkRuntime {
    last_ok_at: Option<String>,
    last_error: Option<String>,
    /// 只读模式下写不了 link.json，「要重配」先记在内存里。
    needs_repair: bool,
}

fn file(inner: &Inner) -> PathBuf {
    inner.paths.config().join("link.json")
}

fn load(inner: &Inner) -> LinkFile {
    std::fs::read(file(inner)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(inner: &Inner, f: &LinkFile) -> Result<(), SoulError> {
    let mut bytes = serde_json::to_vec_pretty(f).map_err(|e| SoulError::internal(e.to_string()))?;
    bytes.push(b'\n');
    let path = file(inner);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    soul_core::fsx::atomic_write(&path, &bytes)?;
    Ok(())
}

fn rt(inner: &Inner) -> std::sync::MutexGuard<'_, LinkRuntime> {
    inner.link_rt.lock().unwrap_or_else(|p| p.into_inner())
}

fn now_iso() -> String {
    soul_core::clock::now_local_iso()
}

pub(crate) fn map_err(e: LinkError) -> SoulError {
    match e {
        LinkError::Invalid { code, field, detail } => SoulError::invalid(code, field, detail),
        LinkError::Gate { code, detail } => SoulError::Gate { code: code.into(), detail },
        LinkError::Http { status, detail } => SoulError::Http { status, detail },
        LinkError::Transport(e) => e.into(),
    }
}

fn remote_not_implemented() -> SoulError {
    SoulError::invalid("LINK_REMOTE_NOT_IMPLEMENTED", "kind", "远程连接（中继 / 隧道）还没做，这一期只支持局域网")
}

/// 按记下的地址建传输。没配对报 `LINK_NOT_PAIRED`；选了远程报未实现。
fn transport(inner: &Inner, f: &LinkFile) -> Result<Box<dyn DesktopLink>, SoulError> {
    let (Some(kind), Some(addr)) = (f.kind, f.address.as_deref()) else {
        return Err(SoulError::NotConfigured { code: "LINK_NOT_PAIRED".into(), detail: "还没有连接电脑：先在「连接电脑」里配对".into() });
    };
    match kind {
        LinkKind::Remote => Err(remote_not_implemented()),
        LinkKind::Lan => {
            let sa = parse_lan_address(addr, inner.config.debug_tools).map_err(map_err)?;
            Ok(Box::new(LanLink::new(sa)?))
        }
    }
}

/// 已经配过对（远程灵魂的 `device-token` 来源要先配对）。
pub(crate) fn is_paired(inner: &Inner) -> bool {
    let f = load(inner);
    f.kind.is_some() && f.address.is_some()
}

/// 记下的远程灵魂地址。
pub(crate) fn remote_saved(inner: &Inner) -> Option<RemoteFile> {
    load(inner).remote
}

/// 记下远程灵魂的地址和鉴权方式（不含凭证）。
pub(crate) fn save_remote(inner: &Inner, r: RemoteFile) -> Result<(), SoulError> {
    let mut f = load(inner);
    // 旧位置的同步间隔挪到顶层（顶层已经有就以顶层为准）
    let legacy = f.remote.as_ref().and_then(|x| x.sync_interval_secs);
    if f.remote.as_ref() == Some(&r) && legacy.is_none() {
        return Ok(());
    }
    if f.remote_sync_interval_secs.is_none() {
        f.remote_sync_interval_secs = legacy;
    }
    f.remote = Some(RemoteFile { sync_interval_secs: None, ..r });
    save(inner, &f)
}

/// 远程定时同步的间隔（秒）：顶层 `remoteSyncIntervalSecs`，没有就看旧位置 `remote.syncIntervalSecs`；都没写为 None。
pub(crate) fn sync_interval_secs(inner: &Inner) -> Option<u32> {
    let f = load(inner);
    f.remote_sync_interval_secs.or_else(|| f.remote.and_then(|r| r.sync_interval_secs))
}

/// 写远程定时同步的间隔（`setRemoteSyncInterval`，值已经校验过）。旧位置的一并清掉，只留一处；别的键不动。
pub(crate) fn save_sync_interval(inner: &Inner, secs: u32) -> Result<(), SoulError> {
    let mut f = load(inner);
    f.remote_sync_interval_secs = Some(secs);
    if let Some(r) = f.remote.as_mut() {
        r.sync_interval_secs = None;
    }
    save(inner, &f)
}

/// 忘掉记下的远程灵魂地址（`remote_disconnect(forget = true)`）。没记过就什么都不做。
pub(crate) fn forget_remote(inner: &Inner) -> Result<(), SoulError> {
    let mut f = load(inner);
    let Some(old) = f.remote.take() else { return Ok(()) };
    // 同步间隔不跟着地址忘掉：旧位置的挪到顶层
    if f.remote_sync_interval_secs.is_none() {
        f.remote_sync_interval_secs = old.sync_interval_secs;
    }
    save(inner, &f)
}

/// 取凭证。槽位没有或解不开 → 记成「要重配」。
pub(crate) fn token(inner: &Inner) -> Result<Zeroizing<String>, SoulError> {
    match inner.llm.vault.reveal_slot(SLOT) {
        Ok(Some(t)) if !t.is_empty() => Ok(t),
        Ok(_) => {
            rt(inner).needs_repair = true;
            Err(SoulError::Gate { code: "LINK_UNPAIRED".into(), detail: "本地没有设备凭证，请重新配对".into() })
        }
        Err(e) => {
            rt(inner).needs_repair = true;
            Err(e.into())
        }
    }
}

/// 已配对的传输和凭证（记忆同步复用）：没配对报 `LINK_NOT_PAIRED`，凭证没有或解不开报 `LINK_UNPAIRED`。
pub(crate) fn connect(inner: &Inner) -> Result<(Box<dyn DesktopLink>, Zeroizing<String>), SoulError> {
    let f = load(inner);
    let link = transport(inner, &f)?;
    Ok((link, token(inner)?))
}

/// 记一次结果：成功记时间；失败记原因；被电脑端撤销就标「要重配」（能写盘就顺手落盘）。
pub(crate) fn note<T>(inner: &Inner, r: &Result<T, SoulError>) {
    let mut s = rt(inner);
    match r {
        Ok(_) => {
            s.last_ok_at = Some(now_iso());
            s.last_error = None;
        }
        Err(e) => {
            s.last_error = Some(e.to_string());
            if matches!(e, SoulError::Gate { code, .. } if code == "LINK_UNPAIRED") {
                s.needs_repair = true;
                drop(s);
                if inner.writable().is_ok() {
                    let mut f = load(inner);
                    if f.kind.is_some() && !f.needs_repair {
                        f.needs_repair = true;
                        let _ = save(inner, &f);
                    }
                }
            }
        }
    }
}

fn status_of(inner: &Inner) -> LinkStatus {
    let f = load(inner);
    let s = rt(inner);
    let paired = f.kind.is_some() && f.address.is_some();
    LinkStatus {
        paired,
        kind: f.kind,
        plaintext: matches!(f.kind, Some(LinkKind::Lan)),
        address: f.address,
        device_id: f.device_id,
        device_label: f.device_label,
        paired_at: f.paired_at,
        needs_repair: paired && (f.needs_repair || s.needs_repair),
        last_ok_at: s.last_ok_at.clone(),
        last_error: s.last_error.clone(),
    }
}

#[uniffi::export]
impl SoulEngine {
    /// 本地记录的配对状态（不联网）。
    pub fn link_status(&self) -> LinkStatus {
        status_of(&self.inner)
    }

    /// 取消配对：删掉密钥柜里的凭证和 `config/link.json`。电脑端那台设备的记录不会自动撤销。
    /// FFI 18 起一并清掉远程灵魂的专用凭证和地址，并断开远程连接。
    pub fn link_unpair(&self) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        self.inner.remote.disconnect();
        self.inner.llm.vault.remove(SLOT)?;
        self.inner.llm.vault.remove(crate::remote::ACP_SLOT)?;
        match std::fs::remove_file(file(&self.inner)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        *rt(&self.inner) = LinkRuntime::default();
        Ok(())
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SoulEngine {
    /// 配对：用电脑上显示的 6 位码换设备凭证。成功后凭证进密钥柜，地址等记进 `config/link.json`；已有的配对被替换。
    pub async fn link_pair(&self, target: LinkTarget, code: String) -> Result<LinkStatus, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        if target.kind == LinkKind::Remote {
            return Err(remote_not_implemented());
        }
        let sa = parse_lan_address(&target.address, self.inner.config.debug_tools).map_err(map_err)?;
        let inner: Arc<Inner> = self.inner.clone();
        let label = format!("AgentSoul 手机 · {}", inner.config.device_model);
        let r = self
            .inner
            .run_cancellable(move |cancel| async move {
                let link = LanLink::new(sa)?;
                let paired = link.pair(&code, &label, &cancel).await.map_err(map_err)?;
                // 先存凭证（密钥柜），再写地址：写地址失败时凭证留着也无害，下次配对会覆盖
                inner.llm.vault.store(SLOT, &paired.token)?;
                save(
                    &inner,
                    &LinkFile {
                        kind: Some(LinkKind::Lan),
                        address: Some(sa.to_string()),
                        device_id: paired.device_id,
                        device_label: paired.device_label,
                        paired_at: Some(now_iso()),
                        needs_repair: false,
                        // 重新配对不丢远程灵魂的地址、同步间隔和不认识的键
                        ..load(&inner)
                    },
                )?;
                *rt(&inner) = LinkRuntime::default();
                Ok(())
            })
            .await;
        note(&self.inner, &r);
        r.map(|_| status_of(&self.inner))
    }

    /// 访问一次电脑端 `/api/status`。连不上不抛，`reachable = false`。
    pub async fn link_check(&self) -> Result<LinkCheck, SoulError> {
        self.inner.alive()?;
        let f = load(&self.inner);
        let link = transport(&self.inner, &f)?;
        let tok = token(&self.inner).ok();
        let r = self
            .inner
            .run_cancellable(move |cancel| async move {
                match link.health(tok.as_deref().map(|s| s.as_str()), &cancel).await {
                    Ok(h) => Ok(LinkCheck { reachable: true, service: h.service, paired: h.paired }),
                    Err(LinkError::Transport(_)) => Ok(LinkCheck { reachable: false, service: None, paired: false }),
                    Err(e) => Err(map_err(e)),
                }
            })
            .await;
        if let Ok(c) = &r
            && c.reachable
            && !c.paired
        {
            // 连得上、但电脑端不认这个凭证了：等同被撤销
            let unpaired: Result<(), SoulError> = Err(SoulError::Gate { code: "LINK_UNPAIRED".into(), detail: "电脑端不认这台设备了".into() });
            note(&self.inner, &unpaired);
        } else {
            note(&self.inner, &r);
        }
        r
    }

    /// 读电脑上当前会话的最近消息。
    pub async fn link_recent(&self, after: Option<u64>, before: Option<u64>, limit: u32) -> Result<LinkRecent, SoulError> {
        self.inner.alive()?;
        let f = load(&self.inner);
        let link = transport(&self.inner, &f)?;
        let tok = token(&self.inner)?;
        let r = self
            .inner
            .run_cancellable(move |cancel| async move {
                let v = link.recent(&tok, after, before, limit, &cancel).await.map_err(map_err)?;
                let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string);
                let items = v
                    .get("items")
                    .and_then(|x| x.as_array())
                    .map(|a| {
                        a.iter()
                            .map(|it| LinkItem {
                                seq: it.get("seq").and_then(|x| x.as_u64()).unwrap_or(0),
                                t: it.get("t").and_then(|x| x.as_u64()).unwrap_or(0),
                                kind: it.get("type").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                                text: it.get("text").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                                truncated: it.get("truncated").and_then(|x| x.as_bool()).unwrap_or(false),
                                mine: it.get("mine").and_then(|x| x.as_bool()).unwrap_or(false),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                Ok(LinkRecent {
                    session: s("session"),
                    items,
                    has_more: v.get("hasMore").and_then(|x| x.as_bool()).unwrap_or(false),
                    truncated_head: v.pointer("/tail/truncatedHead").and_then(|x| x.as_bool()).unwrap_or(false),
                    hint: s("hint"),
                })
            })
            .await;
        note(&self.inner, &r);
        r
    }

    /// 往电脑上的当前会话发一条消息（会叫醒电脑上的灵魂）。发出后结果不明（`Network(AfterSend)`）不要自动重发。
    pub async fn link_send(&self, text: String) -> Result<LinkSendResult, SoulError> {
        self.inner.alive()?;
        let f = load(&self.inner);
        let link = transport(&self.inner, &f)?;
        let tok = token(&self.inner)?;
        let r = self
            .inner
            .run_cancellable(move |cancel| async move {
                let v = link.send(&tok, &text, &cancel).await.map_err(map_err)?;
                let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string);
                Ok(LinkSendResult {
                    stored: v.get("stored").and_then(|x| x.as_bool()).unwrap_or(false),
                    turned: v.get("turned").and_then(|x| x.as_bool()).unwrap_or(false),
                    turn: s("turn"),
                    seq: v.get("seq").and_then(|x| x.as_u64()),
                    session: s("session"),
                    pending: v.get("pending").and_then(|x| x.as_u64()).map(|n| n.min(u32::MAX as u64) as u32),
                    hint: s("hint"),
                })
            })
            .await;
        note(&self.inner, &r);
        r
    }
}
