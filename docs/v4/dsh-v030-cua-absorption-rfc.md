# DSH v0.3.0-rc.2 能力吸收 RFC

状态为提案与 MVP 基线。调研对象是 `deepseek-ai/deepseek-harness` 的 `dsh-v0.3.0-rc.2` 标签，调研日期为 2026-12-15。实现范围是独立的 `src/computer-use/` 目录和对应契约测试，不接入 `server.mjs` 或桌面端。

## 摘要

本 RFC 建议把 Computer Use 纳入 AgentSoul Harness 的能力层，使用单一活动 Provider、窗口对象身份、会话级授权、UI Automation 语义树、受控截图和可取消操作来组成桌面能力。灵魂层负责意图、身份和授权边界，不持有桌面输入原语。ECHO 只接收经用户选择的脱敏操作回执，不接收屏幕图像、输入文本或密码控件内容。灵犀等语音入口按其现有来源身份执行同一权限闸。QQ、OneBot、群聊和外部不可信来源永远没有 CUA 能力。

首个底座采用纯 Node.js 22 ESM，在 Windows 上通过 PowerShell、Win32 和 Windows UI Automation 工作。它默认没有应用授权。授权通过显式的人类确认回调建立，并按窗口句柄、PID、进程名和会话绑定。MCP 工具只是标准化接口，不绕过权限闸。

## 调研依据

主要依据包括 DSH Computer Use 总览和对象 API、Provider 注册服务、Windows 原生 HeldInputs 与桌面操作测试、MCP 独立配置、窗口预览、动画、Browser Use 注册，以及 CLI Connector、会话续跑、`/side` 派生会话和聊天提示词行。

- [Computer Use 子系统](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/docs/subsystems/computer-use.md)
- [CUA README](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/packages/computer-use/cua/README.md) 和 [独占 Provider 注册](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/packages/computer-use/computer-use/src/index.ts)
- [Windows CUA README](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/packages/computer-use/cua-windows/README.md)、[HeldInputs.cs](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/packages/computer-use/cua-windows/native/entry/HeldInputs.cs) 和 `tests/desktop-toggle-mouse.spec.ts`
- [独立 CUA MCP profile](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/packages/computer-use/cua-mcp/README.md)
- [app-cast](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/packages/computer-use/app-cast/README.md) 和 [cua-animations](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/packages/computer-use/cua-animations/README.md)
- [Browser Use 包设计](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/packages/browser-use/browser-use/README.md)、[Browser Use 注册](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/packages/browser-use/browser-use/src/index.ts)、[CLI Connector Executor](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/packages/connector/cli-account/src/executor.ts) 和 [CLI Connector Runtime](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/packages/connector/cli-account/src/runtime.ts)
- [Session Auto Resume](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/packages/experimental/session-auto-resume/README.md)、[`/side` fork](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/packages/experimental/client-ui-sidechat/src/fork.ts) 与 [side policy](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/packages/experimental/client-ui-sidechat/src/policy.ts)
- [Composer keymap](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/packages/client/ui-conversation/src/client/input/editor/keymap.ts) 和 [历史召回测试](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/packages/client/ui-conversation/tests/composer-history.client.spec.ts)
- [SystemPromptRow](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/packages/client/ui-chat/src/client/chat/SystemPromptRow.tsx) 和 [输入草稿序列化](https://github.com/deepseek-ai/deepseek-harness/blob/dsh-v0.3.0-rc.2/packages/client/ui-conversation/src/client/input/prompt.ts)

本地对照材料来自 DSH `dsh-v0.3.0-rc.2` 离线研究快照中的包结构、Computer Use README、`native/system` README 和归档的 Provider 注册设计笔记。实现另外参照 AgentSoul 的 `owner_private` / `social_isolated` 身份域及 `test/v423-social-safe-tools.test.mjs`。

### 七包职责

| DSH 包 | 已核对的职责 | AgentSoul 取舍 |
| --- | --- | --- |
| `computer-use` | 只保留一个命名 Provider 注册槽，不定义桌面动作接口。 | 直接吸收注册与清理顺序。 |
| `cua` | 应用和窗口对象、授权、观察、截图、操作事件及人类许可 UI。 | 吸收对象与授权分层，授权策略由 AgentSoul 权限闸加强。 |
| `cua-macos` | Swift / Accessibility 原生执行和 macOS 系统权限准备。 | 不纳入 Windows MVP，作为未来独立 Provider。 |
| `cua-windows` | .NET UI Automation、应用解析、原生窗口操作、屏幕状态和 held-input 清理。 | MVP 以 Windows PowerShell 走 Win32 / UIA，生产版本仍应评估原生 helper。 |
| `cua-mcp` | 以独立 profile 启动 MCP stdio 服务，每个连接创建独立 Agent，投影 API 参考、程序执行和重置。 | 先导出 MCP 兼容 schema 和 handler，不启动可接收外部调用的服务进程。 |
| `app-cast` | 将本会话操作窗口的画面投送到桌面预览，不增加模型输入。 | 作为后续审计事件消费者，画面单独受本机授权控制。 |
| `cua-animations` | 独立原生 animator 按操作事件显示点击穿透边框和指针。 | 只消费轨迹事件，不参与授权或输入执行。 |

DSH Windows 使用独立 .NET helper。AgentSoul 选择 PowerShell 与 Win32 是为了在零 npm 依赖 MVP 中完成可运行路径，并不把它当成最终隔离边界。生产接入应把输入释放确认、完整性级别检查和原生 IPC 纳入桌面 helper。

## DSH v0.3.0 最值得吸收的六组能力

| 次序 | DSH 设计 | AgentSoul 取舍 | 所属边界 |
| --- | --- | --- | --- |
| 1 | 一个组合运行时只注册一个命名桌面 Provider。注册服务只管唯一槽位，Provider 自己拥有原生实现、工具和清理顺序。 | 直接吸收独占注册。Provider 退出时先停止工具并等待操作及输入释放，最后才释放槽位。 | Harness。灵魂层只提出目标和权限意图。 |
| 2 | CUA 使用应用和窗口对象。应用发现、窗口选择、UIA 树、截图和输入操作分开。窗口树使用当前快照中的不透明元素 ID，避免陈旧元素句柄。 | 吸收应用身份与窗口目标模型。AgentSoul 的 MVP 用可重新校验的 `hwnd + pid + processName` 作为窗口身份，并优先输出 UIA 语义树。 | Harness Provider 与权限闸。 |
| 3 | CUA 将应用许可、原生系统权限和操作事件分开。Windows 记录由哪个连接持有哪个键或鼠标按钮，并在失败、取消和断连时尝试释放。 | 加强为逐会话白名单、敏感目标拒绝、速率限制、Kill-Switch、输入释放回执和审计事件。MVP 不保存会话授权到磁盘。 | 与 AgentSoul 的来源信任、隐私和社交隔离互补。 |
| 4 | Browser Use 与 Computer Use 各有独立的单 Provider 注册面。Browser Use 槽只存 Provider 名称，由 Provider 自己拥有会话和工具。CLI Connector 将进程时限、取消、输出上限和账户状态收敛到同一个生命周期。 | 吸收“能力由专属 Provider 挂载”和 MCP 工具结构。未来 Browser Use 仍须单独注册、单独授权。CLI 和 MCP 凭据不得进入 CUA 审计流。 | Harness Connector 层。 |
| 5 | Session Auto Resume 使用持久中断标记、启动稳定期、并发上限和恢复卡片。`/side` 从源会话最新已存事件派生，清除继承的待办、目标和计划模式，使用只读默认策略。 | 吸收可审阅的恢复决策和源会话隔离。恢复时必须先核对中断工具的结果。派生会话不继承 CUA 白名单、Kill-Switch 状态或授权提示。 | Session Harness，与 ECHO 的记忆边界分开。 |
| 6 | 输入框通过未修饰的 `↑` / `↓` 在空草稿或光标位于草稿末尾时召回已加载的用户提示。菜单先处理按键，IME 和修饰键不触发召回，修改召回内容会结束浏览，普通撤销可还原每一步。系统提示变化作为会话历史中的更新行显示，并可按来源节查看上下文。 | 先吸收输入历史和完整提示版本轨迹。源码体现的是按节归属的更新快照，并非逐字符 Git diff。AgentSoul 可在后续增加节级变更对比，但不能把提示内容写进 ECHO 聊天记忆。 | 对话 UI 与 Harness 可观测性，不属于灵魂权限。 |

CLI Connector 每个账号运行时只处理一个进行中的账号操作，默认命令有明确期限，stdout 最多保留 1 MiB，stderr 只保留末尾 4 KiB。失败视图不回显原始进程输出，避免凭据进入 UI。ACP 的 MCP 声明会验证 stdio 可执行路径、HTTP(S) 地址、标准化服务器名和重复项，再创建 Agent 作用域客户端。这些都是后续接 Connector 层时应保留的执行和凭据边界。

`app-cast` 和 `cua-animations` 是第 3 组的可视化配套。前者预览当前会话访问的窗口，不把预览帧送回模型上下文。后者用独立进程绘制点击穿透的窗口边框和指针提示。两者订阅操作生命周期事件，因而适合作为 CUA 事件消费者，而不是授权者。

## AgentSoul Computer Use 架构

### 层次与对象

```text
本尊主控会话和用户确认 UI
              │ 已认证的 owner_private 上下文
              ▼
MCP / 本地 Harness 工具适配层
              │ 仅转发标准化参数和调用者上下文
              ▼
Permission Gate ── Registry（仅一个活动 Provider）
       │                         │
       │ 授权、速率、审计         ▼
       └────────────── Windows UIA Provider
                            ├─ Application / Process
                            ├─ Window(hwnd, pid, processName)
                            ├─ UIA semantic tree
                            ├─ PNG observation
                            └─ bounded input actions
```

Provider 注册只解决实现互斥。权限闸独立决定调用来源、会话、应用和窗口是否可用。窗口每次使用前重新枚举，验证句柄仍属于已授权 PID 和进程。窗口句柄复用后不能自动继承授权。进程级授权也绑定当前 PID，因此应用重启后要求重新确认。

`src/computer-use/registry.mjs` 模仿 DSH 的独占槽语义。第二次注册立即失败，即使 Provider 名称相同。`dispose()` 幂等，等待 Provider 完成清理后才释放槽位。清理失败时槽位保持占用并允许重试。

`src/computer-use/permission-gate.mjs` 是唯一授权决策点。调用者必须来自 `owner_private`、`primary` 主控会话并带有会话 ID。所有 `social_isolated`、QQ、OneBot、群聊、外部不可信来源都在访问 Provider 前拒绝。授权按会话隔离，窗口标识含句柄、PID 和进程名。窗口授权确认依赖宿主注入的 `confirmGrant`，没有确认 UI 时默认拒绝。`process` 范围只覆盖该 PID 的窗口。

默认拒绝支付、钱包、银行、密码管理器、凭据对话框、注册表、系统登录和提权窗口。无法确认进程完整性级别时也拒绝授权。主控会话白名单不能覆盖敏感窗口策略。每分钟默认最多 30 次变更操作，可在构造权限闸时收紧。

### Windows UIA 与观察

`src/computer-use/windows-uia-provider.mjs` 在 Windows PowerShell 中通过 Win32 `EnumWindows` 和 `GetWindowRect` 获取可见窗口，通过 `System.Windows.Automation` 生成控件树，并用 GDI+ `Bitmap` / `Graphics`、Win32 `PrintWindow` 截取目标窗口 PNG。控件树默认按深度和元素数截断，密码输入项名称显示为 `[REDACTED]`，不读取输入框 Value。标题和 UIA 名称中的绝对路径会被替换为 `[PATH]`。

UIA 是默认定位依据，因为 `Button`、`Edit`、`Name`、`AutomationId` 和边界框能够提供语义目标，减少模型猜测坐标的次数和图像 token。截图用于用户核对和 UIA 缺失时的补充观察。MVP 提供定点输入，所以仍验证坐标处于目标窗口矩形内。

### 写操作、急停和可视化事件

所有写操作按窗口授权通过 `Permission Gate` 后串行执行。`dryRun: true` 仍走会话、窗口、黑名单和速率检查，并记录模拟事件，但不启动任何输入。鼠标按下始终配对释放。键盘组合使用原生 `finally` 释放，调用取消时再由 Provider 尝试进程外释放。MVP 的输入轨迹仅记录坐标、按钮、动作名、字符数和结果码，绝不写入 `typeText` 原文。

全局 `soul_cua_emergency_stop` 立即设置熔断状态，中止所有活跃 AbortSignal，要求 Provider 释放已追踪的键和鼠标状态。熔断没有自动复位操作。进程外释放未获确认时，操作继续保持熔断并返回释放失败。急停无法撤回桌面已经接收的按键或点击，因此调用方须在每个动作后检查结果。

审计事件同时提供给将来的窗口预览和动画层消费，建议协议字段如下。

```json
{
  "type": "cua.pointer",
  "timestamp": "2026-12-15T00:00:00.000Z",
  "operationId": "opaque-id",
  "sessionId": "owner-session-id",
  "target": { "hwnd": "12345", "pid": 4242, "processName": "notepad" },
  "point": { "x": 140, "y": 230 },
  "gesture": "click"
}
```

事件不包含输入正文、截图 base64、屏幕文本或本地路径。`app-cast` 可以在独立授权的本机显示层订阅窗口帧。动画层只绘制点击穿透提示，收到急停、取消或会话结束时清除本会话覆盖框。可视化组件不授予权限。

### MCP 兼容接口

`src/computer-use/mcp-tools.mjs` 导出七个 MCP 风格工具定义。`soul_cua_status`、`soul_cua_list_windows`、`soul_cua_inspect_window`、`soul_cua_capture_window`、`soul_cua_action`、`soul_cua_grant_window` 和 `soul_cua_emergency_stop` 共用同一个运行时对象。适配器从宿主注入认证上下文，不接受模型提供的身份域。工具返回结构化 JSON 和 PNG base64 数据，不在本阶段启动独立 stdio 服务。

今后若提供独立 `cua-mcp` profile，应沿用 DSH 的独立组合方式，不继承 QQ 工具、聊天桥接凭据或普通对话工具目录。每条 MCP 连接使用单独会话和授权。外部客户端不因 MCP 连接而获得本尊权限。

## 与 AgentSoul 架构的协作边界

| 系统 | 可消费的数据 | 明确不消费的数据 |
| --- | --- | --- |
| 灵魂层 | 用户目标、权限意图和动作结果摘要 | Win32 输入函数、凭据、截图缓存 |
| Harness | 窗口对象、UIA 树、截图、操作和取消信号 | 将 QQ 来源升格为主控会话的隐式规则 |
| ECHO | 仅在用户授权后保存脱敏结果回执或工作偏好 | 屏幕图像、剪贴板、输入正文、密码字段、完整操作录像 |
| 灵犀 / 语音入口 | 与文字会话相同的来源身份标签 | 由语音唤起绕过窗口白名单或社交来源隔离 |
| QQ / OneBot / 外部通道 | 普通社交安全工具策略 | `soul_cua_*` 工具目录和 Provider IPC |

社交域的禁止应落实在工具目录构建和运行时门禁两个位置。编排器不得把 CUA 工具交给社交 Agent。即使某层意外挂载工具，Permission Gate 仍以 `social_isolated` 或外部来源身份硬拒绝。任何 side、fork、subagent 或恢复会话都必须单独建立授权，不继承主会话白名单。

## MVP 文件和 API

| 文件 | 内容 |
| --- | --- |
| `src/computer-use/registry.mjs` | 独占 Provider 注册与幂等清理 |
| `src/computer-use/permission-gate.mjs` | 身份域、授权、敏感目标、频率、急停和有界审计流 |
| `src/computer-use/windows-uia-provider.mjs` | Windows 窗口枚举、GDI+ 截图、UIA 树与受控输入 |
| `src/computer-use/windows-uia-provider.ps1` | 标准输入 JSON IPC 和 Windows PowerShell / Win32 / UIA 实现 |
| `src/computer-use/index.mjs` | 运行时组合和授权后的标准化操作 |
| `src/computer-use/mcp-tools.mjs` | MCP 工具定义和处理器适配 |
| `test/v425-computer-use.test.mjs` | 注册、权限、模拟、熔断、释放、审计和本机只读烟雾测试 |

当前 API 动作包括 `focusWindow`、`clickPoint`、`typeText`、`pressHotkey` 和 `scroll`。操作的目标是当前窗口句柄，并在每次调用时重新核对进程身份。`listWindows()` 为本机只读发现能力。观察窗口树和截图同样要求该窗口已在当前会话获批。

## 验收条件与当前限制

- Node.js 22+ ESM，无新增 npm 依赖，也不修改 `server.mjs` 或 `desktop/`。
- 同一个 Registry 同时只能有一个 Provider。清理期间第二个 Provider 不能注册。
- 社交、QQ、OneBot、群聊、外部和不可信来源无法到达 Provider。
- 没有显式确认回调的授权申请失败。支付、凭据、注册表、提权和提权状态未知的窗口拒绝授权。
- 每项读写操作都在正确的会话授权下运行。动作速率受限。`dryRun` 零输入副作用。
- 急停中止在途操作并请求释放输入。释放失败会保留熔断状态。
- 审计事件不保存 `typeText` 原文、截图内容或本地绝对路径。
- 完整契约测试覆盖注册、拒绝、授权、模拟、熔断、速率、鼠标异常释放和本机真实只读 `listWindows()`。

MVP 是进程内隔离模块，不是操作系统安全沙箱。当前 PowerShell Provider 以 AgentSoul 进程身份运行，不能越过 Windows UIPI 操作更高完整性级别的应用。屏幕录制权限、锁屏桌面、遮挡窗口和多显示器坐标的完整产品策略留待原生桌面 Provider 阶段。底座没有配置用户确认 UI，因此默认的授权确认回调会拒绝请求，后续宿主必须接入真实确认界面后才能发放白名单。

## 后续阶段

1. 在 Harness 层接入认证的 owner 主控上下文、确认 UI 和窗口授权页面，保持社交域工具目录为空。
2. 建立桌面 Provider 的权限探针、窗口重用检测和原生输入释放确认。急停状态应跨调用保留，并由用户在桌面端明确解除。
3. 接入只读审计事件流。先实现 click-through 操作框与每会话窗口预览，禁止把帧写入 ECHO。
4. 增加 UIA 元素级定位和操作后状态验证，减少对坐标的依赖。
5. 独立评估 Browser Use、MCP/CLI Connector 账号面、Session 恢复和 `/side`，逐项遵守 ECHO retention、来源信任和授权不继承规则。
