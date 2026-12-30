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
uniform float u_time;
uniform float u_caustic_gain;
uniform float u_ion_tactical_ticks;
uniform vec2 u_click_uv;
uniform float u_click_age;
uniform vec2 u_global_mouse_uv;
uniform float u_has_global_mouse;
uniform float u_panel_warp;
uniform float u_surge;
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
            // ST-LG-1 有界曲面玻璃外缘折射（u_refract_gain <= 0.06，仅弯外 26pt，正文与人脸零波纹）
            float lens = smoothstep(-26.0 * ppp_safe, 0.0, d);
            float bend = clamp(u_refract_gain, 0.0, 0.06) * 0.32;
            vec2 warp_vec = edge_dir * lens * bend;
            float ripple_ca = 0.0;
            if (u_caustic_gain > 0.01) {
                // 连续液态星潮波纹扭曲 + u_panel_warp / u_surge 放大 + 光标局部表面张力隆起 + 点击冲击波扭曲
                float warp_amp = 0.55 + clamp(u_panel_warp, 0.0, 1.8) * 0.95 + clamp(u_surge, 0.0, 2.2) * 0.65;
                float ph1 = u_time * 1.45 + (p.x * 0.026 + p.y * 0.019) / ppp_safe;
                float ph2 = u_time * 0.98 - (p.x * 0.017 - p.y * 0.029) / ppp_safe;
                vec2 wave_dir = vec2(sin(ph1) * cos(ph2), cos(ph1 * 0.8 + ph2));
                warp_vec += wave_dir * u_caustic_gain * (0.28 + 0.72 * lens) * warp_amp * 0.0056;

                if (u_has_global_mouse > 0.5) {
                    vec2 m_uv = vec2(u_global_mouse_uv.x, 1.0 - u_global_mouse_uv.y);
                    vec2 md = scr_uv - m_uv;
                    float mdist = length(md * vec2(u_screen_px.x / max(u_screen_px.y, 1.0), 1.0));
                    float m_pull = exp(-(mdist * mdist) * 42.0) * u_caustic_gain * (0.28 + 0.72 * lens);
                    warp_vec += (md / max(length(md), 1e-5)) * m_pull * 0.0085;
                    ripple_ca += m_pull;
                }
                if (u_click_age >= 0.0 && u_click_age < 1.65) {
                    vec2 c_uv = vec2(u_click_uv.x, 1.0 - u_click_uv.y);
                    vec2 cd_v = scr_uv - c_uv;
                    float cd = length(cd_v * vec2(u_screen_px.x / max(u_screen_px.y, 1.0), 1.0));
                    float cr = (cd - u_click_age * 0.72) * 14.0;
                    float ring = exp(-u_click_age * 2.1) * exp(-(cr * cr)) * u_caustic_gain;
                    warp_vec += (cd_v / max(length(cd_v), 1e-5)) * sin(cd * 48.0 - u_click_age * 16.0) * ring * 0.0098;
                    ripple_ca += ring * 1.45;
                }
            }
            vec2 refr_uv = clamp(scr_uv + warp_vec, vec2(0.002), vec2(0.998));
            float disp_scale = 1.0 + clamp(u_caustic_gain, 0.0, 1.0) * 2.35 + ripple_ca * 1.4;
            float disp = (lens * lens * ((u_is_light > 0.5) ? 0.0008 : 0.0016) + ripple_ca * 0.0014) * disp_scale;
            vec2 disp_raw = edge_dir + warp_vec * 24.0;
            vec2 disp_dir = disp_raw / max(length(disp_raw), 1e-5);
            vec3 blur_rgb = vec3(
                texture(u_blur_tex, clamp(refr_uv + disp_dir * disp, vec2(0.002), vec2(0.998))).r,
                texture(u_blur_tex, refr_uv).g,
                texture(u_blur_tex, clamp(refr_uv - disp_dir * disp, vec2(0.002), vec2(0.998))).b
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
            float sheen = (0.085 * pow(max(1.0 - diag135, 1e-4), 2.2) + 0.018 * smoothstep(0.65, 1.0, diag135)) * u_glass_gloss;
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
            float bevel_glint = pow(clamp(dot(sdf_n, normalize(vec2(0.707, 0.707))), 1e-4, 1.0), 3.0) * 0.28;
            float rim_power = clamp(pow(max(top_light, 1e-4), 1.6) + bevel_glint, 0.0, 1.0);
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

            // 3c-4. 次世代 ION 星潮组件级焦散色散棱镜缘 + 边缘微露珠融合 + 点击物理水波涟漪
            if (u_caustic_gain > 0.01) {
                float edge_band = smoothstep(-22.0 * ppp_safe, -0.6 * ppp_safe, d);
                float ang_p = atan(p.y, p.x);
                float wave1 = 0.5 + 0.5 * sin(ang_p * 3.0 + u_time * 1.05 + d * 0.16 / ppp_safe);
                float wave2 = 0.5 + 0.5 * cos(ang_p * 5.0 - u_time * 0.78 - d * 0.11 / ppp_safe);
                float wprod = max(wave1 * wave2, 0.0);
                float caustic_net = wprod * sqrt(wprod) * edge_band * u_caustic_gain;
                float rim_line = 1.0 - smoothstep(0.35 * ppp_safe, 2.2 * ppp_safe, abs(d + 1.35 * ppp_safe));

                // 沿面板顶缘与右缘缓缓滑行的 2 颗物理微露珠（Smooth-Min 表面张力晶莹亮点）
                vec2 bead1 = vec2(sin(u_time * 0.42) * half_b.x * 0.72, -half_b.y + 1.5 * ppp_safe);
                vec2 bead2 = vec2(half_b.x - 1.5 * ppp_safe, cos(u_time * 0.36 + 1.4) * half_b.y * 0.65);
                float b1_d = length(p - bead1) / max(10.0 * ppp_safe, 1.0);
                float b2_d = length(p - bead2) / max(8.5 * ppp_safe, 1.0);
                float bead_glow = (exp(-(b1_d * b1_d) * 2.2) + exp(-(b2_d * b2_d) * 2.4)) * edge_band * u_caustic_gain;

                // 3 通道 Cauchy 虹彩色散棱镜边
                float ca_ph = ang_p * 2.0 - u_time * 0.72;
                vec3 prism_col = vec3(
                    0.56 + 0.44 * sin(ca_ph),
                    0.76 + 0.24 * sin(ca_ph + 2.094),
                    0.90 + 0.10 * sin(ca_ph + 4.188)
                );
                vec3 caustic_col = mix(prism_col, u_rim_col, 0.28);

                // 光标接近时的液态张力粘连高光（Smooth-Min 边缘拉丝聚焦）
                float m_focus = 1.0;
                float m_bridge = 0.0;
                if (u_has_mouse > 0.5) {
                    float md = length(inner_px - u_mouse_px);
                    float mu = md / max(95.0 * ppp_safe, 1.0);
                    float m_k = exp(-(mu * mu));
                    m_focus += m_k * 1.45;
                    m_bridge = m_k * rim_line * u_caustic_gain * 0.55;
                }

                // 全站点击扩散物理冲击波扫过玻璃面板
                float click_wave = 0.0;
                if (u_click_age >= 0.0 && u_click_age < 1.65) {
                    vec2 scr_uv_c = gl_FragCoord.xy / max(u_screen_px, vec2(1.0));
                    vec2 c_uv = vec2(u_click_uv.x, 1.0 - u_click_uv.y);
                    float c_dist = length((scr_uv_c - c_uv) * vec2(u_screen_px.x / max(u_screen_px.y, 1.0), 1.0));
                    float c_u = (c_dist - u_click_age * 0.72) * 18.0;
                    click_wave = exp(-u_click_age * 2.15) * exp(-(c_u * c_u)) * u_caustic_gain * 0.42;
                }

                float c_a = clamp(
                    (caustic_net * 0.22 + rim_line * edge_band * u_caustic_gain * 0.34 + bead_glow * 0.36) * m_focus
                    + m_bridge + click_wave,
                    0.0,
                    0.56
                ) * ((u_is_light > 0.5) ? 0.48 : 1.0) * fill_aa;
                if (c_a > 0.002) {
                    vec3 final_c = mix(caustic_col, vec3(0.95, 0.99, 1.0), clamp(bead_glow * 0.45 + click_wave, 0.0, 0.65));
                    vec4 c_pm = vec4(final_c * c_a, c_a);
                    accum = c_pm + accum * (1.0 - c_pm.a);
                }
            }

            // 3c-5. ION × 终末地四角精密光学微角标（6pt 内缩，5pt 臂长，1px 锐利 L 型）
            if (u_ion_tactical_ticks > 0.01 && u_inner_size.x > 48.0 * ppp_safe && u_inner_size.y > 28.0 * ppp_safe) {
                float inset_t = 5.5 * ppp_safe;
                float arm = 5.2 * ppp_safe;
                float th = 0.68 * ppp_safe;
                vec2 edge_d = half_b - abs(p) - vec2(inset_t);
                float h_arm = (1.0 - smoothstep(th, th + 0.45 * ppp_safe, abs(edge_d.y)))
                    * step(-0.2 * ppp_safe, edge_d.x) * (1.0 - smoothstep(arm - 0.5 * ppp_safe, arm, edge_d.x));
                float v_arm = (1.0 - smoothstep(th, th + 0.45 * ppp_safe, abs(edge_d.x)))
                    * step(-0.2 * ppp_safe, edge_d.y) * (1.0 - smoothstep(arm - 0.5 * ppp_safe, arm, edge_d.y));
                float tick_mask = max(h_arm, v_arm);
                float corner_dot = (1.0 - smoothstep(0.9 * ppp_safe, 1.8 * ppp_safe, length(edge_d)));
                // 左上/右下点缀工业黄 #FFE100，右上/左下保持冰青 #55F4F1
                bool diag_yellow = (p.x < 0.0 && p.y < 0.0) || (p.x > 0.0 && p.y > 0.0);
                vec3 tick_col = diag_yellow
                    ? vec3(1.0, 0.882, 0.0)
                    : vec3(0.333, 0.957, 0.945);
                float t_a = clamp(max(tick_mask * 0.62, corner_dot * 0.88) * u_ion_tactical_ticks, 0.0, 0.85)
                    * ((u_is_light > 0.5) ? 0.55 : 1.0) * fill_aa;
                if (t_a > 0.002) {
                    vec4 t_pm = vec4(tick_col * t_a, t_a);
                    accum = t_pm + accum * (1.0 - t_pm.a);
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

    float silk1 = pow(max(1e-4, 0.5 + 0.5 * sin(sp1 + n1 * 3.0)), 1.9);
    float silk2 = pow(max(1e-4, 0.5 + 0.5 * cos(sp2 + n2 * 2.6)), 2.3);
    float mist = smoothstep(0.30, 0.86, n1 * 0.62 + n2 * 0.38) * 0.30;
    float wisps = clamp(silk1 * 0.58 + silk2 * 0.42 + mist, 0.0, 1.35);

    float inner_fade = smoothstep(r_inner * 0.94, r_inner + 0.022, disk_r);
    float outer_fade = pow(max(1e-4, smoothstep(r_outer, r_horizon * 1.48, disk_r)), 1.50);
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
        float photon_bloom = exp(-pow(max(1e-4, dr) / 0.044, 1.60)) * 0.58;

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

        float outer_corona = exp(-pow(max(1e-4, dr) / 0.18, 1.55)) * 0.24 * smoothstep(0.56, 0.24, r);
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
        float fresnel_soft = pow(max(1e-4, 1.0 - ndv), 3.2);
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

/// ION 星潮 × 终末地物理光学全屏叠加着色器（GLSL 330 Core）。
/// 特性：
/// - 3 组非对称星潮水波 + 鼠标指针高斯尾迹 + 点击同心冲击波；
/// - 26° 倾角深空星河与两层闪烁微星点点；
/// - Smooth-Min (k = 0.065) 活体水珠物理融合群 + 光标磁吸跟随水珠；
/// - Snell 折射 + 3 通道 Cauchy RGB 物理色散 + 投影焦散光斑 + Schlick Fresnel 轮廓光；
/// - 终末地极细光学十字标尺与克制的工业黄/冰青基准微标；
/// - Premultiplied Alpha 输出，按 `u_reading_mask` 自动压柔正文阅读区对比度。
pub const FRAG_ION_STAR_TIDE: &str = r#"#version 330 core
in vec2 v_uv;
out vec4 frag_color;

uniform vec2 u_size_px;
uniform float u_time;
uniform float u_is_light;
uniform float u_intensity;
uniform float u_reading_mask;
uniform vec2 u_mouse_uv;
uniform vec2 u_mouse_vel;
uniform float u_has_mouse;
uniform vec2 u_click_uv;
uniform float u_click_age;
uniform vec3 u_accent_primary;
uniform vec3 u_accent_secondary;
uniform vec3 u_accent_tactical;
uniform vec3 u_bg_void;
uniform vec4 u_orbs[17];
uniform vec4 u_ripples[8];
uniform float u_ior;
uniform float u_disp;
uniform float u_caustic;
uniform float u_visc;
uniform float u_star_gain;
uniform float u_warp_gain;
uniform float u_surge;
uniform float u_has_backdrop;
uniform sampler2D u_backdrop_tex;
uniform float u_has_prev_backdrop;
uniform sampler2D u_prev_backdrop_tex;
uniform vec4 u_wp_cover_uv;
uniform vec4 u_prev_wp_cover_uv;
uniform vec4 u_wp_wave;
uniform float u_oneshot_active;
uniform float u_depth_z;
uniform float u_dim_bg;
uniform float u_drop_gain;
uniform vec4 u_dive_rings[3];
uniform vec4 u_morph_orbs[12];
uniform float u_morph_alpha;
uniform vec4 u_bridge_seg;
uniform vec2 u_bridge_meta;
uniform vec4 u_flight_orb;

float ist_hash21(vec2 p) {
    p = fract(p * vec2(234.34, 435.345));
    p += dot(p, p + 34.23);
    return fract(p.x * p.y);
}

vec2 ist_hash22(vec2 p) {
    float n = sin(dot(p, vec2(41.0, 289.0)));
    return fract(vec2(262144.0, 32768.0) * n);
}

float ist_smin(float a, float b, float k) {
    float h = max(k - abs(a - b), 0.0) / max(k, 1e-4);
    return min(a, b) - h * h * k * 0.25;
}

vec3 ist_soft_tone(vec3 x) {
    vec3 c = max(x, vec3(0.0));
    return c / (c + vec3(0.65)) * 1.48;
}

float ist_water_height(vec2 p, float t) {
    float w = 0.0;
    w += sin(p.x * 4.8 + t * 1.15 + sin(p.y * 3.1 - t * 0.65) * 1.3) * 0.011;
    w += cos(p.y * 5.6 - t * 0.92 + sin(p.x * 2.9 + t * 0.52) * 1.1) * 0.009;
    w += sin((p.x + p.y) * 7.5 + t * 1.4) * 0.004;
    for (int i = 0; i < 8; i++) {
        vec4 rp = u_ripples[i];
        if (rp.w > 0.001) {
            float d = length(p - rp.xy);
            float front = rp.z * 0.95;
            float env_u = (d - front) * 9.5;
            float env = exp(-(env_u * env_u)) * exp(-rp.z * 1.35) * rp.w;
            w += sin((d - front) * 46.0) * env * 0.032;
        }
    }
    return w * (0.45 + 0.55 * clamp(u_warp_gain, 0.0, 2.0));
}

vec3 ist_star_layer(vec2 uv, float scale, float density, float t) {
    vec2 gv = fract(uv * scale) - 0.5;
    vec2 id = floor(uv * scale);
    vec2 rnd = ist_hash22(id);
    vec2 sp = (rnd - 0.5) * 0.72;
    float d = length(gv - sp);
    float seed = ist_hash21(id + 3.17);
    if (seed < density) {
        return vec3(0.0);
    }
    float tw = 0.52 + 0.48 * sin(t * (1.2 + rnd.x * 2.8) + seed * 42.0);
    float core = smoothstep(0.075 + 0.045 * rnd.y, 0.004, d);
    float rays = 0.0;
    if (seed > 0.945) {
        float ax = smoothstep(0.024, 0.0, abs(gv.y - sp.y)) * smoothstep(0.36, 0.0, abs(gv.x - sp.x));
        float ay = smoothstep(0.024, 0.0, abs(gv.x - sp.x)) * smoothstep(0.36, 0.0, abs(gv.y - sp.y));
        rays = (ax + ay) * 0.72 * tw;
    }
    vec3 col = mix(vec3(0.76, 0.93, 1.0), u_accent_tactical * 0.85 + 0.15, step(0.78, rnd.x));
    return col * (core * tw + rays) * (1.1 + 0.6 * rnd.y);
}

// 统一光学叠加场景：实时弯曲真实壁纸 + 终末地精密坐标网格 + #FFE100 准星 + 星轨同心环 + 闪烁星群
vec3 ist_eval_optical_overlay(vec2 p, float aspect, float t, float read_calm) {
    float wh = ist_water_height(p, t);
    vec2 wp = p + vec2(wh * 0.50, -wh * 0.42);
    float sg = clamp(u_star_gain, 0.25, 2.2);

    vec3 col = vec3(0.0);

    // 26° 倾角星河光雾带
    float ang = -0.45;
    float ca = cos(ang);
    float sa = sin(ang);
    vec2 rp = vec2(wp.x * ca - wp.y * sa, wp.x * sa + wp.y * ca);
    float band = exp(-(rp.y * rp.y) * 8.5);
    float neb = 0.5 + 0.5 * sin(rp.x * 2.8 + t * 0.25 + sin(rp.y * 7.5 - t * 0.18));
    vec3 neb_col = mix(u_accent_primary * 0.22, u_accent_tactical * 0.14, neb * 0.45) * band * (0.45 + 0.22 * u_surge) * sg;
    col += neb_col;

    // 流动焦散光网
    float c1 = sin(wp.x * 7.0 + sin(wp.y * 4.5 + t * 0.85) * 1.4 - t * 0.5);
    float c2 = cos(wp.y * 8.2 - sin(wp.x * 5.2 - t * 0.72) * 1.3 + t * 0.45);
    float c_base = clamp(0.5 + 0.5 * sin((c1 + c2) * 2.6), 0.0, 1.0);
    float c_sq = c_base * c_base;
    float caustic_net = c_sq * c_sq * c_base;
    col += mix(u_accent_primary, u_accent_secondary, 0.32) * caustic_net * 0.22 * sg;

    // 终末地精密光学坐标网格（细次格 + 主格 + #FFE100 十字对准星）
    vec2 fw_min = max(fwidth(wp * 10.0), vec2(0.002));
    vec2 g_minor = abs(fract(wp * 10.0 - 0.5) - 0.5) / fw_min;
    float l_minor = 1.0 - min(min(g_minor.x, g_minor.y), 1.0);
    vec2 fw_maj = max(fwidth(wp * 2.5 - 0.5), vec2(0.002));
    vec2 g_major = abs(fract(wp * 2.5 - 0.5) - 0.5) / fw_maj;
    float l_major = 1.0 - min(min(g_major.x, g_major.y), 1.0);
    col += u_accent_secondary * l_minor * (u_is_light > 0.5 ? 0.05 : 0.085);
    col += u_accent_primary * l_major * (u_is_light > 0.5 ? 0.11 : 0.16);

    vec2 mc = fract(wp * 2.5 - 0.5) - 0.5;
    float cross_x = step(abs(mc.y), 0.0030) * step(abs(mc.x), 0.026);
    float cross_y = step(abs(mc.x), 0.0030) * step(abs(mc.y), 0.026);
    col += u_accent_tactical * max(cross_x, cross_y) * (u_is_light > 0.5 ? 0.40 : 0.58);

    // 扫描光刃（极其克制）
    float scan_u = (fract((wp.x * 0.45 - wp.y * 0.32) - t * 0.08) - 0.5);
    float scan = exp(-(scan_u * scan_u) * 900.0);
    col += u_accent_tactical * scan * 0.09;

    // 中心星轨同心弧
    float r_dist = length(wp - vec2(-0.08, 0.02));
    float ring1 = smoothstep(0.0038, 0.0008, abs(r_dist - 0.36));
    float ring2 = smoothstep(0.0028, 0.0008, abs(r_dist - 0.56));
    col += u_accent_primary * (ring1 * 0.22 + ring2 * 0.13);

    // 三层闪烁星群 + 四芒衍射星芒
    vec3 st = vec3(0.0);
    st += ist_star_layer(wp + vec2(t * 0.004, -t * 0.002), 7.5, 0.83, t);
    st += ist_star_layer(wp * 1.15 - vec2(t * 0.006, t * 0.003), 13.0, 0.87, t * 1.2) * 0.85;
    st += ist_star_layer(rp * 0.9 + vec2(0.0, t * 0.003), 22.0, 0.80 - 0.16 * band, t * 0.9) * (0.45 + 0.85 * band);
    col += st * 0.95 * sg;

    return col * read_calm;
}

vec3 ist_linear_to_srgb(vec3 c) {
    vec3 cl = clamp(c, 0.0, 1.0);
    vec3 lo = cl * 12.92;
    vec3 hi = 1.055 * pow(max(cl, vec3(1e-5)), vec3(1.0 / 2.4)) - 0.055;
    return mix(lo, hi, step(vec3(0.0031308), cl));
}

vec3 ist_sample_wp_oneshot(vec2 uv_top, sampler2D tex, vec4 cov, float ready) {
    vec3 base = mix(vec3(0.02, 0.048, 0.105), vec3(0.925, 0.952, 0.982), u_is_light);
    if (ready > 0.5) {
        float zoom = 1.0 + u_depth_z * 0.042;
        vec2 focal = vec2(0.68, 0.44);
        vec2 zuv = clamp((uv_top - focal) / zoom + focal, vec2(0.001), vec2(0.999));
        vec2 tuv = mix(cov.xy, cov.zw, zuv);
        // egui_glow uploads textures as GL_SRGB8_ALPHA8 (hardware decodes to linear)
        // and disables FRAMEBUFFER_SRGB for custom paint callbacks. Encode back to sRGB.
        vec3 wp = ist_linear_to_srgb(texture(tex, clamp(tuv, vec2(0.001), vec2(0.999))).rgb);
        return mix(wp, mix(vec3(0.95, 0.97, 0.995), wp, 0.80), u_is_light);
    }
    return base;
}

vec3 ist_eval_oneshot_scene(vec2 p, float aspect, float t, float inside_drop) {
    float wh = ist_water_height(p, t);
    vec2 wp = p + vec2(wh * 0.44, -wh * 0.36);
    vec2 uv_top = vec2(wp.x / max(aspect, 0.2) + 0.5, 0.5 - wp.y);

    vec3 col = ist_sample_wp_oneshot(uv_top, u_backdrop_tex, u_wp_cover_uv, u_has_backdrop);
    if (u_wp_wave.w > 0.005 && u_has_prev_backdrop > 0.5) {
        vec2 wd = p - u_wp_wave.xy;
        float wdist = length(wd);
        vec2 wdir = wd / max(wdist, 1e-4);
        float wedge = u_wp_wave.z;
        float wdiff = (wdist - wedge) * 13.0;
        float band = exp(-(wdiff * wdiff)) * u_wp_wave.w;
        float mix_in = 1.0 - smoothstep(wedge - 0.028, wedge + 0.028, wdist);
        vec2 refr_off = wdir * band * 0.054 * (0.65 + 0.35 * sin((wdist - wedge) * 48.0));
        float cdw = clamp(u_disp, 0.0, 0.16) * 0.26 * band;
        vec2 p_c = wp + refr_off;
        vec2 p_r = p_c - wdir * cdw;
        vec2 p_b = p_c + wdir * cdw;
        vec2 uv_c = vec2(p_c.x / max(aspect, 0.2) + 0.5, 0.5 - p_c.y);
        vec2 uv_r = vec2(p_r.x / max(aspect, 0.2) + 0.5, 0.5 - p_r.y);
        vec2 uv_b = vec2(p_b.x / max(aspect, 0.2) + 0.5, 0.5 - p_b.y);
        vec3 c_new = vec3(
            ist_sample_wp_oneshot(uv_r, u_backdrop_tex, u_wp_cover_uv, u_has_backdrop).r,
            ist_sample_wp_oneshot(uv_c, u_backdrop_tex, u_wp_cover_uv, u_has_backdrop).g,
            ist_sample_wp_oneshot(uv_b, u_backdrop_tex, u_wp_cover_uv, u_has_backdrop).b
        );
        vec3 c_old = vec3(
            ist_sample_wp_oneshot(uv_r, u_prev_backdrop_tex, u_prev_wp_cover_uv, u_has_prev_backdrop).r,
            ist_sample_wp_oneshot(uv_c, u_prev_backdrop_tex, u_prev_wp_cover_uv, u_has_prev_backdrop).g,
            ist_sample_wp_oneshot(uv_b, u_prev_backdrop_tex, u_prev_wp_cover_uv, u_has_prev_backdrop).b
        );
        col = mix(c_old, c_new, mix_in);
        vec3 wprism = 0.5 + 0.5 * cos(6.28318 * (wdist * 7.0 - wedge * 5.0 + vec3(0.0, 0.33, 0.67)));
        float crest_d = (wdist - wedge) * 34.0;
        float crest_hi = exp(-(crest_d * crest_d)) * u_wp_wave.w;
        col += mix(
            wprism * crest_hi * 0.92 + vec3(0.82, 0.96, 1.0) * band * 0.26,
            vec3(0.05, 0.38, 0.76) * crest_hi * 0.42 + wprism * crest_hi * 0.40,
            u_is_light
        );
    }

    // Zero dimming scrim: keep 4K wallpaper & character portrait 100% crisp & vivid.
    // Restrict subtle Endfield coordinate grid & stars strictly to the left non-face zone.
    float left_zone = 1.0 - smoothstep(0.08, 0.56, uv_top.x);

    float shaft_d = (wp.x + 0.32 - 0.12 * sin(t * 0.4)) * 2.6;
    float shaft = exp(-(shaft_d * shaft_d)) * smoothstep(-0.5, 0.55, wp.y) * (u_depth_z * 0.045) * left_zone;
    col += vec3(0.12, 0.68, 0.95) * shaft * (1.0 - u_is_light);

    vec2 g_maj = abs(fract(wp * 2.4 - 0.5) - 0.5) / max(fwidth(wp * 2.4), vec2(0.002));
    float l_maj = 1.0 - min(min(g_maj.x, g_maj.y), 1.0);
    float gf = mix(0.0, 0.58, max(left_zone * 0.82, inside_drop));
    col = mix(col, mix(vec3(0.48, 0.84, 1.0), vec3(0.06, 0.14, 0.24), u_is_light), l_maj * 0.095 * gf);
    vec2 mc = fract(wp * 2.4 - 0.5) - 0.5;
    float rc = max(step(abs(mc.y), 0.0030) * step(abs(mc.x), 0.026), step(abs(mc.x), 0.0030) * step(abs(mc.y), 0.026));
    col = mix(col, mix(u_accent_tactical, vec3(0.76, 0.56, 0.0), u_is_light), rc * 0.40 * gf);

    vec3 st = ist_star_layer(wp + vec2(t * 0.004, -t * 0.002), 8.0, 0.87, t)
            + ist_star_layer(wp * 1.15 - vec2(t * 0.006, t * 0.003), 14.0, 0.90, t * 1.2) * 0.72;
    col += st * mix(0.78, 0.08, u_is_light) * clamp(u_star_gain, 0.25, 2.2) * (left_zone * 0.85 + inside_drop * 0.42);
    return col;
}

vec3 ist_eval_full_scene(vec2 p, float aspect, float t) {
    if (u_oneshot_active > 0.5) {
        return ist_eval_oneshot_scene(p, aspect, t, 1.0);
    }
    vec3 ov = ist_eval_optical_overlay(p, aspect, t, 1.0);
    if (u_has_backdrop > 0.5) {
        vec2 uv = clamp(p / vec2(max(aspect, 0.2), 1.0) + vec2(0.5), vec2(0.003), vec2(0.997));
        vec3 tex_c = texture(u_backdrop_tex, uv).rgb;
        return tex_c * 1.18 + ov * 1.28;
    }
    vec3 bg_dark = mix(vec3(0.028, 0.045, 0.082), vec3(0.012, 0.020, 0.036), clamp(length(p) * 0.92, 0.0, 1.0));
    vec3 bg_light = mix(vec3(0.945, 0.958, 0.976), vec3(0.845, 0.880, 0.925), clamp(length(p) * 0.92, 0.0, 1.0));
    return mix(bg_dark, bg_light, u_is_light) + ov;
}

vec2 ist_orb_field(vec2 p) {
    float d = 1e5;
    float gold_w = 0.0;
    float w_sum = 0.0;
    float k = clamp(u_visc, 0.020, 0.180);
    bool first = true;
    for (int i = 0; i < 17; i++) {
        vec4 o = u_orbs[i];
        if (o.z <= 0.001) {
            continue;
        }
        float di = length(p - o.xy) - o.z;
        float w = exp(-max(di, 0.0) * 14.0);
        gold_w += w * o.w;
        w_sum += w;
        if (first) {
            d = di;
            first = false;
        } else {
            d = ist_smin(d, di, k);
        }
    }
    if (u_flight_orb.z > 0.001) {
        float df = length(p - u_flight_orb.xy) - u_flight_orb.z;
        float wf = exp(-max(df, 0.0) * 12.0);
        gold_w += wf;
        w_sum += wf;
        d = first ? df : ist_smin(d, df, 0.045);
    }
    float tint = (w_sum > 1e-4) ? (gold_w / w_sum) : 0.0;
    return vec2(d, tint);
}

// Analytic catenary hourglass crystal-water meniscus bridge (flush to glass borders)
float ist_bridge_field(vec2 p, float t) {
    if (u_bridge_meta.x <= 0.005) {
        return 1e5;
    }
    vec2 a = u_bridge_seg.xy;
    vec2 b = u_bridge_seg.zw;
    float span = max(b.x - a.x, 0.008);
    float u = (p.x - a.x) / span;
    float uc = clamp(u, 0.0, 1.0);
    float wr = max(u_bridge_meta.y, 0.008);
    float s = (uc - 0.5) * 2.0;
    float flare = pow(max(abs(s), 1e-4), 2.15);
    float pulse = sin(t * 2.0) * 0.0012;
    float bead_pos = 0.5 + 0.30 * sin(t * 1.35);
    float bead_u = (uc - bead_pos) * 4.2;
    float bead = exp(-(bead_u * bead_u)) * 0.0038;
    float half_h = mix(wr * 0.66, min(0.032, wr * 1.85), flare) + pulse + bead;
    float cy = mix(a.y, b.y, uc);
    float dx = max(a.x - p.x, p.x - b.x) - 0.002;
    float dy = abs(p.y - cy) - half_h;
    float corner = 0.003;
    vec2 q = vec2(dx, dy) + corner;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - corner;
}

// 3 concurrent pressurized concentric dive/surface lens rings + trailing micro-bubbles
vec2 ist_dive_ring_field(vec2 p, float t) {
    float d = 1e5;
    float dir_w = 0.0;
    float ws = 0.0;
    bool first = true;
    for (int i = 0; i < 3; i++) {
        vec4 rg = u_dive_rings[i];
        float s = abs(rg.w);
        if (s <= 0.005) {
            continue;
        }
        vec2 rel = p - rg.xy;
        float ang = (dot(rel, rel) > 1e-8) ? atan(rel.y, rel.x) : 0.0;
        float rad = rg.z + sin(ang * 5.0 + t * 2.4 + float(i) * 2.1) * 0.011 * s;
        float thick = mix(0.010, 0.036, s) * (0.86 + 0.18 * cos(ang * 7.0 - t * 3.1));
        float dr = abs(length(rel) - rad) - thick;
        for (int b = 0; b < 4; b++) {
            float ba = float(b) * 1.5708 + float(i) * 0.7 + t * (rg.w > 0.0 ? 0.6 : -0.6);
            vec2 bp = rg.xy + vec2(cos(ba), sin(ba)) * (rad - (rg.w > 0.0 ? 0.055 : -0.055));
            dr = ist_smin(dr, length(p - bp) - (0.014 + 0.012 * s), 0.030);
        }
        float w = exp(-max(dr, 0.0) * 12.0) * s;
        dir_w += w * (rg.w > 0.0 ? 1.0 : -1.0);
        ws += w;
        if (first) {
            d = dr;
            first = false;
        } else {
            d = ist_smin(d, dr, 0.036);
        }
    }
    return vec2(d, ws > 1e-4 ? dir_w / ws : 0.0);
}

// 12 Smooth-Min retargetable morphing droplets for interruptible cross-depth transitions
float ist_morph_field(vec2 p) {
    if (u_morph_alpha <= 0.005) {
        return 1e5;
    }
    float d = 1e5;
    bool first = true;
    for (int i = 0; i < 12; i++) {
        vec4 mo = u_morph_orbs[i];
        if (mo.z <= 0.001) {
            continue;
        }
        float di = length(p - mo.xy) - mo.z;
        if (first) {
            d = di;
            first = false;
        } else {
            d = ist_smin(d, di, 0.082);
        }
    }
    return d;
}

float ist_dome_height(vec2 p, float t) {
    float d = ist_orb_field(p).x;
    if (u_oneshot_active > 0.5) {
        d = min(d, ist_bridge_field(p, t));
        d = min(d, ist_dive_ring_field(p, t).x);
        d = min(d, ist_morph_field(p));
    }
    float inside = max(-d, 0.0);
    float h = sqrt(clamp(inside * 0.44 + inside * inside * 1.85, 0.0, 0.38));
    return h + ist_water_height(p, t) * 0.36;
}

void main() {
    float aspect = u_size_px.x / max(u_size_px.y, 1.0);
    vec2 p = (v_uv - 0.5) * vec2(aspect, 1.0);
    float t = mod(u_time, 6283.1853);
    float gain = clamp(u_intensity, 0.0, 1.25);

    // ── One-Shot v6.2 Full-Frame Optical Canvas Branch ────────────────────────
    if (u_oneshot_active > 0.5) {
        float e = 0.0035;
        float wh_c = ist_water_height(p, t);
        vec2 gr = vec2(-(ist_water_height(p + vec2(e, 0.0), t) - wh_c), -(ist_water_height(p + vec2(0.0, e), t) - wh_c))
                * (1.0 + clamp(u_warp_gain, 0.0, 2.0) * 1.4);
        vec3 bg = ist_eval_oneshot_scene(p + gr, aspect, t, 0.0);

        vec3 l_dir = normalize(vec3(-0.48, 0.62, 0.78));
        vec2 off_s = -l_dir.xy * 0.068;
        vec2 f = ist_orb_field(p);
        vec2 rf = ist_dive_ring_field(p, t);
        float d_orb = f.x;
        float d_br = ist_bridge_field(p, t);
        float d_ring = rf.x;
        float d_morph = ist_morph_field(p);
        float d_trans = min(d_ring, d_morph);
        float tint = (d_br < d_orb) ? 0.36 : f.y;
        if (d_ring < d_orb && d_ring < d_br) { tint = rf.y > 0.0 ? 0.72 : 0.22; }
        else if (d_morph < d_orb && d_morph < d_br) { tint = 0.52; }
        float d = min(min(d_orb, d_br), d_trans);

        float flight_boost = (u_flight_orb.z > 0.001 && length(p - u_flight_orb.xy) < 0.16) ? 1.0 : 0.0;
        float bridge_boost = (u_bridge_meta.x > 0.01 && d_br < 0.12) ? u_bridge_meta.x : 0.0;
        float trans_boost = (d_ring < 0.12 || (u_morph_alpha > 0.01 && d_morph < 0.12)) ? 1.0 : 0.0;
        float a_mask = max(u_drop_gain, max(flight_boost, max(bridge_boost, trans_boost)));

        if (a_mask > 0.01) {
            float d_sh = min(min(ist_orb_field(p - off_s).x, ist_bridge_field(p - off_s, t)),
                             min(ist_dive_ring_field(p - off_s, t).x, ist_morph_field(p - off_s)));
            bg *= mix(1.0, mix(0.50, 0.80, u_is_light), smoothstep(0.068, -0.024, d_sh) * 0.60 * a_mask);
            if (u_caustic > 0.001) {
                vec2 cb = p - off_s * 1.24;
                vec2 da = normalize(l_dir.xy + vec2(1e-4));
                float d_r = min(min(ist_orb_field(cb - da * u_disp * 0.13).x, ist_bridge_field(cb - da * u_disp * 0.13, t)),
                                min(ist_dive_ring_field(cb - da * u_disp * 0.13, t).x, ist_morph_field(cb - da * u_disp * 0.13)));
                float d_g = min(min(ist_orb_field(cb).x, ist_bridge_field(cb, t)),
                                min(ist_dive_ring_field(cb, t).x, ist_morph_field(cb)));
                float d_b = min(min(ist_orb_field(cb + da * u_disp * 0.13).x, ist_bridge_field(cb + da * u_disp * 0.13, t)),
                                min(ist_dive_ring_field(cb + da * u_disp * 0.13, t).x, ist_morph_field(cb + da * u_disp * 0.13)));
                float c_r = smoothstep(0.036, -0.006, d_r) * smoothstep(-0.052, -0.002, d_r);
                float c_g = smoothstep(0.036, -0.006, d_g) * smoothstep(-0.052, -0.002, d_g);
                float c_b = smoothstep(0.036, -0.006, d_b) * smoothstep(-0.052, -0.002, d_b);
                float hot_u = d_g + 0.014;
                float hot = exp(-(hot_u * hot_u) * 2400.0);
                vec3 c_rgb = vec3(c_r, c_g, c_b) * (0.30 + 0.68 * hot) * u_caustic;
                vec3 c_dark = c_rgb * vec3(1.0, 0.90, 0.56) * 0.54;
                vec3 c_light = mix(bg, vec3(0.02, 0.46, 0.84), clamp(c_b * hot * u_caustic * 0.58, 0.0, 0.65));
                c_light = mix(c_light, vec3(0.94, 0.68, 0.02), clamp(c_r * hot * u_caustic * 0.46, 0.0, 0.55));
                bg = mix(bg + c_dark, mix(bg, c_light, a_mask), u_is_light);
            }
        }

        float edge_orb = (1.0 - smoothstep(-0.0028, 0.0028, d_orb)) * max(u_drop_gain, flight_boost);
        float edge_br = (1.0 - smoothstep(-0.0020, 0.0020, d_br)) * u_bridge_meta.x;
        float edge_ring = 1.0 - smoothstep(-0.0026, 0.0026, d_ring);
        float edge_morph = (1.0 - smoothstep(-0.0026, 0.0026, d_morph)) * u_morph_alpha;
        float edge_tr = max(edge_ring, edge_morph);
        float edge_mask = max(max(edge_orb, edge_br), edge_tr);
        if (edge_mask <= 0.001) {
            float aura = exp(-max(d, 0.0) * 30.0);
            bg += mix(vec3(0.30, 0.86, 1.0), vec3(1.0, 0.88, 0.10), tint * 0.68) * aura * 0.22 * a_mask * (1.0 - u_is_light);
            frag_color = vec4(clamp(bg, 0.0, 1.0), 1.0);
            return;
        }

        float h_c = ist_dome_height(p, t);
        vec3 n = normalize(vec3(-(ist_dome_height(p + vec2(e, 0.0), t) - h_c) * 12.0, -(ist_dome_height(p + vec2(0.0, e), t) - h_c) * 12.0, 1.0));
        vec3 v = vec3(0.0, 0.0, 1.0);
        float ior_c = clamp(u_ior, 1.10, 1.85);
        float disp_c = clamp(u_disp, 0.0, 0.16);
        vec3 r_r = refract(-v, n, 1.0 / max(1.02, ior_c - disp_c));
        vec3 r_g = refract(-v, n, 1.0 / max(1.02, ior_c));
        vec3 r_b = refract(-v, n, 1.0 / max(1.02, ior_c + disp_c));
        float th = clamp(h_c * 0.50, 0.02, 0.24);
        float mag = 0.26 + th * 2.35;
        vec3 refr = vec3(
            ist_eval_oneshot_scene(p + r_r.xy * mag, aspect, t, 1.0).r,
            ist_eval_oneshot_scene(p + r_g.xy * mag, aspect, t, 1.0).g,
            ist_eval_oneshot_scene(p + r_b.xy * mag, aspect, t, 1.0).b
        );
        vec3 trans = refr * exp(-mix(vec3(0.32, 0.08, 0.02), vec3(0.04, 0.14, 0.42), tint) * th * 6.4);
        float ndv = max(dot(n, v), 0.0);
        float rim = pow(max(1e-4, 1.0 - ndv), 2.0);
        vec3 prism = 0.5 + 0.5 * cos(6.28318 * (n.x * 0.72 - n.y * 0.48 + vec3(0.0, 0.33, 0.67) + t * 0.10));
        trans += prism * rim * clamp(disp_c * 8.4, 0.0, 1.0) * 0.85;
        float f0 = pow((ior_c - 1.0) / (ior_c + 1.0), 2.0);
        float fr = f0 + (1.0 - f0) * pow(max(1e-4, 1.0 - ndv), 3.4);
        vec3 drop_col = mix(trans, mix(vec3(0.08, 0.28, 0.52), vec3(0.84, 0.96, 1.0), smoothstep(-0.25, 0.88, n.y)), fr * 0.52);
        vec3 h1 = normalize(l_dir + v);
        drop_col += vec3(1.0) * pow(max(dot(n, h1), 1e-4), 120.0) * 1.18;
        drop_col += vec3(0.76, 0.96, 1.0) * pow(max(dot(n, h1), 1e-4), 22.0) * 0.18;
        drop_col += vec3(1.0, 0.88, 0.08) * pow(max(dot(n, normalize(normalize(vec3(0.62, -0.52, 0.65)) + v)), 1e-4), 84.0) * 0.62;
        float ct = exp(-abs(d) * 260.0);
        drop_col = mix(drop_col + vec3(0.88, 0.97, 1.0) * ct * 0.74, mix(drop_col, vec3(0.05, 0.22, 0.44), ct * 0.70), u_is_light);
        if (edge_tr > 0.05 || flight_boost > 0.5) {
            vec3 dir_tint = (rf.y < 0.0 && edge_ring > edge_morph) ? vec3(0.52, 0.95, 1.0) : vec3(1.0, 0.88, 0.08);
            drop_col += prism * 0.28 + dir_tint * smoothstep(0.024, 0.0, abs(d)) * 0.46;
        } else if (bridge_boost > 0.25 && edge_br > 0.05) {
            float b_rim = smoothstep(0.014, 0.0, abs(d_br));
            float by = mix(u_bridge_seg.y, u_bridge_seg.w, clamp((p.x - u_bridge_seg.x) / max(u_bridge_seg.z - u_bridge_seg.x, 1e-4), 0.0, 1.0));
            float core_u = (p.y - by) * 220.0;
            float core_line = exp(-(core_u * core_u));
            drop_col += mix(
                prism * 0.26 + vec3(0.78, 0.96, 1.0) * core_line * 0.22 + vec3(1.0, 0.88, 0.16) * b_rim * 0.32,
                vec3(0.04, 0.30, 0.58) * b_rim * 0.42 + prism * 0.20 - vec3(0.08, 0.04, 0.0) * core_line * 0.10,
                u_is_light
            );
        }
        vec3 mapped = drop_col / (drop_col + vec3(0.82)) * 1.62;
        frag_color = vec4(clamp(mix(bg, mapped, edge_mask), 0.0, 1.0), 1.0);
        return;
    }

    // 阅读与角色面部避让柔区
    float read_zone = 1.0 - smoothstep(0.18, 0.72, length((v_uv - vec2(0.42, 0.52)) * vec2(1.15, 1.0)));
    float read_calm = mix(1.0, 0.34, clamp(u_reading_mask * read_zone, 0.0, 1.0));

    // 水面涟漪轻度扭曲叠加层网格与星群
    float e = 0.0035;
    float wh_c = ist_water_height(p, t);
    float wh_x = ist_water_height(p + vec2(e, 0.0), t) - wh_c;
    float wh_y = ist_water_height(p + vec2(0.0, e), t) - wh_c;
    vec2 global_refr = vec2(-wh_x, -wh_y) * (1.2 + clamp(u_warp_gain, 0.0, 2.0) * 1.8);

    vec3 base_col = ist_eval_optical_overlay(p + global_refr, aspect, t, read_calm);
    float base_lum = max(max(base_col.r, base_col.g), base_col.b);
    float alpha = clamp(base_lum * (u_is_light > 0.5 ? 0.55 : 0.85), 0.0, 0.56);

    vec2 field = ist_orb_field(p);
    float d = field.x;
    float tint = field.y;

    // 投影焦散（3 通道分离 RGB 聚光）
    vec3 l_dir = normalize(vec3(-0.48, 0.62, 0.78));
    vec2 off_shadow = -l_dir.xy * 0.064;
    if (u_caustic > 0.001) {
        vec2 caust_base = p - off_shadow * 1.18;
        vec2 disp_axis = l_dir.xy / max(length(l_dir.xy), 1e-5);
        float d_r = ist_orb_field(caust_base - disp_axis * u_disp * 0.12).x;
        float d_g = ist_orb_field(caust_base).x;
        float d_b = ist_orb_field(caust_base + disp_axis * u_disp * 0.12).x;
        float c_r = smoothstep(0.036, -0.006, d_r) * smoothstep(-0.052, -0.002, d_r);
        float c_g = smoothstep(0.036, -0.006, d_g) * smoothstep(-0.052, -0.002, d_g);
        float c_b = smoothstep(0.036, -0.006, d_b) * smoothstep(-0.052, -0.002, d_b);
        float hot_u = d_g + 0.014;
        float hot = exp(-(hot_u * hot_u) * 2600.0);
        vec3 caust_rgb = vec3(c_r, c_g, c_b) * (0.28 + 0.65 * hot) * u_caustic;
        vec3 caust_col = caust_rgb * mix(vec3(0.75, 0.96, 1.0), vec3(1.0, 0.90, 0.56), tint * 0.55) * 0.58 * read_calm;
        base_col += caust_col;
        alpha = max(alpha, clamp(max(max(caust_col.r, caust_col.g), caust_col.b) * 0.72, 0.0, 0.45));
    }

    // 外缘霓虹光晕
    if (d > 0.003) {
        float aura = exp(-max(d, 0.0) * 32.0);
        vec3 aura_col = mix(u_accent_primary, u_accent_tactical, tint * 0.55) * aura * 0.18 * read_calm;
        base_col += aura_col;
        alpha = max(alpha, clamp(aura * 0.18 * read_calm, 0.0, 0.25));
    }

    // 17 颗 Smooth-Min 融合水珠本体：Snell 折射 + 3 通道 Cauchy RGB 色散 + Beer-Lambert 吸收 + Fresnel + 双高光
    float edge_mask = 1.0 - smoothstep(-0.003, 0.003, d);
    if (edge_mask > 0.002) {
        float h_c = ist_dome_height(p, t);
        float hx = ist_dome_height(p + vec2(e, 0.0), t) - h_c;
        float hy = ist_dome_height(p + vec2(0.0, e), t) - h_c;
        vec3 n = normalize(vec3(-hx * 11.5, -hy * 11.5, 1.0));
        vec3 v = vec3(0.0, 0.0, 1.0);

        float ior_c = clamp(u_ior, 1.10, 1.85);
        float disp_c = clamp(u_disp, 0.0, 0.16);
        float ior_r = max(1.02, ior_c - disp_c);
        float ior_g = max(1.02, ior_c);
        float ior_b = max(1.02, ior_c + disp_c);
        vec3 ref_r = refract(-v, n, 1.0 / ior_r);
        vec3 ref_g = refract(-v, n, 1.0 / ior_g);
        vec3 ref_b = refract(-v, n, 1.0 / ior_b);

        float thickness = clamp(h_c * 0.48, 0.02, 0.22);
        vec2 uv_r = p + ref_r.xy * (0.28 + thickness * 2.5);
        vec2 uv_g = p + ref_g.xy * (0.28 + thickness * 2.5);
        vec2 uv_b = p + ref_b.xy * (0.28 + thickness * 2.5);

        vec3 refracted = vec3(
            ist_eval_full_scene(uv_r, aspect, t).r,
            ist_eval_full_scene(uv_g, aspect, t).g,
            ist_eval_full_scene(uv_b, aspect, t).b
        );

        vec3 sigma = mix(vec3(0.55, 0.14, 0.04), vec3(0.08, 0.22, 0.58), tint);
        vec3 absorb = exp(-sigma * thickness * 8.2);
        vec3 transmitted = refracted * absorb;

        float ndv = max(dot(n, v), 0.0);
        float rim_base = max(1.0 - ndv, 0.0);
        float rim = rim_base * rim_base * sqrt(max(rim_base, 1e-5));
        vec3 prism_hue = 0.5 + 0.5 * cos(6.28318 * (n.x * 0.65 - n.y * 0.45 + vec3(0.0, 0.33, 0.67) + t * 0.08));
        transmitted += prism_hue * rim * clamp(disp_c * 7.2, 0.0, 0.92) * 0.72;

        float f0_r = (ior_c - 1.0) / (ior_c + 1.0);
        float f0 = f0_r * f0_r;
        float fr_s = max(1.0 - ndv, 0.0);
        float fr_sq = fr_s * fr_s;
        float fresnel = f0 + (1.0 - f0) * fr_sq * fr_s * sqrt(max(fr_s, 1e-5));
        vec3 env_sky = mix(vec3(0.08, 0.26, 0.46), vec3(0.76, 0.94, 1.0), smoothstep(-0.3, 0.9, n.y));
        vec3 drop_col = mix(transmitted, env_sky, fresnel * 0.60);

        vec3 h1 = normalize(l_dir + v);
        float spec1 = pow(max(dot(n, h1), 1e-4), 120.0);
        float spec_broad = pow(max(dot(n, h1), 1e-4), 20.0);
        vec3 l2 = normalize(vec3(0.62, -0.52, 0.65));
        float spec2 = pow(max(dot(n, normalize(l2 + v)), 1e-4), 80.0);
        drop_col += vec3(1.0) * spec1 * 1.08;
        drop_col += vec3(0.72, 0.94, 1.0) * spec_broad * 0.16;
        drop_col += mix(u_accent_tactical, vec3(0.92, 0.72, 0.0), tint) * spec2 * 0.52;

        float contour = exp(-abs(d) * 260.0);
        drop_col += vec3(0.84, 0.95, 1.0) * contour * 0.58;

        base_col = mix(base_col, drop_col, edge_mask);
        float drop_a = clamp((0.68 + rim * 0.26 + spec1 * 0.25 + contour * 0.20) * read_calm, 0.0, 0.94);
        alpha = max(alpha, edge_mask * drop_a);
    }

    vec3 out_rgb = ist_soft_tone(base_col * gain);
    float out_a = clamp(alpha * gain, 0.0, 0.94);
    if (out_a <= 0.002) {
        discard;
    }
    frag_color = vec4(out_rgb * out_a, out_a);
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
    pub time: Option<glow::UniformLocation>,
    pub caustic_gain: Option<glow::UniformLocation>,
    pub ion_tactical_ticks: Option<glow::UniformLocation>,
    pub click_uv: Option<glow::UniformLocation>,
    pub click_age: Option<glow::UniformLocation>,
    pub global_mouse_uv: Option<glow::UniformLocation>,
    pub has_global_mouse: Option<glow::UniformLocation>,
    pub panel_warp: Option<glow::UniformLocation>,
    pub surge: Option<glow::UniformLocation>,
    pub has_blur_tex: Option<glow::UniformLocation>,
    pub blur_tex: Option<glow::UniformLocation>,
}

pub struct IonStarTideUniforms {
    pub size_px: Option<glow::UniformLocation>,
    pub time: Option<glow::UniformLocation>,
    pub is_light: Option<glow::UniformLocation>,
    pub intensity: Option<glow::UniformLocation>,
    pub reading_mask: Option<glow::UniformLocation>,
    pub mouse_uv: Option<glow::UniformLocation>,
    pub mouse_vel: Option<glow::UniformLocation>,
    pub has_mouse: Option<glow::UniformLocation>,
    pub click_uv: Option<glow::UniformLocation>,
    pub click_age: Option<glow::UniformLocation>,
    pub accent_primary: Option<glow::UniformLocation>,
    pub accent_secondary: Option<glow::UniformLocation>,
    pub accent_tactical: Option<glow::UniformLocation>,
    pub bg_void: Option<glow::UniformLocation>,
    pub orbs: Option<glow::UniformLocation>,
    pub ripples: Option<glow::UniformLocation>,
    pub ior: Option<glow::UniformLocation>,
    pub disp: Option<glow::UniformLocation>,
    pub caustic: Option<glow::UniformLocation>,
    pub visc: Option<glow::UniformLocation>,
    pub star_gain: Option<glow::UniformLocation>,
    pub warp_gain: Option<glow::UniformLocation>,
    pub surge: Option<glow::UniformLocation>,
    pub has_backdrop: Option<glow::UniformLocation>,
    pub backdrop_tex: Option<glow::UniformLocation>,
    pub has_prev_backdrop: Option<glow::UniformLocation>,
    pub prev_backdrop_tex: Option<glow::UniformLocation>,
    pub wp_cover_uv: Option<glow::UniformLocation>,
    pub prev_wp_cover_uv: Option<glow::UniformLocation>,
    pub wp_wave: Option<glow::UniformLocation>,
    pub oneshot_active: Option<glow::UniformLocation>,
    pub depth_z: Option<glow::UniformLocation>,
    pub dim_bg: Option<glow::UniformLocation>,
    pub drop_gain: Option<glow::UniformLocation>,
    pub dive_rings: Option<glow::UniformLocation>,
    pub morph_orbs: Option<glow::UniformLocation>,
    pub morph_alpha: Option<glow::UniformLocation>,
    pub bridge_seg: Option<glow::UniformLocation>,
    pub bridge_meta: Option<glow::UniformLocation>,
    pub flight_orb: Option<glow::UniformLocation>,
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
    pub ion_tide_prog: glow::Program,
    pub ion_tide_u: IonStarTideUniforms,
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
        let ion_tide_prog = match compile_program(gl, VERT_NDC_QUAD, FRAG_ION_STAR_TIDE) {
            Ok(p) => p,
            Err(e) => {
                gl.delete_program(sdf_prog);
                gl.delete_program(down_prog);
                gl.delete_program(up_prog);
                gl.delete_program(rack_prog);
                gl.delete_program(horizon_prog);
                gl.delete_program(nebula_prog);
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
            time: gl.get_uniform_location(sdf_prog, "u_time"),
            caustic_gain: gl.get_uniform_location(sdf_prog, "u_caustic_gain"),
            ion_tactical_ticks: gl.get_uniform_location(sdf_prog, "u_ion_tactical_ticks"),
            click_uv: gl.get_uniform_location(sdf_prog, "u_click_uv"),
            click_age: gl.get_uniform_location(sdf_prog, "u_click_age"),
            global_mouse_uv: gl.get_uniform_location(sdf_prog, "u_global_mouse_uv"),
            has_global_mouse: gl.get_uniform_location(sdf_prog, "u_has_global_mouse"),
            panel_warp: gl.get_uniform_location(sdf_prog, "u_panel_warp"),
            surge: gl.get_uniform_location(sdf_prog, "u_surge"),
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

        let ion_tide_u = IonStarTideUniforms {
            size_px: gl.get_uniform_location(ion_tide_prog, "u_size_px"),
            time: gl.get_uniform_location(ion_tide_prog, "u_time"),
            is_light: gl.get_uniform_location(ion_tide_prog, "u_is_light"),
            intensity: gl.get_uniform_location(ion_tide_prog, "u_intensity"),
            reading_mask: gl.get_uniform_location(ion_tide_prog, "u_reading_mask"),
            mouse_uv: gl.get_uniform_location(ion_tide_prog, "u_mouse_uv"),
            mouse_vel: gl.get_uniform_location(ion_tide_prog, "u_mouse_vel"),
            has_mouse: gl.get_uniform_location(ion_tide_prog, "u_has_mouse"),
            click_uv: gl.get_uniform_location(ion_tide_prog, "u_click_uv"),
            click_age: gl.get_uniform_location(ion_tide_prog, "u_click_age"),
            accent_primary: gl.get_uniform_location(ion_tide_prog, "u_accent_primary"),
            accent_secondary: gl.get_uniform_location(ion_tide_prog, "u_accent_secondary"),
            accent_tactical: gl.get_uniform_location(ion_tide_prog, "u_accent_tactical"),
            bg_void: gl.get_uniform_location(ion_tide_prog, "u_bg_void"),
            orbs: gl.get_uniform_location(ion_tide_prog, "u_orbs"),
            ripples: gl.get_uniform_location(ion_tide_prog, "u_ripples"),
            ior: gl.get_uniform_location(ion_tide_prog, "u_ior"),
            disp: gl.get_uniform_location(ion_tide_prog, "u_disp"),
            caustic: gl.get_uniform_location(ion_tide_prog, "u_caustic"),
            visc: gl.get_uniform_location(ion_tide_prog, "u_visc"),
            star_gain: gl.get_uniform_location(ion_tide_prog, "u_star_gain"),
            warp_gain: gl.get_uniform_location(ion_tide_prog, "u_warp_gain"),
            surge: gl.get_uniform_location(ion_tide_prog, "u_surge"),
            has_backdrop: gl.get_uniform_location(ion_tide_prog, "u_has_backdrop"),
            backdrop_tex: gl.get_uniform_location(ion_tide_prog, "u_backdrop_tex"),
            has_prev_backdrop: gl.get_uniform_location(ion_tide_prog, "u_has_prev_backdrop"),
            prev_backdrop_tex: gl.get_uniform_location(ion_tide_prog, "u_prev_backdrop_tex"),
            wp_cover_uv: gl.get_uniform_location(ion_tide_prog, "u_wp_cover_uv"),
            prev_wp_cover_uv: gl.get_uniform_location(ion_tide_prog, "u_prev_wp_cover_uv"),
            wp_wave: gl.get_uniform_location(ion_tide_prog, "u_wp_wave"),
            oneshot_active: gl.get_uniform_location(ion_tide_prog, "u_oneshot_active"),
            depth_z: gl.get_uniform_location(ion_tide_prog, "u_depth_z"),
            dim_bg: gl.get_uniform_location(ion_tide_prog, "u_dim_bg"),
            drop_gain: gl.get_uniform_location(ion_tide_prog, "u_drop_gain"),
            dive_rings: gl.get_uniform_location(ion_tide_prog, "u_dive_rings"),
            morph_orbs: gl.get_uniform_location(ion_tide_prog, "u_morph_orbs"),
            morph_alpha: gl.get_uniform_location(ion_tide_prog, "u_morph_alpha"),
            bridge_seg: gl.get_uniform_location(ion_tide_prog, "u_bridge_seg"),
            bridge_meta: gl.get_uniform_location(ion_tide_prog, "u_bridge_meta"),
            flight_orb: gl.get_uniform_location(ion_tide_prog, "u_flight_orb"),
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
            ion_tide_prog,
            ion_tide_u,
        })
    }

    pub unsafe fn destroy(&self, gl: &glow::Context) {
        gl.delete_program(self.sdf_prog);
        gl.delete_program(self.down_prog);
        gl.delete_program(self.up_prog);
        gl.delete_program(self.rack_prog);
        gl.delete_program(self.horizon_prog);
        gl.delete_program(self.nebula_prog);
        gl.delete_program(self.ion_tide_prog);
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
            ("FRAG_ION_STAR_TIDE", FRAG_ION_STAR_TIDE),
        ] {
            assert!(
                src.starts_with("#version 330 core"),
                "{name} must start with #version 330 core"
            );
            assert!(src.contains("void main()"), "{name} missing main()");
        }
        assert!(FRAG_SDF_SURFACE.contains("u_caustic_gain"));
        assert!(FRAG_SDF_SURFACE.contains("u_ion_tactical_ticks"));
        assert!(FRAG_ION_STAR_TIDE.contains("ist_smin"));
        assert!(FRAG_ION_STAR_TIDE.contains("refract("));
        assert!(FRAG_ION_STAR_TIDE.contains("u_reading_mask"));
        assert!(FRAG_ION_STAR_TIDE.contains("u_accent_tactical"));
        assert!(FRAG_ION_STAR_TIDE.contains("u_orbs[17]"));
        assert!(FRAG_ION_STAR_TIDE.contains("u_ripples[8]"));
        assert!(FRAG_ION_STAR_TIDE.contains("u_ior"));
        assert!(FRAG_ION_STAR_TIDE.contains("u_disp"));
        assert!(FRAG_ION_STAR_TIDE.contains("u_backdrop_tex"));
        assert!(FRAG_ION_STAR_TIDE.contains("u_prev_backdrop_tex"));
        assert!(FRAG_ION_STAR_TIDE.contains("u_wp_wave"));
        assert!(FRAG_ION_STAR_TIDE.contains("ist_bridge_field"));
        assert!(FRAG_ION_STAR_TIDE.contains("ist_dive_ring_field"));
        assert!(FRAG_ION_STAR_TIDE.contains("ist_morph_field"));
        assert!(FRAG_ION_STAR_TIDE.contains("u_flight_orb"));
        assert!(FRAG_SDF_SURFACE.contains("u_panel_warp"));
        assert!(FRAG_SDF_SURFACE.contains("u_surge"));
        assert!(FRAG_SDF_SURFACE.contains("u_click_uv"));
        assert!(FRAG_SDF_SURFACE.contains("u_global_mouse_uv"));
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
