# AgentSoul 1.5.0

AgentSoul v4 **原生 Rust GPU 桌面端 × SQLite 主动记忆《墨》× ECHO 图记忆 HMM 单条主动推送 × 工程质量全面加固**正式版。

## 核心亮点

1. **纯原生 Rust GPU 桌面软件（`bin/AgentSoulNative.exe`）**
   - 基于 `eframe/egui`（OpenGL GPU 渲染）+ `tokio/hyper` 原生构建，彻底摆脱 WebView2/浏览器套壳，零外部 MinGW 运行时依赖（~9.8 MB），自带 Windows 系统中文字体加载（`msyh.ttc`）与 `--self-check` 无头验证。
   - 内置 6 大直连本机真实 API 的原生工作台（60fps 星系 ↔ 9 态 Live2D 双舞台、体征与多宿主、ECHO 检索、插件工坊 HMR 与时光机、原生 Harness 与双核极速代理、跨平台联邦星图），严格区分「已连接」与「仅本机已安装」。
   - 支持 Windows JobObject 进程树生命周期托管，取消勾选「关窗停 Core」时主动清除 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` 避免误杀后台服务。

2. **《墨》主动记忆全面启用 SQLite（`mo_ledger`）并退役 JSONL**
   - 新增生产级幂等迁移与只读退役管线（`src/db/ledger-migration.mjs`、`tools/migrate-ledger-to-sqlite.mjs`），在 `meta-lock` 跨进程单写者保护下无损迁入 `mo_ledger` + `mo_import_batches`，按 SHA-256 防重复并落盘只读退役凭据（`.retired.json`），不删原始底稿。
   - 落地 SQLite-Only `LedgerService`（`src/organs/ledger-service.mjs`），0 字节写 JSONL；开放受控写通道（`soul_ledger_append` / `POST /api/ledger/append`），放行 `fact/gain/loss/shelved/persona/container`，`promise` 继续死守人签双闸门与库层 `MO_PROMISE_DELEGATED`。
   - 强制校验 `ref` 门牌格式并提供 **墨 ⇄ ECHO 双向原文追溯**（`soul_ledger_trace` / `GET /api/ledger/trace/:rowId`）；新用户首装自动种下首条 `container` + `fact` 种子记录。

3. **ECHO 图记忆 HMM 会话级临时权重 & Top-1 专注主动推送**
   - 新增纯内存会话级图脉冲引擎 `src/db/echo-graph-hmm.mjs` 与 `soul_echo_pulse` MCP 工具：随对话推进沿 `adjacent` / `same_block` / `block_chain` 边逐步抬升相关链网临时权重；达到阈值时从被动检索转为**主动推送**，且**每次严格只推送 1 条最强相关记忆（Top-1）**以保持专注，附带完整可追溯推理链路（`Seed → Edge → Activated Node → Ptr 原文`）。
   - 检测到话题切换时自动衰减并回收旧话题链网权重，不污染持久化图库；仅在用户或 Agent 明确采纳/打开记忆时对 `gn.calls + 1`。
   - 新增真实 ECHO HTTP 检索面（`src/web/echo-query-http.mjs`：`/api/echo/search`、`/api/echo/graph`、`/api/echo/open`、`/api/echo/hmm/*`），并接入 `AgentLoop` 回合前自动联想与 `EventBus` 实时推送。

4. **Rust 内核 `v0.4.0` 与大库事件循环零冻结根治**
   - `native/agent-soul-kernel` 升级至 `0.4.0`：移除 `(size / 420.0)` 行数估算，改用 `memchr` 流式精确计行与 `(path, size, mtime_ms)` 缓存；新增 `POST /kernel/fs/sweep-stats` 并发目录统计与 TTL 单飞行缓存。
   - 将 `/api/echo/authority-view`（大库 FTS5 统计）与 `/api/search`（英文/符号大库扫描）全部迁移至独立 `worker_threads` 并设超时保护熔断；取消启动后 12s 无条件同步预热句窗矩阵，彻底消除百秒级主事件循环冻结与 1.1 GB 内存膨胀，实测十余 GB 库并发 `/api/health` 保持毫秒级响应。

5. **前端专家团深度升级：Live2D 连贯动作、Soul 六层一镜到底联动与旗舰记忆中枢**
   - `src/web/shared/live2d-stage.js` 升级为 7 节点二级阻尼弹簧物理链 + 36 切片解剖分层变形 + 300ms 光学交叉溶解 + 动态月辉残影光带，内置 5 套多段剧情连贯动作状态机（含响应 HMM Top-1 推送的 `proactive_memory` 晶蝶连招）。
   - `src/web/galaxy.html` 实现 Soul 六层状态与星系 ↔ Live2D 双舞台共享锚点一镜到底联动（零全屏 `filter: blur()`）及右上角 HMM 主动联想浮层胶囊；新增 9 态全动透明立绘与 2 张深空墨曜定制背景。
   - `src/web/echo.html` 全面重构为 4 路真检索引擎切换（`echo-fts` / `echo-graph` / `frames` / `sessions`）+ 真 `openEchoPtr` 证据抽屉 +《墨》SQLite 主动记忆台 + HMM 图脉冲演练与推理链可视化台。

6. **1.4.0 核验缺陷清零与工程门禁加固**
   - 修复 `/plugins` 缺失 `formatTime` 导出崩溃并新增全站静态 ESM 导入 + `node --check` 硬门禁（`test/ui-module-imports.test.mjs`）；全站统一「已连接」与「已安装 · 未连控制通道」3 态宿主语义；修复手机通道 `http://http://` 与 `HEAD` 0 字节体；实现 `Installer.cs` / `Setup.cs` 双阶段暂存真原子回滚与 `/Rollback`；补齐 PowerShell Authenticode 签名回退与 `AgentSoulNative.exe` 打包泄露扫描；修复 `AGENT_SOUL_READONLY=1` Aurabot 只读守卫、`echo.mjs` raw-scan `content_class` 过滤、`migrate.mjs` `targetVersion` 与 v11 canonical 校验白名单；移除全部 Rust 集成测试无条件 `t.skip`。
