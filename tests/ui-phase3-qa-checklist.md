# AgentSoul Phase 3 (`v4.5.2` → `v4.5.3` → `v4.6.0`) UI 美学、性能与人工/真机 QA 验收清单

> **文件角色**：Wave C `C4_profiling_and_human_qa` 交付物（`tests/ui-phase3-qa-checklist.md`）  
> **诚实边界声明（Strict Honesty Boundary）**：  
> - **Automated / Headless Verified** 项由自动化门禁与 `--self-check` 无头实测覆盖，必须附带现场命令退出码与实测输出。  
> - **Pending Hardware / Human Verification** 项（真实 OpenGL 3.3 显卡 `144Hz <= 6.944ms` 帧时序抓包、连续 `10s 0Hz` GPU 空载功耗 trace、16 主题 × 8 表面 × `100%–175% DPI` × 25 Web 页 × 15 桌面面板逐页美学走查、读屏器实测、3 秒认知盲测）**严禁由自动化会话代签**，必须由真机硬件与人工评审逐项勾签后方可结项。

---

## 0. 验收总览与前置门禁（Pre-Sign-Off Automated Gates）

| 检查项 | 命令 / 探针 | 预期通过条件 | 当前边界状态 |
|---|---|---|---|
| SSOT 与 DEC-001 令牌一致性 | `node tools/sync-theme-tokens.mjs --check` | 退出码 `0`；`p3r-glm = #34E89E`；`p3r-reload.strokeStrong = #4C74B7` (`surface0-2`) | Automated Gate |
| 主题仓库同步校验 | `node tools/sync-themes-repo.mjs --check` | 退出码 `0`；`25` 套主题（`13` 官方 + `12` 社区） | Automated Gate |
| 设计门禁 v2 | `node tools/ui-design-gate.mjs` | 退出码 `0`（0 fail, 0 warn）；Web/Plugin `>= 11.5px`，Rust `>= 11.0px`，0 未定义 CSS 变量 | Automated Gate |
| 桌面端无头自检 | `.\bin\AgentSoulNative.exe --self-check` | `ok: true`，`version === env!("CARGO_PKG_VERSION")`，`14/14` 检查项全绿（含 `frame_budget_144hz_and_0hz_idle`、`theme_archetypes_and_motion_modes`） | Automated Headless |
| 桌面端 Rust 单测 | `cargo.exe test --manifest-path native/agent-soul-desktop/Cargo.toml` | 0 failed（含 `frame_scheduler`、`frame_profiler`、`self_check`、`ui_motion`、`theme`） | Automated Headless |
| 隐私脱敏门禁 | `node .githooks/privacy-guard.mjs --check-repo` | 退出码 `0`，零个人路径/凭据泄露 | Automated Gate |
| 真实硬件 & 人工逐页验收 | 本清单 §1–§6 逐项实机签名 | 全部签收人填写日期、硬件/DPI 环境与实测值 | **Pending Hardware / Human Verification** |

---

## 1. 16 `ThemeId` × 8 `SurfaceStyle` × 4 `ThemeArchetype` 家族 × `100%–175% DPI`

### 1.1 四大家族架构（`4 + 4 + 3 + 5 = 16` 套 `ThemeId`，零删减）

验收要求：在每套主题下核对视觉辨识度、深/浅色对比度（正文 `>= 4.5:1`，图形描边与 `surface0-2` `>= 3.0:1`）、无白底亮灰伪控件穿帮、无豆腐块乱码、背景图隔离（仅 3 套纯纸墨主题无壁纸：`tide-letter-r2` / `weave-linen-day` / `weave-indigo-night`）。

| # | Code | `ThemeId` 枚举 / Slug | 显示名 | 亮/暗 | `ThemeArchetype` 家族 | 家族核心视觉辨识要点 | 100% DPI | 125% DPI | 150% DPI | 175% DPI | 签收 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | `17` | `IonTide` (`agentsoul-ion`) | ION · 月蝶星潮 | 暗 | `IonFrameless` | 液态折射玻璃 (`<= 0.06`) + Serif 主标题 + 月蝶星潮渐变微光 | [ ] | [ ] | [ ] | [ ] | ____ |
| 2 | `02` | `SpatialAstralStudy` (`spatial-astral-study`) | 星穹液璃 · Astral | 暗 | `IonFrameless` | 20px 液态玻璃 + 居中悬浮灵动岛 + 冰蝶蓝/星纱紫 | [ ] | [ ] | [ ] | [ ] | ____ |
| 3 | `13` | `HorizonPorcelain` (`horizon-porcelain`) | 视界瓷白 · Horizon Porcelain | 亮 | `IonFrameless` | 瓷白晴空液态玻璃 + 深渊钴蓝水墨 + 光学内棱镜高光 | [ ] | [ ] | [ ] | [ ] | ____ |
| 4 | `14` | `HorizonVoid` (`horizon-void`) | 事件视界 · Horizon Void | 暗 | `IonFrameless` | 深空黑洞暗色玻璃 + 极光星环青紫 + 引力透镜细弧 | [ ] | [ ] | [ ] | [ ] | ____ |
| 5 | `12` | `P3rReload` (`p3r-reload`) | P3R ION · Midnight Signal | 暗 | `CharacterTactical` | 斜切钴蓝对角擦除 + `tp.use_chamfer` 单一控制源 + `surface0-2` `#4C74B7` 强描边 (`>=3.0:1`) | [ ] | [ ] | [ ] | [ ] | ____ |
| 6 | `16` | `EndfieldIndustrial` (`endfield-industrial`) | 终末纪元 · Endfield | 暗 | `CharacterTactical` | 24px 微栅格战术快切 + 十字准星 + `[2,14,2,14]` 切角 + `tactical-hud` + 零过冲 `INSTRUMENT_SNAP` | [ ] | [ ] | [ ] | [ ] | ____ |
| 7 | `01` | `ObsidianPrism` (`obsidian-prism`) | 玄曜棱镜 · Prism | 暗 | `CharacterTactical` | 零偏色碳黑 + 翡翠棱镜青 + 45° 非对称斜切角 | [ ] | [ ] | [ ] | [ ] | ____ |
| 8 | `11` | `GeminiStarcat` (`gemini-starcat`) | Gemini 星语猫娘 · Starcat | 暗 | `CharacterTactical` | 深午夜星穹 + 星辉金×蔷薇粉双星轨 + 极光双细线 | [ ] | [ ] | [ ] | [ ] | ____ |
| 9 | `04` | `AbyssalBiolume` (`abyssal-biolume`) | 深海鲸歌 · Abyssal | 暗 | `AtmosphericGlass` | 海渊深蓝阶梯 + 荧光青/电光蓝 + 声呐深度标尺 | [ ] | [ ] | [ ] | [ ] | ____ |
| 10 | `09` | `AstrolabeLattice` (`astrolabe-lattice`) | 星象仪轨 · Astrolabe | 暗 | `AtmosphericGlass` | 皇家深靛 + 6px 菱形切角 + 香槟星金外框与双细线 | [ ] | [ ] | [ ] | [ ] | ____ |
| 11 | `10` | `GoldenDuskStudy` (`golden-dusk-study`) | 暖暮书斋 · Dusk | 暗 | `AtmosphericGlass` | 暖烟紫红磨砂玻璃 + 落日橘金琥珀 + 暖金声波微谱 | [ ] | [ ] | [ ] | [ ] | ____ |
| 12 | `03` | `NeoCeladonEditorial` (`neo-celadon-editorial`) | 天青宋韵 · Celadon | 亮 | `EditorialPaper` | 零模糊纯实底暖宣纸 + `0.5px` 乌丝栏细墨线 + 汝窑青瓷 + 朱砂篆印 (`>=7:1`) | [ ] | [ ] | [ ] | [ ] | ____ |
| 13 | `08` | `SunlitConservatory` (`sunlit-conservatory`) | 白昼温室 · Sunlit | 亮 | `EditorialPaper` | 暖奶油活页纸 + 燕尾彩色书签索引 + 深鼠尾草绿 | [ ] | [ ] | [ ] | [ ] | ____ |
| 14 | `15` | `TideLetterR2` (`tide-letter-r2`) | 潮汐来信 · Tide R2 | 亮 | `EditorialPaper` | 纯纸墨信笺（刻意无壁纸），零模糊阅读排版 | [ ] | [ ] | [ ] | [ ] | ____ |
| 15 | `18` | `WeaveLinenDay` (`weave-linen-day`) | 暖亚麻昼织 · Weave Linen | 亮 | `EditorialPaper` | 纯纸墨昼织（刻意无壁纸），AAA 护眼墨水对比度 | [ ] | [ ] | [ ] | [ ] | ____ |
| 16 | `19` | `WeaveIndigoNight` (`weave-indigo-night`) | 深海靛夜织 · Weave Indigo | 暗 | `EditorialPaper` | 纯纸墨夜织（刻意无壁纸），深靛低眩光长文阅读 | [ ] | [ ] | [ ] | [ ] | ____ |

#### P3R 9 位角色色板与 `DEC-001` 专项核验

- [ ] `p3r-glm` 主强调色严格呈现墨炭翠玉 **`#34E89E`**（Desktop `theme.rs`、Root `themes/p3r-glm/manifest.json`、Web `src/web/themes.html`、SSOT `contracts/theme-tokens-ssot.json` 四端一致，绝不回退旧电青 `#49E6FF`）。
- [ ] 其余 8 位 P3R 角色色板（`gemini`, `deepseek`, `gpt` [浅色], `claude`, `kimi`, `qwen` [浅色], `minimax`, `grok`）均具备 `negativeSpaceColor` 与 `fit: "negative-space"`，且 `deepseek` 与 `glm` 色相清晰区分（蓝通道差值 `>= 60`）。

### 1.2 8 种 `SurfaceStyle` 表面材质矩阵（Desktop & Web 对齐）

| # | `SurfaceStyle` Slug | Desktop `SurfaceStyleOverride` | Web 白名单（`themes.mjs` / `theme-audit.mjs` / `theme-studio.js` / `theme-engine.js`） | 核心视觉门禁要求 | Desktop PASS | Web PASS |
|---|---|---|---|---|---|---|
| 1 | `glass` | `Glass` | 已注册 | 半透明玻璃阶梯，深色无白底亮灰控件 | [ ] | [ ] |
| 2 | `liquid-glass` | `LiquidGlass` | 已注册 | 折射率 `<= 0.06` (`ST-LG-1`)，单层模糊 (`LG-002`) | [ ] | [ ] |
| 3 | `paper` | `Paper` | 已注册 | **零模糊**（Web `backdrop-filter: none`，Desktop `blur_mix = 0.0`） | [ ] | [ ] |
| 4 | `chamfer` | `Chamfer` | 已注册 | 双层 `clip-path` 描边代理（Web）/ `tp.use_chamfer` 单源（Desktop） | [ ] | [ ] |
| 5 | `bookmark` | `Bookmark` | 已注册 | 燕尾/书签索引侧标不遮挡标题文字 | [ ] | [ ] |
| 6 | `double-rim` | `DoubleRim` | 已注册 | 外框 + 内缩双细线间距在 `100%–175% DPI` 下对齐不粘连 | [ ] | [ ] |
| 7 | `solid` | `Solid` | 已注册 | 纯实底无透明混浊，高对比阅读表面 | [ ] | [ ] |
| 8 | `tactical-hud` | `TacticalHud` | 已注册（4 处白名单齐备） | 24px 微栅格 / 分段准星 / 工业角标，不阻断交互点击区 | [ ] | [ ] |

### 1.3 DPI 缩放（`100%` / `125%` / `150%` / `175%`）与字体阶梯走查

- [ ] **100% DPI (`96 dpi`)**：所有卡片边距、圆角、1px 细线锐利，无亚像素模糊或文字裁切。
- [ ] **125% DPI (`120 dpi`)**：灵动岛顶栏、7-Tab 右侧检查器标签、设置子页按钮不折行溢出。
- [ ] **150% DPI (`144 dpi`)**：`font_scale` 调至 `0.85x` 与 `1.35x` 极端档位时，Desktop 字号受 `scaled_px` 保护 `>= 11.5px`，Web 端全量元素 `>= 11.5px`。
- [ ] **175% DPI (`168 dpi`)**：1366×768 与 1920×1080 窗口下，设置向导、命令面板（`Ctrl+K`）、三稿对比栏均无水平溢出或遮挡提交按钮。

---

## 2. 15 桌面业务面板 + 7-Tab 右侧检查器 + 7 `SettingsSubTab`

### 2.1 15 个桌面业务面板（`panels/mod.rs` 100% 保留）

| # | 模块 / 面板 | 所属工作台域 / 入口 | 核心功能与视觉验收要点 | 无头通过 | 真人走查 |
|---|---|---|---|---|---|
| 1 | `vital_panel` | 工作台 / 体征 | 宿主 `Connected` vs `InstalledOnly` vs `NotInstalled` 严格区分，延迟折线与 NA 不显示假 `0` | [x] | [ ] |
| 2 | `echo_panel` | 记忆 / ECHO | `ION_RECALL_SEC (0.32s)` + 非截断 `oneshot_ring_progress (0.64s)` + `Huanqi` 换气手递 + `ECHO-Pulse` | [x] | [ ] |
| 3 | `echo_hmm_panel` | 记忆 / 潜意识聚焦 | HMM 推理轨迹 (`seed` / `spread-1hop`)、ephemeralWeight 展示与确认动作 | [ ] | [ ] |
| 4 | `echo_doctor_panel` | 记忆 / 自检医生 | 记忆库诊断条、损坏/缺失原因显式展示、零静默吞错 | [ ] | [ ] |
| 5 | `echo_v3_observatory` | 记忆 / v3 观测台 | 无过时 `"20 主题"` 旧文案，指标卡与时间线正常交互 | [ ] | [ ] |
| 6 | `pulse_review` | 记忆 / 脉冲复核 | `Durability 1-Hop` 撤回生命周期（`360ms`）+ `blueprint_kpi_strip` | [ ] | [ ] |
| 7 | `dejavu_panel` | 记忆 / 似曾相识 | 连续性记忆卡片与回溯入口，卡片间距与截断正常 | [ ] | [ ] |
| 8 | `team_panel` | 团队 / 群智指挥台 | Swarm 群控、成员状态轮询（working 时刷新，空闲停帧）、`TeamRoomId` 切换 | [x] | [ ] |
| 9 | `chat_room_panel` | 团队 / 协作群聊 | 多智能体消息气泡、发言人角色徽章与滚动性能 | [ ] | [ ] |
| 10 | `committee_panel` | 团队 / 委员会与 DAG | 投票/轮次封板/DAG 节点派发与审计视图 | [ ] | [ ] |
| 11 | `codex_deck_panel` | 团队 / Codex 专家台 | Pool 切换、Diff 抽屉、工具轨迹时间线与流水线控制 | [ ] | [ ] |
| 12 | `cognitive_panel` | 工具 / 认知哨兵 | 认知负载/水位预警卡片与动作按钮正常响应 | [x] | [ ] |
| 13 | `plugins_panel` | 工具 / 扩展与双核 | 插件列表、热启停状态与 `dualcore` 熔断健康视图 | [x] | [ ] |
| 14 | `federation_panel` | 工具 / 联邦协同 | 跨端节点（DSH / Antigravity / QQ）在线态与未读消息收发 | [x] | [ ] |
| 15 | `governance_panel` | 工具 / 治理四账本 | `Constraints / Permissions / Receipts / Audit` 四视图、`v4.5.2` 规则对齐（永久规则零复选框） | [x] | [ ] |

*(另核验主界面 `chat_panel`、`events_panel`、`aurabot_ui`、`settings_panel`、`command_palette` 及 `WorkspaceTab::ALL` [7] / `PrimaryNavDomain::ALL` [3] / `ToolsSubSection::ALL` [4] 全部可切换且零豆腐块。)*

### 2.2 7-Tab 右侧检查器（`workspace/right_inspector.rs`）

- [ ] `DraftReview`（三稿）：甲/乙/丙并排与基准对照切换正常，挂载只读 `v4.5.2` 摘要芯片。
- [ ] `SoulRig`（灵境）：Live2D / `.microrig` 舞台控制与热点交互（摸头/蝴蝶结/戳脸/拍肩）正常。
- [ ] `Artifact`（产物）：代码/文档产物预览高亮与复制动作正常。
- [ ] `Diff`（Diff）：增删行对比色在深/浅 16 套主题下均达标可读。
- [ ] `Media`（媒体）：画廊缩略图、附件绑定与大图预览不拉伸变形。
- [ ] `Telemetry`（遥测）：6 槽位上下文拆解与前缀缓存命中率实时刷新，只读 `v4.5.2` 芯片可见。
- [ ] `Runs`（工程）：工具调用/子任务树执行轨迹折叠展开流畅。

### 2.3 7 个设置子页（`SettingsSubTab::ALL.len() == 7`）

- [ ] `ModelAndCore`（模型与核心配置）：保留 `harness_max_steps` 入口（`120` / `300` / 无限续航）、`toggle_pill_switch`、无旧 `"八曜"` 文案。
- [ ] `ThemeCenter`（主题中心）：16 套主题切换、P3R 9 姐妹选色（含 `p3r-glm = #34E89E`）、4 档 `MotionMode` 与 8 种 `SurfaceStyle` 覆写即时生效。
- [ ] `HostsAndWorkspaces`（5 大平台宿主接入 & 专属工作区）：一键复制 MCP 配置与宿主路径状态准确。
- [ ] `MobilePairing`（手机配对与远程通道）：6 位配对码生成、复制与吊销正常。
- [ ] `SoulArk`（灵魂方舟）：导出、SHA-256 校验、Dry Run 与零凭据泄露认证完整可用。
- [ ] `Notify`（提示音与语音播报）：ION 提示音总开关默认关闭 (`enabled = false`)，修改后重启应用仍从 `desktop-prefs.json` 恢复。
- [ ] `DeveloperEcosystem`（开发者账户与生态）：第 7 子页入口可见可点，布局无错位。

---

## 3. 25 Web `.html` 页面 + 核心路由 + 5 项 Web Shell 对等能力

### 3.1 全部 25 个 `.html` 页面逐页核验（零删除 / 零 Console Error / 零未定义 CSS 变量）

| # | 页面文件 | 验证重点（加载 / 样式 / 字体 `>= 11.5px` / 无 Console 报错） | 签收 | # | 页面文件 | 验证重点（加载 / 样式 / 字体 `>= 11.5px` / 无 Console 报错） | 签收 |
|---|---|---|---|---|---|---|---|
| 1 | `ask.html` | 独立 `ask_user` 问答页面渲染与提交 | [ ] | 14 | `phone.html` | 手机远程连接适配视图 | [ ] |
| 2 | `aurabot.html` | AuraBot 控制台与媒体预览 | [ ] | 15 | `plugins.html` | 插件列表与状态展示 | [ ] |
| 3 | `context.html` | 上下文槽位与记忆装配视图 | [ ] | 16 | `powertools.html` | PowerTools 仪表盘 | [ ] |
| 4 | `dashboard.html` | 总览看板与指标卡片 | [ ] | 17 | `settings.html` | Web 设置页与偏好保存 | [ ] |
| 5 | `diary.html` | 日记阅读（纸墨/深色对比度） | [ ] | 18 | `setup.html` | 引导向导 + **动态主题计数**（无硬编码 `"20 主题"`） | [ ] |
| 6 | `echo.html` | ECHO 检索 + `ECHO-Pulse` 图谱 + `Huanqi` 纪元条带 + `Durability 1-Hop` | [ ] | 19 | `shell.html` | 主壳层 + 5 项对等能力 + `#34E89E` 强调对齐 | [ ] |
| 7 | `events.html` | 实时事件流与过滤 | [ ] | 20 | `sphere.html` | `/sphere` 直达球体视图 + 字体渲染检查 | [ ] |
| 8 | `galaxy.html` | `/galaxy` 直达星系观测 | [ ] | 21 | `status.html` | Core/Kernel 状态自检页面 | [ ] |
| 9 | `galaxy-lab.html` | 星系实验视图 | [ ] | 22 | `themes.html` | `p3r-glm = #34E89E` + 25 主题矩阵展示 | [ ] |
| 10 | `lumen.html` | `/lumen-classic` 经典流明视图可独立访问 | [ ] | 23 | `vital.html` | `/lumen` 指向 `vital.html`（无遮蔽错乱） | [ ] |
| 11 | `organs.html` | 器官/子系统健康面板 | [ ] | 24 | `waker.html` | 唤醒器配置与触发历史 | [ ] |
| 12 | `pairing.html` | 配对码与移动设备管理 | [ ] | 25 | `yantai.html` | 砚台写作/辅助视图 | [ ] |
| 13 | `params.html` | 运行参数与调优面板 | [ ] | | | | |

### 3.2 核心路由与 5 项 Web Shell 对等交互

- [ ] **路由零遮蔽**：`/lumen` -> `vital.html`；`/lumen-classic` -> `lumen.html`；`/galaxy` -> `galaxy.html`；`/sphere` -> `sphere.html`；`/committee` 处理器正常返回。
- [ ] **对等能力 1 (`IonWindowMode`)**：`shell.html` / `shell.js` 支持 `Home` / `Together` / `Focus` 三态切换且视觉层级（背景透明/实底/面板密度）与桌面端一致。
- [ ] **对等能力 2 (Inline `ask_user` Card)**：流式对话中内联交互问答卡片可正常展开、选择与提交。
- [ ] **对等能力 3 (`Live Focus` Bar)**：状态栏实时显示当前聚焦态与活动状态，无布局挤压。
- [ ] **对等能力 4 (Tool Call Collapse)**：工具调用明细默认/点击折叠与展开平滑，长参数不撑破容器。
- [ ] **对等能力 5 (Reasoning Collapse)**：思考/推理过程区块支持折叠与展开，状态切换清晰。
- [ ] **动态主题数对齐**：`shell.js` 与 `setup.html` 显示的主题总数动态来自 `themes.mjs`，无残留 `"20 主题"` 过时文本。

---

## 4. Motion v3、ION 声学与 `v4.5.2` 寄生透镜

### 4.1 Motion v3（5 拍 · 双上限隔离 · 四档降级）

- [ ] **5 拍节拍一致**：`120ms` (`ION_FEEDBACK_SEC`)、`280ms` (`ION_TRANSITION_SEC`)、`320ms` (`ION_RECALL_SEC`)、`420ms` (`ION_COMMIT_SEC`)、`720ms` 标称场景。
- [ ] **双上限隔离**：`oneshot_progress` 在 `Full` 模式下受 `580ms` (`ION_CONCURRENT_CAP_SEC`) 并发硬帽封顶；`oneshot_ring_progress` 运行完整 `640ms` (`ION_RING_SEC`) 星金完成涟漪且永不循环。
- [ ] **错误/取消抢占 (`< 60ms`)**：触发取消或报错时调用 `oneshot_reset_instant`，在 `< 60ms`（目标 `48ms` 内）瞬收至稳态 `1.0` 并停止重绘。
- [ ] **四档降级模式**：
  - `Full`：完整 4 家族曲线（ION 潮汐 `cubic-bezier(0.20,0.75,0.20,1.00)` / Endfield 零过冲 `INSTRUMENT_SNAP` / 宣纸 `INK_WASH` 仅透明度 / P3R 斜切擦除）。
  - `Reduced`：大位移空间几何通道 `0ms` 瞬切，透明度通道 `<= 90ms` 轻淡入（Web `prefers-reduced-motion` 自动对齐）。
  - `Off`：`0ms` 瞬切，`0 repaint`。
  - `LowPowerLite`：纯白极简低功耗模式，强制 `MotionMode::Off`，禁用 `.microrig` / 2K-4K 壁纸 / GLSL 模糊，静息零开销。

### 4.2 ION 声学（默认静音 + 5 枚程序化安全提示音）

- [ ] **默认静音不打扰**：全新配置与启动时 `IonUiAudioConfig.enabled === false`（Desktop 与 Web 一致）。
- [ ] **5 枚提示音独立冷却与完整触发**：`EchoHit` (`490ms`, cooldown `3000ms`)、`MemoryWrite` (`510ms`, `4500ms`)、`StageComplete` (`840ms`, `5000ms`)、`TaskDelivered` (`1560ms`, `12000ms`)、`SoftReminder` (`1130ms`, `30000ms`)。
- [ ] **门控避让 (`IonAudioGate`)**：`FocusMuted`、系统免打扰、TTS `play_hold` 播报期间自动避让；不重叠连播。
- [ ] **原子持久化**：桌面端修改开关后写入 `desktop-prefs.json`，重启应用设置保留。

### 4.3 `v4.5.2` 寄生记忆透镜（严格只读红线）

- [ ] **只读边界 (`grantsPermission: false`)**：记忆检索流、Composer、`right_inspector`、Web `echo.html` / `pulse-review.js` 中的 `ECHO-Pulse`、`Huanqi` 换气纪元、`Durability 1-Hop` (`360ms` 撤回) 均严格为只读观测透镜。
- [ ] **永久规则零复选框（Zero Checkboxes on Permanent Rules）**：`governance_panel` 四账本及 Web `pulse-review.js` 中 `stable` / 永久约束条目 **绝对不渲染任何复选框**；`temporary` / `not_yet_valid` 状态徽章语义准确无误导。

---

## 5. 无障碍（Screen Reader / Keyboard）与 3 秒认知清晰度盲测

### 5.1 键盘导航与读屏器核验（Pending Human Verification）

- [ ] **键盘可达性**：`Tab` / `Shift+Tab` / `Enter` / `Space` / `Esc` / `Ctrl+K` 可完成主要导航、开关切换与弹窗关闭，焦点环在深/浅 16 套主题下均清晰可见（对比度 `>= 3.0:1`）。
- [ ] **读屏器验证（Windows Narrator / NVDA，Web + Desktop）**：
  - Web 页面语义标签（`<main>` / `<nav>` / `<button>` / `aria-label` / `aria-expanded`）可正确朗读 5 项新交互控件（`IonWindowMode`、内联 `ask_user`、Live Focus、工具折叠、推理折叠）。
  - 永久性治理规则不被读屏器误报为可勾选交互项（无 `checkbox` role）。

### 5.2 3 秒认知清晰度盲测（3-Second Comprehension Blind Test）

> **测试方法**：邀请未参与研发的测试者观看截图或实机界面 **3 秒** 后遮盖屏幕，回答以下 4 个问题；连续测试至少 4 个旗舰家族界面（`IonTide`、`EndfieldIndustrial`、`NeoCeladonEditorial`、`P3rReload`）与 Web `shell.html`。

| 盲测对象 | Q1: 当前处于什么工作模式/状态？（如聚焦/对话/运行/错误） | Q2: 主操作按钮/输入框在哪里？ | Q3: 记忆状态/健康度是正常还是异常？ | Q4: 能否区分装饰信息与高优先级告警？ | 通过判定 (`>= 3/4` 清晰即 PASS) |
|---|---|---|---|---|---|
| Desktop `IonTide` (`Home` / `Focus`) | [ ] 清晰 | [ ] 清晰 | [ ] 清晰 | [ ] 清晰 | [ ] PASS / [ ] FAIL |
| Desktop `EndfieldIndustrial` | [ ] 清晰 | [ ] 清晰 | [ ] 清晰 | [ ] 清晰 | [ ] PASS / [ ] FAIL |
| Desktop `NeoCeladonEditorial` | [ ] 清晰 | [ ] 清晰 | [ ] 清晰 | [ ] 清晰 | [ ] PASS / [ ] FAIL |
| Desktop `P3rReload` (`p3r-glm`) | [ ] 清晰 | [ ] 清晰 | [ ] 清晰 | [ ] 清晰 | [ ] PASS / [ ] FAIL |
| Web `shell.html` + `echo.html` | [ ] 清晰 | [ ] 清晰 | [ ] 清晰 | [ ] 清晰 | [ ] PASS / [ ] FAIL |

---

## 6. 真机 OpenGL 3.3 `144Hz`（`<= 6.944ms` P95/P99）与 `10s 0Hz` 空载 Trace 签收表

> **状态**：**Pending Hardware / Human Verification**（自动化无头单测已通过调度器与剖析器契约，但真实显示器刷新率与 OpenGL 3.3 Present 间隔必须由目标硬件实机采集签收，严禁无硬件代签。）

### 6.1 实机采集步骤

1. 在目标 Windows 机器（连接 `>= 144Hz` 显示器或启用独立帧剖析构建）编译运行：
   ```powershell
   $env:AGENTSOUL_FRAME_PROFILER = "1"
   cargo.exe run --release --manifest-path native/agent-soul-desktop/Cargo.toml
   ```
2. **144Hz 交互压测（连续 30 秒）**：在 `IonTide`（液态玻璃）、`P3rReload`（斜切擦除）、`EndfieldIndustrial`（战术微栅格）、`NeoCeladonEditorial`（宣纸）、Tide R2 波形播放与 Live2D 拖拽交互下分别采集 `FrameProfileSummary` 与 GPU PresentMon / NVIDIA FrameView / RenderDoc trace。
3. **10s 0Hz 空载采样（静置 15 秒，取中间连续 10 秒）**：动效落稳后不移动鼠标、无流式输出，确认桌面进程 CPU 占用接近 `0%`、GPU 3D/Render 唤醒为 `0`、`static_repaint_count == 0`、`idle_10s_zero_wakeups == true`。

### 6.2 硬件实机签收记录表

| 测试场景 | 目标预算 / 门槛 | 实测 `CPU P50` | 实测 `CPU P95` | 实测 `CPU P99` | 实测 `Interval P95` | 实测 `Interval P99` | `static_repaint_count` | 判定 |
|---|---|---|---|---|---|---|---|---|
| 144Hz 拖拽 + 弹簧交互 (`IonTide`) | `P95/P99 <= 6.944ms` | ____ ms | ____ ms | ____ ms | ____ ms | ____ ms | ____ | [ ] PASS |
| 144Hz 对角斜切 + 切换 (`P3rReload`) | `P95/P99 <= 6.944ms` | ____ ms | ____ ms | ____ ms | ____ ms | ____ ms | ____ | [ ] PASS |
| 144Hz 战术微栅格切换 (`EndfieldIndustrial`) | `P95/P99 <= 6.944ms` | ____ ms | ____ ms | ____ ms | ____ ms | ____ ms | ____ | [ ] PASS |
| 144Hz 纸墨滚动 (`NeoCeladonEditorial`) | `P95/P99 <= 6.944ms` | ____ ms | ____ ms | ____ ms | ____ ms | ____ ms | ____ | [ ] PASS |
| Tide R2 波形池化交互（零每帧堆分配抖动） | `P95/P99 <= 6.944ms` | ____ ms | ____ ms | ____ ms | ____ ms | ____ ms | ____ | [ ] PASS |
| 连续 `10s` 空载静置（全家族各 1 次） | `0Hz` 零重绘 (`static_repaint == 0`, CPU `<0.2%`) | ____ ms | N/A | N/A | `0` 次唤醒 | `0` 次唤醒 | `0` | [ ] PASS |

---

## 7. 最终人工与硬件签收栏（Sign-Off）

| 字段 | 填写内容 |
|---|---|
| 测试机器硬件（CPU / GPU / 显存 / 显示器刷新率 / OS Build） | `Pending Hardware Verification` |
| 自动化无头门禁结果（`sync-theme-tokens` / `ui-design-gate` / `cargo test` / `--self-check`） | 见交付门禁实测报告 |
| 人工与真机走查签收人 | `Pending Human Verification` |
| 签收日期（UTC+8） | `____-__-__` |
| 遗留问题 / 备注 | ____________________________________________________ |
