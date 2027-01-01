//! Axum HTTP API 控制面路由（`/aurabot/api/*`）。
//!
//! 暴露完整接口供挂载到 `agent-soul-kernel` 并被原生桌面端与 Web UI 消费：
//! - `GET  /aurabot/api/status`
//! - `GET  /aurabot/api/config` / `POST /aurabot/api/config` / `POST /aurabot/api/save` / `POST /aurabot/api/reload`
//! - `GET  /aurabot/api/personas` / `POST /aurabot/api/personas`（兼容 `body`/`content` 与可选 `id` 自动 slugify）
//! - `GET  /aurabot/api/groups/policy` / `POST /aurabot/api/groups/policy`（兼容 `{ policy, overrides }` 或裸 `GroupPolicy`）
//! - `GET  /aurabot/api/title-filter` / `POST /aurabot/api/title-filter`
//! - `POST /aurabot/api/simulate`（支持 `scene`/`isGroup`/`senderTitle`/`userId` + 真实 `TitleFilter` 判定）
//! - `GET  /aurabot/api/logs` / `POST /aurabot/api/logs/clear`
//! - `GET  /aurabot/api/usage`（含 `summary`、`today`、`last7d`、`last30d`、`recent`）
//! - `POST /aurabot/api/backup`
//! - `GET  /aurabot/api/snowluma/status` / `POST /aurabot/api/snowluma/{start,stop,attach}`
//! - `POST /aurabot/api/test-send`
//! - `GET  /aurabot/api/stickers`
//! - `GET  /aurabot/api/modules` / `POST /aurabot/api/modules/reload`
//! - `GET  /aurabot/api/mood` / `GET /aurabot/api/diary`
//! - `POST /aurabot/api/tts/test`

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine as _;
use chrono::{Local, TimeZone};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::chat::group_policy::{
    decide_group_reply, policy_for, topic_relevance, GroupPolicy, GroupPolicyOverride,
    GroupReplyInput,
};
use crate::chat::hub::ChatHub;
use crate::chat::outbound_guard::clean_outbound_text;
use crate::chat::title_filter::TitleFilter;
use crate::companion::{
    load_turn_ref_image_by_token, resolve_unified_mood_path, DiaryStore, StickerLibrary,
    UnifiedEmotionStore,
};
use crate::config::{pre_normalize_config_json, redact_secrets, AurabotConfig, TitleFilterConfig};
use crate::onebot::{now_millis, OneBotClient, OneBotEvent, OneBotSegment, OneBotSender};
use crate::persona::{safe_persona_id, CapabilityHealth, PersonaDoc, PersonaStore};
use crate::runtime_log::RuntimeLogStore;
use crate::snowluma::{check_webui, detect_install, probe_onebot_config, SnowLumaManager};
use crate::storage::AurabotStorage;
use crate::voice::synthesize_speech;
use crate::VERSION;

pub struct AurabotApiState {
    pub config: RwLock<AurabotConfig>,
    pub config_path: Option<PathBuf>,
    pub storage: Arc<AurabotStorage>,
    pub title_filter: Arc<TitleFilter>,
    pub hub: Arc<ChatHub>,
    pub personas: Arc<PersonaStore>,
    pub runtime_log: Arc<RuntimeLogStore>,
    pub snowluma: Arc<SnowLumaManager>,
    pub test_send_gateway: RwLock<Option<Arc<dyn TestSendGateway>>>,
}

const MAX_TEST_SEND_IMAGE_BYTES: usize = 4 * 1024 * 1024;
const MAX_TEST_SEND_IMAGE_B64_CHARS: usize = 5_600_000;
const MAX_TEST_SEND_BODY_BYTES: usize = 8 * 1024 * 1024;

pub trait TestSendGateway: Send + Sync {
    fn send_test<'a>(
        &'a self,
        chat_id: &'a str,
        text: &'a str,
    ) -> Pin<Box<dyn Future<Output = Value> + Send + 'a>>;

    fn send_test_segments<'a>(
        &'a self,
        chat_id: &'a str,
        segments: &'a [OneBotSegment],
        label: &'a str,
    ) -> Pin<Box<dyn Future<Output = Value> + Send + 'a>> {
        let fallback_text = {
            let parts: Vec<String> = segments
                .iter()
                .filter_map(|seg| match seg {
                    OneBotSegment::Text { text } if !text.trim().is_empty() => {
                        Some(text.trim().to_string())
                    }
                    _ => None,
                })
                .collect();
            if parts.is_empty() {
                label.to_string()
            } else {
                parts.join(" ")
            }
        };
        Box::pin(async move { self.send_test(chat_id, &fallback_text).await })
    }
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
            snowluma: Arc::new(SnowLumaManager::new()),
            test_send_gateway: RwLock::new(None),
        })
    }

    /// 返回脱敏的逻辑相对配置路径（P0-05：绝不暴露本机盘符或绝对路径）。
    pub fn config_path_str(&self) -> Option<String> {
        self.config_path
            .as_ref()
            .map(|_| "aurabot/config.json".to_string())
    }

    pub fn data_dir(&self) -> Option<PathBuf> {
        self.config_path
            .as_ref()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
            .or_else(|| self.personas.dir().parent().map(PathBuf::from))
    }

    /// 返回脱敏的逻辑相对数据目录名（P0-05：绝不暴露本机盘符或绝对路径）。
    pub fn data_dir_str(&self) -> Option<String> {
        self.config_path
            .as_ref()
            .and_then(|p| p.parent())
            .map(|_| "aurabot".to_string())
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
            &cfg.voice.breeze_key_file,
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
            &cfg.voice.breeze_key_file,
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
        .route("/snowluma/status", get(get_snowluma_status))
        .route("/snowluma/start", post(post_snowluma_start))
        .route("/snowluma/stop", post(post_snowluma_stop))
        .route("/snowluma/attach", post(post_snowluma_attach))
        .route(
            "/test-send",
            post(post_test_send).layer(DefaultBodyLimit::max(MAX_TEST_SEND_BODY_BYTES)),
        )
        .route("/stickers", get(get_stickers))
        .route("/turn-refs", get(get_turn_refs))
        .route("/turn-ref", get(get_turn_ref_by_query))
        .route("/modules", get(get_modules))
        .route("/modules/reload", post(post_modules_reload))
        .route("/mood", get(get_mood).post(post_mood_nudge))
        .route("/mood/nudge", post(post_mood_nudge))
        .route("/diary", get(get_diary))
        .route("/capabilities", get(get_capabilities))
        .route("/tts/test", post(post_tts_test))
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
    let usage = state.storage.summarize_usage_since(0).unwrap_or_default();

    let log_counts = state.runtime_log.counts();
    let last_err = state.runtime_log.last_error();
    let log_file = state
        .runtime_log
        .log_file_path()
        .map(|_| "aurabot.log".to_string());
    let config_present = state
        .config_path
        .as_ref()
        .map(|p| p.exists())
        .unwrap_or(false);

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
        "configPresent": config_present,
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
    match AurabotConfig::merge_from_panel_guarded(&current, &incoming) {
        Ok(merged) => {
            let next = merged.config;
            let warnings = merged.warnings;
            for note in &merged.migrated_keys {
                state.log_event("info", "config", "CONFIG_KEY_MIGRATED", note, None);
            }
            for w in &warnings {
                state.log_event("warn", "config", "CONFIG_MERGE_GUARD", w, None);
            }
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
                            "warnings": warnings,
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
                    "warnings": warnings,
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
                    "warnings": [],
                    "configPath": config_path_str,
                    "dataDir": data_dir_str,
                })),
            )
        }
    }
}

fn persona_to_api_json(doc: &PersonaDoc) -> Value {
    json!({
        "id": doc.id,
        "name": doc.name,
        "tags": doc.tags,
        "body": doc.body,
        "content": doc.body,
        "chars": doc.chars,
    })
}

async fn get_personas(State(state): State<Arc<AurabotApiState>>) -> Json<Value> {
    let current = state.config.read().persona.current.clone();
    let list: Vec<Value> = state
        .personas
        .list()
        .iter()
        .map(persona_to_api_json)
        .collect();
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
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default, alias = "content", alias = "prompt")]
    body: String,
    #[serde(default)]
    activate: bool,
}

fn slugify_persona_id(name: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if matches!(ch, '-' | '_' | ' ' | '\t') {
            if !slug.is_empty() && !prev_dash {
                slug.push('-');
                prev_dash = true;
            }
        }
    }
    let clean = safe_persona_id(slug.trim_matches('-'));
    if !clean.is_empty() {
        return clean;
    }
    // 全中文/无 ASCII 字符时生成稳定短 hash slug
    let mut hash: u32 = 2_166_136_261;
    for b in name.trim().as_bytes() {
        hash ^= u32::from(*b);
        hash = hash.wrapping_mul(16_777_619);
    }
    format!("persona-{hash:08x}")
}

async fn post_persona(
    State(state): State<Arc<AurabotApiState>>,
    Json(req): Json<SavePersonaBody>,
) -> (StatusCode, Json<Value>) {
    let config_path_str = state.config_path_str();
    let data_dir_str = state.data_dir_str();
    let resolved_id = req
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| slugify_persona_id(&req.name));

    match state
        .personas
        .save(&resolved_id, &req.name, &req.tags, &req.body)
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
                    "persona": persona_to_api_json(&doc),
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
    overrides: Option<BTreeMap<String, GroupPolicyOverride>>,
}

async fn post_groups_policy(
    State(state): State<Arc<AurabotApiState>>,
    Json(raw): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let config_path_str = state.config_path_str();
    let data_dir_str = state.data_dir_str();

    let is_wrapped = raw
        .as_object()
        .map(|m| m.contains_key("policy") || m.contains_key("overrides"))
        .unwrap_or(false);

    let mut next = state.load_disk_base_or_mem();

    if is_wrapped {
        // 借助 pre_normalize_config_json 兼容宽容类型
        let mut wrapper_for_norm = json!({ "group": {} });
        if let Some(p) = raw.get("policy") {
            if let Some(obj) = p.as_object() {
                let mut g = obj.clone();
                if let Some(ovs) = raw.get("overrides") {
                    g.insert("overrides".to_string(), ovs.clone());
                }
                wrapper_for_norm = json!({ "group": Value::Object(g) });
            }
        } else if let Some(ovs) = raw.get("overrides") {
            wrapper_for_norm = json!({ "group": { "overrides": ovs.clone() } });
        }
        pre_normalize_config_json(&mut wrapper_for_norm);

        let mut normalized_req = raw.clone();
        if let Some(grp) = wrapper_for_norm.get("group").and_then(Value::as_object) {
            if let Some(req_obj) = normalized_req.as_object_mut() {
                if let Some(p) = req_obj.get_mut("policy").and_then(Value::as_object_mut) {
                    for k in ["wakeWords", "interests", "quietHours"] {
                        if let Some(v) = grp.get(k) {
                            p.insert(k.to_string(), v.clone());
                        }
                    }
                }
                if let Some(ovs) = grp.get("overrides") {
                    if req_obj.contains_key("overrides") {
                        req_obj.insert("overrides".to_string(), ovs.clone());
                    }
                }
            }
        }

        let req: UpdateGroupPolicyBody = match serde_json::from_value(normalized_req) {
            Ok(r) => r,
            Err(err) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({
                        "ok": false,
                        "error": format!("群聊策略参数无效: {err}"),
                        "savedToDisk": false,
                        "configPath": config_path_str,
                        "dataDir": data_dir_str,
                    })),
                );
            }
        };
        if let Some(mut pol) = req.policy {
            pol.normalize();
            next.group.policy = pol;
        }
        if let Some(mut ovs) = req.overrides {
            for ov in ovs.values_mut() {
                ov.normalize();
            }
            next.group.overrides = ovs;
        }
    } else {
        // 接受裸 GroupPolicy 对象（兼容桌面/Web 面板直接提交扁平策略）
        let mut wrapped = json!({ "group": raw });
        pre_normalize_config_json(&mut wrapped);
        let group_val = wrapped.get("group").cloned().unwrap_or(Value::Null);
        match serde_json::from_value::<GroupPolicy>(group_val) {
            Ok(mut pol) => {
                pol.normalize();
                next.group.policy = pol;
            }
            Err(err) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({
                        "ok": false,
                        "error": format!("群聊策略参数无效: {err}"),
                        "savedToDisk": false,
                        "configPath": config_path_str,
                        "dataDir": data_dir_str,
                    })),
                );
            }
        }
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
    #[serde(default)]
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
    #[serde(default)]
    scene: Option<String>,
    #[serde(default)]
    is_group: Option<bool>,
    #[serde(default)]
    sender_title: Option<String>,
    #[serde(default)]
    user_id: Option<String>,
}

fn default_sim_hour() -> u8 {
    14
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TitleFilterVerdict {
    evaluated: bool,
    applies: bool,
    ignored: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    from_filtered_title: Option<String>,
    reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SimulateResponse {
    ok: bool,
    group_id: String,
    scene: String,
    relevance: f64,
    reply: bool,
    mode: String,
    reason: String,
    cleaned_reply_preview: Option<String>,
    title_filter_verdict: TitleFilterVerdict,
}

async fn post_simulate(
    State(state): State<Arc<AurabotApiState>>,
    Json(req): Json<SimulateRequest>,
) -> Json<SimulateResponse> {
    let cfg = state.config.read().clone();
    let is_group = req.is_group.unwrap_or_else(|| {
        req.scene
            .as_deref()
            .map(|s| !s.eq_ignore_ascii_case("private"))
            .unwrap_or(true)
    });
    let scene = if is_group {
        "group".to_string()
    } else {
        "private".to_string()
    };

    let cleaned_reply_preview = req.sample_reply.as_deref().map(clean_outbound_text);

    if !is_group {
        return Json(SimulateResponse {
            ok: true,
            group_id: req.group_id,
            scene,
            relevance: 1.0,
            reply: true,
            mode: "must".to_string(),
            reason: "私聊直接回复".to_string(),
            cleaned_reply_preview,
            title_filter_verdict: TitleFilterVerdict {
                evaluated: false,
                applies: false,
                ignored: false,
                from_filtered_title: None,
                reason: "私聊不触发群头衔过滤".to_string(),
            },
        });
    }

    let mut title_filter_verdict = TitleFilterVerdict {
        evaluated: false,
        applies: TitleFilter::applies(&cfg, &req.group_id),
        ignored: false,
        from_filtered_title: None,
        reason: "未传入 senderTitle / userId，跳过头衔过滤模拟".to_string(),
    };

    let has_tf_input = req
        .sender_title
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
        || req
            .user_id
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);

    if has_tf_input {
        let gid_num = req.group_id.trim().parse::<u64>().ok();
        let uid_num = req
            .user_id
            .as_deref()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(999_999);
        let mut segs = Vec::new();
        if req.mentioned && !cfg.bot_qq.is_empty() {
            segs.push(OneBotSegment::at(cfg.bot_qq.clone()));
        }
        if req.replied_to_bot {
            segs.push(OneBotSegment::reply("1"));
        }
        segs.push(OneBotSegment::text(req.text.clone()));

        let mut sim_ev = OneBotEvent {
            post_type: "message".to_string(),
            message_type: Some("group".to_string()),
            group_id: gid_num,
            user_id: Some(uid_num),
            message_id: Some(1),
            self_id: cfg.bot_qq.parse::<u64>().ok(),
            sender: Some(OneBotSender {
                user_id: Some(uid_num),
                title: req.sender_title.clone(),
                ..Default::default()
            }),
            message: segs,
            ..Default::default()
        };
        let ignored = state
            .title_filter
            .should_ignore(&cfg, &mut sim_ev, None)
            .await;
        let applies = TitleFilter::applies(&cfg, &req.group_id);
        title_filter_verdict = TitleFilterVerdict {
            evaluated: true,
            applies,
            ignored,
            from_filtered_title: sim_ev.from_filtered_title.clone(),
            reason: if !applies {
                "当前群未启用头衔过滤".to_string()
            } else if ignored {
                "命中受控头衔过滤规则，消息被拦截忽略".to_string()
            } else if sim_ev.from_filtered_title.is_some() {
                "受控头衔明确 @ 机器人，按双冷却锁放行 1 次".to_string()
            } else {
                "未命中受控头衔，正常放行".to_string()
            },
        };
    }

    let pol = policy_for(&cfg.group.policy, &cfg.group.overrides, &req.group_id);
    let recent_texts = vec![req.text.clone()];
    let rel = topic_relevance(&recent_texts, &pol.interests, 0.0);
    let now = now_millis();
    let recent_times = vec![
        now,
        now.saturating_sub(1000),
        now.saturating_sub(2000),
        now.saturating_sub(3000),
        now.saturating_sub(4000),
    ];

    if title_filter_verdict.ignored {
        return Json(SimulateResponse {
            ok: true,
            group_id: req.group_id,
            scene,
            relevance: rel,
            reply: false,
            mode: "none".to_string(),
            reason: title_filter_verdict.reason.clone(),
            cleaned_reply_preview,
            title_filter_verdict,
        });
    }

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

    Json(SimulateResponse {
        ok: true,
        group_id: req.group_id,
        scene,
        relevance: rel,
        reply: decision.reply,
        mode: format!("{:?}", decision.mode).to_ascii_lowercase(),
        reason: decision.reason,
        cleaned_reply_preview,
        title_filter_verdict,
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
        "logFile": res.log_file.as_ref().map(|_| "aurabot.log"),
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
            state.log_event(
                "info",
                "boot",
                "LOGS_CLEARED",
                "已手动清空 AuraBot 运行日志",
                None,
            );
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

fn today_start_ms(now_ms: u64) -> u64 {
    let now_local = Local::now();
    if let Some(naive_mid) = now_local.date_naive().and_hms_opt(0, 0, 0) {
        if let Some(dt) = Local.from_local_datetime(&naive_mid).earliest() {
            let ms = dt.timestamp_millis();
            if ms >= 0 {
                return ms as u64;
            }
        }
    }
    now_ms.saturating_sub(86_400_000)
}

async fn get_usage(
    State(state): State<Arc<AurabotApiState>>,
    Query(q): Query<UsageQuery>,
) -> Json<Value> {
    let now = now_millis();
    let today_since = today_start_ms(now);
    let last7d_since = now.saturating_sub(7 * 86_400_000);
    let last30d_since = now.saturating_sub(30 * 86_400_000);

    let summary = state
        .storage
        .summarize_usage_since(q.since_ms)
        .unwrap_or_default();
    let today = state
        .storage
        .summarize_usage_since(today_since)
        .unwrap_or_default();
    let last7d = state
        .storage
        .summarize_usage_since(last7d_since)
        .unwrap_or_default();
    let last30d = state
        .storage
        .summarize_usage_since(last30d_since)
        .unwrap_or_default();
    let recent = state.storage.recent_usage(q.limit).unwrap_or_default();

    Json(json!({
        "ok": true,
        "summary": summary,
        "today": today,
        "last7d": last7d,
        "last30d": last30d,
        "recent": recent,
    }))
}

async fn post_backup(State(state): State<Arc<AurabotApiState>>) -> Json<Value> {
    let pub_cfg = state.config.read().to_public();
    let personas = state.personas.list();
    let profiles = state.storage.list_profiles(500).unwrap_or_default();
    let usage = state.storage.summarize_usage_since(0).unwrap_or_default();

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

// ────────────────────────── SnowLuma 管理路由 ──────────────────────────

async fn get_snowluma_status(State(state): State<Arc<AurabotApiState>>) -> Json<Value> {
    let cfg = state.config.read().clone();
    let install = detect_install(&cfg.snowluma.dir);
    let onebot_probe = probe_onebot_config(&cfg);
    let port = if cfg.snowluma.webui_port == 0 {
        5099
    } else {
        cfg.snowluma.webui_port
    };
    let webui = check_webui(port).await;
    let managed_pid = state.snowluma.managed_pid();

    Json(json!({
        "ok": true,
        "port": port,
        "managedPid": managed_pid,
        "install": install,
        "webui": webui,
        "onebotProbe": onebot_probe,
    }))
}

async fn post_snowluma_start(
    State(state): State<Arc<AurabotApiState>>,
) -> (StatusCode, Json<Value>) {
    let cfg = state.config.read().clone();
    match state.snowluma.start_snowluma(&cfg).await {
        Ok(res) => {
            if let Some(ref preflight) = res.preflight_log {
                state.log_event("info", "snowluma", "SNOWL_PREFLIGHT", preflight, None);
            }
            state.log_event("info", "snowluma", "SNOWL_START", &res.message, None);
            (StatusCode::OK, Json(json!(res)))
        }
        Err(err) => {
            state.log_event("error", "snowluma", "SNOWL_START_ERR", &err, None);
            (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": err })),
            )
        }
    }
}

async fn post_snowluma_stop(State(state): State<Arc<AurabotApiState>>) -> Json<Value> {
    let res = state.snowluma.stop_snowluma();
    state.log_event("info", "snowluma", "SNOWL_STOP", &res.message, None);
    Json(json!(res))
}

async fn post_snowluma_attach(
    State(state): State<Arc<AurabotApiState>>,
) -> (StatusCode, Json<Value>) {
    let cfg = state.config.read().clone();
    match state.snowluma.attach_qq_processes(&cfg).await {
        Ok(res) => {
            state.log_event("info", "snowluma", "SNOWL_ATTACH", &res.message, None);
            (StatusCode::OK, Json(json!(res)))
        }
        Err(err) => {
            state.log_event("error", "snowluma", "SNOWL_ATTACH_ERR", &err, None);
            (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": err })),
            )
        }
    }
}

// ────────────────────────── 测试发消息路由 ──────────────────────────

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TestSendBody {
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    target_type: Option<String>,
    #[serde(default)]
    target_id: Option<String>,
    #[serde(default)]
    group_id: Option<String>,
    #[serde(default)]
    user_id: Option<String>,
    #[serde(default)]
    image_base64: Option<String>,
    #[serde(default)]
    allow_group_image: bool,
}

fn detect_safe_test_send_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8
        && bytes[0] == 0x89
        && bytes[1] == 0x50
        && bytes[2] == 0x4e
        && bytes[3] == 0x47
        && bytes[4] == 0x0d
        && bytes[5] == 0x0a
        && bytes[6] == 0x1a
        && bytes[7] == 0x0a
    {
        return Some("image/png");
    }
    if bytes.len() >= 3 && bytes[0] == 0xff && bytes[1] == 0xd8 && bytes[2] == 0xff {
        return Some("image/jpeg");
    }
    if bytes.len() >= 6
        && bytes[0] == b'G'
        && bytes[1] == b'I'
        && bytes[2] == b'F'
        && bytes[3] == b'8'
        && (bytes[4] == b'7' || bytes[4] == b'9')
        && bytes[5] == b'a'
    {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

fn validate_test_send_image_base64(raw: &str) -> Result<(String, usize, &'static str), &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("imageBase64 不能为空");
    }
    let payload = if trimmed
        .get(..5)
        .is_some_and(|p| p.eq_ignore_ascii_case("data:"))
    {
        let lower = trimmed.to_ascii_lowercase();
        let Some(marker_pos) = lower.find(";base64,") else {
            return Err("data URL 图片必须包含 ;base64, 标记");
        };
        &trimmed[(marker_pos + ";base64,".len())..]
    } else {
        trimmed
    };
    let compact: String = payload
        .chars()
        .filter(|c| !matches!(c, ' ' | '\t' | '\r' | '\n'))
        .collect();
    if compact.is_empty() {
        return Err("imageBase64 解码载荷为空");
    }
    if compact.len() > MAX_TEST_SEND_IMAGE_B64_CHARS {
        return Err("imageBase64 体积超出上限（最大 4 MiB）");
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(compact.as_bytes())
        .map_err(|_| "imageBase64 编码格式非法")?;
    if decoded.is_empty() {
        return Err("imageBase64 解码内容为空");
    }
    if decoded.len() > MAX_TEST_SEND_IMAGE_BYTES {
        return Err("图片字节数超出上限（最大 4 MiB）");
    }
    let mime = detect_safe_test_send_image_mime(&decoded)
        .ok_or("仅支持 PNG/JPEG/GIF/WEBP 图片魔数")?;
    Ok((compact, decoded.len(), mime))
}

async fn post_test_send(
    State(state): State<Arc<AurabotApiState>>,
    Json(req): Json<TestSendBody>,
) -> (StatusCode, Json<Value>) {
    let cfg = state.config.read().clone();

    let (is_group, target_str) = if let Some(gid) = req
        .group_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        (true, gid.to_string())
    } else if req
        .target_type
        .as_deref()
        .map(|s| s.eq_ignore_ascii_case("group"))
        .unwrap_or(false)
    {
        let tid = req
            .target_id
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        (true, tid)
    } else {
        let uid = req
            .user_id
            .as_deref()
            .or(req.target_id.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(cfg.owner_qq.trim())
            .to_string();
        (false, uid)
    };

    let Ok(target_num) = target_str.parse::<u64>() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "ok": false,
                "error": "未指定合法的目标 QQ 号或群号（且未配置 ownerQq）",
            })),
        );
    };

    let target_label = if is_group {
        format!("group:{target_num}")
    } else {
        format!("private:{target_num}")
    };

    let raw_image_b64 = req
        .image_base64
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let has_image = raw_image_b64.is_some();

    let validated_image = if let Some(raw_b64) = raw_image_b64 {
        let owner = cfg.owner_qq.trim();
        let allow_owner_private = !is_group && !owner.is_empty() && target_str == owner;
        let allow_authorized_group = is_group && req.allow_group_image;
        if !(allow_owner_private || allow_authorized_group) {
            state.log_event(
                "warn",
                "chat",
                "TEST_SEND_IMAGE_DENIED",
                &format!("拦截未授权 test-send 传图请求 -> {target_label}"),
                None,
            );
            return (
                StatusCode::FORBIDDEN,
                Json(json!({
                    "ok": false,
                    "code": "IMAGE_OWNER_PRIVATE_ONLY",
                    "error": "安全隔离：test-send 传图仅允许发送至 ownerQq 本人私聊，或显式携带 allowGroupImage=true 发往群聊",
                })),
            );
        }
        if allow_authorized_group {
            state.log_event(
                "info",
                "chat",
                "TEST_SEND_GROUP_IMAGE_ALLOWED",
                &format!("放行本机已认证自主接管群发图请求 -> {target_label}"),
                None,
            );
        }
        match validate_test_send_image_base64(raw_b64) {
            Ok(v) => Some(v),
            Err(err) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({
                        "ok": false,
                        "code": "INVALID_IMAGE_BASE64",
                        "error": err,
                    })),
                );
            }
        }
    } else {
        None
    };

    let cleaned = if has_image {
        req.text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(clean_outbound_text)
            .unwrap_or_default()
    } else {
        let raw_text = req
            .text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("AuraBot 原生测试消息");
        let c = clean_outbound_text(raw_text);
        if c.is_empty() {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": "清洗后的测试消息内容为空" })),
            );
        }
        c
    };

    let mut segments: Vec<OneBotSegment> = Vec::with_capacity(2);
    if !cleaned.is_empty() {
        segments.push(OneBotSegment::text(cleaned.clone()));
    }
    let (image_bytes, image_mime) = if let Some((clean_b64, img_len, img_mime)) = validated_image {
        segments.push(OneBotSegment::image(format!("base64://{clean_b64}")));
        (Some(img_len), Some(img_mime))
    } else {
        (None, None)
    };
    let summary_label = if cleaned.is_empty() {
        "[图片]".to_string()
    } else {
        cleaned.clone()
    };

    if cfg.dry_run {
        state.log_event(
            "info",
            "chat",
            "TEST_SEND_DRY_RUN",
            &format!("试运行拦截测试消息 -> {target_label}"),
            Some(&summary_label),
        );
        let mut resp = json!({
            "ok": true,
            "dryRun": true,
            "sent": false,
            "target": target_label,
            "cleanedText": cleaned,
            "imageAttached": has_image,
            "message": "当前处于试运行模式（dryRun=true），未实际发出",
        });
        if let Some(len) = image_bytes {
            resp["imageBytes"] = json!(len);
        }
        if let Some(mime) = image_mime {
            resp["imageMime"] = json!(mime);
        }
        return (StatusCode::OK, Json(resp));
    }

    let test_gateway = { state.test_send_gateway.read().clone() };
    if let Some(gateway) = test_gateway {
        let chat_id = if is_group {
            format!("group:{target_num}")
        } else {
            format!("private:{target_num}")
        };
        let result = gateway
            .send_test_segments(&chat_id, &segments, &summary_label)
            .await;
        let delivery = result
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or("unconfirmed");
        let external_id = result
            .get("externalMessageId")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty());
        let core_outbox = result.get("coreOutbox").and_then(Value::as_bool) == Some(true);
        let has_delivery_id = if core_outbox {
            external_id.is_some()
        } else {
            result.get("messageId").and_then(Value::as_i64).is_some()
        };
        let sent = delivery == "sent" && has_delivery_id;
        let public_state = if sent {
            "sent"
        } else if delivery == "queued" {
            "queued"
        } else {
            "unconfirmed"
        };
        let mut body = json!({
            "ok": true, "dryRun": false, "sent": sent, "state": public_state,
            "target": target_label, "cleanedText": cleaned,
            "imageAttached": has_image,
            "imageSent": has_image && sent,
        });
        if let Some(len) = image_bytes {
            body["imageBytes"] = json!(len);
        }
        if let Some(mime) = image_mime {
            body["imageMime"] = json!(mime);
        }
        if let Some(id) = external_id {
            body["externalMessageId"] = json!(id);
        }
        if !core_outbox {
            if let Some(id) = result.get("messageId") {
                body["messageId"] = id.clone();
            }
        }
        if !sent {
            body["reason"] = result
                .get("reason")
                .cloned()
                .unwrap_or_else(|| json!("delivery_not_confirmed"));
        }
        return (StatusCode::OK, Json(body));
    }

    let client = OneBotClient::new(
        cfg.effective_http_url(),
        cfg.effective_ws_url(),
        cfg.effective_http_token(),
        cfg.effective_ws_token(),
    );
    let send_res = if is_group {
        client.send_group_msg(target_num, &segments).await
    } else {
        client.send_private_msg(target_num, &segments).await
    };

    match send_res {
        Ok(mid) => {
            state.log_event(
                "info",
                "chat",
                "TEST_SEND_OK",
                &format!("测试消息已发送至 {target_label} (message_id={mid})"),
                None,
            );
            let mut resp = json!({
                "ok": true,
                "dryRun": false,
                "sent": true,
                "messageId": mid,
                "target": target_label,
                "cleanedText": cleaned,
                "imageAttached": has_image,
                "imageSent": has_image,
            });
            if let Some(len) = image_bytes {
                resp["imageBytes"] = json!(len);
            }
            if let Some(mime) = image_mime {
                resp["imageMime"] = json!(mime);
            }
            (StatusCode::OK, Json(resp))
        }
        Err(err) => {
            let safe_err = redact_secrets(
                &err.to_string(),
                &[cfg.effective_http_token(), cfg.effective_ws_token()],
            );
            state.log_event("error", "chat", "TEST_SEND_ERR", &safe_err, None);
            (
                StatusCode::BAD_GATEWAY,
                Json(json!({
                    "ok": false,
                    "dryRun": false,
                    "sent": false,
                    "target": target_label,
                    "error": safe_err,
                })),
            )
        }
    }
}

// ────────────────────────── Stickers / Mood / Diary / Modules / TTS ──────────────────────────

async fn get_stickers(State(state): State<Arc<AurabotApiState>>) -> Json<Value> {
    let dir = state
        .data_dir()
        .map(|d| d.join("stickers"))
        .unwrap_or_else(|| PathBuf::from("stickers"));
    let lib = StickerLibrary::load(&dir);
    Json(json!({
        "ok": true,
        "count": lib.len(),
        "dir": dir.display().to_string(),
        "items": lib.items(),
    }))
}

fn build_native_modules_list(cfg: &AurabotConfig) -> Vec<Value> {
    let module_enabled = |id: &str, default_on: bool| -> bool {
        cfg.modules.get(id).map(|m| m.enabled).unwrap_or(default_on)
    };
    let health = CapabilityHealth::probe_from_config(cfg);
    let slot_status = |enabled: bool, env_key: &str| -> (bool, &'static str) {
        if !enabled {
            return (false, "disabled");
        }
        let has_url = std::env::var(env_key)
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false);
        if has_url {
            (true, "ready")
        } else {
            (true, "unconfigured")
        }
    };
    let (li_on, li_st) = slot_status(cfg.local.image, "AURABOT_LOCAL_IMAGE_URL");
    let (lt_on, lt_st) = slot_status(cfg.local.tts, "AURABOT_LOCAL_TTS_URL");
    let (la_on, la_st) = slot_status(cfg.local.asr, "AURABOT_LOCAL_ASR_URL");
    let (ls_on, ls_st) = slot_status(cfg.local.song, "AURABOT_LOCAL_SONG_URL");
    let (lv_on, lv_st) = slot_status(cfg.local.video, "AURABOT_LOCAL_VIDEO_URL");

    let defs: &[(&str, &str, &str, bool, &str)] = &[
        ("inbound", "入站事件解析器", "chat", true, "ready"),
        ("access", "白名单与四档权限控制", "chat", true, "ready"),
        ("commands", "QQ 斜杠命令引擎", "chat", true, "ready"),
        (
            "title-filter",
            "鱼头衔双冷却防互刷",
            "chat",
            cfg.title_filter.enabled,
            if cfg.title_filter.enabled {
                "ready"
            } else {
                "disabled"
            },
        ),
        ("group-policy", "群聊策略与单群覆盖", "chat", true, "ready"),
        ("reply-parser", "回复气泡与多媒体拆分", "chat", true, "ready"),
        ("outbound-guard", "出站防泄露与乒乓链斩断", "chat", true, "ready"),
        (
            "voice",
            "语音合成与转写（10 引擎 TTS + SenseVoice/Core ASR）",
            "media",
            cfg.voice.enabled,
            if !cfg.voice.enabled {
                "disabled"
            } else if health.voice_ready {
                "ready"
            } else {
                "unconfigured"
            },
        ),
        (
            "imagegen",
            "生图（openai/custom/codex/local.image）",
            "media",
            cfg.image_gen.enabled || cfg.local.image,
            if !(cfg.image_gen.enabled || cfg.local.image) {
                "disabled"
            } else if health.imagegen_ready {
                "ready"
            } else {
                "unconfigured"
            },
        ),
        (
            "stickers",
            "本地表情库（采集与概率回应）",
            "companion",
            cfg.stickers.enabled,
            if cfg.stickers.enabled {
                "ready"
            } else {
                "disabled"
            },
        ),
        (
            "mood",
            "统一情绪状态机桥接（Core SSOT）",
            "companion",
            cfg.mood.enabled,
            if cfg.mood.enabled {
                "ready"
            } else {
                "disabled"
            },
        ),
        (
            "diary",
            "日记定时调度器（消费统一情绪状态）",
            "companion",
            cfg.diary.enabled,
            if cfg.diary.enabled {
                "ready"
            } else {
                "disabled"
            },
        ),
        (
            "memory",
            "轻量索引记忆库与定时整合",
            "companion",
            cfg.memory.enabled,
            if cfg.memory.enabled {
                "ready"
            } else {
                "disabled"
            },
        ),
        (
            "speak-up",
            "主动搭话调度器（限流与安静时段）",
            "companion",
            cfg.speak_up.enabled,
            if cfg.speak_up.enabled {
                "ready"
            } else {
                "disabled"
            },
        ),
        (
            "approval",
            "QQ 审批与超时回退",
            "core",
            cfg.approval_via_qq,
            if cfg.approval_via_qq {
                "ready"
            } else {
                "disabled"
            },
        ),
        (
            "bili",
            "B 站匿名只读桥接（bili-builtin.mjs）",
            "bridge",
            cfg.bili.enabled,
            if !cfg.bili.enabled {
                "disabled"
            } else if health.bili_ready {
                "ready"
            } else {
                "unconfigured"
            },
        ),
        (
            "douyin",
            "抖音只读桥接适配器",
            "bridge",
            cfg.douyin.enabled,
            if !cfg.douyin.enabled {
                "disabled"
            } else if health.douyin_ready {
                "ready"
            } else {
                "unconfigured"
            },
        ),
        (
            "song",
            "点歌翻唱（local.song 槽位）",
            "bridge",
            cfg.song.enabled,
            if !cfg.song.enabled {
                "disabled"
            } else if health.song_ready {
                "ready"
            } else {
                "unconfigured"
            },
        ),
        (
            "qzone_social",
            "QQ 空间受控桥接（OneBot/SnowLuma）",
            "bridge",
            cfg.qzone_social.enabled,
            if !cfg.qzone_social.enabled {
                "disabled"
            } else if health.qzone_ready {
                "ready"
            } else {
                "disconnected"
            },
        ),
        ("local-image", "本地槽位 local.image", "local", li_on, li_st),
        ("local-tts", "本地槽位 local.tts", "local", lt_on, lt_st),
        ("local-asr", "本地槽位 local.asr", "local", la_on, la_st),
        ("local-song", "本地槽位 local.song", "local", ls_on, ls_st),
        ("local-video", "本地槽位 local.video", "local", lv_on, lv_st),
        (
            "snowluma",
            "SnowLuma 进程与 QQ 注入管理",
            "gateway",
            cfg.gateway == "snowluma",
            if cfg.gateway == "snowluma" {
                "ready"
            } else {
                "disabled"
            },
        ),
        ("persona", "多节人设卡与社交隔离", "core", true, "ready"),
        ("storage", "SQLite 流水与用量账本", "core", true, "ready"),
    ];

    defs.iter()
        .map(|&(id, name, category, base_on, base_status)| {
            let enabled = module_enabled(id, base_on);
            let status = if !enabled { "disabled" } else { base_status };
            json!({
                "id": id,
                "name": name,
                "category": category,
                "engine": "rust-native",
                "enabled": enabled,
                "status": status,
            })
        })
        .collect()
}

async fn get_modules(State(state): State<Arc<AurabotApiState>>) -> Json<Value> {
    let cfg = state.config.read();
    let modules = build_native_modules_list(&cfg);
    Json(json!({
        "ok": true,
        "engine": "rust-native",
        "count": modules.len(),
        "modules": modules,
    }))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ModulesReloadBody {
    id: Option<String>,
}

async fn post_modules_reload(
    State(state): State<Arc<AurabotApiState>>,
    body: axum::body::Bytes,
) -> (StatusCode, Json<Value>) {
    let req: ModulesReloadBody = if body.is_empty() {
        ModulesReloadBody::default()
    } else {
        match serde_json::from_slice::<ModulesReloadBody>(&body) {
            Ok(parsed) => parsed,
            Err(err) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({
                        "ok": false,
                        "code": "INVALID_RELOAD_BODY",
                        "error": format!("解析 /modules/reload 请求体失败: {err}"),
                    })),
                );
            }
        }
    };

    let target_id = req
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    if let Some(ref path) = state.config_path {
        if path.exists() {
            if let Ok(loaded) = AurabotConfig::load_from_path(path) {
                *state.config.write() = loaded;
            }
        }
    }

    if let Some(ref mod_id) = target_id {
        if mod_id == "title-filter" {
            state.title_filter.clear();
        }
        let cfg = state.config.read();
        let modules = build_native_modules_list(&cfg);
        drop(cfg);
        let found = modules
            .into_iter()
            .find(|m| m.get("id").and_then(Value::as_str) == Some(mod_id.as_str()));
        let Some(module) = found else {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({
                    "ok": false,
                    "code": "MODULE_NOT_FOUND",
                    "moduleId": mod_id,
                    "error": format!("未找到能力模块: {mod_id}"),
                })),
            );
        };
        state.log_event(
            "info",
            "modules",
            "MODULE_RELOADED",
            &format!("已按需重载单个能力模块: {mod_id}"),
            None,
        );
        return (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "reloaded": true,
                "scope": "single",
                "moduleId": mod_id,
                "engine": "rust-native",
                "module": module,
            })),
        );
    }

    state.title_filter.clear();
    let cfg = state.config.read();
    let modules = build_native_modules_list(&cfg);
    drop(cfg);
    state.log_event(
        "info",
        "modules",
        "MODULES_RELOADED",
        "已刷新全部 Rust 原生能力模块状态并清理头衔缓存",
        None,
    );
    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "reloaded": true,
            "scope": "all",
            "engine": "rust-native",
            "count": modules.len(),
            "modules": modules,
        })),
    )
}

async fn get_mood(State(state): State<Arc<AurabotApiState>>) -> Json<Value> {
    let cfg = state.config.read().clone();
    let mood_path = state
        .data_dir()
        .map(|d| resolve_unified_mood_path(&d))
        .unwrap_or_else(|| PathBuf::from("companion-mood.json"));
    let store = UnifiedEmotionStore::new(&mood_path);
    let snap = store.snapshot(&cfg, now_millis());
    Json(json!({
        "ok": true,
        "source": snap.source,
        "mood": snap,
    }))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct MoodNudgeBody {
    delta: Option<i32>,
    reason: Option<String>,
    text: Option<String>,
}

async fn post_mood_nudge(
    State(state): State<Arc<AurabotApiState>>,
    Json(req): Json<MoodNudgeBody>,
) -> (StatusCode, Json<Value>) {
    let cfg = state.config.read().clone();
    let mood_path = state
        .data_dir()
        .map(|d| resolve_unified_mood_path(&d))
        .unwrap_or_else(|| PathBuf::from("companion-mood.json"));
    let store = UnifiedEmotionStore::new(&mood_path);
    let now = now_millis();

    let res = if let Some(delta) = req.delta {
        let reason = req.reason.as_deref().unwrap_or("api-nudge");
        store.nudge(delta, reason, cfg.mood.half_life_hours, now).map(Some)
    } else if let Some(ref text) = req.text {
        store.observe(text, cfg.mood.half_life_hours, now)
    } else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "ok": false,
                "code": "MOOD_NUDGE_EMPTY",
                "error": "需要提供 delta 或 text",
            })),
        );
    };

    match res {
        Ok(_) => {
            let snap = store.snapshot(&cfg, now);
            (
                StatusCode::OK,
                Json(json!({
                    "ok": true,
                    "source": snap.source,
                    "mood": snap,
                })),
            )
        }
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({
                "ok": false,
                "code": "MOOD_WRITE_ERROR",
                "error": format!("写入统一情绪状态失败: {err}"),
            })),
        ),
    }
}

async fn get_capabilities(State(state): State<Arc<AurabotApiState>>) -> Json<Value> {
    let cfg = state.config.read().clone();
    let health = CapabilityHealth::probe_from_config(&cfg);
    let slot_env = |enabled: bool, key: &str| {
        let configured = std::env::var(key)
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false);
        json!({
            "enabled": enabled,
            "configured": configured,
            "ready": enabled && configured,
            "envKey": key,
            "state": if !enabled { "disabled" } else if configured { "ready" } else { "unconfigured" },
        })
    };
    Json(json!({
        "ok": true,
        "emotionSource": "agentsoul-core-emotion",
        "bridges": {
            "bili": { "enabled": cfg.bili.enabled, "ready": health.bili_ready, "mode": "anonymous-readonly-builtin" },
            "douyin": { "enabled": cfg.douyin.enabled, "ready": health.douyin_ready, "mode": "readonly-bridge" },
            "song": { "enabled": cfg.song.enabled, "ready": health.song_ready, "slot": "local.song" },
            "qzone_social": { "enabled": cfg.qzone_social.enabled, "ready": health.qzone_ready, "mode": "onebot-outbox" },
        },
        "localSlots": {
            "image": slot_env(cfg.local.image, "AURABOT_LOCAL_IMAGE_URL"),
            "tts": slot_env(cfg.local.tts, "AURABOT_LOCAL_TTS_URL"),
            "asr": slot_env(cfg.local.asr, "AURABOT_LOCAL_ASR_URL"),
            "song": slot_env(cfg.local.song, "AURABOT_LOCAL_SONG_URL"),
            "video": slot_env(cfg.local.video, "AURABOT_LOCAL_VIDEO_URL"),
        }
    }))
}

async fn get_diary(State(state): State<Arc<AurabotApiState>>) -> Json<Value> {
    let cfg = state.config.read().clone();
    let diary_path = state
        .data_dir()
        .map(|d| d.join("diary.json"))
        .unwrap_or_else(|| PathBuf::from("diary.json"));
    let store = DiaryStore::new(&diary_path);
    let st = store.load();
    Json(json!({
        "ok": true,
        "enabled": cfg.diary.enabled,
        "config": cfg.diary,
        "state": st,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TtsTestBody {
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    engine: Option<String>,
    #[serde(default)]
    voice: Option<String>,
    #[serde(default)]
    rate: Option<String>,
    #[serde(default)]
    pitch: Option<String>,
    #[serde(default)]
    breeze_mode: Option<String>,
    #[serde(default)]
    breeze_url: Option<String>,
    #[serde(default)]
    breeze_voice_id: Option<String>,
    #[serde(default)]
    breeze_voice_id_en: Option<String>,
    #[serde(default)]
    breeze_voice_id_ja: Option<String>,
    #[serde(default)]
    http_url_template: Option<String>,
    #[serde(default)]
    breeze_key_file: Option<String>,
}

fn url_is_loopback_origin(raw: &str) -> bool {
    let Ok(u) = url::Url::parse(raw.trim()) else {
        return false;
    };
    if !matches!(u.scheme(), "http" | "https") {
        return false;
    }
    matches!(
        u.host_str().map(|h| h.to_ascii_lowercase()).as_deref(),
        Some("127.0.0.1" | "localhost" | "::1" | "[::1]")
    )
}

fn url_same_origin(a: &str, b: &str) -> bool {
    let (Ok(ua), Ok(ub)) = (url::Url::parse(a.trim()), url::Url::parse(b.trim())) else {
        return false;
    };
    ua.scheme() == ub.scheme()
        && ua.host_str() == ub.host_str()
        && ua.port_or_known_default() == ub.port_or_known_default()
}

async fn post_tts_test(
    State(state): State<Arc<AurabotApiState>>,
    Json(req): Json<TtsTestBody>,
) -> (StatusCode, Json<Value>) {
    let mut cfg = state.config.read().clone();
    if let Some(ref eng) = req.engine {
        if !eng.trim().is_empty() {
            cfg.voice.engine = eng.trim().to_string();
        }
    }
    if let Some(ref v) = req.voice {
        if !v.trim().is_empty() {
            cfg.voice.voice = v.trim().to_string();
            if cfg.voice.breeze_voice_id.is_empty() {
                cfg.voice.breeze_voice_id = v.trim().to_string();
            }
        }
    }
    if let Some(ref r) = req.rate {
        if !r.trim().is_empty() {
            cfg.voice.rate = r.trim().to_string();
        }
    }
    if let Some(ref p) = req.pitch {
        if !p.trim().is_empty() {
            cfg.voice.pitch = p.trim().to_string();
        }
    }
    if let Some(ref bm) = req.breeze_mode {
        let trimmed = bm.trim();
        if !trimmed.is_empty() {
            let norm = trimmed.to_ascii_lowercase();
            if !matches!(norm.as_str(), "cloud" | "local") {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({
                        "ok": false,
                        "code": "TTS_PREVIEW_INVALID_BREEZE_MODE",
                        "error": "预览试听 breezeMode 仅支持 cloud 或 local",
                    })),
                );
            }
            cfg.voice.breeze_mode = norm;
        }
    }
    cfg.voice.breeze_mode = cfg.voice.breeze_mode.trim().to_ascii_lowercase();
    if !matches!(cfg.voice.breeze_mode.as_str(), "cloud" | "local") {
        cfg.voice.breeze_mode = "cloud".to_string();
    }
    if let Some(ref bu) = req.breeze_url {
        let cand = bu.trim();
        if !cand.is_empty() && cand != cfg.voice.breeze_url.trim() {
            let is_local_mode = cfg.voice.breeze_mode == "local";
            let is_loopback = url_is_loopback_origin(cand);
            let same_origin = url_same_origin(cand, cfg.voice.breeze_url.trim());
            if !same_origin && !(is_local_mode && is_loopback) {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({
                        "ok": false,
                        "code": "TTS_PREVIEW_ORIGIN_OVERRIDE_FORBIDDEN",
                        "error": "预览试听禁止临时覆盖非同源的 breezeUrl（仅 local 模式允许本机回环地址；请先保存配置）",
                    })),
                );
            }
            cfg.voice.breeze_url = cand.to_string();
        }
    }
    if let Some(ref vid) = req.breeze_voice_id {
        if !vid.trim().is_empty() {
            cfg.voice.breeze_voice_id = vid.trim().to_string();
        }
    }
    if let Some(ref vid_en) = req.breeze_voice_id_en {
        if !vid_en.trim().is_empty() {
            cfg.voice.breeze_voice_id_en = vid_en.trim().to_string();
        }
    }
    if let Some(ref vid_ja) = req.breeze_voice_id_ja {
        if !vid_ja.trim().is_empty() {
            cfg.voice.breeze_voice_id_ja = vid_ja.trim().to_string();
        }
    }
    if let Some(ref tpl) = req.http_url_template {
        let cand = tpl.trim();
        if !cand.is_empty() && cand != cfg.voice.http_url_template.trim() {
            let is_loopback = url_is_loopback_origin(cand);
            let same_origin = url_same_origin(cand, cfg.voice.http_url_template.trim());
            if !same_origin && !is_loopback {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({
                        "ok": false,
                        "code": "TTS_PREVIEW_ORIGIN_OVERRIDE_FORBIDDEN",
                        "error": "预览试听禁止临时覆盖非本机或跨源的 httpUrlTemplate（请先保存配置）",
                    })),
                );
            }
            cfg.voice.http_url_template = cand.to_string();
        }
    }
    if let Some(ref kf) = req.breeze_key_file {
        let cand = kf.trim();
        if !cand.is_empty() && cand != cfg.voice.breeze_key_file.trim() {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "ok": false,
                    "code": "TTS_PREVIEW_KEY_FILE_OVERRIDE_FORBIDDEN",
                    "error": "预览试听禁止临时覆盖 breezeKeyFile（请先在配置中保存密钥文件路径）",
                })),
            );
        }
    }
    cfg.normalize();

    let text = req
        .text
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("你好呀，这是一段 AuraBot 原生语音合成测试。");

    let out_dir = state
        .data_dir()
        .map(|d| d.join("voice-cache"))
        .unwrap_or_else(|| std::env::temp_dir().join("aurabot-voice-cache"));

    match synthesize_speech(&cfg, text, &out_dir).await {
        Ok(res) => {
            state.log_event(
                "info",
                "voice",
                "TTS_TEST_OK",
                &format!(
                    "TTS 测试成功（engine={}, lang={}, bytes={}）",
                    res.engine, res.lang, res.bytes
                ),
                None,
            );
            (
                StatusCode::OK,
                Json(json!({
                    "ok": true,
                    "engine": res.engine,
                    "voice": res.voice,
                    "lang": res.lang,
                    "bytes": res.bytes,
                    "format": res.format,
                    "file": res.file.display().to_string(),
                })),
            )
        }
        Err(err) => {
            let code = err.code();
            let safe_err = redact_secrets(&err.to_string(), &[&cfg.voice.breeze_key_file]);
            state.log_event("error", "voice", "TTS_TEST_ERR", &safe_err, Some(code));
            (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "ok": false,
                    "code": code,
                    "error": safe_err,
                })),
            )
        }
    }
}

// ────────────────────────── 只读入站参考图（turn-refs）查询 ──────────────────────────

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TurnRefsListQuery {
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TurnRefTokenQuery {
    #[serde(default)]
    token: String,
}

fn is_valid_turn_ref_token(tok: &str) -> bool {
    let t = tok.trim();
    t.len() >= 8
        && t.len() <= 64
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

async fn get_turn_refs(
    State(state): State<Arc<AurabotApiState>>,
    Query(q): Query<TurnRefsListQuery>,
) -> Json<Value> {
    let limit = q.limit.unwrap_or(20).clamp(1, 100);
    let mut items: Vec<(u64, Value)> = Vec::new();
    if let Some(dir) = state.data_dir() {
        let refs_dir = dir.join("cache").join("turn-refs");
        if let Ok(rd) = std::fs::read_dir(&refs_dir) {
            for entry in rd.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if !is_valid_turn_ref_token(stem) {
                    continue;
                }
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp") {
                    continue;
                }
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                let modified_ms = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                items.push((
                    modified_ms,
                    json!({
                        "token": stem,
                        "ext": ext,
                        "bytes": meta.len(),
                        "modifiedMs": modified_ms,
                    }),
                ));
            }
        }
    }
    items.sort_by(|a, b| b.0.cmp(&a.0));
    let out: Vec<Value> = items.into_iter().take(limit).map(|(_, v)| v).collect();
    Json(json!({
        "ok": true,
        "count": out.len(),
        "items": out,
    }))
}

async fn get_turn_ref_by_query(
    State(state): State<Arc<AurabotApiState>>,
    Query(q): Query<TurnRefTokenQuery>,
) -> (StatusCode, Json<Value>) {
    let tok = q.token.trim();
    if !is_valid_turn_ref_token(tok) {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({
                "ok": false,
                "code": "TURN_REF_NOT_FOUND",
                "error": "非法的参考图 token 或缓存已过期",
            })),
        );
    }
    let Some(dir) = state.data_dir() else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({
                "ok": false,
                "code": "TURN_REF_NOT_FOUND",
                "error": "未配置 AuraBot 数据目录",
            })),
        );
    };
    let Some(img) = load_turn_ref_image_by_token(&dir, tok) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({
                "ok": false,
                "code": "TURN_REF_NOT_FOUND",
                "error": "参考图不存在或已过期",
            })),
        );
    };
    let b64 = base64::engine::general_purpose::STANDARD.encode(&img.bytes);
    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "token": tok,
            "filename": img.filename,
            "mime": img.mime,
            "bytes": img.bytes.len(),
            "base64": b64,
        })),
    )
}
