# AgentSoul 2.2.0

`2.2.0` 是 **AgentSoul v4 旗舰视觉重塑、Antigravity 级交互超级拼装、原生团队/认知一等内核融合与 SoulRig v4 活体进化版**。

特别致谢社区贡献者（完整保留 Git 贡献者记录）：
- **`@aethna`（PR #45，Git 合并采纳）**：原生图片对话、自定义供应商模型探测、会话归档箱与配置热重载基线，经完整安全加固后全面融入 `v2.1` / `v2.2` 主线；
- **`@OwlDreamer`（PR #44，架构升维原生合流）**：`soul-swarm`、`agent-committee` 与 `dejavu` 既视感 3.0 经重构升格为一等原生 **智能体团队内核 (`src/team/`)** 与 **认知哨兵内核 (`src/cognitive/`)**；
- **`@moanlixin`（PR #39）**：`<runtime_tail>` 前缀缓存包尾、Notify 播报、Powertools 遥测与 Onyx 光球深度融入四主题视觉体系。

---

## 核心升级

### 1. 一母多相 · 旗舰级原生 Rust GPU 设计系统（`AgentSoulNative.exe v2.2.0`）
经独立 UI 设计专家团多轮盲审重构，综合评审由 `58.0` 跃升至 **`93.2 / 100 · PASS`**（并完成终轮 4 项细节扫尾）：
- **四套统一世界观主题（`ThemePalette` 统一驱动 + WCAG 2.1 自动对比度门禁 `>= 4.5:1` / 主文 `>= 7.0:1`）**：
  - **星穹液态玻璃 (`AstralLiquidGlass`)**：默认深色，2K 深空书房质感底图 + OpenGL 3.3 液态玻璃着色器与高光折射边缘；
  - **月白青釉画报 (`NeoCeladonEditorial`)**：浅色阅读，宣纸纤维微质感 + 墨色字阶 + 6 顶点水平渐变面纱（彻底消除浅色底白字缺陷）；
  - **极客墨石 (`KineticMonolith`)**：极简高频工程模式，板岩哑光纹理 + 紧凑等宽排版；
  - **深海鲸鸣 (`DeepSeekWhale`)**：蓝鲸深海主题，全网通用开源默认「大肥鱼 (DeepSeek Whale)」视觉系统。
- **公私双轨 AI 视觉资产体系（`V22AssetLocator` + 128 MiB GPU LRU）**：
  - 开源发布包默认内置全套 **大肥鱼 (`DeepSeek Whale`)** 公开资产（4 套 2K 主题背景、4 套无缝微质感纹理、昼/夜 Welcome Hero、16 枚功能徽章 Sprite Atlas 与新版应用图标）；
  - 支持通过本地配置目录与 `skin-assets-manifest.json` 零侵入热加载私有定制皮肤资产，源码与发布包零硬编码私有路径。
- **字体、动效与设计系统硬门禁**：
  - 完整加载真实粗体/衬线/等宽中英字体族与 6 档 `type_scale`（零 `.strong()` 假粗体、零 `<11px` 极小字、零原生 egui 裸控件与硬编码色值，由 CI 静态测试门禁永久锁死）；
  - `SpringPool` 二阶弹簧物理动效，静止零 CPU 唤醒。

### 2. Antigravity 级交互超级拼装（弹性三栏工作台）
将 8,372 行单体对话面板拆解为 7 模块 `src/workspace/`：
- **弹性三栏工作台 + 统一可折叠 5 标签右侧检视器（`Ctrl+\`）**：
  - **Artifact 交付物评审流**：实时展示结构化产出文档，支持行内批注与一键 **`Proceed` 批准回注会话**；
  - **Diff 变更视图**：红绿差异行号高亮与按文件折叠；
  - **Media 媒体画廊**：图片/产物预览与 **A/B 卷帘拖拽对比**；
  - **Live Focus & Steps**：跟随后端 `focus_update` / `steps_update` SSE 事件实时呈现当前聚焦目标与步骤清单；
  - **Tool Output 完整按需展开**：主聊天气泡默认保持简洁 800 字预览与耗时 `durationMs`，点击即按需从后端 LRU/帧回退拉取完整脱敏输出（`GET /api/sessions/:id/tool-outputs/:callId`）。
- **超级指令台（`Ctrl+K`）与斜杠/提及输入器（`/` `@`）**：支持全键盘跳转、命令执行与 **悬停实时预览四套主题**。
- **顶栏信息架构与事件中心内置 Aurabot 控制面板**：
  - 顶栏保留 7 大清晰主工作区（`对话 / 灵境 / 团队 / 认知 / 记忆 / 事件 / 设置`），不再隐藏「事件」入口且在 1366/1440px 屏幕下零截断；
  - 事件中心首屏正式纳入完整 **内置 Aurabot Native 原生控制面板**（直连 `/aurabot/api/*`：总开关与试运行热切换、心情/表情库/语音/活跃会话实时指标、SnowLuma 网关启停、人格热切换、已加载扩展模块管理与热重载、实时运行日志流、自测发送与一键打开完整 `/aurabot` 网页控制台），并与 QQ / OneBot 4 步打通轨道、唤醒台账、提问拍板与事件总线 5 子页协同展示。

### 3. 一等原生内核大融合：Team（Swarm × Committee）与 Cognitive（DejaVu × HMM）
- **原生智能体团队内核（`src/team/` → `/api/team/*` + 原生 `Team` 面板）**：
  - 将 `soul-swarm` 与 `agent-committee` 统一整合为一等原生内置能力（启动免手动安装自动激活、用户目录同名 ID 零冲突避让）；
  - 提供统一团队总览、实例详情、单发/群发 `steer`、单人/整群 `kill` 审计与实时 SSE 流，同时保留 `/api/p/*` 向后兼容路由；
  - 全链路严格执行委员会 `sealed` 密封防泄露保护（阻断未解密内容、敏感 `tailFrames` 与 `actorToken` 外泄）。
- **原生认知哨兵内核（`src/cognitive/` → `/api/cognitive/*` + 原生 `Cognitive` 面板）**：
  - 将 `dejavu` 既视感 3.0 与 `ECHO-HMM` 图记忆脉冲融合为统一认知引擎，支持 `vector + hmm` 状态加权融合召回、时间线观测与用户采纳/忽略反馈闭环；
  - 全面强化非回环 `403`、只读闸 `403 SOUL_READONLY`、SSE 并发限流 `429` 与安全退出清理。
- **后端核心增强**：新增 `src/web/artifacts-http.mjs` 交付物账本 HTTP API（旧 SQLite 库自动 `ALTER TABLE` 无损迁移）、`POST /api/system/restart-core` 安全重启契约、规范化 `context_compacted` SSE 事件，以及 64KB 分块文件哈希与复合敏感键/JWT 深度脱敏。

### 4. SoulRig v4 商业级活体引擎 & 情感视听导演（`AffectiveDirector`）
- **同步升级纯 Rust `studio-rig v4` 渲染与骨骼引擎**：
  - 完整接入 2D 余切调和权重 + 2D 对偶复数蒙皮（Dual-Complex Skinning）、2 骨解析 Soft-IK + FABRIK、二阶惯性物理 (`SecondOrderDynamics`)、非对称 40/60 呼吸噪声、80ms 手势交叉淡变与 5 层实时动作混合器；
  - 4x MSAA + `GL_LINEAR_MIPMAP_LINEAR` + 5-tap Alpha Coverage 抗锯齿、四主题自适应环境光 (`AmbientLightConfig`) 与底部柔化淡出；
  - 支持 **全 13 套 3D 编舞动作**（新增双手比心、指点解说、自然舒展）与 **6 套互斥手势槽位**（自然 / 挥手 / 比心 / 握拳 / 指点 / 托腮），100% 向下兼容 v3 31 层 `.soulrig` 模型；
  - 独立透明悬浮桌宠（`Ctrl+Shift+C`）升级多行轻语气泡与快捷输入条。
- **情感视听导演（`src/affective.rs`）**：根据对话流式思考、工具调用、交付成功、告警与待机 6 种心流态，统一联动活体神态动作、极光氛围与语音状态。

---

## 验证基线（实测全绿）
- Node v2.2 核心 / 原生 Team & Cognitive / PR #45 安全加固 / 载荷策略 / 版本一致性专项回归：**30 / 30 PASS**；
- `meta-store-selftest.mjs`：**66 / 66 PASS**；
- Rust 原生桌面端 `cargo test --offline`：**222 / 222 PASS（0 failed, 0 warnings）**；`AgentSoulNative.exe --self-check`：**11 / 11 PASS**；
- 自家二进制本机路径泄露扫描 `findUserPathsInBinary`：**0 hits**；
- 隐私与凭据守卫 `.githooks/privacy-guard.mjs --check-repo`：**0 violations**；
- 发布打包自检 `node tools/make-dist.mjs`：POSIX `/` ZIP 中央目录 **0 条反斜杠**、全量白名单与公开 `assets/v22/` 完整入包。
