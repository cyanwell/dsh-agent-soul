//! 纯 Rust SnowLuma 生命周期与 QQ 进程注入管理器。
//!
//! 职责：
//! - [`detect_install`]：检测 SnowLuma 目录是否有效（纯 ASCII 路径、`index.mjs`、`node.exe`、版本号）并在缺失时探测常见目录，失败时透出全部尝试路径；
//! - [`probe_onebot_config`]：启动前探测 SnowLuma OneBot 配置文件（支持 `onebot_<uin>.json` / `onebot_*.json` / `onebot.json`），未找到时输出尝试过的全部候选目录、文件名模式与字段名；
//! - [`check_webui`]：检查本机 `http://127.0.0.1:{port}/api/status` WebUI 存活状态；
//! - [`SnowLumaManager::start_snowluma`]：带单实例端口检查的后台无弹窗分离进程启动（Windows `CREATE_NO_WINDOW | DETACHED_PROCESS`），短暂探测（≤2.5s）防代理 502 超时；
//! - [`SnowLumaManager::stop_snowluma`]：安全停止本管理器拉起的 SnowLuma 进程；
//! - [`SnowLumaManager::attach_qq_processes`]：登录 `http://127.0.0.1:{port}/api/login`（带缓存 + 401/Token expired 自动清空重登 1 次）→ 拉取 `/api/processes`（兼容 `list` / `processes` / 顶层数组）→
//!   仅向未注入的 `QQ.exe` 目标进程调用 `/api/processes/{pid}/load`（全程脱敏，不泄露密码与 Bearer token）。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::{redact_secrets, AurabotConfig};

const WEBUI_TOKEN_TTL_SECS: u64 = 30 * 60;

#[derive(Debug, Clone)]
pub struct CachedWebUiToken {
    pub token: String,
    pub password: String,
    pub base_url: String,
    pub obtained_at: Instant,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnowLumaInstallInfo {
    pub installed: bool,
    pub dir: String,
    pub entry: String,
    pub node_exe: String,
    pub version: String,
    pub auto_discovered: bool,
    #[serde(default)]
    pub tried_dirs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnowLumaOneBotProbeReport {
    pub found: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_path: Option<String>,
    #[serde(default)]
    pub http_url: String,
    #[serde(default)]
    pub ws_url: String,
    pub has_http_token: bool,
    pub has_ws_token: bool,
    pub tried_dirs: Vec<String>,
    pub tried_patterns: Vec<String>,
    pub tried_fields: Vec<String>,
    pub diagnostic_log: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnowLumaWebUiProbe {
    pub running: bool,
    pub port: u16,
    pub status_code: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnowLumaStartResult {
    pub ok: bool,
    pub started: bool,
    pub ready: bool,
    pub already_running: bool,
    /// `"ready"` 或 `"starting"`（冷启动中非阻塞快速返回，防止上游代理 502 超时）。
    pub status: String,
    pub pid: Option<u32>,
    pub dir: String,
    pub port: u16,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preflight_log: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnowLumaStopResult {
    pub ok: bool,
    pub stopped_pid: Option<u32>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnowLumaProcessSummary {
    pub pid: u64,
    pub name: String,
    pub uin: String,
    pub loaded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnowLumaAttachResult {
    pub ok: bool,
    pub attached_pids: Vec<u64>,
    pub skipped_pids: Vec<u64>,
    pub processes: Vec<SnowLumaProcessSummary>,
    pub message: String,
}

fn read_json_file(path: &Path) -> Option<Value> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(raw.trim_start_matches('\u{FEFF}')).ok()
}

fn inspect_dir(dir: &str) -> Result<(PathBuf, String, String), String> {
    let trimmed = dir.trim();
    if trimmed.is_empty() {
        return Err("尚未配置 SnowLuma 目录".to_string());
    }
    if !trimmed.is_ascii() {
        return Err(
            "SnowLuma 目录包含非 ASCII 字符，请使用纯英文路径（例如 C:\\Aurabot\\snowluma）"
                .to_string(),
        );
    }
    let root = PathBuf::from(trimmed);
    let entry = root.join("index.mjs");
    if !entry.exists() {
        return Err(format!("在 {} 中未找到 index.mjs", root.display()));
    }
    let node_exe = {
        let bundled = root.join("node.exe");
        if bundled.exists() {
            bundled.display().to_string()
        } else {
            String::new()
        }
    };
    let version = read_json_file(&root.join("release.json"))
        .and_then(|v| {
            v.get("version")
                .and_then(Value::as_str)
                .map(ToString::to_string)
        })
        .or_else(|| {
            read_json_file(&root.join("package.json")).and_then(|v| {
                v.get("version")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
            })
        })
        .unwrap_or_else(|| "?".to_string());
    Ok((entry, node_exe, version))
}

fn default_candidates() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(env_dir) = std::env::var("SNOWLUMA_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            out.push(trimmed.to_string());
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let trimmed = home.trim();
        if !trimmed.is_empty() {
            out.push(
                PathBuf::from(trimmed)
                    .join(".dsh")
                    .join("snowluma")
                    .display()
                    .to_string(),
            );
            out.push(
                PathBuf::from(trimmed)
                    .join("snowluma")
                    .display()
                    .to_string(),
            );
        }
    }
    out.push(r"C:\Aurabot\snowluma".to_string());
    out
}

/// 检测 SnowLuma 安装状态（若配置目录无效会自动尝试常见路径，并在未找到时透出尝试过的全部候选目录）。
pub fn detect_install(dir: &str) -> SnowLumaInstallInfo {
    let mut tried_dirs = Vec::new();
    let trimmed = dir.trim();
    if !trimmed.is_empty() {
        tried_dirs.push(trimmed.to_string());
    }

    match inspect_dir(dir) {
        Ok((entry, node_exe, version)) => SnowLumaInstallInfo {
            installed: true,
            dir: trimmed.to_string(),
            entry: entry.display().to_string(),
            node_exe,
            version,
            auto_discovered: false,
            tried_dirs,
            reason: None,
        },
        Err(direct_reason) => {
            let direct_low = trimmed.to_ascii_lowercase();
            for cand in default_candidates() {
                if cand.to_ascii_lowercase() == direct_low {
                    continue;
                }
                tried_dirs.push(cand.clone());
                if let Ok((entry, node_exe, version)) = inspect_dir(&cand) {
                    return SnowLumaInstallInfo {
                        installed: true,
                        dir: cand,
                        entry: entry.display().to_string(),
                        node_exe,
                        version,
                        auto_discovered: true,
                        tried_dirs,
                        reason: None,
                    };
                }
            }
            let detail = format!(
                "{direct_reason}（已尝试候选目录：[{}]）",
                tried_dirs.join(", ")
            );
            SnowLumaInstallInfo {
                installed: false,
                dir: trimmed.to_string(),
                entry: String::new(),
                node_exe: String::new(),
                version: String::new(),
                auto_discovered: false,
                tried_dirs,
                reason: Some(detail),
            }
        }
    }
}

fn normalize_local_host(host: Option<&str>) -> String {
    let h = host.unwrap_or("").trim();
    if h.is_empty() || h == "0.0.0.0" || h == "::" || h == "[::]" {
        "127.0.0.1".to_string()
    } else {
        h.to_string()
    }
}

fn pick_enabled_entry(arr: Option<&Vec<Value>>) -> Option<&Value> {
    let list = arr?;
    list.iter()
        .find(|x| x.get("enable").and_then(Value::as_bool) != Some(false))
        .or_else(|| list.first())
}

fn parse_onebot_endpoints_from_json(raw: &Value) -> (String, String, bool, bool) {
    let nets = raw
        .get("networks")
        .or_else(|| raw.get("network"))
        .and_then(Value::as_object);

    let h = nets.and_then(|n| pick_enabled_entry(n.get("httpServers").and_then(Value::as_array)));
    let w = nets.and_then(|n| {
        pick_enabled_entry(
            n.get("wsServers")
                .or_else(|| n.get("websocketServers"))
                .and_then(Value::as_array),
        )
    });

    let http_url = h
        .and_then(|x| {
            if let Some(port) = x.get("port").and_then(Value::as_u64).filter(|&p| p > 0) {
                let host = normalize_local_host(x.get("host").and_then(Value::as_str));
                let p = x.get("path").and_then(Value::as_str).unwrap_or("");
                let suffix = if p.is_empty() || p == "/" { "" } else { p };
                Some(format!("http://{host}:{port}{suffix}"))
            } else {
                x.get("url")
                    .and_then(Value::as_str)
                    .map(|s| s.trim().trim_end_matches('/').to_string())
                    .filter(|s| !s.is_empty())
            }
        })
        .or_else(|| {
            raw.get("httpUrl")
                .or_else(|| raw.get("http_url"))
                .and_then(Value::as_str)
                .map(|s| s.trim().trim_end_matches('/').to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_default();

    let ws_url = w
        .and_then(|x| {
            if let Some(port) = x.get("port").and_then(Value::as_u64).filter(|&p| p > 0) {
                let host = normalize_local_host(x.get("host").and_then(Value::as_str));
                let p = x.get("path").and_then(Value::as_str).unwrap_or("/");
                let norm_path = if p.starts_with('/') {
                    p.to_string()
                } else {
                    format!("/{p}")
                };
                Some(format!("ws://{host}:{port}{norm_path}"))
            } else {
                x.get("url")
                    .and_then(Value::as_str)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            }
        })
        .or_else(|| {
            raw.get("wsUrl")
                .or_else(|| raw.get("ws_url"))
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_default();

    let has_http_token = h
        .and_then(|x| {
            x.get("accessToken")
                .or_else(|| x.get("token"))
                .or_else(|| x.get("access_token"))
                .and_then(Value::as_str)
        })
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);

    let has_ws_token = w
        .and_then(|x| {
            x.get("accessToken")
                .or_else(|| x.get("token"))
                .or_else(|| x.get("access_token"))
                .and_then(Value::as_str)
        })
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);

    (http_url, ws_url, has_http_token, has_ws_token)
}

/// 启动前探测 SnowLuma OneBot 配置文件与地址（P6 透明诊断：未找到时明示全部候选目录、文件名模式与字段名）。
pub fn probe_onebot_config(cfg: &AurabotConfig) -> SnowLumaOneBotProbeReport {
    let tried_fields = vec![
        "networks.httpServers[0].{host,port,path,url,accessToken,token}".to_string(),
        "networks.wsServers[0].{host,port,path,url,accessToken,token}".to_string(),
        "networks.websocketServers[0].{host,port,path,url,accessToken}".to_string(),
        "httpUrl".to_string(),
        "wsUrl".to_string(),
    ];

    let bot_qq = cfg.bot_qq.trim();
    let mut tried_patterns = Vec::new();
    if !bot_qq.is_empty() {
        tried_patterns.push(format!("onebot_{bot_qq}.json"));
    }
    tried_patterns.extend([
        "onebot_*.json".to_string(),
        "onebot.json".to_string(),
        "onebot11.json".to_string(),
        "config.json".to_string(),
    ]);

    let mut candidate_files: Vec<PathBuf> = Vec::new();
    let mut tried_dirs: Vec<String> = Vec::new();

    if let Ok(snow_cfg) = std::env::var("SNOW_CFG") {
        let s = snow_cfg.trim();
        if !s.is_empty() {
            let p = PathBuf::from(s);
            if let Some(parent) = p.parent() {
                tried_dirs.push(parent.display().to_string());
            }
            candidate_files.push(p);
        }
    }

    let mut base_dirs: Vec<PathBuf> = Vec::new();
    let push_base = |list: &mut Vec<PathBuf>, raw: &str| {
        let t = raw.trim();
        if t.is_empty() {
            return;
        }
        let pb = PathBuf::from(t);
        if !list.iter().any(|x| x == &pb) {
            list.push(pb);
        }
    };

    push_base(&mut base_dirs, &cfg.snowluma.dir);
    if let Ok(env_dir) = std::env::var("SNOWLUMA_DIR") {
        push_base(&mut base_dirs, &env_dir);
    }
    for cand in default_candidates() {
        push_base(&mut base_dirs, &cand);
    }

    for base in &base_dirs {
        let cfg_dir = base.join("config");
        for dir in [&cfg_dir, base] {
            let dir_str = dir.display().to_string();
            if !tried_dirs.contains(&dir_str) {
                tried_dirs.push(dir_str);
            }
            if !dir.is_dir() {
                continue;
            }
            if !bot_qq.is_empty() {
                candidate_files.push(dir.join(format!("onebot_{bot_qq}.json")));
            }
            // 扫描目录中匹配的 onebot_*.json
            if let Ok(entries) = fs::read_dir(dir) {
                let mut matched: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.is_file()
                            && p.file_name()
                                .and_then(|n| n.to_str())
                                .map(|n| {
                                    let lower = n.to_ascii_lowercase();
                                    lower.starts_with("onebot_") && lower.ends_with(".json")
                                })
                                .unwrap_or(false)
                    })
                    .collect();
                matched.sort();
                candidate_files.extend(matched);
            }
            candidate_files.push(dir.join("onebot.json"));
            candidate_files.push(dir.join("onebot11.json"));
            candidate_files.push(dir.join("config.json"));
        }
    }

    // 去重后逐一读取解析
    let mut seen_files = Vec::new();
    for file in candidate_files {
        if seen_files.contains(&file) {
            continue;
        }
        seen_files.push(file.clone());
        if !file.is_file() {
            continue;
        }
        if let Some(raw) = read_json_file(&file) {
            let (http_url, ws_url, has_http_token, has_ws_token) =
                parse_onebot_endpoints_from_json(&raw);
            if !http_url.is_empty() || !ws_url.is_empty() {
                let path_str = file.display().to_string();
                let diagnostic_log = format!(
                    "启动前探测命中 OneBot 配置：{}（http={}，ws={}，httpTokenSet={}，wsTokenSet={}）",
                    path_str,
                    if http_url.is_empty() { "未配置" } else { &http_url },
                    if ws_url.is_empty() { "未配置" } else { &ws_url },
                    has_http_token,
                    has_ws_token
                );
                return SnowLumaOneBotProbeReport {
                    found: true,
                    config_path: Some(path_str),
                    http_url,
                    ws_url,
                    has_http_token,
                    has_ws_token,
                    tried_dirs,
                    tried_patterns,
                    tried_fields,
                    diagnostic_log,
                };
            }
        }
    }

    let diagnostic_log = format!(
        "启动前探测未读到 OneBot 地址：已尝试候选目录=[{}]，文件名模式=[{}]，解析字段=[{}]",
        tried_dirs.join(", "),
        tried_patterns.join(", "),
        tried_fields.join(", ")
    );
    SnowLumaOneBotProbeReport {
        found: false,
        config_path: None,
        http_url: String::new(),
        ws_url: String::new(),
        has_http_token: false,
        has_ws_token: false,
        tried_dirs,
        tried_patterns,
        tried_fields,
        diagnostic_log,
    }
}

/// 探测本机 SnowLuma WebUI (`http://127.0.0.1:{port}/api/status`) 是否在线（可自定义超时）。
pub async fn check_webui_with_timeout(port: u16, timeout_dur: Duration) -> SnowLumaWebUiProbe {
    let p = if port == 0 { 5099 } else { port };
    let url = format!("http://127.0.0.1:{p}/api/status");
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(timeout_dur)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    match client.get(&url).send().await {
        Ok(resp) => SnowLumaWebUiProbe {
            running: true,
            port: p,
            status_code: resp.status().as_u16(),
            error: None,
        },
        Err(err) => SnowLumaWebUiProbe {
            running: false,
            port: p,
            status_code: 0,
            error: Some(redact_secrets(&err.to_string(), &[])),
        },
    }
}

/// 探测本机 SnowLuma WebUI (`http://127.0.0.1:{port}/api/status`) 是否在线。
pub async fn check_webui(port: u16) -> SnowLumaWebUiProbe {
    check_webui_with_timeout(port, Duration::from_secs(3)).await
}

/// 判定 SnowLuma WebUI 响应是否表示会话 Token 过期或鉴权失败（P5）。
pub fn is_auth_expired_response(status: reqwest::StatusCode, body_text: &str) -> bool {
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return true;
    }
    let lower = body_text.to_ascii_lowercase();
    if lower.contains("token expired")
        || lower.contains("invalid token")
        || lower.contains("token is invalid")
        || lower.contains("unauthorized")
    {
        return true;
    }
    if let Ok(v) = serde_json::from_str::<Value>(body_text) {
        let failed = v.get("success").and_then(Value::as_bool) == Some(false)
            || v.get("ok").and_then(Value::as_bool) == Some(false)
            || !status.is_success();
        if failed {
            for k in ["error", "message", "msg"] {
                if let Some(s) = v.get(k).and_then(Value::as_str) {
                    let sl = s.to_ascii_lowercase();
                    if sl.contains("token expired")
                        || sl.contains("invalid")
                        || sl.contains("unauthorized")
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// 兼容 SnowLuma 1.14+/2.4.0 `/api/processes` 多种返回结构：`{"list": [...]}`、`{"processes": [...]}`、顶层数组或 `{"data": ...}`（实测 Bug A）。
pub fn extract_process_list(proc_json: &Value) -> Vec<Value> {
    proc_json
        .as_array()
        .or_else(|| proc_json.get("list").and_then(Value::as_array))
        .or_else(|| proc_json.get("processes").and_then(Value::as_array))
        .or_else(|| proc_json.get("data").and_then(Value::as_array))
        .or_else(|| {
            proc_json
                .get("data")
                .and_then(|d| d.get("list").or_else(|| d.get("processes")))
                .and_then(Value::as_array)
        })
        .cloned()
        .unwrap_or_default()
}

/// SnowLuma 进程管理器（线程安全，可挂载到 `AurabotApiState`）。
#[derive(Default)]
pub struct SnowLumaManager {
    child: Mutex<Option<Child>>,
    last_pid: Mutex<Option<u32>>,
    session_token: Mutex<Option<CachedWebUiToken>>,
}

impl SnowLumaManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn invalidate_session_token(&self) {
        *self.session_token.lock() = None;
    }

    pub fn managed_pid(&self) -> Option<u32> {
        let mut guard = self.child.lock();
        if let Some(ch) = guard.as_mut() {
            match ch.try_wait() {
                Ok(Some(_)) => {
                    *guard = None;
                    *self.last_pid.lock() = None;
                    return None;
                }
                Ok(None) => return Some(ch.id()),
                Err(_) => return Some(ch.id()),
            }
        }
        *self.last_pid.lock()
    }

    /// 启动 SnowLuma（单实例端口检查 + 后台无弹窗分离启动 + 短暂探测 ≤2.5s 非阻塞快速返回，防代理 502 超时）。
    pub async fn start_snowluma(&self, cfg: &AurabotConfig) -> Result<SnowLumaStartResult, String> {
        let port = if cfg.snowluma.webui_port == 0 {
            5099
        } else {
            cfg.snowluma.webui_port
        };

        let preflight = probe_onebot_config(cfg);

        // 先用 1s 短超时确认 WebUI 是否已在运行
        let probe = check_webui_with_timeout(port, Duration::from_secs(1)).await;
        if probe.running {
            return Ok(SnowLumaStartResult {
                ok: true,
                started: false,
                ready: true,
                already_running: true,
                status: "ready".to_string(),
                pid: self.managed_pid(),
                dir: cfg.snowluma.dir.clone(),
                port,
                message: format!("SnowLuma WebUI 已在端口 {port} 运行，直接复用"),
                preflight_log: Some(preflight.diagnostic_log),
            });
        }

        let install = detect_install(&cfg.snowluma.dir);
        if !install.installed {
            let reason = install
                .reason
                .unwrap_or_else(|| "未检测到可用的 SnowLuma 安装目录".to_string());
            return Err(format!("{reason}；{}", preflight.diagnostic_log));
        }

        let node_bin = if !install.node_exe.is_empty() {
            install.node_exe.clone()
        } else {
            "node".to_string()
        };

        let mut cmd = Command::new(&node_bin);
        cmd.arg(&install.entry)
            .current_dir(&install.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
        }

        let child = cmd
            .spawn()
            .map_err(|e| format!("启动 SnowLuma 失败（{node_bin}）: {e}"))?;
        let pid = child.id();
        *self.child.lock() = Some(child);
        *self.last_pid.lock() = Some(pid);
        // 重启/新启动后立刻作废旧 WebUI 会话 token（P5）
        self.invalidate_session_token();

        // 实测 Bug B 修复：短暂探测最多约 2 秒（4 次 × 450ms，单次 400ms 超时）；
        // 绝不阻塞等待数十秒导致上游反向代理返回 502 超时。
        let mut ready = false;
        for attempt in 0..4u32 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(450)).await;
            } else {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            // 检查子进程是否异常秒退（拒绝假绿）
            {
                let mut guard = self.child.lock();
                if let Some(ch) = guard.as_mut() {
                    if let Ok(Some(exit_status)) = ch.try_wait() {
                        *guard = None;
                        *self.last_pid.lock() = None;
                        return Err(format!(
                            "SnowLuma 进程（PID {pid}）启动后立即退出（{exit_status}）"
                        ));
                    }
                }
            }
            if check_webui_with_timeout(port, Duration::from_millis(400))
                .await
                .running
            {
                ready = true;
                break;
            }
        }

        let status = if ready { "ready" } else { "starting" }.to_string();
        let message = if ready {
            format!("SnowLuma 已启动并就绪（PID {pid}，WebUI 端口 {port}）")
        } else {
            format!("SnowLuma 进程已启动正在冷启动中（PID {pid}，WebUI 端口 {port}，稍后自动就绪）")
        };

        Ok(SnowLumaStartResult {
            ok: true,
            started: true,
            ready,
            already_running: false,
            status,
            pid: Some(pid),
            dir: install.dir,
            port,
            message,
            preflight_log: Some(preflight.diagnostic_log),
        })
    }

    /// 停止由本管理器启动的 SnowLuma 进程。
    pub fn stop_snowluma(&self) -> SnowLumaStopResult {
        self.invalidate_session_token();
        let mut guard = self.child.lock();
        if let Some(mut ch) = guard.take() {
            let pid = ch.id();
            let _ = ch.kill();
            let _ = ch.wait();
            *self.last_pid.lock() = None;
            return SnowLumaStopResult {
                ok: true,
                stopped_pid: Some(pid),
                message: format!("已停止 SnowLuma 进程（PID {pid}）"),
            };
        }
        *self.last_pid.lock() = None;
        SnowLumaStopResult {
            ok: true,
            stopped_pid: None,
            message: "当前没有由 AuraBot 托管运行中的 SnowLuma 进程".to_string(),
        }
    }

    /// 连接本机 SnowLuma WebUI，登录（带 401 自动失效重登）并注入未注入的 QQ.exe 进程。
    pub async fn attach_qq_processes(
        &self,
        cfg: &AurabotConfig,
    ) -> Result<SnowLumaAttachResult, String> {
        let port = if cfg.snowluma.webui_port == 0 {
            5099
        } else {
            cfg.snowluma.webui_port
        };
        let base_url = format!("http://127.0.0.1:{port}");
        attach_qq_processes_with_cache(&base_url, cfg, &self.session_token).await
    }
}

async fn login_webui(client: &reqwest::Client, base: &str, pw: &str) -> Result<String, String> {
    let login_resp = client
        .post(format!("{base}/api/login"))
        .json(&json!({ "password": pw }))
        .send()
        .await
        .map_err(|e| redact_secrets(&format!("连接 SnowLuma 登录接口失败: {e}"), &[pw]))?;
    let login_status = login_resp.status();
    let login_json: Value = login_resp
        .json()
        .await
        .map_err(|e| redact_secrets(&format!("解析登录响应失败: {e}"), &[pw]))?;

    let token = login_json
        .get("token")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let success = login_json
        .get("success")
        .and_then(Value::as_bool)
        .unwrap_or(login_status.is_success() && !token.is_empty());
    if !success || token.is_empty() {
        let msg = login_json
            .get("message")
            .or_else(|| login_json.get("error"))
            .and_then(Value::as_str)
            .unwrap_or("登录 SnowLuma WebUI 失败");
        return Err(redact_secrets(msg, &[pw, &token]));
    }
    Ok(token)
}

async fn get_or_login_token(
    client: &reqwest::Client,
    base: &str,
    pw: &str,
    cache: &Mutex<Option<CachedWebUiToken>>,
    force_refresh: bool,
) -> Result<String, String> {
    if !force_refresh {
        let guard = cache.lock();
        if let Some(cached) = guard.as_ref() {
            if cached.base_url == base
                && cached.password == pw
                && cached.obtained_at.elapsed() < Duration::from_secs(WEBUI_TOKEN_TTL_SECS)
            {
                return Ok(cached.token.clone());
            }
        }
    } else {
        *cache.lock() = None;
    }

    let token = login_webui(client, base, pw).await?;
    *cache.lock() = Some(CachedWebUiToken {
        token: token.clone(),
        password: pw.to_string(),
        base_url: base.to_string(),
        obtained_at: Instant::now(),
    });
    Ok(token)
}

/// 带缓存与 401/Token expired 自动清空重登 1 次的 SnowLuma 进程附着函数。
pub async fn attach_qq_processes_with_cache(
    base_url: &str,
    cfg: &AurabotConfig,
    cache: &Mutex<Option<CachedWebUiToken>>,
) -> Result<SnowLumaAttachResult, String> {
    let pw = cfg.snowluma.webui_password.trim();
    if pw.is_empty() {
        return Err("尚未配置 snowluma.webuiPassword，无法登录 SnowLuma WebUI".to_string());
    }

    let base = base_url.trim().trim_end_matches('/');
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;

    // 1 & 2. 获取 token 并请求 GET /api/processes；遇到 401 / Token expired / invalid / unauthorized 时作废缓存并重登重试最多 1 次
    let mut token = get_or_login_token(&client, base, pw, cache, false).await?;
    let proc_json: Value = {
        let mut retried = false;
        loop {
            let proc_resp = client
                .get(format!("{base}/api/processes"))
                .header("Authorization", format!("Bearer {token}"))
                .send()
                .await
                .map_err(|e| {
                    redact_secrets(&format!("获取 QQ 进程列表失败: {e}"), &[pw, &token])
                })?;
            let status = proc_resp.status();
            let body_text = proc_resp.text().await.unwrap_or_default();

            if is_auth_expired_response(status, &body_text) && !retried {
                retried = true;
                token = get_or_login_token(&client, base, pw, cache, true).await?;
                continue;
            }
            if !status.is_success() {
                return Err(redact_secrets(
                    &format!(
                        "获取 QQ 进程列表失败（HTTP {}）：{}",
                        status.as_u16(),
                        body_text
                    ),
                    &[pw, &token],
                ));
            }
            let parsed: Value = serde_json::from_str(&body_text)
                .map_err(|e| redact_secrets(&format!("解析进程列表失败: {e}"), &[pw, &token]))?;
            if is_auth_expired_response(status, &body_text) {
                return Err(redact_secrets(
                    &format!("获取 QQ 进程列表鉴权失败：{body_text}"),
                    &[pw, &token],
                ));
            }
            break parsed;
        }
    };

    let raw_list = extract_process_list(&proc_json);

    let bot_qq = cfg.bot_qq.trim();
    let mut summaries = Vec::new();
    let mut exact_bot_matches: Vec<(u64, bool)> = Vec::new();
    let mut generic_candidates: Vec<u64> = Vec::new();
    let mut skipped: Vec<u64> = Vec::new();

    for item in &raw_list {
        let pid = item
            .get("pid")
            .and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(0);
        if pid == 0 {
            continue;
        }
        let name = item
            .get("name")
            .or_else(|| item.get("exe"))
            .and_then(Value::as_str)
            .unwrap_or("QQ.exe")
            .to_string();
        let uin = item
            .get("account")
            .and_then(|a| a.get("uin"))
            .or_else(|| item.get("uin"))
            .map(|v| match v {
                Value::String(s) => s.trim().to_string(),
                Value::Number(n) => n.to_string(),
                _ => String::new(),
            })
            .filter(|u| !u.is_empty() && u != "0")
            .unwrap_or_default();
        let loaded = item
            .get("loaded")
            .or_else(|| item.get("injected"))
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let is_qq = name.eq_ignore_ascii_case("QQ.exe")
            || name.to_ascii_lowercase().ends_with("\\qq.exe")
            || name.to_ascii_lowercase().ends_with("/qq.exe")
            || name.eq_ignore_ascii_case("qq");

        summaries.push(SnowLumaProcessSummary {
            pid,
            name,
            uin: uin.clone(),
            loaded,
        });

        if !is_qq {
            skipped.push(pid);
            continue;
        }
        // 安全护栏：若已识别出是其他 QQ 号（非 bot_qq），严禁误注入
        if !bot_qq.is_empty() && !uin.is_empty() && uin != bot_qq {
            skipped.push(pid);
            continue;
        }
        if !bot_qq.is_empty() && uin == bot_qq {
            exact_bot_matches.push((pid, loaded));
            if loaded {
                skipped.push(pid);
            }
            continue;
        }
        if loaded {
            skipped.push(pid);
            continue;
        }
        generic_candidates.push(pid);
    }

    // 若明确找到了匹配 bot_qq 的进程，仅对其中未注入的进程执行注入（绝不误触其他未知 QQ 进程）
    let targets: Vec<u64> = if !exact_bot_matches.is_empty() {
        skipped.extend(generic_candidates);
        exact_bot_matches
            .into_iter()
            .filter_map(|(pid, loaded)| (!loaded).then_some(pid))
            .collect()
    } else {
        generic_candidates
    };

    // 3. POST /api/processes/{pid}/load（同样支持 401/Token expired 自动清空重登 1 次）
    let mut attached_pids = Vec::new();
    for pid in targets {
        let mut retried = false;
        let load_ok = loop {
            let load_resp = client
                .post(format!("{base}/api/processes/{pid}/load"))
                .header("Authorization", format!("Bearer {token}"))
                .json(&json!({}))
                .send()
                .await
                .map_err(|e| {
                    redact_secrets(&format!("注入 QQ 进程 {pid} 失败: {e}"), &[pw, &token])
                })?;
            let status = load_resp.status();
            let body_text = load_resp.text().await.unwrap_or_default();
            if is_auth_expired_response(status, &body_text) && !retried {
                retried = true;
                token = get_or_login_token(&client, base, pw, cache, true).await?;
                continue;
            }
            break status.is_success() && !is_auth_expired_response(status, &body_text);
        };
        if load_ok {
            attached_pids.push(pid);
        } else {
            skipped.push(pid);
        }
    }

    let message = if attached_pids.is_empty() {
        if summaries.is_empty() {
            "未检测到运行中的 QQ.exe 进程".to_string()
        } else {
            "所有符合条件的 QQ.exe 进程均已注入或被跳过".to_string()
        }
    } else {
        format!("已成功向 {} 个 QQ 进程执行加载注入", attached_pids.len())
    };

    Ok(SnowLumaAttachResult {
        ok: true,
        attached_pids,
        skipped_pids: skipped,
        processes: summaries,
        message,
    })
}

/// 顶层便捷函数：在指定 `base_url` 上执行 SnowLuma 登录、枚举进程与注入未加载的 `QQ.exe` 进程。
pub async fn attach_qq_processes_at(
    base_url: &str,
    cfg: &AurabotConfig,
) -> Result<SnowLumaAttachResult, String> {
    let temp_cache = Mutex::new(None);
    attach_qq_processes_with_cache(base_url, cfg, &temp_cache).await
}

/// 顶层便捷包装，供外部模块按函数式风格调用。
pub async fn start_snowluma(
    mgr: &SnowLumaManager,
    cfg: &AurabotConfig,
) -> Result<SnowLumaStartResult, String> {
    mgr.start_snowluma(cfg).await
}

pub fn stop_snowluma(mgr: &SnowLumaManager) -> SnowLumaStopResult {
    mgr.stop_snowluma()
}

pub async fn attach_qq_processes(
    mgr: &SnowLumaManager,
    cfg: &AurabotConfig,
) -> Result<SnowLumaAttachResult, String> {
    mgr.attach_qq_processes(cfg).await
}
