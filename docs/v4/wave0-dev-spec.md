# AgentSoul v4.0 · Wave 0 Dev Spec（止血）

spec_approved: yes (lead / maintainer 授权, 2026-12-12)
branch: v4-dev
round_limit: 3

## DS1 目标

修复 3.3.0 两份第三方问题报告中坐实的两个生产级 bug，以及测评报告中的 3 条真实红测。不做任何新功能。

## DS2 问题与必须达到的结果

### W0-A：AuraBot / 对话回合前 Node 主线程冻结 12.4–13.3 s

证据（第三方报告，已在源码确认行号存在）：
- `src/db/echo-vector-cache.mjs` `windowSnapshotMatchesRows()`（约 L243–L283）在 strict 模式或快照失效路径上，把全部窗口向量 BLOB 逐行读出，再用 `DataView.getFloat32` 逐元素比对；9 个 (source × modelKey) 组合各扫一次全表。
- `echoHybridSearch` 在主线程走同步 `node:sqlite` 读；生产库上存在常驻写者（AuraBot 入库、echoLive 扫描），同步读撞写锁 / WAL checkpoint 时整个事件循环被冻住。
- 对照实验：关闭 `echo-reflex` 检索后 12.5 s → 226 ms。

必须达到：
1. 快照校验不再逐元素比对全表。改为 O(1)/O(行数) 的指纹校验（例如：行数 + max(rowid) + 生成号 + 按块 hash，或 `PRAGMA data_version`），比对向量时若仍需字节级核对，用 `Buffer.compare` / `Float32Array` 批量比较，禁止逐 float `DataView`。
2. 混合维度（512 / 1024）与不同 modelKey 分开缓存、分开校验；一次检索只校验本次真正要用的 (source, modelKey)。
3. 反射弧 / 社交回合的记忆检索不得在主线程同步等锁：优先复用 `src/db/echo-query-worker.mjs` 的 worker 通道；若某路径必须同步，设置很小的 `busy_timeout` 并在超时后降级（返回空召回 + 记录日志），绝不阻塞事件循环。
4. 不降低检索结果正确性：同一查询修复前后返回的门牌集合一致（允许排序在分数完全相等时不同）。

### W0-B：并行 tool_call 第 4 轮必触发 HTTP 400，会话永久报废

证据（已在源码确认）：`src/agent/context-manager.mjs` `framesToDialogWithMeta()`
- `case FRAME.TOOL_CALL`（约 L2040–L2068）按“数组最后一条消息是不是 assistant”做位置邻近合并；`sameTurn` 判据在 `!prev.__turnId` 时直接放行。
- 并行时两个 TOOL_CALL 被中间消息隔开，第二个另开一条 assistant，形成 `assistant[tc1] → assistant[tc2] → tool(c1) → tool(c2)`，上游返回 `Messages with role 'tool' must be a response to a preceding message with 'tool_calls'`。
- `case FRAME.TOOL_RESULT`（约 L2070）无条件 push，不回查 callId。

必须达到：
1. TOOL_CALL 按稳定归属键分组（turnId + step，或 callId 所属的同一步），同一步的所有 tool_call 合进同一条 assistant 消息，顺序与原始帧一致。
2. 在把对话发给 LLM 之前做**结构校验并就地修复**：每条 `role:'tool'` 必须能在其前方最近一条带 `tool_calls` 的 assistant 中找到对应 `id`；每个 `tool_calls[].id` 必须有对应的 tool 结果。找不到的：缺结果的 call 补一条合成的 `"[tool result unavailable]"` 结果，孤儿 tool 消息丢弃并记录日志。修复后的序列必须满足 OpenAI / DeepSeek 的 tool 消息协议。
3. 已经因为这个 bug 永久 400 的老会话，下一次请求能自动恢复（因为发出前会被校验修复），不需要用户手工处理。
4. 折叠（`[FOLDED_ARG: …]`、TOOL_REF 等）不得丢失 `tool_calls` 结构字段（id / function.name）。

### W0-C：3 条真实红测（测评报告第一节）

- `tool-context-protocol.test.mjs` 约 L761：“过往回合大输出必须折成 TOOL_REF 指针”
- `pr45-hardened-backend.test.mjs` 约 L723：“老图帧的图片必须被丢弃” actual='object' expected='string'
- `tool-context-protocol.test.mjs` 约 L1074：“老帧应触发运行期虚拟折叠”

必须达到：逐条判定是“代码回归”还是“测试没跟上多模态 content parts 结构”，在交付报告里写明判定依据。是回归就修代码，是测试过期就按当前正确行为更新断言（断言必须更严格或同等严格，不许删检查项）。

## DS3 文件归属

| 路径 | 归属 |
|---|---|
| `src/db/echo-vector-cache.mjs` | 实现工程师 |
| `src/db/vectors-store.mjs` | 实现工程师（Round 3 授权：仅限修复 A1 分库连接配置抛错关句柄与显式超时透传） |
| `src/db/echo-reflex.mjs` | 实现工程师 |
| `src/db/echo-query-worker.mjs` | 实现工程师 |
| `src/db/echo-hybrid-search.mjs` | 实现工程师（只允许为 worker 化及显式分库连接/取消检查做最小改动） |
| `src/memory/echo-kernel.mjs` | 实现工程师（Round 2/3 授权：仅限 `recall()` 召回入口、冷启动 L0 非阻塞化、自动模型选择与 `signal` 中止传播，不得改动 Darwin / fitness / genome 逻辑） |
| `src/agent/context-manager.mjs` | 实现工程师 |
| `src/agent/loop.mjs` | 实现工程师（Round 3 授权：允许接入发送前幂等校验、向 `recall()` 透传 `signal` 修 A4、为新持久化的 assistant/tool_call/tool_result 帧写入稳定 `step` 标识修 B1） |
| `test/v4-w0-audit-*.test.mjs` | ReadOnly（独立审计员的对抗测试，实现者**严禁修改**，必须让它们原样跑绿） |
| `test/**`（除 `v4-w0-audit-*.test.mjs` 外与本 spec 相关的用例） | 实现工程师 |
| `src/aurabot/**`、`native/**`、`src/web/**` 其余文件 | ReadOnly（需要改时返回 `NEEDS_SPEC_UPDATE`） |
| `.githooks/**`、`package.json`、版本号文件 | ReadOnly |

## DS4 必须新增的测试

1. `test/v4-w0-tool-call-pairing.test.mjs`：构造串行、并行双调用、并行三调用、中间夹 assistant 文本帧、夹 RESULT 帧、折叠参数、缺结果、孤儿结果 8 种帧序列，断言 `framesToDialogWithMeta` + 发送前校验输出的消息序列 100% 满足 tool 协议。包含一个“连续 10 轮并行双调用”的回放用例。
2. `test/v4-w0-vector-cache-fingerprint.test.mjs`：断言快照校验不再调用逐元素比较（可通过计时或计数桩）；断言 512/1024 混合 modelKey 分开缓存；断言修复前后同一查询门牌集合一致。
3. `test/v4-w0-reflex-nonblocking.test.mjs`：模拟数据库被写锁占住，断言反射弧检索在设定超时内返回降级结果，事件循环延迟（`monitorEventLoopDelay` 或定时器漂移）不超过 200 ms。

## DS5 验收门禁（必须全部由命令输出证明）

1. `node --test test/*.test.mjs`：除环境类失败外（无预编译 Rust 内核等，需逐条列出原因），0 真实失败；W0-C 三条转绿。
2. DS4 三个新测试文件全部通过。
3. `node .githooks/privacy-guard.mjs --check-repo` 通过。
4. 交付报告 `docs/v4/wave0-report.md`：每个问题写“根因 → 改动 → 证据（命令 + 输出摘录）”，以及未验证项。

## DS6 禁区

- 不许为了让测试通过而删除或放宽已有断言、删检查项、跳过测试。
- 不许改动生产目录、不许 git commit / push、不许读取任何 `.dpapi`、`token.txt`、`config.json` 中的密钥字段。
- 不许引入新的 npm 依赖。
- 代码与文档中不许出现本机绝对路径（如用户目录）和任何密钥样式字符串。
