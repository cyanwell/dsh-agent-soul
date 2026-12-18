# AuraBot / QQ 分身深度取证诊断与稳定性修复报告（v4.3.2）

> 本文档已严格执行隐私与凭据脱敏：零密钥/Token、零真实账号/群号、零私聊正文、零个人主机绝对路径。

---

## 一、生产症状与法医取证摘要

针对线上反馈的三大核心症状——**（1）QQ 分身回复明显变慢**、**（2）群生图经常发不出去 / 静默消失**、**（3）AuraBot 运行态不稳定（频繁断线退回 `standby`）**——对运行日志、SQLite 账本、会话帧文件、成品台账与请求遥测数据进行了只读交叉取证，结果全部收敛到精确可量化的工程根因：

### 1. 慢响应根因：社交会话上下文无限滚雪球（113K Tokens + 零压缩）

对生产请求遥测（3,384 条请求记录，按 `source=chat` 分桶与按日趋势）统计得出：

| Input Token 分桶 | 样本数 | 平均缓存命中率 | p50 耗时 | p90 耗时 | 最大耗时 |
|---|---:|---:|---:|---:|---:|
| `10k - 30k` | 48 | 0.66 | **6.0 s** | **11.6 s** | 24.6 s |
| `30k - 60k` | 822 | 0.78 | **7.9 s** | **22.3 s** | 150.6 s |
| `60k - 90k` | 190 | 0.85 | **8.4 s** | **41.8 s** | 290.9 s |
| **`90k - 120k`** | **123** | **0.88** | **35.9 s** | **128.0 s** | **196.1 s** |

按日趋势显示，群聊会话中位输入从 `30k` 一路攀升至 `112k` 后，延迟呈断崖式恶化（p50 从 `5.7s` 恶化至 `85~131s`，p90 达 `156~175s`）：

- **根因 R1（缺社交预算上限）**：`executeInternalAurabotTurn` 调用 `AgentLoop.turn()` 时仅传了 `autoCompact: true`，未针对 QQ 社交场景设置 `maxTokens` 与 `compactWatermarkRatio`。在高窗口模型下默认压缩水位极高，导致活跃群聊会话累积 **1,126 帧 / 10.57 MB / 113,499 inputTokens** 仍 **`compacts = 0`**（从未触发过一次检查点换气压缩）。
- **根因 R2（历史重复灌入包尾 + 粘滞图片滞留）**：活跃群聊 `frames.jsonl` 中 14 帧用户图片占据 **9.85 MB（93%）**，且从未触发 Epoch 检查点将旧图归档；同时 `executeInternalAurabotTurn` 在本地 `SessionStore` 已有完整连续对话帧的情况下，每轮仍将上游传入的 16 条 `history` 全量重复拼接进动态 `runtimeContext`（包尾），放大载荷并干扰推理。
- **根因 R3（无按会话并发隔离与超时中止）**：`executeInternalAurabotTurn` 缺少 per-chat 串行保护与 `AbortSignal` 传递。当单轮撞穿 180s 后，旧回合仍在后台继续运行并与新消息并发踩踏同一会话帧序列。

### 2. 群生图静默消失根因：三段耗时撞穿 180s + 降级吞图 + 路径脆弱

交叉比对生图台账（`paintings/ledger.jsonl`）与运行时错误日志：

- 连续多次群生图均已**真实出图并落盘为 2.0~2.5 MB PNG**，但随后在 19s~94s 内全部触发：
  `Core 推理回调失败: Core 回合推理超时 (180s)`。
- **根因 R4（三段总耗时撞穿 180s 硬超时）**：一次群生图包含「LLM 步 1（调 `qq_draw_image`，在 112K 上下文下耗时 48~114s）+ 生图生成（34~61s）+ LLM 步 2（画完后组织收尾一句话，耗时 40~180s）」，总耗时达 **180~310 秒**，直接被调用侧 180s 超时强杀，已生成的图片随整个回合被抛弃且对群聊静默。
- **根因 R5（降级路径丢弃 `generatedImages` & 非 ASCII 路径风险）**：
  - `executeInternalAurabotTurn` 在 `AgentLoop` 异常/中止降级到直调 `LlmClient.chat` 或失败时，返回值遗漏已生成的 `generatedImages`，导致图片直接丢失；
  - `qq_draw_image` 生成带中文/全角符号的原始文件名后，虽已复制安全 ASCII 文件 `painting-<uuid>.png`，但推入 `generatedImages` 队列的仍是含中文全角符号的原路径；
  - `Presence` 出站桥接在 OneBot 网关拒收本地路径时缺少受控 `base64://`（含 4MB 体积护栏）自动回退机制。
- **根因 R6（Token 统计全 0）**：`aurabot.db` 中 `token_usage` 全部记录均为 `0`。原因是 `AgentLoop.turn()` 最终返回值仅含 `{ text, steps, maxSteps }`（每步 `usage` 通过 `onEvent` 回调发射），而 `executeInternalAurabotTurn` 传入 `onEvent = null` 且只读取 `res.usage`。

### 3. 运行态不稳定根因：高频同步 `fsyncSync` 风暴触发租约续约超时与 WS 退回 `standby`

运行时日志密集出现：
- `Core 权威租约续约失败 (channel=qq_onebot, err=core_request_timeout)，立即断开退回 standby`
- `Core 权威租约续约失败 (channel=qq_onebot, err=LEASE_EXPIRED:http_409)，立即断开退回 standby`
- 慢 I/O 日志实测捕获 `leases.lock` 锁等待 `141ms`、`writeFileSync/renameSync` `122~253ms`。

- **根因 R7（每条出站消息与每 10s 心跳触发同步 `fsyncSync` + 文件锁风暴）**：
  - `POST /api/presence/outbox/dispatch` 每次发消息都调用 `leaseManager.renew()`（执行跨进程 `Atomics.wait` 文件锁 + `leases.json` 读盘 + `fs.fsyncSync` + `renameSync`），紧接着 `bridge.dispatchOutbound()` 两次调用 `persistBridgeState()`（又是两次 `fs.fsyncSync`），发一条消息造成 3 次主线程同步刷盘阻塞；
  - Windows NTFS 下瞬态 `EPERM`/`EBUSY` 导致 `renameSync` 偶发失败，进而引发 `core_request_timeout` → `LEASE_EXPIRED:http_409` → WS 主动断连进入 `standby`（单次失联 40s ~ 3min）。

---

## 二、根因修复清单

| 模块文件 | 核心改动 | 解决根因 |
|---|---|---|
| `src/aurabot/adapter/native-runtime.mjs` | 1. 新增按 `chatKey` 隔离的串行队列 `enqueueChatTurn`（不同群/私聊完全并发互不阻塞，同会话严格串行防踩踏）与运行统计 `getAurabotTurnRuntimeStats()`。<br>2. 为 QQ 会话配置专用预算（群聊 `maxTokens=42000`、私聊 `56000`、`compactWatermarkRatio=0.72`、`keepTailFrames=14/18`、`autoCompact=true`），并对已入帧的历史去重截短，保静态 `systemContext` Prefix-Cache。<br>3. 挂载回合总预算（`150s`）与**生图后快速收尾看门狗**（`28s`）：出图后若收尾文案卡慢立即中止并带图+自然兜底回复成功返回；修复降级/异常路径吞图；非 ASCII 危险文件名自动切换安全 ASCII 副本路径；动态夹紧生图超时。<br>4. 接入 `onTurnEvent` 实时累加每步 `usage`（含 `cachedTokens`），修复 `token_usage` 全 0。 | R1, R2, R3, R4, R5, R6 |
| `src/presence/config.mjs` | 强化 `atomicWriteFile` / `atomicWriteJson`：支持 `{ durable, renameRetries }` 选项；关键配置/密钥保持 `durable: true`（强制 `fsyncSync`），高频易失状态支持跳过同步 `fsyncSync` 仍保持 `.tmp + renameSync` 原子替换；Windows 瞬态 `EPERM/EBUSY/EACCES` 支持短退避自动重试。 | R7 |
| `src/presence/lease.mjs` | 新增零锁、零写盘快速验租 `verifyActiveLease()`（仍严格校验持有者/纪元/句柄/过期与坏账本 503 fail-closed，返回 `needsRenew` 提示）；`leases.json` 心跳写盘采用原子非阻塞 `durable: false`；优化 `withFileLock` 步长并容忍 Windows 瞬态锁争用。 | R7 |
| `src/presence/http.mjs` | `POST /api/presence/outbox/dispatch` 优先走 `leaseManager.verifyActiveLease()` 零写盘快速验租，仅在剩余 TTL 不足 50% 时才顺带调用 `renew()` 写盘，消除每条消息的租约写盘风暴。 | R7 |
| `src/presence/coordination-bridge.mjs` | 1. 导出 `prepareOutboundImageSegments`：将本地图片路径安全编码为 `base64://`，强制 4MB 体积上限并支持 `compressImage` 压缩钩子，超限返回结构化 `IMAGE_PAYLOAD_TOO_LARGE` 绝不静默丢弃。<br>2. `dispatchOutbound` 在本地图片路径被网关明确拒收（`failed`）时自动执行 1 次受控 `base64://` 回退重投，严守 `unconfirmed` 墓碑绝不重试红线。<br>3. `persistBridgeState()` 采用 `durable: false` 原子写减少事件循环阻塞。 | R5, R7 |
| `src/aurabot/qq-connect.mjs` | 新增并导出 `createWsReconnectWatchdog`：提供指数退避重连（含可控抖动与稳定连接自动归零）及心跳活动超时僵尸 socket 检测自愈能力。 | R7 |

---

## 三、验证与回归测试

新增端到端测试套 `test/v432-aurabot-speed-image-stability.test.mjs`（7 组场景），并与既有 11 组 AuraBot / Presence 回归测试联合执行：

- Per-chat 并发隔离（慢群 A 不阻塞群 B/私聊，同群严格串行）
- QQ 上下文预算、自动换气水位、Prefix-Cache 保活与历史去重
- 群生图后快速收尾看门狗、非 ASCII 路径安全切换、降级/异常路径零吞图
- `AgentLoop` 事件流真实 `usage` / `cachedTokens` 汇总（修复全 0 统计）
- Outbox 图片 `file://` → `base64://` 回退、4MB 体积护栏 + 压缩钩子、`unconfirmed` 墓碑严禁重试
- `verifyActiveLease` 零写盘热路径、TTL < 50% 自动续期、坏账本 503 fail-closed
- WS 指数退避重连、稳定归零与僵尸连接心跳检测
