# AgentSoul v4.0 · Wave 3 Dev Spec（精确指针 Supersedes 负向边 + 诚实 Signed-Edge Rerank + Blume-Capel dSB 三态换气打包器）

spec_approved: yes (lead / maintainer 授权, 2026-12-12)
branch: v4-dev
round_limit: 3
prerequisite: Wave 2 审计通过并合入 v4-dev

## DS1 目标

补齐 ECHO 在「事实演化冲突压制」与「多约束上下文注入打包」上的两个高价值机制，同时坚持**数学正确性 + 诚实命名 + 严格 A/B 消融**：
1. **精确指针 `supersedes` 负向极性边**：修掉 `applyCascadingSupersede` 靠词面模糊重合连坐同话题多主题原话的误伤问题；仅沿精确门牌指针 / 显式 `mo_ledger_supersede` 链建立极性 `-1` 有向冲突边，并严格遵守《史记 v3.1》契约 4（`append_only` 类经历/感悟物理禁止被覆写）；
2. **诚实 `Signed-Edge Rerank`（修正白皮书 QIR 双负号与对称污染 bug）**：
   - 白皮书原型 `qir_phase_interference_rerank` 存在两个致命数学错误：① 边权 `e.weight < 0` 与节点 `conflict_shift = PI`（`cos(PI) = -1`）负负得正导致被覆写旧节点反而加分；② 将同一个 `interference` 对称加到 `u_idx` 与 `v_idx`，导致新旧节点同向涨跌。
   - Wave 3 实现数学严谨的**有向带符号子图重排器（`signedEdgeRerank`）**：正边（`mo_anchor` / `co_entity` / `semantic_bridge`）按单调时序衰减产生对称协同增益；有向负边（`newNode --supersedes--> oldNode`）**单向压制旧节点、轻微锚定新节点**，绝不双负号、绝不对新节点反向误伤。
3. **Blume-Capel `dSB` 三态上下文打包器（`src/memory/huanqi/dsb-packer.mjs`）**：
   - 将候选记忆子图（$M \le 128$）按三态自旋 $s_i \in \{-1, 0, +1\}$ 分配：`+1` 完整注入、`0` 折叠为无损门牌指针（`v4log:#seq=` / `log:`）、`-1` 输出单行反事实冲突警示（仅允许赋予存在已证实 `supersedes` 或 `notApplicableWhen` 冲突的候选，严禁随机给正常记忆标 `-1`）；
   - 在辛欧拉 dSB 迭代之后增加**确定性硬预算投影**，保证总 token 占用严格 `<= budget`、关键硬红线槽位永不被挤掉；
   - 必须与同预算下的 `Greedy` / `Value-Density Knapsack` 基线跑严格 A/B 消融，并将 A/B 结果如实写入报告（若在某数据集无增益则如实标注 `±0.0pp`）。

## DS2 交付项与硬要求

### W3-A：精确指针 `supersedes` 负向边（`src/db/echo-graph-builder.mjs` + `src/db/echo-hybrid-search.mjs`）

1. 在图谱构建与检索期中引入极性 `-1` 有向边 `conflict_supersede`（`polarity = -1`, `direction = new -> old`）：
   - 来源 1：`mo_ledger_supersede` 显式废止记录（`new_mo_id -> old_mo_id`）及其精确关联原话门牌（`ptr`）；
   - 来源 2：显式带有 `supersedesPtr` / `supersededBy` 结构的精确记录；
   - 严格保护 `mutability === 'append_only'`（如日记感悟/共同经历）不被打上 `conflict_supersede`；
2. 修正 `echo-hybrid-search.mjs` 中 `applyCascadingSupersede` 的连坐误伤：
   - 仅当候选项命中精确门牌指针或显式 `mo_ledger_supersede` 链时才施加完整压旧降权（`×0.25`）并提拔其 `supersededBy` 新锚点；
   - 词面重合但无精确指针/显式废止关系的普通同主题原话**绝不连坐降权**（仅保留诊断字段或温和区分，防止把同一会话里讨论相邻参数的真实原话一起杀掉）。

### W3-B：有向带符号子图重排器（`src/db/echo-signed-rerank.mjs` 新建）

1. 导出纯函数 `signedEdgeRerank(candidates, edges, opts)`：
   - 输入：`candidates`（含 `id, baseScore >= 0, ageHours, isSuperseded, mutability`）与 `edges`（含 `fromIdx, toIdx, kind, polarity: +1 | -1, weight >= 0`）；
   - **单极性源数学公式**（杜绝双负号）：
     - 正向协同边（`polarity === +1`）：时序接近度因子 $\kappa_{uv} = \cos\!\big(\theta_{\text{time}} \cdot |\tanh(t_u/H) - \tanh(t_v/H)|\big) \in [0, 1]$（限定 $\theta_{\text{time}} \in [0, \pi/2]$ 保证非负！），对称增加 $\lambda_+ \cdot w_{uv} \cdot \sqrt{s_u s_v} \cdot \kappa_{uv}$；
     - 有向覆写负边（`polarity === -1`, `fromIdx = new`, `toIdx = old`）：
       - 仅当 `candidates[toIdx].mutability !== 'append_only'` 生效；
       - 对被覆写旧节点 `toIdx` 施加单向压制：$s_{\text{old}} \leftarrow \max(0,\; s_{\text{old}} - \lambda_- \cdot w_{uv} \cdot \sqrt{s_{\text{new}} s_{\text{old}}})$，并标记 `suppressedBy: candidates[fromIdx].id`；
       - 对覆写方新节点 `fromIdx` 施加轻微正向确证（$+\eta \cdot w_{uv} \cdot \sqrt{s_{\text{new}} s_{\text{old}}}$，默认 $\eta = 0.15 \lambda_+$），绝不反向扣新节点分；
   - **硬不变量**：
     - 无边输入时输出与 `baseScore` 完全相等；
     - 存在 `new --(-1)--> old` 且 `baseScore(new) >= baseScore(old) * 0.5` 时，严格保证重排后 `score(new) > score(old)`；
     - Top-48 子图总耗时 `< 0.5 ms`（纯 JS Float32 运算）。
2. 在 `echo-hybrid-search.mjs` 中以特性开关 `opts.enableSignedRerank`（默认 `true`，可关用于 A/B 消融）接入 Top-48 候选重排。

### W3-C：Blume-Capel `dSB` 三态换气打包器（`src/memory/huanqi/dsb-packer.mjs` 新建 + 接入 `context-manager.mjs`）

1. 实现 `packContextWithDsb(candidates, couplings, opts)`：
   - 支持 `mode: 'dsb' | 'greedy'` 同接口 A/B 对比；
   - 候选字段：`{ id, ptr, score, tokenCost, isHardConstraint, isSuperseded, supersededWarning, conflictWithIds }`；
   - 耦合边：`{ uIdx, vIdx, weight }`（`weight > 0` 多跳互补，`weight < 0` 语义冗余或新旧互斥）；
   - `dSB` 求解器（固定确定性初值，禁止 `Math.random`，30–40 步辛欧拉迭代 + 非弹性边界 `[-1, 1]`）输出原始三态，并经**确定性硬约束后处理**：
     1. 强制保留所有 `isHardConstraint === true` 且未超总预算的条目为 `+1`；
     2. 只有真正带冲突/废止证据（`isSuperseded || conflictWithIds?.length > 0`）的节点才允许落入 `-1`（反事实单行警示，tokenCost 按单行警示估算）；无冲突节点若分岔落负则回落到 `0`（无损指针折叠）；
     3. 硬预算投影：若 `+1` 与 `-1` 总 token 超过 `budget`，按单位 token 边际净增益（含耦合贡献）从低到高将非硬约束节点降级为 `0`（无损门牌折叠），严格保证 `usedTokens <= budget`；
     4. 延迟门禁：64 节点 `< 1.0 ms`，128 节点 `< 2.5 ms`。
2. 与 `src/agent/context-manager.mjs` / 换气模块做**极薄可选集成**（默认按配置开关 `packerMode: 'dsb' | 'greedy'`，确保不破坏 Wave 0 修复的 tool_call 协议与前缀缓存稳定性）。

### W3-D：可复算消融脚本（`tools/bench-w3-signed-dsb-ablation.mjs` 新建）

- 端到端跑三组严格对照：
  1. **旧事实覆写与防连坐测试集**：对比旧词面连坐 vs 精确指针 `supersedes` + `signedEdgeRerank`（统计新结论 Top-1 胜率、旧结论压制率、同主题无辜原话误伤率）；
  2. **三态打包器消融（`dSB` vs `Greedy` vs `Knapsack-Density`）**：在多跳互补子图 + 冗余重复块 + 新旧冲突混合场景（≥ 50 个测试子图，预算 500–2,000 tokens）下比较总目标净价值、冗余率、多跳成对保留率、预算合规率（必须 100%）与 P95 耗时；
  3. 输出机器可读 JSON 与中文汇总表。

## DS3 文件归属

| 路径 | 归属 |
|---|---|
| `src/db/echo-signed-rerank.mjs`（新建） | 实现工程师 |
| `src/db/echo-graph-builder.mjs` | 实现工程师 |
| `src/db/echo-hybrid-search.mjs` | 实现工程师 |
| `src/memory/huanqi/dsb-packer.mjs`（新建） | 实现工程师 |
| `src/agent/context-manager.mjs`（仅限新增可选打包器钩子，严禁改动 tool_call 协议与消息配对逻辑） | 实现工程师 |
| `tools/bench-w3-signed-dsb-ablation.mjs`（新建） | 实现工程师 |
| `test/v4-w3-*.test.mjs`（新建） | 实现工程师 |
| `native/**`、`src/aurabot/**`、`src/agent/loop.mjs`、`test/v4-w0-audit-*.test.mjs` | ReadOnly |

## DS4 必须新增的测试

1. `test/v4-w3-signed-rerank-math.test.mjs`：
   - 专门回归白皮书 QIR 的两个 bug：① 证明负向覆写边绝不会“负负得正”给旧节点加分；② 证明有向覆写边不会对称误伤新节点；
   - 证明 `append_only` 节点物理免疫覆写降权；
   - 证明精确指针 `supersedes` 压制旧结论时不连坐同会话相邻主题的无辜原话；
   - 性能断言 Top-48 `< 5 ms`（防抖宽松阈值，报告中记录实测 P95）。
2. `test/v4-w3-dsb-packer.test.mjs`：
   - 覆盖 64 节点与 128 节点混合子图（含硬红线、多跳正耦合、冗余负耦合、废止冲突）：
     - 断言 `usedTokens <= budget`（100% 硬预算合规）；
     - 断言所有无冲突节点绝不会被赋予 `-1`；
     - 断言存在互斥冗余或强多跳互补对时，`dSB` 目标函数值不劣于 `Greedy` 且在多跳互补场景显著优于 `Greedy`；
     - 断言完全确定性（同输入连跑 10 次逐位一致）。

## DS5 验收门禁

1. 所有 `test/v4-w3-*.test.mjs` 与全量历史测试（含 `v4-w0-audit-*`、`v4-w1-*`、`v4-w2-*`）0 FAIL。
2. `node tools/bench-w3-signed-dsb-ablation.mjs` 实跑通过并生成 JSON 证据。
3. `node .githooks/privacy-guard.mjs --check-repo` 通过。
4. 写入中文交付报告 `docs/v4/wave3-report.md`（若某项消融收益有限或 `±0.0pp` 必须如实披露）。

## DS6 禁区

- 严禁把 `signedEdgeRerank` 虚标为“真量子计算”，严禁复现白皮书 `J<0 * cos(PI)` 双负号 bug；
- 严禁改动 Wave 0 的 `tool_call` 配对、折叠与预发预算逻辑；
- 绝不引入新 npm 依赖、绝不写本机绝对路径、绝不 git commit / push。
