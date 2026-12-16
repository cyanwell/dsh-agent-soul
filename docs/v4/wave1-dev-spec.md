# AgentSoul v4.0 · Wave 1 Dev Spec（可证明性补齐 + RSI 地基 M1/M2）

spec_approved: yes (lead / maintainer 授权, 2026-12-12)
branch: v4-dev
round_limit: 3
prerequisite: Wave 0 审计通过并合入 v4-dev

## DS1 目标

补齐 v3.3.0 外部测评暴露的“验证体系两极分化”短板，并落地 `docs/v4/echo-rsi-design.md` 的 M1（切断自指反馈、封住未签发布）与 M2（防泄漏分区审计工具）。本波次不引入新检索算法（软白化几何与 dSB 留到 Wave 2 / Wave 3），确保基线数字先 100% 真实、可复算、无自指污染。

## DS2 交付项与硬要求

### W1-A：可证明性四件套（消灭“只有文字没有脚本”）

1. **三进制延迟实测（`tools/bench-ternary-recall.mjs`）**：
   - 新增真实分阶段延迟统计：`stage0Ms`（三进制粗排）、`stage1Ms`（浮点精算重排）、`e2eMs`（端到端），输出 P50 / P95 / P99 与相对纯浮点扫描的加速比（`speedup`），写入输出 JSON 与控制台汇总。
   - 保持现有 `--track=a/b`、合成库与 Leave-Session-Out 行为 100% 兼容。
2. **80 题金标升级真 Embedder + 语料规模曲线（`tools/echo-golden-benchmark.mjs`）**：
   - 新增 `--embedder=real|auto|synthetic` 与 `--scale-curve=1,10,30`（分别注入 0× / 9× / 29× 真实风格干扰语料，测出 `×1 / ×10 / ×30` 的 Recall@5、MRR@10、弃权率与 P95 衰减曲线）。
   - `--embedder=auto` 优先加载本机已安装的真实 ONNX Embedder（`bge-small-zh` 或 `qwen3`），找不到时**显式标红警告 `[DIAGNOSTIC_SYNTHETIC_EMBEDDER]`**，且严禁将合成哈希向量成绩标记为生产认证分数。
   - Legacy 对照基线同步支持与候选使用**同一个真实 Embedder**（消灭“拿 128 维 sha256 假向量当对手”的口径偏斜）。
3. **换气 v3.1 前缀复用率可复算脚本（`tools/bench-huanqi-prefix-reuse.mjs`）**：
   - 确定性回放 10 轮带多工具大输出的真实结构会话，分别跑 `turn-fold` 基线与 `cache-aware-turn-fold`（v3.1 默认），逐轮计算前缀逐字节公共前缀比率（`prefixReuseRatio`）、缓存命中估算、折叠次数与门牌回查 100% 无损校验，打印表格并支持 `--json-out`。
4. **公开基准复现入口收编与 `CHANGELOG.md` 对齐**：
   - 在 `tools/bench-public-runner.mjs` 统一封装 `hive-memory-bench` / `LoCoMo` / `LongMemEval_S` 复现 CLI 入口（支持本地已下载题库路径参数，零硬编码本机绝对路径，强制校验 Zero-Override 与写入分档 `local_zero_llm` vs `cloud_light_extract`）。
   - 补齐 `CHANGELOG.md` 连续两版的断更记录（3.2.0、3.3.0 及 4.0.0-dev 节）。

### W1-B：RSI 地基 M1（切断自指反馈 + 封堵未签发布）

依据 `docs/v4/echo-rsi-design.md` 第 1、3.5、5 节实证：
1. **切断两条自指写路径**：
   - `src/agent/loop.mjs` / `src/memory/echo-kernel.mjs`：`observeOutcome()` 默认进入**只读诊断模式（`diagnosticOnly: true`）**——记录采纳/忽略观测至独立诊断表或诊断缓冲，**禁止**修改任何记忆的 `fitness` 排名乘子、禁止自动晋升 L0、禁止自动沉降 L2；
   - `src/db/echo-graph-hmm.mjs` / `src/organs/hmm-active-dispatcher.mjs`：`evaluateImplicitAdoption()` 默认不修改图边权（`edgeReinforceDelta`）、不修改持久化 `calls` 与持久化阻尼（`gdamp`），改为仅输出诊断记录；仅当调用方携带显式、经认证的人工操作标记（`verifiedHumanAction: true`，如人工 pin/wake/dormant 或人签《墨》）时才允许落库更新。
   - 历史已写入的 `fitness` / 隐式边权在检索默认路径下视为“只读旧档”，提供明确开关（默认 `useLegacyImplicitFitness: false`），确保线上排序零自指污染且可做 A/B 对照回放。
2. **封堵未签认的自动基因发布**：
   - `src/db/echo-evolution.mjs`、`src/memory/echo-kernel.mjs`、`tools/darwin-echo-evolve.mjs`、`src/web/echo-query-http.mjs`：
     - 任何离线/定时/CLI/HTTP 进化运行默认只生成**候选提案文件（`proposal`）**，不再自动覆盖活跃 `echo-genome.json`；
     - 只有提供完整外部门禁票据 + 主体签认标记（`promoteApproved: true` + `approvalSource`）才允许切换活跃基因，且拒绝合成夹具 / 合成 Embedder 产出的提案进入活跃区；
     - 修正 `checkHardRegression` 默认宽松容忍（不再默认允许单项掉 5pp、误弃权涨 3pp）。
3. **新增审计脚本 `tools/echo-rsi-feedback-audit.mjs`**：
   - 回放 ≥ 1,000 模拟回合（含正常引用、否定引用、无词面改写、无引用四类），断言内部助手回复导致的记忆权重写入 = 0、图边权写入 = 0、未签认自动基因切换 = 0、原始门牌保留率 = 100%。

### W1-C：RSI 地基 M2（防泄漏分区校验工具）

- 新增 `tools/echo-rsi-audit-splits.mjs`：
  - 输入任意评测数据集（dev / holdout / forward / adversarial JSON），执行：
    1. 会话/文档连通分量 Leave-Session-Out 交叉检查；
    2. UTF-8 NFKC 规范化精确指纹查重；
    3. 字符 5-gram MinHash 近重复扫描（Jaccard ≥ 0.80 标出复核）；
    4. 重叠窗（`±2` 窗）与时间前向截点 `T0` 越界检查。
  - 返回严格 JSON 报告，确认违规 > 0 时退出码为 1。

## DS3 文件归属

| 路径 | 归属 |
|---|---|
| `tools/bench-ternary-recall.mjs` | 实现工程师 |
| `tools/echo-golden-benchmark.mjs` | 实现工程师 |
| `tools/bench-huanqi-prefix-reuse.mjs`（新建） | 实现工程师 |
| `tools/bench-public-runner.mjs`（新建） | 实现工程师 |
| `tools/echo-rsi-feedback-audit.mjs`（新建） | 实现工程师 |
| `tools/echo-rsi-audit-splits.mjs`（新建） | 实现工程师 |
| `tools/darwin-echo-evolve.mjs` | 实现工程师 |
| `src/memory/echo-kernel.mjs` | 实现工程师 |
| `src/db/echo-fitness.mjs` | 实现工程师 |
| `src/db/echo-graph.mjs`（Round 2 授权：`useLegacyImplicitFitness=false` 默认中性图排序） | 实现工程师 |
| `src/db/echo-graph-hmm.mjs` | 实现工程师 |
| `src/memory/echo-hygiene.mjs`（Round 2 授权：自净默认不绕过人工确认静默沉降） | 实现工程师 |
| `src/adapters/mcp-tools.mjs`（Round 2 授权：仅限确保模型侧 `acknowledgePush` 默认不带 `verifiedHumanAction`） | 实现工程师 |
| `src/organs/hmm-active-dispatcher.mjs` | 实现工程师 |
| `src/db/echo-evolution.mjs` | 实现工程师 |
| `src/memory/darwin-evaluator.mjs` | 实现工程师 |
| `src/web/echo-query-http.mjs` | 实现工程师 |
| `CHANGELOG.md` | 实现工程师 |
| `test/v4-w1-*.test.mjs`（新建）及受影响的既有测试（仅限因自指默认关闭而需适配显式开关的旧测试，须写明理由） | 实现工程师 |
| `native/**`、`src/aurabot/**`、`src/agent/context-manager.mjs`、`package.json` | ReadOnly |

## DS4 必须新增的测试

1. `test/v4-w1-rsi-no-self-feedback.test.mjs`：验证 `observeOutcome` 与 `evaluateImplicitAdoption` 在默认生产模式下零权重/零边权写回，人工显式动作仍可正常执行；验证未签认与合成 Embedder 提案无法激活活跃基因。
2. `test/v4-w1-split-leak-audit.test.mjs`：构造 ≥ 200 组合成泄漏样本（跨分区同会话、精确重复、5-gram 近重复、重叠窗、未来时间泄漏），断言 `echo-rsi-audit-splits.mjs` 100% 检出并返回非零退出码；干净分集返回 0。
3. `test/v4-w1-benchmarks-repro.test.mjs`：验证 `bench-ternary-recall` 输出延迟字段、`bench-huanqi-prefix-reuse` 输出前缀复用率与无损门牌校验、`echo-golden-benchmark` 正确输出 `--scale-curve` 与合成警告标记。

## DS5 验收门禁

1. 所有新测试与既有全量测试 0 真实失败（本机沙箱外由总控统一复跑验证）。
2. `node tools/echo-rsi-feedback-audit.mjs` 通过（1,000 回合 0 自指写入、0 未签发布）。
3. `node tools/bench-huanqi-prefix-reuse.mjs` 通过并输出实测复用率。
4. `node .githooks/privacy-guard.mjs --check-repo` 通过。
5. 写入中文交付报告 `docs/v4/wave1-report.md`。

## DS6 禁区

- 绝不删除原始日志、绝不修改或清空人签《墨》、绝不引入新 npm 依赖、绝不写本机绝对路径或密钥样式文本、绝不 git commit / push。
