# RFC-02：前端大神设计包吸收与 v4.1 跨端视觉交接

状态：施工规划稿  
日期：2026-12-14  
范围：Rust 桌面端与 `src/web` 前端  
约束：本阶段只做素材拆解、代码对比与规划，不改动业务源码。

## 1. 执行摘要

AgentSoul 已有扎实的设计系统实现。Rust `theme.rs` 集中定义十一曜及 Horizon、P3R 等旗舰主题的语义调色板、材料参数、字阶、WCAG 校验与低功耗开关。`soul_gfx` 已有独立模块、SDF 表面、液璃、折线与主题装饰原语。Web 端已有 `shared/tokens.css`、`shared/theme-surfaces.css`、`shared/theme-engine.js`、`theme-audit.mjs` 和主题打包导入能力。Tide、JOUSKA 与 Playbook 的主要增量价值，是更完整的主题母版、风格约束、视觉验收证据、动效状态与预览安装一致性规范。

当前最优先的工程工作是建立跨端可追溯的旗舰主题交接数据，并由同一份主题描述生成 Rust/Web Token 与视觉验收基线。Playbook v4 对风格学习、反特征、实际像素对比度、动态过程证据和反例门禁有明确约束，可直接补齐主题资产从“有实现”到“可证实复刻”的环节。Tide R2 是针对 AgentSoul 3.3.0 的桌面前端更新包，内部不含可直接提取的 CSS 或主题清单，其颜色和时序参数必须由原始界面截图、预览或运行时测量形成基线，不能从 README 猜值。

版权结论明确。Aa 不凡星爵随附说明只允许个人学习、研究或欣赏，禁止商业用途，也没有给出转授权或字体原件分发权。字体文件不得进入 MIT 仓库、公开商店、CI 制品、`.soultheme` 内嵌资源或正式发行包。支持本机可选加载时必须由用户自行从授权渠道取得字体并放到本机路径。未取得适用授权前，默认用系统字体或具有明确 SIL Open Font License 等兼容授权的替代字体。

## 2. 盘点范围与证据口径

本次读取了以下素材与代码：

| 范围 | 读取内容 | 证据边界 |
|---|---|---|
| Tide 3.2 与 Tide R2 | 压缩包 README、第三方声明、归档目录结构 | 两包均主要提供可执行前端、脚本及说明。R2 README 写明版本检查、备份与恢复路径。无法从二进制包直接确认完整源码实现或精确 CSS 数值。|
| Visual Design Playbook v4 | README、SKILL、Pitfalls、设计与交接规范、样例 Token、验收脚本和 fixture | 覆盖流程规则、视觉量测、页面状态、字体、动效与验收要求。参数样例属于示例，不应误写成 AgentSoul 主题实际值。|
| JOUSKA v3.0.1 | README 与已解压包内容 | README 描述 P3R、Horizon 液璃、悬浮顶栏、双画风切换、零毫秒棱镜扫光和 18 张 4K 壁纸。压缩包包含完整客户端二进制，交付文本不是源代码规范。 |
| 主题包与前端规范 v1.0 | `.soultheme` 格式、Token 结构、主题槽位、WCAG/体积/安全门禁、API 摘要 | 与仓库现有主题审计实现存在部分重合。下文以仓库实际代码为准，列出需确认的规范差异。|
| Aa 字体包 | 字体说明全文、文件名与原件 SHA-256 | 文件名 `5d26daa43b46a1562827428.ttf`，随附原件 SHA-256 `B3FBFD3D6E55E4394550AB0D36017DE55F8B441A704777964DBEC7F80C97BB4A`。说明明确不授权转发、嵌入发行或商业使用。|
| Rust / Web | 指定 Rust 文件、`soul_gfx` 目录、Web 主题运行时/样式/审计模块 | `soul_gfx` 是目录模块 `native/agent-soul-desktop/src/soul_gfx/`，没有名为 `soul_gfx.rs` 的文件。 |

状态定义：**已吸收**表示仓库代码或规范已有明确对应实现；**部分吸收**表示有局部能力但协议、主题数据或验证证据不完整；**完全遗漏**表示未在本次读取范围发现实现。对于只含二进制的素材，视觉细节状态标为“部分吸收/待提取”，不把 README 宣传语当作视觉像素测量结果。

## 3. 逐包吸收度审计矩阵

| 素材包 | 色板 Token | 光学内棱镜 / 液璃 | 斜切、折线、微角标 | 卡片层级 | 留白与字号阶梯 | 动态背景与转场曲线 | 皮肤热加载协议 | 总体判断与落地价值 |
|---|---|---|---|---|---|---|---|---|
| AgentSoul 3.2 Tide | **部分吸收**。仓库已有五阶表面、语义色和十一曜色谱。Tide 原包是封装客户端，未附可对照的 Token 文本。 | **部分吸收**。液璃和 SDF 在 Rust/Web 已存在，Tide 私有表面数据尚未成为共享主题描述。 | **部分吸收**。P3R/Horizon/Obsidian 已有不同几何语法，Tide 具体微角标需从截图和客户端取样。 | **部分吸收**。Rust 的主题表面有材料类型，跨页面卡片层级还未由单份交接表约束。 | **已吸收（基础）**。Rust 有 11–26px 语义字阶与 0.85–1.35 缩放。Tide 标题字形是可选显示字体，不能作为必需依赖。 | **部分吸收**。通用动效与液璃动效存在。Tide 背景、曲线、触发区域和低功耗退化未形成可测数据表。 | **部分吸收**。Web 主题引擎提供预览/应用/取消，原包 README 说明安装、备份、恢复。二者是不同层次，缺少统一跨端运行时热切和回滚验收。 | 可作为 Tide 3.2 到 R2 行为差异对照基线。3.2 包说明 F8 临时切换；安装只替换桌面程序并可恢复。 |
| AgentSoul 3.3 Tide R2 | **部分吸收**。相同归档边界，R2 重点是插画姿态修正和 3.3.0 安装适配。 | **部分吸收**。不能仅凭 README 判定 R2 具体液璃着色器参数。 | **部分吸收**。几何细节待截图取样。 | **部分吸收**。R2 提供首页、角色档案与主题中心两档插画预览。 | **部分吸收**。显示字体在本机存在时才加载，缺失时回退系统字体。 | **部分吸收**。有 F8 临时切换、主题中心启用/切回及 Preview 离线预览说明，未提供时序曲线和 reduced-motion 规范。 | **部分吸收**。`Check.cmd`、版本校验、先备份、`Restore.cmd` 是安装级更新协议；应用内可热切换与 `.soultheme` 是主题级协议，需明确二者边界。 | R2 针对 3.3.0，禁止在其他版本直接覆盖；保留 `AgentSoulNative.exe.before-tide-3.3.0-R2` 备份。吸收操作安全与界面资产基线。 |
| Visual Design Playbook v4 | **部分吸收，作为工程规范高价值**。现有 Token 按语义命名，但缺少逐主题、逐视口的实测色彩面积与 Delta E 基线契约。 | **部分吸收**。Playbook 的液璃风格包可约束表面和画面层次。实际光学参数仍应以主题数据定义为准。 | **部分吸收**。风格保真测试要求区分灵魂特征、表层特征与反特征。仓库已有若干主题特征，缺统一主题测试题。 | **部分吸收**。有组件与页面验收思路，缺主题级背景/容器/浮层深度的跨端对照证据。 | **部分吸收**。Rust 有字阶；Playbook 要求多状态、字体样本一致、最小字号、缩放与视口证据。Web 与 Rust 目前还需同基线验收。 | **部分吸收**。Playbook 要求 idle/hover/press/leave/reduced 与序列证据，现有 CSS 动效未与 Playbook 证据结构完整接轨。 | **部分吸收**。handoff fixture 明确要求预览/安装一致、切换/还原记录、重启、在线/离线与字体检查。主题引擎已有基础，但缺 CI 可复现的整套 parity 证据。 | 建议将 Playbook 作为设计与验收流程纳入 RFC 施工，而非直接复制其中任何样例配色。关注 G-031 到 G-040 的可证伪验收、键盘焦点、真实合成对比度、布局溢出等规则。 |
| JOUSKA v3.0.1 HORIZON×P3R 液璃典藏 | **部分吸收**。现有 Horizon Porcelain / Void 和 P3R 语义主题可对应旗舰方向，JOUSKA 包的二进制没有给出可机器读取的整套颜色表。 | **已吸收（实现类）/部分吸收（像素复刻）**。Rust `soul_gfx` 有 SDF 与液璃、双线、内高光；Web `theme-surfaces.css` 有液璃明暗分层样式。缺 JOUSKA 包的逐视口实测量值。 | **已吸收（主题原语）/部分吸收（JOUSKA 复刻）**。Obsidian、P3R、Astrolabe 均有折线/切角。具体 P3R 斜切刻度和命中区域需图像量测。 | **部分吸收**。Rust 与 Web 都有表面材质；JOUSKA 所称“对称悬空液璃剧场”和两种宽度布局缺跨端几何合同。 | **已吸收（基础）**。Rust 类型阶梯已存在，Web 默认字号/节奏需要统一标定。 | **部分吸收**。CSS 液璃、P3R Wipe 等已有动效。宣传中的 0ms 棱镜虹光表示即时触发，不足以代表总持续时间，不能据此设定转场时长。 | **部分吸收**。当前 Web 支持主题即时预览与取消。JOUSKA 包的安装脚本备份/恢复与运行时主题热切换需要分别审计。 | 提炼其悬浮岛、双风格视觉预览、主题色联动、全屏赏图 Esc 退出与舞台宽度切换。18 张壁纸必须走资产授权与体积/来源审查。 |
| `.soultheme` 主题包规范 v1.0 | **已吸收（结构）**。`theme-audit.mjs` 支持 v1/v1.1 manifest 和 package schema、Token/资源审查。 | **已吸收（结构）**。有七种 surface style 设计槽位，Web 表面 CSS 已响应 `data-surface-style`。跨端材料参数规范需补齐。 | **已吸收（槽位）**。规范定义 chamfer、corners、bookmark、double-rim 等材质描述。对几何效果的真实渲染一致性仍需截图验收。 | **部分吸收**。Token 能定义 surface 层次，但 v1 规范没有定义所有旗舰主题页面的卡片分层视觉基线。 | **部分吸收**。`typography`/本地字体提示有格式，但设计稿字号、最小尺寸和组件落点需 Playbook 接入。 | **部分吸收**。`motion` 含 full/reduced、sheen/aurora 的字段意图，时长、曲线、语义事件及 reduced 映射要扩展并版本化。 | **已吸收（Web 包装协议）**。仓库已有 schema 配对、canonical SHA-256、资源类型/尺寸/绝对路径等门禁与 API。Native 主题包实时应用、持久化和回滚需核实统一协议。 | 现有审计已包含字体非商用、不可分发阻断规则（`R2_FONT_NON_COMMERCIAL_BLOCKED`、`R2_FONT_NO_REDISTRIBUTION_BLOCKED`）。守住这些规则，不应通过“本地可选”绕过审查后再内嵌字体。 |
| Aa 不凡星爵禁止商用字包 | 不适用。 | 不适用。 | 仅是字形定位，不是界面几何。 | 不适用。 | **部分吸收**。字体可用于已获个人授权用户的 Tide 题字体验，但其许可证不满足公开仓库和商业发行分发需求。 | 不适用。 | **部分吸收**。原包通过本地 `Downloads` 文件或 `AGENT_SOUL_DISPLAY_FONT` 加载，并明确在缺字库时回退。下一版应加许可证提示、明确本地隔离、禁止随包传输。 | 绝不纳入 MIT 仓库和发行品。若无法确认 Aa 官方许可是否容许具体场景，应按说明要求另取书面授权。 |

## 4. Rust 与 Web 代码现状对照

| 主题能力 | Rust 桌面端现状 | Web 现状 | v4.1 施工缺口 |
|---|---|---|---|
| 主题语义数据 | `native/agent-soul-desktop/src/theme.rs` 是调色板与表面参数的集中定义，含 Surface 0–4、文字、语义色、内棱镜、噪声、圆角、折射和浮动岛参数。 | `src/web/shared/tokens.css` 有默认语义变量、颜色、动效、圆角、材质和字体栈。各主题 manifest 与 runtime 可覆盖当前主题。 | 建立机器可读的版本化交接规范，明确 Rust `ThemePalette` 与 Web CSS Variable 映射、缺省值和兼容规则。不要维护两份手工抄写的色值。|
| 旗舰主题 | Rust `ThemeId` 列出 11 个主题，包括 Obsidian Prism、Spatial Astral Study、Neo Celadon Editorial、Abyssal Biolume、Sunlit Conservatory、Astrolabe Lattice、Golden Dusk Study、Gemini Starcat、P3R Reload、Horizon Porcelain、Horizon Void。 | Web `src/web/themes/` 当前有 8 个同名主题目录，尚未在该目录看到全部旗舰主题的同构静态 manifest。主题注册也可能由运行时/服务器提供。 | 核实全部 11 个旗主题在 Web 内置、远端注册或运行时加载中的权威来源，将缺项按既有存储路径补齐。不能将“静态目录缺少”表述为没有 Web 功能。 |
| 表面渲染 | `src/soul_gfx/` 是模块目录，含 `mod.rs`、`shaders.rs`、`aesthetics.rs`、`blur_cache.rs`、`fallback_cpu.rs`、`stage_widgets.rs` 等。`liquid_glass.rs` 是兼容层。 | `src/web/shared/theme-surfaces.css` 已含 glass、liquid-glass、double-rim、chamfer 等表面规则，并设有明暗模式分支。 | 两端参数同名、单位统一；定义 GL 缺失/低功耗情况下与 CSS 静态视觉等价的材料退化。 |
| 卡片/组件 | `ui_kit.rs` 消费 `ThemeId` 与 Palette，包含卡片、图标、按钮和状态组件样式。 | `themes.html`、共享组件 CSS 及页面内样式形成多层。部分主题中心控件与展示卡片直接写内联样式。 | 避免新增加更多独立内联色值。先把主题中心可见核心组件映射至语义 Token，再扩展共用主题样式。 |
| 动效与低功耗 | Rust 已有 `MotionMode` 缓存、`ACTIVE_LOW_POWER_LITE_MODE`。注释表明纯白低功耗模式禁止加载高资源并强制 Motion Off。 | `tokens.css` 定义 `--ease-out`、`--ease-silk`、`--ease-spring` 和 150/240/420ms 阶梯。`theme-surfaces.css` 支持 reduced/zen。 | Web 端与 Rust 对齐关闭/简化策略，确保 `prefers-reduced-motion`、用户选择、低功耗偏好和主题自带 motion 字段优先级清晰。 |
| 主题热切换/导入 | Rust `theme_center.rs` 有主题中心管理能力；`theme_runtime_v11.rs` 有扩展运行时、字体/资产处理。应用级写盘、窗口重启和内存应用需要按现有逻辑映射。 | `shared/theme-engine.js` 提供 init、apply、preview、cancel、refresh、导入导出；`theme-audit.mjs` 实施 schema、资源、字体和 WCAG 审查。 | 定义统一的 preview → apply → persist → rollback 事件与失败语义，并保证预览不污染持久化状态。 |
| 字体 | `theme_runtime_v11.rs` 与 `theme.rs` 支持展示字体发现、字号缩放和默认字体族。Tide 说明中的环境变量由本机配置决定。 | Web 审计会阻止禁止商用/不可分发字体内嵌，并识别 local-only 提示。 | 把本地字体授权与路径隔离作为运行时约束，不将主机绝对路径写进 `.soultheme`、日志、主题仓库或自动截图证据。 |
| 可访问性 | `theme.rs` 有 WCAG 2.1 对比度函数和全主题 Palette 硬门禁。文字主要槽在 5 级表面上达到 4.5:1，`text_primary` 目标 7:1，代码 7:1，hairline 1.65:1。 | `theme-audit.mjs` 含对比度和主题审计，规范样例还定义焦点、半透明材质像素采样等。 | 对真实混合背景采样，与已存在纯色 Palette 数学门禁并行；主题金属装饰和非文本轮廓不能冒充文字对比度通过。 |

## 5. v4.1 施工清单

工作按先数据契约、再渲染对齐、再验收和素材入库的顺序执行。以下均是未来施工建议，本 RFC 本身不做代码更改。

### A. 主题描述与生成链

1. **定义唯一主题交接格式**。新增版本化 JSON Schema，分别承载 `identity`、`palette`、`surface`、`geometry`、`typography`、`motion`、`backdrop`、`accessibility`、`assets` 和 `provenance`。对照现有 `agentsoul.theme/v1.1` 与 `.soultheme/v1.1`，采用兼容扩展或下一版 schema，避免在不兼容字段里塞私有数据。
2. **定义确定性的颜色字段映射**。每个 Palette 字段应有 `hex`/带 alpha 色值、角色、目标背景和对比度下限。RGBA 不可在转换到 Rust `Color32` 时丢失 alpha 语义。网页主题编译结果写入 `--as-theme-<role>` 语义变量。
3. **生成而非手抄**。新增生成器将主题描述转换成 Rust 数据片段与 Web 主题变量/manifest。CI 比对产物，拒绝描述与生成文件漂移。Rust `theme.rs` 仍可作为已发布原生主题行为的兼容来源，迁移以逐主题、小步验证为准。
4. **归档原始视觉证据**。每主题保存参考图版本、视口、窗口 DPI、采样区域、色值统计、几何和材质参数、授权来源与生成时间。禁止以示例 Token 值替代实测值。

### B. Rust 桌面端任务

| 文件/模块 | 施工项 | 验收证据 |
|---|---|---|
| `native/agent-soul-desktop/src/theme.rs` | 保留已有 Palette/WCAG 门禁和低功耗契约。为每旗舰主题补全序列化交接描述或由生成器导入，补齐未暴露为字段的动效曲线/持续时间/禁用行为。逐主题采集 Surface 0–4、语义色与材质参数。 | 11 个主题均导出稳定 JSON。HEX/RGBA 与 Web 生成结果一致。既有 WCAG 与低功耗逻辑不弱化。 |
| `native/agent-soul-desktop/src/soul_gfx/mod.rs`、`shaders.rs`、`aesthetics.rs`、`blur_cache.rs`、`stage_widgets.rs`、`fallback_cpu.rs` | 梳理液璃内棱镜、双檐、斜切、折线和动态装饰所需的统一材质输入。硬件 GL 与 CPU 退化状态不得改变控件边界和文字可读底板。将每个动态装饰接入 `MotionMode`。 | 同尺寸截图比较 GL/CPU/低功耗，控件几何和文字区域稳定，装饰降级有定义。无动画时无持续帧重绘。 |
| `native/agent-soul-desktop/src/ui_kit.rs` | 组件层统一消费 Radius、hairline、focus ring、semantic status 和 density Token。装饰角标与状态文字/图形同时出现，避免只靠颜色传达。 | 核心卡片、输入框、按钮、标签、弹窗对所有主题可截图回归。键盘焦点可见并达到至少 3:1 非文本焦点对比度。 |
| `native/agent-soul-desktop/src/theme_center.rs` | 补上主题实时预览、正式应用、持久化、撤销与失败恢复的 UI 状态说明。预览结束后恢复完整原主题状态。 | 记录 preview/apply/persist/cancel 的时间线、错误路径、重启后读取的主题 ID。 |
| `native/agent-soul-desktop/src/theme_runtime_v11.rs` | 对字体、资产、用户扩展主题定义本地授权与来源元数据处理；Aa 字体不得当成主题依赖随包附送。字体加载失败必须透明回退。 | 无字体、系统回退、授权字体可用三种状态的截图及不泄露路径的诊断日志。 |
| `native/agent-soul-desktop/src/main.rs` 与 `config.rs` | 统一读取低功耗/减少动效偏好、主题 ID 与启动恢复状态。启动主题失败时回退稳定内置主题并给可读状态提示。 | 连续重启、无 GL、壁纸缺失和低功耗下恢复逻辑可复现。 |

原要求中列出的 `src/soul_gfx.rs` 在仓库中不存在独立文件。实际实现位于 `src/soul_gfx/` 模块目录；施工任务按以上真实路径定位。

### C. Web 端任务

| 文件/模块 | 施工项 | 验收证据 |
|---|---|---|
| `src/web/shared/tokens.css` | 将现有默认 Token 明确分层为基础语义色、表面层级、Typography、Spacing、Geometry、Motion、Focus/Accessibility，并生成主题作用域覆盖。稳定保留 `--as-*` 兼容别名，逐步收敛兼容值。 | 每主题计算后 Token 清单；无主题时保留当前默认外观；变量无未定义循环。 |
| `src/web/shared/theme-surfaces.css` | 将 blur、saturate、内外 rim、噪声、渐变和 chamfer 参数绑定 schema Token。实现 `prefers-reduced-motion` 和 `data-motion` 统一优先级。 | 全部表面材质在默认、reduced、zen/off 与低功耗模式截图一致可解释。 |
| `src/web/shared/theme-engine.js` | 固化主题 preview/apply/persist/cancel/rollback 事件协议、事件 detail schema、错误恢复和热更新行为。主题切换使用可中断 transition，避免多次切换后留下叠加动画。 | 事件记录证明切换、撤销和应用行为稳定，连续切换结果与最终选择一致。 |
| `src/web/theme-audit.mjs` | 在不放宽现有 R1/R2/R3 检查的前提下补充 Playbook 量测结果消费：颜色面积、Delta E 容差、字体阶梯、焦点可见、文本溢出、层级/混合模式和动画证据引用。将“无法测量”按 strict profile 判失败或要求真实豁免证据。 | 好样例通过、已知坏 fixture 被拦截。尤其保持 `R2_FONT_NON_COMMERCIAL_BLOCKED` 与 `R2_FONT_NO_REDISTRIBUTION_BLOCKED`。 |
| `src/web/themes.html`、`src/web/themes.mjs` | 把主题中心的关键内联色值和材质值迁移至共享变量。P3R、Tide、Horizon 预览使用主题 contract 生成数据，页面只负责交互和展示。 | 主题中心所有主题卡、预览、编辑器与页面容器在相同主题下采用同一组 Token。 |
| `src/web/theme-store-http.mjs` 与现有主题 API | 延用已有打包、导入、外部资源和审查 API。明示资源来源、hash、许可证和 `localOnly` 约束，导入时禁止本机绝对路径或未经许可内嵌字体。 | 导入与导出同一包后 canonical SHA-256 稳定。阻断项、警告项和通过项在用户端分别可理解。 |

### D. 视觉验收与低功耗

1. 每个主题按 wide/medium/compact/ultra-compact、100%/125%/150% 系统 DPI 与 0.85x/1.0x/1.35x 字号缩放采集至少一组核心状态。对超小视口采用布局变体，不裁切控件。
2. WCAG 红线基于当前项目已有门禁执行：一般正文至少 4.5:1，关键 `text_primary` 维持 7:1 目标/现行门禁，代码文本至少 7:1，重要控件边界至少 1.65:1，键盘焦点至少 3:1。若需保留原生 R1/R2/R3 内部 profile 的更严格值，应按更严者执行，不以本 RFC 的概括值降级。
3. 半透明液璃上的文本按渲染合成后的真实背景像素检查，包括背景图亮部、暗部和滚动/动态帧；不得只对 manifest 中名义底色计算。文本出现无法测量区域时应报未通过，除非提交能复现的采样脚本和明确理由。
4. 低功耗/纯白极简模式为一等体验。Rust 已有硬开关，应继续禁用壁纸、`.microrig` 与 GLSL，并将 Motion 设 Off。Web 对应切换到纯色/静态浅色表面、无模糊、无噪声、无辉光、无后台动画。切换应即时生效，并支持恢复原主题材质配置。
5. `prefers-reduced-motion: reduce`、用户明确选择 reduced/off、系统低功耗与主题 `motion` 设置须有固定优先级。建议优先级为系统/用户可访问性减少动效 > 低功耗 off > 主题 full。禁止任何 decorative animation 影响焦点、布局或可读性。
6. Playbook 证据应包含静态截图与完整动效序列。至少覆盖 idle、hover、press、leave、reduced、keyboard focus、错误/恢复状态。视觉盲审检查风格灵魂与反特征，脚本负责数值规则。

## 6. Aa 不凡星爵字体版权隔离方案

### 6.1 已知许可事实

包内说明写明免费范围仅限个人学习、研究或欣赏，禁止用于付费主题、商业宣传、广告或客户项目。说明还写明其本身不授予任何使用权、转授权或分发权，未确认转发权前不得公开上传字体或将字体嵌入软件发行。对商业场景要求另行取得 Aa 字库正式书面授权。以上限制比 MIT 项目许可证更具体，仓库的 MIT 许可不能扩张第三方字体授权。

### 6.2 发布隔离决策

| 位置/渠道 | 策略 |
|---|---|
| Git 仓库、Git LFS、PR、CI artifact、Release、安装包、主题商店 CDN | 禁止存放或传输该 TTF 原件及其子集/转换件。加入许可证审计和文件哈希扫描。不要只依赖目录名或 `.gitignore`。 |
| `.soultheme` | 禁止把该字体放进 `assets`、Base64、ZIP 或外部资源下载地址。即使字段声明 `localOnly`，也不能把字体二进制交给其他人。若主题包格式支持 `localFontHints`，只允许存字体 family role 与用户本机选择提示，不放主机路径和字体数据。 |
| 本地主题实例 | 用户从 Aa 官方渠道获取且许可覆盖其个人使用时，可按 Tide README 提示通过本机文件或 `AGENT_SOUL_DISPLAY_FONT` 选择。只作用于题字展示位。明确标注本机可选、许可由用户确认、缺失时使用回退。不要将字体上传到 AgentSoul 服务端或日志。 |
| 商业或公开演示 | 未取得适合分发与商业使用的书面授权时，不加载该字体。演示文档和截图应使用回退字体或已许可字体。 |
| 替代字体 | 优先平台 UI 字体栈。需要仓库随包提供字体时选取来源清楚、版本固定、许可证明确允许再分发和嵌入的字体，例如经逐版本审查的 SIL OFL 字体；随包保存许可证全文、版权声明、来源与版本。字体选择应可选，不让 UI 依赖单一字形。 |

### 6.3 工程门禁

- 将字体文件名、原件 SHA-256、许可关键字与已知变种加入扫描规则，覆盖 `.ttf`、`.otf`、`.woff`、`.woff2`、`.ttc`、`.zip`、Base64 data URI 与字体子集。
- 发布前扫描 `src/`、`assets/`、`themes/`、打包 staging、缓存和生成文件。命中后阻断发行，不以字体未被运行时引用作为放行条件。
- `.soultheme` 导入审计保持并扩充现有 `R2_FONT_NON_COMMERCIAL_BLOCKED`、`R2_FONT_NO_REDISTRIBUTION_BLOCKED` 与 `R2_FONT_LICENSE_UNAPPROVED` 阻断项。对本地提示做路径与字段验证，拒绝把 `C:\Users\...` 绝对路径写入包。
- 所有诊断输出只报告 role、fallback 状态和稳定错误码，不输出用户名、完整字体路径或文件内容。

该方案是按随附文字做的工程隔离决策，不替代对 Aa 官方完整许可条款的法律解释。若要把该字库放进任何可分发产品，必须先取得覆盖具体场景的书面许可。

## 7. 官网旗舰主题完整复刻交接契约

### 7.1 Token 命名与跨端映射

主题交换的稳定 ID 统一使用 Rust `ThemeId` 的 kebab-case。网站 CSS 采用下列规范前缀，兼容层可保留现有 `--bg-*`、`--text-*`、`--accent-*`、`--as-*` 别名。

| CSS Variable | Rust `ThemePalette` 字段 / 交接含义 | 值规则 |
|---|---|---|
| `--as-theme-surface-0` … `--as-theme-surface-4` | `surface_0` … `surface_4` | 五级表面，实体 HEX 或 RGBA；保留 alpha |
| `--as-theme-bg-void`, `--as-theme-bg-deep`, `--as-theme-bg-card`, `--as-theme-bg-elevated`, `--as-theme-bg-input`, `--as-theme-bg-chrome`, `--as-theme-bg-glass`, `--as-theme-bg-glass-strong`, `--as-theme-bg-tray` | 对应 Rust `bg_*` | 页面背景、卡片、浮层、输入、窗口 chrome 与玻璃层 |
| `--as-theme-text-primary`, `--as-theme-text-secondary`, `--as-theme-text-muted`, `--as-theme-code-text`, `--as-theme-code-bg` | 对应文字和代码色 | 每项带适用背景列表与实测对比度 |
| `--as-theme-accent-primary`, `--as-theme-accent-secondary`, `--as-theme-accent-highlight`, `--as-theme-accent-warm` | 对应强调色 | 强调色也是文字时按文本红线审查 |
| `--as-theme-status-ok`, `--as-theme-status-warn`, `--as-theme-status-error`, `--as-theme-status-info`, `--as-theme-seal` | 语义色与篆印/风险印记 | 配套状态图标/文本，状态不可只靠颜色 |
| `--as-theme-border-hairline`, `--as-theme-border-glass`, `--as-theme-border-glow`, `--as-theme-rim-specular`, `--as-theme-double-rim` | 分隔线、表面边界与反光 | 单独标注装饰或功能边界 |
| `--as-theme-radius-card`, `--as-theme-border-width`, `--as-theme-chamfer-size`, `--as-theme-chamfer-tl/tr/br/bl`, `--as-theme-double-rim-inset` | Radius、几何与双线 | CSS px；切角明确四角顺序与矢量顶点 |
| `--as-theme-glass-blur`, `--as-theme-glass-saturate`, `--as-theme-refraction`, `--as-theme-noise-opacity`, `--as-theme-floating-island` | 玻璃材料与顶栏 | blur/saturate 有性能上限；refraction 需可降级；boolean 使用明确定义 |
| `--as-theme-motion-duration-fast/base/slow`, `--as-theme-motion-ease`, `--as-theme-motion-sheen`, `--as-theme-motion-ambient` | 动效时长/曲线/开关 | 时长毫秒，曲线 cubic-bezier 或命名表，附触发/返回/打断/reduced 行为 |
| `--as-theme-font-display/body/mono`, `--as-theme-font-scale` | 字体角色 | 默认平台字体栈。仅许可合规资源可随包，其他字体用本地提示 |
| `--as-theme-backdrop-mode`, `--as-theme-backdrop-image`, `--as-theme-backdrop-opacity`, `--as-theme-backdrop-scrim` | 动态/静态背景 | image/ambient/minimal/none；资源带 SHA-256、许可、焦点坐标和 scrim |

CSS 交付示例，具体值由主题来源数据生成：

```css
[data-theme="<theme-id>"] {
  --as-theme-surface-0: <hex-or-rgba>;
  --as-theme-text-primary: <hex-or-rgba>;
  --as-theme-accent-primary: <hex-or-rgba>;
  --as-theme-radius-card: <px>;
  --as-theme-glass-blur: <px>;
  --as-theme-glass-saturate: <percent>;
  --as-theme-motion-duration-base: <ms>;
  --as-theme-motion-ease: <cubic-bezier-or-token>;
}
```

### 7.2 材质与动效交付字段

每主题必须提交下列材质字段，且说明桌面 Rust、Web GPU/CPU、低功耗三种渲染下的映射：

| 字段组 | 必填字段 |
|---|---|
| 表面 | `surface.style`、`radiusPx`、`borderWidthPx`、四角 `chamferPx/corners`、`doubleRimInsetPx`、`floatingIsland` |
| 液璃 | `glassBlurPx`、`glassSaturatePct`、`refraction`、`noiseAmount`、顶/底/侧内棱镜颜色与 alpha、外阴影颜色与偏移/模糊/扩散 |
| 背景 | 类型、资源相对路径、SHA-256、license/source、opacity、scrim、focal point、motion amplitude、low-power 静态替代 |
| 动效签名 | 名称、事件触发、属性、duration、easing、延迟、位移/光扫方向、循环与否、打断策略、return state、reduced state、off state |
| 组件层级 | window/background、stage、card、elevated、popover、drawer、modal、toast 的深度顺序与遮罩不透明度 |
| 字体与排版 | display/body/mono family、各自字号与行高阶梯、字重、字距、字形授权来源、fallback 栈、最小字号与缩放范围 |

动效名应描述稳定视觉签名，例如 `tide.ambient-swell`、`glass.rim-sweep`、`p3r.tactical-wipe`，禁止使用同一名字对应不同参数。每次调整必须更新版本号与 reference sequence。

### 7.3 旗舰主题完整交接索引

下列 11 个 Rust 旗舰主题都必须在交接库有独立 Token 行、截图和授权清单。P3R Reload、Horizon Porcelain 与 Horizon Void 已包含在这 11 套中。Tide R2 是额外的视觉专题，JOUSKA 是 HORIZON×P3R 组合式实现参考。它们应作为额外主题别名或场景扩展记录，避免把同一基础主题复制成互相漂移的独立 Token 集。若最终核实 Tide 已有稳定主题 ID，则按实际 ID 更新本表。

| 稳定主题 ID | 主题特征锚点 | CSS/材质必交项 | 当前源事实 / 注意 |
|---|---|---|---|
| `obsidian-prism` | 碳黑、翡翠棱镜、45° 非对称切角、六边形拓扑 | 碳黑五级面、切角几何、棱镜芯与折线连接器 | Rust `StageWidgetStyle::PrismHexTopology`、切角已有。按 Palette 实际值导出。 |
| `spatial-astral-study` | 星夜深空、冰蝶蓝/星纱紫、液态折射、悬浮岛 | 双强调色、玻璃折射/blur/saturation、星环动画 | Rust 有该主题描述，Web manifest/注册源须确认。 |
| `neo-celadon-editorial` | 暖宣纸、乌丝栏、松烟墨、青瓷与朱砂印 | 浅色低纹理、细墨边界、朱砂语义、衬线标题 | Web 有同名主题目录。纸纹与图层叠色应随截图测量。 |
| `abyssal-biolume` | 深海蓝、荧光青/电蓝、鎏金贝壳、声呐 | 深水五级面、青蓝强调、金色装饰、声呐波形 | Rust 默认主题，Web 有 manifest。 |
| `sunlit-conservatory` | 暖奶油活页纸、燕尾书签、鼠尾草绿 | 纸面层次、书签尺寸/切口、绿系状态/强调 | Rust 有对应舞台组件。 |
| `astrolabe-lattice` | 皇家深靛、菱形切角、香槟星金双线 | 菱形几何、金色双檐、星弧线宽和密度 | Web 有同名 manifest，避免金色细线承担小字号文字。 |
| `golden-dusk-study` | 暖烟紫红磨砂、落日橘金、暖金微频谱 | 暖色玻璃、频谱尺寸/刷新/减少动效 | Web 有同名 manifest。 |
| `gemini-starcat` | 午夜星穹、金×玫瑰粉异色瞳、极光双线 | 色彩分配、全息扫光方向/持续时间、静态替代 | Web 有同名 manifest，`theme-surfaces.css` 有专属扫光。 |
| `p3r-reload` | `#050C1F` 午夜钴、`#49E6FF` 冰电青、`#E11D48` 绯红、战术斜切 | Tactical slash 切口、角色主题强调映射、Wipe 时序、宽屏/紧凑布局 | Rust/主题中心已有锚点。Web 预览样例含不同角色强调色，逐角色配色应作为组件级 token，而非覆盖主题身份色。 |
| `horizon-porcelain` | 晴空瓷白、深渊钴蓝水墨、悬浮岛、内棱镜白边 | 5 级面、glass alpha、blue rim、noise/refraction、浅色 focus 与阴影 | 已有准确 Rust 基线：surface `#F3F7FD/#FBFDFF/#EAF0FA/#DFE9F7/#FFFFFF`；主辅色 `#1646CC/#035E91`；radius 18px；border 1px；double-rim inset 1.5px；refraction 0.56；noise 0.015；floating island 开。Web 应由此生成，不另行臆造。 |
| `horizon-void` | 黑洞深空、青紫极光星环、内棱镜 | 深蓝表面阶梯、青紫色、暗色 glass alpha、event horizon 背景 | 已有 Rust 基线开头字段：surface `#030816/#091634/#0F2149/#162D5E/#1E3A75`；bg void `#01030A`；其余逐字段从 Rust Palette 生成，禁止从主题名推算。 |
| `tide-r2` / Tide 主题别名 | 潮汐来信、白龙/鲸尾画面、标题定位、两档插画 | 画面素材的 focal/protected area、蓝白色面积、题字字体 role、潮汐背景运动与 reduced/off、首页/档案/主题中心一致性 | R2 README 确认只针对 3.3.0，含姿态修正、三处两档插画预览、F8 临时切换、字体本机回退。R2 压缩包未提供 CSS/Token 源文件，色值/动效参数须由运行客户端实测后补，不在此伪造。 |
| `horizon-x-p3r-legacy` | JOUSKA HORIZON 与 P3R 组合效果 | 组合主题拆分为基础主题与场景/组件扩展，防止整套 Token 重复分叉 | v3.0.1 包宣称悬浮无框岛、九模型色环、攻/立双画风、0ms 扫光、剧场宽度切换；需要原截图与二进制运行取证。 |

### 7.4 交付检查表

每个主题向官网施工方交付：主题 manifest 和 JSON Schema 版本；完整 CSS Variable JSON；Rust 字段映射；每个视口与状态的原始 PNG/WebP；主题状态截图索引；动效 sequence 视频和帧时间；Token 面积、Delta E、对比度、字阶、留白测量文件；字形/图片/图标许可证和 SHA-256；低功耗与 reduced 状态；预览安装一致性记录；变更记录与未测局限。缺少上述任一关键数据，应标为待测，不可宣称 100% 像素级复刻。

## 8. Tide 3.2 → R2 版本差异记录

| 项目 | 3.2 | 3.3.0 R2 | 施工/部署含义 |
|---|---|---|---|
| 目标程序 | AgentSoul 3.2.0 | AgentSoul 3.3.0 | 必须匹配 app/current.txt，禁止跨版本覆盖。 |
| 主要视觉更新 | Tide 前端主题及 Preview | 首页、角色档案、主题中心两档插画；白龙裙褶与鲸尾姿态修正 | 将插画版本和焦点定位按 `asset provenance` 单独版本化。 |
| 字体 | 用户已合法取得时本地加载 | 沿用用户已获许可字体，本地环境变量或 Downloads 查找，缺失时系统字体 | 必须字体文件由用户取得，不随主题包。 |
| 安装恢复 | 备份旧程序，恢复前核对版本 | `Check.cmd` 核查，备份 `AgentSoulNative.exe.before-tide-3.3.0-R2`，`Restore.cmd` 回滚 | 安装程序风险与主题热切分开；严禁覆盖旧备份。 |
| 主题操作 | 主题中心启用、切回，F8 临时切换 | 同样支持主题中心启用、切回，F8 临时切换 | 将快捷切换视为运行时预览态，退出/重启行为需记录。 |

## 9. 建议实施次序与完成定义

| 阶段 | 主要工作 | 完成标准 |
|---|---|---|
| 0. 视觉基线取证 | 固定桌面程序版本，采集 Tide 3.2/R2 与 JOUSKA、Playbook 样例的静态图和交互序列。记录 DPI、窗口尺寸、字体是否可用、低功耗状态。 | 视觉证据可追溯至具体源包与 hash，所有未测值明确标记。 |
| 1. Token 交接格式 | 定义 schema、Rust/Web 字段映射、版本兼容策略与生成器。 | 11 个主题与 Horizon、P3R、Tide 的 contract 可读、校验和生成一致。 |
| 2. 双端表面/动效对齐 | 统一材料字段、几何、动效事件与 fallback。先选 Horizon Porcelain 和 Tide R2 制作样板。 | 桌面/Web 同视口视觉基线通过，低功耗/reduced 结果明确。 |
| 3. 主题中心与打包链 | 完成预览/应用/持久化/撤销 parity，主题包签名/资源/字体授权门禁。 | `.soultheme` 往返导入导出、失败回滚和许可证阻断均能留证。 |
| 4. 全旗舰复刻 | 依据契约逐主题采样并生成官网变量与素材。 | 每主题逐视口完成对比度/面积/Delta E/几何/动效报告和人工盲审。 |

像素级完成不能以“颜色相近”或“动效存在”验收。每主题必须指定视口和容差。透明素材、壁纸视差与系统 DPI 的预期差异也必须列入测试条件。网页视觉与桌面原生的允许差异需单独写入 handoff，不能悄然改变原主题特征。

## 10. 当前未能从素材确定的事项

1. Tide 3.2/R2 与 JOUSKA 二进制程序中的完整 CSS/主题 token 和动画曲线。需从合法运行的预览/应用截图或上游文本源测量确认。
2. R1/R2/R3 的完整内部 profile 字段定义。本 RFC 沿用已看到的 Rust WCAG 数值和 Web 审计结构，并要求施工保留更严格的现有门禁。不得仅凭缩写假定未核实规则。
3. Aa 字体完整授权条款对字体展示、个人本地加载、字形子集化及截图的具体定义。当前按包内说明采用最严格的发行隔离方式。
4. 11 个主题在 Web 运行时的完整注册来源。静态 `src/web/themes/` 目录只显示一部分主题目录，但主题也可能由 engine/server/store 加载，因此需先核对运行时后再决定新增静态资源。
5. Tide 的实际主题稳定 ID 与 Rust `ThemeId` 映射。交接表暂用 `tide-r2` 作为方案侧 ID，不代表当前代码已注册此 ID。

## 11. 最终建议

施工团队应先完成主题来源和视觉证据取样，再用一个 schema 贯通 `theme.rs`、`soul_gfx`、Web CSS 与主题包审计。已有 WCAG、液璃与低功耗能力应作为稳定底座，Playbook v4 用于补齐可测验收证据，Tide 与 JOUSKA 用于提供经过测量的主题签名。Aa 不凡星爵保持本机、用户自行取得、按许可使用的可选字形，不进入任何可分发工件。

只有每个旗舰主题都具备受版本控制的 Token、材料、几何、动效、字体和资产 provenance，官网才能以同一份交接数据达到可复核的高保真复刻。
