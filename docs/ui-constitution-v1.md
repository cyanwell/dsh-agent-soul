# AgentSoul 正规军 UI 美学宪法 v1.0（可执行规范）

> **状态**：v1.0.0（生效基线）  
> **适用范围**：`native/agentsoul-assets`、`native/agentsoul-ui`、`component-gallery` 及后续迁移至零 WebView 原生底座（`GPUI + gpui-component`）的全部界面。  
> **来源归口**：提炼自《美学宪法-AgentSoul正规军UI设计系统深度研报（JOUSKA 深挖 × 全球顶尖公开案例）-20261225》与《深度审计-AgentSoul4.6.1全量代码排雷…-20261225》§5。  
> **总原则**：**Clarity before personality**（清晰先于个性）、**Desktop before web convention**（桌面惯例先于网页套路）、**Tokens before values**（令牌先于裸值）、**Honesty before decoration**（诚实先于装饰）、**测不了 = FAIL**。

---

外观分层以[三级外观与组件规范](appearance-system.md)为准。预设决定全局导航、空间与动效框架，主题负责框架内的组件表达，壁纸只负责背景。视觉家族用于生成主题适配数据，不能用于推断预设。

## 十条可机检铁律（Enforceable Rules）

### Rule 1 · Tokens First · OKLCH 三变量 + APCA ($Lc$) 双重校验
- **规则**：全站 100% 色彩、间距、字号、圆角、动效与焦点样式必须消费 `agentsoul-assets` 导出的语义令牌；禁止在组件或业务代码中硬编码裸 Hex/RGBA、裸圆角或裸字号。
- **色彩模型**：主题由 **3 个核心参数**（`base` / `accent` / `contrast`）经 **OKLCH** 感知均匀空间生成完整 10 语义槽色板（吸收 `DesktopCanvas-3.7.0`：`paper / text / muted / accent / onAccent / soft / line / warm / mark / overlay`）与表面层级（`surface_0..=4`）。暗底高饱和强调色自动收敛色度 $C$ 防止光晕（Halation）。
- **对比度红线（APCA $Lc$）**：
  - 正文（`body`）：**$|Lc| \ge 75$**
  - 辅助文字（`muted`）：**$|Lc| \ge 60$**
  - 大控件 / 标题 / 徽章文字（`large_control`）：**$|Lc| \ge 45$**
  - 若初始参数未达标，`agentsoul-assets` 校验器必须自动微调 OKLCH 明度 $L$（Auto-Nudge）并记录 `nudged_from_l`；若极端输入仍无法收敛，构建期 / 测试期判 **FAIL**。
- **真实合成像素门禁（`G-036 / G-040`）**：半透明玻璃或背景图上叠字，严禁仅用静态 Token 计算；必须隐藏文字截取合成底图并采样第 2 / 第 98 百分位亮度。无法测量默认 **FAIL**。

### Rule 2 · Strict 4px Grid & Restrained Radii（严格 4px 栅格与克制圆角）
- **规则**：所有内边距、外边距、间距、图标尺寸与容器高度严格对齐 **4px 栅格**（`4 / 8 / 12 / 16 / 24 / 32`；极细分隔线与 `1px` 发丝边框除外）。
- **圆角阶梯**：功能型组件使用克制圆角阶梯 `0 / 4 / 6 / 8 / 10 / 12 / pill`（大舱体最大 `18px`）。
- **几何语法互斥（`G-025 / ST-LG-2`）**：形状语法由单一开关 `use_chamfer` 控制；**严禁圆角容器内嵌切角按钮，也严禁切换主题后残留上一家族的装饰角标或斜切边**。

### Rule 3 · Single-Layer Glass (`LG-002`) & Zero-Clip Shadow
- **规则**：严格遵守 **单层真模糊（`LG-002`）**：
  - 仅 `OuterShell`、`FloatingChrome`（顶栏灵动岛/浮舱）、`ModalOverlay` 允许 `L1` 背景真模糊（`refraction <= 0.06`、Rec.709 Vibrancy：暗底 **`1.42x`** / 浅底 **`1.16x`**、双段 `135°` 轻光泽 `u_glass_gloss`）。
  - **暗底自适应边缘散射霜化（`u_ion_frost`，吸收自 JOUSKA 4.6.1）**：`edge = smoothstep(-24*ppp, -1.2*ppp, d); scatter = mix(0.06, 0.16, edge); frost += u_ion_frost * scatter / (1.0 + 2.4 * blur_luma)`（clamp `[0.0, 0.62]`），杜绝深色玻璃死黑与浅底过白。
  - **防色带微颗粒上限**：屏幕空间噪声硬上限 `noiseAmount <= 0.0078`（≈ `2/255`）。
  - **`TacticalHud` 零纹理微点阵**：`24pt` 次级点阵 + `48pt` 主标尺十字刻点采用纯算术 SDF 渲染，按 DPI 锐利缩放。
  - 所有内层卡片强制使用 `EmbeddedRelief` 高对比磨砂浮雕（`blur_mix = 0.0`；暗底 `alpha >= 196/255`，亮底 `alpha >= 228/255`，文字目标对比度 `10:1`）。
  - **双线与切角契约**：`doubleRimInsetPx` 与四角独立 `chamferCorners (tl, tr, br, bl)` 由 `tokens.schema.json` 统一声明，并支持 `SurfaceStyleOverride`（含 `doubleRim` / `tacticalHud`）。
- **零腰斩阴影**：外阴影在组件绘制边界前数学归零（padding >= blur_radius + spread），或采用 3-Pass Stencil 分离填充与阴影，绝不出现硬黑边腰斩。

### Rule 4 · De-Boxed 3-Piece Hierarchy（去盒化三件套）
- **规则**：禁止“卡片套卡片套边框”的套娃容器海，统一以 **去盒化三件套** 建立信息层级：
  1. **渐隐标题轨**：`01` 等宽编号 + 标题 + 向右渐隐发丝线；
  2. **`1px` 虚线缝合**：分区之间用 `1px` 低对比虚线（暗底 `rgba(255,255,255,0.08)`）代替厚实框线；
  3. **通体状态轨**：边缘或底部 `1.5px–2px` 内嵌光刃 / 状态色条指示选中与实时状态（禁“框中框”）。
- **阅读专栏**：对话阅读态助手回复零气泡，最大阅读宽度 `68ch`，行高 `1.85`。

### Rule 5 · 3-Font Chord & Dual Font Hard Gates（三字体和弦与双硬闸）
- **三字体物理分离**：
  - `display/ui` 字体（界面铬架与标题，`ui_font_size`）；
  - `body/reading` 字体（正文阅读专栏，标题允许负字距收紧，暗底密集标签可加 `+0.2~0.4px` 正向微字距）；
  - `mono/code` 字体（代码缓冲区、diff、时间、指标与百分比，强制 `tabular-nums`，`buffer_font_size`）。
- **最小字号下限**：任何可读文字硬下限 **`12px`**（辅助角标亦不得低于 `11px` 装饰缩略，正文与状态必须 `>= 12px`）。
- **硬闸 A（可变字体 `fvar` 拦截 + CFF/CFF2 校验）**：扫描 TTF/OTF `fvar` OpenType 表及 `*-VF.ttf` 文件名模式，硬阻断默认细轴（如 `wght=100/200`）的可变字体；同时校验 `units_per_em > 0` 与字形度量完整性（JOUSKA 4.6.1 全部 6 枚内嵌字体均实测 `fvar = false`，可安全登记 SIL OFL 1.1 静态展示字体如 `Smiley Sans Oblique v2.0.1` 与 `Italiana`）。
- **硬闸 B（版权/禁止再分发字体哈希拦截）**：构建期与 `.soultheme` 导入期执行 SHA-256 校验，硬阻断禁止商用或禁止再分发字体进入仓库、CI 产物或发行包。已登记阻断项包含 `Aa不凡星爵`（`5d26daa43b46a1562827428.ttf`，SHA-256: `B3FBFD3D6E55E4394550AB0D36017DE55F8B441A704777964DBEC7F80C97BB4A`）。
- **硬闸 C（SVG XSS 与资源出处清洗）**：`.soultheme` 导入期拦截 `<!doctype`、`<!entity`、`<![cdata[`、`<script`、`<foreignObject`、`<image`、`<style`、`<animate*`、`javascript:`、`vbscript:`、`data:`、`xlink:href`；资产清册强制记录 `license`、`sourceUrl`、`author` 溯源字段。

### Rule 6 · Keyboard-First & Progressive Disclosure（键盘优先与渐进披露）
- **规则**：所有核心交互动作必须具备明确快捷键与独立可见的键盘焦点环（非文本焦点对比度 **`>= 3:1`**，严禁 `outline: none` 且无替代焦点态）。
- **全状态独立可辨**：`idle / hover / press / focus / selected / disabled / reduced-motion` 七态像素级可区分；按压或悬停动画只允许图标微移或表面明度变化，**禁止根容器位移导致文字基线跳动**。
- **渐进披露（Raycast 准则）**：默认视图只保留最高信号行（状态点 + 标题 + 关键数值 + 快捷键徽章），低频操作收入命令面板或展开层。

### Rule 7 · 5 Harness Standard Primitives & Honest Folding Badges（五大标准原语与诚实标签）
- **必备原语**（`agentsoul-ui` 母版层）：
  1. **工具组折叠卡（Tool-Group Collapsible Card）**：同类连续调用自动合并为父节点，默认单行摘要（状态 + 耗时 + 条数），并诚实渲染 **`上下文已折叠` / `展开全文` / `已钉住 📌`** 三类独立语义徽章，严禁把模型上下文已折叠误标为单纯 UI 预览截断；
  2. **流式思考胶囊（Streaming Thinking Capsule）**：默认折叠至 3–4 行微光抽屉，可点击展开核查推理过程；
  3. **Hunk 级 Diff 审查卡（Hunk Diff Review Card）**：逐 hunk 展示行号、上下文与增删行，支持逐块 Accept / Reject / Undo；
  4. **风险分级权限审批闸（Permission Gate）**：低风险动作内联警示条，高危动作聚焦模态窗 + `Edit & Approve`；
  5. **动态折叠水位 Pill（Dynamic Folding Watermark Pill）**：状态栏常驻 `🟢/🟡/🔴 水位% · 📌 x/5`（绿 `<30%` / 黄 `30%–59%` / 红 `>=60%`，对齐动态自适应折叠 v4.0），配合随时暂停接管（Pause & Take Over）。
- **配套母版铬架**：**Floating Island Top Bar（顶栏灵动岛）** 与 **ION 1px Gradient Chamfer Composer（渐变切角输入舱）** 共同组成画廊首批 6 大母版组件。

### Rule 8 · Monotonic 4-Beat Motion & 5 Silent Event Sounds（单调时钟四拍动效与静默音效）
- **四拍语义节奏**（对齐 `contracts/theme-tokens-ssot.json`）：
  - **Beat 1 按压微馈**：`120ms`（`ionFeedbackMs`）
  - **Beat 2 回溯显影**：`320ms`（`ionRecallMs` / `prismWipeMs`）
  - **Beat 3 确认落位**：`420ms`（`ionCommitMs` / `endfieldCurtainMs`）
  - **Beat 4 场景显影 / 完成涟漪**：并发硬帽 `580ms`（`concurrentCapMs`），单次星金完成涟漪 `640ms`（`ringMs`）；错误抢占 `48ms`（上限 `60ms`）。
- **单调时钟铁律（`G-049 / G-051`）**：动效进度必须用 `std::time::Instant` 单调时钟按 `(now - start) / duration` 计算，**严禁 `dt.min(25ms)`** 钳制帧步长导致卡顿变慢动作；错过帧直接跳进度。
- **静息 `0Hz`**：无进行中动画或流式输出时严格停止重绘（`0Hz`），禁止常驻空转帧循环；`reduced` 模式降为 `90ms` 淡变，`off` / 低功耗极简模式为 `0ms` 瞬收。
- **五枚静默事件音**：`echo_hit` / `memory_write` / `soft_reminder` / `stage_complete` / `task_delivered` 默认静默，启用时单通道互斥冷却（参考实测规格：`44.1kHz / 16-bit / Stereo`，短提示 `~490–840ms`，长落位 `~1560ms`）。
- 经典工作台、潮汐来信与 ION 共享组件语义。旧的双壳字段只作迁移兼容，预设 ID 决定实际导航。

### Rule 9 · Async 6-State Honesty & Typographic Hygiene（异步六态诚实与排版零穿帮）
- **异步六态**：所有数据视图与状态卡必须显式区分并诚实渲染：
  1. `Unloaded`（未加载）
  2. `Empty`（空，无记录）
  3. `TrueZero`（有效真零，已测量且值为 0）
  4. `Disconnected`（断连 / 离线）
  5. `Cached`（缓存快照，带时间戳提示）
  6. `Ready`（正常实时）
- **禁虚假动画**：`Unloaded / Empty / TrueZero / Disconnected` 严禁绘制装饰性起伏曲线或非零柱形，一律渲染 **`1px` 虚线基线**。
- **排版卫生**：数量标签区分单复数（如 `1 CALL` vs `2 CALLS`、`1 NODE` vs `2 NODES`）；高缩放下核查多列并排说明，末行避免 `<4` 汉字孤字。

### Rule 10 · Regular-Army Gates（组件画廊 + 去装饰 + 25% 缩图 + JOUSKA 门禁）
- **强制验收链路**：任何涉及 UI 的 PR 必须通过：
  1. **`component-gallery` 独立状态预览**：在内置 Linear 式 **Dev Visual Inspector** 中切换全部 4 大 `ThemeArchetype`、Dark/Light、Density（Compact/Comfortable/Spacious）、**De-Decorated 去装饰模式（`G-050 / G-052`）**、**4px Grid Overlay**；
  2. **去装饰结构测试**：关闭所有壁纸/纹理/装饰线后，整窗必须仍能一眼辨认「我在哪 / 下一步干什么 / 结果在哪 / 怎么返回」；
  3. **25% 缩图 + 遮字测试（`G-045 / G-053`）**：检查是否存在抢戏第二视觉中心、渐变接缝、多枚常态图标与当前选中项同亮或强调色面积失控；
  4. **8 张 2× 局部放大切片（C1–C8）+ JOUSKA `scripts/check_*.mjs`**（默认 strict：WARN = FAIL）；
  5. **反例回写**：每修复一类新视觉缺陷，必须同步补入 `pitfalls.md` 与单元测试红灯断言。

---

## 四大主题家族（`ThemeArchetype`）

| 家族 | 定位 | 典型代表 | 几何与光学特征 |
| :--- | :--- | :--- | :--- |
| **`IonFrameless`** | 无框开放构图、右留露画、极简玻璃舱 | ION（见 [`ion-star-tide-design-constitution.md`](ion-star-tide-design-constitution.md)）/ 潮汐来信 / Horizon Porcelain / Horizon Void | `use_chamfer = true`（仅输入舱/关键主钮；`IonTide` 圆角液璃 + 物理光学折射色散与 1px 微角标），单层真模糊，`Home 0.95 / Together 0.31 / Focus 0.0` |
| **`CharacterTactical`** | 高对比遥测信息密度、战术斜切 | P3R Reload / Endfield / Obsidian Prism | `use_chamfer = true`，硬边发丝线 + 等宽编号 + 强状态色轨 |
| **`AtmosphericGlass`** | 深海/星盘氛围沉浸玻璃 | Abyssal Biolume / Spatial Astral / Astrolabe Lattice / Golden Dusk | `use_chamfer = false`，克制圆角 + 轻光泽 + 低频环境纹理 |
| **`EditorialPaper`** | 纸面阅读与专栏编辑美学 | Neo Celadon Editorial / Sunlit Conservatory / DesktopCanvas 纸系 | `use_chamfer = false`，零模糊暖纸面、墨线分隔、高行高专栏 |

---

## 零 WebView 边界与跨 Crate 契约

- **`agentsoul-assets`**：纯 Rust，零 GUI / 零 WebView 依赖。负责 OKLCH 3 变量主题生成、APCA ($Lc$) 验证与自动明度微调、4 大 `ThemeArchetype`、10 槽语义色板 + 5 槽贴图契约（`tokens.schema.json` + `manifest.rs`）、字体 `fvar`/版权哈希守卫。
- **`agentsoul-ui`**：纯 Rust，基于 `GPUI` + `gpui-component`，零 WebView 依赖。定义 `trait UiWaker: Send + Sync` 唤醒边界（彻底告别 `eframe` 隐藏窗口 `ControlFlow::Poll` 死锁）、Design System 原语、6 大母版 Harness 组件与 `component-gallery` 可视化画廊。
- **反例红线**：严禁引入 WebView2、无头浏览器进程树（如 `visual_worker.py`）或 WinForms C# 壳进入原生客户端。

---

## 修订与检查清单

| 规则编号 | 检查载体 | 自动化门禁 |
| :---: | :--- | :--- |
| R1 | `agentsoul-assets::oklch` / `apca` / `tokens.schema.json` | `cargo test -p agentsoul-assets`（$Lc \ge 75/60/45$） |
| R2 | `agentsoul-ui::tokens::Grid` / `use_chamfer` | 单元测试 + Dev Inspector 4px 网格叠加层 |
| R3 | `SurfaceTier::{OuterShell, FloatingChrome, ModalOverlay, EmbeddedRelief}` | 类型系统强制 `blur_mix = 0.0` 于内层卡 |
| R4 | `DeBoxedSectionHeader` / `DashedSeam` / `StatusRail` | Component Gallery 视觉审查 |
| R5 | `agentsoul-assets::font_guard` | `cargo test`（拦截 `*-VF.ttf`、`fvar` 表、`Aa不凡星爵` SHA-256） |
| R6 | `FocusStyle` + 快捷键徽章 + 七态枚举 | Component Gallery 交互状态核查 |
| R7 | 5 大 Harness 原语 + `FoldingBadge` 枚举 | Component Gallery & 类型穷尽匹配 |
| R8 | `MotionClock`（`Instant` 单调时钟）+ 四拍常量 | 单元测试（验证高帧耗时不拖慢总时长） |
| R9 | `AsyncState<T>` 六态枚举 + `1px` 虚线空态基线 | 单元测试 + 画廊状态切换 |
| R10 | `component-gallery` + Dev Visual Inspector + JOUSKA scripts | PR 人工盲审 + 机检脚本 |
