//! 连接电脑（FFI 13）：局域网配对与「电脑上的灵魂」。契约见 `UI-CONTRACT.md` §1.13。
//!
//! - 传输：`soul_llm::link`（[`DesktopLink`] trait；这一期只有局域网 [`LanLink`]，`Remote` 占位报错）。
//! - 凭证：只进密钥柜（Keystore 加密后存 `secrets.bin` 的 `link:desktop` 槽位，槽位名带冒号，不会和供应商 id 撞），
//!   不落明文、不进日志和错误文本、不返回给界面；导出扫描本来就会拿密钥柜里的全部明文比对，凭证也在其中。
//! - 本地记录：`config/link.json` 只记地址、设备 id 和名字、配对时间、是否要重配，不含凭证。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use soul_core::agent::{FederatedHit, RemoteRecallProvider};
use soul_core::paths::Paths;
use soul_llm::link::{
    DesktopLink, FEDERATED_RECALL_TIMEOUT, HttpsLink, LanLink, LinkError, check_pair_code, normalize_federated_base_url, parse_lan_address,
    automatic_memory_recall_until, remote_memory_recall_until, remote_pointer_open,
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::echo_ffi::{EchoOpenKind, EchoOpened, EchoSegment};
use crate::engine::{Inner, SoulEngine};
use crate::error::SoulError;
use crate::providers::Llm;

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

/// v4.3 联邦记忆单条命中（FFI 19：来自电脑主库的只读引用）。
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FederatedRecallHit {
    pub ptr: String,
    pub snippet: String,
    pub score: f64,
    pub source: String,
    pub channels: Vec<String>,
    pub t: Option<String>,
    /// 来源标注：固定 `"pc"`（电脑主库）。
    pub origin: String,
}

/// v4.3 联邦记忆召回结果（FFI 19）。
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FederatedRecallResult {
    pub online: bool,
    /// `"pc"` 或 `"offline"`。
    pub authority: String,
    pub mode: String,
    pub items: Vec<FederatedRecallHit>,
    pub ms: u64,
    pub note: Option<String>,
}

/// v4.3 配对 QR 载荷解析结果（FFI 19，对齐 PC 端 `/api/chat/pair-code` 返回的 `qrPayload`）。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PairingQrInfo {
    pub version: u32,
    pub code: String,
    pub urls: Vec<String>,
    /// 从 `urls` 中自动提取的首个局域网 `IP:端口`（若有）。
    pub lan_address: Option<String>,
    /// 从 `urls` 中自动提取的首个公网/隧道 `https://` 或 `wss://` 地址（若有）。
    pub remote_url: Option<String>,
    pub ws_path: String,
    pub recall_path: String,
    pub memsync_path: String,
    pub sync_role: String,
    pub expires_at: Option<String>,
}

fn default_federated_recall() -> bool {
    true
}

/// `config/link.json`（不含凭证）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// v4.3：联网时是否启用联邦召回电脑主库（默认开启；未配对或离线自动静默独立）。
    #[serde(default = "default_federated_recall")]
    federated_recall: bool,
    /// v4.3：公网/隧道 HTTPS 基址（局域网不可达时自动回退；重新配对时不继承旧桌面地址）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tunnel_url: Option<String>,
    /// P0-18：当前配对凭据绑定的桌面实例标识（防跨桌面重配后凭据发往旧端点）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    desktop_id: Option<String>,
    /// P0-18：本次配对显式认证的 HTTP(S) 端点白名单集合（绝不隐式包含历史 ACP remote）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    paired_endpoints: Vec<String>,
}

impl Default for LinkFile {
    fn default() -> Self {
        Self {
            kind: None,
            address: None,
            device_id: None,
            device_label: None,
            paired_at: None,
            needs_repair: false,
            remote: None,
            federated_recall: default_federated_recall(),
            tunnel_url: None,
            desktop_id: None,
            paired_endpoints: Vec::new(),
        }
    }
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

/// 按记下的地址建传输。没配对报 `LINK_NOT_PAIRED`；`Remote` 支持公网/隧道 HTTPS 连接。
fn transport(inner: &Inner, f: &LinkFile) -> Result<Box<dyn DesktopLink>, SoulError> {
    let (Some(kind), Some(addr)) = (f.kind, f.address.as_deref()) else {
        return Err(SoulError::NotConfigured { code: "LINK_NOT_PAIRED".into(), detail: "还没有连接电脑：先在「连接电脑」里配对".into() });
    };
    match kind {
        LinkKind::Remote => {
            let link = HttpsLink::new(addr, inner.config.debug_tools).map_err(map_err)?;
            Ok(Box::new(link))
        }
        LinkKind::Lan => {
            let sa = parse_lan_address(addr, inner.config.debug_tools).map_err(map_err)?;
            Ok(Box::new(LanLink::new(sa)?))
        }
    }
}

/// 按优先级返回可用于联邦召回 / 远端开指针的 HTTP(S) 基址列表：
/// P0-18 硬约束：仅使用当前配对显式认证的端点集合（`paired_endpoints`，兼容老配置仅读 `address` 与 `tunnel_url`），
/// **绝不**把历史 ACP `remote` 当作当前桌面 HTTP token 的备用目的地！
fn federated_endpoints_from(f: &LinkFile, allow_loopback: bool) -> Vec<String> {
    if f.kind.is_none() || f.address.is_none() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut push_unique = |raw: &str| {
        if let Ok(base) = normalize_federated_base_url(raw, allow_loopback)
            && !out.contains(&base)
        {
            out.push(base);
        }
    };
    if !f.paired_endpoints.is_empty() {
        for ep in &f.paired_endpoints {
            push_unique(ep);
        }
        return out;
    }
    if let Some(addr) = f.address.as_deref() {
        push_unique(addr);
    }
    if let Some(t) = f.tunnel_url.as_deref() {
        push_unique(t);
    }
    out
}

/// 注入 `soul-core::tools::ToolEnv` 的联邦召回提供者（读取 `config/link.json` 与 Keystore 凭证，全链路共享单次 1500ms 绝对截止时间，离线零开销）。
pub(crate) struct LinkRemoteRecallProvider {
    paths: Paths,
    llm: Arc<Llm>,
    debug_tools: bool,
}

impl LinkRemoteRecallProvider {
    pub(crate) fn new(paths: Paths, llm: Arc<Llm>, debug_tools: bool) -> Self {
        Self { paths, llm, debug_tools }
    }

    fn load_file(&self) -> LinkFile {
        std::fs::read(self.paths.config().join("link.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
}

impl RemoteRecallProvider for LinkRemoteRecallProvider {
    fn is_enabled(&self) -> bool {
        let f = self.load_file();
        f.federated_recall && !f.needs_repair && !federated_endpoints_from(&f, self.debug_tools).is_empty()
    }

    fn recall<'a>(&'a self, query: &'a str, limit: usize, cancel: &'a CancellationToken) -> BoxFuture<'a, Vec<FederatedHit>> {
        let query = query.to_string();
        Box::pin(async move {
            let f = self.load_file();
            if !f.federated_recall || f.needs_repair {
                return Vec::new();
            }
            let bases = federated_endpoints_from(&f, self.debug_tools);
            if bases.is_empty() {
                return Vec::new();
            }
            let Ok(Some(tok)) = self.llm.vault.reveal_slot(SLOT) else {
                return Vec::new();
            };
            if tok.is_empty() {
                return Vec::new();
            }
            // P1-20: 单次绝对截止时间覆盖全部候选端点，避免多端点叠加超过 1500ms
            let deadline = Instant::now() + FEDERATED_RECALL_TIMEOUT;
            for base in bases {
                if Instant::now() >= deadline {
                    break;
                }
                if let Some(resp) = automatic_memory_recall_until(&base, &tok, &query, limit.clamp(1, 20) as u32, deadline, cancel).await {
                    return resp
                        .items
                        .into_iter()
                        .map(|it| FederatedHit {
                            needs_review: it.needs_review,
                            ptr: it.ptr,
                            snippet: it.snippet,
                            score: it.normalized_score.unwrap_or(it.score),
                            raw_score: it.raw_score,
                            normalized_score: it.normalized_score,
                            source: it.source,
                            channels: it.channels,
                            t: it.t,
                            origin: if it.attributed_to.is_empty() { "pc".into() } else { it.attributed_to },
                        })
                        .collect();
                }
            }
            Vec::new()
        })
    }
}

fn parse_qr_payload_inner(raw: &str, allow_loopback: bool) -> Result<PairingQrInfo, SoulError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SoulError::invalid("INVALID_INPUT", "payload", "配对二维码内容不能为空"));
    }
    let json_text = if let Some(rest) = trimmed.strip_prefix("agentsoul://pair") {
        let q = rest.split_once('?').map(|(_, q)| q).unwrap_or("");
        let mut found = None;
        for pair in q.split('&') {
            if let Some((k, v)) = pair.split_once('=')
                && matches!(k, "data" | "payload" | "qr")
            {
                found = Some(percent_decode_utf8(v));
                break;
            }
        }
        found.unwrap_or_else(|| trimmed.to_string())
    } else {
        trimmed.to_string()
    };

    let v: serde_json::Value = serde_json::from_str(&json_text)
        .map_err(|_| SoulError::invalid("INVALID_QR_PAYLOAD", "payload", "无法解析配对二维码 JSON，请确认复制了完整的配对信息"))?;
    let obj = v.as_object().ok_or_else(|| SoulError::invalid("INVALID_QR_PAYLOAD", "payload", "配对信息必须是 JSON 对象"))?;
    let version = obj.get("v").and_then(|x| x.as_u64()).unwrap_or(1) as u32;
    let raw_code = obj.get("code").and_then(|x| x.as_str()).unwrap_or("");
    let code = check_pair_code(raw_code).map_err(map_err)?;
    let urls: Vec<String> = obj
        .get("urls")
        .and_then(|x| x.as_array())
        .map(|arr| arr.iter().filter_map(|u| u.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();

    let mut lan_address: Option<String> = None;
    let mut remote_url: Option<String> = None;
    for u in &urls {
        let stripped = u.trim().trim_end_matches('/');
        if stripped.starts_with("https://") || stripped.starts_with("wss://") {
            if remote_url.is_none() && normalize_federated_base_url(stripped, allow_loopback).is_ok() {
                remote_url = Some(stripped.to_string());
            }
            continue;
        }
        let candidate = stripped.strip_prefix("http://").or_else(|| stripped.strip_prefix("ws://")).unwrap_or(stripped);
        let host_port = candidate.split('/').next().unwrap_or(candidate);
        if lan_address.is_none()
            && let Ok(sa) = parse_lan_address(host_port, allow_loopback)
        {
            lan_address = Some(sa.to_string());
        }
    }

    Ok(PairingQrInfo {
        version,
        code,
        urls,
        lan_address,
        remote_url,
        ws_path: obj.get("wsPath").and_then(|x| x.as_str()).unwrap_or("/api/acp/ws").to_string(),
        recall_path: obj.get("recallPath").and_then(|x| x.as_str()).unwrap_or("/api/memory/recall").to_string(),
        memsync_path: obj.get("memsyncPath").and_then(|x| x.as_str()).unwrap_or("/api/memory").to_string(),
        sync_role: obj.get("syncRole").and_then(|x| x.as_str()).unwrap_or("pc-primary").to_string(),
        expires_at: obj.get("expiresAt").and_then(|x| x.as_str()).map(str::to_string),
    })
}

fn percent_decode_utf8(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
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
    if f.remote.as_ref() == Some(&r) {
        return Ok(());
    }
    f.remote = Some(r);
    save(inner, &f)
}

/// 忘掉记下的远程灵魂地址（`remote_disconnect(forget = true)`）。没记过就什么都不做。
pub(crate) fn forget_remote(inner: &Inner) -> Result<(), SoulError> {
    let mut f = load(inner);
    if f.remote.take().is_none() {
        return Ok(());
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

    /// FFI 19：解析电脑端 `/api/chat/pair-code` 生成的结构化 `qrPayload` JSON（支持纯 JSON 或 `agentsoul://pair?data=...`）。
    pub fn parse_pairing_qr(&self, payload: String) -> Result<PairingQrInfo, SoulError> {
        self.inner.alive()?;
        parse_qr_payload_inner(&payload, self.inner.config.debug_tools)
    }

    /// FFI 19：查询联网联邦记忆召回开关状态（默认开启；未配对或离线自动独立运行）。
    pub fn federated_recall_enabled(&self) -> bool {
        load(&self.inner).federated_recall
    }

    /// FFI 19：切换联网联邦记忆召回开关并持久化至 `config/link.json`。
    pub fn set_federated_recall_enabled(&self, enabled: bool) -> Result<bool, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        let mut f = load(&self.inner);
        f.federated_recall = enabled;
        save(&self.inner, &f)?;
        Ok(enabled)
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SoulEngine {
    /// 配对：用电脑上显示的 6 位码换设备凭证。成功后凭证进密钥柜，地址等记进 `config/link.json`；已有的配对被替换。
    /// FFI 19 起解禁远程隧道配对：当 `target.kind == Remote` 且提供 `target.url`（`https://` 或 `wss://`）时走加密 HTTPS 隧道配对。
    pub async fn link_pair(&self, target: LinkTarget, code: String) -> Result<LinkStatus, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        let inner: Arc<Inner> = self.inner.clone();
        let label = format!("AgentSoul 手机 · {}", inner.config.device_model);

        let r = if target.kind == LinkKind::Remote {
            let raw_url = target.url.as_deref().map(str::trim).filter(|s| !s.is_empty());
            let Some(url_str) = raw_url else {
                return Err(remote_not_implemented());
            };
            let https = HttpsLink::new(url_str, self.inner.config.debug_tools).map_err(map_err)?;
            let saved_base = https.base_url().to_string();
            self.inner
                .run_cancellable(move |cancel| async move {
                    let paired = https.pair(&code, &label, &cancel).await.map_err(map_err)?;
                    // P0-18: 重新配对立即断开旧远程会话并强制清除旧 remote 与旧 tunnel_url 回退端点，
                    // 新设备凭据仅绑定本次配对显式认证的端点集合。
                    inner.remote.disconnect();
                    inner.llm.vault.store(SLOT, &paired.token)?;
                    let prev = load(&inner);
                    let desktop_id = paired
                        .device_id
                        .as_deref()
                        .map(|did| format!("remote:{saved_base}#{did}"))
                        .or_else(|| Some(format!("remote:{saved_base}")));
                    save(
                        &inner,
                        &LinkFile {
                            kind: Some(LinkKind::Remote),
                            address: Some(saved_base.clone()),
                            device_id: paired.device_id,
                            device_label: paired.device_label,
                            paired_at: Some(now_iso()),
                            needs_repair: false,
                            remote: None,
                            federated_recall: prev.federated_recall,
                            tunnel_url: Some(saved_base.clone()),
                            desktop_id,
                            paired_endpoints: vec![saved_base],
                        },
                    )?;
                    *rt(&inner) = LinkRuntime::default();
                    Ok(())
                })
                .await
        } else {
            let sa = parse_lan_address(&target.address, self.inner.config.debug_tools).map_err(map_err)?;
            let lan_base = normalize_federated_base_url(&sa.to_string(), self.inner.config.debug_tools).map_err(map_err)?;
            let opt_tunnel = target
                .url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .and_then(|u| normalize_federated_base_url(u, self.inner.config.debug_tools).ok());
            self.inner
                .run_cancellable(move |cancel| async move {
                    let link = LanLink::new(sa)?;
                    let paired = link.pair(&code, &label, &cancel).await.map_err(map_err)?;
                    // P0-18: 重新配对立即断开旧远程会话、强制清除旧 remote 与旧 tunnel_url（绝不继承 prev.tunnel_url！），
                    // 仅将本次显式配对认证的端点记入 paired_endpoints。
                    inner.remote.disconnect();
                    // 先存凭证（密钥柜），再写地址：写地址失败时凭证留着也无害，下次配对会覆盖
                    inner.llm.vault.store(SLOT, &paired.token)?;
                    let prev = load(&inner);
                    let mut paired_endpoints = vec![lan_base.clone()];
                    if let Some(t) = opt_tunnel.as_ref()
                        && !paired_endpoints.contains(t)
                    {
                        paired_endpoints.push(t.clone());
                    }
                    let desktop_id = paired
                        .device_id
                        .as_deref()
                        .map(|did| format!("lan:{lan_base}#{did}"))
                        .or_else(|| Some(format!("lan:{lan_base}")));
                    save(
                        &inner,
                        &LinkFile {
                            kind: Some(LinkKind::Lan),
                            address: Some(sa.to_string()),
                            device_id: paired.device_id,
                            device_label: paired.device_label,
                            paired_at: Some(now_iso()),
                            needs_repair: false,
                            remote: None,
                            federated_recall: prev.federated_recall,
                            tunnel_url: opt_tunnel,
                            desktop_id,
                            paired_endpoints,
                        },
                    )?;
                    *rt(&inner) = LinkRuntime::default();
                    Ok(())
                })
                .await
        };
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

    /// Paired shared review. The app never receives credentials or local-only board entries.
    pub async fn pulse_review(&self, command: Option<String>) -> Result<String, SoulError> {
        self.inner.alive()?;
        let f = load(&self.inner);
        if f.needs_repair || federated_endpoints_from(&f, self.inner.config.debug_tools).is_empty() {
            return Err(SoulError::Gate { code: "LINK_UNPAIRED".into(), detail: "请先配对电脑".into() });
        }
        let link = transport(&self.inner, &f)?;
        let tok = token(&self.inner)?;
        let payload = match command {
            Some(raw) => {
                if raw.len() > 65536 {
                    return Err(SoulError::invalid("PULSE_SIZE", "command", "复核内容过长"));
                }
                let v: serde_json::Value = serde_json::from_str(&raw)
                    .map_err(|_| SoulError::invalid("PULSE_FORMAT", "command", "无法解析复核请求"))?;
                if !v.is_object() {
                    return Err(SoulError::invalid("PULSE_FORMAT", "command", "无效的复核请求"));
                }
                Some(v)
            }
            None => None,
        };
        self.inner.run_cancellable(move |cancel| async move {
            let value = tokio::time::timeout(std::time::Duration::from_secs(6), link.pulse_review(&tok, payload, &cancel))
                .await.map_err(|_| SoulError::Gate { code:"PULSE_TIMEOUT".into(), detail:"电脑复核超时，请刷新状态".into() })?
                .map_err(map_err)?;
            if value["schema"] != "echo-pulse/4.4" || !value["items"].is_array() {
                return Err(SoulError::Gate { code:"PULSE_VERSION".into(), detail:"需要电脑端 4.4 或更高版本".into() });
            }
            Ok(value.to_string())
        }).await
    }

    /// FFI 19：联网联邦召回电脑主库记忆（`POST /api/memory/recall`，1500ms 硬超时，局域网优先→隧道回退）。
    /// 未配对或离线不抛错，优雅返回 `online = false, authority = "offline", items = []`，保证离线 100% 独立。
    pub async fn remote_echo_recall(&self, query: String, limit: u32) -> Result<FederatedRecallResult, SoulError> {
        self.inner.alive()?;
        let q = query.trim().to_string();
        if q.is_empty() {
            return Err(SoulError::invalid("INVALID_INPUT", "query", "查询串不能为空"));
        }
        let f = load(&self.inner);
        let bases = federated_endpoints_from(&f, self.inner.config.debug_tools);
        if bases.is_empty() || f.needs_repair {
            return Ok(FederatedRecallResult {
                online: false,
                authority: "offline".into(),
                mode: "offline".into(),
                items: vec![],
                ms: 0,
                note: Some("未配对电脑或凭证失效，当前仅使用手机本地记忆库".into()),
            });
        }
        let Ok(tok) = token(&self.inner) else {
            return Ok(FederatedRecallResult {
                online: false,
                authority: "offline".into(),
                mode: "offline".into(),
                items: vec![],
                ms: 0,
                note: Some("本地缺少有效设备凭证，已回退本地记忆库".into()),
            });
        };
        let lim = limit.clamp(1, 20);
        self.inner
            .run_cancellable(move |cancel| async move {
                // P1-20: 单次绝对截止时间覆盖全部候选端点，防止双端点叠加超时到 3s
                let deadline = Instant::now() + FEDERATED_RECALL_TIMEOUT;
                for base in bases {
                    if Instant::now() >= deadline {
                        break;
                    }
                    if let Some(resp) = remote_memory_recall_until(&base, &tok, &q, lim, deadline, &cancel).await {
                        let items = resp
                            .items
                            .into_iter()
                            .map(|it| FederatedRecallHit {
                                ptr: it.ptr,
                                snippet: it.snippet,
                                score: it.normalized_score.unwrap_or(it.score),
                                source: it.source,
                                channels: it.channels,
                                t: it.t,
                                origin: if it.attributed_to.is_empty() { "pc".into() } else { it.attributed_to },
                            })
                            .collect();
                        return Ok(FederatedRecallResult {
                            online: true,
                            authority: resp.authority,
                            mode: resp.mode,
                            items,
                            ms: resp.ms,
                            note: None,
                        });
                    }
                }
                Ok(FederatedRecallResult {
                    online: false,
                    authority: "offline".into(),
                    mode: "offline".into(),
                    items: vec![],
                    ms: 0,
                    note: Some("电脑当前不可达或响应超时（1.5s），已平滑退回手机本地记忆".into()),
                })
            })
            .await
    }

    /// FFI 19：只读打开电脑主库门牌（`GET /api/pointer/open`，返回 `EchoOpened` 供门牌抽屉直接渲染）。
    /// 注意：参数名用 `pointer` 而非 `ptr`，遵守 UniFFI 保留名守卫（`tests/p17_ffi_names.rs`）。
    pub async fn remote_pointer_open(&self, pointer: String, context: u32) -> Result<EchoOpened, SoulError> {
        self.inner.alive()?;
        let ptr = pointer.trim().to_string();
        if ptr.is_empty() {
            return Err(SoulError::invalid("PTR_INVALID", "ptr", "门牌不能为空"));
        }
        let f = load(&self.inner);
        let bases = federated_endpoints_from(&f, self.inner.config.debug_tools);
        if bases.is_empty() {
            return Err(SoulError::NotConfigured {
                code: "LINK_NOT_PAIRED".into(),
                detail: "还没有连接电脑：请先配对后再查看电脑主库门牌".into(),
            });
        }
        let tok = token(&self.inner)?;
        let ctx = context.min(20);
        let r = self
            .inner
            .run_cancellable(move |cancel| async move {
                let mut last_err: Option<LinkError> = None;
                for base in bases {
                    match remote_pointer_open(&base, &tok, &ptr, ctx, &cancel).await {
                        Ok(opened) => {
                            let kind = match opened.kind.as_str() {
                                "ledger" => EchoOpenKind::Ledger,
                                "doc" | "file" => EchoOpenKind::File,
                                _ => EchoOpenKind::Frames,
                            };
                            let segments = opened
                                .segments
                                .into_iter()
                                .map(|s| EchoSegment { ptr: s.ptr, label: s.label, text: s.text, focus: s.focus })
                                .collect();
                            return Ok(EchoOpened {
                                ptr: opened.ptr,
                                kind,
                                source: format!("电脑主库 · {}", opened.source),
                                archived: false,
                                segments,
                                truncated: opened.truncated,
                            });
                        }
                        Err(LinkError::Transport(e)) => {
                            last_err = Some(LinkError::Transport(e));
                            continue;
                        }
                        Err(e) => return Err(map_err(e)),
                    }
                }
                Err(map_err(last_err.unwrap_or_else(|| {
                    LinkError::Gate { code: "NOT_FOUND", detail: "无法连接到电脑端查看门牌".into() }
                })))
            })
            .await;
        note(&self.inner, &r);
        r
    }
}
