//! `soul_gfx::stage_widgets` —— 旗舰主题皮肤专属纯矢量高审美仪轨与签名装饰原语库（100% 零豆腐块风险）。
//!
//! 涵盖：
//! 1. `paint_prism_hex_core_and_connectors`（01 玄曜棱镜：六边形核芯 + 45° 精密折线拓扑连接器）；
//! 2. `paint_abyssal_sonar_and_depth_gauge`（04 深海鲸歌：实时声呐双频波形 + `80K` 上下文三水位深度标尺）；
//! 3. `paint_swallowtail_bookmark`（08 白昼温室：右上角燕尾彩色活页书签索引）；
//! 4. `paint_cinnabar_seal_stamp`（03 天青宋韵：东方朱砂篆印双线章框）；
//! 5. `paint_astrolabe_brass_arcs`（09 星象仪轨：`0.75px` 香槟黄铜星象细弧与星座连线）；
//! 6. `paint_golden_dusk_audio_spectrum`（10 暖暮书斋：落日暖金音频微频谱柱阵）；
//! 7. `paint_spatial_astral_halo`（02 星穹液璃：右上 1px 液态折射微弧高光）；
//! 8. `paint_card_theme_ornament`（卡片级克制签名微饰调度器，令旗舰主题卡片一眼可辨）。

use crate::theme::{
    active_motion_mode, active_palette, palette, scaled_px, MotionMode, StageWidgetStyle,
    SurfaceStyleOverride, ThemePalette,
};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Shape, Stroke,
    StrokeKind,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// 集中式动效时间换算：`Full => elapsed`、`Reduced => elapsed * 0.25`、`Off => 0.0`（静止不跳动）。
#[inline]
pub fn effective_elapsed(elapsed: f32) -> f32 {
    match active_motion_mode() {
        MotionMode::Full => elapsed,
        MotionMode::Reduced => elapsed * 0.25,
        MotionMode::Off => 0.0,
    }
}

/// 01 `ObsidianPrism`：绘制六边形棱镜核芯 + 45° 精密折线连接器与焊点。
pub fn paint_prism_hex_core_and_connectors(
    painter: &Painter,
    core_center: Pos2,
    core_radius: f32,
    targets: &[Pos2],
    accent: Color32,
    secondary: Color32,
    elapsed: f32,
) {
    let r = core_radius.max(6.0);
    let eff_t = effective_elapsed(elapsed);
    let pulse = if active_motion_mode() == MotionMode::Off {
        0.65
    } else {
        0.5 + 0.5 * (eff_t * 2.4).sin()
    };

    // 1. 45° 精密折线拓扑连接器（先走 45° 斜线段再水平/垂直抵达目标点）
    let line_stroke = Stroke::new(1.1_f32, palette::with_alpha(accent, 145));
    for &dst in targets {
        let dx = dst.x - core_center.x;
        let dy = dst.y - core_center.y;
        let diag = dx.abs().min(dy.abs()) * 0.65;
        let knee = pos2(
            core_center.x + dx.signum() * diag,
            core_center.y + dy.signum() * diag,
        );
        painter.add(Shape::line(vec![core_center, knee, dst], line_stroke));
        painter.circle_filled(knee, 2.0, palette::with_alpha(secondary, 195));
        painter.circle_filled(dst, 2.6, accent);
    }

    // 2. 外层与内层尖顶六边形棱镜核芯
    let outer_hex = regular_hexagon_points(core_center, r, true);
    let inner_hex = regular_hexagon_points(core_center, r * (0.56 + 0.06 * pulse), true);
    painter.add(Shape::convex_polygon(
        outer_hex.clone(),
        palette::with_alpha(accent, 28),
        Stroke::new(1.35_f32, accent),
    ));
    painter.add(Shape::convex_polygon(
        inner_hex,
        palette::with_alpha(secondary, (76.0 + 48.0 * pulse) as u8),
        Stroke::new(0.95_f32, palette::with_alpha(secondary, 210)),
    ));
    painter.circle_filled(
        core_center,
        (r * 0.18).max(1.8),
        active_palette().specular_rim,
    );
}

/// 04 `AbyssalBiolume`：绘制深海实时声呐双频正弦波形 + `80K` 三水位深度标尺 (`0.0..=1.0` 水位比例)。
pub fn paint_abyssal_sonar_and_depth_gauge(
    painter: &Painter,
    rect: Rect,
    watermark_ratio: f32,
    tp: &ThemePalette,
    elapsed: f32,
) {
    if rect.width() < 48.0 || rect.height() < 18.0 {
        return;
    }
    let ratio = watermark_ratio.clamp(0.0, 1.0);
    let gauge_w = (rect.width() * 0.34).clamp(52.0, 96.0);
    let wave_rect = Rect::from_min_max(
        rect.left_top(),
        pos2(
            (rect.right() - gauge_w - 8.0).max(rect.left() + 20.0),
            rect.bottom(),
        ),
    );
    let gauge_rect = Rect::from_min_max(
        pos2(rect.right() - gauge_w, rect.top()),
        rect.right_bottom(),
    );

    // 1. 声呐双频流光波形
    let samples = 28usize;
    let mut main_wave = Vec::with_capacity(samples + 1);
    let mut sub_wave = Vec::with_capacity(samples + 1);
    let amp = (wave_rect.height() * 0.34).clamp(3.0, 14.0);
    let mid_y = wave_rect.center().y;
    let eff_t = effective_elapsed(elapsed);
    for i in 0..=samples {
        let u = i as f32 / samples as f32;
        let x = wave_rect.left() + u * wave_rect.width();
        let env = (u * PI).sin();
        let y1 = mid_y
            + ((u * 10.5 - eff_t * 2.8).sin() * 0.7 + (u * 21.0 + eff_t * 1.7).cos() * 0.3)
                * amp
                * env;
        let y2 = mid_y + ((u * 8.0 - eff_t * 1.9 + 1.2).sin()) * (amp * 0.58) * env;
        main_wave.push(pos2(x, y1));
        sub_wave.push(pos2(x, y2));
    }
    painter.add(Shape::line(
        sub_wave,
        Stroke::new(1.0_f32, palette::with_alpha(tp.accent_secondary, 115)),
    ));
    painter.add(Shape::line(
        main_wave,
        Stroke::new(1.45_f32, palette::with_alpha(tp.accent_primary, 225)),
    ));

    // 2. 80K 三水位深度标尺（安全荧光青 -> 65% 鎏金换气 -> 85% 警戒珊瑚红）
    let bar_y = gauge_rect.center().y + 3.0;
    let track = Rect::from_min_max(
        pos2(gauge_rect.left(), bar_y - 2.0),
        pos2(gauge_rect.right(), bar_y + 2.0),
    );
    painter.rect_filled(
        track,
        CornerRadius::same(2),
        palette::with_alpha(tp.hairline, 165),
    );
    let level_col = if ratio >= 0.85 {
        tp.semantic_err
    } else if ratio >= 0.65 {
        tp.accent_warm
    } else {
        tp.accent_primary
    };
    let fill_w = (track.width() * ratio).max(3.0);
    painter.rect_filled(
        Rect::from_min_size(track.left_top(), vec2(fill_w, track.height())),
        CornerRadius::same(2),
        level_col,
    );
    // 刻度短线 + "80K" 标签
    for frac in [0.25_f32, 0.5, 0.75, 1.0] {
        let tx = track.left() + track.width() * frac;
        painter.line_segment(
            [pos2(tx, track.top() - 2.5), pos2(tx, track.top())],
            Stroke::new(0.9_f32, palette::with_alpha(tp.text_muted, 145)),
        );
    }
    painter.text(
        pos2(gauge_rect.right(), gauge_rect.top()),
        Align2::RIGHT_TOP,
        "80K",
        FontId::monospace(scaled_px(11.0)),
        tp.text_muted,
    );
}

/// 08 `SunlitConservatory`：在卡片右上角绘制精装手账燕尾彩色书签索引。
pub fn paint_swallowtail_bookmark(
    painter: &Painter,
    card_rect: Rect,
    primary_color: Color32,
    secondary_color: Option<Color32>,
) {
    if card_rect.width() < 56.0 || card_rect.height() < 26.0 {
        return;
    }
    let bw = 11.0_f32;
    let bh = 18.0_f32.min(card_rect.height() * 0.42);
    let notch = 4.2_f32;
    let x_right = card_rect.right() - 16.0;
    draw_single_ribbon(
        painter,
        x_right - bw,
        card_rect.top(),
        bw,
        bh,
        notch,
        primary_color,
    );

    if let Some(sec) = secondary_color {
        if card_rect.width() > 96.0 {
            draw_single_ribbon(
                painter,
                x_right - bw * 2.0 - 4.0,
                card_rect.top(),
                bw * 0.88,
                bh * 0.80,
                notch * 0.8,
                sec,
            );
        }
    }
}

fn draw_single_ribbon(
    painter: &Painter,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    notch: f32,
    color: Color32,
) {
    // 拆为左右两个凸四边形组成燕尾缺口，保证 egui convex_polygon 100% 合法无凹陷伪影
    let mid_x = x + w * 0.5;
    let mid_y = y + h - notch;
    let fill = palette::with_alpha(color, 218);
    let left_half = vec![
        pos2(x, y),
        pos2(mid_x, y),
        pos2(mid_x, mid_y),
        pos2(x, y + h),
    ];
    let right_half = vec![
        pos2(mid_x, y),
        pos2(x + w, y),
        pos2(x + w, y + h),
        pos2(mid_x, mid_y),
    ];
    painter.add(Shape::convex_polygon(left_half, fill, Stroke::NONE));
    painter.add(Shape::convex_polygon(right_half, fill, Stroke::NONE));
}

/// 03 `NeoCeladonEditorial`：绘制东方朱砂篆印双线方章框（阳文刀刻微韵）。
pub fn paint_cinnabar_seal_stamp(painter: &Painter, center: Pos2, size: f32, seal_color: Color32) {
    let s = size.clamp(12.0, 44.0);
    let outer = Rect::from_center_size(center, vec2(s, s));
    let inner = outer.shrink(2.2);
    let outer_c = palette::with_alpha(seal_color, 196);
    let inner_c = palette::with_alpha(seal_color, 118);

    painter.rect_filled(
        outer,
        CornerRadius::same(2),
        palette::with_alpha(seal_color, 18),
    );
    painter.rect_stroke(
        outer,
        CornerRadius::same(2),
        Stroke::new(1.15_f32, outer_c),
        StrokeKind::Inside,
    );
    if inner.width() > 4.0 {
        painter.rect_stroke(
            inner,
            CornerRadius::same(1),
            Stroke::new(0.65_f32, inner_c),
            StrokeKind::Inside,
        );
        // 内部抽象古篆十字回纹骨架（零字体依赖，任何字号清晰锐利）
        let cx = inner.center().x;
        let cy = inner.center().y;
        let d = inner.width() * 0.28;
        let st = Stroke::new(0.85_f32, outer_c);
        painter.line_segment([pos2(cx - d, cy), pos2(cx + d, cy)], st);
        painter.line_segment([pos2(cx, cy - d), pos2(cx, cy + d)], st);
    }
}

/// 09 `AstrolabeLattice`：绘制远景 `0.75px` 香槟黄铜浑天星象细弧、刻度齿与星座连线。
pub fn paint_astrolabe_brass_arcs(
    painter: &Painter,
    rect: Rect,
    brass_color: Color32,
    star_color: Color32,
    elapsed: f32,
) {
    if rect.width() < 48.0 || rect.height() < 32.0 {
        return;
    }
    let clipped = painter.with_clip_rect(rect);
    let min_d = rect.width().min(rect.height());
    let pivot = pos2(rect.right() - min_d * 0.08, rect.top() + min_d * 0.06);
    let r1 = (min_d * 0.56).clamp(36.0, 380.0);
    let r2 = r1 * 0.76;

    let arc1 = sample_arc(pivot, r1, PI * 0.52, PI * 0.98, 28);
    let arc2 = sample_arc(pivot, r2, PI * 0.55, PI * 0.95, 22);
    clipped.add(Shape::line(
        arc1,
        Stroke::new(0.75_f32, palette::with_alpha(brass_color, 64)),
    ));
    clipped.add(Shape::line(
        arc2,
        Stroke::new(0.75_f32, palette::with_alpha(brass_color, 42)),
    ));

    // 浑天仪刻度短齿
    for step in 0..5 {
        let ang = PI * (0.58 + step as f32 * 0.085);
        let p0 = pos2(
            pivot.x + ang.cos() * (r1 - 3.5),
            pivot.y + ang.sin() * (r1 - 3.5),
        );
        let p1 = pos2(
            pivot.x + ang.cos() * (r1 + 3.5),
            pivot.y + ang.sin() * (r1 + 3.5),
        );
        clipped.line_segment(
            [p0, p1],
            Stroke::new(0.75_f32, palette::with_alpha(brass_color, 78)),
        );
    }

    // 3 颗微光星节点与星座细连线
    let eff_t = effective_elapsed(elapsed);
    let drift = (eff_t * 0.25).sin() * 0.025;
    let s_angles = [PI * 0.63 + drift, PI * 0.76 + drift, PI * 0.89 + drift];
    let s_radii = [r2, r1, (r1 + r2) * 0.5];
    let mut stars = Vec::with_capacity(3);
    for (&a, &rad) in s_angles.iter().zip(s_radii.iter()) {
        stars.push(pos2(pivot.x + a.cos() * rad, pivot.y + a.sin() * rad));
    }
    clipped.add(Shape::line(
        stars.clone(),
        Stroke::new(0.70_f32, palette::with_alpha(star_color, 54)),
    ));
    for sp in stars {
        clipped.circle_filled(sp, 1.8, palette::with_alpha(brass_color, 165));
    }
}

/// 10 `GoldenDuskStudy`：绘制暖金落日音频微频谱柱阵（响应能量与黄昏静息呼吸）。
pub fn paint_golden_dusk_audio_spectrum(
    painter: &Painter,
    rect: Rect,
    energy: f32,
    warm_gold: Color32,
    dusk_violet: Color32,
    elapsed: f32,
) {
    let bars = 9usize;
    if rect.width() < 26.0 || rect.height() < 8.0 {
        return;
    }
    let e = energy.clamp(0.0, 1.0);
    let gap = 2.0_f32;
    let bar_w = ((rect.width() - gap * (bars as f32 - 1.0)) / bars as f32).clamp(1.6, 4.5);
    let total_w = bar_w * bars as f32 + gap * (bars as f32 - 1.0);
    let x_start = rect.right() - total_w;
    let max_h = rect.height().clamp(8.0, 24.0);

    let motion = active_motion_mode();
    let eff_t = effective_elapsed(elapsed);
    for i in 0..bars {
        let fi = i as f32;
        let bell = ((fi + 0.5) / bars as f32 * PI).sin();
        let wave = if motion == MotionMode::Off {
            0.66
        } else {
            0.5 + 0.5 * (eff_t * 3.1 + fi * 0.85).sin()
        };
        let h_ratio = (0.22 + (0.26 + 0.52 * e) * wave * bell).clamp(0.18, 1.0);
        let bh = (max_h * h_ratio).max(2.5);
        let bx = x_start + fi * (bar_w + gap);
        let bar_rect = Rect::from_min_size(pos2(bx, rect.center().y - bh * 0.5), vec2(bar_w, bh));
        let col = palette::mix_color(warm_gold, dusk_violet, fi / (bars as f32), 205);
        painter.rect_filled(bar_rect, CornerRadius::same(1), col);
    }
}

/// 11 `GeminiStarcat`：绘制异色瞳星辉金×蔷薇粉双星轨、极光弧与四芒星徽（零豆腐块纯矢量，响应 `MotionMode`）。
pub fn paint_starcat_constellation(
    painter: &Painter,
    rect: Rect,
    gold: Color32,
    rose: Color32,
    lilac: Color32,
    elapsed: f32,
) {
    if rect.width() < 56.0 || rect.height() < 28.0 {
        return;
    }
    let motion = active_motion_mode();
    let eff_t = effective_elapsed(elapsed);
    let shimmer = if motion == MotionMode::Off {
        0.72
    } else {
        0.58 + 0.42 * (eff_t * 2.2).sin().abs()
    };

    let clipped = painter.with_clip_rect(rect);
    let anchor = pos2(rect.right() - 22.0, rect.top() + 18.0);
    let r_outer = (rect.height() * 0.56).clamp(16.0, 44.0);
    let r_inner = r_outer * 0.68;

    // 1. 异色瞳双星轨极光细弧（金轨 + 蔷薇轨 + 丁香紫柔光桥弧）
    let gold_arc = sample_arc(anchor, r_outer, PI * 0.58, PI * 1.06, 20);
    let rose_arc = sample_arc(anchor, r_inner, PI * 0.48, PI * 0.96, 18);
    let aura_arc = sample_arc(
        anchor + vec2(-3.0, 2.0),
        r_outer * 0.84,
        PI * 0.64,
        PI * 1.02,
        14,
    );
    clipped.add(Shape::line(
        aura_arc,
        Stroke::new(1.6_f32, palette::with_alpha(lilac, (42.0 * shimmer) as u8)),
    ));
    clipped.add(Shape::line(
        gold_arc,
        Stroke::new(0.95_f32, palette::with_alpha(gold, (148.0 * shimmer) as u8)),
    ));
    clipped.add(Shape::line(
        rose_arc,
        Stroke::new(0.90_f32, palette::with_alpha(rose, (142.0 * shimmer) as u8)),
    ));

    // 2. 四芒星徽（纯凸双菱形拼接，任意 DPI 锐利零豆腐块）
    let star_c = pos2(rect.right() - 18.0, rect.top() + 16.0);
    let arm = (rect.height() * 0.14).clamp(5.0, 9.0);
    let waist = (arm * 0.28).max(1.5);
    let star_col = palette::mix_color(gold, rose, 0.28, (220.0 * shimmer) as u8);
    let vert_diamond = vec![
        pos2(star_c.x, star_c.y - arm),
        pos2(star_c.x + waist, star_c.y),
        pos2(star_c.x, star_c.y + arm),
        pos2(star_c.x - waist, star_c.y),
    ];
    let horiz_diamond = vec![
        pos2(star_c.x - arm, star_c.y),
        pos2(star_c.x, star_c.y - waist),
        pos2(star_c.x + arm, star_c.y),
        pos2(star_c.x, star_c.y + waist),
    ];
    clipped.circle_filled(
        star_c,
        arm * 1.15,
        palette::with_alpha(lilac, (30.0 * shimmer) as u8),
    );
    clipped.add(Shape::convex_polygon(vert_diamond, star_col, Stroke::NONE));
    clipped.add(Shape::convex_polygon(horiz_diamond, star_col, Stroke::NONE));
    clipped.circle_filled(
        star_c,
        1.4,
        palette::with_alpha(active_palette().specular_rim, 235),
    );

    // 3. 异色双伴星节点（星辉金 & 蔷薇粉）
    let drift = if motion == MotionMode::Off {
        0.0
    } else {
        (eff_t * 0.85).sin() * 0.06
    };
    let p_gold = pos2(
        anchor.x + (PI * 0.88 + drift).cos() * r_outer,
        anchor.y + (PI * 0.88 + drift).sin() * r_outer,
    );
    let p_rose = pos2(
        anchor.x + (PI * 0.66 - drift).cos() * r_inner,
        anchor.y + (PI * 0.66 - drift).sin() * r_inner,
    );
    clipped.circle_filled(
        p_gold,
        1.8,
        palette::with_alpha(gold, (195.0 * shimmer) as u8),
    );
    clipped.circle_filled(
        p_rose,
        1.8,
        palette::with_alpha(rose, (195.0 * shimmer) as u8),
    );
}

/// 02 `SpatialAstralStudy`：绘制极克制右上 1px 液态折射微弧高光与柔光星点（响应 `MotionMode`）。
pub fn paint_spatial_astral_halo(painter: &Painter, rect: Rect, tp: &ThemePalette, elapsed: f32) {
    if rect.width() < 84.0 || rect.height() < 32.0 {
        return;
    }
    let motion = active_motion_mode();
    let eff_t = effective_elapsed(elapsed);
    let glint = if motion == MotionMode::Off {
        0.72
    } else {
        0.56 + 0.44 * (eff_t * 1.4).sin().abs()
    };
    let clipped = painter.with_clip_rect(rect);
    let r = (rect.height() * 0.48).clamp(16.0, 42.0);
    let pivot = pos2(rect.right() - 10.0, rect.top() + 10.0);
    let arc_outer = sample_arc(pivot, r, PI * 0.56, PI * 0.94, 18);
    let arc_inner = sample_arc(pivot, r * 0.72, PI * 0.62, PI * 0.90, 14);
    clipped.add(Shape::line(
        arc_outer,
        Stroke::new(
            1.0_f32,
            palette::with_alpha(tp.specular_rim, (72.0 * glint) as u8),
        ),
    ));
    clipped.add(Shape::line(
        arc_inner,
        Stroke::new(
            0.8_f32,
            palette::with_alpha(tp.accent_primary, (86.0 * glint) as u8),
        ),
    ));
    let drift = if motion == MotionMode::Off {
        0.0
    } else {
        (eff_t * 0.7).sin() * 0.05
    };
    let ang = PI * 0.74 + drift;
    let dot_pos = pos2(pivot.x + ang.cos() * r, pivot.y + ang.sin() * r);
    clipped.circle_filled(
        dot_pos,
        1.7,
        palette::with_alpha(tp.accent_secondary, (165.0 * glint) as u8),
    );
}

/// 为卡片叠加当前「八大表面材质工艺 (`SurfaceStyleOverride`)」专属微观工艺饰件：
/// - `Chamfer`：右上 / 左下锐利 L 形战术校准角标刻度；
/// - `Bookmark`：卡片内部细腻手账虚线针脚框 + 右上角精致双色燕尾书签缎带；
/// - `Paper`：四角宋韵书卷内折角线 + 右下角极小朱砂篆印方章（避开按钮区）；
/// - `DoubleRim`：强化四角极光双线微芒；
/// - `LiquidGlass`：顶棱液态镜面折射高光焦散弧线；
/// - `Glass`：顶棱极轻磨砂白光细丝；
/// - `Solid`：极致纯平零装饰；
/// - `TacticalHud`：顶缘工程刻度标尺（12px 短齿 / 48px 主齿）、四角 5px 十字准星 `+`、右上斜切工业编码微标（完全静止 0Hz，裁切保护绝不遮挡按钮）。
pub fn paint_surface_style_craft_overlay(
    painter: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    eff_surface: SurfaceStyleOverride,
    elapsed: f32,
) {
    paint_surface_style_craft_overlay_with_expand(painter, rect, tp, eff_surface, elapsed, 0.0);
}

/// 支持由闭式弹簧驱动四角准星微扩量（`reticle_expand` in `0.0..=4.0` px）的表面工艺饰件绘制入口。
pub fn paint_surface_style_craft_overlay_with_expand(
    painter: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    eff_surface: SurfaceStyleOverride,
    elapsed: f32,
    reticle_expand: f32,
) {
    if rect.width() < 48.0 || rect.height() < 24.0 || crate::theme::is_low_power_lite_mode() {
        return;
    }
    let clipped = painter.with_clip_rect(rect);
    match eff_surface {
        SurfaceStyleOverride::Solid => {}
        SurfaceStyleOverride::Glass => {
            if rect.width() >= 64.0 {
                let inset = 16.0_f32.min(rect.width() * 0.22);
                let y = rect.top() + 1.0;
                clipped.line_segment(
                    [pos2(rect.left() + inset, y), pos2(rect.right() - inset, y)],
                    Stroke::new(
                        1.0_f32,
                        palette::with_alpha(tp.specular_rim, if tp.is_light { 165 } else { 78 }),
                    ),
                );
            }
        }
        SurfaceStyleOverride::LiquidGlass if tp.id == crate::theme::ThemeId::IonTide => {
            // ION 克制微饰：顶部 1px 迎光细丝 + 右上单点微光轨，
            // 避开披露按钮与元信息，不引入满幅噪点。
            if rect.width() >= 72.0 {
                let inset = 14.0_f32.min(rect.width() * 0.18);
                let eff_t = effective_elapsed(elapsed);
                let glint = if active_motion_mode() == MotionMode::Off {
                    0.8
                } else {
                    0.55 + 0.45 * (eff_t * 1.2).sin().abs()
                };
                clipped.line_segment(
                    [
                        pos2(rect.left() + inset, rect.top() + 1.0),
                        pos2(rect.right() - inset, rect.top() + 1.0),
                    ],
                    Stroke::new(
                        0.9_f32,
                        palette::with_alpha(tp.specular_rim, (108.0 * glint) as u8),
                    ),
                );
                let dot = pos2(rect.right() - 12.0, rect.top() + 12.0);
                clipped.circle_filled(
                    dot,
                    1.4,
                    palette::with_alpha(tp.accent_secondary, (135.0 * glint) as u8),
                );
            }
        }
        SurfaceStyleOverride::LiquidGlass => {
            // 顶棱液态镜面折射高光焦散带 + 右上角 1px 镜面微弧
            paint_horizon_mini_singularity_ornament(&clipped, rect, tp, elapsed);
            if rect.width() >= 110.0 && rect.height() >= 40.0 {
                let eff_t = effective_elapsed(elapsed);
                let glint = if active_motion_mode() == MotionMode::Off {
                    0.75
                } else {
                    0.60 + 0.40 * (eff_t * 1.6).sin().abs()
                };
                let pivot = pos2(rect.right() - 14.0, rect.top() + 14.0);
                let r = (rect.height() * 0.36).clamp(12.0, 26.0);
                let arc = sample_arc(pivot, r, PI * 0.58, PI * 0.96, 14);
                clipped.add(Shape::line(
                    arc,
                    Stroke::new(
                        1.0_f32,
                        palette::with_alpha(tp.specular_rim, (96.0 * glint) as u8),
                    ),
                ));
            }
        }
        SurfaceStyleOverride::Chamfer => {
            // 右上斜切边下方 & 左下斜切边上方的锐利 L 形战术校准角标 + 左上/右下微角准星
            let col = palette::with_alpha(tp.accent_primary, if tp.is_light { 215 } else { 205 });
            let sub_col =
                palette::with_alpha(tp.accent_secondary, if tp.is_light { 165 } else { 155 });
            let st = Stroke::new(1.3_f32, col);
            let sub_st = Stroke::new(1.0_f32, sub_col);
            let arm = 8.0_f32.min(rect.width() * 0.16).min(rect.height() * 0.24);
            // 右上斜切校准折角（紧贴 14px 斜切外肩）
            let tr_x = rect.right() - 16.0;
            let tr_y = rect.top() + 3.0;
            clipped.add(Shape::line(
                vec![
                    pos2(tr_x - arm, tr_y),
                    pos2(tr_x, tr_y),
                    pos2(rect.right() - 3.0, rect.top() + 16.0),
                    pos2(rect.right() - 3.0, rect.top() + 16.0 + arm * 0.75),
                ],
                st,
            ));
            // 左下斜切校准折角
            let bl_x = rect.left() + 3.0;
            let bl_y = rect.bottom() - 16.0;
            clipped.add(Shape::line(
                vec![
                    pos2(bl_x, bl_y - arm * 0.75),
                    pos2(bl_x, bl_y),
                    pos2(rect.left() + 16.0, rect.bottom() - 3.0),
                    pos2(rect.left() + 16.0 + arm, rect.bottom() - 3.0),
                ],
                st,
            ));
            // 左上 & 右下微角 L 校准标
            let inset = rect.shrink(3.0);
            let micro = (arm * 0.72).max(4.0);
            clipped.add(Shape::line(
                vec![
                    pos2(inset.left(), inset.top() + micro),
                    inset.left_top(),
                    pos2(inset.left() + micro, inset.top()),
                ],
                sub_st,
            ));
            clipped.add(Shape::line(
                vec![
                    pos2(inset.right() - micro, inset.bottom()),
                    inset.right_bottom(),
                    pos2(inset.right(), inset.bottom() - micro),
                ],
                sub_st,
            ));
        }
        SurfaceStyleOverride::Bookmark => {
            // 1. 卡片内部细腻手账虚线针脚框
            let stitch_r = rect.shrink(5.0);
            if stitch_r.width() >= 24.0 && stitch_r.height() >= 14.0 {
                let stitch_col =
                    palette::with_alpha(tp.hairline, if tp.is_light { 138 } else { 112 });
                let stitch_st = Stroke::new(0.85_f32, stitch_col);
                let dash = 4.5_f32;
                let gap = 4.0_f32;
                let step = dash + gap;
                // 顶边（避开右上 36px 书签区）
                let top_end = (stitch_r.right() - 36.0).max(stitch_r.left() + 8.0);
                let mut x = stitch_r.left() + 4.0;
                while x < top_end {
                    let x2 = (x + dash).min(top_end);
                    clipped.line_segment([pos2(x, stitch_r.top()), pos2(x2, stitch_r.top())], stitch_st);
                    x += step;
                }
                // 底边
                let mut x = stitch_r.left() + 4.0;
                while x < stitch_r.right() - 4.0 {
                    let x2 = (x + dash).min(stitch_r.right() - 4.0);
                    clipped.line_segment(
                        [pos2(x, stitch_r.bottom()), pos2(x2, stitch_r.bottom())],
                        stitch_st,
                    );
                    x += step;
                }
                // 左边 & 右边
                let mut y = stitch_r.top() + 4.0;
                while y < stitch_r.bottom() - 4.0 {
                    let y2 = (y + dash).min(stitch_r.bottom() - 4.0);
                    clipped.line_segment([pos2(stitch_r.left(), y), pos2(stitch_r.left(), y2)], stitch_st);
                    if y > stitch_r.top() + 18.0 {
                        clipped.line_segment(
                            [pos2(stitch_r.right(), y), pos2(stitch_r.right(), y2)],
                            stitch_st,
                        );
                    }
                    y += step;
                }
            }
            // 2. 右上角精致双色燕尾书签缎带
            let primary = if tp.decor_bookmark_primary.a() > 24 {
                tp.decor_bookmark_primary
            } else {
                tp.accent_primary
            };
            let secondary = if tp.decor_bookmark_secondary.a() > 24 {
                tp.decor_bookmark_secondary
            } else {
                tp.accent_warm
            };
            let bookmark_rect = Rect::from_min_max(
                rect.min,
                pos2(rect.right(), rect.top() + rect.height().min(44.0)),
            );
            paint_swallowtail_bookmark(&clipped, bookmark_rect, primary, Some(secondary));
        }
        SurfaceStyleOverride::Paper => {
            // 四角极克制宋韵书卷内折线 + 右下角极小朱砂印记（避开按钮区）
            let ink_col = palette::with_alpha(tp.hairline, if tp.is_light { 168 } else { 132 });
            let ink_st = Stroke::new(0.75_f32, ink_col);
            let inner = rect.shrink(6.0);
            let arm = 6.0_f32.min(inner.width() * 0.14).min(inner.height() * 0.24);
            if inner.width() > 20.0 && inner.height() > 14.0 {
                // 左上
                clipped.add(Shape::line(
                    vec![
                        pos2(inner.left(), inner.top() + arm),
                        inner.left_top(),
                        pos2(inner.left() + arm, inner.top()),
                    ],
                    ink_st,
                ));
                // 右上
                clipped.add(Shape::line(
                    vec![
                        pos2(inner.right() - arm, inner.top()),
                        inner.right_top(),
                        pos2(inner.right(), inner.top() + arm),
                    ],
                    ink_st,
                ));
                // 左下
                clipped.add(Shape::line(
                    vec![
                        pos2(inner.left(), inner.bottom() - arm),
                        inner.left_bottom(),
                        pos2(inner.left() + arm, inner.bottom()),
                    ],
                    ink_st,
                ));
                // 右下
                clipped.add(Shape::line(
                    vec![
                        pos2(inner.right() - arm, inner.bottom()),
                        inner.right_bottom(),
                        pos2(inner.right(), inner.bottom() - arm),
                    ],
                    ink_st,
                ));
            }
            if rect.width() >= 96.0 && rect.height() >= 48.0 {
                let seal_col = if tp.decor_seal.a() > 24 {
                    tp.decor_seal
                } else {
                    tp.seal_red
                };
                // 右下角极小朱砂微印（严格避开右上角按钮与卡片标题）
                let stamp_c = pos2(rect.right() - 14.0, rect.bottom() - 14.0);
                paint_cinnabar_seal_stamp(&clipped, stamp_c, 11.0, seal_col);
            }
        }
        SurfaceStyleOverride::DoubleRim => {
            // 四角极光双线微芒：左上/右下主强调色，右上/左下副强调色
            let eff_t = effective_elapsed(elapsed);
            let pulse = if active_motion_mode() == MotionMode::Off {
                0.82
            } else {
                0.68 + 0.32 * (eff_t * 1.9).sin().abs()
            };
            let c1 = palette::with_alpha(tp.accent_primary, (195.0 * pulse) as u8);
            let c2 = palette::with_alpha(tp.accent_secondary, (195.0 * pulse) as u8);
            let inner = rect.shrink(3.5);
            let r = 12.0_f32.min(inner.width() * 0.2).min(inner.height() * 0.3);
            if inner.width() > 28.0 && inner.height() > 20.0 {
                // 左上极光微弧 + 节点
                let tl_arc = sample_arc(
                    pos2(inner.left() + r, inner.top() + r),
                    r,
                    PI,
                    PI * 1.5,
                    10,
                );
                clipped.add(Shape::line(tl_arc, Stroke::new(1.25_f32, c1)));
                // 右上极光微弧
                let tr_arc = sample_arc(
                    pos2(inner.right() - r, inner.top() + r),
                    r,
                    -FRAC_PI_2,
                    0.0,
                    10,
                );
                clipped.add(Shape::line(tr_arc, Stroke::new(1.25_f32, c2)));
                // 右下极光微弧
                let br_arc = sample_arc(
                    pos2(inner.right() - r, inner.bottom() - r),
                    r,
                    0.0,
                    FRAC_PI_2,
                    10,
                );
                clipped.add(Shape::line(br_arc, Stroke::new(1.25_f32, c1)));
                // 左下极光微弧
                let bl_arc = sample_arc(
                    pos2(inner.left() + r, inner.bottom() - r),
                    r,
                    FRAC_PI_2,
                    PI,
                    10,
                );
                clipped.add(Shape::line(bl_arc, Stroke::new(1.25_f32, c2)));
            }
        }
        SurfaceStyleOverride::TacticalHud => {
            if active_motion_mode() == MotionMode::Off && reticle_expand > 0.0 {
                paint_tactical_hud_craft_overlay(&clipped, rect, tp, 0.0);
            } else {
                paint_tactical_hud_craft_overlay(
                    &clipped,
                    rect,
                    tp,
                    reticle_expand.clamp(0.0, 4.0),
                );
            }
        }
    }
}

/// 终末地 `TacticalHud` 表面工艺饰件（零 `elapsed` 依赖、静止严格 0Hz）：
/// 1. 顶缘工程刻度标尺（12px 短齿 / 48px 工业琥珀黄主齿 + 极细冰青底轨，严格贴顶内缩，不侵占标题与按钮区）；
/// 2. 精密 L 形四角瞄准刻痕 + 微十字准星（工业琥珀黄 `#F5D800` × 冰青 `#38E8FF` 双轨，hover 边沿弹簧可平滑微扩 `reticle_expand` 像素，收敛即静息）；
/// 3. 左上微编号编码微标条 + 右上斜线警戒纹装饰条（Hazard Chevron，高度 <= 4.0px，裁切保护绝不遮挡按钮）。
fn paint_tactical_hud_craft_overlay(
    clipped: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    reticle_expand: f32,
) {
    let endfield_amber = Color32::from_rgb(0xF5, 0xD8, 0x00);
    let endfield_ice = Color32::from_rgb(0x38, 0xE8, 0xFF);
    let primary_amber = if tp.id == crate::theme::ThemeId::EndfieldIndustrial {
        endfield_amber
    } else {
        tp.accent_primary
    };
    let secondary_ice = if tp.id == crate::theme::ThemeId::EndfieldIndustrial {
        endfield_ice
    } else {
        tp.accent_secondary
    };

    let steel = palette::with_alpha(tp.border_glass, if tp.is_light { 172 } else { 142 });
    let major_col = palette::mix_color(
        tp.border_glass,
        primary_amber,
        if reticle_expand > 0.05 { 0.68 } else { 0.42 },
        if tp.is_light { 216 } else { 202 },
    );
    let accent_col = palette::with_alpha(primary_amber, if tp.is_light { 218 } else { 212 });
    let ice_col = palette::with_alpha(secondary_ice, if tp.is_light { 196 } else { 188 });

    // 1. 顶缘工程刻度标尺（每 12px 短齿 2.4px，每 48px 琥珀黄主齿 5.0px，带 0.6px 冰青基准细轨）
    let ruler_x0 = rect.left() + 34.0;
    let ruler_x1 = (rect.right() - 56.0).max(ruler_x0);
    if ruler_x1 - ruler_x0 >= 24.0 {
        let y_top = rect.top() + 1.5;
        clipped.line_segment(
            [pos2(ruler_x0, y_top), pos2(ruler_x1, y_top)],
            Stroke::new(0.65_f32, palette::with_alpha(secondary_ice, 56)),
        );
        let mut step_idx = 0usize;
        let mut x = ruler_x0;
        while x <= ruler_x1 && step_idx < 96 {
            let is_major = step_idx % 4 == 0;
            let tick_h = if is_major { 5.0_f32 } else { 2.3_f32 };
            let st = Stroke::new(
                if is_major { 1.05_f32 } else { 0.72_f32 },
                if is_major { major_col } else { steel },
            );
            clipped.line_segment([pos2(x, y_top), pos2(x, y_top + tick_h)], st);
            x += 12.0;
            step_idx += 1;
        }
    }

    // 2. 精密 L 形四角瞄准刻痕 + 微十字准星（左上/右下工业琥珀黄 L 刻痕，右上/左下贴 14px 斜切肩冰青校准折线）
    let shift = reticle_expand * 0.40;
    let l_arm = (7.5_f32 + reticle_expand * 0.75)
        .min(rect.width() * 0.14)
        .min(rect.height() * 0.24);
    let amber_st = Stroke::new(
        1.15_f32,
        palette::mix_color(
            tp.border_glass,
            primary_amber,
            if reticle_expand > 0.05 { 0.85 } else { 0.58 },
            if tp.is_light { 224 } else { 218 },
        ),
    );
    let ice_st = Stroke::new(
        1.05_f32,
        palette::mix_color(
            tp.border_glass,
            secondary_ice,
            if reticle_expand > 0.05 { 0.82 } else { 0.52 },
            if tp.is_light { 214 } else { 206 },
        ),
    );
    if rect.width() >= 64.0 && rect.height() >= 32.0 {
        let inset = 3.2_f32;
        // 左上精密 L 形瞄准刻痕（琥珀黄）
        let tl = pos2(rect.left() + inset, rect.top() + inset);
        clipped.add(Shape::line(
            vec![
                pos2(tl.x, tl.y + l_arm),
                tl,
                pos2(tl.x + l_arm, tl.y),
            ],
            amber_st,
        ));
        // 右下精密 L 形瞄准刻痕（琥珀黄）
        let br = pos2(rect.right() - inset, rect.bottom() - inset);
        clipped.add(Shape::line(
            vec![
                pos2(br.x - l_arm, br.y),
                br,
                pos2(br.x, br.y - l_arm),
            ],
            amber_st,
        ));
        // 右上 45° 斜切肩瞄准折线（冰青）
        let tr_shoulder = 15.5_f32;
        clipped.add(Shape::line(
            vec![
                pos2(rect.right() - tr_shoulder - l_arm * 0.85, rect.top() + inset),
                pos2(rect.right() - tr_shoulder, rect.top() + inset),
                pos2(rect.right() - inset, rect.top() + tr_shoulder),
                pos2(rect.right() - inset, rect.top() + tr_shoulder + l_arm * 0.65),
            ],
            ice_st,
        ));
        // 左下 45° 斜切肩瞄准折线（冰青）
        clipped.add(Shape::line(
            vec![
                pos2(rect.left() + inset, rect.bottom() - tr_shoulder - l_arm * 0.65),
                pos2(rect.left() + inset, rect.bottom() - tr_shoulder),
                pos2(rect.left() + tr_shoulder, rect.bottom() - inset),
                pos2(rect.left() + tr_shoulder + l_arm * 0.85, rect.bottom() - inset),
            ],
            ice_st,
        ));

        // 四角微型对焦准星 `+`（hover 展开锁定）
        let cross_arm = 2.2_f32 + reticle_expand * 0.42;
        let cross_st = Stroke::new(
            0.85_f32,
            palette::with_alpha(
                primary_amber,
                if reticle_expand > 0.05 { 215 } else { 132 },
            ),
        );
        let draw_cross = |c: Pos2| {
            clipped.line_segment([pos2(c.x - cross_arm, c.y), pos2(c.x + cross_arm, c.y)], cross_st);
            clipped.line_segment([pos2(c.x, c.y - cross_arm), pos2(c.x, c.y + cross_arm)], cross_st);
        };
        draw_cross(pos2(rect.left() + 8.5 - shift, rect.top() + 8.5 - shift));
        draw_cross(pos2(rect.right() - 19.0 + shift, rect.top() + 8.5 - shift));
        draw_cross(pos2(rect.right() - 8.5 + shift, rect.bottom() - 8.5 + shift));
        draw_cross(pos2(rect.left() + 19.0 - shift, rect.bottom() - 8.5 + shift));
    }

    // 3. 左上微编号工业标签条（紧贴顶缘内安全带，绝不侵入正文或标题区）
    if rect.width() >= 110.0 && rect.height() >= 32.0 {
        let lx = rect.left() + 13.5;
        let ly = rect.top() + 2.2;
        clipped.rect_filled(
            Rect::from_min_size(pos2(lx, ly), vec2(9.0, 2.8)),
            CornerRadius::ZERO,
            accent_col,
        );
        clipped.rect_filled(
            Rect::from_min_size(pos2(lx + 11.0, ly), vec2(3.0, 2.8)),
            CornerRadius::ZERO,
            ice_col,
        );
        clipped.rect_filled(
            Rect::from_min_size(pos2(lx + 15.5, ly), vec2(2.0, 2.8)),
            CornerRadius::ZERO,
            palette::with_alpha(tp.text_muted, 150),
        );
    }

    // 4. 右上斜线警戒纹装饰条（Hazard Chevron，3 道 45° 琥珀黄微斜纹 + 1 道冰青校验块，高度 <= 3.8px）
    if rect.width() >= 124.0 && rect.height() >= 32.0 {
        let bx = rect.right() - 48.0;
        let by = rect.top() + 2.2;
        for k in 0..3 {
            let ox = bx + k as f32 * 6.8;
            let chevron = vec![
                pos2(ox + 2.4, by),
                pos2(ox + 6.0, by),
                pos2(ox + 3.6, by + 3.6),
                pos2(ox, by + 3.6),
            ];
            let alpha = if k == 0 { 222 } else if k == 1 { 176 } else { 132 };
            clipped.add(Shape::convex_polygon(
                chevron,
                palette::with_alpha(primary_amber, alpha),
                Stroke::NONE,
            ));
        }
        let check_x = bx + 22.0;
        let check_poly = vec![
            pos2(check_x + 2.4, by),
            pos2(check_x + 7.2, by),
            pos2(check_x + 4.8, by + 3.6),
            pos2(check_x, by + 3.6),
        ];
        clipped.add(Shape::convex_polygon(check_poly, ice_col, Stroke::NONE));
    }
}

/// 为重点卡片（如工作台页头 `workspace_header` 与皮肤预览卡）绘制克制雅致的当前皮肤签名微饰。
pub fn paint_card_theme_ornament(painter: &Painter, rect: Rect, tp: &ThemePalette, elapsed: f32) {
    if rect.width() < 120.0 || rect.height() < 36.0 {
        return;
    }
    match tp.id.widget_style() {
        StageWidgetStyle::SunlitSwallowtailBookmark => {
            paint_swallowtail_bookmark(
                painter,
                rect,
                tp.decor_bookmark_primary,
                Some(tp.decor_bookmark_secondary),
            );
        }
        StageWidgetStyle::CeladonCinnabarSeal => {
            let stamp_c = pos2(rect.right() - 13.0, rect.bottom() - 13.0);
            paint_cinnabar_seal_stamp(painter, stamp_c, 14.0, tp.decor_seal);
        }
        StageWidgetStyle::AstrolabeBrassArcs => {
            if rect.height() >= 76.0 {
                paint_astrolabe_brass_arcs(
                    painter,
                    rect,
                    tp.accent_primary,
                    tp.accent_secondary,
                    elapsed,
                );
            }
        }
        StageWidgetStyle::GoldenDuskSpectrum => {
            let spec_r = Rect::from_min_size(
                pos2(rect.right() - 46.0, rect.bottom() - 16.0),
                vec2(34.0, 10.0),
            );
            paint_golden_dusk_audio_spectrum(
                painter,
                spec_r,
                0.25,
                tp.accent_primary,
                tp.accent_secondary,
                elapsed,
            );
        }
        StageWidgetStyle::AbyssalSonarGauge => {
            if rect.width() >= 220.0 && rect.height() >= 96.0 {
                let sonar_r = Rect::from_min_size(
                    pos2(rect.right() - 126.0, rect.bottom() - 28.0),
                    vec2(112.0, 20.0),
                );
                paint_abyssal_sonar_and_depth_gauge(painter, sonar_r, 0.58, tp, elapsed);
            }
        }
        StageWidgetStyle::PrismHexTopology => {
            if rect.width() >= 220.0 && rect.height() >= 96.0 {
                let hc = pos2(rect.right() - 24.0, rect.bottom() - 20.0);
                paint_prism_hex_core_and_connectors(
                    painter,
                    hc,
                    7.5,
                    &[pos2(hc.x - 22.0, hc.y - 8.0), pos2(hc.x - 18.0, hc.y + 6.0)],
                    tp.accent_primary,
                    tp.accent_secondary,
                    elapsed,
                );
            }
        }
        StageWidgetStyle::SpatialAstralHalo => {
            paint_spatial_astral_halo(painter, rect, tp, elapsed);
        }
        StageWidgetStyle::StarcatConstellation => {
            paint_starcat_constellation(
                painter,
                rect,
                tp.accent_primary,
                tp.accent_secondary,
                tp.accent_highlight,
                elapsed,
            );
        }
        StageWidgetStyle::P3rTacticalSlash => {
            paint_p3r_tactical_slash_ornament(painter, rect, tp, elapsed);
        }
        StageWidgetStyle::HorizonEventHorizon => {
            paint_horizon_mini_singularity_ornament(painter, rect, tp, elapsed);
        }
        StageWidgetStyle::EndfieldTelemetry => {
            paint_endfield_telemetry_ornament(painter, rect, tp);
        }
    }
}

/// 16 `EndfieldIndustrial`：高精度矢量分段电平刻度 + 稳态指示菱徽 + 工业斜纹警戒微角饰（严禁靠 `elapsed` 无限重绘，严格 0Hz 守恒）。
pub fn paint_endfield_telemetry_ornament(painter: &Painter, rect: Rect, tp: &ThemePalette) {
    if rect.width() < 120.0
        || rect.height() < 36.0
        || crate::theme::is_low_power_lite_mode()
    {
        return;
    }
    let clipped = painter.with_clip_rect(rect);
    let amber = Color32::from_rgb(0xF5, 0xD8, 0x00);
    let ice = Color32::from_rgb(0x38, 0xE8, 0xFF);

    // 1. 右下高精度 10 段工业遥测矢量刻度 + 50% 基准参考细线（纯静态阶梯，0Hz 静止守恒）
    let seg_count = 10usize;
    let seg_w = 2.8_f32;
    let seg_gap = 1.8_f32;
    let total_w = seg_count as f32 * seg_w + (seg_count - 1) as f32 * seg_gap;
    let base_x = rect.right() - total_w - 22.0;
    let base_y = rect.bottom() - 6.0;
    let max_h = 10.5_f32;

    // 水平基线与 50% 参考标尺线
    clipped.line_segment(
        [pos2(base_x - 3.0, base_y + 1.0), pos2(base_x + total_w + 2.0, base_y + 1.0)],
        Stroke::new(0.75_f32, palette::with_alpha(tp.border_glass, 118)),
    );
    clipped.line_segment(
        [
            pos2(base_x - 2.0, base_y - max_h * 0.5),
            pos2(base_x + total_w + 1.0, base_y - max_h * 0.5),
        ],
        Stroke::new(0.6_f32, palette::with_alpha(ice, 46)),
    );

    const LEVELS: [f32; 10] = [0.32, 0.56, 0.78, 0.48, 0.94, 0.76, 0.62, 0.84, 0.46, 0.28];
    for (i, &lv) in LEVELS.iter().enumerate() {
        let h = (max_h * lv).max(2.0);
        let x = base_x + i as f32 * (seg_w + seg_gap);
        let col = if i == 4 {
            palette::with_alpha(amber, 198)
        } else if i == 5 || i == 7 {
            palette::with_alpha(ice, 162)
        } else if i == 2 {
            palette::with_alpha(amber, 128)
        } else {
            palette::with_alpha(tp.border_glass, 108)
        };
        clipped.rect_filled(
            Rect::from_min_size(pos2(x, base_y - h), vec2(seg_w, h)),
            CornerRadius::ZERO,
            col,
        );
        // 顶部 1px 高亮封顶刻帽
        if i == 4 || i == 7 {
            clipped.rect_filled(
                Rect::from_min_size(pos2(x, base_y - h - 1.5), vec2(seg_w, 1.0)),
                CornerRadius::ZERO,
                palette::with_alpha(tp.specular_rim, 185),
            );
        }
    }

    // 右侧稳态菱形指示徽点（工业琥珀黄外框 + 冰青核点）
    let dc = pos2(rect.right() - 12.0, base_y - max_h * 0.48);
    let dr = 3.6_f32;
    let diamond = vec![
        pos2(dc.x, dc.y - dr),
        pos2(dc.x + dr, dc.y),
        pos2(dc.x, dc.y + dr),
        pos2(dc.x - dr, dc.y),
    ];
    clipped.add(Shape::convex_polygon(
        diamond,
        palette::with_alpha(amber, 42),
        Stroke::new(0.95_f32, palette::with_alpha(amber, 192)),
    ));
    clipped.circle_filled(dc, 1.3, palette::with_alpha(ice, 215));

    // 2. 左下斜切安全带 4 道精密工业斜线警戒纹 + 微型坐标校准横标
    let sx0 = rect.left() + 22.0;
    let sy1 = rect.bottom() - 3.0;
    for k in 0..4 {
        let ox = sx0 + k as f32 * 5.8;
        let poly = vec![
            pos2(ox + 2.4, sy1 - 4.4),
            pos2(ox + 5.0, sy1 - 4.4),
            pos2(ox + 2.6, sy1),
            pos2(ox, sy1),
        ];
        let stripe_col = if k == 0 {
            palette::with_alpha(amber, 142)
        } else if k == 3 {
            palette::with_alpha(ice, 118)
        } else {
            palette::with_alpha(tp.border_glass, 92)
        };
        clipped.add(Shape::convex_polygon(poly, stripe_col, Stroke::NONE));
    }
}

/// 16 `EndfieldIndustrial` 活跃舞台遥测指示条（带高精度矢量标尺与柔和实时呼吸指示，仅在外部已处于活跃帧时调用，严守 `MotionMode`）。
#[allow(dead_code)]
pub fn paint_endfield_telemetry_live_strip(
    painter: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    load_ratio: f32,
    elapsed: f32,
) {
    if rect.width() < 64.0 || rect.height() < 14.0 || crate::theme::is_low_power_lite_mode() {
        return;
    }
    let clipped = painter.with_clip_rect(rect);
    let ratio = if load_ratio.is_finite() {
        load_ratio.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let eff_t = effective_elapsed(elapsed);
    let breath = if active_motion_mode() == MotionMode::Off {
        0.78
    } else {
        0.58 + 0.42 * (eff_t * 2.6).sin().abs()
    };
    let amber = Color32::from_rgb(0xF5, 0xD8, 0x00);
    let ice = Color32::from_rgb(0x38, 0xE8, 0xFF);

    // 左侧实时呼吸指示菱标
    let ind_c = pos2(rect.left() + 6.0, rect.center().y);
    clipped.circle_filled(
        ind_c,
        4.6,
        palette::with_alpha(ice, (48.0 * breath).clamp(0.0, 72.0) as u8),
    );
    clipped.circle_filled(
        ind_c,
        2.3,
        palette::with_alpha(amber, (185.0 + 65.0 * breath).clamp(0.0, 255.0) as u8),
    );

    // 右侧精密分段刻度轨
    let track_x0 = rect.left() + 16.0;
    let track_x1 = rect.right() - 4.0;
    let track_w = (track_x1 - track_x0).max(20.0);
    let bar_y = rect.center().y;
    let segs = 12usize;
    let gap = 2.0_f32;
    let sw = ((track_w - gap * (segs as f32 - 1.0)) / segs as f32).max(2.0);
    let lit = ((segs as f32) * ratio).round() as usize;
    for i in 0..segs {
        let sx = track_x0 + i as f32 * (sw + gap);
        let active_seg = i < lit;
        let col = if !active_seg {
            palette::with_alpha(tp.border_glass, 68)
        } else if i >= 9 {
            palette::with_alpha(amber, (195.0 + 50.0 * breath).clamp(0.0, 255.0) as u8)
        } else {
            palette::with_alpha(ice, 196)
        };
        let sh = if i % 4 == 0 { 6.0_f32 } else { 4.2_f32 };
        clipped.rect_filled(
            Rect::from_min_size(pos2(sx, bar_y - sh * 0.5), vec2(sw, sh)),
            CornerRadius::ZERO,
            col,
        );
    }
}

/// 12 `P3rReload`：在卡片右上角绘制极克制电青+绯红双斜切战术刻度微饰（零豆腐块纯凸多边形）。
pub fn paint_p3r_tactical_slash_ornament(
    painter: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    elapsed: f32,
) {
    if rect.width() < 96.0 || rect.height() < 32.0 {
        return;
    }
    let motion = active_motion_mode();
    let eff_t = effective_elapsed(elapsed);
    let glint = if motion == MotionMode::Off {
        0.78
    } else {
        0.65 + 0.35 * (eff_t * 2.1).sin().abs()
    };
    let clipped = painter.with_clip_rect(rect);
    let rx = rect.right() - 14.0;
    let ty = rect.top() + 6.0;
    let h = (rect.height() * 0.28).clamp(10.0, 20.0);
    let slant = h * 0.42;

    // 冰电青主斜切刃
    let cyan_blade = vec![
        pos2(rx - 14.0, ty),
        pos2(rx - 8.5, ty),
        pos2(rx - 8.5 - slant, ty + h),
        pos2(rx - 14.0 - slant, ty + h),
    ];
    clipped.add(Shape::convex_polygon(
        cyan_blade,
        palette::with_alpha(tp.accent_primary, (175.0 * glint) as u8),
        Stroke::NONE,
    ));

    // 午夜绯红副斜切印记
    let crimson_blade = vec![
        pos2(rx - 5.5, ty + 2.0),
        pos2(rx - 2.0, ty + 2.0),
        pos2(rx - 2.0 - slant * 0.85, ty + h * 0.85),
        pos2(rx - 5.5 - slant * 0.85, ty + h * 0.85),
    ];
    clipped.add(Shape::convex_polygon(
        crimson_blade,
        palette::with_alpha(tp.decor_seal, (195.0 * glint) as u8),
        Stroke::NONE,
    ));

    // 战术准星短横标
    clipped.line_segment(
        [pos2(rx - 30.0, ty + 2.0), pos2(rx - 18.0, ty + 2.0)],
        Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 96)),
    );
}

/// 13 / 14 `HorizonPorcelain` & `HorizonVoid`：极简光学液态玻璃顶部内棱镜高光细线（对齐 HORIZON 原版 `inset 0 1px 0` 折射高光，绝不绘制圆圈/圆点压破卡片圆角）。
pub fn paint_horizon_mini_singularity_ornament(
    painter: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    elapsed: f32,
) {
    if rect.width() < 48.0 || rect.height() < 18.0 {
        return;
    }
    let inset = tp.card_radius.clamp(8.0, 20.0).min(rect.width() * 0.22);
    let x0 = rect.left() + inset;
    let x1 = rect.right() - inset;
    if x1 - x0 < 16.0 {
        return;
    }

    let motion = active_motion_mode();
    let eff_t = effective_elapsed(elapsed);
    // 极克制的横向光学焦散中心偏移（Off 时固定在正中 0.5）
    let focal_u = if motion == MotionMode::Off {
        0.5_f32
    } else {
        0.5 + 0.14 * (eff_t * 0.55).sin()
    };

    let y_top = rect.top() + 1.0;
    let clipped = painter.with_clip_rect(rect);
    let segs = 18usize;

    let (base_col, peak_alpha) = if tp.is_light {
        (Color32::from_rgb(0xFF, 0xFF, 0xFF), 218.0_f32)
    } else {
        (
            palette::mix_color(
                Color32::from_rgb(0xC4, 0xEC, 0xFF),
                tp.accent_primary,
                0.22,
                255,
            ),
            134.0_f32,
        )
    };

    for i in 0..segs {
        let u0 = i as f32 / segs as f32;
        let u1 = (i + 1) as f32 / segs as f32;
        let u_mid = (u0 + u1) * 0.5;
        // 两端平滑渐隐包络 + 中央轻微光学折射聚焦
        let edge_fade = (u_mid * PI).sin().powf(1.35);
        let prism_boost = 0.72 + 0.28 * (-((u_mid - focal_u) / 0.26).powi(2)).exp();
        let a = (peak_alpha * edge_fade * prism_boost).clamp(0.0, 235.0) as u8;
        if a <= 2 {
            continue;
        }
        let px0 = x0 + (x1 - x0) * u0;
        let px1 = x0 + (x1 - x0) * u1;
        clipped.line_segment(
            [pos2(px0, y_top), pos2(px1, y_top)],
            Stroke::new(1.0_f32, palette::with_alpha(base_col, a)),
        );
    }

    // 紧贴顶部高光下缘 1px 的极淡冰蓝光学折射副辉（仅当卡片高度足够时绘制）
    if rect.height() >= 36.0 {
        let sub_col = if tp.is_light {
            Color32::from_rgb(0x7D, 0xD3, 0xFC)
        } else {
            tp.accent_primary
        };
        let sub_peak = if tp.is_light { 34.0_f32 } else { 42.0_f32 };
        let y_sub = y_top + 1.0;
        for i in 0..segs {
            let u0 = i as f32 / segs as f32;
            let u1 = (i + 1) as f32 / segs as f32;
            let u_mid = (u0 + u1) * 0.5;
            let edge_fade = (u_mid * PI).sin().powf(1.75);
            let a = (sub_peak * edge_fade).clamp(0.0, 64.0) as u8;
            if a <= 2 {
                continue;
            }
            let px0 = x0 + (x1 - x0) * u0;
            let px1 = x0 + (x1 - x0) * u1;
            clipped.line_segment(
                [pos2(px0, y_sub), pos2(px1, y_sub)],
                Stroke::new(0.8_f32, palette::with_alpha(sub_col, a)),
            );
        }
    }
}

fn regular_hexagon_points(center: Pos2, radius: f32, pointy_top: bool) -> Vec<Pos2> {
    let offset = if pointy_top { -FRAC_PI_2 } else { 0.0 };
    (0..6)
        .map(|i| {
            let a = offset + i as f32 * (TAU / 6.0);
            pos2(center.x + a.cos() * radius, center.y + a.sin() * radius)
        })
        .collect()
}

fn sample_arc(center: Pos2, radius: f32, a0: f32, a1: f32, segs: usize) -> Vec<Pos2> {
    let n = segs.max(2);
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let a = a0 + (a1 - a0) * t;
            pos2(center.x + a.cos() * radius, center.y + a.sin() * radius)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeId;

    #[test]
    fn all_seven_theme_stage_widgets_render_headless_without_panic() {
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
            ..Default::default()
        };
        let out = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let p = ui.painter();
                let r = Rect::from_min_size(pos2(20.0, 20.0), vec2(260.0, 80.0));
                for theme in ThemeId::ALL {
                    let tp = theme.palette();
                    paint_card_theme_ornament(p, r, &tp, 1.25);
                }
                let sample_tp = ThemeId::AbyssalBiolume.palette();
                for surf in [
                    SurfaceStyleOverride::Glass,
                    SurfaceStyleOverride::LiquidGlass,
                    SurfaceStyleOverride::Paper,
                    SurfaceStyleOverride::Chamfer,
                    SurfaceStyleOverride::Bookmark,
                    SurfaceStyleOverride::DoubleRim,
                    SurfaceStyleOverride::Solid,
                    SurfaceStyleOverride::TacticalHud,
                ] {
                    paint_surface_style_craft_overlay(p, r, &sample_tp, surf, 1.25);
                }
                paint_prism_hex_core_and_connectors(
                    p,
                    pos2(100.0, 160.0),
                    18.0,
                    &[pos2(180.0, 130.0), pos2(190.0, 190.0)],
                    Color32::from_rgb(28, 229, 168),
                    Color32::from_rgb(105, 180, 255),
                    1.5,
                );
                paint_abyssal_sonar_and_depth_gauge(
                    p,
                    Rect::from_min_size(pos2(20.0, 240.0), vec2(220.0, 32.0)),
                    0.72,
                    &ThemeId::AbyssalBiolume.palette(),
                    2.0,
                );
            });
        });
        assert!(!out.shapes.is_empty());
    }

    #[test]
    fn endfield_tactical_hud_and_telemetry_stay_static_0hz_and_skip_in_low_power() {
        let tp = ThemeId::EndfieldIndustrial.palette();
        let rect = Rect::from_min_size(pos2(24.0, 24.0), vec2(280.0, 96.0));
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 480.0))),
            ..Default::default()
        };
        let run_frame = |ctx: &egui::Context, elapsed: f32| {
            ctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let p = ui.painter();
                    paint_surface_style_craft_overlay(
                        p,
                        rect,
                        &tp,
                        SurfaceStyleOverride::TacticalHud,
                        elapsed,
                    );
                    paint_card_theme_ornament(p, rect, &tp, elapsed);
                });
            })
        };

        let ctx = egui::Context::default();
        let out_a = run_frame(&ctx, 0.1);
        let out_b = run_frame(&ctx, 42.7);
        assert_eq!(
            out_a.shapes.len(),
            out_b.shapes.len(),
            "TacticalHud & EndfieldTelemetry must remain strictly time-independent"
        );
        let delay = out_b
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay)
            .unwrap_or(std::time::Duration::MAX);
        assert_eq!(
            delay,
            std::time::Duration::MAX,
            "TacticalHud & EndfieldTelemetry must never request continuous repaints (0Hz idle)"
        );

        let low_power_ctx = egui::Context::default();
        let low_power_out = crate::theme::with_test_low_power_lite_mode(true, || {
            run_frame(&low_power_ctx, 1.0)
        });
        assert!(
            low_power_out.shapes.len() < out_a.shapes.len(),
            "low-power lite mode must skip TacticalHud & EndfieldTelemetry ornaments"
        );
    }
}
