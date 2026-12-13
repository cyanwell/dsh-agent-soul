# AgentSoul v4.0.1

> 2026-12-13 · v4.0 稳定热修版：全链路打通「灵犀（Presence）」单通道租约与桌面端反序列化、修复换气面板与 Wave 7 跨宿主协调路由、接入 SnowLuma 自动拉起，并消除 ECHO 软白化 CRAG 连续性断崖。

## 本次修复清单（全项经本机生产端实测定位与回归验真）

### 一、灵犀（Presence）原生事件层与桌面端全链路修复
- **修复桌面端双 DTO 反序列化报错（P0）**：
  - `PresenceStatusResponse.brand` 兼容 Core 返回的对象形态（`{ name, subtitle, module, crate, apiPrefix }`）与旧字符串形态，并补齐 `PresenceLeaseItem.transport_connected` 状态展示；
  - `EventsIngressView.last_error` 兼容 Core 错误对象（`{ code, detail, at }`）、字符串与 `null`，并在面板显式呈现拉取异常，不再静默吞错。
- **修复灵犀单租约 400 死循环与连通态断链（P0）**：
  - Rust 侧 `derive_presence_channel_id` 统一规范为 `qq_onebot`（消除含非法冒号 `onebot:snowluma` 导致每 10 秒 400 刷屏）；
  - Rust `acquire_lease_from_core` / `renew_lease_with_core` 与 Node `events/index.mjs` 补齐 `transportConnected` 实时上报（WS 建连/断连瞬间即时续约刷新）及 `preferredOwner` 主权仲裁让权；
  - `GET /api/presence/status` 透传实时通道健康态，连通后即时从 `offline` 切为 `running`。
- **修复 Web 灵犀面板 `/api/presence/ask` 404（P0）**：`presence-studio.js` 默认对齐 `/api/questions` 并兼容 `open` 字段。
- **接入 SnowLuma `autoStart` 与代理超时放宽（P1）**：Rust Kernel 启动时在非阻塞后台消费 `snowluma.auto_start` 自动拉起网关；`server.mjs` 将 `/snowluma/{start,attach,stop}` 与 `/tts/test` 代理超时放宽至 `15s`（常规 `8s`）。
- **修复旧 AuraBot → 灵犀配置无损迁移 4 处偏差（P1）**：完整迁移 `allow.groups` / `allowedGroups` 白名单群、`rustDirectWs` → `preferredOwner: "rust_connector"`、`ownerLevel` 枚举保留、以及不截断正常 API URL 的 `/v1` 路径；同步收口 `GET /api/aurabot` 对外脱敏口径。

### 二、全站接口与桌面端路由修复
- **修复 `GET /api/huanqi/panel` 无外部 Bridge 时返回 HTTP 500（P0）**：优雅降级扫描 AgentSoul 原生会话帧存储并返回结构化 `200` 降级视图。
- **修复 Wave 7 `GET /api/federation/jobs*` 返回 HTTP 503（P0）**：解除 `core-entry.mjs` 对 Wave 7 跨宿主协调路由的提前截胡，交由 `server.mjs` 完整协调引擎与安全校验层处理。
- **修复桌面端 4 处路由错位（P0/P1）**：一键重启 Core 优先 `POST /api/system/restart-core`；Swarm 单体操作优先 `/api/p/soul-swarm/swarms/:id*`；`RustKernel` 检索直连 `/api/sessions/search`；双核看护优先 `/api/p/watchdog/*`。

### 三、ECHO v4.0 软白化 CRAG 连续性修复
- 消除 `src/db/echo-hybrid-search.mjs` 软白化模式下 `vecPart` 在 `topZ < 2.6` 处的 `0.578 → 0` 阶跃断崖（改为连续平滑映射 `clamp(topZ / highZMin)`，同时完整保留 `geometryZLock` 对低 Z + 弱词面的双锁拦截不变量）。

## 安装与升级
- 全新安装或覆盖升级：运行 `AgentSoul-Setup-4.0.1.exe`
- 绿色便携包：解压 `AgentSoul-4.0.1-portable.zip`
- 仅更新 Web 界面：覆盖解压 `AgentSoul-4.0.1-htmlpatch.zip`
- 所有发行产物均提供 `SHA256SUMS-4.0.1.txt` 校验。
