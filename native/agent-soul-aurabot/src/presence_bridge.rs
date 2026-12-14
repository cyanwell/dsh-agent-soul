//! AgentSoul v4 Wave 8-B —— 灵犀（Presence）原生事件与单租约连接器桥接层。
//!
//! 职责与硬红线：
//! - [`PublicPresenceConfig`]：编译期零密钥公开配置 DTO，物理上不包含任何明文凭据字段；
//!   端点 URL 经 [`project_public_endpoint_url`] 做严格结构化投影（仅保留 `scheme://host[:port]`，
//!   彻底剥离 userinfo、path、query、fragment）。
//! - [`PresenceLeaseState`]：与 Node Core `src/presence/lease.mjs` 同构的单一所有权通道租约，
//!   支持 `channel_id`、`runtime`/`owner`、`state`、`instance_id`、`config_version`、`lease_epoch`、
//!   `expires_at_ms`、`active`；严格要求单调递增 `lease_epoch` 与通道匹配，未获取、异主、通道不匹配或过期一律 fail-closed。
//! - [`CoreOutboxEnvelope`]：受约束的出站命令 DTO，确保外发消息与白名单 OneBot 动作经由 Core Outbox
//!   统一审计与幂等投递，拒绝未授权直连旁路。
//! - 社交隔离策略守卫：复用 [`crate::persona::SocialToolGuard`] 与 `track=false` 强制改写，
//!   保证群聊及非主人私聊零本机执行权限、ECHO 只读且不写入图谱。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::config::{AurabotConfig, PublicAurabotConfig};
use crate::persona::SocialToolGuard;

/// Rust 原生连接器作为租约持有者时的规范身份标识（对齐 Node `ALLOWED_LEASE_RUNTIMES`）。
pub const PRESENCE_OWNER_RUST_CONNECTOR: &str = "rust_connector";
/// Node Core 直连 WS 作为租约持有者时的规范身份标识。
pub const PRESENCE_OWNER_CORE_DIRECT_WS: &str = "core_direct_ws";
/// Node Core 通用别名。
pub const PRESENCE_OWNER_CORE: &str = "core";
/// 默认 OneBot 通道规范标识（与 Node Core `src/events/index.mjs` 及 `src/presence/lease.mjs` 正则 `^[a-zA-Z0-9._-]{1,64}$` 严格对齐）。
pub const DEFAULT_PRESENCE_CHANNEL_ID: &str = "qq_onebot";
/// 灵犀品牌模块标识。
pub const PRESENCE_BRAND_ID: &str = "presence";

/// 允许封装进 [`CoreOutboxEnvelope`] 交由 Core Outbox 校验派发的白名单动作。
pub const OUTBOX_ALLOWED_ACTIONS: &[&str] = &[
    "send_group_msg",
    "send_private_msg",
    "send_poke",
    "set_qq_profile",
    "set_qq_avatar",
    "add_custom_face",
    "set_friend_add_request",
    "set_doubt_friends_add_request",
    "delete_qzone_msg",
    "upload_group_file",
    "upload_private_file",
];

/// 检查动作名是否处于 Core Outbox 显式白名单内。
pub fn is_allowed_outbox_action(action: &str) -> bool {
    OUTBOX_ALLOWED_ACTIONS.contains(&action.trim())
}

/// 根据配置中的 `gateway` 字段推导规范通道 ID：
/// - OneBot / SnowLuma / QQ 系网关统一规范为 `"qq_onebot"`，与 Node Core `src/events/index.mjs` 及 `presence/config.json` 严格一致；
/// - 其他自定义网关仅保留 Core 租约校验允许的 `[a-zA-Z0-9._-]` 字符（绝不拼冒号 `:`），截断至 64 字符，空值回落 `"qq_onebot"`。
pub fn derive_presence_channel_id(gateway: &str) -> String {
    let gw = gateway.trim().to_ascii_lowercase();
    if gw.is_empty()
        || matches!(
            gw.as_str(),
            "snowluma" | "onebot" | "napcat" | "llonebot" | "lagrange" | "qq" | "qq_onebot"
        )
        || gw.starts_with("onebot:")
        || gw.starts_with("qq:")
    {
        return DEFAULT_PRESENCE_CHANNEL_ID.to_string();
    }
    let sanitized: String = gw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    let trimmed = sanitized.trim_matches('_');
    if trimmed.is_empty() {
        DEFAULT_PRESENCE_CHANNEL_ID.to_string()
    } else {
        trimmed.to_string()
    }
}

/// 严格结构化公开端点 URL 投影（P0-05）：
/// - 空串返回空串；
/// - 仅允许 `http` / `https` / `ws` / `wss` 协议，通过 [`Url::parse`] 仅输出 `scheme://host[:port]`；
/// - 彻底剥离 `userinfo`（用户名/密码）、`path`、`query`、`fragment`，绝不依赖正则黑名单脱敏；
/// - 非法 URL 或非白名单协议统一返回 `"[invalid-endpoint]"`，绝不原样回显。
pub fn project_public_endpoint_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let Ok(parsed) = Url::parse(trimmed) else {
        return "[invalid-endpoint]".to_string();
    };
    let scheme = parsed.scheme().to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https" | "ws" | "wss") {
        return "[invalid-endpoint]".to_string();
    }
    let Some(host) = parsed.host_str() else {
        return "[invalid-endpoint]".to_string();
    };
    let host_clean = host.trim();
    if host_clean.is_empty() {
        return "[invalid-endpoint]".to_string();
    }
    match parsed.port() {
        Some(port) => format!("{scheme}://{host_clean}:{port}"),
        None => format!("{scheme}://{host_clean}"),
    }
}

/// 编译期零密钥公开配置 DTO（灵犀 Presence 控制面与日志输出唯一允许的只读配置视图）。
///
/// 结构体物理上不包含任何令牌、密钥、密码或 Cookie 明文字段；
/// 端点字段仅保留 `scheme://host[:port]` 结构化投影。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicPresenceConfig {
    pub brand: String,
    pub enabled: bool,
    pub dry_run: bool,
    pub debug: bool,
    pub setup_done: bool,
    pub gateway: String,
    pub channel_id: String,
    pub bot_qq: String,
    pub owner_qq: String,
    pub owner_name: String,
    pub persona_current: String,
    pub allowed_group_count: usize,
    pub allowed_private_count: usize,
    pub safe_mode: bool,
    pub outbound_tier: String,
    pub onebot_http_url: String,
    pub onebot_ws_url: String,
    pub onebot_timeout_ms: u64,
    pub onebot_auth_configured: bool,
    pub snowluma_webui_port: u16,
    pub snowluma_auto_start: bool,
    pub snowluma_auto_attach: bool,
    pub snowluma_auth_configured: bool,
    pub voice_enabled: bool,
    pub image_gen_enabled: bool,
    pub image_gen_auth_configured: bool,
    pub bridge_auth_configured: bool,
    pub social_echo_track_enforced_false: bool,
    pub social_local_exec_denied: bool,
}

impl From<&AurabotConfig> for PublicPresenceConfig {
    fn from(cfg: &AurabotConfig) -> Self {
        let safe_http_url = project_public_endpoint_url(cfg.effective_http_url());
        let safe_ws_url = project_public_endpoint_url(cfg.effective_ws_url());
        let onebot_auth_configured = !cfg.onebot.access_token.trim().is_empty();
        let snowluma_auth_configured = !cfg.snowluma.http_token.trim().is_empty()
            || !cfg.snowluma.ws_token.trim().is_empty()
            || !cfg.snowluma.webui_password.trim().is_empty();

        Self {
            brand: PRESENCE_BRAND_ID.to_string(),
            enabled: cfg.enabled,
            dry_run: cfg.dry_run,
            debug: cfg.debug,
            setup_done: cfg.setup_done,
            gateway: cfg.gateway.clone(),
            channel_id: derive_presence_channel_id(&cfg.gateway),
            bot_qq: cfg.bot_qq.clone(),
            owner_qq: cfg.owner_qq.clone(),
            owner_name: cfg.owner_name.clone(),
            persona_current: cfg.persona.current.clone(),
            allowed_group_count: cfg.allow.groups.len(),
            allowed_private_count: cfg.allow.private.len(),
            safe_mode: cfg.safe_mode,
            outbound_tier: cfg.outbound_policy.tier.clone(),
            onebot_http_url: safe_http_url,
            onebot_ws_url: safe_ws_url,
            onebot_timeout_ms: cfg.onebot.timeout_ms,
            onebot_auth_configured,
            snowluma_webui_port: cfg.snowluma.webui_port,
            snowluma_auto_start: cfg.snowluma.auto_start,
            snowluma_auto_attach: cfg.snowluma.auto_attach,
            snowluma_auth_configured,
            voice_enabled: cfg.voice.enabled,
            image_gen_enabled: cfg.image_gen.enabled,
            image_gen_auth_configured: !cfg.image_gen.api_key.trim().is_empty(),
            bridge_auth_configured: !cfg.bridge.token.trim().is_empty(),
            social_echo_track_enforced_false: true,
            social_local_exec_denied: true,
        }
    }
}

impl From<&PublicAurabotConfig> for PublicPresenceConfig {
    fn from(pub_cfg: &PublicAurabotConfig) -> Self {
        let http_raw = if pub_cfg.gateway.eq_ignore_ascii_case("snowluma")
            && !pub_cfg.snowluma.http_url.trim().is_empty()
        {
            pub_cfg.snowluma.http_url.trim()
        } else if !pub_cfg.onebot.http_url.trim().is_empty() {
            pub_cfg.onebot.http_url.trim()
        } else {
            pub_cfg.snowluma.http_url.trim()
        };
        let ws_raw = if pub_cfg.gateway.eq_ignore_ascii_case("snowluma")
            && !pub_cfg.snowluma.ws_url.trim().is_empty()
        {
            pub_cfg.snowluma.ws_url.trim()
        } else if !pub_cfg.onebot.ws_url.trim().is_empty() {
            pub_cfg.onebot.ws_url.trim()
        } else {
            pub_cfg.snowluma.ws_url.trim()
        };

        Self {
            brand: PRESENCE_BRAND_ID.to_string(),
            enabled: pub_cfg.enabled,
            dry_run: pub_cfg.dry_run,
            debug: pub_cfg.debug,
            setup_done: pub_cfg.setup_done,
            gateway: pub_cfg.gateway.clone(),
            channel_id: derive_presence_channel_id(&pub_cfg.gateway),
            bot_qq: pub_cfg.bot_qq.clone(),
            owner_qq: pub_cfg.owner_qq.clone(),
            owner_name: pub_cfg.owner_name.clone(),
            persona_current: pub_cfg.persona.current.clone(),
            allowed_group_count: pub_cfg.allow.groups.len(),
            allowed_private_count: pub_cfg.allow.private.len(),
            safe_mode: pub_cfg.safe_mode,
            outbound_tier: pub_cfg.outbound_policy.tier.clone(),
            onebot_http_url: project_public_endpoint_url(http_raw),
            onebot_ws_url: project_public_endpoint_url(ws_raw),
            onebot_timeout_ms: pub_cfg.onebot.timeout_ms,
            onebot_auth_configured: pub_cfg.onebot.access_token_set,
            snowluma_webui_port: pub_cfg.snowluma.webui_port,
            snowluma_auto_start: pub_cfg.snowluma.auto_start,
            snowluma_auto_attach: pub_cfg.snowluma.auto_attach,
            snowluma_auth_configured: pub_cfg.snowluma.http_token_set
                || pub_cfg.snowluma.ws_token_set
                || pub_cfg.snowluma.webui_password_set,
            voice_enabled: pub_cfg.voice.enabled,
            image_gen_enabled: pub_cfg.image_gen.enabled,
            image_gen_auth_configured: pub_cfg.image_gen.api_key_set,
            bridge_auth_configured: pub_cfg.bridge.token_set,
            social_echo_track_enforced_false: true,
            social_local_exec_denied: true,
        }
    }
}

/// 通道单一入站所有权租约状态（严格 fail-closed，与 Node Core `leases.json` 及 `/api/presence/leases/*` 同构）。
///
/// 只有当：
/// - `active == true` 且 `state == "active"`；
/// - `owner` / `runtime` 为 `"rust_connector"`；
/// - `lease_epoch > 0`；
/// - `now_ms < expires_at_ms`；
/// - 且 `channel_id` 与当前目标通道严格一致
/// 同时成立时，Rust 连接器才允许建立并消费该通道的 OneBot 入站连接。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresenceLeaseState {
    pub channel_id: String,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub runtime: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub instance_id: String,
    #[serde(default)]
    pub config_version: u64,
    pub lease_epoch: u64,
    pub expires_at_ms: u64,
    pub active: bool,
    /// Node Core 签发的一次性租约句柄：仅驻留内存供 `/api/presence/leases/renew|release` 验权，
    /// 编译期 `skip_serializing` 绝不进入任何公开状态或日志 JSON。
    #[serde(skip_serializing, default)]
    pub lease_handle: Option<String>,
}

impl Default for PresenceLeaseState {
    fn default() -> Self {
        Self::unacquired(DEFAULT_PRESENCE_CHANNEL_ID)
    }
}

impl PresenceLeaseState {
    /// 构造尚未获取租约的 fail-closed 初始态。
    pub fn unacquired(channel_id: impl Into<String>) -> Self {
        let ch = normalize_channel_id(channel_id.into());
        Self {
            channel_id: ch,
            owner: PRESENCE_OWNER_RUST_CONNECTOR.to_string(),
            runtime: PRESENCE_OWNER_RUST_CONNECTOR.to_string(),
            state: "unleased".to_string(),
            instance_id: String::new(),
            config_version: 1,
            lease_epoch: 0,
            expires_at_ms: 0,
            active: false,
            lease_handle: None,
        }
    }

    /// 构造由 Rust 连接器持有的通道租约。
    pub fn for_rust_connector(
        channel_id: impl Into<String>,
        lease_epoch: u64,
        expires_at_ms: u64,
    ) -> Self {
        let ch = normalize_channel_id(channel_id.into());
        let active = lease_epoch > 0 && expires_at_ms > 0;
        Self {
            channel_id: ch,
            owner: PRESENCE_OWNER_RUST_CONNECTOR.to_string(),
            runtime: PRESENCE_OWNER_RUST_CONNECTOR.to_string(),
            state: if active {
                "active".to_string()
            } else {
                "unleased".to_string()
            },
            instance_id: String::new(),
            config_version: 1,
            lease_epoch,
            expires_at_ms,
            active,
            lease_handle: None,
        }
    }

    /// 构造由 Node Core 持有的通道租约（Rust 侧见此状态必须 fail-closed 保持 standby）。
    pub fn held_by_core(
        channel_id: impl Into<String>,
        lease_epoch: u64,
        expires_at_ms: u64,
    ) -> Self {
        Self::held_by_owner(
            channel_id,
            PRESENCE_OWNER_CORE_DIRECT_WS,
            lease_epoch.max(1),
            expires_at_ms,
            true,
        )
    }

    /// 构造指定持有者的租约快照。
    pub fn held_by_owner(
        channel_id: impl Into<String>,
        owner: impl Into<String>,
        lease_epoch: u64,
        expires_at_ms: u64,
        active: bool,
    ) -> Self {
        let ch = normalize_channel_id(channel_id.into());
        let ow = owner.into().trim().to_string();
        Self {
            channel_id: ch,
            owner: ow.clone(),
            runtime: ow,
            state: if active {
                "active".to_string()
            } else {
                "released".to_string()
            },
            instance_id: String::new(),
            config_version: 1,
            lease_epoch,
            expires_at_ms,
            active,
            lease_handle: None,
        }
    }

    /// 从 Node Core `/api/presence/leases/acquire` 或 `/renew` 或 `toPublicLeaseView` 响应构造统一租约状态。
    pub fn from_core_lease_response(body: &Value) -> Result<Self, &'static str> {
        let lease_obj = body
            .get("lease")
            .and_then(Value::as_object)
            .or_else(|| body.as_object())
            .ok_or("invalid_lease_payload")?;

        let channel_id = lease_obj
            .get("channelId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or("missing_channel_id")?
            .to_string();

        let runtime = lease_obj
            .get("runtime")
            .or_else(|| lease_obj.get("owner"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();

        let state = lease_obj
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or("unleased")
            .trim()
            .to_ascii_lowercase();

        let lease_epoch = lease_obj
            .get("leaseEpoch")
            .or_else(|| body.get("leaseEpoch"))
            .and_then(Value::as_u64)
            .unwrap_or(0);

        let expires_at_ms = lease_obj
            .get("expiresAtMs")
            .and_then(Value::as_u64)
            .unwrap_or(0);

        let instance_id = lease_obj
            .get("instanceId")
            .or_else(|| body.get("instanceId"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();

        let config_version = lease_obj
            .get("configVersion")
            .and_then(Value::as_u64)
            .unwrap_or(1);

        let lease_handle = body
            .get("leaseHandle")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let active = state == "active"
            || (state.is_empty()
                && lease_obj
                    .get("active")
                    .and_then(Value::as_bool)
                    .unwrap_or(false));

        Ok(Self {
            channel_id,
            owner: runtime.clone(),
            runtime,
            state: if state.is_empty() {
                if active {
                    "active".to_string()
                } else {
                    "unleased".to_string()
                }
            } else {
                state
            },
            instance_id,
            config_version,
            lease_epoch,
            expires_at_ms,
            active,
            lease_handle,
        })
    }

    /// 规范持有者标识（优先 `runtime`，回退 `owner`）。
    pub fn effective_runtime(&self) -> &str {
        let rt = self.runtime.trim();
        if !rt.is_empty() {
            rt
        } else {
            self.owner.trim()
        }
    }

    /// 租约是否归属 Rust 连接器。
    pub fn is_owned_by_rust(&self) -> bool {
        self.effective_runtime() == PRESENCE_OWNER_RUST_CONNECTOR
    }

    /// 租约是否已过期（`expires_at_ms == 0` 或 `now_ms >= expires_at_ms` 均判定为过期）。
    pub fn is_expired(&self, now_ms: u64) -> bool {
        self.expires_at_ms == 0 || now_ms >= self.expires_at_ms
    }

    /// 租约是否正由非 Rust 的其他主体（如 Core `core_direct_ws` / `core`）有效持有。
    pub fn is_held_by_peer(&self, now_ms: u64) -> bool {
        let ow = self.effective_runtime();
        let state_ok = self.state.is_empty() || self.state.eq_ignore_ascii_case("active");
        self.active
            && state_ok
            && !ow.is_empty()
            && ow != PRESENCE_OWNER_RUST_CONNECTOR
            && !self.is_expired(now_ms)
    }

    /// 严格 fail-closed 门禁：Rust 连接器此刻是否允许拉起/泵送自身记录通道的入站。
    pub fn can_rust_consume(&self, now_ms: u64) -> bool {
        let state_ok = self.state.is_empty() || self.state.eq_ignore_ascii_case("active");
        !self.channel_id.trim().is_empty()
            && self.active
            && state_ok
            && self.is_owned_by_rust()
            && self.lease_epoch > 0
            && !self.is_expired(now_ms)
    }

    /// 带通道一致性校验的严格 fail-closed 门禁：除满足 [`Self::can_rust_consume`] 外，
    /// 强制要求租约 `channel_id` 与当前目标通道 `expected_channel_id` 精确相等。
    pub fn can_rust_consume_channel(&self, expected_channel_id: &str, now_ms: u64) -> bool {
        let expected = expected_channel_id.trim();
        !expected.is_empty() && self.channel_id.trim() == expected && self.can_rust_consume(now_ms)
    }

    /// 返回导致 Rust 连接器被 fail-closed 阻断的原因码；若租约有效返回 `None`。
    pub fn fail_closed_reason(&self, now_ms: u64) -> Option<&'static str> {
        if self.channel_id.trim().is_empty() {
            return Some("lease_channel_empty");
        }
        let ow = self.effective_runtime();
        if ow != PRESENCE_OWNER_RUST_CONNECTOR {
            if ow.eq_ignore_ascii_case(PRESENCE_OWNER_CORE)
                || ow.eq_ignore_ascii_case(PRESENCE_OWNER_CORE_DIRECT_WS)
            {
                return Some("lease_held_by_core");
            }
            return Some("lease_held_by_other_owner");
        }
        if self.state.eq_ignore_ascii_case("stale") {
            return Some("lease_expired");
        }
        if self.state.eq_ignore_ascii_case("released") {
            return Some("lease_released");
        }
        if !self.active && self.lease_epoch == 0 {
            return Some("lease_unacquired");
        }
        if !self.active {
            return Some("lease_inactive");
        }
        if self.lease_epoch == 0 {
            return Some("lease_epoch_zero");
        }
        if self.is_expired(now_ms) {
            return Some("lease_expired");
        }
        None
    }

    /// 带目标通道一致性校核的阻断原因码；若通道匹配且有效返回 `None`。
    pub fn fail_closed_reason_for_channel(
        &self,
        expected_channel_id: &str,
        now_ms: u64,
    ) -> Option<&'static str> {
        let expected = expected_channel_id.trim();
        if expected.is_empty() {
            return Some("lease_channel_empty");
        }
        if self.channel_id.trim() != expected {
            return Some("lease_channel_mismatch");
        }
        self.fail_closed_reason(now_ms)
    }

    /// 校验新纪元是否严格单调递增（防重放/防回退）。
    pub fn is_monotonic_next_epoch(&self, next_epoch: u64) -> bool {
        next_epoch > self.lease_epoch
    }

    /// 仅当 Rust 连接器持有当前有效未过期租约且纪元匹配时允许续期。
    pub fn renew(
        &mut self,
        expected_epoch: u64,
        ttl_ms: u64,
        now_ms: u64,
    ) -> Result<(), &'static str> {
        if ttl_ms == 0 {
            return Err("invalid_ttl");
        }
        if !self.can_rust_consume(now_ms) {
            return Err(self.fail_closed_reason(now_ms).unwrap_or("lease_invalid"));
        }
        if self.lease_epoch != expected_epoch {
            return Err("lease_epoch_mismatch");
        }
        self.expires_at_ms = now_ms.saturating_add(ttl_ms);
        self.state = "active".to_string();
        Ok(())
    }

    /// 立即撤销当前租约，使通道退回 fail-closed（保留 `lease_epoch` 防止后续回退）。
    pub fn revoke(&mut self) {
        self.active = false;
        self.state = "released".to_string();
        self.expires_at_ms = 0;
        self.lease_handle = None;
    }
}

fn normalize_channel_id(raw: String) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        DEFAULT_PRESENCE_CHANNEL_ID.to_string()
    } else {
        trimmed.to_string()
    }
}

fn default_presence_runtime() -> String {
    PRESENCE_OWNER_RUST_CONNECTOR.to_string()
}

/// Core Outbox 统一出站命令信封 DTO。
///
/// Rust 侧所有用户可见消息及白名单 OneBot 动作均应封装为此命令交由 Core Outbox 校验、幂等、
/// 限流、派发并落账，严禁在无租约或未授权白名单的情况下直连旁路外发。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreOutboxEnvelope {
    pub command_id: String,
    pub idempotency_key: String,
    pub channel_id: String,
    pub chat_id: String,
    pub action: String,
    pub source: String,
    #[serde(default = "default_presence_runtime")]
    pub runtime: String,
    pub lease_epoch: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub instance_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_handle: Option<String>,
    pub trace_id: String,
    pub created_at_ms: u64,
    pub dry_run: bool,
    pub payload: Value,
}

impl CoreOutboxEnvelope {
    /// 构造面向 Core Outbox 的标准出站命令信封（默认来源与运行时标识均为 `rust_connector`）。
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        command_id: impl Into<String>,
        idempotency_key: impl Into<String>,
        channel_id: impl Into<String>,
        chat_id: impl Into<String>,
        action: impl Into<String>,
        lease_epoch: u64,
        trace_id: impl Into<String>,
        created_at_ms: u64,
        dry_run: bool,
        payload: Value,
    ) -> Self {
        Self {
            command_id: command_id.into().trim().to_string(),
            idempotency_key: idempotency_key.into().trim().to_string(),
            channel_id: normalize_channel_id(channel_id.into()),
            chat_id: chat_id.into().trim().to_string(),
            action: action.into().trim().to_string(),
            source: PRESENCE_OWNER_RUST_CONNECTOR.to_string(),
            runtime: PRESENCE_OWNER_RUST_CONNECTOR.to_string(),
            lease_epoch,
            instance_id: String::new(),
            lease_handle: None,
            trace_id: trace_id.into().trim().to_string(),
            created_at_ms,
            dry_run,
            payload,
        }
    }

    /// 设置规范租约运行时标识（空值自动回退至 `rust_connector`）。
    pub fn with_runtime(mut self, runtime: impl Into<String>) -> Self {
        let rt = runtime.into();
        let trimmed = rt.trim();
        self.runtime = if trimmed.is_empty() {
            PRESENCE_OWNER_RUST_CONNECTOR.to_string()
        } else {
            trimmed.to_string()
        };
        self
    }

    /// Attach the atomic lease snapshot used for this dispatch.
    pub fn with_lease_snapshot(
        mut self,
        instance_id: String,
        lease_handle: Option<String>,
    ) -> Self {
        self.instance_id = instance_id.trim().to_string();
        self.lease_handle = lease_handle;
        if self.runtime.trim().is_empty() {
            self.runtime = PRESENCE_OWNER_RUST_CONNECTOR.to_string();
        }
        self
    }

    /// 静态契约校验（不依赖租约，供 Core 转发与离线门禁复用）。
    pub fn validate_contract(&self) -> Result<(), &'static str> {
        if self.command_id.is_empty() {
            return Err("missing_command_id");
        }
        if self.idempotency_key.is_empty() {
            return Err("missing_idempotency_key");
        }
        if self.chat_id.is_empty() {
            return Err("missing_chat_id");
        }
        if !is_allowed_outbox_action(&self.action) {
            return Err("action_not_whitelisted");
        }
        Ok(())
    }

    /// 发送给 Core Outbox 之前的前置契约与单租约校核（fail-closed）。
    pub fn validate_for_core_dispatch(
        &self,
        lease: &PresenceLeaseState,
        now_ms: u64,
    ) -> Result<(), &'static str> {
        self.validate_contract()?;
        if !lease.can_rust_consume_channel(&self.channel_id, now_ms) {
            return Err(lease
                .fail_closed_reason_for_channel(&self.channel_id, now_ms)
                .unwrap_or("lease_invalid"));
        }
        if self.lease_epoch == 0 || self.lease_epoch != lease.lease_epoch {
            return Err("lease_epoch_mismatch");
        }
        Ok(())
    }
}

/// 社交隔离红线 1：强制将社交场景下 ECHO 图谱调用参数的 `track` 锁死为 `false`。
pub fn enforce_social_echo_track_false(args: &mut Value) {
    if let Some(obj) = args.as_object_mut() {
        obj.insert("track".to_string(), Value::Bool(false));
    }
}

/// 社交隔离红线 2：判定给定人格预设下某基础工具是否允许暴露（群聊与非主人社交零本机执行）。
pub fn is_social_tool_permitted(preset: &str, tool_name: &str) -> bool {
    let guard = SocialToolGuard::for_preset(preset);
    guard.can_expose_base_tool(tool_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn collect_json_keys(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(map) => {
                for (k, val) in map {
                    out.push(k.clone());
                    collect_json_keys(val, out);
                }
            }
            Value::Array(arr) => {
                for item in arr {
                    collect_json_keys(item, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn test_public_endpoint_projection_strips_userinfo_path_query_and_rejects_invalid() {
        assert_eq!(
            project_public_endpoint_url(
                "http://user:canary-pass@127.0.0.1:3000/secret-path?foo=canary-q#frag"
            ),
            "http://127.0.0.1:3000"
        );
        assert_eq!(
            project_public_endpoint_url(
                "wss://token-user:canary-ws@example.com:8443/v1/ws?auth=canary-val"
            ),
            "wss://example.com:8443"
        );
        assert_eq!(
            project_public_endpoint_url("https://gateway.example.org/private/hook"),
            "https://gateway.example.org"
        );
        assert_eq!(project_public_endpoint_url("   "), "");
        assert_eq!(
            project_public_endpoint_url("file:///etc/passwd"),
            "[invalid-endpoint]"
        );
        assert_eq!(
            project_public_endpoint_url("not-a-valid-url-with-canary-secret"),
            "[invalid-endpoint]"
        );
    }

    #[test]
    fn test_public_presence_config_serializes_zero_secret_fields() {
        let mut cfg = AurabotConfig::default();
        cfg.enabled = true;
        cfg.gateway = "snowluma".to_string();
        cfg.bot_qq = "10000001".to_string();
        cfg.owner_qq = "10000002".to_string();
        cfg.onebot.http_url =
            "http://admin:canary-userinfo@127.0.0.1:3000/secret-segment?custom_param=canary-onebot-http"
                .to_string();
        cfg.onebot.ws_url =
            "ws://127.0.0.1:3001/private-ws?x_auth=canary-onebot-ws#canary-frag".to_string();
        cfg.onebot.access_token = "canary-onebot-token-001".to_string();
        cfg.snowluma.http_url =
            "http://bot:canary-sl-pass@127.0.0.1:5098/internal?sig=canary-sl-http".to_string();
        cfg.snowluma.ws_url = "ws://127.0.0.1:5097/hook/canary-sl-path?k=canary-sl-ws".to_string();
        cfg.snowluma.webui_password = "canary-webui-pass-002".to_string();
        cfg.snowluma.http_token = "canary-sl-http-tok-003".to_string();
        cfg.snowluma.ws_token = "canary-sl-ws-tok-004".to_string();
        cfg.image_gen.api_key = "sk-canary-img-key-005-placeholder".to_string();
        cfg.bili.sessdata = "canary-bili-sess-006".to_string();
        cfg.bili.bili_jct = "canary-bili-jct-007".to_string();
        cfg.bili.cookie = "canary-bili-cookie-008".to_string();
        cfg.song.netease_cookie = "canary-netease-cookie-009".to_string();
        cfg.bridge.token = "canary-bridge-tok-010".to_string();

        let pub_presence = PublicPresenceConfig::from(&cfg);
        assert_eq!(pub_presence.onebot_http_url, "http://127.0.0.1:5098");
        assert_eq!(pub_presence.onebot_ws_url, "ws://127.0.0.1:5097");
        assert!(pub_presence.onebot_auth_configured);
        assert!(pub_presence.snowluma_auth_configured);
        assert!(pub_presence.image_gen_auth_configured);
        assert!(pub_presence.bridge_auth_configured);
        assert!(pub_presence.social_echo_track_enforced_false);
        assert!(pub_presence.social_local_exec_denied);

        let serialized =
            serde_json::to_string(&pub_presence).expect("serialize PublicPresenceConfig");
        for needle in [
            "canary-userinfo",
            "secret-segment",
            "canary-onebot-http",
            "canary-onebot-ws",
            "canary-frag",
            "canary-onebot-token-001",
            "canary-sl-pass",
            "canary-sl-http",
            "canary-sl-path",
            "canary-sl-ws",
            "canary-webui-pass-002",
            "canary-sl-http-tok-003",
            "canary-sl-ws-tok-004",
            "sk-canary-img-key-005-placeholder",
            "canary-bili-sess-006",
            "canary-bili-jct-007",
            "canary-bili-cookie-008",
            "canary-netease-cookie-009",
            "canary-bridge-tok-010",
        ] {
            assert!(
                !serialized.contains(needle),
                "PublicPresenceConfig leaked secret/path fragment: {needle}"
            );
        }

        let val: Value = serde_json::from_str(&serialized).expect("parse back");
        let mut keys = Vec::new();
        collect_json_keys(&val, &mut keys);
        for key in &keys {
            let lower = key.to_ascii_lowercase();
            for forbidden in [
                "token", "apikey", "api_key", "secret", "password", "cookie", "sessdata", "bilijct",
            ] {
                assert!(
                    !lower.contains(forbidden),
                    "PublicPresenceConfig JSON key `{key}` must not expose secret-like field name `{forbidden}`"
                );
            }
        }

        let via_public = PublicPresenceConfig::from(&cfg.to_public());
        assert_eq!(via_public.channel_id, "qq_onebot");
        assert_eq!(via_public.onebot_http_url, "http://127.0.0.1:5098");
        assert_eq!(via_public.onebot_ws_url, "ws://127.0.0.1:5097");
    }

    #[test]
    fn test_derive_presence_channel_id_matches_core_lease_contract() {
        for gw in [
            "",
            "snowluma",
            "SnowLuma",
            "onebot",
            "napcat",
            "qq",
            "qq_onebot",
            "onebot:snowluma",
        ] {
            let cid = derive_presence_channel_id(gw);
            assert_eq!(cid, "qq_onebot", "gateway `{gw}` must map to qq_onebot");
        }
        let custom = derive_presence_channel_id("webhook:alerts/v1");
        assert_eq!(custom, "webhook_alerts_v1");
        for sample in ["", "snowluma", "onebot", "webhook:alerts/v1", "custom.ch-1"] {
            let cid = derive_presence_channel_id(sample);
            assert!(!cid.is_empty() && cid.len() <= 64);
            assert!(
                cid.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')),
                "channelId `{cid}` must satisfy Core lease regex ^[a-zA-Z0-9._-]{{1,64}}$"
            );
        }
    }

    #[test]
    fn test_presence_lease_expiry_channel_match_and_core_dto_parsing() {
        let now = 1_700_000_000_000u64;

        // 1. 未获取租约 → fail-closed
        let unacq = PresenceLeaseState::unacquired("qq_onebot");
        assert!(!unacq.can_rust_consume(now));
        assert_eq!(unacq.fail_closed_reason(now), Some("lease_unacquired"));

        // 2. Core 持有租约 → fail-closed
        let core_held = PresenceLeaseState::held_by_core("qq_onebot", 4, now + 30_000);
        assert!(!core_held.can_rust_consume(now));
        assert!(core_held.is_held_by_peer(now));
        assert_eq!(
            core_held.fail_closed_reason(now),
            Some("lease_held_by_core")
        );

        // 3. 解析 Node Core /api/presence/leases/acquire 响应，且 leaseHandle 绝不序列化到公开 JSON
        let core_resp = json!({
            "ok": true,
            "leaseEpoch": 5,
            "leaseHandle": "canary-lease-handle-never-expose",
            "lease": {
                "channelId": "qq_onebot",
                "state": "active",
                "runtime": "rust_connector",
                "instanceId": "rust-kernel-100",
                "configVersion": 2,
                "leaseEpoch": 5,
                "expiresAtMs": now + 30_000
            }
        });
        let mut rust_held =
            PresenceLeaseState::from_core_lease_response(&core_resp).expect("parse core lease");
        assert!(rust_held.can_rust_consume_channel("qq_onebot", now));
        assert!(!rust_held.can_rust_consume_channel("webhook_alt", now));
        assert_eq!(
            rust_held.fail_closed_reason_for_channel("webhook_alt", now),
            Some("lease_channel_mismatch")
        );
        assert_eq!(
            rust_held.lease_handle.as_deref(),
            Some("canary-lease-handle-never-expose")
        );
        let pub_json = serde_json::to_string(&rust_held).expect("serialize lease");
        assert!(!pub_json.contains("canary-lease-handle-never-expose"));

        // 4. 单调纪元检查与续期边界
        assert!(!rust_held.is_monotonic_next_epoch(5));
        assert!(rust_held.is_monotonic_next_epoch(6));
        assert!(rust_held.renew(5, 20_000, now + 1_000).is_ok());
        assert_eq!(rust_held.expires_at_ms, now + 21_000);

        let at_expiry = rust_held.expires_at_ms;
        assert!(rust_held.is_expired(at_expiry));
        assert!(!rust_held.can_rust_consume(at_expiry));
        assert_eq!(
            rust_held.fail_closed_reason(at_expiry),
            Some("lease_expired")
        );

        // 5. 主动撤销 → state=released 且保留 epoch 防止回退
        rust_held.revoke();
        assert!(!rust_held.can_rust_consume(now));
        assert_eq!(rust_held.fail_closed_reason(now), Some("lease_released"));
        assert_eq!(rust_held.lease_epoch, 5);
        assert!(rust_held.lease_handle.is_none());
    }

    #[test]
    fn test_core_outbox_envelope_enforces_whitelist_and_lease() {
        let now = 1_700_000_000_000u64;
        let lease = PresenceLeaseState::for_rust_connector("qq_onebot", 7, now + 60_000);

        let ok_env = CoreOutboxEnvelope::new(
            "cmd-001",
            "idem-001",
            "qq_onebot",
            "group:90000001",
            "send_group_msg",
            7,
            "trace-001",
            now,
            false,
            json!({ "text": "hello" }),
        );
        assert_eq!(ok_env.validate_for_core_dispatch(&lease, now), Ok(()));

        // 通道不匹配一律拒绝
        let wrong_ch_env = CoreOutboxEnvelope::new(
            "cmd-001b",
            "idem-001b",
            "webhook_alt",
            "group:90000001",
            "send_group_msg",
            7,
            "trace-001b",
            now,
            false,
            json!({ "text": "hello" }),
        );
        assert_eq!(
            wrong_ch_env.validate_for_core_dispatch(&lease, now),
            Err("lease_channel_mismatch")
        );

        // 未入白名单的危险管理动作一律拒绝
        let forbidden_env = CoreOutboxEnvelope::new(
            "cmd-002",
            "idem-002",
            "qq_onebot",
            "group:90000001",
            "set_group_whole_ban",
            7,
            "trace-002",
            now,
            false,
            json!({ "enable": true }),
        );
        assert_eq!(
            forbidden_env.validate_for_core_dispatch(&lease, now),
            Err("action_not_whitelisted")
        );

        // 租约过期或 Core 持有租约一律拒绝
        assert_eq!(
            ok_env.validate_for_core_dispatch(&lease, now + 60_000),
            Err("lease_expired")
        );
        let core_lease = PresenceLeaseState::held_by_core("qq_onebot", 7, now + 60_000);
        assert_eq!(
            ok_env.validate_for_core_dispatch(&core_lease, now),
            Err("lease_held_by_core")
        );

        // 序列化必须包含 runtime / source / instanceId / leaseHandle / payload 等 Core 契约字段
        let wired_env = CoreOutboxEnvelope::new(
            "cmd-wire-1",
            "idem-wire-1",
            "qq_onebot",
            "group:90000001",
            "send_group_msg",
            7,
            "trace-wire-1",
            now,
            false,
            json!({ "group_id": 90000001u64, "message": [{ "type": "text", "data": { "text": "hello" } }] }),
        )
        .with_runtime("")
        .with_lease_snapshot(
            "rust-kernel-42".to_string(),
            Some("handle-wire-001".to_string()),
        );
        let wire_json = serde_json::to_value(&wired_env).expect("serialize wired envelope");
        assert_eq!(wire_json["runtime"], "rust_connector");
        assert_eq!(wire_json["source"], "rust_connector");
        assert_eq!(wire_json["instanceId"], "rust-kernel-42");
        assert_eq!(wire_json["leaseEpoch"], 7);
        assert_eq!(wire_json["leaseHandle"], "handle-wire-001");
        assert_eq!(wire_json["action"], "send_group_msg");
        assert_eq!(wire_json["chatId"], "group:90000001");
        assert_eq!(wire_json["payload"]["message"][0]["data"]["text"], "hello");

        // Core 公开租约视图省略 instanceId 时允许空串（由 kernel host 补回），顶层带 instanceId 时可提取
        let public_view_without_instance = json!({
            "ok": true,
            "leaseEpoch": 9,
            "leaseHandle": "handle-pub-1",
            "lease": {
                "channelId": "qq_onebot",
                "state": "active",
                "runtime": "rust_connector",
                "leaseEpoch": 9,
                "expiresAtMs": now + 30_000
            }
        });
        let parsed_no_inst =
            PresenceLeaseState::from_core_lease_response(&public_view_without_instance)
                .expect("parse public view without instanceId");
        assert!(parsed_no_inst.instance_id.is_empty());
        assert_eq!(parsed_no_inst.effective_runtime(), "rust_connector");

        let recovered_top_level_instance = json!({
            "ok": true,
            "reacquired": true,
            "recovered": true,
            "leaseEpoch": 9,
            "leaseHandle": "handle-pub-2",
            "instanceId": "rust-kernel-99",
            "lease": {
                "channelId": "qq_onebot",
                "state": "active",
                "runtime": "rust_connector",
                "leaseEpoch": 9,
                "expiresAtMs": now + 30_000
            }
        });
        let parsed_top_inst =
            PresenceLeaseState::from_core_lease_response(&recovered_top_level_instance)
                .expect("parse top-level instanceId");
        assert_eq!(parsed_top_inst.instance_id, "rust-kernel-99");
    }

    #[test]
    fn test_social_isolated_policy_invariants() {
        for preset in ["", "social", "group-chat", "guest", "public-readonly"] {
            assert!(!is_social_tool_permitted(preset, "run_shell"));
            assert!(!is_social_tool_permitted(preset, "write_file"));
            assert!(!is_social_tool_permitted(preset, "edit_file"));
            assert!(!is_social_tool_permitted(preset, "delete_file"));
            assert!(!is_social_tool_permitted(preset, "dsh_dispatch"));
        }

        assert!(is_social_tool_permitted("social", "soul_echo_graph"));
        assert!(is_social_tool_permitted("social", "soul_echo_search"));
        assert!(is_social_tool_permitted("social", "soul_recall"));

        let mut echo_args = json!({ "query": "recent context", "track": true });
        enforce_social_echo_track_false(&mut echo_args);
        assert_eq!(echo_args.get("track"), Some(&Value::Bool(false)));
    }
}
