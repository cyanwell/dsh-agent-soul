# AgentSoul v4.2.7-preview.2（预览轨实机热修）

> 轨道：`v4main` 预览轨（稳定轨 `ASstable` 严格保持 `v4.1.2`）

## 核心修复与改进

1. **[P0] 根治 `TideArc` 全部记忆子页空白**
   - 定位并修复 `native/agent-soul-desktop/src/main.rs` 顶部返回条在垂直 `CentralPanel` 中误用 `ui.horizontal_centered` 导致交叉轴撑满 100% 屏高、把 `3D 记忆星图` / `认知与情绪` / `既视感` / `日记` / `主动记忆` / `推理` / `体检` / `索引` 全部挤出视口的缺陷；
   - 改用固定 36px 高度全宽水平布局 `render_tide_memory_subpage_topbar`，并修正返回箭头为清晰朝左 `<` 矢量折线，下方释放 >92% 视口全高自由滚动。
2. **[P0] P3R 悬浮换魂色环自动避让 248px 蓝图侧边栏**
   - 在 `TideArc` 存在左侧 248px 侧边栏的页面（记忆档案 / 系统校准手册）中，将左侧 01–09 色环 + 攻/立 + `+` 竖岛自动停靠到屏幕右侧边缘，彻底消除遮挡侧栏序号与导航文字的问题。
3. **[P0] 根治切换暗色旗舰主题仍停留在白色 Tide R2 纸面与克莱因蓝**
   - 点击旗舰主题卡片「立即应用」与「实时试穿」时自动清除旧主题遗留的 `palette_theme_id` 色板覆写，并在启动时自动净化存量 `desktop-prefs.json` 中跨主题残留的 `tide-letter-r2` 覆写（五维深度工坊依然支持随时手动混搭）。
4. **[P0/P1] 根治 Node Core `/api/status` 3.5s–34s 扫盘卡顿与 5000ms 超时风暴 + 遥测卡文本溢出**
   - `src/web/status-data.mjs` 将 `sweepStatsAsync`、`readArtifactIndexStatsAsync`（增加 400 文件 stat 上限）、`readLedgerSummaryAsync` 升级为 60s TTL + Stale-While-Revalidate 单飞行后台刷新，`fsSweepStats` 超时压至 1200ms；`src/web/server.mjs` `/api/status` 路由升级为 5s/30s SWR，消除 `/api/themes/active`、`/api/waker`、`/api/aurabot/qq-probe` 频繁超时；
   - `panels/vital_panel.rs` 遥测卡片值增加 `.truncate()` + 悬停全文提示，修复 Card IV 长文件名向左溢出卡片边框。
5. **[P1] 实机细节精修**
   - 主题卡片工艺纹饰裁切至底部操作按钮区上方，不再遮盖「立即应用」文字；
   - `TideArc` 首页右上角 `- □ ×` 增加半透明衬底胶囊，深色壁纸下清晰可读；
   - 聊天顶栏「会话栏」在收起左侧会话列表时左侧补齐 14px 安全距。

## 验真结果

- Rust 桌面端全量单元测试：**461 / 461 PASS**（含 3 项新增 `v427_p2_` 回归测试）
- Node 状态聚合相关测试：**55 / 55 PASS**
- Release 二进制 `AgentSoulNative.exe`：零用户路径泄露（`pathHits=0`）、`--self-check` 全绿
- 真实 OpenGL 沙箱实机截图逐帧验真：P3R 记忆中枢/认知与情绪/既视感/3D 记忆星图/主题中心 + 暖暮书斋脏配置自动净化暗色蓝图全部肉眼确认通过
