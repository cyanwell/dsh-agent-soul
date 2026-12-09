# 审包说明：`always-on-intent` v2.5.0（常驻主动意图状态机一等原生插件）

> 面向代码评审与合入 `v4main` 审包人员的结构化核查说明。本次 v2.5.0 增量提交在 v2.4.0 基础上完整并入**可随时维护的情绪引擎联动闭环**，依然保持零核心仓侵入。

---

## 一、改动范围（零核心侵入）

本次 v2.5.0 增量**未新增任何核心仓改动**（仅沿用 v2.4.0 已在 `src/plugins/index.mjs` 登记的 1 行白名单），全部改动收敛在独立插件目录与单测文件内：

| 路径 | 改动性质 | 说明 |
| --- | --- | --- |
| `src/plugins/index.mjs` | 保持（v2.4.0 已加 1 行） | `FIRST_CLASS_REPO_PLUGIN_IDS` 已包含 `'always-on-intent'` |
| `plugins/always-on-intent/lib/emotion-engine.mjs` | **v2.5.0 新增** | 零外部依赖的情绪引擎：历史会话语料校准（初始倾向预设 + 分情绪锁定覆盖）、最终参数安全钳位与 `emotion-profile.json` 互通、5 正交语用簇去重、双轴防复读采样、紧急告警护栏、逐规则情绪池维护与锁定保护 |
| `plugins/always-on-intent/lib/orchestrator.mjs` | v2.5.0 联动 | `JUDGING` 静态性格锚点 + 单情绪执行指令注入；`FEEDBACK` 按 `(ruleId, emotion)` 记账；`SM-C AUDIT` 输出 `ruleEmotionPools` 并在提交 Rust/JS 严格校验前剥离，提交成功后自动过护栏落盘 |
| `plugins/always-on-intent/lib/session-bridge.mjs` | v2.5.0 增量 | 真会话 `assistant` 帧元数据补充 `selectedEmotion` / `selectedCluster` |
| `plugins/always-on-intent/index.mjs` & `plugin.json` | v2.5.0 增量 | 升版至 `2.5.0`，新增 8 条 `/emotion*` 双形态（PluginHost + HPA DTO）路由与 1 个带 Harness `digest` 的 Agent 工具 `always_on_emotion_config` |
| `plugins/always-on-intent/ui/panel.html` | v2.5.0 增量 | 新增独立「情绪引擎（可维护）」标签页（初始化倾向校准 + 最终参数微调 + 逐规则情绪池编辑/锁定）及规则卡内联情绪标签与快捷「配情绪」入口 |
| `plugins/always-on-intent/docs/*` | v2.5.0 同步 | 同步更新用户指南、模型手册、AI 冷启动手册与本审包说明 |
| `test/always-on-intent.test.mjs` | v2.5.0 扩充 | 新增情绪引擎校准、参数钳位导入导出、5 簇护栏与紧急告警拦截、双轴防复读、锁定防审计覆盖、端到端 `JUDGING + AUDIT` 联动与 HPA 工具/路由测试 |

**二进制与隐私洁净承诺**：
- 仓库内 **不包含任何 `.exe` / `target/` / 用户 `data/` / `config.json` / 个人密钥或本机私密路径**。
- 插件未预编译 Rust 二进制时自动切换至零依赖 `lib/js-engine-fallback.mjs` 协议兼容引擎（确保 `git clone` / CI / macOS / Linux 开箱即跑）；编译 `engine-rs/` 放入 `bin/` 后自动无缝切回原生 Rust 引擎（SHA-256 校验、文件锁、2-Phase 审计清单）。

---

## 二、核心功能核查点

### 1. 全量接入 Soul 模型 + DeepSeek 官 Key 默认 + 分环节模型策略
- **源码**：`plugins/always-on-intent/lib/model-policy.mjs`、`lib/orchestrator.mjs`、`ui/panel.html`
- 通过 `llm.listProviders()` 与 `llm.listModels()` 全量枚举 Soul 已配置模型（纯脱敏 DTO，绝不暴露 `apiKey` / `headers`）。
- 默认模型解析优先级：
  1. 已配置的 DeepSeek 官方 Key（`deepseek-official` / `deepseek` / `api.deepseek.com` → `deepseek-chat`）；
  2. 若尚未配 DeepSeek 官 Key，则优雅回退至 Soul 当前激活的已配置模型；
  3. 否则显示 `deepseek-official/deepseek-chat` 占位并明确标注未配置。
- 控制面板支持按环节独立配置 `judging`（事件触发判断）、`expanding`（对话展开协助）、`audit`（SM-C 规则审计）三组参数：
  - 模型选择（按厂商分组动态渲染）
  - 思考强度（`off` / `low` / `medium` / `high` / `max`）
  - `maxTokens`（支持数值或勾选「不限」即 `null`；默认 `judging=512`、`expanding=null`、`audit=null`；在 OpenAI 兼容协议下为 `null` 时彻底省略 `max_tokens` 请求字段，防止深度推理被截断）。

### 2. 默认交互出口 = 首次事件触发时在 Soul 自动新建真会话
- **源码**：`plugins/always-on-intent/lib/session-bridge.mjs`、`lib/orchestrator.mjs`
- 首次产生主动搭话或邀请（`OUT_AMBIENT` / `OUT_INVITE` / `forced_ambient_floor`）且当前无有效绑定会话时，自动调用 `store.create(cwd, null)` 新建一条持久化 Soul 真会话，并以真实 `assistant` 帧写入（`store.append(sessionId, 'assistant', { text, source: 'always-on-intent', ... })`），立即可在 Soul 原生对话窗中可见并续聊。
- 后续主动搭话复用同一绑定会话；`<runtime_tail>` 与 60s PostWatch 自动挂载在该绑定会话上（零 KV 缓存破坏）。
- 工作台支持随时「立即开启新会话（保留规则书与画像）」、「清空绑定（下次触发自动新建）」及「绑定已有会话 ID」。

### 3. 可随时维护的情绪引擎与状态机闭环（v2.5.0 新增）
- **源码**：`plugins/always-on-intent/lib/emotion-engine.mjs`、`lib/orchestrator.mjs`、`ui/panel.html`
- **全链路透明可维护**：
  1. **初始化倾向系数**：支持 5 档倾向预设（`balanced / lively / gentle / tsundere / calm`）+ 9 类情绪独立锁定覆盖（`0.30~2.00`）+ 采样上限与单情绪过热阻尼开关，只读尾部采样本机 `data/sessions/*/index.jsonl`（不整文件读入内存），输出透明 Before/After 校准报告。
  2. **最终情绪参数**：100% 兼容桌宠原生 `EmotionTuningProfile`（`emotion-profile.json`），全部 9 项灵敏度与 8 项门槛/张力/衰减参数实时可调且自动边界钳位，支持导入/导出 JSON 与桌宠互通。
  3. **逐规则情绪策略**：每条非静默规则的情绪池由 SM-C 12h 审计结合用户参数与分情绪反馈演化，支持用户在工作台手工编辑并加锁（`locked: true` 永不被审计覆盖）。
- **四道运行与审计护栏**：
  - 5 正交语用簇去重（单规则最多 3 项且严格跨簇，杜绝同义情绪扎堆）；
  - 双轴 `antiRepeatDecay`（同时对全局最近 2 次与单规则上次情绪降权，大幅抑制同场景复读）；
  - 紧急工程告警硬隔离（`sensor:gpu_vram_high` / `error_dialog` 等仅允许 `think / shock / neutral`，拦截 `curious` 及闲聊情绪）；
  - 提交 `commit_audit` 前剥离 `ruleEmotionPools`，确保 Rust/JS 确定性引擎严格 Schema 零破坏、向后完全兼容。

### 4. HPA v1.2 插件规范与 `v4main` 双宿主兼容
- **清单**：`plugins/always-on-intent/plugin.json`
  - 完整声明 `spc: "1.0"`、`ns: "standard"`、`isolation: "inline"`、`optional: ["service:llm", "service:store"]`、`capabilities: ["tool", "mcp", "route", "service", "timer"]`（全部使用单数标准名）。
  - 声明与实际注册 100% 一致，`verifyDeclarations` 0 警告，状态稳定进入 `active`（不降级）。
- **激活性能**：`activate()` 耗时 `< 50ms`（远低于 HPA 5s `PLUGIN_ACTIVATE_TIMEOUT`），情绪状态仅同步读 1 个轻量 JSON，重计算校准仅按需触发。
- **双路防冲突**：`dev` 分支 `core-entry.mjs` 会在同进程先后以 `PluginHost` 与 HPA 影子运行时激活一等原生插件；`index.mjs` 内置按 `pluginDataDir` 键控的单例运行池与引用计数，避免双进程争抢 `engine.lock` 或在仓库内写临时文件。
- **路由双形态**：同一 `httpHandler` 同时兼容 `PluginHost` 的 `(req, res, routeCtx)`（含 HTML 面板、SSE、回环校验与 `token.txt` 写鉴权）和 HPA `http.mjs` 的纯 DTO `(payload)` 模式。
- **工具摘要协议与去重**：全部 6 个 Agent 工具（含新增 `always_on_emotion_config`）均携带 Harness `digest` 元数据；只读 MCP 探针采用独立名 `always_on_intent_snapshot`，避免 HPA `legacyBridge` 报 `TOOL_ALREADY_EXISTS`。

### 5. 安全与容错硬底线
- **安全与隐私**：
  - 仅监听本机回环（非回环返回 `403`）；磁盘存在 `token.txt` 时全部写路由强制 `timingSafeEqual` 校验 `x-soul-token`，`/ui` 仿 `dejavu/lib/http.mjs` 仅在本机回环注入 `window.__SOUL_TOKEN`。
  - 零截屏、零键录、零敏感内容落盘；未受信窗口标题经随机 Nonce 隔离包装与正则脱敏；错误日志自动擦除 `sk-...` / `Bearer ...`。
- **显性报错、绝不静默降级**：
  - `JUDGING` 模型失败时不回退默认规则，调用 `abort_judging_error` 写入审计账本并在工作台弹红字告警（审计阶段将其隔离，绝不误判为规则不准）。
  - `AUDIT` 模型失败时不静默 `noop`、不推进窗口，释放租约并持久化 `lastAuditError` 供排查后重试。
- **开放外挂探针安全边界**：仅扫描用户放入 `data/sensors/` 的 `.mjs` / `.json`，每个文件均 `try/catch` 隔离且具备独立开关；模型永远不能私自新增或启停探针。

---

## 三、审包快速验证命令

### 1. 运行本插件全量自动化测试（零外网、无需先编译 Rust）
```bash
node test/always-on-intent.test.mjs
```

### 2. 回归验证 HPA 与现有插件宿主测试
```bash
node test/plugin-host.test.mjs
node test/hpa-contract.test.mjs
node test/hpa-gateway.test.mjs
node test/hpa-entrypoint.test.mjs
node test/hpa-http.test.mjs
node test/hpa-negotiate.test.mjs
```

### 3. （可选）编译并测试内置 Rust 确定性状态机引擎
```bash
cd plugins/always-on-intent/engine-rs
cargo test
# Windows 构建并安装到 plugins/always-on-intent/bin/always-on-engine.exe：
powershell -File .\build-engine.ps1
# macOS / Linux：
bash ./build-engine.sh
```
编译产物放入 `plugins/always-on-intent/bin/` 后（已被 `.gitignore` 忽略），重启 Core 即可在 `/api/p/always-on-intent/status` 的 `rust.backend` 看到从 `js_fallback` 自动切换为 `rust`。

---

## 四、目录结构速览

```text
plugins/always-on-intent/
├── plugin.json                  # HPA v1.2 + PluginHost 双规范清单
├── index.mjs                    # 插件入口（双宿主兼容、单例防重、鉴权、工具/MCP/路由/服务/定时器）
├── REVIEW-NOTES.md              # 本审包说明
├── lib/
│   ├── model-policy.mjs         # Soul 全量模型枚举、DeepSeek 官 Key 默认、分环节调用（含无上限 OpenAI 路径）
│   ├── session-bridge.mjs       # 首次触发自动在 Soul 新建真会话与轮换/绑定桥接
│   ├── orchestrator.mjs         # 状态机编排、无状态 JUDGING、EXPANDING、SM-C 审计与 <runtime_tail>
│   ├── emotion-engine.mjs       # v2.5 情绪引擎：历史语料校准、参数管理、5 簇护栏、双轴防复读与逐规则情绪池
│   ├── rust-client.mjs          # Rust 原生引擎管理 + 自动降级 JS 兼容引擎
│   ├── js-engine-fallback.mjs   # 零依赖纯 Node 协议兼容引擎（支持未编译环境与 CI）
│   ├── env-probe.mjs            # 跨平台环境探针 + data/sensors/ 开放外挂扫描与首次示例引导
│   ├── sensor-runner.mjs        # 外挂 .mjs 探针隔离运行器
│   ├── desktop-sensor.mjs       # 低功耗桌面窗口与节奏探针（默认暂停，零截屏零键录）
│   └── profile-sync.mjs         # Soul 既视感冷启动提取 + 可编辑可锁定用户画像存储
├── sensors-builtin/             # 首次启动自动复制到用户 data/sensors/ 的 3 个示例探针
│   ├── host_long_restart.mjs
│   ├── browser_long_stay.mjs
│   └── steam_store_browse.mjs
├── ui/
│   └── panel.html               # 可视化工作台（模型策略、真会话管理、3 路径冷启动、画像/规则/探针维护）
├── docs/                        # AI 冷启动手册、用户指南、模型手册、外挂探针契约
└── engine-rs/                   # 完整 Rust 状态机源码、单测与构建脚本（不含 target/ 与二进制）
```
