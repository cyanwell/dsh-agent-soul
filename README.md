# AgentSoul

**v4.6.2 · 性能优化、工程闭环与 150 轮 ECHO 压测收口**　[本版发行说明](docs/releases/release-notes-4.6.2.md) · [下载 4.6.2 稳定版](https://github.com/cyanwell/dsh-agent-soul/releases/tag/v4.6.2) · [AgentSoul 官网](https://agentsoul.ink/)

在「记忆 → 记忆观测台」输入问题，查看命中的原件和待核实的关系。例如，问开业年份时，关闭年份不能直接拿来作答。图脉冲可核对待办、草稿与反馈，换气后仍能沿来源查回受保护的原句。4.4 默认保留可读原文，对有疑点的关系给出核实提示。强制拦截仅供隔离研究。

[技术报告](https://agentsoul.ink/echo-huanqi.html) · [77 道缺答题复盘](https://github.com/cyanwell/dsh-agent-soul/blob/v4.4.0/docs/v4/echo-44-review-77.md) · [送达审计与未达目标](https://github.com/cyanwell/dsh-agent-soul/blob/v4.4.0/docs/v4/echo-44-evidence-audit.md) · [开发与验收方案](https://github.com/cyanwell/dsh-agent-soul/blob/v4.4.0/docs/v4/echo-4.4-plan.md)

从单一宿主解耦出来的**独立灵魂层运行时**——把会话原文、分层记忆检索（ECHO）、只追加账本（《墨》）、Cache-Aware 换气虚拟内存、人格层与多端活体形象收归独立软件管理，通过标准 MCP 与轻量桥接协议服务任意 AI Harness。

- **后端零第三方 npm 依赖**：纯 Node.js（`>= 22.23.4` / `24.x` 内置 `node:sqlite` FTS5）+ 纯 Rust 原生微内核 / GPU 桌面端 / 2D 骨骼引擎与 Android 核心。
- **原文永久留存 + 门牌可回溯**：会话原文以裸 JSONL 持久化，全部检索与换页结果携带精确门牌（`log:` / `v4log:` / `corpus:` / `mo:`），方便回读原文。对于证据不全的开放式问题，仍需自行核实。
- **推荐形态（Attached）**：搭配外部 AI Harness（Antigravity / Claude Code / Codex / OpenCode / DeepSeek Harness / ZCode）作为常驻记忆与灵魂底座，也支持独立运行内置 Harness 对话。

| 分支 | 定位 | 状态 |
|---|---|---|
| **`v4main`** | **预览主线** —— 受保护的 v4 集成基线（若 `git clone` 落到旧分支请执行 `git checkout v4main`） | 活跃集成中 |
| **`ASstable`** | **稳定发行轨** —— 从验收通过的 `v4main` 提交晋级，记录生产验收与制品摘要 | 按发布晋级 |
| `dev` | 核心协作者共创区（经审查与门禁后按批合入 `v4main`） | 协作者共创 |
| `main` | v3 历史分支（寄生于单一宿主的旧插件形态，与 v4 不兼容） | 已停止维护 |

---

## 3 步快速开始

### 第 1 步：下载安装或源码启动

- **Windows 发行版（推荐）**：前往 [GitHub Releases](https://github.com/cyanwell/dsh-agent-soul/releases/latest) 下载 `AgentSoul-Setup-<ver>.exe`（无需管理员权限，升级与卸载均保留 `config.json` 与 `data/`，已通过 `Setup.cs` + `tools/verify-setup.mjs` 全隔离沙盒「安装 → 验活 → 卸载」E2E 闭环验证），或解压便携包以当前登录用户身份运行 `AgentSoulNative.exe`。
  - **代码签名与验真**：`v4.6.2` 全部 5 个 Windows 二进制均已采用 Authenticode 代码签名（RSA-3072 SHA-256 + DigiCert RFC3161 时间戳），公开公钥证书见 [`certs/AgentSoul-CodeSigning.cer`](certs/AgentSoul-CodeSigning.cer)（外部机器如需消除 SmartScreen 未知发布者提示，可导入该 `.cer` 或在本地打包时替换为商业 OV/EV 证书指纹）；发布脚本 `tools/publish-release.ps1` 支持无 PAT/401 时自动回退至原生 `gh` CLI。
  - **`v4.6.2` 干净复测摘要**：Darwin 80 空载 **`score = 100.0`**（`Avg 13.778 ms / P95 25.159 ms`，`latencyPenalty = 0`，6 项准确率全 `1.000`；冷启动首轮 JIT 预热 `P95 30.283 ms`、`score = 99.86`）、ECHO 4.7 OOV A/B 干净沙盒 **正例 `6/6` + 负例 `3/3`（`P46_Irrel_clouds`/`OOV_Neg_rain`/`OOV_Neg_jade`）严格 `abstain(0)`**、Harness Extreme 全套 **`6/6 PASS`**。

  | `v4.6.2` 制品 | 大小（bytes） | SHA-256 |
  | --- | ---: | --- |
  | `AgentSoul-Setup-4.6.2.exe` | `186301844` | `58019c394cb28320c55f5ea71bec9436dfb6acbe30894f519d7180029c5cff7d` |
  | `AgentSoul-4.6.2-portable.zip` | `186118014` | `7e199ddc4ce4af87c6ad2965e2462ec55426e2d22363b4273510344dfdc1d28c` |
  | `AgentSoul-4.6.2-htmlpatch.zip` | `1934400` | `ce2792c3e7728c4d204dbb1379bd78df375a076cbb1d3677754146b180e209a0` |
  | `SHA256SUMS-4.6.2.txt` | `453` | `56e8af9d892778b3786cbe1fb3f0b7919eee6103ad5bd0b35aaf8e10db14dab8` |
- **开发者源码运行**（需 Node.js `>= 22.23.4` 或 `24.x`）：
  ```bash
  git checkout v4main
  npm start                 # 启动本地 7310 Core
  npm test                  # 运行 Node 单元、契约与门禁测试
  npm run privacy:check     # 运行隐私与凭据零泄露门禁
  ```

### 第 2 步：配置模型并验证真实可用性

纯本地计算可完成收帧、建索引与账本门禁；换气诊断、语义检索辅助与自主判断需配置 LLM（支持 13+ 云端供应商 OpenAI / Anthropic / Gemini 三协议，或本地 Ollama / LM Studio / vLLM 免 Key 直连）。

1. 启动后打开 `http://127.0.0.1:7310/setup`（或桌面端「设置 → 模型接入」），保存配置（推荐通过 Windows DPAPI 加密存 Key，`dpapi:<id>` 或 `env:<ENV_NAME>`，避免明文写入 `apiKey`）：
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
2. 执行健康检查确认真实可用（`llmReady` 仅代表 Key 可解密，`llmUsable: true` 才代表最近一次真实调用成功）：
   ```powershell
   Invoke-WebRequest http://127.0.0.1:7310/api/health -UseBasicParsing
   ```

### 第 3 步：接入你的 AI 宿主

- **Antigravity / Claude Code / Codex / OpenCode / Generic MCP / ZCode**：在设置页自动探测本机宿主并一键复制对应 MCP 配置。
- **DeepSeek Harness (DSH)**：安装本仓库 `plugins/` 下的 `dsh-agent-soul-bridge` 与 `dsh-mcp-hub`（见 [`plugins/README.md`](plugins/README.md)），并参考 [`docs/BOOTSTRAP-PROMPTS.md`](docs/BOOTSTRAP-PROMPTS.md) 完成装配与建库。
- **Rust 原生组件构建（可选）**：`npm run build:kernel`（微内核）/ `npm run build:desktop`（桌面端）。

---

## 核心能力与架构索引

### 架构与实测边界

| 维度 | 核心能力与边界说明 | 详见文档 |
|---|---|---|
| **ECHO 分层记忆与纯数理内核** | 4 层索引 + `echo-graph.db` / `ge_conflict` / `historical_bridge` + 软白化与统一来源限定谓词 + 四时间双时态解析 + SCC-safe 拓扑线性化 + `GeneVault` 只追加版本仓 | [`docs/ECHO-ARCHITECTURE.md`](docs/ECHO-ARCHITECTURE.md) · [`v4.3 数理与换气 RFC`](docs/v4/echo-v43-unified-math-and-mingjian-rfc.md) |
| **换气（HuanQi）× VCTX 虚拟上下文** | Cache-Aware 步级无损遮蔽、逻辑 5 段式 CCP 上下文编译、Blume-Capel `dSB` 三态打包、ECHO × 换气单一代际预算账户与 4 步无损 Round-Trip、VCTX-100M 零新工具虚拟分页 | [`docs/v4/echo-mathematical-foundations.md`](docs/v4/echo-mathematical-foundations.md) · [`docs/v4/echo-v43-unified-math-and-mingjian-rfc.md`](docs/v4/echo-v43-unified-math-and-mingjian-rfc.md) |
| **只追加账本与安全守卫** | SQLite `mo_ledger` 主动记忆（`promise` 强制双闸人工确认）、检索前计数与交付前原文一致性门禁（失配 fail-closed）、声明式 `L1/L2/L3` 能力门禁与只读模式 | [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) · [`docs/已知限制.md`](docs/已知限制.md) |
| **多宿主、事件层与原生端** | 45 个核心 MCP 工具 + 5 主平台 / 2 兼容入口自接入与 Ed25519 审批协调；「灵犀（`presence`）」跨进程事件层；原生 Rust GPU 桌面端（7 栏工作台 + `.soultheme` 动态主题 + 像素穿透桌宠）、Web 控制台与 Android 移动端 | [`docs/BOOTSTRAP-PROMPTS.md`](docs/BOOTSTRAP-PROMPTS.md) · [`mobile/UI-CONTRACT.md`](mobile/UI-CONTRACT.md) |

### 多端形态

- **原生桌面端（默认主程序）**：`native/agent-soul-desktop` → `AgentSoulNative.exe`（Rust `eframe/egui` + OpenGL 3.3 SDF，无 WebView 依赖，支持 CPU 回退），内置 7 栏工作台、144Hz 帧调度、`.soultheme` 开放主题与 `studio-rig` 纯 Rust 2D 骨骼活体舞台。
- **Web 控制台**：`src/web/` 零构建静态页，监听 `http://127.0.0.1:7310`（`/lumen`、`/dashboard`、`/organs`、`/echo`、`/yantai`、`/waker`、`/settings`）。
- **Android 移动端**：`mobile/`（纯 Rust `soul-core` / `soul-llm` / `soul-ffi` + UniFFI + Kotlin Compose 薄壳，严守 [`mobile/UI-CONTRACT.md`](mobile/UI-CONTRACT.md) 8 条红线）。

### 仓库目录结构

```text
agent-soul/
├── src/                    # 本地 7310 Core（Node ESM 零第三方依赖）
│   ├── agent/              #   Harness 上下文管理、回合循环与换气停滞刹车
│   ├── adapters/           #   MCP 工具、控制通道与宿主/出站适配
│   ├── cognitive/          #   原生融合认知与 HMM 记忆脉冲
│   ├── db/                 #   SQLite meta / vectors / echo-graph / mo_ledger / 纯数理内核
│   ├── federation/         #   跨平台联邦协作总线、Ed25519 配对与一次性审批协调
│   ├── harness/            #   Harness v4.0 TaskRun / Worktrees / Review / Watchdog / PTC
│   ├── memory/             #   EchoMemoryKernel / GeneVault / 离线 RSI / 换气与 dSB 打包
│   ├── organs/             #   autonomy / compaction / huanqi / ledger / soul-ark / waker
│   ├── presence/           #   灵犀原生事件层（跨进程租约、统一 Envelope 与六层联动）
│   ├── team/               #   原生融合智能体团队、Codex 专家台与专家委员会
│   ├── vctx/               #   VCTX-100M 零新工具虚拟上下文（分页、路标树、预算代际仲裁、MMU）
│   └── web/                #   Web 控制台、主题审核、Live2D 接口与 HTTP/SSE 服务
├── native/                 # Rust 原生组件（agent-soul-desktop / agent-soul-kernel / studio-rig）
├── mobile/                 # Android 移动端（Rust soul-core / soul-ffi + Kotlin Compose 薄壳）
├── plugins/                # 宿主桥接插件（DSH / Antigravity）与内置扩展插件
├── tools/ & benchmarks/    # 索引同步、打包发布、离线消融基准与验证工具
├── test/                   # Node 单元、集成、契约与打包门禁测试
└── docs/                   # 架构说明、v4 RFC、装配指南、发布手册与历史 Release Notes
```

### 文档索引

| 文档 | 内容说明 |
|---|---|
| [`CHANGELOG.md`](CHANGELOG.md) | 完整版本演进历史与实测记录 |
| [`docs/v4/echo-v43-unified-math-and-mingjian-rfc.md`](docs/v4/echo-v43-unified-math-and-mingjian-rfc.md) | v4.3 纯数理统一内核、正确性三洞闭环与 ECHO × 换气深耦合 RFC |
| [`docs/v4/echo-mathematical-foundations.md`](docs/v4/echo-mathematical-foundations.md) | ECHO 记忆系统数学公理化理论、几何边界与反例构造 |
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | 解耦架构与多宿主协议设计原则 |
| [`docs/ECHO-ARCHITECTURE.md`](docs/ECHO-ARCHITECTURE.md) | ECHO 四层检索、双向量模型、性能实测与 `echo-graph.db` 图记忆架构 |
| [`docs/BOOTSTRAP-PROMPTS.md`](docs/BOOTSTRAP-PROMPTS.md) | 新用户从零装配与老用户渐进迁移宿主提示词 |
| [`docs/RELEASE-GUIDE.md`](docs/RELEASE-GUIDE.md) | 启动脚本避坑、本机部署、OneBot 通道、分发包构建与自检工具 |
| [`docs/已知限制.md`](docs/已知限制.md) | 已确认限制清单、触发条件与实测记录 |
| [`docs/releases/`](docs/releases/) | 历史各版本单版 Release Notes 归档 |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | 开源协作规范、双分支门禁、Rust-First 宪章与 Clean-Room 合规红线 |

---

## 开源许可

[MIT](LICENSE)
