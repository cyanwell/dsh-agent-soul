//! AgentSoul v2.5 Wave 2 —— Pure-Rust AuraBot 在微内核中的活体运行宿主层。
//!
//! 职责：
//! - 从 `<aurabotDir>/config.json` 加载并归一化 `AurabotConfig`，初始化 SQLite 账本与全部持久化 Store；
//! - 默认当 `cfg.enabled == true` 且存在合法 WS URL（未显式禁用 `rustDirectWs=false` / `AURABOT_RUST_DIRECT_WS=0` / `AURABOT_NO_CONNECT=1`）时，
//!   自动拉起 Pure-Rust RFC 6455 WebSocket 维护协程并支持配置热重载无缝重连；
//! - 动态刷新 `OneBotClient`（供 `TitleFilter`、命令回复与出站网关共享，杜绝启动快照陈旧）；
//! - 承接全链路入站管线：60s `message_id` 去重 → SQLite 留痕 → 忽略自发 → 斜杠命令（主人关机直通）→
//!   白名单/静音门禁 → 群头衔双冷却过滤 → 群策略状态机 → `ChatHub` 防抖合桶；
//! - 驱动后台 400ms Turn Flush + Core `/api/internal/aurabot/turn` 推理 + 富媒体出站 + 10s Outbox 补发；
//! - 为 Desktop 与 Web UI 提供完整字段对齐的 `/kernel/aurabot/status` 与 `/kernel/health` 状态面。

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use agent_soul_aurabot::chat::access::{check_allowed, is_owner};
use agent_soul_aurabot::chat::commands::{
    derive_command_identity_domain, execute_command, parse_command, CommandAction,
    CommandExecContext, CommandIdentityDomain, MuteStore,
};
use agent_soul_aurabot::chat::group_policy::{
    decide_group_reply, policy_for, topic_relevance, GroupReplyInput, GroupReplyMode,
};
use agent_soul_aurabot::chat::hub::{BufferedMessage, ChatHub, ChatKind, ChatTarget};
use agent_soul_aurabot::chat::inbound::{
    extract_reply_message_content, parse_onebot_event, to_onebot_event, InboundEvent,
    InboundMediaSegment, ParsedMessage, PokeEvent,
};
use agent_soul_aurabot::chat::outbound_guard::{
    OutboundCause, OutboundPolicyGovernor, OutboundTier,
};
use agent_soul_aurabot::chat::title_filter::{TitleFilter, TitleLookup};
use agent_soul_aurabot::companion::{
    turn_ref_image_exists, ImageGenClient, MemoryFileEntry, MemoryFileStore, StickerItem,
    StickerLibrary, TurnRefImageInfo, UnifiedEmotionStore,
};
use agent_soul_aurabot::config::AurabotConfig;
use agent_soul_aurabot::http_api::AurabotApiState;
use agent_soul_aurabot::media::{GroupDrawCooldownGuard, MAX_TURN_IMAGES};
use agent_soul_aurabot::onebot::{
    now_millis, GroupMemberInfo, LocalOutboxQueue, OneBotClient, OneBotSegment,
    DEFAULT_OUTBOX_MAX_BYTES, DEFAULT_OUTBOX_MAX_ITEMS,
};
use agent_soul_aurabot::persona::PersonaStore;
use agent_soul_aurabot::presence_bridge::{
    derive_presence_channel_id, project_public_endpoint_url, PresenceLeaseState,
    PublicPresenceConfig, PRESENCE_OWNER_RUST_CONNECTOR,
};
use agent_soul_aurabot::snowluma::{check_webui, check_webui_with_timeout, detect_install};
use agent_soul_aurabot::voice::{
    download_audio_bytes, transcribe_audio_http, DEFAULT_SENSEVOICE_ASR_URL,
};
use agent_soul_aurabot::storage::AurabotStorage;
use agent_soul_aurabot::ws_rfc6455::{
    ReconnectPolicy, WsAuthMode, WsClient, WsClientOptions, WsMessage,
};
use bytes::Bytes;
use http::Method;
use http_body_util::{BodyExt, Full};
use hyper_util::rt::TokioIo;
use parking_lot::{Mutex as SyncMutex, RwLock};
use serde_json::{json, Value};
use tokio::sync::{watch, Mutex as AsyncMutex, Semaphore};

use crate::aurabot_turn::{
    flush_outbox, run_draw_command_job, spawn_background_loops, OneBotOutboxGateway,
};
use crate::peer_probe::{connect_loopback, parse_loopback_http_url};
use crate::turbo_proxy::DEFAULT_SOUL_URL;

pub const AURABOT_RUST_ENGINE_VERSION: &str = "rust-v2.5";
const DEDUP_WINDOW_MS: u64 = 60_000;
const DEDUP_MAX_ENTRIES: usize = 4096;
const MAX_CONCURRENT_TURNS: usize = 8;
const LOGIN_PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const LOGIN_REPROBE_INTERVAL_MS: u64 = 10_000;
const LEASE_CORE_TIMEOUT: Duration = Duration::from_secs(10);
const LEASE_RELEASE_NOTIFY_TIMEOUT: Duration = Duration::from_secs(3);
const LEASE_RENEW_RETRY_DELAY: Duration = Duration::from_millis(800);
const LEASE_RENEW_GRACEFUL_MIN_REMAINING_MS: u64 = 3_000;
const WS_ENDPOINT_PROBE_TIMEOUT: Duration = Duration::from_millis(1_500);
const WS_CONSECUTIVE_FAIL_RELEASE_THRESHOLD: u32 = 2;

/// 优雅续约返回结果：区分「已续约成功」与「瞬态抖动但剩余 TTL 仍充足，暂缓撤销并退避重试」。
#[derive(Debug, Clone)]
pub enum LeaseRenewOutcome {
    Renewed(PresenceLeaseState),
    DeferredTransient {
        err: String,
        remaining_ms: u64,
    },
}

/// 判定 Core 租约续约错误是否属于瞬态网络/超时/5xx 抖动（明确排除 4xx 权威拒绝/冲突）。
pub fn is_transient_lease_renew_error(err: &str) -> bool {
    let e = err.trim();
    if e.is_empty() {
        return false;
    }
    // 明确排除 4xx 权威拒绝（如 400/401/403/404/409）
    if e.contains(":http_4") || e.contains("core_http_4") {
        return false;
    }
    if e == "core_request_timeout"
        || e == "core_body_timeout"
        || e.contains("tcp_connect_timeout")
        || e.starts_with("core_connect_err:")
        || e.starts_with("core_handshake_err:")
        || e.starts_with("core_send_err:")
        || e.starts_with("core_body_err:")
        || e.contains("core_http_5")
        || e.contains(":http_5")
    {
        return true;
    }
    false
}
pub const RECENT_TURN_REF_TTL_MS: u64 = 15 * 60 * 1000;
pub const MAX_RECENT_TURN_REFS_PER_CHAT: usize = 4;
const REPLY_GET_MSG_TIMEOUT: Duration = Duration::from_secs(3);

/// 按会话缓存的近期入站参考图记录（支持跨回合图生图复用，带 15 分钟 TTL 与磁盘存在性校验）。
#[derive(Debug, Clone)]
pub struct RecentTurnRefEntry {
    pub info: TurnRefImageInfo,
    pub created_at_ms: u64,
}

/// 支持热重载动态刷新的 `OneBotClient` 包装器，同时实现 `TitleLookup` 供 `TitleFilter` 实时复用最新端点。
pub struct DynamicOneBotClient {
    inner: RwLock<OneBotClient>,
}

impl DynamicOneBotClient {
    pub fn from_config(cfg: &AurabotConfig) -> Self {
        Self {
            inner: RwLock::new(build_onebot_client(cfg)),
        }
    }

    pub fn current(&self) -> OneBotClient {
        self.inner.read().clone()
    }

    pub fn refresh(&self, cfg: &AurabotConfig) {
        *self.inner.write() = build_onebot_client(cfg);
    }
}

fn build_onebot_client(cfg: &AurabotConfig) -> OneBotClient {
    OneBotClient::new(
        cfg.effective_http_url(),
        cfg.effective_ws_url(),
        cfg.effective_http_token(),
        cfg.effective_ws_token(),
    )
    .with_timeout(Duration::from_millis(
        cfg.onebot.timeout_ms.clamp(1_000, 120_000),
    ))
}

impl TitleLookup for DynamicOneBotClient {
    fn fetch_title<'a>(
        &'a self,
        group_id: u64,
        user_id: u64,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        let client = self.current();
        Box::pin(async move {
            let info = client
                .get_group_member_info(group_id, user_id, true)
                .await
                .map_err(|e| e.to_string())?;
            Ok(info.title)
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct LoginState {
    pub logged_in: bool,
    pub user_id: String,
    pub nickname: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WsState {
    Standby,
    Connecting,
    Connected,
    Disconnected,
}

impl WsState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Standby => "standby",
            Self::Connecting => "connecting",
            Self::Connected => "connected",
            Self::Disconnected => "disconnected",
        }
    }
}

/// 60 秒窗口的 `message_id` 去重器。
#[derive(Default)]
pub struct MessageDeduplicator {
    seen: HashMap<i64, u64>,
}

impl MessageDeduplicator {
    /// 若 `message_id` 在 60 秒窗口内已见过返回 `true`（重复应丢弃），否则登记并返回 `false`。
    pub fn check_and_insert(&mut self, msg_id: i64, now_ms: u64) -> bool {
        if msg_id == 0 {
            return false;
        }
        if self.seen.len() >= DEDUP_MAX_ENTRIES {
            self.seen
                .retain(|_, &mut ts| now_ms.saturating_sub(ts) < DEDUP_WINDOW_MS);
            if self.seen.len() >= DEDUP_MAX_ENTRIES {
                self.seen.clear();
            }
        }
        if let Some(&prev_ts) = self.seen.get(&msg_id) {
            if now_ms.saturating_sub(prev_ts) < DEDUP_WINDOW_MS {
                return true;
            }
        }
        self.seen.insert(msg_id, now_ms);
        false
    }
}

/// 每群活跃时间戳追踪器（服务 `GroupReplyInput` 的突发防刷屏、冷却与活跃门槛）。
#[derive(Default)]
pub struct GroupActivityTracker {
    recent_by_group: SyncMutex<HashMap<String, VecDeque<u64>>>,
    interject_by_group: SyncMutex<HashMap<String, VecDeque<u64>>>,
    bot_reply_by_group: SyncMutex<HashMap<String, VecDeque<u64>>>,
}

impl GroupActivityTracker {
    fn push_ts(map: &SyncMutex<HashMap<String, VecDeque<u64>>>, gid: &str, ts: u64, cap: usize) {
        let mut guard = map.lock();
        let q = guard.entry(gid.to_string()).or_default();
        q.push_back(ts);
        while q.len() > cap {
            q.pop_front();
        }
    }

    fn snapshot_vec(map: &SyncMutex<HashMap<String, VecDeque<u64>>>, gid: &str) -> Vec<u64> {
        map.lock()
            .get(gid)
            .map(|q| q.iter().copied().collect())
            .unwrap_or_default()
    }

    pub fn record_group_msg(&self, gid: &str, ts: u64) {
        Self::push_ts(&self.recent_by_group, gid, ts, 200);
    }

    pub fn record_interject(&self, gid: &str, ts: u64) {
        Self::push_ts(&self.interject_by_group, gid, ts, 100);
    }

    pub fn record_bot_reply(&self, gid: &str, ts: u64) {
        Self::push_ts(&self.bot_reply_by_group, gid, ts, 100);
    }

    pub fn recent_times(&self, gid: &str) -> Vec<u64> {
        Self::snapshot_vec(&self.recent_by_group, gid)
    }

    pub fn interject_times(&self, gid: &str) -> Vec<u64> {
        Self::snapshot_vec(&self.interject_by_group, gid)
    }

    pub fn bot_reply_times(&self, gid: &str) -> Vec<u64> {
        Self::snapshot_vec(&self.bot_reply_by_group, gid)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WsConnectSpec {
    should_connect: bool,
    lease_block_reason: Option<&'static str>,
    channel_id: String,
    ws_url: String,
    http_url: String,
    ws_token: String,
    http_token: String,
}

#[derive(Clone)]
pub struct AurabotRuntimeState {
    pub api_state: Arc<AurabotApiState>,
    pub config_path: PathBuf,
    pub db_path: PathBuf,
    pub kernel_data_dir: PathBuf,
    pub aurabot_dir: PathBuf,
    pub instance_id: String,
    pub core_url: Arc<RwLock<String>>,
    pub onebot: Arc<DynamicOneBotClient>,
    pub outbox: Arc<AsyncMutex<LocalOutboxQueue>>,
    pub outbound_policy: Arc<SyncMutex<OutboundPolicyGovernor>>,
    pub mutes: Arc<MuteStore>,
    pub draw_cooldown: Arc<GroupDrawCooldownGuard>,
    pub image_gen: Arc<ImageGenClient>,
    pub dedup: Arc<SyncMutex<MessageDeduplicator>>,
    pub group_activity: Arc<GroupActivityTracker>,
    pub group_members_cache: Arc<SyncMutex<HashMap<String, (u64, Vec<GroupMemberInfo>)>>>,
    pub recent_turn_refs: Arc<SyncMutex<HashMap<String, VecDeque<RecentTurnRefEntry>>>>,
    pub chat_locks: Arc<SyncMutex<HashMap<String, Arc<AsyncMutex<()>>>>>,
    pub turn_semaphore: Arc<Semaphore>,
    pub active_sessions: Arc<SyncMutex<HashSet<String>>>,
    pub presence_lease: Arc<RwLock<PresenceLeaseState>>,
    pub lease_op_lock: Arc<AsyncMutex<()>>,
    pub ws_online: Arc<AtomicBool>,
    pub ws_worker_active: Arc<AtomicBool>,
    pub ws_conn_epoch: Arc<AtomicU64>,
    pub ws_state: Arc<RwLock<WsState>>,
    pub login_info: Arc<RwLock<LoginState>>,
    pub snowluma_webui_reachable: Arc<AtomicBool>,
    pub snowluma_autostart_triggered: Arc<AtomicBool>,
    pub received_today: Arc<AtomicU64>,
    pub sent_today: Arc<AtomicU64>,
    reload_tx: watch::Sender<u64>,
    rand_counter: Arc<AtomicU64>,
}

impl AurabotRuntimeState {
    /// 解析 AuraBot 唯一真相数据目录：
    /// 1. 优先读取 `AURABOT_DATA_DIR`；
    /// 2. 否则回退到 `<dataDir>/aurabot`。
    pub fn resolve_aurabot_base_dir(data_dir: &Path) -> PathBuf {
        if let Ok(raw) = std::env::var("AURABOT_DATA_DIR") {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
        data_dir.join("aurabot")
    }

    pub fn resolve_core_url(explicit: Option<&str>) -> String {
        if let Some(u) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
            return u.trim_end_matches('/').to_string();
        }
        for key in ["AGENT_SOUL_CORE_URL", "SOUL_URL"] {
            if let Ok(v) = std::env::var(key) {
                let t = v.trim();
                if !t.is_empty() {
                    return t.trim_end_matches('/').to_string();
                }
            }
        }
        DEFAULT_SOUL_URL.to_string()
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub fn init(data_dir: &Path) -> Self {
        Self::init_with_core_url(data_dir, None)
    }

    #[cfg(test)]
    pub fn init_with_core_url(data_dir: &Path, core_url: Option<&str>) -> Self {
        match Self::try_init_with_core_url(data_dir, core_url) {
            Ok(rt) => rt,
            Err(e) => panic!("AurabotRuntimeState init failed: {e}"),
        }
    }

    pub fn try_init_with_core_url(data_dir: &Path, core_url: Option<&str>) -> Result<Self, String> {
        let base = Self::resolve_aurabot_base_dir(data_dir);
        let config_path = base.join("config.json");
        let db_path = base.join("aurabot.db");
        let personas_dir = base.join("personas");
        let outbox_file = base.join("outbox.json");
        let mutes_file = base.join("mutes.json");

        let mut boot_warnings: Vec<(
            &'static str,
            &'static str,
            &'static str,
            String,
            Option<String>,
        )> = Vec::new();
        let cfg = match AurabotConfig::load_from_path(&config_path) {
            Ok(c) => c,
            Err(err) => {
                let detail = format!("file=config.json err={err}");
                eprintln!("[kernel-aurabot] 读取配置失败，回落默认安全配置: {detail}");
                boot_warnings.push((
                    "error",
                    "config",
                    "CONFIG_LOAD_ERR",
                    "读取 config.json 失败，已回落默认安全配置".to_string(),
                    Some(detail),
                ));
                AurabotConfig::default().normalized()
            }
        };

        let storage = match AurabotStorage::open_file(&db_path) {
            Ok(s) => Arc::new(s),
            Err(err) => {
                let detail = format!("file=aurabot.db err={err}");
                eprintln!("[kernel-aurabot] 打开 SQLite 失败，回落内存账本: {detail}");
                boot_warnings.push((
                    "error",
                    "boot",
                    "STORAGE_FALLBACK_ERR",
                    "打开 SQLite 账本失败，已临时回落内存账本".to_string(),
                    Some(detail),
                ));
                Arc::new(
                    AurabotStorage::open_in_memory()
                        .map_err(|e| format!("in-memory sqlite fallback failed: {e}"))?,
                )
            }
        };

        let eff_http = project_public_endpoint_url(cfg.effective_http_url());
        let eff_ws = project_public_endpoint_url(cfg.effective_ws_url());
        let channel_id = derive_presence_channel_id(&cfg.gateway);
        if cfg.gateway.eq_ignore_ascii_case("snowluma")
            && (cfg.snowluma.http_url.trim().is_empty() || cfg.snowluma.ws_url.trim().is_empty())
            && (!eff_http.is_empty() || !eff_ws.is_empty())
        {
            boot_warnings.push((
                "warn",
                "gateway",
                "GATEWAY_URL_FALLBACK",
                "当前 gateway=snowluma 但 snowluma HTTP/WS 地址留空，已自动平滑回退到 onebot 端点"
                    .to_string(),
                Some(format!("channel={channel_id} http={eff_http} ws={eff_ws}")),
            ));
        }

        let onebot = Arc::new(DynamicOneBotClient::from_config(&cfg));
        let title_filter = Arc::new(TitleFilter::new(onebot.clone()));
        let hub = Arc::new(ChatHub::new(200));
        let personas = Arc::new(PersonaStore::new(personas_dir));
        let outbox_queue = LocalOutboxQueue::persistent(
            outbox_file,
            DEFAULT_OUTBOX_MAX_ITEMS,
            DEFAULT_OUTBOX_MAX_BYTES,
        );
        let initial_tier = match cfg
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
        let outbound_policy = OutboundPolicyGovernor::new(initial_tier, &cfg.owner_qq, 50);

        let initial_lease = Self::resolve_initial_presence_lease(&cfg);
        let boot_summary = format!(
            "AuraBot 原生宿主已初始化（channel={}, gateway={}, enabled={}, dryRun={}, http={}, ws={}）",
            channel_id, cfg.gateway, cfg.enabled, cfg.dry_run, eff_http, eff_ws
        );
        let api_state = AurabotApiState::with_config_path(
            cfg,
            Some(config_path.clone()),
            storage,
            title_filter,
            hub,
            personas,
        );
        api_state.log_event("info", "boot", "BOOT_INIT", &boot_summary, None);
        for (lvl, module, code, msg, detail) in boot_warnings {
            api_state.log_event(lvl, module, code, &msg, detail.as_deref());
        }

        let (reload_tx, _reload_rx) = watch::channel(0u64);
        let instance_id = format!("rust-kernel-{}-{}", std::process::id(), now_millis());

        let runtime = Self {
            api_state,
            config_path,
            db_path,
            kernel_data_dir: data_dir.to_path_buf(),
            aurabot_dir: base,
            instance_id,
            core_url: Arc::new(RwLock::new(Self::resolve_core_url(core_url))),
            onebot,
            outbox: Arc::new(AsyncMutex::new(outbox_queue)),
            outbound_policy: Arc::new(SyncMutex::new(outbound_policy)),
            mutes: Arc::new(MuteStore::open(mutes_file)),
            draw_cooldown: Arc::new(GroupDrawCooldownGuard::new()),
            image_gen: Arc::new(ImageGenClient::new()),
            dedup: Arc::new(SyncMutex::new(MessageDeduplicator::default())),
            group_activity: Arc::new(GroupActivityTracker::default()),
            group_members_cache: Arc::new(SyncMutex::new(HashMap::new())),
            recent_turn_refs: Arc::new(SyncMutex::new(HashMap::new())),
            chat_locks: Arc::new(SyncMutex::new(HashMap::new())),
            turn_semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_TURNS)),
            active_sessions: Arc::new(SyncMutex::new(HashSet::new())),
            presence_lease: Arc::new(RwLock::new(initial_lease)),
            lease_op_lock: Arc::new(AsyncMutex::new(())),
            ws_online: Arc::new(AtomicBool::new(false)),
            ws_worker_active: Arc::new(AtomicBool::new(false)),
            ws_conn_epoch: Arc::new(AtomicU64::new(0)),
            ws_state: Arc::new(RwLock::new(WsState::Standby)),
            login_info: Arc::new(RwLock::new(LoginState::default())),
            snowluma_webui_reachable: Arc::new(AtomicBool::new(false)),
            snowluma_autostart_triggered: Arc::new(AtomicBool::new(false)),
            received_today: Arc::new(AtomicU64::new(0)),
            sent_today: Arc::new(AtomicU64::new(0)),
            reload_tx,
            rand_counter: Arc::new(AtomicU64::new(1)),
        };
        *runtime.api_state.test_send_gateway.write() = Some(Arc::new(OneBotOutboxGateway::new(
            runtime.clone(),
            OutboundCause::Reply,
        )));
        Ok(runtime)
    }

    #[allow(dead_code)]
    pub fn set_core_url(&self, url: impl Into<String>) {
        let u = url.into().trim().trim_end_matches('/').to_string();
        if !u.is_empty() {
            *self.core_url.write() = u;
        }
    }

    pub fn chat_lock_for(&self, chat_id: &str) -> Arc<AsyncMutex<()>> {
        let mut map = self.chat_locks.lock();
        map.entry(chat_id.to_string())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    }

    pub fn touch_active_session(&self, chat_id: &str) {
        if !chat_id.trim().is_empty() {
            self.active_sessions.lock().insert(chat_id.to_string());
        }
    }

    pub fn clear_active_session(&self, chat_id: &str) {
        self.active_sessions.lock().remove(chat_id);
    }

    /// 合并本回合新落盘参考图与该会话 15 分钟内仍存在于磁盘的近期参考图，并刷新会话记忆队列：
    /// - 本回合新图排在最前，`label` 标明 `本轮图片#{i}`；
    /// - 不足 `MAX_RECENT_TURN_REFS_PER_CHAT`（4 张）时按最新优先补充未过期的上一轮参考图，`label` 标明 `上一轮参考图`；
    /// - 所有返回项重新规范 `index = 0, 1, 2, ...`。
    pub fn merge_and_remember_turn_refs(
        &self,
        chat_id: &str,
        current_refs: Vec<TurnRefImageInfo>,
        now_ms: u64,
    ) -> Vec<TurnRefImageInfo> {
        let mut map = self.recent_turn_refs.lock();
        let queue = map.entry(chat_id.to_string()).or_default();

        // 1. 淘汰超过 TTL 或磁盘文件已失效的历史条目
        queue.retain(|entry| {
            now_ms.saturating_sub(entry.created_at_ms) <= RECENT_TURN_REF_TTL_MS
                && turn_ref_image_exists(&self.aurabot_dir, &entry.info.token)
        });

        let mut merged: Vec<TurnRefImageInfo> = Vec::with_capacity(MAX_RECENT_TURN_REFS_PER_CHAT);
        let mut seen_tokens: HashSet<String> = HashSet::new();

        // 2. 先放入本回合新图（标注 `本轮图片#N`）
        let mut fresh_entries: Vec<RecentTurnRefEntry> = Vec::new();
        for (i, mut info) in current_refs
            .into_iter()
            .take(MAX_RECENT_TURN_REFS_PER_CHAT)
            .enumerate()
        {
            let tok = info.token.trim().to_string();
            if tok.is_empty()
                || !seen_tokens.insert(tok.clone())
                || !turn_ref_image_exists(&self.aurabot_dir, &tok)
            {
                continue;
            }
            let raw_label = info
                .label
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            let display_label = match raw_label.as_deref() {
                Some(raw) => format!("本轮图片#{i}（{raw}）"),
                None => format!("本轮图片#{i}"),
            };
            fresh_entries.push(RecentTurnRefEntry {
                info: TurnRefImageInfo {
                    index: 0,
                    token: tok.clone(),
                    label: raw_label,
                },
                created_at_ms: now_ms,
            });
            info.token = tok;
            info.label = Some(display_label);
            merged.push(info);
        }

        // 3. 若不足上限，补充会话近期历史参考图（最新优先，标注 `上一轮参考图`）
        for entry in queue.iter() {
            if merged.len() >= MAX_RECENT_TURN_REFS_PER_CHAT {
                break;
            }
            if !seen_tokens.insert(entry.info.token.clone()) {
                continue;
            }
            let prev_label = match entry
                .info
                .label
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(raw) => format!("上一轮参考图（{raw}）"),
                None => "上一轮参考图".to_string(),
            };
            merged.push(TurnRefImageInfo {
                index: 0,
                token: entry.info.token.clone(),
                label: Some(prev_label),
            });
        }

        // 4. 将本回合新图以最新优先写回队列并按上限截断
        if !fresh_entries.is_empty() {
            let fresh_token_set: HashSet<String> = fresh_entries
                .iter()
                .map(|e| e.info.token.clone())
                .collect();
            queue.retain(|e| !fresh_token_set.contains(&e.info.token));
            for entry in fresh_entries.into_iter().rev() {
                queue.push_front(entry);
            }
            while queue.len() > MAX_RECENT_TURN_REFS_PER_CHAT {
                queue.pop_back();
            }
        }

        if queue.is_empty() {
            map.remove(chat_id);
        }

        // 5. 重新规范连续 index = 0, 1, 2...
        for (idx, item) in merged.iter_mut().enumerate() {
            item.index = idx;
        }
        merged
    }

    /// 按 `reply_id` 拉取被引用消息的简短文本摘要与图片段（带 3s 超时，失败不阻塞主流程）。
    async fn fetch_reply_context(
        &self,
        reply_id: &str,
    ) -> Option<(String, Vec<InboundMediaSegment>)> {
        let mid = reply_id.trim().parse::<i64>().ok()?;
        if mid == 0 {
            return None;
        }
        let client = self.onebot.current();
        match tokio::time::timeout(REPLY_GET_MSG_TIMEOUT, client.get_msg(mid)).await {
            Ok(Ok(data)) => {
                let (summary, images) = extract_reply_message_content(&data);
                if summary.is_empty() && images.is_empty() {
                    None
                } else {
                    Some((summary, images))
                }
            }
            Ok(Err(err)) => {
                self.api_state.log_event(
                    "warn",
                    "chat",
                    "REPLY_GET_MSG_ERR",
                    &format!("拉取引用消息失败 (reply_id={mid})，已跳过引用内容继续处理: {err}"),
                    None,
                );
                None
            }
            Err(_) => {
                self.api_state.log_event(
                    "warn",
                    "chat",
                    "REPLY_GET_MSG_TIMEOUT",
                    &format!("拉取引用消息超时 (reply_id={mid})，已跳过引用内容继续处理"),
                    None,
                );
                None
            }
        }
    }

    pub fn effective_bot_qq(&self, cfg: &AurabotConfig) -> String {
        if !cfg.bot_qq.trim().is_empty() {
            return cfg.bot_qq.trim().to_string();
        }
        let login = self.login_info.read();
        if !login.user_id.trim().is_empty() {
            return login.user_id.trim().to_string();
        }
        String::new()
    }

    /// 配置变更或重载后立刻调用：动态刷新 `OneBotClient` 并唤醒 WS 监督协程做热重连/切待命。
    pub fn notify_config_changed(&self) {
        let cfg = self.api_state.config.read().clone();
        self.onebot.refresh(&cfg);
        let next_gen = self.reload_tx.borrow().wrapping_add(1);
        let _ = self.reload_tx.send(next_gen);
    }

    /// 启动期 SnowLuma 自动拉起门禁（纯函数便于单测，P1-1a）：
    /// 仅当 `enabled && gateway == "snowluma" && snowluma.auto_start` 且未设置 `AURABOT_NO_CONNECT=1` 时允许。
    pub fn should_auto_start_snowluma(cfg: &AurabotConfig, no_connect_env: Option<&str>) -> bool {
        if is_truthy_flag(no_connect_env) {
            return false;
        }
        cfg.enabled && cfg.gateway.eq_ignore_ascii_case("snowluma") && cfg.snowluma.auto_start
    }

    /// 异步后台消费 `snowluma.auto_start`（防重入、零阻塞 Kernel 冷启动握手）。
    fn spawn_snowluma_autostart_if_needed(&self) {
        let cfg = self.api_state.config.read().clone();
        let no_connect = std::env::var("AURABOT_NO_CONNECT").ok();
        if !Self::should_auto_start_snowluma(&cfg, no_connect.as_deref()) {
            return;
        }
        if self
            .snowluma_autostart_triggered
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let rt = self.clone();
        tokio::spawn(async move {
            let port = if cfg.snowluma.webui_port == 0 {
                5099
            } else {
                cfg.snowluma.webui_port
            };
            let probe = check_webui_with_timeout(port, Duration::from_secs(1)).await;
            if probe.running {
                rt.snowluma_webui_reachable.store(true, Ordering::Release);
                rt.api_state.log_event(
                    "info",
                    "snowluma",
                    "SNOWL_AUTO_START_SKIP",
                    &format!("SnowLuma WebUI 已在端口 {port} 运行，跳过自动启动"),
                    None,
                );
                return;
            }
            match rt.api_state.snowluma.start_snowluma(&cfg).await {
                Ok(res) => {
                    if res.ready {
                        rt.snowluma_webui_reachable.store(true, Ordering::Release);
                    }
                    rt.api_state.log_event(
                        "info",
                        "snowluma",
                        "SNOWL_AUTO_START",
                        &format!(
                            "已按 snowluma.autoStart 后台拉起 SnowLuma (status={}, port={}): {}",
                            res.status, res.port, res.message
                        ),
                        res.preflight_log.as_deref(),
                    );
                }
                Err(err) => {
                    rt.api_state.log_event(
                        "error",
                        "snowluma",
                        "SNOWL_AUTO_START_ERR",
                        &format!("snowluma.autoStart 后台自动启动失败: {err}"),
                        None,
                    );
                }
            }
        });
    }

    /// 轻量异步向 Core 同步当前 `transportConnected` 实时连通态（仅当持有 Core 租约句柄时触发）。
    fn spawn_transport_connected_sync(&self) {
        let has_handle = self.presence_lease.read().lease_handle.is_some();
        if !has_handle {
            return;
        }
        let rt = self.clone();
        tokio::spawn(async move {
            let _ = rt.renew_lease_with_core(30_000).await;
        });
    }

    /// 自动连接门禁（纯函数便于测试）：
    /// 1. `AURABOT_NO_CONNECT=1/true/yes/on` 时一律禁止直连；
    /// 2. `cfg.enabled == false` 时进入待命不连；
    /// 3. 默认直连！仅当显式关闭 `cfg.extra["rustDirectWs"] == false` 或 `AURABOT_RUST_DIRECT_WS=0/false/no/off` 时禁止；
    /// 4. 必须存在非空有效 `ws://` 或 `wss://` URL。
    pub fn should_auto_connect_ws(
        cfg: &AurabotConfig,
        no_connect_env: Option<&str>,
        rust_direct_ws_env: Option<&str>,
    ) -> bool {
        if is_truthy_flag(no_connect_env) {
            return false;
        }
        if !cfg.enabled {
            return false;
        }
        if cfg.extra.get("rustDirectWs").and_then(Value::as_bool) == Some(false) {
            return false;
        }
        if is_falsy_flag(rust_direct_ws_env) {
            return false;
        }
        let ws_url = cfg.effective_ws_url();
        ws_url.starts_with("ws://") || ws_url.starts_with("wss://")
    }

    /// 解析启动初始通道租约（P0-01 唯一权威收口）：
    /// - 彻底禁止从私有本地文件自行授租！唯一租约权威为 Node Core (`/api/presence/leases/*`)；
    /// - 若环境变量显式声明其他主体（如 `core_direct_ws` / `core`）持有通道，立即记录为异主持有（fail-closed）；
    /// - 否则始终初始化为未获取态 `PresenceLeaseState::unacquired(channel_id)`，须经 Core 权威授租后才可建连。
    fn resolve_initial_presence_lease(cfg: &AurabotConfig) -> PresenceLeaseState {
        let channel_id = derive_presence_channel_id(&cfg.gateway);
        for key in ["AGENT_SOUL_PRESENCE_LEASE_OWNER", "PRESENCE_LEASE_OWNER"] {
            if let Ok(raw) = std::env::var(key) {
                let owner = raw.trim();
                if !owner.is_empty() && owner != PRESENCE_OWNER_RUST_CONNECTOR {
                    return PresenceLeaseState::held_by_owner(
                        channel_id,
                        owner,
                        1,
                        u64::MAX / 2,
                        true,
                    );
                }
            }
        }
        PresenceLeaseState::unacquired(channel_id)
    }

    /// 读取供回环调用 Node Core 的内部鉴权令牌（仅驻留内存请求头，严禁日志回显）。
    pub fn read_core_auth_token(&self) -> Option<String> {
        for env_key in ["AGENT_SOUL_TOKEN", "SOUL_AUTH_TOKEN"] {
            if let Ok(raw) = std::env::var(env_key) {
                let trimmed = raw.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
        let token_path = self.kernel_data_dir.join("token.txt");
        if let Ok(raw) = fs::read_to_string(&token_path) {
            let trimmed = raw.trim_start_matches('\u{FEFF}').trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
        None
    }

    async fn post_core_presence_json(
        &self,
        path: &str,
        payload: &Value,
    ) -> Result<(u16, Value), String> {
        self.post_core_presence_json_with_timeout(path, payload, LEASE_CORE_TIMEOUT)
            .await
    }

    async fn post_core_presence_json_with_timeout(
        &self,
        path: &str,
        payload: &Value,
        timeout: Duration,
    ) -> Result<(u16, Value), String> {
        let base = self
            .core_url
            .read()
            .trim()
            .trim_end_matches('/')
            .to_string();
        let endpoint = format!("{base}{path}");
        let parsed = parse_loopback_http_url(&endpoint)?;
        let body_bytes = serde_json::to_vec(payload).map_err(|e| format!("serialize_err:{e}"))?;
        let mut req_builder = http::Request::builder()
            .method(Method::POST)
            .uri(&parsed.path_and_query)
            .header("host", &parsed.host_header)
            .header("content-type", "application/json")
            .header("accept", "application/json")
            .header("content-length", body_bytes.len().to_string());
        if let Some(tok) = self.read_core_auth_token() {
            req_builder = req_builder.header("x-soul-token", tok);
        }
        let req = req_builder
            .body(Full::new(Bytes::from(body_bytes)))
            .map_err(|e| format!("build_req_err:{e}"))?;

        let connect_timeout = timeout.min(Duration::from_secs(3));
        let stream = connect_loopback(&parsed, connect_timeout)
            .await
            .map_err(|e| format!("core_connect_err:{e}"))?;
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
            .await
            .map_err(|e| format!("core_handshake_err:{e}"))?;
        tokio::spawn(async move {
            let _ = conn.await;
        });

        let resp = tokio::time::timeout(timeout, sender.send_request(req))
            .await
            .map_err(|_| "core_request_timeout".to_string())?
            .map_err(|e| format!("core_send_err:{e}"))?;
        let status = resp.status().as_u16();
        let bytes = tokio::time::timeout(timeout, resp.into_body().collect())
            .await
            .map_err(|_| "core_body_timeout".to_string())?
            .map_err(|e| format!("core_body_err:{e}"))?
            .to_bytes();
        let parsed_val: Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
        Ok((status, parsed_val))
    }

    async fn try_release_lease_on_core(&self, cur: &PresenceLeaseState, handle: &str) {
        if cur.channel_id.trim().is_empty() || handle.trim().is_empty() {
            return;
        }
        let payload = json!({
            "channelId": cur.channel_id,
            "runtime": PRESENCE_OWNER_RUST_CONNECTOR,
            "instanceId": if cur.instance_id.is_empty() { self.instance_id.clone() } else { cur.instance_id.clone() },
            "leaseEpoch": cur.lease_epoch,
            "leaseHandle": handle,
        });
        let _ = self
            .post_core_presence_json_with_timeout(
                "/api/presence/leases/release",
                &payload,
                LEASE_RELEASE_NOTIFY_TIMEOUT,
            )
            .await;
    }

    /// 向 Node Core 唯一租约权威发起 `/api/presence/leases/acquire` 事务申请通道单租约（P0-01）。
    #[allow(dead_code)]
    pub async fn acquire_lease_from_core(
        &self,
        channel_id: &str,
        ttl_ms: u64,
    ) -> Result<PresenceLeaseState, String> {
        let _op_guard = self.lease_op_lock.lock().await;
        let ch = channel_id.trim();
        if ch.is_empty() {
            return Err("lease_channel_empty".to_string());
        }
        let payload = json!({
            "channelId": ch,
            "runtime": PRESENCE_OWNER_RUST_CONNECTOR,
            "instanceId": self.instance_id,
            "configVersion": 1,
            "ttlMs": ttl_ms.clamp(5_000, 300_000),
            "transportConnected": self.ws_online.load(Ordering::Acquire),
        });
        let (status, body) = self
            .post_core_presence_json("/api/presence/leases/acquire", &payload)
            .await?;

        if status == 409 {
            // Core 告知其他主体持有租约 → 立刻同步为 fail-closed 异主状态
            if let Some(active) = body.get("activeLease") {
                if let Ok(peer) = PresenceLeaseState::from_core_lease_response(active) {
                    *self.presence_lease.write() = peer;
                }
            }
            let code = body
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("CHANNEL_LEASE_CONFLICT");
            return Err(code.to_string());
        }

        if status < 200 || status >= 300 || body.get("ok").and_then(Value::as_bool) != Some(true) {
            let code = body
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("CORE_LEASE_REJECTED");
            return Err(format!("{code}:http_{status}"));
        }

        let mut granted = PresenceLeaseState::from_core_lease_response(&body)
            .map_err(|e| format!("invalid_core_lease_response:{e}"))?;
        // Node Core `toPublicLeaseView` 有意隐藏内部 `instanceId`；此处必须补回本机实例 ID，
        // 避免后续同实例 reacquire 与 Core Outbox 派发丢失 `instanceId` 导致 403 CHANNEL_LEASE_REQUIRED。
        if granted.instance_id.trim().is_empty() {
            granted.instance_id = self.instance_id.clone();
        }
        let now = now_millis();
        if !granted.can_rust_consume_channel(ch, now) {
            return Err(granted
                .fail_closed_reason_for_channel(ch, now)
                .unwrap_or("lease_invalid")
                .to_string());
        }
        {
            let mut guard = self.presence_lease.write();
            let same_channel_reacquire = guard.channel_id == granted.channel_id
                && guard.instance_id == granted.instance_id
                && !guard.instance_id.is_empty()
                && body.get("reacquired").and_then(Value::as_bool) == Some(true)
                && granted.lease_epoch == guard.lease_epoch;
            if !same_channel_reacquire
                && guard.lease_epoch > 0
                && granted.lease_epoch <= guard.lease_epoch
            {
                return Err("lease_epoch_not_monotonic".to_string());
            }
            *guard = granted.clone();
        }
        let next_gen = self.reload_tx.borrow().wrapping_add(1);
        let _ = self.reload_tx.send(next_gen);
        Ok(granted)
    }

    /// 向 Node Core 发起 `/api/presence/leases/renew` 心跳续约（单飞互斥，杜绝并发覆盖）：
    /// - 瞬时网络/超时或 5xx 允许 1 次快速重试；
    /// - 重试仍失败时先尽力通知 Core 释放租约，再撤销本地租约退回 standby，保持两端状态一致；
    /// - Core 4xx 权威拒绝时立刻同步本地 fail-closed 状态。
    #[allow(dead_code)]
    pub async fn renew_lease_with_core(&self, ttl_ms: u64) -> Result<PresenceLeaseState, String> {
        let _op_guard = self.lease_op_lock.lock().await;
        let clamped_ttl = ttl_ms.clamp(5_000, 300_000);

        for attempt in 0..2 {
            let cur = self.presence_lease.read().clone();
            let Some(handle) = cur.lease_handle.clone() else {
                return Err("missing_lease_handle".to_string());
            };
            let payload = json!({
                "channelId": cur.channel_id,
                "runtime": PRESENCE_OWNER_RUST_CONNECTOR,
                "instanceId": if cur.instance_id.is_empty() { self.instance_id.clone() } else { cur.instance_id.clone() },
                "leaseEpoch": cur.lease_epoch,
                "leaseHandle": handle,
                "ttlMs": clamped_ttl,
                "transportConnected": self.ws_online.load(Ordering::Acquire),
            });
            let res = self
                .post_core_presence_json("/api/presence/leases/renew", &payload)
                .await;
            match res {
                Ok((status, body))
                    if (200..300).contains(&status)
                        && body.get("ok").and_then(Value::as_bool) == Some(true) =>
                {
                    let mut updated = PresenceLeaseState::from_core_lease_response(&body)
                        .map_err(|e| format!("invalid_core_renew_response:{e}"))?;
                    // Node Core `toPublicLeaseView` 有意隐藏 `instanceId`，续约回包后必须保底还原。
                    if updated.instance_id.trim().is_empty() {
                        updated.instance_id = if cur.instance_id.trim().is_empty() {
                            self.instance_id.clone()
                        } else {
                            cur.instance_id.clone()
                        };
                    }
                    if updated.lease_handle.is_none() {
                        updated.lease_handle = Some(handle.clone());
                    }
                    let now = now_millis();
                    if !updated.can_rust_consume_channel(&cur.channel_id, now) {
                        self.try_release_lease_on_core(&cur, &handle).await;
                        self.release_presence_lease();
                        return Err("renewed_lease_invalid".to_string());
                    }
                    *self.presence_lease.write() = updated.clone();
                    return Ok(updated);
                }
                Ok((status, body)) if status >= 500 => {
                    let code = body
                        .get("code")
                        .and_then(Value::as_str)
                        .unwrap_or("LEASE_RENEW_SERVER_ERR");
                    if attempt == 0 {
                        tokio::time::sleep(LEASE_RENEW_RETRY_DELAY).await;
                        continue;
                    }
                    self.try_release_lease_on_core(&cur, &handle).await;
                    self.release_presence_lease();
                    return Err(format!("{code}:http_{status}"));
                }
                Ok((status, body)) => {
                    if let Some(active) = body.get("activeLease") {
                        if let Ok(peer) = PresenceLeaseState::from_core_lease_response(active) {
                            *self.presence_lease.write() = peer;
                            let next_gen = self.reload_tx.borrow().wrapping_add(1);
                            let _ = self.reload_tx.send(next_gen);
                        } else {
                            self.release_presence_lease();
                        }
                    } else {
                        self.release_presence_lease();
                    }
                    let code = body
                        .get("code")
                        .and_then(Value::as_str)
                        .unwrap_or("LEASE_RENEW_REJECTED");
                    return Err(format!("{code}:http_{status}"));
                }
                Err(err) => {
                    if attempt == 0 {
                        tokio::time::sleep(LEASE_RENEW_RETRY_DELAY).await;
                        continue;
                    }
                    self.try_release_lease_on_core(&cur, &handle).await;
                    self.release_presence_lease();
                    return Err(err);
                }
            }
        }
        Err("lease_renew_exhausted".to_string())
    }

    /// 优雅剩余 TTL 退避续约（供 WS 监督循环使用）：
    /// - 遇到瞬态超时/网络/5xx 错误且当前本地租约仍剩余超过 `min_remaining_ms`（默认 3s）TTL 时，
    ///   绝不提前撤销本地租约或断开 OneBot WS，而是返回 `DeferredTransient` 让下一轮 tick 退避重试；
    /// - 遇到 Core 4xx 权威拒绝，或剩余 TTL <= `min_remaining_ms`（含已过期）时，严格 fail-closed：
    ///   尽力通知 Core `/release` 并撤销本地租约。
    #[allow(dead_code)]
    pub async fn renew_lease_with_core_graceful(
        &self,
        ttl_ms: u64,
        min_remaining_ms: u64,
    ) -> Result<LeaseRenewOutcome, String> {
        self.renew_lease_with_core_graceful_with_timeout(
            ttl_ms,
            min_remaining_ms,
            LEASE_CORE_TIMEOUT,
            LEASE_RENEW_RETRY_DELAY,
        )
        .await
    }

    async fn renew_lease_with_core_graceful_with_timeout(
        &self,
        ttl_ms: u64,
        min_remaining_ms: u64,
        request_timeout: Duration,
        retry_delay: Duration,
    ) -> Result<LeaseRenewOutcome, String> {
        let _op_guard = self.lease_op_lock.lock().await;
        let clamped_ttl = ttl_ms.clamp(5_000, 300_000);

        for attempt in 0..2 {
            let cur = self.presence_lease.read().clone();
            let Some(handle) = cur.lease_handle.clone() else {
                return Err("missing_lease_handle".to_string());
            };
            let payload = json!({
                "channelId": cur.channel_id,
                "runtime": PRESENCE_OWNER_RUST_CONNECTOR,
                "instanceId": if cur.instance_id.is_empty() { self.instance_id.clone() } else { cur.instance_id.clone() },
                "leaseEpoch": cur.lease_epoch,
                "leaseHandle": handle,
                "ttlMs": clamped_ttl,
                "transportConnected": self.ws_online.load(Ordering::Acquire),
            });
            let res = self
                .post_core_presence_json_with_timeout(
                    "/api/presence/leases/renew",
                    &payload,
                    request_timeout,
                )
                .await;
            match res {
                Ok((status, body))
                    if (200..300).contains(&status)
                        && body.get("ok").and_then(Value::as_bool) == Some(true) =>
                {
                    let mut updated = PresenceLeaseState::from_core_lease_response(&body)
                        .map_err(|e| format!("invalid_core_renew_response:{e}"))?;
                    if updated.instance_id.trim().is_empty() {
                        updated.instance_id = if cur.instance_id.trim().is_empty() {
                            self.instance_id.clone()
                        } else {
                            cur.instance_id.clone()
                        };
                    }
                    if updated.lease_handle.is_none() {
                        updated.lease_handle = Some(handle.clone());
                    }
                    let now = now_millis();
                    if !updated.can_rust_consume_channel(&cur.channel_id, now) {
                        self.try_release_lease_on_core(&cur, &handle).await;
                        self.release_presence_lease();
                        return Err("renewed_lease_invalid".to_string());
                    }
                    *self.presence_lease.write() = updated.clone();
                    return Ok(LeaseRenewOutcome::Renewed(updated));
                }
                Ok((status, body)) if status >= 500 => {
                    let code = body
                        .get("code")
                        .and_then(Value::as_str)
                        .unwrap_or("LEASE_RENEW_SERVER_ERR");
                    if attempt == 0 {
                        tokio::time::sleep(retry_delay).await;
                        continue;
                    }
                    let err_str = format!("{code}:http_{status}");
                    let now = now_millis();
                    if is_transient_lease_renew_error(&err_str)
                        && cur.can_rust_consume(now)
                        && now.saturating_add(min_remaining_ms) < cur.expires_at_ms
                    {
                        return Ok(LeaseRenewOutcome::DeferredTransient {
                            err: err_str,
                            remaining_ms: cur.expires_at_ms.saturating_sub(now),
                        });
                    }
                    self.try_release_lease_on_core(&cur, &handle).await;
                    self.release_presence_lease();
                    return Err(err_str);
                }
                Ok((status, body)) => {
                    // Core 4xx 权威拒绝：立即 fail-closed，绝不 defer
                    if let Some(active) = body.get("activeLease") {
                        if let Ok(peer) = PresenceLeaseState::from_core_lease_response(active) {
                            *self.presence_lease.write() = peer;
                            let next_gen = self.reload_tx.borrow().wrapping_add(1);
                            let _ = self.reload_tx.send(next_gen);
                        } else {
                            self.release_presence_lease();
                        }
                    } else {
                        self.release_presence_lease();
                    }
                    let code = body
                        .get("code")
                        .and_then(Value::as_str)
                        .unwrap_or("LEASE_RENEW_REJECTED");
                    return Err(format!("{code}:http_{status}"));
                }
                Err(err) => {
                    if attempt == 0 {
                        tokio::time::sleep(retry_delay).await;
                        continue;
                    }
                    let now = now_millis();
                    if is_transient_lease_renew_error(&err)
                        && cur.can_rust_consume(now)
                        && now.saturating_add(min_remaining_ms) < cur.expires_at_ms
                    {
                        return Ok(LeaseRenewOutcome::DeferredTransient {
                            err,
                            remaining_ms: cur.expires_at_ms.saturating_sub(now),
                        });
                    }
                    self.try_release_lease_on_core(&cur, &handle).await;
                    self.release_presence_lease();
                    return Err(err);
                }
            }
        }
        Err("lease_renew_exhausted".to_string())
    }

    /// 向 Node Core 发起 `/api/presence/leases/release` 显式归还租约并撤销本地持仓。
    #[allow(dead_code)]
    pub async fn release_lease_with_core(&self) {
        let _op_guard = self.lease_op_lock.lock().await;
        let cur = self.presence_lease.read().clone();
        if let Some(handle) = cur.lease_handle.clone() {
            self.try_release_lease_on_core(&cur, &handle).await;
        }
        self.release_presence_lease();
    }

    /// 获取当前通道租约快照。
    #[allow(dead_code)]
    pub fn presence_lease_snapshot(&self) -> PresenceLeaseState {
        self.presence_lease.read().clone()
    }

    /// 更新当前通道租约状态并立即唤醒 WS 监督协程做热切换（建连或 fail-closed 退回 standby）。
    #[allow(dead_code)]
    pub fn set_presence_lease(&self, lease: PresenceLeaseState) {
        *self.presence_lease.write() = lease;
        let next_gen = self.reload_tx.borrow().wrapping_add(1);
        let _ = self.reload_tx.send(next_gen);
    }

    /// 尝试以 `rust_connector` 身份写入通道单租约（严格要求 `lease_epoch > current.lease_epoch` 单调递增，且拒绝抢占异主）。
    #[allow(dead_code)]
    pub fn acquire_rust_presence_lease(
        &self,
        channel_id: impl Into<String>,
        lease_epoch: u64,
        ttl_ms: u64,
        now_ms: u64,
    ) -> Result<PresenceLeaseState, &'static str> {
        if lease_epoch == 0 {
            return Err("lease_epoch_zero");
        }
        if ttl_ms == 0 {
            return Err("invalid_ttl");
        }
        let next = {
            let mut guard = self.presence_lease.write();
            if guard.is_held_by_peer(now_ms) {
                return Err(guard
                    .fail_closed_reason(now_ms)
                    .unwrap_or("lease_held_by_other_owner"));
            }
            if !guard.is_monotonic_next_epoch(lease_epoch) {
                return Err("lease_epoch_not_monotonic");
            }
            let expires_at_ms = now_ms.saturating_add(ttl_ms);
            let mut granted =
                PresenceLeaseState::for_rust_connector(channel_id, lease_epoch, expires_at_ms);
            granted.instance_id = self.instance_id.clone();
            *guard = granted.clone();
            granted
        };
        let next_gen = self.reload_tx.borrow().wrapping_add(1);
        let _ = self.reload_tx.send(next_gen);
        Ok(next)
    }

    /// 续期当前 Rust 通道租约（要求纪元一致且尚未过期）。
    #[allow(dead_code)]
    pub fn renew_rust_presence_lease(
        &self,
        expected_epoch: u64,
        ttl_ms: u64,
        now_ms: u64,
    ) -> Result<PresenceLeaseState, &'static str> {
        let updated = {
            let mut guard = self.presence_lease.write();
            guard.renew(expected_epoch, ttl_ms, now_ms)?;
            guard.clone()
        };
        Ok(updated)
    }

    /// 释放/撤销当前 Rust 通道租约并通知 WS 监督协程立刻断开退回 standby。
    #[allow(dead_code)]
    pub fn release_presence_lease(&self) {
        {
            let mut guard = self.presence_lease.write();
            guard.revoke();
        }
        let next_gen = self.reload_tx.borrow().wrapping_add(1);
        let _ = self.reload_tx.send(next_gen);
    }

    /// 返回编译期零密钥的灵犀公开配置视图。
    #[allow(dead_code)]
    pub fn public_presence_config(&self) -> PublicPresenceConfig {
        let cfg = self.api_state.config.read();
        PublicPresenceConfig::from(&*cfg)
    }

    /// 当前活跃配置对应的规范通道 ID。
    pub fn active_channel_id(&self) -> String {
        let cfg = self.api_state.config.read();
        derive_presence_channel_id(&cfg.gateway)
    }

    /// 带通道单租约守卫与通道一致性校核的 WS 自动连接门禁（纯函数，严格 fail-closed）：
    /// 除满足基础 `should_auto_connect_ws` 外，必须同时持有与当前网关通道精确匹配且未过期的 `rust_connector` 租约。
    pub fn should_auto_connect_ws_with_lease(
        cfg: &AurabotConfig,
        no_connect_env: Option<&str>,
        rust_direct_ws_env: Option<&str>,
        lease: &PresenceLeaseState,
        now_ms: u64,
    ) -> bool {
        if !Self::should_auto_connect_ws(cfg, no_connect_env, rust_direct_ws_env) {
            return false;
        }
        let expected_channel = derive_presence_channel_id(&cfg.gateway);
        lease.can_rust_consume_channel(&expected_channel, now_ms)
    }

    /// 出站与入站共用的单租约阻断判定（P0-01 & P0-02）：
    /// - Core 或其他主体持有租约 → 阻断；
    /// - 已授出租约通道不匹配、过期或失活 → 阻断；
    /// - WS worker 活跃但未持有与当前通道匹配的有效租约 → 阻断。
    pub fn outbound_lease_block_reason(
        &self,
        expected_channel_id: &str,
        now_ms: u64,
    ) -> Option<&'static str> {
        let lease = self.presence_lease.read().clone();
        if !lease.is_owned_by_rust() || lease.is_held_by_peer(now_ms) {
            return lease
                .fail_closed_reason_for_channel(expected_channel_id, now_ms)
                .or(Some("lease_held_by_other_owner"));
        }
        if lease.lease_epoch > 0 && !lease.can_rust_consume_channel(expected_channel_id, now_ms) {
            return lease
                .fail_closed_reason_for_channel(expected_channel_id, now_ms)
                .or(Some("lease_expired"));
        }
        if self.ws_worker_active.load(Ordering::Acquire)
            && !lease.can_rust_consume_channel(expected_channel_id, now_ms)
        {
            return lease
                .fail_closed_reason_for_channel(expected_channel_id, now_ms)
                .or(Some("lease_unacquired"));
        }
        None
    }

    /// 检查当前入站帧是否应被单租约与通道一致性门禁阻断。
    fn should_block_inbound_by_lease(&self, now_ms: u64) -> Option<&'static str> {
        let expected_channel = self.active_channel_id();
        self.outbound_lease_block_reason(&expected_channel, now_ms)
    }

    fn current_ws_spec(&self) -> WsConnectSpec {
        let cfg = self.api_state.config.read().clone();
        let no_connect = std::env::var("AURABOT_NO_CONNECT").ok();
        let direct_env = std::env::var("AURABOT_RUST_DIRECT_WS").ok();
        let lease = self.presence_lease.read().clone();
        let now = now_millis();
        let channel_id = derive_presence_channel_id(&cfg.gateway);
        let base_ok =
            Self::should_auto_connect_ws(&cfg, no_connect.as_deref(), direct_env.as_deref());
        let lease_block_reason = if base_ok {
            lease.fail_closed_reason_for_channel(&channel_id, now)
        } else {
            None
        };
        let should_connect = Self::should_auto_connect_ws_with_lease(
            &cfg,
            no_connect.as_deref(),
            direct_env.as_deref(),
            &lease,
            now,
        );
        WsConnectSpec {
            should_connect,
            lease_block_reason,
            channel_id,
            ws_url: cfg.effective_ws_url().to_string(),
            http_url: cfg.effective_http_url().to_string(),
            ws_token: cfg.effective_ws_token().to_string(),
            http_token: cfg.effective_http_token().to_string(),
        }
    }

    /// 后台轻探活 SnowLuma WebUI（仅在 gateway=snowluma 且非 AURABOT_NO_CONNECT 时执行）。
    pub async fn refresh_snowluma_probe_bg(&self) {
        let no_connect = std::env::var("AURABOT_NO_CONNECT").ok();
        if is_truthy_flag(no_connect.as_deref()) {
            return;
        }
        let (is_sl, port) = {
            let cfg = self.api_state.config.read();
            let port = if cfg.snowluma.webui_port == 0 {
                5099
            } else {
                cfg.snowluma.webui_port
            };
            (cfg.gateway.eq_ignore_ascii_case("snowluma"), port)
        };
        if !is_sl {
            self.snowluma_webui_reachable
                .store(false, Ordering::Release);
            return;
        }
        let probe = check_webui(port).await;
        self.snowluma_webui_reachable
            .store(probe.running, Ordering::Release);
    }

    /// 通过 OneBot HTTP `get_login_info()` 核验并同步当前连接健康状态（F-06）：
    /// - 支持建连首次核验（`is_initial=true`）与已连接期间周期健康重探（`is_initial=false`）；
    /// - 当提供 `expected_conn_epoch` 时，若期间 WS 已断连或切换连接，直接丢弃迟到结果，绝不假绿；
    /// - 重探成功且 `user_id > 0` 时恢复 `ws_online = true` 并立即触发 Core 租约状态上报 `transportConnected: true`；
    /// - 周期重探失败时绝不覆盖已由 WS Meta 心跳确认的健康态。
    pub async fn probe_login_info_and_update(
        &self,
        expected_conn_epoch: Option<u64>,
        channel_id: &str,
        safe_ws_endpoint: &str,
        is_initial: bool,
    ) -> bool {
        let ob_client = self.onebot.current();
        let probe_res =
            tokio::time::timeout(LOGIN_PROBE_TIMEOUT, ob_client.get_login_info()).await;

        let conn_still_valid = *self.ws_state.read() == WsState::Connected
            && expected_conn_epoch
                .map(|ep| self.ws_conn_epoch.load(Ordering::Acquire) == ep)
                .unwrap_or(true);
        if !conn_still_valid {
            return false;
        }

        match probe_res {
            Ok(Ok(info)) => {
                let verified = info.user_id > 0;
                if verified {
                    *self.login_info.write() = LoginState {
                        logged_in: true,
                        user_id: info.user_id.to_string(),
                        nickname: info.nickname.clone(),
                    };
                    let prev_online = self.ws_online.swap(true, Ordering::AcqRel);
                    if !prev_online {
                        self.spawn_transport_connected_sync();
                    }
                    if is_initial {
                        self.api_state.log_event(
                            "info",
                            "ws",
                            "WS_CONNECTED",
                            &format!(
                                "OneBot WS 已连通 (channel={}, endpoint={})，登录身份: {}({})",
                                channel_id, safe_ws_endpoint, info.nickname, info.user_id
                            ),
                            None,
                        );
                    } else if !prev_online {
                        self.api_state.log_event(
                            "info",
                            "ws",
                            "WS_HEALTH_RECOVERED",
                            &format!(
                                "OneBot 周期健康重探 get_login_info 成功 (channel={}, endpoint={})，已恢复 ws_online=true，登录身份: {}({})",
                                channel_id, safe_ws_endpoint, info.nickname, info.user_id
                            ),
                            None,
                        );
                    }
                    true
                } else {
                    if is_initial {
                        *self.login_info.write() = LoginState {
                            logged_in: false,
                            user_id: String::new(),
                            nickname: info.nickname.clone(),
                        };
                        let prev_online = self.ws_online.swap(false, Ordering::AcqRel);
                        if prev_online {
                            self.spawn_transport_connected_sync();
                        }
                        self.api_state.log_event(
                            "warn",
                            "ws",
                            "WS_CONNECTED",
                            &format!(
                                "OneBot WS 已连通 (channel={}, endpoint={})，但 get_login_info 返回 user_id=0，等待登录确认或心跳自愈",
                                channel_id, safe_ws_endpoint
                            ),
                            None,
                        );
                    }
                    false
                }
            }
            Ok(Err(err)) => {
                if is_initial {
                    *self.login_info.write() = LoginState::default();
                    let prev_online = self.ws_online.swap(false, Ordering::AcqRel);
                    if prev_online {
                        self.spawn_transport_connected_sync();
                    }
                    self.api_state.log_event(
                        "warn",
                        "ws",
                        "WS_CONNECTED",
                        &format!(
                            "OneBot WS 已连通 (channel={}, endpoint={})，但 get_login_info 暂未核验通过，将通过心跳/周期重探自动恢复: {err}",
                            channel_id, safe_ws_endpoint
                        ),
                        None,
                    );
                }
                false
            }
            Err(_) => {
                if is_initial {
                    *self.login_info.write() = LoginState::default();
                    let prev_online = self.ws_online.swap(false, Ordering::AcqRel);
                    if prev_online {
                        self.spawn_transport_connected_sync();
                    }
                    self.api_state.log_event(
                        "warn",
                        "ws",
                        "WS_CONNECTED",
                        &format!(
                            "OneBot WS 已连通 (channel={}, endpoint={})，但 get_login_info 首探超时({}s)，将通过心跳/周期重探自动恢复",
                            channel_id,
                            safe_ws_endpoint,
                            LOGIN_PROBE_TIMEOUT.as_secs()
                        ),
                        None,
                    );
                }
                false
            }
        }
    }

    /// 根据已连通 WS 上收到的 OneBot Meta/业务帧更新实时健康态并立即同步 Core 租约（F-06）。
    fn apply_inbound_health_signal(
        &self,
        signal: MetaHealthSignal,
        self_id: Option<&str>,
        source: &str,
    ) {
        match signal {
            MetaHealthSignal::Healthy => {
                // 仅在 WS 处于真实 Connected 态时允许置位在线，防止 Standby/Disconnected 假绿
                if *self.ws_state.read() != WsState::Connected {
                    return;
                }
                {
                    let mut login = self.login_info.write();
                    login.logged_in = true;
                    if let Some(uid) = self_id.map(str::trim).filter(|s| !s.is_empty() && *s != "0")
                    {
                        if login.user_id.trim().is_empty() {
                            login.user_id = uid.to_string();
                        }
                    }
                }
                let prev = self.ws_online.swap(true, Ordering::AcqRel);
                if !prev {
                    let uid_display = self_id.unwrap_or("unknown");
                    self.api_state.log_event(
                        "info",
                        "ws",
                        "WS_HEALTH_RECOVERED",
                        &format!(
                            "收到有效 OneBot 健康信号 (source={source}, self_id={uid_display})，已恢复 ws_online=true 并立即向 Core 上报 transportConnected=true"
                        ),
                        None,
                    );
                    self.spawn_transport_connected_sync();
                }
            }
            MetaHealthSignal::Unhealthy => {
                {
                    let mut login = self.login_info.write();
                    login.logged_in = false;
                }
                let prev = self.ws_online.swap(false, Ordering::AcqRel);
                if prev {
                    self.api_state.log_event(
                        "warn",
                        "ws",
                        "WS_HEALTH_DEGRADED",
                        &format!(
                            "OneBot 事件报告离线/异常状态 (source={source})，已将 ws_online 置为 false 并同步 Core"
                        ),
                        None,
                    );
                    self.spawn_transport_connected_sync();
                }
            }
            MetaHealthSignal::Neutral => {}
        }
    }

    /// 拉起 Pure-Rust AuraBot 常驻运行循环：
    /// - 热重载感知 WS 监督协程（即使启动时 `enabled=false`，后续配置打开 `enabled=true` 也能即时自动连上）；
    /// - 400ms Turn Flush + Core 推理回调循环 & 10s Outbox 补发循环；
    /// 返回启动瞬间是否已立即进入直连模式（便于调用方诊断）。
    pub fn spawn_ws_worker_if_enabled(&self, shutdown_rx: watch::Receiver<bool>) -> bool {
        let initial_spec = self.current_ws_spec();
        let initial_direct = initial_spec.should_connect;

        // 总是拉起 400ms Turn Flush & 10s Outbox 补发循环（受 enabled 门控，零空转开销）
        spawn_background_loops(self.clone(), shutdown_rx.clone());

        // 若配置开启 snowluma.autoStart，在后台非阻塞自动探测并拉起 SnowLuma（绝不阻塞冷启动握手）
        self.spawn_snowluma_autostart_if_needed();

        // 拉起常驻热重载感知 WS 监督协程
        let rt = self.clone();
        let mut reload_rx = self.reload_tx.subscribe();
        let mut sd_rx = shutdown_rx;

        tokio::spawn(async move {
            let policy = ReconnectPolicy {
                initial_delay: Duration::from_secs(2),
                max_delay: Duration::from_secs(60),
                multiplier: 2.0,
                max_consecutive_failures: None,
            };
            let mut failures: u32 = 0;
            let mut logged_standby = false;
            let mut last_lease_wait_key: Option<(String, String)> = None;

            loop {
                if *sd_rx.borrow() {
                    break;
                }

                let mut spec = rt.current_ws_spec();
                {
                    let cfg = rt.api_state.config.read().clone();
                    rt.onebot.refresh(&cfg);
                }

                // 若基础开关与 WS 地址均就绪但本地尚无权威租约：
                // F-19：先做轻量 TCP 端点可达性预探（零 WS 握手、零事件消费），
                // 仅在目标网关端口可达时再向 Core 申请租约，避免离线退避循环无谓空转递增 leaseEpoch。
                let mut endpoint_probe_failed = false;
                if !spec.should_connect && spec.lease_block_reason.is_some() {
                    let disable_core_lease = std::env::var("PRESENCE_DISABLE_CORE_LEASE_AUTO").ok();
                    if !is_truthy_flag(disable_core_lease.as_deref()) {
                        match probe_ws_endpoint_tcp(&spec.ws_url, WS_ENDPOINT_PROBE_TIMEOUT).await {
                            Ok(()) => {
                                match rt.acquire_lease_from_core(&spec.channel_id, 30_000).await {
                                    Ok(_) => {
                                        last_lease_wait_key = None;
                                        let _ = reload_rx.borrow_and_update();
                                        spec = rt.current_ws_spec();
                                    }
                                    Err(err) => {
                                        let wait_key = (spec.channel_id.clone(), err.clone());
                                        if last_lease_wait_key.as_ref() != Some(&wait_key) {
                                            last_lease_wait_key = Some(wait_key);
                                            let is_peer_held = err == "CHANNEL_LEASE_CONFLICT"
                                                || err == "LEASE_HELD_BY_OTHER";
                                            let msg = if is_peer_held {
                                                format!(
                                                    "通道租约正由其他运行时持有 (channel={}, code={err})，保持安静 fail-closed standby",
                                                    spec.channel_id
                                                )
                                            } else {
                                                format!(
                                                    "未获得 Core 权威通道租约 (channel={}, reason={err})，保持 fail-closed standby",
                                                    spec.channel_id
                                                )
                                            };
                                            rt.api_state.log_event(
                                                "info",
                                                "gateway",
                                                "WS_CORE_LEASE_WAIT",
                                                &msg,
                                                None,
                                            );
                                        }
                                    }
                                }
                            }
                            Err(probe_err) => {
                                endpoint_probe_failed = true;
                                failures = failures.saturating_add(1);
                                let wait_key = (
                                    spec.channel_id.clone(),
                                    format!("ws_unreachable:{probe_err}"),
                                );
                                if last_lease_wait_key.as_ref() != Some(&wait_key) {
                                    last_lease_wait_key = Some(wait_key);
                                    let safe_ep = project_public_endpoint_url(&spec.ws_url);
                                    rt.api_state.log_event(
                                        "info",
                                        "gateway",
                                        "WS_ENDPOINT_UNREACHABLE_PRECHECK",
                                        &format!(
                                            "OneBot WS 端点暂不可达 (channel={}, endpoint={safe_ep})，跳过租约占位等待网关就绪",
                                            spec.channel_id
                                        ),
                                        Some(&probe_err),
                                    );
                                }
                            }
                        }
                    }
                }

                if !spec.should_connect {
                    rt.ws_online.store(false, Ordering::Release);
                    rt.ws_worker_active.store(false, Ordering::Release);
                    *rt.ws_state.write() = WsState::Standby;
                    *rt.login_info.write() = LoginState::default();

                    // 若是因为配置关闭/禁用直连等非租约原因进入 standby，但仍握有 Core 租约，主动释放归还 Core
                    if spec.lease_block_reason.is_none()
                        && rt.presence_lease.read().lease_handle.is_some()
                    {
                        rt.release_lease_with_core().await;
                        let _ = reload_rx.borrow_and_update();
                    }

                    if !endpoint_probe_failed {
                        failures = 0;
                    }

                    if !logged_standby {
                        let cfg = rt.api_state.config.read().clone();
                        let no_connect = std::env::var("AURABOT_NO_CONNECT").ok();
                        let direct_env = std::env::var("AURABOT_RUST_DIRECT_WS").ok();
                        let reason = if is_truthy_flag(no_connect.as_deref()) {
                            "AURABOT_NO_CONNECT=1"
                        } else if !cfg.enabled {
                            "config.enabled=false"
                        } else if cfg.extra.get("rustDirectWs").and_then(Value::as_bool)
                            == Some(false)
                            || is_falsy_flag(direct_env.as_deref())
                        {
                            "rustDirectWs=false"
                        } else if endpoint_probe_failed {
                            "ws_endpoint_unreachable"
                        } else if let Some(lease_reason) = spec.lease_block_reason {
                            lease_reason
                        } else {
                            "effective_ws_url 为空或非法"
                        };
                        rt.api_state.log_event(
                            "info",
                            "gateway",
                            "WS_STANDBY",
                            &format!(
                                "控制面已就绪，WS 处于 standby 待命模式（channel={}, reason={reason}）",
                                spec.channel_id
                            ),
                            None,
                        );
                        logged_standby = true;
                    }

                    let standby_sleep = if endpoint_probe_failed {
                        policy
                            .backoff_for(failures.max(1))
                            .min(Duration::from_secs(30))
                    } else {
                        Duration::from_secs(10)
                    };

                    tokio::select! {
                        changed = sd_rx.changed() => {
                            if changed.is_err() || *sd_rx.borrow() {
                                break;
                            }
                        }
                        changed = reload_rx.changed() => {
                            if changed.is_err() {
                                break;
                            }
                            failures = 0;
                        }
                        _ = tokio::time::sleep(standby_sleep), if spec.lease_block_reason.is_some() => {}
                    }
                    continue;
                }

                logged_standby = false;
                rt.ws_worker_active.store(true, Ordering::Release);
                *rt.ws_state.write() = WsState::Connecting;

                let mut opts = WsClientOptions::default();
                if !spec.ws_token.is_empty() {
                    opts.access_token = Some(spec.ws_token.clone());
                    opts.auth_mode = WsAuthMode::BearerHeader;
                }

                let mut reload_triggered = false;
                let mut lease_invalidated = false;
                let safe_ws_endpoint = project_public_endpoint_url(&spec.ws_url);
                let conn_epoch = rt
                    .ws_conn_epoch
                    .fetch_add(1, Ordering::AcqRel)
                    .wrapping_add(1);

                match WsClient::connect(&spec.ws_url, opts).await {
                    Ok(mut client) => {
                        failures = 0;
                        *rt.ws_state.write() = WsState::Connected;

                        // 连接后立刻通过 OneBot HTTP get_login_info 核验身份（带超时，失败后由心跳与周期重探自愈）
                        let _ = rt
                            .probe_login_info_and_update(
                                Some(conn_epoch),
                                &spec.channel_id,
                                &safe_ws_endpoint,
                                true,
                            )
                            .await;

                        // 连接恢复后立即触发一次断线补发冲刷（内部严格受租约与白名单门禁约束）
                        let rt_flush = rt.clone();
                        tokio::spawn(async move {
                            let _ = flush_outbox(&rt_flush).await;
                        });

                        let mut lease_check_interval =
                            tokio::time::interval(Duration::from_secs(2));
                        lease_check_interval
                            .set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                        let reprobe_in_flight = Arc::new(AtomicBool::new(false));
                        let mut last_login_reprobe_ms = now_millis();
                        let mut next_renew_retry_at_ms: u64 = 0;

                        loop {
                            tokio::select! {
                                _ = lease_check_interval.tick() => {
                                    let now = now_millis();
                                    let lease_now = rt.presence_lease.read().clone();
                                    if !lease_now.can_rust_consume_channel(&spec.channel_id, now) {
                                        let reason = lease_now
                                            .fail_closed_reason_for_channel(&spec.channel_id, now)
                                            .unwrap_or("lease_invalid");
                                        rt.api_state.log_event(
                                            "warn",
                                            "ws",
                                            "WS_LEASE_LOST",
                                            &format!(
                                                "通道单租约失效、通道不匹配或已被接管 (channel={}, reason={reason})，立即断开 OneBot WS 退回 standby",
                                                spec.channel_id
                                            ),
                                            None,
                                        );
                                        let _ = client.close(1000, "presence-lease-lost").await;
                                        lease_invalidated = true;
                                        reload_triggered = true;
                                        break;
                                    }
                                    // 若持有 Core 签发句柄且距到期不足 18 秒，主动向 Core 事务续约（45s TTL 留足抗瞬态抖动余量）
                                    // 遇瞬态超时/5xx 且剩余 TTL > 3s 时保留有效租约并退避重试，避免单次事件循环卡顿引发 WS 断线风暴。
                                    if lease_now.lease_handle.is_some()
                                        && lease_now.expires_at_ms.saturating_sub(now) <= 18_000
                                        && now >= next_renew_retry_at_ms
                                    {
                                        match rt
                                            .renew_lease_with_core_graceful(
                                                45_000,
                                                LEASE_RENEW_GRACEFUL_MIN_REMAINING_MS,
                                            )
                                            .await
                                        {
                                            Ok(LeaseRenewOutcome::Renewed(_)) => {
                                                next_renew_retry_at_ms = 0;
                                            }
                                            Ok(LeaseRenewOutcome::DeferredTransient {
                                                err,
                                                remaining_ms,
                                            }) => {
                                                let backoff_ms = remaining_ms
                                                    .saturating_sub(
                                                        LEASE_RENEW_GRACEFUL_MIN_REMAINING_MS,
                                                    )
                                                    .clamp(1_000, 4_000);
                                                next_renew_retry_at_ms =
                                                    now_millis().saturating_add(backoff_ms);
                                                rt.api_state.log_event(
                                                    "warn",
                                                    "ws",
                                                    "WS_LEASE_RENEW_TRANSIENT_DEFER",
                                                    &format!(
                                                        "Core 租约续约遇瞬态抖动但剩余 TTL 仍充足，保留租约与 WS 并退避重试 (channel={}, err={err}, remaining_ms={remaining_ms}, retry_after_ms={backoff_ms})",
                                                        spec.channel_id
                                                    ),
                                                    None,
                                                );
                                            }
                                            Err(err) => {
                                                rt.api_state.log_event(
                                                    "warn",
                                                    "ws",
                                                    "WS_LEASE_RENEW_ERR",
                                                    &format!(
                                                        "Core 权威租约续约失败 (channel={}, err={err})，立即断开退回 standby",
                                                        spec.channel_id
                                                    ),
                                                    None,
                                                );
                                                let _ = client.close(1000, "presence-lease-renew-failed").await;
                                                lease_invalidated = true;
                                                reload_triggered = true;
                                                break;
                                            }
                                        }
                                    }
                                    // F-06：若 WS 已连通但 ws_online 仍为 false（如首探失败或网关晚就绪），
                                    // 每 10 秒异步单飞重探一次 get_login_info()，成功后立刻恢复在线并上报 Core。
                                    if !rt.ws_online.load(Ordering::Acquire)
                                        && now.saturating_sub(last_login_reprobe_ms) >= LOGIN_REPROBE_INTERVAL_MS
                                        && reprobe_in_flight
                                            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                                            .is_ok()
                                    {
                                        last_login_reprobe_ms = now;
                                        let rt_probe = rt.clone();
                                        let flag = reprobe_in_flight.clone();
                                        let ch_id = spec.channel_id.clone();
                                        let endpoint = safe_ws_endpoint.clone();
                                        tokio::spawn(async move {
                                            let _ = rt_probe
                                                .probe_login_info_and_update(
                                                    Some(conn_epoch),
                                                    &ch_id,
                                                    &endpoint,
                                                    false,
                                                )
                                                .await;
                                            flag.store(false, Ordering::Release);
                                        });
                                    }
                                }
                                changed = sd_rx.changed() => {
                                    if changed.is_err() || *sd_rx.borrow() {
                                        let _ = client.close(1000, "kernel-shutdown").await;
                                        rt.ws_conn_epoch.fetch_add(1, Ordering::AcqRel);
                                        rt.ws_online.store(false, Ordering::Release);
                                        rt.release_lease_with_core().await;
                                        rt.ws_worker_active.store(false, Ordering::Release);
                                        *rt.ws_state.write() = WsState::Disconnected;
                                        return;
                                    }
                                }
                                changed = reload_rx.changed() => {
                                    if changed.is_err() {
                                        break;
                                    }
                                    let next_spec = rt.current_ws_spec();
                                    if next_spec != spec {
                                        rt.api_state.log_event(
                                            "info",
                                            "ws",
                                            "WS_CONFIG_RELOAD",
                                            "检测到 AuraBot 网关/租约/启用配置热更新，正在平滑断开旧 WS 连接并重连",
                                            None,
                                        );
                                        let _ = client.close(1000, "config-reload").await;
                                        reload_triggered = true;
                                        break;
                                    }
                                }
                                msg = client.recv_message() => {
                                    match msg {
                                        Ok(Some(WsMessage::Text(raw_text))) => {
                                            let now = now_millis();
                                            if !rt.presence_lease.read().can_rust_consume_channel(&spec.channel_id, now) {
                                                let _ = client.close(1000, "presence-lease-lost").await;
                                                lease_invalidated = true;
                                                reload_triggered = true;
                                                break;
                                            }
                                            rt.handle_ws_text_frame(&raw_text).await;
                                        }
                                        Ok(Some(WsMessage::Close(frame))) => {
                                            rt.api_state.log_event(
                                                "warn",
                                                "ws",
                                                "WS_CLOSED",
                                                "OneBot WS 连接被对端关闭，准备退避重连",
                                                Some(&format!("{frame:?}")),
                                            );
                                            break;
                                        }
                                        Ok(None) => {
                                            rt.api_state.log_event(
                                                "warn",
                                                "ws",
                                                "WS_EOF",
                                                "OneBot WS 连接意外结束 (EOF)，准备退避重连",
                                                None,
                                            );
                                            break;
                                        }
                                        Err(err) => {
                                            rt.api_state.log_event(
                                                "error",
                                                "ws",
                                                "WS_RECV_ERR",
                                                "OneBot WS 接收消息异常，准备退避重连",
                                                Some(&err.to_string()),
                                            );
                                            break;
                                        }
                                        Ok(Some(_)) => {}
                                    }
                                }
                            }
                        }

                        // 使本次连接的任何在途异步健康重探立即失效，杜绝断连后迟到结果假绿
                        rt.ws_conn_epoch.fetch_add(1, Ordering::AcqRel);
                        let was_online = rt.ws_online.swap(false, Ordering::AcqRel);
                        *rt.login_info.write() = LoginState::default();
                        *rt.ws_state.write() = WsState::Disconnected;
                        // F-06：WS 断开后立刻向 Core 上报真实断连态 transportConnected: false，绝不假绿
                        if was_online
                            && !lease_invalidated
                            && rt.presence_lease.read().lease_handle.is_some()
                        {
                            let _ = rt.renew_lease_with_core(30_000).await;
                        }
                    }
                    Err(err) => {
                        rt.ws_conn_epoch.fetch_add(1, Ordering::AcqRel);
                        let was_online = rt.ws_online.swap(false, Ordering::AcqRel);
                        *rt.login_info.write() = LoginState::default();
                        *rt.ws_state.write() = WsState::Disconnected;
                        failures = failures.saturating_add(1);
                        let wait = policy.backoff_for(failures.max(1));
                        let wait_sec = wait.as_secs();

                        // F-19：若连续建连失败或退避窗口接近租约到期，主动释放 Core 租约退回无租约预探，
                        // 避免空壳租约反复过期变 stale 导致 leaseEpoch 空转递增。
                        let cur_lease = rt.presence_lease.read().clone();
                        if cur_lease.lease_handle.is_some() {
                            let remaining_ms =
                                cur_lease.expires_at_ms.saturating_sub(now_millis());
                            if failures >= WS_CONSECUTIVE_FAIL_RELEASE_THRESHOLD
                                || remaining_ms <= wait.as_millis() as u64 + 5_000
                            {
                                rt.release_lease_with_core().await;
                                let _ = reload_rx.borrow_and_update();
                            } else if was_online {
                                let _ = rt.renew_lease_with_core(30_000).await;
                            }
                        }

                        rt.api_state.log_event(
                            "error",
                            "ws",
                            "WS_CONNECT_ERR",
                            &format!(
                                "OneBot WS 连接失败（channel={}, 第 {failures} 次，{wait_sec}s 后重试）",
                                spec.channel_id
                            ),
                            Some(&format!("endpoint={} err={err}", safe_ws_endpoint)),
                        );
                    }
                }

                if reload_triggered {
                    failures = 0;
                    continue;
                }

                let wait = policy.backoff_for(failures.max(1));
                tokio::select! {
                    _ = tokio::time::sleep(wait) => {}
                    changed = reload_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        failures = 0;
                    }
                    changed = sd_rx.changed() => {
                        if changed.is_err() || *sd_rx.borrow() {
                            break;
                        }
                    }
                }
            }

            rt.ws_conn_epoch.fetch_add(1, Ordering::AcqRel);
            rt.ws_online.store(false, Ordering::Release);
            if rt.presence_lease.read().lease_handle.is_some() {
                rt.release_lease_with_core().await;
            }
            rt.ws_worker_active.store(false, Ordering::Release);
            *rt.ws_state.write() = WsState::Disconnected;
        });

        initial_direct
    }

    /// 完整端到端 OneBot WS 文本帧入站管线：
    /// parse → 健康信号自愈（Meta 心跳/生命周期 + 业务帧）→ 60s 去重 → SQLite 留痕 → 忽略自发 →
    /// 斜杠命令（主人离线直通）→ 权限/静音校验 → 群头衔双冷却过滤 → 群策略状态机 → `ChatHub::ingest_message`。
    pub async fn handle_ws_text_frame(&self, raw_text: &str) {
        if let Some(reason) = self.should_block_inbound_by_lease(now_millis()) {
            self.api_state.log_event(
                "warn",
                "ws",
                "WS_INBOUND_LEASE_BLOCKED",
                &format!("通道单租约守卫已拦截入站帧（{reason}），保持 fail-closed"),
                None,
            );
            return;
        }
        let Ok(raw_val) = serde_json::from_str::<Value>(raw_text) else {
            return;
        };
        let cfg = self.api_state.config.read().clone();
        let bot_qq = self.effective_bot_qq(&cfg);
        let frame_self_id = extract_positive_self_id(&raw_val);

        match parse_onebot_event(&raw_val, &bot_qq) {
            InboundEvent::Meta {
                meta_event_type,
                sub_type,
                ..
            } => {
                let signal = evaluate_meta_health_signal(
                    &meta_event_type,
                    sub_type.as_deref(),
                    &raw_val,
                );
                self.apply_inbound_health_signal(
                    signal,
                    frame_self_id.as_deref(),
                    &format!("meta:{meta_event_type}"),
                );
            }
            InboundEvent::Notice { .. } | InboundEvent::Unknown(_) => {}
            InboundEvent::Poke(poke) => {
                if frame_self_id.is_some() {
                    self.apply_inbound_health_signal(
                        MetaHealthSignal::Healthy,
                        frame_self_id.as_deref(),
                        "inbound:poke",
                    );
                }
                self.handle_inbound_poke(&cfg, &bot_qq, poke).await;
            }
            InboundEvent::Message(msg) => {
                if frame_self_id.is_some() {
                    self.apply_inbound_health_signal(
                        MetaHealthSignal::Healthy,
                        frame_self_id.as_deref(),
                        "inbound:message",
                    );
                }
                self.handle_inbound_message(&cfg, &bot_qq, &raw_val, msg)
                    .await;
            }
        }
    }

    async fn handle_inbound_poke(&self, cfg: &AurabotConfig, bot_qq: &str, poke: PokeEvent) {
        if !cfg.enabled || !poke.is_target_self {
            return;
        }
        if !bot_qq.is_empty() && poke.user_id == bot_qq {
            return;
        }
        let now = now_millis();
        if self.mutes.is_muted(&poke.chat_id, now) {
            return;
        }
        let owner = is_owner(cfg, &poke.user_id);
        let allowed = match poke.kind {
            ChatKind::Private => {
                owner
                    || cfg
                        .allow
                        .private
                        .iter()
                        .any(|u| u.trim() == poke.user_id.trim())
            }
            ChatKind::Group => {
                let gid = poke.group_id.as_deref().unwrap_or("").trim();
                !gid.is_empty()
                    && (cfg.allow.groups.iter().any(|g| g.trim() == gid)
                        || cfg.allowed_groups.iter().any(|g| g.trim() == gid))
            }
            ChatKind::System => false,
        };
        if !allowed {
            return;
        }

        // 受控头衔成员的合成戳一戳直接拦截（与 title_filter 策略一致）
        if poke.kind == ChatKind::Group {
            if let Some(ref gid) = poke.group_id {
                if self
                    .api_state
                    .title_filter
                    .is_cached_title_hit(cfg, gid, &poke.user_id)
                {
                    return;
                }
            }
        }

        let target = match poke.kind {
            ChatKind::Group => {
                let gid = poke.group_id.clone().unwrap_or_default();
                ChatTarget::group(gid.clone(), gid)
            }
            ChatKind::Private | ChatKind::System => {
                ChatTarget::private(poke.user_id.clone(), poke.user_id.clone())
            }
        };
        let buffered = BufferedMessage {
            message_id: None,
            sender_id: poke.user_id.clone(),
            sender_name: poke.user_id.clone(),
            text: "[戳了戳你]".to_string(),
            timestamp_ms: poke.timestamp_ms,
            is_self: false,
            from_owner: owner,
            filtered_title: None,
            images: Vec::new(),
            stickers: Vec::new(),
        };
        if self.api_state.hub.ingest_message(cfg, target, buffered) {
            self.touch_active_session(&poke.chat_id);
        }
    }

    async fn handle_inbound_message(
        &self,
        cfg: &AurabotConfig,
        bot_qq: &str,
        raw_val: &Value,
        msg: ParsedMessage,
    ) {
        let now = now_millis();

        // 1. 60 秒 message_id 去重
        if let Some(mid) = msg.message_id {
            if self.dedup.lock().check_and_insert(mid, now) {
                return;
            }
        }

        // 2. 持久化入站消息到 SQLite chat_logs
        let _ = self.api_state.storage.append_chat_log(
            &msg.chat_id,
            &msg.user_id,
            msg.display_name(),
            "user",
            &msg.text,
            msg.message_id,
            Some(msg.timestamp_ms),
        );
        self.received_today.fetch_add(1, Ordering::Relaxed);

        // 3. 忽略本号自发消息 / 回声
        if (!bot_qq.is_empty() && msg.user_id == bot_qq)
            || self
                .api_state
                .hub
                .is_self_echo(&msg.user_id, bot_qq, msg.message_id)
        {
            return;
        }

        // 4. 优先检查斜杠命令（P0-03：由协议可信字段派生不可覆盖的身份域，群聊一律归入 social_isolated；
        //    仅验证通过的主人私聊 OwnerPrivate 允许在 cfg.enabled == false 时离线直通）
        if let Some(cmd) = parse_command(&msg.text) {
            let domain = derive_command_identity_domain(cfg, &msg);
            let owner = is_owner(cfg, &msg.user_id);
            let access = check_allowed(cfg, &msg);
            if domain == CommandIdentityDomain::OwnerPrivate
                || (cfg.enabled && (owner || access.allowed))
            {
                self.handle_slash_command(cfg, &msg, &cmd, domain, owner, now)
                    .await;
                return;
            }
        }

        // 5. 非命令消息仅在 cfg.enabled == true 时进入对话管线
        if !cfg.enabled {
            return;
        }

        let access = check_allowed(cfg, &msg);
        if !access.allowed {
            return;
        }
        if self.mutes.is_muted(&msg.chat_id, now) {
            return;
        }

        // 6. 群聊前置门禁：头衔过滤 + 群聊策略状态机
        let mut filtered_title: Option<String> = None;
        if msg.kind == ChatKind::Group {
            if let Some(mut ob_ev) = to_onebot_event(raw_val) {
                let ignored = self
                    .api_state
                    .title_filter
                    .should_ignore(cfg, &mut ob_ev, Some(bot_qq))
                    .await;
                if ignored {
                    self.api_state.log_event(
                        "info",
                        "title_filter",
                        "TITLE_FILTER_BLOCKED",
                        &format!(
                            "受控头衔过滤拦截群消息 (group={}, user={})",
                            msg.group_id, msg.user_id
                        ),
                        None,
                    );
                    return;
                }
                filtered_title = ob_ev.from_filtered_title;
            }

            self.group_activity.record_group_msg(&msg.group_id, now);
            let pol = policy_for(&cfg.group.policy, &cfg.group.overrides, &msg.group_id);

            let replied_to_bot = msg
                .reply_id
                .as_deref()
                .and_then(|s| s.trim().parse::<i64>().ok())
                .map(|rid| self.api_state.hub.is_self_echo("", "", Some(rid)))
                .unwrap_or(false);

            let mut recent_texts: Vec<String> = self
                .api_state
                .hub
                .recent_history(&msg.chat_id)
                .into_iter()
                .rev()
                .take(5)
                .map(|m| m.text)
                .collect();
            recent_texts.push(msg.text.clone());
            let rel = topic_relevance(&recent_texts, &pol.interests, 0.0);

            let recent_times = self.group_activity.recent_times(&msg.group_id);
            let interject_times = self.group_activity.interject_times(&msg.group_id);
            let bot_reply_times = self.group_activity.bot_reply_times(&msg.group_id);
            let decision = decide_group_reply(&GroupReplyInput {
                policy: &pol,
                mentioned: msg.at_self,
                replied_to_bot,
                from_owner: access.is_owner,
                text: &msg.text,
                now_ms: now,
                hour: current_local_hour(),
                relevance: Some(rel),
                engaged_until_ms: self.api_state.hub.engaged_until(&msg.group_id),
                recent_times_ms: &recent_times,
                interject_times_ms: &interject_times,
                bot_reply_times_ms: &bot_reply_times,
                rand_val: self.next_unit_rand(now),
            });

            if !decision.reply {
                return;
            }
            if decision.mode == GroupReplyMode::Interject {
                self.group_activity.record_interject(&msg.group_id, now);
            }
        }

        // 7b. P0-4 ASR: 入站 QQ 语音段（record）转写（SenseVoice HTTP + 可选 Core /api/companion/asr 回退，失败诚实降级）
        let mut merged_text = msg.text.clone();
        let mut merged_images = msg.images.clone();
        if !msg.records.is_empty() && cfg.voice.asr {
            let asr_notes = self.transcribe_inbound_records(cfg, &msg.records).await;
            for note in asr_notes {
                if merged_text.trim().is_empty() {
                    merged_text = note;
                } else {
                    merged_text = format!("{merged_text}\n{note}");
                }
            }
        } else if !msg.records.is_empty() {
            let hint = "[语音消息：ASR 已关闭，未能转写]";
            if merged_text.trim().is_empty() {
                merged_text = hint.to_string();
            } else {
                merged_text = format!("{merged_text}\n{hint}");
            }
        }

        // 7c. Tier 1: forward.expand_early 早期合并转发摘要展开
        if cfg.forward.expand_early && !msg.forwards.is_empty() {
            let client = self.onebot.current();
            for fid in msg.forwards.iter().take(2) {
                let expanded = tokio::time::timeout(
                    Duration::from_secs(3),
                    client.call_action("get_forward_msg", json!({ "id": fid }), Some(Duration::from_secs(3))),
                )
                .await;
                if let Ok(Ok(val)) = expanded {
                    if let Some(messages) = val.get("messages").and_then(Value::as_array) {
                        let preview: Vec<String> = messages
                            .iter()
                            .take(6)
                            .filter_map(|m| {
                                let sender = m
                                    .get("sender")
                                    .and_then(|s| s.get("nickname"))
                                    .and_then(Value::as_str)
                                    .unwrap_or("成员");
                                let content = m
                                    .get("content")
                                    .or_else(|| m.get("raw_message"))
                                    .and_then(Value::as_str)
                                    .map(str::trim)
                                    .unwrap_or("");
                                (!content.is_empty()).then(|| format!("{sender}: {content}"))
                            })
                            .collect();
                        if !preview.is_empty() {
                            merged_text = format!(
                                "{merged_text}\n[合并转发的聊天记录]\n{}",
                                preview.join("\n")
                            );
                        }
                    }
                }
            }
        }

        // 7d. Tier 1: stickers.collect 自动采集入库（尊重来源范围与上限）
        if cfg.stickers.enabled && cfg.stickers.collect && !msg.stickers.is_empty() {
            let scope_ok = match cfg.stickers.collect_from.as_str() {
                "all" => true,
                "whitelist" => access.allowed,
                _ => access.is_owner,
            };
            let chat_ok = if msg.kind == ChatKind::Group {
                cfg.stickers.from_groups
            } else {
                cfg.stickers.from_private
            };
            if scope_ok && chat_ok {
                let stickers_dir = self.aurabot_dir.join("stickers");
                let mut lib = StickerLibrary::load(&stickers_dir);
                if lib.len() < cfg.stickers.max_library {
                    let mut changed = false;
                    for st in &msg.stickers {
                        let key = st
                            .emoji_id
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .or_else(|| {
                                let f = st.file.trim();
                                (!f.is_empty()).then_some(f)
                            });
                        let Some(id_key) = key else { continue };
                        let tag = st
                            .summary
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty() && *s != "[表情包]")
                            .unwrap_or("收藏");
                        lib.upsert(StickerItem {
                            md5: id_key.to_string(),
                            file: st.file.clone(),
                            name: tag.to_string(),
                            tags: vec![tag.to_string()],
                            uses: 0,
                            at: now,
                            from: Some(if access.is_owner {
                                "owner".to_string()
                            } else {
                                "chat".to_string()
                            }),
                            summary: st.summary.clone(),
                            ..Default::default()
                        });
                        changed = true;
                        if lib.len() >= cfg.stickers.max_library {
                            break;
                        }
                    }
                    if changed {
                        let _ = lib.save();
                    }
                }
            }
        }

        // 7e. 统一情绪收敛：观察用户入站文本微调 Core 情绪 SSOT (companion-mood.json)
        if cfg.mood.enabled && !merged_text.trim().is_empty() {
            let emotion_store = UnifiedEmotionStore::for_aurabot_dir(&self.aurabot_dir);
            let _ = emotion_store.observe(&merged_text, cfg.mood.half_life_hours, now);
        }

        // 7f. 若入站消息带有引用回复 `reply_id`，尝试短超时拉取被引用消息的图片与简短文本摘要
        if let Some(ref reply_id) = msg.reply_id {
            if let Some((quoted_summary, quoted_images)) = self.fetch_reply_context(reply_id).await
            {
                if !quoted_images.is_empty() {
                    for img in quoted_images {
                        if merged_images.len() >= MAX_TURN_IMAGES {
                            break;
                        }
                        merged_images.push(img);
                    }
                }
                if !quoted_summary.is_empty() {
                    if merged_text.trim().is_empty() {
                        merged_text = format!("[引用消息: {quoted_summary}]");
                    } else {
                        merged_text = format!("[引用消息: {quoted_summary}]\n{merged_text}");
                    }
                }
            }
        }

        // 8. 推入 ChatHub 防抖合桶
        let target = match msg.kind {
            ChatKind::Group => ChatTarget::group(msg.group_id.clone(), msg.group_id.clone()),
            ChatKind::Private | ChatKind::System => {
                ChatTarget::private(msg.user_id.clone(), msg.display_name().to_string())
            }
        };
        let buffered = BufferedMessage {
            message_id: msg.message_id,
            sender_id: msg.user_id.clone(),
            sender_name: msg.display_name().to_string(),
            text: merged_text,
            timestamp_ms: msg.timestamp_ms,
            is_self: false,
            from_owner: access.is_owner,
            filtered_title,
            images: merged_images,
            stickers: msg.stickers.clone(),
        };
        if self.api_state.hub.ingest_message(cfg, target, buffered) {
            self.touch_active_session(&msg.chat_id);
        }
    }

    async fn handle_slash_command(
        &self,
        cfg: &AurabotConfig,
        msg: &ParsedMessage,
        cmd: &agent_soul_aurabot::chat::commands::ParsedCommand,
        identity_domain: CommandIdentityDomain,
        is_owner_sender: bool,
        now_ms: u64,
    ) {
        let available_personas: Vec<String> = self
            .api_state
            .personas
            .list()
            .into_iter()
            .map(|p| p.id)
            .collect();
        let mood_label_opt = if cfg.mood.enabled {
            let emotion_store = UnifiedEmotionStore::for_aurabot_dir(&self.aurabot_dir);
            Some(emotion_store.snapshot(cfg, now_ms).label)
        } else {
            None
        };

        let ctx = CommandExecContext {
            cfg,
            mutes: &self.mutes,
            available_personas: &available_personas,
            mood_label: mood_label_opt.as_deref(),
            received_today: self.received_today.load(Ordering::Relaxed),
            sent_today: self.sent_today.load(Ordering::Relaxed),
            now_ms,
        };

        let outcome = execute_command(cmd, msg, &ctx);
        if !outcome.reply.trim().is_empty() {
            let gateway = OneBotOutboxGateway::new(self.clone(), OutboundCause::Reply);
            let segs = [OneBotSegment::text(outcome.reply.clone())];
            let _ = gateway
                .dispatch_segments_honest(&msg.chat_id, &segs, &outcome.reply)
                .await;
        }

        if !outcome.allowed {
            return;
        }

        // P0-03 第二道纵深硬锁：凡涉及全局配置、人格切换、群策略落盘或 memories.json 写入的动作，
        // 必须严格满足 identity_domain == CommandIdentityDomain::OwnerPrivate，否则 0 写入硬拦截。
        let is_host_mutation = matches!(
            outcome.action,
            CommandAction::SwitchPersona { .. }
                | CommandAction::ToggleEnabled { .. }
                | CommandAction::SetGroupOverride { .. }
                | CommandAction::Remember { .. }
        );
        if is_host_mutation && identity_domain != CommandIdentityDomain::OwnerPrivate {
            self.api_state.log_event(
                "warn",
                "commands",
                "CMD_SOCIAL_ISOLATION_BLOCKED",
                &format!(
                    "拦截社交隔离域中的宿主写副作用命令 (chat={}, cmd={})",
                    msg.chat_id,
                    cmd.kind.canonical_name()
                ),
                None,
            );
            return;
        }

        match outcome.action {
            CommandAction::None => {}
            CommandAction::ResetSession { chat_id } => {
                self.clear_active_session(&chat_id);
                if let Some(gid) = chat_id.strip_prefix("group:") {
                    self.api_state.hub.clear_engaged(gid);
                }
                self.api_state.log_event(
                    "info",
                    "commands",
                    "CMD_RESET_SESSION",
                    &format!("已按命令重置会话: {chat_id}"),
                    None,
                );
            }
            CommandAction::SwitchPersona { persona_id } => {
                let mut next = self.api_state.load_disk_base_or_mem();
                next.persona.current = persona_id.clone();
                if let Some(ref p) = self.api_state.config_path {
                    let _ = next.save_to_path(p);
                }
                *self.api_state.config.write() = next;
                self.notify_config_changed();
                self.api_state.log_event(
                    "info",
                    "commands",
                    "CMD_SWITCH_PERSONA",
                    &format!("已按命令切换人设至 {persona_id}"),
                    None,
                );
            }
            CommandAction::ToggleEnabled { enabled } => {
                let mut next = self.api_state.load_disk_base_or_mem();
                next.enabled = enabled;
                if let Some(ref p) = self.api_state.config_path {
                    let _ = next.save_to_path(p);
                }
                *self.api_state.config.write() = next;
                self.notify_config_changed();
                self.api_state.log_event(
                    "info",
                    "commands",
                    "CMD_TOGGLE_ENABLED",
                    &format!("已按主人命令设置总开关 enabled={enabled}"),
                    None,
                );
            }
            CommandAction::SetGroupOverride {
                group_id,
                override_policy,
            } => {
                let mut next = self.api_state.load_disk_base_or_mem();
                match override_policy {
                    Some(ov) => {
                        next.group.overrides.insert(group_id.clone(), ov);
                    }
                    None => {
                        next.group.overrides.remove(&group_id);
                    }
                }
                if let Some(ref p) = self.api_state.config_path {
                    let _ = next.save_to_path(p);
                }
                *self.api_state.config.write() = next;
                self.notify_config_changed();
            }
            CommandAction::Remember { text } => {
                self.append_memory_note(
                    &msg.chat_id,
                    &msg.user_id,
                    msg.display_name(),
                    &text,
                    now_ms,
                );
            }
            CommandAction::DrawImage { prompt, as_gif } => {
                let chat = match msg.kind {
                    ChatKind::Group => {
                        ChatTarget::group(msg.group_id.clone(), msg.group_id.clone())
                    }
                    ChatKind::Private | ChatKind::System => {
                        ChatTarget::private(msg.user_id.clone(), msg.display_name().to_string())
                    }
                };
                let rt = self.clone();
                tokio::spawn(async move {
                    run_draw_command_job(rt, chat, is_owner_sender, prompt, as_gif).await;
                });
            }
        }
    }

    /// P0-4 ASR：将入站 QQ `record` 语音段转写为文本（SenseVoice HTTP + 可选 Core `/api/companion/asr` 回退；失败诚实降级）。
    async fn transcribe_inbound_records(
        &self,
        cfg: &AurabotConfig,
        records: &[InboundMediaSegment],
    ) -> Vec<String> {
        let mut out = Vec::with_capacity(records.len());
        let sensevoice_url = std::env::var("AURABOT_SENSEVOICE_ASR_URL")
            .or_else(|_| std::env::var("AURABOT_LOCAL_ASR_URL"))
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_SENSEVOICE_ASR_URL.to_string());
        let prefer_cloud = cfg.voice.cloud_asr_prefer.eq_ignore_ascii_case("cloud");

        for rec in records.iter().take(2) {
            let bytes = match self.download_inbound_record_bytes(rec).await {
                Ok(b) if !b.is_empty() => b,
                Ok(_) => {
                    out.push("[语音消息：音频数据为空，未能转写]".to_string());
                    continue;
                }
                Err(err) => {
                    self.api_state.log_event(
                        "warn",
                        "asr",
                        "ASR_FETCH_ERR",
                        &format!("拉取 QQ 语音字节失败: {err}"),
                        None,
                    );
                    out.push(format!("[语音消息：拉取音频失败（{err}）]"));
                    continue;
                }
            };

            let primary = if prefer_cloud {
                self.try_core_asr_fallback(&bytes).await
            } else {
                transcribe_audio_http(&sensevoice_url, &bytes)
                    .await
                    .map(|r| r.text)
                    .map_err(|e| e.to_string())
            };

            match primary {
                Ok(text) if !text.trim().is_empty() => {
                    out.push(format!("[语音转写] {}", text.trim()));
                }
                primary_res => {
                    let first_err = match primary_res {
                        Ok(_) => "空转写结果".to_string(),
                        Err(e) => e,
                    };
                    let secondary = if prefer_cloud {
                        transcribe_audio_http(&sensevoice_url, &bytes)
                            .await
                            .map(|r| r.text)
                            .map_err(|e| e.to_string())
                    } else {
                        self.try_core_asr_fallback(&bytes).await
                    };
                    match secondary {
                        Ok(text) if !text.trim().is_empty() => {
                            out.push(format!("[语音转写] {}", text.trim()));
                        }
                        secondary_res => {
                            let second_err = match secondary_res {
                                Ok(_) => "空转写结果".to_string(),
                                Err(e) => e,
                            };
                            self.api_state.log_event(
                                "warn",
                                "asr",
                                "ASR_DEGRADED",
                                &format!(
                                    "语音转写双通道均失败: primary={first_err}; fallback={second_err}"
                                ),
                                None,
                            );
                            out.push(format!(
                                "[语音消息：转写失败（主通道: {first_err}；回退: {second_err}）]"
                            ));
                        }
                    }
                }
            }
        }
        out
    }

    async fn download_inbound_record_bytes(
        &self,
        rec: &InboundMediaSegment,
    ) -> Result<Vec<u8>, String> {
        const MAX_AUDIO_BYTES: usize = 10 * 1024 * 1024;
        if let Some(ref url) = rec.url {
            let trimmed = url.trim();
            if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                return download_audio_bytes(trimmed, MAX_AUDIO_BYTES)
                    .await
                    .map_err(|e| e.to_string());
            }
        }
        let file = rec.file.trim();
        if !file.is_empty() {
            let client = self.onebot.current();
            if let Ok(Ok(data)) = tokio::time::timeout(
                Duration::from_secs(5),
                client.call_action("get_record", json!({ "file": file, "out_format": "wav" }), Some(Duration::from_secs(5))),
            )
            .await
            {
                if let Some(local_path) = data.get("file").and_then(Value::as_str) {
                    if let Ok(b) = tokio::fs::read(local_path).await {
                        if b.len() <= MAX_AUDIO_BYTES {
                            return Ok(b);
                        }
                        return Err("audio_too_large".to_string());
                    }
                }
            }
        }
        Err("no_accessible_record_source".to_string())
    }

    async fn try_core_asr_fallback(&self, wav_bytes: &[u8]) -> Result<String, String> {
        let base = self.core_url.read().clone();
        let trimmed = base.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            return Err("core_url_empty".to_string());
        }
        let endpoint = format!("{trimmed}/api/companion/asr");
        let parsed = parse_loopback_http_url(&endpoint)?;
        let mut req_builder = http::Request::builder()
            .method(Method::POST)
            .uri(&parsed.path_and_query)
            .header("host", &parsed.host_header)
            .header("content-type", "audio/wav")
            .header("accept", "application/json")
            .header("content-length", wav_bytes.len().to_string());
        if let Some(tok) = self.read_core_auth_token() {
            if !tok.is_empty() {
                req_builder = req_builder.header("x-soul-token", tok);
            }
        }
        let req = req_builder
            .body(Full::new(Bytes::from(wav_bytes.to_vec())))
            .map_err(|e| format!("build_req_err:{e}"))?;
        let stream = connect_loopback(&parsed, Duration::from_secs(5)).await?;
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
            .await
            .map_err(|e| format!("handshake_err:{e}"))?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        let resp = tokio::time::timeout(Duration::from_secs(20), sender.send_request(req))
            .await
            .map_err(|_| "core_asr_timeout".to_string())?
            .map_err(|e| format!("core_asr_send_err:{e}"))?;
        let status = resp.status();
        let body = resp
            .into_body()
            .collect()
            .await
            .map_err(|e| format!("core_asr_body_err:{e}"))?
            .to_bytes();
        if !status.is_success() {
            return Err(format!("core_asr_http_{}", status.as_u16()));
        }
        let v: Value =
            serde_json::from_slice(&body).map_err(|e| format!("core_asr_bad_json:{e}"))?;
        if v.get("ok").and_then(Value::as_bool) == Some(false) {
            return Err(v
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("core_asr_rejected")
                .to_string());
        }
        Ok(v.get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string())
    }

    fn append_memory_note(
        &self,
        chat_id: &str,
        user_id: &str,
        sender_name: &str,
        text: &str,
        now_ms: u64,
    ) {
        let store = MemoryFileStore::new(self.aurabot_dir.join("memories.json"));
        let _ = store.append_entry(MemoryFileEntry {
            id: format!("mem_{now_ms}"),
            text: text.trim().to_string(),
            tags: vec!["remember".to_string()],
            about: user_id.to_string(),
            about_name: sender_name.to_string(),
            chat_id: chat_id.to_string(),
            importance: 0.9,
            at: now_ms,
            invalid_at: None,
            extra: Default::default(),
        });
    }

    fn next_unit_rand(&self, now_ms: u64) -> f64 {
        let seq = self.rand_counter.fetch_add(1, Ordering::Relaxed);
        let mut x = now_ms ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        x ^= x >> 30;
        x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x ^= x >> 27;
        x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
        x ^= x >> 31;
        ((x >> 11) as f64) / ((1u64 << 53) as f64)
    }

    /// 返回给 `/kernel/aurabot/status` 的完整脱敏状态汇总（Desktop + Web UI 双端字段 100% 对齐）。
    pub fn status_summary(&self) -> Value {
        let cfg = self.api_state.config.read().clone();
        let pub_cfg = cfg.to_public();
        let outbox_storage_depth = self
            .api_state
            .storage
            .list_outbox()
            .map(|v| v.len())
            .unwrap_or(0);
        let outbox_mem_depth = self.outbox.try_lock().map(|q| q.len()).unwrap_or(0);
        let outbox_depth = outbox_storage_depth.max(outbox_mem_depth);
        let usage = self
            .api_state
            .storage
            .summarize_usage(0)
            .unwrap_or_default();
        let tf_stats = self.api_state.title_filter.stats();
        let online = self.ws_online.load(Ordering::Acquire);
        let worker_active = self.ws_worker_active.load(Ordering::Acquire);
        let ws_state = *self.ws_state.read();
        let login = self.login_info.read().clone();
        let active_sessions = self.active_sessions.lock().len();

        let sl_install = detect_install(&cfg.snowluma.dir);
        let sl_port = if cfg.snowluma.webui_port == 0 {
            5099
        } else {
            cfg.snowluma.webui_port
        };
        let sl_webui_reachable = self.snowluma_webui_reachable.load(Ordering::Acquire);
        let sl_managed = self.api_state.snowluma.managed_pid().is_some();
        let sl_running = sl_managed || sl_webui_reachable;
        let sl_attached = sl_running && online;

        let log_counts = self.api_state.runtime_log.counts();
        let last_err = self.api_state.runtime_log.last_error();
        // P0-05：所有公开状态接口彻底零绝对路径泄露，仅暴露逻辑相对名与布尔可用态
        let log_file = self
            .api_state
            .runtime_log
            .log_file_path()
            .map(|_| "aurabot.log".to_string());
        let data_dir_str = "aurabot";
        let config_path_str = "aurabot/config.json";
        let config_present = self.config_path.exists();

        let effective_bot_qq = if !pub_cfg.bot_qq.is_empty() {
            pub_cfg.bot_qq.clone()
        } else {
            login.user_id.clone()
        };
        let lease_now = now_millis();
        let lease = self.presence_lease.read().clone();
        let expected_channel = derive_presence_channel_id(&cfg.gateway);
        let lease_valid = lease.can_rust_consume_channel(&expected_channel, lease_now);
        let lease_block_reason = lease.fail_closed_reason_for_channel(&expected_channel, lease_now);
        let presence_cfg = PublicPresenceConfig::from(&cfg);

        json!({
            "ok": true,
            "available": true,
            "engine": "rust",
            "version": AURABOT_RUST_ENGINE_VERSION,
            "crateVersion": agent_soul_aurabot::VERSION,
            "enabled": pub_cfg.enabled,
            "dryRun": pub_cfg.dry_run,
            "gateway": pub_cfg.gateway,
            "botQq": effective_bot_qq,
            "ownerQq": pub_cfg.owner_qq,
            "ownerName": pub_cfg.owner_name,
            "persona": pub_cfg.persona.current,
            "allowedGroupsCount": pub_cfg.allow.groups.len(),
            "activeSessions": active_sessions,
            "outboxDepth": outbox_depth,
            "wsState": ws_state.as_str(),
            "wsWorkerActive": worker_active,
            "mode": if worker_active { "direct-ws" } else { "standby" },
            "online": online,
            "presenceLease": {
                "channelId": lease.channel_id,
                "expectedChannelId": expected_channel,
                "owner": lease.effective_runtime(),
                "runtime": lease.effective_runtime(),
                "state": lease.state,
                "leaseEpoch": lease.lease_epoch,
                "expiresAtMs": lease.expires_at_ms,
                "active": lease.active,
                "validForRust": lease_valid,
                "blockReason": lease_block_reason,
            },
            "presenceConfig": presence_cfg,
            "login": {
                "loggedIn": login.logged_in,
                "userId": login.user_id,
                "nickname": login.nickname,
            },
            "snowluma": {
                "installed": sl_install.installed,
                "running": sl_running,
                "attached": sl_attached,
                "webuiPort": sl_port,
                "webuiReachable": sl_webui_reachable,
            },
            "snowlumaRunning": sl_running,
            "snowlumaAttached": sl_attached,
            "titleFilterStats": tf_stats,
            "usage": usage,
            "recentErrorCount": log_counts.error,
            "lastError": last_err,
            "logFile": log_file,
            "configPresent": config_present,
            "configPath": config_path_str,
            "dataDir": data_dir_str,
            "config": pub_cfg,
            "pathsConfigured": {
                "config": config_present,
                "db": self.db_path.exists(),
            },
            "paths": {
                "config": "aurabot/config.json",
                "db": "aurabot/aurabot.db",
            }
        })
    }

    /// 灵犀（Presence）对外零密钥、零本机绝对路径的公开只读状态快照（P0-05）。
    #[allow(dead_code)]
    pub fn public_presence_status(&self) -> Value {
        let cfg = self.api_state.config.read().clone();
        let presence_cfg = PublicPresenceConfig::from(&cfg);
        let online = self.ws_online.load(Ordering::Acquire);
        let worker_active = self.ws_worker_active.load(Ordering::Acquire);
        let ws_state = *self.ws_state.read();
        let lease_now = now_millis();
        let lease = self.presence_lease.read().clone();
        let expected_channel = derive_presence_channel_id(&cfg.gateway);
        json!({
            "ok": true,
            "brand": "presence",
            "engine": "rust",
            "version": AURABOT_RUST_ENGINE_VERSION,
            "enabled": presence_cfg.enabled,
            "dryRun": presence_cfg.dry_run,
            "online": online,
            "wsState": ws_state.as_str(),
            "mode": if worker_active { "direct-ws" } else { "standby" },
            "configAvailable": self.config_path.exists(),
            "dbAvailable": self.db_path.exists(),
            "presenceLease": {
                "channelId": lease.channel_id,
                "expectedChannelId": expected_channel,
                "owner": lease.effective_runtime(),
                "runtime": lease.effective_runtime(),
                "state": lease.state,
                "leaseEpoch": lease.lease_epoch,
                "expiresAtMs": lease.expires_at_ms,
                "active": lease.active,
                "validForRust": lease.can_rust_consume_channel(&expected_channel, lease_now),
                "blockReason": lease.fail_closed_reason_for_channel(&expected_channel, lease_now),
            },
            "presenceConfig": presence_cfg,
        })
    }

    /// 返回给 `/kernel/health` 嵌入的紧凑脱敏探针摘要。
    pub fn health_probe(&self) -> Value {
        let cfg = self.api_state.config.read().clone();
        let pub_cfg = cfg.to_public();
        let outbox_depth = self
            .api_state
            .storage
            .list_outbox()
            .map(|v| v.len())
            .unwrap_or(0);
        let online = self.ws_online.load(Ordering::Acquire);
        let worker_active = self.ws_worker_active.load(Ordering::Acquire);
        let ws_state = *self.ws_state.read();
        let lease_now = now_millis();
        let lease = self.presence_lease.read().clone();
        let expected_channel = derive_presence_channel_id(&cfg.gateway);

        json!({
            "engine": "rust",
            "version": AURABOT_RUST_ENGINE_VERSION,
            "crateVersion": agent_soul_aurabot::VERSION,
            "enabled": pub_cfg.enabled,
            "dryRun": pub_cfg.dry_run,
            "online": online,
            "wsState": ws_state.as_str(),
            "mode": if worker_active { "direct-ws" } else { "standby" },
            "outboxDepth": outbox_depth,
            "allowedGroupsCount": pub_cfg.allow.groups.len(),
            "gateway": pub_cfg.gateway,
            "presenceLease": {
                "channelId": lease.channel_id,
                "expectedChannelId": expected_channel,
                "owner": lease.effective_runtime(),
                "runtime": lease.effective_runtime(),
                "state": lease.state,
                "leaseEpoch": lease.lease_epoch,
                "expiresAtMs": lease.expires_at_ms,
                "active": lease.active,
                "validForRust": lease.can_rust_consume_channel(&expected_channel, lease_now),
                "blockReason": lease.fail_closed_reason_for_channel(&expected_channel, lease_now),
            },
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MetaHealthSignal {
    Healthy,
    Unhealthy,
    Neutral,
}

fn extract_positive_self_id(raw_val: &Value) -> Option<String> {
    match raw_val.get("self_id") {
        Some(Value::Number(n)) => n.as_u64().filter(|&v| v > 0).map(|v| v.to_string()),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if !trimmed.is_empty()
                && trimmed != "0"
                && trimmed.chars().all(|c| c.is_ascii_digit())
            {
                Some(trimmed.to_string())
            } else {
                None
            }
        }
        _ => None,
    }
}

fn evaluate_meta_health_signal(
    meta_event_type: &str,
    sub_type: Option<&str>,
    raw_val: &Value,
) -> MetaHealthSignal {
    let meta_type = meta_event_type.trim().to_ascii_lowercase();
    let status_online = raw_val.pointer("/status/online").and_then(Value::as_bool);
    let status_good = raw_val.pointer("/status/good").and_then(Value::as_bool);
    let has_valid_self_id = extract_positive_self_id(raw_val).is_some();

    match meta_type.as_str() {
        "heartbeat" => {
            if status_online == Some(false) || status_good == Some(false) {
                MetaHealthSignal::Unhealthy
            } else if status_online == Some(true) || status_good == Some(true) || has_valid_self_id
            {
                MetaHealthSignal::Healthy
            } else {
                MetaHealthSignal::Neutral
            }
        }
        "lifecycle" => {
            let sub = sub_type.unwrap_or("").trim().to_ascii_lowercase();
            if sub == "disable" {
                MetaHealthSignal::Unhealthy
            } else if sub == "connect" || sub == "enable" {
                if status_online == Some(false) || status_good == Some(false) {
                    MetaHealthSignal::Unhealthy
                } else if status_online == Some(true)
                    || status_good == Some(true)
                    || has_valid_self_id
                {
                    MetaHealthSignal::Healthy
                } else {
                    MetaHealthSignal::Neutral
                }
            } else {
                MetaHealthSignal::Neutral
            }
        }
        _ => MetaHealthSignal::Neutral,
    }
}

fn parse_ws_tcp_target(ws_url: &str) -> Option<(String, u16)> {
    let trimmed = ws_url.trim();
    let (rest, default_port) = if let Some(r) = trimmed.strip_prefix("ws://") {
        (r, 80u16)
    } else if let Some(r) = trimmed.strip_prefix("wss://") {
        (r, 443u16)
    } else {
        return None;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("").trim();
    if authority.is_empty() {
        return None;
    }
    let host_port = authority.rsplit_once('@').map(|(_, hp)| hp).unwrap_or(authority);
    if host_port.starts_with('[') {
        let end_bracket = host_port.find(']')?;
        let host = host_port.get(1..end_bracket)?;
        if host.is_empty() {
            return None;
        }
        let after = host_port.get(end_bracket + 1..)?;
        let port = if let Some(port_str) = after.strip_prefix(':') {
            port_str.parse::<u16>().ok()?
        } else if after.is_empty() {
            default_port
        } else {
            return None;
        };
        return Some((host.to_string(), port));
    }
    if let Some((host, port_str)) = host_port.rsplit_once(':') {
        if host.is_empty() {
            return None;
        }
        let port = port_str.parse::<u16>().ok()?;
        Some((host.to_string(), port))
    } else {
        Some((host_port.to_string(), default_port))
    }
}

async fn probe_ws_endpoint_tcp(ws_url: &str, timeout: Duration) -> Result<(), String> {
    let (host, port) =
        parse_ws_tcp_target(ws_url).ok_or_else(|| "invalid_ws_endpoint_url".to_string())?;
    match tokio::time::timeout(timeout, tokio::net::TcpStream::connect((host.as_str(), port))).await
    {
        Ok(Ok(_stream)) => Ok(()),
        Ok(Err(err)) => Err(format!("tcp_connect_failed:{err}")),
        Err(_) => Err("tcp_connect_timeout".to_string()),
    }
}

fn is_truthy_flag(v: Option<&str>) -> bool {
    matches!(
        v.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes" | "on")
    )
}

fn is_falsy_flag(v: Option<&str>) -> bool {
    matches!(
        v.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "false" | "no" | "off")
    )
}

#[cfg(windows)]
#[repr(C)]
struct WinSystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[cfg(windows)]
extern "system" {
    fn GetLocalTime(lp_system_time: *mut WinSystemTime);
}

fn current_local_hour() -> u8 {
    #[cfg(windows)]
    unsafe {
        let mut st = std::mem::zeroed::<WinSystemTime>();
        GetLocalTime(&mut st);
        return (st.hour as u8).min(23);
    }
    #[cfg(not(windows))]
    {
        use std::time::{SystemTime, UNIX_EPOCH};
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        (((secs / 3600) + 8) % 24) as u8
    }
}

#[cfg(test)]
mod presence_lease_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_ws_connect_guard_fail_closed_without_valid_rust_lease() {
        let now = 1_700_000_000_000u64;
        let cfg = AurabotConfig::from_json_str(
            &json!({
                "enabled": true,
                "gateway": "onebot",
                "onebot": { "wsUrl": "ws://127.0.0.1:3003/" }
            })
            .to_string(),
        )
        .expect("parse cfg");

        // 1. 未获取租约 → fail-closed
        let unacq = PresenceLeaseState::unacquired("qq_onebot");
        assert!(!AurabotRuntimeState::should_auto_connect_ws_with_lease(
            &cfg, None, None, &unacq, now
        ));

        // 2. Core 持有租约 → fail-closed，绝不抢连
        let core_lease = PresenceLeaseState::held_by_core("qq_onebot", 3, now + 60_000);
        assert!(!AurabotRuntimeState::should_auto_connect_ws_with_lease(
            &cfg,
            None,
            None,
            &core_lease,
            now
        ));

        // 3. 租约已过期 → fail-closed
        let expired = PresenceLeaseState::for_rust_connector("qq_onebot", 2, now);
        assert!(!AurabotRuntimeState::should_auto_connect_ws_with_lease(
            &cfg, None, None, &expired, now
        ));

        // 4. 租约通道不匹配 → 严格 fail-closed（防热切换沿用旧通道租约）
        let wrong_channel =
            PresenceLeaseState::for_rust_connector("webhook_other", 4, now + 30_000);
        assert!(!AurabotRuntimeState::should_auto_connect_ws_with_lease(
            &cfg,
            None,
            None,
            &wrong_channel,
            now
        ));

        // 5. Rust 持有通道匹配且有效未过期租约 → 允许连接
        let valid = PresenceLeaseState::for_rust_connector("qq_onebot", 4, now + 30_000);
        assert!(AurabotRuntimeState::should_auto_connect_ws_with_lease(
            &cfg, None, None, &valid, now
        ));

        // 6. 即便持有有效租约，AURABOT_NO_CONNECT=1 仍严格禁止连接
        assert!(!AurabotRuntimeState::should_auto_connect_ws_with_lease(
            &cfg,
            Some("1"),
            None,
            &valid,
            now
        ));
    }

    #[test]
    fn test_should_auto_start_snowluma_gate() {
        let mut cfg = AurabotConfig::default();
        cfg.enabled = true;
        cfg.gateway = "snowluma".to_string();
        cfg.snowluma.auto_start = true;
        assert!(AurabotRuntimeState::should_auto_start_snowluma(&cfg, None));
        assert!(!AurabotRuntimeState::should_auto_start_snowluma(
            &cfg,
            Some("1")
        ));

        cfg.snowluma.auto_start = false;
        assert!(!AurabotRuntimeState::should_auto_start_snowluma(&cfg, None));

        cfg.snowluma.auto_start = true;
        cfg.gateway = "onebot".to_string();
        assert!(!AurabotRuntimeState::should_auto_start_snowluma(&cfg, None));

        cfg.gateway = "snowluma".to_string();
        cfg.enabled = false;
        assert!(!AurabotRuntimeState::should_auto_start_snowluma(&cfg, None));
    }

    #[tokio::test]
    async fn test_inbound_frame_blocked_when_core_holds_lease_or_lease_expired() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "as-kernel-presence-lease-{}-{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).expect("mkdir tmp");

        // P0-01：即便磁盘存在遗留单租约文件，Rust 启动也严禁自行授租
        let legacy_lease_dir = dir.join("presence");
        fs::create_dir_all(&legacy_lease_dir).expect("mkdir presence");
        let future_ms = now_millis() + 120_000;
        let fake_file_lease = json!({
            "channelId": "qq_onebot",
            "owner": "rust_connector",
            "leaseEpoch": 99,
            "expiresAtMs": future_ms,
            "active": true
        });
        fs::write(
            legacy_lease_dir.join("lease.json"),
            fake_file_lease.to_string(),
        )
        .expect("write stale single lease file");

        let rt = AurabotRuntimeState::init(&dir);
        let now = now_millis();
        assert!(
            !rt.presence_lease_snapshot().can_rust_consume(now),
            "Rust startup must never self-grant from local single-lease file"
        );

        // Core 持有通道租约 → acquire 被拒且入站帧被阻断
        rt.set_presence_lease(PresenceLeaseState::held_by_core(
            "qq_onebot",
            5,
            now + 60_000,
        ));
        assert_eq!(
            rt.acquire_rust_presence_lease("qq_onebot", 6, 30_000, now),
            Err("lease_held_by_core")
        );

        let sample_frame = json!({
            "post_type": "message",
            "message_type": "private",
            "self_id": 10000001u64,
            "user_id": 10000002u64,
            "message_id": 9101,
            "sender": { "user_id": 10000002u64, "nickname": "tester" },
            "message": [{ "type": "text", "data": { "text": "hello" } }]
        })
        .to_string();

        rt.handle_ws_text_frame(&sample_frame).await;
        assert_eq!(rt.received_today.load(Ordering::Relaxed), 0);

        // 租约过期 → 同样 fail-closed 阻断入站帧
        rt.set_presence_lease(PresenceLeaseState::for_rust_connector(
            "qq_onebot",
            7,
            now.saturating_sub(1_000),
        ));
        rt.handle_ws_text_frame(&sample_frame).await;
        assert_eq!(rt.received_today.load(Ordering::Relaxed), 0);

        // P0-05：status_summary / public_presence_status / health_probe 全部 0 绝对路径泄露
        let summary = rt.status_summary();
        let pub_status = rt.public_presence_status();
        let health = rt.health_probe();
        let dir_str = dir.display().to_string();
        assert!(
            !summary.to_string().contains(&dir_str),
            "status_summary must contain ZERO absolute local paths"
        );
        assert!(
            !pub_status.to_string().contains(&dir_str),
            "public_presence_status must contain ZERO absolute local paths"
        );
        assert!(
            !health.to_string().contains(&dir_str),
            "health_probe must contain ZERO absolute local paths"
        );
        assert_eq!(
            summary.get("configPath").and_then(Value::as_str),
            Some("aurabot/config.json")
        );
        assert_eq!(
            summary.get("dataDir").and_then(Value::as_str),
            Some("aurabot")
        );
        assert!(summary
            .get("configPresent")
            .and_then(Value::as_bool)
            .is_some());
        assert_eq!(
            summary.pointer("/paths/config").and_then(Value::as_str),
            Some("aurabot/config.json")
        );
        assert_eq!(
            summary.pointer("/paths/db").and_then(Value::as_str),
            Some("aurabot/aurabot.db")
        );
        assert_eq!(
            summary
                .get("presenceLease")
                .and_then(|v| v.get("blockReason"))
                .and_then(Value::as_str),
            Some("lease_expired")
        );
        assert_eq!(
            summary
                .get("presenceConfig")
                .and_then(|v| v.get("brand"))
                .and_then(Value::as_str),
            Some("presence")
        );

        // P0-01：非单调递增 epoch 必须被拒（当前 epoch=7，传 7 或 6 均拒）
        assert_eq!(
            rt.acquire_rust_presence_lease("qq_onebot", 7, 30_000, now),
            Err("lease_epoch_not_monotonic")
        );
        assert_eq!(
            rt.acquire_rust_presence_lease("qq_onebot", 6, 30_000, now),
            Err("lease_epoch_not_monotonic")
        );

        // 单调递增获取 → 续期 → 释放（退回 fail-closed）
        let acquired = rt
            .acquire_rust_presence_lease("qq_onebot", 8, 30_000, now)
            .expect("acquire monotonic rust lease");
        assert!(acquired.can_rust_consume_channel("qq_onebot", now));
        let renewed = rt
            .renew_rust_presence_lease(8, 60_000, now + 5_000)
            .expect("renew rust lease");
        assert_eq!(renewed.expires_at_ms, now + 65_000);
        rt.release_presence_lease();
        assert!(!rt.presence_lease_snapshot().can_rust_consume(now + 5_000));
        assert_eq!(rt.public_presence_config().brand, "presence");

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_p0_03_owner_group_slash_commands_blocked_zero_disk_writes_while_dm_allowed() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "as-kernel-p0-03-slash-{}-{}",
            std::process::id(),
            nanos
        ));
        let ab_dir = dir.join("aurabot");
        fs::create_dir_all(&ab_dir).expect("mkdir ab");

        let seed_cfg = json!({
            "enabled": true,
            "dryRun": true,
            "gateway": "onebot",
            "botQq": "10000001",
            "ownerQq": "10000002",
            "allow": { "groups": ["90000001"], "private": ["10000002"] },
            "persona": { "current": "default" }
        });
        fs::write(ab_dir.join("config.json"), seed_cfg.to_string()).expect("write cfg");

        let rt = AurabotRuntimeState::init(&dir);

        // 1. 主人在群聊发送 /off 与 /remember → 必须硬拒且 0 配置修改、0 memories.json 写入
        for (mid, text) in [(7001i64, "/off"), (7002i64, "/remember 群里越权记忆")] {
            let grp_ev = json!({
                "post_type": "message",
                "message_type": "group",
                "self_id": 10000001u64,
                "group_id": 90000001u64,
                "user_id": 10000002u64,
                "message_id": mid,
                "sender": { "user_id": 10000002u64, "nickname": "owner" },
                "message": [{ "type": "text", "data": { "text": text } }]
            })
            .to_string();
            rt.handle_ws_text_frame(&grp_ev).await;
        }
        assert!(
            rt.api_state.config.read().enabled,
            "owner group /off must NOT mutate global enabled config"
        );
        assert!(
            !ab_dir.join("memories.json").exists(),
            "owner group /remember must NOT write memories.json"
        );

        // 2. 主人私聊发送 /remember 与 /off → 正常放行并落盘
        for (mid, text) in [(7003i64, "/remember 私聊合法记忆"), (7004i64, "/off")] {
            let dm_ev = json!({
                "post_type": "message",
                "message_type": "private",
                "self_id": 10000001u64,
                "user_id": 10000002u64,
                "message_id": mid,
                "sender": { "user_id": 10000002u64, "nickname": "owner" },
                "message": [{ "type": "text", "data": { "text": text } }]
            })
            .to_string();
            rt.handle_ws_text_frame(&dm_ev).await;
        }
        assert!(
            !rt.api_state.config.read().enabled,
            "owner private /off must mutate enabled config"
        );
        let mem_raw = fs::read_to_string(ab_dir.join("memories.json")).expect("memories written");
        assert!(mem_raw.contains("私聊合法记忆"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_p0_01_core_lease_authority_http_acquire_renew_release_and_conflict() {
        use axum::routing::post;
        use axum::{Json, Router};

        let conflict_mode = Arc::new(AtomicBool::new(false));
        let conflict_c = conflict_mode.clone();
        let last_acquire_tc = Arc::new(SyncMutex::new(None::<bool>));
        let last_acquire_tc_c = last_acquire_tc.clone();
        let last_renew_tc = Arc::new(SyncMutex::new(None::<bool>));
        let last_renew_tc_c = last_renew_tc.clone();

        let app = Router::new()
            .route(
                "/api/presence/leases/acquire",
                post(move |Json(body): Json<Value>| {
                    let conflict_c = conflict_c.clone();
                    let last_acquire_tc_c = last_acquire_tc_c.clone();
                    async move {
                        *last_acquire_tc_c.lock() =
                            body.get("transportConnected").and_then(Value::as_bool);
                        let ch = body
                            .get("channelId")
                            .and_then(Value::as_str)
                            .unwrap_or("qq_onebot")
                            .to_string();
                        let inst = body
                            .get("instanceId")
                            .and_then(Value::as_str)
                            .unwrap_or("inst")
                            .to_string();
                        let now = now_millis();
                        if conflict_c.load(Ordering::Acquire) {
                            return (
                                http::StatusCode::CONFLICT,
                                Json(json!({
                                    "ok": false,
                                    "code": "CHANNEL_LEASE_CONFLICT",
                                    "activeLease": {
                                        "channelId": ch,
                                        "state": "active",
                                        "runtime": "core_direct_ws",
                                        "instanceId": "core-1",
                                        "leaseEpoch": 12,
                                        "expiresAtMs": now + 30_000
                                    }
                                })),
                            );
                        }
                        (
                            http::StatusCode::OK,
                            Json(json!({
                                "ok": true,
                                "leaseEpoch": 11,
                                "leaseHandle": "mock-handle-001",
                                "lease": {
                                    "channelId": ch,
                                    "state": "active",
                                    "runtime": "rust_connector",
                                    "instanceId": inst,
                                    "configVersion": 1,
                                    "leaseEpoch": 11,
                                    "expiresAtMs": now + 30_000
                                }
                            })),
                        )
                    }
                }),
            )
            .route(
                "/api/presence/leases/renew",
                post(move |Json(body): Json<Value>| {
                    let last_renew_tc_c = last_renew_tc_c.clone();
                    async move {
                        *last_renew_tc_c.lock() =
                            body.get("transportConnected").and_then(Value::as_bool);
                        let ch = body
                            .get("channelId")
                            .and_then(Value::as_str)
                            .unwrap_or("qq_onebot")
                            .to_string();
                        let now = now_millis();
                        (
                            http::StatusCode::OK,
                            Json(json!({
                                "ok": true,
                                "leaseEpoch": 11,
                                "lease": {
                                    "channelId": ch,
                                    "state": "active",
                                    "runtime": "rust_connector",
                                    "leaseEpoch": 11,
                                    "expiresAtMs": now + 45_000
                                }
                            })),
                        )
                    }
                }),
            )
            .route(
                "/api/presence/leases/release",
                post(|| async {
                    (
                        http::StatusCode::OK,
                        Json(json!({ "ok": true, "released": true })),
                    )
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock core");
        let port = listener.local_addr().unwrap().port();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "as-kernel-core-lease-http-{}-{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).expect("mkdir tmp");

        let core_url = format!("http://127.0.0.1:{port}");
        let rt = AurabotRuntimeState::init_with_core_url(&dir, Some(&core_url));

        // 1. 从 Core 申请租约成功，且实时上报 transportConnected=false
        let granted = rt
            .acquire_lease_from_core("qq_onebot", 30_000)
            .await
            .expect("core lease acquire");
        assert_eq!(granted.lease_epoch, 11);
        assert!(granted.can_rust_consume_channel("qq_onebot", now_millis()));
        assert_eq!(*last_acquire_tc.lock(), Some(false));

        // 2. ws_online 切为 true 后续约，实时上报 transportConnected=true
        rt.ws_online.store(true, Ordering::Release);
        let renewed = rt
            .renew_lease_with_core(45_000)
            .await
            .expect("core lease renew");
        assert!(renewed.expires_at_ms > granted.expires_at_ms);
        assert_eq!(*last_renew_tc.lock(), Some(true));

        // 3. 释放成功 → fail-closed
        rt.release_lease_with_core().await;
        assert!(!rt.presence_lease_snapshot().can_rust_consume(now_millis()));

        // 4. Core 返回 409 CHANNEL_LEASE_CONFLICT → 同步为 core_direct_ws 且严格拒绝
        conflict_mode.store(true, Ordering::Release);
        let conflict_err = rt
            .acquire_lease_from_core("qq_onebot", 30_000)
            .await
            .expect_err("expected 409 conflict");
        assert_eq!(conflict_err, "CHANNEL_LEASE_CONFLICT");
        assert_eq!(
            rt.presence_lease_snapshot().effective_runtime(),
            "core_direct_ws"
        );
        assert!(!rt.presence_lease_snapshot().can_rust_consume(now_millis()));

        srv.abort();
        let _ = fs::remove_dir_all(&dir);
    }

    fn test_sha1(data: &[u8]) -> [u8; 20] {
        let mut h: [u32; 5] = [
            0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0,
        ];
        let bit_len = (data.len() as u64).wrapping_mul(8);
        let mut msg = data.to_vec();
        msg.push(0x80);
        while (msg.len() % 64) != 56 {
            msg.push(0);
        }
        msg.extend_from_slice(&bit_len.to_be_bytes());

        for chunk in msg.chunks_exact(64) {
            let mut w = [0u32; 80];
            for i in 0..16 {
                w[i] = u32::from_be_bytes([
                    chunk[i * 4],
                    chunk[i * 4 + 1],
                    chunk[i * 4 + 2],
                    chunk[i * 4 + 3],
                ]);
            }
            for i in 16..80 {
                w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
            }
            let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
            for (i, &wi) in w.iter().enumerate() {
                let (f, k) = match i {
                    0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                    20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                    40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                    _ => (b ^ c ^ d, 0xCA62C1D6u32),
                };
                let temp = a
                    .rotate_left(5)
                    .wrapping_add(f)
                    .wrapping_add(e)
                    .wrapping_add(k)
                    .wrapping_add(wi);
                e = d;
                d = c;
                c = b.rotate_left(30);
                b = a;
                a = temp;
            }
            h[0] = h[0].wrapping_add(a);
            h[1] = h[1].wrapping_add(b);
            h[2] = h[2].wrapping_add(c);
            h[3] = h[3].wrapping_add(d);
            h[4] = h[4].wrapping_add(e);
        }
        let mut out = [0u8; 20];
        for (i, word) in h.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn test_b64_encode(input: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
        for chunk in input.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
            let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
            let n = (b0 << 16) | (b1 << 8) | b2;
            out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
            if chunk.len() > 1 {
                out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
            } else {
                out.push('=');
            }
            if chunk.len() > 2 {
                out.push(TABLE[(n & 0x3F) as usize] as char);
            } else {
                out.push('=');
            }
        }
        out
    }

    fn encode_server_ws_text_frame(text: &str) -> Vec<u8> {
        let payload = text.as_bytes();
        let mut frame = Vec::with_capacity(payload.len() + 10);
        frame.push(0x81); // FIN + Text opcode
        if payload.len() < 126 {
            frame.push(payload.len() as u8);
        } else if payload.len() <= u16::MAX as usize {
            frame.push(126);
            frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        } else {
            frame.push(127);
            frame.extend_from_slice(&(payload.len() as u64).to_be_bytes());
        }
        frame.extend_from_slice(payload);
        frame
    }

    #[test]
    fn test_f06_and_f19_pure_helpers() {
        assert_eq!(
            evaluate_meta_health_signal(
                "heartbeat",
                None,
                &json!({"post_type": "meta_event", "meta_event_type": "heartbeat", "status": {"online": true, "good": true}})
            ),
            MetaHealthSignal::Healthy
        );
        assert_eq!(
            evaluate_meta_health_signal(
                "heartbeat",
                None,
                &json!({"post_type": "meta_event", "meta_event_type": "heartbeat", "status": {"online": false, "good": true}})
            ),
            MetaHealthSignal::Unhealthy
        );
        assert_eq!(
            evaluate_meta_health_signal(
                "heartbeat",
                None,
                &json!({"post_type": "meta_event", "meta_event_type": "heartbeat"})
            ),
            MetaHealthSignal::Neutral
        );
        assert_eq!(
            evaluate_meta_health_signal(
                "lifecycle",
                Some("connect"),
                &json!({"post_type": "meta_event", "meta_event_type": "lifecycle", "sub_type": "connect", "self_id": 10001u64})
            ),
            MetaHealthSignal::Healthy
        );
        assert_eq!(
            evaluate_meta_health_signal(
                "lifecycle",
                Some("disable"),
                &json!({"post_type": "meta_event", "meta_event_type": "lifecycle", "sub_type": "disable"})
            ),
            MetaHealthSignal::Unhealthy
        );

        assert_eq!(
            parse_ws_tcp_target("ws://127.0.0.1:3003/"),
            Some(("127.0.0.1".to_string(), 3003))
        );
        assert_eq!(
            parse_ws_tcp_target("wss://example.com/onebot?token=abc"),
            Some(("example.com".to_string(), 443))
        );
        assert_eq!(
            parse_ws_tcp_target("ws://[::1]:3004/ws"),
            Some(("::1".to_string(), 3004))
        );
        assert_eq!(parse_ws_tcp_target("http://127.0.0.1:3003/"), None);
    }

    #[tokio::test]
    async fn test_f06_initial_login_fail_recovered_by_meta_heartbeat_and_reprobe() {
        use axum::routing::post;
        use axum::{Json, Router};

        let renew_tc_history = Arc::new(SyncMutex::new(Vec::<bool>::new()));
        let renew_tc_c = renew_tc_history.clone();

        let core_app = Router::new()
            .route(
                "/api/presence/leases/acquire",
                post(|Json(body): Json<Value>| async move {
                    let ch = body
                        .get("channelId")
                        .and_then(Value::as_str)
                        .unwrap_or("qq_onebot")
                        .to_string();
                    let inst = body
                        .get("instanceId")
                        .and_then(Value::as_str)
                        .unwrap_or("inst")
                        .to_string();
                    let now = now_millis();
                    (
                        http::StatusCode::OK,
                        Json(json!({
                            "ok": true,
                            "leaseEpoch": 1,
                            "leaseHandle": "f06-handle-1",
                            "lease": {
                                "channelId": ch,
                                "state": "active",
                                "runtime": "rust_connector",
                                "instanceId": inst,
                                "configVersion": 1,
                                "leaseEpoch": 1,
                                "expiresAtMs": now + 30_000
                            }
                        })),
                    )
                }),
            )
            .route(
                "/api/presence/leases/renew",
                post(move |Json(body): Json<Value>| {
                    let renew_tc_c = renew_tc_c.clone();
                    async move {
                        if let Some(tc) = body.get("transportConnected").and_then(Value::as_bool) {
                            renew_tc_c.lock().push(tc);
                        }
                        let ch = body
                            .get("channelId")
                            .and_then(Value::as_str)
                            .unwrap_or("qq_onebot")
                            .to_string();
                        let now = now_millis();
                        (
                            http::StatusCode::OK,
                            Json(json!({
                                "ok": true,
                                "leaseEpoch": 1,
                                "lease": {
                                    "channelId": ch,
                                    "state": "active",
                                    "runtime": "rust_connector",
                                    "leaseEpoch": 1,
                                    "expiresAtMs": now + 30_000
                                }
                            })),
                        )
                    }
                }),
            )
            .route(
                "/api/presence/leases/release",
                post(|| async { (http::StatusCode::OK, Json(json!({ "ok": true }))) }),
            );

        let core_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock core");
        let core_port = core_listener.local_addr().unwrap().port();
        let core_srv = tokio::spawn(async move {
            let _ = axum::serve(core_listener, core_app).await;
        });

        let ob_ready = Arc::new(AtomicBool::new(false));
        let ob_ready_c = ob_ready.clone();
        let ob_app = Router::new().route(
            "/get_login_info",
            post(move || {
                let ob_ready_c = ob_ready_c.clone();
                async move {
                    if !ob_ready_c.load(Ordering::Acquire) {
                        return (
                            http::StatusCode::SERVICE_UNAVAILABLE,
                            Json(json!({ "status": "failed", "retcode": 503 })),
                        );
                    }
                    (
                        http::StatusCode::OK,
                        Json(json!({
                            "status": "ok",
                            "retcode": 0,
                            "data": { "user_id": 10001u64, "nickname": "MockBot" }
                        })),
                    )
                }
            }),
        );
        let ob_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock onebot");
        let ob_port = ob_listener.local_addr().unwrap().port();
        let ob_srv = tokio::spawn(async move {
            let _ = axum::serve(ob_listener, ob_app).await;
        });

        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "as-kernel-f06-recover-{}-{}",
            std::process::id(),
            nanos
        ));
        let ab_dir = dir.join("aurabot");
        fs::create_dir_all(&ab_dir).expect("mkdir ab");
        fs::write(
            ab_dir.join("config.json"),
            json!({
                "enabled": true,
                "gateway": "onebot",
                "onebot": {
                    "httpUrl": format!("http://127.0.0.1:{ob_port}"),
                    "wsUrl": "ws://127.0.0.1:3003/"
                }
            })
            .to_string(),
        )
        .expect("write cfg");

        let core_url = format!("http://127.0.0.1:{core_port}");
        let rt = AurabotRuntimeState::init_with_core_url(&dir, Some(&core_url));
        rt.acquire_lease_from_core("qq_onebot", 30_000)
            .await
            .expect("acquire lease");

        // 模拟 WS 已建连，但首次 get_login_info 遇到 OneBot HTTP 503 失败
        let conn_epoch = rt.ws_conn_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        *rt.ws_state.write() = WsState::Connected;
        assert!(!rt
            .probe_login_info_and_update(Some(conn_epoch), "qq_onebot", "ws://127.0.0.1:3003", true)
            .await);
        assert!(!rt.ws_online.load(Ordering::Acquire));

        // 1) 空心跳或 online=false 绝不能假绿
        rt.handle_ws_text_frame(
            &json!({ "post_type": "meta_event", "meta_event_type": "heartbeat" }).to_string(),
        )
        .await;
        assert!(!rt.ws_online.load(Ordering::Acquire));

        // 2) 收到合法 Meta 心跳（status.online == true）→ 立即恢复 ws_online=true 并向 Core 上报 transportConnected=true
        rt.handle_ws_text_frame(
            &json!({
                "post_type": "meta_event",
                "meta_event_type": "heartbeat",
                "self_id": 10001u64,
                "status": { "online": true, "good": true },
                "interval": 5000
            })
            .to_string(),
        )
        .await;
        assert!(rt.ws_online.load(Ordering::Acquire));
        assert_eq!(rt.login_info.read().user_id, "10001");

        let mut reported_true = false;
        for _ in 0..30 {
            if renew_tc_history.lock().contains(&true) {
                reported_true = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            reported_true,
            "Meta heartbeat must immediately report transportConnected=true to Core"
        );

        // 3) 心跳明确报 status.online=false → 立即转 false 并上报 transportConnected=false
        rt.handle_ws_text_frame(
            &json!({
                "post_type": "meta_event",
                "meta_event_type": "heartbeat",
                "self_id": 10001u64,
                "status": { "online": false, "good": false },
                "interval": 5000
            })
            .to_string(),
        )
        .await;
        assert!(!rt.ws_online.load(Ordering::Acquire));
        let mut reported_false = false;
        for _ in 0..30 {
            if renew_tc_history.lock().last() == Some(&false) {
                reported_false = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            reported_false,
            "Unhealthy heartbeat must report transportConnected=false to Core"
        );

        // 4) 周期 get_login_info 重探成功后同样恢复 ws_online=true 并上报 transportConnected=true
        ob_ready.store(true, Ordering::Release);
        assert!(rt
            .probe_login_info_and_update(Some(conn_epoch), "qq_onebot", "ws://127.0.0.1:3003", false)
            .await);
        assert!(rt.ws_online.load(Ordering::Acquire));
        let mut recovered_by_reprobe = false;
        for _ in 0..30 {
            if renew_tc_history.lock().last() == Some(&true) {
                recovered_by_reprobe = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            recovered_by_reprobe,
            "Periodic get_login_info reprobe must recover ws_online and report transportConnected=true"
        );

        // 5) 断连后旧 conn_epoch 迟到重探结果绝不能假绿
        rt.ws_conn_epoch.fetch_add(1, Ordering::AcqRel);
        rt.ws_online.store(false, Ordering::Release);
        *rt.ws_state.write() = WsState::Disconnected;
        assert!(!rt
            .probe_login_info_and_update(Some(conn_epoch), "qq_onebot", "ws://127.0.0.1:3003", false)
            .await);
        assert!(!rt.ws_online.load(Ordering::Acquire));

        core_srv.abort();
        ob_srv.abort();
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_f06_ws_live_heartbeat_recovery_and_disconnect_turns_false() {
        use axum::routing::post;
        use axum::{Json, Router};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let renew_tc_history = Arc::new(SyncMutex::new(Vec::<bool>::new()));
        let renew_tc_c = renew_tc_history.clone();

        let core_app = Router::new()
            .route(
                "/api/presence/leases/acquire",
                post(|Json(body): Json<Value>| async move {
                    let ch = body
                        .get("channelId")
                        .and_then(Value::as_str)
                        .unwrap_or("qq_onebot")
                        .to_string();
                    let inst = body
                        .get("instanceId")
                        .and_then(Value::as_str)
                        .unwrap_or("inst")
                        .to_string();
                    let now = now_millis();
                    (
                        http::StatusCode::OK,
                        Json(json!({
                            "ok": true,
                            "leaseEpoch": 1,
                            "leaseHandle": "live-ws-handle",
                            "lease": {
                                "channelId": ch,
                                "state": "active",
                                "runtime": "rust_connector",
                                "instanceId": inst,
                                "configVersion": 1,
                                "leaseEpoch": 1,
                                "expiresAtMs": now + 30_000
                            }
                        })),
                    )
                }),
            )
            .route(
                "/api/presence/leases/renew",
                post(move |Json(body): Json<Value>| {
                    let renew_tc_c = renew_tc_c.clone();
                    async move {
                        if let Some(tc) = body.get("transportConnected").and_then(Value::as_bool) {
                            renew_tc_c.lock().push(tc);
                        }
                        let ch = body
                            .get("channelId")
                            .and_then(Value::as_str)
                            .unwrap_or("qq_onebot")
                            .to_string();
                        let now = now_millis();
                        (
                            http::StatusCode::OK,
                            Json(json!({
                                "ok": true,
                                "leaseEpoch": 1,
                                "lease": {
                                    "channelId": ch,
                                    "state": "active",
                                    "runtime": "rust_connector",
                                    "leaseEpoch": 1,
                                    "expiresAtMs": now + 30_000
                                }
                            })),
                        )
                    }
                }),
            )
            .route(
                "/api/presence/leases/release",
                post(|| async { (http::StatusCode::OK, Json(json!({ "ok": true }))) }),
            );

        let core_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock core");
        let core_port = core_listener.local_addr().unwrap().port();
        let core_srv = tokio::spawn(async move {
            let _ = axum::serve(core_listener, core_app).await;
        });

        // 找一个确定关闭的本地端口作为不可用 OneBot HTTP，模拟建连瞬间 get_login_info() 失败
        let dead_http_port = {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind temp");
            l.local_addr().unwrap().port()
        };

        // 搭建真实 RFC 6455 Mock WS 服务端：接受预探连接与正式 WS 升级，推送心跳，等待指令后断开
        let ws_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock ws");
        let ws_port = ws_listener.local_addr().unwrap().port();
        let (close_ws_tx, mut close_ws_rx) = watch::channel(false);

        let ws_srv = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = ws_listener.accept().await else {
                    break;
                };
                let mut buf = [0u8; 4096];
                let n = match tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buf))
                    .await
                {
                    Ok(Ok(n)) if n > 0 => n,
                    _ => continue, // TCP 预探连接直接 EOF，忽略继续等正式 WS 握手
                };
                let req = String::from_utf8_lossy(&buf[..n]);
                let ws_key = req.lines().find_map(|line| {
                    let (k, v) = line.split_once(':')?;
                    if k.trim().eq_ignore_ascii_case("sec-websocket-key") {
                        Some(v.trim().to_string())
                    } else {
                        None
                    }
                });
                let Some(key) = ws_key else {
                    continue;
                };
                let accept_raw = format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
                let accept = test_b64_encode(&test_sha1(accept_raw.as_bytes()));
                let resp = format!(
                    "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
                );
                if stream.write_all(resp.as_bytes()).await.is_err() {
                    break;
                }
                // 发送合法 OneBot Meta 心跳帧
                let hb = json!({
                    "post_type": "meta_event",
                    "meta_event_type": "heartbeat",
                    "self_id": 10002u64,
                    "status": { "online": true, "good": true },
                    "interval": 5000
                })
                .to_string();
                let frame = encode_server_ws_text_frame(&hb);
                if stream.write_all(&frame).await.is_err() {
                    break;
                }
                // 等测试主协程通知断连
                while !*close_ws_rx.borrow() {
                    if close_ws_rx.changed().await.is_err() {
                        break;
                    }
                }
                // 主动发 Close 帧并关闭 TCP 模拟 WS 断开
                let _ = stream.write_all(&[0x88, 0x02, 0x03, 0xE8]).await;
                let _ = stream.shutdown().await;
                break;
            }
        });

        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "as-kernel-f06-live-ws-{}-{}",
            std::process::id(),
            nanos
        ));
        let ab_dir = dir.join("aurabot");
        fs::create_dir_all(&ab_dir).expect("mkdir ab");
        fs::write(
            ab_dir.join("config.json"),
            json!({
                "enabled": true,
                "gateway": "onebot",
                "onebot": {
                    "httpUrl": format!("http://127.0.0.1:{dead_http_port}"),
                    "wsUrl": format!("ws://127.0.0.1:{ws_port}/"),
                    "timeoutMs": 1000
                }
            })
            .to_string(),
        )
        .expect("write cfg");

        let core_url = format!("http://127.0.0.1:{core_port}");
        let rt = AurabotRuntimeState::init_with_core_url(&dir, Some(&core_url));
        let (sd_tx, sd_rx) = watch::channel(false);
        let _ = rt.spawn_ws_worker_if_enabled(sd_rx);

        // 1) 等待 WS 连上并通过 Meta 心跳自愈：ws_online == true 且 Core 收到 transportConnected == true
        let mut online_and_reported = false;
        for _ in 0..80 {
            if rt.ws_online.load(Ordering::Acquire) && renew_tc_history.lock().contains(&true) {
                online_and_reported = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            online_and_reported,
            "Expected live WS to recover ws_online=true via Meta heartbeat after get_login_info failure"
        );

        // 2) 主动断开 WS → ws_online 必须立刻转 false，且 Core 立即收到 transportConnected == false
        let _ = close_ws_tx.send(true);
        let mut offline_and_reported = false;
        for _ in 0..80 {
            if !rt.ws_online.load(Ordering::Acquire)
                && renew_tc_history.lock().last() == Some(&false)
            {
                offline_and_reported = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            offline_and_reported,
            "Expected WS disconnect to immediately flip ws_online=false and report transportConnected=false to Core; history={:?}",
            *renew_tc_history.lock()
        );

        let _ = sd_tx.send(true);
        tokio::time::sleep(Duration::from_millis(100)).await;
        ws_srv.abort();
        core_srv.abort();
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_f19_unreachable_ws_no_lease_churn_and_renew_failure_notifies_release() {
        use axum::routing::post;
        use axum::{Json, Router};

        let acquire_count = Arc::new(AtomicU64::new(0));
        let acquire_c = acquire_count.clone();
        let renew_count = Arc::new(AtomicU64::new(0));
        let renew_c = renew_count.clone();
        let release_count = Arc::new(AtomicU64::new(0));
        let release_c = release_count.clone();
        let fail_renew = Arc::new(AtomicBool::new(false));
        let fail_renew_c = fail_renew.clone();

        let core_app = Router::new()
            .route(
                "/api/presence/leases/acquire",
                post(move |Json(body): Json<Value>| {
                    let acquire_c = acquire_c.clone();
                    async move {
                        let epoch = acquire_c.fetch_add(1, Ordering::AcqRel) + 1;
                        let ch = body
                            .get("channelId")
                            .and_then(Value::as_str)
                            .unwrap_or("qq_onebot")
                            .to_string();
                        let inst = body
                            .get("instanceId")
                            .and_then(Value::as_str)
                            .unwrap_or("inst")
                            .to_string();
                        let now = now_millis();
                        (
                            http::StatusCode::OK,
                            Json(json!({
                                "ok": true,
                                "leaseEpoch": epoch,
                                "leaseHandle": format!("f19-handle-{epoch}"),
                                "lease": {
                                    "channelId": ch,
                                    "state": "active",
                                    "runtime": "rust_connector",
                                    "instanceId": inst,
                                    "configVersion": 1,
                                    "leaseEpoch": epoch,
                                    "expiresAtMs": now + 30_000
                                }
                            })),
                        )
                    }
                }),
            )
            .route(
                "/api/presence/leases/renew",
                post(move |Json(body): Json<Value>| {
                    let renew_c = renew_c.clone();
                    let fail_renew_c = fail_renew_c.clone();
                    async move {
                        renew_c.fetch_add(1, Ordering::AcqRel);
                        if fail_renew_c.load(Ordering::Acquire) {
                            return (
                                http::StatusCode::SERVICE_UNAVAILABLE,
                                Json(json!({
                                    "ok": false,
                                    "code": "LEASE_LOCK_FAILED"
                                })),
                            );
                        }
                        let ch = body
                            .get("channelId")
                            .and_then(Value::as_str)
                            .unwrap_or("qq_onebot")
                            .to_string();
                        let now = now_millis();
                        (
                            http::StatusCode::OK,
                            Json(json!({
                                "ok": true,
                                "leaseEpoch": 1,
                                "lease": {
                                    "channelId": ch,
                                    "state": "active",
                                    "runtime": "rust_connector",
                                    "leaseEpoch": 1,
                                    "expiresAtMs": now + 30_000
                                }
                            })),
                        )
                    }
                }),
            )
            .route(
                "/api/presence/leases/release",
                post(move || {
                    let release_c = release_c.clone();
                    async move {
                        release_c.fetch_add(1, Ordering::AcqRel);
                        (http::StatusCode::OK, Json(json!({ "ok": true })))
                    }
                }),
            );

        let core_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock core");
        let core_port = core_listener.local_addr().unwrap().port();
        let core_srv = tokio::spawn(async move {
            let _ = axum::serve(core_listener, core_app).await;
        });

        // 1) 未监听端口的 WS：监督循环严禁向 Core 申请占位租约，leaseEpoch 0 次递增
        let dead_ws_port = {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind dead ws port");
            l.local_addr().unwrap().port()
        };

        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "as-kernel-f19-lease-{}-{}",
            std::process::id(),
            nanos
        ));
        let ab_dir = dir.join("aurabot");
        fs::create_dir_all(&ab_dir).expect("mkdir ab");
        fs::write(
            ab_dir.join("config.json"),
            json!({
                "enabled": true,
                "gateway": "onebot",
                "onebot": {
                    "wsUrl": format!("ws://127.0.0.1:{dead_ws_port}/")
                }
            })
            .to_string(),
        )
        .expect("write cfg");

        let core_url = format!("http://127.0.0.1:{core_port}");
        let rt = AurabotRuntimeState::init_with_core_url(&dir, Some(&core_url));
        let (sd_tx, sd_rx) = watch::channel(false);
        let _ = rt.spawn_ws_worker_if_enabled(sd_rx);

        tokio::time::sleep(Duration::from_millis(800)).await;
        assert_eq!(
            acquire_count.load(Ordering::Acquire),
            0,
            "Unreachable WS endpoint must NOT acquire Core lease or churn leaseEpoch"
        );
        let _ = sd_tx.send(true);
        tokio::time::sleep(Duration::from_millis(100)).await;

        // 2) 续约遇到持续 5xx 失败：快速重试 1 次（共 2 次）后，本地清租前必须通知 Core /release
        let granted = rt
            .acquire_lease_from_core("qq_onebot", 30_000)
            .await
            .expect("acquire lease");
        assert_eq!(granted.lease_epoch, 1);

        fail_renew.store(true, Ordering::Release);
        let renew_err = rt
            .renew_lease_with_core(30_000)
            .await
            .expect_err("renew should fail after retry");
        assert!(renew_err.contains("LEASE_LOCK_FAILED"));
        assert_eq!(
            renew_count.load(Ordering::Acquire),
            2,
            "Transient renew failure should retry once before giving up"
        );
        assert_eq!(
            release_count.load(Ordering::Acquire),
            1,
            "Local lease revocation after renew failure must notify Core /release"
        );
        assert!(
            !rt.presence_lease_snapshot().can_rust_consume(now_millis()),
            "Local lease must be revoked (fail-closed) after renew failure"
        );

        core_srv.abort();
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_core_lease_acquire_and_renew_preserve_instance_id_when_public_view_omits_it() {
        use axum::routing::post;
        use axum::{Json, Router};

        let acquire_calls = Arc::new(AtomicU64::new(0));
        let acq_c = acquire_calls.clone();

        let app = Router::new()
            .route(
                "/api/presence/leases/acquire",
                post(move |Json(body): Json<Value>| {
                    let acq_c = acq_c.clone();
                    async move {
                        let ch = body
                            .get("channelId")
                            .and_then(Value::as_str)
                            .unwrap_or("qq_onebot")
                            .to_string();
                        let call_no = acq_c.fetch_add(1, Ordering::AcqRel);
                        let reacquired = call_no > 0;
                        // 严格模拟 Node Core `toPublicLeaseView`：公开 lease 对象绝不含 instanceId！
                        (
                            http::StatusCode::OK,
                            Json(json!({
                                "ok": true,
                                "reacquired": reacquired,
                                "leaseEpoch": 25,
                                "leaseHandle": if reacquired { "handle-reacquired-25" } else { "handle-initial-25" },
                                "lease": {
                                    "channelId": ch,
                                    "runtime": "rust_connector",
                                    "owner": "rust_connector",
                                    "state": "active",
                                    "active": true,
                                    "configVersion": 1,
                                    "leaseEpoch": 25,
                                    "expiresAtMs": now_millis() + 30_000
                                }
                            })),
                        )
                    }
                }),
            )
            .route(
                "/api/presence/leases/renew",
                post(move |Json(body): Json<Value>| async move {
                    let ch = body
                        .get("channelId")
                        .and_then(Value::as_str)
                        .unwrap_or("qq_onebot")
                        .to_string();
                    let inst = body
                        .get("instanceId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    assert!(!inst.is_empty(), "renew request must include non-empty instanceId");
                    // 同样不含 instanceId
                    (
                        http::StatusCode::OK,
                        Json(json!({
                            "ok": true,
                            "leaseEpoch": 25,
                            "lease": {
                                "channelId": ch,
                                "runtime": "rust_connector",
                                "owner": "rust_connector",
                                "state": "active",
                                "active": true,
                                "configVersion": 1,
                                "leaseEpoch": 25,
                                "expiresAtMs": now_millis() + 45_000
                            }
                        })),
                    )
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock core");
        let port = listener.local_addr().unwrap().port();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dir = std::env::temp_dir().join(format!(
            "as-kernel-lease-inst-preserve-{}-{}",
            std::process::id(),
            now_millis()
        ));
        fs::create_dir_all(&dir).expect("mkdir tmp");
        let core_url = format!("http://127.0.0.1:{port}");
        let rt = AurabotRuntimeState::init_with_core_url(&dir, Some(&core_url));

        // 1. 首次 acquire：即使 Core lease 公开视图不含 instanceId，也必须补回 rt.instance_id
        let granted = rt
            .acquire_lease_from_core("qq_onebot", 30_000)
            .await
            .expect("initial acquire");
        assert_eq!(granted.instance_id, rt.instance_id);
        assert_eq!(rt.presence_lease_snapshot().instance_id, rt.instance_id);
        assert_eq!(granted.lease_handle.as_deref(), Some("handle-initial-25"));

        // 2. renew：回包不含 instanceId，必须持续保底保留 rt.instance_id 与 lease_handle
        let renewed = rt
            .renew_lease_with_core(45_000)
            .await
            .expect("renew lease");
        assert_eq!(renewed.instance_id, rt.instance_id);
        assert_eq!(rt.presence_lease_snapshot().instance_id, rt.instance_id);
        assert_eq!(renewed.lease_handle.as_deref(), Some("handle-initial-25"));

        // 3. 同实例 reacquire（相同 epoch=25 + reacquired=true）：因 instance_id 保留不为空，不再误判 lease_epoch_not_monotonic
        let reacquired = rt
            .acquire_lease_from_core("qq_onebot", 30_000)
            .await
            .expect("same-instance reacquire should succeed");
        assert_eq!(reacquired.lease_epoch, 25);
        assert_eq!(reacquired.instance_id, rt.instance_id);
        assert_eq!(
            reacquired.lease_handle.as_deref(),
            Some("handle-reacquired-25")
        );

        srv.abort();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_recent_turn_refs_merge_ttl_and_disk_eviction() {
        use agent_soul_aurabot::companion::persist_turn_ref_images;
        use agent_soul_aurabot::media::EncodedTurnImage;

        let dir = std::env::temp_dir().join(format!(
            "as-kernel-recent-refs-{}-{}",
            std::process::id(),
            now_millis()
        ));
        fs::create_dir_all(&dir).expect("mkdir tmp");
        let rt = AurabotRuntimeState::init(&dir);
        let chat_id = "private:10001";
        let png: Vec<u8> = vec![
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H',
            b'D', b'R',
        ];
        let enc1 = EncodedTurnImage::from_bytes(&png, Some("角色设定".into())).unwrap();
        let enc2 = EncodedTurnImage::from_bytes(&png, None).unwrap();

        let t0 = 1_700_000_000_000u64;
        let saved1 = persist_turn_ref_images(&rt.aurabot_dir, &[enc1], t0);
        assert_eq!(saved1.len(), 1);
        let tok1 = saved1[0].token.clone();

        // 回合 1：发来一张图
        let merged1 = rt.merge_and_remember_turn_refs(chat_id, saved1, t0);
        assert_eq!(merged1.len(), 1);
        assert_eq!(merged1[0].index, 0);
        assert_eq!(merged1[0].token, tok1);
        assert_eq!(
            merged1[0].label.as_deref(),
            Some("本轮图片#0（角色设定）")
        );

        // 回合 2（10 秒后，未发新图）：仍应召回上一轮参考图，index = 0
        let t1 = t0 + 10_000;
        let merged2 = rt.merge_and_remember_turn_refs(chat_id, Vec::new(), t1);
        assert_eq!(merged2.len(), 1);
        assert_eq!(merged2[0].index, 0);
        assert_eq!(merged2[0].token, tok1);
        assert_eq!(
            merged2[0].label.as_deref(),
            Some("上一轮参考图（角色设定）")
        );

        // 回合 3（30 秒后，发来一张新图）：新图在 index=0，上一轮参考图顺延至 index=1
        let t2 = t0 + 30_000;
        let saved2 = persist_turn_ref_images(&rt.aurabot_dir, &[enc2], t2);
        let tok2 = saved2[0].token.clone();
        let merged3 = rt.merge_and_remember_turn_refs(chat_id, saved2, t2);
        assert_eq!(merged3.len(), 2);
        assert_eq!(merged3[0].index, 0);
        assert_eq!(merged3[0].token, tok2);
        assert_eq!(merged3[0].label.as_deref(), Some("本轮图片#0"));
        assert_eq!(merged3[1].index, 1);
        assert_eq!(merged3[1].token, tok1);
        assert_eq!(
            merged3[1].label.as_deref(),
            Some("上一轮参考图（角色设定）")
        );

        // 磁盘文件被删除时应自动过滤
        let tok2_path = rt
            .aurabot_dir
            .join("cache")
            .join("turn-refs")
            .join(format!("{tok2}.png"));
        fs::remove_file(&tok2_path).expect("remove tok2 file");
        let merged_after_del = rt.merge_and_remember_turn_refs(chat_id, Vec::new(), t2 + 1_000);
        assert_eq!(merged_after_del.len(), 1);
        assert_eq!(merged_after_del[0].token, tok1);
        assert_eq!(merged_after_del[0].index, 0);

        // 超过 15 分钟 TTL 后应被彻底淘汰
        let t_expired = t0 + RECENT_TURN_REF_TTL_MS + 1;
        let merged_expired = rt.merge_and_remember_turn_refs(chat_id, Vec::new(), t_expired);
        assert!(merged_expired.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_inbound_reply_message_pulls_quoted_image_and_summary() {
        use axum::{routing::post, Json, Router};

        let app = Router::new().route(
            "/get_msg",
            post(|Json(body): Json<Value>| async move {
                let mid = body.get("message_id").and_then(Value::as_i64).unwrap_or(0);
                if mid == 998877 {
                    Json(json!({
                        "status": "ok",
                        "retcode": 0,
                        "data": {
                            "message_id": 998877,
                            "message": [
                                { "type": "text", "data": { "text": "旧参考图在这里" } },
                                { "type": "image", "data": { "file": "quoted_ref.png", "url": "https://multimedia.nt.qq.com.cn/dl?id=quoted" } }
                            ]
                        }
                    }))
                } else {
                    Json(json!({ "status": "failed", "retcode": 100 }))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock onebot");
        let port = listener.local_addr().unwrap().port();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dir = std::env::temp_dir().join(format!(
            "as-kernel-reply-img-{}-{}",
            std::process::id(),
            now_millis()
        ));
        fs::create_dir_all(&dir).expect("mkdir tmp");
        let rt = AurabotRuntimeState::init(&dir);
        {
            let mut cfg = rt.api_state.config.write();
            cfg.enabled = true;
            cfg.owner_qq = "10001".into();
            cfg.onebot.http_url = format!("http://127.0.0.1:{port}");
            cfg.merge.enabled = false;
        }
        rt.notify_config_changed();

        let raw_ev = json!({
            "post_type": "message",
            "message_type": "private",
            "user_id": 10001,
            "self_id": 88888,
            "message_id": 123456,
            "sender": { "nickname": "测试用户" },
            "message": [
                { "type": "reply", "data": { "id": "998877" } },
                { "type": "text", "data": { "text": "按这张图画个水彩版" } }
            ]
        });
        let parsed = match parse_onebot_event(&raw_ev, "88888") {
            InboundEvent::Message(m) => m,
            other => panic!("expected message event, got {other:?}"),
        };
        let cfg_snap = rt.api_state.config.read().clone();
        rt.handle_inbound_message(&cfg_snap, "88888", &raw_ev, parsed)
            .await;

        let turns = rt.api_state.hub.flush_ready_turns(
            &cfg_snap,
            |c| format!("sess-{}", c.chat_id),
            now_millis() + 10_000,
        );
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].media_segments.len(), 1);
        assert_eq!(turns[0].media_segments[0].file, "quoted_ref.png");
        assert_eq!(
            turns[0].media_segments[0].summary.as_deref(),
            Some("引用参考图")
        );
        assert!(turns[0].prompt_text.contains("[引用消息: 旧参考图在这里[图片]]"));
        assert!(turns[0].prompt_text.contains("按这张图画个水彩版"));

        srv.abort();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_is_transient_lease_renew_error_classification() {
        assert!(is_transient_lease_renew_error("core_request_timeout"));
        assert!(is_transient_lease_renew_error("core_body_timeout"));
        assert!(is_transient_lease_renew_error(
            "core_connect_err:tcp_connect_timeout"
        ));
        assert!(is_transient_lease_renew_error("tcp_connect_timeout"));
        assert!(is_transient_lease_renew_error("core_http_5xx"));
        assert!(is_transient_lease_renew_error("LEASE_LOCK_FAILED:http_503"));
        assert!(is_transient_lease_renew_error("core_send_err:broken pipe"));

        // 4xx 权威冲突/撤销与本地状态错误绝不可归类为瞬态错误
        assert!(!is_transient_lease_renew_error(
            "CHANNEL_LEASE_CONFLICT:http_409"
        ));
        assert!(!is_transient_lease_renew_error(
            "LEASE_RENEW_REJECTED:http_403"
        ));
        assert!(!is_transient_lease_renew_error("core_http_409"));
        assert!(!is_transient_lease_renew_error("missing_lease_handle"));
        assert!(!is_transient_lease_renew_error("renewed_lease_invalid"));
        assert!(!is_transient_lease_renew_error(""));
    }

    #[tokio::test]
    async fn test_graceful_lease_renew_defers_on_transient_timeout_and_fails_closed_on_4xx_or_near_expiry() {
        use axum::routing::post;
        use axum::{Json, Router};

        // mode: 0 = ok, 1 = sleep (timeout), 2 = authoritative 409 conflict
        let renew_mode = Arc::new(AtomicU64::new(1));
        let renew_mode_c = renew_mode.clone();
        let release_count = Arc::new(AtomicU64::new(0));
        let release_c = release_count.clone();

        let app = Router::new()
            .route(
                "/api/presence/leases/renew",
                post(move |Json(body): Json<Value>| {
                    let renew_mode_c = renew_mode_c.clone();
                    async move {
                        let ch = body
                            .get("channelId")
                            .and_then(Value::as_str)
                            .unwrap_or("qq_onebot")
                            .to_string();
                        let mode = renew_mode_c.load(Ordering::Acquire);
                        if mode == 1 {
                            tokio::time::sleep(Duration::from_millis(350)).await;
                        } else if mode == 2 {
                            return (
                                http::StatusCode::CONFLICT,
                                Json(json!({
                                    "ok": false,
                                    "code": "CHANNEL_LEASE_CONFLICT"
                                })),
                            );
                        }
                        (
                            http::StatusCode::OK,
                            Json(json!({
                                "ok": true,
                                "leaseEpoch": 10,
                                "lease": {
                                    "channelId": ch,
                                    "state": "active",
                                    "runtime": "rust_connector",
                                    "leaseEpoch": 10,
                                    "expiresAtMs": now_millis() + 45_000
                                }
                            })),
                        )
                    }
                }),
            )
            .route(
                "/api/presence/leases/release",
                post(move || {
                    let release_c = release_c.clone();
                    async move {
                        release_c.fetch_add(1, Ordering::AcqRel);
                        (http::StatusCode::OK, Json(json!({ "ok": true })))
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock core");
        let port = listener.local_addr().unwrap().port();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dir = std::env::temp_dir().join(format!(
            "as-kernel-graceful-renew-{}-{}",
            std::process::id(),
            now_millis()
        ));
        fs::create_dir_all(&dir).expect("mkdir tmp");
        let core_url = format!("http://127.0.0.1:{port}");
        let rt = AurabotRuntimeState::init_with_core_url(&dir, Some(&core_url));

        let make_lease = |ttl_ms: u64| PresenceLeaseState {
            channel_id: "qq_onebot".into(),
            owner: PRESENCE_OWNER_RUST_CONNECTOR.into(),
            runtime: PRESENCE_OWNER_RUST_CONNECTOR.into(),
            instance_id: rt.instance_id.clone(),
            config_version: 1,
            lease_epoch: 10,
            expires_at_ms: now_millis() + ttl_ms,
            state: "active".into(),
            active: true,
            lease_handle: Some("handle-graceful-10".into()),
        };

        // (a) 瞬态超时 + 剩余 TTL > 3s：必须保留本地租约且不发 /release
        rt.set_presence_lease(make_lease(15_000));
        renew_mode.store(1, Ordering::Release);
        let outcome = rt
            .renew_lease_with_core_graceful_with_timeout(
                45_000,
                LEASE_RENEW_GRACEFUL_MIN_REMAINING_MS,
                Duration::from_millis(80),
                Duration::from_millis(20),
            )
            .await
            .expect("transient timeout with >3s remaining TTL must defer, not fail-closed");
        match outcome {
            LeaseRenewOutcome::DeferredTransient { err, remaining_ms } => {
                assert_eq!(err, "core_request_timeout");
                assert!(remaining_ms > LEASE_RENEW_GRACEFUL_MIN_REMAINING_MS);
            }
            other => panic!("expected DeferredTransient, got {other:?}"),
        }
        assert!(
            rt.presence_lease_snapshot().can_rust_consume(now_millis()),
            "local lease must remain valid during transient defer"
        );
        assert_eq!(
            release_count.load(Ordering::Acquire),
            0,
            "transient defer must NOT call /release"
        );

        // Core 恢复后，下一次续约应平滑续期成功
        renew_mode.store(0, Ordering::Release);
        let renewed = rt
            .renew_lease_with_core_graceful_with_timeout(
                45_000,
                LEASE_RENEW_GRACEFUL_MIN_REMAINING_MS,
                Duration::from_millis(500),
                Duration::from_millis(20),
            )
            .await
            .expect("renew should succeed once core recovers");
        assert!(matches!(renewed, LeaseRenewOutcome::Renewed(_)));

        // (b) 瞬态超时但剩余 TTL <= 3s：必须严格 fail-closed 并通知 Core /release
        rt.set_presence_lease(make_lease(1_500));
        renew_mode.store(1, Ordering::Release);
        let err_near_expiry = rt
            .renew_lease_with_core_graceful_with_timeout(
                45_000,
                LEASE_RENEW_GRACEFUL_MIN_REMAINING_MS,
                Duration::from_millis(80),
                Duration::from_millis(20),
            )
            .await
            .expect_err("near-expiry timeout must fail-closed");
        assert_eq!(err_near_expiry, "core_request_timeout");
        assert!(
            !rt.presence_lease_snapshot().can_rust_consume(now_millis()),
            "local lease must be revoked when near expiry"
        );
        assert_eq!(
            release_count.load(Ordering::Acquire),
            1,
            "fail-closed near expiry must notify Core /release"
        );

        // (c) 权威 4xx 冲突（即使剩余 TTL > 3s）：必须立即 fail-closed，绝不 defer
        rt.set_presence_lease(make_lease(20_000));
        renew_mode.store(2, Ordering::Release);
        let err_409 = rt
            .renew_lease_with_core_graceful_with_timeout(
                45_000,
                LEASE_RENEW_GRACEFUL_MIN_REMAINING_MS,
                Duration::from_millis(500),
                Duration::from_millis(20),
            )
            .await
            .expect_err("authoritative 409 must fail-closed immediately");
        assert!(err_409.contains("CHANNEL_LEASE_CONFLICT:http_409"));
        assert!(
            !rt.presence_lease_snapshot().can_rust_consume(now_millis()),
            "authoritative 409 must revoke local lease immediately"
        );

        srv.abort();
        let _ = fs::remove_dir_all(&dir);
    }
}
