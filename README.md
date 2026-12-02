# agent-soul

给 AI 编程代理装一个**跨会话持续存在的「自我」**：会话原文、检索记忆、人格、账本、自主唤醒，
从宿主（DeepSeek Harness，下称 DSH）里拆出来，做成一个常驻本机的独立服务。

> 宿主负责回合，它负责记得。

- 默认只在本机 `http://127.0.0.1:7310` 提供界面、HTTP 接口、控制通道 `ws://127.0.0.1:7310/control` 和 MCP 工具（`/mcp`）。
- 不配模型也能用：存原文、建索引、检索、账本都是纯计算；需要「判断」的功能才需要模型（见下文「模型」）。
- 更新记录见 [CHANGELOG.md](CHANGELOG.md)（随安装包分发）。开发与发布手册 [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md)、
  检索设计与实测数字 [docs/ECHO.md](docs/ECHO.md) 在[源码仓库](https://github.com/cyanwell/dsh-agent-soul)里，不进安装包。

> **分支**：默认分支 `v4main` 就是当前主线（独立进程 / 独立界面 / 独立存储）。`main` 是 v3（插件形态）历史，不再维护。v4 与 v3 不兼容。

---

## 下载与安装

到 [GitHub Releases](https://github.com/cyanwell/dsh-agent-soul/releases/latest) 下载，以 Release 页面为准：

| 文件 | 什么时候用 |
|---|---|
| `AgentSoul-Setup-<版本>.exe` | 安装版：装到 `%LOCALAPPDATA%\Programs\AgentSoul`，建快捷方式，卸载不需要管理员 |
| `AgentSoul-<版本>-portable.zip` | 便携版：解压即用（含 QQ 机器人扩展） |
| `AgentSoul-<版本>-core-portable.zip` | 核心便携版：不含 QQ 机器人扩展，体积更小 |
| `AgentSoul-<版本>-aurabot-addon.zip` | QQ 机器人扩展包：解压到核心版的安装目录即补上 |
| `AgentSoul-<版本>-htmlpatch.zip` | 只换界面（已安装、只想更新页面时用） |
| `SHA256SUMS-<版本>.txt` | 校验和 |

**校验下载**（推荐）：在 PowerShell 里运行 `Get-FileHash <文件> -Algorithm SHA256`，与 `SHA256SUMS` 里对应那行比对。
`SHA256SUMS` 第二行写明了这一版是否做了代码签名；没签名的 exe，Windows 可能会提示「未知发布者」。

便携包 / 安装包自带 Node 运行时（`runtime\node.exe`）与向量模型，不需要另装 Node。
从源码运行需要 Node 22.13 及以上（用到内置的 `node:sqlite`，22.13 起不再需要实验开关；全文检索要用 FTS5，随包的 22.22.2 实测可用）。

## 第一次启动

1. 双击 `AgentSoul.exe`（必须用你自己的用户身份启动：API Key 以 Windows DPAPI 加密，只有同一用户解得开）。
2. 全新安装会自动打开**首启向导** `http://127.0.0.1:7310/setup`。每一步都显示「现在是什么状态」和「点一下能做什么」，都可以跳过：

   | 步骤 | 做什么 |
   |---|---|
   | ① 模型 | 去「设置 → 模型接入」填 API Key，或选本地模型（免 key）。不填也能用 |
   | ② 检索索引 | 启动约 15 秒后**自动建**，之后每 10 分钟增量同步；这里可以看进度、立即同步 |
   | ③ 宿主 | 显示 DSH 有没有连上；没连上会告诉你插件在安装目录的哪里 |
   | ④ 同步 DSH 会话 | 列出可能的 DSH 会话目录（只看目录在不在、有几个会话，不读内容）。**只有你选了才会同步**；「不同步」会写 `sync.enabled=false` |
   | ⑤ 运行模式 | 全部能力，或「只要记忆」的精简模式（见下文） |
   | 能力清单 / 资源占用 | 哪些功能现在能用、为什么不能用；这台机器用了多少内存和磁盘 |

   这几项都要**重启 AgentSoul 才生效**；向导会同时显示「已保存的」和「正在运行的」，不一致时提示重启。
3. 向导随时可以再打开（`/setup`）。

**验证起来了没有**（三条判据，PowerShell）：

```powershell
Get-Process AgentSoul                                         # 进程在，窗口标题是「AgentSoul — 就绪」
Get-NetTCPConnection -LocalPort 7310 -State Listen            # 7310 在听
Invoke-WebRequest http://127.0.0.1:7310/ -UseBasicParsing     # 200 且返回页面
```

启动后它会在后台查一次有没有新版本（每 24 小时最多一次）：**只提示，不下载也不安装**。不想让它查就设环境变量 `AGENT_SOUL_NO_UPDATE_CHECK=1`。

## 接 DeepSeek Harness（可选，但这是设计意图）

没有宿主也能跑（降级模式：它自己起回合、有界面、有记忆），只是没有「对话」可接。

要接 DSH：安装目录的 `plugins/` 下有两个 DSH 插件，装法见 `plugins/README.md`：

- `dsh-agent-soul-bridge` —— 控制通道：连 `ws://127.0.0.1:7310/control`，自报能力、接指令、回执（v4 主动推指令给宿主）
- `dsh-mcp-hub` —— MCP 服务托管（检索记忆中枢靠它常驻）

（同一目录下还有 `agy-agent-soul-bridge`，是给 Antigravity 宿主用的桥，接 DSH 用不到。）

在 DSH 的 profile `package.json` 的 `dsh.profile.bundles` 里加这两个包名，`pnpm install`，**重启 DSH**（插件不会热加载）。
之后向导第 ③ 步会显示「已连上」。要在 DSH 面板里点「启动 AgentSoul」，还要在 bridge 的 `cordis.patch.yml` 里写 `agentSoulRoot`（AgentSoul 的安装目录）。

也可以把下面这段直接发给你的 DSH 会话，让它自己装、自己验：

````text
帮我把 agent-soul v4 接进来。它是一个独立运行的服务，现在跑在 http://127.0.0.1:7310。
每一步都给出可核对的证据，不要只说「好了」：

① 装两个 DSH 插件：dsh-agent-soul-bridge（控制通道）与 dsh-mcp-hub（MCP 托管）。
   它们在 agent-soul 安装目录的 plugins/ 下，装法见 plugins/README.md。
   在 DSH 的 profile package.json 的 dsh.profile.bundles 里加这两个包名，pnpm install，然后重启 DSH。
   判据：GET http://127.0.0.1:7310/api/control 里 connected ≥ 1，hosts 里有 host=dsh 且 caps 含 'context'。
   （/api/session 也能看，但它要本机令牌：读 agent-soul 数据目录下的 token.txt，放进 X-Soul-Token 请求头。）

② 检索索引不用手动建（agent-soul 启动约 15 秒后会自己建）。
   判据：GET http://127.0.0.1:7310/api/index/status 的 dbExists=true 且 lastExitCode=0；
   GET http://127.0.0.1:7310/api/search?q=test 不是 503。

③ 配模型（可选）：打开 http://127.0.0.1:7310/settings，「模型接入」里填 API Key 或选本地模型，保存，重启 agent-soul。
   判据：先让它真调用一次模型（例如在 agent-soul 界面里对话一句），再看 GET http://127.0.0.1:7310/api/health：
   llmCalls > 0 且 llmUsable=true。（还没调用过时 llmUsable 也是 true；llmReady 只证明配置在。）

④ 让自主唤醒能找到我（可选）：自主默认是关的 —— 先在 http://127.0.0.1:7310/settings 的「自主」一组打开总开关。
   之后有两种做法：
   · 跟随当前主导：v4 读账本里最后一条 type=lead 的署名（优先读记忆库 meta.sqlite 里的账本表，读不到时退回
     JSONL 账本）。判据：GET http://127.0.0.1:7310/api/autonomy 的 resolved=true，leadSource 是 mo_ledger:live
     （降级时是 jsonl:last-lead）。
   · 固定一个会话：把「自主」一组的 targetSession 填成我当前会话的 id（形如 session-xxxxxxxx-...）。
     判据：GET /api/autonomy 的 targetSession 就是这个 id（固定目标时 resolved 不会变成 true，这是正常的）。

⑤ 给我一张表：每一项做了什么、怎么验的、验出来什么。失败的那一项写清卡在哪。
````

### 从 v3（插件形态）迁移

原则：**先让 v4 完整跑起来，再逐个关掉 v3，一次一个、每次重启验证**；任何一步 v4 对应功能坏了，就把 v3 插件加回去。
可以把下面这段发给你的 DSH 会话：

````text
我要从 agent-soul v3（插件形态）迁移到 v4（独立进程）。v4 已经跑在 http://127.0.0.1:7310。

★ 原则：先让 v4 完整跑起来，再逐步关掉 v3。不要反过来 —— v3 是我现在唯一的记忆层，关早了就什么都没了。

【阶段一 · 让 v4 接上（此时两个都开着）】
① 装 dsh-agent-soul-bridge 和 dsh-mcp-hub 两个插件，重启 DSH
   判据：GET http://127.0.0.1:7310/api/control 的 hosts 里有 host=dsh
② 配模型（设置页 → 模型接入），让它真调用一次后确认 GET /api/health 的 llmCalls > 0 且 llmUsable=true
③ 要用自主：先在设置页「自主」一组打开总开关，再确认 GET /api/autonomy 的 resolved=true（v4 能解析到当前主导）；
   不用自主就跳过这一步
④ 让 v4 先跑几天，观察记忆能不能检索到（soul_recall / soul_grep 工具，或 GET /api/search?q=<词>）

【阶段二 · 逐项对比，确认 v4 真的接住了】
对每一项 v3 的能力，在 v4 里找到对应物并实测（每一项都要实测出结果，不能凭「看起来有」就过）：
  记忆检索（echo）      → soul_recall / soul_grep；ECHO 词条与语义检索 soul_echo_*（要先建，见源码仓库的 docs/ECHO.md）
  换气（thinking guard）→ 三档判据 + /api/huanqi/auto（自动巡视）
  记忆压缩              → soul_compact（索引已与压缩解绑）
  心跳 / 自主            → autonomy（60 秒 tick + 账本兜底）
  台账 / 唤醒            → /waker 页 + soul_waker
  器官面板              → /organs 页

【阶段三 · 逐步禁用 v3（一次一个，每次重启验证）】
按这个顺序关，后面的依赖前面的：
  ① dsh-huanqi        —— 先确认 v4 的 /api/huanqi/auto 能扫到我
  ② dsh-soul-pruner   —— 先确认 v4 的 context/purge 能清
  ③ dsh-soul-echo     —— 先确认 v4 能检索到今天的帧
  ④ dsh-soul-heartbeat—— 先确认自主已打开、/api/autonomy 的 resolved=true 且 leadSource 是 mo_ledger:live（降级时 jsonl:last-lead）
每关一个：从 bundles 里移除 → 重启 → 再验一次 v4 对应功能没坏 → 才关下一个。
任何一步 v4 的功能坏了，就把它加回 bundles，停下来查原因，不要硬往下走。

【最后】给我一份迁移报告：每项 v3 能力、v4 对应物、实测结果、什么时间关的。
````

## 模型

| 情况 | 能用什么 |
|---|---|
| 不配模型 | 存原文、v4 会话的检索（`soul_recall` / `soul_grep` / `/api/search`）、账本、宪章审核的规则层；ECHO 词条与本地向量语义检索（不花钱，但要先建，见下文「资源占用」） |
| 配了模型 | 另外还有：换气诊断（找上下文污染点）、宪章审核的模糊判断层、没有宿主时自己起回合、手机 / QQ 的回复 |

- 云端：「设置 → 模型接入」选供应商、填 API Key。key 有三种存法（`config.json` 的 `llm` 段）：
  `apiKeyRef: "dpapi:<供应商 id>"`（推荐：Windows DPAPI 加密保存，`config.json` 里不落明文，只有同一 Windows 用户解得开；
  id 是小写的英文标识，例如 `dpapi:deepseek-official`）、`apiKeyRef: "env:<环境变量名>"`（从环境变量读）、
  或直接写 `apiKey`（明文，不建议）。
  支持 OpenAI / Anthropic / Gemini 三种协议和多家预设（DeepSeek、OpenAI、Anthropic、Gemini、OpenRouter、硅基流动、智谱、百炼、Kimi）。
- 本地（免 key）：Ollama（`http://127.0.0.1:11434/v1`）、LM Studio（`http://127.0.0.1:1234/v1`），或任何跑在本机回环地址上的 OpenAI 兼容服务；
  Ollama / LM Studio 跑在局域网另一台机器上（私网地址）也算，但协议要选 OpenAI 兼容。
- 判断「到底能不能用」：`GET /api/health` 看这几个字段 —— `llmReady`（配置在、key 解得开）、`llmUsable`（最近一次调用没失败）、
  `llmLastError`（失败原因）、`llmCalls`（调用过几次）。★ 还没调用过时 `llmUsable` 也是 `true` ——
  要确认真能用，先让它调用一次（例如在界面里对话一句），再看 `llmCalls > 0` 且 `llmUsable: true`。
  只看 `llmReady` 会被骗：它不证明账户有钱 —— `llmUsable: false` 且 `llmLastError` 带 `402 Insufficient Balance` 就是余额不足。
  `GET /api/capabilities` 列出每个功能现在能不能用、为什么。

## 精简模式：只要记忆

在向导第 ⑤ 步或「设置 → 功能模块 → 运行模式」选 `memory`（或设环境变量 `AGENT_SOUL_MODE=memory`），重启后：

- 关掉：QQ 机器人、手机通道、自主唤醒、事件接入、跨会话宪章链（leadRelay）、事件唤醒投递、出站（不会往 QQ 发消息）；
- MCP 只开放检索类工具（`soul_echo_*`、`soul_recall`、`soul_query`、`soul_grep`、`soul_frame`、`soul_sessions`、`soul_index`、`soul_health`）。

配合「核心便携版」（不含 QQ 扩展）就是最小的安装。

## 手机通道（局域网，需配对）

手机连同一个局域网，可以读最近的对话、发消息（会叫醒 agent，agent 有自己的工具）。不提供文件读写、上传、命令执行。

- **安装包里默认是关的**（`config.json` 的 `chat.enabled: false`）。要用：「设置 → 功能模块 → 手机通道」打开，重启 AgentSoul。
- 默认端口 8898。**必须先配对**：电脑上打开「设置 → 手机配对」（`/pairing`），点「生成配对码」，
  手机打开页面上列出的地址，输入 6 位配对码（10 分钟内有效、只能用一次；同一台设备最多试 5 次，所有设备合计猜错 30 次作废）。
- 配对后手机拿到的是只属于它的凭证（HttpOnly Cookie），电脑上只存凭证的哈希；`config.json` 里没有任何秘密。
- 配对页可以撤销单台设备或全部设备，立即生效。
- **残余风险**：手机通道是明文 HTTP。在不可信的 Wi-Fi（公司 / 宿舍 / 咖啡店）上，设备凭证可能被同网段的人截获后冒用 ——
  只在自己信得过的局域网里用，不放心就撤销。只接受用本机地址访问（防 DNS 重绑定）；经反向代理 / 隧道访问时，
  把那个域名写进 `config.json` 的 `chat.allowedHosts`（经代理时「同一台设备最多试 5 次」按代理的地址算，所有人共用）。
- 局域网里的人换几个地址、各猜 5 次，能把当前配对码凑满 30 次作废（猜不中，但能让你配不上）—— 配对页会提示，重新生成即可。

## QQ（Aurabot 扩展）

QQ 机器人是可选扩展：完整便携包 / 安装包里自带；核心版需要另外解压 `aurabot-addon` 到安装目录。
它通过 OneBot 网关收发消息：网关的 HTTP / WS 端口（例如 3002 / 3003）**由 OneBot 网关提供，不是 AgentSoul 自己监听的** ——
这两个端口没在听 = 网关没跑，界面里会显示「没连上网关」。

要带上网关的 token 启动时，**先退出 AgentSoul**（它是单实例：已在运行时再启动只会把旧窗口叫到前面，token 带不进去），
再用 `app\<版本>\bin\start-with-qq.cmd "<网关配置 json 的完整路径>"` 启动
（它读 `networks.wsServers[0].accessToken`，只放进本次启动的环境变量 `SOUL_ONEBOT_WS_TOKEN`；读不到 token 程序也照常启动，只是 QQ 连不上）。
`config.json` 里还要告诉 core 去哪取 token：

```json
"events": { "ingress": { "mode": "direct-ws",
  "onebot": { "wsUrl": "ws://127.0.0.1:<网关 WS 端口>", "tokenEnv": "SOUL_ONEBOT_WS_TOKEN" } } }
```

Aurabot 自己按它的会话策略处理收到的消息。core 自己的事件账（唤醒 / 台账）另有一个白名单
`events.ingress.onebot.allow`，默认一个都不收（`{ "all": false, "chats": [], "private": [] }`）—— 要用事件唤醒时再按需加。

平时不接 QQ，直接双击 `AgentSoul.exe` 即可。

## 资源占用

你这台机器的实际情况：向导的「资源占用」一节，或 `GET /api/resources`。

**默认会建什么**：v4 会话原文与它的全文索引（`meta.sqlite`，启动后自动建、定时增量）。
**默认不建**：ECHO 词条 / 摘要、句子窗口与长文本向量、图记忆 —— 它们要从会话日志另外派生
（`config.echoLive.enabled` 默认 `false`；打开后按 `echoLive.intervalSec` 增量派生，也可以用安装包里的命令行工具手动建，见源码仓库 docs/ECHO.md）。
下表的向量 / 快照 / 图记忆几行只在建了之后才占用。

估算（作者本机实测，随会话量大致线性增长）：

| 部分 | 怎么估 | 作者实测 |
|---|---|---|
| 句子窗口向量（常驻内存） | 窗口数 × 约 2 KB（512 维 × 4 字节） | 2026-11-18：21.1 万窗口 ≈ 413 MB |
| 长文本向量（常驻内存） | 词条数 × 约 2 KB | 2026-11-18：5.5 万 ≈ 107 MB |
| 向量快照（磁盘，`meta.sqlite` 旁的 `vector-cache/`） | 约等于上面两项之和 | 2026-11-18 ≈ 530 MB（11-27 时光句子窗口那一份就 ≈ 880 MB） |
| 图记忆（磁盘，`meta.sqlite` 旁的 `echo-graph.db`） | 每个节点或每条边约 230 字节 | 27.7 万节点 + 27.4 万边 ≈ 121 MB |
| 检索索引库（磁盘，`meta.sqlite`） | 与会话总量成正比 | 2072 个会话 ≈ 12 GB（作者的库里还存着 ECHO 词条、摘要与两层向量；只建全文索引时会小得多） |
| 本地向量模型（磁盘，`models/`） | 固定 | ≈ 123 MB |

可调的开关：

| 开关 | 作用 |
|---|---|
| `AGENT_SOUL_ECHO_VECTOR_CACHE=off` | 向量矩阵不常驻内存（每次查询临时建，空闲约 2 分钟后释放：省常驻内存，检索变慢，查询那一刻的峰值不变） |
| `AGENT_SOUL_ECHO_VECTOR_SNAPSHOT=off` | 不写磁盘快照（省约等于常驻大小的磁盘，冷启动变慢） |
| 运行模式 `memory` | 关掉 QQ / 手机 / 自主 / 事件接入与投递 / 出站 |

删文件之前**先退出 AgentSoul**（含托盘图标）：运行中库文件是打开着的，Windows 上删不掉。
- 可以安全删除：`vector-cache/`（快照，下次用到时重建）；`echo-graph.db`（图记忆 —— 开着 echoLive 时下次同步重建；
  用 `tools/build-echo-graph.mjs` 手动建的，删了要手动再建）。
- **不要删**：`data/sessions/`（会话原文，一切的来源）、账本文件。
- `meta.sqlite` 删了能从 v4 会话重建：退出 → 删 → 重新启动，约 15 秒后自动从头建（旧游标会自动作废）；
  从 DSH 导入的部分要重新导入。手动跑时要先告诉它安装根在哪，否则会在程序目录里另建一本库：
  在安装根的 PowerShell 里 `$env:AGENT_SOUL_HOME = (Get-Location).Path; .\runtime\node.exe .\app\<版本>\tools\db-sync.mjs`。

## 界面

| 页 | 地址 | 作用 |
|---|---|---|
| 星系（首页） | `/` | 状态总览：三水位 / 六层 / 人格层 / 会话容器 / 待答 |
| 首启向导 | `/setup` | 每一步的状态与操作、能力清单、资源占用 |
| 器官 | `/organs` | 六层明细 |
| 回声 | `/echo` | 检索索引体检 |
| 砚台 | `/yantai` | 账本 / 未结 |
| 台账 | `/waker` | 唤醒四视图 |
| 设置 | `/settings` | 全部配置（含「功能模块」一组） |
| 手机配对 | `/pairing` | 生成配对码、查看 / 撤销已配对设备 |
| QQ 机器人 | `/aurabot` | Aurabot 面板（不可用时说明原因：未安装 / 未启用 / 精简模式 / 挂载失败） |

## 数据、隐私与卸载

- 所有数据都在本机：`config.json`（配置；API Key 推荐用 DPAPI 引用，不落明文）和 `data\`（会话原文、索引、账本、`token.txt` 本机鉴权令牌、`chat-devices.json` 手机凭证哈希）。
- 会离开本机的只有：你配置的模型接口（对话上下文会发给它，这是功能本身）、检查更新时读一次版本号、你主动开启的 QQ / B 站 / 网易云等扩展功能。没有遥测。
- 主界面只监听 `127.0.0.1`；写操作需要本机令牌（页面会自动带上，脚本读 `data\token.txt` 放进 `X-Soul-Token` 头）。
  只接受用本机地址访问（防 DNS 重绑定）；经反向代理 / 隧道访问时，把那个域名写进 `config.json` 的 `allowedHosts`。手机通道见上文，需要配对。
- 卸载**不会**删 `config.json` 与 `data\` —— 它们留在原位，卸载程序会告诉你在哪；要彻底清干净自己删这两个。

## 许可

MIT
