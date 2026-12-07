# agent-soul

从 DSH 解耦出来的**灵魂层运行时**。会话 / 事件 / 记忆 / 人格，自带，任何 harness 都能接。

> ## ⚠️ 先看分支
> 
> | 分支 | 是什么 | 状态 |
> |---|---|---|
> | **`v4main`** | **当前主线（v4 正式基座）** —— 独立进程 / Rust 原生内核 / 一镜到底双舞台 UI / 多平台宿主接入 | **活跃开发，看这个** |
> | `dev` | 日常开发集成分支（验证通过后合入 `v4main`） | 开发中 |
> | `main` | v3 历史 —— 插件形态，寄生在 DSH 里 | 不再维护 |
> 
> **`git clone` 默认分支若落到旧线，请先执行 `git checkout v4main`。**
> 
> v4 与 v3 不兼容 —— 不是升级，是换了一个东西。

---

# ★★★ 安装前请读完这一节（不读完不许安装）

## 一、它依赖什么

### 1. 内嵌 LLM（**核心功能依赖，不是可选**）

```
没有 LLM，它仍然能：收原文、建索引、记承诺、判该不该动（这些是纯计算）。
没有 LLM，它做不了：换气诊断（找上下文污染点）、记忆语义检索、任何需要判断的器官。
```

**你可以配云端 API key，也可以直接连本地模型（Ollama / LM Studio / vLLM 免 key 直接可用）。** 默认支持 13+ 主流供应商（OpenAI / Anthropic / Gemini 三协议）：

```
配置项：config.json 的 llm 段
  protocol   openai
  model      deepseek-chat
  baseUrl    https://api.deepseek.com
  apiKeyRef  dpapi:deepseek-official   （推荐，走本机 DPAPI 加密）
             或者 env:DEEPSEEK_API_KEY（环境变量）
             或者直接写 apiKey（明文，不建议）
```

★ **key 怎么填**：装好后打开 `设置` 页，`模型接入` 那一组填「API Key」，点保存。
  它会原子写盘（`.tmp` → rename）并读回来给你看。

★ **怎么验它真的能用**：`GET /api/health` 看两个字段 ——

```json
{ "llmReady": true,   // key 解得开（配置层）
  "llmUsable": true,  // **最近一次真实调用成功**（能力层）
  "llmLastError": null }
```

★★ **只看 `llmReady` 会被骗**：它只证明 key 在，不证明账户有钱。
  `llmUsable: false` + `llmLastError` 带 `402 Insufficient Balance` = 余额不足。

### 2. Node.js（>= 22.23.4 或 24.x，`node:sqlite` 的 FTS5 是 22.23.4 才进的）

本机实测用的是 v24。**没有任何第三方 npm 依赖** —— 只用 node 内置模块。

### 3. 宿主（可选，但强烈建议）

```
没有宿主：它自己起回合（降级模式），能跑，但没有「对话」可接。
有宿主：  宿主负责回合，它负责记得。★ 这才是设计意图。
```

现已构建 **5 大宿主平台兼容基座**：**DeepSeek Harness (DSH)**、**Antigravity**、**Claude Code**、**Codex (OpenAI Codex CLI)**、**ZCode**。安装后打开 `http://127.0.0.1:7310/settings`（或首次启动的 `/setup` 3 步向导），即可自动探测本机已安装宿主、查看 6 维能力矩阵并一键复制对应 MCP 配置。

---

# 安装

## A. 你有 DSH 宿主（推荐）

```
① 装 agent-soul 本体
    · 最新版及对应下载附件见 GitHub Releases：
      https://github.com/cyanwell/dsh-agent-soul/releases/latest
      选择与当前发行版对应的安装器、便携包或界面补丁；版本号与附件以 Release 页面为准。
    · ★ 卸载**不会**删你的 `config.json`（含 API Key）与 `data\`（会话/索引/账本）—— 它们留在原位，要彻底清干净自己删这两个。
    · 双击 <SOUL>\AgentSoul.exe 启动
    · ★ 必须用**当前用户身份**启动（key 是 DPAPI 密文，SYSTEM 身份解不开）
    · 启动后会**在后台查一次有没有新版本**（每 24 小时最多一次）。有就弹窗给你看更新说明，
      **只提示，不下载也不安装**——下载装不装由你决定。关掉那个窗口后同一版本不再提示。
      不想让它查：设环境变量 `AGENT_SOUL_NO_UPDATE_CHECK=1`。

② 装 DSH 侧的两个插件（缺一不可）

   **两个包已经在本仓库里了**：`plugins/dsh-agent-soul-bridge/` 和 `plugins/dsh-mcp-hub/`
   装法（放哪、加进 bundles、怎么验）见 **`plugins/README.md`**

   · dsh-agent-soul-bridge   控制通道（v4 主动推指令给宿主，caps 含 context）
   · dsh-mcp-hub             MCP 服务托管（ECHO 记忆中枢靠它常驻）

③ 打开 http://127.0.0.1:7310 看界面
```

## B. 你没有 DSH

也能跑，但只有降级模式：它自己起回合、自己有界面、自己有记忆。**没有「对话」可接。**

## 怎么启动

```bat
app\<版本>\tools\start-soul.cmd     :: 起 core（会先注入 OneBot token，再启动界面）
```

★ **必须用它启动，不要直接双击 `AgentSoul.exe`。** 那个 `.cmd` 做了一件事：
从 `<你的OneBot目录>\config\onebot_<botQQ>.json` 读 OneBot 的 `accessToken`，
塞进 `SOUL_ONEBOT_WS_TOKEN` 环境变量 —— 少了它，core 能起、界面能开，但 **QQ 那条线连不上**。

### ★ 这个脚本曾经一直是坏的（2026-11-18 修好，写在这里免得以后重踩）

坏掉的那行读 token 的 `for /f`，三个错叠在一起：

| 错 | 症状 |
|---|---|
| `in (powershell ...)` 少了**反引号** | `for /f` 把整个括号当文件名读，不是执行命令 |
| PowerShell 里用了 `$Get-Content` / `$ob.networks` | **`$` 在 cmd 里会被当变量吃掉**，变成 `=Get-Content` / `.networks` |
| 两条语句用 `;` 分隔 | PowerShell 收到的是残破表达式 |

结果 `for /f` 一个字也取不到 → 脚本走到 `if not defined SOUL_ONEBOT_WS_TOKEN` →
**`exit /b 1`，连 `AgentSoul.exe` 都没启动**。

`start-with-onebot.cmd` 里写法基本对（有反引号、直接取 `.networks`），但**管道写成了 `^|`** ——
`^` 在双引号内**不是转义符**，会原样传给 PowerShell，报
`positional parameter cannot be found that accepts argument '^'`。所以它也是坏的。

**正确写法**（两个文件都已改成这个）：

```bat
for /f "usebackq delims=" %%a in (`powershell -NoProfile -Command "(Get-Content '%CFG%' -Raw | ConvertFrom-Json).networks.wsServers[0].accessToken"`) do set "SOUL_ONEBOT_WS_TOKEN=%%a"
```

要点：`usebackq` + **反引号** = 执行命令；双引号内用**纯 `|`**（不加 `^`）；
用 `(Get-Content ...).networks` **直接取属性**，不经过 `$` 变量。

★ 另一个坑：**从 DSH 会话里用 `Start-Process` 起的 AgentSoul 会随回合被收割。**
  要它活过这一轮，用 WMI：

```powershell
$res = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{
  CommandLine = 'cmd.exe /c ""<绝对路径>\start-soul.cmd""'; CurrentDirectory = '<根目录>' }
```

  `cmd.exe /c ""...""` 这层**双引号包法**是必需的 —— 路径带空格时少一层就解析错。

### 验证起来了没有（三条判据）

```powershell
Get-Process AgentSoul                       # 进程在，MainWindowTitle = 'AgentSoul — 就绪'
Get-NetTCPConnection -LocalPort 7310 -State Listen   # HTTP 面板在听
Invoke-WebRequest http://127.0.0.1:7310/ -UseBasicParsing   # 200 且返回页面
```

★ QQ 通路是**另一条线**：`3002`（OneBot HTTP）/ `3003`（OneBot WS）由 **OneBot 网关** 提供，
  不是 AgentSoul 自己监听的。这两个端口没在听 = OneBot 网关 没跑，
  AgentSoul 界面里会显示「没连上网关」。
---

# ★★★ 两段装配提示词（复制给你的宿主会话）

> 用法：装好 agent-soul 本体后，**把下面第一段整段复制给你的 DSH 会话**。
> 它会自己装插件、自己接线、自己验证。**你不用手动改任何配置文件。**

## 第一段 · 新用户（从零装配）

````text
帮我装配 agent-soul v4。它是一个独立运行的灵魂层服务，现在跑在 http://127.0.0.1:7310。

你要做四件事，每件都要给出**可核对的证据**，不要只说「好了」：

【① 装两个 DSH 插件】
这两个是必需的，缺一个 v4 就连不上宿主：
  · dsh-agent-soul-bridge —— 控制通道（v4 主动推指令给宿主）
  · dsh-mcp-hub           —— MCP 服务托管（ECHO 记忆中枢靠它常驻）

安装方式：在 DSH 的 profile package.json 的 dsh.profile.bundles 里加这两个包名，
然后 pnpm install。装完**必须重启 DSH**（插件不会热加载）。

★ 判据：重启后 GET http://127.0.0.1:7310/api/health 里，
  sessions 应该等于你的会话数，llmReady 应该是 true。
  GET http://127.0.0.1:7310/api/session 里应该看到 host=dsh 且 caps 含 'context'。

【①b 建索引库 —— **漏了这步，检索一定 503**】
  node tools/db-sync.mjs

★ 干净的数据目录里**没有 meta.sqlite**，而它只有这个脚本会建。
  不建 → /api/search 恒 503 → 而 README 别处写着「索引在写入时产生」，
  于是会被误读成「索引机制坏了」。**实际是"建库的那只手"没被叫到。**
★ 判据：`<dataDir>/meta.sqlite` 存在且大于 0 字节；
  然后（**不重启**）`GET /api/search?q=test` 不再 503。

【② 配 API key】
打开 http://127.0.0.1:7310/settings，在「模型接入」里填 DeepSeek 的 API Key，保存。
★ 判据：/api/health 的 llmUsable 变成 true（注意不是 llmReady —— 那个只证明 key 在）。

【③ 让我能被 v4 找到】
v4 的自主循环要能解析「当前主导是谁」。它读的是 <SoulWorkspace>\02-墨.jsonl 里
最后一条 type=lead 的署名。如果那个文件不存在，就去 http://127.0.0.1:7310/settings
把 autonomy 段的 targetSession 填成你当前会话的 id（形如 session-xxxxxxxx-...）。
★ 判据：GET http://127.0.0.1:7310/api/autonomy 的 resolved 应该是 true。

【④ 报告】
给我一张表：每一项做了什么、怎么验的、验出来什么。失败的那一项写清卡在哪。
````

## 第二段 · 老用户（从 v3 迁移到 v4）

````text
我要从 agent-soul v3（插件形态）迁移到 v4（独立进程）。v4 已经跑在 http://127.0.0.1:7310。

★ 原则：**先让 v4 完整跑起来，再逐步关掉 v3。不要反过来。**
因为 v3 是你现在唯一的记忆层，关早了就什么都没了。

【阶段一 · 让 v4 接上（此时两个都开着）】
① 装 dsh-agent-soul-bridge 和 dsh-mcp-hub 两个插件，重启 DSH
② 配 API key（设置页 → 模型接入），确认 /api/health 的 llmUsable=true
③ 确认 /api/autonomy 的 resolved=true（v4 能解析到当前主导）
④ 让 v4 先跑几天，观察记忆能不能检索到（/api/echo 或 soul_search 工具）

【阶段二 · 逐项对比，确认 v4 真的接住了】
对每一项 v3 的能力，在 v4 里找到对应物并实测：

  v3 能力              → v4 对应物
  ─────────────────────────────────────
  记忆检索（echo）      → soul_search / soul_recall 工具
  换气（thinking guard）→ 三档判据 + /api/huanqi/auto（自动巡视）
  记忆压缩              → soul_compact（但索引已与压缩解绑）
  心跳 / 自主            → autonomy（60 秒 tick + 账本兜底）
  台账 / 唤醒            → /waker 页 + soul_waker
  器官面板              → /organs 页

★ 每一项都要**实测出结果**，不能凭「看起来有」就过。

【阶段三 · 逐步禁用 v3（一次一个，每次重启验证）】
按这个顺序关，因为后面的依赖前面的：

  ① dsh-huanqi           （换气）—— 先确认 v4 的 /api/huanqi/auto 能扫到你
  ② dsh-soul-pruner   （修剪）—— 先确认 v4 的 context/purge 能清
  ③ dsh-soul-echo     （记忆）—— 先确认 soul_search 能检索到今天的帧
  ④ dsh-soul-heartbeat（心跳）—— 先确认 /api/autonomy 的 leadSource 是 ledger:last-lead

★ 每关一个：从 bundles 里移除 → 重启 → 再验一次 v4 对应功能没坏 → 才关下一个。
★ 任何一步 v4 的功能坏了，就**把它加回 bundles**，停下来查原因，不要硬往下走。

【最后】
给我一份迁移报告：每项 v3 能力、v4 对应物、实测结果、什么时间关的。
````

---

# 能力（数字来自 2026-12-03 实测）

| | 数 |
|---|---|
| **MCP 工具** | **42 个** —— 34 个 `soul_*` + 8 个 `qq_*` |
| **ECHO 检索** | **6 个工具** —— 词面 / 长文本语义 / 句子窗口语义 / 图记忆推理 / 指针回取 / 状态 |
| **控制通道** | **1 条** —— v4 主动推指令与跨平台联邦投递给宿主 |
| **原生界面** | **7 栏 GPU 主程序** —— 星系·灵境（七曜旗舰主题 + `.microrig` v2 活体） / 三栏对话（右翼落地活体） / 团队 / 认知 / ECHO（含 3D 星图） / 事件 / 设置（含灵魂方舟） |
| **器官** | autonomy · compaction · context · huanqi · ledger · soul-ark · waker |
| **依赖** | **零第三方 npm 依赖**（后端纯 Node 内置 + 原生 Rust GPU 桌面端） |

## ECHO 检索：两套向量，回答两个不同的问题

索引分四层，**每层回答一个问题**。前两层是词面，后两层是语义。

| 层 | 表 | 一条是什么 | 回答的问题 |
|---|---|---|---|
| FTS5 词面 | `echo_words_fts` | 一行原文 | **哪些字面上有这个词** |
| 摘要 | `echo_summaries` + 源 seq | 一段压缩摘要 | 哪一段是**同一件事的概述** |
| 向量 · 长文本 | `echo_word_vectors` | **一个词一条向量** | **哪一段在讲这件事** |
| 向量 · 句子窗口 | `echo_word_windows` | **一个 ~192 字窗口一条向量** | **哪一句真的说了这件事** |

★ 为什么要两套：长文本向量能告诉你「这一段相关」，但**它不知道是哪一句相关的**。
  窗口层把每段切成 ~192 字的窗口各自成向量 —— 命中后直接返回**字符区间**
  （`charStart` / `charEnd`），拿到就能把原句摘出来给人看。

**模型**：`BAAI/bge-small-zh-v1.5`，512 维，q8 量化，**本地跑**（不调外部 API，不花钱）。
  默认走 **DirectML（显卡）**，起不来时**响亮回退 CPU**（日志里写 `device=cpu(回退…)`，不静默）。
  实测批处理吞吐 dml **53.0 ms/条** vs cpu 339.3 ms/条 ≈ **6.4×**。
  模型文件放在 `models/bge-small-zh/`，随载荷发。首次加载约 20 秒。
  ★ 设备差异不影响向量同一性：cpu 与 dml 的余弦实测 0.99938~0.99955（浮点噪声），
    所以 `model_key` 里**不含 device** —— 换显卡不必重算。

**去重**：同一段文本在 N 个位置出现，**embedding 只算一次**，但位置每个仍各存一份
  （检索要能回到每一处原文）。实测窗口层重复率 **38.37%**（211,640 个窗口里 130,441 个唯一文本）。

**两套模型各有一个 `model_key`**：它是整个预处理规格的 sha256。读写两侧必须逐字节一致，
  否则查到的永远是 0 条 —— 这是本项目踩过最贵的一个坑（读写两侧的 `preprocessSpec` 差了一个字段）。

```
soul_echo_search         词面 + 摘要，AND 语义，原文子串核实
soul_echo_semantic_search 向量（长文本层）—— 问「哪一段在讲这件事」
soul_echo_window_search  向量（句子窗口层）—— 问「哪一句真的说了这件事」，回字符区间
soul_echo_open           指针 → 原文（log: / v4log: / idx: / file:）
soul_echo_stats          索引状态 + 各来源游标 + FTS 计数对齐
```

★ **索引与原文的计数一旦对不上就显式报错**（`ECHO_INDEX_STALE`），
  绝不返回一份「少命中的结果」冒充正常。

### 检索有多快（2026-11-18 实测，本机 21.1 万窗口 / 5.5 万词）

| 路径 | 改前 | 改后（热） | 新进程首查 |
|---|---|---|---|
| 句子窗口语义检索 | 10.2 ~ 12.1 s | **291 ~ 353 ms** | **597 ms** |
| 长文本语义检索 | ~10.4 s | **189 ~ 247 ms** | **366 ms** |
| 词面 FTS 检索 | 0.1 ~ 6 ms | 未变 | 未变 |

★ **慢的不是磁盘，也不是算力**：把 211,640 条 / 413 MB 向量从 SQLite 读出来要 **7,408 ms**，
  而裸读同一个 413 MB 文件只要 **394 ms**。差别全在 `node:sqlite` 逐行构造 JS 对象、
  每个 BLOB 再包一个 `Uint8Array` —— **21 万次分配**。点积本身只要 308 ms。
  （`mmap_size` / `cache_size` 都实测过，**无效**，甚至更慢。）

所以做的是「不要重复搬同一份数据」，不是「少算」：

1. **向量矩阵常驻内存**（窗口层 413 MB + 词层 107 MB 连续 Float32Array）。
   检索时零 IO，只剩点积 + 部分选择（Top-10 全排序 274 ms → 部分插入 **5 ms**）。
2. **二进制快照**（`data/vector-cache/`，约 530 MB）：把矩阵摊成连续内存顺序读写，
   冷启动 8.6 s → **0.6 s**。它是加速层，**不是真相来源** —— 头部带指纹
   （向量行数 + MAX(word_ord) + 词表指纹），对不上就丢弃回库重建；
   截断/乱码一律拒用。要省这 530 MB 就设 `AGENT_SOUL_ECHO_VECTOR_SNAPSHOT=off`。
3. **不放松护栏，只挪位置**：凡是**交给调用方的结果**，返回前必然核对过当前原文
   （词层 0.62 ms / 窗口层 8.15 ms），漂移就抛 `ECHO_VECTOR_STALE`；
   全量校验放在建矩阵时做。要「每次全量校验」的老行为，设
   `AGENT_SOUL_ECHO_VECTOR_STRICT=1`。

| 开关 | 作用 |
|---|---|
| `AGENT_SOUL_ECHO_VECTOR_STRICT=1` | 完全不用缓存，每次回库并全量校验（最慢，最保险） |
| `AGENT_SOUL_ECHO_VECTOR_CACHE=off` | 关掉内存矩阵（每次回库建） |
| `AGENT_SOUL_ECHO_VECTOR_SNAPSHOT=off` | 关掉二进制快照（省 530 MB，冷启动慢回 8.6 s） |
| `AGENT_SOUL_ECHO_VECTOR_CACHE_TTL_MS` | 指纹复核间隔，默认 3000（0 = 每次都复核） |

### 图记忆：在倒排索引之上再加一层链网（2026-12-02）

倒排索引回答「哪些行含这个词」。它回答不了「这些行之间是什么关系」。
于是 6 万条命中只能一条条看，而 12 GB 的库装不进内存 —— **冷读一次 13 秒**。

图把它变成「链」：从种子沿边走，只碰一条路径上的页。

```
先取种子（FTS 排序，30 个）        49 ~ 106 ms
rowid → 词节点（只碰这几十行）       4 ms
沿边走（同会话相邻 + 压缩块成链）     2 ~ 3 ms
──────────────────────────────────────────
合计                              35 ~ 332 ms     （原全表扫描冷读 13,000 ms）
```

**边只有两种**，都来自库里已有的数据，不需要额外 embedding：

| 边 | 含义 | 实测条数 |
|---|---|---|
| `adjacent` | 同会话内 seq 相邻 —— 「上下文连着的」 | 275,449 |
| `block_chain` | 同会话内相邻的压缩块 —— 「被一起压缩的」 | 654 |

★ **为什么不建「词 → 块」的边**：那会把「块」和「块里每个词」两两相连，实测 119.9 万条
（占全部边 81%），建一次 5.6 秒，增量必超时。而「一个词属于哪个块」用
`echo_summary_src_seqs` 一查就知道 —— **不需要存成边**。
真正该连的是**块与块**：同一段对话被压缩成前后相邻的两块，那才是知识结构。

**权重口径**（开发者 2026-12-02 定：时间 > 调用 > 同会话 > 同关系）：

```js
{ seed: 0.35, time: 0.25, calls: 0.15, session: 0.15, relation: 0.10 }
```

- **seed** —— 词真正出现在这里（不是邻居）。这一项必须压得住其它项：
  不加它，实测邻居和种子同分（都是 0.696713），真命中会被邻居挤掉。
- **time** —— 半衰期式，默认 180 天
- **calls** —— `calls / (calls + 1)`：0 次得 0、1 次 .5、3 次 .75，不会无限膨胀
- **session / relation** —— 同会话、边自身 weight

**图库是独立小文件** `echo-graph.db`（约 121 MB），**主库全程只读**。
★ 这条不是洁癖：主库是 12 GB 的活库，v3 的 `echo-mcp` / `echo-svc` 一直在写它 ——
实测在主库上删 120 万行 / 建 120 万条边，全部 `database is locked`，重试 5 次也没用。
**索引层不该跟数据层抢锁。**

**工具**：`soul_echo_graph`（MCP）。与 `soul_echo_search` 并存不合并 ——
两者答案形状不同（前者「一条链」，后者「命中列表」），合并会让
「这条为什么排第一」变得不可回答。

**增量**：`syncGraph(metaDb, graphDb)` 按 rowid 水位只扫新增部分
（0 新增时实测 1 ms），已接进 `echo-live` 的同步循环 —— 一轮同步成功后顺手补图，
失败不影响同步结果（索引挂了检索还能退回全表扫）。

**从零建图**：新机器上图库不存在也没关系，`syncGraph` 会自己建表建库，
空库全量建一次约 17 秒（277,009 节点 / 273,628 边）。

## 三个根本设计

1. **索引在写入时产生** —— 写一帧，同时写一条索引。压缩不再是索引的前提。
2. **会话是裸 JSONL** —— `frames.jsonl` + `index.jsonl`，不压缩、可读、可 grep。
3. **工具守卫是单调的** —— 只允许否决，不提供 allow。

★ 第 1 条推出一个结论：**如果原文永远在、永远可查，压缩就不需要「门牌」了。**
  门牌是补丁，补的是「原文会丢」这个缺陷。

---

# 目录结构

```
src/
  index.mjs          入口（起 core、界面、控制通道）
  agent/             换气判据（process-guard / decl-window / huanqi-intervene）
  organs/            器官（autonomy / compaction / context / huanqi / ledger / waker / lead-target）
  adapters/          宿主适配（host-sessions / context-http / host-scan-http / waker-http）
  web/               界面（7 页 HTML + server.mjs）
  db/                meta.sqlite（会话帧索引 + FTS5）
  session/           会话存储（frames.jsonl）
tools/
  release.mjs        发布（打包 + 切换 + 重启）
  db-sync.mjs        索引增量同步
data/
  sessions/          会话帧
  config 等状态文件
```

---

# 界面

| 页 | 地址 | 作用 |
|---|---|---|
| **星系** | `/lumen` | **唯一的状态总览** —— 三水位 / 六层 / 人格层 / 会话容器 / 待答 |
| 概览 | `/dashboard` | 投递 / 事件 |
| 器官 | `/organs` | 六层明细（可展开）|
| 回声 | `/echo` | 索引体检 |
| 砚台 | `/yantai` | 账本 / 未结 |
| 设置 | `/settings` | 配置（含参数统计）|
| 台账 | `/waker` | 唤醒四视图 |

★ `/sphere` 和 `/params` 已并入上表，旧地址 302 重定向。

---

# 发布

## 更新记录

### 2.4.0 七曜全站换骨、三栏活体舞台与 `.microrig` v2 引擎（2026-12-07）
- **一母多相「七曜旗舰」全站换骨、黄金三栏活体对话台、L2 景深内核诊断与 `.microrig` v2 活体引擎正式发布（`v2.4.0`，详见 [`release-notes-2.4.0.md`](release-notes-2.4.0.md)）**：
  - **七曜旗舰全站换骨（`native/agent-soul-desktop/src/soul_gfx/`）**：新增 OpenGL 3.3 SDF 硬件渲染与 Vibrancy 毛玻璃子系统（含 CPU 优雅回退），将全部 7 套旗舰主题（**04 深海鲸歌** / **01 玄曜棱镜** / **02 星穹液璃** / **03 天青宋韵** / **08 白昼温室** / **09 星象仪轨** / **10 暖暮书斋**）的几何切角、2K 无字环境底图与对比度门禁（WCAG 2.1 全通过）彻底贯彻至顶栏、底栏、控件与全站 7 大工作台。
  - **黄金三栏对话工作台 × L2 景深内核诊断弹窗**：开箱即见黄金三栏与右翼 30% 无框落地活体舞台（实时呼吸/眨眼/追视/口型，聚焦与静息自适应节流降帧）；点击顶栏 `Core :7310` 或灵境核芯即可触发全屏 OpenGL L2 景深模糊与 45° 双光轨内核遥测诊断弹窗。
  - **全新 `.microrig` v2 活体引擎与四轨统一舞台（`native/agent-soul-desktop/src/stage/`）**：实装 `MicroMotionActor`（ROI 局部表情差分 + 独立零重影二阶物理弹簧 + 安全椭圆虹膜追视）、`AlphaVideoActor`（BT.709 TV-Range 消灰盒与 250ms 零闪黑交叉淡入）、`SoulRigStageActor`（根除 `1.0 - pm.a` 人工边缘白边光晕）与 Clean-Room C-ABI 外部扩展槽，覆盖灵境主舞台 / 对话右翼 / 透明悬浮桌宠三端统一驱动；开源默认内置公版大肥鱼 `abyssal-biolume.microrig` 与 9 态立绘，保留 `skin-assets-manifest.json` 外部皮肤协议供本地按需扩展。
  - **公私硬隔离与发版打包升级**：开源仓彻底清零非公版资产残留；升级 `tools/make-dist.mjs` 递归打包 `assets/v22/themes/` 全部 7 套 2K 底图与公版 `.microrig` 活体包。
  - **实测与门禁基线**：Rust 桌面端 `cargo test --release --offline`（`-D warnings`）**251 passed, 0 failed, 0 warnings**、`studio-rig` **73/73 PASS**、`AgentSoulNative.exe v2.4.0`（`17.08 MiB`）`--self-check` **11/11 PASS**、`findUserPathsInBinary` **0 hits**、`ui-module-imports` **8/8 PASS**、`v22-native-team-and-cognitive` **6/6 PASS**、`release-version-consistency` **PASS**、`.githooks/privacy-guard.mjs --check-repo` **0 violations**。

### 2.2.1 智能体团队原生护栏、对话 UI 零遮挡与深度性能降载（2026-12-07）
- **实机体验反馈热修与双端性能根治（`v2.2.1`，详见 [`release-notes-2.2.1.md`](release-notes-2.2.1.md)）**：
  - **智能体团队默认原生 v4 护栏与插件优先升级**：`soul-swarm`（`0.5.1`）与 `agent-committee`（`0.4.2`）默认宿主切为 `soul`（原生 v4 分身），默认拦截 `antigravity`/`dsh` 外部拉起返回 `HOST_SPAWN_DISABLED` 规避反代风险；新增原生回合结束自动汇报发帖并切回 `waiting` 回调，彻底消灭假性空闲监督升级告警；`src/plugins/index.mjs` 引入 Semver 版本优先让位（旧版 `data/plugins` 不再遮蔽新版一等内置核心），`team-hub.mjs` 增加 `getSwarmDetail` 安全回退，`release.mjs` 同步 `plugins/` 至本地生产根。
  - **对话工作台三处 UI 遮挡与本地化修复**：按顶栏/横幅扣减后的实时 `available_height` 与 `item_spacing.y` 精确分配消息区高度，根治输入框被底栏遮挡；为展开态 `Live Steps` 增加 `max_height(128.0)` 内置滚动区与「收起」按钮，永不把输入舱顶出屏幕；修复 `上下文换气整理` 徽章与文字重叠并将 `watermark` 等内部原因中文化。
  - **桌端 GPU/CPU 与 Core 后端深度降载**：`liquid_glass.rs` 消除每卡片每帧 FBO 销毁重建与 `glGetIntegerv` 管线停顿、`main.rs` 取消流式无节制每帧空转（实机稳定态 CPU 由 `90.6%` 降至 `16.56%`，增量 GPU 功耗仅 `+0.98 W`）；Core 侧为 `envelopes.jsonl` 引入增量缓存（4.64 MB 读取 `64.18 ms → 0.90 ms`，71×）、`sync-state.json` 空轮零重写、`echo-live` 刷图迁入独立 `Worker` + 失败指数退避、以及 `AgentLoop` 同回合规范化工具表缓存。
  - **实测与门禁基线**：Team/Swarm/Committee/Harness **64/64 PASS**、Events/v14–v16 **20/20 PASS**、ECHO/图/索引 **27/27 PASS**、Rust 桌面端 `cargo test` **223/223 PASS（0 warnings，含三档分辨率零遮挡几何断言）**、`AgentSoulNative.exe --self-check` **PASS**、`findUserPathsInBinary` **0 hits**、`privacy-guard --check-repo` **0 violations**。

### 2.2.0 旗舰视觉重塑与原生融合版（2026-12-06）
- **AgentSoul v4 旗舰级 UI 重塑、Antigravity 交互超级拼装、Team/Cognitive 一等原生融合与 SoulRig v4 升级（`v2.2.0`，详见 [`release-notes-2.2.0.md`](release-notes-2.2.0.md)）**：
  - **一母多相旗舰原生 Rust GPU 设计系统（UI 专家团评审 `93.2/100 PASS`）**：统一 `ThemePalette` 驱动 4 套世界观主题（**星穹液态玻璃 `AstralLiquidGlass`** / **月白青釉画报 `NeoCeladonEditorial`** / **极客墨石 `KineticMonolith`** / **深海鲸鸣 `DeepSeekWhale`**），通过 WCAG 2.1 自动对比度门禁、OpenGL 3.3 液态玻璃着色器、真粗体/衬线/等宽 6 档字阶、`SpringPool` 零空转物理动效与公私双轨视觉资产体系（开源默认「大肥鱼」完整 2K 背景/微纹理/Hero/16 枚徽章 Atlas，支持本地 `skin-assets-manifest.json` 无侵入覆盖私享皮肤）。
  - **Antigravity 级弹性三栏工作台与内置 Aurabot 原生控制面板**：将单体 `chat_panel.rs` 拆解为 7 模块 `src/workspace/`；新增 `Ctrl+\` 统一可折叠 5 标签右栏检视器（Artifact 交付物评审与一键 `Proceed` 回注、红绿 Diff、Media 媒体画廊 + A/B 卷帘对比、Live Focus/Steps 实时轨迹、Tool Output 800 字预览 + 按需拉取完整脱敏输出）、`Ctrl+K` 超级指令台（含四主题实时预览）与 `/` `@` 超级输入器；顶栏保留 7 大核心空间直达「事件」，并在事件中心首屏完整呈现 **内置 Aurabot Native 原生控制面板**（总开关/试运行热切换、SnowLuma 启停、人格切换、模块热重载、活跃会话与日志流及一键打开完整 `/aurabot` 控制台）。
  - **一等原生内核融合 & 社区 PR 完整采纳**：将 `soul-swarm` × `agent-committee` 合并为原生 **`src/team/`（`/api/team/*`）**，将 `dejavu` × `ECHO-HMM` 合并为原生 **`src/cognitive/`（`/api/cognitive/*`）**（均保留 `/api/p/*` 兼容路由并通过密封/非回环/只读/限流红队审计）；通过标准 Git 合并采纳 PR #45（`@aethna`）并保留完整社区贡献者记录。
  - **SoulRig v4 活体引擎 + `AffectiveDirector` 情感导演**：同步接入纯 Rust `studio-rig v4`（2D 对偶复数蒙皮、2 骨解析 Soft-IK + FABRIK、二阶惯性物理、4x MSAA + Mipmap、4 主题环境光、全 13 套 3D 编舞动作 + 6 套互斥手势槽位，100% 向下兼容 v3 模型）与 6 态视听情感联动；悬浮桌宠新增多行轻语气泡与快捷输入条。
  - **实测与门禁基线**：v2.2 核心/团队/认知/安全/打包专项回归 **30/30 PASS**、`meta-store-selftest` **66/66 PASS**、Rust 桌面端 `cargo test` **222/222 PASS（0 warnings）**、`AgentSoulNative.exe --self-check` **11/11 PASS**、`findUserPathsInBinary` **0 hits**、`.githooks/privacy-guard.mjs --check-repo` **0 violations**。

### 2.1.0 社区合流与旗舰体验版（2026-12-06）
- **AgentSoul v4 社区协作大合流与旗舰原生桌面端升级（`v2.1.0`，详见 [`release-notes-2.1.0.md`](release-notes-2.1.0.md)）**：
  - **社区三路 PR 合流与安全加固**：
    - 合并 PR #39（`@moanlixin`）：Harness `<runtime_tail>` 前缀缓存包尾、Notify 提示音与本地/API TTS、Powertools 遥测仪表盘与 Onyx 状态光球；
    - 合并 PR #44（`@OwlDreamer`）：`dejavu` 既视感 3.0、`soul-swarm`、`agent-committee` v0.4 零依赖插件与原生工作台，并补齐 `forensics.mjs` Windows 降级防注入、`/api/dejavu/*` 与 `/continuity/consume` fail-closed 鉴权、`PluginHost.registerTailProvider` 包尾接线；
    - 安全重构吸收 PR #45（`@aethna`）：原生图片对话（`Ctrl+V` 异步贴图、魔数校验、可视区 LRU、灯箱点击关闭）、自定义供应商与模型探测（DPAPI 零明文落盘、反 SSRF + 2MB 有界响应、统一 `reconfigure()` 热生效）、会话归档/恢复/删除与归档箱视图（`closeSession` 释句柄、活跃回合 409 拦截）。
  - **六项内核安全、隔离与调度架构升级（Clean-Room MIT）**：记忆受众/场景可见性隔离与读写双脱敏（`audience-policy.mjs`）、声明式 `L1/L2/L3` 能力门禁与世代绑定一次性审批票据（`guard.mjs`）+ 插件写路由内核统一鉴权、Outbox/Federation `unconfirmed` 不可自动重试终态与内核盖章 `from.adapter` / 6 轴能力校验、OS 级 SQLite `BEGIN EXCLUSIVE` 单写租约与双相 `pending -> done` WAL 回执、0-Token 注意力漏斗 / 独立话题 `closure` 检测 / 持久化 `PurposeQueue`、以及零依赖 `worker_threads + WebAssembly` 纯计算插件沙箱（`sandbox: 'wasm'`）。
  - **旗舰原生 Rust GPU 桌面端（`AgentSoulNative.exe v2.1.0`）**：内置 31 层工业级 `SoulRig v3` 3D 球面绑定模型与全 10 套编舞动作、数据驱动交互热区清单；新增 **星穹月光液态玻璃 (`MoonlightGlass`)** 与 **月白青釉浅色宣纸琉璃 (`CeladonLight`，WCAG 15.1:1)** 共 4 套主题（`Ctrl+Shift+T`）；新增 **独立无边框透明置顶悬浮桌宠视口**（`Ctrl+Shift+C`，与主窗并存、自动淡隐 HUD 与点击穿透）；Chat 右栏新增 **60FPS SoulRig 伴侣画中画 + 声纹光环 + 情绪口型联动**；补齐流体弹簧胶囊导航、全套全局快捷键与 **Win32 原生系统托盘中文右键菜单**。
  - **实测与门禁基线**：Node 核心/插件/安全回归 **94/94**、安全隔离 **143/143**、模块自检 **263/263**、Rust 桌面端 `cargo test` **195/195（0 warnings）**、`--self-check` **11/11**、`.githooks/privacy-guard.mjs --check-repo`（1,061 追踪文件）**0 violations**。

### 2.0.0 v4 Final（2026-12-03）
- **AgentSoul v4 正式终极版（`v2.0.0`）—— 图记忆关系链网进化、四域无损分层存储、DSH 级 99% 前缀缓存与正式版 Harness 对话台对齐、双世界原生 GPU 旗舰客户端与灵魂方舟**：
  - **Stage 1 · 图记忆 v2 跨平台推理关系链网（`src/db/echo-graph-builder.mjs`、`echo-graph.mjs`、`echo-graph-hmm.mjs`、`hmm-active-dispatcher.mjs`）**：
    - 在现有 `echo-graph.db` 无损兼容前提下织入三类高信噪比异构关系边：`mo_anchor`（《墨》恒星锚点，沿 `ref` 门牌与双词交集锚定全历史会话）、`semantic_bridge`（基于活跃向量模型的跨会话余弦相似语义桥）与 `co_entity`（强工程实体共现桥，自动屏蔽高频停用枢纽防星爆）；
    - HMM 扩散升级为异构边权传导 + 2 跳跨平台联想（支持 `x:<sid>|<nodeId>` 跨源目标编码与跨平台推理轨迹标注），并引入**隐式采纳正反馈（强化 `gn.calls` 与边权）+ 连续忽略软阻尼（永不删原文）**及**候选《墨》自动提炼审核队列**（`promise` 承诺类型死守人签红线拒写）；
    - 新增 `/api/echo/graph/topology`（3D 星图拓扑采样）、`/api/echo/graph/enrich`（增量幂等织网）、`/api/echo/hmm/candidates` & `/decide`。
  - **Stage 2 · 四域无损分层存储架构与可回滚迁移引擎（`src/db/vectors-store.mjs`、`archive-shard.mjs`、`tiered-storage.mjs`、`tools/migrate-tiered-storage.mjs`）**：
    - 一次规划热库 `meta.sqlite`（含 External-Content FTS5 消冗余）+ 独立向量库 `vectors.sqlite`（支持 int8 4× 量化粗排 + float32 精排两阶段无损检索与废弃 `model_key` 审计回收）+ 唯一真相源图库 `echo-graph.db`（退役旧双轨冗余表）+ 按季度只读归档分片 `archive/echo-YYYYQ#.sqlite`（透明 `ATTACH` 与 `resolveColdPtr` 检索）+ `ANALYZE` 统计维护；
    - 配套 `tools/migrate-tiered-storage.mjs`（`--dry-run` / `--shadow` / `--apply` / `--rollback`），执行冷备份 + 5 项全量无损对账门禁，任一异常自动 fail-closed 零侵入原库；新增 `/api/storage/health` 与 `/api/storage/maintain`。
  - **DSH 级 95–99% Prompt Prefix Cache 与正式版 Harness 对话对齐（`src/agent/context-manager.mjs`、`loop.mjs`、`src/llm/client.mjs`、`providers.mjs`、`session-runtime.mjs`）**：
    - 彻底根治旧版 6 大缓存杀手：冻结静态系统前缀 `Slot ①+②+③`（清除系统提示词内动态时钟/分钟数）、工具定义 `tools[]` 规范排序、以 Sticky Append-Only Epoch 替代每步滑动折叠（保留前缀逐字节不变）、Anthropic 原生 3 处 `cache_control: ephemeral` 断点、OpenAI/DeepSeek `stream_options: { include_usage: true }` 与 400 自动降级重试、精确拆分 `cacheRead / cacheWrite / cacheMiss / cacheHitRatio` 遥测；
    - 新增 `GET /api/models`、`GET /api/harness/engine`、`POST /api/harness/model` 与全三协议（OpenAI / DeepSeek / Anthropic / Gemini）**5 档思考强度（`off / low / medium / high / max`）**及单回合/会话级动态模型切换，实时推送 `cache_telemetry` SSE 帧。
  - **Stage 3 · 跨平台无打扰伴随闭环与灵魂方舟（`src/organs/soul-ark.mjs`、`src/adapters/mcp-tools.mjs`、`src/aurabot/qq-connect.mjs`）**：
    - 42 个核心 MCP 工具零增殖，仅在 HMM `loaded/updated` 时无打扰附着极简 `_hmmChain` 增量回执，`held` 状态严格 0 字节；升级 SnowLuma `5099` WebUI + Hook 超时诊断探针；
    - 新增 **Soul Ark 灵魂方舟**（`POST /api/ark/export`、`GET /api/ark/verify`、`POST /api/ark/import`），递归剥离一切敏感凭据 + 落盘前正则零泄露强制拦截 + 全文件 SHA-256 完整性清单与预演恢复；保留 `< 4KB` 应急健康页 `/health-ui`。
  - **Stage 4 · 双世界原生 Rust GPU 旗舰客户端（`AgentSoulNative.exe v2.0.0`）**：
    - **双世界完整沉浸主题（UI 暗玻璃色板 + 氛围极光 + 舞台背景 + 5 态像素锁位透明 Live2D + 差异化物理与星系观测殿）**：支持顶栏与设置画廊一键热切换 **「墨曜蝶影 · Obsidian」**（冰蓝紫晶长卷发、蓝紫晶蝶银链、墨曜天文书房与飞舞晶蝶）⇄ **「大肥鱼 · 深海鲸歌」**（钴蓝波浪长发与呆毛、鲸鳍耳、白围裙小蓝鲸、摇曳鲸尾、深海丁达尔光束与晶莹气泡），自动持久化跨重启记忆；
    - **真实生命感 Live2D**：自然随机眨眼状态机（含偶发双眨）、流式回复实时语音能量口型驱动、光标眼神轻随，以及 HMM 主动记忆线索递送气泡（点击直达 ECHO 原文）；
    - **万行面板模块化 + 全新旗舰功能**：将 10,637 行单体 `panels.rs` 拆分为 8 个清晰模块（全员 `< 2,800` 行）；新增 **60FPS 交互式 3D 记忆星图画布**（360° 拖拽旋转/滚轮缩放/鎏金《墨》锚点/跨平台桥流光/点击直开原文）、**正式版对话引擎对齐**（模型下拉 + 5 档思考强度 + 99% 缓存环形仪表盘 + 星枢 6 槽位能量条 + 多代理子任务树）、**候选《墨》审核队列**、**四域存储维护卡**、**Soul Ark 迁徙中心**、**Win32 系统托盘 + 全局 `Alt+Space` 灵犀极速唤起浮层 + 迷你桌面伴随态**；
    - 正式采纳并合入社区贡献者 `@moanlixin` 的 PR #37。

### 1.6.0 v4（2026-12-03）
- **原生 Rust GPU 桌面端成为默认主程序（100% 全功能对齐 + 视觉美学精雕）与四大后端核心引擎大升级**：
  - **原生 Rust GPU 桌面端晋升默认主程序（`AgentSoulNative.exe`）**：
    - **全 8 页 100% 主程序对齐**：统一 7 栏主导航（星系·灵境 / 对话 / 体征 / ECHO / 事件 / 插件·双核 / 设置），原生实装真 SSE 逐帧流式 `/api/turn` 对话台（75+ 工具、120/300/∞ 步数切换、实时 Steer 插话 / Abort 中止 / 一键续跑、换气一键整理、`ask_user` 内联卡片）、体征 3 子页（含换气双栖与自主治理）、ECHO 全 6 子页（4 路真检索 / SQLite《墨》/ HMM 活跃会话 5 态窗口 / 索引自动同步 / 15 项诊断哨兵 / 日记沉浸阅读器）、事件中心（Aurabot QQ 一键打通 / Waker / Ask / 入出站）、插件·双核·联邦（含原生 MCP Client Hub 增删改查与跨平台指定工作区/会话自愈投递）、设置页（13+ LLM DPAPI 加密 / 5 大宿主一键复制与专属工作区 / 6 位手机配对码 / 首启 3 步向导），底部保留 `Web 面板` 浏览器回退入口。
    - **原生应用主程序基建**：`build.rs` 通过 MinGW `windres` 将官方 256×256 图标嵌入 PE `.exe` 资源 + 窗口图标；新增 Windows 单实例互斥锁（`Local\AgentSoulNative.SingleInstance`）自动拉起已有窗口防双开；零硬编码动态探测 OneBot 配置；`Setup.cs` / `Installer.cs` / `tools/make-dist.mjs` 全面将 `AgentSoulNative.exe` 升格为默认安装主程序与桌面/开始菜单快捷方式目标（保留传统 `AgentSoul.exe` 作为回退）。
    - **旗舰级视觉美学精雕（Obsidian Aurora v3）**：双色竖向微渐变水晶暗玻璃、140–180ms 丝滑阻尼悬停与激活极光条、全站四季极光氛围底光与 160ms 切页淡入、赤道天文仪刻度环与立体球面高光星系、Live2D 斜向月辉体积光束与 24 颗浮升星萤、左侧 3px 8 类语义光条、雷达同心环双核拓扑与联邦星图画布、6 枚独立发光数字配对瓦片与纯矢量 4 步进度轨道；0 豆腐块、0 路径泄露、0 编译警告。
  - **Aurabot QQ 一键打通连接 + 完全体 Harness 承接 + `migration v12` 兼容修复**：
    - 新增 `src/aurabot/qq-connect.mjs`（`GET /api/aurabot/qq-probe` 四态精准探测 `ready / not_logged_in / auth_failed / gateway_offline` + `POST /api/aurabot/qq-connect` 一键探测、补全白名单/环境令牌、原子落盘并热重连 OneBot WS + HTTP），彻底消除配置不齐导致的 `ECONNREFUSED` / `giveup` 报错循环；
    - Aurabot 原生回合全面承接完全体内置 Harness（动态共享热重载 75+ 工具面与完整步数预算）；`src/db/schema.mjs` 兼容历史合法 `v12` 校验和且保持对篡改的严格拒绝。
  - **内置 Harness 上下文管理 + 双栖换气自愈（融合星枢六槽位架构）**：
    - 新增 `src/agent/context-manager.mjs` 与 `src/organs/huanqi-native-compact.mjs`（`POST /api/harness/compact`）：采用严格升序变化频率六槽位（`persona → manual → index → history → material → input`）保障 KV 前缀缓存逐字节稳定；历史超 2400 字符大段 `TOOL_RESULT` 自动折卷为 `v4log:<sid>#seq=<n>` 可回溯门牌（磁盘原文与最近 6 帧热尾 100% 无损）；水位达 72% 自动触发整段检查点压缩；换气引擎实现**双栖自愈**（自动识别 `native` 内置会话走本地压缩续接，DSH 宿主会话保持既有手术链路）。
  - **跨平台指定工作区 / 会话 ID 真实投递与缺失自愈链路（Antigravity + DSH + Native）**：
    - 新增 `src/federation/session-router.mjs`、升级 `plugins/agy-agent-soul-bridge/index.mjs` 与 `src/federation/{mesh,http,mcp-tools}.mjs`（`GET/POST /api/federation/workspaces`、`POST /api/federation/deliver`、`soul_federation_send` 扩展）；支持为每个宿主配置专属通信工作区，按 `host + workspace + sessionId` 真实投递；目标会话不存在或已归档时自动在目标工作区拉起新会话承接并持久化更新路由（宿主离线时诚实入队，只读模式严格硬拒 `SOUL_READONLY`）。
  - **HMM 每活跃会话独立观察/投递窗口与动态推理链**：
    - 升级 `src/db/echo-graph-hmm.mjs` 与新建 `src/organs/hmm-active-dispatcher.mjs`：为每个活跃会话（Native / DSH / Antigravity）绑定独立 `SessionObservationWindow` 五态机（`observing → loaded → held → updated → unloaded`）；话题持续期间进入 `held` 态保持 **0 重复注入且上下文前缀逐字节稳定**，仅在出现阶段性成果或链网显著演进时推进至 `updated` 刷新推理链，更换话题瞬间自动衰减回收（`unloaded`），并真实投递至当前活跃会话。

### 1.5.1 v4（2026-12-03）
- **原生 Rust GPU 桌面端旗舰 UI 重构、内置完全体 Harness（解除 12 步硬限 + 全量 75+ 灵魂/插件工具桥接）与 1.5.0 外部核验全项清零**：
  - **原生 Rust GPU 桌面端高定美学重制（`AgentSoulNative.exe`）**：
    - 新建 `ui_kit.rs` 全套 19 种 `egui::Painter` 抗锯齿矢量图标与「墨曜极光 Obsidian Aurora v2」暗玻璃组件库，**彻底消除 Windows `msyh.ttc` 下的所有 `□` 豆腐块符号与白底/刺眼纯色默认控件**（单测源码级静态门禁 + 控件亮度门禁）。
    - **3D 透视星系舞台（`galaxy.rs`）**：重构为 26 层连续指数衰减体积辉光星核 + 双层反向星盘刻线 + 60° 黄金相位分布的 3D 倾斜透视 Z-Depth 分层星轨 + 10 节彗尾光点 + 4 轮防重叠玻璃标签 + 140 颗三层视差星尘；新增底部共享 Soul 六层（`0 核球总览 · Ⅰ–Ⅵ`）一镜到底胶囊 Dock、丝滑镜头推拉与右侧半透明毛玻璃层详情滑出抽屉。
    - **Live2D 二级物理编舞舞台（`live2d.rs`）**：升级 7 节点二级耦合阻尼弹簧物理 + 36×3 共享顶点单 draw-call GPU Mesh 解剖学柔变形 + 300ms 光学交叉淡入淡出 + 20 层体积极光背光与 3D 月辉法阵 + 5 套多阶段连贯编舞与蓝紫双螺旋晶蝶阵，与 Soul 六层光谱一镜到底联动。
    - **五大工作台全面高定化并接通 v1.5.0 全部接口（`panels.rs` / `models.rs` / `api.rs`）**：体征环形仪表与实时延迟火花折线、ECHO 四路真检索与原文抽屉、SQLite《墨》主动记忆分类流/受控写入/双向溯源、HMM 图脉冲 Top-1 主推卡与可视化推理链时间轴、GPU 矢量双核拓扑星轨画布与跨平台联邦星际节点连线画布。
  - **内置完全体 Harness（真正可用的双核引擎）**：
    - 彻底移除 `src/agent/loop.mjs` 的 `MAX_STEPS = 12` 硬上限，默认升级为 **120 步**（支持 `config.harness.maxSteps` / 请求级覆盖 / `0` 无限续航 + 500 步防失控兜底）；新增智能重复死循环守卫（先温和提醒换策略、持续无进展再熔断）、近限 3 步温柔提示、结构化 `step_limit` 一键续跑回执、只读工具批并发执行、以及完整 `AbortSignal` 优雅中止与实时 `Steer` 纠偏注入。
    - 新增 `src/harness/soul-tools-bridge.mjs`：将 AgentSoul v4 全部 42 个 `soul_*` / `qq_*` 工具（ECHO 检索、SQLite《墨》读写溯源、HMM 脉冲、人格/自我/换气/跨平台联邦）、4 个原生多会话编排工具（`harness_spawn_subtask` / `list_subtasks` / `steer` / `abort`）以及热重载插件动态工具完整桥接进原生 Harness（工具面升级至 75+），100% 复用 `write-manifest.mjs` 与只读/人签安全闸门。
    - `POST /api/turn` 全面路由至 `harnessRuntime.runTurn()`；对话页 `/chat` 新增 `120 步 / 300 步 / ∞ 无限` 切换胶囊、流式实时步数胶囊、运行中 `⚡ 插话` 与 `⏹ 停止`、以及 `▶ 继续执行 (+80 步)` / `(∞)` 一键无缝续跑。
  - **1.5.0 外部核验全项清零与跨平台工程加固**：
    - 全仓 10 处 `clampInt` 修复（彻底根治 `limit=null` 静默被夹成 `1` 的 P0 Bug，并补强不传 `limit`/`context` 的硬单测）；
    - 新增 `.gitattributes` 锁定 `tools/fixtures/** -text` 保障 CRLF 字节保真；修复 Linux 容器下 `direct-main-preflight-selftest` 与 `echo-index-source-snapshot-import-selftest` 跨平台路径断言；
    - 补齐 `package.json` 测试/构建脚本（`npm test` / `build:kernel` / `build:desktop`，开发测试前需先编译 `native/agent-soul-kernel`）与 `config.release.json` 的 `echoLive`/`ledger` 默认模板段；首装种子失败改为脱敏警告日志不再静默吞错。

### 1.5.0 v4（2026-12-03）
- **原生 Rust GPU 桌面端、SQLite 主动记忆《墨》、HMM 图脉冲单条主动推送与全量工程加固正式版**：
  - **纯原生 Rust GPU 桌面客户端（`native/agent-soul-desktop` → `bin/AgentSoulNative.exe`）**：基于 `eframe/egui`（OpenGL GPU 渲染）+ `tokio/hyper` 打造，**零 WebView2、零浏览器套壳、零外部 MinGW DLL 依赖**（~9.8 MB），自带 Windows 系统中文字体加载（`msyh.ttc`）、Windows JobObject 进程树生命周期管理（支持取消「关窗停 Core」时主动清除 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`）、6 大实连 API 工作台与 `--self-check` 无头自检，`findUserPathsInBinary` 零路径泄露。
  - **《墨》主动记忆全面启用 SQLite（`mo_ledger`）并退役 JSONL**：落地 `src/db/ledger-migration.mjs`、`tools/migrate-ledger-to-sqlite.mjs` 与 SQLite-Only `src/organs/ledger-service.mjs`（0 字节写 JSONL），支持跨进程 `meta-lock` 幂等迁移与只读退役凭据（`.retired.json`）；开放受控主动记忆写通道（`soul_ledger_append` / `POST /api/ledger/append`，放行 `fact/gain/loss/shelved/persona/container`，`promise` 死守人签双闸与 SQLite `MO_PROMISE_DELEGATED`）；新增 `ref` 门牌强校验与 **墨 ⇄ ECHO 双向追溯**（`soul_ledger_trace` / `GET /api/ledger/trace/:rowId`）及首装防空种子。
  - **ECHO 图记忆 HMM 会话级临时权重 & Top-1 专注主动推送**：新增 `src/db/echo-graph-hmm.mjs`、`src/web/echo-query-http.mjs` 与 `soul_echo_pulse` MCP 工具；临时权重随会话推进沿图边（`adjacent`/`same_block`/`block_chain`）逐步抬升，突破阈值时**每次严格只推送 1 条最强相关记忆（Top-1）**并附带完整可追溯推理链路（`Seed → Edge → Activated Node → Ptr`）；换话题自动衰减回收旧权重，仅真正采纳打开时记入 `gn.calls + 1`；同步接入 `AgentLoop` 回合前自动联想。
  - **Rust 内核 `v0.4.0` 与大库事件循环零冻结根治**：消除 `store.rs` 中 `(size / 420.0)` 估算改用 `memchr` 流式精确计行与缓存；新增 `POST /kernel/fs/sweep-stats` 并发目录扫描与 15s/30s TTL 缓存；将 `/api/echo/authority-view` 与 `/api/search` 在超大库上的耗时查询全部卸载至独立 `worker_threads` 并设保护熔断，取消开机无条件 139s 句窗矩阵同步阻塞，常驻内存由 ~1.1 GB 压降至 ~80 MB、并发 `/api/health` 保持毫秒级响应。
  - **前端设计升级：Live2D 二级弹簧连贯动作、Soul 六层一镜到底联动与真 ECHO 中枢**：`src/web/shared/live2d-stage.js` 引入 7 节点二级耦合阻尼弹簧链、5 套多段剧情动作状态机（含 `proactive_memory` 主动联想晶蝶连招）、300ms 光学过渡与月辉残影光带；`src/web/galaxy.html` 实现 Soul 六层状态与星系 ↔ Live2D 一镜到底联动（零全屏 `filter: blur()`）及右上角 HMM Top-1 主动记忆浮层胶囊；`src/web/echo.html` 拆分 4 路真检索引擎（`echo-fts` / `echo-graph` / `frames` / `sessions`）并新增《墨》SQLite 主动记忆台与 HMM 图脉冲演练观测台；扩充 9 态全动透明立绘与 2 张定制深空墨曜背景资产。
  - **1.4.0 核验报告 P0–P3 与工程门禁全量收口**：修复 `/plugins` `formatTime` 缺失导出崩溃并新增静态模块导入与 `node --check` 硬门禁（`test/ui-module-imports.test.mjs`）；统一全站「已连接」与「已安装 · 未连控制通道」3 态宿主语义；修复手机通道 `http://http://` 重复前缀与 `HEAD` 0 字节体；实现 `Installer.cs` / `Setup.cs` 双阶段暂存真原子回滚与 `/Rollback`；补齐 PowerShell Authenticode 签名回退管线；修复 `echo.mjs` raw-scan `content_class` 过滤、`migrate.mjs` `targetVersion`、v11 canonical 白名单与 `AGENT_SOUL_READONLY=1` Aurabot 只读守卫；清零所有 Rust 集成测试无条件 `t.skip`。

### 1.4.0 v4（2026-12-02）
- **下一代双核微内核架构与跨平台联邦协作正式上线**：
  - **零依赖 ESM 热加载插件微内核（"Everything is a Plugin"）**：新增 `src/kernel/plugin-host.mjs`、`src/kernel/plugins-http.mjs` 与 `src/plugins/index.mjs`，支持零重启 ESM 热重载（HMR）、作用域 `PluginContext` 资源 LIFO 100% 自动回收（零泄漏）、故障隔离自动回退、`<dataDir>/plugins/` 用户热插拔目录与一键脚手架生成，以及 20 代灵魂时光机快照回滚。
  - **完整原生 Harness &「DSH 反转外置插件」**：新增零依赖原生 MCP Client Hub（`src/harness/mcp-client-hub.mjs`，同时支持 `stdio` 与 `streamable-http` + SSE + 命名空间隔离）、5 大工业级编程工具（`src/harness/coder-tools.mjs`：`patch_file` / `grep_files` / `glob_files` / `read_file_range` / `workspace_status` + `realpathSync` 逃逸防护与敏感文件硬拦截）、多会话并发 `steer` / `abort` / `spawnSubtask` 编排器（`src/harness/session-runtime.mjs`）；并将 DSH 封装为可热卸载外部插件 `dsh-external-harness`（`src/plugins/dsh-harness-plugin.mjs`），DSH 离线自动切 `standby`，AgentSoul 原生 Harness 100% 独立自治。
  - **双核高独立互备与 3 级安全自愈（Soul ⇄ DSH）**：新增 Soul 侧看护插件 `src/plugins/peer-watchdog-plugin.mjs` 与 DSH 侧零依赖对称看护 `plugins/dsh-agent-soul-bridge/soul-watchdog.mjs`，支持崩溃日志脱敏快照 → 白名单指数退避拉回（10 分钟 3 次熔断）→ 严守 `HOST_MUTATION_POLICY = 'read-only-proposal'` 只读人工审批修复提案 + 0 源码改动原子版本指针回滚（`app/current.txt`）。
  - **跨平台联邦通信协作总线（Federation Mesh）**：新增 `src/federation/{mesh,http,mcp-tools}.mjs`，汇聚 DSH / Antigravity / Claude Code / Codex / ZCode / 手机端 / Aurabot / 多实例 Soul；支持在线 WS 直推 + 持久化信箱双通道投递、防环路（`maxHops=3`）、强制宪章脱敏闸及 4 个一等公民 MCP 工具（`soul_federation_peers` / `soul_federation_send` / `soul_federation_inbox` / `soul_federation_reply`）。
  - **Rust 原生双核引擎 `v0.3.0` + DSH 极速反代网关**：新增 `peer_probe.rs`（Tokio 非阻塞回环探针 + SSRF 拦截 + 熔断）与 `turbo_proxy.rs`（零 Electron ~10MB RSS 反向代理：秒开冷启动月曜玻璃守护页 + 64MB 静态资源 LRU 热缓存 + HTTP/1.1 流式反代 + WebSocket 全双工原始透传），`bin/agent-soul-kernel.exe` 带 `--remap-path-prefix` 编译实现 0 路径泄露。
  - **全新 `/plugins` 工作台 + Live2D 信使蝴蝶联动**：顶栏新增「插件·双核」工作台（`src/web/plugins.html`），四标签整合插件工坊 HMR、原生 Harness & MCP Hub、双核自愈 & Rust 极速代理、可点击 SVG 联邦协作星图；灵境 Live2D 舞台监听跨平台新消息自动触发蓝紫信使蝴蝶爆发与气泡轻语播报。

### 1.3.0 v4（2026-12-02）
- **v4 正式可用基座全面重整**：
  - **Rust 原生内核深度重整（`native/agent-soul-kernel` v0.2.0）**：全量切换 `parking_lot` 消除锁中毒 panic；解除 `overview` 读锁同步磁盘 IO 阻塞；`Arc` 零双倍拷贝 + `pending_pushes` 增量合并防丢帧；实现与 JS 一致的中文 2-gram + 英文分词打分与 `SessionMeta` 对齐；`diagnose.rs` 强类型流式解析 + RAII 释放 + 64 条 LRU；Node 端 `SessionStore` 增加 64MB 字节预算淘汰与尾读、`/api/organs` 2 秒单飞行缓存 + 并行 Rust 调度，彻底解决高内存与超时卡顿。
  - **1.2.6 评审 P0/P1 全修复 & 白一花 9 处补丁全落地**：修复 `_docsize` 孤儿掩盖缺行、Anthropic 流式缺 `content_block_start` 吞字、`authStyle` 默认 `x-api-key`、`node:sqlite` 单入口架构（T2 PASS）、`echo-graph.mjs` 表名与健康探测、`portable.mjs` `fileURLToPath`、7 处 `Math.max(...arr)` 栈溢出、`search-http.mjs` 缺 `import fs`；落地白一花 9 处补丁与 `engage.mjs` 泄漏修复。
  - **精选合入社区 PR #37 安全与工程加固（Co-authored-by: moanlixin）**：隐私闸 UTF-16/`git -z`/QQ 精准检测加固；手机 6 位配对认证 + `host-guard` 防 DNS 重绑定；Sync 积压公平推进与写后提交游标；跨进程 `meta-lock` 协调 `index-autosync` 与 `echoLive` 写入；内置 Aurabot Native 稳健挂载与半挂载清理；本地模型（Ollama / LM Studio / vLLM）免 key；载荷白名单、POSIX `/` ZIP、`SHA256SUMS.txt` 与签名兼容。
  - **换气 S5 纯刹车边界 & 跨宿主安全红线**：固化换气仅做停滞/死循环刹车（原创纯函数 `StallGuard`），绝不静默改写记忆/人格或混入长会话压缩；强制 `HOST_MUTATION_POLICY = 'read-only-proposal'` 禁止无人值守自动修改或重启外部宿主。
  - **五平台宿主兼容层（DSH / Antigravity / Claude Code / Codex / ZCode）**：新增 `GET /api/harnesses` 本机探测、6 维能力矩阵（`ControlHub` 对 `unsupported` 能力不计入故障率）与一键复制 MCP 配置；Antigravity 严格以 `transcript_full.jsonl` 为真源。
  - **零构建「月曜星夜 × 墨曜玻璃」UI 重构 & 一镜到底双舞台（星系 ⇄ 可全动 Live2D）**：移除 24 个全屏 `filter: blur()` 与 20 秒冷启盲锁；统一 AppShell + 6 大工作台（`/` `/chat` `/vital` `/echo` `/events` `/settings`）+ 3 步无脑首启向导（`/setup`）+ 手机配对（`/pairing`）；首页默认保持星系，一键一镜到底切换自研 36 切片 2.5D 可全动 Live2D 人物舞台（支持拖拽导入角色热切换与预留 Cubism `.model3.json` 合作扩展插槽）。
  - **新老用户无脑安装与桌面壳稳定性**：`Setup.cs` 升级为墨曜图形安装向导（自动探测老安装、升级前精准停旧进程、零损保留 `config.json`/DPAPI/`data/`/`SELF.md`、原子切换与回滚）；`Shell.cs` 增加内置启动骨架页与 Windows JobObject 进程树联杀守护。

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

## 装到自己机器上（本机生产）

```bash
node tools/release.mjs --to=1.0.78 --changes="鉴权缺口 + 账本只读 + aurabot 补洞"
```

它会：把 `src/` `tools/` `sql/` `seed/` 复制成 `app/<版本>/` → 写 VERSION.txt → **逐文件校验**
→ 切 `current.txt`。校验不过会自己把 `current.txt` 回滚到上一个版本。

## 产出给人下载的包

```bash
node tools/make-dist.mjs            # 构建 + 自检
node tools/make-dist.mjs --verify   # 构建 + 跑「安装→运行→卸载」端到端验证
```

会产出三个文件（都在 `dist/`）：

| 文件 | 是什么 |
|---|---|
| `AgentSoul-<ver>-portable.zip` | 解压即用：壳 + `runtime/node.exe` + `models/`（向量模型）+ `app/<ver>` + config + workspace（约 91 MB —— 其中 55 MB 是向量模型） |
| `AgentSoul-Setup-<ver>.exe` | 安装器：装到 `%LOCALAPPDATA%\Programs\AgentSoul`，建开始菜单/桌面快捷方式，写**不需要管理员**的卸载项 |
| `AgentSoul-<ver>-htmlpatch.zip` | 只换界面（22 个 `.html/.css/.js`，约 200 KB）—— 已有安装、只想换皮肤时用 |

★ **载荷来源是「生产 app/<ver>」**，不是 `dist/AgentSoul/app/` —— 后者是残缺的旧目录。
  所以顺序是：先 `release.mjs` 部署，再 `make-dist.mjs` 打包。

★ 安装器**不删你的数据**：卸载时只清程序文件，`config.json`（含 API Key）与 `data`
  （会话/索引/账本）留在原地，并明确告诉你它们在哪。要彻底清干净自己删这两个即可。

★ 要发到 GitHub：

```bash
tools/publish-release.ps1 -Tag 1.0.78 -NotesFile dist/release-notes-1.0.78.md `
  -Title "AgentSoul v4 1.0.78" `
  -Files @("dist\AgentSoul-Setup-1.0.78.exe","dist\AgentSoul-1.0.78-portable.zip")
```

★ `-Replace` 是**先删同名旧附件再传新的**。默认行为是「同名就跳过」——
  2026-11-18 踩过：09:44 传的 36 MB 包是坏的（缺向量模型与 seed），修好后重跑这个脚本，
  它把三个附件全跳过了，远端还是那份坏的。要覆盖必须显式 `-Replace`（它只删同名附件）。

★ 这个脚本是 **UTF-8 with BOM**。PowerShell 5.1 按 ANSI 读无 BOM 的 UTF-8，含中文的
  脚本会乱码并整段解析失败（`Unexpected token` 之类）。改它记得保留 BOM。

## 自检与验证工具

```
tools/run-all-selftests.mjs     跑全部 *-selftest.mjs（独立进程 + 单条超时 + 进度落 summary.json）
tools/rescan-selftests.mjs      重扫日志、只按断言文本判红（**不信 exit code**）
tools/verify-six-layers.mjs     装包 → 跑 bootstrapDataRoot → 逐层核对 L0–L5 真的建出来了
tools/verify-embed-in-pkg.mjs   装包 → 用装好的 node+模型真跑一次 embedding（不是「文件在」）
tools/verify-setup.mjs          安装 → 运行 → 卸载 全链路
tools/verify-portable.mjs       解压 → 启动 → HTTP 响应
tools/verify-echo-perf.mjs      检索性能基准（含新旧实现逐条比对）
tools/verify-payload.mjs        载荷与 dev 源逐文件一致（release.mjs 内部调用）
```

★ 分成两类，别混：

| 前缀 | 谁能跑 | 进 run-all 吗 |
|---|---|---|
| `*-selftest.mjs` | 任何环境 | 是 |
| `verify-*` | 要真生产数据 / 要真装包 | 否（手动跑；装包那三个会往 `%TEMP%` 装一份再卸掉） |

★ `verify-*` 存在的理由：这一版踩的坑全是「文件在 ≠ 能用」——
  模型差一层路径、seed 差一个 PARTS 条目，两个都不报错。
  所以验证必须问「装上之后能不能用」，不能只问「文件在不在」。

---

# 许可

MIT
