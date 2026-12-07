# AgentSoul 2.4.0

> **七曜旗舰全站换骨 · 三栏无框活体舞台 · L2 景深内核诊断 · `.microrig` v2 活体引擎**  
> 发布日期：2026-12-07

---

## 本次核心升级

### 1. 一母多相「七曜旗舰」全站视觉换骨（`soul_gfx` OpenGL 3.3 SDF 渲染管线）
- **7 套旗舰世界观一键原子切换（`Ctrl+Shift+T` / 顶栏与设置主题画廊）**：
  1. **04《深海鲸歌 · Abyssal》**（开源默认旗舰）：海渊丁达尔光束 2K 底图 + 双频声呐曲线与 `80K` 上下文深度标尺 + 公版大肥鱼 `.microrig` v2 活体伴侣；
  2. **01《玄曜棱镜 · Prism》**：零偏色碳黑极客精密风 + Single-Pass SDF 非对称 45° 斜切晶块 + 可点击六边形 `CORE PRISM` 核芯与 45° 折线拓扑；
  3. **02《星穹液璃 · Astral》**：空间计算风顶部全透明悬浮灵动岛 + Dual-Kawase 真毛玻璃折射；
  4. **03《天青宋韵 · Celadon》**：宣纸乌丝栏东方人文编辑部 + 朱砂小印 + 松烟墨高对比正文（WCAG 2.1 `14.0:1` 对比度门禁通过）；
  5. **08《白昼温室 · Sunlit》**：清爽白昼暖奶油手账活页卡 + 燕尾双色书签 + `MORNING FOCUS` 状态卡片；
  6. **09《星象仪轨 · Astrolabe》**：皇家深靛天球 + 香槟金双细线菱形切角 + 黄铜星盘同心轨道环；
  7. **10《暖暮书斋 · Dusk》**：暖烟磨砂玻璃 + 宽幅暖金实时声波频谱与内置「试声 · 聆听」控制键。
- **全站几何与材质彻底统一**：新增纯 Rust OpenGL 3.3 `src/soul_gfx/` 渲染子系统（`shaders.rs` / `batch.rs` / `blur_cache.rs` / `stencil.rs` / `stage_widgets.rs` / `fallback_cpu.rs`），将顶栏、底栏、全部按钮、对话三栏、团队/认知/记忆/事件/设置全部业务工作台统一接入七曜 SDF 几何骨架、2K 通用场景底图与真实 Vibrancy 毛玻璃，彻底消除跨页风格撕裂；无 GL 环境自动优雅降级 CPU 渲染。

### 2. 黄金三栏对话工作台 × L2 Cinema Rack Focus 景深内核诊断弹窗
- **开箱即见黄金三栏 + 右翼 30% 无框落地活体舞台**：修正默认 `1360×860` 窗口下右翼舞台折叠阈值，对话主屏开箱即呈现左栏会话树 + 中栏流式对话区 + 右翼 30% 无框落地活体伴侣（含实时呼吸、眨眼、鼠标追视与语音口型联动，并在聚焦/静息态自适应节流帧率降低 CPU/GPU 功耗）。
- **L2 双光轨景深内核诊断弹窗**：点击顶栏 `Core :7310` 延迟胶囊或灵境六边形核芯即可唤起：全屏背景与活体舞台实时进入 OpenGL 3.3 L2 景深模糊，中央浮出 45° 斜切双光轨主面板，集中展示 5 大内核子系统实时遥测与一键诊断/重启操作。

### 3. 全新 `.microrig` v2 活体引擎与四轨混合舞台（`src/stage/`）
- **全新四轨统一舞台控制器（`src/stage/mod.rs`）**：覆盖**灵境主舞台 + 对话右翼 + 透明悬浮桌宠**三端统一活体驱动：
  - **`MicroMotionActor`（`.microrig` v2）**：支持高清 ROI 局部表情差分（`eye_closed` / `eye_half` / `eye_smile` / `mouth_half` / `mouth_open` / `mouth_smile` / `cheek_blush`）、安全椭圆实时虹膜追视（闭眼/笑眼严格遮罩零穿帮）、二阶物理弹簧挂件（呆毛/发绺/鲸尾零重影自然摆动）以及可交互热区轻语；
  - **`AlphaVideoActor`（`.avloop`）**：支持 Packed H.264 透明循环视频舞台、BT.709 TV-Range 消灰盒、三缓冲零重分配与 250ms 零闪黑交叉淡入；
  - **`SoulRigStageActor`（`studio-rig` v4）**：消除 `gl_renderer.rs` 的 `1.0 - pm.a` 人工边缘白边光晕，支持最新 `mtime` 优先发现与 `AGENT_SOUL_PREFERRED_RIG` 自定义优先关键词；
  - **`ExternalSlot`**：Clean-Room C-ABI 动态库外部扩展插槽与 RAII 资源回收。
- **内置公版大肥鱼活体包 + 无侵入外部皮肤协议**：开源发行包内置公版大肥鱼 `abyssal-biolume.microrig`、`stage-mascot.png`、9 态 Web/Desktop 立绘与 7 套无字通用 2K 场景底图；同时保留 `skin-assets-manifest.json` 外部皮肤协议与 `v22 → v23` 自动升级探测，支持用户在本地外部目录无侵入挂载自定义皮肤包。

### 4. 公私资产硬隔离与发布打包流水线升级
- **开源仓零私享资产残留**：清理历史遗留非公版立绘与开发截图，全仓与默认试声台词统一归位为公版通用资产。
- **打包脚本递归校验升级（`tools/make-dist.mjs`）**：升级 `assets/v22/` 为递归打包 git-tracked 文件（完整包含 7 套 `themes/<slug>/backdrop-2k.webp` 与公版大肥鱼 `abyssal-biolume.microrig` / `stage-mascot.png`），并补齐 ZIP Central Directory 零反斜杠与整包隐私双门禁。

---

## 实测验证与门禁基线

- **Rust 原生桌面端 `agent-soul-desktop v2.4.0`**：
  - `cargo test --release --offline`（`-D warnings`）：**251 passed, 0 failed, 0 warnings**
  - `AgentSoulNative.exe v2.4.0`（`17.08 MiB`，`17,909,248 bytes`）：`--self-check` **11/11 PASS (`"ok": true`, `"version": "2.4.0"`)**
  - `findUserPathsInBinary`（`AgentSoulNative.exe` / `agent-soul-kernel.exe`）：**0 hits**
- **Rust 纯原生骨骼/拆层核心 `studio-rig`**：
  - `cargo test --release --offline -p studio-rig`（`-D warnings`）：**73 passed (12 unit + 61 integration), 0 failed, 0 warnings**
- **Node 后端与前端契约自动化测试**：
  - `node --check` 核心入口与打包脚本：**PASS**
  - `test/ui-module-imports.test.mjs`（含 9 态默认立绘与 `avatars.mjs` 透传门禁）：**8/8 PASS**
  - `test/v22-native-team-and-cognitive.test.mjs`：**6/6 PASS**
  - `test/notify-tts.test.mjs`：**13/13 PASS**
  - `test/release-version-consistency.test.mjs`：**PASS**
- **隐私与脱敏门禁**：
  - `.githooks/privacy-guard.mjs --check-repo`：**0 violations**
  - `.githooks/privacy-guard.mjs --check-dir`（桌面端源码 + 资产 + 完整发版载荷）：**0 violations**

---

## 升级与安装说明

- **首次安装（Windows x64）**：下载 `AgentSoul-Setup-2.4.0.exe` 运行图形安装向导（无需管理员权限），或解压 `AgentSoul-2.4.0-portable.zip` 后直接运行 `AgentSoulNative.exe`。
- **老版本原地升级**：运行 `AgentSoul-Setup-2.4.0.exe` 会自动保留原有 `config.json`（含 DPAPI 加密凭据）与 `data/` 会话、索引与账本数据；也可使用 `AgentSoul-2.4.0-htmlpatch.zip` 仅增量替换 Web 界面文件。
- **完整性校验**：下载 `SHA256SUMS-2.4.0.txt` 后在 PowerShell 执行 `Get-FileHash <文件名> -Algorithm SHA256` 逐项核对：

| 发布资产 | 大小（字节） | SHA256 |
|---|---|---|
| `AgentSoul-Setup-2.4.0.exe` | `130,216,363` (124.2 MB) | `4590c07bd229c354d81443052b4a28ac9996483a194477fe24cd52c9be2dce59` |
| `AgentSoul-2.4.0-portable.zip` | `130,034,069` (124.0 MB) | `a1ee0f88d44d865c355dac457fd26ee20d96edcda425ad176dbe1324924b58ca` |
| `AgentSoul-2.4.0-htmlpatch.zip` | `354,419` (346 KB) | `bd0524212ecb0af610115195dfc8ae20bb7881242a5bd3a8be3c972af3ab7f50` |
| `SHA256SUMS-2.4.0.txt` / `SHA256SUMS.txt` | `453` | `76cfd78e837b81ec504d52219ca38253189ebeb1b914ae1222d900300ab6b7f1` |

