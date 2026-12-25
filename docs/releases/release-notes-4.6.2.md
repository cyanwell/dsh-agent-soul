# AgentSoul v4.6.2 Release Notes

> **状态：正式发行（v4.6.2 · General Availability）**  
> 发布日期：2026-12-25  
> 说明：本文档汇总 AgentSoul `v4.6.2`（`v4main`）的完整变更、基准复核结果与发行制品校验信息。所有核心门禁、隐私检查、主题令牌一致性与原生双二进制自检均已通过。

---

## 一、Wave 1–2：稳定性、安全性与崩溃清零

### 1. Rust 内核（`native/agent-soul-kernel/`）
- **输入校验与资源防护**：修复 Windows 驱动器/ADS/`.` 路径穿越校验（`is_valid_session_id` 严格单段 `Component::Normal`）与 `batch_open_frames` 重复指针字节放大（强制 `emitted_bytes <= max_bytes`）。
- **并发与超时保护**：SQLite 统一 `busy_timeout = 5000` + `query_only = ON`；HTTP 接口启用 `DefaultBodyLimit(16MiB)` 与 `60s` 超时守卫。
- **生产零崩溃向量**：生产代码 `0` `.unwrap()` / `.expect()` / `unreachable!()` / `std::sync::Mutex` / `RwLock`（仅保留 1 处线程池异常显式 `panic!` 守卫）。

### 2. Node 后端稳定性与 ECHO 治理（`src/db/`, `src/web/`）
- **查询非丢弃与阶段耗时遥测**：`echo-query-worker.mjs` 在并发写入时保留已完成的有效结果并支持有界重试；`echo-hybrid-search.mjs` 输出真实 `ftsMs` / `vectorMs` / `ledgerMs` / `cragMs` / `totalMs` 阶段耗时。
- **向量缓存双检与只读审计**：`echo-vector-cache.mjs` 在重试耗尽路径双检 `sourceGeneration` 与 `rebuildRevision`（防脏窗口回退）；新增只读 `tools/audit-meta-sqlite-bloat.mjs`（拒绝写操作 `--vacuum` / `--no-dry-run`）。
- **Fail-Closed 鉴权保持**：`echo-query-http.mjs`、`cognitive-http.mjs`、`auth.mjs` 内外层鉴权严格闭合。

### 3. Rust 桌面端防闪退（`native/agent-soul-desktop/`）
- 修复 7 处 CJK/UTF-8/Unicode 大小写折叠切片 panic 与 38 处越界/防御性 `.get()` 检查。
- 生产代码保持 `0` `.unwrap()` / `.expect()` / `panic!()` / `unreachable!()`、`0` raw emoji（`self_check::tests::test_19`）、零 WebView；保留 `messages_epoch`、`IsWindowVisible` 门控、单调 `Instant` 动画与 `ACTIVE_PALETTE_EPOCH` 缓存。

---

## 二、Wave 3：多线程性能加速、统一管辖与研究算子接线

### 1. Node 多线程 CPU 池（`src/runtime/cpu-worker-pool.mjs` 等）
- 新增有界 `CpuWorkerPool`（`SharedArrayBuffer` 零拷贝分片、空闲自动退出 `.unref()`、超时与 `AbortSignal` 取消、崩溃隔离自动重建）。
- `echo-vector-cache.mjs`、`echo-query-worker.mjs`、`tools/echo-embed.mjs` 全面接入多线程批处理并修复 `bge-small-zh` tier `dispose`/`release` 转发；12 核主机实测 DOT `120k×512` 提速 **3.3×–4.9×**、事件循环阻塞降低 **10×+**（`maxDiff = 0`）。

### 2. Rust 内核多线程化（`native/agent-soul-kernel/`）
- 新增 `resolve_max_threads` 策略与 `tokio::task::spawn_blocking` 卸载，复用空闲零自旋 `ComputePool`；`store::batch_open_frames`、`store::search_all` 与 `ternary_index` Release 实测提速 **1.64×–3.70×**（与串行结果严格一致）。

### 3. Rust 桌面端多线程与零分配热路径（`native/agent-soul-desktop/`）
- 缩略图解码升级为有界 `2..=4` 工作线程池（阻塞 `recv()` 空闲零自旋）；Soul VM 实时画面解码卸载至 `spawn_blocking`（含 `image::Limits` 防炸弹上限与代际丢弃）。
- 星图搜索改用零分配 UTF-8 安全 `contains_case_insensitive`，消除每帧 `ThemeOverrides` 堆克隆；`ion.rs` / `ui_motion.rs` 遗留 P2 收尾完成。

### 4. AuraBot 统一管辖与 ECHO/Huanqi 保真
- `src/aurabot/adapter/native-runtime.mjs` 统一收归 `harnessRuntime.runTurn()`（FIFO 队列、单调安全域隔离与禁 CUA、移除静默裸调 `llm.chat()` 旁路、去重 `history` 注入、生图后异常落盘收尾帧）。
- 补齐 `echo-structural-anchors`（默认关闭特性门）、`echo-kernel`、`echo-pulse-review`、`echo-information-inheritance`、`huanqi` 守恒与匿名统计脱敏接线。

---

## 三、Wave 4：工程闭环修复、契约对齐与回归清零

### 1. 工具报错透传、实测 Token 回填与分层降税（`loop-and-tax-fixer`）
- 修复 `src/agent/loop.mjs` 失败工具吞掉 `stderr`/`stdout`/`output` 问题，保留 `exitCode` 与有界去重报错信息。
- 在 `cache_telemetry` 中回填供应商实测 `providerInputTokens`（缺失严格保持 `null`）。
- 支持 `toolLoadMode: 'full' | 'tiered'` 分层按需工具路由与 `tool_activate_group` 动态激活（默认 `'full'` 向后兼容；`'tiered'` 模式实测 146 个工具仅常驻 28 个，开局 schema token **`30,011 → 3,146`（`-89.52%`）**，`test/v462-loop-stderr-and-tool-tax.test.mjs` `6/6 PASS`）。

### 2. 假开关清零与单源真相（`fake-switch-killer`）
- 真接入 `hmm.enabled` 与 `ledger.enabled`；诚实标注 `ledger.backend` 只读收敛至 SQLite。
- 统一 `update.channel` 与 `dualUpdateRouter` 单源同步；消除 `HOT_RELOAD_GROUPS` 谎报热生效，改为精确字段级 `hotReload`/`restart` 语义。
- 修复 `plugins/soul-vm-bridge/index.mjs` 数据目录读取、`src/kernel/plugin-host.mjs` `plugin.json`/`manifest.json` 兼容、`src/adapters/mcp-tools.mjs` 过时提示文案及 `src/security/write-manifest.mjs` 路由覆盖。

### 3. Rust 跨语言契约与编译清零（`rust-contract-cleaner`）
- `api.rs` `fetch_echo_v4_governance` 仅在 `404 Not Found` 回退，严禁掩盖真实 `401`/`500`/超时错误。
- 补齐 `models.rs` 缺失结构体并对齐 `test/cross-lang-api-contract.test.mjs` 与 `tools/verify-api-contract.mjs` 契约校验；清理 `agent-soul-kernel` 编译警告至 `0 warnings, 0 errors`。

### 4. 回归测试与自检清零（`regression-sweep-fixer`）
- 恢复 `src/acp-server/extensions.mjs` 因合并误回退丢失的 v4.3.3/4.4.0 加固实现（`sanitizeOutboundText`、`handleEchoSearchHybrid`、`openFederatedPointer`、符号链接/Junction 遍历防御与 `log:`/`v4log:` 隔离），修复 `test/v430-mobile-federated-sync.test.mjs` 与 `src/chat/mobile.mjs` 调用链。
- 恢复 `src/session/store.mjs` `deriveAutoTitle` 导出与非聊天入口自动命名逻辑，兼顾 `test/session-auto-title.test.mjs` 与 `test/v302-harness-sidebar-autotitle.test.mjs`。
- 对齐 `test/v462-upstream-pr-merge.test.mjs` 中 `native-runtime.mjs` `const sid` 顶层提升结构断言。
- 修复 3 个过期自测：`tools/echo-authority-http-integration-selftest.mjs`（补齐 `X-Soul-Token` 并断言无 token `401` fail-closed）、`tools/tool-digest-selftest.mjs`（原生编排工具数对齐 `6`）、`tools/selftest.mjs`（对齐 v2.5 `/dashboard` 直接 `200` 诊断页契约）。

---

## 四、150 轮极端模糊 ECHO 大库实验、6 维 Harness 压测与 5 项 P0–P1 收口修复

### 1. 150 轮潮汐酒馆 ECHO 大库实验 & 6 维 Harness 极限压测（隔离沙盒 `127.0.0.1:17310`）
- **ECHO 大库**：2,590 条记忆 × 35 天 × 150 轮（3 段跨天会话），全程 **`errors = 0`**；`totalMs` **`P50 = 47 ms / P95 = 84 ms / avg = 55.6 ms`**（`ftsMs P50 = 12.4 ms`、`cragMs P50 = 0.72 ms`）；`cacheHitRatio` **`avg = 87.6% / peak = 94.14%`**（非零轮 `avg = 90.0%`）；有效记忆与对抗探针（排除 2 道脚本重叠题）人工核对通过 **`26 / 33`（`78.8%`）**，**`staleTrap = 0`**，七大高难对抗组 **`19 / 19`（`100%`）**。
- **6 维 Harness 极限压测（`6 / 6 PASS`）**：S1 工具报错透传自愈 + 40KB 日志定位（`800` 字符 TAP stderr、`calc.mjs` 自愈复测 `pass 2/fail 0`）、S2 `tiered` 动态工具激活（`6,352 → 9,659`）、S3 HuanQi 保真门禁与事实保全、S4 子智能体编排与 `steer`/`abort`、S5 内置 Swarm 蜂群协作闭环、S6 AuraBot 统一管辖 FIFO 串行与防洗白隔离（`social_safe` / `social_isolated`）。

### 2. 5 项 P0–P1 收口修复（`v462-p0-echo-huanqi-loop-fixes.test.mjs` `5/5 PASS` + 沙盒真机 `5/5 PASS`）
1. **P0 原生 `v4-self` 会话开箱自动同步**：新增 `src/memory/v4-self-echo-sync.mjs` 并接入 `src/agent/loop.mjs` `finally` 块，空库启动聊完首轮即自动增量写入 `echo_words=2 / echo_words_fts=2` 并跨会话召回。
2. **P0/P1 查询端元指令前缀剥离**：`src/db/echo-injection-guard.mjs` 新增 `stripPromptWrappers(text, { forQuery: true })` 并接入 `src/db/echo-hybrid-search.mjs`，带 44 字 RP 包装前缀的闲聊由误推 `high(4)` 降至 `abstain(0)` 且 `blindspotTopic` 零前缀污染。
3. **P1 HuanQi 负净释放硬拦截**：`src/agent/context-manager.mjs` 与 `src/web/routes/huanqi-routes.mjs` 默认拒绝非正收益压缩（返回 `compacted: false, skippedReason: "no-net-savings"`）。
4. **P1 `maxSteps` 触顶无工具收尾**：`src/agent/loop.mjs` 在步数耗尽时强制追加 `tools = []` 收尾调用（`maxSteps: 1` 实测返回 52 字非空总结），杜绝空回复 `""`。
5. **P1 `providerInputTokens` 实时回填**：`src/agent/loop.mjs` 将实测值同步至 `reconciliation` / `sixSlots.reconciliation` / 顶层快照（4 轮真机实测 `27649 / 28893 / 29058 / 27618`，缺失严格保 `null`）。

---

## 五、基准复测、代码签名与全链路工程闭环

- **Darwin 80 空载满分复测（`score = 100.0`）**：`test/v262-darwin-echo-evolution.test.mjs` 独立顺序实测 **`7/7 PASS`**（`>= 95` 门槛未改动），6 项准确率全满分（`RecallAt5 / MRRAt10 / StaleFactSuppressionRate / NegationTop1Acc / AbstainPrecision = 1.000`，`FalseAbstainRate = 0.000`，`OverallTop1Acc = 1.000`）；空载稳态延迟 **`Avg = 13.778 ms / P95 = 25.159 ms`**、`latencyPenalty = 0`、**`score = 100.0`**（冷启动首轮 JIT 预热同步标注：`Avg = 17.719 ms / P95 = 30.283 ms`，`score = 99.86`）。
- **ECHO 4.7 同库 OOV A/B 干净沙盒复测（正例 `6/6` + 负例 `3/3`）**：保留 3,594 条酒馆记忆种子与业务事实，在干净独立沙盒复测 9 探针，**正例 `6/6` 全挽救**（均 `oov=false, 4 hits`），**负例 `3/3`（`P46_Irrel_clouds`、`OOV_Neg_rain`、`OOV_Neg_jade`）全部严格 `abstain(0)`**，零 RP 前缀污染。
- **Harness Extreme 全套复测（`6/6 PASS`）**：按接口契约（`userMessage`）完整顺序重跑 S1–S6 全套极限压测场景，`harness-extreme-report.json` 记录 **`6/6 PASS`**（含 S1 工具 stderr 自愈、S2 tiered 动态工具激活、S3 HuanQi 换气保真、S4 子智能体编排与 `steer`/`abort`、S5 内置 Swarm 蜂群协作、S6 AuraBot 统一管辖 FIFO 与安全域隔离）。
- **Authenticode 代码签名与发布工程闭环**：
  - **代码签名**：本版 Windows 二进制（`AgentSoulNative.exe`、`AgentSoul.exe`、`runtime/SecretStore.exe`、`app/4.6.2/bin/agent-soul-kernel.exe`、`AgentSoul-Setup-4.6.2.exe`）均采用 **Authenticode 代码签名（RSA-3072 SHA-256 + DigiCert RFC3161 时间戳）**；对应公开公钥证书已随仓附于 [`certs/AgentSoul-CodeSigning.cer`](../../certs/AgentSoul-CodeSigning.cer)（仅含公钥，不含私钥）。由于为开源项目自签发行证书，外部机器若需消除 Windows SmartScreen 未知发布者提示，可先将 `certs/AgentSoul-CodeSigning.cer` 导入当前用户「受信任的根证书颁发机构 / 受信任的发布者」，或由发行方/企业构建者通过 `AGENT_SOUL_SIGN_THUMBPRINT` 替换为商业 OV/EV 证书指纹重新签名。
  - **原生 `gh` CLI 发布回退**：`tools/publish-release.ps1` 支持在未配置 PAT 或 REST 返回 `401` 时自动无缝回退至官方 `gh` CLI（仅通过 `gh auth status` 校验会话，不读取/打印任何 token），完整覆盖创建/更新 Release 与 `-Replace` 资产覆盖上传。
  - **全隔离沙盒 E2E 安装验证**：`build/Setup.cs` 新增沙盒环境变量钩子（独立卸载注册表键、独立快捷方式根目录与安装探测隔离），配合 `tools/verify-setup.mjs` 在不影响宿主机现役实例的前提下闭环验证「静默安装 → 11 项文件与沙盒注册表/快捷方式核查 → 启动 `AgentSoul.exe` + Core → 随机端口 `/api/status` HTTP 200 → 静默卸载清理且保留用户数据」。
  - **制品白名单与零泄露**：发行包通过 `tools/payload-policy.mjs`（`trackedOnly: true`）白名单生成，`bin/AgentSoulNative.exe` 与 `bin/agent-soul-kernel.exe` 均已通过本机用户路径零泄露扫描；精确字节数与 SHA-256 校验值见下方发行制品表及同目录 `SHA256SUMS-4.6.2.txt`。

## 六、发行制品与 SHA-256 校验表

> 注：本版制品已启用 Authenticode 代码签名（RSA-3072 SHA-256 + DigiCert RFC3161 时间戳；公开公钥见 [`certs/AgentSoul-CodeSigning.cer`](../../certs/AgentSoul-CodeSigning.cer)，外部机器如需消除 SmartScreen 提示可导入该 `.cer` 或替换为商业 OV/EV 证书指纹）。请下载后同时核对下方 SHA-256 校验值与同发行页 `SHA256SUMS-4.6.2.txt`。

| 文件 | 大小（bytes） | SHA-256 |
| --- | ---: | --- |
| `AgentSoul-Setup-4.6.2.exe` | `186336576` | `dd33e17ed1211e4dab54fc9003e488d547bfb806fb68753be0da4e5b291af8e0` |
| `AgentSoul-4.6.2-portable.zip` | `186144077` | `c51067644063dbd6fd9a294883a719436fccc63e7279539fb04bab561663fed7` |
| `AgentSoul-4.6.2-htmlpatch.zip` | `1934400` | `ce2792c3e7728c4d204dbb1379bd78df375a076cbb1d3677754146b180e209a0` |
| `SHA256SUMS-4.6.2.txt` | `429` | `8be93b2f7b00608682377ca5ba5c618a728d23dec4f29b6d4e32314d30c18586` |
