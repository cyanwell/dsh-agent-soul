# AgentSoul v4.1.2 稳定版发布说明

> 发行轨：`ASstable`（从 `v4main` 经全量单测、独立 QA 守门与本机生产实测验收后晋级）

## 核心升级

### 1. 灵犀（Presence / AuraBot）Rust → Core Outbox 出站全链路闭环
彻底根治 QQ 出站 `core_outbox_http_403:CHANNEL_LEASE_REQUIRED` 及后续 4 处隐性契约断链：
- **补齐 `runtime` 字段**：`CoreOutboxEnvelope` 序列化默认携带 `"runtime": "rust_connector"`，`src/presence/http.mjs` 同步兼容 `body.runtime || body.source` 并保持严格单租约核验。
- **租约 `instance_id` 保底回填**：修复 Core `toPublicLeaseView` 隐藏 `instanceId` 导致 Rust 侧 `acquire_lease_from_core` / `renew_lease_with_core` 落空 `instance_id` 的问题，并在 `build_outbox_envelope`、`flush_outbox` 与恢复重试链路全线兜底。
- **兼容拆解 `payload` 与严控 `kind`**：`POST /api/presence/outbox/dispatch` 兼容从 `body.payload.message` / `body.payload` 提取消息段与动作参数，非法类型 `kind` 直接返回 `400 OUTBOX_KIND_INVALID`，显式 `kind: "message"` 严禁越权执行 `onebot_action`。
- **对齐 `send_poke` 白名单与路由**：对齐 `OUTBOX_PORT` 22 动作白名单，并在 `coordination-bridge.mjs` 按真实签名路由至 `gateway.poke(...)`。
- **双侧对齐 `externalMessageId`**：Node Core 响应顶层与 `record` 同步透出 `externalMessageId` / `messageId`，Rust 侧双路径兼容解析，消除“已送达却误判 `Unconfirmed`”。

### 2. 桌面端全面沿用 Tide R2 × HORIZON×P3R 液璃典藏布局
全面落实 [Tide R2 桌面端布局改造规格书](../v41/tide-r2-desktop-ui-adoption-spec.md)，消灭非对话页顶部多层横幅叠罗汉：
- **单行 `40px` 合并顶条 + 右下前景浮层 Toast**：新增 `ui_kit::compact_toolbar_header`（支持字体缩放同步与窄屏保护）及 `.interactable(false)` 右下无遮挡浮层 Toast；版本不匹配浮层补齐高不透明底板与最大宽约束。
- **设置页 & 主题中心彻底减负**：宽屏重构为左侧 `196px` 固定目录栏（紧凑短标签 + 底部固定向导/低功耗/刷新）+ 右侧独立滚动正文区；宽屏进入主题中心跳过多余外层空顶条、移除重复的纯白低功耗大横幅、按需折叠 P3R 黄金双栏舞台并消除非商店页死按钮，让 2–3 列液璃主题大卡直接占据首屏。
- **灵犀 / 记忆 / 团队 / 插件 / 体征全站收口**：灵犀顶栏精简为单枚租约状态微胶囊（悬停展示完整 `owner/epoch/ch/WS`）+ 按需告警横幅；灵犀、团队、插件等宽摘要条精确扣除间距防右溢，窄屏优雅折行。

## 验证与门禁
- Rust 单测：`agent-soul-aurabot`、`agent-soul-kernel`、`agent-soul-desktop` 全量通过（含 `self_check` 红线与独立 QA 守门 5 项复修全部过审）
- Node 门禁：全量回归测试通过，含 Rust `CoreOutboxEnvelope` → `/api/presence/outbox/dispatch` → `createOutbox` 端到端契约测试
- 隐私与构建门禁：仓库扫描 0 命中；Release 产物均开启 `--remap-path-prefix`，0 本机路径泄露，严格未打包任何受限商用字体
