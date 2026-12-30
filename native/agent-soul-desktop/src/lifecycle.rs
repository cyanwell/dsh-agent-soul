use crate::config::{load_embedded_app_icon, resolve_code_dir, LaunchConfig};
use crate::theme::{DesktopShellMode, ThemeId, ThemeOverrides};
use std::collections::VecDeque;
use std::env;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Windows 单实例命名互斥量（用户会话隔离 `Local\`，避免误拦其他会话）。
#[allow(dead_code)]
pub const SINGLE_INSTANCE_MUTEX_NAME: &str = "Local\\AgentSoulNative.SingleInstance";

/// 单实例检测环境变量开关：设为 `1` 时跳过单实例拦截（供自动化测试与多开调试使用）。
pub const NO_SINGLE_INSTANCE_ENV: &str = "AGENT_SOUL_NO_SINGLE_INSTANCE";

/// OneBot WS Token 环境变量名（自然继承，绝不落盘、绝不打印）。
const ONEBOT_WS_TOKEN_ENV: &str = "SOUL_ONEBOT_WS_TOKEN";

/// 可选外部 OneBot 配置文件路径环境变量（仅作动态传入，绝不硬编码任何路径）。
const SNOW_CFG_ENV: &str = "SNOW_CFG";

#[derive(Debug)]
#[allow(dead_code)]
pub enum SingleInstanceOutcome {
    /// 成功获取单实例互斥锁（或由 `--self-check` / `AGENT_SOUL_NO_SINGLE_INSTANCE=1` 显式放行）。
    /// 调用方须在主程序整个生命周期内持有该 Guard，直至退出时自动释放句柄。
    Acquired(SingleInstanceGuard),
    /// 已检测到同会话下运行中的实例，并已尝试将其顶层窗口还原并唤起至前台。
    AlreadyRunning { focused_existing: bool },
}

#[derive(Debug)]
#[allow(dead_code)]
pub struct SingleInstanceGuard {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
    bypassed: bool,
}

impl SingleInstanceGuard {
    /// 获取 `AgentSoulNative` 全局单实例锁：
    /// - 若 `self_check == true` 或环境变量 `AGENT_SOUL_NO_SINGLE_INSTANCE=1`，直接放行；
    /// - Windows 下调用 `CreateMutexW(NULL, FALSE, "Local\\AgentSoulNative.SingleInstance")`；
    /// - 若 `GetLastError() == ERROR_ALREADY_EXISTS`，自动调用 `focus_existing_native_window()`
    ///   唤起已有窗口到前台，并返回 `SingleInstanceOutcome::AlreadyRunning`。
    #[allow(dead_code)]
    pub fn acquire(self_check: bool) -> SingleInstanceOutcome {
        let env_val = env::var(NO_SINGLE_INSTANCE_ENV).ok();
        Self::acquire_with_options(
            SINGLE_INSTANCE_MUTEX_NAME,
            self_check,
            env_val.as_deref(),
            true,
        )
    }

    #[allow(dead_code)]
    pub fn is_bypassed(&self) -> bool {
        self.bypassed
    }

    fn bypassed_guard() -> Self {
        Self {
            #[cfg(windows)]
            handle: std::ptr::null_mut(),
            bypassed: true,
        }
    }

    pub(crate) fn acquire_with_options(
        mutex_name: &str,
        self_check: bool,
        no_single_instance_env: Option<&str>,
        focus_on_duplicate: bool,
    ) -> SingleInstanceOutcome {
        if self_check || is_single_instance_bypass_enabled(no_single_instance_env) {
            return SingleInstanceOutcome::Acquired(Self::bypassed_guard());
        }

        #[cfg(windows)]
        {
            use std::ptr;
            use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
            use windows_sys::Win32::System::Threading::CreateMutexW;

            let wide: Vec<u16> = mutex_name
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();

            unsafe {
                let handle = CreateMutexW(ptr::null(), 0, wide.as_ptr());
                let last_err = GetLastError();
                if handle.is_null() {
                    // 极端情况下创建互斥量失败时不阻塞主程序启动
                    return SingleInstanceOutcome::Acquired(Self::bypassed_guard());
                }
                if last_err == ERROR_ALREADY_EXISTS {
                    CloseHandle(handle);
                    let focused_existing = if focus_on_duplicate {
                        focus_existing_native_window()
                    } else {
                        false
                    };
                    return SingleInstanceOutcome::AlreadyRunning { focused_existing };
                }
                SingleInstanceOutcome::Acquired(Self {
                    handle,
                    bypassed: false,
                })
            }
        }

        #[cfg(not(windows))]
        {
            let _ = (mutex_name, focus_on_duplicate);
            SingleInstanceOutcome::Acquired(Self::bypassed_guard())
        }
    }
}

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        unsafe {
            if !self.handle.is_null() {
                CloseHandle(self.handle);
                self.handle = std::ptr::null_mut();
            }
        }
    }
}

fn is_single_instance_bypass_enabled(val: Option<&str>) -> bool {
    matches!(
        val.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes")
    )
}

/// 窗口标题匹配优先级：优先命中 `AgentSoul Native`，次选 `AgentSoul`（排除安装器/卸载窗）。
///
/// ★ FIX(tray-host-excluded)：必须排除托盘宿主窗口。
///   托盘线程用 `CreateWindowExW(style = 0)` 建了一个标题为 `AgentSoulTrayHost` 的
///   隐藏消息窗口（类名 `AgentSoulTrayHostClass`），它的标题同样含 "AgentSoul"，
///   于是会命中下面第二档。而主窗口被 `hide_to_tray` 用 `ViewportCommand::Visible(false)`
///   隐藏后 `IsWindowVisible == false`，两者并列在最低档（1），
///   `EnumWindows` 谁先枚举到谁就胜出 —— 一旦托盘宿主胜出，
///   `focus_current_process_native_window` 就会对它执行 `ShowWindow(SW_SHOW)`，
///   屏幕上便弹出一个标题为 `AgentSoulTrayHost` 的空白窗口，主窗口依旧不出现。
fn window_title_match_priority(title: &str, visible: bool) -> Option<u8> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return None;
    }
    // ★ FIX(tray-host-excluded)：排除托盘宿主（隐藏消息窗，绝不能当主窗唤起）
    if trimmed.contains("AgentSoulTrayHost") {
        return None;
    }
    if trimmed.contains("安装向导") || trimmed.contains("安装器") || trimmed.contains("卸载")
    {
        return None;
    }
    if trimmed.contains("AgentSoul Native") {
        return Some(if visible { 4 } else { 3 });
    }
    if trimmed.contains("AgentSoul") {
        return Some(if visible { 2 } else { 1 });
    }
    None
}

/// 通过 Win32 `EnumWindows` 寻找标题包含 `AgentSoul Native` 或 `AgentSoul` 的已有顶层窗口，
/// 执行 `ShowWindow(SW_RESTORE)` + `SetForegroundWindow` 将其唤起至前台。
#[cfg(windows)]
#[allow(dead_code)]
pub fn focus_existing_native_window() -> bool {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, EnumWindows, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, IsWindowVisible, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    struct SearchState {
        self_pid: u32,
        best_hwnd: HWND,
        best_pid: u32,
        best_priority: u8,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = &mut *(lparam as *mut SearchState);
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 || pid == state.self_pid {
            return 1;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if copied <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..copied as usize]);
        let visible = IsWindowVisible(hwnd) != 0;
        if let Some(priority) = window_title_match_priority(&title, visible) {
            if priority > state.best_priority {
                state.best_hwnd = hwnd;
                state.best_pid = pid;
                state.best_priority = priority;
                if priority >= 4 {
                    return 0;
                }
            }
        }
        1
    }

    let mut state = SearchState {
        self_pid: std::process::id(),
        best_hwnd: std::ptr::null_mut(),
        best_pid: 0,
        best_priority: 0,
    };

    unsafe {
        let _ = EnumWindows(Some(enum_proc), (&mut state as *mut SearchState) as LPARAM);
        if state.best_hwnd.is_null() {
            return false;
        }
        if state.best_pid != 0 {
            let _ = AllowSetForegroundWindow(state.best_pid);
        }
        let _ = ShowWindow(state.best_hwnd, SW_RESTORE);
        SetForegroundWindow(state.best_hwnd) != 0
    }
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub fn focus_existing_native_window() -> bool {
    false
}

/// 唤起当前进程自己的主窗口到前台（用于系统托盘单击与全局 `Alt+Space` 热键唤醒）。
#[cfg(windows)]
pub fn focus_current_process_native_window() -> bool {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, EnumWindows, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindow,
        SW_RESTORE, SW_SHOW,
    };

    struct SelfWindowSearch {
        self_pid: u32,
        best_hwnd: HWND,
        best_priority: u8,
    }

    unsafe extern "system" fn enum_self_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = &mut *(lparam as *mut SelfWindowSearch);
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != state.self_pid {
            return 1;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if copied <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..copied as usize]);
        let visible = IsWindowVisible(hwnd) != 0;
        if let Some(priority) = window_title_match_priority(&title, visible) {
            if priority > state.best_priority {
                state.best_hwnd = hwnd;
                state.best_priority = priority;
                if priority >= 4 {
                    return 0;
                }
            }
        }
        1
    }

    let mut state = SelfWindowSearch {
        self_pid: std::process::id(),
        best_hwnd: std::ptr::null_mut(),
        best_priority: 0,
    };

    unsafe {
        let _ = EnumWindows(
            Some(enum_self_proc),
            (&mut state as *mut SelfWindowSearch) as LPARAM,
        );
        if state.best_hwnd.is_null() {
            return false;
        }
        let _ = AllowSetForegroundWindow(state.self_pid);
        if IsIconic(state.best_hwnd) != 0 {
            let _ = ShowWindow(state.best_hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(state.best_hwnd, SW_SHOW);
        }
        SetForegroundWindow(state.best_hwnd) != 0
    }
}

#[cfg(not(windows))]
pub fn focus_current_process_native_window() -> bool {
    false
}

// ★ FIX(force-show-main)：直接按窗口标题精确命中主窗并 Win32 强制显示。
//
// 为什么需要它：`hide_to_tray` 用 `ViewportCommand::Visible(false)` 把主窗隐藏后，
// 再发 `ViewportCommand::Visible(true)` 在实机上并不能把窗口唤回来（用户实测托盘
// 左键单击 / 双击都无反应），说明隐藏态下 egui 的 viewport 命令链路没有真正执行到
// winit 的 `set_visible(true)`。而 Win32 的 `ShowWindow` 不受此影响。
//
// 这里用标题前缀 `AgentSoul v` 精确匹配（主窗标题是 `AgentSoul v{APP_VERSION}`），
// 天然排除 `AgentSoulTrayHost` —— 后者不含 " v"。
#[cfg(windows)]
pub fn find_main_window_hwnd() -> usize {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    };

    struct FindMain {
        self_pid: u32,
        hit: HWND,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let s = &mut *(lparam as *mut FindMain);
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != s.self_pid {
            return 1;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if copied <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..copied as usize]);
        if title.trim().starts_with("AgentSoul v") {
            s.hit = hwnd;
            return 0;
        }
        1
    }

    let mut s = FindMain {
        self_pid: std::process::id(),
        hit: std::ptr::null_mut(),
    };

    unsafe {
        let _ = EnumWindows(Some(enum_proc), (&mut s as *mut FindMain) as LPARAM);
    }
    s.hit as usize
}

#[cfg(not(windows))]
pub fn find_main_window_hwnd() -> usize {
    0
}

#[cfg(windows)]
pub fn force_show_main_window() -> bool {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
    };

    let raw = find_main_window_hwnd();
    if raw == 0 {
        return false;
    }
    crate::frame_scheduler::set_main_window_hwnd(raw);
    crate::frame_scheduler::set_main_window_hidden(false);
    let hit = raw as HWND;
    unsafe {
        let _ = AllowSetForegroundWindow(std::process::id());
        let _ = ShowWindow(hit, SW_SHOW);
        let _ = ShowWindow(hit, SW_RESTORE);
        SetForegroundWindow(hit) != 0
    }
}

#[cfg(not(windows))]
pub fn force_show_main_window() -> bool {
    false
}

// ═════════════════════════════════════════════════════════════════════════════
// v2.0.0 桌面端用户偏好持久化 (desktop-prefs.json)
// ═════════════════════════════════════════════════════════════════════════════

const DESKTOP_PREFS_FILENAME: &str = "desktop-prefs.json";

/// 解析桌面端用户偏好存放目录（优先 `AGENT_SOUL_DATA`，其次 `app_root/data`，再次 `./data`）。
pub fn resolve_desktop_prefs_dir(app_root: Option<&Path>) -> PathBuf {
    if let Ok(data_env) = env::var("AGENT_SOUL_DATA") {
        let trimmed = data_env.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Some(root) = app_root {
        return root.join("data");
    }
    env::current_dir()
        .map(|d| d.join("data"))
        .unwrap_or_else(|_| PathBuf::from("data"))
}

/// 读取用户持久化主题偏好（`desktop-prefs.json`），文件不存在或解析失败优雅回退产品默认主题 `IonTide`，绝不 panic。
pub fn load_desktop_theme_pref(data_dir: &Path) -> ThemeId {
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);
    let Ok(raw) = fs::read_to_string(&path) else {
        return ThemeId::default();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return ThemeId::default();
    };
    val.get("theme")
        .and_then(|v| v.as_str())
        .map(ThemeId::from_str_id)
        .unwrap_or_default()
}

/// 保存用户主题偏好到 `desktop-prefs.json`（保留其余既有字段，原子落盘）。
pub fn save_desktop_theme_pref(data_dir: &Path, theme: ThemeId) -> Result<(), String> {
    mutate_desktop_prefs(data_dir, |obj| {
        obj.insert(
            "theme".to_string(),
            serde_json::Value::String(theme.as_str().to_string()),
        );
        obj.insert(
            "themeKey".to_string(),
            serde_json::Value::String(theme.as_str().to_string()),
        );
        obj.remove("customThemeSnapshot");
    })
}

/// Read the selected desktop shell from `desktop-prefs.json`. Older preference files default to Classic.
/// One read for the layout, host and per-preset preferences. The old three
/// root keys remain sufficient for clients that predate the profile map.
#[derive(Default)]
pub struct LayoutPrefs {
    pub host: Option<DesktopShellMode>,
    pub preset: Option<String>,
    pub layout: Option<serde_json::Value>,
    pub last_workspace: Option<crate::ui_preset::UiPreset>,
}

pub fn load_layout_prefs(dir: &Path) -> LayoutPrefs {
    let Some(raw) = fs::read_to_string(dir.join(DESKTOP_PREFS_FILENAME)).ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()) else {
        return LayoutPrefs::default();
    };
    LayoutPrefs {
        host: raw.get("shellMode").and_then(|v| serde_json::from_value(v.clone()).ok()),
        preset: raw.get("uiPreset").and_then(|v| v.as_str()).map(str::to_owned),
        layout: raw.get("uiPresetLayout").cloned(),
        last_workspace: raw.get("lastWorkspacePreset").and_then(|v| v.as_str())
            .and_then(crate::ui_preset::UiPreset::parse),
    }
}

pub(crate) fn load_wallpapers(dir: &Path) -> crate::app_background::Selections {
    use crate::{app_background::Wallpaper,ui_preset::UiPreset};
    let Some(raw)=fs::read_to_string(dir.join(DESKTOP_PREFS_FILENAME)).ok()
        .and_then(|s|serde_json::from_str::<serde_json::Value>(&s).ok())
        else {return Default::default();};
    UiPreset::ALL.into_iter().filter_map(|preset|{
        let id=preset.profile().id;
        let choice:Wallpaper=serde_json::from_value(raw.get("uiWallpapers")?.get(id)?.clone()).ok()?;
        choice.known().then(||(id.to_owned(),choice))
    }).collect()
}

pub(crate) fn save_wallpaper(
    dir:&Path, preset:crate::ui_preset::UiPreset, choice:&crate::app_background::Wallpaper
)->Result<(),String>{
    if !choice.known() {return Err("未知的背景资源".to_owned());}
    let value=serde_json::to_value(choice).map_err(|e|e.to_string())?;
    mutate_desktop_prefs(dir,|obj|{
        let mut map=obj.get("uiWallpapers").and_then(|m|m.as_object()).cloned().unwrap_or_default();
        map.insert(preset.profile().id.to_owned(),value);
        obj.insert("uiWallpapers".to_owned(),serde_json::Value::Object(map));
    })
}

pub fn saved_preset_layout(dir: &Path, preset: crate::ui_preset::UiPreset) -> Option<serde_json::Value> {
    let raw = fs::read_to_string(dir.join(DESKTOP_PREFS_FILENAME)).ok()?;
    let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    value.get("uiPresetLayouts")?.get(preset.profile().id).filter(|x| x.is_object()).cloned()
}

pub fn save_layout_prefs(
    dir: &Path,
    preset: crate::ui_preset::UiPreset,
    layout: &serde_json::Value,
    previous: crate::ui_preset::UiPreset,
) -> Result<(), String> {
    use crate::ui_preset::UiPreset;
    use serde_json::{Value, json};
    let profile = preset.profile();
    if !layout.is_object() { return Err("invalid layout".into()); }
    let prior = if preset != UiPreset::Classic { preset } else { previous };
    mutate_desktop_prefs(dir, |obj| {
        let mut layouts = obj.get("uiPresetLayouts").and_then(Value::as_object)
            .cloned().unwrap_or_default();
        if let (Some(id), Some(saved)) = (
            obj.get("uiPreset").and_then(Value::as_str).and_then(UiPreset::parse),
            obj.get("uiPresetLayout").filter(|x| x.is_object()),
        ) {
            layouts.insert(id.profile().id.to_string(), saved.clone());
        }
        layouts.insert(profile.id.to_string(), layout.clone());
        obj.insert("uiPresetLayouts".into(), Value::Object(layouts));
        obj.insert("uiPreset".into(), json!(profile.id));
        obj.insert("uiPresetLayout".into(), layout.clone());
        obj.insert("shellMode".into(), json!(profile.host));
        obj.insert("lastWorkspacePreset".into(), json!(prior.profile().id));
    })
}

#[allow(dead_code)]
pub fn load_desktop_shell_mode_pref(data_dir: &Path) -> DesktopShellMode {
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);
    let Ok(raw) = fs::read_to_string(path) else {
        return DesktopShellMode::Classic;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return DesktopShellMode::Classic;
    };
    value
        .get("shellMode")
        .and_then(serde_json::Value::as_str)
        .and_then(|mode| {
            serde_json::from_value::<DesktopShellMode>(serde_json::Value::String(mode.to_string()))
                .ok()
        })
        .unwrap_or_default()
}

#[allow(dead_code)]
pub fn load_desktop_ui_preset_pref(data_dir: &Path) -> Option<String> {
    let raw = fs::read_to_string(data_dir.join(DESKTOP_PREFS_FILENAME)).ok()?;
    let value = serde_json::from_str::<serde_json::Value>(&raw).ok()?;
    value.get("uiPreset")?.as_str().map(str::to_ascii_lowercase)
}

#[allow(dead_code)]
pub fn load_desktop_ui_preset_layout_pref(data_dir: &Path) -> Option<serde_json::Value> {
    let raw = fs::read_to_string(data_dir.join(DESKTOP_PREFS_FILENAME)).ok()?;
    let value = serde_json::from_str::<serde_json::Value>(&raw).ok()?;
    value.get("uiPresetLayout").cloned()
}

/// Persist the shell selection while retaining unrelated desktop preferences.
#[allow(dead_code)]
pub fn save_desktop_shell_mode_pref(data_dir: &Path, mode: DesktopShellMode) -> Result<(), String> {
    mutate_desktop_prefs(data_dir, |obj| {
        obj.insert(
            "shellMode".to_string(),
            serde_json::Value::String(
                match mode {
                    DesktopShellMode::Classic => "classic",
                    DesktopShellMode::TideArc => "tide-arc",
                }
                .to_string(),
            ),
        );
    })
}

/// 原子持久化 ION 窗口模式到 `desktop-prefs.json`（经 `mutate_desktop_prefs` 保留全部既有键并在损坏时拒写）。
pub fn save_desktop_ion_window_mode_pref(
    data_dir: &Path,
    mode: crate::ion::IonWindowMode,
) -> Result<(), String> {
    let encoded = crate::config::encode_desktop_prefs(crate::config::DesktopPrefs {
        ion_window_mode: mode,
    });
    let patch: serde_json::Value =
        serde_json::from_str(&encoded).map_err(|e| format!("序列化 ION 窗口模式偏好失败: {e}"))?;
    let mode_val = patch
        .get("ion_window_mode")
        .cloned()
        .ok_or_else(|| "缺失 ion_window_mode 字段".to_string())?;
    mutate_desktop_prefs(data_dir, |obj| {
        obj.insert("ion_window_mode".to_string(), mode_val);
    })
}

#[allow(dead_code)]
pub fn save_desktop_ui_preset_pref(data_dir: &Path, preset: &str) -> Result<(), String> {
    let normalized = preset.trim().to_ascii_lowercase();
    if normalized.is_empty()
        || normalized.len() > 64
        || !normalized
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        return Err("invalid UI preset identifier".to_string());
    }
    mutate_desktop_prefs(data_dir, |obj| {
        obj.insert(
            "uiPreset".to_string(),
            serde_json::Value::String(normalized),
        );
    })
}

#[allow(dead_code)]
pub fn save_desktop_ui_preset_layout_pref(
    data_dir: &Path,
    layout: &serde_json::Value,
) -> Result<(), String> {
    mutate_desktop_prefs(data_dir, |obj| {
        obj.insert("uiPresetLayout".to_string(), layout.clone());
    })
}

/// 读取 `desktop-prefs.json` 中的 ION 星潮物理光学协议参数（缺失或损坏时回退概念默认满血参数）。
pub fn load_desktop_ion_optics_in_dir(data_dir: &Path) -> crate::ion::IonOpticsConfig {
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);
    let Ok(raw) = fs::read_to_string(&path) else {
        return crate::ion::IonOpticsConfig::default();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return crate::ion::IonOpticsConfig::default();
    };
    val.get("ionOptics")
        .and_then(|v| serde_json::from_value::<crate::ion::IonOpticsConfig>(v.clone()).ok())
        .map(crate::ion::IonOpticsConfig::sanitized)
        .unwrap_or_default()
}

/// 原子持久化 ION 星潮物理光学协议参数到 `desktop-prefs.json`。
pub fn save_desktop_ion_optics_in_dir(
    data_dir: &Path,
    cfg: &crate::ion::IonOpticsConfig,
) -> Result<(), String> {
    let clean = cfg.sanitized();
    let v = serde_json::to_value(clean).map_err(|e| format!("序列化 ION 光学参数失败: {e}"))?;
    mutate_desktop_prefs(data_dir, |obj| {
        obj.insert("ionOptics".to_string(), v);
    })
}

pub fn load_tide_arc_restore_pref(data_dir: &Path) -> Option<(ThemeId, DesktopShellMode)> {
    let raw = fs::read_to_string(data_dir.join(DESKTOP_PREFS_FILENAME)).ok()?;
    let prefs = serde_json::from_str::<serde_json::Value>(&raw).ok()?;
    let restore = prefs.get("tideArcRestore")?;
    let theme_raw = restore.get("theme")?.as_str()?;
    let theme = ThemeId::ALL
        .iter()
        .copied()
        .find(|candidate| candidate.as_str().eq_ignore_ascii_case(theme_raw))?;
    let shell_raw = restore.get("shellMode")?.as_str()?;
    let shell = serde_json::from_value::<DesktopShellMode>(serde_json::Value::String(
        shell_raw.to_string(),
    ))
    .ok()?;
    Some((theme, shell))
}

pub fn save_tide_arc_restore_pref(
    data_dir: &Path,
    restore: Option<(ThemeId, DesktopShellMode)>,
) -> Result<(), String> {
    mutate_desktop_prefs(data_dir, |obj| {
        if let Some((theme, shell)) = restore {
            obj.insert(
                "tideArcRestore".to_string(),
                serde_json::json!({
                    "theme": theme.as_str(),
                    "shellMode": match shell {
                        DesktopShellMode::Classic => "classic",
                        DesktopShellMode::TideArc => "tide-arc",
                    },
                }),
            );
        } else {
            obj.remove("tideArcRestore");
        }
    })
}

/// 读取「关窗停 Core」偏好，缺失或损坏时保持兼容默认值 `true`。
pub fn load_stop_core_on_exit_pref(data_dir: &Path) -> bool {
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);
    let Ok(raw) = fs::read_to_string(path) else {
        return true;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return true;
    };
    value
        .get("stopCoreOnExit")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(true)
}

/// 保存「关窗停 Core」偏好并保留桌面设置文件中的其他字段。
pub fn save_stop_core_on_exit_pref(data_dir: &Path, stop_on_exit: bool) -> Result<(), String> {
    mutate_desktop_prefs(data_dir, |obj| {
        obj.insert(
            "stopCoreOnExit".to_string(),
            serde_json::Value::Bool(stop_on_exit),
        );
    })
}

/// Wave 9 P1-18：读取用户持久化动态主题身份 `ThemeKey`（支持 `Builtin` 与 `Custom(slug)`），
/// 防止社区自定义主题在重启后被退回默认内置枚举。
pub fn load_desktop_theme_key_pref(data_dir: &Path) -> crate::theme_runtime_v11::ThemeKey {
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);
    let Ok(raw) = fs::read_to_string(&path) else {
        return crate::theme_runtime_v11::ThemeKey::Builtin(ThemeId::default());
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return crate::theme_runtime_v11::ThemeKey::Builtin(ThemeId::default());
    };
    if let Some(raw_key) = val.get("themeKey").and_then(|v| v.as_str()) {
        if let Ok(parsed) = crate::theme_runtime_v11::ThemeKey::parse(raw_key) {
            return parsed;
        }
    }
    if let Some(raw_theme) = val.get("theme").and_then(|v| v.as_str()) {
        if let Ok(parsed) = crate::theme_runtime_v11::ThemeKey::parse(raw_theme) {
            return parsed;
        }
        return crate::theme_runtime_v11::ThemeKey::Builtin(ThemeId::from_str_id(raw_theme));
    }
    crate::theme_runtime_v11::ThemeKey::Builtin(ThemeId::default())
}

/// Wave 9 P1-18：原子保存动态主题身份 `ThemeKey` 及其可选社区主题快照（供重启后离线即刻还原）。
pub fn save_desktop_theme_key_pref(
    data_dir: &Path,
    key: &crate::theme_runtime_v11::ThemeKey,
    fallback_builtin: ThemeId,
    custom_snapshot: Option<&serde_json::Value>,
) -> Result<(), String> {
    mutate_desktop_prefs(data_dir, |obj| {
        obj.insert(
            "themeKey".to_string(),
            serde_json::Value::String(key.as_str().to_string()),
        );
        match key {
            crate::theme_runtime_v11::ThemeKey::Builtin(id) => {
                obj.insert(
                    "theme".to_string(),
                    serde_json::Value::String(id.as_str().to_string()),
                );
                obj.remove("customThemeSnapshot");
            }
            crate::theme_runtime_v11::ThemeKey::Custom(_) => {
                obj.insert(
                    "theme".to_string(),
                    serde_json::Value::String(fallback_builtin.as_str().to_string()),
                );
                if let Some(snap) = custom_snapshot {
                    obj.insert("customThemeSnapshot".to_string(), snap.clone());
                }
            }
        }
    })
}

/// 读取持久化保存的社区自定义主题快照 JSON（离线重启后可直接交 `DynamicThemeRuntime::apply_remote_snapshot` 还原）。
pub fn load_desktop_custom_theme_snapshot(data_dir: &Path) -> Option<serde_json::Value> {
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);
    let raw = fs::read_to_string(&path).ok()?;
    let val = serde_json::from_str::<serde_json::Value>(&raw).ok()?;
    val.get("customThemeSnapshot")
        .cloned()
        .filter(|v| v.is_object())
}

/// 读取指定数据目录 `desktop-prefs.json` 中的 5 轴主题定制覆写（缺失或损坏时回退默认值并清洗边界）。
pub fn load_desktop_theme_overrides_in_dir(data_dir: &Path) -> crate::theme::ThemeOverrides {
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);
    let Ok(raw) = fs::read_to_string(&path) else {
        return crate::theme::ThemeOverrides::default();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return crate::theme::ThemeOverrides::default();
    };
    val.get("themeOverrides")
        .and_then(|v| serde_json::from_value::<crate::theme::ThemeOverrides>(v.clone()).ok())
        .map(crate::theme::ThemeOverrides::sanitized)
        .unwrap_or_default()
}

/// 保存 5 轴主题定制覆写到指定数据目录的 `desktop-prefs.json`（保留 `"theme"`、`"workspaceLayout"` 等既有键，原子落盘）。
pub fn save_desktop_theme_overrides_in_dir(
    data_dir: &Path,
    overrides: &crate::theme::ThemeOverrides,
) -> Result<(), String> {
    let clean = overrides.clone().sanitized();
    let v = serde_json::to_value(&clean).map_err(|e| format!("序列化主题定制失败: {e}"))?;
    mutate_desktop_prefs(data_dir, |obj| {
        obj.insert("themeOverrides".to_string(), v);
    })
}

/// Wave 9 P1-19：读取用户显式修改过的稀疏主题覆盖记录（与 manifest 默认值严格隔离）。
pub fn load_desktop_explicit_theme_overrides_in_dir(
    data_dir: &Path,
) -> crate::models::ExplicitUserThemeOverrides {
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);
    let Ok(raw) = fs::read_to_string(&path) else {
        return crate::models::ExplicitUserThemeOverrides::default();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return crate::models::ExplicitUserThemeOverrides::default();
    };
    val.get("explicitThemeOverrides")
        .and_then(|v| {
            serde_json::from_value::<crate::models::ExplicitUserThemeOverrides>(v.clone()).ok()
        })
        .unwrap_or_default()
}

/// Wave 9 P1-19：独立持久化用户显式修改过的稀疏主题覆盖记录，确保重启不丢失「用户显式选择 vs manifest 默认」来源信息。
pub fn save_desktop_explicit_theme_overrides_in_dir(
    data_dir: &Path,
    explicit: &crate::models::ExplicitUserThemeOverrides,
) -> Result<(), String> {
    let v = serde_json::to_value(explicit).map_err(|e| format!("序列化显式主题覆盖失败: {e}"))?;
    mutate_desktop_prefs(data_dir, |obj| {
        obj.insert("explicitThemeOverrides".to_string(), v);
    })
}

/// 读取用户持久化 5 轴主题定制覆写（按 `resolve_desktop_prefs_dir(app_root)` 定位 `desktop-prefs.json`）。
#[allow(dead_code)]
pub fn load_desktop_theme_overrides(app_root: Option<&Path>) -> crate::theme::ThemeOverrides {
    let data_dir = resolve_desktop_prefs_dir(app_root);
    load_desktop_theme_overrides_in_dir(&data_dir)
}

/// 持久化 5 轴主题定制覆写到 `desktop-prefs.json`（保留 `"theme"`、`"workspaceLayout"` 等既有键，原子落盘）。
#[allow(dead_code)]
pub fn save_desktop_theme_overrides(
    app_root: Option<&Path>,
    overrides: &crate::theme::ThemeOverrides,
) -> Result<(), String> {
    let data_dir = resolve_desktop_prefs_dir(app_root);
    save_desktop_theme_overrides_in_dir(&data_dir, overrides)
}

fn default_pref_true() -> bool {
    true
}
fn default_left_rail_width() -> f32 {
    248.0
}
fn default_inspector_width() -> f32 {
    420.0
}

/// 弹性三栏工作台左右栏宽与显隐用户偏好（向后兼容写入 `desktop-prefs.json`）。
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceLayoutPrefs {
    #[serde(default = "default_pref_true")]
    pub left_rail_open: bool,
    #[serde(default = "default_left_rail_width")]
    pub left_rail_width: f32,
    #[serde(default = "default_pref_true")]
    pub inspector_open: bool,
    #[serde(default = "default_inspector_width")]
    pub inspector_width: f32,
}

impl Default for WorkspaceLayoutPrefs {
    fn default() -> Self {
        Self {
            left_rail_open: true,
            left_rail_width: 248.0,
            inspector_open: true,
            inspector_width: 420.0,
        }
    }
}

/// 读取 `desktop-prefs.json` 中的三栏布局偏好，缺失或损坏时回退安全默认值。
pub fn load_workspace_layout_pref(data_dir: &Path) -> WorkspaceLayoutPrefs {
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);
    let Ok(raw) = fs::read_to_string(&path) else {
        return WorkspaceLayoutPrefs::default();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return WorkspaceLayoutPrefs::default();
    };
    let mut prefs = val
        .get("workspaceLayout")
        .and_then(|v| serde_json::from_value::<WorkspaceLayoutPrefs>(v.clone()).ok())
        .unwrap_or_default();
    prefs.left_rail_width = prefs.left_rail_width.clamp(190.0, 340.0);
    prefs.inspector_width = prefs.inspector_width.clamp(360.0, 620.0);
    prefs
}

/// 持久化三栏工作台左右栏宽与显隐偏好到 `desktop-prefs.json`（保留其余既有字段）。
pub fn save_workspace_layout_pref(
    data_dir: &Path,
    prefs: WorkspaceLayoutPrefs,
) -> Result<(), String> {
    let v = serde_json::to_value(prefs).map_err(|e| format!("序列化布局偏好失败: {e}"))?;
    mutate_desktop_prefs(data_dir, |obj| {
        obj.insert("workspaceLayout".to_string(), v);
    })
}

/// 读取 `desktop-prefs.json` 中的液璃剧场居中平衡偏好（`true` = 对称悬空居中限宽，`false` = 铺满全宽；缺失默认 `false`）。
pub fn load_theater_centered_pref(data_dir: &Path) -> bool {
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);
    let Ok(raw) = fs::read_to_string(&path) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return false;
    };
    val.get("theaterCentered")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// 持久化液璃剧场居中平衡偏好（`"theaterCentered"`）到 `desktop-prefs.json`（保留其余既有字段）。
pub fn save_theater_centered_pref(data_dir: &Path, centered: bool) -> Result<(), String> {
    mutate_desktop_prefs(data_dir, |obj| {
        obj.insert(
            "theaterCentered".to_string(),
            serde_json::Value::Bool(centered),
        );
    })
}

fn mutate_desktop_prefs<F>(data_dir: &Path, mutate: F) -> Result<(), String>
where
    F: FnOnce(&mut serde_json::Map<String, serde_json::Value>),
{
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

    if !data_dir.exists() {
        fs::create_dir_all(data_dir).map_err(|e| format!("创建偏好目录失败: {e}"))?;
    }
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);

    // 保留既有 JSON 键，绝不因瞬时共享锁或损坏而静默清空
    let mut obj = if path.exists() {
        let mut raw_opt: Option<String> = None;
        let mut last_read_err: Option<std::io::Error> = None;
        for attempt in 0..3 {
            match fs::read_to_string(&path) {
                Ok(s) => {
                    raw_opt = Some(s);
                    break;
                }
                Err(e) => {
                    last_read_err = Some(e);
                    if attempt < 2 {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            }
        }
        let raw = raw_opt.ok_or_else(|| {
            format!(
                "读取既有偏好文件失败，已拒写以防丢失配置: {}",
                last_read_err
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "unknown error".to_string())
            )
        })?;
        if raw.trim().is_empty() {
            serde_json::Map::new()
        } else {
            let val = serde_json::from_str::<serde_json::Value>(&raw)
                .map_err(|e| format!("既有偏好文件 JSON 损坏，已拒写以防清空旧键: {e}"))?;
            val.as_object()
                .cloned()
                .ok_or_else(|| "既有偏好文件根节点非对象，已拒写以防清空旧键".to_string())?
        }
    } else {
        serde_json::Map::new()
    };

    mutate(&mut obj);
    let bytes = serde_json::to_vec_pretty(&serde_json::Value::Object(obj))
        .map_err(|e| format!("序列化偏好失败: {e}"))?;

    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = data_dir.join(format!("{DESKTOP_PREFS_FILENAME}.{pid}.{nanos}.{seq}.tmp"));

    {
        let mut f =
            fs::File::create(&tmp_path).map_err(|e| format!("创建临时偏好文件失败: {e}"))?;
        f.write_all(&bytes)
            .map_err(|e| format!("写入临时偏好文件失败: {e}"))?;
        let _ = f.sync_all();
    }

    // Windows 下对 rename 做最多 5 次 × 15ms 退避重试，严禁降级为非原子直接覆写
    let mut last_err: Option<std::io::Error> = None;
    for attempt in 0..5 {
        match fs::rename(&tmp_path, &path) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                if attempt < 4 {
                    std::thread::sleep(Duration::from_millis(15));
                }
            }
        }
    }
    let _ = fs::remove_file(&tmp_path);
    Err(format!(
        "原子替换偏好文件失败（已重试 5 次）: {}",
        last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "unknown error".to_string())
    ))
}

/// 读取用户已跳过的更新版本号（`desktop-prefs.json` 中的 `"skippedUpdateVersion"`）。
pub fn load_skipped_update_version(data_dir: &Path) -> Option<String> {
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);
    let raw = fs::read_to_string(&path).ok()?;
    let val = serde_json::from_str::<serde_json::Value>(&raw).ok()?;
    val.get("skippedUpdateVersion")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// 持久化（或清除）用户已跳过的更新版本号到 `desktop-prefs.json`（保留其余既有键）。
pub fn save_skipped_update_version(data_dir: &Path, version: Option<&str>) -> Result<(), String> {
    let cleaned = version
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    mutate_desktop_prefs(data_dir, |obj| match cleaned {
        Some(v) => {
            obj.insert(
                "skippedUpdateVersion".to_string(),
                serde_json::Value::String(v),
            );
        }
        None => {
            obj.remove("skippedUpdateVersion");
        }
    })
}

/// 点击主窗口右上角 `X` 时的默认行为偏好（支持每次询问或记住选择）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CloseWindowBehavior {
    #[default]
    Ask,
    HideToTray,
    Exit,
}

impl CloseWindowBehavior {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::HideToTray => "hide_to_tray",
            Self::Exit => "exit",
        }
    }

    pub fn from_str_id(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "hide_to_tray" | "hide" | "tray" => Self::HideToTray,
            "exit" | "quit" => Self::Exit,
            _ => Self::Ask,
        }
    }
}

/// 读取 `desktop-prefs.json` 中点击 `X` 的关闭行为偏好（缺失回退 `Ask`）。
pub fn load_close_window_behavior(data_dir: &Path) -> CloseWindowBehavior {
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);
    let Ok(raw) = fs::read_to_string(&path) else {
        return CloseWindowBehavior::Ask;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return CloseWindowBehavior::Ask;
    };
    val.get("closeWindowBehavior")
        .and_then(|v| v.as_str())
        .map(CloseWindowBehavior::from_str_id)
        .unwrap_or_default()
}

/// 持久化点击 `X` 的关闭行为偏好到 `desktop-prefs.json`（保留其余既有键）。
pub fn save_close_window_behavior(
    data_dir: &Path,
    behavior: CloseWindowBehavior,
) -> Result<(), String> {
    mutate_desktop_prefs(data_dir, |obj| {
        obj.insert(
            "closeWindowBehavior".to_string(),
            serde_json::Value::String(behavior.as_str().to_string()),
        );
    })
}

/// 桌面端偏好快照中的向导完成状态（保持 `#[serde(default)]` 向后兼容，支持 camelCase 与 snake_case）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopSetupPrefs {
    #[serde(default, alias = "setup_wizard_completed")]
    pub setup_wizard_completed: Option<bool>,
    #[serde(default, alias = "spotlight_tour_completed")]
    pub spotlight_tour_completed: Option<bool>,
}

/// 读取 `desktop-prefs.json` 中 AgentSoul 本体 5 步新手向导完成状态（缺失或损坏时返回 `None`）。
pub fn load_setup_wizard_completed(data_dir: &Path) -> Option<bool> {
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);
    let raw = fs::read_to_string(&path).ok()?;
    let prefs = serde_json::from_str::<DesktopSetupPrefs>(&raw).ok()?;
    prefs.setup_wizard_completed
}

/// 持久化 AgentSoul 本体 5 步新手向导完成状态到 `desktop-prefs.json`（保留其余既有键，原子落盘）。
pub fn save_setup_wizard_completed(data_dir: &Path, completed: bool) -> Result<(), String> {
    mutate_desktop_prefs(data_dir, |obj| {
        obj.insert(
            "setupWizardCompleted".to_string(),
            serde_json::Value::Bool(completed),
        );
    })
}

/// 读取 `desktop-prefs.json` 中交互式聚光灯新手指引完成状态（缺失时返回 `None`，视为首次使用）。
pub fn load_spotlight_tour_completed(data_dir: &Path) -> Option<bool> {
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);
    let raw = fs::read_to_string(&path).ok()?;
    let prefs = serde_json::from_str::<DesktopSetupPrefs>(&raw).ok()?;
    prefs.spotlight_tour_completed
}

/// 持久化交互式聚光灯新手指引完成/跳过状态到 `desktop-prefs.json`（保留其余既有键，原子落盘）。
pub fn save_spotlight_tour_completed(data_dir: &Path, completed: bool) -> Result<(), String> {
    mutate_desktop_prefs(data_dir, |obj| {
        obj.insert(
            "spotlightTourCompleted".to_string(),
            serde_json::Value::Bool(completed),
        );
    })
}

/// 纯白极简低功耗模式持久化偏好（存储于 `desktop-prefs.json` 的 `"lowPowerLiteMode"` / `"lowPowerLitePrefs"`）。
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LowPowerLitePrefs {
    /// 是否开启纯白极简低功耗模式。
    pub enabled: bool,
    /// 用户是否显式点击过极简开关或手动选择过主题（置 true 后永不再自动回落覆盖）。
    pub user_explicit: bool,
    /// 切入低功耗模式前用户所用的华丽主题（退出极简模式时无损恢复）。
    pub restore_theme: Option<ThemeId>,
    /// Wave 9 P1-18：切入低功耗模式前的完整 `ThemeKey` 字符串（支持社区 `Custom(id)` 主题无损恢复）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_theme_key: Option<String>,
    /// 完整恢复主题覆写快照，确保从预览进入低功耗时不混入活动预览值。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_overrides: Option<ThemeOverrides>,
    /// 切入低功耗前已保存的桌面壳模式。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_shell_mode: Option<DesktopShellMode>,
    /// 切入低功耗前的命名 UI 预设与规范化布局。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_ui_preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_ui_preset_layout: Option<serde_json::Value>,
    /// 切入低功耗模式前的动效模式（退出极简模式时无损恢复）。
    pub restore_motion_mode: Option<crate::theme::MotionMode>,
    /// 切入低功耗模式前的背景呈现模式（退出极简模式时无损恢复）。
    pub restore_backdrop_mode: Option<crate::theme::BackdropMode>,
}

/// 等待同步到 Core 的最新本地主题意图，409 后会以最新 revision 重发。
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingCoreThemeIntent {
    pub request_id: u64,
    pub active_theme_id: String,
    pub overrides: crate::models::ThemeOverridesRemoteDto,
}

pub fn load_core_theme_revision(data_dir: &Path) -> Option<u64> {
    let raw = fs::read_to_string(data_dir.join(DESKTOP_PREFS_FILENAME)).ok()?;
    let prefs = serde_json::from_str::<serde_json::Value>(&raw).ok()?;
    prefs
        .get("coreThemeRevision")
        .or_else(|| prefs.get("lastSyncedThemeRev"))
        .or_else(|| prefs.get("last_synced_theme_rev"))
        .and_then(serde_json::Value::as_u64)
}

pub fn save_core_theme_revision(data_dir: &Path, revision: Option<u64>) -> Result<(), String> {
    mutate_desktop_prefs(data_dir, |obj| {
        if let Some(value) = revision {
            obj.insert("coreThemeRevision".to_string(), serde_json::json!(value));
            obj.insert("lastSyncedThemeRev".to_string(), serde_json::json!(value));
        } else {
            obj.remove("coreThemeRevision");
            obj.remove("lastSyncedThemeRev");
            obj.remove("last_synced_theme_rev");
        }
    })
}

/// 顶栏左侧角色头像快调弹层的轻量角色偏好（仅作用于当前角色，不改项目与权限）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RoleQuickPrefs {
    /// 用户偏好的称呼（如「船长」「老师」）。
    pub call_me: String,
    /// 回应方式偏好（`concise` 简洁直接 / `warm` 温暖陪伴 / `thorough` 细致严谨）。
    pub response_style: String,
    /// 角色声音 / 提示音开关。
    pub sound_enabled: bool,
}

impl Default for RoleQuickPrefs {
    fn default() -> Self {
        Self {
            call_me: String::new(),
            response_style: "warm".to_string(),
            sound_enabled: true,
        }
    }
}

pub fn load_desktop_role_quick_prefs(data_dir: &Path) -> RoleQuickPrefs {
    let Ok(raw) = fs::read_to_string(data_dir.join(DESKTOP_PREFS_FILENAME)) else {
        return RoleQuickPrefs::default();
    };
    let Ok(prefs) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return RoleQuickPrefs::default();
    };
    prefs
        .get("roleQuickPrefs")
        .and_then(|v| serde_json::from_value::<RoleQuickPrefs>(v.clone()).ok())
        .unwrap_or_default()
}

pub fn save_desktop_role_quick_prefs(
    data_dir: &Path,
    prefs: &RoleQuickPrefs,
) -> Result<(), String> {
    let serialized =
        serde_json::to_value(prefs).map_err(|e| format!("序列化角色快调偏好失败: {e}"))?;
    mutate_desktop_prefs(data_dir, |obj| {
        obj.insert("roleQuickPrefs".to_string(), serialized);
    })
}

pub fn load_pending_core_theme_intent(data_dir: &Path) -> Option<PendingCoreThemeIntent> {
    let raw = fs::read_to_string(data_dir.join(DESKTOP_PREFS_FILENAME)).ok()?;
    let prefs = serde_json::from_str::<serde_json::Value>(&raw).ok()?;
    serde_json::from_value(prefs.get("pendingCoreThemeIntent")?.clone()).ok()
}

pub fn save_pending_core_theme_intent(
    data_dir: &Path,
    intent: Option<&PendingCoreThemeIntent>,
) -> Result<(), String> {
    let serialized = intent
        .map(serde_json::to_value)
        .transpose()
        .map_err(|e| format!("序列化待同步主题意图失败: {e}"))?;
    mutate_desktop_prefs(data_dir, |obj| {
        if let Some(value) = serialized {
            obj.insert("pendingCoreThemeIntent".to_string(), value);
        } else {
            obj.remove("pendingCoreThemeIntent");
        }
    })
}

/// 判断指定数据目录是否已存在用户保存过的 `desktop-prefs.json` 偏好（如 `"theme"`、`"lowPowerLiteMode"` 等）。
/// 若不存在或为空对象则视为首次启动，允许按硬件低配门槛执行一次性温和回落。
pub fn has_saved_desktop_prefs(data_dir: &Path) -> bool {
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);
    let Ok(raw) = fs::read_to_string(&path) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return false;
    };
    val.as_object().is_some_and(|obj| {
        obj.contains_key("theme")
            || obj.contains_key("themeOverrides")
            || obj.contains_key("lowPowerLiteMode")
            || obj.contains_key("lowPowerLitePrefs")
    })
}

/// 读取 `desktop-prefs.json` 中的纯白极简低功耗模式偏好；
/// 未写入过该字段时返回 `None`（区分“用户明确关闭”与“尚未设置”）。
pub fn load_low_power_lite_prefs(data_dir: &Path) -> Option<LowPowerLitePrefs> {
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);
    let raw = fs::read_to_string(&path).ok()?;
    let val = serde_json::from_str::<serde_json::Value>(&raw).ok()?;
    let obj = val.as_object()?;
    if let Some(detail) = obj.get("lowPowerLitePrefs") {
        if let Ok(mut parsed) = serde_json::from_value::<LowPowerLitePrefs>(detail.clone()) {
            if let Some(top_bool) = obj.get("lowPowerLiteMode").and_then(|v| v.as_bool()) {
                parsed.enabled = top_bool;
            }
            return Some(parsed);
        }
    }
    obj.get("lowPowerLiteMode")
        .and_then(|v| v.as_bool())
        .map(|enabled| LowPowerLitePrefs {
            enabled,
            user_explicit: true,
            ..Default::default()
        })
}

/// 持久化纯白极简低功耗模式偏好到 `desktop-prefs.json`（保留其余既有键，原子落盘）。
pub fn save_low_power_lite_prefs(data_dir: &Path, prefs: &LowPowerLitePrefs) -> Result<(), String> {
    let detail_val =
        serde_json::to_value(prefs).map_err(|e| format!("序列化极简低功耗偏好失败: {e}"))?;
    let enabled = prefs.enabled;
    mutate_desktop_prefs(data_dir, |obj| {
        obj.insert(
            "lowPowerLiteMode".to_string(),
            serde_json::Value::Bool(enabled),
        );
        obj.insert("lowPowerLitePrefs".to_string(), detail_val);
    })
}

/// 构造「重启 AgentSoul」子进程的启动参数（纯函数便于无头单测）：
/// 保留端口与 `--no-autostart`，绝不透传 `--self-check` 或命令行明文 token。
pub fn build_relaunch_args(cfg: &LaunchConfig) -> Vec<String> {
    let mut args = vec!["--port".to_string(), cfg.port.to_string()];
    if !cfg.auto_start_core {
        args.push("--no-autostart".to_string());
    }
    args
}

/// 在当前进程释放单实例互斥锁与托管资源之后拉起新的 `AgentSoulNative` 进程实现平滑重启。
pub fn spawn_relaunch_self(cfg: &LaunchConfig) -> Result<(), String> {
    let exe = env::current_exe().map_err(|e| format!("定位当前程序失败: {e}"))?;
    let args = build_relaunch_args(cfg);
    let mut cmd = Command::new(exe);
    cmd.args(args);
    if let Some(tok) = cfg.token.as_deref().filter(|s| !s.trim().is_empty()) {
        cmd.env("AGENT_SOUL_TOKEN", tok);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("重启 AgentSoul 失败: {e}"))
}

// ═════════════════════════════════════════════════════════════════════════════
// v2.0.0 Win32 全局 Alt+Space 灵犀热键服务 (GlobalHotkeyService)
// ═════════════════════════════════════════════════════════════════════════════

const LINGXI_HOTKEY_ID: i32 = 0x4153; // "AS"

pub struct GlobalHotkeyService {
    triggered: Arc<AtomicBool>,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
    registered: bool,
    #[cfg(windows)]
    thread_id: u32,
    #[cfg(windows)]
    worker: Option<JoinHandle<()>>,
}

impl GlobalHotkeyService {
    pub fn disabled() -> Self {
        Self {
            triggered: Arc::new(AtomicBool::new(false)),
            repaint_ctx: Arc::new(Mutex::new(None)),
            registered: false,
            #[cfg(windows)]
            thread_id: 0,
            #[cfg(windows)]
            worker: None,
        }
    }

    /// 启动独立后台监听线程注册全局 `Alt+Space`；`disabled == true`（如 `--self-check`）直接跳过；
    /// 注册冲突时优雅降级为应用内 `Alt+Space`，绝不 panic。
    pub fn start(disabled: bool) -> Self {
        if disabled {
            return Self::disabled();
        }
        #[cfg(windows)]
        {
            use std::mem::zeroed;
            use std::ptr;
            use windows_sys::Win32::System::Threading::GetCurrentThreadId;
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
                RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_NOREPEAT, VK_SPACE,
            };
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                GetMessageW, PeekMessageW, MSG, PM_NOREMOVE, WM_HOTKEY,
            };

            let triggered = Arc::new(AtomicBool::new(false));
            let repaint_ctx: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
            let trig_clone = Arc::clone(&triggered);
            let ctx_clone = Arc::clone(&repaint_ctx);
            let (ready_tx, ready_rx) = mpsc::channel::<(bool, u32)>();

            let spawn_res = std::thread::Builder::new()
                .name("as-global-hotkey".to_string())
                .spawn(move || unsafe {
                    // 强制先创建线程消息队列，确保主线程立即 Drop 时 PostThreadMessageW 必达
                    let mut init_msg: MSG = zeroed();
                    let _ = PeekMessageW(&mut init_msg, ptr::null_mut(), 0, 0, PM_NOREMOVE);

                    let tid = GetCurrentThreadId();
                    let ok = RegisterHotKey(
                        ptr::null_mut(),
                        LINGXI_HOTKEY_ID,
                        MOD_ALT | MOD_NOREPEAT,
                        VK_SPACE as u32,
                    ) != 0;
                    let _ = ready_tx.send((ok, tid));
                    if !ok {
                        return;
                    }

                    let mut msg: MSG = zeroed();
                    while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                        if msg.message == WM_HOTKEY && msg.wParam == LINGXI_HOTKEY_ID as usize {
                            trig_clone.store(true, Ordering::SeqCst);
                            let _ = focus_current_process_native_window();
                            crate::frame_scheduler::set_main_window_hidden(false);
                            if let Ok(guard) = ctx_clone.lock() {
                                if let Some(ctx) = guard.as_ref() {
                                    crate::frame_scheduler::request_repaint_if_visible(ctx);
                                }
                            }
                        }
                    }

                    let _ = UnregisterHotKey(ptr::null_mut(), LINGXI_HOTKEY_ID);
                });

            match spawn_res {
                Ok(handle) => match ready_rx.recv_timeout(Duration::from_millis(800)) {
                    Ok((true, thread_id)) => Self {
                        triggered,
                        repaint_ctx,
                        registered: true,
                        thread_id,
                        worker: Some(handle),
                    },
                    Ok((false, _)) => {
                        let _ = handle.join();
                        Self {
                            triggered,
                            repaint_ctx,
                            registered: false,
                            thread_id: 0,
                            worker: None,
                        }
                    }
                    Err(_) => {
                        // 超时不阻塞主线程 join，避免启动卡死
                        Self {
                            triggered,
                            repaint_ctx,
                            registered: false,
                            thread_id: 0,
                            worker: None,
                        }
                    }
                },
                Err(_) => Self::disabled(),
            }
        }
        #[cfg(not(windows))]
        {
            Self::disabled()
        }
    }

    pub fn attach_egui_ctx(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.repaint_ctx.lock() {
            *guard = Some(ctx);
        }
    }

    pub fn take_triggered(&self) -> bool {
        self.triggered.swap(false, Ordering::SeqCst)
    }

    #[allow(dead_code)]
    pub fn is_registered(&self) -> bool {
        self.registered
    }
}

impl Drop for GlobalHotkeyService {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
            if self.registered && self.thread_id != 0 {
                unsafe {
                    let _ = PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
                }
            }
            if let Some(handle) = self.worker.take() {
                let _ = handle.join();
            }
            self.registered = false;
            self.thread_id = 0;
        }
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// v2.0.0 Win32 系统托盘图标服务 (SystemTrayIcon)
// ═════════════════════════════════════════════════════════════════════════════

#[cfg(windows)]
const WM_TRAY_CALLBACK: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 1;
#[cfg(windows)]
const TRAY_ICON_UID: u32 = 1;
const TRAY_TOOLTIP_TEXT: &str = "AgentSoul v2.5.0 · 后台待命";

/// 原生系统托盘菜单动作（仅通过线程安全队列传递到主线程 `update()` 执行，绝不在 WndProc 中变更 egui 状态）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    /// 左键单/双击托盘图标：隐藏或最小化时呼出置顶，前台显示时收进托盘。
    ToggleMainWindow,
    FocusMainWindow,
    HideToTray,
    ToggleFloatingCompanion,
    RecoverFloatingPet,
    ToggleWallpaperMode,
    OpenChat,
    OpenStage,
    OpenAurabot,
    OpenThemeCenter,
    CheckUpdate,
    CycleTheme,
    RestartCore,
    RestartApp,
    ExitApp,
}

pub const IDM_TRAY_FOCUS: u32 = 1001;
pub const IDM_TRAY_FLOATING: u32 = 1002;
pub const IDM_TRAY_THEME: u32 = 1003;
pub const IDM_TRAY_EXIT: u32 = 1004;
/// 使用 1007 与 dev 分支命令编号体系保持一致，绝不与其余托盘命令 ID 撞号。
pub const IDM_TRAY_RESTART: u32 = 1007;
pub const IDM_TRAY_HIDE: u32 = 1010;
pub const IDM_TRAY_OPEN_CHAT: u32 = 1011;
pub const IDM_TRAY_OPEN_STAGE: u32 = 1012;
pub const IDM_TRAY_OPEN_AURABOT: u32 = 1013;
pub const IDM_TRAY_OPEN_THEME_CENTER: u32 = 1014;
pub const IDM_TRAY_CHECK_UPDATE: u32 = 1015;
pub const IDM_TRAY_RESTART_CORE: u32 = 1016;
pub const IDM_TRAY_WALLPAPER: u32 = 1017;
pub const IDM_TRAY_RECOVER_PET: u32 = 1018;

pub const TRAY_MENU_ITEMS: &[(u32, &str, TrayAction)] = &[
    (IDM_TRAY_FOCUS, "显示主窗口", TrayAction::FocusMainWindow),
    (IDM_TRAY_HIDE, "隐藏到托盘", TrayAction::HideToTray),
    (
        IDM_TRAY_FLOATING,
        "呼出 / 收起悬浮桌宠",
        TrayAction::ToggleFloatingCompanion,
    ),
    (
        IDM_TRAY_RECOVER_PET,
        "恢复悬浮桌宠交互与位置",
        TrayAction::RecoverFloatingPet,
    ),
    (
        IDM_TRAY_WALLPAPER,
        "退出动态壁纸 / 设为动态壁纸",
        TrayAction::ToggleWallpaperMode,
    ),
    (IDM_TRAY_OPEN_CHAT, "打开对话空间", TrayAction::OpenChat),
    (IDM_TRAY_OPEN_STAGE, "打开灵境舞台", TrayAction::OpenStage),
    (
        IDM_TRAY_OPEN_AURABOT,
        "打开 AuraBot 工坊",
        TrayAction::OpenAurabot,
    ),
    (
        IDM_TRAY_OPEN_THEME_CENTER,
        "打开主题中心",
        TrayAction::OpenThemeCenter,
    ),
    (IDM_TRAY_THEME, "切换视觉主题", TrayAction::CycleTheme),
    (IDM_TRAY_CHECK_UPDATE, "检查更新", TrayAction::CheckUpdate),
    (
        IDM_TRAY_RESTART_CORE,
        "重启 Core 引擎",
        TrayAction::RestartCore,
    ),
    (IDM_TRAY_RESTART, "重启 AgentSoul", TrayAction::RestartApp),
    (
        IDM_TRAY_EXIT,
        "退出 AgentSoul（彻底关闭）",
        TrayAction::ExitApp,
    ),
];

pub fn tray_command_id_to_action(cmd_id: u32) -> Option<TrayAction> {
    TRAY_MENU_ITEMS
        .iter()
        .find(|(id, _, _)| *id == cmd_id)
        .map(|(_, _, action)| *action)
}

fn encode_utf16_nul(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

static TRAY_ACTIVATE_FLAG: AtomicBool = AtomicBool::new(false);
static TRAY_REPAINT_CTX: OnceLock<Mutex<Option<egui::Context>>> = OnceLock::new();
static TRAY_ACTION_QUEUE: OnceLock<Mutex<VecDeque<TrayAction>>> = OnceLock::new();

fn tray_action_wakes_main_window(action: TrayAction) -> bool {
    matches!(
        action,
        TrayAction::ToggleMainWindow
            | TrayAction::FocusMainWindow
            | TrayAction::OpenChat
            | TrayAction::OpenStage
            | TrayAction::OpenAurabot
            | TrayAction::OpenThemeCenter
            | TrayAction::CheckUpdate
            | TrayAction::ExitApp
    )
}

fn enqueue_tray_action(action: TrayAction) {
    let lock = TRAY_ACTION_QUEUE.get_or_init(|| Mutex::new(VecDeque::new()));
    if let Ok(mut queue) = lock.lock() {
        queue.push_back(action);
    }

    // ★ FIX(tray-direct-show)：主窗被 `ViewportCommand::Visible(false)` 隐藏后，
    //   winit 不再投递窗口事件，eframe 的主循环停在 Wait —— 排队的 tray action
    //   因此永远没人消费，点托盘自然毫无反应（实测 hwnd 一直 visible=false，
    //   而手工 ShowWindow 立刻能把它变可见）。
    //
    //   所以在**托盘线程里**直接把主窗 ShowWindow 出来，不等主循环：
    //   窗口一变可见，Windows 会补发 WM_SHOWWINDOW，winit 收到后主循环即被唤醒，
    //   随后正常 drain 队列、把 hidden_to_tray 置回 false，UI 照常绘制。
    // A hidden eframe viewport may be asleep, so wake it before the main-thread
    // shutdown path drains ExitApp and runs on_exit cleanup.
    if tray_action_wakes_main_window(action) {
        #[cfg(windows)]
        {
            let _ = force_show_main_window();
        }
    }
    if matches!(
        action,
        TrayAction::FocusMainWindow
            | TrayAction::OpenChat
            | TrayAction::OpenStage
            | TrayAction::OpenAurabot
            | TrayAction::OpenThemeCenter
            | TrayAction::CheckUpdate
    ) {
        TRAY_ACTIVATE_FLAG.store(true, Ordering::SeqCst);
        let _ = focus_current_process_native_window();
    }
    if let Some(ctx_lock) = TRAY_REPAINT_CTX.get() {
        if let Ok(guard) = ctx_lock.lock() {
            if let Some(ctx) = guard.as_ref() {
                crate::frame_scheduler::request_repaint_if_visible(ctx);
            }
        }
    }
}

/// 弹出原生 Win32 托盘右键菜单，RAII 守卫确保 `DestroyMenu` 100% 释放句柄零泄漏。
#[cfg(windows)]
unsafe fn show_tray_context_menu(hwnd: windows_sys::Win32::Foundation::HWND) {
    use std::ptr;
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, PostMessageW, SetForegroundWindow,
        TrackPopupMenu, HMENU, MF_SEPARATOR, MF_STRING, TPM_NONOTIFY, TPM_RETURNCMD,
        TPM_RIGHTBUTTON, WM_NULL,
    };

    struct PopupMenuGuard(HMENU);
    impl Drop for PopupMenuGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = DestroyMenu(self.0);
                }
            }
        }
    }

    let hmenu = CreatePopupMenu();
    if hmenu.is_null() {
        return;
    }
    let _menu_guard = PopupMenuGuard(hmenu);

    for &(cmd_id, label, action) in TRAY_MENU_ITEMS {
        if matches!(action, TrayAction::OpenChat | TrayAction::RestartCore) {
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, ptr::null());
        }
        let wide = encode_utf16_nul(label);
        let _ = AppendMenuW(hmenu, MF_STRING, cmd_id as usize, wide.as_ptr());
    }

    let mut pt = POINT { x: 0, y: 0 };
    let _ = GetCursorPos(&mut pt);
    // MSDN 规范：TrackPopupMenu 前置顶宿主隐藏窗口，结束后投递 WM_NULL，确保点外部立刻关闭菜单
    let _ = SetForegroundWindow(hwnd);
    let selected = TrackPopupMenu(
        hmenu,
        TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
        pt.x,
        pt.y,
        0,
        hwnd,
        ptr::null(),
    );
    let _ = PostMessageW(hwnd, WM_NULL, 0, 0);

    if selected > 0 {
        if let Some(action) = tray_command_id_to_action(selected as u32) {
            enqueue_tray_action(action);
        }
    }
}

#[cfg(windows)]
unsafe extern "system" fn tray_host_wnd_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DefWindowProcW, DestroyWindow, PostQuitMessage, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY,
        WM_LBUTTONUP, WM_RBUTTONUP,
    };
    match msg {
        WM_TRAY_CALLBACK => {
            let ev = (lparam as u32) & 0xFFFF;
            // ★ FIX(tray-toggle-dedup)：只认 WM_LBUTTONUP，不再叠加 WM_LBUTTONDBLCLK。
            //   原来两个事件都会 enqueue 一次 ToggleMainWindow —— 用户点快一点（被 Windows
            //   判定成双击）就会连续收到两条：第一条 restore_from_tray 把窗口显出来，
            //   第二条紧接着又 hide_to_tray 收回去，净效果就是「点了没反应」。
            if ev == WM_LBUTTONUP {
                enqueue_tray_action(TrayAction::ToggleMainWindow);
            } else if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                show_tray_context_menu(hwnd);
            }
            0
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// 从编译期内嵌 256×256 官方 PNG 图标生成 32×32 原生 Win32 `HICON`（失败优雅回退系统默认图标）。
#[cfg(windows)]
unsafe fn create_tray_hicon(
    hinstance: windows_sys::Win32::Foundation::HINSTANCE,
) -> (windows_sys::Win32::UI::WindowsAndMessaging::HICON, bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIcon, LoadIconW, IDI_APPLICATION};

    if let Some(icon) = load_embedded_app_icon() {
        let src_w = icon.width as usize;
        let src_h = icon.height as usize;
        if src_w > 0 && src_h > 0 && icon.rgba.len() == src_w * src_h * 4 {
            const DST: usize = 32;
            let mut xor_bgra = vec![0u8; DST * DST * 4];
            let mut and_mask = vec![0u8; DST * (DST / 8)];
            for dy in 0..DST {
                let sy = (dy * src_h / DST).min(src_h - 1);
                for dx in 0..DST {
                    let sx = (dx * src_w / DST).min(src_w - 1);
                    let si = (sy * src_w + sx) * 4;
                    let r = icon.rgba[si];
                    let g = icon.rgba[si + 1];
                    let b = icon.rgba[si + 2];
                    let a = icon.rgba[si + 3];
                    let di = (dy * DST + dx) * 4;
                    xor_bgra[di] = b;
                    xor_bgra[di + 1] = g;
                    xor_bgra[di + 2] = r;
                    xor_bgra[di + 3] = a;
                    if a < 16 {
                        let byte_idx = dy * (DST / 8) + (dx / 8);
                        let bit_mask = 1u8 << (7 - (dx % 8));
                        and_mask[byte_idx] |= bit_mask;
                    }
                }
            }
            let hicon = CreateIcon(
                hinstance,
                DST as i32,
                DST as i32,
                1,
                32,
                and_mask.as_ptr(),
                xor_bgra.as_ptr(),
            );
            if !hicon.is_null() {
                return (hicon, true);
            }
        }
    }

    (LoadIconW(std::ptr::null_mut(), IDI_APPLICATION), false)
}

pub struct SystemTrayIcon {
    active: bool,
    last_tooltip: String,
    #[cfg(windows)]
    hwnd_raw: usize,
    #[cfg(windows)]
    worker: Option<JoinHandle<()>>,
}

impl SystemTrayIcon {
    pub fn disabled() -> Self {
        Self {
            active: false,
            last_tooltip: String::new(),
            #[cfg(windows)]
            hwnd_raw: 0,
            #[cfg(windows)]
            worker: None,
        }
    }

    /// 挂载 Windows 系统托盘图标；`disabled == true`（`--self-check`）自动跳过。
    /// 退出 `Drop` 时自动调用 `Shell_NotifyIconW(NIM_DELETE, ...)` 彻底清理，绝不留幽灵图标。
    pub fn start(disabled: bool) -> Self {
        if disabled {
            return Self::disabled();
        }
        #[cfg(windows)]
        {
            use std::mem::{size_of, zeroed};
            use std::ptr;
            use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
            use windows_sys::Win32::UI::Shell::{
                Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
                NOTIFYICONDATAW,
            };
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                CreateWindowExW, DestroyIcon, DestroyWindow, DispatchMessageW, GetMessageW,
                RegisterClassW, TranslateMessage, MSG, WNDCLASSW,
            };

            let (ready_tx, ready_rx) = mpsc::channel::<(bool, usize)>();
            let spawn_res = std::thread::Builder::new()
                .name("as-system-tray".to_string())
                .spawn(move || unsafe {
                    let hinst = GetModuleHandleW(ptr::null());
                    let class_name: Vec<u16> = "AgentSoulTrayHostClass"
                        .encode_utf16()
                        .chain(std::iter::once(0))
                        .collect();
                    let wnd_title: Vec<u16> = "AgentSoulTrayHost"
                        .encode_utf16()
                        .chain(std::iter::once(0))
                        .collect();

                    let wc = WNDCLASSW {
                        style: 0,
                        lpfnWndProc: Some(tray_host_wnd_proc),
                        cbClsExtra: 0,
                        cbWndExtra: 0,
                        hInstance: hinst,
                        hIcon: ptr::null_mut(),
                        hCursor: ptr::null_mut(),
                        hbrBackground: ptr::null_mut(),
                        lpszMenuName: ptr::null(),
                        lpszClassName: class_name.as_ptr(),
                    };
                    let _ = RegisterClassW(&wc);

                    let hwnd = CreateWindowExW(
                        0,
                        class_name.as_ptr(),
                        wnd_title.as_ptr(),
                        0,
                        0,
                        0,
                        0,
                        0,
                        ptr::null_mut(),
                        ptr::null_mut(),
                        hinst,
                        ptr::null(),
                    );
                    if hwnd.is_null() {
                        let _ = ready_tx.send((false, 0));
                        return;
                    }

                    let (hicon, owns_icon) = create_tray_hicon(hinst);
                    let mut nid: NOTIFYICONDATAW = zeroed();
                    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
                    nid.hWnd = hwnd;
                    nid.uID = TRAY_ICON_UID;
                    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
                    nid.uCallbackMessage = WM_TRAY_CALLBACK;
                    nid.hIcon = hicon;

                    let tip_utf16: Vec<u16> = TRAY_TOOLTIP_TEXT.encode_utf16().collect();
                    let max_copy = tip_utf16.len().min(nid.szTip.len().saturating_sub(1));
                    nid.szTip[..max_copy].copy_from_slice(&tip_utf16[..max_copy]);
                    nid.szTip[max_copy] = 0;

                    let added = Shell_NotifyIconW(NIM_ADD, &nid) != 0;
                    let _ = ready_tx.send((added, hwnd as usize));
                    if !added {
                        let _ = DestroyWindow(hwnd);
                        if owns_icon && !hicon.is_null() {
                            let _ = DestroyIcon(hicon);
                        }
                        return;
                    }

                    let mut msg: MSG = zeroed();
                    while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }

                    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                    if owns_icon && !hicon.is_null() {
                        let _ = DestroyIcon(hicon);
                    }
                });

            match spawn_res {
                Ok(handle) => match ready_rx.recv_timeout(Duration::from_millis(1200)) {
                    Ok((true, hwnd_raw)) if hwnd_raw != 0 => Self {
                        active: true,
                        last_tooltip: TRAY_TOOLTIP_TEXT.to_string(),
                        hwnd_raw,
                        worker: Some(handle),
                    },
                    Ok(_) => {
                        let _ = handle.join();
                        Self::disabled()
                    }
                    Err(_) => {
                        // 超时或信道断连时绝不在主线程无限阻塞 join
                        Self::disabled()
                    }
                },
                Err(_) => Self::disabled(),
            }
        }
        #[cfg(not(windows))]
        {
            Self::disabled()
        }
    }

    pub fn attach_egui_ctx(&self, ctx: egui::Context) {
        let lock = TRAY_REPAINT_CTX.get_or_init(|| Mutex::new(None));
        if let Ok(mut guard) = lock.lock() {
            *guard = Some(ctx);
        }
    }

    #[allow(dead_code)]
    pub fn take_activate_requested(&self) -> bool {
        TRAY_ACTIVATE_FLAG.swap(false, Ordering::SeqCst)
    }

    /// 排空全部待主线程处理的系统托盘点击/右键菜单动作。
    pub fn drain_actions(&self) -> Vec<TrayAction> {
        let mut out = Vec::new();
        let lock = TRAY_ACTION_QUEUE.get_or_init(|| Mutex::new(VecDeque::new()));
        if let Ok(mut queue) = lock.lock() {
            while let Some(act) = queue.pop_front() {
                out.push(act);
            }
        }
        if TRAY_ACTIVATE_FLAG.swap(false, Ordering::SeqCst)
            && !out.contains(&TrayAction::FocusMainWindow)
        {
            out.push(TrayAction::FocusMainWindow);
        }
        out
    }

    #[allow(dead_code)]
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// 仅当新悬停气泡文案与上次不同时才下发 Win32 `Shell_NotifyIconW(NIM_MODIFY)`，零无效系统调用。
    /// 返回 `true` 表示本次确实触发了文案变更更新。
    pub fn update_tooltip(&mut self, text: &str) -> bool {
        let clean = text.trim();
        if clean.is_empty() || self.last_tooltip == clean {
            return false;
        }
        self.last_tooltip = clean.to_string();
        if !self.active {
            return true;
        }
        #[cfg(windows)]
        {
            if self.hwnd_raw != 0 {
                use std::mem::{size_of, zeroed};
                use windows_sys::Win32::Foundation::HWND;
                use windows_sys::Win32::UI::Shell::{
                    Shell_NotifyIconW, NIF_TIP, NIM_MODIFY, NOTIFYICONDATAW,
                };
                unsafe {
                    let mut nid: NOTIFYICONDATAW = zeroed();
                    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
                    nid.hWnd = self.hwnd_raw as HWND;
                    nid.uID = TRAY_ICON_UID;
                    nid.uFlags = NIF_TIP;
                    let tip_utf16: Vec<u16> = clean.encode_utf16().collect();
                    let max_copy = tip_utf16.len().min(nid.szTip.len().saturating_sub(1));
                    nid.szTip[..max_copy].copy_from_slice(&tip_utf16[..max_copy]);
                    nid.szTip[max_copy] = 0;
                    let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
                }
            }
        }
        true
    }
}

impl Drop for SystemTrayIcon {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::HWND;
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                PostMessageW, WM_CANCELMODE, WM_CLOSE,
            };
            if self.active && self.hwnd_raw != 0 {
                unsafe {
                    // 先发 WM_CANCELMODE 收起可能正在 TrackPopupMenu 模态阻塞的右键菜单，再发 WM_CLOSE
                    let _ = PostMessageW(self.hwnd_raw as HWND, WM_CANCELMODE, 0, 0);
                    let _ = PostMessageW(self.hwnd_raw as HWND, WM_CLOSE, 0, 0);
                }
            }
            if let Some(handle) = self.worker.take() {
                let _ = handle.join();
            }
            self.active = false;
            self.hwnd_raw = 0;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreOwnership {
    /// 外部已有 Core 在监听该端口，无感接管，退出时不关闭它。
    AttachedExisting,
    /// 由本桌面端后台无黑窗拉起并绑定 JobObject 联杀保护。
    SpawnedByDesktop { pid: u32, job_attached: bool },
    /// 暂未连接（离线 / 正在启动 / 启动失败）。
    Offline { reason: String },
}

pub struct CoreLifecycle {
    pub ownership: CoreOwnership,
    pub stop_on_exit: bool,
    child: Option<Child>,
    #[cfg(windows)]
    job: Option<WindowsJobObject>,
}

impl CoreLifecycle {
    pub fn attached_existing() -> Self {
        Self {
            ownership: CoreOwnership::AttachedExisting,
            stop_on_exit: false,
            child: None,
            #[cfg(windows)]
            job: None,
        }
    }

    pub fn offline(reason: impl Into<String>) -> Self {
        Self {
            ownership: CoreOwnership::Offline {
                reason: reason.into(),
            },
            stop_on_exit: false,
            child: None,
            #[cfg(windows)]
            job: None,
        }
    }

    /// 尝试定位 `runtime/node.exe`（或 PATH `node`）与 `app/<ver>/src/index.mjs`（或 `src/index.mjs`），
    /// 在后台无黑窗拉起 AgentSoul Core，并绑定 Windows `JobObject` (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`)。
    pub fn spawn_managed(cfg: &LaunchConfig) -> Self {
        let Some(root) = cfg.app_root.as_deref() else {
            return Self::offline("未定位到 AgentSoul 应用目录，等待手动启动 Core");
        };
        let Some(entry) = find_core_entry(root) else {
            return Self::offline("未找到 src/index.mjs 入口脚本");
        };
        let Some(node_bin) = find_node_binary(root) else {
            return Self::offline("未找到 runtime/node.exe 或系统 PATH 中的 node");
        };

        let mut cmd = Command::new(&node_bin);
        cmd.arg(&entry)
            .current_dir(root)
            .env("AGENT_SOUL_HOME", root)
            .env("AGENT_SOUL_CHAT", "off")
            .env("AGENT_SOUL_PORT", cfg.port.to_string())
            .env("AGENT_SOUL_SUPERVISED", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        if let Some(tok) = &cfg.token {
            cmd.env("AGENT_SOUL_TOKEN", tok);
        }

        // OneBot WS Token：若当前进程已设置 SOUL_ONEBOT_WS_TOKEN 则自然继承；
        // 若未设置且环境变量 SNOW_CFG 与 root/tools/read-onebot-token.mjs、runtime/node.exe 均存在，
        // 则在内存中短时读取并注入给子 Core（绝不打印、绝不落盘、绝不硬编码任何路径）。
        if !has_non_empty_env(ONEBOT_WS_TOKEN_ENV) {
            if let Some(ws_tok) = probe_onebot_ws_token(root) {
                cmd.env(ONEBOT_WS_TOKEN_ENV, ws_tok);
            }
        }

        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        match cmd.spawn() {
            Ok(child) => {
                let pid = child.id();
                #[cfg(windows)]
                let (job, job_attached) = match WindowsJobObject::create_kill_on_close() {
                    Ok(j) => {
                        let ok = j.assign_process(child.as_raw_handle());
                        (Some(j), ok)
                    }
                    Err(_) => (None, false),
                };
                #[cfg(not(windows))]
                let job_attached = false;

                let prefs_dir = resolve_desktop_prefs_dir(cfg.app_root.as_deref());
                let saved_stop_on_exit = load_stop_core_on_exit_pref(&prefs_dir);
                Self {
                    ownership: CoreOwnership::SpawnedByDesktop { pid, job_attached },
                    stop_on_exit: saved_stop_on_exit,
                    child: Some(child),
                    #[cfg(windows)]
                    job,
                }
            }
            Err(e) => Self::offline(format!("拉起 Core 失败: {e}")),
        }
    }

    pub fn is_spawned_by_self(&self) -> bool {
        matches!(self.ownership, CoreOwnership::SpawnedByDesktop { .. })
    }

    pub fn status_label(&self) -> String {
        match &self.ownership {
            CoreOwnership::AttachedExisting => "接管已有 Core".to_string(),
            CoreOwnership::SpawnedByDesktop { pid, job_attached } => {
                if *job_attached {
                    format!("托管拉起 PID {pid} (JobObject)")
                } else {
                    format!("托管拉起 PID {pid}")
                }
            }
            CoreOwnership::Offline { reason } => format!("离线: {reason}"),
        }
    }

    /// 退出前解绑 JobObject 联杀保护（当用户取消勾选「关窗停 Core」，即 `stop_on_exit == false`）：
    /// 在关闭 Job 句柄**之前**清除 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`（将 `LimitFlags` 置 `0`），
    /// 并释放进程与 Job 句柄但不 kill 子进程，确保 Core 在桌面端退出后继续在后台存活。
    pub fn detach_on_exit(&mut self) -> bool {
        self.child = None;
        #[cfg(windows)]
        let ok = if let Some(job) = self.job.take() {
            let cleared = job.clear_kill_on_close();
            drop(job);
            cleared
        } else {
            true
        };
        #[cfg(not(windows))]
        let ok = true;

        if let CoreOwnership::SpawnedByDesktop { job_attached, .. } = &mut self.ownership {
            *job_attached = false;
        }
        ok
    }

    /// 退出前优雅收尾：若由自己拉起且启用退出收尾，等待子进程退出（JobObject 兜底联杀）；
    /// 若用户选择「退出后保留 Core 在后台运行」（stop_on_exit == false），则在释放句柄前
    /// 主动清除 JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE，避免 Windows 关闭句柄时误杀 Core。
    pub fn shutdown_if_managed(&mut self) {
        if !self.is_spawned_by_self() {
            return;
        }
        if !self.stop_on_exit {
            let _ = self.detach_on_exit();
            return;
        }
        if let Some(mut child) = self.child.take() {
            // 给 Core 最多 900ms 完成 /api/shutdown 写回索引缓存，超时后再杀
            for _ in 0..18 {
                if let Ok(Some(_)) = child.try_wait() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// 轮询等待旧 Core 的监听端口与单实例锁（`data/core.lock`）释放，避免新 Core 命中 `EADDRINUSE` 或锁冲突秒退。
    pub fn wait_for_core_release(cfg: &LaunchConfig, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], cfg.port));
        let lock_path = resolve_desktop_prefs_dir(cfg.app_root.as_deref()).join("core.lock");
        loop {
            let port_busy = std::net::TcpStream::connect_timeout(
                &addr,
                Duration::from_millis(60),
            )
            .is_ok();
            let lock_exists = lock_path.exists();
            if !port_busy && !lock_exists {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// 重启专用收尾（P0-2 根治）：无视 `stop_on_exit` 偏好，先等待既有托管子进程优雅退出（超时兜底强杀），
    /// 再轮询等待旧 Core 端口与 `core.lock` 彻底释放（总上限 3s），确保紧接着的 `spawn_managed` 不会双双退出。
    pub fn stop_for_restart(&mut self, cfg: &LaunchConfig) {
        let started = Instant::now();
        let total_budget = Duration::from_secs(3);
        if let Some(mut child) = self.child.take() {
            let child_deadline = started + Duration::from_millis(1800);
            loop {
                if let Ok(Some(_)) = child.try_wait() {
                    break;
                }
                if Instant::now() >= child_deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        #[cfg(windows)]
        {
            // 显式释放旧 JobObject（旧子进程已退出或被终止，清标后丢弃避免误伤无关句柄）
            if let Some(job) = self.job.take() {
                let _ = job.clear_kill_on_close();
                drop(job);
            }
        }
        let remaining = total_budget.saturating_sub(started.elapsed());
        if !remaining.is_zero() {
            let _ = Self::wait_for_core_release(cfg, remaining);
        }
        self.ownership = CoreOwnership::Offline {
            reason: "正在重启 Core".to_string(),
        };
    }

    /// 非阻塞探测受托管 Core 是否以约定退出码 `75`（`/api/system/restart-core` 在 `AGENT_SOUL_SUPERVISED=1` 下）请求拉起。
    pub fn poll_supervised_restart_exit(&mut self) -> bool {
        let exited_75 = match self.child.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(Some(status)) if status.code() == Some(75)),
            None => false,
        };
        if exited_75 {
            self.child = None;
            #[cfg(windows)]
            {
                if let Some(job) = self.job.take() {
                    let _ = job.clear_kill_on_close();
                    drop(job);
                }
            }
            self.ownership = CoreOwnership::Offline {
                reason: "Core 请求托管重启 (exit 75)".to_string(),
            };
        }
        exited_75
    }
}

impl Drop for CoreLifecycle {
    fn drop(&mut self) {
        if self.stop_on_exit {
            self.shutdown_if_managed();
        } else {
            let _ = self.detach_on_exit();
        }
    }
}

pub fn find_core_entry(app_root: &Path) -> Option<PathBuf> {
    let code_dir = resolve_code_dir(app_root);
    let cands = [
        code_dir.join("src").join("index.mjs"),
        app_root.join("src").join("index.mjs"),
    ];
    for c in cands {
        if c.is_file() {
            return Some(c);
        }
    }
    None
}

pub fn find_node_binary(app_root: &Path) -> Option<PathBuf> {
    if let Ok(node_env) = env::var("AGENT_SOUL_NODE") {
        let p = PathBuf::from(node_env.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    let code_dir = resolve_code_dir(app_root);
    let local_cands = [
        app_root.join("runtime").join("node.exe"),
        code_dir.join("runtime").join("node.exe"),
        app_root.join("node.exe"),
    ];
    for c in local_cands {
        if c.is_file() {
            return Some(c);
        }
    }
    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            let exe = dir.join("node.exe");
            if exe.is_file() {
                return Some(exe);
            }
            let plain = dir.join("node");
            if plain.is_file() {
                return Some(plain);
            }
        }
    }
    None
}

fn has_non_empty_env(key: &str) -> bool {
    env::var(key)
        .ok()
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
}

/// 零硬编码探测 OneBot WS Token：
/// 仅当同时满足以下条件时才在内存中短时执行辅助脚本并回传 token：
/// 1. 当前进程存在非空环境变量 `SNOW_CFG`；
/// 2. `root/tools/read-onebot-token.mjs`（或 `app/<ver>/tools/read-onebot-token.mjs`）存在；
/// 3. `root/runtime/node.exe`（或 `app/<ver>/runtime/node.exe`）存在。
/// 全程不打印、不落盘、不硬编码任何本机目录或账号信息。
pub(crate) fn probe_onebot_ws_token(app_root: &Path) -> Option<String> {
    let snow_cfg = env::var(SNOW_CFG_ENV).ok()?;
    let snow_cfg = snow_cfg.trim();
    if snow_cfg.is_empty() {
        return None;
    }
    let code_dir = resolve_code_dir(app_root);
    let script = [
        app_root.join("tools").join("read-onebot-token.mjs"),
        code_dir.join("tools").join("read-onebot-token.mjs"),
    ]
    .into_iter()
    .find(|p| p.is_file())?;

    let runtime_node = [
        app_root.join("runtime").join("node.exe"),
        code_dir.join("runtime").join("node.exe"),
    ]
    .into_iter()
    .find(|p| p.is_file())?;

    run_onebot_token_probe(
        &runtime_node,
        &script,
        snow_cfg,
        Duration::from_millis(2500),
    )
}

fn run_onebot_token_probe(
    node_bin: &Path,
    script: &Path,
    snow_cfg: &str,
    timeout: Duration,
) -> Option<String> {
    let mut cmd = Command::new(node_bin);
    cmd.arg(script)
        .arg(snow_cfg)
        .env(SNOW_CFG_ENV, snow_cfg)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd.spawn().ok()?;
    let mut stdout_pipe = child.stdout.take()?;

    // 限制读取上限（4 KB），避免异常脚本输出占满内存
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::with_capacity(256);
        let mut limited = (&mut stdout_pipe).take(4096);
        let _ = limited.read_to_end(&mut buf);
        buf
    });

    let deadline = Instant::now() + timeout;
    let exited_ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };

    let bytes = reader.join().ok()?;
    if !exited_ok {
        return None;
    }
    let raw = String::from_utf8(bytes).ok()?;
    parse_onebot_token_stdout(&raw)
}

fn parse_onebot_token_stdout(raw: &str) -> Option<String> {
    for line in raw.lines() {
        let trimmed = line.trim().trim_start_matches('\u{feff}').trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.len() > 512 || trimmed.chars().any(|c| c.is_control()) {
            return None;
        }
        return Some(trimmed.to_string());
    }
    None
}

#[cfg(windows)]
struct WindowsJobObject {
    handle: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl WindowsJobObject {
    fn create_kill_on_close() -> Result<Self, u32> {
        use std::mem::size_of;
        use std::ptr;
        use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };

        unsafe {
            let handle = CreateJobObjectW(ptr::null(), ptr::null());
            if handle.is_null() {
                return Err(GetLastError());
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 {
                let err = GetLastError();
                CloseHandle(handle);
                return Err(err);
            }
            Ok(Self { handle })
        }
    }

    fn assign_process(&self, process_handle: *mut std::ffi::c_void) -> bool {
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
        unsafe { AssignProcessToJobObject(self.handle, process_handle) != 0 }
    }

    fn clear_kill_on_close(&self) -> bool {
        use std::mem::size_of;
        use windows_sys::Win32::System::JobObjects::{
            JobObjectExtendedLimitInformation, SetInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        };
        unsafe {
            if self.handle.is_null() {
                return true;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = 0;
            SetInformationJobObject(
                self.handle,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            ) != 0
        }
    }

    #[cfg(test)]
    fn query_limit_flags(&self) -> Option<u32> {
        use std::mem::size_of;
        use std::ptr;
        use windows_sys::Win32::System::JobObjects::{
            JobObjectExtendedLimitInformation, QueryInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        };
        unsafe {
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            let ok = QueryInformationJobObject(
                self.handle,
                JobObjectExtendedLimitInformation,
                (&mut info as *mut JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ptr::null_mut(),
            );
            if ok != 0 {
                Some(info.BasicLimitInformation.LimitFlags)
            } else {
                None
            }
        }
    }
}

#[cfg(windows)]
impl Drop for WindowsJobObject {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        unsafe {
            if !self.handle.is_null() {
                CloseHandle(self.handle);
            }
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn hidden_window_wakes_for_terminal_tray_action() {
        assert!(tray_action_wakes_main_window(TrayAction::ExitApp));
        assert!(!tray_action_wakes_main_window(TrayAction::CycleTheme));
    }
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::JobObjects::JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, TerminateProcess, WaitForSingleObject,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    };

    #[test]
    fn low_power_restore_snapshot_fields_are_optional_for_legacy_preferences() {
        let legacy: LowPowerLitePrefs = serde_json::from_value(serde_json::json!({
            "enabled": true,
            "userExplicit": true,
            "restoreTheme": "P3rReload"
        }))
        .expect("legacy low power preferences remain readable");
        assert!(legacy.restore_overrides.is_none());
        assert!(legacy.restore_shell_mode.is_none());

        let intent = PendingCoreThemeIntent {
            request_id: 9,
            active_theme_id: "p3r-reload".to_string(),
            overrides: crate::models::ThemeOverridesRemoteDto::default(),
        };
        let encoded = serde_json::to_value(&intent).expect("serialize pending local intent");
        let decoded: PendingCoreThemeIntent =
            serde_json::from_value(encoded).expect("deserialize pending local intent");
        assert_eq!(decoded.request_id, 9);
        assert_eq!(decoded.active_theme_id, "p3r-reload");
    }

    #[test]
    fn job_object_can_clear_kill_on_close_flag() {
        let job = WindowsJobObject::create_kill_on_close().expect("create job object");
        let before = job.query_limit_flags().expect("query initial flags");
        assert_ne!(
            before & JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            0,
            "newly created job object must have JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE enabled"
        );
        assert!(
            job.clear_kill_on_close(),
            "clearing JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE must succeed when stop_on_exit=false"
        );
        let after = job.query_limit_flags().expect("query cleared flags");
        assert_eq!(
            after & JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            0,
            "JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE must be cleared to 0 before closing job handle"
        );
    }

    #[test]
    fn detach_on_exit_preserves_child_when_stop_on_exit_false() {
        // 启动一个轻量级无窗口子进程并挂入 JobObject，模拟托管拉起的 Core
        let child = Command::new("ping")
            .args(["-n", "6", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .expect("spawn helper ping process");
        let pid = child.id();

        let job = WindowsJobObject::create_kill_on_close().expect("create job object");
        let assigned = job.assign_process(child.as_raw_handle());
        assert!(assigned, "assign child process to JobObject");

        // 打开独立进程句柄用于检测存活与测试结束后清理
        let probe_handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
                0,
                pid,
            )
        };
        assert!(!probe_handle.is_null(), "OpenProcess on spawned child");

        let mut lifecycle = CoreLifecycle {
            ownership: CoreOwnership::SpawnedByDesktop {
                pid,
                job_attached: true,
            },
            stop_on_exit: false,
            child: Some(child),
            job: Some(job),
        };

        // 用户取消勾选「关窗停 Core」后退出：清除 KILL_ON_JOB_CLOSE 并释放 Job 句柄
        assert!(lifecycle.detach_on_exit());
        assert_eq!(
            lifecycle.ownership,
            CoreOwnership::SpawnedByDesktop {
                pid,
                job_attached: false,
            }
        );
        drop(lifecycle);

        // 等待短暂时间确认 Windows 没有因关闭 Job 句柄而强杀子进程
        std::thread::sleep(std::time::Duration::from_millis(150));
        let mut exit_code: u32 = 0;
        let ok = unsafe { GetExitCodeProcess(probe_handle, &mut exit_code) };

        // 无论断言成败，先立刻清理测试子进程，保证零残留
        unsafe {
            TerminateProcess(probe_handle, 0);
            WaitForSingleObject(probe_handle, 2000);
            CloseHandle(probe_handle);
        }

        assert_ne!(ok, 0, "GetExitCodeProcess must succeed");
        assert_eq!(
            exit_code, STILL_ACTIVE as u32,
            "child process must remain alive after JobObject handle closes when stop_on_exit=false"
        );
    }

    #[test]
    fn single_instance_guard_acquires_first_and_detects_duplicate_in_same_process() {
        let mutex_name = format!(
            "Local\\AgentSoulNative.SingleInstance.Test.{}.dup",
            std::process::id()
        );

        let first = SingleInstanceGuard::acquire_with_options(&mutex_name, false, None, false);
        let guard = match first {
            SingleInstanceOutcome::Acquired(g) => {
                assert!(
                    !g.is_bypassed(),
                    "first acquire without bypass flags must hold real Win32 mutex"
                );
                g
            }
            SingleInstanceOutcome::AlreadyRunning { .. } => {
                panic!("first acquire on unique mutex name must succeed");
            }
        };

        // 同进程内持锁期间再次获取：Win32 CreateMutexW 命中 ERROR_ALREADY_EXISTS
        let second = SingleInstanceGuard::acquire_with_options(&mutex_name, false, None, false);
        assert!(
            matches!(
                second,
                SingleInstanceOutcome::AlreadyRunning {
                    focused_existing: false
                }
            ),
            "second acquire while guard is alive must report AlreadyRunning"
        );

        // 释放首个守卫后，应可重新正常获取互斥量
        drop(guard);
        let third = SingleInstanceGuard::acquire_with_options(&mutex_name, false, None, false);
        assert!(
            matches!(third, SingleInstanceOutcome::Acquired(ref g) if !g.is_bypassed()),
            "acquire after dropping first guard must succeed again"
        );
    }

    #[test]
    fn single_instance_guard_allows_env_bypass_and_self_check() {
        let mutex_name = format!(
            "Local\\AgentSoulNative.SingleInstance.Test.{}.bypass",
            std::process::id()
        );

        let holder = SingleInstanceGuard::acquire_with_options(&mutex_name, false, None, false);
        let _guard = match holder {
            SingleInstanceOutcome::Acquired(g) => g,
            SingleInstanceOutcome::AlreadyRunning { .. } => {
                panic!("holder acquire on unique mutex name must succeed");
            }
        };

        // 环境变量 AGENT_SOUL_NO_SINGLE_INSTANCE=1 放行
        let env_bypass =
            SingleInstanceGuard::acquire_with_options(&mutex_name, false, Some("1"), false);
        assert!(
            matches!(env_bypass, SingleInstanceOutcome::Acquired(ref g) if g.is_bypassed()),
            "AGENT_SOUL_NO_SINGLE_INSTANCE=1 must bypass single-instance lock"
        );

        // --self-check 放行
        let self_check_bypass =
            SingleInstanceGuard::acquire_with_options(&mutex_name, true, None, false);
        assert!(
            matches!(self_check_bypass, SingleInstanceOutcome::Acquired(ref g) if g.is_bypassed()),
            "--self-check must bypass single-instance lock"
        );

        // 窗口标题匹配优先级断言：优先命中原生窗口，排除安装向导
        assert_eq!(
            window_title_match_priority("AgentSoul Native v1.5.1 · 原生 GPU 桌面端", true),
            Some(4)
        );
        assert_eq!(
            window_title_match_priority("AgentSoul Native v1.5.1", false),
            Some(3)
        );
        assert_eq!(window_title_match_priority("AgentSoul", true), Some(2));
        assert_eq!(
            window_title_match_priority("AgentSoul 1.5.1 安装向导", true),
            None
        );
        assert_eq!(window_title_match_priority("记事本", true), None);

        // OneBot token stdout 清洗逻辑验证
        assert_eq!(
            parse_onebot_token_stdout("\n  demo-token-val  \r\nsecond-line\n"),
            Some("demo-token-val".to_string())
        );
        assert_eq!(parse_onebot_token_stdout("   \r\n\t "), None);
    }

    #[test]
    fn desktop_theme_pref_roundtrip_and_disabled_services() {
        let tmp_dir =
            std::env::temp_dir().join(format!("as-desktop-pref-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp_dir);

        // 1. 缺失文件优雅回退产品默认主题 IonTide
        assert_eq!(load_desktop_theme_pref(&tmp_dir), ThemeId::IonTide);
        assert_eq!(load_desktop_theme_key_pref(&tmp_dir).as_str(), "agentsoul-ion");

        // 2. 保存全部 8 主题并逐一读回验证
        for theme in ThemeId::ALL {
            assert!(save_desktop_theme_pref(&tmp_dir, theme).is_ok());
            assert_eq!(load_desktop_theme_pref(&tmp_dir), theme);
        }

        let _ = fs::remove_dir_all(&tmp_dir);

        // 3. 验证生产级托盘右键菜单 13 项命令 ID 映射、UTF-16 NUL 结尾、零豆腐块与动态 Tooltip 去重
        assert_eq!(TRAY_MENU_ITEMS.len(), 14);
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_RECOVER_PET),
            Some(TrayAction::RecoverFloatingPet)
        );
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_FOCUS),
            Some(TrayAction::FocusMainWindow)
        );
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_HIDE),
            Some(TrayAction::HideToTray)
        );
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_FLOATING),
            Some(TrayAction::ToggleFloatingCompanion)
        );
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_WALLPAPER),
            Some(TrayAction::ToggleWallpaperMode)
        );
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_OPEN_CHAT),
            Some(TrayAction::OpenChat)
        );
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_OPEN_STAGE),
            Some(TrayAction::OpenStage)
        );
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_OPEN_AURABOT),
            Some(TrayAction::OpenAurabot)
        );
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_OPEN_THEME_CENTER),
            Some(TrayAction::OpenThemeCenter)
        );
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_THEME),
            Some(TrayAction::CycleTheme)
        );
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_CHECK_UPDATE),
            Some(TrayAction::CheckUpdate)
        );
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_RESTART_CORE),
            Some(TrayAction::RestartCore)
        );
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_RESTART),
            Some(TrayAction::RestartApp)
        );
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_EXIT),
            Some(TrayAction::ExitApp)
        );
        assert_eq!(tray_command_id_to_action(9999), None);
        let mut tray = SystemTrayIcon::disabled();
        assert!(tray.update_tooltip("AgentSoul v2.5.0 · 在线 (延迟 8ms)"));
        assert!(
            !tray.update_tooltip("AgentSoul v2.5.0 · 在线 (延迟 8ms)"),
            "identical tooltip text must be deduplicated without redundant Shell_NotifyIconW"
        );
        assert!(tray.update_tooltip("AgentSoul v2.5.0 · 后台待命"));
        for &(_, label, _) in TRAY_MENU_ITEMS {
            let wide = encode_utf16_nul(label);
            assert_eq!(wide.last(), Some(&0u16));
            assert!(crate::ui_kit::check_text_no_tofu_symbols(label));
        }

        // 3b. 验证重启参数构造保留端口与 --no-autostart，且剥离 --self-check
        let relaunch_cfg = LaunchConfig::parse_from(
            &[
                "AgentSoulNative.exe".to_string(),
                "--port".to_string(),
                "7390".to_string(),
                "--no-autostart".to_string(),
                "--self-check".to_string(),
            ],
            |_| None,
        )
        .expect("parse relaunch LaunchConfig");
        let relaunch_args = build_relaunch_args(&relaunch_cfg);
        assert_eq!(relaunch_args, vec!["--port", "7390", "--no-autostart"]);
        let mut relaunch_argv = vec!["AgentSoulNative.exe".to_string()];
        relaunch_argv.extend(relaunch_args);
        let parsed_relaunch =
            LaunchConfig::parse_from(&relaunch_argv, |_| None).expect("roundtrip relaunch args");
        assert_eq!(parsed_relaunch.port, 7390);
        assert!(!parsed_relaunch.auto_start_core);
        assert!(!parsed_relaunch.self_check);

        // 3c. 验证 skippedUpdateVersion 与 closeWindowBehavior 持久化且保留既有键
        let pref_tmp =
            std::env::temp_dir().join(format!("as-desktop-v25-prefs-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&pref_tmp);
        assert!(save_desktop_theme_pref(&pref_tmp, ThemeId::ObsidianPrism).is_ok());
        assert_eq!(load_skipped_update_version(&pref_tmp), None);
        assert!(save_skipped_update_version(&pref_tmp, Some("2.5.0")).is_ok());
        assert_eq!(
            load_skipped_update_version(&pref_tmp).as_deref(),
            Some("2.5.0")
        );
        assert_eq!(
            load_close_window_behavior(&pref_tmp),
            CloseWindowBehavior::Ask
        );
        assert!(save_close_window_behavior(&pref_tmp, CloseWindowBehavior::HideToTray).is_ok());
        assert_eq!(
            load_close_window_behavior(&pref_tmp),
            CloseWindowBehavior::HideToTray
        );
        assert_eq!(load_desktop_theme_pref(&pref_tmp), ThemeId::ObsidianPrism);
        assert!(save_skipped_update_version(&pref_tmp, None).is_ok());
        assert_eq!(load_skipped_update_version(&pref_tmp), None);
        let _ = fs::remove_dir_all(&pref_tmp);

        // 4. --self-check 模式安全跳过托盘与全局热键
        let hk = GlobalHotkeyService::start(true);
        assert!(!hk.is_registered());
        assert!(!hk.take_triggered());
        drop(hk);

        let tray = SystemTrayIcon::start(true);
        assert!(!tray.is_active());
        assert!(tray.drain_actions().is_empty());
        drop(tray);
    }

    #[test]
    fn desktop_theme_overrides_roundtrip_preserves_theme_key() {
        use crate::theme::{BackdropMode, MotionMode, SurfaceStyleOverride, ThemeOverrides};

        let tmp_root =
            std::env::temp_dir().join(format!("as-desktop-overrides-test-{}", std::process::id()));
        let data_dir = tmp_root.join("data");
        let _ = fs::remove_dir_all(&tmp_root);

        // 先写入主题偏好，确认后续写 themeOverrides 绝不覆盖 theme 键
        assert!(save_desktop_theme_pref(&data_dir, ThemeId::GeminiStarcat).is_ok());
        assert_eq!(
            load_desktop_theme_overrides_in_dir(&data_dir),
            ThemeOverrides::default()
        );

        let custom = ThemeOverrides {
            palette_theme_id: Some(ThemeId::SpatialAstralStudy),
            backdrop_mode: BackdropMode::Ambient,
            backdrop_opacity: 0.72,
            surface_style: Some(SurfaceStyleOverride::DoubleRim),
            glass_blur_px: Some(24),
            motion_mode: MotionMode::Reduced,
            font_scale: 1.12,
            sync_avatar_on_theme_change: false,
            ..Default::default()
        };
        assert!(save_desktop_theme_overrides_in_dir(&data_dir, &custom).is_ok());

        let loaded = load_desktop_theme_overrides_in_dir(&data_dir);
        assert_eq!(loaded, custom);
        assert_eq!(
            load_desktop_theme_pref(&data_dir),
            ThemeId::GeminiStarcat,
            "saving themeOverrides must preserve existing theme key"
        );

        // 当未设置 AGENT_SOUL_DATA 时，也一并校验 Option<&Path> 外层 API
        if std::env::var_os("AGENT_SOUL_DATA").is_none() {
            assert_eq!(load_desktop_theme_overrides(Some(&tmp_root)), custom);
            let updated = ThemeOverrides {
                backdrop_mode: BackdropMode::None,
                ..custom
            };
            assert!(save_desktop_theme_overrides(Some(&tmp_root), &updated).is_ok());
            assert_eq!(load_desktop_theme_overrides(Some(&tmp_root)), updated);
            assert_eq!(load_desktop_theme_pref(&data_dir), ThemeId::GeminiStarcat);
        }

        let _ = fs::remove_dir_all(&tmp_root);
    }

    #[test]
    fn low_power_lite_prefs_roundtrip_preserves_all_existing_desktop_prefs() {
        use crate::theme::{BackdropMode, MotionMode};

        let tmp_root =
            std::env::temp_dir().join(format!("as-desktop-lite-prefs-test-{}", std::process::id()));
        let data_dir = tmp_root.join("data");
        let _ = fs::remove_dir_all(&tmp_root);

        // 1. 空白首次启动：尚无 desktop-prefs.json
        assert!(!has_saved_desktop_prefs(&data_dir));
        assert!(load_low_power_lite_prefs(&data_dir).is_none());

        // 2. 老用户已有主题偏好与关闭偏好，但无 lowPowerLiteMode 字段
        assert!(save_desktop_theme_pref(&data_dir, ThemeId::P3rReload).is_ok());
        assert!(save_close_window_behavior(&data_dir, CloseWindowBehavior::HideToTray).is_ok());
        assert!(has_saved_desktop_prefs(&data_dir));
        assert!(load_low_power_lite_prefs(&data_dir).is_none());

        // 3. 保存极简低功耗偏好，验证无损往返且不破坏旧字段
        let prefs = LowPowerLitePrefs {
            enabled: true,
            user_explicit: true,
            restore_theme: Some(ThemeId::P3rReload),
            restore_theme_key: None,
            restore_overrides: None,
            restore_shell_mode: None,
            restore_ui_preset: None,
            restore_ui_preset_layout: None,
            restore_motion_mode: Some(MotionMode::Full),
            restore_backdrop_mode: Some(BackdropMode::Image),
        };
        assert!(save_low_power_lite_prefs(&data_dir, &prefs).is_ok());
        let loaded = load_low_power_lite_prefs(&data_dir).expect("lite prefs must load back");
        assert_eq!(loaded, prefs);
        assert_eq!(load_desktop_theme_pref(&data_dir), ThemeId::P3rReload);
        assert_eq!(
            load_close_window_behavior(&data_dir),
            CloseWindowBehavior::HideToTray
        );

        // 4. 关闭后再次持久化往返
        let prefs_off = LowPowerLitePrefs {
            enabled: false,
            user_explicit: true,
            restore_theme: Some(ThemeId::P3rReload),
            restore_theme_key: None,
            restore_overrides: None,
            restore_shell_mode: None,
            restore_ui_preset: None,
            restore_ui_preset_layout: None,
            restore_motion_mode: Some(MotionMode::Full),
            restore_backdrop_mode: Some(BackdropMode::Image),
        };
        assert!(save_low_power_lite_prefs(&data_dir, &prefs_off).is_ok());
        assert_eq!(load_low_power_lite_prefs(&data_dir), Some(prefs_off));

        let _ = fs::remove_dir_all(&tmp_root);
    }

    #[test]
    fn theater_centered_pref_roundtrip_preserves_other_keys() {
        let tmp_root = std::env::temp_dir().join(format!(
            "as-desktop-theater-pref-test-{}",
            std::process::id()
        ));
        let data_dir = tmp_root.join("data");
        let _ = fs::remove_dir_all(&tmp_root);

        // 默认缺失返回 false（铺满全宽）
        assert!(!load_theater_centered_pref(&data_dir));

        // 先写入主题偏好，再保存居中平衡偏好，验证互不覆盖
        assert!(save_desktop_theme_pref(&data_dir, ThemeId::P3rReload).is_ok());
        assert!(save_theater_centered_pref(&data_dir, true).is_ok());
        assert!(load_theater_centered_pref(&data_dir));
        assert_eq!(load_desktop_theme_pref(&data_dir), ThemeId::P3rReload);

        // 切回铺满全宽
        assert!(save_theater_centered_pref(&data_dir, false).is_ok());
        assert!(!load_theater_centered_pref(&data_dir));
        assert_eq!(load_desktop_theme_pref(&data_dir), ThemeId::P3rReload);

        let _ = fs::remove_dir_all(&tmp_root);
    }

    #[test]
    fn stop_core_on_exit_pref_roundtrip_preserves_theme() {
        let tmp_root =
            std::env::temp_dir().join(format!("as-stop-core-pref-test-{}", std::process::id()));
        let data_dir = tmp_root.join("data");
        let _ = fs::remove_dir_all(&tmp_root);
        assert!(load_stop_core_on_exit_pref(&data_dir));
        assert!(save_desktop_theme_pref(&data_dir, ThemeId::P3rReload).is_ok());
        assert!(save_stop_core_on_exit_pref(&data_dir, false).is_ok());
        assert!(!load_stop_core_on_exit_pref(&data_dir));
        assert_eq!(load_desktop_theme_pref(&data_dir), ThemeId::P3rReload);
        assert!(save_stop_core_on_exit_pref(&data_dir, true).is_ok());
        assert!(load_stop_core_on_exit_pref(&data_dir));
        assert_eq!(load_desktop_theme_pref(&data_dir), ThemeId::P3rReload);
        let _ = fs::remove_dir_all(&tmp_root);
    }

    #[test]
    fn ion_window_mode_pref_atomic_preserves_p3r_keys_and_rejects_corrupt_json() {
        let tmp_root = std::env::temp_dir().join(format!(
            "as-ion-mode-pref-test-{}",
            std::process::id()
        ));
        let data_dir = tmp_root.join("data");
        let _ = fs::remove_dir_all(&tmp_root);
        fs::create_dir_all(&data_dir).unwrap();

        let prefs_path = data_dir.join(DESKTOP_PREFS_FILENAME);
        fs::write(
            &prefs_path,
            r#"{"theme":"p3r-reload","p3rCastId":"aigis","p3rWallpaperSlug":"aigis-dawn-4k"}"#,
        )
        .unwrap();

        assert!(save_desktop_ion_window_mode_pref(
            &data_dir,
            crate::ion::IonWindowMode::Focus
        )
        .is_ok());

        let saved_raw = fs::read_to_string(&prefs_path).unwrap();
        let saved_val: serde_json::Value = serde_json::from_str(&saved_raw).unwrap();
        assert_eq!(saved_val["theme"], "p3r-reload");
        assert_eq!(saved_val["p3rCastId"], "aigis");
        assert_eq!(saved_val["p3rWallpaperSlug"], "aigis-dawn-4k");
        assert_eq!(
            crate::config::decode_desktop_prefs(&saved_raw).ion_window_mode,
            crate::ion::IonWindowMode::Focus
        );

        // 既有文件 JSON 损坏时必须拒写，绝不静默清空旧文件
        fs::write(&prefs_path, "{corrupt-json").unwrap();
        assert!(save_desktop_ion_window_mode_pref(
            &data_dir,
            crate::ion::IonWindowMode::Home
        )
        .is_err());
        assert_eq!(fs::read_to_string(&prefs_path).unwrap(), "{corrupt-json");

        let _ = fs::remove_dir_all(&tmp_root);
    }

    #[test]
    fn stop_for_restart_ignores_stop_on_exit_and_waits_for_port_and_lock_release() {
        let tmp_root = std::env::temp_dir().join(format!(
            "as-stop-for-restart-test-{}",
            std::process::id()
        ));
        let data_dir = tmp_root.join("data");
        let _ = fs::remove_dir_all(&tmp_root);
        fs::create_dir_all(&data_dir).unwrap();

        let lock_path = data_dir.join("core.lock");
        fs::write(&lock_path, r#"{"pid":999999}"#).unwrap();

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let lock_for_thread = lock_path.clone();
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(140));
            drop(listener);
            let _ = fs::remove_file(&lock_for_thread);
        });

        let cfg = LaunchConfig {
            port,
            base_url: format!("http://127.0.0.1:{port}"),
            token: None,
            self_check: false,
            auto_start_core: false,
            app_root: Some(tmp_root.clone()),
        };
        let mut lc = CoreLifecycle::attached_existing();
        lc.stop_on_exit = false; // 明确验证 stop_on_exit=false 时重启仍等待释放

        let t0 = Instant::now();
        lc.stop_for_restart(&cfg);
        let elapsed = t0.elapsed();
        releaser.join().unwrap();

        assert!(
            elapsed >= Duration::from_millis(100),
            "stop_for_restart must wait until port & core.lock are released (got {:?})",
            elapsed
        );
        assert!(
            elapsed < Duration::from_secs(2),
            "stop_for_restart should return promptly once released (got {:?})",
            elapsed
        );
        assert!(!lock_path.exists());
        let _ = fs::remove_dir_all(&tmp_root);
    }
}

#[cfg(test)]
mod appearance_roundtrip {
    use super::*;
    use crate::ui_preset::UiPreset::*;
    use serde_json::json;

    #[test]
    fn layout_switch_preserves_legacy_preferences_and_independent_profiles() {
        let dir = std::env::temp_dir().join(format!("ags-layout-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&dir).unwrap();
        let p = dir.join(DESKTOP_PREFS_FILENAME);
        fs::write(&p, r#"{"customField":3,"uiPreset":"astral-island","shellMode":"tide-arc","uiPresetLayout":{"homeArc":true}}"#).unwrap();
        save_layout_prefs(&dir, Classic, &json!({"homeArc":false}), IonStarTide).unwrap();
        let prefs = load_layout_prefs(&dir);
        assert_eq!(prefs.preset.as_deref(),Some("classic"));
        assert_eq!(prefs.last_workspace,Some(IonStarTide));
        assert_eq!(saved_preset_layout(&dir,IonStarTide).unwrap()["homeArc"], true);
        save_layout_prefs(&dir, TideArc, &json!({"sidebarStyle":"coastal"}), IonStarTide).unwrap();
        assert_eq!(load_layout_prefs(&dir).last_workspace,Some(TideArc));
        assert_eq!(saved_preset_layout(&dir,Classic).unwrap()["homeArc"], false);
        let content: serde_json::Value=serde_json::from_str(&fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(content["customField"],3);
        use crate::app_background::Wallpaper;
        save_wallpaper(&dir,Classic,&Wallpaper::Plain).unwrap();
        save_wallpaper(&dir,TideArc,&Wallpaper::P3r("gpt_s2".into())).unwrap();
        let walls=load_wallpapers(&dir);
        assert_eq!(walls.len(),2);
        assert_eq!(walls["classic"],Wallpaper::Plain);
        assert_eq!(walls["tide-arc"],Wallpaper::P3r("gpt_s2".into()));
        let mut after:serde_json::Value=serde_json::from_str(&fs::read_to_string(&p).unwrap()).unwrap();
        after.as_object_mut().unwrap().remove("uiWallpapers");
        assert_eq!(content,after,"no other preference may change");
        fs::write(&p, "{broken").unwrap();
        assert!(save_wallpaper(&dir,Classic,&Wallpaper::Follow).is_err());
        assert!(save_layout_prefs(&dir, IonStarTide, &json!({}), IonStarTide).is_err());
        assert_eq!(fs::read_to_string(&p).unwrap(),"{broken");
        fs::remove_file(p).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
