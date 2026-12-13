# AgentSoul v4.0 · Wave 4 交付报告（离线 RSI 引擎、GeneVault 事务仓与独立审计 9 P0 / 5 P1 闭环）

> 日期：2026-12-13  
> 分支：`v4-dev`  
> 依据规格：`docs/v4/wave4-dev-spec.md`、`docs/v4/echo-rsi-design.md`、`docs/v4/v4-arch-ui-blueprint.md`（A5–A6 不变量与本地观测接口契约）

---

## 1. 交付范围与文件清单

### 1.1 核心模块与离线工具
- `src/memory/echo-gene-vault.mjs`：只追加不可变 `GeneVault` 版本仓，支持完整 `RecallSnapshot` 版本束（`versionId, activationEpoch, genomeParams, genomeDigest, geometryFrameId, frameContentHash, modelKey, corpusCompatEpoch, indexEpoch, graphPolicyVersion, fitnessPolicyVersion, schemaVersion, contentSha256`）、SHA-256 哈希链状态日志（`vault-transitions.jsonl`）、跨进程租约护栏单写者锁（`vault-writer.lock` + 写前/提交前租约校验）、强制 `expectedActiveEpoch` CAS、`PREPARE (fsync 永久消费票据 + 持久化 revokeVersionId) → 护栏校验 → 原子 rename → 护栏校验 → COMMIT`、尾行截断自动修复与 `fsync` 严格报错透传（绝不吞 `EIO`/`ENOSPC`）、回滚目标准入校验（仅允许 `gen-0` 基线或经合法 `promote` 晋级的兼容版本）、以及跨实例指针变更自动感知（`stat` 轻量检测）。
- `src/memory/darwin-search.mjs`：纯离线确定性提案器家族（禁用 `Math.random`，显式 PRNG 种子，白名单慢变量严格 ≤ 8 维），实现 `static`、`random_grid`（拉丁超立方）、`scalar_ga`、`qutrit_qiea`（$O(N)$ 乘积态 + 符号安全 SO(3) Givens 旋转门 + A6 仿射概率底噪 $p_i = f + (1 - 3f)q_i$，$0.02 \le f < 1/3$ + 每步归一化校验）、`sep_cma_es`（正对角方差下限 `MIN_CMA_DIAG_C = 1e-3` 与步长边界 `[0.02, 0.55]` 防零方差吸收态）与 `map_elites`（二维外部任务特征档案 `budgetTier × queryProfile` 与候选基因解耦、小样本格子回退 `static`、`freeze()` 后深冻结且只返回冻结克隆副本、在线刷新硬抛错）；诚实分列 `uniqueEvaluations`（实际评测次）、`attemptedProposals` 与 `cacheHits`。
- `tools/echo-rsi-merge-gate.mjs`：独立离线合并门禁，自动调用 Wave 1 `tools/echo-rsi-audit-splits.mjs` 验 0 泄漏，绝不自动伪造 `onnx` / `external_verified` 来源（缺省或未验证来源直接 `UNVERIFIED_PROVENANCE`），复用 Wave 1 合成指纹/NFKC 零宽去噪检测器硬拒合成基准与已知合成指纹（`REJECT: SYNTHETIC_NOT_ELIGIBLE`），彻底忽略/钳制不可信提案自带的 `policy` 放水字段，配对样本不足（`ci === null`）按 fail-closed 拒签（`INSUFFICIENT_PAIRED_SAMPLES`），全部通过后使用必需签名密钥签发确定性 `ticketId` + 全字段绑定（`ticketId, versionId, genomeDigest, candidateSha256, frameId, frameContentHash, modelKey, approver, issuedAt, expiresAt, corpusCompatEpoch, policyDigest, provenanceDigest`）的 HMAC-SHA256 单次消费 `releaseTicket`。
- `tools/echo-rsi-shadow.mjs`：纯只读离线影子对照框架（不写库、不改指针），输出逐题差异、P50/P95/P99 延迟、弃权率漂移与分项回归摘要。
- `tools/echo-rsi-rollback-drill.mjs`：9 类对抗故障注入 × 100 次安全回滚演练脚本。
- `tools/echo-rsi-ablation.mjs`：严格 A6 反数据窥探消融脚本（多种子仅在 `devSearch` 搜索与 `devValidation` 择优，每方法仅冻结 1 个最终候选进入 `holdout` 单次盲审，按 `devValidation` + 简洁优先生成推荐，`holdout` 仅作一次性终审不用于挑冠军）。

### 1.2 接线与观测接口
- `src/db/echo-evolution.mjs`：保留 Wave 1 全部 HMAC 与防合成测试契约，新增 `detectKnownSyntheticData()` 共享合成指纹检测器及 `openEvolutionGeneVault`、`promoteGenomeWithVault`、`rollbackGenomeWithVault`。
- `src/memory/echo-kernel.mjs`：`recall()` 入口在首个异步操作前深拷贝并冻结真实几何帧（计算实际数值内容 `frameContentHash`），绑定不可变 `RecallSnapshot` 并显式透传至检索与二审精排，确保整轮召回零混读；对全部观测输出执行路径/向量/原始片段脱敏。
- `src/web/echo-query-http.mjs`：新增 6 条蓝图路由（`GET /api/echo/vault/{status,history,proposals}`、`GET /api/echo/isotropy/status`、`POST /api/echo/vault/{approve,rollback}`），默认 fail-closed 鉴权（缺失 `deps.auth` 直接 401，写接口永不免鉴权），强制校验正整数 `expectedActiveEpoch` CAS 与明确本地人工确认。

---

## 2. 独立对抗审计 9 P0 / 5 P1 修复对照

| 编号 | 问题摘要 | 修复位置与验证 |
|---|---|---|
| **P0-01** | 回滚可绕过发布门禁切向 `candidate`/`failed` 版本 | `echo-gene-vault.mjs` `rollback()` 仅放行 `gen-0` 或已合法 `promote` 版本；HTTP 返回 `422 ROLLBACK_TARGET_UNAPPROVED`；`v4-w4-gene-vault.test.mjs` + `v4-w4-integration.test.mjs` 回归覆盖 |
| **P0-02** | 发布票缺少强制鉴权与全字段绑定 | `verifyReleaseTicketIntegrity()` 无密钥/校验器 fail-closed（`TICKET_VERIFIER_REQUIRED`）；HMAC 绑定全部 12+ 候选/帧/模型/签认/过期/策略/来源字段并逐项强等校验 |
| **P0-03** | 合成基准与已知 Wave 1 合成指纹可过门禁并获票 | 禁止自动补全 `onnx`/`external_verified`；`merge-gate` 与 `GeneVault` 共享 `detectKnownSyntheticData()` 硬拒 `createOfflineAblationBenchmark()` 与 Wave 1 已知指纹 |
| **P0-04** | 不可信提案 `policy` 可放宽硬闸且缺失配对 CI 放行 | CLI 完全忽略 `proposal.policy`，`resolveHardPolicy()` 仅允许收紧硬限；缺失/不足配对样本（`ci === null`）fail-closed 返 `INSUFFICIENT_PAIRED_SAMPLES` |
| **P0-05** | `expectedActiveEpoch` 可选、过期锁接管双提交、坏指针回退旧内存代 | `promote()`/`rollback()` 及 HTTP 写接口强制正整数 `expectedActiveEpoch`；锁内先恢复并重读磁盘；指针替换前与提交前双护栏校验 `leaseToken`（失锁返 `WRITER_LOCK_LOST`） |
| **P0-06** | 残缺尾行日志导致票据重放、文件 `fsync EIO` 被静默吞掉 | 锁内写入前截断修复无换行/损坏尾行；`fsyncFileStrict()` 透传 `EIO`/`ENOSPC` 并清理失败锁文件 |
| **P0-07** | 回滚崩溃恢复丢失 `revokeCurrent` 语义 | `rollback_prepare` 持久化 `revokeCurrent` 与 `revokeVersionId`，崩溃前滚恢复原子重放撤销与激活，保证全局单 `active` |
| **P0-08** | `RecallSnapshot` 未冻结隔离真实几何帧数据 | `echo-kernel.mjs` 入口深拷贝 `mu`/`eigvals`/`eigvecs`/`alpha` 并计算真实数值 `frameContentHash`，透传冻结 `frameSnapshot` 与 `indexEpoch` |
| **P0-09** | 多种子消融多次碰 `holdout`、按 `holdout` 排序、重复门禁签不同票 ID | 每方法跨种子在 `devValidation` 冻结唯一最终候选（`holdoutEvaluationsPerMethod === 1`、`uniqueHoldoutCandidateDigestsPerMethod === 1`），推荐严格由预留出指标决定，`ticketId` 按绑定摘要确定性生成防重放 |
| **P1-01** | `deps.auth` 缺失时默认放行新路由 | 6 条新路由引入 `checkVaultAuth()` fail-closed 401；写接口强制要求鉴权校验器，只读仅在显式 `allowLocalUnauthenticatedReadOnly=true` 时放行 |
| **P1-02** | 观测响应未过滤路径/向量/原始片段 | `echo-kernel.mjs` 严格过滤 `splitFingerprints` 仅留 64-hex 摘要，并对 `reason`/`actor`/`modelKey` 脱敏路径与数值向量 |
| **P1-03** | 多实例指针切换后旧实例快照陈旧 | `getActiveSnapshot()`/`acquireReadSnapshot()` 轻量校验 `active-pointer.json` `stat`（`mtimeMs/size/ino`）即时无感刷新，同时在途快照保持冻结 |
| **P1-04** | MAP-Elites 冻结后返回对象可变且特征取自候选基因 | `freeze()` 深冻结内部状态并仅返回深冻结副本；行为格坐标改由外部任务特征 `selectExternalTaskDescriptor` 驱动，与基因向量解耦 |
| **P1-05** | 缓存命中虚增 `evaluationsUsed` 导致预算失真 | 显式区分 `uniqueEvaluations`（实际调用评测器次数）、`attemptedProposals` 与 `cacheHits`，等预算按真实评测次计费 |

---

## 3. 实测验证结果

### 3.1 单元测试与对抗回归矩阵
命令：`node --test test/v4-w4-gene-vault.test.mjs test/v4-w4-darwin-search-and-gate.test.mjs test/v4-w4-ablation-repro.test.mjs test/v4-w4-integration.test.mjs test/v4-w1-audit-fixes.test.mjs test/v4-w1-rsi-no-self-feedback.test.mjs test/v321-darwin-weekly-persistence.test.mjs`
- **结果：35/35 PASS，0 FAIL**（耗时 `11,242.09 ms`）：
  - Wave 4 全部 4 套测试（含全部 9 P0 / 5 P1 专项对抗回归）：**13/13 PASS**
  - Wave 1 全部审计与防自反馈测试：**17/17 PASS**
  - Darwin 持久化调度回归：**5/5 PASS**

### 3.2 100 次 9 场景对抗故障注入与安全回滚演练
命令：`node tools/echo-rsi-rollback-drill.mjs --runs=100`

| 指标 | 实测值 | 门禁要求 | 结果 |
|---|---:|---:|:---:|
| 总演练次数 / 通过次数 | 100 / 100 | ≥ 100 且 100% 通过 | PASS |
| 回滚耗时（min / P50 / P95 / max） | 32.232 / 63.293 / 133.118 / 301.730 ms | 单次 ≤ 60,000 ms | PASS |
| 并发读混读次数（`mixedReads`） | 0 | 0 | PASS |
| 受保护原话丢失（`protectedVerbatimLost`） | 0 | 0 | PASS |
| 人签《墨》丢失（`signedLedgerLost`） | 0 | 0 | PASS |
| 只追加日志违例（`appendOnlyViolations`） | 0 | 0 | PASS |

分场景统计（全部 9 类 100% 通过）：
- `half_written_temp_file`：12/12（max `150.125 ms`）
- `corrupted_active_pointer`：11/11（max `84.859 ms`）
- `tampered_version_sha256`：11/11（max `73.676 ms`）
- `incompatible_corpus_epoch`：11/11（max `92.996 ms`）
- `concurrent_read_race`：11/11（max `236.904 ms`）
- `stale_lock_takeover_fence`：11/11（max `293.020 ms`）
- `trailing_partial_journal_before_prepare`：11/11（max `301.730 ms`）
- `rollback_revoke_crash_recovery`：11/11（max `297.469 ms`）
- `frame_hash_non_mixing`：11/11（max `59.367 ms`）

### 3.3 严格 A6 反窥探等预算消融实测（5 种子 × 预算 40）
命令：`node tools/echo-rsi-ablation.mjs --seeds=5 --budget=40`  
种子：`[101, 118, 135, 152, 169]`，`selectionCriterion = pre_holdout_dev_validation_plus_simplicity`，`antiSnoopingVerified = true`，`splitAuditOk = true`，`eligibleForProductionTicket = false`。  
静态基线分：`devSearch = 58.4008`，`devValidation = 58.4008`，`holdout = 60.6508`。  
每方法仅提交 **1 个** 冻结候选进行 **1 次** `holdout` 盲审（`holdoutEvaluationsPerMethod = 1`，`uniqueHoldoutCandidateDigestsPerMethod = 1`）：

| 方法 | 角色 | 真实评测次 / 尝试次 / 缓存命中 | DevSearch (`mean ± std`) | DevValidation (`mean ± std`) | Holdout 单次盲审分 (Δ vs Static) | Holdout 配对 CI 下界 | 均单次耗时 |
|---|---|---:|---:|---:|---:|---:|---:|
| `static` | 冻结基线 | 1 / 1 / 0 | 58.40 ± 0.00 | 58.40 ± 0.00 | 60.65 (+0.00) | 0.00 | 2.743 ms |
| `random_grid` | 拉丁超立方基线 | 40 / 40 / 0 | 95.23 ± 2.45 | 95.68 ± 2.50 | 96.80 (+36.15) | +9.46 | 1.669 ms |
| `scalar_ga` | 标量遗传算法 | 40 / 40 / 0 | 84.56 ± 11.17 | 84.56 ± 11.17 | 96.80 (+36.15) | +9.46 | 1.200 ms |
| `qutrit_qiea` | 三能级乘积态 QIEA | 40 / 40.2 / 0.2 | 76.40 ± 0.00 | 76.40 ± 0.00 | 76.40 (+15.75) | +3.63 | 1.073 ms |
| `sep_cma_es` | 对角协方差 CMA-ES | 40 / 40 / 0 | 86.50 ± 9.90 | 86.50 ± 9.90 | 97.20 (+36.55) | +9.94 | 1.270 ms |
| `map_elites` | 离线外部任务档案 | 40 / 40 / 0 | 88.67 ± 10.18 | 89.12 ± 10.55 | 96.80 (+36.15) | +9.46 | 0.978 ms |

---

## 4. 诚实结论与边界披露

1. **小预算消融结论**：按预留出 `devValidation` 均值与简洁优先原则，在 `budget = 40` 下 `random_grid`（`95.68 ± 2.50`）领先其余方法，其唯一冻结候选一次性通过 `holdout` 盲审（`96.80`，Δ `+36.15`，98.33% 单侧配对下界 `+9.46`）。`qutrit_qiea`、`sep_cma_es` 与 `map_elites` 继续保留在离线实验模块中，待真实外部非合成语料与更高预算验证具备预注册显著增益后再评估晋级。
2. **生产票禁区重申**：内置离线仿真基准标记 `isSyntheticFixture = true` 且文本带诊断探针特征，`merge-gate` 与 `GeneVault` 均会硬拒其生成或消费生产发布票。
3. **隐私与安全门禁**：全部 14 个 Wave 4 文件通过 `.githooks/privacy-guard.mjs --check-dir --check-ids` 检查（0 命中、UTF-8 无 BOM、零 `Math.random` 代码调用）。
