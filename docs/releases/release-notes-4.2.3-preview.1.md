# AgentSoul v4.2.3-preview.1 — 预览轨

> **分支轨道**：`v4main` 预览轨（稳定轨 `ASstable` 维持 `v4.1.2` 不变）。

## 核心升级

### 1. Core 防卡死、防 Harness 假离线与灵犀续租韧性
- **ECHO 大库查询全量卸载 Worker**：`src/web/echo-query-http.mjs` 将文件型 `/api/echo/search` 与 `/api/echo/hybrid-search` 卸载至后台 Worker 线程（8s 超时 + 并发保护 + 优雅降级），解除同步 SQLite 扫描钉死 Node 主事件循环导致百秒级卡死的根因。
- **`/api/health` 纯内存极速化**：`src/web/server.mjs` 启动缓存版本号、移除心跳中的磁盘扫描与插件同步，保持返回结构 100% 向后兼容。
- **桌面端「在线 / Core 繁忙 / 真离线」三态防误判**：`ui_recovery.rs` / `api.rs` / `main.rs` 将 `/api/health` 超时放宽至 `10s`，区分 `Disconnected`（连败 3 次判离线）与 `TimeoutBusy`（展示琥珀色「Core 繁忙 · 高延迟」，活跃 Harness 任务或任意 API 成功回包绝不误判离线）。
- **灵犀 Outbox 16 MiB 媒体上限 & 续租抗抖动**：`src/presence/http.mjs` 仅对 `POST /api/presence/outbox/dispatch` 放宽至 `16 MiB` 根治发大图 `413 BODY_TOO_LARGE`（其余控制/Webhook 路由维持 `1 MiB`）；`native/agent-soul-kernel/src/aurabot_host.rs` 续租超时调优至 `10s`（提前 18s 续 45s TTL，4xx 仍立即 fail-closed）。

### 2. AuraBot 分身受控只读工具集与生图痛点根治
- 严守零本机命令 / 零写系统 / 零主机路径红线，通过 `SOCIAL_SAFE_EXTRA_TOOLS` 独立能力审批为分身开放 3 个安全只读工具（`src/aurabot/adapter/social-tools-safe.mjs` + `native-runtime.mjs` + `persona.rs`）：
  - **`qq_web_search`**：固定可信端点防 SSRF 联网查公开资料（8s 超时 + 256 KB 限流 + 提示词注入清洗 + Wikipedia 降级）；
  - **`qq_painting_ledger`**：查询脱敏只追加成品台账（`paintings/ledger.jsonl`，零主机绝对路径）；
  - **`qq_inspect_painting`**：纯 JS 免 shell 解析 PNG / JPEG / WebP 分辨率与 GIF `0x21F9` 真实帧数和总延迟。
- **`qq_draw_image` 加固**：入口自动拦截 `[FOLDED_ARG` 换气折叠占位符（未扣次直接提醒重述），出图成功后直接返回完整脱敏回执（`batchId / format / width / height / bytes / gifFrames / isAnimated`）。

### 3. 100% 原味照搬前端仙人「潮汐来信 · Tide R2（海岸邮局）」
- 新增一等旗舰主题 **`ThemeId::TideLetterR2`**（旗舰十二曜），原味沿用 `tokens.json` 配色（`#ECF1F3` 版面纸底 / `#F5FAF6` 信纸 / `#FFFFFF` 浮层 / `#081922` 正文 / `#002FA7` 克莱因蓝 / `#3A5B79` 灰蓝 / `#10232C` 反白深墨 / `#96A9BB` 刻度 / `0–2px` 邮票锐边），支持 **`F8` 一键临时切换与还原** 及本机可选展示字体探测（严守零商业字体入包）。
- 记忆页 `panels/echo_panel.rs` 宽屏收为左侧 `172px` 紧凑功能轨（窄屏横向无框导航条）；`main.rs` 将版本不匹配横幅改为顶栏延迟点旁紧凑角标弹层，消除视口推压。
