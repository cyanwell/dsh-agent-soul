# AgentSoul v4.2.2-preview.1 — 预览轨

> **分支轨道**：`v4main` 预览轨（面向共创与前沿体验；稳定轨 `ASstable` 维持 `v4.1.2` 不变，绝不覆盖稳定版）。

## 核心升级

### 1. Wave 8D 灵犀（Presence）跨语言策略契约单点收敛
- 新增共享唯一真相源契约 `contracts/group-policy.v1.json`，并正式纳入 `tools/payload-policy.mjs` 的 `PAYLOAD_TREES` 发版白名单，确保便携包与安装器完整携带。
- 契约显式声明 `schemaVersion`、`policyVersion`、参数安全边界 `bounds`、3 个兼容档（保留 `legacy-node-v1` 300s 与 `legacy-rust-v1` 180s 语义，绝不暗改既有线上配置）以及 12 条跨语言 Golden Vectors。
- Node 侧 `src/events/policy.mjs` / `src/events/engage.mjs` 与 Rust 侧 `native/agent-soul-aurabot/src/chat/group_policy.rs`（编译期 `include_str!` + `OnceLock`）共享同一契约与等价归一化逻辑；`agent-soul-aurabot --lib` **23/23 PASS**，Node 契约与 Presence 租约/Outbox 回归 **31/31 PASS**。

### 2. Desktop 前端低开销物理弹簧动效 Phase 2 + 灵犀单轴事件脉冲时间线
- **主导航滑动霓虹光棱 & 切页轻盈渐入**：`main.rs` 两处顶部导航复用现有胶囊弹簧同步绘制窄霓虹光棱指示线；切页入场仅在 `MotionMode::Full` 且非低功耗时激活 `6px → 0px` 临界阻尼过渡，同时修补 `Reduced` 模式下 `p3r_wipe_progress` 连续重绘路径。
- **ECHO 记忆星图悬停物理弹簧 & 静止零重绘治理**：`panels/echo_panel.rs` 悬停放大与 1-hop 邻接高光升级为 `ui_motion::spring_value` 临界阻尼弹簧，落稳即休眠；同步彻底移除星图空态与静止态的无条件 33ms / 500ms 持续轮询重绘，静止态与 `MotionMode::Off` / `Reduced` / 纯白低功耗模式严守 **0 新增 `request_repaint()`**。
- **灵犀单轴事件脉冲时间线**：`events_panel.rs` `BusOutbox` 新增可折叠单轴时间线，融合 Events / Waker / Ask / Outbox 条目按时间排序并保留原权威数据源；缺少共同稳定 ID 时诚实标注「独立记录 / 关联缺失」，绝不按时间临近伪造因果边。

### 3. ECHO 科研级双时态冲突证据链 + 离线确定性消融 Runner
- **双时态冲突/覆盖证据链**：`src/db/echo-temporal.mjs` 新增纯函数 `computeBitemporalConflictProvenance`，结合事件时间、记录时间、有效时间窗与安全同源 supersede 链生成有界排序修正及 `temporalProvenance` 诊断字段（严格隔离跨 source、歧义 ID 与 append-only 记录）；`src/db/echo-hybrid-search.mjs` 写入独立 `rankScore` 排序，保留原始 `score` 与 `evidenceScore` 不被覆盖，且绝不在 signed rerank 后越权改变 CRAG 判定。
- **离线确定性四臂消融 Runner**：新增 `benchmarks/v3/echo-ablation-runner.mjs`（可通过 `node benchmarks/v3/echo-ablation-runner.mjs` 一键复现），绑定 `corpusHash` / `querySetHash` / `configHash` 三重 SHA-256 指纹，同快照实测对比：

| 消融臂 | Recall@1 | Recall@5 | MRR@10 | 旧事实压制率 | 负样本诚实弃权 | Provenance 完整率 |
|---|---:|---:|---:|---:|---:|---:|
| `full_v422`（全开） | **0.80** | **0.80** | **0.80** | **1.00** | **1.00** | **1.00** |
| `no_bitemporal_conflict` | 0.80 | 0.80 | 0.80 | 1.00 | 1.00 | 0.00 |
| `no_signed_rerank` | 0.80 | 0.80 | 0.80 | 1.00 | 1.00 | 1.00 |
| `lexical_baseline` | 0.60 | 0.80 | 0.70 | 0.00 | 0.00 | 0.00 |

## 校验与门禁摘要
- Node 侧 ECHO / 消融 / 策略契约 / Presence 核心 / 打包安全 / 隐私脱敏：**48/48 PASS**；仓库隐私扫描 0 泄露。
- Rust 侧 `agent-soul-aurabot --lib`：**23/23 PASS**（含 12 条跨语言 Golden Vectors）。
- Rust 侧 `agent-soul-desktop`：全部 `v422_` 动效/时间线测试 + `self_check` + Release 构建 `pathHits=0` 全部通过。
