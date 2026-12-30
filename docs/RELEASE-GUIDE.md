# 启动、发布打包与自检验证指南

> 本文档面向本地部署、打包发版与回归测试维护者，汇集了启动脚本避坑、本机部署、分发包构建、GitHub Release 上传与两类测试工具的使用说明。

---

## 一、桌面端与 Core 启动说明

### 默认主程序

自 `v1.6.0` 起，纯 Rust 原生 GPU 桌面端 **`AgentSoulNative.exe`** 已升格为默认安装主程序（传统的 `AgentSoul.exe` 保留作为回退壳）。

- **必须以当前登录用户身份启动**：API Key 默认通过 Windows DPAPI 加密存储在 `config.json` 关联凭据中，`SYSTEM` 服务身份无法解密当前用户的 DPAPI 密文。
- **更新检查开关**：桌面端启动后每 24 小时最多检查一次 GitHub Releases（仅提示、不自动下载或安装）；如需关闭，设置环境变量 `AGENT_SOUL_NO_UPDATE_CHECK=1`。

### 含 OneBot（QQ 通道）的脚本启动

若需要同时连通本地 OneBot 网关，应使用启动脚本而非直接双击裸程序：

```bat
app\<ver>\tools\start-soul.cmd
```

该脚本会从 `<你的OneBot目录>\config\onebot_<botQQ>.json` 读取 `accessToken` 并注入环境变量 `SOUL_ONEBOT_WS_TOKEN` 后再启动 Core 与界面。缺少该环境变量时，Core 与界面可正常运行，但 QQ 通道无法鉴权连上。

> **Windows `cmd` + PowerShell 避坑记录（供后续维护启动脚本参考）**：
> 在 `.cmd` 中用 `for /f` 调 PowerShell 提取 JSON 字段时，曾反复踩中三类语法坑：① 缺少 `usebackq` 与反引号导致括号被当成文件名；② 在 PowerShell 语句中使用 `$var` 被 `cmd` 误解析或截断；③ 在双引号内使用 `^|`（`^` 在双引号内不是转义符，会原样传给 PowerShell 报错）。
> 经实测验证的正确写法如下（直接取属性、不经 `$` 变量、双引号内用纯 `|`）：
> ```bat
> for /f "usebackq delims=" %%a in (`powershell -NoProfile -Command "(Get-Content '%CFG%' -Raw | ConvertFrom-Json).networks.wsServers[0].accessToken"`) do set "SOUL_ONEBOT_WS_TOKEN=%%a"
> ```

### 从外部宿主会话中后台拉起（避免随回合被回收）

在部分宿主会话（如 DSH）中直接调用 `Start-Process` 启动子进程，回合结束时可能被进程树连带收割。需要跨回合常驻时，可通过 WMI / CIM 创建独立进程（双层双引号用于兼容带空格的路径）：

```powershell
$res = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{
  CommandLine      = 'cmd.exe /c ""<绝对路径>\start-soul.cmd""'
  CurrentDirectory = '<安装根目录>'
}
```

### 启动就绪三条验证判据

```powershell
# 1. 桌面端进程存活（默认 AgentSoulNative，传统壳为 AgentSoul）
Get-Process AgentSoulNative -ErrorAction SilentlyContinue
# 2. HTTP 面板端口 7310 处于监听态
Get-NetTCPConnection -LocalPort 7310 -State Listen
# 3. 健康检查接口返回 200（同时核对 llmReady 与 llmUsable）
Invoke-WebRequest http://127.0.0.1:7310/api/health -UseBasicParsing
```

> **端口辨析**：`3002`（OneBot HTTP）与 `3003`（OneBot WS）由外部 **OneBot 网关** 监听，而非 AgentSoul 自身监听。这两个端口未监听代表 OneBot 网关未启动。

---

## 二、本机生产部署与产出分发包

开发默认走 `v4main` 预览线。稳定发行只从 `ASstable` 提供。预览与稳定的标签、制品名、GitHub 的 prerelease 字段、下载页和更新器都要对应。官网没有可用的新预览时，应显示源码入口。Android 用独立的正式 APK 版本和摘要。

日常调试先用 `npm run preview:check`。需要核对打包清单时用 `npm run preview:payload`。正式打包仅收 Git 跟踪的业务文件与受控构建产物。未跟踪的导入依赖会导致干净环境缺件。详见[预览开发手册](preview-development.md)。

### 1. 部署到本机生产目录

```bash
node tools/release.mjs --dry
node tools/release.mjs --to=X.Y.Z-preview.N
```

将示例版本替换为已核对的实际预览号。第一条只预演，第二条会写入本机安装目录和源码版本。打包工具先将 `src/`、`tools/`、`sql/`、`seed/`、`plugins/` 等白名单载荷复制到 `app/<ver>/` → 写入 `VERSION.txt` → 逐文件一致性校验 → 切换 `app/current.txt`。若校验失败，脚本会自动将 `current.txt` 回滚至上一版本。

### 2. 构建分发包（`dist/`）

> **顺序提醒**：`make-dist.mjs` 的载荷来源是**已部署的生产 `app/<ver>/`**（以及 git 跟踪的 `plugins/` 与公开 `assets/v22/` 视觉资产），因此顺序必须是先运行 `release.mjs`（与 Rust 二进制构建），再运行 `make-dist.mjs`。

```bash
node tools/make-dist.mjs            # 构建 + 隐私/路径/ZIP 门禁自检
node tools/make-dist.mjs --verify   # 构建 + 安装 → 运行 → 卸载端到端验证
```

构建完成后会在 `dist/` 生成以下产物（及对应的 `SHA256SUMS-<ver>.txt`）：

| 产物 | 说明 |
|---|---|
| `AgentSoul-Setup-<ver>.exe` | Windows 图形安装向导（无需管理员权限，默认装至 `%LOCALAPPDATA%\Programs\AgentSoul`；原地升级与卸载**均保留** `config.json` 与 `data/`） |
| `AgentSoul-<ver>-portable.zip` | 解压即用便携包：含原生桌面端、`bin/agent-soul-kernel.exe`、内嵌 Node 运行时、`models/` 本地向量模型、`app/<ver>/`、公开旗舰主题底图与默认 `.microrig` 活体资产（POSIX `/` 分隔符 ZIP） |
| `AgentSoul-<ver>-htmlpatch.zip` | 轻量化 Web 界面增量补丁包（仅替换 Web 前端文件） |

### 3. 发布到 GitHub Releases

下列命令仅在本机检查发布计划。预览采用 `-Channel preview` 和预发布标签。通过晋级验收后才使用 `-Channel stable` 和无后缀的正式版本。准备好目标分支、标签、制品和独立验收记录，并取得发行授权后，才可以移除 `-PlanOnly`。只需核对计划时不需要任何凭据。

```powershell
.\tools\publish-release.ps1 `
  -Channel preview -PlanOnly `
  -Tag v<ver> `
  -NotesFile .\docs\releases\release-notes-<ver>.md `
  -Title "AgentSoul v<ver>" `
  -Files @(
    "dist\AgentSoul-Setup-<ver>.exe",
    "dist\AgentSoul-<ver>-portable.zip",
    "dist\AgentSoul-<ver>-htmlpatch.zip",
    "dist\SHA256SUMS-<ver>.txt"
  )
```

> **发版脚本两点注意事项**：
> 1. **`-Replace` 参数**：默认行为是「同名附件已存在则跳过」，避免误覆盖线上包；若发现已上传附件有误需重传，必须显式传入 `-Replace`（仅删除同名旧附件再上传新文件）。
> 2. **编码格式**：`tools/publish-release.ps1` 需保持 **UTF-8 with BOM**。Windows PowerShell 5.1 默认按本地 ANSI 读取无 BOM 文件，含中文注释/字符串的脚本若丢失 BOM 会导致语法解析失败。

---

## 三、自检与验证工具分类

仓库内的自动化验证分为两大类，使用场景与依赖条件不同，不要混跑：

| 类型 / 命令 | 运行前提 | 纳入全量自检？ | 说明 |
|---|---|---|---|
| `npm test` (`test/*.test.mjs`) | 任何干净环境（Node >= 22） | 是 | 单元、集成、打包策略、版本一致性与安全契约测试 |
| `tools/*-selftest.mjs` | 任何干净环境（部分需先构建 Rust 内核） | 是（`run-all-selftests.mjs`） | 模块级自检套件 |
| `tools/verify-*.mjs` | 需本机真实数据或已产出分发包 | 否（发版前手动执行） | 真实装包/性能/载荷闭环验证（装包类脚本会在 `%TEMP%` 安装并卸载） |

### 常用维护工具清单

```text
tools/run-all-selftests.mjs     独立进程运行全部 *-selftest.mjs（带单条超时与 summary.json 落盘）
tools/rescan-selftests.mjs      重扫测试日志，仅按断言文本判红（不盲信 exit code）
tools/verify-dead-paths.mjs     发版前死路径检查（核对库路径单一真相源与配置一致性）
tools/verify-six-layers.mjs     装包 → 执行 bootstrapDataRoot → 逐层核对 L0–L5 初始化
tools/verify-embed-in-pkg.mjs   装包 → 用包内 Node 与本地模型真实执行一次 embedding
tools/verify-setup.mjs          安装 → 启动运行 → 卸载全链路端到端验证
tools/verify-portable.mjs       便携包解压 → 启动 → HTTP 接口响应验证
tools/verify-echo-perf.mjs      ECHO 检索性能基准（含新旧路径逐条结果比对）
tools/verify-payload.mjs        分发载荷与开发源逐文件一致性校验（由 release.mjs 调用）
```

> `verify-*` 脚本存在的意义在于防范「文件在 ≠ 真正能跑」：模型目录差一层或配置文件漏字段都不会在打包时报错，唯有在干净环境真实装起、跑通接口与推理才能作为发版依据。
