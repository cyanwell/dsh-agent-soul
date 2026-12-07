# AgentSoul v4 宿主装配与迁移提示词

> 适用场景：装好 AgentSoul v4 本体并确认服务运行在 `http://127.0.0.1:7310` 后，将对应段落整段复制给宿主会话，由宿主自动完成插件安装、接线与可核验检查。
>
> **多宿主提示**：AgentSoul v4 现已提供 **5 大宿主平台兼容基座**（DeepSeek Harness / Antigravity / Claude Code / Codex / ZCode）。若你使用的是 Antigravity、Claude Code、Codex 或 ZCode，安装后直接打开 `http://127.0.0.1:7310/setup`（首启 3 步向导）或 `/settings`，即可探测本机宿主并一键复制对应 MCP 配置，无需安装下方 DSH 专用插件。

---

## 第一段 · 新用户（DSH 宿主从零装配）

将下方整段复制给你的 DSH 会话：

````text
帮我装配 agent-soul v4。它是一个独立运行的灵魂层服务，现在跑在 http://127.0.0.1:7310。

你要做四件事，每件都要给出**可核对的证据**，不要只说「好了」：

【① 装两个 DSH 插件】
这两个是必需的，缺一个 v4 就连不上 DSH 控制通道与 MCP 托管：
  · dsh-agent-soul-bridge —— 控制通道（v4 主动推指令给宿主）
  · dsh-mcp-hub           —— MCP 服务托管（ECHO 记忆中枢靠它常驻）

安装方式：从本仓库 plugins/ 目录拷贝这两个包至 <DSH_HOME>-tools/（详见 plugins/README.md），
在 DSH profile 的 package.json 里通过 file: 依赖加入 dsh.profile.bundles，
然后执行 pnpm install。装完**必须重启 DSH**（插件不会热加载）。

★ 判据：重启后 GET http://127.0.0.1:7310/api/health 里，
  sessions 应该等于你的会话数，llmReady 应该是 true。
  GET http://127.0.0.1:7310/api/session 里应该看到 host=dsh 且 caps 含 'context'。

【①b 建索引库 —— 漏了这步，检索一定 503】
  node tools/db-sync.mjs

★ 干净的数据目录里没有 meta.sqlite，需要由同步脚本初始化建库。
  不建 → /api/search 恒 503，容易被误判成索引机制异常。
★ 判据：<dataDir>/meta.sqlite 存在且大于 0 字节；
  然后（不重启）GET http://127.0.0.1:7310/api/search?q=test 不再返回 503。

【② 配 API key（或本地模型）】
打开 http://127.0.0.1:7310/settings，在「模型接入」里配置云端 API Key（推荐 DPAPI 加密落盘），
或配置本地模型服务（Ollama / LM Studio / vLLM 免 key 直接可用），保存。
★ 判据：GET http://127.0.0.1:7310/api/health 的 llmUsable 变成 true
  （注意不要只看 llmReady —— llmReady 只证明 key 存在，llmUsable 才证明最近一次真实调用成功；
  若 llmUsable=false 且 llmLastError 带 402，表示账户余额不足）。

【③ 让 v4 能够解析当前主导会话】
v4 的自主循环需要解析「当前主导是谁」。它优先读生产 SQLite 账本 mo_ledger（历史/首启兼容 <SoulWorkspace>/02-墨.jsonl）中
最后一条 type=lead 的署名；若尚未写入 lead，则前往 http://127.0.0.1:7310/settings，
将 autonomy 段的 targetSession 填为你当前会话的 id（形如 session-xxxxxxxx-...）。
★ 判据：GET http://127.0.0.1:7310/api/autonomy 的 resolved 应为 true。

【④ 输出核验报告】
给我一张表：每一项做了什么、怎么验的、验出来什么。失败的那一项写清卡在哪。
````

---

## 第二段 · 老用户（从 v3 插件形态迁移到 v4 独立进程）

将下方整段复制给你的宿主会话：

````text
我要从 agent-soul v3（插件形态）迁移到 v4（独立进程）。v4 已经跑在 http://127.0.0.1:7310。

★ 原则：**先让 v4 完整跑起来，再逐步关掉 v3。不要反过来。**
因为 v3 是当前唯一的旧记忆层，关早了会丢失上下文连续性。

【阶段一 · 让 v4 接上（此时 v3 与 v4 并行运行）】
① 装 dsh-agent-soul-bridge 和 dsh-mcp-hub 两个插件，重启 DSH
② 配 API key 或本地模型（设置页 → 模型接入），确认 /api/health 的 llmUsable=true
③ 确认 /api/autonomy 的 resolved=true（v4 能解析到当前主导）
④ 让 v4 先运行一段时间，观察记忆检索是否正常工作（/api/echo 或 soul_echo_search / soul_recall 工具）

【阶段二 · 逐项对比，确认 v4 已正常接管】
对每一项 v3 的能力，在 v4 里找到对应物并实测：

  v3 能力              → v4 对应物
  ──────────────────────────────────────────────────────
  记忆检索（echo）      → soul_echo_search / soul_echo_graph / soul_recall 工具
  换气（thinking guard）→ 停滞刹车判据 + /api/huanqi/auto（自动巡视）
  记忆压缩              → soul_compact（索引已与压缩解绑）
  心跳 / 自主           → autonomy（60 秒 tick + 账本兜底）
  台账 / 唤醒           → /waker 页 + soul_waker
  器官面板              → /organs 页（及原生桌面端体征工作台）

★ 每一项都要**实测出结果**，不能凭「看起来有」就放行。

【阶段三 · 逐步禁用 v3（一次一个，每次重启验证）】
按以下顺序关闭（后者依赖前者）：

  ① dsh-huanqi          （换气）—— 先确认 v4 的 /api/huanqi/auto 能扫到当前会话
  ② dsh-soul-pruner     （修剪）—— 先确认 v4 的 context/purge 可正常工作
  ③ dsh-soul-echo       （记忆）—— 先确认 soul_echo_search 能检索到当天帧
  ④ dsh-soul-heartbeat  （心跳）—— 先确认 /api/autonomy 的 leadSource 为 ledger:last-lead

★ 每关一个：从 bundles 里移除 → 重启宿主 → 再验一次 v4 对应功能未受损 → 才关下一个。
★ 任何一步 v4 功能异常，就立刻**把它加回 bundles**，停下来查原因，不要硬往下走。

【最后】
给我一份迁移报告：每项 v3 能力、v4 对应物、实测结果、以及关闭时间。
````
