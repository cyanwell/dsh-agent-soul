# AgentSoul 1.4.0

AgentSoul v4 下一代**双核微内核 × 原生 Harness × 跨平台联邦协作**正式版 —— 一切皆可热加载插件，Soul ⇄ DSH 双核高度独立互备自愈，Rust 原生引擎跃升至 `v0.3.0`。

## 核心亮点

1. **零依赖 ESM 热加载插件微内核（"Everything is a Plugin"）**
   - 新增微内核插件宿主 `src/kernel/plugin-host.mjs`、`src/kernel/plugins-http.mjs` 与内置插件注册器 `src/plugins/index.mjs`。
   - 支持原生 ESM 零重启热重载（HMR）、作用域 `PluginContext` 资源（Tool / 动态 MCP Tool / `/api/p/*` 动态路由 / Guard / Organ / Service / 事件 / 定时器）LIFO 逆序 100% 清理（零泄漏）。
   - 支持单插件故障隔离与自动回退、`<dataDir>/plugins/<id>/` 用户热插拔扫描（拦截绝对路径/`..`/symlink 逃逸）、一键脚手架生成热加载插件，以及 20 代**灵魂时光机快照**一键原子回滚。

2. **完整原生 Harness &「把 DSH 当外置插件」架构反转**
   - 原生零依赖 **MCP Client Hub**（`src/harness/mcp-client-hub.mjs`）：同时支持 `stdio` 子进程与 `streamable-http`（含 `Mcp-Session-Id`、JSON + SSE 响应与 `tools/list` 分页），聚合工具自动按 `mcp_<serverId>__<toolName>` 命名空间隔离挂载，单 Server 熔断隔离、断开 0 残留。
   - **5 大工业级编程工具**（`src/harness/coder-tools.mjs`）：`patch_file`、`grep_files`、`glob_files`、`read_file_range`、`workspace_status`，自带 `realpathSync` 路径逃逸防护与 `.env` / `token.txt` / 私钥硬拦截。
   - **多会话并发编排器**（`src/harness/session-runtime.mjs`）：支持并发 `activeTurns`、长回合中途实时 `steer` 纠偏、优雅 `abort` 落盘中止帧、`spawnSubtask` 父子委派树与深度保护。
   - **DSH 外置插件反转**（`src/plugins/dsh-harness-plugin.mjs`）：DSH 在线时挂载 `dsh_status` / `dsh_sessions` / `dsh_dispatch` / `dsh_context_inspect` 与 `GET /api/p/dsh/status`；DSH 离线时平滑切 `standby`，AgentSoul 原生 Harness 100% 独立运行。

3. **双核高独立互备 & 3 级安全自愈（Soul ⇄ DSH）**
   - Soul 看护 DSH（`src/plugins/peer-watchdog-plugin.mjs`）⇄ DSH 看护 Soul（`plugins/dsh-agent-soul-bridge/soul-watchdog.mjs`，零外部依赖）。
   - 严格 3 级自愈状态机：故障尾日志脱敏快照 → 白名单指数退避拉回（`5s → 15s → 45s`，10 分钟滑动窗口最多 3 次熔断）→ 严守跨宿主安全红线 `HOST_MUTATION_POLICY = 'read-only-proposal'`（绝不无人值守改对端源码），输出人工审批修复提案 + 支持 `app/current.txt` 零源码改动原子版本回滚。

4. **跨平台联邦通信协作总线（Federation Mesh）**
   - 新增 `src/federation/{mesh,http,mcp-tools}.mjs`，统一连接 DSH、Antigravity、Claude Code、Codex、ZCode、手机端、Aurabot 与多实例 AgentSoul。
   - 双通道智能投递（在线 WS 宿主直推 `federation/deliver` + 审计副本；MCP-only / 离线平台原子持久化 `<dataDir>/federation/messages.jsonl`），内置防环路硬拒（`maxHops=3` / 路由成环 / 自环）与强制宪章脱敏闸。
   - 新增 4 个一等公民 MCP 工具：`soul_federation_peers`、`soul_federation_send`、`soul_federation_inbox`、`soul_federation_reply`（全量纳入 `write-manifest.mjs` 只读闸严格对齐）。

5. **Rust 双核原生引擎 `v0.3.0` + DSH 极速反代网关**
   - 新增 `peer_probe.rs`（Tokio 非阻塞回环探针 + SSRF 硬拦截 + 熔断）与 `turbo_proxy.rs`（零 Electron ~10 MB RSS 原生反向代理）。
   - 彻底解决 DSH Web 40–90 秒冷启动白屏：上游未就绪时秒开月曜星夜玻璃守护页（每 1.5s 自动探测 `/__turbo/health` 并无感切换）；内置 64 MB 内存 LRU 静态资源热缓存（`X-DSH-Turbo-Cache: HIT|MISS|BYPASS`）、HTTP/1.1 流式反代与 `Upgrade: websocket` 双向原始透传。
   - Release 二进制 `bin/agent-soul-kernel.exe` 强制 `--remap-path-prefix` 离线编译，`findUserPathsInBinary` 零用户路径泄露。

6. **全新「插件·双核」工作台 `/plugins` & Live2D 信使蝴蝶联动**
   - 顶栏新增「插件·双核」工作台（`src/web/plugins.html`），四标签整合插件工坊 HMR + 时光机、原生 Harness & MCP Hub、双核自愈 & Rust 极速代理、可点击 SVG 联邦星图拓扑与协同发信台。
   - 首页星系 / Live2D 双舞台新增跨平台信使蝴蝶联动：检测到新联邦协作消息时自动飞出蓝紫信使蝴蝶、绽放脉冲波纹、轻转头部眨眼并弹出轻语播报。
