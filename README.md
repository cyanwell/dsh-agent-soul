# agent-soul

给 AI 编程代理装一个**跨会话持续存在的「自我」**：会话原文、检索记忆、人格、账本、自主唤醒，
从宿主（DeepSeek Harness，下称 DSH）里拆出来，做成一个常驻本机的独立服务。

> 宿主负责回合，它负责记得。

- 默认只在本机 `http://127.0.0.1:7310` 提供界面、HTTP / WebSocket 控制通道和 MCP 工具。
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

便携包 / 安装包自带 Node 运行时与向量模型，不需要另装 Node。从源码运行需要 Node 22 及以上（用到内置的 `node:sqlite` 与 FTS5）。

## 第一次启动

1. 双击 `AgentSoul.exe`（必须用你自己的用户身份启动：API Key 以 Windows DPAPI 加密，只有同一用户解得开）。
2. 全新安装会自动打开**首启向导** `http://127.0.0.1:7310/setup`。每一步都显示「现在是什么状态」和「点一下能做什么」，都可以跳过：

   | 步骤 | 做什么 |
   |---|---|
   | ① 模型 | 去「设置 → 模型接入」填 API Key，或选本地模型（免 key）。不填也能用 |
   | ② 检索索引 | 启动约 15 秒后**自动建**，之后每 10 分钟增量同步；这里可以看进度、立即同步 |
   | ③ 宿主 | 显示 DSH 有没有连上；没连上会告诉你插件在安装目录的哪里 |
   | ④ 同步 DSH 会话 | 列出找到的 DSH 会话目录。**只有你选了才会读**，程序不会自己去找 |
   | ⑤ 运行模式 | 全部能力，或「只要记忆」的精简模式（见下文） |
   | 能力清单 / 资源占用 | 哪些功能现在能用、为什么不能用；这台机器用了多少内存和磁盘 |

3. 向导随时可以再打开（`/setup`）。

启动后它会在后台查一次有没有新版本（每 24 小时最多一次）：**只提示，不下载也不安装**。不想让它查就设环境变量 `AGENT_SOUL_NO_UPDATE_CHECK=1`。

## 接 DeepSeek Harness（可选，但这是设计意图）

没有宿主也能跑（降级模式：它自己起回合、有界面、有记忆），只是没有「对话」可接。

要接 DSH：安装目录的 `plugins/` 下有两个插件，装法见 `plugins/README.md`：

- `dsh-agent-soul-bridge` —— 控制通道（v4 主动推指令给宿主）
- `dsh-mcp-hub` —— MCP 服务托管（检索记忆中枢靠它常驻）

在 DSH 的 profile `package.json` 的 `dsh.profile.bundles` 里加这两个包名，`pnpm install`，**重启 DSH**（插件不会热加载）。
之后向导第 ③ 步会显示「已连上」。

也可以把下面这段直接发给你的 DSH 会话，让它自己装、自己验：

````text
帮我把 agent-soul v4 接进来。它是一个独立运行的服务，现在跑在 http://127.0.0.1:7310。
每一步都给出可核对的证据，不要只说「好了」：

① 装两个 DSH 插件：dsh-agent-soul-bridge（控制通道）与 dsh-mcp-hub（MCP 托管）。
   它们在 agent-soul 安装目录的 plugins/ 下，装法见 plugins/README.md。
   在 DSH 的 profile package.json 的 dsh.profile.bundles 里加这两个包名，pnpm install，然后重启 DSH。
   判据：GET http://127.0.0.1:7310/api/session 里能看到 host=dsh，caps 含 'context'。

② 检索索引不用手动建（agent-soul 启动约 15 秒后会自己建）。
   判据：GET http://127.0.0.1:7310/api/index/status 的 dbExists=true 且 lastExitCode=0；
   GET http://127.0.0.1:7310/api/search?q=test 不是 503。

③ 让自主唤醒能找到我（可选）：打开 http://127.0.0.1:7310/settings，
   把「自主」一组的 targetSession 填成我当前会话的 id（形如 session-xxxxxxxx-...）。
   判据：GET http://127.0.0.1:7310/api/autonomy 的 resolved=true。

④ 给我一张表：每一项做了什么、怎么验的、验出来什么。失败的那一项写清卡在哪。
````

### 从 v3（插件形态）迁移

原则：**先让 v4 完整跑起来，再逐个关掉 v3，一次一个、每次重启验证**；任何一步 v4 对应功能坏了，就把 v3 插件加回去。
对应关系：记忆检索（echo）→ `soul_echo_search` / `soul_recall`；换气 → `/api/huanqi/auto`；记忆压缩 → `soul_compact`；
心跳 / 自主 → autonomy；台账 / 唤醒 → `/waker` 页与 `soul_waker`。
建议的关闭顺序：`dsh-huanqi` → `dsh-soul-pruner` → `dsh-soul-echo` → `dsh-soul-heartbeat`（后面的依赖前面的）。

## 模型

| 情况 | 能用什么 |
|---|---|
| 不配模型 | 存原文、建索引、记忆检索（词面 + 本地向量语义检索）、账本、宪章审核的规则层 |
| 配了模型 | 另外还有：换气诊断（找上下文污染点）、宪章审核的模糊判断层、没有宿主时自己起回合、手机 / QQ 的回复 |

- 云端：「设置 → 模型接入」选供应商、填 API Key（推荐用 `dpapi:<供应商>` 引用，key 由 Windows DPAPI 加密保存，`config.json` 里不落明文）。
  支持 OpenAI / Anthropic / Gemini 三种协议和多家预设（DeepSeek、OpenAI、Anthropic、Gemini、OpenRouter、硅基流动、智谱、百炼、Kimi）。
- 本地（免 key）：Ollama（`http://127.0.0.1:11434/v1`）、LM Studio（`http://127.0.0.1:1234/v1`），或任何跑在本机回环地址上的 OpenAI 兼容服务。
- 判断「到底能不能用」：`GET /api/health` 的 `llmUsable`（最近一次真实调用是否成功；`llmReady` 只说明配置在）；
  `GET /api/capabilities` 列出每个功能现在能不能用、为什么。

## 精简模式：只要记忆

在向导第 ⑤ 步或「设置 → 功能模块 → 运行模式」选 `memory`（或设环境变量 `AGENT_SOUL_MODE=memory`），重启后：

- 关掉：QQ 机器人、手机通道、自主唤醒、事件接入；
- MCP 只开放检索类工具（`soul_echo_*`、`soul_recall`、`soul_query`、`soul_grep`、`soul_frame`、`soul_sessions`、`soul_index`、`soul_health`）。

配合「核心便携版」（不含 QQ 扩展）就是最小的安装。

## 手机通道（局域网，需配对）

手机连同一个局域网，可以读最近的对话、发消息（会叫醒 agent，agent 有自己的工具）。不提供文件读写、上传、命令执行。

- 默认端口 8898。**必须先配对**：电脑上打开「设置 → 手机配对」（`/pairing`），点「生成配对码」，
  手机打开页面上列出的地址，输入 6 位配对码（10 分钟内有效、只能用一次、输错 5 次作废）。
- 配对后手机拿到的是只属于它的凭证（HttpOnly Cookie），电脑上只存凭证的哈希；`config.json` 里没有任何秘密。
- 「撤销全部设备」立即让所有手机失效。不用就关掉：「设置 → 功能模块 → 手机通道」。

## QQ（Aurabot 扩展）

QQ 机器人是可选扩展：完整便携包 / 安装包里自带；核心版需要另外解压 `aurabot-addon` 到安装目录。
它通过 OneBot 网关收发消息。要带上网关的 token 启动时，用 `app\<版本>\bin\start-with-qq.cmd "<网关配置 json 的完整路径>"`
（token 只放进本次启动的环境变量；读不到 token 程序也照常启动，只是 QQ 连不上）。
平时不接 QQ，直接双击 `AgentSoul.exe` 即可。

## 资源占用

你这台机器的实际情况：向导的「资源占用」一节，或 `GET /api/resources`。估算（来自作者实测，按比例换算）：

| 部分 | 怎么估 | 作者实测 |
|---|---|---|
| 句子窗口向量（常驻内存） | 窗口数 × 约 2 KB（512 维 × 4 字节） | 21.1 万窗口 ≈ 413 MB |
| 长文本向量（常驻内存） | 词条数 × 约 2 KB | 5.5 万 ≈ 107 MB |
| 向量快照（磁盘，`data/vector-cache/`） | 约等于上面两项之和 | ≈ 530 MB |
| 图记忆（磁盘，`echo-graph.db`） | 每个节点 / 边约 450 字节 | 27.7 万节点 + 27.4 万边 ≈ 121 MB |
| 检索索引库（磁盘，`meta.sqlite`） | 与会话总量成正比，粗估每个会话数 MB | 2072 个会话 ≈ 12 GB |
| 本地向量模型（磁盘，`models/`） | 固定 | ≈ 123 MB |

可调的开关：

| 开关 | 作用 |
|---|---|
| `AGENT_SOUL_ECHO_VECTOR_CACHE_MAX_MB=<数字>` | 常驻向量矩阵的上限；超过的那一层不常驻、每次查询临时建（省内存，检索变慢）。默认不设上限 |
| `AGENT_SOUL_ECHO_VECTOR_CACHE=off` | 完全不常驻 |
| `AGENT_SOUL_ECHO_VECTOR_SNAPSHOT=off` | 不写磁盘快照（省约等于常驻大小的磁盘，冷启动变慢） |
| 运行模式 `memory` | 关掉 QQ / 手机 / 自主 / 事件接入 |

可以安全删除（会自动重建）：`data/vector-cache/`（快照）、`echo-graph.db`（图记忆，下次同步时重建）。
**不要删**：`data/sessions/`（会话原文，一切的来源）、账本文件；`meta.sqlite` 删了能用 `node tools/db-sync.mjs` 从 v4 会话重建，但从 DSH 导入的部分要重新导入。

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
| QQ 机器人 | `/aurabot` | Aurabot 面板（没装扩展时会说明「未安装」） |

## 数据、隐私与卸载

- 所有数据都在本机：`config.json`（配置；API Key 推荐用 DPAPI 引用，不落明文）和 `data\`（会话原文、索引、账本、`token.txt` 本机鉴权令牌、`chat-devices.json` 手机凭证哈希）。
- 会离开本机的只有：你配置的模型接口（对话上下文会发给它，这是功能本身）、检查更新时读一次版本号、你主动开启的 QQ / B 站 / 网易云等扩展功能。没有遥测。
- 主界面只监听 `127.0.0.1`；写操作需要本机令牌（页面会自动带上）。手机通道见上文，需要配对。
- 卸载**不会**删 `config.json` 与 `data\` —— 它们留在原位，卸载程序会告诉你在哪；要彻底清干净自己删这两个。

## 许可

MIT
