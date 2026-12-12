# AgentSoul v4.0 Wave 0 独立审计

在 `v4-dev` 工作树上核对 `wave0-dev-spec.md`、`wave0-report.md`、未提交差异和 DS4 的三个新测试。使用 Windows 和 Node v22.22.2，仅对临时 SQLite 库、合成会话及替身模型运行测试。审计新增本报告和三个测试文件，未改动源码或既有测试，未提交或推送。其他未跟踪的 v4 设计文档未归入 Wave 0 交付范围。

共确认 **0 项 P0、8 项 P1、1 项 P2**。三个审计文件共复现 10 个失败断言，其中两个向量用例对应同一项缺陷。工具结果错配和缺失均发生在请求投影中，未证实持久帧丢失或真实服务返回 HTTP 400。

## 已证实的问题

### A1 · P1 · 事务回退同步等待向量分库锁，并遗留 Windows 文件句柄

- **证据**　`src/db/echo-query-worker.mjs:91–97` 遇原连接事务时退出 worker 分发。`src/db/echo-hybrid-search.mjs:3310–3323` 的零忙等待只覆盖已有的连接。`src/db/echo-hybrid-search.mjs:1029–1042` 自动发现分库后以默认超时打开。`src/db/vectors-store.mjs:226–235` 先开连接，再调用配置逻辑，配置抛错时未关连接。被内层捕获的忙锁不会走空召回降级。
- **失败测试**　`test/v4-w0-audit-worker.test.mjs:120`「事务内 L1 遇分库锁时及时降级并释放 Windows 文件句柄」。元库事务和分库独占锁同时保持。TAP 摘录为 `50 ms 定时器实际耗时 7429.8 ms，清理结果 EBUSY`。实际 `{ timely: false, reason: null, cleanupError: 'EBUSY', items: 1 }`，预期及时返回 `ECHO_QUERY_BUSY`、零条目且能删除临时库。
- **建议**　在事务回退开始时一次性解析并显式传递分库连接，在第一次读取日志模式前设置零忙等待。连接配置失败时关闭连接，再把锁错误送往统一降级分支。无事务的 worker 路径也应复用显式分库连接和短超时，避免内部重新打开。

### A2 · P1 · `recall()` 冷启动仍在主线程加载并构建整张 L0 账本索引

- **证据**　`src/memory/echo-kernel.mjs:673–696`、`1067–1089` 在主线程读事务内初始化或刷新 L0。`src/db/echo-reflex.mjs:576–605` 同步读取废止关系和整个 `mo_ledger`，随后在同一个任务中处理各行。零忙等待只约束 SQLite 锁等待。
- **失败测试**　`test/v4-w0-audit-worker.test.mjs:151`「冷启动 L0 加载长账本时主线程定时器不应停转」。无竞争的 10 万条合成账本上，TAP 报 `50 ms 定时器实际耗时 1799.1 ms`，违反测试的 200 ms 上限。这个数值来自合成账本，生产账本耗时未测。
- **建议**　把冷读和索引构建移到 worker。也可在回合之外提前构建并异步刷新不可变索引，回合只读上一次完整版本。冷启动尚无索引时，回合应能继续或有界降级。

### A3 · P1 · worker 超时取消后仍可发出无人应答的模型回调

- **证据**　`src/db/echo-query-worker.mjs:50–56`、`74–82`、`114–118` 先删除主线程的待处理请求，之后忽略该 ID 的回调。worker 在 `129–141` 只拒绝当时存在的回调，没有保存请求已取消的状态。`src/db/echo-hybrid-search.mjs:1227–1229`、`1323–1327` 接住嵌入错误并继续，`3497` 可能发起精排。新的精排 Promise 可一直待定，使 `src/db/echo-query-worker.mjs:183–185` 的关库逻辑无法到达。
- **失败测试**　`test/v4-w0-audit-worker.test.mjs:32`「worker 超时取消嵌入后不得再向主线程请求精排」。测试加速触发实际 15 秒计时器的回调，使用真实 worker。主线程已记录 `ECHO_QUERY_TIMEOUT` 并返回空召回，随后继续收到同一请求的 `rerank` 消息。TAP 报 `actual: 'rerank'`。测试在清理时显式终止该 worker。
- **建议**　给 worker 请求维护持续的取消状态。取消时拒绝已有回调并禁止新回调，在嵌入、精排、后续查询和原文水合之间检查取消并走 `finally`。对无法中断的同步任务设独立回收机制，避免让其他请求随同一个失效任务堆积。

### A4 · P1 · 用户中止回合时仍须等待召回

- **证据**　`src/agent/loop.mjs:1530–1554` 直接等待 `recall()`，未传本轮 `signal`。下一次发送前中止检查在 `2059–2062`。`src/memory/echo-kernel.mjs:782–793` 的入口和 `src/db/echo-query-worker.mjs:91–122` 的请求分发也没有消费该信号。worker 的 15 秒上限限制了部分等待，模型加载和不走 worker 的路径不受该计时器约束。
- **失败测试**　`test/v4-w0-audit-worker.test.mjs:80`「回合中止在慢嵌入期间也须结束且不得发起 LLM 请求」。真实 `AgentLoop` 和召回 kernel 已进入嵌入后触发中止，250 ms 后实际为 `'still awaiting recall'`，预期 `'turn ended'`。释放替身嵌入后回合才结束，期间 LLM 请求数为零。
- **建议**　把回合信号传给模型选择、召回和 worker。在中止时立即结束回合的等待，按 A3 的请求级机制清理后台任务，并移除中止监听器。若修改 `loop.mjs` 的召回调用，先扩展 DS3 授权。

### A5 · P1 · 向量 BLOB 同长改写可通过冷快照和增量前缀校验

- **证据**　`src/db/echo-vector-cache.mjs:161–190` 对窗口摘要列和 BLOB 长度做哈希，BLOB 同长改写且摘要未更新时哈希输入不变。`368` 复用冷快照，`404–408`、`554–564` 用同一指纹认可增量前缀。`919` 的载荷哈希能发现快照文件自身损坏，无法验证库里的现存字节。这是指纹覆盖缺口，无需构造 SHA-256 碰撞。
- **失败测试**　`test/v4-w0-audit-vector-cache.test.mjs:72`「同长度 BLOB 原位改写且摘要未更新时冷快照须失效」和 `:87`「快照增量拼接不能保留已原位改写的旧前缀」。两个用例清空热缓存，交换两条 512 维 BLOB，第二个用例再追加一行。两次实际首门牌均为 `log:audit-fixture#seq=1`，当前严格重建均返回 `log:audit-fixture#seq=2`。
- **建议**　为 `(source, modelKey)` 建立由数据库维护且覆盖窗口新增、更新和删除的修订号，确保写入 BLOB、摘要与修订号处于同一事务。对于无法保证版本可信的旧库或外部改写路径，变动后拒绝增量复用，在 worker 用块哈希或批量字节比较复验。只比较载荷哈希无法解决此问题。

### A6 · P1 · 热矩阵在 TTL 内会继续返回已删除窗口

- **证据**　`src/db/echo-vector-cache.mjs:312–336` 的热缓存命中只看窗口修订号、源代际和时间，在计算行指纹前即可直接返回。独立写连接删除窗口时，如果未同时修改辅助状态，已删除向量可保留至默认 30 秒 TTL 到期。这个快速路径是遗留缺口，长驻 worker 会复用它。
- **失败测试**　`test/v4-w0-audit-vector-cache.test.mjs:102`「长驻矩阵须在另一 SQLite 连接删除窗口后立即刷新」。删除成功且 SQL 行数已是 `1`。缓存的窗口词序实际为 `[0, 1]`，预期 `[1]`。
- **建议**　TTL 内也须核对可靠的提交变动标记。持久连接可用本连接的 `PRAGMA data_version` 捕获其他连接的写入，并另外处理本连接修改。跨连接或磁盘快照需要可比较的数据库修订标记。发现变化后只校验本次查询的源与模型组合。

### B1 · P1 · 缺结果的无步号调用吞并下一步骤，第二段推理丢失

- **证据**　`src/agent/loop.mjs:1139–1177`、`2408–2414` 的实际持久帧没有 `step`。`src/agent/context-manager.mjs:2142–2145` 只要上一组还挂着未完成调用，就把同回合下一调用归入旧组。`2164–2166` 仅保留第一个推理载荷，后续正文与所属调用分离。
- **失败测试**　`test/v4-w0-audit-tool-protocol.test.mjs:18`「缺失旧批次结果时保留下一批的助手正文、调用和各自推理」。OpenAI 消息实际为 `读取入口 → [first, second], first thought`，以及 `现在读取配置 → 无调用、无推理`。预期两个助手消息分别携带 `[first] / first thought` 和 `[second] / second thought`。
- **建议**　为新写入的助手、调用、结果记录同一个稳定批次标识。旧帧先根据明确批大小、结果和可用的步骤元数据确定归属，避免仅靠未完成状态跨助手步骤扩组。对于确实无法消歧的历史，保留正文顺序并在原步骤补结果。持久帧变动须先扩展 `loop.mjs` 的 DS3 授权。

### B2 · P1 · 复用调用 ID 时错移第一步的折叠结果并丢弃第二步真实结果

- **证据**　`src/agent/context-manager.mjs:1880–1898` 只按 `tool_call_id` 保存当前 owner。后一步复用相同 ID 会覆盖前一步。`2170–2173` 丢弃结果帧的 `turnId` 和 `step`，使两条可区分的结果变成一个匹配键。
- **失败测试**　`test/v4-w0-audit-tool-protocol.test.mjs:39`「跨步骤复用调用 ID 时按帧步骤匹配真实结果与折叠指针」。实际结果为 `['[tool result unavailable]', '[TOOL_REF v4log:fixture#seq=3]']`，预期 `['[TOOL_REF v4log:fixture#seq=3]', '步骤二结果']`。日志为 `missing=1, orphaned=1`，尽管两个结果帧齐全。
- **建议**　在帧投影阶段用 `(turnId, step, callId)` 完成归属，再转换为供应商消息。发送前校验应以各自的助手调用块为单位。兼容老历史的搜索策略应保留不同批次的候选，并允许明确归属优先，避免 ID 相同就覆盖。

### B3 · P2 · 发送前补结果未纳入上下文预算

- **证据**　`src/agent/context-manager.mjs:2424–2429`、`2523–2533` 在修复前计算并裁剪预算，`2753–2755` 也用这份正文计算前缀指纹。`src/agent/loop.mjs:1313` 才补结果或移除孤儿。
- **失败测试**　`test/v4-w0-audit-tool-protocol.test.mjs:52`「工具修复须计入可裁剪历史的发送预算」。使用项目自身的估算器测量，TAP 报 `发送 2598 token，预算 2582 token，旧轮可整轮裁剪`。未实测服务端上下文溢出。
- **建议**　从用于折叠、预算和前缀指纹的正文中先清除孤儿并为合成结果计费。发出前保留一次幂等校验。如果该校验仍改变正文，重新核对预算和指纹。

## 测试、交付边界与未证实项

- DS4 原有三文件独立于审计断言合并重跑，`15 pass / 0 fail`。原锁测试验证了元库和完整 `recall()` 的已有分库入口，事务回退和超时竞态由本次审计新增用例验证。
- W0-C 的三个指定用例、现有 DeepSeek 同轮推理用例和默认缓存策略检查点用例定向重跑，`5 pass / 0 fail`。两处折叠测试把配置锁在原断言要求的 `turn-fold`，指针、生命周期和磁盘检查仍在。图像测试把丢图行为放在关闭粘滞模式，默认模式另核对完整 content parts。未证实放宽或删除原有行为断言。
- `test/v4-w0-vector-cache-fingerprint.test.mjs:69–71` 的所谓旧路径基线实际运行当前工作树的严格分支。`:147–148` 的改写夹具同时更新摘要。现有对拍只能覆盖该夹具与当前严格分支，不能证明 Wave 0 前后生产等价。相同摘要的反例已计入 A5，跨版本生产门牌差异仍为 **unproven**。
- 跨维度串用、图片锚点错移、正常重放的修复非幂等及真实 OpenAI / DeepSeek 400 均为 **unproven**。缺结果引起的推理丢失及折叠指针错位分别由 B1 和 B2 证明。实际生产 WAL 检查点争用和真实模型延迟为 **unproven**。
- 核对了已跟踪改动路径，未发现新增 npm 依赖、触碰只读源码路径或修改 Darwin、fitness 或 genome 逻辑。对改动和未跟踪文件调用守卫的通用扫描函数，未发现密钥样式、用户目录或未脱敏 ID。其他未跟踪设计文档的归属来源为 **unproven**，不据此认定 DS6 违规。未读取生产数据库、DPAPI 或配置密钥。
- 原样执行 `node --test test/*.test.mjs`，149 个测试文件的子进程均报 `spawn EPERM`，包含三个审计文件。`node .githooks/privacy-guard.mjs --check-repo` 报 `spawnSync git EPERM`。两个原样 DS5 门禁在本环境未通过，不能据此判断项目全量结果。本次没有重新逐文件执行全量替代门禁。

## 复跑审计测试

```powershell
node --experimental-test-isolation=none --test test/v4-w0-audit-tool-protocol.test.mjs
node --experimental-test-isolation=none --test test/v4-w0-audit-vector-cache.test.mjs
node --experimental-test-isolation=none --test test/v4-w0-audit-worker.test.mjs
```

三个命令分别为 `3 fail`、`3 fail` 和 `4 fail`，均退出 1。摘录省略了本机绝对路径。

AUDIT_VERDICT: REJECT (0 P0/8 P1/1 P2)
