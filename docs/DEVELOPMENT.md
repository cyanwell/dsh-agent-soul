# 开发与发布手册

> 自 README 原样迁出（2026-12-02）：本机生产部署、打包、发布、自检，以及启动脚本的踩坑记录。
> 使用说明见 README.md。

## 目录结构

```
src/
  index.mjs          入口（起 core、界面、控制通道）
  agent/             换气判据（process-guard / decl-window / huanqi-intervene）
  organs/            器官（autonomy / compaction / context / huanqi / ledger / waker / lead-target）
  adapters/          宿主适配（host-sessions / context-http / host-scan-http / waker-http）
  web/               界面（7 页 HTML + server.mjs）
  db/                meta.sqlite（会话帧索引 + FTS5）
  session/           会话存储（frames.jsonl）
tools/
  release.mjs        发布（打包 + 切换 + 重启）
  db-sync.mjs        索引增量同步
data/
  sessions/          会话帧
  config 等状态文件
```

---

## 启动脚本的历史（作者本机 QQ 线路）

> ★ 2026-12-02 补注：这一节记录的是**作者本机**的旧启动方式 —— `start-soul.cmd` 读的是作者本机的 OneBot 配置，
> 不随安装包分发。使用者直接双击 `AgentSoul.exe`；要接 QQ 用安装包里的 `bin/start-with-qq.cmd`（见 README「QQ」一节）。
> 下面「正确写法」里把 `'%CFG%'` 直接拼进 PowerShell 命令行，路径里有单引号时会出错；
> `bin/start-with-qq.cmd` 改为经环境变量传路径，并在读之前清掉残留的 `SOUL_ONEBOT_WS_TOKEN`。

```bat
app\<版本>\tools\start-soul.cmd     :: 起 core（会先注入 OneBot token，再启动界面）
```

★ **必须用它启动，不要直接双击 `AgentSoul.exe`。** 那个 `.cmd` 做了一件事：
从 `<你的OneBot目录>\config\onebot_<botQQ>.json` 读 OneBot 的 `accessToken`，
塞进 `SOUL_ONEBOT_WS_TOKEN` 环境变量 —— 少了它，core 能起、界面能开，但 **QQ 那条线连不上**。

### ★ 这个脚本曾经一直是坏的（2026-11-18 修好，写在这里免得以后重踩）

坏掉的那行读 token 的 `for /f`，三个错叠在一起：

| 错 | 症状 |
|---|---|
| `in (powershell ...)` 少了**反引号** | `for /f` 把整个括号当文件名读，不是执行命令 |
| PowerShell 里用了 `$Get-Content` / `$ob.networks` | **`$` 在 cmd 里会被当变量吃掉**，变成 `=Get-Content` / `.networks` |
| 两条语句用 `;` 分隔 | PowerShell 收到的是残破表达式 |

结果 `for /f` 一个字也取不到 → 脚本走到 `if not defined SOUL_ONEBOT_WS_TOKEN` →
**`exit /b 1`，连 `AgentSoul.exe` 都没启动**。

`start-with-onebot.cmd` 里写法基本对（有反引号、直接取 `.networks`），但**管道写成了 `^|`** ——
`^` 在双引号内**不是转义符**，会原样传给 PowerShell，报
`positional parameter cannot be found that accepts argument '^'`。所以它也是坏的。

**正确写法**（两个文件都已改成这个）：

```bat
for /f "usebackq delims=" %%a in (`powershell -NoProfile -Command "(Get-Content '%CFG%' -Raw | ConvertFrom-Json).networks.wsServers[0].accessToken"`) do set "SOUL_ONEBOT_WS_TOKEN=%%a"
```

要点：`usebackq` + **反引号** = 执行命令；双引号内用**纯 `|`**（不加 `^`）；
用 `(Get-Content ...).networks` **直接取属性**，不经过 `$` 变量。

★ 另一个坑：**从 DSH 会话里用 `Start-Process` 起的 AgentSoul 会随回合被收割。**
  要它活过这一轮，用 WMI：

```powershell
$res = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{
  CommandLine = 'cmd.exe /c ""<绝对路径>\start-soul.cmd""'; CurrentDirectory = '<根目录>' }
```

  `cmd.exe /c ""...""` 这层**双引号包法**是必需的 —— 路径带空格时少一层就解析错。

## 装到自己机器上（本机生产）

```bash
node tools/release.mjs --to=1.0.78 --changes="鉴权缺口 + 账本只读 + aurabot 补洞"
```

它会：把 `src/` `tools/` `sql/` `seed/` 复制成 `app/<版本>/` → 写 VERSION.txt → **逐文件校验**
→ 切 `current.txt`。校验不过会自己把 `current.txt` 回滚到上一个版本。

## 产出给人下载的包

```bash
node tools/make-dist.mjs            # 构建 + 自检
node tools/make-dist.mjs --verify   # 构建 + 跑「安装→运行→卸载」端到端验证
```

会产出三个文件（都在 `dist/`）：

| 文件 | 是什么 |
|---|---|
| `AgentSoul-<ver>-portable.zip` | 解压即用：壳 + `runtime/node.exe` + `models/`（向量模型）+ `app/<ver>` + config + workspace（约 91 MB —— 其中 55 MB 是向量模型） |
| `AgentSoul-Setup-<ver>.exe` | 安装器：装到 `%LOCALAPPDATA%\Programs\AgentSoul`，建开始菜单/桌面快捷方式，写**不需要管理员**的卸载项 |
| `AgentSoul-<ver>-htmlpatch.zip` | 只换界面（22 个 `.html/.css/.js`，约 200 KB）—— 已有安装、只想换皮肤时用 |

> ★ 2026-12-02 补注：现在还会多产出三个 —— `AgentSoul-<ver>-core-portable.zip`（不含 Aurabot 的核心便携包）、
> `AgentSoul-<ver>-aurabot-addon.zip`（只含 `app/<ver>/src/aurabot/` 的扩展包，解压到核心版安装目录即补上）、
> `SHA256SUMS-<ver>.txt`（以上全部文件的校验和，第二行写明是否签了名）。配了证书（`AGENT_SOUL_SIGN_THUMBPRINT` 或
> `AGENT_SOUL_SIGN_PFX`）就签自家二进制与最终 Setup；`--require-signing` 时没配证书直接停。
> README 的下载表承诺 Release 页上有这些文件 —— 下面 `publish-release.ps1` 的 `-Files` 要把它们一起列上。

★ **载荷来源是「生产 app/<ver>」**，不是 `dist/AgentSoul/app/` —— 后者是残缺的旧目录。
  所以顺序是：先 `release.mjs` 部署，再 `make-dist.mjs` 打包。

★ 安装器**不删你的数据**：卸载时只清程序文件，`config.json`（含 API Key）与 `data`
  （会话/索引/账本）留在原地，并明确告诉你它们在哪。要彻底清干净自己删这两个即可。

★ 要发到 GitHub：

```bash
tools/publish-release.ps1 -Tag 1.0.78 -NotesFile dist/release-notes-1.0.78.md `
  -Title "AgentSoul v4 1.0.78" `
  -Files @("dist\AgentSoul-Setup-1.0.78.exe","dist\AgentSoul-1.0.78-portable.zip")
# 2026-12-02 起还要带上：-core-portable.zip、-aurabot-addon.zip、-htmlpatch.zip、SHA256SUMS-<ver>.txt
```

★ `-Replace` 是**先删同名旧附件再传新的**。默认行为是「同名就跳过」——
  2026-11-18 踩过：09:44 传的 36 MB 包是坏的（缺向量模型与 seed），修好后重跑这个脚本，
  它把三个附件全跳过了，远端还是那份坏的。要覆盖必须显式 `-Replace`（它只删同名附件）。

★ 这个脚本是 **UTF-8 with BOM**。PowerShell 5.1 按 ANSI 读无 BOM 的 UTF-8，含中文的
  脚本会乱码并整段解析失败（`Unexpected token` 之类）。改它记得保留 BOM。

## 自检与验证工具

```
tools/run-all-selftests.mjs     跑全部 *-selftest.mjs（独立进程 + 单条超时 + 进度落 summary.json）
tools/rescan-selftests.mjs      重扫日志、只按断言文本判红（**不信 exit code**）
tools/verify-six-layers.mjs     装包 → 跑 bootstrapDataRoot → 逐层核对 L0–L5 真的建出来了
tools/verify-embed-in-pkg.mjs   装包 → 用装好的 node+模型真跑一次 embedding（不是「文件在」）
tools/verify-setup.mjs          安装 → 运行 → 卸载 全链路
tools/verify-portable.mjs       解压 → 启动 → HTTP 响应
tools/verify-echo-perf.mjs      检索性能基准（含新旧实现逐条比对）
tools/verify-payload.mjs        载荷与 dev 源逐文件一致（release.mjs 内部调用）
```

★ 分成两类，别混：

| 前缀 | 谁能跑 | 进 run-all 吗 |
|---|---|---|
| `*-selftest.mjs` | 任何环境 | 是 |
| `verify-*` | 要真生产数据 / 要真装包 | 否（手动跑；装包那三个会往 `%TEMP%` 装一份再卸掉） |

★ `verify-*` 存在的理由：这一版踩的坑全是「文件在 ≠ 能用」——
  模型差一层路径、seed 差一个 PARTS 条目，两个都不报错。
  所以验证必须问「装上之后能不能用」，不能只问「文件在不在」。

