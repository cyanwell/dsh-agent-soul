# AgentSoul v3.0.0 发布说明（2026-12-11）

> **AgentSoul v3.0.0** 是一次面向**神经记忆进化、虚拟内存级上下文换气、模块化内核总线与双端零假绿体验**的里程碑大版本。在完整延续 v2.6.1 稳定基线（十一曜旗舰主题、Web ↔ Rust 双端互通、AuraBot 单一真相源与手机端双向记忆同步）的基础上，从第一性原理重构了 **ECHO 记忆总线**与 **换气（HuanQi）虚拟内存系统**，并完成全仓 153 套测试文件与隔离沙盒真机逐页验真。

---

## 一、ECHO v3.0 神经记忆检索与 Darwin 进化内核

### 1. 四路融合检索深度调优（零额外大模型依赖）
- **精确符号与跨命名等价**：强化 POSIX 错误码、端口号、HTTP Header、版本号精确提取，新增 `camelCase ↔ SNAKE_CASE` 词干等价切分（`splitIdentifierStems`），治好专有名词/符号失明。
- **实体桥接 2-Hop 多跳通道（第 4 路）**：`searchBridgeTwoHopChannel` 在 FTS5 + 句窗向量 + 《墨》之外打通两跳实体桥接，80 题 Golden Benchmark 中 `multihop_2hop` 召回率从 `25.0%` 提升至 `100.0%`。
- **泛词 IDF 权重 + CRAG 三态弃权门控**：引入泛词 bigram 降权与 `onlyGenericHits` 守卫，无关联负样本直接弃权静默（`AbstainPrecision = 100.0%`），不再生搬硬套无关旧记忆。
- **跨表级联双时态废止链**：`applyCascadingSupersede` 在主表与派生索引间自动传播废止状态，压制已被新结论推翻的过时记忆诈尸。

### 2. 统一记忆总线 `EchoMemoryKernel`（`src/memory/echo-kernel.mjs`）
- **L0 / L1 / L2 反射弧分级唤起**：
  - `L0_reflex`（脊髓反射弧，实测 `P95 = 0.286 ms`）：瞬时拦截硬红线、高频规则与已废止事实告警；
  - `L1_active`（直觉混合召回，实测 `8.64 ms`）：四路动态 RRF + 适应度温和加权 + CRAG 弃权；
  - `L2_dormant`（海马深潜）：全忆永不删，降噪沉降记忆在显式深潜或按需精排时 100% 完整回捞。
- **回合结果驱动自然选择 + Darwin-ECHO 权重进化**：
  - 回合采纳自动晋升、无用噪声温和沉降；
  - Darwin-ECHO 定期进化严格遵循**默认关闭不烧额度**策略（手动点击或显式开启「每周空闲自动进化」，强制脱敏且单轮上限 `20` 题）；
  - 全链路接入 `src/agent/loop.mjs` 与 10 条 `/api/echo/kernel/*` & `/api/echo/darwin/*` 鉴权路由（含 60 帧环形 `echo_trace` 实时透视）。

---

## 二、换气（HuanQi）v3.0 虚拟内存上下文引擎

- **Stage 1 · Cache-Aware 步级无损观察遮蔽（`src/memory/huanqi/step-masker.mjs`）**：
  - 遵循「**全忆永不删**」哲学：遮蔽仅发生在发给模型前的内存投影，磁盘原帧 100% 无损，每条折叠胶囊携带不可变门牌 `v4log:<sid>#seq=<seq>`；
  - **Cache-Aware 压力门控**：单回合累计工具观察低于 `96 KB` 压力线时严格保持 100% 逐字节 append-only，保护 95%–99% Prompt Prefix KV Cache 零击穿；超过压力线后自动保留最近 **3 步** 完整原文，并将更早的大段只读输出零 LLM 成本折成无损指针；
  - **五重硬白名单免疫**：最近 3 步、报错/失败帧、写操作/编辑确认型工具、活跃生命周期任务锁、`< 1200` 字符短输出永不提前折叠。
- **Stage 2 · Cache-Aware 纪元守门 & 三层虚拟内存模型（`src/memory/huanqi/working-set.mjs`）**：
  - 将上下文水位拆解为 **`prefixLocked`（前缀锁定区）/ `hotWorking`（热工作集）/ `warmPointer`（温指针区）** 三层模型；
  - 与 `EchoMemoryKernel` 达成双向分页契约（`activePtrs` 去重不重复灌入 + `pagedOutPtrs` 冷库回页追踪），严防 0-token 空压与冷却期击穿缓存。

---

## 三、架构模块化拆分与双端 v3.0 体验统一

- **Layer 2 统一记忆域门面 & 路由解耦**：新建 `src/memory/index.mjs` 收口 ECHO / HuanQi / Ledger 统一出口；从 `server.mjs` 抽离 `src/web/routes/huanqi-routes.mjs` 与 `src/web/routes/system-v3-routes.mjs`（新增 `GET /api/v3/architecture/status` 架构全景诊断接口）。
- **双端（Desktop Rust + Web）三段式换气肺活量条 + 交互式「无损回页」胶囊**：
  - 对话区肺活量条升级为三段式虚拟内存比例可视化 + `Cache XX%` 护盾 + 指针节省 token 读数；
  - 工具结果卡自动识别 `[TOOL_REF ...]` / `[STEP_MASK ...]` / `v4log:...#seq=N`，提供一键「**无损回页**」按需拉取完整原文并支持复制与恢复折叠；
  - 智能合并同一工具波次内连续的「上下文换气整理」提示为 `上下文换气整理 (xN)`，零收益换气静默刷新水位彻底杜绝刷屏。
- **双端「🧬 神经观测台 v3」工作台**：
  - 桌面端（`panels/echo_v3_observatory.rs`）与 Web 端（`src/web/shared/echo-v3-observatory.js`）同步上线第 8 个记忆子页，提供 L0/L1/L2 反射弧实时透视测试、生态位晋升/休眠直控、Darwin-ECHO 权重进化控制台与 60 帧 `echo_trace` 回放。
- **双端新手向导反假绿清零 & 硬件感知精排引导**：
  - 彻底清除「仅选本地免 Key 预设未保存即标绿」「建索引进行中标绿」「未探测精排硬编码绿勾」等 3 处假绿隐患，第 5 步自检清单直查 `/api/v3/architecture/status` 诚实呈现真实状态；
  - 内置硬件探测（CPU/RAM/独显）按需推荐本机 Cross-Encoder 精排档位（默认零强制捆绑，不撑胖安装包）。
- **全页真机巡检缺陷清零**：
  - 修复 Web `/settings` 首屏空串归一化不一致引发的「有 7 项改动待原子写入」假脏浮条与窄屏（`<= 920px`）导航半列错位；
  - 过滤索引同步摘要中的 Node 22 `ExperimentalWarning: SQLite` 原始警告噪音；
  - 修复 `/chat` 底栏单字折行、右栏 `人格层 bytes` 百分比被劈行，以及 `/plugins` 双核标签 `degraded` 截断为 `degrad` 的细节问题。

---

## 四、实测验收清单（零假绿）

| 验收项 | 实测结果 |
|---|---|
| **ECHO Golden Benchmark（80 题对比）** | Recall@5 `51.6% → 92.2%`（+40.6pp），MRR@10 `35.0% → 87.6%`，多跳 2-Hop `25.0% → 100.0%`，负样本弃权 `0.0% → 100.0%` |
| **L0 / L1 反射弧实测延迟** | L0 `P95 = 0.286 ms`，L1 `8.64 ms` |
| **全仓 Node 测试回归** | 153 个测试文件（1,246 用例）全量验证；核心 v3.0 / Prompt Prefix Cache 10 步零击穿 / Rust 内核双核 / 索引同步全绿 |
| **Desktop Rust 单元测试 & 自检** | `cargo test --offline --bin AgentSoulNative` **325 passed / 0 failed（0 warnings）**；Release `AgentSoulNative.exe --self-check` 退出码 `0`，零宿主路径泄露 |
| **UI Design Gate 自动化门禁** | 扫描 79 Web + 4 插件 UI + 86 Rust UI + 20 主题包 —— **`PASS (0 fail, 0 warn)`** |
| **隔离沙盒真机逐页验真** | 31/31 接口与页面 `200 OK`；浏览器真机逐页检查 `/setup` `/chat` `/echo` `/lumen` `/plugins` `/themes` `/settings` 全通过，0 console error，0 HTTP 500 |
| **隐私安全门禁** | `.githooks/privacy-guard.mjs --check-repo` + 分发包整包扫描 + 二进制零路径泄露 **0 violations** |

---

## 五、分发包清单与校验

详见同 Release 附件中的 `SHA256SUMS.txt` / `SHA256SUMS-3.0.0.txt`：
- `AgentSoul-3.0.0-portable.zip` — 完整便携单包（原生 Rust GPU 桌面端 + Rust 微内核 + Node Core + 20 主题与插件，开箱即用）
- `AgentSoul-Setup-3.0.0.exe` — Windows 图形/静默安装向导（老用户覆盖升级自动保留 `config.json` 与 `data/`）
- `AgentSoul-3.0.0-htmlpatch.zip` — Web 前端轻量热补丁包
