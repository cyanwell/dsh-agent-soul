# ECHO 有向证据决策模型 · 研究版 0.1.0

这是一个只读的本地参考库。它对宿主提供的结构化证据快照、观察窗口与决策假设做复核。它没有数据库、模型、密钥、HTTP 路由或自动执行器。输入范围、权限、语义绑定、成本和概率由可信宿主提供。它不从自然语言生成权威证据。

## 从这里试跑

在本目录使用 Rust 1.85 以上及支持当前依赖锁的工具链。本轮实测为 Windows x64，Rust 工具链 1.100.1。首次构建可能要从 crates.io 取得依赖。已有缓存时加 `--offline`。

```powershell
cargo test --locked
cargo build --release --locked
Get-Content -LiteralPath fixtures/regret.json -Raw | cargo run --quiet --locked
cargo run --release --locked --example workload
cargo run --release --locked --example compare
```

使用固定 UTF-8 的其他环境，也可将 JSON 文件重定向至程序标准输入。一次调用只处理一份请求，读到 EOF 后一次性返回。进程成功结束仍须检查 JSON 的 `ok`。如果发起了错误请求，返回静态错误代码，不回显输入。

## 接口

```text
echo-decision/1
request.op         screen | impact | gaps | plan | bounds
request.input      见 fixtures 对应的完整 JSON
request.input.stamp    scope + epoch + policy
```

- Rust 内嵌使用 `review_json(&[u8])` 或直接调用 `evidence::Index`、`evidence::gaps::gaps`、`discovery::screen`、`planning::plan`、`bounds::bounds`。桌面内核可单独运行 `agent-soul-kernel --echo-decision`。走该入口时不得附加其他参数。
- 安卓项目的 `soul-core` 需显式开启 `echo-decision` 特性，入口为 `soul_core::echo::decision`。只是库侧复用，未开 JNI 接口。
- 默认没有新 Web 路由、模型工具和供聊天内容指定程序路径的选项。JavaScript 只读评议由内核构造者显式传入可信的 `decisionShadow` 配置。实际示例见仓库 `test/echo-decision-shadow.test.mjs`。
- 不论成功失败，返回 `shadow=true`，并且 `applied`、`automaticDelivery`、`grantsPermission` 都为假。任何结果都不能代替执行前的版本、权限和原文核验。无效快照和超限时不采用新的意见。

## 七份输入怎样读

| 样例 | 可核验的结果 | 不应推导出的结论 |
|---|---|---|
| `shared.json` | 两项判断必需同一根，另一个组合有可绕开的替代路径 | 原件共用就能证明现实因果 |
| `withdraw.json` | 三项重检，两项变更，一项重估 | 状态相同就能沿用旧计划 |
| `screen.json` | 12 对人工构造的同向信号进入核查 | 自动把关联写入事实或奖励 |
| `gaps.json` | 位掩码 3 选择前两个待核项，可能收益 8，单项之和 0 | 两条已经被找到 |
| `regret.json` | 输出最坏遗憾 8，分界为 80,000 ppm | 最小遗憾等于始终最优 |
| `adaptive.json` | 固定分支树 74 棵，双读可将最坏遗憾压到 2 | 每次都要读取两次 |
| `bounds.json` | 三项交互抵消，原计划在已声明集合内不差 | 行动改变概率时也能抵消 |

## 数据约定和失败关闭

所有标识符为 1 到 80 字节，仅允许 ASCII 字母数字与 `_ . : -` 四个字符。不要传入原文、私钥、路径、对话或真实用户标识。版本与代次为正整数，最大 `2^53−1`。宿主须保证不回退、不复用。标识符符合格式不代表拥有授权。JSON 输入上限 8 MiB，输出上限 512 KiB，另有一个行结束符。直接 Rust 调用绕过字节限制，仍受结构和搜索上限约束。

**证据表**。一个 `Book` 只属于一个授权快照。每个 `Claim` 用 `positive` 和 `negative` 两组列表，每组的外层是“或”，内层是合取。`closed` 代表已检查此作用域的版本与反证。`live` 仅适用于匹配版本，`retired` 永久退出这个身份，`pending`、`denied` 和旧版引用都不能支持肯定答复。新增来源、权限变化、跨范围重绑或图拓扑变化，必须换代并以新表重建。`Index::change` 只修改调用者持有的临时索引。更新须是完整原子批次。`impact` 的 `inspect` 是最多 32 对需要检查的判断，回传修改后的共用原件关系。`sample` 最多 32 项，不能将它当作完整受影响集合。`lineage.examples` 仅给至多八个共同必要入口。实现处理展开后的原件，不能直接导入含环的推理图。

**缺口**。`available` 是此次允许在假设中核实的至多 12 条同版本待核原件，费用必须为正。`targets` 最多 64 项。结果编号相同则计一次，权重必须一致。已经满足的结果不再获得增量。每个掩码按 `available` 顺序从最低位算起。`possibleGain` 只在所有入选项都核实成功的前提下成立。已有可能反证或未闭合范围时，对应判断不计机会。实际取得资料必须另行签发新快照。

**发现**。单位为经过去重、闭合的独立事件块，`changed` 是完整观察范围内的变化项。`silent` 是经检查未受干预，未知写 `unknown`，不得补零。发现最多 8,192 个窗口，确认最多 2,048 对，信号出现总量至多 500,000，比较至多 96 对，组间候选遍历最多 100,000 步。确认前冻结观察总体、时间、匹配和候选家族。`watch` 允许纳入负向关系及冷门项目。`silentCells` 顺序为 11、10、01、00。`holdoutJoint` 单列确认窗里同时出现的次数，含平局窗口。`swapJustified` 默认假，不能因为样本多就设真。仅当原设计能支持历史条件下的符号公平时才可计算检验值。边界固定为 `log(20K)`，对数值采用保守浮点容差。重新启动及多次分析必须另行控制整体误报，不自动继承检验保证。

**精确小计划**。`shared` 假定所有计划面对同一对外生二元事件。`perAction` 让每个终端单独携带边际概率，未知依赖可独立变化，不能带读取分支。概率以百万分率表示，四格按 00、01、10、11 排列。`values` 为已扣终端费用的整数净值，绝对值不超过一百万。`price` 是每次读取单独扣除的非负效用费用。`budget` 是每条路径的硬限制，不会再从净值中重复扣分。硬预算四项依次为计算、长度、位置和注意力。读取不可消耗用户注意力。

每个终端的 `requires` 必须有合法正向依据。空需求只供无需事实前提的动作，禁止以此绕开依据。每个终端最多 16 项，最多 64 个终端、8 项读取。已列的确定性无副作用信号必须共用相同世界定义。不可借探测直接把假说升级为事实。每次核查后的真实动作应重新验收。局部证明与策略合计 80,000 个工作单位，上限是保护措施，并非时间保证。达到限额会拒绝返回最优解。`candidates` 每个首步仅保留最低最坏遗憾代表。`complete` 仅表示有限菜单内的计算完成。`optimalRegion` 对共享事件给出被选固定策略在整个菜单内可取最优的闭区间。`fromPpm` 和 `throughPpm` 是分数形式的百万分率。没有最优区间或按行动建模时，该字段为空。`uniformDominance` 表示其中一个固定计划在所有允许的模型里都达到最优，平手也算。

**高阶比较**。`bounds` 只比较已通过证据及硬条件检查、事件含义和生成机制相同的完整计划。输入至多 50,000 个事件、50,000 个替代计划、100,000 个非零交互项和 500,000 条引用。每项至多 32 个事件，单个系数和常数的绝对值不超过一百万。事件下上界均以百万分率表示。同项事件顺序不影响抵消，计划内重复项会拒绝。交互项要由宿主依据完整效用函数给出，不能拿检索余弦值替代。结果给出条件性的遗憾上下界，不等价于恢复联合分布。`limitingAlternative` 是限制保证的对手，未必是真正最优计划。

## 复核建议

先跑 `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings` 和 `cargo test --locked`。`contract/checks.rs` 是共用的七项输入断言。`tests/oracle.rs` 和 `tests/bounds.rs` 不使用历史题库。更多调用方式和复算命令见仓库中的 `benchmarks/echo-decision`。不要将试验配对或正确答案复制到运行库。
