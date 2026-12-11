# AgentSoul 2.1.0

`2.1.0` 是 **AgentSoul v4 社区协作大合流与旗舰体验升级版**：完整整合 3 位社区贡献者 PR（PR #39 `@moanlixin`、PR #44 `@OwlDreamer`、PR #45 `@aethna` 安全加固版），完成 6 项核心内核安全与调度架构升级，内置 31 层工业级 SoulRig v3 3D 动作活体模型，并交付四套美学主题与无边框透明悬浮桌宠视口的全新 `AgentSoulNative.exe`。

特别感谢社区贡献者：
- `@moanlixin`（PR #39）：Harness `<runtime_tail>` 前缀缓存包尾、Notify 提示音与本地/API 语音播报、Powertools 遥测仪表盘与 Onyx 状态光球；
- `@OwlDreamer`（PR #44）：既视感 3.0 (`dejavu`)、Soul-Swarm (`soul-swarm`)、智能体委员会 v0.4 (`agent-committee`) 零依赖插件与原生 GPU 工作台；
- `@aethna`（PR #45）：原生图片对话、自定义供应商与可用模型探测、会话归档箱与配置热重载理念与交互基线（经完整安全加固与四主题重构合入）。

---

## 核心升级

### 1. 旗舰原生 Rust GPU 桌面端（`AgentSoulNative.exe v2.1.0`）
- **四大美学世界观主题（`Ctrl+Shift+T` 一键循环切换）**：
  - 保留 **Agent玄曜 · Obsidian** 与 **深海鲸鸣 · DeepSeek Whale**；
  - 全新推出 **星穹月光 · 液态玻璃 (`MoonlightGlass`)** 与 **月白青釉 · 浅色宣纸琉璃 (`CeladonLight`，实测文本 WCAG 对比度 `15.1:1 >= 7.0`)**。
- **独立无边框透明置顶悬浮桌宠视口（`Ctrl+Shift+C` 一键唤出，与主工作台并存）**：
  - 60FPS 透明画布直接渲染 31 层 SoulRig v3 活体（统一 3D 球面投影、10 套内置 3D 编舞动作、数据驱动交互热区清单 `SkinInteractionManifest` 与轻语气泡）；
  - 鼠标移出自动淡隐琉璃 HUD，悬停显现微控条（拖拽、点击穿透与多路一键解穿透、四角贴边吸附、快速动作切播、双击回主窗）。
- **Chat 右栏 60FPS SoulRig 伴侣画中画 (PiP) + 声纹光环 (Voice Aura Ring)**：
  - 流式回复实时驱动口型与情绪动作（欢呼 / 思索 / 害羞 / 俏皮眨眼 / 挥手 / 惊讶 / 月蝶旋身），支持一键语音朗读口型同步。
- **效率与原生系统集成**：
  - 顶栏二阶弹簧阻尼激活胶囊导航 + 全套快捷键（`Ctrl+1..9` 切页、`Ctrl+N` 新建会话、`Alt+Space` 灵犀指令台方向键全控）；
  - 原生 Win32 系统托盘中文右键菜单（显示主窗 / 唤出悬浮桌宠 / 切换主题 / 退出）。
- **图片对话 / 自定义供应商 / 会话归档箱（PR #45 安全重构版）**：
  - `Ctrl+V` 异步非阻塞贴图（最多 6 张、FNV-1a 全量哈希 + 可视区门控 LRU + 纯图收发 + 点击灯箱放大/关闭）；
  - 自定义供应商 CRUD 与端点可用模型探测、同步模型管理（上限 200，DPAPI 加密零明文落盘）；
  - 会话归档 / 恢复 / 彻底删除与归档箱视图（活跃回合 `409` 保护、严格 `ok === true` 状态核验）。

### 2. 社区生态与插件工作台合流（PR #39 & PR #44）
- **Harness `<runtime_tail>` 包尾改造**：动态运行时态、记忆召回与插件包尾（`PluginHost.registerTailProvider`）统一并入请求末尾不写盘，跨回合前缀复用保持 `95%+`；
- **Notify & Powertools**：原生 SSE 提示音/TTS 播报客户端、模型健康与用量热力图仪表盘；
- **三大零依赖插件**：`dejavu`（既视感 3.0 认识卡与新会话一次性连续性初始化）、`soul-swarm`、`agent-committee`（v0.4 零 Token 程序取证门禁已针对 Windows `cmd` 降级完成命令注入加固）。

### 3. 六项内核安全、隔离与调度架构升级（Clean-Room MIT）
1. **记忆受众/场景可见性隔离 + 读写双脱敏**（`src/security/audience-policy.mjs`、`echo.mjs`、`echo-graph.mjs`、`hmm-active-dispatcher.mjs`、`ledger-service.mjs`）：按 `audience` / `scene` 实施 fail-closed 隔离与跨边防泄漏，非 owner 视角自动脱敏。
2. **声明式 `L1/L2/L3` 能力门禁 + 世代绑定一次性审批票据**（`src/organs/guard.mjs`）+ **插件写路由内核统一鉴权**（`core-entry.mjs` / `server.mjs` / `plugin-host.mjs` / `auth.mjs`）。
3. **Outbox & Federation `unconfirmed` 不可自动重试终态 + 内核盖章 `from.adapter` + 6 轴能力校验**（`outbox.mjs`、`deliver.mjs`、`federation/mesh.mjs`）：彻底防止发后超时重发与来源伪造。
4. **OS 级 SQLite `BEGIN EXCLUSIVE` 单写租约 + 双相 `pending -> done` WAL 回执**（`meta-lock.mjs`、`ingest.mjs`、`echo-live.mjs`）：跨进程零锁竞争与崩溃幂等恢复。
5. **0-Token 注意力漏斗 + 独立话题 `closure` 检测 + 持久化 `PurposeQueue`**（`events/{policy,coalesce,wake}.mjs`、`organs/autonomy.mjs`）：支持 `tierOf`、`#` 刷屏过滤、`fishDensity` 多机器人互刷熔断、`turnGuard` 与空文本戳一戳放行。
6. **零依赖 `worker_threads + WebAssembly` 纯计算沙箱 (`sandbox: 'wasm'`)**（`src/kernel/wasm-sandbox.mjs`）：强制静态内存上限检查、零 I/O 导入表与硬超时强杀。

---

## 验证基线（实测全绿）
- Node 核心 / 插件 / 安全回归套件：**94 / 94 PASS**；安全隔离专项回归：**143 / 143 PASS**；6 套模块 Selftests：**263 / 263 PASS**；
- Rust 原生桌面端 `cargo test`：**195 / 195 PASS（0 warnings）**；`AgentSoulNative.exe --self-check`：**11 / 11 PASS**；
- 隐私与凭据守卫 `.githooks/privacy-guard.mjs --check-repo`（1,061 追踪文件）：**0 violations**。
