# AgentSoul v4.2.0-preview.1 预览版发布说明（代号「棱镜 · Prism」）

> **发行轨**：`v4main` 预览轨（GitHub Prerelease）。日常稳定使用请继续选用 `ASstable` 稳定轨（`v4.1.2`）。
> **架构蓝图与 v5 愿景**：[`docs/v42/v4.2.0-preview-architecture-blueprint.md`](../v42/v4.2.0-preview-architecture-blueprint.md) · [`docs/v5/v5-vision-and-v42-roadmap.md`](../v5/v5-vision-and-v42-roadmap.md)

## 核心升级亮点

### 1. 共创对齐与移动端远程灵魂底座
- **移动端 0.4.0 全量对齐（`mobile/`）**：对齐 FFI 18、Android / iOS SwiftUI / 鸿蒙 NEXT 客户端、MEMSYNC 记忆同步协议与 ACP 远程灵魂客户端。
- **PC 端通用 `/api/acp/ws` ACP v1 服务端（`src/acp-server/`）**：完整接通配对 Bearer 鉴权（禁止 query 传 token）、会话流、requestId 幂等、`afterSeq` 增量回放、断线重连换新 ID 重发审批与 PC 抢答自动撤回手机卡片（`test/acp-server-ws.test.mjs` 4/4 PASS）。
- **独立实时语音插件（`plugins/live-voice/`）**：零冲突引入 VAD ASR + 分句 TTS 播报插件。

### 2. 社区 PR & Issue 洁净清零
- **PR #63 加固落地**：AuraBot 人格列表容错解析 `tags/chars: null`、`body` 与 `content` 共存及 `body: null/""` 安全回退，并修复 `Value::Null` 短路 `.or_else()` 缺陷。
- **PR #64 干净重写（`build/Setup.cs`）**：修复原分支提前 `Dispose()` 导致的 5 秒退出确认失效问题，将释放移至确认循环之后的统一 `finally`，新增原生 `/RESTART` 自动重拉主程序（零 PowerShell 拼接），实测 `csc /langversion:5` 编译 0 错。
- **Issue #60 根治（`tools/mount-preflight.mjs`）**：永远使用 `fs.mkdtempSync` 独占临时空库与 `SOUL_STDIO_MODE=standalone`，绝不误删已有 `preflight-1`，校验 JSON-RPC `m.error` / `isError` 并严格返非零退出码（3/3 回归单测 PASS）。
- **Issue #40 行为监督升级（`src/harness/watchdog.mjs`）**：吸收 4-gram `error_loop` 模糊归并、`redundant_testing` 三模式（正常 TDD 零误报）、命令/脚本语义归一化、`activeWriteStepBonus` 写宽限与渐进式冷却轻推。

### 3. ECHO v4.2 记忆内核双破局与数学反例清零
- **双语双时态与跨会话多跳**：新建 `src/db/echo-temporal.mjs` 解析中英绝对/相对时间与排序意图并施加双时态加权；扩展英文/双语多跳聚合触发词与会话多样性配额，直击 `LongMemEval_S multi-session / temporal` 丢分黑洞。
- **CRAG 软分层 + 单峰安全快轨**：为有领域词/实体/时间支撑的多路共现证据提供软豁免（消除极速模式大规模误弃权），并压缩无冲突单峰查询精排延迟。
- **3 处数学反例清零**：`echo-signed-rerank.mjs` 对无环废止边实施 Kahn 拓扑线性扩张投影（根治弱新证被旧证反超）并收紧来源限定身份谓词（杜绝跨源负边误伤）；`budget-arbiter.mjs` 全分支强制钳制 `MAX_PAGE_IN_CAP`。
- **实测成绩**：Golden 80 Recall@5 **`98.4%`**、负例拒答 **`16/16`（`100.0%`）**、P95 延迟 **`135.2 ms`**。

### 4. 点亮 Wave 6 Harness v4 真实后端 & 桌面端白盒驾驶舱
- **真实 SQLite WAL 持久化装配**：`/api/coding/*` 接入持久化 `RunStore`、Worktrees、ReviewEngine、ProjectHooks 与 Ownership，彻底告别内存假壳与 12ms 假回执，并修复未监听即关闭时的 `runs.sqlite` 句柄同步释放。
- **六槽 + dSB + Watchdog 实时遥测**：`/api/huanqi/panel` 与 `/api/sessions/:id/vitals` 增量透出 `sixSlots`、`prefixCacheBoundary`、`dsbDecisionSummary`、`watchdog`。
- **桌面端第一性白盒可视化（沿用 Tide R2 液璃布局）**：
  - ECHO 检索结果新增可展开「白盒归因」抽屉与 CRAG 裁决条；
  - 观测台新增 **Isotropy 软白化健康卡** 与 **GeneVault 离线进化事务仓（版本历史 + 一键回滚）**；
  - 右翼检查器新增 **「工程 / Runs」驾驶舱 Tab**（TaskRun 步骤时间轴 + Worktree + ReviewEngine findings 点击直跳双栏 Diff + Hooks 真实测试）与中文 **六槽/dSB/Watchdog 实时透视条**。

## 验证与门禁摘要
- Node 全量回归：197 文件门禁核心全绿（含新增 `acp-server-ws` 4/4、`mount-preflight` 3/3、`v42-echo-math-and-temporal` 6/6、`v42-harness-watchdog-vctx` 7/7）
- Rust 全量回归：`agent-soul-desktop` **396/396 PASS**（含 `self_check` 红线与双主题无头冒烟），`agent-soul-aurabot` & `agent-soul-kernel` 全绿
- 隐私与构建门禁：独立 QA 守门 2 项阻断全数清零，隐私扫描 0 命中，Release 二进制 `pathHits = 0`，未打包任何受限商用字体
