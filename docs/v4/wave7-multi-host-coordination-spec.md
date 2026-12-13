# AgentSoul v4.0 Wave 7 架构审计与设计规范

**审计基线为 `v4-dev`，HEAD `f1ecf676`。** 本轮只读检查了仓库及施工中的 Wave 6 接口，未修改文件、启动服务或运行真机验收。Codex Desktop 的现场闭环采用题述结果作为设计输入。本轮未独立复验，也未把该结果计入其他宿主的支持状态。下文的协议版本、接口、时限和配额均为 Wave 7 提案。

## 1. 现状审计与风险

| 优先级 | 已核实的现状 | Wave 7 缺口 |
|---|---|---|
| P0 · 控制通道身份 | `/control` 升级检查 Host 和存在时的 Origin，随后直接 `attach`。`hello` 接收宿主自报的名称、能力和元数据，`state`、`push`、`invoke` 分支没有针对已认证宿主的统一前置门禁。服务端回 pong，没有以应用层心跳淘汰注册。`src/web/server.mjs:4885–4900`、`src/control/hub.mjs:114–208`、`src/control/ws.mjs:60–101` | Host/Origin 校验防护与宿主鉴权分别成立。还缺每实例密钥证明、版本协商、首帧限时、租约失效，以及严格的帧和连接配额。现有客户端的握手校验、ping 和重连可复用，见 `src/control/ws-client.mjs:213–230`、`:380–450`。 |
| P0 · 联邦来源与审批 | HTTP 写请求经 Core 外层鉴权，联邦处理器本身允许由外层承担鉴权。MCP `send` 传入调用者提供的 `fromPeer`。Mesh 的内核戳覆盖的是适配器声明，适配器还可依据该 `fromPeer` 的连接或注册记录推断。`src/core-entry.mjs:1783–1816`、`:1887–1894`、`src/web/auth.mjs:182`、`src/federation/http.mjs:73–87`、`:114–134`、`src/federation/mcp-tools.mjs:233–252`、`src/federation/mesh.mjs:201–238`、`:933–970` | 共享令牌、注册记录、`stampedBy: 'kernel'` 和无冒充告警均不足以证明某个宿主实例同意执行。现有四个联邦模块未发现宿主 Ed25519 验签、签名审批状态机或一次性许可账本。旧 `ack` 和 `reply` 继续表示签收和回复。 |
| P0 · 旧投递有真实副作用 | Mesh 对部分 `task`、`reply`、`urgent` 会自动投递会话，显式工作区、会话或 `deliverToSession` 也可能走直投。Session Router 会对 DSH、Antigravity 自愈投递，原生分支能追加用户帧，其他宿主走 WS 或信箱。`src/federation/mesh.mjs:1116–1200`、`src/federation/http.mjs:221–237`、`src/federation/session-router.mjs:495`、`:778`、`:1046–1120`、`:1342–1504` | Wave 7 作业、草稿和决定必须在进入这些分支之前分流。旧工作区路由也没有提供审批所需的工作区身份、目录句柄和写入范围约束。已有 `unconfirmed` 防止部分不确定投递被盲目重试，可沿用其交付语义。 |
| P1 · 状态可能假绿 | 现有探测以路径存在判安装，Codex 的 `auth.json`、配置或日志残留均可触发。总览按宿主名称及前缀匹配连接，再用第一条连接的声明覆盖静态能力。`src/adapters/harnesses.mjs:95–211`、`:1044–1129` | 当前 `connected` 只能描述旧控制连接匹配。缺宿主发起的 MCP 实测、双向控制探针、配对和 ECHO 提交证据，也缺同一实例上的证据关联。当前 HTTP MCP handler 的 `initialize` 会回显请求版本，不能据此认定协议版本受到支持。`src/adapters/mcp-http.mjs:22–90`。 |
| P1 · ECHO 和身份连续性 | 当前日志解析是浏览和迁移用的解析器，可保留系统帧、工具回执与 reasoning 摘要。`soul_index` 直接按调用方提供的会话 ID 追加，入口没有原生日志位置去重。`echo-v4-sync` 已能向统一数据库增量导入，但其角色映射范围更广，后台默认前缀为 `agy-`、`ab-`。`src/adapters/harnesses.mjs:301–325`、`:374–399`、`:444–498`、`src/adapters/mcp-tools.mjs:1809–1830`、`tools/echo-v4-sync.mjs:26–32`、`:74–108`、`src/organs/echo-live.mjs:162–173`、`:537–569`。`soul_self` 是自检，当前接受 `file` 参数。`soul_persona` 返回渲染文本，见 `src/adapters/mcp-tools.mjs:1799–1806`、`:2240–2250` | 需要独立同步过滤器、持久化幂等、按实例核验数据库回执，以及限制身份读取的用途和输出。直接复用浏览帧会把超出同步范围的内容送入 ECHO。 |
| P1 · 自接入与双端 | Web Settings 消费旧总览并复制 MCP 片段，Web Setup 另有复制配置和 CLI 入口。Native Settings 有三态卡和复制入口，模型和客户端仍读旧总览。旧文档以手工接入为主，控制协议文档仍将 Codex 和 Claude Code 列为待做。`src/web/settings.html:694–705`、`:1017–1074`、`src/web/setup.html:1693–1748`、`native/agent-soul-desktop/src/settings_panel.rs:5500–5645`、`:6823–6884`、`:6976`、`native/agent-soul-desktop/src/models.rs:313–327`、`native/agent-soul-desktop/src/api.rs:742–747`、`docs/接入-各个harness.md:293`、`docs/新用户接入.md:97–98`、`docs/控制通道协议.md:226–227` | 缺按宿主和版本生成的安全接入包、配对与验收入口，以及以作业为单位的审批队列。旧配置片段仍有读令牌文件后填写的占位指引，见 `src/adapters/harnesses.mjs:892–907`、`:997–1021`。新 UI 和文档应改走凭据引用。 |

## 2. 七项注册表与四态验真

**保留默认五项契约，显式启用新版。** `HARNESS_IDS`、默认 `listHarnesses()`、旧总览的字段、顺序、计数、别名及 `connected` 语义保持原样。现有测试固定列表和 `total=5`，见 `test/multi-harness.test.mjs:42–43`、`:100–108`。在同一注册表增加 `primary` 和 `legacy` 投影视图。`GET /api/harnesses?apiVersion=2` 返回五个主入口与两个兼容入口，建议字段为 `platformId`、`instances[]`、`linkState`、`evidence[]`、`verifiedCapabilities`、`requirements`、`reasonCodes`。旧 Native 客户端无需升级。新客户端遇到旧 Core 时显示「旧版状态，待验真」，不将旧布尔值转换为全链路绿。新 MCP 调用通过显式版本能力协商或既有工具的版本化参数引入，保留默认工具清单。

| 宿主 | 新版安装或存在证据 | MCP 入口与后续核验 |
|---|---|---|
| `codex` Desktop / CLI | Desktop 应用包或签名发布者匹配，CLI 由可信安装目录中的 `codex` 执行有超时的版本探测。`CODEX_HOME` 及 `sessions` 仅用于定位；不读 `auth.json`。两种宿主来源分开记录。 | 按版本合并 `config.toml`，验证安全头部引用或本地中继。只读扫描已授权的 rollout JSONL；只在证实独立会话、沙箱和定点取消后启用作业。 |
| `claude-code` | 可信安装位置中的 `claude` 版本成功，`CLAUDE_CONFIG_DIR` 及项目日志仅为定位。Claude Desktop 记录不能证明 Claude Code 就绪。 | 走当前版本的 MCP 配置命令或 `.mcp.json`，明确用户级与项目级。工作区配置仅写经用户选择的范围。只读采集 `projects` JSONL 中来源明确的用户与最终回复。 |
| `antigravity` | OS 应用清单或受信客户端版本响应。会话库、`brain`、`mcp_config.json` 作为定位线索。 | 按版本使用实际 MCP 配置入口。仅读经验证的导出、转录或只读快照。现有会话投递能力单独展示，隔离会话和取消能力通过后才开放作业。 |
| `opencode` | 可信 `opencode` 版本，记录实际客户端版本与可用的数据接口。配置目录、XDG 数据目录和项目配置仅为定位。 | 优先按当前版本 schema 合并 OpenCode 的 `mcp` 配置。会话优先用受支持的只读导出或经验证的版本适配器。未知存储格式暂停 ECHO，不猜测数据库表。 |
| `generic-mcp` | 用户显式登记客户端或其受信本地 helper 完成挑战。无统一安装探测，未登记时在「未安装」下解释为「尚未登记客户端」。 | 首选 Streamable HTTP。无法安全引用凭据时，用受信的本地 stdio 到 HTTP 中继。控制与 ECHO 分别需要可实测的桥和只读会话来源；仅支持 MCP 的客户端可长期保持「仅 MCP」。 |
| `dsh`、`zcode` | DSH 应用包、插件宿主版本或正式构建标识；ZCode 应用包或可信 CLI 版本。旧 home 和 workspace 标记继续服务旧探测，仅作新版定位线索。 | 保留配置目标与旧桥。DSH 可复用现有控制和取消适配。ZCode 仅消费已验证的会话来源。两者使用相同的配对、ECHO 和作业门禁。 |

探测按 OS 和版本使用允许列表。只对受信绝对可执行文件运行固定版本参数，进程限时，禁用 shell、安装脚本和网络。区分残留、权限不足和未发现，响应只公开证据类型和脱敏标识。安装缓存仅服务探测。运行证据以 `(coreInstanceId, platformId, hostInstanceId, protocolVersion, connectionEpoch)` 关联。平台卡可展示最高档实例，必须列出该实例及其他实例的真实状态，禁止把多个实例的证据拼成绿灯。

| 四态 | 满足条件 | 允许宣称的能力 |
|---|---|---|
| 未安装 | 没有可信的安装、登记或实测证据 | 无。检测不可用时附原因。 |
| 已安装待接入 | 已发现客户端，当前实例的 MCP 探针未通过或已失效 | 仅安装或登记。可展示独立控制或配对证据及失败原因。 |
| 仅 MCP | 客户端完成支持版本的 `initialize → tools/list →` 带一次性挑战的只读 `tools/call`，且证据能归属该实例 | MCP。其余各项独立展示。Core 自己访问 `/mcp`、HTTP 200、配置已写或 tools 清单均不能单独升档。 |
| 全链路已接入 | 同一实例 MCP 新鲜、反向控制完成鉴权及回执、ECHO 实际提交可回查、配对公钥有效且已证明持有 | 这四项为真。`isolatedDraft`、`scopedExecute`、`targetedCancel` 单列，每项经隔离实测才为真。任务接收要求三项均通过。`receipt.txt` 验收另列，并作为主平台发布时宣称可执行作业的门禁。 |

证据携带时间、版本及失败原因。建议控制每 15 秒心跳，45 秒失效。MCP 与 ECHO 证据分别设默认 10 分钟与 15 分钟有效期，由低频无害探针续期。ECHO 无新聊天时可用前次提交回查加 Worker 新鲜心跳续期，未产生过合格提交的实例仍待验真。断线、换钥、能力撤销或版本变化即时撤掉相关证据。客户端声明可协助选探针，其默认真值为 `unknown`。

**桥与 ECHO。** 按用户和宿主实例用受限 ACL 的命名管道或 Unix socket 单实例锁。多个会话共享一条控制连接，按会话与请求 ID 分发。监视父进程句柄或 PID 加启动时间，退出时取消子任务并释放锁。重连采用带抖动的指数退避，完成新握手后核对自身在新版 `/api/harnesses` 的实例注册。独立 Worker 只读取经批准的原生日志根，按文件身份、代次和偏移处理轮转、截断与不完整尾行。只准真实用户消息及有明确完成标记的最终回复，系统和开发者提示、推理、工具 I/O、进度、秘密和不可判定帧在索引前排除。

**幂等提交。** 每个实例以 `(nativeSessionId, nativeOffsetOrPos, contentDigest)` 去重。跨来源的原生记录别名须有确定的记录 ID 或位置映射，不按文本合并。Core 在 `soul_index` 的已认证导入分支绑定实例与 `<host>-<sessionId>`，同宿主 ID 有碰撞时以稳定映射分隔。帧追加与幂等标记须可恢复，例如把键写进同一权威帧，在崩溃后按索引重建已提交键。Worker 收到耐久回执后推进游标。投递沿 `soul_index → echo-v4-sync →` 同一 ECHO 库，复用现有写锁与提交回读。ECHO 证据指向精确帧和代次。向量化走现有低优先级单队列，优先 GPU，资源繁忙时限流延后，隔离控制通道延迟。无并行记忆库，无旁路 SQL 写入。身份仅按需读取受限的 `soul_self` 和 `soul_persona`，新接入禁用自选 `file`，将返回记为有来源的数据，禁止注入可执行指令层。

## 3. Core 原生配对与跨宿主协议

**身份和控制连接。** Core 为每个配对实例分配不透明 `hostInstanceId` 和 `keyId`，单独维护配对注册表。旧 `peers.json` 可导入显示信息；建立信任须重新证明持有并由本地用户确认。私钥在宿主侧生成，放 OS 凭据库或经验证的权限受限密钥存储。普通 MCP 客户端、模型进程和目标宿主无权取出源宿主私钥。过渡绑定使用短时、单次的本机挑战，绑定 Core 实例、平台、实例、用途、公钥指纹和随机数。确认操作在受信 UI，且证明持有后才提交。轮换由旧钥与新钥分别证明并由用户确认，丢失旧钥则重新配对。吊销立即断开连接、废止证据、撤回未消费批准并中断受影响作业。已发生的写入保留审计和恢复记录。

`/control` 保留旧桥入口，Wave 7 以显式子协议区分。升级检查 loopback、Host 和 Origin，短时挑战完成前拒绝 `state`、`invoke`、`push`，也不注册为已验证宿主。签名绑定 Core 实例、双方随机数、连接代次和协商版本。Core 身份通过受信本地通道或配对时固定的 Core 公钥确认。运行期约束帧大小、首帧时间和速率，校验 `exec/result` 的实例、连接代次、动作和请求 ID，应用心跳超时剔除。旧桥可继续服务既有功能，不能领取 Wave 7 作业。首版默认本机多宿主。跨机器启用前另行验证固定信任的加密传输、对端实例绑定和目标侧验收证据。

| API | 语义 |
|---|---|
| `POST /api/harnesses/:id/pair` | 严格区分 `begin`、`confirm`、`rotate`、`revoke`，拒绝未知操作。仅登记公钥和证明，返回 `keyId`、短指纹、状态与期限。 |
| `soul_federation_send` / `POST /api/federation/jobs` | MCP 用显式 `coordinationVersion` 表示新版意图；仅接受单播 `task` 或 `handoff`，要求 `payload.execution = { workspace, operations, scope }`。来源由已认证宿主上下文绑定。任何含新版执行意图的无效请求须拒绝，禁止降级走旧直投。 |
| `GET /api/federation/jobs`、`GET /api/federation/jobs/:jobId` | 按实例授权查看队列、草稿和待签内容。`show` 返回脱敏的签署快照与完整摘要，审批对象只读。 |
| `POST /api/federation/jobs/:jobId/decision` | 收取已签 `approve` 或 `reject`。Core 校验并耐久应用，返回当前状态和审计 ID。浏览器共用凭据无签署权限。 |
| `POST /api/federation/jobs/:jobId/cancel`、`POST /api/federation/coordination/pause` | 显式定点取消与本机紧急暂停。读取仍可用。恢复不自动重放审批或执行旧作业。 |

新写路由要求本机来源、受信 UI 会话或相应宿主权限。浏览器写请求校验 Origin 和 CSRF，敏感读接口验证作业归属。所有新路由和 MCP 工具纳入 `auth.mjs` 与 `write-manifest.mjs`，另在业务入口检查只读和授权，避免只保护 HTTP 一条路径。错误区分身份失败 `401`、权限失败 `403`、版本或状态冲突 `409`、审批已过期 `410`、范围无效 `422` 与限流 `429`。返回机器可读原因码，不包含原始路径或密钥。

**签名与版本。** Core 先冻结 `job`、`plan`、`draft` 的规范化快照。采用 RFC 8785 规范 JSON 和 UTF-8，完整 `revisionHash = SHA256(JCS([job, plan, draft]))`，16 位小写十六进制 `ref` 仅供显示和查询。签名至少绑定现场协议的 `[protocolVersion, targetChannel, peer, ref, replyToMessageId, choice]`。Wave 7 版本在规范数组中同时绑定用途域、Core 实例、源和目标实例、`keyId`、`jobId`、完整 `revisionHash`、随机 `approvalId` 和 Core 签发的 `expiresAt`。明确 `peer` 为源实例、`targetChannel` 为目标任务频道。只接受对应版本的唯一序列化与 Ed25519 验签，禁止向现场兼容格式降级授权。收件方还校验可信信封 `stampedBy === 'kernel' && !spoofAttemptDetected`，这些字段由 Core 绑定并保留证据。源码里无关的适配器戳不能代替这道校验。

**审批与恢复。** `accepted → drafting` 只在目标在线、有授权工作区且支持隔离读时启动。草稿运行只读、无 shell、无文件写、无 web、无钩子和无任意出站，由 Core 受控返回结果。草稿送达 `native` 和源实例，源为 `native` 时去重。只有源实例确认收到对应审批快照，状态才转 `awaiting_origin`。缺范围进入 `needs_scope`，配对缺失进入 `unpaired_host`，送达不明进入 `return_unconfirmed`。纠正后重新生成快照或显式确认投递，不存在自动批准。源宿主的本地签署器核对 `show`，取得用户对该版本的明确 Approve 或 Reject。目标宿主仅能展示或提醒。源为 `native` 时，也由独立的受信 Native 签署器在用户操作后签名，Core 消息标记不代签。

签名自 Core 签发起最多 24 小时，且只消费一次。持久账本用原子比较并交换同时写入 `approvalId` 消费记录和 `execution_queued` 或 `rejected`，重启后仍拒绝重放。审批拒绝、过期、范围或修订变化均不启动执行。广播、聊天、心跳、回复及离线信箱条目始终作为消息。旧投递 API 保留通信用途，Wave 7 频道禁止绕过作业入口。离线期间未进入审批的任务可保留通知，重新上线后由源宿主明确重提。已批准未开始的作业仍需通过新鲜的在线证据和启动前复核；启动后回执丢失进入 `interrupted`，先对账副作用和产物，禁止盲目重跑。

**执行边界与 Wave 6。** `workspace` 使用 Core 登记的工作区 ID。`operations` 选受支持的动作枚举，`scope` 固定相对路径、读写上限和工时。目标本地策略只能进一步缩小授权。拒绝绝对路径、设备路径、父目录穿越、符号链接、junction、其他 reparse point 及可导致间接越界的硬链接。先检查 realpath、卷和工作区对象身份，执行时按工作区目录句柄安全打开逐段路径，写前再核对，覆盖检查与使用之间的竞争。禁止接触 Core 数据、凭据、宿主配置、私有目录及仓库元数据。无法保证安全打开和 OS 约束的宿主保持只读草稿能力。工作树提供隔离目录，仍需 OS 沙箱或受限文件 broker 强制访问边界。

每个作业关联一个 `TaskRun`，通过 Wave 7 适配器调用 `startRun`、预算、暂停和中止接口；等待审批时不启动可写执行器。`ReviewEngine` 独立评审产物快照并产出回执，校验快照哈希后才能按策略交付，审查通过不授予签署权限。见 `src/harness/task-run.mjs:254`、`:391`、`:501`、`:609`、`src/harness/review-engine.mjs:221`、`:266–292`、`:384`。默认每目标 1 个执行名额、每源每分钟 5 次新建、每目标 10 项等待、规范化请求 10 分钟去重。暂停通过受保护的 `drafts.paused` 持久化，调度前和写前均检查。执行态为 `execution_queued → executing → completed / blocked / interrupted`。取消只使用作业记录的 `runId`、隔离会话 ID 和连接代次，经 `huanqi/break-turn` 或专用 runner 定点取消。缺标识时中止该作业的受管进程，禁止退到正在使用的桌面聊天。既有 DSH 定点验证可参考 `plugins/dsh-agent-soul-bridge/probe.mjs:155–173`。

## 4. 自接入提示词与可复查验收

`src/adapters/onboarding-prompts.mjs` 采用共用流程加宿主版本适配。`GET /api/harnesses/:id/onboarding-prompt` 返回 `promptVersion`、`bundleVersion`、支持的协议、当前实际监听端点、宿主探测顺序、版本化配置入口、凭据引用方式、声明与实测能力、用户确认点、回滚方式和检查清单。地址来自 Core 实际监听配置，不接受请求 Host 或自定义查询地址作为模板来源。响应 `no-store`，无令牌、私钥、用户路径、身份文本或历史。文档可引用同一公共模板。运行时配置只用受信 header helper、验证过的环境变量引用或本地 stdio 中继，由受信进程注入 `X-Soul-Token`；无法安全注入时报告阻塞，不让用户或模型复制令牌值。

五套提示词沿用上表的宿主差异，并共享以下顺序：探测版本和配置范围 → 展示拟更改项 → 用户确认写入范围 → 合并单个 AgentSoul 配置项 → 用宿主客户端实测 MCP → 启动受管桥并核对注册 → 用户确认配对及日志采集 → 核验 ECHO 提交 → 发起独立验收。Codex 区分 Desktop 和 CLI 生命周期。Claude Code 明确用户级和项目级。Antigravity 优先探测当前版本的受支持配置与导出。OpenCode 按检测到的配置 schema 选择路径。Generic 缺少适配器时停在已验证项。失败清单标出未验证层和原因。回滚只撤回本次受管变更，不覆盖用户后续修改。

**验收协议。** `POST /api/harnesses/:id/verify-loop` 由用户显式发起，返回 `202` 和 `verificationId`。`GET /api/harnesses/:id/verify-loop/:verificationId` 查询分阶段、带时间戳的证据。每次为指定来源与目标实例创建一次性空工作区，由可信 verifier 先确认目标文件不存在。能力探针分别证明宿主发起的 MCP、经鉴权的反向结果以及合格会话帧在同一 ECHO 库中只提交一次。随后提交一个作业，其唯一授权为创建相对路径 `receipt.txt`。草稿阶段必须仍无文件。源宿主收到草稿并显式签署后，只允许任务 runner 创建该文件。独立 verifier 从受控根安全打开普通文件，确认文件恰好为 9 个 ASCII 字节 `BRIDGE_OK`，无 BOM、换行、覆盖或额外产物。证据绑定审批 ID、完整修订摘要、执行 ID、工作区对象身份和文件摘要，并确认结果送回源与 `native`。截图、stdout、预先存在的文件或目标自报成功均不计。对单宿主卡默认验证 `native → 该实例`。认证任意宿主配对时分别验 A→B 和 B→A。

| 负例或正例 | 强制断言 |
|---|---|
| 错宿主、接收方自签、共享令牌伪称来源、伪造内核戳 | 拒绝，草稿修订不变，无执行记录，无文件。 |
| 错版本、错目标频道、错 `replyToMessageId`、改草稿或范围 | 拒绝，无降级，无文件。 |
| 过期、撤销、暂停、目标掉线或回执不确定 | 无新执行。恢复后无自动重放。 |
| 有效拒签 | 一次性消费决定并置为 `rejected`，文件始终不存在。 |
| 审批重放、并行提交、重启后重放 | 最多一次领取。同一审批无第二个执行 ID，无文件覆盖。 |
| 有效签署且范围合法 | 一次启动，一份精确 9 字节文件，完整双向回执。BOM、换行、错误字节、额外产物或符号链接均判验收失败。 |

## 5. Web、Native 与文档

在现有「宿主接入 & 专属工作区」区内保留原工作区设置，顶部按五个主平台和两个兼容入口分组。每卡提供「复制 AI 自动接入提示词」「复制 MCP 配置」「配对密钥 / 状态」「实测闭环验收」四项。卡片以文字加图标显示四态，展开后列实例、版本、更新时间、证据来源和未通过原因。配对只展示公钥指纹、授权状态及轮换或吊销操作。验收显示逐项回执和失败记录。Web Settings 与 Setup 共用组件。Native Settings 作为完整操作入口，Setup Wizard 和 Vital 消费同一状态模型，消除三态与四态同时显示导致的误读。

协调队列按待我审阅、待来源审阅和执行中筛选。详情展示来源与目标实例、脱敏草稿、工作区别名、操作和路径范围、摘要、期限与审计时间线。Approve/Reject 只在匹配来源且用户完成本地确认时打开签署器。审阅期间换版则按钮失效，重新查看后才能签。暂停按钮始终可见，并区分等待、已中断和等待确认的任务。Web 草稿以纯文本或无 HTML 的安全 Markdown 渲染。Native 通过异步 API 刷新，不在渲染线程等待网络。Web 使用现有 `--text-*`、`--bg-*`、`--border-*`、`--status-*`，Native 使用 `active_palette()` 的文本、表面与 `semantic_*`。新增和改造区域零硬编码色值，覆盖 Porcelain、Liquid Glass、P3R 及其明暗、窄屏、键盘和减少动效。Docs 同步 `docs/接入-各个harness.md`、`docs/新用户接入.md`、`docs/控制通道协议.md`，说明每宿主目前实际可验证的层级及回滚方式。

## 6. 施工边界与强制门禁

| 子包 | 最小文件范围与并发边界 |
|---|---|
| A · 注册、桥、ECHO | `src/adapters/harnesses.mjs`、新增 `src/adapters/onboarding-prompts.mjs` 和宿主 Worker / 探针模块、`src/control/{hub,ws,ws-client}.mjs`。通过窄接口提供连接身份和记忆回执；复用现有 ECHO 同步入口。该包独占控制目录，不修改 Wave 3–5 的 ECHO 引擎文件。 |
| B · 配对、协调与验收 | 新增 `src/federation/{pairing,coordination,verification}.mjs`，调整 `src/federation/{http,mesh,mcp-tools}.mjs` 的新版分流，给 `session-router.mjs` 加旧路由隔离断言。Wave 6 通过新适配器接入，保留施工中的 `TaskRun` 和 `ReviewEngine` 文件归属。B 作为唯一 Core 接线提交方，集中处理 `src/core-entry.mjs`、`src/web/server.mjs`、`src/web/auth.mjs`、`src/security/write-manifest.mjs` 与 MCP/ECHO 共享入口的最小接线。 |
| C · 双端及文档 | Web 新增 `src/web/shared/host-onboarding.js` 和对应主题样式，接入 `settings.html`、`setup.html`。Native 新增宿主接入模块，由 `settings_panel.rs`、`setup_wizard.rs`、`panels/vital_panel.rs`、`models.rs`、`api.rs` 最小接线。文档由 C 独占。A/B/C 先固定版本化 DTO 和模拟回执。与平行 Wave 共用的 `settings.html` 和 Core 入口由各自唯一接线人收口，避免并行改同一块。 |

1. **兼容门禁**。旧五项夹具、顺序、计数、MCP 默认工具清单、旧 DSH/ZCode 配置和投递、Native Serde 旧模型全绿。新版七项注册表、未知宿主和缺字段向后兼容均有契约测试。旧路由继续工作，同时不得跨进新版执行器。
2. **安全门禁**。拒绝伪造 Origin、无凭据升级后的业务帧、重复和过期挑战、错实例、过期或撤销密钥、签章重放、路径越界和目录替换竞争。只读模式覆盖请求、后台 Worker 与启动前写入点。记录无需披露秘密。执行故障演练涵盖排队事务、落盘后回执丢失、kill 后重启和定点取消，活动桌面聊天保持原状。
3. **真机与 ECHO 门禁**。按宿主、OS、版本记录实测和缺项。Codex Desktop 与 CLI 分别记录。五个主入口都验证可执行其声明的接入级别。任何宣称支持跨宿主执行的组合须通过双向闭环和全部负例。轮转、截断、重复文本、并行导入、重启回放、过滤与向量背压均用可复现夹具验证。ECHO 回执须来自同一配置数据库，背压不得让控制租约失效。
4. **发布门禁**。先发布只读证据与提示词，再启用配对和仅草稿，最后按宿主和版本开启执行开关。Web、Native 同源渲染状态，三系视觉与可访问性测试通过。对提交运行 `.githooks/privacy-guard.mjs` 的只读检查，覆盖规范、模板、剪贴板内容、日志与回执；无个人姓名、私有绝对路径或凭据原文。本文未写入仓库，因此没有对本文运行该钩子，也未将任何计划中的测试标为已通过。