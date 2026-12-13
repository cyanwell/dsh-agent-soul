# AgentSoul v4.1.1

**日期：2026-12-14**

AgentSoul v4.1.1 是面向 `ASstable` 稳定轨的深度 Debug 与全站视觉精调版本：基于全栈 7 大核心域源码级审计与前端美学圣经逐条对照，彻底清零 **17 项实锤 P0/P1 缺陷**，并在 Rust 原生桌面端与 Core Web 面板全站落地 HORIZON × P3R 液璃工艺。

## 灵犀通道与 Rust Kernel 稳定性修复
- 根治灵犀面板误报 `offline`：入站 OneBot `Meta` 心跳/生命周期帧与周期 `get_login_info()` 联合自愈 `ws_online` 并实时同步 `transportConnected`，断连立即真实上报离线。
- 新增建连前 TCP 端口可达性预探与租约操作单飞互斥，根治未建连循环无谓递增 `leaseEpoch` 并在本地清租时同步释放 Core 租约。

## Node Core、Harnesses 与 Web 全栈 P0/P1 清零
- `/api/dev/gh/status` 移除硬编码假桩，接入真实多路径 `gh.exe` 异步探测与 `?fresh=1` 强制刷新。
- `devAccountSvc` 接入 DPAPI SecretStore 持久化与官网邮箱激活通路，重启不丢登录态。
- 插件商店允许离线/下架/吊销插件安全卸载，底层失败映射真实非 200 状态码，杜绝 HTTP 200 假绿。
- 打通 `update.channel`（`stable` / `preview`）双轨配置透传与列表过滤；补齐 `write-manifest` / `auth` v4.1 路由白名单及 `getDevProbeSnapshot` 真实租约/缓存/ECHO 指标。
- 修复换气 `compactRatio` 与 `budgetTokens` 透传、多会话预算有界 Map 防并发串台、5 个原生编码工具动态尊重 `ctx.workspace`、`sessionPresets` 原子持久化、ECHO 自净游标分页与 `verifiedHumanAction` 透传。
- 修复 `shell.html` 纯图消息发送、局域网非 HTTPS `crypto.subtle` 降级、历史帧图片回放、MIME/12 MiB 上限对齐与失败清理幽灵气泡。

## 桌面端排障与 HORIZON × P3R 液璃全站美学落地
- 开发者工作台新增「本机开发者模式」开关、解除最高级调试死锁并杜绝开关假绿；补齐全部 10 项操作回执与错误 Toast；Windows 安装器支持 UAC `ShellExecuteW("runas")` 且更新退场强制停止托管 Core。
- 全站 11 旗舰主题 + Tide R2 + 9 位 P3R 角色折射压限 `<= 0.06`；内层卡片关闭二次模糊折射，统一高可读磨砂浮雕面（暗色 `alpha >= 196` / 亮色 `>= 228`）。
- 顶栏与全站子页签拆除“框中框”，统一 HORIZON 无框轻底雾 + 底部 2px 光刃；统一 `tp.use_chamfer` 形状开关，清除硬编码系统蓝，重配 `09 GLM` 墨炭翠玉独立色相，规范 9 大旗舰模型正式名（`Gemini / DeepSeek / ChatGPT / Claude / Kimi / Qwen / MiniMax / Grok / GLM`）。
- 左侧换魂色环安全净空扩至 `68px`，重构双核平行光纤拓扑与 32px 紧凑供应商胶囊带，固定栅格列数不拉宽末行，纹理 LRU 显存预算提升至 `384 MiB`。
