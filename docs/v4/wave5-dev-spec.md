# AgentSoul v4.0 · Wave 5 Dev Spec（VCTX-100M 零新工具虚拟上下文引擎 Phase 1–3）

spec_approved: yes (lead / maintainer 授权, 2026-12-12)
branch: v4-dev
round_limit: 3
prerequisite: Wave 4 审计通过并合入 v4-dev

## DS1 目标

按 `docs/v4/refs/vctx-100m-v1.5.md` 落地 `VCTX-100M` 虚拟上下文引擎，在不新增任何 LLM 工具（`tools[]` 增容 = 0）的前提下，让 AgentSoul 能在 10K–20K 活窗内稳定检索、浏览、全量流式统计 100 MiB 级本地语料库/日志/代码库。

## DS2 交付项与硬要求

### W5-A：Phase 1 — `corpus_stream` 与异步 `scanLines` + 三级输出契约

1. **`src/vctx/corpus-pager.mjs`（新建）**：
   - 将任意只读语料文件/目录挂载为 `2 KiB` 逻辑 L0 页（100 MiB ≈ 51,200 页），生成统一门牌 `corpus:<id>#p=00001` 与结果门牌 `corpus:<id>#result=<hash>`；
   - `src/db/ptr.mjs` 扩展解析 `corpus:` 门牌（防路径穿越、严格白名单 charset）；
   - 所有换入原文与结果落盘必须经过既有隐私脱敏守卫（拦截 `sk-` / `AKIA` / 私钥 / 敏感邮箱等凭据模式）。
2. **`src/ptc/ptc-runtime.mjs`（或现有 PTC 沙盒模块）扩展异步流式 `corpus.scanLines`**：
   - 运行在独立 `node:worker_threads` + `node:vm` 沙盒内；
   - `vm.Script` 支持 `async` IIFE 执行 `await corpus.scanLines(corpusId, reducer, initState, opts)`，宿主按 256 KiB chunk 异步读盘、逐块同步调用纯函数 `reducer`，结果回传 VM 前强制经 `vm.runInContext('JSON.parse', ctx)(JSON.stringify(res))` 跨 realm 克隆，确保 `Array.isArray` 与 `instanceof Object` 100% 合法；
   - **三级输出契约**：
     - `<= 500 tok`：内联返回；
     - `500 tok ~ 64 KiB`：落盘并返回 `corpus:<id>#result=<hash>` 门牌 + 预览；
     - `> 64 KiB`：触发 `maxOutputBytes` 硬熔断并给出明确错误码。
   - **性能门禁**：100 MiB 日志流式全扫 `< 800 ms`、Worker 堆增量 `< 16 MB`、主线程 `monitorEventLoopDelay()` P99 Windows `< 25 ms`（或单次 50 ms 定时器偏差 `< 25 ms`）。

### W5-B：Phase 2 — 零新工具托管路由 + 零 LLM 脱值路标结构树 + 两阶段预算仲裁

1. **`src/vctx/struct-tree.mjs`（新建）**：
   - **脱值路标硬规则**：L1–L3 路标严禁写入具体配置数值/版本号/端口号，只保留主题、文件名、符号名与精确 `corpus:<id>#p=` 门牌（防模型看摘要瞎编）；
   - 代码库直用目录 + 轻量正则/符号抽取毫秒建树；纯文本 `< 5 s` 零 LLM 切 L1 页并按 `content_hash` 懒缓存 L2/L3；
   - 支持静态只读挂载（L3 骨架放槽 ③ `index`）与动态可变语料（每 4,096 页分区骨架，$p_{\text{mut}} \le 1/4096$，动态 L0/摘要进槽 ⑤ `<runtime_tail>`）。
2. **`src/vctx/budget-arbiter.mjs`（新建）**：
   - 严格实现 v1.5 两阶段预算仲裁方程：
     - 阶段 1 计算 `remaining = B_total - C_S123 - C_S4 - C_nav - C_S6_reserve`；
     - 阶段 2 当 `remaining < 512` 触发槽 ④ 72% 水位裁半并当轮重算 `remaining'`，保证单轮严格 `total <= B_total`（`overflows === 0`）；
   - 接入既有 ECHO 召回 / PTC 路由，**绝不向 `tools[]` 新增任何工具声明**。

### W5-C：Phase 3 — 128 MB 专用内存 / 512 MB 磁盘 LRU 索引缓存管理器

1. **`src/vctx/corpus-mmu.mjs`（新建）**：
   - 管理多语料索引（倒排符号 + 量化向量/RBQ 缓存），严格执行 `maxMemoryBytes = 128 MiB` 内存 LRU 硬顶与 `maxDiskBytes = 512 MiB` 磁盘 LRU 配额（按访问顺序换出，带哈希完整性校验）；
   - 热库切换 `< 10 ms`，冷库磁盘重载 `< 100 ms`；
   - 实测脚本 `tools/bench-vctx-100m.mjs` 自动生成/清理临时 100 MiB 语料（位于系统临时目录，绝不留在仓库内），输出全套实测指标 JSON。

## DS3 文件归属

| 路径 | 归属 |
|---|---|
| `src/vctx/corpus-pager.mjs`（新建） | 实现工程师 |
| `src/vctx/struct-tree.mjs`（新建） | 实现工程师 |
| `src/vctx/budget-arbiter.mjs`（新建） | 实现工程师 |
| `src/vctx/corpus-mmu.mjs`（新建） | 实现工程师 |
| `src/db/ptr.mjs`（新增 `corpus:` 门牌解析，保持既有 `log:/v4log:/idx:/tool:/墨:` 100% 兼容） | 实现工程师 |
| `src/ptc/`（如存在 PTC runtime，补全异步 `scanLines` 与跨 realm 克隆及三级输出契约；具体路径以实现前核对为准） | 实现工程师 |
| `tools/bench-vctx-100m.mjs`（新建） | 实现工程师 |
| `test/v4-w5-*.test.mjs`（新建） | 实现工程师 |
| `native/**`、`src/aurabot/**`、`src/agent/loop.mjs`、`test/v4-w0-audit-*.test.mjs` | ReadOnly |

## DS4 必须新增的测试

1. `test/v4-w5-corpus-stream.test.mjs`：覆盖 `corpus:` 门牌防穿越、脱敏守卫（`sk-` / `AKIA` / 邮箱）、跨 realm `Array.isArray` / `instanceof Object`、三级输出契约（≤500 tok / 500–64KB 门牌 / >64KB 熔断）、Worker 异步流式不堵主线程。
2. `test/v4-w5-struct-tree-and-budget.test.mjs`：覆盖脱值路标校验（严禁泄露具体数值）、两阶段预算仲裁 30 轮连续增长仿真 `overflows === 0`、零新增 LLM 工具断言。
3. `test/v4-w5-mmu-lru.test.mjs`：覆盖多语料超过 128 MB 内存配额与 512 MB 磁盘配额的 LRU 淘汰、完整性哈希校验与冷热切换延迟校验。

## DS5 验收门禁

1. 所有 `test/v4-w5-*.test.mjs` 与全量历史测试 0 FAIL。
2. `node tools/bench-vctx-100m.mjs` 在本机真实 100 MiB 临时语料上通过全部延迟与内存门禁（脚本结束自动删除临时 100 MiB 文件）。
3. `node .githooks/privacy-guard.mjs --check-repo` 通过。
4. 写入中文交付报告 `docs/v4/wave5-report.md`。

## DS6 禁区

- 严禁向 `tools[]` 新增 LLM 工具；
- 严禁在仓库内留下临时大语料文件；
- 严禁把任何凭据原文透传到 L0 换入或落盘结果门牌；
- 绝不引入新 npm 依赖、绝不写本机绝对路径、绝不 git commit / push。
