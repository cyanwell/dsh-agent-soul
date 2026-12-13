# AgentSoul v4.1 稳定版全栈功能与 Debug 首席审计报告

- **审计对象**：AgentSoul v4.1 稳定版（Node Core + Rust Native Desktop + Rust Micro-Kernel / AuraBot + Web UI）
- **审计方式**：纯只读源码级全栈核查（逐路由、逐 JSON 字段、逐状态机与生产运行态交叉验证，未修改任何源码）
- **严重度分级**：
  - **P0（阻断 / 核心功能失效 / 假绿静默失败）**：7 项
  - **P1（真 Bug / 前后端错位 / 性能阻塞 / 安全门禁漂移）**：10 项
  - **P2（体验缺口 / 边界鲁棒性与打磨建议）**：5 项

---

## 一、总览矩阵（按严重度与核心域）

| 编号 | 级别 | 所属域 | 问题摘要 | 核心位置 |
|---|---|---|---|---|
| **F-01** | **P0** | 域 1 · 开发者生态 | `/api/dev/gh/status` & `/guide` 硬编码假桩返回 `installed: false`，未接真实 `gh` 探测 | `src/web/server.mjs:1942` |
| **F-02** | **P0** | 域 1 · 开发者账户 | `/api/dev-account/email/activate` 未注入回调必返 503；会话凭据纯内存未接 DPAPI SecretStore | `src/web/server.mjs:1487-1489`、`src/web/dev-account-http.mjs:993` |
| **F-03** | **P0** | 域 1 · 最高级调试台 | Desktop 缺少「本机开发者模式」入口导致最高级调试模式死锁，且 403 失败后开关卡在假绿开启态 | `native/agent-soul-desktop/src/dev_hub_panel.rs:107-108`、`settings_panel.rs:1284` |
| **F-04** | **P0** | 域 1 · 桌面端 UI 契约 | `dev_hub_panel.rs` 与 `plugin_marketplace_ui.rs` 共 10 项操作返回体与错误全被静默吞掉（零渲染、零 Toast） | `dev_hub_panel.rs`、`plugin_marketplace_ui.rs`、`settings_panel.rs:1280-1297` |
| **F-05** | **P0** | 域 1 · 插件商店 | 离线或被吊销插件无法卸载；`install` 仅调 `enable` 且 `PLUGIN_ACTION_UNAVAILABLE` 仍返 HTTP 200 假绿 | `src/web/plugin-marketplace-http.mjs:72-81`、`src/web/server.mjs:1533-1540` |
| **F-06** | **P0** | 域 2 · 灵犀 / AuraBot | 灵犀误报 `offline`（"尚未收到真实连接健康确认"）：`ws_online` 仅在 WS 建连瞬间单次 `get_login_info()` 置位，失败后永不自愈且丢弃 `Meta` 心跳 | `native/agent-soul-kernel/src/aurabot_host.rs:1206-1250, 1461-1462` |
| **F-07** | **P0** | 域 6 · 双轨自更新 | 双轨 `channel` 未透传且 `startDownload` 写死 `stable`；`stable` 轨单条 `/releases/latest` 过滤脆弱；PR #59 Windows 安装器 UAC 740 错误被 `let _ =` 吞掉且 Web 端 `.exe` 应用假绿 | `src/web/update-checker.mjs:535-565, 723-736, 1033`、`src/web/server.mjs:2662-2677`、`native/agent-soul-desktop/src/update_ui.rs:298-300` |
| **F-08** | **P1** | 域 1 · 最高级调试台 | `getDevProbeSnapshot` 错引形参 `presenceLeaseManager`（恒 `null`）且探针接口忽略 `?probe=`、大量字段为占位 `null` | `src/web/server.mjs:1503-1514`、`src/web/dev-hub-http.mjs:93-99` |
| **F-09** | **P1** | 域 1 / 域 7 · 安全门禁 | `write-manifest.mjs` 漏登记全部 v4.1 Dev Hub & Marketplace 路由；`auth.mjs` 未纳入 `/api/dev/*` 外层兜底 | `src/security/write-manifest.mjs`、`src/web/auth.mjs` |
| **F-10** | **P1** | 域 3 · ECHO v4.1 | `hygiene/purify` 双端均未传 `verifiedHumanAction: true` 导致沉降数为 0；扫描硬上限 20,000 行仅覆盖 61.6 万行库约 3.2% | `native/agent-soul-desktop/src/api.rs:5874-5877`、`src/web/shared/echo-v3-observatory.js:314`、`src/memory/echo-hygiene.mjs:157, 339` |
| **F-11** | **P1** | 域 3 · ECHO 生产健康 | 5.08GB 生产库实测 `echo-live` 阻塞事件循环 7.5s；v3.1 自净同步扫库在主线程执行；v3.1/embedder 只读接口未走 `checkAuth`；`vault/approve` 未注入校验器 | `src/web/echo-query-http.mjs:1902-2060`、`src/web/server.mjs:2751-2759` |
| **F-12** | **P1** | 域 4 · 换气 v3 | `POST /api/context/huanqi` 传参 `compactRatio` 与 `compactNativeSession` 参数名 `ratio` 错位导致压缩比配置失效 | `src/web/routes/huanqi-routes.mjs:200-207`、`src/agent/context-manager.mjs:1774` |
| **F-13** | **P1** | 域 4 / 域 5 · 多会话水位 | `loop.__lastBudget` / `loop.__budgetSession` 全局单槽位，多会话并发串台；非活跃会话 `/api/context/vitals` 未按会话模型算窗口 | `src/agent/loop.mjs:843-844, 2472-2485`、`src/web/routes/huanqi-routes.mjs:52, 89-91` |
| **F-14** | **P1** | 域 5 · 工作区切换 | `coder-tools.mjs` 5 个原生编码工具把 `workspace` 闭包死锁在启动目录，完全忽略 `ctx.workspace` | `src/harness/coder-tools.mjs:445-475` |
| **F-15** | **P1** | 域 5 · Harness 持久化 | `sessionPresets`（Preset 与按需 PTC 开关）纯内存重启丢失；`runTurn` 忽略 `setSessionModelConfig` 失败回执绕过未配置供应商校验 | `src/harness/session-runtime.mjs:205, 632-643` |
| **F-16** | **P1** | 域 5 / 域 6 · 关窗停 Core | 更新退出（`ExitDesktopForUpdate`）未强制停止托管 Core，关闭「关窗停 Core」时便携版更新脚本卡死 30s / 占锁失败 | `native/agent-soul-desktop/src/main.rs:4183-4195, 13027-13034` |
| **F-17** | **P1** | 域 7 · `shell.html` 传图 | 历史会话重开丢失图片渲染；客户端总大小/MIME/`mimeType` 字段与服务端 `parseImages` 错位；发送失败遗留幽灵气泡 | `src/web/shell.html:2952, 3057-3091, 3593-3678`、`src/web/server.mjs:291-342, 5183` |
| **F-18** | **P2** | 域 1 · 开发者生态 | Desktop 缺 `logout` / `device/cancel` / `me` 入口；`dev-hub-http.mjs` 对 `probe` 与 `export` 权限校验口径不一 | `dev_hub_panel.rs`、`src/web/dev-hub-http.mjs:96, 104` |
| **F-19** | **P2** | 域 2 · 灵犀租约 | WS 建连前先占位租约导致离线重试期间 `leaseEpoch` 周期空转递增；续约超时本地清租未同步释放 Core 租约 | `native/agent-soul-kernel/src/aurabot_host.rs:826-829, 1094-1101` |
| **F-20** | **P2** | 域 3 · ECHO 哨兵 | 生产环境 `echo-sentinel` 因未配 `integrations.echoDoctorPath` 长期 `UNCONFIGURED`，`_echo-integrity.json` 停滞于旧快照 | `data/echo-sentinel.json`、`data/_echo-integrity.json` |
| **F-21** | **P2** | 域 4 · 1M 上下文边界 | `computeEffectiveContextBudget` 将用户显式 `safetyMargin` 硬封顶于 `DEFAULT_SAFETY_MARGIN (4096)` | `src/llm/context-window.mjs:288-290` |
| **F-22** | **P2** | 域 7 · `shell.html` 粘贴体验 | 图文混排粘贴调用 `preventDefault()` 吞文本；重复粘贴同图静默无提示；选图按钮文案中英混杂（`Images`） | `src/web/shell.html:1398, 3655, 3690-3706` |

---

## 二、七大核心域逐项深度审计

### 域 1：开发者账户、最高级调试台、实时交流组与插件商店（v4.1 新增）

#### 前后端 HTTP 路由与字段 100% 对照表

| 前端调用点（Desktop / Web） | 请求方法与路径 | 后端路由文件 | 核对结论 |
|---|---|---|---|
| `dev_hub_panel.rs:40` | `POST /api/dev-account/email/activate` `{email}` | `dev-account-http.mjs:1515` | **P0 失效**：`server.mjs:1487` 未注入 `startEmailActivation`，必返 503；UI 零展示 |
| `dev_hub_panel.rs:56` / `developer-workbench.js:685` | `POST /api/dev-account/device/start` `{client}` | `dev-account-http.mjs:1508` | 路径/字段一致（`userCode`/`flowId`/`verificationUri`）；Desktop 失败态无渲染 |
| `dev_hub_panel.rs:72` / `settings_panel.rs:3603` | `GET /api/dev-account/status` | `dev-account-http.mjs:1494` | 路径/字段一致；但后端使用纯内存 `SecretStore`，重启即丢登录态 |
| `dev_hub_panel.rs:90` | `POST /api/dev-account/device/poll` `{flowId}` | `dev-account-http.mjs:1522` | 路径/字段一致；Desktop 未渲染 `dev-device-poll` 返回结果或 `pending`/错误态 |
| `dev_hub_panel.rs:108` | `POST /api/dev-account/highest-debug-mode` `{enabled}` | `dev-account-http.mjs:1550` | **P0 死锁 + 假绿**：需先开 `developerModeEnabled`，但 Desktop 无开关且失败不回滚 |
| `settings_panel.rs:3606` | `GET /api/dev/debug/status` | `dev-hub-http.mjs:88` | 路径/字段一致；返回 `highestDebugEnabled` |
| `dev_hub_panel.rs:116-137` | `GET /api/dev/debug/probe?probe=...` | `dev-hub-http.mjs:93` | **P0/P1**：后端忽略 `?probe=`；`server.mjs:1503` 错引变量；Desktop 零渲染 `dev-probe` |
| `dev_hub_panel.rs:150` | `POST /api/dev/debug/export` `{preview:true}` | `dev-hub-http.mjs:100` | **P0/P1**：后端忽略 `preview`；只读模式下被 `write-manifest` 误杀；Desktop 零渲染 |
| `dev_hub_panel.rs:172` | `GET /api/dev/gh/guide`（及 `/status`） | `dev-hub-http.mjs:108` | **P0 假桩**：`server.mjs:1942` 硬编码 `installed: false`；Desktop 零渲染 `dev-gh-guide` |
| `dev_hub_panel.rs:193` | `GET /api/dev/feed` | `dev-hub-http.mjs:65` | 路径/字段一致（`items`/`mock`）；离线回退 `MOCK_FEED` |
| `dev_hub_panel.rs:207` | `GET /api/dev/messages` | `dev-hub-http.mjs:65` | 路径/字段一致（`items`/`mock`）；离线回退 `MOCK_MESSAGES` |
| `dev_hub_panel.rs:221` | `POST /api/dev/messages` `{body}` | `dev-hub-http.mjs:66-80` | 路径/字段一致；Desktop 零渲染 `dev-message-post`，不清空输入框也不刷新列表 |
| `plugin_marketplace_ui.rs:37` | `GET /api/plugins/catalog?q=...` | `plugin-marketplace-http.mjs:61` | 路径/字段一致（`items[].id/name/version/description/badges`） |
| `plugin_marketplace_ui.rs:92,108,124` | `POST /api/plugins/{install,reload,uninstall}` `{pluginId,confirmation:true}` | `plugin-marketplace-http.mjs:70-81` | **P0**：强制校验在线审核导致吊销/离线无法卸载；`install` 仅 `enable` 且失败返 200 假绿；Desktop 零渲染 |

#### [F-01 · P0] `GET /api/dev/gh/status` 与 `/api/dev/gh/guide` 硬编码假桩返回 `installed: false`
- **文件路径与行号**：`src/web/server.mjs:1942`
- **复现证据**：
  - 本机已安装 GitHub CLI（`C:\Program Files\GitHub CLI\gh.exe` 存在且 `Get-Command gh` 命中 `gh.exe`）。
  - 但 `server.mjs:1942` 在挂载 `handleDevHubApi` 时直接写入硬编码桩函数：
    ```js
    ghStatus: () => ({ installed: false, authenticated: false, version: null, account: null, protocol: 'https', fork: 'unknown', devRemote: 'unknown' }),
    ```
  - 实际上同仓 `src/web/github-collab-http.mjs:1180-1184` 已完整实现 Windows 多候选路径探测（`%ProgramFiles%\GitHub CLI\gh.exe`、`C:\Program Files\GitHub CLI\gh.exe`、`%LOCALAPPDATA%\Programs\GitHub CLI\gh.exe`）与异步 `gh --version` / `gh auth status` 探测，只是 `server.mjs` 未将其接入 `dev-hub-http.mjs`。
- **修复方案**：
  1. 从 `github-collab-http.mjs` 导出复用的异步探测函数（探测 `gh` 安装路径、版本、登录账号、协议），并补充对工作区 `git remote -v` 的只读只扫描解析（提取 `fork` / `devRemote` 状态，同样在 Windows 下补扫 `C:\Program Files\Git\cmd\git.exe`）。
  2. 在 `server.mjs:1942` 替换硬编码桩，并复用 60s 结果缓存避免反复派生子进程。

#### [F-02 · P0] `POST /api/dev-account/email/activate` 必返 503 且凭据未落入 DPAPI SecretStore
- **文件路径与行号**：`src/web/server.mjs:1487-1489`、`src/web/dev-account-http.mjs:358, 993`、`native/agent-soul-desktop/src/dev_hub_panel.rs:21, 40-44`
- **复现证据**：
  - `server.mjs:1487-1489` 创建 `devAccountSvc` 仅传入 `{ cloudBaseUrl }`，既未传 `startEmailActivation`，也未传 `secretStore`。
  - 调用 `POST /api/dev-account/email/activate` 时，`dev-account-http.mjs:993` 恒定返回 `503 EMAIL_ACTIVATION_UNAVAILABLE`。
  - 未传 `secretStore` 导致回落 `createMemorySecretStore()`（`secretStoreBackend: "memory-ephemeral"`），Core 重启后登录态立即丢失，与 Desktop UI 提示「刷新令牌保存在系统凭据存储中」不符。
- **修复方案**：
  1. 在 `server.mjs` 中基于现有 `execSecretStore`（`runtime/SecretStore.exe` DPAPI 封装）实现 `get/set/delete` 适配器注入 `createDevAccountService({ secretStore })`，仅在无 `SecretStore.exe` 时降级并如实通过 `secretStoreBackend` 提示用户。
  2. 在 `buildDefaultCloudClient` 中实现官网邮箱激活端点调用，或明确将邮箱激活引导改为官网外链并在后端透传真实云端响应，不再挂死 503。

#### [F-03 · P0] Desktop 最高级调试模式前置条件死锁 + 403 失败后开关卡在假绿状态
- **文件路径与行号**：`src/web/dev-account-http.mjs:980-988`、`native/agent-soul-desktop/src/dev_hub_panel.rs:104-110`、`native/agent-soul-desktop/src/settings_panel.rs:1280-1297`
- **复现证据**：
  - `dev-account-http.mjs:983` 校验：`if (enabled && (!developerModeEnabled || !session?.accessToken || !SUBMITTABLE_ROLES.has(...)))` 返 403。
  - Desktop `dev_hub_panel.rs` 全文件没有任何调用 `POST /api/dev-account/developer-mode` 的控件，导致 `developerModeEnabled` 恒为 `false`，用户即便完成设备码登录也无法开启最高级调试模式。
  - 点击 `toggle_pill_switch(ui, debug_enabled, ...)` 会先将 `*debug_enabled` 改为 `true`；后端返回 403 时，响应 JSON 无 `highestDebugEnabled` 字段（或进入 `Err` 分支），`settings_panel.rs:1284` 不会回写 `false`，UI 开关永久停留在绿色开启态（假绿）。
- **修复方案**：
  1. 在 `dev_hub_panel.rs` 补齐「本机开发者模式」独立开关（对接 `POST /api/dev-account/developer-mode`），并在未登录或未开启时禁用最高级调试开关并显示原因。
  2. 在 `settings_panel.rs:1280-1297` 处理 `dev-highest-debug` / `dev-developer-mode` 失败或 `ok == false` 时，强制回滚本地布尔状态并重新拉取 `/api/dev-account/status`，同时返回 `Some((err_msg, false))` 弹出 Toast。

#### [F-04 · P0] Desktop `dev_hub_panel.rs` 与 `plugin_marketplace_ui.rs` 10 项交互结果与报错被完全吞掉
- **文件路径与行号**：`native/agent-soul-desktop/src/dev_hub_panel.rs:40-250`、`native/agent-soul-desktop/src/plugin_marketplace_ui.rs:81-135`、`native/agent-soul-desktop/src/settings_panel.rs:1280-1297`
- **复现证据**：
  - `settings_panel.rs:1296` 对所有 `ApiExtEvent::DevEcosystem` 统一返回 `None`（不弹 Toast）。
  - `dev_hub_panel.rs` 仅读取并渲染了 `dev-device-start`（仅成功且含 `userCode` 时）、`dev-account-status`、`dev-feed`、`dev-messages` 4 个键；以下 **7 个键从未在 UI 渲染**：`dev-email-activation`、`dev-device-poll`、`dev-highest-debug`、`dev-probe`、`dev-diagnostics-export`、`dev-gh-guide`、`dev-message-post`（以及 `dev-device-start` 的报错）。
  - `plugin_marketplace_ui.rs` 仅渲染 `plugin-catalog`，以下 **3 个键从未渲染**：`plugin-install`、`plugin-reload`、`plugin-uninstall`。
  - 典型表现：点击「探测版本、账号与 dev 远端」「实时租约与事件流」「预览脱敏诊断包」「隐私扫描后发帖」「安装/热重载/卸载」后，无论成功还是 400/403/503，界面均毫无反馈。
- **修复方案**：
  1. `settings_panel.rs:1280` 对写操作和错误响应返回 `Some((toast_msg, ok))`，立即在底部/顶部弹出清晰中文 Toast（提取 `value["error"]` / `value["code"]` / `value["message"]`）。
  2. 在 `dev_hub_panel.rs` 为探针结果（`dev-probe`）、诊断预览（`dev-diagnostics-export`）、gh CLI 状态与建议命令（`dev-gh-guide`）、设备码轮询（`dev-device-poll`）、邮箱激活回执（`dev-email-activation`）与发帖回执（`dev-message-post`，成功后清空输入框并自动刷新 `dev-messages`）添加对应展示区块。
  3. 在 `plugin_marketplace_ui.rs` 展示各插件操作回执与错误提示，并在 `mock == true` 或 `installable == false` 时禁用「安装」按钮并标注原因。

#### [F-05 · P0] 插件商店安全与执行链路断裂：吊销/离线无法卸载，`install` 仅调 `enable` 且失败返 200 假绿
- **文件路径与行号**：`src/web/plugin-marketplace-http.mjs:70-81`、`src/web/server.mjs:1524-1541`
- **复现证据**：
  - `plugin-marketplace-http.mjs:72-75` 在区分 `install` / `uninstall` / `reload` **之前**就强制要求 `deps.getCatalogEntry(pluginId)` 返回 `!catalog.revoked && catalog.installable && catalog.manifest && catalog.audit?.scanPassed === true`。一旦某已装插件在官网被下架/吊销，或本机处于离线状态，用户调用 `POST /api/plugins/uninstall` 会被 403 `PLUGIN_NOT_APPROVED` 拒绝——恶意或故障插件无法卸载。
  - `server.mjs:1533-1539` 中 `install` 实际只调用 `pluginHost?.enable?.(pluginId)`，既未下载包体也未核对包哈希，仅能启用本地已有插件；且当 `pluginHost` 缺失或返回 `{ ok: false, code: 'PLUGIN_ACTION_UNAVAILABLE' }` 时，`plugin-marketplace-http.mjs:81` 未检查 `result.ok`，直接返回 HTTP 200 `{ ok: true, action, result }`（假绿）。
- **修复方案**：
  1. 拆分动作校验：`install` 必须校验在线目录签名/Manifest/SHA-256 与安全审计记录；`uninstall` 与 `reload` 应对本地已装插件直接放行（无需官网目录批准，尤其是吊销插件必须优先允许一键卸载）。
  2. 在 `plugin-marketplace-http.mjs:80-81` 检查 `result?.ok === false` 时映射为真实非 2xx 状态码（如 404/409/501）与 `ok: false`。
  3. 明确区分「下载安装」与「启用本地插件」，未实现受控下载解包前对未在本地目录的插件明确返回 `501 PLUGIN_DOWNLOAD_NOT_IMPLEMENTED`。

#### [F-08 · P1] `getDevProbeSnapshot` 错引未初始化参数 `presenceLeaseManager` 且探针指标多为占位符
- **文件路径与行号**：`src/web/server.mjs:1493-1515, 1665`、`src/web/dev-hub-http.mjs:93-99`
- **复现证据**：
  - `server.mjs:1503` 引用了函数形参 `presenceLeaseManager`（默认 `null`），而真实实例 `presenceLeaseMgr` 是在第 1665 行才创建的，导致 `leases` 永远返回 `{ available: false, count: null }`。
  - `server.mjs:1509, 1512, 1513` 将 `eventBus.subscribers/dropped`、`prefixCache.available/hits/misses/ratio`、`echo.queryCount/candidates/elapsedMs` 硬编码为 `null`/`false`；`dev-hub-http.mjs:93` 也完全忽略了前端传来的 `?probe=leases-events|prefix-cache|echo` 查询参数。
- **修复方案**：
  - 将 `getDevProbeSnapshot` 移至 `presenceLeaseMgr` 初始化之后（或通过 getter 引用 `presenceLeaseMgr`），接入 `bus` 订阅计数、`harnessRuntime` / `loop.__sessionEngineSnapshots` 汇总的真实 Prefix Cache 命中率与 `echoKernel` 检索统计，并按 `url.searchParams.get('probe')` 过滤或高亮返回对应探针段。

#### [F-18 · P2] Desktop 开发者工作台缺少关键账号生命周期入口 & 权限判定口径不一致
- **文件路径与行号**：`native/agent-soul-desktop/src/dev_hub_panel.rs`、`src/web/dev-hub-http.mjs:96, 104`
- **复现证据**：
  - `dev_hub_panel.rs` 未提供「取消设备码（`/device/cancel`）」「刷新身份（`/me`）」「登出账号（`/logout`）」按钮。
  - `dev-hub-http.mjs:96`（`/debug/probe`）检查 `!account.debugPermission`，而第 104 行（`/debug/export`）检查 `account.user?.role === 'applicant'`，若 `role` 为空或未知值会导致两者门控不一致。
- **修复方案**：统一改为 `!account.debugPermission`；补齐 Desktop 登出与取消授权按钮。

---

### 域 2：灵犀（Presence）/ Rust AuraBot QQ 收发通道

#### [F-06 · P0] 灵犀误报 `state: "offline"`（"已启用通道持有租约，但尚未收到真实连接健康确认"）的根因定位
- **文件路径与行号**：
  - `native/agent-soul-kernel/src/aurabot_host.rs:724, 795, 1200-1250, 1286-1305, 1461-1462`
  - `src/presence/config.mjs:1296-1322`
  - `src/web/server.mjs:2064-2102`
- **现场复现证据**：
  - 只读核查本机生产 `data/presence/leases.json`：`qq_onebot` 通道记录为 `state: "active"`、`runtime: "rust_connector"`、`leaseEpoch: 22`、`lastHeartbeatAtMs` 距当前时刻仅约 `228ms`（表明 Rust 连接器正在实时续约），但 `transportConnected: false`。
  - `src/web/server.mjs:2092-2099` 忠实透传 `lease.transportConnected`（`false`）给 `resolvePresenceState()`；`src/presence/config.mjs:1309-1321` 因 `anyConnected === false`，返回：
    `state: "offline", reason: "已启用通道持有租约，但尚未收到真实连接健康确认"`。
  - 与此同时，`GET /api/aurabot/rust/status`（`aurabot_host.rs:1980-2000`）仍返回 `{ ok: true, available: true, enabled: true, wsState: ..., online: false }`，造成「AuraBot Rust 控制面看起来可用，但灵犀面板始终报离线」的割裂现象。
- **源码级根因（双重缺陷叠加）**：
  1. **`ws_online` 单点一次性置位且永不自愈**：全文件 `aurabot_host.rs` 中，**唯一**将 `rt.ws_online` 置为 `true` 的位置在第 1218 行——仅在 `WsClient::connect` 刚握手成功的瞬间执行一次 OneBot HTTP `ob_client.get_login_info().await`。若此时 OneBot HTTP 端口尚未就绪、QQ 尚未完成登录或短暂超时，进入第 1233 行 `Err` 分支将 `ws_online` 置 `false`；此后即使 WS 已保持 `WsState::Connected` 并持续收到 OneBot 心跳和消息，代码**再也不会**重查 `get_login_info()`，也不会把 `ws_online` 改回 `true`。
  2. **入站 `Meta` 心跳帧被完全丢弃**：`aurabot_host.rs:1461-1462` 直接忽略 `InboundEvent::Meta { .. }`：
     ```rust
     InboundEvent::Meta { .. } | InboundEvent::Notice { .. } | InboundEvent::Unknown(_) => {}
     ```
     OneBot v11 的 `meta_event`（`heartbeat` 携带 `status.online` / `status.good` 与 `self_id`，`lifecycle` 携带 `connect`）是传输与登录态最直接的实时健康信号，被完全抛弃后，内层循环每 18 秒调用 `renew_lease_with_core`（`aurabot_host.rs:1287-1290`）只能一直上报 `transportConnected: false`。
- **修复方案**：
  1. 在 `handle_ws_text_frame` 中解析 `InboundEvent::Meta`：当收到 `meta_event_type == "heartbeat"` 且 `status.online == true`（或 `status.good == true`）或收到合法业务消息帧时，若 `ws_online` 为 `false`，立即置 `true`（同步回填 `self_id`）并调用 `self.spawn_transport_connected_sync()` 立刻刷新 Core 租约；若心跳明确报告 `status.online == false` 则置 `false` 并同步。
  2. 在已连接内层循环（`aurabot_host.rs:1263`）增加低频健康复检（如当 `ws_online == false` 时每 10~15 秒重试一次 `get_login_info()`），彻底消除启动竞态导致的永久假离线。
  3. 在 `/api/presence/status` 返回体与桌面端灵犀面板中区分展示 `wsState`（`connecting` / `connected` / `standby`）与 `loginVerified`，让用户一眼分清是「OneBot 网关未连通」还是「WS 已通但 QQ 未登录」。

#### [F-19 · P2] 建连前先占位租约导致 `leaseEpoch` 周期空转递增 & 续约失败本地清租未告知 Core
- **文件路径与行号**：`native/agent-soul-kernel/src/aurabot_host.rs:818-830, 1094-1101, 1389-1409`
- **复现证据**：
  - `aurabot_host.rs:1094-1101` 在尝试 `WsClient::connect` 前先向 Core 申请 30s 租约；若 OneBot WS 长期未启动，每次连接失败退避超过 30s 后租约过期，外层循环再次调用 `acquire_lease_from_core`，使 `leaseEpoch` 不断自增（本机实测已升至 22），且期间 `/api/presence/status` 反复在 `offline`（持租无健康）与 `stale` 间震荡。
  - `aurabot_host.rs:826-829` 在 `renew_lease_with_core` 遇到瞬时网络超时（5s）时直接 `self.release_presence_lease()` 清理本地状态但未尝试向 Core `release`，同时未对单飞续约加锁（`spawn_transport_connected_sync` 与 `lease_check_interval` 可能并发发 renew）。
- **修复方案**：为 `renew_lease_with_core` 加单飞互斥锁并允许 1 次快速重试再退回 standby；当 WS 处于连续失败退避阶段时显式释放租约或降低重申请频率，避免 `leaseEpoch` 无意义飙升。

---

### 域 3：ECHO 记忆系统 v4.1

#### [F-10 · P1] ECHO v3.1 自净 `hygiene/purify` 双端均未传 `verifiedHumanAction: true` 且扫描窗口锁死最新 20,000 行
- **文件路径与行号**：
  - `native/agent-soul-desktop/src/api.rs:5869-5890`
  - `src/web/shared/echo-v3-observatory.js:314`
  - `src/memory/echo-hygiene.mjs:141-158, 255-274, 339-352`
- **复现证据**：
  - Desktop `api.rs:5874-5877` 与 Web `echo-v3-observatory.js:314` 发送 `POST /api/echo/v31/hygiene/purify` 时载荷均为 `{ "dryRun": ..., "limit": 500 }`，**均漏传 `verifiedHumanAction: true`**。
  - 后端 `echo-hygiene.mjs:256, 339` 严格检查 `verifiedHumanAction === true` 才调用 `demotePtrInFitnessStore` 沉降噪声到 `L2_dormant`，导致用户在双端点击「一键可逆自净」后虽然写入了 `echo_hygiene_quarantine`，但生态位沉降 `demotedCount` 永远为 `0`。
  - 更严重的是，`echo-hygiene.mjs:142, 157` 写死 `SELECT ... FROM echo_words ORDER BY rowid DESC LIMIT ?`（硬上限 `20000`），且不支持 `beforeRowId` / `offset` 游标翻页。在 61.6 万行生产库上，扫描与自净**永远只能触及最新 3.2% 的记录**，其余 59.6 万行历史脏数据完全不可见、无法自净。
- **修复方案**：
  1. 在 Desktop 与 Web 的「一键自净」明确二次确认弹窗后，请求体补充 `verifiedHumanAction: true`。
  2. 为 `scanEchoHygiene` / `purifyEchoHygiene` 增加 `beforeRowId` 游标分页（或后台增量游标扫描），支持分批遍历全库 61.6 万行，并返回 `nextCursorRowId` 与扫描覆盖进度。

#### [F-11 · P1] 5.08GB 生产库存在实测 7.5s 主线程事件循环卡顿 + 自净同步扫库 + v3.1 只读路由漏鉴权 + GeneVault 生产未接校验器
- **文件路径与行号**：
  - `src/web/echo-query-http.mjs:1699, 1840-1851, 1902-2073`
  - `src/web/server.mjs:2751-2759`
  - `src/organs/echo-live.mjs:675`
- **复现证据**：
  - 本机生产库 `data/meta.sqlite` 体积达 **5.08 GB**；`data/loop-stall.log` 实测记录显示主进程在 `phase: "echo-live"` 出现 **`stallMs: 7498`（7.5 秒事件循环卡死）**，另有多次 1.4s~1.7s 卡顿。
  - `echo-query-http.mjs:1938, 1963, 1982`（`hygiene/scan`、`hygiene/purify`、`hygiene/restore`）直接在 HTTP 主线程同步执行 `db.prepare(...).all(20000)` + 逐行正则分类与 `BEGIN IMMEDIATE` 写事务，在 5GB 库上会进一步放大事件循环阻塞并与 `echo-live` 竞争写锁。
  - `echo-query-http.mjs:1902`（`GET /api/echo/v31/overview`）、`1994`（`GET /api/echo/v31/conditions`）、`2030`（`GET /api/echo/v31/blindspots`）、`2058`（`GET /api/echo/embedder/status`）未调用 `checkAuth`，与同文件 `GET /api/echo/hybrid-search`（第 839 行）及 `GET /api/echo/vault/*`（第 1759 行）的鉴权策略不一致，使盲区样本与规则对本机无 token 进程裸露。
  - `server.mjs:2751-2759` 挂载 `handleEchoQueryHttp` 时未注入 `verifyVaultApproval`、`vaultTicketSecret`、`verifyDarwinApproval`、`darwinReleaseEvaluation`，导致 `POST /api/echo/vault/approve` 在生产 Core 中恒定因 `TICKET_VERIFIER_REQUIRED` 拒绝（虽 fail-closed 安全，但审批闭环不可用）。
- **修复方案**：
  1. 排查 `echo-live.mjs` 同步 SQL / 大 JSON 序列化路径，将大库扫描与 `hygiene/scan|purify|restore` 下沉至独立 `worker_threads`（复用 `echo-query-worker.mjs` 架构）并接入 `acquireMetaWriteLock`。
  2. 为 `v31/overview`、`v31/conditions`、`v31/blindspots`、`embedder/status` 补齐 `checkAuth`（或明确只读安全策略）。
  3. 在 `server.mjs:2751` 按生产配置注入本地审批票据校验器，打通 GeneVault 受控激活闭环。

#### [F-20 · P2] 生产环境 `echo-sentinel` 长期 `UNCONFIGURED` 且 `_echo-integrity.json` 停滞
- **文件路径与行号**：`data/echo-sentinel.json`、`data/_echo-integrity.json`
- **复现证据**：生产 `data/echo-sentinel.json` 报 `code: "UNCONFIGURED"`（提示未配置 `integrations.echoDoctorPath`），`_echo-integrity.json` 的记录仍停留在早期 46,536 词快照，与当前 61.6 万行库规模脱节。
- **修复方案**：自动发现内置 `tools/echo-doctor.mjs` 作为默认 `echoDoctorPath`（无需用户手工配置），并在增量同步后定期异步刷新轻量完整性摘要。

---

### 域 4：换气 v3 虚拟内存与 1M 上下文 Prefix Cache

#### [F-12 · P1] `POST /api/context/huanqi` 传参名 `compactRatio` 与 `compactNativeSession` 的 `ratio` 错位
- **文件路径与行号**：`src/web/routes/huanqi-routes.mjs:186-207`、`src/agent/context-manager.mjs:1769-1782`
- **复现证据**：
  - `huanqi-routes.mjs:200-207` 调用：
    ```js
    const cRes = compactNativeSession({
      store, sessionId, reason: ..., keepTailFrames, compactRatio, force: ...
    });
    ```
  - `context-manager.mjs:1774` 的真实解构参数是 `ratio = DEFAULT_CONTEXT_MANAGER_OPTS.compactRatio`（根本不识别 `compactRatio`！对比同文件第 3152 行自动压缩传的是 `ratio: compactRatio`）。
  - 同时 `huanqi-routes.mjs:200` 未传入 `budgetTokens`，导致手动换气时无法使用当前模型（如 1M / 128K）的有效预算参与压缩计划计算。
- **修复方案**：将 `huanqi-routes.mjs:205` 改为 `ratio: compactRatio` 并传入解析后的 `budgetTokens`；同时在 `compactNativeSession` / `compactNativeSessionAsync` 中增加 `ratio = compactRatio ?? DEFAULT_CONTEXT_MANAGER_OPTS.compactRatio` 向后兼容兜底。

#### [F-13 · P1] `loop.__lastBudget` 全局单槽位导致多会话并发水位串台 & `/api/context/vitals` 未按会话模型算窗口
- **文件路径与行号**：`src/agent/loop.mjs:843-844, 2472-2485`、`src/web/routes/huanqi-routes.mjs:52, 89-91`
- **复现证据**：
  - `loop.mjs:2472, 2485` 将最新预算写入实例单字段 `this.__lastBudget` 和 `this.__budgetSession = sessionId`。
  - 当会话 A 与会话 B 并发运行回合时，B 覆写 `__lastBudget` 后，前端查询 `GET /api/context/vitals?session=A` 时 `loop.__budgetSession === targetSid` 失效，立刻退回粗略静态估算；更严重的是 `huanqi-routes.mjs:52` 在无 `liveBudget` 时调用 `resolveEffectiveContextWindow({ config, llm })` **未传入该会话的 `sessionModelConfig`（`providerId` / `modelId`）**，如果该会话切到了不同窗口大小的模型（如 128K vs 1M），肺活量进度条会直接算错分母。
- **修复方案**：
  1. 将 `loop.__lastBudget` 改造为有界 `Map<sessionId, budgetSnap>`（如 `this.__sessionBudgets`，上限 64 条 LRU）。
  2. `huanqi-routes.mjs:52` 先通过 `loop.getSessionModelConfig(targetSid)` 解析该会话的 `providerId` / `modelId` 再传给 `resolveEffectiveContextWindow`。

#### [F-21 · P2] `computeEffectiveContextBudget` 对用户显式 `safetyMargin` 强行封顶于 4096
- **文件路径与行号**：`src/llm/context-window.mjs:288-290`
- **复现证据**：
  ```js
  const margin = hasExplicitMargin
    ? Math.min(Math.floor(win * 0.20), Math.min(DEFAULT_SAFETY_MARGIN, Math.floor(Number(safetyMargin))))
    : Math.min(Math.floor(win * 0.05), DEFAULT_SAFETY_MARGIN);
  ```
  当用户在 1M 窗口下显式配置大于 `4096` 的 `safetyMargin`（例如 `16384`）时，内层 `Math.min(DEFAULT_SAFETY_MARGIN, ...)` 会把它静默压回 `4096`。
- **修复方案**：显式配置分支移除 `DEFAULT_SAFETY_MARGIN` 上限，仅保留 `Math.min(Math.floor(win * 0.20), Math.floor(Number(safetyMargin)))` 防过界保护。

---

### 域 5：Harnesses 多会话、模型切换、工作区与按需 PTC

#### [F-14 · P1] `coder-tools.mjs` 5 个原生编码工具把 `workspace` 闭包死锁在启动目录，忽略 `ctx.workspace`
- **文件路径与行号**：`src/harness/coder-tools.mjs:440-475`（对比 `src/agent/loop.mjs:1869`、`src/tools/builtin.mjs:74-78`、`src/tools/jobs.mjs:77`）
- **复现证据**：
  - `loop.mjs:1869` 在工具执行上下文中已透传 `workspace: effectiveWorkspace`；`builtin.mjs:77-78`（`read_file`/`write_file`/`run_shell`）和 `jobs.mjs:77` 均优先使用 `ctx.workspace`。
  - 但 `coder-tools.mjs:445-448` 注册的 5 个核心编码工具（`patch_file`、`grep_files`、`glob_files`、`read_file_range`、`workspace_status`）在注册时就将 `wsAbs` 闭合为 Core 启动时的全局 `workspace`，且各工具 `handler` 均未读取第二个参数 `ctx`。
  - **影响**：用户新建或切换会话到另一工作区目录后，模型用 `read_file` 能读到新目录文件，随后调用 `patch_file` / `grep_files` / `glob_files` / `read_file_range` / `workspace_status` 时会被 `assertSafeWorkspacePath` 误判越界拒绝，或直接扫到旧的全局工作区目录。
- **修复方案**：为 `coder-tools.mjs` 的 5 个工具 handler 统一接收 `(args, ctx)`，通过辅助函数 `resolveWs(ctx)` 优先采用 `ctx?.workspace`（回落默认 `wsAbs`）动态计算 `safePath` 与 `toRel`。

#### [F-15 · P1] 会话级 Preset 与按需 PTC 开关未持久化；`runTurn` 忽略 `setSessionModelConfig` 拒绝回执
- **文件路径与行号**：`src/harness/session-runtime.mjs:164-206, 243-272, 628-643`
- **复现证据**：
  - PR #61 为 `sessionModelConfigs` 实现了 `session-model-configs.json` 原子持久化，但紧邻的 `sessionPresets`（第 205 行，存放会话级 Preset 与按需 PTC 开关 `ptcEnabled`）仍是纯内存 `Map`，Core 重启后全部重置回默认 Preset 与关闭态。
  - `session-runtime.mjs:632-637` 在 `runTurn` 里调用 `setSessionModelConfig(sid, ...)` 时未检查返回值：若调用方传入未配置 API Key 的 `provider`，`setSessionModelConfig` 按 P0-4 防空切换返回 `{ ok: false, code: 'PROVIDER_UNCONFIGURED' }`，但 `runTurn` 仍继续取第 639 行的 `rawTurnProvider` 透传进 `loop.turn`，绕过了 P0-4 防护。
  - 另：`persistSessionModelConfigs`（第 198 行）静默吞掉写盘异常，未记录任何日志。
- **修复方案**：
  1. 为 `sessionPresets` 补齐 `<dataDir>/session-presets.json` 原子持久化（遵循只读模式与启动加载）。
  2. `runTurn` 检查 `setSessionModelConfig` 返回值，若 `!res.ok` 立即中止并向上返回错误；`persistSessionModelConfigs` 在 `catch` 中记录警告日志。

#### [F-16 · P1] 更新触发退出（`ExitDesktopForUpdate`）未强制停止托管 Core，关闭「关窗停 Core」时更新脚本被旧 Core 占锁
- **文件路径与行号**：`native/agent-soul-desktop/src/main.rs:4183-4195, 13027-13034`、`src/web/update-checker.mjs:300-320`
- **复现证据**：
  - `main.rs:4183-4195` 处理 `UpdateUiAction::ExitDesktopForUpdate` 时仅设 `self.allow_close = true` 并关闭窗口，**没有**将 `self.lifecycle.stop_on_exit` 临时置为 `true`。
  - 若用户此前在底栏取消勾选「关窗停 Core」（PR #62 偏好持久化为 `false`），`on_exit()`（`13028-13033` 行）会执行 `detach_on_exit()` 让旧 Core 继续常驻后台。
  - 随后的便携版更新脚本 `apply-portable-update.ps1` 会卡满 30 秒等待 `$corePid` 退出，随后在旧 Core 仍占用文件与 7310 端口的情况下强行替换并拉起新版 Desktop，导致新版 Desktop 接管到旧 Core 进程或更新失败。
- **修复方案**：在 `UpdateUiAction::ExitDesktopForUpdate` 分支设置一个临时标志（如 `self.force_stop_core_for_update = true`，不覆盖用户持久化的 `stop_core_on_exit` 偏好），在 `on_exit()` 中当 `self.lifecycle.stop_on_exit || self.force_stop_core_for_update` 时强制优雅关闭托管 Core。

---

### 域 6：双轨同仓自更新（`ASstable` vs `v4main`）与 PR #59 安装器拉起

#### [F-07 · P0] 双轨更新通道切换断链 + 稳定轨单条 `/releases/latest` 脆弱 + PR #59 Windows 安装器 UAC 提权失败被静默吞掉
- **文件路径与行号**：
  - `src/web/update-checker.mjs:528-565, 629-646, 723-744, 1029-1052`
  - `src/web/server.mjs:1390, 2662-2687`
  - `native/agent-soul-desktop/src/api.rs:5454-5540`
  - `native/agent-soul-desktop/src/update_ui.rs:288-305`
- **复现证据**：
  1. **通道切换前后端断链**：
     - `server.mjs:1390` 创建 `updateChecker` 未传入 `config.update?.channel`；`server.mjs:2662-2666` 处理 `GET /api/update/check` 未读取 `channel` 参数，直接调 `updateChecker.checkUpdate({ force })`。
     - `update-checker.mjs:723, 736` 的 `startDownload({ version, assetKind })` **未接收 `updateChannel` 参数**，固定读取 `opts.updateChannel || process.env.AGENT_SOUL_UPDATE_CHANNEL || 'stable'`。若通过通道参数检测到 `preview` 更新，下载时仍去查 `stable` 缓存导致版本号/资产不匹配而失败。
     - Desktop `api.rs:5460` 与 `update_ui.rs` 仅反序列化 `updateChannel` 用于展示，缺少切换 `stable` / `preview` 的 UI 控件与参数透传。
  2. **稳定轨单条 `/releases/latest` 过滤脆弱**：
     - `update-checker.mjs:535-537` 仅在 `channel === 'preview'` 时把 `/releases/latest` 改写为 `/releases?per_page=100` 拉列表；`stable` 轨仍只拉单条 `/releases/latest`，却在 `549` 行强校验 `release.prerelease === false && target === 'asstable'`。
     - 同仓一旦存在 `target_commitish` 为 `v4main`/默认分支/commit SHA 的最新非 prerelease，`/releases/latest` 只返回那一条并被 `549` 行过滤为 `null`，导致整个 `stable` 通道报错「没有找到属于 stable 通道的正式发行版」，即便历史列表中存在有效 `ASstable` 发行版也无法选出。
  3. **PR #59 Windows `.exe` 安装器拉起 UAC 提权静默失败 & Web 端假绿**：
     - `update-checker.mjs:1033` 刻意跳过 `process.platform === 'win32'`，把 `.exe` 拉起责任完全交给 Desktop。在浏览器 Web UI 点击应用 `.exe` 更新时，Core 返回 HTTP 200 `{ ok: true, shouldExitDesktop: true, message: '即将静默安装更新并自动重启…' }`，但**双方均未启动安装器**（100% 假绿）。
     - Desktop 侧 `update_ui.rs:298-300` 使用 `std::process::Command::new(path).args(["/SILENT", "/CLOSEAPPLICATIONS"]).spawn()` 并用 `let _ =` 丢弃错误。在 Windows 下，Inno Setup 安装到 `Program Files` 等需要管理员权限的安装包带 UAC 清单，`CreateProcess` 在非管理员进程中必然返回 `os error 740 (ERROR_ELEVATION_REQUIRED)`，错误被吞掉后 Desktop 立即触发 `ExitDesktopForUpdate` 退出，用户看到窗口直接关闭而安装器从未弹出。
- **修复方案**：
  1. `update-checker.mjs:535` 对 `stable` 与 `preview` 双轨统一在默认官方 URL 下拉取 `/releases?per_page=30`（或 `/releases/latest` 不匹配 `ASstable` 时自动回退 `/releases?per_page=30`），按 `releaseMatchesChannel` 过滤后取最高 SemVer。
  2. `checkUpdate` / `startDownload` / `server.mjs` 打通 `updateChannel` 参数与 `config.update.channel` 持久化配置，并在 Desktop 更新卡片/设置页提供「稳定版（ASstable） / 预览版（v4main）」切换控件。
  3. `update_ui.rs:298` 在 Windows 上禁止吞错：若 `Command::new(path).spawn()` 返回 `ERROR_ELEVATION_REQUIRED (740)`，改用 Win32 `ShellExecuteW`（`lpOperation = "open"` 或 `"runas"`，不经 PowerShell/cmd 字符串拼接）拉起安装器；若仍失败则**取消** `ExitDesktopForUpdate` 并弹出清晰错误 Toast + 引导打开更新目录。
  4. `POST /api/update/apply` 区分调用端（如前端显式传 `launcher: 'desktop'` 时由 Desktop 拉起；否则在 Web 端调用时由 Core 经安全 `spawnProcess` 直接启动或明确返回提示下载目录打开，避免假绿）。

---

### 域 7：Web `shell.html` 图片粘贴与核心 API 安全门禁

#### [F-17 · P1] `shell.html` 历史会话丢图 + 前后端图片校验/字段错位 + 发送失败遗留幽灵气泡
- **文件路径与行号**：
  - `src/web/shell.html:2952, 3057-3091, 3593-3678`
  - `src/web/server.mjs:291-343, 5182-5228`
- **复现证据**：
  1. **历史会话重开完全丢失图片**：`server.mjs:5226` 已把 `images: [{ mediaType, data }]`（裸 base64）持久化到 `frames.jsonl`，但 `shell.html:2952` 回放历史帧时仅调用 `appendUserMsg(f.text || '', stamp(f))`，未传入 `f.images`；且 `appendUserMsg` 直接把 `im.data` 赋给 `<img src>`，面对历史帧里的裸 base64 需补拼 `data:${im.mediaType};base64,${im.data}`。
  2. **客户端与服务端校验及字段错位**：
     - 客户端 `shell.html:3593-3594, 3650` 允许 `6 张 × 4 MiB = 24 MiB` 且放行一切 `image/*`（如 `bmp`/`svg+xml`/`avif`/`heic`），无总大小限制；
     - 服务端 `server.mjs:295-339` 仅允许 `png/jpeg/gif/webp` 且总解码上限为 **12 MiB**（`readBody` 请求体硬上限为 **16 MiB**，4 张 3.5MB 图 base64 后超 18.6MB 直接 413 失败）。
     - `shell.html:3074` 传字段名 `mimeType`，而 `server.mjs:306` 仅读 `item.mediaType || item.media_type`（目前靠 `data:` 前缀兜底掩盖了错位，一旦改传裸 base64 将全部按 `image/png` 校验失败）。
  3. **发送失败遗留幽灵消息气泡**：`shell.html:3058` 在 `fetch('/api/turn')` 之前就先执行 `appendUserMsg(...)` 写入 DOM，当服务端返回 400/413/409 时未移除该失败气泡（同时 `pendingImages` 未清空），用户修正后重发会出现重复幽灵气泡。
- **修复方案**：
  1. `shell.html:2952` 回放历史帧时传入归一化后的 `f.images`（若 `data` 不带 `data:` 前缀则按 `im.mediaType || 'image/png'` 拼接 Data URI）。
  2. 前端同步服务端白名单（`image/png`, `image/jpeg`, `image/gif`, `image/webp`）与 12 MiB 总大小上限校验，并将上传字段名统一为 `mediaType`（同时在 `server.mjs:306` 兼容 `item.mimeType`）。
  3. 当 `fetch('/api/turn')` 返回非 2xx 错误时，移除/标记刚才预插的失败气泡（或改为收到 200 响应后再固化气泡），杜绝重发叠影。

#### [F-09 · P1] 核心 API 安全门禁与 `write-manifest.mjs` 路由漂移
- **文件路径与行号**：`src/security/write-manifest.mjs:362-475, 705-780`、`src/web/auth.mjs:172-203`、`src/web/server.mjs:1847-1953`
- **复现证据**：
  - `write-manifest.mjs` 完整登记了 Wave 6.5 的 `/api/dev-account/*`，但**遗漏了 v4.1 新增的全部 12 条路由**：
    - 写路由漏登记：`POST /api/dev/messages`、`POST /api/dev/debug/export`、`POST /api/plugins/install`、`POST /api/plugins/uninstall`、`POST /api/plugins/reload`；
    - 读路由漏登记：`/api/dev/feed`、`/api/dev/messages`、`/api/dev/debug/status`、`/api/dev/debug/probe`、`/api/dev/gh/status`、`/api/dev/gh/guide`、`/api/plugins/catalog`。
  - 在 `AGENT_SOUL_READONLY=1` 时，`POST /api/dev/debug/export`（只读脱敏诊断包预览）因未登记于 `HTTP_CONTROL_ROUTES` / `HTTP_WRITE_ROUTES` 会被外层 `classifyHttp` 判 `unknown` 直接 403 拒绝。
  - `auth.mjs` 的 `needsAuth()` 漏掉了 `/api/dev/*` 与 `/api/dev-account/*` 的外层全局写鉴权拦截，破坏了 `auth.mjs:74`「外层 + 路由双层兜底」防线。
- **修复方案**：
  1. 在 `write-manifest.mjs` 补齐上述 5 条写/控制路由与 7 条只读路由（将 `POST /api/dev/debug/export` 评估归入只读控制或明确标注只读策略）。
  2. 在 `auth.mjs:needsAuth` 中补充：
     ```js
     if ((p === '/api/dev' || p.indexOf('/api/dev/') === 0) && isWriteMethod(m)) return true;
     if ((p === '/api/dev-account' || p.indexOf('/api/dev-account/') === 0) && isWriteMethod(m)) return true;
     ```
  3. 补充自动化契约测试，断言 `server.mjs` 挂载的所有子路由集合均被 `write-manifest.mjs` 与 `auth.mjs` 覆盖。

#### [F-22 · P2] `shell.html` 粘贴与选图交互打磨
- **文件路径与行号**：`src/web/shell.html:1398, 3655, 3690-3706`
- **复现证据**：
  - 粘贴图文混排内容时，因 `images.length > 0` 触发 `event.preventDefault()`，同时把剪贴板中的纯文本吞掉；
  - 粘贴与待发栏哈希相同的图片时 `seen.has(key)` 直接 `continue`，无 Toast 提示；
  - 选图按钮文本为英文 `Images`（`shell.html:1398`），与全页中文风格不一致。
- **修复方案**：检测 `data.getData('text/plain')` 非空时不吞文本或同步插入光标处；去重命中时弹出轻量提示「该图片已在待发送列表中」；按钮文案统一为中文「图片」。

---

## 三、修复优先级建议（Roadmap）

1. **第一批（立即阻断修复 · P0 全清）**：
   - `F-01`（接入真实 `gh` 探测）+ `F-02`（补齐 DPAPI SecretStore 与邮箱激活闭环）+ `F-03`/`F-04`（Desktop Dev Hub & Marketplace 结果渲染、Toast、开发者模式开关与 403 状态回滚）+ `F-05`（解耦离线/吊销卸载与真实状态码）；
   - `F-06`（修复 Rust AuraBot `ws_online` 从 `Meta` 心跳与定时 `get_login_info()` 自愈，彻底消除灵犀误报离线）；
   - `F-07`（修复双轨 `channel` 全链路、`stable` 轨列表过滤、Windows UAC 740 `ShellExecuteW` 提权拉起与 Web 端应用假绿）。
2. **第二批（核心稳定性与前后端契约对齐 · P1 全清）**：
   - `F-12`（`/api/context/huanqi` `ratio` 参数对齐）+ `F-13`（`loop.__sessionBudgets` 多会话隔离）+ `F-14`（`coder-tools.mjs` 响应 `ctx.workspace`）+ `F-15`（`sessionPresets` 持久化 & `runTurn` 校验）+ `F-16`（更新退出强制停托管 Core）；
   - `F-10`/`F-11`（ECHO v3.1 `verifiedHumanAction` 补传、61.6 万行分批游标扫描、Worker 化解除 7.5s 主线程卡顿、v3.1 鉴权统一）；
   - `F-08`/`F-09`/`F-17`（探针变量修复、`write-manifest` / `auth` 双层门禁补齐、`shell.html` 历史图片回放与校验对齐）。
3. **第三批（体验打磨 · P2）**：`F-18` ~ `F-22`。
