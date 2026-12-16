# AgentSoul v4.3 纯数理统一内核与 ECHO×换气深耦合 RFC

> 版本基线：`4.2.9-preview.1` → `4.3.0`  
> 状态：已定稿，进入 v4.3 工程落地与六臂预注册消融验证阶段。

## 审计基线

当前仓库版本由 [`package.json`](../../package.json) 确认为 `4.2.9-preview.1`。外部方向评审以 `4.2.8-preview.2` 为审查对象，以下实现判断以当前仓库源码为准，评审条目作为 v4.3 硬设计要求处理。

当前源码与前期评审材料有三处先行对齐：

1. 当前 `signedEdgeRerank` 已有严格秩投影，因而旧报告里的 `0.1` 对 `1.0` 反例属于“主线仍以分数投影实现严格约束且注释与配置存在漂移”，独立拓扑线性化器此前只接在默认关闭的关系实验路径上；v4.3 将终态严格拓扑序正式扶正到默认主线，并补齐强连通分量（SCC）冲突隔离。
2. 当前 `src/` 中此前尚未落地 `historical_bridge` 专用表，图库仅定义了普通边表 `ge` 与冲突负边表 `ge_conflict`；v4.3 新增专用 `historical_bridge` 表实现零 LLM 在线增量 $O(nK)$ 倒序回查建边。
3. 历史原型中的 `438/470`（`93.2%`）与 `448/470`（`95.3%`）属于特定原型检索计数口径，与 `79.2% @ 16.2k tokens` 的 LongMemEval 端到端 QA 准确率必须严格分轨，不得混用；所有晋级决策一律以统一预注册同尺实测为准。

---

## 1. 正确性三洞的精确手术方案

### 1.1 统一来源限定身份谓词

#### 当前源码证据

- `src/db/echo-signed-rerank.mjs` 的 `lookupByPtrScoped` 在 `expectedSourceId` 缺失时允许走未限定来源的指针索引，仅在命中包含多个非空来源 ID 时拒绝，单一非空来源与来源缺失候选混合时仍可能返回。
- `lookupIndicesByIdOrPtr` 先从 `idxById` 取 ID 命中再按来源过滤，未提供来源时同样只拒绝多个不同的非空来源。
- `buildExactSupersedeEdges` 的 `tryAddEdge` 未对新旧两端执行最终来源相等检查；映射式废止边与别名入口均流经此函数。
- `linearizeExactSupersessionOrder` 对整数索引端点只在候选来源非空且不等于预期来源时拒绝，来源缺失端点会通过；后续新旧来源比较也只在两端均非空时执行。

#### v4.3 契约

所有身份匹配入口共用同一 fail-closed 谓词。废止关系必须具备明确来源，且边、新项、旧项的来源必须完全一致；来源为空时禁止解析任何 ID 或指针别名：

```js
function normalizeScope(item) {
  const raw = item?.echoSourceId ?? item?.sourceId ?? item?.relationScopeId
  if (raw == null || String(raw).trim() === '') return null
  return String(raw).trim().toLowerCase()
}

function sameSupersessionScope(edge, newer, older) {
  const ns = normalizeScope(newer)
  const os = normalizeScope(older)
  const es = normalizeScope(edge)

  return ns !== null
    && os !== null
    && ns === os
    && (es === null || es === ns)
    && (!edge?.newEchoSourceId || normalizeScope({ sourceId: edge.newEchoSourceId }) === ns)
    && (!edge?.oldEchoSourceId || normalizeScope({ sourceId: edge.oldEchoSourceId }) === os)
}

function resolveScopedAlias(alias, expectedScope, index) {
  if (!expectedScope) return { status: 'missing_scope' }

  const hits = index.get(`${expectedScope}\u0000${normalizeAlias(alias)}`) || []
  if (hits.length === 1) return { status: 'ok', candidate: hits[0] }
  if (hits.length > 1) return { status: 'ambiguous' }
  return { status: 'not_found' }
}
```

`lookupByPtrScoped`、`lookupIndicesByIdOrPtr`、账本映射、`supersedesId`、`supersedesPtr`、`supersededBy` 与 `linearizeExactSupersessionOrder` 的端点解析统一调用同一实现，`tryAddEdge` 再二次校验 `sameSupersessionScope`。

验收不变量：

$$\forall e=(n\to o),\quad \operatorname{scope}(n)\ne\varnothing \land \operatorname{scope}(o)=\operatorname{scope}(n) \land \operatorname{scope}(e)\in\{\varnothing,\operatorname{scope}(n)\}.$$

任何来源缺失、跨来源、别名多重命中、追加式旧证据和共享活动锚点都不得构成有效废止边。来源缺失的候选仍可作为普通检索证据保留，但不得参与废止身份推断。

---

### 1.2 双时态解析与默认主线严格拓扑序

#### 当前源码证据

- `src/db/echo-temporal.mjs` 此前 `bitemporal: true` 仅作查询规格标记与有界分数加成，`computeBitemporalConflictProvenance` 未引入 `governanceVersion` 与通用 `(v, τ, g)` 切片。
- `linearizeExactSupersessionOrder` 此前只挂在默认关闭的 `5b` 关系实验支路，未作为默认主线终态偏序步骤；且当前遇到任意单个环会将整张候选图的废止边全部回退清空。
- `signedEdgeRerank` 虽有秩投影，但 `dominanceRatio` 注释与条件存在漂移。

#### 四时间接口

每条证据记录至少承载四个时间/治理维度：

- `eventTime`（`validFrom` / `validUntil`）：事实在现实中的有效时间。
- `utteredAt`：原话产生时间，供出处排序与审计，不替代 `eventTime` 或 `knownAt`。
- `knownAt`（`recordedAt`）：系统获知该证据的事务时间。
- `governanceVersion`：该事实或治理决定所属的规则版本。

查询切片使用 $(v, \tau, g)$，其中 $v$ 为查询有效时间、$\tau$ 为知识截止时间、$g$ 为治理版本：

```js
function visibleAt(row, { validAt: v, knownAt: tau, governanceVersion: g }) {
  return row.knownAt <= tau
    && row.governanceVersion <= g
    && row.validFrom <= v
    && v < row.validUntil
}

function resolveBitemporal(candidates, edges, cut) {
  const visible = candidates.filter(row => visibleAt(row, cut))
  if (visible.length === 0) {
    return { state: 'ABSTAIN_NO_EVIDENCE', evidence: [], conflicts: [] }
  }

  const activeEdges = edges.filter(edge =>
    visibleAt(edge, cut)
    && sameSupersessionScope(edge, endpoint(edge.new), endpoint(edge.old))
  )

  const conflicts = findMutuallyExclusiveClaims(visible, cut)
  const unresolved = conflicts.filter(pair => !uniquelyResolvedBy(pair, activeEdges))

  if (unresolved.length > 0) {
    return { state: 'CONFLICT_UNRESOLVED', evidence: visible, conflicts: unresolved }
  }

  return {
    state: 'EVIDENCE_RESOLVED',
    evidence: selectValidVersions(visible, activeEdges, cut),
    conflicts: [],
  }
}
```

#### 将拓扑线性化扶正到默认主线（含 SCC 隔离）

在 `signedEdgeRerank` 计算完证据分数后，对全部合法同源废止边执行强连通分量（Tarjan SCC）分析：

- 含环分量（$|SCC| > 1$ 或自环）内的冲突边剥离并标记为 `CONFLICT_UNRESOLVED`（附冲突元数据），避免整图回退；
- 其余全部无环分量的合法废止边进入 Kahn 拓扑线性化 `linearizeExactSupersessionOrder`，保证每条合法边严格满足 `new` 排在 `old` 之前；
- 分数仅用于 Kahn 当前零入度队列的优先级排序，证据本体的 `evidenceScore` 保持原值不被污染。

---

### 1.3 ECHO×换气同一代际预算账户

#### 当前源码证据

- `src/vctx/budget-arbiter.mjs` 的 `arbitrateTurnBudget` 虽支持 `pageCap`（默认 `6000`），但 `src/agent/context-manager.mjs` 调用时未传入实际单页上限（`singlePageTokens`），导致剩余 800 预算与 `pageCap=100` 单页红线脱节。
- `src/memory/echo-kernel.mjs`（`activePtrs` / `pagedOutPtrs`）与 `src/memory/huanqi/working-set.mjs` 此前缺乏共享的不可变预算代际 `generationId` 与提交记录。
- `CorpusPager` 物理页以字节（默认 2 KiB）计量，而预算账户以 token 计量，二者必须严格分账。

#### v4.3 单一代际预算账户契约

定义单轮不可变预算代际对象：

```js
{
  generationId,
  sessionId,
  budgetTokens,
  tokenizerId,
  fixedCosts,
  caps: {
    echoTokens,
    pageInTokens,
    singlePageTokens,
    memoryTokens
  },
  activePtrSnapshot,
  pagedOutPtrSnapshot,
  reservations,
  stagedPageIns
}
```

硬约束方程：

$$C_{\mathrm{fixed}} + C_{\mathrm{echo}} + C_{\mathrm{page}} + C_{\mathrm{memory}} + C_{\mathrm{tail}} \le B_{\mathrm{total}}$$

$$C_{\mathrm{page}} \le B_{\mathrm{page\_in}}, \qquad \forall p,\; C_p \le B_{\mathrm{singlePage}}.$$

所有召回、回页与记忆候选注入先在同一 `generationId` 内预留 token；全部材料序列化完成后，使用目标 tokenizer 对完整请求重新结算。超限时按优先级撤销可选注入与暂存回页并复测；若硬约束仍不可行，返回显式 `INFEASIBLE_HARD_BUDGET` 与逐项费用证书。

#### ECHO×换气四步 Round-Trip 契约

1. 换气将移出帧写入 `pagedOutPtrs`，记录 `contentEpoch`、会话区间与权限域；
2. 用户再次提及该内容时，ECHO 接收同一 `generationId` 的 `activePtrSnapshot` 与 `pagedOutPtrSnapshot`，仅按已授权规范门牌去重；
3. 冷回页候选携带原始门牌、`contentEpoch`、帧/字节区间与 token 预留，仅将原文证据送入 dSB；
4. 最终序列化结算通过后，才将保留的回页门牌提交进新 `activePtrs`；未通过结算的暂存回页绝不进入热集。

门牌服务端解析记录应绑定：

```js
{
  sourceId,
  contentEpoch,
  namespace,
  sessionId,
  seqStart,
  seqEnd,
  byteStart,
  byteEnd,
  aclScope,
  contentHash
}
```

抖动诊断固定为：

$$r_{\mathrm{cold}} = \frac{\#\mathrm{pagedInFromCold}}{\max(1, \#\mathrm{acceptedEchoItems})}, \qquad r_{\mathrm{repage}}^{(W)} = \frac{\#\{p : \mathrm{pageIn}(p) \land \mathrm{pageOut}(p)\text{ within } W\}}{\max(1, \#\mathrm{pageIn})}.$$

同时记录每会话回页次数、每门牌换入换出翻转次数、每轮重复注入次数与 P50/P95 token 成本。v3 换气逻辑（`src/organs/huanqi.mjs` 停滞检测使用 `containment` 与精确尾部周期、`src/organs/huanqi-llm.mjs` 保持可分析集合与可清理集合一致且 `PURGEABLE_TYPES` 仅含 `tool_result`）作为常青回退路径锁死保留。

---

## 2. ECHO v4.3 关系内核独立重铸

### 2.1 对外部 Review 九点的逐项决议

| Review 项 | v4.3 工程决议 |
|---|---|
| 文档外壳 | 所有入库 RFC 统一使用仓库相对路径与符号名，移除本机绝对路径与模型署名壳。 |
| 排期与版本 | 三项正确性收口先于关系算子默认晋级；关系研究线保持显式可控开关，按预注册六臂实测数据晋级。 |
| 连续软门 | 将带 `0→0.5` 跳跃的 `1{z>τ}·σ(β(z-τ))` 改为处处连续的 `σ(β(z-τ))`。 |
| Z 的语义 | `calibratedDirectionGate` 改名 `directionalSoftGate`（保留向后兼容别名），仅输出 `zScore`、硬负例统计来源与门控强度，绝不标注概率置信度或错误率。 |
| 全局缩放 `c` | 废弃全局单点 `scale` 缩放全图，改为局部 $\sqrt{\deg_C(j)}$ 阻尼 + 逐行/逐列封顶 $(a_i, b_j)$，低度无关节点不再被全图 Hub 连坐。 |
| 收缩常数与数值 | 采用实际传播算子 $L_1$ 范数直接给出收敛界；三步示例 $0.21^3 / (1 - 0.21) = 0.01172$ 修正报告为 `0.0117`。 |
| 模块落点 | 独立新建纯函数模块 `src/db/echo-relational-operator.mjs`；`src/db/echo-math-kernel.mjs` 仅保留三进制编码、软白化与低层热核原语。 |
| Shadow 指标 | 记录排序变化率、Top-10 位移、传播轮数、L1 残差与绝对误差界、旧 `c` 分布对照、门控关闭率、候选规模与 P50/P95 耗时。 |
| 消融矩阵 | 升级为六臂预注册消融（新增仅软白化臂，拆开热核、无折返 BP、原文对竞争与终态拓扑序各自归因）。 |

### 2.2 统一数学构造

软白化方向投影：

$$\phi_F(x) = \operatorname{unit}\!\left(T_F(\operatorname{unit}(x) - \mu_F)\right).$$

令 $C$ 为最多 320 个候选构成的局部诱导子图（由直接检索 Top-48 沿授权邻接边扩展得到）。对每条可用正边定义初始核：

$$K^0_{ij} = \frac{w_{ij}\left(0.6 + 0.4[S_{ij}]_+\right)\left(0.35 + 0.65\sqrt{f_j}\right)\,g(z_{ij};\tau,\beta)}{\sqrt{\max(1, \deg_C(j))}},$$

其中 $S_{ij} \in [-1, 1]$ 为软白化余弦相似度，$w_{ij} \in [0, 1]$ 为合并正边权，$f_j \in [0, 1]$ 为来源内归一化频率先验，$\deg_C(j)$ 为候选诱导子图内节点 $j$ 的唯一邻居数，$z_{ij} = (S_{ij} - \mu_q^-) / (\sigma_q^- + \epsilon)$ 由当前查询池硬负例分布计算，连续门为：

$$g(z; \tau, \beta) = \sigma(\beta(z - \tau)) = \frac{1}{1 + e^{-\beta(z - \tau)}}.$$

硬负例样本不足或方差无效时，隐式语义边关闭并输出诊断标记；显式图边按来源与时态契约继续工作。

#### 局部行列交替封顶与行归一化

约定行 $i$ 为发送节点、列 $j$ 为接收节点：

$$a_i = \min\!\left(1, \frac{\kappa_{\mathrm{out}}}{\sum_j K^0_{ij} + \epsilon}\right), \qquad K^1_{ij} = a_i K^0_{ij},$$

$$b_j = \min\!\left(1, \frac{\kappa_{\mathrm{in}}}{\sum_i K^1_{ij} + \epsilon}\right), \qquad K_{ij} = K^1_{ij} b_j.$$

因 $a_i, b_j \le 1$，列封顶绝不破坏行封顶，故 $\forall i,\; \sum_j K_{ij} \le \kappa_{\mathrm{out}}$ 且 $\forall j,\; \sum_i K_{ij} \le \kappa_{\mathrm{in}}$，且超限仅局部衰减该 Hub 邻域，零连坐无关低度节点。随后行归一化为传播转移矩阵：

$$P_{ij} = \frac{K_{ij}}{\max(10^{-12}, \sum_k K_{ik})}, \qquad (\text{无出边行置 } 0).$$

#### 无折返消息传播（Non-Backtracking BP）与收缩界

对每条候选边维护两个方向的消息 $m_{ij}^r$，初始 $m_{ij}^0 = 0$，节点聚合 $z_i^r = \sum_{k \in N(i)} m_{ki}^r$，迭代更新：

$$m_{ij}^{r+1} = P_{ij}\left(o_i + \gamma [z_i^r - m_{ji}^r]_+\right), \qquad \gamma = 0.70.$$

因 $[x]_+$ 为 1-Lipschitz 且每行 $\sum_j P_{ij} \le 1$，对任意消息向量 $m, n$：

$$\|T(m) - T(n)\|_1 \le \gamma \|m - n\|_1.$$

故 $T$ 在非负消息空间为严格收缩映射，存在唯一不动点 $m^*$。第 4 轮起若相对 $L_1$ 变化 $< 1\%$ 提前停止，第 8 轮强停，同时输出绝对残差 $\Delta_r = \|m^r - m^{r-1}\|_1$ 与严格不动点误差上界：

$$\|m^r - m^*\|_1 \le \frac{\gamma}{1 - \gamma}\Delta_r.$$

#### 节点价值与原文边际竞争 $G(T \mid Y)$

设归一化算子 $N_C(x)_i = x_i / \max_{j \in C} x_j$（分母 $\le \epsilon$ 时为 0）：

$$v_i = 0.30 d_i + 0.15 f_i + 0.55\sqrt{N_C(o + z)_i},$$

$$u_i = v_i\left(1 - 0.2 \frac{[\max_{j \ne i} S_{ij} - 0.55]_+}{0.45}\right), \qquad A_{\{i,j\}} = 0.25 w_{ij}\sqrt{v_i v_j}\;\; (S_{ij} > 0).$$

对当前已选集合 $Y$ 与候选增量包 $T$（单条原文或直连原文对），记新完成边奖励为 $A_{T \mid Y}$，边际性价比为：

$$G(T \mid Y) = \frac{\sum_{i \in T \setminus Y} u_i + A_{T \mid Y}}{|T \setminus Y|^{0.88}}.$$

前 12 个直接检索高置信席位设为受保护集，余下席位按 $G(T \mid Y)$ 迭代竞争，并映射为 dSB 选包器（`src/memory/huanqi/dsb-packer.mjs`）的候选分值、耦合权与原子组约束（组内成员同态交付）。

#### 在线增量 $O(nK)$ 历史回连与存储契约

写入新原文 $j$ 时（零 LLM 调用）：

1. 在同源历史索引（三进制倒排桶 / 有界候选池）取 Top-32 精排（$K=32$）；
2. 过滤保留 $S_{ij} \ge 0.1$、共享至少一个低频词（$DF(w)/N \le 0.20$）且组别不同的历史原文；
3. 按确定性顺序取至多 2 个不同历史组，写入独立表 `historical_bridge`（权重 `0.70`）；
4. 同组相邻边权 `0.95`（同说话人）/ `0.55`（异说话人），同说话人最近发言边 `0.60`；精确废止边权 `1.0` 进入独立废止通道。

在有界候选索引与固定维度 $d$ 下，单条更新复杂度 $O(K)$，$n$ 条累计 $O(nK)$；查询局部传播 $O(RCK)$（$R \le 8, C \le 320$）。`historical_bridge` 表包含 `(echo_source_id, from_ptr, to_ptr, edge_kind, weight, source_epoch, valid_from_ms, valid_until_ms, recorded_at_ms, governance_version)`，不复制原文正文。

#### 独立纯函数模块 API（`src/db/echo-relational-operator.mjs`）

导出 5 个零副作用纯函数（不读 DB、不读 env、不读时钟、不修改入参）：

- `buildRelationalKernel(nodes, edges, queryStats, opts)`
- `iterateNonBacktrackingBP(kernel, directSeeds, opts)`
- `scoreEvidenceCandidates(nodes, messages, opts)`
- `buildEvidenceBundles(nodes, edges, protectedSet, hardGroups, budget, opts)`
- `runEchoRelationalOperator(input, opts)`

---

## 3. CRAG 双态分离与可选轻派生线索层

### 3.1 四态 CRAG 接口

将原单一 `abstain` 清晰拆分为两种语义状态（同时保留旧版字段向后兼容）：

- `ANSWER`（对应旧 `high`）：证据充分且无未决冲突；
- `NEEDS_VERIFICATION`（对应旧 `ambiguous`）：弱相关、权限不齐或证据组不完整；
- `ABSTAIN_NO_EVIDENCE`：当前授权来源与 $(v, \tau, g)$ 切片内无相关可解析原文证据；
- `CONFLICT_UNRESOLVED`：同作用域同有效时间存在互斥结论且无唯一合法同源废止/治理决议，强制返回冲突双方门牌与四时间字段。

### 3.2 最小充分证据组与组级热集守恒

- **未来等价**：$E_1 \equiv_* E_2 \iff \forall q \in Q, \forall u \in U,\; \operatorname{Dec}(E_1 \oplus u, q) = \operatorname{Dec}(E_2 \oplus u, q)$。原文永久保留，派生视图不得覆盖或替代原文交付。
- **交互差分**：$I_{ab}(S) = D(S \cup \{a,b\}) - D(S \cup \{a\}) - D(S \cup \{b\}) + D(S)$，$+1$ 表互补原子组，$-1$ 表冗余替代。
- **组守恒**：对证据组 $T$，热集交集区间 $[\alpha_T, \beta_T)$（$\alpha_T = \max a_i, \beta_T = \min b_i$）为空时，换气通过组级门牌整组回页，dSB 按全组同态（全文 / 完整门牌组 / 冲突警示）选择。

### 3.3 可选轻派生线索层（默认关闭）

复用既视感 3.0 `belief_cards`（`plugins/dejavu/lib/store.mjs`）作为只读门牌路由线索，结构仅存 `{ clueId, cardId, queryTerms, evidencePtrs, validFrom, validUntil, utteredAt, knownAt, cardVersion, governanceVersion, contentHash }`。流程严格遵守：

`认识卡/线索召回 → ECHO 按门牌与四时间切取原文 → 最小充分组 W_q → CRAG 四态判定 → 仅凭原文作答`

目标在 LongMemEval 上将平均注入 token 从 16.2k 压缩至 4k–6k 区间，同时提升跨会话合成、更新与多跳准确率；晋级需满足预注册配对检验与无类别回退。

---

## 4. 真实论文切片记忆重拼的五维指标

将真实学术论文切片为带随机无序 `fragmentId` 的原文块写入 ECHO，答题环境封锁原文件访问，仅允许只读记忆检索与门牌打开接口：

1. **片段覆盖率**：微平均 $C_{\mathrm{micro}}$、宏平均 $C_{\mathrm{macro}}$ 与完整片段召回率（$c_i = 1$ 占比）；
2. **顺序保真度**：已恢复片段映射到真实章节/段落次序的 Kendall $\tau_b$（不足 2 片段报 `N/A`）；
3. **文本 / 公式 / 数字三模态保真**：分报 $F_{\mathrm{text}}, F_{\mathrm{formula}}, F_{\mathrm{number}}$ 及其几何平均 $F_{\mathrm{joint}}$（缺失模态报 `N/A`）；
4. **门牌溯源精确率**：$P_{\mathrm{ptr}}$，评估器真实解析引用门牌并校验其覆盖参考区间（自报门牌不计分），附门牌可解析率与无出处主张占比；
5. **检索效率三元组**：`(S, T_in, E_tok)`，其中 $E_{\mathrm{tok}} = 1000 \cdot |R \cap F_{\mathrm{all}}| / \max(1, T_{\mathrm{in}})$。

---

## 5. 六臂预注册消融矩阵

六臂共享同一冻结语料哈希、问题顺序、随机种子、tokenizer、来源权限与总预算，PAC-Bayes 配对检验显式传入 `hypothesisCount: 6`：

| 臂 | 相对 `A0` 的唯一变化 | 归因目标 |
|---|---|---|
| `A0` | 当前 `4.2.9-preview.1` 主线基线（ECHO + CRAG + signed rerank） | 对照基准 |
| `A1` | 仅启用软白化方向投影 | 几何投影独立贡献 |
| `A2` | 仅启用正边 Chebyshev 热核 | 热扩散独立贡献 |
| `A3` | 仅启用无折返消息传播（$\gamma=0.70$，固定种子与边） | BP 传播独立贡献 |
| `A4` | 仅启用原文单项与直连对边际竞争 $G(T \mid Y)$ | 打包选证独立贡献 |
| `A5` | 仅启用终态 SCC-safe 精确 supersession 拓扑序 | 硬偏序约束独立贡献 |

同时产出“每机制一行”的消融明细表（软白化、连续方向门、热核、无折返 BP、原文对竞争、终端拓扑、派生线索、单账户 round-trip、既视感卡片）。
