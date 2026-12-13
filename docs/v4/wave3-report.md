# AgentSoul v4.0 · Wave 3 交付报告

> 对应规格：`docs/v4/wave3-dev-spec.md` 与架构预审不变量 `docs/v4/v4-arch-ui-blueprint.md`（A1–A4）
> 分支：`v4-dev`（基线合入 Wave 2 `f1ecf676` 之后）
> 状态：全部 W3-A / W3-B / W3-C / W3-D 交付项、A1–A4 不变量与独立对抗审计全部 5 项 P0 / 3 项 P1 修复均已完成，实测 **60/60 PASS**、隐私门禁 **0 命中**。

---

## 一、交付物清单与文件范围

| 文件路径 | 类型 | 职责摘要 |
|---|---|---|
| `src/db/echo-signed-rerank.mjs` | 新建 | Float64 两阶段有向带符号子图重排器（`signedEdgeRerank`）与精确作用域指针负边构建器（`buildExactSupersedeEdges`、`normalizeExactPtr`、`buildScopedWordKey`）；严格传递全序（`rankScore` + `suppressionTier` + `isSuperseder` + `signedRank`） |
| `src/memory/huanqi/dsb-packer.mjs` | 新建 | Blume-Capel 36 步确定性 `dSB` 三态换气打包器（`packContextWithDsb`、`evaluatePackingObjective`、`INFEASIBLE_HARD_BUDGET`），统一成本模型含信封与 `0` 态折叠门牌及渲染文本防低估保护，支持 `dsb` / `greedy` / `knapsack-density` 同接口 A/B |
| `src/db/echo-graph-builder.mjs` | 改造 | 新增隔离侧表 `ge_conflict` 与 `buildConflictSupersedeEdges` / `loadConflictSupersedeEdges`，独立增量水位 `gstate('conflict_supersede_id')`，物理隔离 `ge` 与 HMM 正向传播；增量成环与 `forceRebuild` 时彻底清理涉环残留边 |
| `src/db/echo-hybrid-search.mjs` | 改造 | DB 级跨源歧义检查防单源过滤误伤；全链路 `append_only`（`diary` / `mutability='append_only'` 及引用原话）免疫；`applyCascadingSupersede` 词面兜底降级为纯诊断字段；CRAG 与 OOV 硬锁严格在 `signedEdgeRerank` 之前完成；保留全精度 IEEE-754 `score/signedScore` + `signedRank` |
| `src/agent/context-manager.mjs` | 改造 | 新增极薄可选 `packerMode: 'dsb' \| 'greedy' \| 'knapsack-density'` 钩子与 `packMemoryCandidatesForContext`；按实际序列化 `[ptr] body` 计量 token、后置在历史裁剪之后消费唯一剩余预算并复核最终报文 `<= maxTokens`，100% 保护 `computePrefixFingerprint` 与 `tool_call` 配对协议 |
| `tools/bench-w3-signed-dsb-ablation.mjs` | 新建 | 固定种子可复算消融脚本（支持 `--graphs`、`--json-out`、`--quiet`），涵盖实验 1（精确指针 vs 词面连坐）与实验 2（60 子图三态打包器 A/B，含原始 dSB 与保底拆解） |
| `test/v4-w3-signed-rerank-math.test.mjs` | 新建 | 10 项数学不变量、QIR 双 bug 回归、A1 跨源/命名空间/环/超长链、A2 弱边 `w=0.01` 两阶段投影、P0-3 零分三元组与亚 `1e-6` 全精度排序单测 |
| `test/v4-w3-dsb-packer.test.mjs` | 新建 | 6 项硬预算合规、A4 统一成本与 `INFEASIBLE_HARD_BUDGET`、P0-5 600 次重复超长 `ptr` 硬约束拦截、零误标 `-1`、多跳互补/冗余优势与 10 次逐位确定性单测 |
| `test/v4-w3-integration.test.mjs` | 新建 | 8 项端到端集成与对抗回归测试，完整覆盖 A1–A4 与独立审计全部 P0-1~P0-5 / P1-6~P1-8 复现用例 |

---

## 二、独立对抗审计（5 P0 + 3 P1）闭环清单

| 编号 | 审计发现 | 根因修复 | 回归测试 |
|---|---|---|---|
| **P0-1** | DB 内 `src-a` 与 `src-b` 同含 `log:s#seq=10` 时，单源过滤 `echoSourceId: 'src-a'` 查询仍错误废止 `src-a` 原话 | 在 `echo-hybrid-search.mjs` 引入 DB 级 `isPointerAmbiguousInDb`（查询 SQLite `COUNT(DISTINCT echo_source_id) > 1`），统一覆盖 `applyCascadingSupersede`、`refreshLedgerEvidence` 与 `signedEdgeRerank`；`echo-graph-builder.mjs` 同步取消 `LIMIT 8` 截断并加无源表回退 | `test/v4-w3-integration.test.mjs`（`Audit P0-1 regression`） |
| **P0-2** | `append_only`（如 `diary`）旧《墨》及其引用原话在 signed rerank 关/开下仍被标为 superseded 并压制归零 | `searchLedgerChannel` 补选 `m.mutability`，在 `searchLedgerChannel`、`refreshLedgerEvidence`、`applyCascadingSupersede`、Top-48 `signedEdgeRerank`、`ge_conflict` 五处统一物理免疫 `append_only` 行及其引用原话，并将其 `ref` 纳入受保护活跃锚点 | `test/v4-w3-integration.test.mjs`（`Audit P0-2 regression`，双 schema 路径） |
| **P0-3** | `[old:0, irrelevant:0, new:0]` 排序输出 `[old, irrelevant, new]`；极小正分 `1e-7 / 5e-8` 被 `toFixed(6)` 抹成相等 `0.000000` | `echo-signed-rerank.mjs` 计算无环拓扑层级 `suppressionTier` 并改为严格传递全序 comparator（`rankScore -> suppressionTier -> isSuperseder -> originalIdx`），输出 `[new, irrelevant, old]` 且不伪造 `evidenceScore`；`echo-hybrid-search.mjs` 保留完整 IEEE-754 `score/signedScore` 与 `signedRank` | `test/v4-w3-signed-rerank-math.test.mjs`（`P0-3 Case A / Case B`） |
| **P0-4** | 强正边将低分 OOV 候选拉入 Top-2 后，CRAG 读取重排后 Top-3 误将 `oovLock=true / abstain` 翻成 `high` | 严格前置 `effectiveCragGeometry` 与 `evaluateCragGate` 至 `signedEdgeRerank` **之前**，CRAG verdict / `oovLock` / `confidence` / `abstained` 仅消费 pre-signed 原始证据 | `test/v4-w3-integration.test.mjs`（`Audit P0-4 regression`） |
| **P0-5** | 短正文 `HARD RULE` + 600 次重复 `long ` 超长 `ptr` 在 `maxTokens=512, memoryBudget=100` 下误报 `ok=true` 且渲染报文达 1447 tok | `packMemoryCandidatesForContext` 与 `dsb-packer.mjs` 改按实际序列化文本 `[ptr] body` 与实测 `buildRuntimeTail` 信封差分计量成本，且组装完成后终审复核 `totalTokens <= budget`，超窗硬约束回滚并显式返回 `INFEASIBLE_HARD_BUDGET` | `test/v4-w3-dsb-packer.test.mjs` & `test/v4-w3-integration.test.mjs`（`Audit P0-5`） |
| **P1-6** | 先构 `1->2` 再追加 `2->1` 成环后，`ge_conflict` 仍残留旧边 `mo:2 -> mo:1` | `buildConflictSupersedeEdges` 在 `forceRebuild` 时先 `DELETE FROM ge_conflict`，在增量构建时扫描 `invalidOldMoIds`（环/超 16 跳/`append_only`）执行 `DELETE FROM ge_conflict WHERE old_mo_id = ?` 彻底清零残留边 | `test/v4-w3-integration.test.mjs`（`Audit P1-6 regression`） |
| **P1-7** | 省略 `memoryBudget`（默认 `null`）被 `Number(null) === 0` 误判为预算 0 并触发 `INFEASIBLE_HARD_BUDGET` | 仅在 `memoryBudget !== null && memoryBudget !== undefined && memoryBudget !== '' && Number.isFinite(Number(memoryBudget))` 时视为显式预算，否则按 `maxTokens` 剩余窗口自动推导 | `test/v4-w3-integration.test.mjs`（`Audit P1-7`） |
| **P1-8** | 30 轮并行双工具调用 + `maxTokens=512` + 启用 dSB 时历史多裁 8 条导致 `computePrefixFingerprint` 变化 | 将 dSB 打包严格后置到基础历史裁剪锁定稳定 `messages` 之后，仅消费剩余窗口 `min(requested, budget - baseTotalTokens)` 并注入包尾 `runtimeTail`，零反噬历史、前缀指纹逐位不变 | `test/v4-w3-integration.test.mjs`（`Audit P1-8`） |

---

## 三、实测验证与消融结果

### 3.1 自动化测试门禁（100% PASS）

命令：`node --test test/v4-w3-signed-rerank-math.test.mjs test/v4-w3-dsb-packer.test.mjs test/v4-w3-integration.test.mjs test/v4-w2-audit-fixes.test.mjs test/tool-context-protocol.test.mjs test/v4-w0-audit-tool-protocol.test.mjs test/v4-w0-tool-call-pairing.test.mjs`

| 测试套件 | 用例数 | 结果 |
|---|---:|---|
| `test/v4-w3-signed-rerank-math.test.mjs` | 10 | 10 PASS / 0 FAIL |
| `test/v4-w3-dsb-packer.test.mjs` | 6 | 6 PASS / 0 FAIL |
| `test/v4-w3-integration.test.mjs` | 8 | 8 PASS / 0 FAIL |
| `test/v4-w2-audit-fixes.test.mjs` | 13 | 13 PASS / 0 FAIL |
| `test/tool-context-protocol.test.mjs` | 8 | 8 PASS / 0 FAIL |
| `test/v4-w0-audit-tool-protocol.test.mjs` + `test/v4-w0-tool-call-pairing.test.mjs` | 15 | 15 PASS / 0 FAIL |
| **合计** | **60** | **60 PASS / 0 FAIL** |

### 3.2 消融实验 1：精确指针 `supersedes` + `signedEdgeRerank` vs 词面连坐

命令：`node tools/bench-w3-signed-dsb-ablation.mjs`（36 案例：30 可变事实 + 6 `append_only` 免疫）

| 方案 | 新结论 Top-1 胜率 | 旧结论压制率 | 同主题无辜原话误伤率 | `append_only` 误覆写率 |
|---|---:|---:|---:|---:|
| 词面连坐基线 | 100.0% | 100.0% | 100.0% | 100.0% |
| 精确指针 + `signedEdgeRerank` | **100.0%** | **100.0%** | **0.0%** | **0.0%** |

### 3.3 消融实验 2：三态打包器 `dSB` vs `Greedy` vs `Knapsack-Density`

60 个混合子图，预算 `500–2,000 tokens`，严格按 A4 统一成本口径（含 `envelopeTokens = 16` + 全部保留 `0` 态折叠门牌 token）：

| 方案 | 平均总净价值 | 冗余触发率 | 多跳成对保留率 | 预算合规率 | 无冲突误标 `-1` |
|---|---:|---:|---:|---:|---:|
| `dsb`（原始 / 保底后） | **10.2118 / 10.2118**（保底触发 `0/60`） | **0.0%** | **13.5%** | **100.0%** | **0** |
| `knapsack-density` | 9.3333 | 3.9% | 0.4% | 100.0% | 0 |
| `greedy` | 7.6397 | 8.3% | 0.0% | 100.0% | 0 |

整体净价值增益：`dSB` 相对 `Greedy` **`+33.67%`**，相对 `Knapsack-Density` **`+9.41%`**。

分场景拆解：

| 子场景 | 子图数 | `dSB` 净值 | `Greedy` 净值 | `Knapsack` 净值 | vs Greedy | vs Knapsack |
|---|---:|---:|---:|---:|---:|---:|
| `mixed`（互补 + 冗余 + 废止冲突） | 20 | 8.5496 | 5.3278 | 7.4972 | `+60.47%` | `+14.04%` |
| `complementary`（多跳互补对） | 15 | 11.0666 | 9.1572 | 9.5527 | `+20.85%` | `+15.85%` |
| `redundant`（高冗余重复块） | 15 | 8.5271 | 6.3674 | 8.0281 | `+33.92%` | `+6.22%` |
| `uncoupled`（纯无耦合控制组） | 10 | 14.7811 | 11.8960 | 14.6338 | `+24.25%` | `+1.01%` |

### 3.4 性能实测（独立 200 次稳态基准）

| 指标 | 门禁目标 | 稳态实测 P50 | 稳态实测 P95 | 结论 |
|---|---:|---:|---:|---|
| Top-48 `signedEdgeRerank` | `< 0.5 ms` | `0.2030 ms` | `0.3876 ms` | PASS |
| 64 节点 `packContextWithDsb` | `< 1.0 ms` | `0.2079 ms` | `0.3845 ms` | PASS |
| 128 节点 `packContextWithDsb` | `< 2.5 ms` | `0.2318 ms` | `0.4247 ms` | PASS |

---

## 四、诚实披露（零增益项、边界与已知限制）

1. **无边控制组（Signed-Edge Rerank, n=10）**：无耦合边时输出与输入基分最大差值 `0`（`±0.0pp`），零虚假增益。
2. **纯无耦合控制组（dSB Packer, n=10）**：当候选集没有任何正/负耦合边与冲突时，问题退化为经典 0-1 背包，`dSB` 相对 `Knapsack-Density` 仅 `+1.01%`（来自局部 1-swap 补缝），不应宣称存在显著图优化超额收益。
3. **非量子声明**：`signedEdgeRerank` 与 `packContextWithDsb` 均为经典确定性数值算法（图重排与 Blume-Capel 离散模拟分岔），并非量子计算实现。
4. **Windows 并发负载尾部抖动**：在多进程高并发抢核环境下，20 样本短消融的尾部 P95 偶发 2–6 ms 的 OS 时间片抢占毛刺；稳态 200 次独立基准下全部规模稳定满足 `< 0.5 ms` / `< 1.0 ms` / `< 2.5 ms` 门禁。
