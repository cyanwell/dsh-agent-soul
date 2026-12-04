# Powertools 仪表盘与概览侧栏：内核接口说明

本文对应接口约定 v1（`CONTRACT-powertools.md`），写清实现口径。约定里的字段一个都没删、含义没改；新增的字段在各节标「附加」。

- 时间一律是毫秒时间戳；金额单位是美元，未定价为 `null`。
- `display` 是内核给的显示用字符串，客户端也可以自己格式化。
- 代码位置：`src/powertools/`（遥测、存储、聚合、价格、实时状态、路由），页面 `src/web/powertools.html`，共享样式 `src/web/onyx.css`，侧栏组件 `src/web/overview-sidebar.js` 与 `.css`。

## 1. 请求遥测

### 1.1 记在哪里

- 挂钩只有一处：`src/llm/client.mjs` 的 `chat()`。开头取一个 tap，成功调 `tap.ok()`，失败或中止调 `tap.fail()`。
- 每进一次 `chat()` 记一条：
  - 流式、非流式都算；
  - `chatRetry()` 的每次重试都会再进 `chat()`，所以各记一条。
- 客户端内部「网关不认扩展字段 → 剥掉重发一次」的协商，并入同一条记录。对调用方来说，那是同一次调用。
- 进 `chat()` 时中止信号**已经**触发的调用不记：`fetch` 会立刻拒绝，没有请求发出去。`chatRetry()` 对中止也会退避重试，不这样处理的话，一次中止会记成 3 条。
- 发出前就失败的调用也记一条 `error`，`httpStatus` 为 `null`，并标 `preflight: true`。例如没配 key、协议不认。
  - 这类调用没到服务商，不说明模型不健康：不计入请求数、成功率、健康轨、分布和热力图，单独计数（见第 2 节的 `preflight`）。
  - 事件表里照常列出，可以用「未发出」搜到。
  - 网络断开、DNS 失败、连接被拒、超时**不算** `preflight`：请求已经尝试发出，记普通的 `error`（`httpStatus` 为 `null`），照常计入成功率和健康轨。
- 遥测只观察，不改行为：
  - `onDelta` 只是被包一层记首包时间，原样转发；换气掐断（`HuanqiBreak`）照样从回调里抛出去；
  - 遥测任何一步出错都吞掉，不会让一次记账失败变成一次对话失败。

### 1.2 记录字段

| 字段 | 口径 |
|---|---|
| `id` | `pt_<时间36进制>_<序号>…`，按时间可排序，用作分页游标 |
| `ts` | 请求开始时间 |
| `sessionId` | 来自请求上下文（见 1.3），拿不到为 `null` |
| `source` | `harness` / `chat` / `huanqi` / `autonomy` / `other`，见 1.3 |
| `provider` / `model` | 这次调用最终生效的供应商档案 id 与模型 |
| `thinking` | 生效的思考强度 `off/low/medium/high/max`，没设为 `null` |
| `status` | `ok`；`aborted`（调用方 abort、回合中止、换气掐断）；其余 `error` |
| `httpStatus` | 成功记 200；失败时从「LLM HTTP 4xx/5xx」取；已经收到过增量或流内报错时记 200（响应头早已是 200）；网络错误、发出前中止为 `null` |
| `error` | ≤200 字摘要，见 1.5 |
| `inputTokens` | 有效输入，含缓存读取与写入，与 `LlmClient` 的 usage 同口径。Anthropic 已合并 `cache_read` 和 `cache_creation` |
| `outputTokens` / `cacheReadTokens` / `cacheWriteTokens` | 服务商回报的值；没回报为 `null` |
| `cacheHitRatio` | `cacheReadTokens ÷ inputTokens`，输入未知或为 0 时为 `null` |
| `latencyMs` | 首包延迟：开始到第一个增量（文本或思考）。非流式、或只回工具调用没有增量时为 `null` |
| `durationMs` | 总耗时 |
| `tokensPerSec` | 输出 token ÷（总时长 − 首包延迟）；没有首包时间，或生成窗口不足 200ms 时，按总时长算 |
| `costUsd` | 读取时按**当前**价格表与口径现算，不落盘；未定价或没有用量为 `null` |
| `stream`（附加） | 是否流式 |
| `cacheDrop`（附加） | 缓存骤降标记，入库时判定，见 3.2 |
| `preflight`（附加） | 发出前就失败：错误文案以「LLM 未配置」或「未知协议」开头，且没有 HTTP 码。只可能在 `status=error` 时为 `true`。回填时，行里带了这个字段（`true` / `false`）就以字段为准；旧版本落盘、没有这个字段的行，按同一条文案补判 |

### 1.3 来源与会话从哪来

- 调用方用 `withRequestContext({ source, sessionId }, fn)` 包住调用。`AsyncLocalStorage` 会把上下文带进 `fn` 里的所有异步分支，包括回合里的每一步和每次重试。
- 也可以在 `callOpts.telemetry` 里显式给值，优先级更高。
- 现有接线：

| 入口 | source | sessionId |
|---|---|---|
| `loop.turn`（Harness 回合：`/api/turn`、联邦路由、子任务、委派工具）| `harness`，外层已有来源时沿用 | 回合的会话。嵌套回合记 `parentSessionId`（实时状态用） |
| 手机通道 `chat/mobile.mjs` | `chat` | 回合的会话 |
| Aurabot QQ 回合 `native-runtime.mjs`、Aurabot 直连 `llm-adapter.mjs` | `chat` | 回合的会话；直连没有会话 |
| 换气语义判据 `organs/huanqi-llm.mjs` | `huanqi` | 在回合里触发时沿用回合会话 |
| 其他（守卫审核、MCP 工具等）| `other`，在回合里触发时沿用回合上下文 | 同左 |

- `autonomy` 目前没有调用方：自主层已不自己跑回合。值留着给以后用。

### 1.4 存储

- 内存环形缓冲：最近 5000 条，供「请求事件」查询。
- 磁盘：`<dataDir>/powertools/requests-YYYYMM.jsonl`。
  - 月份按本地时区，保留 13 个月：当月加前 12 个月。
  - 更早的文件在启动和跨月时删除。
- 预聚合：
  - 5 分钟时间桶保留 62 天，够 30d 区间加上一个等长区间做环比；
  - 本地日期日桶保留 400 天，供 371 格热力图。
  - 都按模型分开计数。花费在查询时按当前价格表现算，改价格或切口径，历史花费立刻跟着变。
- 启动回填：
  - 绑定数据目录时，先记下各文件当前长度，只读到这个长度；回填期间新写的行已经在内存里，不会重复计数。
  - 按 4MB 一块分块读，不把整个月的文件读进内存；每 4000 行让出一次事件循环。
  - 实测（本机，Node 26）：30 万条、13 个月的记录回填约 0.6 秒，回填后常驻堆约 15MB；overview 30d 约 17ms，events 检索约 1ms，live 快照不到 1ms。
  - 绑定前就发生的请求，绑定时补写进文件。
  - overview 和 events 最多等回填 3 秒，没回填完返回 `historyLoaded: false`（附加字段）。
- 只读模式（`AGENT_SOUL_READONLY=1`）只回填，不写盘。

### 1.5 隐私

- 不记录提示词和回复内容。记录里只有时间、用量、模型、来源、会话 id 和结果。
- 错误摘要的处理：
  - 只取服务商报错的第一行，JSON 报错只取 `message`、`type`、`code`；
  - 24 字以上的引号片段（可能是回显的提示词）折叠成「…」；
  - 服务商回显了包尾的，`<runtime_tail>` 之后的内容一律折叠；
  - 密钥、Bearer、`key=` 一类打码；
  - 截到 200 字。
- 侧栏时间线里的错误详情走同一份脱敏。工具参数只取一个短字段（路径、命令、查询等，≤80 字），并做密钥打码。

### 1.6 已知限制

- 同一个 `LlmClient` 实例上的**并发**调用，用量可能串到另一条上。这是上游原有的问题：`stat.usageSeq` 是全局序号，`chat()` 自己的返回值也受影响。遥测沿用客户端给出的 usage，不另行推测。
- `chatRetry()` 每次重试都进一次 `chat()`，所以它若对「LLM 未配置」这类发出前失败重试，每次各留一条 `preflight` 记录（是否重试由上游的重试策略决定）。这些记录不进任何统计，只在事件表里多几行。

## 2. GET /api/powertools/overview

参数 `range=24h|7d|30d`，默认 `7d`，其他值返回 400。

- **区间**：当前区间是 `[now − range, now]`，环比区间是紧挨着的上一个等长区间。数据来自 5 分钟时间桶，桶按起点归属区间，边界误差 ≤ 5 分钟。
- **`kpis`**：依次为 `requests`、`tokens`、`cost`。
  - `deltaPct`：（本期 − 上期）÷ 上期 × 100，保留一位小数；上期为 0 时为 `null`。
  - `series`：sparkline 用。24h 分 24 段，7d 分 28 段，30d 分 30 段。
  - `tokens` 的值 = 输入 + 输出，输入含缓存。
  - `cost` 的值 = 已定价请求的花费：
    - 有请求但一条都没定价时为 `null`，`display` 为「未定价」；
    - 区间内没有请求时为 0；
    - 没定价时 `series` 为空数组。
  - 请求数、成功、错误都不含发出前就失败的调用（`preflight`，见 1.1）；健康轨、分布、热力图同此口径。
  - 附加字段：
    - requests：`ok`、`error`、`aborted`、`preflight`（区间内发出前就失败的次数）；
    - tokens：`input`、`output`、`cacheRead`、`cacheWrite`、`cacheHitRatio`、`withUsage`；
    - cost：`unpriced`（有用量但没定价的请求数）、`priced`、`avgUsd`。
- **`cacheHitRatio`**：Σ 缓存读取 ÷ Σ 输入，只算输入大于 0 的请求。
- **`heatmap`**：固定 371 格（53 周 × 7 天），与 `range` 无关。
  - `cells[i].date` 从 370 天前到今天（本地时区），最后一格是今天。
  - `level`：0 = 当天没有请求；1–4 = ceil(请求数 ÷ 最大值 × 4)。
  - 附加字段：
    - 每格的 `costUsd`：当天已定价请求按当前价格表算出的花费。当天没有请求、或当天的请求全都没定价时为 `null`（不是 0）。价格表为空时整张图都是 `null`，客户端据此禁用「费用」页；
    - 整体的 `maxTokens`、`maxCostUsd`、`start`、`end`；
    - `axis`：5 个刻度，下标 0/92/185/278/370，标签为 MM/DD。
- **`health`**：请求数前 8 的模型，每个模型 32 个时间桶，覆盖所选 range。
  - 桶 `state` 按桶内比例分档（两端约定，原生端与网页同一档）：
    - 没有成功也没有错误 → `empty`。中止不算成败，所以只有中止的桶也是 `empty`，桶上的 `aborted` 计数照给；
    - 没有错误 → `ok`；
    - 有错误，且 错误 ÷（成功 + 错误）≥ 0.5 → `error`；
    - 有错误，但比例低于 0.5 → `mixed`。
    - 发出前就失败的调用（`preflight`）照旧不计入。
  - 渲染颜色：`ok` 用成功色（`--success`，透明度 0.75）；`mixed` 用 warning 色（`--warning`，`#F59E0B`），透明度与成功格相同；`error` 用 error 色（`--error`，不透明）；`empty` 用底色。网页端只有中止的桶另用浅主色（`--pt-recorded`），对应设计稿的「仅记录未完成」。
  - `okRatio` = 成功 ÷（成功 + 错误），中止不计。
  - 附加字段：桶的 `end`、`aborted`，行的 `requests`，以及整体的 `healthOkRatio`。
- **`distribution`**：按模型统计，按请求数倒序；`share` 按请求数计算。
  - 附加字段：`provider`、`tokenShare`、`costShare`。
- **其他附加字段**：`window`、`totals`（含 `preflight`）、`priceMode`、`empty`、`historyLoaded`。
  - `empty` 只看请求数：区间里只有发出前失败的调用时也为 `true`，此时 `totals.preflight` 大于 0，界面据此提示去配置模型。

## 3. GET /api/powertools/events

| 参数 | 规则 |
|---|---|
| `q` | ≤200 字，多个词空格分隔，**都要命中**，大小写不敏感 |
| `model` | 精确匹配，≤120 字 |
| `status` | `ok` / `error` / `aborted` / `all`，默认 `all` |
| `source` | `harness` / `chat` / `huanqi` / `autonomy` / `other` / `all` |
| `limit` | 1–200 的整数，默认 50 |
| `before` | 上一页最后一条的 `id`，只能含 `[A-Za-z0-9_-]`，≤64 字 |
| `sessionId`（附加） | 精确匹配 |
| `cacheDrop`（附加） | `1` 只看骤降 |

- `q` 的搜索范围：模型、供应商、来源（含中文标签：对话、换气……）、会话 id、结果（含中文：成功、错误、中止）、思考深度、错误摘要、HTTP 码。骤降行还能用「骤降」「缓存异常」搜到，发出前失败的行能用「未发出」搜到。
- 参数不合法时返回 400 `{ ok:false, error, field }`。

### 3.1 排序与分页

- 按时间倒序。
- `nextBefore` 不为 `null` 时表示还有更早的记录，把它作为 `before` 传回即可。
- `before` 指向的 id 已经滚出内存时，按 id 里的时间继续往前翻。
- **范围**：只查内存里最近 5000 条（重启后从文件回填）。更早的记录只计入概览聚合。
- 附加字段：`limit`、`total`（内存里的条数）。
- `models`、`sources` 是内存记录里出现过的取值，按出现次数排序，供下拉框使用。

### 3.2 cacheDrop 判定

同时满足以下条件时为 `true`：

1. 这一条和「上一条」属于同一会话、同一来源、同一模型。不同来源的提示词本来就不同，比如换气调用；换了模型，缓存本来就不共享。
2. 两条都成功，且命中率已知。
3. 上一条 ≥ 75%，这一条 < 40%。
4. 两条相隔 ≤ 15 分钟。间隔再长，缓存过期属正常。
5. 这一条输入 ≥ 1024 token。更小的请求本来就进不了前缀缓存。

判定在入库时做，结果存在记录里，所以跨页、重启后不变。

## 4. GET / POST /api/powertools/pricing

```json
{ "currency": "USD", "mode": "standard",
  "models": [ { "group": "DeepSeek", "model": "deepseek-chat", "thinkingTags": ["Low","High"],
                "standard": { "input": 0.27, "cacheRead": 0.07, "cacheWrite": null, "output": 1.10 },
                "discount": null, "discountUntil": "", "url": "", "note": "" } ],
  "notes": [], "source": "file", "updatedAt": 0, "seenModels": [] }
```

- 单价单位是每百万 token 多少美元，范围 0–10000，留空为 `null`。
- 模型名按忽略大小写匹配请求记录里的 `model`。
- 附加字段：
  - 行上的 `discountUntil`（`YYYY-MM-DD`，界面显示「API 优惠至 MM/DD」）和 `url`（官方价格页，只收 http/https）；
  - 表上的 `source`：`default`（没有文件）、`file` 或 `memory`；
  - `updatedAt`；
  - `seenModels`：最近请求里出现过的模型，带请求数、用过的思考深度和是否已定价。界面用它提示「有请求但还没定价」，并一键加入。
- **口径**：
  - `mode=discount` 时逐字段取 `discount` 价，缺的字段回退到 `standard`。
  - 输入或输出单价缺任意一个，该模型就算未定价。
  - 缓存读取、缓存写入单价留空时按输入单价计。这是服务商不区分缓存计价时的口径。
- **花费** = (未命中输入 × 输入价 + 缓存读取 × 缓存读价 + 缓存写入 × 缓存写价 + 输出 × 输出价) ÷ 1e6。其中未命中输入 = `inputTokens − cacheReadTokens − cacheWriteTokens`。
- **POST**：
  - 接受整张表，也接受部分更新，如 `{ "mode": "discount" }`。字段限 `currency`、`mode`、`models`、`notes`。
  - 把 GET 的响应原样回写也可以：其中的只读字段 `source`、`updatedAt`、`seenModels` 直接忽略，不落盘；`notes` 里内核追加的「价格表默认留空」提示也不会被存成备注。行上内核不认识的字段同样忽略。
  - 校验失败返回 400 `{ ok:false, error, field }`，`field` 精确到 `models[2].standard.input`。
  - 会拒绝的情况：负数、超界、非数字、模型重复（忽略大小写）、空模型名、表上的未知字段（上面三个只读字段除外）、`mode` 或 `currency` 非法、非 http 网址、坏日期、`thinkingTags` 不是数组。
  - 成功后原子写入 `<dataDir>/powertools/pricing.json`（先写临时文件再改名），返回完整的表。
  - 要 token；GET 不需要。
- 磁盘上的表被手改坏时，坏行丢弃，其余照常；整个文件读不出时按空表处理。GET 不创建文件。

### 4.1 价格来源

- **不编造价格。** 2026-12 核过 `src/`、`docs/`、`native/` 和 providers 目录，仓库里没有可核实的价格数据。唯一的线索是 `docs/可搬-DSH代码清单.md` 提到 DSH 的 route-pricing，代码不在本仓库。
- 所以默认是空表：
  - 界面提示「价格表还是空的」，并可从已用模型一键开始填写；
  - 没定价的请求 `costUsd` 为 `null`，界面显示「—」，KPI 显示「未定价」，其余统计照常。
- 「重新拉取价格」没有做成联网拉取，内核不对外发请求。按钮改成「重新载入」，只从本机文件重读。

## 5. GET /api/powertools/live

不带 token 时只给状态、不给内容，见第 6 节。

参数 `sessionId`（≤200 字，不含控制字符），省略时取**最近活跃的 Harness 会话**，依次找：

1. 正在跑的顶层 Harness 会话；
2. 运行态 `activeTurns` 里的顶层回合；
3. 最近结束的顶层 Harness 会话；
4. 遥测里最近一条 `source=harness` 记录的会话。

「顶层」指不是子任务、委派子会话；手机和 QQ 的回合（`source=chat`）不算。

```json
{ "sessionId": "...", "source": "harness", "parentSessionId": null, "active": true,
  "orb": { "mode": "working", "since": 0, "label": "执行工具" },
  "task": { "title": "...", "status": "running", "headline": "正在执行：read_file", "detail": null,
            "startedAt": 0, "endedAt": null, "elapsedMs": 0, "steps": 3, "maxSteps": 120, "toolCalls": 2,
            "progress": { "done": 1, "total": 4, "pct": 0.25, "current": "写接口" } },
  "timeline": [ { "id": "...", "kind": "tool", "name": "read_file", "status": "ok", "startedAt": 0, "durationMs": 3500, "detail": "src/web/galaxy.html" } ],
  "subagents": [ { "id": "...", "sessionId": "...", "title": "...", "status": "running", "elapsedMs": 0, "steps": 2 } ],
  "background": [ { "id": "job-1", "title": "npm run build", "status": "running", "progress": null, "elapsedMs": 0, "exitCode": null } ],
  "quotas": [ { "key": "context", "group": "上下文", "label": "上下文", "window": "", "used": 0, "limit": 131072, "pct": 0.42, "level": "ok", "display": "42%" } ],
  "questions": [], "polling": { "activeMs": 1000, "idleMs": 5000 }, "generatedAt": 0 }
```

### 5.1 数据从哪来

都只读，不改运行逻辑。

- **回合事件**：`initPowertools` 给 `loop.turn` 套观察者。原方法照常调用，返回值和异常原样透传，`onEvent` 原样转发。
  - 回合开始：标题取会话最近一条用户消息（≤60 字）；「继续上一步」类消息沿用上一个标题。
  - 中止信号（`turnOpts.signal`）一触发就标记中止，不等底层回合收尾。
- **Harness 运行态**：`activeTurns` 里 `status=aborting` 视为中止中；`listSubtasks` 提供子代理列表。
- **后台任务**：`jobs.mjs` 的 `jobManager.list()`，全局，不分会话。
- **等待用户**：`ask.mjs` 的提问存储，取 open 状态、属于该会话的提问。
- **待办进度**：`todo.mjs`，`progress` = completed ÷ 总数。界面据此画 20 格点阵进度条，没有待办就不画。

### 5.2 orb.mode 映射表

| 优先级 | 条件 | mode | 含义 |
|---|---|---|---|
| 1 | 回合进行中，且收到中止信号或运行态 `aborting` | `stopped` | 正在停止 |
| 2 | 回合进行中，有运行中的子代理（Harness 子任务，或嵌套回合派出的子会话）| `connecting` | 子代理协作 |
| 3 | 回合进行中，正在执行的工具里有委派类：名字含 subagent / subtask / delegate / spawn | `connecting` | 子代理协作 |
| 4 | 回合进行中，正在执行的工具**全是**检索类：search / grep / glob / find / query / recall / read / list / fetch / web / echo / ledger / memory … | `searching` | 检索 |
| 5 | 回合进行中，正在执行其他工具：写、编辑、跑命令、未知工具 | `working` | 执行工具 |
| 6 | 回合进行中，最近收到的增量是思考（reasoning）| `solving` | 思考 |
| 7 | 回合进行中，最近收到的增量是正文（text）| `composing` | 流式回复 |
| 8 | 回合进行中，其他情况：新一步开始、工具结果回来后、尚未收到首个增量 | `connecting` | 等待模型 |
| 9 | 回合不在进行，该会话有 open 状态的 `ask_user` 提问 | `breathing` | 等待用户确认 |
| 10 | 上一回合以错误结束：返回 `error`、抛异常或 `error` 事件 | `error` | 报错 |
| 11 | 上一回合被中止 | `stopped` | 已停止 |
| 12 | 上一回合正常结束 | `complete` | 已完成 |
| 13 | 这个会话在本进程里没有回合记录，也没有提问 | `idle` | 待命 |

补充说明：

- 工具名按 `_`、`-`、`.`、`:` 切成词：先认委派，再认写类词（write / edit / run / shell / exec / patch / delete …），再认检索类词。都不像就当执行。所以 `ledger_write` 是执行，`echo_query` 是检索。
- `orb.since`：
  - 进行态是当前阶段开始的时间；
  - 终态是回合结束时间；
  - `breathing` 是提问时间；
  - `idle` 为 `null`。
- `task.status` 取 `running` / `done` / `error` / `aborted` / `waiting`（等待用户）/ `idle`。
- `task` 永远是对象。没有任何回合信息时，`status` 为 `idle`、`title` 为空串、`startedAt` 为 `null`。整个响应里可能为 `null` 的只有「确实拿不到」的值：
  - 顶层 `sessionId`：本机还没有任何 Harness 会话；
  - `orb.since`：`idle` 时；
  - `task.startedAt` / `endedAt`；
  - 额度胶囊里未知的 `used` / `limit` / `pct`；
  - `background[].progress`。
- 附加字段：`task.headline`，即标题行文案，如「正在执行：read_file」「子代理协作中（2 个）」「等待模型响应」；`task.detail`，即报错摘要或待回答的问题。
- `subagents[].status` 取 `running` / `done` / `stopped` / `error`。
- `background[].status` 也取这四个值：退出码非 0、超时都算 `error`，被杀算 `stopped`。

### 5.3 timeline

- 当前或最近一回合的步骤，最多 50 条，按时间正序。
- `kind` 的来源：
  - `tool`：工具调用，配对 `tool` 和 `tool_result` 事件；
  - `think`：思考段，或「换气掐断」；
  - `reply`：生成回复段；
  - `compact`：上下文压缩；
  - `error`：错误、步数上限、循环守卫拦截。
- `status` 取 `running` / `ok` / `error` / `aborted`。
- 回合结束时，还在 running 的条目会补上结果和耗时。
- `durationMs` 对 running 条目是到现在为止的耗时。

### 5.4 quotas：额度胶囊的映射

设计稿里是服务商的 5h / 周限额。AgentSoul 没有这种限额，映射成下面几项：

| key | group | 口径 | pct | level |
|---|---|---|---|---|
| `context` | 上下文 | 该会话最近一次有用量的请求，输入 + 输出 ÷ 模型上下文窗口。窗口只认内置目录里收录的模型，自定义模型不猜，`limit` 和 `pct` 为 `null`，`display` 显示 token 数 | 占用比例 | ≥90% `error`，≥75% `warn`（即余量不足 25%），否则 `ok` |
| `cache` | 缓存 | 该会话最近一次请求的前缀缓存命中率，`used` 为缓存读取，`limit` 为输入 | 命中率 | 这一条是骤降为 `error`；会话里第 2 条起低于 40% 为 `warn`（首条没命中是正常的）；否则 `ok` |
| `spend5h` | 花费 | 近 5 小时，全局不分会话，按当前价格表与口径 | `null` | `ok` |
| `spendWeek` | 花费 | 本周，从本地时区周一 00:00 起 | `null` | `ok` |

- `pct` 统一表示「胶囊底条的填充比例」，即占用 / 命中的比例，不是设计稿的「剩余额度」。颜色以 `level` 为准，客户端不要按 `pct` 自行推阈值。
- `label` 是行名，与 `group` 相同：`上下文`、`缓存`、`花费`。同一行的多个胶囊靠 `window` 区分（花费的 `5h` / `周`），所以按 `label` 或按 `group` 分行，结果一样。
- 花费两项只在价格表里有定价时才出现，`pct` 和 `limit` 恒为 `null`，胶囊上显示 `display`（如 `$1.23`）。附加字段 `unpriced` 是窗口内未定价的请求数。
- 附加字段 `group` 供侧栏按行分组，`display` 是胶囊右侧的文字。

### 5.5 轮询

- 回合进行中（`active: true`）每秒一次，空闲时每 5 秒一次。间隔在响应的 `polling` 里给出。
- 网页侧栏组件照此调度：
  - 面板展开时按上面的间隔；
  - 面板收起、只剩入口按钮时一律 5 秒一次，与原生端细栏模式同频。入口上的用时由本地每秒走字，不额外发请求；展开的那一刻若回合在进行，立刻补读一次；
  - 页面隐藏时暂停，回到前台立刻补读。

## 6. 鉴权、只读与错误码

- **Host 白名单**和**鉴权**沿用内核现有规则，内外两层都用 `needsAuth` 判：
  - GET / HEAD 只读不设卡；
  - `/api/powertools/*` 的其他方法要 token，即 `X-Soul-Token` 头。页面同源注入的 token 会自动带上。
- **读接口不带出会话内容**：
  - overview / events / pricing 本身只有时间、用量、模型、结果和价格，没有提示词和回复；
  - `live` 里有几处取自会话的文字。会话内容在内核里本来就要 token（`GET /api/session/*` 设卡），所以**不带 token 或 token 不对**时，`live` 照常返回 200 和同样的形状，但这些字段清空，并附 `redacted: true`：
    - `task.title` 为空串，`task.detail` 为 `null`，`task.progress.current` 为 `null`；
    - `timeline[].detail` 为空串；
    - `subagents[].title` 换成「子代理」，`background[].title` 换成「后台任务」；
    - `questions[].question` 为空串。
  - 状态、阶段、计时、计数、额度照给。网页侧栏和原生端都带 token，拿到的是完整数据。
- **只读模式**：POST 价格表被只读闸拒绝（403），GET 照常。所有 GET 都不写盘。
- **错误码**：
  - 400：参数或请求体不合法，带 `field`；
  - 401：没带或带错 token；
  - 404：未知子路由；
  - 405：方法不对；
  - 413：请求体超过 256KB；
  - 421：Host 不在白名单；
  - 500：内部错误，带 `error`。

## 7. 页面与组件

| 路径 | 内容 |
|---|---|
| `/powertools`（`/powertools.html`）| 仪表盘完整页。照其他页面走 `injectPage(PAGE_INJECT)` 注入 token |
| `/powertools?embed=1#<tab>` | 嵌入模式，由侧栏浮窗用。铺满 iframe，多出关闭按钮和「打开完整页」按钮；Esc 关闭 |
| `/onyx.css` | 共享 Onyx 设计 Token，规格 1.1。只挂在 `.onyx` 作用域下，不碰老页面的 `tokens.css`；跟随 `html[data-theme="paper"]` 切到浅色 |
| `/overview-sidebar.js` + `.css` | 概览侧栏，零依赖组件。`<script src="/overview-sidebar.js" data-autostart defer>` 自动挂载；也可以 `AgentSoulOverview.mount({ sessionId })` 手动挂载 |

- **星系页**：右下角常驻「概览」入口，显示状态点和当前阶段。
  - 点开是 320px 侧栏，可固定；固定状态记在 `localStorage`。
  - 不固定时，点外面或按 Esc 收起。
  - 详情抽屉展开时，侧栏让到抽屉左边。
  - 侧栏展开时，组件在 `<html>` 上挂 `data-ov-open`，并给出 `--ov-panel-w`（面板实际宽度）。星系页据此把 HMM 联想浮层让到面板左边：两者默认停在同一个角，不让的话面板会盖住浮层。
  - 轮询 `/api/powertools/live` 单次 10 秒超时，超时按失败处理，5 秒后重试。
- **侧栏导航行**：两端统一为四行「仪表盘」「请求事件」「价格」「设置」。
  - 「仪表盘」以浮窗打开仪表盘的概览页签；「请求事件」「价格」打开对应页签。按住修饰键点击时，照普通链接在新标签打开。
  - 「设置」跳到 `/settings`（原生端切到设置工作台）。
- **128 粒子状态球**：
  - 10 种状态，指数阻尼 k = 1 − e^(−dt·6.2)；
  - 终态收敛后退出 rAF；面板收起或页面隐藏时停帧；
  - 「减少动态效果」时直接画终态，不做连续动画。
