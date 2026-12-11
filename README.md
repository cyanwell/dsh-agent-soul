# AgentSoul

> **v3.3.0 更新摘要**：**ECHO-T0 三进制记忆加速内核（Wave 1–2）**（Rust `agent-soul-kernel v0.6.0` 运行时 `AVX2+POPCNT+FMA` 动态分发 + `Centered + FWHT` 正交旋转 + 1-Trit 库端/2-Level 查询端双三进制位平面 + 只读 `.f32mmap` Stage 1 精确余弦精排 + `.tvec` 5-trits/byte 快照与 $\mathbb{F}_3[x]$ CRC，477,949 条 512d 真实句窗实测 **15.5×** 内存压缩且 `R@20 = 100.00% / R@100 = 99.85%`，支持 `Base + DeltaTail` 增量同步、Windows 无锁代次切换与超时/离线零报错无感降级）；**换气（HuanQi）v3.1 × 逻辑 5 段式上下文编译协议（CCP v1.0）**（默认 `cache-aware-turn-fold` + `step-masker` `batchStride=3` 保护 KV 前缀缓存、检查点 `user` 化消除中间 `system`、`$0` 零云端维护 `FocusState` 与 `<2KB` 零正文 `CompileManifest` 审计清单）；**Hopfield 实时一步多跳灰度通道（Wave 4）**（独立第 5 路默认关闭、严守 4 条 CRAG 零污染铁律）；**AuraBot 纯 Rust 多模态直传 + 桌面顶栏重构 + Darwin 每周自动进化持久化（Wave 0）**（打通 QQ 图片/动图直传与防 SSRF 校验、拆离 `dynamicContext` 保护前缀缓存、修复 `AgentSoulNative.exe` 7 项导航溢出遮挡与 4 档响应密度）。

从单一宿主解耦出来的**独立灵魂层运行时**——把会话原文、分层记忆检索、只追加账本、人格层与多端活体形象收归独立软件管理，通过标准协议接入任意 AI Harness。

| 分支 | 定位 | 状态 |
|---|---|---|
| **`v4main`** | **当前稳定主线（v4 正式基座）** —— 独立进程 / Rust 原生内核与桌面端 / 多宿主接入 / 移动端核心 | **默认看这个** |
| `dev` | 核心协作者自治共创区（验收成熟后按批合入 `v4main`） | 活跃开发中 |
| `main` | v3 历史分支（寄生于单一宿主的旧插件形态，与 v4 不兼容） | 已停止维护 |

> 若 `git clone` 落到旧分支，请先切换：`git checkout v4main`。

### 适用场景与运行边界

- **推荐形态（Attached）**：搭配外部 AI Harness（DeepSeek Harness / Antigravity / Claude Code / Codex / ZCode）使用——宿主负责对话与工具执行，AgentSoul 负责跨会话原文留存、记忆检索、账本守卫与多端状态聚合。也支持独立运行内置 Harness 对话。
- **内嵌 LLM 依赖（核心功能必需）**：纯本地计算可完成收帧、建索引与账本门禁，但换气诊断、语义检索辅助与自主判断需要配置 LLM。支持 13+ 主流云端供应商（OpenAI / Anthropic / Gemini 三协议，推荐本机 DPAPI 加密存 Key），也支持 **Ollama / LM Studio / vLLM** 等本地模型免 Key 直连。
- **运行时要求**：Node.js `>= 22.23.4` 或 `24.x`（依赖内置 `node:sqlite` FTS5，后端**零第三方 npm 依赖**）；Rust 桌面端与内核随 Windows 发布包预编译分发。

---

## 核心能力与实测边界

### 五项核心护城河

1. **原文永久留存 + 门牌指针 + 检索前计数一致性闸**：会话原文以裸 JSONL（`frames.jsonl` / `index.jsonl`）持久化，所有检索结果均带可回溯门牌（`log:` / `v4log:` / `idx:` / `file:`）。检索前的一致性闸门执行**基础词表与 FTS5 影子表的行数计数及来源游标核对**（明确为计数与来源元数据对齐，**不逐条全表比对磁盘原文**），失配即 fail-closed 抛 `ECHO_INDEX_STALE`；最终返回给调用方的命中条目会在返回前核对对应门牌的当前原文，漂移则抛 `ECHO_VECTOR_STALE`。
2. **只追加账本 + 权限闸 + 宪章语义守卫**：生产《墨》主动记忆采用 SQLite `mo_ledger`（支持全局/账本只读态），`promise` 承诺类型强制双闸人工确认；工具守卫保持单调只否决与声明式 `L1/L2/L3` 能力门禁；**插件机制实测边界**：ESM 热重载核心提供作用域资源 LIFO 回收、路径穿越拦截与写路由内核鉴权，纯计算场景可选 `worker_threads + WebAssembly` 沙箱（`sandbox: 'wasm'`），并非全功能 OS 级隔离沙箱。
3. **单自我多宿主**：同一份人格、账本与记忆库独立常驻本地，通过 MCP 与轻量控制桥接服务 5 大开发宿主，并同步延伸至桌面原生端、Web 控制台与 Android 移动端（`mobile/`）。
4. **SELF 骨架/活体分离与包尾前缀缓存**：将静态人格与规则前缀冻结在头部，将运行态动态线索收拢至 `<runtime_tail>` 包尾以稳定 KV 前缀；包尾设计基准测试中相邻请求公共前缀实测约 **92%**（真实线上缓存命中率受模型商策略与会话内容影响）。
5. **纯 Rust 零闭源依赖形象引擎与合规生态**：自研纯 Rust 骨骼引擎 `studio-rig`（`.soulrig`）与四轨统一舞台（`.microrig` v2 局部差分微动 / `.avloop` / `SoulRig` / Clean-Room C-ABI 扩展槽），桌面与移动共用核心 crate。形象生态路线为 **SoulRig 默认 + 可选 VTube Studio 桥 + `psd2live` 互操作**，严守 Clean-Room 合规（绝不逆向 `.moc3`，尊重明确拒绝 AI 代理参与的开源项目）。

### 实测能力概览

| 维度 | 当前基线（实测口径） | 详见文档 |
|---|---|---|
| **MCP 工具面** | **42 个**核心工具（34 个 `soul_*` + 8 个 `qq_*`）+ 插件动态扩展 | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) |
| **ECHO 记忆检索** | 4 层索引（FTS5 词面 / 摘要 / 长文本向量 / ~192 字句子窗口向量，本地 `BAAI/bge-small-zh-v1.5` DirectML/CPU）+ 独立图库 `echo-graph.db`（常见查询 35–332 ms） | [docs/ECHO-ARCHITECTURE.md](docs/ECHO-ARCHITECTURE.md) |
| **核心器官** | `autonomy` · `compaction` · `context` · `huanqi`（停滞刹车） · `ledger` · `soul-ark`（脱敏迁移） · `waker` | [docs/已知限制.md](docs/已知限制.md) |
| **宿主兼容** | DSH / Antigravity / Claude Code / Codex / ZCode（`/settings` 自动探测并复制 MCP 配置） | [docs/BOOTSTRAP-PROMPTS.md](docs/BOOTSTRAP-PROMPTS.md) |
| **依赖形态** | Node 后端零第三方 npm 依赖 + 纯 Rust 原生内核/桌面端/形象引擎 | [CONTRIBUTING.md](CONTRIBUTING.md) |

---

## 快速安装与 5 分钟上手

### 1. 下载与启动（Windows x64）

前往 GitHub Releases 获取最新发行版：  
👉 **https://github.com/cyanwell/dsh-agent-soul/releases/latest**

- **图形安装（推荐）**：运行 `AgentSoul-Setup-<ver>.exe`（无需管理员权限，默认装至 `%LOCALAPPDATA%\Programs\AgentSoul`）。原地升级或卸载**均保留**原有 `config.json`（含 DPAPI 加密凭据）与 `data/` 会话、索引及账本数据。
- **绿色便携**：解压 `AgentSoul-<ver>-portable.zip` 后，以**当前登录用户身份**运行 `AgentSoulNative.exe`（`SYSTEM` 身份无法解密 DPAPI Key）。如需关闭启动期 24 小时版本检查提示，设环境变量 `AGENT_SOUL_NO_UPDATE_CHECK=1`。

### 2. 配置模型并验证可用性

1. 首次启动打开 `http://127.0.0.1:7310/setup`（或桌面端「设置 → 模型接入」），填入云端 API Key（推荐保存为本机 DPAPI 密文）或指向本地 Ollama / LM Studio / vLLM 服务。`config.json` 中 `llm` 段典型配置如下：
   ```json
   {
     "llm": {
       "protocol": "openai",
       "model": "deepseek-chat",
       "baseUrl": "https://api.deepseek.com",
       "apiKeyRef": "dpapi:deepseek-official"
     }
   }
   ```
   > 凭据引用优先级：`dpapi:<id>`（推荐，Windows DPAPI 加密）或 `env:<ENV_NAME>`（环境变量），不建议明文写入 `apiKey`。
2. 调用健康检查确认真实可用（**不要只看 `llmReady`**——它只证明 Key 解得开，`llmUsable: true` 才证明最近一次真实调用成功；若 `llmUsable: false` 且 `llmLastError` 含 `402`，表示账户余额不足）：
   ```powershell
   Invoke-WebRequest http://127.0.0.1:7310/api/health -UseBasicParsing
   ```
   ```json
   {
     "llmReady": true,
     "llmUsable": true,
     "llmLastError": null
   }
   ```

### 3. 接入你的 AI 宿主

- **Antigravity / Claude Code / Codex / ZCode**：在设置页自动探测本机宿主、查看能力矩阵并一键复制对应 MCP 配置。
- **DeepSeek Harness (DSH)**：需在 DSH 侧安装本仓库 `plugins/` 下的 `dsh-agent-soul-bridge` 与 `dsh-mcp-hub`（详见 [`plugins/README.md`](plugins/README.md)），并可将 [`docs/BOOTSTRAP-PROMPTS.md`](docs/BOOTSTRAP-PROMPTS.md) 中的新用户/老用户迁移提示词直接复制给宿主会话自动完成装配与建库。
- **源码运行与自检（开发者）**：
  ```bash
  npm start                 # 启动本地 7310 Core
  npm test                  # 运行 Node 单元、契约与打包策略测试
  npm run privacy:check     # 运行隐私与凭据零泄露门禁
  npm run build:kernel      # 编译 Rust 本地内核（native/agent-soul-kernel）
  npm run build:desktop     # 编译 Rust 原生桌面端（native/agent-soul-desktop）
  ```
- 如需接入 OneBot（QQ 通道）、查看启动脚本避坑或执行本机发版打包，请查阅 [`docs/RELEASE-GUIDE.md`](docs/RELEASE-GUIDE.md)。

---

## 界面与多端形态

| 端形态 | 实现与定位 | 核心内容 |
|---|---|---|
| **原生桌面端**（默认主程序） | `native/agent-soul-desktop` → `AgentSoulNative.exe`（Rust `eframe/egui` + OpenGL 3.3 SDF，无 WebView 依赖，支持 CPU 回退） | **7 栏工作台**（星系·灵境 / 黄金三栏对话 + 右翼活体舞台 / 团队 / 认知 / ECHO 含 3D 星图 / 事件含 Aurabot 面板 / 设置含灵魂方舟）+ 七曜旗舰主题 + 透明悬浮桌宠 |
| **Web 控制台**（回退/浏览器访问） | `src/web/`（零构建静态页，监听 `http://127.0.0.1:7310`） | `/lumen` 星系、`/dashboard` 概览、`/organs` 器官、`/echo` 回声、`/yantai` 账本、`/waker` 台账、`/settings` 设置 |
| **Android 移动端** | `mobile/`（纯 Rust 核心 `soul-core` / `soul-llm` / `soul-ffi` + UniFFI + Kotlin/Compose 薄壳） | 所有账本闸门、审批、密钥与回合语义收归 Rust 核心，UI 严格遵循 [`mobile/UI-CONTRACT.md`](mobile/UI-CONTRACT.md) 8 条红线 |

---

## 仓库目录结构

```text
agent-soul/
├── src/                    # 本地 7310 Core（Node ESM 零第三方依赖）
│   ├── agent/              #   Harness 上下文管理、回合循环与换气停滞刹车
│   ├── adapters/           #   MCP 工具、控制通道与宿主/出站适配
│   ├── cognitive/          #   原生融合认知与 HMM 记忆脉冲
│   ├── db/                 #   SQLite meta / vectors / echo-graph / mo_ledger
│   ├── federation/         #   跨平台联邦协作总线与会话路由
│   ├── organs/             #   autonomy / compaction / ledger / soul-ark / waker
│   ├── team/               #   原生融合智能体团队与专家委员会
│   └── web/                #   Web 控制台与 HTTP/SSE 服务
├── native/                 # Rust 原生组件（Rust-First 演进主力）
│   ├── agent-soul-desktop/ #   原生 GPU 桌面端（soul_gfx / stage / workspace）
│   ├── agent-soul-kernel/  #   Tokio + Axum 高性能本地 IO/检索/反代内核
│   └── studio-rig/         #   纯 Rust 零 C 依赖 2D 骨骼形象引擎（与 Creative Studio 镜像同步）
├── mobile/                 # Android 移动端（Rust soul-core/soul-ffi + Kotlin Compose 薄壳）
├── plugins/                # 宿主桥接插件（DSH / Antigravity）与内置扩展插件
├── tools/                  # 索引同步、打包发布与 *-selftest / verify-* 验证工具
├── test/                   # Node 单元/集成/契约与打包门禁测试
├── docs/                   # 架构说明、装配指南、发布手册与历史 release notes 归档
├── seed/ & sql/            # 首启脱敏人格模板与 SQLite Schema
├── CHANGELOG.md            # 完整历史版本变更记录
└── CONTRIBUTING.md         # 开源协作规范、Rust-First 宪章与合规红线
```

---

## 协作开发与社区生态

欢迎通过 Issue、PR 或设计/生态协作参与共建，完整规范见 [**`CONTRIBUTING.md`**](CONTRIBUTING.md)：

- **双分支与模块领地**：`v4main` 为受保护稳定发行主线（PR 过 6 项硬闸门合入）；`dev` 为核心协作者自治共创区（Push 前须完成 5 步自审、声明板块与目录且通过 `privacy-guard --check-repo`）。
- **Rust-First 路线**：新核心能力、客户端、移动端与形象引擎统一采用 Rust；历史 Node 层冻结维护（只修不膨、逐步下沉）；UI 壳层保持薄壳。
- **外部游戏与合规红线**：预留 `plugins/games/<game-id>/` 工厂注入解耦契约（世界事件与现实账本 `mo_ledger` 严格隔离、禁止静默写注册表与二进制入仓）；全仓严守 Clean-Room 合规，不逆向闭源格式，尊重拒绝 AI 代理参与的开源项目。

---

## 最新版本摘要

### 3.3.0 ECHO-T0 三进制记忆加速内核、换气 v3.1 逻辑 5 段式 CCP 上下文编译、Hopfield 灰度多跳与 AuraBot 多模态直传（2026-12-11）

- **ECHO-T0 三进制记忆加速内核（Wave 1–2，Rust `agent-soul-kernel v0.6.0`）**：
  - 经真实 `477,949` 行 512d `bge-small-zh-v1.5` 生产库双轨验真定案：采用 `Centered`（全局均值拔除）+ 固定随机符号 FWHT 正交旋转 + 库端 1-Trit 位平面与行缩放 + 查询端 2-Level Asymmetric 双三进制平面 + Stage 1 只读 `memmap2` `.f32mmap` 精确余弦精排，实测 **15.5×** 常驻内存压缩（`933.5 MB → 60.2 MB`），`γ*=0.75 / M=6144` 轨 A 真实非对称查询达到 **`R@20 = 100.00%`（2,400/2,400 零漏检） / `R@100 = 99.85%` / `NDCG@20 = 1.000000`**；
  - 落地 `native/agent-soul-kernel/src/ternary_index.rs`（动态 64 维对齐支持 512d/1024d、运行时 `AVX2+POPCNT+FMA` 三档分发、`.tvec` 5-trits/byte 紧凑快照与 $\mathbb{F}_3[x]$ CRC、Windows 无锁不可变代次文件切换、`Base + DeltaTail` 增量同步与免 SQL 流式 Compaction）及 `/kernel/echo/ternary/{search,sync,status,invalidate}` 路由；
  - 新增 Node 侧二进制帧客户端 `src/db/echo-ternary-client.mjs`（默认 `AGENT_SOUL_ECHO_TERNARY=auto`、100ms 硬超时、3 次失败进 15s 断路器、`strictMode()` 自动旁路、内核离线零 `stderr` 无感回落同步检索，严守 `ECHO_WINDOW_STALE` 交付前校验）。
- **换气（HuanQi）v3.1 × 逻辑 5 段式上下文编译协议（CCP v1.0，Wave 3）**：
  - 修复 3 处 Prefix-Cache 击穿点：默认升级 `cache-aware-turn-fold`（5 轮跨回合前缀复用率对比实测从 `59.5%` 提升至 `100.0%`）、`step-masker.mjs` 新增 `batchStride=3` 分批遮蔽、历史检查点 `summary` 转为 `role: 'user'` + `[CHECKPOINT_CONTEXT]`（全 Provider 0 中间 `system`、0 连续 `user`）；
  - 新增 `context-compiler.mjs`（逻辑 5 段 `S0 StaticCore / S1 FocusState / S2 CompiledMemory / S3 HotDialog / S4 CurrentInput` × 物理缓存最优顺序）、`$0` 零云端维护 `focus-state.mjs`（硬封顶 400 tokens、永不裁 `pinned`）与 `<2KB` 零正文 `compile-manifest.mjs`（会话侧车滚动落盘、绝不写 `meta.sqlite`），新增 5 条 `/api/harness/focus*` & `/api/harness/manifests` 路由并补齐防路径穿越与只读门禁。
- **Modern Hopfield 实时一步多跳灰度通道（Wave 4）**：
  - 在 `src/db/echo-hybrid-search.mjs` 新增独立第 5 路 `hopfield` 通道（默认关闭，支持 `AGENT_SOUL_ECHO_HOPFIELD=on` 灰度开启），用于补足未建图冷窗期跨会话 2-hop 语义桥；严格落实 4 条 CRAG 零污染铁律（`vectorScore` 恒填原始查询余弦 `rawQueryCos`、`hopfieldWeight=0.14`、不计入 `independentSources` 多路共振、不豁免 CRAG OOV 硬锁）。
- **Wave 0 一线止血与 Darwin 每周自动进化持久化**：
  - **AuraBot 纯 Rust 多模态直传**：打通 `onebot.rs` `get_image` + `media.rs` 严格魔数/GIF 多帧/防 SSRF 下载 + `chat/hub.rs` 回复时按需拉图 + `aurabot_turn.rs` 对齐 `chatModels` 路由并拆出 `dynamicContext` 保前缀缓存 + `native-runtime.mjs` 消费 `visionMode (auto|on|off)` 与模型拒图自动降级重试，并清理双端无效假 `visionModel` 输入框；
  - **Native 桌面端顶栏重构**：引入 4 档 `TopBarDensity` + 实测宽三区槽位分配，完整展示 7 项导航（`对话 / 灵境 / 记忆 / 团队 / AuraBot / 插件 / 设置`），多分辨率零挤压零遮挡；
  - **Darwin-ECHO 每周自动进化持久化**：持久化 `darwin-policy.json` 并支持跨重启/关机到期补跑调度。

### 3.2.0 ECHO v3.2 硬化与真机 ONNX Reranker 唤醒、情绪认知全链路接通、按需增强版 PTC + Preset 体系与 JOUSKA 液璃典藏原生化（2026-12-11）

- **ECHO v3.2 全面硬化、真机 ONNX Reranker 唤醒与 Layer 0 确定性减法**：清零 11 项 P0/P1 漏洞（`AGENT_SOUL_READONLY` 零写穿透、14 条遗漏路由对齐 `write-manifest`、多源向量化遍历、LRU 矩阵缓存、单飞防 OOM 锁）；无需 `npm install` 直接复用内置运行库唤醒本机 `bge-reranker-v2-m3` + 标准 SentencePiece 分词 + `210/350` 双段拼接 + 30ms 强符号快轨；修复 4 处读路径真伤（L0 收窄、锚点级防株连废止、CRAG OOV 硬锁与强向量豁免、硬核/弱书名号 2-hop 分层防抢跑）；新增 Layer 0 确定性工具压缩与模板降权（`echo-tool-compact.mjs`）及公共模型下载器（`model-downloader.mjs`，4 个重灾模块净减 524 行重复代码）。80 题 Golden 全满贯 **100%**，蜂巢 552 多跳无精排 `Top-1` 跃升至 **92.8% / Top-3 98.7%**。
- **情绪认知（Always-On Intent v2.5）彻底接通**：对齐 JS Fallback 与 Rust 3 条种子规则，新增首次自动冷启动与存量 83 字节空 `rulebook.json` 平滑复苏；修复 `desktop-sample` 空体假绿（真实单次探测失败返 HTTP 422）与默认规则池锁定 400 报错；打通 `AgentLoop.turn → EventBus → EmotionEngine → SSE` 实时 Valence/Arousal 阻尼演化闭环；Rust 原生桌面端补齐冷启动引导卡、传感器开关、气质预设、规则行内启停删除与近期对话情绪演化轨。
- **按需增强版 PTC 引擎 + 5 套原生 Harness Preset**：新增 `soul_ptc_exec` + `soul_ptc_catalog` 按需双工具（平时所有原生工具照常直连一步一回头，需要批量/并发聚合时按需调起，零常驻签名 Token 税）；落地 Worker Thread + `node:vm` 双层隔离沙箱（VM 内部参数纯值收敛 + 宿主桥接零异常穿透，阻断 `process/fetch/require/constructor` 与宿主 Error 原型链逃逸）、支持 `Promise.all` 并发、`checkpoint()` 实时流进度条、`abortRun()` 早停、五重硬熔断与凭据脱敏、单调权限收敛；内置 `yanqing-all` / `yanqing-standard` / `yanqing-distill` / `yanqing-coder` / `yanqing-social-readonly` 5 套 Preset + 自定义持久化，桌面端与 Web 顶栏同步上线 Preset 切换胶囊与按需 PTC 开关。
- **JOUSKA HORIZON×P3R 液璃典藏 6 项原生实装 + 双端 UX 缺陷根治**：集成全新液璃星鲸图标（EXE/任务栏/托盘/灵动岛全覆盖）、18×4K 双画风壁纸零配置发现、HORIZON 无框光刃灵动岛、左侧 01–09 旗舰模型换魂色环/攻立速切/纯矢量四角星一键纯赏壁纸（`Esc` 恢复）、320ms 棱镜虹光斜扫与输入框角色流光束、以及全站居中/全宽液璃剧场切换（完整保留纯白极简低功耗模式 0 GPU 浪费）；彻底修复桌面端 `Core > Desktop` 版本横幅 SemVer 误报降级乌龙（并在 `make-dist.mjs` 焊死双版本一致性硬门禁）与用户气泡 `[复制][引用]` 远距断层自动隐藏问题。

### 3.1.1 Qwen3-Embedding-0.6B 旗舰向量底座与 15.6 GB 生产库 25.5× 极速热缓存（2026-12-11）

- 高配设备新增可选 1024 维 `Qwen3-Embedding-0.6B` ONNX INT8 按需一键升级（双 `model_key` 零覆盖共存、后台增量建窗、随时无损切回），修复 `echo-vector-cache.mjs` 缓存键为规范化 `dbPath`，使 15.6 GB 生产库热召回从 `10.1s` 降至 `397ms`（25.5× 提速）。

### 3.1.0 ECHO v3.1 脏库可逆自净与元认知盲区地图、AuraBot 纯 Rust 全灭虫与 Harness 原生会话体验升级（2026-12-11）

- **ECHO v3.1 记忆卫生与元认知三大新能力**：落地历史脏库三分类可逆自净（注入面 `injection` / 二手群聊转录 `secondhand_transcript` / 重复《墨》`duplicate_mo`，原话永不删除、隔离随时一键可逆恢复）、条件级负路由（`notApplicableWhen` / `applicableWhen` 细粒度上下文拦截）与元认知盲区地图（`self_check` 自动统计弃权高频主题并支持标记已补齐），Desktop Rust 与 Web 双端「ECHO 神经观测台」同步上线可视化与一键治理面板。
- **AuraBot 纯 Rust 全灭虫与 Harness 原生会话栏**：完成 AuraBot Rust 侧全链路缺陷清零，原生桌面端对话工作台新增 Harness 原生会话栏与自动会话标题生成，并合入社区协作与工程修复 PR #53–#57。

### 3.0.1 Darwin-ECHO 离线进化自包含评测器热修（2026-12-11）

- **彻底修复点击「离线 6 代进化」报错 `runEvolutionCycle requires evaluateGenomeFn`**：新增 100% 纯 `src/db/` 自包含双源评测器 `src/memory/darwin-evaluator.mjs`（仓库环境自动跑 80 题 Golden Benchmark，便携生产端自动启用内置 5 类精选语料，零 `tools/` 依赖、零外网、零残留），接入 `src/memory/echo-kernel.mjs` 实测 `POST /api/echo/darwin/evolve` 返回 `200 OK` 并正常晋升进化基因。

### 3.0.0 ECHO v3.0 神经记忆进化内核、换气 v3.0 虚拟内存、双端神经观测台与全页真机零假绿稳定版（2026-12-11）

- **ECHO v3.0 神经记忆内核与四路融合检索**：新增 POSIX/端口/命名等价精确符号识别、Entity-Bridge 2-Hop 第 4 路多跳通道、泛词 IDF + CRAG 三态弃权门控与跨表级联废止链（80 题 Golden Benchmark：Recall@5 `51.6% → 92.2%`、2-Hop 多跳 `25% → 100%`、负样本弃权 `100%`）；统一记忆总线 `EchoMemoryKernel` 落地 L0/L1/L2 反射弧分级唤起（L0 `P95=0.286ms`）、回合反馈自然选择与默认关闭不烧额度的 Darwin-ECHO 权重进化（手动或显式开启、单轮上限 20 题）。
- **换气（HuanQi）v3.0 虚拟内存上下文引擎**：落地 Cache-Aware 步级无损观察遮蔽（低水位 `<96KB` 严格 append-only 保 95%–99% Prompt Prefix KV Cache 零击穿；高压水位保留最近 3 步完整原文、五重白名单硬免疫，将更早大只读输出零 LLM 成本折为不可变门牌 `v4log:<sid>#seq=<N>`），配套三层虚拟内存水位模型（`prefixLocked / hotWorking / warmPointer`）与 ECHO 双向分页契约。
- **双端交互精修、模块化拆分与零假绿真机验收**：抽离 `src/memory/index.mjs` 统一域门面与 `huanqi-routes.mjs` / `system-v3-routes.mjs`；Desktop Rust 与 Web 双端同步上线三段式换气肺活量条、工具卡片一键「无损回页」胶囊、连续换气横幅智能合并与第 8 记忆子页「🧬 神经观测台 v3」；彻底清零双端新手向导 3 处假绿隐患、`/settings` 首屏假脏浮条与窄屏导航错位、索引同步警告噪音及 `/chat`/`/plugins` 折行截断问题。

### 2.6.1 AuraBot 单一真相源零回档、Web ↔ Rust 双端对齐互通、黑洞视界/P3R/壁纸/动效深修、既视感死锁根治与手机双向记忆同步（2026-12-10）

- **彻底根治 AuraBot 配置回档与双套分裂**：锁定全进程唯一 `AURABOT_DATA_DIR`（防双目录漂移），确立 Rust Kernel 为单一写盘权威（取消桌面端并发双写与静默吞错），补齐人设激活/群防/鱼头衔过滤落盘与 Windows 重试原子重命名，新增 `POST /api/aurabot/rust/api/reload` 与 `configPath` 全链路透明展示，并打通 QQ/OneBot 一键连接端点同步。
- **Web 端不再退役 · 与 Rust 桌面端双端对齐互通**：Web 顶栏重构为与桌面端一致的 7 大主导航 + 20 主题分组快切 + 更新胶囊 + GitHub 脱敏反馈弹窗；新建统一复用组件 `aurabot-studio.js`（`/aurabot` 与 `/events` 直连单一 Rust 真相接口）；升级 4-Tab 主题中心、对话壳「肺活量 + 一键换气」、认知双子分页（DejaVu × HMM + Always-On Intent 情绪池）、5 类关系分类天文星图与设置页，并实现 **Desktop ↔ Web 主题双向实时热同步**。
- **黑洞视界 / P3R / 动态壁纸 / 一镜到底动效全盘精修**：修复黑洞视界顶栏贴旧照片断层、Stage 舞台缺真黑洞与 `Ambient` 短路问题，强化瓷白水墨奇点对比度；解锁壁纸挂载托盘退出与唤回自动解绑、提升壁纸至 30fps 纯壁纸禅意视图并防双屏误杀；补齐 P3R 舞台 4K 壁纸、6 款深色角色专属 `scrim` 与 Web/桌面切角对齐；修复全局 `SpringPool` 双倍速 double-tick Bug、桌面「灵魂机制」`autonomy.quietHours` 400 拒写、以及 DejaVu 既视感小样本 Samuelson 数学死锁。
- **合入社区重磅 PR #50 & #51（安全加固 + 手机端记忆同步 `agent-soul-memsync/v1`）**：合入主题商店 CSS 注入/Windows 保留名/SHA256 强制门禁、GitHub 协作预览内容哈希一致/异步防冻结/stdin 正文、Always-On/HPA 停用泄漏修复、`ShellExecuteW` 防命令注入、`config.json` 并发写锁、便携更新 UTF-8 BOM、`gsv.cpp/` 与 `htmlpatch` 打包补全，以及手机通道双向脱敏《墨》记忆同步协议与配对页开关。

### 2.6.0 十一曜旗舰美学与四分页主题商店、HPA 插件架构、Always-On 主动意图情绪引擎、GitHub CLI 协作反馈与桌面动态壁纸挂载（2026-12-10）

- **十一曜原生主题体系 + GPU 引力黑洞着色器 + P3R 9 角色 18×4K 动态切换**：在既有 8 套原生旗舰主题上正式实装社区大师美学三件套——`P3R Reload`（午夜电青斜切风 + 按需动态读取 9 角色 18×4K 壁纸与对角线斜切转场）、`Horizon Porcelain`（视界瓷白光学内棱镜玻璃）与 `Horizon Void`（GLSL 330 Core 事件视界引力黑洞 + 吸积盘涡流，含 CPU 高精回退）；全 11 主题 × 5 级表面 100% 通过 WCAG 2.1 AA/AAA 对比度门禁。
- **四分页主题中心工作台 + 在线社区商店 + 情绪流光边框 + Win32 动态壁纸挂载**：升级主题中心为「旗舰十一曜 / 在线社区商店 / 五维深度工坊 / 打包投稿与 PR 发布」四分页；支持无脑拉取 `v4main` 主题商店清单、10 秒实时试穿（`Esc` 无痕还原）、一键安装/卸载与按需下载 4K 扩展资源；新增阅读场景自动降暗背景（`<= 0.20`）、联动实时情绪状态的绕边流光边框（`MoodBorderBeam`），以及吸收自 HORIZON（MIT）的 Win32 `WorkerW` 桌面动态壁纸层挂载（兼容 Win10/Win11 24H2，全屏窗口遮挡自动 0% GPU 休眠）。
- **合并 `dev` 核心架构突破（HPA v1.2 + Always-On Intent v2.5 + GSV.CPP 按需语音接入）**：完整合入 6 模块 HPA 插件架构与热重载生命周期、一等原生插件 `always-on-intent v2.5.0`（Rust 确定性状态机 + 1,228 行可维护情绪池 + 桌面端「认知 → 主动意图与情绪池」原生工作台），并同步 `core-guard` / `echo-live` / `peer-watchdog` 稳定性修复；`gsv.cpp` 语音合成保留接口与按需一键安装脚本（`gsv.cpp/install-gsv.ps1`），绝不预装大模型撑胖安装包。
- **内置 GitHub CLI (`gh`) 社区协作引擎 & UI 美学自动化门禁**：底栏新增「反馈 / 提 Issue」入口，自动收集并经 `privacy-guard` 双重脱敏的诊断快照供用户预览确认后，通过本机 `gh` CLI 一键创建带标签 Issue 或提交社区主题 PR（未安装/未登录 `gh` 时自动优雅降级至浏览器预填链接）；新增 `tools/ui-design-gate.mjs` 美学反模式自动化扫描门禁。

### 2.5.0 原生 8 主题一镜到底美学升级、AuraBot 纯 Rust 吸收与事件层工坊、无痛更新、Harness 精细配置与社区皮肤中心（2026-12-09）

- **原生 8 主题美学精修 & 一镜到底动效（含共享坐标镜头推移）**：全量清零 27 个 Rust 文件硬编码漏色并补齐 8 主题 × `surface_0..=surface_4` 全表面 WCAG 2.1 AA 门禁；打通 `FontRole` 7 档与 `font_scale`（0.85x–1.35x）缩放；全仓 56 处动效 100% 接入 `MotionMode`（`Off` 零多余重绘）；移除 160ms 切 Tab 纯色黑幕，落地「灵境 ↔ 对话右翼」Live2D 共享坐标镜头推移（`HeroStageMorphState` + `RectSpring`）、全站 L2 模态 `ModalPop` 渐进景深与 240ms 平滑换肤。
- **彻底退役「星系（Galaxy）」& 根治社区 P0 Bug**：将 Rust Kernel 行数、宿主管线接入数、联邦星网在线数与手动遥测刷新无损迁入「灵境」；根治便携版 Kernel 指标快照假死、ECHO 面板三行 `无读数`、`Capability` 长文本撑爆弹窗黑屏及 `freshness` / `ledger` 回显缺陷。
- **AuraBot 纯 Rust 转写吸收 & 事件层 Soul 化原生工坊**：新增零外网依赖纯 Rust 核心库 `native/agent-soul-aurabot/`（7,639 行，含 RFC6455 WS、OneBot v11 双通道/断线补发、`leak-guard` 防泄露清洗与 SQLite 账本）并挂载进常驻微内核 `agent-soul-kernel`；桌面端事件层落地 6 组 16 视图 Soul 原生「AuraBot 工坊」，彻底消灭外部浏览器外跳。
- **无痛检测更新 + Harness 逐模型精细自定义 + 换气设置与肺活量微条 + 社区皮肤中心 (`themes/`)**：底栏常驻版本更新入口与启动单次温和提醒（SHA256 校验 + 便携版原地热替 / 手动打开目录双模式）；支持逐模型视觉开关（含传图门禁）、上下文窗口、MaxTokens 与思考强度挡位预选；开放全部 27 项换气/水位/自治/ECHO 参数与对话区「肺活量」呼吸微条；顶层 `themes/` 建仓并支持 `.soultheme` 一键打包、一键生成 `v4main` PR 投稿包及 `.microrig` 活体校验。

完整发布说明见 [`release-notes-3.3.0.md`](release-notes-3.3.0.md)；历史全部版本变更见 [`CHANGELOG.md`](CHANGELOG.md)。

---

## 文档索引

| 文档 | 内容说明 |
|---|---|
| [`CHANGELOG.md`](CHANGELOG.md) | 完整历史版本变更记录（含实测口径注记） |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | 双分支模型、6 大协作域、游戏插件契约、Rust-First 宪章与合规红线 |
| [`release-notes-3.3.0.md`](release-notes-3.3.0.md) | 当前最新版本发布说明与实测验收清单 |
| [`docs/BOOTSTRAP-PROMPTS.md`](docs/BOOTSTRAP-PROMPTS.md) | 新用户从零装配 & v3 老用户渐进迁移宿主提示词 |
| [`docs/ECHO-ARCHITECTURE.md`](docs/ECHO-ARCHITECTURE.md) | ECHO 四层检索、两套向量模型、性能实测与 `echo-graph.db` 图记忆架构 |
| [`docs/RELEASE-GUIDE.md`](docs/RELEASE-GUIDE.md) | 启动脚本避坑、本机部署、分发包构建、GitHub Release 与自检工具 |
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | 解耦架构与多宿主协议设计原则 |
| [`mobile/UI-CONTRACT.md`](mobile/UI-CONTRACT.md) | Android 移动端 Rust FFI 契约与 UI 层 8 条不可逾越红线 |
| [`plugins/README.md`](plugins/README.md) | DSH 侧必需插件安装与三条接线判据 |
| [`docs/已知限制.md`](docs/已知限制.md) | 已确认限制清单、触发条件与实测记录 |
| [`docs/releases/`](docs/releases/) | 历史各版本单版 Release Notes 归档 |

---

## 开源许可

[MIT](LICENSE)
