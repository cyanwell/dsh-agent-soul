use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use url::Url;

pub const DEFAULT_HOST: &str = "127.0.0.1";
pub const DEFAULT_PORT: u16 = 7310;
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone)]
pub struct LaunchConfig {
    pub port: u16,
    pub base_url: String,
    pub token: Option<String>,
    pub self_check: bool,
    pub auto_start_core: bool,
    pub pet_mode: bool,
    pub pet_wing_mode: bool,
    pub pet_wing_session_id: Option<String>,
    pub pet_wing_anchor: Option<[i32; 2]>,
    pub emotion_dry_run: bool,
    pub emotion_calibrate: bool,
    pub dry_run_input: Option<PathBuf>,
    pub dry_run_queries: Vec<String>,
    pub dry_run_limit: usize,
    pub dry_run_seed: u64,
    pub dry_run_json: bool,
    pub emotion_bias: Option<String>,
    pub emotion_sens_overrides: Option<String>,
    pub emotion_profile_path: Option<PathBuf>,
    pub save_emotion_profile: Option<PathBuf>,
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
        let mut pet_mode = false;
        let mut pet_wing_mode = false;
        let mut pet_wing_session_id: Option<String> = None;
        let mut pet_wing_anchor: Option<[i32; 2]> = None;
        let mut emotion_dry_run = false;
        let mut emotion_calibrate = false;
        let mut dry_run_input: Option<PathBuf> = None;
        let mut dry_run_queries: Vec<String> = Vec::new();
        let mut dry_run_limit: usize = 60;
        let mut dry_run_seed: u64 = 20261205;
        let mut dry_run_json = false;
        let mut emotion_bias: Option<String> = None;
        let mut emotion_sens_overrides: Option<String> = None;
        let mut emotion_profile_path: Option<PathBuf> = None;
        let mut save_emotion_profile: Option<PathBuf> = None;

        let mut i = 1;
        while i < args.len() {
            match args[i].as_str() {
                "--self-check" => self_check = true,
                "--no-autostart" => auto_start_core = false,
                "--pet" | "--desktop-pet" => pet_mode = true,
                "--pet-wing" => pet_wing_mode = true,
                "--session" => {
                    if let Some(val) = args.get(i + 1) {
                        let t = val.trim();
                        if !t.is_empty() {
                            pet_wing_session_id = Some(t.to_string());
                        }
                        i += 1;
                    } else {
                        return Err("--session 缺少会话 ID 参数".into());
                    }
                }
                "--anchor" => {
                    if let Some(val) = args.get(i + 1) {
                        pet_wing_anchor = Some(parse_anchor_xy(val)?);
                        i += 1;
                    } else {
                        return Err("--anchor 缺少坐标参数".into());
                    }
                }
                "--emotion-dry-run" => emotion_dry_run = true,
                "--emotion-calibrate" | "--calibrate-emotion" => emotion_calibrate = true,
                "--json" => dry_run_json = true,
                "--bias" => {
                    if let Some(val) = args.get(i + 1) {
                        let t = val.trim();
                        if !t.is_empty() {
                            emotion_bias = Some(t.to_string());
                        }
                        i += 1;
                    }
                }
                "--sens" | "--sensitivity" => {
                    if let Some(val) = args.get(i + 1) {
                        let t = val.trim();
                        if !t.is_empty() {
                            emotion_sens_overrides = Some(t.to_string());
                        }
                        i += 1;
                    }
                }
                "--profile" => {
                    if let Some(val) = args.get(i + 1) {
                        let t = val.trim();
                        if !t.is_empty() {
                            emotion_profile_path = Some(PathBuf::from(t));
                        }
                        i += 1;
                    }
                }
                "--save-profile" => {
                    if let Some(val) = args.get(i + 1) {
                        let t = val.trim();
                        if !t.is_empty() {
                            save_emotion_profile = Some(PathBuf::from(t));
                        }
                        i += 1;
                    }
                }
                "--input" => {
                    if let Some(val) = args.get(i + 1) {
                        let t = val.trim();
                        if !t.is_empty() {
                            dry_run_input = Some(PathBuf::from(t));
                        }
                        i += 1;
                    }
                }
                "--queries" => {
                    if let Some(val) = args.get(i + 1) {
                        dry_run_queries = val
                            .split([',', '，'])
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                        i += 1;
                    }
                }
                "--limit" => {
                    if let Some(val) = args.get(i + 1) {
                        if let Ok(n) = val.trim().parse::<usize>() {
                            dry_run_limit = n.clamp(5, 300);
                        }
                        i += 1;
                    }
                }
                "--seed" => {
                    if let Some(val) = args.get(i + 1) {
                        if let Ok(n) = val.trim().parse::<u64>() {
                            dry_run_seed = n;
                        }
                        i += 1;
                    }
                }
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
                arg if arg.starts_with("--session=") => {
                    let t = arg["--session=".len()..].trim().to_string();
                    if !t.is_empty() {
                        pet_wing_session_id = Some(t);
                    }
                }
                arg if arg.starts_with("--anchor=") => {
                    let val = &arg["--anchor=".len()..];
                    pet_wing_anchor = Some(parse_anchor_xy(val)?);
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
            pet_mode,
            pet_wing_mode,
            pet_wing_session_id,
            pet_wing_anchor,
            emotion_dry_run,
            emotion_calibrate,
            dry_run_input,
            dry_run_queries,
            dry_run_limit,
            dry_run_seed,
            dry_run_json,
            emotion_bias,
            emotion_sens_overrides,
            emotion_profile_path,
            save_emotion_profile,
            app_root,
        })
    }
}

/// 解析 `--anchor x,y` 物理像素坐标（完整支持多显示器左副屏负坐标，如 `-1840,240`）。
pub fn parse_anchor_xy(raw: &str) -> Result<[i32; 2], String> {
    let trimmed = raw.trim();
    let Some((xs, ys)) = trimmed.split_once(',') else {
        return Err(format!("无效锚点坐标参数: {raw}（格式应为 x,y）"));
    };
    let x = xs
        .trim()
        .parse::<i32>()
        .map_err(|_| format!("无效锚点 X 坐标: {raw}"))?;
    let y = ys
        .trim()
        .parse::<i32>()
        .map_err(|_| format!("无效锚点 Y 坐标: {raw}"))?;
    Ok([x, y])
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
    let is_loopback = host == "127.0.0.1" || host == "localhost" || host == "[::1]" || host == "::1";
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
        parsed
            .port()
            .map(|p| format!(":{p}"))
            .unwrap_or_default()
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
        || (dir.join("src").join("web").is_dir() && dir.join("package.json").is_file())
}

/// 自动解析分发版版本号目录 `app/<ver>` 或源码根本身。
pub fn resolve_code_dir(app_root: &Path) -> PathBuf {
    let current_txt = app_root.join("app").join("current.txt");
    if let Ok(raw) = fs::read_to_string(&current_txt) {
        let ver = raw.trim().trim_start_matches('\u{feff}').trim();
        if !ver.is_empty() && !ver.contains("..") && !ver.contains('/') && !ver.contains('\\') {
            let ver_dir = app_root.join("app").join(ver);
            if ver_dir.join("src").join("index.mjs").is_file() {
                return ver_dir;
            }
        }
    }
    app_root.to_path_buf()
}

/// 探测 `data/token.txt`（支持 AGENT_SOUL_DATA、应用根 data/token.txt、工作目录 data/token.txt）。
pub fn discover_token(app_root: Option<&Path>) -> Option<String> {
    let mut paths = Vec::new();
    if let Ok(data_dir) = env::var("AGENT_SOUL_DATA") {
        let d = data_dir.trim();
        if !d.is_empty() {
            paths.push(PathBuf::from(d).join("token.txt"));
        }
    }
    if let Some(root) = app_root {
        paths.push(root.join("data").join("token.txt"));
        let code_dir = resolve_code_dir(root);
        if code_dir != root {
            paths.push(code_dir.join("data").join("token.txt"));
        }
    }
    if let Ok(cwd) = env::current_dir() {
        paths.push(cwd.join("data").join("token.txt"));
    }

    for p in paths {
        if let Ok(content) = fs::read_to_string(&p) {
            let t = content.trim().trim_start_matches('\u{feff}').trim().to_string();
            if !t.is_empty() {
                return Some(t);
            }
        }
    }
    None
}

/// 按规范探测 Windows 系统 CJK 字体路径列表。
pub fn discover_cjk_font_paths() -> Vec<PathBuf> {
    let win_fonts = env::var("SystemRoot")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(|s| PathBuf::from(s).join("Fonts"))
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows\Fonts"));

    let ordered = ["msyh.ttc", "msyhbd.ttc", "simhei.ttf", "simsun.ttc"];
    let mut found = Vec::new();
    for name in ordered {
        let p = win_fonts.join(name);
        if p.is_file() {
            found.push(p);
        }
    }
    found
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
        alert: pick(&[
            "avatars/default/alert.png",
            "assets/live2d/alert.png",
        ]),
        happy: pick(&[
            "avatars/default/happy.png",
            "assets/live2d/happy.png",
        ]),
        think: pick(&[
            "avatars/default/think.png",
            "assets/live2d/think.png",
        ]),
        focus: pick(&[
            "avatars/default/focus.png",
            "assets/live2d/focus.png",
        ]),
        butterfly: pick(&[
            "avatars/default/butterfly.png",
            "assets/live2d/butterfly.png",
        ]),
        sleepy: pick(&[
            "avatars/default/sleepy.png",
            "assets/live2d/sleepy.png",
        ]),
    }
}

/// 编译期内嵌的官方应用图标（256x256 PNG），避免依赖外部磁盘路径或默认系统白纸图标。
const EMBEDDED_APP_ICON_PNG: &[u8] = include_bytes!("../../../build/assets/agentsoul-256.png");

/// 将编译期内嵌的官方图标 PNG 解码为 RGBA8 `egui::IconData`，
/// 供主程序入口 `ViewportBuilder::default().with_icon(...)` 挂载窗口与任务栏图标。
#[allow(dead_code)]
pub fn load_embedded_app_icon() -> Option<egui::IconData> {
    decode_icon_png(EMBEDDED_APP_ICON_PNG)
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
    fn phase1_pet_wing_cli_parses_session_and_negative_anchor() {
        let args = vec![
            "AgentSoulNative.exe".to_string(),
            "--pet-wing".to_string(),
            "--port".to_string(),
            "7388".to_string(),
            "--no-autostart".to_string(),
            "--session".to_string(),
            "sess_pet_42".to_string(),
            "--anchor".to_string(),
            "-1840,240".to_string(),
        ];
        let cfg = LaunchConfig::parse_from(&args, |_| None).expect("parse --pet-wing args");
        assert!(cfg.pet_wing_mode);
        assert!(!cfg.pet_mode);
        assert!(!cfg.auto_start_core);
        assert_eq!(cfg.port, 7388);
        assert_eq!(cfg.pet_wing_session_id.as_deref(), Some("sess_pet_42"));
        assert_eq!(cfg.pet_wing_anchor, Some([-1840, 240]));

        // 等号写法与双负坐标同样支持
        let eq_args = vec![
            "AgentSoulNative.exe".to_string(),
            "--pet-wing".to_string(),
            "--session=sess_eq".to_string(),
            "--anchor=-2560,-120".to_string(),
        ];
        let cfg2 = LaunchConfig::parse_from(&eq_args, |_| None).expect("parse = forms");
        assert!(cfg2.pet_wing_mode);
        assert_eq!(cfg2.pet_wing_session_id.as_deref(), Some("sess_eq"));
        assert_eq!(cfg2.pet_wing_anchor, Some([-2560, -120]));

        // 非法锚点报错
        let bad_args = vec![
            "AgentSoulNative.exe".to_string(),
            "--pet-wing".to_string(),
            "--anchor".to_string(),
            "not-a-coord".to_string(),
        ];
        assert!(LaunchConfig::parse_from(&bad_args, |_| None).is_err());

        // 常规 --pet 启动不受影响
        let pet_args = vec!["AgentSoulNative.exe".to_string(), "--pet".to_string()];
        let pet_cfg = LaunchConfig::parse_from(&pet_args, |_| None).expect("parse --pet");
        assert!(pet_cfg.pet_mode);
        assert!(!pet_cfg.pet_wing_mode);
        assert!(pet_cfg.pet_wing_session_id.is_none());
        assert!(pet_cfg.pet_wing_anchor.is_none());
    }
}
