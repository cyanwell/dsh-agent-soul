use crate::live2d::{
    build_36_slice_deform_grid, draw_stage_particles, smoothstep, AvatarRigHitCatalog, DeformGrid,
    HitAreaZoneKind, Live2DAction, Live2DState, Live2DTextureBank, MESH_SLICES,
};
use crate::stage_director::{ModeTransitionCeremonyFrame, ModeTransitionDirection};
use crate::theme::{active_theme, palette::with_alpha, ThemeId};
use egui::{
    epaint::{Mesh, Shape, Vertex},
    pos2, vec2, Color32, Painter, Pos2, Rect, Sense, Stroke, TextureId, Ui,
};
use std::f32::consts::{PI, TAU};

/// 按桌宠后端流式 `[act:xxx]` 动作键名驱动内置 Live2D 动作、害羞脸红与弹簧物理冲量。
/// 独立于 Soul 主界面展示逻辑，仅消费共享的 `Live2DState` 动画与粒子原语。
pub fn trigger_pet_companion_action(
    state: &mut Live2DState,
    action_key: &str,
    shy: bool,
    origin: Pos2,
) {
    let act = match action_key.trim().to_ascii_lowercase().as_str() {
        "happy" | "shy" | "smile" => Live2DAction::Happy,
        "think" | "thinking" => Live2DAction::Think,
        "focus" | "listen" => Live2DAction::Focus,
        "butterfly" | "whale" => Live2DAction::Butterfly,
        "alert" | "warn" | "surprise" => Live2DAction::Alert,
        "sleepy" | "tired" => Live2DAction::Sleepy,
        _ => Live2DAction::Idle,
    };
    state.set_action(act);
    if shy || action_key.eq_ignore_ascii_case("shy") {
        state.blush_alpha = state.blush_alpha.max(0.92);
        state.head_roll.impulse(1.15);
        state.bounce_vel += 0.85;
        state.spawn_pat_particles(origin);
    } else {
        match act {
            Live2DAction::Happy => {
                state.bounce_vel += 0.95;
                state.head_roll.impulse(-0.55);
                if state.active_theme == ThemeId::DeepSeekWhale {
                    state.spawn_bubble_burst(origin, 8);
                } else {
                    state.spawn_stardust(origin, 6);
                }
            }
            Live2DAction::Butterfly => {
                state.bounce_vel += 1.05;
                if state.active_theme == ThemeId::DeepSeekWhale {
                    state.spawn_whale_leap(origin, 2);
                    state.spawn_bubble_burst(origin, 10);
                } else {
                    state.spawn_butterfly_burst(origin, 8);
                }
            }
            Live2DAction::Alert => {
                state.bounce_vel += 1.1;
                state.head_yaw.impulse(0.65);
            }
            Live2DAction::Think => {
                state.head_roll.impulse(0.5);
            }
            Live2DAction::Focus => {
                state.head_pitch.impulse(-0.35);
            }
            Live2DAction::Sleepy => {
                state.head_roll.impulse(-0.35);
            }
            Live2DAction::Idle => {}
        }
    }
}

/// 判断桌宠当前是否处于需要 60 FPS 流畅渲染的活跃动画窗口（吐字/编舞/过渡/眨眼瞬间/粒子活跃）。
pub fn is_pet_animating_actively(state: &Live2DState) -> bool {
    state.streaming_speaking
        || state.mouth_val > 0.03
        || state.blink_val > 0.02
        || state.action_blend < 0.995
        || state.theme_transition < 0.995
        || state.choreo.is_some()
        || !state.particles.is_empty()
        || !state.pulse_rings.is_empty()
        || state.elapsed < state.talk_until
        || state.elapsed < state.butterfly_storm_until
        || state.bounce.abs() > 0.02
        || state.bounce_vel.abs() > 0.05
}

/// Phase 3：双脑模式显式切换瞬间的一次性主题粒子爆发与微物理冲量（供 `PetApp::switch_brain_mode` 调用）。
#[allow(dead_code)]
pub fn trigger_mode_ceremony_particles(
    state: &mut Live2DState,
    direction: ModeTransitionDirection,
    origin: Pos2,
) {
    match direction {
        ModeTransitionDirection::EnterFocus => {
            state.set_action(Live2DAction::Focus);
            state.head_pitch.impulse(-0.55);
            state.head_roll.impulse(0.35);
            state.bounce_vel += 0.45;
            match state.active_theme {
                ThemeId::DeepSeekWhale => {
                    state.spawn_bubble_burst(origin, 10);
                    state.spawn_whale_leap(origin, 1);
                }
                ThemeId::YanqingObsidian
                | ThemeId::MoonlightGlass
                | ThemeId::CeladonLight => {
                    state.spawn_stardust(origin, 12);
                    state.spawn_butterfly_burst(origin, 4);
                }
            }
        }
        ModeTransitionDirection::LeaveFocus => {
            state.set_action(Live2DAction::Happy);
            state.head_roll.impulse(-0.55);
            state.bounce_vel += 0.72;
            state.blush_alpha = state.blush_alpha.max(0.35);
            match state.active_theme {
                ThemeId::DeepSeekWhale => {
                    state.spawn_bubble_burst(origin, 12);
                    state.spawn_whale_leap(origin, 2);
                }
                ThemeId::YanqingObsidian
                | ThemeId::MoonlightGlass
                | ThemeId::CeladonLight => {
                    state.spawn_butterfly_burst(origin, 8);
                    state.spawn_stardust(origin, 8);
                }
            }
        }
    }
}

/// 每帧桌宠渲染输出的真实命中几何上下文（供 `AlphaSilhouetteHitTester` / `CompositeAvatarHitTester` 执行零 GPU 回读像素级轮廓命中）。
#[derive(Debug, Clone)]
pub(crate) struct PetRenderHitContext {
    pub(crate) draw_rect: Rect,
    pub(crate) deform_grid: Option<DeformGrid>,
    pub(crate) action: Live2DAction,
    pub(crate) prev_action: Live2DAction,
    pub(crate) action_blend: f32,
    pub(crate) prev_theme: ThemeId,
    pub(crate) theme_transition: f32,
    pub(crate) double_clicked: bool,
    pub(crate) drag_started: bool,
    pub(crate) hotspot_clicked: bool,
    #[allow(dead_code)]
    pub(crate) hit_area_zone: Option<HitAreaZoneKind>,
    #[allow(dead_code)]
    pub(crate) active_rig_cue: Option<String>,
}

/// 独立常驻桌宠透明无背景渲染器（保留向后兼容签名，内部转发至 `render_live2d_pet_with_hit_context`）。
#[allow(dead_code)]
pub fn render_live2d_pet(
    ui: &mut Ui,
    state: &mut Live2DState,
    bank: &mut Live2DTextureBank,
    elapsed: f32,
    dt: f32,
    opacity: f32,
    allow_hotspots: bool,
) -> (Rect, Option<Live2DAction>) {
    let (hit_ctx, act) = render_live2d_pet_with_hit_context(
        ui,
        state,
        bank,
        elapsed,
        dt,
        opacity,
        allow_hotspots,
    );
    (hit_ctx.draw_rect, act)
}

/// 独立常驻桌宠透明无背景渲染器（向后兼容薄包装，转发至 `render_live2d_pet_with_ceremony(..., None, None)`）。
pub(crate) fn render_live2d_pet_with_hit_context(
    ui: &mut Ui,
    state: &mut Live2DState,
    bank: &mut Live2DTextureBank,
    elapsed: f32,
    dt: f32,
    opacity: f32,
    allow_hotspots: bool,
) -> (PetRenderHitContext, Option<Live2DAction>) {
    render_live2d_pet_with_ceremony(
        ui,
        state,
        bank,
        elapsed,
        dt,
        opacity,
        allow_hotspots,
        None,
        None,
    )
}

/// Phase 3 完整桌宠渲染入口（支持双脑切换仪式感动画帧 + Cubism 多边形 `HitArea` 精准分派）：
/// - 与 Soul 主界面 `live2d::render_live2d_stage` 完全解耦，仅只读消费 Core 提供的模型贴图资产；
/// - 零背景图、零圆盘实心底色，所有透明图层与仪式风光环均采用 Windows DWM 严格线性预乘色；
/// - 采用守恒 Alpha 多层合成，消除半透明状态下眨眼/张嘴/过渡时的全身亮度闪烁；
/// - 仅在当前底层立绘确实为站姿 `base/open` 时叠画 `eyesClosed` / `mouthOpen`，防止专属动作姿态抽动。
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_live2d_pet_with_ceremony(
    ui: &mut Ui,
    state: &mut Live2DState,
    bank: &mut Live2DTextureBank,
    elapsed: f32,
    dt: f32,
    opacity: f32,
    allow_hotspots: bool,
    ceremony: Option<&ModeTransitionCeremonyFrame>,
    hit_catalog: Option<&AvatarRigHitCatalog>,
) -> (PetRenderHitContext, Option<Live2DAction>) {
    let cur_theme = active_theme();
    if state.active_theme != cur_theme {
        state.sync_theme(cur_theme);
    }
    bank.sync_theme(ui.ctx(), cur_theme);

    let step_dt = if dt > 0.0001 {
        dt
    } else {
        ui.input(|i| i.stable_dt)
    }
    .clamp(0.001, 0.08);
    state.tick(step_dt);
    let aura = state.sync_focus_and_aura(step_dt, None);
    let anim_t = if elapsed > 0.0 { elapsed } else { state.elapsed };

    let avail = ui.available_rect_before_wrap();
    let sense = if allow_hotspots {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(avail.size(), sense);
    let painter = ui.painter_at(rect);

    let active_rig_cue = ceremony.map(|cf| cf.rig_cue.clone());
    let op = if opacity.is_finite() {
        opacity.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if op <= 0.005 || rect.width() <= 1.0 || rect.height() <= 1.0 {
        return (
            PetRenderHitContext {
                draw_rect: rect,
                deform_grid: None,
                action: state.action,
                prev_action: state.prev_action,
                action_blend: state.action_blend,
                prev_theme: state.prev_theme,
                theme_transition: state.theme_transition,
                double_clicked: false,
                drag_started: false,
                hotspot_clicked: false,
                hit_area_zone: None,
                active_rig_cue,
            },
            None,
        );
    }

    // 柔和光标视线跟随
    if let Some(p) = ui.ctx().pointer_latest_pos() {
        if rect.contains(p) {
            let nx = ((p.x - rect.center().x) / (rect.width() * 0.5).max(1.0)).clamp(-1.0, 1.0);
            let ny = ((p.y - rect.center().y) / (rect.height() * 0.5).max(1.0)).clamp(-1.0, 1.0);
            state.set_pointer_normalized(nx, ny);
        } else {
            state.pointer_in_stage = false;
        }
    } else {
        state.pointer_in_stage = false;
    }

    let theme_ease = smoothstep(0.0, 1.0, state.theme_transition);
    let blend_ease = smoothstep(0.0, 1.0, state.action_blend);
    let transition_pop = 1.0 + 0.014 * (blend_ease * PI).sin() + 0.016 * (theme_ease * PI).sin();
    let ceremony_scale = ceremony
        .map(|cf| {
            if cf.scale_pulse.is_finite() {
                cf.scale_pulse.clamp(0.88, 1.12)
            } else {
                1.0
            }
        })
        .unwrap_or(1.0);
    let ceremony_lift_y = ceremony
        .map(|cf| {
            if cf.body_lift_px.is_finite() {
                cf.body_lift_px.clamp(-24.0, 24.0)
            } else {
                0.0
            }
        })
        .unwrap_or(0.0);
    let stage_center = pos2(rect.center().x, rect.bottom() - rect.height() * 0.48);

    let mut rendered_grid: Option<DeformGrid> = None;
    let draw_rect = if let Some(tex) = bank.texture_for_action(state.action) {
        let tex_size = tex.size_vec2();
        let aspect = (tex_size.x / tex_size.y.max(1.0)).clamp(0.42, 1.42);
        let max_h = (rect.height() * 0.94).clamp(120.0, 1200.0);
        let h = max_h * transition_pop * ceremony_scale;
        let w = (h * aspect).min(rect.width() * 0.92);
        let h = w / aspect;

        let base_center = pos2(
            stage_center.x + state.body_sway.pos * 3.8 + state.look_x * 4.5,
            rect.bottom() - 6.0 - h * 0.5 + ceremony_lift_y,
        );
        let r = Rect::from_center_size(base_center, vec2(w, h));
        let grid = build_36_slice_deform_grid(r, state, anim_t);

        // 仅当当前主贴图与 base(open) 站姿像素对齐且过渡完成时，才叠画闭眼/张嘴全身图
        let base_matches_open = blend_ease >= 0.98
            && theme_ease >= 0.98
            && bank
                .open_texture()
                .map(|open_tex| open_tex.id() == tex.id())
                .unwrap_or(state.action == Live2DAction::Idle);

        let mut layers: Vec<(TextureId, f32)> = Vec::with_capacity(5);
        let mut base_weight = 1.0_f32;

        let blink_w = if base_matches_open && state.blink_val > 0.02 {
            if bank.blink_texture().is_some() {
                (state.blink_val * theme_ease).clamp(0.0, 1.0)
            } else {
                0.0
            }
        } else {
            0.0
        };

        let talk_w = if base_matches_open && state.mouth_val > 0.04 {
            if bank.talk_texture().is_some() {
                let eye_guard = (1.0 - blink_w * 0.75).clamp(0.20, 1.0);
                (state.mouth_val * eye_guard * theme_ease * 0.90).clamp(0.0, 0.90)
            } else {
                0.0
            }
        } else {
            0.0
        };

        let expr_sum = blink_w + talk_w;
        let (norm_blink, norm_talk) = if expr_sum > 1.0 {
            (blink_w / expr_sum, talk_w / expr_sum)
        } else {
            (blink_w, talk_w)
        };
        base_weight = (base_weight - norm_blink - norm_talk).max(0.0);

        if base_weight > 0.002 {
            let mut rem_base = base_weight;
            if theme_ease < 0.995 {
                if let Some(prev_theme_tex) =
                    bank.texture_for_theme_action(state.prev_theme, state.action)
                {
                    let w = base_weight * (1.0 - theme_ease);
                    if w > 0.002 {
                        layers.push((prev_theme_tex.id(), w));
                        rem_base = (rem_base - w).max(0.0);
                    }
                }
            }
            if blend_ease < 0.995 {
                if let Some(prev_tex) = bank.texture_for_action(state.prev_action) {
                    let w = rem_base * (1.0 - blend_ease);
                    if w > 0.002 {
                        layers.push((prev_tex.id(), w));
                        rem_base = (rem_base - w).max(0.0);
                    }
                }
            }
            if rem_base > 0.002 {
                layers.push((tex.id(), rem_base));
            }
        }

        if norm_talk > 0.002 {
            if let Some(talk_tex) = bank.talk_texture() {
                layers.push((talk_tex.id(), norm_talk));
            }
        }
        if norm_blink > 0.002 {
            if let Some(blink_tex) = bank.blink_texture() {
                layers.push((blink_tex.id(), norm_blink));
            }
        }

        draw_pet_conserved_layers(&painter, &grid, op, &layers);

        // 害羞脸红（严格 DWM 线性预乘）
        let (cheek_v, cheek_lx, cheek_rx) = match cur_theme {
            ThemeId::YanqingObsidian
            | ThemeId::MoonlightGlass
            | ThemeId::CeladonLight => (0.175_f32, 0.432_f32, 0.568_f32),
            ThemeId::DeepSeekWhale => (0.245_f32, 0.415_f32, 0.585_f32),
        };
        if state.blush_alpha > 0.02 {
            let head_shift = grid.sample_center_offset(cheek_v);
            let ba_f = (state.blush_alpha * theme_ease * op * 0.36).clamp(0.0, 0.45);
            let ba = (ba_f * 255.0).round() as u8;
            if ba > 1 {
                let blush_col = premul_rgba(251, 113, 133, ba_f);
                let lc = pos2(r.left() + r.width() * cheek_lx, r.top() + r.height() * cheek_v)
                    + head_shift;
                let rc = pos2(r.left() + r.width() * cheek_rx, r.top() + r.height() * cheek_v)
                    + head_shift;
                painter.circle_filled(lc, r.width() * 0.036, blush_col);
                painter.circle_filled(rc, r.width() * 0.036, blush_col);
            }
        }

        rendered_grid = Some(grid);
        r
    } else {
        // 无贴图时的透明极简星徽占位形态（同样响应仪式感缩放与位移）
        let r = Rect::from_center_size(
            pos2(stage_center.x, stage_center.y + ceremony_lift_y),
            vec2(160.0 * ceremony_scale, 210.0 * ceremony_scale),
        );
        let alpha_u8 = (op * 210.0).round() as u8;
        painter.circle_stroke(
            r.center(),
            44.0 * ceremony_scale,
            Stroke::new(1.8_f32, with_alpha(aura, alpha_u8)),
        );
        painter.circle_filled(
            r.center(),
            26.0 * ceremony_scale,
            with_alpha(aura, (op * 46.0).round() as u8),
        );
        r
    };

    // Phase 3：双脑切换仪式感线性预乘光环 + 轨道弧 + 4 颗微小星点（严禁实心底盘填充）
    if let Some(cf) = ceremony {
        if op > 0.25 && cf.aura_ring_alpha > 0.01 {
            draw_mode_ceremony_aura(&painter, draw_rect, rendered_grid.as_ref(), cf, op);
        }
    }

    // 仅在实体/半透态下绘制交互触发粒子（虚化避让态免去粒子开销）
    if op > 0.30 && !state.particles.is_empty() {
        draw_stage_particles(&painter, &state.particles);
    }

    // 选用角色自带 Cubism 多边形目录，或回退当前主题默认多边形目录
    let owned_fallback;
    let active_catalog: &AvatarRigHitCatalog = match hit_catalog {
        Some(cat) if cat.has_custom_areas() => cat,
        _ => {
            owned_fallback = AvatarRigHitCatalog::default_placeholder_catalog(cur_theme);
            &owned_fallback
        }
    };

    let resolve_uv = |pos: Pos2| -> Option<(f32, f32)> {
        if let Some(ref grid) = rendered_grid {
            if let Some(uv) = grid.inverse_map_to_uv(pos) {
                return Some(uv);
            }
        }
        if draw_rect.contains(pos) {
            let u = ((pos.x - draw_rect.left()) / draw_rect.width().max(1.0)).clamp(0.0, 1.0);
            let v = ((pos.y - draw_rect.top()) / draw_rect.height().max(1.0)).clamp(0.0, 1.0);
            Some((u, v))
        } else {
            None
        }
    };

    let mut hit_area_zone: Option<HitAreaZoneKind> = ui
        .ctx()
        .pointer_latest_pos()
        .and_then(&resolve_uv)
        .and_then(|(u, v)| active_catalog.hit_test_uv(u, v))
        .map(|area| area.zone_kind.clone());

    // 多边形热区点击互动、双击唤起实心输入框与拖拽移动窗口
    let mut triggered_action: Option<Live2DAction> = None;
    let mut double_clicked = false;
    let mut drag_started = false;
    let mut hotspot_clicked = false;
    if allow_hotspots {
        if response.drag_started_by(egui::PointerButton::Primary) {
            drag_started = true;
        } else if response.double_clicked() {
            if let Some(pos) = response.interact_pointer_pos() {
                if draw_rect.contains(pos) || resolve_uv(pos).is_some() {
                    double_clicked = true;
                }
            }
        } else if response.clicked() {
            if let Some(pos) = response.interact_pointer_pos() {
                if let Some((u, v)) = resolve_uv(pos) {
                    if let Some(area) = active_catalog.hit_test_uv(u, v) {
                        hotspot_clicked = true;
                        hit_area_zone = Some(area.zone_kind.clone());
                        let prev_act = state.action;
                        state.trigger_hit_area_zone(
                            &area.zone_kind,
                            area.action_cue.as_deref(),
                            pos,
                        );
                        if state.action != prev_act {
                            triggered_action = Some(state.action);
                        }
                    }
                }
            }
        }
    }

    (
        PetRenderHitContext {
            draw_rect,
            deform_grid: rendered_grid,
            action: state.action,
            prev_action: state.prev_action,
            action_blend: state.action_blend,
            prev_theme: state.prev_theme,
            theme_transition: state.theme_transition,
            double_clicked,
            drag_started,
            hotspot_clicked,
            hit_area_zone,
            active_rig_cue,
        },
        triggered_action,
    )
}

/// Windows DWM 透明分层窗专用严格线性预乘 RGBA 工具（保证 `R,G,B <= A`，零过曝发光）。
#[inline]
fn premul_rgba(r: u8, g: u8, b: u8, alpha_f: f32) -> Color32 {
    let a_f = alpha_f.clamp(0.0, 1.0);
    let a = (a_f * 255.0).round() as u8;
    if a == 0 {
        return Color32::TRANSPARENT;
    }
    Color32::from_rgba_premultiplied(
        (r as f32 * a_f).round() as u8,
        (g as f32 * a_f).round() as u8,
        (b as f32 * a_f).round() as u8,
        a,
    )
}

/// 绘制双脑模式切换仪式风光环 + 轨道弧 + 4 颗轨道微小星点（100% 严格线性预乘，零实心背景填充）。
fn draw_mode_ceremony_aura(
    painter: &Painter,
    draw_rect: Rect,
    grid: Option<&DeformGrid>,
    cf: &ModeTransitionCeremonyFrame,
    opacity: f32,
) {
    if !cf.aura_ring_alpha.is_finite()
        || !cf.aura_ring_radius_norm.is_finite()
        || !cf.eased.is_finite()
        || !cf.envelope.is_finite()
        || !opacity.is_finite()
    {
        return;
    }
    let ring_a = (cf.aura_ring_alpha * opacity).clamp(0.0, 0.72);
    if ring_a <= 0.008 {
        return;
    }

    let sway_shift = grid
        .map(|g| g.sample_center_offset(0.34) * 0.5)
        .unwrap_or(vec2(0.0, 0.0));
    let center = pos2(
        draw_rect.center().x,
        draw_rect.top() + draw_rect.height() * 0.34,
    ) + sway_shift;
    let base_r = (draw_rect.width().min(draw_rect.height()) * 0.38).clamp(36.0, 128.0);
    let ring_r = (base_r * cf.aura_ring_radius_norm).clamp(18.0, 180.0);

    let (primary_rgb, arc_rgb, star_rgb, spin_angle) = match cf.direction {
        ModeTransitionDirection::EnterFocus => (
            (0x38_u8, 0xBD_u8, 0xF8_u8), // 冰青主环
            (0xA7_u8, 0x8B_u8, 0xFA_u8), // 淡紫副弧
            (0xE0_u8, 0xF2_u8, 0xFE_u8), // 月白青星点
            -PI * 0.5 + PI * 1.35 * cf.eased,
        ),
        ModeTransitionDirection::LeaveFocus => (
            (0xFB_u8, 0x71_u8, 0x85_u8), // 暖玫主环
            (0x22_u8, 0xD3_u8, 0xEE_u8), // 伴随青副弧
            (0xFF_u8, 0xE4_u8, 0xE6_u8), // 柔粉白星点
            -PI * 0.5 - PI * 1.15 * cf.eased,
        ),
    };

    // 1. 外层柔光细环 + 主仪式感细环（仅描边，绝不铺实心底色）
    let halo_col = premul_rgba(primary_rgb.0, primary_rgb.1, primary_rgb.2, ring_a * 0.34);
    let ring_col = premul_rgba(primary_rgb.0, primary_rgb.1, primary_rgb.2, ring_a * 0.90);
    painter.circle_stroke(center, ring_r, Stroke::new(3.2_f32, halo_col));
    painter.circle_stroke(center, ring_r, Stroke::new(1.5_f32, ring_col));

    // 2. 轨道副弧（主弧 120° + 对侧 80° 轻弧）
    let arc_r = ring_r * 1.12;
    let arc_col = premul_rgba(arc_rgb.0, arc_rgb.1, arc_rgb.2, ring_a * 0.78);
    let sub_arc_col = premul_rgba(arc_rgb.0, arc_rgb.1, arc_rgb.2, ring_a * 0.45);
    let build_arc = |start_a: f32, span_a: f32, segs: usize| -> Vec<Pos2> {
        (0..=segs)
            .map(|i| {
                let a = start_a + span_a * (i as f32 / segs as f32);
                pos2(center.x + a.cos() * arc_r, center.y + a.sin() * arc_r)
            })
            .collect()
    };
    painter.add(Shape::line(
        build_arc(spin_angle, PI * 0.68, 22),
        Stroke::new(1.6_f32, arc_col),
    ));
    painter.add(Shape::line(
        build_arc(spin_angle + PI, PI * 0.44, 16),
        Stroke::new(1.2_f32, sub_arc_col),
    ));

    // 3. 4 颗微小轨道星点 + 十字微芒
    let dot_col = premul_rgba(star_rgb.0, star_rgb.1, star_rgb.2, ring_a * 0.95);
    let cross_col = premul_rgba(primary_rgb.0, primary_rgb.1, primary_rgb.2, ring_a * 0.65);
    let dot_r = 2.0 + 1.1 * cf.envelope;
    for k in 0..4 {
        let a = spin_angle + (k as f32) * (TAU * 0.25);
        let r_k = if k % 2 == 0 { ring_r } else { arc_r };
        let p = pos2(center.x + a.cos() * r_k, center.y + a.sin() * r_k);
        painter.circle_filled(p, dot_r, dot_col);
        if k % 2 == 0 {
            let arm = 4.2 + 1.4 * cf.envelope;
            painter.line_segment(
                [pos2(p.x - arm, p.y), pos2(p.x + arm, p.y)],
                Stroke::new(1.0_f32, cross_col),
            );
            painter.line_segment(
                [pos2(p.x, p.y - arm), pos2(p.x, p.y + arm)],
                Stroke::new(1.0_f32, cross_col),
            );
        }
    }
}

/// 计算多层全身贴图在目标总不透明度 `target_opacity` 下的守恒绘制 Alpha 序列。
/// 在标准 Premultiplied Over 混合 (`src + (1 - src_a) * dst`) 下，最终总 Alpha 严格恒等于 `target_opacity`，
/// 且各层颜色贡献比例严格等于归一化权重，彻底消除半透明状态下眨眼/说话时的全身闪烁。
pub(crate) fn compute_conserved_layer_alphas(target_opacity: f32, weights: &[f32]) -> Vec<f32> {
    let op = target_opacity.clamp(0.0, 1.0);
    if op <= 0.001 || weights.is_empty() {
        return vec![0.0; weights.len()];
    }
    let sum: f32 = weights.iter().copied().filter(|w| *w > 0.0).sum();
    if sum <= 1e-6 {
        return vec![0.0; weights.len()];
    }

    let mut out = vec![0.0_f32; weights.len()];
    let mut upper_weight = 0.0_f32;
    for i in (0..weights.len()).rev() {
        let w = (weights[i].max(0.0)) / sum;
        if w > 1e-5 {
            let denom = (1.0 - upper_weight * op).max(1e-4);
            out[i] = (w * op / denom).clamp(0.0, 1.0);
            upper_weight += w;
        }
    }
    out
}

/// 独立透明桌宠专用网格绘制：采用满足 Windows DWM 透明合成规范的线性预乘顶点色 `(a, a, a, a)`。
fn draw_deformed_grid_texture_pet(
    painter: &Painter,
    tex_id: TextureId,
    grid: &DeformGrid,
    alpha: u8,
) {
    if alpha == 0 {
        return;
    }
    let col = Color32::from_rgba_premultiplied(alpha, alpha, alpha, alpha);
    let mut mesh = Mesh::with_texture(tex_id);
    mesh.vertices.reserve((MESH_SLICES + 1) * 3);
    mesh.indices.reserve(MESH_SLICES * 12);

    for (i, row) in grid.rows.iter().enumerate() {
        let v = i as f32 / MESH_SLICES as f32;
        mesh.vertices.push(Vertex {
            pos: row[0],
            uv: pos2(0.0, v),
            color: col,
        });
        mesh.vertices.push(Vertex {
            pos: row[1],
            uv: pos2(0.5, v),
            color: col,
        });
        mesh.vertices.push(Vertex {
            pos: row[2],
            uv: pos2(1.0, v),
            color: col,
        });
    }

    for i in 0..MESH_SLICES {
        let a = (i * 3) as u32;
        let b = a + 1;
        let c = a + 2;
        let d = ((i + 1) * 3) as u32;
        let e = d + 1;
        let f = d + 2;
        mesh.indices.extend_from_slice(&[a, b, d, b, e, d]);
        mesh.indices.extend_from_slice(&[b, c, e, c, f, e]);
    }

    painter.add(Shape::mesh(mesh));
}

fn draw_pet_conserved_layers(
    painter: &Painter,
    grid: &DeformGrid,
    target_opacity: f32,
    layers: &[(TextureId, f32)],
) {
    if layers.is_empty() || target_opacity <= 0.002 {
        return;
    }
    let weights: Vec<f32> = layers.iter().map(|(_, w)| *w).collect();
    let alphas = compute_conserved_layer_alphas(target_opacity, &weights);
    for ((tex_id, _), a) in layers.iter().zip(alphas.into_iter()) {
        let alpha_u8 = (a * 255.0).round().clamp(0.0, 255.0) as u8;
        if alpha_u8 > 0 {
            draw_deformed_grid_texture_pet(painter, *tex_id, grid, alpha_u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_conserved_layer_alphas_preserves_total_opacity_without_flash() {
        for &target_op in &[0.22_f32, 0.50_f32, 0.80_f32, 1.0_f32] {
            for weights in [
                vec![1.0_f32],
                vec![0.5_f32, 0.5_f32],
                vec![0.2_f32, 0.8_f32],
                vec![0.35_f32, 0.25_f32, 0.40_f32],
            ] {
                let alphas = compute_conserved_layer_alphas(target_op, &weights);
                assert_eq!(alphas.len(), weights.len());

                let mut acc_a = 0.0_f32;
                let mut contrib = vec![0.0_f32; weights.len()];
                for (idx, &a) in alphas.iter().enumerate() {
                    for prev in contrib.iter_mut().take(idx) {
                        *prev *= 1.0 - a;
                    }
                    contrib[idx] = a;
                    acc_a = a + (1.0 - a) * acc_a;
                }

                assert!(
                    (acc_a - target_op).abs() < 1e-4,
                    "总不透明度应严格守恒 target_op={target_op}, got={acc_a}, weights={weights:?}"
                );
                for (i, &w) in weights.iter().enumerate() {
                    let expected = w * target_op;
                    assert!(
                        (contrib[i] - expected).abs() < 1e-4,
                        "第 {i} 层颜色贡献应精确等于 w*op: expected={expected}, got={}",
                        contrib[i]
                    );
                }
            }
        }
    }

    #[test]
    fn test_render_live2d_pet_with_hit_context_exposes_draw_rect_and_deform_grid() {
        let ctx = egui::Context::default();
        let mut st = Live2DState::default();
        let mut bank = Live2DTextureBank::new(None);
        let mut captured: Option<PetRenderHitContext> = None;
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(420.0, 620.0)));
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (hc, _) =
                    render_live2d_pet_with_hit_context(ui, &mut st, &mut bank, 1.0, 0.016, 1.0, true);
                captured = Some(hc);
            });
        });
        let hc = captured.expect("should capture PetRenderHitContext");
        assert!(hc.draw_rect.width() > 80.0 && hc.draw_rect.height() > 120.0);
        if bank.texture_for_action(st.action).is_some() {
            let grid = hc.deform_grid.expect("real texture should expose DeformGrid");
            assert_eq!(grid.rows.len(), MESH_SLICES + 1);
            assert!(bank.mask_for_action(st.action).is_some());
        }
    }

    #[test]
    fn test_render_live2d_pet_with_ceremony_enter_and_leave_focus_headless() {
        use crate::stage_director::{BrainModeKind, StageDirector};

        fn count_primitives(shapes: &[egui::epaint::ClippedShape]) -> usize {
            fn count_shape(s: &Shape) -> usize {
                match s {
                    Shape::Vec(v) => v.iter().map(count_shape).sum(),
                    Shape::Noop => 0,
                    _ => 1,
                }
            }
            shapes.iter().map(|cs| count_shape(&cs.shape)).sum()
        }

        let ctx = egui::Context::default();
        let mut st = Live2DState::default();
        let mut bank = Live2DTextureBank::new(None);
        let catalog = AvatarRigHitCatalog::default_placeholder_catalog(ThemeId::YanqingObsidian);

        // 0. 基线渲染图元数（无仪式光环）
        let mut raw_base = egui::RawInput::default();
        raw_base.screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(420.0, 620.0)));
        let out_base = ctx.run(raw_base, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = render_live2d_pet_with_ceremony(
                    ui,
                    &mut st,
                    &mut bank,
                    1.0,
                    0.016,
                    1.0,
                    true,
                    None,
                    Some(&catalog),
                );
            });
        });
        let base_primitives = count_primitives(&out_base.shapes);

        // 1. EnterFocus 仪式帧渲染：校验 active_rig_cue、新增线性预乘光环图元且零 panic
        let mut dir = StageDirector::new(20261206);
        let _ = dir.start_mode_transition(BrainModeKind::RouteB);
        let _ = dir.tick_transition(0.20);
        let _ = dir.tick_transition(0.12);
        let enter_frame = dir
            .ceremony_frame()
            .expect("EnterFocus should produce ceremony frame");
        assert_eq!(enter_frame.direction, ModeTransitionDirection::EnterFocus);

        let mut captured_enter: Option<PetRenderHitContext> = None;
        let mut raw_enter = egui::RawInput::default();
        raw_enter.screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(420.0, 620.0)));
        let out_enter = ctx.run(raw_enter, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (hc, _) = render_live2d_pet_with_ceremony(
                    ui,
                    &mut st,
                    &mut bank,
                    1.1,
                    0.016,
                    1.0,
                    true,
                    Some(&enter_frame),
                    Some(&catalog),
                );
                captured_enter = Some(hc);
            });
        });
        let enter_primitives = count_primitives(&out_enter.shapes);
        assert!(enter_primitives > 0);
        assert!(
            enter_primitives > base_primitives,
            "EnterFocus 仪式光环+轨道弧+星点应产出额外图元: enter={enter_primitives} base={base_primitives}"
        );
        let hc_enter = captured_enter.expect("should capture EnterFocus PetRenderHitContext");
        assert_eq!(
            hc_enter.active_rig_cue.as_deref(),
            Some("switch_to_focus_ceremony")
        );
        assert!(hc_enter.draw_rect.width() > 80.0 && hc_enter.draw_rect.height() > 120.0);

        // 2. LeaveFocus 仪式帧（含自定义 rig_cue 覆盖）
        let _ = dir.start_mode_transition_with_cue(
            BrainModeKind::RouteA,
            Some("custom_leave_cue".to_string()),
        );
        let _ = dir.tick_transition(0.20);
        let _ = dir.tick_transition(0.12);
        let leave_frame = dir
            .ceremony_frame()
            .expect("LeaveFocus should produce ceremony frame");
        assert_eq!(leave_frame.direction, ModeTransitionDirection::LeaveFocus);

        let mut captured_leave: Option<PetRenderHitContext> = None;
        let mut raw_leave = egui::RawInput::default();
        raw_leave.screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(420.0, 620.0)));
        let out_leave = ctx.run(raw_leave, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (hc, _) = render_live2d_pet_with_ceremony(
                    ui,
                    &mut st,
                    &mut bank,
                    1.2,
                    0.016,
                    1.0,
                    true,
                    Some(&leave_frame),
                    Some(&catalog),
                );
                captured_leave = Some(hc);
            });
        });
        assert!(count_primitives(&out_leave.shapes) > base_primitives);
        let hc_leave = captured_leave.expect("should capture LeaveFocus PetRenderHitContext");
        assert_eq!(
            hc_leave.active_rig_cue.as_deref(),
            Some("custom_leave_cue")
        );
        assert!(hc_leave.draw_rect.width() > 80.0 && hc_leave.draw_rect.height() > 120.0);

        // 3. 一次性模式切换粒子辅助函数验证
        let mut pst = Live2DState::default();
        trigger_mode_ceremony_particles(
            &mut pst,
            ModeTransitionDirection::EnterFocus,
            pos2(200.0, 220.0),
        );
        assert_eq!(pst.action, Live2DAction::Focus);
        assert!(pst.active_particle_count() > 0);

        trigger_mode_ceremony_particles(
            &mut pst,
            ModeTransitionDirection::LeaveFocus,
            pos2(200.0, 220.0),
        );
        assert_eq!(pst.action, Live2DAction::Happy);
        assert!(pst.active_particle_count() > 0);
    }
}
