//! 原生 Windows 10 / Windows 11（含 24H2 / 26xxx RaisedDesktop）`WorkerW` 动态壁纸挂载与遮挡休眠引擎。
//!
//! 开源归属声明：
//! 本模块参考并改编自社区开源项目 HORIZON (`src-tauri/src/wallpaper.rs`, MIT License)，
//! 保留纯 Rust + `windows-sys` 零外部依赖设计，新增完整的原始窗口样式/坐标保存与无损卸载恢复，
//! 以及全屏/最大化窗口遮挡检测（供主渲染循环自动切入 0% GPU 休眠）。

/// 挂载动态壁纸前保存的原始窗口状态快照，用于无损恢复普通桌面窗口。
#[derive(Debug, PartialEq, Eq)]
pub struct WallpaperMountState {
    pub hwnd: isize,
    pub orig_style: isize,
    pub orig_ex_style: isize,
    pub orig_parent: isize,
    /// `(left, top, right, bottom)` 屏幕坐标矩形。
    pub orig_rect: (i32, i32, i32, i32),
    pub was_maximized: bool,
    /// 挂载后覆盖主显示器的物理像素尺寸 `(width, height)`。
    pub mounted_size: (u32, u32),
    /// 是否命中 Windows 11 24H2+ `RaisedDesktop`（`SHELLDLL_DefView` 位于 `Progman` 内部）架构。
    pub is_raised_desktop: bool,
    /// 标记是否已显式完成卸载或清理，防止 `Drop` 兜底重复隐藏已恢复窗口。
    pub cleaned_up: bool,
}

impl WallpaperMountState {
    #[inline]
    pub fn orig_width(&self) -> i32 {
        self.orig_rect.2.saturating_sub(self.orig_rect.0)
    }

    #[inline]
    pub fn orig_height(&self) -> i32 {
        self.orig_rect.3.saturating_sub(self.orig_rect.1)
    }

    /// 标记已完成卸载或退出清理，使 `Drop` 兜底不再重复解绑/隐藏窗口。
    #[inline]
    pub fn mark_cleaned_up(&mut self) {
        self.cleaned_up = true;
    }
}

impl Drop for WallpaperMountState {
    fn drop(&mut self) {
        if !self.cleaned_up && self.hwnd != 0 {
            self.cleaned_up = true;
            win_impl::cleanup_wallpaper_on_exit(self.hwnd);
        }
    }
}

/// 判定矩形 `fg` 是否覆盖了主显示器 `mon` 超过 92% 的面积（用于全屏/无边框全屏遮挡休眠判定）。
#[inline]
fn rect_covers_monitor(fg: (i32, i32, i32, i32), mon: (i32, i32, i32, i32)) -> bool {
    let mw = (mon.2 - mon.0).max(0) as i64;
    let mh = (mon.3 - mon.1).max(0) as i64;
    let mon_area = mw * mh;
    if mon_area <= 0 {
        return false;
    }
    let ix0 = fg.0.max(mon.0);
    let iy0 = fg.1.max(mon.1);
    let ix1 = fg.2.min(mon.2);
    let iy1 = fg.3.min(mon.3);
    let iw = (ix1 - ix0).max(0) as i64;
    let ih = (iy1 - iy0).max(0) as i64;
    let inter_area = iw * ih;
    inter_area * 100 >= mon_area * 92
}

/// 判定窗口类名是否为 Windows 桌面壳层或任务栏窗口（此类窗口不应触发桌面被遮挡休眠）。
#[inline]
fn is_desktop_shell_class(cls: &str) -> bool {
    matches!(
        cls,
        "Progman"
            | "WorkerW"
            | "SHELLDLL_DefView"
            | "SysListView32"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "Windows.UI.Core.CoreWindow"
    )
}

#[cfg(windows)]
mod win_impl {
    use super::{WallpaperMountState, is_desktop_shell_class, rect_covers_monitor};
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
        RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RedrawWindow, ScreenToClient,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    use windows_sys::Win32::UI::Shell::{
        QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, FindWindowExW, FindWindowW, GW_HWNDNEXT, GWL_EXSTYLE, GWL_STYLE,
        GetClassNameW, GetForegroundWindow, GetParent, GetSystemMetrics, GetWindow,
        GetWindowLongPtrW, GetWindowRect, HWND_NOTOPMOST, IsHungAppWindow, IsIconic, IsWindow,
        IsWindowVisible, IsZoomed, PostMessageW, SM_CXSCREEN, SM_CYSCREEN, SMTO_ABORTIFHUNG,
        SW_HIDE, SW_MAXIMIZE, SW_SHOW, SWP_ASYNCWINDOWPOS, SWP_FRAMECHANGED, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SendMessageTimeoutW,
        SetForegroundWindow, SetParent, SetWindowLongPtrW, SetWindowPos, ShowWindowAsync, WM_SIZE,
        WS_BORDER, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_DISABLED,
        WS_DLGFRAME, WS_EX_APPWINDOW, WS_EX_CLIENTEDGE, WS_EX_NOACTIVATE, WS_EX_NOPARENTNOTIFY,
        WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX,
        WS_POPUP, WS_SYSMENU, WS_THICKFRAME, WS_VISIBLE,
    };

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    unsafe fn get_window_class(hwnd: HWND) -> String {
        if hwnd.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 96];
        let len = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if len <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
    }

    unsafe fn primary_monitor_handle() -> HMONITOR {
        MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
    }

    unsafe fn primary_monitor_rect() -> RECT {
        let mon = primary_monitor_handle();
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut mi) != 0 {
            mi.rcMonitor
        } else {
            RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN).max(1280),
                bottom: GetSystemMetrics(SM_CYSCREEN).max(720),
            }
        }
    }

    struct ClassicWorkerSearch {
        worker_w: HWND,
    }

    unsafe extern "system" fn enum_find_classic_workerw(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = &mut *(lparam as *mut ClassicWorkerSearch);
        let shell_cls = to_wide("SHELLDLL_DefView");
        let def_view = FindWindowExW(
            hwnd,
            std::ptr::null_mut(),
            shell_cls.as_ptr(),
            std::ptr::null(),
        );
        if !def_view.is_null() {
            let worker_cls = to_wide("WorkerW");
            let found = FindWindowExW(
                std::ptr::null_mut(),
                hwnd,
                worker_cls.as_ptr(),
                std::ptr::null(),
            );
            if !found.is_null() {
                state.worker_w = found;
                return 0;
            }
        }
        1
    }

    unsafe fn find_classic_workerw() -> Option<HWND> {
        let mut search = ClassicWorkerSearch {
            worker_w: std::ptr::null_mut(),
        };
        EnumWindows(
            Some(enum_find_classic_workerw),
            (&mut search as *mut ClassicWorkerSearch) as LPARAM,
        );
        if search.worker_w.is_null() {
            None
        } else {
            Some(search.worker_w)
        }
    }

    unsafe fn refresh_desktop_async() {
        let progman_cls = to_wide("Progman");
        let worker_cls = to_wide("WorkerW");
        let progman = FindWindowW(progman_cls.as_ptr(), std::ptr::null());
        if !progman.is_null() && IsHungAppWindow(progman) == 0 {
            RedrawWindow(
                progman,
                std::ptr::null(),
                std::ptr::null_mut(),
                RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
            );
            let workerw = FindWindowExW(
                progman,
                std::ptr::null_mut(),
                worker_cls.as_ptr(),
                std::ptr::null(),
            );
            if !workerw.is_null() && IsHungAppWindow(workerw) == 0 {
                ShowWindowAsync(workerw, SW_SHOW);
                RedrawWindow(
                    workerw,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
                );
            }
        }
    }

    /// 将指定 `hwnd` 挂载为桌面动态壁纸（位于桌面图标 `SHELLDLL_DefView` 之下、静态壁纸 `WorkerW` 之上），
    /// 兼容 Windows 10 及 Windows 11 24H2 / 26xxx `RaisedDesktop`，并返回用于无损恢复的 `WallpaperMountState`。
    pub fn mount_hwnd_as_wallpaper(hwnd_raw: isize) -> Result<WallpaperMountState, String> {
        unsafe {
            let hwnd = hwnd_raw as HWND;
            if hwnd.is_null() || IsWindow(hwnd) == 0 {
                return Err("无效的窗口句柄，无法挂载动态壁纸".to_string());
            }

            let progman_cls = to_wide("Progman");
            let defview_cls = to_wide("SHELLDLL_DefView");
            let worker_cls = to_wide("WorkerW");

            let progman = FindWindowW(progman_cls.as_ptr(), std::ptr::null());
            if progman.is_null() {
                return Err("未找到 Windows Progman 桌面管理器".to_string());
            }
            if IsHungAppWindow(progman) != 0 {
                return Err("Windows 桌面管理器 (Progman) 当前无响应".to_string());
            }

            // 挂载前完整记录原始窗口样式、父窗口与矩形，保证后续无损卸载恢复
            let orig_style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            let orig_ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let orig_parent = GetParent(hwnd) as isize;
            let was_maximized = IsZoomed(hwnd) != 0;
            let mut wr: RECT = std::mem::zeroed();
            let orig_rect = if GetWindowRect(hwnd, &mut wr) != 0 {
                (wr.left, wr.top, wr.right, wr.bottom)
            } else {
                (120, 80, 1400, 880)
            };

            let mut defview_in_progman = FindWindowExW(
                progman,
                std::ptr::null_mut(),
                defview_cls.as_ptr(),
                std::ptr::null(),
            );
            let mut workerw_in_progman = FindWindowExW(
                progman,
                std::ptr::null_mut(),
                worker_cls.as_ptr(),
                std::ptr::null(),
            );

            let need_spawn = if !defview_in_progman.is_null() {
                workerw_in_progman.is_null()
            } else {
                find_classic_workerw().is_none()
            };

            if need_spawn {
                let mut _res: usize = 0;
                let _ = SendMessageTimeoutW(
                    progman,
                    0x052C,
                    0x0000_000D,
                    0x0000_0001,
                    SMTO_ABORTIFHUNG,
                    500,
                    &mut _res,
                );
                defview_in_progman = FindWindowExW(
                    progman,
                    std::ptr::null_mut(),
                    defview_cls.as_ptr(),
                    std::ptr::null(),
                );
                workerw_in_progman = FindWindowExW(
                    progman,
                    std::ptr::null_mut(),
                    worker_cls.as_ptr(),
                    std::ptr::null(),
                );
            }

            let mon = primary_monitor_rect();
            let phys_w = (mon.right - mon.left).max(640);
            let phys_h = (mon.bottom - mon.top).max(480);

            let strip_style = (WS_POPUP
                | WS_CAPTION
                | WS_BORDER
                | WS_DLGFRAME
                | WS_THICKFRAME
                | WS_MINIMIZEBOX
                | WS_MAXIMIZEBOX
                | WS_SYSMENU) as isize;
            let child_flags = (WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN) as isize;

            let ex_strip = (WS_EX_APPWINDOW | WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE) as isize;
            let ex_add = (WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE
                | WS_EX_TRANSPARENT
                | WS_EX_NOPARENTNOTIFY) as isize;

            let apply_wallpaper_styles = || {
                let cur_style = GetWindowLongPtrW(hwnd, GWL_STYLE);
                let new_style = (cur_style & !(strip_style | (WS_DISABLED as isize))) | child_flags;
                SetWindowLongPtrW(hwnd, GWL_STYLE, new_style);

                let cur_ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                let new_ex = (cur_ex & !ex_strip) | ex_add;
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex);

                EnableWindow(hwnd, 1);
            };

            let is_raised_desktop = !defview_in_progman.is_null();
            if is_raised_desktop {
                // Windows 11 24H2 / 26xxx RaisedDesktop:
                // Progman 子窗口 Z 序: [SHELLDLL_DefView] -> [AgentSoulNative] -> [WorkerW]
                apply_wallpaper_styles();
                if GetParent(hwnd) != progman {
                    SetParent(hwnd, progman);
                    apply_wallpaper_styles();
                }

                let mut pt = POINT {
                    x: mon.left,
                    y: mon.top,
                };
                ScreenToClient(progman, &mut pt);

                SetWindowPos(
                    hwnd,
                    defview_in_progman,
                    pt.x,
                    pt.y,
                    phys_w,
                    phys_h,
                    SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                );
                let _ = PostMessageW(
                    hwnd,
                    WM_SIZE,
                    0,
                    (((phys_h as usize) & 0xFFFF) << 16 | ((phys_w as usize) & 0xFFFF)) as isize,
                );

                if !workerw_in_progman.is_null() && workerw_in_progman != hwnd {
                    if GetWindow(hwnd, GW_HWNDNEXT) != workerw_in_progman {
                        SetWindowPos(
                            workerw_in_progman,
                            hwnd,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                        );
                    }
                }
            } else {
                // 经典 Windows 10 / Windows 11 <=23H2 兄弟 WorkerW 架构
                let target_parent = find_classic_workerw().unwrap_or(progman);
                apply_wallpaper_styles();
                if GetParent(hwnd) != target_parent {
                    SetParent(hwnd, target_parent);
                    apply_wallpaper_styles();
                }

                let mut pt = POINT {
                    x: mon.left,
                    y: mon.top,
                };
                ScreenToClient(target_parent, &mut pt);

                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    pt.x,
                    pt.y,
                    phys_w,
                    phys_h,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                );
                let _ = PostMessageW(
                    hwnd,
                    WM_SIZE,
                    0,
                    (((phys_h as usize) & 0xFFFF) << 16 | ((phys_w as usize) & 0xFFFF)) as isize,
                );
            }

            Ok(WallpaperMountState {
                hwnd: hwnd_raw,
                orig_style,
                orig_ex_style,
                orig_parent,
                orig_rect,
                was_maximized,
                mounted_size: (phys_w as u32, phys_h as u32),
                is_raised_desktop,
                cleaned_up: false,
            })
        }
    }

    /// 从动态壁纸层无损卸载并恢复普通窗口样式、父子关系与原始位置尺寸。
    pub fn unmount_hwnd_from_wallpaper(
        hwnd_raw: isize,
        saved_state: &WallpaperMountState,
    ) -> Result<(), String> {
        unsafe {
            let hwnd = hwnd_raw as HWND;
            if hwnd.is_null() || IsWindow(hwnd) == 0 {
                return Ok(());
            }

            let restore_parent = if saved_state.orig_parent != 0
                && IsWindow(saved_state.orig_parent as HWND) != 0
            {
                saved_state.orig_parent as HWND
            } else {
                std::ptr::null_mut()
            };
            SetParent(hwnd, restore_parent);

            let restored_style = (saved_state.orig_style & !((WS_CHILD | WS_DISABLED) as isize))
                | (WS_VISIBLE as isize);
            let restored_ex = (saved_state.orig_ex_style
                & !((WS_EX_TOOLWINDOW
                    | WS_EX_TRANSPARENT
                    | WS_EX_NOACTIVATE
                    | WS_EX_NOPARENTNOTIFY) as isize))
                | (WS_EX_APPWINDOW as isize);

            SetWindowLongPtrW(hwnd, GWL_STYLE, restored_style);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, restored_ex);
            EnableWindow(hwnd, 1);

            let (x, y, w, h) =
                if saved_state.orig_width() >= 320 && saved_state.orig_height() >= 240 {
                    (
                        saved_state.orig_rect.0,
                        saved_state.orig_rect.1,
                        saved_state.orig_width(),
                        saved_state.orig_height(),
                    )
                } else {
                    let mon = primary_monitor_handle();
                    let mut mi: MONITORINFO = std::mem::zeroed();
                    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                    GetMonitorInfoW(mon, &mut mi);
                    let mw = (mi.rcWork.right - mi.rcWork.left).max(800);
                    let mh = (mi.rcWork.bottom - mi.rcWork.top).max(600);
                    let rw = (mw as f32 * 0.84) as i32;
                    let rh = (mh as f32 * 0.84) as i32;
                    (
                        mi.rcWork.left + (mw - rw) / 2,
                        mi.rcWork.top + (mh - rh) / 2,
                        rw,
                        rh,
                    )
                };

            SetWindowPos(
                hwnd,
                HWND_NOTOPMOST,
                x,
                y,
                w,
                h,
                SWP_FRAMECHANGED | SWP_SHOWWINDOW,
            );
            if saved_state.was_maximized {
                ShowWindowAsync(hwnd, SW_MAXIMIZE);
            }
            let _ = PostMessageW(
                hwnd,
                WM_SIZE,
                0,
                (((h as usize) & 0xFFFF) << 16 | ((w as usize) & 0xFFFF)) as isize,
            );
            let _ = SetForegroundWindow(hwnd);
            refresh_desktop_async();
            Ok(())
        }
    }

    /// 检测桌面是否被前台全屏/最大化非桌面窗口遮挡（返回 `true` 时主循环可自动切入 0% GPU 休眠）。
    pub fn is_desktop_occluded_for(self_hwnd_raw: isize) -> bool {
        unsafe {
            // 1. 独占全屏 D3D 游戏或演示模式快速路径
            let mut quns = 0i32;
            if SHQueryUserNotificationState(&mut quns) == 0
                && (quns == QUNS_RUNNING_D3D_FULL_SCREEN || quns == QUNS_PRESENTATION_MODE)
            {
                return true;
            }

            // 2. 前台普通最大化或无边框全屏应用窗口检测
            let fg = GetForegroundWindow();
            if fg.is_null()
                || (self_hwnd_raw != 0 && fg == self_hwnd_raw as HWND)
                || IsWindowVisible(fg) == 0
                || IsIconic(fg) != 0
            {
                return false;
            }

            let cls = get_window_class(fg);
            if is_desktop_shell_class(&cls) {
                return false;
            }

            // 统一按前台窗口与主显示器交集覆盖率判定，防止副屏最大化误杀主屏动态壁纸
            let mut fg_rect: RECT = std::mem::zeroed();
            if GetWindowRect(fg, &mut fg_rect) == 0 {
                return false;
            }
            let mon = primary_monitor_rect();
            rect_covers_monitor(
                (fg_rect.left, fg_rect.top, fg_rect.right, fg_rect.bottom),
                (mon.left, mon.top, mon.right, mon.bottom),
            )
        }
    }

    /// 退出前安全解绑 WorkerW/Progman 父子关系、隐藏壁纸层窗口并异步刷新 Explorer 桌面（绝不阻塞主线程）。
    pub fn cleanup_wallpaper_on_exit(hwnd_raw: isize) {
        unsafe {
            let hwnd = hwnd_raw as HWND;
            if !hwnd.is_null() && IsWindow(hwnd) != 0 {
                let _ = SetParent(hwnd, std::ptr::null_mut());
                ShowWindowAsync(hwnd, SW_HIDE);
            }
            refresh_desktop_async();
        }
    }
}

#[cfg(not(windows))]
mod win_impl {
    use super::WallpaperMountState;

    pub fn mount_hwnd_as_wallpaper(_hwnd_raw: isize) -> Result<WallpaperMountState, String> {
        Err("当前操作系统不支持 Windows WorkerW 动态壁纸挂载".to_string())
    }

    pub fn unmount_hwnd_from_wallpaper(
        _hwnd_raw: isize,
        _saved_state: &WallpaperMountState,
    ) -> Result<(), String> {
        Ok(())
    }

    pub fn is_desktop_occluded_for(_self_hwnd_raw: isize) -> bool {
        false
    }

    pub fn cleanup_wallpaper_on_exit(_hwnd_raw: isize) {}
}

/// 将主窗口 `hwnd` 挂载为原生桌面动态壁纸，返回原始状态快照供无损卸载使用。
#[allow(dead_code)]
pub fn mount_hwnd_as_wallpaper(hwnd: isize) -> Result<WallpaperMountState, String> {
    win_impl::mount_hwnd_as_wallpaper(hwnd)
}

/// 卸载动态壁纸并按 `saved_state` 无损恢复原窗口样式与位置尺寸。
#[allow(dead_code)]
pub fn unmount_hwnd_from_wallpaper(
    hwnd: isize,
    saved_state: &WallpaperMountState,
) -> Result<(), String> {
    win_impl::unmount_hwnd_from_wallpaper(hwnd, saved_state)
}

/// 检测前台是否存在最大化或全屏非桌面窗口遮挡桌面（返回 `true` 时主循环应进入 0% GPU 休眠）。
#[allow(dead_code)]
pub fn is_desktop_occluded() -> bool {
    win_impl::is_desktop_occluded_for(0)
}

/// 检测桌面是否被除 `self_hwnd` 以外的前台最大化/全屏窗口遮挡。
#[allow(dead_code)]
pub fn is_desktop_occluded_for(self_hwnd: isize) -> bool {
    win_impl::is_desktop_occluded_for(self_hwnd)
}

/// 应用退出时安全隐藏壁纸层窗口并异步重绘桌面。
#[allow(dead_code)]
pub fn cleanup_wallpaper_on_exit(hwnd: isize) {
    win_impl::cleanup_wallpaper_on_exit(hwnd);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_occlusion_math_detects_fullscreen_and_ignores_partial_windows() {
        let mon = (0, 0, 2560, 1440);
        // 100% 全屏覆盖 -> 遮挡
        assert!(rect_covers_monitor((0, 0, 2560, 1440), mon));
        // 轻微边框偏移覆盖 95% -> 遮挡
        assert!(rect_covers_monitor((20, 20, 2540, 1420), mon));
        // 半屏窗口 -> 不算完全遮挡
        assert!(!rect_covers_monitor((0, 0, 1280, 1440), mon));
        // 副屏窗口（负坐标无交集）-> 不遮挡主屏
        assert!(!rect_covers_monitor((-1920, 0, 0, 1080), mon));
    }

    #[test]
    fn desktop_shell_class_filter_never_false_occludes_desktop() {
        assert!(is_desktop_shell_class("Progman"));
        assert!(is_desktop_shell_class("WorkerW"));
        assert!(is_desktop_shell_class("SHELLDLL_DefView"));
        assert!(is_desktop_shell_class("SysListView32"));
        assert!(is_desktop_shell_class("Shell_TrayWnd"));
        assert!(!is_desktop_shell_class("Chrome_WidgetWin_1"));
        assert!(!is_desktop_shell_class("CabinetWClass"));
    }

    #[test]
    fn invalid_zero_hwnd_mount_returns_err_safely() {
        assert!(mount_hwnd_as_wallpaper(0).is_err());
    }
}
