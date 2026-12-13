# AgentSoul v4.0 · Wave 5 交付报告（VCTX-100M 虚拟上下文引擎 + A7–A8 + 独立审计返修闭环）

> 对应规范：`docs/v4/wave5-dev-spec.md`、`docs/v4/refs/vctx-100m-v1.5.md`、`docs/v4/v4-arch-ui-blueprint.md`（§A7–§A8）  
> 目标分支：`v4-dev`  
> 状态：**全部模块、合流接线、A7–A8 不变量及 6 P0 / 5 P1 独立审计返修全部落地并通过实测验真**

---

## 一、交付摘要

在不向 LLM `tools[]` 新增任何工具声明（`addedLlmTools === 0`）且零新 npm 依赖的前提下，完成了 `VCTX-100M` 三阶段核心引擎、既有 `ptr.mjs` / `ptc-runtime.mjs` / `ptc-worker.cjs` 合流接线、A7–A8 硬不变量，以及独立对抗审计提出的 **6 项 P0 与 5 项 P1** 全部闭环修复：

1. **Phase 1 & A7（`src/vctx/corpus-ptr.mjs`、`src/db/ptr.mjs`、`src/vctx/corpus-pager.mjs`、`src/harness/ptc-runtime.mjs`、`src/harness/ptc-worker.cjs`）**：
   - **P0-1 门牌与真实路径防逃逸**：`src/db/ptr.mjs` 导出 `parseCorpusPtr` / `formatCorpusPtr` 并纳入统一 `parsePtr` / `isPtr`；`readByPtr` / `readResultByPtr` 强制校验语料已在本实例挂载（未挂载抛 `VCTX_CORPUS_NOT_MOUNTED`），所有落盘读写经 `fs.lstatSync` + `fs.realpathSync` 拦截 symlink / junction 逃逸。
   - **P0-2 全规则入口脱敏 + 任意长度多行 PEM 中间页掩码**：流式扫描在进入 reducer 前覆盖全部高危前缀与 KV 赋值词根（`password`/`passwd`/`secret`/`token`/`api_key`/`apikey`/`private_key`/`authorization`/`bearer` + `sk-`/`AKIA`/邮箱/PEM），跨块与跨超长无换行切分边界均做上下文脱敏；L0 分页挂载增加 O(1) 内存流式全局 PEM 字节跨度扫描，即使 BEGIN/END 距中间页超过 ±4 KiB 也 100% 返回 `[REDACTED_PRIVATE_KEY]`。
   - **P0-3 零漂移原始 UTF-8 字节偏移**：纯 ASCII 未脱敏块走 O(1) 快路径，凡含多字节中文或脱敏替换行均按原始未脱敏行 UTF-8 字节长度（含 `\r`/`\n`）精确累进 `meta.byteOffset` 与 `meta.ptr`，0 字节漂移。
   - **P0-4 全通道统一脱敏**：只要传入 `corpusPager` 或开启 `corpusStrictOutput: true`（即使未传 `corpusPager`），`result` / `logs` / `checkpoints` / `onCheckpoint` 回调 / `error` / 落盘文件全部统一脱敏。
   - **P0-5 单遍严格 JSON 物化**：主线程与 Worker 均使用 `node:util` `types`（V8 内部槽位校验）+ 精确原型链校验 + 单次属性读取物化进无 getter 纯净对象，彻底阻断 `Symbol.toStringTag` 伪造与 getter TOCTOU；`corpusStrictOutput: true`（无论是否调用 `scanLines`）均严格拒绝 `NaN`/`Infinity`/`-Infinity`/循环引用/`BigInt`/`Map`/`Set`（报 `VCTX_NON_JSON_VALUE`）。
   - **P0-6 不可突破 64 KiB 硬上限**：强制 `HARD_MAX_OUTPUT_BYTES = 65536`，任何调用方选项仅可收紧、不可抬高，65,537 B 恒触发 `VCTX_MAX_OUTPUT_BYTES` 硬熔断。

2. **Phase 2 & A8（`src/vctx/struct-tree.mjs`、`src/vctx/budget-arbiter.mjs`）**：
   - **P1-1 规范 6 元缓存键 + 全字节流式 SHA-256**：6 元缓存键改用规范 `JSON.stringify([corpusId, contentHash, indexSchema, modelKey, frameContentHash, privacyPolicyVersion])` 消除分隔符碰撞；移除 8 MiB 稀疏采样捷径，对任意大小语料执行全字节流式 SHA-256，任意 1 字节改写 100% 失效缓存。
   - **P1-4 磁盘结构树缓存完整性摘要与脱值重验**：写入缓存时持久化 `integritySha256`；加载时双重校验 SHA-256 摘要与全节点 `inspectWaypointValueLeak`（含全角数字与非 ASCII Unicode 数字），任一异常立即 fail-closed 删除损坏缓存并干净重建。
   - **P1-5 固定槽超预算显式不可行契约**：当 `C_S123` 或 `C_S123 + C_S6_reserve > B_total` 时，所有动态槽强制归零，显式返回 `ok: false, infeasible: true, code: 'VCTX_FIXED_SLOTS_EXCEED_BUDGET', overflow: false, allocatedTotal <= B_total`，绝不静默返回 `overflow: true`。

3. **Phase 3 & A8（`src/vctx/corpus-mmu.mjs`）**：
   - **P1-2 切片 Buffer 独立紧致拷贝 + 先预留后分配**：写入前先估算预算并完成内存/磁盘预留，再分配缓冲；对任何切片 Buffer 或 Node 8 KiB Slab Pool 视图独立紧致拷贝（小缓冲用 `allocUnsafeSlow`，大缓冲用 `allocUnsafe`），确保实际保留 RAM 与记账字节严格一致。
   - **P1-3 真实磁盘目录峰值配额守卫**：`diskBytesUsed` 计入全部 `.rbqcache` 与 `manifest.json` 真实字节，分配前预留覆盖 `.tmp` 与双 manifest 共存瞬时峰值，确保任意瞬间目录真实总字节 `<= maxDiskBytes`。
   - 保持同键并发 `loadCorpusAsync` Promise 复用、引用计数保护（全员被 pin 降级 `stream_fallback`）与代际版本号防迟到回写（`stale_discarded`）。

---

## 二、文件清单

| 文件路径 | 类型 | 职责 |
|---|---|---|
| `src/vctx/corpus-ptr.mjs` | 新建 | `corpus:` 门牌编解码、`formatCorpusPtr` / `parseCorpusPtr` 与 `realpath` 防逃逸校验 |
| `src/vctx/corpus-pager.mjs` | 新建 | 2 KiB L0 分页、流式 PEM 跨度索引、A7 跨页/跨块脱敏与零漂移偏移、单遍严格 JSON 物化、64 KiB 不可突破硬顶 |
| `src/vctx/struct-tree.mjs` | 新建 | 零 LLM 脱值路标结构树、规范 6 元缓存键、全字节 SHA-256、磁盘缓存完整性校验与动态 4,096 页分区骨架 |
| `src/vctx/budget-arbiter.mjs` | 新建 | v1.5 两阶段预算仲裁方程、固定槽超预算不可行契约、30 轮仿真与零新增 LLM 工具路由 |
| `src/vctx/corpus-mmu.mjs` | 新建 | 128 MiB 内存 / 512 MiB 磁盘 LRU MMU、先预留后分配、紧致切片拷贝、真实目录磁盘峰值守卫与并发防迟到回写 |
| `src/db/ptr.mjs` | 接线修改 | 导出 `parseCorpusPtr` / `formatCorpusPtr` 并纳入统一 `parsePtr` / `isPtr`，全兼容既有门牌 |
| `src/harness/ptc-runtime.mjs` | 接线修改 | 薄接入 `corpusPager`、`corpusStrictOutput` 全通道脱敏与不可突破 64 KiB 硬熔断（0 新增工具） |
| `src/harness/ptc-worker.cjs` | 接线修改 | 受控语料注册表、全规则 KV/PEM 流式脱敏、精确原始 UTF-8 偏移与单遍严格 JSON 物化 |
| `tools/bench-vctx-100m.mjs` | 新建 | 真实 100.00 MiB 临时语料端到端门禁压测脚本（位于系统临时目录，结束后自动删净） |
| `test/v4-w5-corpus-stream.test.mjs` | 新建 | 门牌、L0 脱敏、Worker 跨 realm、三级输出契约与非阻塞事件循环单测 |
| `test/v4-w5-struct-tree-and-budget.test.mjs` | 新建 | 脱值路标、懒缓存、动态分区、30 轮仲裁与零新增工具单测 |
| `test/v4-w5-mmu-lru.test.mjs` | 新建 | 128 MiB 内存 / 512 MiB 磁盘 LRU、完整性校验与冷热切换延迟单测 |
| `test/v4-w5-integration.test.mjs` | 新建 | A7–A8 合流与全部 6 P0 + 5 P1 独立审计对抗回归测试 |
| `docs/v4/wave5-report.md` | 新建 | Wave 5 中文交付报告 |

---

## 三、实测验真数据（Node v22.22.2，Windows）

### 3.1 单元测试与回归测试

1. `node --test test/v4-w5-corpus-stream.test.mjs test/v4-w5-struct-tree-and-budget.test.mjs test/v4-w5-mmu-lru.test.mjs test/v4-w5-integration.test.mjs`：**26 / 26 PASS，0 FAIL**（耗时 `4.75 s`，完整覆盖全部 6 P0 + 5 P1 对抗回归用例）。
2. `node --test test/v320-emotion-ptc-presets.test.mjs`：**11 / 11 PASS，0 FAIL**（既有 PTC 与沙盒红线零回归）。

### 3.2 真实 100.00 MiB 端到端压测（`node tools/bench-vctx-100m.mjs`）

| 验收项目 | 实测值 | 门禁要求 | 结论 |
|---|---|---|---|
| 临时语料规模与分页 | `104,857,600 B`（`100.00 MiB`，`51,200` 页） | 精确 100 MiB / 51,200 页 | PASS |
| Worker + `node:vm` 异步 `scanLines` 耗时 | **`718.79 ms`**（壁钟 `774.74 ms`，扫 `1,068,605` 行，命中 `16,797` 条 ERROR） | `< 800 ms` | PASS |
| Worker 堆内存增量 | **`13.62 MB`** | `< 16 MB` | PASS |
| 主线程 `monitorEventLoopDelay()` P99 | **`19.35 ms`**（50 次心跳） | Windows `< 25 ms` | PASS |
| 跨 realm 身份检查 | `Array.isArray === true`，`instanceof Object === true` | 100% 合法 | PASS |
| 零 LLM 结构树 100 MiB 挂载（含全字节 SHA-256） | **`1,267.54 ms`**（L1 `3,200` 节点，槽 ③ `291 tok`，脱值 0 违规） | `< 5,000 ms` & 零数值泄漏 | PASS |
| 两阶段预算仲裁 30 轮连续增长 | `maxTotal = 20000 / 20000`，**`overflows = 0`**，2/2 裁半当轮恢复 | `overflows === 0` | PASS |
| 新增 LLM 工具数 | **`0`** | `=== 0` | PASS |
| MMU 内存 LRU（5×36 MiB 压入 128 MiB 池） | 稳控 **`108 MiB / 128 MiB`**，瞬时峰值 **`108 MiB`**（3 次换出，残留预留 `0 B`） | `<= 128 MiB` 且瞬时零超额 | PASS |
| MMU 热库切换延迟 | **`0.067 ms`** | `< 10 ms` | PASS |
| MMU 冷库磁盘重载 + 全字节校验 | **`62.287 ms`** | `< 100 ms` | PASS |
| MMU 磁盘 LRU 配额（含 manifest 与瞬时峰值） | 稳控 **`3.99 MiB / 4 MiB`**，瞬时峰值 **`3.99 MiB`**（残留预留 `0 B`） | `<= 配额` 且瞬时零超额 | PASS |
| 100 MiB 临时文件清理 | `tempCleaned: true`（系统临时目录零残留） | 必须删净 | PASS |

### 3.3 隐私与编码门禁

- 全部 14 个 Wave 5 新建/修改文件经 `.githooks/privacy-guard.mjs`（`scanAndSanitizeText`）及 UTF-8 无 BOM 核查：**0 密钥命中、0 隐私路径命中、0 BOM、0 残留大语料文件**。
