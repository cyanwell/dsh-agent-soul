//! OneBot v11 双通道客户端、结构化消息段、断线补发队列与 `qq_connect` 探诊。
//!
//! 特性：
//! - 结构化 `OneBotSegment`（`Text` / `At` / `Reply` / `Face` / `Image` / `Record` / `Forward` / `Raw`）；
//! - OneBot v11 HTTP POST API（`send_group_msg`, `send_private_msg`, `send_poke`, `get_login_info`,
//!   `get_group_list`, `get_group_member_info`, `get_group_member_list`, `get_stranger_info`, `get_msg`）；
//! - 吸收上游 `v1.3.2+` `onebot/outbox.js` 的断线补发队列（容量上限、字节上限、按类型 TTL、仅非媒体文本段入队、
//!   区分 `Transport` vs `Uncertain` 防重发）；
//! - `qq_connect` 本机 OneBot / SnowLuma 端口探活与四态诊断（`Ready` / `AuthFailed` / `NotLoggedIn` / `GatewayOffline`，
//!   严格不落盘、不回显明文 Token）。

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{json, Value};
use thiserror::Error;
use tokio::net::TcpStream;
use tokio::time::timeout;
use url::Url;
use uuid::Uuid;

use crate::config::redact_secrets;
use crate::ws_rfc6455::{WsAuthMode, WsClient, WsClientOptions};

pub const DEFAULT_ONEBOT_TIMEOUT_MS: u64 = 30_000;
pub const DEFAULT_OUTBOX_TTL_MS: u64 = 5 * 60_000;
pub const DEFAULT_OUTBOX_MAX_ITEMS: usize = 100;
pub const DEFAULT_OUTBOX_MAX_BYTES: usize = 4 * 1024 * 1024;

pub const DEFAULT_HTTP_CANDIDATES: &[&str] = &[
    "http://127.0.0.1:3002",
    "http://127.0.0.1:3000",
    "http://127.0.0.1:5700",
];

pub const DEFAULT_WS_CANDIDATES: &[&str] = &[
    "ws://127.0.0.1:3003/",
    "ws://127.0.0.1:3001/",
    "ws://127.0.0.1:6700/",
];

pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// OneBot v11 结构化消息段。
#[derive(Debug, Clone, PartialEq)]
pub enum OneBotSegment {
    Text {
        text: String,
    },
    At {
        qq: String,
    },
    Reply {
        id: String,
    },
    Face {
        id: String,
    },
    Image {
        file: String,
        url: Option<String>,
        sub_type: Option<i64>,
    },
    Record {
        file: String,
    },
    Forward {
        id: String,
    },
    Raw {
        seg_type: String,
        data: Value,
    },
}

impl OneBotSegment {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }

    pub fn at(qq: impl Into<String>) -> Self {
        Self::At { qq: qq.into() }
    }

    pub fn reply(id: impl Into<String>) -> Self {
        Self::Reply { id: id.into() }
    }

    pub fn face(id: impl Into<String>) -> Self {
        Self::Face { id: id.into() }
    }

    pub fn image(file: impl Into<String>) -> Self {
        Self::Image {
            file: file.into(),
            url: None,
            sub_type: None,
        }
    }

    pub fn record(file: impl Into<String>) -> Self {
        Self::Record { file: file.into() }
    }

    pub fn forward(id: impl Into<String>) -> Self {
        Self::Forward { id: id.into() }
    }

    pub fn seg_type(&self) -> &str {
        match self {
            Self::Text { .. } => "text",
            Self::At { .. } => "at",
            Self::Reply { .. } => "reply",
            Self::Face { .. } => "face",
            Self::Image { .. } => "image",
            Self::Record { .. } => "record",
            Self::Forward { .. } => "forward",
            Self::Raw { seg_type, .. } => seg_type.as_str(),
        }
    }

    /// 补发队列仅允许轻量文本控制段（`text` / `at` / `reply`），禁止图片/语音等媒体入队。
    pub fn is_queueable_text_segment(&self) -> bool {
        matches!(
            self,
            Self::Text { .. } | Self::At { .. } | Self::Reply { .. }
        )
    }
}

impl Serialize for OneBotSegment {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let val = match self {
            Self::Text { text } => json!({ "type": "text", "data": { "text": text } }),
            Self::At { qq } => json!({ "type": "at", "data": { "qq": qq } }),
            Self::Reply { id } => json!({ "type": "reply", "data": { "id": id } }),
            Self::Face { id } => json!({ "type": "face", "data": { "id": id } }),
            Self::Image {
                file,
                url,
                sub_type,
            } => {
                let mut data = serde_json::Map::new();
                data.insert("file".to_string(), Value::String(file.clone()));
                if let Some(u) = url {
                    data.insert("url".to_string(), Value::String(u.clone()));
                }
                if let Some(st) = sub_type {
                    data.insert("subType".to_string(), json!(st));
                }
                json!({ "type": "image", "data": Value::Object(data) })
            }
            Self::Record { file } => json!({ "type": "record", "data": { "file": file } }),
            Self::Forward { id } => json!({ "type": "forward", "data": { "id": id } }),
            Self::Raw { seg_type, data } => json!({ "type": seg_type, "data": data }),
        };
        val.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for OneBotSegment {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct WireSeg {
            #[serde(rename = "type")]
            seg_type: String,
            #[serde(default)]
            data: Value,
        }

        let wire = WireSeg::deserialize(deserializer)?;
        let str_field = |k: &str| -> String {
            match wire.data.get(k) {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Number(n)) => n.to_string(),
                _ => String::new(),
            }
        };

        Ok(match wire.seg_type.as_str() {
            "text" => Self::Text {
                text: str_field("text"),
            },
            "at" => Self::At {
                qq: str_field("qq"),
            },
            "reply" => Self::Reply {
                id: str_field("id"),
            },
            "face" => Self::Face {
                id: str_field("id"),
            },
            "image" => Self::Image {
                file: str_field("file"),
                url: wire
                    .data
                    .get("url")
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
                sub_type: wire
                    .data
                    .get("subType")
                    .or_else(|| wire.data.get("sub_type"))
                    .and_then(Value::as_i64),
            },
            "record" => Self::Record {
                file: str_field("file"),
            },
            "forward" => Self::Forward {
                id: str_field("id"),
            },
            other => Self::Raw {
                seg_type: other.to_string(),
                data: wire.data,
            },
        })
    }
}

/// OneBot v11 消息发送者信息。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OneBotSender {
    #[serde(default)]
    pub user_id: Option<u64>,
    #[serde(default)]
    pub nickname: Option<String>,
    #[serde(default)]
    pub card: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

/// OneBot v11 上报事件（覆盖私聊、群聊、通知/戳一戳等）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OneBotEvent {
    #[serde(default)]
    pub post_type: String,
    #[serde(default)]
    pub message_type: Option<String>,
    #[serde(default)]
    pub notice_type: Option<String>,
    #[serde(default)]
    pub sub_type: Option<String>,
    #[serde(default)]
    pub self_id: Option<u64>,
    #[serde(default)]
    pub group_id: Option<u64>,
    #[serde(default)]
    pub user_id: Option<u64>,
    #[serde(default)]
    pub target_id: Option<u64>,
    #[serde(default)]
    pub message_id: Option<i64>,
    #[serde(default)]
    pub sender: Option<OneBotSender>,
    #[serde(default)]
    pub message: Vec<OneBotSegment>,
    #[serde(default)]
    pub raw_message: Option<String>,
    #[serde(default)]
    pub time: Option<u64>,
    /// 经过 `TitleFilter` 放行后附加的受控头衔标记（对应 JS 的 `event.__fromFilteredTitle`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_filtered_title: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginInfo {
    pub user_id: u64,
    #[serde(default)]
    pub nickname: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupInfo {
    pub group_id: u64,
    #[serde(default)]
    pub group_name: String,
    #[serde(default)]
    pub member_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupMemberInfo {
    pub group_id: u64,
    pub user_id: u64,
    #[serde(default)]
    pub nickname: String,
    #[serde(default)]
    pub card: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StrangerInfo {
    pub user_id: u64,
    #[serde(default)]
    pub nickname: String,
}

#[derive(Debug, Error)]
pub enum OneBotError {
    #[error("OneBot 未配置 HTTP 地址")]
    NotConfigured,
    #[error("OneBot 鉴权失败 (HTTP {status}): {message}")]
    AuthFailed { status: u16, message: String },
    #[error("OneBot 传输层错误（确定未送达）: {0}")]
    Transport(String),
    #[error("OneBot 调用结果不确定（超时/中途断开，禁止自动重试）: {0}")]
    Uncertain(String),
    #[error("OneBot API 错误 (retcode={retcode}): {message}")]
    Api { retcode: i64, message: String },
    #[error("OneBot 响应解析失败: {0}")]
    Decode(String),
}

impl OneBotError {
    pub fn is_transport(&self) -> bool {
        matches!(self, Self::Transport(_))
    }

    pub fn is_uncertain(&self) -> bool {
        matches!(self, Self::Uncertain(_))
    }
}

/// OneBot v11 双通道客户端（HTTP POST API + RFC6455 WS 正向连接入口）。
#[derive(Debug, Clone)]
pub struct OneBotClient {
    http_url: String,
    ws_url: String,
    http_token: String,
    ws_token: String,
    default_timeout: Duration,
    http: reqwest::Client,
}

impl OneBotClient {
    pub fn new(
        http_url: impl Into<String>,
        ws_url: impl Into<String>,
        http_token: impl Into<String>,
        ws_token: impl Into<String>,
    ) -> Self {
        let http = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            http_url: http_url.into().trim().trim_end_matches('/').to_string(),
            ws_url: ws_url.into().trim().to_string(),
            http_token: http_token.into().trim().to_string(),
            ws_token: ws_token.into().trim().to_string(),
            default_timeout: Duration::from_millis(DEFAULT_ONEBOT_TIMEOUT_MS),
            http,
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.default_timeout = timeout;
        self
    }

    pub fn http_url(&self) -> &str {
        &self.http_url
    }

    pub fn ws_url(&self) -> &str {
        &self.ws_url
    }

    /// 打开正向 RFC6455 WebSocket 事件通道。
    pub async fn connect_ws(&self) -> Result<WsClient, crate::ws_rfc6455::WsError> {
        let mut opts = WsClientOptions::default();
        if !self.ws_token.is_empty() {
            opts.access_token = Some(self.ws_token.clone());
            opts.auth_mode = WsAuthMode::BearerHeader;
        }
        WsClient::connect(&self.ws_url, opts).await
    }

    /// 调用任意 OneBot v11 HTTP POST action，并正确区分 `Transport` / `Uncertain` / `AuthFailed` / `Api`。
    pub async fn call_action(
        &self,
        action: &str,
        params: Value,
        timeout_override: Option<Duration>,
    ) -> Result<Value, OneBotError> {
        if self.http_url.is_empty() {
            return Err(OneBotError::NotConfigured);
        }
        let endpoint = format!("{}/{}", self.http_url, action.trim_start_matches('/'));
        let mut req = self.http.post(&endpoint).json(&params);
        if !self.http_token.is_empty() {
            req = req.header("Authorization", format!("Bearer {}", self.http_token));
        }
        let req = req.timeout(timeout_override.unwrap_or(self.default_timeout));

        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                let msg = redact_secrets(&e.to_string(), &[&self.http_token, &self.ws_token]);
                if e.is_connect() {
                    return Err(OneBotError::Transport(msg));
                }
                // 超时或发送中读失败：请求可能已达网关，标记为 Uncertain 防重复发。
                return Err(OneBotError::Uncertain(msg));
            }
        };

        let status = resp.status().as_u16();
        let text = resp.text().await.map_err(|e| {
            OneBotError::Uncertain(redact_secrets(
                &e.to_string(),
                &[&self.http_token, &self.ws_token],
            ))
        })?;

        if status == 401 || status == 403 {
            return Err(OneBotError::AuthFailed {
                status,
                message: redact_secrets(&text, &[&self.http_token, &self.ws_token]),
            });
        }
        if status >= 500 {
            return Err(OneBotError::Uncertain(format!(
                "HTTP {status}: {}",
                redact_secrets(&text, &[&self.http_token, &self.ws_token])
            )));
        }
        if status >= 400 {
            return Err(OneBotError::Api {
                retcode: status as i64,
                message: redact_secrets(&text, &[&self.http_token, &self.ws_token]),
            });
        }

        let body: Value =
            serde_json::from_str(&text).map_err(|e| OneBotError::Decode(e.to_string()))?;
        let retcode = body.get("retcode").and_then(Value::as_i64).unwrap_or(0);
        let status_str = body.get("status").and_then(Value::as_str).unwrap_or("ok");
        if retcode == 1403 {
            return Err(OneBotError::AuthFailed {
                status: 403,
                message: "OneBot retcode=1403".into(),
            });
        }
        if retcode != 0
            && !status_str.eq_ignore_ascii_case("ok")
            && !status_str.eq_ignore_ascii_case("async")
        {
            let wording = body
                .get("wording")
                .or_else(|| body.get("message"))
                .or_else(|| body.get("msg"))
                .and_then(Value::as_str)
                .unwrap_or("OneBot API failed");
            return Err(OneBotError::Api {
                retcode,
                message: redact_secrets(wording, &[&self.http_token, &self.ws_token]),
            });
        }

        Ok(body.get("data").cloned().unwrap_or(Value::Null))
    }

    pub async fn send_group_msg(
        &self,
        group_id: u64,
        message: &[OneBotSegment],
    ) -> Result<i64, OneBotError> {
        let data = self
            .call_action(
                "send_group_msg",
                json!({ "group_id": group_id, "message": message }),
                None,
            )
            .await?;
        Ok(data.get("message_id").and_then(Value::as_i64).unwrap_or(0))
    }

    pub async fn send_private_msg(
        &self,
        user_id: u64,
        message: &[OneBotSegment],
    ) -> Result<i64, OneBotError> {
        let data = self
            .call_action(
                "send_private_msg",
                json!({ "user_id": user_id, "message": message }),
                None,
            )
            .await?;
        Ok(data.get("message_id").and_then(Value::as_i64).unwrap_or(0))
    }

    pub async fn send_poke(&self, group_id: Option<u64>, user_id: u64) -> Result<(), OneBotError> {
        let params = match group_id {
            Some(gid) => json!({ "group_id": gid, "user_id": user_id }),
            None => json!({ "user_id": user_id }),
        };
        let _ = self
            .call_action("send_poke", params, Some(Duration::from_secs(10)))
            .await?;
        Ok(())
    }

    pub async fn get_login_info(&self) -> Result<LoginInfo, OneBotError> {
        let data = self.call_action("get_login_info", json!({}), None).await?;
        serde_json::from_value(data).map_err(|e| OneBotError::Decode(e.to_string()))
    }

    pub async fn get_group_list(&self) -> Result<Vec<GroupInfo>, OneBotError> {
        let data = self.call_action("get_group_list", json!({}), None).await?;
        serde_json::from_value(data).map_err(|e| OneBotError::Decode(e.to_string()))
    }

    pub async fn get_group_member_info(
        &self,
        group_id: u64,
        user_id: u64,
        no_cache: bool,
    ) -> Result<GroupMemberInfo, OneBotError> {
        let data = self
            .call_action(
                "get_group_member_info",
                json!({ "group_id": group_id, "user_id": user_id, "no_cache": no_cache }),
                Some(Duration::from_secs(5)),
            )
            .await?;
        serde_json::from_value(data).map_err(|e| OneBotError::Decode(e.to_string()))
    }

    pub async fn get_group_member_list(
        &self,
        group_id: u64,
        no_cache: bool,
    ) -> Result<Vec<GroupMemberInfo>, OneBotError> {
        let data = self
            .call_action(
                "get_group_member_list",
                json!({ "group_id": group_id, "no_cache": no_cache }),
                Some(Duration::from_secs(15)),
            )
            .await?;
        serde_json::from_value(data).map_err(|e| OneBotError::Decode(e.to_string()))
    }

    pub async fn get_stranger_info(&self, user_id: u64) -> Result<StrangerInfo, OneBotError> {
        let data = self
            .call_action("get_stranger_info", json!({ "user_id": user_id }), None)
            .await?;
        serde_json::from_value(data).map_err(|e| OneBotError::Decode(e.to_string()))
    }

    pub async fn get_msg(&self, message_id: i64) -> Result<Value, OneBotError> {
        self.call_action("get_msg", json!({ "message_id": message_id }), None)
            .await
    }

    pub async fn get_image(&self, file: &str) -> Result<Value, OneBotError> {
        self.call_action(
            "get_image",
            json!({ "file": file }),
            Some(Duration::from_secs(15)),
        )
        .await
    }
}

/// ── 上游 `v1.3.2+` 断线补发队列 (`onebot/outbox.js`) ──

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedMessage {
    pub id: String,
    pub action: String,
    pub params: Value,
    pub chat_id: String,
    pub note: String,
    pub kind: String,
    pub created_at: u64,
    pub expires_at: u64,
    pub attempts: u32,
    pub next_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboxFlushReport {
    pub sent: usize,
    pub dropped: usize,
    pub left: usize,
}

/// 网关未就绪时的本地补发队列：只在确定未发出（Transport 失败）时入队，重连后按序补发。
pub struct LocalOutboxQueue {
    file: Option<PathBuf>,
    max_items: usize,
    max_bytes: usize,
    items: VecDeque<QueuedMessage>,
}

impl LocalOutboxQueue {
    pub fn in_memory(max_items: usize, max_bytes: usize) -> Self {
        Self {
            file: None,
            max_items: max_items.max(1),
            max_bytes: max_bytes.max(1024),
            items: VecDeque::new(),
        }
    }

    pub fn persistent(path: impl Into<PathBuf>, max_items: usize, max_bytes: usize) -> Self {
        let p = path.into();
        let mut q = Self {
            file: Some(p.clone()),
            max_items: max_items.max(1),
            max_bytes: max_bytes.max(1024),
            items: VecDeque::new(),
        };
        if p.exists() {
            if let Ok(raw) = fs::read_to_string(&p) {
                if let Ok(parsed) = serde_json::from_str::<Vec<QueuedMessage>>(&raw) {
                    q.items = parsed.into_iter().collect();
                }
            }
        }
        q
    }

    fn ttl_for_kind(kind: &str) -> u64 {
        match kind {
            "proactive" => 60_000,
            "diary" | "qzone" => 10 * 60_000,
            _ => DEFAULT_OUTBOX_TTL_MS,
        }
    }

    fn save(&self) {
        let Some(ref path) = self.file else { return };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let tmp = path.with_extension("json.tmp");
        let list: Vec<&QueuedMessage> = self.items.iter().collect();
        if let Ok(body) = serde_json::to_string(&list) {
            if fs::write(&tmp, body).is_ok() {
                let _ = fs::rename(&tmp, path);
            }
        }
    }

    /// 清除所有在 `now_ms` 时刻已过期的条目，返回丢弃条数。
    pub fn prune(&mut self, now_ms: u64) -> usize {
        let before = self.items.len();
        self.items.retain(|it| it.expires_at > now_ms);
        let removed = before - self.items.len();
        if removed > 0 {
            self.save();
        }
        removed
    }

    /// 尝试入队。只接受 `send_private_msg` / `send_group_msg` 且全部为轻量文本控制段。
    pub fn enqueue(
        &mut self,
        action: &str,
        chat_id: &str,
        segments: &[OneBotSegment],
        params: Value,
        kind: &str,
        note: &str,
        ttl_override_ms: Option<u64>,
        now_ms: u64,
    ) -> Result<String, String> {
        if action != "send_private_msg" && action != "send_group_msg" {
            return Err("不是可补发的消息类型".to_string());
        }
        if segments.iter().any(|s| !s.is_queueable_text_segment()) {
            return Err("媒体消息不放进补发队列".to_string());
        }
        let serialized_len = serde_json::to_string(&params)
            .map(|s| s.len())
            .unwrap_or(usize::MAX);
        if serialized_len > self.max_bytes {
            return Err("消息太大，不放进补发队列".to_string());
        }

        self.prune(now_ms);
        while self.items.len() >= self.max_items {
            self.items.pop_front();
        }

        let ttl = ttl_override_ms
            .unwrap_or_else(|| Self::ttl_for_kind(kind))
            .max(10_000);
        let id = Uuid::new_v4().to_string();
        let item = QueuedMessage {
            id: id.clone(),
            action: action.to_string(),
            params,
            chat_id: chat_id.to_string(),
            note: note.chars().take(120).collect(),
            kind: kind.to_string(),
            created_at: now_ms,
            expires_at: now_ms.saturating_add(ttl),
            attempts: 0,
            next_at: now_ms,
        };
        self.items.push_back(item);
        self.save();
        Ok(id)
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn list(&self) -> Vec<QueuedMessage> {
        self.items.iter().cloned().collect()
    }

    /// 网关恢复后按序补发：仅 `OneBotError::Transport` 留队指数退避，`Uncertain` 或业务错直接丢弃避免重复。
    pub async fn flush<F, Fut>(&mut self, now_ms: u64, mut sender: F) -> OutboxFlushReport
    where
        F: FnMut(&QueuedMessage) -> Fut,
        Fut: std::future::Future<Output = Result<Value, OneBotError>>,
    {
        let mut sent = 0;
        let mut dropped = self.prune(now_ms);

        let mut i = 0;
        while i < self.items.len() {
            if self.items[i].expires_at <= now_ms {
                self.items.remove(i);
                dropped += 1;
                continue;
            }
            if self.items[i].next_at > now_ms {
                i += 1;
                continue;
            }

            let snapshot = self.items[i].clone();
            match sender(&snapshot).await {
                Ok(_) => {
                    self.items.remove(i);
                    sent += 1;
                }
                Err(err) if err.is_uncertain() || !err.is_transport() => {
                    self.items.remove(i);
                    dropped += 1;
                }
                Err(_) => {
                    if let Some(it) = self.items.get_mut(i) {
                        it.attempts = it.attempts.saturating_add(1);
                        let backoff_ms = (1u64 << it.attempts.min(5)) * 1000;
                        it.next_at = now_ms.saturating_add(backoff_ms.min(60_000));
                    }
                    break;
                }
            }
        }

        self.save();
        OutboxFlushReport {
            sent,
            dropped,
            left: self.items.len(),
        }
    }
}

/// ── `qq_connect` 网关探活与四态诊断（绝不回显或落盘明文 Token） ──

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GatewayProbeStatus {
    Ready,
    AuthFailed,
    NotLoggedIn,
    GatewayOffline,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointProbeResult {
    pub url: String,
    pub reachable: bool,
    pub status_code: u16,
    pub latency_ms: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QqConnectReport {
    pub ok: bool,
    pub status: GatewayProbeStatus,
    pub substatus: Option<String>,
    pub http: EndpointProbeResult,
    pub ws: EndpointProbeResult,
    pub logged_in: bool,
    pub user_id: String,
    pub nickname: String,
    pub has_token: bool,
    pub snowluma_webui_reachable: bool,
    pub hint: String,
    pub next_action: String,
}

/// 纯 TCP 探活（零字节写入）。
pub async fn tcp_probe_url(raw_url: &str, probe_timeout: Duration) -> EndpointProbeResult {
    let t0 = Instant::now();
    let Ok(u) = Url::parse(raw_url) else {
        return EndpointProbeResult {
            url: raw_url.to_string(),
            reachable: false,
            status_code: 0,
            latency_ms: 0,
            error: Some("INVALID_URL".to_string()),
        };
    };
    let Some(host) = u.host_str() else {
        return EndpointProbeResult {
            url: raw_url.to_string(),
            reachable: false,
            status_code: 0,
            latency_ms: 0,
            error: Some("INVALID_HOST".to_string()),
        };
    };
    let port = u.port_or_known_default().unwrap_or(80);
    let addr = format!("{host}:{port}");
    match timeout(probe_timeout, TcpStream::connect(&addr)).await {
        Ok(Ok(_stream)) => EndpointProbeResult {
            url: raw_url.to_string(),
            reachable: true,
            status_code: 0,
            latency_ms: t0.elapsed().as_millis() as u64,
            error: None,
        },
        Ok(Err(e)) => EndpointProbeResult {
            url: raw_url.to_string(),
            reachable: false,
            status_code: 0,
            latency_ms: t0.elapsed().as_millis() as u64,
            error: Some(e.kind().to_string()),
        },
        Err(_) => EndpointProbeResult {
            url: raw_url.to_string(),
            reachable: false,
            status_code: 0,
            latency_ms: t0.elapsed().as_millis() as u64,
            error: Some("TIMEOUT".to_string()),
        },
    }
}

/// 本机 OneBot / SnowLuma 探诊（纯只读、零落盘、绝不回显明文 Token）。
pub async fn probe_qq_gateway(
    http_url: &str,
    ws_url: &str,
    token: &str,
    snowluma_webui_url: Option<&str>,
    probe_timeout: Duration,
) -> QqConnectReport {
    let http_target = if http_url.trim().is_empty() {
        DEFAULT_HTTP_CANDIDATES[0].to_string()
    } else {
        http_url.trim().trim_end_matches('/').to_string()
    };
    let ws_target = if ws_url.trim().is_empty() {
        DEFAULT_WS_CANDIDATES[0].to_string()
    } else {
        ws_url.trim().to_string()
    };

    let t0 = Instant::now();
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(probe_timeout)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let mut req = client.get(format!("{http_target}/get_login_info"));
    if !token.trim().is_empty() {
        req = req.header("Authorization", format!("Bearer {}", token.trim()));
    }

    let mut http_res = EndpointProbeResult {
        url: http_target.clone(),
        reachable: false,
        status_code: 0,
        latency_ms: 0,
        error: None,
    };
    let mut auth_failed = false;
    let mut logged_in = false;
    let mut user_id = String::new();
    let mut nickname = String::new();

    match req.send().await {
        Ok(mut r) => {
            if r.status().as_u16() == 405 {
                let mut post_req = client
                    .post(format!("{http_target}/get_login_info"))
                    .json(&json!({}));
                if !token.trim().is_empty() {
                    post_req = post_req.header("Authorization", format!("Bearer {}", token.trim()));
                }
                if let Ok(r2) = post_req.send().await {
                    r = r2;
                }
            }
            http_res.reachable = true;
            http_res.status_code = r.status().as_u16();
            http_res.latency_ms = t0.elapsed().as_millis() as u64;
            let body_text = r.text().await.unwrap_or_default();
            let body: Option<Value> = serde_json::from_str(&body_text).ok();
            let retcode = body
                .as_ref()
                .and_then(|v| v.get("retcode"))
                .and_then(Value::as_i64);
            if http_res.status_code == 401 || http_res.status_code == 403 || retcode == Some(1403) {
                auth_failed = true;
                http_res.error = Some(format!("HTTP {}", http_res.status_code));
            } else if http_res.status_code < 400 {
                if let Some(data) = body.as_ref().and_then(|v| v.get("data")) {
                    let uid = match data.get("user_id") {
                        Some(Value::Number(n)) => n.to_string(),
                        Some(Value::String(s)) => s.trim().to_string(),
                        _ => String::new(),
                    };
                    if !uid.is_empty() && uid != "0" {
                        logged_in = true;
                        user_id = uid;
                        nickname = data
                            .get("nickname")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim()
                            .to_string();
                    }
                }
            }
        }
        Err(e) => {
            http_res.latency_ms = t0.elapsed().as_millis() as u64;
            http_res.error = Some(redact_secrets(&e.to_string(), &[token]));
        }
    }

    let ws_res = tcp_probe_url(&ws_target, probe_timeout).await;

    let mut snowluma_webui_reachable = false;
    if !http_res.reachable || !ws_res.reachable {
        if let Some(webui) = snowluma_webui_url.filter(|s| !s.trim().is_empty()) {
            snowluma_webui_reachable = tcp_probe_url(webui, probe_timeout).await.reachable;
        }
    }

    let (status, substatus, hint, next_action) = if !http_res.reachable {
        if snowluma_webui_reachable {
            (
                GatewayProbeStatus::GatewayOffline,
                Some("snowluma_hook_pending".to_string()),
                "检测到 SnowLuma WebUI 在线，但 OneBot HTTP/WS 端口尚未就绪，请检查 QQ Hook 注入。"
                    .to_string(),
                "check_snowluma_hook".to_string(),
            )
        } else {
            (
                GatewayProbeStatus::GatewayOffline,
                Some("http_offline".to_string()),
                "未检测到运行中的 OneBot / SnowLuma HTTP 网关，请先启动网关并开启 HTTP 与正向 WS。"
                    .to_string(),
                "start_gateway".to_string(),
            )
        }
    } else if auth_failed {
        (
            GatewayProbeStatus::AuthFailed,
            Some(format!("http_{}", http_res.status_code)),
            "网关端口已连通，但 Token 鉴权失败，请核对 accessToken。".to_string(),
            "check_token".to_string(),
        )
    } else if !logged_in {
        (
            GatewayProbeStatus::NotLoggedIn,
            Some("qq_not_logged_in".to_string()),
            "网关已启动，但 QQ 尚未登录，请扫码登录后重试。".to_string(),
            "scan_qq_login".to_string(),
        )
    } else if !ws_res.reachable {
        (
            GatewayProbeStatus::GatewayOffline,
            Some("ws_offline".to_string()),
            "HTTP 网关已登录 QQ，但正向 WebSocket 端口未连通，请在网关启用正向 WS。".to_string(),
            "enable_ws".to_string(),
        )
    } else {
        (
            GatewayProbeStatus::Ready,
            None,
            format!(
                "QQ 网关已完全就绪（账号 {}，HTTP 与正向 WS 双通）。",
                if nickname.is_empty() {
                    &user_id
                } else {
                    &nickname
                }
            ),
            "ready".to_string(),
        )
    };

    QqConnectReport {
        ok: status == GatewayProbeStatus::Ready,
        status,
        substatus,
        http: http_res,
        ws: ws_res,
        logged_in,
        user_id,
        nickname,
        has_token: !token.trim().is_empty(),
        snowluma_webui_reachable,
        hint,
        next_action,
    }
}

/// 辅助：检查路径中 OneBot 配置文件是否存在且合法（对外只返回脱敏摘要）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OneBotConfigSummary {
    pub http_url: String,
    pub ws_url: String,
    pub has_token: bool,
}

pub fn inspect_onebot_config_file(path: &Path) -> Option<OneBotConfigSummary> {
    let raw = fs::read_to_string(path).ok()?;
    let json: Value = serde_json::from_str(raw.trim_start_matches('\u{FEFF}')).ok()?;
    let nets = json.get("networks").or_else(|| json.get("network"))?;
    let http_first = nets
        .get("httpServers")
        .and_then(Value::as_array)
        .and_then(|arr| {
            arr.iter()
                .find(|x| x.get("enable").and_then(Value::as_bool) != Some(false))
                .or_else(|| arr.first())
        });
    let ws_first = nets
        .get("wsServers")
        .or_else(|| nets.get("websocketServers"))
        .and_then(Value::as_array)
        .and_then(|arr| {
            arr.iter()
                .find(|x| x.get("enable").and_then(Value::as_bool) != Some(false))
                .or_else(|| arr.first())
        });

    let norm_host = |h: Option<&str>| -> String {
        match h.map(str::trim) {
            None | Some("") | Some("0.0.0.0") | Some("::") | Some("[::]") => {
                "127.0.0.1".to_string()
            }
            Some(v) => v.to_string(),
        }
    };

    let http_url = http_first
        .and_then(|h| {
            h.get("port").and_then(Value::as_u64).map(|p| {
                let host = norm_host(h.get("host").and_then(Value::as_str));
                format!("http://{host}:{p}")
            })
        })
        .unwrap_or_default();
    let ws_url = ws_first
        .and_then(|w| {
            w.get("port").and_then(Value::as_u64).map(|p| {
                let host = norm_host(w.get("host").and_then(Value::as_str));
                format!("ws://{host}:{p}/")
            })
        })
        .unwrap_or_default();

    let has_token = [http_first, ws_first, Some(&json)]
        .into_iter()
        .flatten()
        .any(|obj| {
            ["accessToken", "token", "access_token"].iter().any(|k| {
                obj.get(*k)
                    .and_then(Value::as_str)
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false)
            })
        });

    Some(OneBotConfigSummary {
        http_url,
        ws_url,
        has_token,
    })
}
