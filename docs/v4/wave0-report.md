# AgentSoul v4.0 Wave 0 交付报告

## 结论

Round 3 修复了独立审计的 A1–A6、B1–B3。三个只读审计文件原样通过全部 10 项，原 DS4 和 W0-C 断言仍通过。原样执行 DS5 的两条命令仍受 Windows 沙箱的子进程限制，替代验证结果见下文。未修改生产数据、Darwin、适应度与基因组逻辑、原生内核、网页、依赖和版本文件。未提交或推送。

## 最终复审核销

| 编号 | 修复与回归证据 |
|---|---|
| P1-1 | 向量目录、单源检索和原文补齐统一向上抛出 SQLite 锁错误。分库在入口探测成功后、嵌入期间加锁，完整召回返回空结果和 `ECHO_QUERY_BUSY`。普通模型错误仍允许词面结果返回。 |
| P1-2 | 旧帧批次一旦达到声明的 `batchSize` 即封口。缺结果的双调用批次后紧接另一双调用批次，两个助手消息各自保留正文、推理和调用，旧组仅补该条缺失结果。 |
| P1-3 | 旧帧的 `turnId` 在投影和发送前校验之间保留为内部元数据。两个回合无用户帧分隔并复用调用 ID 时，新回合结果只归给新回合，旧回合补缺省结果。异回合孤儿结果被丢弃。 |
| P1-4 | 取消确认逾期后停止向旧线程分发新请求，先让旧线程的健康请求完成，再回收线程。测试阻断取消确认，验证并发请求仍成功，新请求走另一线程，旧线程最终退出。 |
| P1-5 | 主线程解析并转发 Rust 三进制端点，工作线程实际请求本地替身端点。热矩阵使用同一在用连接的文件标识和 SQLite 版本交叉校验，无变化时跨工作线程重连复用矩阵。工作线程每个请求都关库，入口只读观察连接在空闲、取消或关闭时释放。测试验证稳定版本跳过 BLOB 哈希，同长度改写、跨连接删除立即生效，查询中途写入会放弃旧版本并重新查一次。 |

```powershell
node --experimental-test-isolation=none --test test/v4-w0-reaudit-fixes.test.mjs test/v4-w0-audit-tool-protocol.test.mjs test/v4-w0-audit-vector-cache.test.mjs test/v4-w0-audit-worker.test.mjs test/v4-w0-tool-call-pairing.test.mjs test/v4-w0-vector-cache-fingerprint.test.mjs test/v4-w0-reflex-nonblocking.test.mjs test/tool-context-protocol.test.mjs test/pr45-hardened-backend.test.mjs
```

```text
# tests 45
# pass 43
# fail 2
```

新增 6 条复审用例、原样 10 条独立审计用例和 16 条 DS4 用例均通过。W0-C 三条原断言单独复跑为 3 通过、0 失败。合并命令的两条失败仍为本沙箱无法启动真实 Rust Domain 5 内核，详见下表。三个只读审计文件修改前后的 SHA-256 相同。

另外复跑了内存总线、卫生治理、Qwen3、向量加固、缓存前缀、Hopfield 和三进制七个相关测试文件（`node --experimental-test-isolation=none --test`），36 通过、3 失败。三条失败仍为两个向量化 CLI 和一个真实 Rust 三进制子进程无法启动。最终补丁及报告的 7 个文件通过 UTF-8 无 BOM 与隐私扫描。

## W0-A · 快照与反射检索

**根因。** 过期窗口快照会从 SQLite 读取旧前缀的所有向量，再用 `DataView.getFloat32` 比较每个元素。窗口校验还会为每个模型读同源词表。混合检索在 Node 主线程执行同步 SQLite 查询，锁等待时回合与定时器一起暂停。Round 1 复测还发现，完整 `recall()` 在到达工作线程前就会同步探测元数据库的日志模式与表结构，自动选模型还能以默认 5000 ms 忙等待重开 `vectors.sqlite`。在独占锁下，Round 1 的临时库完整入口耗时 7390 ms，预先安排的 50 ms 定时器未能在召回结束前触发。

**改动。** 窗口快照按数据库、索引源和模型键隔离，指纹涵盖所选组合的行数、最大词序、维度、坐标、词条定位信息、向量实际字节摘要、源生成号与窗口修订号。快照载荷按字节计算 SHA-256。增量先校验旧前缀的指纹，只把新增向量作为整行 BLOB 返回给矩阵追加逻辑。旧格式在无法验收时回库重建。词级快照保留字节校验，改用 `Buffer.compare`。严格模式保留直接回库构建的语义。向量打分、候选合并和 CRAG 规则未变。

反射弧和只读文件连接的混合检索复用 `echo-query-worker.mjs`，模型嵌入和精排回调仍由持有模型的线程执行。工作线程锁超时设为 20 ms，整次请求另有 15 秒上限。遇锁记录 `ECHO_QUERY_BUSY` 并返回空召回。必须保留原连接的同步操作临时使用零 SQLite 忙等待，随后恢复原配置。L2 文件库原文水合在工作线程完成。

完整召回入口在首次读取日志模式前设置 SQLite 忙等待为零，只读打开元数据库及自动发现的向量分库。入口用短读事务探测可读性和模型目录，随后释放事务。文件库的 L0 冷启动与刷新交给工作线程。调用方传入的连接在探测后恢复原设置。模型加载和混合检索沿用异步路径，L1 歧义精排的二次检索也显式交给工作线程。入口遇锁返回 `DEGRADED` 和空结果，并记录 `ECHO_QUERY_BUSY`。

**证据。** Windows PowerShell 5.1 与 Node v22.22.2。下文的 Node 22 测试开关禁用测试运行器创建子进程，工作线程仍实际运行。

```powershell
node --experimental-test-isolation=none --test test/v4-w0-vector-cache-fingerprint.test.mjs test/v4-w0-reflex-nonblocking.test.mjs
```

```text
ok — 窗口快照按源及模型校验指纹，增量只读新 BLOB，门牌与严格旧路径一致
512/1024 维快照隔离，缓存命中零 BLOB 读取，追加读取 1 行，逐 float 校验 0 次，门牌对拍通过
ok — 写锁持续持有时反射召回及时降级且事件循环延迟小于 200 ms
```

向量用例还验证同维不同模型和其他索引源未进入指纹校验，原行改写时拒绝复用旧前缀，文件工作线程的嵌入与精排和直连结果一致。锁用例保持独占写锁，测量 L1、L2 空召回和主线程延迟，随后验证解锁后的召回恢复。测量见下文 DS4 输出。

完整入口的新用例分别锁住元数据库和向量分库，在持锁时等待一个 50 ms 定时器，断言降级、日志和事件循环延迟。元数据库用例覆盖同一内核的冷启动与热启动，分库用例覆盖自动发现及调用方传入的连接。解锁后检查精确门牌，分库用例同步验证 Qwen3 1024 维模型键、向量命中和连接超时恢复。DS4 合并运行的输出摘录如下。

```text
# 元数据库冷启动，50 ms 定时器实测 62.5 ms，空召回 31.7 ms，事件循环最大延迟 48.3 ms
# 元数据库热启动，50 ms 定时器实测 62.2 ms，空召回 31.2 ms，事件循环最大延迟 47.9 ms
# 自动发现的向量分库，50 ms 定时器实测 61.5 ms，空召回 32.0 ms，事件循环最大延迟 48.5 ms
# 调用方传入的向量分库，50 ms 定时器实测 61.7 ms，空召回 31.6 ms，事件循环最大延迟 32.6 ms
# 解锁后自动选择 Qwen3 1024 维分库模型，向量命中且门牌恢复
```

### Round 3 审计修复 A1–A6

| 编号 | 根因与改动 | 审计证据 |
|---|---|---|
| A1 | 事务回退曾以默认超时隐式打开向量分库，连接配置抛错后留下句柄。现在回退显式打开分库并传入零忙等待，工作线程也显式打开，超时为 20 ms。配置抛错及时关库，锁错误统一空召回。 | 事务和分库锁同时持有，50 ms 定时器实测 54.7 ms，返回 `ECHO_QUERY_BUSY`，临时文件可删除。 |
| A2 | 原先在主线程读整张账本并构建 L0。文件库由工作线程读取与构建，只取硬约束、废止项及替代项。主线程接收完整索引，保留本地适应度数据。只能使用原连接的内存库或事务使用同样的筛选查询。 | 10 万条合成账本的 50 ms 定时器实测 63.7 ms。DS4 另验证解锁后的冷启动能从工作线程构建的索引命中硬约束。 |
| A3 | 先前取消仅拒绝当时已挂起的模型回调。现在每请求保存取消状态，用共享标志和阶段检查阻止后续回调，取消挂起的请求，关闭数据库后确认完成。工作线程在取消后 1 秒仍未确认时会被回收。 | 强制触发 15 秒计时器得到 `ECHO_QUERY_TIMEOUT`，随后无精排回调。 |
| A4 | 回合原来未向召回传递中止信号。现在贯穿入口、模型等待、混合检索与工作线程，中止停止等待并清理监听器。已经开始且不支持中止的宿主模型计算可以自行结束，迟到结果会被丢弃。 | 慢嵌入未释放时回合在 250 ms 窗口内退出，LLM 请求数为 0。 |
| A5 | 同长度改写可能不更新摘要列，仅比较元数据会误用冷快照或旧前缀。现在 SQLite 指纹查询对所选组合的实际 BLOB 字节做 SHA-256，每行只返回摘要与元数据给指纹调用方，无逐浮点比较。 | 两个故障夹具均从旧门牌切换至严格重建给出的正确门牌，覆盖仅改写及改写后追加。 |
| A6 | TTL 内未检查其他连接的提交。现在在同一连接上同时验证 `PRAGMA data_version` 与 `total_changes()`，两者未变时可走热路径；连接变化或写入后重验所选组合。事务内构建结果不进入共享缓存。 | 另一连接删除窗口后，长驻读连接立即从词序 `[0, 1]` 刷新到 `[1]`。 |

## W0-B · 工具调用协议

**根因。** 旧投影按相邻消息猜测归属，助手文字或工具结果插在调用之间就会拆开同批调用。结果直接追加，裁剪或错位后也不会检查归属。

**改动。** 优先按 `turnId + step` 合并；缺少步号的历史按回合、待完成调用与已记录的 `batchSize` 恢复组。组内保持原始调用顺序，按调用 ID 移动匹配的工具结果。发送前再次就地校验，缺结果时补 `[tool result unavailable]`，孤儿和重复结果丢弃并记日志。修复只在内存中执行，旧会话的帧仍原样保存。折叠保持调用 ID、函数名和参数 JSON。

### Round 3 审计修复 B1–B3

| 编号 | 根因与改动 | 审计证据 |
|---|---|---|
| B1 | 旧批次缺结果时，下一助手步骤可被并入仍有待完成调用的旧组。新帧持久化相同的 `turnId + step`；旧帧优先尊重明确批大小和可辨认的下一段助手正文，只为缺失结果的步骤补结果。推理按步和调用 ID 绑定。 | 两个助手步骤分别保留各自正文、工具调用及推理。 |
| B2 | 单独使用调用 ID 会覆盖同回合早一步的归属。投影保留每条结果的步骤归属，先匹配再输出供应商消息。原始输出缓存也校验同一步归属。 | 复用调用 ID 的两步分别保留第一步 `TOOL_REF` 和第二步真实输出。DS4 另验证新落盘帧步号、两步原文、参数和推理。 |
| B3 | 合成工具结果原在预算裁剪之后插入。现在预算、历史裁剪和前缀指纹使用已修复的正文，发送前再做幂等校验。 | 估算的供应商报文 token 数未超过存在可裁剪旧历史时的预算。 |

**证据。**

```powershell
node --experimental-test-isolation=none --test test/v4-w0-tool-call-pairing.test.mjs
```

```text
ok — 同一步的 assistant 文本帧插在调用之间
ok — 老帧无 step，按结果的 batchSize 还原夹在调用间的结果
ok — 折叠参数与 TOOL_REF 保留 call ID 和函数名
ok — 回放连续十轮并行双调用，每次追加后都能发送旧历史
ok — 续聊已有错位和缺失结果的会话时，AgentLoop 发出的首个请求已修复
```

覆盖 DS4 的八种帧序列、旧历史请求的修复幂等性，以及经 AgentLoop 发给替身 LLM 的首个请求。现有 DeepSeek 推理内容与工具消息并存的模拟报文测试也通过。

## W0-C · 三条真实红测

| 原报告用例 | 判定依据 | 改动 |
|---|---|---|
| `tool-context-protocol.test.mjs` · 过往回合大输出折成 TOOL_REF | 测试默认配置过期。断言明确要求 `prefixCacheMode='turn-fold'`，v3.3 默认 `cache-aware-turn-fold` 在 65,536 字符压力线下会有意延迟折叠。按原断言的模式运行时折叠代码正确。 | 测试显式选择 `turn-fold`。原文展开、指针、折叠参数、生命周期锁、轮询替代和遥测断言全部保留。 |
| `pr45-hardened-backend.test.mjs` · 老图帧 | 测试未跟上多模态策略。默认 `stickyImagesUntilEpoch=true` 时，旧图未超配额会继续以 content parts 提供给模型。 | 对关闭粘滞的场景继续验丢图，并精确比对保留的原文字。新增默认模式的完整 content parts 对拍，核对旧图、最新图、文字、类型和顺序。 |
| `tool-context-protocol.test.mjs` · 老帧运行期虚拟折叠 | 测试默认配置过期。夹具的历史工具内容低于同一压力线，默认模式尚未触发批量折叠，显式逐回合折叠时原行为成立。 | 两次上下文投影都显式选择 `turn-fold`。原有虚拟折叠计数、字符节省、门牌回查、两次投影确定性与零改盘检查全部保留。 |

两条折叠断言与 content parts 无关。它们覆盖的逐回合折叠仍受支持，默认模式的压力线与步级批次仍由 `v330-ccp-focus-manifest.test.mjs` 覆盖。

```powershell
node --experimental-test-isolation=none --test test/tool-context-protocol.test.mjs test/pr45-hardened-backend.test.mjs
```

```text
ok 5 - 5. /api/turn 图片魔数校验 + 双分支透传 latestImages + context-manager 最新图保留/去重/检查点摘要/指纹加速
ok 10 - 4. turn-fold 上下文投影、Swarm 生命周期锁加锁/解锁、supersedeKey 轮询折叠与遥测
ok 12 - 6. 老会话帧运行期虚拟折叠（零改盘挂 v4log: 门牌）与 tool_log_read v4log 回查全路径
# tests 13
# pass 11
# fail 2
```

剩余两条均在启动 Rust 内核时失败，见下表。

## DS5 · 命令与剩余失败

### Round 3 只读审计验收

```powershell
node --experimental-test-isolation=none --test test/v4-w0-audit-tool-protocol.test.mjs test/v4-w0-audit-vector-cache.test.mjs test/v4-w0-audit-worker.test.mjs
```

```text
# tests 10
# pass 10
# fail 0
AUDIT_FILES_SHA256_UNCHANGED=True
```

同一命令在修复前为 0 通过、10 失败。用 `Get-FileHash -Algorithm SHA256` 核对了三个验收文件在实施前后的内容。

### 全量命令与替代跑法

```powershell
node --test test/*.test.mjs
node .githooks/privacy-guard.mjs --check-repo
```

```text
error: 'spawn EPERM'
# tests 149
# pass 0
# fail 149

Error: spawnSync git EPERM
```

原样执行两条门禁命令均退出 1。前者 149 个文件的测试进程全部无法启动，后者未能读取 Git 路径清单。使用 PowerShell 逐个启动 Node 进程执行以下替代命令，在保留每个测试文件独立进程的情况下收集实际断言。与基线对照时，通过加载器读取 `HEAD` 中被修改文件的副本，工作树和索引保持不变。

```powershell
Get-ChildItem -LiteralPath test -Filter '*.test.mjs' -File | ForEach-Object {
  node --experimental-test-isolation=none --test ("test/" + $_.Name)
}
```

DS4 合并运行命令和输出如下。

```powershell
node --experimental-test-isolation=none --test test/v4-w0-tool-call-pairing.test.mjs test/v4-w0-vector-cache-fingerprint.test.mjs test/v4-w0-reflex-nonblocking.test.mjs
```

```text
# tests 16
# pass 16
# fail 0
# 锁仍持有，L1/L2 空召回合计 531.3 ms，事件循环最大延迟 16.5 ms
```

Round 3 另合并复测 13 个受影响的测试文件。仓库中没有 `echo-vector*.test.mjs` 或 `agent-loop*.test.mjs`，相关的真实回合验证由工具上下文、内存总线及 DS4 用例覆盖。

```powershell
node --experimental-test-isolation=none --test `
  test/v300-echo-kernel-bus.test.mjs test/v262-echo-reflex-fitness.test.mjs `
  test/v262-echo-p0-hybrid-memory.test.mjs test/v262-budget-vectors-aurabot-fixes.test.mjs `
  test/v310-echo-hygiene-negroute-blindspot.test.mjs test/v311-echo-qwen3-embedder.test.mjs `
  test/v320-echo-audit-hardening.test.mjs test/v320-emotion-ptc-presets.test.mjs test/v330-ccp-focus-manifest.test.mjs `
  test/v330-echo-hopfield-crag-guard.test.mjs test/v330-echo-ternary-kernel.test.mjs `
  test/tool-context-protocol.test.mjs test/pr45-hardened-backend.test.mjs
```

```text
# tests 86
# pass 81
# fail 5
```

五项为两条 Domain 5 内核启动失败、两条启动向量化 CLI 失败及一条真实 Rust 三进制用例失败，均在下表。Qwen3 与 BGE 的自动切换、反射弧、缓存前缀、三条 W0-C 断言在该次运行通过。W0-C 单独复跑为 3 通过、0 失败。

```powershell
node --experimental-test-isolation=none --test --test-name-pattern="turn-fold 上下文投影|老会话帧运行期|图片魔数校验" test/tool-context-protocol.test.mjs test/pr45-hardened-backend.test.mjs
```

隐私扫描替代验证由 PowerShell 代取 `git ls-files -z` 和 `git ls-files -s -z` 的原始输出，随后把这两份清单交给未改动的守卫脚本。守卫的文件读取、扫描及违规判断照常执行。

```powershell
node --require ./_verify/wave0-privacy-preload.cjs .githooks/privacy-guard.mjs --check-repo
```

```text
✓ Repo privacy/secret check passed (1530 tracked files, 1447 text files inspected, 83 binary skipped).
```

另用同一守卫扫描函数检查修改和新增的 14 个交付文件，包含 Git 清单尚未收录的三份 DS4 测试与本报告，输出 `14 modified or new deliverables, UTF-8 without BOM, 0 privacy findings`。

### 逐文件运行的失败清单

Round 3 逐文件复跑共 149 个文件、1,112 项，1,047 通过、59 失败、6 跳过。与 Round 2 对照新增 10 条通过的审计断言和 1 条 DS4 回放用例，失败清单相同。与 `HEAD` 对照，失败条目只减少了 W0-C 的三条。编号为各文件的 TAP 编号。表中列出 59 条失败用例和两个父项，父项仅转述子项失败。命令产生的绝对路径和临时文件名已省略。

```powershell
node _verify/wave0-summarize.mjs _verify/wave0-round3-suite
node _verify/wave0-compare.mjs _verify/wave0-round3-suite
node _verify/wave0-compare.mjs _verify/wave0-round3-suite _verify/wave0-round2-suite
```

```text
{"files":149,"tests":1112,"pass":1047,"fail":59,"skipped":6,"cancelled":0,"todo":0}
before=64 after=61
before=61 after=61
```

| 测试文件 | 用例 | 原因 |
|---|---|---|
| `chat-pairing.test.mjs` | 19 独立 MCP HTTP 监听器拒绝外部 Host 和 Origin | 无法创建监听器子进程，`spawn EPERM`。 |
| `harness-native.test.mjs` | 1 McpClientHub 原生 MCP 聚合器 | 下列 stdio 子项失败，父项报告 `1 subtest failed`。 |
| `harness-native.test.mjs` | 1.1 HTTP 与 stdio 同时接入 | stdio MCP 进程无法启动，连接结果为 `false`。 |
| `hpa-sandbox.test.mjs` | 10 process 完整往返 | 真实 IPC 子进程启动被拒，`spawn EPERM`。 |
| `hpa-sandbox.test.mjs` | 11 process 崩溃不带走宿主 | 模拟崩溃的子进程无法启动，`spawn EPERM`。 |
| `index-autosync.test.mjs` | 9 缺失库建立、删除后重建、库锁 | 真实 db-sync 进程未启动，状态为 `null`。 |
| `index-autosync.test.mjs` | 10 被杀死的重建与游标恢复 | 首次 db-sync 进程未启动，状态为 `null`。 |
| `index-autosync.test.mjs` | 11 写错终止且游标保留 | 初始化 db-sync 进程未启动，状态为 `null`。 |
| `index-autosync.test.mjs` | 12 覆盖数据库路径和损坏配置 | 覆盖路径场景的 db-sync 进程未启动，状态为 `null`。 |
| `index-autosync.test.mjs` | 14 搜索借下次请求发现新库 | 创建新库的 db-sync 进程未启动，状态为 `null`。 |
| `notify-routes.test.mjs` | 11 通知网页脚本与导入 | 启动 `node --check` 被拒，`EPERM`。 |
| `notify-tts.test.mjs` | 7 本机合成信封与错误处理 | Windows 分支需要 PowerShell，合成返回 `false`。 |
| `notify-tts.test.mjs` | 11 PowerShell 超时杀进程 | 测试无法启动要超时终止的 PowerShell 进程。 |
| `notify-tts.test.mjs` | 13 真机 DPAPI 退路 | PowerShell 退路报 `spawn EPERM`，未获得返回结果。 |
| `payload-policy.test.mjs` | 2 ZIP 路径分隔符 | 启动用于检查 ZIP 的 PowerShell 被拒，`EPERM`。 |
| `privacy-guard.test.mjs` | 1 Git 清单保留非 ASCII 路径 | `spawnSync git EPERM`。 |
| `privacy-guard.test.mjs` | 2 中文文件名的端到端守卫 | 无法用 Git 建立测试仓库，`EPERM`。 |
| `privacy-guard.test.mjs` | 3 暂存区 UTF-16 与已删除文件 | 无法用 Git 建立暂存区夹具，`EPERM`。 |
| `privacy-guard.test.mjs` | 10 CLI 参数误用与帮助 | CLI 子进程未启动，拿不到退出码 2。 |
| `privacy-guard.test.mjs` | 11 经目录联接调用 | CLI 子进程未启动，拿不到退出码 1。 |
| `privacy-guard.test.mjs` | 12 自动修复仅暂存匹配文件 | Git 夹具命令启动被拒，`EPERM`。 |
| `privacy-sanitizer.test.mjs` | 2 导入模块时零子进程 | 用于检测导入副作用的外层 Node 进程无法启动，`EPERM`。 |
| `rescan-selftests-path.test.mjs` | 1 在外部工作目录定位日志 | 日志工具进程未启动，退出状态为 `null`。 |
| `review-p0-regressions.test.mjs` | 4 设置页与 ECHO 内联脚本 | `node --check` 子进程启动被拒，`EPERM`。 |
| `rust-dualcore-turbo.test.mjs` | 1 二进制隐私、版本和健康 | Rust 内核启动返回 `false`。 |
| `rust-dualcore-turbo.test.mjs` | 2 Tokio 节点探测 | Rust 内核启动返回 `false`，未到探测步骤。 |
| `rust-dualcore-turbo.test.mjs` | 3 DSH 代理热切换与缓存 | Rust 内核启动返回 `false`，未到代理步骤。 |
| `rust-dualcore-turbo.test.mjs` | 4 DSH CLI flags | Rust 可执行文件启动被拒，`spawn EPERM`。 |
| `rust-kernel-integration.test.mjs` | 1 总览、会话、检索、帧与诊断 | Rust 内核启动返回 `false`。 |
| `rust-kernel-integration.test.mjs` | 2 构建时并行写帧 | Rust 内核启动返回 `false`，未到并行写入步骤。 |
| `rust-kernel-integration.test.mjs` | 3 并行总览与刷新 | Rust 内核启动返回 `false`，未到刷新步骤。 |
| `rust-kernel-integration.test.mjs` | 4 stdin EOF 生命周期 | Rust 可执行文件启动被拒，`spawn EPERM`。 |
| `surfcore-lock-funnel-wasm.test.mjs` | 2 跨进程锁与强杀 | 持锁子进程启动被拒，`spawn EPERM`。 |
| `surfcore-lock-funnel-wasm.test.mjs` | 4 echo-live 两阶段回执 | echo-live 的同步夹具子进程未能运行，`runOnce` 返回失败。 |
| `surfcore-lock-funnel-wasm.test.mjs` | 15 continuity 鉴权及主机取证工具的 Windows 启动 | 取证夹具命令启动被拒，输出 `spawn EPERM`。 |
| `tool-context-protocol.test.mjs` | 1 Domain 5 Rust 内核端到端 | Rust 内核启动返回 `false`。 |
| `tool-context-protocol.test.mjs` | 8 离线瘦身迁移 | 干跑已返回，应用阶段选择已存在的 Rust 二进制，内核启动返回 `false`。 |
| `ui-design-system.test.mjs` | 6 九个 HTML 的内联脚本 | `node --check` 子进程启动被拒，`EPERM`。 |
| `ui-module-imports.test.mjs` | 2 共享模块导入与语法 | `node --check` 子进程启动被拒，`EPERM`。 |
| `ui-module-imports.test.mjs` | 3 核心 HTML 模块脚本语法 | `node --check` 子进程启动被拒，`EPERM`。 |
| `v14-integration.test.mjs` | 1 核心总装 | 集成服务子进程启动被拒，`spawn EPERM`。 |
| `v15-echo-nonblocking.test.mjs` | 2 Aurabot 只读挂载门禁 | 无法启动待探活的只读服务子进程，`spawn EPERM`。 |
| `v15-kernel-and-perf.test.mjs` | 1 Rust 行数估算实测 | Rust 内核启动返回 `false`。 |
| `v15-kernel-and-perf.test.mjs` | 2 原生并行扫盘 | Rust 内核启动返回 `false`，未到扫盘步骤。 |
| `v15-kernel-and-perf.test.mjs` | 3 状态读取、TTL 与卸载 | Rust 内核启动返回 `false`，未到卸载步骤。 |
| `v15-master-e2e.test.mjs` | 1 总装与双向溯源 | 集成服务子进程启动被拒，`spawn EPERM`。 |
| `v20-cache-reasoning-ark.test.mjs` | 5 Stage 3 MCP 回执和探诊 | 启动 MCP 测试进程被拒，`spawn EPERM`。 |
| `v20-tiered-storage.test.mjs` | 6 分层存储 CLI 全流程 | CLI 未启动，退出状态为 `null`。 |
| `v241-7310-and-issues-regression.test.mjs` | 2 echo-live 空源退避与切源 | 同步子进程无法启动，返回 `SPAWN_FAILED`。 |
| `v25-wave1-core-and-updater.test.mjs` | 1a 内核客户端后台轮询 | 替身内核的 Node 子进程启动失败，`client.start()` 返回 `false`。 |
| `v25-wave1-core-and-updater.test.mjs` | 1b 内核客户端状态刷新 | 替身内核的 Node 子进程启动失败，`client.start()` 返回 `false`。 |
| `v26-audit-p0-p1-fixes.test.mjs` | 8 打包跟踪文件与递归资源 | Git 子进程启动被拒，返回 `GIT_UNAVAILABLE`。 |
| `v26-github-theme-store-gate.test.mjs` | 10 真实仓库 UI 设计门禁 | 检查脚本的 Node 子进程启动被拒，`EPERM`。 |
| `v26-github-theme-store-gate.test.mjs` | 11 UI 设计门禁反例 | 检查脚本进程未启动，拿不到预期退出码 1。 |
| `v262-echo-golden-benchmark.test.mjs` | 4 金标基准 CLI | 启动 `legacy` 和 `compare` 用的 Node 进程被拒，`EPERM`。 |
| `v262-healthcheck-fixes.test.mjs` | 1 persona 空配置回退 | 行内 Node 进程启动被拒，`EPERM`。 |
| `v262-healthcheck-fixes.test.mjs` | 4 fs-slow 日志真实写入与轮转 | 行内 Node 进程启动被拒，`EPERM`。 |
| `v311-echo-qwen3-embedder.test.mjs` | 1 多嵌入器组 | 下列向量化子项失败，父项报告 `1 subtest failed`。 |
| `v311-echo-qwen3-embedder.test.mjs` | 1.5 按 Qwen3 模型向量化且保留 BGE | 向量化 CLI 进程未启动，退出状态为 `null`。 |
| `v320-echo-audit-hardening.test.mjs` | 3 BUG-03 空库与多源向量化 | 向量化 CLI 进程未启动，退出状态为 `null`。 |
| `v330-echo-ternary-kernel.test.mjs` | 2 真 Rust 三进制、增量和强杀回退 | Rust 可执行文件启动被拒，`spawn EPERM`。 |

## 未验证项

- 未访问生产库或生产会话。尚未对拍 45,115 行、9 个源与模型组合的真实召回门牌，也未复测生产回合 12.4–13.3 秒的延迟。
- 完整 `recall()` 入口与自动模型选择已在合成独占锁下复测。未用真实模型权重及生产索引复测 WAL 检查点争用、磁盘 I/O 尾延迟或长时间运行中的工作线程缓存命中率。10 万行账本以普通事实为主，未测同等规模的硬约束或废止关系对索引传输的影响。
- 历史恢复使用合成帧和模拟 LLM。未使用用户的报废会话或调用真实 OpenAI、DeepSeek 服务。
- 合成库已验证只改写 BLOB、不更新摘要字段时，冷快照与增量前缀都会失效。该结果与当前严格重建路径对照，未对比生产语料在 Wave 0 前后的门牌集合。缺少可信版本或版本变化时仍需按字节校验所选组合，待用生产库测量开销。
- 未在允许 Node 直接启动子进程的环境原样完成 DS5。替代运行验证了可执行的断言与隐私扫描，受阻的用例见上表。
