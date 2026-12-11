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
use agent_soul_aurabot::chat::outbound_guard::{
    clean_outbound_text, sanitize_outbound_segments_for_filtered_title, DeliveryOutcome,
    OutboundAction, OutboundCause, OutboundTier,
};
use agent_soul_aurabot::chat::reply_parser::{parse_reply, ReplyAction, ReplyParseOptions};
use agent_soul_aurabot::companion::{ImageGenRequest, MemoryFileStore, MoodStore, StickerLibrary};
use agent_soul_aurabot::config::{redact_secrets, AurabotConfig};
use agent_soul_aurabot::media::{path_to_file_url, send_image_buffer, PaintingStore};
use agent_soul_aurabot::onebot::{now_millis, GroupMemberInfo, OneBotSegment};
use agent_soul_aurabot::persona::{render_rules_text, RulesKind};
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
const VOICE_PAUSE_MS: u64 = 1200;
const BUBBLE_PAUSE_MS: u64 = 350;
const GROUP_MEMBER_CACHE_TTL_MS: u64 = 120_000;

/// 具体 OneBot 出站网关：统一承载 `dryRun`、`OutboundPolicyGovernor`、动态 `OneBotClient` 与 `LocalOutboxQueue` 断线入队。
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

    fn admit_outbound(&self, chat_id: &str, cfg: &AurabotConfig) -> Result<Option<String>, OutboxGatewayError> {
        let tier = match cfg.outbound_policy.tier.trim().to_ascii_lowercase().as_str() {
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

    async fn enqueue_transport_fallback(
        &self,
        action: &str,
        chat_id: &str,
        segments: &[OneBotSegment],
        params: Value,
        note: &str,
    ) -> bool {
        let now = now_millis();
        let kind = match self.cause {
            OutboundCause::Background => "proactive",
            _ => "reply",
        };
        let queued_id = {
            let mut q = self.runtime.outbox.lock().await;
            q.enqueue(action, chat_id, segments, params.clone(), kind, note, None, now)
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
                    &format!("OneBot 传输层暂不可达，已将文本消息加入断线补发队列 ({chat_id})"),
                    Some(&id),
                );
                true
            }
            Err(_) => false,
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
            let cfg = self.runtime.api_state.config.read().clone();
            if cfg.dry_run {
                self.runtime.api_state.log_event(
                    "info",
                    "chat",
                    "DRY_RUN_OUTBOUND",
                    &format!("试运行模式拦截出站消息 -> {chat_id}"),
                    Some(note),
                );
                return Ok(None);
            }

            let (is_group, target_num) = Self::parse_chat_target(chat_id)?;
            let reserve_id = self.admit_outbound(chat_id, &cfg)?;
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
                    Ok(Some(mid))
                }
                Err(err) if err.is_transport() => {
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
                    let queued = self
                        .enqueue_transport_fallback(action, chat_id, segments, params, note)
                        .await;
                    let outcome = if queued {
                        DeliveryOutcome::Queued
                    } else {
                        DeliveryOutcome::Failed
                    };
                    self.settle_outbound(reserve_id.as_deref(), outcome);
                    if queued {
                        Ok(None)
                    } else {
                        Err(OutboxGatewayError::Unavailable(err.to_string()))
                    }
                }
                Err(err) if err.is_uncertain() => {
                    // Uncertain 绝对不入队、不退款，避免重复发
                    self.settle_outbound(reserve_id.as_deref(), DeliveryOutcome::Uncertain);
                    Err(OutboxGatewayError::Unavailable(err.to_string()))
                }
                Err(err) => {
                    self.settle_outbound(reserve_id.as_deref(), DeliveryOutcome::Failed);
                    Err(OutboxGatewayError::Unavailable(err.to_string()))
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
            let cfg = self.runtime.api_state.config.read().clone();
            if cfg.dry_run {
                self.runtime.api_state.log_event(
                    "info",
                    "chat",
                    "DRY_RUN_POKE",
                    &format!("试运行模式拦截戳一戳 -> {chat_id} ({user_id})"),
                    None,
                );
                return Ok(());
            }
            let (is_group, target_num) = Self::parse_chat_target(chat_id)?;
            let uid = user_id
                .trim()
                .parse::<u64>()
                .map_err(|_| OutboxGatewayError::BadTarget(user_id.to_string()))?;
            let client = self.runtime.onebot.current();
            let gid_opt = is_group.then_some(target_num);
            client
                .send_poke(gid_opt, uid)
                .await
                .map_err(|e| OutboxGatewayError::Unavailable(e.to_string()))
        })
    }

    fn act<'a>(
        &'a self,
        action: &'a str,
        params: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, OutboxGatewayError>> + Send + 'a>> {
        Box::pin(async move {
            let cfg = self.runtime.api_state.config.read().clone();
            if cfg.dry_run {
                return Ok(json!({ "dryRun": true, "action": action }));
            }
            let client = self.runtime.onebot.current();
            client
                .call_action(action, params, None)
                .await
                .map_err(|e| OutboxGatewayError::Unavailable(e.to_string()))
        })
    }
}

/// 立即冲刷 `LocalOutboxQueue` 并同步清理 SQLite `outbox_queue` 表。
pub async fn flush_outbox(runtime: &AurabotRuntimeState) -> (usize, usize, usize) {
    let cfg = runtime.api_state.config.read().clone();
    if cfg.dry_run || cfg.effective_http_url().is_empty() {
        let left = runtime.outbox.lock().await.len();
        return (0, 0, left);
    }

    let now = now_millis();
    let client = runtime.onebot.current();
    let report = {
        let mut q = runtime.outbox.lock().await;
        if q.is_empty() {
            let _ = runtime.api_state.storage.prune_expired_outbox(now);
            return (0, 0, 0);
        }
        q.flush(now, |item| {
            let client = client.clone();
            let action = item.action.clone();
            let params = item.params.clone();
            async move { client.call_action(&action, params, None).await }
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
    let rt_outbox = runtime;
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(OUTBOX_FLUSH_INTERVAL_SECS));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                    let _ = flush_outbox(&rt_outbox).await;
                    rt_outbox.refresh_snowluma_probe_bg().await;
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
            format!(
                "解析 Core 响应失败 (HTTP {}): {e} body={}",
                status.as_u16(),
                &raw_text[..raw_text.len().min(200)]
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

fn build_system_prompt(runtime: &AurabotRuntimeState, cfg: &AurabotConfig, turn: &TurnSnapshot) -> String {
    let now = now_millis();
    let persona_body = runtime.api_state.personas.current_text(&cfg.persona.current);
    let is_owner_private = turn.chat.kind == ChatKind::Private && turn.turn_has_owner;
    let rules_kind = if is_owner_private {
        RulesKind::Private
    } else {
        RulesKind::Social
    };
    let disabled = build_disabled_modules(cfg);
    let rules = render_rules_text(rules_kind, cfg, &disabled, &[]);

    let mut sections: Vec<String> = Vec::with_capacity(5);
    if !persona_body.trim().is_empty() {
        sections.push(persona_body.trim().to_string());
    }
    if !rules.trim().is_empty() {
        sections.push(rules);
    }

    // 心情行
    let mood_store = MoodStore::new(runtime.aurabot_dir.join("mood.json"));
    let mood_line = mood_store.context_line(cfg, now);
    if !mood_line.trim().is_empty() {
        sections.push(mood_line);
    }

    // 轻量记忆召回
    if cfg.memory.enabled && cfg.memory.recall_count > 0 {
        let mem_store = MemoryFileStore::new(runtime.aurabot_dir.join("memories.json"));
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

fn resolve_model_override(cfg: &AurabotConfig, chat_id: &str) -> Value {
    if let Some(chat_models) = cfg
        .extra
        .get("chatModels")
        .or_else(|| cfg.extra.get("chat_models"))
        .and_then(Value::as_object)
    {
        if let Some(ov) = chat_models.get(chat_id) {
            if !ov.is_null() {
                return ov.clone();
            }
        }
    }
    if !cfg.model.model.trim().is_empty() || !cfg.model.provider.trim().is_empty() {
        let mut obj = serde_json::Map::new();
        if !cfg.model.provider.trim().is_empty() {
            obj.insert("provider".to_string(), json!(cfg.model.provider.trim()));
        }
        if !cfg.model.model.trim().is_empty() {
            obj.insert("model".to_string(), json!(cfg.model.model.trim()));
        }
        if !obj.is_empty() {
            return Value::Object(obj);
        }
    }
    Value::Null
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
    let history = build_history_json(runtime, &turn.chat.chat_id);
    let model_override = resolve_model_override(&cfg, &turn.chat.chat_id);

    let payload = json!({
        "chatKey": turn.chat.chat_id,
        "isGroup": is_group,
        "groupId": if is_group { Value::String(group_id_str.clone()) } else { Value::Null },
        "userId": primary_user_id,
        "senderName": primary_sender_name,
        "isOwner": turn.turn_has_owner,
        "personaId": cfg.persona.current,
        "systemPrompt": system_prompt,
        "userMessage": turn.prompt_text,
        "history": history,
        "modelOverride": model_override,
    });

    let core_url = runtime.core_url.read().clone();
    let soul_token = read_core_soul_token(&runtime.kernel_data_dir);

    let resp = match call_core_aurabot_turn(&core_url, soul_token.as_deref(), &payload).await {
        Ok(r) => r,
        Err(err) => {
            let safe_err = redact_secrets(
                &err,
                &[soul_token.as_deref().unwrap_or("")],
            );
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

    if parsed.silent || parsed.actions.is_empty() {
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

                match gateway.send_segments(&turn.chat.chat_id, &sanitized, &text).await {
                    Ok(mid) => {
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
                    Err(err) => {
                        runtime.api_state.log_event(
                            "error",
                            "chat",
                            "OUTBOUND_TEXT_ERR",
                            &format!("发送文本气泡失败 ({}): {err}", turn.chat.chat_id),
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
                    // 语音关闭时平滑降级为文本发送
                    let clean = clean_outbound_text(&text);
                    if !clean.is_empty() {
                        let segs = [OneBotSegment::text(clean.clone())];
                        if let Ok(mid) = gateway.send_segments(&turn.chat.chat_id, &segs, &clean).await {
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
                        match gateway.send_segments(&turn.chat.chat_id, &segs, "[语音]").await {
                            Ok(mid) => {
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
                            Err(err) => {
                                runtime.api_state.log_event(
                                    "error",
                                    "voice",
                                    "VOICE_SEND_ERR",
                                    &format!("发送语音段失败 ({}): {err}", turn.chat.chat_id),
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
                        if let Ok(mid) = gateway.send_segments(&turn.chat.chat_id, &segs, &text).await {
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
                        if let Ok(mid) = gateway.send_segments(&turn.chat.chat_id, &segs, &format!("[表情:{tag}]")).await {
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
                    if gateway.send_poke(&turn.chat.chat_id, &primary_user_id).await.is_ok() {
                        delivered_any = true;
                        delivered_parts.push("[戳一戳]".to_string());
                    }
                }
            }
            ReplyAction::Image { source } => {
                let sent = send_reply_image_action(runtime, &gateway, &turn.chat.chat_id, &source).await;
                if sent {
                    delivered_any = true;
                    delivered_parts.push(format!("[图片:{source}]"));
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
    let local_path = Path::new(trimmed);
    if local_path.is_file() {
        if let Ok(buf) = fs::read(local_path) {
            return send_image_buffer(chat_id, &buf, Some(local_path), "[图片]", |cid, segs, label| {
                let gw = gateway.clone();
                let cid_s = cid.to_string();
                let lbl = label.to_string();
                async move { gw.send_segments(&cid_s, &segs, &lbl).await.is_ok() }
            })
            .await;
        }
    }
    let segs = [OneBotSegment::image(trimmed.to_string())];
    match gateway.send_segments(chat_id, &segs, "[图片]").await {
        Ok(_) => true,
        Err(err) => {
            runtime.api_state.log_event(
                "warn",
                "media",
                "IMAGE_SEND_ERR",
                &format!("发送图片段失败 ({chat_id}): {err}"),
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
        let _ = gateway.send_segments(&chat.chat_id, &segs, &perm.message).await;
        return;
    }

    if as_gif && !cfg.image_gen.allow_gif && !is_owner {
        let msg = "当前配置未开放非主人画动图哦";
        let _ = gateway
            .send_segments(&chat.chat_id, &[OneBotSegment::text(msg)], msg)
            .await;
        return;
    }

    let req = ImageGenRequest {
        prompt: prompt.clone(),
        shape: None,
        size: None,
        as_gif,
    };

    match runtime.image_gen.generate(&cfg, &req).await {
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
                    async move { gw.send_segments(&cid_s, &segs, &lbl).await.is_ok() }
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
