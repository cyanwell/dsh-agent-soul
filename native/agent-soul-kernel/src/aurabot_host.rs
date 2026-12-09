//! AgentSoul v2.5 Wave 5 Phase 1.5 —— AuraBot 纯 Rust 核心库在微内核中的宿主挂载层。
//!
//! 职责：
//! - 从 `<dataDir>/aurabot/config.json` 加载并归一化 `AurabotConfig`；
//! - 在 `<dataDir>/aurabot/aurabot.db` 初始化 `rusqlite` 轻量持久化账本；
//! - 组装 `AurabotApiState` 供 `/aurabot/api/*` 与 `/kernel/aurabot/api/*` 共享；
//! - 严格落实默认安全启动：仅当 `enabled == true`、显式开启 Rust 直连模式且未设置 `AURABOT_NO_CONNECT=1` 时，
//!   才拉起后台 RFC 6455 WS 维护协程，绝不抢占 Core 既有 OneBot 连接。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use agent_soul_aurabot::chat::hub::ChatHub;
use agent_soul_aurabot::chat::title_filter::TitleFilter;
use agent_soul_aurabot::config::AurabotConfig;
use agent_soul_aurabot::http_api::AurabotApiState;
use agent_soul_aurabot::onebot::OneBotClient;
use agent_soul_aurabot::persona::PersonaStore;
use agent_soul_aurabot::storage::AurabotStorage;
use agent_soul_aurabot::ws_rfc6455::{
    ReconnectPolicy, WsAuthMode, WsClient, WsClientOptions, WsMessage,
};
use serde_json::{json, Value};
use tokio::sync::watch;

pub const AURABOT_RUST_ENGINE_VERSION: &str = "rust-v2.5";

#[derive(Clone)]
pub struct AurabotRuntimeState {
    pub api_state: Arc<AurabotApiState>,
    pub config_path: PathBuf,
    pub db_path: PathBuf,
    pub ws_online: Arc<AtomicBool>,
    pub ws_worker_active: Arc<AtomicBool>,
}

impl AurabotRuntimeState {
    /// 解析 AuraBot 唯一真相数据目录：
    /// 1. 优先读取由 Core 透传或用户显式设置的 `AURABOT_DATA_DIR`（与 Node AuraBot `src/aurabot/src/core/store.js` 完全统一）；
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

    /// 基于微内核 `data_dir` 初始化 AuraBot 状态：
    /// - 配置文件：`<aurabotDir>/config.json`
    /// - SQLite 账本：`<aurabotDir>/aurabot.db`
    /// - 人设目录：`<aurabotDir>/personas`
    pub fn init(data_dir: &Path) -> Self {
        let base = Self::resolve_aurabot_base_dir(data_dir);
        let config_path = base.join("config.json");
        let db_path = base.join("aurabot.db");
        let personas_dir = base.join("personas");

        let cfg = match AurabotConfig::load_from_path(&config_path) {
            Ok(c) => c,
            Err(err) => {
                eprintln!(
                    "[kernel-aurabot] 读取 {} 失败，回落默认安全配置: {}",
                    config_path.display(),
                    err
                );
                AurabotConfig::default().normalized()
            }
        };

        let storage = match AurabotStorage::open_file(&db_path) {
            Ok(s) => Arc::new(s),
            Err(err) => {
                eprintln!(
                    "[kernel-aurabot] 打开 SQLite {} 失败，回落内存账本: {}",
                    db_path.display(),
                    err
                );
                Arc::new(
                    AurabotStorage::open_in_memory()
                        .expect("in-memory sqlite for aurabot fallback"),
                )
            }
        };

        let onebot = Arc::new(OneBotClient::new(
            cfg.effective_http_url(),
            cfg.effective_ws_url(),
            cfg.effective_http_token(),
            cfg.effective_ws_token(),
        ));
        let title_filter = Arc::new(TitleFilter::new(onebot));
        let hub = Arc::new(ChatHub::new(200));
        let personas = Arc::new(PersonaStore::new(personas_dir));

        let api_state = AurabotApiState::with_config_path(
            cfg,
            Some(config_path.clone()),
            storage,
            title_filter,
            hub,
            personas,
        );

        Self {
            api_state,
            config_path,
            db_path,
            ws_online: Arc::new(AtomicBool::new(false)),
            ws_worker_active: Arc::new(AtomicBool::new(false)),
        }
    }

    /// 安全直连门禁（纯函数便于测试）：
    /// 1. 环境变量 `AURABOT_NO_CONNECT=1/true/yes` 时一律禁止直连；
    /// 2. 必须 `cfg.enabled == true`；
    /// 3. 必须显式启用 Rust 直连模式（`rust_direct_ws_env == true` 或 `cfg.extra["rustDirectWs"] == true`），
    ///    默认不抢占 Core 既有 OneBot WS；
    /// 4. 必须存在非空有效 WS URL。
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
        let cfg_direct = cfg
            .extra
            .get("rustDirectWs")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let direct_enabled = cfg_direct || is_truthy_flag(rust_direct_ws_env);
        if !direct_enabled {
            return false;
        }
        let ws_url = cfg.effective_ws_url();
        ws_url.starts_with("ws://") || ws_url.starts_with("wss://")
    }

    /// 仅当通过安全直连门禁时，才拉起后台 RFC 6455 WS 维护协程；否则零副作用待命。
    pub fn spawn_ws_worker_if_enabled(&self, mut shutdown_rx: watch::Receiver<bool>) -> bool {
        let cfg = self.api_state.config.read().clone();
        let no_connect = std::env::var("AURABOT_NO_CONNECT").ok();
        let direct_env = std::env::var("AURABOT_RUST_DIRECT_WS").ok();
        if !Self::should_auto_connect_ws(&cfg, no_connect.as_deref(), direct_env.as_deref()) {
            self.api_state
                .push_log("[kernel-aurabot] 控制面已就绪（standby 待命模式，未抢占 OneBot WS）");
            return false;
        }

        let ws_url = cfg.effective_ws_url().to_string();
        let ws_token = cfg.effective_ws_token().to_string();
        let online = Arc::clone(&self.ws_online);
        let worker_active = Arc::clone(&self.ws_worker_active);
        let api_state = Arc::clone(&self.api_state);
        worker_active.store(true, Ordering::Release);
        api_state.push_log("[kernel-aurabot] Rust 直连模式已开启，正在启动后台 WS 维护协程");

        tokio::spawn(async move {
            let policy = ReconnectPolicy {
                initial_delay: Duration::from_secs(2),
                max_delay: Duration::from_secs(60),
                multiplier: 2.0,
                max_consecutive_failures: None,
            };
            let mut failures: u32 = 0;

            loop {
                if *shutdown_rx.borrow() {
                    break;
                }
                let mut opts = WsClientOptions::default();
                if !ws_token.is_empty() {
                    opts.access_token = Some(ws_token.clone());
                    opts.auth_mode = WsAuthMode::BearerHeader;
                }

                match WsClient::connect(&ws_url, opts).await {
                    Ok(mut client) => {
                        failures = 0;
                        online.store(true, Ordering::Release);
                        api_state.push_log("[kernel-aurabot] OneBot WS 已连通");
                        loop {
                            tokio::select! {
                                changed = shutdown_rx.changed() => {
                                    if changed.is_err() || *shutdown_rx.borrow() {
                                        let _ = client.close(1000, "kernel-shutdown").await;
                                        online.store(false, Ordering::Release);
                                        worker_active.store(false, Ordering::Release);
                                        return;
                                    }
                                }
                                msg = client.recv_message() => {
                                    match msg {
                                        Ok(Some(WsMessage::Close(_))) | Ok(None) | Err(_) => break,
                                        Ok(Some(WsMessage::Text(_))) | Ok(Some(_)) => {}
                                    }
                                }
                            }
                        }
                        online.store(false, Ordering::Release);
                    }
                    Err(err) => {
                        online.store(false, Ordering::Release);
                        failures = failures.saturating_add(1);
                        api_state.push_log(format!(
                            "[kernel-aurabot] OneBot WS 连接失败（第 {failures} 次）: {err}"
                        ));
                    }
                }

                let wait = policy.backoff_for(failures.max(1));
                tokio::select! {
                    _ = tokio::time::sleep(wait) => {}
                    changed = shutdown_rx.changed() => {
                        if changed.is_err() || *shutdown_rx.borrow() {
                            break;
                        }
                    }
                }
            }

            online.store(false, Ordering::Release);
            worker_active.store(false, Ordering::Release);
        });

        true
    }

    /// 返回给 `/kernel/aurabot/status` 的完整脱敏状态汇总。
    pub fn status_summary(&self) -> Value {
        let pub_cfg = self.api_state.config.read().to_public();
        let outbox_depth = self
            .api_state
            .storage
            .list_outbox()
            .map(|v| v.len())
            .unwrap_or(0);
        let usage = self
            .api_state
            .storage
            .summarize_usage(0)
            .unwrap_or_default();
        let tf_stats = self.api_state.title_filter.stats();
        let online = self.ws_online.load(Ordering::Acquire);
        let worker_active = self.ws_worker_active.load(Ordering::Acquire);

        json!({
            "ok": true,
            "engine": AURABOT_RUST_ENGINE_VERSION,
            "crateVersion": agent_soul_aurabot::VERSION,
            "online": online,
            "wsWorkerActive": worker_active,
            "mode": if worker_active { "direct-ws" } else { "standby" },
            "outboxDepth": outbox_depth,
            "config": pub_cfg,
            "titleFilterStats": tf_stats,
            "usage": usage,
            "paths": {
                "config": self.config_path.to_string_lossy(),
                "db": self.db_path.to_string_lossy(),
            }
        })
    }

    /// 返回给 `/kernel/health` 嵌入的紧凑脱敏探针摘要。
    pub fn health_probe(&self) -> Value {
        let pub_cfg = self.api_state.config.read().to_public();
        let outbox_depth = self
            .api_state
            .storage
            .list_outbox()
            .map(|v| v.len())
            .unwrap_or(0);
        let online = self.ws_online.load(Ordering::Acquire);
        let worker_active = self.ws_worker_active.load(Ordering::Acquire);

        json!({
            "engine": AURABOT_RUST_ENGINE_VERSION,
            "crateVersion": agent_soul_aurabot::VERSION,
            "enabled": pub_cfg.enabled,
            "dryRun": pub_cfg.dry_run,
            "online": online,
            "mode": if worker_active { "direct-ws" } else { "standby" },
            "outboxDepth": outbox_depth,
            "allowedGroupsCount": pub_cfg.allow.groups.len(),
            "gateway": pub_cfg.gateway,
        })
    }
}

fn is_truthy_flag(v: Option<&str>) -> bool {
    matches!(
        v.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes" | "on")
    )
}
