# AgentSoul v2.6.1 发布说明（2026-12-10）

> 聚焦**稳定性彻底止血、Web ↔ Rust 双端对齐互通、美学与壁纸/动效深度精修，以及合入社区 PR #50（安全与可靠性审计修复）& PR #51（手机端双向记忆同步）**。

---

## 核心亮点与修复清单

### 1. 彻底根治 AuraBot 配置回档与双端分裂（Single Source of Truth）
- **消除双目录漂移**：确立 4 级确定性 `resolveAurabotDataDir` 优先级（`<dataDir>/aurabot/config.json` 一经落盘永不跳槽），Core 启动早期即锁定全局唯一 `process.env.AURABOT_DATA_DIR`，并在全接口与桌面/Web 顶栏直接显式展示当前权威 `configPath`。
- **Rust 单一写盘权威**：取消桌面端并发双写 Node + Rust 竞态与静默吞错；修齐 `post_persona(activate=true)`、`post_groups_policy`、`post_title_filter` 写盘漏口，升级为唯一临时文件 + `sync_all()` + Windows 退避重试 `rename` + 写后回读校验；新增 `POST /api/aurabot/rust/api/reload` 热重载并透传真实 4xx/5xx 错误。
- **打通 `aurabot` 与 `aurabotqq`**：QQ / OneBot 一键打通成功后自动同步非密钥端点到统一 `aurabot/config.json`。

### 2. Web 端全面对齐 Rust 桌面端 & 双向实时互通（为未来云端部署打底）
- **统一导航与双端入口**：Web 顶栏对齐桌面端 7 大主导航（对话 / 灵境 / 团队 / 认知 / 记忆 / 事件 / 设置），补齐 20 主题分组快切、更新检测胶囊与 GitHub 脱敏反馈弹窗；`/aurabot` 直达新建的统一复用工坊 `aurabot-studio.js`，`/lumen` 直出统一顶栏，`/committee` 补齐回环 Token 注入，只读模式下 `/committee` 与 `/dejavu` 正常只读挂载。
- **四大核心页面像素级齐平**：
  - **对话工作台**：新增「肺活量 · 上下文水位条 + 一键换气整理」与亮/暗 20 主题高对比适配；
  - **认知工作台**：升级为 **DejaVu 3.0 × HMM 融合观察窗 + Always-On Intent v2.5 情绪池/传感器矩阵** 双子分页；
  - **记忆中枢**：新增 5 大关系类别可筛选 **分类天文星图** 与星体档案卡；
  - **主题中心与设置页**：4-Tab 主题中心（20 主题 / 在线商店 / 五维调色 / `.soultheme` & PR 投稿）、逐模型能力、换气与自主思考、4 引擎 TTS（含 BreezeBlue 试听），并实现 **Desktop ↔ Web 主题双向实时热同步**与 `motionMode` 枚举对齐。

### 3. 全栈代码 & UI/主题/壁纸/动效深度审计清剿
- **破解 DejaVu 既视感小样本死锁**：打破卡片数 $N \le 10$ 时的 Samuelson 不等式数学死锁（自适应小样本门控），冷启动回溯最近 200 条对话提炼种子，消除异常静默吞错。
- **桌面端 P0 缺陷修复**：修复「灵魂机制」页 `autonomy.quietHours` 类型失配导致的 HTTP 400 拒写；`open_trusted_external_url` 彻底废弃 `cmd /C start`，改用 Win32 `ShellExecuteW` 防命令注入与 `&` 截断；补齐 GitHub 主题 PR 传入 `manifest` 与 `config.json`/`desktop-prefs.json` 并发写锁和唯一临时名。
- **黑洞视界 / P3R / 动态壁纸 / 动效精修**：
  - 黑洞视界顶栏去旧照片断层、Stage 灵境舞台绘真黑洞去星屑、修复 `Ambient` 模式短路并增强瓷白水墨奇点对比度；
  - 动态壁纸新增托盘「退出动态壁纸」与唤回自动解绑防锁死、提升至 30fps 纯壁纸禅意视图、防双屏副屏最大化误杀、退出安全 `SetParent(null)`；
  - P3R 灵境舞台接入 4K 角色壁纸、6 款深色角色恢复专属色相 `scrim`、对齐 Web/桌面切角方向与斜切顶栏；
  - 根治全局 `SpringPool` 双倍速 double-tick Bug，优化 `MoodBorderBeam` 静息态、窄屏顶/底栏防撞车、GitHub 弹窗去双遮罩并恢复退场动画。

### 4. 合入社区 PR #50（v2.6.0 审计加固）、PR #51（手机端双向记忆同步）与 PR #52（更新弹窗 SHA256 误报根治）
- **手机端双向记忆同步 (`agent-soul-memsync/v1`)**：新增手机通道 `/api/memory/status|export|import` 三条路由与配对页开关，内置出站/入站双脱敏防密钥、防回声、实例绑定、纪元变更保护与幂等导入。
- **更新弹窗 SHA256 误报彻底修复（PR #52 + 后端同源修复）**：后端 `update-checker.mjs` 在 `idle` / `downloading` 阶段将 `sha256Verified` 复位为 `null`（仅真失败时为 `false`）；桌面端更新弹窗在 `downloading` / `idle` 隐藏残留红字、`verifying` 始终正确显示「SHA256 校验中…」。
- **安全与打包全量加固**：主题商店 CSS 注入白名单、Windows 保留设备名拦截与 SHA256 强制校验；GitHub 协作预览内容哈希一致、异步非阻塞、单飞锁与 `stdin` 传正文；Always-On Intent / HPA 停用泄漏与 RPC 超时防 FIFO 错位；便携更新脚本 UTF-8 BOM 与重算 SHA256；分发包补全 `gsv.cpp/`，补丁包 `htmlpatch.zip` 递归纳入 `src/web/shared/`。

---

## 升级说明
- 原地升级与卸载均**严格保留**原有 `config.json`（含 DPAPI 凭据）、`data/` 会话/索引/账本与 `workspace/`。
- 便携版用户可直接通过底栏「检查更新」原地无痛热升级，或下载 `AgentSoul-2.6.1-portable.zip` 解压覆盖；图形安装包运行 `AgentSoul-Setup-2.6.1.exe`。
