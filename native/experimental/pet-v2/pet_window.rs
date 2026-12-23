use std::time::{Duration, Instant};

#[cfg(windows)]
use std::ffi::c_void;

// ═════════════════════════════════════════════════════════════════════════════
// 1. 跨屏物理像素 DPI 锚定 / 负坐标校验 / 同屏全屏避让 / 视口组联合焦点（纯逻辑可无头单测）
// ═════════════════════════════════════════════════════════════════════════════

/// 物理像素矩形（支持多显示器左副屏负坐标，如 `[-2560, 0)`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RectPx {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl RectPx {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn width(self) -> i32 {
        self.right - self.left
    }

    pub const fn height(self) -> i32 {
        self.bottom - self.top
    }

    pub const fn contains_point(self, x: i32, y: i32) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }
}

/// 单个物理显示器的完整工作区与有效 DPI 快照。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorMetrics {
    pub monitor_handle: isize,
    pub monitor: RectPx,
    pub work: RectPx,
    pub dpi_x: u32,
    pub dpi_y: u32,
}

impl MonitorMetrics {
    pub fn scale_x(self) -> f32 {
        (self.dpi_x.max(96) as f32) / 96.0
    }

    pub fn scale_y(self) -> f32 {
        (self.dpi_y.max(96) as f32) / 96.0
    }
}

/// 子视口相对角色主体的物理锚定策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorPlacement {
    /// 轻气泡：优先停靠在角色正上方，顶边超出 `rcWork.top` 时自动下翻至下方
    QuickBubbleTop,
    /// 实心 IME 输入胶囊 / 侧翼：优先停靠在角色右侧，右侧超出 `rcWork.right` 时自动左翻
    WingBeside,
}

/// 跨屏物理像素精确锚定（支持负坐标左副屏、异构 DPI 与 `rcWork` 任务栏避让）：
/// 严禁使用 `px > -2000.0` 等硬编码坐标过滤。
pub fn compute_anchored_physical_rect(
    anchor_rect: RectPx,
    target_size_dp: (f32, f32),
    placement: AnchorPlacement,
    monitor: MonitorMetrics,
    gap_dp: f32,
) -> RectPx {
    let sx = monitor.scale_x();
    let sy = monitor.scale_y();
    let work = monitor.work;
    let work_w = work.width().max(40);
    let work_h = work.height().max(32);
    let w_px = ((target_size_dp.0.max(40.0) * sx).round() as i32).min(work_w);
    let h_px = ((target_size_dp.1.max(32.0) * sy).round() as i32).min(work_h);
    let gap_x = (gap_dp.max(0.0) * sx).round() as i32;
    let gap_y = (gap_dp.max(0.0) * sy).round() as i32;

    let max_x = (work.right - w_px).max(work.left);
    let max_y = (work.bottom - h_px).max(work.top);

    let (raw_x, raw_y) = match placement {
        AnchorPlacement::QuickBubbleTop => {
            let center_x = anchor_rect.left + (anchor_rect.width() - w_px) / 2;
            let above_y = anchor_rect.top - gap_y - h_px;
            let y = if above_y >= work.top {
                above_y
            } else {
                anchor_rect.bottom + gap_y
            };
            (center_x, y)
        }
        AnchorPlacement::WingBeside => {
            let right_x = anchor_rect.right + gap_x;
            let x = if right_x + w_px <= work.right {
                right_x
            } else {
                anchor_rect.left - gap_x - w_px
            };
            let y = anchor_rect.bottom - h_px;
            (x, y)
        }
    };

    let clamped_x = raw_x.clamp(work.left, max_x);
    let clamped_y = raw_y.clamp(work.top, max_y);
    RectPx::new(clamped_x, clamped_y, clamped_x + w_px, clamped_y + h_px)
}

/// 响应 `WM_DPICHANGED` 时的物理尺寸重算（保留左上角锚点，按新旧 DPI 比缩放宽高）。
#[allow(dead_code)]
pub fn rescale_rect_for_dpi_change(suggested_rect: RectPx, old_dpi: u32, new_dpi: u32) -> RectPx {
    let old_d = old_dpi.max(96) as f32;
    let new_d = new_dpi.max(96) as f32;
    let ratio = (new_d / old_d).clamp(0.5, 4.0);
    let w = ((suggested_rect.width().max(1) as f32) * ratio).round() as i32;
    let h = ((suggested_rect.height().max(1) as f32) * ratio).round() as i32;
    RectPx::new(
        suggested_rect.left,
        suggested_rect.top,
        suggested_rect.left + w,
        suggested_rect.top + h,
    )
}

/// 将 egui 逻辑坐标下的角色立绘外接矩形 `draw_rect_dp` 按精确比例映射到 Avatar 物理像素矩形，
/// 使轻气泡与实心输入侧翼紧贴角色本身且免疫 150%/200% DPI 逻辑/物理换算漂移。
pub fn compute_character_physical_rect(
    avatar_win_rect_px: RectPx,
    draw_rect_dp: egui::Rect,
    screen_rect_dp: egui::Rect,
) -> RectPx {
    let sw = screen_rect_dp.width();
    let sh = screen_rect_dp.height();
    let aw = avatar_win_rect_px.width();
    let ah = avatar_win_rect_px.height();
    if sw <= 1.0 || sh <= 1.0 || aw <= 1 || ah <= 1 || !draw_rect_dp.is_positive() {
        return avatar_win_rect_px;
    }
    let scale_x = aw as f32 / sw;
    let scale_y = ah as f32 / sh;
    let left = avatar_win_rect_px.left + ((draw_rect_dp.left() - screen_rect_dp.left()) * scale_x).round() as i32;
    let top = avatar_win_rect_px.top + ((draw_rect_dp.top() - screen_rect_dp.top()) * scale_y).round() as i32;
    let right = avatar_win_rect_px.left + ((draw_rect_dp.right() - screen_rect_dp.left()) * scale_x).round() as i32;
    let bottom = avatar_win_rect_px.top + ((draw_rect_dp.bottom() - screen_rect_dp.top()) * scale_y).round() as i32;
    if right <= left + 8 || bottom <= top + 8 {
        return avatar_win_rect_px;
    }
    RectPx::new(left, top, right, bottom)
}

/// 磨砂玻璃圆角 IME 输入侧翼默认逻辑宽度。
pub const INPUT_WING_WIDTH_DP: f32 = 412.0;
/// 专注模式会话窗默认逻辑尺寸（宽敞舒适、支持拖拽自由缩放）。
pub const FOCUS_WING_DEFAULT_SIZE_DP: [f32; 2] = [560.0, 520.0];
/// 桌宠基准逻辑窗口尺寸（`scale = 1.0` 时）。
pub const AVATAR_BASE_WIDTH_DP: f32 = 420.0;
pub const AVATAR_BASE_HEIGHT_DP: f32 = 620.0;

#[inline]
pub fn clamp_pet_scale(scale: f32) -> f32 {
    if scale.is_finite() {
        scale.clamp(0.60, 1.60)
    } else {
        1.0
    }
}

#[inline]
pub fn clamp_companion_wing_width(width: f32) -> f32 {
    if width.is_finite() {
        width.clamp(320.0, 640.0).round()
    } else {
        INPUT_WING_WIDTH_DP
    }
}

#[inline]
pub fn clamp_focus_wing_size(size: [f32; 2]) -> [f32; 2] {
    let w = if size[0].is_finite() {
        size[0].clamp(440.0, 920.0).round()
    } else {
        FOCUS_WING_DEFAULT_SIZE_DP[0]
    };
    let h = if size[1].is_finite() {
        size[1].clamp(360.0, 840.0).round()
    } else {
        FOCUS_WING_DEFAULT_SIZE_DP[1]
    };
    [w, h]
}

/// 按底部居中脚部锚点计算等比缩放后的 Avatar 物理像素矩形：
/// 严格锁定 `AVATAR_BASE_WIDTH_DP : AVATAR_BASE_HEIGHT_DP` (420:620) Live2D 原始宽高比，
/// 即使在小屏工作区边界也保持等比不变形，并确保角色脚底原地站稳、不跳屏。
pub fn compute_scaled_avatar_rect_px(
    cur_rect: RectPx,
    scale: f32,
    mon: MonitorMetrics,
) -> RectPx {
    let s = clamp_pet_scale(scale);
    let sx = mon.scale_x();
    let sy = mon.scale_y();
    let work = mon.work;
    let max_w = work.width().max(240) as f32;
    let max_h = work.height().max(320) as f32;
    let max_scale_w = max_w / (AVATAR_BASE_WIDTH_DP * sx);
    let max_scale_h = max_h / (AVATAR_BASE_HEIGHT_DP * sy);
    let eff_s = s.min(max_scale_w).min(max_scale_h).max(0.45);
    let w_px = (AVATAR_BASE_WIDTH_DP * eff_s * sx).round().max(180.0) as i32;
    let h_px = (AVATAR_BASE_HEIGHT_DP * eff_s * sy).round().max(266.0) as i32;
    let foot_cx = cur_rect.left + cur_rect.width() / 2;
    let foot_bottom = cur_rect.bottom;
    let max_x = (work.right - w_px).max(work.left);
    let max_y = (work.bottom - h_px).max(work.top);
    let x = (foot_cx - w_px / 2).clamp(work.left, max_x);
    let y = (foot_bottom - h_px).clamp(work.top, max_y);
    RectPx::new(x, y, x + w_px, y + h_px)
}

/// 计算磨砂玻璃 `InputWing` 子视口在不同展开态下的目标逻辑尺寸 `(width_dp, height_dp)`：
/// - 基础态：`412 × 134 dp`
/// - 专注模式会话选择器可见：`+34 dp`
/// - 后台任务状态胶囊可见：`+40 dp`
/// - 待发送附件条可见（`has_staging_tray == true`）：`+52 dp`
/// - 后台回复抽屉平滑展开（`modal_anim ∈ [0, 1]`）：最高 `+226 dp`
pub fn compute_input_wing_logical_size(
    route_b_picker_visible: bool,
    delegation_bar_visible: bool,
    modal_anim: f32,
    has_staging_tray: bool,
) -> (f32, f32) {
    let mut h = 134.0_f32;
    if route_b_picker_visible {
        h += 34.0;
    }
    if delegation_bar_visible {
        h += 40.0;
    }
    if has_staging_tray {
        h += 52.0;
    }
    h += modal_anim.clamp(0.0, 1.0) * 226.0;
    (INPUT_WING_WIDTH_DP, h.round())
}

/// 自适应计算伴聊极简栏 vs 专注大窗的目标逻辑尺寸 `(width_dp, height_dp)`，保证绝不裁切底栏：
/// - 专注模式：直接使用用户可拖拽缩放的 `focus_size`（默认 `560×520`）；
/// - 伴聊极简默认态（全部配置折叠）：仅 `companion_w × 54 dp` 单行磨砂输入胶囊；
/// - 伴聊展开工具/抽屉/附件/写回时按实际区块高度精确累加。
#[allow(clippy::too_many_arguments)]
pub fn compute_adaptive_wing_logical_size(
    is_route_b: bool,
    companion_width: f32,
    focus_size: [f32; 2],
    tools_expanded: bool,
    delegation_bar_visible: bool,
    modal_anim: f32,
    has_staging_tray: bool,
    writeback_extra_h: f32,
    has_status_hint: bool,
) -> (f32, f32) {
    if is_route_b {
        let [fw, fh] = clamp_focus_wing_size(focus_size);
        return (fw, fh);
    }
    let w = clamp_companion_wing_width(companion_width);
    let modal_a = modal_anim.clamp(0.0, 1.0);
    let show_chrome = tools_expanded || modal_a > 0.05 || writeback_extra_h > 0.0;
    let mut h = if show_chrome {
        // 上下留白(22) + 极简顶栏(28) + 间距(10) + 双行磨砂输入胶囊(84)
        144.0_f32
    } else {
        // 极简伴聊单行磨砂输入胶囊：上下留白(18) + 单行胶囊(36)
        54.0_f32
    };
    if delegation_bar_visible && show_chrome {
        h += 48.0;
    }
    if has_staging_tray {
        h += 76.0;
    }
    if writeback_extra_h > 0.0 {
        h += writeback_extra_h;
    }
    if modal_a > 0.01 {
        h += modal_a * 264.0;
    }
    if has_status_hint {
        h += 22.0;
    }
    (w, h.round())
}

/// 清理 `InputWing` 的 Win32 `GWL_STYLE`：剥离 `winit` 默认保留的 `WS_CAPTION | WS_SYSMENU | WS_THICKFRAME` 等标题栏/系统菜单位，
/// 彻底根除开启 `DwmExtendFrameIntoClientArea(-1)` 后 Windows 11 DWM 在右上角绘制红色原生 `[X]` 关闭按钮的问题，
/// 同时保留 `WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS` 与既有 `WS_VISIBLE` 状态。
#[inline]
pub const fn compute_frosted_wing_style(
    cur_style: u32,
    ws_popup: u32,
    ws_clipchildren: u32,
    ws_clipsiblings: u32,
    strip_mask: u32,
) -> u32 {
    (cur_style & !strip_mask) | ws_popup | ws_clipchildren | ws_clipsiblings
}

/// 将 RGBA 打包为 Win32 `ACCENT_POLICY::GradientColor` 所需的 `0xAABBGGRR` 格式。
#[inline]
pub const fn pack_win32_abgr(r: u8, g: u8, b: u8, a: u8) -> u32 {
    ((a as u32) << 24) | ((b as u32) << 16) | ((g as u32) << 8) | (r as u32)
}

/// 将 RGB 打包为 Win32 `COLORREF` (`0x00BBGGRR`)，供 `DWMWA_BORDER_COLOR` 使用。
#[inline]
pub const fn pack_win32_colorref(r: u8, g: u8, b: u8) -> u32 {
    ((b as u32) << 16) | ((g as u32) << 8) | (r as u32)
}

/// 构造实心输入侧翼的物理锚定参考矩形（HIGH-3 ③）：
/// 水平边界严格使用完整 `avatar_win_rect_px`（杜绝 `InputWing` 与透明 `Avatar` 窗左右重叠），
/// 垂直边界沿用角色主体 `char_phys` 使其贴合角色脚部高度。
pub fn compute_wing_anchor_rect(avatar_win_rect_px: RectPx, char_phys: RectPx) -> RectPx {
    RectPx::new(
        avatar_win_rect_px.left,
        char_phys.top,
        avatar_win_rect_px.right,
        char_phys.bottom,
    )
}

/// 计算 Avatar 根视口 `SetWindowPos` 样式同步标志（HIGH-3 ②）：
/// 仅首次初始化时允许调整 Z-order 进驻 `HWND_TOPMOST`，后续切换 `WS_EX_TRANSPARENT` 强制带 `SWP_NOZORDER`，
/// 彻底防止 Avatar 被抬升到 `QuickBubble` / `InputWing` 子视口上方造成 Z-order 倒挂。
pub const fn compute_avatar_style_swp_flags(
    already_initialized: bool,
    swp_nomove: u32,
    swp_nosize: u32,
    swp_noactivate: u32,
    swp_framechanged: u32,
    swp_nozorder: u32,
) -> u32 {
    let base = swp_nomove | swp_nosize | swp_noactivate | swp_framechanged;
    if already_initialized {
        base | swp_nozorder
    } else {
        base
    }
}

/// 将 Win32 `GetCursorPos` 返回的物理像素坐标精确映射到 Avatar `egui` 逻辑坐标系（用于 `DeformGrid::inverse_map_to_uv`），
/// 彻底消除 200% DPI 与负坐标左副屏下的物理/逻辑坐标错位。
pub fn map_physical_cursor_to_logical(
    cursor_px: (i32, i32),
    avatar_win_rect_px: RectPx,
    screen_rect_dp: egui::Rect,
) -> Option<egui::Pos2> {
    let aw = avatar_win_rect_px.width();
    let ah = avatar_win_rect_px.height();
    if aw <= 0 || ah <= 0 || screen_rect_dp.width() <= 0.0 || screen_rect_dp.height() <= 0.0 {
        return None;
    }
    let nx = (cursor_px.0 - avatar_win_rect_px.left) as f32 / aw as f32;
    let ny = (cursor_px.1 - avatar_win_rect_px.top) as f32 / ah as f32;
    if !(-0.25..=1.25).contains(&nx) || !(-0.25..=1.25).contains(&ny) {
        return None;
    }
    Some(egui::pos2(
        screen_rect_dp.left() + nx * screen_rect_dp.width(),
        screen_rect_dp.top() + ny * screen_rect_dp.height(),
    ))
}

/// 按真实多显示器虚拟桌面工作区校验并恢复持久化位置：
/// - 完整支持左副屏负坐标（如 `-3840..0` / `-2560..0`），彻底替代 `px > -2000.0` 误拒缺陷；
/// - 若目标显示器已拔出导致坐标完全落在全部显示器之外，则温和钳位到最近可用显示器的 `rcWork` 内。
pub fn validate_or_clamp_pet_position_against_monitors(
    pos: [f32; 2],
    win_size_px: [i32; 2],
    monitors: &[MonitorMetrics],
) -> Option<[i32; 2]> {
    if !pos[0].is_finite() || !pos[1].is_finite() || monitors.is_empty() {
        return None;
    }
    let px = pos[0].round() as i32;
    let py = pos[1].round() as i32;
    let w = win_size_px[0].max(100);
    let h = win_size_px[1].max(100);
    let cx = px.saturating_add(w / 2);
    let cy = py.saturating_add(h / 2);

    // 1. 若左上角或窗口中心命中任意真实显示器（含任意负坐标左副屏），在所属显示器工作区保留原位
    if let Some(mon) = monitors
        .iter()
        .find(|m| m.monitor.contains_point(cx, cy) || m.monitor.contains_point(px, py))
    {
        let max_x = (mon.work.right - 80).max(mon.work.left);
        let max_y = (mon.work.bottom - 80).max(mon.work.top);
        let min_x = mon.work.left - w + 80;
        let clamped_x = px.clamp(min_x, max_x);
        let clamped_y = py.clamp(mon.work.top - 40, max_y);
        return Some([clamped_x, clamped_y]);
    }

    // 2. 否则说明原副屏已断开，温和钳位到距离最近的可用显示器工作区
    let nearest = monitors.iter().min_by_key(|m| {
        let mx = m.work.left.saturating_add(m.work.width() / 2) as i64;
        let my = m.work.top.saturating_add(m.work.height() / 2) as i64;
        let dx = cx as i64 - mx;
        let dy = cy as i64 - my;
        dx * dx + dy * dy
    })?;
    let max_x = (nearest.work.right - w).max(nearest.work.left);
    let max_y = (nearest.work.bottom - h).max(nearest.work.top);
    Some([
        px.clamp(nearest.work.left, max_x),
        py.clamp(nearest.work.top, max_y),
    ])
}

/// 排除系统桌面壳层进程与窗口类（`explorer.exe` / `Progman` / `WorkerW` / `Shell_TrayWnd`）后，
/// 仅在全屏窗体与 Avatar 处于**同一显示器**时返回 `true`。
pub fn is_same_monitor_fullscreen(
    fg_rect: RectPx,
    fg_proc_lower: &str,
    fg_class: &str,
    fg_monitor: isize,
    avatar_monitor: isize,
    quns_fullscreen: bool,
    monitor_bounds: RectPx,
) -> bool {
    if fg_monitor == 0 || avatar_monitor == 0 || fg_monitor != avatar_monitor {
        return false;
    }
    let proc_trim = fg_proc_lower.trim();
    if proc_trim == "explorer.exe"
        || matches!(
            fg_class,
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        )
    {
        return false;
    }
    if quns_fullscreen {
        return true;
    }
    let mw = monitor_bounds.width().max(1);
    let mh = monitor_bounds.height().max(1);
    let fw = fg_rect.width();
    let fh = fg_rect.height();
    fw >= mw - 4
        && fh >= mh - 4
        && fg_rect.left <= monitor_bounds.left + 4
        && fg_rect.top <= monitor_bounds.top + 4
}

/// 视口组联合焦点判定结果（用于输入胶囊 / 侧翼防误收起）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupFocusDecision {
    FocusedInGroup,
    GracePeriodHold,
    BlurredOutsideGroup,
}

/// `{avatar_hwnd, bubble_hwnd, input_wing_hwnd, settings_hwnd}` 视口组联合焦点判定：
/// 焦点在视口组内任意窗口之间点击切换时绝不误触发失焦收起。
pub fn evaluate_viewport_group_focus(
    foreground_hwnd: isize,
    group_hwnds: &[isize],
    saw_group_focus: bool,
    grace_remaining_sec: f32,
) -> GroupFocusDecision {
    if foreground_hwnd != 0 && group_hwnds.iter().any(|&h| h != 0 && h == foreground_hwnd) {
        return GroupFocusDecision::FocusedInGroup;
    }
    if !saw_group_focus || grace_remaining_sec > 0.0 {
        return GroupFocusDecision::GracePeriodHold;
    }
    GroupFocusDecision::BlurredOutsideGroup
}

/// 透明无激活视口期望 `GWL_EXSTYLE`（用于轻气泡）：
/// 锁定 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`，清除 `WS_EX_APPWINDOW`。
pub const fn compute_non_activating_ex_style(
    cur_ex: u32,
    ws_ex_noactivate: u32,
    ws_ex_toolwindow: u32,
    ws_ex_topmost: u32,
    ws_ex_appwindow: u32,
) -> u32 {
    (cur_ex | ws_ex_noactivate | ws_ex_toolwindow | ws_ex_topmost) & !ws_ex_appwindow
}

/// Avatar 透明本体根视口期望 `GWL_EXSTYLE`：
/// - 始终锁定 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST` 并清除 `WS_EX_APPWINDOW`（永不承接键盘焦点与中文 IME）；
/// - 仅在 `click_through = true` 时启用 `WS_EX_LAYERED | WS_EX_TRANSPARENT`，实化交互时移除穿透位。
#[allow(clippy::too_many_arguments)]
pub const fn compute_avatar_ex_style(
    cur_ex: u32,
    click_through: bool,
    ws_ex_noactivate: u32,
    ws_ex_layered: u32,
    ws_ex_transparent: u32,
    ws_ex_toolwindow: u32,
    ws_ex_topmost: u32,
    ws_ex_appwindow: u32,
) -> u32 {
    let base = compute_non_activating_ex_style(
        cur_ex,
        ws_ex_noactivate,
        ws_ex_toolwindow,
        ws_ex_topmost,
        ws_ex_appwindow,
    );
    if click_through {
        base | ws_ex_layered | ws_ex_transparent
    } else {
        base & !(ws_ex_layered | ws_ex_transparent)
    }
}

/// 实心圆角 IME 输入侧翼期望 `GWL_EXSTYLE`：
/// - 保留 `WS_EX_TOOLWINDOW | WS_EX_TOPMOST`（不占任务栏且置顶）；
/// - 清除 `WS_EX_APPWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT`（确保完整承接键盘焦点与中文 IME 候选框）。
pub const fn compute_solid_wing_ex_style(
    cur_ex: u32,
    ws_ex_toolwindow: u32,
    ws_ex_topmost: u32,
    ws_ex_appwindow: u32,
    ws_ex_noactivate: u32,
    ws_ex_transparent: u32,
) -> u32 {
    (cur_ex | ws_ex_toolwindow | ws_ex_topmost)
        & !(ws_ex_appwindow | ws_ex_noactivate | ws_ex_transparent)
}

// ═════════════════════════════════════════════════════════════════════════════
// 2. 桌宠自主虚化、穿透与自适应降频状态机
// ═════════════════════════════════════════════════════════════════════════════

/// 桌宠自主虚化与穿透状态机
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PetVisibilityMode {
    /// 专注交互态：实体不透明、不穿透，允许打字与摸头/拖拽
    Interactive,
    /// 闲置精简态：收起输入框，柔和半透明，空白像素穿透
    IdleCompact,
    /// 鼠标避让虚化态：高度透明（~22%）+ 开启点击穿透，不挡桌面操作
    GhostAvoid,
    /// 全屏应用静默态：同屏全屏游戏/视频时直接 `SW_HIDE` 隐身降频至 1 Hz
    FullscreenSleep,
}

impl PetVisibilityMode {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Interactive => "在线互动",
            Self::IdleCompact => "静息陪伴",
            Self::GhostAvoid => "避让虚化",
            Self::FullscreenSleep => "全屏静默",
        }
    }
}

/// 桌宠动态帧率档位（避免待机 60 FPS 空转耗电）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PetRepaintCadence {
    /// 60 FPS：吐字口型、编舞、眨眼瞬间、拖拽、过渡淡入
    Active60Fps,
    /// ~15 FPS：闲置呼吸等待
    Idle15Fps,
    /// ~6 FPS：虚化避让或小憩低功耗态
    Ghost6Fps,
    /// 1 Hz：全屏静默，仅低频探测退出全屏
    PausedFullscreen,
}

impl PetRepaintCadence {
    pub fn interval(self) -> Duration {
        match self {
            Self::Active60Fps => Duration::from_millis(16),
            Self::Idle15Fps => Duration::from_millis(66),
            Self::Ghost6Fps => Duration::from_millis(160),
            Self::PausedFullscreen => Duration::from_millis(1000),
        }
    }
}

/// 外部环境采样快照（由 Win32 底层或单测注入）
#[derive(Debug, Clone, Copy, Default)]
pub struct PetEnvSample {
    /// 光标当前是否位于 Avatar 窗口物理矩形内
    pub cursor_in_window: bool,
    /// 光标相对 Avatar 窗口的归一化位置 (0.0..=1.0, 0.0..=1.0)
    pub cursor_norm: Option<(f32, f32)>,
    /// 光标物理像素坐标（`GetCursorPos`，支持负坐标左副屏）
    pub cursor_px: Option<(i32, i32)>,
    /// Avatar 窗口物理像素矩形（`GetWindowRect`，与 `cursor_px` 同一坐标系）
    pub avatar_rect_px: Option<RectPx>,
    /// 光标当前是否位于已展开的实心输入侧翼 / 轻气泡子视口内
    pub cursor_in_input_wing: bool,
    /// 真实像素 Alpha 轮廓命中结果（`AlphaSilhouetteHitTester` 输出）；
    /// `Some(hit)` 时优先采用，`None` 时（仅贴图尚未加载完成或旧单测）回退旧矩形兜底。
    pub alpha_silhouette_hit: Option<bool>,
    /// 用户是否正按住临时实化键（默认 Alt）
    pub alt_held: bool,
    /// 同显示器前台是否存在非桌面壳层的全屏独占应用
    pub fullscreen_busy: bool,
    /// 视口组是否拥有系统前台焦点（兼容无 HWND 注入的单测）
    pub window_focused: bool,
    /// 系统当前真实前台窗口 HWND
    pub foreground_hwnd: isize,
    /// 当前桌宠视口组 HWND 列表 `{avatar, bubble, input_wing, settings}`
    pub viewport_group_hwnds: [isize; 4],
}

/// 纯逻辑桌宠虚化、穿透与自适应降频控制器（100% 脱离 HWND，可在无头单测中验证）
#[derive(Debug, Clone)]
pub struct PetWindowController {
    pub mode: PetVisibilityMode,
    pub auto_avoid_cursor: bool,
    pub hide_on_fullscreen: bool,
    pub idle_opacity: f32,
    pub ghost_opacity: f32,
    pub current_opacity: f32,
    pub click_through: bool,
    pub input_open: bool,
    pub modal_pinned: bool,
    pub staging_pinned: bool,
    pub settings_open: bool,
    pub voice_active: bool,
    pub idle_seconds: f32,
    ghost_leave_grace: f32,
    input_idle_seconds: f32,
    input_open_grace: f32,
    input_saw_focus: bool,
    alt_hover_grace: f32,
    pub last_env: PetEnvSample,
}

impl Default for PetWindowController {
    fn default() -> Self {
        Self {
            mode: PetVisibilityMode::IdleCompact,
            auto_avoid_cursor: true,
            hide_on_fullscreen: false,
            idle_opacity: 0.80,
            ghost_opacity: 0.22,
            current_opacity: 0.80,
            click_through: false,
            input_open: false,
            modal_pinned: false,
            staging_pinned: false,
            settings_open: false,
            voice_active: false,
            idle_seconds: 15.0,
            ghost_leave_grace: 0.0,
            input_idle_seconds: 0.0,
            input_open_grace: 0.0,
            input_saw_focus: false,
            alt_hover_grace: 0.0,
            last_env: PetEnvSample::default(),
        }
    }
}

impl PetWindowController {
    /// 用户触发主动交互（热键唤起、托盘点击、发消息、开设置）→ 立即实化，仅角色轮廓不穿透（留白保持穿透）。
    pub fn mark_interaction(&mut self) {
        self.idle_seconds = 0.0;
        self.ghost_leave_grace = 0.0;
        if self.mode != PetVisibilityMode::FullscreenSleep {
            self.mode = PetVisibilityMode::Interactive;
            self.click_through = !Self::is_cursor_on_character(self.last_env);
        }
    }

    /// 输入框内有真实操作（键入文字、点击按钮）时刷新无操作计时。
    pub fn touch_input_activity(&mut self) {
        self.input_idle_seconds = 0.0;
        self.idle_seconds = 0.0;
    }

    /// 发送消息后小幅推进无操作计时：若切走秒收起，留在本窗无追问则回复完约 4~5 秒自动回退。
    pub fn mark_message_sent(&mut self) {
        self.input_idle_seconds = 2.0;
        self.idle_seconds = 0.0;
    }

    /// 打开或聚焦速聊输入框，强制进入实体交互态。
    pub fn open_input(&mut self) {
        self.input_open = true;
        self.input_idle_seconds = 0.0;
        self.input_open_grace = 0.65;
        self.input_saw_focus = false;
        self.mark_interaction();
    }

    /// 关闭速聊输入框并立即回退到静息/虚化状态，绝不拖延卡在交互态。
    pub fn close_input(&mut self) {
        self.input_open = false;
        self.input_idle_seconds = 0.0;
        self.input_open_grace = 0.0;
        self.input_saw_focus = false;
        self.alt_hover_grace = 0.0;
        if !self.settings_open && !(self.last_env.cursor_in_window && self.last_env.alt_held) {
            self.idle_seconds = 15.0;
            let cursor_on_avatar = self
                .last_env
                .alpha_silhouette_hit
                .unwrap_or(self.last_env.cursor_in_window);
            if self.auto_avoid_cursor && cursor_on_avatar {
                self.mode = PetVisibilityMode::GhostAvoid;
                self.click_through = true;
                self.ghost_leave_grace = 0.45;
            } else if self.mode != PetVisibilityMode::FullscreenSleep {
                self.mode = PetVisibilityMode::IdleCompact;
                self.click_through =
                    self.auto_avoid_cursor || !Self::is_cursor_on_character(self.last_env);
            }
        }
    }

    /// 切换速聊输入框显隐，返回切换后是否处于打开状态。
    pub fn toggle_input(&mut self) -> bool {
        if self.input_open {
            self.close_input();
            false
        } else {
            self.open_input();
            true
        }
    }

    /// 实心输入侧翼/工具坞在主动呼出输入框、柔接管面板展开、按住 Alt 悬停于视口组、或处于 Alt 滑入侧翼的宽限期内保持可见（HIGH-2）。
    pub fn should_show_dock(&self) -> bool {
        self.input_open
            || self.modal_pinned
            || self.alt_hover_grace > 0.0
            || ((self.last_env.cursor_in_window || self.last_env.cursor_in_input_wing)
                && self.last_env.alt_held)
    }

    /// 贴图尚未加载完成时的兜底矩形命中（正常加载后由 `PetEnvSample::alpha_silhouette_hit` 真实像素掩码接管）。
    pub fn is_cursor_in_character_silhouette(norm: Option<(f32, f32)>) -> bool {
        let Some((nx, ny)) = norm else {
            return false;
        };
        (0.18..=0.82).contains(&nx) && (0.28..=0.89).contains(&ny)
    }

    /// 优先使用 `AlphaSilhouetteHitTester` 真实像素双阈值掩码结果，仅在贴图未就绪时回退旧矩形兜底。
    pub fn is_cursor_on_character(env: PetEnvSample) -> bool {
        match env.alpha_silhouette_hit {
            Some(hit) => hit,
            None => Self::is_cursor_in_character_silhouette(env.cursor_norm),
        }
    }

    /// 推进一帧虚化/穿透状态机并返回平滑后的目标不透明度与自适应降频档位。
    pub fn step(
        &mut self,
        dt: f32,
        env: PetEnvSample,
        streaming: bool,
        has_active_bubble: bool,
        live2d_active: bool,
        live2d_sleepy: bool,
    ) -> PetRepaintCadence {
        let step_dt = dt.clamp(0.001, 0.25);
        self.last_env = env;

        // 0. 维护 Alt 悬停松手宽限（HIGH-2：跨过 Avatar 与侧翼 10dp 间隙时按 3x 平滑衰减而非瞬时清零；
        //    滑入侧翼面板后维持停留宽限供点击按钮或点击输入框升级为 open_input）
        let cursor_in_group = env.cursor_in_window || env.cursor_in_input_wing;
        if cursor_in_group && env.alt_held {
            self.alt_hover_grace = 0.85;
        } else if env.cursor_in_input_wing && self.alt_hover_grace > 0.0 {
            self.alt_hover_grace = (self.alt_hover_grace - step_dt * 0.35).max(0.35);
        } else if !cursor_in_group {
            self.alt_hover_grace = (self.alt_hover_grace - step_dt * 3.0).max(0.0);
        } else if self.alt_hover_grace > 0.0 {
            self.alt_hover_grace = (self.alt_hover_grace - step_dt).max(0.0);
        }

        // 0.5 输入侧翼自动回退机制：视口组联合焦点失焦秒退 / 闲置超时自动收起
        if self.input_open {
            self.input_open_grace = (self.input_open_grace - step_dt).max(0.0);

            let has_real_group = env.viewport_group_hwnds.iter().any(|&h| h != 0);
            let focus_decision = if has_real_group {
                evaluate_viewport_group_focus(
                    env.foreground_hwnd,
                    &env.viewport_group_hwnds,
                    self.input_saw_focus,
                    self.input_open_grace,
                )
            } else {
                let synthetic_fg = if env.window_focused { 1isize } else { 0isize };
                evaluate_viewport_group_focus(
                    synthetic_fg,
                    &[1isize],
                    self.input_saw_focus,
                    self.input_open_grace,
                )
            };

            let group_focused = matches!(focus_decision, GroupFocusDecision::FocusedInGroup);
            if group_focused {
                self.input_saw_focus = true;
            }

            if !self.settings_open && !self.modal_pinned && !self.staging_pinned {
                // 切去视口组之外的其他应用（曾经获得组内焦点后离开视口组）→ 立即收起输入侧翼
                if focus_decision == GroupFocusDecision::BlurredOutsideGroup {
                    self.close_input();
                } else if streaming {
                    // 用户留在视口组内看回复时保持打开，回复完毕再计无操作倒计时
                    self.input_idle_seconds = 0.0;
                } else {
                    self.input_idle_seconds += step_dt;
                    let lost_without_focus = self.input_open_grace <= 0.0
                        && !self.input_saw_focus
                        && !group_focused
                        && !cursor_in_group
                        && self.input_idle_seconds >= 5.0;
                    let idle_outside = !cursor_in_group && self.input_idle_seconds >= 7.0;
                    let idle_too_long = self.input_idle_seconds >= 12.0;
                    if lost_without_focus || idle_outside || idle_too_long {
                        self.close_input();
                    }
                }
            }
        }

        // 1. 同显示器全屏应用静默优先（全屏游戏 / 全屏视频零打扰；主动说话时例外）
        if self.hide_on_fullscreen
            && env.fullscreen_busy
            && !self.input_open
            && !self.modal_pinned
            && !self.staging_pinned
            && !self.settings_open
            && !self.voice_active
        {
            self.mode = PetVisibilityMode::FullscreenSleep;
            self.click_through = true;
            self.current_opacity = 0.0;
            return PetRepaintCadence::PausedFullscreen;
        } else if self.mode == PetVisibilityMode::FullscreenSleep {
            self.mode = PetVisibilityMode::IdleCompact;
            self.current_opacity = self.idle_opacity * 0.5;
        }

        // 2. 强制交互保护：输入框打开、柔接管面板展开、暂存闸门钉住、按住说话中、或用户按住临时实化键移入视口组 / 跨间隙宽限期
        let alt_dock_active = (cursor_in_group && env.alt_held) || self.alt_hover_grace > 0.0;
        let interactive_pinned = self.input_open
            || self.modal_pinned
            || self.staging_pinned
            || self.voice_active
            || alt_dock_active;
        if interactive_pinned {
            self.idle_seconds = 0.0;
            self.ghost_leave_grace = 0.0;
            self.mode = PetVisibilityMode::Interactive;
            // HIGH-3 ①：即使处于交互态，Avatar 根视口也仅在光标命中真实角色实体轮廓时关闭穿透，
            // 顶部气泡留白区与四周透明留白始终保持 click_through = true，绝不吞掉子视口或桌面点击！
            self.click_through = !Self::is_cursor_on_character(env);
        } else {
            self.idle_seconds += step_dt;

            // 3. 开启自动避让时：鼠标未按 Alt 移入角色轮廓 → 自动虚化 + 点击穿透，不挡底层操作
            let cursor_hits_avatar = env.alpha_silhouette_hit.unwrap_or(env.cursor_in_window);
            if self.auto_avoid_cursor && cursor_hits_avatar {
                self.mode = PetVisibilityMode::GhostAvoid;
                self.click_through = true;
                self.ghost_leave_grace = 0.18;
            } else if self.mode == PetVisibilityMode::GhostAvoid {
                self.ghost_leave_grace = (self.ghost_leave_grace - step_dt).max(0.0);
                if self.ghost_leave_grace <= 0.001 {
                    self.mode = if self.idle_seconds >= 10.0 {
                        PetVisibilityMode::IdleCompact
                    } else {
                        PetVisibilityMode::Interactive
                    };
                }
            } else if self.idle_seconds >= 10.0 && !has_active_bubble {
                self.mode = PetVisibilityMode::IdleCompact;
            }

            // 4. 计算 Avatar 穿透位：
            //    - 开启自动避让时：非强交互态下全时零延迟穿透；
            //    - 关闭自动避让时：按真实像素 Alpha 轮廓掩码精确穿透透明留白、命中实色发丝/躯干。
            self.click_through = if self.auto_avoid_cursor {
                true
            } else {
                match self.mode {
                    PetVisibilityMode::FullscreenSleep | PetVisibilityMode::GhostAvoid => true,
                    PetVisibilityMode::Interactive => !Self::is_cursor_on_character(env),
                    PetVisibilityMode::IdleCompact => !Self::is_cursor_on_character(env),
                }
            };
        }

        // 5. 非对称平滑透明度曲线：虚化快速让位（~120ms），恢复清晰舒缓渐变（~0.8s）
        let target_opacity = match self.mode {
            PetVisibilityMode::Interactive => 1.0,
            PetVisibilityMode::IdleCompact => self.idle_opacity.clamp(0.35, 1.0),
            PetVisibilityMode::GhostAvoid => self.ghost_opacity.clamp(0.10, 0.55),
            PetVisibilityMode::FullscreenSleep => 0.0,
        };
        let fading_out = target_opacity < self.current_opacity;
        let (speed, max_step_dt) = if fading_out {
            (18.0_f32, 0.06_f32)
        } else {
            (3.4_f32, 0.033_f32)
        };
        let lerp_dt = step_dt.min(max_step_dt);
        let lerp_rate = 1.0 - (-lerp_dt * speed).exp();
        self.current_opacity += (target_opacity - self.current_opacity) * lerp_rate;
        let opacity_moving = (target_opacity - self.current_opacity).abs() > 0.005;
        if !opacity_moving {
            self.current_opacity = target_opacity;
        }

        // 6. 四档自适应降频调度
        let leaving_ghost = !env.cursor_in_window && self.ghost_leave_grace > 0.0;
        if opacity_moving
            || leaving_ghost
            || live2d_active
            || streaming
            || self.voice_active
            || self.input_open
            || self.settings_open
            || self.alt_hover_grace > 0.0
        {
            PetRepaintCadence::Active60Fps
        } else if self.mode == PetVisibilityMode::GhostAvoid || live2d_sleepy {
            PetRepaintCadence::Ghost6Fps
        } else {
            PetRepaintCadence::Idle15Fps
        }
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 3. Win32 多视口精确 HWND 绑定、DWM 圆角、PerMonitorV2 DPI 与同屏全屏桥接
// ═════════════════════════════════════════════════════════════════════════════

/// 兼容旧签名的穿透位计算纯函数（保留既有单测兼容）。
#[allow(dead_code)]
pub fn compute_desired_pet_ex_style(
    cur_ex: u32,
    click_through: bool,
    ws_ex_layered: u32,
    ws_ex_transparent: u32,
    ws_ex_toolwindow: u32,
    ws_ex_appwindow: u32,
) -> u32 {
    let mut next = (cur_ex | ws_ex_toolwindow) & !ws_ex_appwindow;
    if click_through {
        next |= ws_ex_layered | ws_ex_transparent;
    } else {
        next &= !(ws_ex_layered | ws_ex_transparent);
    }
    next
}

/// 同步结果：告知调用方是否发现 Avatar 底层真实穿透位偏离（例如被 winit 覆写），以便同步 `ViewportCommand::MousePassthrough`
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Win32StyleSyncReport {
    pub passthrough_desynced: bool,
    pub style_updated: bool,
}

/// 判定透明 WGL 叠加窗口（`QuickBubble` / `Avatar`）当前帧是否可以安全开启 `WS_EX_LAYERED | WS_EX_TRANSPARENT`：
/// - Win32 规范要求：对从未显示或处于 `SW_HIDE` 的窗口提前挂上 `WS_EX_LAYERED`（且未调用 `SetLayeredWindowAttributes`）
///   会导致 DWM 将其合成透明度初始化为 0（整窗隐形）；
/// - 因此仅允许在窗口已可见（`visible == true`）且已完成至少数帧可见 WGL 交换（`warmup_frames == 0`）后才启用穿透位。
#[inline]
pub const fn compute_layered_passthrough_ready(
    visible: bool,
    warmup_frames: u8,
    desired_click_through: bool,
) -> bool {
    visible && warmup_frames == 0 && desired_click_through
}

/// `QuickBubble` / `Avatar` 由隐藏转为可见后等待 DWM 完成可见 WGL 表面合成的预热帧数（约 50ms @ 60fps）。
pub const LAYERED_SHOW_WARMUP_FRAMES: u8 = 3;

/// Win32 桌宠多视口原生桥接：
/// - 通过 `EnumThreadWindows(GetCurrentThreadId())` + PID + 精确标题区分绑定 `{avatar, bubble, input_wing, settings}`；
/// - 仅对 `avatar_hwnd` 切换 `WS_EX_TRANSPARENT | WS_EX_LAYERED`，永不误伤子视口；
/// - 透明本体与轻气泡严格锁定 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`；
/// - 实心输入侧翼启用 Win11 `DwmSetWindowAttribute(DWMWA_WINDOW_CORNER_PREFERENCE=33, DWMWCP_ROUND=2)`。
pub struct Win32PetWindowBridge {
    avatar_hwnd: isize,
    bubble_hwnd: isize,
    input_wing_hwnd: isize,
    settings_hwnd: isize,
    avatar_style_applied: bool,
    bubble_style_applied: bool,
    wing_style_applied: bool,
    settings_style_applied: bool,
    wing_acrylic_active: bool,
    wing_backdrop_theme: Option<crate::theme::ThemeId>,
    last_click_through: Option<bool>,
    last_bubble_click_through: Option<bool>,
    bubble_passthrough_warmup: u8,
    avatar_passthrough_warmup: u8,
    last_avatar_scale: Option<f32>,
    avatar_visible: bool,
    bubble_visible: bool,
    input_wing_visible: bool,
    last_bubble_rect: Option<RectPx>,
    last_wing_rect: Option<RectPx>,
    last_cursor_poll: Instant,
    last_fullscreen_poll: Instant,
    cached_env: PetEnvSample,
}

impl Default for Win32PetWindowBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl Win32PetWindowBridge {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            avatar_hwnd: 0,
            bubble_hwnd: 0,
            input_wing_hwnd: 0,
            settings_hwnd: 0,
            avatar_style_applied: false,
            bubble_style_applied: false,
            wing_style_applied: false,
            settings_style_applied: false,
            wing_acrylic_active: false,
            wing_backdrop_theme: None,
            last_click_through: None,
            last_bubble_click_through: None,
            bubble_passthrough_warmup: 0,
            avatar_passthrough_warmup: 0,
            last_avatar_scale: None,
            avatar_visible: true,
            bubble_visible: false,
            input_wing_visible: false,
            last_bubble_rect: None,
            last_wing_rect: None,
            last_cursor_poll: now - Duration::from_secs(1),
            last_fullscreen_poll: now - Duration::from_secs(2),
            cached_env: PetEnvSample::default(),
        }
    }

    /// 进程级幂等兜底开启 `PerMonitorV2` DPI 感知（与 `build.rs` 内嵌应用清单双保险）。
    pub fn enable_per_monitor_v2_dpi() {
        #[cfg(windows)]
        win32_ffi::enable_per_monitor_v2_dpi();
    }

    pub fn avatar_hwnd(&self) -> isize {
        self.avatar_hwnd
    }

    pub fn has_input_wing_hwnd(&self) -> bool {
        self.input_wing_hwnd != 0
    }

    pub fn wing_acrylic_active(&self) -> bool {
        self.wing_acrylic_active
    }

    pub fn is_layered_warming_up(&self) -> bool {
        self.bubble_passthrough_warmup > 0 || self.avatar_passthrough_warmup > 0
    }

    /// 推进 Avatar 显隐恢复预热帧，确保 `FullscreenSleep` 恢复可见后先完成可见 WGL 帧合成再挂 `WS_EX_LAYERED`。
    pub fn resolve_avatar_click_through(&mut self, desired_click_through: bool) -> bool {
        if self.avatar_visible && self.avatar_passthrough_warmup > 0 {
            self.avatar_passthrough_warmup -= 1;
        }
        compute_layered_passthrough_ready(
            self.avatar_visible,
            self.avatar_passthrough_warmup,
            desired_click_through,
        )
    }

    /// 主题切换时实时同步输入侧翼的 Win11 Acrylic 磨砂玻璃色调与微光边框。
    pub fn sync_wing_backdrop_theme(&mut self, theme: crate::theme::ThemeId) {
        if self.wing_backdrop_theme == Some(theme) && self.wing_style_applied {
            return;
        }
        #[cfg(windows)]
        {
            if win32_ffi::is_valid_hwnd(self.input_wing_hwnd) {
                self.wing_acrylic_active =
                    win32_ffi::apply_frosted_wing_style_and_acrylic(self.input_wing_hwnd, theme);
                self.wing_style_applied = true;
                self.wing_backdrop_theme = Some(theme);
            }
        }
        #[cfg(not(windows))]
        {
            self.wing_backdrop_theme = Some(theme);
        }
    }

    pub fn group_hwnds(&self) -> [isize; 4] {
        [
            self.avatar_hwnd,
            self.bubble_hwnd,
            self.input_wing_hwnd,
            self.settings_hwnd,
        ]
    }

    /// 基于当前 GUI 线程 `EnumThreadWindows + PID + 精确标题` 绑定全部 4 个视口 HWND，
    /// 并立刻锁定各自原生 Win32 样式（彻底杜绝模糊标题枚举误给子视口加 `WS_EX_TRANSPARENT`）。
    pub fn bind_viewport_hwnds(
        &mut self,
        avatar_title: &str,
        bubble_title: &str,
        input_wing_title: &str,
        settings_title: &str,
        settings_open: bool,
    ) {
        #[cfg(windows)]
        {
            if !win32_ffi::is_valid_hwnd(self.avatar_hwnd) {
                self.avatar_hwnd = win32_ffi::find_exact_thread_hwnd(avatar_title);
                self.avatar_style_applied = false;
                if self.avatar_hwnd != 0 {
                    let _ = win32_ffi::lock_non_activating_topmost_style(self.avatar_hwnd);
                }
            }
            if !win32_ffi::is_valid_hwnd(self.bubble_hwnd) {
                self.bubble_hwnd = win32_ffi::find_exact_thread_hwnd(bubble_title);
                self.bubble_style_applied = false;
                self.last_bubble_click_through = None;
                self.last_bubble_rect = None;
            }
            if self.bubble_hwnd != 0 && !self.bubble_style_applied {
                let _ = win32_ffi::lock_non_activating_topmost_style(self.bubble_hwnd);
                // 严禁对尚未显示的隐藏 WGL 子视口提前附加 WS_EX_LAYERED，否则 DWM 会以 alpha=0 整窗隐形；
                // 先确保关闭 WS_EX_LAYERED 并开启 DWM 像素级透明，待真正显示并渲染预热帧后再由 sync_bubble_click_through 开启穿透。
                let _ = win32_ffi::set_layered_click_through(self.bubble_hwnd, false);
                let _ = win32_ffi::enable_dwm_per_pixel_transparency(self.bubble_hwnd);
                self.last_bubble_click_through = Some(false);
                self.bubble_passthrough_warmup = 0;
                self.bubble_style_applied = true;
            }

            if !win32_ffi::is_valid_hwnd(self.input_wing_hwnd) {
                self.input_wing_hwnd = win32_ffi::find_exact_thread_hwnd(input_wing_title);
                self.wing_style_applied = false;
                self.wing_acrylic_active = false;
                self.wing_backdrop_theme = None;
                self.last_wing_rect = None;
            }
            if self.input_wing_hwnd != 0 && !self.wing_style_applied {
                let theme = crate::theme::active_theme();
                self.wing_acrylic_active =
                    win32_ffi::apply_frosted_wing_style_and_acrylic(self.input_wing_hwnd, theme);
                self.wing_style_applied = true;
                self.wing_backdrop_theme = Some(theme);
            }

            if settings_open {
                if !win32_ffi::is_valid_hwnd(self.settings_hwnd) {
                    self.settings_hwnd = win32_ffi::find_exact_thread_hwnd(settings_title);
                    self.settings_style_applied = false;
                }
                if self.settings_hwnd != 0 && !self.settings_style_applied {
                    let _ = win32_ffi::apply_dark_rounded_chrome(self.settings_hwnd);
                    self.settings_style_applied = true;
                }
            } else if self.settings_hwnd != 0 && !win32_ffi::is_valid_hwnd(self.settings_hwnd) {
                self.settings_hwnd = 0;
                self.settings_style_applied = false;
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (
                avatar_title,
                bubble_title,
                input_wing_title,
                settings_title,
                settings_open,
            );
        }
    }

    /// 按需 20Hz 采样物理像素光标、视口组联合前台焦点、临时实化热键，及 1Hz 同显示器全屏检测。
    pub fn sample_environment(
        &mut self,
        interact_hotkey: crate::pet_hotkeys::KeyBinding,
    ) -> PetEnvSample {
        let now = Instant::now();
        let poll_cursor = now.duration_since(self.last_cursor_poll) >= Duration::from_millis(50);
        let poll_fs = now.duration_since(self.last_fullscreen_poll) >= Duration::from_millis(1000);

        #[cfg(windows)]
        {
            if poll_cursor {
                self.last_cursor_poll = now;
                let (in_win, norm, cursor_px, avatar_rect_px) = if self.avatar_hwnd != 0 {
                    win32_ffi::query_cursor_relative_to_hwnd(self.avatar_hwnd)
                } else {
                    (false, None, None, None)
                };
                let in_wing = cursor_px
                    .map(|(cx, cy)| {
                        let hit_wing = self.input_wing_visible
                            && win32_ffi::is_point_in_hwnd(self.input_wing_hwnd, cx, cy);
                        let bubble_interactive = !self.last_bubble_click_through.unwrap_or(true);
                        let hit_bubble = self.bubble_visible
                            && bubble_interactive
                            && win32_ffi::is_point_in_hwnd(self.bubble_hwnd, cx, cy);
                        hit_wing || hit_bubble
                    })
                    .unwrap_or(false);

                let fg = win32_ffi::foreground_hwnd_id();
                let group = self.group_hwnds();
                let group_focused =
                    fg != 0 && group.iter().any(|&h| h != 0 && h == fg);

                self.cached_env.cursor_in_window = in_win;
                self.cached_env.cursor_norm = norm;
                self.cached_env.cursor_px = cursor_px;
                self.cached_env.avatar_rect_px = avatar_rect_px;
                self.cached_env.cursor_in_input_wing = in_wing;
                self.cached_env.alt_held = interact_hotkey.is_pressed(true);
                self.cached_env.foreground_hwnd = fg;
                self.cached_env.viewport_group_hwnds = group;
                self.cached_env.window_focused = group_focused;
            }
            if poll_fs {
                self.last_fullscreen_poll = now;
                self.cached_env.fullscreen_busy =
                    win32_ffi::query_live_same_monitor_fullscreen(self.avatar_hwnd);
            }
        }

        #[cfg(not(windows))]
        {
            let _ = interact_hotkey;
            if poll_cursor {
                self.last_cursor_poll = now;
            }
            if poll_fs {
                self.last_fullscreen_poll = now;
            }
        }

        self.cached_env
    }

    /// 每次基于真实 Win32 `GWL_EXSTYLE` 核对并自愈 **Avatar 根视口**样式：
    /// 锁定 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST` 并清除 `WS_EX_APPWINDOW`，
    /// 仅对 `avatar_hwnd` 切换 `WS_EX_TRANSPARENT | WS_EX_LAYERED`（绝不触碰子视口）。
    pub fn sync_window_styles(&mut self, click_through: bool) -> Win32StyleSyncReport {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::HWND;
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, HWND_TOPMOST,
                SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
                WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
                WS_EX_TOPMOST, WS_EX_TRANSPARENT,
            };

            if !win32_ffi::is_valid_hwnd(self.avatar_hwnd) {
                return Win32StyleSyncReport::default();
            }
            let hwnd = self.avatar_hwnd as HWND;
            let cur_ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 };
            let desired_ex = compute_avatar_ex_style(
                cur_ex,
                click_through,
                WS_EX_NOACTIVATE,
                WS_EX_LAYERED,
                WS_EX_TRANSPARENT,
                WS_EX_TOOLWINDOW,
                WS_EX_TOPMOST,
                WS_EX_APPWINDOW,
            );
            let cur_passthrough = (cur_ex & (WS_EX_LAYERED | WS_EX_TRANSPARENT))
                == (WS_EX_LAYERED | WS_EX_TRANSPARENT);
            let passthrough_desynced =
                cur_passthrough != click_through || self.last_click_through != Some(click_through);

            let style_updated = cur_ex != desired_ex || !self.avatar_style_applied;
            if style_updated {
                let swp_flags = compute_avatar_style_swp_flags(
                    self.avatar_style_applied,
                    SWP_NOMOVE,
                    SWP_NOSIZE,
                    SWP_NOACTIVATE,
                    SWP_FRAMECHANGED,
                    SWP_NOZORDER,
                );
                let insert_after = if self.avatar_style_applied {
                    std::ptr::null_mut()
                } else {
                    HWND_TOPMOST
                };
                unsafe {
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, desired_ex as isize);
                    let _ = SetWindowPos(hwnd, insert_after, 0, 0, 0, 0, swp_flags);
                }
            }
            self.avatar_style_applied = true;
            self.last_click_through = Some(click_through);
            Win32StyleSyncReport {
                passthrough_desynced,
                style_updated,
            }
        }
        #[cfg(not(windows))]
        {
            let _ = click_through;
            Win32StyleSyncReport::default()
        }
    }

    /// 动态同步 `QuickBubble` 透明覆盖层的鼠标穿透位（纯 Win32 FFI 管理，绝不经由 winit `MousePassthrough` 触发 `apply_diff -> SW_HIDE`）：
    /// - 隐藏态或刚显现的预热帧内绝不附加 `WS_EX_LAYERED`，确保 WGL 子视口 100% 稳定可见；
    /// - 完成可见合成后自动恢复穿透：空白透明区与纯展示胶囊/气泡 100% 穿透点击，仅光标悬停底部操作条时拦截点击。
    pub fn sync_bubble_click_through(&mut self, desired_click_through: bool) -> bool {
        if self.bubble_visible && self.bubble_passthrough_warmup > 0 {
            self.bubble_passthrough_warmup -= 1;
        }
        let effective = compute_layered_passthrough_ready(
            self.bubble_visible,
            self.bubble_passthrough_warmup,
            desired_click_through,
        );
        let changed = self.last_bubble_click_through != Some(effective);
        #[cfg(windows)]
        {
            if win32_ffi::is_valid_hwnd(self.bubble_hwnd) {
                let _ = win32_ffi::set_layered_click_through(self.bubble_hwnd, effective);
                if changed && !effective {
                    // 仅在移除 WS_EX_LAYERED 时重申 DWM 像素级透明，绝不在挂上 WS_EX_LAYERED 后重复调用
                    let _ = win32_ffi::enable_dwm_per_pixel_transparency(self.bubble_hwnd);
                }
                self.last_bubble_click_through = Some(effective);
            }
        }
        #[cfg(not(windows))]
        {
            let _ = changed;
            self.last_bubble_click_through = Some(effective);
        }
        effective
    }

    /// 查询 `QuickBubble` 子视口真实物理像素矩形，用于精确判定光标是否落在操作按钮胶囊内。
    pub fn query_bubble_window_rect(&self) -> Option<RectPx> {
        #[cfg(windows)]
        {
            win32_ffi::query_window_and_monitor(self.bubble_hwnd).map(|(r, _)| r)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// 按比例平滑缩放 Avatar 根视口（保持脚部居中锚点原地站稳，绝不跳屏）。
    pub fn sync_avatar_scale(&mut self, scale: f32) -> bool {
        let clamped = clamp_pet_scale(scale);
        if self
            .last_avatar_scale
            .is_some_and(|prev| (prev - clamped).abs() < 0.002)
        {
            return false;
        }
        #[cfg(windows)]
        {
            if let Some((cur_rect, mon)) = win32_ffi::query_window_and_monitor(self.avatar_hwnd) {
                let next = compute_scaled_avatar_rect_px(cur_rect, clamped, mon);
                if next != cur_rect {
                    let _ = win32_ffi::set_window_rect_physical(self.avatar_hwnd, next);
                }
                self.last_avatar_scale = Some(clamped);
                return true;
            }
            false
        }
        #[cfg(not(windows))]
        {
            self.last_avatar_scale = Some(clamped);
            true
        }
    }

    /// 强制下一帧同步刷新全屏探测结果（供全屏看门狗唤醒后首帧立刻感知退出全屏）。
    pub fn force_refresh_fullscreen(&mut self) {
        self.last_fullscreen_poll = Instant::now() - Duration::from_secs(5);
        self.cached_env.fullscreen_busy = false;
    }

    /// 供轻量后台看门狗调用：在 Avatar `SW_HIDE` 期间探测同显示器是否仍存在全屏应用。
    pub fn query_fullscreen_for_hwnd(avatar_hwnd: isize) -> bool {
        #[cfg(windows)]
        {
            win32_ffi::query_live_same_monitor_fullscreen(avatar_hwnd)
        }
        #[cfg(not(windows))]
        {
            let _ = avatar_hwnd;
            false
        }
    }

    /// 供全屏恢复看门狗调用：先剥离 `WS_EX_LAYERED` 并确保 DWM 像素透明，再不抢焦地将隐藏的 Avatar 恢复可见并置顶，重新激活 Windows `WM_PAINT` 消息泵。
    pub fn show_avatar_topmost_noactivate(avatar_hwnd: isize) -> bool {
        #[cfg(windows)]
        {
            let _ = win32_ffi::set_layered_click_through(avatar_hwnd, false);
            let _ = win32_ffi::enable_dwm_per_pixel_transparency(avatar_hwnd);
            win32_ffi::show_window_noactivate(avatar_hwnd, true, true)
        }
        #[cfg(not(windows))]
        {
            let _ = avatar_hwnd;
            true
        }
    }

    /// 通过精确 `avatar_hwnd` 执行 `SW_HIDE / SW_SHOWNOACTIVATE`（同屏全屏彻底隐身与不抢焦恢复），
    /// 并核验真实 Win32 `IsWindowVisible` 状态，防止外部隐藏导致缓存失真。
    pub fn set_avatar_visible_noactivate(&mut self, visible: bool) {
        #[cfg(windows)]
        let actually_visible = win32_ffi::is_window_visible(self.avatar_hwnd);
        #[cfg(not(windows))]
        let actually_visible = self.avatar_visible;
        if self.avatar_visible == visible && actually_visible == visible {
            return;
        }
        #[cfg(windows)]
        {
            // 无论隐藏还是恢复，均先剥离 WS_EX_LAYERED，避免从 SW_HIDE 回到 SW_SHOWNOACTIVATE 时落入未初始化 layered alpha=0 陷阱
            let _ = win32_ffi::set_layered_click_through(self.avatar_hwnd, false);
            self.last_click_through = Some(false);
            if visible {
                let _ = win32_ffi::enable_dwm_per_pixel_transparency(self.avatar_hwnd);
            }
            if win32_ffi::show_window_noactivate(self.avatar_hwnd, visible, visible) {
                self.avatar_visible = visible;
                self.avatar_passthrough_warmup = if visible {
                    LAYERED_SHOW_WARMUP_FRAMES
                } else {
                    0
                };
                if visible {
                    // 恢复 Avatar 时确保已可见的子视口始终保持在 Avatar Z-order 之上
                    if self.bubble_visible {
                        let _ = win32_ffi::raise_topmost_noactivate(self.bubble_hwnd);
                    }
                    if self.input_wing_visible {
                        let _ = win32_ffi::raise_topmost_noactivate(self.input_wing_hwnd);
                    }
                }
            }
        }
        #[cfg(not(windows))]
        {
            self.avatar_visible = visible;
            self.avatar_passthrough_warmup = if visible {
                LAYERED_SHOW_WARMUP_FRAMES
            } else {
                0
            };
        }
    }

    /// 通过精确 `bubble_hwnd` 执行 `SW_SHOWNOACTIVATE / SW_HIDE`（显式抬升至 `HWND_TOPMOST`，永居 Avatar 之上且不抢焦）：
    /// 显隐切换前强制剥离 `WS_EX_LAYERED`，显现时先以非 layered DWM 透明态完成 3 帧可见 WGL 交换；
    /// 并核验真实 Win32 `IsWindowVisible`，自愈任何外部意外隐藏。
    pub fn set_bubble_visible_noactivate(&mut self, visible: bool) {
        #[cfg(windows)]
        let actually_visible = win32_ffi::is_window_visible(self.bubble_hwnd);
        #[cfg(not(windows))]
        let actually_visible = self.bubble_visible;
        if self.bubble_visible == visible && actually_visible == visible {
            return;
        }
        #[cfg(windows)]
        {
            let _ = win32_ffi::set_layered_click_through(self.bubble_hwnd, false);
            self.last_bubble_click_through = Some(false);
            if visible {
                let _ = win32_ffi::enable_dwm_per_pixel_transparency(self.bubble_hwnd);
            }
            if win32_ffi::show_window_noactivate(self.bubble_hwnd, visible, true) {
                self.bubble_visible = visible;
                self.bubble_passthrough_warmup = if visible {
                    LAYERED_SHOW_WARMUP_FRAMES
                } else {
                    0
                };
            }
        }
        #[cfg(not(windows))]
        {
            self.bubble_visible = visible;
            self.bubble_passthrough_warmup = if visible {
                LAYERED_SHOW_WARMUP_FRAMES
            } else {
                0
            };
        }
    }

    /// 通过精确 `input_wing_hwnd` 执行不抢焦显隐（显示时抬升至 `HWND_TOPMOST`，永居 Avatar 之上）。
    pub fn set_input_wing_visible_noactivate(&mut self, visible: bool) {
        if self.input_wing_visible == visible {
            return;
        }
        #[cfg(windows)]
        {
            if win32_ffi::show_window_noactivate(self.input_wing_hwnd, visible, true) {
                self.input_wing_visible = visible;
            }
        }
        #[cfg(not(windows))]
        {
            self.input_wing_visible = visible;
        }
    }

    /// 热键 / 托盘 / 双击唤起速聊时显示并聚焦**实心非透明 `input_wing_hwnd`**（确保中文 IME 候选框紧贴光标），
    /// 绝不激活透明 Avatar 根视口。
    pub fn show_and_focus_input_wing(&mut self) -> bool {
        #[cfg(windows)]
        {
            if !win32_ffi::is_valid_hwnd(self.input_wing_hwnd) {
                return false;
            }
            let theme = crate::theme::active_theme();
            self.wing_acrylic_active =
                win32_ffi::apply_frosted_wing_style_and_acrylic(self.input_wing_hwnd, theme);
            self.wing_style_applied = true;
            self.wing_backdrop_theme = Some(theme);
            let ok = win32_ffi::show_and_focus_window(self.input_wing_hwnd);
            self.input_wing_visible = true;
            ok
        }
        #[cfg(not(windows))]
        {
            self.input_wing_visible = true;
            true
        }
    }

    /// 更新轻气泡子视口物理像素位置与尺寸（位置未变时零 Win32 调用）。
    pub fn set_bubble_rect_physical(&mut self, rect: RectPx) {
        if self.last_bubble_rect == Some(rect) {
            return;
        }
        #[cfg(windows)]
        {
            if win32_ffi::set_window_rect_physical(self.bubble_hwnd, rect) {
                self.last_bubble_rect = Some(rect);
            }
        }
        #[cfg(not(windows))]
        {
            self.last_bubble_rect = Some(rect);
        }
    }

    /// 更新实心输入侧翼子视口物理像素位置与尺寸（位置未变时零 Win32 调用）。
    pub fn set_input_wing_rect_physical(&mut self, rect: RectPx) {
        if self.last_wing_rect == Some(rect) {
            return;
        }
        #[cfg(windows)]
        {
            if win32_ffi::set_window_rect_physical(self.input_wing_hwnd, rect) {
                self.last_wing_rect = Some(rect);
            }
        }
        #[cfg(not(windows))]
        {
            self.last_wing_rect = Some(rect);
        }
    }

    /// 直接以物理像素平移 Avatar 根视口（保持 `SWP_NOACTIVATE | SWP_NOZORDER`，用于暂存闸门/侧翼聚焦期间零抢焦丝滑拖动角色）。
    pub fn move_avatar_physical(&self, x: i32, y: i32) -> bool {
        #[cfg(windows)]
        {
            win32_ffi::move_window_physical(self.avatar_hwnd, x, y)
        }
        #[cfg(not(windows))]
        {
            let _ = (x, y);
            false
        }
    }

    /// 读取实时物理光标屏幕坐标（绕过 20Hz 缓存，供 60FPS 零延迟拖动 Avatar 跟随使用）。
    pub fn live_cursor_pos_px() -> Option<(i32, i32)> {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::POINT;
            use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
            let mut pt = POINT { x: 0, y: 0 };
            if unsafe { GetCursorPos(&mut pt) } != 0 {
                Some((pt.x, pt.y))
            } else {
                None
            }
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// 检查物理鼠标左键是否仍处于按下状态。
    pub fn is_primary_mouse_down() -> bool {
        #[cfg(windows)]
        {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
            unsafe { (GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000) != 0 }
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// 查询 Avatar 根视口的真实物理像素矩形与其所在显示器工作区 / DPI。
    pub fn query_avatar_window_and_monitor(&self) -> Option<(RectPx, MonitorMetrics)> {
        #[cfg(windows)]
        {
            win32_ffi::query_window_and_monitor(self.avatar_hwnd)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// 按真实多显示器边界校验并恢复持久化位置（完整支持左副屏负坐标，彻底去除 `px > -2000.0` 误拒）。
    pub fn restore_avatar_position_validated(&self, pos: [f32; 2]) -> Option<[i32; 2]> {
        #[cfg(windows)]
        {
            if !win32_ffi::is_valid_hwnd(self.avatar_hwnd) {
                return None;
            }
            let monitors = win32_ffi::enumerate_monitors();
            let win_size = win32_ffi::query_window_and_monitor(self.avatar_hwnd)
                .map(|(r, _)| [r.width().max(240), r.height().max(320)])
                .unwrap_or([420, 620]);
            let validated =
                validate_or_clamp_pet_position_against_monitors(pos, win_size, &monitors)?;
            let _ = win32_ffi::move_window_physical(self.avatar_hwnd, validated[0], validated[1]);
            Some(validated)
        }
        #[cfg(not(windows))]
        {
            let _ = pos;
            None
        }
    }

    /// Phase 1 `--pet-wing` 独立实心侧翼子进程窗口初始化：
    /// 绑定精确 HWND、应用实心置顶样式与 Win11 DWM 圆角，并按多显示器工作区安全定位到 `--anchor`（支持负坐标左副屏）。
    pub fn setup_standalone_wing_window(
        exact_title: &str,
        anchor: Option<[i32; 2]>,
    ) -> isize {
        #[cfg(windows)]
        {
            let hwnd = win32_ffi::find_exact_thread_hwnd(exact_title);
            if !win32_ffi::is_valid_hwnd(hwnd) {
                return 0;
            }
            let theme = crate::theme::active_theme();
            let _ = win32_ffi::apply_frosted_wing_style_and_acrylic(hwnd, theme);
            if let Some([ax, ay]) = anchor {
                let monitors = win32_ffi::enumerate_monitors();
                let win_size = win32_ffi::query_window_and_monitor(hwnd)
                    .map(|(r, _)| [r.width().max(360), r.height().max(150)])
                    .unwrap_or([408, 210]);
                if let Some(valid) = validate_or_clamp_pet_position_against_monitors(
                    [ax as f32, ay as f32],
                    win_size,
                    &monitors,
                ) {
                    let _ = win32_ffi::move_window_physical(hwnd, valid[0], valid[1]);
                }
            }
            let _ = win32_ffi::show_and_focus_window(hwnd);
            hwnd
        }
        #[cfg(not(windows))]
        {
            let _ = (exact_title, anchor);
            0
        }
    }

    /// 为独立 `--pet-wing` 窗口按当前主题刷新 Win11 Acrylic 磨砂玻璃色调，返回 Acrylic 是否激活。
    pub fn apply_standalone_wing_theme_backdrop(
        hwnd: isize,
        theme: crate::theme::ThemeId,
    ) -> bool {
        #[cfg(windows)]
        {
            win32_ffi::apply_frosted_wing_style_and_acrylic(hwnd, theme)
        }
        #[cfg(not(windows))]
        {
            let _ = (hwnd, theme);
            false
        }
    }

    /// 调整独立 `--pet-wing` 磨砂侧翼窗口的物理像素高度（自动钳位在当前显示器 `rcWork` 之内）。
    pub fn resize_standalone_wing_physical(hwnd: isize, target_size_dp: (f32, f32)) -> Option<RectPx> {
        #[cfg(windows)]
        {
            let (cur_rect, mon) = win32_ffi::query_window_and_monitor(hwnd)?;
            let sx = mon.scale_x();
            let sy = mon.scale_y();
            let work = mon.work;
            let w_px = ((target_size_dp.0.max(300.0) * sx).round() as i32).min(work.width().max(300));
            let h_px = ((target_size_dp.1.max(120.0) * sy).round() as i32).min(work.height().max(120));
            let max_x = (work.right - w_px).max(work.left);
            let max_y = (work.bottom - h_px).max(work.top);
            let x = cur_rect.left.clamp(work.left, max_x);
            let y = cur_rect.top.clamp(work.top, max_y);
            let next = RectPx::new(x, y, x + w_px, y + h_px);
            if next != cur_rect {
                let _ = win32_ffi::set_window_rect_physical(hwnd, next);
            }
            Some(next)
        }
        #[cfg(not(windows))]
        {
            let _ = (hwnd, target_size_dp);
            None
        }
    }
}

#[cfg(windows)]
mod win32_ffi {
    use super::*;
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, HDC, HMONITOR, MONITORINFO,
        MONITOR_DEFAULTTONEAREST,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE,
        QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, EnumThreadWindows, GetClassNameW, GetCursorPos,
        GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW,
        GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
        SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE,
        HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
        SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE, WS_BORDER, WS_CAPTION, WS_CLIPCHILDREN,
        WS_CLIPSIBLINGS, WS_DLGFRAME, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_MAXIMIZEBOX, WS_MINIMIZEBOX,
        WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
    };

    const MDT_EFFECTIVE_DPI: u32 = 0;
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
    const DWMSBT_TRANSIENTWINDOW: u32 = 3; // Official Windows 11 Desktop Acrylic
    const DWMWCP_DONOTROUND: u32 = 1;
    const DWMWCP_ROUND: u32 = 2;
    const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;
    const DWM_BB_ENABLE: u32 = 0x0000_0001;
    const DWM_BB_BLURREGION: u32 = 0x0000_0002;
    const WCA_ACCENT_POLICY: u32 = 19;
    const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;
    const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct DwmMargins {
        pub cx_left_width: i32,
        pub cx_right_width: i32,
        pub cy_top_height: i32,
        pub cy_bottom_height: i32,
    }

    #[repr(C)]
    pub(super) struct AccentPolicy {
        pub accent_state: u32,
        pub accent_flags: u32,
        pub gradient_color: u32,
        pub animation_id: u32,
    }

    #[repr(C)]
    pub(super) struct WindowCompositionAttributeData {
        pub attribute: u32,
        pub data: *mut c_void,
        pub size_of_data: usize,
    }

    type SetWindowCompositionAttributeFn =
        unsafe extern "system" fn(HWND, *mut WindowCompositionAttributeData) -> BOOL;

    /// 与 Microsoft `dwmapi.h` (`#include <pshpack1.h>`) 及 `windows-sys` 完全一致的 1 字节对齐布局。
    #[repr(C, packed(1))]
    #[derive(Clone, Copy)]
    pub(super) struct DwmBlurBehind {
        pub dw_flags: u32,
        pub f_enable: BOOL,
        pub h_rgn_blur: *mut c_void,
        pub f_transition_on_maximized: BOOL,
    }

    #[link(name = "user32")]
    extern "system" {
        fn SetProcessDpiAwarenessContext(value: *mut c_void) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleA(lpModuleName: *const u8) -> *mut c_void;
        fn GetProcAddress(hModule: *mut c_void, lpProcName: *const u8) -> *const c_void;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateRectRgn(x1: i32, y1: i32, x2: i32, y2: i32) -> *mut c_void;
        fn DeleteObject(ho: *mut c_void) -> BOOL;
    }

    #[link(name = "shcore")]
    extern "system" {
        fn GetDpiForMonitor(
            hmonitor: HMONITOR,
            dpiType: u32,
            dpiX: *mut u32,
            dpiY: *mut u32,
        ) -> i32;
    }

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: HWND,
            dwAttribute: u32,
            pvAttribute: *const c_void,
            cbAttribute: u32,
        ) -> i32;
        fn DwmEnableBlurBehindWindow(hwnd: HWND, pBlurBehind: *const DwmBlurBehind) -> i32;
        fn DwmExtendFrameIntoClientArea(hwnd: HWND, pMarInset: *const DwmMargins) -> i32;
    }

    pub fn enable_per_monitor_v2_dpi() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 as *mut c_void,
            );
        }
    }

    pub fn is_valid_hwnd(hwnd: isize) -> bool {
        hwnd != 0 && unsafe { IsWindow(hwnd as HWND) != 0 }
    }

    pub fn is_window_visible(hwnd: isize) -> bool {
        is_valid_hwnd(hwnd) && unsafe { IsWindowVisible(hwnd as HWND) != 0 }
    }

    pub fn foreground_hwnd_id() -> isize {
        unsafe { GetForegroundWindow() as isize }
    }

    /// 精确线程级 HWND 绑定：`EnumThreadWindows(GetCurrentThreadId())` + PID + 完整标题精确匹配。
    pub fn find_exact_thread_hwnd(exact_title: &str) -> isize {
        struct Search<'a> {
            self_pid: u32,
            target: &'a str,
            found: HWND,
        }

        unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let st = &mut *(lparam as *mut Search<'_>);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid != st.self_pid {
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
            if title == st.target {
                st.found = hwnd;
                return 0;
            }
            1
        }

        let mut search = Search {
            self_pid: std::process::id(),
            target: exact_title,
            found: std::ptr::null_mut(),
        };
        unsafe {
            let tid = GetCurrentThreadId();
            let _ = EnumThreadWindows(tid, Some(enum_cb), (&mut search as *mut Search<'_>) as LPARAM);
        }
        search.found as isize
    }

    pub fn lock_non_activating_topmost_style(hwnd_id: isize) -> bool {
        if !is_valid_hwnd(hwnd_id) {
            return false;
        }
        let hwnd = hwnd_id as HWND;
        unsafe {
            let cur = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let desired = compute_non_activating_ex_style(
                cur,
                WS_EX_NOACTIVATE,
                WS_EX_TOOLWINDOW,
                WS_EX_TOPMOST,
                WS_EX_APPWINDOW,
            );
            if cur != desired {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, desired as isize);
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
        true
    }

    /// 为无边框子视口（如 `QuickBubble`）显式开启 DWM 像素级透明合成：
    /// 绕开 Windows WGL 下 `glutin_winit::finalize_window` 因 `WGL_TRANSPARENT_ARB == 0` 误清
    /// `attributes.transparent` 导致的子视口纯黑底矩形问题，行为与 `winit` 根窗口 `on_create` 保持一致。
    pub fn enable_dwm_per_pixel_transparency(hwnd_id: isize) -> i32 {
        if !is_valid_hwnd(hwnd_id) {
            return -1;
        }
        let hwnd = hwnd_id as HWND;
        unsafe {
            let region = CreateRectRgn(0, 0, -1, -1);
            let bb = DwmBlurBehind {
                dw_flags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
                f_enable: 1,
                h_rgn_blur: region,
                f_transition_on_maximized: 0,
            };
            let hr = DwmEnableBlurBehindWindow(hwnd, &bb);
            if !region.is_null() {
                let _ = DeleteObject(region);
            }
            // 禁止 Win11 DWM 为透明叠加子视口附加默认圆角裁切与 1px 描边
            let no_round = DWMWCP_DONOTROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&no_round as *const u32) as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
            let no_border = DWMWA_COLOR_NONE;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&no_border as *const u32) as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
            hr
        }
    }

    /// 为独立设置窗等带标题栏的子视口启用 Win11 深色标题栏与柔和圆角。
    pub fn apply_dark_rounded_chrome(hwnd_id: isize) -> i32 {
        if !is_valid_hwnd(hwnd_id) {
            return -1;
        }
        let hwnd = hwnd_id as HWND;
        unsafe {
            let dark: u32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&dark as *const u32) as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
            let corner = DWMWCP_ROUND;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&corner as *const u32) as *const c_void,
                std::mem::size_of::<u32>() as u32,
            )
        }
    }

    /// 为透明无激活叠加视口（`QuickBubble`）切换 `WS_EX_LAYERED | WS_EX_TRANSPARENT` 鼠标穿透位，保持 `SWP_NOZORDER`。
    pub fn set_layered_click_through(hwnd_id: isize, click_through: bool) -> bool {
        if !is_valid_hwnd(hwnd_id) {
            return false;
        }
        let hwnd = hwnd_id as HWND;
        unsafe {
            let cur = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let desired = compute_avatar_ex_style(
                cur,
                click_through,
                WS_EX_NOACTIVATE,
                WS_EX_LAYERED,
                WS_EX_TRANSPARENT,
                WS_EX_TOOLWINDOW,
                WS_EX_TOPMOST,
                WS_EX_APPWINDOW,
            );
            if cur != desired {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, desired as isize);
                let _ = SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
                );
            }
        }
        true
    }

    /// 为输入侧翼启用原生焦点/中文 IME 安全样式 + Win11 官方硬件磨砂玻璃（`DwmExtendFrameIntoClientArea(-1)` + `DWMSBT_TRANSIENTWINDOW` Acrylic）：
    /// - 严格禁止附加 `WS_EX_LAYERED` / `WS_EX_NOACTIVATE` / `WS_EX_TRANSPARENT`，确保中文 IME 候选框 100% 原生可用；
    /// - 优先走 Win11 22H2–25H2 官方 `DWMWA_SYSTEMBACKDROP_TYPE = DWMSBT_TRANSIENTWINDOW(3)` 真正实时桌面高斯磨砂模糊；
    /// - 若旧系统不支持属性 38，自动回退 `SetWindowCompositionAttribute(ACCENT_ENABLE_ACRYLICBLURBEHIND)`。
    pub fn apply_frosted_wing_style_and_acrylic(
        hwnd_id: isize,
        theme: crate::theme::ThemeId,
    ) -> bool {
        if !is_valid_hwnd(hwnd_id) {
            return false;
        }
        let hwnd = hwnd_id as HWND;
        unsafe {
            let cur_style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            let strip_mask = WS_CAPTION
                | WS_SYSMENU
                | WS_MINIMIZEBOX
                | WS_MAXIMIZEBOX
                | WS_THICKFRAME
                | WS_BORDER
                | WS_DLGFRAME;
            let desired_style = compute_frosted_wing_style(
                cur_style,
                WS_POPUP,
                WS_CLIPCHILDREN,
                WS_CLIPSIBLINGS,
                strip_mask,
            );
            let cur = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let desired = compute_solid_wing_ex_style(
                cur,
                WS_EX_TOOLWINDOW,
                WS_EX_TOPMOST,
                WS_EX_APPWINDOW,
                WS_EX_NOACTIVATE,
                WS_EX_TRANSPARENT,
            );
            let mut style_changed = false;
            if cur_style != desired_style {
                SetWindowLongPtrW(hwnd, GWL_STYLE, desired_style as isize);
                style_changed = true;
            }
            if cur != desired {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, desired as isize);
                style_changed = true;
            }
            if style_changed {
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
            let dark: u32 = if theme.is_light() { 0 } else { 1 };
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&dark as *const u32) as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
            let corner = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&corner as *const u32) as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
            let (acrylic_tint, rim_col) = match theme {
                crate::theme::ThemeId::YanqingObsidian => (
                    pack_win32_abgr(13, 16, 28, 164),
                    pack_win32_colorref(114, 126, 166),
                ),
                crate::theme::ThemeId::DeepSeekWhale => (
                    pack_win32_abgr(8, 22, 42, 168),
                    pack_win32_colorref(78, 138, 186),
                ),
                crate::theme::ThemeId::MoonlightGlass => (
                    pack_win32_abgr(12, 11, 32, 162),
                    pack_win32_colorref(142, 152, 224),
                ),
                crate::theme::ThemeId::CeladonLight => (
                    pack_win32_abgr(244, 249, 246, 198),
                    pack_win32_colorref(168, 198, 188),
                ),
            };
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&rim_col as *const u32) as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );

            // 关键：将 DWM 玻璃帧延展至整个客户区，使 WGL OpenGL 交换链的逐像素 Alpha 正确合成到系统磨砂背景之上
            let margins = DwmMargins {
                cx_left_width: -1,
                cx_right_width: -1,
                cy_top_height: -1,
                cy_bottom_height: -1,
            };
            let hr_ext = DwmExtendFrameIntoClientArea(hwnd, &margins);

            // 优先使用 Win11 官方硬件 Acrylic (`DWMSBT_TRANSIENTWINDOW = 3`)
            let backdrop: u32 = DWMSBT_TRANSIENTWINDOW;
            let hr_bd = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&backdrop as *const u32) as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
            if hr_ext == 0 && hr_bd == 0 {
                return true;
            }

            // 兼容旧版 Windows 10 回退路径
            let h_user32 = GetModuleHandleA(b"user32.dll\0".as_ptr());
            if h_user32.is_null() {
                return false;
            }
            let proc_ptr =
                GetProcAddress(h_user32, b"SetWindowCompositionAttribute\0".as_ptr());
            if proc_ptr.is_null() {
                return false;
            }
            let set_wca: SetWindowCompositionAttributeFn = std::mem::transmute(proc_ptr);
            let mut policy = AccentPolicy {
                accent_state: ACCENT_ENABLE_ACRYLICBLURBEHIND,
                accent_flags: 2,
                gradient_color: acrylic_tint,
                animation_id: 0,
            };
            let mut data = WindowCompositionAttributeData {
                attribute: WCA_ACCENT_POLICY,
                data: (&mut policy as *mut AccentPolicy) as *mut c_void,
                size_of_data: std::mem::size_of::<AccentPolicy>(),
            };
            set_wca(hwnd, &mut data) != 0
        }
    }

    pub fn raise_topmost_noactivate(hwnd_id: isize) -> bool {
        if !is_valid_hwnd(hwnd_id) {
            return false;
        }
        unsafe {
            SetWindowPos(
                hwnd_id as HWND,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            ) != 0
        }
    }

    pub fn show_window_noactivate(hwnd_id: isize, visible: bool, raise_topmost: bool) -> bool {
        if !is_valid_hwnd(hwnd_id) {
            return false;
        }
        unsafe {
            let cmd = if visible { SW_SHOWNOACTIVATE } else { SW_HIDE };
            let _ = ShowWindow(hwnd_id as HWND, cmd);
            if visible && raise_topmost {
                let _ = SetWindowPos(
                    hwnd_id as HWND,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
        true
    }

    pub fn show_and_focus_window(hwnd_id: isize) -> bool {
        if !is_valid_hwnd(hwnd_id) {
            return false;
        }
        let hwnd = hwnd_id as HWND;
        unsafe {
            let _ = AllowSetForegroundWindow(std::process::id());
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE,
            );
            SetForegroundWindow(hwnd) != 0
        }
    }

    pub fn set_window_rect_physical(hwnd_id: isize, r: RectPx) -> bool {
        if !is_valid_hwnd(hwnd_id) {
            return false;
        }
        unsafe {
            SetWindowPos(
                hwnd_id as HWND,
                HWND_TOPMOST,
                r.left,
                r.top,
                r.width().max(1),
                r.height().max(1),
                SWP_NOACTIVATE | SWP_NOZORDER,
            ) != 0
        }
    }

    pub fn move_window_physical(hwnd_id: isize, x: i32, y: i32) -> bool {
        if !is_valid_hwnd(hwnd_id) {
            return false;
        }
        unsafe {
            SetWindowPos(
                hwnd_id as HWND,
                HWND_TOPMOST,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
            ) != 0
        }
    }

    pub fn is_point_in_hwnd(hwnd_id: isize, x: i32, y: i32) -> bool {
        if !is_valid_hwnd(hwnd_id) {
            return false;
        }
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe {
            if GetWindowRect(hwnd_id as HWND, &mut rc) == 0 {
                return false;
            }
        }
        RectPx::new(rc.left, rc.top, rc.right, rc.bottom).contains_point(x, y)
    }

    pub fn query_cursor_relative_to_hwnd(
        hwnd_id: isize,
    ) -> (bool, Option<(f32, f32)>, Option<(i32, i32)>, Option<RectPx>) {
        if !is_valid_hwnd(hwnd_id) {
            return (false, None, None, None);
        }
        let mut pt = POINT { x: 0, y: 0 };
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe {
            if GetCursorPos(&mut pt) == 0 || GetWindowRect(hwnd_id as HWND, &mut rc) == 0 {
                return (false, None, None, None);
            }
        }
        let rect_px = RectPx::new(rc.left, rc.top, rc.right, rc.bottom);
        let w = rect_px.width().max(1) as f32;
        let h = rect_px.height().max(1) as f32;
        let inside = rect_px.contains_point(pt.x, pt.y);
        if inside {
            let nx = ((pt.x - rect_px.left) as f32 / w).clamp(0.0, 1.0);
            let ny = ((pt.y - rect_px.top) as f32 / h).clamp(0.0, 1.0);
            (true, Some((nx, ny)), Some((pt.x, pt.y)), Some(rect_px))
        } else {
            (false, None, Some((pt.x, pt.y)), Some(rect_px))
        }
    }

    fn monitor_metrics_from_hmonitor(mon: HMONITOR) -> Option<MonitorMetrics> {
        if mon.is_null() {
            return None;
        }
        unsafe {
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                rcMonitor: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                rcWork: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                dwFlags: 0,
            };
            if GetMonitorInfoW(mon, &mut mi) == 0 {
                return None;
            }
            let mut dx = 96u32;
            let mut dy = 96u32;
            if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) != 0 {
                dx = 96;
                dy = 96;
            }
            Some(MonitorMetrics {
                monitor_handle: mon as isize,
                monitor: RectPx::new(
                    mi.rcMonitor.left,
                    mi.rcMonitor.top,
                    mi.rcMonitor.right,
                    mi.rcMonitor.bottom,
                ),
                work: RectPx::new(
                    mi.rcWork.left,
                    mi.rcWork.top,
                    mi.rcWork.right,
                    mi.rcWork.bottom,
                ),
                dpi_x: dx,
                dpi_y: dy,
            })
        }
    }

    pub fn enumerate_monitors() -> Vec<MonitorMetrics> {
        unsafe extern "system" fn mon_cb(
            hmon: HMONITOR,
            _hdc: HDC,
            _lprc: *mut RECT,
            lparam: LPARAM,
        ) -> BOOL {
            let list = &mut *(lparam as *mut Vec<MonitorMetrics>);
            if let Some(m) = monitor_metrics_from_hmonitor(hmon) {
                list.push(m);
            }
            1
        }

        let mut list: Vec<MonitorMetrics> = Vec::new();
        unsafe {
            let _ = EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(mon_cb),
                (&mut list as *mut Vec<MonitorMetrics>) as LPARAM,
            );
        }
        list
    }

    pub fn query_window_and_monitor(hwnd_id: isize) -> Option<(RectPx, MonitorMetrics)> {
        if !is_valid_hwnd(hwnd_id) {
            return None;
        }
        let hwnd = hwnd_id as HWND;
        unsafe {
            let mut wr = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetWindowRect(hwnd, &mut wr) == 0 {
                return None;
            }
            let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let metrics = monitor_metrics_from_hmonitor(mon)?;
            Some((RectPx::new(wr.left, wr.top, wr.right, wr.bottom), metrics))
        }
    }

    pub fn query_live_same_monitor_fullscreen(avatar_hwnd: isize) -> bool {
        let Some((_, mon)) = query_window_and_monitor(avatar_hwnd) else {
            return false;
        };
        unsafe {
            let fg = GetForegroundWindow();
            if fg.is_null() || IsWindowVisible(fg) == 0 || IsIconic(fg) != 0 {
                return false;
            }
            let fg_mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST) as isize;
            let mut pid = 0u32;
            GetWindowThreadProcessId(fg, &mut pid);
            if pid == std::process::id() || pid == 0 {
                return false;
            }
            let mut wr = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetWindowRect(fg, &mut wr) == 0 {
                return false;
            }
            let mut cls_buf = [0u16; 64];
            let cn = GetClassNameW(fg, cls_buf.as_mut_ptr(), cls_buf.len() as i32);
            let fg_class = if cn > 0 {
                String::from_utf16_lossy(&cls_buf[..cn as usize])
            } else {
                String::new()
            };

            let mut proc_name = String::new();
            let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if !hproc.is_null() {
                let mut pbuf = [0u16; 260];
                let mut plen = pbuf.len() as u32;
                if QueryFullProcessImageNameW(hproc, 0, pbuf.as_mut_ptr(), &mut plen) != 0
                    && plen > 0
                {
                    let full = String::from_utf16_lossy(&pbuf[..plen as usize]);
                    proc_name = full
                        .rsplit(['\\', '/'])
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase();
                }
                windows_sys::Win32::Foundation::CloseHandle(hproc);
            }

            let mut st = 0i32;
            let quns = if SHQueryUserNotificationState(&mut st) == 0 {
                st == QUNS_BUSY
                    || st == QUNS_RUNNING_D3D_FULL_SCREEN
                    || st == QUNS_PRESENTATION_MODE
            } else {
                false
            };

            is_same_monitor_fullscreen(
                RectPx::new(wr.left, wr.top, wr.right, wr.bottom),
                &proc_name,
                &fg_class,
                fg_mon,
                mon.monitor_handle,
                quns,
                mon.monitor,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ghost_avoid_enables_click_through_and_recovers_after_leave() {
        let mut ctrl = PetWindowController::default();
        // 先推进到静息态
        for _ in 0..80 {
            ctrl.step(0.25, PetEnvSample::default(), false, false, false, false);
        }
        assert_eq!(ctrl.mode, PetVisibilityMode::IdleCompact);

        // 光标未按 Alt 移入窗口 → 自动虚化 + 点击穿透
        let env_in = PetEnvSample {
            cursor_in_window: true,
            cursor_norm: Some((0.5, 0.5)),
            alt_held: false,
            fullscreen_busy: false,
            window_focused: false,
            ..Default::default()
        };
        for _ in 0..25 {
            ctrl.step(0.05, env_in, false, false, false, false);
        }
        assert_eq!(ctrl.mode, PetVisibilityMode::GhostAvoid);
        assert!(ctrl.click_through);
        assert!(ctrl.current_opacity <= 0.25);

        // 按住 Alt 悬停 → 立即解除穿透并实化
        let env_alt = PetEnvSample {
            cursor_in_window: true,
            cursor_norm: Some((0.5, 0.5)),
            alt_held: true,
            fullscreen_busy: false,
            window_focused: false,
            ..Default::default()
        };
        ctrl.step(0.05, env_alt, false, false, false, false);
        assert_eq!(ctrl.mode, PetVisibilityMode::Interactive);
        assert!(!ctrl.click_through);
        assert!(ctrl.should_show_dock());
    }

    #[test]
    fn input_auto_collapses_on_blur_toggle_and_idle_timeout() {
        let mut ctrl = PetWindowController::default();
        assert!(!ctrl.should_show_dock());

        // 1. 首次唤起打开输入框，获得焦点后切去其他窗口（失焦）→ 过了宽限期后立刻自动收起
        assert!(ctrl.toggle_input());
        assert!(ctrl.input_open);
        assert!(ctrl.should_show_dock());

        let focused_env = PetEnvSample {
            window_focused: true,
            ..Default::default()
        };
        for _ in 0..16 {
            ctrl.step(0.05, focused_env, false, false, false, false);
        }
        assert!(ctrl.input_open);

        let blurred_env = PetEnvSample {
            window_focused: false,
            ..Default::default()
        };
        ctrl.step(0.05, blurred_env, false, false, false, false);
        assert!(!ctrl.input_open);
        assert!(!ctrl.should_show_dock());
        assert_eq!(ctrl.mode, PetVisibilityMode::IdleCompact);

        // 2. 再次热键切换：开 → 关 立即生效
        assert!(ctrl.toggle_input());
        assert!(ctrl.input_open);
        assert!(!ctrl.toggle_input());
        assert!(!ctrl.input_open);
        assert!(!ctrl.should_show_dock());

        // 3. 留在焦点但长时间无操作（超过 7 秒且鼠标不在窗口）→ 自动收起回退
        ctrl.open_input();
        for _ in 0..150 {
            ctrl.step(0.05, focused_env, false, false, false, false);
        }
        assert!(!ctrl.input_open);
        assert!(!ctrl.should_show_dock());
        assert_eq!(ctrl.mode, PetVisibilityMode::IdleCompact);
    }

    #[test]
    fn fullscreen_default_keeps_pet_visible_and_opt_in_sleep_restores_on_exit() {
        let mut ctrl = PetWindowController::default();
        assert!(!ctrl.hide_on_fullscreen, "全屏默认不应隐藏桌宠");
        let fs_env = PetEnvSample {
            fullscreen_busy: true,
            ..Default::default()
        };
        // 默认开启不隐藏：全屏时不进入 FullscreenSleep
        let default_cadence = ctrl.step(0.05, fs_env, false, false, false, false);
        assert_ne!(ctrl.mode, PetVisibilityMode::FullscreenSleep);
        assert_ne!(default_cadence, PetRepaintCadence::PausedFullscreen);

        // 用户在设置中开启“全屏自动隐藏让位”后才静默隐身
        ctrl.hide_on_fullscreen = true;
        let cadence = ctrl.step(0.05, fs_env, false, false, false, false);
        assert_eq!(ctrl.mode, PetVisibilityMode::FullscreenSleep);
        assert_eq!(cadence, PetRepaintCadence::PausedFullscreen);
        assert_eq!(ctrl.current_opacity, 0.0);
        assert!(ctrl.click_through);

        // 退出全屏自动恢复
        let normal_env = PetEnvSample::default();
        let next_cadence = ctrl.step(0.05, normal_env, false, false, false, false);
        assert_eq!(ctrl.mode, PetVisibilityMode::IdleCompact);
        assert_ne!(next_cadence, PetRepaintCadence::PausedFullscreen);
    }

    #[test]
    fn repaint_cadence_throttles_when_idle_or_sleepy() {
        let mut ctrl = PetWindowController::default();
        // 实化静止后进入 IdleCompact
        for _ in 0..100 {
            ctrl.step(0.25, PetEnvSample::default(), false, false, false, false);
        }
        let idle_cadence = ctrl.step(0.05, PetEnvSample::default(), false, false, false, false);
        assert_eq!(idle_cadence, PetRepaintCadence::Idle15Fps);

        let sleepy_cadence = ctrl.step(0.05, PetEnvSample::default(), false, false, false, true);
        assert_eq!(sleepy_cadence, PetRepaintCadence::Ghost6Fps);

        let active_cadence = ctrl.step(0.05, PetEnvSample::default(), true, true, true, false);
        assert_eq!(active_cadence, PetRepaintCadence::Active60Fps);
    }

    #[test]
    fn fade_out_is_fast_and_recovery_is_gradual() {
        let mut ctrl = PetWindowController::default();
        assert!((ctrl.current_opacity - 0.80).abs() < 0.01);

        // 1. 鼠标移入：约 0.18s 内快速虚化到位，驻留虚化后落回 Ghost6Fps
        let env_in = PetEnvSample {
            cursor_in_window: true,
            cursor_norm: Some((0.5, 0.5)),
            ..Default::default()
        };
        for _ in 0..12 {
            ctrl.step(0.016, env_in, false, false, false, false);
        }
        assert!(ctrl.current_opacity < 0.28, "虚化应快速到位: {}", ctrl.current_opacity);
        let mut stay_cadence = PetRepaintCadence::Active60Fps;
        for _ in 0..20 {
            stay_cadence = ctrl.step(0.03, env_in, false, false, false, false);
        }
        assert_eq!(stay_cadence, PetRepaintCadence::Ghost6Fps);

        // 2. 鼠标移出：即使刚离开低频态给了一个超大 dt = 0.20s，也不应一口气跳回 0.80
        let env_out = PetEnvSample::default();
        ctrl.step(0.20, env_out, false, false, false, false);
        let before = ctrl.current_opacity;
        let first_cadence = ctrl.step(0.20, env_out, false, false, false, false);
        let first_jump = ctrl.current_opacity - before;
        assert_eq!(first_cadence, PetRepaintCadence::Active60Fps);
        assert!(
            first_jump < 0.10,
            "恢复首帧增幅不应跳变: before={before}, after={}, jump={first_jump}",
            ctrl.current_opacity
        );

        for _ in 0..15 {
            ctrl.step(0.016, env_out, false, false, false, false);
        }
        assert!(
            ctrl.current_opacity > 0.42 && ctrl.current_opacity < 0.72,
            "恢复中段应平滑渐变: {}",
            ctrl.current_opacity
        );
        for _ in 0..90 {
            ctrl.step(0.016, env_out, false, false, false, false);
        }
        assert!((ctrl.current_opacity - 0.80).abs() < 0.01);
    }

    #[test]
    fn auto_avoid_keeps_zero_latency_passthrough_until_explicit_interact() {
        let mut ctrl = PetWindowController::default();
        assert!(ctrl.auto_avoid_cursor);

        ctrl.mark_interaction();
        ctrl.step(0.05, PetEnvSample::default(), false, true, false, false);
        assert!(ctrl.click_through, "开启自动避让且非强交互时应零延迟保持穿透");

        let hover_body = PetEnvSample {
            cursor_in_window: true,
            cursor_norm: Some((0.5, 0.5)),
            alt_held: false,
            ..Default::default()
        };
        ctrl.step(0.05, hover_body, false, false, false, false);
        assert_eq!(ctrl.mode, PetVisibilityMode::GhostAvoid);
        assert!(ctrl.click_through);

        let alt_body = PetEnvSample {
            cursor_in_window: true,
            cursor_norm: Some((0.5, 0.5)),
            alt_held: true,
            ..Default::default()
        };
        ctrl.step(0.05, alt_body, false, false, false, false);
        assert_eq!(ctrl.mode, PetVisibilityMode::Interactive);
        assert!(!ctrl.click_through);

        ctrl.auto_avoid_cursor = false;
        ctrl.alt_hover_grace = 0.0;
        ctrl.idle_seconds = 15.0;
        ctrl.step(0.05, hover_body, false, false, false, false);
        assert!(!ctrl.click_through, "关闭自动避让时躯干应可直接点击摸头");

        let hover_blank = PetEnvSample {
            cursor_in_window: true,
            cursor_norm: Some((0.05, 0.05)),
            alt_held: false,
            ..Default::default()
        };
        ctrl.step(0.05, hover_blank, false, false, false, false);
        assert!(ctrl.click_through, "关闭自动避让时四周透明留白仍应穿透");
    }

    #[test]
    fn desired_ex_style_syncs_layered_transparent_and_recovers_after_winit_overwrite() {
        const LAYERED: u32 = 0x0008_0000;
        const TRANSPARENT: u32 = 0x0000_0020;
        const TOOL: u32 = 0x0000_0080;
        const APP: u32 = 0x0004_0000;
        const TOPMOST: u32 = 0x0000_0008;

        let overwritten = TOPMOST | APP;
        let pass = compute_desired_pet_ex_style(overwritten, true, LAYERED, TRANSPARENT, TOOL, APP);
        assert_eq!(pass & (LAYERED | TRANSPARENT | TOOL), LAYERED | TRANSPARENT | TOOL);
        assert_eq!(pass & APP, 0);
        assert_eq!(pass & TOPMOST, TOPMOST);

        let solid = compute_desired_pet_ex_style(pass, false, LAYERED, TRANSPARENT, TOOL, APP);
        assert_eq!(solid & (LAYERED | TRANSPARENT), 0);
        assert_eq!(solid & TOOL, TOOL);
        assert_eq!(solid & APP, 0);
        assert_eq!(solid & TOPMOST, TOPMOST);
    }

    #[test]
    fn phase0_negative_left_monitor_restore_and_heterogeneous_dpi_anchoring() {
        let left_monitor = MonitorMetrics {
            monitor_handle: 0x1001,
            monitor: RectPx::new(-2560, 0, 0, 1440),
            work: RectPx::new(-2560, 0, 0, 1380),
            dpi_x: 144,
            dpi_y: 144,
        };
        let primary_monitor = MonitorMetrics {
            monitor_handle: 0x2002,
            monitor: RectPx::new(0, 0, 3840, 2160),
            work: RectPx::new(0, 0, 3840, 2080),
            dpi_x: 192,
            dpi_y: 192,
        };
        let monitors = [left_monitor, primary_monitor];

        // 1. 负坐标左副屏（px = -2420 < -2000）必须被精准保留而非丢弃！
        let restored = validate_or_clamp_pet_position_against_monitors(
            [-2420.0, 220.0],
            [420, 620],
            &monitors,
        )
        .expect("负坐标左副屏应合法恢复");
        assert_eq!(restored, [-2420, 220]);

        // 2. 拔掉最左侧副屏后，孤立坐标 (-5000, 300) 应温和钳位至最近显示器工作区
        let clamped = validate_or_clamp_pet_position_against_monitors(
            [-5000.0, 300.0],
            [420, 620],
            &monitors,
        )
        .expect("越界坐标应回收到最近显示器");
        assert_eq!(clamped[0], -2560);
        assert!(clamped[1] >= left_monitor.work.top && clamped[1] <= left_monitor.work.bottom);

        // 3. 左副屏 144 DPI (150%) 右边缘自动左翻，左上角气泡自动下翻
        let avatar_right = RectPx::new(-340, 900, -80, 1300);
        let wing = compute_anchored_physical_rect(
            avatar_right,
            (380.0, 118.0),
            AnchorPlacement::WingBeside,
            left_monitor,
            10.0,
        );
        assert_eq!(wing.width(), 570); // 380 * 1.5
        assert_eq!(wing.height(), 177); // 118 * 1.5
        assert!(wing.right <= avatar_right.left, "右侧出屏时应自动左翻");
        assert!(wing.left >= left_monitor.work.left && wing.bottom <= left_monitor.work.bottom);

        let avatar_top = RectPx::new(-2500, 12, -2240, 330);
        let bubble = compute_anchored_physical_rect(
            avatar_top,
            (360.0, 176.0),
            AnchorPlacement::QuickBubbleTop,
            left_monitor,
            8.0,
        );
        assert!(bubble.top >= avatar_top.bottom, "顶边不足时应自动下翻");
        assert!(bubble.left >= -2560 && bubble.right <= 0);

        // 4. WM_DPICHANGED 尺寸缩放重算
        let rescaled = rescale_rect_for_dpi_change(RectPx::new(-1200, 200, -900, 600), 96, 192);
        assert_eq!(rescaled.left, -1200);
        assert_eq!(rescaled.top, 200);
        assert_eq!(rescaled.width(), 600);
        assert_eq!(rescaled.height(), 800);
    }

    #[test]
    fn phase0_200_percent_dpi_physical_to_logical_cursor_mapping_no_drift() {
        // 200% DPI (192 DPI)：逻辑窗口 420×620 对应物理窗口 840×1240，放在负坐标左副屏
        let screen_dp = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(420.0, 620.0));
        let win_px = RectPx::new(-1840, 100, -1000, 1340);
        // 物理中心点 (-1420, 720) 必须精确映射回逻辑中心 (210.0, 310.0)
        let mapped = map_physical_cursor_to_logical((-1420, 720), win_px, screen_dp)
            .expect("200% DPI 中心点应成功映射");
        assert!((mapped.x - 210.0).abs() < 0.01, "mapped.x={}", mapped.x);
        assert!((mapped.y - 310.0).abs() < 0.01, "mapped.y={}", mapped.y);

        // 逻辑角色矩形映射到物理像素同样应严格对齐 2.0x
        let draw_dp = egui::Rect::from_min_max(egui::pos2(100.0, 200.0), egui::pos2(320.0, 520.0));
        let char_px = compute_character_physical_rect(win_px, draw_dp, screen_dp);
        assert_eq!(char_px, RectPx::new(-1640, 500, -1200, 1140));
    }

    #[test]
    fn phase0_same_monitor_fullscreen_excludes_shell_and_other_monitors() {
        let mon1 = RectPx::new(0, 0, 1920, 1080);
        let mon2 = RectPx::new(-2560, 0, 0, 1440);

        assert!(!is_same_monitor_fullscreen(
            mon1,
            "explorer.exe",
            "WorkerW",
            1,
            1,
            false,
            mon1
        ));
        assert!(!is_same_monitor_fullscreen(
            mon1,
            "explorer.exe",
            "Progman",
            1,
            1,
            true,
            mon1
        ));
        // 副屏全屏（monitor=2）绝不能隐藏主屏（monitor=1）的桌宠
        assert!(!is_same_monitor_fullscreen(
            mon2,
            "eldenring.exe",
            "ELDENRING",
            2,
            1,
            true,
            mon1
        ));
        // 同屏全屏视频/游戏触发
        assert!(is_same_monitor_fullscreen(
            mon1,
            "mpv.exe",
            "mpv",
            1,
            1,
            false,
            mon1
        ));
    }

    #[test]
    fn phase0_viewport_group_focus_prevents_collapse_on_intra_group_clicks() {
        let mut ctrl = PetWindowController::default();
        ctrl.open_input();
        let group = [101isize, 102, 103, 104]; // avatar, bubble, input_wing, settings

        // 1. 聚焦到实心 input_wing (103) 并走过 0.65s 宽限期
        let env_wing = PetEnvSample {
            foreground_hwnd: 103,
            viewport_group_hwnds: group,
            cursor_in_input_wing: true,
            ..Default::default()
        };
        for _ in 0..16 {
            ctrl.step(0.05, env_wing, false, false, false, false);
        }
        assert!(ctrl.input_open);

        // 2. 点击切换到同组内的 avatar (101) / bubble (102) / settings (104) → 绝不误收起！
        for &hwnd in &[101isize, 102, 104] {
            let env_intra = PetEnvSample {
                foreground_hwnd: hwnd,
                viewport_group_hwnds: group,
                cursor_in_window: true,
                ..Default::default()
            };
            ctrl.step(0.05, env_intra, false, false, false, false);
            assert!(ctrl.input_open, "组内切至 hwnd={hwnd} 不应误收起输入侧翼");
        }

        // 3. 点击切到组外外部应用 (999) → 立即收起输入侧翼
        let env_ext = PetEnvSample {
            foreground_hwnd: 999,
            viewport_group_hwnds: group,
            ..Default::default()
        };
        ctrl.step(0.05, env_ext, false, false, false, false);
        assert!(!ctrl.input_open, "切到视口组外应用后应立即收起输入侧翼");
    }

    #[test]
    fn phase0_avatar_and_wing_ex_styles_and_alpha_silhouette_override() {
        const NOACT: u32 = 0x0800_0000;
        const LAYERED: u32 = 0x0008_0000;
        const TRANS: u32 = 0x0000_0020;
        const TOOL: u32 = 0x0000_0080;
        const TOP: u32 = 0x0000_0008;
        const APP: u32 = 0x0004_0000;

        // Avatar 无论穿透还是实化，均锁定 NOACTIVATE | TOOLWINDOW | TOPMOST 且清除 APPWINDOW
        let av_pass = compute_avatar_ex_style(APP, true, NOACT, LAYERED, TRANS, TOOL, TOP, APP);
        assert_eq!(av_pass & (NOACT | TOOL | TOP | LAYERED | TRANS), NOACT | TOOL | TOP | LAYERED | TRANS);
        assert_eq!(av_pass & APP, 0);

        let av_solid = compute_avatar_ex_style(av_pass, false, NOACT, LAYERED, TRANS, TOOL, TOP, APP);
        assert_eq!(av_solid & (NOACT | TOOL | TOP), NOACT | TOOL | TOP);
        assert_eq!(av_solid & (LAYERED | TRANS | APP), 0);

        // 实心输入侧翼必须无 NOACTIVATE、无 TRANSPARENT、无 APPWINDOW，确保中文 IME 可聚焦
        let wing = compute_solid_wing_ex_style(APP | NOACT | TRANS, TOOL, TOP, APP, NOACT, TRANS);
        assert_eq!(wing & (TOOL | TOP), TOOL | TOP);
        assert_eq!(wing & (APP | NOACT | TRANS), 0);

        // 真实像素 Alpha 轮廓命中优先于旧硬编码矩形
        let mut ctrl = PetWindowController::default();
        ctrl.auto_avoid_cursor = false;
        ctrl.idle_seconds = 15.0;

        // 即使光标在旧矩形外 (0.10, 0.10)，只要发丝 Alpha 掩码命中 (Some(true)) 就不应穿透
        let env_hair_hit = PetEnvSample {
            cursor_in_window: true,
            cursor_norm: Some((0.10, 0.10)),
            alpha_silhouette_hit: Some(true),
            ..Default::default()
        };
        ctrl.step(0.05, env_hair_hit, false, false, false, false);
        assert!(!ctrl.click_through, "真实像素发丝命中时应阻断穿透允许互动");

        // 即使光标在旧矩形内 (0.50, 0.50)，只要真实像素为透明镂空 (Some(false)) 就应直接穿透
        let env_transparent_gap = PetEnvSample {
            cursor_in_window: true,
            cursor_norm: Some((0.50, 0.50)),
            alpha_silhouette_hit: Some(false),
            ..Default::default()
        };
        ctrl.step(0.05, env_transparent_gap, false, false, false, false);
        assert!(ctrl.click_through, "真实像素透明区应精确穿透");
    }

    #[test]
    fn phase0_high2_alt_hover_reaches_wing_across_10dp_gap_without_flicker() {
        let mut ctrl = PetWindowController::default();

        // 1. 在 Avatar 上按住 Alt 呼出侧翼
        let alt_on_avatar = PetEnvSample {
            cursor_in_window: true,
            cursor_norm: Some((0.5, 0.5)),
            alpha_silhouette_hit: Some(true),
            alt_held: true,
            ..Default::default()
        };
        ctrl.step(0.016, alt_on_avatar, false, false, false, false);
        assert!(ctrl.should_show_dock());
        assert!(!ctrl.click_through);

        // 2. 松开 Alt 并横向跨过 Avatar 与侧翼间的 10dp 间隙（耗时 ~120ms，双窗均未命中）
        let in_10dp_gap = PetEnvSample {
            cursor_in_window: false,
            cursor_in_input_wing: false,
            alpha_silhouette_hit: Some(false),
            alt_held: false,
            ..Default::default()
        };
        for _ in 0..8 {
            ctrl.step(0.016, in_10dp_gap, false, false, false, false);
            assert!(
                ctrl.should_show_dock(),
                "跨过 10dp 间隙期间侧翼绝不能瞬间 SW_HIDE 闪烁关闭"
            );
        }

        // 3. 光标成功滑入实心 InputWing 子视口内：持续保持可见供点击按钮或 TextEdit
        let in_wing = PetEnvSample {
            cursor_in_window: false,
            cursor_in_input_wing: true,
            alpha_silhouette_hit: Some(false),
            alt_held: false,
            ..Default::default()
        };
        for _ in 0..40 {
            ctrl.step(0.05, in_wing, false, false, false, false);
            assert!(ctrl.should_show_dock(), "光标已进入 InputWing 内，侧翼必须保持可达");
        }

        // 4. 光标移走离开整个视口组后（未点击输入框升级 open_input），快速衰减后自动收起
        for _ in 0..10 {
            ctrl.step(0.05, in_10dp_gap, false, false, false, false);
        }
        assert!(!ctrl.should_show_dock(), "离开视口组后侧翼应迅速收起");
    }

    #[test]
    fn phase0_high3_avatar_margin_stays_click_through_zorder_and_wing_zero_overlap() {
        // ① 即使 input_open == true，光标在 Avatar 顶部气泡留白区或透明边距时，Avatar 必须保持 click_through = true
        let mut ctrl = PetWindowController::default();
        ctrl.open_input();
        let env_top_bubble_margin = PetEnvSample {
            cursor_in_window: true,
            cursor_norm: Some((0.5, 0.12)),
            alpha_silhouette_hit: Some(false),
            window_focused: true,
            ..Default::default()
        };
        ctrl.step(0.016, env_top_bubble_margin, false, true, false, false);
        assert_eq!(ctrl.mode, PetVisibilityMode::Interactive);
        assert!(
            ctrl.click_through,
            "input_open 期间光标在透明气泡留白区时 Avatar 必须保持穿透，绝不吞掉 QuickBubble 点击"
        );

        let env_on_character = PetEnvSample {
            cursor_in_window: true,
            cursor_norm: Some((0.5, 0.55)),
            alpha_silhouette_hit: Some(true),
            window_focused: true,
            ..Default::default()
        };
        ctrl.step(0.016, env_on_character, false, true, false, false);
        assert!(
            !ctrl.click_through,
            "光标落在真实角色不透明轮廓上时应解除穿透允许摸头/拖拽"
        );

        // ② 样式自愈 SWP 标志：首次允许设 TOPMOST，后续必须带 SWP_NOZORDER 防止把 Avatar 抬到子视口之上
        const NOMOVE: u32 = 0x0002;
        const NOSIZE: u32 = 0x0001;
        const NOACT: u32 = 0x0010;
        const FRAME: u32 = 0x0020;
        const NOZ: u32 = 0x0004;
        let first_flags = compute_avatar_style_swp_flags(false, NOMOVE, NOSIZE, NOACT, FRAME, NOZ);
        let later_flags = compute_avatar_style_swp_flags(true, NOMOVE, NOSIZE, NOACT, FRAME, NOZ);
        assert_eq!(first_flags & NOZ, 0, "首次初始化应允许置入 HWND_TOPMOST");
        assert_eq!(later_flags & NOZ, NOZ, "后续样式同步必须带 SWP_NOZORDER 防 Z-order 倒挂");

        // ③ WingBeside 水平参考完整 avatar_rect：无论停靠右侧还是左翻，与 Avatar 零水平重叠！
        let mon = MonitorMetrics {
            monitor_handle: 1,
            monitor: RectPx::new(0, 0, 1920, 1080),
            work: RectPx::new(0, 0, 1920, 1040),
            dpi_x: 96,
            dpi_y: 96,
        };
        let avatar_mid = RectPx::new(400, 200, 820, 820);
        let char_mid = RectPx::new(490, 380, 730, 740);
        let wing_anchor_mid = compute_wing_anchor_rect(avatar_mid, char_mid);
        let wing_right = compute_anchored_physical_rect(
            wing_anchor_mid,
            (384.0, 120.0),
            AnchorPlacement::WingBeside,
            mon,
            10.0,
        );
        assert!(
            wing_right.left >= avatar_mid.right + 10,
            "右侧停靠应与 Avatar 零水平重叠: wing={wing_right:?}, avatar={avatar_mid:?}"
        );

        let avatar_right_edge = RectPx::new(1480, 200, 1900, 820);
        let char_right_edge = RectPx::new(1570, 380, 1810, 740);
        let wing_anchor_edge = compute_wing_anchor_rect(avatar_right_edge, char_right_edge);
        let wing_left = compute_anchored_physical_rect(
            wing_anchor_edge,
            (384.0, 120.0),
            AnchorPlacement::WingBeside,
            mon,
            10.0,
        );
        assert!(
            wing_left.right <= avatar_right_edge.left - 10,
            "左翻停靠应与 Avatar 零水平重叠: wing={wing_left:?}, avatar={avatar_right_edge:?}"
        );
    }

    #[test]
    fn phase1_wing_beside_expanded_soft_modal_zero_overlap_and_rcwork_clamp() {
        let expanded_dp = compute_input_wing_logical_size(true, true, 1.0, false);
        let compact_dp = compute_input_wing_logical_size(false, false, 0.0, false);
        let staged_dp = compute_input_wing_logical_size(false, false, 0.0, true);
        assert_eq!(expanded_dp.0, INPUT_WING_WIDTH_DP);
        assert!(expanded_dp.1 > compact_dp.1 + 250.0);
        assert!(
            staged_dp.1 >= compact_dp.1 + 48.0,
            "暂存芯片条展开时应预留足够高度: staged={staged_dp:?}, compact={compact_dp:?}"
        );

        // 1. 负坐标 150% DPI 左副屏展开柔接管：零水平重叠且严守 rcWork
        let left_150 = MonitorMetrics {
            monitor_handle: 0x3001,
            monitor: RectPx::new(-2560, 0, 0, 1440),
            work: RectPx::new(-2560, 0, 0, 1380),
            dpi_x: 144,
            dpi_y: 144,
        };
        let avatar_left_mid = RectPx::new(-1800, 500, -1380, 1120);
        let char_left_mid = RectPx::new(-1710, 680, -1470, 1040);
        let anchor_mid = compute_wing_anchor_rect(avatar_left_mid, char_left_mid);
        let wing_r = compute_anchored_physical_rect(
            anchor_mid,
            expanded_dp,
            AnchorPlacement::WingBeside,
            left_150,
            10.0,
        );
        assert!(
            wing_r.left >= avatar_left_mid.right + 15,
            "150% DPI 右侧展开应与 Avatar 零水平重叠: wing={wing_r:?}, avatar={avatar_left_mid:?}"
        );
        assert!(
            wing_r.top >= left_150.work.top && wing_r.bottom <= left_150.work.bottom,
            "展开柔接管垂直边界必须严守 rcWork: wing={wing_r:?}, work={:?}",
            left_150.work
        );

        // 右边缘左翻展开同样零重叠且严守 rcWork
        let avatar_left_edge = RectPx::new(-440, 760, -20, 1380);
        let char_left_edge = RectPx::new(-350, 940, -110, 1320);
        let anchor_edge = compute_wing_anchor_rect(avatar_left_edge, char_left_edge);
        let wing_l = compute_anchored_physical_rect(
            anchor_edge,
            expanded_dp,
            AnchorPlacement::WingBeside,
            left_150,
            10.0,
        );
        assert!(
            wing_l.right <= avatar_left_edge.left - 15,
            "左翻展开柔接管应与 Avatar 零水平重叠: wing={wing_l:?}, avatar={avatar_left_edge:?}"
        );
        assert!(wing_l.left >= left_150.work.left && wing_l.bottom <= left_150.work.bottom);

        // 2. 极端低矮屏 + 200% DPI：展开高度超出 work.height 时必须被钳位到 rcWork 内部
        let short_200 = MonitorMetrics {
            monitor_handle: 0x3002,
            monitor: RectPx::new(0, 0, 1920, 760),
            work: RectPx::new(0, 0, 1920, 720),
            dpi_x: 192,
            dpi_y: 192,
        };
        let avatar_short = RectPx::new(100, 80, 520, 700);
        let anchor_short = compute_wing_anchor_rect(avatar_short, avatar_short);
        let wing_short = compute_anchored_physical_rect(
            anchor_short,
            expanded_dp,
            AnchorPlacement::WingBeside,
            short_200,
            10.0,
        );
        assert!(wing_short.top >= short_200.work.top);
        assert!(wing_short.bottom <= short_200.work.bottom);
        assert!(wing_short.left >= avatar_short.right + 20);

        // 3. modal_pinned 期间侧翼持续可见，且 Avatar 透明留白仍保持穿透（HIGH-3 不变量）
        let mut ctrl = PetWindowController::default();
        ctrl.modal_pinned = true;
        let env_margin = PetEnvSample {
            cursor_in_window: true,
            cursor_norm: Some((0.05, 0.05)),
            alpha_silhouette_hit: Some(false),
            ..Default::default()
        };
        ctrl.step(0.016, env_margin, false, false, false, false);
        assert!(ctrl.should_show_dock());
        assert!(ctrl.click_through, "柔接管展开时 Avatar 透明留白仍必须保持点击穿透");

        // 4. Phase 2：staging_pinned 期间用户切去资源管理器继续连拖附件时，InputWing 不因失焦误收起
        let mut st_ctrl = PetWindowController::default();
        st_ctrl.open_input();
        st_ctrl.staging_pinned = true;
        let group = [101isize, 102, 103, 104];
        let focused = PetEnvSample {
            foreground_hwnd: 103,
            viewport_group_hwnds: group,
            ..Default::default()
        };
        for _ in 0..16 {
            st_ctrl.step(0.05, focused, false, false, false, false);
        }
        let blurred = PetEnvSample {
            foreground_hwnd: 999,
            viewport_group_hwnds: group,
            ..Default::default()
        };
        st_ctrl.step(0.05, blurred, false, false, false, false);
        assert!(
            st_ctrl.input_open && st_ctrl.should_show_dock(),
            "暂存槽非空时切去外部应用连拖文件，InputWing 不应因失焦自动收起"
        );
    }

    #[cfg(windows)]
    #[test]
    fn quick_bubble_dwm_blur_behind_abi_matches_pshpack1() {
        // Microsoft dwmapi.h 使用 #include <pshpack1.h>：
        // u32 (4) + BOOL (4) + HRGN (usize) + BOOL (4)
        let expected = 4 + 4 + std::mem::size_of::<*mut c_void>() + 4;
        assert_eq!(
            std::mem::size_of::<win32_ffi::DwmBlurBehind>(),
            expected,
            "DwmBlurBehind 必须保持 1 字节对齐 ABI 与 DwmEnableBlurBehindWindow 匹配"
        );
        assert_eq!(std::mem::size_of::<win32_ffi::AccentPolicy>(), 16);
        assert_eq!(
            std::mem::size_of::<win32_ffi::WindowCompositionAttributeData>(),
            if cfg!(target_pointer_width = "64") { 24 } else { 12 }
        );
        assert_eq!(pack_win32_abgr(0x12, 0x16, 0x24, 0x62), 0x6224_1612);
        assert_eq!(pack_win32_colorref(0x4E, 0x56, 0x76), 0x0076_564E);
        assert_eq!(std::mem::size_of::<win32_ffi::DwmMargins>(), 16);

        // 剥离 WS_CAPTION | WS_SYSMENU 等标题栏系统菜单位，根治 Win11 DWM 右上角红色关闭叉，同时保留 WS_VISIBLE
        let ws_visible = 0x1000_0000_u32;
        let ws_popup = 0x8000_0000_u32;
        let ws_clipchildren = 0x0200_0000_u32;
        let ws_clipsiblings = 0x0400_0000_u32;
        let ws_caption = 0x00C0_0000_u32;
        let ws_sysmenu = 0x0008_0000_u32;
        let ws_thickframe = 0x0004_0000_u32;
        let strip = ws_caption | ws_sysmenu | ws_thickframe;
        let raw = ws_visible | ws_caption | ws_sysmenu | ws_thickframe;
        let clean = compute_frosted_wing_style(raw, ws_popup, ws_clipchildren, ws_clipsiblings, strip);
        assert_eq!(clean & strip, 0, "不得残留 WS_CAPTION/WS_SYSMENU/WS_THICKFRAME");
        assert_ne!(clean & ws_visible, 0, "必须保留既有可见位");
        assert_ne!(clean & ws_popup, 0, "必须保持 WS_POPUP 样式");
    }

    #[test]
    fn adaptive_wing_sizing_minimal_companion_and_roomy_focus_and_avatar_foot_anchor() {
        // 1. 伴聊极简默认态仅需单行 ~54dp 磨砂胶囊
        let mini = compute_adaptive_wing_logical_size(
            false,
            408.0,
            FOCUS_WING_DEFAULT_SIZE_DP,
            false,
            false,
            0.0,
            false,
            0.0,
            false,
        );
        assert_eq!(mini, (408.0, 54.0));

        // 2. 专注模式使用宽敞可调尺寸（默认 560x520）并严格钳位上下界
        let focus_def = compute_adaptive_wing_logical_size(
            true,
            408.0,
            FOCUS_WING_DEFAULT_SIZE_DP,
            false,
            false,
            0.0,
            false,
            0.0,
            false,
        );
        assert_eq!(focus_def, (560.0, 520.0));
        assert_eq!(clamp_focus_wing_size([9999.0, 100.0]), [920.0, 360.0]);
        assert_eq!(clamp_companion_wing_width(200.0), 320.0);

        // 3. 桌宠按脚部中点等比缩放：bottom 锚点原地不动，水平中心对齐，严格锁定 420:620 比例
        let mon = MonitorMetrics {
            monitor_handle: 1,
            monitor: RectPx::new(0, 0, 1920, 1080),
            work: RectPx::new(0, 0, 1920, 1040),
            dpi_x: 96,
            dpi_y: 96,
        };
        let cur = RectPx::new(1000, 380, 1420, 1000);
        let big = compute_scaled_avatar_rect_px(cur, 1.25, mon);
        assert_eq!(big.bottom, 1000);
        assert_eq!(big.width(), 525);
        assert_eq!(big.height(), 775);
        assert!((big.left + big.width() / 2 - 1210).abs() <= 1);

        // 4. 小屏工作区受限时也严格保持 Live2D 原始宽高比（420/620 ≈ 0.6774），绝不压扁或拉瘦
        let small_mon = MonitorMetrics {
            monitor_handle: 2,
            monitor: RectPx::new(0, 0, 1280, 720),
            work: RectPx::new(0, 0, 1280, 680),
            dpi_x: 96,
            dpi_y: 96,
        };
        let clamped_big = compute_scaled_avatar_rect_px(cur, 1.60, small_mon);
        let ratio = clamped_big.width() as f32 / clamped_big.height() as f32;
        let expected_ratio = AVATAR_BASE_WIDTH_DP / AVATAR_BASE_HEIGHT_DP;
        assert!(
            (ratio - expected_ratio).abs() < 0.01,
            "受屏高钳位时必须严格锁死 Live2D 宽高比: got={ratio:.4}, expected={expected_ratio:.4}"
        );

        // 5. 伴聊展开态同时存在后台已完成 + 待发送附件时预留高度充裕，不裁切底栏
        let combo = compute_adaptive_wing_logical_size(
            false,
            412.0,
            FOCUS_WING_DEFAULT_SIZE_DP,
            true,
            true,
            0.0,
            true,
            0.0,
            false,
        );
        assert!(combo.1 >= 264.0, "后台+附件组合态高度不足: {}", combo.1);
    }

    #[test]
    fn layered_click_through_waits_for_visible_warmup_and_strips_on_hide() {
        // 隐藏态永不挂 WS_EX_LAYERED，避免 ShowWindow(SW_SHOWNOACTIVATE) 触发 Win32 整窗隐形
        assert!(!compute_layered_passthrough_ready(false, 0, true));
        assert!(!compute_layered_passthrough_ready(false, 3, true));
        // 刚显现的预热帧内保持非 layered，让 DWM 先完成真实 WGL 像素级透明合成
        assert!(!compute_layered_passthrough_ready(true, 3, true));
        assert!(!compute_layered_passthrough_ready(true, 1, true));
        // 预热完成后按需开启/关闭穿透（悬停操作条时为 false，其余区域为 true）
        assert!(compute_layered_passthrough_ready(true, 0, true));
        assert!(!compute_layered_passthrough_ready(true, 0, false));
    }
}
