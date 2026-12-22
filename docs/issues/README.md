# AgentSoul 问题跟踪与复现证据索引 (`docs/issues/`)

> 本目录用于沉淀跨组已实测复现的真实缺陷证据、精确源码位置与修复状态，供总装组与各分线协作对齐，防止重复排查与重复修复。
>
> 维护组：第 4 组（Harness 主研发 & QA 自动化回归门禁）  
> 核验基线：`AgentSoul 2.4.0` 正式发布包 + `origin/v4main@30f222a`（含 `release(2.4.1) dfe575e`） + `origin/dev@a8e79fa`

## 总览

| Issue 编号 | 优先级 | 核验基线状态 | 归属方向 | 当前状态 | 摘要 |
| --- | --- | --- | --- | --- | --- |
| [ISSUE-20261208-01](./ISSUE-20261208-01-team-instances-serde-mismatch.md) | P1 | `2.4.0` / `v4main@30f222a` 仍未修 | 总装组（`src/team/` & `models.rs`） | 待总装组修复 | `/api/team/instances` 在 `workers[]` 非空时触发 Rust `TeamWorkerInfo.tier` 类型冲突与 `name`/`id` 别名重复报错 |
| [ISSUE-20261208-02](./ISSUE-20261208-02-dejavu-host-hooks-missing-token.md) | P1 | `2.4.0` / `v4main@30f222a` 仍未修 | 总装组 / 插件维护（`plugins/dejavu/hosts/`） | 待修复 | DejaVu 3.0 宿主 Hook 未携带 `x-soul-token`，在 `2.4.x` 本地鉴权下静默 `401` |
| [ISSUE-20261208-03](./ISSUE-20261208-03-dual-shell-jobobject-kills-core.md) | P2 | `2.4.0` 实机复现 | 总装组 / 桌面生命周期 | 待评估加固 | 双壳混启时关闭宿主壳通过 JobObject 联杀共享 Core `:7310`，导致另一壳孤立报 `os error 10061` |
| [ISSUE-20261208-04](./ISSUE-20261208-04-core-coldstart-refresh-and-tray-restart.md) | P1 | `dev@a8e79fa` & `v4main@30f222a` 均存在 | 第 4 组（桌面体验与恢复） | **已在 `dev` 修复** | Core 冷启动 `10061` 错误态残留不自愈、缺全局刷新入口及快捷键、托盘右键缺「重启」且退出/唤回与关闭弹框冲突 |

## 说明：为什么暂未在 `dev` 直接修改 `src/team/`

截至 `2026-12-08`，`origin/dev`（`a8e79fa`）仍基于 `2.1.0` 基线（尚未由总装组回灌 `2.4.0` / `2.4.1` 的 `src/team/`、`workspace/` 与 `panels/team_panel.rs`）。
依据《团队协作宪章》第 6 节：
1. `2.4.1 -> dev` 的基线回灌由总装组统一执行，第 4 组不越权反向合并 `v4main`。
2. 第 4 组已在 `dev` 交付跨语言 API 契约自动化测试门禁（`tools/verify-api-contract.mjs` + `test/cross-lang-api-contract.test.mjs` + Rust `api_contract_gate`），并在门禁中内置对 `/api/team/instances` 的自动纳管钩子：一旦 `2.4.1` 回灌至 `dev`，门禁将自动把 `src/team/` 纳入非空样本反序列化校验。
