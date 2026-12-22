# ISSUE-20261208-04：Core 冷启动 `10061` 错误态残留不自愈、缺少全局页面刷新与托盘重启

- **严重程度**：P1（首次开机/冷启动高频出现红字报错且必须手动杀进程重启）
- **影响版本**：`origin/dev@a8e79fa` 与 `origin/v4main@30f222a` 均存在完全相同的根因
- **归属**：第 4 组（Harness & 桌面体验恢复）
- **当前状态**：**已在 `dev` 分支修复**（请总装组后续将 `2.4.1` 回灌至 `dev` 时保留并同步至 `workspace/left_rail.rs`）

## 1. 现象与根因

### 1.1 Core 冷启动竞态与 `10061` 错误态滞留
- 刚启动 `AgentSoulNative.exe` 且由桌面端后台拉起 Core（`CoreLifecycle::spawn_managed`）时，Core 加载索引并监听 `:7310` 通常需要 2–5 秒。
- 桌面端窗口立即渲染并发出首批请求（`fetch_sessions` / `fetch_status` / `fetch_harnesses` 等），首批请求命中 `os error 10061` 后写入面板错误字段（如 `sessions_error` 展示 `加载异常: 连接 127.0.0.1:7310 失败...`）。
- 随后 `ApiEvent::Health { result: Ok(h) }` 将 `self.online` 从 `false` 翻转为 `true` 时，**并未触发任何离线→在线自动重刷动作**；同时 `poll_periodic()` 固定等待 5 秒且不覆盖全部子页与归档列表，导致 Core 已在线后页面仍残留红字错误或空白。

### 1.2 缺少全局页面刷新入口与快捷键
- 顶部栏仅有偏遥测语义的「同步」按钮，未覆盖当前选中对话帧、归档列表及全部错误态重置；用户习惯的 `F5` / `Ctrl+R` 也没有响应，遇错只能关闭程序重开。

### 1.3 系统托盘右键缺少「重启」，且与 `ba8cae0` 关闭确认弹框存在交互缺陷
- `lifecycle.rs` 中 `TRAY_MENU_ITEMS` 仅含 4 项（显示主窗口 / 透明悬浮桌宠 / 切换主题 / 退出 AgentSoul），无重启入口。
- `ba8cae0` 增加「点 X 弹框选择退出/隐藏到托盘/取消」后：
  1. 托盘右键点「退出 AgentSoul」未先置 `self.allow_close = true`，会被 `close_requested()` 拦回弹框（窗口隐藏到托盘时用户甚至看不到弹框，表现像退出失效）；
  2. 窗口通过 `ViewportCommand::Visible(false)` 隐藏到托盘后，托盘左键/右键唤回只发了 `Minimized(false) + Focus`，漏发 `ViewportCommand::Visible(true)`。

## 2. 本组在 `dev` 的修复清单

1. **新增独立恢复模块 `native/agent-soul-desktop/src/ui_recovery.rs`**（降低后续 `2.4.1 -> dev` 合并冲突）：
   - `CoreRecoveryTracker`：离线/冷启动期间采用 1 秒快速探活，探测到 `offline -> online` 跳变时立即发出 `AutoRefreshOnReconnect` 动作，自动清空瞬态错误并重拉当前页、会话列表与全局状态；稳定在线后恢复 5 秒常规轮询。
2. **新增全局页面刷新能力**：
   - 顶部栏「刷新」按钮（提示 `刷新当前页面 (F5 / Ctrl+R)`）+ 全局快捷键 `F5` / `Ctrl+R` + 灵犀命令面板「刷新当前页面」指令；
   - `refresh_active_page` 统一清空当前页/会话瞬态错误，并重拉健康、状态、Harness、会话列表（含归档/当前会话帧）及当前激活工作台与子标签全部数据。
3. **新增系统托盘右键「重启 AgentSoul」并修复托盘退出/唤回**：
   - `lifecycle.rs` 新增 `TrayAction::RestartApp`（`IDM_TRAY_RESTART = 1005`，菜单文案「重启 AgentSoul」）与 `spawn_relaunch_self(&LaunchConfig)`（保留端口/目录/`--no-autostart` 参数，剥离一次性测试参数）；
   - 通过 `restart_after_exit: Arc<AtomicBool>` 信号走完整 `eframe` 退出流程，确保先优雅关闭托管 Core、注销托盘图标与热键并 **`drop(SingleInstanceGuard)`** 后再拉起新进程，彻底避免单实例互斥锁冲突与幽灵托盘图标；
   - 修复托盘「退出 AgentSoul」必须置 `self.allow_close = true`、以及托盘唤回主窗口补发 `ViewportCommand::Visible(true)`。

## 3. 总装组合并 `2.4.1 -> dev` 提示

- `ui_recovery.rs` 与 `lifecycle.rs` 改动均低耦合，可直接保留；
- 合并到 `2.4.1` 的 `workspace/` 布局后，只需在 `ApiEvent::Health` 边沿跳变及 `refresh_active_page` 中顺带调用 `workspace_left_rail` / `WorkspaceTab::Team` 的刷新即可完全复用。
