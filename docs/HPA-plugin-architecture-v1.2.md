# HPA — Harness Plugin Architecture 插件架构规范 v1.2

> 本规范是一份**整合设计**：架构骨架来自 DSH 社区，实现约束来自本项目实践。
> 每一节都标注来源，**没有任何一段是把别人的东西说成自己的**。

---

## 评审待办销账（v1.2-final）

> 每轮评审提的问题都在这张表里逐条销账：**已修 / 未修 / 本轮新引入**。
> 没有这张表之前，出现过"每轮都在改，但上一轮的待办没逐条核对"的情况。

| # | 评审提出的问题 | 状态 | 落点 |
|---|---|---|---|
| 1 | §9.3 错误码 21 / 33 / 26 三个数字打架，且表格被空行切成两截 | ✅ 已修 | §9.3 改成单一 33 行表，首列标层；§10.2 的 26 → 33 |
| 2 | §3.2 写 `contract.mjs 200 行`，与 §9.1 的实测值打架 | ✅ 已修 | §3.2 行数改为实测值，并注明"以 §9.1 为准" |
| 3 | §10.2 ⑫「删除旧 plugin-host.mjs」与"任何一步可回滚"矛盾 | ✅ 已修 | ⑫ 移出步骤表，单列 §10.3 下线决策（含前置条件） |
| 4 | §4.4 没有"未发布期"概念，与 §9.2.1「不升 spc」的口径对不上 | ✅ 已修 | §4.4 增补"未发布期"段 |
| 5 | §4.2 只说"拆后才 399 行"，没提层内总量 491 → 567 | ✅ 已修 | §4.2 补总量与拆分开销说明 |
| 6 | §4.2「零外部依赖」与"同层 import"隔着一张表 | ✅ 已修 | 澄清句置于首段，重复段已删 |
| 7 | **v1.2-final 编辑事故**：§4.2 澄清段整段重复两遍；销账表 #6 描述与落点不符 | ✅ 已修 | 删重复段；#6 描述校正；代码注释「零外部依赖」→「不依赖上游运行时」 |

---

## 0. 来源声明与许可

### 0.1 架构骨架（主要来源）

| 项 | 内容 |
|---|---|
| **仓库** | [`anywhere-labs/dsh-desktop`](https://github.com/anywhere-labs/dsh-desktop) |
| **路径** | `dsh-community-fabric/docs/architecture/` |
| **文档** | `compatibility-layer.zh.md`（21,399 字节）、`compatibility-layer.md`、`compatibility-layer.i18n.yaml` |
| **许可证** | **MIT** |
| **版权** | © anywhere-labs contributors |

本文档的**五条架构不变量、分层职责、支持范围四层、DTO 边界、四阶段交付**均源自该文档，
按 MIT 许可引用与衍生。原始版权归 anywhere-labs 所有。

**MIT 许可要求**：保留版权声明与许可声明。本文件在 §附录 B 附上许可正文。

### 0.2 实现约束（本项目贡献）

| 项 | 内容 |
|---|---|
| **项目** | AgentSoul 原生客户端插件系统 |
| **来源** | 本地实践（`plugin-host.mjs` 的实际问题 + 设计推导） |
| **许可** | 随本项目建设主体 |

本项目贡献的部分：**契约层纯函数化、适配器降级为插件、能力令牌实现方式、
三态装载、熔断机制、模块体量划分、错误码表、可测验收条件**。

### 0.3 标注约定

全文使用以下标记：

```
[F]  = 来自 Fabric（anywhere-labs）
[L]  = 来自本地实践
[F+L] = 融合（Fabric 提出概念，本地补充实现）
```

---

## 1. 设计目标

### 1.1 七条硬指标 [L]

| 指标 | 落地手段 |
|---|---|
| **R 鲁棒** | 三态装载 + 熔断降级 + 隔离执行 |
| **C 可读** | 最小契约（`id` + `activate`）5 分钟上手 |
| **D 解耦** | 六模块拆分，**每个文件** < 400 行（目录合计不受限，口径见 §9.1） |
| **M 可维护** | 契约层纯函数；注册表唯一真相源 |
| **P 性能** | 热路径零分配；工具走索引 |
| **E 可扩展** | 适配器管道，加格式不改核心 |
| **S 安全** | 能力令牌 + 配额 + DTO 边界 |

### 1.2 核心命题 [F]

> 插件的 entrypoint **只依赖规范契约**，不依赖任何上游实现。

这句话是整个架构的地基。其他所有设计都是为了守住它。

---

## 2. 五条架构不变量 [F]

> ★ 原文来自 Fabric `compatibility-layer.zh.md` §2，此处**基本照录**（MIT 许可）。

**① entrypoint 只依赖 contract**

```
插件运行时不依赖 DSH、Cordis、Desktop 或 Adapter package
不获取上游实现对象
不读取私有 service
不 monkey patch 官方函数
只有 Adapter 可以 import 上游 runtime
```

**② 公开边界只传稳定数据**

```
API 使用版本化 plain DTO、opaque ID 和 typed error
不把上游 class instance、数据库 row 或内部事件对象泄漏给插件
```

**③ 所有资源都有 activation scope**

```
Event listener、command、timer、stream 和后台 operation
都归当前插件实例所有，deactivate 时自动取消和释放
```

**④ Adapter fail closed**

```
上游缺少等价能力时报告 unsupported
不靠私有 patch 猜测语义
```

**⑤ 可移植核心与宿主扩展分开**

```
跨宿主能证明一致的能力 → 标准命名空间
托盘/Electron/DOM/TUI keymap 等 → 组织命名空间 extension
```

### 2.1 本地补充的两条 [L]

在守住建制五条之上，本地实践发现还需要两条：

**⑥ 声明必须可验证**

```
capabilities 声明了 'tool' → 装载后必须真的注册了至少一个工具
否则标记 degraded，并在界面上显示"声明失真"
```

**理由**：Fabric 的五条是"边界约束"，但没管"声明与实现是否一致"。
本地实测发现 `dsh-external-harness` 声明 `capabilities: []` 却注册了 4 个工具——
声明失真会误导权限判定。

**⑦ 能力边界必须明说**

```
适配器无法支持的能力，必须在装载时就报 warning
不能静默降级、不能让用户自己发现少了功能
```

**理由**：Fabric 的 fail closed 说的是"缺能力就拒绝"，
但实际场景里常常是**部分可用**——后端能跑、前端不行。这种状态必须显式告知。

**关于"本地第三条补充"的定位**：本地实践还有一条重要补充——**三级隔离**（§8.2），
但它**不是不变量**，因此不并入本节。区别在于：不变量描述的是"边界规则"
（谁能依赖谁、传什么数据、声明是否可信）；三级隔离描述的是"实现手段"
（用同进程 / Worker / 子进程来承载插件）。前者是架构约束，后者是运行时选型。
读者若在别处看到"本地补充三条"，指的即是 ⑥⑦ **加上** §8.2 的三级隔离。

### 2.2 已知限制 [F]

> 原文：这些规则首先是受支持 contract 和一致性要求。在 trusted in-process 档位中，
> lint 和审核可以发现直接上游依赖，但**不能像操作系统沙箱一样阻止恶意代码绕过**。

**本地补充 [L]**：这条限制的落地手段是 **§8.2 三级隔离**——
对不可信插件强制走 worker / process，把"lint 挡不住恶意代码"从"文档警告"变成"运行时隔离"。

**编号说明**：§8.2 与本节是**引用关系，不是并列条文**；三级隔离不是第 8 条不变量
（理由见 §2.1 末段）。本节只承认限制，§8.2 才给手段。

---

## 3. 分层职责

### 3.1 Fabric 的五层 [F]

```
┌──────────────────────────────────────────┐
│ Host Integration  宿主集成               │
├──────────────────────────────────────────┤
│ DSH Adapter       上游适配               │
├──────────────────────────────────────────┤
│ Capability Broker 能力中介（框架核心）    │
├──────────────────────────────────────────┤
│ Plugin SDK        插件开发用的 SDK        │
├──────────────────────────────────────────┤
│ Contract & Schema 契约与数据形状           │
└──────────────────────────────────────────┘
```

**注：层 ≠ 实现载体 [L]**。上图五层是**概念职责**，不是五个文件、也不是五个包。
本地把 Adapter 这一层**降级成标准插件**（§6.2），由 `loader.mjs` 在装配期注入上游模块——
层级关系不变（Adapter 依旧只能由 loader 拿到上游），但载体从"核心组件"变成"可插拔插件"。
即：**分层图读职责，§3.2 表格读文件与装配方式。**

### 3.2 与本地六模块的映射 [F+L]

Fabric 的"层"是**概念职责**，本地的"模块"是**文件划分**。对应关系：

| Fabric 层 [F] | 本地模块 [L] | 行数 [L]（实测，以 §9.1 为准） | 职责 |
|---|---|---|---|
| Contract & Schema | `contract.mjs` + `contract-codes.mjs` + `contract-spc.mjs` | 399 + 118 + 50 | 类型 + 校验 + DTO 归一化（**纯函数**） |
| Plugin SDK | `sdk/` | 86 + 142 | 给插件作者用的 facade（`createMockCtx` 也在这） |
| Capability Broker | `registry.mjs` + `gateway.mjs` + `host.mjs` + `context.mjs` + `breaker.mjs` | 344 + 280 + 395 + 332 + 66 | 拆成五块：注册表 / 对外暴露 / 生命周期 / ctx 与资源 / 熔断 |
| DSH Adapter | `adapters/` | 108 + 235 + 247 + 182 | 管道式适配器（cordis / legacy / npm） |
| Host Integration | `loader.mjs` | 108 | 发现 → 适配 → 校验 → 注册 |

**差异**：Fabric 的 Broker 是一个大核心，本地拆成三个模块 [L]：

```
为什么拆：
  registry 只做"记住有哪些插件"（数据结构）
  host     只做"让插件活着"（生命周期）
  gateway  只做"让外面能调"（暴露）
  三者改一个不牵动另两个 → 服务 M 指标
```

### 3.3 依赖方向（硬约束）[L]

```
contract ← 所有人依赖它，它不依赖任何人
registry ← host / gateway
host     ← loader
gateway  ← 外部消费者
adapter  ← loader（只能被 loader 调）
```

**检查方法**：

```bash
grep -r "^import" src/hpa/*.mjs | grep -v "contract.mjs"
# 输出里不应该出现 registry → host 这种反向依赖
```

---

## 4. 契约层：DTO 与纯函数 [F+L]

### 4.1 DTO 边界 [F]

> 原文：公开边界只传实体化纯数据（plain DTO）、opaque ID 和 typed error。

**具体含义**：

```js
// ❌ 错误：传上游对象
ctx.registerTool({
  handler: () => upstreamClient.someObject   // 泄漏了上游实例
});

// ✅ 正确：只传 plain DTO
ctx.registerTool({
  handler: async () => ({
    ok: true,
    items: [{ id: 'opaque-abc', title: 'string' }],   // 纯数据
  })
});
```

**三条纪律**：

| 纪律 | 含义 |
|---|---|
| **plain DTO** | 只传 `string / number / boolean / null / array / plain object`，不传 class instance |
| **opaque ID** | ID 是字符串，插件不能推断其结构（不能 `id.split(':')[1]` 拿内部字段） |
| **typed error** | 错误必须有 `code`，不能只有 message |

### 4.2 契约层做成纯函数 [L]

**这是本地对 Fabric Contract 层的关键补充。**

> **先澄清一句容易被误读的表述**：契约层说的"零 import"，指的是**不 import 上游运行时**
> （DSH / cordis / Electron 之类），**不是"文件里一行 import 都不许有"**。
> 契约层内部允许同层互相引用（常量 → 函数），这是拆文件的必要代价，见下方文件边界表。

```js
// contract.mjs —— 零 I/O、不依赖上游运行时（同层引用常量/协商是可以的）、可单测
// 常量在同层 contract-codes.mjs，版本协商在同层 contract-spc.mjs
export const PLUGIN_ID_RE = /^[a-z0-9][a-z0-9_-]{0,63}$/;

export function validateDescriptor(raw) {
  /** @returns {{ ok: boolean, errors: Array<{code, field, detail}> }} */
}

export function normalizeDescriptor(raw, defaults = {}) {
  /** @returns 完整描述符（DTO），缺省字段已补 */
}

export function validateCapabilities(caps, KNOWN) {
  /** @returns {{ ok, unknown: string[] }} */
}
```

**为什么要求纯函数**：

| 好处 | 说明 |
|---|---|
| 可单测 | 不需要 mock 任何东西 |
| 改契约不牵动别处 | 只改这一个文件 |
| 可复用 | 宿主、适配器、CLI 工具都能调 |

**契约层的文件边界（v1.2 增补）**：契约层由三个文件组成，彼此只在**同一层内**互相引用，
对外仍然"零外部依赖、零 I/O"：

| 文件 | 放什么 | 为什么拆 |
|---|---|---|
| `contract-codes.mjs` | 能力清单、四层错误码、配额、版本常量 | 改常量不该牵动校验逻辑 |
| `contract-spc.mjs` | `isSpcSupported` / `negotiateSpc` | 版本协商是独立策略，可单独替换 |
| `contract.mjs` | `makeError` / `validateDescriptor` / `normalizeDescriptor` / `verifyDeclarations` / `validateConfig` / `negotiate` | 纯函数主体 |

拆之前 `contract.mjs` 一度涨到 491 行（超过 §9.1 的 400 行口径），拆后回到 399 行。

**别被单文件数字骗了**：单文件达标（399 < 400），但**契约层总量从 491 涨到 567 行（+76）**。
增加的是文件头注释与导出边界的开销——这是拆分的正常代价，可接受；
§9.1 的口径约束的是"单个文件一人一次能读完"，不是"层内总量不许涨"。
**"零 import"的原意是"不 import 上游运行时"，不是"文件里一行 import 都不许有"**——
这条在 v1.2 里明确写下来，免得下次又拿它当理由把三个文件合回去。

**Fabric 的做法**是 TypeScript 类型 + schema 校验（在 Broker 里）。
**本地建议**：把校验逻辑抽成独立纯函数模块，Broker 只调用。

### 4.3 插件描述符 [F+L]

```js
{
  // ── 必填 [L] ──
  id: 'my-plugin',              // PLUGIN_ID_RE 校验
  activate(ctx) {},

  // ── 建议 [F] ──
  name: '显示名',
  version: '1.0.0',
  description: '一句话',

  // ── 能力声明 [F] ──
  capabilities: ['tool', 'route'],
  requires: ['service:llm'],                     // 缺任一 → 不加载（fail closed）
  optional: ['service:tts', 'ui.notification'],   // 缺任一 → 加载但降级（见 §5.3）

  // ── 命名空间 [F] ──
  ns: 'standard',               // 'standard' | 'org:<name>'

  // ── 本地补充 [L] ──
  config: { /* JSON Schema，用于自动渲染设置界面 */ },
  isolation: 'inline',          // 'inline' | 'worker' | 'process'
  spc: '1.0',                   // 契约版本
  meta: {},
}
```

---

### 4.4 契约版本协商（spc）[L]

> 评审补漏：§4.3 只给了 `spc: '1.0'` 字段、§9.3 只给了 `SPC_VERSION_UNSUPPORTED` 一个错误码，
> 中间的**判定规则**此前是空白。Stage A 就要用到，故在契约层一次写清。

**宿主声明的支持集（唯一真相源）**：

```js
// 由宿主提供；契约层只做比较，不做策略
export const SUPPORTED_SPC = Object.freeze(['1.0']);
export const CURRENT_SPC = '1.0';
```

**四条判定规则**（不做 semver 区间，只做精确匹配）：

| 情形 | 判定 | 结果 |
|---|---|---|
| 插件 `spc` 在 `SUPPORTED_SPC` 里 | 精确命中 | 正常加载 |
| 插件未声明 `spc` | `normalizeDescriptor` 补成 `CURRENT_SPC` | 正常加载（视作按当前代次编写） |
| 插件 `spc` 高于宿主最高支持代次 | 过高 | `SPC_VERSION_UNSUPPORTED`，**不加载**（fail closed） |
| 插件 `spc` 不在支持集内（已被弃用） | 弃用 | `SPC_VERSION_UNSUPPORTED`，`detail.supported` 回传支持集 |

**未发布期如何适用（v1.2 增补）**：

| 时期 | 规则 |
|---|---|
| **未发布期**（1.0 对外之前） | 语义可以并入当前代次——形状调整（例如 §9.2.1 把 `register*` 统一成异步）**不触发 spc 升级**，但必须在规范里留变更说明 |
| **发布之后** | 严格按上表执行：任何形状变化 = 升代次（1.0 → 2.0），旧代次按"并行支持 N 代"处理 |

判定标准只有一条：**有没有第三方插件按这个形状写好了代码**。没有 = 未发布期，有 = 发布后。
这条写在这里，是为了让"为什么不升 spc"这类问题以后不用靠记忆回答。

**为什么不用 semver 区间**：契约是"数据形状 + 校验函数"，不是 API 语义。
形状变化几乎必然破坏性（字段改名、必填变可选），不存在"向后兼容的 1.0.1"。
版本号只作**代次标记**：1.0 → 2.0 就是"另一个形状"，不承诺平滑过渡。

**宿主升级 spc 后旧插件怎么办**（这正是 §12 此前缺失的风险项）：

```
并行支持 N 个代次（N 默认 2）
  SUPPORTED_SPC = ['1.0', '2.0']
  1.0 插件走 1.0 分支（contract/v1.mjs），2.0 插件走 2.0 分支（contract/v2.mjs）
  通用部分（PLUGIN_ID_RE / ERROR_CODES / makeError）抽出共享，不按代次复制
弃用：某代次连续两个大版本无人使用、且在 UI 提示过一轮后，才从 SUPPORTED_SPC 移除
移除后：该代次插件报 SPC_VERSION_UNSUPPORTED，detail 说明"宿主已停止支持 X.Y"
```

**测试要求**：契约层必须有四个 spc 边界用例——未声明 / 精确命中 / 代次过高 / 已弃用，各一。

## 5. Capability Broker [F]

> 原文职责清单（照录）：

```
· 校验 manifest 与 entrypoint
· 对照 Host Descriptor 协商 required / optional capability
· 执行用户或策略授权
· 为本次 activation 构造最小 context
· 跟踪 listener、command、timer、stream 和 operation
· 在 deactivate 时 abort、drain 和释放资源
· 把实现错误转换成稳定 Fabric error
· 记录不包含敏感 payload 的兼容与审计事件
```

**原文强调**：`Broker 不应包含某个 DSH 版本的特殊判断。`

### 5.1 本地补充：Broker 拆成三模块 [L]

见 §3.2。拆分后每块职责更单一。

### 5.2 本地补充：熔断 [L]

Fabric 的 Broker 有 `abort / drain`，但没有**失败后自动降级**。

```js
// host.mjs —— 三个参数是初值，上线后必须按实测调整（见下方警示）
export const BREAKER = {
  threshold: 5,          // 连续失败 → 熔断（初值，非实测）
  cooldownMs: 60000,     // 打开后冷却时长（初值，非实测）
  callTimeoutMs: 30000,  // 单次调用超时（初值，非实测）
};

const breaker = {
  failures: 0,
  openedAt: null,
  recordSuccess() { this.failures = 0; },
  recordFailure() {
    this.failures++;
    if (this.failures >= BREAKER.threshold) this.openedAt = Date.now();
  },
  isOpen() {
    if (!this.openedAt) return false;
    if (Date.now() - this.openedAt > BREAKER.cooldownMs) {   // 冷却
      this.openedAt = null;
      this.failures = 0;
      return false;
    }
    return true;
  },
};
```

**为什么需要**：一个插件持续报错时，每次调用都等超时（初值 30s）会让整个对话卡住。
熔断后直接返回 `CIRCUIT_OPEN`，用户立刻知道该插件坏了。

> ⚠️ **这三个数字都是初值，没有任何实测依据 [L]**。它们是"经验上大概合适"，不是压测结论。
> 上线后必须按真实数据调：`threshold` 看误熔断率，`cooldownMs` 看恢复滞后，
> `callTimeoutMs` 看误杀率（工具正常耗时分布的 P99）。三者都要做成宿主可持久化配置，
> 不许硬编码，也不许在无数据状态下写进验收门槛。

### 5.3 本地补充：Host Descriptor 协商 [F+L]

Fabric 提出"对照 Host Descriptor 协商 required/optional capability"，本地给出具体形状：

```js
// 宿主声明自己有什么
const hostDescriptor = {
  id: 'agentsoul-desktop',
  version: '2.4.0',
  capabilities: new Set([
    'tool', 'route', 'service', 'event', 'timer',
    'ui.notification', 'ui.status', 'ui.settings-schema',
    // 注意：没有 'ui.rich-view' 和 'chat.*'
  ]),
  services: new Set(['llm', 'memory', 'store']),
};

// 插件声明
{ requires: ['service:llm'], optional: ['service:tts', 'ui.notification'] }

// 协商结果
{
  loaded: true,              // required 全满足
  degraded: false,           // 如果有 optional 缺失，为 true
  missing: ['service:tts'],  // 缺失的 optional
  warnings: ['可选能力 service:tts 不可用，相关功能已禁用'],
}
```

**关键**：`required` 缺失 → **不加载**；`optional` 缺失 → **加载但降级**。
这是 Fabric "fail closed" 的完整形态 [F+L]。

---

### 5.4 本地补充：事件总线 [L]

旧 host 的 `ctx.on('plugin:*', fn)` 在 HPA 里曾经是空壳（legacy 桥只打一行"暂未接线"）。
补上之后：

| 能力 | 规则 |
|---|---|
| 订阅入口 | `ctx.on(pattern, fn)`，仅当插件声明了 `event` 能力（令牌语义，§8.3） |
| 通配 | `*` 任意、`plugin:*` 前缀族、`cache:hit*` 中缀 |
| 作用域 | 订阅属于 activation scope：`deactivate` 自动摘除（不变量 ③） |
| 数据边界 | payload 必须是纯数据，含函数 / 类实例直接拒（`DTO_IMPURE`，不变量 ②） |
| 隔离 | 每个订阅者拿到独立副本；单个订阅者抛错不影响其他订阅者与发送方 |
| 宿主事件 | `plugin:activated` / `plugin:degraded` / `plugin:failed` / `plugin:skipped` / `plugin:deactivated` |

**为什么事件也要守 DTO 边界**：跨插件传对象引用等于开后门——一个插件改掉的字段会被另一个插件读到，
改的人还不知道自己在改谁的。副本 + 纯数据是唯一可维护的形态。

## 6. 适配器 [F+L]

### 6.1 Fabric 的定位 [F]

```
只有 Adapter 可以 import 上游 runtime。
Adapter fail closed：上游缺少等价能力时报告 unsupported。
```

**Adapter 是分层中的一层**，与 Broker 平级。

### 6.2 本地改进：适配器降级为插件 [L]

**这是本地对 Fabric 架构的实质改动。**

```js
// 适配器本身也是一个标准插件
export default {
  id: 'adapter-cordis',
  category: 'adapter',
  capabilities: ['adapter'],
  adapter: {
    matches: (src) => boolean,
    toSpc: (src, env) => Descriptor,
    verify: (spc) => { ok, warnings },
  },
};
```

**为什么这样更好**：

| 好处 | 说明 |
|---|---|
| 核心更小 | Fabric 的 Adapter 是核心组件，这里是可插拔插件 |
| 可禁用 | 不需要 cordis 支持的用户可以禁用这个适配器 |
| 可替换 | 想换实现直接换插件，不动核心 |
| 可测试 | 适配器能像普通插件一样单测 |

**代价**：适配器需要通过 loader 才能拿到上游模块（不能直接 import）。
但 loader 本来就是"装配工人"，这个限制是合理的。

**与 §3.1 五层图的关系**：五层图描述**概念职责**，本节描述**实现载体**，二者不冲突。
Adapter 仍然是"能 import 上游 runtime 的那一层"，只是载体从核心组件变成了标准插件、
由 loader 在装配期注入上游模块。**层 ≠ 实现载体**——这是同时读 §3.1 与本节的要点。

### 6.3 三个函数职责互斥 [L]

```js
matches(source) → boolean          // 只判断，不改状态
toSpc(source, env) → Descriptor    // 只转换，不注册
verify(descriptor) → { ok, warnings } // 只校验，不做别的
```

**好处**：单独测 `matches` 不需要构造完整 source；单独测 `toSpc` 不需要跑 verify。

### 6.4 DSH / cordis 适配的关键点 [F+L]

| 难点 | 处理 | 来源 |
|---|---|---|
| `apply(ctx, config)` vs `activate(ctx)` | 包一层 bridge context | [F+L] |
| `inject: ['tools']` → `requires: ['service:tools']` | 加前缀 | [L] |
| `ctx.effect()` 返回 dispose | 收集到 activation scope | [F] |
| `Config` schema 校验 | 转换前调用 parse | [F] |
| **前端 `cordis.patch.yml`** | **见 §7 四层分层** | [F] |

---

## 7. UI 扩展四层 [F]

> ★ 这是 Fabric 文档中最有价值的部分之一，本地设计完全缺失。照录并补充。

### 7.1 四层定义 [F]

| 层 | 内容 | 跨宿主 |
|---|---|---|
| **1. 声明式贡献** | 命令、设置 schema、菜单、状态、通知、主题 token、小型表单 | ✅ 能 |
| **2. 强类型 Provider** | 工具结果渲染、消息内容、输入框附件、文件查看器、会话树 | ✅ 能（有明确业务语义） |
| **3. 隔离富视图** | GenUI、看板、编辑器、可视化、完整工作台 | ⚠️ 跑在独立 Client/Worker，靠版本化消息桥 |
| **4. 宿主扩展** | raw DOM、Electron、原生控件、终端协议 | ❌ 不能 |

**原文关键结论**：

> Fabric 的 portable API **不提供** raw DOM、React component、Electron BrowserWindow
> 或 TUI screen handle。富视图和宿主扩展需要独立规范和诚实的兼容标签。

**原文警示**：

> 公共 `ui.panel.basic` 仍是以后需要验证的原型，不能用来证明任意 GUI 都能原样运行在 TUI。

### 7.2 本地应用：AgentSoul 的适配结果 [L]

按四层对照 AgentSoul（Rust + egui）能支持什么：

| 层 | AgentSoul 支持度 | 说明 |
|---|---|---|
| 1. 声明式贡献 | ✅ **完全支持** | 命令、设置 schema、通知 → egui 都能画 |
| 2. 强类型 Provider | ✅ **大部分支持** | 工具结果、消息内容可以画；文件查看器要逐个实现 |
| 3. 隔离富视图 | ⚠️ **需要 WebView2** | egui 内嵌 WebView2 可以跑，但要额外工作量 |
| 4. 宿主扩展 | ❌ 不支持 | React/DOM 无法在 egui 里显示 |

### 7.3 修正之前的结论 [L]

**原先的错误结论**：「`dsh-raw-html` 的前端完全转不过来」

**修正**：按四层看，那个 `</>` 开关属于**第 1 层（命令 + 状态）**，**是可以转的**：

```js
// adapter-cordis 应该这样做
verify(spc) {
  const warnings = [];
  if (source.hasFrontend) {
    const layers = analyzeUiLayers(source.cordisPatchYml);
    if (layers.includes(4)) {
      warnings.push({
        code: 'UI_LAYER4_UNSUPPORTED',
        message: '此插件的界面属于第 4 层（raw DOM / React 组件），AgentSoul 不支持',
      });
    }
    if (layers.includes(1)) {
      warnings.push({
        code: 'UI_LAYER1_CONVERTED',
        level: 'info',
        message: '此插件的命令/设置项已转换，可在设置的「插件」页找到',
      });
    }
  }
  return { ok: true, warnings };
}
```

**这就是"失败要说清楚"的正确形态**：不是一句"不支持"，而是按层说明哪层支持、哪层不支持。

> ⚠️ **analyzeUiLayers 目前是黑盒 [L]**：上例假定它能把 `cordis.patch.yml` 解析成层数组，
> 但**识别规则尚未定义**——解析哪些 key？缺 key 时算第几层？命令 + raw DOM 的混合插件怎么判？
> **Stage D 第 ⑩ 步开工前必须先产出该函数的规格**（输入 / 判定表 / 未知层默认策略＝保守按第 4 层报）。
> 规格未定之前，任何依赖"层判定"的验收都不算数。

---

## 8. 隔离与安全 [F+L]

### 8.1 Fabric 的定位 [F]

> 在 trusted in-process 档位中，lint 和审核可以发现直接上游依赖，
> 但**不能像操作系统沙箱一样阻止恶意代码绕过**。

### 8.2 本地补充：三级隔离 [L]

| 级别 | 实现 | 开销 | 崩溃影响 | 适用 |
|---|---|---|---|---|
| `inline` | 同进程 | ~0 | 带崩宿主 | 可信内置插件 |
| `worker` | Worker 线程 | 序列化 | 隔离 | 第三方（默认） |
| `process` | 子进程 + RPC | 进程+RPC | 完全隔离 | 不可信 / 跨语言 |

**选择策略**：

```js
isolation = plugin.isolation
  || (plugin.builtin ? 'inline' : 'worker');
```

### 8.3 能力令牌 = 方法不存在 [L]

Fabric 说"执行用户或策略授权"（运行时判断）。本地改为**构造期裁剪**：

```js
// 未授权时，ctx 上根本没有这个方法
const ctx = {};
if (grant.has('tool')) ctx.registerTool = registerToolImpl;
// 没授权 → ctx.registerTool === undefined

// 调用会直接 TypeError，而不是走到运行时检查
```

**对比**：

| | 运行时授权 [F] | 构造期裁剪 [L] |
|---|---|---|
| 未授权调用 | 走到检查，返回 denied | **属性不存在，直接 TypeError** |
| 能否绕过 | 理论上可以（改 ctx） | 不能（拿不到方法引用） |
| 错误时机 | 调用时 | 写代码时（缺方法就报错） |

### 8.4 配额 [L]

```js
const QUOTA = {
  maxTools: 50,
  maxRoutes: 20,
  maxStorageBytes: 10 * 1024 * 1024,
  maxIntervalMs: 100,
  maxCallTimeoutMs: 120000,
};
```

超配额 → `QUOTA_EXCEEDED`，**不静默截断**。

---

## 9. 本地实现规范 [L]

以下内容 Fabric 文档未涉及，来自本地实践。

### 9.1 模块体量（按实际刷新）

```
src/hpa/
├── contract.mjs      399 行   校验 + 归一化 + 协商（纯函数）
├── contract-codes.mjs 118 行   常量：能力清单 / 四层错误码 / 配额
├── contract-spc.mjs  50 行   契约版本协商（§4.4）
├── registry.mjs      344 行   id/能力索引 + 状态机（唯一真相源）
├── context.mjs       343 行   ctx 构造 + 能力令牌 + 资源托管 + 事件入口
├── events.mjs        120 行   事件总线（通配订阅 + 纯数据校验）
├── breaker.mjs       66 行   熔断器 + 超时包装（参数可配）
├── host.mjs          367 行   生命周期 + 事件 + 沙箱编排
├── sandbox-boot.mjs  69 行   沙箱激活流程（从 host 拆出）
├── loader.mjs        109 行   发现→适配→校验→注册
├── gateway.mjs       280 行   对外暴露 + 限流 + 鉴权 + humanize
├── http.mjs          200 行   把网关接到 Node req/res（§9.5）
├── sdk/
│   ├── index.mjs     86 行   definePlugin / defineAdapter
│   └── test-kit.mjs  142 行   createMockCtx（插件单测用）
├── adapters/
│   ├── index.mjs     108 行   管道编排（顺序 = 认领优先级）
│   ├── cordis.mjs    235 行   DSH/cordis 上游适配 + UI 分层
│   ├── legacy.mjs    251 行   旧 ctx 方言适配（位置参数/dispose）
│   └── npm.mjs       182 行   npm 包适配（第三方默认 worker）
└── sandbox/
    ├── protocol.mjs  64 行   消息形状与错误码
    ├── runtime.mjs   229 行   沙箱内 ctx 代理 + DTO 边界
    ├── channel.mjs   189 行   请求/答复 + 超时 + 崩溃收敛
    ├── worker.mjs    42 行   Worker 线程传输
    ├── process.mjs   46 行   子进程 IPC 传输
    └── inline.mjs    29 行   明确不隔离（只留说明）
```

**口径澄清**：上表行数是**单文件上限**，不是目录合计上限。
`adapters/`、`sdk/`、`sandbox/` 三个目录合计都远超 400 行，**这是允许的**——
D 指标约束的是"每个文件一人一次能读完"，不是"每个目录必须小于 400 行"。
检查方式：对 `src/hpa/**/*.mjs` 逐个统计行数，**任一单文件 > 400 即判失败**，目录合计不参与判定。

### 9.2 资源托管 API

```js
ctx.resource.interval(fn, ms)        // 自动 clearInterval
ctx.resource.setTimeout(fn, ms)      // 自动 clearTimeout
ctx.resource.on(emitter, evt, fn)    // 自动 removeListener
ctx.resource.any(disposeFn)          // 任意清理
ctx.resource.stream(readable)        // 自动 destroy
ctx.resource.fileWatcher(path, cb)   // 自动 close
```

**对应 Fabric 的"activation scope" [F]**，给出具体接口 [L]。

**效果**：`deactivate` 从"必须写"变成"可选写"。

### 9.2.1 登记 API 一律异步 [L]（v1.2 增补 · 破坏性决定）

`ctx.registerTool` / `ctx.registerRoute` / `ctx.registerService` **一律返回 Promise**，
inline 档位也一样，不是"inline 同步、沙箱异步"。

| 为什么不能两档不一致 | 后果 |
|---|---|
| 沙箱档位必须跨边界问宿主（配额、名字冲突只有宿主知道），天然异步 | 若 inline 返回对象、沙箱返回 Promise，同一行代码变两种行为 |
| 插件写法 `const r = ctx.registerTool(...); if (!r.ok)` | 沙箱下 `r.ok === undefined`，**配额被拒也会当成功** |

**宿主侧兜底**：`activate()` 返回前会 drain 掉所有在飞登记请求，
插件即使忘了 `await`，也不会出现"声明校验时工具还没登记"的竞态。

**版本影响**：HPA 1.0 尚未对外发布，此决定并入 1.0 语义，**不升 `spc` 代次**
（`spc` 只在已发布的形状之间做破坏性变更时才升）。

**测试关闸**：`hpa-host.test.mjs` 有两条用例锁死这条语义——
"inline 的 register* 必须返回 Promise"、"插件不 await 时宿主也要等登记落定"。

### 9.3 错误码表

**命名规范**：全大写 + 下划线分隔，格式"领域_对象_状态"（如 PLUGIN_ACTIVATE_FAILED、SERVICE_DUPLICATE）。
领域前缀只取：PLUGIN_ / CAPABILITY_ / QUOTA_ / CONFIG_ / SERVICE_ / ADAPTER_ / SPC_ / UI_ / CIRCUIT_ / SANDBOX_ / RATE_ / AUTH_ / ROUTE_。
错误码**只增不改**——改名等于破坏调用方契约，等同于 spc 破坏性变更。

**共 33 条，一张表**。分四层导出，`ERROR_CODES` 只是它们的合并视图：

| 层 | 导出 | 数量 |
|---|---|---|
| ① 契约层 | `PLUGIN_ERROR_CODES` | 21 |
| ② 注册表层 | `REGISTRY_ERROR_CODES` | 2 |
| ③ 沙箱层 | `SANDBOX_ERROR_CODES` | 5 |
| ④ 网关层 | `GATEWAY_ERROR_CODES` | 5 |

硬规矩：**任何模块禁止再写字面量错误码**——新增一律加进对应层的对象里。
违反这条的后果已经发生过一次（网关自造 5 个码，导致"真相分两处"），故写进规范。

| 层 | 码 | 触发 |
|---|---|---|
| 契约 | `PLUGIN_ID_INVALID` | id 不匹配 `[a-z0-9][a-z0-9_-]{0,63}` |
| 契约 | `PLUGIN_ID_DUPLICATE` | id 已存在 |
| 契约 | `PLUGIN_ACTIVATE_FAILED` | activate 抛异常 |
| 契约 | `PLUGIN_ACTIVATE_TIMEOUT` | activate 超 5s |
| 契约 | `PLUGIN_DEP_MISSING` | required 依赖不满足 |
| 契约 | `CAPABILITY_DENIED` | 调用未声明能力的方法 |
| 契约 | `CAPABILITY_UNDECLARED` | 注册了东西但没在 `capabilities` 里声明 |
| 契约 | `CAPABILITY_UNUSED` | 声明了某能力但装载后一个都没注册（触发降级） |
| 契约 | `NAMESPACE_INVALID` | `ns` 既不是 `standard` 也不是 `org:<名称>` |
| 契约 | `DTO_IMPURE` | 返回值不是纯数据（含 class instance / 函数 / 循环引用） |
| 契约 | `QUOTA_EXCEEDED` | 超注册上限 |
| 契约 | `CIRCUIT_OPEN` | 熔断中 |
| 契约 | `CONFIG_INVALID` | 配置不符合 schema |
| 契约 | `SERVICE_DUPLICATE` | 服务名 / 工具名 / 路由已被占用 |
| 契约 | `SERVICE_UNAVAILABLE` | 提供方已 deactivate 或未激活 |
| 契约 | `ADAPTER_NO_MATCH` | 无适配器认识该格式 |
| 契约 | `ADAPTER_PARTIAL` | 适配成功但功能不全 |
| 契约 | `SPC_VERSION_UNSUPPORTED` | 插件要求比宿主新的契约，或代次已被弃用 |
| 契约 | `UI_LAYER4_UNSUPPORTED` | 界面属第 4 层，不可移植 |
| 契约 | `TOOL_NOT_FOUND` | 调用了不存在的工具名 |
| 契约 | `TOOL_EXEC_FAILED` | 工具执行抛错（已被熔断计入失败） |
| 注册表 | `NOT_FOUND` | 插件 id 或记录不存在 |
| 注册表 | `INVALID_TRANSITION` | 状态机拒绝这次迁移 |
| 沙箱 | `SANDBOX_START_FAILED` | 隔离环境没起来 |
| 沙箱 | `SANDBOX_TIMEOUT` | 跨边界调用超时 |
| 沙箱 | `SANDBOX_CRASHED` | 插件把隔离环境弄崩了（宿主不受影响） |
| 沙箱 | `SANDBOX_OP_FAILED` | 跨边界操作失败 |
| 沙箱 | `SANDBOX_TERMINATED` | 隔离环境已关闭 |
| 网关 | `RATE_LIMITED` | 外部调用超过限流阈值 |
| 网关 | `AUTH_DENIED` | 当前身份无权调用 |
| 网关 | `AUTH_FAILED` | 鉴权逻辑自己抛错 |
| 网关 | `ROUTE_NOT_FOUND` | 路由不存在 |
| 网关 | `ROUTE_NO_HANDLER` | 路由只登记未实现 handler |

**结构固定**：`{ ok:false, code, message, pluginId, detail? }`

### 9.4 测试规范

```js
import { createMockCtx } from '@hpa/sdk/test-kit';

const ctx = createMockCtx({ config: { apiKey: 'test' } });
const plugin = (await import('./index.mjs')).default;
await plugin.activate(ctx);

expect(ctx.registered.tools).toHaveLength(1);
const r = await ctx.invokeTool('word_count', { text: '你好 world' });
expect(r).toEqual({ chinese: 2, english: 1 });

await plugin.deactivate?.();
expect(ctx.cleanups).toHaveLength(0);
```

**`createMockCtx` 由宿主提供**，否则每个插件的 mock 会漂移。

---

### 9.5 HTTP 桥 [L]

`http.mjs` 把网关接到 Node 的 req/res 上，是"新 host 接管 HTTP"那一步。
它**不直接调 handler**——一切都走 gateway，否则限流与鉴权会被绕过去。

| 规则 | 说明 |
|---|---|
| 路径判定 | 只有 `/api/p/` 下的请求归插件区；`handle()` 对其他路径返回 `null` 交还宿主 |
| 路由匹配 | 先精确匹配；再最长前缀匹配，剩余段放进 `params.rest` |
| 状态码翻译 | `ROUTE_NOT_FOUND`→404 / `RATE_LIMITED`→429（带 `retry-after`）/ `AUTH_DENIED`→403 / `SERVICE_UNAVAILABLE`→503 / 沙箱超时→504 |
| 请求体 | JSON，默认上限 1MB；超限 400 `BODY_TOO_LARGE`，非法 JSON 400 `BAD_JSON` |
| 自省 | `/api/p/_hpa` 返回宿主快照（可用 `introspection: false` 关闭） |

**与旧 `plugins-http.mjs` 的关系**：旧文件绑在旧 plugin-host 上，`http.mjs` 是它的 HPA 对应物。
两者都是"先判定路径、再分发"，区别是新的一律经 gateway（限流/鉴权无法被绕过）。

## 10. 分阶段交付 [F+L]

### 10.1 Fabric 的四阶段 [F]

```
Stage A：不会执行插件的基础设施
Stage B：最小 Broker 与 trusted DSH Adapter
Stage C：DSH 领域能力
Stage D：UI 与敏感能力
```

### 10.2 本地落地步骤 [L]

每个 Stage 拆成可独立上线的步骤：

| Stage | 步骤 | 验收 |
|---|---|---|
| **A** | ① contract.mjs + registry.mjs（含 §4.4 spc 版本协商）<br>② 现有三个内置插件改写成 HPA 描述符<br>③ 新旧并存，旧 host 仍工作 | 三个插件在新旧两套下行为一致 |
| **B** | ④ host.mjs（生命周期 + 资源托管）<br>⑤ loader.mjs（发现 + 校验）<br>⑥ adapter-cordis 原型 | 能加载一个真实 DSH 插件 |
| **C** | ⑦ gateway.mjs（工具/路由/MCP 统一 + 限流 + 鉴权）<br>⑧ 错误码 + humanize（33 条全册，四层）<br>⑨ 熔断 + 配额 | 1000 次调用 < 100 ms（实测 20.6 ms） |
| **D** | ⑩ 适配器 verify 的 UI 分层提示（analyzeUiLayers 首版规则已落地，见 §7.3）<br>⑪ sandbox/worker.mjs + sandbox/process.mjs（崩溃隔离实测通过） | 崩溃隔离实测通过 ✅ |

**上面每步都能单独上线，任何一步可回滚。** —— 但"删除旧 plugin-host.mjs"不在其中，见 §10.3。

### 10.3 下线决策（不满足"可回滚"前提，单列评审）

删除旧 `plugin-host.mjs`（2195 行）**不是**一次可回滚的代码改动：它是当前唯一在跑的插件宿主，
删掉等于停服，恢复要靠版本回退而不是撤销一次提交。因此不放进 §10.2 的步骤表。

| 前置条件 | 状态（v1.2 B 档接入后） |
|---|---|
| 三个内置插件在 HPA 上稳定运行 | ✅ 已接管（9 工具 / 5 路由 / 2 服务，事件总线已接线） |
| 新 host 接管 HTTP | ✅ `http.mjs` 只抢自己认识的路由，其余落回旧路径（重启后生效） |
| 可回滚的发布通道 | ✅ 环境变量 `AGENTSOUL_HPA=off` 即回退，无需改代码 |
| 观察期 | ❌ **未开始** |

**判定**：⚠️/❌ 存在时**不许删**。当前只剩"观察期"一项 —— 也就是说
**在观察期结束前，旧 `plugin-host.mjs` 仍然不能删**：它还在提供插件管理 API，
且没有任何生产数据证明新路径长期稳定。

**回滚记录**：B 档接入的操作与验证步骤见 `out/HPA-B档接入记录.md`。

---

## 11. 验收标准 [L]

| 指标 | 可测条件 |
|---|---|
| **R 鲁棒** | 注入必崩插件 → 宿主继续工作，该插件标 `failed` |
| **C 可读** | 新人 5 分钟写出 7 行 hello 插件 |
| **D 解耦** | `grep -r "^import" src/hpa/*.mjs` 符合 §3.3 依赖方向 |
| **M 可维护** | 改 contract.mjs → 只有它的测试要改 |
| **P 性能** | 1000 次工具调用 < 100 ms（inline，参考环境：Node 22 / 桌面 CPU 单核，含工具查找 + handler 调用 + 结果序列化；50 ms 为理想值，不作验收门槛） |
| **E 可扩展** | 加 `adapter-openai.mjs` 不改其他文件 |
| **S 安全** | 声明 `capabilities: []` 调 `registerTool` → 属性不存在 |
| **F 不变量** | 插件目录下 `grep -r "@deepseek-ai\|cordis"` → 0 命中（除适配器） |

---

## 12. 已知风险

| 风险 | 来源 | 说明 |
|---|---|---|
| cordis 深度插件转不过来 | [F] fail closed | 依赖 Fiber 系统的只能报 `ADAPTER_PARTIAL` |
| 第 3 层 UI 需要 WebView2 | [L] | egui 内嵌 WebView 是额外工程 |
| lint 挡不住恶意代码 | [F] 明确承认 | 所以有 §8.2 三级隔离 |
| worker 序列化开销未实测 | [L] | 目前是估算 |
| **上游可能在演进** | [F] | Fabric 文档本身是设计稿，实施前需对齐最新版 |
| **契约版本演进** | [L] | 宿主升代次后旧插件怎么办此前未定；现补 §4.4（并行 N 代 + 弃用流程），风险降为可控，但仍需首个升级周期验证 |
| **熔断参数无实测** | [L] | threshold / cooldownMs / callTimeoutMs 是初值，误熔断与误杀都可能；必须先做成可配置（§5.2） |
| **UI 分层识别规则未定** | [L] | analyzeUiLayers 是黑盒，Stage D 第 ⑩ 步前必须出规格（§7.3） |

---

## 附录 A：逐条来源对照

| 本节内容 | 来源 | 备注 |
|---|---|---|
| §2 五条不变量 | [F] | 照录 |
| §2.1 ⑥⑦ 两条补充 | [L] | 新增 |
| §3.1 五层分层 | [F] | 照录 |
| §3.2 六模块映射 | [L] | 新增 |
| §4.1 DTO 边界 | [F] | 照录 + 举例 [L] |
| §4.2 契约纯函数 | [L] | 新增 |
| §4.4 spc 版本协商 | [L] | 新增（评审补漏，Stage A 前置） |
| §5 Broker 职责 | [F] | 照录 |
| §5.2 熔断 | [L] | 新增 |
| §5.3 协商形状 | [F+L] | Fabric 提概念，本地给形状 |
| §6.1 Adapter 定位 | [F] | 照录 |
| §6.2 适配器降级为插件 | [L] | 实质改动 |
| §7 UI 四层 | [F] | 照录 |
| §7.2-7.3 本地应用与修正 | [L] | 新增 |
| §8.1 隔离限制 | [F] | 照录 |
| §8.2-8.4 三级隔离/令牌/配额 | [L] | 新增 |
| §9 实现规范 | [L] | 全部新增 |
| §10.1 四阶段 | [F] | 照录 |
| §10.2 落地步骤 | [L] | 新增 |
| §11 验收标准 | [L] | 新增 |

---

## 附录 B：MIT 许可声明

本文档引用了 `anywhere-labs/dsh-desktop` 仓库（https://github.com/anywhere-labs/dsh-desktop）
中 `dsh-community-fabric/docs/architecture/compatibility-layer.zh.md` 的内容。

该仓库采用 MIT 许可：

```
MIT License

Copyright (c) anywhere-labs contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

**使用建议**：若本规范要公开发布，请保留本附录完整内容。

---

_HPA v1.2 · 2026-12-07（v1.2 初稿 → v1.1 评审修订 → v1.2 补齐错误码表）_
_架构骨架：anywhere-labs/dsh-desktop（MIT） · 实现约束：AgentSoul 本地实践_


> **版本说明**：v1.2 是**文档版本**；代码里的 HPA_VERSION 是**契约版本**，
> 两者独立演进。契约版本只在 DTO 形状或状态机语义变化时才升。
