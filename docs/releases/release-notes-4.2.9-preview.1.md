# AgentSoul v4.2.9-preview.1 Release Notes

> 发行轨道：`v4main` 预览轨（稳定轨 `ASstable` 维持 `v4.1.2`）  
> 发布日期：2026-12-16

## 亮点总览

本版本一次性合并两波深度重构：一方面彻底根治超长原生会话实测暴露的 **7310 主线程阻塞、`tool_log_read` 落空与 Harness 通道摩擦**；另一方面修复 **ECHO 跨源覆盖断层、系统噪音污染与 HMM 静默**，并上线 **ECHO v4.3 统一自驱动关系算子与五臂离线消融评测体系**。

### 1. 7310 主线程零阻塞与检索通道收口
- **双槽 Worker 架构**：`src/db/echo-query-worker.mjs` 将 `hybrid` 单例常驻槽（独享向量/白化缓存 + `embedFallback` 主线程 RPC 回调 + 不可克隆函数清洗）与独立 `fts` Worker 池（默认 2.5s 墙钟硬超时强杀与自动重建）隔离，`soul_echo_search(mode="fts")` 与 `/api/echo/search` 全面脱离主线程。
- **FTS 有界扫描 + 软 OR 降级**：严格 AND 首选 0 命中且含多词时自动在剩余预算内降级软 OR（按 `matchedTerms DESC` + BM25 排序）并显式标注 `fallback` 诊断。
- **异步分片扫盘**：`grep_files`/`glob_files`/`grep`/`glob` 改用 `rg` 参数数组优先 + 异步 `fs.promises` 分片让出事件循环，默认跳过 `data/models/wallpapers/assets/backups/runtime/_verify`（显式传入子路径放行），12s 墙钟优雅截断。
- **L1 反射硬截止 & Stats 瘦身**：L1 反射默认 2.5s 硬超时 + 后台非阻塞 embedder 预热 + `stageTimings` 归因；`soul_echo_stats` 默认剥离 500KB+ 原始 `cursorJson`（保留有界摘要字段，显式 `includeCursorJson: true` 可取回）。

### 2. `tool_log_read` 四层零落空体系与 Harness 顺滑化
- **Rust 内核跨进程热重载 & `provider_call_id` 别名**：`rolling.rs` 实现 `.idx` 增量热重载（半行安全、截断重载、`manifest.json` 刷新）与 Windows `MoveFileExW` 无空窗原子替换；自动推导/持久化 `provider_call_id`（`~` 前缀），唯一匹配直返原记录，多候选返 `409 AMBIGUOUS_CALL_ID` + `ambiguous: true` + `candidates`。
- **JS 侧持久性门闩与防套娃**：`loop.mjs` 仅在 `putReceipt.durable === true` 时折叠 `[TOOL_REF]`；`digest-protocol.mjs` 严禁截断 `ptr`；`tool_log_read` 设为 `foldPolicy: 'never'`、异步读 `v4log:`、透传 `AMBIGUOUS_CALL_ID` 并对 `tool:` 提供可验证同会话 `frames.jsonl` 回退。
- **守卫精准化、PowerShell 通道与运行态自知**：精确磁盘格式化守卫放行 `Format-List`/`Format-Table`/`--format`；`run_shell` 新增 `shell: "powershell"`（UTF-16LE Base64 `-EncodedCommand` + UTF-8 输出）；静态系统提示注入 `AgentSoul runtime v<APP_VERSION> · source=<实际目录>`；FocusState 异步清理已删除幽灵路径（含 `realpath` 防 symlink 越界）；`soul_context` 优先读取原生 `s_*` 真实引擎/预算水位。

### 3. ECHO 全源覆盖修复、系统噪音净化与 HMM 双轨校准
- **跨源语义覆盖恢复**：Per-Source 窗口模型回落立刻救活 `dsh` 512d 句窗；`echo-vectors.mjs` 放宽 `actual < expected` 解除词向量假死锁；`soul_echo_semantic_search` 词向量缺失时平滑降级为句窗 `MaxSim + 0.15 * Top2` 聚合。
- **全平台摘要面闭环**：`echo-live.mjs` `v4Prefixes` 扩为 `['agy-', 'ab-', 's_', 'codex-']` 并解耦 v4 `windowize()`；`echo-v4-sync.mjs` 将 `summary` / `compaction.summary` 正式分流至 `summaries.jsonl`（带跨代 `cmpId` 预填去重消歧）。
- **噪音净化与 HMM 双轨校准**：`<SYSTEM_MESSAGE>` / `[TOOL_REF` / `> ⛬` / 纯 `[tool_calls]` 全面净化，窗与图检索默认屏蔽非对话帧（支持 `includeNonDialogue: true` 召回），图检索新增同会话多样性软上限；HMM 升级 `dwell` + `fast-track` 双轨触发与强实体续接防误切，保持 `renderActiveChainBlock` 逐字节缓存稳定。

### 4. ECHO v4.3 统一自驱动关系算子与五臂离线消融
- 落地版本化先单位化软白化 + `dirNoiseMean/Std` 双校准、投影缓存零二次投影复用、独立 Z 门控 + 3 通道正核 + $L_2$ Soft-Tropical Banach 收缩迭代（$\rho < 1$ 与认证残差界）+ Kahn 精确替代拓扑线性化 + 浅拷贝预算打包（默认灰度 `AGENT_SOUL_ECHO_RELATIONAL=off|shadow|on`）。
- `benchmarks/v3/echo-ablation-runner.mjs` 保持旧 4 臂 `runEchoAblation()` 字节确定性零破坏，新增 `--suite=v43-5arm`（Golden 80 + Hive 真实 23 章长文 + JSONL 适配器 + `sessionId` 零泄漏切分 + PAC-Bayes-kl 门禁）。
  - **Hive 真实长文（holdout n=50）**：原始三式（Arm B）因未白化 + 硬 0.5 保底退化（`MRR@10: 0.2546 → 0.2447`），ECHO v4.3（Arm E）实现 **`Recall@1: 0.180 → 0.220`（+4.0pp）**、**`MRR@10: 0.2546 → 0.2746`（+2.0pp）**，4 项安全硬门全绿；因小样本下 PAC-Bayes-kl 紧致上界尚未跨过 0，生产默认保持 `off` 灰度待大样本 holdout 晋级。

## 质量验证
- **独立红队 QA**：1×P0 + 4×P1 + 6×P2 全部清零并复审签收（ZERO P0/P1）。
- **Node 专项与回归测试**：6 套 `v429` 专项套件 + 核心回归套件全绿；全仓 `privacy-guard.mjs --check-repo` PASS。
- **Rust 内核与桌面端**：`agent-soul-kernel` 单元测试全绿（0 warnings），Release 产物经 `--remap-path-prefix` 扫描 `pathHits=0`。
