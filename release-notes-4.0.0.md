# AgentSoul v4.0.0 发布说明（2026-12-13）

> **AgentSoul v4.0.0** 是一次面向六层全栈架构的里程碑级跃迁：完成 **Wave 0–Wave 10** 全链路升级与 **GPT-6.3 Astra 独立只读审查全线 `APPROVE (0 P0 / 0 P1)`**，推出纯数学公理化 **ECHO v4** 记忆内核、零新工具 **VCTX-100M** 百兆虚拟上下文、**Harness v4.0** 长程工程工作台、**5+ 平台宿主 Ed25519 跨宿主协同**、原生事件层 **「灵犀（Presence）」**、开放视觉协议 **`.soultheme` v1.1** 与 **Creative Studio v5 + 逐像素穿透桌宠**。

---

## 核心升级亮点（Wave 0 – Wave 10）

### 1. ECHO v4 纯数学公理化记忆内核（Wave 0–4）
- **大库止血（Wave 0）**：修复主线程阻塞与同步扫库瓶颈，4.84 GB 真实生产库主线程 P99 延迟由 `12.5 s` 降至 `18.6 ms`（**672× 降延**）。
- **可证明换气与 RSI M1/M2（Wave 1）**：`cache-aware-turn-fold` 将 10 轮工具密集会话的跨轮前缀复用率由 `55.92%` 提升至 **`99.12%`**（估计缓存命中 `92.90%`、门牌往返 `20/20`）；自指防护 1,000 回合 0 污染写入、225/225 泄漏全检出。
- **几何软白化与无量纲 Z-score（Wave 2）**：在本地真实 ONNX 模型 `BAAI/bge-small-zh-v1.5` 上将背景余弦均移由 `0.59307` 压平至 **`0.00127`**（ROC-AUC `0.9883`），双锁 CRAG 与 L0 `boost_only` 将误截率由 `1.25%` 压至 **`0.00%`**。
- **精确指针负边与 Blume-Capel dSB（Wave 3）**：同主题无辜原话误伤率与 `append_only` 误覆写率双双降至 **`0.0%`**；dSB 上下文预算选择平均净值 `10.2118`（vs 贪心 **`+33.67%`**、vs 密度背包 **`+9.41%`**，P95 `3.34 ms`）。
- **GeneVault 只追加版本仓与防窥离线 RSI（Wave 4）**：9 场景故障回滚演练 **`100 / 100 PASS`**（P95 `58.27 ms`、0 混读、0 丢原话、0 破坏人签《墨》）；5-Seed 离线消融验证 `antiSnoopingVerified=true`；同步沉淀理论专著 `docs/v4/echo-mathematical-foundations.md`。

### 2. VCTX-100M 虚拟上下文与 Harness v4.0 开发者工作台（Wave 5–6）
- **VCTX-100M（Wave 5）**：不新增任何 LLM 工具（`addedLlmTools === 0`），100.00 MiB 超大文本 Worker 扫描 **`600.23 ms`**、主线程 ELU P99 **`20.38 ms`**、MMU 峰值 `108 MiB`（< 128 MiB），**14/14 门禁全通**。
- **Harness v4.0 & 开发者工作台（Wave 6）**：落地持久 `TaskRun`、Fail-Closed 工具审批策略、Git Worktree 隔离与独立代码审查；240 轮混沌长程压测 **8/8 门禁全通**（0 协议 400、561/561 工具日志零覆写、100% 崩溃恢复）。
- **社区反馈拖放附件与一键 Issue/PR**：支持拖放图片/补丁/文档，内置 EXIF 与双层隐私脱敏，经本机 `gh` CLI 一键提 Issue / PR。

### 3. 5+ 平台宿主无缝协同与灵犀（Presence）原生事件层（Wave 7–8）
- **5+ 平台宿主接入（Wave 7）**：Codex / Antigravity / Claude Code / DSH / OpenCode 一键自接入提示词、`/control` v2 四态零假绿、Ed25519 跨宿主审批签名与 9 字节 `BRIDGE_OK` `receipt.txt` 实证闭环。
- **灵犀（Presence）原生事件层（Wave 8）**：彻底吸收重构旧 AuraBot 事件层，推出统一 `/api/presence/*` 规范接口、一次性无损迁移与事务回滚、跨进程锁 CAS 单通道权威租约防双消费、生产编译物理唯一 Core Outbox 五态出站、群聊零本机执行硬隔离（含主人群聊命令隔离与 `track=false`）、Webhook 原始字节 HMAC + 持久防重放 + Waker/Wave 7 双闸审批，以及全站非回环 LAN 零令牌注入守卫。

### 4. 开放主题中心 `.soultheme` v1.1 与 Creative Studio v5 / 逐像素桌宠（Wave 9–10）
- **`.soultheme` v1.1 开放视觉协议（Wave 9）**：三红线自动审核（WCAG 含 `border.default >= 1.65:1`、完整二进制可解码校验 + 三端一致 37 项白名单 SVG 净化 + 响应式与 `motion=off`）、20/20 内置主题全部通过社区三红线门禁；Rust Native 桌面端支持免重编译动态主题快照、`ab_glyph` + `ttf-parser` 零 panic 字体预校验、`ui_kit::paint_icon` 真实 SVG 矢量覆写绘制与竖图负空间防裁头构图。
- **Creative Studio v5 & 逐像素桌宠（Wave 10）**：`studio-rig` 新增 Nano Banana 3 + See-Through 双引擎拆层、5 阻断视觉 QA Gate（含 Tarjan SCC 环检测、真实 Alpha 锚点、2.5D 头转与真实 PNG 显存预算）与 `SOULRIG5` 向下兼容容器；桌宠浮窗落地真实 Alpha 逐像素穿透、系统光标自动退出穿透、主窗/设置/托盘/`Ctrl+Shift+R` 原子屏外召回，以及 Web/Native 双向同步的 `/api/live2d/config`。

---

## 实测验收清单

- **Node.js 全量回归（v22.22.2，60 个测试套件）**：**392 / 392 PASS（0 fail, 0 skipped）**
- **Rust 离线全量单测与 Release 实编（`x86_64-pc-windows-gnu`）**：
  - `agent-soul-desktop` (`v4.0.0`)：**384 passed, 0 failed**（`cargo check` 0 errors / 0 代码级 warnings）；Release `AgentSoulNative.exe`（`20.56 MiB`）`--self-check` **11/11 PASS**，`findUserPathsInBinary = 0`
  - `agent-soul-kernel` (`v0.6.0`)：**63 passed, 0 failed**；Release `agent-soul-kernel.exe`（`10.18 MiB`）冷启握手正常，`findUserPathsInBinary = 0`
  - `studio-rig`：**104 passed, 0 failed**（0 警告）
  - `agent-soul-aurabot`（lib）：**21 passed, 0 failed**（0 警告）
- **社区主题与安全门禁**：
  - `node tools/audit-themes.mjs --profile community --all`：**20 / 20 PASS（0 Blocking Issues）**
  - `node .githooks/privacy-guard.mjs --check-repo`：**1,662 tracked files, 0 hits**
- **详细实测报告**：见 `docs/v4/v4.0.0-benchmark-report.md`

---

## 下载与校验

- **图形安装（推荐）**：`AgentSoul-Setup-4.0.0.exe`（无需管理员权限，原地升级与卸载均保留 `config.json` 与 `data/`）
- **绿色便携包**：`AgentSoul-4.0.0-portable.zip`（含 `AgentSoulNative.exe`、`bin/agent-soul-kernel.exe`、内嵌 Node 运行时、本地向量模型、完整 `app/4.0.0/` 与公开视觉资产）
- **Web 界面增量补丁**：`AgentSoul-4.0.0-htmlpatch.zip`
- **完整性校验**：`SHA256SUMS-4.0.0.txt`
