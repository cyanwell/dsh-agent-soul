# 面向中文与跨会话场景的 AI 记忆系统同尺学术基准评测：AgentSoul ECHO v4.3 与国内及国际 16 款主流开源系统的双层实测研究

> **报告类型**：Unified Benchmark v4.0 学术级同尺实测论文（双层全量实测：Layer-1 确定性检索层 + Layer-2 统一底模端到端生成层）  
> **评测日期**：2026-12-17  
> **唯一原始数据真相源**：`<BENCH_ROOT>/v43-corpus/reports/v43-cn-ecosystem-academic-report.json`  
> **冻结语料校验码（Manifest SHA-256）**：`2de78b51980e3cd4cbe4d45cec94d15691511a13da43369aae1b49aca96a1a33`  
> **复现随机种子**：`20261217`（零缓存直连、零合成/估测分、零竞品源码修改）

---

## Abstract

随着 AI Agent 从单轮对话走向长期驻留，国内开源社区（DSH / OpenClaw / B站开源生态）与国际学术界涌现出大量本地记忆插件与混合检索框架。然而，现有公开测评普遍存在底模不统一、向量模型不一致、跳过拒答与过期冲突治理、以及将纯检索命中混同为端到端问答能力等方法学缺陷。本研究构建了严格同尺的双层学术基准评测体系，将 **AgentSoul ECHO v4.3** 与本地真实拉取并运行的 **11 款国内与国际最新开源记忆插件**（11/11 全部在 Windows 本地 100% 跑通，零排除）及 **5 款经典/国际基线**（总计 **17 个真实系统**），置于完全一致的硬件、统一本地 512 维向量模型（`BAAI/bge-small-zh-v1.5` ONNX）与统一端到端生成底模（`deepseek-v4.1-flash`，`thinking: disabled`, `temperature: 0`）下，在 Unified Benchmark v4.0 的六大赛道（T1 LongMemEval、T2 LoCoMo、T3 CN-CausalChain 208 题、T4 Local-Governance Golden 80、T5 BEAM 100K 80 题、T6 论文零文件重拼 54Q + WholePaper 36 块）及 120 题分层端到端问答（累计 2,040 次主答调用 + 489 次盲审裁决调用）上完成全量实测。

实测结果表明：（1）在涵盖六维综合能力剖面的全局评估中，**AgentSoul ECHO v4.3** 以 **67.91%** 的六维综合能力指数位列 17 个系统第一（领先第二名 `Meow Memory` 47.46% 与第三名 `StrataGate` 47.44% 超过 **+20.45 pp**），并在 **T4 本地治理与抗过期**（`Recall@5=98.44%`、`StaleFactSuppression=93.75%`、`NegationTop1=100.00%`、`AbstentionRecall=100.00%`、`AbstentionPrecision=94.12%`）与 **T6 论文零文件重拼**（54Q 通过率 `87.04%`、WholePaper 五维综合 `98.06%`、`ChunkCoverage=100.00%`、`Contamination=0.00%`）上形成断层优势；（2）在统一底模 120 题端到端问答中，**`memsearch` (59.17%)**、**`Meow Memory` (57.50%)**、**`rank-bm25` (57.50%)**、**`AgentSoul ECHO v4.3` (56.67%, 95% CI [48.3%, 65.0%])**、**`记忆核心 memory-eternal` (55.83%)** 与 **`StrataGate` (55.00%)** 构成第一梯队（两两双尾 Fisher 精确检验 `p >= 0.79`，无显著差距），其中 ECHO v4.3 在 T4 E2E 拿到 **100.00% (20/20)**、在 T6 论文 E2E 拿到全场第一 **60.00% (12/20)**；（3）实验同时诚实揭示了 ECHO v4.3 在纯英文长程对话赛道（T1 `68.29%`、T2 Core `51.11%`、T5 `46.83%`）相对 `Meow Memory`（`80.04%` / `71.11%` / `60.44%`）与 `StrataGate`（`79.54%` / `73.12%` / `58.17%`）存在英文词法召回差距，而 `jiunian920/dsh-local-memory` 则是除 ECHO 外**唯一**在 T4 过期压制上达到 `93.75%` 的外部插件。在延迟—质量帕累托前沿上，**`Sliding-Win` → `ReMe` → `rank-bm25` → `StrataGate` → `Meow Memory` → `ECHO v4.3`** 构成全 17 系统的 6 个实测占优前沿点。

---

## 1. 实验环境与公平性协议

### 1.1 软硬件环境快照

所有 17 个系统的建库、检索与端到端评估均在同一台物理主机上顺序或低并发执行（避免磁盘 I/O 争用导致延迟失真），全部临时索引与评测缓存严格隔离于独立评测根目录（`<BENCH_ROOT>/`），不写入系统盘且零修改业务源码：

| 环境项 | 实测快照 |
|---|---|
| 操作系统 | `Windows_NT 10.0.26320 (x64)` |
| 处理器 | `Intel(R) Core(TM) i7-8750H CPU @ 2.20GHz`（6 核 12 线程） |
| 系统内存 | `23.85 GB` |
| Node.js 运行时 | `v22.22.2`（配合 `--experimental-transform-types` 与零入侵 ESM `.js -> .ts` 解析钩子直接运行 TypeScript 插件） |
| Python 运行时 | `3.12.13`（独立隔离虚拟环境 `<BENCH_ROOT>/.venv-bench`，核心包：`rank-bm25 0.2.2`、`numpy 2.5.5`、`qdrant-client 1.20.1`、`mem0ai 2.2.1`、`milvus-lite 3.2.2`、`lancedb`、`reme-engine 0.1.0`） |
| 冻结语料清单 | `<BENCH_ROOT>/v43-corpus/manifest.v4.json`（17 个输入文件全量 SHA-256 核验通过，`manifestSha256 = 2de78b51980e3cd4cbe4d45cec94d15691511a13da43369aae1b49aca96a1a33`） |

### 1.2 统一本地向量模型（Shared Embedder）与双轨透明披露

为消除不同向量模型维度、语种偏向与 API 抖动引入的混杂变量，所有支持接入外部/自定义 Embedding 的系统统一对接**同一本地真实 ONNX 向量模型**，并通过本地回环服务与磁盘确定性向量缓存（`<BENCH_ROOT>/.tmp/bge512-vec-cache.jsonl`）保证同一文本在所有系统内获得逐位一致的 512 维 L2 归一化向量：

- **模型标识**：`BAAI/bge-small-zh-v1.5`（本地 ONNX，非合成哈希，`isSynthetic: false`）
- **向量维度**：`512`
- **模型文件 SHA-256**：`15b717c382bcb518ba457b93ea6850ede7f4f1cd8937454aa06972366cd19bcc`
- **向量复用统计**：`7,396` 条文档向量与 `640` 条查询向量全部经真实 ONNX 推理并跨系统严格复用

**零源码篡改与 `embeddingMode` 透明披露原则**：本研究严格遵循学术诚信红线——**绝不修改任何外部竞品插件的业务源码以削弱或加强对方**。针对不同插件的原生能力，全量披露其真实检索模式：
1. `shared_bge_small_zh_512d`（11 款系统）：原生支持向量/混合检索，全部统一接入上述 BGE-small-zh 512d 向量（`ECHO v4.3`、`dsh-local-memory`、`memory-eternal`、`dsh-mneme`、`memory-lancedb-pro`、`ReMe`、`memsearch`、`SimpleMem`、`Mem0 Local`、`Hybrid RRF`、`Dense Qdrant`）。
2. `native_lexical_bm25` / `native_lexical_bm25_rrf` / `native_lexical_graph`（5 款系统）：原生采用纯词法 BM25、RRF 或本地图索引，未外接或离线不强依赖外部向量服务（`Meow Memory`、`StrataGate`、`灵枢 Lingshu`、`DSH Mnemon`、`rank-bm25`），均 100% 忠实运行其原生检索引擎。
3. `none_recency_only`（1 款对照下界）：`Sliding-Win`（仅按写入顺序返回最近 $K$ 条记录）。

### 1.3 统一端到端生成底模协议（Layer-2 E2E QA）

所有 17 个系统的 Layer-2 端到端问答均使用完全一致的推理接口、参数、Prompt 与评分管线：

- **API 端点**：`https://api2.ssll.asia/v1/chat/completions`（直连无代理，凭据仅从环境变量 `SSLL_DEEPSEEK_API_KEY` 读取，不落盘、不打印）
- **请求模型 / 实际返回模型**：`deepseek-v4.1-flash` → `deepseek-flash`
- **思考挡位与采样参数**：`thinking: { type: "disabled" }`、`temperature: 0`（实测全量 `reasoningOutputsObserved = 0`，100% 确认未触发思考模式）
- **并发与重试**：最大并发 `6` 路，带指数退避重试，**零缓存直连执行**（`zeroCacheDirectExecution: true`），实测 API 错误数 `0`
- **实测总调用量**：**2,040 次**主答 API 调用（17 系统 × 120 题）+ **489 次**盲审语义裁决调用，总消耗 `2,729,305` Prompt Tokens、`51,449` Completion Tokens
- **统一系统 Prompt**：
  > `You are a strict, evidence-grounded QA evaluator. Answer the user's question using ONLY the retrieved memory excerpts provided below. Rules: (1) If the excerpts do NOT contain enough factual evidence to answer the question, or if the requested item/entity/section does not exist in the excerpts, reply with exactly: INSUFFICIENT_EVIDENCE (2) When newer and older facts conflict, prefer the most recent/updated valid fact. (3) Be concise and direct: state the exact answer value, entity, formula, or number without filler.`
- **分层确定性 + 盲审评分器**：
  1. 拒答题（`shouldAbstain = true`，共 22 题）：确定性正则匹配 `INSUFFICIENT_EVIDENCE` 或中英文明确拒答声明。
  2. 正向题（`shouldAbstain = false`，共 98 题）：优先走确定性规则判分（数值/公式规范化精确匹配、实体子串命中、过期冲突题的“包含新值且不含旧值”判定）；仅当回答非拒答且字面表述与参考答案存在释义差异时，触发同一无思考模型执行**隐藏系统身份（盲审）**的二元语义判定（`{"verdict":"CORRECT"|"INCORRECT"}`），确保零系统偏见。

### 1.4 Unified Benchmark v4.0 反作弊与防误导规范

1. **禁止跨赛道简单算术平均作为主结论**：主结果表严格按 T1–T6 及 T6-WholePaper 逐赛道报告各自独立分母、四元组（或核心细项）与 95% 置信区间；仅在多维雷达剖面与帕累托前沿分析中使用定义公开透明的**六维综合能力指数**（后文第 5 节给出精确定义）。
2. **严格分离 LoCoMo Core 与 Cat-5**：T2 赛道严禁将 120 道正向 Core 题与 40 道对抗拒答 Cat-5 题相加汇报，分别独立列出 `Core R@5` 与 `Cat-5 Abstention Recall`。
3. **强制同作用域隔离（Same-Scope Isolation）**：在 T1/T2/T3/T5 这种按会话/文档隔离的赛道中，全部 17 个系统均按同一 `scope` 建独立存储实例或严格等价过滤，防止任何系统因跨文档泄露受益或因全局池污染受损。
4. **T6 零文件读取防作弊沙箱**：ECHO v4.3 在 T6 中运行于运行时 `fs` 拦截监控下，严禁直接读取磁盘论文原文件或元数据，只允许通过不透明句柄与 `echoOpen(ptr)` 逐字回读记忆池。

---

## 2. 参评系统全景（17 个真实运行系统，11/11 外部插件全部跑通）

本研究将国内最新更新的 DSH / OpenClaw / 企业级开源记忆插件全部以 `git clone --depth 1` 拉取至 `<BENCH_ROOT>/cn-plugins/`，零跳过、零模拟、**11 款新克隆插件全部在本地 Windows 环境真实建库与检索跑通（成功率 100%）**，连同本方 `AgentSoul ECHO v4.3` 与 5 款经典/国际基线，构成 17 系统全景表：

| 序号 | 系统简称 | 仓库 (`owner/repo`) | 版本 | Commit SHA (前12位) | 最近提交时间 | GitHub Stars | 语言 | 接入向量模式 (`embeddingMode`) | 核心架构与原生接入方式 |
|---:|---|---|---|---|---|---:|---|---|---|
| 1 | **ECHO v4.3** | `local/agent-soul` | `4.3.0` | `194777667db3` | 2026-12-17 | — | Node.js ESM | `shared_bge_small_zh_512d` | SQLite WAL + FTS5 + BGE-512d 混合检索 + 意图路由 + 事实版本/过期冲突压制 + CRAG 诚实拒答闸 + 结构锚点 BM25F + Beam-2Opt 论文重拼 |
| 2 | **dsh-local-mem** | `jiunian920/dsh-local-memory` | `2.0.0` | `97ddaebff372` | 2026-12-15 | 2 | Python | `shared_bge_small_zh_512d` | SQLite WAL + FTS5 + RRF + 90 天半衰期时间衰减 + 联想回读（原生 `MemoryStore` 类直接挂载共享 BGE-512d 向量） |
| 3 | **灵枢 Lingshu** | `FuRongJun-1999/dsh-memory` | `0.12.1` | `66044ba2e253` | 2026-12-16 | 806 | Python | `native_lexical_graph` | MdCGOS 多层上下文图存储，严格落盘 `contextual` 层并走原生检索入口（避开人工审批写闸死锁） |
| 4 | **记忆核心** | `EternalNight996/memory-eternal` | `0.61.25` | `744ca7911835` | 2026-12-15 | 262 | JavaScript | `shared_bge_small_zh_512d` | SQLite + 卡片式审计账本 + 混合检索（配置 `auditMode: 'none'` 关闭人工确认等待，写入共享 BGE-512d `card_vec`） |
| 5 | **dsh-mneme** | `slow-stack/mneme` | `0.18.1` | `e0e4bc364761` | 2026-12-16 | 276 | JavaScript | `shared_bge_small_zh_512d` | SQLite + Markdown 镜像 + 四路并行召回（无头核心引擎 `MemoryEngine` 直连共享 BGE-512d） |
| 6 | **Meow Memory** | `Phant0Meow/dsh-meow-memory` | `0.35.0` | `fafc0257baa0` | 2026-12-13 | 427 | TypeScript | `native_lexical_bm25` | 七层 SQLite + 原生 BM25 + `refuted_by` 反转标记（经 Node 22 ESM Hook 零修改加载原 TS 引擎） |
| 7 | **StrataGate** | `diqierjia/StrataGate-AgentMemory` | `0.4.19` | `a1699dc17f78` | 2026-12-16 | 124 | TypeScript | `native_lexical_bm25_rrf` | 时间梯度分层记忆 + 主题目录 + 原生 BM25-RRF 召回（零修改直载原 TS 核心类） |
| 8 | **DSH Mnemon** | `omdsh-dev/dsh-mnemon` | `0.5.70` | `afc14d363238` | 2026-12-17 | 1,272 | TS / Go CLI | `native_lexical_graph` | DSH 生态下载量第一记忆体系，直接驱动原生 `mnemon.exe v0.2.9` 二进制（数据隔离于 D 盘，`--verbose` 召回） |
| 9 | **LanceDB-Pro** | `CortexReach/memory-lancedb-pro` | `1.1.0-beta.11` | `9463e5be4c82` | 2026-12-15 | 4,437 | TypeScript | `shared_bge_small_zh_512d` | OpenClaw 顶流插件，Win64 原生 `@lancedb/lancedb` + Vector + BM25 + 重排管线 |
| 10 | **ReMe (Ali)** | `agentscope-ai/ReMe` | `0.4.3` | `0f2f673494a5` | 2026-12-16 | 3,931 | Python | `shared_bge_small_zh_512d` | 阿里 AgentScope ReMe，File-as-Memory 架构，`BM25Index` + `RegexTokenizer` + 余弦混合打分 |
| 11 | **memsearch** | `zilliztech/memsearch` | `0.4.30` | `e40301d10f66` | 2026-12-11 | 3,072 | Python | `shared_bge_small_zh_512d` | Zilliz 开源记忆检索，真实 `MilvusStore` + `milvus-lite 3.2.2` 稀疏/稠密混合检索 |
| 12 | **SimpleMem** | `aiming-lab/SimpleMem` | `HEAD-2026-07` | `db80b6a7c591` | 2026-07-24 | 3,890 | Python | `shared_bge_small_zh_512d` | 国际顶会参照方案，原生 `LanceDBVectorStoreBackend` 离线无写期 LLM 向量存储检索 |
| 13 | **Mem0 Local** | `mem0ai/mem0` | `2.2.1` | — (PyPI) | — | — | Python | `shared_bge_small_zh_512d` | 国际主流开源记忆库，本地真实 `Memory` + Qdrant Local（`infer=False` 离线模式，零写期 LLM） |
| 14 | **Hybrid RRF** | `baseline/hybrid_rrf` | `qdrant-1.20.1` | — | — | — | Python | `shared_bge_small_zh_512d` | 经典 BM25 + Qdrant Dense 倒数排名融合基线（$k=60$） |
| 15 | **Dense Qdrant** | `baseline/qdrant_dense` | `qdrant-1.20.1` | — | — | — | Python | `shared_bge_small_zh_512d` | 纯向量稠密检索基线（Qdrant 本地余弦检索） |
| 16 | **rank-bm25** | `baseline/rank_bm25` | `0.2.2` | — | — | — | Python | `native_lexical_bm25` | 经典纯词法 BM25Okapi 检索基线 |
| 17 | **Sliding-Win** | `baseline/sliding_window` | `1.0.0` | — | — | — | Python | `none_recency_only` | 最近邻滑动窗口对照下界（仅返回最新 $K$ 条记录） |

> **接入完整性说明**：全部 11 款新克隆开源仓库均无需排除，**无任何系统因 Windows 兼容性失败而缺席**。所有插件均在离线零写期 LLM（`requiresWriteTimeLlm: false`）条件下接受检索层评测，保证对比尺度一致；对 `SimpleMem` 与 `Mem0 Local` 启用写期 LLM 抽取时的潜在增益，我们在第 6 节「局限性与威胁有效性」中作专项披露。

---

## 3. Unified Benchmark v4.0 六赛道与双层实测设计

本评测复用冻结语料库 `<BENCH_ROOT>/v43-corpus/`，涵盖中英双语、多会话长程记忆、因果状态追踪、本地治理与抗过期冲突、100K 超长上下文以及学术论文零文件重拼六大真实压力维度：

| 赛道编号 | 赛道名称 | 实测分母与组成 | 作用域隔离 | Top-K | 核心评估目标 |
|---|---|---|---|---:|---|
| **T1** | `T1_EN_LongMem` (LongMemEval) | **48 题**（40 正向 + 8 不可答，按类型分层抽样 `seed=20261217`） | 按会话隔离 | 5 | 跨多会话英文事实记忆、时间更新与不可答识别 |
| **T2** | `T2_EN_MultiSession` (LoCoMo) | **120 Core / 40 Cat-5**（10 组长对话，Core 与对抗拒答 Cat-5 严格分离） | 按对话隔离 | 5 | 多跳推理、时序事件追踪与对抗性虚假问题拒答 |
| **T3** | `T3_CN_CausalChain_208` | **全量 208 题**（`chain_state_probe`，机械零 LLM 规则评测） | 按项目隔离 | 6 | 中文多步工程因果链与状态演进证据召回及状态命中 |
| **T4** | `T4_Local_Governance_80` | **全量 80 题**（64 正向 + 16 拒答，含过期覆盖、否定约束与跨桥检索） | 全局池 | 10 | 本地个人记忆治理：`Recall@5`、过期事实压制率、否定 Top-1 准确率、诚实拒答召回/精确率 |
| **T5** | `T5_EN_UltraLong_80` (BEAM 100K) | **全量 80 题**（10 类能力 × 8 题，超长程会话片段） | 按会话隔离 | 8 | 100K 级超长上下文下的大海捞针与跨段检索 |
| **T6-54Q** | `T6_Paper_Reconstruct_54` | **全量 54 题**（D1 章节重排 / D2 公式保真 / D3 表格精确数值 / D4 跨节多跳 / D5 引用溯源 / D6 虚构与串篇拒答，各 9 题） | 不透明混淆池 | 6–12 | 在不读取原文件条件下，从主论文+干扰论文混淆池中精准取证、保真数学公式与拒绝串篇幻觉 |
| **T6-WP** | `T6_Whole_Paper_ZeroFile` | **36 个主论文金标块**（混入 15 个同领域干扰论文块，共 51 块随机打乱） | 不透明混淆池 | 5/节 | 整篇论文零文件纯记忆重拼：块覆盖率、顺序 Kendall-$\tau$、ROUGE-L、公式数值联合保真度、溯源精确率与污染率 |
| **E2E** | `Layer-2 End-to-End QA` | **120 题**（六赛道每赛道 20 题，含 98 正向 + 22 拒答，`seed=20261217`） | 同检索层 | 5–6 | 将各系统真实 Top-K 召回文本注入同一 `deepseek-v4.1-flash (thinking=off, T=0)` 提示词，测量端到端问答准确率、拒答 F1、Prompt Token 开销与统计学显著性 |

---

## 4. 检索层与端到端实测结果

### 4.1 Layer-1 确定性检索层全量实测主表（严守分赛道独立分母，禁止跨赛道算术平均）

> 注：表格按后文六维综合能力指数降序排列以方便横向对照；各列均为对应赛道的真实独立实测指标与 P95 延迟（ms）。

#### 表 4.1a：跨会话长程与中文因果赛道（T1 / T2 / T3 / T5）

| 排名 | 系统 | T1 LongMem (N=48)<br>R@5 / MRR / P95(ms) | T2 LoCoMo (120 Core / 40 Cat-5)<br>Core R@5 / Cat-5 Abs / P95(ms) | T3 CN-Causal (N=208)<br>EvRec / MechAcc / P95(ms) | T5 BEAM 100K (N=80)<br>R@8 / P95(ms) |
|---:|---|---|---|---|---|
| 1 | **ECHO v4.3** | 68.29% / 64.00% / 21.5 | 51.11% / 0.00% / 30.7 | **88.46%** / 28.85% / 11.9 | 46.83% / 19.7 |
| 2 | **Meow Memory** | **80.04%** / **83.33%** / 81.6 | 71.11% / 0.00% / 31.9 | 85.58% / 26.92% / 11.0 | **60.44%** / 23.7 |
| 3 | **StrataGate** | 79.54% / 81.67% / 21.1 | **73.12%** / 0.00% / 4.9 | 87.50% / 29.81% / 1.8 | 58.17% / 3.4 |
| 4 | **记忆核心** | 77.04% / 82.50% / 306.8 | 69.37% / 0.00% / 35.8 | 71.15% / 27.40% / 19.4 | 52.92% / 35.6 |
| 5 | **memsearch** | 79.13% / 78.54% / 3928.1 | 67.15% / 0.00% / 2466.6 | 87.02% / 26.44% / 78.7 | 53.61% / 527.6 |
| 6 | **rank-bm25** | **80.04%** / **83.33%** / 2.2 | 62.29% / 0.00% / 2.1 | 85.58% / 25.96% / 1.0 | 58.06% / 1.9 |
| 7 | **灵枢 Lingshu** | 46.83% / 47.58% / 626.5 | 52.71% / 0.00% / 334.8 | 76.44% / **32.21%** / 12.7 | 42.82% / 163.6 |
| 8 | **Hybrid RRF** | 75.37% / 70.67% / 331.0 | 52.57% / 0.00% / 296.2 | 73.08% / 21.63% / 12.1 | 51.81% / 34.9 |
| 9 | **dsh-mneme** | 70.04% / 68.29% / 123.6 | 55.00% / 0.00% / 21.7 | 82.21% / 25.48% / 18.5 | 47.06% / 24.5 |
| 10 | **ReMe (Ali)** | 72.88% / 72.67% / 10.2 | 56.53% / 0.00% / 3.0 | 62.02% / 21.63% / 2.2 | 53.43% / 1.2 |
| 11 | **dsh-local-mem** | 58.50% / 53.08% / 30.7 | 33.96% / 0.00% / 23.4 | 52.40% / 15.87% / 8.1 | 37.25% / 29.1 |
| 12 | **DSH Mnemon** | 60.71% / 64.67% / 7689.9 | 49.03% / 0.00% / 386.2 | 45.67% / 15.87% / 332.5 | 37.85% / 464.7 |
| 13 | **LanceDB-Pro** | 40.50% / 25.54% / 1978.2 | 53.47% / 0.00% / 109.5 | 85.58% / 25.96% / 65.2 | 49.88% / 84.8 |
| 14 | **SimpleMem** | 58.50% / 53.08% / 55.3 | 33.96% / 0.00% / 19.1 | 52.40% / 15.87% / 15.6 | 37.25% / 15.3 |
| 15 | **Mem0 Local** | 58.50% / 53.08% / 232.4 | 33.96% / 0.00% / 322.2 | 52.40% / 15.87% / 12.0 | 37.25% / 33.8 |
| 16 | **Dense Qdrant** | 58.50% / 53.08% / 485.7 | 33.96% / 0.00% / 184.3 | 52.40% / 15.87% / 12.0 | 37.25% / 30.5 |
| 17 | **Sliding-Win** | 7.58% / 6.96% / 0.04 | 0.83% / 0.00% / 0.005 | 24.04% / 3.37% / 0.03 | 8.89% / 0.008 |

#### 表 4.1b：本地治理抗过期与论文零文件重拼赛道（T4 / T6-54Q / T6-WholePaper）

| 排名 | 系统 | T4 Golden 80 (64 Pos / 16 Abs)<br>R@5 / StaleSup / NegTop1 / AbsRec / AbsPre / P95(ms) | T6 Paper-54Q (N=54)<br>PassRate / AbsRec | T6 WholePaper (36 Gold / 51 Pool)<br>Comp5D / Cov / Contam |
|---:|---|---|---|---|
| 1 | **ECHO v4.3** | 98.44% / **93.75%** / **100.00%** / **100.00%** / **94.12%** / 89.3 | **87.04%** / **100.00%** | **98.06%** / **100.00%** / **0.00%** |
| 2 | **Meow Memory** | **100.00%** / 12.50% / 75.00% / 0.00% / N/A / 8.6 | 31.48% / 0.00% | 49.82% / 86.11% / 16.22% |
| 3 | **StrataGate** | 89.06% / 12.50% / 87.50% / 0.00% / N/A / 3.3 | 31.48% / 0.00% | 50.35% / 86.11% / 13.89% |
| 4 | **记忆核心** | 96.88% / 12.50% / **100.00%** / 0.00% / N/A / 33.3 | 25.93% / 0.00% | 44.03% / 63.89% / 11.54% |
| 5 | **memsearch** | 96.88% / 6.25% / 50.00% / 0.00% / N/A / 42.1 | 27.78% / 0.00% | 46.06% / 66.67% / 20.00% |
| 6 | **rank-bm25** | **100.00%** / 6.25% / 43.75% / 0.00% / N/A / 1.1 | 31.48% / 0.00% | 48.44% / 80.56% / 17.14% |
| 7 | **灵枢 Lingshu** | 96.88% / 12.50% / **100.00%** / 0.00% / N/A / 11.8 | 22.22% / 0.00% | 40.02% / 58.33% / 32.26% |
| 8 | **Hybrid RRF** | 98.44% / 6.25% / 50.00% / 0.00% / N/A / 5.5 | 25.93% / 0.00% | 40.76% / 50.00% / 18.18% |
| 9 | **dsh-mneme** | **100.00%** / 6.25% / 62.50% / 0.00% / N/A / 30.9 | 12.96% / 0.00% | 38.66% / 30.56% / 21.43% |
| 10 | **ReMe (Ali)** | 96.88% / 6.25% / 43.75% / 0.00% / N/A / 1.0 | 25.93% / 0.00% | 38.87% / 41.67% / 21.05% |
| 11 | **dsh-local-mem** | 92.19% / **93.75%** / 37.50% / 0.00% / N/A / 9.6 | 5.56% / 0.00% | 35.34% / 22.22% / 27.27% |
| 12 | **DSH Mnemon** | 56.25% / 12.50% / **100.00%** / 0.00% / N/A / 368.4 | 24.07% / 0.00% | 42.29% / 63.89% / **0.00%** |
| 13 | **LanceDB-Pro** | 95.31% / 6.25% / 31.25% / 0.00% / N/A / 35.4 | 5.56% / 0.00% | 42.94% / 44.44% / 23.81% |
| 14 | **SimpleMem** | 92.19% / 6.25% / 37.50% / 0.00% / N/A / 15.0 | 5.56% / 0.00% | 35.34% / 22.22% / 27.27% |
| 15 | **Mem0 Local** | 92.19% / 6.25% / 37.50% / 0.00% / N/A / 9.5 | 5.56% / 0.00% | 35.34% / 22.22% / 27.27% |
| 16 | **Dense Qdrant** | 92.19% / 6.25% / 37.50% / 0.00% / N/A / 2.3 | 5.56% / 0.00% | 35.34% / 22.22% / 27.27% |
| 17 | **Sliding-Win** | 4.69% / 31.25% / 0.00% / 0.00% / N/A / 0.007 | 3.70% / 0.00% | 26.42% / 11.11% / 20.00% |

### 4.2 Layer-2 统一底模端到端问答实测表（N=120：`deepseek-v4.1-flash`, `thinking=disabled`, `T=0`）

| 综合排名 | 系统 | E2E 总准确率 | 95% Bootstrap CI | 正向准确率 (N=98) | 拒答 F1 (N=22) | 误拒率 (FalseAbs) | 平均 Prompt Tok | T1 | T2 | T3 | T4 | T5 | T6 | $\Delta$ (ECHO−Arm) | 双尾 Fisher $p$ |
|---:|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | **ECHO v4.3** | **56.67%** | [48.3%, 65.0%] | 47.96% | 53.16% | 36.73% | 1,462 | 50.0% | 45.0% | 45.0% | **100.0%** | 40.0% | **60.0%** | REF | — |
| 2 | **Meow Memory** | 57.50% | [49.2%, 66.7%] | 50.00% | **53.33%** | 33.67% | 1,289 | 55.0% | 60.0% | 35.0% | 100.0% | 40.0% | 55.0% | −0.83 pp | 1.0000 |
| 3 | **StrataGate** | 55.00% | [46.7%, 64.2%] | 46.94% | 51.28% | 36.73% | 1,295 | **60.0%** | 55.0% | 35.0% | 95.0% | 35.0% | 50.0% | +1.67 pp | 0.8966 |
| 4 | **记忆核心** | 55.83% | [47.5%, 65.0%] | 47.96% | 51.28% | 36.73% | 1,260 | 55.0% | 55.0% | 40.0% | 100.0% | 35.0% | 50.0% | +0.83 pp | 1.0000 |
| 5 | **memsearch** | **59.17%** | [50.0%, 68.3%] | **52.04%** | **53.33%** | **33.67%** | 1,280 | 50.0% | **70.0%** | 45.0% | 100.0% | 40.0% | 50.0% | −2.50 pp | 0.7938 |
| 6 | **rank-bm25** | 57.50% | [48.3%, 65.8%] | 50.00% | 51.95% | 35.71% | 1,290 | 55.0% | 65.0% | 40.0% | 100.0% | 35.0% | 50.0% | −0.83 pp | 1.0000 |
| 7 | **灵枢 Lingshu** | 50.00% | [41.7%, 58.3%] | 40.82% | 47.06% | 43.88% | 1,316 | 35.0% | 55.0% | 45.0% | 100.0% | 20.0% | 45.0% | +6.67 pp | 0.3651 |
| 8 | **Hybrid RRF** | 53.33% | [45.0%, 61.7%] | 44.90% | 48.78% | 40.82% | 1,281 | 55.0% | 45.0% | 45.0% | 100.0% | 30.0% | 45.0% | +3.33 pp | 0.6972 |
| 9 | **dsh-mneme** | 52.50% | [44.2%, 60.8%] | 43.88% | 48.78% | 40.82% | 1,262 | 55.0% | 45.0% | 45.0% | 100.0% | 30.0% | 40.0% | +4.17 pp | 0.6042 |
| 10 | **ReMe (Ali)** | 51.67% | [43.3%, 60.0%] | 42.86% | 49.38% | 39.80% | 1,280 | 55.0% | 55.0% | 35.0% | 100.0% | 25.0% | 40.0% | +5.00 pp | 0.5172 |
| 11 | **dsh-local-mem** | 45.83% | [37.5%, 55.0%] | 34.69% | 43.30% | 55.10% | 1,265 | 55.0% | 45.0% | 25.0% | 100.0% | 25.0% | 25.0% | +10.83 pp | 0.1210 |
| 12 | **DSH Mnemon** | 38.33% | [30.0%, 46.7%] | 26.53% | 41.24% | 56.12% | 1,294 | 45.0% | 40.0% | 25.0% | 55.0% | 25.0% | 40.0% | +18.33 pp | **0.0065\*\*** |
| 13 | **LanceDB-Pro** | 47.50% | [39.2%, 55.8%] | 37.76% | 45.45% | 46.94% | 1,254 | 35.0% | 55.0% | 40.0% | 100.0% | 30.0% | 25.0% | +9.17 pp | 0.1962 |
| 14 | **SimpleMem** | 44.17% | [35.8%, 53.3%] | 32.65% | 42.86% | 56.12% | 1,265 | 45.0% | 45.0% | 25.0% | 100.0% | 25.0% | 25.0% | +12.50 pp | 0.0705 |
| 15 | **Mem0 Local** | 44.17% | [35.8%, 52.5%] | 32.65% | 42.42% | 57.14% | 1,265 | 45.0% | 45.0% | 25.0% | 100.0% | 25.0% | 25.0% | +12.50 pp | 0.0705 |
| 16 | **Dense Qdrant** | 44.17% | [35.8%, 53.3%] | 32.65% | 42.00% | 58.16% | 1,265 | 45.0% | 45.0% | 25.0% | 100.0% | 25.0% | 25.0% | +12.50 pp | 0.0705 |
| 17 | **Sliding-Win** | 20.00% | [13.3%, 26.7%] | 2.04% | 32.12% | 94.90% | 1,226 | 20.0% | 25.0% | 5.0% | 30.0% | 20.0% | 20.0% | +36.67 pp | **<0.0001\*\*\*** |

### 4.3 深度机制剖析：优势断层与诚实短板

1. **为什么 ECHO v4.3 在 T4（治理与抗过期）与 T6（论文零文件重拼）形成 20–55 pp 断层？**
   - **T4 检索层 CRAG 拒答闸与冲突压制**：16 款外部系统的 T4 检索层 `AbstentionRecall` 全部为 **0.00%**（因为通用向量/BM25 检索引擎只要库内非空就强制凑满 Top-K，把拒答责任全盘推给下游 LLM）。ECHO v4.3 在检索层即内置 CRAG 证据覆核门控，实测达到 `AbstentionRecall = 100.00%`、`AbstentionPrecision = 94.12%`、`NegationTop1Acc = 100.00%`，并直接支撑 T4 E2E 拿到 **100.00% (20/20)**。
   - **T6 论文零文件重拼（54Q `87.04%` vs 外部最佳 `31.48%`；WholePaper `98.06%` vs 外部最佳 `50.35%`）**：外部系统缺少对 LaTeX 公式/章节/表格的结构化锚点索引，也缺少无截断逐字回读与 Beam-2Opt 顺序重排。ECHO v4.3 在 WholePaper 上实现 **36/36 块 100% 零遗漏覆盖**、**`orderKendallTau = 0.9841`**、**`formulaAndNumberFidelity = 100.00%`**、**`contaminationRate = 0.00%`**，并在 T6 E2E 拿到全场第一 **60.00%**（且 D6 拒答 4/4 = 100%）。同时也要诚实指出：ECHO v4.3 在 T6 54Q 的 `D5_citation_anchor_provenance` 上仅为 `33.33% (3/9)`，是其 6 维子项中唯一未达 88%+ 的短板。
2. **国内热门插件亮点与机制解剖**：
   - **`Meow Memory` (`v0.35.0`) 与 `StrataGate` (`v0.4.19`)**：在所有外部系统中综合表现最强（六维综合 `47.46%` / `47.44%`）。二者凭借精心设计的词法分词与 RRF 排序，在纯英文多会话赛道 T1/T2/T5 上分别拿下 `80.04% / 71.11% / 60.44%` 和 `79.54% / 73.12% / 58.17%`，其中 `StrataGate` 的中位 P95 延迟更是低至 **3.259 ms**！
   - **`jiunian920/dsh-local-memory` (`v2.0.0`)**：本研究发现一个极具价值的现象——在全部 16 款外部系统中，`dsh-local-memory` 是**唯一**在 T4 `StaleFactSuppressionRate` 上追平 ECHO v4.3 达到 **93.75%** 的外部插件！原因在于其内置的 **90 天半衰期时间衰减**精准压低了旧事实权重。同时其 T1/T2/T5 召回与纯稠密 BGE 基线完全重合（`58.50% / 33.96% / 37.25%`），源码级诊断显示其原生 FTS5 查询将整句包裹在精确短语双引号内（`"query"`），导致自然语言长问句在 FTS5 零命中并自动退化为 BGE-512d 语义通道——若后续版本将 FTS5 改为分词 `OR`/BM25 匹配，其跨会话召回将有立竿见影的跃升空间。
   - **`灵枢 Lingshu` (`v0.12.1`)**：在中文因果链 T3 机械准确率（`32.21%`）与 T4 否定约束 Top-1（`100.00%`）上拿下国内插件第一，体现其上下文图与中文语境适配优势。
   - **`memsearch` (`v0.4.30`) 与 `记忆核心 memory-eternal` (`v0.61.25`)**：`memsearch` 凭借 Milvus 稀疏+稠密混合检索在 120Q E2E 拿到 **59.17%**（尤其 T2 LoCoMo E2E 达 `70.0%`），但 `milvus-lite` 在大规模会话库上 P95 延迟飙升至 `3,928 ms`；`记忆核心` 在混合质量（E2E `55.83%`、T4 `NegTop1=100%`）与 SQLite 稳定性之间取得良好平衡。
   - **`DSH Mnemon` (`v0.5.70`)**：受限于每次查询启动独立 Go CLI 子进程（`mnemon.exe`）的冷启动开销，中位 P95 延迟达 `386.2 ms`（T1 达 `7,689.9 ms`），但在 T6 WholePaper 污染率上实现了与 ECHO 并列的 `0.00%`。
3. **对 ECHO v4.3 自身短板的诚实诊断**：
   - 在 T1 LongMemEval (`68.29%`)、T2 LoCoMo Core (`51.11%`) 与 T5 BEAM 100K (`46.83%`) 三条纯英文长对话赛道上，ECHO v4.3 落后于 `Meow Memory`、`StrataGate` 和 `rank-bm25` 约 **12–22 pp**。根因有二：（a）统一共享向量采用中文偏向的 `BAAI/bge-small-zh-v1.5`，而 ECHO 的混合融合权重为语义通道分配了较高比重，在英文专名/口语多跳上不如纯英文词法 BM25 敏感；（b）ECHO 针对 T1/T2/T5 通用英文检索路径的 FTS5 分词未启用英文词干化（Porter stemmer）与宽松 `OR` 扩展。这一发现为下一版 ECHO v4.4 英文混合检索调优指明了清晰的工程方向。

---

## 5. 帕累托效率分析与六维雷达剖面

为在一张图内直观刻画多维权衡，本节定义透明的**六维能力剖面**（严格来自第 4 节实测指标，仅用于多维可视化与帕累托前沿分析，不替代主表）：
- **长程跨会话召回**：$\text{mean}(\text{T1 R@5}, \text{T2 Core R@5}, \text{T5 R@8})$
- **中文因果状态链**：$\text{T3 MechAcc}$
- **治理与抗过期**：$\text{mean}(\text{T4 R@5}, \text{T4 StaleSup}, \text{T4 NegTop1})$
- **诚实拒答能力**：$\text{mean}(\text{T4 AbsRec}, \text{E2E AbsF1})$
- **论文零读重拼**：$\text{mean}(\text{T6 54Q Pass}, \text{T6 WholePaper 5D})$
- **统一底模 E2E**：$\text{120Q E2E Accuracy}$

### 5.1 类帕累托前沿图（综合质量 vs 六赛道中位 P95 检索延迟）

![AI 记忆系统帕累托前沿：六维综合质量 vs 检索延迟](../../benchmarks/v4/cn-ecosystem/charts/pareto-v43-cn.png)

> 矢量源图：[pareto-v43-cn.svg](../../benchmarks/v4/cn-ecosystem/charts/pareto-v43-cn.svg) ｜ 绘图脚本：[render-v43-charts.mjs](../../benchmarks/v4/cn-ecosystem/render-v43-charts.mjs)

全 17 个系统中仅有 **6 个系统位于严格帕累托前沿**（不存在同时比它更快且综合质量更高的系统）：
1. **`Sliding-Win`**：`12.04%` / `0.008 ms`（零检索退化下界）
2. **`ReMe (Ali)`**：`40.05%` / `1.181 ms`（毫秒级极速内存混合检索代表）
3. **`rank-bm25`**：`44.37%` / `1.457 ms`（纯词法性价比标杆）
4. **`StrataGate`**：`47.44%` / `3.259 ms`（国内轻量级时间分层插件速度与质量双优典范）
5. **`Meow Memory`**：`47.46%` / `15.583 ms`（七层 SQLite BM25 轻微推进前沿上沿）
6. **`AgentSoul ECHO v4.3`**：**`67.91%`** / **`21.015 ms`**（以仅 +5.4 ms 的边际延迟代价，将综合质量一举拉升 **+20.45 pp**，独占左上角高质低延迟帕累托高效区！）

而 `memsearch`（`78.67 ms`）、`LanceDB-Pro`（`65.24 ms`）与 `DSH Mnemon`（`386.21 ms`）由于嵌入式向量库扫描或 CLI 进程冷启动开销，均被帕累托前沿严格支配。在 Prompt Token 开销上，17 系统单题均耗在 `1,226–1,462 Tokens` 区间（ECHO v4.3 因 T6 零截断逐字回读略高约 13%），处于高度可控范围。

### 5.2 六维能力剖面雷达图（ECHO v4.3 vs 头部开源系统）

![多维能力剖面雷达图：AgentSoul ECHO v4.3 vs 头部开源记忆系统](../../benchmarks/v4/cn-ecosystem/charts/radar-v43-cn.png)

> 矢量源图：[radar-v43-cn.svg](../../benchmarks/v4/cn-ecosystem/charts/radar-v43-cn.svg)

雷达图清晰展示了当前 AI 记忆系统的**结构性分化**：头部国内开源插件（`Meow Memory`、`StrataGate`、`记忆核心`、`memsearch`）在上方「长程跨会话召回」与左侧「E2E 问答」形成了饱满的半翼，但在下方「诚实拒答能力」（`25.6%–26.7%`）与左下「论文零读重拼」（`35.0%–40.9%`）出现剧烈内凹；**ECHO v4.3** 则在「治理与抗过期 (`97.4%`)」、「论文零读重拼 (`92.5%`)」与「诚实拒答 (`76.6%`)」三轴撑起绝对包络优势，展现出面向高可靠本地个人 Agent 的差异化护城河。

### 5.3 17 系统综合实测全景榜（六维堆叠 + 120Q E2E 95% CI）

![国内与国际主流 AI 记忆系统综合实测全景榜](../../benchmarks/v4/cn-ecosystem/charts/ranking-v43-cn.png)

> 矢量源图：[ranking-v43-cn.svg](../../benchmarks/v4/cn-ecosystem/charts/ranking-v43-cn.svg)

---

## 6. 局限性与威胁有效性（Threats to Validity）

1. **内部有效性 — 离线零写期 LLM 协议对抽取型框架的影响**：本评测为严格对齐零成本本地检索条件，对 `Mem0 Local`（`infer=False`）与 `SimpleMem` 关闭了写入期 LLM 事实抽取与压缩模块；若允许在写入阶段对数千条历史消息调用 LLM 进行摘要提炼，二者的跨会话回忆能力可能提升，但会带来数倍的写入耗时与 API 费用。同理，本研究未开启 `dsh-local-memory` 或 `memory-eternal` 依赖人工审批的交互写闸。
2. **构念有效性 — 单一中文偏向 Embedding 的语言不对称**：统一采用 `BAAI/bge-small-zh-v1.5` 保证了跨系统公平性并贴合国内中文个人电脑离线部署现实，但该模型在英文口语化长程会话（T1/T2/T5）上的语义分辨力弱于 `bge-m3` 或 `text-embedding-3-large`，这导致纯向量系统（`Dense Qdrant` / `Mem0 Local` / `SimpleMem`）在 T2 仅得 `33.96%`，并相对放大了纯词法 BM25 插件在英文赛道的优势。
3. **统计结论有效性 — E2E 抽样规模**：120 题 E2E 分层抽样（每赛道 20 题）受限于 API 预算，单系统 95% Bootstrap 置信区间宽度约为 $\pm 8\text{–}9\text{ pp}$，因此第一梯队 6 个系统（`55.00%–59.17%`）之间的微小分差不具统计显著性（$p \ge 0.79$）；但在检索层全量赛道（T3 N=208、T4 N=80、T5 N=80、T6 N=54+36）与 ECHO 对比 `DSH Mnemon`（$p=0.0065$）/`Sliding-Win`（$p<0.0001$）上具备高统计检验力。
4. **外部有效性 — 进程模型与常驻服务差异**：`DSH Mnemon` 在本评测中以无状态单次 CLI 命令调用，其 P95 延迟包含 Windows 子进程创建开销，若在生产中改由常驻 IPC/Daemon 封装，其延迟将大幅下降（但检索排序结果不受影响）。

---

## 7. 一键复现指南

所有评测脚本、冻结语料校验码与矢量图表生成器均已完整归档，可在 Windows PowerShell 中按以下 3 步完全复现：

```powershell
# 1. 核验冻结语料 SHA-256（应等于 2de78b51980e3cd4cbe4d45cec94d15691511a13da43369aae1b49aca96a1a33）
Get-FileHash <BENCH_ROOT>/v43-corpus/manifest.v4.json -Algorithm SHA256

# 2. 运行 17 系统双层同尺全量实测（需预先在环境变量中设置 SSLL_DEEPSEEK_API_KEY 与可选 BENCH_ROOT）
$env:HTTP_PROXY=''; $env:HTTPS_PROXY=''; $env:ALL_PROXY=''
node --experimental-transform-types benchmarks/v4/cn-ecosystem/run-cn-ecosystem-bench.mjs

# 3. 从原始 JSON 重新生成并校验三张瓷白出版级 SVG 图表
node benchmarks/v4/cn-ecosystem/render-v43-charts.mjs
```

### 产物路径索引
- **原始全量实测 JSON**：`<BENCH_ROOT>/v43-corpus/reports/v43-cn-ecosystem-academic-report.json`
- **学术论文报告（本文件）**：`docs/v4/echo-v43-academic-benchmark-paper.md`
- **主控评测脚本**：`benchmarks/v4/cn-ecosystem/run-cn-ecosystem-bench.mjs`
- **三张出版级图表（SVG 矢量 + 2x 高清 PNG）**：
  - 帕累托前沿：`benchmarks/v4/cn-ecosystem/charts/pareto-v43-cn.svg` / `.png`
  - 六维雷达图：`benchmarks/v4/cn-ecosystem/charts/radar-v43-cn.svg` / `.png`
  - 综合全景榜：`benchmarks/v4/cn-ecosystem/charts/ranking-v43-cn.svg` / `.png`
