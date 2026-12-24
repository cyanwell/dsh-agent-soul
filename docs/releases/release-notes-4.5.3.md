# AgentSoul v4.5.3 Release Notes

发布日期：2026-12-24

AgentSoul v4.5.3 是 Phase 3 渐进演进计划的 Wave A + Wave B 集成版本：在完整保留 `v4.5.2` 数理内核基线与全量双端遗产（16 套主题、8 种表面工艺、15 个桌面面板、7 检查器分页、25 个 Web 页面）的基础上，建立仓库内主题令牌单源契约（SSOT）、锁定 `DEC-001` 配色、唤醒休眠动效/声学与视觉原语，并将 `v4.5.2` 记忆投影/谱系/耐久度机制以严格只读寄生透镜形态接入桌面与 Web 控制台。

---

## 一、主题系统 SSOT、`DEC-001` 与 25 套清单同步

- **仓库内单源契约（`contracts/theme-tokens-ssot.json` + `tools/sync-theme-tokens.mjs`）**：
  - 收敛 16 套桌面主题完整色板、9 套 P3R 角色色板、ION 26 色核心令牌、Motion v3 节拍常数与遗产计数不变量（`16 / 8 / 15 / 7 / 25`）。
  - 确定性同步生成 `native/agent-soul-desktop/src/ion_tokens.rs` 与 `src/web/themes/agentsoul-ion/ion.tokens.css`，并通过 `tools/sync-ion-tokens.mjs` 统一委派入口。
- **`DEC-001` 裁决与 `p3r-reload` 派生描边**：
  - `p3r-glm` 主强调色严格锁定为 `#34E89E`（覆盖旧 manifest `#49E6FF`），同步对齐 `src/web/themes.html` 与 `themes/p3r-glm/manifest.json`。
  - `p3r-reload` `surface0-2` 层级边界描边 `strokeStrong` 升级为 `#4C74B7`（满足 WCAG 2.1 AA >= 3.0:1，不全局泛化至 `surface3` 或深层弹层）。
- **全量 25 套主题清单对齐（13 官方 + 12 社区）**：
  - 为 `themes/p3r-reload/manifest.json` 及 9 套 P3R 角色主题 manifest 补齐 `backdrop.fit: "negative-space"` 与对应 `backdrop.negativeSpaceColor`。
  - 新增 4 套桌面独占主题静态清单：`themes/tide-letter-r2/manifest.json`、`themes/endfield-industrial/manifest.json`（`surface.style: "tactical-hud"`）、`themes/weave-linen-day/manifest.json`、`themes/weave-indigo-night/manifest.json`。
  - 加固 `tools/sync-themes-repo.mjs`（严禁从 `src/web/themes/` 覆盖既有 `themes/*/manifest.json` 与 `p3r-glm`，跳过生成 CSS 令牌文件，并在 `--check` 模式下校验 `themes/registry.json` 与 `DEC-001` 一致性），刷新 `themes/registry.json` 为 `25` 套主题。

## 二、设计门禁 v2、Web 路由与桌面卫生修复

- **`tools/ui-design-gate.mjs` v2**：Web 最小字号红线由 `11.0px` 提升至 `11.5px`（覆盖 `px/rem/em/pt` 与 `plugins/*/ui/` `.mjs` 文件），新增未定义 CSS 自定义属性检测、`DEC-001` 强校验、SSOT token drift 校验与遗产计数守卫（同时优雅兼容无 SSOT 的极简测试夹具）。
- **Web 样式与路由完整性**：修复 `src/web/shared/pulse-review.css` 未定义 CSS 变量与 `live2d-pet-panel.js` 蚂蚁字；补齐 4 处 `'tactical-hud'` 表面白名单；移除 `[data-surface-style="paper"]` 背景模糊并补齐 `solid` / `tactical-hud` 样式；恢复 `/lumen` -> `vital.html`、`/lumen-classic` -> `lumen.html`、`/galaxy`、`/sphere`、`/committee` 直达路由。
- **桌面卫生修复**：`SettingsSubTab::ALL` 补齐第 7 项 `DeveloperEcosystem`，清理 `settings_panel.rs` 4 处遗留旧称，对齐 `onyx.rs` / `onyx.css` `#17171C` 底色。

## 三、Motion v3.0、休眠宝石唤醒与 ION 声学持久化

- **桌面端 Motion v3.0 与双采样隔离（`ui_motion.rs`）**：
  - 新增 `ION_TRANSITION_SEC (0.28s)`，清理 7 处 `ION_*_SEC` 与 `oneshot_reset_instant` 冗余抑制并在错误/取消路径接入 `< 60ms` 抢占复位。
  - 保留通用并发 `oneshot_progress` 的 `ION_CONCURRENT_CAP_SEC (0.58s)` 封顶，新增专用非截断 `oneshot_ring_progress` 承载 `ION_RING_SEC (0.64s)` 与 `ION_RECALL_SEC (0.32s)`。
- **休眠视觉与 UI 原语唤醒**：唤醒 `soul_gfx/aesthetics.rs`（`paint_rack_focus_scrim`、`paint_horizon_island_lightblade`、`paint_composer_role_beam`）与 `ui_kit.rs`（`section_header`、`primary_button`、`blueprint_kpi_strip`），替换 `workspace/composer.rs` 硬编码时长，保持空闲 `0Hz` 零无效重绘。
- **ION 声学默认静音与持久化**：`notify/service.rs` 在 4 个真实生产事件点接线 `trigger_ion_cue` / `trigger_ion_cue_batch`，严格遵循 `IonAudioGate`（`IonUiAudioConfig.enabled = false` 默认静音、FocusMuted、免打扰、TTS `play_hold` 避让与冷却），经 `config.rs` 原子持久化至 `desktop-prefs.json`；Web 端新建 `src/web/shared/ion-motion-v3.css` 并在 `notify-client.js` / `notify-settings.js` 实现对等能力。

## 四、`v4.5.2` 寄生记忆透镜（Read-Only Observability）

- 桌面端（`panels/{mod,echo_panel,pulse_review,governance_panel}.rs`、`workspace/right_inspector.rs`）与 Web 端（`src/web/echo.html`、`src/web/shared/pulse-review.js`）挂载有界 `ECHO-Pulse` 图谱、`Huanqi` 换气纪元条带、`Durability 1-Hop` 撤回生命周期与四账本治理只读视图。
- 全链路严格恪守 `grantsPermission: false` 与永久性规则零复选框红线。

---

## 五、验证范围说明

- 本版本发行说明随 Wave B `B5_manifests_sync` 同步落盘；完整 Wave B Exit Gate（全量 Node 测试、Rust `cargo test`、隐私门禁及设计门禁合流验收）将在 Wave B 全子线合流后统一执行并归档实测结果。
