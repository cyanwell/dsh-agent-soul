# AgentSoul v4.0 · Wave 4 Dev Spec（离线 RSI 进化引擎 + GeneVault 只追加版本仓 + 四路等预算消融）

spec_approved: yes (lead / maintainer 授权, 2026-12-12)
branch: v4-dev
round_limit: 3
prerequisite: Wave 3 审计通过并合入 v4-dev

## DS1 目标

落实 `docs/v4/echo-rsi-design.md` 的 **M3（独立发布票与合并门禁）、M4（GeneVault 只追加版本仓与可回滚演练）、M5（四路等预算消融与适用域验证）**，将白皮书中的 `Qutrit-QIEA` / `MAP-Elites` / `sep-CMA-ES` 以**严格离线、外部判定、防自指过拟合、可随时 ≤60s 回滚**的工程形式落地。

**不可妥协的红线（依据 `echo-rsi-design.md`）**：
1. 任何在线请求路径**物理禁止**改写活跃基因、禁止刷新 MAP-Elites 精英、禁止按助手回复自动育种；
2. 搜索进程只能读 `dev` 分区；`holdout` / `forward` / `adversarial` 保护集仅由独立的 `merge-gate` 校验进程一次性评阅；
3. 严禁公开合成夹具或合成 Embedder 生成生产发布票；
4. 只有通过全闸门且相对更简单合格基线有预注册增益的算法才允许进入默认候选发布，否则保留在离线实验模块并如实披露。

## DS2 交付项与硬要求

### W4-A：`GeneVault` 只追加不可变版本仓与原子换代（`src/memory/echo-gene-vault.mjs` 新建）

1. **存储与不可变版本模型**：
   - 替换旧 `echo-genome.json` 回滚会截断历史的易损机制，建立只追加（append-only）`GeneVault`（兼容读取旧 `echo-genome.json` 作为 `gen-0` 种子，不破坏现有数据）；
   - 每个不可变版本记录：`versionId, parentId, status ('candidate' | 'shadow' | 'active' | 'retired' | 'revoked' | 'failed'), genomeParams, geometryFrameId, corpusCompatEpoch, judgeFingerprint, splitFingerprints, seed, releaseTicketId, approvalRecord, sha256, createdAt`；
   - 独立只追加状态转换日志（`vault-transitions.jsonl`），退役/失败版本永不物理删除，始终保留最近至少 2 个已验证兼容的可用版本供瞬间回退；
   - 单一活跃指针文件（`active-pointer.json`）采用 `写临时文件 → fsync → 原子 rename` 切换，启动与切换前强校验 SHA-256 摘要与 schema 兼容性；
   - 会话读隔离：正在执行的单次 recall/会话读取绑定版本快照，防止切版瞬间出现半新半旧混读。
2. **故障注入与回滚演练脚本（`tools/echo-rsi-rollback-drill.mjs` 新建）**：
   - 自动执行 `>= 100` 次回退演练，覆盖：进程中断残留半写临时文件、活跃指针指向损坏/篡改版本、不兼容语料代、并发写延迟竞争；
   - 断言：每次回退耗时 `<= 60 s`（实测通常毫秒级）、受保护原话与人签《墨》0 丢失、活跃版本读校验 0 混读。

### W4-B：离线进化提案器家族（`src/memory/darwin-search.mjs` 新建）

实现 4 种**确定性可复算（显式 PRNG 种子，禁用 `Math.random`）**离线搜索器，统一只读写白名单有界慢变量（首轮严格 ≤ 8 个连续/离散维度，严禁越界改写红线或硬契约）：
1. **`static`**：冻结默认基线；
2. **`random_grid`**：同预算随机/拉丁超立方基线；
3. **`scalar_ga`**：现有 Darwin 标量遗传算法（封装为同协议接口，同预算公平对战）；
4. **`qutrit_qiea` + `map_elites` / `sep_cma_es`**：
   - `Qutrit-QIEA`：严格 $O(N)$ 乘积态三能级概率幅 $(\alpha, \beta, \gamma)$（对应 `{-1, 0, +1}` 策略选择/微调步进），SO(3) 测地线 Givens 旋转门 + 最小探索底噪 `minProbFloor >= 0.02` + 每步强制单位球面归一化校验（防退化与负概率幅）；
   - `sep-CMA-ES`：对角协方差自适应演化策略，搜索 ≤ 8 维连续慢变量（如 RRF 权重比、软白化 Z 门槛微调、时序衰减半衰期）；
   - `MAP-Elites` 离线行为档案：按预登记外部任务特征（如 `budgetTier × queryProfile`）建立确定性二维档案格，小样本格子自动回退 `static` 默认，禁止在线刷新精英。

### W4-C：独立发布票、合并门禁与影子评测（`tools/echo-rsi-merge-gate.mjs` + `tools/echo-rsi-shadow.mjs` 新建）

1. **`tools/echo-rsi-merge-gate.mjs`**：
   - 输入：候选提案文件 + 外部基准分区（`dev` / `holdout` / `forward` / `adversarial`）+ 外部签认记录；
   - 先自动调用 Wave 1 的 `echo-rsi-audit-splits.mjs` 核验分区 0 泄漏；
   - 严禁合成夹具/合成 Embedder 通过门禁（若检测到 `embedderMode === 'synthetic'` 或 `fixtureType === 'synthetic'` 直接签发 `REJECT: SYNTHETIC_NOT_ELIGIBLE`）；
   - 硬门禁校验（单项禁止互偿）：
     - `dev` 相对基线显著提升；
     - `holdout` 与 `forward` 不退化（含置信区间/容忍边界校验，零隐蔽放水）；
     - `adversarial` / OOV 拒答哨兵 0 严重违规；
   - 通过后签发带 SHA-256 绑定与单次消费标记的 `releaseTicket`；`GeneVault.promote()` 必须校验有效 `releaseTicket` + 主体签认后才允许切活跃指针。
2. **`tools/echo-rsi-shadow.mjs`**：
   - 离线重放影子对照框架：同一批查询并行跑 `active` 与 `candidate`（仅只读、不写库、不改指针），输出逐题差异、延迟分位（P50/P95/P99）、弃权率漂移与分项回归报告。

### W4-D：四路等预算消融实证脚本（`tools/echo-rsi-ablation.mjs` 新建）

- 固定评估预算（例如每方法每种子 `budget = 60` 次快速验证档，CLI 支持 `--budget=200 --seeds=5` 全量档），在至少 5 个确定性种子下同场跑：
  `static` vs `random_grid` vs `scalar_ga` vs `qutrit_qiea` vs `sep_cma_es`（及 `map_elites` 档案）；
- 输出每个方法在 `dev` 与未参与搜索的独立 `holdout` 上的 `mean ± std`、最差种子表现、单次评估耗时与门禁通过率；
- 如实输出结论字段 `recommendation`，绝不靠多候选挑最好来虚报盲测分数（每个方法只允许在 `dev` 选 1 个冻结候选进 `holdout` 盲测！）。

## DS3 文件归属

| 路径 | 归属 |
|---|---|
| `src/memory/echo-gene-vault.mjs`（新建） | 实现工程师 |
| `src/memory/darwin-search.mjs`（新建） | 实现工程师 |
| `src/db/echo-evolution.mjs`（对接 GeneVault 与发布票校验） | 实现工程师 |
| `src/memory/echo-kernel.mjs`（接入 GeneVault 只读版本快照绑定与原子重载） | 实现工程师 |
| `src/web/echo-query-http.mjs`（暴露只读 GeneVault 历史、提案列表与受门禁保护的签认/回滚接口） | 实现工程师 |
| `tools/echo-rsi-merge-gate.mjs`（新建） | 实现工程师 |
| `tools/echo-rsi-shadow.mjs`（新建） | 实现工程师 |
| `tools/echo-rsi-rollback-drill.mjs`（新建） | 实现工程师 |
| `tools/echo-rsi-ablation.mjs`（新建） | 实现工程师 |
| `test/v4-w4-*.test.mjs`（新建） | 实现工程师 |
| `native/**`、`src/aurabot/**`、`src/agent/loop.mjs`、`test/v4-w0-audit-*.test.mjs` | ReadOnly |

## DS4 必须新增的测试

1. `test/v4-w4-gene-vault.test.mjs`：
   - 验证只追加不可变日志（回滚不截断历史）；
   - 验证损坏指针、篡改校验和、未签认、无发布票、重复消费同一发布票、合成 Embedder 提案全部被硬拒；
   - 验证 ≥ 20 次故障注入回退与并发读版本隔离零混读。
2. `test/v4-w4-darwin-search-and-gate.test.mjs`：
   - 验证 `Qutrit-QIEA` 概率幅归一化精度 `< 1e-5`、探索底噪不归零、确定性种子可逐位复现；
   - 验证 `sep-CMA-ES` 与 `MAP-Elites` 边界裁剪与小样本格子回退静态默认；
   - 验证 `merge-gate` 隔离规则：泄漏分区拒签、合成夹具拒签、holdout 退化拒签（即使 dev 大涨也绝不互偿放行）。
3. `test/v4-w4-ablation-repro.test.mjs`：
   - 验证 `echo-rsi-ablation.mjs` 与 `echo-rsi-shadow.mjs` 完整跑通并产出结构化 JSON 报告，且每个方法仅提交 1 个冻结候选进入 holdout 盲测。

## DS5 验收门禁

1. 所有 `test/v4-w4-*.test.mjs` 与全量历史测试 0 FAIL。
2. `node tools/echo-rsi-rollback-drill.mjs --runs=100` 通过（100/100 成功，单次 ≤ 60s，0 丢失）。
3. `node tools/echo-rsi-ablation.mjs --seeds=5` 实跑完成并保存 JSON 证据。
4. `node .githooks/privacy-guard.mjs --check-repo` 通过。
5. 写入中文交付报告 `docs/v4/wave4-report.md`（诚实记录四路消融胜负与未达标项）。

## DS6 禁区

- 严禁允许在线热路径写回活跃基因或刷新精英档案；
- 严禁允许从多个候选里按 holdout 分数择优（防数据窥探）；
- 严禁删除原始日志、历史版本记录或人签《墨》；
- 绝不引入新 npm 依赖、绝不写本机绝对路径、绝不 git commit / push。
