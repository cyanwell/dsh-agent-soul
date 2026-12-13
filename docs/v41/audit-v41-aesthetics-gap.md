# AgentSoul v4.1 前端视觉美学差距审计与落地清单

> **审计角色**：前端视觉美学与设计规范首席验收审计官（只读调查，零业务源码改动）
> **审计基线**：
> - `02-visual-design-playbook-v4`（`SKILL.md`、`pitfalls.md` `G-016`–`G-066`、`references/design-pillars.md`）
> - `styles/liquid-glass-client.md`（`ST-LG-1`–`5`、`LG-001`–`005`）
> - `styles/p3r.md`（`ST-P3R-1`–`7`、`P3R-001`–`006`）
> - `references/arknights-ui-spec.md`（工业信息层级、排字比例、留白节奏、数据可读性）
> - 《AgentSoul 主题包一键导入导出与前端设计规范 v1.0》
> - 《AgentSoul v3.0.1 HORIZON × P3R 液璃典藏皮肤包》与《潮汐来信 R2》资产合规核查
>
> **审计范围**：
> - Rust 原生桌面端：`native/agent-soul-desktop/`
> - Core Web 面板：`src/web/`、`themes/`
> - 官方站点：`agentsoul-website/`

---

## 执行摘要（Executive Summary）

本次全栈只读审计对照设计圣经与真实源码逐项取证，得出四条核心结论：

1. **桌面端底层基础设施完备，但多项 `LG-001`–`LG-005` 已知反模式在当前主干代码仍为现行状态**：
   - `SdfSurfaceStyle::from_theme` 默认对所有内层 `block_card` / `themed_glass_card` 开启 `L1StageBackdrop` 二次折射，且折射强度高达 `0.30–0.56`（远超规范上限 `<= 0.06` 5–9 倍）；
   - `WorkspaceTab::accent()` 与 `settings_panel.rs` 仍将对话/设置页强调色硬绑定为 `semantic_info` 系统蓝，洗掉全部角色主题色；`09 GLM` 与 `02 DeepSeek` 严重撞青；
   - `main.rs` 诊断弹窗绕过 `tp.use_chamfer` 按 `ThemeId::P3rReload` 硬编码切角，与圆角剧场框混搭；
   - `plugins_panel.rs` 仍存在 `ui.columns(pair.len(), ...)` 末行拉宽 2 倍及“土星环 + 双圆圈”简笔画拓扑图；`render_kpi_glass_tile` 未设 `min_width` 致 4 列 KPI 缩成孤岛；
   - `ui_assets.rs` 纹理 LRU 缓存上限仍停留在 `128 MiB`（未升至 `384 MiB`），左侧安全区仅扣 `38px`（低于 `>= 64px`）。
2. **官网 v4.1 信息架构扎实、数据诚信度高，但视觉纯度与资产品质存在重大短板**：
   - `agentsoul-website/assets/souls/` 中已完整存放全部 **18 张超清 P3R 双画风壁纸**（约 16 MB）与透明液璃星鲸图标 `agentsoul-prism-256.png`，但**官网对 18 张壁纸的引用率为 0%**；顶栏 Brand Logo 仍用 Unicode 字符 `✦` 充数，首页 Hero 仍用纯 CSS 椭圆 + `AS` 旋转方块；
   - `benchmarks.html` 引用的 `css/benchmarks-v3.css` 在 `agentsoul-website/css/` 中**缺失（404 断链）**，导致评测页样式退化；
   - 全站 CSS 充斥 `9px` / `10px` / `11px` 超小字号（违反 `12px` 硬下限），搜索输入框 `outline: 0` 无 `:focus-within` 替代（违反 `G-034`），`theme-engine.js` 的 `readableColor()` 会将低对比主题强调色暴力洗成纯白 `#FFFFFF` 或纯黑 `#000000`。
3. **Core Web 面板存在双层模糊、主题库漂移与焦点缺失**：
   - `src/web/themes/` 仅含 8 套旧主题，与仓库根目录 `themes/` 的 20 套主题严重脱节；
   - `src/web/shared/components.css` 使 `.as-card` / `.as-drawer` / `.as-modal` / `.as-modal-backdrop` 全员开启 `backdrop-filter`，嵌套触发双层模糊糊字，输入聚焦光环硬编码系统蓝 `rgba(118, 169, 250, 0.18)`。
4. **资产合规界线清晰，一红一绿**：
   - **绿灯可安全合入**：`agentsoul-prism-256.png` / `agentsoul-prism.ico`（已在桌面端与官网 `logo-whale.png` 同哈希落地，仅需补齐各页 favicon 与顶栏 Brand 使用）、18 张 3K/4K JPG P3R 双画风壁纸（MIT 社区贡献/自绘，体积紧凑、零隐私）、液璃光学曲线与去重色板。
   - **红灯严格隔离**：《潮汐来信》附带的商业字库 `Aa 不凡星爵`（`5d26daa43b46a1562827428.ttf`）原件明确声明「**禁止商用、禁止随软件分发、禁止公开上传**」，绝对禁止进入任何 Git 仓库、安装包或官网 CDN，仅保留环境变量/本地路径外部可选加载钩子。

---

## 一、设计圣经核心原则对照表

> 状态口径：`已落实` = 源码实测完全达标；`部分落实` = 已有框架或仅局部达标，存在遗漏/回退；`仍缺失` = 源码证实未实现或处于反模式状态。

### 1.1 液璃原生客户端规范对照（`styles/liquid-glass-client.md`）

| 规范编号 | 核心要求 | 当前状态 | 精确代码证据与差距说明 |
| :--- | :--- | :---: | :--- |
| **ST-LG-1** | 背景人物脸部无水波纹或横向畸变；仅外层主舱开模糊且折射 `<= 0.06` | **仍缺失** | `native/agent-soul-desktop/src/main.rs:6715` 灵动岛 `refraction_strength = 0.56`；`main.rs:7899` 工作舱 `0.52`；`main.rs:10488` 弹窗 `0.36/0.22`；`theme.rs:1172,1226,1270,1280` 折射 `0.30–0.56`（超上限 5–9 倍）；且 `soul_gfx/mod.rs:234-239` 默认给所有内层 `block_card` 开启二次 `L1StageBackdrop` 折射。 |
| **ST-LG-2 / LG-001** | 形状语法单一来源（读取 `tp.use_chamfer`），无按 `ThemeId` 硬编码切角，无残留旧装饰 | **部分落实** | 多数基础控件已读 `tp.use_chamfer`，但 `main.rs:10520-10526` 诊断弹窗按 `ThemeId::P3rReload` 硬编码 `ClipShape::Chamfer45`；`theme.rs:1274-1277` `P3rReload` 仍为 `use_chamfer: true, card_radius: 0.0`，却嵌套在 `main.rs:12131` 硬编码 `CornerRadius::same(14)` 的圆角剧场框中；`soul_gfx/stage_widgets.rs:594-631` 仍在卡片右上角绘制青红双斜切装饰；官网 `soulnative-themes.css:121` 仅对 `p3r-reload` 单主题切角而按钮保持 `999px` 胶囊。 |
| **ST-LG-3 / LG-002** | 导航选中态为“无框轻底雾 + 底部 2px 光刃”，禁外轨套描边胶囊“框中框” | **仍缺失** | `main.rs:12155-12186`（及 `11063-11095`、`12455-12525`、`12812-12840`）先绘 `paint_pill_tray_into_slot` 玻璃外轨，内套 `nav_pill_button` 描边胶囊；官网 `site-v41.css:12-13` 导航当前态仅靠轻微提亮字色，缺底部 2px 光刃与轻底雾。 |
| **ST-LG-4 / LG-005(色板)** | 强调色 100% 来自当前角色主题，零系统蓝混入；九角色不撞色；统一旗舰正式名 | **仍缺失** | `main.rs:297,306`（`Chat`/`Settings => semantic_info`）与 `settings_panel.rs:178,184`（`ModelAndCore`/`DeveloperEcosystem => semantic_info`）硬编码系统蓝；`theme.rs:1910`（`02 DeepSeek` `#38DCFF`）与 `theme.rs:1928`（`09 GLM` `#49E6FF`）撞青；`theme.rs:1887-1920` 仍使用 `"哈基米"/"鲸禾"/"白龙前辈"/"Z狐娘"` 等旧昵称，且 `03` 英文仍写 `"GPT"` 而非 `"ChatGPT"`。 |
| **ST-LG-5 / LG-002(内层)** | 内层业务卡关闭二次折射，用磨砂浮雕面（暗色 alpha `>= 196`、亮色 `>= 228`），可读性 ~10:1 | **部分落实** | `theme.rs` 中 `bg_glass_strong` 的 alpha 在暗色多为 `206–228`、亮色 `232`，接近目标；但 `ui_kit.rs:696` `block_card` 直接调用 `SdfSurfaceStyle::from_theme` 继承了 `BlurSourceLayer::L1StageBackdrop` 与高折射率，导致复杂壁纸（尤其发丝/亮部）上仍产生水波纹糊字；Core Web `components.css:394,1012,1050` 同样存在双层 `backdrop-filter`。 |
| **LG-003** | 边缘悬浮条统一扣除 `left_safe >= 64px`；工作页默认对称居中 + 居中/全宽切换 | **部分落实** | 已有 `theater_centered` 对称悬空剧场与切换机制（`main.rs:12106-12142`）；但 `main.rs:12121` 左侧安全净空仅扣除 `38.0px`（远低于 `>= 64px`），且只在 `cur_theme == ThemeId::P3rReload && width > 640.0` 时生效。 |
| **LG-004** | 栅格固定列数、KPI 撑满列宽、末行不拉宽、10+ 供应商收成 30px 胶囊带、无土星环简笔画拓扑 | **仍缺失** | `panels/mod.rs:3611-3633` `render_kpi_glass_tile` 未调 `ui.set_min_width(ui.available_width())`（对比 `render_mini_stat:3641`），4 列 KPI 缩成孤岛；`panels/plugins_panel.rs:301` `ui.columns(pair.len(), ...)` 与 `L1610` 末行按实际元素数开列致单卡拉宽 2 倍；`settings_panel.rs:4414-4422` 供应商仍为 `72px` 高大框卡片墙；`panels/plugins_panel.rs:1814-1860` 拓扑图仍绘制 3 圈 `ellipse_pts`（土星环）+ 2 个 `circle_stroke(48.0)`。 |
| **LG-005(性能)** | 3K 高质量 JPG 壁纸 + GPU 上传边长 1920px + 384 MiB LRU + 旧图垫底淡入 + 实盘扫描兜底 | **部分落实** | 已有 `P3rWallpaperCatalog::discover()` 多级路径扫描与 240ms `ThemeCrossfadeState`（`ui_assets.rs:2610-2645`、`main.rs:1994`）；但 `ui_assets.rs:30` `DEFAULT_TEXTURE_LRU_BUDGET_BYTES` 仍为 **`128 * 1024 * 1024`**（仅 128 MiB），且 `themes/p3r-reload/manifest.json:108-112` 外链壁纸包仍指向 79 MB 无损 4K PNG 包而非 3K JPG 轻量包。 |

### 1.2 Persona 3 Reload 风格包对照（`styles/p3r.md`）

| 规范编号 | 核心要求 | 当前状态 | 精确代码证据与差距说明 |
| :--- | :--- | :---: | :--- |
| **ST-P3R-1 ~ 6 / P3R-001 ~ 005** | 无线丝网印正负形溶底（画风一）与 25° 透视真 XOR 蒙版圆（画风二）角色资产保真 | **已落实（资产侧） / 仍缺失（接入侧）** | 皮肤包与 `agentsoul-website/assets/souls/` 中已存全套 9 角色 × 2 画风（`*_s1.jpg` / `*_s2.jpg`）共 18 张高纯度原画，命名清晰、无毛边；但**官网零引用**，桌面端源码仓库未内置轻量化预览图，仅靠外部目录发现。 |
| **ST-P3R-7 / P3R-006** | 二级页延续主视觉舞台、`-11°` 功能翼/双刃暗幕转场、三态视图切换（双分屏/专注/纯赏） | **部分落实** | 桌面端已落地纯赏壁纸态（`wallpaper_zen`）与对称剧场开关；但官网 `soulnative-themes.css:118-121` 仅靠 `clip-path` 切角贴在卡片上，`motion-v41.css:15-16` 的 `.p3r-transition-enter` 为水平矩形扫入（非 `-11°` 双刃暗幕），且切到 9 个 P3R 角色主题时主舞台依然停留在静态深蓝黑洞底，完全丢失 P3R 角色视觉灵魂（命中 `G-015` / `P3R-006`）。 |

### 1.3 鹰角工业 UI 规范对照（`references/arknights-ui-spec.md`）

| 维度 | 核心要求 | 当前状态 | 精确代码证据与差距说明 |
| :--- | :--- | :---: | :--- |
| **信息层级与净底留白** | 留白 `>= 25%`；L1 发丝线仅在边缘，L2 共享 1px 边，L3 正文净底无扫描线，L4 等宽遥测 | **部分落实** | 官网 `benchmarks.html` / `docs.html` 信息分层和留白节奏整体清晰，无游戏黑话、无假雷达；但 Core Web `src/web/shared/theme-surfaces.css:93-100` 在 `chamfer` 模式下叠加了 `repeating-linear-gradient` 扫描线（明确违背禁扫描线原则）；`docs.html` 章节编号 `01..08` 后又折返 `05` / `06`（`docs.html:154,163`）。 |
| **排字角色与字号比例** | 展示字 / 中文标题 / 正文（`>= 14px`, 行高 `1.5–1.8`）/ 等宽数值（`tabular-nums`）；最小字号硬下限 `12px` | **仍缺失** | 官网 `docs-v41.css`、`home-v41.css`、`developers-v41.css`、`plugins-v41.css` 存在大量 `9px` / `10px` / `11px` 文字（如 `.breathing-map span` `9px`、`.audit-badge` `9px`、表格表头与卡片副文 `10px`）；`home-v41.css:50` `.summary-value` 等数值区缺 `font-variant-numeric: tabular-nums`；桌面端 `panels/mod.rs:3627,3629`、`settings_panel.rs:6286` 等处广泛使用 `11.0px`；Core Web `components.css` / `overview-sidebar.css` 大量 `11px`/`11.5px`。 |
| **色彩预算与语义克制** | 功能色 `<= 5%`；黄色/高亮色只给当前唯一主行动；暗/日双主题独立配板 | **已落实（桌面）/ 部分落实（官网）** | 桌面端 11 套原生主题具备独立暗/亮配板与 WCAG 对比注释；官网 `theme-engine.js` 虽有双极性映射，但 `L65-73` 的 `readableColor()` 在验证失败时会直接把主题强调色硬退回 `#FFFFFF` 或 `#000000`，破坏品牌色相纯度。 |
| **交互几何与动效时序** | 微交互 `120–220ms cubic-bezier(0.2, 0.9, 0.2, 1)`；静息停止重绘；`Esc` 退弹窗并还焦 | **部分落实** | 官网 `theme-engine.js:358-366` 主题弹窗支持 `Esc` 关闭与 `returnFocus` 还焦，`motion-stage.js` 具 `IntersectionObserver` 可见性停帧与低帧率降级；但 `motion-v41.css:6` 卡片悬停动效 `480ms` 偏慢，且带过冲弹跳（`cubic-bezier(.2,.85,.24,1.18)`），微交互响应偏软。 |

### 1.4 通用踩坑账本对照（`pitfalls.md` `G-016` ~ `G-040` 核心项）

| 规则编号 | 通用反模式要求 | 当前状态 | 精确现状与缺口 |
| :--- | :--- | :---: | :--- |
| **G-016 / G-017 / G-020 / G-022** | 禁旧图硬染冒充新风、细节密度一致、不改角色身份、群像不克隆姿势 | **已落实（资产库）** | 18 张 P3R 双画风壁纸与 9 角色设定图已按统一工艺与差异化姿态完成，合规可用。 |
| **G-023** | 二级页不丢主视觉退化成后台表；转场禁廉价单色闪屏 | **部分落实** | 官网二三级页（文档/开发者/插件）共享导航与主题色，但无标志性光学层次区分；P3R 主题进入内页后仅剩硬切角，缺失舞台承接。 |
| **G-025** | 改视觉体系必须覆盖全链路，形状语法单一来源 | **仍缺失** | 桌面端 `main.rs:10520` 硬编码切角；官网 `benchmarks/docs/developers/plugins.html` 全漏 `<link rel="icon">`；`src/web/themes/` 与根目录 `themes/` 差 12 套主题。 |
| **G-026** | 重材质只允许一层；导航不画框中框 | **仍缺失** | 桌面端外舱 + 内层 `block_card` 双层 L1 折射，子导航 `paint_pill_tray_into_slot` + `nav_pill_button` 框中框；Core Web `.as-drawer`/`.as-modal` 内嵌 `.as-card` 双层 `backdrop-filter`。 |
| **G-027** | 常驻悬浮条划死安全区；不为露画制造大空洞 | **部分落实** | 桌面端对称居中模式已避免“右推空墙”，但左侧安全区仅 `38px`（应 `>= 64px`）。 |
| **G-028** | 栅格纪律：无孤岛 KPI、不拉宽末行、无简笔画图表 | **仍缺失** | `panels/mod.rs:3611` KPI 无 `min_width`；`plugins_panel.rs:301` 末行拉宽 2 倍；`plugins_panel.rs:1814` 土星环拓扑图；`settings_panel.rs:4414` 72px 供应商大框墙。 |
| **G-029 / G-033** | 资产可发现、色板独立不混系统蓝、切换不黑闪、状态不只靠颜色 | **部分落实** | 桌面端多处 `semantic_info` 洗蓝 + `09 GLM` 撞青 + `128 MiB` LRU；官网 `site-nav a[aria-current="page"]` 仅靠字色变化区分状态（无形状/光刃/加粗辅助）。 |
| **G-030** | 图标精提明暗双底验收；对外包零隐私残留 | **已落实（桌面）/ 部分落实（官网）** | `agentsoul-prism.ico` 与 `agentsoul-prism-256.png` 已嵌入桌面端 `build.rs` 与 `config.rs:595`；但官网仅首页/演进/体验页设了 favicon，且顶栏 Brand 未用星鲸图标。 |
| **G-034** | 键盘焦点必须可见，禁 `outline: none/0` 无替代 | **仍缺失** | 官网 `docs-v41.css:5`（`.docs-search input { outline: 0; }`）与 `plugins-v41.css:5`（`.catalog-search input { outline: 0; }`）均未给父容器加 `:focus-within` 焦点环；Core Web `overview-sidebar.css:89,106,113,126` 多处 `outline: none` 且无高对比焦点环替代。 |
| **G-035** | 界面小图标必须同一套规则（线宽 `<= 2` 种，禁混拼） | **部分落实** | 桌面端有统一矢量 `IconKind`；但官网全站混用原始 Unicode 符号（`✦`、`⌂`、`↗`、`◎`、`⌕`、`◌`、`Ⅱ`、`◈`、`♢`、`✧`），在不同系统字体下线宽、视觉重心和字形极不统一。 |
| **G-036 / G-040** | 图上叠字必须托底并按最终合成像素算对比度 | **部分落实** | 官网 `.void-stage .stage-copy` 仅靠 `text-shadow` 垫在黑洞上；桌面端 `block_card` 在复杂亮色壁纸上因开二次折射易造成文字对比度波动。 |
| **G-037 / G-038 / G-039** | 混合模式同上下文、媒体查询不把 `z-index` 改 `static`、固定行高不溢字 | **已落实（静态检查）** | 官网与 Core Web 媒体查询未发现 `z-index` 改 `position: static` 反模式；但 `home-v41.css:51` / `docs-v41.css:50` / `plugins-v41.css:17` 使用 `min-height`（较好），Core Web `overview-sidebar.css:231` 存在固定 `height: 21px` 药丸需防字体放大溢字。 |

---

## 二、官网设计与动效深度审查清单（Top 10 具体改造点）

针对 `agentsoul-website/` 的首页（`index.html`）、评测页（`benchmarks.html`）、文档页（`docs.html`）、开发者页（`developers.html`）、插件页（`plugins.html`）及公共 Chrome/动效层，按优先级排出最值得提纯的 **Top 10 改造项**：

| 优先级 | 影响范围 | 精确代码位置 | 当前问题与美学症结 | 具体改造方案 |
| :---: | :--- | :--- | :--- | :--- |
| **P0-1** | 评测实验室样式断链 | `benchmarks.html:30` | `<link rel="stylesheet" href="css/benchmarks-v3.css">` 指向的文件在 `css/` 目录中**不存在**（现存文件为 `css/benchmarks.css`），导致评测页表格、雷达、帕累托前沿与卡片完全丧失专有排版样式。 | 核对历史提交恢复 `css/benchmarks-v3.css` 或将引用统一收口至重构后的 `css/benchmarks.css`，并在构建/CI 加入本地静态资源存在性校验（0 死链门禁）。 |
| **P0-2** | 官网 Brand 标识 & Favicon 全站缺失 | `js/site-chrome.js:21`<br>`benchmarks.html` / `docs.html` / `developers.html` / `plugins.html` `<head>` | 顶栏 Brand 用 Unicode `✦` 代替产品标识（违反 `design-pillars.md` 维度 5）；4 个核心二级页全部缺失 `<link rel="icon" href="assets/logo-whale.png">` 与 `<meta name="theme-color">`。 | 顶栏 `.site-brand-mark` 替换为已入库的透明液璃星鲸 `assets/logo-whale.png`（即 `agentsoul-prism-256.png`，28×28px 渲染，2× 清晰度），并在全部 HTML `<head>` 补齐 favicon 与动态 `theme-color`。 |
| **P0-3** | 18 张 4K P3R 壁纸 0% 利用 & 主题舞台假切换 | `index.html:107-121`<br>`js/motion-stage.js:116`<br>`css/soulnative-themes.css:84-101` | `assets/souls/` 躺着 16 MB 全套 18 张双画风神级原画却零引用；切换 9 大 P3R 角色主题时 `.void-stage` WebGL 停画但仍锁死深蓝黑洞背景，不换图也不换氛围。 | 升级 `#themes` 主题剧场为多态真舞台：`horizon-void` 走 WebGL2 黑洞；`horizon-porcelain` 走瓷白双棱镜；切到 9 大 P3R 角色主题时，直接加载对应 `assets/souls/<id>_s2.jpg`（总攻击）并支持一键切 `<id>_s1.jpg`（负空间立绘），配渐隐暗纱 Scrim（`G-036`）+ `-11°` 双刃切幕转场（`P3R-006`）。 |
| **P0-4** | 全站 9px/10px/11px 超小字泛滥 | `css/docs-v41.css`（17 处 `9–11px`）<br>`css/home-v41.css`（8 处 `10–11px`）<br>`css/developers-v41.css`（8 处 `10–11px`）<br>`css/plugins-v41.css`（9 处 `9–11px`）<br>`css/site-v41.css:26,42` | 违反 `12px` 硬下限与中文正文 `>= 14px` 规范（如 `.breathing-map span` 9px、`.audit-badge` 9px、表格表头/卡片副文 10px），高分屏下严重拉低可读性与高级感。 | 建立统一字阶令牌：`--text-xs: 12px`（硬下限，所有标签/徽章/时间/元数据 `>= 12px`）、`--text-sm: 13.5px`、`--text-body: 14.5px`（行高 `1.72`）；评测/统计数值全部补 `font-variant-numeric: tabular-nums`。 |
| **P0-5** | 首页 Hero 视觉退化为 CSS 简笔画 | `index.html:45-49`<br>`css/home-v41.css:8-16` | 右侧主视觉是 3 个 CSS 边框椭圆 + 旋转 45° 的 `AS` 方块 + 3 个文字胶囊，观感接近占位线框图（命中 `G-005` 反模式），与旗舰级客户端质感严重断层。 | 替换为高质感视觉主锚：以透明液璃星鲸 `agentsoul-prism-256.png` 为发光棱镜核心，或嵌入桌面端真实渲染窗口/高定剧场视觉卡片（暗色配深空折射、亮色配瓷白双棱镜），仅留克制微光轨。 |
| **P0-6** | 主题色引擎暴力洗白/洗黑强调色 | `js/theme-engine.js:65-73,144-156,240-244` | `readableColor()` 将不满足全部 12 个 surface 4.5:1 对比度的 `accent_primary` 直接退回 `#FFFFFF` 或 `#000000`，导致亮色/低对比主题的灵魂色相彻底丢失。 | 改用 HSL/OKLCH 亮度微调（仅在当前主画布/卡片表面上沿原色相调明度至 `>= 4.5:1`），绝不丢弃色相退回黑白；同时剥离 `surface_4`/半透明叠层误判。 |
| **P0-7** | 导航当前态缺失光学光刃 + Unicode 杂拼图标 | `css/site-v41.css:12-13`<br>`index.html:92-94`<br>`js/site-chrome.js:56,62` | 导航当前页仅文字变亮，缺“轻底雾 + 底部 2px 光刃”非颜色线索（`G-033`/`G-053`）；全站用 `⌂`/`↗`/`◎`/`⌕`/`◌`/`Ⅱ` 等跨系统字体渲染不一致的字符冒充图标（`G-035`）。 | 为 `.site-nav a[aria-current="page"]` 增加底部 `2px` 主题色光刃 + `8%` 轻底雾；将全站 8–10 个高频功能图标统一替换为同一线宽（`1.75px`、圆头端点）的内联 SVG 图标集。 |
| **P0-8** | 搜索框键盘焦点消失 & 切角/圆角混用 | `css/docs-v41.css:5`<br>`css/plugins-v41.css:5`<br>`css/soulnative-themes.css:121` | 两处搜索 `<input>` 均写了 `outline: 0` 而父盒未配 `:focus-within` 焦点环（直接违背 `G-034`）；`p3r-reload` 仅对 `.sn-card` 切角，按钮/输入框/其他 9 个 `p3r-*` 主题仍是全圆角（`G-025`）。 | 给 `.docs-search:focus-within`、`.catalog-search:focus-within` 补齐 `3px solid var(--as-theme-accent-primary)` 高对比焦点环；将官网形状语法统一绑定到 `[data-surface="chamfer"]` 单一属性开关，或全站统一液璃圆角语言。 |
| **P0-9** | 文档页章节编号错乱 + 信息检索弱 | `docs.html:154,163`<br>`docs.html:40` | 目录后半段从 `08 · INSTALL` 突然跳回 `05 · PRIVACY` 与 `06 · SOURCE`；顶部 TOC 锚点条仅收录 6 项，漏掉 `02A`、`03A`、`04A`、`06 SOULNATIVE`、`07 STUDIO`、`08 INSTALL` 等 6 个独立大节。 | 顺延修正编号为 `09 · PRIVACY & GOVERNANCE` 与 `10 · SOURCE & SPECIFICATIONS`，同步补齐 TOC 锚点与左侧/吸顶阅读进度索引，避免长百科迷航。 |
| **P0-10** | 卡片动效节奏偏软 + 移动端小屏防溢出收紧 | `css/motion-v41.css:6-8`<br>`css/site-v41.css:55-70`<br>`css/developers-v41.css:16-20` | 卡片悬停 `480ms` 过冲弹跳（`1.18`）偏飘，偏离工业微交互 `140–200ms cubic-bezier(0.2, 0.9, 0.2, 1)` 的利落手感；开发者页/插件页在空服务或断连时 `.feed-list`/`.message-list` 缺少骨架屏与独立诊断折叠（`G-063`）。 | 卡片 hover 收紧至 `180ms cubic-bezier(0.2, 0.9, 0.2, 1)`、`translateY(-2px)`；为开发者页/插件页动态区块补齐明确区分「加载中 / 服务未部署 / 空数据 / 失败可重试」四态卡片与轻量骨架占位。 |

---

## 三、桌面端与 Core Web 面板视觉打磨清单

### 3.1 Rust 原生桌面端（`native/agent-soul-desktop/src/`）

按“拉低高级感程度 × 影响面”排序，全部精确到文件与行号：

1. **【严重 · `LG-002` / `ST-LG-1` / `ST-LG-5`】全仓双层 L1 折射水波纹 & 折射强度超标 5–9 倍**
   - **代码位置**：
     - `native/agent-soul-desktop/src/soul_gfx/mod.rs:234-239`（`SdfSurfaceStyle::from_theme` 默认开启 `BlurSourceLayer::L1StageBackdrop` + `refraction_strength: tp.glass_refraction`）
     - `native/agent-soul-desktop/src/ui_kit.rs:696`（`block_card` 直接沿用上述样式）
     - `native/agent-soul-desktop/src/main.rs:6715`（顶栏灵动岛 `0.56`）、`main.rs:7899`（工作舱 `0.52`）、`main.rs:10488`（诊断弹窗 `0.36/0.22`）、`main.rs:10877`（`max(0.28)`）
     - `native/agent-soul-desktop/src/theme.rs:1172,1226,1270,1280`（主题 `glass_refraction` 为 `0.30–0.56`）
   - **修复动作**：将最外层主舱与灵动岛的 `refraction_strength` 统一压限至 `<= 0.06`；将 `block_card` / `themed_glass_card` 等所有**内层业务卡**的 `blur_layer` 设为 `BlurSourceLayer::None`、`refraction_strength = 0.0`，改为高对比磨砂浮雕面（暗色 alpha `>= 196`、亮色 `>= 228` + `1px` 细微发丝边）。

2. **【严重 · `LG-005` / `ST-LG-4`】硬编码 `semantic_info` 系统蓝洗色 + `09 GLM` 撞青 + 旧二游昵称**
   - **代码位置**：
     - `native/agent-soul-desktop/src/main.rs:294-308`（`WorkspaceTab::accent()` 中 `Chat`、`Settings` 返回 `semantic_info`，其余页面混用 `seal_red`/`semantic_ok`/`semantic_warn`）
     - `native/agent-soul-desktop/src/settings_panel.rs:178,184,3482,5484,5636,6388,7038,7766,8135-8425`（大量直调 `semantic_info` 作装饰/卡片强调色）
     - `native/agent-soul-desktop/src/panels/committee_panel.rs:59,717,783,789,912`
     - `native/agent-soul-desktop/src/theme.rs:1883-1932`（`02 DeepSeek` `#38DCFF` 与 `09 GLM` `#49E6FF` 撞青；`name_zh` 为 `"哈基米"/"鲸禾"/"白龙前辈"/"小C"/"海螺娘"/"Ani"/"Z狐娘"`，`03` 英文为 `"GPT"`）
   - **修复动作**：在 `P3rReload`（及角色主题激活时）让 `WorkspaceTab::accent()` 与子页签/设置卡的视觉强调色 100% 统一取自 `tp.accent_primary` / `tp.accent_secondary`，`semantic_info` 严格回归状态提示语义；为 `09 GLM` 赋予与 `02 DeepSeek` 明显拉开色相的独立主色（例如冷银靛/电玉翠，经 WCAG 复算）；对外显示名统一对齐旗舰模型正式名 `Gemini / DeepSeek / ChatGPT / Claude / Kimi / Qwen / MiniMax / Grok / GLM`。

3. **【严重 · `LG-002` / `ST-LG-3`】子导航“框中框”外轨套描边胶囊**
   - **代码位置**：
     - `native/agent-soul-desktop/src/main.rs:11063-11095`（插件中心子页签）、`12155-12186`（舞台子页签）、`12455-12525`（团队/记忆子页签）、`12812-12840`
     - `native/agent-soul-desktop/src/ui_kit.rs:3102-3121`（`nav_pill_button` 绘制带边框胶囊）
   - **修复动作**：拆除子导航内部胶囊外描边，统一复用顶栏 HORIZON 导航表达——“极轻底雾（无外描边）+ 底部内嵌 `2px` 主题色光刃 + 垂直留足呼吸距”，确保选中态永不撑破外轨。

4. **【严重 · `LG-001` / `ST-LG-2` / `G-025`】圆角剧场框内混入切角卡片与硬编码切角弹窗**
   - **代码位置**：
     - `native/agent-soul-desktop/src/main.rs:10520-10526`（诊断弹窗按 `ThemeId::P3rReload` 硬编码 `ClipShape::Chamfer45`）
     - `native/agent-soul-desktop/src/main.rs:12131`（剧场外框硬编码 `CornerRadius::same(14)`）
     - `native/agent-soul-desktop/src/theme.rs:1274-1277`（`P3rReload` `use_chamfer: true, card_radius: 0.0`）
     - `native/agent-soul-desktop/src/soul_gfx/stage_widgets.rs:594-631`（卡片右上角 `paint_p3r_tactical_slash_ornament` 青红双斜切微饰）
   - **修复动作**：全链路严格以单一 `tp.use_chamfer` 令牌为唯一真相源，移除 `main.rs:10520` 的 `ThemeId::P3rReload` 切角特判；若按 `liquid-glass-client.md` 走液璃全圆角旗舰体系，将 `P3rReload` 同步切为 `use_chamfer: false, card_radius: 16.0, floating_island_chrome: true` 并关闭 `P3rTacticalSlash` 右上角旧斜杠装饰，或确保剧场外框与所有二级弹窗同步读取同一开关。

5. **【高 · `LG-004` / `G-028`】孤岛 KPI、末行拉宽 2 倍、72px 供应商大框墙、土星环拓扑图**
   - **代码位置**：
     - `native/agent-soul-desktop/src/panels/mod.rs:3611-3633`（`render_kpi_glass_tile` 缺少 `ui.set_min_width(ui.available_width())`，影响 `team_panel.rs:212`、`plugins_panel.rs:186`、`cognitive_panel.rs:327`、`committee_panel.rs:232`、`dejavu_panel.rs:191` 五大面板）
     - `native/agent-soul-desktop/src/panels/plugins_panel.rs:300-301`（`for pair in pv.plugins.chunks(2) { ui.columns(pair.len(), ...)` 致奇数末行拉宽 2 倍）与 `L1608-1610`（MCP 服务器末行同病）
     - `native/agent-soul-desktop/src/settings_panel.rs:4414-4422`（`render_provider_card` 高 `72px` 堆砌 3 排大框墙）
     - `native/agent-soul-desktop/src/panels/plugins_panel.rs:1814-1885`（`paint_dualcore_topology_canvas` 画 3 圈 `ellipse_pts` 土星环 + 2 个 `circle_stroke(48.0)`）
   - **修复动作**：
     1. `render_kpi_glass_tile` 内补齐 `ui.set_min_width(ui.available_width())`，并将标题/副标题字号由 `11.0px` 提至 `12.0px`；
     2. `plugins_panel.rs:301` 与 `L1610` 固定传 `ui.columns(2, ...)`（或响应式固定 3 列），绝不传 `pair.len()`；
     3. 供应商选择器重构为约 `30px` 高紧凑胶囊流式带 + 同高 `+ 自定义` 按钮；
     4. `paint_dualcore_topology_canvas` 重构为“左右圆角磨砂节点卡 + 平行双轨光纤脉冲 + 居中状态徽章”。

6. **【高 · `LG-003` & `LG-005(缓存)`】左侧安全区不足 64px & 纹理 LRU 预算仅 128 MiB**
   - **代码位置**：
     - `native/agent-soul-desktop/src/main.rs:12121`（`base_content_rect.min.x += 38.0;`）
     - `native/agent-soul-desktop/src/ui_assets.rs:30`（`DEFAULT_TEXTURE_LRU_BUDGET_BYTES = 128 * 1024 * 1024;`）
   - **修复动作**：左侧常驻 01–09 色环显示时安全扣除提升至 `>= 64.0px`（按色环实际宽度 + 12px 呼吸距动态计算）；将默认纹理 LRU 上限提升至 `384 * 1024 * 1024`（384 MiB），配合 3K JPG 壁纸与 GPU 上传边长 `1920px` 约束，实现 18 张全套常驻零淘汰、零黑闪切换。

### 3.2 Core Web 面板（`src/web/`）

1. **【严重 · `G-025` / `G-029`】内置主题目录与根仓库严重漂移（缺 12 套旗舰与 P3R 主题）**
   - **代码位置**：`src/web/themes/`（仅 8 套）vs `themes/`（20 套，含 `horizon-void`、`horizon-porcelain`、`p3r-reload` 及 9 个 `p3r-*` 角色主题）。
   - **修复动作**：统一单一真相源加载根目录 `themes/`，或通过构建同步消除双份漂移，防止 Web 面板打开后缺少桌面旗舰主题。
2. **【高 · `G-026` / `G-033`】双层 `backdrop-filter` 叠加糊字 + 硬编码系统蓝焦点环 + 切角扫描线**
   - **代码位置**：
     - `src/web/shared/components.css:20,394,1012,1050,1257,1318`（`.as-topbar`、`.as-card`、`.as-drawer`、`.as-modal-backdrop` 全员开 `blur(16–18px)`，抽屉/弹窗内嵌卡片时触发双层模糊）
     - `src/web/shared/components.css:954-956`（输入框聚焦 `outline: none` + 硬编码系统蓝 `rgba(118, 169, 250, 0.18)`，未走 `--as-theme-accent-primary`）
     - `src/web/shared/theme-surfaces.css:93-100`（`chamfer` 表面叠 `repeating-linear-gradient` 扫描线，污染文字净底）
   - **修复动作**：制定单层模糊规则（`.as-drawer .as-card`、`.as-modal .as-card` 关闭内层 `backdrop-filter`，改用不透明/高不透明度 `var(--bg-elevated)`）；输入框焦点光环改为 `color-mix(in srgb, var(--accent-primary) 26%, transparent)`；移除 `chamfer` 正文背景扫描线。
3. **【中 · `G-034` / `G-012` / `G-039`】侧栏无替代 `outline: none` 与大量 `11px` 小字**
   - **代码位置**：
     - `src/web/overview-sidebar.css:89,106,113,126`（多处 `outline: none` 仅配极弱背景变色，键盘焦点对比度不足 `3:1`）
     - `src/web/overview-sidebar.css:47,131,155,158,169,170,211-217,231,234,242` 与 `src/web/shared/components.css:69,206,370,613,692,852,1220,1355-1511`（大面积 `11px`/`11.5px`；`overview-sidebar.css:231` 固定 `height: 21px` 药丸易在大字号下溢字）
   - **修复动作**：补全 `:focus-visible { outline: 2px solid var(--accent-primary); outline-offset: 2px; }`；将全量 `11px`/`11.5px` 提升至 `>= 12px`；把固定 `height: 21px` 改为 `min-height: 24px` 配合垂直内边距。

---

## 四、资产合规盘点与利用状态

| 资产类别 | 具体文件 / 来源 | 授权与合规判定 | 当前利用状态 | 落地建议 |
| :--- | :--- | :---: | :--- | :--- |
| **透明液璃星鲸图标（PNG / ICO）** | `agentsoul-prism-256.png`（88,569 B）<br>`agentsoul-prism.ico`（134,067 B，16–256px 多尺寸） | **绿灯 · 可安全合入**<br>原创品牌图标，纯前端透明通道精提资产，零隐私残留 | **桌面端已利用**：`native/agent-soul-desktop/assets/` 已有两份文件，并分别接入 `build.rs` 与 `config.rs:595`。<br>**官网未充分利用**：`agentsoul-website/assets/logo-whale.png` 与 `souls/agentsoul-prism-256.png` 为同一文件（SHA-256 一致），但仅 `index`/`try`/`evolution` 设了 favicon，顶栏 Brand 仍用 `✦` 字符。 | 立即将官网顶栏 `.site-brand-mark` 换为 `logo-whale.png`（28px），补齐其余 4 页 favicon；桌面端维持现状并确保安装包快捷方式引用同步。 |
| **18 张 4K/3K P3R 双画风壁纸** | `wallpapers/p3r-4k/`（皮肤包）<br>`agentsoul-website/assets/souls/*_s1.jpg` & `*_s2.jpg`（9 角色 × 2 画风，442 KB–1.28 MB/张，共约 16 MB） | **绿灯 · 可安全合入**<br>基于 MIT 社区开源皮肤包与自绘/AI 角色原画，3K JPG 轻量无隐私，无第三方商业版权字体 | **桌面端部分利用**：`ui_assets.rs` 已写好 9×2 扫描与双画风切换，但源码仓未随包内置轻量版，外置链接仍指向 79 MB PNG 包。<br>**官网 0% 利用**：18 张图已存在于 `assets/souls/` 目录中，全站零引用。 | 1. 官网 `#themes` 舞台立即接入 `assets/souls/` 18 张图做按需懒加载真剧场展示；<br>2. 桌面端外置壁纸包切换为 3K JPG 轻量分发版（~16 MB，解码提速 ~15 倍）并把 LRU 升至 384 MiB。 |
| **HORIZON 光学动效曲线与色板体系** | `liquid-glass-client.md` 参数（折射 `<= 0.06`、内层磨砂 alpha `196/228`、2px 光刃、`160ms cubic-bezier(0.2,0.9,0.2,1)`） | **绿灯 · 可安全合入**<br>纯工程参数与设计方法论，无版权限制 | **部分落实**：理念已进入代码注释，但真实数值仍停留在旧版 `0.30–0.56` 与 `480ms` 弹跳。 | 作为 v4.1 统一 Design Tokens 回写至桌面 `theme.rs`/`soul_gfx`、Core Web `tokens.css` 与官网 `soulnative-themes.css`。 |
| **开源拉丁/中日韩字体** | `Chakra Petch`、`Barlow Condensed`、`Noto Sans SC`、`Noto Serif SC`、`Cascadia Mono`（OFL / Apache-2.0） | **绿灯 · 可安全合入**<br>开源可商用许可（须随包附 OFL 许可文件） | **桌面/官网尚未系统分层加载**：目前官网依赖 Windows 系统默认 `Segoe UI Variable` + `Microsoft YaHei UI`。 | 官网与 Core Web 按需引入子集化 WOFF2 展示/等宽字库（附 OFL 声明），并设好离线无外链回退栈。 |
| **商业题字字体：`Aa 不凡星爵`** | 《潮汐来信》附带 `5d26daa43b46a1562827428.ttf` + `字体使用说明-禁止商用.txt` | **红灯 · 严禁合入与分发**<br>原件明示「仅限个人学习欣赏、禁止商用、禁止转发/公开上传/嵌入软件分发」 | **隔离良好**：当前未见该 `.ttf` 进入 `agent-soul` 或 `agentsoul-website` 代码仓库。 | **永久红线**：禁止任何形式提交至 Git、打入 Release 安装包或部署至官网静态资源；仅允许保留用户本机自行配置的可选环境变量加载钩子（缺失时静默回退合法开源/系统字体），并在 CI 中增加 `.ttf`/商业字体哈希黑名单拦截。 |

---

## 五、分阶段落地执行路线建议（供 v4.1 排期参考）

1. **Wave A（P0 止血与合规锁死，1 天内）**：
   - 修复官网 `benchmarks.html` 缺失的 `css/benchmarks-v3.css` 断链；
   - 官网顶栏换装透明液璃星鲸 Logo + 全站 5 页补齐 favicon + 清理 `docs.html` 章节编号错位；
   - CI 加入商业字体（`Aa 不凡星爵` SHA-256 与文件名）禁止入库门禁 + 静态资源断链门禁。
2. **Wave B（桌面端高级感核心手术，2–3 天）**：
   - 桌面端降折射（外层 `<= 0.06`，内层 `block_card` 关二次折射改磨砂浮雕面）；
   - 根除 `semantic_info` 系统蓝洗色 + `09 GLM` 独立配色 + 9 旗舰正式名 + 拆除子导航“框中框”；
   - 修复 `main.rs:10520` 弹窗切角硬编码、左侧安全区提至 `>= 64px`、LRU 预算升至 `384 MiB`；
   - 修复孤岛 KPI（`min_width`）、末行拉宽（固定列数）、紧凑供应商胶囊带与双轨光纤拓扑图。
3. **Wave C（官网美学提纯 & Core Web 同步，2–3 天）**：
   - 官网 `#themes` 舞台真正接入 `assets/souls/` 18 张 P3R 双画风壁纸 + 升级首页 Hero 主视觉；
   - 官网与 Core Web 全量清零 `< 12px` 字号、补齐 `:focus-within` / `:focus-visible` 焦点环、修复 `readableColor()` 暴力洗黑白、同步 `src/web/themes/` 与根 `themes/` 并消除双层 `backdrop-filter`。
4. **Wave D（真机多视口验收闭环）**：
   - 按 `design-pillars.md` 走查 `390×844` / `1440×900` / `1920×940` 三档视口与暗/亮/P3R 切换态，执行 0 报错、0 死链、对比度实拍与独立盲审验收。
