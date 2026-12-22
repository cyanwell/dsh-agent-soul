# ISSUE-20261208-03：双壳混启时关闭宿主壳通过 JobObject 联杀共享 Core `:7310`

- **严重程度**：P2（多壳混用时造成另一活跃客户端瞬时断连 `os error 10061`）
- **影响版本**：`AgentSoul 2.4.0`（及早期包含 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` 的版本）
- **归属**：总装组 / 桌面生命周期管理
- **当前状态**：`Open`（建议在壳退出策略中评估加固）

## 1. 现象

用户先后启动两个使用同一本机 Core `:7310` 的壳程序（例如先打开旧版 `AgentSoul.exe`，再打开 `AgentSoulNative.exe`）：
1. 第一个启动的壳发现 `:7310` 空闲，拉起 Core 并将其绑定到自身 Windows `JobObject`（开启 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`）。
2. 第二个启动的 `AgentSoulNative.exe` 探活 `:7310` 成功，进入 `CoreOwnership::AttachedExisting`（只接管、不拥有）。
3. 当用户关闭第一个壳时，第一个壳默认向 Core 发 `POST /api/shutdown` 并通过 JobObject 关闭联杀 Core。
4. 仍在正常使用的 `AgentSoulNative.exe` 立刻断连，对话页与各面板报错：
   ```text
   加载异常: 连接 127.0.0.1:7310 失败: 由于目标计算机积极拒绝，无法连接。 (os error 10061)
   ```

## 2. 根因分析

- Core 本身是全机单实例共享服务（默认 `:7310`），同时服务 MCP、桥接插件、Web 面板及原生桌面端。
- 目前「谁拉起 Core，谁在默认关窗退出时拥有终结权」的策略没有感知是否仍有其他桌面壳/客户端正在复用该 Core。

## 3. 建议修复方向

1. **退出前共享感知**：在托管壳准备停止 Core 前，探测 `/api/health` 或活跃客户端/SSE 计数；若检测到仍有其他客户端附着，默认解绑 `JobObject`（保留 Core 在后台运行）或在关闭确认框中明确提示。
2. **配合恢复能力**：第 4 组已在 `dev` 交付 Core 离线→在线自动重刷状态机、手动页面刷新及托盘右键「重启 AgentSoul」，后续即使外部 Core 被意外停止，桌面端也可快速自愈或一键重启。
