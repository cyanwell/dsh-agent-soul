# AgentSoul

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

### 2.4.1 社区 PR #47 合流、Android 底座并入、7310 性能止血与文档协作治理（2026-12-07）

- **社区贡献与跨端并入**：无冲突合入 PR #47 全部 9 项已验证修复（`studio-rig` 坏限位防 panic、NaN `dt` 拦截、f64 长时计时、手势槽无空档与阶跃防闪现、动作同层交叉淡出、群聊合并窗口硬上限、Aurabot 记忆按 `chatId` 隔离、SVG 资产 `CSP: sandbox` + `nosniff` + `attachment` 防同源 XSS、插件热重载防沙箱降级提权）；同步合入 `dev` 的 `echo` generation 0 会话名支持与完整隔离的 Android 移动端底座 `mobile/`（Rust `soul-core` / `soul-llm` / `soul-ffi` + Kotlin Compose 薄壳，9 commits）。
- **Port `7310` 性能根治与控制桥诚实声明**：根除 `soul_health` 同步遍历全量 2,000+ 会话文件导致的主线程 40–55 秒冻结（改为优先走 Rust kernel / 轻量元数据 `<20ms` 响应）；`echo-live` 空源指数退避预检不持写锁且解耦 DSH/v4 写锁；`peer-watchdog` 改为异步追加 + 里程碑节流 + 2 MB 轮转；`GET /api/sessions` 支持 `?limit=`/`?offset=`；`agy-agent-soul-bridge` 按 `lsReady` 诚实上报能力并移除无效 `UpdateConversation(prompt)`。
- **Open Issues #43 / #38 闭环**：补全 `dsh-agent-soul-bridge` `files[]` 漏包与能力表、`autonomy-host` 归一化 `session-` 前缀；后端 `/api/echo/open` 与 `openEchoPtr` 补齐 `v4log:` 指针回退读取 `frame_index` / `SessionStore` 原文（含路径穿越防护与受众隔离）。
- **文档瘦身与多人协作宪章**：`README.md` 由 1,054 行瘦身至清爽实测门面，全量历史更新拆入 [`CHANGELOG.md`](CHANGELOG.md)，旧版发布说明归档至 [`docs/releases/`](docs/releases/)，新增公开开源协作规范 [`CONTRIBUTING.md`](CONTRIBUTING.md)（双分支模型、Rust-First 宪章、目录红绿灯与外部游戏适配契约）。

完整发布说明见 [`release-notes-2.4.1.md`](release-notes-2.4.1.md)；历史全部版本变更见 [`CHANGELOG.md`](CHANGELOG.md)。

---

## 文档索引

| 文档 | 内容说明 |
|---|---|
| [`CHANGELOG.md`](CHANGELOG.md) | 完整历史版本变更记录（含实测口径注记） |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | 双分支模型、6 大协作域、游戏插件契约、Rust-First 宪章与合规红线 |
| [`release-notes-2.4.1.md`](release-notes-2.4.1.md) | 当前最新版本发布说明与实测验收清单 |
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
