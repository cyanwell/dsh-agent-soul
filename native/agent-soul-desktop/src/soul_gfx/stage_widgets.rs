//! `soul_gfx::stage_widgets` —— 八曜旗舰皮肤专属纯矢量高审美仪轨与签名装饰原语库（100% 零豆腐块风险）。
//!
//! 涵盖：
//! 1. `paint_prism_hex_core_and_connectors`（01 玄曜棱镜：六边形核芯 + 45° 精密折线拓扑连接器）；
//! 2. `paint_abyssal_sonar_and_depth_gauge`（04 深海鲸歌：实时声呐双频波形 + `80K` 上下文三水位深度标尺）；
//! 3. `paint_swallowtail_bookmark`（08 白昼温室：右上角燕尾彩色活页书签索引）；
//! 4. `paint_cinnabar_seal_stamp`（03 天青宋韵：东方朱砂篆印双线章框）；
//! 5. `paint_astrolabe_brass_arcs`（09 星象仪轨：`0.75px` 香槟黄铜星象细弧与星座连线）；
//! 6. `paint_golden_dusk_audio_spectrum`（10 暖暮书斋：落日暖金音频微频谱柱阵）；
//! 7. `paint_spatial_astral_halo`（02 星穹液璃：右上 1px 液态折射微弧高光）；
//! 8. `paint_card_theme_ornament`（卡片级克制签名微饰调度器，令八曜卡片一眼可辨）。

use crate::theme::{
    active_motion_mode, active_palette, palette, scaled_px, MotionMode, StageWidgetStyle,
    ThemePalette,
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
}
