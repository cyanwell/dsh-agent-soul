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
in vec2 v_uv;
out vec4 frag_color;

uniform vec2 u_outer_size;
uniform vec2 u_inner_size;
uniform vec2 u_screen_px;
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

uniform vec3 u_rim_col;
uniform vec3 u_accent_col;
uniform float u_shimmer_gain;
uniform vec2 u_mouse_px;
uniform float u_has_mouse;
uniform float u_is_light;
uniform float u_noise_amt;

uniform float u_refract_gain;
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
    // 局部外扩像素坐标：左上 (0,0)，右下 u_outer_size
    vec2 outer_px = vec2(v_uv.x * u_outer_size.x, (1.0 - v_uv.y) * u_outer_size.y);
    vec2 center = u_outer_size * 0.5;
    vec2 p = outer_px - center;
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

    // ── 1. 外扩物理双层柔和阴影（近场接触影 + 漫反射远影） ───────────────────
    vec4 accum = vec4(0.0);
    if (u_pass_mode != 2 && u_shadow_col.a > 0.002 && u_shadow_blur > 0.5) {
        float ds = eval_sdf(p - u_shadow_offset, half_b);
        float outside_mask = smoothstep(-1.0, 0.6, d);
        float soft = exp(-max(ds, 0.0) / max(u_shadow_blur * 0.45, 1.0));
        float contact = exp(-max(ds, 0.0) / max(u_shadow_blur * 0.16, 0.8));
        float sh_a = u_shadow_col.a * clamp(soft * 0.58 + contact * 0.48, 0.0, 1.0) * outside_mask;
        accum = vec4(u_shadow_col.rgb * sh_a, sh_a);
    }

    // ── 2. 基体垂直渐变 + L1/L2 模糊纹理液态光学折射采样 ─────────────────────
    if (u_pass_mode != 2 && fill_aa > 0.001) {
        float vy = clamp(inner_px.y / max(u_inner_size.y, 1.0), 0.0, 1.0);
        vec4 fill_c = mix(u_fill_top, u_fill_bot, vy);
        vec3 body_rgb = fill_c.rgb;

        if (u_has_blur_tex > 0.5 && u_refract_gain > 0.002) {
            vec2 scr_uv = gl_FragCoord.xy / max(u_screen_px, vec2(1.0));
            vec2 edge_v = vec2(p.x, -p.y);
            vec2 edge_dir = edge_v / max(length(edge_v), 1e-4);
            float lens = smoothstep(-22.0, 0.0, d);
            vec2 refr_uv = clamp(scr_uv + edge_dir * lens * 0.0095, vec2(0.002), vec2(0.998));
            vec3 blur_rgb = texture(u_blur_tex, refr_uv).rgb;
            // Apple Vibrancy 折射提饱和（深色 1.16x，浅色 1.06x），避免毛玻璃灰暗发死
            float blur_luma = dot(blur_rgb, vec3(0.2126, 0.7152, 0.0722));
            float sat_boost = (u_is_light > 0.5) ? 1.06 : 1.16;
            blur_rgb = clamp(mix(vec3(blur_luma), blur_rgb, sat_boost), 0.0, 1.0);
            body_rgb = mix(body_rgb, blur_rgb, clamp(u_refract_gain, 0.0, 0.85));
        }

        // 3% 屏幕空间高频微颗粒噪声（消除渐变色带，赋予宣纸/磨砂玻璃光学质感）
        if (u_noise_amt > 0.001) {
            float grain = (hash12(gl_FragCoord.xy) - 0.5) * u_noise_amt;
            body_rgb = clamp(body_rgb + vec3(grain), 0.0, 1.0);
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
        }

        // 3d. 外轮廓抗锯齿描边（支持对角双光轨渐变与 03 NeoCeladonEditorial 0.5px 乌丝栏亚像素细线）
        if (u_border_w > 0.05 && eff_border_col.a > 0.002) {
            float half_bw = max(u_border_w, 0.5) * 0.5;
            float subpx_scale = clamp(u_border_w, 0.35, 1.0);
            float b_dist = abs(d + half_bw);
            float b_mask = (1.0 - smoothstep(half_bw - 0.45, half_bw + 0.65, b_dist)) * subpx_scale;
            float b_a = clamp(eff_border_col.a * b_mask, 0.0, 1.0);
            if (b_a > 0.001) {
                vec4 b_pm = vec4(eff_border_col.rgb * b_a, b_a);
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

/// HORIZON 引力透镜黑洞光子环 + 极光吸积盘大气层着色器（适配 HorizonVoid 深空 & HorizonPorcelain 瓷白双极性）。
/// 参考 HORIZON 开源项目 `dist/src/scene/blackHoleCore.js`（MIT License）并重制为克制零干扰的桌面级背景着色器。
pub const FRAG_EVENT_HORIZON: &str = r#"#version 330 core
in vec2 v_uv;
out vec4 frag_color;

uniform vec2 u_size_px;
uniform float u_time;
uniform float u_is_light;
uniform float u_hue_shift;      // 情绪色偏 (-1.0..=1.0，正值偏暖红移，负值偏冷蓝移)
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

void main() {
    vec2 aspect = vec2(u_size_px.x / max(u_size_px.y, 1.0), 1.0);
    // 视界中心略偏右上方，避开左侧主对话/阅读焦点的视线中心
    vec2 center = vec2(0.56, 0.46);
    vec2 p = (v_uv - center) * aspect;
    float r = length(p);
    float ang = atan(p.y, p.x);

    float r_horizon = 0.165;
    float dr = r - r_horizon;
    float t = mod(u_time, 6283.1853);

    // 1. 爱因斯坦光子环与引力透镜双折弧
    float photon_core = exp(-pow((dr - 0.004) / 0.009, 2.0));
    float photon_bloom = exp(-pow(max(0.0, dr) / 0.068, 1.55)) * 0.52;
    float swirl = eh_noise(vec2(cos(ang * 2.0 - t * 0.22), sin(ang * 2.0 - t * 0.22)) * 2.1 + vec2(r * 4.5, t * 0.08));
    float lens_arc1 = exp(-pow((dr - 0.085) / 0.007, 2.0)) * smoothstep(0.32, 0.88, sin(ang * 2.0 + t * 0.18 + swirl * 1.9) * 0.5 + 0.5);
    float lens_arc2 = exp(-pow((dr - 0.165) / 0.008, 2.0)) * smoothstep(0.40, 0.90, cos(ang * 3.0 - t * 0.14 + swirl * 2.1) * 0.5 + 0.5);

    // 2. 倾斜吸积盘丝滑涡流（椭圆平面投影）
    vec2 disk_p = vec2(p.x * 0.92 + p.y * 0.38, (-p.x * 0.38 + p.y * 0.92) * 2.85);
    float disk_r = length(disk_p);
    float disk_ang = atan(disk_p.y, disk_p.x);
    float disk_band = exp(-pow((disk_r - 0.25) / 0.11, 2.0)) * smoothstep(0.11, 0.19, r);
    float disk_filament = 0.55 + 0.45 * sin(disk_ang * 3.0 - t * 0.55 + disk_r * 14.0);
    float accretion = disk_band * disk_filament * 0.46;

    // 3. 情绪色偏调色（红移偏向暖琥珀，冷态维持冰川蓝与极光星紫）
    float shift = clamp(u_hue_shift, -1.0, 1.0);
    vec3 c_prim = (shift >= 0.0)
        ? mix(u_accent_primary, u_accent_warm, shift * 0.55)
        : mix(u_accent_primary, u_accent_secondary, (-shift) * 0.55);
    vec3 c_sec = mix(u_accent_secondary, u_accent_primary, 0.35 + shift * 0.20);

    float halo_energy = photon_core * 0.72 + photon_bloom * 0.55 + (lens_arc1 * 0.34 + lens_arc2 * 0.22) + accretion;
    vec3 glow_col = mix(c_sec, c_prim, smoothstep(0.08, 0.65, halo_energy));
    glow_col = mix(glow_col, vec3(0.95, 0.98, 1.0), smoothstep(0.70, 1.18, halo_energy) * 0.65);

    // 4. 暗色深空与瓷白晴空双极性输出（严格克制透明度，确保正文高对比易读）
    if (u_is_light > 0.5) {
        float core_ink = (1.0 - smoothstep(r_horizon - 0.012, r_horizon + 0.018, r)) * 0.085;
        float veil_a = clamp(halo_energy * 0.19 + core_ink, 0.0, 0.26);
        vec3 porcelain_tint = mix(glow_col, vec3(0.07, 0.22, 0.58), core_ink * 4.0);
        frag_color = vec4(porcelain_tint * veil_a, veil_a);
    } else {
        float core_shadow = (1.0 - smoothstep(r_horizon - 0.010, r_horizon + 0.015, r)) * 0.68;
        float veil_a = clamp(halo_energy * 0.42 + core_shadow * 0.48, 0.0, 0.72);
        vec3 col = mix(glow_col, u_bg_void * 0.35, core_shadow);
        frag_color = vec4(col * veil_a, veil_a);
    }
}
"#;

pub struct SdfUniforms {
    pub outer_size: Option<glow::UniformLocation>,
    pub inner_size: Option<glow::UniformLocation>,
    pub screen_px: Option<glow::UniformLocation>,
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
    pub rim_col: Option<glow::UniformLocation>,
    pub accent_col: Option<glow::UniformLocation>,
    pub shimmer_gain: Option<glow::UniformLocation>,
    pub mouse_px: Option<glow::UniformLocation>,
    pub has_mouse: Option<glow::UniformLocation>,
    pub is_light: Option<glow::UniformLocation>,
    pub noise_amt: Option<glow::UniformLocation>,
    pub refract_gain: Option<glow::UniformLocation>,
    pub has_blur_tex: Option<glow::UniformLocation>,
    pub blur_tex: Option<glow::UniformLocation>,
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

        let sdf_u = SdfUniforms {
            outer_size: gl.get_uniform_location(sdf_prog, "u_outer_size"),
            inner_size: gl.get_uniform_location(sdf_prog, "u_inner_size"),
            screen_px: gl.get_uniform_location(sdf_prog, "u_screen_px"),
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
            rim_col: gl.get_uniform_location(sdf_prog, "u_rim_col"),
            accent_col: gl.get_uniform_location(sdf_prog, "u_accent_col"),
            shimmer_gain: gl.get_uniform_location(sdf_prog, "u_shimmer_gain"),
            mouse_px: gl.get_uniform_location(sdf_prog, "u_mouse_px"),
            has_mouse: gl.get_uniform_location(sdf_prog, "u_has_mouse"),
            is_light: gl.get_uniform_location(sdf_prog, "u_is_light"),
            noise_amt: gl.get_uniform_location(sdf_prog, "u_noise_amt"),
            refract_gain: gl.get_uniform_location(sdf_prog, "u_refract_gain"),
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
            accent_primary: gl.get_uniform_location(horizon_prog, "u_accent_primary"),
            accent_secondary: gl.get_uniform_location(horizon_prog, "u_accent_secondary"),
            accent_warm: gl.get_uniform_location(horizon_prog, "u_accent_warm"),
            bg_void: gl.get_uniform_location(horizon_prog, "u_bg_void"),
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
        })
    }

    pub unsafe fn destroy(&self, gl: &glow::Context) {
        gl.delete_program(self.sdf_prog);
        gl.delete_program(self.down_prog);
        gl.delete_program(self.up_prog);
        gl.delete_program(self.rack_prog);
        gl.delete_program(self.horizon_prog);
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
        assert!(FRAG_SDF_SURFACE.contains("1.16"));
        assert!(FRAG_SDF_SURFACE.contains("1.06"));
    }
}
