# AgentSoul v3.0.1 发布说明（2026-12-11）

> **AgentSoul v3.0.1** 为 `v3.0.0` 的快速稳定补丁，核心修复桌面端与 Web 端「🧬 神经观测台 v3」点击「**离线 6 代进化**」时的报错问题，并同步验证第三方公开长文本基准 `hive-memory-bench` 实测基线。

---

## 修复与改进

- **彻底修复 Darwin-ECHO「离线 6 代进化」报错 `runEvolutionCycle requires evaluateGenomeFn`**：
  - 新增 100% 纯 `src/db/` 自包含默认基因组评测器 [`src/memory/darwin-evaluator.mjs`](src/memory/darwin-evaluator.mjs)（零开发工具静态依赖，彻底避免便携版环境 `ERR_MODULE_NOT_FOUND`）；
  - 双源自动切换：仓库环境存在完整 80 题 `test/fixtures/echo-golden-benchmark.json` 时自动走 80 题评测；便携分发包未携带测试夹具时自动切换内置 5 类经典记忆考题（精确符号 / 旧事实废止 / 否定约束 / 2-Hop 多跳 / 负样本弃权），100% 离线真跑；
  - 接入 [`src/memory/echo-kernel.mjs`](src/memory/echo-kernel.mjs) 的 `evolveNow()` 并自动传入 `evaluateGenomeFn` 与 `selectJudgeCasesFn`，运行结束后自动清理临时沙盒数据库零残留。
- **实测验收**：
  - `POST /api/echo/darwin/evolve` 生产端实测 `200 OK`（`ok: true`, `promoted: true`, 80 题客观适应度提升 `+2.043`）；
  - Desktop Rust `cargo test --offline` **325/325 PASS（0 warnings）**、`AgentSoulNative.exe v3.0.1 --self-check` 退出码 `0`、`tools/ui-design-gate.mjs` **PASS（0 fail, 0 warn）**、`tools/make-dist.mjs` 全包隐私与 ESM 导入闭环校验通过。
