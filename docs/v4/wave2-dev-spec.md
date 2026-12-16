# AgentSoul v4.0 · Wave 2 Dev Spec（几何中轴：语料自适应软白化 + 无量纲 Z-score + L0 提分不短路 + 双锁 CRAG）

spec_approved: yes (lead / maintainer 授权, 2026-12-12)
branch: v4-dev
round_limit: 3
prerequisite: Wave 1 审计通过并合入 v4-dev

## DS1 目标

将《史记 v3.1》经双盲 156 题实证的 **Geometry Core（个性化语料自适应软白化 + 无量纲 Z-score 物理刻度）** 无损接入 ECHO 检索引擎，并彻底解决 v3.3.0 的三个结构性几何痛点：
1. 原始向量窄圆锥塌缩导致随机余弦高达 `+0.615`、`0.48 / 0.65 / 0.72` 魔法阈值跨模型（512d bge-small vs 1024d Qwen3）与跨语料严重漂移；
2. L0 脊髓反射弧的 `l0BypassThreshold = 0.72` 激进短路在真实语料里容易误截断深层语义候选；
3. CRAG 拒答门控同时依赖写死余弦常数且缺少与无量纲 Z-score 联动的双锁拒答。

**硬契约（沿用《史记 v3.1》第三章）**：
- **原始单位向量永远不可变（Immutable Raw Vectors）**：SQLite `echo_window_vectors`（或 `window_vectors`）保存的原始向量绝不覆盖改写；软白化帧 `isotropy_frames`（~50 KB）为纯派生视图，随时可无损重算与版本回滚；
- **严禁裸中心化（`center`）与无阻尼硬白化**：必须使用带阻尼的语料自适应 Top-M 软白化；
- **向后兼容与零停机退化**：无帧或样本数不足（`N < 32`）时无缝退化到原始余弦路径，绝不崩溃或返回空结果。

## DS2 交付项与硬要求

### W2-A：语料自适应软白化几何中轴（`src/db/echo-isotropy.mjs` 新建）

1. **数学公式（零魔法数语料自适应）**：
   - 给定同一 `(source, model_key, dim)` 下的 $N$ 条原始单位向量（抽样上限 `maxSamples = 12000`，确定性分层/步长抽样，不依赖 `Math.random` 以保证可复现）：
     - 计算均值向量 $\mu \in \mathbb{R}^d$；
     - 自适应主轴数与阻尼地板：
       $$M = \min\!\left(24,\; \max\!\left(4,\; \lfloor \sqrt{N}/3 \rfloor\right)\right), \qquad \epsilon = \begin{cases} 0.025 & (N < 2000) \\ 0.005 & (N \ge 2000) \end{cases}$$
     - 在中心化矩阵 $X_c$ 上求前 $M$ 个主特征对 $\{(\lambda_k, \mathbf{u}_k)\}_{k=1}^M$（使用确定性子空间幂迭代 / 隐式 Lanczos / 随机化 SVD 固定种子，严禁引入外部 npm 依赖，12,000 × 512d 构建耗时 `< 1.5 s`，1024d `< 3.0 s`）；
     - 预计算缩放系数 $\alpha_k = \sqrt{\frac{\epsilon}{\lambda_k + \epsilon}} - 1$；
     - 单向量投影函数 `projectVector(vec, frame)`（要求纯 Float32Array 零分配或单缓冲复用，`< 0.02 ms / vec`）：
       $$\mathbf{v}' = (\mathbf{v} - \mu) + \sum_{k=1}^{M} \alpha_k \langle \mathbf{v} - \mu, \mathbf{u}_k \rangle \mathbf{u}_k, \qquad \tilde{\mathbf{v}} = \frac{\mathbf{v}'}{\|\mathbf{v}'\|_2}$$
     - 确定性抽样 5,000 对无关向量计算白化后随机余弦背景分布 $(\mu_{\text{rand}}, \sigma_K)$，要求 $\sigma_K \ge 10^{-4}$（防除零）。
   - 提供 `computeZScore(score, frame)`：返回 $(s - \mu_{\text{rand}}) / \sigma_K$。
   - **纯数学验证守护**：禁止仅减均值（当 $M=0$ 或 `eigvecs` 为空时直接拒绝视为未白化）。
2. **SQLite 持久化与帧版本管理**：
   - 在 `src/db/schema.mjs` 或 `echo-isotropy.mjs` 幂等建表 `echo_isotropy_frames`（`frame_id, model_key, source, dim, whiten_k, whiten_eps, noise_mean, noise_std, sample_count, corpus_fingerprint, mu_blob, eigvals_json, eigvecs_blob, is_active, created_at`）；
   - 每个 `(source, model_key, dim)` 独立维护活跃帧（支持 512d 与 1024d 双模共存互不覆盖）；
   - 增量漂移检测 `needsFrameRebuild(frame, currentCount, currentSampleMean)`：样本数变化超 25% 或均值漂移超阈值时标记需异步重算，原子切换 `is_active`（旧帧保留作可回滚审计）；
   - 兼容独立分库 `vectors.sqlite` 与主库 `meta.sqlite` 布局。

### W2-B：检索热路径软白化接入（`echo-vector-cache.mjs` + `echo-window-search.mjs`）

1. **只读原始矩阵 + 派生白化矩阵分离**：
   - `echo-vector-cache.mjs` 在内存中按 `(dbPath, source, modelKey, frameId)` 缓存白化投影后的 `Float32Array` 矩阵（与原始矩阵/快照解耦；帧换代时旧白化矩阵自动失效，原始向量真源零改动）；
   - 兼容 `searchWindowVectors` 与 `searchWindowVectorsAsync`（及 worker 扫描路径）：
     - 若存在有效 `isotropyFrame` 且未显式禁用（`opts.useIsotropy !== false`），查询向量同步做 `projectVector(qVec, frame)`，与白化矩阵做点积，返回每条命中的 `score`（白化余弦）、`rawScore`（必要时可诊断对比）与 `zScore = (score - noiseMean) / noiseStd`；
     - 在返回元数据中附带 `geometry: { mode: 'softwhite' | 'raw', frameId, whitenK, whitenEps, noiseMean, noiseStd }`；
   - 三进制后端衔接：当 Rust 三进制核在线时，允许同步下发或按白化向量构建三进制量化粗排（若未重建三进制索引则自动在 Stage 1 浮点精排层施加软白化 + Z-score，严禁用未白化与已白化向量混算点积！）。

### W2-C：L0 反射弧由「激进短路」升级为「提分不短路」默认模式（`src/db/echo-reflex.mjs`）

1. 根据《3.3.0 记忆系统测评》与《史记 v3.1》审计结论：
   - 新增配置项 `l0Mode: 'boost_only' | 'bypass'`，**默认 `'boost_only'`**（除非调用方显式指定 `mode: 'reflex-only'` 或 `l0Mode: 'bypass'`）：
     - 在 `'boost_only'` 模式下，L0 脊髓命中（硬约束、精确符号、已废止旧事实告警）**不再以 `0.72` 魔法阈值提前截断 L1 混合检索**；而是将 L0 命中作为**权威先验候选 + 温和提分信号**注入 L1 合并层，同时保留 `supersededWarning` 与 `l0Hits` 诊断字段；
     - 仅当存在**精确 100% 匹配的高权威硬红线或显式 `mode === 'reflex-only'`** 时，才允许纯 L0 立即返回；
   - 原有 `l0BypassThreshold` 保留向后兼容读取，但在 `'boost_only'` 模式下明确记录 `l0Bypassed: false, l0BoostApplied: true`。

### W2-D：无量纲 Z-score 驱动的双锁 CRAG 门控（`src/db/echo-hybrid-search.mjs`）

1. `evaluateCragGate` 支持 `geometry`（`{ mode: 'softwhite', noiseMean, noiseStd }`）输入：
   - 当 `geometry.mode === 'softwhite'` 时，用无量纲 Z-score 取代写死余弦常数：
     - `abstainZMin = 2.6`（向量主路最高 $z < 2.6\sigma_K$ 且无强词面/精排支撑 → 熔断 `abstain`）；
     - `highZMin = 4.5`（单向量高置信门槛，替代原写死的 `0.72`）；
     - 仍保留原有 `raw` 余弦回退路径（当 `geometry.mode !== 'softwhite'` 时 100% 兼容）。
2. **双锁 CRAG 严防绕过**：
   - **锁 1（OOV 专词覆盖率硬锁）**：查询含 `>= 2` 个具体领域专词/非泛词实体，而 Top-3 候选正文命中率 `< 0.35`（缺失 `>= 2` 专词）时强制 `abstain`（仅当存在本地 Cross-Encoder 精排且 `rerankProb >= 0.85` 时才允许豁免；纯常驻常识卡或孤立数字/端口号**不得绕过** OOV 锁）；
   - **锁 2（无量纲 Z-score / 精排 Sigmoid 下限）**：无强精确符号命中时，若白化向量最高 $z < z_{\min}$ 且词面覆盖低，或精排 Sigmoid `< 0.10`，强制 `abstain`；
   - 在返回结果中输出可审计的 `crag.locks: { oovLock, geometryZLock, rerankLock, topZScore, geometryMode }`。

### W2-E：可复算 A/B 实证脚本（`tools/bench-isotropy-ab.mjs` 新建）

- 在同一套真 Embedder（自动探测本机 ONNX，缺失时显式标记 `[DIAGNOSTIC_SYNTHETIC_EMBEDDER]`）+ 80 题金标（含正样本与负样本弃权）+ 干扰语料下，同场跑 `raw` vs `center`（反面对照）vs `softwhite_adaptive`，输出：
  - 随机无关对余弦 `mean ± std`；
  - Recall@5 / Top-1 / MRR@10；
  - 正负样本分离度 Cohen's d 与拒答 ROC-AUC；
  - L0 `bypass` vs `boost_only` 的 Recall@5 / 假拦截率对比。

## DS3 文件归属

| 路径 | 归属 |
|---|---|
| `src/db/echo-isotropy.mjs`（新建） | 实现工程师 |
| `src/db/echo-vector-cache.mjs` | 实现工程师 |
| `src/db/echo-window-search.mjs` | 实现工程师 |
| `src/db/echo-hybrid-search.mjs` | 实现工程师 |
| `src/db/echo-reflex.mjs` | 实现工程师 |
| `src/db/echo-query-worker.mjs` | 实现工程师 |
| `src/memory/echo-kernel.mjs` | 实现工程师 |
| `tools/bench-isotropy-ab.mjs`（新建） | 实现工程师 |
| `test/v4-w2-*.test.mjs`（新建）及因 L0 默认改为 `boost_only` 或双锁 CRAG 收紧需更新显式对照的旧测试（含 `test/v330-echo-hopfield-crag-guard.test.mjs`，须逐条说明且同步强化高分 Hopfield 不可豁免断言） | 实现工程师 |
| `native/**`、`src/aurabot/**`、`src/agent/loop.mjs`、`src/agent/context-manager.mjs`、`test/v4-w0-audit-*.test.mjs` | ReadOnly |

## DS4 必须新增的测试

1. `test/v4-w2-isotropy-math.test.mjs`：
   - 构造高度各向异性（窄圆锥，随机余弦 > 0.65）的合成/真实向量矩阵，验证 `buildIsotropyFrame` 后随机无关配对余弦均值收敛至 `|mean| < 0.05`、标准差显著收敛、原始 SQLite BLOB 逐字节零修改；
   - 验证语料自适应公式：$N=376 \to M=6, \epsilon=0.025$；$N=41731 \to M=24, \epsilon=0.005$；$N<32$ 优雅降级；
   - 验证 512d 与 1024d 双 `model_key` 帧共存互不覆盖、帧切换与回滚正常。
2. `test/v4-w2-zscore-crag-and-l0.test.mjs`：
   - 验证双锁 CRAG：OOV 专词缺失 `>= 2` 时即便是高余弦常驻卡或带孤立端口号也无法绕过锁 1；低 Z-score 触发锁 2 弃权；
   - 验证 L0 默认 `boost_only` 不再因 `0.72` 短路吞掉 L1 的更优语义命中，同时保留 `supersededWarning` 与 L0 提分；显式 `mode: 'reflex-only'` 仍可纯 L0 亚毫秒返回。
3. `test/v4-w2-isotropy-retrieval-ab.test.mjs`：
   - 验证窄圆锥语料下 `softwhite` 相比 `raw` 显著提升正负样本拒答 ROC-AUC 与 Cohen's d，且不劣于 `center`；验证白化矩阵与原始矩阵绝不混算点积。

## DS5 验收门禁

1. 所有 `test/v4-w2-*.test.mjs` 与全量历史测试 0 FAIL（总控在沙箱外实跑确认）。
2. `node tools/bench-isotropy-ab.mjs` 在真实本机 Embedder 下实测输出，验证 ROC-AUC 与 Cohen's d 提升且 Holdout 不跌。
3. `node .githooks/privacy-guard.mjs --check-repo` 通过。
4. 写入中文交付报告 `docs/v4/wave2-report.md`。

## DS6 禁区

- 严禁覆盖/修改原始向量 BLOB；
- 严禁使用裸中心化（`center`）作为生产投影；
- 严禁用未白化查询向量去点积白化文档矩阵（或反之）；
- 绝不引入新 npm 依赖、绝不写本机绝对路径、绝不 git commit / push。
