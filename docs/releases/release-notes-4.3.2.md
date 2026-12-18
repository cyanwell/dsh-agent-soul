# AgentSoul v4.3.2 — 正式稳定版 / Stable

发布日期：2026-12-19  
分支轨：`ASstable`（正式稳定轨） & `v4main`  
附带移动端：`AgentSoul-Mobile-4.3.2-universal.apk`（`dev.agentsoul.mobile`，`arm64-v8a` + `x86_64`，16KB 页对齐，APK v2/v3 签名）

---

## 一、核心升级亮点

### 1. ECHO × 换气有向信息继承数理内核（GPT-MAX Math Kernel）与 17 系统同尺再突破
- **有向信息继承内核（`src/memory/echo-information-inheritance.mjs`）**：以无量纲有向查询覆盖 $I(Q \to D)$ 与三态演进测度 $C = (C_{\text{con}}, C_{\text{cor}}, C_{\text{sup}})$（满足质量守恒 $I + P + M + C_{\text{con}} + C_{\text{cor}} + C_{\text{sup}} = 1$）替代“用对称余弦近似覆盖率”的传统假设，并接入 `src/db/echo-adaptive-fusion.mjs` 与 `src/db/echo-hybrid-search.mjs`：
  - 可将埋藏在千单元长文档中的短查询精准拉回 Top-K，同时严守**零覆盖永不加分**（保护 CRAG 拒答）与**废止/过期候选永不反转**（保护双时态治理）；
  - 换气压缩新增**保真守恒门控**（`src/agent/context-manager.mjs`：`applyHuanqiCompactionFidelityGate` + `CONSERVATION_ANCHORS_HEADER`），自动检测摘要遗漏的文件路径、数值指标、错误码与反转决策，挂回主源帧 `seq` 指针并记录保真遥测；
  - 同步强化高负载 ECHO FTS 超时保护与增量追加恢复（`src/db/echo-integrity.mjs`、`src/db/echo-query-worker.mjs`、`src/web/echo-query-http.mjs`、`src/organs/echo-live.mjs`、`tools/echo-v4-sync.mjs`）。
- **共享 BGE-512d 17 系统同尺主榜实测**（共享 `BAAI/bge-small-zh-v1.5` 512d + SSLL `deepseek-v4.1-flash` `thinking=off`, `T=0`，16 款外部竞品字节零改动）：
  - **六维综合能力指数**：`67.91% (v4.3.0) → 69.24%`（**#1 / 17，领先第 2 名 `Meow Memory` 达 `+21.78 pp`**，中位 P95 检索延迟收敛至 **`61.71 ms`**）；
  - **T1 LongMemEval `R@5`**：**`85.38%`**（`Hit@5 = 95.00%`, `MRR = 80.29%`，较 v4.3.0 **`+17.09 pp`**，稳居全 17 系统第一）；
  - **T2 LoCoMo `Core R@5`**：**`58.82%`**（`MRR = 47.46%`，较 v4.3.0 **`+7.71 pp`**）；
  - **T4 本地治理与抗过期**：`R@5 = 98.44%` / `StaleSup = 93.75%` / `NegTop1 = 100.00%` / `AbsRec = 93.75%` / T4 E2E **`100.0%` (20/20)**；
  - **T5 BEAM 100K `R@8`**：**`53.61%`**（`+6.78 pp`）；**T6 论文零文件重拼**：`54Q = 87.04%` / `WholePaper 5D = 98.06%` / T6 E2E **`75.0%`** 断层第一；
  - **120Q 统一底模 E2E**：总准确率 **`57.50%`**（95% CI `[49.2%, 66.7%]`）、`AbsF1 = 52.63%`、平均 Prompt Token `1,379`。

### 2. 自研弹性多语种本地向量底座 `ECHO-Qwen3-Elastic-Public`（Matryoshka）与独立旗舰评测
- **硬件自适应四档弹性 ONNX 体系**：全链打通 `tools/echo-embed.mjs`、`src/memory/echo-embedder-manager.mjs`、`src/db/model-downloader.mjs` 与一键下载 CLI `tools/fetch-echo-qwen3-elastic.mjs`，支持 `tier-mobile-lite`（14L INT8 256d）、`tier-balanced-q4`（28L Q4 512d）、`tier-standard-int8`（28L INT8 1024d/512d/256d）、`tier-flagship-fp16`（28L FP16 1024d）按本机硬件自动推荐并从官方 GitHub Releases 受控拉取与 SHA-256 核验；安装包维持 **0 体积增量**，与内置 BGE-512d 物理隔离共存且支持零停机透明回落。
- **独立分轨定制向量旗舰实测**（`v432-elastic-flagship-report.json`；使用完全相同的冻结语料、抽样种子与 120Q `deepseek-v4.1-flash` `thinking=off`, `T=0` 协议，360 次主答 + 98 次盲审，**0 错误、0 私有数据、0 基准泄漏**，严守分轨不混入 17 系统共享 BGE 榜单）：
  - **`28L INT8 512d Matryoshka`（旗舰推荐甜点档）**：
    - **六维综合能力指数**：**`71.41%`**（较共享 BGE **`+2.17 pp`**）；
    - **120Q 统一底模 E2E**：**`63.33%`（76/120，较共享 BGE `+5.83 pp`，95% CI `[55.0%, 71.7%]`）**，正向准确率 **`57.14%`**，**E2E 拒答 F1 `56.34%`（`+3.71 pp`，误拒率压至 `29.59%`）**，T6 E2E 跃升至 **`80.0%`**，T4 E2E 维持 **`100.0%`**；
    - **检索层全线跃升**：**T1 `R@5 = 90.88%`**（`Hit@5 = 97.50%`, `MRR = 93.50%`）、**T2 `Core R@5 = 73.68%`**（`+14.86 pp`, `MRR = 65.22%`，反超全部 16 款外部系统）、**T5 `R@8 = 61.41%`**、**T6 WholePaper `98.06%`**；
    - **中位 P95 延迟**：**`43.59 ms`**（较共享 BGE 反而提速 **29.4%**）。
  - **Matryoshka 同模型兄弟档**：`28L-1024d`（六维 `71.29%` / `E2E 60.83%` / `66.13 ms`）与 `28L-256d`（六维 `71.01%` / `E2E 61.67%` / **`T5 R@8 = 62.85%`** / `57.15 ms`），验证 50%–75% 降维存储节省下近乎零质量损失。
- 完整学术分析与三张瓷白出版级矢量/2x 图表（含透明标注的定制向量旗舰参考轨）详见 `docs/v4/echo-v43-academic-benchmark-paper.md`。

### 3. 双轨版本更新检测与设置中心（Stable / Preview Dual-Channel Updater）
- 新建零外部依赖 `src/update/dual-channel-updater.mjs`、Web 面板 `src/web/public/update-center.js` 与 Rust 桌面端模块 `native/agent-soul-desktop/src/updater_ui.rs`：
  - 严格 SemVer 2.0.0 比较器（完整支持 `-pre.1` / `-rc.1` / `-beta` 预发布语义，同主版本或更高稳定版恒优于预览版）；
  - 三源容错拉取（`agentsoul.ink/version.json` → `agentsoul.ink/api/releases-channels` → GitHub Releases），偏好原子落盘至 `<dataDir>/update-prefs.json`（默认仅稳定版，设置中心一键开关预览版检测与启动自动检查）；
  - 提供 `GET/POST /api/update/prefs`、`GET /api/update/check`、`POST /api/update/dismiss` 路由与清晰区分 `[稳定版]`/`[预览版]` 的非侵入式更新弹窗。

### 4. 开发者账号、插件工坊（Plugin Workshop）全链路与插件热加载隔离
- **开发者账号与插件工坊闭环**（`src/web/dev-account-http.mjs`、`src/harness/package-publisher.mjs`）：贯通注册申请 → 审批登录自动解锁本地开发者模式 → 本地隐私预检与规范化 Manifest → 插件工坊一键投稿 → SHA-256 核验安全安装；全写路由严守回环 + `X-Soul-Token` + 只读门禁，云端凭据仅托管于本地 DPAPI/Vault 绝不明文落盘。
- **插件热加载 staging 隔离**（`src/kernel/plugin-host.mjs`）：插件加载前进入受控 staging 隔离目录，自动改写越界相对 import 为绝对 `file://` URL、保留 `package.json` ESM 语义、通过 junction/symlink 零复制挂载 `node_modules`，并在异常失败时 100% 回收半激活资源与临时目录。

### 5. AuraBot / QQ 分身慢响应、群生图吞图与租约掉线全链路根治（Wave 11）
- 依据生产法医取证报告 `docs/aurabot-v432-diagnosis.md` 彻底闭环 7 项根因：
  - **上下文滚雪球与并发踩踏根治**（`src/aurabot/adapter/native-runtime.mjs`）：新增按 `chatKey` 隔离的串行队列 `enqueueChatTurn`（跨群并发不阻塞、同群严格串行）；为 QQ 会话配置专用预算（群聊 `42K` / 私聊 `56K`、`compactWatermarkRatio=0.72`、`autoCompact=true`）并去除重复灌入的历史消息，保静态 Prefix-Cache；
  - **群生图零静默丢失**：引入 `150s` 回合总预算 + **`28s` 出图后快速收尾看门狗**（收尾文案卡慢时自动带图与自然兜底回复返回）、修复降级/异常路径吞图、非 ASCII 危险文件名自动切换安全 ASCII 副本路径、接入 `onTurnEvent` 实时累加真实 `token_usage` / `cachedTokens`；
  - **租约掉线与高刷盘阻塞根治**（`src/presence/{config,lease,http,coordination-bridge}.mjs`、`src/aurabot/qq-connect.mjs`）：新增零锁零写盘快速验租 `verifyActiveLease()`（仅在剩余 TTL < 50% 时顺带续约）；易失状态原子写跳过同步 `fsyncSync` 并容忍 Windows 瞬态 `EPERM/EBUSY` 短退避重试；出站图片被网关拒收时自动执行 1 次受控 `base64://` 回退（4MB 护栏 + 压缩钩子，严守 `unconfirmed` 墓碑绝不重试）；新增指数退避 + 僵尸 socket 心跳自愈 `createWsReconnectWatchdog`。

### 6. 重型开发工作区原语（Heavy-Dev Harness）、首次引导与 Companion 原生适配层
- **Heavy-Dev 工程原语**（`src/harness/heavy-dev-tools.mjs` 及 Harness 工具桥）：支持真实 Git 根目录自动探测（含 Windows 缺 PATH 寻址 `git.exe`）、零 shell 拼接白名单安全测试门 `harness_run_test_gate`（支持 `node`/`npm`/`cargo`/`pytest`/`go`，屏蔽危险执行注入标志）、无污染本地检查点与显式确认安全回滚 `harness_git_checkpoint` 以及核心重启排空自检 `harness_core_readiness`；
- **首次引导与 Token 热重载**（`src/web/auth.mjs`、`src/web/setup.html`、`src/web/shared/api.js`、`native/agent-soul-desktop/src/setup_wizard.rs`）：支持磁盘 Token 热重载与前端 `refreshInjectedToken` 自动刷新，桌面与 Web 首次引导集成弹性向量模型硬件推荐与一键安装；
- **零副作用 Companion / Zhixin v0.1 原生适配层**（`src/companion/`）：独立按需挂载的多角色作用域记忆、场景状态机、边界净化 Prompt 组装与预设路由，默认零挂载、100% 保持原版单用户 AgentSoul 桌面行为。

---

## 二、学术基准与文档归档
- 学术论文报告：`docs/v4/echo-v43-academic-benchmark-paper.md`（同步共享 BGE v4.3.2 17 系统主表 + 独立分轨 `ECHO-Qwen3-Elastic-Public` 三档 Matryoshka 实测章节）
- 三张瓷白出版级图表（SVG 矢量 + 2x 高清 PNG）：`benchmarks/v4/cn-ecosystem/charts/{pareto,radar,ranking}-v43-cn.{svg,png}`
- 有向信息继承数理文档：`docs/echo-huanqi-directed-inheritance-math.md`、`docs/echo-math-deep-research/`
- AuraBot 诊断与修复报告：`docs/aurabot-v432-diagnosis.md`

---

## 三、发行制品与校验说明
- 正式发行制品（`AgentSoul-Setup-4.3.2.exe`、`AgentSoul-4.3.2-portable.zip`、`AgentSoul-4.3.2-htmlpatch.zip`、`AgentSoul-Mobile-4.3.2-universal.apk`）与 `SHA256SUMS-4.3.2.txt` 随正式打包流水线产出并同步核验发布。
