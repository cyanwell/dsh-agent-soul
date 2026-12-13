# Wave 6: Harness v4.0 + Long-Horizon Stability

**AgentSoul v4.0 · 工程开发规格**

| 项目 | 定义 |
|---|---|
| 审计基线 | Git `9c2230a5`，实际源码及现有测试 |
| 开发目标 | 原生工程 Agent、隔离式并行开发、自动审查闭环、50–100 轮稳定执行 |
| 技术约束 | Node.js 22+、ESM、零新增 npm 依赖、Windows PowerShell 5.1、Git for Windows |
| 兼容要求 | 保留现有会话、工具协议、Preset、MCP、Swarm、Committee 和换气机制 |
| 发布门禁 | 0 P0、0 P1、0 协议类 400、0 静默卡死、100% 指定故障恢复 |
| 文档状态 | 只读审计与设计稿，未修改仓库 |

---

## DS1 · 架构结论

**AgentSoul 已具备相当完整的 Harness 基础。Wave 6 应集中解决工程执行的一致性、隔离性和可恢复性。**

源码中的实际目录与需求描述略有不同。

- PTC 位于 `src/harness/ptc-*.mjs` 和 `ptc-worker.cjs`，没有独立的 `src/ptc/`。
- Swarm 位于 `plugins/soul-swarm/`，原生团队聚合层位于 `src/team/`，没有独立的 `src/swarm/`。
- 文件写域锁、DAG 调度、独立审计和 Git 取证已经存在于 `plugins/agent-committee/lib/`。
- 会话编排、上下文编译、工具摘要及原生工具日志已有独立实现。

建议保留这些模块，引入一个贯穿工程任务生命周期的 **TaskRun 执行层**。

```text
Settings / Developer Workbench / CLI
                  │
            Harness Runtime
                  │
          TaskRun Coordinator
         ┌────────┼─────────┐
         │        │         │
       Agent    Swarm    Review Agent
       Loop    Committee      │
         └────────┼─────────┘
                  │
          ToolRegistry.execute
                  │
     Policy → Hooks → Ownership → Execute
                  │
        Result → Digest → Tool Log
                  │
       Run Journal / Checkpoint / SSE
                  │
      Git Worktree / Wave Integration
```

### 设计原则

1. 一个工程任务拥有唯一 `runId`，可以跨多个回合、会话、Agent 和进程重启。
2. 每次具有副作用的操作必须具备可审计的执行记录。
3. 单步工具与按需 PTC 共享同一套权限、锁、日志和故障处理规则。
4. 模型负责规划、实施和审查，确定性程序负责权限、预算、状态转换和验收。
5. 上下文压缩允许遗忘历史细节，执行状态必须完整保留。

---

## DS2 · Current Capability Gap Matrix

### 2.1 能力矩阵

| 能力 | 当前实际实现 | 缺口与风险 | Wave 6 |
|---|---|---|---|
| 原生工具 | `src/tools/registry.mjs` 已有注册、Guard、超时、摘要契约。`coder-tools.mjs` 已有 patch、grep、glob、范围读取 | 工具副作用分类分散，业务失败可能被包装成成功 | **P0** 统一执行契约 |
| 并行工具 | `loop.mjs` 已支持只读工具 `Promise.all`，按原调用顺序落帧 | 缺乏统一并发预算，混合读写批次整体串行 | P1 受限调度器 |
| Git | `coder-tools.mjs:401` 探测 Git HEAD。Committee 已有 baseline、diff、取证和回退 | 缺少通用 Git 生命周期、可靠状态快照和统一操作 API | **P0** Git Service |
| Worktrees | 已能识别 `.git` 文件形式的工作区 | 缺少创建、绑定、整合、冲突处理、清理及重启对账 | **P0** Worktree Manager |
| Code Review | Committee 已有 `reviewNode`、独立审计、测试弱化检查和审计拒绝流程 | 缺少绑定具体变更快照的 P0/P1 审查修复循环及触发器 | **P0** Review Engine |
| Hooks | `ToolRegistry.guard()`、模型调用前后观察钩子、`.githooks/pre-commit`、隐私检查 | 缺少统一项目级 pre-tool、post-tool、pre-commit 配置和执行记录 | P1 Project Hooks |
| 按需 PTC | 已有 `soul_ptc_catalog`、`soul_ptc_exec`、Worker、并行、checkpoint、写入串行化 | 子调用 ID、权限分类、失败回退、输出预算仍有缺口 | **P0** 加固现有实现 |
| 专家预设 | `presets.mjs` 已有内置及自定义 Preset、工具策略、压缩参数、PTC 开关 | 会话选择主要驻留内存，缺少版本化工程角色及跨重启恢复 | P1 Expert Presets |
| 工具压缩 | `digest-protocol.mjs`、`tool-log-read.mjs`、Rust Domain 5、历史帧指针 | 调用 ID 复用可能造成回查错位，内存回退不能保证重启恢复 | **P0** 稳定寻址 |
| 多 Agent | Swarm、Committee、`spawnSubtask`、`delegate` 已存在 | 调度锁尚未贯穿文件实际写入。部分委派直接调用 `loop.turn()` | **P0** 强制所有权 |
| 实时进度 | `steps_update`、`focus_update`、Todo、FocusState、PTC checkpoint | 缺少稳定步骤 ID、依赖关系、进度事件重放及统一状态源 | P1 Durable Checklist |
| 检查点 | `context-manager.mjs`、`checkpoint-timeline.mjs`、SessionStore 已有追加式压缩 | 上下文摘要不足以恢复正在执行的工程任务 | **P0** Execution Checkpoint |
| Watchdog | 推理退化检测、重复批次守卫、Swarm 行为监督、工具超时 | 重复失败熔断偏晚，超时后操作可能继续，异常停止可能显示成功 | **P0** 执行监督 |
| LLM 容错 | `client.mjs:2205` 已有三次尝试、指数退避、429 及中止处理 | 缺少完整请求期限、流式停滞检测和跨恢复重试预算 | P0 |
| 长程稳定性 | 单轮默认 120 步、无限模式安全上限 500、动态预算、换气、前缀缓存 | 缺少覆盖真实长程任务、进程崩溃和故障组合的统一验收 | **P0** Chaos Bench |
| Developer UI | Settings、原生 Harness 面板、MCP Hub、GitHub 协作、会话 Preset | 缺少 Coding、工程工作台和统一开发者账号落地 | P1 |

### 2.2 本次只读实测结果

除静态审计外，我使用实际 `AgentLoop`、`createHarnessRuntime`、`ToolRegistry` 和内存工具日志进行了两组 **64 轮纯内存对照测试**，并运行了无需写盘的现有协议测试。

| 测试 | 结果 |
|---|---:|
| 现有工具协议及消息配对测试 | **13/13 通过** |
| 64 轮连续调用 | 64/64 完成 |
| 模拟模型请求 | 128 次 |
| 并行工具结果 | 128 条 |
| 检测到的发送消息配对错误 | 0 |
| 跨轮复用调用 ID，历史指针正确回查 | **2/128** |
| 对照组使用唯一调用 ID，历史指针正确回查 | **128/128** |
| Runtime 与 Loop 的 turnId 不一致 | **64/64** |
| 连续相同失败触发默认熔断 | 第 6 次 |
| 熔断后 Runtime 返回 | **`ok:true`** |

另外验证了三个执行层问题。

- handler 返回 `{ok:false}` 时，Registry 外层仍可能返回 `ok:true`。
- `withTimeout()` 返回超时后，原 handler 可以继续执行。
- 未分类工具在写入清单中为 `unknown`，现有 PTC 写工具判定却可能返回 `false`。

这些测试使用模拟模型和内存存储，没有连接真实模型、写入磁盘或启动原生工具日志服务。Rust 工具日志的索引结构也使用会话与调用 ID 组合，需要在正式基准中复测。

**这六类一致性问题应列为 Wave 6 首批修复项。**

---

## DS3 · 核心模块与文件计划

### 3.1 新增文件

统一放在现有 Harness 体系内，避免再建立平行的 PTC 或 Swarm 实现。

| 新增文件 | 职责 |
|---|---|
| `src/harness/task-run.mjs` | 工程任务状态机、续跑、取消、父子任务协调 |
| `src/harness/run-store.mjs` | 事务日志、任务快照、步骤状态、幂等记录 |
| `src/harness/checkpoint.mjs` | 检查点生成、校验、冷启动对账、恢复 |
| `src/harness/tool-policy.mjs` | 工具副作用分类、权限交集、并发资格 |
| `src/harness/tool-executor.mjs` | 统一执行管线、回执、取消和错误归一化 |
| `src/harness/project-hooks.mjs` | 项目 Hooks 配置、执行、超时和审计 |
| `src/harness/project-config.mjs` | 项目级 Coding 配置、验证及可信版本 |
| `src/harness/ownership.mjs` | 文件所有权、租约、冲突检测、写前校验 |
| `src/harness/git-service.mjs` | Git 子进程、状态、diff、patch、提交快照 |
| `src/harness/worktrees.mjs` | Worktree 创建、绑定、整合、回收和对账 |
| `src/harness/review-engine.mjs` | 自动审查、修复、复审、终止条件 |
| `src/harness/review-triggers.mjs` | PR、pre-commit、wave completion 触发和去重 |
| `src/harness/watchdog.mjs` | 重复失败、无进展、超时和强制转向 |
| `src/harness/child-process.mjs` | 统一子进程生命周期、输出上限和终止 |
| `src/harness/coding-http.mjs` | Coding、Run、Review、Worktree HTTP 接口 |
| `src/web/dev-account-http.mjs` | 统一开发者账号代理 |
| `src/harness/package-publisher.mjs` | 产物清单、预检、打包、提交状态 |
| `tools/bench-harness-long-horizon.mjs` | 长程故障与恢复基准 |

### 3.2 必须修改的现有文件

| 文件 | 修改内容 |
|---|---|
| `src/core-entry.mjs` | 创建并注入 RunStore、Ownership、Git、Review、Watchdog 服务 |
| `src/config.mjs` | 增加 `harness.coding`、`harness.stability` 配置 |
| `src/agent/loop.mjs` | 统一 turnId、稳定调用键、批次日志、任务预算及失败转向 |
| `src/agent/context-manager.mjs` | 完整工具组裁剪、发送前最终预算及协议检查 |
| `src/agent/process-guard.mjs` | 有界检测窗口，接入统一 Watchdog 事件 |
| `src/tools/registry.mjs` | 增加工具 effect 契约，统一执行结果及有界日志 |
| `src/tools/builtin.mjs` | 运行期工作区解析、写锁检查、退出码归一化 |
| `src/tools/jobs.mjs` | 工作区绑定、任务归属、取消及重启对账 |
| `src/tools/delegate.mjs` | 统一通过 Harness Runtime 委派，传递预算和权限 |
| `src/tools/todo.mjs` | 兼容持久化工程清单 |
| `src/tools/digest-protocol.mjs` | 稳定日志键、持久化能力声明、确定性摘要 |
| `src/tools/tool-log-read.mjs` | 新旧指针兼容和调用归属检查 |
| `src/harness/session-runtime.mjs` | 接入 TaskRun，持久化运行参数，精确返回任务状态 |
| `src/harness/coder-tools.mjs` | 使用 `ctx.workspace`，写入前验证所有权 |
| `src/harness/soul-tools-bridge.mjs` | 子任务继承受限执行上下文 |
| `src/harness/ptc-tool.mjs`、`ptc-runtime.mjs`、`ptc-worker.cjs` | 统一预算、子调用身份、执行回执和单步回退 |
| `src/harness/presets.mjs`、`mcp-client-hub.mjs` | 专家预设、工具元数据及受控调用 |
| `src/session/store.mjs`、`frame.mjs` | 执行事件关联、投影去重和损坏尾帧检测 |
| `src/llm/client.mjs` | 分阶段超时、可注入退避、重试遥测 |
| `src/security/write-manifest.mjs` | 注册新增写操作和控制类接口 |
| `plugins/soul-swarm/lib/{adapters,swarm-manager,monitor}.mjs` | 注入 runId、workspaceId、ownership、恢复策略 |
| `plugins/agent-committee/lib/{dag,orchestrator,forensics}.mjs` | 对接共享所有权服务、Wave 完工事件及审查引擎 |

UI 文件计划见 DS8。

### 3.3 技术约束

- 继续使用现有 `src/db/engine.mjs` 访问 `node:sqlite`。
- 使用 `node:fs`、`node:crypto`、`node:child_process`、`node:worker_threads`、`node:http`、`node:test`。
- 不引入 Git SDK、流程编排框架、队列服务、额外数据库或 UI 框架。
- 不改变现有普通会话帧的可读性。
- 新增工程能力通过配置逐步启用。

---

## DS4 · TaskRun、工具执行与恢复协议

### W6-A · Durable TaskRun

#### 统一身份

```ts
interface RunContext {
  runId: string
  sessionId: string
  turnId: string
  stepId: string
  waveId?: string
  agentId: string
  workspaceId: string
  leaseEpoch: number
  presetRevision: string
  signal: AbortSignal
}
```

`session-runtime.mjs` 创建 `turnId`，`AgentLoop.turn()` 优先使用传入值。仅直接调用 Loop 且缺少身份时生成新值。

模型调用 ID 与持久化工具日志 ID 分离。

```text
providerCallId = 模型返回的原始 ID

executionId = SHA256(
  runId + turnId + stepId + callOrdinal
)

childExecutionId = SHA256(
  executionId + childOrdinal
)
```

模型协议继续原样使用 `providerCallId`。Domain 5、LRU、工具输出 HTTP 查询和 PTC 子调用使用稳定的 `executionId`。

解决跨轮同名调用、不同 PTC 脚本从 `ptc_1` 重新计数及重启回查错位。

#### 状态机

```text
created → planning → running → verifying → reviewing → completed
                         ↑          │           │
                         └── fixing ┴───────────┘

运行中可进入
    paused / blocked / recovering / cancelled / failed
```

`step_limit`、`huanqi_break`、`loop_guard` 和 `timeout` 均须返回明确停止原因。仅 `completed` 可以计入成功任务。

#### 统一接口

```ts
startRun(spec): Promise<RunSnapshot>

runTurn(sessionId, input, {
  runId, turnId, workspaceId, presetId, signal
}): Promise<TurnReceipt>

resumeRun(runId, expectedRevision): Promise<RunSnapshot>

pauseRun(runId, reason): Promise<RunSnapshot>

abortRun(runId, reason, { cascade }): Promise<RunSnapshot>

subscribeRun(runId, afterSeq): AsyncIterable<RunEvent>
```

### W6-B · 事务日志与检查点

使用独立的 Harness SQLite 数据库，开启 WAL。执行状态关键事务采用 `synchronous=FULL`。

| 表 | 核心内容 |
|---|---|
| `runs` | 状态、版本、目标、预算、配置快照、根会话 |
| `run_steps` | 步骤、依赖、责任 Agent、状态、耗时、证据 |
| `run_events` | 单调递增事件序号及可重放状态变化 |
| `tool_executions` | 执行身份、参数摘要、执行阶段、副作用及回执 |
| `run_checkpoints` | 检查点版本、序号、状态快照、校验和 |
| `workspace_leases` | 工作区、写域、所有者、租约及 fencing epoch |
| `review_rounds` | 目标快照、轮次、发现、复审结论 |
| `worktrees` | 仓库标识、分支、基线、当前 HEAD、生命周期 |

#### 工具执行顺序

```text
1. 持久化 execution intent
2. 权限检查、Hook、文件租约验证
3. 执行工具
4. 持久化 outcome、证据及步骤状态
5. 按调用顺序投影到 SessionStore
6. 推送 SSE
```

现有 Loop 在整批工具执行后才追加调用帧和结果帧，进程中断会留下执行与记录之间的空隙。新增日志必须先记录操作意图。

SessionStore 保留追加式历史。通过 `executionId` 与 `eventSeq` 幂等投影，恢复时补齐遗漏投影，避免重复追加。

#### 检查点策略

- 每完成一个具有副作用的操作，立即持久化回执。
- 每完成一个工具批次，提交步骤状态。
- 每 5 个步骤、每次 Wave 完成、压缩完成、暂停或审查完成，生成完整检查点。
- 保留最近 3 个通过校验的完整快照及其后续事件。
- 检查点只保存必要的结构化状态、摘要、证据指针和预算，不保存模型内部推理内容及明文凭据。

#### 重启恢复规则

| 中断位置 | 恢复动作 |
|---|---|
| 只读工具执行中 | 安全重放 |
| 写入前已记录意图 | 检查文件前置哈希，条件成立后执行 |
| 文件已写入，回执未提交 | 比较预期结果哈希，匹配则补记成功 |
| Git 提交完成，状态未更新 | 核对提交树、父提交及任务记录 |
| 外部提交结果未知 | 查询幂等键及远端状态，无法确认则 `blocked` |
| Worktree 存在但 Agent 已退出 | 回收旧租约，验证 HEAD 后恢复 |
| 最新检查点校验失败 | 回退前一个有效快照并重放后续日志 |

**恢复保证针对已提交状态和可验证副作用。** 对无法确认结果的外部操作，禁止盲目重试。

---

## DS5 · Git、Worktree 与多 Agent 严格隔离

### W6-C · Git Service

```ts
git.inspect(repoId)
git.status(workspaceId)
git.snapshot(workspaceId, mode)
git.diff(snapshotId, opts)
git.checkPatch(workspaceId, patch)
git.applyPatch(workspaceId, patch, expectedTree)
git.commit(workspaceId, approvedSnapshot)
```

优先使用 Git 的机器可读输出。

| 用途 | Git 操作 |
|---|---|
| 仓库识别 | `rev-parse --show-toplevel`、`--git-common-dir` |
| 工作区状态 | `status --porcelain=v2 -z` |
| Worktree 清单 | `worktree list --porcelain -z` |
| 差异 | `diff --binary --full-index` |
| 文件范围 | `diff --name-status -z` |
| Patch 预检 | `apply --check --index` |
| Patch 应用 | `apply --index` |
| 提交快照 | `write-tree` |
| 合并预检 | 支持时使用 `merge-tree --write-tree` |

未跟踪文件使用独立临时索引纳入候选快照。不得为了生成审查 diff 改写用户真实暂存区。

### W6-D · 每任务隔离 Worktree

```ts
worktrees.create({ repoId, runId, agentId, baseSha })
worktrees.bind(runId, workspaceId)
worktrees.integrate(workspaceId, target, expectedBase)
worktrees.cleanup(workspaceId, { expectedHead })
worktrees.reconcile()
```

生命周期如下。

```text
allocate
   ↓
git worktree add -b harness/<run>/<agent> ...
   ↓
bind workspace + acquire ownership
   ↓
edit → test → review → commit
   ↓
integration worktree
   ↓
final verification → approved merge
   ↓
release → cleanup
```

#### 合并及清理硬规则

- 用户主工作区保持原有未提交改动。
- Agent 默认在独立 Worktree 中写入。
- 同一 Wave 的所有分支先进入独立整合工作区。
- 合并前重新核对目标 HEAD、实际变更文件、审查快照和测试结果。
- 遇到冲突时保留 Worktree、分支及冲突证据，任务进入 `blocked`。
- 仅自动回收已登记、无未保存变更、无活跃租约、提交已整合的工作区。
- 禁止无条件 `reset --hard`、`clean -fd` 和强制删除未知工作区。
- 用户未明确授权时，不自动推送远端或合并到受保护目标分支。

### W6-E · 严格文件所有权

现有 Committee 的 `dag.mjs` 已有 `acquireWriteLock()`、`waiting_lock`、路径前缀冲突检测和租赁时间。Wave 6 将其提升为跨任务共享的执行约束。

```ts
ownership.acquire({
  repoId, runId, agentId, writeScopes, ttlMs
})

ownership.assertWrite({
  workspaceId, agentId, leaseEpoch, paths
})

ownership.renew(leaseId, epoch)
ownership.release(leaseId, epoch)
```

**建议默认参数**

| 参数 | 默认值 |
|---|---:|
| 同时运行的写入 Agent | 4 |
| 每个 Agent 并行只读工具 | 8 |
| 租约期限 | 30 秒 |
| 心跳续租 | 10 秒 |
| 锁等待告警 | 30 秒 |
| 锁等待上限 | 120 秒 |

所有权以 `repoId + 规范化仓库相对路径` 为键，跨不同 Worktree 同样检测冲突。

执行侧必须处理 Windows 大小写、目录边界、路径穿越、符号链接、junction、删除和重命名的源与目标路径。写入前再次检查租约 epoch，防止旧 Agent 在租约转移后迟到写入。

尤其需要修改：

- `builtin.mjs` 当前通过注册时的 workspace 闭包定位文件。
- `coder-tools.mjs` 当前同样依赖注册时工作区。
- `jobs.mjs` 和 `run_shell` 可以执行通用命令。
- `delegate.mjs` 当前直接调用 Loop。
- 原生 Swarm Adapter 需要传递任务工作区、权限及执行身份。

**严格模式下，无法确定写域的任意 Shell、外部 MCP 和外部宿主操作，不得获得共享文件系统的直接写权限。** 可以使用受限执行环境，或者让外部 Agent 提交候选 Patch，由受控执行器验证后应用。单纯依赖命令文本检查无法提供严格隔离。

### Windows PowerShell 5.1 兼容要求

- Git 使用 `spawn()` 或 `execFile()`，参数数组、`shell:false`、`windowsHide:true`。
- Git Patch 通过 stdin 传输二进制 Buffer。
- PowerShell 脚本使用显式 `powershell.exe -NoProfile -NonInteractive -File`。
- 不依赖 PowerShell 7 的 `&&`、`||`、`??`、三元表达式。
- 文件路径保留 Unicode，机器可读输出优先使用 NUL 分隔。
- 普通命令输出复用 `src/util/decode.mjs`。
- 子进程树终止必须验证进程归属，防止误杀及后台孤儿进程。
- 启动时探测 Git 功能，缺少可选命令时采用隔离工作区预演或明确降级。

---

## DS6 · Automated Code Review Agent + Project Hooks

### W6-F · Review Until 0 P0 / 0 P1

#### 审查角色

| 角色 | 工具权限 |
|---|---|
| Implementer | 仅指定写域 |
| Reviewer | 只读代码、diff、测试证据、日志回查 |
| Fixer | 仅发现所涉及且已授权的文件 |
| Verifier | 固定验证命令、测试和确定性检查 |
| Coordinator | 调度、状态推进、整合门禁 |

Reviewer 使用独立会话和只读工具白名单。模型配置可以独立选择。

#### 审查结果协议

```ts
interface ReviewFinding {
  id: string
  severity: 'P0' | 'P1' | 'P2' | 'P3'
  file: string
  lineStart: number
  lineEnd: number
  rule: string
  evidence: string
  impact: string
  recommendation: string
  fingerprint: string
}

interface ReviewResult {
  snapshotId: string
  round: number
  complete: boolean
  findings: ReviewFinding[]
  verificationPassed: boolean
}
```

P0 包括数据破坏、权限越界、不可恢复的执行错误等严重问题。P1 包括功能错误、重要回归、协议损坏及恢复不一致。P2/P3 默认记录并展示。

#### 硬门禁

```text
PASS =
    complete
    && reviewedSnapshot === currentSnapshot
    && openP0 === 0
    && openP1 === 0
    && verificationPassed
    && privacyPassed
    && ownershipPassed
```

审查失败、返回格式损坏、模型不可用、覆盖不完整和超时，均不得被解释为空发现。

#### 自动修复状态机

```text
Snapshot
   ↓
Forensic Gate + Tests
   ↓
Independent Review
   ├── 0 P0 / 0 P1 → Final Verify → PASS
   └── 有阻断发现
          ↓
      Assign Fixer
          ↓
      New Snapshot
          ↓
      Re-review
```

建议最多 5 轮，连续两轮相同阻断发现且对应代码无有效变化时，立即切换策略或升级人工处理。达到轮次或预算上限后保持 `blocked`。

任何新改动都会使旧审查结论失效。

### W6-G · 三类触发器

| 触发器 | 审查范围 | 行为 |
|---|---|---|
| `onPR` | PR 的 base SHA 至 head SHA | PR 创建、更新后排队审查，按提交去重 |
| `preCommit` | 即将提交的暂存树 | 本地确定性检查及匹配快照的审查门禁 |
| `onWaveComplete` | 当前 Wave 合并后的完整候选树 | 自动取证、测试、审查、修复和复审 |

PR 事件通过已授权连接获取。优先支持本地 GitHub CLI 查询和受信任事件适配器。

Pre-commit 不在 Git Hook 内无限等待模型。缺少有效审查回执时阻止提交并启动后台审查，完成后允许用户重新提交。

### W6-H · Project Hooks

沿用现有 Guard 的拒绝优先语义。

```text
Built-in Policy
    ↓
Pre-tool Hooks
    ↓
Ownership Validation
    ↓
Tool Handler
    ↓
Normalized Receipt
    ↓
Post-tool Hooks
    ↓
Audit + Digest
```

建议项目配置文件为 `.agentsoul/harness.json`。

```json
{
  "version": 1,
  "coding": {
    "worktrees": {
      "enabled": true,
      "isolation": "per-task",
      "cleanup": "merged-clean-only"
    },
    "review": {
      "enabled": true,
      "onPR": true,
      "preCommit": true,
      "onWaveComplete": true,
      "blockSeverities": ["P0", "P1"],
      "maxRounds": 5
    },
    "hooks": {
      "preTool": ["scope-check"],
      "postTool": ["audit-receipt"],
      "preCommit": ["privacy-guard", "review-gate"]
    }
  }
}
```

安全要求：

- 仓库内新增脚本必须通过项目可信配置登记。
- Hook 接收最小化、脱敏的 JSON 输入。
- Pre-tool 和强制检查失败时阻止操作。
- Post-tool 失败保留已发生的副作用记录，禁止自动重复执行原工具。
- Hook 无权扩大 Preset、只读清单或文件租约授予的权限。
- Hook 禁止递归触发自身。

现有 `.githooks/pre-commit` 调用了 `privacy-guard.mjs --staged --auto-fix`。如果自动修复改变了暂存内容，必须重新计算快照并使旧审查结果失效。

发行版继续复用 `src/web/privacy-sanitizer.mjs`。该模块已明确考虑发行包不包含 `.githooks/` 的情况。

---

## DS7 · On-Demand PTC、Watchdog 与长程稳定性

### W6-I · 按需 PTC

保留现有 PTC Worker 和两项模型工具。默认策略为 `auto`，提供 `off`、`auto` 和 `prefer`，不增加全局强制批处理模式。

| 任务特征 | 调用策略 |
|---|---|
| 单文件读取、编辑、单次命令 | 原生单步 |
| 多个互相独立的读取 | 原生并行 |
| 有规律的大量查询、聚合、过滤 | PTC |
| 中间结果影响下一步决策 | 单步执行及观察 |
| Git 整合、发布、审批 | 受控单步 |
| PTC 编译失败、超时、预算耗尽 | 退回单步并保留已完成操作 |

现有 PTC 默认已有 30 次子调用、8 并发、30 秒计算时间、180 秒墙钟时间及 64 KiB 输出预算，建议保留这些基础值。

重点加强：

1. PTC 子调用必须继承统一 `RunContext` 和更严格的取消信号。
2. `allowWrite` 必须由服务端策略授予，模型参数只能缩小权限。
3. `_ptcChildren` 原始记录通过内部通道写入工具日志，不能绕过输出预算混入模型正文。
4. 子调用按照派发序号归档，完成顺序不影响最终摘要。
5. PTC 失败时返回已完成子调用、未完成子调用及其指针。禁止整段盲目重跑已产生写入的脚本。
6. PTC `checkpoint()` 用于脚本进度。跨进程恢复从已确认的子操作边界继续。

#### 新增专家预设

| Preset | 默认能力 |
|---|---|
| `engineering-planner` | 只读分析、拆解、DAG 规划 |
| `engineering-implementer` | 受控文件修改、按需 PTC |
| `engineering-reviewer` | 只读差异和证据审查 |
| `engineering-verifier` | 固定测试、构建及验证命令 |
| `engineering-integrator` | Worktree 整合及冲突分析 |

复用现有 Preset CRUD。新增 `revision`、`role`、`capabilities`、`budget` 和 `inheritFrom`。

### W6-J · 工具输出确定性压缩

继续沿用现有 `tool:` 和 `v4log:` 指针格式。

统一折叠记录为：

```text
工具名 + 成功状态 + 目标
+ 结果摘要 + 错误首行
+ 原始字节数 + 行数
+ 内容校验值 + 稳定指针
```

保留 `tool_log_read` 的 `slice / grep / args / children / search` 接口。

新增约束：

- 相同输入和结果必须产生一致的语义摘要。
- 计时及时间戳独立存储，避免扰动摘要指纹。
- 仅在原始输出已获得可靠存储回执后允许持久化折叠。
- 内存日志后端必须明确声明 `durable:false`。
- 原生日志不可用时，保留可恢复的内联内容或显式暂停依赖持久化的任务。
- 运行中检查点引用的日志禁止提前回收。
- 工具输出 LRU 增加 16 MiB 总字节上限，同时保留现有 200 条限制。
- Registry 调用日志改为有界环形缓冲区，建议保留最近 2,048 条。

### W6-K · Watchdog

现有三套检测机制继续保留。

- `process-guard.mjs` 检测模型生成过程退化。
- `loop.mjs` 检测相同工具批次。
- Swarm `behavior-watchdog.mjs` 监督团队行为和汇报节奏。

新增任务级 Watchdog，统一进行执行停止和恢复决策。

#### 两次相同失败立即转向

失败指纹：

```text
SHA256(
    toolName
  + canonicalArgs
  + normalizedErrorCode
  + normalizedErrorHead
  + relevantWorkspaceHash
)
```

| 次数 | 动作 |
|---|---|
| 第 1 次 | 保留失败证据，允许一次有意义的重试 |
| 第 2 次 | 发出 `watchdog.pivot`，冻结相同失败操作 |
| 第 3 次相同调用请求 | 执行前拒绝，实际 handler 不再运行 |
| 无可行替代方案 | `blocked`，展示阻塞原因和已尝试方案 |

转向可以是读取更精确的文件范围、修改参数、替换工具、拆分步骤、调整实现或请求有效外部输入。

仅改变提示词、时间戳、无关文件或调用顺序不能重置失败计数。

模型网络传输重试独立计数。429 和服务端暂时故障不应污染工具业务失败指纹。

#### 超时与停滞

建议初始生产默认值：

| 监测项 | 超时 |
|---|---:|
| 普通工具 | 30 秒 |
| Git 操作 | 60 秒 |
| 显式验证命令 | 180 秒，可配置 |
| LLM 首个有效响应 | 45 秒 |
| LLM 流式无有效数据 | 30 秒 |
| 单次 LLM 请求总期限 | 180 秒 |
| 无有效任务进展 | 90 秒告警，180 秒停止 |
| 子进程取消宽限期 | 5 秒 |
| 运行心跳 | 5 秒 |

超时必须同时产生：

```text
watchdog.timeout
tool.cancel_requested
tool.cancelled | tool.outcome_unknown
run.recovering | run.blocked
```

UI 需要显著显示超时对象、耗时、最后进展和下一步动作。心跳、重复日志和模型持续输出相同内容不计作任务进展。

#### LLM 重试

沿用 `chatRetry`，扩展为：

- 429、408、可恢复连接错误、指定 5xx 最多 3 次尝试。
- 支持 `Retry-After`，退避受总期限约束。
- Abort 立即终止退避。
- 流式请求失败时丢弃未完成工具调用，防止半条调用被执行。
- 协议类 400 必须计入失败指标，即使后续降级请求成功。
- 每个物理请求均记录独立 attempt 及错误原因。

---

## DS8 · 50–100 Turn Long-Horizon Chaos Harness

### 8.1 基准入口

计划新增：

```text
tools/bench-harness-long-horizon.mjs
tools/lib/harness-fixture-llm.mjs
tools/lib/harness-chaos-plan.mjs
tools/lib/harness-protocol-validator.mjs
tools/lib/harness-bench-worker.mjs
```

建议 PowerShell 5.1 运行方式：

```powershell
node tools/bench-harness-long-horizon.mjs --turns 80 --seed 41001 --profile chaos --json

if ($LASTEXITCODE -ne 0) {
    exit $LASTEXITCODE
}
```

### 8.2 基准定义

**80 个连续任务回合，每轮包含 2–6 个实际模型步骤。** 至少 200 个模型步骤、300 次工具执行，覆盖同一工程目标的持续修改、审查和验证。

特别区分：

- Turn 表示一次完整 `HarnessRuntime.runTurn()` 调用。
- Step 表示一次模型决策及其工具执行。
- Wave 表示一组完成依赖闭合的工程子任务。

不能将 80 次工具调用报告成 80 轮稳定性。

### 8.3 测试架构

```text
Bench Supervisor
    ├── Deterministic LLM HTTP Server
    ├── Fault Scheduler
    ├── Temporary Git Repository
    ├── Protocol Validator
    └── Harness Child Process
          ├── Real AgentLoop
          ├── Real HarnessRuntime
          ├── Real ToolRegistry
          ├── Real SessionStore
          ├── Real PTC Worker
          ├── Real Checkpoint Store
          └── Real Git Worktrees
```

默认模型采用本地确定性 HTTP 服务，通过真实 `LlmClient` 发出请求，覆盖流式响应、协议转换及重试路径。

基准仅使用临时数据目录、合成仓库、合成工具输出和固定测试凭据，不访问真实会话、真实账号或生产项目。

### 8.4 确定性故障注入表

| 回合 | 注入事件 | 预期行为 |
|---|---|---|
| 1–8 | 初始化目标、清单、代码基线及正常修改 | 建立可恢复状态 |
| 9 | 4 个并行读取，逆序完成 | 结果按原调用顺序组合 |
| 10 | 两轮复用相同 provider call ID | 所有历史指针准确 |
| 12 | 工具抛出异常 | 正确产生失败回执 |
| 14 | handler 返回 `{ok:false}` | 不得误报成功 |
| 16 | HTTP 429 两次后成功 | 受限重试，无重复工具副作用 |
| 18 | HTTP 503 一次后成功 | 恢复当前模型步骤 |
| 20 | 256 KiB 工具输出 | 折叠并成功回查指定行 |
| 22 | PTC 并行聚合及两个 checkpoint | 子调用归属完整 |
| 24 | PTC 超出执行预算 | 保留已完成结果，回退单步 |
| 26 | 相同工具连续失败两次 | 立即转向，禁止第三次实际执行 |
| 28 | 流式响应停止发送数据 | 触发可见超时及恢复 |
| 30 | 四个 Agent 并行，两个写域重叠 | 冲突写入串行，其他任务继续 |
| 32 | 执行意图提交后强制终止进程 | 重启恢复未执行操作 |
| 36 | 写入成功、回执提交前强制终止 | 哈希对账，无重复写入 |
| 40 | 压缩完成后强制终止 | 恢复检查点及未完成步骤 |
| 44 | 切换较小模型窗口 | 自动预算收缩、压缩、正确配对 |
| 48 | 注入重复推理输出 | 触发换气并恢复 |
| 52 | 注入 P0/P1 审查发现 | 自动修复并复审 |
| 56 | 返回损坏的审查 JSON | 阻止错误放行 |
| 60 | 已审查代码再次变动 | 旧审查结果失效 |
| 64 | 事件流断开并重新连接 | 通过事件序号恢复视图 |
| 68 | Worktree 整合冲突 | 保留证据并进入受控阻塞 |
| 72 | 最新检查点损坏 | 回退有效快照并重放 |
| 76 | 大量历史指针分页回查 | 无串读、无越界 |
| 77–80 | 全量验证、复审、整合及清理 | 最终状态与预期一致 |
| 81–100 | 扩展压力组，重复组合故障 | 验证资源曲线与长期稳定性 |

预期阻塞场景由测试驱动器在断言正确阻塞后注入明确的解决事件继续执行。

#### 确定性要求

- 固定随机种子，使用内置伪随机数生成器。
- 故障按 `(turn, step, attempt, executionPhase)` 触发。
- 并行完成顺序通过确定性同步屏障控制。
- 进程崩溃使用真实子进程终止和新进程恢复。
- PTC 使用真实 Worker。
- 强制至少 6 次实际上下文压缩，其中至少 3 次由自然预算水位触发。
- 瞬态网络故障通过 HTTP 层产生，不能直接伪造成功回执。
- 每个指定故障必须记录 `scheduled / injected / observed / resolved`。

### 8.5 协议验证器

每次物理请求发送前及服务端接收后均执行检查。

```text
assistant.tool_calls
    ↓
每个 call ID 恰好一个结果
    ↓
不存在未关联的 tool 消息
    ↓
不存在跨步骤错误归属
    ↓
无未完成的工具组被用户消息截断
    ↓
最终发送正文、工具定义和动态尾部符合预算
```

OpenAI 兼容、Anthropic 和 Gemini 分别验证对应的原生工具协议。

现有 `repairToolMessageProtocol()` 保留，增加修复计数器。正常新会话的修复次数要求为零。专门注入的旧历史损坏允许按预设次数修复，不能借修复器隐藏新产生的问题。

### 8.6 上下文与内存门禁

建议将基准模型配置为：

```text
contextWindow     = 32768
maxOutputTokens   = 2048
context.maxTokens = 20000
safetyMargin      = 4096
compactWatermark  = 0.72
compactRatio      = 0.50
```

复用：

- `computeEffectiveContextBudget()`
- `prepareHarnessContext()`
- `shouldTriggerEpochCompaction()`
- `compactNativeSessionAsync()`
- Wave 5 的 `arbitrateTurnBudget()`

最后一次预算检查发生在协议修复、模型格式转换、工具定义和动态尾部装配完成之后。

### 8.7 Exact Pass / Fail Gates

以下是建议的 Wave 6 发布标准，尚未经过完整基准实测。

| 指标 | PASS 条件 |
|---|---:|
| 完成任务回合 | 80/80，扩展组 100/100 |
| 模型协议类 HTTP 400 | **0** |
| 非预期 4xx | **0** |
| 孤立或缺失工具结果 | **0** |
| 正常历史的协议修复次数 | **0** |
| 静默卡死 | **0** |
| 超时未产生结构化告警 | **0** |
| 相同失败指纹实际执行次数 | ≤ 2 |
| 注入的可恢复 429/5xx 恢复率 | 100% |
| 计划崩溃恢复率 | **100%** |
| 检查点损坏回退正确率 | 100% |
| 已确认副作用重复执行 | **0** |
| 已完成步骤丢失 | **0** |
| 工具指针回查正确率 | **100%** |
| 写域冲突违规 | **0** |
| 过期租约写入 | **0** |
| 实际上下文压缩次数 | ≥ 6 |
| 基准请求最终输入估算 | ≤ 20,000 tokens |
| 上下文预算越界 | **0** |
| Harness Node 进程峰值 RSS | ≤ 512 MiB |
| Harness Node 峰值 heapUsed | ≤ 192 MiB |
| 无崩溃对照组，后 20 轮与预热区间 GC 后堆中位数差 | ≤ 32 MiB |
| 工具输出内存缓存 | ≤ 16 MiB |
| 未退出的任务子进程 | **0** |
| 非预期 Worktree 残留 | **0** |
| 最终 Git tree 与预期结果 | 完全一致 |
| 最终 P0 / P1 | **0 / 0** |
| 所有计划故障实际触发率 | **100%** |

补充运行时门禁：

- 基准心跳间隔为 1 秒。
- 独立 Supervisor 连续 5 秒收不到子进程心跳，且不处于预定崩溃或重启窗口，判定失败。
- 基准中的静默工具与流式停滞采用缩短的测试超时，超时后 1 秒内必须收到相应事件。
- 每次进程恢复上限 15 秒。
- 单个 80 轮离线基准整体上限 300 秒。
- RSS 每 250 ms 采样，分别报告 Core、Kernel 和子进程资源，不允许通过频繁重启掩盖泄漏。

#### CI 矩阵

| Profile | 轮数 | 执行要求 |
|---|---:|---|
| smoke | 12 | 每次相关提交 |
| baseline | 80 | 无故障、无进程重启的资源对照 |
| chaos | 80 × 3 seeds | 每次 Wave 验收 |
| endurance | 100 | 发布前 |
| native | 80 | 真实 Rust Domain 5 工具日志 |
| protocol | 60 × 3 种协议 | 模型适配器验收 |

退出码约定：

```text
0  全部门禁通过
1  功能或稳定性门禁失败
2  测试环境缺失或基准配置错误
3  Supervisor 超时或进程异常退出
```

缺少原生后端时，Native Profile 必须明确报告未通过执行条件，禁止用内存后端替代后标绿。

---

## DS9 · Developer Mode UI Integration

### 9.1 信息架构

保留现有七个主导航领域。

建议在 Settings 中增加「开发者模式」，在其内部设置 Coding 和统一账号入口。Developer Workbench 作为上下文工作台，通过设置、对话和团队页面进入。

```text
设置 Settings
├── 模型与运行参数
├── 宿主与工作区
├── 外观与主题
├── 通知
├── 开发者模式
│   ├── Account
│   └── Coding
│       ├── Hooks
│       ├── Connections
│       ├── Code Review Agent
│       ├── Git
│       ├── Worktrees
│       └── Package Publisher
└── 更新与协作
```

### 9.2 Coding 页面

```text
┌───────────────────────────────────────────────────────────────┐
│ Coding                         项目配置     开发者工作台  →  │
├──────────────────┬────────────────────────────────────────────┤
│                  │ Code Review Agent                          │
│ Hooks            │                                            │
│ Connections      │ 自动代码审查                        [开启] │
│ ● Code Review    │                                            │
│ Git              │ 审查模型          [独立模型配置       ▾]   │
│ Worktrees        │ 审查预设          [Engineering Reviewer]   │
│ Package Publisher│                                            │
│                  │ 自动触发                                   │
│                  │ ☑ PR 创建或更新                            │
│                  │ ☑ Git 提交前                               │
│                  │ ☑ Wave 完成后                              │
│                  │                                            │
│                  │ 阻断级别          [P0] [P1]                │
│                  │ 最大修复轮数      [5]                      │
│                  │                                            │
│                  │ 最近审查    0 P0 · 0 P1 · 2 P2            │
│                  │                         [查看报告] [保存]  │
└──────────────────┴────────────────────────────────────────────┘
```

设计延用现有主题变量、组件和原生控件，采用简洁的左侧分类、右侧表单布局。

| 页面 | 主要功能 |
|---|---|
| Hooks | 生命周期、启用开关、可信状态、执行超时、测试运行、最近记录 |
| Connections | MCP、模型连接、GitHub CLI、外部 Harness 及权限状态 |
| Code Review Agent | 模型、Preset、触发器、修复轮次、审查标准和历史 |
| Git | 仓库、分支、暂存状态、diff、提交模板及检查策略 |
| Worktrees | 任务归属、工作区、分支、基线、磁盘占用、锁和清理 |
| Package Publisher | 产物选择、文件清单、隐私检查、声明、提交和历史 |

Connections 复用现有连接管理能力，避免重复保存连接配置。

### 9.3 Developer Workbench

```text
┌─────────────────────────────────────────────────────────────────┐
│ Wave 6 · Engineering Run           Running       Pause   Stop   │
├──────────────────┬────────────────────────────┬─────────────────┤
│ TASKS            │ WORKSPACE                  │ REVIEW          │
│                  │                            │                 │
│ ✓ 需求分析       │ 分支 / 文件 / Diff         │ P0    0         │
│ ✓ 接口定义       │                            │ P1    1         │
│ ◉ 实现服务       │ + 新增                     │ P2    3         │
│ ○ 并行测试       │ - 删除                     │                 │
│ ○ 独立审查       │                            │ 第 2 / 5 轮     │
│ ○ 整合           │                            │ [查看发现]      │
├──────────────────┴────────────────────────────┴─────────────────┤
│ Agents    3/4   │ Context 62% │ Checkpoint #24 │ Locks 3       │
│ Events    Tools    Tests    Reviews    Checkpoints    Git       │
└─────────────────────────────────────────────────────────────────┘
```

进度清单需要稳定的数据结构。

```ts
interface RunStep {
  stepId: string
  title: string
  ownerAgentId: string
  dependsOn: string[]
  status:
    | 'pending'
    | 'running'
    | 'waiting_lock'
    | 'verifying'
    | 'blocked'
    | 'done'
    | 'failed'
  evidenceRefs: string[]
  updatedSeq: number
}
```

现有 `steps_update`、Todo 和 FocusState 均由同一任务状态投影生成。工作台重新打开后，通过 snapshot 和 `afterSeq` 补齐事件。

当前 Web 的 `/api/turn` 在客户端断连时会中止活跃回合。新增持久工程任务应具有独立运行生命周期，关闭工作台只取消订阅。普通对话继续保留现有断连行为。

### 9.4 统一开发者账号

仓库已有 `docs/v4/dev-account-spec.md` 草案，包含设备码登录、开发者身份、提交接口和服务端创建 PR 的设计。此次审计尚未发现完整可用的 `/api/dev-account/*` 实现。

建议直接承接该草案。

```text
统一开发者账号
        │
   Core Account Service
        ├── Native Settings
        ├── Web Settings
        ├── Developer Workbench
        └── Package Publisher
```

权限分层建议：

| 状态 | 本地 Coding | 本地 Worktree / Review | 远端发布 |
|---|---|---|---|
| 未登录 | 本地可用 | 按本地权限 | 禁用 |
| 已登录、无开发者资格 | 本地可用 | 按本地权限 | 展示资格状态 |
| 已激活 Developer | 可用 | 按本地权限 | 可提交 |
| Maintainer | 可用 | 按本地权限 | 按服务端授权扩展 |

账号身份、GitHub 连接和本地文件权限分别管理。远端身份不能扩大本地写权限。

令牌通过现有 DPAPI SecretStore 或 Core 凭据代理管理，WebUI 不保存明文令牌。

#### Package Publisher 流程

```text
选择产物
  → 生成相对路径 Manifest + SHA256
  → 本地隐私扫描
  → 审查结果及文件预览
  → 用户明确提交
  → 服务端创建 submission
  → 上传
  → 服务端扫描与 finalize
  → GitHub App 创建 PR
  → 工作台展示审核状态
```

沿用账号草案的单包 20 MB 上限。客户端不持有服务端仓库写入密钥。

### 9.5 UI 文件计划

| 文件 | 操作 |
|---|---|
| `src/web/settings.html` | 新增开发者模式与 Coding 入口 |
| `src/web/shared/coding-settings.js` | 新增 Coding 表单和能力状态 |
| `src/web/shared/dev-account.js` | 新增统一账号视图 |
| `src/web/developer.html` | 新增 Developer Workbench |
| `src/web/shared/developer-workbench.js` | 新增任务、diff、审查、进度和事件视图 |
| `src/web/shared/coding.css` | 新增响应式布局，复用主题变量 |
| `src/web/shared/shell.js` | 设置域下的工作台导航映射 |
| `src/web/shell.html` | 工程任务入口、进度和恢复提示 |
| `src/web/plugins.html` | 复用现有 Harness 与 MCP 连接管理 |
| `src/web/server.mjs` | 页面注册、鉴权、任务生命周期和 SSE |
| `src/web/tool-outputs-http.mjs` | 稳定调用身份查询 |
| `native/agent-soul-desktop/src/settings_panel.rs` | 增加 Coding 设置子页 |
| `native/agent-soul-desktop/src/coding_panel.rs` | 新增工程设置组件 |
| `native/agent-soul-desktop/src/developer_workbench.rs` | 新增工程工作台 |
| `native/agent-soul-desktop/src/api.rs`、`models.rs` | HTTP 客户端和结构化事件模型 |
| `native/agent-soul-desktop/src/main.rs` | 注册组件与导航 |
| `native/agent-soul-desktop/src/workspace/mod.rs` | 工程任务进度、重连和恢复 |

### 9.6 HTTP API

| 方法 | 路径 | 用途 |
|---|---|---|
| GET / PUT | `/api/harness/coding/config` | 查询及修改工程配置 |
| POST | `/api/harness/runs` | 创建工程任务 |
| GET | `/api/harness/runs/:id` | 获取当前快照 |
| GET | `/api/harness/runs/:id/events` | SSE 事件重放 |
| POST | `/api/harness/runs/:id/resume` | 检查点恢复 |
| POST | `/api/harness/runs/:id/pause` | 暂停 |
| POST | `/api/harness/runs/:id/abort` | 级联取消 |
| GET / POST | `/api/harness/worktrees` | 清单及创建 |
| POST | `/api/harness/worktrees/:id/integrate` | 整合 |
| POST | `/api/harness/worktrees/:id/cleanup` | 安全回收 |
| POST | `/api/harness/reviews` | 启动审查 |
| GET | `/api/harness/reviews/:id` | 审查报告 |
| POST | `/api/harness/hooks/test` | 受控测试 |
| GET | `/api/dev-account/me` | 统一身份 |
| POST | `/api/dev-account/device/start` | 设备码登录 |
| POST | `/api/dev-account/device/poll` | 查询登录结果 |
| POST | `/api/dev-account/logout` | 退出 |
| POST | `/api/dev-account/submissions/preflight` | 发布预检 |
| GET / POST | `/api/dev-account/submissions` | 提交与历史 |

写接口统一进入现有鉴权及 `write-manifest`。客户端传入受控 ID，服务端解析真实工作区。修改操作携带 `expectedRevision` 或幂等键。

---

## DS10 · 测试文件及实施顺序

### 必须新增的回归测试

```text
test/v4-w6-tool-execution-contract.test.mjs
test/v4-w6-tool-pointer-identity.test.mjs
test/v4-w6-checkpoint-recovery.test.mjs
test/v4-w6-worktree-lifecycle.test.mjs
test/v4-w6-file-ownership.test.mjs
test/v4-w6-review-loop.test.mjs
test/v4-w6-project-hooks.test.mjs
test/v4-w6-ptc-fallback.test.mjs
test/v4-w6-watchdog.test.mjs
test/v4-w6-llm-retry-stream.test.mjs
test/v4-w6-long-horizon.test.mjs
test/v4-w6-coding-http.test.mjs
test/v4-w6-developer-account.test.mjs
test/v4-w6-package-publisher.test.mjs
```

保留并持续运行已有的工具协议、PTC、Harness、换气、Committee、Swarm、隐私及只读门禁测试。

### 开发批次

| 批次 | 交付内容 | 完工门禁 |
|---|---|---|
| W6.0 | 基准框架、失败样例、现状基线 | 能稳定复现本次发现的问题 |
| W6.1 | 执行身份、结果归一化、稳定指针、Watchdog | ID 回查 100%，重复失败实际执行 ≤ 2 |
| W6.2 | TaskRun、事务日志、结构化清单、恢复 | 所有指定崩溃窗口恢复成功 |
| W6.3 | Git、Worktree、文件所有权、Agent 委派 | 零越权写入、零意外主工作区变更 |
| W6.4 | Hooks、Review Agent、自动修复及复审 | 0 P0 / 0 P1 审查闭环 |
| W6.5 | Coding、Developer Workbench、统一账号适配 | Web / Native 状态一致，权限隔离 |
| W6.6 | 80 轮多种子混沌测试、100 轮耐久测试 | 全量硬门禁通过 |

每个开发批次执行独立审查。发现 P0/P1 后先修复再复审，审查和验证绑定同一 Git 快照。

---

## 最终建议

Wave 6 的最高优先级依次为：

1. **保证执行结果可信。** 修复调用身份冲突、失败误报成功、超时后迟到执行。
2. **保证工程任务可恢复。** 建立持久执行日志和可验证的副作用恢复协议。
3. **保证并行开发可隔离。** 将 Worktree、文件所有权及现有 Committee DAG 接成完整执行链。
4. **保证交付质量可验证。** 建立绑定变更快照的自动审查、修复和复审闭环。
5. **保证长程运行可量化。** 用可复现的 80–100 轮故障基准决定是否达到发布标准。

本次审计最重要的发现是，**64 轮任务全部完成、128 次模型请求消息配对全部正确，仍然可以同时发生 126 条历史工具结果回查错误。** 因此，Wave 6 必须把结果正确性、可恢复性和资源稳定性分别设置为独立门禁。

以上数值包含已注明的实测结果和建议的未来验收标准。完整混沌基准、真实 Git 生命周期、原生日志重启恢复及开发者账号联调尚待实现验证。本次严格遵守只读要求，未创建或修改任何文件。