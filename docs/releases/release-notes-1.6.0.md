# AgentSoul 1.6.0

`1.6.0` 是 AgentSoul v4 正式将**原生 Rust GPU 桌面端（`AgentSoulNative.exe`）确立为默认主程序**的里程碑版本，完成全 8 页 100% 主程序对齐与旗舰视觉美学精雕，并一次性落地四大核心后端引擎升级。

---

## 核心亮点

### 1. 原生 Rust GPU 桌面端成为默认主程序（100% 功能对齐 + 旗舰视觉精雕）
- **零 WebView2、零套壳、全 8 页 100% 主程序对齐**：
  - 统一 7 栏主导航（星系·灵境 / 对话 / 体征 / ECHO / 事件 / 插件·双核 / 设置）与底部 `Web 面板` 回退入口；
  - 原生实装真 SSE 逐帧流式对话台（75+ 工具面、120/300/∞ 步数切换、运行中 Steer 插话 / Abort 中止 / 一键续跑、换气整理、`ask_user` 内联回答）；
  - 体征 3 子页（含换气双栖与自主治理）、ECHO 全 6 子页（4 路真检索 / SQLite《墨》/ HMM 活跃会话 5 态窗口 / 索引自动同步 / 15 项诊断哨兵 / 日记沉浸阅读器）、事件中心（Aurabot QQ 一键打通 / Waker / Ask / 入出站）、插件·双核·联邦（含原生 MCP Client Hub 增删改查与跨平台工作区/会话自愈投递）、设置页（13+ LLM DPAPI 加密 / 5 大宿主一键复制与专属工作区 / 6 位发光配对瓦片 / 首启 3 步向导）。
- **默认主程序工程基建**：
  - 内嵌官方 256×256 PE `.exe` 图标与窗口图标；
  - Windows 单实例互斥锁防双开并自动置顶已有窗口；
  - 安装包（`Setup.cs` / `Installer.cs`）与便携分发包（`tools/make-dist.mjs`）默认以 `AgentSoulNative.exe` 作为主程序与快捷方式入口（保留旧版 `AgentSoul.exe` 作为回退）。
- **Obsidian Aurora v3 旗舰视觉美学**：
  - GPU 三角扇双色微渐变水晶暗玻璃、140–180ms 阻尼微动效、全站极光氛围底光与 160ms 切页淡入、赤道天文仪星系与立体球面高光卫星、Live2D 斜向月辉体积光束与 24 颗浮升星萤、左侧 3px 8 类语义光条、雷达双核拓扑与联邦星图画布。

### 2. Aurabot QQ 一键打通连接 + 完全体 Harness 承接
- 新增 `GET /api/aurabot/qq-probe`（四态精准诊断：`ready` / `not_logged_in` / `auth_failed` / `gateway_offline`）与 `POST /api/aurabot/qq-connect`（一键探测端口、校验鉴权、原子落盘配置并热重连 OneBot WS + HTTP）；
- Aurabot 原生回合直接承接完全体内置 Harness（动态共享热重载 75+ 工具面与完整步数预算）；
- `src/db/schema.mjs` 兼容历史合法 `migration v12` 校验和，消除旧库告警同时仍严格拒绝对迁移脚本的任何篡改。

### 3. 内置 Harness 上下文管理 + 双栖换气自愈（星枢六槽位架构）
- 新增 `src/agent/context-manager.mjs` 与 `src/organs/huanqi-native-compact.mjs`（`POST /api/harness/compact`）；
- 严格按变化频率升序的六槽位编排（`persona → manual → index → history → material → input`），保障前缀缓存逐字节稳定；
- 历史超过 2400 字符的 `TOOL_RESULT` 自动折卷为 `v4log:<sid>#seq=<n>` 可回溯门牌，最近 6 帧热尾与磁盘原文 100% 无损保留；
- 水位达 72% 自动生成整段检查点压缩；换气引擎双栖适配内置 Harness 本地压缩与 DSH 宿主手术。

### 4. 跨平台指定工作区 / 会话 ID 真实投递与自愈（Antigravity + DSH + Native）
- 新增 `src/federation/session-router.mjs`、升级 `plugins/agy-agent-soul-bridge/index.mjs` 与联邦 API（`GET/POST /api/federation/workspaces`、`POST /api/federation/deliver`）；
- 支持为每个宿主配置专属通信工作区并按 `host + workspace + sessionId` 真实投递；
- 目标会话缺失或已归档时，自动在指定工作区拉起新会话并持久化更新路由表；离线诚实入队，只读模式硬拒 `SOUL_READONLY`。

### 5. HMM 每活跃会话独立观察/投递窗口与动态推理链
- 升级 `src/db/echo-graph-hmm.mjs` 与新建 `src/organs/hmm-active-dispatcher.mjs`；
- 每个活跃会话拥有独立 `SessionObservationWindow` 五态机（`observing → loaded → held → updated → unloaded`）；
- 话题维持期进入 `held`（0 重复注入 + 前缀稳定），出现阶段性成果或链网显著演进时推进至 `updated`，切换话题瞬间自动衰减回收，并真实投递至活跃会话。

---

## 附件清单
- `AgentSoul-Setup-1.6.0.exe` — Windows 图形/静默一键安装器（默认主程序：`AgentSoulNative.exe`）
- `AgentSoul-1.6.0-portable.zip` — Windows 完整便携包（含 `AgentSoulNative.exe`、`agent-soul-kernel.exe` 与全部运行时）
- `AgentSoul-1.6.0-htmlpatch.zip` — 轻量前端热更新补丁包
- `SHA256SUMS.txt` / `SHA256SUMS-1.6.0.txt` — 全量构建产物 SHA-256 校验清单
