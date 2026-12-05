# [RFC / 参考提案] 换气（huanqi）向全过程行为监督引擎的 4 项增量扩展

> **定位说明**：这是一份在开发「智能体委员会（`agent-committee`）+ `soul-swarm`」多路并行协作插件时顺手沉淀下来的**设计参考**（配套讨论见 GitHub Issue #40）。这套逻辑目前已经完整、独立地运行在插件侧（纯函数、零外部依赖、不影响主仓核心器官），**不强求合入核心器官**；供主仓按需参考——整套吸纳、挑其中一两条算法搬进 `src/organs/huanqi*.mjs`，或继续留在插件侧都完全没问题。

---

## 一、背景与边界承诺

在多路工程师并发执行长回合编码任务时，我们发现主仓现有的换气器官（`src/organs/huanqi.mjs`）对「纯思考退化 / 尾部周期复读」拦截得非常准，但在多步工具调用场景下，还有几类高频低效运转容易漏网：
- 思考文字本身不重复，但**反复执行完全相同的工具调用**，或连踩 **3 次几乎一样的报错**却换汤不换药地继续试错；
- 没改任何代码就**连续空跑测试**，或者测试早已全绿却一直追加新测试拖着不收尾；
- 连续跑了十几步/好几分钟既不阶段性总结也不汇报，或者回合静默进入 `idle` 却忘记调用交付工具。

我们在扩展时严格遵守了 `src/organs/huanqi.mjs` 的既有工程红线：
1. **沿用原版两条血泪判据**：推理循环仍使用 4-gram `containment >= 0.85` 与 `trailingCycle` 精确周期（要求周期内至少 2 个不同字符以排除 `----` / `====` 分隔线），**绝不拿 `repeatRatio` 当判据**；
2. **只做停滞刹车与结构化提醒，绝不静默篡改记忆、人格或历史帧**；
3. **全部判定封装为纯函数**（输入归一化事件流，输出结构化 `signals + metrics`），零宿主耦合、可直接脱离插件单独测试或复用。

---

## 二、相对原版 `huanqi.mjs` 的 4 项增量扩展

对应纯函数实现见 `plugins/soul-swarm/lib/behavior-watchdog.mjs`，闭环调度见 `plugins/soul-swarm/lib/monitor.mjs`。

### 1. 工具调用死循环 & 同错碰壁（`tool_loop` / `error_loop`）
- **命令/参数归一化（`classifyToolCall`）**：提取 `command / CommandLine / cmd / code / script`，清洗空白与 10–13 位时间戳后生成调用签名；连续 `maxIdenticalToolCalls = 3` 次相同签名即触发 `tool_loop`。
- **相似报错归并（`error_loop`）**：对报错输出剥离耗时（`12ms / 1.4s`）与行列号（`:44:12`）后再算 4-gram `containment`；连续 `maxRepeatedErrors = 3` 次且相邻相似度均 `>= 0.78`（`errorContainmentMin`）时判定陷入死胡同。

### 2. 无意义重复测试探测（`redundant_testing`，3 种子模式）
明确区分**正常 TDD（改代码 → 跑测试 → 改代码 → 跑测试，绝不误报）**与三类空转：
- `test_without_edit`：未发生任何写文件操作时，连续 `>= 2` 次重复跑同一测试命令，或连续 `>= 3` 次运行测试命令；
- `over_testing_after_pass`：测试已经全绿且未再改代码，仍继续追加 `>= 2` 轮额外测试而不提交/收尾；
- `repeated_test_failure`：即便每次小改了无关代码，但连续 `>= 3` 次测试失败且报错 4-gram 相似度 `>= 0.78`，提示立即停止盲试并上报卡点。

### 3. 迭代节奏审查 & 静默停工（`cadence_overdue` / `silent_idle`）
- **步数 / 时长节奏审查**：超过 `maxStepsWithoutReport = 15` 步（或运行 `>= 5` 分钟且已走 `>= 4` 步）未阶段性收口时提醒汇报；
- **活跃写操作宽限（`activeWriteStepBonus = 5`）**：若当前窗口内存在真实写文件动作（`writeCallsInWindow > 0`），自动多给 5 步缓冲，避免打断正在正常落盘和自测的回合；
- **静默停工（`silent_idle`）**：宿主探活已变为 `idle` 超过宽限期（`10s`）但未调用汇报工具时发出高优提醒。

### 4. 渐进式冷却干预闭环（不搞一刀切早杀）
在 `monitor.mjs` 中配合三段渐进策略：
1. **冷却防刷屏**：两次提醒之间至少间隔 `cooldownMs = 60s` 且推进 `cooldownMinSteps = 3` 步；
2. **先温和轻推（`steer / followup`）**：通过 `buildSupervisionPrompt` 注入结构化检查点提醒（指出具体触发维度与证据，要求立刻收口或上报阻塞）；
3. **超限再刹车（`maxNudges = 2`）**：连续两次提醒仍无改善时，才触发 `breakTurn` 中断当前回合并升级处理。

---

## 三、参考实现与离线回归验证

相关文件位于本分支插件目录中（零第三方依赖，可单独运行验证）：
- 核心纯函数引擎：`plugins/soul-swarm/lib/behavior-watchdog.mjs`
  - 入口函数：`inspectEngineerTrace(...)`、`classifyToolCall(...)`、`classifyToolOutput(...)`、`buildSupervisionPrompt(...)`、`trailingCycle(...)`、`containment(...)`
- 冷却与渐进闭环：`plugins/soul-swarm/lib/monitor.mjs`
- 专项边界单测（6 组用例）：`plugins/test/watchdog.test.mjs`
  - 覆盖：正常分隔线不误报 / 精确周期与推理循环命中 / 正常 `edit -> test` TDD 不误报 / 3 类无意义重复测试命中 / 节奏审查与写操作宽限 / `steer -> cooldown -> 2nd nudge -> breakTurn` 完整闭环。

本地验证命令：
```bash
node --test plugins/test/watchdog.test.mjs
```

---

## 四、给主仓的采纳建议（完全开放）

- **轻量借鉴**：如果主仓原生 Harness（`src/agent/loop.mjs` + `src/organs/huanqi*.mjs`）想减少「同错碰壁 / 空跑测试」消耗，可直接按需摘取 `classifyToolCall`、`classifyToolOutput` 与 `redundant_testing` / `error_loop` 几个纯函数；
- **保持现状**：如果希望主仓换气维持极简的纯文本/思考停滞边界，这套五维引擎留在 `soul-swarm` 插件侧独立演进也完全自洽；
- 如需将其中几项算法进一步抽成独立模块合入 `src/organs/`，在 Issue #40 或 PR 评论区告知即可，我们随时配合整理。
