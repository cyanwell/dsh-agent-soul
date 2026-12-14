# AgentSoul v4.2.1-preview.1 预览版发布说明

> **发行轨**：`v4main` 预览轨（GitHub Prerelease）。日常稳定使用请继续选用 `ASstable` 稳定轨（`v4.1.2`）。
> **长期愿景路线图**：[`docs/v5/v5-vision-and-v42-roadmap.md`](../v5/v5-vision-and-v42-roadmap.md)

## 核心升级亮点

### 1. 移动端 ↔ PC Core 全链路 ACP / MEMSYNC 联调闭环
- **PC 控制面与实时遥测**：`GET /api/chat/status` 与 `GET /api/pairing/status` 实时透出 `remoteAcp`（在线连接数、活跃远程会话数、待批手机审批数、局域网地址、MEMSYNC 状态，严禁回显配对码或 token）；新增 `POST /api/pairing/acp`（仅回环 + 请求头 `X-Soul-Token` + `SOUL_READONLY` fail-closed）原子持久化热切换。
- **桌面端手机配对页升级**：设置 → 手机配对新增「移动端远程灵魂 · ACP v1 与记忆同步」液璃状态卡，提供实时三联连接指标、热切换开关与一键复制 `ws://<LAN-IP>:<port>/api/acp/ws`。
- **全真联调与移动 Rust 底座验证**：新增 `test/v421-mobile-acp-memsync-e2e.test.mjs` 完整跑通 `配对 → MEMSYNC 双向增量同步 → /api/acp/ws 远程对话与工具审批 → 热停用拒收`（相关套件 48/48 PASS），并实测 `mobile/` 纯 Rust 核心 `soul-core`（348/348）与 `soul-llm`（106/106）共 **454/454 PASS**。

### 2. 换气检查点「时间旅行（Checkpoint Diff & Rewind）」
- **零丢原话后端 API**：新增 `GET /api/sessions/:id/checkpoints`、`POST /api/sessions/:id/checkpoints`（手动打书签）、`GET /api/sessions/:id/checkpoints/diff`（结构化帧数/Token 差异与脱敏预览）、`POST /api/sessions/:id/checkpoints/:cpId/rewind`（自动先生成 `pre-rewind-safety` 保护点，只追加控制帧移动活跃视图，原始对话帧零销毁，支持反悔回溯；23/23 PASS）。
- **桌面端一触回溯面板**：右翼 `Telemetry` Tab 新增「换气时间轴 · 检查点时间旅行」，支持刷新时间轴、手动打书签、预览对比差异，以及带两步二次确认的安全回溯。

### 3. 低性能开销物理弹簧微动效体系 Phase 1
- **弹簧滑动光刃**：`compact_toolbar_header` 底部 2px 霓虹光刃在切换子页签时按临界阻尼弹簧平滑滑移并带柔和外晕，收敛后立刻停止重绘（空闲 0 CPU/GPU 开销）。
- **六槽缓动与边界棱镜微光**：六槽令牌分段条宽度随会话变化平滑过渡，Prefix Cache 锁死边界在活跃流式期展示低频微光菱形锚点，静置后休眠。
- **前景 Toast 弹簧滑入**：全局右下角通知浮层平滑滑入淡入，保持 `.interactable(false)` 零遮挡点击；`MotionMode::Off` 与纯白低功耗模式自动瞬切 0 额外重绘。

## 验证与门禁摘要
- Node 专项回归：`v421-mobile-acp-memsync-e2e` + `acp-server-ws` + `chat-pairing` + `memsync`（48/48 PASS），`v421-huanqi-checkpoint-rewind` 组合（23/23 PASS），`release-version-consistency` PASS
- Mobile Rust 核心：`soul-core` 348/348 + `soul-llm` 106/106（454/454 PASS）
- Desktop Rust 全量：`agent-soul-desktop` 全套单测 + `self_check` + 双主题无头冒烟 + 0 空闲重绘测试 PASS；Release 二进制 `pathHits = 0`；隐私门禁 0 命中
