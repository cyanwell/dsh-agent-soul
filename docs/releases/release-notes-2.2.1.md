# AgentSoul 2.2.1 — 智能体团队原生护栏、对话 UI 零遮挡与深度性能降载

> 发布日期：2026-12-07  
> 基于实机桌面深度体验反馈与现场性能剖析打造的稳定化与性能热修版。

## 本次核心修复与优化

### 1. 智能体团队默认原生 v4 分身 + 反代风险硬拦截 + 消灭接口报错与误告警
- **默认仅拉起 AgentSoul v4 原生分身（`host: 'soul'`）**：将 `soul-swarm`（`0.5.1`）与 `agent-committee`（`0.4.2`）默认宿主从 `dsh` 切换为 `soul`，生产环境默认 `allowedSpawnHosts = ['soul', 'external']`；尝试拉起 `antigravity` 或 `dsh` 将直接返回类型化错误 `HOST_SPAWN_DISABLED`，避免跨端反代风控风险（如需启用外部宿主可通过 `SOUL_SWARM_ALLOWED_HOSTS` 显式放行）。
- **彻底修复 `sw.getSwarmDetail is not a function`**：
  - `src/plugins/index.mjs` 与 `src/kernel/plugin-host.mjs` 引入 Semver 版本优先判定：当 `<dataDir>/plugins/<id>` 存在旧版历史副本（如 `0.4.1`）时，更新的仓库一等内置插件（`0.5.1` / `0.4.2`）自动胜出且零冲突报错，同时 100% 保留用户 `data/` 中的运行数据；
  - `src/team/team-hub.mjs` 补齐缺失 `getSwarmDetail` 时的安全降级回退；
  - `tools/release.mjs` 发版时自动同步仓库跟踪的 `plugins/` 至本地生产根目录。
- **消灭假性「监督升级（工程师会话已进入空闲状态）」告警**：在 `plugins/soul-swarm/lib/adapters.mjs` 与 `swarm-manager.mjs` 接通 `createSoulNativeAdapter` 回合结束回调（`onTurnComplete`），`soul` 原生分身完成回合后自动将最终回复摘要发帖到公共板（若分身未主动调用 `swarm_post`），并立即将花名册状态从 `working` 切回 `waiting`、暂停监督窗口、释放并发槽。
- **Windows 原子写盘加固**：`plugins/soul-swarm/lib/roster.mjs` 补齐随机临时后缀与 Windows `EPERM/EBUSY` 安全回退，消除高并发落盘偶发重命名冲突。

### 2. 原生桌面端对话 UI 零遮挡与文案本地化
- **消除输入框被底栏裁切**：`workspace/mod.rs` 改为在渲染会话顶栏与归档横幅之后实时测量 `ui.available_height()` 与 `ui.spacing().item_spacing.y`，精确扣减消息流高度，确保输入舱底部工具栏在 `1360×860` / `1280×720` / `1024×700` 下均与底栏保持清晰呼吸留白。
- **消除展开 `Live Steps 执行清单` 把输入框顶出屏幕**：`workspace/focus_capsule.rs` 为步骤列表增加 `max_height(128.0)` 内置滚动区及右上角「收起」快捷胶囊，12 条或 100 条步骤展开均稳定控高，仅压缩上方消息流、永不挤压输入框。
- **修复 `上下文换气整理` 徽章与 `watermark` 文字重叠**：改用显式水平间距 + 自动换行标签，并将内部代号 `watermark` / `manual` / `overflow` 本地化为中文提示（如「上下文水位达到阈值，已自动完成换气整理」）。

### 3. 桌面端 GPU/CPU 与 Core 后端深度降载
- **根治桌面端 `AgentSoulNative.exe` 高 CPU/GPU 发热**：
  - `liquid_glass.rs` 移除每张卡片每帧反复销毁重建双 FBO + `glBlitFramebuffer` + `glGetIntegerv` 管线停顿风暴，改为预缓存 Shader Uniform、仅在指针悬停/临近卡片时启用单 Pass 硬件 GLSL Specular Hover Sweep，其余静止卡片走 `egui` 单次合批高精玻璃 Mesh；
  - `main.rs` 取消流式生成期间无节制每帧 `ctx.request_repaint()` 空转，改为按 SSE 令牌到达即时唤醒 + 低频保底心跳（33ms/80ms），静息右翼 SoulRig 呼吸降频至 30fps；
  - **实测对比**：相比 v2.2.0 实机 `90.6%` 单核 CPU / `52%` GPU（`59 W`、`82°C`），v2.2.1 实机稳定态降至 **`16.56%`** 单核 CPU，增量 GPU 功耗仅 **`+0.98 W`**（`+3%` 占用）。
- **根治 Node Core 后台持续占用与主线程阻塞**：
  - `src/events/store.mjs` & `decide.mjs` 引入按 `size:mtimeMs` 强校验与 `append()` 增量同步的内存缓存，4.64 MB（10,000 行）`envelopes.jsonl` 重复读取从 **`64.18 ms` → `0.90 ms`**（提速 **71×**），消除每次事件落盘两度同步全量解析数 MB 文件导致的卡顿与堆膨胀；
  - `src/sync/core.mjs` 缓存 `sync-state.json` 并在空轮次跳过 341 KB 全量重写；
  - `src/organs/echo-live.mjs` 将 `scheduleGraphSync` 迁入独立 `Worker` 线程消除主线程 3.5 秒阻塞，并为连续失败的定时轮次增加指数退避（手动触发不受影响）；
  - `src/agent/loop.mjs` 在同回合内缓存规范化工具定义，降低长步数内嵌 Harness 每步 CPU 与 GC 分配。

## 验证与门禁基线
- 后端 Team / Swarm / Committee / Harness 专项测试：**64/64 PASS**
- Events / Sync / v14–v16 端到端测试：**20/20 PASS**
- ECHO 非阻塞 / 图记忆 / 自动索引回归：**27/27 PASS**
- 真实回环端口 v4 Team 全链路实测（含过期 `0.4.1` 遮蔽复现、`HOST_SPAWN_DISABLED`、`getSwarmDetail` HTTP 200、`waiting` 态流转）：**PASS**
- Rust 原生桌面端 `cargo test --offline`：**223/223 PASS（0 warnings）**（含 `1360×860` / `1280×720` / `1024×700` 三分辨率布局几何零遮挡断言）
- `AgentSoulNative.exe v2.2.1`（`16.62 MiB`）：`--self-check` **PASS**、`findUserPathsInBinary` **0 hits**
- `.githooks/privacy-guard.mjs --check-repo`（1,109 追踪文件）：**0 violations**
