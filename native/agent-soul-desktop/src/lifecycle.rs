use crate::config::{resolve_code_dir, LaunchConfig};
use std::env;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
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
fn window_title_match_priority(title: &str, visible: bool) -> Option<u8> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("安装向导") || trimmed.contains("安装器") || trimmed.contains("卸载") {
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
}
