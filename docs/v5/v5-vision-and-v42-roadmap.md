# AgentSoul v5 长期演进愿景与 v4.2.x 渐进路线图

> **定位**：确立 AgentSoul 从 v4.2.x 预览轨向 v5.0 跃迁的四大战略支柱与分阶段交付节奏。
> **轨道纪律**：稳定轨 `ASstable` 严守生产级验收；所有前瞻性实验与架构演进在 `v4main` 预览轨分小步（`v4.2.0-preview` → `v4.2.1-preview` → `v4.2.2-preview` → `v5.0`）稳步推进，每一步均配全量回归与独立 QA 守门，不留技术债。

---

## 一、v5 四大终极愿景

1. **移动端全面接手与全能力对标同步**
   - 承接 `mobile/`（Android / iOS SwiftUI / 鸿蒙 NEXT + Rust FFI 18 + MEMSYNC + ACP 远程灵魂协议），打通 PC Core `/api/acp/ws` 与移动端双向无缝连接、会话续聊、工具审批同步、记忆增量同步与灵犀状态同步。
2. **ECHO 记忆达到生产科研等级 & 换气上下文管理大幅创新**
   - 坚持「全忆原话零静默丢失 + 数学可证不变量 + 跨基准客观实证」：推进双时态 `(v, τ)` 查询代数、多跳跨会话图桥接、离线 RSI 可逆进化事务仓（GeneVault）、dSB 三态打包与 VCTX-100M 虚拟上下文生产级融合、以及跨 LongMemEval / LoCoMo / Hive / Golden 统一基准 v3 的科研级可复现高分与低延迟。
3. **前端设计超级进化（低性能开销 × 高震撼动效与信息密度）**
   - 继承 Tide R2 × HORIZON×P3R 液璃典藏设计语言，严守低功耗 / 零空闲重绘 / 单层 L1 折射 / 60fps 帧率预算；在此底座上引入物理弹簧微动效、流式粒子与光刃响应、以及第一性白盒可视化（记忆召回归因、换气六槽实时透视、Harness 工程驾驶舱、灵犀活体脉冲）。
4. **全面架构优化与模块收敛**
   - 收敛双套重复逻辑（如 Rust/Node 双套灵犀策略、内存假壳 → SQLite WAL 持久化）、将大库扫描与重计算下沉至 Rust Kernel / Worker 线程、建立严格的前后端契约测试与分轨 CI 门禁。

---

## 二、v4.2.x 渐进式迭代路线

| 预览版本 | 核心主题 | 关键交付与实测目标 |
|---|---|---|
| **`v4.2.0-preview.1`**（当前施工中） | **「棱镜 · Prism」底座与白盒可视化首秀** | • 对齐 `origin/dev`：`mobile/` 0.4.0 (FFI 18 + iOS + 鸿蒙)、`src/acp-server/` (`/api/acp/ws` 4/4 PASS)、`plugins/live-voice/`<br>• 社区缺陷清零：PR #63 增强、PR #64 重写 (`/RESTART` + `csc /langversion:5`)、Issue #60 (`mount-preflight` 独占空库)、Issue #40 (`TaskWatchdog` 4 项行为监督)<br>• ECHO v4.2 双破局：中英双时态 `echo-temporal.mjs`、双语多跳 + 会话多样性配额、CRAG 软分层、清零 3 处数学反例<br>• 点亮 Wave 6 Harness v4 SQLite WAL 持久化装配 + 六槽/dSB 实时遥测<br>• 桌面端落地：ECHO 白盒归因 + GeneVault/Isotropy 观测台 + Harness 工程驾驶舱 + 换气六槽/dSB 透视 |
| **`v4.2.1-preview`** | **移动端真机联调闭环 & 换气/ECHO 深度实证** | • 跑通 PC Core `/api/acp/ws` ↔ 移动端 FFI 18 真实配对、远程会话、工具审批与 MEMSYNC 双向同步（含桌面端手机配对页一键显示 ACP 端点与连接健康度）<br>• 在 `LongMemEval_S` / `LoCoMo` / `Hive-Memory-Bench` 统一基准 v3 上完成 ECHO v4.2 配对实测，用真实逐类提分数据继续调优多跳与时序召回<br>• 换气检查点时间旅行（Checkpoint Diff & Rewind）后端 + 前端初版 |
| **`v4.2.2-preview`** | **低开销炸裂动效体系 & 架构深水区收敛** | • 前端动效引擎升级：GPU 轻量 SDF 光刃扫掠、标签页弹簧跟随滑块、记忆星图力导向交互动效、六槽呼吸流光与灵犀脉冲时间轴（严格保持空闲 0 repaint 与纯白低功耗零开销退避）<br>• 架构收敛：收口 Rust/Node 双套灵犀策略（Wave 8D）、将大库 ECHO 巡检/增量扫描进一步下沉至 Rust Kernel / Worker 消除主线程毛刺<br>• 全面红队压测，为晋级 `ASstable` 稳定版及迈向 v5.0 铺平道路 |
