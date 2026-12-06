//! Onyx 深色语义 Design Token（设计稿 `ui-design-reference/overview_design_spec.md` 1.1 节）。
//!
//! ★ 设计稿里的派生色全部由同一组 CSS 变量经 `color-mix(in srgb, ...)` 计算得到，没有散落的手写色值。
//!   这里把色板做成常量，把 `color-mix` 做成 sRGB 线性插值函数，派生色一律按公式现算，
//!   保证概览侧栏与 Powertools 仪表盘两套新组件同源取色。
//! ★ 只服务新组件，不改动既有的双世界主题（`theme.rs`）。

use crate::theme::{active_theme, ThemeId};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{pos2, vec2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Shape, Stroke, Style};
use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

/// 一套 Onyx 语义色板。深色是主题本体，浅色是设计稿给出的回退值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OnyxTokens {
    pub dark: bool,
    /// `--background`：页面画布底色，也是时间线圆点 2.5px 镂空隔离环的颜色
    pub background: Color32,
    /// `--card`：侧栏卡片、仪表盘主体、KPI 卡与表格卡片底色
    pub card: Color32,
    /// `--border`：全局 1px 描边、分割线、表格行底线、思考深度微标签边框、徽章底色
    pub border: Color32,
    /// `--secondary`：额度胶囊底色、热力图/健康轨空态格、按钮与悬停底色
    pub secondary: Color32,
    /// `--foreground`：强调标题与数值；粒子球基色
    pub foreground: Color32,
    /// `--secondary-foreground`：导航项、时间线工具名、未选中子 Tab 文字
    pub secondary_foreground: Color32,
    /// `--muted-foreground`：表头、副标题、耗时、脚标、时间轴
    pub muted_foreground: Color32,
    /// `--primary`：进度条、KPI 渐变光源与图标、Sparkline、热力图主色、运行中脉冲点
    pub primary: Color32,
    /// `--success`：时间线完成点、健康轨成功格、请求成功圆点
    pub success: Color32,
    /// `--warning`：余量不足、缓存命中偏低、单次高费用、API 优惠标签
    pub warning: Color32,
    /// `--error`：报错圆点、健康轨报错格、缓存骤降红条
    pub error: Color32,
    /// `--chart-1..5`：分布环图色系
    pub chart: [Color32; 5],
}

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// Onyx 深色（向后兼容静态色板，供旧测试引用；运行时请使用 `onyx()` / `onyx_for(ThemeId)`）。
#[allow(dead_code)]
pub const ONYX_DARK: OnyxTokens = OnyxTokens {
    dark: true,
    background: hex(0x050507),
    card: hex(0x17171C),
    border: hex(0x303035),
    secondary: hex(0x323137),
    foreground: hex(0xF4F4F6),
    secondary_foreground: hex(0xEAEBF1),
    muted_foreground: hex(0xA2A3AC),
    primary: hex(0x2F71E3),
    success: hex(0x7AAE66),
    warning: hex(0xF59E0B),
    error: hex(0xEF4444),
    chart: [
        hex(0x3B82F6),
        hex(0x7AAE66),
        hex(0xA78BFA),
        hex(0xF59E0B),
        hex(0xF472B6),
    ],
};

/// 浅色回退值（设计稿表格第三列）。桌面端两套世界主题都是深色，这里只作完整 Token 底座保留。
#[allow(dead_code)]
pub const ONYX_LIGHT: OnyxTokens = OnyxTokens {
    dark: false,
    background: hex(0xF7F7F9),
    card: hex(0xFFFFFF),
    border: hex(0xE4E4E8),
    secondary: hex(0xECECF0),
    foreground: hex(0x18181B),
    secondary_foreground: hex(0x27272A),
    muted_foreground: hex(0x71717A),
    primary: hex(0x2563EB),
    success: hex(0x16A34A),
    warning: hex(0xD97706),
    error: hex(0xDC2626),
    chart: [
        hex(0x2563EB),
        hex(0x16A34A),
        hex(0x8B5CF6),
        hex(0xF59E0B),
        hex(0xEC4899),
    ],
};

/// 从「一母多相」单一真相源 `ThemePalette` 实时派生对应的 `OnyxTokens`：
/// - `NeoCeladonEditorial` -> 温润暖宣纸 + 汝窑深青瓷色板 (`dark = false`)；
/// - `KineticMonolith` -> 零偏色纯碳黑 + 翡翠玉青精密仪轨 (`dark = true`)；
/// - `AstralLiquidGlass` -> 墨曜深空 + 冰蝶蓝星纱紫 (`dark = true`)；
/// - `DeepSeekWhale` -> 低噪深海梯阶 + 清爽鲸歌青蓝 (`dark = true`)。
pub fn onyx_for(theme_id: ThemeId) -> OnyxTokens {
    let tp = theme_id.palette();
    OnyxTokens {
        dark: !tp.is_light,
        background: tp.surface_0,
        card: tp.surface_1,
        border: tp.hairline,
        secondary: tp.surface_2,
        foreground: tp.text_primary,
        secondary_foreground: tp.text_secondary,
        muted_foreground: tp.text_muted,
        primary: tp.accent_primary,
        success: tp.semantic_ok,
        warning: tp.semantic_warn,
        error: tp.semantic_err,
        chart: [
            tp.accent_primary,
            tp.semantic_ok,
            tp.accent_secondary,
            tp.semantic_warn,
            tp.seal_red,
        ],
    }
}

static THEMED_ONYX_CACHE: OnceLock<[OnyxTokens; 4]> = OnceLock::new();

/// 获取与当前全局活跃 `ThemeId` 实时同步的 `OnyxTokens`（彻底废除写死返回 `&ONYX_DARK` 的孤岛逻辑）。
pub fn onyx() -> &'static OnyxTokens {
    let table = THEMED_ONYX_CACHE.get_or_init(|| {
        [
            onyx_for(ThemeId::AstralLiquidGlass),
            onyx_for(ThemeId::NeoCeladonEditorial),
            onyx_for(ThemeId::KineticMonolith),
            onyx_for(ThemeId::DeepSeekWhale),
        ]
    });
    match active_theme() {
        ThemeId::AstralLiquidGlass => &table[0],
        ThemeId::NeoCeladonEditorial => &table[1],
        ThemeId::KineticMonolith => &table[2],
        ThemeId::DeepSeekWhale => &table[3],
    }
}

impl OnyxTokens {
    /// `--pt-success-text`：`color-mix(in srgb, var(--success) 78%, var(--foreground))`，比圆点亮约 22%，深色下文字更易读。
    pub fn success_text(&self) -> Color32 {
        if self.dark {
            color_mix(self.success, 78.0, self.foreground, None)
        } else {
            self.success
        }
    }

    /// `--pt-error-text`：`color-mix(in srgb, var(--error) 78%, var(--foreground))`。
    pub fn error_text(&self) -> Color32 {
        if self.dark {
            color_mix(self.error, 78.0, self.foreground, None)
        } else {
            self.error
        }
    }

    /// 仪表盘顶栏底色：`color-mix(in srgb, var(--secondary) 24%, var(--card))`。
    pub fn head_bg(&self) -> Color32 {
        if self.dark {
            color_mix(self.secondary, 24.0, self.card, None)
        } else if *self == ONYX_LIGHT {
            hex(0xF5F5F7)
        } else {
            color_mix(self.secondary, 36.0, self.card, None)
        }
    }

    /// 时间线竖线：`color-mix(in srgb, var(--border) 100%, var(--foreground) 8%)`。
    pub fn trail_line(&self) -> Color32 {
        if self.dark {
            color_mix(self.border, 100.0, self.foreground, Some(8.0))
        } else if *self == ONYX_LIGHT {
            hex(0xD6D6DC)
        } else {
            color_mix(self.border, 92.0, self.foreground, Some(8.0))
        }
    }

    /// 胶囊导航槽底色：`color-mix(in srgb, var(--secondary) 48%, var(--card))`。
    pub fn tabs_track(&self) -> Color32 {
        color_mix(self.secondary, 48.0, self.card, None)
    }

    /// 价格口径分段开关底色：`color-mix(in srgb, var(--secondary) 45%, var(--card))`。
    pub fn segmented_track(&self) -> Color32 {
        color_mix(self.secondary, 45.0, self.card, None)
    }

    /// KPI 卡左上 5% 蓝釉光源：`color-mix(in srgb, var(--primary) 5%, var(--card))`。
    pub fn kpi_glaze(&self) -> Color32 {
        color_mix(self.primary, 5.0, self.card, None)
    }

    /// KPI 右上角 28×28 图标盒：`color-mix(in srgb, var(--primary) 12%, var(--card))`。
    pub fn icon_box(&self) -> Color32 {
        color_mix(self.primary, 12.0, self.card, None)
    }

    /// 额度微胶囊底色：`color-mix(in srgb, var(--secondary) 85%, transparent)`，叠在卡片上实测 `#2E2E32`。
    pub fn quota_pill(&self) -> Color32 {
        alpha(self.secondary, 0.85)
    }

    /// 导航行 / 子列表悬停底色：`color-mix(in srgb, var(--secondary) 68%, transparent)`。
    pub fn nav_hover(&self) -> Color32 {
        alpha(self.secondary, 0.68)
    }

    /// 表格行悬停底色：`color-mix(in srgb, var(--secondary) 45%, transparent)`。
    pub fn row_hover(&self) -> Color32 {
        alpha(self.secondary, 0.45)
    }

    /// 健康轨「仅记录未完成」格：`color-mix(in srgb, var(--primary) 22%, var(--secondary))`。
    pub fn health_pending(&self) -> Color32 {
        color_mix(self.primary, 22.0, self.secondary, None)
    }

    /// 环图分段色：`color-mix(in oklab, var(--chart-n) 82%, var(--card))`，这里统一按 sRGB 线性插值近似。
    pub fn chart_soft(&self, idx: usize) -> Color32 {
        color_mix(self.chart[idx % self.chart.len()], 82.0, self.card, None)
    }

    /// 环图底轨：`color-mix(in srgb, var(--muted-foreground) 20%, transparent)`。
    pub fn donut_track(&self) -> Color32 {
        alpha(self.muted_foreground, 0.20)
    }

    /// 缓存骤降行底色：`color-mix(in srgb, var(--error) 8%, transparent)`。
    pub fn drop_row(&self) -> Color32 {
        alpha(self.error, 0.08)
    }

    /// 输入框聚焦光晕：`0 0 0 2px color-mix(in srgb, var(--primary) 16%, transparent)`。
    pub fn focus_ring(&self) -> Color32 {
        alpha(self.primary, 0.16)
    }

    /// 次级按钮悬停：`color-mix(in srgb, var(--secondary) 80%, var(--foreground) 10%)`。
    pub fn secondary_hover(&self) -> Color32 {
        color_mix(self.secondary, 80.0, self.foreground, Some(10.0))
    }

    /// 下拉框悬停边框：`color-mix(in srgb, var(--foreground) 20%, var(--border))`。
    pub fn field_hover_border(&self) -> Color32 {
        color_mix(self.foreground, 20.0, self.border, None)
    }

    /// 粒子球基色（Canvas `rgb(244,244,246)` / 浅色 `rgb(24,24,27)`）。
    pub fn orb_mono(&self) -> Color32 {
        if self.dark {
            Color32::from_rgb(244, 244, 246)
        } else {
            Color32::from_rgb(24, 24, 27)
        }
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// color-mix 与不透明度
// ═════════════════════════════════════════════════════════════════════════════

/// 按浏览器的合成模型构造颜色：sRGB（gamma）空间的直通色 `rgb`（0..=255）与不透明度 `a`（0..=1）。
///
/// ★ egui 的 `Color32::from_rgba_unmultiplied` 在线性空间预乘，而 egui_glow 关闭 `FRAMEBUFFER_SRGB`、
///   在 gamma 空间按预乘色混合；两者叠加会让低不透明度的颜色比浏览器亮一倍左右（8% 的面积图会变成近 20%）。
///   这里直接在 gamma 空间预乘，屏幕上的合成结果与设计稿（CSS）一致。
pub fn css_rgba(r: f32, g: f32, b: f32, a: f32) -> Color32 {
    let a = if a.is_finite() {
        a.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let q = |v: f32| (v.clamp(0.0, 255.0) * a).round() as u8;
    Color32::from_rgba_premultiplied(q(r), q(g), q(b), (a * 255.0).round() as u8)
}

/// [`css_rgba`] 的逆运算：取出 gamma 空间的直通色 `(r, g, b)`（0..=255）与不透明度（0..=1）。
pub fn css_unmultiply(c: Color32) -> [f32; 4] {
    let [r, g, b, a] = c.to_array();
    if a == 0 {
        return [0.0; 4];
    }
    let af = a as f32 / 255.0;
    [r as f32 / af, g as f32 / af, b as f32 / af, af]
}

/// 复刻 CSS `color-mix(in srgb, a pa%, b pb%)`：
/// - `pb` 省略时取 `100 - pa`；
/// - 两个百分比之和不是 100 时先按比例归一；和小于 100 时，结果再整体乘以 `和 / 100` 的不透明度；
/// - 在 sRGB 空间做预乘 Alpha 的线性插值（与浏览器的 `in srgb` 插值一致）。
pub fn color_mix(a: Color32, pa: f32, b: Color32, pb: Option<f32>) -> Color32 {
    let pa = if pa.is_finite() {
        pa.clamp(0.0, 100.0)
    } else {
        0.0
    };
    let pb = pb
        .filter(|v| v.is_finite())
        .unwrap_or(100.0 - pa)
        .clamp(0.0, 100.0);
    let sum = pa + pb;
    if sum <= f32::EPSILON {
        return Color32::TRANSPARENT;
    }
    let (wa, wb) = (pa / sum, pb / sum);
    let alpha_mult = (sum / 100.0).min(1.0);
    let [ar, ag, ab, fa] = css_unmultiply(a);
    let [br, bg, bb, fb] = css_unmultiply(b);
    let out_a = fa * wa + fb * wb;
    if out_a <= f32::EPSILON {
        return Color32::TRANSPARENT;
    }
    let ch = |x: f32, y: f32| -> f32 { ((x * fa * wa + y * fb * wb) / out_a).round() };
    css_rgba(ch(ar, br), ch(ag, bg), ch(ab, bb), out_a * alpha_mult)
}

/// `color-mix(in srgb, a t, b)`，`t` 取 0.0..=1.0。
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    color_mix(a, t * 100.0, b, None)
}

/// `color-mix(in srgb, c a, transparent)`：保留色相，只把不透明度乘以 `a`。
pub fn alpha(c: Color32, a: f32) -> Color32 {
    color_mix(c, a * 100.0, Color32::TRANSPARENT, None)
}

/// 元素级 `opacity`（例如标题默认 0.5、悬停 1.0）。
pub fn opacity(c: Color32, o: f32) -> Color32 {
    let f = if o.is_finite() {
        o.clamp(0.0, 1.0)
    } else {
        1.0
    };
    c.gamma_multiply(f)
}

// ═════════════════════════════════════════════════════════════════════════════
// 字体：所有数字走等宽字体，保证列内逐位对齐（等价于 `font-variant-numeric: tabular-nums`）
// ═════════════════════════════════════════════════════════════════════════════

/// 正文无衬线字体。
pub fn sans(size: f32) -> FontId {
    FontId::proportional(size)
}

/// 数字专用等宽字体：内置 Hack 字形保证 0-9 等宽，中文自动回退到系统 CJK 字体。
pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

// ═════════════════════════════════════════════════════════════════════════════
// 控件视觉：在 Onyx 容器内部局部覆盖 egui Visuals（不改全局主题）
// ═════════════════════════════════════════════════════════════════════════════

/// 把 Onyx Token 写进某个 `Ui` 的局部样式（输入框、滚动条、选区、光标都改用 Onyx 色）。
pub fn apply_onyx_style(style: &mut Style, t: &OnyxTokens) {
    let v = &mut style.visuals;
    v.dark_mode = t.dark;
    v.override_text_color = Some(t.foreground);
    v.panel_fill = t.card;
    v.window_fill = t.card;
    v.extreme_bg_color = t.card;
    v.faint_bg_color = mix(t.secondary, t.card, 0.3);
    v.code_bg_color = t.background;
    v.hyperlink_color = t.primary;
    v.warn_fg_color = t.warning;
    v.error_fg_color = t.error;
    v.selection.bg_fill = alpha(t.primary, 0.34);
    v.selection.stroke = Stroke::new(1.0_f32, t.primary);
    v.text_cursor.stroke = Stroke::new(1.5_f32, t.primary);
    v.window_stroke = Stroke::new(1.0_f32, t.border);

    let cr = CornerRadius::same(8);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = t.card;
    w.noninteractive.weak_bg_fill = t.card;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, t.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, t.secondary_foreground);
    w.noninteractive.corner_radius = cr;

    w.inactive.bg_fill = t.secondary;
    w.inactive.weak_bg_fill = t.card;
    w.inactive.bg_stroke = Stroke::new(1.0_f32, t.border);
    w.inactive.fg_stroke = Stroke::new(1.0_f32, t.foreground);
    w.inactive.corner_radius = cr;
    w.inactive.expansion = 0.0;

    w.hovered.bg_fill = t.secondary;
    w.hovered.weak_bg_fill = t.secondary;
    w.hovered.bg_stroke = Stroke::new(1.0_f32, t.field_hover_border());
    w.hovered.fg_stroke = Stroke::new(1.0_f32, t.foreground);
    w.hovered.corner_radius = cr;
    w.hovered.expansion = 0.0;

    w.active.bg_fill = t.secondary_hover();
    w.active.weak_bg_fill = t.secondary_hover();
    w.active.bg_stroke = Stroke::new(1.0_f32, t.primary);
    w.active.fg_stroke = Stroke::new(1.0_f32, t.foreground);
    w.active.corner_radius = cr;
    w.active.expansion = 0.0;

    w.open.bg_fill = t.secondary;
    w.open.weak_bg_fill = t.secondary;
    w.open.bg_stroke = Stroke::new(1.0_f32, t.field_hover_border());
    w.open.fg_stroke = Stroke::new(1.0_f32, t.foreground);
    w.open.corner_radius = cr;
}

// ═════════════════════════════════════════════════════════════════════════════
// 斜向线性渐变圆角矩形（KPI 卡 `linear-gradient(155deg, glaze, card 70%)`）
// ═════════════════════════════════════════════════════════════════════════════

/// 绘制带 CSS 角度线性渐变的圆角矩形：`angle_deg` 与 CSS 一致（0 朝上、90 朝右、180 朝下），
/// 颜色从 `c0`（起点）过渡到 `c1`，到 `end_stop`（0..=1）后保持 `c1`。
pub fn paint_linear_gradient_rect(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    angle_deg: f32,
    c0: Color32,
    c1: Color32,
    end_stop: f32,
) {
    if rect.width() < 1.0 || rect.height() < 1.0 {
        return;
    }
    let a = angle_deg.to_radians();
    let dir = vec2(a.sin(), -a.cos());
    let len = (rect.width() * a.sin()).abs() + (rect.height() * a.cos()).abs();
    let start = rect.center() - dir * (len * 0.5);
    let stop = end_stop.clamp(0.01, 1.0);
    let color_at = |p: Pos2| -> Color32 {
        let t = ((p - start).dot(dir) / len.max(1.0)).clamp(0.0, 1.0);
        mix(c1, c0, (t / stop).min(1.0))
    };

    let r = radius
        .min(rect.width() * 0.5)
        .min(rect.height() * 0.5)
        .max(0.0);
    let outline = rounded_rect_points(rect, r, 6);
    let mut mesh = Mesh::default();
    let c = rect.center();
    mesh.vertices.push(Vertex {
        pos: c,
        uv: WHITE_UV,
        color: color_at(c),
    });
    for p in &outline {
        mesh.vertices.push(Vertex {
            pos: *p,
            uv: WHITE_UV,
            color: color_at(*p),
        });
    }
    let n = outline.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    painter.add(Shape::mesh(mesh));
}

/// 圆角矩形的顺时针外轮廓点（每个圆角 `segs` 段）。
pub fn rounded_rect_points(rect: Rect, r: f32, segs: usize) -> Vec<Pos2> {
    let segs = segs.max(1);
    let corners = [
        (pos2(rect.right() - r, rect.top() + r), -PI * 0.5),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (pos2(rect.left() + r, rect.bottom() - r), PI * 0.5),
        (pos2(rect.left() + r, rect.top() + r), PI),
    ];
    let mut pts = Vec::with_capacity(4 * (segs + 1));
    for (c, a0) in corners {
        for s in 0..=segs {
            let a = a0 + (s as f32 / segs as f32) * PI * 0.5;
            pts.push(pos2(c.x + a.cos() * r, c.y + a.sin() * r));
        }
    }
    pts
}

// ═════════════════════════════════════════════════════════════════════════════
// 线性矢量图标（按 24×24 viewBox 坐标描线，与设计稿内联 SVG 同形）
// ═════════════════════════════════════════════════════════════════════════════

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnyxIcon {
    /// 图钉（固定概览面板）
    Pin,
    /// 竖排三点（更多）
    More,
    ChevronRight,
    ChevronDown,
    ChevronLeft,
    /// Powertools 品牌：三轨滑杆
    Sliders,
    /// 刷新
    Refresh,
    /// 弹出完整页（系统浏览器）
    External,
    /// 应用内铺满窗口
    Maximize,
    /// 还原窗口
    Restore,
    Close,
    Search,
    /// KPI 请求次数：双向箭头
    Requests,
    /// KPI 累计 Token：叠层
    Tokens,
    /// KPI 费用：票据
    Receipt,
    /// 请求事件：脉冲折线
    Activity,
    Check,
    Plus,
    Trash,
    /// 设置：八齿齿轮 + 中心圆（与网页侧栏「设置」导航行同形）
    Gear,
}

/// 按 24×24 viewBox 绘制图标。`stroke_vb` 是 viewBox 单位的线宽（设计稿 1.5~2.0），
/// `rotation_deg` 绕图标中心顺时针旋转（图钉未固定时 35°），`filled` 只对图钉生效。
pub fn paint_onyx_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    icon: OnyxIcon,
    color: Color32,
    stroke_vb: f32,
    rotation_deg: f32,
    filled: bool,
) {
    let s = size / 24.0;
    let (sin, cos) = rotation_deg.to_radians().sin_cos();
    let map = |x: f32, y: f32| -> Pos2 {
        let dx = (x - 12.0) * s;
        let dy = (y - 12.0) * s;
        pos2(
            center.x + dx * cos - dy * sin,
            center.y + dx * sin + dy * cos,
        )
    };
    let stroke = Stroke::new((stroke_vb * s).max(0.9), color);
    let line = |pts: &[(f32, f32)]| {
        let v: Vec<Pos2> = pts.iter().map(|&(x, y)| map(x, y)).collect();
        painter.add(Shape::line(v, stroke));
    };
    let closed = |pts: &[(f32, f32)]| {
        let v: Vec<Pos2> = pts.iter().map(|&(x, y)| map(x, y)).collect();
        painter.add(Shape::closed_line(v, stroke));
    };
    let arc = |cx: f32, cy: f32, r: f32, a0: f32, a1: f32, segs: usize| -> Vec<(f32, f32)> {
        (0..=segs)
            .map(|i| {
                let a = a0 + (a1 - a0) * (i as f32 / segs as f32);
                (cx + a.cos() * r, cy + a.sin() * r)
            })
            .collect()
    };

    match icon {
        OnyxIcon::Pin => {
            if filled {
                // 固定态 `fill: currentColor`：按凸块拆分填充（帽 + 杆 + 底座）
                let fill = |pts: &[(f32, f32)]| {
                    let v: Vec<Pos2> = pts.iter().map(|&(x, y)| map(x, y)).collect();
                    painter.add(Shape::convex_polygon(v, color, Stroke::NONE));
                };
                let mut head = arc(16.0, 4.0, 2.0, -PI * 0.5, PI * 0.5, 4);
                head.extend(arc(8.0, 4.0, 2.0, PI * 0.5, PI * 1.5, 4));
                fill(&head);
                fill(&[(9.0, 5.8), (15.0, 5.8), (15.0, 11.0), (9.0, 11.0)]);
                fill(&[
                    (9.0, 10.76),
                    (15.0, 10.76),
                    (19.0, 15.24),
                    (19.0, 16.0),
                    (18.0, 17.0),
                    (6.0, 17.0),
                    (5.0, 16.0),
                    (5.0, 15.24),
                ]);
                line(&[(12.0, 17.0), (12.0, 22.0)]);
            } else {
                let mut outline: Vec<(f32, f32)> = vec![
                    (9.0, 7.0),
                    (9.0, 10.76),
                    (8.75, 11.6),
                    (7.89, 12.55),
                    (6.11, 13.45),
                    (5.3, 14.2),
                    (5.0, 15.24),
                    (5.0, 16.0),
                    (5.3, 16.7),
                    (6.0, 17.0),
                    (18.0, 17.0),
                    (18.7, 16.7),
                    (19.0, 16.0),
                    (19.0, 15.24),
                    (18.7, 14.2),
                    (17.89, 13.45),
                    (16.11, 12.55),
                    (15.25, 11.6),
                    (15.0, 10.76),
                    (15.0, 7.0),
                    (15.3, 6.3),
                ];
                outline.extend(arc(16.0, 4.0, 2.0, PI * 0.5, -PI * 0.5, 6));
                outline.extend(arc(8.0, 4.0, 2.0, -PI * 0.5, -PI * 1.5, 6));
                outline.push((8.7, 6.3));
                closed(&outline);
                line(&[(12.0, 17.0), (12.0, 22.0)]);
            }
        }
        OnyxIcon::More => {
            for y in [5.0, 12.0, 19.0] {
                painter.circle_filled(map(12.0, y), (1.6 * s).max(0.9), color);
            }
        }
        OnyxIcon::ChevronRight => line(&[(9.0, 6.0), (15.0, 12.0), (9.0, 18.0)]),
        OnyxIcon::ChevronDown => line(&[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)]),
        OnyxIcon::ChevronLeft => line(&[(15.0, 6.0), (9.0, 12.0), (15.0, 18.0)]),
        OnyxIcon::Sliders => {
            for seg in [
                [(4.0, 21.0), (4.0, 14.0)],
                [(4.0, 10.0), (4.0, 3.0)],
                [(12.0, 21.0), (12.0, 12.0)],
                [(12.0, 8.0), (12.0, 3.0)],
                [(20.0, 21.0), (20.0, 16.0)],
                [(20.0, 12.0), (20.0, 3.0)],
                [(2.0, 14.0), (6.0, 14.0)],
                [(10.0, 8.0), (14.0, 8.0)],
                [(18.0, 16.0), (22.0, 16.0)],
            ] {
                line(&seg);
            }
        }
        OnyxIcon::Refresh => {
            line(&arc(12.0, 12.0, 9.0, 0.0, TAU * 0.875, 28));
            line(&[(21.0, 3.0), (21.0, 9.0), (15.0, 9.0)]);
        }
        OnyxIcon::External => {
            let mut body = vec![(18.0, 13.0)];
            body.extend(arc(16.0, 19.0, 2.0, 0.0, PI * 0.5, 4));
            body.extend(arc(5.0, 19.0, 2.0, PI * 0.5, PI, 4));
            body.extend(arc(5.0, 8.0, 2.0, PI, PI * 1.5, 4));
            body.push((11.0, 6.0));
            line(&body);
            line(&[(15.0, 3.0), (21.0, 3.0), (21.0, 9.0)]);
            line(&[(10.0, 14.0), (21.0, 3.0)]);
        }
        OnyxIcon::Maximize => {
            line(&[(15.0, 3.0), (21.0, 3.0), (21.0, 9.0)]);
            line(&[(9.0, 21.0), (3.0, 21.0), (3.0, 15.0)]);
            line(&[(21.0, 3.0), (14.0, 10.0)]);
            line(&[(3.0, 21.0), (10.0, 14.0)]);
        }
        OnyxIcon::Restore => {
            line(&[(4.0, 14.0), (10.0, 14.0), (10.0, 20.0)]);
            line(&[(20.0, 10.0), (14.0, 10.0), (14.0, 4.0)]);
            line(&[(14.0, 10.0), (21.0, 3.0)]);
            line(&[(3.0, 21.0), (10.0, 14.0)]);
        }
        OnyxIcon::Close => {
            line(&[(18.0, 6.0), (6.0, 18.0)]);
            line(&[(6.0, 6.0), (18.0, 18.0)]);
        }
        OnyxIcon::Search => {
            closed(&arc(11.0, 11.0, 8.0, 0.0, TAU, 28));
            line(&[(21.0, 21.0), (16.65, 16.65)]);
        }
        OnyxIcon::Requests => {
            line(&[(17.0, 2.0), (21.0, 6.0), (17.0, 10.0)]);
            line(&[(3.0, 6.0), (21.0, 6.0)]);
            line(&[(7.0, 22.0), (3.0, 18.0), (7.0, 14.0)]);
            line(&[(21.0, 18.0), (3.0, 18.0)]);
        }
        OnyxIcon::Tokens => {
            closed(&[(12.0, 2.0), (2.0, 7.0), (12.0, 12.0), (22.0, 7.0)]);
            line(&[(2.0, 12.0), (12.0, 17.0), (22.0, 12.0)]);
            line(&[(2.0, 17.0), (12.0, 22.0), (22.0, 17.0)]);
        }
        OnyxIcon::Receipt => {
            closed(&[
                (4.0, 2.0),
                (4.0, 22.0),
                (6.0, 21.0),
                (8.0, 22.0),
                (10.0, 21.0),
                (12.0, 22.0),
                (14.0, 21.0),
                (16.0, 22.0),
                (18.0, 21.0),
                (20.0, 22.0),
                (20.0, 2.0),
                (18.0, 3.0),
                (16.0, 2.0),
                (14.0, 3.0),
                (12.0, 2.0),
                (10.0, 3.0),
                (8.0, 2.0),
                (6.0, 3.0),
            ]);
            line(&[(8.0, 7.0), (16.0, 7.0)]);
            line(&[(8.0, 11.0), (16.0, 11.0)]);
            line(&[(8.0, 15.0), (13.0, 15.0)]);
        }
        OnyxIcon::Activity => {
            line(&[
                (22.0, 12.0),
                (18.0, 12.0),
                (15.0, 21.0),
                (9.0, 3.0),
                (6.0, 12.0),
                (2.0, 12.0),
            ]);
        }
        OnyxIcon::Check => line(&[(20.0, 6.0), (9.0, 17.0), (4.0, 12.0)]),
        OnyxIcon::Plus => {
            line(&[(12.0, 5.0), (12.0, 19.0)]);
            line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        OnyxIcon::Trash => {
            line(&[(3.0, 6.0), (21.0, 6.0)]);
            line(&[
                (19.0, 6.0),
                (18.0, 20.0),
                (16.5, 21.5),
                (7.5, 21.5),
                (6.0, 20.0),
                (5.0, 6.0),
            ]);
            line(&[(9.0, 6.0), (9.0, 3.5), (15.0, 3.5), (15.0, 6.0)]);
        }
        OnyxIcon::Gear => {
            // 8 个齿：齿顶半径 10、齿根半径 7.4；齿顶与齿根各占一段角度，围成一条闭合折线
            let mut rim = Vec::with_capacity(8 * 4);
            for k in 0..8 {
                let a = k as f32 * TAU / 8.0;
                for (da, r) in [(-0.36, 7.4), (-0.17, 10.0), (0.17, 10.0), (0.36, 7.4)] {
                    let ang = a + da;
                    rim.push((12.0 + ang.cos() * r, 12.0 + ang.sin() * r));
                }
            }
            closed(&rim);
            closed(&arc(12.0, 12.0, 3.0, 0.0, TAU, 20));
        }
    }
}
