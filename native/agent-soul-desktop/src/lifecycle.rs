use crate::config::{load_embedded_app_icon, resolve_code_dir, LaunchConfig};
use crate::theme::ThemeId;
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

/// Windows 主工作台单实例命名互斥量（用户会话隔离 `Local\`，避免误拦其他会话）。
#[allow(dead_code)]
pub const SINGLE_INSTANCE_MUTEX_NAME: &str = "Local\\AgentSoulNative.SingleInstance";

/// Windows 独立桌宠单实例命名互斥量（与主工作台隔离，支持主窗关闭后桌宠独立常驻）。
#[allow(dead_code)]
pub const PET_INSTANCE_MUTEX_NAME: &str = "Local\\AgentSoulNative.PetInstance";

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
        Self::acquire_for_mode(self_check, false)
    }

    /// 按运行形态获取独立单实例锁：主工作台与 `--pet` 独立桌宠互不阻塞。
    #[allow(dead_code)]
    pub fn acquire_for_mode(self_check: bool, pet_mode: bool) -> SingleInstanceOutcome {
        let env_val = env::var(NO_SINGLE_INSTANCE_ENV).ok();
        let mutex_name = if pet_mode {
            PET_INSTANCE_MUTEX_NAME
        } else {
            SINGLE_INSTANCE_MUTEX_NAME
        };
        Self::acquire_with_options(mutex_name, self_check, env_val.as_deref(), true)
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
            use windows_sys::Win32::Foundation::{
                CloseHandle, GetLastError, ERROR_ALREADY_EXISTS,
            };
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
                        if mutex_name == PET_INSTANCE_MUTEX_NAME {
                            focus_existing_pet_window()
                        } else {
                            focus_existing_native_window()
                        }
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

/// 窗口标题匹配优先级：优先命中 `AgentSoul Native`，次选 `AgentSoul`（排除安装器/卸载窗与桌宠子窗）。
fn window_title_match_priority(title: &str, visible: bool) -> Option<u8> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("安装向导")
        || trimmed.contains("安装器")
        || trimmed.contains("卸载")
        || trimmed.contains("桌宠陪伴设定")
    {
        return None;
    }
    if trimmed.contains("AgentSoul Pet") || trimmed.starts_with("AgentSoulPet::") {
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

/// 进程名 + 窗口标题双重校验：仅匹配 `AgentSoulNative.exe` 进程的主工作台顶层窗，
/// 彻底杜绝把记事本/资源管理器/浏览器中含 `AgentSoul` 字样的窗口误当成主窗。
pub(crate) fn is_main_window_process_and_title(
    exe_basename: &str,
    title: &str,
    visible: bool,
) -> Option<u8> {
    let base = exe_basename
        .trim()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if base != "agentsoulnative.exe" {
        return None;
    }
    window_title_match_priority(title, visible)
}

#[cfg(windows)]
fn query_process_image_basename(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    if pid == 0 {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) != 0;
        let _ = CloseHandle(handle);
        if !ok || len == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        let base = full
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(&full)
            .to_string();
        Some(base)
    }
}

/// 通过 Win32 `EnumWindows` 寻找已有 `AgentSoulNative.exe` 主工作台顶层窗口，
/// 最小化时执行 `SW_RESTORE`，已展开时执行 `SW_SHOW` + `BringWindowToTop` + `SetForegroundWindow` 唤起至前台。
#[cfg(windows)]
#[allow(dead_code)]
pub fn focus_existing_native_window() -> bool {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, BringWindowToTop, EnumWindows, GetWindowTextLengthW,
        GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow,
        ShowWindow, SW_RESTORE, SW_SHOW,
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
        let Some(exe_name) = query_process_image_basename(pid) else {
            return 1;
        };
        if let Some(priority) = is_main_window_process_and_title(&exe_name, &title, visible) {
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
        if IsIconic(state.best_hwnd) != 0 {
            let _ = ShowWindow(state.best_hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(state.best_hwnd, SW_SHOW);
        }
        let _ = BringWindowToTop(state.best_hwnd);
        let _ = SetForegroundWindow(state.best_hwnd);
        true
    }
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub fn focus_existing_native_window() -> bool {
    false
}

/// 唤起已运行的独立桌宠窗口（标题包含 `AgentSoul Pet`）。
#[cfg(windows)]
#[allow(dead_code)]
pub fn focus_existing_pet_window() -> bool {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, EnumWindows, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    struct PetSearch {
        self_pid: u32,
        hwnd: HWND,
        pid: u32,
    }

    unsafe extern "system" fn enum_pet(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let st = &mut *(lparam as *mut PetSearch);
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 || pid == st.self_pid {
            return 1;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if n <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..n as usize]);
        if title.contains("AgentSoul Pet") && !title.contains("AgentSoul Pet Wing") {
            st.hwnd = hwnd;
            st.pid = pid;
            return 0;
        }
        1
    }

    let mut st = PetSearch {
        self_pid: std::process::id(),
        hwnd: std::ptr::null_mut(),
        pid: 0,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_pet), (&mut st as *mut PetSearch) as LPARAM);
        if st.hwnd.is_null() {
            return false;
        }
        if st.pid != 0 {
            let _ = AllowSetForegroundWindow(st.pid);
        }
        let _ = ShowWindow(st.hwnd, SW_RESTORE);
        SetForegroundWindow(st.hwnd) != 0
    }
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub fn focus_existing_pet_window() -> bool {
    false
}

/// 跨进程拉起同二进制另一形态（主窗 → `--pet` 独立桌宠，或桌宠 → 主工作台）；
/// 若对端已在运行，其单实例互斥锁会自动把已有窗口唤起至前台。
pub fn spawn_sibling_mode(launch_pet: bool, cfg: &LaunchConfig) -> Result<(), String> {
    spawn_sibling_mode_with_session(launch_pet, cfg, None)
}

/// 跨进程拉起同二进制另一形态，并可选附带 `--session <sid>` 以便主工作台直达对应会话（如陪伴会话或后台委派满血会话）。
/// 若目标形态（主工作台或独立桌宠）已经打开，直接把已有窗口唤起至前台，绝不重复起新进程。
pub fn spawn_sibling_mode_with_session(
    launch_pet: bool,
    cfg: &LaunchConfig,
    focus_session_id: Option<&str>,
) -> Result<(), String> {
    if launch_pet {
        if focus_existing_pet_window() {
            return Ok(());
        }
    } else if focus_existing_native_window() {
        return Ok(());
    }

    let exe = env::current_exe().map_err(|e| format!("定位当前程序失败: {e}"))?;
    let mut cmd = Command::new(exe);
    // 绝不把开发脚本中可能存在的 AGENT_SOUL_NO_SINGLE_INSTANCE=1 透传给新主窗，防止重复多开
    cmd.env_remove(NO_SINGLE_INSTANCE_ENV);
    if launch_pet {
        cmd.arg("--pet");
    }
    cmd.arg("--port").arg(cfg.port.to_string());
    if !launch_pet {
        if let Some(sid) = focus_session_id.map(str::trim).filter(|s| !s.is_empty()) {
            cmd.arg("--session").arg(sid);
        }
    }
    if !cfg.auto_start_core {
        cmd.arg("--no-autostart");
    }
    if let Some(tok) = cfg.token.as_deref().filter(|s| !s.trim().is_empty()) {
        cmd.env("AGENT_SOUL_TOKEN", tok);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("拉起对端进程失败: {e}"))
}

/// Phase 0 同进程多视口 WGL 异常回退环境变量开关：
/// 设为 `1` / `true` 时请求启用独立子进程实心侧翼回退线（须配合 `PET_SIBLING_WING_ENTRY_READY == true` 生效）。
pub const PET_SIBLING_WING_ENV: &str = "AGENT_SOUL_PET_SIBLING_WING";

/// 独立子进程 `--pet-wing` 实心侧翼入口就绪标志：
/// Phase 1 已在 `config.rs` / `pet_app.rs` / `main.rs` 完整打通 `--pet-wing` 轻量独立非透明实心侧翼路由，
/// 复用与主窗/`--pet` 相同的 Core HTTP API 与 Token，绝不误拉起 1360x860 主工作台。
pub const PET_SIBLING_WING_ENTRY_READY: bool = true;

pub fn is_pet_sibling_wing_forced() -> bool {
    let val = env::var(PET_SIBLING_WING_ENV).ok();
    is_single_instance_bypass_enabled(val.as_deref())
}

/// 构造 WGL 异常回退线独立侧翼子进程的启动参数（纯函数便于无头单测）。
#[allow(dead_code)]
pub fn build_pet_sibling_wing_args(
    cfg: &LaunchConfig,
    session_id: Option<&str>,
    anchor_pos: Option<[i32; 2]>,
) -> Vec<String> {
    let mut args = vec![
        "--pet-wing".to_string(),
        "--port".to_string(),
        cfg.port.to_string(),
    ];
    if !cfg.auto_start_core {
        args.push("--no-autostart".to_string());
    }
    if let Some(sid) = session_id.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--session".to_string());
        args.push(sid.to_string());
    }
    if let Some([x, y]) = anchor_pos {
        args.push("--anchor".to_string());
        args.push(format!("{x},{y}"));
    }
    args
}

/// WGL 多视口运行期异常回退接口：以独立子进程拉起实心侧翼窗（复用 `spawn_sibling_mode` 同二进制架构，
/// 并通过 `AGENT_SOUL_NO_SINGLE_INSTANCE=1` 避免与当前 `--pet` 单实例锁冲突）。
/// 当 `PET_SIBLING_WING_ENTRY_READY == false` 时硬拦截并返回明确错误，绝不误拉起完整主工作台。
#[allow(dead_code)]
pub fn spawn_pet_sibling_wing(
    cfg: &LaunchConfig,
    session_id: Option<&str>,
    anchor_pos: Option<[i32; 2]>,
) -> Result<(), String> {
    if !PET_SIBLING_WING_ENTRY_READY {
        return Err("独立侧翼子进程入口 (--pet-wing) 尚未在 Phase 0 启用，继续使用同进程实心侧翼".to_string());
    }
    let exe = env::current_exe().map_err(|e| format!("定位当前程序失败: {e}"))?;
    let args = build_pet_sibling_wing_args(cfg, session_id, anchor_pos);
    let mut cmd = Command::new(exe);
    cmd.args(args);
    cmd.env(NO_SINGLE_INSTANCE_ENV, "1");
    if let Some(tok) = cfg.token.as_deref().filter(|s| !s.trim().is_empty()) {
        cmd.env("AGENT_SOUL_TOKEN", tok);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("拉起独立侧翼回退子进程失败: {e}"))
}

/// 构造「重启 AgentSoul」子进程的启动参数（纯函数便于无头单测）：
/// 保留端口、`--no-autostart`、`--pet` 等运行参数，绝不透传 `--self-check` 或命令行 token。
pub fn build_relaunch_args(cfg: &LaunchConfig) -> Vec<String> {
    let mut args = vec!["--port".to_string(), cfg.port.to_string()];
    if !cfg.auto_start_core {
        args.push("--no-autostart".to_string());
    }
    if cfg.pet_mode {
        args.push("--pet".to_string());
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
        let priority = if title.contains("AgentSoul Pet") {
            Some(if visible { 5 } else { 4 })
        } else {
            window_title_match_priority(&title, visible)
        };
        if let Some(priority) = priority {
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
        let _ = EnumWindows(Some(enum_self_proc), (&mut state as *mut SelfWindowSearch) as LPARAM);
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

/// 读取用户持久化主题偏好（`desktop-prefs.json`），文件不存在或解析失败优雅回退默认主题，绝不 panic。
pub fn load_desktop_theme_pref(data_dir: &Path) -> ThemeId {
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);
    let Ok(raw) = fs::read_to_string(&path) else {
        return ThemeId::YanqingObsidian;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return ThemeId::YanqingObsidian;
    };
    val.get("theme")
        .and_then(|v| v.as_str())
        .map(ThemeId::from_str_id)
        .unwrap_or(ThemeId::YanqingObsidian)
}

/// 保存用户主题偏好到 `desktop-prefs.json`（保留其余既有字段，只读目录或写入失败返回 `Err` 绝不崩）。
pub fn save_desktop_theme_pref(data_dir: &Path, theme: ThemeId) -> Result<(), String> {
    if !data_dir.exists() {
        fs::create_dir_all(data_dir).map_err(|e| format!("创建偏好目录失败: {e}"))?;
    }
    let path = data_dir.join(DESKTOP_PREFS_FILENAME);
    let mut obj = fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();

    obj.insert(
        "theme".to_string(),
        serde_json::Value::String(theme.as_str().to_string()),
    );
    let bytes = serde_json::to_vec_pretty(&serde_json::Value::Object(obj))
        .map_err(|e| format!("序列化主题偏好失败: {e}"))?;
    let tmp_path = data_dir.join(format!("{DESKTOP_PREFS_FILENAME}.tmp"));
    fs::write(&tmp_path, &bytes).map_err(|e| format!("写入临时偏好文件失败: {e}"))?;
    if fs::rename(&tmp_path, &path).is_err() {
        // Windows 若目标已存在某些 FS 上 rename 失败，安全回退直接覆盖写
        let _ = fs::remove_file(&tmp_path);
        fs::write(&path, &bytes).map_err(|e| format!("覆盖写入偏好文件失败: {e}"))?;
    }
    Ok(())
}

// ═════════════════════════════════════════════════════════════════════════════
// 独立常驻桌宠偏好持久化 (pet-prefs.json)
// ═════════════════════════════════════════════════════════════════════════════

const PET_PREFS_FILENAME: &str = "pet-prefs.json";

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PetPrefs {
    #[serde(default)]
    pub pos: Option<[f32; 2]>,
    #[serde(default = "default_pet_scale")]
    pub scale: f32,
    #[serde(default = "default_pet_idle_opacity")]
    pub idle_opacity: f32,
    #[serde(default = "default_pet_ghost_opacity")]
    pub ghost_opacity: f32,
    #[serde(default = "default_true")]
    pub auto_avoid_cursor: bool,
    #[serde(default)]
    pub hide_on_fullscreen: bool,
    #[serde(default)]
    pub session_id: Option<String>,
    /// Phase 1：双脑显式切换偏好（route_a / route_b）与路线 B 附身会话 ID
    #[serde(default)]
    pub brain_mode: Option<String>,
    #[serde(default)]
    pub bound_session_id: Option<String>,
    /// 桌宠独立主题偏好（与主界面 `desktop-prefs.json` 彻底隔离）
    #[serde(default)]
    pub theme: Option<String>,
    /// Phase 2：按键说话开关与本地音频参数
    #[serde(default = "default_true")]
    pub ptt_enabled: bool,
    #[serde(default = "default_ptt_hotkey")]
    pub ptt_hotkey: String,
    #[serde(default = "default_ptt_mode")]
    pub ptt_mode: String,
    #[serde(default)]
    pub ptt_device: Option<String>,
    #[serde(default = "default_true")]
    pub ptt_auto_send: bool,
    #[serde(default = "default_ptt_vad_threshold")]
    pub ptt_vad_threshold: f32,
    #[serde(default = "default_ptt_mic_gain")]
    pub ptt_mic_gain: f32,
    /// Batch 1：全交互热键自定义（持久化字符串，空串表示未绑定）
    #[serde(default = "default_hotkey_toggle_input")]
    pub hotkey_toggle_input: String,
    #[serde(default = "default_hotkey_hold_interact")]
    pub hotkey_hold_interact: String,
    #[serde(default = "default_hotkey_cancel")]
    pub hotkey_cancel: String,
    #[serde(default)]
    pub hotkey_toggle_avoid: String,
    #[serde(default = "default_hotkey_capture_selection")]
    pub hotkey_capture_selection: String,
    #[serde(default = "default_hotkey_capture_screenshot")]
    pub hotkey_capture_screenshot: String,
    /// Batch 1：语音输出（复用 Soul 官方 /api/notify/tts，内核不支持时自动静默降级）
    #[serde(default = "default_true")]
    pub tts_enabled: bool,
    #[serde(default = "default_tts_volume")]
    pub tts_volume: u32,
    /// Phase 3：受控输出写回外部应用开关（默认严格关闭，必须由用户在桌宠设置中显式开启）
    #[serde(default)]
    pub writeback_enabled: bool,
    /// UI 精修：伴聊侧翼自定义逻辑宽度（dp，范围 320..=640）
    #[serde(default)]
    pub companion_wing_width: Option<f32>,
    /// UI 精修：专注模式会话窗自定义逻辑尺寸 `[width_dp, height_dp]`（范围 440..=920 x 360..=840）
    #[serde(default)]
    pub focus_wing_size: Option<[f32; 2]>,
    /// 专注模式自定义聊天背景图片路径（仅作用于专注对话窗，伴聊态保持纯磨砂极简）
    #[serde(default)]
    pub focus_bg_image: Option<String>,
    /// 专注模式自定义背景显影度（0.10..=0.90，默认 0.48）
    #[serde(default = "default_focus_bg_opacity")]
    pub focus_bg_opacity: f32,
    /// 专注模式自定义背景护眼暗化遮罩（0.15..=0.80，默认 0.46）
    #[serde(default = "default_focus_bg_dim")]
    pub focus_bg_dim: f32,
}

fn default_pet_scale() -> f32 {
    1.0
}
fn default_pet_idle_opacity() -> f32 {
    0.80
}
fn default_pet_ghost_opacity() -> f32 {
    0.22
}
fn default_true() -> bool {
    true
}
fn default_ptt_hotkey() -> String {
    "RightCtrl".to_string()
}
fn default_ptt_mode() -> String {
    "hold".to_string()
}
fn default_ptt_vad_threshold() -> f32 {
    0.006
}
fn default_ptt_mic_gain() -> f32 {
    1.0
}
fn default_hotkey_toggle_input() -> String {
    "Alt+Shift+Space".to_string()
}
fn default_hotkey_hold_interact() -> String {
    "Alt".to_string()
}
fn default_hotkey_cancel() -> String {
    "Esc".to_string()
}
fn default_hotkey_capture_selection() -> String {
    "Ctrl+Alt+C".to_string()
}
fn default_hotkey_capture_screenshot() -> String {
    "Ctrl+Alt+S".to_string()
}
fn default_tts_volume() -> u32 {
    75
}
fn default_focus_bg_opacity() -> f32 {
    0.48
}
fn default_focus_bg_dim() -> f32 {
    0.46
}

impl Default for PetPrefs {
    fn default() -> Self {
        Self {
            pos: None,
            scale: default_pet_scale(),
            idle_opacity: default_pet_idle_opacity(),
            ghost_opacity: default_pet_ghost_opacity(),
            auto_avoid_cursor: true,
            hide_on_fullscreen: false,
            session_id: None,
            brain_mode: None,
            bound_session_id: None,
            theme: None,
            ptt_enabled: true,
            ptt_hotkey: default_ptt_hotkey(),
            ptt_mode: default_ptt_mode(),
            ptt_device: None,
            ptt_auto_send: true,
            ptt_vad_threshold: default_ptt_vad_threshold(),
            ptt_mic_gain: default_ptt_mic_gain(),
            hotkey_toggle_input: default_hotkey_toggle_input(),
            hotkey_hold_interact: default_hotkey_hold_interact(),
            hotkey_cancel: default_hotkey_cancel(),
            hotkey_toggle_avoid: String::new(),
            hotkey_capture_selection: default_hotkey_capture_selection(),
            hotkey_capture_screenshot: default_hotkey_capture_screenshot(),
            tts_enabled: true,
            tts_volume: default_tts_volume(),
            writeback_enabled: false,
            companion_wing_width: None,
            focus_wing_size: None,
            focus_bg_image: None,
            focus_bg_opacity: default_focus_bg_opacity(),
            focus_bg_dim: default_focus_bg_dim(),
        }
    }
}

pub fn load_pet_prefs(data_dir: &Path) -> PetPrefs {
    let path = data_dir.join(PET_PREFS_FILENAME);
    let Ok(raw) = fs::read_to_string(&path) else {
        return PetPrefs::default();
    };
    serde_json::from_str::<PetPrefs>(&raw).unwrap_or_default()
}

pub fn save_pet_prefs(data_dir: &Path, prefs: &PetPrefs) -> Result<(), String> {
    if !data_dir.exists() {
        fs::create_dir_all(data_dir).map_err(|e| format!("创建桌宠偏好目录失败: {e}"))?;
    }
    let path = data_dir.join(PET_PREFS_FILENAME);
    let bytes =
        serde_json::to_vec_pretty(prefs).map_err(|e| format!("序列化桌宠偏好失败: {e}"))?;
    let tmp_path = data_dir.join(format!("{PET_PREFS_FILENAME}.tmp"));
    fs::write(&tmp_path, &bytes).map_err(|e| format!("写入桌宠临时偏好失败: {e}"))?;
    if fs::rename(&tmp_path, &path).is_err() {
        let _ = fs::remove_file(&tmp_path);
        fs::write(&path, &bytes).map_err(|e| format!("覆盖写入桌宠偏好失败: {e}"))?;
    }
    Ok(())
}

// ═════════════════════════════════════════════════════════════════════════════
// v2.0.0 Win32 全局热键服务 (GlobalHotkeyService: 主窗 Alt+Space / 桌宠 Alt+Shift+Space)
// ═════════════════════════════════════════════════════════════════════════════

const LINGXI_HOTKEY_ID: i32 = 0x4153; // "AS"
const PET_HOTKEY_ID: i32 = 0x4154; // "AT"
pub const PET_CAPTURE_SEL_HOTKEY_ID: i32 = 0x4155; // "AU"
pub const PET_CAPTURE_SCR_HOTKEY_ID: i32 = 0x4156; // "AV"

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
    /// 注册冲突时优雅降级为应用内热键，绝不 panic。
    #[allow(dead_code)]
    pub fn start(disabled: bool) -> Self {
        Self::start_for_mode(disabled, false)
    }

    /// 按运行形态注册全局热键：主窗注册 `Alt+Space`，独立桌宠注册 `Alt+Shift+Space`，互不冲突。
    pub fn start_for_mode(disabled: bool, pet_mode: bool) -> Self {
        #[cfg(windows)]
        {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
                MOD_ALT, MOD_NOREPEAT, MOD_SHIFT, VK_SPACE,
            };
            let mods = if pet_mode {
                MOD_ALT | MOD_SHIFT | MOD_NOREPEAT
            } else {
                MOD_ALT | MOD_NOREPEAT
            };
            Self::start_custom(disabled, pet_mode, mods, VK_SPACE as u32)
        }
        #[cfg(not(windows))]
        {
            let _ = (disabled, pet_mode);
            Self::disabled()
        }
    }

    /// 按自定义 Win32 `(fsModifiers, vk)` 注册系统全局热键（供桌宠改键热生效，无需重启）。
    pub fn start_custom(disabled: bool, pet_mode: bool, mods: u32, vk: u32) -> Self {
        let hotkey_id = if pet_mode {
            PET_HOTKEY_ID
        } else {
            LINGXI_HOTKEY_ID
        };
        Self::start_custom_with_id(disabled, pet_mode, hotkey_id, mods, vk)
    }

    /// 按显式 Win32 `hotkey_id` 注册系统全局热键，支持桌宠同时持有多个系统级快捷键（唤起打字 / 取选区 / 截屏）。
    pub fn start_custom_with_id(
        disabled: bool,
        pet_mode: bool,
        hotkey_id: i32,
        mods: u32,
        vk: u32,
    ) -> Self {
        if disabled || vk == 0 {
            return Self::disabled();
        }
        #[cfg(windows)]
        {
            use std::mem::zeroed;
            use std::ptr;
            use windows_sys::Win32::System::Threading::GetCurrentThreadId;
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
                RegisterHotKey, UnregisterHotKey,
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
                .name(if pet_mode {
                    "as-pet-hotkey".to_string()
                } else {
                    "as-global-hotkey".to_string()
                })
                .spawn(move || unsafe {
                    // 强制先创建线程消息队列，确保主线程立即 Drop 时 PostThreadMessageW 必达
                    let mut init_msg: MSG = zeroed();
                    let _ = PeekMessageW(&mut init_msg, ptr::null_mut(), 0, 0, PM_NOREMOVE);

                    let tid = GetCurrentThreadId();
                    let ok = RegisterHotKey(ptr::null_mut(), hotkey_id, mods, vk) != 0;
                    let _ = ready_tx.send((ok, tid));
                    if !ok {
                        return;
                    }

                    let mut msg: MSG = zeroed();
                    while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                        if msg.message == WM_HOTKEY && msg.wParam == hotkey_id as usize {
                            trig_clone.store(true, Ordering::SeqCst);
                            if pet_mode {
                                // 桌宠透明本体窗严格锁定 WS_EX_NOACTIVATE，此处仅授前台权限并唤醒 UI 线程聚焦实心输入侧翼
                                let _ = windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(
                                    std::process::id(),
                                );
                            } else {
                                let _ = focus_current_process_native_window();
                            }
                            if let Ok(guard) = ctx_clone.lock() {
                                if let Some(ctx) = guard.as_ref() {
                                    ctx.request_repaint();
                                }
                            }
                        }
                    }

                    let _ = UnregisterHotKey(ptr::null_mut(), hotkey_id);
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
            let _ = (pet_mode, hotkey_id, mods, vk);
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
#[cfg(windows)]
const PET_TRAY_ICON_UID: u32 = 2;
const TRAY_TOOLTIP_TEXT: &str = "AgentSoul v4 · Alt+Space 灵犀唤起";
const PET_TRAY_TOOLTIP_TEXT: &str = "AgentSoul 桌宠 · Alt+Shift+Space 唤起对话";

/// 系统托盘右键菜单命令（主窗与桌宠各自独立进程、独立菜单项）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayMenuCommand {
    Activate,
    OpenSettings,
    ToggleAvoid,
    OpenMain,
    OpenPet,
    Quit,
}

#[cfg(windows)]
const TRAY_CMD_ACTIVATE: usize = 1001;
#[cfg(windows)]
const TRAY_CMD_SETTINGS: usize = 1002;
#[cfg(windows)]
const TRAY_CMD_TOGGLE_AVOID: usize = 1003;
#[cfg(windows)]
const TRAY_CMD_OPEN_MAIN: usize = 1004;
#[cfg(windows)]
const TRAY_CMD_OPEN_PET: usize = 1005;
#[cfg(windows)]
const TRAY_CMD_QUIT: usize = 1006;

/// 原生系统托盘菜单动作（仅通过线程安全队列传递到主线程 `update()` 执行，绝不在 WndProc 中变更 egui 状态）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    FocusMainWindow,
    ToggleFloatingCompanion,
    CycleTheme,
    RestartApp,
    ExitApp,
}

pub const IDM_TRAY_FOCUS: u32 = 1001;
pub const IDM_TRAY_FLOATING: u32 = 1002;
pub const IDM_TRAY_THEME: u32 = 1003;
pub const IDM_TRAY_EXIT: u32 = 1004;
/// 使用 1007 避开 `TRAY_CMD_OPEN_PET (1005)` 与 `TRAY_CMD_QUIT (1006)` 命令 ID。
pub const IDM_TRAY_RESTART: u32 = 1007;

pub const TRAY_MENU_ITEMS: &[(u32, &str, TrayAction)] = &[
    (IDM_TRAY_FOCUS, "显示 / 聚焦主窗口", TrayAction::FocusMainWindow),
    (
        IDM_TRAY_FLOATING,
        "唤出 / 收起透明悬浮桌宠",
        TrayAction::ToggleFloatingCompanion,
    ),
    (IDM_TRAY_THEME, "切换视觉主题", TrayAction::CycleTheme),
    (IDM_TRAY_RESTART, "重启 AgentSoul", TrayAction::RestartApp),
    (IDM_TRAY_EXIT, "退出 AgentSoul", TrayAction::ExitApp),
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
static TRAY_IS_PET_MODE: AtomicBool = AtomicBool::new(false);
static TRAY_PENDING_CMD: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static TRAY_REPAINT_CTX: OnceLock<Mutex<Option<egui::Context>>> = OnceLock::new();
static TRAY_ACTION_QUEUE: OnceLock<Mutex<VecDeque<TrayAction>>> = OnceLock::new();

fn enqueue_tray_action(action: TrayAction) {
    let lock = TRAY_ACTION_QUEUE.get_or_init(|| Mutex::new(VecDeque::new()));
    if let Ok(mut queue) = lock.lock() {
        queue.push_back(action);
    }
    if action == TrayAction::FocusMainWindow {
        TRAY_ACTIVATE_FLAG.store(true, Ordering::SeqCst);
        let _ = focus_current_process_native_window();
    }
    if let Some(ctx_lock) = TRAY_REPAINT_CTX.get() {
        if let Ok(guard) = ctx_lock.lock() {
            if let Some(ctx) = guard.as_ref() {
                ctx.request_repaint();
            }
        }
    }
}

#[cfg(windows)]
fn notify_tray_repaint() {
    if let Some(lock) = TRAY_REPAINT_CTX.get() {
        if let Ok(guard) = lock.lock() {
            if let Some(ctx) = guard.as_ref() {
                ctx.request_repaint();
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
        TrackPopupMenu, HMENU, MF_SEPARATOR, MF_STRING, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
        TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_NULL,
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

    let is_pet = TRAY_IS_PET_MODE.load(Ordering::SeqCst);
    if is_pet {
        let lbl_chat = encode_utf16_nul("呼出 / 收起对话 (Alt+Shift+Space)");
        let lbl_set = encode_utf16_nul("桌宠陪伴设定");
        let lbl_avoid = encode_utf16_nul("切换鼠标自动避让虚化");
        let lbl_main = encode_utf16_nul("打开 Soul 主工作台");
        let lbl_quit = encode_utf16_nul("退出桌宠");
        let _ = AppendMenuW(hmenu, MF_STRING, TRAY_CMD_ACTIVATE, lbl_chat.as_ptr());
        let _ = AppendMenuW(hmenu, MF_STRING, TRAY_CMD_SETTINGS, lbl_set.as_ptr());
        let _ = AppendMenuW(hmenu, MF_STRING, TRAY_CMD_TOGGLE_AVOID, lbl_avoid.as_ptr());
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, ptr::null());
        let _ = AppendMenuW(hmenu, MF_STRING, TRAY_CMD_OPEN_MAIN, lbl_main.as_ptr());
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, ptr::null());
        let _ = AppendMenuW(hmenu, MF_STRING, TRAY_CMD_QUIT, lbl_quit.as_ptr());
    } else {
        for &(cmd_id, label, action) in TRAY_MENU_ITEMS {
            if action == TrayAction::RestartApp {
                let lbl_pet = encode_utf16_nul("启动独立常驻桌宠");
                let _ = AppendMenuW(hmenu, MF_STRING, TRAY_CMD_OPEN_PET, lbl_pet.as_ptr());
                let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, ptr::null());
            }
            let wide = encode_utf16_nul(label);
            let _ = AppendMenuW(hmenu, MF_STRING, cmd_id as usize, wide.as_ptr());
        }
    }

    let mut pt = POINT { x: 0, y: 0 };
    let _ = GetCursorPos(&mut pt);
    // MSDN 规范：TrackPopupMenu 前置顶宿主隐藏窗口，结束后投递 WM_NULL，确保点外部立刻关闭菜单
    let _ = SetForegroundWindow(hwnd);
    let flags = if is_pet {
        TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_BOTTOMALIGN
    } else {
        TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY
    };
    let selected = TrackPopupMenu(hmenu, flags, pt.x, pt.y, 0, hwnd, ptr::null());
    let _ = PostMessageW(hwnd, WM_NULL, 0, 0);

    if selected <= 0 {
        return;
    }
    let chosen = selected as usize;
    if is_pet {
        let code: u8 = match chosen {
            TRAY_CMD_ACTIVATE => 1,
            TRAY_CMD_SETTINGS => 2,
            TRAY_CMD_TOGGLE_AVOID => 3,
            TRAY_CMD_OPEN_MAIN => 4,
            TRAY_CMD_OPEN_PET => 5,
            TRAY_CMD_QUIT => 6,
            _ => 0,
        };
        if code != 0 {
            if code == 1 {
                TRAY_ACTIVATE_FLAG.store(true, Ordering::SeqCst);
            } else {
                TRAY_PENDING_CMD.store(code, Ordering::SeqCst);
            }
            notify_tray_repaint();
        }
    } else if let Some(action) = tray_command_id_to_action(selected as u32) {
        enqueue_tray_action(action);
    } else if chosen == TRAY_CMD_OPEN_PET {
        TRAY_PENDING_CMD.store(5, Ordering::SeqCst);
        notify_tray_repaint();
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
        WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP,
    };
    match msg {
        WM_TRAY_CALLBACK => {
            let ev = (lparam as u32) & 0xFFFF;
            if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                if TRAY_IS_PET_MODE.load(Ordering::SeqCst) {
                    TRAY_ACTIVATE_FLAG.store(true, Ordering::SeqCst);
                    notify_tray_repaint();
                } else {
                    enqueue_tray_action(TrayAction::FocusMainWindow);
                }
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
    #[cfg(windows)]
    hwnd_raw: usize,
    #[cfg(windows)]
    worker: Option<JoinHandle<()>>,
}

impl SystemTrayIcon {
    pub fn disabled() -> Self {
        Self {
            active: false,
            #[cfg(windows)]
            hwnd_raw: 0,
            #[cfg(windows)]
            worker: None,
        }
    }

    /// 挂载 Windows 系统托盘图标；`disabled == true`（`--self-check`）自动跳过。
    /// 退出 `Drop` 时自动调用 `Shell_NotifyIconW(NIM_DELETE, ...)` 彻底清理，绝不留幽灵图标。
    #[allow(dead_code)]
    pub fn start(disabled: bool) -> Self {
        Self::start_for_mode(disabled, false)
    }

    pub fn start_for_mode(disabled: bool, pet_mode: bool) -> Self {
        if disabled {
            return Self::disabled();
        }
        TRAY_IS_PET_MODE.store(pet_mode, Ordering::SeqCst);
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
                .name(if pet_mode {
                    "as-pet-tray".to_string()
                } else {
                    "as-system-tray".to_string()
                })
                .spawn(move || unsafe {
                    let hinst = GetModuleHandleW(ptr::null());
                    let class_name: Vec<u16> = if pet_mode {
                        "AgentSoulPetTrayHostClass"
                    } else {
                        "AgentSoulTrayHostClass"
                    }
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                    let wnd_title: Vec<u16> = if pet_mode {
                        "AgentSoulPetTrayHost"
                    } else {
                        "AgentSoulTrayHost"
                    }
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
                    nid.uID = if pet_mode {
                        PET_TRAY_ICON_UID
                    } else {
                        TRAY_ICON_UID
                    };
                    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
                    nid.uCallbackMessage = WM_TRAY_CALLBACK;
                    nid.hIcon = hicon;

                    let tip_str = if pet_mode {
                        PET_TRAY_TOOLTIP_TEXT
                    } else {
                        TRAY_TOOLTIP_TEXT
                    };
                    let tip_utf16: Vec<u16> = tip_str.encode_utf16().collect();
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
    #[allow(dead_code)]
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

    /// 消费系统托盘右键菜单触发的扩展命令（打开设置、切换避让、打开主窗/桌宠、退出）。
    #[allow(dead_code)]
    pub fn take_menu_command(&self) -> Option<TrayMenuCommand> {
        match TRAY_PENDING_CMD.swap(0, Ordering::SeqCst) {
            1 => Some(TrayMenuCommand::Activate),
            2 => Some(TrayMenuCommand::OpenSettings),
            3 => Some(TrayMenuCommand::ToggleAvoid),
            4 => Some(TrayMenuCommand::OpenMain),
            5 => Some(TrayMenuCommand::OpenPet),
            6 => Some(TrayMenuCommand::Quit),
            _ => None,
        }
    }

    #[allow(dead_code)]
    pub fn is_active(&self) -> bool {
        self.active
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

                Self {
                    ownership: CoreOwnership::SpawnedByDesktop { pid, job_attached },
                    stop_on_exit: true,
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

    run_onebot_token_probe(&runtime_node, &script, snow_cfg, Duration::from_millis(2500))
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
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::JobObjects::JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, TerminateProcess, WaitForSingleObject,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    };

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
        let tmp_dir = std::env::temp_dir().join(format!(
            "as-desktop-pref-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);

        // 1. 缺失文件优雅回退 YanqingObsidian
        assert_eq!(load_desktop_theme_pref(&tmp_dir), ThemeId::YanqingObsidian);

        // 2. 保存全部 4 主题并逐一读回验证
        for theme in ThemeId::ALL {
            assert!(save_desktop_theme_pref(&tmp_dir, theme).is_ok());
            assert_eq!(load_desktop_theme_pref(&tmp_dir), theme);
        }

        let _ = fs::remove_dir_all(&tmp_dir);

        // 3. 验证托盘右键菜单 5 项命令 ID 映射（含「重启 AgentSoul」）、无 ID 冲突、UTF-16 NUL 结尾与零豆腐块
        assert_eq!(TRAY_MENU_ITEMS.len(), 5);
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_FOCUS),
            Some(TrayAction::FocusMainWindow)
        );
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_FLOATING),
            Some(TrayAction::ToggleFloatingCompanion)
        );
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_THEME),
            Some(TrayAction::CycleTheme)
        );
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_RESTART),
            Some(TrayAction::RestartApp)
        );
        assert_eq!(
            tray_command_id_to_action(IDM_TRAY_EXIT),
            Some(TrayAction::ExitApp)
        );
        // IDM_TRAY_RESTART 与 TRAY_CMD_OPEN_PET / TRAY_CMD_QUIT 绝不能撞号
        assert_ne!(IDM_TRAY_RESTART as usize, TRAY_CMD_OPEN_PET);
        assert_ne!(IDM_TRAY_RESTART as usize, TRAY_CMD_QUIT);
        assert_eq!(tray_command_id_to_action(9999), None);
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
    fn phase0_pet_sibling_wing_args_preserve_port_session_and_negative_anchor() {
        let cfg = LaunchConfig::parse_from(
            &[
                "AgentSoulNative.exe".to_string(),
                "--pet".to_string(),
                "--port".to_string(),
                "7399".to_string(),
                "--no-autostart".to_string(),
            ],
            |_| None,
        )
        .expect("parse LaunchConfig");

        let args = build_pet_sibling_wing_args(&cfg, Some("sess_pet_1"), Some([-1840, 240]));
        assert_eq!(
            args,
            vec![
                "--pet-wing",
                "--port",
                "7399",
                "--no-autostart",
                "--session",
                "sess_pet_1",
                "--anchor",
                "-1840,240"
            ]
        );
        assert!(is_single_instance_bypass_enabled(Some("1")));
        assert!(is_single_instance_bypass_enabled(Some("true")));
        assert!(!is_single_instance_bypass_enabled(Some("0")));
        // Phase 1：--pet-wing 入口已正式打通，构造的参数须与 LaunchConfig::parse_from 完整闭环往返
        assert!(PET_SIBLING_WING_ENTRY_READY);
        let mut roundtrip_argv = vec!["AgentSoulNative.exe".to_string()];
        roundtrip_argv.extend(args);
        let parsed_wing =
            LaunchConfig::parse_from(&roundtrip_argv, |_| None).expect("roundtrip --pet-wing");
        assert!(parsed_wing.pet_wing_mode);
        assert!(!parsed_wing.pet_mode);
        assert_eq!(parsed_wing.port, 7399);
        assert!(!parsed_wing.auto_start_core);
        assert_eq!(
            parsed_wing.pet_wing_session_id.as_deref(),
            Some("sess_pet_1")
        );
        assert_eq!(parsed_wing.pet_wing_anchor, Some([-1840, 240]));
    }
}

#[cfg(test)]
mod pet_prefs_writeback_tests {
    use super::*;

    #[test]
    fn phase3_pet_prefs_writeback_defaults_false_and_roundtrips() {
        // 1. Default 严格默认关闭受控写回
        let def = PetPrefs::default();
        assert!(
            !def.writeback_enabled,
            "PetPrefs::default().writeback_enabled 必须严格默认为 false"
        );

        // 2. 旧版 pet-prefs.json 缺少 writebackEnabled 字段时反序列化必须为 false，且保留既有字段
        let legacy_json = r#"{
            "scale": 1.15,
            "autoAvoidCursor": false,
            "ttsEnabled": true,
            "ttsVolume": 60
        }"#;
        let parsed: PetPrefs =
            serde_json::from_str(legacy_json).expect("deserialize legacy pet-prefs.json");
        assert!(
            !parsed.writeback_enabled,
            "省略 writebackEnabled 的旧配置必须默认关闭写回"
        );
        assert!((parsed.scale - 1.15).abs() < f32::EPSILON);
        assert!(!parsed.auto_avoid_cursor);
        assert_eq!(parsed.tts_volume, 60);

        // 3. save_pet_prefs / load_pet_prefs 持久化往返（false -> true -> false）
        let tmp_dir = std::env::temp_dir().join(format!(
            "as-pet-prefs-writeback-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);

        assert!(!load_pet_prefs(&tmp_dir).writeback_enabled);

        let mut enabled_prefs = PetPrefs::default();
        enabled_prefs.writeback_enabled = true;
        save_pet_prefs(&tmp_dir, &enabled_prefs).expect("save enabled PetPrefs");
        let raw_saved =
            fs::read_to_string(tmp_dir.join(PET_PREFS_FILENAME)).expect("read saved pet-prefs.json");
        assert!(
            raw_saved.contains("\"writebackEnabled\": true"),
            "序列化 JSON 必须使用 camelCase 字段 writebackEnabled"
        );
        assert!(load_pet_prefs(&tmp_dir).writeback_enabled);

        enabled_prefs.writeback_enabled = false;
        save_pet_prefs(&tmp_dir, &enabled_prefs).expect("save disabled PetPrefs");
        assert!(!load_pet_prefs(&tmp_dir).writeback_enabled);

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn main_window_matcher_requires_agentsoul_native_exe_and_excludes_pet_and_editors() {
        assert!(
            is_main_window_process_and_title("AgentSoulNative.exe", "AgentSoul v2.0.0", true)
                .is_some()
        );
        assert!(
            is_main_window_process_and_title(
                "H:\\AgentSoul\\AgentSoulNative.exe",
                "AgentSoul Native",
                false
            )
            .is_some()
        );
        // 绝不把记事本/资源管理器/浏览器的标题误认成主窗
        assert!(
            is_main_window_process_and_title("notepad.exe", "AgentSoul - 记事本", true).is_none()
        );
        assert!(
            is_main_window_process_and_title("explorer.exe", "H:\\AgentSoul-dev", true).is_none()
        );
        // 绝不把桌宠自身及其子视口/设置窗误认成主窗
        assert!(
            is_main_window_process_and_title("AgentSoulNative.exe", "AgentSoul Pet v2.0.0", true)
                .is_none()
        );
        assert!(
            is_main_window_process_and_title(
                "AgentSoulNative.exe",
                "AgentSoulPet::InputWing::1234",
                true
            )
            .is_none()
        );
        assert!(
            is_main_window_process_and_title("AgentSoulNative.exe", "桌宠陪伴设定", true).is_none()
        );
    }
}
