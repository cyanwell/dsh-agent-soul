# AgentSoul v4.6.0 Release Notes

发布日期：2026-12-24

AgentSoul v4.6.0 是 Phase 3（`v4.5.2` → `v4.5.3` → `v4.6.0`）渐进升级序列的收官版本，在完整继承双端全量遗产（16 套 `ThemeId`、8 种 `SurfaceStyle`、15 个桌面业务面板 + 7-Tab 右侧检查器、25 个 Web `.html` 页面、25 套仓库注册主题）的基础上，落地 ION Style v3.0 四大家族全量视觉分化、Web Shell 五项桌面交互对等、桌面端巨型源码模块渐进拆解、`144Hz`/`0Hz` 剖析断言与全量旧口径清理。

---

## 一、ION Style v3.0 四大家族分化与性能优化

- **四大家族视觉分化（`theme.rs`、`theme_center.rs`）**：
  - `IonFrameless`（`IonTide` / `SpatialAstralStudy` / `HorizonPorcelain` / `HorizonVoid`）：低折射液态玻璃与悬浮岛轮廓。
  - `CharacterTactical`（`P3rReload` / `EndfieldIndustrial` / `ObsidianPrism` / `GeminiStarcat`）：`24px` 微栅格战术快切与硬边斜切语法；`P3rReload` 维持 `tp.use_chamfer` 单一控制源与 `DEC-001`（`p3r-glm = #34E89E`）锁定守护。
  - `AtmosphericGlass`（`AbyssalBiolume` / `AstrolabeLattice` / `GoldenDuskStudy`）：深空大气折射与双细线仪轨饰纹。
  - `EditorialPaper`（`NeoCeladonEditorial` / `SunlitConservatory` / `TideLetterR2` / `WeaveLinenDay` / `WeaveIndigoNight`）：零模糊纯实底纸墨排版。
- **Tide R2 零分配渲染缓冲池（`tide_r2.rs`）**：复用 65 点弧线与 `31×64` 波形缓存，消除静态/稳态帧中的重复堆分配。

## 二、Web Shell 五项交互对等与动态主题计数

- **Web Shell 桌面交互对等（`src/web/shell.html`、`src/web/shared/shell.js`）**：
  1. `IonWindowMode`（`Home` / `Together` / `Focus` 三态窗口模式切换）
  2. 内联 `ask_user` 交互卡片
  3. `Live Focus` 实时状态栏
  4. 工具调用折叠展示
  5. 推理过程折叠展示
- **动态主题计数对齐（`shell.js`、`setup.html`、`themes.mjs`）**：移除 `"20 主题"` 硬编码文本，统一从 `src/web/themes.mjs` 动态读取注册表主题总数（当前仓库注册 `25` 套：`13` 官方 + `12` 社区）。

## 三、桌面端巨型文件渐进模块化拆分

- **`main.rs` → `src/app/`**、**`workspace/mod.rs` → `workspace/{chat_header,huanqi_feedback,modals,render_message,session_frames,welcome,tests}.rs`**、**`settings_panel.rs` → `settings_panel/`**、**`panels/echo_panel.rs` → `panels/echo_panel/`**：
  - 保持全部既有公共接口、`SettingsSubTab::ALL` `[Self; 7]`、15 个桌面面板与 `--self-check` CLI 契约 100% 兼容，无 `E0761` 模块歧义。

## 四、`144Hz`/`0Hz` 剖析探针、QA 清单与旧口径清理

- **`frame_scheduler.rs`、`frame_profiler.rs`、`self_check.rs`**：
  - 接入 `144Hz` P95/P99 帧预算（`<= 6.944ms` / `6_944_000ns`）与连续 `10s 0Hz` 空载零唤醒剖析断言。
  - `--self-check` 覆盖全量 16 `ThemeId` × `ThemeArchetype` × 四档动效降级（`Full` / `Reduced` / `Off` / `LowPowerLite`）无头渲染校验。
- **`tests/ui-phase3-qa-checklist.md`**：落地涵盖 16 套主题 × 8 种表面 × 15 桌面面板 × 7 检查器分页 × 25 Web 页面 × `100%–175% DPI` 的结构化验收清单。
- **全仓遗留口径清理**：同步清理 `spotlight_tour.rs`、`echo_v3_observatory.rs`、`panels/mod.rs`、`powertools/{dashboard,widgets}.rs`、`soul_gfx/{mod,stage_widgets}.rs`、`workspace/{left_rail,right_inspector}.rs`、`docs/RELEASE-GUIDE.md` 与 `README.md` 中的过时计数（`"12 套"` / `"20 主题"`）与旧暗喻文案。

---

## 五、验证与实机验收边界

- **自动化与无头验证**：由 `node tools/sync-theme-tokens.mjs --check`、`node tools/sync-themes-repo.mjs --check`、`node tools/ui-design-gate.mjs`、`node .githooks/privacy-guard.mjs --check-repo`、`npm.cmd run check`、`node tools/release/test-gate.mjs`、`cargo.exe test --manifest-path native/agent-soul-desktop/Cargo.toml` 与 `.\bin\AgentSoulNative.exe --self-check` 在发布闸门统一实测核验。
- **Pending Hardware / Human Verification**：真实 OpenGL 3.3 显卡 `144Hz <= 6.944ms` 实机帧时序抓包、连续 `10s 0Hz` GPU 空载功耗实测 trace、以及 16 套主题 × 8 种表面 × `100%–175% DPI` × 读屏器 × 3 秒认知盲测的人工美学走查，按 `tests/ui-phase3-qa-checklist.md` 边界披露为待真实硬件与人工复核项，不代签。
