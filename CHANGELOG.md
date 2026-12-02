# 更新记录

> 使用说明见 README.md；开发与发布见 docs/DEVELOPMENT.md。
> 以下内容自 README「发布 → 更新记录」原样迁出（2026-12-02）。

### 未发布 · 审阅改进（2026-12-02，基于 1.2.6）

- **隐私检查修复**：privacy-guard 以前静默跳过所有中文文件名的文件（git 路径转义），已修；也不再放过类型变更、UTF-16 文本与工作区里已删除的文件；QQ/群号检测重写；清掉残留的本机路径与昵称。
- **发布包改白名单**：tools/ 只带运行时依赖与用户命令行工具（不再带自检、夹具、临时脚本、作者本机脚本），只收 git 跟踪的文件；插件随包；整包隐私检查含 QQ/群号与自家二进制里的用户目录；生成 SHA256SUMS；配了证书即签名（签名失败不回显密码）。
- **手机通道配对认证**：一次性 6 位配对码 + 每台设备独立凭证（只存哈希）；按来源限制猜码次数，失败不透露原因；可撤销单台或全部；局域网地址上不允许关认证。
- **两个监听都加 Host 白名单（防 DNS 重绑定）**；写坏的 Host 头不再能让进程崩溃；控制通道的 WebSocket 拒绝外站页面；反向代理 / 隧道的名字写进 allowedHosts 即可（不校验端口）。独立启动的 MCP HTTP 监听（7311）也挡浏览器请求，并修好它在路径含空格 / 中文时起不来的问题（上游既有）。
- **Aurabot 拆成可选扩展**：核心不再静态依赖 src/aurabot/；额外产出核心包与 Aurabot 扩展包；没装 / 关掉 / 精简模式 / 挂载失败时，/aurabot 页说明是哪一种；只在 Aurabot 真会挂上时才拦截通用事件投递。（首页的 /vendor/*.js 本来就由核心路由提供，不依赖 Aurabot。）
- **自动建索引**：启动后自动建库、定时增量；db-sync 与 core 用同一本库；删库后自动从头重建（重建被打断也不会让旧游标复活）；库忙 / 只读 / 磁盘满时不丢帧；core 退出时不留下子进程。
- **修复 /api/search 在「库后建」时的 ReferenceError**（缺 `import fs`，上游既有问题）。
- **同步修复（上游既有）**：积压超过 40 个会话时，没轮到的旧会话以前永远同步不到；整份读一个会话写到一半被关机打断时，剩下的帧以前会永久丢失（偏移先于写帧推进）；会话目录读不出时不再推进水位；同步来源不再自动取 DSH_HOME。
- **首启向导 /setup、精简模式（mode=memory，连同事件投递与出站一起关）、本地模型免 key、能力清单 /api/capabilities、资源占用 /api/resources**。
- **修复 1.2.6 隐私清理带来的回归**：非托管模式的 DSH 会话目录、soul-sync / migrate-all / build-echo-graph 的默认路径、两个插件里的默认路径、mo-ledger-import 的生产账本护栏变成了非法占位符；打包守卫自检的夹具正则失效；托管预检自检因占位路径崩溃。
- README 拆分：使用说明 / CHANGELOG / docs/DEVELOPMENT.md / docs/ECHO.md；按复核意见补回被删掉的说明（启动判据、key 的三种存法、余额不足的判据、QQ 端口与 tokenEnv、v3 迁移提示词），并更正与代码不符的说法（自主怎么找主导、llmUsable 的含义、运行中删不掉库文件）。
- `package.json` 的 engines 改为 `node >=22.13`（`node:sqlite` 不再需要实验开关的版本）。

### 1.2.6 v4（2026-12-02）

- **Rust 高性能内核（`native/agent-soul-kernel` → `bin/agent-soul-kernel.exe`）**：将 `/api/overview`、`/api/organs`（含流式 JSONL 诊断与书房扫描）、`/api/diagnose`、`/api/sessions`、`/api/search` 等高频重 IO/大文件扫描路径迁入 Tokio + Axum Rust 内核并通过本地 Keep-Alive HTTP pool（`src/native/kernel-client.mjs`）复用，彻底消除 V8 事件循环阻塞与 1.8 GB RSS 膨胀；二进制不可用时自动无缝回退 JS。
- **嵌入式 LLM 多厂商 / 多协议支持**：`src/llm/providers.mjs` 与 `src/llm/client.mjs` 原生支持 `openai`、`anthropic`、`gemini` 三大协议与多预设切换，新增 `/api/llm/providers` 与 `/api/llm/models` 枚举接口及多模态图像块适配。
- **Aurabot 原生全权接管**：新增 `src/aurabot/adapter/native-runtime.mjs`，将 `workspaceRegistry`、`sessionController`、`attachments` 与 `AgentLoop` 回合流彻底收归 v4 原生托管（支持多平台会话与 `agy-*` Antigravity 同步增量并入 ECHO 图记忆）。
- **隐私模板标准化与提交/打包双闸加固**：彻底模板化 `seed/SELF.src.md`，外置本机开发路径至 `%USERPROFILE%\.config\agent-soul\dev-paths.json`，强化 `tools/payload-policy.mjs` 剔除 `_tmp-*`/日志/备份，并升级 `.githooks/privacy-guard.mjs` 实现提交前自动脱敏与发版载荷阻塞校验。

### 1.2.4 v4（2026-12-02）

本版主题：**ECHO 打通** —— 把「跑不完 / 每次检索 13 秒」变成「全量灌完 + 35–332 毫秒」。
路径不是优化 SQL，而是在倒排索引之上**加了一层图记忆**。

**六个真 bug（全部有实测对照）**

- **`Math.max(...array)` 栈溢出** —— `echo-source-build.mjs` 四处（L197 / L428 / **L1201** / L1892）。`Math.max(...arr)` 把数组展开成函数参数，V8 有参数上限；2072 个会话的 words 合计几十万条 → `Maximum call stack size exceeded`。**症状：小批量（2 个会话）能过，全量必崩在 `stage: build`** —— 这才是「全量同步永远跑不完」的真凶。改成循环求最大值（语义一致，空数组同为 `-Infinity`）。
- **回执 21.5 MB 同步读，卡死主线程 158 秒** —— `echo-live-sync.mjs:407` 把整个 receipt（含 superseded 全量、tail per-file 明细）写进回执，父进程每轮同步读 + parse。改成只留标量：**21.5 MB → 1.1 KB（19,000×）**，`loop-stall` 从 158,477 ms → 1,025 ms。**增量完全保留。**
- **`echoIndexInfo` 每次检索都跑全表 FTS 计数** —— `COUNT echo_words_fts` 实测 28,660 ms（同一数字，`COUNT echo_words` 只要 55 ms）。FTS5 的 `COUNT(*)` 必须遍历整个倒排索引，而 `aligned` 闸门**每次检索前**都要跑它。改用 FTS5 影子表 `<fts>_docsize`：**18,577 ms → 255 ms（73×）**，`aligned` 判据一个字没变。只在单来源时用，多来源原样退回 GROUP BY。
- **`ORDER BY` 落在多表 join 之后 → 必须物化全部命中行** —— 实测 `order by bm25` 7,951 ms / `order by w.t` 8,518 ms / `order by w.rowid` 7,217 ms / **不带排序 51 ms**（`offset=20000` 时 33,550 ms，每翻一页重排一次）。改成两级扫描：FTS 层排序取键（只碰倒排索引），join 只对取回的这一批。**顺带修好一个隐性错误**：新写法 bm25 分是 `-2.69`（真实分），旧写法给 `-0.0000019` —— 在 join 上下文里算糊了，**旧排序其实一直在排噪声**。
- **`content_class` 条件让优化器放弃主键** —— 加它之后执行计划从 `SEARCH w USING INTEGER PRIMARY KEY` 变成 `SEARCH w USING INDEX idx_echo_words_content_class`（覆盖整表）。移到 JS 批内判断：**331 ms → 38 ms（8.7×）**，结果完全一致。
- **`mcp-proxy.forward()` 失败不清 `latched`** —— 于是永远走 proxy、永远超时，连「重探一次」都不做。症状：主服务早已恢复，MCP 却一直报 `SOUL_HUB_DOWN`，`staleSince` 停在十小时前。补上失败清锁（探不到仍进 offline 只读，**防双写的判据一点没动**）。

**图记忆（新）**

- `src/db/echo-graph.mjs`（新）+ `tools/build-echo-graph.mjs`（新）+ `tools/echo-graph-selftest.mjs`（新，**19/19**）。
- 独立小库 `echo-graph.db`（约 121 MB），**主库全程只读**。★ 主库是 12 GB 活库，v3 的常驻写者一直在写它 —— 实测在主库上删/建 120 万条边全部 `database is locked`，重试 5 次也没用。**索引层不该跟数据层抢锁。**
- 边只有两种：`adjacent`（同会话 seq 相邻，275,449 条）+ `block_chain`（同会话相邻压缩块，654 条）。★ 不建「词→块」的边：那会产出 119.9 万条（占 81%），建一次 5.6 秒；而「词属于哪个块」用 `echo_summary_src_seqs` 一查就知道。
- 权重 `{seed .35, time .25, calls .15, session .15, relation .10}`。★ `seed` 必须存在：不加它，实测邻居和种子同分（都是 0.696713），真命中会被邻居挤掉。
- `syncGraph(metaDb, graphDb)` 按 rowid 水位只扫新增（0 新增时 **1 ms**），已接进 `echo-live` 同步循环；失败不影响同步结果。**新机器上图库不存在也能自己建表建库**（空库全量约 17 秒）。
- 新 MCP 工具 `soul_echo_graph`。与 `soul_echo_search` 并存不合并 —— 答案形状不同（「一条链」vs「命中列表」），合并会让「这条为什么排第一」不可回答。
- 安全声明：`kind: 'write', on: '*'`（图库可能写 `calls`），但 **`track` 默认 false**，默认路径不发那条 UPDATE。

**实测**

| 查询 | 耗时 |
|---|---|
| Rietveld | 35 ms |
| 换气 | 74 ms |
| AgentSoul | 207 ms |
| GSAS-II | 332 ms |

对比原全表扫描冷读 13,000 ms，快 40–370 倍。工具入口 `callTool('soul_echo_graph')` 实测 156 ms、ok=true。


**死路径审计（2026-12-02 补，发布前自查发现）**

- **图库不存在时工具直接报错** —— soul_echo_graph 原来在 fs.existsSync 判断失败时回 ECHO_GRAPH_MISSING，
  而 syncGraph 明明能自己建库 —— **这个检查把「还没建」变成了「永远建不了」**。
  改成：库不存在时照常打开（会建出空文件）、走空图检索（种子照常命中、expanded=0），
  返回体里带 graphReady=false 说清状态。实测空库自建 18,378 ms / 277,705 节点。
- **path.dirname('') 退化成 '.'** —— core-entry 里图库路径是 path.join(path.dirname(dbPath), 'echo-graph.db')；
  一旦 dbPath 解析成空串，图库会**静默建到进程 cwd 下**（换一个启动目录就换一个库，比没有更坏）。
  改成先求出明确库路径再取目录；求不出来传空串（= 不补图）。

**验证**：`echo-mcp-selftest` **118 / 118**；`echo-graph-selftest` **19 / 19**；`mcp-http-selftest` 9 / 9；`mcp-selftest` 5 通过 / 3 失败（**改前改后完全一致**，环境问题）。全部改动文件 `node --check` 通过。

### 1.2.2 v4（2026-11-29）

- **修复 1.2.1 的启动回归**：启动期 schema 迁移（`readwrite` + `migrateOnOpen`）此前没有 try/catch —— 库损坏或被旧实例锁住时 core 直接 `exit 1`，而 1.2.0 同条件能正常启动。现在失败只打印「迁移跳过：<原因>」并继续，后续读取走既有降级分支。实测三场景进程均正常退出：坏库 `file is not a database`、锁库 `database is locked`、正常库迁移 14/14。
- **首启种子接通**：`bootstrapDataRoot()` 此前全库无调用，首启 `data/` 只有 24 KB、没有 `hub/` 与账本。现在在打开数据库之前调用，创建 `hub/SELF.src.md`、`hub/USER.md`、`hub/MEMORY.md`、`ledger/02-墨.jsonl` 与目录骨架；幂等，只在有新建时打印摘要，失败不阻断启动。
- **数据库路径统一到 `resolveMetaDbPath`**：此前三处解析顺序不同（`indexDbPath` 多一条 `soulRoot/00-记忆库` 分支），`libraryDir` 为空时 core 与 MCP 可能指向不同库。现由 `src/db/meta-path.mjs` 单一实现解析，`indexDbPath` / `resolveEchoDb` / `metaDbPath` 都是它的薄封装。实测两种 config 下三者返回同值。
- **打包排除开发残留**：新增 `tools/payload-policy.mjs`，`*.bak*`、`_bloomtest.html`、`_t3d.html` 在 release 复制时被过滤、在 make-dist 载荷检查时被拒绝。此前 1.2.1 包内含 56 个 `.bak` 备份文件。（核对：1.2.1 包共 2954 文件，用新规则扫描会拦下 58 个。）
- **`rescan-selftests-path` 测试不再依赖仓库已存在 `_selftest_logs`**：缺目录时自行创建，干净 clone 上不再必红。
- **删除 `echo-live` 中 `windowRuns` / `windowFailures` / `lastWindow` 的重复声明。**
- **换气可观测性**：巡视落盘记录新增只读诊断字段（每会话 `level` / `median` / `window` / `longTurns` / `unknownWhy` / `readError`，顶层 `unknownReasons`），可区分「读不出推理」与「确实没有长推理」；**阈值与判定逻辑未改**。
- 验证：本轮 11 个改动文件 `node --check` 全通过；`echo-live-selftest` 25 passed；`portable-selftest` 17 通过。完整 selftest 与新包重打验证见发布记录。
- 已知限制：窗口检索首次 62 秒未复现验证；`Atomics.wait` 期间 `/api/health` 会被阻塞（当前 0.05–0.2 s，上限 5 s）；换气尚未有一次成功的干预回执（生产 288 次巡视均为 no-hot）。

### 1.2.1 v4（2026-11-29）

- `echo_window_state` schema 升至 v14，含 `revision` / `rebuild_revision` / `rebuilding`；`rebuilding` 期间 fail-closed，增量处理可 resume。当前生产 rebuild 正在推进，终态与窗口分数待验证。
- 窗口快照支持容量持久化与增量追加；并行 score pool 逐位一致，并加入 idle 回收。
- vectorizer 增加跨进程锁，Core `echo-live` 增加单飞控制，避免重叠 writer。
- 两个 Core 启动脚本显式设置 `AGENT_SOUL_DATA`，使其与 active adapter 数据目录一致（不包含 token 值）。Release publisher 改用 `Invoke-RestMethod`，并校验文件、notes 与 tag path。
- 验证：本会话实际运行过 AgentSoul 仓库 8 个唯一 selftest，以及外部 memory hub bitmap selftest，共 9 个 unique exit 0；publisher PowerShell 5.1 mock 14/14；启动脚本 CRLF / CMD quoting 检查 PASS。本轮未重跑。E2E 窗口搜索、cold/warm 延迟及实际发布仍未验证。

### 1.2.0 v4（2026-11-27）

- **记忆库统一**：检索 / 实时增量 / 帧同步三条链解析到同一个 meta.sqlite。上一版 echoLive.dbPath 为空时回落 <dataDir>/meta.sqlite，与检索看到的不是同一个文件 —— 「索引看着建了、检索却是空的」的根因。库路径公式收敛到 metaDbPath() 一处，indexDbPath() 与新增 resolveEchoDb() 都是它的调用者。
- **新增 tools/verify-dead-paths.mjs**：发版前自检死路径（公式必须读过 memory.libraryDir / config 三处路径 / servers.json env / metaDbPath 定义唯一性）。实测 fail=0、ok=8。
- **实时增量 zstd 解码修好**：三个会话文件各含一个解压后 593,480,629 B 的帧，整帧 toString('utf8') 撞 V8 上限，从 11-23 13:52 起无一代提交。改逐字节按 0x0a 切行，三文件各解出 147,776-148,383 条，badFrames 0。
- **两层向量**：长文本 131,888 条；句子窗口 443,973 条（命中带 charStart/charEnd 与 log 门牌）。补回 echo_vector_models 登记行，孤儿向量 63,870 → 0。覆盖率口径须用 skipInjected=true。
- **增量实时链（新）**：窗口脚本加 --incremental（隐含 resume + no-clear + 单批上限），实测一轮 1.7-4.5 秒；echo-live 在长文本向量后串联窗口阶段，独立计数。另加 24MB ONNX 指纹缓存（原来每 120 秒重算一次）。
- **死路径修正**：new URL(import.meta.url).pathname 保留 %20 → 含空格的安装路径下所有候选 config「不存在」，改 fileURLToPath()；窗口脚本默认库路径写死已归档的 data/meta.sqlite 且护栏同源字面量等于没拦（实测曾建出空库），现改 config 推导 + exit 3；模型目录改复用 DEFAULT_MODEL_DIR（安装树在 <根>/models）。
- **升级提示**：不动 config.json 与 data/。旧库在 <dataDir>/meta.sqlite 时不自动搬家，请显式配 memory.libraryDir + memory.indexFile 并让 echoLive.dbPath 指向同一文件；三条链不一致时 verify-dead-paths.mjs 直接 FAIL。

### 1.0.107 v4 hotfix（2026-11-25，待正式发布）

- 修复AgentSoul MCP proxy token错位：以前MCP在模块导入时缓存token，并在多个猜测root里找文件；source MCP实际dataDir与生产Core不同，且Core可在MCP启动后生成token，导致 /mcp 外层401。现每次forward按有效config.dataDir读取token，缺失/短值时不回退其它root。
- 本机DSH MCP Hub AgentSoul server的AGENT_SOUL_DATA已指向Core有效dataDir；开发者手动重启DSH后，soul_health成功，soul_waker state返回本地台账视图，soul_ask_host空参到达输入校验且未派发动作（不再401）。
- 验证：299/299通过、Core shell marker selftest通过；新增fake HTTP测试覆盖source config路径与AGENT_SOUL_DATA分叉、MCP先启动/token后创建及token轮换，header与期望匹配；无生产token或真实数据进入断言/日志。
- 验证：299/299通过，Core Shell marker selftest PASS；每实例OneBot 3003连接数1，owner=Core events ingress，ingress=connected。运行态汇总：received=1901、forwarded=1227、Aurabot.sent=261、outbox.sent=387、errors=7、duplicateEventParts=0（outbox最近64条关联环形记录；不宣称重启后全历史零重复）。旧端到端复核中最近20/20关联记录有效、duplicateRows=0。
- 验收：soul_waker state返回本地Core台账，直接/api/waker total=0/badge=0；无真实ingest写入。soul_ask_host空参探针到达参数校验、不触发host动作。
- 独立ECHO MCP stats/recall/search成功；限量search total=15、shown=1、583ms。Core echoLive enabled=false/running=false；authority-view sourceAvailable=true、aligned=true、sourceRows=1、issue=null；v4派生索引工具仍报ECHO_INDEX_MISSING，按目标保持disabled/not-imported，不重建。
- Aurabot配置round-trip由`test/aurabot-config-roundtrip.test.mjs`覆盖；huanqi旧quota文案由`test/huanqi-legacy-quota-label.test.mjs`覆盖。运行态mood判定为关键词模式（judgeStatus disabled）；贴纸caption状态为unavailable，reason=Core LLM未配置或未就绪，未假报可用。
- 遗留：OneBot 网关 consent=unknown、attach fail-closed；installer E2E因现有安装/进程拒绝覆盖；没有发生破坏性安装测试。1.0.102 tag已推v4但GitHub Release未创建，本次目标tag为v4/1.0.107。

### 1.0.102 v4 tag（GitHub Release未创建）

- Hub explicit correlation完成：fresh flush传newTurn，pushToSession按调用前running状态区分当前与pending turn；event_id以显式参数穿过session turn/end和每个bubble send。阶段计数仅提供policyDenied/muted/groupNoReply/hookHandled/enqueued/assistantReplyTurns/sendAttempts，不记录消息正文或QQ/chat ID。
- 验证：全量297/297、Shell marker selftest和syntax checks通过；Hub fake集成覆盖fresh merge flush和两轮current/pending eventId归属（第一轮只含A、下一轮只含B）、per-bubble OneBot call opts；policy-denied仅增聚合计数且不泄漏身份。生产trace另见下项。
- 生产运行态：Core health=true、owner=Core ingress、3003单socket。真实回复链有22条correlation记录；状态视图返回的最近20条均含格式正确的eventIds/sessionHash/partIndex和非空messageId；`duplicateEventParts=0`、`duplicateRows=0`，最近20条`repeatEventSessionPartKeys=0`。阶段聚合：received=202、envelopes=114、forwarded=118、groupNoReply=60、enqueued=56、assistantReplyTurns=28、sendAttempts=23、Aurabot.sent=23、errors=0。未读取或记录QQ身份及消息正文。
- 遗留项：OneBot 网关 agreements API仍Unauthorized、consent unknown，autoAttach配置true但实际attach fail-closed；安装E2E preflight exit 2检测到现有AgentSoul注册项/快捷方式/进程后拒绝，未覆盖生产。
- 1.0.87旧tag位于origin/main；本次1.0.102正式tag发布到v4分支，不改写旧tag。

### 1.0.87（2026-11-24）

- Aurabot 已知 OneBot 写操作全部22项经 AgentSoul Core 共享 outbox；module facade 的保护态（disabled/dryRun）下，22项known write拒绝、19项read放行、unknown/custom拒绝；live unknown仍兼容透传。
- `dsh-agent-soul-bridge` 0.1.16 修复 `workspaceRegistry.archivedSessionIds` 字符串数组被错误投影的问题；源码、随包副本及 desktop profile 安装副本已同步。**DSH 宿主半需重启才加载；本次没有重启DSH，当前进程仍可能使用旧版。**
- 单聊 `/reset` 先 await归档和map落盘，再清除内存映射；失败路径不误报成功。`resetChat` API为 `Promise<boolean>`。
- 验证：AgentSoul 全量 261/261；bridge wire 6/6、bridge selftest 43/43、packaging smoke/shape/client preflight均通过；发布包verify结果另见本次release输出。测试均为fake/离线，未执行真实QQ/Qzone写操作。
- 尚未完成：DSH手动重启与运行态bridge核验；真实archive回执对账、session self-heal、生产must→reply；读取路径和host/api.lib旁路收敛。

### 工作区未发布变更（2026-11-24；历史记录，当前已由1.0.87发布）

- Aurabot OneBot client wrapper 仅将22个action路由到AgentSoul Core共享outbox：`send_group_msg`、`send_private_msg`、`send_poke`、`set_input_status`、`modify_custom_face`、`delete_custom_face`、`set_self_longnick`、`set_qq_profile`、`set_qq_avatar`、`add_custom_face`、`set_friend_add_request`、`set_doubt_friends_add_request`、`delete_qzone_msg`、`upload_group_file`、`upload_private_file`、`set_group_special_title`、`_send_group_notice`、send_qzone_msg、comment_qzone、set_group_ban、set_group_kick、like_qzone；Hub或module caller落到这些名称都会走outbox。默认和managed模式为`off`，这22项fail-closed且无旧client回退。已知write action无剩余；未知/custom action及read action仍可能走旧client。普通 `sendSegments` 先走 capture，再受总开关与 dryRun 控制；主人命令的 `force:true` 回复会跳过这两项，但仍受 capture 与 Core mode gate 约束。`pokeBack` 有自己的 enabled/dryRun 判断。
- `events.egress.mode` 必须显式为 `onebot-http` 才允许 outbox 写入；默认与 managed 模式均为 `off`。部署前需确认 HTTP URL、tokenEnv 对应的环境变量和 Aurabot 接收端属于同一网关/账号。
- 兼容保留 OneBot 30 秒默认超时、`status: "ok"` 成功回执；poke 错误只计一次且 `close()` 可中止在途请求。已知写action已全部迁入（3 send/poke + 19 act）；Aurabot源码盘点有28个显式只读callsite（module facade 13、host/chat内部直gateway 14、共享get_image helper 1），adapter另有4个固定read；这些路径未统一到Core capability，未知/custom action仍走动态入口。十九个`act()`动作不做摘要幂等、无自动重试、data原样返回、请求参数不进入日志/视图。
- Aurabot 出站适配层第二片：除上面三个发送动作外，再把 5 个**只改自身资料 / 状态**的动作改道到 Core outbox 的严格名单方法 `act()` —— `set_input_status` / `modify_custom_face` / `delete_custom_face` / `set_self_longnick` / `set_qq_profile`。该片完成时 `act()` 白名单为 5 个名字；第三片末尾追加头像与新增收藏表情后为 7 个（第四片完成时为 9 个；第五片后为 10 个；第六片后为 12 个；第七片后为 14 个；第八片后为 15 个；第九片后当时为 16 个；第十一片后当前为 19 个），**没有通用 `call(action, params)` 通道**；不套消息摘要幂等（同一动作重复执行即重复请求）、不自动重试、默认超时 30000ms（与 OneBot client 同值）、失败返回 `{ok:false}` 不抛、`close()` 可中止在途请求；成功返回网关 `data` 原件。动作参数（昵称 / 签名 / 表情备注）不进日志与视图。该片完成时群管理、上传、Qzone与全部读动作仍走旧client（历史状态；后续切片见下）。
- Aurabot 出站适配层第三片（2026-11-24）：在第二片的 5 个资料动作之上**只**再加 2 个 —— `set_qq_avatar`（换机器人自己的头像）与 `add_custom_face`（往自己的收藏表情库里加一张）。判据与第二片同一条：只动机器自己的资料 / 表情库，不动群、不动别人、不传群文件。上传 / 群管理 / 群公告 / 好友申请 / Qzone 当时仍原样走旧 client（好友申请两个名字已在第四片迁走，见下条），`act()` 仍然**没有**通用 `call(action, params)` 通道。两条契约按原样保住：`set_qq_avatar` 的 `file` 三种既有形态（`base64://…` / 本机临时文件路径 / http(s) 网址）**逐字进请求体**，不归一不裁剪；`add_custom_face` 成功时把网关的 `data` 原件交回（`stickers.js` 靠 `data.emoji_id` 继续写备注、记本地库）。两者同样不做摘要幂等、不自动重试、`mode` 非 `onebot-http` 时 fail-closed 且不回落旧 client；`enabled` / `dryRun` 两道闸仍在上游（模块 facade 与 hub，本层不复制判据）。
- 离线 focused `outbox-mode-gate + aurabot-outbox-gateway + qzone-delete-guard`：outbox-mode-gate 71/71、aurabot-outbox-gateway 79/79、qzone-delete-guard 18/18、hub-onebot-guard 11/11、group-admin-role-safety 6/6、`module-onebot-policy` 24/24；全量 `test/*.test.mjs`：255/255 通过（含 `test/contacts-friend-request.test.mjs`：9 条及 `test/qzone-delete-guard.test.mjs`：18 条，钉住上游 contacts 模块的权限 / dryRun / 成功清理 / **失败路径不清 pending** 契约）；隔离的 loopback `tools/outbox-selftest.mjs`：59/59 通过（临时根 + 127.0.0.1 绑定 + 不读部署配置的三条护栏原样保留）。session-reset-route fake registrar 2/2、Hub saveMap failure fake 1/1、single-chat /reset async ordering 5/5；未访问真实网关、未读取生产配置、未部署或重启 Core。
- Aurabot 出站适配层第四片（2026-11-24）：在第三片的 7 个自身动作之上**只**再加 2 个 —— `set_friend_add_request`（通过 / 拒绝**收到的那条**好友申请）与 `set_doubt_friends_add_request`（处理被 QQ 过滤的「可能认识的人」那条）。判据在这里必须改写：前七个只动机器自己的资料 / 状态 / 表情库，不涉及第二个人；这两个动的是**机器人和另一个人的关系**，所以判据写成「只动机器人自己这一侧」（自己的资料 / 表情库 / 好友列表），不碰任何群、不碰第三方、不替别人拍板。上游 `contacts` 模块**一行未改**：`profileToolVisible` / `profilePermits` 的权限三档、仅主人私聊、`allOwner`、`dryRun`、事件 flag 的来源与缓存、成功后只清理 `friend-requests.json` 里的那一条 —— 全在模块里，本层不复制判据。两条契约按原样保住：`{ flag, approve }` 作为**同一个对象**逐字交出（`flag` 是网关签发的凭据，连 `trim` 都不套；`approve` 保持布尔，不压成 0/1 或字符串），`opts.timeoutMs = 15000`（`contacts/index.js` 那两处显式给的值）原样到出站口。`act()` 侧同样不套摘要幂等（同一条申请连点两次 = 两次请求，第二次由网关判「已处理」）、不自动重试、`mode` 非 `onebot-http` 时不发且不回落旧 client，`flag` / `approve` 不进日志 / 视图 / 记录。第四片完成时剩余10个写动作（历史状态）：上传2、群管理与群公告4、Qzone 4。

- Aurabot 出站适配层第五片（2026-11-24）：只把自有Qzone说说撤回动作 `delete_qzone_msg` 追加进Core outbox；不迁发送 / 评论 / 点赞。保留 `qzone.remove()` 的tid非空、enabled与dryRun上游门；只有请求成功resolve后才在本地history写对应 `deletedAt`，出站失败时不写且不回落旧client。删除不挂摘要幂等、不自动重试；fake测试验证失败前后 `diary.json` 完全不变、成功只标目标tid。



- Aurabot 出站适配层第六片（2026-11-24）：仅将 `upload_group_file` / `upload_private_file` 这一对明确授权的上传动作追加到Core outbox；文件上传不是“自身动作”，它们作为用户授权例外列在白名单中，不顺带迁群管理或Qzone公开互动。`hub.js` 未改：`sendFile` 仍保留 `files.enabled`、目标、绝对路径/存在/普通文件/允许目录/maxBytes、capture、全局 enabled/dryRun；每次传输 `timeoutMs=120000`。本机路径失败且大小≤min(30MB,maxMB)时由Hub调用方自行发一次 `base64://` 回落，外部URL和超限文件不回落；outbox本身无重试、无摘要去重，路径/base64/文件名不进日志/view/records。Hub fake测试覆盖两次调用和门控；module facade只有全局enabled/dryRun写门，不继承Hub文件目录/maxMB校验（当前源码无模块上传调用点）；未上传真实QQ文件、未读取生产配置、未部署/重启。

- Aurabot 出站适配层第七片（2026-11-24）：用户单独授权后，仅追加群专属头衔 `set_group_special_title` 与群公告 `_send_group_notice`；禁言/解禁 `set_group_ban`、踢人 `set_group_kick` 仍保留旧client，Qzone发帖/评论/点赞也未迁。role fresh查询失败不复用旧缓存，fresh与非fresh inflight分开；group-admin五动作要求主人本轮、群白名单及明确owner/admin角色，角色未知一律拒绝，群主专属头衔仍只允许owner。focused与全量结果见上行；hub.js未改，未执行真实群操作或部署。

- Aurabot 出站适配层第七片（2026-11-24）：在严格名单末尾只追加`set_group_special_title`与`_send_group_notice`，这是用户明确授权的群作用域例外，不顺带放行禁言/踢人或Qzone公开互动。改头衔/发公告仍要求主人本轮、群白名单、fresh角色明确为owner/admin及非dryRun；角色查询失败、未知role不复用旧缓存并fail-closed，管理员不能改群主专属头衔。禁言/解禁、踢人和Qzone发帖/评论/点赞仍走旧client。测试：group-admin-role-safety 5/5、mode-gate 71/71、gateway 79/79、全量228/228、isolated selftest 55/55；未触真实群操作、未读生产配置、未部署或重启。

- Aurabot出站适配层第八片（2026-11-24）：仅迁移本人空间说说发布`send_qzone_msg`，不迁评论/点赞。严格名单18总动作（3 send/poke +15 act），余4写动作（ban/kick/comment/like）。`qzone.post`原样保留受众规则（单次仅可收窄为self）、图片单项8MiB上限、图片读取后重读配置并重新解析受众、60秒timeout与tid回执；dryRun仍模拟成功但不外发。mode-off拒绝且不回落旧client。验证：focused 166/166、全量232/232、isolated selftest 56/56；未访问真实Qzone/QQ、未读生产配置、未部署/重启。

- Aurabot出站适配层第十片（2026-11-24，当时状态）：仅迁移空间评论`comment_qzone`；like与群ban/kick仍旧client。`sendComment`的disabled在调用前拒绝，dryRun仅模拟返回true；live仅发一次`{tid,content,target_uin?}`，timeoutMs=30000且无幂等键。mode-off拒绝、不回退client。验证：focused 170/170、全量233/233、隔离selftest 58/58；未做真实Qzone评论、未读生产配置、未部署/重启。

- Aurabot 出站适配层第十一片（2026-11-24）：按开发者授权迁移最后三个已知写action：`set_group_ban` / `set_group_kick` / `like_qzone`。保留group-admin的主人轮次、群白名单、fresh role、owner保护、dryRun门；Qzone只在已有feed筛选、like开关与全局enabled、非dryRun下点赞。最终严格名单22总（3 send/poke + 19 ACT），已知写action剩余0；未知/custom action和reads仍可能直达旧client。focused 179/179、全量239/239、隔离selftest 59/59、语法10/10；全部fake/loopback测试，无真实QQ/Qzone动作、未读生产配置、未部署或重启Core。

- Session recovery bridge source fix（2026-11-24）：`workspaceRegistry.archivedSessionIds`原为string[]，被service `toWire`按Workspace实体project，传至v4变成null项，导致`archivedSessionIds.includes(sessionId)`永不命中。源码仓新增`projectMethods`，仅对list/create/get/resolveByPath投影；6条wire tests覆盖字符串数组、实体、void archive及allowlist。bridge相关离线套件49/49通过，`node --check index.js`通过。**仅<DshHome>-tools/dsh-agent-soul-bridge源码已修**；已安装副本`<RepoRoot>/plugins/dsh-agent-soul-bridge/index.js`仍旧、未同步，未重启DSH；运行中的57251实际加载版本尚未确认。

- 单聊 `/reset` 归档竞态修复（2026-11-24）：`hub.resetChat` 改为等待archiveSession成功后才写sessions map，并在保存成功后解除live映射；archive拒绝或saveMap失败会保留映射。`commands.js` await后按成功/无映射/失败返回准确消息，不泄露session id与错误原文。新增5条fake测试覆盖pending、reject、缺service、success、save failure。API.md更新为`Promise<boolean>`。单聊focused 26/26、全量245/245；未做真实归档、未部署或重启。

- 单聊 `/reset` 归档顺序修复（2026-11-24）：`hub.resetChat` 现在返回 `Promise<boolean>`；先 await archiveSession，archive拒绝时保留磁盘与live映射；归档成功后写入map副本，写盘成功才解除内存映射。`commands.js` 等待结果：成功才确认重开；无映射说明无会话；归档失败与“归档已完成但map写失败”分别给准确消息，均不泄露session id/error。新增5条fake测试覆盖pending/reject/missing/success/save failure。reset focused 26/26、全量245/245、语法3/3；未触真实archive、未部署/重启。

- 模块 OneBot facade 策略收紧（2026-11-24，未部署）：`src/aurabot/src/core/module-onebot-policy.mjs` 从「只挡已知写」改成**写 / 读 / 未分类**三类分开判，并且写名单不再抄第二份字面量 —— `MODULE_ONEBOT_WRITE_ACTIONS` 直接取 `OUTBOX_PORT.actions`（`src/adapters/outbox.mjs`，3 send/poke + 19 act = 22 个），顺序即出站口顺序（新增名字仍只追加在末尾）。新增冻结的 `MODULE_ONEBOT_READ_ACTIONS`（19 个，每一条都在本仓有字面调用点）。判法：已知写在总开关关闭或 `dryRun=true` 时照旧拒绝（`onebot-write-blocked`、`reason: disabled | dry-run`）；**已登记读在这两种模式下照常放行**（只读动作不产生出站写）；**未分类 action 在关闭 / 试运行下同样拒绝**（同一错误码、`reason: unclassified`、stage `policy`，message 提示「确认是只读就逐字登记，不按前缀猜」）；**live 模式下未分类仍原样透传**（兼容性保留：第三方网关 / 自建 facade 的动作名盘不全，不把「没盘到」变成「突然不能用」，但这仍不是完整 capability allowlist）；空串 / 纯空白动作名在所有模式下一律 `onebot-action-invalid`。闸判顺序不变：已知写与未分类先撞 policy 闸、再轮到 `onebot-unavailable`；读动作不看总开关，但 client 缺失时仍报 `onebot-unavailable`；查表用 trim 后的名字、传给下游的 action 原样。离线盘点（13 个 facade 可达文件）：35 个字面 `onebot.call` 调用点 = **21 写 + 14 读**（与上一版盘点一致：13 个直接 + 1 个经共享 `segmentBytes` → `get_image`），无动态动作名（三处动态入口只在 host 侧 `hub.js`，不进这道闸）；`MODULE_ONEBOT_READ_ACTIONS` 里 11 个今天真的走 facade，另外 8 个目前只在 host / hub 侧调用 —— 仍登记，因为名单按动作名而非 callsite，`API.md` 本身就教模块作者用 `api.onebot('get_msg', ...)`。文档同步：`src/aurabot/src/modules/API.md`（`api.onebot` 表项、facade 说明、`api.core.onebot` 行）。验证：`module-onebot-policy` 14 → 24（新增 10 条：canonical 顺序、读名单、读在 dryRun 放行、padded 读、未分类拒绝、live 未分类透传、缺 client、config 抛错 fail-closed、空动作名、静态 callsite 盘点）、`contacts-friend-request` 9/9、`qzone-social-run-guard` 5/5、`group-admin-role-safety` 6/6、`qzone-delete-guard` 18/18、`hub-onebot-guard` 11/11、`outbox-mode-gate` 71/71、`aurabot-outbox-gateway` 79/79、`node --check` 2/2，全量 `test/*.test.mjs` **255/255**；全部 fake，未访问真实网关 / 未读生产配置 / 未部署 / 未重启。

### 1.0.86（2026-11-23）

- ECHO liveness health 不再同步打开或扫描 MetaStore；详细 authority-view 每次请求打开只读快照并在回执后关闭，打开失败明确回 `503 ECHO_STORE_UNAVAILABLE`。
- MCP 复用有界的只读 MetaStore reader；每个连接缓存 exact ECHO alignment proof。先执行真实 `SELECT` 固定 SQLite 读快照，再采样 `data_version`；proof validation 与 search 在同一 snapshot 内完成，外部 commit 后由 version 变化触发重验。Core shutdown 在 HTTP drain/超时之后关闭 pooled readers。生产只读探针（3 次同连接测试）：首次 exact validation + source-scoped query 5.46–8.60 秒；proof 热后的重复查询 2–4 毫秒；pointer open 2–6 毫秒且正文校验通过。每次均为 2 hits / 3 scanned。数据来自切换前已打开的旧本机库；计时样本不是在安装后的 1.0.86 Core 进程中采集。
- 常见的 source-scoped query 已有全局验证 proof 时可复用全库 proof；全局 proof 未缓存或外部 commit 后改变时仍重验，漂移继续 fail-closed。
- pointer open 改为读取来源身份元数据，不再为回取基础词/摘要行统计巨型 FTS 表。生产只读探针在缓存热后 pointer open 约 2–6 毫秒；TEMP regression 覆盖 FTS 漂移时仍可回取存在的基础行。
- session ID 接受宿主转义的 `~`，source ID 字符规则不变；batch builder、MetaStore 与 shadow importer 均有 TEMP 覆盖。
- JSONL byte parser 恢复错误优先级：非法 UTF-8 先于缺少 final LF 报告。
- portable packager 在任何 staging 清理之前拒绝 `data/`、token/config/env 文件及根/嵌套 symlink；6 个合成夹具通过。
- 已在本机生产目录启动并验证 Core 1.0.86：`/api/health` 返回 `ok=true`、`llmUsable=true`。本机 OneBot ingress 当前为 `RECONNECT_GAVE_UP`（不代表 Core 整体不可用；DSH control host 已连接），OneBot 事件流需要单独恢复。

> 生产性能计时是本机只读 probe，不能外推为所有安装环境保证；首次 exact validation 受 FTS 表大小影响，热 proof 查询显著更快。
>
> 发布备注（2026-11-23）：origin 当前 tags 列至 1.0.78，未列出 1.0.79–1.0.83；本地按 `src/tools/sql` 载荷路径与时间窗口比对 377 个可达提交及 3 个不可达提交，未找到这些部署 payload 的精确 Git commit；近似提交不作为 provenance 证明。旧版本构建时的外部 CI/ref 记录未取得。


### 1.0.80（2026-11-22）

**把 1.0.78 锁死的 aurabot 面板救回来 —— 判据从「带 token」换成「同源」。**

#### 病

1.0.78 我把 `/aurabot/api/*` 纳入鉴权（写面确实该挡），结果面板当场坏：

    「画板读不到插件：读不到插件状态。」

原因：那块面板的 JS 是 aurabot 自带的 `client.js`（260KB，第三方代码），
取数是 `fetch(API + p, { cache: 'no-store' })` —— **裸 fetch，不带任何 header**。

★ 而 `auth.mjs` 第 15 行那条判据「页面同源注入，前端拦截器自动带上」**只对 v4 自己的页面成立**，
对搬进来的第三方前端**不成立** —— 我不会去改那 260KB。

**这是我漏验的一步**：我验了「/aurabot 页面能拿到 token」，
没验「面板实际发出的请求带不带 token」。**拿到变量 ≠ 用上变量。**

#### 修法：换判据，不是降级

问一句：**这个口要挡的是什么？** 是「浏览器里随便一个网页发个请求就能操作我的插件」。
那正好是 CSRF，而 CSRF 的特征是**跨站**。

| 请求 | 判据 | 结果 |
|---|---|---|
| 裸 curl（无头） | 要 token | **401** |
| `Sec-Fetch-Site: same-origin` | 同源 | **200** |
| `Referer: http://127.0.0.1:7310/aurabot` | 同源 | **200** |
| `Sec-Fetch-Site: cross-site` | 跨站 | **401** |
| 外站 Referer | 跨站 | **401** |
| 带 `x-soul-token` | 凭证 | **200** |

★ `Sec-Fetch-Site` 由**浏览器自己填**，跨站请求一定是 `cross-site`/`same-site`，拿不到 `same-origin`。
★ 两道都认（也看 `Referer`）—— 有的环境不发 `Sec-Fetch-Site`，
  **面板再坏一次的代价比多写几行大得多**。
★ 本机脚本（curl / .mjs）**照旧要 token** —— 它们才是真需要凭证的调用方。
  伪造这些头需要有在本机执行的能力，而那时他本来就能读 `token.txt`。**边界没松。**

#### 配套

`needsAuth(pathname, method)` → `needsAuth(pathname, method, req)`（3 个调用点全部传入 req）。

### 1.0.79（2026-11-22）

**`mcp-proxy` 读 token 的候选路径全指错了地方 —— 而错路径上正好躺着一个 0 字节的假文件，把失败伪装成"读过了"。**

#### 病（第一版修错的地方）

1.0.78 我给 `mcp-proxy` 加了 `HUB_TOKEN`（它转发 `/mcp` 时带上 `x-soul-token`），
三个候选目录写的是 `cfg.dataDir` / `appRoot()/data` / `ROOT/data`。

**但这三个在本进程里解析出来是同一个路径** ——
`mcp-proxy.mjs` 住在 `<生产根>/app/<版本>/src/adapters/`，
所以 `appRoot()` 和 `ROOT` **都指向 `<生产根>/app/<版本>`**，而真正的 token 在**上一级**（`<生产根>/data/`）。

更坑的是：那个错路径上**真有一个 `token.txt`，只是 0 字节**。
`readFileSync().trim()` 得到 `''`，`if (t)` 判空跳过 → 循环走完 → 返回 `''` → 请求不带 header → **401**。
**日志上看不出任何异常，它"读过"了。**

#### 判据（两条，都是这次长的）

1. **路径候选列表里不许出现「三个写法指向同一个目录」的假多样性。**
   写候选之前先问：这三个真会落到不同地方吗？用 `path.resolve` 打出来看一眼。
2. **「文件存在但内容为空」必须当成没读到**，不能当成读到了一个空 token。
   这次靠 `t.length >= 16` 拦住。

#### 实测

| 路径 | 结果 |
|---|---|
| `<生产根>/app/1.0.78/data/token.txt` | ✗ 存在，**len=0**（陷阱） |
| `<生产根>/data/token.txt` | ✓ len=32 |

模拟 MCP 转发（`POST /mcp`）：

| | 结果 |
|---|---|
| 不带 token | **401** |
| 带 token | **200**，14,384 字节（真实 tools/list） |

### 1.0.78（2026-11-22）

**补一个被"另一个洞"掩护了很久的洞：`/aurabot` 的 token。**

#### 洞的形状

`/aurabot` 页面的 `window.__SOUL_TOKEN` **永远是 undefined**：
token 注入原来**只写在首页那个分支里**（`p === '/'`），
而 `PAGE_OF` 那条通用分支（`/aurabot`、`/organs`、`/yantai`、`/diary`、`/params` …）
**全是裸 readFileSync 就发出去**。

于是这个洞一直被**另一个洞**掩护着：
- 页面不带 token（因为没注入）
- 接口不要 token（因为 `/api/aurabot` 与 `/aurabot/api/*` 都不在 GUARDED 里）

**两边看起来都正常，合起来就什么都看不出来。**

#### 修法（两处必须一起，顺序不能反）

1. **先让页面真拿到 token**：把注入收成一个 `injectPage()` + `PAGE_INJECT`，
   在**所有 HTML 出口**用上（首页 + PAGE_OF 全部）。
   ★ 判据：**注入不是某个页面的特权，是所有 HTML 出口的共同义务。**
   写成每一处各贴一遍，就一定会漏 —— 而漏掉的那处不报错，只静默地不带 token。
2. **再把接口纳入鉴权**：`/api/aurabot`（状态聚合）与 `/aurabot/api/*`（模块动态路由：
   stickers / voice/* / memory/* …）**两套都加**。

★ **一个洞不能用另一个洞来兜。**
★ 顺序：**先注入再鉴权** —— 反了页面会先坏。

#### 实测（1.0.78）

| 接口 | 无 token | 有 token |
|---|---|---|
| /api/aurabot | **401** | 200 |
| /aurabot/api/status | **401** | 200 |
| /aurabot/api/state | **401** | 200 |
| /aurabot/api/config | **401** | 200 |

页面注入：`/aurabot` `/waker` `/settings` `/organs` `/yantai` `/diary` **全部拿到 token**
（在此之前，除了首页和 settings/yantai/organs 之外都是裸的）。

### 1.0.75（2026-11-22）

**这一版对着下游的两份实装反馈修，并顺手补了两个「断言滞后于代码」。**

#### 一、鉴权缺口（可致 apiKey 外流）—— 报告里最严重的一份

下游实测：`POST /api/config` **不带 token 就 200，且真的写盘**（`written:true` + 新 mtime），
能重写 `llm.apiKey` / `llm.baseUrl` / `port` / `dataDir`；
而服务端**不校验 Origin** → **浏览器里任意网页发个 `text/plain` 简单请求就能打中**
（不触发预检，CORS 都挡不住）。

**根因：闸长在内层，路由所有权在外层。**
这个项目有**两层 request 处理**：内层 `server.mjs`（mcpHandler → 鉴权 → 只读闸 → UI 路由），
外层 `core-entry.mjs`（shutdown/search/huanqi/echo/aurabot/context…，最后才转发给内层）。
**执行顺序是「外层 → 内层」—— 外层接走的路由，内层的鉴权永远看不到。**

- **治根**：在 `core-entry.mjs` 的 listener **最前面**判一次 `needsAuth`（`outerAuthGate`）。
  判据只有一份、位置只有一处、**新增外层路由自动被覆盖**。
- **兜底**：`auth.mjs` 的 `GUARDED` 补全 —— `POST /api/config`、`/api/huanqi`（`context/purge` 不可逆）、
  `/mcp`（`soul_index` 写帧 / `soul_cleanup`）、`/api/waker`（`decide` 是写判定）。
  两层都判，漏一层还有另一层。
- **★ 配套：三个页面的 token 一起补**（不然会得到「接口安全了、面板废了」）：
  · `aurabot.html:107` 读的是 `window.__SOUL_TOKEN__`（**双下划线**），而 `:859` 注入的是 `__SOUL_TOKEN` ——
    **上游拼写错误**，一直靠"接口不鉴权"掩盖着；**「注入 token」≠「页面会用」**。
  · `waker.html` 的 `api()` 从来没带过 token。
  · `settings.html` 保存配置没带 token。

#### 二、账本只读态（P14）

下游需要「一手历史档案不许被机器追加」的部署形态，而 `LedgerBase` **只有「能写」和「调用方自己保证不写」两种状态**。
唯一可行做法是改 `write()` 的**方法体** —— 侵入式、升级每次重打，而且**污染测试信号**
（自检红了分不清是上游回归还是下游改的）。

- `LedgerBase` 新增 `opts.readonly`（**默认 false，零破坏**）；`write()` 在最前面短路
  （**先于任何参数校验** —— 只读的语义是「一个字都不许落」，连"参数不合格"都不该走到分支里，
  否则会让人以为「改改参数就能写」）。
- 返回 `code: 'LEDGER_AUTH_REQUIRED'`，与下游改方法体时用的那个一致 —— **他们的调用方代码不用改**。
- `readonly: true` 时**连 `degradeFile` 都不建** —— "降级记录"本身也是一次写。
- 配置层 `config.ledger.readonly`（默认 `false`）；`mcp-tools` 与 `yantai/panel` 两处实例化都传下去。
  （否则「config 配了 readonly、面板却还能写」是比没配更坏的一种假象。）

#### 三、两个「断言滞后于代码」

- `ledger-dualwrite-selftest` 有两条断言测的是「非当前主导写 lead 要被拒」——
  **而那个闸门 2026-11-21 已按开发者要求移除**（它会锁死换届：换届恰恰是新容器写的）。
  断言跟不上代码，就会把正确的改动判成回归。已改成测「`ref` 仍必填」+「换届不再被代码拦」。
- `yantai-selftest` 的 nav 断言还在找 `/params` —— **那个地址 2026-11-13 已 302 合并进 `/settings`**。

#### 四、顺手

- `server.mjs` 注入 `window.__SOUL_VERSION`，5 个页面（dashboard / organs / params / settings / yantai）
  nav 里写死的 `v0.1.0` 改成读它。**只改启动横幅改不到这里。**

#### 验证

| 项 | 结果 |
|---|---|
| `ledger-dualwrite-selftest` | **29/29**（原 28 通过 / 2 失败） |
| `yantai-selftest` | **82/82**（原 81 通过 / 1 失败） |
| `meta-store-selftest` | **66/66** |
| `guard-http-selftest` | **6/6** |
| `verify-ledger-readonly.mjs`（新增） | **全通过**（默认能写 / 只读拒绝 / 连旁路都不落） |
| `src` 全量语法扫 | 0 失败 |

### 1.0.74（2026-11-21）

**这一版对着 1.0.73 的点评与维护清单逐条修。** 八条里五条是「在别人机器上永远看不出来」的那一类。

- **hook 从没有执行位（第四次）**：`.githooks/pre-commit` 一直是 `100644` →
  真 key 提交能成功，只留一行 `hint: ...not set as executable`。
  已 `git update-index --chmod=+x` → `100755`。
  ★ 前四次没修好，是因为**每次都在改规则，而坏的是文件模式**。
- **`make-dist` 只能在你的硬盘上跑**：`DEV`/`PROD` 写死 `<RepoRoot>` 与桌面。
  现在 `DEV = process.cwd()`、`PROD = process.env.AGENT_SOUL_PROD || process.cwd()`。
- **`verify-setup` 只改了一半**：文件名动态了，但 `<RepoRoot>/dist/` 那段路径原样留着 ——
  换台机器照样跑不了。现在版本与 dist 路径都由 `path.resolve(__dirname, '..')` 拼。
  ★ 判据：**「改成动态」要连路径一起想，只改一半等于没改。**
- **七项迁移自检假红**：六处写死版本链（`'2,3,...,11'` / `length === 10` / 「恰好六个索引」）。
  schema 到 v13 就红，而**迁移本身从来没坏过**（T23/T24 一直绿）。
  现在用 `assertChainFrom(applied, from)` 与「某些东西必须都在」表达不变量。
  **66/66。**
  ★ 病根一句话：**「恰好 N 个」把"当前状态"当成了"不变量"。**
  ★ 我第一版把 T34 两条断言合成一条，报错只显示 `got 12`，看不出是哪半挂 —— **一条断言只测一件事。**
- **`guard-http` 被鉴权打哑（第四轮）**：1/6，全是 401。
  现在**真读 token**：候选全列出来各发一次探针，用第一个非 401 的；一个都过不了 → `UNREACHABLE` + exit 1。
  **6/6。**
  ★ 为什么不能按路径读：dev 仓库的 `data/token.txt` 与正在跑的服务**不是同一个**
  （实测：生产 token → 400，dev token → 401）。**"路径对"无法自证，只有服务认了才算数。**
  ★ 子会话第一版写的是 `if (!process.env.GUARD_TOKEN) process.exit(0)` ——
  **那是把门关掉，让 1/6 变成"跳过"。跳过不是通过，是把红灯涂成绿灯。**
- **`echo` / `aurabot` / `host-scan` / `host-sessions` 的 D 盘路径**：不再用 `|| 'D:/AI/...'` 兜底。
  未配置 → 直接回 `unconfigured`，**不 spawn、不 `path.join(null, ...)` 抛 TypeError、不把本机路径报给用户**。
  ★ 与哨兵同一条判据：未配置就是未配置，不假装健康。
- **启动横幅版本号**：写死 `v0.1.0`（package.json 是 1.0.73，差整条版本线）。现在顶层读一次 package.json。
- **首启不建库**：干净目录没有 `meta.sqlite`，而它只有 `db-sync.mjs` 会建 → 检索恒 503。
  README「第一段 · 新用户」补上【①b 建索引库】和它的判据。
- **检索 503 不复位**：`search-http.mjs` 的 `storeErr` 一旦置位就不再重试。
  现在加 `fs.existsSync(dbPath)` 探测 —— 库一出现就清掉错误，不必重启进程。
- **17 个一次性脚本进仓库**：`git rm` 掉 74 个（含 `_verify` 下的探针），
  `.gitignore` 加 `/_*.mjs`。
  ★ **前导斜杠是关键**：报告建议写 `_*.mjs`，但那会连 `plugins/*/_verify/` 里的 33 个真测试一起忽略。

### 1.0.73（2026-11-21）

**这一版几乎全是「修我自己写错的判据」。** 每一条的症状都是「看起来成功了」。

- **面板 403**：`configured: !!(token && origin)` 而 `localAdminToken` 默认空串 →
  端点从设计上就调不通；写操作还要一个只活在内存里的 CSRF nonce，panel 拿不到。
  附带 client.js 那句「所有端点只接 GET」本身是错的（status/probe 是 GET，另三个是 POST）。
- **同源 GET 不带 Origin**：浏览器同源 GET 不发 Origin 头，而判据要求「Origin 必须逐字等于本实例」
  → panel 自己的请求也被挡。现在缺省视为同源，存在则严格匹配。
- **`health.control.hostCount` 恒 0**：`hub.snapshot()` 返回**数组**，我按 `snap.hosts` 读。
  字段名猜错不报错，只会永远给 0。
- **state 白名单漏字段**：`stateVia`/`fallback` 发出去又被 `snapshot` 的白名单丢掉 ——
  而 hub.mjs 的注释早就写着「新字段不加进来，等于发出去又被丢掉」。
- **pruner 三处**：`context/candidates` 在事件库里挑而 pruner 在 surface 里剪（两套判据）；
  回执丢诊断字段（`framesAffected=0` 分不出「真没东西」和「挑错 seq」）；
  适配器**静默吞掉 `dryRun`**（写 `dryRun:true` 以为只解析，实际真动刀）。
- **窗口模糊**：DPI 声明进 PE 的 `RT_MANIFEST`（`true/PM` + `PerMonitorV2` + `longPathAware`），
  实测 `GetProcessDpiAwareness` = 2。
- **安装器三 bug**：`HasFlag("/D=")` 恒假（显式目录被当成没指定、原地升级覆盖）；
  卸载按镜像名全杀（**把生产在跑的 AgentSoul 杀了**，改成按 `MainModule.FileName` 过滤）；
  `verify-setup.mjs` 硬编码 1.0.65（`--verify` 验的是一年前的包还报 PASS + 假绿灯）。
- **桥**：`agent/pre-step` 钩子按会话上报（真机读 `stateVia=agent/pre-step`、`fallback=false`）；
  补 `dsh.client` 声明（client.js 装了三个月从未加载）。
- 验证：桥全套 **90/90**、packaging smoke PASS、`index.js --selftest` 11/11、v4 selftest 9/0。
- **已知限制**：pruner 的「真剪掉 ≥1 帧」尚未在真机复现；
  lead SQL store schema v5 vs 代码要 v13（`MIGRATION_REQUIRED`）未处理。

### 1.0.70（2026-11-20）

- Galaxy：详情面板按选中臂停靠对侧；窄屏改用底部详情面板。
- ECHO：补齐 TEMP tail cursor / open-tail 回归断言；悬空 srcSeq 保持显式统计，不推断、不改写。
- Aurabot：启动协议 selftest 更新为受保护的 direct-main / preflight 结构。
- 验证边界：本版源码未执行生产 ECHO 导入，也未验收 full-core/Aurabot 实机和 bridge 发布。

### 1.0.66

源码历史记录见仓库提交；安装包资产状态以 Release 页面为准。
