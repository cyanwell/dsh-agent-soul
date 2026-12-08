# AgentSoul v2.5.0 Release Notes

> 发布日期：2026-12-09 | 分支：`v4main` | 平台：Windows x64（原生 GPU 桌面端 `AgentSoulNative.exe` + 常驻 Rust 微内核 `agent-soul-kernel.exe` + 零依赖 Node 22 Core）

---

## 核心亮点

### 1. 原生 8 主题全量美学精修 & 「一镜到底」物理动效引擎
- **全仓硬编码漏色清零 & 全表面 WCAG 2.1 AA 门禁**：修复浅色宣纸/温室主题下日记阅读与核芯诊断低对比问题、清除跨主题色板串味、修复燕尾书签几何渲染与冷色阴影、清理设置页重复旧主题画廊；扩展 WCAG 门禁覆盖全部 8 主题 × `surface_0..=surface_4` × 10 项语义前景（**0 违规项**）。
- **`FontRole` 7 档与 `font_scale`（0.85x–1.35x）全链路贯通**：所有按钮、标签、胶囊、指令板与弹窗行高随字号自适应撑开，大字号零截断。
- **`MotionMode`（Full / Reduced / Off）全链路接入**：升级 `SpringPool` 6 档物理弹簧预设（`SNAPPY_TAB` / `MODAL_POP` / `DRAWER_SLIDE` / `HERO_MORPH` / `THEME_CROSSFADE` / `MICRO_HOVER`），替换全仓 56 处裸动效，实测 `MotionMode::Off` 下 **0 多余重绘**。
- **招牌体验 · 灵境 ↔ 对话右翼「真·一镜到底」Live2D 共享坐标镜头推移**：彻底干掉 160ms 全屏黑屏遮罩；切去对话页时，同一位活体角色从灵境中央丝滑缩放滑入对话右翼停靠位，全站 L2 模态采用 `ModalPop` 渐进景深，切换主题 240ms 全色板平滑插值。

### 2. 彻底退役「星系（Galaxy）」& 根治社区反馈 P0 Bug
- **只留灵境，无损迁移遥测**：将 Rust Kernel 索引行数、宿主管线接入数、联邦星网在线数与手动遥测刷新无缝迁入灵境 HUD，彻底移除旧星系代码路径。
- **根治便携版 Kernel 快照假死**：修复 `kernel-client.mjs` 构建期无后台轮询导致 `built=false, building=true, rows=0` 永久停滞的问题。
- **根治 ECHO 面板 3 行 `无读数` 与 `Capability` 全黑屏**：修复 `fillSoulStats` 自由变量 `ReferenceError` 静默吞错、接通 Rust kernel `rows` + `meta.sqlite` + `echo-graph.db`、双端截断与宽度锁死杜绝长工具列表撑爆居中弹窗，并顺手修复 Ops 假消息、`freshness` 时间戳与 `ledger` 配置回显。
- **提前合入 `dev` 高价值工程底座**：关闭窗口 `X` 托盘确认弹窗、跨语言 API 契约门禁、`CoreRecoveryTracker` 冷启动 1s 快探自愈、全局 `F5 / Ctrl+R` 刷新与托盘一键重启。

### 3. 无痛检测更新（`v4main` GitHub Release 权威源）
- Core Node 代理检测（零新增 Rust TLS 依赖，ETag 缓存 + 白名单域名防 SSRF + `SHA256SUMS.txt` 强制完整性校验）。
- **绝不强制升级**：启动后每进程仅温和弹窗提醒一次（支持「跳过此版本」），底栏右侧常驻版本胶囊与下载进度条。
- **双模式自由应用**：同时支持 **一键原地热替（便携版自动保留 `data/` 与密钥并重启 / 安装版拉起向导）** 与 **下载校验后打开目录手点确认**。

### 4. Harness 逐模型精细自定义 & 灵魂机制设置窗 & 对话区肺活量微条
- **逐模型自定义配置**：融合三协议轮内推理链透传（OpenAI / Anthropic / Gemini）与上下文窗口自动拉取/1M 默认/跨上游关思考兼容；支持填完 URL + Key 草稿直探模型元数据，逐模型自定义 **多模态图片识别开关（联动对话传图门禁）**、**上下文窗口（64K–1M 简写）**、**最大输出 Token**、**思考强度挡位预选与默认值**。
- **灵魂机制 · 换气与自治设置窗**：集中开放全部 27 项换气压缩阈值、三档水位线、过程复读熔断、退化守门、自主思考、ECHO 增量与 `aurabot.engine` 参数，支持大部分参数原地热生效。
- **对话区「肺活量」呼吸微条**：输入框紧上方 3.5px 呼吸水位微条实时反映当前会话上下文占比，点击「换气」一键优雅压缩。

### 5. 社区皮肤中心（顶层 `themes/` + `.soultheme` 打包 + 一键提交 PR + `.microrig` 校验台）
- 仓库顶层新增权威 `themes/` 目录，迁入原生 8 主题、`_template/` 与 `registry.json`（制定轻量视觉主题 `<= 2MB` 进 git、大型 `.microrig` 走 `externalAssets` 外链红线）。
- 桌面端皮肤中心动态拉取 `GET /api/themes` 解锁无限社区主题，内置 6 色可视化编辑 + WCAG 2.1 实时体检、`.soultheme` 一键打包与 SHA256 校验导入、一键生成 `v4main` 规范 PR 投稿包与 GitHub 链接，以及 `.microrig` 20 字节魔数/CRC32/隐私活体校验台。

### 6. AuraBot 纯 Rust 转写吸收 & 事件层 Soul 化原生工坊
- 新建独立零外网依赖纯 Rust 核心库 `native/agent-soul-aurabot/`（7,639 行，手写 RFC6455 WS 客户端、OneBot v11 双通道与断线补发、上游 `v1.3.2+` `leak-guard` 防泄露清洗、鱼头衔双冷却、群生图分权冷却与 `>1MB file:///` 管线、`rusqlite` 四表账本与 `axum` 路由）并挂载进常驻 Rust 微内核 `agent-soul-kernel`（桌面端关闭/最小化时 QQ 通道不断线）。
- 桌面端 **事件层** 落地 6 组 16 视图 Soul 原生 **「AuraBot 原生工坊」**（全 8 主题配色与弹簧动效、内置离线模拟聊天台），彻底消灭跳往外部浏览器的旧控制台入口。

---

## 附件清单（均附 `SHA256SUMS-2.5.0.txt`）

- `AgentSoul-Setup-2.5.0.exe`：Windows 图形安装向导（升级/卸载均完整保留 `config.json`、DPAPI 凭据与 `data/`）
- `AgentSoul-2.5.0-portable.zip`：解压即用绿色便携包（含新版 `AgentSoulNative.exe` + `bin/agent-soul-kernel.exe` + `themes/` + 内嵌 Node 运行时与星语猫娘 `.microrig` v4）
- `AgentSoul-2.5.0-htmlpatch.zip`：轻量 Web 前端补丁包
- `SHA256SUMS-2.5.0.txt`：全量 SHA-256 校验清单
