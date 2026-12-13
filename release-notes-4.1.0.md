# AgentSoul v4.1.0

**日期：2026-12-14**

AgentSoul v4.1.0 汇总 Wave 1A–1D 与 Wave 2A–2B 的稳定修复、发布门禁和开发者生态桌面装配。本版本把历史指标、基准来源与稳定发行流程统一到可复现的检查口径。

## 稳定性修复与四项 PR 合入

- 修复 AuraBot 出站租约拒绝时 Core 错误码和响应内容丢失的问题，并为租约所有权不一致提供有界诊断与恢复路径。
- 修复超大上下文预算与固定帧读取上限脱节的问题，按检查点和必要历史读取会话帧。
- 恢复 Web 对话中的图片粘贴、拖放和文件选择交互。
- 修复 ECHO OOV 拒答与既有召回基线的兼容问题，并保持普通 OOV 负例应拒答的约束。
- 恢复旧插件的默认 effect 契约兼容，避免缺省字段破坏已有插件。
- 修正 Golden 80 历史结果的说明口径。改动按稳定性、图片交互、基准兼容和发布门禁四项 PR 合入。

## 发布工程与基准

- `tools/build-synthetic-index.mjs` 从受版本控制的 fixture 生成 RSI 合成索引，运行时不依赖测试目录中的原始语料。
- 全量测试门禁逐文件记录通过、失败、超时和环境限制状态，另有 CI 工作流和三轨发行工具。
- AgentSoul 统一记忆基准 v3.0 是权威比较标准。报告需区分真实模型测量、缓存回放和合成演练，并遵守各自证据边界。
- 稳定发行轨确立为 `dev → v4main → ASstable`。晋级 ASstable 需要全量必跑检查通过、发布包审计与本机生产验收。

## 开发者账户、调试工作台与插件生态

- Rust 设置页新增开发者账户和最高级调试入口，并通过 Core loopback API 使用现有设备码账户代理。
- 开发者工作台提供调试状态、受权限控制的只读探针、脱敏诊断包预览、`gh` 使用指引、开发动态和共创交流区。
- 插件社区商店展示目录与审核信息。Core 在执行 PluginHost 受控动作前复核插件 ID、Manifest、能力和审计记录，并要求明确确认。
- 离线状态使用带 `mock` 标记的本地交流内容和不可安装示例。所有写操作仍受 `X-Soul-Token`、本机 loopback、`SOUL_READONLY`、账户授权、隐私扫描和插件能力契约约束。
- 本版本装配的是本地 Core 代理、桌面 UI 与离线降级。官网侧账户服务、云端交流服务和不可变插件发布索引需以部署环境实际配置为准。

## 前端设计包吸收

- 汇总 Tide、JOUSKA 与 Visual Design Playbook 的主题交接、跨端 Token、状态动效、视觉验收和回滚方法，作为现有主题系统的吸收与审计记录。
- 字体和图片资产仍按各自授权边界处理。未授权字体不随源码、主题包或发行二进制分发。

## 桌面端与 Core

- Rust 桌面设置页接入开发者工作台与插件商店，异步请求沿用 `ApiHub`，凭据仍经 Core 管理。
- Node Core 提供 `/api/dev/*` 与 `/api/plugins/*` 本地路由，并复用原有开发者账号路由。开发者账户路径与开发者 Hub 路径彼此独立。

## 验收命令

```powershell
node tools/build-synthetic-index.mjs
node tools/release/test-gate.mjs
node tools/audit-themes.mjs --profile community --all
node .githooks/privacy-guard.mjs --check-repo
node benchmarks/v3/validate-benchmark-v3.mjs
```
