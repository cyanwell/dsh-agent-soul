//! Axum HTTP API 路由骨架（`/aurabot/api/*`）。
//!
//! 暴露核心接口供后续挂载到 `agent-soul-kernel` 并被原生桌面端 UI 消费：
//! - `GET  /aurabot/api/status`
//! - `GET  /aurabot/api/config` / `POST /aurabot/api/config`（严格返回 `PublicAurabotConfig`，零明文凭据）
//! - `GET  /aurabot/api/personas` / `POST /aurabot/api/personas`
//! - `GET  /aurabot/api/groups/policy` / `POST /aurabot/api/groups/policy`
//! - `GET  /aurabot/api/title-filter` / `POST /aurabot/api/title-filter`
//! - `POST /aurabot/api/simulate`
//! - `GET  /aurabot/api/logs`
//! - `GET  /aurabot/api/usage`
//! - `POST /aurabot/api/backup`

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::chat::group_policy::{
    decide_group_reply, policy_for, topic_relevance, GroupPolicy, GroupReplyInput,
};
use crate::chat::hub::ChatHub;
use crate::chat::outbound_guard::clean_outbound_text;
use crate::chat::title_filter::TitleFilter;
use crate::config::{AurabotConfig, TitleFilterConfig};
use crate::onebot::now_millis;
use crate::persona::PersonaStore;
use crate::runtime_log::RuntimeLogStore;
use crate::storage::AurabotStorage;
use crate::VERSION;

pub struct AurabotApiState {
    pub config: RwLock<AurabotConfig>,
    pub config_path: Option<PathBuf>,
    pub storage: Arc<AurabotStorage>,
    pub title_filter: Arc<TitleFilter>,
    pub hub: Arc<ChatHub>,
    pub personas: Arc<PersonaStore>,
    pub runtime_log: Arc<RuntimeLogStore>,
}

impl AurabotApiState {
    pub fn new(
        config: AurabotConfig,
        storage: Arc<AurabotStorage>,
        title_filter: Arc<TitleFilter>,
        hub: Arc<ChatHub>,
        personas: Arc<PersonaStore>,
    ) -> Arc<Self> {
        Self::with_config_path(config, None, storage, title_filter, hub, personas)
    }

    pub fn with_config_path(
        config: AurabotConfig,
        config_path: Option<PathBuf>,
        storage: Arc<AurabotStorage>,
        title_filter: Arc<TitleFilter>,
        hub: Arc<ChatHub>,
        personas: Arc<PersonaStore>,
    ) -> Arc<Self> {
        let log_store = match config_path.as_ref().and_then(|p| p.parent()) {
            Some(dir) => Arc::new(RuntimeLogStore::with_log_file(
                dir.join("logs").join("aurabot-runtime.jsonl"),
            )),
            None => Arc::new(RuntimeLogStore::in_memory()),
        };
        Arc::new(Self {
            config: RwLock::new(config.normalized()),
            config_path,
            storage,
            title_filter,
            hub,
            personas,
            runtime_log: log_store,
        })
    }

    pub fn config_path_str(&self) -> Option<String> {
        self.config_path
            .as_ref()
            .map(|p| p.display().to_string())
    }

    pub fn data_dir_str(&self) -> Option<String> {
        self.config_path
            .as_ref()
            .and_then(|p| p.parent())
            .map(|p| p.display().to_string())
    }

    /// 读取合并基底：当磁盘 `config_path` 存在且可解析时优先以最新磁盘配置为准，
    /// 彻底杜绝外部（如 Web 面板/QQ 打通）写盘后被内存过期副本覆盖。
    pub fn load_disk_base_or_mem(&self) -> AurabotConfig {
        if let Some(ref path) = self.config_path {
            if path.exists() {
                if let Ok(disk_cfg) = AurabotConfig::load_from_path(path) {
                    return disk_cfg;
                }
            }
        }
        self.config.read().clone()
    }

    pub fn log_event(
        &self,
        level: &str,
        module: &str,
        code: &str,
        message: &str,
        detail: Option<&str>,
    ) {
        let cfg = self.config.read();
        let secrets = [
            cfg.effective_http_token(),
            cfg.effective_ws_token(),
            &cfg.image_gen.api_key,
            &cfg.snowluma.webui_password,
            &cfg.bridge.token,
        ];
        self.runtime_log
            .record(level, module, code, message, detail, &secrets);
    }

    pub fn push_log(&self, line: impl Into<String>) {
        let raw = line.into();
        let cfg = self.config.read();
        let secrets = [
            cfg.effective_http_token(),
            cfg.effective_ws_token(),
            &cfg.image_gen.api_key,
            &cfg.snowluma.webui_password,
            &cfg.bridge.token,
        ];
        self.runtime_log.record_legacy_line(&raw, &secrets);
    }
}

/// 构建相对路径子路由（`/status`, `/config`, ...），便于 `.nest("/aurabot/api", ...)` 或 `.nest("/kernel/aurabot/api", ...)` 挂载。
pub fn api_subrouter(state: Arc<AurabotApiState>) -> Router {
    Router::new()
        .route("/status", get(get_status))
        .route("/config", get(get_config).post(post_config))
        .route("/save", post(post_config))
        .route("/reload", post(post_reload))
        .route("/personas", get(get_personas).post(post_persona))
        .route(
            "/groups/policy",
            get(get_groups_policy).post(post_groups_policy),
        )
        .route(
            "/title-filter",
            get(get_title_filter).post(post_title_filter),
        )
        .route("/simulate", post(post_simulate))
        .route("/logs", get(get_logs))
        .route("/logs/clear", post(post_clear_logs))
        .route("/usage", get(get_usage))
        .route("/backup", post(post_backup))
        .with_state(state)
}

/// 构建完整 `/aurabot/api/*` Axum Router。
pub fn build_router(state: Arc<AurabotApiState>) -> Router {
    Router::new().nest("/aurabot/api", api_subrouter(state))
}

/// 与 `build_router` 等价的简短别名，方便宿主内核直接调用 `agent_soul_aurabot::http_api::router(state)`。
pub fn router(state: Arc<AurabotApiState>) -> Router {
    build_router(state)
}

async fn get_status(State(state): State<Arc<AurabotApiState>>) -> Json<Value> {
    let cfg = state.config.read();
    let pub_cfg = cfg.to_public();
    let tf_stats = state.title_filter.stats();
    let outbox_count = state.storage.list_outbox().map(|v| v.len()).unwrap_or(0);
    let usage = state.storage.summarize_usage(0).unwrap_or_default();

    let log_counts = state.runtime_log.counts();
    let last_err = state.runtime_log.last_error();
    let log_file = state
        .runtime_log
        .log_file_path()
        .map(|p| p.display().to_string());

    Json(json!({
        "ok": true,
        "version": VERSION,
        "enabled": pub_cfg.enabled,
        "dryRun": pub_cfg.dry_run,
        "gateway": pub_cfg.gateway,
        "botQq": pub_cfg.bot_qq,
        "allowedGroupsCount": pub_cfg.allow.groups.len(),
        "titleFilter": {
            "enabled": pub_cfg.title_filter.enabled,
            "title": pub_cfg.title_filter.title,
            "stats": tf_stats,
        },
        "outboxQueued": outbox_count,
        "usage": usage,
        "recentErrorCount": log_counts.error,
        "lastError": last_err,
        "logFile": log_file,
        "configPath": state.config_path_str(),
        "dataDir": state.data_dir_str(),
    }))
}

async fn get_config(State(state): State<Arc<AurabotApiState>>) -> Json<Value> {
    let pub_cfg = state.config.read().to_public();
    Json(json!({
        "ok": true,
        "config": pub_cfg,
        "configPath": state.config_path_str(),
        "dataDir": state.data_dir_str(),
    }))
}

async fn post_reload(State(state): State<Arc<AurabotApiState>>) -> (StatusCode, Json<Value>) {
    let config_path_str = state.config_path_str();
    let data_dir_str = state.data_dir_str();
    let Some(ref path) = state.config_path else {
        let pub_cfg = state.config.read().to_public();
        return (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "reloaded": false,
                "config": pub_cfg,
                "configPath": config_path_str,
                "dataDir": data_dir_str,
            })),
        );
    };

    match AurabotConfig::load_from_path(path) {
        Ok(loaded) => {
            let pub_cfg = loaded.to_public();
            *state.config.write() = loaded;
            state.log_event(
                "info",
                "config",
                "CONFIG_RELOADED",
                "已从磁盘强制重载 AuraBot 配置到内存",
                config_path_str.as_deref(),
            );
            (
                StatusCode::OK,
                Json(json!({
                    "ok": true,
                    "reloaded": true,
                    "config": pub_cfg,
                    "configPath": config_path_str,
                    "dataDir": data_dir_str,
                })),
            )
        }
        Err(err) => {
            let msg = format!("从磁盘重载配置失败: {err}");
            state.log_event(
                "error",
                "config",
                "CONFIG_RELOAD_ERR",
                &msg,
                config_path_str.as_deref(),
            );
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "ok": false,
                    "error": msg,
                    "configPath": config_path_str,
                    "dataDir": data_dir_str,
                })),
            )
        }
    }
}

async fn post_config(
    State(state): State<Arc<AurabotApiState>>,
    Json(incoming): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let config_path_str = state.config_path_str();
    let data_dir_str = state.data_dir_str();
    let current = state.load_disk_base_or_mem();
    match AurabotConfig::merge_from_panel(&current, &incoming) {
        Ok(next) => {
            let mut saved_to_disk = false;
            if let Some(ref path) = state.config_path {
                if let Err(err) = next.save_to_path(path) {
                    let msg = format!("保存配置失败: {err}");
                    state.log_event(
                        "error",
                        "config",
                        "CONFIG_SAVE_ERR",
                        &msg,
                        Some(&path.display().to_string()),
                    );
                    return (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(json!({
                            "ok": false,
                            "error": msg,
                            "savedToDisk": false,
                            "configPath": config_path_str,
                            "dataDir": data_dir_str,
                        })),
                    );
                }
                saved_to_disk = true;
            }
            let summary = format!(
                "配置已热更新并落盘（enabled={}, dryRun={}, gateway={}）",
                next.enabled, next.dry_run, next.gateway
            );
            let pub_cfg = next.to_public();
            *state.config.write() = next;
            state.log_event(
                "info",
                "config",
                "CONFIG_SAVED",
                &summary,
                config_path_str.as_deref(),
            );
            (
                StatusCode::OK,
                Json(json!({
                    "ok": true,
                    "savedToDisk": saved_to_disk,
                    "config": pub_cfg,
                    "configPath": config_path_str,
                    "dataDir": data_dir_str,
                })),
            )
        }
        Err(e) => {
            let msg = e.to_string();
            state.log_event(
                "error",
                "config",
                "CONFIG_INVALID",
                "面板配置校验失败",
                Some(&msg),
            );
            (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "ok": false,
                    "error": msg,
                    "savedToDisk": false,
                    "configPath": config_path_str,
                    "dataDir": data_dir_str,
                })),
            )
        }
    }
}

async fn get_personas(State(state): State<Arc<AurabotApiState>>) -> Json<Value> {
    let current = state.config.read().persona.current.clone();
    let list = state.personas.list();
    Json(json!({
        "ok": true,
        "current": current,
        "personas": list,
        "configPath": state.config_path_str(),
        "dataDir": state.data_dir_str(),
    }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavePersonaBody {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    tags: Vec<String>,
    body: String,
    #[serde(default)]
    activate: bool,
}

async fn post_persona(
    State(state): State<Arc<AurabotApiState>>,
    Json(req): Json<SavePersonaBody>,
) -> (StatusCode, Json<Value>) {
    let config_path_str = state.config_path_str();
    let data_dir_str = state.data_dir_str();
    match state
        .personas
        .save(&req.id, &req.name, &req.tags, &req.body)
    {
        Ok(doc) => {
            let mut saved_to_disk = true;
            if req.activate {
                let mut next = state.load_disk_base_or_mem();
                next.persona.current = doc.id.clone();
                if let Some(ref path) = state.config_path {
                    if let Err(err) = next.save_to_path(path) {
                        let msg = format!("激活人设写盘失败: {err}");
                        state.log_event(
                            "error",
                            "persona",
                            "PERSONA_ACTIVATE_SAVE_ERR",
                            &msg,
                            Some(&path.display().to_string()),
                        );
                        return (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            Json(json!({
                                "ok": false,
                                "error": msg,
                                "savedToDisk": false,
                                "configPath": config_path_str,
                                "dataDir": data_dir_str,
                            })),
                        );
                    }
                } else {
                    saved_to_disk = false;
                }
                *state.config.write() = next;
                state.log_event(
                    "info",
                    "persona",
                    "PERSONA_ACTIVATED",
                    &format!("已保存并激活人设: {}", doc.id),
                    config_path_str.as_deref(),
                );
            }
            let current = state.config.read().persona.current.clone();
            (
                StatusCode::OK,
                Json(json!({
                    "ok": true,
                    "savedToDisk": saved_to_disk,
                    "persona": doc,
                    "current": current,
                    "configPath": config_path_str,
                    "dataDir": data_dir_str,
                })),
            )
        }
        Err(msg) => (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "ok": false,
                "error": msg,
                "savedToDisk": false,
                "configPath": config_path_str,
                "dataDir": data_dir_str,
            })),
        ),
    }
}

async fn get_groups_policy(State(state): State<Arc<AurabotApiState>>) -> Json<Value> {
    let cfg = state.config.read();
    Json(json!({
        "ok": true,
        "policy": cfg.group.policy,
        "overrides": cfg.group.overrides,
        "configPath": state.config_path_str(),
        "dataDir": state.data_dir_str(),
    }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateGroupPolicyBody {
    policy: Option<GroupPolicy>,
    overrides: Option<BTreeMap<String, GroupPolicy>>,
}

async fn post_groups_policy(
    State(state): State<Arc<AurabotApiState>>,
    Json(req): Json<UpdateGroupPolicyBody>,
) -> (StatusCode, Json<Value>) {
    let config_path_str = state.config_path_str();
    let data_dir_str = state.data_dir_str();
    let mut next = state.load_disk_base_or_mem();
    if let Some(mut pol) = req.policy {
        pol.normalize();
        next.group.policy = pol;
    }
    if let Some(mut ovs) = req.overrides {
        for pol in ovs.values_mut() {
            pol.normalize();
        }
        next.group.overrides = ovs;
    }
    next.normalize();

    let mut saved_to_disk = false;
    if let Some(ref path) = state.config_path {
        if let Err(err) = next.save_to_path(path) {
            let msg = format!("保存群聊策略失败: {err}");
            state.log_event(
                "error",
                "group_policy",
                "GROUP_POLICY_SAVE_ERR",
                &msg,
                Some(&path.display().to_string()),
            );
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "ok": false,
                    "error": msg,
                    "savedToDisk": false,
                    "configPath": config_path_str,
                    "dataDir": data_dir_str,
                })),
            );
        }
        saved_to_disk = true;
    }

    let pub_cfg = next.to_public();
    let policy_out = next.group.policy.clone();
    let overrides_out = next.group.overrides.clone();
    *state.config.write() = next;
    state.log_event(
        "info",
        "group_policy",
        "GROUP_POLICY_SAVED",
        "群聊策略已更新并落盘",
        config_path_str.as_deref(),
    );
    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "savedToDisk": saved_to_disk,
            "policy": policy_out,
            "overrides": overrides_out,
            "config": pub_cfg,
            "configPath": config_path_str,
            "dataDir": data_dir_str,
        })),
    )
}

async fn get_title_filter(State(state): State<Arc<AurabotApiState>>) -> Json<Value> {
    let cfg = state.config.read();
    Json(json!({
        "ok": true,
        "titleFilter": cfg.title_filter,
        "stats": state.title_filter.stats(),
        "configPath": state.config_path_str(),
        "dataDir": state.data_dir_str(),
    }))
}

async fn post_title_filter(
    State(state): State<Arc<AurabotApiState>>,
    Json(tf): Json<TitleFilterConfig>,
) -> (StatusCode, Json<Value>) {
    let config_path_str = state.config_path_str();
    let data_dir_str = state.data_dir_str();
    let mut next = state.load_disk_base_or_mem();
    next.title_filter = tf;
    next.normalize();

    let mut saved_to_disk = false;
    if let Some(ref path) = state.config_path {
        if let Err(err) = next.save_to_path(path) {
            let msg = format!("保存头衔过滤规则失败: {err}");
            state.log_event(
                "error",
                "title_filter",
                "TITLE_FILTER_SAVE_ERR",
                &msg,
                Some(&path.display().to_string()),
            );
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "ok": false,
                    "error": msg,
                    "savedToDisk": false,
                    "configPath": config_path_str,
                    "dataDir": data_dir_str,
                })),
            );
        }
        saved_to_disk = true;
    }

    let pub_cfg = next.to_public();
    let tf_out = next.title_filter.clone();
    *state.config.write() = next;
    state.log_event(
        "info",
        "title_filter",
        "TITLE_FILTER_SAVED",
        "头衔过滤规则已更新并落盘",
        config_path_str.as_deref(),
    );
    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "savedToDisk": saved_to_disk,
            "titleFilter": tf_out,
            "stats": state.title_filter.stats(),
            "config": pub_cfg,
            "configPath": config_path_str,
            "dataDir": data_dir_str,
        })),
    )
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SimulateRequest {
    group_id: String,
    text: String,
    #[serde(default)]
    mentioned: bool,
    #[serde(default)]
    replied_to_bot: bool,
    #[serde(default)]
    from_owner: bool,
    #[serde(default = "default_sim_hour")]
    hour: u8,
    #[serde(default)]
    sample_reply: Option<String>,
}

fn default_sim_hour() -> u8 {
    14
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SimulateResponse {
    ok: bool,
    group_id: String,
    relevance: f64,
    reply: bool,
    mode: String,
    reason: String,
    cleaned_reply_preview: Option<String>,
}

async fn post_simulate(
    State(state): State<Arc<AurabotApiState>>,
    Json(req): Json<SimulateRequest>,
) -> Json<SimulateResponse> {
    let cfg = state.config.read();
    let pol = policy_for(&cfg.group.policy, &cfg.group.overrides, &req.group_id);
    let recent_texts = vec![req.text.clone()];
    let rel = topic_relevance(&recent_texts, &pol.interests, 0.0);
    let now = now_millis();
    let recent_times = vec![now, now.saturating_sub(1000), now.saturating_sub(2000), now.saturating_sub(3000), now.saturating_sub(4000)];
    let decision = decide_group_reply(&GroupReplyInput {
        policy: &pol,
        mentioned: req.mentioned,
        replied_to_bot: req.replied_to_bot,
        from_owner: req.from_owner,
        text: &req.text,
        now_ms: now,
        hour: req.hour.min(23),
        relevance: Some(rel),
        engaged_until_ms: state.hub.engaged_until(&req.group_id),
        recent_times_ms: &recent_times,
        interject_times_ms: &[],
        bot_reply_times_ms: &[],
        rand_val: 0.05,
    });

    let cleaned_reply_preview = req.sample_reply.as_deref().map(clean_outbound_text);
    Json(SimulateResponse {
        ok: true,
        group_id: req.group_id,
        relevance: rel,
        reply: decision.reply,
        mode: format!("{:?}", decision.mode).to_ascii_lowercase(),
        reason: decision.reason,
        cleaned_reply_preview,
    })
}

#[derive(Debug, Deserialize)]
struct LogsQuery {
    #[serde(default = "default_logs_limit")]
    limit: usize,
    chat_id: Option<String>,
    level: Option<String>,
    module: Option<String>,
    q: Option<String>,
}

fn default_logs_limit() -> usize {
    120
}

async fn get_logs(
    State(state): State<Arc<AurabotApiState>>,
    Query(q): Query<LogsQuery>,
) -> Json<Value> {
    let chat_logs = state
        .storage
        .list_chat_logs(q.chat_id.as_deref(), q.limit.clamp(1, 200))
        .unwrap_or_default();
    let res = state.runtime_log.query(
        q.level.as_deref(),
        q.module.as_deref(),
        q.q.as_deref(),
        q.limit.clamp(1, 500),
    );
    Json(json!({
        "ok": true,
        "logFile": res.log_file,
        "total": res.total,
        "counts": res.counts,
        "entries": res.entries,
        "chatLogs": chat_logs,
        "runtimeLogs": res.lines,
    }))
}

async fn post_clear_logs(State(state): State<Arc<AurabotApiState>>) -> (StatusCode, Json<Value>) {
    match state.runtime_log.clear() {
        Ok(()) => {
            state.log_event("info", "boot", "LOGS_CLEARED", "已手动清空 AuraBot 运行日志", None);
            (StatusCode::OK, Json(json!({ "ok": true })))
        }
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("清空日志失败: {err}") })),
        ),
    }
}

#[derive(Debug, Deserialize)]
struct UsageQuery {
    #[serde(default)]
    since_ms: u64,
    #[serde(default = "default_usage_limit")]
    limit: usize,
}

fn default_usage_limit() -> usize {
    50
}

async fn get_usage(
    State(state): State<Arc<AurabotApiState>>,
    Query(q): Query<UsageQuery>,
) -> Json<Value> {
    let summary = state
        .storage
        .summarize_usage(q.since_ms)
        .unwrap_or_default();
    let recent = state.storage.recent_usage(q.limit).unwrap_or_default();
    Json(json!({
        "ok": true,
        "summary": summary,
        "recent": recent,
    }))
}

async fn post_backup(State(state): State<Arc<AurabotApiState>>) -> Json<Value> {
    let pub_cfg = state.config.read().to_public();
    let personas = state.personas.list();
    let profiles = state.storage.list_profiles(500).unwrap_or_default();
    let usage = state.storage.summarize_usage(0).unwrap_or_default();

    Json(json!({
        "ok": true,
        "exportedAtMs": now_millis(),
        "version": VERSION,
        "config": pub_cfg,
        "personas": personas,
        "profiles": profiles,
        "usageSummary": usage,
    }))
}
