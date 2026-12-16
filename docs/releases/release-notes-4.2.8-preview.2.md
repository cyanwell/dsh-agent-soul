# AgentSoul v4.2.8-preview.2（预览版 · `v4main` 轨）

> **稳定发行轨 `ASstable` 保持 `v4.1.2` 冻结不变**；本版本面向 `v4main` 预览轨，聚焦于根治实机 `codex exec resume` 多轮追问报错、落地 **CLI 侧 + Soul 本体侧双引擎同时并发拉起**、将团队协作页升级为 **微信 / 钉钉风格 IM 工作群聊**，并彻底打通 **主对话 × 团队页双聊天入口**。

## 核心更新

### 1. 彻底根治 `codex exec resume` 多轮追问报错与真·多轮气泡流
- **参数兼容修复**：重写 `src/team/codex-engine.mjs` `_buildCliArgs(resume)`，严禁传入 `codex exec resume` 不支持的 `--color` / `-C` / `-s` / `--add-dir`，非 `bypassAll` 改用 `-c sandbox_mode` 与 `-c approval_policy`，末尾按 `['--', sessionId, prompt]` 规范传参，并加固空 `sessionId` fail-fast 与单字符 `"-"` prompt 防误读 stdin 保护。
- **持久化多轮消息流**：每个 Codex 专家维护上限 40 条、全量脱敏且随 `agents-history.json` 持久化的 `messages[]` 数组（兼容历史单条记录平滑合成回退）。
- **真机实测**：本机真实 `codex.exe` 连续 2 轮 `spawn + exec resume` 实测 `exitCode=0`（第 1 轮 13.1s、第 2 轮 7.9s，`messages[]` 完整记录 `user -> assistant -> user -> assistant` 4 条交替气泡）。

### 2. 同时拉起两批（CLI 侧 + Soul 本体侧双引擎联合作战群）
- 新增 `POST /api/team/soul/spawn` 与 `POST /api/team/dual-spawn`（均纳入 `src/security/write-manifest.mjs`，严格执行本机回环 + `X-Soul-Token` + 只读门禁 + 密封盲审委员会 `403 COMMITTEE_SEALED` 拦截）。
- 支持一键并发拉起 **Codex CLI 专家（GPT / DeepSeek）** 与 **AgentSoul 本体会话分身（共享 ECHO 记忆、人格、技能与书房）** 进入同一个联合作战群，并通过 `team-dual-links.json` 持久化绑定。
- `GET /api/team/instances/swarm/:id` 返回 `linkedCodexAgents` 与 `workers[].lastMessage`；`POST /api/team/codex/spawn` 支持 `swarmId` 将新拉 CLI 专家绑定进现有群聊；群内 `steer` 支持精准 `@CLI`（跨群归属校验）、`@Soul` 与 `@全体双引擎`（覆盖 `running` 中 CLI 专家自动入队 `pendingSteers`，不再静默跳过）。

### 3. 微信 / 钉钉风格 IM 协作群聊（与 1-on-1 主对话清晰区隔）
- **左栏 IM 群聊列表**：顶部搜索框 + `+ 发起群聊` 主按钮、超紧凑 2 行三池省钱与路由微条，标准群卡片配备 `34×34` 圆角方形群头像（`厅 / 双 / 魂 / CLI / 议`）、7px 呼吸在线点、成员构成计数与弱色最新消息预览。
- **中栏 IM 群聊消息流**：派发工坊升级为 3 档引擎切换（默认 `双引擎并发 CLI + Soul 同时拉起` / `仅 Codex CLI` / `仅 Soul 本体会话`）；联合作战群同屏融合居中系统入群/分工提示胶囊、28×28 圆角头像限宽 IM 气泡（Soul 分身 + 关联 CLI 多轮 `messages[]`）、右对齐 `"我"` 气泡与双重去重；底部配备 `@全体双引擎 / @CLI / @Soul` IM 工具栏输入区。
- **右栏「群信息」抽屉**：成员名册清晰分组展示 `CLI 侧专家` 与 `Soul 本体分身`（优先展示完整 `last_message`），同步保留红绿源码 Diff 与原始日志轨迹。

### 4. 主对话 × 团队页双聊天入口打通
- **主对话原生调用**：新建 `src/tools/team-tools.mjs` 并接入 `src/core-entry.mjs`，向主对话 `ToolRegistry` 注册 7 个原生团队工具（`team_dual_spawn` / `team_codex_spawn` / `team_soul_spawn` / `team_codex_council` / `team_codex_pipeline` / `team_steer` / `team_status`），全部 6 个写工具同步写入 `SOCIAL_READONLY_DENY` 与 `PTC_WRITE_TOOLS`，严守社交零本机执行与 `ptc.allowWrite: false` 红线。
- **主对话快捷入口**：桌面端 `workspace/mod.rs` 在主对话顶栏新增「专家团队」芯片，一键切入团队页并展开双引擎并发派发工坊。

## 验收与门禁证据
- **独立红队 QA 守门**：2 P0（`DualBatchSpawnResponse.errors` 对象数组反序列化兼容、`PTC_WRITE_TOOLS` 纳入 6 个团队写工具）+ 6 P1 全部清零并补齐对抗性回归单测。
- **Node 团队与核心套件**：`v428-codex-team` + `v22-native-team-and-cognitive` + `v22-core-artifacts-swarm` **22/22 全绿**。
- **本机真机冒烟**：真实 `codex.exe` 2 轮 `spawn + exec resume` 实测 `exitCode=0`、`messagesCount=4`。
- **Rust 原生 GPU 桌面端**：全量单测 0 warning 全绿；Release 二进制 `pathHits=0`、`--self-check` 全绿。
- **隐私与脱敏门禁**：全仓 `privacy-guard.mjs --check-repo` 0 违规。
