# AgentSoul v4.5.0 Release Notes

发布日期：2026-12-22

AgentSoul v4.5.0 是一次面向生产可靠性的全栈整合与架构跃迁版本：在严格守住 $\pi_1(R,M)=R$ 零掉点保真铁律的前提下，落地 ECHO 4.5 事件世界数理内核、深度融合原生 Swarm v2 蜂群协作系统、完成桌面端工作台 × ION 04 三态 × JOUSKA 记忆治理重塑、合流手机端 0.5.0（FFI 21）与 7 项社区 PR，并通过四层记忆基准与独立红队 QA 守门（累计拦截并闭环 13 项 P0/P1，最终 0 P0 / 0 P1 放行）。

---

## 一、核心亮点

### 1. ECHO 4.5 事件世界数理内核与多源可靠性根治
- **只读 Sidecar 数理引擎**：新增 `src/memory/echo-event-worlds.mjs`、`src/memory/echo-causal-bounds.mjs`、`src/memory/echo-event-sidecar.mjs` 与 `benchmarks/v45/`（12,096 STN 闭包 + 110,592 因果尖界穷举 18/18 PASS），在完全不修改原召回列表、分值与正文的前提下提供时间网络一致性、因果界限与身份未决诊断。
- **P0/P1 战略薄层接线**：
  - 中文长查询词法放宽（`src/db/echo-lexical-expansion.mjs`，默认关闭，`AGENT_SOUL_ECHO_LEXICAL_EXPAND=1` 按需开启）；
  - 旁白防回声标记与自然旁白静默阈值；
  - `soul_echo_topic_card` 只读 MCP 工具（强制 fail-closed `ctx.authorized` 与服务端优先 `ctx.viewer`）；
  - `spoken`/`attempt` 外发台账对账与未确认隔离边界。
- **多源 `generation-mismatch` 根治**：修复 `src/db/echo.mjs` 多源混合检索时 `ECHO_INDEX_STALE` 误报，按源独立报告 `generationsBySource`。

### 2. Swarm v2 蜂群协作系统深度融合
- **后端协议升级（`plugins/soul-swarm/` v0.6.0 + `src/team/`）**：
  - 严格单调 `#seq` 有序留言板（`since`/`seqs` 增量与精确拉取）与轻量多频道隔离（`channels.json`）；
  - 成员四态状态机（`waiting / working / stopped / killed` + 兼容 PR #69 `away` 暂离）与 `@member`/`@all`/`@#channel` 零空转门铃唤醒；
  - 持久化 `plan.json` 作战总览（`goal` / `tasks` / `threads`）与 SSE 实时广播；
  - Verifier 只读红队守门闭环（`[done]` 自动触发审计）+ `[stall]` 静默破僵看门狗 + 3 套内置红队编排模板（`author-verifier` / `parallel-feature` / `research-review`）；
  - 保留上下文热切模型 `switchModel`（同宿主不断会话、多池 `modelPoolResolver` 解析）；
  - 全套写路由强制回环 + `X-Soul-Token` + `SOUL_READONLY` + 委员会密封（`COMMITTEE_SEALED`）校验。
- **桌面端原生融合（`panels/team_panel.rs` + `api.rs` + `models.rs`）**：原生呈现 Plan 总览卡、成员四态/敲门/唤醒/热切模控制、多频道 `#seq` 增量留言板（切频道不丢全板缓存）与模板启动器。

### 3. 桌面端工作台 × ION 04 三态 × JOUSKA × 现场缺陷清零
- **工作台与 ION 04 三态**：1280/960 响应式断点、`IonWindowMode`（`Home / Together / Focus` + `Alt+F` 快捷切换 + `mutate_desktop_prefs` 原子持久化）、26 色 `tools/sync-ion-tokens.mjs` 单源同步、「继续上次」首屏卡片、项目/轮次/组别/版本四级轻索引、三稿并排评选与区域批注、发送失败保草稿一键重试、设置模糊搜索与保存撤销条、对齐 PR #78 33 步聚光灯指引锚点。
- **JOUSKA 记忆治理**：记忆三段回执（已记住/待确认/已遗忘）、ECHO 事件世界旁注卡与四类治理台账视图。
- **高频现场 Bug 根治**：
  - **P3R 18 张 4K 壁纸重启重置**：`src/web/themes.mjs` 与 `native/agent-soul-desktop/src/models.rs` 双向补齐 `p3rCastId` / `p3rWallpaperSlug` 白名单；
  - **4.4.0 换气假成功与安全分批**：修复 `shell.html` / `huanqi-routes.mjs` 假成功提示与 `context-manager.mjs` `tryAdaptiveSafeBatchFallback`；
  - **Issue #80**：`src/llm/client.mjs` 新增 Responses 隐式前缀缓存边界诊断与 `preserveStablePrefixBoundary` 保护；
  - **桌面端 Issues**：`#72` IME 退格补丁（vendored `egui-winit`）、`#70` 托盘退出唤醒、`#68` 圆桌时区标识、`#67` Swarm 终态优先、`#65` Starcat/Live2D 闪烁根治、`#74` 供应商空清单退避自愈；以及后端 `#71`/`#60`/`#38`/`#34`/`#33`。

### 4. 社区 PR 与 `origin/dev` 合流
- 全量合流 PR `#69`、`#73`、`#75`、`#76`、`#77`、`#78`、`#79` 及 `origin/dev`（手机端 0.5.0 Android/iOS/HarmonyOS FFI 21、`chat-room`、`Harness Project Execution Layer`、`Soul VM`/`live-voice`），手机端情绪六维模块保持默认静默。

---

## 二、四层记忆系统实测基准（2026-12-22）

| 验收层 | 指标与结果 |
|---|---|
| **层 1 · 单测与数理引擎** | **102 / 102 PASS**（STN 12,096 + 因果尖界 110,592 穷举 18/18、`v450-*` 24/24、`v440-*` 60/60） |
| **层 2 · 8,326 题保真回归铁律** | **6 / 6 IRON RULE PASS**：命中 `2,757 → 2,758`（`lostHits = 0`，`changedPointers = 0`，`changedScores = 0`，`omittedBodies = 0`）；280Q 内核总线 0 漂移 |
| **层 3 · Unified v4.0 六赛道（严禁跨赛道平均）** | T1 R@5 `78.29%` · T2 Core (120Q) R@5 `68.13%` · T2 Cat-5 (40Q) AbsRec `15.00%` · T3 EvRec `88.46%` · T4 本地治理 5 项全 `100.00%` · T5 BEAM 100K R@8 `47.87%` · T6 54Q `87.04%` / WholePaper `98.06%`（均 0 回归）；T3-208 生产严格精确路径词法放宽 `+12.50 pp`（默认 `soft_or` 零噪声，证实默认关闭最优）；Layer-2 120Q E2E `59.17%`（`reasoningOutputsObserved = 0`） |
| **层 4 · 长程换气压测（240 轮）** | **8 / 8 Hard Gates PASS**：`protocol400Errors = 0`、`lateSettlementCorruptions = 0`、崩溃恢复 `100%` |
| **桌面端 Rust 套件 & 门禁** | `cargo check -j 1` 0 error / 0 warning；`self_check` **23/23 PASS**；全量 `cargo test` **504+ PASS**；`sync-ion-tokens --check` 26 色同步；`privacy-guard` 0 命中 |
