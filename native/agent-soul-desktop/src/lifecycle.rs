use crate::config::{resolve_code_dir, LaunchConfig};
use std::env;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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
}
