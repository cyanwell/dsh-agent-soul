# AgentSoul v4.3.0 Release Notes

> 发行轨道：`ASstable` 稳定轨 / `v4main` 主线同步发布  
> 发布日期：2026-12-17  
> 移动端配套：`AgentSoul-Mobile-4.3.0-universal.apk`（`dev.agentsoul.mobile` `v4.3.0`）

## 亮点总览

`AgentSoul v4.3.0` 正式将 v4.2.x 预览轨以来的全部核心能力收口晋升至稳定版：涵盖 **Computer Use 全会话权限打通与多跳安全域零逃逸加固**、**AuraBot / 灵犀防断电自愈**、**17 系统国内外主流记忆插件论文级同尺实测**、**ECHO v4.3 纯数理统一内核与单一代际预算账户**、**终末纪元 Endfield 工业战术美学 144Hz 零空转桌面端**，以及 **Android 手机端正式 APK 与联邦记忆同步（FFI 19）**。

### 1. Computer Use 全会话权限打通与多跳安全域零逃逸加固
- **权威安全域解析与多跳单调继承**：`src/agent/loop.mjs`、`src/harness/session-runtime.mjs`、`src/harness/soul-tools-bridge.mjs` 与 `src/tools/delegate.mjs` 统一贯彻权威 `resolveTurnSecurityContext`，放通本机受信任 Soul 会话（桌面 `s_*`、Web 回环、ACP 本地、本机子任务），并确保 QQ / OneBot / AuraBot / 社交 / 外部 IM（含 Telegram / Discord / Webhook / WeChat / DingTalk / Federation）与只读会话在 **1 跳 `delegate`、2 跳及任意 N 跳 `harness_spawn_subtask`、以及 PTC 脚本**中均严格单调继承 `social_isolated`，物理屏蔽全部 7 个 `soul_cua_*` 工具，零绕过、零降权。
- **窗口授权防死锁与敏感窗硬拦**：`core-entry.mjs` 解除标准权限普通窗口无人审批 10 分钟死锁，支付/密码/注册表/提权/未知权限窗口保持 100% `CUA_SENSITIVE_TARGET_DENIED` 硬拦。
- **AuraBot / 灵犀防断电自愈与原子写加固**：`src/presence/config.mjs` `atomicWriteFile` 增加 `fs.fsyncSync(fd)` 落盘保障及 `renameSync` 失败孤儿 `.tmp` 清理；`src/presence/lease.mjs` 对 NTFS 断电产生的全 `0x00` 易失租约文件自动隔离自愈，对非全零篡改严格保持 `503 LEASE_STORE_CORRUPT` fail-closed。

### 2. 17 系统国内外主流记忆插件论文级同尺实测
- 完整拉取并真实跑通 11 款国内外开源记忆插件（`dsh-local-memory v2.0.0`、`dsh-memory` 灵枢 `v0.12.1`、`memory-eternal v0.61.25`、`mneme v0.18.1`、`dsh-meow-memory v0.35.0`、`StrataGate-AgentMemory v0.4.19`、`dsh-mnemon v0.5.70`、`memory-lancedb-pro v1.1.0-beta.11`、`ReMe v0.4.3`、`memsearch v0.4.30`、`SimpleMem`）+ 5 基线 + `ECHO v4.3`（共享 `BAAI/bge-small-zh-v1.5` 512d + `deepseek-v4.1-flash` `thinking=off`），完成 2,040 次统一底模主答 + 489 次盲审。
- 归档学术论文报告 `docs/v4/echo-v43-academic-benchmark-paper.md` 与三张出版级图表（`benchmarks/v4/cn-ecosystem/charts/`），`ECHO v4.3` 六维综合指数 `67.91%` 断层居首，领先第二名 `+20.45 pp`。

### 3. ECHO v4.3 纯数理统一内核、正确性三洞闭环与单一代际预算账户
- **正确性三洞精确闭环**：`src/db/echo-signed-rerank.mjs` 落地统一 fail-closed 来源身份谓词（`normalizeScope` / `sameSupersessionScope` / `resolveScopedAlias`）与默认主线 Tarjan SCC + Kahn 严格拓扑线性化；`src/db/echo-temporal.mjs` 落地 `(v, τ, g)` 四时间双时态切片与三态解析。
- **单一代际预算账户与 4 步 Round-Trip**：贯通单轮不可变 `generationId`、`toolsTokens` 与协议封装计费、序列化复算与 `INFEASIBLE_HARD_BUDGET` 费用证书、延迟提交 `activePtrs` 及 `verifyPtrEpochBinding` 回页验签，同时锁死 v3 换气常青退路契约。
- **纯数理内核与极限模块**：落地独立纯函数关系算子（`src/db/echo-relational-operator.mjs`）、明鉴在线增量 $O(nK)$ 历史回连（`historical_bridge`）、CRAG 四态分离与 dSB 原子组同态，以及 `echo-residual-hop.mjs`、`echo-structural-anchors.mjs`、`echo-offline-rsi.mjs` 与六臂预注册消融框架。
- **Unified Benchmark v4.0**：完整落地 3,000 题国际六赛道评测体系与整篇 arXiv 论文无文件重拼（T6 5 维综合 `98.06%`，T4 Golden 80 `MRR@10 98.44%`）。

### 4. 终末纪元 Endfield 工业战术桌面端、Headless `echo-mcp` 与 Android 正式 APK
- **Rust 原生 GPU 桌面端**：新增第 13 旗舰主题 `ThemeId::EndfieldIndustrial`（`16 终末`）、第 8 通用表面工艺 `SurfaceStyleOverride::TacticalHud`、`StageWidgetStyle::EndfieldTelemetry` 与闭式弹簧微动效，严格收敛回落 **0Hz 静止守恒**。
- **独立 Headless `echo-mcp`**：零第三方依赖 `bin/echo-mcp.mjs` + `src/mcp/echo-standalone-server.mjs`，支持双帧 JSON-RPC 2.0、6 大工具与 `--read-only` 模式。
- **Android 手机版正式 APK（FFI 19）**：`AgentSoul-Mobile-4.3.0-universal.apk`（`arm64-v8a` + `x86_64`、16KB 页对齐 `0x4000`），支持在线联邦召回电脑主库、WorkManager 30 分钟后台静默上行、离线独立运行与三元组 CSRF 同源保护。

## 质量验证
- **安全与权限回归**：覆盖 Computer Use 全会话权限、1 跳 `delegate` 与 2 跳/N 跳 `harness_spawn_subtask` 隔离继承、混合字段 PTC 防短路、AuraBot 接管与灵犀 Presence 核心/UI 全部测试套件。
- **隐私与洁净度门禁**：`privacy-guard.mjs` 扫描 `src/`、`benchmarks/v4/cn-ecosystem/`、`docs/v4/` 全部 0 违例。
- **版本一致性**：`package.json`、`README.md`、`CHANGELOG.md` 与 `docs/releases/release-notes-4.3.0.md` 严格对齐 `4.3.0`。
