# AgentSoul v4.1.1 原生桌面端沿用前端仙人 UI 布局可执行规格书

> **文档路径**：`docs/v41/tide-r2-desktop-ui-adoption-spec.md`  
> **适用对象**：`native/agent-soul-desktop/`（纯 Rust `egui` / `eframe` + `soul_gfx` OpenGL 3.3 原生客户端）  
> **设计基线**：  
> 1. 《潮汐来信 · 白龙坐姿修正版 R2》（AgentSoul 3.3.0 前端规范与内页构图体系）  
> 2. 《AgentSoul v3.0.1 · HORIZON × P3R 液璃典藏皮肤包》（`styles/liquid-glass-client.md`、`styles/p3r.md`）  
> 3. 《Visual Design Playbook v4》（`SKILL.md`、`pitfalls.md` `G-001`–`G-066`、`references/design-pillars.md`、`example/design-spec.md`、`example/task-composition.md`）  
> 4. 《Aa 不凡星爵 1.000 题字字体使用说明》合规边界  
> **硬性约束**：**100% 保留 v4.1.1 全部既有功能入口（零功能删减）**；**100% 通过 `self_check.rs` 全部编译期与运行时红线**；**禁止任何受限商业字体二进制进入 MIT 公开仓库或发行包**。

---

## 一、执行摘要：为什么 v4.1.1 看起来「布局退步了」

v4.1.1 桌面端在底层渲染能力（`soul_gfx` L1 Dual-Kawase 模糊、11 套旗舰主题、`theme_runtime_v11`、居中平衡液璃剧场、`left_safe = 68px`）上已经相当成熟，但**页面空间结构发生了严重的「纵向横幅叠加膨胀」**。

以最典型的**「设置 → 主题中心」**在 `1280×720`（主流笔记本视口）下打开为例，首屏顶部连续堆叠了 **5 层独立横幅容器**（不含下方 Hero 标本卡与 P3R 舞台）：

| 层级 | 源码落点 | 当前实测形态 | 垂直高度（含间距） | 命中 Playbook 反模式 |
| :---: | :--- | :--- | :---: | :--- |
| **第 1 层** | `main.rs:6381` `TopBottomPanel::top("top_nav")` | 全局顶栏（液璃灵动岛 `46px` / 常规 `38px`）；内核版本不匹配时另叠 `core_version_mismatch_banner`（`+38px`） | `46px`（或 `84px`） | `G-059`（状态条挤压视口） |
| **第 2 层** | `settings_panel.rs:3776` `render_settings_header` → `ui_kit::workspace_header` | 全宽带描边大卡片：30px 图标盒 + 20px 主标题 `"系统设置、八曜主题与灵魂方舟"` + 整行 38 字副标题 + 右侧 2 枚大胶囊按钮 | `~86px`（`76 + 10`） | `G-048` / `G-051`（同义大标题重复占位） |
| **第 3 层** | `settings_panel.rs:3818` `render_settings_subtabs` | 独立容器内横排 7 个设置子页签（窄屏折行变 2 排） | `~54px`（窄屏 `88px`） | `G-052`（订单/设置应左目录右正文，非顶部横压） |
| **第 4 层** | `theme_center.rs:2020` `render_top_four_tab_nav` | `themed_sdf_section` 独立玻璃框内套 4 枚 `action_pill_button`（旗舰 11 / 在线商店 / 5 轴工坊 / 打包与 PR） | `~60px`（`52 + 8`） | `LG-002` / `G-026`（外框套描边胶囊「框中框」） |
| **第 5 层** | `theme_center.rs:1792–1874` 纯白极简低功耗模式横幅 | 全宽双行带描边大卡（标题 + 徽章 + 硬件摘要 + 70 字说明 + 右侧按钮）；**与顶栏右侧 `1b` 纯白极简开关完全重复** | `~96px`（`88 + 8`） | `G-051`（同一功能多入口常驻挤扁核心区） |
| **叠加总计** | 尚未进入真正内容区（再往下还有 ~260px Hero 卡 + ~340px P3R 舞台 + 48px 筛选条） | **顶部 5 层静态横幅合计吃掉 `342–414px`** | **占 `720px` 窗高 `48%–58%`** | **违反 `design-pillars.md` 高频工作台核心操作区 `>= 60%` 硬指标** |

**同样的问题以不同程度存在于其余四大非对话业务页**：
- **记忆（`WorkspaceTab::Echo`）**：顶栏 + `MemoryViewTab` 无框子页签条（40px）+ `render_panel_header` 大卡片（84px）+ `render_segmented_glass_bar_wrapped` 8 态暗玻璃托盘（48–82px，且仍用旧 `nav_pill_button` 框中框）+ 检索引擎芯片卡 = **4–5 层堆叠**。
- **灵犀（`WorkspaceTab::Events`）**：顶栏 + `workspace_header` 大卡（78px）+ `Presence` 租约徽章行（32px）+ 6 联大 KPI 卡片条（92px）+ 5 子页暗玻璃切换器（46px，旧 `nav_pill_button` 框中框）+ 进入 AuraBot 子页后再叠一层 `render_hero_bar`（58px）= **5–6 层堆叠**！
- **插件（`WorkspaceTab::PluginsHub`）**：顶栏 + 3 态子页签条（40px）+ `render_panel_header` 大卡（84px）+ 4 列大 KPI 卡片（104px）= **4 层堆叠**。
- **团队（`WorkspaceTab::Team`）**：顶栏 + 2 态子页签条（40px）+ `workspace_header` 大卡（84px）+ 4 列大 KPI 卡片（空态全零仍占 104px）= **4 层堆叠**。

**改造总目标**：直接沿用前端仙人 **Tide R2（内页任务构图 + 克制层级）× HORIZON×P3R（单层液璃光学 + 无框光刃导航 + 宽敞 2–3 列展示栅格）** 的空间骨架：
1. **顶部 Chrome 封顶 `<= 2` 层、总高 `<= 94px`（含 46px 全局顶栏）**：合并冗余页头与子页签，消灭所有「大卡片页头 + 独立托盘 + 重复功能横幅」的叠罗汉。
2. **设置/配置类页面全面采用潮汐来信「来信任务」订单式双栏骨架**：左侧 `196–212px` 固定导航目录（`< 860px` 自动降级单行横排/下拉），右侧独立滚动正文区，首屏内容区占比提升至 **`>= 78%`**。
3. **短时反馈与非阻断通知全部迁入 G-059 前景浮层**：绝不在内容流顶部插入会顶跳整页的提示框。
4. **全站统一单层光学与无框光刃语法**：彻底清除遗留的 `nav_pill_button` 框中框、`P3rReload` 切角/圆角混搭、双层冗余嵌套描边。

---

## 二、前端仙人四份核心资产拆解与合规红线

### 2.1 四份资产包的核心吸收点与边界

| 资产包 | 本质与内容物 | 本次桌面端吸收的核心布局/设计规则 | 严禁越界的边界 |
| :--- | :--- | :--- | :--- |
| **01 · 潮汐来信 R2**（3.3.0） | 原生前端更新包、两档角色插画构图、安装校验与恢复规范 | 1. **主次入口尺度分离**：高频主动作唯一突出，次级入口沿统一轴线展开；<br>2. **「去装饰仍成立」的内页任务构图**（见 `example/task-composition.md`）：设置用左目录+右正文+固定动作位；记忆把检索框置顶、索引/图谱沿共轴切入；团队空态给清晰人像/动作提示而非全零大卡墙；<br>3. **外部可选展示字体机制**：环境变量 `AGENT_SOUL_DISPLAY_FONT` 优先，缺省无痛回退系统字体；<br>4. 禁用无由来的椭圆亮暗斑（`G-047`）与重复同义标题（`G-051`）。 | 不搬运原包私有插画二进制与游戏活动素材；不直接复制样例纸白配色覆盖深色旗舰主题，仅迁移空间语法与语义对比纪律。 |
| **02 · HORIZON × P3R 液璃典藏**（v3.0.1） | 原生液璃客户端、18 张 9 旗舰大模型双画风 4K JPG 壁纸、液璃星鲸图标 | 1. **顶栏 HORIZON 无框光刃灵动岛**：全透背景 + 单一居中毛玻璃胶囊 + 2px 底部光刃；<br>2. **单层光学层级（`LG-002`）**：仅最外层主舱开启 `L1StageBackdrop` 模糊且折射 `<= 0.06`；内层业务卡零二次折射，采用高可读磨砂浮雕面（暗色 `alpha >= 196`、亮色 `>= 228`）；<br>3. **全站对称悬空液璃剧场**：默认居中平衡（`1120px`）+ 顶栏一键「居中 ↔ 全宽」+ 左侧安全净空 `>= 64px`（`LG-003`）；<br>4. **栅格纪律（`LG-004`）**：固定 2–3 列等宽、KPI 撑满列宽、空态收成底部紧凑横带、10+ 供应商收成 `30–32px` 紧凑胶囊带、取消简笔画拓扑。 | 18 张壁纸继续按用户本地目录/官方主题商店分发，不把大体积二进制盲目塞入 Rust 源码包；保留 9 大模型正式名 `Gemini / DeepSeek / ChatGPT / Claude / Kimi / Qwen / MiniMax / Grok / GLM`。 |
| **03 · Visual Design Playbook v4** | 完整视觉设计工程方法论（`SKILL.md`、`pitfalls.md` `G-001`–`G-066`、`design-pillars.md`、`styles/*.md`） | 1. **高频工作台铁律**：核心操作区面积 `>= 60%`；<br>2. **字号与对比度红线**：正文 `>= 14px`（行高 `1.5`）、辅助 `>= 12px`、普通文字对比度 `>= 4.5:1`（长读 `>= 7:1`）、大字与焦点环 `>= 3:1`；<br>3. **交互一致性铁律**：`G-051`（消同义重复入口）、`G-052`（去装饰验证构图）、`G-053`（强调色专款专用不淹没选中态）、`G-054`（同用途统一字族控件）、`G-058`（子页深层同口径验收）、`G-059`（短时提示独立前景层不挤缩放）；<br>4. **单调时钟动效**：`160ms` 微反馈、`240–320ms` 面板滑入，严格响应 `MotionMode::Reduced / Off`。 | 不生搬硬套网页 CSS 专属规则到 egui；所有参数以原生窗口实际像素（`1024×680`、`1280×720`、`1440×900`、`1920×940`、`2560×1440`）实测为准。 |
| **04 · Aa 不凡星爵 1.000 字体包** | 单个 TTF 文件（`5d26daa43b46a1562827428.ttf`）及《字体使用说明-禁止商用.txt》 | 仅作为**已获个人许可用户的本机可选题字字体（Display 角色）**参考接入规范。 | **严格合规红线（见 2.2 节）**。 |

### 2.2 `Aa 不凡星爵` 字体授权红线与隔离规范（强制）

经逐字核查《字体使用说明-禁止商用.txt》：
- **许可范围**：Aa 字库公布的免费使用范围**仅限个人学习、研究或欣赏**；明确**禁止**用于付费主题、商业宣传、广告或客户项目；商用须另行取得 Aa 字库正式书面授权。
- **分发限制**：**未授予任何使用权、转授权或分发权**；明确要求**不得转发压缩包、不得公开上传字体、不得将字体嵌入软件分发**。
- **原件指纹**：文件原名 `5d26daa43b46a1562827428.ttf`，SHA-256 为 `B3FBFD3D6E55E4394550AB0D36017DE55F8B441A704777964DBEC7F80C97BB4A`。

**工程落地硬规矩**：
1. **绝对禁止**将该 `.ttf` 文件提交至 Git 仓库、打包进 MIT 发行包、上传至在线主题商店或内嵌进任何 `.soultheme` 压缩包（同步守住 `theme-audit.mjs` 的 `R2_FONT_NON_COMMERCIAL_BLOCKED` 与 `R2_FONT_NO_REDISTRIBUTION_BLOCKED` 门禁）。
2. **仅保留本机运行时可选外部挂载**：沿用 `native/agent-soul-desktop/src/theme_runtime_v11.rs` 中已实现的 `AGENT_SOUL_DISPLAY_FONT` 环境变量白名单探测机制（带 `ttf_parser` + `ab_glyph` 双重 SFNT 安全校验与 24 MiB 上限）。
3. **默认无损回退**：未配置或文件缺失时，展示标题透明回退至已授权/开源替代字体或系统自带字族（`Microsoft YaHei UI` / `Segoe UI`），零报错、零豆腐块。
4. **隐私与日志脱敏**：运行时诊断与导出配置绝不写入用户主机绝对路径，仅报告 `loaded: bool` 与脱敏来源标识（如 `"env:AGENT_SOUL_DISPLAY_FONT"` / `"system-fallback"`）。

---

## 三、全局视觉令牌与布局常数统一规范

所有改造严格在现有 `theme.rs`、`ui_kit.rs`、`soul_gfx/` 基础上收敛，不新增平行的第二套样式系统（遵循 `G-054`）。

### 3.1 间距、圆角、阴影与材质参数表

| 类别 | Token / 位置 | 改造目标参数 | 依据 |
| :--- | :--- | :--- | :--- |
| **基础间距阶梯** | 全站内边距与区块间隙 | 严格采用 `4 / 8 / 12 / 16 / 24px` 五档：`CentralPanel` 非 Stage 页 `inner_margin` 统一 `Margin::symmetric(14, 10)`（原 `16` 略收紧以省纵深）；区块间垂直间距 `10px`（次级控件组 `6px`）；卡片内边距 `12px`（紧凑条 `Margin::symmetric(12, 6)`）。 | `example/tokens.json`、`design-pillars.md` |
| **顶部有效高度预算** | 任意非对话业务页顶部 Chrome（不含 46px 全局顶栏） | **单层合并顶条 `38–44px`**（含标题/子页签/主动作），**硬上限 `<= 48px`**；加上全局顶栏 `46px`（常规 `38px`），页面顶部固定开销总计 **`<= 94px`**（在 `720px` 视口中占比 `<= 13%`，比现状 `48%–58%` 释放 **`+250~320px`** 纵向内容空间！）。 | `design-pillars.md`（内容区 `>= 60%`）、`G-051` |
| **卡片圆角与形状开关** | `theme.rs` `ThemePalette::use_chamfer` / `card_radius` | 1. 液璃系（`HorizonPorcelain` / `HorizonVoid` / `SpatialAstralStudy`）：`use_chamfer = false`，外舱 `18px`，内层业务卡 `12px`，胶囊/芯片 `8px`；<br>2. **修正 `P3rReload` 混搭冲突（`LG-001` / `ST-LG-2`）**：在 `theme.rs:1277` 与 9 角色子主题中，若启用 HORIZON 液璃模式，统一 `use_chamfer = false, card_radius = 14.0, floating_island_chrome = true`（确保全站按钮/弹窗/剧场框统一平滑圆角、零残留切角与 `- //`）；仅当用户在五轴工坊显式切至「战术斜切」材质覆写时才开启 `use_chamfer = true`；<br>3. 宣纸/手账系（`NeoCeladonEditorial` / `SunlitConservatory`）：`use_chamfer = false`，`card_radius = 6–10px`，`0.65px` 乌丝细线；<br>4. `ObsidianPrism` / `AstrolabeLattice`：维持各自专属几何（切角/双细线），全控件读取同一 `tp.use_chamfer`。 | `ST-LG-2`、`LG-001`、`G-025` |
| **光学通透度与模糊层级** | `soul_gfx/mod.rs`、`ui_kit.rs` | 1. **仅 L1 最外层主舱与顶栏灵动岛**开启 `BlurSourceLayer::L1StageBackdrop`，且折射强度硬限 **`refraction_strength <= 0.06`**；<br>2. **所有内层业务卡片**（`block_card`、`themed_glass_card`、`themed_sdf_section`、`studio_card`）强制 `blur_layer = None`、`refraction_strength = 0.0`，使用高可读磨砂浮雕面：**暗色 `alpha >= 196`（推荐 `210–228`），亮色 `alpha >= 228`（推荐 `234–244`）**，配 `1.0px` 发丝边，消灭双层折射水波纹与糊字；<br>3. 去除无意义的「框套框」：合并后的页头条与子页签采用**透明或单一轻轨底面 + 底部 `2px` 细光刃**，禁止在外层玻璃框里再套带描边大胶囊。 | `ST-LG-1`、`ST-LG-3`、`ST-LG-5`、`LG-002`、`G-026` |
| **阴影深度** | `liquid_glass.rs` / `soul_gfx` | 外舱 / 模态弹窗：`shadow_blur = 14.0`（`ambient_alpha <= 0.32`）；内层卡片：`shadow_blur = 4.0–6.0`；导航条/紧凑条：无外投影，仅 `1.0px` 底部分隔发丝线。 | `design-pillars.md`（UI 层级 `<= 4` 级） |
| **字号与排印阶梯** | `theme.rs::type_scale` & `self_check.rs` | 严格保持 `self_check.rs` 铁闸 4（所有代码字面量 `>= 11.0px`、禁 `.strong()` 统一用 `ui_kit::bold_text`）：<br>- 紧凑页头标题：`15.5–16.0px`（`SUBTITLE`）替代笨重的双行 `20px + 12.5px` 卡片；<br>- 正文：`14.0px`（`BODY`，行高 `1.5`）；<br>- 控件/子页签/次级说明：`12.5px`（`CAPTION`）；<br>- 徽章/计数/等宽遥测：`11.5–12.0px`（向 Playbook `12px` 靠拢，同时 100% 满足 `>= 11.0px` 铁闸）。 | `design-pillars.md`、`self_check.rs:2137–2154` |
| **左侧悬浮安全区** | `main.rs:12127` | 维持 `left_safe = 68.0px`（满足 `>= 64px` 要求），且在任意存在左侧常驻悬浮色环的视口统一扣除，绝不遮挡设置左目录、对话会话栏或 AuraBot 侧栏。 | `LG-003`、`G-027` |

### 3.2 新增两大通用减负原语（放入 `ui_kit.rs` 与 `main.rs`）

为彻底消灭全站重复的「厚重页头卡片 + 独立子页签条 + 顶跳内容流的提示条」，在 `ui_kit.rs` 新增两个轻量公共组件供全站复用：

1. **`ui_kit::compact_toolbar_header(...)`（单行合并页头条，高 `36–40px`）**
   - **结构**：单行水平布局（无厚重 `block_card` 14px 上下内边距、无整行冗长营销副标题——原副标题改放标题悬停 `on_hover_text` 提示！）。
   - **左区**：`18px` 图标 + `15.5px` 精炼页名（浅色 `serif_heading`，深色 `bold_text`）+ 极细竖线 `|` + **直接内嵌无框光刃子页签**（单行，选中有轻底雾 + 底部 `2px` 光刃）。
   - **右区**：高频动作微按钮（如刷新、新建、向导，高度 `26–28px`）+ 可选的状态微徽章。
   - **底缘**：单条 `1.0px`（宣纸系 `0.65px`）淡发丝底线。
   - **效果**：将原本「`workspace_header`（86px）+ `subtab_bar`（50px）= **136px**」直接压成 **单行 `40px`**，一举省出 **`~96px`** 且视觉高级感翻倍！

2. **`ui_kit::render_floating_toast_layer(...)`（G-059 独立前景浮层通知）**
   - **位置**：挂载于 `egui::Area::new("global_floating_toast").order(Order::Foreground)`，锚定在视口右下角（底栏上方 `12px`、右侧留白 `16px`），最大宽 `420px`。
   - **行为**：覆盖「复制色值成功」「设置复制提示」「内核版本不一致可折叠轻胶囊」「主题试穿/保存回执」；不占用 `CentralPanel` / `TopBottomPanel` 布局高度，出现与消失时**正文与卡片零像素跳动**（彻底消除 `G-059`）。

---

## 四、逐视图布局差距与可执行改造蓝图（7 大核心视图）

> 所有视图改造遵循统一原则：**零功能删减**、**默认首屏直达核心内容**、**窄屏（`1024×680`）与宽屏（`1440×900` / `2560×1440`）自适应**。

---

### 4.1 全局顶栏、底栏与通知层（`main.rs`）

- **涉及文件与函数**：
  - `native/agent-soul-desktop/src/main.rs`：
    - `render_top_chrome`（L6269）
    - `render_bottom_chrome`（L7999）
    - `render_core_version_mismatch_banner`（L1790–1910）
    - `render_frameless_subtab_bar`（L12963）
    - `compute_theater_content_rect`（L15921）
    - `WorkspaceTab::accent`（L294）
- **当前差距**：
  1. 顶栏灵动岛（46px）本身设计已非常接近 HORIZON×P3R，但右侧塞了 6 个常驻微按钮（主题胶囊 + 纯白极简 + 居中/全宽 + 悬浮桌宠 + 仪表盘 + `···`），在 `1280px` 宽下较拥挤，且 `core_version_mismatch_banner` 一旦出现就会额外吃掉顶部 `38px` 推压全屏（违反 `G-059`）。
  2. `WorkspaceTab::accent()` 中多页共用 `semantic_ok` / `seal_red` 尚可，但 `P3rReload` 下需确保所有高亮主色 100% 源自当前激活角色的 `tp.accent_primary`（`ST-LG-4`），避免混入系统语义蓝。
  3. 居中剧场外框（`main.rs:12134`）在全屏内页仍额外画了一圈描边，叠加内层卡片边框后显得线条偏密。
- **改造蓝图**：
  1. **保留 HORIZON 无框光刃灵动岛为全站唯一顶栏**（`44–46px`）：
     - 中央灵动岛保持：`星鲸标 + AGENTSOUL + 7 主页签（无框轻底雾 + 弹簧滑动底光刃）+ Core 状态呼吸点`。
     - 右侧精简为 **4 枚高辨识微钮**：① 当前主题胶囊（左键开主题中心 / 右键快切肤） ② 居中↔全宽切换 ③ 悬浮桌宠 ④ `···` 更多菜单（将低频的「纯白极简低功耗开关」「Powertools 仪表盘」「刷新 F5」「关窗行为」统一收纳进 `···` 弹层或仅在开启极简/仪表盘时于顶栏显示状态徽章；注：极简模式开启时保留一键退出的高亮叶标，确保零路径增加）。
  2. **重构 `core_version_mismatch_banner`（`G-059`）**：
     - 删除 `TopBottomPanel::top("core_version_mismatch_banner")`；
     - 当内核版本落后/超前时，在顶栏灵动岛右端的 **Core 延迟呼吸点**旁叠加一枚紧凑的琥珀色角标 `v升级`（点击即展开带「一键平滑重启 Core / 检查更新 / 稍后」的轻浮层 popover），**彻底消除整页下移 38px**。
  3. **居中剧场外框减噪（`main.rs:12132–12148`）**：
     - 居中平衡模式下 `THEATER_MAX_WIDTH` 调宽至 `1180.0px`（`1440px` 屏幕下左右各留 `130px` 呼吸壁纸边距，2–3 列卡片更舒展）；
     - 将外框实描边降为极轻 `alpha = 56` 发丝边 + 顶部单条柔和光刃，避免与内部卡片形成双层硬框。
  4. **底栏（`26px`）保持不变**：继续承载当前主题微标、Core 托管状态、关窗停 Core 开关、Web 入口、`Ctrl+K` 指令板与版本更新徽章。

---

### 4.2 设置与主题中心（`settings_panel.rs` + `theme_center.rs`）—— **头号重点改造**

- **涉及文件与函数**：
  - `native/agent-soul-desktop/src/settings_panel.rs`：
    - `render_settings_panel_with_theme_center`（L2773）
    - `render_settings_header`（L3776）
    - `render_settings_subtabs`（L3818）
    - `render_model_core_tab`（L3995）
    - `render_compact_theme_summary_bar`（L4053）
  - `native/agent-soul-desktop/src/theme_center.rs`：
    - `render_theme_center`（L1675）
    - `render_top_four_tab_nav`（L2020）
    - `render_hero_specimen_card`（L2094）
    - `render_filter_and_search_bar`（L3922）
    - `render_flagship_gallery_grid`（L3991）
    - `render_p3r_gold_stage_section`（L4313）
- **当前差距（5 层横幅堆叠重灾区）**：
  1. `settings_panel.rs` 顶部先画 `86px` 的 `workspace_header` 大卡片，再画 `54px` 的 7 项横向子页签条（在 `render_model_core_tab` 里紧接着又画了一层 3 项分段切换条 + 一层 52px 外观摘要条 = **4 层横幅**！）。
  2. 进入 `ThemeCenter` 后，在设置页 2 层之上又叠了 `render_top_four_tab_nav`（带框 4 胶囊，52px）+ `纯白极简低功耗模式` 双行大横幅（88px，与顶栏重复）+ `Hero 标本卡`（~260px，且内含与 4 分页重复的「五维工坊」「打包投稿」按钮）+ `P3R 黄金双栏舞台`（~340px，即使用户选非 P3R 主题也常驻挡路）+ `筛选搜索条`（48px）。
  3. 真正用来挑皮肤的 **11 套旗舰主题大卡画廊**被推到了首屏以下 `900px+`！
- **改造蓝图（沿用潮汐来信「来信任务」订单式左目录 + HORIZON 宽敞画廊）**：

  1. **设置页外壳改为「左侧固定目录 + 右侧独立滚动内容区」（`settings_panel.rs:2773`）**：
     - **宽屏（`avail_w >= 860px`）**：
       - **左目录栏（宽 `196px`，透明轻磨砂单层底，右侧 `1px` 发丝竖线）**：
         - 顶部极简标题：`设置`（`15.5px` Bold）+ 右对齐小图标按钮「刷新」；
         - 7 个设置分类纵向单列排列（行高 `34px`，无外框胶囊，选中态 = **左侧 `3px` 主题色竖光刃 + 轻底雾 `alpha 26`**）：
           1. `模型与核心`（并在其下方缩进展示 3 个二级锚点：`供应商与模型` / `灵魂机制·换气` / `Live2D与桌宠` —— **直接消灭 `render_model_core_tab` 顶部那一层 3 按钮横幅！**）
           2. `主题中心`
           3. `宿主与工作区`
           4. `手机配对`
           5. `灵魂方舟`
           6. `通知与提示音`
           7. `开发者与市场`
         - 左栏底部固定收口区：放置「首启 3 步向导」紧凑按钮（宽 `100%`、高 `30px`）+ 「纯白极简低功耗」紧凑单行开关（Switch，附本机硬件悬停提示）—— **一次消灭 `workspace_header` 大卡片与 `ThemeCenter` 里的 88px 极简模式大横幅，同时所有功能 100% 在场且触手可及！**
       - **右正文区（占用剩余全部 `>= 78%` 宽度，独立 `ScrollArea::vertical`）**：直接进入当前子页内容，顶部零多余横幅！
     - **窄屏（`avail_w < 860px`）**：左目录自动折叠为顶部单行可横向滚动无框光刃页签条（高 `36px`），向导与刷新收为右侧图标按钮。
     - **复制提示条（`settings_panel.rs:2799`）**：迁至全局 G-059 前景浮层 Toast，不再插入正文流顶跳界面。

  2. **主题中心重排为「单行紧凑工具栏 + 首屏直达 2–3 列液璃大卡画廊」（`theme_center.rs:1675`）**：
     - **唯一顶条（单行合并 `40px`，零框中框）**：
       - 左侧：无框光刃 4 分页（`旗舰主题 (11)` / `在线商店` / `五维工坊` / `打包与 PR`），选中态仅轻底雾 + `2px` 底光刃（拆掉 `themed_sdf_section` + `action_pill_button` 框中框）。
       - 中右（仅在 `Flagship11` 时内联显示）：极简筛选芯片（`全部 / 深色 / 浅色`）+ `180px` 紧凑搜索框（**把原 `render_filter_and_search_bar` 48px 独立条直接并入同一行！**宽不足 `< 820px` 时自然折到第二行紧凑排布）。
       - 最右：紧凑图标按钮组（`复制 JSON` / `导入 JSON` / 存在覆写时的 `重置微调`）。
     - **折叠式当前主题摘要条（默认单行 `44px`，点击展开完整 6 色票 + 陪伴立绘预览）**：
       - 将原 `~260px` 的 `render_hero_specimen_card` 收敛为默认 **1 行紧凑状态条（`44px`）**：左端显示当前主题编号 + 徽章 + 名称 + `当前生效/试穿中` + WCAG 徽章 + 6 枚 `14×14px` 迷你可点复制色块；右端放「展开详情/色票」折叠按钮与「P3R 18×4K 舞台」快捷切入按钮（若当前已激活 `P3rReload` 主题，则默认在顶部以可折叠抽屉展示 P3R 9 角色×双画风黄金双栏舞台；若当前为非 P3R 主题，则默认折叠为 1 枚醒目入口胶囊，绝不把 11 套画廊挤出首屏！）。
       - 删除原 Hero 卡中与 4 分页完全重复的「五维深度工坊」「打包投稿与 PR」大按钮（消除 `G-051` 重复入口）。
     - **首屏主角：宽敞 2–3 列液璃大卡画廊（`render_flagship_gallery_grid`）**：
       - 在 `1280×720` 下，顶栏 `46px` + 主题单行顶条 `40px` + 紧凑当前条 `44px` + 间距 `16px` = **`146px`**，**首屏剩余 `548px` 完整呈现出 2 排共 6 张带 16:9 精致场景缩略图的大液璃主题卡！**
       - 卡片栅格遵守 `LG-004`：宽 `>= 860px` 固定 3 列、`>= 540px` 固定 2 列，**严禁按 `row.len()` 拉宽末行**（末行用固定 `card_w` 左对齐，保留呼吸感）；卡片内间距 `12px`、圆角 `12px`（液璃）、内层零二次模糊折射、底面 `alpha >= 206`（暗）/ `234`（亮）。
     - **底部实时试穿控制坞（`render_live_preview_dock`）**：保留仅在 `is_previewing()` 时从底浮起，提供 `保存应用` / `取消还原 (Esc)` 与倒计时，不常驻占位。

  3. **模型与核心子页瘦身（`settings_panel.rs:3995`）**：
     - 删除顶部已移入左侧二级目录的 3 按钮横幅条；
     - 删除顶部重复的 `render_compact_theme_summary_bar`（52px）——因为左侧紧挨着就是「主题中心」目录项；
     - 保留已符合 `LG-004` 的 `32px` 紧凑供应商胶囊流式带 + 同高 `+ 自定义` 按钮，首屏直接完整展现「供应商快选 + Base URL / API Key / 模型配置 + 连通测试 & 保存」。

---

### 4.3 对话工作台（`workspace/`）

- **涉及文件与函数**：
  - `workspace/mod.rs`：`render_chat_panel_with_companion`（L3944）、`render_center_column`（L4543）
  - `workspace/left_rail.rs`：`render_left_rail`（L423）
  - `workspace/composer.rs`：`render_composer`（L141）
  - `workspace/right_inspector.rs`：`render_right_inspector`（L182）
  - `workspace/focus_capsule.rs`：`render_focus_capsule`（L106）
- **当前差距**：
  1. 整体三栏架构（左会话树 + 中正文流 + 右无框陪伴舞台/检查器）非常优秀，也是目前桌面端布局最好的一页；但存在 3 处可向前端仙人靠齐的打磨点：
     - **中栏玻璃双层折射风险**：`workspace/mod.rs:4177, 4279, 4415` 给左栏、中栏、右栏各自开了 `BlurSourceLayer::L1StageBackdrop`，若中栏消息卡片或工具折叠卡内部再开折射或高透明，会在复杂 P3R 壁纸上触发 `ST-LG-1 / LG-002` 文字发糊。
     - **中栏会话顶栏右侧芯片偏密**：同时横排 `预设: xxx`、`PTC: 开/关`、`Zen`、`右翼: 开/关` 4 枚带边框胶囊（窄窗下极易挤压会话标题）。
     - **输入舱底部/顶部附属条**：当待发送队列 + Live Focus + 肺活量水位 + 模型/附件/步数预算同时出现时，输入区垂直膨胀挤占正文流高度。
- **改造蓝图**：
  1. **三栏光学分工（`LG-002`）**：
     - 仅左栏、中栏、右栏的**最外层容器**开启 `L1StageBackdrop` 且 `refraction_strength <= 0.05`；
     - 中栏内部所有消息气泡、代码块、`tool_group` 折叠块、归档只读横幅、输入舱内部卡片强制 `blur_layer = None`、`refraction_strength = 0.0`，采用高对比磨砂净底（暗色 `alpha >= 210`、亮色 `>= 236`），阅读对比度达 `>= 7:1`。
  2. **极简会话顶栏（`38px` 固定高，`workspace/mod.rs:4562`）**：
     - 保留单行极简通栏 + 底部 `0.65–1.0px` 发丝线；
     - 右侧 `预设` 与 `PTC` 合并为轻量无框文字胶囊组（仅选中/激活态显色，常态用 `text_secondary` 无硬边框，减轻视觉噪点，遵循 `G-053`）；`收左栏` / `右翼` / `Zen` 改用 `24×24px` 图标微钮 + 清晰 `on_hover_text`，为会话标题释放至少 `140px` 水平呼吸区。
  3. **输入舱视觉收紧与防挤占（`workspace/composer.rs`）**：
     - `Live Focus` 胶囊仅在 `streaming` 或存在未完成步骤时轻量浮现，步骤清单默认折叠（点击展开限高 `128px`）；
     - 工具按钮（发图/附件/换气/步数预算）收敛至输入舱底行同一水平基线（高 `30px`），发送主按钮保留唯一强调色突出（`G-051` / `G-053`）；P3R 主题保留角色同步流光底边。
  4. **正文阅读列宽**：维持 `760–840px` 杂志级居中正文流，留白两侧舒展，兼顾 25–40 汉字/行的舒适行宽（`design-pillars.md`）。

---

### 4.4 灵境舞台与系统体征（`main.rs` + `live2d.rs` + `panels/vital_panel.rs`）

- **涉及文件与函数**：
  - `main.rs`：`WorkspaceTab::Stage` 分支（L12160–12398）
  - `panels/vital_panel.rs`：`render_vital_panel_with_state`（L70）
- **当前差距**：
  1. 灵境 Live2D 主舞台本身无顶部冗余卡片（全画幅舞台），但切到 `StageSubTab::Vital`（系统体征）时，顶部叠加 `render_frameless_subtab_bar`（40px）+ `vital_panel` 内部的 `workspace_header`（84px）= **2 层重型页头**。
  2. 纯白极简低功耗模式下的灵境提示卡留白舒适，可保持。
- **改造蓝图**：
  1. **灵境主舞台（`StageSubTab::Live2D`）**：延续全画幅无遮挡舞台 + 贴边低打扰 HUD 原则（`design-pillars.md` 全屏舞台规范），保留「纯赏壁纸（`Esc` 退出）」「P3R 01–09 左侧换魂色环」；确保任何 HUD/遥测胶囊不遮挡角色五官与关键轮廓（`G-010` / `G-046`）。
  2. **系统体征子页（`StageSubTab::Vital`）**：将 `render_frameless_subtab_bar` 与 `vital_panel` 的 `workspace_header` 合并为 **1 行 `40px` 的 `compact_toolbar_header`**（左侧 `灵境舞台 | 系统体征` 光刃切换，右侧 `刷新体征` 按钮），下方 KPI 矩阵严格遵循 `LG-004`（显式 `min_width` 等宽撑满、无孤岛卡，数值统一等宽字体 `mono_meta`）。

---

### 4.5 记忆中枢（`main.rs` + `panels/echo_panel.rs` + `cognitive_panel.rs` + `dejavu_panel.rs`）

- **涉及文件与函数**：
  - `main.rs:12463–12493`（`WorkspaceTab::Echo` 分发与 `MemoryViewTab`）
  - `panels/echo_panel.rs:34–235`（`render_echo_panel`、`render_echo_search_subtab`）
  - `panels/cognitive_panel.rs`、`panels/dejavu_panel.rs`
  - `panels/mod.rs:3480–3588`（`render_panel_header`、`render_segmented_glass_bar_wrapped`）
- **当前差距（4–5 层堆叠重灾区）**：
  - `main.rs` 画一层 `MemoryViewTab`（ECHO / 认知演化 / 既视感）→ `echo_panel.rs` 又画一层 `render_panel_header` 大横幅卡片 → 再画一层 `render_segmented_glass_bar_wrapped`（**8 个子页签**全铺顶部，且用旧 `nav_pill_button` 构成框中框！）→ 进入检索子页后还要再画一行 4 路检索引擎卡片。
- **改造蓝图（沿用潮汐来信 `task-composition.md`「主线中段：检索置顶、操作共轴」）**：
  1. **删除 `echo_panel.rs` / `cognitive_panel.rs` / `dejavu_panel.rs` 各自的 84px `render_panel_header` 大卡片**。
  2. **顶部唯一主轴条（`40px` `compact_toolbar_header`）**：
     - 左侧：一级 3 分区无框光刃切换（`ECHO 记忆` / `认知演化` / `既视感`）；
     - 右侧：`同步当前页` 紧凑按钮。
  3. **ECHO 8 子视图改为「左侧 176px 紧凑功能轨 + 右侧主内容区」（宽屏 `>= 860px`；窄屏降级单行无框光刃条）**：
     - 左侧 8 项按使用频率分组：`核心检索`（统一检索、3D 星图、《墨》台账、日记）与 `引擎治理`（HMM 推理、索引同步、存储体检、v3 观测站）；彻底消灭 8 个大胶囊在顶部折成两排的拥挤感和旧 `nav_pill_button` 框中框！
     - **检索页首屏**：顶部直接是合并了「4 路引擎下拉/紧凑芯片 + 搜索输入框 + 立即检索」的**单行超级检索栏（`44px`）**，其下全部空间交给检索结果列表与 `echo_open_drawer` 原文阅读抽屉。
     - **3D 记忆星图**：首屏可获 `>= 82%` 视口高度，密集节点遵循 `blind-review-lessons.md` 复审第 3 轮教训（投影后分散过近节点，标签与选中圈留 4px 避让，空/断连状态不显示假节点）。

---

### 4.6 团队指挥台（`main.rs` + `panels/team_panel.rs` + `panels/committee_panel.rs`）

- **涉及文件与函数**：
  - `main.rs:12440–12462`（`WorkspaceTab::Team`）
  - `panels/team_panel.rs:111–275`（`render_team_panel`）
  - `panels/committee_panel.rs`
- **当前差距**：
  - 顶栏 + `TeamViewTab` 子页签条（40px）+ `workspace_header` 大卡片（84px）+ 4 列大 KPI 卡片（104px）= **4 层堆叠**；且当无运行中团队时，4 张大卡片全部展示 `0`（违反 `LG-004` 与 `task-composition.md` 第 11 行）。
- **改造蓝图（沿用潮汐来信「特殊关卡」与 `LG-004` 摘要纪律）**：
  1. **合并页头与子页签为单行 `40px` `compact_toolbar_header`**：
     - 左侧：`统一指挥台` | `委员会审议` 无框光刃切换；
     - 右侧：`自动刷新: 开/关` 微开关 + `刷新团队` 按钮（直接承接原 `workspace_header` 全部动作）。
  2. **4 列大 KPI 卡片收敛为单行等宽状态摘要条（`38px`，`LG-004`）**：
     - 4 组等宽指标横向紧凑排布：`实例总数 X（活跃 Y）` | `并发分身 W/T` | `DAG 波次 N` | `Attention 告警 K`（等宽字体 `mono_meta`，带状态色微点与清晰标签），**单行即省出 `66px` 且无孤岛感**。
  3. **空态优雅承接（`task-composition.md` + `G-063`）**：
     - 当 `total_teams == 0` 且已加载成功时，不展示空荡荡的左右双栏黑洞，改为居中清爽的空态引导卡（清晰说明「当前 0 个运行中编队」、给出如何在对话中拉起 Swarm/委员会的一键指引）；离线/错误时明确区分「离线/加载失败」而非显示 `0`。

---

### 4.7 灵犀 · 事件与 AuraBot（`events_panel.rs` + `aurabot_ui/mod.rs`）

- **涉及文件与函数**：
  - `events_panel.rs:987–1020`（`render_events_panel`）、`L1197`（`render_panel_banner`）、`L1243`（`render_six_kpi_strip`）、`L1424`（`render_subtab_bar`）
  - `aurabot_ui/mod.rs:90–255`（`render_aurabot_studio`、`render_hero_bar`）
- **当前差距（全站层数最多：5–6 层堆叠！）**：
  - 打开「灵犀」默认进入 `EventsSubTab::AurabotPanel` 时，从上到下竟然叠了 **6 层**：
    1. 全局 `top_nav`（46px）
    2. `events_panel` 的 `workspace_header` 大卡（78px）
    3. `render_presence_lease_badge_strip` 租约徽章行（32px）
    4. `render_six_kpi_strip` 6 联大 KPI 卡片条（92px）
    5. `render_subtab_bar` 5 子页切换条（46px，且仍用旧 `nav_pill_button` 框中框！）
    6. `aurabot_ui::render_hero_bar` 内部又画一层「AuraBot 原生工坊」英雄条（58px）！
  - 结果 AuraBot 原本做得很漂亮的「左 216px 分组导航 + 右画布」被压到半屏以下！
- **改造蓝图**：
  1. **顶部唯一合并顶条（`40px` `compact_toolbar_header`）**：
     - 左侧：直接放 5 个无框光刃子页签（`AuraBot 工坊` / `QQ 一键打通` / `唤醒审批` / `拍板提问` / `事件出站总线`），有待办计数（如 `waker_pending > 0`、`open_q_cnt > 0`）时在页签上直接挂紧凑红/琥珀色数字微标！
     - 右侧：`单通道租约状态微胶囊`（悬停展开 owner/epoch/channel/WS 完整详情，异常时自动高亮展开告警）+ `刷新全部` 按钮。
  2. **6 联大 KPI 卡片条收缩与归位**：
     - **进入 `AuraBot 工坊` 子页时**：直接把 AuraBot 状态整合进其自身的轻量首行（删除外层 6 联 KPI 与冗余 `render_hero_bar` 标题卡，首屏立刻呈现 **左 216px 导航 + 右内容画布**，垂直释放 **`> 240px`**！）。
     - **进入其余 4 个事件子页时**：用单行 `34px` 等宽指标摘要条替代 92px 的 6 联大卡片（`AuraBot 状态 | 唤醒待批 | 待拍板 | 出站队列 | 租约`），保持所有 6 项遥测 100% 可见而不占高。
  3. **彻底拆除 `events_panel.rs:1435` 的 `nav_pill_button` 框中框**，统一改用无框轻底雾 + `2px` 底光刃。

---

### 4.8 插件 · 双核 · 联邦（`main.rs` + `panels/plugins_panel.rs` + `panels/federation_panel.rs`）

- **涉及文件与函数**：
  - `main.rs:11051–11101`（`render_plugins_hub_workspace`）
  - `panels/plugins_panel.rs:99–265`（`render_plugins_panel`）、`L505`（`render_plugins_card_grid`）、`L808`（`render_dualcore_panel`）
  - `panels/federation_panel.rs`
- **当前差距**：
  1. `render_plugins_hub_workspace` 画一层 `render_frameless_subtab_bar`（40px）→ `render_plugins_panel` 又画一层 `render_panel_header` 大卡片（84px）→ 再画一层 4 列带 64px 环形表的大 KPI 卡（104px）= **3 层共 228px**，外加全局顶栏共 4 层。
  2. `plugins_panel.rs` 需同时核查并固化 `LG-004` 栅格纪律（固定列数、末行不拉宽、空态时光机收成底部紧凑横带、双核拓扑采用左右圆角磨砂节点卡 + 平行双轨光纤脉冲 + 居中状态徽章，禁止土星环简笔画）。
- **改造蓝图**：
  1. **顶部唯一合并顶条（`40px` `compact_toolbar_header`）**：
     - 左侧：`微内核插件` | `双核架构` | `联邦网格` 无框光刃切换；
     - 右侧：随子页上下文动态显示操作按钮（插件页：`拍摄时光机快照` + `刷新插件`；双核页：`刷新遥测`；联邦页：`刷新节点`），删除各子页内部的 `render_panel_header` 大卡片。
  2. **插件页 4 列大 KPI 收敛为单行 `44px` 紧凑仪表摘要条**：
     - 左端保留精致的 `28×28px` 迷你环形活跃率徽章 + `活跃/总数（停用·故障）`；
     - 右侧等宽排列 `动态工具 N（MCP M）` | `热挂路由 R` | `时光机快照 S`，直接把插件卡片网格提上首屏！
  3. **插件网格与双核拓扑（`LG-004`）**：
     - 插件网格宽屏固定 3 列、中屏 2 列，按固定 `card_w` 排版绝不拉宽末行单卡；
     - 快照为空时，保持全宽插件网格 + 底部紧凑横带（`36px`）提示「暂无时光机快照 · 点击右上拍摄」；
     - 离线/错误提示走局部诚实状态条或 G-059 前景浮层，绝不让拓扑图缩放跳动（`G-059` 原型教训）。

---

## 五、零功能删减对照核验表

改造前后，每一个 v4.1.1 已有功能入口的精确去向如下（施工验收时逐项打钩）：

| 原功能入口 | 原位置 | 新位置（改造后） | 步数变化 |
| :--- | :--- | :--- | :---: |
| 首启 3 步向导 | `settings_panel.rs` 顶栏大卡片右侧 | 设置左目录栏底部固定按钮（窄屏顶栏右侧图标） | `0` 步（同屏直达） |
| 刷新配置 | `settings_panel.rs` 顶栏大卡片右侧 | 设置左目录栏顶部右对齐图标按钮 | `0` 步（同屏直达） |
| 设置 7 大子页 + 模型页 3 分区 | 两层横向按钮条 | 设置左目录栏 7 主项 + 模型项下 3 二级锚点 | **`-1` 次寻路**（结构一目了然） |
| 纯白极简低功耗模式一键开关 | 顶栏右侧 + 主题中心 88px 大横幅（重复） | 设置左目录栏底部固定开关 + 顶栏 `···` 菜单（开启态在顶栏常驻一键退出叶标） | 去重不减功能 |
| 主题中心 4 大分区（旗舰/商店/5 轴/打包 PR） | 带框 4 胶囊条（框中框） | 主题中心唯一 `40px` 单行无框光刃顶条左侧 | `0` 步 |
| 主题筛选（全部/深/浅）与关键词搜索 | 独立 48px 搜索条 | 并入主题中心 `40px` 顶条中右区 | `0` 步 |
| 复制/导入配置 JSON、重置微调 | 260px Hero 卡底部 | 主题中心 `40px` 顶条最右图标按钮组 | `0` 步 |
| 当前主题 6 色票点击复制 & 陪伴立绘预览 | 260px Hero 卡 | 44px 紧凑当前摘要条（6 色块直接可点复制，点展开看立绘大图） | `0` 步复制 / `1` 击看大图 |
| P3R 18×4K 黄金双栏舞台（含键盘 `↑↓/Tab/Enter`） | 常驻在画廊上方 340px | P3R 主题激活时默认展开可折叠抽屉；非 P3R 时折叠为 1 键入口，键盘快捷键完整保留 | 非 P3R 省 `340px` |
| 实时试穿控制坞（应用/Esc 还原/倒计时） | 主题中心底部 | 原样保留，仅试穿态滑出 | `0` 变化 |
| 内核版本不一致升级/检查更新 | `TopBottomPanel::top`（挤全屏 38px） | 顶栏灵动岛 Core 呼吸点旁高亮角标 + 一键浮层 | 不挤布局、一键直达 |
| 记忆 3×8 全部子视图与检索/星图/抽屉 | 3 层顶部条 | 单行 3 分区顶条 + 左侧 176px 8 项分组轨 + 顶部单行检索栏 | `-2` 层堆叠 |
| 团队指挥台 2 子页 + 自动刷新 + 4 项 KPI | 3 层顶部条 + 4 大卡 | 单行 `40px` 顶条 + 单行 `38px` 摘要条 | 省 `160px` |
| 灵犀 5 子页 + Presence 租约 + 6 项 KPI + AuraBot | 5–6 层堆叠 | 单行 `40px` 顶条（含租约微胶囊与待办徽标）+ AuraBot 直接全高双栏 | 省 `240px+` |
| 插件 3 子页 + 时光机快照 + 4 项 KPI | 3 层顶部条 + 4 大卡 | 单行 `40px` 顶条 + 单行 `44px` 迷你环形摘要条 | 省 `150px` |
| 对话三栏 + Preset/PTC/Zen/Live Focus/Composer | 已有黄金三栏 | 保留全部控件，精简会话顶栏芯片噪点与内层双折射 | `0` 功能减少 |

---

## 六、`self_check.rs` 红线守护与分阶段施工计划

### 6.1 必须 100% 通过的红线闸门

1. **铁闸 1（禁止旧色板常量）**：任何新增/修改代码严禁出现 `palette::UPPER_CASE`，全部消费 `active_palette()` 语义槽。
2. **铁闸 2（禁止浅色白字事故）**：使用 `specular_rim` 作文字色必须带 `is_light` 分支守卫。
3. **铁闸 3（禁止原生丑控件）**：严禁使用 `egui::Slider::`、`Slider::new(`、`egui::DragValue::`、`DragValue::new(`、`egui::ComboBox::`、`ComboBox::from`、`.checkbox(`、`.small_button(`，统一使用 `ui_kit` 规范控件（`toggle_pill_switch`、`interactive_chip`、`action_pill_button`、`styled_dropdown`、`styled_slider`、`styled_stepper`）。
4. **铁闸 4（字号与真粗体）**：严禁 `.strong()`（全部改用 `ui_kit::bold_text`）；所有字号字面量严格 **`>= 11.0`**（推荐微标 `11.5–12.0`、辅助 `12.5`、正文 `14.0`、紧凑标题 `15.5–16.0`）。
5. **对比度与无头自检**：浅色主题（`NeoCeladonEditorial`、`SunlitConservatory`、`HorizonPorcelain`）文本对面板/窗口对比度保持 `>= 7.0:1`，全部 11 旗舰主题 WCAG 门禁 `PASS`，`cargo test` 与 `--self-check` 全绿。
6. **Playbook 整窗与动效验收**：在 `1024×680`（最小窗）、`1280×720`（主流笔记本）、`1440×900`（桌面主屏）三个视口下，逐页验证：
   - 顶部 Chrome 总高 `<= 94px`（含 46px 顶栏），首屏核心内容区面积 `>= 60%`；
   - 触发复制/错误/版本提示时，静态内容坐标零位移（`G-059`）；
   - 关掉壁纸装饰图层后，每页的对象、当前选中、主操作、反馈与返回路径仍 100% 清晰（`G-052`）；
   - `MotionMode::Reduced / Off` 与纯白极简低功耗模式无闪烁、无空转重绘。

### 6.2 推荐分阶段施工顺序（低风险、每波独立可测）

- **Wave A · 基础设施与全局减负（`ui_kit.rs` + `theme.rs` + `main.rs`）**
  - 实现 `ui_kit::compact_toolbar_header` 与 `G-059` 前景浮层 Toast 渲染器；
  - 修正 `theme.rs` 中 `P3rReload` 液璃模式 `use_chamfer` 冲突与 `refraction_strength <= 0.06` 硬上限；
  - 重构 `main.rs` 顶栏右侧精简、`core_version_mismatch_banner` 迁入 Core 状态角标、居中剧场最大宽度 `1180px` 与轻轮廓。
- **Wave B · 头号痛点重构：设置与主题中心（`settings_panel.rs` + `theme_center.rs`）**
  - 设置页落地左 `196px` 固定目录（含模型 3 二级锚点 + 底部向导/极简开关）+ 右独立滚动正文；
  - 主题中心落地单行 `40px` 合并顶条 + `44px` 折叠当前摘要条 + P3R 按需折叠抽屉 + 首屏直达 2–3 列液璃大卡画廊。
- **Wave C · 全站其余业务页统一瘦身（`events_panel.rs` + `aurabot_ui/` + `panels/echo_panel.rs` + `panels/team_panel.rs` + `panels/plugins_panel.rs` + `panels/vital_panel.rs` + `workspace/`）**
  - 灵犀砍掉 6 层叠罗汉（迁入单行顶条 + AuraBot 直接全高双栏）；
  - 记忆落地左 `176px` 8 项功能轨 + 顶部单行检索栏；
  - 团队与插件落地单行 `40px` 顶条 + 单行等宽摘要条 + `LG-004` 栅格/空态修复；
  - 对话工作台收紧会话顶栏与内层光学零二次折射。
- **Wave D · 全量回归与实图验收**
  - 运行 `cargo test --manifest-path native/agent-soul-desktop/Cargo.toml` 与 `--self-check`；
  - 按 `1024×680` / `1280×720` / `1440×900` 逐页实拍验收并核销本规格书第五节功能对照表。
