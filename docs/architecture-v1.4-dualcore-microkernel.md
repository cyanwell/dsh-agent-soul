# AgentSoul v4 · 双核微内核与跨平台联邦架构（v1.4.0-next）

> 分支：`dev`（不破坏 `v4main` 的 `1.3.0` 稳定发布基座）  
> 核心理念：**一切皆热加载插件 · 原生完整 Harness & DSH 插件反转 · 双核高独立互备自愈 · 跨平台联邦通信协作 · Rust 原生极速代理**

---

## 1. 微内核热加载插件宿主（"Everything is a Plugin"）

- **核心模块**：[plugin-host.mjs](../src/kernel/plugin-host.mjs)、[plugins-http.mjs](../src/kernel/plugins-http.mjs)、[plugins/index.mjs](../src/plugins/index.mjs)
- **核心能力**：
  - **零依赖原生 ESM 热重载（HMR）**：通过 `pathToFileURL(entry) + ?v=<rev>&t=<ts>` 穿透模块缓存，改代码后 `POST /api/plugins/:id/reload` 零重启生效。
  - **作用域资源自动回收（零泄漏）**：每个插件在 `activate(ctx)` 内注册的 `Tool`、动态 `MCP Tool`、动态 `HTTP Route (/api/p/*)`、`Guard`、`Organ`、`Service`、事件监听与受管定时器，卸载或热重载时按 **LIFO 逆序 100% 回收**。
  - **故障隔离与自动回滚**：单插件语法错误或激活抛错绝不拖垮主进程，自动清理半激活资源并恢复上一健康版本。
  - **用户热插拔目录与一键脚手架**：扫描 `<dataDir>/plugins/<id>/plugin.json`（严格拦截绝对路径、`..` 穿越与 symlink 逃逸），支持 `POST /api/plugins/scaffold` 一键生成可热加载插件模板（标准 / MCP / 极简）。
  - **灵魂时光机快照**：状态变更自动/手动留档 `<dataDir>/plugins/snapshots.json`（最多 20 条），支持 `POST /api/plugins/rollback` 一键原子回滚插件启停态。

---

## 2. 完整原生 Harness 与「DSH 反转外置插件」

- **核心模块**：
  - [mcp-client-hub.mjs](../src/harness/mcp-client-hub.mjs)：零依赖原生 MCP Client Hub，同时支持 `stdio` 子进程与 `streamable-http`（含 `Mcp-Session-Id`、JSON + SSE 响应、`tools/list` 分页），聚合工具自动加 `mcp_<serverId>__<toolName>` 命名空间隔离，单 Server 熔断隔离，断开 0 残留。
  - [coder-tools.mjs](../src/harness/coder-tools.mjs)：5 个工业级编程工具（`patch_file` / `grep_files` / `glob_files` / `read_file_range` / `workspace_status`），内置 `realpathSync` 路径逃逸硬拦截与 `.env` / `token.txt` / 私钥黑名单。
  - [session-runtime.mjs](../src/harness/session-runtime.mjs) & [harness/http.mjs](../src/harness/http.mjs)：多会话并发 `activeTurns`、运行中途实时 `steer` 纠偏注入、`AbortController` 优雅中止与中止帧落盘、`spawnSubtask` 父子委派树（带深度保护）。
  - [dsh-harness-plugin.mjs](../src/plugins/dsh-harness-plugin.mjs)：**架构反转** —— 把 DSH 封装为可热卸载的外部执行插件 `dsh-external-harness`。DSH 在线时提供 `dsh_status` / `dsh_sessions` / `dsh_dispatch` / `dsh_context_inspect` 与 `GET /api/p/dsh/status`；DSH 离线时平滑进入 `standby`，AgentSoul 原生 Harness 100% 独立自治运行。

---

## 3. 双核高独立互备与 3 级安全自愈（Soul ⇄ DSH）

- **对称实现**：
  - Soul 看护 DSH：[peer-watchdog-plugin.mjs](../src/plugins/peer-watchdog-plugin.mjs)（`dualcore_status` / `dualcore_heal_now` / `dualcore_rollback` + `/api/p/watchdog/*`）
  - DSH 看护 Soul：[soul-watchdog.mjs](../plugins/dsh-agent-soul-bridge/soul-watchdog.mjs)（零外部依赖，已由 `dsh-agent-soul-bridge` 导出）
- **3 级自愈状态机**：
  1. **故障诊断快照**：连续失联后自动采集对端尾日志（如 `shutdown.log` / `loop-stall.log`）并强制脱敏落盘。
  2. **白名单指数退避拉回**：仅在显式开启 `autoHeal: true` 且通过可执行文件白名单校验时按 `5s → 15s → 45s` 拉起；10 分钟滑动窗口内最多 3 次，超限自动熔断跳闸（`circuit-open`）。
  3. **严守跨宿主安全红线（`HOST_MUTATION_POLICY = 'read-only-proposal'`）**：熔断后绝不无人值守修改对端源码，改为输出结构化人工审批修复提案 + 支持对 `<appDir>/app/current.txt` 执行 **0 源码改动的原子版本指针回滚**。

---

## 4. 跨平台联邦通信协作总线（Federation Mesh）

- **核心模块**：[mesh.mjs](../src/federation/mesh.mjs)、[federation/http.mjs](../src/federation/http.mjs)、[federation/mcp-tools.mjs](../src/federation/mcp-tools.mjs)
- **能力亮点**：
  - 统一汇聚在线 WS 宿主（DSH）、五平台基座（`dsh` / `antigravity` / `claude-code` / `codex` / `zcode`）以及手机端、Aurabot 与多实例 AgentSoul。
  - **双通道投递**：在线 WS 宿主优先直推 `federation/deliver` 并写审计副本；MCP-only 或离线平台写入持久化信箱 `<dataDir>/federation/messages.jsonl`（支持重启恢复与有界原子裁剪）。
  - **双重硬防线**：防环路（`hops >= 3` / `routeTrace` 成环 / 自环均返回 `LOOP_PREVENTED`）+ 强制宪章脱敏闸（正文、标题与深层 payload 凭据落盘前自动打码）。
  - **4 个一等公民 MCP 工具**：`soul_federation_peers`、`soul_federation_send`、`soul_federation_inbox`、`soul_federation_reply`（已完整登记进 `write-manifest.mjs`，`AGENT_SOUL_READONLY=1` 下严格遵守 `G1` 与 fail-closed）。

---

## 5. Rust 原生双核引擎 v0.3.0 & DSH 极速反代网关

- **核心模块**：[peer_probe.rs](../native/agent-soul-kernel/src/peer_probe.rs)、[turbo_proxy.rs](../native/agent-soul-kernel/src/turbo_proxy.rs)、[dsh-turbo.mjs](../src/native/dsh-turbo.mjs)、[dsh-turbo-http.mjs](../src/native/dsh-turbo-http.mjs)
- **解决痛点**：针对 Electron/DSH Web 40–90 秒冷启动白屏与内存占用问题，提供零 Electron、~10 MB RSS 的 Rust 原生反向代理网关：
  - **冷启动瞬间接管**：上游未就绪时立即返回 HTTP `503` + 月曜星夜玻璃守护页，每 1.5s 轮询 `/__turbo/health`，上游就绪无感自动切换，并提供一键直达 AgentSoul 控制台入口。
  - **64 MB 内存 LRU 静态资产热缓存**：加速 `.js/.mjs/.css/.svg/.png/.webp/.woff2/.wasm/.ico`（附 `X-DSH-Turbo-Cache: HIT|MISS|BYPASS`）。
  - **透明 HTTP/1.1 流式反代 + WebSocket 全双工透传**（`tokio::io::copy_bidirectional`）。
  - **原生 Tokio 非阻塞回环探针**：严格防 SSRF（仅放行本机回环地址），带连续失败熔断器。
  - **零隐私泄露编译**：强制 `--remap-path-prefix`，`findUserPathsInBinary('bin/agent-soul-kernel.exe') === []`。

---

## 6. 工作台与灵境 Live2D 联动

- **全新工作台 `/plugins`**（[plugins.html](../src/web/plugins.html)）：四标签整合 **插件工坊 (HMR + 脚手架 + 时光机)**、**原生 Harness & MCP Hub**、**双核自愈 & Rust DSH 极速代理**、**跨平台联邦协作星图（可点击 SVG 拓扑 + 协同发信与原路回复）**。
- **Live2D 跨平台信使蝴蝶联动**（[live2d-stage.js](../src/web/shared/live2d-stage.js) & [galaxy.html](../src/web/galaxy.html)）：星系/灵境双舞台监测到新跨平台联邦协作消息时，自动触发蓝紫信使蝴蝶爆发、脉冲波纹、轻转头部与轻语气泡播报。
