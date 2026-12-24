use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use url::Url;
use serde::{Deserialize, Serialize};
use crate::ion::IonWindowMode;
use crate::notify::models::IonUiAudioConfig;

pub const DEFAULT_HOST: &str = "127.0.0.1";
pub const DEFAULT_PORT: u16 = 7310;
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const ION_UI_AUDIO_CONFIG_KEY: &str = "ion_ui_audio_config";

static PREFS_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// 可独立序列化的桌面偏好片段。放在 config 模块可以让旧的
/// `desktop-prefs.json` 缺失字段时安全回退，不要求改动模型协议。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopPrefs {
    pub ion_window_mode: IonWindowMode,
}

impl Default for DesktopPrefs {
    fn default() -> Self {
        Self { ion_window_mode: IonWindowMode::Together }
    }
}

pub fn decode_desktop_prefs(raw: &str) -> DesktopPrefs {
    serde_json::from_str(raw).unwrap_or_default()
}

pub fn encode_desktop_prefs(prefs: DesktopPrefs) -> String {
    serde_json::to_string(&prefs).unwrap_or_else(|_| "{\"ion_window_mode\":\"together\"}".into())
}

/// AgentSoul 4.5.1 扩展桌面高频界面偏好（与 `DesktopPrefs` 共享同一份 `desktop-prefs.json`，
/// 全部字段均带 `#[serde(default)]`，100% 向后兼容旧版配置且不破坏 `lifecycle.rs` 旧字面量调用）。
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopUiPrefs {
    pub ion_window_mode: IonWindowMode,
    /// 右翼检查器展开态（默认收起）
    pub right_inspector_open: bool,
    /// 左侧会话栏折叠态（默认展开，即 `false`）
    pub left_rail_collapsed: bool,
    /// 记忆页 ECHO 默认检索模式（`"hybrid"` | `"timeline"` | `"evidence"` 等）
    pub echo_search_mode: String,
    /// 协作页默认视图（`"chat_room"` | `"swarm"` | `"committee"` 等）
    pub team_default_view: String,
}

impl Default for DesktopUiPrefs {
    fn default() -> Self {
        Self {
            ion_window_mode: IonWindowMode::Together,
            right_inspector_open: false,
            left_rail_collapsed: false,
            echo_search_mode: "hybrid".to_string(),
            team_default_view: "chat_room".to_string(),
        }
    }
}

#[allow(dead_code)]
impl DesktopUiPrefs {
    #[inline]
    pub fn to_ion_prefs(&self) -> DesktopPrefs {
        DesktopPrefs {
            ion_window_mode: self.ion_window_mode,
        }
    }
}

#[allow(dead_code)]
pub fn decode_desktop_ui_prefs(raw: &str) -> DesktopUiPrefs {
    serde_json::from_str(raw).unwrap_or_default()
}

#[allow(dead_code)]
pub fn encode_desktop_ui_prefs(prefs: &DesktopUiPrefs) -> String {
    serde_json::to_string(prefs).unwrap_or_else(|_| {
        "{\"ion_window_mode\":\"together\",\"right_inspector_open\":false,\"left_rail_collapsed\":false,\"echo_search_mode\":\"hybrid\",\"team_default_view\":\"chat_room\"}".into()
    })
}

/// 从 `data_dir/desktop-prefs.json` 读取扩展界面偏好；文件缺失或损坏时安全返回默认值。
#[allow(dead_code)]
pub fn load_desktop_ui_prefs(data_dir: &Path) -> DesktopUiPrefs {
    let path = data_dir.join("desktop-prefs.json");
    match fs::read_to_string(&path) {
        Ok(raw) => decode_desktop_ui_prefs(&raw),
        Err(_) => DesktopUiPrefs::default(),
    }
}

/// 原子读写更新 `data_dir/desktop-prefs.json`：
/// - 保留文件中全部既有键（主题、壁纸、shellMode、低功耗快照、工作区布局等）；
/// - 若现有非空 JSON 已损坏则拒写（保护用户历史配置不被误清空）；
/// - 经唯一临时文件 + `sync_all` + 原子重命名落盘。
fn mutate_desktop_prefs_json(
    data_dir: &Path,
    mutate: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>) -> Result<(), String>,
) -> Result<(), String> {
    use std::io::Write;
    fs::create_dir_all(data_dir).map_err(|e| format!("创建数据目录失败: {e}"))?;
    let path = data_dir.join("desktop-prefs.json");
    let mut root = if path.is_file() {
        let raw = fs::read_to_string(&path).map_err(|e| format!("读取 desktop-prefs.json 失败: {e}"))?;
        let trimmed = raw.trim().trim_start_matches('\u{feff}').trim();
        if trimmed.is_empty() {
            serde_json::Map::new()
        } else {
            let parsed: serde_json::Value = serde_json::from_str(trimmed)
                .map_err(|e| format!("desktop-prefs.json 已损坏，拒绝覆盖: {e}"))?;
            parsed
                .as_object()
                .cloned()
                .ok_or_else(|| "desktop-prefs.json 根节点不是 JSON 对象，拒绝覆盖".to_string())?
        }
    } else {
        serde_json::Map::new()
    };

    mutate(&mut root)?;

    let serialized = serde_json::to_string_pretty(&serde_json::Value::Object(root))
        .map_err(|e| format!("格式化 desktop-prefs.json 失败: {e}"))?;
    let seq = PREFS_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = data_dir.join(format!("desktop-prefs.{}.{}.tmp", std::process::id(), seq));
    {
        let mut f = fs::File::create(&tmp).map_err(|e| format!("创建临时偏好文件失败: {e}"))?;
        f.write_all(serialized.as_bytes())
            .map_err(|e| format!("写入临时偏好文件失败: {e}"))?;
        let _ = f.sync_all();
    }
    if fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&path);
        fs::rename(&tmp, &path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("替换 desktop-prefs.json 失败: {e}")
        })?;
    }
    Ok(())
}

/// 从 `desktop-prefs.json` 原始文本解析 ION 界面轻音反馈配置；
/// 缺失 `ion_ui_audio_config` 字段、为空对象 `{}` 或 JSON 损坏时安全返回默认静音配置（`enabled = false`）。
pub fn decode_ion_ui_audio_config(raw: &str) -> IonUiAudioConfig {
    let trimmed = raw.trim().trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return IonUiAudioConfig::default();
    }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
        return IonUiAudioConfig::default();
    };
    let Some(obj) = val.as_object() else {
        return IonUiAudioConfig::default();
    };
    let Some(entry) = obj
        .get(ION_UI_AUDIO_CONFIG_KEY)
        .or_else(|| obj.get("ionUiAudioConfig"))
    else {
        return IonUiAudioConfig::default();
    };
    serde_json::from_value::<IonUiAudioConfig>(entry.clone())
        .unwrap_or_default()
        .normalized()
}

/// 从 `data_dir/desktop-prefs.json` 读取 ION 界面轻音反馈配置；文件缺失或解析失败时返回默认静音（`enabled = false`）。
pub fn load_ion_ui_audio_config(data_dir: &Path) -> IonUiAudioConfig {
    let path = data_dir.join("desktop-prefs.json");
    match fs::read_to_string(&path) {
        Ok(raw) => decode_ion_ui_audio_config(&raw),
        Err(_) => IonUiAudioConfig::default(),
    }
}

/// 将 `IonUiAudioConfig` 原子持久化到 `data_dir/desktop-prefs.json`（保留全部既有键，损坏时拒写）。
pub fn save_ion_ui_audio_config(data_dir: &Path, cfg: IonUiAudioConfig) -> Result<(), String> {
    let normalized = cfg.normalized();
    let val = serde_json::to_value(normalized)
        .map_err(|e| format!("序列化 ION 轻音偏好失败: {e}"))?;
    mutate_desktop_prefs_json(data_dir, |root| {
        root.insert(ION_UI_AUDIO_CONFIG_KEY.to_string(), val);
        Ok(())
    })
}

/// 原子持久化 4 项扩展高频偏好 + `ion_window_mode` 到 `data_dir/desktop-prefs.json`：
/// - 保留文件中全部既有键（主题、壁纸、shellMode、低功耗快照等）；
/// - 若现有非空 JSON 已损坏则拒写（保护用户历史配置不被误清空）；
/// - 经临时文件 + `sync_all` + 原子重命名落盘。
#[allow(dead_code)]
pub fn save_desktop_ui_prefs(data_dir: &Path, prefs: &DesktopUiPrefs) -> Result<(), String> {
    let patch_raw = encode_desktop_ui_prefs(prefs);
    let patch_val: serde_json::Value = serde_json::from_str(&patch_raw)
        .map_err(|e| format!("序列化扩展桌面偏好失败: {e}"))?;
    mutate_desktop_prefs_json(data_dir, |root| {
        if let Some(patch_obj) = patch_val.as_object() {
            for key in [
                "ion_window_mode",
                "right_inspector_open",
                "left_rail_collapsed",
                "echo_search_mode",
                "team_default_view",
            ] {
                if let Some(v) = patch_obj.get(key) {
                    root.insert(key.to_string(), v.clone());
                }
            }
        }
        Ok(())
    })
}

#[cfg(test)]
mod ion_prefs_tests {
    use super::{
        decode_desktop_prefs, decode_desktop_ui_prefs, decode_ion_ui_audio_config,
        encode_desktop_prefs, encode_desktop_ui_prefs, load_desktop_ui_prefs,
        load_ion_ui_audio_config, save_desktop_ui_prefs, save_ion_ui_audio_config, DesktopPrefs,
        DesktopUiPrefs, ION_UI_AUDIO_CONFIG_KEY,
    };
    use crate::ion::IonWindowMode;
    use crate::notify::models::IonUiAudioConfig;

    #[test]
    fn missing_ion_mode_is_backward_compatible() {
        assert_eq!(decode_desktop_prefs("{}").ion_window_mode, IonWindowMode::Together);
        let raw = encode_desktop_prefs(DesktopPrefs { ion_window_mode: IonWindowMode::Focus });
        assert_eq!(decode_desktop_prefs(&raw).ion_window_mode, IonWindowMode::Focus);
    }

    #[test]
    fn desktop_ui_prefs_backward_compatible_and_preserves_existing_keys_atomically() {
        let legacy = decode_desktop_ui_prefs("{}");
        assert_eq!(legacy, DesktopUiPrefs::default());

        let custom = DesktopUiPrefs {
            ion_window_mode: IonWindowMode::Home,
            right_inspector_open: true,
            left_rail_collapsed: true,
            echo_search_mode: "evidence".to_string(),
            team_default_view: "swarm".to_string(),
        };
        let encoded = encode_desktop_ui_prefs(&custom);
        assert_eq!(decode_desktop_ui_prefs(&encoded), custom);

        let dir = std::env::temp_dir().join(format!(
            "as-desktop-ui-prefs-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prefs_path = dir.join("desktop-prefs.json");
        std::fs::write(&prefs_path, r#"{"theme":"agentsoul-ion","customKeep":42}"#).unwrap();

        save_desktop_ui_prefs(&dir, &custom).unwrap();
        let loaded = load_desktop_ui_prefs(&dir);
        assert_eq!(loaded, custom);
        let raw_after = std::fs::read_to_string(&prefs_path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&raw_after).unwrap();
        assert_eq!(parsed.get("theme").and_then(|v| v.as_str()), Some("agentsoul-ion"));
        assert_eq!(parsed.get("customKeep").and_then(|v| v.as_i64()), Some(42));

        // 损坏 JSON 时拒写保护
        std::fs::write(&prefs_path, "{broken-json").unwrap();
        assert!(save_desktop_ui_prefs(&dir, &custom).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ion_ui_audio_config_backward_compatible_and_atomic_roundtrip() {
        // 1. 缺失字段 / "{}" / 既有旧键不破坏默认静音（enabled = false）
        let from_empty = decode_ion_ui_audio_config("{}");
        assert_eq!(from_empty, IonUiAudioConfig::default());
        assert!(!from_empty.enabled);

        let from_legacy = decode_ion_ui_audio_config(r#"{"theme":"agentsoul-ion","ion_window_mode":"focus"}"#);
        assert_eq!(from_legacy, IonUiAudioConfig::default());
        assert!(!from_legacy.enabled);

        let from_partial = decode_ion_ui_audio_config(
            r#"{"ion_ui_audio_config":{"volume":180,"doNotDisturb":true}}"#,
        );
        assert!(!from_partial.enabled);
        assert_eq!(from_partial.volume, 100);
        assert!(from_partial.do_not_disturb);

        // 2. 原子写盘保留既有键，读取准确恢复，且不残留临时文件
        let dir = std::env::temp_dir().join(format!(
            "as-ion-ui-audio-prefs-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(load_ion_ui_audio_config(&dir), IonUiAudioConfig::default());

        let prefs_path = dir.join("desktop-prefs.json");
        std::fs::write(
            &prefs_path,
            r#"{"theme":"p3r-glm","workspaceLayout":{"leftRatio":0.25},"ion_window_mode":"together"}"#,
        )
        .unwrap();

        let custom = IonUiAudioConfig {
            enabled: true,
            volume: 85,
            do_not_disturb: false,
        };
        save_ion_ui_audio_config(&dir, custom).unwrap();

        let restored = load_ion_ui_audio_config(&dir);
        assert_eq!(restored, custom);

        let raw_after = std::fs::read_to_string(&prefs_path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&raw_after).unwrap();
        assert_eq!(parsed.get("theme").and_then(|v| v.as_str()), Some("p3r-glm"));
        assert_eq!(
            parsed.get("ion_window_mode").and_then(|v| v.as_str()),
            Some("together")
        );
        assert!(parsed.get("workspaceLayout").is_some());
        assert_eq!(
            parsed
                .get(ION_UI_AUDIO_CONFIG_KEY)
                .and_then(|v| v.get("enabled"))
                .and_then(|v| v.as_bool()),
            Some(true)
        );
        let leftover_tmp = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().ends_with(".tmp"));
        assert!(!leftover_tmp, "atomic write must not leave .tmp files");

        // 3. 损坏 JSON 时拒写保护
        std::fs::write(&prefs_path, "{corrupt-json").unwrap();
        assert!(save_ion_ui_audio_config(&dir, custom).is_err());
        assert_eq!(std::fs::read_to_string(&prefs_path).unwrap(), "{corrupt-json");

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[derive(Debug, Clone)]
pub struct LaunchConfig {
    pub port: u16,
    pub base_url: String,
    pub token: Option<String>,
    pub self_check: bool,
    pub auto_start_core: bool,
    pub app_root: Option<PathBuf>,
}

impl LaunchConfig {
    pub fn from_args_and_env() -> Result<Self, String> {
        let args: Vec<String> = env::args().collect();
        Self::parse_from(&args, |k| env::var(k).ok())
    }

    pub fn parse_from<F>(args: &[String], env_get: F) -> Result<Self, String>
    where
        F: Fn(&str) -> Option<String>,
    {
        let mut host = DEFAULT_HOST.to_string();
        let mut port = env_get("AGENT_SOUL_PORT")
            .and_then(|s| s.trim().parse::<u16>().ok())
            .filter(|&p| p > 0)
            .unwrap_or(DEFAULT_PORT);
        let mut token = env_get("AGENT_SOUL_TOKEN")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let mut self_check = false;
        let mut auto_start_core = true;

        let mut i = 1;
        while i < args.len() {
            match args[i].as_str() {
                "--self-check" => self_check = true,
                "--no-autostart" => auto_start_core = false,
                "--port" => {
                    if let Some(val) = args.get(i + 1) {
                        port = val
                            .trim()
                            .parse::<u16>()
                            .map_err(|_| format!("无效端口参数: {val}"))?;
                        if port == 0 {
                            return Err("端口不能为 0".into());
                        }
                        i += 1;
                    } else {
                        return Err("--port 缺少数值参数".into());
                    }
                }
                "--host" => {
                    if let Some(val) = args.get(i + 1) {
                        host = val.trim().to_string();
                        i += 1;
                    } else {
                        return Err("--host 缺少主机参数".into());
                    }
                }
                "--token" => {
                    if let Some(val) = args.get(i + 1) {
                        let t = val.trim().to_string();
                        if !t.is_empty() {
                            token = Some(t);
                        }
                        i += 1;
                    } else {
                        return Err("--token 缺少令牌参数".into());
                    }
                }
                arg if arg.starts_with("--port=") => {
                    let val = &arg["--port=".len()..];
                    port = val
                        .trim()
                        .parse::<u16>()
                        .map_err(|_| format!("无效端口参数: {val}"))?;
                    if port == 0 {
                        return Err("端口不能为 0".into());
                    }
                }
                arg if arg.starts_with("--host=") => {
                    host = arg["--host=".len()..].trim().to_string();
                }
                arg if arg.starts_with("--token=") => {
                    let t = arg["--token=".len()..].trim().to_string();
                    if !t.is_empty() {
                        token = Some(t);
                    }
                }
                _ => {}
            }
            i += 1;
        }

        let raw_url = if host.contains(':') && !host.starts_with('[') {
            format!("http://[{host}]:{port}")
        } else {
            format!("http://{host}:{port}")
        };
        let base_url = validate_target_url(&raw_url)?;
        let app_root = discover_app_root();

        if token.is_none() {
            token = discover_token(app_root.as_deref());
        }

        Ok(Self {
            port,
            base_url,
            token,
            self_check,
            auto_start_core,
            app_root,
        })
    }
}

/// 严格校验目标 API URL：仅允许本机回环 HTTP 地址（防 SSRF / 凭据注入 / CRLF 注入）。
pub fn validate_target_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("目标 URL 不能为空".into());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("目标 URL 包含非法空白或控制字符".into());
    }
    let parsed = Url::parse(trimmed).map_err(|e| format!("URL 解析失败: {e}"))?;
    if parsed.scheme() != "http" {
        return Err(format!(
            "安全限制：仅允许 http 协议（拒绝 {}）",
            parsed.scheme()
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("安全限制：URL 禁止包含内嵌用户名或密码".into());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "目标 URL 缺少主机名".to_string())?
        .to_ascii_lowercase();
    let is_loopback =
        host == "127.0.0.1" || host == "localhost" || host == "[::1]" || host == "::1";
    if !is_loopback {
        return Err(format!(
            "安全限制：仅允许本机回环地址 (127.0.0.1 / localhost / ::1)，拒绝 {host}"
        ));
    }
    if let Some(p) = parsed.port() {
        if p == 0 {
            return Err("安全限制：端口不能为 0".into());
        }
    }
    let normalized = format!(
        "http://{}{}",
        host,
        parsed.port().map(|p| format!(":{p}")).unwrap_or_default()
    );
    Ok(normalized)
}

/// 自动探测 AgentSoul 安装根或源码仓库根目录（不硬编码任何用户路径）。
pub fn discover_app_root() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(root_env) = env::var("AGENT_SOUL_ROOT") {
        let p = PathBuf::from(root_env.trim());
        if p.is_dir() {
            candidates.push(p);
        }
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.to_path_buf());
            if let Some(parent) = dir.parent() {
                candidates.push(parent.to_path_buf());
                if let Some(grand) = parent.parent() {
                    candidates.push(grand.to_path_buf());
                    if let Some(great) = grand.parent() {
                        candidates.push(great.to_path_buf());
                    }
                }
            }
        }
    }
    if let Ok(cwd) = env::current_dir() {
        candidates.push(cwd.clone());
        if let Some(p) = cwd.parent() {
            candidates.push(p.to_path_buf());
            if let Some(g) = p.parent() {
                candidates.push(g.to_path_buf());
            }
        }
    }

    for dir in candidates {
        if is_agent_soul_root(&dir) {
            return Some(dir);
        }
    }
    None
}

fn is_agent_soul_root(dir: &Path) -> bool {
    dir.join("src").join("index.mjs").is_file()
        || dir.join("app").join("current.txt").is_file()
        || (dir.join("current.txt").is_file() && dir.join("app").is_dir())
        || (dir.join("src").join("web").is_dir() && dir.join("package.json").is_file())
}

/// 解析合法的版本目录名（剔除 UTF-8 BOM 与空白，拦截路径穿越字符）。
fn parse_clean_version_str(raw: &str) -> Option<String> {
    let ver = raw.trim().trim_start_matches('\u{feff}').trim();
    if ver.is_empty()
        || ver.contains("..")
        || ver.contains('/')
        || ver.contains('\\')
        || ver.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    Some(ver.to_string())
}

/// 解析严格 SemVer 核心三元组 `(major, minor, patch)`：
/// 剥除空白与前导 `v`/`V`，忽略 `-prerelease` 与 `+build` 后缀，按数值逐段解析。
pub fn parse_semver_core(ver: &str) -> Option<(u64, u64, u64)> {
    let trimmed = ver.trim().trim_start_matches('\u{feff}').trim();
    let trimmed = trimmed.trim_start_matches(['v', 'V']);
    if trimmed.is_empty() {
        return None;
    }
    let no_build = trimmed.split('+').next().unwrap_or(trimmed);
    let core = no_build.split('-').next().unwrap_or(no_build).trim();
    if core.is_empty() {
        return None;
    }
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

/// 严格 SemVer 数值比较（剥除前导 `v`/`V` 并忽略 `-prerelease` / `+build` 后按 `major.minor.patch` 比较）。
/// 若任一方无法解析为有效 SemVer，则回退为去前导 `v` 后的大小写不敏感字典序，绝不 panic。
pub fn compare_semver(a: &str, b: &str) -> std::cmp::Ordering {
    match (parse_semver_core(a), parse_semver_core(b)) {
        (Some(ta), Some(tb)) => ta.cmp(&tb),
        _ => {
            let na = a.trim().trim_start_matches(['v', 'V']).to_ascii_lowercase();
            let nb = b.trim().trim_start_matches(['v', 'V']).to_ascii_lowercase();
            na.cmp(&nb)
        }
    }
}

/// 轻量 SemVer 解析（兼容可选 `v`/`V` 前缀与 `-prerelease` 后缀），用于判断新旧版本大小。
fn parse_semver_tuple(ver: &str) -> Option<(u64, u64, u64, bool)> {
    let trimmed = ver.trim().trim_start_matches(['v', 'V']);
    let (core, is_prerelease) = match trimmed.split_once('-') {
        Some((c, _)) => (c, true),
        None => (trimmed, false),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch, !is_prerelease))
}

/// 比较两个 SemVer 字符串：若 `candidate` 严格新于 `existing` 则返回 `true`。
fn is_semver_newer(candidate: &str, existing: &str) -> bool {
    match (parse_semver_tuple(candidate), parse_semver_tuple(existing)) {
        (Some(a), Some(b)) => a > b,
        (Some(_), None) => true,
        _ => false,
    }
}

/// 原子写入 `app/current.txt`（UTF-8 无 BOM + `\n`），避免中途崩溃损坏版本指针。
fn write_current_txt_atomic(target: &Path, version: &str) -> Result<(), String> {
    use std::io::Write;
    if let Some(parent) = target.parent() {
        if !parent.exists() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let tmp = target.with_extension(format!("txt.{}.tmp", std::process::id()));
    {
        let mut f = fs::File::create(&tmp).map_err(|e| e.to_string())?;
        f.write_all(format!("{version}\n").as_bytes())
            .map_err(|e| e.to_string())?;
        let _ = f.sync_all();
    }
    // Windows 下若目标文件已存在，fs::rename 在部分文件系统/权限下可能失败，先尝试直接 rename，失败后移除旧文件再 rename
    if fs::rename(&tmp, target).is_err() {
        let _ = fs::remove_file(target);
        if let Err(e) = fs::rename(&tmp, target) {
            let _ = fs::remove_file(&tmp);
            return Err(e.to_string());
        }
    }
    Ok(())
}

/// 自愈 2.5.0 老升级脚本将新版本号误写到安装根目录 `current.txt` 而非 `app/current.txt` 的遗留问题：
/// 若 `<root>/current.txt` 读出合法 `root_ver` 且 `<root>/app/<root_ver>/src/index.mjs` 真实存在，
/// 而 `<root>/app/current.txt` 不存在或其版本号比 `root_ver` 更旧，则原子更新 `app/current.txt` 为 `root_ver\n`
/// （UTF-8 无 BOM）并移除多余的根目录 `current.txt`。
pub fn heal_misplaced_root_current_txt(app_root: &Path) -> bool {
    let root_current = app_root.join("current.txt");
    let Ok(raw_root) = fs::read_to_string(&root_current) else {
        return false;
    };
    let Some(root_ver) = parse_clean_version_str(&raw_root) else {
        return false;
    };
    let candidate_entry = app_root
        .join("app")
        .join(&root_ver)
        .join("src")
        .join("index.mjs");
    if !candidate_entry.is_file() {
        return false;
    }

    let app_current = app_root.join("app").join("current.txt");
    let existing_ver = fs::read_to_string(&app_current)
        .ok()
        .and_then(|s| parse_clean_version_str(&s));

    let should_migrate = match existing_ver.as_deref() {
        None => true,
        Some(cur_ver) => is_semver_newer(&root_ver, cur_ver),
    };
    if !should_migrate {
        return false;
    }

    if write_current_txt_atomic(&app_current, &root_ver).is_ok() {
        let _ = fs::remove_file(&root_current);
        return true;
    }
    false
}

/// 自动解析分发版版本号目录 `app/<ver>` 或源码根本身（自动执行 2.5.0 根目录 `current.txt` 自愈迁移）。
pub fn resolve_code_dir(app_root: &Path) -> PathBuf {
    let _ = heal_misplaced_root_current_txt(app_root);
    let current_txt = app_root.join("app").join("current.txt");
    if let Ok(raw) = fs::read_to_string(&current_txt) {
        if let Some(ver) = parse_clean_version_str(&raw) {
            let ver_dir = app_root.join("app").join(&ver);
            if ver_dir.join("src").join("index.mjs").is_file() {
                return ver_dir;
            }
        }
    }
    app_root.to_path_buf()
}

/// 从 `config.local.json` / `config.json` 中提取自定义 `dataDir`（按 `root` 解析相对路径）。
fn read_configured_data_dir(root: &Path) -> Option<PathBuf> {
    for fname in ["config.local.json", "config.json"] {
        let fp = root.join(fname);
        let Ok(raw) = fs::read_to_string(&fp) else {
            continue;
        };
        let cleaned = raw.trim_start_matches('\u{feff}');
        let Ok(val) = serde_json::from_str::<serde_json::Value>(cleaned) else {
            continue;
        };
        if let Some(dir_str) = val
            .get("dataDir")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let p = PathBuf::from(dir_str);
            return Some(if p.is_absolute() { p } else { root.join(p) });
        }
    }
    None
}

/// 探测 `data/token.txt`（支持 AGENT_SOUL_DATA、config.json 自定义 dataDir、应用根 data/token.txt、工作目录 data/token.txt 及 LOCALAPPDATA 兜底）。
pub fn discover_token(app_root: Option<&Path>) -> Option<String> {
    let mut paths = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !paths.contains(&p) {
            paths.push(p);
        }
    };
    if let Ok(data_dir) = env::var("AGENT_SOUL_DATA") {
        let d = data_dir.trim();
        if !d.is_empty() {
            push_unique(PathBuf::from(d).join("token.txt"));
        }
    }
    if let Some(root) = app_root {
        if let Some(cfg_data) = read_configured_data_dir(root) {
            push_unique(cfg_data.join("token.txt"));
        }
        push_unique(root.join("data").join("token.txt"));
        let code_dir = resolve_code_dir(root);
        if code_dir != root {
            if let Some(cfg_data) = read_configured_data_dir(&code_dir) {
                push_unique(cfg_data.join("token.txt"));
            }
            push_unique(code_dir.join("data").join("token.txt"));
        }
    }
    if let Ok(cwd) = env::current_dir() {
        if let Some(cfg_data) = read_configured_data_dir(&cwd) {
            push_unique(cfg_data.join("token.txt"));
        }
        push_unique(cwd.join("data").join("token.txt"));
    }
    if let Ok(local_app) = env::var("LOCALAPPDATA") {
        let trimmed = local_app.trim();
        if !trimmed.is_empty() {
            push_unique(
                PathBuf::from(trimmed)
                    .join("AgentSoul")
                    .join("data")
                    .join("token.txt"),
            );
        }
    }

    for p in paths {
        if let Ok(content) = fs::read_to_string(&p) {
            let t = content
                .trim()
                .trim_start_matches('\u{feff}')
                .trim()
                .to_string();
            if !t.is_empty() {
                return Some(t);
            }
        }
    }
    None
}

/// 收集本机字体搜索目录（优先用户已装现代字体目录，其次系统 Fonts 目录）。
fn font_search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(local_app) = env::var("LOCALAPPDATA") {
        let trimmed = local_app.trim();
        if !trimmed.is_empty() {
            let user_fonts = PathBuf::from(trimmed)
                .join("Microsoft")
                .join("Windows")
                .join("Fonts");
            if user_fonts.is_dir() {
                dirs.push(user_fonts);
            }
        }
    }
    let win_fonts = env::var("SystemRoot")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(|s| PathBuf::from(s).join("Fonts"))
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows\Fonts"));
    if win_fonts.is_dir() {
        dirs.push(win_fonts);
    }
    dirs
}

/// 可变字体文件名黑名单：`egui 0.31 / ab_glyph 0.2` 不支持 `gvar` 变轴实例化，
/// 会将 `NotoSansSC-VF.ttf` (wght=100) / `NotoSerifSC-VF.ttf` (wght=200) 渲染为极细蛛丝字。
#[inline]
pub fn is_variable_font_filename(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.contains("-vf.")
        || lower.contains("_vf.")
        || lower.contains("variablefont")
        || lower.ends_with("-vf")
}

fn discover_fonts_by_candidates(ordered: &[&str]) -> Vec<PathBuf> {
    let dirs = font_search_dirs();
    let mut found = Vec::new();
    for name in ordered {
        if is_variable_font_filename(name) {
            continue;
        }
        for dir in &dirs {
            let p = dir.join(name);
            if p.is_file() && !found.contains(&p) {
                found.push(p);
                break;
            }
        }
    }
    found
}

/// 按规范探测系统 CJK 常规体字体路径列表（黑名单禁入 `*-VF.ttf`，
/// 优先本机静态 CFF `Noto Sans SC (TrueType).otf` / `MiSans-Regular.{ttf,otf}` / 微软雅黑）。
pub fn discover_cjk_font_paths() -> Vec<PathBuf> {
    discover_fonts_by_candidates(&[
        "Noto Sans SC (TrueType).otf",
        "NotoSansSC-Regular.otf",
        "NotoSansSC-Regular.ttf",
        "MiSans-Regular.ttf",
        "MiSans-Regular.otf",
        "MiSans-Normal.ttf",
        "MiSans-Normal.otf",
        "HarmonyOS_Sans_SC_Regular.ttf",
        "HarmonyOS_Sans_SC_Regular.otf",
        "msyh.ttc",
        "msyhbd.ttc",
        "simhei.ttf",
    ])
}

/// 探测真 Bold 字重 CJK 字体路径列表（黑名单禁入 `*-VF.ttf`，
/// 优先 `Noto Sans SC Bold (TrueType).otf` / `MiSans-Bold.{ttf,otf}` / 微软雅黑粗体）。
pub fn discover_bold_cjk_font_paths() -> Vec<PathBuf> {
    discover_fonts_by_candidates(&[
        "Noto Sans SC Bold (TrueType).otf",
        "NotoSansSC-Bold.otf",
        "NotoSansSC-Bold.ttf",
        "MiSans-Bold.ttf",
        "MiSans-Bold.otf",
        "MiSans-Semibold.ttf",
        "MiSans-Semibold.otf",
        "HarmonyOS_Sans_SC_Bold.ttf",
        "HarmonyOS_Sans_SC_Bold.otf",
        "msyhbd.ttc",
        "simhei.ttf",
    ])
}

/// 探测等宽代码 / 遥测字体路径列表（优先 `IBM Plex Mono` / `Cascadia Mono` / `JetBrains Mono` / `Consolas`）。
pub fn discover_mono_font_paths() -> Vec<PathBuf> {
    discover_fonts_by_candidates(&[
        "IBMPlexMono-Regular.ttf",
        "IBMPlexMono-Regular.otf",
        "IBM Plex Mono Regular.ttf",
        "IBMPlexMono-Medium.ttf",
        "CascadiaMono.ttf",
        "CascadiaCode.ttf",
        "JetBrainsMono-Regular.ttf",
        "JetBrainsMonoNL-Regular.ttf",
        "consola.ttf",
        "lucon.ttf",
    ])
}

/// 探测展示衬线字体路径列表（仅接静态 Regular/Medium，黑名单禁入 `*-VF.ttf` 与点阵锯齿 `simsun.ttc`）。
pub fn discover_serif_font_paths() -> Vec<PathBuf> {
    discover_fonts_by_candidates(&[
        "SourceHanSerifCN-Regular.otf",
        "SourceHanSerifSC-Regular.otf",
        "NotoSerifCJKsc-Regular.otf",
        "NotoSerifSC-Regular.otf",
        "NotoSerifSC-Regular.ttf",
        "SourceHanSerifCN-Medium.otf",
        "SourceHanSerifSC-Medium.otf",
        "NotoSerifSC-Medium.otf",
        "NotoSerifSC-Medium.ttf",
        "STSONG.TTF",
        "simfang.ttf",
    ])
}

/// Live2D 纹理及深空墨曜背景的本地路径清单（全部支持多路径探测与优雅回退）。
#[derive(Debug, Clone, Default)]
pub struct AssetManifest {
    pub nebula_bg: Option<PathBuf>,
    pub workshop_bg: Option<PathBuf>,
    pub open: Option<PathBuf>,
    pub blink: Option<PathBuf>,
    pub talk: Option<PathBuf>,
    pub alert: Option<PathBuf>,
    pub happy: Option<PathBuf>,
    pub think: Option<PathBuf>,
    pub focus: Option<PathBuf>,
    pub butterfly: Option<PathBuf>,
    pub sleepy: Option<PathBuf>,
}

impl AssetManifest {
    pub fn loaded_pose_count(&self) -> usize {
        [
            &self.open,
            &self.blink,
            &self.talk,
            &self.alert,
            &self.happy,
            &self.think,
            &self.focus,
            &self.butterfly,
            &self.sleepy,
        ]
        .iter()
        .filter(|p| p.is_some())
        .count()
    }
}

pub fn discover_assets(app_root: Option<&Path>) -> AssetManifest {
    let mut web_roots = Vec::new();
    if let Some(root) = app_root {
        let code_dir = resolve_code_dir(root);
        web_roots.push(code_dir.join("src").join("web"));
        if code_dir != root {
            web_roots.push(root.join("src").join("web"));
        }
    }
    if let Ok(cwd) = env::current_dir() {
        web_roots.push(cwd.join("src").join("web"));
    }

    let pick = |rel_candidates: &[&str]| -> Option<PathBuf> {
        for web in &web_roots {
            for rel in rel_candidates {
                let p = web.join(rel);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
        None
    };

    AssetManifest {
        nebula_bg: pick(&[
            "assets/bg-nebula-ink.jpg",
            "assets/bg-nebula-ink.png",
            "assets/bg_nebula_ink.png",
            "assets/bg_nebula_ink.jpg",
            "assets/bg_nebula_ink.webp",
        ]),
        workshop_bg: pick(&[
            "assets/bg-workshop-sanctum.jpg",
            "assets/bg-workshop-sanctum.png",
            "assets/bg_workshop_sanctum.jpg",
            "assets/bg_workshop_sanctum.png",
        ]),
        open: pick(&[
            "avatars/default/base.png",
            "assets/live2d/open.png",
            "assets/live2d/base.png",
        ]),
        blink: pick(&[
            "avatars/default/eyesClosed.png",
            "assets/live2d/blink.png",
            "assets/live2d/eyesClosed.png",
        ]),
        talk: pick(&[
            "avatars/default/mouthOpen.png",
            "assets/live2d/talk.png",
            "assets/live2d/mouthOpen.png",
        ]),
        alert: pick(&["avatars/default/alert.png", "assets/live2d/alert.png"]),
        happy: pick(&["avatars/default/happy.png", "assets/live2d/happy.png"]),
        think: pick(&["avatars/default/think.png", "assets/live2d/think.png"]),
        focus: pick(&["avatars/default/focus.png", "assets/live2d/focus.png"]),
        butterfly: pick(&[
            "avatars/default/butterfly.png",
            "assets/live2d/butterfly.png",
        ]),
        sleepy: pick(&["avatars/default/sleepy.png", "assets/live2d/sleepy.png"]),
    }
}

/// 编译期内嵌的官方液璃星鲸应用图标（256x256 PNG），覆盖窗口标题栏、系统托盘与顶栏品牌 Logo。
pub const EMBEDDED_APP_ICON_PNG: &[u8] = include_bytes!("../assets/agentsoul-prism-256.png");

/// 将编译期内嵌的官方默认大肥鱼图标 PNG 解码为 `egui::ColorImage`，供顶栏左上角品牌图标无磁盘兜底。
pub fn load_embedded_app_icon_color_image() -> Option<egui::ColorImage> {
    let icon = decode_icon_png(EMBEDDED_APP_ICON_PNG)?;
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [icon.width as usize, icon.height as usize],
        &icon.rgba,
    ))
}

/// 将编译期内嵌的官方默认大肥鱼图标 PNG 解码为 RGBA8 `egui::IconData`，
/// 供主程序入口 `ViewportBuilder::default().with_icon(...)` 挂载窗口与任务栏图标。
#[allow(dead_code)]
pub fn load_embedded_app_icon() -> Option<egui::IconData> {
    decode_icon_png(EMBEDDED_APP_ICON_PNG)
}

/// 运行期公私双轨窗口图标加载器：
/// 优先通过 `V22AssetLocator::resolve_app_icon(256)` 探测本机私享皮肤覆盖（如命中则切换为私享图标）；
/// 未命中或磁盘读取失败时自动回退至编译期内嵌的公开默认大肥鱼旗舰图标。
#[allow(dead_code)]
pub fn load_runtime_app_icon(app_root: Option<&Path>) -> Option<egui::IconData> {
    let locator = crate::ui_assets::V22AssetLocator::discover(app_root);
    if let Some((icon_path, is_private)) = locator.resolve_app_icon(256) {
        if is_private {
            if let Ok(bytes) = fs::read(&icon_path) {
                if let Some(icon) = decode_icon_png(&bytes) {
                    return Some(icon);
                }
            }
        }
    }
    load_embedded_app_icon()
}

fn decode_icon_png(bytes: &[u8]) -> Option<egui::IconData> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    Some(egui::IconData {
        rgba: rgba.into_raw(),
        width,
        height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_app_icon_decodes_valid_rgba8() {
        let icon = load_embedded_app_icon().expect("embedded agentsoul-256.png must decode");
        assert_eq!(icon.width, 256, "official icon width should be 256px");
        assert_eq!(icon.height, 256, "official icon height should be 256px");
        assert_eq!(
            icon.rgba.len(),
            (icon.width as usize) * (icon.height as usize) * 4,
            "RGBA8 buffer byte length must match width * height * 4"
        );
        let visible_pixels = icon.rgba.chunks_exact(4).filter(|px| px[3] > 0).count();
        assert!(
            visible_pixels > 1024,
            "official icon must contain non-transparent artwork pixels"
        );
    }

    #[test]
    fn decode_icon_png_rejects_invalid_bytes() {
        assert!(decode_icon_png(b"").is_none());
        assert!(decode_icon_png(b"not-a-valid-png").is_none());
    }

    #[test]
    fn resolve_code_dir_heals_misplaced_root_current_txt_safely() {
        let tmp_root = std::env::temp_dir().join(format!(
            "as-desktop-current-txt-heal-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_root);

        // 1. 2.5.0 老升级脚本遗留：app/current.txt 仍为 2.5.0，根目录 current.txt 写了 3.1.0（含 BOM），app/3.1.0/src/index.mjs 存在
        let old_entry = tmp_root
            .join("app")
            .join("2.5.0")
            .join("src")
            .join("index.mjs");
        let new_entry = tmp_root
            .join("app")
            .join("3.1.0")
            .join("src")
            .join("index.mjs");
        fs::create_dir_all(old_entry.parent().unwrap()).unwrap();
        fs::create_dir_all(new_entry.parent().unwrap()).unwrap();
        fs::write(&old_entry, "// old core").unwrap();
        fs::write(&new_entry, "// new core").unwrap();
        fs::write(tmp_root.join("app").join("current.txt"), "2.5.0\n").unwrap();
        fs::write(tmp_root.join("current.txt"), "\u{feff}3.1.0\r\n").unwrap();

        let resolved = resolve_code_dir(&tmp_root);
        assert_eq!(resolved, tmp_root.join("app").join("3.1.0"));
        let healed_bytes = fs::read(tmp_root.join("app").join("current.txt")).unwrap();
        assert_eq!(
            healed_bytes, b"3.1.0\n",
            "app/current.txt must be UTF-8 without BOM + LF"
        );
        assert!(
            !tmp_root.join("current.txt").exists(),
            "misplaced root current.txt should be removed after migration"
        );

        // 2. 根目录 current.txt 版本更旧（2.4.0 < 3.1.0）-> 绝不降级 app/current.txt
        let older_entry = tmp_root
            .join("app")
            .join("2.4.0")
            .join("src")
            .join("index.mjs");
        fs::create_dir_all(older_entry.parent().unwrap()).unwrap();
        fs::write(&older_entry, "// older").unwrap();
        fs::write(tmp_root.join("current.txt"), "2.4.0\n").unwrap();
        assert_eq!(
            resolve_code_dir(&tmp_root),
            tmp_root.join("app").join("3.1.0")
        );
        assert_eq!(
            fs::read_to_string(tmp_root.join("app").join("current.txt")).unwrap(),
            "3.1.0\n"
        );

        // 3. 根目录 current.txt 指向不存在的目录或路径穿越 -> 拒绝迁移
        fs::write(tmp_root.join("current.txt"), "9.9.9\n").unwrap();
        assert_eq!(
            resolve_code_dir(&tmp_root),
            tmp_root.join("app").join("3.1.0")
        );
        fs::write(tmp_root.join("current.txt"), "../evil\n").unwrap();
        assert_eq!(
            resolve_code_dir(&tmp_root),
            tmp_root.join("app").join("3.1.0")
        );

        // 4. app/current.txt 缺失时也能自动从根 current.txt 自愈创建
        fs::remove_file(tmp_root.join("app").join("current.txt")).unwrap();
        fs::write(tmp_root.join("current.txt"), "3.1.0").unwrap();
        assert!(is_agent_soul_root(&tmp_root));
        assert_eq!(
            resolve_code_dir(&tmp_root),
            tmp_root.join("app").join("3.1.0")
        );
        assert_eq!(
            fs::read(tmp_root.join("app").join("current.txt")).unwrap(),
            b"3.1.0\n"
        );
        assert!(!tmp_root.join("current.txt").exists());

        let _ = fs::remove_dir_all(&tmp_root);
    }

    #[test]
    fn compare_semver_handles_numeric_ordering_and_prefixes() {
        use std::cmp::Ordering;
        assert_eq!(compare_semver("3.1.1", "3.0.1"), Ordering::Greater);
        assert_eq!(compare_semver("3.2.0", "3.1.1"), Ordering::Greater);
        assert_eq!(compare_semver("3.1.10", "3.1.2"), Ordering::Greater);
        assert_eq!(compare_semver("3.2.0", "3.2.0"), Ordering::Equal);
        assert_eq!(compare_semver("v3.2.0", "3.2.0"), Ordering::Equal);
        assert_eq!(compare_semver("v3.2.0-rc.1", "3.2.0"), Ordering::Equal);
        assert_eq!(compare_semver("3.0.1", "3.1.1"), Ordering::Less);
        assert_eq!(compare_semver("2.9.9", "3.0.0"), Ordering::Less);
    }

    #[test]
    fn variable_font_blacklist_blocks_vf_filenames_in_all_discovery_lists() {
        assert!(is_variable_font_filename("NotoSansSC-VF.ttf"));
        assert!(is_variable_font_filename("NotoSerifSC-VF.ttf"));
        assert!(is_variable_font_filename("Inter_VF.otf"));
        assert!(!is_variable_font_filename("Noto Sans SC (TrueType).otf"));
        assert!(!is_variable_font_filename("MiSans-Regular.otf"));

        for path in discover_cjk_font_paths()
            .into_iter()
            .chain(discover_bold_cjk_font_paths())
            .chain(discover_mono_font_paths())
            .chain(discover_serif_font_paths())
        {
            let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            assert!(
                !is_variable_font_filename(name),
                "font discovery must never return variable font: {name}"
            );
        }
    }
}
