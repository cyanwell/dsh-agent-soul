# DesktopCanvas 3.7.0 伴侣隔离边界说明

> 本目录 `companions/desktop-canvas/` 为 **DesktopCanvas 3.7.0（适配 AgentSoul 4.6.1）** 的独立伴侣集成区。
> **严禁**将其中的 WinForms C# 壳或无头浏览器渲染管线合入 Rust 原生桌面端 `native/agent-soul-desktop/` 或 `src/` 核心后端。

## 1. 保留并可复用的资产与协议适配器

- **ACP v1 回环配对适配器**（fail-closed：仅连接 `127.0.0.1`，权限询问交回 PC 端确认）：
  - `app/acp_adapter.py`
  - `app/soul_pair.py`
  - `app/port.py`
  - `app/host_routes.py`
- **声明式主题 / 皮肤 / 卡片契约资产**（可供 `agentsoul-assets` 后续抽取）：
  - `app/themes.json`、`app/themes.py`
  - `app/skins/*.json`
  - `app/modules/*.json`
  - `app/assets/*/*.png`（5 槽贴图契约：`frame` / `paper` / `rule` / `scene` / `stamp`）
  - `app/glyphs/`（注意：仓库根 `.gitignore` 忽略 `*.zip`，如需离线笔迹字库请保留本机 `app/glyphs/hanzi.zip`）
  - `app/gallery.html`
- **开发 SDK / 文档 / 离线测试**：
  - `sdk/`、`tests/`、`API.md`、`README.md`、`THIRD_PARTY.md`、`SHA256SUMS`

## 2. 明确隔离在 Rust 原生桌面端之外的非原生组件

以下组件仅留存于本独立伴侣目录（保留内部相对路径以便伴侣自身校验/独立运行），**明确禁止进入 `native/` Rust 客户端**：

| 路径 | 类型 | 隔离原因 |
| :--- | :--- | :--- |
| `source/`（`Start.cs`、`input/*.cs`、`stage/*.cs`） | WinForms C# 桌面壳源码 | 非 Rust 原生界面，与零 WebView GPUI / Rust 桌面演进路线正交 |
| `DesktopCanvas.exe`、`app/CanvasComposer.exe`、`app/CanvasPreview.exe`、`app/CanvasStage.exe` | 预编译 Windows 可执行文件 | **未随本次合并入库**（遵循仓库 `*.exe` 忽略与二进制隔离红线） |
| `app/visual_worker.py`、`app/visual/`（含 D3/Plot 离线/交互 HTML 与 vendor） | 无头浏览器图表渲染管线 | 依赖外部 Node.js + Chrome/Edge 无头进程树，严禁进入 Rust 原生桌面端 |

## 3. AgentSoul 4.6.1+ 端口与 `remoteAcp` 对齐说明

- `app/soul_pair.py` 默认读取环境变量 `CANVAS_SOUL_PORT`，未设置时默认端口为 **`8898`**。
- 本机 AgentSoul `config.json` 中 `chat.port` 当前配置为 **`8901`**。
- 启动配对或设置环境变量时请显式对齐端口，例如：
  - 配对脚本输入端口：`8901`（或将 `CANVAS_SOUL_PORT` 设为 `8901`）
  - WebSocket 地址：`ws://127.0.0.1:8901/api/acp/ws`
  - 同时确认 AgentSoul 侧已开启 **`remoteAcp`** 并通过 `POST /api/pair` 完成一次性 6 位配对码授权（设备凭据由 Windows DPAPI 保护）。
