//! 纯 Rust SnowLuma 生命周期与 QQ 进程注入管理器。
//!
//! 职责：
//! - [`detect_install`]：检测 SnowLuma 目录是否有效（纯 ASCII 路径、`index.mjs`、`node.exe`、版本号）并在缺失时探测常见目录；
//! - [`check_webui`]：检查本机 `http://127.0.0.1:{port}/api/status` WebUI 存活状态；
//! - [`SnowLumaManager::start_snowluma`]：带单实例端口检查的后台无弹窗分离进程启动（Windows `CREATE_NO_WINDOW | DETACHED_PROCESS`）；
//! - [`SnowLumaManager::stop_snowluma`]：安全停止本管理器拉起的 SnowLuma 进程；
//! - [`SnowLumaManager::attach_qq_processes`]：登录 `http://127.0.0.1:{port}/api/login` → 拉取 `/api/processes` →
//!   仅向未注入的 `QQ.exe` 目标进程调用 `/api/processes/{pid}/load`（全程脱敏，不泄露密码与 Bearer token）。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::{redact_secrets, AurabotConfig};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnowLumaInstallInfo {
    pub installed: bool,
    pub dir: String,
    pub entry: String,
    pub node_exe: String,
    pub version: String,
    pub auto_discovered: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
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
    pub already_running: bool,
    pub pid: Option<u32>,
    pub dir: String,
    pub port: u16,
    pub message: String,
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
        return Err("SnowLuma 目录包含非 ASCII 字符，请使用纯英文路径（例如 C:\\Aurabot\\snowluma）".to_string());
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
        .and_then(|v| v.get("version").and_then(Value::as_str).map(ToString::to_string))
        .or_else(|| {
            read_json_file(&root.join("package.json"))
                .and_then(|v| v.get("version").and_then(Value::as_str).map(ToString::to_string))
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
            out.push(PathBuf::from(trimmed).join(".dsh").join("snowluma").display().to_string());
            out.push(PathBuf::from(trimmed).join("snowluma").display().to_string());
        }
    }
    out.push(r"C:\Aurabot\snowluma".to_string());
    out
}

/// 检测 SnowLuma 安装状态（若配置目录无效会自动尝试常见路径）。
pub fn detect_install(dir: &str) -> SnowLumaInstallInfo {
    match inspect_dir(dir) {
        Ok((entry, node_exe, version)) => SnowLumaInstallInfo {
            installed: true,
            dir: dir.trim().to_string(),
            entry: entry.display().to_string(),
            node_exe,
            version,
            auto_discovered: false,
            reason: None,
        },
        Err(direct_reason) => {
            let direct_low = dir.trim().to_ascii_lowercase();
            for cand in default_candidates() {
                if cand.to_ascii_lowercase() == direct_low {
                    continue;
                }
                if let Ok((entry, node_exe, version)) = inspect_dir(&cand) {
                    return SnowLumaInstallInfo {
                        installed: true,
                        dir: cand,
                        entry: entry.display().to_string(),
                        node_exe,
                        version,
                        auto_discovered: true,
                        reason: None,
                    };
                }
            }
            SnowLumaInstallInfo {
                installed: false,
                dir: dir.trim().to_string(),
                entry: String::new(),
                node_exe: String::new(),
                version: String::new(),
                auto_discovered: false,
                reason: Some(direct_reason),
            }
        }
    }
}

/// 探测本机 SnowLuma WebUI (`http://127.0.0.1:{port}/api/status`) 是否在线。
pub async fn check_webui(port: u16) -> SnowLumaWebUiProbe {
    let p = if port == 0 { 5099 } else { port };
    let url = format!("http://127.0.0.1:{p}/api/status");
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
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

/// SnowLuma 进程管理器（线程安全，可挂载到 `AurabotApiState`）。
#[derive(Default)]
pub struct SnowLumaManager {
    child: Mutex<Option<Child>>,
    last_pid: Mutex<Option<u32>>,
}

impl SnowLumaManager {
    pub fn new() -> Self {
        Self::default()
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

    /// 启动 SnowLuma（先做单实例 WebUI 端口检查；若未运行则隐藏窗口后台分离启动）。
    pub async fn start_snowluma(&self, cfg: &AurabotConfig) -> Result<SnowLumaStartResult, String> {
        let port = if cfg.snowluma.webui_port == 0 {
            5099
        } else {
            cfg.snowluma.webui_port
        };

        let probe = check_webui(port).await;
        if probe.running {
            return Ok(SnowLumaStartResult {
                ok: true,
                already_running: true,
                pid: self.managed_pid(),
                dir: cfg.snowluma.dir.clone(),
                port,
                message: format!("SnowLuma WebUI 已在端口 {port} 运行，直接复用"),
            });
        }

        let install = detect_install(&cfg.snowluma.dir);
        if !install.installed {
            return Err(install
                .reason
                .unwrap_or_else(|| "未检测到可用的 SnowLuma 安装目录".to_string()));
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

        Ok(SnowLumaStartResult {
            ok: true,
            already_running: false,
            pid: Some(pid),
            dir: install.dir,
            port,
            message: format!("SnowLuma 已在后台启动（PID {pid}，WebUI 端口 {port}）"),
        })
    }

    /// 停止由本管理器启动的 SnowLuma 进程。
    pub fn stop_snowluma(&self) -> SnowLumaStopResult {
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

    /// 连接本机 SnowLuma WebUI，登录并注入未注入的 QQ.exe 进程。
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
        attach_qq_processes_at(&base_url, cfg).await
    }
}

/// 顶层便捷函数：在指定 `base_url` 上执行 SnowLuma 登录、枚举进程与注入未加载的 `QQ.exe` 进程。
pub async fn attach_qq_processes_at(
    base_url: &str,
    cfg: &AurabotConfig,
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

    // 1. POST /api/login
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
            .and_then(Value::as_str)
            .unwrap_or("登录 SnowLuma WebUI 失败");
        return Err(redact_secrets(msg, &[pw, &token]));
    }

    // 2. GET /api/processes
    let proc_resp = client
        .get(format!("{base}/api/processes"))
        .header("Authorization", format!("Bearer {token}"))
        .send()
        .await
        .map_err(|e| redact_secrets(&format!("获取 QQ 进程列表失败: {e}"), &[pw, &token]))?;
    if !proc_resp.status().is_success() {
        return Err(format!(
            "获取 QQ 进程列表失败（HTTP {}）",
            proc_resp.status().as_u16()
        ));
    }
    let proc_json: Value = proc_resp
        .json()
        .await
        .map_err(|e| redact_secrets(&format!("解析进程列表失败: {e}"), &[pw, &token]))?;

    let raw_list = proc_json
        .as_array()
        .or_else(|| proc_json.get("processes").and_then(Value::as_array))
        .or_else(|| proc_json.get("data").and_then(Value::as_array))
        .cloned()
        .unwrap_or_default();

    let bot_qq = cfg.bot_qq.trim();
    let mut summaries = Vec::new();
    let mut targets: Vec<u64> = Vec::new();
    let mut skipped: Vec<u64> = Vec::new();

    for item in &raw_list {
        let pid = item
            .get("pid")
            .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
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

        if !is_qq || loaded {
            skipped.push(pid);
            continue;
        }
        // 安全护栏：若已识别出是其他 QQ 号（非 bot_qq），严禁误注入
        if !bot_qq.is_empty() && !uin.is_empty() && uin != bot_qq {
            skipped.push(pid);
            continue;
        }
        targets.push(pid);
    }

    // 3. POST /api/processes/{pid}/load
    let mut attached_pids = Vec::new();
    for pid in targets {
        let load_resp = client
            .post(format!("{base}/api/processes/{pid}/load"))
            .header("Authorization", format!("Bearer {token}"))
            .json(&json!({}))
            .send()
            .await
            .map_err(|e| redact_secrets(&format!("注入 QQ 进程 {pid} 失败: {e}"), &[pw, &token]))?;
        if load_resp.status().is_success() {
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
