# AgentSoul v4.5.2 Release Notes

发布日期：2026-12-24

AgentSoul v4.5.2 是一次数理内核增量加固版本，聚焦三项独立可验证的纯函数能力：ECHO-Pulse 有界投影算子、Huanqi 传递谱系门控与代际去重状态机、以及耐久度格偏序局部遮蔽层与 1-Hop 派生级联失效句柄。三个新增核心模块均为仅导入 `node:crypto` 的零外部依赖叶子模块，严禁回指 `echo-kernel.mjs` 或 `context-manager.mjs`，所有既有对外接口与默认调用路径保持 100% 向后兼容。

---

## 一、核心变更

### 1. ECHO-Pulse 有界投影算子（`src/memory/echo-pulse-projection.mjs`）
- **定位与导出**：纯叶子模块（仅导入 `node:crypto`），完整导出 `MAX_VISIBLE_NODES`、`MAX_QUADRANT_SLOTS`、`QUADRANTS`、`EPISTEMIC_STATES`、`OFF_SCREEN_REASONS`、`EDGE_FAMILIES`、`isValidProofKey`、`canonicalDigest`、`directedEdgeKey`、`slotToCoords`、`projectEchoPulseAtlas`、`verifyEchoPulseProjection`；并由 `src/memory/echo-pulse-review.mjs` 文件末尾透传导出 `projectEchoPulseAtlas`、`verifyEchoPulseProjection`（既有行未改动）。
- **数理覆盖（定理 1–4）**：
  - 投影守恒往返重构与 `supplementEdges` 无损节点/边双分区；
  - `JSON.stringify` 无碰撞有向多重键与交换结合重边归并；
  - Pass 1 同象限锁槽 + Pass 2 `(priorityBucket, canonicalId)`，实现置换无关的稳定槽位与规范跨象限迁移；
  - 隐私隔离：对 `permission_denied` 条目仅计入 `redactedReviewCount`，不向投影摘要泄露受限 ID；
  - 支持可选 `expectedLedgerFrozen` 绑定校验与多跳锚定双界校验。
- **门禁与 MINOR 封口**：严守 13 组门禁编号（`GATE_00`–`GATE_12`）、共 20 项 Fail-Closed 不变量校验（`gatesPassed: 20`），本版补强两项校验：
  - `GATE_01_INVALID_LIMITS`：`proj.limits` 若存在必须为非数组对象，且 `maxVisible` 为 `1..32` 整数、`maxPerQuadrant` 为 `1..8` 整数；
  - `GATE_10_SPILLOVER_ORDER_VIOLATION`：`pulseSummary.spilloverReviewIds` 原数组顺序必须严格等于按 `compareCanonicalIds` 排序后的规范序（逆序/乱序均拒绝）。

### 2. Huanqi 传递谱系门控与代际去重状态机（`src/memory/huanqi/lineage-epoch-guard.mjs`）
- **定位与导出**：纯叶子模块（仅导入 `node:crypto`），导出 `sha256RawBytes`、`sha256LfHex`、`createCountReadsProxy`、`verifyDerivationLineage`、`transitionCompactionEpoch`、`verifyCompactionTransition`；并经 `src/memory/huanqi/index.mjs` 新增 `export * from './lineage-epoch-guard.mjs';` 统一暴露。
- **定理 5–6 与 TOCTOU / 读数代理加固**：
  - `verifyDerivationLineage` 在循环开头将每条记录的全部标量字段（`scope`、`id`、`key`、`source`、`start`、`end`、`state`、`count`、`pending`）以及 `parts` / `parents`（含 `length`）一次性单读入局部变量快照，避免标量与数组 getter 二次读取导致的 TOCTOU；
  - `createCountReadsProxy` 在既有拦截基础上补齐 ES2023+ 数组方法 `concat`、`toReversed`、`toSorted`、`toSpliced`、`with`、`toString`、`toLocaleString` 以及 `ownKeys` trap（确保 `Object.keys`、`Reflect.ownKeys`、`for..in` 均计入读数），并在禁用/拒权场景保持零读；
  - 返回结果深冻结且 `grantsPermission: false` 为不可写、不可配置 data descriptor。
- **向后兼容接线与缺陷修复**：
  - `src/memory/huanqi/dsb-packer.mjs`：新增并导出 `filterCandidatesByLineage(candidates, { lineageRecords, lineageOpts } = {})`。`packContextWithDsb` 在**未传 `opts.lineageRecords`** 时保持原有行为零变化（不增任何字段）；传入时先经谱系校验过滤，同步过滤并重映射 `couplings`、`opts.pairCouplings`、`opts.atomicGroups`，并在全部返回路径附带 `lineageRejected` 与 `metrics.lineageRejectedCount`。Wave 1 红队验收发现 `remapPairCouplingsList` 使用 `!== undefined` 与 `mergeCouplingsWithPairCouplings` 的 `??` 不一致（`{ uIdx: null, fromIdx: 2 }` / `{ vIdx: null, toIdx: 2 }` 会发生索引错位），已通过新增 `pickFirstNonNullishKey` 修复并补回归断言。
  - `src/memory/huanqi/context-compiler.mjs`：保持既有 `reconcileHandoff(sections, presented, cold, denied)` 签名和行为不变，新增并导出 `reconcileCompactionEpochHandoff({ sections, prevPresented, prevDenied, nextHotWindow, newDenied, cold })`，按 $D_{e+1}=D_e\cup D_{\text{new}},\, P_{e+1}=(P_e\cap H_{e+1})\setminus D_{e+1}$ 计算并校验代际迁移后复用 `reconcileHandoff`。

### 3. 耐久度格偏序局部遮蔽层与 1-Hop 派生级联失效句柄（`src/memory/echo-durability-handles.mjs`）
- **定位与导出**：纯叶子模块（仅导入 `node:crypto`），导出 `DURABILITY_LEVELS`（`Object.freeze(['temporary', 'stable'])`）、`resolveDurabilityOverlay`、`createDerivedHandleRegistry`；并由 `src/memory/echo-proof.mjs` 文件末尾透传导出（既有行未改动）。
- **定理 7（耐久度格偏序局部遮蔽）**：
  - 统一对 `r.id`（及 `topic`、`target`、`targets[]`、`coexistsWith[]`）执行 `.trim()`；
  - 严拒 `stable + overlay_partly` 与 `temporary + assert`（`invalid_durability_action`）、缺失或非合法目标的 `overlay_partly`（`invalid_overlay_target`）、包含非字符串/空白/稀疏元素的 `targets`（`invalid_retire_target`）；
  - 使用单读快照与 `structuredClone` 校验 `value`，捕获函数、`Symbol`、`WeakMap` 等不可克隆类型并返回冻结 `invalid_value`（不抛未捕获 `DataCloneError`）；
  - 保留禁 `stable` 带 `end`、跨 `topic`/复数 `targets`/`correct` 禁退役 `stable`、禁 `temporary` 退役 `overlay_partly`、精确 `slice` 优先及深冻结保护。
- **定理 8（1-Hop 派生级联失效句柄）**：
  - `sourceId` 在 `putSource`、`withdrawSource`、`derive`、`read` 全链路统一 `.trim()`；
  - 采用原始字节 SHA-256 严格区分 CRLF 与 LF；`rev` 严格单调递增；`withdrawn` 状态不可逆、禁止复活；
  - 句柄记录 `issuedAt`，当 `read()` 遭遇 `now < h.issuedAt` 时返回冻结 `{ status: 'not_yet_valid', text: '' }` 且不删除合法句柄；错 `targetScope` 与 `NaN` 同理不误删，防外部输入引发 DoS；
  - 禁止 2-hop 再派生，测试注入钩子不暴露在返回对象上，返回值深冻结且 `grantsPermission: false` 为不可写、不可配置 data descriptor。

### 4. 统一入口与版本升级
- `src/memory/huanqi/index.mjs`：新增 `export * from './lineage-epoch-guard.mjs';`（保留原有导出顺序与 CRLF 风格）。
- `src/memory/echo-pulse-review.mjs`：末尾追加 `export { projectEchoPulseAtlas, verifyEchoPulseProjection } from './echo-pulse-projection.mjs';`（既有行零改动）。
- `package.json`：`"version"` 由 `"4.5.1"` 更新为 `"4.5.2"`。

---

## 二、验证结果与边界说明

### Wave 1 实测结果（独立红队与回归已通过）

| 测试范围 | 用例结果 | 备注 |
|---|---|---|
| `test/v452-echo-pulse-projection.test.mjs` | **8 / 8 PASS**（758ms） | 覆盖定理 1–4、端到端四象限、`limits` 与 `spilloverReviewIds` 负例、零回指 |
| `test/v452-durability-handles.test.mjs` | **8 / 8 PASS** | 覆盖定理 7–8、`echo-proof.mjs` 透传、防 DoS 与零回指 |
| `test/v452-huanqi-lineage-epoch.test.mjs` | **12 / 12 PASS** | 覆盖定理 5–6、TOCTOU 单读、`CountReadsProxy` 新方法/`ownKeys`、`null ?? fallback` 回归 |
| Wave 1 `v452` 新测试小计 | **28 / 28 PASS** | `8 + 8 + 12 = 28`，0 失败 |
| `test/v440-proof-and-competition.test.mjs` | **8 / 8 PASS** | 与 `v452-durability-handles`、`v451-echo-math-core` 同批跑通（合计 31/31，1121ms） |
| `test/v451-echo-math-core.test.mjs` | **15 / 15 PASS** | 同上 |
| `test/v4-w3-dsb-packer.test.mjs` | **6 / 6 PASS** | 与 `v452-huanqi-lineage-epoch`、`v330-ccp-focus-manifest` 同批跑通（合计 26/26，3561ms） |
| `test/v330-ccp-focus-manifest.test.mjs` | **8 / 8 PASS** | 同上 |
| 隐私门禁（`privacy-guard.mjs --check-repo`） | **PASS** | 2,709 tracked / 2,556 text / 153 binary skipped |

- 以上 Wave 1 数据来自独立验收阶段实测：`v452` 新测试 **28/28**，`v440`/`v451`/`v4-w3`/`v330` 对应回归 **37/37** 全绿（合计 **65/65**），同时完成对抗爆破（含捕获并修复 `dsb-packer.mjs` `null ?? fallback` 索引错位问题）。
- **Wave 2 终审状态**：待 `verifier` 终审执行 `npm run check`、全部关键既有回归套件与仓库隐私门禁并核对最终实测数字后回填确认；本说明不预写未执行测试的结果。

### 已知边界与非阻塞观察
1. `src/memory/echo-pulse-projection.mjs` 的 `GATE_01` 当前未拒绝通过原型链继承 `maxVisible`/`maxPerQuadrant` 的 `limits` 对象（如 `Object.create({ maxVisible: 10, maxPerQuadrant: 5 })`），但数值范围边界仍受严格校验。
2. `src/memory/echo-durability-handles.mjs` 中若 `value` 为 `Map`/`Set`，`Object.freeze` 无法冻结其内部条目。
3. 上述两项均不构成安全边界或数理不变量绕过，记录在此供后续演进参考。
4. 全部新实现均为纯原创逻辑，不包含任何闭源模板源码拷贝与隐私信息，且未改变既有默认检索与打包行为。
