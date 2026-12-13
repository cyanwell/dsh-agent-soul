# AgentSoul v4.0 架构与前端设计审查蓝图

已只读审阅 Wave 3–5 开发规格、开发者账号草案，以及现有 ECHO 检索、六槽上下文、PTC、WebUI 主题系统和 Native 桌面布局。

**核心结论：建议在实施前冻结 8 项集成不变量。** 其中 Signed-Edge 的严格胜出条件、dSB 的硬预算定义、GeneVault 的跨文件事务、Darwin 的盲测统计口径，均存在仅按当前规格实现却无法满足验收的风险。

以下区分现有代码行为、规格要求与建议补充的设计契约。尚未实施的模块按预防性审计处理。

---

# A. Wave 3–5 算法与集成风险审计

## A1. P0｜覆写关系的身份碰撞与负边反向传播

**涉及** `echo-graph-builder.mjs`、`echo-hybrid-search.mjs`、`echo-kernel.mjs`、`echo-graph-hmm.mjs`

现有代码存在四个容易被忽略的集成点。

- `normalizeAnchorPtr()` 和 `canonicalPtrKey()` 会将 `v4log:` 与 `log:` 归并，精确覆写时可能跨来源误伤。
- `upsertBidirectionalEdge()` 默认双向写边，直接复用会制造反向覆写。
- `ge` 表只有 `kind` 与 `weight`，HMM 当前对未知边型使用 `0.55` 正向系数，可能让覆写边重新给旧事实加分。
- `buildMoAnchorEdges()` 的增量水位依赖 `mo_ledger.row_id`，单独追加废止记录可能完全漏建。

**必须冻结的不变量**

1. 原话身份使用 `(echoSourceId, namespace, sessionId, seq)`，跨命名空间等价必须有显式来源映射。
2. `conflict_supersede` 只写 `new → old`，库内权重保持非负，由 `kind` 推导极性。禁止进入普通 HMM 正向传播、节点度数和正边采样。
3. 为废止旁路表独立维护增量水位。纯作废 `new_mo_id=null` 只标记失效，不生成替代节点。
4. `append_only`、共享活跃锚点、无精确证据的词面命中禁止生成负边。`lexical_strict` 降级为诊断字段。

**对抗用例**　构造两个来源相同会话号、相同序号的原话，仅废止其中一个。再加入共享锚点、纯作废、三节点环和超过 16 跳的链。断言无误伤、无虚假终点、无反向边、无 HMM 正向增益。

> 建议首版将冲突边单独存储或构造为查询期侧表，避免修改既有图遍历语义。

## A2. P0｜Signed-Edge 公式无法保证严格胜出

**涉及** `echo-signed-rerank.mjs`

设旧节点基分为 1，新节点为 \(r\)，仅有一条覆写边，且旧节点分数尚未截断到零，则

\[
S_{new}-S_{old}=r-1+(\lambda_-+\eta)w\sqrt r
\]

当 \(r=0.5\) 时，规格要求严格胜出，意味着

\[
(\lambda_-+\eta)w>1/\sqrt2\approx0.707107
\]

但规格允许任意非负边权。

**已复算反例**　取 \(w=0.01,\lambda_-=1,\eta=0.15\)，得到新节点 `0.501061`、旧节点 `0.992929`，直接违反硬不变量。两节点同为零分时问题更加明显。

**建议采用两阶段求解**

- **连续评分**：冻结输入分数，按规范化边序累积增量，最后一次性截断。正边去重，负边只对目标减分。限定 `ageHours≥0`、`H>0`、全部参数有限，避免负年龄破坏 \(\kappa\) 非负性。
- **离散次序投影**：在已验证无环的覆写关系上，对满足胜出条件的边按逆拓扑序投影，确保新节点至少领先一个最终输出精度单位。保留独立的 `evidenceScore` 和 `rankScore`，投影不得增加证据置信度。
- 无边直接返回原始基分，避免 `Float32(0.1)` 破坏严格相等。最终次序应覆盖现有六位小数序列化。

**对抗用例**　零权、零分、极弱边、强正边围绕旧节点、重复边、随机打乱边顺序、未来时间戳、`NaN`、`1+10⁻⁸` 与 `1` 的 Float32 同值。

验收应同时验证**数学方向、最终序关系、输入排列稳定性**。

## A3. P0｜多次降权、异步精排错位与 CRAG 证据污染

**涉及** `echo-hybrid-search.mjs`、`echo-reflex.mjs`、`echo-kernel.mjs`

当前检索链在 Ledger 原始评分、RRF 融合、精排融合、L0 刷新等位置均存在废止处理。直接追加 Signed Rerank 容易重复惩罚。L1 后续还会乘 fitness 并重新排序。

建议冻结调用顺序：

```text
召回与权限过滤
  → 精确废止证据解析
  → RRF + L0 合并
  → notApplicableWhen 过滤
  → Cross-Encoder 收集分数
  → 异步返回后刷新 Ledger 有效性
  → 按原候选身份绑定精排结果
  → Top-48 Signed Rerank
  → CRAG
  → Reflex / Kernel 最终过滤、次序与证据复核
```

| 不变量 | 实施要求 |
|---|---|
| 废止惩罚幂等 | 明确 `×0.25` 的唯一计分阶段，独立记录图增量，禁止同一倍率层层叠乘 |
| 身份稳定 | 异步阶段使用稳定 `candidateKey`，过滤、排序后重新建立 `id → idx` |
| 证据不可伪造 | `signedScore` 不得写入 `rerankProb`、`vectorScore`、`zScore` |
| 开关可复算 | `enableSignedRerank=false` 仅关闭图重排，精确废止保护继续有效 |
| 末端一致 | `cleanResultItem()`、Reflex、Kernel 保留 `suppressedBy`、证据来源、版本与几何帧标识 |

**对抗用例**　在精排 Promise 等待期间插入废止记录，让新旧节点分居第 14/15、48/49 名。分别模拟插件拒绝执行、乱序返回、部分分数缺失、L0 提升和 L1 fitness 反转。最终不得复活历史结论，也不得用图分数解除 OOV 硬锁。

## A4. P0｜dSB 与 VCTX 双重预算仲裁导致隐性超窗

**涉及** `dsb-packer.mjs`、`context-manager.mjs`、`budget-arbiter.mjs`

当前 `assembleSixSlotMessages()` 会二次裁剪素材，`runtimeTail` 还有标题、信封、提醒和分隔符成本。规格只统计 `+1/-1` 会漏算 `0` 折叠门牌。

**统一成本模型**

\[
C(s)=C_{envelope}+\sum_i
\begin{cases}
C_i^{full}&s_i=+1\\
C_i^{ptr}&s_i=0\\
C_i^{warning}&s_i=-1
\end{cases}
\]

例如预算 100，硬约束 90，两个折叠门牌各 9，实际已经达到 108。

建议由 `budget-arbiter` 唯一分配剩余预算，dSB 只消费分配给自己的额度。

1. 先扣除固定槽位、导航、输入保留和固定包尾成本。
2. `remaining<512` 时走现有安全整轮裁剪，当轮重算。重算后仍不足 512，禁止换入 L0 页。页预算上限 6,000。
3. 硬约束先锁定，若最低可行成本已经超窗，显式返回 `INFEASIBLE_HARD_BUDGET`，禁止静默删除红线。
4. dSB 固定初值，30–40 步辛欧拉。越界时钳制位置并清除向外动量。每次降级重新计算含耦合项的边际损失与实际节省 token。
5. 冗余负耦合不能自动获得反事实警示资格。`-1` 必须绑定真实冲突证据。
6. 最终按渲染后的完整报文复核预算，禁止后续通用素材裁剪器再次移除硬约束。

**对抗用例**　测试 `511/512/1023/1024`、超长门牌、警示比正文更长、全部硬约束、负耦合但无冲突、30 轮连续增长、多工具并行返回。断言 `overflows=0`、工具配对完整、稳定前缀不变、同输入十次逐位一致。

**规格补丁**　提前固定 dSB 目标函数和三态耦合解释。启发式求解无法普遍证明优于 Greedy，可将 Greedy 可行解作为保底，并在报告中分别列出原始 dSB 和保底后收益。

## A5. P0｜GeneVault 原子指针无法独自保证事务一致性

**涉及** `echo-gene-vault.mjs`、`echo-evolution.mjs`、`echo-kernel.mjs`

现有 `rollbackGenome()` 会截断历史，`setDefaultEchoGenome()` 又具有进程级共享语义。迁移后最危险的情况是请求使用旧基因、新几何帧和新索引的混合结果。

**建议将一次激活定义为完整版本束**

```text
RecallSnapshot
├─ versionId / activationEpoch / genomeParams
├─ geometryFrameId / frameContentHash
├─ corpusCompatEpoch / indexEpoch
├─ graphPolicyVersion / fitnessPolicyVersion
└─ schemaVersion / contentSha256
```

- 版本文件永久不可变。状态从追加日志推导，摘要覆盖规范化内容，排除摘要自身。
- 发布使用跨进程单写者与 `expectedActiveEpoch` 比较交换。发布票绑定候选摘要、分区指纹、评测器、适用域和签认记录。
- 持久化顺序采用 `PREPARE → fsync → 原子替换指针 → COMMIT`。事务 ID 同时用于票据消费和崩溃恢复，防止重放。
- Recall 在首个异步操作前获取快照，L0/L1/L2、Worker、二次精排和缓存共享同一束。Worker 传纯数据或版本索引，避免直接传递包含 `project()` 函数的几何对象。
- 至少保留两套经验证的兼容版本。回滚只切策略与派生视图，保留原始日志及最新合法人签记录。

**对抗用例**　两个进程同时消费同一发布票、指针替换后日志写入前中断、损坏摘要、相同 `frameId` 但内容发生变化、长召回期间连续激活与回滚。

**验收**　100 次故障演练，每次恢复 ≤60s，零混读、零重复消费、零受保护记录丢失。

## A6. P0｜Darwin 探索底噪失效、盲测泄漏与预算失真

**涉及** `darwin-search.mjs`、`darwin-evaluator.mjs`、`echo-rsi-merge-gate.mjs`

### 数值契约

Qutrit 旋转后先归一化振幅，再对**概率**应用底噪。

\[
q_i=\frac{a_i^2}{\sum_j a_j^2},\qquad
p_i=f+(1-3f)q_i,\quad 0.02\le f<1/3
\]

直接对概率执行 `max(p,0.02)` 后重新归一化，会将底噪降至 `0.01923077`。若需要回写振幅，采用确定性的符号约定与 \(\sqrt{p_i}\)。

- 每步检查有限性、归一化误差 `<10⁻⁵`、`min(p)≥f`。
- sep-CMA-ES 限制正对角方差及步长范围，禁止零方差吸收态。
- MAP-Elites 使用预登记的外部特征划格，小样本回退 `static`，线上只读。
- 白名单参数 ≤8 维，在规范化、裁剪之后再次验证，禁止改变硬拒答及授权规则。

### 实验契约

Wave 4 名称写“四路”，实际列出了五个可独立比较的方法。建议报告明确拆为五行，MAP-Elites 单列档案策略。

- 相同种子、数据、候选评估次数、时间限制及缓存策略。
- `dev` 搜索进程无保护集读取能力。每方法仅冻结一个最终候选，独立 Gate 一次性评阅。
- 多种子方差在 `dev` 报告。若需要 holdout 的置信区间，使用冻结候选的配对样本簇统计，禁止以重复选优制造多种子盲测成绩。
- 合成数据、分区泄漏、缺失签认、任何硬门禁失败均直接拒签。

**对抗用例**　初始振幅 `[1,0,0]` 连续旋转十万步、近零方差、重复裁剪产生同一候选、dev 大涨但 forward 退化、合成 Embedder 改标签、重复提交同一冻结候选。

## A7. P0｜VCTX 字节分页、流式脱敏与跨 Realm 输出失配

**涉及** `ptr.mjs`、`corpus-pager.mjs`、`src/harness/ptc-runtime.mjs`、`ptc-worker.cjs`

实际 PTC 位于 `src/harness/`，并已具备异步脚本包装、Worker 执行、VM 内 JSON 解析及超时管理。

| 风险 | 必须实施的约束 |
|---|---|
| 门牌解析 | 新增独立 `parseCorpusPtr()`，严格区分页号和结果摘要。语料 ID 仅查挂载注册表，禁止解释为文件路径 |
| 字节分页 | L0 按 2,048 字节定位，使用增量 UTF-8 解码与跨页字符归属规则。100 MiB 精确对应 51,200 页 |
| 行分割 | 256 KiB 异步块读，保留跨块残行和 CRLF 状态，为极长无换行输入设置有界处理策略 |
| 隐私 | 先识别完整逻辑记录，再向 reducer、L0、预览、日志、检查点和落盘结果交付脱敏内容。跨行私钥需状态机 |
| Realm | 在 VM 自身环境重建 JSON 值，禁止宿主可调用对象透传。拒绝非有限数、循环引用及未经定义的非 JSON 类型 |
| 输出熔断 | 先执行 64 KiB 字节硬限制，再判断 500 token 内联阈值。现有 PTC 截断机制不能替代明确失败 |

`node:vm` 本身不能承担不可信代码安全隔离，必须保留能力白名单、Worker 终止和宿主资源约束。[Node.js VM 官方说明](https://nodejs.org/api/vm.html)

**对抗用例**　让中文字符、CRLF、敏感凭据分别跨越第 2,048 和 262,144 字节边界。测试 500/501 token、65,536/65,537 字节、超长单行、取消后迟到结果。验证 `Array.isArray()` 与 VM 内 `instanceof Object`，以及所有输出通道零明文泄漏。

## A8. P1｜VCTX 缓存代际错配与 LRU 瞬时超额

**涉及** `struct-tree.mjs`、`corpus-mmu.mjs`、`budget-arbiter.mjs`

建议缓存键至少包含：

```text
corpusId + contentHash + indexSchema
+ modelKey + frameContentHash + privacyPolicyVersion
```

- 内存 128 MiB、磁盘 512 MiB 均采用**分配前预留**。统计 TypedArray、外部 Buffer、正在载入的对象和临时写入占用。
- 同键并发加载复用一个 Promise，在用页按引用计数保护。无法腾出空间时降级流读。
- 冷加载校验内容摘要，语料变化后阻止旧请求的迟到结果重新写入。
- 静态 L3 骨架进入槽③。动态语料每 4,096 页更新分区骨架，动态值与 L0 仅进入槽⑤。
- L1–L3 采用结构化字段白名单。页号属于门牌语法，配置值、版本号、端口号不得通过标题或符号旁注泄漏。

**对抗用例**　多语料并发换入、同 ID 内容替换、磁盘缓存损坏、全部页面被引用、4,095/4,096/4,097 页增长。断言瞬时占用不超额、热切换 `<10ms`、冷重载 `<100ms`、`tools[]` 指纹完全不变。

---

### A9. 建议统一的 CI 验收矩阵

| 项目 | 正确性门禁 | 性能或复算门禁 |
|---|---|---|
| Signed Rerank | 负边方向正确、误伤率 0 | Top-48 目标 `<0.5ms`，CI 防抖 `<5ms`，另报 P95 |
| dSB | 硬约束完整、预算违规 0 | 64/128 节点 `<1/2.5ms`，≥50 图消融 |
| GeneVault | 重放成功 0、混读 0 | 100 次回滚全部 ≤60s |
| Darwin | 保护集泄漏 0、严重哨兵违规 0 | ≥5 种子，同预算，报告最差种子 |
| VCTX | 脱敏泄漏 0、30 轮溢出 0 | 100 MiB `<800ms`，Worker 堆增量 `<16MB`，主线程 P99 `<25ms` |

所有性能报告分开记录纯算法、数据装配及端到端耗时。不得以微基准替代真实召回链路。

---

# B. v4.0 开发者模式与统一账号工作台

## B1. 信息架构与现有壳体挂载

建议沿用 AgentSoul 的**一镜到底、单一工作焦点、渐进披露**设计原则。维持现有全局导航层级，开发者能力收纳在设置域。

| 端 | 已有锚点 | v4.0 落点 |
|---|---|---|
| WebUI | `settings.html` 的 `.set-nav`、`.set-main` | 新增 `/settings#sec-developer`，紧邻 GitHub 协作 |
| Native | `settings_panel.rs` 的 `SettingsSubTab` | 新增 `Developer`，扩展 `ALL`、状态、渲染及加载分支 |
| 主题中心 | `themes.html#iopr`、`render_package_and_pr_tab()` | 增加“提交至开发者工作台”，携带主题草稿 |
| Web 聊天壳 | `shell.html#paneAside` 实时体征 | 开发者模式开启后追加一行 ECHO 摘要 |
| Native 聊天壳 | `InspectorTab::Telemetry` | 嵌入可折叠的 GeneVault / Isotropy 摘要 |
| ECHO | `echo.html#observatory` | 在现有 Darwin 区域承载完整检查器 |
| agentsoul.ink | 共创申请与账号入口 | 建议 `/developer`、`/device`、`/developer/submissions` |

**权限边界**　云端开发者身份只授予本人投稿和历史访问能力。本地 ECHO 编辑、签认、回滚仍由本地授权独立决定。

## B2. 工作台布局

### 桌面态

```text
┌─────────────────────────────────────────────────────────────────┐
│ 设置  /  开发者模式                       已连接 · Developer   ⋯ │
├──────────────┬──────────────────────────────────────────────────┤
│ 外观与主题   │  开发者工作台                       开发者模式  ● │
│ 模型与供应商 │  ──────────────────────────────────────────────  │
│ 换气与自治   │  [ 提交产物 ]    我的提交    本地观测              │
│ 宿主接入     │                                                  │
│ ……           │  01 选择产物 ── 02 声明 ── 03 预检 ── 04 提交    │
│ GitHub 协作  │                                                  │
│ ▌开发者模式  │  ┌─────────────────────────┬──────────────────┐  │
│              │  │ 类型 / 文件 / 编辑区域   │ 交付预览         │  │
│              │  │                         │ 项目与许可证     │  │
│              │  │                         │ 文件清单与体积   │  │
│              │  │                         │ 隐私检查状态     │  │
│              │  └─────────────────────────┴──────────────────┘  │
│              │  上一步                         继续至隐私预检 → │
└──────────────┴──────────────────────────────────────────────────┘
```

### 布局参数

| 区域 | 规范 |
|---|---|
| 外部导航 | Web 沿用现有 242px 设置导航，Native 沿用可换行子标签 |
| 工作台内宽 | 最大 1,120px，内边距 20–24px |
| 编辑与预览 | 可用宽度 ≥900px 使用 64/36 分栏，间距 16px |
| 中等宽度 | 680–899px，预览下移为折叠摘要 |
| 紧凑宽度 | `<680px` 单列，步骤器显示当前步与进度，操作栏底部固定 |
| 信息密度 | 标题 20px，正文 14px，辅助信息 12px，摘要与设备码使用等宽字体 |

官网复用提交与历史布局。其“本地观测”入口不渲染，避免云端接触本机记忆与运行状态。

### 组件树

```text
DeveloperWorkbench
├─ AccountStrip
│  ├─ IdentityBadge
│  ├─ DeveloperModeSwitch
│  └─ AccountMenu
├─ DeviceAuthorizationPanel
├─ WorkbenchTabs
│  ├─ SubmissionWizard
│  │  ├─ ArtifactPicker
│  │  ├─ DeclarationEditor
│  │  ├─ PrivacyScanReview
│  │  ├─ ManifestPreview
│  │  └─ SubmissionReceipt
│  ├─ SubmissionHistory
│  │  └─ SubmissionDetailDrawer
│  └─ LocalObservatory
│     ├─ GeneVaultInspector
│     └─ IsotropyInspector
└─ InlineStatusRegion
```

建议 Web 新建 `shared/developer-workbench.js`，Native 新建 `developer_panel.rs`，两端共享 JSON 数据契约、枚举和交互状态定义。

## B3. 主题令牌与空间连续性

现有 `shared/tokens.css`、`theme-engine.js`、`theme-surfaces.css` 和 Native `ThemePalette` 已足以承载主体设计。

### 跨端令牌映射

| 语义 | WebUI | Native |
|---|---|---|
| 工作台表面 | `--bg-surface` | `bg_card` |
| 高密度预览 | `--bg-surface-strong` | `bg_glass_strong` |
| 输入框 | `--bg-input` | `bg_input` |
| 主次文字 | `--text-primary/secondary` | `text_primary/secondary` |
| 焦点与选中 | `--accent-ice` | `accent_primary` |
| 成功、警示、错误 | `--status-ok/warn/bad` | `semantic_ok/warn/err` |
| 分隔线 | `--border-subtle` | `hairline` |
| 卡片形态 | `--radius-lg`、`--double-rim-inset` | `card_radius`、`double_border_inset` |

**一个现有实现缺口**　`components.css` 的 `.as-btn-primary` 仍使用固定白色文字与固定阴影。建议主题引擎补充 `--on-accent`、`--focus-ring`、`--action-shadow`，Native 同步提供派生颜色。工作台禁止任何十六进制、RGB 字面量及带固定颜色的 CSS fallback。

| 主题 | 视觉处理 |
|---|---|
| Porcelain | 瓷白留白、细双边、低阴影，重点数据采用高对比文字 |
| Liquid Glass | 仅最外层折射与高光，内部以分隔线划区，避免多重模糊 |
| P3R | 继承右上与左下切角，选中项单条强调边，正文保持稳定水平排版 |

**动效契约**

- 设备登录卡原位收缩为 `AccountStrip`，下方工作台承接展开。
- 步骤器位置固定，内容按 `--dur-base`、`--ease-out` 切换，预览区共享同一空间矩形。
- Native 使用现有 `SpringPool`、`RectSpring` 与 `SNAPPY_TAB/HERO_MORPH`，保持每帧单次 tick。
- Reduced 模式位移归零，仅保留约 90ms 淡入。Off/Zen 瞬切。
- 切换主题、页面缩放或窗口尺寸变化时保留草稿、焦点、滚动位置及上传状态。

---

## B4. 统一账号与 RFC 8628 设备码登录

### 未登录卡片

```text
开发者模式

连接已获批准的开发者账号
在浏览器中确认本设备，即可提交和管理自己的作品。

                 XXXX ─ XXXX        复制
                 agentsoul.ink/device
                 剩余 09:42

              [ 打开浏览器确认 ]    取消

尚未获得资格？申请参与共创
```

二维码仅在服务端提供 `verification_uri_complete` 时显示。网页仍需展示设备码并要求核对。

### 状态机

| 状态 | 界面与动作 | 协议行为 |
|---|---|---|
| `signed_out` | 连接开发者账号 | 用户主动发起 |
| `requesting` | 按钮忙碌、禁止重复点击 | `POST /device/start` |
| `awaiting_approval` | 8 位码、复制、倒计时、打开浏览器 | 按 `interval` 轮询，缺省 5 秒 |
| `authorization_pending` | 等待浏览器确认 | 保持当前间隔 |
| `slow_down` | 简短提示服务繁忙 | 本次及后续间隔累计增加 5 秒 |
| `offline` | 网络中断，保留剩余时间 | 连接超时指数退避 |
| `access_denied` | 授权已拒绝 | 立即停止 |
| `expired_token` | 设备码已过期，重新获取 | 停止，等待用户重新发起 |
| `authenticated` | 原位过渡到账号摘要 | 单次换取令牌，加载 `/me` |
| `suspended/revoked` | 显示受限状态 | 清理会话，冻结提交动作 |

其他终止性协议错误停止轮询。避免 `setInterval` 产生重叠请求，使用单次异步完成后调度。设备授权流程及轮询规则依据 [RFC 8628 §3.2–3.5](https://www.rfc-editor.org/rfc/rfc8628.html#section-3.2)。

### 账号草案需要补齐的接口字段

- `/device/start` 增加 `expires_in`、`interval`、可选 `verification_uri_complete`，设备码有效期按草案为 600 秒。
- 增加明确的拒绝操作和 `denied_at`、`consumed_at`，服务端原子消费设备码。
- `device_code` 仅允许 Core 持有，UI 只接收 `flowId`、`user_code`、验证地址和剩余时间。
- 每个登录流程使用独立 `flowId`。取消、重复登录或切换账号后，丢弃旧流程迟到响应。
- `/me` 返回 `role`、`status`、`capabilities`，控制按钮可用性。

### 三端会话边界

```text
Native ── DPAPI SecretStore ──┐
                             ├── Core /api/dev-account/* ── 云端账号服务
WebUI  ── 本机受保护代理 ─────┘

官网   ── HttpOnly Cookie ─────────────────────────────── 云端账号服务
```

Access 15 分钟，Refresh 30 天滚动。刷新实行单飞合并，禁止多个上传请求同时刷新。WebUI 不将云端令牌写入 `localStorage`。

官网保留申请、24 小时一次性邀请激活、邮箱密码登录、密码重置、设备批准。GitHub 绑定仅用于归属与署名。

---

## B5. 一键提交向导

### Step 1 · 选择产物

五种类型使用一排可选择的分段按钮，选中后展开对应字段。

| 类型 | `kind` | 必需内容 |
|---|---|---|
| PR 草稿 | `pr-draft` | 变更目的、补丁、测试说明 |
| Issue | `issue` | 复现步骤、预期结果、实际结果、可选脱敏附件 |
| Plugin | `plugin` | 插件清单、版本、能力权限、兼容版本 |
| Theme | `theme` | 主题包、来源说明、预览、主题完整性检查 |
| Code Pack | `code` | 文件目录、入口、用途、依赖及运行说明 |

沿用主题中心的导出能力，以及现有反馈面板的脱敏诊断采集能力。诊断附件默认不勾选。

**草案语义需明确**　当前接口将所有产物通过 GitHub App 送入 dev 仓库 PR 审核。Issue 类型首版应提示“作为问题报告提交审核”，避免承诺直接创建公开 GitHub Issue。

### Step 2 · 项目与声明

必填 `project`、`title`、原创性或授权来源、许可证、贡献说明。第三方素材附来源与授权范围。

声明下方实时展示将进入 `CONTRIBUTION.json` 的内容，明确公开署名信息、文件数量、体积与许可证。作者字段由服务端认证身份生成。

### Step 3 · 隐私预检与 Manifest

```text
隐私预检                           18 个文件 · 2.4 MB

✓  文件格式与大小                    已通过
✓  密钥与凭据                        未发现
!  本机路径                          2 处待处理
✓  敏感账号标识                      未发现

文件                     行号       类型          操作
config.example.json       12         路径          查看脱敏差异
README.md                 28         路径          排除文件

[ 生成脱敏副本并重新检查 ]              提交已锁定
```

**实施规则**

- Core 复用 `src/web/privacy-sanitizer.mjs`，保持与 `privacy-guard` 规则一致。发行版不依赖仓库内的 Git Hook。
- 官网使用可浏览器运行的同源规则包，在本地完成预检。
- 命中记录只显示安全相对路径、行号、规则类别和遮罩差异。禁止显示或回传命中原文。
- 密钥、私钥、敏感路径、个人标识命中时阻止提交。脱敏仅生成副本，保留用户原件。
- 单包上限 20 MB，明确压缩前后限制、文件数量、允许格式、符号链接及目录边界，服务端独立复检。[OWASP 文件上传安全建议](https://cheatsheetseries.owasp.org/cheatsheets/File_Upload_Cheat_Sheet.html)
- 修改任意文件或声明后，使旧预检回执失效。

**建议 Manifest 数据契约**

```json
{
  "schemaVersion": 1,
  "kind": "theme",
  "project": "theme-studio",
  "title": "主题贡献",
  "declaration": {
    "originality": "original",
    "license": "MIT",
    "description": "主题设计与兼容性说明"
  },
  "files": [
    {
      "path": "theme.json",
      "size": 2048,
      "sha256": "<digest>"
    }
  ],
  "packageSha256": "<digest>",
  "scanPolicyVersion": "v1"
}
```

文件列表按照规范化相对路径排序。散列基于最终将上传的实际字节计算。声明结构可规范化序列化后存入草案现有 `declaration` 字段。

### Step 4 · 确认与提交

主操作仅保留一个 **「提交至开发仓审核」**。

```text
冻结本地包与 Manifest
    → 创建 submission
    → 获取 R2 预签名地址
    → 上传并核对摘要
    → finalize
    → 服务端复检
    → GitHub App 创建审核 PR
    → 回写状态与 PR 链接
```

| 集成风险 | 处理方案 |
|---|---|
| Core 默认只读取 8 MiB JSON | 为 20 MB 包新增受限二进制流上传通道，避免 Base64 膨胀 |
| 跨域上传泄漏本机认证头 | 禁止直接用自动附加 `X-Soul-Token` 的共享 `apiFetch` 请求外部预签名 URL |
| 双击、断网、响应丢失 | 创建与 finalize 均支持幂等键，恢复时优先查询原 submission |
| 同日同项目分支重名 | 分支名追加短 submission ID |
| 扫描后文件被替换 | 上传冻结副本，服务端逐文件核验 SHA-256 |
| 云端失败自动改走 GitHub CLI | 保留旧 CLI 协作入口，禁止隐式切换提交通道 |

历史状态沿用草案：

`received → scanning → rejected_scan / pr_opened → merged / closed`

建议另外返回上传阶段与可重试错误码，避免把“正在上传”误显示为“服务端已接收”。

---

## B6. GeneVault / Isotropy 本地检查器

### GeneVault Inspector

```text
GeneVault                            ● 已验证 · Active

当前版本     gen-042                 父版本    gen-041
几何帧       8c31…2f90               语料代    17
发布票       已消费                  主体签认  已确认

候选版本     gen-043 · Shadow
配对任务     864 / 1,000             严重回归  0

[ 查看版本链 ]   [ 对比参数 ]   [ 查看门禁 ]
```

展开后展示：

- 只追加版本时间线，含 `candidate / shadow / active / retired / revoked / failed`。
- 仅显示变化参数的前后对照表，附边界与单位。
- Dev、Holdout、Forward、Adversarial 分项结果、置信区间、拒签原因。
- 影子评测 P50/P95/P99、弃权率漂移、配对样本量。
- 最近两个兼容回退版本及校验状态。

**操作约束**　将现有观测台的“一键回滚上一代”升级为“选择兼容版本 → 预览差异 → 本地授权确认 → 回滚回执”。原自动进化开关仅能安排离线提案。禁止从普通账号面板直接发布活跃基因。

### Isotropy Inspector

```text
几何校准                              ● Softwhite

来源 / 模型 / 维度                    当前帧标识
样本数 / 语料总数                     白化秩 K / ε

原始余弦          白化余弦           无量纲 Z
  0.68              0.41                3.27

背景均值 μ         背景标准差 σ       漂移状态
CRAG               OOV · Z · Rerank   判定依据
```

以上数值仅为界面示例。

**直接映射既有字段**

`frameId`、`modelKey`、`dim`、`sampleCount`、`corpusCount`、`whitenK`、`whitenEps`、`noiseMean`、`noiseStd`、`rawScore`、`vectorScore`、`zScore`。

其中 Z 值以现有 `computeZScore()` 返回为准：

\[
Z=\frac{s-\mu_{noise}}{\max(10^{-4},\sigma_{noise})}
\]

| 状态 | 呈现规则 |
|---|---|
| `softwhite` | 展示白化分数、Z 和真实帧 ID |
| `raw` | 显示原始余弦及回退原因，Z 显示 `—` |
| `rebuild_pending` | 显示旧帧仍在服务与漂移原因 |
| `incompatible` | 展示模型、维度或语料代不匹配 |
| `unavailable` | 显示未校准，禁止把空值绘制成零分 |

现有 `needsFrameRebuild()` 对语料量变化超过 25%、均值漂移超过默认 `0.05` 等条件给出重建判断。UI 应直接消费后端判定，并区分**已计算、可用于投影、已获准部署**三个状态。

### 建议补充的本地接口

| 路由 | 用途 |
|---|---|
| `GET /api/echo/vault/status` | 当前版本束、兼容性与权限 |
| `GET /api/echo/vault/history` | 分页版本及转换日志 |
| `GET /api/echo/vault/proposals` | 离线候选、影子报告及门禁 |
| `GET /api/echo/isotropy/status` | 按来源和模型查询几何状态 |
| `POST /api/echo/vault/approve` | 受保护的本地签认 |
| `POST /api/echo/vault/rollback` | 携带目标版本和预期活跃代的回滚 |

增补 `write-manifest.mjs`、Native `models.rs` 与 `api_contract_gate.rs` 的契约覆盖。检查器仅在可见时刷新，复用现有约 5 秒的体征更新节奏。默认只传聚合值，禁止上传原话、向量、私有评测样本或本机目录信息。

---

# C. 推荐实施顺序

| 优先级 | 工作包 | 完成标志 |
|---|---|---|
| P0-1 | 修订 Signed 数学契约、图身份和证据分层 | 弱边反例、跨来源与 HMM 污染测试通过 |
| P0-2 | 统一六槽预算、dSB 成本与 VCTX 仲裁 | 硬约束完整，30 轮零溢出 |
| P0-3 | GeneVault 事务与离线评测隔离 | 单次票据消费、100 次回滚、零混读 |
| P1-1 | 开发者账号契约、设备码状态机 | 三端登录、拒绝、过期、吊销及重放测试通过 |
| P1-2 | 投稿向导、隐私预检与幂等上传 | 测试仓库端到端产生唯一审核 PR |
| P1-3 | 观测台与主题适配 | 三类主题、明暗态、窄屏、键盘操作和降低动效全部通过 |

**最终架构原则：算法层分离证据、排序与决策；存储层分离不可变版本、活跃指针与事实原文；界面层分离云端贡献权限与本地记忆治理权限。** 这三条边界应先于具体算法优化和视觉打磨确定。

本次为只读预审，未写入文件、运行仓库测试或执行性能基准。上述性能数字均为验收目标，新增接口、布局尺寸和事务细节属于建议冻结的设计契约，尚未宣称已实现。