# AgentSoul v4.2.6-preview.1 — 预览轨

> **发布分支**：`v4main`（预览轨） · 稳定发行轨 `ASstable` 维持 `v4.1.2` 不变。

## 核心亮点

### 1. ECHO × 换气纯数理内核重构与在线实装
- 归档统一数理基础文档 [`docs/v4/echo-huanqi-unified-math-kernel.md`](../v4/echo-huanqi-unified-math-kernel.md) 与零依赖验证脚本 `benchmarks/v3/math-kernel-prototype.mjs`，并工程化落地生产模块 `src/db/echo-math-kernel.mjs` 与 `src/vctx/huanqi-math-packer.mjs`：
  - **平衡三进制位平面内积**：2048d 实测加速 **9.05×**、相比 Float32 压缩 **16×–19.98×**，点积 100% 精确一致；
  - **22 阶 Chebyshev 符号图热核扩散与相干干涉重排**：相对 42 阶 Taylor 参照最大误差 **`1.665e-16`**，破坏性冲突抵消比 `1.0`；
  - **前缀缓存锁定 × 单调次模联合帧打包 + 无损 VCTX 折叠 + PAC-Bayes 离线演化门禁**：前缀字节稳定性 `1.0`，离线训练过拟合候选自动拒绝、防误报红线硬门禁；
- **在线检索 60× 实装**：将固定容量最小堆 Top-K（$O(N\log K)$）直接接入 `src/db/echo-vectors.mjs` 与 `src/db/echo-vector-cache.mjs`（120k 候选 K=32 实测 **15.11ms vs 913.05ms = 60.44×** 加速，确定性排序 100% 一致），混合检索同步输出 `mathKernelProvenance` 且零影响既有 CRAG 与双时态旧事实抑制。

### 2. Soul Harness 三家大成 Wave 1 执行内核（DSH v0.3.0 + Codex + Antigravity）
- 新增 `RunContextV1`、`ToolExecutor` 统一终态不可变 `ToolReceiptV1`、强制独立 Verifier 审查的 `ReviewEngine`、PTC 稳定子键与失败单步续跑、断电/重启恢复状态对账与 `leaseEpoch` 递增、零权限继承 `/side` 旁路分支、脱敏 Prompt Section Trace、快照绑定 Hunk 精确回滚与 Computer Use fail-closed 人工审批队列（Wave 1 及既有 Harness 测试 99/99 PASS）。

### 3. 重构 UI 彻底分离、无响应根治与 UI 预设导入导出
- **严分「经典工作台」与「重构 UI」**：若所选主题或主题包包含重构 UI（`RuntimeUiPreset` / `theme_has_refactored_ui`），自动锁定并持久保留重构 UI，不再因远端同步、切页或重启跳回经典工作台；**`F8`** 专职在「重构 UI ↔ 经典工作台壳层」间切换，严守不改变当前主题色板。
- **点击无响应彻底根治**：定位并修复自定义 TideArc 主题包从首页点击入口时未推进 `TideR2View::Workspace` 导致卡在首页等真根因，覆盖全部入口、顶栏菜单、海岸侧栏、角色档案、ECHO 7 拓扑节点与欢迎提示条的 6 项无头真实指针点击回归测试全绿。
- **UI 预设自由导入导出**：主题中心支持 `.soultheme` v1.2 UI 预设 JSON 的一键导出、导入校验与实时切换。

### 4. 144Hz 游戏引擎级渲染与核心算法全面升级
- **统一 144Hz / 0Hz 视口调度（`frame_scheduler.rs` + `frame_profiler.rs`）**：活动交互、弹簧、SSE 流、Live2D 与星图自动旋转统一以 **`6.944ms`（144Hz）** 驱动，清零全桌面端 `16ms/33ms` 旧硬编码与 `1500ms/2000ms` 静止定时器；健康与主题轮询迁入后台异步任务并按响应指纹去重，实现前景严格 **0Hz 静止零重绘**（托盘隐藏自动节流），内置零开销可开关 `FrameTimeProfiler`（P50/P95/P99 与超预算帧占比统计）。
- **闭式解析物理弹簧（`ui_motion.rs`）**：欠阻尼/临界/过阻尼精确闭式解，60Hz 与 144Hz 同时间点轨迹误差 `<1e-4`，活跃弹簧集合避免扫描休眠弹簧。
- **2000 条变高对话虚拟化 + 零 Clone + Markdown AST 缓存**：消除每帧 `ChatEntry::clone()`，以 Fenwick Tree 变高索引实现视口虚拟化与滚动锚点防跳动，有界 Markdown AST 缓存稳态命中率 `>95%`。
- **SSE 合帧 + LRU + 星图 Barnes-Hut + 图形缓冲复用**：SSE 游标扫描与原子重绘去重合帧（控制事件强保序屏障）；纹理 LRU 优化淘汰；ECHO 星图改用 `Arc<GraphTopologyResponse>` 零深拷贝、完整边拓扑指纹与大图 3D 八叉树 Barnes-Hut；Studio Rig / Live2D / Tide R2 全面复用持久 CPU/GPU scratch 缓冲与文档 generation 拓扑摘要缓存（桌面端 **446/446** + `studio-rig` **104/104** 全绿）。

## 兼容与升级
- 零破坏升级：原地升级保留原有 `data/`、配置、DPAPI 凭据、历史版本目录与全部记忆/账本数据。
