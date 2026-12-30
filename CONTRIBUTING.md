# 贡献与协作开发指南（Contributing to AgentSoul）

欢迎参与 **AgentSoul**（`cyanwell/dsh-agent-soul`）及配套形象工坊 **Creative Studio**（`cyanwell/dsh-creative-studio`）的协作开发。为了在多人并行推进时减少核心文件冲突、守住隐私与安全底线、并保持仓库长期可构建与实测可信，请所有协作者遵守本指南。

---

## 一、预览开发与稳定晋级

功能开发、问题修复与实验均以 `v4main` 为最终集成目标。协作分支的约定继续生效。工程检查、界面规范与验收记录见[预览开发手册](docs/preview-development.md)。

```mermaid
flowchart LR
    DEV["dev 分支（核心协作者自治共创区）"]
    FEAT["独立功能 / 修复 PR（基于最新 v4main）"]
    V4["v4main 受保护预览主线"]
    STABLE["ASstable 稳定发行线"]
    CS["dsh-creative-studio main（镜像同步 studio-rig）"]
    EXT["非 Git 协作通道（设计稿 / 原型 / 外部适配包）"]

    DEV -->|"自审 + 声明板块与目录后 push"| DEV
    DEV -->|"成熟模块按批验收合流"| V4
    FEAT -->|"提 PR 通过 6 项硬闸门"| V4
    EXT -->|"维护者转译接入 + Co-authored-by 署名"| V4
    V4 -->|"studio-rig 单一真相源同步"| CS
    V4 -->|"预览验收、独立审阅、制品校验"| STABLE
    V4 -->|"合流后同步基线"| DEV
```

| 仓库 / 分支 | 定位与写入权限 | 合流与发版机制 |
|---|---|---|
| **`dsh-agent-soul` · `v4main`** | 受保护预览主线，维护总装组负责集成 | 外部变更通过 PR 合入，`dev` 按批合流。预览标签使用 `vX.Y.Z-preview.N`，GitHub 标记 Pre-release。 |
| **`dsh-agent-soul` · `ASstable`** | 经过验收的稳定发行线 | 记录通过审阅的源提交、验收证据和制品摘要，再用 `vX.Y.Z` 发布正式包。 |
| **`dsh-agent-soul` · `dev`** | **协作者自治共创区**，已授权的核心协作者拥有直接 push 权限 | 允许独立探索、模块化重构与并行联调；**每次 push 前必须完成 5 步自审并声明板块与落盘目录**，严禁强推与污染公共目录。 |
| **`dsh-creative-studio` · `main`** | 创作工坊与 Rig Studio 主线 | `crates/studio-rig` 与 AgentSoul `native/studio-rig` 保持**单一真相源**镜像同步，禁止双仓各自漂移。 |

> 历史 `main` 分支为已停止维护的 v3 插件形态，请始终基于最新 `v4main` 或 `dev` 开展工作。

---

## 二、6 大协作模块域与目录领地

按模块域划清职责边界，尽量避免多人同时修改同一高热核心文件；跨模块域改动请先通过 Issue、PR 或团队协作通道同步接口契约。

| 模块域 | 主要维护者 / 角色 | 核心职责 | 主要技术栈 | 主责目录 / 领地 | 协作与交付方式 |
|---|---|---|---|---|---|
| **1. 全栈总装与发布守门域** | `@cyanwell` 及核心维护者 | 全栈工程总装、`v4main` 安全与隐私终审、架构仲裁、PR 审阅与 `dev` 验收合流、双仓 Release 发布 | Rust + Node + Web | `v4main` 全局总装、`dsh-creative-studio`、发布脚本与门禁 | 统管 `v4main` 与发版节奏；小版本发布后向 `dev` 回同步基线 |
| **2. 跨端 Rust 核心与独立审计调研域** | `@moanlixin` | ① 跨端 Rust 核心（`soul-core` / `soul-llm` / `soul-ffi`）与 Android 移动端；② 独立审计 `dev` / `v4main` 质量、安全与回归风险；③ 同类项目实测调研与架构路线分析 | **Rust** + Kotlin/Compose（薄壳） | `mobile/`、`native/agent-soul-kernel/`（协同推进与 `soul-core` 收敛） | 独立模块与高优先级止血修复可直接提 PR 到 `v4main`；大特性可在 `dev` 联调 |
| **3. 交互体验与缺陷补齐域** | 交互体验与缺陷修复协作者 | 用户侧交互打磨、功能盲区与实机边界缺陷复现及精准补齐（窗口/托盘、会话体验、边界兼容） | Rust (`egui`) + Node | `native/agent-soul-desktop/src/workspace/`、`tools/`、Open Issues 专项修复 | 清晰小修直接提 PR 到 `v4main`；复杂交互可在 `dev` 联调后合流 |
| **4. Harness 编排、QA 守门与形象引擎设计域** | `@OwlDreamer` | ① Harness 功能主力（智能体团队、委员会专家体系、行为监督与任务编排）；② 工程级 QA 守门与自动化回归测试；③ 形象引擎、桌宠窗口与统一形象驱动协议设计 | **Rust** + Node（逐步下沉至 Rust） | `native/studio-rig/`、`native/agent-soul-desktop/src/pet_*` & `stage/`、`plugins/agent-committee/`、`plugins/soul-swarm/`、`src/companion/`、`docs/` | 在 `dev` 推进实验与模块化拆分；成熟子系统按模块拆小 PR 合进 `v4main` |
| **5. 前端视觉与 UI 美化域** | 核心维护者 + 前端视觉与 UI 设计协作者 | 桌面端与 Web 端视觉语言、主题体系、布局美学、动效微交互、组件易用性重构与设计走查 | 设计规范 / HTML+CSS 原型 → Rust `egui` & Web | `native/agent-soul-desktop/src/theme.rs`、`ui_kit.rs`、`soul_gfx/`、`src/web/` | 支持 PR 或非 Git 通道交付设计稿/HTML+CSS 原型/Token 规格，维护者转译落地并按规范署名 |
| **6. 独立游戏生态适配域** | 外部独立游戏生态协作者 | 独立开发第三方 AI 驻留世界游戏（如 Jinglan World 类项目）与配套端；AgentSoul 侧预留标准轻量化适配接口并协同资产/协议对接 | 外部独立项目 + 轻量化适配桥 | AgentSoul 预留 `plugins/games/<game-id>/`（仅放轻量化适配桥，不含游戏本体与二进制） | 严格遵循下文第三节的 4 条解耦契约 |

---

## 三、外部游戏生态插件标准解耦契约

为支持第三方驻留世界游戏（例如 **Jinglan World** 类外部游戏生态）与 AgentSoul 无缝联动，同时保持 AgentSoul 主仓纯净、安全与轻量，外部游戏生态接入统一遵守以下 **4 条标准解耦契约**：

1. **宿主工厂适配契约（去私有包耦合）**
   - AgentSoul 在插件宿主层预留标准外部游戏适配入口 `plugins/games/<game-id>/`，通过工厂注入方式向游戏适配器提供标准的 `defineTool`、`getSessionContext`、`pushWorldMessage`、`openPanel` 能力。
   - 游戏核心逻辑采用依赖注入（如 `create(deps)` 工厂模式），无需直接依赖特定宿主的私有包（例如 `@deepseek-ai/*`），即可脱离单一宿主直接运行在 AgentSoul 上。
2. **世界事件与现实账本隔离**
   - 来自外部游戏服务端的世界事件与动作结果，必须统一标记为独立游戏来源域（例如 `source: "game:<game-id>"`）。
   - 游戏域事件**仅参与游戏会话演绎，严禁自动写入用户现实承诺/事实账本 `mo_ledger`**；游戏登录凭据（`token` 等）仅保留在插件本地存储，绝不注入模型上下文。
3. **展示面板槽位与资产协作口**
   - AgentSoul 桌面端与 Web 端为外部游戏插件预留标准的侧边栏/内嵌面板槽位（用于承接角色档案、成就、相册等只读/交互视图）以及外部 HUD 跳转口。
   - 角色立绘与形象渲染可对接 AgentSoul 统一形象驱动协议，复用公共视觉与舞台能力。
4. **依赖与二进制独立发行，禁止静默写注册表**
   - `node_modules/`、独立客户端可执行文件（如 `*.exe`）、WebView2 `.dll` 等第三方依赖与预编译二进制**严禁提交进 `dsh-agent-soul` Git 主仓**，应由游戏项目独立打包发行。
   - 任何涉及写入 Windows 注册表的动作（例如注册自定义 `HKCU\Software\Classes\<scheme>` URL Protocol 唤起桌面小窗），**必须在用户显式点击启用按钮后触发**，严禁在插件加载或初始化阶段静默执行。

---

## 四、Rust-First 语言宪章与工程纪律

AgentSoul 确立以 **Rust 为主（Rust-First）** 的长期演进路线，推动桌面端、移动端与形象引擎共享底层核心。

| 层级 | 语言规范 | 明确边界（做什么 / 不做什么） |
|---|---|---|
| **核心引擎与客户端层** | **Rust（强制首选）** | 所有**新核心能力**、桌面端、形象与图形引擎、移动端核心、高性能检索与存储、本地服务与桌宠底层，一律优先使用 Rust；公共能力下沉为跨端共享 crate（推动 `native/agent-soul-kernel` 与 `mobile/crates/soul-core` 逐步收敛，`studio-rig` 实现桌面/移动/Creative Studio 共用）。 |
| **历史内核与轻胶水层** | **Node ESM（冻结维护，只修不膨）** | 仅用于维护既有 7310 本地服务、Aurabot、MCP/OneBot 协议胶水与测试脚本；**禁止**在 Node 层继续新增大体积重计算模块或同步阻塞式全盘日志扫描，存量重路径按节奏逐步下沉至 Rust。 |
| **展示壳层** | **Web HTML/CSS/JS & Kotlin/Compose（薄壳）** | 只负责渲染、排版与交互反馈；**严禁**将鉴权、密钥处理、账本写入闸门、审批判定等灵魂核心语义放进 UI 壳层（严格遵守 [`mobile/UI-CONTRACT.md`](mobile/UI-CONTRACT.md) 中的 8 条 UI 红线）。 |

### Rust 工程 4 条硬纪律

1. **统一格式与静态检查**：提交前必须通过 `cargo fmt --check`、`cargo clippy --all-targets`（零 error）与 `cargo test`。
2. **依赖克制与跨端纯净**：优先选择纯 Rust、MIT / Apache-2.0 生态 crate；未经架构评审不引入重型 C/C++ 原生绑定，保护 `studio-rig` 零 C 依赖与移动端快速交叉编译优势。
3. **崩溃防御与长时健壮**：桌面 release 配置启用 `panic = "abort"`，任何来自文件、网络或用户输入的数值与切片必须先做边界校验（防 `clamp` 上下界反序、防 `NaN` 毒化、防索引越界）；长时运行计时器统一使用 `f64` 避免精度漂移。
4. **合规与伦理红线**：坚持 Clean-Room 自研与合法开源互操作，严格遵守下文第七节的开源合规红线。

---

## 五、目录红绿灯、`dev` 自审与 `v4main` PR 闸门

### 5.1 目录红绿灯（先看区，再动手）

| 区域 | 典型路径 | 改动规则 |
|---|---|---|
| **🟢 绿区（模块独占目录）** | `mobile/`、`plugins/games/<id>/`、`native/agent-soul-desktop/src/pet_*.rs`、`docs/<专题>.md` | 所属模块域内自由迭代，推 `dev` 时按模板声明板块与目录即可。 |
| **🟡 黄区（跨组协同目录）** | `native/studio-rig/`、`native/agent-soul-desktop/src/workspace/`、`plugins/agent-committee/`、`plugins/soul-swarm/`、`src/` | 改动前先同步协作意向；严禁在 `dev` 与 `v4main` 使用同一插件版本号平行分叉。 |
| **🔴 红区（高冲突核心文件）** | `native/agent-soul-desktop/src/main.rs`、`models.rs`、`api.rs`、`src/web/server.mjs`、`src/core-entry.mjs`、`Cargo.toml`、`package.json` | **严禁直接往红区大文件里堆砌数百行新功能！** 新功能必须先拆为独立模块文件，红区文件仅允许极简的注册/挂载接线，并在提交声明中显式标注。 |

### 5.2 推送 `dev` 前强制 5 步自审清单

核心协作者拥有 `dev` 直接 push 权限的前提是**推前自审 + 清晰声明**，防止 `dev` 演变为难以合流的冲突区：

1. **声明板块与精确落盘目录（缺一不可）**
   - Commit Message 采用「板块标签 + 约定式提交前缀」，正文明确列出落盘目录、是否触碰红区以及实跑测试结果（推荐同步简报至团队协作频道）：
     ```text
     [板块: 交互体验] feat(workspace): 新增关窗行为选择弹框
     - 落盘目录: native/agent-soul-desktop/src/workspace/close_prompt.rs
     - 红区接线: native/agent-soul-desktop/src/main.rs（+12 行入口挂载）
     - 自测结果: cargo test 251/251 PASS; privacy-guard --check-repo 0 violations
     ```
2. **隐私门禁 0 命中（含测试夹具）**
   - 本地必须执行 `node .githooks/privacy-guard.mjs --check-repo`（或 `npm run privacy:check`）确保 **0 违规**。
   - 单测中若需测试敏感路径或密钥拦截，**必须使用动态拼接或明显占位模板**（如 `<USER>` / `fake-test-key`），严禁写死本机家目录路径或酷似真实密钥的字面量。
3. **代码自审与测试过关**
   - 逐文件检查 `git diff --stat`，确认无临时调试日志残留、无无意整文件格式化，且受影响模块编译与单元测试全部通过。
4. **严禁脏物入库**
   - 严禁提交 `target/`、`node_modules/`、`*.exe` / `*.dll` / `*.apk`、本机 `.cargo/config.toml`、临时截图、真实 API Key / Token / 私人聊天记录或个人身份信息。
5. **严禁破坏公共历史**
   - 严禁对 `dev` 执行 `git push --force`；推送前先拉取并合并/变基最新 `origin/dev`，避免覆盖他人提交。

### 5.3 向 `v4main` 提 PR 的 6 项硬闸门

1. **单一职责**：一个 PR 只解决一类问题或合入一个独立子模块，不将多个不相关改动打包成一个巨型 PR。
2. **基于最新 `v4main`**：提交前与最新 `origin/v4main` 对齐，确保零合并冲突。
3. **测试与实测证据**：PR 描述中附上实际运行过的测试命令与真实通过数字（交证据，不交口头承诺）；缺陷修复优先附带「修复前必挂、修复后必过」的回归测试。
4. **隐私门禁全绿**：`node .githooks/privacy-guard.mjs --check-repo` **0 命中**。
5. **接口契约双向一致**：凡新增或修改桌面端 ↔ 内核 / 移动端 ↔ 核心的 API 字段，必须双向核对 JSON 序列化与反序列化定义，杜绝 `serde` 别名冲突或类型错配。
6. **实测口径一致**：若同步更新 `README.md` 或其它文档，只写已落地且经实测验证的能力与数字，不写未实现或夸大宣传。

---

## 六、无 Git 账号协作者署名流（`Co-authored-by`）

AgentSoul 欢迎设计师、产品体验师与独立创作者通过非 Git 通道（例如交付设计稿、HTML/CSS 交互 Demo、设计 Token 规格、视觉走查清单或外部适配包）参与贡献：

- 由负责转译与落地的维护者在对应 Commit Message 末尾规范添加署名 Trailer：
  ```text
  Co-authored-by: <协作者公开署名> <<协作者公开邮箱或 noreply 地址>>
  ```
- 同步在当期 `release-notes-<ver>.md` 与 `CHANGELOG.md` 中标注贡献内容，确保非 Git 通道贡献得到透明、持久的署名记录。

---

## 七、开源合规与伦理红线

所有进入 `dsh-agent-soul` 与 `dsh-creative-studio` 的代码、协议与资产必须严格遵守以下不可妥协的红线：

1. **坚持 Clean-Room 自研与合法开源互操作**：形象引擎与角色生态统一采用 **SoulRig（`.soulrig`） / `.microrig` v2 默认方案 + 可选 VTube Studio 桥接 + `psd2live` 命名规范互操作**。
2. **严禁逆向闭源二进制格式**：严禁对 Live2D Cubism `.moc3` 等闭源专有格式或闭源 SDK 执行逆向工程、反编译或未授权解析。
3. **严格尊重开源社区的 AI 参与政策**：对于已明确声明拒绝 AI 代理参与的开源项目（例如 **Inochi2D**、**ayagami** 等），本项目的维护者与 AI 协作工具一律**不克隆、不分析、不参考其源码**，也不向其上游提交由 AI 生成的 Issue 或 PR。
4. **凭据与用户隐私零泄露**：所有公开文档、测试夹具与构建产物必须通过 `.githooks/privacy-guard.mjs` 扫描及 `findUserPathsInBinary` 二进制路径检查。
