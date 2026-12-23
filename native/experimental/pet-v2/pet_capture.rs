//! Phase 2 隐私硬拦截选区/截屏采集 + 安全输出回流（复制正文 / 另存为）。
//!
//! 安全与工程红线：
//! - 所有外部选区读取与截屏均强制先过 `inspect_target_window_for_capture`（调用 `desktop_context::classify_window`），
//!   命中 `privacy`（密码管理器、网银支付、浏览器无痕模式）一律硬拒绝，绝不读选区、绝不截屏、绝不触碰剪贴板；
//! - 选区采集优先走只读 Win32 控件消息（`EM_GETSEL` + `WM_GETTEXT`），浏览器/Electron 兜底剪贴板时严格备份与恢复，
//!   并写入 `ExcludeClipboardContentFromMonitorProcessing=1` 与 `CanIncludeInClipboardHistory=0` 防止污染历史与云同步；
//! - 截屏使用纯 Win32 GDI + 全量 RAII `Drop` 守卫，保证 GDI 句柄零泄漏，PNG 体积严控 `<= 8MB`（超限明示拒收、绝不静默压缩）；
//! - Phase 2 安全输出回流仅提供用户显式点击的「复制正文」与 `comdlg32::GetSaveFileNameW`「另存为」，零自动写回外部应用；
//! - Phase 3 可选受控输出写回（`write_back_text_to_target_window`）严格默认关闭（opt-in），强制 4 层安全闸门：
//!   ① 显式 opt-in 开关；② 隐私窗 + 命令终端/系统管理高危窗双重硬拦截；③ 切焦后 `GetForegroundWindow` 二次 TOCTOU 强校验；
//!   ④ RAII `ClipboardBackup` 无损还原 + 隐私隔离标记 + 仅发 `Ctrl+V`（严禁发 `Enter`/`VK_RETURN`）。

use crate::pet_dropcatcher::{truncate_utf8_bytes, MAX_STAGE_IMAGE_BYTES};
use std::path::PathBuf;

/// 命中隐私窗口时的统一明确拦截提示文案。
pub const PRIVACY_BLOCK_MESSAGE: &str = "当前为隐私/支付窗口，已自动拦截保护";
/// 外部选区采集最大 UTF-8 字节数（32 KiB）。
pub const MAX_SELECTION_TEXT_BYTES: usize = 32 * 1024;
/// 截屏 PNG 字节严格上限（与 `/api/attachments/stage` 一致：8 MiB）。
pub const MAX_CAPTURE_PNG_BYTES: usize = MAX_STAGE_IMAGE_BYTES;
/// 截屏单边最大物理像素安全上限（防异常窗口尺寸导致 OOM）。
pub const MAX_CAPTURE_DIMENSION: u32 = 8192;
/// Phase 3 受控输出写回最大 UTF-8 字节数（32 KiB）。
#[allow(dead_code)]
pub const MAX_WRITEBACK_TEXT_BYTES: usize = 32 * 1024;
/// Phase 3 受控输出写回未显式开启时的统一拦截提示。
#[allow(dead_code)]
pub const WRITEBACK_DISABLED_MESSAGE: &str = "受控输出写回默认关闭，请在桌宠设置中显式开启后再使用";
/// Phase 3 命中命令终端/高危系统管理窗口时的统一硬拦截提示。
#[allow(dead_code)]
pub const WRITEBACK_BLOCKED_TERMINAL_MESSAGE: &str = "目标为命令终端或系统管理窗口，为防止误执行命令已硬拦截写回";

// ═════════════════════════════════════════════════════════════════════════════
// 1. 隐私窗口前置硬拦截门（所有外部采集唯一入口）
// ═════════════════════════════════════════════════════════════════════════════

/// 外部采集目标窗口的前置隐私守卫判定结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureWindowGuard {
    Allowed {
        hwnd: isize,
        app_label: String,
        category: String,
    },
    BlockedPrivacy(String),
    NoTargetWindow,
}

/// 纯函数：依据进程名、完整可执行路径、窗口标题执行隐私窗口硬拦截判定（与 `desktop_context::classify_window` 单一事实源完全一致）。
pub fn evaluate_window_for_capture(
    hwnd: isize,
    proc_name: &str,
    exe_path: &str,
    raw_title: &str,
    pid: u32,
) -> CaptureWindowGuard {
    let brief = crate::desktop_context::classify_window(proc_name, exe_path, raw_title, pid, false);

    if brief.category == "privacy" {
        return CaptureWindowGuard::BlockedPrivacy(PRIVACY_BLOCK_MESSAGE.to_string());
    }

    let app_label = if brief.app_label.trim().is_empty() {
        "外部窗口".to_string()
    } else {
        brief.app_label
    };
    CaptureWindowGuard::Allowed {
        hwnd,
        app_label,
        category: brief.category,
    }
}

/// 物理像素矩形（用于截屏区域与全屏可见隐私窗口相交检测）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRectPx {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl ScreenRectPx {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn is_valid(self) -> bool {
        self.right > self.left && self.bottom > self.top
    }
}

/// 纯函数：判定两个屏幕物理像素矩形是否非退化相交（开区间严格重叠，贴边不算相交）。
pub const fn rects_intersect(a: ScreenRectPx, b: ScreenRectPx) -> bool {
    a.is_valid()
        && b.is_valid()
        && a.left < b.right
        && a.right > b.left
        && a.top < b.bottom
        && a.bottom > b.top
}

/// 可见外部顶层窗口采样（供纯函数相交隐私检测与单测复用，包含 `WS_EX_TOOLWINDOW` 悬浮窗）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleWindowProbe {
    pub hwnd: isize,
    pub rect: ScreenRectPx,
    pub proc_name: String,
    pub exe_path: String,
    pub title: String,
    pub pid: u32,
    pub is_tool_window: bool,
}

/// 纯函数（HIGH-3 ②）：检查全屏可见外部窗口列表（**包含 `WS_EX_TOOLWINDOW`**，如 1Password Quick Access / KeePass 浮窗 / 支付小窗）
/// 是否存在任一与 `capture_rect` 相交的隐私窗口；命中则立即返回硬拦截文案，绝不允许 `BitBlt` 抓取像素。
pub fn find_intersecting_privacy_window(
    capture_rect: ScreenRectPx,
    visible_windows: &[VisibleWindowProbe],
) -> Option<String> {
    if !capture_rect.is_valid() {
        return None;
    }
    for win in visible_windows {
        if !rects_intersect(capture_rect, win.rect) {
            continue;
        }
        if let CaptureWindowGuard::BlockedPrivacy(reason) = evaluate_window_for_capture(
            win.hwnd,
            &win.proc_name,
            &win.exe_path,
            &win.title,
            win.pid,
        ) {
            return Some(reason);
        }
    }
    None
}

/// 纯函数（HIGH-3 ①）：剪贴板兜底发送 `Ctrl+C` 前的严格前台切焦与隐私二次确认门。
/// 仅当系统当前真实前台 `actual_fg_hwnd == target_hwnd` 且再次判定为 `Allowed` 时才放行；
/// 若焦点落入隐私窗则硬返回 `BlockedPrivacy`，若未成功切焦到目标窗则严禁盲发 `Ctrl+C`。
pub fn verify_foreground_before_ctrl_c(
    target_hwnd: isize,
    actual_fg_hwnd: isize,
    actual_fg_guard: Option<CaptureWindowGuard>,
) -> Result<(), SelectionCaptureOutcome> {
    if actual_fg_hwnd == 0 {
        return Err(SelectionCaptureOutcome::Empty);
    }
    if let Some(CaptureWindowGuard::BlockedPrivacy(reason)) = actual_fg_guard {
        return Err(SelectionCaptureOutcome::BlockedPrivacy(reason));
    }
    if actual_fg_hwnd != target_hwnd {
        return Err(SelectionCaptureOutcome::Failed(
            "未能将焦点切换至目标窗口，已取消选区采集以防误向其他窗口发送复制".to_string(),
        ));
    }
    match actual_fg_guard {
        Some(CaptureWindowGuard::Allowed { .. }) => Ok(()),
        Some(CaptureWindowGuard::BlockedPrivacy(reason)) => {
            Err(SelectionCaptureOutcome::BlockedPrivacy(reason))
        }
        _ => Err(SelectionCaptureOutcome::Empty),
    }
}

/// 定位当前最高 Z-order 的非本进程外部应用窗口，并强制执行隐私窗口硬拦截门。
pub fn inspect_target_window_for_capture(exclude_pid: u32) -> CaptureWindowGuard {
    #[cfg(windows)]
    {
        win32_capture::inspect_target_window_for_capture_impl(exclude_pid)
    }
    #[cfg(not(windows))]
    {
        let _ = exclude_pid;
        CaptureWindowGuard::NoTargetWindow
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 2. 选区采集、GDI 截屏与 PNG 体积守卫结果类型
// ═════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionCaptureOutcome {
    Text { text: String, source_app: String },
    Empty,
    BlockedPrivacy(String),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreenCaptureSizeError {
    InvalidDimensions(String),
    TooLarge { bytes: usize, limit: usize },
    EncodeError(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreenCaptureOutcome {
    Png {
        bytes: Vec<u8>,
        width: u32,
        height: u32,
        filename: String,
        source_app: String,
    },
    BlockedPrivacy(String),
    TooLarge {
        bytes: usize,
        limit: usize,
    },
    Failed(String),
}

/// 纯函数：将 RGBA8 像素编码为无损 PNG，并严格守卫 `<= max_bytes`（超限明确拒绝，绝不静默压缩）。
pub fn encode_rgba_to_png_bounded(
    width: u32,
    height: u32,
    rgba: &[u8],
    max_bytes: usize,
) -> Result<Vec<u8>, ScreenCaptureSizeError> {
    use image::codecs::png::PngEncoder;
    use image::{ExtendedColorType, ImageEncoder};

    if width == 0 || height == 0 || width > MAX_CAPTURE_DIMENSION || height > MAX_CAPTURE_DIMENSION
    {
        return Err(ScreenCaptureSizeError::InvalidDimensions(format!(
            "截屏尺寸非法或超出安全上限: {width}x{height}（上限 {MAX_CAPTURE_DIMENSION}）"
        )));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|v| v.checked_mul(4))
        .ok_or_else(|| ScreenCaptureSizeError::InvalidDimensions("像素缓冲区溢出".to_string()))?;
    if rgba.len() != expected {
        return Err(ScreenCaptureSizeError::InvalidDimensions(format!(
            "RGBA 缓冲长度不匹配: 期望 {expected}B，实际 {}B",
            rgba.len()
        )));
    }

    let mut png_bytes = Vec::new();
    let encoder = PngEncoder::new(&mut png_bytes);
    encoder
        .write_image(rgba, width, height, ExtendedColorType::Rgba8)
        .map_err(|e| ScreenCaptureSizeError::EncodeError(format!("PNG 编码失败: {e}")))?;

    if png_bytes.len() > max_bytes {
        return Err(ScreenCaptureSizeError::TooLarge {
            bytes: png_bytes.len(),
            limit: max_bytes,
        });
    }
    Ok(png_bytes)
}

/// 外部选区采集入口：强制先过隐私硬拦截门，优先只读 `EM_GETSEL`/`WM_GETTEXT`，兜底隐私标记剪贴板复制并原样恢复。
pub fn capture_external_selection(exclude_pid: u32) -> SelectionCaptureOutcome {
    #[cfg(windows)]
    {
        win32_capture::capture_external_selection_impl(exclude_pid)
    }
    #[cfg(not(windows))]
    {
        let _ = exclude_pid;
        SelectionCaptureOutcome::Empty
    }
}

/// 外部窗口/屏幕截屏入口：强制先过隐私硬拦截门，GDI RAII 零泄漏抓取并编码标准 PNG（严控 `<= 8MB`）。
pub fn capture_window_or_screen_png(exclude_pid: u32) -> ScreenCaptureOutcome {
    #[cfg(windows)]
    {
        win32_capture::capture_window_or_screen_png_impl(exclude_pid)
    }
    #[cfg(not(windows))]
    {
        let _ = exclude_pid;
        ScreenCaptureOutcome::Failed("当前平台不支持原生 GDI 截屏".to_string())
    }
}

/// Phase 2 安全输出回流 ①：干净复制正文到系统剪贴板（零自动写回外部应用）。
pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        win32_capture::copy_text_to_clipboard_impl(text)
    }
    #[cfg(not(windows))]
    {
        let _ = text;
        Err("当前平台不支持原生剪贴板写入".to_string())
    }
}

/// Phase 2 安全输出回流 ②：弹出原生 `GetSaveFileNameW` 对话框由用户显式确认路径并保存 UTF-8 文件。
/// 用户取消返回 `Ok(None)`。
pub fn save_text_with_dialog(default_name: &str, content: &str) -> Result<Option<PathBuf>, String> {
    #[cfg(windows)]
    {
        win32_capture::save_text_with_dialog_impl(default_name, content)
    }
    #[cfg(not(windows))]
    {
        let _ = (default_name, content);
        Err("当前平台不支持原生保存文件对话框".to_string())
    }
}

/// 专注模式自定义聊天背景：弹出原生 `GetOpenFileNameW` 图片选择对话框（PNG / JPG / WEBP / BMP）。
/// 用户取消返回 `Ok(None)`。
pub fn pick_image_with_dialog() -> Result<Option<PathBuf>, String> {
    #[cfg(windows)]
    {
        win32_capture::pick_image_with_dialog_impl()
    }
    #[cfg(not(windows))]
    {
        Err("当前平台不支持原生图片选择对话框".to_string())
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 2.5 Phase 3 可选受控输出写回（4 层安全闸门 · 默认关闭）
// ═════════════════════════════════════════════════════════════════════════════

/// Phase 3 受控输出写回的目标窗口安全守卫结果。
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteBackWindowGuard {
    Allowed {
        hwnd: isize,
        app_label: String,
        proc_name: String,
        category: String,
    },
    BlockedPrivacy(String),
    BlockedHighRisk(String),
    NoTargetWindow,
}

/// Phase 3 受控输出写回执行结果。
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteBackOutcome {
    Written { target_app: String, chars: usize },
    Disabled,
    EmptyText,
    BlockedPrivacy(String),
    BlockedHighRisk(String),
    TargetChanged(String),
    Failed(String),
}

fn normalized_process_basename(raw: &str) -> String {
    raw.trim()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

/// 纯函数：硬拦截命令终端、交互式 Shell 与高权限/系统管理工具窗口，防止写回内容触发误执行。
#[allow(dead_code)]
pub fn is_high_risk_writeback_process(proc_name: &str, raw_title: &str) -> bool {
    let base = normalized_process_basename(proc_name);
    if matches!(
        base.as_str(),
        "cmd.exe"
            | "powershell.exe"
            | "powershell_ise.exe"
            | "pwsh.exe"
            | "windowsterminal.exe"
            | "wt.exe"
            | "conhost.exe"
            | "openconsole.exe"
            | "conemu.exe"
            | "conemu64.exe"
            | "tabby.exe"
            | "bash.exe"
            | "wsl.exe"
            | "sh.exe"
            | "mintty.exe"
            | "git-bash.exe"
            | "wezterm-gui.exe"
            | "alacritty.exe"
            | "kitty.exe"
            | "hyper.exe"
            | "putty.exe"
            | "xshell.exe"
            | "mobaxterm.exe"
            | "ssh.exe"
            | "sftp.exe"
            | "mstsc.exe"
            | "credentialuibroker.exe"
            | "regedit.exe"
            | "taskmgr.exe"
            | "mmc.exe"
            | "consent.exe"
            | "msiexec.exe"
            | "runas.exe"
            | "secpol.msc"
            | "gpedit.msc"
            | "diskpart.exe"
            | "netsh.exe"
    ) {
        return true;
    }

    let title_trim = raw_title.trim();
    if title_trim.is_empty() {
        return false;
    }
    let title_lower = title_trim.to_ascii_lowercase();
    title_trim.contains("管理员:")
        || title_trim.contains("管理员：")
        || title_trim.contains("(管理员)")
        || title_trim.contains("（管理员）")
        || title_trim.contains("[管理员]")
        || title_trim.contains("【管理员】")
        || title_lower.contains("administrator:")
        || title_lower.contains("[administrator]")
        || title_lower.contains("(administrator)")
        || title_lower.contains("windows powershell")
        || title_trim.contains("命令提示符")
        || title_lower.contains("command prompt")
}

/// 纯函数：依次执行隐私窗口硬拦截、不可识别进程 fail-closed 拦截与终端/系统管理高危窗口硬拦截。
#[allow(dead_code)]
pub fn evaluate_window_for_writeback(
    hwnd: isize,
    proc_name: &str,
    exe_path: &str,
    raw_title: &str,
    pid: u32,
) -> WriteBackWindowGuard {
    let proc_base = normalized_process_basename(proc_name);
    let exe_base = normalized_process_basename(exe_path);
    let effective_proc = if !proc_base.is_empty() {
        proc_base.as_str()
    } else {
        exe_base.as_str()
    };

    let (allowed_hwnd, app_label, category) =
        match evaluate_window_for_capture(hwnd, effective_proc, exe_path, raw_title, pid) {
            CaptureWindowGuard::BlockedPrivacy(reason) => {
                return WriteBackWindowGuard::BlockedPrivacy(reason);
            }
            CaptureWindowGuard::NoTargetWindow => {
                return WriteBackWindowGuard::NoTargetWindow;
            }
            CaptureWindowGuard::Allowed {
                hwnd,
                app_label,
                category,
            } => (hwnd, app_label, category),
        };

    // HIGH-1 fail-closed：无法读取目标进程名与可执行路径时（常见于提权/PPL/加固密码器），严禁放行写回
    if proc_base.is_empty() && exe_base.is_empty() {
        return WriteBackWindowGuard::BlockedHighRisk(
            "无法识别目标窗口所属进程或权限等级，为安全起见已拦截写回".to_string(),
        );
    }

    if is_high_risk_writeback_process(&proc_base, raw_title)
        || (!exe_base.is_empty() && is_high_risk_writeback_process(&exe_base, raw_title))
    {
        return WriteBackWindowGuard::BlockedHighRisk(
            WRITEBACK_BLOCKED_TERMINAL_MESSAGE.to_string(),
        );
    }

    let final_proc = if !proc_base.is_empty() {
        proc_base
    } else {
        exe_base
    };
    WriteBackWindowGuard::Allowed {
        hwnd: allowed_hwnd,
        app_label,
        proc_name: final_proc,
        category,
    }
}

/// 纯函数：清洗受控写回文本（移除 `\0` 及危险 ASCII 控制字节，统一换行符，保留 `\n`/`\t`，严格按 UTF-8 字节截断）。
#[allow(dead_code)]
pub fn sanitize_writeback_text(raw: &str, max_bytes: usize) -> String {
    if max_bytes == 0 || raw.is_empty() {
        return String::new();
    }
    let mut cleaned = String::with_capacity(raw.len().min(max_bytes));
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if matches!(chars.peek(), Some('\n')) {
                    let _ = chars.next();
                }
                cleaned.push('\n');
            }
            '\n' | '\t' => cleaned.push(c),
            '\x00'..='\x08' | '\x0B'..='\x0C' | '\x0E'..='\x1F' | '\x7F' => {}
            _ => cleaned.push(c),
        }
    }
    if cleaned.trim().is_empty() {
        return String::new();
    }
    let bounded = truncate_utf8_bytes(&cleaned, max_bytes);
    if bounded.trim().is_empty() {
        String::new()
    } else {
        bounded
    }
}

/// 纯函数：发送 `Ctrl+V` 前的严格 TOCTOU 焦点与权限二次校验门。
/// 仅当 `enabled == true`、`actual_fg_hwnd == expected_hwnd != 0` 且当前前台复评为 `Allowed` 时放行。
#[allow(dead_code)]
pub fn verify_foreground_before_writeback(
    enabled: bool,
    expected_hwnd: isize,
    actual_fg_hwnd: isize,
    actual_fg_guard: Option<WriteBackWindowGuard>,
) -> Result<String, WriteBackOutcome> {
    if !enabled {
        return Err(WriteBackOutcome::Disabled);
    }
    if expected_hwnd == 0 || actual_fg_hwnd == 0 {
        return Err(WriteBackOutcome::TargetChanged(
            "目标窗口句柄无效或当前无前台窗口，已取消受控写回".to_string(),
        ));
    }
    match actual_fg_guard {
        Some(WriteBackWindowGuard::BlockedPrivacy(reason)) => {
            Err(WriteBackOutcome::BlockedPrivacy(reason))
        }
        Some(WriteBackWindowGuard::BlockedHighRisk(reason)) => {
            Err(WriteBackOutcome::BlockedHighRisk(reason))
        }
        Some(WriteBackWindowGuard::Allowed {
            hwnd, app_label, ..
        }) => {
            if actual_fg_hwnd != expected_hwnd || (hwnd != 0 && hwnd != expected_hwnd) {
                return Err(WriteBackOutcome::TargetChanged(
                    "前台窗口在写回前发生变化，已自动中止以防误写入其他窗口".to_string(),
                ));
            }
            Ok(app_label)
        }
        Some(WriteBackWindowGuard::NoTargetWindow) | None => Err(WriteBackOutcome::TargetChanged(
            "未能确认当前前台目标窗口身份，已取消受控写回".to_string(),
        )),
    }
}

/// 定位当前最高 Z-order 的非本进程外部应用窗口，并执行写回双门（隐私 + 高危终端）预检。
#[allow(dead_code)]
pub fn inspect_target_window_for_writeback(exclude_pid: u32) -> WriteBackWindowGuard {
    #[cfg(windows)]
    {
        win32_capture::inspect_target_window_for_writeback_impl(exclude_pid)
    }
    #[cfg(not(windows))]
    {
        let _ = exclude_pid;
        WriteBackWindowGuard::NoTargetWindow
    }
}

/// Phase 3 可选受控输出写回唯一入口：
/// 1. 强制校验 `enabled == true`（默认关闭）；
/// 2. 清洗文本并拒绝空内容；
/// 3. 切焦前后双重校验非隐私、非命令终端/管理窗且无 TOCTOU 换窗；
/// 4. RAII 剪贴板备份还原 + 隐私隔离标记 + 仅发送 `Ctrl+V`（绝不发送 `Enter`）。
#[allow(dead_code)]
pub fn write_back_text_to_target_window(
    enabled: bool,
    expected_hwnd: isize,
    text: &str,
) -> WriteBackOutcome {
    if !enabled {
        return WriteBackOutcome::Disabled;
    }
    let clean = sanitize_writeback_text(text, MAX_WRITEBACK_TEXT_BYTES);
    if clean.is_empty() {
        return WriteBackOutcome::EmptyText;
    }
    #[cfg(windows)]
    {
        win32_capture::write_back_text_to_target_window_impl(enabled, expected_hwnd, &clean)
    }
    #[cfg(not(windows))]
    {
        let _ = (expected_hwnd, clean);
        WriteBackOutcome::Failed("当前平台不支持原生受控输出写回".to_string())
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 3. Win32 原生实现（全量 RAII 守卫 + 零新增 crate）
// ═════════════════════════════════════════════════════════════════════════════

#[cfg(windows)]
mod win32_capture {
    use super::*;
    use std::ffi::c_void;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
    use windows_sys::Win32::Foundation::{BOOL, CloseHandle, HANDLE, HWND, LPARAM, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
        GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        HBITMAP, HDC, SRCCOPY,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_CONTROL,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetForegroundWindow, GetSystemMetrics, GetWindowLongW,
        GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
        IsWindowVisible, SendMessageTimeoutW, SetForegroundWindow, SystemParametersInfoW,
        GWL_EXSTYLE, SMTO_ABORTIFHUNG, SMTO_BLOCK, SM_CXSCREEN, SM_CXVIRTUALSCREEN, SM_CYSCREEN,
        SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SPI_GETWORKAREA, SW_RESTORE,
        WS_EX_TOOLWINDOW,
    };

    const CF_DIB: u32 = 8;
    const CF_UNICODETEXT: u32 = 13;
    const CF_HDROP: u32 = 15;
    const CF_DIBV5: u32 = 17;
    const GMEM_MOVEABLE: u32 = 0x0002;
    const MAX_CLIPBOARD_BACKUP_TOTAL_BYTES: usize = 16 * 1024 * 1024;
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const S_OK: i32 = 0;
    const S_FALSE: i32 = 1;
    const EM_GETSEL: u32 = 0x00B0;
    const WM_GETTEXT: u32 = 0x000D;
    const WM_GETTEXTLENGTH: u32 = 0x000E;
    const DWMWA_EXTENDED_FRAME_BOUNDS: u32 = 9;
    const DWMWA_CLOAKED: u32 = 14;
    const OFN_OVERWRITEPROMPT: u32 = 0x0000_0002;
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_ELEVATION_CLASS: u32 = 20;
    const VK_SHIFT_U16: u16 = 0x10;
    const VK_MENU_U16: u16 = 0x12;

    #[repr(C)]
    struct TOKEN_ELEVATION {
        token_is_elevated: u32,
    }

    #[repr(C)]
    struct GUITHREADINFO {
        cb_size: u32,
        flags: u32,
        hwnd_active: HWND,
        hwnd_focus: HWND,
        hwnd_capture: HWND,
        hwnd_menu_owner: HWND,
        hwnd_move_size: HWND,
        hwnd_caret: HWND,
        rc_caret: RECT,
    }

    #[repr(C)]
    pub(crate) struct OPENFILENAMEW {
        pub l_struct_size: u32,
        pub hwnd_owner: HWND,
        pub h_instance: *mut c_void,
        pub lpstr_filter: *const u16,
        pub lpstr_custom_filter: *mut u16,
        pub n_max_cust_filter: u32,
        pub n_filter_index: u32,
        pub lpstr_file: *mut u16,
        pub n_max_file: u32,
        pub lpstr_file_title: *mut u16,
        pub n_max_file_title: u32,
        pub lpstr_initial_dir: *const u16,
        pub lpstr_title: *const u16,
        pub flags: u32,
        pub n_file_offset: u16,
        pub n_file_extension: u16,
        pub lpstr_def_ext: *const u16,
        pub l_cust_data: isize,
        pub lpfn_hook: *const c_void,
        pub lp_template_name: *const u16,
        pub pv_reserved: *mut c_void,
        pub dw_reserved: u32,
        pub flags_ex: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(hWndNewOwner: HWND) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn EnumClipboardFormats(format: u32) -> u32;
        fn GetClipboardData(uFormat: u32) -> *mut c_void;
        fn SetClipboardData(uFormat: u32, hMem: *mut c_void) -> *mut c_void;
        fn GetClipboardSequenceNumber() -> u32;
        fn RegisterClipboardFormatW(lpszFormat: *const u16) -> u32;
        fn GetGUIThreadInfo(idThread: u32, pgui: *mut GUITHREADINFO) -> i32;
        fn IsHungAppWindow(hwnd: HWND) -> i32;
        fn ShowWindowAsync(hwnd: HWND, nCmdShow: i32) -> i32;
        fn GetAsyncKeyState(vKey: i32) -> i16;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(
            process_handle: HANDLE,
            desired_access: u32,
            token_handle: *mut HANDLE,
        ) -> i32;
        fn GetTokenInformation(
            token_handle: HANDLE,
            token_information_class: u32,
            token_information: *mut c_void,
            token_information_length: u32,
            return_length: *mut u32,
        ) -> i32;
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pvReserved: *const c_void, dwCoInit: u32) -> i32;
        fn CoUninitialize();
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(uFlags: u32, dwBytes: usize) -> *mut c_void;
        fn GlobalLock(hMem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(hMem: *mut c_void) -> i32;
        fn GlobalFree(hMem: *mut c_void) -> *mut c_void;
        fn GlobalSize(hMem: *mut c_void) -> usize;
    }

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmGetWindowAttribute(
            hwnd: HWND,
            dwAttribute: u32,
            pvAttribute: *mut c_void,
            cbAttribute: u32,
        ) -> i32;
    }

    const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;

    #[link(name = "comdlg32")]
    extern "system" {
        fn GetOpenFileNameW(lpofn: *mut OPENFILENAMEW) -> i32;
        fn GetSaveFileNameW(lpofn: *mut OPENFILENAMEW) -> i32;
        fn CommDlgExtendedError() -> u32;
    }

    // ── RAII 守卫（保证零剪贴板死锁、零 GDI 句柄泄漏） ──

    /// LOW-4：子线程调用 `GetSaveFileNameW` 前配对 COM STA 初始化，退出作用域自动精确 `CoUninitialize`。
    struct ComStaGuard {
        should_uninit: bool,
    }

    impl ComStaGuard {
        fn enter() -> Self {
            let hr = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED) };
            Self {
                should_uninit: hr == S_OK || hr == S_FALSE,
            }
        }
    }

    impl Drop for ComStaGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe { CoUninitialize() };
            }
        }
    }

    struct ClipboardGuard;

    impl ClipboardGuard {
        fn open() -> Result<Self, String> {
            // 剪贴板可能被其他进程瞬时占用，短重试最多 4 次（总耗时 <= 40ms）
            for _ in 0..4 {
                if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
                    return Ok(Self);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err("系统剪贴板正被其他程序占用，请稍后重试".to_string())
        }
    }

    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }

    /// RAII 剪贴板快照备份守卫：标记 `mark_dirty()` 后，无论正常完成还是中途出错返回，
    /// `Drop` 均自动加隐私隔离标记无损恢复原剪贴板内容。
    struct ClipboardBackup {
        formats: Vec<(u32, Vec<u8>)>,
        dirty: bool,
    }

    impl ClipboardBackup {
        fn capture() -> Result<Self, String> {
            let _guard = ClipboardGuard::open()?;
            let formats = unsafe { snapshot_clipboard_hglobal_formats_locked() };
            Ok(Self {
                formats,
                dirty: false,
            })
        }

        fn mark_dirty(&mut self) {
            self.dirty = true;
        }

        fn restore_now(&mut self) {
            if !self.dirty {
                return;
            }
            self.dirty = false;
            if let Ok(_guard) = ClipboardGuard::open() {
                unsafe {
                    let _ = EmptyClipboard();
                    apply_clipboard_privacy_isolation_markers_locked();
                    for (fmt, raw_bytes) in &self.formats {
                        set_clipboard_raw_format_locked(*fmt, raw_bytes);
                    }
                }
            }
        }
    }

    impl Drop for ClipboardBackup {
        fn drop(&mut self) {
            self.restore_now();
        }
    }

    struct ScreenDcGuard(HDC);
    impl Drop for ScreenDcGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = ReleaseDC(std::ptr::null_mut(), self.0);
                }
            }
        }
    }

    struct MemDcGuard(HDC);
    impl Drop for MemDcGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = DeleteDC(self.0);
                }
            }
        }
    }

    struct BitmapGuard(HBITMAP);
    impl Drop for BitmapGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = DeleteObject(self.0 as _);
                }
            }
        }
    }

    struct SelectObjGuard {
        hdc: HDC,
        old: *mut c_void,
    }
    impl Drop for SelectObjGuard {
        fn drop(&mut self) {
            if !self.hdc.is_null() && !self.old.is_null() {
                unsafe {
                    let _ = SelectObject(self.hdc, self.old);
                }
            }
        }
    }

    unsafe fn query_process_path_and_name(pid: u32) -> (String, String) {
        if pid == 0 {
            return (String::new(), String::new());
        }
        let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if hproc.is_null() {
            return (String::new(), String::new());
        }
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(hproc, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(hproc);
        if ok == 0 || len == 0 {
            return (String::new(), String::new());
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        let name = full
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or("")
            .to_string();
        (full, name)
    }

    unsafe fn read_window_title(hwnd: HWND) -> String {
        let mut buf = [0u16; 256];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if n <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..n as usize])
    }

    unsafe fn read_window_class(hwnd: HWND) -> String {
        let mut buf = [0u16; 96];
        let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if n <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..n as usize])
    }

    unsafe fn is_window_cloaked(hwnd: HWND) -> bool {
        let mut cloaked: u32 = 0;
        let hr = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32) as *mut c_void,
            std::mem::size_of::<u32>() as u32,
        );
        hr == 0 && cloaked != 0
    }

    fn is_ignored_shell_window(proc_lower: &str, class_name: &str) -> bool {
        if matches!(
            class_name,
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "NotifyIconOverflowWindow"
                | "SysDragImage"
                | "AgentSoulPetDropCatcherClass"
        ) {
            return true;
        }
        matches!(
            proc_lower,
            "agentsoulnative.exe"
                | "shellexperiencehost.exe"
                | "startmenuexperiencehost.exe"
                | "searchhost.exe"
                | "searchapp.exe"
                | "lockapp.exe"
                | "dwm.exe"
                | "textinputhost.exe"
        )
    }

    unsafe fn query_window_physical_rect(hwnd: HWND) -> Option<ScreenRectPx> {
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let got_dwm = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut rc as *mut RECT) as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        ) == 0;
        if !got_dwm && GetWindowRect(hwnd, &mut rc) == 0 {
            return None;
        }
        let sr = ScreenRectPx::new(rc.left, rc.top, rc.right, rc.bottom);
        if sr.is_valid() {
            Some(sr)
        } else {
            None
        }
    }

    /// HIGH-3 ②：判定单个外部顶层窗口时，**严禁因 `WS_EX_TOOLWINDOW` 跳过隐私判定**
    /// （1Password Quick Access / KeePass 浮窗 / 支付确认小窗均带 `WS_EX_TOOLWINDOW`）；
    /// 仅在确认非隐私窗口后，才按常规工具窗/极小窗过滤寻找普通应用窗。
    unsafe fn inspect_specific_hwnd(hwnd: HWND, exclude_pid: u32) -> Option<CaptureWindowGuard> {
        if hwnd.is_null() || IsWindow(hwnd) == 0 || IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0
        {
            return None;
        }
        if is_window_cloaked(hwnd) {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 || pid == exclude_pid {
            return None;
        }
        let (exe_path, proc_name) = query_process_path_and_name(pid);
        let proc_lower = proc_name.to_ascii_lowercase();
        let cls = read_window_class(hwnd);
        if is_ignored_shell_window(&proc_lower, &cls) {
            return None;
        }
        let rect = query_window_physical_rect(hwnd)?;
        let title = read_window_title(hwnd);
        let guard = evaluate_window_for_capture(hwnd as isize, &proc_name, &exe_path, &title, pid);
        if matches!(guard, CaptureWindowGuard::BlockedPrivacy(_)) {
            return Some(guard);
        }

        // 仅对非隐私窗口跳过普通工具浮窗与极小辅助窗口
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex & WS_EX_TOOLWINDOW) != 0 {
            return None;
        }
        if (rect.right - rect.left) < 40 || (rect.bottom - rect.top) < 40 {
            return None;
        }
        Some(guard)
    }

    /// HIGH-3 ②：截屏前扫描全屏全部可见、未最小化、未 DWM-cloaked 外部顶层窗口（包含 `WS_EX_TOOLWINDOW`），
    /// 只要任一隐私窗口物理矩形与 `capture_rect` 相交即返回硬拦截提示，彻底堵死分屏/浮窗穿透。
    unsafe fn find_intersecting_visible_privacy_window_win32(
        capture_rect: ScreenRectPx,
        exclude_pid: u32,
    ) -> Option<String> {
        if !capture_rect.is_valid() {
            return None;
        }
        struct IntersectCtx {
            capture_rect: ScreenRectPx,
            exclude_pid: u32,
            blocked_reason: Option<String>,
        }
        unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
            let ctx = &mut *(lp as *mut IntersectCtx);
            if hwnd.is_null()
                || IsWindow(hwnd) == 0
                || IsWindowVisible(hwnd) == 0
                || IsIconic(hwnd) != 0
                || is_window_cloaked(hwnd)
            {
                return 1;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 || pid == ctx.exclude_pid {
                return 1;
            }
            let Some(rect) = query_window_physical_rect(hwnd) else {
                return 1;
            };
            if !rects_intersect(ctx.capture_rect, rect) {
                return 1;
            }
            let (exe_path, proc_name) = query_process_path_and_name(pid);
            let proc_lower = proc_name.to_ascii_lowercase();
            let cls = read_window_class(hwnd);
            if is_ignored_shell_window(&proc_lower, &cls) {
                return 1;
            }
            let title = read_window_title(hwnd);
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let probe = VisibleWindowProbe {
                hwnd: hwnd as isize,
                rect,
                proc_name,
                exe_path,
                title,
                pid,
                is_tool_window: (ex & WS_EX_TOOLWINDOW) != 0,
            };
            if let Some(reason) =
                super::find_intersecting_privacy_window(ctx.capture_rect, &[probe])
            {
                ctx.blocked_reason = Some(reason);
                return 0;
            }
            1
        }

        let mut ctx = IntersectCtx {
            capture_rect,
            exclude_pid,
            blocked_reason: None,
        };
        let _ = EnumWindows(Some(cb), (&mut ctx as *mut IntersectCtx) as LPARAM);
        ctx.blocked_reason
    }

    pub fn inspect_target_window_for_capture_impl(exclude_pid: u32) -> CaptureWindowGuard {
        unsafe {
            // 1. 优先检查系统前台窗口（若前台不是本进程也不是系统壳层，直接判定）
            let fg = GetForegroundWindow();
            if let Some(guard) = inspect_specific_hwnd(fg, exclude_pid) {
                return guard;
            }

            // 2. 当前前台为本进程（例如刚点击了 InputWing 按钮）时，按严格 Z-order 寻找其正下方最近外部应用窗
            struct FindTop {
                exclude_pid: u32,
                result: Option<CaptureWindowGuard>,
            }
            unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
                let st = &mut *(lp as *mut FindTop);
                if let Some(g) = inspect_specific_hwnd(hwnd, st.exclude_pid) {
                    st.result = Some(g);
                    return 0;
                }
                1
            }

            let mut finder = FindTop {
                exclude_pid,
                result: None,
            };
            let _ = EnumWindows(Some(cb), (&mut finder as *mut FindTop) as LPARAM);
            finder.result.unwrap_or(CaptureWindowGuard::NoTargetWindow)
        }
    }

    // ── 只读控件选区读取 + 隐私隔离剪贴板兜底 ──

    unsafe fn try_read_win32_edit_selection(target_hwnd: HWND) -> Option<String> {
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(target_hwnd, &mut pid);
        let focus_hwnd = if tid != 0 {
            let mut gui: GUITHREADINFO = std::mem::zeroed();
            gui.cb_size = std::mem::size_of::<GUITHREADINFO>() as u32;
            if GetGUIThreadInfo(tid, &mut gui) != 0 && !gui.hwnd_focus.is_null() {
                gui.hwnd_focus
            } else {
                target_hwnd
            }
        } else {
            target_hwnd
        };

        let mut sel_start: u32 = 0;
        let mut sel_end: u32 = 0;
        let mut res: usize = 0;
        let ok = SendMessageTimeoutW(
            focus_hwnd,
            EM_GETSEL,
            (&mut sel_start as *mut u32) as WPARAM,
            (&mut sel_end as *mut u32) as LPARAM,
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            120,
            &mut res,
        );
        if ok == 0 || sel_end <= sel_start || (sel_end - sel_start) > 131_072 {
            return None;
        }

        let mut text_len_res: usize = 0;
        let len_ok = SendMessageTimeoutW(
            focus_hwnd,
            WM_GETTEXTLENGTH,
            0,
            0,
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            120,
            &mut text_len_res,
        );
        if len_ok == 0 || text_len_res == 0 || text_len_res > 524_288 {
            return None;
        }

        let mut buf = vec![0u16; text_len_res + 2];
        let mut copied: usize = 0;
        let get_ok = SendMessageTimeoutW(
            focus_hwnd,
            WM_GETTEXT,
            buf.len() as WPARAM,
            buf.as_mut_ptr() as LPARAM,
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            150,
            &mut copied,
        );
        if get_ok == 0 || copied == 0 {
            return None;
        }
        let s = (sel_start as usize).min(copied);
        let e = (sel_end as usize).min(copied);
        if e <= s {
            return None;
        }
        let text = truncate_utf8_bytes(&String::from_utf16_lossy(&buf[s..e]), MAX_SELECTION_TEXT_BYTES);
        let trimmed = text.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    unsafe fn read_clipboard_unicode_text_locked() -> Option<String> {
        let hmem = GetClipboardData(CF_UNICODETEXT);
        if hmem.is_null() {
            return None;
        }
        let byte_len = GlobalSize(hmem);
        if byte_len < 2 {
            return None;
        }
        let ptr = GlobalLock(hmem) as *const u16;
        if ptr.is_null() {
            return None;
        }
        let cap_units = (byte_len / 2).min(MAX_SELECTION_TEXT_BYTES + 2);
        let slice = std::slice::from_raw_parts(ptr, cap_units);
        let nul = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        let decoded = String::from_utf16_lossy(&slice[..nul]);
        let _ = GlobalUnlock(hmem);
        Some(decoded)
    }

    unsafe fn register_clipboard_format_u32(name: &str) -> u32 {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        RegisterClipboardFormatW(wide.as_ptr())
    }

    /// LOW-2：无损快照原剪贴板中常见的 HGLOBAL 格式（文本 / 文件列表 CF_HDROP / 图像 CF_DIB / CF_DIBV5 / PNG / HTML），
    /// 通过 `EnumClipboardFormats` 仅读取当前真实存在的格式，避免触发外部应用延迟渲染或覆盖用户的图片/文件剪贴板。
    unsafe fn snapshot_clipboard_hglobal_formats_locked() -> Vec<(u32, Vec<u8>)> {
        let png_fmt = register_clipboard_format_u32("PNG");
        let html_fmt = register_clipboard_format_u32("HTML Format");
        let mut out = Vec::new();
        let mut total_bytes: usize = 0;
        let mut fmt = EnumClipboardFormats(0);
        while fmt != 0 {
            let is_supported = fmt == CF_UNICODETEXT
                || fmt == CF_HDROP
                || fmt == CF_DIB
                || fmt == CF_DIBV5
                || (png_fmt != 0 && fmt == png_fmt)
                || (html_fmt != 0 && fmt == html_fmt);
            if is_supported {
                let hmem = GetClipboardData(fmt);
                if !hmem.is_null() {
                    let sz = GlobalSize(hmem);
                    if sz > 0 && total_bytes.saturating_add(sz) <= MAX_CLIPBOARD_BACKUP_TOTAL_BYTES
                    {
                        let ptr = GlobalLock(hmem) as *const u8;
                        if !ptr.is_null() {
                            let bytes = std::slice::from_raw_parts(ptr, sz).to_vec();
                            let _ = GlobalUnlock(hmem);
                            total_bytes = total_bytes.saturating_add(bytes.len());
                            out.push((fmt, bytes));
                        }
                    }
                }
            }
            fmt = EnumClipboardFormats(fmt);
        }
        out
    }

    unsafe fn set_clipboard_raw_format_locked(fmt: u32, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        if hmem.is_null() {
            return;
        }
        let dst = GlobalLock(hmem) as *mut u8;
        if dst.is_null() {
            let _ = GlobalFree(hmem);
            return;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
        let _ = GlobalUnlock(hmem);
        if SetClipboardData(fmt, hmem).is_null() {
            let _ = GlobalFree(hmem);
        }
    }

    unsafe fn set_clipboard_dword_format_locked(format_name: &str, value: u32) {
        let fmt = register_clipboard_format_u32(format_name);
        if fmt == 0 {
            return;
        }
        let hmem = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of::<u32>());
        if hmem.is_null() {
            return;
        }
        let dst = GlobalLock(hmem) as *mut u32;
        if dst.is_null() {
            let _ = GlobalFree(hmem);
            return;
        }
        *dst = value;
        let _ = GlobalUnlock(hmem);
        if SetClipboardData(fmt, hmem).is_null() {
            let _ = GlobalFree(hmem);
        }
    }

    unsafe fn set_clipboard_unicode_text_locked(text: &str) -> Result<(), String> {
        let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0u16)).collect();
        let byte_len = utf16.len() * std::mem::size_of::<u16>();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if hmem.is_null() {
            return Err("GlobalAlloc 分配剪贴板内存失败".to_string());
        }
        let dst = GlobalLock(hmem) as *mut u16;
        if dst.is_null() {
            let _ = GlobalFree(hmem);
            return Err("GlobalLock 锁定剪贴板内存失败".to_string());
        }
        std::ptr::copy_nonoverlapping(utf16.as_ptr(), dst, utf16.len());
        let _ = GlobalUnlock(hmem);
        if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
            let _ = GlobalFree(hmem);
            return Err("SetClipboardData 写入失败".to_string());
        }
        Ok(())
    }

    /// LOW-2 说明：Windows 隐私隔离格式（`ExcludeClipboardContentFromMonitorProcessing=1` / `CanIncludeInClipboardHistory=0` / `CanUploadToCloudClipboard=0`）
    /// 作用于本进程读取选区后的**恢复态写入**与 Phase 3 临时粘贴态（防止进入 Windows 剪贴板历史、云同步或第三方监听）。
    unsafe fn apply_clipboard_privacy_isolation_markers_locked() {
        set_clipboard_dword_format_locked("ExcludeClipboardContentFromMonitorProcessing", 1);
        set_clipboard_dword_format_locked("CanIncludeInClipboardHistory", 0);
        set_clipboard_dword_format_locked("CanUploadToCloudClipboard", 0);
    }

    unsafe fn send_ctrl_c_inputs() {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        let make_key = |vk: u16, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        // 若由全局快捷键（如 Ctrl+Alt+C）触发，先短暂等待用户抬起 Alt/Shift/Win，
        // 并在必要时补发修饰键抬起事件，避免目标应用收到 Ctrl+Alt+C 而忽略复制。
        let interferers: [u16; 8] = [0x12, 0xA4, 0xA5, 0x10, 0xA0, 0xA1, 0x5B, 0x5C];
        let wait_deadline = std::time::Instant::now() + std::time::Duration::from_millis(220);
        while std::time::Instant::now() < wait_deadline {
            let any_down = interferers
                .iter()
                .any(|&vk| (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0);
            if !any_down {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        let mut release_inputs = Vec::new();
        for &vk in &interferers {
            if (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 {
                release_inputs.push(make_key(vk, true));
            }
        }
        if !release_inputs.is_empty() {
            let _ = SendInput(
                release_inputs.len() as u32,
                release_inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            );
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        let inputs = [
            make_key(VK_CONTROL, false),
            make_key(0x43, false), // 'C'
            make_key(0x43, true),
            make_key(VK_CONTROL, true),
        ];
        let _ = SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        );
    }

    pub fn capture_external_selection_impl(exclude_pid: u32) -> SelectionCaptureOutcome {
        // 唯一入口门：前置隐私窗口硬拦截
        let (target_hwnd, source_app) = match super::inspect_target_window_for_capture(exclude_pid) {
            CaptureWindowGuard::BlockedPrivacy(reason) => {
                return SelectionCaptureOutcome::BlockedPrivacy(reason);
            }
            CaptureWindowGuard::NoTargetWindow => {
                return SelectionCaptureOutcome::Empty;
            }
            CaptureWindowGuard::Allowed {
                hwnd, app_label, ..
            } => (hwnd as HWND, app_label),
        };

        // 1. 优先只读 Win32 控件提取（零副作用、完全不触碰剪贴板）
        if let Some(readonly_text) = unsafe { try_read_win32_edit_selection(target_hwnd) } {
            return SelectionCaptureOutcome::Text {
                text: readonly_text,
                source_app,
            };
        }

        // 2. 兜底安全剪贴板路径（全格式无损快照 + 强校验前台切焦与隐私二次确认 + <=180ms 有界等待 + 恢复态隐私隔离还原）
        unsafe {
            // 再次确认目标窗仍非隐私窗（防切窗竞态）
            match inspect_specific_hwnd(target_hwnd, exclude_pid) {
                Some(CaptureWindowGuard::BlockedPrivacy(reason)) => {
                    return SelectionCaptureOutcome::BlockedPrivacy(reason);
                }
                Some(CaptureWindowGuard::Allowed { .. }) => {}
                _ => return SelectionCaptureOutcome::Empty,
            }

            let prev_fg = GetForegroundWindow();
            let backup_formats = match ClipboardGuard::open() {
                Ok(_guard) => snapshot_clipboard_hglobal_formats_locked(),
                Err(e) => return SelectionCaptureOutcome::Failed(e),
            };

            let seq_before = GetClipboardSequenceNumber();
            let _ = SetForegroundWindow(target_hwnd);
            // HIGH-3 ①：短轮询等待系统完成切焦（<=24ms），随后强校验真实前台 == target_hwnd 且再次判定非隐私窗；
            // 未成功切焦或前景窗变为其他/隐私窗时严禁盲发 Ctrl+C！
            let focus_start = Instant::now();
            while focus_start.elapsed() < Duration::from_millis(24) {
                if GetForegroundWindow() == target_hwnd {
                    break;
                }
                std::thread::sleep(Duration::from_millis(6));
            }
            let actual_fg = GetForegroundWindow();
            let actual_fg_guard = inspect_specific_hwnd(actual_fg, exclude_pid);
            if let Err(abort_outcome) = verify_foreground_before_ctrl_c(
                target_hwnd as isize,
                actual_fg as isize,
                actual_fg_guard,
            ) {
                if !prev_fg.is_null() && prev_fg != actual_fg {
                    let _ = SetForegroundWindow(prev_fg);
                }
                return abort_outcome;
            }

            send_ctrl_c_inputs();

            let start = Instant::now();
            let mut changed = false;
            while start.elapsed() < Duration::from_millis(180) {
                if GetClipboardSequenceNumber() != seq_before {
                    changed = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(15));
            }

            // LOW-2：仅在剪贴板确实发生变化时读取并无损还原快照格式（含文本/CF_HDROP/CF_DIB/PNG/HTML）；
            // 未变化时完全不触碰剪贴板，确保用户原有的任意格式零损耗。
            let captured = if changed {
                match ClipboardGuard::open() {
                    Ok(_guard) => {
                        let copied = read_clipboard_unicode_text_locked()
                            .map(|s| truncate_utf8_bytes(&s, MAX_SELECTION_TEXT_BYTES));
                        let _ = EmptyClipboard();
                        apply_clipboard_privacy_isolation_markers_locked();
                        for (fmt, raw_bytes) in &backup_formats {
                            set_clipboard_raw_format_locked(*fmt, raw_bytes);
                        }
                        copied
                    }
                    Err(e) => {
                        if !prev_fg.is_null() && prev_fg != target_hwnd {
                            let _ = SetForegroundWindow(prev_fg);
                        }
                        return SelectionCaptureOutcome::Failed(e);
                    }
                }
            } else {
                None
            };

            if !prev_fg.is_null() && prev_fg != target_hwnd {
                let _ = SetForegroundWindow(prev_fg);
            }

            match captured {
                Some(raw) if !raw.trim().is_empty() => SelectionCaptureOutcome::Text {
                    text: raw.trim().to_string(),
                    source_app,
                },
                _ => SelectionCaptureOutcome::Empty,
            }
        }
    }

    // ── 纯 Win32 GDI 截屏（全量 RAII Drop 守卫，0 句柄泄漏） ──

    unsafe fn resolve_capture_rect(target_hwnd: Option<HWND>) -> Option<(i32, i32, i32, i32)> {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(GetSystemMetrics(SM_CXSCREEN)).max(1);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(GetSystemMetrics(SM_CYSCREEN)).max(1);
        let vr = vx.saturating_add(vw);
        let vb = vy.saturating_add(vh);

        if let Some(hwnd) = target_hwnd {
            let mut rc = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            let got_dwm = DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&mut rc as *mut RECT) as *mut c_void,
                std::mem::size_of::<RECT>() as u32,
            ) == 0;
            let got_rect = got_dwm || GetWindowRect(hwnd, &mut rc) != 0;
            if got_rect {
                let l = rc.left.clamp(vx, vr);
                let t = rc.top.clamp(vy, vb);
                let r = rc.right.clamp(l, vr);
                let b = rc.bottom.clamp(t, vb);
                if (r - l) >= 16 && (b - t) >= 16 {
                    return Some((l, t, r - l, b - t));
                }
            }
        }

        // 兜底主显示器工作区
        let mut work = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            (&mut work as *mut RECT) as *mut c_void,
            0,
        ) != 0
            && (work.right - work.left) >= 16
            && (work.bottom - work.top) >= 16
        {
            return Some((
                work.left,
                work.top,
                work.right - work.left,
                work.bottom - work.top,
            ));
        }

        let pw = GetSystemMetrics(SM_CXSCREEN);
        let ph = GetSystemMetrics(SM_CYSCREEN);
        if pw >= 16 && ph >= 16 {
            Some((0, 0, pw, ph))
        } else {
            None
        }
    }

    pub fn capture_window_or_screen_png_impl(exclude_pid: u32) -> ScreenCaptureOutcome {
        // 唯一入口门：前置隐私窗口硬拦截
        let (target_hwnd, source_app) = match super::inspect_target_window_for_capture(exclude_pid) {
            CaptureWindowGuard::BlockedPrivacy(reason) => {
                return ScreenCaptureOutcome::BlockedPrivacy(reason);
            }
            CaptureWindowGuard::Allowed {
                hwnd, app_label, ..
            } => (Some(hwnd as HWND), app_label),
            CaptureWindowGuard::NoTargetWindow => (None, "桌面工作区".to_string()),
        };

        let Some((x, y, w_i32, h_i32)) = (unsafe { resolve_capture_rect(target_hwnd) }) else {
            return ScreenCaptureOutcome::Failed("无法获取有效截屏物理矩形".to_string());
        };
        let w = (w_i32 as u32).min(MAX_CAPTURE_DIMENSION);
        let h = (h_i32 as u32).min(MAX_CAPTURE_DIMENSION);
        let capture_rect = ScreenRectPx::new(
            x,
            y,
            x.saturating_add(w as i32),
            y.saturating_add(h as i32),
        );

        // HIGH-3 ②：在调用 BitBlt 之前，扫描全屏全部可见外部顶层窗口（含 WS_EX_TOOLWINDOW），
        // 只要任一隐私窗口物理矩形与截屏区域相交，一律硬拒，绝不抓取其像素！
        if let Some(reason) =
            unsafe { find_intersecting_visible_privacy_window_win32(capture_rect, exclude_pid) }
        {
            return ScreenCaptureOutcome::BlockedPrivacy(reason);
        }

        let rgba = unsafe {
            let screen_dc = ScreenDcGuard(GetDC(std::ptr::null_mut()));
            if screen_dc.0.is_null() {
                return ScreenCaptureOutcome::Failed("GetDC 获取屏幕上下文失败".to_string());
            }
            let mem_dc = MemDcGuard(CreateCompatibleDC(screen_dc.0));
            if mem_dc.0.is_null() {
                return ScreenCaptureOutcome::Failed("CreateCompatibleDC 失败".to_string());
            }
            let bmp = BitmapGuard(CreateCompatibleBitmap(screen_dc.0, w as i32, h as i32));
            if bmp.0.is_null() {
                return ScreenCaptureOutcome::Failed("CreateCompatibleBitmap 失败".to_string());
            }
            let old = SelectObject(mem_dc.0, bmp.0 as _);
            let _sel_guard = SelectObjGuard {
                hdc: mem_dc.0,
                old,
            };

            if BitBlt(mem_dc.0, 0, 0, w as i32, h as i32, screen_dc.0, x, y, SRCCOPY) == 0 {
                return ScreenCaptureOutcome::Failed("BitBlt 屏幕抓取失败".to_string());
            }

            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32), // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [std::mem::zeroed()],
            };

            let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
            let lines = GetDIBits(
                mem_dc.0,
                bmp.0,
                0,
                h,
                buf.as_mut_ptr() as *mut c_void,
                &mut bmi,
                DIB_RGB_COLORS,
            );
            if lines == 0 {
                return ScreenCaptureOutcome::Failed("GetDIBits 读取截屏像素失败".to_string());
            }

            // BGRA -> RGBA（截屏结果强制不透明 alpha=255）
            for px in buf.chunks_exact_mut(4) {
                px.swap(0, 2);
                px[3] = 255;
            }
            buf
        };

        // BitBlt 后复检：若截屏瞬间弹出隐私/支付浮窗，立刻丢弃像素硬拒
        if let Some(reason) =
            unsafe { find_intersecting_visible_privacy_window_win32(capture_rect, exclude_pid) }
        {
            return ScreenCaptureOutcome::BlockedPrivacy(reason);
        }

        match encode_rgba_to_png_bounded(w, h, &rgba, MAX_CAPTURE_PNG_BYTES) {
            Ok(bytes) => {
                let ts = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                ScreenCaptureOutcome::Png {
                    bytes,
                    width: w,
                    height: h,
                    filename: format!("capture-{ts}.png"),
                    source_app,
                }
            }
            Err(ScreenCaptureSizeError::TooLarge { bytes, limit }) => {
                ScreenCaptureOutcome::TooLarge { bytes, limit }
            }
            Err(ScreenCaptureSizeError::InvalidDimensions(msg))
            | Err(ScreenCaptureSizeError::EncodeError(msg)) => ScreenCaptureOutcome::Failed(msg),
        }
    }

    // ── Phase 2 安全输出回流：复制正文 & 原生另存为对话框 ──

    pub fn copy_text_to_clipboard_impl(text: &str) -> Result<(), String> {
        let _guard = ClipboardGuard::open()?;
        unsafe {
            if EmptyClipboard() == 0 {
                return Err("EmptyClipboard 清空剪贴板失败".to_string());
            }
            set_clipboard_unicode_text_locked(text)
        }
    }

    pub fn save_text_with_dialog_impl(
        default_name: &str,
        content: &str,
    ) -> Result<Option<PathBuf>, String> {
        // LOW-4：子线程调用 GetSaveFileNameW 前初始化 COM STA，退出作用域 RAII 自动 CoUninitialize
        let _com_sta = ComStaGuard::enter();

        let mut file_buf = vec![0u16; 1024];
        let clean_name: String = default_name
            .trim()
            .chars()
            .filter(|&c| !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0'))
            .take(120)
            .collect();
        let initial = if clean_name.is_empty() {
            "agentsoul-reply.md".to_string()
        } else {
            clean_name
        };
        for (idx, u) in initial.encode_utf16().enumerate() {
            if idx + 1 >= file_buf.len() {
                break;
            }
            file_buf[idx] = u;
        }

        let filter: Vec<u16> = "Markdown 文档 (*.md)\0*.md\0纯文本 (*.txt)\0*.txt\0所有文件 (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();
        let title: Vec<u16> = "另存为 - AgentSoul 安全输出\0".encode_utf16().collect();
        let def_ext: Vec<u16> = "md\0".encode_utf16().collect();

        let mut ofn = OPENFILENAMEW {
            l_struct_size: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwnd_owner: std::ptr::null_mut(),
            h_instance: std::ptr::null_mut(),
            lpstr_filter: filter.as_ptr(),
            lpstr_custom_filter: std::ptr::null_mut(),
            n_max_cust_filter: 0,
            n_filter_index: 1,
            lpstr_file: file_buf.as_mut_ptr(),
            n_max_file: file_buf.len() as u32,
            lpstr_file_title: std::ptr::null_mut(),
            n_max_file_title: 0,
            lpstr_initial_dir: std::ptr::null(),
            lpstr_title: title.as_ptr(),
            flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
            n_file_offset: 0,
            n_file_extension: 0,
            lpstr_def_ext: def_ext.as_ptr(),
            l_cust_data: 0,
            lpfn_hook: std::ptr::null(),
            lp_template_name: std::ptr::null(),
            pv_reserved: std::ptr::null_mut(),
            dw_reserved: 0,
            flags_ex: 0,
        };

        let ok = unsafe { GetSaveFileNameW(&mut ofn) };
        if ok == 0 {
            let err = unsafe { CommDlgExtendedError() };
            if err == 0 {
                return Ok(None); // 用户主动取消
            }
            return Err(format!("打开另存为对话框失败 (code=0x{err:X})"));
        }

        let nul = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
        let chosen = PathBuf::from(String::from_utf16_lossy(&file_buf[..nul]));
        std::fs::write(&chosen, content.as_bytes())
            .map_err(|e| format!("写入目标文件失败 ({}): {e}", chosen.display()))?;
        Ok(Some(chosen))
    }

    pub fn pick_image_with_dialog_impl() -> Result<Option<PathBuf>, String> {
        let _com_sta = ComStaGuard::enter();
        let mut file_buf = vec![0u16; 1024];
        let filter: Vec<u16> =
            "图片文件 (*.png;*.jpg;*.jpeg;*.webp;*.bmp)\0*.png;*.jpg;*.jpeg;*.webp;*.bmp\0所有文件 (*.*)\0*.*\0\0"
                .encode_utf16()
                .collect();
        let title: Vec<u16> = "选择专注模式聊天背景图片\0".encode_utf16().collect();

        let mut ofn = OPENFILENAMEW {
            l_struct_size: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwnd_owner: std::ptr::null_mut(),
            h_instance: std::ptr::null_mut(),
            lpstr_filter: filter.as_ptr(),
            lpstr_custom_filter: std::ptr::null_mut(),
            n_max_cust_filter: 0,
            n_filter_index: 1,
            lpstr_file: file_buf.as_mut_ptr(),
            n_max_file: file_buf.len() as u32,
            lpstr_file_title: std::ptr::null_mut(),
            n_max_file_title: 0,
            lpstr_initial_dir: std::ptr::null(),
            lpstr_title: title.as_ptr(),
            flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
            n_file_offset: 0,
            n_file_extension: 0,
            lpstr_def_ext: std::ptr::null(),
            l_cust_data: 0,
            lpfn_hook: std::ptr::null(),
            lp_template_name: std::ptr::null(),
            pv_reserved: std::ptr::null_mut(),
            dw_reserved: 0,
            flags_ex: 0,
        };

        let ok = unsafe { GetOpenFileNameW(&mut ofn) };
        if ok == 0 {
            let err = unsafe { CommDlgExtendedError() };
            if err == 0 {
                return Ok(None);
            }
            return Err(format!("打开图片选择对话框失败 (code=0x{err:X})"));
        }
        let nul = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
        let chosen = PathBuf::from(String::from_utf16_lossy(&file_buf[..nul]));
        Ok(Some(chosen))
    }

    // ── Phase 3 可选受控输出写回（4 层闸门 + RAII 剪贴板还原 + 仅发 Ctrl+V） ──

    const WRITEBACK_BLOCKED_ELEVATED_MESSAGE: &str =
        "目标窗口为管理员提权进程或受系统保护进程，为安全起见已硬拦截写回";

    /// HIGH-1：通过 `OpenProcess` + `OpenProcessToken` + `GetTokenInformation(TokenElevation)` 判定目标进程是否提权或不可探查（fail-closed）。
    unsafe fn is_process_elevated_or_uninspectable(pid: u32) -> bool {
        if pid == 0 {
            return true;
        }
        let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if hproc.is_null() {
            return true;
        }
        let mut htok: HANDLE = std::ptr::null_mut();
        let tok_ok = OpenProcessToken(hproc, TOKEN_QUERY, &mut htok);
        let _ = CloseHandle(hproc);
        if tok_ok == 0 || htok.is_null() {
            return true;
        }
        let mut elev = TOKEN_ELEVATION {
            token_is_elevated: 0,
        };
        let mut ret_len: u32 = 0;
        let info_ok = GetTokenInformation(
            htok,
            TOKEN_ELEVATION_CLASS,
            (&mut elev as *mut TOKEN_ELEVATION) as *mut c_void,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        let _ = CloseHandle(htok);
        info_ok == 0 || elev.token_is_elevated != 0
    }

    unsafe fn inspect_specific_hwnd_for_writeback(
        hwnd: HWND,
        exclude_pid: u32,
    ) -> Option<WriteBackWindowGuard> {
        if hwnd.is_null()
            || IsWindow(hwnd) == 0
            || IsWindowVisible(hwnd) == 0
            || IsIconic(hwnd) != 0
        {
            return None;
        }
        if is_window_cloaked(hwnd) {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 || pid == exclude_pid {
            return None;
        }
        let (exe_path, proc_name) = query_process_path_and_name(pid);
        let proc_lower = proc_name.to_ascii_lowercase();
        let cls = read_window_class(hwnd);
        if is_ignored_shell_window(&proc_lower, &cls) {
            return None;
        }
        let rect = query_window_physical_rect(hwnd)?;
        let title = read_window_title(hwnd);
        let guard =
            evaluate_window_for_writeback(hwnd as isize, &proc_name, &exe_path, &title, pid);
        // 隐私窗（含 1Password Quick Access 等 WS_EX_TOOLWINDOW 浮窗）优先无条件硬拦
        if matches!(guard, WriteBackWindowGuard::BlockedPrivacy(_)) {
            return Some(guard);
        }

        // 跳过极小辅助窗与普通工具浮窗（避免系统后台 1x1 提权辅助窗误伤正常目标窗）
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex & WS_EX_TOOLWINDOW) != 0 {
            return None;
        }
        if (rect.right - rect.left) < 40 || (rect.bottom - rect.top) < 40 {
            return None;
        }

        if matches!(guard, WriteBackWindowGuard::BlockedHighRisk(_)) {
            return Some(guard);
        }
        if is_process_elevated_or_uninspectable(pid) {
            return Some(WriteBackWindowGuard::BlockedHighRisk(
                WRITEBACK_BLOCKED_ELEVATED_MESSAGE.to_string(),
            ));
        }
        Some(guard)
    }

    unsafe fn evaluate_hwnd_for_writeback_direct(
        hwnd: HWND,
        exclude_pid: u32,
    ) -> Option<WriteBackWindowGuard> {
        if hwnd.is_null() || IsWindow(hwnd) == 0 {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 || pid == exclude_pid {
            return None;
        }
        let (exe_path, proc_name) = query_process_path_and_name(pid);
        let proc_lower = proc_name.to_ascii_lowercase();
        let cls = read_window_class(hwnd);
        let title = read_window_title(hwnd);
        let guard =
            evaluate_window_for_writeback(hwnd as isize, &proc_name, &exe_path, &title, pid);
        if matches!(guard, WriteBackWindowGuard::BlockedPrivacy(_)) {
            return Some(guard);
        }
        if is_ignored_shell_window(&proc_lower, &cls) {
            return None;
        }
        if matches!(guard, WriteBackWindowGuard::BlockedHighRisk(_)) {
            return Some(guard);
        }
        if is_process_elevated_or_uninspectable(pid) {
            return Some(WriteBackWindowGuard::BlockedHighRisk(
                WRITEBACK_BLOCKED_ELEVATED_MESSAGE.to_string(),
            ));
        }
        Some(guard)
    }

    #[allow(dead_code)]
    pub fn inspect_target_window_for_writeback_impl(exclude_pid: u32) -> WriteBackWindowGuard {
        unsafe {
            let fg = GetForegroundWindow();
            if let Some(guard) = inspect_specific_hwnd_for_writeback(fg, exclude_pid) {
                return guard;
            }

            struct FindWriteBackTop {
                exclude_pid: u32,
                result: Option<WriteBackWindowGuard>,
            }
            unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
                let st = &mut *(lp as *mut FindWriteBackTop);
                if let Some(g) = inspect_specific_hwnd_for_writeback(hwnd, st.exclude_pid) {
                    st.result = Some(g);
                    return 0;
                }
                1
            }

            let mut finder = FindWriteBackTop {
                exclude_pid,
                result: None,
            };
            let _ = EnumWindows(Some(cb), (&mut finder as *mut FindWriteBackTop) as LPARAM);
            finder.result.unwrap_or(WriteBackWindowGuard::NoTargetWindow)
        }
    }

    unsafe fn send_ctrl_v_inputs() -> bool {
        let make_key = |vk: u16, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let mut inputs = Vec::with_capacity(6);
        // LOW-2：若物理 Alt / Shift 恰好处于按下态，先释放避免误合成 Ctrl+Alt+V / Ctrl+Shift+V
        if (GetAsyncKeyState(VK_MENU_U16 as i32) as u16 & 0x8000) != 0 {
            inputs.push(make_key(VK_MENU_U16, true));
        }
        if (GetAsyncKeyState(VK_SHIFT_U16 as i32) as u16 & 0x8000) != 0 {
            inputs.push(make_key(VK_SHIFT_U16, true));
        }
        // 安全铁律：仅发送 Ctrl+V，绝不发送 Enter / VK_RETURN，避免误执行命令或自动提交
        inputs.push(make_key(VK_CONTROL, false));
        inputs.push(make_key(0x56, false)); // 'V'
        inputs.push(make_key(0x56, true));
        inputs.push(make_key(VK_CONTROL, true));
        let sent = SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        );
        sent == inputs.len() as u32
    }

    #[allow(dead_code)]
    pub fn write_back_text_to_target_window_impl(
        enabled: bool,
        expected_hwnd: isize,
        clean_text: &str,
    ) -> WriteBackOutcome {
        if !enabled {
            return WriteBackOutcome::Disabled;
        }
        if clean_text.is_empty() {
            return WriteBackOutcome::EmptyText;
        }
        if expected_hwnd == 0 {
            return WriteBackOutcome::TargetChanged(
                "目标窗口句柄为空，已取消受控写回".to_string(),
            );
        }

        let self_pid = std::process::id();
        let target_hwnd = expected_hwnd as HWND;

        unsafe {
            // 切焦前校验：窗口存在可见、非无响应，且非隐私/非高危终端/非提权窗口
            if IsWindow(target_hwnd) == 0
                || IsWindowVisible(target_hwnd) == 0
                || is_window_cloaked(target_hwnd)
            {
                return WriteBackOutcome::TargetChanged(
                    "目标窗口已关闭或不可见，已取消受控写回".to_string(),
                );
            }
            if IsHungAppWindow(target_hwnd) != 0 {
                return WriteBackOutcome::Failed(
                    "目标窗口当前无响应，已取消受控写回以防阻塞".to_string(),
                );
            }
            match evaluate_hwnd_for_writeback_direct(target_hwnd, self_pid) {
                Some(WriteBackWindowGuard::BlockedPrivacy(reason)) => {
                    return WriteBackOutcome::BlockedPrivacy(reason);
                }
                Some(WriteBackWindowGuard::BlockedHighRisk(reason)) => {
                    return WriteBackOutcome::BlockedHighRisk(reason);
                }
                Some(WriteBackWindowGuard::Allowed { .. }) => {}
                Some(WriteBackWindowGuard::NoTargetWindow) | None => {
                    return WriteBackOutcome::TargetChanged(
                        "目标窗口不属于可写回的外部应用，已取消受控写回".to_string(),
                    );
                }
            }

            // 异步还原并切焦至目标窗口，等待 45ms 后二次复核前台句柄（严格 TOCTOU 屏障）
            if IsIconic(target_hwnd) != 0 {
                let _ = ShowWindowAsync(target_hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(target_hwnd);
            std::thread::sleep(Duration::from_millis(45));

            let actual_fg = GetForegroundWindow();
            let actual_fg_guard = evaluate_hwnd_for_writeback_direct(actual_fg, self_pid);
            let target_app = match verify_foreground_before_writeback(
                enabled,
                expected_hwnd,
                actual_fg as isize,
                actual_fg_guard,
            ) {
                Ok(app) => app,
                Err(err_outcome) => return err_outcome,
            };

            // RAII 备份原剪贴板：一旦标记 dirty，无论正常完成或中途返回均自动无损恢复
            let mut backup = match ClipboardBackup::capture() {
                Ok(b) => b,
                Err(e) => return WriteBackOutcome::Failed(e),
            };

            {
                let _clip = match ClipboardGuard::open() {
                    Ok(g) => g,
                    Err(e) => return WriteBackOutcome::Failed(e),
                };
                if EmptyClipboard() == 0 {
                    return WriteBackOutcome::Failed("EmptyClipboard 清空剪贴板失败".to_string());
                }
                backup.mark_dirty();
                if let Err(e) = set_clipboard_unicode_text_locked(clean_text) {
                    return WriteBackOutcome::Failed(e);
                }
                apply_clipboard_privacy_isolation_markers_locked();
            }

            // MEDIUM-2：发送 Ctrl+V 前瞬间再次执行完整前景 + 标题/隐私/提权复核（堵死同 HWND 浏览器切标签页 TOCTOU）
            let pre_paste_fg = GetForegroundWindow();
            if IsHungAppWindow(pre_paste_fg) != 0 {
                return WriteBackOutcome::Failed(
                    "粘贴前瞬间目标窗口无响应，已中止写回并恢复剪贴板".to_string(),
                );
            }
            let pre_paste_guard = evaluate_hwnd_for_writeback_direct(pre_paste_fg, self_pid);
            if let Err(err_outcome) = verify_foreground_before_writeback(
                enabled,
                expected_hwnd,
                pre_paste_fg as isize,
                pre_paste_guard,
            ) {
                return err_outcome;
            }

            if !send_ctrl_v_inputs() {
                return WriteBackOutcome::Failed(
                    "系统安全策略拦截了粘贴输入（目标窗口可能处于高权限态），已恢复剪贴板"
                        .to_string(),
                );
            }
            std::thread::sleep(Duration::from_millis(120));
            backup.restore_now();

            WriteBackOutcome::Written {
                target_app,
                chars: clean_text.chars().count(),
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn openfilenamew_size() -> usize {
        std::mem::size_of::<OPENFILENAMEW>()
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 4. 单元测试（隐私硬拦截、正常放行、8MB/尺寸守卫、结构体 ABI）
// ═════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pet_dropcatcher::detect_image_mime;

    #[test]
    fn phase2_privacy_guard_hard_blocks_password_managers_incognito_and_banking() {
        let privacy_cases = [
            ("keepass.exe", r"C:\Program Files\KeePass\KeePass.exe", "vault.kdbx - KeePass"),
            ("keepassxc.exe", r"C:\Program Files\KeePassXC\KeePassXC.exe", "Passwords"),
            ("1password.exe", r"C:\Users\<USER>\AppData\Local\1Password\1Password.exe", "1Password"),
            ("bitwarden.exe", r"C:\Program Files\Bitwarden\Bitwarden.exe", "Bitwarden"),
            ("msedge.exe", r"C:\Program Files\Edge\msedge.exe", "登录 - InPrivate - Microsoft Edge"),
            ("chrome.exe", r"C:\Program Files\Chrome\chrome.exe", "Incognito - Google Chrome"),
            ("chrome.exe", r"C:\Program Files\Chrome\chrome.exe", "无痕窗口 - Google Chrome"),
            ("firefox.exe", r"C:\Program Files\Firefox\firefox.exe", "Mozilla Firefox (Private Browsing)"),
            ("chrome.exe", r"C:\Program Files\Chrome\chrome.exe", "中国工商银行网上银行 - Google Chrome"),
            ("chrome.exe", r"C:\Program Files\Chrome\chrome.exe", "支付宝收银台 - Google Chrome"),
            ("chrome.exe", r"C:\Program Files\Chrome\chrome.exe", "微信支付确认 - Google Chrome"),
        ];

        for (proc_name, exe_path, title) in privacy_cases {
            let guard = evaluate_window_for_capture(12345, proc_name, exe_path, title, 999);
            assert_eq!(
                guard,
                CaptureWindowGuard::BlockedPrivacy(PRIVACY_BLOCK_MESSAGE.to_string()),
                "隐私/支付/无痕窗口必须被硬拦截: proc={proc_name}, title={title}"
            );
        }
    }

    #[test]
    fn phase2_privacy_guard_allows_normal_work_and_browser_windows() {
        let allowed_cases = [
            ("code.exe", r"C:\Users\<USER>\AppData\Local\Programs\VSCode\Code.exe", "pet_app.rs - Visual Studio Code", "work"),
            ("windowsterminal.exe", r"C:\Windows\System32\WindowsTerminal.exe", "PowerShell", "work"),
            ("chrome.exe", r"C:\Program Files\Chrome\chrome.exe", "Rust Documentation - Google Chrome", "browser"),
            ("notepad.exe", r"C:\Windows\notepad.exe", "notes.txt - Notepad", "other"),
        ];

        for (proc_name, exe_path, title, expected_cat) in allowed_cases {
            match evaluate_window_for_capture(555, proc_name, exe_path, title, 888) {
                CaptureWindowGuard::Allowed { hwnd, category, .. } => {
                    assert_eq!(hwnd, 555);
                    assert_eq!(category, expected_cat);
                }
                other => panic!("普通工作窗应放行: proc={proc_name}, got={other:?}"),
            }
        }
    }

    #[test]
    fn phase2_screenshot_dimension_and_8mb_limit_guards() {
        // 1. 合法小图 -> 编码为标准 PNG 并通过魔数校验
        let mut rgba = vec![0u8; 32 * 24 * 4];
        for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
            px[0] = (i % 251) as u8;
            px[1] = ((i * 7) % 251) as u8;
            px[2] = ((i * 13) % 251) as u8;
            px[3] = 255;
        }
        let png = encode_rgba_to_png_bounded(32, 24, &rgba, MAX_CAPTURE_PNG_BYTES)
            .expect("合法 RGBA 应编码为标准 PNG");
        assert_eq!(detect_image_mime(&png), Some("image/png"));
        assert!(png.len() <= MAX_CAPTURE_PNG_BYTES);

        // 2. 超出字节上限明确返回 TooLarge（绝不静默压缩或降质）
        let err_large = encode_rgba_to_png_bounded(32, 24, &rgba, 64)
            .expect_err("超出上限必须明确拒收");
        assert!(matches!(
            err_large,
            ScreenCaptureSizeError::TooLarge { bytes, limit: 64 } if bytes > 64
        ));

        // 3. 零尺寸 / 越界尺寸 / 长度不匹配全部拒绝
        assert!(matches!(
            encode_rgba_to_png_bounded(0, 24, &[], MAX_CAPTURE_PNG_BYTES),
            Err(ScreenCaptureSizeError::InvalidDimensions(_))
        ));
        assert!(matches!(
            encode_rgba_to_png_bounded(MAX_CAPTURE_DIMENSION + 1, 16, &[], MAX_CAPTURE_PNG_BYTES),
            Err(ScreenCaptureSizeError::InvalidDimensions(_))
        ));
        assert!(matches!(
            encode_rgba_to_png_bounded(32, 24, &rgba[..16], MAX_CAPTURE_PNG_BYTES),
            Err(ScreenCaptureSizeError::InvalidDimensions(_))
        ));

        // 4. 校验 x64 Windows OPENFILENAMEW ABI 结构体大小为精确 152 字节
        #[cfg(all(windows, target_pointer_width = "64"))]
        assert_eq!(
            win32_capture::openfilenamew_size(),
            152,
            "OPENFILENAMEW 在 64 位 Windows 上必须精确为 152 字节"
        );
    }

    #[test]
    fn phase2_high3_rects_intersect_overlapping_privacy_toolwindow_and_ctrl_c_focus_gate() {
        // 1. rects_intersect 几何正确性（重叠为 true，贴边/分离/退化为 false）
        let cap = ScreenRectPx::new(100, 100, 900, 700);
        assert!(rects_intersect(cap, ScreenRectPx::new(850, 200, 1200, 500)));
        assert!(!rects_intersect(cap, ScreenRectPx::new(900, 100, 1400, 700)), "仅贴边不算相交");
        assert!(!rects_intersect(cap, ScreenRectPx::new(1000, 100, 1400, 700)));
        assert!(!rects_intersect(cap, ScreenRectPx::new(200, 200, 200, 300)), "零宽退化矩形不算相交");

        // 2. 分屏右侧有非重叠密码管理器时，截取左侧普通编辑器应放行
        let non_overlap_privacy = vec![VisibleWindowProbe {
            hwnd: 1001,
            rect: ScreenRectPx::new(920, 100, 1500, 700),
            proc_name: "1password.exe".into(),
            exe_path: r"C:\Program Files\1Password\1Password.exe".into(),
            title: "1Password Quick Access".into(),
            pid: 5001,
            is_tool_window: true,
        }];
        assert!(find_intersecting_privacy_window(cap, &non_overlap_privacy).is_none());

        // 3. 带 WS_EX_TOOLWINDOW 的隐私浮窗（1Password Quick Access / 支付确认小窗）只要与截屏矩形相交即硬拦
        let overlap_tool_privacy = vec![
            VisibleWindowProbe {
                hwnd: 1002,
                rect: ScreenRectPx::new(100, 100, 900, 700),
                proc_name: "code.exe".into(),
                exe_path: r"C:\VSCode\Code.exe".into(),
                title: "pet_capture.rs - Visual Studio Code".into(),
                pid: 5002,
                is_tool_window: false,
            },
            VisibleWindowProbe {
                hwnd: 1003,
                rect: ScreenRectPx::new(620, 260, 880, 420),
                proc_name: "1password.exe".into(),
                exe_path: r"C:\Program Files\1Password\1Password.exe".into(),
                title: "1Password".into(),
                pid: 5003,
                is_tool_window: true,
            },
        ];
        assert_eq!(
            find_intersecting_privacy_window(cap, &overlap_tool_privacy).as_deref(),
            Some(PRIVACY_BLOCK_MESSAGE)
        );

        // 4. 分屏/同屏存在 Firefox 隐私模式或微信支付窗口且与截屏区域相交 -> 硬拦
        let overlap_pay = vec![VisibleWindowProbe {
            hwnd: 1004,
            rect: ScreenRectPx::new(500, 400, 1100, 800),
            proc_name: "firefox.exe".into(),
            exe_path: r"C:\Firefox\firefox.exe".into(),
            title: "Mozilla Firefox (Private Browsing)".into(),
            pid: 5004,
            is_tool_window: false,
        }];
        assert_eq!(
            find_intersecting_privacy_window(cap, &overlap_pay).as_deref(),
            Some(PRIVACY_BLOCK_MESSAGE)
        );

        // 5. HIGH-3 ①：Ctrl+C 前台切焦强校验门
        let allowed_target = Some(CaptureWindowGuard::Allowed {
            hwnd: 42,
            app_label: "VS Code".into(),
            category: "work".into(),
        });
        assert!(verify_foreground_before_ctrl_c(42, 42, allowed_target.clone()).is_ok());

        // SetForegroundWindow 失败（实际前台变成 99）-> 严禁盲发 Ctrl+C
        assert!(matches!(
            verify_foreground_before_ctrl_c(42, 99, allowed_target),
            Err(SelectionCaptureOutcome::Failed(_))
        ));

        // 切焦瞬间前景变为隐私窗 -> 直接硬返 BlockedPrivacy
        assert_eq!(
            verify_foreground_before_ctrl_c(
                42,
                77,
                Some(CaptureWindowGuard::BlockedPrivacy(
                    PRIVACY_BLOCK_MESSAGE.to_string()
                ))
            ),
            Err(SelectionCaptureOutcome::BlockedPrivacy(
                PRIVACY_BLOCK_MESSAGE.to_string()
            ))
        );
    }

    #[test]
    fn phase3_writeback_opt_in_gate_rejects_when_disabled() {
        let allowed = Some(WriteBackWindowGuard::Allowed {
            hwnd: 42,
            app_label: "Notepad".into(),
            proc_name: "notepad.exe".into(),
            category: "other".into(),
        });
        assert_eq!(
            verify_foreground_before_writeback(false, 42, 42, allowed),
            Err(WriteBackOutcome::Disabled),
            "enabled=false 时即使前台完全匹配也必须硬拒绝"
        );
        assert_eq!(
            write_back_text_to_target_window(false, 42, "hello world"),
            WriteBackOutcome::Disabled,
            "入口函数在 opt-in 未开启时必须直接返回 Disabled"
        );
        assert!(!WRITEBACK_DISABLED_MESSAGE.is_empty());
        assert_eq!(
            write_back_text_to_target_window(true, 42, " \x00\x1B \r\n\t "),
            WriteBackOutcome::EmptyText,
            "清洗后为空的文本必须返回 EmptyText"
        );
    }

    #[test]
    fn phase3_writeback_hard_blocks_privacy_and_high_risk_terminals_and_admin() {
        // 1. 隐私窗口（密码库 / 无痕 / 支付）一律返回 BlockedPrivacy
        let privacy_cases = [
            ("1password.exe", r"C:\Program Files\1Password\1Password.exe", "1Password"),
            ("keepass.exe", r"C:\Program Files\KeePass\KeePass.exe", "vault.kdbx - KeePass"),
            ("bitwarden.exe", r"C:\Program Files\Bitwarden\Bitwarden.exe", "Bitwarden"),
            ("msedge.exe", r"C:\Program Files\Edge\msedge.exe", "InPrivate - Microsoft Edge"),
            ("chrome.exe", r"C:\Program Files\Chrome\chrome.exe", "Incognito - Google Chrome"),
            ("chrome.exe", r"C:\Program Files\Chrome\chrome.exe", "中国银行网上银行 - Google Chrome"),
        ];
        for (proc_name, exe_path, title) in privacy_cases {
            assert_eq!(
                evaluate_window_for_writeback(101, proc_name, exe_path, title, 500),
                WriteBackWindowGuard::BlockedPrivacy(PRIVACY_BLOCK_MESSAGE.to_string()),
                "隐私窗口必须被写回硬拦截: proc={proc_name}, title={title}"
            );
        }

        // 2. 终端 / Shell / 系统管理工具进程硬返回 BlockedHighRisk
        let terminal_procs = [
            "powershell.exe",
            "PWSH.EXE",
            "cmd.exe",
            "windowsterminal.exe",
            "wt.exe",
            "conhost.exe",
            "bash.exe",
            "wsl.exe",
            "sh.exe",
            "mintty.exe",
            "git-bash.exe",
            "wezterm-gui.exe",
            "alacritty.exe",
            "kitty.exe",
            "hyper.exe",
            "putty.exe",
            "xshell.exe",
            "mobaxterm.exe",
            "regedit.exe",
            "taskmgr.exe",
            "mmc.exe",
            "consent.exe",
            "msiexec.exe",
            "runas.exe",
            "secpol.msc",
            "gpedit.msc",
            "diskpart.exe",
            "netsh.exe",
        ];
        for proc_name in terminal_procs {
            assert!(
                is_high_risk_writeback_process(proc_name, "Normal Title"),
                "高危进程必须命中拦截: {proc_name}"
            );
            assert_eq!(
                evaluate_window_for_writeback(
                    202,
                    proc_name,
                    &format!(r"C:\Tools\{proc_name}"),
                    "Normal Title",
                    600,
                ),
                WriteBackWindowGuard::BlockedHighRisk(
                    WRITEBACK_BLOCKED_TERMINAL_MESSAGE.to_string()
                ),
                "高危终端/系统窗必须返回 BlockedHighRisk: {proc_name}"
            );
        }

        // 3. 含路径的高危进程名及管理员/终端标题硬拦截
        assert!(is_high_risk_writeback_process(
            r"C:\Windows\System32\WindowsPowerShell\v1.0\POWERSHELL.EXE",
            "shell"
        ));
        let elevated_titles = [
            "管理员: 命令提示符",
            "管理员：Windows PowerShell",
            "Administrator: C:\\Windows\\System32\\cmd.exe",
            "Windows PowerShell",
            "命令提示符",
            "Command Prompt",
        ];
        for title in elevated_titles {
            assert!(
                is_high_risk_writeback_process("customhost.exe", title),
                "提权/终端标题必须命中拦截: {title}"
            );
            assert_eq!(
                evaluate_window_for_writeback(203, "customhost.exe", "", title, 601),
                WriteBackWindowGuard::BlockedHighRisk(
                    WRITEBACK_BLOCKED_TERMINAL_MESSAGE.to_string()
                )
            );
        }

        // 4. 隐私判定优先于高危终端判定
        assert_eq!(
            evaluate_window_for_writeback(204, "powershell.exe", "", "1Password Vault", 602),
            WriteBackWindowGuard::BlockedPrivacy(PRIVACY_BLOCK_MESSAGE.to_string())
        );

        // 5. HIGH-1 回归：进程名与路径同时为空（Access Denied / PPL / 提权进程无法读取）必须 fail-closed
        assert!(matches!(
            evaluate_window_for_writeback(205, "", "", "Unknown Elevated App", 603),
            WriteBackWindowGuard::BlockedHighRisk(_)
        ));

        // 6. HIGH-1 回归：仅 exe_path 提供隐私进程路径时同样必须拦截为 BlockedPrivacy
        assert_eq!(
            evaluate_window_for_writeback(
                206,
                "",
                r"C:\Program Files\1Password\1Password.exe",
                "Vault",
                604
            ),
            WriteBackWindowGuard::BlockedPrivacy(PRIVACY_BLOCK_MESSAGE.to_string())
        );

        // 7. HIGH-1 回归：新增终端/提权/远程桌面进程与多格式管理员标题硬拦截
        for proc_name in [
            "openconsole.exe",
            "powershell_ise.exe",
            "conemu.exe",
            "conemu64.exe",
            "tabby.exe",
            "credentialuibroker.exe",
            "mstsc.exe",
            "ssh.exe",
            "sftp.exe",
        ] {
            assert!(matches!(
                evaluate_window_for_writeback(207, proc_name, "", "Normal Window", 605),
                WriteBackWindowGuard::BlockedHighRisk(_)
            ));
        }
        for title in [
            "pet_app.rs - Visual Studio Code [Administrator]",
            "notes.txt - Notepad (Administrator)",
            "notes.txt - 记事本 (管理员)",
            "notes.txt - 记事本（管理员）",
            "编辑 [管理员]",
            "设置 【管理员】",
        ] {
            assert!(matches!(
                evaluate_window_for_writeback(208, "notepad.exe", "", title, 606),
                WriteBackWindowGuard::BlockedHighRisk(_)
            ));
        }
    }

    #[test]
    fn phase3_writeback_allows_normal_editor_browser_and_chat_windows() {
        let allowed_cases = [
            ("notepad.exe", r"C:\Windows\notepad.exe", "notes.txt - Notepad", "other"),
            ("Code.exe", r"C:\Users\<USER>\AppData\Local\Programs\VSCode\Code.exe", "main.rs - Visual Studio Code", "work"),
            ("msedge.exe", r"C:\Program Files\Edge\msedge.exe", "Rust Reference - Microsoft Edge", "browser"),
            ("WeChat.exe", r"C:\Program Files\Tencent\WeChat\WeChat.exe", "微信", "chat"),
        ];
        for (proc_name, exe_path, title, expected_cat) in allowed_cases {
            match evaluate_window_for_writeback(303, proc_name, exe_path, title, 700) {
                WriteBackWindowGuard::Allowed {
                    hwnd,
                    proc_name: got_proc,
                    category,
                    ..
                } => {
                    assert_eq!(hwnd, 303);
                    assert_eq!(got_proc, proc_name.to_ascii_lowercase());
                    assert_eq!(category, expected_cat);
                }
                other => panic!("普通编辑/浏览器/聊天窗应放行: proc={proc_name}, got={other:?}"),
            }
        }
    }

    #[test]
    fn phase3_writeback_toctou_focus_barrier_blocks_swap_and_zero_handles() {
        let allowed_42 = Some(WriteBackWindowGuard::Allowed {
            hwnd: 42,
            app_label: "Notepad".into(),
            proc_name: "notepad.exe".into(),
            category: "other".into(),
        });
        assert_eq!(
            verify_foreground_before_writeback(true, 42, 42, allowed_42),
            Ok("Notepad".to_string())
        );

        // 焦点漂移到其他普通窗口（99 != 42）-> TargetChanged
        let allowed_99 = Some(WriteBackWindowGuard::Allowed {
            hwnd: 99,
            app_label: "VS Code".into(),
            proc_name: "code.exe".into(),
            category: "work".into(),
        });
        assert!(matches!(
            verify_foreground_before_writeback(true, 42, 99, allowed_99),
            Err(WriteBackOutcome::TargetChanged(_))
        ));

        // 焦点瞬间切换到隐私窗 -> BlockedPrivacy
        assert_eq!(
            verify_foreground_before_writeback(
                true,
                42,
                77,
                Some(WriteBackWindowGuard::BlockedPrivacy(
                    PRIVACY_BLOCK_MESSAGE.to_string()
                ))
            ),
            Err(WriteBackOutcome::BlockedPrivacy(
                PRIVACY_BLOCK_MESSAGE.to_string()
            ))
        );

        // 焦点瞬间切换到高危终端 -> BlockedHighRisk
        assert_eq!(
            verify_foreground_before_writeback(
                true,
                42,
                88,
                Some(WriteBackWindowGuard::BlockedHighRisk(
                    WRITEBACK_BLOCKED_TERMINAL_MESSAGE.to_string()
                ))
            ),
            Err(WriteBackOutcome::BlockedHighRisk(
                WRITEBACK_BLOCKED_TERMINAL_MESSAGE.to_string()
            ))
        );

        // 句柄为 0 或未识别窗口 -> TargetChanged
        assert!(matches!(
            verify_foreground_before_writeback(true, 0, 42, None),
            Err(WriteBackOutcome::TargetChanged(_))
        ));
        assert!(matches!(
            verify_foreground_before_writeback(true, 42, 0, None),
            Err(WriteBackOutcome::TargetChanged(_))
        ));
        assert!(matches!(
            verify_foreground_before_writeback(true, 42, 42, None),
            Err(WriteBackOutcome::TargetChanged(_))
        ));
    }

    #[test]
    fn phase3_sanitize_writeback_text_strips_controls_preserves_layout_and_utf8_bounds() {
        // 1. 移除 NUL 与危险控制字节，规范化 \r\n / \r，保留 \n / \t / 缩进 / 中文
        let dirty = "  \x00Hello\x07\x08\x1B[31m\r\n\t你好世界\x0B\x0C\r末行\x7F";
        let clean = sanitize_writeback_text(dirty, MAX_WRITEBACK_TEXT_BYTES);
        assert_eq!(clean, "  Hello[31m\n\t你好世界\n末行");

        // 2. 纯空白或纯控制字符返回空串
        assert_eq!(sanitize_writeback_text(" \t\r\n\x00\x1B\x7F ", 1024), "");
        assert_eq!(sanitize_writeback_text("hello", 0), "");

        // 3. UTF-8 安全字节截断（每个中文 3 字节，8 字节上限应准确截为 2 个汉字 = 6 字节，不破坏边界）
        let cjk = "星灵护航测试";
        let truncated = sanitize_writeback_text(cjk, 8);
        assert_eq!(truncated, "星灵");
        assert!(truncated.len() <= 8);
        assert!(truncated.is_char_boundary(truncated.len()));
    }
}
