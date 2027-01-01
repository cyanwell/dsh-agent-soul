//! AgentSoul Wave 2 —— Pure-Rust AuraBot 后台回合冲刷、Core 推理回调与富媒体出站投递管线。
//!
//! 职责：
//! - 每 400ms 从 `ChatHub` 冲刷已就绪的 `TurnSnapshot`，按聊天维度串行化且跨聊天有界并发执行；
//! - 组装完整 systemPrompt（活跃人设 + 规则文本 + 心情上下文 + 记忆召回）与近期聊天历史；
//! - 调用本机 AgentSoul Core `POST {core_base_url}/api/internal/aurabot/turn`（携带 `x-soul-token`），记录 Token 用量；
//! - 经 `chat::reply_parser::parse_reply` 拆解为有序 `ReplyAction`（强制气泡上限、1500 字上限、防泄露、受控头衔乒乓链斩断）；
//! - 经具体 `OneBotOutboxGateway` 顺序投递 Text / Voice / Sticker / Poke / Image（尊重 `dryRun`、`OutboundPolicy` 与 `LocalOutboxQueue` 断线补发）；
//! - 每 10s 定时冲刷断线补发队列，并在 `/draw` 与 `/gif` 命令触发时驱动完整生图落盘与发图管线。

use std::collections::HashSet;
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::time::Duration;

use agent_soul_aurabot::chat::hub::{
    ChatKind, ChatTarget, EgressMode, OutboxGateway, OutboxGatewayError, TurnSnapshot,
};
use agent_soul_aurabot::chat::inbound::InboundMediaSegment;
use agent_soul_aurabot::chat::outbound_guard::{
    clean_outbound_text, sanitize_outbound_segments_for_filtered_title, DeliveryOutcome,
    OutboundAction, OutboundCause, OutboundTier,
};
use agent_soul_aurabot::chat::reply_parser::{parse_reply, ReplyAction, ReplyParseOptions};
use agent_soul_aurabot::companion::{
    default_character_ref_prompt, load_character_ref_images, load_turn_ref_image_by_token,
    persist_turn_ref_images, DiaryEntry, DiaryStore, ImageGenRequest, MemoryFileStore,
    ReferenceImageInput, StickerLibrary, TurnRefImageInfo, UnifiedEmotionStore,
};
use agent_soul_aurabot::config::{redact_secrets, AurabotConfig};
use agent_soul_aurabot::media::{
    fetch_image_bytes_guarded, path_to_file_url, read_local_image_strict,
    resolve_allowed_media_roots, resolve_inbound_segment_bytes_with_options, send_image_buffer,
    validate_safe_local_image_source, EncodedTurnImage, PaintingStore, SsrfMode,
    IMAGE_FETCH_TIMEOUT_SECS, MAX_SINGLE_IMAGE_BYTES, MAX_TURN_IMAGES, MAX_TURN_TOTAL_IMAGE_BYTES,
};
use agent_soul_aurabot::onebot::{now_millis, GroupMemberInfo, OneBotClient, OneBotSegment};
use agent_soul_aurabot::persona::{render_rules_text, RulesKind};
use agent_soul_aurabot::presence_bridge::{
    derive_presence_channel_id, is_allowed_outbox_action, CoreOutboxEnvelope, PresenceLeaseState,
    PRESENCE_OWNER_RUST_CONNECTOR,
};
#[cfg(test)]
use agent_soul_aurabot::storage::PersistedOutboxRow;
use agent_soul_aurabot::voice::synthesize_speech;
use bytes::Bytes;
use http::Method;
use http_body_util::{BodyExt, Full};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::watch;

use crate::aurabot_host::AurabotRuntimeState;
use crate::peer_probe::{connect_loopback, parse_loopback_http_url};

const TURN_FLUSH_INTERVAL_MS: u64 = 400;
const OUTBOX_FLUSH_INTERVAL_SECS: u64 = 10;
const CORE_TURN_TIMEOUT_SECS: u64 = 180;
const TURN_IMAGES_TOTAL_TIMEOUT_SECS: u64 = 25;
const VOICE_PAUSE_MS: u64 = 1200;
const BUBBLE_PAUSE_MS: u64 = 350;
const GROUP_MEMBER_CACHE_TTL_MS: u64 = 120_000;

/// P1-13：显式五态出站投递结果，彻底消除 `Ok(None)` 将 `DryRun` 与 `Queued` 混同为“已送达”的隐患。
/// 只有 [`OutboundDeliveryResult::Sent`] 才允许计入 `delivered_any = true` 并写入已发送对话流水。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum OutboundDeliveryResult {
    DryRun,
    Queued {
        queue_id: String,
    },
    Sent {
        message_id: Option<i64>,
        external_message_id: Option<String>,
    },
    Unconfirmed {
        reason: String,
    },
    Failed {
        reason: String,
    },
}

impl OutboundDeliveryResult {
    /// 严格仅当收到明确发送确认回执（`Sent`）时返回 `true`。
    pub fn is_confirmed_sent(&self) -> bool {
        matches!(self, Self::Sent { .. })
    }

    #[allow(dead_code)]
    pub fn message_id(&self) -> Option<i64> {
        match self {
            Self::Sent { message_id, .. } => *message_id,
            _ => None,
        }
    }
}

/// P0-02：判定当前构建与配置是否强制走 Core Outbox 唯一出站闸门。
/// - **生产构建 (`#[cfg(not(test))]`)**：恒定返回 `true`，物理上彻底关闭 Rust 绕过 Core Outbox 直连 OneBot 的旁路！
/// - **单元测试构建 (`#[cfg(test)]`)**：默认同样强制走 Core Outbox，仅允许在显式 mock OneBot 测试桩中放行。
fn should_route_via_core_outbox(cfg: &AurabotConfig) -> bool {
    #[cfg(not(test))]
    {
        let _ = cfg;
        true
    }
    #[cfg(test)]
    {
        if cfg.extra.get("presenceCoreOutbox").and_then(Value::as_bool) == Some(true) {
            return true;
        }
        if matches!(
            cfg.extra
                .get("egressMode")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_ascii_lowercase())
                .as_deref(),
            Some("core" | "core_outbox" | "presence_core")
        ) {
            return true;
        }
        // 仅在 #[cfg(test)] 且未显式声明 Core Outbox 时，允许既有单测打本地 mock OneBot 桩
        false
    }
}

fn ensure_core_outbox_url_or_block(
    runtime: &AurabotRuntimeState,
    core_url: &str,
    context: &str,
) -> Result<String, OutboundDeliveryResult> {
    let trimmed = core_url.trim();
    if trimmed.is_empty()
        || parse_loopback_http_url(&format!(
            "{}/api/presence/outbox/dispatch",
            trimmed.trim_end_matches('/')
        ))
        .is_err()
    {
        runtime.api_state.log_event(
            "warn",
            "outbox",
            "OUTBOX_BYPASS_BLOCKED",
            &format!("Core Outbox 地址缺失或非法，严禁回退直连 OneBot ({context})"),
            None,
        );
        return Err(OutboundDeliveryResult::Failed {
            reason: "core_outbox_required".to_string(),
        });
    }
    Ok(trimmed.to_string())
}

async fn post_core_outbox_envelope(
    runtime: &AurabotRuntimeState,
    core_base_url: &str,
    soul_token: Option<&str>,
    envelope: &CoreOutboxEnvelope,
) -> OutboundDeliveryResult {
    post_core_outbox_envelope_attempt(runtime, core_base_url, soul_token, envelope, false).await
}

async fn post_core_outbox_envelope_attempt(
    runtime: &AurabotRuntimeState,
    core_base_url: &str,
    soul_token: Option<&str>,
    envelope: &CoreOutboxEnvelope,
    recovery_used: bool,
) -> OutboundDeliveryResult {
    let base = core_base_url.trim().trim_end_matches('/');
    let endpoint = format!("{base}/api/presence/outbox/dispatch");
    let parsed = match parse_loopback_http_url(&endpoint) {
        Ok(p) => p,
        Err(e) => {
            return OutboundDeliveryResult::Failed {
                reason: format!("core_url_invalid:{e}"),
            }
        }
    };
    let body_bytes = match serde_json::to_vec(envelope) {
        Ok(b) => b,
        Err(e) => {
            return OutboundDeliveryResult::Failed {
                reason: format!("envelope_serialize_err:{e}"),
            }
        }
    };
    let mut req_builder = http::Request::builder()
        .method(Method::POST)
        .uri(&parsed.path_and_query)
        .header("host", &parsed.host_header)
        .header("content-type", "application/json")
        .header("accept", "application/json")
        .header("content-length", body_bytes.len().to_string());
    if let Some(tok) = soul_token {
        if !tok.is_empty() {
            req_builder = req_builder.header("x-soul-token", tok);
        }
    }
    let req = match req_builder.body(Full::new(Bytes::from(body_bytes))) {
        Ok(r) => r,
        Err(e) => {
            return OutboundDeliveryResult::Failed {
                reason: format!("build_req_err:{e}"),
            }
        }
    };

    // 连接建立前失败属于明确未发出的 Failed；请求发出后的超时/断连属于 Unconfirmed（严禁自动重发）
    let stream = match connect_loopback(&parsed, Duration::from_secs(5)).await {
        Ok(s) => s,
        Err(e) => {
            return OutboundDeliveryResult::Failed {
                reason: format!("core_outbox_connect_err:{e}"),
            }
        }
    };
    let io = TokioIo::new(stream);
    let (mut sender, conn) = match hyper::client::conn::http1::handshake(io).await {
        Ok(pair) => pair,
        Err(e) => {
            return OutboundDeliveryResult::Failed {
                reason: format!("core_outbox_handshake_err:{e}"),
            }
        }
    };
    tokio::spawn(async move {
        let _ = conn.await;
    });

    let resp = match tokio::time::timeout(Duration::from_secs(30), sender.send_request(req)).await {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            return OutboundDeliveryResult::Unconfirmed {
                reason: format!("core_outbox_in_flight_err:{e}"),
            }
        }
        Err(_) => {
            return OutboundDeliveryResult::Unconfirmed {
                reason: "core_outbox_timeout".to_string(),
            }
        }
    };
    let status = resp.status();
    let bytes =
        match tokio::time::timeout(Duration::from_secs(15), resp.into_body().collect()).await {
            Ok(Ok(c)) => c.to_bytes(),
            Ok(Err(e)) => {
                return OutboundDeliveryResult::Unconfirmed {
                    reason: format!("core_outbox_body_err:{e}"),
                }
            }
            Err(_) => {
                return OutboundDeliveryResult::Unconfirmed {
                    reason: "core_outbox_body_timeout".to_string(),
                }
            }
        };

    let val: Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
    if !status.is_success() {
        let code = val.get("code").and_then(Value::as_str).unwrap_or("UNKNOWN");
        let safe_code = restricted_core_error_code(code);
        let error = val.get("error").and_then(Value::as_str).unwrap_or("");
        let safe_error = restricted_core_error_message(error);
        let expected_epoch = val
            .get("expectedEpoch")
            .and_then(Value::as_u64)
            .map(|epoch| epoch.to_string())
            .unwrap_or_else(|| "unknown".to_string());
        let instance_digest = short_hash(&envelope.instance_id);
        let handle_digest = envelope
            .lease_handle
            .as_deref()
            .map(short_hash)
            .unwrap_or_else(|| "none".to_string());
        let chat_kind = if envelope.chat_id.starts_with("group:") {
            "group"
        } else if envelope.chat_id.starts_with("private:") {
            "private"
        } else {
            "other"
        };
        runtime.api_state.log_event(
            "warn", "outbox", "CORE_OUTBOX_HTTP_REJECTED",
            &format!("core_outbox_http_{}:{} channelId={} chatType={} epoch={} expectedEpoch={} instance={} handle={} error={}", status.as_u16(), safe_code, envelope.channel_id, chat_kind, envelope.lease_epoch, expected_epoch, instance_digest, handle_digest, safe_error),
            None,
        );
        if should_recover_lease(status.as_u16(), code, recovery_used) {
            match runtime
                .acquire_lease_from_core(&envelope.channel_id, 30_000)
                .await
            {
                Ok(lease) => {
                    let retry_instance_id = if lease.instance_id.trim().is_empty() {
                        runtime.instance_id.clone()
                    } else {
                        lease.instance_id.clone()
                    };
                    let retry_runtime = {
                        let rt = lease.effective_runtime().trim();
                        if rt.is_empty() {
                            PRESENCE_OWNER_RUST_CONNECTOR.to_string()
                        } else {
                            rt.to_string()
                        }
                    };
                    let retry_envelope = CoreOutboxEnvelope {
                        runtime: retry_runtime,
                        lease_epoch: lease.lease_epoch,
                        instance_id: retry_instance_id,
                        lease_handle: lease.lease_handle.clone(),
                        ..envelope.clone()
                    };
                    return Box::pin(post_core_outbox_envelope_attempt(
                        runtime,
                        core_base_url,
                        soul_token,
                        &retry_envelope,
                        true,
                    ))
                    .await;
                }
                Err(_) => {
                    return OutboundDeliveryResult::Failed {
                        reason: "core_outbox_lease_recovery_failed".to_string(),
                    }
                }
            }
        }
        return OutboundDeliveryResult::Failed {
            reason: format!("core_outbox_http_{}:{}", status.as_u16(), safe_code),
        };
    }
    let explicit_state = val
        .get("state")
        .or_else(|| val.get("deliveryState"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    match explicit_state.as_str() {
        "dry_run" | "dryrun" => OutboundDeliveryResult::DryRun,
        "queued" | "pending" => OutboundDeliveryResult::Queued {
            queue_id: val
                .get("commandId")
                .or_else(|| val.get("id"))
                .and_then(Value::as_str)
                .unwrap_or(&envelope.command_id)
                .to_string(),
        },
        "sent" | "confirmed" => {
            let external_id = core_external_message_id(&val);
            if external_id.is_none() {
                return OutboundDeliveryResult::Unconfirmed {
                    reason: "core_outbox_sent_without_external_message_id".to_string(),
                };
            }
            let message_id = val
                .get("messageId")
                .and_then(Value::as_i64)
                .or_else(|| external_id.as_deref().and_then(|s| s.parse::<i64>().ok()));
            OutboundDeliveryResult::Sent {
                message_id,
                external_message_id: external_id,
            }
        }
        "unconfirmed" | "uncertain" => OutboundDeliveryResult::Unconfirmed {
            reason: val
                .get("reason")
                .or_else(|| val.get("error"))
                .and_then(Value::as_str)
                .unwrap_or("core_outbox_unconfirmed")
                .to_string(),
        },
        "failed" | "rejected" | "blocked" => OutboundDeliveryResult::Failed {
            reason: val
                .get("error")
                .or_else(|| val.get("reason"))
                .and_then(Value::as_str)
                .unwrap_or("core_outbox_failed")
                .to_string(),
        },
        _ => {
            if !status.is_success() {
                OutboundDeliveryResult::Failed {
                    reason: format!("core_outbox_http_{}", status.as_u16()),
                }
            } else {
                // 严禁根据未知状态或裸 ok:true 盲推为 Sent，按 fail-closed 保留 Unconfirmed 对账
                OutboundDeliveryResult::Unconfirmed {
                    reason: "core_outbox_unknown_state".to_string(),
                }
            }
        }
    }
}

fn restricted_core_error_code(value: &str) -> String {
    if !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_uppercase() || c == '_' || c == '-')
    {
        value.to_string()
    } else {
        "INVALID".to_string()
    }
}

fn should_recover_lease(status: u16, code: &str, recovery_used: bool) -> bool {
    status == 403 && code == "LEASE_OWNERSHIP_MISMATCH" && !recovery_used
}

fn core_external_message_id(value: &Value) -> Option<String> {
    let extract = |v: &Value| -> Option<String> {
        if let Some(s) = v.as_str() {
            let t = s.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        } else if let Some(n) = v.as_i64() {
            return Some(n.to_string());
        } else if let Some(n) = v.as_u64() {
            return Some(n.to_string());
        }
        None
    };
    value.get("externalMessageId").and_then(extract).or_else(|| {
        value
            .get("record")
            .and_then(|r| r.get("externalMessageId"))
            .and_then(extract)
    })
}

fn restricted_core_error_message(value: &str) -> String {
    if !value.is_empty()
        && value.len() <= 64
        && value.chars().all(|c| c.is_ascii_uppercase() || c == '_')
    {
        value.to_string()
    } else {
        "REDACTED".to_string()
    }
}

fn short_hash(value: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut h);
    format!("{:08x}", h.finish() as u32)
}

/// 具体 OneBot 出站网关：统一承载 `dryRun`、`CoreOutboxEnvelope` 白名单与租约门禁、
/// `OutboundPolicyGovernor`、Core Outbox 命令路由与诚实五态结果 [`OutboundDeliveryResult`]。
#[derive(Clone)]
pub struct OneBotOutboxGateway {
    runtime: AurabotRuntimeState,
    cause: OutboundCause,
}

impl OneBotOutboxGateway {
    pub fn new(runtime: AurabotRuntimeState, cause: OutboundCause) -> Self {
        Self { runtime, cause }
    }

    fn parse_chat_target(chat_id: &str) -> Result<(bool, u64), OutboxGatewayError> {
        let trimmed = chat_id.trim();
        if let Some(gid) = trimmed.strip_prefix("group:") {
            let num = gid
                .trim()
                .parse::<u64>()
                .map_err(|_| OutboxGatewayError::BadTarget(chat_id.to_string()))?;
            return Ok((true, num));
        }
        if let Some(uid) = trimmed.strip_prefix("private:") {
            let num = uid
                .trim()
                .parse::<u64>()
                .map_err(|_| OutboxGatewayError::BadTarget(chat_id.to_string()))?;
            return Ok((false, num));
        }
        Err(OutboxGatewayError::BadTarget(chat_id.to_string()))
    }

    fn admit_outbound(
        &self,
        chat_id: &str,
        cfg: &AurabotConfig,
    ) -> Result<Option<String>, OutboxGatewayError> {
        let tier = match cfg
            .outbound_policy
            .tier
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "gate" => OutboundTier::Gate,
            "broker" => OutboundTier::Broker,
            _ => OutboundTier::Pass,
        };
        let mut gov = self.runtime.outbound_policy.lock();
        gov.tier = Some(tier);
        gov.owner_qq = cfg.owner_qq.trim().to_string();
        gov.policy_ready = true;
        let verdict = gov.admit(chat_id, self.cause, self.cause == OutboundCause::Background);
        match verdict.action {
            OutboundAction::Allow => Ok(verdict.reserve_id),
            OutboundAction::Deny | OutboundAction::Defer => Err(OutboxGatewayError::Rejected {
                action: "send_segments".to_string(),
                reason: verdict.reason,
            }),
        }
    }

    fn settle_outbound(&self, reserve_id: Option<&str>, outcome: DeliveryOutcome) {
        if let Some(rid) = reserve_id {
            self.runtime.outbound_policy.lock().commit(rid, outcome);
        }
    }

    #[cfg(test)]
    async fn enqueue_transport_fallback(
        &self,
        action: &str,
        chat_id: &str,
        segments: &[OneBotSegment],
        params: Value,
        note: &str,
    ) -> Option<String> {
        let now = now_millis();
        let kind = match self.cause {
            OutboundCause::Background => "proactive",
            _ => "reply",
        };
        let queued_id = {
            let mut q = self.runtime.outbox.lock().await;
            q.enqueue(
                action,
                chat_id,
                segments,
                params.clone(),
                kind,
                note,
                None,
                now,
            )
        };
        match queued_id {
            Ok(id) => {
                let row = PersistedOutboxRow {
                    id: id.clone(),
                    action: action.to_string(),
                    chat_id: chat_id.to_string(),
                    params_json: params.to_string(),
                    note: note.chars().take(120).collect(),
                    kind: kind.to_string(),
                    created_at_ms: now,
                    expires_at_ms: now.saturating_add(5 * 60_000),
                    attempts: 0,
                    next_at_ms: now,
                };
                let _ = self.runtime.api_state.storage.push_outbox(&row);
                self.runtime.api_state.log_event(
                    "warn",
                    "outbox",
                    "OUTBOX_ENQUEUED",
                    &format!(
                        "OneBot 传输层暂不可达，已将消息加入待补发队列（尚未送达，chat={chat_id}）"
                    ),
                    Some(&id),
                );
                Some(id)
            }
            Err(_) => None,
        }
    }

    fn build_outbox_envelope(
        &self,
        cfg: &AurabotConfig,
        action: &str,
        chat_id: &str,
        payload: Value,
        now_ms: u64,
        lease: &PresenceLeaseState,
    ) -> CoreOutboxEnvelope {
        let channel_id = derive_presence_channel_id(&cfg.gateway);
        let cmd_id = format!(
            "rust-ob-{now_ms}-{}",
            self.runtime.sent_today.load(Ordering::Relaxed)
        );
        let idem_key = format!("{channel_id}:{chat_id}:{action}:{now_ms}");
        let effective_instance_id = if lease.instance_id.trim().is_empty() {
            self.runtime.instance_id.clone()
        } else {
            lease.instance_id.clone()
        };
        let effective_runtime = {
            let rt = lease.effective_runtime().trim();
            if rt.is_empty() {
                PRESENCE_OWNER_RUST_CONNECTOR.to_string()
            } else {
                rt.to_string()
            }
        };
        CoreOutboxEnvelope::new(
            cmd_id.clone(),
            idem_key,
            channel_id,
            chat_id,
            action,
            lease.lease_epoch,
            format!("trace-{cmd_id}"),
            now_ms,
            cfg.dry_run,
            payload,
        )
        .with_runtime(effective_runtime)
        .with_lease_snapshot(effective_instance_id, lease.lease_handle.clone())
    }

    /// 诚实五态文本/富媒体段出站入口（P0-02 + P1-13）：
    /// - 强制经由 `CoreOutboxEnvelope` 校验动作白名单与 Presence 单租约；
    /// - 当配置为 Core Outbox 模式时仅向 Core `/api/presence/outbox/dispatch` 投递，绝不旁路直调 OneBot；
    /// - 清晰区分 `DryRun` / `Queued` / `Sent` / `Unconfirmed` / `Failed`。
    pub async fn dispatch_segments_honest(
        &self,
        chat_id: &str,
        segments: &[OneBotSegment],
        note: &str,
    ) -> OutboundDeliveryResult {
        let cfg = self.runtime.api_state.config.read().clone();
        if cfg.dry_run {
            self.runtime.api_state.log_event(
                "info",
                "chat",
                "DRY_RUN_OUTBOUND",
                &format!("试运行模式拦截出站消息（未送达） -> {chat_id}"),
                Some(note),
            );
            return OutboundDeliveryResult::DryRun;
        }

        let (is_group, target_num) = match Self::parse_chat_target(chat_id) {
            Ok(v) => v,
            Err(e) => {
                return OutboundDeliveryResult::Failed {
                    reason: e.to_string(),
                }
            }
        };
        let (action, params) = if is_group {
            (
                "send_group_msg",
                json!({ "group_id": target_num, "message": segments }),
            )
        } else {
            (
                "send_private_msg",
                json!({ "user_id": target_num, "message": segments }),
            )
        };

        let now = now_millis();
        let channel_id = derive_presence_channel_id(&cfg.gateway);
        let lease = self.runtime.presence_lease_snapshot();
        let envelope =
            self.build_outbox_envelope(&cfg, action, chat_id, params.clone(), now, &lease);
        if let Err(reason) = envelope.validate_contract() {
            return OutboundDeliveryResult::Failed {
                reason: reason.to_string(),
            };
        }

        // P0-02：生产模式默认强制走 Core Outbox 唯一出站闸门，绝不静默回落直调 OneBot HTTP
        if should_route_via_core_outbox(&cfg) {
            let core_url_raw = self.runtime.core_url.read().clone();
            let core_url =
                match ensure_core_outbox_url_or_block(&self.runtime, &core_url_raw, chat_id) {
                    Ok(u) => u,
                    Err(blocked) => return blocked,
                };
            if let Err(reason) = envelope.validate_for_core_dispatch(&lease, now) {
                self.runtime.api_state.log_event(
                    "warn",
                    "outbox",
                    "OUTBOX_LEASE_BLOCKED",
                    &format!("Core Outbox 命令被单租约门禁阻断 ({chat_id}): {reason}"),
                    None,
                );
                return OutboundDeliveryResult::Failed {
                    reason: reason.to_string(),
                };
            }
            let reserve_id = match self.admit_outbound(chat_id, &cfg) {
                Ok(r) => r,
                Err(e) => {
                    return OutboundDeliveryResult::Failed {
                        reason: e.to_string(),
                    }
                }
            };
            let soul_token = self.runtime.read_core_auth_token();
            let out = post_core_outbox_envelope(
                &self.runtime,
                &core_url,
                soul_token.as_deref(),
                &envelope,
            )
            .await;
            match &out {
                OutboundDeliveryResult::Sent { .. } => {
                    self.settle_outbound(reserve_id.as_deref(), DeliveryOutcome::Sent);
                    self.runtime.sent_today.fetch_add(1, Ordering::Relaxed);
                }
                OutboundDeliveryResult::Queued { .. } => {
                    self.settle_outbound(reserve_id.as_deref(), DeliveryOutcome::Queued);
                }
                OutboundDeliveryResult::Unconfirmed { .. } => {
                    self.settle_outbound(reserve_id.as_deref(), DeliveryOutcome::Uncertain);
                }
                OutboundDeliveryResult::Failed { .. } | OutboundDeliveryResult::DryRun => {
                    self.settle_outbound(reserve_id.as_deref(), DeliveryOutcome::Failed);
                }
            }
            return out;
        }

        // 仅编译期 #[cfg(test)] 单元测试桩允许直调本地 mock OneBot；生产二进制物理上不可达此处
        #[cfg(not(test))]
        {
            let _ = (channel_id, target_num, is_group, params, note);
            self.runtime.api_state.log_event(
                "warn",
                "outbox",
                "OUTBOX_BYPASS_BLOCKED",
                &format!("生产模式禁止绕过 Core Outbox 直发 OneBot ({chat_id})"),
                None,
            );
            OutboundDeliveryResult::Failed {
                reason: "core_outbox_required".to_string(),
            }
        }

        #[cfg(test)]
        {
            if let Some(reason) = self.runtime.outbound_lease_block_reason(&channel_id, now) {
                self.runtime.api_state.log_event(
                    "warn",
                    "outbox",
                    "OUTBOX_LEASE_BLOCKED",
                    &format!("出站消息被通道单租约门禁阻断 ({chat_id}): {reason}"),
                    None,
                );
                return OutboundDeliveryResult::Failed {
                    reason: reason.to_string(),
                };
            }

            let reserve_id = match self.admit_outbound(chat_id, &cfg) {
                Ok(r) => r,
                Err(e) => {
                    return OutboundDeliveryResult::Failed {
                        reason: e.to_string(),
                    }
                }
            };
            let client = self.runtime.onebot.current();
            let res = if is_group {
                client.send_group_msg(target_num, segments).await
            } else {
                client.send_private_msg(target_num, segments).await
            };

            match res {
                Ok(mid) => {
                    self.settle_outbound(reserve_id.as_deref(), DeliveryOutcome::Sent);
                    self.runtime.sent_today.fetch_add(1, Ordering::Relaxed);
                    OutboundDeliveryResult::Sent {
                        message_id: Some(mid),
                        external_message_id: None,
                    }
                }
                Err(err) if err.is_transport() => {
                    if let Some(qid) = self
                        .enqueue_transport_fallback(action, chat_id, segments, params, note)
                        .await
                    {
                        self.settle_outbound(reserve_id.as_deref(), DeliveryOutcome::Queued);
                        OutboundDeliveryResult::Queued { queue_id: qid }
                    } else {
                        self.settle_outbound(reserve_id.as_deref(), DeliveryOutcome::Failed);
                        OutboundDeliveryResult::Failed {
                            reason: err.to_string(),
                        }
                    }
                }
                Err(err) if err.is_uncertain() => {
                    self.settle_outbound(reserve_id.as_deref(), DeliveryOutcome::Uncertain);
                    OutboundDeliveryResult::Unconfirmed {
                        reason: err.to_string(),
                    }
                }
                Err(err) => {
                    self.settle_outbound(reserve_id.as_deref(), DeliveryOutcome::Failed);
                    OutboundDeliveryResult::Failed {
                        reason: err.to_string(),
                    }
                }
            }
        }
    }

    /// 诚实五态戳一戳出站入口（P0-02 + P1-13）。
    pub async fn dispatch_poke_honest(
        &self,
        chat_id: &str,
        user_id: &str,
    ) -> OutboundDeliveryResult {
        let cfg = self.runtime.api_state.config.read().clone();
        if cfg.dry_run {
            self.runtime.api_state.log_event(
                "info",
                "chat",
                "DRY_RUN_POKE",
                &format!("试运行模式拦截戳一戳（未送达） -> {chat_id} ({user_id})"),
                None,
            );
            return OutboundDeliveryResult::DryRun;
        }
        let (is_group, target_num) = match Self::parse_chat_target(chat_id) {
            Ok(v) => v,
            Err(e) => {
                return OutboundDeliveryResult::Failed {
                    reason: e.to_string(),
                }
            }
        };
        let uid = match user_id.trim().parse::<u64>() {
            Ok(u) => u,
            Err(_) => {
                return OutboundDeliveryResult::Failed {
                    reason: format!("bad_target:{user_id}"),
                }
            }
        };

        let now = now_millis();
        let channel_id = derive_presence_channel_id(&cfg.gateway);
        let params = if is_group {
            json!({ "group_id": target_num, "user_id": uid })
        } else {
            json!({ "user_id": uid })
        };
        let lease = self.runtime.presence_lease_snapshot();
        let envelope = self.build_outbox_envelope(&cfg, "send_poke", chat_id, params, now, &lease);
        if let Err(reason) = envelope.validate_contract() {
            return OutboundDeliveryResult::Failed {
                reason: reason.to_string(),
            };
        }

        if should_route_via_core_outbox(&cfg) {
            let core_url_raw = self.runtime.core_url.read().clone();
            let core_url =
                match ensure_core_outbox_url_or_block(&self.runtime, &core_url_raw, chat_id) {
                    Ok(u) => u,
                    Err(blocked) => return blocked,
                };
            if let Err(reason) = envelope.validate_for_core_dispatch(&lease, now) {
                return OutboundDeliveryResult::Failed {
                    reason: reason.to_string(),
                };
            }
            let soul_token = self.runtime.read_core_auth_token();
            return post_core_outbox_envelope(
                &self.runtime,
                &core_url,
                soul_token.as_deref(),
                &envelope,
            )
            .await;
        }

        #[cfg(not(test))]
        {
            let _ = (channel_id, target_num, is_group, uid);
            self.runtime.api_state.log_event(
                "warn",
                "outbox",
                "OUTBOX_BYPASS_BLOCKED",
                &format!("生产模式禁止绕过 Core Outbox 发送戳一戳 ({chat_id})"),
                None,
            );
            OutboundDeliveryResult::Failed {
                reason: "core_outbox_required".to_string(),
            }
        }

        #[cfg(test)]
        {
            if let Some(reason) = self.runtime.outbound_lease_block_reason(&channel_id, now) {
                return OutboundDeliveryResult::Failed {
                    reason: reason.to_string(),
                };
            }

            let client = self.runtime.onebot.current();
            let gid_opt = is_group.then_some(target_num);
            match client.send_poke(gid_opt, uid).await {
                Ok(()) => OutboundDeliveryResult::Sent {
                    message_id: None,
                    external_message_id: None,
                },
                Err(err) if err.is_uncertain() => OutboundDeliveryResult::Unconfirmed {
                    reason: err.to_string(),
                },
                Err(err) => OutboundDeliveryResult::Failed {
                    reason: err.to_string(),
                },
            }
        }
    }

    /// 诚实五态动作出站入口（P0-02：强制 `OUTBOX_ALLOWED_ACTIONS` 白名单 + Core Outbox 唯一入口）。
    #[allow(dead_code)]
    pub async fn dispatch_action_honest(
        &self,
        action: &str,
        chat_id: &str,
        params: Value,
    ) -> OutboundDeliveryResult {
        if !is_allowed_outbox_action(action) {
            return OutboundDeliveryResult::Failed {
                reason: "action_not_whitelisted".to_string(),
            };
        }
        let cfg = self.runtime.api_state.config.read().clone();
        if cfg.dry_run {
            return OutboundDeliveryResult::DryRun;
        }
        let now = now_millis();
        let channel_id = derive_presence_channel_id(&cfg.gateway);
        let lease = self.runtime.presence_lease_snapshot();
        let envelope =
            self.build_outbox_envelope(&cfg, action, chat_id, params.clone(), now, &lease);
        if let Err(reason) = envelope.validate_contract() {
            return OutboundDeliveryResult::Failed {
                reason: reason.to_string(),
            };
        }

        if should_route_via_core_outbox(&cfg) {
            let core_url_raw = self.runtime.core_url.read().clone();
            let core_url =
                match ensure_core_outbox_url_or_block(&self.runtime, &core_url_raw, chat_id) {
                    Ok(u) => u,
                    Err(blocked) => return blocked,
                };
            if let Err(reason) = envelope.validate_for_core_dispatch(&lease, now) {
                return OutboundDeliveryResult::Failed {
                    reason: reason.to_string(),
                };
            }
            let soul_token = self.runtime.read_core_auth_token();
            return post_core_outbox_envelope(
                &self.runtime,
                &core_url,
                soul_token.as_deref(),
                &envelope,
            )
            .await;
        }

        #[cfg(not(test))]
        {
            let _ = (channel_id, params);
            self.runtime.api_state.log_event(
                "warn",
                "outbox",
                "OUTBOX_BYPASS_BLOCKED",
                &format!("生产模式禁止绕过 Core Outbox 执行动作 ({action})"),
                None,
            );
            OutboundDeliveryResult::Failed {
                reason: "core_outbox_required".to_string(),
            }
        }

        #[cfg(test)]
        {
            if let Some(reason) = self.runtime.outbound_lease_block_reason(&channel_id, now) {
                return OutboundDeliveryResult::Failed {
                    reason: reason.to_string(),
                };
            }

            let client = self.runtime.onebot.current();
            match client.call_action(action, params, None).await {
                Ok(_) => OutboundDeliveryResult::Sent {
                    message_id: None,
                    external_message_id: None,
                },
                Err(err) if err.is_uncertain() => OutboundDeliveryResult::Unconfirmed {
                    reason: err.to_string(),
                },
                Err(err) => OutboundDeliveryResult::Failed {
                    reason: err.to_string(),
                },
            }
        }
    }
}

impl OutboxGateway for OneBotOutboxGateway {
    fn egress_mode(&self) -> EgressMode {
        let cfg = self.runtime.api_state.config.read();
        if cfg.dry_run || cfg.effective_http_url().is_empty() {
            EgressMode::Off
        } else {
            EgressMode::OnebotHttp
        }
    }

    fn send_segments<'a>(
        &'a self,
        chat_id: &'a str,
        segments: &'a [OneBotSegment],
        note: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Option<i64>, OutboxGatewayError>> + Send + 'a>> {
        Box::pin(async move {
            match self.dispatch_segments_honest(chat_id, segments, note).await {
                OutboundDeliveryResult::Sent { message_id, .. } => Ok(message_id),
                OutboundDeliveryResult::DryRun => Ok(None),
                OutboundDeliveryResult::Queued { queue_id } => Err(
                    OutboxGatewayError::Unavailable(format!("queued_not_delivered:{queue_id}")),
                ),
                OutboundDeliveryResult::Unconfirmed { reason } => Err(
                    OutboxGatewayError::Unavailable(format!("unconfirmed:{reason}")),
                ),
                OutboundDeliveryResult::Failed { reason } => {
                    Err(OutboxGatewayError::Unavailable(reason))
                }
            }
        })
    }

    fn send_poke<'a>(
        &'a self,
        chat_id: &'a str,
        user_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), OutboxGatewayError>> + Send + 'a>> {
        Box::pin(async move {
            match self.dispatch_poke_honest(chat_id, user_id).await {
                OutboundDeliveryResult::Sent { .. } | OutboundDeliveryResult::DryRun => Ok(()),
                OutboundDeliveryResult::Queued { queue_id } => Err(
                    OutboxGatewayError::Unavailable(format!("queued_not_delivered:{queue_id}")),
                ),
                OutboundDeliveryResult::Unconfirmed { reason } => Err(
                    OutboxGatewayError::Unavailable(format!("unconfirmed:{reason}")),
                ),
                OutboundDeliveryResult::Failed { reason } => {
                    Err(OutboxGatewayError::Unavailable(reason))
                }
            }
        })
    }

    fn act<'a>(
        &'a self,
        action: &'a str,
        params: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, OutboxGatewayError>> + Send + 'a>> {
        Box::pin(async move {
            if !is_allowed_outbox_action(action) {
                return Err(OutboxGatewayError::Rejected {
                    action: action.to_string(),
                    reason: "action_not_whitelisted".to_string(),
                });
            }
            let cfg = self.runtime.api_state.config.read().clone();
            if cfg.dry_run {
                return Ok(json!({ "dryRun": true, "action": action }));
            }
            let now = now_millis();
            let channel_id = derive_presence_channel_id(&cfg.gateway);
            if should_route_via_core_outbox(&cfg) {
                let core_url_raw = self.runtime.core_url.read().clone();
                let core_url =
                    match ensure_core_outbox_url_or_block(&self.runtime, &core_url_raw, action) {
                        Ok(u) => u,
                        Err(_) => {
                            return Err(OutboxGatewayError::Rejected {
                                action: action.to_string(),
                                reason: "core_outbox_required".to_string(),
                            });
                        }
                    };
                let lease = self.runtime.presence_lease_snapshot();
                let envelope = self.build_outbox_envelope(
                    &cfg,
                    action,
                    &format!("channel:{channel_id}"),
                    params,
                    now,
                    &lease,
                );
                if let Err(reason) = envelope.validate_for_core_dispatch(&lease, now) {
                    return Err(OutboxGatewayError::Rejected {
                        action: action.to_string(),
                        reason: reason.to_string(),
                    });
                }
                let soul_token = self.runtime.read_core_auth_token();
                return match post_core_outbox_envelope(
                    &self.runtime,
                    &core_url,
                    soul_token.as_deref(),
                    &envelope,
                )
                .await
                {
                    OutboundDeliveryResult::Sent { message_id, .. } => {
                        Ok(json!({ "state": "sent", "messageId": message_id }))
                    }
                    OutboundDeliveryResult::DryRun => Ok(json!({ "state": "dry_run" })),
                    OutboundDeliveryResult::Queued { queue_id } => {
                        Ok(json!({ "state": "queued", "queueId": queue_id }))
                    }
                    OutboundDeliveryResult::Unconfirmed { reason } => Err(
                        OutboxGatewayError::Unavailable(format!("unconfirmed:{reason}")),
                    ),
                    OutboundDeliveryResult::Failed { reason } => {
                        Err(OutboxGatewayError::Unavailable(reason))
                    }
                };
            }
            #[cfg(not(test))]
            {
                let _ = (channel_id, params);
                self.runtime.api_state.log_event(
                    "warn",
                    "outbox",
                    "OUTBOX_BYPASS_BLOCKED",
                    &format!("生产模式禁止绕过 Core Outbox 执行 act ({action})"),
                    None,
                );
                Err(OutboxGatewayError::Rejected {
                    action: action.to_string(),
                    reason: "core_outbox_required".to_string(),
                })
            }
            #[cfg(test)]
            {
                if let Some(reason) = self.runtime.outbound_lease_block_reason(&channel_id, now) {
                    return Err(OutboxGatewayError::Rejected {
                        action: action.to_string(),
                        reason: reason.to_string(),
                    });
                }
                let client = self.runtime.onebot.current();
                client
                    .call_action(action, params, None)
                    .await
                    .map_err(|e| OutboxGatewayError::Unavailable(e.to_string()))
            }
        })
    }
}

impl agent_soul_aurabot::http_api::TestSendGateway for OneBotOutboxGateway {
    fn send_test<'a>(
        &'a self,
        chat_id: &'a str,
        text: &'a str,
    ) -> Pin<Box<dyn Future<Output = Value> + Send + 'a>> {
        Box::pin(async move {
            let segments = [OneBotSegment::text(text.to_string())];
            self.send_test_segments(chat_id, &segments, "test-send")
                .await
        })
    }

    fn send_test_segments<'a>(
        &'a self,
        chat_id: &'a str,
        segments: &'a [OneBotSegment],
        label: &'a str,
    ) -> Pin<Box<dyn Future<Output = Value> + Send + 'a>> {
        Box::pin(async move {
            let cfg = self.runtime.api_state.config.read().clone();
            let core_outbox = should_route_via_core_outbox(&cfg);
            match self
                .dispatch_segments_honest(chat_id, segments, label)
                .await
            {
                OutboundDeliveryResult::Sent {
                    message_id,
                    external_message_id,
                } => {
                    json!({"state":"sent", "coreOutbox":core_outbox, "externalMessageId":external_message_id, "messageId":message_id})
                }
                OutboundDeliveryResult::Queued { queue_id } => {
                    json!({"state":"queued", "reason":queue_id})
                }
                OutboundDeliveryResult::Unconfirmed { reason } => {
                    json!({"state":"unconfirmed", "reason":reason})
                }
                OutboundDeliveryResult::Failed { reason } => {
                    json!({"state":"unconfirmed", "reason":reason})
                }
                OutboundDeliveryResult::DryRun => {
                    json!({"state":"unconfirmed", "reason":"dry_run"})
                }
            }
        })
    }
}

/// 立即冲刷 `LocalOutboxQueue` 并同步清理 SQLite `outbox_queue` 表（P0-02 单租约 + 白名单硬门禁）。
///
/// 无有效且通道匹配的 `rust_connector` Presence 租约时，严禁产生任何外部 OneBot 副作用。
pub async fn flush_outbox(runtime: &AurabotRuntimeState) -> (usize, usize, usize) {
    let cfg = runtime.api_state.config.read().clone();
    if cfg.dry_run || cfg.effective_http_url().is_empty() {
        let left = runtime.outbox.lock().await.len();
        return (0, 0, left);
    }

    let now = now_millis();
    let channel_id = derive_presence_channel_id(&cfg.gateway);
    let lease = runtime.presence_lease_snapshot();
    // P0-02：定时/重连补发队列无条件要求持有与当前通道匹配且未过期的活跃 Rust 租约
    if !lease.can_rust_consume_channel(&channel_id, now) {
        let left = runtime.outbox.lock().await.len();
        if left > 0 {
            let reason = lease
                .fail_closed_reason_for_channel(&channel_id, now)
                .unwrap_or("lease_unacquired");
            runtime.api_state.log_event(
                "warn",
                "outbox",
                "OUTBOX_FLUSH_LEASE_BLOCKED",
                &format!(
                    "拦截无租约/租约失效的本地补发冲刷（channel={channel_id}, reason={reason}, left={left}）"
                ),
                None,
            );
        }
        return (0, 0, left);
    }

    let route_via_core = should_route_via_core_outbox(&cfg);
    let core_url_raw = runtime.core_url.read().clone();
    if route_via_core {
        if ensure_core_outbox_url_or_block(runtime, &core_url_raw, "flush_outbox").is_err() {
            let left = runtime.outbox.lock().await.len();
            return (0, 0, left);
        }
    }
    let soul_token = runtime.read_core_auth_token();
    #[cfg(test)]
    let client = runtime.onebot.current();
    let report = {
        let mut q = runtime.outbox.lock().await;
        if q.is_empty() {
            let _ = runtime.api_state.storage.prune_expired_outbox(now);
            return (0, 0, 0);
        }
        q.flush(now, |item| {
            #[cfg(test)]
            let client = client.clone();
            let channel_c = channel_id.clone();
            let core_url_c = core_url_raw.clone();
            let token_c = soul_token.clone();
            let runtime_c = runtime.clone();
            let id = item.id.clone();
            let chat_id = item.chat_id.clone();
            let action = item.action.clone();
            let params = item.params.clone();
            async move {
                let lease_c = runtime_c.presence_lease_snapshot();
                let effective_instance_id = if lease_c.instance_id.trim().is_empty() {
                    runtime_c.instance_id.clone()
                } else {
                    lease_c.instance_id.clone()
                };
                let effective_runtime = {
                    let rt = lease_c.effective_runtime().trim();
                    if rt.is_empty() {
                        PRESENCE_OWNER_RUST_CONNECTOR.to_string()
                    } else {
                        rt.to_string()
                    }
                };
                let envelope = CoreOutboxEnvelope::new(
                    id.clone(),
                    format!("flush:{id}"),
                    channel_c,
                    chat_id,
                    action.clone(),
                    lease_c.lease_epoch,
                    format!("trace-flush-{id}"),
                    now,
                    false,
                    params.clone(),
                )
                .with_runtime(effective_runtime)
                .with_lease_snapshot(effective_instance_id, lease_c.lease_handle.clone());
                if let Err(reason) = envelope.validate_for_core_dispatch(&lease_c, now_millis()) {
                    return Err(agent_soul_aurabot::onebot::OneBotError::Api {
                        retcode: -403,
                        message: format!("outbox_envelope_rejected:{reason}"),
                    });
                }
                if route_via_core {
                    match post_core_outbox_envelope(
                        &runtime_c,
                        &core_url_c,
                        token_c.as_deref(),
                        &envelope,
                    )
                    .await
                    {
                        OutboundDeliveryResult::Sent { message_id, .. } => {
                            Ok(json!({ "state": "sent", "messageId": message_id }))
                        }
                        OutboundDeliveryResult::Unconfirmed { reason } => {
                            Err(agent_soul_aurabot::onebot::OneBotError::Uncertain(reason))
                        }
                        OutboundDeliveryResult::Queued { queue_id } => {
                            Err(agent_soul_aurabot::onebot::OneBotError::Transport(format!(
                                "core_outbox_still_queued:{queue_id}"
                            )))
                        }
                        OutboundDeliveryResult::DryRun => Ok(json!({ "state": "dry_run" })),
                        OutboundDeliveryResult::Failed { reason } => {
                            Err(agent_soul_aurabot::onebot::OneBotError::Transport(reason))
                        }
                    }
                } else {
                    #[cfg(not(test))]
                    {
                        Err(agent_soul_aurabot::onebot::OneBotError::Api {
                            retcode: -403,
                            message: "core_outbox_required".to_string(),
                        })
                    }
                    #[cfg(test)]
                    {
                        client.call_action(&action, params, None).await
                    }
                }
            }
        })
        .await
    };

    // 将仍留在队列中的 ID 与 SQLite 保持同步（删除已发/已丢弃记录）
    let remaining_ids: HashSet<String> = {
        let q = runtime.outbox.lock().await;
        q.list().into_iter().map(|it| it.id).collect()
    };
    if let Ok(rows) = runtime.api_state.storage.list_outbox() {
        for r in rows {
            if !remaining_ids.contains(&r.id) {
                let _ = runtime.api_state.storage.delete_outbox(&r.id);
            }
        }
    }
    let _ = runtime.api_state.storage.prune_expired_outbox(now);

    if report.sent > 0 || report.dropped > 0 {
        runtime.api_state.log_event(
            "info",
            "outbox",
            "OUTBOX_FLUSHED",
            &format!(
                "断线补发队列冲刷完成（sent={}, dropped={}, left={}）",
                report.sent, report.dropped, report.left
            ),
            None,
        );
    }

    (report.sent, report.dropped, report.left)
}

/// 后台定时任务：
/// 1) 每 400ms 从 `ChatHub` 冲刷已就绪的 `TurnSnapshot` 并派发至有界每聊天串行任务；
/// 2) 每 10s 冲刷一次 `LocalOutboxQueue` 并顺便刷新 SnowLuma WebUI 可达缓存。
pub fn spawn_background_loops(
    runtime: AurabotRuntimeState,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    // 1. 400ms Turn Flush 循环
    let rt_turn = runtime.clone();
    let mut sd_turn = shutdown_rx.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_millis(TURN_FLUSH_INTERVAL_MS));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    if *sd_turn.borrow() {
                        break;
                    }
                    let cfg = rt_turn.api_state.config.read().clone();
                    if !cfg.enabled {
                        continue;
                    }
                    let now = now_millis();
                    let turns = rt_turn.api_state.hub.flush_ready_turns(
                        &cfg,
                        |chat| format!("aurabot:{}", chat.chat_id),
                        now,
                    );
                    for turn in turns {
                        let rt_job = rt_turn.clone();
                        tokio::spawn(async move {
                            process_turn_serialized(rt_job, turn).await;
                        });
                    }
                }
                changed = sd_turn.changed() => {
                    if changed.is_err() || *sd_turn.borrow() {
                        break;
                    }
                }
            }
        }
    });

    // 2. 10s Outbox 补发 + SnowLuma WebUI 状态轻探活循环
    let rt_outbox = runtime.clone();
    let mut sd_outbox = shutdown_rx.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(OUTBOX_FLUSH_INTERVAL_SECS));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    if *sd_outbox.borrow() {
                        break;
                    }
                    let _ = flush_outbox(&rt_outbox).await;
                    rt_outbox.refresh_snowluma_probe_bg().await;
                }
                changed = sd_outbox.changed() => {
                    if changed.is_err() || *sd_outbox.borrow() {
                        break;
                    }
                }
            }
        }
    });

    // 3. 60s Tier 1 定时调度循环：
    //    - MemoryFileStore::consolidate（按 memory.consolidate_times 触发，尊重 cost.off_peak）
    //    - DiaryStore::save（消费统一情绪状态 SSOT，遵守 window_start/end、times_per_day、min_gap_minutes）
    //    - speak_up 主动搭话（遵守 awake_from/awake_to、idle_minutes、min_interval_minutes、max_per_day、情绪低落抑制）
    let rt_sched = runtime;
    tokio::spawn(async move {
        let mut last_consolidate_slot: Option<String> = None;
        let mut speak_up_day: String = String::new();
        let mut speak_up_count_today: u32 = 0;
        let mut last_speak_up_ms: u64 = 0;
        let mut ticker = tokio::time::interval(Duration::from_secs(60));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // 跳过启动瞬间首跳，避免冷启动抢 IO
        ticker.tick().await;
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                    run_tier1_scheduler_tick(
                        &rt_sched,
                        now_millis(),
                        &mut last_consolidate_slot,
                        &mut speak_up_day,
                        &mut speak_up_count_today,
                        &mut last_speak_up_ms,
                    ).await;
                }
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }
    });
}

fn local_day_hhmm_hour(now_ms: u64) -> (String, String, u8, u32) {
    // 简化 UTC+8 本地墙钟计算（零额外 crate 依赖，避免在 kernel 新增 chrono）
    let cst_secs = (now_ms / 1000) + 8 * 3600;
    let day_num = cst_secs / 86_400;
    let sec_of_day = cst_secs % 86_400;
    let hour = (sec_of_day / 3600) as u8;
    let min = ((sec_of_day % 3600) / 60) as u8;
    let mins_of_day = (hour as u32) * 60 + (min as u32);
    (
        format!("d{day_num}"),
        format!("{hour:02}:{min:02}"),
        hour,
        mins_of_day,
    )
}

fn parse_hhmm_minutes(hhmm: &str, default_mins: u32) -> u32 {
    if let Some((h, m)) = hhmm.trim().split_once(':') {
        if let (Ok(hh), Ok(mm)) = (h.parse::<u32>(), m.parse::<u32>()) {
            if hh <= 23 && mm <= 59 {
                return hh * 60 + mm;
            }
        }
    }
    default_mins
}

fn is_off_peak_hour(hour: u8) -> bool {
    !(8..22).contains(&hour)
}

fn in_awake_window(hour: u8, from: u8, to: u8) -> bool {
    if from == to {
        return true;
    }
    if from < to {
        hour >= from && hour < to
    } else {
        hour >= from || hour < to
    }
}

async fn run_tier1_scheduler_tick(
    runtime: &AurabotRuntimeState,
    now_ms: u64,
    last_consolidate_slot: &mut Option<String>,
    speak_up_day: &mut String,
    speak_up_count_today: &mut u32,
    last_speak_up_ms: &mut u64,
) {
    let cfg = runtime.api_state.config.read().clone();
    let (day_key, hhmm, hour, mins_of_day) = local_day_hhmm_hour(now_ms);
    if *speak_up_day != day_key {
        *speak_up_day = day_key.clone();
        *speak_up_count_today = 0;
    }

    // (a) MemoryFileStore::consolidate 定时整合
    if cfg.memory.enabled && cfg.memory.daily_consolidate {
        let off_peak_ok = !cfg.cost.off_peak || is_off_peak_hour(hour);
        if off_peak_ok
            && cfg
                .memory
                .consolidate_times
                .iter()
                .any(|t| t.trim() == hhmm)
        {
            let slot_key = format!("{day_key}@{hhmm}");
            if last_consolidate_slot.as_deref() != Some(slot_key.as_str()) {
                *last_consolidate_slot = Some(slot_key);
                let mem_store = MemoryFileStore::new(runtime.aurabot_dir.join("memories.json"));
                if let Ok(report) = mem_store.consolidate(now_ms, 500) {
                    runtime.api_state.log_event(
                        "info",
                        "memory",
                        "MEMORY_CONSOLIDATED",
                        &format!(
                            "定时记忆整合完成（{} -> {}, deduped={}, pruned={}）",
                            report.before, report.after, report.deduped, report.pruned_expired
                        ),
                        None,
                    );
                }
            }
        }
    }

    // 读取统一情绪状态 SSOT（供 Diary 与 speak_up 共同消费）
    let emotion_store = UnifiedEmotionStore::for_aurabot_dir(&runtime.aurabot_dir);
    let emotion = emotion_store.snapshot(&cfg, now_ms);

    // (b) DiaryStore::save 定时调度器（消费统一情绪状态）
    if cfg.diary.enabled && cfg.diary.times_per_day > 0 {
        let win_start = parse_hhmm_minutes(&cfg.diary.window_start, 10 * 60);
        let win_end = parse_hhmm_minutes(&cfg.diary.window_end, 23 * 60 + 30);
        let in_window = mins_of_day >= win_start && mins_of_day <= win_end;
        if in_window {
            let diary_store = DiaryStore::new(runtime.aurabot_dir.join("diary.json"));
            let mut st = diary_store.load();
            if st.plan.day != day_key {
                st.plan.day = day_key.clone();
                st.plan.done.clear();
            }
            let last_diary_at = st.history.first().map(|e| e.at).unwrap_or(0);
            let gap_ok =
                now_ms.saturating_sub(last_diary_at) >= u64::from(cfg.diary.min_gap_minutes) * 60_000;
            if (st.plan.done.len() as u32) < cfg.diary.times_per_day && gap_ok {
                let reason_note = if emotion.reason.trim().is_empty() {
                    String::new()
                } else {
                    format!("（因为「{}」）", emotion.reason.trim())
                };
                let content = format!(
                    "今天心情是「{}」（{}分）{}，记下一条陪伴小日记。",
                    emotion.label, emotion.value, reason_note
                );
                let mut entry = DiaryEntry {
                    at: now_ms,
                    content: content.clone(),
                    tid: None,
                    ok: true,
                    dry_run: cfg.dry_run,
                    visibility: Some(cfg.diary.visibility.clone()),
                    deleted_at: None,
                    extra: Default::default(),
                };
                if !cfg.dry_run && cfg.qzone_social.enabled {
                    let gw = OneBotOutboxGateway::new(runtime.clone(), OutboundCause::Background);
                    if let Ok(res) = gw
                        .act(
                            "send_qzone_msg",
                            json!({ "content": content, "visibility": cfg.diary.visibility }),
                        )
                        .await
                    {
                        entry.tid = res
                            .get("tid")
                            .and_then(Value::as_str)
                            .map(ToString::to_string);
                    }
                }
                st.plan.done.push(mins_of_day);
                st.history.insert(0, entry);
                st.history.truncate(200);
                if diary_store.save(&st).is_ok() {
                    runtime.api_state.log_event(
                        "info",
                        "diary",
                        "DIARY_SCHEDULED_SAVED",
                        &format!(
                            "定时日记已保存（mood={} {}, dryRun={}）",
                            emotion.label, emotion.value, cfg.dry_run
                        ),
                        None,
                    );
                }
            }
        }
    }

    // (c) speak_up 主动搭话调度器（限流 + 清醒窗口 + 情绪低落抑制）
    if cfg.enabled
        && cfg.speak_up.enabled
        && cfg.speak_up.max_per_day > 0
        && !cfg.owner_qq.trim().is_empty()
        && emotion.allow_proactive
        && in_awake_window(hour, cfg.speak_up.awake_from, cfg.speak_up.awake_to)
        && *speak_up_count_today < cfg.speak_up.max_per_day
    {
        let min_gap_ms = u64::from(cfg.speak_up.min_interval_minutes) * 60_000;
        let idle_ms = u64::from(cfg.speak_up.idle_minutes) * 60_000;
        let owner_chat_id = format!("private:{}", cfg.owner_qq.trim());
        let last_owner_msg_ms = runtime
            .api_state
            .hub
            .recent_history(&owner_chat_id)
            .into_iter()
            .rev()
            .find(|m| !m.is_self)
            .map(|m| m.timestamp_ms)
            .unwrap_or(0);
        let idle_ok =
            last_owner_msg_ms > 0 && now_ms.saturating_sub(last_owner_msg_ms) >= idle_ms;
        let interval_ok = now_ms.saturating_sub(*last_speak_up_ms) >= min_gap_ms;
        if idle_ok && interval_ok {
            let line = if emotion.value >= 75 {
                "在忙吗？我刚才突然想到你，来打个招呼呀~"
            } else {
                "有一会儿没说话啦，休息一下喝口水吧。"
            };
            let gw = OneBotOutboxGateway::new(runtime.clone(), OutboundCause::Background);
            let segs = [OneBotSegment::text(line)];
            let outcome = gw
                .dispatch_segments_honest(&owner_chat_id, &segs, "[主动搭话]")
                .await;
            if matches!(
                outcome,
                OutboundDeliveryResult::Sent { .. } | OutboundDeliveryResult::DryRun
            ) {
                *last_speak_up_ms = now_ms;
                *speak_up_count_today = speak_up_count_today.saturating_add(1);
                runtime.api_state.log_event(
                    "info",
                    "speak_up",
                    "SPEAK_UP_TRIGGERED",
                    &format!(
                        "主动搭话触发（count={}/{}, dryRun={}）",
                        *speak_up_count_today, cfg.speak_up.max_per_day, cfg.dry_run
                    ),
                    None,
                );
            }
        }
    }
}

/// 对同一 `chat_id` 串行执行、跨聊天受信号量有界并发执行的回合处理器。
pub async fn process_turn_serialized(runtime: AurabotRuntimeState, turn: TurnSnapshot) {
    let chat_lock = runtime.chat_lock_for(&turn.chat.chat_id);
    let _chat_guard = chat_lock.lock().await;
    let Ok(_permit) = runtime.turn_semaphore.clone().acquire_owned().await else {
        let cfg = runtime.api_state.config.read().clone();
        runtime
            .api_state
            .hub
            .finish_turn(&cfg, &turn.session_id, false, now_millis());
        return;
    };

    runtime.touch_active_session(&turn.chat.chat_id);
    let delivered = execute_turn_once(&runtime, &turn).await;
    let cfg = runtime.api_state.config.read().clone();
    runtime
        .api_state
        .hub
        .finish_turn(&cfg, &turn.session_id, delivered, now_millis());
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CoreTurnUsage {
    #[serde(default)]
    prompt_tokens: u64,
    #[serde(default)]
    completion_tokens: u64,
    #[serde(default)]
    cached_tokens: u64,
    #[serde(default)]
    total_tokens: u64,
    #[serde(default)]
    cost_usd: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CoreTurnResponse {
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    reply: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    usage: Option<CoreTurnUsage>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    generated_images: Vec<String>,
}

fn is_image_gen_ready(cfg: &AurabotConfig) -> bool {
    let disabled_imagegen = cfg
        .modules
        .iter()
        .any(|(k, v)| k.trim().eq_ignore_ascii_case("imagegen") && !v.enabled);
    if disabled_imagegen {
        return false;
    }
    let ig = &cfg.image_gen;
    (ig.enabled
        && ((!ig.base_url.trim().is_empty()
            && (!ig.model.trim().is_empty()
                || ig.models.iter().any(|m| !m.trim().is_empty())))
            || !ig.custom.url.trim().is_empty()
            || ig.provider.eq_ignore_ascii_case("codex")))
        || cfg.local.image
}

fn read_core_soul_token(kernel_data_dir: &Path) -> Option<String> {
    for env_key in ["AGENT_SOUL_TOKEN", "SOUL_AUTH_TOKEN"] {
        if let Ok(raw) = std::env::var(env_key) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    let token_path = kernel_data_dir.join("token.txt");
    if let Ok(raw) = fs::read_to_string(&token_path) {
        let trimmed = raw.trim_start_matches('\u{FEFF}').trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

async fn call_core_aurabot_turn(
    core_base_url: &str,
    soul_token: Option<&str>,
    payload: &Value,
) -> Result<CoreTurnResponse, String> {
    let base = core_base_url.trim().trim_end_matches('/');
    let endpoint = format!("{base}/api/internal/aurabot/turn");
    let parsed = parse_loopback_http_url(&endpoint)?;

    let body_bytes = serde_json::to_vec(payload).map_err(|e| format!("序列化请求失败: {e}"))?;
    let mut req_builder = http::Request::builder()
        .method(Method::POST)
        .uri(&parsed.path_and_query)
        .header("host", &parsed.host_header)
        .header("content-type", "application/json")
        .header("accept", "application/json")
        .header("content-length", body_bytes.len().to_string());
    if let Some(tok) = soul_token {
        if !tok.is_empty() {
            req_builder = req_builder.header("x-soul-token", tok);
        }
    }
    let req = req_builder
        .body(Full::new(Bytes::from(body_bytes)))
        .map_err(|e| format!("构造 HTTP 请求失败: {e}"))?;

    let timeout_dur = Duration::from_secs(CORE_TURN_TIMEOUT_SECS);
    let fut = async {
        let stream = connect_loopback(&parsed, Duration::from_secs(5))
            .await
            .map_err(|e| format!("连接 AgentSoul Core 失败: {e}"))?;
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
            .await
            .map_err(|e| format!("HTTP 握手失败: {e}"))?;
        tokio::spawn(async move {
            let _ = conn.await;
        });

        let resp = sender
            .send_request(req)
            .await
            .map_err(|e| format!("发送回合推理请求失败: {e}"))?;
        let status = resp.status();
        let bytes = resp
            .into_body()
            .collect()
            .await
            .map_err(|e| format!("读取 Core 响应失败: {e}"))?
            .to_bytes();
        let raw_text = String::from_utf8_lossy(&bytes).to_string();
        let parsed_resp: CoreTurnResponse = serde_json::from_str(&raw_text).map_err(|e| {
            let preview: String = raw_text.chars().take(200).collect();
            format!(
                "解析 Core 响应失败 (HTTP {}): {e} body={}",
                status.as_u16(),
                preview
            )
        })?;
        if !status.is_success() || !parsed_resp.ok {
            let err_msg = parsed_resp
                .error
                .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
            return Err(format!("Core 回合推理返回错误: {err_msg}"));
        }
        Ok(parsed_resp)
    };

    tokio::time::timeout(timeout_dur, fut)
        .await
        .map_err(|_| format!("Core 回合推理超时 ({CORE_TURN_TIMEOUT_SECS}s)"))?
}

fn build_disabled_modules(cfg: &AurabotConfig) -> HashSet<String> {
    cfg.modules
        .iter()
        .filter(|(_, m)| !m.enabled)
        .map(|(k, _)| k.clone())
        .collect()
}

/// 纯静态系统提示词（人设 + 规则），严禁掺入每轮变化的心情/记忆以保障 Prefix-Cache Slot ③ 命中率。
fn build_static_system_prompt_parts(
    persona_body: &str,
    cfg: &AurabotConfig,
    turn: &TurnSnapshot,
) -> String {
    let is_owner_private = turn.chat.kind == ChatKind::Private && turn.turn_has_owner;
    let rules_kind = if is_owner_private {
        RulesKind::Private
    } else {
        RulesKind::Social
    };
    let disabled = build_disabled_modules(cfg);
    let rules = render_rules_text(rules_kind, cfg, &disabled, &[]);

    let mut sections: Vec<String> = Vec::with_capacity(2);
    if !persona_body.trim().is_empty() {
        sections.push(persona_body.trim().to_string());
    }
    if !rules.trim().is_empty() {
        sections.push(rules);
    }
    sections.join("\n\n")
}

fn build_system_prompt(
    runtime: &AurabotRuntimeState,
    cfg: &AurabotConfig,
    turn: &TurnSnapshot,
) -> String {
    let persona_body = runtime
        .api_state
        .personas
        .current_text(&cfg.persona.current);
    build_static_system_prompt_parts(&persona_body, cfg, turn)
}

/// 动态回合上下文（心情 + 记忆召回），走独立 `dynamicContext` 字段注入 `<runtime_tail>`，不击穿静态前缀缓存。
fn build_dynamic_context_from_dir(
    aurabot_dir: &Path,
    cfg: &AurabotConfig,
    turn: &TurnSnapshot,
    now_ms: u64,
) -> String {
    let mut sections: Vec<String> = Vec::with_capacity(2);

    // 统一情绪行（Core SSOT: companion-mood.json）
    let emotion_store = UnifiedEmotionStore::for_aurabot_dir(aurabot_dir);
    let mood_line = emotion_store.context_line(cfg, now_ms);
    if !mood_line.trim().is_empty() {
        sections.push(mood_line.trim().to_string());
    }

    // 轻量记忆召回
    if cfg.memory.enabled && cfg.memory.recall_count > 0 {
        let mem_store = MemoryFileStore::new(aurabot_dir.join("memories.json"));
        let recalled = mem_store.recall(
            &turn.prompt_text,
            Some(&turn.chat.chat_id),
            cfg.memory.recall_count as usize,
        );
        if !recalled.is_empty() {
            let mem_lines: Vec<String> = recalled
                .into_iter()
                .map(|m| format!("- {}", m.text.trim()))
                .collect();
            sections.push(format!("【相关长期记忆】\n{}", mem_lines.join("\n")));
        }
    }

    sections.join("\n\n")
}

fn build_dynamic_context(
    runtime: &AurabotRuntimeState,
    cfg: &AurabotConfig,
    turn: &TurnSnapshot,
) -> String {
    build_dynamic_context_from_dir(&runtime.aurabot_dir, cfg, turn, now_millis())
}

fn build_history_json(runtime: &AurabotRuntimeState, chat_id: &str) -> Vec<Value> {
    let Ok(mut logs) = runtime.api_state.storage.list_chat_logs(Some(chat_id), 20) else {
        return Vec::new();
    };
    logs.reverse();
    logs.into_iter()
        .filter(|entry| !entry.content.trim().is_empty())
        .map(|entry| {
            let role = if entry.role == "assistant" {
                "assistant"
            } else {
                "user"
            };
            let content = if role == "user" && !entry.sender_name.trim().is_empty() {
                format!("{}: {}", entry.sender_name.trim(), entry.content.trim())
            } else {
                entry.content.trim().to_string()
            };
            json!({ "role": role, "content": content })
        })
        .collect()
}

#[derive(Default)]
struct ParsedModelSpec {
    provider: Option<String>,
    model: Option<String>,
    /// `Some(Some(effort))` = 显式指定非 off；`Some(None)` = 显式指定 `"off"`；`None` = 未指定。
    reasoning_effort: Option<Option<String>>,
}

fn clean_non_empty(v: Option<&str>) -> Option<String> {
    v.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn parse_reasoning_effort_value(raw: &str) -> Option<Option<String>> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if t.eq_ignore_ascii_case("off") {
        Some(None)
    } else {
        Some(Some(t.to_string()))
    }
}

fn parse_model_override_entry(val: &Value) -> Option<ParsedModelSpec> {
    match val {
        Value::Null => None,
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return None;
            }
            if let Some((p, m)) = trimmed.split_once('/') {
                let p = clean_non_empty(Some(p));
                let m = clean_non_empty(Some(m));
                if p.is_none() && m.is_none() {
                    return None;
                }
                Some(ParsedModelSpec {
                    provider: p,
                    model: m,
                    reasoning_effort: None,
                })
            } else {
                Some(ParsedModelSpec {
                    provider: None,
                    model: Some(trimmed.to_string()),
                    reasoning_effort: None,
                })
            }
        }
        Value::Object(map) => {
            let provider = clean_non_empty(map.get("provider").and_then(Value::as_str));
            let model = clean_non_empty(map.get("model").and_then(Value::as_str));
            let effort = map
                .get("reasoningEffort")
                .or_else(|| map.get("reasoning_effort"))
                .and_then(Value::as_str)
                .and_then(parse_reasoning_effort_value);
            if provider.is_none() && model.is_none() && effort.is_none() {
                None
            } else {
                Some(ParsedModelSpec {
                    provider,
                    model,
                    reasoning_effort: effort,
                })
            }
        }
        _ => None,
    }
}

fn is_reserved_chat_models_key(k: &str) -> bool {
    matches!(
        k,
        "privates"
            | "groups"
            | "privateDefault"
            | "private_default"
            | "groupDefault"
            | "group_default"
    )
}

/// 对齐原版 AuraBot `chatModels.{privates, groups, privateDefault, groupDefault}` 的模型解析（兼容旧扁平键 `chatModels[chat_id]`），
/// 并仅透传非空且非 `"off"` 的 `reasoningEffort`。
fn resolve_model_override(cfg: &AurabotConfig, chat: &ChatTarget) -> Value {
    let mut chosen: Option<ParsedModelSpec> = None;

    if let Some(chat_models) = cfg
        .extra
        .get("chatModels")
        .or_else(|| cfg.extra.get("chat_models"))
        .and_then(Value::as_object)
    {
        // 1. 精确单聊/单群覆写（chatModels.privates / chatModels.groups）
        let nested_hit = match chat.kind {
            ChatKind::Private => chat_models
                .get("privates")
                .and_then(Value::as_object)
                .and_then(|privs| {
                    chat.user_id
                        .as_deref()
                        .and_then(|uid| privs.get(uid.trim()))
                        .or_else(|| privs.get(&chat.chat_id))
                })
                .and_then(parse_model_override_entry),
            ChatKind::Group => chat_models
                .get("groups")
                .and_then(Value::as_object)
                .and_then(|grps| {
                    chat.group_id
                        .as_deref()
                        .and_then(|gid| grps.get(gid.trim()))
                        .or_else(|| grps.get(&chat.chat_id))
                })
                .and_then(parse_model_override_entry),
            ChatKind::System => None,
        };

        // 2. 兼容旧扁平键 chatModels["group:123"] / chatModels["private:456"]
        let flat_hit = if nested_hit.is_none() && !is_reserved_chat_models_key(&chat.chat_id) {
            chat_models
                .get(&chat.chat_id)
                .and_then(parse_model_override_entry)
        } else {
            None
        };

        // 3. 按聊天类型默认（privateDefault / groupDefault）
        let kind_default_hit = if nested_hit.is_none() && flat_hit.is_none() {
            match chat.kind {
                ChatKind::Private => chat_models
                    .get("privateDefault")
                    .or_else(|| chat_models.get("private_default"))
                    .and_then(parse_model_override_entry),
                ChatKind::Group => chat_models
                    .get("groupDefault")
                    .or_else(|| chat_models.get("group_default"))
                    .and_then(parse_model_override_entry),
                ChatKind::System => None,
            }
        } else {
            None
        };

        chosen = nested_hit.or(flat_hit).or(kind_default_hit);
    }

    let global_provider = clean_non_empty(Some(&cfg.model.provider));
    let global_model = clean_non_empty(Some(&cfg.model.model));
    let global_effort = parse_reasoning_effort_value(&cfg.model.reasoning_effort);

    let (provider, model, effort) = match chosen {
        Some(spec) => {
            let (p, m) = if spec.provider.is_some() || spec.model.is_some() {
                (spec.provider, spec.model)
            } else {
                (global_provider, global_model)
            };
            let eff = match spec.reasoning_effort {
                Some(explicit) => explicit,
                None => global_effort.flatten(),
            };
            (p, m, eff)
        }
        None => (global_provider, global_model, global_effort.flatten()),
    };

    let mut obj = serde_json::Map::new();
    if let Some(p) = provider {
        obj.insert("provider".to_string(), Value::String(p));
    }
    if let Some(m) = model {
        obj.insert("model".to_string(), Value::String(m));
    }
    if let Some(eff) = effort {
        obj.insert("reasoningEffort".to_string(), Value::String(eff));
    }

    if obj.is_empty() {
        Value::Null
    } else {
        Value::Object(obj)
    }
}

fn normalize_vision_mode(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "on" => "on",
        "off" => "off",
        _ => "auto",
    }
}

#[derive(Debug, Clone, Default)]
struct CollectedTurnImages {
    images: Vec<EncodedTurnImage>,
    has_animated: bool,
    attempted_count: usize,
    failed_count: usize,
    failure_reasons: Vec<String>,
}

fn build_runtime_allowed_media_roots(aurabot_dir: &Path, cfg: &AurabotConfig) -> Vec<PathBuf> {
    let mut roots = resolve_allowed_media_roots(&[]);
    let mut push_unique = |p: PathBuf| {
        if !p.as_os_str().is_empty() && !roots.iter().any(|existing| existing == &p) {
            roots.push(p);
        }
    };
    push_unique(aurabot_dir.to_path_buf());
    let snowluma_dir = cfg.snowluma.dir.trim();
    if !snowluma_dir.is_empty() {
        push_unique(PathBuf::from(snowluma_dir));
    }
    roots
}

/// 脱敏日志中的图片源标识：剥离 HTTP(S) URL 的查询串（防止泄露 `rkey`/`token`/`sig` 等签名参数）并执行凭据脱敏。
fn redact_media_key_for_log(key: &str) -> String {
    let trimmed = key.trim();
    let base = if trimmed
        .as_bytes()
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case(b"http://"))
        || trimmed
            .as_bytes()
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case(b"https://"))
    {
        trimmed.split('?').next().unwrap_or(trimmed)
    } else {
        trimmed
    };
    redact_secrets(base, &[])
}

/// 将底层图片拉取错误归类为简明、零敏感信息（绝不泄露 URL/token/cookie/IP/本地路径）的中文原因。
fn sanitize_image_fetch_error(err: &str) -> String {
    let lower = err.to_ascii_lowercase();
    if err.contains("SSRF") || lower.contains("ssrf") {
        return "安全策略拦截了该图片地址".to_string();
    }
    if err.contains("超时") || lower.contains("timeout") || lower.contains("timed out") {
        return "图片下载超时".to_string();
    }
    if err.contains("上限") || err.contains("超限") {
        return "图片体积超过上限".to_string();
    }
    if err.contains("魔数") {
        return "下载内容不是有效图片格式".to_string();
    }
    if err.contains("受控媒体根目录") {
        return "本地图片缓存路径不在允许目录内".to_string();
    }
    if let Some(pos) = err.find("HTTP ") {
        if let Some(rest) = err.get(pos + 5..) {
            let code: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if code.len() == 3 {
                return format!("图片服务器返回 HTTP {code}");
            }
        }
    }
    if err.contains("DNS") || lower.contains("dns") {
        return "图片域名解析失败".to_string();
    }
    if err.contains("onebot.get_image") {
        return "QQ 网关未能返回该图片".to_string();
    }
    "图片拉取失败".to_string()
}

fn push_unique_reason(reasons: &mut Vec<String>, reason: String) {
    if reasons.len() < 3 && !reasons.iter().any(|r| r == &reason) {
        reasons.push(reason);
    }
}

fn format_inbound_image_failure_hint(
    attempted: usize,
    failed: usize,
    reasons: &[String],
) -> Option<String> {
    if attempted == 0 || failed == 0 {
        return None;
    }
    let reason_str = if reasons.is_empty() {
        "图片拉取失败".to_string()
    } else {
        reasons.join("；")
    };
    Some(format!(
        "【入站图片拉取提示】本回合对方发来了 {attempted} 张图片，但有 {failed} 张拉取失败（原因：{reason_str}），因此未进入视觉上下文也不可用作图生图参考；请如实告知对方当前未能获取到该图片，不要猜测画面内容。"
    ))
}

async fn collect_turn_images_with_client<F>(
    should_collect: bool,
    ssrf_mode: SsrfMode,
    allowed_media_roots: &[PathBuf],
    segments: &[InboundMediaSegment],
    onebot: Option<&OneBotClient>,
    total_timeout_secs: u64,
    mut on_warn: F,
) -> CollectedTurnImages
where
    F: FnMut(&str, String),
{
    if !should_collect || segments.is_empty() {
        return CollectedTurnImages::default();
    }

    // 先按 url/file 去重并钳制上限，保证 attempted_count / failed_count 准确统计
    let mut seen: HashSet<String> = HashSet::new();
    let mut unique_segs: Vec<(&InboundMediaSegment, String)> = Vec::new();
    for seg in segments {
        if unique_segs.len() >= MAX_TURN_IMAGES {
            break;
        }
        let dedup_key = seg
            .url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                let f = seg.file.trim();
                (!f.is_empty()).then_some(f)
            });
        let Some(key) = dedup_key else {
            continue;
        };
        if seen.insert(key.to_string()) {
            unique_segs.push((seg, key.to_string()));
        }
    }

    if unique_segs.is_empty() {
        return CollectedTurnImages::default();
    }

    let deadline = tokio::time::Instant::now() + Duration::from_secs(total_timeout_secs.max(1));
    let mut result = CollectedTurnImages {
        attempted_count: unique_segs.len(),
        ..Default::default()
    };
    let mut total_raw_bytes: usize = 0;

    for (idx, (seg, key)) in unique_segs.iter().enumerate() {
        let safe_key = redact_media_key_for_log(key);
        let now_inst = tokio::time::Instant::now();
        if now_inst >= deadline {
            let remaining = unique_segs.len().saturating_sub(idx);
            result.failed_count = result.failed_count.saturating_add(remaining);
            push_unique_reason(&mut result.failure_reasons, "图片下载超时".to_string());
            on_warn(
                "IMAGE_COLLECT_TIMEOUT",
                format!(
                    "回合图片拉取达到总超时上限 ({total_timeout_secs}s)，已携带 {} 张图继续回复",
                    result.images.len()
                ),
            );
            break;
        }
        let remain_secs = deadline
            .saturating_duration_since(now_inst)
            .as_secs()
            .clamp(1, IMAGE_FETCH_TIMEOUT_SECS);

        let fetch_res = tokio::time::timeout_at(
            deadline,
            resolve_inbound_segment_bytes_with_options(
                seg,
                onebot,
                allowed_media_roots,
                MAX_SINGLE_IMAGE_BYTES,
                remain_secs,
                ssrf_mode,
            ),
        )
        .await;

        let bytes = match fetch_res {
            Ok(Ok(b)) => b,
            Ok(Err(err)) => {
                result.failed_count = result.failed_count.saturating_add(1);
                push_unique_reason(
                    &mut result.failure_reasons,
                    sanitize_image_fetch_error(&err),
                );
                let safe_err = redact_secrets(&err, &[]);
                on_warn(
                    "IMAGE_FETCH_FAILED",
                    format!("入站图片拉取失败，已跳过 ({safe_key}): {safe_err}"),
                );
                continue;
            }
            Err(_) => {
                let remaining = unique_segs.len().saturating_sub(idx);
                result.failed_count = result.failed_count.saturating_add(remaining);
                push_unique_reason(&mut result.failure_reasons, "图片下载超时".to_string());
                on_warn(
                    "IMAGE_COLLECT_TIMEOUT",
                    format!(
                        "回合图片拉取达到总超时上限 ({total_timeout_secs}s)，已携带 {} 张图继续回复",
                        result.images.len()
                    ),
                );
                break;
            }
        };

        if total_raw_bytes.saturating_add(bytes.len()) > MAX_TURN_TOTAL_IMAGE_BYTES {
            result.failed_count = result.failed_count.saturating_add(1);
            push_unique_reason(
                &mut result.failure_reasons,
                "图片累计体积超过上限".to_string(),
            );
            on_warn(
                "IMAGE_TOTAL_BYTES_CAP",
                format!(
                    "回合图片累计体积将超过 {}B 上限（当前 {}B + 本张 {}B），已跳过该图",
                    MAX_TURN_TOTAL_IMAGE_BYTES,
                    total_raw_bytes,
                    bytes.len()
                ),
            );
            continue;
        }

        let label = seg
            .summary
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .or_else(|| {
                let f = seg.file.trim();
                (!f.is_empty()).then(|| f.to_string())
            });

        match EncodedTurnImage::from_bytes(&bytes, label) {
            Ok(enc) => {
                total_raw_bytes = total_raw_bytes.saturating_add(bytes.len());
                if enc.is_animated {
                    result.has_animated = true;
                }
                result.images.push(enc);
            }
            Err(err) => {
                result.failed_count = result.failed_count.saturating_add(1);
                push_unique_reason(
                    &mut result.failure_reasons,
                    sanitize_image_fetch_error(&err),
                );
                on_warn(
                    "IMAGE_ENCODE_FAILED",
                    format!("入站图片校验编码失败，已跳过 ({safe_key}): {err}"),
                );
            }
        }
    }

    result
}

async fn collect_turn_images(
    runtime: &AurabotRuntimeState,
    cfg: &AurabotConfig,
    should_collect: bool,
    segments: &[InboundMediaSegment],
) -> CollectedTurnImages {
    let client = runtime.onebot.current();
    let ssrf_mode = SsrfMode::parse(&cfg.security.ssrf_mode);
    let allowed_roots = build_runtime_allowed_media_roots(&runtime.aurabot_dir, cfg);
    collect_turn_images_with_client(
        should_collect,
        ssrf_mode,
        &allowed_roots,
        segments,
        Some(&client),
        TURN_IMAGES_TOTAL_TIMEOUT_SECS,
        |code, msg| {
            runtime
                .api_state
                .log_event("warn", "vision", code, &msg, None);
        },
    )
    .await
}

fn format_user_message_with_animation_hint(base_text: &str, has_animated: bool) -> String {
    if has_animated {
        if base_text.trim().is_empty() {
            "（注：对方发来的是动图/GIF 表情，你看到的可能是静态帧，请结合画面自然回应）"
                .to_string()
        } else {
            format!(
                "{base_text}\n（注：对方发来的包含动图/GIF 表情，你看到的可能是静态帧，请结合画面自然回应）"
            )
        }
    } else {
        base_text.to_string()
    }
}

#[allow(clippy::too_many_arguments)]
fn build_core_turn_payload(
    turn: &TurnSnapshot,
    cfg: &AurabotConfig,
    primary_user_id: &str,
    primary_sender_name: &str,
    system_prompt: &str,
    dynamic_context: &str,
    user_message: &str,
    history: Vec<Value>,
    model_override: Value,
    encoded_images: &[EncodedTurnImage],
    vision_mode: &str,
    has_character_ref: bool,
    turn_ref_images: &[TurnRefImageInfo],
) -> Value {
    let is_group = turn.chat.kind == ChatKind::Group;
    let group_id_str = turn.chat.group_id.clone().unwrap_or_default();
    let draw_ready = is_image_gen_ready(cfg);
    // A primary recipient in a merged turn is not evidence of authorship.
    // Invalidate the span when context or media hints changed the message.
    let authored_start = turn.authored_start_utf16.filter(|_| {
        is_group
            && turn.senders.len() == 1
            && turn.senders.contains(primary_user_id)
            && user_message == turn.prompt_text
    });
    json!({
        "chatKey": turn.chat.chat_id,
        "authoredStartUtf16": authored_start,
        "isGroup": is_group,
        "groupId": if is_group { Value::String(group_id_str) } else { Value::Null },
        "userId": primary_user_id,
        "senderName": primary_sender_name,
        "isOwner": turn.turn_has_owner,
        "personaId": cfg.persona.current,
        "systemPrompt": system_prompt,
        "dynamicContext": dynamic_context,
        "userMessage": user_message,
        "history": history,
        "modelOverride": model_override,
        "images": encoded_images,
        "visionMode": vision_mode,
        "imageGenEnabled": draw_ready,
        "img2imgEnabled": draw_ready && cfg.image_gen.img2img,
        "hasCharacterRef": has_character_ref,
        "turnRefImages": turn_ref_images,
        "approvalViaQq": cfg.approval_via_qq,
        "approvalNotify": cfg.approval_notify,
        "approvalTimeoutSec": cfg.approval_timeout_sec,
        "costOffPeak": cfg.cost.off_peak,
        "forwardExpandEarly": cfg.forward.expand_early,
        "forwardExpandHistory": cfg.forward.expand_history,
        "profilePerms": cfg.profile_perms,
        "subagentBackground": cfg.subagent_background,
        "localSlots": {
            "image": cfg.local.image,
            "tts": cfg.local.tts,
            "asr": cfg.local.asr,
            "song": cfg.local.song,
            "video": cfg.local.video,
        },
    })
}

async fn fetch_group_members_cached(
    runtime: &AurabotRuntimeState,
    group_id: &str,
) -> Vec<GroupMemberInfo> {
    let Ok(gid_num) = group_id.trim().parse::<u64>() else {
        return Vec::new();
    };
    let now = now_millis();
    {
        let cache = runtime.group_members_cache.lock();
        if let Some((at_ms, members)) = cache.get(group_id) {
            if now.saturating_sub(*at_ms) < GROUP_MEMBER_CACHE_TTL_MS {
                return members.clone();
            }
        }
    }
    let client = runtime.onebot.current();
    match client.get_group_member_list(gid_num, false).await {
        Ok(list) => {
            runtime
                .group_members_cache
                .lock()
                .insert(group_id.to_string(), (now_millis(), list.clone()));
            list
        }
        Err(_) => Vec::new(),
    }
}

/// 执行单个 `TurnSnapshot`：组装 prompt → 调 Core `/api/internal/aurabot/turn` → 解析回复 → 顺序投递 → 落库。
pub async fn execute_turn_once(runtime: &AurabotRuntimeState, turn: &TurnSnapshot) -> bool {
    let cfg = runtime.api_state.config.read().clone();
    if !cfg.enabled {
        return false;
    }

    let is_group = turn.chat.kind == ChatKind::Group;
    let group_id_str = turn.chat.group_id.clone().unwrap_or_default();
    let primary_user_id = turn
        .chat
        .user_id
        .clone()
        .or_else(|| turn.senders.iter().next().cloned())
        .unwrap_or_default();
    let primary_sender_name = runtime
        .api_state
        .hub
        .recent_history(&turn.chat.chat_id)
        .into_iter()
        .rev()
        .find(|m| !m.is_self)
        .map(|m| m.sender_name)
        .unwrap_or_else(|| turn.chat.title.clone());

    let system_prompt = build_system_prompt(runtime, &cfg, turn);
    let mut dynamic_context = build_dynamic_context(runtime, &cfg, turn);
    let history = build_history_json(runtime, &turn.chat.chat_id);
    let model_override = resolve_model_override(&cfg, &turn.chat);
    let vision_mode = normalize_vision_mode(&cfg.model.vision);
    let vision_enabled = vision_mode != "off";
    let img2img_ready = is_image_gen_ready(&cfg) && cfg.image_gen.img2img;
    let should_collect_images = vision_enabled || img2img_ready;

    let collected = collect_turn_images(
        runtime,
        &cfg,
        should_collect_images,
        &turn.media_segments,
    )
    .await;
    if let Some(fail_hint) = format_inbound_image_failure_hint(
        collected.attempted_count,
        collected.failed_count,
        &collected.failure_reasons,
    ) {
        if dynamic_context.trim().is_empty() {
            dynamic_context = fail_hint;
        } else {
            dynamic_context = format!("{dynamic_context}\n\n{fail_hint}");
        }
    }

    // 视觉模型传图与图生图参考拉取解耦：visionMode == "off" 时不向多模态 `images` 传图，
    // 但只要 img2img 开启仍可落盘并传递给 `turnRefImages`。
    let vision_images: &[EncodedTurnImage] = if vision_enabled {
        &collected.images
    } else {
        &[]
    };
    let user_message = format_user_message_with_animation_hint(
        &turn.prompt_text,
        vision_enabled && collected.has_animated,
    );

    let has_character_ref =
        img2img_ready && !load_character_ref_images(&cfg, &runtime.aurabot_dir).is_empty();
    let turn_ref_images = if img2img_ready {
        let now_ms = now_millis();
        let fresh_refs = if !collected.images.is_empty() {
            persist_turn_ref_images(&runtime.aurabot_dir, &collected.images, now_ms)
        } else {
            Vec::new()
        };
        runtime.merge_and_remember_turn_refs(&turn.chat.chat_id, fresh_refs, now_ms)
    } else {
        Vec::new()
    };

    let payload = build_core_turn_payload(
        turn,
        &cfg,
        &primary_user_id,
        &primary_sender_name,
        &system_prompt,
        &dynamic_context,
        &user_message,
        history,
        model_override,
        vision_images,
        vision_mode,
        has_character_ref,
        &turn_ref_images,
    );

    let core_url = runtime.core_url.read().clone();
    let soul_token = read_core_soul_token(&runtime.kernel_data_dir);

    let resp = match call_core_aurabot_turn(&core_url, soul_token.as_deref(), &payload).await {
        Ok(r) => r,
        Err(err) => {
            let safe_err = redact_secrets(&err, &[soul_token.as_deref().unwrap_or("")]);
            runtime.api_state.log_event(
                "error",
                "turn",
                "CORE_TURN_ERR",
                &format!("Core 推理回调失败 ({}): {safe_err}", turn.chat.chat_id),
                None,
            );
            return false;
        }
    };

    // 记录 Token 用量到 SQLite
    if let Some(ref usage) = resp.usage {
        let model_name = if resp.model.trim().is_empty() {
            "unknown"
        } else {
            resp.model.trim()
        };
        let _ = runtime.api_state.storage.record_token_usage(
            &turn.session_id,
            &turn.chat.chat_id,
            model_name,
            usage.prompt_tokens,
            usage.completion_tokens,
            usage.cached_tokens,
            usage.cost_usd,
            Some(now_millis()),
        );
    }

    let members = if is_group {
        fetch_group_members_cached(runtime, &group_id_str).await
    } else {
        Vec::new()
    };

    let tf_ref = &runtime.api_state.title_filter;
    let is_filtered_closure = |uid: &str| -> bool {
        if turn.filtered_senders.contains(uid) {
            return true;
        }
        if is_group && !group_id_str.is_empty() {
            return tf_ref.is_cached_title_hit(&cfg, &group_id_str, uid);
        }
        false
    };

    let parsed = parse_reply(
        &resp.reply,
        &ReplyParseOptions {
            kind: turn.chat.kind,
            allow_faces: cfg.stickers.faces,
            from_filtered_title: turn.from_filtered_title.is_some(),
            group_members: &members,
            is_filtered_uid: &is_filtered_closure,
        },
    );

    if parsed.silent || (parsed.actions.is_empty() && resp.generated_images.is_empty()) {
        runtime.api_state.log_event(
            "info",
            "turn",
            "TURN_SILENT",
            &format!("本轮模型选择保持沉默 ({})", turn.chat.chat_id),
            None,
        );
        return false;
    }

    let gateway = OneBotOutboxGateway::new(runtime.clone(), OutboundCause::Reply);
    let voice_dir = runtime.aurabot_dir.join("voice-cache");
    let stickers_dir = runtime.aurabot_dir.join("stickers");
    let bot_qq = runtime.effective_bot_qq(&cfg);

    let mut pending_reply_id: Option<String> = None;
    let mut delivered_parts: Vec<String> = Vec::new();
    let mut delivered_any = false;
    let mut last_mid: Option<i64> = None;
    let mut sent_images: HashSet<String> = HashSet::new();

    for (idx, action) in parsed.actions.into_iter().enumerate() {
        match action {
            ReplyAction::ReplyRef { id } => {
                // 纯受控头衔回合或混合回合中指向受控成员消息的引用一律剥离
                if turn.from_filtered_title.is_none()
                    && !turn.filtered_message_ids.contains(id.trim())
                {
                    pending_reply_id = Some(id);
                }
            }
            ReplyAction::Text { text, segments } => {
                let mut segs = Vec::with_capacity(segments.len() + 1);
                if let Some(rid) = pending_reply_id.take() {
                    segs.push(OneBotSegment::reply(rid));
                }
                segs.extend(segments);

                // 二次受控头衔乒乓链兜底净化
                let sanitized = sanitize_outbound_segments_for_filtered_title(
                    segs,
                    turn.from_filtered_title.is_some(),
                    &is_filtered_closure,
                );
                if sanitized.is_empty() {
                    continue;
                }

                match gateway
                    .dispatch_segments_honest(&turn.chat.chat_id, &sanitized, &text)
                    .await
                {
                    OutboundDeliveryResult::Sent {
                        message_id: mid, ..
                    } => {
                        delivered_any = true;
                        last_mid = mid.or(last_mid);
                        delivered_parts.push(text.clone());
                        runtime.api_state.hub.record_self_message(
                            &turn.chat,
                            &bot_qq,
                            &text,
                            mid,
                            now_millis(),
                        );
                        if is_group && !group_id_str.is_empty() {
                            runtime
                                .group_activity
                                .record_bot_reply(&group_id_str, now_millis());
                        }
                    }
                    OutboundDeliveryResult::DryRun => {
                        // P1-13：试运行绝不计入 delivered_any，绝不写入已发送自发消息/聊天流水
                    }
                    OutboundDeliveryResult::Queued { queue_id } => {
                        runtime.api_state.log_event(
                            "info",
                            "chat",
                            "OUTBOX_QUEUED_NOT_DELIVERED",
                            &format!(
                                "文本气泡已入待补发队列但尚未送达 ({}, queueId={queue_id})",
                                turn.chat.chat_id
                            ),
                            None,
                        );
                    }
                    OutboundDeliveryResult::Unconfirmed { reason } => {
                        runtime.api_state.log_event(
                            "warn",
                            "chat",
                            "OUTBOUND_UNCONFIRMED",
                            &format!(
                                "发送文本气泡结果未确认，保留对账且禁止自动重发 ({}): {reason}",
                                turn.chat.chat_id
                            ),
                            None,
                        );
                    }
                    OutboundDeliveryResult::Failed { reason } => {
                        runtime.api_state.log_event(
                            "error",
                            "chat",
                            "OUTBOUND_TEXT_ERR",
                            &format!("发送文本气泡失败 ({}): {reason}", turn.chat.chat_id),
                            None,
                        );
                    }
                }
                if idx > 0 {
                    tokio::time::sleep(Duration::from_millis(BUBBLE_PAUSE_MS)).await;
                }
            }
            ReplyAction::Voice { text } => {
                if !cfg.voice.enabled {
                    // 语音关闭时平滑降级为文本发送（仅 Sent 才计入 delivered_any）
                    let clean = clean_outbound_text(&text);
                    if !clean.is_empty() {
                        let segs = [OneBotSegment::text(clean.clone())];
                        if let OutboundDeliveryResult::Sent {
                            message_id: mid, ..
                        } = gateway
                            .dispatch_segments_honest(&turn.chat.chat_id, &segs, &clean)
                            .await
                        {
                            delivered_any = true;
                            last_mid = mid.or(last_mid);
                            delivered_parts.push(clean);
                        }
                    }
                    continue;
                }
                match synthesize_speech(&cfg, &text, &voice_dir).await {
                    Ok(tts) => {
                        let file_url = path_to_file_url(&tts.file);
                        let segs = [OneBotSegment::record(file_url)];
                        match gateway
                            .dispatch_segments_honest(&turn.chat.chat_id, &segs, "[语音]")
                            .await
                        {
                            OutboundDeliveryResult::Sent {
                                message_id: mid, ..
                            } => {
                                delivered_any = true;
                                last_mid = mid.or(last_mid);
                                delivered_parts.push(format!("[语音] {text}"));
                                runtime.api_state.hub.record_self_message(
                                    &turn.chat,
                                    &bot_qq,
                                    &format!("[语音] {text}"),
                                    mid,
                                    now_millis(),
                                );
                                tokio::time::sleep(Duration::from_millis(VOICE_PAUSE_MS)).await;
                            }
                            OutboundDeliveryResult::DryRun
                            | OutboundDeliveryResult::Queued { .. } => {}
                            OutboundDeliveryResult::Unconfirmed { reason } => {
                                runtime.api_state.log_event(
                                    "warn",
                                    "voice",
                                    "VOICE_SEND_UNCONFIRMED",
                                    &format!(
                                        "发送语音段结果未确认，保留对账 ({}): {reason}",
                                        turn.chat.chat_id
                                    ),
                                    None,
                                );
                            }
                            OutboundDeliveryResult::Failed { reason } => {
                                runtime.api_state.log_event(
                                    "error",
                                    "voice",
                                    "VOICE_SEND_ERR",
                                    &format!("发送语音段失败 ({}): {reason}", turn.chat.chat_id),
                                    None,
                                );
                            }
                        }
                    }
                    Err(err) => {
                        runtime.api_state.log_event(
                            "warn",
                            "voice",
                            "VOICE_TTS_FALLBACK",
                            &format!("语音合成失败，回落文本发送: {err}"),
                            None,
                        );
                        let segs = [OneBotSegment::text(text.clone())];
                        if let OutboundDeliveryResult::Sent {
                            message_id: mid, ..
                        } = gateway
                            .dispatch_segments_honest(&turn.chat.chat_id, &segs, &text)
                            .await
                        {
                            delivered_any = true;
                            last_mid = mid.or(last_mid);
                            delivered_parts.push(text);
                        }
                    }
                }
            }
            ReplyAction::Sticker { tag } => {
                if !cfg.stickers.enabled {
                    continue;
                }
                let mut lib = StickerLibrary::load(&stickers_dir);
                if let Some(found) = lib.find_best(&tag).cloned() {
                    let full_path = lib.resolve_file_path(&found);
                    if full_path.exists() {
                        let file_url = path_to_file_url(&full_path);
                        let segs = [OneBotSegment::image(file_url)];
                        if let OutboundDeliveryResult::Sent {
                            message_id: mid, ..
                        } = gateway
                            .dispatch_segments_honest(
                                &turn.chat.chat_id,
                                &segs,
                                &format!("[表情:{tag}]"),
                            )
                            .await
                        {
                            delivered_any = true;
                            last_mid = mid.or(last_mid);
                            delivered_parts.push(format!("[表情:{tag}]"));
                            lib.record_use(&found.md5, now_millis());
                            let _ = lib.save();
                        }
                    }
                }
            }
            ReplyAction::Poke => {
                if !primary_user_id.is_empty() {
                    if gateway
                        .dispatch_poke_honest(&turn.chat.chat_id, &primary_user_id)
                        .await
                        .is_confirmed_sent()
                    {
                        delivered_any = true;
                        delivered_parts.push("[戳一戳]".to_string());
                    }
                }
            }
            ReplyAction::Image { source } => {
                let norm_key = source.trim().to_ascii_lowercase();
                let sent =
                    send_reply_image_action(runtime, &gateway, &turn.chat.chat_id, &source).await;
                if sent {
                    delivered_any = true;
                    sent_images.insert(norm_key);
                    delivered_parts.push(format!("[图片:{source}]"));
                }
            }
        }
    }

    // 投递本回合 `qq_draw_image` 工具自动生成的画作（去重 + 经由同一套受信目录白名单与魔数校验）
    for img_path in &resp.generated_images {
        let trimmed = img_path.trim();
        if trimmed.is_empty() {
            continue;
        }
        let norm_key = trimmed.to_ascii_lowercase();
        if sent_images.contains(&norm_key) {
            continue;
        }
        let sent = send_reply_image_action(runtime, &gateway, &turn.chat.chat_id, trimmed).await;
        if sent {
            delivered_any = true;
            sent_images.insert(norm_key);
            delivered_parts.push(format!("[图片:{trimmed}]"));
        }
    }

    // Tier 1: stickers.react / react_chance / react_max_per_hour 概率表情回应（仅在未显式发过表情且本回合已成功送达文本时触发）
    let sent_sticker_already = delivered_parts.iter().any(|p| p.starts_with("[表情:"));
    if delivered_any
        && !sent_sticker_already
        && cfg.stickers.enabled
        && cfg.stickers.react
        && cfg.stickers.react_chance > 0.0
        && cfg.stickers.react_max_per_hour > 0
    {
        let now_ms = now_millis();
        let roll = ((now_ms % 10_000) as f64) / 10_000.0;
        if roll < cfg.stickers.react_chance && allow_sticker_react_hourly(now_ms, cfg.stickers.react_max_per_hour) {
            let mut lib = StickerLibrary::load(&stickers_dir);
            if let Some(found) = lib.find_best(&resp.reply).cloned() {
                let full_path = lib.resolve_file_path(&found);
                if full_path.exists() {
                    let segs = [OneBotSegment::image(path_to_file_url(&full_path))];
                    if let OutboundDeliveryResult::Sent { message_id: mid, .. } = gateway
                        .dispatch_segments_honest(
                            &turn.chat.chat_id,
                            &segs,
                            &format!("[表情:{}]", found.name),
                        )
                        .await
                    {
                        last_mid = mid.or(last_mid);
                        delivered_parts.push(format!("[表情:{}]", found.name));
                        lib.record_use(&found.md5, now_ms);
                        let _ = lib.save();
                    }
                }
            }
        }
    }

    if delivered_any && !delivered_parts.is_empty() {
        let combined = delivered_parts.join("\n");
        let _ = runtime.api_state.storage.append_chat_log(
            &turn.chat.chat_id,
            &bot_qq,
            "我",
            "assistant",
            &combined,
            last_mid,
            Some(now_millis()),
        );
    }

    delivered_any
}

fn allow_sticker_react_hourly(now_ms: u64, max_per_hour: u32) -> bool {
    use std::sync::Mutex;
    static TIMESTAMPS: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    let Ok(mut guard) = TIMESTAMPS.lock() else {
        return false;
    };
    let cutoff = now_ms.saturating_sub(3_600_000);
    guard.retain(|&ts| ts >= cutoff);
    if guard.len() >= max_per_hour as usize {
        return false;
    }
    guard.push(now_ms);
    true
}

fn strip_verbatim_disk_prefix(path: PathBuf) -> Result<PathBuf, String> {
    let s = path.to_string_lossy();
    if s.starts_with(r"\\?\UNC\") || s.starts_with(r"\\?\unc\") {
        return Err("安全拦截：规范化路径指向 UNC 网络共享".to_string());
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        let b = rest.as_bytes();
        if b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && (b[2] == b'\\' || b[2] == b'/')
        {
            return Ok(PathBuf::from(rest));
        }
        return Err("安全拦截：规范化路径指向非法设备命名空间".to_string());
    }
    Ok(path)
}

/// 校验 `[image:<local_path>]` 的本地文件必须严格位于受信图片目录内（防提示词注入外发 `config.json` / `.dpapi` / 任意宿主机文件）。
fn resolve_trusted_outbound_local_image(
    source: &str,
    aurabot_dir: &Path,
) -> Result<PathBuf, String> {
    let raw_path = validate_safe_local_image_source(source)?;
    let canonical =
        fs::canonicalize(&raw_path).map_err(|e| format!("无法规范化本地图片路径: {e}"))?;

    let trusted_subdirs = [
        aurabot_dir.join("stickers"),
        aurabot_dir.join("cache"),
        aurabot_dir.join("generated"),
        aurabot_dir.join("paintings"),
        aurabot_dir.join("imagegen"),
    ];

    // 若目标位于 aurabot_dir 内，则只允许上述 5 个受信图片子目录（即使 aurabot_dir 处于 temp_dir 下，也严禁放行 config.json / .dpapi）
    if let Ok(canon_ab) = fs::canonicalize(aurabot_dir) {
        if canonical.starts_with(&canon_ab) {
            for sub in &trusted_subdirs {
                if let Ok(canon_sub) = fs::canonicalize(sub) {
                    if canonical.starts_with(&canon_sub) {
                        return strip_verbatim_disk_prefix(canonical);
                    }
                }
            }
            return Err("安全拦截：禁止外发 aurabot 数据目录下非受信图片子目录的文件".to_string());
        }
    }

    for sub in &trusted_subdirs {
        if let Ok(canon_sub) = fs::canonicalize(sub) {
            if canonical.starts_with(&canon_sub) {
                return strip_verbatim_disk_prefix(canonical);
            }
        }
    }

    if let Ok(canon_tmp) = fs::canonicalize(std::env::temp_dir()) {
        if canonical.starts_with(&canon_tmp) {
            return strip_verbatim_disk_prefix(canonical);
        }
    }

    Err("安全拦截：外发本地图片路径不在受信图片目录（stickers/cache/generated/paintings/imagegen/temp）内".to_string())
}

async fn load_safe_outbound_local_image(
    source: &str,
    aurabot_dir: &Path,
) -> Result<(PathBuf, Vec<u8>), String> {
    let trusted_path = resolve_trusted_outbound_local_image(source, aurabot_dir)?;
    let buf = read_local_image_strict(&trusted_path, MAX_SINGLE_IMAGE_BYTES).await?;
    Ok((trusted_path, buf))
}

async fn send_reply_image_action(
    runtime: &AurabotRuntimeState,
    gateway: &OneBotOutboxGateway,
    chat_id: &str,
    source: &str,
) -> bool {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return false;
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let segs = [OneBotSegment::image(trimmed.to_string())];
        return match gateway
            .dispatch_segments_honest(chat_id, &segs, "[图片]")
            .await
        {
            OutboundDeliveryResult::Sent { .. } => true,
            OutboundDeliveryResult::DryRun | OutboundDeliveryResult::Queued { .. } => false,
            OutboundDeliveryResult::Unconfirmed { reason } => {
                runtime.api_state.log_event(
                    "warn",
                    "media",
                    "IMAGE_SEND_UNCONFIRMED",
                    &format!("发送远程图片段结果未确认 ({chat_id}): {reason}"),
                    None,
                );
                false
            }
            OutboundDeliveryResult::Failed { reason } => {
                runtime.api_state.log_event(
                    "warn",
                    "media",
                    "IMAGE_SEND_ERR",
                    &format!("发送远程图片段失败 ({chat_id}): {reason}"),
                    None,
                );
                false
            }
        };
    }

    if lower.starts_with("base64://") || lower.starts_with("data:") {
        match fetch_image_bytes_guarded(trimmed, MAX_SINGLE_IMAGE_BYTES, 5, false).await {
            Ok(buf) => {
                return send_image_buffer(chat_id, &buf, None, "[图片]", |cid, segs, label| {
                    let gw = gateway.clone();
                    let cid_s = cid.to_string();
                    let lbl = label.to_string();
                    async move {
                        gw.dispatch_segments_honest(&cid_s, &segs, &lbl)
                            .await
                            .is_confirmed_sent()
                    }
                })
                .await;
            }
            Err(err) => {
                runtime.api_state.log_event(
                    "warn",
                    "media",
                    "OUTBOUND_IMAGE_BLOCKED",
                    &format!("拦截非法内联图片外发 ({chat_id}): {err}"),
                    None,
                );
                return false;
            }
        }
    }

    // 其余一律视为本地文件路径（含 file://）：必须通过 UNC/目录白名单 + 流式 8MB + 严格图片魔数校验，绝不回落透传给网关
    match load_safe_outbound_local_image(trimmed, &runtime.aurabot_dir).await {
        Ok((trusted_path, buf)) => {
            send_image_buffer(
                chat_id,
                &buf,
                Some(&trusted_path),
                "[图片]",
                |cid, segs, label| {
                    let gw = gateway.clone();
                    let cid_s = cid.to_string();
                    let lbl = label.to_string();
                    async move {
                        gw.dispatch_segments_honest(&cid_s, &segs, &lbl)
                            .await
                            .is_confirmed_sent()
                    }
                },
            )
            .await
        }
        Err(err) => {
            runtime.api_state.log_event(
                "warn",
                "media",
                "OUTBOUND_IMAGE_BLOCKED",
                &format!("安全拦截外发本地图片 ({chat_id}): {err}"),
                None,
            );
            false
        }
    }
}

/// 执行 `/draw` 或 `/gif` 命令的完整异步生图管线：
/// 分权冷却检查 → `ImageGenClient::generate` → `PaintingStore::save_painting` → `send_image_buffer` (`>1MB file:///`)。
pub async fn run_draw_command_job(
    runtime: AurabotRuntimeState,
    chat: ChatTarget,
    is_owner: bool,
    prompt: String,
    as_gif: bool,
) {
    let cfg = runtime.api_state.config.read().clone();
    let now = now_millis();
    let perm = runtime
        .draw_cooldown
        .check_draw_permission(&cfg, &chat, is_owner, now);
    let gateway = OneBotOutboxGateway::new(runtime.clone(), OutboundCause::Reply);

    if !perm.allowed {
        let segs = [OneBotSegment::text(perm.message.clone())];
        let _ = gateway
            .send_segments(&chat.chat_id, &segs, &perm.message)
            .await;
        return;
    }

    if as_gif && !cfg.image_gen.allow_gif && !is_owner {
        let msg = "当前配置未开放非主人画动图哦";
        let _ = gateway
            .send_segments(&chat.chat_id, &[OneBotSegment::text(msg)], msg)
            .await;
        return;
    }

    // `/draw @self ...` 或 `/draw 自拍 ...` 自动挂载角色三视图参考锚点（走图生图一致性管线）
    let trimmed_prompt = prompt.trim();
    let (want_self_ref, effective_prompt_raw) = if let Some(rest) = trimmed_prompt
        .strip_prefix("@self")
        .or_else(|| trimmed_prompt.strip_prefix("self:"))
    {
        (true, rest.trim())
    } else if trimmed_prompt.starts_with("自拍") || trimmed_prompt.starts_with("画自己") {
        (true, trimmed_prompt)
    } else {
        (false, trimmed_prompt)
    };
    let mut reference_images: Vec<ReferenceImageInput> = Vec::new();
    let mut final_prompt = effective_prompt_raw.to_string();
    if want_self_ref && cfg.image_gen.img2img {
        let char_refs = load_character_ref_images(&cfg, &runtime.aurabot_dir);
        if !char_refs.is_empty() {
            reference_images.extend(char_refs);
            let lock_prefix = if cfg.image_gen.character_ref_prompt.trim().is_empty() {
                default_character_ref_prompt()
            } else {
                cfg.image_gen.character_ref_prompt.trim()
            };
            final_prompt = format!("{lock_prefix}\n\nScene prompt: {effective_prompt_raw}");
        }
    }

    let req = ImageGenRequest {
        prompt: final_prompt,
        shape: None,
        size: None,
        as_gif,
        reference_images,
    };

    match runtime
        .image_gen
        .generate_in_dir(&cfg, &req, Some(&runtime.aurabot_dir))
        .await
    {
        Ok(out) => {
            let store = PaintingStore::new(runtime.aurabot_dir.join("paintings"));
            let saved_path: Option<PathBuf> = store.save_painting(&out.bytes, &prompt).ok();
            let sent = send_image_buffer(
                &chat.chat_id,
                &out.bytes,
                saved_path.as_deref(),
                &format!("[画作:{prompt}]"),
                |cid, segs, label| {
                    let gw = gateway.clone();
                    let cid_s = cid.to_string();
                    let lbl = label.to_string();
                    async move {
                        gw.dispatch_segments_honest(&cid_s, &segs, &lbl)
                            .await
                            .is_confirmed_sent()
                    }
                },
            )
            .await;

            if sent {
                runtime
                    .draw_cooldown
                    .record_non_owner_draw(&chat, is_owner, now_millis());
                runtime.api_state.log_event(
                    "info",
                    "media",
                    "DRAW_SENT",
                    &format!(
                        "生图已发送 ({}, model={}, bytes={})",
                        chat.chat_id,
                        out.model,
                        out.bytes.len()
                    ),
                    None,
                );
            } else {
                let err_msg = "图画好了，但发送给 QQ 失败了（可能文件太大或网关断开）";
                let _ = gateway
                    .send_segments(&chat.chat_id, &[OneBotSegment::text(err_msg)], err_msg)
                    .await;
            }
        }
        Err(err) => {
            runtime.api_state.log_event(
                "error",
                "media",
                "DRAW_ERR",
                &format!("生图失败 ({}): {err}", chat.chat_id),
                None,
            );
            let msg = format!("画图失败了：{err}");
            let _ = gateway
                .send_segments(&chat.chat_id, &[OneBotSegment::text(msg.clone())], &msg)
                .await;
        }
    }
}

/// Core 社交回合内 `qq_draw_image` 工具回调请求体（仅回环调用）。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InternalDrawToolRequest {
    #[serde(default)]
    pub chat_key: String,
    #[serde(default)]
    pub is_group: bool,
    #[serde(default)]
    pub group_id: Option<String>,
    #[serde(default)]
    pub user_id: Option<String>,
    #[serde(default)]
    pub is_owner: bool,
    pub prompt: String,
    #[serde(default)]
    pub shape: Option<String>,
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub as_gif: bool,
    #[serde(default)]
    pub use_self_ref: bool,
    #[serde(default)]
    pub turn_ref_tokens: Vec<String>,
}

/// 执行 Core `qq_draw_image` 工具回调：复用同一套 `GroupDrawCooldownGuard` + `ImageGenClient` + `PaintingStore` 落盘，
/// 返回受信目录内的本地图片路径，由当前回合的 `execute_turn_once` 统一经白名单/魔数门禁投递到 QQ。
pub async fn execute_internal_draw_tool(
    runtime: &AurabotRuntimeState,
    req: InternalDrawToolRequest,
) -> Result<Value, String> {
    let prompt = req.prompt.trim().to_string();
    if prompt.is_empty() {
        return Err("prompt 不能为空".to_string());
    }
    if prompt.chars().count() > 2000 {
        return Err("prompt 过长（上限 2000 字符）".to_string());
    }

    let cfg = runtime.api_state.config.read().clone();
    if !is_image_gen_ready(&cfg) {
        return Err("生图功能未启用或未配置模型".to_string());
    }

    let chat = if req.is_group {
        let gid = req
            .group_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .or_else(|| req.chat_key.strip_prefix("group:").map(ToString::to_string))
            .unwrap_or_else(|| "unknown".to_string());
        ChatTarget::group(gid.clone(), gid)
    } else {
        let uid = req
            .user_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .or_else(|| {
                req.chat_key
                    .strip_prefix("private:")
                    .map(ToString::to_string)
            })
            .unwrap_or_else(|| "unknown".to_string());
        ChatTarget::private(uid.clone(), uid)
    };

    let now = now_millis();
    let perm = runtime
        .draw_cooldown
        .check_draw_permission(&cfg, &chat, req.is_owner, now);
    if !perm.allowed {
        return Err(perm.message);
    }
    if req.as_gif && !cfg.image_gen.allow_gif && !req.is_owner {
        return Err("当前配置未开放非主人画动图哦".to_string());
    }

    let mut reference_images: Vec<ReferenceImageInput> = Vec::new();
    let mut used_self_ref = false;
    let mut final_prompt = prompt.clone();

    if cfg.image_gen.img2img {
        if req.use_self_ref {
            let char_refs = load_character_ref_images(&cfg, &runtime.aurabot_dir);
            if !char_refs.is_empty() {
                used_self_ref = true;
                reference_images.extend(char_refs);
                let lock_prefix = if cfg.image_gen.character_ref_prompt.trim().is_empty() {
                    default_character_ref_prompt()
                } else {
                    cfg.image_gen.character_ref_prompt.trim()
                };
                final_prompt = format!("{lock_prefix}\n\nScene prompt: {prompt}");
            }
        }
        let requested_turn_refs: Vec<&str> = req
            .turn_ref_tokens
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .take(4)
            .collect();
        let mut loaded_turn_refs = 0usize;
        for tok in &requested_turn_refs {
            if reference_images.len() >= 4 {
                break;
            }
            if let Some(turn_ref) = load_turn_ref_image_by_token(&runtime.aurabot_dir, tok) {
                reference_images.push(turn_ref);
                loaded_turn_refs += 1;
            }
        }
        if !requested_turn_refs.is_empty() && loaded_turn_refs == 0 {
            return Err("指定的参考图已过期或未能读取，请重新发送参考图后再试".to_string());
        }
    }

    let ref_count = reference_images.len();
    let mode_label = if ref_count > 0 { "img2img" } else { "txt2img" };

    let ig_req = ImageGenRequest {
        prompt: final_prompt,
        shape: req.shape.filter(|s| !s.trim().is_empty()),
        size: req.size.filter(|s| !s.trim().is_empty()),
        as_gif: req.as_gif,
        reference_images,
    };

    match runtime
        .image_gen
        .generate_in_dir(&cfg, &ig_req, Some(&runtime.aurabot_dir))
        .await
    {
        Ok(out) => {
            if out.bytes.is_empty() {
                return Err("生图接口返回空字节流".to_string());
            }
            let store = PaintingStore::new(runtime.aurabot_dir.join("paintings"));
            let saved_path = store
                .save_painting(&out.bytes, &prompt)
                .map_err(|e| format!("保存画作失败: {e}"))?;
            runtime
                .draw_cooldown
                .record_non_owner_draw(&chat, req.is_owner, now_millis());
            runtime.api_state.log_event(
                "info",
                "media",
                "DRAW_TOOL_OK",
                &format!(
                    "对话生图工具已出图 ({}, mode={}, refs={}, selfRef={}, model={}, size={}, bytes={})",
                    chat.chat_id,
                    mode_label,
                    ref_count,
                    used_self_ref,
                    out.model,
                    out.size,
                    out.bytes.len()
                ),
                None,
            );
            Ok(json!({
                "ok": true,
                "path": saved_path.to_string_lossy().to_string(),
                "mode": mode_label,
                "refCount": ref_count,
                "usedSelfRef": used_self_ref,
                "model": out.model,
                "size": out.size,
                "ext": out.ext,
                "bytes": out.bytes.len(),
            }))
        }
        Err(err) => {
            runtime.api_state.log_event(
                "error",
                "media",
                "DRAW_TOOL_ERR",
                &format!("对话生图工具失败 ({}): {err}", chat.chat_id),
                None,
            );
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_outbox_error_fields_are_restricted_and_redacted() {
        assert_eq!(
            restricted_core_error_code("LEASE_OWNERSHIP_MISMATCH"),
            "LEASE_OWNERSHIP_MISMATCH"
        );
        assert_eq!(
            restricted_core_error_code("private:12345 token=secret"),
            "INVALID"
        );
        assert_eq!(
            restricted_core_error_message("PRIVATE_USER_12345"),
            "REDACTED"
        );
        assert_eq!(
            restricted_core_error_message("LEASE_HANDLE_MISMATCH"),
            "LEASE_HANDLE_MISMATCH"
        );
        assert_eq!(short_hash("lease-handle"), short_hash("lease-handle"));
        assert_ne!(short_hash("handle-a"), "handle-a");
        assert!(should_recover_lease(403, "LEASE_OWNERSHIP_MISMATCH", false));
        assert!(!should_recover_lease(403, "PRESENCE_DISABLED", false));
        assert!(!should_recover_lease(403, "CHANNEL_DISABLED", false));
        assert!(!should_recover_lease(
            409,
            "LEASE_OWNERSHIP_MISMATCH",
            false
        ));
        assert!(!should_recover_lease(403, "LEASE_OWNERSHIP_MISMATCH", true));
        assert_eq!(
            core_external_message_id(&json!({"externalMessageId":"real-id"})),
            Some("real-id".to_string())
        );
        assert_eq!(
            core_external_message_id(&json!({"record":{"externalMessageId":"nested-id-42"}})),
            Some("nested-id-42".to_string())
        );
        assert_eq!(
            core_external_message_id(&json!({"externalMessageId": 123456})),
            Some("123456".to_string())
        );
        assert_eq!(
            core_external_message_id(&json!({"externalMessageId":" "})),
            None
        );
    }
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn sample_turn(
        chat: ChatTarget,
        prompt_text: &str,
        media: Vec<InboundMediaSegment>,
    ) -> TurnSnapshot {
        TurnSnapshot {
            session_id: format!("aurabot:{}", chat.chat_id),
            chat,
            senders: HashSet::from(["20001".to_string()]),
            turn_has_owner: true,
            from_filtered_title: None,
            filtered_senders: HashSet::new(),
            filtered_message_ids: HashSet::new(),
            started_at_ms: 1_700_000_000_000,
            prompt_text: prompt_text.to_string(),
            authored_start_utf16: None,
            media_segments: media,
        }
    }

    #[test]
    fn group_authorship_does_not_follow_primary_recipient_or_mutated_prompt() {
        let mut turn = sample_turn(ChatTarget::group("g", "测试"), "短标题。消息", vec![]);
        turn.authored_start_utf16 = Some(4);
        let cfg = AurabotConfig::default();
        let offset = |turn: &TurnSnapshot, who: &str, msg: &str| {
            let payload = build_core_turn_payload(
                turn,
                &cfg,
                who,
                "昵称",
                "",
                "",
                msg,
                vec![],
                Value::Null,
                &[],
                "off",
                false,
                &[],
            );
            payload["authoredStartUtf16"].as_u64()
        };
        assert_eq!(offset(&turn, "20001", &turn.prompt_text), Some(4));
        assert_eq!(offset(&turn, "other", &turn.prompt_text), None);
        assert_eq!(offset(&turn, "20001", "插入提示"), None);
        turn.senders.insert("20002".into());
        assert_eq!(offset(&turn, "20001", &turn.prompt_text), None);
    }

    #[test]
    fn test_resolve_model_override_alignment() {
        let cfg = AurabotConfig::from_json_str(
            &json!({
                "model": {
                    "provider": "ssll",
                    "model": "deepseek-v4.1-flash",
                    "reasoningEffort": "low"
                },
                "chatModels": {
                    "privates": {
                        "10001": { "provider": "anthropic", "model": "claude-sonnet-4", "reasoningEffort": "high" },
                        "10002": { "provider": "openai", "model": "gpt-4o", "reasoningEffort": "off" }
                    },
                    "groups": {
                        "80001": { "provider": "gemini", "model": "gemini-2.5-flash" }
                    },
                    "group:80002": { "provider": "legacy-p", "model": "legacy-m", "reasoningEffort": "medium" },
                    "privateDefault": { "provider": "p-def", "model": "m-priv-def" },
                    "groupDefault": { "provider": "g-def", "model": "m-grp-def", "reasoningEffort": "off" }
                }
            })
            .to_string(),
        )
        .expect("parse cfg");

        // 1. privates 精确命中 + reasoningEffort="high" 透传
        let ov_p1 = resolve_model_override(&cfg, &ChatTarget::private("10001", "Alice"));
        assert_eq!(ov_p1["provider"], "anthropic");
        assert_eq!(ov_p1["model"], "claude-sonnet-4");
        assert_eq!(ov_p1["reasoningEffort"], "high");

        // 2. privates 显式 reasoningEffort="off" 不透传
        let ov_p2 = resolve_model_override(&cfg, &ChatTarget::private("10002", "Bob"));
        assert_eq!(ov_p2["provider"], "openai");
        assert_eq!(ov_p2["model"], "gpt-4o");
        assert!(ov_p2.get("reasoningEffort").is_none());

        // 3. groups 精确命中，未指定 reasoningEffort 时继承全局非 off 的 "low"
        let ov_g1 = resolve_model_override(&cfg, &ChatTarget::group("80001", "G1"));
        assert_eq!(ov_g1["provider"], "gemini");
        assert_eq!(ov_g1["model"], "gemini-2.5-flash");
        assert_eq!(ov_g1["reasoningEffort"], "low");

        // 4. 兼容旧扁平键 chatModels["group:80002"]
        let ov_g2 = resolve_model_override(&cfg, &ChatTarget::group("80002", "G2"));
        assert_eq!(ov_g2["provider"], "legacy-p");
        assert_eq!(ov_g2["model"], "legacy-m");
        assert_eq!(ov_g2["reasoningEffort"], "medium");

        // 5. 未命中精确键时走 privateDefault / groupDefault
        let ov_p_def = resolve_model_override(&cfg, &ChatTarget::private("99999", "Other"));
        assert_eq!(ov_p_def["provider"], "p-def");
        assert_eq!(ov_p_def["model"], "m-priv-def");
        assert_eq!(ov_p_def["reasoningEffort"], "low");

        let ov_g_def = resolve_model_override(&cfg, &ChatTarget::group("99999", "OtherG"));
        assert_eq!(ov_g_def["provider"], "g-def");
        assert_eq!(ov_g_def["model"], "m-grp-def");
        assert!(ov_g_def.get("reasoningEffort").is_none());

        // 6. 无 chatModels 时回退全局 model，且全局 reasoningEffort="off" 不透传
        let cfg_off = AurabotConfig::from_json_str(
            &json!({
                "model": {
                    "provider": "deepseek-official",
                    "model": "deepseek-chat",
                    "reasoningEffort": "off"
                }
            })
            .to_string(),
        )
        .expect("parse cfg_off");
        let ov_global = resolve_model_override(&cfg_off, &ChatTarget::private("10001", "Alice"));
        assert_eq!(ov_global["provider"], "deepseek-official");
        assert_eq!(ov_global["model"], "deepseek-chat");
        assert!(ov_global.get("reasoningEffort").is_none());
    }

    #[test]
    fn test_split_static_system_prompt_and_dynamic_context() {
        let tmp = std::env::temp_dir().join(format!(
            "as-kernel-turn-dyn-{}-{}",
            std::process::id(),
            now_millis()
        ));
        std::fs::create_dir_all(&tmp).unwrap();

        let cfg = AurabotConfig::from_json_str(
            &json!({
                "mood": { "enabled": true },
                "memory": { "enabled": true, "recallCount": 5 }
            })
            .to_string(),
        )
        .expect("cfg");

        let now = now_millis();
        // 写入统一情绪状态与长期记忆（Core SSOT: companion-mood.json）
        std::fs::write(
            tmp.join("companion-mood.json"),
            json!({
                "value": 82,
                "at": now,
                "reason": "今天阳光很好"
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            tmp.join("memories.json"),
            json!([
                {
                    "id": "m1",
                    "text": "用户甲喜欢拿铁和蓝紫色星空主题",
                    "tags": ["偏好", "拿铁"],
                    "chatId": "private:20001",
                    "importance": 0.9,
                    "at": now
                }
            ])
            .to_string(),
        )
        .unwrap();

        let turn = sample_turn(
            ChatTarget::private("20001", "用户甲"),
            "我今天想喝拿铁",
            Vec::new(),
        );

        let static_sys = build_static_system_prompt_parts("你是小助手，温和清醒。", &cfg, &turn);
        let dyn_ctx = build_dynamic_context_from_dir(&tmp, &cfg, &turn, now);

        assert!(static_sys.contains("你是小助手，温和清醒。"));
        assert!(!static_sys.contains("【相关长期记忆】"));
        assert!(!static_sys.contains("用户甲喜欢拿铁"));
        assert!(!static_sys.contains("当前心情"));

        assert!(dyn_ctx.contains("【相关长期记忆】"));
        assert!(dyn_ctx.contains("用户甲喜欢拿铁"));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn test_collect_turn_images_and_payload_with_mock_get_image() {
        let png_bytes: Vec<u8> = vec![
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H',
            b'D', b'R',
        ];
        // 构造一个 2 帧最小 GIF89a
        let mut gif_bytes: Vec<u8> = Vec::new();
        gif_bytes.extend_from_slice(b"GIF89a");
        gif_bytes.extend_from_slice(&[0x01, 0x00, 0x01, 0x00, 0x80, 0x00, 0x00]);
        gif_bytes.extend_from_slice(&[0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF]);
        for _ in 0..2 {
            gif_bytes.extend_from_slice(&[0x21, 0xF9, 0x04, 0x00, 0x0A, 0x00, 0x00, 0x00]);
            gif_bytes
                .extend_from_slice(&[0x2C, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00]);
            gif_bytes.extend_from_slice(&[0x02, 0x02, 0x44, 0x01, 0x00]);
        }
        gif_bytes.push(0x3B);

        let png_b64 = EncodedTurnImage::from_bytes(&png_bytes, None).unwrap().data;
        let gif_b64 = EncodedTurnImage::from_bytes(&gif_bytes, None).unwrap().data;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let png_b64_srv = png_b64.clone();
        let gif_b64_srv = gif_b64.clone();
        let server = tokio::spawn(async move {
            // 响应两次 /get_image（1 张 PNG + 1 张动图 GIF）
            for _ in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let b64 = if req.contains("anim.gif") {
                    &gif_b64_srv
                } else {
                    &png_b64_srv
                };
                let body = json!({
                    "status": "ok",
                    "retcode": 0,
                    "data": { "base64": b64 }
                })
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        });

        let client = OneBotClient::new(format!("http://{addr}"), "", "", "");
        let segments = vec![
            InboundMediaSegment {
                seg_type: "image".into(),
                file: "photo.png".into(),
                url: None,
                summary: Some("风景照".into()),
                sub_type: Some(0),
                emoji_id: None,
            },
            InboundMediaSegment {
                seg_type: "image".into(),
                file: "photo.png".into(), // 重复 file 应去重
                url: None,
                summary: None,
                sub_type: Some(0),
                emoji_id: None,
            },
            InboundMediaSegment {
                seg_type: "mface".into(),
                file: "anim.gif".into(),
                url: None,
                summary: Some("[动画表情]".into()),
                sub_type: Some(1),
                emoji_id: Some("e1".into()),
            },
        ];

        // 1. should_collect = false（例如 vision=off 且未开启 img2img）时直接返回空，不发任何网络请求
        let off_collected = collect_turn_images_with_client(
            false,
            SsrfMode::Strict,
            &[],
            &segments,
            Some(&client),
            10,
            |_, _| {},
        )
        .await;
        assert!(off_collected.images.is_empty());
        assert!(!off_collected.has_animated);
        assert_eq!(off_collected.attempted_count, 0);
        assert_eq!(off_collected.failed_count, 0);

        // 2. should_collect = true 拉取 2 张去重后的图，并识别动图
        let mut warns = Vec::new();
        let collected = collect_turn_images_with_client(
            true,
            SsrfMode::Strict,
            &[],
            &segments,
            Some(&client),
            10,
            |code, msg| {
                warns.push((code.to_string(), msg));
            },
        )
        .await;
        let imgs = collected.images;
        let has_anim = collected.has_animated;
        assert!(warns.is_empty(), "unexpected warns: {warns:?}");
        assert_eq!(collected.attempted_count, 2);
        assert_eq!(collected.failed_count, 0);
        assert_eq!(imgs.len(), 2);
        assert!(has_anim);
        assert_eq!(imgs[0].media_type, "image/png");
        assert_eq!(imgs[0].data, png_b64);
        assert!(!imgs[0].is_animated);
        assert_eq!(imgs[1].media_type, "image/gif");
        assert_eq!(imgs[1].data, gif_b64);
        assert!(imgs[1].is_animated);

        // 3. 验证 turn payload 结构
        let cfg = AurabotConfig::default();
        let turn = sample_turn(
            ChatTarget::private("20001", "用户甲"),
            "你看这两张图",
            segments,
        );
        let user_msg = format_user_message_with_animation_hint(&turn.prompt_text, has_anim);
        assert!(user_msg.contains("动图/GIF"));
        let payload = build_core_turn_payload(
            &turn,
            &cfg,
            "20001",
            "用户甲",
            "静态人设",
            "动态心情与记忆",
            &user_msg,
            vec![],
            Value::Null,
            &imgs,
            "auto",
            false,
            &[],
        );
        assert_eq!(payload["visionMode"], "auto");
        assert_eq!(payload["dynamicContext"], "动态心情与记忆");
        assert_eq!(payload["systemPrompt"], "静态人设");
        assert_eq!(payload["images"].as_array().map(|a| a.len()), Some(2));
        assert_eq!(payload["images"][0]["type"], "image");
        assert_eq!(payload["images"][0]["mediaType"], "image/png");
        assert_eq!(payload["images"][1]["mediaType"], "image/gif");

        server.await.unwrap();
    }

    #[tokio::test]
    async fn test_p2_outbound_image_blocks_arbitrary_files_and_allows_trusted_dirs() {
        let base = std::env::temp_dir().join(format!(
            "as-kernel-p2-img-{}-{}",
            std::process::id(),
            now_millis()
        ));
        let stickers = base.join("stickers");
        let cache = base.join("cache");
        let generated = base.join("generated");
        std::fs::create_dir_all(&stickers).unwrap();
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::create_dir_all(&generated).unwrap();

        let png_bytes: Vec<u8> = vec![
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H',
            b'D', b'R',
        ];

        // 敏感文件放在 aurabot_dir 根部，以及伪造为 .png 后缀的文本文件放在 cache
        let cfg_file = base.join("config.json");
        let dpapi_file = base.join("secrets.dpapi");
        let outside_png = base.join("outside.png");
        let fake_img = cache.join("fake_secret.png");
        let ok_sticker = stickers.join("happy.png");
        let ok_generated = generated.join("art.png");

        std::fs::write(&cfg_file, br#"{"apiKey":"sk-secret"}"#).unwrap();
        std::fs::write(&dpapi_file, b"DPAPI_SECRET_BLOB").unwrap();
        std::fs::write(&outside_png, &png_bytes).unwrap();
        std::fs::write(&fake_img, b"NOT A REAL IMAGE").unwrap();
        std::fs::write(&ok_sticker, &png_bytes).unwrap();
        std::fs::write(&ok_generated, &png_bytes).unwrap();

        // 1. 严禁读取 config.json / .dpapi / 非受信子目录文件 / UNC / 设备路径
        for blocked in [
            cfg_file.to_string_lossy().to_string(),
            dpapi_file.to_string_lossy().to_string(),
            outside_png.to_string_lossy().to_string(),
            r"\\attacker.example\share\a.png".to_string(),
            r"\\?\C:\Windows\a.png".to_string(),
            "file://attacker/share/a.png".to_string(),
        ] {
            let res = load_safe_outbound_local_image(&blocked, &base).await;
            assert!(res.is_err(), "outbound image must block: {blocked}");
        }

        // 2. 受信目录内的非图片文件必须被魔数校验拦截
        let err_fake = load_safe_outbound_local_image(&fake_img.to_string_lossy(), &base)
            .await
            .unwrap_err();
        assert!(err_fake.contains("魔数"));

        // 3. 受信子目录 stickers / generated 内的合法 PNG 必须放行
        let (_, b1) = load_safe_outbound_local_image(&ok_sticker.to_string_lossy(), &base)
            .await
            .expect("trusted sticker PNG should be allowed");
        assert_eq!(b1, png_bytes);

        let (_, b2) = load_safe_outbound_local_image(&ok_generated.to_string_lossy(), &base)
            .await
            .expect("trusted generated PNG should be allowed");
        assert_eq!(b2, png_bytes);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_image_gen_local_key_discovery_and_turn_response_generated_images() {
        let base = std::env::temp_dir().join(format!("as-ig-key-{}", now_millis()));
        let local_dir = base.join("local");
        std::fs::create_dir_all(&local_dir).unwrap();
        let fake_tok = format!("{}{}", "tok", "_unit_test_local_key");
        std::fs::write(local_dir.join(".ssll-api-key"), format!("{fake_tok}\n")).unwrap();

        let cfg = AurabotConfig::from_json_str(
            &json!({
                "imageGen": {
                    "enabled": true,
                    "provider": "openai",
                    "baseUrl": "https://api.example.com/v1",
                    "model": "gpt-image-2.6-sunburst",
                    "apiKey": ""
                }
            })
            .to_string(),
        )
        .expect("cfg");

        assert!(is_image_gen_ready(&cfg));
        let found = agent_soul_aurabot::companion::ImageGenClient::resolve_api_key_in_dir(
            &cfg,
            Some(&base),
        );
        assert_eq!(found.as_deref(), Some(fake_tok.as_str()));

        // 验证相对 imageGenKeyFile 的 `..` 路径穿越不会逃逸出 aurabot_dir
        let bad_cfg = AurabotConfig::from_json_str(
            &json!({
                "imageGen": { "enabled": true, "apiKey": "" },
                "imageGenKeyFile": "../../outside.key"
            })
            .to_string(),
        )
        .expect("bad_cfg");
        // 仍安全回退到 local/.ssll-api-key，而不是去读外部路径
        let safe_found = agent_soul_aurabot::companion::ImageGenClient::resolve_api_key_in_dir(
            &bad_cfg,
            Some(&base),
        );
        assert_eq!(safe_found.as_deref(), Some(fake_tok.as_str()));

        // 验证 CoreTurnResponse 反序列化 generatedImages
        let parsed: CoreTurnResponse = serde_json::from_str(
            &json!({
                "ok": true,
                "reply": "画好了！",
                "model": "deepseek-v4.1-flash",
                "generatedImages": ["C:\\tmp\\paintings\\a.png"]
            })
            .to_string(),
        )
        .expect("CoreTurnResponse");
        assert_eq!(parsed.generated_images, vec!["C:\\tmp\\paintings\\a.png"]);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_img2img_character_refs_turn_refs_and_multipart_body() {
        let base = std::env::temp_dir().join(format!("as-img2img-refs-{}", now_millis()));
        let refs_dir = base.join("refs");
        std::fs::create_dir_all(&refs_dir).unwrap();
        let png_bytes: Vec<u8> = vec![
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H',
            b'D', b'R',
        ];
        std::fs::write(refs_dir.join("yanqing-sheet.png"), &png_bytes).unwrap();
        // 放一个非图片干扰文件与父级外的文件验证隔离
        std::fs::write(refs_dir.join("notes.txt"), b"not an image").unwrap();
        std::fs::write(base.join("outside.png"), &png_bytes).unwrap();

        // 1) characterRefImages 为空时自动扫描 refs/ 仅加载合法图片
        let cfg_auto = AurabotConfig::from_json_str(
            &json!({ "imageGen": { "enabled": true, "img2img": true } }).to_string(),
        )
        .unwrap();
        let auto_refs = load_character_ref_images(&cfg_auto, &base);
        assert_eq!(auto_refs.len(), 1);
        assert_eq!(auto_refs[0].filename, "yanqing-sheet.png");
        assert_eq!(auto_refs[0].mime, "image/png");

        // 2) 显式 characterRefImages 中的 `..` 路径穿越必须被拦掉
        let cfg_trav = AurabotConfig::from_json_str(
            &json!({
                "imageGen": {
                    "enabled": true,
                    "img2img": true,
                    "characterRefImages": ["../outside.png", "refs/yanqing-sheet.png"]
                }
            })
            .to_string(),
        )
        .unwrap();
        let safe_refs = load_character_ref_images(&cfg_trav, &base);
        assert_eq!(safe_refs.len(), 1);
        assert_eq!(safe_refs[0].filename, "yanqing-sheet.png");

        // 3) 本回合入站图落盘与 token 白名单读取
        let enc = EncodedTurnImage::from_bytes(&png_bytes, Some("cat.png".to_string())).unwrap();
        let infos = persist_turn_ref_images(&base, &[enc], now_millis());
        assert_eq!(infos.len(), 1);
        assert_eq!(infos[0].index, 0);
        let loaded = load_turn_ref_image_by_token(&base, &infos[0].token).expect("valid token");
        assert_eq!(loaded.bytes, png_bytes);
        assert!(load_turn_ref_image_by_token(&base, "../../outside").is_none());

        // 4) 验证 multipart/form-data 单图(image)与多图(image[]) 编码结构
        let mp_single = agent_soul_aurabot::companion::build_multipart_image_edit_body(
            "TESTBND",
            "gpt-image-2.6-sunburst",
            "cafe scene",
            "1024x1536",
            false,
            &safe_refs,
        );
        let mp_single_str = String::from_utf8_lossy(&mp_single);
        assert!(mp_single_str.contains("name=\"model\"\r\n\r\ngpt-image-2.6-sunburst"));
        assert!(mp_single_str.contains("name=\"image\"; filename=\"yanqing-sheet.png\""));
        assert!(mp_single_str.contains("--TESTBND--\r\n"));

        let multi = vec![safe_refs[0].clone(), loaded];
        let mp_multi = agent_soul_aurabot::companion::build_multipart_image_edit_body(
            "TESTBND",
            "gpt-image-2.6-sunburst",
            "dual ref",
            "1024x1024",
            true,
            &multi,
        );
        let mp_multi_str = String::from_utf8_lossy(&mp_multi);
        assert!(mp_multi_str.contains("name=\"output_format\"\r\n\r\ngif"));
        assert!(mp_multi_str.contains("name=\"image[]\"; filename=\"yanqing-sheet.png\""));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn test_p0_02_and_p1_13_outbox_lease_guard_core_route_and_honest_five_states() {
        use axum::routing::post;
        use axum::{Json, Router};
        use parking_lot::Mutex as SyncMutex;
        use std::sync::Arc;

        let onebot_hits = Arc::new(SyncMutex::new(Vec::<String>::new()));
        let ob_c = onebot_hits.clone();
        let ob_app = Router::new().route(
            "/{action}",
            post(
                move |axum::extract::Path(action): axum::extract::Path<String>| {
                    let ob_c = ob_c.clone();
                    async move {
                        ob_c.lock().push(action);
                        Json(json!({ "status": "ok", "retcode": 0, "data": { "message_id": 42 } }))
                    }
                },
            ),
        );
        let ob_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ob_port = ob_listener.local_addr().unwrap().port();
        let ob_srv = tokio::spawn(async move {
            let _ = axum::serve(ob_listener, ob_app).await;
        });

        let core_dispatches = Arc::new(SyncMutex::new(Vec::<Value>::new()));
        let cd_c = core_dispatches.clone();
        let mismatch_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mismatch_c = mismatch_count.clone();
        let core_app = Router::new()
            .route(
                "/api/presence/leases/acquire",
                post(move |Json(body): Json<Value>| async move {
                    let channel = body
                        .get("channelId")
                        .and_then(Value::as_str)
                        .unwrap_or("qq_onebot");
                    let instance = body
                        .get("instanceId")
                        .and_then(Value::as_str)
                        .unwrap_or("instance");
                    (
                        http::StatusCode::OK,
                        Json(json!({
                            "ok": true,
                            "leaseEpoch": 2,
                            "leaseHandle": "refreshed-handle",
                            "lease": {
                                "channelId": channel,
                                "state": "active",
                                "runtime": "rust_connector",
                                "instanceId": instance,
                                "configVersion": 1,
                                "leaseEpoch": 2,
                                "expiresAtMs": now_millis() + 60_000
                            }
                        })),
                    )
                }),
            )
            .route(
                "/api/presence/outbox/dispatch",
                post(move |Json(body): Json<Value>| {
                    let cd_c = cd_c.clone();
                    let mismatch_c = mismatch_c.clone();
                    async move {
                        cd_c.lock().push(body.clone());
                        let txt = body.to_string();
                        if txt.contains("trigger-mismatch")
                            && mismatch_c.fetch_add(1, Ordering::AcqRel) == 0
                        {
                            return (
                                http::StatusCode::FORBIDDEN,
                                Json(json!({
                                    "code": "LEASE_OWNERSHIP_MISMATCH",
                                    "error": "LEASE_HANDLE_MISMATCH",
                                    "expectedEpoch": 2
                                })),
                            );
                        }
                        if txt.contains("trigger-unconfirmed") {
                            return (
                                http::StatusCode::OK,
                                Json(json!({
                                    "ok": false,
                                    "state": "unconfirmed",
                                    "reason": "upstream_timeout_after_send"
                                })),
                            );
                        }
                        if txt.contains("trigger-queued") {
                            return (
                                http::StatusCode::OK,
                                Json(json!({
                                    "ok": true,
                                    "state": "queued",
                                    "commandId": "core-q-1"
                                })),
                            );
                        }
                        if txt.contains("trigger-nested-receipt") {
                            return (
                                http::StatusCode::OK,
                                Json(json!({
                                    "ok": true,
                                    "state": "sent",
                                    "record": {
                                        "externalMessageId": "556677"
                                    }
                                })),
                            );
                        }
                        (
                            http::StatusCode::OK,
                            Json(json!({
                                "ok": true,
                                "state": "sent",
                                "messageId": 9876,
                                "externalMessageId": "onebot-9876"
                            })),
                        )
                    }
                }),
            );
        let core_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let core_port = core_listener.local_addr().unwrap().port();
        let core_srv = tokio::spawn(async move {
            let _ = axum::serve(core_listener, core_app).await;
        });

        let base = std::env::temp_dir().join(format!(
            "as-p002-p113-{}-{}",
            std::process::id(),
            now_millis()
        ));
        let ab_dir = base.join("aurabot");
        std::fs::create_dir_all(&ab_dir).unwrap();
        std::fs::write(
            ab_dir.join("config.json"),
            json!({
                "enabled": true,
                "dryRun": false,
                "gateway": "onebot",
                "presenceCoreOutbox": true,
                "onebot": { "httpUrl": format!("http://127.0.0.1:{ob_port}"), "wsUrl": "" }
            })
            .to_string(),
        )
        .unwrap();

        let core_url = format!("http://127.0.0.1:{core_port}");
        let rt = AurabotRuntimeState::init_with_core_url(&base, Some(&core_url));
        let gw = OneBotOutboxGateway::new(rt.clone(), OutboundCause::Reply);

        // 1. P0-02：无有效租约时，直接出站与定时 flush_outbox 必须全部 fail-closed，0 外部调用
        {
            let mut q = rt.outbox.lock().await;
            let _ = q.enqueue(
                "send_group_msg",
                "group:90000001",
                &[OneBotSegment::text("queued-without-lease")],
                json!({ "group_id": 90000001u64, "message": [] }),
                "reply",
                "note",
                None,
                now_millis(),
            );
        }
        let (sent_cnt, _, left_cnt) = flush_outbox(&rt).await;
        assert_eq!(sent_cnt, 0);
        assert_eq!(left_cnt, 1);
        assert!(onebot_hits.lock().is_empty());
        assert!(core_dispatches.lock().is_empty());

        let blocked = gw
            .dispatch_segments_honest("group:90000001", &[OneBotSegment::text("hi")], "hi")
            .await;
        assert!(matches!(blocked, OutboundDeliveryResult::Failed { .. }));
        assert!(!blocked.is_confirmed_sent());
        assert!(onebot_hits.lock().is_empty());

        // 2. 非白名单动作直接被拒
        let unwhitelisted = gw
            .dispatch_action_honest("set_group_whole_ban", "group:90000001", json!({}))
            .await;
        assert_eq!(
            unwhitelisted,
            OutboundDeliveryResult::Failed {
                reason: "action_not_whitelisted".to_string()
            }
        );

        // 3. 授予有效 Rust 租约后，presenceCoreOutbox=true 走 Core Outbox 命令协议且绝不旁路直调 OneBot
        let now = now_millis();
        rt.acquire_rust_presence_lease("qq_onebot", 1, 60_000, now)
            .expect("acquire lease");

        let queued_res = gw
            .dispatch_segments_honest(
                "group:90000001",
                &[OneBotSegment::text("trigger-queued")],
                "q",
            )
            .await;
        assert!(matches!(queued_res, OutboundDeliveryResult::Queued { .. }));
        assert!(!queued_res.is_confirmed_sent());

        let unconf_res = gw
            .dispatch_segments_honest(
                "group:90000001",
                &[OneBotSegment::text("trigger-unconfirmed")],
                "u",
            )
            .await;
        assert!(matches!(
            unconf_res,
            OutboundDeliveryResult::Unconfirmed { .. }
        ));
        assert!(!unconf_res.is_confirmed_sent());

        let sent_res = gw
            .dispatch_segments_honest("group:90000001", &[OneBotSegment::text("real-ok")], "ok")
            .await;
        assert_eq!(
            sent_res,
            OutboundDeliveryResult::Sent {
                message_id: Some(9876),
                external_message_id: Some("onebot-9876".to_string())
            }
        );
        assert!(sent_res.is_confirmed_sent());

        let recovered = gw
            .dispatch_segments_honest(
                "group:90000001",
                &[OneBotSegment::text("trigger-mismatch")],
                "recover",
            )
            .await;
        assert!(recovered.is_confirmed_sent());
        assert_eq!(
            mismatch_count.load(Ordering::Acquire),
            2,
            "one rejection plus one retry"
        );
        let dispatches = core_dispatches.lock();
        assert_eq!(
            dispatches.len(),
            5,
            "mismatch must produce exactly one retry"
        );
        assert_eq!(dispatches[3]["leaseEpoch"], 1);
        assert_eq!(dispatches[3]["runtime"], "rust_connector");
        assert_eq!(dispatches[3]["instanceId"], rt.instance_id);
        assert_eq!(dispatches[4]["leaseEpoch"], 2);
        assert_eq!(dispatches[4]["runtime"], "rust_connector");
        assert_eq!(dispatches[4]["instanceId"], rt.instance_id);
        assert_eq!(dispatches[4]["leaseHandle"], "refreshed-handle");
        drop(dispatches);
        assert!(
            onebot_hits.lock().is_empty(),
            "Core Outbox mode must NEVER bypass to direct OneBot"
        );
        assert_eq!(core_dispatches.lock().len(), 5);

        // 3b. 即便本地租约快照 instance_id 意外为空、Core 响应只把 externalMessageId 放在 record 中，
        // build_outbox_envelope 与 flush_outbox 仍必须自动兜底非空 runtime + instanceId 并诚实判为 Sent
        {
            let mut l = rt.presence_lease.write();
            l.instance_id.clear();
        }
        let nested_res = gw
            .dispatch_segments_honest(
                "group:90000001",
                &[OneBotSegment::text("trigger-nested-receipt")],
                "nested",
            )
            .await;
        assert_eq!(
            nested_res,
            OutboundDeliveryResult::Sent {
                message_id: Some(556677),
                external_message_id: Some("556677".to_string()),
            }
        );
        let (flushed_sent, _, flushed_left) = flush_outbox(&rt).await;
        assert_eq!(flushed_sent, 1);
        assert_eq!(flushed_left, 0);
        {
            let dispatches = core_dispatches.lock();
            assert_eq!(dispatches.len(), 7);
            assert_eq!(dispatches[5]["runtime"], "rust_connector");
            assert_eq!(dispatches[5]["instanceId"], rt.instance_id);
            assert_eq!(dispatches[6]["runtime"], "rust_connector");
            assert_eq!(dispatches[6]["instanceId"], rt.instance_id);
        }

        // 4. P0-02：Core Outbox 地址非法时严禁回落直调 OneBot，返回 core_outbox_required 并记 OUTBOX_BYPASS_BLOCKED
        *rt.core_url.write() = String::new();
        let no_core_res = gw
            .dispatch_segments_honest("group:90000001", &[OneBotSegment::text("no-core")], "nc")
            .await;
        assert_eq!(
            no_core_res,
            OutboundDeliveryResult::Failed {
                reason: "core_outbox_required".to_string()
            }
        );
        assert!(
            onebot_hits.lock().is_empty(),
            "missing core_url must NEVER fall back to direct OneBot"
        );
        let logs =
            rt.api_state
                .runtime_log
                .query(None, Some("outbox"), Some("OUTBOX_BYPASS_BLOCKED"), 10);
        assert!(logs.total >= 1, "expected OUTBOX_BYPASS_BLOCKED log entry");
        *rt.core_url.write() = core_url;

        // 5. P1-13：DryRun 绝不记作已送达
        rt.api_state.config.write().dry_run = true;
        let dry_res = gw
            .dispatch_segments_honest("group:90000001", &[OneBotSegment::text("dry")], "dry")
            .await;
        assert_eq!(dry_res, OutboundDeliveryResult::DryRun);
        assert!(!dry_res.is_confirmed_sent());

        ob_srv.abort();
        core_srv.abort();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn test_draw_tool_errors_when_all_turn_ref_tokens_missing() {
        let base = std::env::temp_dir().join(format!(
            "as-kernel-draw-missing-ref-{}-{}",
            std::process::id(),
            now_millis()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let rt = AurabotRuntimeState::init(&base);
        {
            let mut cfg = rt.api_state.config.write();
            cfg.enabled = true;
            cfg.image_gen.enabled = true;
            cfg.image_gen.provider = "openai".into();
            cfg.image_gen.base_url = "https://api.openai.com/v1".into();
            cfg.image_gen.api_key = "sk-test-dummy-key-123456".into();
            cfg.image_gen.model = "gpt-image-1".into();
            cfg.image_gen.img2img = true;
            cfg.image_gen.owner_only = false;
        }

        let req = InternalDrawToolRequest {
            chat_key: "private:10001".into(),
            is_group: false,
            group_id: None,
            user_id: Some("10001".into()),
            is_owner: true,
            prompt: "按参考图画一只蓝猫".into(),
            shape: None,
            size: None,
            as_gif: false,
            use_self_ref: false,
            turn_ref_tokens: vec!["tr_expired_00000001_0".into()],
        };

        let err = execute_internal_draw_tool(&rt, req)
            .await
            .expect_err("all missing turn_ref_tokens must fail explicitly instead of silently degrading");
        assert_eq!(
            err,
            "指定的参考图已过期或未能读取，请重新发送参考图后再试"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn test_image_fetch_failure_sanitized_hint_and_vision_off_img2img_decouple() {
        // 1. 拉图失败应返回脱敏原因并生成明确提示（绝不泄露 URL token/cookie/IP）
        let fail_seg = InboundMediaSegment {
            seg_type: "image".into(),
            file: "bad.png".into(),
            url: Some("http://127.0.0.1:9999/secret?token=super_secret_tok".into()),
            summary: None,
            sub_type: Some(0),
            emoji_id: None,
        };
        let mut warns = Vec::new();
        let collected = collect_turn_images_with_client(
            true,
            SsrfMode::Strict,
            &[],
            &[fail_seg],
            None,
            5,
            |code, msg| warns.push((code.to_string(), msg)),
        )
        .await;
        assert_eq!(collected.attempted_count, 1);
        assert_eq!(collected.failed_count, 1);
        assert!(collected.images.is_empty());
        assert_eq!(warns.len(), 1);
        assert!(!warns[0].1.contains("super_secret_tok"));

        let hint = format_inbound_image_failure_hint(
            collected.attempted_count,
            collected.failed_count,
            &collected.failure_reasons,
        )
        .expect("should produce failure hint");
        assert!(hint.contains("【入站图片拉取提示】"));
        assert!(hint.contains("发来了 1 张图片，但有 1 张拉取失败"));
        assert!(hint.contains("安全策略拦截了该图片地址"));
        assert!(!hint.contains("super_secret_tok"));
        assert!(!hint.contains("127.0.0.1"));

        // 2. 验证 visionMode == "off" 且 img2img 开启时：
        //    collect 仍拉取入站图片落盘给 turnRefImages，而 payload.images 保持为空
        let base = std::env::temp_dir().join(format!(
            "as-kernel-vision-off-img2img-{}-{}",
            std::process::id(),
            now_millis()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let snowluma_cache = base.join("snowluma-cache");
        std::fs::create_dir_all(&snowluma_cache).unwrap();
        let cached_png = snowluma_cache.join("cached_ref.png");
        let png_bytes: Vec<u8> = vec![
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H',
            b'D', b'R',
        ];
        std::fs::write(&cached_png, &png_bytes).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let cached_path_str = cached_png.to_string_lossy().to_string();
        let ob_srv = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let _ = sock.read(&mut buf).await.unwrap();
            let body = json!({
                "status": "ok",
                "retcode": 0,
                "data": { "file": cached_path_str }
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        });

        let mut cfg = AurabotConfig::default();
        cfg.model.vision = "off".into();
        cfg.snowluma.dir = snowluma_cache.to_string_lossy().to_string();
        cfg.image_gen.enabled = true;
        cfg.image_gen.provider = "openai".into();
        cfg.image_gen.base_url = "https://api.openai.com/v1".into();
        cfg.image_gen.api_key = "sk-test-1234567890".into();
        cfg.image_gen.model = "gpt-image-1".into();
        cfg.image_gen.img2img = true;

        let roots = build_runtime_allowed_media_roots(&base, &cfg);
        assert!(roots.iter().any(|p| p == &base));
        assert!(roots.iter().any(|p| p == &snowluma_cache));

        let client = OneBotClient::new(format!("http://{addr}"), "", "", "");
        let seg = InboundMediaSegment {
            seg_type: "image".into(),
            file: "cached_ref.png".into(),
            url: None,
            summary: Some("测试参考图".into()),
            sub_type: Some(0),
            emoji_id: None,
        };
        let vision_enabled = normalize_vision_mode(&cfg.model.vision) != "off";
        let img2img_ready = is_image_gen_ready(&cfg) && cfg.image_gen.img2img;
        assert!(!vision_enabled);
        assert!(img2img_ready);

        let collected2 = collect_turn_images_with_client(
            vision_enabled || img2img_ready,
            SsrfMode::parse(&cfg.security.ssrf_mode),
            &roots,
            &[seg.clone()],
            Some(&client),
            5,
            |_, _| {},
        )
        .await;
        assert_eq!(collected2.images.len(), 1);
        let turn_refs = persist_turn_ref_images(&base, &collected2.images, now_millis());
        assert_eq!(turn_refs.len(), 1);

        let vision_images: &[EncodedTurnImage] = if vision_enabled {
            &collected2.images
        } else {
            &[]
        };
        let turn = sample_turn(ChatTarget::private("20001", "用户"), "按图画", vec![seg]);
        let payload = build_core_turn_payload(
            &turn,
            &cfg,
            "20001",
            "用户",
            "sys",
            "",
            "按图画",
            vec![],
            Value::Null,
            vision_images,
            "off",
            false,
            &turn_refs,
        );
        assert_eq!(payload["visionMode"], "off");
        assert_eq!(payload["images"].as_array().map(|a| a.len()), Some(0));
        assert_eq!(
            payload["turnRefImages"].as_array().map(|a| a.len()),
            Some(1)
        );

        ob_srv.await.unwrap();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn utf8_redaction_and_error_sanitizer_handle_multibyte_cjk() {
        let long_cjk = "你好世界测试".repeat(60);
        assert!(redact_media_key_for_log(&long_cjk).len() > 0);
        assert_eq!(
            redact_media_key_for_log("https://example.com/a.png?token=secret123"),
            "https://example.com/a.png"
        );
        assert!(redact_media_key_for_log("中文前缀://foo?bar=1").contains("中文前缀"));
        assert_eq!(
            sanitize_image_fetch_error("下载失败 HTTP 404 未找到"),
            "图片服务器返回 HTTP 404"
        );
        assert_eq!(sanitize_image_fetch_error("HTTP "), "图片拉取失败");
    }
}
