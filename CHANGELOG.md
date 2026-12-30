## [4.6.5-preview.2] — 跨会话接续与记忆十项全能 S2

- ECHO 支持同源、同工作区的跨会话原件补查。本机直接对话按当前问题核实唯一标识与明确别称，保留首条原话和原有弃答。
- OneChat 的「找依据」支持从当前草稿查找较早的原话。用户选择后，发送和工具执行前仍要重验来源。
- 统一官方历史稳定标签的下载选包，保留自定义源的分支检查。修正旧记忆治理报告的单路向量标签。
- [记忆十项全能 S2](https://agentsoul.ink/benchmarks) 提供均衡题库、可复核原话与两种配置的对照。二进制反射弧仍在独立试验。
- [预览说明](docs/releases/release-notes-4.6.5-preview.2.md)

## [4.6.5-preview.1] — 三级外观与 OneChat 本地预览

- 分离界面预设、主题与壁纸，统一经典工作台、Tide R2 和 ION 的适配规范。
- 增加 OneChat、有限持续任务、可撤回的上下文引文和万我智库。换气重新核对结构化原话。
- 核对运行包和客户端构建输入，完善安装失败回退。性能和跨端协作仍在验证。
- [本地预览说明](docs/releases/release-notes-4.6.5-preview.1.md)

## [4.6.4] — 长任务与记忆校验

- 《墨》检索、最新状态和按号打开使用一致的 SQLite 来源，明确区分空库、不可用与旧账本退役。
- 实时同步按构建轮次回收临时文件，失败不伪造成功。修复首个调用与后来请求争用同步权的问题。
- 换气支持后台核查、工具归档、对话摘录和版本复核。长任务取消传递至摘要生成阶段，失败以匿名计数留下依据。
- 群聊更正先核对发言人与原话的绑定。更正数值时保留独立限制。混合发言不采用主要接收者的身份。
- 更正按实际失去支持的证明分支传播，冷回顾按页接续，原文抽屉允许在同会话补查。ION 统一呈现真实读数与等待状态。
- 增加[记忆十项全能](benchmarks/decathlon/README.md)及完整离线记录。详见[发行说明](docs/releases/release-notes-4.6.4.md)。

## [4.6.2] — 预发 / 待提交（Pre-release · Pending Commit）

AgentSoul v4.6.2（预发 / 待提交状态，汇总 Wave 1–5 已落地改动与实测战果；未 `git commit` / `push`）：

- **稳定性与安全加固（Wave 1–2）**：Rust 内核路径校验/重复指针字节预算/`busy_timeout`/16MiB 限制；Node `echo-query-worker` 非丢弃与阶段耗时遥测、`echo-vector-cache` 双检、只读 `audit-meta-sqlite-bloat.mjs`；Rust 桌面端 CJK/UTF-8 切片 panic 清零与零 prod unwrap/expect/panic。
- **多线程性能加速与统一管辖（Wave 3）**：Node 有界 `CpuWorkerPool`（`SharedArrayBuffer` 零拷贝，DOT/NORM 提速 **3.3×–4.9×**）；Rust 内核 `spawn_blocking` + 零自旋 `ComputePool` 并行化（提速 **1.64×–3.70×**）；桌面端有界缩略图/聊天图片解码池、VM 实时画面 `spawn_blocking` 与星图零分配搜索；AuraBot 统一收归 `harnessRuntime.runTurn()` 并接通 ECHO/Huanqi 研究算子与脱敏守恒。
- **工程闭环与回归清零（Wave 4）**：`loop.mjs` 失败工具透传 `stderr`/`stdout`/`output`、实测 `providerInputTokens` 回填（缺失保 `null`）、`tiered` 分层按需工具路由与 `tool_activate_group`（146 工具开局 schema token `30,011 → 3,146`，直降 **`-89.52%`**）；假开关清零与字段级 `hotReload` 单源同步；Rust `api.rs` 仅 `404` 回退、跨语言契约对齐与 kernel `0w/0e`；恢复 `src/acp-server/extensions.mjs` 加固实现与 `deriveAutoTitle` 导出。
- **150 轮极端模糊 ECHO 大库实验 & 6 维 Harness 极限压测**：2,590 条记忆 × 35 天 × 150 轮（`errors=0`，`totalMs P50=47ms / P95=84ms`，`cacheHitRatio avg=87.6% / peak=94.14%`，有效记忆/对抗探针 `26/33 = 78.8%`、`staleTrap=0`、七大高难对抗组 `19/19`）；6 维 Harness 极限压测 **`6/6 PASS`**。
- **5 项 P0–P1 收口修复（复测 `5/5 PASS`）**：新增 `src/memory/v4-self-echo-sync.mjs` 原生 `v4-self` 会话开箱自动同步 `echo_words`/`echo_words_fts`；`stripPromptWrappers` 查询端元指令前缀剥离（消除闲聊误推与 `blindspotTopic` 污染）；HuanQi 负净释放硬拦截（`skippedReason: 'no-net-savings'`）；`maxSteps` 触顶无工具强制收尾（杜绝空回复）；`providerInputTokens` 三处同步实时回填（4 轮实测 `27649 / 28893 / 29058 / 27618`）。
- 完整预发说明见 [docs/releases/release-notes-4.6.2.md](docs/releases/release-notes-4.6.2.md)。

## [4.6.1] — 2026-12-24

AgentSoul v4.6.1（干净 UI 全面打磨 + 双显卡独显 PE 导出与闪退根治 + Web 25 页门禁加固版）：

- **双显卡独显路由与闪退根治**：
  - `native/agent-soul-desktop/src/main.rs` 与 `build.rs` 新增 `#[used] #[no_mangle] pub static NvOptimusEnablement = 1`、`AmdPowerXpressRequestHighPerformance = 1`，并在 MSVC 链接参数显式写入 `/EXPORT:...,DATA`，根治双显卡笔记本误落到 2019 年老 Intel UHD 630 集显驱动 `ig9icd64.dll` 导致 `0xC0000005` 闪退的问题（PE 导出表实测双符号 `FOUND`）。
  - `main.rs` 启动首行安装全局 `std::panic::set_hook` 写入 `data/logs/desktop-crash.log`（兜底 `%LOCALAPPDATA%\AgentSoul\desktop-crash.log`，2MB 自动轮转 `.log.old`），`run_native` 错误同样落盘，零环境变量与令牌泄露。
  - `soul_gfx/gl_state.rs` 新增一次性 `DEFAULT_FBO_SAMPLES` 缓存；`soul_gfx/blur_cache.rs` 增加 `<2px` 早退并在默认 FBO 多采样/未知时统一走 1:1 `NEAREST` resolve（弃用危险的跨尺寸 `LINEAR` blit 试错路径）；`soul_gfx/stencil.rs` 与 `soul_gfx/aesthetics.rs` 增加 `vp`/`clip` 零/负尺寸早退。
  - `settings_panel/model_profiles.rs` 消除生产无条件 `.unwrap()`；`ui_kit.rs`、`theme_center.rs`、`theme_runtime_v11.rs` 在 hex 切片前校验 `!hex.is_ascii()`；`theme.rs` 与 `theme_runtime_v11.rs` 为 `Bold`/`Serif`/`Display` 空链补齐 `Proportional` 回退保底；`api.rs` 恢复只读 GET/HEAD 走 `cfg.current_token()` 安全边界。
- **桌面端干净 UI 全面打磨（保 144Hz / 0Hz）**：
  - `ui_assets.rs` 首页 `ZenWallpaper` 智能右移让位至 `(0.94, 0.685)`，避免遮挡左侧问候文字与人物面部/猫耳；`theme_center.rs` 移除外层双层斜切重复绘制，`p3r_wipe_duration` 遵循 `MotionMode`，并补充 Endfield 壁纸回退。
  - `soul_gfx/mod.rs` 恢复内层卡片默认不启用二次 L1 模糊（守住 144Hz 带宽），并去除 `Paper`/`DoubleRim` 多余内缩双细线与粗糙噪点；15 个业务面板完成窄屏 4→2 列响应式退让与 `<11.5px` 硬编码字号收尾；`theme.rs` 保留 P3R 九角色自身切角/圆角人格差异。
- **Web 端 25 页洁净 UI 与 5 条新设计门禁**：
  - `src/web/shared/theme-surfaces.css` 移除 `feTurbulence` 噪点；`src/web/shared/tokens.css` 浅色 `--as-scrim-*` alpha 降至 `<= 0.50`；`onyx.css`、`public/update-center.js`、`shared/theme-studio.js` 收敛至共享字体变量；14 个旧 HTML 页清除 `'Lanxi-'` 与 body `monospace` 并补齐 `960px`/`680px` 响应式断点（修正 `waker.html` 无效 `--amber` 引用）。
  - `tools/ui-design-gate.mjs` 新增 5 条门禁规则：`WEB-NO-FE-TURBULENCE`、`WEB-NO-LANXI-FONT`、`WEB-NO-BODY-MONOSPACE`、`WEB-LIGHT-SCRIM-ALPHA`、`WEB-LEGACY-RESPONSIVE`。
- 完整升级说明见 [docs/releases/release-notes-4.6.1.md](docs/releases/release-notes-4.6.1.md)。

## [4.6.0] — 2026-12-24

AgentSoul v4.6.0（Phase 3 Wave C 收官版本：ION Style v3.0 四大家族全量分化、Web Shell 五项交互对等、巨型文件渐进拆分、`144Hz`/`0Hz` 性能剖析探针、全量遗产口吻清理与 Unified Benchmark v4.0 同步验证）：

- **ION Style v3.0 四大家族全量分化与 Tide R2 零分配缓冲池**：
  - `native/agent-soul-desktop/src/theme.rs` 与 `theme_center.rs` 落地四大家族（`IonFrameless` 液态折射玻璃、`CharacterTactical` 24px 微栅格战术快切、`EditorialPaper` 零模糊纯色宣纸、`P3rReload` 斜切钴蓝对角擦除）显著语法分化；保持 `P3rReload` `tp.use_chamfer` 单一控制源与 `DEC-001`（`p3r-glm = #34E89E`）单测守护。
  - `native/agent-soul-desktop/src/tide_r2.rs` 完成每帧 `Vec` 分配池化（65 点弧线与 `31×64` 波形缓存复用）。
- **Web Shell 五项桌面交互对等与动态主题计数**：
  - `src/web/shell.html` 与 `src/web/shared/shell.js` 补齐桌面端五大核心交互能力对等：`IonWindowMode`（`Home / Together / Focus` 三态窗口模式）、内联 `ask_user` 交互卡、`Live Focus` 实时状态栏、工具调用折叠与推理过程折叠。
  - 清除 `src/web/shared/shell.js` 与 `src/web/setup.html` 遗留硬编码 `"20 主题"` 文案，改为从 `src/web/themes.mjs` 动态读取注册表真实主题数。
- **桌面端巨型文件渐进模块化拆分（零公共接口回归）**：
  - 将 `main.rs`（`src/app/`）、`workspace/mod.rs`（`chat_header` / `huanqi_feedback` / `modals` / `render_message` / `session_frames` / `welcome` / `tests`）、`settings_panel.rs`（`settings_panel/` 子模块目录）与 `panels/echo_panel.rs`（`panels/echo_panel/` 子模块目录）渐进拆解为高内聚子模块，100% 保留既有公共接口、`SettingsSubTab::ALL` `[Self; 7]` 与 `--self-check` 契约。
- **`144Hz`/`0Hz` 性能剖析探针、结构化 QA 清单与遗留口径清理**：
  - `frame_scheduler.rs`、`frame_profiler.rs` 与 `self_check.rs` 接入 `144Hz` P95/P99 帧预算（`<= 6.944ms`）与连续 `10s 0Hz` 空载零唤醒剖析断言，并扩展无头多主题/降级档位（`Full` / `Reduced` / `Off` / `LowPowerLite`）渲染校验；同步产出 `tests/ui-phase3-qa-checklist.md`（明确区分自动化门禁与 **Pending Hardware / Human Verification** 实机/人工验收边界）。
  - 全面清理桌面源码注释/提示、指南文档及 `README.md` 中的过时计数与旧术语（`"12 套"` -> `"16 套"`、`"20 主题"` -> `"16 套原生 / 25 套全量主题"`、`"七曜"`/`"八曜"`/`"十二曜"` -> 主题/旗舰主题），保持 16 `ThemeId` / 8 `SurfaceStyle` / 15 面板 / 7 检查器分页 / 25 Web 页面 100% 遗产守恒。
- 完整升级说明见 [docs/releases/release-notes-4.6.0.md](docs/releases/release-notes-4.6.0.md)。

## [4.5.3] — 2026-12-24

AgentSoul v4.5.3（Phase 3 Wave A + Wave B 升级版：SSOT 令牌单源化、`DEC-001` 防漂移、Motion v3.0 与声学持久化、休眠视觉原语唤醒、`v4.5.2` 寄生记忆透镜与 25 套主题清单全量对齐）：

- **主题 SSOT 单源化、`DEC-001` 与 25 套主题清单对齐**：
  - 建立仓库内单源契约 `contracts/theme-tokens-ssot.json` 与同步校验器 `tools/sync-theme-tokens.mjs`，确定性生成 `native/agent-soul-desktop/src/ion_tokens.rs` 与 `src/web/themes/agentsoul-ion/ion.tokens.css`；`DEC-001` 锁定 `p3r-glm` 主强调色为 `#34E89E`，`p3r-reload` `surface0-2` 派生描边 `strokeStrong` 升级为 `#4C74B7`（WCAG 2.1 AA >= 3.0:1）。
  - 为 `p3r-reload` 与 9 套 P3R 角色主题 manifest 补齐 `backdrop.fit: "negative-space"` 与 `negativeSpaceColor`；补齐 4 套桌面独占主题静态 manifest（`tide-letter-r2`、`endfield-industrial`（`surface.style: "tactical-hud"`）、`weave-linen-day`、`weave-indigo-night`），刷新 `themes/registry.json` 至 **25 套主题（13 官方 + 12 社区）** 并加固 `tools/sync-themes-repo.mjs` 防覆盖保护。
  - 升级 `tools/ui-design-gate.mjs` 至 v2（`>= 11.5px` 跨 `px/rem/em/pt` 与插件 `.mjs` 扫描、未定义 CSS 变量零容忍、`DEC-001` 与 SSOT token drift 校验）；修复 `src/web/server.mjs` `/lumen`、`/lumen-classic`、`/galaxy`、`/sphere`、`/committee` 路由对齐与 `settings_panel.rs` 7 分页及旧文案清理。
- **Motion v3.0、休眠宝石唤醒与 ION 声学持久化**：
  - `native/agent-soul-desktop/src/ui_motion.rs` 新增 `ION_TRANSITION_SEC (0.28s)` 与无截断专用环动画采样 `oneshot_ring_progress`（承载 `ION_RING_SEC 0.64s` 与 `ION_RECALL_SEC 0.32s`，保持通用并发 `oneshot_progress` 的 `0.58s` 上限封顶），并接入 `oneshot_reset_instant`（`< 60ms` 错误/取消抢占复位）。
  - 唤醒 `soul_gfx/aesthetics.rs` 与 `ui_kit.rs` 休眠原语（`paint_rack_focus_scrim`、`paint_horizon_island_lightblade`、`paint_composer_role_beam`、`section_header`、`primary_button`、`blueprint_kpi_strip`），替换 `composer.rs` 硬编码时长并保持 `0Hz` 空闲静止守恒。
  - 桌面端 `notify/service.rs` 与 `config.rs` 接入默认静音 ION 事件轻音（`IonUiAudioConfig.enabled = false` + `IonAudioGate` + `desktop-prefs.json` 原子持久化）；Web 端新建 `src/web/shared/ion-motion-v3.css` 并同步 `notify-client.js` / `notify-settings.js` 声学对等。
- **`v4.5.2` 寄生记忆透镜（严格 `grantsPermission: false`）**：
  - 桌面端（`panels/{mod,echo_panel,pulse_review,governance_panel}.rs`、`workspace/right_inspector.rs`）与 Web 端（`src/web/echo.html`、`src/web/shared/pulse-review.js`）挂载有界 `ECHO-Pulse` 图谱、`Huanqi` 换气纪元条带、`Durability 1-Hop` 撤回生命周期与四账本治理只读视图，永久性规则严格零复选框。
- 完整升级说明见 [docs/releases/release-notes-4.5.3.md](docs/releases/release-notes-4.5.3.md)。

## [4.5.2] — 2026-12-24

AgentSoul v4.5.2（数理内核增量加固版：新增三个仅依赖 `node:crypto` 的零外部依赖叶子模块，统一透传导出，保持既有调用路径 100% 向后兼容）：

- **ECHO-Pulse 有界投影算子（`src/memory/echo-pulse-projection.mjs`）**：
  - 实现定理 1–4 对应的投影与校验算子（`projectEchoPulseAtlas` / `verifyEchoPulseProjection` 等 12 项导出），覆盖 13 组门禁编号（`GATE_00`–`GATE_12`）共 20 项 Fail-Closed 不变量校验、`supplementEdges` 无损节点/边双分区、`JSON.stringify` 无碰撞有向多重键、交换结合重边归并、Pass 1 同象限锁槽 + Pass 2 `(priorityBucket, canonicalId)`、隐私保护 `redactedReviewCount`（不泄露 `permission_denied` ID）与可选 `expectedLedgerFrozen` 绑定。
  - 封口红队 MINOR：`GATE_01_INVALID_LIMITS` 强校验 `proj.limits`（`maxVisible` `1..32`、`maxPerQuadrant` `1..8` 整数）；`GATE_10_SPILLOVER_ORDER_VIOLATION` 强校验 `pulseSummary.spilloverReviewIds` 原始数组顺序严格符合规范序。
  - 经 `src/memory/echo-pulse-review.mjs` 末尾透传导出 `projectEchoPulseAtlas`、`verifyEchoPulseProjection`（未修改既有行）。
- **Huanqi 传递谱系门控与代际去重状态机（`src/memory/huanqi/lineage-epoch-guard.mjs`）**：
  - 实现定理 5–6（`sha256RawBytes`、`sha256LfHex`、`createCountReadsProxy`、`verifyDerivationLineage`、`transitionCompactionEpoch`、`verifyCompactionTransition`），单读标量与 `parts`/`parents` 数组快照防止 TOCTOU，`createCountReadsProxy` 补齐 `concat`、`toReversed`、`toSorted`、`toSpliced`、`with`、`toString`、`toLocaleString` 与 `ownKeys` 读数捕获。
  - `src/memory/huanqi/dsb-packer.mjs` 新增可选向后兼容接线 `filterCandidatesByLineage` 与 `opts.lineageRecords`（未传时行为零变化；传入时同步过滤/重映射 `couplings`、`pairCouplings`、`atomicGroups` 并附带 `lineageRejected` 与 `metrics.lineageRejectedCount`），并引入 `pickFirstNonNullishKey` 修复 `remapPairCouplingsList` 对 `null ?? fallback` 端点主键的错位问题。
  - `src/memory/huanqi/context-compiler.mjs` 保留既有 `reconcileHandoff` 不变，新增 `reconcileCompactionEpochHandoff`；`src/memory/huanqi/index.mjs` 新增 `export * from './lineage-epoch-guard.mjs';`。
- **耐久度格偏序局部遮蔽层与 1-Hop 派生级联失效句柄（`src/memory/echo-durability-handles.mjs`）**：
  - 实现定理 7–8（`DURABILITY_LEVELS`、`resolveDurabilityOverlay`、`createDerivedHandleRegistry`）：对 `r.id`/`sourceId` 等标识统一 `.trim()`，严拒 `stable + overlay_partly`、`temporary + assert`、无效遮蔽目标、非字符串/空白/稀疏 `targets` 与不可 `structuredClone` 值（冻结返回 `invalid_value`）；采用原始字节 SHA-256 区分 CRLF/LF、`rev` 严格单调递增、`withdrawn` 不可逆、错 `targetScope`/`NaN`/`now < issuedAt` 返回拒绝状态且不误删句柄（防 DoS）、禁 2-hop 再派生、测试注入钩子不暴露，返回值深冻结且 `grantsPermission: false` 为不可写不可配置 data descriptor。
  - 经 `src/memory/echo-proof.mjs` 末尾透传导出（未修改既有行）。
- **零回指叶子约束、Wave 1 实测与已知边界**：
  - 三个新增核心模块均仅导入 `node:crypto`，零外部依赖，零回指 `echo-kernel.mjs` 或 `context-manager.mjs`；不含任何闭源模板源码拷贝与隐私数据。
  - Wave 1 独立红队验收实测：`v452` 新测试 **28/28**（`echo-pulse-projection` 8、`durability-handles` 8、`huanqi-lineage-epoch` 12）、对应回归 **37/37**（`v440-proof-and-competition` 8、`v451-echo-math-core` 15、`v4-w3-dsb-packer` 6、`v330-ccp-focus-manifest` 8），合计 **65/65 PASS**；`node .githooks/privacy-guard.mjs --check-repo` 通过（2,709 tracked / 2,556 text / 153 binary skipped）。全量回归与 Wave 2 终审结果见 [docs/releases/release-notes-4.5.2.md](docs/releases/release-notes-4.5.2.md)（待终审核对）。
  - 已知非阻塞边界：`echo-pulse-projection.mjs` `GATE_01` 尚未拒绝原型继承的 `limits` 属性（数值范围仍受严格约束）；`echo-durability-handles.mjs` 中 `Map`/`Set` 值经 `Object.freeze` 无法冻结内部条目。两者均不构成安全或数理不变量绕过。

## [4.5.0] — 2026-12-22

AgentSoul v4.5.0（全栈重构升级版：ECHO 4.5 事件世界数理内核 × Swarm v2 蜂群深度融合 × ION 三态桌面工作台 × 手机端 0.5.0 FFI 21 × 四层基准全绿）：

- **ECHO 4.5 事件世界数理内核（Read-Only Sidecar，严守 $\pi_1(R,M)=R$ 零掉点铁律）**：
  - 落地零外部依赖数理内核 `src/memory/echo-event-worlds.mjs`、`src/memory/echo-causal-bounds.mjs`、`src/memory/echo-event-sidecar.mjs` 与 `benchmarks/v45/`（12,096 STN 闭包 + 110,592 因果尖界穷举 18/18 PASS），输出严格只读事件世界/因果区间/身份未决诊断，不篡改原有召回排序与正文。
  - 完成 P0/P1 战略薄层接线：中文长查询词法放宽（`src/db/echo-lexical-expansion.mjs`，默认关闭，按需 `AGENT_SOUL_ECHO_LEXICAL_EXPAND=1` 启用）、防回声标记与自然旁白静默阈值、`soul_echo_topic_card` 只读 MCP 话题卡（fail-closed `ctx.authorized` / `ctx.viewer` 隔离）、`spoken`/`attempt` 外发台账对账边界。
  - 根治多源检索 `ECHO_INDEX_STALE / generation-mismatch`（`src/db/echo.mjs` 按源暴露 `generationsBySource`）、修复 Issue `#71`/`#38`/`#33`。
- **Swarm v2 蜂群协作系统深度融合（后端 + 原生桌面端一体化）**：
  - `plugins/soul-swarm/`（v0.6.0）与 `src/team/{team-hub,team-http}.mjs` 原生落地：严格单调 `#seq` 留言板（`since`/`seqs` 增量与精确拉取）、轻量多频道隔离（`channels.json`）、成员四态状态机（`waiting / working / stopped / killed` + `away` 暂离兼容 PR #69）与 `@mention` 零空转门铃、结构化 `plan.json` 总览与 SSE 推送、Verifier 独立红队守门闭环 + `[done]`/`[stall]` 静默破僵看门狗、保留上下文热切模型 `switchModel` 与 3 套内置红队编排模板（`author-verifier` / `parallel-feature` / `research-review`），全面强制回环 + `X-Soul-Token` + `SOUL_READONLY` + 委员会密封门禁。
  - 桌面端 `native/agent-soul-desktop/src/{models,api,panels/team_panel}.rs` 原生接入 Swarm v2 Plan 总览卡、成员四态/敲门/唤醒/热切模控制、多频道 `#seq` 增量留言板与红队模板启动器。
- **桌面端工作台重塑 × ION 04 三态 × JOUSKA 记忆治理 × 现场缺陷清零**：
  - 落地 `IonWindowMode`（`Home / Together / Focus` + `Alt+F` 切换 + 原子写入 `desktop-prefs.json`）与 `tools/sync-ion-tokens.mjs` 26 色单源同步；工作台新增 1280/960 响应式断点、「继续上次」一键续作、项目/轮次/组别/版本四级轻索引、三稿并排评选与区域批注、发送失败保草稿一键重试、设置项模糊搜索与可撤销保存条，对齐 PR #78 33 步聚光灯指引锚点；落地 JOUSKA 记忆三段回执（已记住/待确认/已遗忘）、ECHO 事件旁注卡与四类治理台账。
  - 根治 v4.3.3 **P3R 18 张 4K 壁纸重启重置**（两端同步补齐 `p3rCastId` / `p3rWallpaperSlug`）、根治 **4.4.0 换气假成功**（`huanqi-routes.mjs` / `shell.html` / 自适应安全分批 `tryAdaptiveSafeBatchFallback`）、响应 **Issue #80** Responses 隐式前缀缓存边界诊断与保护、根治桌面端 **#72** IME 退格吃字（vendored `egui-winit` 补丁）、**#70** 托盘退出唤醒、**#68** 圆桌时区标识、**#67** Swarm 终态优先、**#65** Starcat/Live2D 闪烁与 **#74** 供应商空清单自愈。
  - 全量合流社区 PR `#69`/`#73`/`#75`/`#76`/`#77`/`#78`/`#79` 及 `origin/dev`（含手机端 0.5.0 Android/iOS/HarmonyOS FFI 21、`chat-room`、`Harness Project Execution Layer`、`Soul VM`/`live-voice`，情绪六维模块保持默认静默）。
- **四层记忆系统基准实测与独立红队守门验收**：
  - 层 1 单测与数理引擎 **102/102 PASS**；层 2 8,326 题保真回归 **6/6 IRON RULE PASS**（`2,757 → 2,758`，`lostHits = 0`，`changedPointers = 0`，`changedScores = 0`）；层 3 Unified Benchmark v4.0 六赛道 0 回归（T4 本地治理 5 项全 100%，120Q E2E `59.17%`，`reasoningOutputsObserved = 0`；T3-208 生产精确路径词法放宽 `+12.50 pp`）；层 4 240 轮长程换气压测 **8/8 Hard Gates PASS**（`protocol400Errors = 0`，崩溃恢复 100%）。
  - 完整升级说明见 [docs/releases/release-notes-4.5.0.md](docs/releases/release-notes-4.5.0.md)。

## [4.4.0] — 2026-12-21

- ECHO 分开记录话题相关度、关系证据和实际送达。核对主体、事件、时间、单位及片段外的关联线索。自然语言推断默认给出核实提示，保留片段和来源。
- 记忆反射弧可在当前受支持的工具回合核对已交付的原件。图脉冲在问题改变时撤下失去依据的旧解释。已撤销的决定不靠摘要重复重新生效。
- WebUI、Windows 原生桌面与 Android 增加约定复核。电脑管理共享和修订，手机在本地检查草稿并等待同步回执。
- 换气优先核验原始来源与现行状态。贡献估计、策略竞争、冷记忆轮转及主动提醒的增量检验分别保留可复查记录。
- 新增[技术报告](docs/v4/echo-huanqi-4.4.md)、[逐题复盘](docs/v4/echo-44-review-77.md)与[效果及限制](docs/v4/echo-44-evidence-audit.md)。实验性强制拦截损伤了部分正常送达，未默认启用。

## [4.3.3] — 2026-12-20

**ION · 月蝶星潮** 成为 Windows、Android 和官网的新默认主题。月蝶发饰、银鲸腰针和六颗裙星贯穿三端，原有主题编号保持稳定。

- 桌面端新增 17 号主题、2K 壁纸、透明舞台立绘和恢复默认入口。原有配色、阅读降暗、低功耗和 P3R 壁纸继续可用。
- Android 新增横竖屏画面、月蝶发饰和裙星触控反馈。现在会单独记住主动选择的「跟随系统明暗」。旧版未记录这个选项的用户，升级后可在外观设置重新选择。
- 官网首页可以试听六音，展开改址示例可以对照新旧通知。已有主题选择优先，动效遵循减少动效设置。
- 灵境将空海景与单人立绘分开。桌面端统一悬浮导航、卡片、输入栏和选中反馈，修正边缘阴影造成的面板错位。小窗口可以切换会话栏和右翼。
- 桌面首条消息、排队任务及图片跟随对应会话。Web 控制台修复窄屏抽屉遮挡、跨会话草稿和异步返回覆盖。
- ECHO 默认自适应检索，有向信息继承核对结构化约束、陈述归属与状态变更。证据充分时跳过向量搜索，候选模式中向量分数不作事实依据。
- HMM 和反射弧在送出前核对来源及门牌，避免重复、过期与未获预算的冷页回流。超长重试只提交成功轮次的回页。
- 针对所问的时间、数量、端口和版本等信息核对原句。相关片段不能支持具体值时，只给待核实线索。
- 没有活跃认识卡时，既视感跳过自动预热。BGE 计算移到独立本地进程，默认使用单线程 CPU，也可显式选择设备。
- 换气摘要通过保真校验才写入，VCTX 折叠复用特征与摘要校验，不再为每次候选选择反复处理整批文本。
- 修复同维模型误复用查询向量、Elastic 建库与检索档位不一致、限定来源检索被其他来源挤出、插件界面静态文件缺失和只读启动产生持久状态等问题。
- 返回上一个话题时重新累计有效证据。图脉冲和反射弧核对实际可见的摘录，长材料覆盖不足时要求回查。对于已能按名称定位的请求，可选用 `AGENT_SOUL_ECHO_VECTOR_BUDGET=focused` 减少语义查询。
- [推送阈值与成本推演](docs/echo-4.3.3-decision-frontier.md) · [本版验收与 4.3.4 计划](docs/releases/4.3.3-acceptance.md)
- [审计与基准复现](docs/echo-4.3.3-evidence-audit.md) · [完整升级说明](docs/releases/release-notes-4.3.3.md)

## [4.3.2] — 2026-12-19

AgentSoul v4.3.2（正式稳定版，同步发布至 `ASstable` 与 `v4main`，附带 Android 手机端 `AgentSoul-Mobile-4.3.2-universal.apk`）：

- **ECHO × 换气有向信息继承数理内核（GPT-MAX Math Kernel）与 17 系统同尺突破**：
  - 新建零外部依赖数理内核 `src/memory/echo-information-inheritance.mjs` 与形式化研究文档 `docs/echo-huanqi-directed-inheritance-math.md`、`docs/echo-math-deep-research/`，并在 `src/db/echo-adaptive-fusion.mjs`、`src/db/echo-hybrid-search.mjs` 与 `src/agent/context-manager.mjs` 全面实装：落地有向查询覆盖 $I(Q \to D)$ 与三态演进测度 $C = (C_{\text{con}}, C_{\text{cor}}, C_{\text{sup}})$（解救千单元长文档埋针查询，严守零覆盖永不加分与废止候选永不反转）、有向继承去重打包与换气压缩保真门控（`applyHuanqiCompactionFidelityGate` + `CONSERVATION_ANCHORS_HEADER`，自动捕获丢失路径/指标/错误码并挂回主源 `seq` 锚点）；
  - 强化高负载 ECHO 检索与增量同步稳定性（`src/db/echo-integrity.mjs`、`src/db/echo-query-worker.mjs`、`src/web/echo-query-http.mjs`、`src/organs/echo-live.mjs`、`tools/echo-v4-sync.mjs`），解决 FTS 超时退化与增量追加恢复边界问题；
  - 共享 BGE-512d 17 系统同尺实测（`v43-cn-ecosystem-academic-report.json`，16 款外部竞品字节零改动）：**六维综合能力指数升至 `69.24%`（#1 / 17，领先第 2 名 `+21.78 pp`）**、**T1 LongMemEval `R@5 = 85.38%`（`Hit@5 = 95.00%`, `MRR = 80.29%`，登顶全场第一）**、**T2 LoCoMo `Core R@5 = 58.82%`（较 v4.3.0 `+7.71 pp`）**、**T4 `R@5 = 98.44%` / `StaleSup = 93.75%` / `NegTop1 = 100.00%`**、**T5 `R@8 = 53.61%`**、**T6 `54Q = 87.04%` / `WholePaper = 98.06%`**、**120Q E2E `57.50%`（`AbsF1 = 52.63%`）**、**中位 P95 延迟收敛至 `61.71 ms`**；
- **自研多语种弹性本地向量底座 `ECHO-Qwen3-Elastic-Public`（Matryoshka 1024d / 512d / 256d / 128d）与独立旗舰实测**：
  - 全链打通 `tools/echo-embed.mjs`、`src/memory/echo-embedder-manager.mjs`、`src/db/model-downloader.mjs` 与硬件自适应一键下载工具 `tools/fetch-echo-qwen3-elastic.mjs`，支持 4 档弹性 ONNX 权重（`tier-mobile-lite` 14L INT8 / `tier-balanced-q4` 28L Q4 / `tier-standard-int8` 28L INT8 / `tier-flagship-fp16` 28L FP16）从官方 GitHub Releases 受控拉取与 SHA-256 校验，保持安装包 0 体积增量与双底座物理隔离无缝回落；
  - 独立分轨旗舰评测（`v432-elastic-flagship-report.json`，同冻结语料、同种子、同 `deepseek-v4.1-flash` `thinking=off`, `T=0`，0 错误、0 私有数据、0 基准泄漏，不混入共享 BGE 主榜）：**`28L INT8 512d Matryoshka` 旗舰推荐档**取得**六维指数 `71.41%`（`+2.17 pp`）**、**120Q E2E `63.33%`（`+5.83 pp`，95% CI `[55.0%, 71.7%]`）**、**E2E 拒答 F1 `56.34%`（误拒率降至 `29.59%`）**、**T1 `R@5 = 90.88%`（`Hit@5 = 97.50%`）**、**T2 `Core R@5 = 73.68%`（`+14.86 pp`, `MRR = 65.22%`）**、**T5 `R@8 = 61.41%`**、**T6 WholePaper `98.06%`**、**中位 P95 `43.59 ms`（提速 29.4%）**；同模型 `1024d`（`71.29%` / `E2E 60.83%` / `66.13 ms`）与 `256d`（`71.01%` / `E2E 61.67%` / **`T5 R@8 = 62.85%`** / `57.15 ms`）验证 Matryoshka 降维高保真；同步更新学术论文 `docs/v4/echo-v43-academic-benchmark-paper.md` 与三张瓷白出版级大图；
- **双轨版本更新检测与设置中心（Stable / Preview Dual-Channel Updater）**：
  - 新建零外部依赖 `src/update/dual-channel-updater.mjs`、`src/web/public/update-center.js` 与桌面原生模块 `native/agent-soul-desktop/src/updater_ui.rs`：支持严格 SemVer 2.0.0 比较、三源容错拉取（`agentsoul.ink/version.json` → `/api/releases-channels` → GitHub Releases）、`<dataDir>/update-prefs.json` 原子持久化（默认仅稳定轨，可随时开关预览版更新检测）、`GET/POST /api/update/{prefs,check,dismiss}` 路由及非侵入式 `[稳定版]`/`[预览版]` 更新弹窗与版本忽略；
- **开发者账号、插件工坊（Plugin Workshop）全链路与插件热加载隔离加固**：
  - 扩展 `src/web/dev-account-http.mjs` 与 `src/harness/package-publisher.mjs`：贯通开发者注册申请、审批登录自动解锁开发者模式、本地隐私预检与规范化 Manifest、一键投稿至插件工坊审批队列、以及 SHA-256 校验安全安装（严格 DPAPI/Vault 凭据托管 + 回环 + `X-Soul-Token` + 只读门禁）；
  - 加固 `src/kernel/plugin-host.mjs`：引入 staging 隔离加载、逃逸相对 import 自动改写为绝对 `file://` URL、`package.json` ESM 语义保持、`node_modules` junction 零复制挂载及加载失败 100% 清理回收；
- **AuraBot / QQ 分身慢响应、群生图吞图与租约掉线全链路根治（Wave 11）**：
  - 依据取证诊断 `docs/aurabot-v432-diagnosis.md` 全面闭环 7 项生产根因：`src/aurabot/adapter/native-runtime.mjs` 新增按 `chatKey` 隔离的串行队列 `enqueueChatTurn`、QQ 社交预算上限（群聊 `42K` / 私聊 `56K`、`compactWatermarkRatio=0.72`）与重复历史去重、150s 总预算 + **28s 出图后快速收尾看门狗**、降级路径保图与非 ASCII 文件名自动切安全 ASCII 副本、真实 `token_usage` / `cachedTokens` 事件流统计；
  - `src/presence/{config,lease,http,coordination-bridge}.mjs` 与 `src/aurabot/qq-connect.mjs` 落地零锁零写盘快速验租 `verifyActiveLease()`、易失状态原子写跳过同步 `fsyncSync` 并容忍 Windows 瞬态 `EPERM/EBUSY` 重试、出站图片 `file://` 拒收后受控 `base64://`（4MB 护栏 + 压缩钩子，严守 `unconfirmed` 墓碑绝不重试）以及指数退避 + 僵尸 socket 心跳自愈 `createWsReconnectWatchdog`；
- **重型开发工作区原语（Heavy-Dev Harness）、首次引导与 Companion 原生适配层**：
  - 新建 `src/harness/heavy-dev-tools.mjs` 并接入 Harness 工具链：提供真实 Git 根目录探测（含 Windows 缺 PATH 寻址 `git.exe`）、零 shell 拼接白名单测试门 `harness_run_test_gate`（屏蔽危险注入标志）、无污染本地检查点与显式确认回滚 `harness_git_checkpoint` 及重启排空自检 `harness_core_readiness`；
  - 加固首次引导与认证体验（`src/web/auth.mjs`、`src/web/setup.html`、`src/web/shared/api.js`、`native/agent-soul-desktop/src/setup_wizard.rs`）：支持磁盘 Token 热重载与前端自动续刷、集成弹性向量模型硬件推荐与一键安装；
  - 新增独立零副作用 Companion / Zhixin v0.1 原生适配包 `src/companion/`（多角色作用域记忆、场景状态机、边界净化 Prompt 组装与预设路由，默认零挂载、100% 保持原版桌面单用户行为）。

## [4.3.1] — 2026-12-17

AgentSoul v4.3.1（正式稳定版，同步发布至 `ASstable` 与 `v4main`，附带 Android 手机端 `AgentSoul-Mobile-4.3.1-universal.apk`）：

- **ECHO v4.3.1 五大纯数理通用检索升级与 17 系统同尺全量复测突破**：
  - 新建纯数理模块 `src/db/echo-adaptive-fusion.mjs`：落地通道分布信息熵与稳健 $Z$-score 锐度自适应融合（`computeChannelSharpness` / `adaptChannelWeights`）、高熵噪声半径动态收缩、120+ 通用英文停用词表与无前缀截断 IDF 保留、双字段精确表层 + 折价轻词干 BM25F（`scoreDualFieldBm25f`）与严格单调永不饱和 `BM25 × IDF-Coord` 重排；
  - `src/db/echo-hybrid-search.mjs` 与 `src/db/echo-temporal.mjs` 贯通缺失 `overlap` 契约兜底、基于分布 $Z$-score 的多路共振与 CRAG 校准、以及中英文广义序数时间锚点（含中文数字至 999）因果可见性截断 `filterByOrdinalVisibility`（回归测试 70/70 + 图自检 19/19 PASS）；
  - 同尺 17 系统学术复测（共享 ONNX `BAAI/bge-small-zh-v1.5` 512d + SSLL `deepseek-v4.1-flash` `thinking=off`, `T=0`）：**T1 LongMemEval `R@5` `68.29% → 82.87%`（+14.58 pp，登顶全场第 1，Hit@5 95.00%）**、**T5 BEAM 100K `R@8` `46.83% → 53.61%`（+6.78 pp）**、**T6 120Q E2E `60% → 75%`（+15 pp 断层第 1）**、**120Q E2E 拒答 F1 `53.16% → 55.56%`（登顶全场第 1）**、**误拒率 `36.73% → 30.61%`（全场最低）**、**六维综合指数 `67.91% → 68.93%`（领先第 2 名扩大至 +21.47 pp）**，并同步更新学术论文 `docs/v4/echo-v43-academic-benchmark-paper.md` 与三张瓷白出版级大图；
- **第 13 旗舰主题「终末纪元 · Endfield」超级美化、2K 纯血 P3R 专属壁纸与电影级华丽切屏**：
  - 绑定 2K 纯血 P3R 硬边赛璐珞终末纪元专属壁纸（`native/agent-soul-desktop/assets/v22/endfield-p3r.jpg` & `wallpapers/p3r-4k/style2/endfield_p3r.jpg`，人物面部黄金避让构图 + 四周战术暗角护栏），并在主题中心新增「终末纪元 P3R」一键切换芯片；
  - 将第 13 主题切屏特效升级为 420ms 三阶段「终末地 × P3R 战术光幕切屏」（45° 工业亮黄×电光青双刃快门 + 警戒斜纹 → 24pt 点阵波纹 + 四象限准星 + 扇区代号角标 → `INSTRUMENT_SNAP` 阻尼锁止并 100% 回归 **0Hz 静止守恒**）；精修 `TacticalHud` 双轨斜切描边与 `EndfieldTelemetry` 10 段矢量电平条并加固 GLSL 330 Core（桌面单测 475/475 PASS，0 warnings）；
- **AgentSoul Core 响应速度与长程繁忙稳定性深度强化**：
  - 新建 `src/util/event-loop-guard.mjs`（原生 `monitorEventLoopDelay` 零唤醒开销），为 `GET/HEAD /api/health` 建立内外双层毫秒快车道（`GET P95=1.23ms`, `HEAD P95=0.01ms`），取消 SSE `/api/turn` 5 分钟默认强杀并补齐 15s `: keepalive` 心跳保活，大容器发消息改走 `readHeader()` 彻底免整读（`store.load=0`）；
  - 全异步 `SessionStore.listAsync()` + 单飞行去重 + 静态热缓存 + `tailSeqCache` + 写穿 `listCache`，高并发繁忙 RTT `P95` 降 **79.0%**、`P99` 降 **84.9%**，长程 320 轮提速 **3.7×**（`SessionStore` 提速 **7.3×**），全部内存缓存有界封顶且 CUA 多跳隔离零退化，SQLite WAL 增设 64MiB 上限与自动 `PASSIVE` checkpoint（压测与回归 41/41 PASS）。

## [4.3.0] — 2026-12-17

AgentSoul v4.3.0（正式稳定版，同步发布至 `ASstable` 与 `v4main`，附带 Android 手机端 `AgentSoul-Mobile-4.3.0-universal.apk`）：

- **Computer Use 全会话权限打通与 AuraBot / 灵犀断电自愈加固**：
  - **Computer Use 权威安全域透传**：`src/agent/loop.mjs` 与 `src/harness/session-runtime.mjs` 新增权威 `resolveTurnSecurityContext`，放通全部本机受信任 Soul 会话（桌面 `s_*`、Web 回环、ACP 本地、团队子任务），并在 `presets.mjs`（`SOCIAL_READONLY_DENY`）、`aurabot/adapter/native-runtime.mjs`（QQ 群聊 + 私聊）、`presence/envelope.mjs`、`ptc-runtime.mjs` 四层物理屏蔽全部 7 个 `soul_cua_*` 工具；`core-entry.mjs` 解除标准权限普通窗口无人审批 10 分钟死锁，支付/密码/注册表/提权窗口保持 100% 硬拦（回归与真机 Windows UIA 实测 59/59 PASS）；
  - **AuraBot / 灵犀防断电全零租约自愈**：`src/presence/config.mjs` `atomicWriteFile` 增加 `fs.fsyncSync(fd)` 落盘保障，`src/presence/lease.mjs` 对 NTFS 断电产生的全 `0x00` 易失租约文件自动隔离自愈，同时对非全零篡改严格保持 `503 LEASE_STORE_CORRUPT` fail-closed；
- **17 系统国内与国际主流记忆插件论文级同尺全量实测（`deepseek-v4.1-flash` `thinking=off` + 共享 `BAAI/bge-small-zh-v1.5` 512d）**：
  - 完整拉取并真实跑通 11 款最新国内外开源记忆插件（含 `jiunian920/dsh-local-memory v2.0.0`、`FuRongJun-1999/dsh-memory` 灵枢 `v0.12.1`、`EternalNight996/memory-eternal v0.61.25`、`slow-stack/mneme v0.18.1`、`Phant0Meow/dsh-meow-memory v0.35.0`、`diqierjia/StrataGate-AgentMemory v0.4.19`、`omdsh-dev/dsh-mnemon v0.5.70`、`CortexReach/memory-lancedb-pro v1.1.0-beta.11`、`agentscope-ai/ReMe v0.4.3`、`zilliztech/memsearch v0.4.30`、`aiming-lab/SimpleMem`）+ 5 基线 + `ECHO v4.3`，完成 2,040 次统一底模主答 + 489 次盲审，归档学术论文报告 `docs/v4/echo-v43-academic-benchmark-paper.md` 与类帕累托/多维雷达/综合排名三张出版级图表（`ECHO v4.3` 六维综合指数 `67.91%` 断层居首，领先第二名 `+20.45 pp`）；
- **Android 手机版正式 APK 发布（`dev.agentsoul.mobile` `v4.3.0`）**：
  - 产出 `AgentSoul-Mobile-4.3.0-universal.apk`（`arm64-v8a` + `x86_64` 双 ABI，内嵌 UniFFI Rust 核心 `libsoul_ffi.so`，16KB 页对齐 `0x4000`，0 本机路径泄露，APK v2/v3 签名验真）；

- **正确性三洞精确闭环与 ECHO×换气单一代际预算账户**：
  - **统一 fail-closed 来源身份谓词**：`src/db/echo-signed-rerank.mjs` 落地 `normalizeScope` / `sameSupersessionScope` / `resolveScopedAlias`，覆盖全部指针/ID/账本多跳链入口与 `tryAddEdge` 最终守门，彻底消除跨来源绕回、`mo_ledger_supersede` 来源免检与缺失来源别名误绑；
  - **四时间双时态切片 + 默认主线 Tarjan SCC 拓扑序**：`src/db/echo-temporal.mjs` 新增 `(v, τ, g)` `visibleAt` / `resolveBitemporal` 三态解析（带 `originalIndex → visibleIndex` 严格映射、保留目标来源声明与标准化 `conflicts` 四时间元数据）；`echo-signed-rerank.mjs` 默认主线先运行 Tarjan SCC（含自环识别），仅对无环合法边执行数值抑制与 Kahn 严格拓扑线性化且保持原始 `evidenceScore` 不变；
  - **单一代际预算账户与 4 步 Round-Trip**：`src/vctx/budget-arbiter.mjs`、`src/vctx/corpus-ptr.mjs`、`src/agent/context-manager.mjs`、`src/agent/loop.mjs`、`src/memory/echo-kernel.mjs` 与 `src/memory/huanqi/{working-set,context-compiler}.mjs` 贯通单轮不可变 `generationId`（真实 `tokenizerId` 计费、完整计入 `toolsTokens` 与协议封装、`C_p ≤ singlePageTokens` 硬限、序列化复算与 `INFEASIBLE_HARD_BUDGET` 真实费用证书、延迟至压缩与最终结算后一次性提交 `activePtrs`、回页强制 `verifyPtrEpochBinding` 验签内容哈希与代际），并锁死 v3 换气常青退路契约。
- **ECHO v4.3 纯数理统一内核、算法极限引擎与六臂预注册消融**：
  - **独立纯函数关系算子（`src/db/echo-relational-operator.mjs`）**：处处连续软门 `directionalSoftGate`、100-Hub 零连坐局部 $\sqrt{\deg_C(j)}$ 阻尼 + 次随机行列交替封顶（$P_{ij} = K_{ij} / \max(\kappa_{\mathrm{out}}, \sum_k K_{ik})$）、查询条件化无折返消息传播（严格 $L_1$ 收缩界 $\|m^r - m^\star\|_1 \le \frac{\gamma}{1-\gamma}\Delta_r$）、前 12 保护席位与边际竞争 $G(T \mid Y)$；
  - **明鉴在线增量 $O(nK)$ 历史回连**：`src/db/echo-graph.mjs` & `echo-graph-builder.mjs` 新增按 `(echo_source_id, source_epoch, from_ptr, to_ptr, edge_kind)` 物理隔离的 `historical_bridge` 表，零 LLM 倒序回查建边（每条候选评估数 $\le 32$）；
  - **CRAG 四态分离 + 可选轻派生线索层 + dSB 原子组同态**：`src/db/echo-hybrid-search.mjs` 拆出 `ANSWER` / `NEEDS_VERIFICATION` / `ABSTAIN_NO_EVIDENCE` / `CONFLICT_UNRESOLVED`（兼容旧版 `verdict`/`decision`），严格消费双时态有效证据池，并内置默认关闭的轻派生线索层（严守仅门牌路由、必回源原文）；`dsb-packer.mjs` 支持原子充分证据组全员同态交付与序列化后整组同步撤销；
  - **三大极限数理模块**：新建 `src/db/echo-residual-hop.mjs`（MGS2 正交残差二跳 + 6 维证据校准 + 单调子模覆盖）、`src/db/echo-structural-anchors.mjs`（100% 领域无关的双通道公式 `rawCanonical + ASTSkeleton` + 表格行列结构键 + 同文档引文共指屏障 + 6 域 BM25F + 无隐藏顺序 Kahn/Beam/2-opt 局部路径重建）、`src/memory/echo-offline-rsi.mjs`（簇级三分零泄漏 + 封闭白名单防安全参数绕过 + Maurer-Pontil 经验 Bernstein / PAC-Bayes 晋级门 + `lockedHoldout` 防重解封 + 原子落盘回滚），并在 `working-set.mjs` 落地工作集新颖度 $\nu(q \mid H)$ 与 Schmitt 双阈值滞回防振荡；
  - **六臂预注册消融**：`benchmarks/v3/echo-ablation-runner.mjs` 新增 `runEchoSixArmAblation`（`A0` 真 pre-SCC 基线 + `A1..A5`，锁死 `H=6` 与强制预注册 SHA-256 校验，保留旧 `runEchoAblation` 零破坏）。
- **Unified Benchmark v4.0（3,000 题国际六赛道 + 整篇真实 arXiv 论文无文件纯记忆重拼）与同尺开源竞品框架**：
  - `benchmarks/v4/` 完整落地 3,000 题六赛道编译器、冻结语料校验器（`T1 LongMemEval 500 + T2 LoCoMo 1,986 + T3 CN-CausalChain 300 + T4 Golden 80 + T5 BEAM 100K 80 + T6 Paper-Reconstruct 54`）、真闭包防作弊沙箱 + 全文接地评测器（RFC `4 完整五维指标）与同尺开源竞品框架（`rank-bm25 0.2.2` / `qdrant-client 1.20.1` / `mem0ai 2.2.1` 共享真实 `BAAI/bge-small-zh-v1.5` 512d 本地向量）；
  - 100% 通用学术骨架同尺实测（`v4-competitors-final-430.json`）：T6 整篇论文无文件重拼 **5 维综合 `98.06%`**（覆盖 / `C_micro` / `FullRec` `100%`、顺序 $\tau$ `98.41%`、ROUGE-L `91.91%`、公式+数字 `100%`、三模态 `F_joint` `97.23%`、溯源 `100%`、跨论文串味 `0%`，对照竞品 `bm25 48.44%` / `hybrid_rrf 40.76%` / `mem0_local 35.34%`）；T6-54Q **`87.04%`**（D6 拒答 100% 召回 / 100% 精确）；T4 Golden 80 **`MRR@10 98.44% / StaleSup 93.75% / NegTop1 100% / AbsRec 100% / 真 AbsPrec 94.12%`**；同步更新 `benchmarks/v3` 35 批审定数据与 ZIP 内外一致性门禁。
- **桌面端终末纪元 · Endfield 工业战术美学与 144Hz 零空转微动效**：
  - 新增第 13 旗舰主题 `ThemeId::EndfieldIndustrial`（`16 终末`）、第 8 通用表面工艺 `SurfaceStyleOverride::TacticalHud`（非对称微切角 `[2, 14, 2, 14]`、1.15px 锐利边线、0 Kawase 模糊、HiDPI 24pt 纯算术 SDF 微点阵与单次 45° 扫光，修复 GLSL 330 Core `pow` UB）及 `StageWidgetStyle::EndfieldTelemetry`；新增 `INSTRUMENT_SNAP` / `SCANLINE_SWEEP` 闭式弹簧与 240ms 栅格切页转场，严格收敛回落 **0Hz 静止守恒**（桌面端单测 473/473 PASS，0 warnings，独立红队 0 P0 / 0 P1 放行）。
- **独立轻量 Headless `echo-mcp` stdio Server 与手机端联邦记忆同步（FFI 19）**：
  - 新建零第三方依赖 `bin/echo-mcp.mjs` + `src/mcp/echo-standalone-server.mjs`（支持 NDJSON / `Content-Length` 双帧 JSON-RPC 2.0、6 大工具、`--read-only` 零写盘与路径穿越严防）；
  - 手机端升级 `FFI_API_VERSION = 19` 与 Android Kotlin/Compose 竖屏 + Z Fold5 折叠屏双栏适配：支持在线联邦召回电脑主库（`POST /api/memory/recall`、`GET /api/pointer/open`、共享 1500ms 绝对截止、归一化相关度、远端原文 `ok_ephemeral` 零落盘手机本地会话）、WorkManager 30 分钟后台静默上行与双 409 纪元停手、离线独立运行、重配对清旧端点、撤销配对实时踢断 ACP WS、ACP `file:` `realpathSync` 防 junction 逃逸、结构化敏感键与超深 fail-closed 出站脱敏以及三元组 CSRF 同源保护。

## [4.2.9-preview.1] — 2026-12-16

AgentSoul v4.2.9-preview.1（`v4main` 预览轨；稳定轨 `ASstable` 维持 `v4.1.2`）：

- **主线程零阻塞与检索全链收口（根治 104–311s 冻死 7310 与 145s 扫盘卡死）**：
  - **双槽 ECHO Query Worker**：`src/db/echo-query-worker.mjs` 将 `hybrid` 单例槽（常驻向量/白化帧缓存，并新增 `sanitizeIsotropyFrameForWorker` 与主线程 `embedFallback` RPC 回调使跨维回落 100% 保持在 Worker 内运行）与独立 `fts` 槽（`queryFtsInWorker`）彻底分离；`src/adapters/mcp-tools.mjs` 的 `soul_echo_search(mode="fts")` 与 `src/web/echo-query-http.mjs` `/api/echo/search` 统一走 `fts` Worker 池（默认 2.5s 墙钟硬超时 `worker.terminate()` + 自动重建干净 Worker），并淘汰重复 FTS SQL；
  - **FTS 有界扫描 + 多词软 OR 降级**：`src/db/echo.mjs` 新增 `budgetMs` 批次内预算控制与严格 AND 0 命中后的软 OR / `matchedTerms DESC` 降级，显式返回 `fallback: { used, from, to, reason, matchedCount, complete }`；`v4log:` 回退改为 256KB 分块流式读取并设 32MB 硬护栏；
  - **异步分片扫盘与 12s 截止**：`src/harness/coder-tools.mjs`（`grep_files`/`glob_files`）与 `src/tools/builtin.mjs`（`grep`/`glob`）全面改造为 `rg` 参数数组优先 + 异步 `fs.promises` 分片让出事件循环，默认跳过 `data/models/wallpapers/assets/backups/runtime/_verify`（显式传入 `dir: "data/..."` 仍放行），超时 12s 优雅截断绝不冒充 0 命中；
  - **L1 自动反射 2.5s 截止与 Stats 瘦身**：`src/db/echo-reflex.mjs` 与 `src/memory/echo-kernel.mjs` 增加 L1 默认 2.5s 硬超时保护、后台非阻塞 embedder 预热与 `stageTimings` 子阶段归因；`src/db/store.mjs` `echoStats` 默认剥离 500KB+ 原始 `cursorJson`（保留有界 `cursorSeq`/`cursorValid`/`cursorSizeBytes`/`cursorKeysSummary`，仅 `includeCursorJson: true` 返回全文）。
- **`tool_log_read` 四层零落空体系与 Harness 通道顺滑化**：
  - **Rust 内核跨进程热重载与 `provider_call_id` 唯一前缀别名**：`native/agent-soul-kernel/src/tool_store/{mod,rolling,http}.rs` 实现 `.idx` 增量热重载（仅读完整 `\n` 行、半行安全不推进偏移、文件截断自动全量重载、`manifest.json` 跨进程刷新与 Windows `MoveFileExW` 无空窗原子替换）；持久化并自动推导 `provider_call_id`（`~` 前缀），精确匹配未中时唯一匹配直返原记录，多候选返 `409 Conflict`（`AMBIGUOUS_CALL_ID` + `ambiguous: true` + `candidates`）；
  - **JS 侧持久性门闩与防套娃**：`src/agent/loop.mjs` 仅在 `putReceipt.durable === true` 时允许折叠 `[TOOL_REF]`；`src/tools/digest-protocol.mjs` `formatTargetArgs` 严禁截断 `ptr`；`src/tools/tool-log-read.mjs` 设为 `foldPolicy: 'never'`、异步读 `v4log:`、透传 `AMBIGUOUS_CALL_ID` 并对 `tool:` 增设可验证同会话 `frames.jsonl` 回退；
  - **精确守卫、PowerShell 通道与运行态自知**：`src/core-entry.mjs` 磁盘格式化守卫精确化（放行 `Format-List`/`Format-Table`/`--format`，严拦 `format C:`/`Format-Volume`/`Clear-Disk`）；`run_shell` 新增 `shell: "powershell" | "cmd"`（UTF-16LE Base64 `-EncodedCommand` + UTF-8 输出编码 + `$ProgressPreference='SilentlyContinue'`）；`loop.mjs` 静态区注入 `AgentSoul runtime v<APP_VERSION> · source=<实际源码目录>`；`focus-state.mjs` 异步清理磁盘已删除的非 pinned 幽灵文件（含 `realpath` 防 symlink 逃逸）；`context.mjs` + `mcp-tools.mjs` 让 `soul_context` 优先读取原生 `s_*` 会话实测引擎/预算水位（主循环 `pinned: true` + `dispose()` 生命周期清理）。
- **ECHO 全源覆盖修复、系统噪音净化与 HMM 双轨校准**：
  - **全源语义覆盖救活**：`src/db/echo-hybrid-search.mjs` 与 `src/adapters/mcp-tools.mjs` 落地 Per-Source 窗口模型回落（`dsh` 47.8 万 512d 窗立即可检索）；`src/db/echo-vectors.mjs` 在 `skipInjected` 下放宽 `actual < expected` 解除 `dsh` 14.1 万词向量假死锁；`soul_echo_semantic_search` 在词向量缺失时平滑降级到句窗 `MaxSim + 0.15 * Top2` 聚合；
  - **原生 `s_*` 与摘要面闭环**：`src/organs/echo-live.mjs` 默认 `v4Prefixes` 扩为 `['agy-', 'ab-', 's_', 'codex-']` 并解耦 v4 `IMPORTED` 触发异步 `windowize()`；`tools/echo-v4-sync.mjs` 将 `summary` 与 `compaction.summary` 帧正式分流写入 `summaries.jsonl`（带跨代 `cmpId` 预填去重消歧），不再混入 `echo_words`；`tools/echo-window-vectorize.mjs` 改为按源覆盖率升序轮转配额并支持 `--backfill-gaps`；
  - **系统噪音净化**：`echo-injection-guard.mjs`、`echo-tool-compact.mjs`、`antigravity.mjs` 净化 `<SYSTEM_MESSAGE>`、`[TOOL_REF`、`> ⛬` 及纯 `[tool_calls]` 轨迹；`echo-vector-cache.mjs` / `echo-window-search.mjs` 新增 1B/窗 `isDialogue` 掩码、`echo-graph.mjs` `syncGraph` 仅建对话节点且 `echoGraphSearch` 新增默认过滤 + 同会话多样性软上限（全部工具开放 `includeNonDialogue: true` 回溯原话）；
  - **HMM 双轨校准**：`echo-graph-hmm.mjs` 与 `hmm-active-dispatcher.mjs` 校准 `seedBoost=0.42` / `idfMin=0.30` / `stayDecay=0.86` / `pushThreshold=0.50` / `shiftReclaimFactor=0.35` / `topicShiftThreshold=0.10`，新增 `dwell` + `fast-track` 双轨触发、强实体续接防误切与净度终审（保持 `renderActiveChainBlock` 逐字节稳定）。
- **ECHO v4.3 统一自驱动关系算子与五臂离线消融（默认灰度 `off`）**：
  - `src/db/echo-isotropy.mjs` 升级版本化软白化（`inputNormalized` L2 先单位化 + 零额外开销 `dirNoiseMean/Std` 双校准，只读路径 100% 兼容旧库零 DDL）；`echo-vector-cache.mjs` 暴露 `lookupProjectedWindowVector` 零二次投影复用；
  - `src/db/echo-math-kernel.mjs` 实装 `projectUnitSoftWhiteDirection`、`calibratedDirectionGate`、`buildRelationalKernel`、`iterateRelationalActivation`（Banach 收缩 $\rho < 1$ 与认证残差上界）、`selfDrivingRelationalRerank`、`pacBayesPairedUpperBound` 与归一化三进制余弦；`echo-signed-rerank.mjs` 新增 `linearizeExactSupersessionOrder`（同源 Kahn 拓扑线性化）；`context-manager.mjs` 浅拷贝打包零污染 `evidenceScore`；
  - `echo-hybrid-search.mjs` 阶段 5b 接入 `AGENT_SOUL_ECHO_RELATIONAL=off|shadow|on`（默认 `off`）；`benchmarks/v3/echo-ablation-runner.mjs` 在保持旧 `runEchoAblation()` 字节确定性零破坏前提下，新增 `--suite=v43-5arm`（Golden 80 + Hive + JSONL 适配器 + 零泄漏 `sessionId` 切分 + PAC-Bayes-kl 门禁）。

## [4.2.8-preview.2] — 2026-12-16

AgentSoul v4.2.8-preview.2（`v4main` 预览轨；稳定轨 `ASstable` 维持 `v4.1.2`）：

- **P0 修复：`codex exec resume` 多轮追问参数错误与真·多轮对话消息流**：
  - 根因：`codex exec resume [OPTIONS] [SESSION_ID] [PROMPT]` 不支持 `--color`、`-C`、`--cd`、`-s`、`--sandbox`、`--add-dir`，旧版参数拼接在多轮 `steer` 追问时触发退出码 `2`（`error: unexpected argument '--color' found`）；且多轮追问仅覆写单条 `lastMessage`。
  - 修复：重写 `src/team/codex-engine.mjs` `_buildCliArgs(resume)` 严禁传入上述不兼容标志（非 `bypassAll` 改用 `-c sandbox_mode=...` / `-c approval_policy=...`，末尾规范 `['--', sessionId, prompt]`，新增空 `sessionId` fail-fast 与单字符 `"-"` prompt 防误读 stdin 保护）；新增上限 40 条、全量脱敏且随 `agents-history.json` 持久化的 `agent.messages[]` 多轮对话流（兼容旧记录合成回退）。经本机真实 `codex.exe` 两轮 `spawn + exec resume` 实测 `exitCode=0` 一次打通。
- **双引擎并发同时拉起（CLI 侧 + Soul 本体侧同群协作）**：
  - `src/team/team-hub.mjs` 与 `src/team/team-http.mjs` 新增 `POST /api/team/soul/spawn` 与 `POST /api/team/dual-spawn`（均登记入 `src/security/write-manifest.mjs` 并严守回环 + `X-Soul-Token` + 只读 + 密封盲审委员会 `403 COMMITTEE_SEALED` 门禁）；支持一键并发拉起 Codex CLI 专家与 AgentSoul 原生会话分身（共享 ECHO 记忆、人格、技能与书房）进入同一联合作战群并维护持久化 `dualLinks`（`team-dual-links.json`）；
  - `GET /api/team/instances/swarm/:id` 返回 `linkedCodexAgents` 与 `workers[].lastMessage` / `lastMessageAt`，`GET /api/team/instances` & `overview` 返回 `linkedCodexCount` 与 `lastMessagePreview`；`POST /api/team/codex/spawn` 支持传 `swarmId` 绑定入现有群聊并写入入群板报；
  - 增强 `POST /api/team/instances/swarm/:id/steer`：支持 `targetCodexId` 跨群归属校验精准追问关联 CLI 专家，支持 `broadcast: true` 双边群发（覆盖 `running` 中 CLI 专家自动入队 `pendingSteers`，不再静默跳过）。
- **主对话 × 团队页双聊天入口打通与安全红线加固**：
  - 新建 `src/tools/team-tools.mjs` 并接入 `src/core-entry.mjs`，向主对话 `ToolRegistry` 注册 7 个原生团队工具（`team_dual_spawn`、`team_codex_spawn`、`team_soul_spawn`、`team_codex_council`、`team_codex_pipeline`、`team_steer`、`team_status`），显式声明 `effect`；
  - 将全部 6 个写工具同时纳入 `src/harness/presets.mjs` `SOCIAL_READONLY_DENY` 与 `src/harness/ptc-runtime.mjs` `PTC_WRITE_TOOLS`（守住社交群聊零本机执行与 `ptc.allowWrite: false` / 自定义只读 Preset 红线）；
  - Rust 桌面端 `workspace/mod.rs` 在主对话顶栏芯片区（非 Zen 态）新增「专家团队」快捷入口，一键直达团队页并展开双引擎并发派发工坊。
- **微信 / 钉钉风格 IM 协作群聊界面（与 1-on-1 主对话清晰区隔）**：
  - 重构 `panels/team_panel.rs`、`panels/codex_deck_panel.rs`、`models.rs`、`api.rs`、`main.rs` 与 `api_contract_gate.rs`：
    - 左栏升级为 IM 群聊联系人列表（34×34 圆角方形群头像 `厅/双/魂/CLI/议` + 7px 呼吸在线点 + 成员构成计数 + 弱色最新消息预览 + 超紧凑 2 行三池省钱与路由微条 + `+ 发起群聊` 主按钮）；
    - 中栏派发工坊支持 3 档引擎切换（默认 `双引擎并发 CLI + Soul 同时拉起` / `仅 Codex CLI` / `仅 Soul 本体会话`）；联合作战群同屏融合居中系统入群/分工胶囊、28×28 圆角头像限宽 IM 气泡（Soul 分身与 `linked_codex_agents` 多轮 `messages[]`）、右对齐 `"我"` 气泡（含 `team-mission-control` 纠偏正确右对齐与双重去重）以及底部 `@全体双引擎 / @CLI / @Soul` IM 工具栏输入区；
    - 右栏「群信息」抽屉清晰分组展示 `CLI 侧专家` 与 `Soul 本体分身`（优先展示 `last_message`），`DualBatchSpawnResponse.errors` 通过宽容反序列化器 `de_error_strings_vec` 兼容后端对象数组与字符串数组，切群自动清空 `@` 路由状态，Swarm 终止杜绝误传 CLI 显示名，并清零全部编译器 warning。

## [4.2.8-preview.1] — 2026-12-16

AgentSoul v4.2.8-preview.1（`v4main` 预览轨；稳定轨 `ASstable` 维持 `v4.1.2`）：

- **反重力 Codex 专家台 v3.0 × 团队指挥台（Swarm）× 委员会审议「一体化团队作战群聊室」**：
  - **Node Core 零依赖原生引擎**：新建 `src/team/{codex-engine,codex-cost-radar,codex-git-diff,codex-sessions}.mjs`（严格纯 Node 22 内置模块，零第三方 npm 依赖），以 `child_process.spawn` 驱动 `codex exec` / `exec resume` + `~/.codex/sessions` rollout JSONL 增量尾读 + `-o lastMsgFile` 终态兜底；完整落地三池智能路由（`smart / auto / official / ssll / deepseek`）、DeepSeek UTC+8 分时电价雷达（闲时 `0.5x` / 高峰 `1x`）与省钱估算、5 大角色预设（架构总师 / 全栈主力 / 高频苦力 / 红队 QA / 极速调研）、单向无环容灾 DAG（`deepseek → official → ssll`）、官方 5h/7d 额度前瞻冷却、卡顿看门狗与 DeepSeek 384K 输出预算熔断、红蓝对抗议会（失败原子回滚）、串联自动接力流水线（`build_audit_fix` / `research_build_verify`）、中文路径安全 Diff（严禁 `..`/绝对路径/符号链接越界）、近 14 天历史会话打捞、凭据最小隔离脱敏、原子台账与 Markdown 战报导出；
  - **TeamHub 与 Swarm 深度整合**：`src/team/team-hub.mjs` 扩展 `TEAM_KINDS = ['swarm', 'committee', 'codex']`，`src/team/team-http.mjs` 新增 14 个 `/api/team/codex/*` 路由（全量回环 + `X-Soul-Token` + 只读门禁），`plugins/soul-swarm/lib/adapters.mjs` 新增原生 `createCodexAdapter` 适配器；
  - **Rust 原生 GPU 一体化团队作战群聊室**：新增 `src/panels/codex_deck_panel.rs` 并重构 `src/panels/team_panel.rs` / `src/models.rs` / `src/api.rs` / `src/main.rs`，将团队指挥台、Codex 专家台与委员会审议彻底合并为三栏响应式群聊界面（左栏频道列表 + 三池路由/电价雷达 + 4 合 1 开群动作；中栏统一群聊气泡流 + 流水线进度条 + 看门狗一键「升 GPT 接管」+ `@全体/@成员` 快捷输入舱；右栏可折叠成员名册 / 红绿源码 Diff 审查 / 原始终端与工具轨迹；委员会保留右上角一键切入 14 态矢量状态机与 DAG 详图）。
- **对话界面欢迎图构图自适应重构**：
  - 修复 `src/ui_assets.rs` 中 `ThemeId::TideLetterR2` 欢迎图被本机私享青釉皮肤覆盖顶替的问题；
  - 重构 `src/workspace/mod.rs` `render_tide_arc_welcome_hero`：`TideLetterR2` 保留经典左右分栏护脸裁切（`focus=(0.50, 0.36)`）+ 48px 渐变斜切；其余 11 套主题采用「上方 16:9 完整宽屏剧照 + 中间标题 + 下方横向 3 列快捷启程卡」布局，永不切掉人物半张脸、永不截断第 3 张启程卡；空会话态物理禁显 `↓ 回到底部` 浮钮并补齐工作区提示左侧 8px 间距。
- **复活全站「七大表面材质工艺」真实物理与几何管线**：
  - 打通 `theme.rs` (`effective_surface_style`) → `soul_gfx/mod.rs` (`SdfSurfaceStyle::from_theme_with_overrides`) → `soul_gfx/stage_widgets.rs` (`paint_surface_style_craft_overlay`) → `ui_kit.rs` → `tide_r2.rs`（含顶部三大 UI 预设展示卡）→ `theme_center.rs`：
    - 磨砂玻璃（16px 柔光磨砂 + 显式 L1 受控微折射 `<= 0.06`）、液态折射（20px 大圆角 + 双轨镜面流光 + 深投影 + 顶棱焦散弧线）、宣纸乌丝（4px 微角 + 0.75px 乌丝外框 + 3.5px 内缩双框 + 纤维噪点 + 右下朱砂微印）、战术斜切（`[5,14,5,14]` 45° 斜切八边形 + 1.35px 边线 + L 形校准角标）、手账书签（12px 暖边 + 内部虚线针脚 + 右上双色燕尾书签）、极光双线（16px + 双轨极光描边 + 3.5px 内缩发光双框 + 四角微芒）、纯色素面（纯色实底零模糊零噪点零阴影零高光）；
    - 五维深度工坊修复 `glass_blur_px` 默认换算 10× 偏差与滑块标签垂直间距，并新增 72px 实时光学样板预览卡。

## [4.2.7-preview.2] — 2026-12-16

AgentSoul v4.2.7-preview.2（`v4main` 预览轨实机热修；稳定轨 `ASstable` 维持 `v4.1.2`）：

- **P0 修复：`TideArc` 全部记忆子页空白与返回箭头方向错误**：
  - 根因：`native/agent-soul-desktop/src/main.rs` 顶部返回条在垂直 `CentralPanel` 内使用了 `ui.horizontal_centered`，在 egui 0.31 下交叉轴被撑满至 100% 视口高度，把 `3D 记忆星图` / `认知与情绪` / `既视感` / `日记` / `主动记忆` / `推理` / `体检` / `索引` 全部推离屏幕；且返回箭头误传 `PI` 被钳位为朝下 `v`。
  - 修复：抽离为固定 36px 高度全宽水平布局 `render_tide_memory_subpage_topbar` + 矢量朝左 `<` 折线箭头，下方释放 >92% 视口全高自由滚动，并补齐无头高度断言单测锁定。
- **P0 修复：P3R 悬浮换魂色环遮挡 248px 蓝图侧边栏**：
  - `render_p3r_soul_dock` 新增 `p3r_soul_dock_pos_x`，在 `TideArc` 存在左侧 248px 蓝图侧栏的页面（记忆档案 / 系统校准手册）自动平滑停靠屏幕右缘，严格遵守 JOUSKA `LG-003` 零遮挡准则（首页与无左栏页保持左缘原位）。
- **P0 修复：切换暗色旗舰主题仍停留在潮汐白纸与克莱因蓝**：
  - `theme_center.rs` 的 `select_builtin_and_commit` 与旗舰卡片「实时试穿」在切换目标旗舰主题时自动清除遗留的 `palette_theme_id` 混搭覆写，同步在 `main.rs` 的 `ApplyAndSave` 与启动读盘阶段净化存量 `desktop-prefs.json` 中跨主题残留的 `tide-letter-r2` 色板覆写（五维深度工坊仍可随时显式混搭）。
- **P0/P1 修复：Node Core `/api/status` 3.5s–34s 扫盘阻塞与 5000ms 超时风暴 + 遥测卡片长文本溢出**：
  - `src/web/status-data.mjs` 将 `STAT_TTL_MS` / `ARCHIVE_TTL_MS` 提升至 60s 并为 `sweepStatsAsync`、`readArtifactIndexStatsAsync`（增加 400 文件 stat 上限）、`readLedgerSummaryAsync` 落地 Stale-While-Revalidate 单飞行后台刷新，`fsSweepStats` Rust 内核超时压至 1200ms；`src/web/server.mjs` `/api/status` 路由升级为 5s 缓存 + 30s SWR，根治 `/api/themes/active` / `/api/waker` / `/api/aurabot/qq-probe` 超时连锁反应。
  - `panels/vital_panel.rs` 遥测指标值改用 `Label::truncate()` + 超长悬停原文提示，根治 Card IV 长产物文件名向左冲出卡片边框。
- **P1 实机视觉打磨**：
  - 主题卡片 `paint_card_theme_ornament` 裁切至底部操作栏上方 48px 以上，深海声呐/棱镜六角纹饰不再覆盖「立即应用」按钮；
  - `tide_r2.rs` `render_arc_home` 右上角 `- □ ×` 增加克制半透明衬底胶囊，深色摄影壁纸下清晰可读；
  - `workspace/mod.rs` 聊天顶栏「会话栏」左内边距在收起左栏时增至 14px，消除贴边裁切。

## [4.2.7-preview.1] — 2026-12-16

AgentSoul v4.2.7-preview.1（`v4main` 预览轨；稳定轨 `ASstable` 维持 `v4.1.2`）：

- **桌面端 P0 卡死/卡顿与全页面滚动溢出根治**：
  - 根治 `pendingCoreThemeIntent` + `paletteThemeId: "tide-letter-r2"` 触发 Core 404 后的 0ms 无限 HTTP/重绘风暴：桌面端对 400/404/422 永久错误立即清除 intent 并净化落盘、对 409/5xx 启用 `2s → 5s → 15s` 指数退避（上限 3 次）、过滤桌面独占主题/色板 ID，Core `src/web/themes.mjs` 同步兼容桌面独占别名，`api.rs` 恢复 `ThemesCatalog` 指纹去重；
  - 清理插件页 UI 线程同步加载 `live2d_bank.ensure_loaded`、移除 `theater_centered` 悬停 144Hz 空转重绘、先释放 `frame_scheduler` 锁再调用 `request_repaint_after`、并将 ECHO 图谱忙等重绘限频至 120ms；
  - 修复 `panels/echo_panel.rs` 宽屏 `vec2(body_width, 0.0)` 压扁 `ScrollArea` 至 64px 的致命缺陷，`TideArc` 记忆页下抑制重复 172px 二级左栏，并在点击拓扑节点/子页时整页切入满高可滚动工作区（告别 620px 拓扑压死内容）；同步修复插件、联邦、委员会、团队、角色档案与蓝图侧栏的窄屏响应式折行与垂直滚动。
- **全面继承 JOUSKA AAA 前端美学并创新推广至全十二旗舰主题**：
  - 启用无框自定义窗口（`.with_decorations(false)`、四边四角 6px 隐形缩放热区、顶栏拖曳与双击最大化、严格 G-056 防键盘误触的 `- □ ×` 按钮，兼容经典与重构双壳）；
  - 升级 7 域绘本级图文页面切换下拉抽屉、248px 海岸蓝图侧栏（领域大徽记、菱形时间轴、独立滚动与 25° 几何底角）、独立前景 Toast 浮层（G-059 零布局跳动）、角色档案标尺与人脸瞄准环、联邦居中 `SOUL HUB` 6 节点电路星图、主题中心三大 UI 预设展示卡（经典 / 潮汐来信 / 星穹灵动岛），并新增 `ArcBlueprintTokens::from_palette` 为全部十二套明暗主题自动映射高对比（≥7:1）蓝图令牌。
- **全栈性能、内存/显存与分发包体集中瘦身**：
  - **桌面端**：`render_arc_echo_topology` 波形顶点减载 >90% 且坐标/色板缓存静态 0 重算；`TideR2Assets` 大图 WebP 后台异步解码 + 190ms 单调时钟淡入 + 1080p 跳过 3340px 档；`TideLetterR2` 浅克隆复用基础系统字体 `Arc<FontData>`（直省 **52.8 MB** 常驻 CPU RAM）；`/api/themes` 轮询 6s→60s、Events 页 13 路请求动静拆分；消除每帧 `sync_tray_tooltip` / `sync_pet_settings_snapshot` 堆分配；`TextureLruCache` 预算压至 **160 MiB**、P3R 最大边 3200→2560 并同步回收元数据；`FrameScheduler` 支持 0/30/60/144Hz 四档自动节拍；Release 开启 `lto="thin"` + `codegen-units=1`（`AgentSoulNative.exe` 从 25.03 MB 降至 **19.77 MB**）；
  - **Rust 微内核**：`store.rs` `IndexRow.lower` 改为空串零拷贝哨兵（纯中文/小写 0 堆分配，直省 75–90 MB Kernel RAM）；`ternary_index.rs` 补齐 SQLite 性能 PRAGMA；
  - **Node Core & 打包器**：`src/db/engine.mjs` 全局补齐 SQLite `cache_size=16MB / temp_store=MEMORY / mmap_size=128MB / wal_autocheckpoint=1000`；默认关闭生产 50ms 阻塞探针与 `fs.*Sync` 劫持（仅 `AGENT_SOUL_DIAG_PROBES=1` 启用，直减 1,200 次/分唤醒）；ONNX Embedding、Cross-Encoder Reranker 与 Float32 向量矩阵新增 10–12 分钟空闲自动卸载；`tools/payload-policy.mjs` & `tools/make-dist.mjs` 消除 `wallpapers/p3r-4k` 双份打包（-15.37 MB）并裁剪 `models/` 中 1,785 个 `@img/sharp` 等死肉文件（-29.11 MB，自动补 `<600 B` 零依赖 stub 保障 ESM+CJS 加载，完整保留 `DirectML.dll`/`dxcompiler.dll`）。
- **AuraBot（灵犀）参考图占位符 & 社交扩展工具全链路修复 + PR #66 合入**：
  - **Rust 内核**：接入 `cfg.security.ssrf_mode` 并在 TUN/Fake-IP（`198.18.0.0/15`）下对 QQ 官方媒体 CDN 白名单安全放行且保留代理/TUN 路由（内网/回环/元数据仍严禁）；补齐 `aurabot_dir` / `snowluma.dir` 本地媒体白名单；新增按会话 15 分钟近期参考图队列（最多 4 张）、引用回复 `onebot.get_msg` 拉图、CQ 字符串 `[CQ:image]`/`[CQ:reply]` 解析、`visionMode=off` 与 `img2img` 解耦、拉图失败显式提示与 `turn_ref_tokens` 缺失防静默降级；
  - **Node Core**：修复 `src/agent/loop.mjs` 跳过 `execute` 方法且兜底注册晚于执行导致 `qq_draw_image` / `qq_web_search` 报 `not registered` 的缺陷；为扩展工具补齐清晰 `content` 回执与 `tool-executor.mjs` 结构化兜底消除 `0B/0L` 空回执；`FRAME.USER` 持久化 `images` 激活跨回合视觉记忆；`turn_ref_indices` 未命中明确返回 `TURN_REF_UNAVAILABLE`；
  - 合并 PR #66（安装器 `/RESTART` 自动重启）并收口已整合的 PR #63 / #64（`events_panel.rs` 补齐 `data.current` 回退）。

## [4.2.6-preview.1] — 2026-12-15

AgentSoul v4.2.6-preview.1（`v4main` 预览轨；稳定轨 `ASstable` 维持 `v4.1.2`）：

- **ECHO × 换气纯数理内核重构与在线实装**：
  - 归档形式化数理文档 [`docs/v4/echo-huanqi-unified-math-kernel.md`](docs/v4/echo-huanqi-unified-math-kernel.md) 与零依赖验证原型 [`benchmarks/v3/math-kernel-prototype.mjs`](benchmarks/v3/math-kernel-prototype.mjs)，并工程化落地 `src/db/echo-math-kernel.mjs` 与 `src/vctx/huanqi-math-packer.mjs`：覆盖平衡三进制位平面内积（2048d 实测 **9.05×** 加速、**16×–19.98×** 压缩）、22 阶 Chebyshev 符号图热核扩散与相干干涉重排（最大误差 **`1.665e-16`**）、前缀缓存锁定的单调次模联合打包（前缀字节稳定性 `1.0`）、无损 VCTX 指针折叠及 PAC-Bayes 离线单调安全演化门禁；
  - 将固定容量最小堆 Top-K（$O(N\log K)$）直接接入 `src/db/echo-vectors.mjs` 与 `src/db/echo-vector-cache.mjs`（120k 候选 K=32 实测 **15.11ms vs 913.05ms = 60.44×** 加速，与全排序 100% 确定性一致），并在 `src/db/echo-hybrid-search.mjs` 输出 `mathKernelProvenance`（零破坏 CRAG、双时态旧事实抑制与全部 118 项 ECHO 测试）。
- **Soul Harness 三家大成 Wave 1 执行内核（DSH v0.3.0 + Codex + Antigravity）**：
  - 新增 `src/harness/{run-context,resume-reconciliation,session-branches,prompt-trace,cua-approval-queue}.mjs` 并全面升级 `src/harness/{tool-executor,review-engine,ptc-runtime,ptc-tool,run-store,session-runtime,task-run,checkpoint,worktrees,http,coding-http}.mjs` 与 `src/agent/loop.mjs` / `src/core-entry.mjs` / `src/computer-use/`；
  - 落地 `RunContextV1` 与统一 `ToolReceiptV1` 终态不可变回执、强制独立 Verifier 审查门禁、PTC 稳定子键与失败单步续跑、重启恢复状态对账与 `leaseEpoch` 递增、零权限继承 `/side` 旁路会话、脱敏 Prompt Section Trace、快照绑定 Hunk 精确回滚及 Computer Use fail-closed 人工审批队列（`test/v426-harness-wave1.test.mjs` 与既有套件 99/99 PASS）。
- **重构 UI 彻底分离、无响应根治与 UI 预设导入导出**：
  - 在 `theme_runtime_v11.rs`、`theme_center.rs`、`main.rs`、`tide_r2.rs`、`lifecycle.rs` 中严格区分「经典工作台」与「重构 UI」：包含重构 UI 预设的主题/主题包（`RuntimeUiPreset` / `theme_has_refactored_ui`）自动锁定并持久保持重构 UI 绝不因 Core 同步/切页/重启回跳经典；`F8` 专职切换重构 UI ↔ 经典工作台壳层且严守不改变当前主题色板；
  - 根治重构 UI 点击无响应缺陷（包括自定义 TideArc 主题包从首页点击入口时仅推进内置 Tide 视图导致一直卡在首页的真根因），补齐 6 项无头真实指针点击全链路回归测试；主题中心新增 UI 预设 JSON / `.soultheme` v1.2 一键导入、导出、回读校验与切换。
- **144Hz 游戏引擎级渲染与核心算法全面升级**：
  - 依据 [`docs/v4/performance-144hz-engine-rfc.md`](docs/v4/performance-144hz-engine-rfc.md) 新增 `src/frame_scheduler.rs` 与 `src/frame_profiler.rs`，统一多视口 144Hz（`6.944ms`）按需调度并清零全桌面端 `16ms/33ms` 旧硬编码与 `1500ms/2000ms` 静止定时器，将健康与主题轮询迁入 `api.rs` 后台异步任务并按响应指纹去重（前台静止严格 0Hz，托盘隐藏自动节流）；
  - `ui_motion.rs` 升级为阻尼谐振子精确闭式解析解（欠阻尼/临界/过阻尼，60Hz 与 144Hz 同时间点误差 `<1e-4`）并维护活跃弹簧集合；`workspace/{mod,markdown}.rs` 消除每帧 `ChatEntry::clone()`，落地 Fenwick Tree 2000 条变高消息视口虚拟化、滚动锚点防跳动与有界 Markdown AST 缓存（稳态命中率 `>95%`）；
  - `api.rs` 落地 SSE 游标扫描批量 compact、原子重绘去重与保序相邻文本 `Delta` 合帧；`ui_assets.rs` 优化纹理 LRU 淘汰复杂度；`panels/echo_panel.rs` 改用 `Arc<GraphTopologyResponse>` 零深拷贝、修复完整边拓扑指纹、为大图启用确定性 3D 八叉树 Barnes-Hut 并将 `auto_rotate` 接入 144Hz 调度；`studio-rig/src/gl_renderer.rs`、`live2d.rs`、`tide_r2.rs` 复用持久 CPU/GPU scratch 缓冲与文档 generation 拓扑摘要缓存（桌面端 **446/446** + `studio-rig` **104/104** 全绿）。

## [4.2.5-preview.1] — 2026-12-15

AgentSoul v4.2.5-preview.1（`v4main` 预览轨；稳定轨 `ASstable` 维持 `v4.1.2`）：

- **全十二曜统一「潮汐航线（`TideArc`）」沉浸全屏壳层 + Tide R2 五页忠实复刻**：
  - 将界面壳层（`DesktopShellMode::{Classic, TideArc}`）与 12 套旗舰主题色板/壁纸彻底解耦并持久化至 `desktop-prefs.json`（`shellMode` + `tideArcRestore`），全十二曜均可切换至弧形全屏沉浸航线首页（`01 CHAT` 斜切主入口 + `02 STAGE..07 SYSTEM` 弧线版画航点 + `1–7 / 方向键 / Enter` 快捷键，P3R 保留左侧角色色环与攻/立速切）；
  - 完整复刻 Tide R2 五页交互语言：极简顶部浮条（`< 首页 | 页面 ∨` + `更多` 菜单 + 对话页「会话记录」开关）、`写一封信` 聊天欢迎态（加载主题主视觉/近景插画与快捷提示条）、`02 / PORTRAITS` 角色档案页、记忆页 `ECHO / INDEX` 声波拓扑导航与 248px 海岸档案侧栏、设置页校准侧栏；
  - 主题中心新增「界面壳架构」控制卡（一键切换 `TideArc` / `Classic`、一键启用潮汐来信并保留原主题与原壳供「切回原界面」），`.soultheme` v1.2 扩展可选 `shell_profile` 声明（`tide-arc` / `classic` / `astral-island`）并完全兼容旧主题包。
- **全 12 主题切换 13 项缺陷（9 P1 + 4 P2）地毯式根治与回归测试闭环**：
  - 修复深色 P3R 对话页原生 `egui::ComboBox`（「选择工作区 ▼」）文字与底色样式来源分裂导致的浅米黄底橙字串色，以及 `egui 0.31.1` 禁用态控件不随深浅色板的问题；
  - 补齐 `.soultheme` 运行时 WCAG 对比度门禁与缺省 `colorScheme` 自动明暗推断；拦截未安装自定义商店主题 10 秒试穿退化成内置主题及确认保存覆盖自定义身份的漏洞；
  - 低功耗模式下明确禁用 10 秒试穿并提示先退出，进入低功耗严格捕获已保存主题/覆写/壳层完整快照避免退出时吃进未确认试穿态；
  - 修复 P3R 换角残留旧壁纸 `p3r_wallpaper_slug`、卸载 `p3r-*` 商店主题后反向激活、外置资源下载后 `p3r_wp_full_` 缓存与失败键不失效的问题；
  - 持久化本地确认的 Core 主题 `revision` 与待同步最新本地意图，根治离线切换或快速连切撞 HTTP 409 被远端旧快照回滚；统一 `F8` 与主题中心状态机、热切换 `TideLetterR2` 实时安装展示字体、试穿 Tide R2 暂切 `TideArc` 并在 Esc/到期时还原原壳（80/80 Rust 回归单测全绿）。
- **吸收 DSH v0.3.0 架构落地独立 Computer Use 安全底座 MVP**：
  - 产出深度吸收 RFC [dsh-v030-cua-absorption-rfc.md](docs/v4/dsh-v030-cua-absorption-rfc.md)，系统拆解 DSH v0.3.0 `packages/computer-use` 七包体系、Browser Use、Connector、Session Resume、`/side` 与 Prompt Trace；
  - 零外部依赖落地 `src/computer-use/`（`registry.mjs`、`permission-gate.mjs`、`windows-uia-provider.mjs`、`windows-uia-provider.ps1`、`mcp-tools.mjs`、`index.mjs`）及 7 个 `soul_cua_*` MCP 工具契约：单 Provider 独占槽与等待清理完成的幂等 `dispose()`、严格限定 `owner_private` 主控会话（社交隔离/QQ/OneBot/不可信外部来源零暴露）、支付/密码/注册表/提权或未知完整性窗口默认 fail-closed、按会话与 `hwnd + pid + processName` 校验人工窗口授权、`toggleMouse` 异常必抬起防粘连、每会话速率限制、全局急停与零正文明文审计（`test/v425-computer-use.test.mjs` 12/12 含本机 Windows 只读冒烟通过）。

## [4.2.4-preview.1] — 2026-12-14

AgentSoul v4.2.4-preview.1（`v4main` 预览轨；稳定轨 `ASstable` 维持 `v4.1.2`）：

- **潮汐来信 · Tide R2（海岸邮局）100% 原版视觉与 7 张超清插画重构**：
  - 将原作者 7 张核心超清美术资产（20.72 MB PNG → 3.79 MB 高清带 Alpha WebP，保留 3340×1884 锐度）正式编入 `native/agent-soul-desktop/assets/tide-r2/`，包含白龙坐姿×深蓝鲸尾主视觉（高/标两档）、近景红枫海浪双角色、2:1 宽幅角色档案、透明底「TIDAL LETTERS · 潮汐来信」雕版主标题、海燕衔信邮局徽章、3×2 共 6 枚版画功能入口图集（严守零商业字体入仓，仅本机只读探测回退）；
  - 新建 `native/agent-soul-desktop/src/tide_r2.rs` 并完整接入 `main.rs` / `theme_center.rs` / `workspace/mod.rs` / `panels/`：激活 Tide R2（或按 `F8`）即呈现海岸邮局全屏开场首页、深海蓝 `#3A5B79` 标牌衬底雕版主标题、3×2 精准 UV 切片版画六入口卡片（直达对话 / 记忆 / 团队 / 灵犀 / 插件 / 设置）与「潮汐邮差 · 半鲸 / 雾港领航员 · 白龙」双原画角色档案页；主题中心直接展示真实白龙主视觉插画预览；纹理按需解码并在离页时释放显存、静止零空转帧。
- **HORIZON × P3R 液璃典藏包 & Playbook v4 七项美学缺口满血补全**：
  - **18 张高清双画风 P3R 壁纸正式随包分发**：将 9 角色 × 双画风（`style1` 1600×2400 负空间立绘 + `style2` 3200×1800 16:9 总攻击）正式纳入 `wallpapers/p3r-4k/` 与 `tools/payload-policy.mjs` / `tools/make-dist.mjs` 发行链路，GPU 上传上限提升至 `3200px`，补齐按 `p3r_cast_id` 回退命中 `themes/p3r-<cast>/backdrop.webp`，并修正分辨率标注为真实像素；
  - **全站居中对称与交互精修**：消除 P3R 左侧 68px 单边扣除导致的居中剧场偏右 34px（统一左右安全区并将顶栏提示与常量对齐为 `1180px`）；HORIZON/P3R 顶栏玻璃岛去多余粗描边并为 `paint_horizon_island_lightblade` 增加 `MotionMode::Full` 门控流动高光芯；左侧 01–09 换魂色环与攻/立/纯赏点击热区扩容至 `≥32×32px` 并移除默认刺眼实线框；ECHO / Committee / Events 高频 `11px` 元信息提档至 `CAPTION`（`≥12px`）；Events QQ 执行轨迹与列表消除卡片套卡片；输入框角色流光在未聚焦闲置态收敛为 `0.0` 仅留极细静息主题边。

## [4.2.3-preview.1] — 2026-12-14

AgentSoul v4.2.3-preview.1（`v4main` 预览轨；稳定轨 `ASstable` 维持 `v4.1.2`）：

- **Core 防主线程卡死、防 Harness 卡点假离线与灵犀续租韧性**：
  - `src/web/echo-query-http.mjs` 将文件型 `/api/echo/search` 与 `/api/echo/hybrid-search` 大库查询统一卸载至后台 Worker 线程（8s 超时 + 并发上限 + 优雅降级），彻底解除 15 GB 大库同步扫描钉死 Node 主事件循环导致 193s 卡死的顽疾；
  - `src/web/server.mjs` 缓存版本号、移除心跳中的磁盘扫描与插件同步，`/api/health` 实现纯内存极速响应；
  - `src/presence/http.mjs` 仅针对 `POST /api/presence/outbox/dispatch` 放宽媒体出站体上限至 `16 MiB`（其余路由保持 `1 MiB`），彻底消除分身发大图撞 `413 BODY_TOO_LARGE`；
  - `native/agent-soul-kernel/src/aurabot_host.rs` 将灵犀续租单次超时调优至 `10s`（提前 18s 续约 `45s` TTL，保持 4xx 立即 fail-closed），大幅降低 Core 短暂抖动误断 QQ；
  - 桌面端 `ui_recovery.rs` / `api.rs` / `main.rs` 区分 `Disconnected` 与 `TimeoutBusy`，`/api/health` 放宽至 `10s` 并接入「在线 / Core 繁忙（琥珀高延迟）/ 真离线（红）」三态（活跃 Harness 任务或任意 API 成功回包绝不误标离线）。
- **AuraBot 分身受控只读安全工具升级与生图回执根治**：
  - 新增零依赖安全工具模块 `src/aurabot/adapter/social-tools-safe.mjs` 并经 `SOCIAL_SAFE_EXTRA_TOOLS` 独立能力审批接入 `native-runtime.mjs` 与 `persona.rs`：受控联网查询 `qq_web_search`（固定可信端点防 SSRF + 256 KB 限流 + 注入清洗 + Wikipedia 降级）、脱敏成品台账 `qq_painting_ledger`（只追加 `paintings/ledger.jsonl`，零主机绝对路径）、纯 JS 免 shell 验帧工具 `qq_inspect_painting`（解析 PNG/JPEG/WebP 分辨率与 GIF `0x21F9` 真实帧数和总延迟）；
  - `qq_draw_image` 入口自动拦截 `[FOLDED_ARG` 换气折叠占位符（未扣次即拒），成功后直接回传完整脱敏回执（`batchId / format / width / height / bytes / gifFrames / isAnimated`），彻底治好「回执空靠猜」。
- **100% 原味照搬前端仙人「潮汐来信 · Tide R2（海岸邮局）」为一等旗舰主题**：
  - `theme.rs` & `theme_center.rs` 新增 `ThemeId::TideLetterR2`（旗舰十二曜），精确沿用 `tokens.json` 原配色（版面纸底 `#ECF1F3` / 信纸 `#F5FAF6` / 浮层 `#FFFFFF` / 深墨正文 `#081922` / 克莱因蓝 `#002FA7` / 灰蓝 `#3A5B79` / 反白深墨 `#10232C` / 刻度 `#96A9BB` / `0–2px` 锐利邮票纸边），支持 `F8` 一键切换/还原与本地可选展示字体探测（严守零商业字体入包）；
  - `panels/echo_panel.rs` 落地 Tide R2 宽屏左侧 `172px` 紧凑功能轨（窄屏横向无框导航条）；`main.rs` 将版本不匹配横幅收敛为顶栏延迟点旁紧凑可展开角标（零推压视口）。

## [4.2.2-preview.1] — 2026-12-14

AgentSoul v4.2.2-preview.1（`v4main` 预览轨；稳定轨 `ASstable` 维持 `v4.1.2`）：

- **Wave 8D 灵犀（Presence）跨语言策略契约单点收敛**：新增唯一真相源契约 `contracts/group-policy.v1.json`（纳入 `tools/payload-policy.mjs` `PAYLOAD_TREES` 随包分发），定义 `schemaVersion`、`policyVersion`、`bounds`、3 个兼容档（保留 `legacy-node-v1` 300s 与 `legacy-rust-v1` 180s 不暗改旧配置语义）与 12 条跨语言 Golden Vectors；Node 侧 `src/events/policy.mjs` / `engage.mjs` 与 Rust 侧 `native/agent-soul-aurabot/src/chat/group_policy.rs`（`include_str!` + `OnceLock` 零递归解析）实现归一化与判定零漂移对齐（Rust `--lib` 23/23 PASS、Node 契约与 Presence 核心测试 31/31 PASS，QQ 租约与 Core Outbox 零回归）。
- **Desktop 低性能开销物理弹簧动效 Phase 2 + 静止零重绘治理 + 灵犀单轴脉冲时间线**：
  - `main.rs` 两处主导航复用胶囊弹簧同步绘制窄霓虹光棱指示条；主视图切页仅在 `MotionMode::Full` 且非低功耗时叠加 `6px → 0px` 临界阻尼渐入，修复 `Reduced` 模式下 `p3r_wipe_progress` 持续重绘；
  - `panels/echo_panel.rs` 星图悬停改由 `ui_motion::spring_value` 驱动节点放大与邻接高光平滑进退，彻底移除拓扑空态与星图静止态无条件 33ms/500ms 轮询重绘，在 `MotionMode::Off` / `Reduced` / 纯白低功耗及静止态严守 0 重绘；
  - `events_panel.rs` `BusOutbox` 新增可折叠「灵犀单轴事件脉冲时间线」，按时间顺序融合 Events / Waker / Ask / Outbox 条目并保留权威数据源，无共同稳定关联 ID 时诚实标注「独立记录 / 关联缺失」，绝不按时间伪造因果边。
- **ECHO 科研级双时态冲突证据链 + 离线确定性消融 Runner**：
  - `src/db/echo-temporal.mjs` 新增 `computeBitemporalConflictProvenance` 纯函数，按事件时间、记录时间、有效时间窗与安全同源 supersede 链生成有界排序修正与结构化 `temporalProvenance` 诊断字段（严禁跨 source、歧义 ID、append-only 建冲突边）；`src/db/echo-hybrid-search.mjs` 写入独立 `rankScore` 排序、严格保留原始 `score` 与 `evidenceScore` 且不越权覆盖 CRAG 判定；
  - 新增 `benchmarks/v3/echo-ablation-runner.mjs` 离线确定性四臂消融 Runner（`full_v422` / `no_bitemporal_conflict` / `no_signed_rerank` / `lexical_baseline`，三重 SHA-256 指纹绑定，不补零不造假），同快照实测 `full_v422` 相对 `lexical_baseline` Recall@1 `+20pp`（`0.80` vs `0.60`）、MRR@10 `+10pp`（`0.80` vs `0.70`）、旧事实压制率 `1.00` vs `0.00`、负样本诚实弃权率 `1.00` vs `0.00`、Provenance 完整率 `1.00` vs `0.00`。

## [4.2.1-preview.1] — 2026-12-14

AgentSoul v4.2.1-preview.1（`v4main` 预览轨；稳定轨 `ASstable` 维持 `v4.1.2`）：

- **移动端 ↔ PC Core 全链路闭环与桌面配对控制面**：`GET /api/chat/status` 与 `GET /api/pairing/status` 增量透出 `remoteAcp` 实时遥测（`enabled / wsPath / activeConnections / activeSessions / pendingApprovals / lanUrls / memsyncEnabled`，零凭据泄露）；新增受回环 + `X-Soul-Token` + `SOUL_READONLY` fail-closed 保护的 `POST /api/pairing/acp` 原子持久化热切换；新增端到端模拟移动端联调单测（48/48 PASS）并验证 `mobile/` 纯 Rust 核心 `soul-core` (348) + `soul-llm` (106) 共 454/454 单测全绿；桌面端手机配对页新增「移动端远程灵魂 · ACP v1 与记忆同步」状态卡与一键复制 `ws://.../api/acp/ws`。
- **换气检查点「时间旅行（Checkpoint Diff & Rewind）」前后端闭环**：基于零丢原话只追加控制帧，开放 `GET /api/sessions/:id/checkpoints`、`POST /api/sessions/:id/checkpoints`、`GET /api/sessions/:id/checkpoints/diff`、`POST /api/sessions/:id/checkpoints/:cpId/rewind`（自动先建 `pre-rewind-safety` 保护快照，支持反悔回溯，23/23 PASS）；桌面端右翼 `Telemetry` Tab 新增可展开「换气时间轴 · 检查点时间旅行」区块（手动打书签、对比当前差异预览、两步二次确认安全回溯）。
- **低性能开销物理弹簧微动效体系 Phase 1**：`compact_toolbar_header` 底部 2px 霓虹光刃升级为临界阻尼物理弹簧滑动指示器、六槽令牌分段条升级弹簧平滑缓动 + 锁死边界棱镜微光点、右下角全局前景 Toast 升级弹簧滑入淡入；严格遵守收敛即停重绘、`MotionMode::Off` 与纯白低功耗零开销瞬切。

## [4.2.0-preview.1] — 2026-12-14

AgentSoul v4.2.0-preview.1（「棱镜 · Prism」`v4main` 预览轨；稳定轨 `ASstable` 维持 `v4.1.2`）：

- **共创对齐与移动端底座**：目录级精准对齐 `origin/dev` 移动端 `0.4.0`（FFI 18 + Android / iOS SwiftUI / 鸿蒙 NEXT + MEMSYNC）、PC 端通用 `/api/acp/ws` ACP v1 服务端（4/4 端到端测试 PASS）与独立实时语音插件 `plugins/live-voice/`；
- **社区 PR / Issue 彻底清零**：合入并加固 PR #63（AuraBot 人格列表空字段与 `body+content` 共存容错解析）、干净重写 PR #64（`build/Setup.cs` 升级前等待子进程退出并在 5 秒确认后再释放句柄 + 原生 `/RESTART`，`csc /langversion:5` 编译 0 错）、根治 Issue #60（`mount-preflight.mjs` 独占临时空库不误删旧 `preflight-1` 且失败返非零）、吸收 Issue #40 全过程行为监督（4-gram `error_loop`、`redundant_testing` 三模式 + TDD 零误报、写宽限 + 渐进式冷却轻推）；
- **ECHO v4.2 记忆内核双破局与数学反例清零**：新建 `echo-temporal.mjs` 中英双语绝对/相对时间解析与双时态加权；扩展双语多跳聚合触发词与会话多样性配额；引入 CRAG 软分层豁免与单峰安全快轨；彻底清零 3 处数学反例（弱新证拓扑线性扩张投影、来源限定负边身份谓词、`budget-arbiter` 单页预算硬上限）；Golden 80 实测 Recall@5 `98.4%`、负例拒答 `16/16` (`100%`)、P95 压至 `135.2 ms`；
- **点亮 Wave 6 Harness v4 真实后端与桌面端白盒驾驶舱**：`/api/coding/*` 正式接入 SQLite WAL `RunStore`、Worktrees、ReviewEngine、ProjectHooks 与 Ownership（告别内存假壳与 12ms 假回执）；`/api/huanqi/panel` 透出六槽令牌分布、Prefix Cache 边界、dSB 三态打包决策与 Watchdog 状态；桌面端落地 ECHO 白盒归因抽屉、GeneVault/Isotropy 观测台、右翼 `工程 / Runs` 驾驶舱（直连双栏 Diff）与六槽/dSB 实时透视条（396/396 PASS）。

## [4.1.2] — 2026-12-14

AgentSoul v4.1.2 灵犀出站全链路闭环与桌面端 Tide R2 × HORIZON×P3R 布局减负稳定版（`ASstable` 稳定轨）：

- **灵犀 / AuraBot 出站 5 处连环契约根治**：补齐 `CoreOutboxEnvelope.runtime`；在 `acquire_lease_from_core` / `renew_lease_with_core` 与出站构造/重试链路保底回填被 Core 公开视图隐藏的 `instance_id`；`http.mjs` 兼容解包 Rust `payload.message` / `payload` 并补严非字符串 `kind` 400 校验；`send_poke` 对齐 `OUTBOX_PORT` 白名单并路由至 `gateway.poke`；响应体双侧对齐 `externalMessageId`，彻底根治 `core_outbox_http_403:CHANNEL_LEASE_REQUIRED` 及后续隐性 `EMPTY_OUTBOX_MESSAGE` / `Unconfirmed` 断链。
- **桌面端全面沿用 Tide R2 × HORIZON×P3R 液璃典藏布局**：新增 `compact_toolbar_header`（40px 单行合并页头 + 底部 2px 光刃子页签）与 `Order::Foreground` 右下无遮挡浮层 Toast；设置页宽屏重构为左 `196px` 固定目录 + 右侧独立滚动正文区，彻底消灭顶部 5 层横幅叠罗汉；主题中心移除重复低功耗横幅、按需折叠 P3R 舞台并消除非商店页死按钮，让 2–3 列液璃主题大卡直占首屏；灵犀顶栏收口为极简租约微胶囊 + 按需告警横幅，灵犀/团队/插件等宽摘要条精确扣除间距防右溢，版本不匹配浮层补齐不透明底板与最大宽约束。

## [4.1.1] — 2026-12-14

AgentSoul v4.1.1 深度 Debug 与全站 HORIZON × P3R 液璃美学精调版本（`ASstable` 稳定轨）：

- 根治灵犀通道永久误报 `offline`（入站 OneBot `Meta` 心跳自愈 + 周期 `get_login_info()` 重探 + 断连即时上报 + 建连前 TCP 预探消除未建连租约空转，`agent-soul-kernel` 70/70 单测全绿）。
- 清零 11 项 Node Core / Harnesses / Web P0/P1 缺陷：`gh` 真实多路径探测、DPAPI SecretStore 与邮箱激活、插件离线卸载防 200 假绿、双轨更新透传、v4.1 路由鉴权白名单、换气参数与多会话预算隔离、动态工作区、`sessionPresets` 持久化、自净游标分页与 `shell.html` 纯图发送/历史回放/防幽灵气泡（82/82 全绿）。
- 桌面端解除开发者模式死锁并补齐 10 项操作回执、支持 Windows 安装器 UAC `runas` 与更新退场强停托管 Core；全站落实折射 `<= 0.06`、内层磨砂浮雕面、无框 2px 光刃、左侧 68px 安全净空、`09 GLM` 墨炭翠玉独立色相、9 大官方模型名、双核光纤拓扑、32px 紧凑供应商带与 384 MiB 纹理 LRU（390/390 全绿）。

## [4.1.0] — 2026-12-14

AgentSoul v4.1.0 稳定性与集成版本：合入四项稳定修复与发布工程，装配开发者生态本地工作台，并统一基准和发行晋级口径。

- 修复 AuraBot 出站租约错误诊断与恢复、超大上下文帧读取、Web 图片粘贴/拖放/文件选择、ECHO OOV 兼容和插件默认 effect 契约；同步校正 Golden 80 历史结果。
- 增加 RSI 合成索引构建、覆盖全部 Node 测试文件的必跑门禁、CI 工作流和分轨发行工具。
- 增加开发者账户、高级调试、共创交流及插件商店的本地 Core 路由与 Rust 设置页。保持 loopback、`X-Soul-Token`、`SOUL_READONLY`、账户权限、隐私扫描和 PluginHost 契约门禁。
- 吸收前端设计包的主题交接和视觉验收方法；指定 AgentSoul 统一记忆基准 v3.0 为权威基准，发行轨为 `dev → v4main → ASstable`。

# Changelog

> 本文档完整承接原 `README.md` 的历史版本更新记录，保留 AgentSoul v4 的演进脉络、缺陷根因剖析与当时实测验证记录。
>
> **实测口径收口说明**：早期版本记录中曾包含若干偏高的描述措辞（如“100% 向下兼容”“31 层工业级”“95–99% 缓存”“100% 全功能对齐”“100% 独立自治”“5 大工业级”等）。整理至本文件时已在对应条目处按实测边界收口并加注说明；项目当前的准确能力边界与实测基线请以 [README.md](README.md) 为准。
>
> 历史单版发布说明已归档至 [`docs/releases/`](docs/releases/)，根目录保留 [3.3.0 发布说明](release-notes-3.3.0.md)。

---

## [4.0.1] — 2026-12-13

v4.0.1 生产实测热修版：针对本机生产端 v4.0.0 全链路体检中定位的 7 项 P0 与 6 项 P1 问题完成 Node/Web + Rust 双端闭环修复与回归验真。

- **灵犀（`presence`）与桌面端全链路修复**：`PresenceStatusResponse.brand` 兼容对象/字符串并补充 `transportConnected`、`EventsIngressView.last_error` 兼容错误对象/字符串且面板显式报异常；统一 Rust/Node 通道 ID 为 `qq_onebot`、消除 400 死循环并补齐 WS 建连/断连即时 `transportConnected` 续约与 `preferredOwner` 让权仲裁；Web `presence-studio.js` 默认对齐 `/api/questions` 兼容 `open`；Rust Kernel 启动消费 `snowluma.auto_start`，`server.mjs` 放宽 SnowLuma/TTS 代理超时至 15s；修复旧 AuraBot 迁移 4 处偏差并收口 `/api/aurabot` 脱敏输出。
- **全站 P0/P1 路由与降级修复**：`/api/huanqi/panel` 无外部 Bridge 时优雅降级返回 200；`core-entry.mjs` 解除对 Wave 7 `/api/federation/jobs*` 与 `/api/federation/coordination/*` 的 503 截胡；桌面端对齐 `/api/system/restart-core`、`/api/p/soul-swarm/swarms/:id*`、`/api/sessions/search` 与 `/api/p/watchdog/*`。
- **ECHO 软白化 CRAG 连续性修复**：`src/db/echo-hybrid-search.mjs` 消除 `softwhite` 下 `vecPart` 在 `topZ < 2.6` 处的断崖清零，保留全部 Wave 2 锁不变量。

---

## [4.0.0] — 2026-12-13

AgentSoul v4.0.0 正式大版本发布：完成 **Wave 0–10 全栈架构升级**与**社区反馈拖放附件 + `gh` CLI 一键 Issue/PR 协作闭环**，涵盖大库零阻塞稳态、可证明换气与离线 RSI 治理、几何软白化与精确带符号重排、VCTX-100M 零新工具虚拟上下文、Harness v4.0 长程工程底座、5+ 宿主 Ed25519 跨宿主协调、灵犀（`presence`）原生事件层、`.soultheme` v1.1 动态开放视觉协议，以及 Creative Studio v5 拆层/视觉 QA Gate 与像素穿透 Live2D 桌宠。

### Wave 0 · 大库止血与工具协议稳态

- **窗口快照按源/模型/维度字节指纹增量校验**：按数据库、索引源与模型键隔离窗口快照，通过 SQLite 侧 BLOB SHA-256 摘要 + `PRAGMA data_version` / `total_changes()` 交叉验证替代逐 float 扫描，命中缓存零 BLOB 读取、增量仅读新增行，同长度原位改写与跨连接删除即时生效。
- **非阻塞反射与独立查询工作线程**：将只读文件库混合检索、L0 账本索引冷启动与 L2 原文水合迁入 `echo-query-worker.mjs`（20 ms 锁超时、15 s 请求上限、贯通 `AbortSignal` 取消并回收失响应线程）；元数据库/向量分库独占写锁期间主线程 50 ms 定时器实测保持 `61–64 ms`，遇锁优雅降级返回空召回并记 `ECHO_QUERY_BUSY`。
- **工具调用协议按 `turnId + step` 精准配对**：按步合并同批调用（兼容无步号老帧 `batchSize` 还原）、在预算裁剪之前就地修复缺失/孤儿/重复工具结果并补 `[tool result unavailable]`，避免错位消息触发协议类 400；校准 3 条过时默认配置测试断言。

### Wave 1 · 可证明换气、基准体系与 RSI M1/M2 防自反馈

- **可复现公开基准与换气前缀复用实测**：三进制检索基准新增粗排/精排/总耗时 P50/P95/P99 与纯浮点扫描加速比；Golden 80 题支持真实本地 ONNX 与 ×1/×10/×30 干扰规模曲线（`Hybrid` 在 ×1/×10/×30 下 Recall@5 保持 `82.81%` (v4.0.0 measured value. The earlier 100.0% claim conflicted with the report because OOV abstention lacked a verified quote bridge. The v4.1 fix raised the same Golden 80 result to 98.4%.)）；真实 `AgentLoop` 10 轮 30 请求回放中，缓存感知模式跨轮前缀复用率 **`99.12%`**（旧模式 `55.71%`），双模式均 `20/20` 逐字节无损回查工具原文；新增公开基准统一入口与三套外部适配器契约校验。
- **RSI M1/M2 防自反馈与审批发布门禁**：助手回复引用与忽略仅记诊断、不再隐式改写默认内核适应度或图边权（保留 `useLegacyImplicitFitness: true` 供显式 A/B）；人工治理写入口强制要求 `verifiedHumanAction: true`（1,000 轮回放验证 0 隐式权重/图写回、2,000/2,000 门牌回查成功）；Darwin 默认仅生成提案至 `echo-genome-proposals/`，正式发布与回滚要求真实非合成 ONNX 来源证明及 HMAC-SHA256 候选绑定票据（`echo-darwin-release/1`）。
- **评测分区防泄漏审计（W1-C）**：新增 `tools/echo-rsi-audit-splits.mjs`，核查会话/文档谱系、NFKC 精确重复、5-gram MinHash + 精确 Jaccard、重叠窗与前向时间泄漏，225 组注入泄漏 100% 检出。

### Wave 2 · 软白化几何帧、无量纲 Z-score CRAG 与 L0 先验重构

- **低秩主轴谱压缩与自适应软白化**：新增 `src/db/echo-isotropy.mjs`（≥ 32 条样本、固定种子低秩子空间迭代、语料自适应阻尼、5,000 对背景标定），内置 WebAssembly SIMD 投影与 JS 回退（512d 12,000 条建帧 `0.794 s`、复用帧投影 `0.0048 ms/条`）；严格校验特征值、正交单位范数与内容 SHA-256，原始向量 BLOB 零改写。
- **无量纲 Z-score CRAG 与 OOV 硬锁加固**：白化候选按无量纲 Z-score（`2.6σ / 4.5σ`）参与 CRAG 判定，原始余弦仅留诊断；仅真实执行过的 Cross-Encoder 精排概率 `>= 0.85` 且具备一跳向量支撑时可豁免 OOV，纯 Hopfield 候选禁止豁免；领域词提取与强符号共用科学计数法/数值区间排除规则；Kernel 去重截断后按最终交付候选重判 CRAG，精排返回后重读实时废止链防止并发失效条目标高分。
- **L0 默认先验提分替代盲目短路**：L0 默认在 CRAG 前以首位 RRF 分 `8%` 上限合并先验（硬规则仅全文匹配短路），80 题实测误截率由 `1.25%` 降至 **`0.0%`**。

### Wave 3 · 精确指针负边、带符号图重排与 Blume-Capel dSB 三态打包

- **精确作用域指针废止与 `signedEdgeRerank`**：新增 `src/db/echo-signed-rerank.mjs` 与物理隔离侧表 `ge_conflict`（独立于 `ge` 与 HMM 正向传播）；严格执行 DB 级跨源歧义检查与全链路 `append_only`（如日记及引用原话）免疫，CRAG 与 OOV 判定严格前置在带符号重排之前；36 案例消融显示同主题无辜原话误伤率与 `append_only` 误覆写率均由 `100.0%` 降至 **`0.0%`**，Top-48 稳态 P95 **`0.3876 ms`**。
- **经典确定性 Blume-Capel dSB 三态换气打包器**：新增 `src/memory/huanqi/dsb-packer.mjs`（36 步确定性经典数值算法，非量子计算），按实际序列化 `[ptr] body` 与 `runtimeTail` 差分计量统一成本，硬约束超窗显式回滚并返 `INFEASIBLE_HARD_BUDGET`；后置在历史裁剪之后仅消费剩余窗口，逐位保护 `computePrefixFingerprint` 与工具配对。60 子图混合消融中，净价值相对 Greedy 提升 **`+33.67%`**、相对 Knapsack-Density 提升 **`+9.41%`**（冗余触发率 `0.0%`，64/128 节点 P95 分别为 `0.3845 ms / 0.4247 ms`）；诚实披露纯无耦合控制组仅 `+1.01%` 边际补缝收益。
- **公理化数学基础归档**：沉淀公开技术文档 [`docs/v4/echo-mathematical-foundations.md`](docs/v4/echo-mathematical-foundations.md)，系统给出六条原文记忆公理、谱压缩几何边界与反例分析。

### Wave 4 · GeneVault 只追加事务仓与离线 RSI 引擎

- **只追加不可变 `GeneVault` 事务仓**：新增 `src/memory/echo-gene-vault.mjs`，维护完整 `RecallSnapshot` 版本束、SHA-256 哈希链状态日志（`vault-transitions.jsonl`）、跨进程租约护栏单写者锁、强制 `expectedActiveEpoch` CAS、`PREPARE → 护栏校验 → 原子 rename → COMMIT` 与尾行截断自愈（`fsync` 错误严格透传）；`echo-kernel.mjs` 入口深冻结几何帧防止并发混读。9 类对抗故障 × 100 次安全回滚演练 **`100/100 PASS`**（P95 `133.1 ms`、`0` 并发混读、`0` 原话/人签《墨》丢失）。
- **离线确定性提案器与独立合并门禁**：新增 `src/memory/darwin-search.mjs`（禁用 `Math.random`，实现 `static` / `random_grid` / `scalar_ga` / `qutrit_qiea` / `sep_cma_es` / `map_elites` 六类 ≤ 8 维慢变量提案器，诚实分列 `uniqueEvaluations` 与 `cacheHits`）、`tools/echo-rsi-merge-gate.mjs`（硬拒合成指纹与缺配对 CI、忽略不可信提案放水策略、签发全字段绑定单次消费票据）、`tools/echo-rsi-shadow.mjs` 与严格 A6 反数据窥探消融 `tools/echo-rsi-ablation.mjs`（每方法仅 1 冻结候选单次盲审 `holdout`）；新增 6 条 fail-closed 鉴权的 `/api/echo/vault/*` & `/api/echo/isotropy/status` 观测与审批路由。

### Wave 5 · VCTX-100M 零新工具虚拟上下文引擎

- **零新增 LLM 工具接入（`addedLlmTools === 0`）**：新增 `src/vctx/`（`corpus-ptr.mjs`、`corpus-pager.mjs`、`struct-tree.mjs`、`budget-arbiter.mjs`、`corpus-mmu.mjs`）并与既有 `ptr.mjs` / `ptc-runtime.mjs` / `ptc-worker.cjs` 薄合流，统一支持 `corpus:` 门牌、`realpath` 防符号链接/junction 逃逸、跨块与任意长度多行 PEM/高危 KV 入口脱敏、原始 UTF-8 零漂移偏移、单遍严格 JSON 物化，以及不可突破的 **`64 KiB`**（`65,536 B`）输出硬顶。
- **脱值路标结构树、两阶段预算仲裁与双层 LRU MMU**：零 LLM 生成脱值路标树（规范 6 元键 + 全字节流式 SHA-256 + 磁盘缓存完整性及数值泄漏双校验）；固定槽超预算显式返回 `VCTX_FIXED_SLOTS_EXCEED_BUDGET`（30 轮增长 `0` 溢出）；128 MiB 内存 / 512 MiB 磁盘 LRU MMU 支持先预留后分配、紧致切片拷贝与真实目录瞬时峰值守卫。真实 **`100.00 MiB`**（`51,200` 页 / `1,068,605` 行）端到端压测：Worker `scanLines` **`718.79 ms`**、堆增量 **`13.62 MB`**、主线程事件循环 P99 **`19.35 ms`**、结构树挂载 `1,267.54 ms`、热/冷切换 `0.067 ms / 62.287 ms`。

### Wave 6 · Harness v4.0 工程底座与 Codex 风格开发者工作台

- **`TaskRun` 持久执行层与冷启动对账**：新增 `src/harness/{task-run,run-store,checkpoint,watchdog,tool-executor,tool-policy,ownership}.mjs`，基于 SQLite WAL + `synchronous=FULL` 与带 SHA-256 校验的滚动检查点（保留最近 3 份、剥离敏感/推理字段、自动截断损坏 JSONL 尾帧），支持父子任务预算单调继承、级联取消、乐观锁续跑与未确认外部写操作防盲目重试对账。
- **隔离并行开发、独立审查与开发者工作台**：新增 `src/harness/{git-service,worktrees,review-engine,review-triggers,project-hooks,package-publisher,coding-http}.mjs` 与 `src/web/dev-account-http.mjs`，打通 Git Worktree 隔离、文件所有权写锁、绑定变更快照的 P0/P1 审查修复循环、项目级 Pre/Post Hooks、RFC 8628 设备码开发者账号授权与隐私预检投稿代理。

### Wave 7 · 5+ 宿主自接入协议与 Ed25519 跨宿主协调

- **7 项宿主注册表与四态实测验真**：保留旧版 5 宿主默认契约完全兼容，升级 `GET /api/harnesses?apiVersion=2` 提供 5 主平台（`codex` / `claude-code` / `antigravity` / `opencode` / `generic-mcp`）+ 2 兼容入口（`dsh` / `zcode`）的四态实测视图（未安装 / 已安装待接入 / 仅 MCP / 全链路已接入），杜绝仅凭路径存在或 HTTP 200 误报假绿。
- **Ed25519 配对、一次性签署审批与闭环验收**：新增 `src/federation/{pairing,coordination,verification}.mjs` 与 `src/adapters/onboarding-prompts.mjs`，落地每实例 Ed25519 公钥配对（`begin/confirm/rotate/revoke`）、RFC 8785 规范 JSON 修订哈希签名、单次消费 CAS 审批账本、只读草稿隔离与急停暂停；提供 `POST /api/harnesses/:id/verify-loop` 隔离空工作区精确 9 字节 `BRIDGE_OK` 闭环验收与 Web/Native 双端自接入 + 协调队列界面。

### Wave 8 · 灵犀（`presence`）原生事件层与六层联动

- **原生统一事件引擎与防双运行时租约**：确立「**灵犀（`presence`）**」原生事件与存在感架构，新增 `src/presence/{config,lease,envelope,coordination-bridge,http}.mjs`；实现旧 AuraBot 配置一次性备份无损迁移（剥离明文密钥、禁止明文写盘）、跨进程 CAS 通道租约（杜绝 Rust Kernel 与 Core 同时直连同一 OneBot 网关造成重复入账与双重回复）、统一多平台 Envelope、原始字节 Webhook HMAC 持久防重放，以及结构白名单公开 DTO（零路径/凭据泄露）。
- **六层联动与平滑兼容**：通过 `coordination-bridge.mjs` 打通事件层、Outbox 统一出站、Waker 审批台账、认知/情绪引擎与 Wave 7 跨宿主协调器的联动闭环，并保留 `/api/aurabot/*` 兼容路由供平滑过渡。

### Wave 9 · `.soultheme` v1.1 开放视觉协议与动态原生运行时

- **免重编译动态主题运行时与开放协议**：升级 `.soultheme` 协议至 `v1.1`（兼容现有 `agentsoul.soultheme/v1` 与 20 套注册主题），在 Rust 桌面端新增 `native/agent-soul-desktop/src/theme_runtime_v11.rs` 打破编译期 `ThemeId` 枚举限制，支持自定义字体、严格单根闭树静态 SVG 图标覆盖与规范化 `sceneSlots` 场景插槽动态加载；导入采用事务化同 ID 原子提交，失败无损回滚。
- **自动化视觉 QA 审核门禁（R1/R2/R3）**：新增 `src/web/theme-audit.mjs`，覆盖 R1 可读性（含新增双底色 `border.default >= 1.65:1` 门禁与存量主题迁移）、R2 安全与版权（真实图片/字体结构解码校验、禁止损坏魔数伪装、外部资产白名单与字节大小强校验）及 R3 响应式约束；同步升级跨端 Theme Studio 创作与投稿链路。

### Wave 10 · Creative Studio v5 双引擎拆层、视觉 QA Gate 与 Live2D 像素穿透桌宠

- **双引擎语义拆层与 8 项自动化视觉 QA Gate**：在 `native/studio-rig` 新增 `decomposer_v5.rs`（统一 Nano Banana 3 云端主后端契约与本地 See-Through/分割兜底，固定源画布坐标与逐层语义清单）、`qa_gate.rs`（覆盖 Z-order 无环、Alpha 缝隙、白边溢色、面部锚点、UV/网格自交、头转撕裂、显存预算与语义完整度的逐层/整模型硬门禁与定点返修）与 `container_v5.rs`（`.soulrig v5` 资产包并兼容既有 `SOULRIG1`）。
- **统一 Live2D 接口与像素级 Alpha 穿透桌宠**：新增 `src/web/live2d-pet-http.mjs` 统一 `AvatarPackageManifest` 能力协商、异步导入/QA 任务追踪、磁盘 `catalog.json` 持久化防篡改校验与严格 CAS/鉴权收紧；桌面端新增 `native/agent-soul-desktop/src/pet_hit_mask.rs` 逐像素 Alpha 命中穿透（透明区自动穿透底层窗口、角色本体响应拖拽/互动、高 DPI/多屏重算与快捷恢复交互），并上线双端对齐的「Live2D 与桌宠」7 区段设置页。

### 社区协作体验 · 反馈弹窗拖放附件与 `gh` CLI 一键 Issue / PR

- **原生拖放附件与全链路脱敏净化**：桌面端 `github_feedback_ui.rs` 与后端 `github-collab-http.mjs` 新增文件拖放与附件管理，自动执行字节级 EXIF/XMP/tEXt/iTXt 元数据剥离（PNG/JPEG/WebP）、文件魔数校验（拦截 PE/ELF 伪装文本、SVG 脚本与 Zip Slip/路径穿越）及文本凭据/邮箱/IP/路径脱敏；任意附件增删或模式切换即时使预览 `contentHash` 失效强制复核。
- **`gh` CLI 一键直发 Issue / Fork Patch PR**：小日志自动内联、大日志自动走 Gist、去 EXIF 截图走 Fork 分支挂载，全参数列表传参零 shell 注入，未安装或未登录 `gh` 时保留浏览器降级路径。

---

### 3.3.0（2026-12-11）

- 发布 ECHO-T0 Rust 三进制召回，支持粗排后浮点精排、快照和增量同步。
- 换气 v3.1 默认启用缓存感知折卷，CCP 增加 FocusState 与 CompileManifest。Hopfield 一步多跳进入默认关闭的灰度阶段。
- Darwin 每周计划支持持久化与跨重启补跑。其历史发布行为在 4.0.0-dev 中迁移为仅生成提案。详见 [3.3.0 发布说明](release-notes-3.3.0.md)。

### 3.2.0（2026-12-11）

- ECHO 加固只读门禁、无关问题弃权、锚点级废止与多源向量化。提供本地 ONNX Reranker 和确定性工具输出压缩。
- Darwin 加入 Dev/Holdout 双榜和默认评估器的合成回退护栏。此时的在线引用与忽略仍可温和调权，普通记忆的自动晋升和沉降已收窄。
- 发布情绪认知、PTC 预设和原生桌面主题能力。

---

### 3.0.1 Darwin-ECHO 离线进化自包含评测器热修（2026-12-11）

- **修复神经观测台「离线 6 代进化」报错 `runEvolutionCycle requires evaluateGenomeFn`（详见 [`release-notes-3.0.1.md`](release-notes-3.0.1.md)）**：新增纯 `src/db/` 自包含双源默认评测器 `src/memory/darwin-evaluator.mjs`（80 题 Golden Benchmark 优先，便携版自动切换内置 5 类精选语料）并接入 `echo-kernel.mjs#evolveNow()`，实测生产端 `POST /api/echo/darwin/evolve` `200 OK` 正常进化。

---

### 3.0.0 ECHO v3.0 神经记忆进化内核、换气 v3.0 虚拟内存、双端神经观测台与全页真机零假绿稳定版（2026-12-11）

- **ECHO v3.0 神经记忆总线 & 四路融合检索（详见 [`release-notes-3.0.0.md`](release-notes-3.0.0.md)）**：
  - 四路动态融合强化精确符号/命名等价、Entity-Bridge 2-Hop 多跳、泛词 IDF + CRAG 弃权门控与跨表级联废止链（80 题 Golden Benchmark：Recall@5 `51.6% → 92.2%`、2-Hop `25.0% → 100.0%`、负样本弃权 `100.0%`）；
  - 新建统一记忆总线 `EchoMemoryKernel`（L0/L1/L2 反射弧分层唤起、回合反馈适应度演化、Darwin-ECHO 默认关闭/手动或显式开启/单轮上限 20 题）与 10 条 `/api/echo/kernel/*` & `/api/echo/darwin/*` 路由。
- **换气（HuanQi）v3.0 虚拟内存上下文引擎**：
  - 新建 `src/memory/huanqi/step-masker.mjs`（Cache-Aware 96 KB 压力门控 + 保留最近 3 步完整原文 + 报错/写操作/活跃锁五重硬免疫 + 不可变门牌 `v4log:<sid>#seq=<N>`）与 `working-set.mjs`（三层虚拟内存水位分解 + ECHO 双向分页契约 + 防 0-token 空压守门）。
- **模块化架构解耦、双端 UI 精修与全页真机 Debug 清零**：
  - 新建 `src/memory/index.mjs`、抽离 `huanqi-routes.mjs` 与 `system-v3-routes.mjs`（`/api/v3/architecture/status`）；双端上线三段式肺活量条、工具卡片一键「无损回页」胶囊、连续换气横幅合并与「🧬 神经观测台 v3」第 8 记忆子页；
  - 清零双端新手向导 3 处假绿隐患、`/settings` 首屏假脏浮条与窄屏导航错位、索引摘要 SQLite 警告噪音及 `/chat`/`/plugins` 折行截断问题；实测 153 套 Node 测试文件、325 项 Desktop Rust 单测、`--self-check` 与隔离沙盒真机逐页巡检全通过。

---

### 2.6.1 AuraBot 单一真相源零回档、Web ↔ Rust 双端对齐互通、黑洞视界/P3R/壁纸/动效深修、既视感死锁根治与手机双向记忆同步（2026-12-10）

- **AuraBot 单一真相源零回档 & Web ↔ Rust 双端齐平（详见 [`release-notes-2.6.1.md`](release-notes-2.6.1.md)）**：
  - 锁定唯一 `AURABOT_DATA_DIR` 并确立 Rust Kernel 为单一写盘权威；Web 顶栏与 4 大核心页面对齐桌面端，打通 Desktop ↔ Web 主题双向热同步；
  - 合入社区 PR #50 / #51 / #52（安全加固、手机端双向脱敏《墨》记忆同步 `agent-soul-memsync/v1`、更新弹窗 SHA256 误报根治）；
  - 根治换气 36K/50K 截断与肺活量脱节、修补向量分层半迁移、P3R 负空间立绘防裁头与异步解码、DejaVu 3.1.0 打破小样本死锁，并上线双端 5 步新手向导与 AuraBot 4 步 QQ 向导。

---

### 2.6.0 十一曜旗舰美学与四分页主题商店、HPA 插件架构、Always-On 主动意图情绪引擎、GitHub CLI 协作反馈与桌面动态壁纸挂载（2026-12-10）

- **十一曜旗舰原生美学体系 & 社区大师三件套一等实装（详见 [`release-notes-2.6.0.md`](release-notes-2.6.0.md)）**：
  - 原生桌面端升级至 11 套一等主题（新增 `P3R Reload` 午夜电青斜切风 + 9 角色 18×4K 壁纸动态速切与对角线转场、`Horizon Porcelain` 视界瓷白光学内棱镜、`Horizon Void` GLSL 330 Core 引力黑洞吸积盘着色器 + CPU 自动回退），全 11 主题 × 5 级表面 100% 通过 WCAG 2.1 AA/AAA 对比度门禁。
  - 实装阅读场景自动降暗背景（`<= 0.20`）、联动实时主导情绪的绕边流光边框（`MoodBorderBeam`）、Rack-Focus 景深暗纱，以及 `tools/ui-design-gate.mjs` 美学反模式自动化门禁。
- **四分页主题中心工作台 + 在线社区商店 + Win32 `WorkerW` 桌面动态壁纸挂载**：
  - 主题中心重构为「旗舰十一曜 / 在线社区商店 / 五维深度工坊 / 打包投稿与 PR 发布」4 分页；支持直连 `v4main/themes/registry.json` 拉取商店、10 秒试穿（`Esc` 还原）、一键安装/卸载与按需下载 4K 扩展包（HTTPS 白名单 + 302 SSRF 拦截 + SHA-256 + Zip Slip 防护）；吸收 HORIZON（MIT）Win32 `WorkerW` 桌面壁纸挂载（兼容 Win10 / Win11 24H2 `RaisedDesktop`，全屏遮挡自动 0% GPU 休眠）。
- **内置 GitHub CLI (`gh`) 协作引擎 & 一键脱敏提 Issue**：
  - 底栏新增「反馈 / 提 Issue」原生弹窗，支持自动收集 `privacy-guard` 双重脱敏诊断快照预览、调用 `gh` CLI 直发 Issue 或主题 PR，未安装/未登录时优雅降级至浏览器 OAuth / Web 预填链接。
- **合并 `dev` 核心架构突破（HPA v1.2 + Always-On Intent v2.5 + GSV.CPP 按需接入）**：
  - 完整合入 6 模块 HPA 插件架构与热重载生命周期、`always-on-intent v2.5.0`（Rust 确定性状态机 + 1,228 行可维护情绪引擎 + 桌面端认知双子页情绪池工作台）、`core-guard` / `echo-live` / `peer-watchdog` 稳定性修复与 `mobile/` 契约对齐；`gsv.cpp` 保留轻量接口与 `gsv.cpp/install-gsv.ps1` 按需一键安装（不预装大模型）。

---

### 2.5.0 原生 8 主题一镜到底美学升级、AuraBot 纯 Rust 吸收与事件层工坊、无痛更新、Harness 精细配置与社区皮肤中心（2026-12-09）

- **原生 8 主题全量美学精修 & 一镜到底动效（详见 [`release-notes-2.5.0.md`](release-notes-2.5.0.md)）**：
  - 清零 27 个 Rust 文件硬编码漏色，补齐全部 8 主题 × `surface_0..=surface_4` 全表面 WCAG 2.1 AA 对比度门禁（0 违规项）；打通 `FontRole` 7 档与 `font_scale`（0.85x–1.35x）零截断缩放；全仓 56 处裸动效 100% 接入 `MotionMode`（`Off` 零多余重绘）；移除 160ms 全屏黑幕，落地「灵境 ↔ 对话右翼」Live2D 共享坐标镜头推移（`HeroStageMorphState` + `RectSpring`）、全站 L2 模态 `ModalPop` 渐进景深与 240ms 平滑换肤。
- **彻底退役「星系（Galaxy）」& 根治社区 P0 Bug**：
  - 无损迁入 Rust Kernel 行数、宿主管线接入数、联邦星网在线数与手动遥测刷新至灵境 HUD，彻底移除旧星系代码路径；根治 `kernel-client.mjs` 快照假死、ECHO 面板三行 `无读数`（`fillSoulStats` 自由变量 `ReferenceError` 与 Rust 委托孤岛）、`Capability` 长文本撑爆弹窗黑屏、Ops 假消息、`echo-authority-view` `freshness` 与 `ledger` 配置回显；提前合入 `dev` 跨语言 API 契约门禁、关闭窗口 `X` 托盘确认、`CoreRecoveryTracker` 冷启动自愈、F5 刷新与托盘重启。
- **无痛检测更新（`v4main` GitHub Release 权威源）**：
  - 零新增 Rust TLS 依赖（Core Node 代理 + 白名单域名防 SSRF + `SHA256SUMS.txt` 强制校验）；底栏常驻版本更新胶囊、启动仅温和提醒一次（支持跳过此版本）、同时提供便携版一键原地热替（保留 `data/` 与密钥）与打开目录手点双模式。
- **Harness 逐模型精细自定义 & 灵魂机制设置窗 & 对话区肺活量微条**：
  - 融合 `dev` 三协议轮内推理链透传（OpenAI/Anthropic/Gemini）与上下文窗口自动拉取/1M 默认/手动覆盖/跨上游关思考兼容；支持草稿探测保留上游元数据、逐模型自定义视觉多模态开关（联动对话传图门禁）、上下文窗口、MaxTokens 与思考强度挡位预选；开放全部 27 项换气/水位/压缩/退化/自治/ECHO/HMM 参数热生效设置；对话输入框上方新增 3.5px 呼吸「肺活量」微条与一键优雅换气。
- **社区皮肤中心 (`themes/`) + `.soultheme` 打包 + 一键社区 PR + `.microrig` 活体校验台**：
  - 仓库顶层新增权威 `themes/` 目录并迁入原生 8 主题与 `_template/`、`registry.json`（制定 `<= 2MB` 轻量进 git、大型 `.microrig` 走 `externalAssets` 红线）；桌面端皮肤中心动态加载 `GET /api/themes` 解锁无限社区主题，内建 6 色可视化编辑 + WCAG 实时体检 + `.soultheme` 一键打包/SHA256 导入 + 一键生成 `v4main` PR 投稿包 + `.microrig` 20 字节魔数/CRC32/隐私校验台。
- **AuraBot 纯 Rust 转写吸收 & 事件层 Soul 化原生工坊**：
  - 新建纯 Rust 核心库 `native/agent-soul-aurabot/`（7,639 行，零外网新依赖：RFC6455 WS、OneBot v11 双通道/断线补发、上游 `v1.3.2+` `leak-guard` 防泄露清洗、SQLite 账本与 `/aurabot/api/*` 路由）并挂载进常驻微内核 `agent-soul-kernel`；桌面端事件层落地 6 组 16 视图 Soul 原生「AuraBot 工坊」（4,273 行，0 硬编码色、0 外部浏览器外跳）。

---

### 2.4.3 MicroRig v4 一镜到底流式播片引擎、星语猫娘 12 段双向全动与 `pack-microrig.py`（2026-12-08）

- **MicroRig v4 一镜到底过渡播片引擎（`v2.4.3`，详见 [`release-notes-2.4.3.md`](release-notes-2.4.3.md)）**：
  - `MicroMotionActor` 新增 `PoseVariantSpec` 多姿态交叉淡入淡出（v3，280ms 零黑闪 + Anticipation 微弹跳）与 `TransitionClipSpec` 单纹理按需流式播片（v4，`enter_clip` / `exit_clip`、跨姿态链式连播、缺省自动倒放、首尾 2 帧羽化、`master_weight` ROI 鬼影压制），峰值仅多占 ~2.5 MB 显存，100% 向后兼容 v1–v3 容器；`MAX_BLOB_COUNT` 扩展至 `1024`。
- **随包内置「星语猫娘」12 段双向一镜到底 `.microrig`**：
  - 以 `assets/v22/themes/gemini-starcat/gemini-starcat.microrig`（`20.91 MB`，266 块：1 主图 + 7 脸部 ROI + 6 定格姿态 + 12 段双向 252 帧 WebP 过渡片）替代旧版 `.soulrig`，同步补全 `src/web/avatars/gemini-starcat/` 9 姿立绘包与 `tools/make-dist.mjs` 打包断言。
- **开源打包 CLI & SoulRig v6 镜像**：
  - 新增 `tools/pack-microrig.py`（支持 `--strict-pose-size`、CRC32 往返自校验与 `--inspect`）；同步镜像 SoulRig v6 粘合绑定与零发白脸部渲染修复至 `native/studio-rig/` 与 `soulrig_stage.rs`。
- **实测与门禁基线**：`agent-soul-desktop` `cargo test --offline` **264/264 PASS（0 warnings）**、`AgentSoulNative.exe v2.4.3 --self-check` **11/11 PASS**、`findUserPathsInBinary` **0 hits**、`privacy-guard` **0 violations**。

---

### 2.4.2 原生主题中心、双子星猫 83 层活体、SoulRig v5 镜像与双向联邦（2026-12-08）

- **原生 Rust 主题中心 & 第 8 套旗舰主题 `11 · Gemini Starcat`（`v2.4.2`，详见 [`docs/releases/release-notes-2.4.2.md`](docs/releases/release-notes-2.4.2.md)）**：
  - 原生桌面端新增 `theme_center.rs`（8 套 WCAG 2.1 旗舰主题画廊、Hero 对比度实时读数、Live Preview Dock + `Esc` 无损还原、5 轴 `ThemeOverrides` 原子持久化与 JSON 剪贴板导入导出）；Web 端同步上线 `/themes` 声明式主题中心（`agentsoul.theme/v1`、零闪烁 `theme-engine.js`、5 表面材质与 `AGENT_SOUL_READONLY=1` 只读门禁）。
- **随包 83 层 `gemini-starcat.soulrig` 活体 & SoulRig v5 Phase 1/2 镜像**：
  - 随包内置 `assets/v22/themes/gemini-starcat/gemini-starcat.soulrig`（83 图层，3.47 MB），`StageController::load_for_theme_slug` 自动按 `.microrig > .avloop > .soulrig > stage-mascot.png` 加载驱动；`native/studio-rig/` 同步镜像 SoulRig v5 Phase 1（3D `ProxyHeadShell`、XPBD + 胶囊碰撞、2.5D GLSL 330 NPR）与 Phase 2（`multiview.rs` 三视图融合与 60–90 层分解）。
- **Aurabot 全局桥接 & 多端双向联邦**：
  - 接通 `ctx.provide`、`services.tools` 动态 MCP 透传与 `aurabot_*` 显式写权限清单守卫；启用 Native / Aurabot / Antigravity 多端双向联邦路由与 `agy-agent-soul-bridge` 信箱工作区自动发现。
- **实测与门禁基线**：`agent-soul-desktop` `cargo test --release --offline` **259/259 PASS**、`AgentSoulNative.exe v2.4.2 --self-check` **11/11 PASS**、Node 主题/桥接/联邦/打包/版本一致性回归全通过、`findUserPathsInBinary` **0 hits**、`privacy-guard` **0 violations**。

---

### 2.4.1 社区 PR #47 合流、Android 底座并入、7310 性能止血与协作治理（2026-12-07）

- **社区 PR #47 与 `dev` 干净资产并入（`v2.4.1`，详见 [`docs/releases/release-notes-2.4.1.md`](docs/releases/release-notes-2.4.1.md)）**：
  - 合入 `@moanlixin` PR #47 全部 9 项修复：`studio-rig` 坏 `BlendLimit` 防 panic & `validate` 拒收、NaN `dt` 拦截、f64 长时计时、手势槽 ±1.0 无空档与 14 处内置动作阶跃防闪现、动作层同层交叉淡出；群聊合并窗口硬上限（群 30s / 私聊 20s / 被 @ 2s）；Aurabot 记忆检索按 `chatId` 隔离；网页形象资产 `CSP: sandbox` + `nosniff` + SVG `attachment` 防护头；插件热重载拒绝 `wasm → none` 或静默扩权。同步将 `studio-rig` 5 项核心修复镜像到 `dsh-creative-studio`。
  - 合入 `echo-live-sync` generation 0 会话名支持（含泛化 `\.v([0-9]+)\.` 版本号解析）；并入完全隔离的 Android 移动端底座 `mobile/`（9 commits，Rust `soul-core` / `soul-llm` / `soul-ffi` + Kotlin/Compose 薄壳 + `UI-CONTRACT.md`）。
- **Port `7310` 慢响应与事件循环阻塞根治**：
  - `src/adapters/mcp-tools.mjs`：`soul_health` 彻底移除同步遍历全部会话调用 `s.load()` 的 2 GB 读盘阻塞，改为零同步全扫快速通道（2,224 模拟会话 `<20ms`）。
  - `src/organs/echo-live.mjs`：空源（`E_NO_SESSIONS` / `E_UNEXPECTED`）启用 2m→5m→15m→30m 指数退避并在拿 `meta.sqlite.write.lock` 前廉价只读目录预检，解耦 DSH 与 v4 源写锁生命周期。
  - `src/plugins/peer-watchdog-plugin.mjs`：改为异步追加写入、里程碑节流与 2 MB 文件轮转。
  - `src/web/server.mjs`：`GET /api/sessions` 支持 `?limit=`/`?offset=` 分页切片。
  - `plugins/agy-agent-soul-bridge/index.mjs`：按真实 `lsReady` 诚实上报能力、状态翻转主动重握手，并移除对 `UpdateConversation` 传 `prompt` 的无效调用。
- **Open Issues #43 / #38 闭环**：补全 `dsh-agent-soul-bridge` `package.json` `files[]` 与 `README.md` 能力表、`autonomy-host.mjs` 归一化 `session-` 前缀；`/api/echo/open` 与 `openEchoPtr` 补齐 `v4log:` 回退查 `frame_index` / `SessionStore` 原文（防路径穿越 + 过受众隔离）。
- **README 瘦身与协作治理**：`README.md` 瘦身至实测清爽门面，全量历史迁入 `CHANGELOG.md`，旧版发布说明归档 `docs/releases/`，落盘公开脱敏版 `CONTRIBUTING.md`。

---

### 2.4.0 七曜全站换骨、三栏活体舞台与 `.microrig` v2 引擎（2026-12-07）

- **一母多相「七曜旗舰」全站换骨、黄金三栏活体对话台、L2 景深内核诊断与 `.microrig` v2 活体引擎正式发布（`v2.4.0`，详见 [`docs/releases/release-notes-2.4.0.md`](docs/releases/release-notes-2.4.0.md)）**：
  - **七曜旗舰全站换骨（`native/agent-soul-desktop/src/soul_gfx/`）**：新增 OpenGL 3.3 SDF 硬件渲染与 Vibrancy 毛玻璃子系统（含 CPU 优雅回退），将全部 7 套旗舰主题（**04 深海鲸歌** / **01 玄曜棱镜** / **02 星穹液璃** / **03 天青宋韵** / **08 白昼温室** / **09 星象仪轨** / **10 暖暮书斋**）的几何切角、2K 无字环境底图与对比度门禁（WCAG 2.1 全通过）贯彻至顶栏、底栏、控件与全站 7 大工作台。
  - **黄金三栏对话工作台 × L2 景深内核诊断弹窗**：开箱即见黄金三栏与右翼 30% 无框落地活体舞台（实时呼吸/眨眼/追视/口型，聚焦与静息自适应节流降帧）；点击顶栏 `Core :7310` 或灵境核芯即可触发全屏 OpenGL L2 景深模糊与 45° 双光轨内核遥测诊断弹窗。
  - **全新 `.microrig` v2 活体引擎与四轨统一舞台（`native/agent-soul-desktop/src/stage/`）**：实装 `MicroMotionActor`（ROI 局部表情差分 + 独立零重影二阶物理弹簧 + 安全椭圆虹膜追视）、`AlphaVideoActor`（BT.709 TV-Range 消灰盒与 250ms 零闪黑交叉淡入）、`SoulRigStageActor`（根除 `1.0 - pm.a` 人工边缘白边光晕）与 Clean-Room C-ABI 外部扩展槽，覆盖灵境主舞台 / 对话右翼 / 透明悬浮桌宠三端统一驱动；开源默认内置公版大肥鱼 `abyssal-biolume.microrig` 与 9 态立绘，保留 `skin-assets-manifest.json` 外部皮肤协议供本地按需扩展。
  - **公私硬隔离与发版打包升级**：开源仓彻底清零非公版资产残留；升级 `tools/make-dist.mjs` 递归打包 `assets/v22/themes/` 全部 7 套 2K 底图与公版 `.microrig` 活体包。
  - **实测与门禁基线**：Rust 桌面端 `cargo test --release --offline`（`-D warnings`）**251 passed, 0 failed, 0 warnings**、`studio-rig` **73/73 PASS**、`AgentSoulNative.exe v2.4.0`（`17.08 MiB`）`--self-check` **11/11 PASS**、`findUserPathsInBinary` **0 hits**、`ui-module-imports` **8/8 PASS**、`v22-native-team-and-cognitive` **6/6 PASS**、`release-version-consistency` **PASS**、`.githooks/privacy-guard.mjs --check-repo` **0 violations**。

---

### 2.2.1 智能体团队原生护栏、对话 UI 零遮挡与深度性能降载（2026-12-07）

- **实机体验反馈热修与双端性能根治（`v2.2.1`，详见 [`docs/releases/release-notes-2.2.1.md`](docs/releases/release-notes-2.2.1.md)）**：
  - **智能体团队默认原生 v4 护栏与插件优先升级**：`soul-swarm`（`0.5.1`）与 `agent-committee`（`0.4.2`）默认宿主切为 `soul`（原生 v4 分身），默认拦截 `antigravity`/`dsh` 外部拉起返回 `HOST_SPAWN_DISABLED` 规避反代风险；新增原生回合结束自动汇报发帖并切回 `waiting` 回调，消灭假性空闲监督升级告警；`src/plugins/index.mjs` 引入 Semver 版本优先让位（旧版 `data/plugins` 不再遮蔽新版一等内置核心），`team-hub.mjs` 增加 `getSwarmDetail` 安全回退，`release.mjs` 同步 `plugins/` 至本地生产根。
  - **对话工作台三处 UI 遮挡与本地化修复**：按顶栏/横幅扣减后的实时 `available_height` 与 `item_spacing.y` 精确分配消息区高度，根治输入框被底栏遮挡；为展开态 `Live Steps` 增加 `max_height(128.0)` 内置滚动区与「收起」按钮，防止把输入舱顶出屏幕；修复 `上下文换气整理` 徽章与文字重叠并将 `watermark` 等内部原因中文化。
  - **桌端 GPU/CPU 与 Core 后端深度降载**：`liquid_glass.rs` 消除每卡片每帧 FBO 销毁重建与 `glGetIntegerv` 管线停顿、`main.rs` 取消流式无节制每帧空转（实机稳定态 CPU 由 `90.6%` 降至 `16.56%`，增量 GPU 功耗仅 `+0.98 W`）；Core 侧为 `envelopes.jsonl` 引入增量缓存（4.64 MB 读取 `64.18 ms → 0.90 ms`，71×）、`sync-state.json` 空轮零重写、`echo-live` 刷图迁入独立 `Worker` + 失败指数退避、以及 `AgentLoop` 同回合规范化工具表缓存。
  - **实测与门禁基线**：Team/Swarm/Committee/Harness **64/64 PASS**、Events/v14–v16 **20/20 PASS**、ECHO/图/索引 **27/27 PASS**、Rust 桌面端 `cargo test` **223/223 PASS（0 warnings，含三档分辨率零遮挡几何断言）**、`AgentSoulNative.exe --self-check` **PASS**、`findUserPathsInBinary` **0 hits**、`privacy-guard --check-repo` **0 violations**。

---

### 2.2.0 旗舰视觉重塑与原生融合版（2026-12-06）

- **AgentSoul v4 旗舰级 UI 重塑、三栏工作台拼装、Team/Cognitive 原生融合与 SoulRig v4 升级（`v2.2.0`，详见 [`docs/releases/release-notes-2.2.0.md`](docs/releases/release-notes-2.2.0.md)）**：
  - **一母多相原生 Rust GPU 设计系统（UI 专家团评审 `93.2/100 PASS`）**：统一 `ThemePalette` 驱动 4 套世界观主题（**星穹液态玻璃 `AstralLiquidGlass`** / **月白青釉画报 `NeoCeladonEditorial`** / **极客墨石 `KineticMonolith`** / **深海鲸鸣 `DeepSeekWhale`**），通过 WCAG 2.1 自动对比度门禁、OpenGL 3.3 液态玻璃着色器、真粗体/衬线/等宽 6 档字阶、`SpringPool` 零空转物理动效与公私双轨视觉资产体系（开源默认「大肥鱼」2K 背景/微纹理/Hero/16 枚徽章 Atlas，支持本地 `skin-assets-manifest.json` 无侵入覆盖私享皮肤）。
  - **弹性三栏工作台与内置 Aurabot 原生控制面板**：将单体 `chat_panel.rs` 拆解为 7 模块 `src/workspace/`；新增 `Ctrl+\` 统一可折叠 5 标签右栏检视器（Artifact 交付物评审与一键 `Proceed` 回注、红绿 Diff、Media 媒体画廊 + A/B 卷帘对比、Live Focus/Steps 实时轨迹、Tool Output 800 字预览 + 按需拉取完整脱敏输出）、`Ctrl+K` 超级指令台（含四主题实时预览）与 `/` `@` 超级输入器；顶栏保留 7 大核心空间直达「事件」，并在事件中心首屏呈现 **内置 Aurabot Native 原生控制面板**（总开关/试运行热切换、SnowLuma 启停、人格切换、模块热重载、活跃会话与日志流及一键打开 `/aurabot` 控制台）。
  - **原生内核融合 & 社区 PR 采纳**：将 `soul-swarm` × `agent-committee` 合并为原生 **`src/team/`（`/api/team/*`）**，将 `dejavu` × `ECHO-HMM` 合并为原生 **`src/cognitive/`（`/api/cognitive/*`）**（均保留 `/api/p/*` 兼容路由并通过密封/非回环/只读/限流红队审计）；通过标准 Git 合并采纳 PR #45（`@aethna`）并保留贡献者记录。
  - **SoulRig v4 活体引擎 + `AffectiveDirector` 情感导演**：同步接入纯 Rust `studio-rig v4`（2D 对偶复数蒙皮、2 骨解析 Soft-IK + FABRIK、二阶惯性物理、4x MSAA + Mipmap、4 主题环境光、全 13 套 3D 编舞动作 + 6 套互斥手势槽位，兼容既有 v3 模型加载【实测口径注记：以公开样例与回归测试覆盖为准，不再宣称“100% 向下兼容”】）与 6 态视听情感联动；悬浮桌宠新增多行轻语气泡与快捷输入条。
  - **实测与门禁基线**：v2.2 核心/团队/认知/安全/打包专项回归 **30/30 PASS**、`meta-store-selftest` **66/66 PASS**、Rust 桌面端 `cargo test` **222/222 PASS（0 warnings）**、`AgentSoulNative.exe --self-check` **11/11 PASS**、`findUserPathsInBinary` **0 hits**、`.githooks/privacy-guard.mjs --check-repo` **0 violations**。

---

### 2.1.0 社区合流与旗舰体验版（2026-12-06）

- **AgentSoul v4 社区协作合流与原生桌面端升级（`v2.1.0`，详见 [`docs/releases/release-notes-2.1.0.md`](docs/releases/release-notes-2.1.0.md)）**：
  - **社区三路 PR 合流与安全加固**：
    - 合并 PR #39（`@moanlixin`）：Harness `<runtime_tail>` 前缀缓存包尾、Notify 提示音与本地/API TTS、Powertools 遥测仪表盘与 Onyx 状态光球；
    - 合并 PR #44（`@OwlDreamer`）：`dejavu` 既视感 3.0、`soul-swarm`、`agent-committee` v0.4 零依赖插件与原生工作台，并补齐 `forensics.mjs` Windows 降级防注入、`/api/dejavu/*` 与 `/continuity/consume` fail-closed 鉴权、`PluginHost.registerTailProvider` 包尾接线；
    - 安全重构吸收 PR #45（`@aethna`）：原生图片对话（`Ctrl+V` 异步贴图、魔数校验、可视区 LRU、灯箱点击关闭）、自定义供应商与模型探测（DPAPI 零明文落盘、反 SSRF + 2MB 有界响应、统一 `reconfigure()` 热生效）、会话归档/恢复/删除与归档箱视图（`closeSession` 释句柄、活跃回合 409 拦截）。
  - **六项内核安全、隔离与调度架构升级（Clean-Room MIT）**：记忆受众/场景可见性隔离与读写双脱敏（`audience-policy.mjs`）、声明式 `L1/L2/L3` 能力门禁与世代绑定一次性审批票据（`guard.mjs`）+ 插件写路由内核统一鉴权、Outbox/Federation `unconfirmed` 不可自动重试终态与内核盖章 `from.adapter` / 6 轴能力校验、OS 级 SQLite `BEGIN EXCLUSIVE` 单写租约与双相 `pending -> done` WAL 回执、0-Token 注意力漏斗 / 独立话题 `closure` 检测 / 持久化 `PurposeQueue`、以及零依赖 `worker_threads + WebAssembly` 纯计算插件沙箱（`sandbox: 'wasm'`）【实测口径注记：仅面向纯计算 WASM 插件场景；常规 ESM 插件以作用域资源回收、路径穿越拦截与权限守卫为主，不宣称 OS 级全隔离沙箱】。
  - **原生 Rust GPU 桌面端（`AgentSoulNative.exe v2.1.0`）**：内置 31 层自研 `SoulRig v3`（`.soulrig`）3D 球面绑定模型与全 10 套编舞动作【实测口径注记：已移除原“工业级”夸大定语】、数据驱动交互热区清单；新增 **星穹月光液态玻璃 (`MoonlightGlass`)** 与 **月白青釉浅色宣纸琉璃 (`CeladonLight`，WCAG 15.1:1)** 共 4 套主题（`Ctrl+Shift+T`）；新增 **独立无边框透明置顶悬浮桌宠视口**（`Ctrl+Shift+C`，与主窗并存、自动淡隐 HUD 与点击穿透）；Chat 右栏新增 **60FPS SoulRig 伴侣画中画 + 声纹光环 + 情绪口型联动**；补齐流体弹簧胶囊导航、全局快捷键与 **Win32 原生系统托盘中文右键菜单**。
  - **实测与门禁基线**：Node 核心/插件/安全回归 **94/94**、安全隔离 **143/143**、模块自检 **263/263**、Rust 桌面端 `cargo test` **195/195（0 warnings）**、`--self-check` **11/11**、`.githooks/privacy-guard.mjs --check-repo`（1,061 追踪文件）**0 violations**。

---

### 2.0.0 v4 Final（2026-12-03）

- **AgentSoul v4 架构大版本（`v2.0.0`，详见 [`docs/releases/release-notes-2.0.0.md`](docs/releases/release-notes-2.0.0.md)）—— 图记忆关系链网进化、四域无损分层存储、包尾前缀缓存与 Harness 对话台对齐、双世界原生 GPU 客户端与灵魂方舟**：
  - **Stage 1 · 图记忆 v2 跨平台推理关系链网（`src/db/echo-graph-builder.mjs`、`echo-graph.mjs`、`echo-graph-hmm.mjs`、`hmm-active-dispatcher.mjs`）**：
    - 在现有 `echo-graph.db` 无损兼容前提下织入三类高信噪比异构关系边：`mo_anchor`（《墨》恒星锚点，沿 `ref` 门牌与双词交集锚定历史会话）、`semantic_bridge`（基于活跃向量模型的跨会话余弦相似语义桥）与 `co_entity`（强工程实体共现桥，自动屏蔽高频停用枢纽防星爆）；
    - HMM 扩散升级为异构边权传导 + 2 跳跨平台联想（支持 `x:<sid>|<nodeId>` 跨源目标编码与跨平台推理轨迹标注），并引入**隐式采纳正反馈（强化 `gn.calls` 与边权）+ 连续忽略软阻尼（永不删原文）**及**候选《墨》自动提炼审核队列**（`promise` 承诺类型死守人签红线拒写）；
    - 新增 `/api/echo/graph/topology`（3D 星图拓扑采样）、`/api/echo/graph/enrich`（增量幂等织网）、`/api/echo/hmm/candidates` & `/decide`。
  - **Stage 2 · 四域无损分层存储架构与可回滚迁移引擎（`src/db/vectors-store.mjs`、`archive-shard.mjs`、`tiered-storage.mjs`、`tools/migrate-tiered-storage.mjs`）**：
    - 一次规划热库 `meta.sqlite`（含 External-Content FTS5 消冗余）+ 独立向量库 `vectors.sqlite`（支持 int8 4× 量化粗排 + float32 精排两阶段无损检索与废弃 `model_key` 审计回收）+ 唯一真相源图库 `echo-graph.db`（退役旧双轨冗余表）+ 按季度只读归档分片 `archive/echo-YYYYQ#.sqlite`（透明 `ATTACH` 与 `resolveColdPtr` 检索）+ `ANALYZE` 统计维护；
    - 配套 `tools/migrate-tiered-storage.mjs`（`--dry-run` / `--shadow` / `--apply` / `--rollback`），执行冷备份 + 5 项全量无损对账门禁，任一异常自动 fail-closed 零侵入原库；新增 `/api/storage/health` 与 `/api/storage/maintain`。
  - **Prompt Prefix Cache 优化与 Harness 对话对齐（`src/agent/context-manager.mjs`、`loop.mjs`、`src/llm/client.mjs`、`providers.mjs`、`session-runtime.mjs`）**：【实测口径注记：原“95–99% 缓存”表述已收口；包尾设计基准测试中相邻请求公共前缀实测约 **92%**，实际命中率取决于模型商与会话内容】
    - 修复旧版 6 大缓存杀手：冻结静态系统前缀 `Slot ①+②+③`（清除系统提示词内动态时钟/分钟数）、工具定义 `tools[]` 规范排序、以 Sticky Append-Only Epoch 替代每步滑动折叠（保留前缀逐字节不变）、Anthropic 原生 3 处 `cache_control: ephemeral` 断点、OpenAI/DeepSeek `stream_options: { include_usage: true }` 与 400 自动降级重试、精确拆分 `cacheRead / cacheWrite / cacheMiss / cacheHitRatio` 遥测；
    - 新增 `GET /api/models`、`GET /api/harness/engine`、`POST /api/harness/model` 与全三协议（OpenAI / DeepSeek / Anthropic / Gemini）**5 档思考强度（`off / low / medium / high / max`）**及单回合/会话级动态模型切换，实时推送 `cache_telemetry` SSE 帧。
  - **Stage 3 · 跨平台无打扰伴随闭环与灵魂方舟（`src/organs/soul-ark.mjs`、`src/adapters/mcp-tools.mjs`、`src/aurabot/qq-connect.mjs`）**：
    - 42 个核心 MCP 工具零增殖，仅在 HMM `loaded/updated` 时无打扰附着极简 `_hmmChain` 增量回执，`held` 状态严格 0 字节；升级 SnowLuma `5099` WebUI + Hook 超时诊断探针；
    - 新增 **Soul Ark 灵魂方舟**（`POST /api/ark/export`、`GET /api/ark/verify`、`POST /api/ark/import`），递归剥离敏感凭据 + 落盘前正则零泄露强制拦截 + 全文件 SHA-256 完整性清单与预演恢复；保留 `< 4KB` 应急健康页 `/health-ui`。
  - **Stage 4 · 双世界原生 Rust GPU 客户端（`AgentSoulNative.exe v2.0.0`）**：
    - **双世界完整沉浸主题（UI 暗玻璃色板 + 氛围极光 + 舞台背景 + 5 态透明立绘 + 差异化物理与星系观测殿）**：支持顶栏与设置画廊一键热切换双套主题并持久化跨重启记忆；
    - **动态伴侣表现**：自然随机眨眼状态机（含偶发双眨）、流式回复实时语音能量口型驱动、光标眼神轻随，以及 HMM 主动记忆线索递送气泡（点击直达 ECHO 原文）；
    - **万行面板模块化 + 核心功能补齐**：将 10,637 行单体 `panels.rs` 拆分为 8 个清晰模块（全员 `< 2,800` 行）；新增 **60FPS 交互式 3D 记忆星图画布**、**对话引擎对齐**（模型下拉 + 5 档思考强度 + 前缀缓存环形仪表盘 + 6 槽位能量条 + 多代理子任务树）、**候选《墨》审核队列**、**四域存储维护卡**、**Soul Ark 迁徙中心**、**Win32 系统托盘 + 全局 `Alt+Space` 极速唤起浮层 + 迷你桌面伴随态**；
    - 正式采纳并合入社区贡献者 `@moanlixin` 的 PR #37。

---

### 1.6.0 v4（2026-12-03）

- **原生 Rust GPU 桌面端成为默认主程序（核心功能对齐与视觉精雕）与四大后端核心引擎升级（详见 [`docs/releases/release-notes-1.6.0.md`](docs/releases/release-notes-1.6.0.md)）**：【实测口径注记：原“100% 全功能对齐”收口为按核心工作台实测对齐，具体边界见 README.md】
  - **原生 Rust GPU 桌面端晋升默认主程序（`AgentSoulNative.exe`）**：
    - **核心工作台主程序对齐**：统一 7 栏主导航（星系·灵境 / 对话 / 体征 / ECHO / 事件 / 插件·双核 / 设置），原生实装真 SSE 逐帧流式 `/api/turn` 对话台（75+ 工具、120/300/∞ 步数切换、实时 Steer 插话 / Abort 中止 / 一键续跑、换气一键整理、`ask_user` 内联卡片）、体征 3 子页（含换气双栖与自主治理）、ECHO 全 6 子页（4 路真检索 / SQLite《墨》/ HMM 活跃会话 5 态窗口 / 索引自动同步 / 15 项诊断哨兵 / 日记阅读器）、事件中心（Aurabot QQ 一键打通 / Waker / Ask / 入出站）、插件·双核·联邦（含原生 MCP Client Hub 增删改查与跨平台指定工作区/会话自愈投递）、设置页（13+ LLM DPAPI 加密 / 5 大宿主一键复制与专属工作区 / 6 位手机配对码 / 首启 3 步向导），底部保留 `Web 面板` 浏览器回退入口。
    - **原生应用主程序基建**：`build.rs` 通过 MinGW `windres` 将官方 256×256 图标嵌入 PE `.exe` 资源 + 窗口图标；新增 Windows 单实例互斥锁（`Local\AgentSoulNative.SingleInstance`）自动拉起已有窗口防双开；零硬编码动态探测 OneBot 配置；`Setup.cs` / `Installer.cs` / `tools/make-dist.mjs` 将 `AgentSoulNative.exe` 升格为默认安装主程序与桌面/开始菜单快捷方式目标（保留传统 `AgentSoul.exe` 作为回退）。
    - **视觉美学精雕（Obsidian Aurora v3）**：双色竖向微渐变水晶暗玻璃、140–180ms 阻尼悬停与激活极光条、全站极光氛围底光与 160ms 切页淡入、赤道天文仪刻度环与立体球面高光星系、立绘体积光束与浮升星萤、左侧 3px 8 类语义光条、雷达同心环双核拓扑与联邦星图画布、6 枚发光数字配对瓦片与纯矢量 4 步进度轨道；0 豆腐块、0 路径泄露、0 编译警告。
  - **Aurabot QQ 一键打通连接 + 内置 Harness 承接 + `migration v12` 兼容修复**：
    - 新增 `src/aurabot/qq-connect.mjs`（`GET /api/aurabot/qq-probe` 四态探测 `ready / not_logged_in / auth_failed / gateway_offline` + `POST /api/aurabot/qq-connect` 一键探测、补全白名单/环境令牌、原子落盘并热重连 OneBot WS + HTTP），消除配置不齐导致的 `ECONNREFUSED` / `giveup` 报错循环；
    - Aurabot 原生回合承接内置 Harness（共享热重载 75+ 工具面与步数预算）；`src/db/schema.mjs` 兼容历史合法 `v12` 校验和且保持对篡改的严格拒绝。
  - **内置 Harness 上下文管理 + 双栖换气自愈（六槽位架构）**：
    - 新增 `src/agent/context-manager.mjs` 与 `src/organs/huanqi-native-compact.mjs`（`POST /api/harness/compact`）：采用升序变化频率六槽位（`persona → manual → index → history → material → input`）保障 KV 前缀缓存逐字节稳定；历史超 2400 字符大段 `TOOL_RESULT` 自动折卷为 `v4log:<sid>#seq=<n>` 可回溯门牌（磁盘原文与最近 6 帧热尾完整留存）；水位达 72% 自动触发整段检查点压缩；换气引擎实现**双栖自愈**（自动识别 `native` 内置会话走本地压缩续接，DSH 宿主会话保持既有链路）。
  - **跨平台指定工作区 / 会话 ID 真实投递与缺失自愈链路（Antigravity + DSH + Native）**：
    - 新增 `src/federation/session-router.mjs`、升级 `plugins/agy-agent-soul-bridge/index.mjs` 与 `src/federation/{mesh,http,mcp-tools}.mjs`（`GET/POST /api/federation/workspaces`、`POST /api/federation/deliver`、`soul_federation_send` 扩展）；支持为每个宿主配置专属通信工作区，按 `host + workspace + sessionId` 投递；目标会话不存在或已归档时自动在目标工作区拉起新会话承接并持久化更新路由（宿主离线时入队，只读模式硬拒 `SOUL_READONLY`）。
  - **HMM 每活跃会话独立观察/投递窗口与动态推理链**：
    - 升级 `src/db/echo-graph-hmm.mjs` 与新建 `src/organs/hmm-active-dispatcher.mjs`：为每个活跃会话（Native / DSH / Antigravity）绑定独立 `SessionObservationWindow` 五态机（`observing → loaded → held → updated → unloaded`）；话题持续期间进入 `held` 态保持 **0 重复注入且上下文前缀逐字节稳定**，仅在出现阶段性成果或链网显著演进时推进至 `updated` 刷新推理链，更换话题自动衰减回收（`unloaded`），并投递至当前活跃会话。

---

### 1.5.1 v4（2026-12-03）

- **原生 Rust GPU 桌面端 UI 重构、内置 Harness 解除 12 步硬限与 1.5.0 外部核验全项清零（详见 [`docs/releases/release-notes-1.5.1.md`](docs/releases/release-notes-1.5.1.md)）**：
  - **原生 Rust GPU 桌面端美学重制（`AgentSoulNative.exe`）**：
    - 新建 `ui_kit.rs` 全套 19 种 `egui::Painter` 抗锯齿矢量图标与「墨曜极光 Obsidian Aurora v2」暗玻璃组件库，消除 Windows `msyh.ttc` 下的 `□` 豆腐块符号与白底默认控件（单测源码级静态门禁 + 控件亮度门禁）。
    - **3D 透视星系舞台（`galaxy.rs`）**：重构为 26 层连续指数衰减体积辉光星核 + 双层反向星盘刻线 + 60° 黄金相位分布的 3D 倾斜透视 Z-Depth 分层星轨 + 10 节彗尾光点 + 4 轮防重叠玻璃标签 + 140 颗三层视差星尘；新增底部共享 Soul 六层（`0 核球总览 · Ⅰ–Ⅵ`）胶囊 Dock、平滑镜头推拉与右侧毛玻璃层详情滑出抽屉。
    - **二级物理编舞舞台（`live2d.rs`）**：升级 7 节点二级耦合阻尼弹簧物理 + 36×3 共享顶点单 draw-call GPU Mesh 柔变形 + 300ms 光学交叉淡入淡出 + 20 层体积极光背光与 3D 月辉法阵 + 5 套多阶段连贯编舞，与 Soul 六层光谱联动。
    - **五大工作台接通 v1.5.0 全部接口（`panels.rs` / `models.rs` / `api.rs`）**：体征环形仪表与实时延迟折线、ECHO 四路检索与原文抽屉、SQLite《墨》主动记忆分类流/受控写入/双向溯源、HMM 图脉冲 Top-1 主推卡与可视化推理链时间轴、GPU 矢量双核拓扑星轨画布与跨平台联邦星际节点连线画布。
  - **内置 Harness 升级**：
    - 移除 `src/agent/loop.mjs` 的 `MAX_STEPS = 12` 硬上限，默认升级为 **120 步**（支持 `config.harness.maxSteps` / 请求级覆盖 / `0` 无限续航 + 500 步防失控兜底）；新增智能重复死循环守卫（先温和提醒换策略、持续无进展再熔断）、近限 3 步提示、结构化 `step_limit` 一键续跑回执、只读工具批并发执行、以及完整 `AbortSignal` 优雅中止与实时 `Steer` 纠偏注入。
    - 新增 `src/harness/soul-tools-bridge.mjs`：将 AgentSoul v4 全部 42 个 `soul_*` / `qq_*` 工具、4 个原生多会话编排工具（`harness_spawn_subtask` / `list_subtasks` / `steer` / `abort`）以及热重载插件动态工具桥接进原生 Harness（工具面升级至 75+），复用 `write-manifest.mjs` 与只读/人签安全闸门。
    - `POST /api/turn` 路由至 `harnessRuntime.runTurn()`；对话页 `/chat` 新增 `120 步 / 300 步 / ∞ 无限` 切换胶囊、流式实时步数胶囊、运行中 `⚡ 插话` 与 `⏹ 停止`、以及 `▶ 继续执行 (+80 步)` / `(∞)` 一键续跑。
  - **1.5.0 外部核验全项清零与跨平台工程加固**：
    - 全仓 10 处 `clampInt` 修复（根治 `limit=null` 静默被夹成 `1` 的 P0 Bug，并补强不传 `limit`/`context` 的单测）；
    - 新增 `.gitattributes` 锁定 `tools/fixtures/** -text` 保障 CRLF 字节保真；修复 Linux 容器下 `direct-main-preflight-selftest` 与 `echo-index-source-snapshot-import-selftest` 跨平台路径断言；
    - 补齐 `package.json` 测试/构建脚本（`npm test` / `build:kernel` / `build:desktop`，开发测试前需先编译 `native/agent-soul-kernel`）与 `config.release.json` 的 `echoLive`/`ledger` 默认模板段；首装种子失败改为脱敏警告日志不再静默吞错。

---

### 1.5.0 v4（2026-12-03）

- **原生 Rust GPU 桌面端、SQLite 主动记忆《墨》、HMM 图脉冲单条主动推送与工程加固（详见 [`docs/releases/release-notes-1.5.0.md`](docs/releases/release-notes-1.5.0.md)）**：
  - **纯原生 Rust GPU 桌面客户端（`native/agent-soul-desktop` → `bin/AgentSoulNative.exe`）**：基于 `eframe/egui`（OpenGL GPU 渲染）+ `tokio/hyper` 打造，**零 WebView2、零浏览器套壳、零外部 MinGW DLL 依赖**（~9.8 MB），自带 Windows 系统中文字体加载（`msyh.ttc`）、Windows JobObject 进程树生命周期管理（支持取消「关窗停 Core」时主动清除 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`）、6 大实连 API 工作台与 `--self-check` 无头自检，`findUserPathsInBinary` 零路径泄露。
  - **《墨》主动记忆全面启用 SQLite（`mo_ledger`）并退役 JSONL**：落地 `src/db/ledger-migration.mjs`、`tools/migrate-ledger-to-sqlite.mjs` 与 SQLite-Only `src/organs/ledger-service.mjs`（0 字节写 JSONL），支持跨进程 `meta-lock` 幂等迁移与只读退役凭据（`.retired.json`）；开放受控主动记忆写通道（`soul_ledger_append` / `POST /api/ledger/append`，放行 `fact/gain/loss/shelved/persona/container`，`promise` 死守人签双闸与 SQLite `MO_PROMISE_DELEGATED`）；新增 `ref` 门牌强校验与 **墨 ⇄ ECHO 双向追溯**（`soul_ledger_trace` / `GET /api/ledger/trace/:rowId`）及首装防空种子。
  - **ECHO 图记忆 HMM 会话级临时权重 & Top-1 专注主动推送**：新增 `src/db/echo-graph-hmm.mjs`、`src/web/echo-query-http.mjs` 与 `soul_echo_pulse` MCP 工具；临时权重随会话推进沿图边（`adjacent`/`same_block`/`block_chain`）逐步抬升，突破阈值时**每次严格只推送 1 条最强相关记忆（Top-1）**并附带完整可追溯推理链路（`Seed → Edge → Activated Node → Ptr`）；换话题自动衰减回收旧权重，仅真正采纳打开时记入 `gn.calls + 1`；同步接入 `AgentLoop` 回合前自动联想。
  - **Rust 内核 `v0.4.0` 与大库事件循环零冻结根治**：消除 `store.rs` 中 `(size / 420.0)` 估算改用 `memchr` 流式精确计行与缓存；新增 `POST /kernel/fs/sweep-stats` 并发目录扫描与 15s/30s TTL 缓存；将 `/api/echo/authority-view` 与 `/api/search` 在超大库上的耗时查询卸载至独立 `worker_threads` 并设保护熔断，取消开机无条件 139s 句窗矩阵同步阻塞，常驻内存由 ~1.1 GB 压降至 ~80 MB、并发 `/api/health` 保持毫秒级响应。
  - **前端设计升级：二级弹簧连贯动作、Soul 六层一镜到底联动与 ECHO 中枢**：`src/web/shared/live2d-stage.js` 引入 7 节点二级耦合阻尼弹簧链、5 套多段剧情动作状态机与 300ms 光学过渡；`src/web/galaxy.html` 实现 Soul 六层状态与星系 ↔ 人物舞台联动（零全屏 `filter: blur()`）及右上角 HMM Top-1 主动记忆浮层胶囊；`src/web/echo.html` 拆分 4 路检索引擎（`echo-fts` / `echo-graph` / `frames` / `sessions`）并新增《墨》SQLite 主动记忆台与 HMM 图脉冲演练观测台。
  - **1.4.0 核验报告 P0–P3 与工程门禁全量收口**：修复 `/plugins` `formatTime` 缺失导出崩溃并新增静态模块导入与 `node --check` 硬门禁（`test/ui-module-imports.test.mjs`）；统一全站「已连接」与「已安装 · 未连控制通道」3 态宿主语义；修复手机通道 `http://http://` 重复前缀与 `HEAD` 0 字节体；实现 `Installer.cs` / `Setup.cs` 双阶段暂存真原子回滚与 `/Rollback`；补齐 PowerShell Authenticode 签名回退管线；修复 `echo.mjs` raw-scan `content_class` 过滤、`migrate.mjs` `targetVersion`、v11 canonical 白名单与 `AGENT_SOUL_READONLY=1` Aurabot 只读守卫；清零所有 Rust 集成测试无条件 `t.skip`。

---

### 1.4.0 v4（2026-12-02）

- **双核微内核架构与跨平台联邦协作上线（详见 [`docs/releases/release-notes-1.4.0.md`](docs/releases/release-notes-1.4.0.md)）**：
  - **零依赖 ESM 热加载插件微内核（"Everything is a Plugin"）**：新增 `src/kernel/plugin-host.mjs`、`src/kernel/plugins-http.mjs` 与 `src/plugins/index.mjs`，支持零重启 ESM 热重载（HMR）、作用域 `PluginContext` 资源 LIFO 自动回收、故障隔离自动回退、`<dataDir>/plugins/` 用户热插拔目录与一键脚手架生成，以及 20 代灵魂时光机快照回滚。
  - **原生 Harness &「DSH 反转外置插件」**：新增零依赖原生 MCP Client Hub（`src/harness/mcp-client-hub.mjs`，同时支持 `stdio` 与 `streamable-http` + SSE + 命名空间隔离）、5 个内置编程工具（`src/harness/coder-tools.mjs`：`patch_file` / `grep_files` / `glob_files` / `read_file_range` / `workspace_status` + `realpathSync` 逃逸防护与敏感文件硬拦截【实测口径注记：已去除原“工业级”夸大定语】）、多会话并发 `steer` / `abort` / `spawnSubtask` 编排器（`src/harness/session-runtime.mjs`）；并将 DSH 封装为可热卸载外部插件 `dsh-external-harness`（`src/plugins/dsh-harness-plugin.mjs`），DSH 离线自动切 `standby`，AgentSoul 原生 Harness 可脱离外部宿主独立运行【实测口径注记：原“100% 独立自治”已按实际配置边界收口】。
  - **双核互备与 3 级安全自愈（Soul ⇄ DSH）**：新增 Soul 侧看护插件 `src/plugins/peer-watchdog-plugin.mjs` 与 DSH 侧零依赖对称看护 `plugins/dsh-agent-soul-bridge/soul-watchdog.mjs`，支持崩溃日志脱敏快照 → 白名单指数退避拉回（10 分钟 3 次熔断）→ 严守 `HOST_MUTATION_POLICY = 'read-only-proposal'` 只读人工审批修复提案 + 0 源码改动原子版本指针回滚（`app/current.txt`）。
  - **跨平台联邦通信协作总线（Federation Mesh）**：新增 `src/federation/{mesh,http,mcp-tools}.mjs`，汇聚 DSH / Antigravity / Claude Code / Codex / ZCode / 手机端 / Aurabot / 多实例 Soul；支持在线 WS 直推 + 持久化信箱双通道投递、防环路（`maxHops=3`）、强制宪章脱敏闸及 4 个一等公民 MCP 工具（`soul_federation_peers` / `soul_federation_send` / `soul_federation_inbox` / `soul_federation_reply`）。
  - **Rust 原生双核引擎 `v0.3.0` + DSH 极速反代网关**：新增 `peer_probe.rs`（Tokio 非阻塞回环探针 + SSRF 拦截 + 熔断）与 `turbo_proxy.rs`（零 Electron ~10MB RSS 反向代理：冷启动守护页 + 64MB 静态资源 LRU 热缓存 + HTTP/1.1 流式反代 + WebSocket 全双工透传），`bin/agent-soul-kernel.exe` 带 `--remap-path-prefix` 编译实现 0 路径泄露。
  - **全新 `/plugins` 工作台 + 跨平台消息舞台联动**：顶栏新增「插件·双核」工作台（`src/web/plugins.html`），四标签整合插件工坊 HMR、原生 Harness & MCP Hub、双核自愈 & Rust 代理、可点击 SVG 联邦协作星图。

---

### 1.3.0 v4（2026-12-02）

- **v4 正式可用基座全面重整（详见 [`docs/releases/release-notes-1.3.0.md`](docs/releases/release-notes-1.3.0.md)）**：
  - **Rust 原生内核深度重整（`native/agent-soul-kernel` v0.2.0）**：全量切换 `parking_lot` 消除锁中毒 panic；解除 `overview` 读锁同步磁盘 IO 阻塞；`Arc` 零双倍拷贝 + `pending_pushes` 增量合并防丢帧；实现与 JS 一致的中文 2-gram + 英文分词打分与 `SessionMeta` 对齐；`diagnose.rs` 强类型流式解析 + RAII 释放 + 64 条 LRU；Node 端 `SessionStore` 增加 64MB 字节预算淘汰与尾读、`/api/organs` 2 秒单飞行缓存 + 并行 Rust 调度，解决高内存与超时卡顿。
  - **1.2.6 评审 P0/P1 全修复 & 社区评审 9 处补丁落地**：修复 `_docsize` 孤儿掩盖缺行、Anthropic 流式缺 `content_block_start` 吞字、`authStyle` 默认 `x-api-key`、`node:sqlite` 单入口架构（T2 PASS）、`echo-graph.mjs` 表名与健康探测、`portable.mjs` `fileURLToPath`、7 处 `Math.max(...arr)` 栈溢出、`search-http.mjs` 缺 `import fs`；落地评审 9 处补丁与 `engage.mjs` 泄漏修复。
  - **精选合入社区 PR #37 安全与工程加固（`Co-authored-by: @moanlixin`）**：隐私闸 UTF-16/`git -z`/QQ 精准检测加固；手机 6 位配对认证 + `host-guard` 防 DNS 重绑定；Sync 积压公平推进与写后提交游标；跨进程 `meta-lock` 协调 `index-autosync` 与 `echoLive` 写入；内置 Aurabot Native 稳健挂载与半挂载清理；本地模型（Ollama / LM Studio / vLLM）免 key；载荷白名单、POSIX `/` ZIP、`SHA256SUMS.txt` 与签名兼容。
  - **换气 S5 纯刹车边界 & 跨宿主安全红线**：固化换气仅做停滞/死循环刹车（原创纯函数 `StallGuard`），绝不静默改写记忆/人格或混入长会话压缩；强制 `HOST_MUTATION_POLICY = 'read-only-proposal'` 禁止无人值守自动修改或重启外部宿主。
  - **五平台宿主兼容层（DSH / Antigravity / Claude Code / Codex / ZCode）**：新增 `GET /api/harnesses` 本机探测、6 维能力矩阵（`ControlHub` 对 `unsupported` 能力不计入故障率）与一键复制 MCP 配置；Antigravity 严格以 `transcript_full.jsonl` 为真源。
  - **零构建「月曜星夜 × 墨曜玻璃」UI 重构 & 一镜到底双舞台**：移除 24 个全屏 `filter: blur()` 与 20 秒冷启盲锁；统一 AppShell + 6 大工作台（`/` `/chat` `/vital` `/echo` `/events` `/settings`）+ 3 步首启向导（`/setup`）+ 手机配对（`/pairing`）；首页默认保持星系，一键切换 2.5D 角色舞台。
  - **新老用户安装与桌面壳稳定性**：`Setup.cs` 升级为图形安装向导（自动探测老安装、升级前精准停旧进程、保留 `config.json`/DPAPI/`data/`/`SELF.md`、原子切换与回滚）；`Shell.cs` 增加内置启动骨架页与 Windows JobObject 进程树联杀守护。

---

### 1.2.6 v4（2026-12-02）

- 详见 [`docs/releases/release-notes-1.2.6.md`](docs/releases/release-notes-1.2.6.md)：
- **Rust 高性能内核（`native/agent-soul-kernel` → `bin/agent-soul-kernel.exe`）**：将 `/api/overview`、`/api/organs`（含流式 JSONL 诊断与书房扫描）、`/api/diagnose`、`/api/sessions`、`/api/search` 等高频重 IO/大文件扫描路径迁入 Tokio + Axum Rust 内核并通过本地 Keep-Alive HTTP pool（`src/native/kernel-client.mjs`）复用，消除 V8 事件循环阻塞与 1.8 GB RSS 膨胀；二进制不可用时自动回退 JS。
- **嵌入式 LLM 多厂商 / 多协议支持**：`src/llm/providers.mjs` 与 `src/llm/client.mjs` 原生支持 `openai`、`anthropic`、`gemini` 三大协议与多预设切换，新增 `/api/llm/providers` 与 `/api/llm/models` 枚举接口及多模态图像块适配。
- **Aurabot 原生接管**：新增 `src/aurabot/adapter/native-runtime.mjs`，将 `workspaceRegistry`、`sessionController`、`attachments` 与 `AgentLoop` 回合流收归 v4 原生托管（支持多平台会话与 `agy-*` Antigravity 同步增量并入 ECHO 图记忆）。
- **隐私模板标准化与提交/打包双闸加固**：模板化 `seed/SELF.src.md`，外置本机开发路径至 `%USERPROFILE%\.config\agent-soul\dev-paths.json`，强化 `tools/payload-policy.mjs` 剔除 `_tmp-*`/日志/备份，并升级 `.githooks/privacy-guard.mjs` 实现提交前自动脱敏与发版载荷阻塞校验。

---

### 1.2.4 v4（2026-12-02）

本版主题：**ECHO 打通** —— 把「跑不完 / 每次检索 13 秒」变成「全量灌完 + 35–332 毫秒」。路径不是优化 SQL，而是在倒排索引之上**加了一层图记忆**。

**六个真 bug（全部有实测对照）**

- **`Math.max(...array)` 栈溢出** —— `echo-source-build.mjs` 四处（L197 / L428 / L1201 / L1892）。`Math.max(...arr)` 把数组展开成函数参数，V8 有参数上限；2072 个会话的 words 合计几十万条 → `Maximum call stack size exceeded`。改为循环求最大值（语义一致，空数组同为 `-Infinity`）。
- **回执 21.5 MB 同步读，卡死主线程 158 秒** —— `echo-live-sync.mjs:407` 将整份 receipt 写进回执，父进程每轮同步读 + parse。改成只留标量：**21.5 MB → 1.1 KB（19,000×）**，`loop-stall` 从 158,477 ms → 1,025 ms。
- **`echoIndexInfo` 每次检索都跑全表 FTS 计数** —— `COUNT echo_words_fts` 实测 28,660 ms（同数字 `COUNT echo_words` 仅 55 ms）。改用 FTS5 影子表 `<fts>_docsize`：**18,577 ms → 255 ms（73×）**，`aligned` 判据未变（单来源走影子表，多来源退回 `GROUP BY`）。
- **`ORDER BY` 落在多表 join 之后导致物化全部命中行** —— 实测 `order by bm25` 7,951 ms / 不带排序 51 ms（`offset=20000` 时 33,550 ms）。改成两级扫描：FTS 层排序取键，join 只对取回批次执行，并修正了 join 上下文里 bm25 分值失真问题。
- **`content_class` 条件让优化器放弃主键** —— 移到 JS 批内判断：**331 ms → 38 ms（8.7×）**，结果一致。
- **`mcp-proxy.forward()` 失败不清 `latched`** —— 补上失败清锁，防主服务恢复后 MCP 持续报 `SOUL_HUB_DOWN`（探不到仍进 offline 只读，防双写判据未动）。

**图记忆（新）**

- `src/db/echo-graph.mjs` + `tools/build-echo-graph.mjs` + `tools/echo-graph-selftest.mjs`（**19/19**）。
- 独立小库 `echo-graph.db`（约 121 MB），主库全程只读；边仅建 `adjacent`（275,449 条）与 `block_chain`（654 条）；权重 `{seed .35, time .25, calls .15, session .15, relation .10}`；增量 `syncGraph` 0 新增实测 1 ms；新增 MCP 工具 `soul_echo_graph`（`track` 默认 `false`）。
- 实测检索耗时：Rietveld `35 ms` / 换气 `74 ms` / AgentSoul `207 ms` / GSAS-II `332 ms`（对比全表扫描冷读 `13,000 ms`）。
- 死路径审计补丁：图库缺失时允许空图打开返回种子命中并标注 `graphReady=false`；修复 `path.dirname('')` 退化为 `.` 导致图库建进 `cwd` 的隐患。
- 验证：`echo-mcp-selftest` **118 / 118**；`echo-graph-selftest` **19 / 19**；`mcp-http-selftest` **9 / 9**。

---

### 1.2.2 v4（2026-11-29）

- 详见 [`docs/releases/release-notes-1.2.2.md`](docs/releases/release-notes-1.2.2.md)：
- **修复 1.2.1 的启动回归**：启动期 schema 迁移增加 try/catch，坏库或锁库时打印跳过原因并走降级分支，不再直接 `exit 1`。
- **首启种子接通**：打开数据库前调用幂等的 `bootstrapDataRoot()` 创建初始目录骨架与 `SELF.src.md` / `USER.md` / `MEMORY.md` / 账本种子。
- **数据库路径统一到 `resolveMetaDbPath`**：`src/db/meta-path.mjs` 统一三处解析路径。
- **打包排除开发残留**：新增 `tools/payload-policy.mjs`，过滤 `*.bak*` 及临时 HTML 文件。
- **`rescan-selftests-path` 脱离预存日志目录依赖**；删除 `echo-live` 重复变量声明；换气巡视增加只读诊断字段（不改判定阈值）。
- 验证：11 个改动文件 `node --check` 全通过；`echo-live-selftest` 25 passed；`portable-selftest` 17 passed。

---

### 1.2.1 v4（2026-11-29）

- 详见 [`docs/releases/release-notes-1.2.1.md`](docs/releases/release-notes-1.2.1.md)：
- `echo_window_state` schema 升至 v14，含 `revision` / `rebuild_revision` / `rebuilding`；`rebuilding` 期间 fail-closed，增量处理可 resume。
- 窗口快照支持容量持久化与增量追加；并行 score pool 逐位一致并加入 idle 回收。
- vectorizer 增加跨进程锁，Core `echo-live` 增加单飞控制，避免重叠 writer。
- 两个 Core 启动脚本显式设置 `AGENT_SOUL_DATA`；Release publisher 改用 `Invoke-RestMethod` 并校验文件、notes 与 tag path。

---

### 1.2.0 v4（2026-11-27）

- **记忆库统一**：检索 / 实时增量 / 帧同步三条链收敛到单一 `metaDbPath()` 公式。
- **新增 `tools/verify-dead-paths.mjs`**：发版前自检死路径（实测 fail=0、ok=8）。
- **实时增量 zstd 解码修好**：修复 593 MB 超大帧 `toString('utf8')` 撞 V8 上限，改为逐字节按 `0x0a` 切行，badFrames 0。
- **两层向量与增量实时链**：长文本 131,888 条；句子窗口 443,973 条，清理 63,870 条孤儿向量；窗口脚本新增 `--incremental`（实测 1.7–4.5 秒/轮）与 24 MB ONNX 指纹缓存。
- **死路径修正**：`new URL().pathname` 改用 `fileURLToPath()` 兼容含空格路径；窗口脚本改由 config 推导库路径并复用 `DEFAULT_MODEL_DIR`。

---

### 1.0.107 v4 hotfix（2026-11-25）

- 详见 [`docs/releases/release-notes-1.0.107.md`](docs/releases/release-notes-1.0.107.md)：
- 修复 AgentSoul MCP proxy token 错位：每次 forward 按有效 `config.dataDir` 读取 token，缺失或短值时不回退其它 root，解决 `/mcp` 外层 401。
- 验证：299/299 通过、Core shell marker selftest 通过；新增 fake HTTP 测试覆盖 token 延迟创建与轮换；`aurabot-config-roundtrip` 与 `huanqi-legacy-quota-label` 回归覆盖。

---

### 1.0.102 v4 tag（2026-11-24）

- 详见 [`docs/releases/release-notes-1.0.102.md`](docs/releases/release-notes-1.0.102.md)（另含 [`docs/releases/release-notes-1.0.103.md`](docs/releases/release-notes-1.0.103.md)）：
- Hub explicit correlation 完成：fresh flush 传 `newTurn`，`pushToSession` 区分当前与 pending turn，`event_id` 显式贯穿 turn/end 与每条 bubble send；阶段计数仅保留聚合指标，不记录正文与身份 ID。
- 验证：全量 297/297 通过，Shell marker selftest 与语法检查通过。

---

### 1.0.87（2026-11-24）

- Aurabot 已知 OneBot 写操作全部 22 项经 AgentSoul Core 共享 outbox；module facade 保护态（disabled/dryRun）下 22 项 known write 拒绝、19 项 read 放行、unknown/custom 拒绝；live unknown 保持兼容透传。
- `dsh-agent-soul-bridge` 0.1.16 修复 `workspaceRegistry.archivedSessionIds` 字符串数组被错误投影的问题。
- 单聊 `/reset` 改为先 await 归档与 map 落盘，再清除内存映射，返回 `Promise<boolean>`。
- 验证：AgentSoul 全量 261/261、bridge wire 6/6、bridge selftest 43/43、packaging smoke/shape/client preflight 全部通过（离线 fake 套件）。

---

### 工作区历史切片记录（2026-11-24，已合入 1.0.87）

- **Aurabot OneBot 出站适配层 11 片渐进收敛**：依次将 3 个发送/戳一戳动作 + 19 个 `act()` 写动作（自身资料/表情/头像、好友申请、自有 Qzone 撤回、授权文件上传、群专属头衔与群公告、Qzone 发帖/评论/点赞、群禁言/踢人）全部纳入 Core 共享 outbox 严格名单（总计 22 写动作），无通用 `call(action, params)` 旁路；`events.egress.mode` 非 `onebot-http` 时一律 fail-closed 且不回落旧 client；动作敏感参数不进日志与视图。
- **模块 OneBot facade 策略收紧（`module-onebot-policy.mjs`）**：按「已登记写（22）/ 已登记读（19）/ 未分类」三类分判；`disabled`/`dryRun` 下写与未分类一律拒绝、已登记读放行；空动作名全模式拒绝 `onebot-action-invalid`。
- **单聊 `/reset` 归档竞态与顺序修复**：先 await `archiveSession` → 写 sessions map → 成功才解除 live 映射，失败分场景准确反馈且不泄露 session id / 错误原文。
- **桥接 `archivedSessionIds` 投影修复**：`toWire` 仅对实体方法执行投影，不再将字符串数组投影成 `null`。
- 离线回归：全量 `test/*.test.mjs` 255/255、`outbox-mode-gate` 71/71、`aurabot-outbox-gateway` 79/79、`module-onebot-policy` 24/24、隔离 loopback `outbox-selftest` 59/59。

---

### 1.0.86（2026-11-23）

- ECHO liveness health 不再同步打开或扫描 MetaStore；`authority-view` 每次打开只读快照并在回执后关闭，失败返回 `503 ECHO_STORE_UNAVAILABLE`。
- MCP 复用有界只读 MetaStore reader，单连接缓存 exact ECHO alignment proof，通过真实 `SELECT` 固定 SQLite 快照并监听 `data_version` 变化触发重验；pointer open 改为读取来源身份元数据，不再为回取原文扫描巨型 FTS 表。
- session ID 支持宿主转义的 `~`；JSONL byte parser 优先报告非法 UTF-8；portable packager 在 staging 前拒绝 `data/`、token/config/env 与 symlink。

---

### 1.0.80（2026-11-22）

- 修复 `1.0.78` 将 `/aurabot/api/*` 纳入鉴权后第三方前端 `client.js` 裸 fetch 导致面板无法读取的问题：改用浏览器同源判据（`Sec-Fetch-Site: same-origin` 或同源 `Referer`）放行同源浏览器请求，同时对跨站请求与无 token 的本机脚本继续返回 `401`，不放松安全边界。`needsAuth(pathname, method, req)` 三处调用统一传入 `req`。

---

### 1.0.79（2026-11-22）

- 修复 `mcp-proxy` 读 token 候选路径全部折叠到同一 `app/<ver>/data/` 目录且被 0 字节假文件掩盖导致 `/mcp` 持续 401 的问题：拆实多级候选路径并增加 `token.length >= 16` 非空校验，模拟 `POST /mcp` 验证无 token 401 / 带 token 200。

---

### 1.0.78（2026-11-22）

- 统一所有 HTML 页面出口经 `injectPage()` 注入 `window.__SOUL_TOKEN`（修复 `/aurabot`、`/waker`、`/diary` 等页未注入的问题），并将 `/api/aurabot` 与 `/aurabot/api/*` 纳入鉴权。

---

### 1.0.75（2026-11-22）

- **外层鉴权补全**：在 `core-entry.mjs` 入口前增设 `outerAuthGate`，并补全 `auth.mjs` 的 `GUARDED` 清单（覆盖 `POST /api/config`、`/api/huanqi`、`/mcp`、`/api/waker`），修复 `aurabot.html` 双下划线拼写错与 `waker.html` / `settings.html` 漏传 token。
- **账本只读态（P14）**：`LedgerBase` 新增 `opts.readonly`（对应 `config.ledger.readonly`），`write()` 入口短路返回 `LEDGER_AUTH_REQUIRED` 且不创建 `degradeFile`，`mcp-tools` 与面板双向透传。
- **清理滞后测试断言与统一版本注入**：更新 `ledger-dualwrite-selftest`（29/29）与 `yantai-selftest`（82/82）；5 个 Web 页导航改为读取 `window.__SOUL_VERSION`。

---

### 1.0.74（2026-11-21）

- 为 `.githooks/pre-commit` 补上 `100755` 可执行位；去除 `make-dist` 与 `verify-setup` 的硬编码绝对路径。
- 迁移自检改用不变量断言替代写死版本链（`meta-store-selftest` 66/66）；`guard-http` 改为真实探测有效 token（6/6）。
- 移除 `echo` / `aurabot` / `host-scan` / `host-sessions` 中的本机硬编码盘符兜底路径（改为未配置直接返回 `unconfigured`）。
- 启动横幅改为动态读取 `package.json` 版本号；`search-http.mjs` 在 `meta.sqlite` 建出后自动复位 503 错误无需重启；清理 74 个一次性临时脚本并将 `/_*.mjs` 加入 `.gitignore`。

---

### 1.0.73（2026-11-21）

- 修复面板 403、浏览器同源 GET 无 `Origin` 头被拦截、`health.control.hostCount` 字段读错恒 0、`stateVia`/`fallback` 被白名单吞掉、pruner 候选与裁剪判据不一致及吞掉 `dryRun` 等问题。
- 为 Windows PE 嵌入 `PerMonitorV2` + `longPathAware` DPI 清单；修复安装器 `/D=` 标志解析、卸载按完整路径精准停进程与 `verify-setup.mjs` 硬编码版本问题；补齐桥接 `agent/pre-step` 上报与 `dsh.client` 声明。

---

### 1.0.70（2026-11-20）

- Galaxy 详情面板按选中臂停靠对侧（窄屏用底部面板）；ECHO 补齐 TEMP tail cursor / open-tail 回归断言；Aurabot 启动协议自检切换为受保护的 direct-main / preflight 结构。

---

### 1.0.66

- 早期源码演进记录见仓库 Git 提交历史；对应安装包资产状态以 GitHub Releases 页面为准。
