//! `soul_gfx::shaders` —— GLSL 330 Core 着色器簇与预缓存 Uniform 句柄表：
//! 1. `FRAG_SDF_SURFACE`：Single-Pass 万能 SDF 着色器（圆角矩形 / 非对称四角 45° 斜切 / 六边形棱镜 +
//!    外扩柔和阴影 + 垂直渐变 + L1/L2 模糊折射采样 + 左侧 3px 抗锯齿色柱 + 外描边 + 内缩双细线 + 迎光高光扫光 + 3% 微噪点）；
//! 2. `FRAG_KAWASE_DOWN`：5-tap Dual-Kawase 降采样着色器（首级支持 Y 翻转、Cover UV 与底色薄纱混合）；
//! 3. `FRAG_KAWASE_UP`：8-tap Dual-Kawase 升采样着色器；
//! 4. `FRAG_RACK_FOCUS`：L2 模态景深模糊 + 电影径向暗角合成着色器。

use eframe::glow::{self, HasContext};

pub const VERT_NDC_QUAD: &str = r#"#version 330 core
layout (location = 0) in vec2 a_pos;
out vec2 v_uv;
void main() {
    v_uv = a_pos * 0.5 + 0.5;
    gl_Position = vec4(a_pos, 0.0, 1.0);
}
"#;

pub const FRAG_SDF_SURFACE: &str = r#"#version 330 core
out vec4 frag_color;

uniform vec2 u_surface_center;
uniform vec2 u_inner_size;
uniform vec2 u_screen_px;
uniform float u_ppp;
uniform int u_shape_kind;       // 0 = RoundedRect, 1 = Chamfer45, 2 = Hexagon
uniform float u_radius;
uniform vec4 u_chamfer;         // (tl, tr, br, bl) in pixels
uniform float u_hex_pointy;     // 1.0 = pointy_top, 0.0 = flat_top
uniform int u_pass_mode;        // 0 = All-in-One, 1 = Fill+Shadow only, 2 = Border+Bar+Rim only
uniform int u_stencil_discard;  // 1 = discard outside inner shape (for Stencil write pass)

uniform vec4 u_fill_top;
uniform vec4 u_fill_bot;
uniform vec4 u_border_col;
uniform vec4 u_border_col_alt;
uniform float u_border_w;
uniform float u_dual_rail_glow;
uniform float u_double_inset;
uniform vec4 u_double_col;
uniform vec4 u_left_bar_col;
uniform float u_left_bar_w;

uniform vec4 u_shadow_col;
uniform float u_shadow_blur;
uniform vec2 u_shadow_offset;
uniform float u_shadow_pad;

uniform vec3 u_rim_col;
uniform vec3 u_accent_col;
uniform float u_shimmer_gain;
uniform vec2 u_mouse_px;
uniform float u_has_mouse;
uniform float u_is_light;
uniform float u_noise_amt;
uniform float u_hud_grid_alpha;
uniform float u_sweep_progress;

uniform float u_refract_gain;
uniform float u_blur_mix;
uniform float u_glass_gloss;
uniform float u_top_border_boost;
uniform float u_ion_frost;
uniform float u_has_blur_tex;
uniform sampler2D u_blur_tex;

float sd_round_box(vec2 p, vec2 b, float r) {
    float rr = clamp(r, 0.0, min(b.x, b.y));
    vec2 q = abs(p) - b + vec2(rr);
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - rr;
}

float select_corner_chamfer(vec2 p, vec4 c) {
    if (p.y < 0.0) {
        return (p.x < 0.0) ? c.x : c.y;
    } else {
        return (p.x >= 0.0) ? c.z : c.w;
    }
}

float sd_chamfer45_box(vec2 p, vec2 b, vec4 corners) {
    float max_c = min(b.x, b.y) * 0.92;
    float c = clamp(select_corner_chamfer(p, corners), 0.0, max_c);
    vec2 q = abs(p) - b;
    float d_rect = min(max(q.x, q.y), 0.0) + length(max(q, 0.0));
    if (c <= 0.25) {
        return d_rect;
    }
    float d_cut = (q.x + q.y + c) * 0.70710678;
    return max(d_rect, d_cut);
}

float sd_hexagon_fitted(vec2 p, vec2 b, float pointy) {
    vec2 safe_b = max(b, vec2(1.0));
    vec2 q = abs(p);
    if (pointy > 0.5) {
        // 尖顶六边形：上下顶点在 (0, ±b.y)，左右直边在 (±b.x, ±0.5*b.y)
        vec2 n_diag = normalize(vec2(0.5 * safe_b.y, safe_b.x));
        float h_diag = safe_b.x * safe_b.y / max(length(vec2(0.5 * safe_b.y, safe_b.x)), 0.001);
        float d1 = q.x - safe_b.x;
        float d2 = dot(q, n_diag) - h_diag;
        return max(d1, d2);
    } else {
        // 平顶六边形：上下直边在 (±0.5*b.x, ±b.y)，左右顶点在 (±b.x, 0)
        vec2 n_diag = normalize(vec2(safe_b.y, 0.5 * safe_b.x));
        float h_diag = safe_b.x * safe_b.y / max(length(vec2(safe_b.y, 0.5 * safe_b.x)), 0.001);
        float d1 = q.y - safe_b.y;
        float d2 = dot(q, n_diag) - h_diag;
        return max(d1, d2);
    }
}

float eval_sdf(vec2 p, vec2 half_b) {
    if (u_shape_kind == 1) {
        return sd_chamfer45_box(p, half_b, u_chamfer);
    } else if (u_shape_kind == 2) {
        return sd_hexagon_fitted(p, half_b, u_hex_pointy);
    } else {
        return sd_round_box(p, half_b, u_radius);
    }
}

float hash12(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

void main() {
    // A callback viewport may be clipped by any window edge. Local UVs
    // would then compress the panel and shift its contents away from clicks.
    vec2 p = vec2(gl_FragCoord.x, u_screen_px.y - gl_FragCoord.y) - u_surface_center;
    vec2 half_b = max(u_inner_size * 0.5, vec2(1.0));
    vec2 inner_px = p + half_b;

    float d = eval_sdf(p, half_b);
    vec2 sdf_g = vec2(dFdx(d), dFdy(d));
    vec2 sdf_n = sdf_g / max(length(sdf_g), 1e-4);

    // 若用于硬件 Stencil 写入掩码，严格只放行内部像素 (d <= 0.0)
    if (u_stencil_discard != 0 && d > 0.0) {
        discard;
    }

    float fill_aa = 1.0 - smoothstep(-0.7, 0.7, d);

    // ── 1. 外扩物理双层柔和阴影（近场接触影 + 漫反射远影 + 数学边缘归零窗） ────
    vec4 accum = vec4(0.0);
    if (u_pass_mode != 2 && u_shadow_col.a > 0.002 && u_shadow_blur > 0.5) {
        float ds = eval_sdf(p - u_shadow_offset, half_b);
        float outside_mask = smoothstep(-0.8, 0.6, d);
        float soft = exp(-max(ds, 0.0) / max(u_shadow_blur * 0.42, 1.0));
        float contact = exp(-max(ds, 0.0) / max(u_shadow_blur * 0.15, 0.8));
        float safe_pad = max(u_shadow_pad, 2.0);
        float pad_window = 1.0 - smoothstep(safe_pad * 0.52, safe_pad * 0.96, max(d, 0.0));
        float sh_a = u_shadow_col.a * clamp(soft * 0.52 + contact * 0.44, 0.0, 1.0) * outside_mask * pad_window;
        accum = vec4(u_shadow_col.rgb * sh_a, sh_a);
    }

    // ── 2. 基体垂直渐变 + Liquid Glass v2.0 奶油散景/有界折射/135° 镜面光泽 ──────
    float ppp_safe = clamp(u_ppp, 0.5, 4.0);
    if (u_pass_mode != 2 && fill_aa > 0.001) {
        float vy = clamp(inner_px.y / max(u_inner_size.y, 1.0), 0.0, 1.0);
        vec4 fill_c = mix(u_fill_top, u_fill_bot, vy);
        vec3 body_rgb = fill_c.rgb;

        if (u_has_blur_tex > 0.5 && u_blur_mix > 0.002) {
            vec2 scr_uv = gl_FragCoord.xy / max(u_screen_px, vec2(1.0));
            vec2 edge_v = vec2(p.x, -p.y);
            vec2 edge_dir = edge_v / max(length(edge_v), 1e-4);
            // ST-LG-1 有界曲面玻璃外缘折射（u_refract_gain <= 0.06，仅弯外 24pt，正文与人脸零波纹）
            float lens = smoothstep(-24.0 * ppp_safe, 0.0, d);
            float bend = clamp(u_refract_gain, 0.0, 0.06) * 0.25;
            vec2 refr_uv = clamp(scr_uv + edge_dir * lens * bend, vec2(0.002), vec2(0.998));
            float disp = lens * lens * ((u_is_light > 0.5) ? 0.0008 : 0.0016);
            vec3 blur_rgb = vec3(
                texture(u_blur_tex, clamp(refr_uv + edge_dir * disp, vec2(0.002), vec2(0.998))).r,
                texture(u_blur_tex, refr_uv).g,
                texture(u_blur_tex, clamp(refr_uv - edge_dir * disp, vec2(0.002), vec2(0.998))).b
            );
            // Apple/JOUSKA Vibrancy 色彩提纯（深色 1.42x，浅色 1.16x），杜绝暗色玻璃发灰发脏
            float blur_luma = dot(blur_rgb, vec3(0.2126, 0.7152, 0.0722));
            float sat_boost = (u_is_light > 0.5) ? 1.16 : 1.42;
            blur_rgb = clamp(mix(vec3(blur_luma), blur_rgb, sat_boost), 0.0, 1.0);

            float frost = u_blur_mix;
            if (u_ion_frost > 0.001) {
                float edge = smoothstep(-24.0 * ppp_safe, -1.2 * ppp_safe, d);
                float scatter = mix(0.06, 0.16, edge);
                frost += u_ion_frost * scatter / (1.0 + 2.4 * blur_luma);
            }
            body_rgb = mix(body_rgb, blur_rgb, clamp(frost, 0.0, 0.62));
        }

        // 135° 对角轻镜面光泽渐变（赋予玻璃通透立体层次，避免死板单色块）
        if (u_glass_gloss > 0.002) {
            vec2 np = clamp(inner_px / max(u_inner_size, vec2(1.0)), vec2(0.0), vec2(1.0));
            float diag135 = (np.x + np.y) * 0.5;
            float sheen = (0.085 * pow(1.0 - diag135, 2.2) + 0.018 * smoothstep(0.65, 1.0, diag135)) * u_glass_gloss;
            body_rgb = clamp(body_rgb + u_rim_col * sheen * ((u_is_light > 0.5) ? 0.55 : 0.90), 0.0, 1.0);
        }

        // 3% 屏幕空间高频微颗粒噪声（消除渐变色带，赋予宣纸/磨砂玻璃光学质感）
        if (u_noise_amt > 0.001) {
            float grain = (hash12(gl_FragCoord.xy) - 0.5) * min(u_noise_amt, 0.0078);
            body_rgb = clamp(body_rgb + vec3(grain), 0.0, 1.0);
        }

        // 终末地 TacticalHud 纯算术 24pt 微点阵 + 48pt 精密次标尺微节点（按 u_ppp 精确缩放，零纹理采样，严守 GLSL 330 Core）
        if (u_hud_grid_alpha > 0.001) {
            float ppp = clamp(u_ppp, 0.5, 4.0);
            float step_px = 24.0 * ppp;
            float half_step = 12.0 * ppp;
            vec2 cell = mod(inner_px + vec2(half_step), vec2(step_px)) - vec2(half_step);
            float dot_mask = 1.0 - smoothstep(0.62 * ppp, 1.30 * ppp, length(cell));

            // 48pt 工业主标尺极细十字刻点（极克制低对比，增强仪表盘空间精密感）
            float major_step = 48.0 * ppp;
            float major_half = 24.0 * ppp;
            vec2 mcell = mod(inner_px + vec2(major_half), vec2(major_step)) - vec2(major_half);
            float arm_len = 2.2 * ppp;
            float arm_th = 0.55 * ppp;
            float cx = (1.0 - smoothstep(arm_th, arm_th + 0.45 * ppp, abs(mcell.y)))
                * (1.0 - smoothstep(arm_len, arm_len + 0.5 * ppp, abs(mcell.x)));
            float cy = (1.0 - smoothstep(arm_th, arm_th + 0.45 * ppp, abs(mcell.x)))
                * (1.0 - smoothstep(arm_len, arm_len + 0.5 * ppp, abs(mcell.y)));
            float cross_mask = max(cx, cy) * 0.48;

            // 极轻工业顶棱双轨微反射（琥珀黄×冰青，仅占顶部 2.5pt 倒角内缘）
            float top_band = 1.0 - smoothstep(0.0, 2.5 * ppp, inner_px.y);
            float nx = clamp(inner_px.x / max(u_inner_size.x, 1.0), 0.0, 1.0);
            vec3 ice_tint = vec3(0.220, 0.910, 1.000);
            vec3 amber_tint = vec3(0.961, 0.847, 0.000);
            vec3 rail_tint = mix(amber_tint, ice_tint, smoothstep(0.18, 0.82, nx));
            vec3 grid_rgb = mix(u_rim_col, u_accent_col, 0.28);

            float grid_k = clamp((dot_mask + cross_mask) * u_hud_grid_alpha, 0.0, 0.32);
            body_rgb = mix(body_rgb, grid_rgb, grid_k);
            body_rgb = mix(body_rgb, rail_tint, clamp(top_band * u_hud_grid_alpha * 0.85, 0.0, 0.14));
        }

        float body_a = clamp(fill_c.a * fill_aa, 0.0, 1.0);
        vec4 body_pm = vec4(body_rgb * body_a, body_a);
        accum = body_pm + accum * (1.0 - body_pm.a);
    }

    // ── 3. 压顶层：双光轨外辉光 + 左侧 3px 色柱 + 内缩双细线 + 精确梯度倒角高光 + 双色描边 ──
    if (u_pass_mode != 1) {
        float rail_t = clamp((p.x / max(half_b.x, 1.0) + p.y / max(half_b.y, 1.0)) * 0.35 + 0.5, 0.0, 1.0);
        vec4 eff_border_col = (u_border_col_alt.a > 0.01)
            ? mix(u_border_col_alt, u_border_col, rail_t)
            : u_border_col;

        // 3.0 双色光轨低饱和霓虹外辉光（d in [-3.0, 14.0] 跨边界外溢，1:1 支撑玄曜内核诊断窗）
        if (u_dual_rail_glow > 0.01 && eff_border_col.a > 0.01 && d >= -3.0 && d <= 14.0) {
            float glow_in = smoothstep(-3.0, 0.4, d);
            float glow_out = 1.0 - smoothstep(0.0, 14.0, d);
            float glow_decay = exp(-max(d, 0.0) / 5.2);
            float glow_a = clamp(
                eff_border_col.a * glow_in * glow_out * glow_decay * u_dual_rail_glow * 0.38,
                0.0,
                0.55
            );
            if (glow_a > 0.002) {
                vec4 glow_pm = vec4(eff_border_col.rgb * glow_a, glow_a);
                accum = glow_pm + accum * (1.0 - glow_pm.a);
            }
        }

        if (fill_aa > 0.001) {
            // 3a. 左侧 3px 抗锯齿语义色柱（严格乘 fill_aa，在 45° 斜切角/圆角/六边形斜边处天然裁剪零穿帮！）
            if (u_left_bar_w > 0.1 && u_left_bar_col.a > 0.002) {
                float bar_x_mask = 1.0 - smoothstep(u_left_bar_w - 0.65, u_left_bar_w + 0.65, inner_px.x);
                float bar_y_fade = smoothstep(0.0, 4.0, inner_px.y)
                    * smoothstep(0.0, 4.0, u_inner_size.y - inner_px.y);
                float bar_a = u_left_bar_col.a * bar_x_mask * bar_y_fade * fill_aa;
                vec4 bar_pm = vec4(u_left_bar_col.rgb * bar_a, bar_a);
                accum = bar_pm + accum * (1.0 - bar_pm.a);
            }

            // 3b. 内缩双细线（供 09 AstrolabeLattice 香槟星金双线框）
            if (u_double_inset > 0.5 && u_double_col.a > 0.002) {
                float inner_dist = abs(d + u_double_inset);
                float dbl_mask = 1.0 - smoothstep(0.15, 1.05, inner_dist);
                float dbl_a = u_double_col.a * dbl_mask * fill_aa;
                vec4 dbl_pm = vec4(u_double_col.rgb * dbl_a, dbl_a);
                accum = dbl_pm + accum * (1.0 - dbl_pm.a);
            }

            // 3c. 精确 SDF 梯度迎光高光细丝与鼠标邻近热点扫光 (Bevel Specular Rim & Hover Sweep)
            float rim_band = 1.0 - smoothstep(0.2, 1.75, abs(d + 0.85));
            float top_light = clamp(dot(sdf_n, normalize(vec2(-0.55, 0.83))) * 0.5 + 0.5, 0.0, 1.0);
            float bevel_glint = pow(clamp(dot(sdf_n, normalize(vec2(0.707, 0.707))), 0.0, 1.0), 3.0) * 0.28;
            float rim_power = clamp(pow(top_light, 1.6) + bevel_glint, 0.0, 1.0);
            float rim_a = rim_band * rim_power * u_shimmer_gain * ((u_is_light > 0.5) ? 0.52 : 0.38) * fill_aa;
            if (rim_a > 0.002) {
                vec4 rim_pm = vec4(u_rim_col * rim_a, rim_a);
                accum = rim_pm + accum * (1.0 - rim_pm.a);
            }

            if (u_has_mouse > 0.5) {
                float mdist = length(inner_px - u_mouse_px);
                float sweep = exp(-mdist * mdist / (135.0 * 135.0));
                float glow_a = sweep * ((u_is_light > 0.5) ? 0.055 : 0.11) * fill_aa;
                float edge_boost = sweep * rim_band * 0.32 * fill_aa;
                float tot_m = clamp(glow_a + edge_boost, 0.0, 0.45);
                vec3 m_col = mix(u_accent_col, u_rim_col, 0.42);
                vec4 m_pm = vec4(m_col * tot_m, tot_m);
                accum = m_pm + accum * (1.0 - m_pm.a);
            }

            // 3c-2. 单次 45° 精密扫光带（仅在交互/入场弹簧活跃期间 0.0..=1.0 显示，落稳回 -1.0 归零）
            if (u_sweep_progress >= 0.0 && u_sweep_progress <= 1.0) {
                vec2 norm_p = clamp(inner_px / max(u_inner_size, vec2(1.0)), vec2(0.0), vec2(1.0));
                float diag = (norm_p.x + norm_p.y) * 0.5;
                float band_center = mix(-0.16, 1.16, u_sweep_progress);
                float band_d = (diag - band_center) / 0.08;
                float band = exp(-(band_d * band_d));
                float env = sin(u_sweep_progress * 3.14159265);
                float sweep_a = clamp(band * env * ((u_is_light > 0.5) ? 0.14 : 0.22), 0.0, 0.30) * fill_aa;
                if (sweep_a > 0.002) {
                    vec3 sweep_col = mix(u_accent_col, u_rim_col, 0.45);
                    vec4 sweep_pm = vec4(sweep_col * sweep_a, sweep_a);
                    accum = sweep_pm + accum * (1.0 - sweep_pm.a);
                }
            }
            // 3c-3. Liquid Glass v2.0 inset 1px 顶内高光 + 底暗沿（一像素立出物理玻璃厚度，sdf_n.y > 0 为顶边）
            if (u_top_border_boost > 0.01) {
                float inset_mask = 1.0 - smoothstep(0.35 * ppp_safe, 1.45 * ppp_safe, abs(d + 1.15 * ppp_safe));
                float top_w = smoothstep(0.25, 0.85, sdf_n.y);
                float bot_w = smoothstep(0.25, 0.85, -sdf_n.y);
                float hi_a = inset_mask * top_w * u_top_border_boost * ((u_is_light > 0.5) ? 0.26 : 0.14) * fill_aa;
                if (hi_a > 0.002) {
                    vec4 hi_pm = vec4(u_rim_col * hi_a, hi_a);
                    accum = hi_pm + accum * (1.0 - hi_pm.a);
                }
                float lo_a = inset_mask * bot_w * u_top_border_boost * ((u_is_light > 0.5) ? 0.06 : 0.20) * fill_aa;
                if (lo_a > 0.002) {
                    vec4 lo_pm = vec4(vec3(0.0), lo_a);
                    accum = lo_pm + accum * (1.0 - lo_pm.a);
                }
            }
        }

        // 3d. 外轮廓抗锯齿描边（支持对角双光轨渐变、顶边差色受光与 03 NeoCeladonEditorial 0.5px 乌丝栏亚像素细线）
        if (u_border_w > 0.05 && eff_border_col.a > 0.002) {
            float half_bw = max(u_border_w, 0.5) * 0.5;
            float subpx_scale = clamp(u_border_w, 0.35, 1.0);
            float b_dist = abs(d + half_bw);
            float b_mask = (1.0 - smoothstep(half_bw - 0.45, half_bw + 0.65, b_dist)) * subpx_scale;
            float top_edge_w = smoothstep(0.25, 0.85, sdf_n.y) * clamp(u_top_border_boost, 0.0, 1.0);
            vec3 b_rgb = mix(eff_border_col.rgb, u_rim_col, top_edge_w * 0.45);
            float b_alpha_src = clamp(eff_border_col.a + top_edge_w * ((u_is_light > 0.5) ? 0.14 : 0.16), 0.0, 1.0);
            float b_a = clamp(b_alpha_src * b_mask, 0.0, 1.0);
            if (b_a > 0.001) {
                vec4 b_pm = vec4(b_rgb * b_a, b_a);
                accum = b_pm + accum * (1.0 - b_pm.a);
            }
        }
    }

    if (accum.a <= 0.001) {
        discard;
    }
    frag_color = accum;
}
"#;

/// 5-tap Dual-Kawase 降采样着色器（Level 0 可选执行 egui 源纹理 Y 翻转、Cover UV 映射与主题薄纱混合）。
pub const FRAG_KAWASE_DOWN: &str = r#"#version 330 core
in vec2 v_uv;
out vec4 frag_color;

uniform sampler2D u_tex;
uniform vec2 u_halfpixel;
uniform float u_offset;
uniform float u_flip_y;
uniform vec4 u_cover_uv;   // (u0, v0, u_span, v_span)
uniform vec4 u_veil;       // (r, g, b, alpha)

vec2 map_src_uv(vec2 uv) {
    vec2 c = clamp(uv, vec2(0.001), vec2(0.999));
    float y = (u_flip_y > 0.5) ? (1.0 - c.y) : c.y;
    return vec2(u_cover_uv.x + c.x * u_cover_uv.z, u_cover_uv.y + y * u_cover_uv.w);
}

void main() {
    vec2 d = u_halfpixel * u_offset;
    vec4 sum = texture(u_tex, map_src_uv(v_uv)) * 4.0;
    sum += texture(u_tex, map_src_uv(v_uv - d));
    sum += texture(u_tex, map_src_uv(v_uv + d));
    sum += texture(u_tex, map_src_uv(v_uv + vec2(d.x, -d.y)));
    sum += texture(u_tex, map_src_uv(v_uv - vec2(d.x, -d.y)));
    vec3 rgb = (sum.rgb / 8.0);
    rgb = mix(rgb, u_veil.rgb, u_veil.a);
    frag_color = vec4(rgb, 1.0);
}
"#;

/// 8-tap Dual-Kawase 升采样着色器（丝滑散景合成）。
pub const FRAG_KAWASE_UP: &str = r#"#version 330 core
in vec2 v_uv;
out vec4 frag_color;

uniform sampler2D u_tex;
uniform vec2 u_halfpixel;
uniform float u_offset;

vec4 sample_clamped(vec2 uv) {
    return texture(u_tex, clamp(uv, vec2(0.001), vec2(0.999)));
}

void main() {
    vec2 d = u_halfpixel * u_offset;
    vec4 sum = vec4(0.0);
    sum += sample_clamped(v_uv + vec2(-d.x * 2.0, 0.0));
    sum += sample_clamped(v_uv + vec2(-d.x, d.y)) * 2.0;
    sum += sample_clamped(v_uv + vec2(0.0, d.y * 2.0));
    sum += sample_clamped(v_uv + vec2(d.x, d.y)) * 2.0;
    sum += sample_clamped(v_uv + vec2(d.x * 2.0, 0.0));
    sum += sample_clamped(v_uv + vec2(d.x, -d.y)) * 2.0;
    sum += sample_clamped(v_uv + vec2(0.0, -d.y * 2.0));
    sum += sample_clamped(v_uv + vec2(-d.x, -d.y)) * 2.0;
    frag_color = vec4((sum / 12.0).rgb, 1.0);
}
"#;

/// L2 Cinema Rack Focus 模态景深快照 + 径向暗角合成着色器。
pub const FRAG_RACK_FOCUS: &str = r#"#version 330 core
in vec2 v_uv;
out vec4 frag_color;

uniform sampler2D u_blur_tex;
uniform vec4 u_tint;        // 主题压暗/柔白基色及基础混合度
uniform float u_vignette;   // 电影暗角强度
uniform float u_alpha;      // 模态入场/退场整体渐进不透明度 (0.0..=1.0)

void main() {
    vec3 blur_rgb = texture(u_blur_tex, clamp(v_uv, vec2(0.002), vec2(0.998))).rgb;
    vec2 centered = v_uv - vec2(0.5);
    float dist = length(centered * vec2(1.15, 1.0));
    float vig = smoothstep(0.22, 0.86, dist) * u_vignette;
    float mix_k = clamp(u_tint.a + vig * 0.34, 0.0, 0.94);
    vec3 out_rgb = mix(blur_rgb, u_tint.rgb, mix_k);
    frag_color = vec4(out_rgb, clamp(u_alpha, 0.0, 1.0));
}
"#;

/// HORIZON V8 引力透镜黑洞奇点 + 双层爱因斯坦光子环 + 3 道弯折星光弧 + 前后 3D 倾斜电光蓝丝绸吸积盘着色器
/// （适配 HorizonVoid 深渊钴黑宇宙 & HorizonPorcelain 博物馆级瓷白晴空双极性，参考 HORIZON `blackHoleCore.js` MIT License）。
pub const FRAG_EVENT_HORIZON: &str = r#"#version 330 core
in vec2 v_uv;
out vec4 frag_color;

uniform vec2 u_size_px;
uniform float u_time;
uniform float u_is_light;
uniform float u_hue_shift;      // 情绪色偏 (-1.0..=1.0，正值偏暖红移，负值偏冷蓝移)
uniform float u_intensity;      // 光晕与吸积盘强度倍率 (阅读页克制压柔，舞台/主视界 1.0)
uniform vec3 u_accent_primary;
uniform vec3 u_accent_secondary;
uniform vec3 u_accent_warm;
uniform vec3 u_bg_void;

float eh_hash(vec2 p) {
    p = fract(p * vec2(127.1, 311.7));
    p += dot(p, p + 34.53);
    return fract(p.x * p.y);
}

float eh_noise(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(eh_hash(i), eh_hash(i + vec2(1.0, 0.0)), f.x),
        mix(eh_hash(i + vec2(0.0, 1.0)), eh_hash(i + vec2(1.0, 1.0)), f.x),
        f.y
    );
}

float eh_fbm(vec2 p) {
    float v = 0.0;
    float a = 0.54;
    mat2 rot = mat2(0.80, -0.60, 0.60, 0.80);
    for (int i = 0; i < 4; i++) {
        v += a * eh_noise(p);
        p = rot * p * 2.04 + vec2(5.3, 3.9);
        a *= 0.48;
    }
    return v;
}

vec4 eval_accretion_disk(
    vec2 p,
    float r_horizon,
    float t,
    float rm,
    float is_light,
    float front_only,
    vec3 c_abyss,
    vec3 c_electric,
    vec3 c_ice,
    vec3 c_diamond
) {
    // 倾斜 3D 赤道吸积盘投影（左微低、右微扬，后半盘在球后，前半盘掠过黑洞球下沿前方）
    float tilt = -0.24;
    float ct = cos(tilt);
    float st = sin(tilt);
    vec2 rot_p = vec2(p.x * ct - p.y * st, p.x * st + p.y * ct);
    // 压扁 Y 轴形成 3D 透视椭圆盘（rot_p.y <= 0 为下沿前半盘，rot_p.y > 0 为上沿后半盘）
    vec2 disk_p = vec2(rot_p.x, rot_p.y * 3.15);

    // 用平滑边界区分前后半盘，避免赤道接缝锯齿
    float front_mask = smoothstep(0.018, -0.022, rot_p.y);
    float half_mask = (front_only > 0.5) ? front_mask : (1.0 - front_mask);
    if (half_mask < 0.002) {
        return vec4(0.0);
    }

    float disk_r = length(disk_p);
    float r_inner = r_horizon * 1.04;
    float r_outer = r_horizon * 3.45;
    if (disk_r < r_inner * 0.92 || disk_r > r_outer * 1.08) {
        return vec4(0.0);
    }

    float ang = atan(disk_p.y, disk_p.x);
    float r_norm = max(1.0, disk_r / r_horizon);
    float log_r = log(r_norm);

    // 丝滑恒定螺距多臂对数等离子涡旋（复刻 HORIZON V8 Reference 2 丝绸吸积盘）
    float rot1 = ang - t * 0.48;
    float rot2 = ang - t * 0.72;
    float sp1 = rot1 * 2.0 + log_r * 9.6;
    float sp2 = rot2 * 3.0 + log_r * 13.8;

    vec2 drift1 = vec2(cos(t * 0.20), sin(t * 0.20)) * 0.65;
    vec2 drift2 = vec2(cos(-t * 0.26 + 1.7), sin(-t * 0.26 + 1.7)) * 0.78;
    float n1 = eh_fbm(vec2(cos(rot1 + log_r * 2.8), sin(rot1 + log_r * 2.8)) * (2.0 + log_r * 1.2) + drift1);
    float n2 = eh_fbm(vec2(cos(rot2 * 2.0 + log_r * 3.8), sin(rot2 * 2.0 + log_r * 3.8)) * 2.4 + drift2);

    float silk1 = pow(max(0.0, 0.5 + 0.5 * sin(sp1 + n1 * 3.0)), 1.9);
    float silk2 = pow(max(0.0, 0.5 + 0.5 * cos(sp2 + n2 * 2.6)), 2.3);
    float mist = smoothstep(0.30, 0.86, n1 * 0.62 + n2 * 0.38) * 0.30;
    float wisps = clamp(silk1 * 0.58 + silk2 * 0.42 + mist, 0.0, 1.35);

    float inner_fade = smoothstep(r_inner * 0.94, r_inner + 0.022, disk_r);
    float outer_fade = pow(max(0.0, smoothstep(r_outer, r_horizon * 1.48, disk_r)), 1.50);
    float collar_u = (disk_r - (r_inner + 0.022)) / 0.036;
    float inner_collar = exp(-(collar_u * collar_u)) * 0.95;

    // 相对论多普勒增亮（左侧迎向观测者略亮）
    float doppler = 0.88 + 0.20 * (-disk_p.x / max(0.08, disk_r));
    float energy = clamp(inner_fade * outer_fade * (wisps * 0.92 + inner_collar) * doppler, 0.0, 1.55);

    // 前半盘贴近球缘下方时保持丝滑发光带
    float front_boost = (front_only > 0.5) ? 1.12 : 0.86;
    energy *= front_boost;

    vec3 col = mix(c_abyss, c_electric, smoothstep(0.05, 0.34, energy));
    col = mix(col, c_ice, smoothstep(0.32, 0.72, energy));
    col = mix(col, c_diamond, smoothstep(0.76, 1.18, energy));
    col = mix(col, vec3(1.0, 0.58, 0.26), rm * 0.32);

    float base_a = (is_light > 0.5) ? 0.36 : 0.88;
    float alpha = clamp(smoothstep(0.03, 0.60, energy) * base_a, 0.0, 0.92) * half_mask;
    return vec4(col * alpha, alpha);
}

void main() {
    float min_dim = max(min(u_size_px.x, u_size_px.y), 1.0);
    vec2 aspect = vec2(u_size_px.x / max(u_size_px.y, 1.0), 1.0);
    // 居中偏上 (0.50, 0.48)（GLSL v_uv.y 从底向上，故 1.0 - 0.48 = 0.52）
    vec2 center = vec2(0.50, 0.52);
    vec2 p = (v_uv - center) * aspect;
    float r = length(p);
    float ang = atan(p.y, p.x);

    float r_horizon = 0.148;
    float dr = r - r_horizon;
    float px_unit = 1.0 / min_dim;
    float t = mod(u_time, 6283.1853);
    float gain = clamp(u_intensity, 0.12, 1.25);

    // 情绪色偏调色（蓝移冰青 / 红移琥珀，常驻 HORIZON V8 电光蓝 -> 冰青 -> 钻石白）
    float shift = clamp(u_hue_shift, -1.0, 1.0);
    float rm = max(0.0, shift);
    vec3 c_abyss    = mix(vec3(0.04, 0.16, 0.54), vec3(0.38, 0.04, 0.10), rm * 0.75);
    vec3 c_electric = mix(vec3(0.12, 0.54, 1.00), vec3(0.92, 0.28, 0.16), rm * 0.72);
    vec3 c_ice      = mix(vec3(0.48, 0.92, 1.00), vec3(1.00, 0.62, 0.30), rm * 0.68);
    vec3 c_diamond  = mix(vec3(0.96, 0.99, 1.00), vec3(1.00, 0.92, 0.80), rm * 0.55);
    if (shift < 0.0) {
        float bm = -shift;
        c_electric = mix(c_electric, u_accent_secondary, bm * 0.32);
        c_ice = mix(c_ice, u_accent_primary, bm * 0.25);
    }

    vec4 accum = vec4(0.0);

    // ── Layer 1: 后半 3D 电光蓝丝绸吸积盘（位于黑洞球体后方） ────────────────
    vec4 disk_back = eval_accretion_disk(
        p, r_horizon, t, rm, u_is_light, 0.0, c_abyss, c_electric, c_ice, c_diamond
    );
    disk_back *= gain;
    accum = disk_back + accum * (1.0 - disk_back.a);

    // ── Layer 2: 双层爱因斯坦光子环 + 3 道锐利引力透镜弯折星光弧 + 深蓝日冕 ──
    if (dr > -0.015) {
        float pc_u = (dr - 0.003) / 0.0075;
        float photon_core = exp(-(pc_u * pc_u)) * 1.32;
        float photon_bloom = exp(-pow(max(0.0, dr) / 0.044, 1.60)) * 0.58;

        float swirl_a = eh_fbm(
            vec2(cos(ang * 2.0 - t * 0.18), sin(ang * 2.0 - t * 0.18)) * 2.2
            + vec2(r * 5.0, sin(t * 0.14) * 1.2)
        );
        float a1_u = (dr - 0.068) / 0.0052;
        float arc1 = exp(-(a1_u * a1_u))
            * smoothstep(0.34, 0.86, sin(ang * 2.0 + 0.6 + t * 0.22 + swirl_a * 2.2) * 0.5 + 0.5);
        float a2_u = (dr - 0.122) / 0.0062;
        float arc2 = exp(-(a2_u * a2_u))
            * smoothstep(0.40, 0.88, cos(ang * 3.0 - 0.9 - t * 0.16 + swirl_a * 2.4) * 0.5 + 0.5);
        float a3_u = (dr - 0.178) / 0.0070;
        float arc3 = exp(-(a3_u * a3_u))
            * smoothstep(0.46, 0.90, sin(ang * 2.0 - 1.4 + t * 0.11) * 0.5 + 0.5);
        float lensing_arcs = (arc1 * 0.64 + arc2 * 0.42 + arc3 * 0.26) * smoothstep(0.55, 0.18, r);

        float outer_corona = exp(-pow(max(0.0, dr) / 0.18, 1.55)) * 0.24 * smoothstep(0.56, 0.24, r);
        float halo_e = (photon_core + photon_bloom * 0.72 + lensing_arcs + outer_corona) * gain;

        vec3 h_col = mix(c_abyss, c_electric, smoothstep(0.05, 0.34, halo_e));
        h_col = mix(h_col, c_ice, smoothstep(0.30, 0.74, halo_e));
        h_col = mix(h_col, c_diamond, smoothstep(0.78, 1.25, halo_e));

        float h_a = (u_is_light > 0.5)
            ? clamp(halo_e * 0.32, 0.0, 0.44)
            : clamp(halo_e * 0.88, 0.0, 0.96);
        vec4 halo_pm = vec4(h_col * h_a, h_a);
        accum = halo_pm + accum * (1.0 - halo_pm.a);
    }

    // ── Layer 3: 漆黑事件视界球 (#01030A) + 1.5px 锋利冰青 Fresnel 光边 (#7AEBFF) ──
    float sphere_aa = 1.0 - smoothstep(r_horizon - px_unit * 1.4, r_horizon + px_unit * 0.9, r);
    if (sphere_aa > 0.001) {
        float rn = clamp(r / r_horizon, 0.0, 1.0);
        float ndv = sqrt(max(0.0, 1.0 - rn * rn));
        // 球内极微弱暗深渊旋流（无极点捏合伪影）
        float spin = -t * 0.28 + rn * 0.35;
        mat2 srot = mat2(cos(spin), -sin(spin), sin(spin), cos(spin));
        vec2 sp_uv = srot * (p / max(r_horizon, 0.001));
        float dark_tide = eh_noise(sp_uv * 2.2) * 0.62 + eh_noise(sp_uv * 3.8 + vec2(t * 0.14)) * 0.38;

        // 1.5px 锋利冰青 Fresnel 光边 (#7AEBFF)
        float fp_u = max(0.0, r_horizon - r) / max(px_unit * 1.65, 0.0022);
        float fresnel_px = exp(-(fp_u * fp_u));
        float fresnel_soft = pow(max(0.0, 1.0 - ndv), 3.2);
        vec3 fresnel_cyan = mix(vec3(0.478, 0.922, 1.00), vec3(1.00, 0.72, 0.44), rm * 0.70);

        if (u_is_light > 0.5) {
            // 瓷白晴空模式：清晰深渊钴蓝水墨奇点核心 + 锐利皇家钴蓝 #1D5BFF 光子环
            vec3 ink_core = vec3(0.035, 0.105, 0.285);
            float core_a = clamp(0.42 + dark_tide * 0.12 + fresnel_soft * 0.14, 0.42, 0.62) * sphere_aa * gain;
            vec3 rim_c = mix(ink_core, vec3(0.114, 0.357, 1.00), fresnel_px * 0.90);
            vec4 sp_pm = vec4(rim_c * core_a, core_a);
            accum = sp_pm + accum * (1.0 - sp_pm.a);
        } else {
            // 深空黑洞模式：纯黑曜球体 #01030A + 1.5px 锋利冰青 Fresnel 光边
            vec3 core_black = vec3(0.004, 0.012, 0.039);
            vec3 abyss_glow = mix(vec3(0.04, 0.22, 0.56), vec3(0.48, 0.06, 0.10), rm * 0.72);
            vec3 sp_col = core_black;
            sp_col += abyss_glow * smoothstep(0.32, 0.88, dark_tide) * (0.14 + 0.34 * (1.0 - ndv)) * gain;
            sp_col += c_electric * fresnel_soft * 0.34 * gain;
            sp_col += fresnel_cyan * fresnel_px * (1.05 * gain);
            float sp_a = sphere_aa * mix(0.84, 0.98, clamp(gain, 0.0, 1.0));
            vec4 sp_pm = vec4(sp_col * sp_a, sp_a);
            accum = sp_pm + accum * (1.0 - sp_pm.a);
        }
    }

    // ── Layer 4: 前半 3D 电光蓝丝绸吸积盘（掠过黑洞球体下沿前方，形成强烈 3D 纵深） ──
    vec4 disk_front = eval_accretion_disk(
        p, r_horizon, t, rm, u_is_light, 1.0, c_abyss, c_electric, c_ice, c_diamond
    );
    disk_front *= gain;
    accum = disk_front + accum * (1.0 - disk_front.a);

    if (accum.a <= 0.002) {
        discard;
    }
    frag_color = accum;
}
"#;

/// 无壁纸/阅读态 L1 3 点低饱和氛围星云底图着色器（替代死单色 clear_to_color，再经 Dual-Kawase 柔化供玻璃折射）。
pub const FRAG_NEBULA_FALLBACK: &str = r#"#version 330 core
in vec2 v_uv;
out vec4 frag_color;

uniform vec3 u_bg_void;
uniform vec3 u_accent_primary;
uniform vec3 u_accent_secondary;
uniform vec3 u_accent_warm;
uniform float u_is_light;

float neb_hash(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

void main() {
    vec2 uv = v_uv;
    float d1 = length((uv - vec2(0.18, 0.78)) * vec2(1.25, 1.0));
    float d2 = length((uv - vec2(0.82, 0.66)) * vec2(1.15, 1.0));
    float d3 = length((uv - vec2(0.54, 0.20)) * vec2(1.30, 1.0));
    float g1 = exp(-d1 * d1 * 4.2);
    float g2 = exp(-d2 * d2 * 3.8);
    float g3 = exp(-d3 * d3 * 5.0);
    float amp = (u_is_light > 0.5) ? 0.14 : 0.24;
    vec3 col = u_bg_void;
    col = mix(col, u_accent_primary, clamp(g1 * amp, 0.0, 0.34));
    col = mix(col, u_accent_secondary, clamp(g2 * amp * 0.92, 0.0, 0.32));
    col = mix(col, u_accent_warm, clamp(g3 * amp * 0.62, 0.0, 0.22));
    float grain = (neb_hash(gl_FragCoord.xy) - 0.5) * 0.0078;
    frag_color = vec4(clamp(col + vec3(grain), 0.0, 1.0), 1.0);
}
"#;

pub struct SdfUniforms {
    pub surface_center: Option<glow::UniformLocation>,
    pub inner_size: Option<glow::UniformLocation>,
    pub screen_px: Option<glow::UniformLocation>,
    pub ppp: Option<glow::UniformLocation>,
    pub shape_kind: Option<glow::UniformLocation>,
    pub radius: Option<glow::UniformLocation>,
    pub chamfer: Option<glow::UniformLocation>,
    pub hex_pointy: Option<glow::UniformLocation>,
    pub pass_mode: Option<glow::UniformLocation>,
    pub stencil_discard: Option<glow::UniformLocation>,
    pub fill_top: Option<glow::UniformLocation>,
    pub fill_bot: Option<glow::UniformLocation>,
    pub border_col: Option<glow::UniformLocation>,
    pub border_col_alt: Option<glow::UniformLocation>,
    pub border_w: Option<glow::UniformLocation>,
    pub dual_rail_glow: Option<glow::UniformLocation>,
    pub double_inset: Option<glow::UniformLocation>,
    pub double_col: Option<glow::UniformLocation>,
    pub left_bar_col: Option<glow::UniformLocation>,
    pub left_bar_w: Option<glow::UniformLocation>,
    pub shadow_col: Option<glow::UniformLocation>,
    pub shadow_blur: Option<glow::UniformLocation>,
    pub shadow_offset: Option<glow::UniformLocation>,
    pub shadow_pad: Option<glow::UniformLocation>,
    pub rim_col: Option<glow::UniformLocation>,
    pub accent_col: Option<glow::UniformLocation>,
    pub shimmer_gain: Option<glow::UniformLocation>,
    pub mouse_px: Option<glow::UniformLocation>,
    pub has_mouse: Option<glow::UniformLocation>,
    pub is_light: Option<glow::UniformLocation>,
    pub noise_amt: Option<glow::UniformLocation>,
    pub hud_grid_alpha: Option<glow::UniformLocation>,
    pub sweep_progress: Option<glow::UniformLocation>,
    pub refract_gain: Option<glow::UniformLocation>,
    pub blur_mix: Option<glow::UniformLocation>,
    pub glass_gloss: Option<glow::UniformLocation>,
    pub top_border_boost: Option<glow::UniformLocation>,
    pub ion_frost: Option<glow::UniformLocation>,
    pub has_blur_tex: Option<glow::UniformLocation>,
    pub blur_tex: Option<glow::UniformLocation>,
}

pub struct NebulaFallbackUniforms {
    pub bg_void: Option<glow::UniformLocation>,
    pub accent_primary: Option<glow::UniformLocation>,
    pub accent_secondary: Option<glow::UniformLocation>,
    pub accent_warm: Option<glow::UniformLocation>,
    pub is_light: Option<glow::UniformLocation>,
}

pub struct KawaseDownUniforms {
    pub tex: Option<glow::UniformLocation>,
    pub halfpixel: Option<glow::UniformLocation>,
    pub offset: Option<glow::UniformLocation>,
    pub flip_y: Option<glow::UniformLocation>,
    pub cover_uv: Option<glow::UniformLocation>,
    pub veil: Option<glow::UniformLocation>,
}

pub struct KawaseUpUniforms {
    pub tex: Option<glow::UniformLocation>,
    pub halfpixel: Option<glow::UniformLocation>,
    pub offset: Option<glow::UniformLocation>,
}

pub struct RackFocusUniforms {
    pub blur_tex: Option<glow::UniformLocation>,
    pub tint: Option<glow::UniformLocation>,
    pub vignette: Option<glow::UniformLocation>,
    pub alpha: Option<glow::UniformLocation>,
}

pub struct EventHorizonUniforms {
    pub size_px: Option<glow::UniformLocation>,
    pub time: Option<glow::UniformLocation>,
    pub is_light: Option<glow::UniformLocation>,
    pub hue_shift: Option<glow::UniformLocation>,
    pub intensity: Option<glow::UniformLocation>,
    pub accent_primary: Option<glow::UniformLocation>,
    pub accent_secondary: Option<glow::UniformLocation>,
    pub accent_warm: Option<glow::UniformLocation>,
    pub bg_void: Option<glow::UniformLocation>,
}

pub struct SoulGfxPrograms {
    pub sdf_prog: glow::Program,
    pub sdf_u: SdfUniforms,
    pub down_prog: glow::Program,
    pub down_u: KawaseDownUniforms,
    pub up_prog: glow::Program,
    pub up_u: KawaseUpUniforms,
    pub rack_prog: glow::Program,
    pub rack_u: RackFocusUniforms,
    pub horizon_prog: glow::Program,
    pub horizon_u: EventHorizonUniforms,
    pub nebula_prog: glow::Program,
    pub nebula_u: NebulaFallbackUniforms,
}

impl SoulGfxPrograms {
    /// 编译并链接全部 5 个 GLSL 330 Core 着色器程序，一次性预缓存全部 Uniform 槽位。
    ///
    /// # Safety
    /// 必须在有效 OpenGL 3.3 上下文中调用。
    pub unsafe fn compile_all(gl: &glow::Context) -> Result<Self, String> {
        let sdf_prog = compile_program(gl, VERT_NDC_QUAD, FRAG_SDF_SURFACE)?;
        let down_prog = match compile_program(gl, VERT_NDC_QUAD, FRAG_KAWASE_DOWN) {
            Ok(p) => p,
            Err(e) => {
                gl.delete_program(sdf_prog);
                return Err(e);
            }
        };
        let up_prog = match compile_program(gl, VERT_NDC_QUAD, FRAG_KAWASE_UP) {
            Ok(p) => p,
            Err(e) => {
                gl.delete_program(sdf_prog);
                gl.delete_program(down_prog);
                return Err(e);
            }
        };
        let rack_prog = match compile_program(gl, VERT_NDC_QUAD, FRAG_RACK_FOCUS) {
            Ok(p) => p,
            Err(e) => {
                gl.delete_program(sdf_prog);
                gl.delete_program(down_prog);
                gl.delete_program(up_prog);
                return Err(e);
            }
        };
        let horizon_prog = match compile_program(gl, VERT_NDC_QUAD, FRAG_EVENT_HORIZON) {
            Ok(p) => p,
            Err(e) => {
                gl.delete_program(sdf_prog);
                gl.delete_program(down_prog);
                gl.delete_program(up_prog);
                gl.delete_program(rack_prog);
                return Err(e);
            }
        };
        let nebula_prog = match compile_program(gl, VERT_NDC_QUAD, FRAG_NEBULA_FALLBACK) {
            Ok(p) => p,
            Err(e) => {
                gl.delete_program(sdf_prog);
                gl.delete_program(down_prog);
                gl.delete_program(up_prog);
                gl.delete_program(rack_prog);
                gl.delete_program(horizon_prog);
                return Err(e);
            }
        };

        let sdf_u = SdfUniforms {
            surface_center: gl.get_uniform_location(sdf_prog, "u_surface_center"),
            inner_size: gl.get_uniform_location(sdf_prog, "u_inner_size"),
            screen_px: gl.get_uniform_location(sdf_prog, "u_screen_px"),
            ppp: gl.get_uniform_location(sdf_prog, "u_ppp"),
            shape_kind: gl.get_uniform_location(sdf_prog, "u_shape_kind"),
            radius: gl.get_uniform_location(sdf_prog, "u_radius"),
            chamfer: gl.get_uniform_location(sdf_prog, "u_chamfer"),
            hex_pointy: gl.get_uniform_location(sdf_prog, "u_hex_pointy"),
            pass_mode: gl.get_uniform_location(sdf_prog, "u_pass_mode"),
            stencil_discard: gl.get_uniform_location(sdf_prog, "u_stencil_discard"),
            fill_top: gl.get_uniform_location(sdf_prog, "u_fill_top"),
            fill_bot: gl.get_uniform_location(sdf_prog, "u_fill_bot"),
            border_col: gl.get_uniform_location(sdf_prog, "u_border_col"),
            border_col_alt: gl.get_uniform_location(sdf_prog, "u_border_col_alt"),
            border_w: gl.get_uniform_location(sdf_prog, "u_border_w"),
            dual_rail_glow: gl.get_uniform_location(sdf_prog, "u_dual_rail_glow"),
            double_inset: gl.get_uniform_location(sdf_prog, "u_double_inset"),
            double_col: gl.get_uniform_location(sdf_prog, "u_double_col"),
            left_bar_col: gl.get_uniform_location(sdf_prog, "u_left_bar_col"),
            left_bar_w: gl.get_uniform_location(sdf_prog, "u_left_bar_w"),
            shadow_col: gl.get_uniform_location(sdf_prog, "u_shadow_col"),
            shadow_blur: gl.get_uniform_location(sdf_prog, "u_shadow_blur"),
            shadow_offset: gl.get_uniform_location(sdf_prog, "u_shadow_offset"),
            shadow_pad: gl.get_uniform_location(sdf_prog, "u_shadow_pad"),
            rim_col: gl.get_uniform_location(sdf_prog, "u_rim_col"),
            accent_col: gl.get_uniform_location(sdf_prog, "u_accent_col"),
            shimmer_gain: gl.get_uniform_location(sdf_prog, "u_shimmer_gain"),
            mouse_px: gl.get_uniform_location(sdf_prog, "u_mouse_px"),
            has_mouse: gl.get_uniform_location(sdf_prog, "u_has_mouse"),
            is_light: gl.get_uniform_location(sdf_prog, "u_is_light"),
            noise_amt: gl.get_uniform_location(sdf_prog, "u_noise_amt"),
            hud_grid_alpha: gl.get_uniform_location(sdf_prog, "u_hud_grid_alpha"),
            sweep_progress: gl.get_uniform_location(sdf_prog, "u_sweep_progress"),
            refract_gain: gl.get_uniform_location(sdf_prog, "u_refract_gain"),
            blur_mix: gl.get_uniform_location(sdf_prog, "u_blur_mix"),
            glass_gloss: gl.get_uniform_location(sdf_prog, "u_glass_gloss"),
            top_border_boost: gl.get_uniform_location(sdf_prog, "u_top_border_boost"),
            ion_frost: gl.get_uniform_location(sdf_prog, "u_ion_frost"),
            has_blur_tex: gl.get_uniform_location(sdf_prog, "u_has_blur_tex"),
            blur_tex: gl.get_uniform_location(sdf_prog, "u_blur_tex"),
        };

        let down_u = KawaseDownUniforms {
            tex: gl.get_uniform_location(down_prog, "u_tex"),
            halfpixel: gl.get_uniform_location(down_prog, "u_halfpixel"),
            offset: gl.get_uniform_location(down_prog, "u_offset"),
            flip_y: gl.get_uniform_location(down_prog, "u_flip_y"),
            cover_uv: gl.get_uniform_location(down_prog, "u_cover_uv"),
            veil: gl.get_uniform_location(down_prog, "u_veil"),
        };

        let up_u = KawaseUpUniforms {
            tex: gl.get_uniform_location(up_prog, "u_tex"),
            halfpixel: gl.get_uniform_location(up_prog, "u_halfpixel"),
            offset: gl.get_uniform_location(up_prog, "u_offset"),
        };

        let rack_u = RackFocusUniforms {
            blur_tex: gl.get_uniform_location(rack_prog, "u_blur_tex"),
            tint: gl.get_uniform_location(rack_prog, "u_tint"),
            vignette: gl.get_uniform_location(rack_prog, "u_vignette"),
            alpha: gl.get_uniform_location(rack_prog, "u_alpha"),
        };

        let horizon_u = EventHorizonUniforms {
            size_px: gl.get_uniform_location(horizon_prog, "u_size_px"),
            time: gl.get_uniform_location(horizon_prog, "u_time"),
            is_light: gl.get_uniform_location(horizon_prog, "u_is_light"),
            hue_shift: gl.get_uniform_location(horizon_prog, "u_hue_shift"),
            intensity: gl.get_uniform_location(horizon_prog, "u_intensity"),
            accent_primary: gl.get_uniform_location(horizon_prog, "u_accent_primary"),
            accent_secondary: gl.get_uniform_location(horizon_prog, "u_accent_secondary"),
            accent_warm: gl.get_uniform_location(horizon_prog, "u_accent_warm"),
            bg_void: gl.get_uniform_location(horizon_prog, "u_bg_void"),
        };

        let nebula_u = NebulaFallbackUniforms {
            bg_void: gl.get_uniform_location(nebula_prog, "u_bg_void"),
            accent_primary: gl.get_uniform_location(nebula_prog, "u_accent_primary"),
            accent_secondary: gl.get_uniform_location(nebula_prog, "u_accent_secondary"),
            accent_warm: gl.get_uniform_location(nebula_prog, "u_accent_warm"),
            is_light: gl.get_uniform_location(nebula_prog, "u_is_light"),
        };

        Ok(Self {
            sdf_prog,
            sdf_u,
            down_prog,
            down_u,
            up_prog,
            up_u,
            rack_prog,
            rack_u,
            horizon_prog,
            horizon_u,
            nebula_prog,
            nebula_u,
        })
    }

    pub unsafe fn destroy(&self, gl: &glow::Context) {
        gl.delete_program(self.sdf_prog);
        gl.delete_program(self.down_prog);
        gl.delete_program(self.up_prog);
        gl.delete_program(self.rack_prog);
        gl.delete_program(self.horizon_prog);
        gl.delete_program(self.nebula_prog);
    }
}

unsafe fn compile_program(
    gl: &glow::Context,
    vert_src: &str,
    frag_src: &str,
) -> Result<glow::Program, String> {
    let vs = gl.create_shader(glow::VERTEX_SHADER)?;
    gl.shader_source(vs, vert_src);
    gl.compile_shader(vs);
    if !gl.get_shader_compile_status(vs) {
        let log = gl.get_shader_info_log(vs);
        gl.delete_shader(vs);
        return Err(format!("soul_gfx vertex shader error: {log}"));
    }

    let fs = gl.create_shader(glow::FRAGMENT_SHADER)?;
    gl.shader_source(fs, frag_src);
    gl.compile_shader(fs);
    if !gl.get_shader_compile_status(fs) {
        let log = gl.get_shader_info_log(fs);
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        return Err(format!("soul_gfx fragment shader error: {log}"));
    }

    let prog = gl.create_program()?;
    gl.attach_shader(prog, vs);
    gl.attach_shader(prog, fs);
    gl.link_program(prog);
    gl.detach_shader(prog, vs);
    gl.detach_shader(prog, fs);
    gl.delete_shader(vs);
    gl.delete_shader(fs);
    if !gl.get_program_link_status(prog) {
        let log = gl.get_program_info_log(prog);
        gl.delete_program(prog);
        return Err(format!("soul_gfx program link error: {log}"));
    }
    Ok(prog)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glsl_sources_conform_to_330_core_and_contain_required_entry_points() {
        for (name, src) in [
            ("VERT_NDC_QUAD", VERT_NDC_QUAD),
            ("FRAG_SDF_SURFACE", FRAG_SDF_SURFACE),
            ("FRAG_KAWASE_DOWN", FRAG_KAWASE_DOWN),
            ("FRAG_KAWASE_UP", FRAG_KAWASE_UP),
            ("FRAG_RACK_FOCUS", FRAG_RACK_FOCUS),
            ("FRAG_EVENT_HORIZON", FRAG_EVENT_HORIZON),
            ("FRAG_NEBULA_FALLBACK", FRAG_NEBULA_FALLBACK),
        ] {
            assert!(
                src.starts_with("#version 330 core"),
                "{name} must start with #version 330 core"
            );
            assert!(src.contains("void main()"), "{name} missing main()");
        }
        assert!(FRAG_SDF_SURFACE.contains("sd_chamfer45_box"));
        assert!(FRAG_SDF_SURFACE.contains("sd_hexagon_fitted"));
        assert!(FRAG_SDF_SURFACE.contains("u_double_inset"));
        assert!(FRAG_SDF_SURFACE.contains("u_left_bar_w"));
        assert!(FRAG_SDF_SURFACE.contains("dFdx(d)"));
        assert!(FRAG_SDF_SURFACE.contains("dFdy(d)"));
        assert!(FRAG_SDF_SURFACE.contains("u_border_col_alt"));
        assert!(FRAG_SDF_SURFACE.contains("u_dual_rail_glow"));
        assert!(FRAG_SDF_SURFACE.contains("u_shadow_pad"));
        assert!(FRAG_SDF_SURFACE.contains("u_blur_mix"));
        assert!(FRAG_SDF_SURFACE.contains("u_glass_gloss"));
        assert!(FRAG_SDF_SURFACE.contains("u_top_border_boost"));
        assert!(FRAG_SDF_SURFACE.contains("1.42"));
        assert!(FRAG_SDF_SURFACE.contains("1.16"));
        assert!(FRAG_SDF_SURFACE.contains("uniform float u_ppp;"));
        assert!(FRAG_SDF_SURFACE.contains("exp(-(band_d * band_d))"));
        assert!(!FRAG_SDF_SURFACE.contains("pow((diag - band_center)"));
    }
}
