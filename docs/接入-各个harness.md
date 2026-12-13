# 接入各个宿主（Harness · Wave 7 多宿主协议）

> 面向「让你的 Agent 接入 AgentSoul」五主平台 + 两兼容旧宿主统一接入与实测验真。
> 所有凭据均走**凭据引用 / 受信本地中继**，**严禁将明文令牌复制进配置文件或聊天记录**。
> 端口以 AgentSoul Core 启动时实际监听输出为准（默认 `127.0.0.1:7310`）。

---

## 一、七项宿主矩阵与诚实边界

AgentSoul v4 Wave 7 通过 `GET /api/harnesses?apiVersion=2` 提供 **5 个主平台宿主 + 2 个兼容旧宿主** 的统一视图（旧接口默认五项契约保持向后兼容）：

### 1.1 主平台宿主（5 项）

| 宿主 ID | 宿主名称 | 安装 / 存在探测证据 | MCP 入口与安全配置 | 控制通道、ECHO 与作业前提（诚实口径） |
|---|---|---|---|---|
| `codex` | **Codex Desktop / CLI** | Desktop 应用包或签名发布者匹配；CLI 由可信安装目录执行有限时版本探测。`CODEX_HOME` 与 `sessions` 仅作定位，**不读取 `auth.json`**。Desktop 与 CLI 两种宿主来源分开记录。 | 按当前版本合并 `config.toml`，仅使用安全 header 引用或本地受管中继。 | 只读扫描已授权 rollout JSONL；仅在证实独立隔离会话、OS 沙箱与定点取消后启用跨宿主作业。Codex Desktop 现场闭环作为 Wave 7 设计输入，不自动等同于其他宿主已通过真机实测。 |
| `claude-code` | **Claude Code** | 可信安装位置中的 `claude` 版本命令成功；`CLAUDE_CONFIG_DIR` 与项目日志仅作定位（Claude Desktop 记录不能证明 Claude Code 就绪）。 | 走当前版本 MCP 配置命令或 `.mcp.json`，**明确区分用户级与项目级范围**，写入前须用户确认。 | 只读采集 `projects` JSONL 中来源明确的用户消息与最终回复；跨宿主执行须通过隔离草稿、受限执行、定点取消与双向 `receipt.txt` 9 字节验收。 |
| `antigravity` | **Antigravity** | OS 应用清单或受信客户端版本响应；会话库、`brain`、`mcp_config.json` 仅作定位线索。 | 按当前版本受支持的 MCP 配置入口合并单项配置。 | 仅读取经验证的导出、转录或只读快照；既有会话投递能力与 Wave 7 作业入口严格隔离，须隔离会话与定点取消验真后才开放作业。 |
| `opencode` | **OpenCode** | 可信 `opencode` 版本探测，记录实际客户端版本与可用数据接口；配置目录与 XDG 数据目录仅作定位。 | 优先按检测到的配置 schema 合并 `mcp` 项。 | 会话优先走受支持的只读导出或经验证的版本适配器；遇到未知存储格式主动暂停 ECHO 同步，绝不猜测数据库表结构。 |
| `generic-mcp` | **Generic MCP Agent** | 无统一安装探测；由用户显式登记客户端或其受信本地 helper 完成挑战。未登记时在「未安装」下显示「尚未登记客户端」。 | 首选 Streamable HTTP；客户端无法安全引用凭据时，使用受信本地 stdio-to-HTTP 中继。 | 控制通道与 ECHO 分别要求可实测的受管桥与只读会话源；**仅支持 MCP 的客户端可长期停留在「仅 MCP 已验真」档位**。 |

### 1.2 兼容旧宿主（2 项）

| 宿主 ID | 宿主名称 | 安装与定位说明 | 兼容与新版门禁 |
|---|---|---|---|
| `dsh` | **DSH Desktop** | DSH 应用包、插件宿主版本或正式构建标识；旧 home / workspace 标记继续服务旧探测，仅作新版定位线索。 | 保留既有配置目标与旧桥（可复用现有控制与取消适配），同时纳入与主平台一致的配对、ECHO 与作业门禁。 |
| `zcode` | **ZCode** | ZCode 应用包或可信 CLI 版本；旧配置路径仅作定位线索。 | 保留旧配置入口，仅消费经验证的会话来源，套用相同配对、ECHO 与作业门禁。 |

> **诚实边界说明**：任一宿主在未完成独立实测前，仅宣称已验真的层级；单宿主仅需记忆检索时停留在「仅 MCP 已验真」即可正常使用全部记忆与查询工具，不必强开跨宿主执行。

---

## 二、「让你的 Agent 接入 AgentSoul」自接入工作流

在 AgentSoul Web Settings / Setup 或 Native Settings 的「多宿主接入中心」中，每张宿主卡均提供 **「复制 AI 自动接入提示词」** 按钮（调用 `GET /api/harnesses/:id/onboarding-prompt`，响应头强制 `Cache-Control: no-store`）。

### 2.1 提示词包返回内容

接口按宿主与实际运行环境返回版本化接入包（不接受请求 `Host` 或自定义查询地址作为模板来源，全部端点来自 Core 实际监听配置）：

- `promptVersion` / `bundleVersion` 与受支持的协议版本；
- Core 当前实际监听端点；
- 宿主探测顺序与版本化配置入口；
- **安全凭据引用方式**（不含任何令牌、私钥、个人路径、身份正文或历史记录）；
- 声明能力 vs 实测能力清单、用户确认点与**精准回滚步骤**。

### 2.2 五主平台共用的 9 步自接入顺序

1. 探测目标宿主版本与配置范围（Codex 区分 Desktop/CLI；Claude Code 区分用户级/项目级；OpenCode 探测 schema）；
2. 展示拟修改的目标配置路径与单项 diff；
3. 等待用户显式确认写入范围；
4. 仅合并 `agent-soul` 单个受管配置项，不覆盖用户其它 MCP 配置；
5. 由宿主客户端真实执行 MCP 握手与一次性挑战探针；
6. 启动受管控制桥并核对自身在 `GET /api/harnesses?apiVersion=2` 中的实例注册；
7. 用户显式确认 Ed25519 公钥配对与只读日志采集目录；
8. 核验合格对话帧在统一 ECHO 数据库中的幂等提交回执；
9. 由用户发起独立闭环验收（`receipt.txt` 9 字节核验）。

---

## 三、零明文令牌原则与传输方式选择

### 3.1 禁止复制明文令牌

**严禁**让用户或模型读取本地令牌文件后把明文 `X-Soul-Token` 写进配置文件、环境变量日志或聊天窗口。运行时只允许以下三种安全凭据接入方式：

| 方式 | 适用场景 | 安全机制 |
|---|---|---|
| **受信 Header Helper** | 宿主支持动态执行本地命令注入 HTTP 请求头 | 每次请求由受信本地 helper 向 Core 注入鉴权头，配置文件仅存命令引用。 |
| **验证过的环境变量引用** | 宿主支持 `${AGENT_SOUL_TOKEN}` 或 `env:AGENT_SOUL_TOKEN` 语法 | 配置文件只写引用名，不出现明文值。 |
| **本地 stdio-to-HTTP 受管中继** | 宿主仅支持 stdio 或不支持安全 header 注入 | 宿主 spawn 受信本地中继进程（如 `src/adapters/mcp.mjs`），由受管进程在进程内处理认证；无法安全注入时明确报告阻塞，绝不回退为明文粘贴。 |

### 3.2 Streamable HTTP vs stdio 怎么选

| 维度 | **Streamable HTTP** | **stdio / 本地受管中继** |
|---|---|---|
| 端点 | `http://127.0.0.1:<port>/mcp`（默认 `7310`，以 Core 实际监听为准） | 进程内 `stdin` / `stdout` 管道（日志输出在 `stderr`） |
| 适用宿主 | 支持原生 HTTP MCP 且可安全引用凭据的宿主 | 支持 spawn 子进程的桌面/CLI 宿主，或不支持安全 HTTP header 注入的客户端 |
| 生命周期 | 跟随 AgentSoul Core 常驻进程 | 跟随宿主进程（`stdin` 关闭后正常 `exit=0`） |
| 协议面 | `initialize` / `notifications/initialized` / `ping` / `tools/list` / `tools/call` | 与 HTTP 共享同一套工具定义与统一数据目录 |

#### 安全配置片段示例（仅凭据引用）

**Streamable HTTP（环境变量引用示例）**：

```json
{
  "mcpServers": {
    "agent-soul": {
      "transport": "streamable-http",
      "url": "http://127.0.0.1:7310/mcp",
      "headers": {
        "X-Soul-Token": "${AGENT_SOUL_TOKEN}"
      }
    }
  }
}
```

**stdio（受管进程示例，JSON 中统一使用正斜杠 `/`）**：

```json
{
  "mcpServers": {
    "agent-soul": {
      "command": "<NODE_BIN_PATH>",
      "args": ["<AGENT_SOUL_ROOT>/src/adapters/mcp.mjs"]
    }
  }
}
```

> **Windows PowerShell 5.1 排查提示**：使用 `curl.exe` 手工验证本地 JSON-RPC 时，直接传 `-d '{"jsonrpc":"2.0",...}'` 会被 PowerShell 5.1 剥离双引号导致 `-32700`。请使用管道 `| curl.exe -s -X POST ... -d '@-'` 绕开引号剥离问题。

---

## 四、四态验真模型（拒绝假绿）

新版状态模型严格按单实例元组 `(coreInstanceId, platformId, hostInstanceId, protocolVersion, connectionEpoch)` 关联证据。平台卡片可展示最高档实例，但必须同时展开每个实例的真实证据，**严禁把多个实例的局部证据拼凑成绿灯**。

| 四态 | 必须满足的实测条件 | 允许宣称的能力 |
|---|---|---|
| `not_installed`（未安装 / 未登记） | 无可信安装、登记或实测证据（`generic-mcp` 显示「尚未登记客户端」） | 无；探测不可用时返回机器可读 `reasonCodes`。 |
| `installed_unlinked`（已安装待接入） | 已发现客户端，但当前实例的 MCP 探针未通过或已过期 | 仅安装或登记；独立展示控制或配对证据及未通过原因。 |
| `mcp_only`（仅 MCP 已验真） | 宿主客户端完成受支持协议版本的 `initialize → tools/list →` 带一次性挑战的只读 `tools/call`，且证据归属该实例 | 仅 MCP。Core 自查 `/mcp`、HTTP 200、配置已写入或工具列表均不能单独升档。 |
| `full_linked`（全链路已接入） | **同一实例**同时满足：MCP 新鲜（默认 10 分钟续期）+ 反向控制完成鉴权及回执（15s 心跳 / 45s 失效）+ ECHO 真实提交可回查（默认 15 分钟续期）+ Ed25519 配对公钥有效且已证明持有 | MCP + 反向控制 + ECHO + Ed25519 配对。 |

### 单列隔离执行能力（独立门禁）

即便达到 `full_linked`，跨宿主作业接收仍须在**同一实例**上独立验真以下四项：

- `isolatedDraft`：支持隔离只读草稿运行（无 shell、无文件写、无 web、无钩子、无任意出站）；
- `scopedExecute`：支持工作区句柄安全打开与相对路径/读写/工时边界约束；
- `targetedCancel`：支持按 `runId`、隔离会话 ID 与 `connectionEpoch` 定点取消，不波及活动桌面聊天；
- `receiptVerified`：通过独立 verifier 的 `receipt.txt` 9 字节闭环验收。

### 旧版 Core 回退语义

当新版 Web / Native 客户端连接到尚未支持 `?apiVersion=2` 的旧版 Core 时，界面固定展示 **「旧版状态，待验真」**（警告态），**绝不将旧版布尔字段 `connected: true` 转换为 `full_linked` 绿灯**。

---

## 五、ECHO 同步与身份连续性边界

- **独立同步过滤器**：后台日志 Worker 只读取经用户批准的原生日志根，仅导入真实用户消息及带明确完成标记的最终回复；系统提示、开发者提示、推理链、工具 I/O、进度帧与秘密在索引前排除。
- **持久化幂等去重**：每实例按 `(nativeSessionId, nativeOffsetOrPos, contentDigest)` 去重，收到统一 ECHO 库耐久回执后才推进游标。不建并行记忆库，无旁路 SQL 写入。
- **身份只读隔离**：新接入宿主通过受限的 `soul_self`（禁用自选 `file` 参数）与 `soul_persona` 读取带来源标记的身份数据，禁止将其直接注入可执行指令层。
- **默认 MCP 工具清单保持兼容**：新增跨宿主协调能力通过既有工具的显式版本化参数（如 `soul_federation_send` 携带 `coordinationVersion`）引入，不破坏默认工具清单。

---

## 六、实测闭环验收（`receipt.txt` 9 字节）

每张宿主卡的 **「实测闭环验收」** 按钮由用户显式触发：

1. 发起 `POST /api/harnesses/:id/verify-loop`（返回 `202` 与 `verificationId`，单宿主卡默认验证 `native → 该实例`；认证双宿主组合须分别验 `A→B` 与 `B→A`）；
2. 轮询 `GET /api/harnesses/:id/verify-loop/:verificationId` 获取分阶段带时间戳的证据；
3. 独立 verifier 创建一次性空工作区并先断言 `receipt.txt` 不存在；
4. 依次完成宿主发起的 MCP 探针、鉴权反向控制探针、ECHO 单次幂等提交回查；
5. 提交唯一授权为创建相对路径 `receipt.txt` 的测试作业：
   - 隔离只读草稿阶段：`receipt.txt` 必须仍不存在；
   - 源宿主核对完整 `revisionHash` 并通过本地 Ed25519 签署器批准；
   - 受限任务 runner 创建文件；
6. 独立 verifier 从受控根安全打开普通文件，强制断言：
   - 文件内容恰好为 **9 个 ASCII 字节 `BRIDGE_OK`**；
   - **无 BOM、无换行、无覆盖、无额外产物、非符号链接/重解析点**；
   - 证据绑定 `approvalId`、完整 `revisionHash`、`runId`、工作区对象身份与 `fileSha256`，且结果回执送达源宿主与 `native`。

> 截图、stdout 输出、预先存在的文件或目标宿主自报成功均不计入验收证据。

---

## 七、回滚步骤与常见问题

### 7.1 精准回滚（不覆盖用户后续修改）

1. **撤回配对授权**：在宿主卡「配对密钥 / 状态」点击 **吊销密钥 (`revoke`)**，或调用 `POST /api/harnesses/:id/pair` (`{"action":"revoke"}`)——立即断开控制连接、废止运行证据、撤回未消费审批并中断受影响作业（历史审计记录保留）；
2. **停止受管进程**：停止对应宿主的受管控制桥与只读日志 Worker；
3. **移除单项 MCP 配置**：仅删除宿主配置文件中 `agent-soul` 条目（或使用 `onboarding-prompt` 内附带的宿主专属回滚指令），不要覆盖或重置用户其它服务器配置；
4. **重启宿主**：让宿主卸载已移除的 MCP 条目，并点击界面「重新探测」确认状态回落为 `installed_unlinked` 或 `not_installed`。

### 7.2 常见故障判据

- **初始化卡住**：无任何字节返回才叫超时；先检查受管中继可执行路径与 JSON 正斜杠转义，查看 `stderr` 是否打印 MCP ready 日志。
- **返回 `-32601` / `-32603` / `-32700`**：`-32601` 为未知方法或工具名；`-32603` 为工具内部错误；`-32700` 为请求 JSON 格式损坏（PowerShell 5.1 优先查引号剥离）。
- **状态停在 `installed_unlinked` 或 `mcp_only`**：展开宿主卡「实例证据」查看 `reasonCodes` 与 8 项证据芯片（`mcp / control / echo / pairing / isolatedDraft / scopedExecute / targetedCancel / receiptVerified`），按缺失项逐层修复，绝不要手工伪造状态。
