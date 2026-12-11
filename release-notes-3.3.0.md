# AgentSoul v3.3.0 发布说明（2026-12-11）

> **AgentSoul v3.3.0** 完成 Wave 0–Wave 4 全链路进化：正式落地纯 Rust **ECHO-T0 三进制记忆加速内核**、**换气 v3.1 × 逻辑 5 段式上下文编译协议（CCP v1.0）**、**Modern Hopfield 灰度一步多跳通道**、**AuraBot 纯 Rust 多模态直传**、**桌面端顶栏四档响应重构**与 **Darwin 每周自动进化持久化**。全仓通过独立安全 QA 终审（0 P0 / 0 P1 / 0 P2）与跨 crate / Node 全量回归验收。

---

## 核心更新内容

### 1. ECHO-T0 三进制记忆加速内核（Wave 1–2 · `agent-soul-kernel v0.6.0`）
- **真库数学验真定案（`tools/bench-ternary-recall.mjs`）**：在真实 `477,949` 行 512d `bge-small-zh-v1.5` 生产句窗库上发现强锥心各向异性（`||mean|| = 0.7987`），废弃朴素 1-Trit 方案并锁定 `Centered + FWHT 正交旋转 + 1-Trit 库端位平面/行缩放 + 2-Level Asymmetric 查询端双平面 + Stage 1 只读 .f32mmap 精确精排`。实测常驻内存从 `933.5 MB` 降至 `60.2 MB`（**15.5× 压缩**），`γ*=0.75 / M=6144` 下轨 A 真实非对称查询 **`R@20 = 100.00%`（2,400/2,400 零漏检）、`R@100 = 99.85%`、`NDCG@20 = 1.000000`**。
- **纯 Rust 高性能实现（`native/agent-soul-kernel/src/ternary_index.rs`）**：支持动态 64 维对齐（兼容 512d / 1024d）、运行时 `is_x86_feature_detected!` 三档 SIMD 分发（`AVX2+POPCNT+FMA` → `POPCNT` → scalar）、`.tvec` 5-trits/byte 紧凑快照与 $\mathbb{F}_3[x]$ 16 次本原多项式 CRC、Windows 不可变代次文件 + `Arc<IndexGeneration>` 无锁并发读与安全释放旧 `Mmap`、`Base + DeltaTail`（上限 1024 行）增量同步与免 SQL 流式 Compaction。
- **Node 侧二进制帧桥接与零感降级（`src/db/echo-ternary-client.mjs`）**：保持 `searchWindowVectors()` 同步契约不变，在 `echo-hybrid-search.mjs` 与 `mcp-tools.mjs` 异步热路径接入 `/kernel/echo/ternary/{search,sync,status,invalidate}`；支持 `AGENT_SOUL_ECHO_TERNARY`（`auto | on | off`，默认 `auto`）、100ms 硬超时、3 次失败进 15s 断路器、`strictMode()` 自动旁路与内核离线零 `stderr` 无感回落，并继续守住 `ECHO_WINDOW_STALE` 交付前校验。

### 2. 换气（HuanQi）v3.1 × 逻辑 5 段式上下文编译协议（CCP v1.0 · Wave 3）
- **修复 3 处 Prefix-Cache 击穿点**：
  - 默认 `prefixCacheMode` 升级为 `cache-aware-turn-fold`（5 轮跨回合实测公共前缀复用率由 `59.5%` 提升至 `100.0%`）；
  - `src/memory/huanqi/step-masker.mjs` 引入 `batchStride = 3` 分批遮蔽，消除超水位后的逐轮缓存击穿；
  - 历史检查点 `summary` 转为 `role: 'user'` + `[CHECKPOINT_CONTEXT]` 并强化 `leadingCheckpoints` 保护，彻底消除中间 `system` 与连续 `user` 报文问题。
- **CCP v1.0 + `FocusState` + `CompileManifest`**：
  - 新增 `src/memory/huanqi/context-compiler.mjs`：逻辑与预算统计按 `S0 StaticCore / S1 FocusState / S2 CompiledMemory / S3 HotDialog / S4 CurrentInput` 五段划分，物理发送按变化频率升序将动态段统一收拢至 `<runtime_tail>`，保护既有 `huanqi-vm/3.0` 契约零退化；
  - 新增 `src/memory/huanqi/focus-state.mjs`：`$0` 零云端 LLM 四源确定性维护目标/硬约束/活跃文件，硬封顶 `400 tokens` 且永不裁 `pinned` 项，换气不丢失；
  - 新增 `src/memory/huanqi/compile-manifest.mjs`：单条 `< 2KB`、零正文与零凭据脱敏、2MB 滚动落盘至会话侧车 `compile-manifests.jsonl`（绝不写入 `meta.sqlite`），暴露 5 条 `/api/harness/focus*` & `/api/harness/manifests` 接口并内置防 `sessionId` 路径穿越与只读门禁。

### 3. Modern Hopfield 实时一步多跳灰度通道（Wave 4）
- 在 `src/db/echo-hybrid-search.mjs` 新增独立第 5 路 `hopfield` 通道（默认关闭，支持 `AGENT_SOUL_ECHO_HOPFIELD=on` 开启），在未建图冷窗期补足跨会话 2-hop 语义桥拉起能力。
- 严格执行 **4 条 CRAG 零污染铁律**：仅前置种子高置信时触发且 `exact_symbol` 严格禁开；候选 `vectorScore` 恒填原始查询余弦 `rawQueryCos`（扩展相似度单存 `hopfieldScore`）；`hopfieldWeight = 0.14` 且绝不计入 `independentSources` 多路共振；`evaluateCragGate` 绝不给 `hopfield` 提供 OOV 硬锁豁免或置信度加分。

### 4. Wave 0 止血闭环与 Darwin 每周自动进化持久化
- **AuraBot 纯 Rust 多模态直传与缓存保护**：补齐 `onebot.rs` `get_image` API 与 `media.rs` 严格魔数校验（PNG/JPG/GIF/WEBP）、多帧动图检测及防 SSRF/UNC/设备路径拦截下载；`chat/hub.rs` 仅在真正进入回复时按需拉图（群聊水图零开销）；`aurabot_turn.rs` 对齐 `chatModels` 路由并将心情/记忆召回拆离为独立 `dynamicContext`；`native-runtime.mjs` 消费 `visionMode (auto|on|off)` 并在模型 400 拒图时自动去图重试一次；双端清理无效 `visionModel` 假输入框。
- **原生桌面端顶栏重构**：`AgentSoulNative.exe` 引入 4 档 `TopBarDensity` 与几何三区槽位分配，完整显示 7 项主导航（`对话 / 灵境 / 记忆 / 团队 / AuraBot / 插件 / 设置`），消除窄窗下主题胶囊粘连与导航遮挡。
- **Darwin-ECHO 每周自动进化持久化**：落盘 `darwin-policy.json`，支持跨重启/关机自动检测到期补跑。

---

## 实测验收清单

- **Rust 离线全量测试（`x86_64-pc-windows-gnu`）**：
  - `agent-soul-aurabot`：**35 passed, 0 failed**（14 单元测试 + 21 集成回归测试）
  - `agent-soul-kernel`（`v0.6.0`）：**56 passed, 0 failed**（含 ECHO-T0 三进制索引、GF(3) CRC、AVX2/FMA 边界、Windows 无锁热切换与 AuraBot 多模态 E2E）
  - `agent-soul-desktop`（`v3.3.0`）：**357 passed, 0 failed**（5 ignored，含顶栏多分辨率防重叠、双版本一致与 11 主题无头渲染）
- **Node 核心回归测试**：`v330-echo-ternary-kernel`、`v330-ccp-focus-manifest`、`v330-echo-hopfield-crag-guard`、`v321-darwin-weekly-persistence`、`aurabot-rust-bridge-and-turn`、`v320-echo-audit-hardening`、`v320-emotion-ptc-presets`、`v300-echo-kernel-bus`、`v300-huanqi-virtual-memory`、`v20-harness-tail`、`privacy-guard`、`payload-policy` 等 **97/97 PASS（0 fail）**。
- **安全与打包门禁**：`privacy-guard --check-repo` **0 命中**、`AgentSoulNative.exe --self-check` 全绿 `version: "3.3.0"`、POSIX `/` ZIP Central Directory 零反斜杠校验与 Core ESM 导入图闭环全通过。

---

## 下载与校验

- **图形安装（推荐）**：`AgentSoul-Setup-3.3.0.exe`（无需管理员权限，原地升级与卸载均保留 `config.json` 与 `data/`）
- **绿色便携包**：`AgentSoul-3.3.0-portable.zip`（含 `AgentSoulNative.exe`、`bin/agent-soul-kernel.exe`、内嵌 Node 运行时、本地向量模型、完整 `app/3.3.0/` 与公开视觉资产）
- **Web 界面增量补丁**：`AgentSoul-3.3.0-htmlpatch.zip`
- **完整性校验**：`SHA256SUMS-3.3.0.txt`
