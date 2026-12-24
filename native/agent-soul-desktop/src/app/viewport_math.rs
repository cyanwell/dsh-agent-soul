#[allow(unused_imports)]
use crate::*;
/// Core 与桌面端严格 SemVer 对比关系。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CoreVersionRelation {
    /// Core 版本严格旧于桌面端（需提示平滑重启 Core 升级）。
    CoreOlder(String),
    /// Core 版本严格新于桌面端（提示检查桌面端更新，绝不允许降级 Core）。
    CoreNewer(String),
}

/// 基于严格 SemVer 分类 Core 与桌面端版本关系（相等或空串返回 `None`）。
pub(crate) fn classify_core_version_relation(core_raw: &str, app_raw: &str) -> Option<CoreVersionRelation> {
    let core_norm = core_raw.trim().trim_start_matches(['v', 'V']).trim();
    let app_norm = app_raw.trim().trim_start_matches(['v', 'V']).trim();
    if core_norm.is_empty() || app_norm.is_empty() {
        return None;
    }
    match config::compare_semver(core_norm, app_norm) {
        std::cmp::Ordering::Equal => None,
        std::cmp::Ordering::Less => Some(CoreVersionRelation::CoreOlder(core_norm.to_string())),
        std::cmp::Ordering::Greater => Some(CoreVersionRelation::CoreNewer(core_norm.to_string())),
    }
}

/// 计算全站对称悬空液璃剧场内容矩形（居中平衡最大宽度 1180px，全宽原样返回）。
pub(crate) fn compute_theater_content_rect(avail: Rect, centered: bool) -> Rect {
    const THEATER_MAX_WIDTH: f32 = 1180.0;
    if !centered || avail.width() <= THEATER_MAX_WIDTH + 24.0 {
        return avail;
    }
    let pad_x = (avail.width() - THEATER_MAX_WIDTH) * 0.5;
    Rect::from_min_max(
        pos2(avail.left() + pad_x, avail.top()),
        pos2(avail.right() - pad_x, avail.bottom()),
    )
}

/// P3R 左侧 `68px` 换魂色环安全区与全站 `1180px` 居中剧场对称计算：
/// - 居中模式且视口足够宽：直接以真视口中心居中，左右自然避让 `68px`，中心零偏移；
/// - 居中模式但中等视口：左右对称扣除 `68px` 安全区后再居中，彻底消除旧版单边扣除导致的向右偏 34px；
/// - 铺满全宽模式：仅左侧预留 `68px` 避让色环。
/// ION Style v3.0 光学与模糊预算统一护栏：
/// - `EditorialPaper` 与 `EndfieldIndustrial` 强制零模糊 (`BlurSourceLayer::None`, `refraction_strength = 0.0`)；
/// - 其余液态玻璃/氛围玻璃家族严格遵守 `ST-LG-1` 单通道折射上限 `<= 0.06`。
pub(crate) fn enforce_sdf_archetype_optical_budget(
    style: &mut soul_gfx::SdfSurfaceStyle,
    tp: &theme::ThemePalette,
    blur_layer: soul_gfx::BlurSourceLayer,
    force_zero_blur: bool,
) {
    if force_zero_blur || tp.uses_zero_blur() || tp.uses_24px_microgrid() {
        style.blur_layer = soul_gfx::BlurSourceLayer::None;
        style.refraction_strength = 0.0;
        if tp.archetype().is_editorial_paper() {
            style.shadow_blur = 0.0;
        }
    } else {
        style.blur_layer = blur_layer;
        style.refraction_strength = tp.glass_refraction.clamp(0.0, 0.06);
    }
}

/// ION Style v3.0：`EndfieldIndustrial` 专属 24px 微栅格与十字准星标尺刻痕（仅静态 0Hz 绘制）。
pub(crate) fn paint_24px_endfield_microgrid(
    painter: &egui::Painter,
    rect: Rect,
    tp: &theme::ThemePalette,
) {
    let grid_col = palette::with_alpha(tp.hairline, 28);
    let step = 24.0_f32;
    let mut x = rect.left() + step;
    while x < rect.right() {
        painter.line_segment(
            [pos2(x, rect.top()), pos2(x, rect.bottom())],
            Stroke::new(0.5_f32, grid_col),
        );
        x += step;
    }
    let mut y = rect.top() + step;
    while y < rect.bottom() {
        painter.line_segment(
            [pos2(rect.left(), y), pos2(rect.right(), y)],
            Stroke::new(0.5_f32, grid_col),
        );
        y += step;
    }
    let cross_col = palette::with_alpha(tp.accent_primary, 72);
    for (cx, cy) in [
        (rect.left() + 48.0, rect.top() + 48.0),
        (rect.right() - 48.0, rect.top() + 48.0),
    ] {
        painter.line_segment(
            [pos2(cx - 4.0, cy), pos2(cx + 4.0, cy)],
            Stroke::new(0.8_f32, cross_col),
        );
        painter.line_segment(
            [pos2(cx, cy - 4.0), pos2(cx, cy + 4.0)],
            Stroke::new(0.8_f32, cross_col),
        );
    }
}

pub(crate) fn compute_p3r_safe_theater_rect(avail: Rect, centered: bool, reserve_left_dock: bool) -> Rect {
    const LEFT_DOCK_SAFE_PX: f32 = 68.0;
    if !reserve_left_dock {
        return compute_theater_content_rect(avail, centered);
    }
    if centered {
        let ideal = compute_theater_content_rect(avail, true);
        if ideal.left() >= avail.left() + LEFT_DOCK_SAFE_PX {
            return ideal;
        }
        let sym = Rect::from_min_max(
            pos2(avail.left() + LEFT_DOCK_SAFE_PX, avail.top()),
            pos2(
                (avail.right() - LEFT_DOCK_SAFE_PX).max(avail.left() + LEFT_DOCK_SAFE_PX + 120.0),
                avail.bottom(),
            ),
        );
        compute_theater_content_rect(sym, true)
    } else {
        Rect::from_min_max(
            pos2(avail.left() + LEFT_DOCK_SAFE_PX, avail.top()),
            avail.max,
        )
    }
}

/// 纯赏壁纸模式按 `Esc` 恢复辅助函数（返回 `true` 表示本次消费了 Esc 并已退出纯赏模式）。
pub(crate) fn handle_pure_wallpaper_escape(pure_mode: &mut bool, esc_pressed: bool) -> bool {
    if *pure_mode && esc_pressed {
        *pure_mode = false;
        true
    } else {
        false
    }
}

/// 解析当前 P3R 激活角色与画风（攻 = `AllOut/_s2`，立 = `Portrait/_s1`）。
pub(crate) fn resolve_p3r_cast_and_style(
    cast_id: Option<&str>,
    slug: Option<&str>,
    fallback_style: ui_assets::P3rWallpaperStyle,
) -> (String, ui_assets::P3rWallpaperStyle) {
    let slug_low = slug.unwrap_or("").trim().to_ascii_lowercase();
    let style = if slug_low.ends_with("_s1") || slug_low.ends_with("-s1") {
        ui_assets::P3rWallpaperStyle::Portrait
    } else if slug_low.ends_with("_s2") || slug_low.ends_with("-s2") {
        ui_assets::P3rWallpaperStyle::AllOut
    } else {
        fallback_style
    };
    let cast = cast_id
        .and_then(theme::normalize_p3r_cast_id)
        .or_else(|| {
            let prefix = slug_low.split(['_', '-']).next().unwrap_or("");
            theme::normalize_p3r_cast_id(prefix)
        })
        .unwrap_or("deepseek")
        .to_string();
    (cast, style)
}

/// 为指定 01-09 角色与画风解析规范壁纸 slug（优先匹配已发现目录，无本地图时回退规范 slug）。
#[cfg(test)]
pub(crate) fn resolve_p3r_target_slug(
    catalog: &P3rWallpaperCatalog,
    norm_cast: &str,
    style: ui_assets::P3rWallpaperStyle,
) -> String {
    let matches_char = |e: &ui_assets::P3rWallpaperEntry| -> bool {
        e.character_id.eq_ignore_ascii_case(norm_cast)
            || (norm_cast == "gpt" && e.character_id.eq_ignore_ascii_case("chatgpt"))
            || theme::normalize_p3r_cast_id(e.character_id) == Some(norm_cast)
    };
    if let Some(found) = catalog
        .entries()
        .iter()
        .find(|e| matches_char(e) && e.style == style)
        .or_else(|| catalog.entries().iter().find(|e| matches_char(e)))
    {
        return found.slug.clone();
    }
    let char_slug = if norm_cast == "gpt" {
        "chatgpt"
    } else {
        norm_cast
    };
    format!("{}_{}", char_slug, style.slug_suffix())
}

/// 动态托盘悬停 Tooltip 格式化（纯简体中文、零 Emoji/豆腐块）。
pub(crate) fn format_tray_tooltip(
    online: bool,
    latency_ms: Option<u64>,
    sleeping_in_tray: bool,
    available_update_ver: Option<&str>,
) -> String {
    if let Some(ver) = available_update_ver
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return format!("AgentSoul v{APP_VERSION} · 发现新版本 v{ver}");
    }
    if !online {
        return format!("AgentSoul v{APP_VERSION} · 连接中");
    }
    if sleeping_in_tray {
        if let Some(ms) = latency_ms {
            format!("AgentSoul v{APP_VERSION} · 后台待命 (延迟 {ms}ms)")
        } else {
            format!("AgentSoul v{APP_VERSION} · 后台待命")
        }
    } else if let Some(ms) = latency_ms {
        format!("AgentSoul v{APP_VERSION} · 在线 (延迟 {ms}ms)")
    } else {
        format!("AgentSoul v{APP_VERSION} · 在线")
    }
}

/// 分级动态帧率门控输入快照（纯数据，便于跨工况单元测试锁定节能回归）。
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct RepaintBudgetInput {
    pub(crate) hidden_or_minimized: bool,
    pub(crate) low_power_lite_mode: bool,
    pub(crate) wallpaper_mounted: bool,
    pub(crate) floating_companion_open: bool,
    pub(crate) floating_active_60fps: bool,
    pub(crate) focused: bool,
    pub(crate) motion_mode: theme::MotionMode,
    pub(crate) springs_or_morph_active: bool,
    pub(crate) is_stage_tab: bool,
    pub(crate) chat_rig_visible: bool,
    pub(crate) active_rig_motion: bool,
    pub(crate) speaking: bool,
    pub(crate) voice_playing: bool,
    pub(crate) online: bool,
    pub(crate) update_downloading: bool,
    pub(crate) auto_check_pending: bool,
    pub(crate) toast_active: bool,
}

/// Hidden and legacy power paths retain coarse millisecond budgets. Normal foreground cadence is owned by `FrameScheduler`.
pub(crate) fn compute_idle_repaint_interval_ms(i: RepaintBudgetInput) -> Option<u64> {
    // 0. 纯白极简低功耗模式：彻底消灭空闲高频 60fps/30fps 重绘！
    //    最小化/隐藏托盘时完全事件驱动（返回 None），前台空闲仅保留 >= 2000ms 极低频心跳。
    if i.low_power_lite_mode {
        if i.hidden_or_minimized {
            if !i.online || i.update_downloading {
                return Some(2500);
            }
            return None;
        }
        if i.speaking || i.voice_playing {
            return Some(120);
        }
        if !i.online || i.update_downloading {
            return Some(1000);
        }
        if i.toast_active || i.auto_check_pending {
            return Some(1500);
        }
        return Some(if i.focused { 2000 } else { 3000 });
    }

    if i.hidden_or_minimized {
        if i.floating_companion_open {
            return None;
        }
        return Some(5000);
    }

    if i.springs_or_morph_active && i.motion_mode != theme::MotionMode::Off {
        return Some(7);
    }

    // 动态壁纸挂载态（未遮挡进入主循环时）：稳定 30fps/12.5fps/1fps 丝滑驱动，杜绝失焦跌成 1~4fps 幻灯片
    if i.wallpaper_mounted {
        return match i.motion_mode {
            theme::MotionMode::Full | theme::MotionMode::Reduced => Some(7),
            theme::MotionMode::Off => None,
        };
    }

    let rig_surface = i.is_stage_tab || i.chat_rig_visible;
    if i.floating_active_60fps && i.motion_mode != theme::MotionMode::Off {
        return Some(7);
    }

    if i.focused {
        if rig_surface {
            if i.motion_mode == theme::MotionMode::Off {
                if i.speaking || i.voice_playing {
                    return Some(7);
                }
                return None;
            }
            if i.active_rig_motion {
                return Some(7);
            }
            return None;
        }
        if i.floating_companion_open && i.motion_mode != theme::MotionMode::Off {
            return Some(7);
        }
        if i.speaking || i.voice_playing {
            return Some(7);
        }
        if !i.online || i.update_downloading {
            return Some(400);
        }
        if i.auto_check_pending || i.toast_active {
            return Some(1000);
        }
        return None;
    }

    // 窗口失焦降频节电档
    if i.speaking || i.voice_playing {
        return Some(7);
    }
    if i.floating_companion_open && i.motion_mode != theme::MotionMode::Off {
        return Some(7);
    }
    if rig_surface && i.active_rig_motion && i.motion_mode != theme::MotionMode::Off {
        return Some(7);
    }
    if !i.online || i.update_downloading {
        return Some(800);
    }
    None
}

#[cfg(test)]
pub(crate) fn compute_floating_repaint_interval_us(
    hovered: bool,
    hud_animating: bool,
    quick_chat_open: bool,
    show_all_motions: bool,
    rig_active: bool,
    voice_energy: f32,
    has_whisper: bool,
    passthrough: bool,
) -> u64 {
    if hovered
        || hud_animating
        || quick_chat_open
        || show_all_motions
        || rig_active
        || voice_energy > 0.02
        || has_whisper
    {
        frame_scheduler::TARGET_FRAME_PERIOD.as_micros() as u64
    } else if passthrough {
        120_000
    } else {
        0
    }
}
/// 桌面端独占主题 ID 判定（Web Core 未必注册，禁止参与 Core 同步或充当 Core `paletteThemeId`）。
pub(crate) fn is_desktop_only_theme_id(raw_id: &str) -> bool {
    matches!(
        raw_id.trim().to_ascii_lowercase().as_str(),
        "tide-letter-r2" | "tide-r2"
    )
}

/// 过滤发往 Core `POST /api/themes/active` 的 overrides 中 Core 不认识的桌面端独占 `paletteThemeId`。
/// 返回 `true` 表示确实清理了字段。
pub(crate) fn sanitize_overrides_for_core_sync(
    overrides: &mut models::ThemeOverridesRemoteDto,
) -> bool {
    let invalid_palette = overrides
        .palette_theme_id
        .as_deref()
        .is_some_and(is_desktop_only_theme_id);
    if invalid_palette {
        overrides.palette_theme_id = None;
        true
    } else {
        false
    }
}

/// 判定 Core `POST /api/themes/active` 错误是否属于永久客户端错误（绝不重试、绝不拉取目录）。
pub(crate) fn is_permanent_theme_sync_error(status_code: u16, error_msg: Option<&str>) -> bool {
    if matches!(status_code, 400 | 404 | 422) {
        return true;
    }
    error_msg.is_some_and(|raw| {
        let lower = raw.to_ascii_lowercase();
        raw.contains("不存在") || lower.contains("not found") || lower.contains("invalid")
    })
}

/// 临时冲突（409）/ 网络 / 5xx 错误的指数退避曲线：2s -> 5s -> 15s，最多重试 3 次。
pub(crate) fn theme_sync_retry_backoff(retry_count: u8) -> Option<Duration> {
    match retry_count {
        0 => Some(Duration::from_secs(2)),
        1 => Some(Duration::from_secs(5)),
        2 => Some(Duration::from_secs(15)),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CoreThemeSyncFailureDecision {
    /// 永久客户端错误：立即清除 pending intent（并在色板相关时清除无效 paletteThemeId），绝不重试。
    DropPermanent { purge_palette: bool },
    /// 临时错误：在退避间隔后重试（1..=3）。
    RetryAfter {
        next_retry_count: u8,
        delay: Duration,
    },
    /// 已达 3 次退避重试上限：放弃并清除 pending intent。
    GiveUpExhausted,
}

pub(crate) fn decide_core_theme_sync_failure(
    status_code: u16,
    conflict: bool,
    error_msg: Option<&str>,
    current_retry_count: u8,
) -> CoreThemeSyncFailureDecision {
    if !conflict && is_permanent_theme_sync_error(status_code, error_msg) {
        let purge_palette = status_code == 404
            || status_code == 400
            || status_code == 422
            || error_msg.is_some_and(|m| {
                let l = m.to_ascii_lowercase();
                m.contains("色板") || l.contains("palette")
            });
        return CoreThemeSyncFailureDecision::DropPermanent { purge_palette };
    }
    match theme_sync_retry_backoff(current_retry_count) {
        Some(delay) => CoreThemeSyncFailureDecision::RetryAfter {
            next_retry_count: current_retry_count.saturating_add(1),
            delay,
        },
        None => CoreThemeSyncFailureDecision::GiveUpExhausted,
    }
}
/// 计算 P3R 悬浮换魂色环的水平停靠坐标：
/// - 无左侧 248px 蓝图侧边栏时停靠屏幕左缘 `8.0`；
/// - 存在左侧 248px 蓝图侧边栏（记忆档案 / 系统校准手册）时停靠屏幕右缘，确保零遮挡。
pub(crate) fn p3r_soul_dock_pos_x(screen: Rect, has_left_arc_sidebar: bool) -> f32 {
    if has_left_arc_sidebar {
        (screen.right() - 52.0).max(256.0)
    } else {
        8.0
    }
}

/// 渲染 TideArc 记忆子页（3D 记忆星图 / 认知与情绪 / 既视感 / 日记等）顶部固定 36px 通栏返回条。
/// 严禁使用 `ui.horizontal_centered`，以固定高度 `allocate_ui_with_layout` 保证下方 >92% 视口留给子页正文。
pub(crate) fn render_tide_memory_subpage_topbar(
    ui: &mut Ui,
    tp: &theme::ThemePalette,
    current_label: &str,
    elapsed: f32,
) -> bool {
    let mut back_clicked = false;
    let bar_w = ui.available_width().max(240.0);
    Frame::NONE
        .fill(palette::with_alpha(tp.surface_1, 236))
        .stroke(Stroke::new(
            1.0_f32,
            palette::with_alpha(tp.hairline, 155),
        ))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                vec2((bar_w - 20.0).max(120.0), 28.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    let (arrow_r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    let c = arrow_r.center();
                    ui.painter().add(Shape::line(
                        vec![
                            pos2(c.x + 2.6, c.y - 4.2),
                            pos2(c.x - 2.4, c.y),
                            pos2(c.x + 2.6, c.y + 4.2),
                        ],
                        Stroke::new(1.5_f32, tp.accent_primary),
                    ));
                    if action_pill_button(
                        ui,
                        None,
                        "返回记忆中枢",
                        tp.accent_primary,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        back_clicked = true;
                    }
                    ui.label(RichText::new("·").size(12.5).color(tp.text_muted));
                    ui.label(ui_kit::bold_text(current_label, 12.5, tp.text_primary));
                },
            );
        });
    back_clicked
}
