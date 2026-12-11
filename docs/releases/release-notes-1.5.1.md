# AgentSoul 1.5.1

> 发布日期：2026-12-03  
> 分支：`v4main`  
> 亮点：**原生 Rust GPU 桌面端旗舰 UI 全量重制 · Soul 内置完全体 Harness（解除 12 步硬限 + 全量 75+ 灵魂与插件工具桥接） · 1.5.0 外部核验全项清零**

---

## 一、原生 Rust GPU 桌面端旗舰 UI 重构（`AgentSoulNative.exe`）

- **零豆腐块纯矢量设计系统（`ui_kit.rs` + `theme.rs`）**：
  - 打造「墨曜极光 Obsidian Aurora v2」高定深空暗玻璃体系与 19 种纯矢量抗锯齿图标，彻底消除 Windows `msyh.ttc` 下的所有 `□` 缺字块及白底/刺眼纯色默认控件；新增源码级零豆腐块门禁与深色控件亮度断言单测。
- **3D 透视星系 & 六层一镜到底（`galaxy.rs` + `main.rs`）**：
  - 重制 26 层指数衰减体积辉光星核、双层反向星盘刻线、60° 黄金相位 3D 倾斜透视 Z-Depth 分层星轨、10 节彗尾光点、4 轮防重叠玻璃标签与 140 颗三层视差星尘；
  - 底部双舞台共享 Soul 六层快捷胶囊 Dock（`0 核球总览 · Ⅰ ECHO · Ⅱ VITAL · Ⅲ 能力 · Ⅳ 档案 · Ⅴ 运维 · Ⅵ 事件`，支持键盘 `0–6` / `Esc` / `Tab`），聚焦任意层时镜头一镜到底丝滑推拉、右侧滑出半透明毛玻璃层详情抽屉（含环形健康仪表与实时延迟火花折线）。
- **Live2D 二级物理编舞舞台（`live2d.rs`）**：
  - 7 节点二级耦合阻尼弹簧物理 + 36×3 共享顶点单 draw-call GPU Mesh 解剖学柔变形 + 300ms 光学交叉淡入淡出 + 20 层体积极光背光与 3D 月辉法阵 + 5 套多阶段连贯编舞序列与蓝紫双螺旋晶蝶阵。
- **五大业务工作台高定重构并全面接入 v1.5.0 真实接口（`panels.rs` / `models.rs` / `api.rs`）**：
  - **体征与宿主台**：三联环形仪表 + 实时延迟波形 + 5 平台宿主严格三态矩阵。
  - **ECHO · 《墨》SQLite · HMM 记忆中枢**：四路真检索引擎与一手原文抽屉、SQLite `mo_ledger` 分类流/受控写入/双向门牌溯源、HMM 图脉冲 Top-1 主推卡与可视化推理溯源链时间轴（同步喂给首页星系 HUD 与底部 HMM 胶囊）。
  - **微内核插件工坊 / Harness 双核自愈 / 联邦星图**：原生 GPU 矢量双核拓扑星轨画布与跨平台联邦星际节点连线画布。

---

## 二、内置完全体 Harness（双核实战能力全面解放）

- **彻底解除 12 步硬限（`src/agent/loop.mjs`）**：
  - 默认 `maxSteps` 从 `12` 升级至 **`120`**，支持 `config.harness.maxSteps` / 请求级自定义（如 `300`）与 **`0` 无限续航模式**（带 500 步防失控兜底）；
  - 新增智能重复死循环守卫（连续同参无进展先温和提醒换策略、持续重复再安全熔断，绝不误杀正常多步工程任务）、近限 3 步温柔提示、结构化 `step_limit` 一键续跑回执、只读工具批并发执行、以及全流程 `AbortSignal` 中止与实时 `Steer` 纠偏注入。
- **AgentSoul v4 全能力桥接（`src/harness/soul-tools-bridge.mjs`）**：
  - 单一真相源直连全部 42 个 `soul_*` / `qq_*` MCP 工具（ECHO 词/图/语义/窗口检索、SQLite《墨》读写溯源、HMM 脉冲、人格/自我/换气/跨平台联邦）、4 个多会话编排工具（`harness_spawn_subtask` / `list_subtasks` / `steer` / `abort`）以及热重载插件动态工具（工具面从 29 跃升至 75+），100% 复用 `write-manifest.mjs` 与只读/人签安全闸门。
- **`POST /api/turn` 与 `/chat` 完全体交互**：
  - `POST /api/turn` 全面经由 `harnessRuntime.runTurn()` 驱动；对话页新增 `120 步 / 300 步 / ∞ 无限` 切换胶囊、流式实时步数胶囊、运行中 `⚡ 插话` 与 `⏹ 停止`、以及 `▶ 继续执行 (+80 步)` / `(∞)` 一键无缝续跑。

---

## 三、1.5.0 外部核验全项清零

- **P0 修复**：全仓 10 处 `clampInt` 统一拦截 `null`/`undefined`/空串与非正数，彻底根治不传 `limit` 时默认只返回 1 条结果与 `context` 静默归零的问题，并补齐硬单测。
- **跨平台测试与字节保真**：新增 `.gitattributes` 锁定 `tools/fixtures/** -text` 保护 CRLF 字节保真；修复 Linux 容器下 `direct-main-preflight-selftest` 与 `echo-index-source-snapshot-import-selftest` 的跨平台路径解析。
- **工程体验补齐**：`package.json` 补充 `test` / `test:selftests` / `build:kernel` / `build:desktop` 脚本；`config.release.json` 补齐 `echoLive` 与 `ledger` 默认配置模板段；首装种子失败输出脱敏告警不再静默吞错。

---

## 四、下载与校验说明

- `AgentSoul-1.5.1-portable.zip`：完整便携包（含 `AgentSoulNative.exe`、`AgentSoul.exe`、Rust 内核 `v0.4.0`、向量模型、插件与全部 UI/Live2D 资产，POSIX `/` 条目 0 反斜杠）
- `AgentSoul-Setup-1.5.1.exe`：图形/静默安装器（支持事务式升级与自动回滚）
- `AgentSoul-1.5.1-htmlpatch.zip`：界面轻量补丁
- `SHA256SUMS.txt` / `SHA256SUMS-1.5.1.txt`：SHA-256 校验清单（未配置 Authenticode 代码签名证书，清单内已如实标注）
