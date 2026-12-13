# AgentSoul v4.0 原生事件与 Presence 层统一设计蓝图

**审计范围与限制**

本轮只读检查了指定的 Rust AuraBot crate、Kernel 宿主与回合代码、Desktop 事件面板、`src/aurabot`、`src/events`、指定适配器、Waker、Ask、以及三份架构资料。分支为 `v4-dev`，工作区已有 Wave 3–7 未提交改动，本轮未触碰这些改动，也未运行测试。

用户提到的“截图中的运行时 18 条错误/断连/回调失败”没有随本轮请求提供截图或日志，因此不能确认这 18 条错误的具体内容，也不能把它们归因到某个模块。架构手册记录过旧版本 OneBot 重连耗尽，但也明确要求重新采样实时状态，见 `docs/AgentSoul-v4-架构总成与协作开发手册.html:208`。

**交付限制**

目标文件 `docs/v4/wave8-native-event-layer-spec.md` 本轮没有写入。会话权限明确为只读，而用户也要求严格只读。以下内容是可供评审的蓝图正文，未保存成仓库文件。

## 1. 现状碎片化与残留审计

### 1.1 三套事件与对话实现并存

- **Rust AuraBot 是完整运行时。** `native/agent-soul-aurabot/src/lib.rs:1` 将其描述为 Rust 核心库，导出配置、聊天、OneBot、SnowLuma、媒体、语音、人格、存储、HTTP API 等能力。Kernel 宿主从配置启动 WS、400ms 回合刷新、Core 推理回调与富媒体投递，见 `native/agent-soul-kernel/src/aurabot_host.rs:1-11`。它不仅是适配器，也拥有会话缓冲与出站队列。
- **JS AuraBot 仍保留运行时与桥接代码。** `src/aurabot/adapter/native-runtime.mjs:1-4` 声明适配旧 AuraBot 与 V4 Core，`src/aurabot/adapter/outbox-gateway.mjs:1-4` 把旧 OneBot client 接入进程内 outbox。`src/aurabot/qq-connect.mjs:1` 仍承担 QQ 诊断与通道配置，且写入 `events.ingress` 与 `aurabot.engine` 配置，见 `src/aurabot/qq-connect.mjs:1420`。
- **Core 事件链已经独立存在。** `src/events/index.mjs:47-85` 管理 `off`、`direct-ws`、`bridge-events` 三种模式及模式冲突；`src/events/index.mjs:277-462` 建立决策、唤醒、投递、回复读取和事件派生。它与 Rust 宿主的 OneBot WS 和回合分发并非同一个运行时所有者。

以上意味着目前存在两条可能接收 OneBot 消息的路径。Core 内部的 direct-ws 与 bridge-events 互斥，并不能约束 Kernel Rust 宿主是否同时连接同一网关。Rust 默认直连的行为记录在 `native/agent-soul-kernel/src/aurabot_host.rs:464-495`，Core 的互斥只作用于自身的配置，见 `src/events/index.mjs:69-85`。这构成事件重复入账、双重回复、状态面板互相矛盾的首要风险。

### 1.2 各层能力与权威数据分散

- `src/events/*` 有 Envelope、持久化、合并、策略、唤醒和投递等模块。HTTP 状态口只返回事件元数据，见 `src/adapters/events-http.mjs:22-35`。WebSocket 传输适配器只负责建连，见 `src/adapters/events-ws.mjs:1-5`。
- Rust `chat::inbound` 解析 OneBot 事件，`chat::hub` 管理消息缓冲，`chat::group_policy` 进行群聊判定，`chat::outbound_guard` 管理发送约束。其 OneBot client 还提供消息发送、群成员查询及本地持久队列，见 `native/agent-soul-aurabot/src/onebot.rs:339-394`、`481-575`、`589-740`。
- Core `src/adapters/outbox.mjs` 已集中发送、幂等、失败和未确认状态，入口在 `src/adapters/outbox.mjs:406`，发送与动作分支在 `603`、`769`、`885`。Rust `OneBotOutboxGateway` 与 Kernel 的 `flush_outbox` 又构成第二个出站系统，见 `native/agent-soul-kernel/src/aurabot_turn.rs:65`、`302`。所以“统一出站”目前是目标，不是已达成的结构事实。
- Waker 是跨会话事件审批台账，状态与判定模型位于 `src/organs/waker.mjs:34-41`、`99-147`、`204`。事件唤醒器 `src/events/wake.mjs` 则将已判定事件整理成待投递内容。二者名称近似、用途关联，但不是同一个对象。
- Ask 在 `src/tools/ask.mjs:27` 管理持久化问题，`150` 注册工具。它解决等待人类补充决策的问题，不应和 Waker 审批状态混为一谈。
- `src/adapters/waker-http.mjs:114` 提供 Waker 查询与变更 HTTP 面，`src/adapters/aurabot-http.mjs:21-27` 只读公开状态。这些旧接口仍以 AuraBot 命名。

### 1.3 旧品牌与配置路径残留

Rust 类型、接口和日志仍大量使用 `Aurabot*` 命名。Rust API 挂载在 `/aurabot/api/*`，含配置读写、重载、人格、日志、媒体与 SnowLuma 操作，见 `native/agent-soul-aurabot/src/http_api.rs:171-207`。Kernel 回调仍叫 `/api/internal/aurabot/turn`，见 `native/agent-soul-kernel/src/aurabot_turn.rs:520`。JS 只读状态口则是 `GET /api/aurabot`，见 `src/adapters/aurabot-http.mjs:21-27`、`129-150`。

配置仍以 `config.json` 和 `AURABOT_DATA_DIR` 作为主要兼容入口，见 `native/agent-soul-kernel/src/aurabot_host.rs:260-293`；`src/adapters/aurabot-http.mjs:11` 同时读取 `AGENT_SOUL_AURABOT_DIR` 与 `AURABOT_DATA_DIR`。`src/events/index.mjs:353` 还从旧 AuraBot stickers 路径加载贴纸库。应把这些视为迁移接口和数据历史，不能通过直接改名删掉。

### 1.4 原版功能谱系对照

| 功能 | Rust 实装与 Core 对齐 | 差异、缺口或风险 |
|---|---|---|
| OneBot v11、NapCat、LLOneBot | Rust 有 OneBot HTTP client、WS client、事件解析、探测。Core 有 direct-ws ingress 和标准化 Envelope。 | 同一网关可能被 Rust 与 Core 同时连接。Core 的互斥检查无法阻止 Rust 自动直连。NapCat/LLOneBot 属 OneBot 兼容网关，需以协议兼容性验收，不应增加品牌专用路由。 |
| SnowLuma 桥接 | Rust 有安装检测、探测、启动、停止、附加 QQ 进程等接口，见 `native/agent-soul-aurabot/src/snowluma.rs:197`、`358`、`594`、`626`、`743`、`766`。 | 其进程控制与连接凭据属于本机宿主能力，不应进入统一事件 Envelope 或公开配置。SnowLuma 是网关部署选项，不能成为事件层的权威。 |
| 私聊/群聊权限 | Rust `chat/access.rs` 区分主人与普通用户，`group_policy.rs` 处理群策略；Persona 层定义社交安全工具白名单与禁止工具，见 `native/agent-soul-aurabot/src/persona.rs:19-72`、`112`。 | JS `native-runtime` 另有一份工具白名单和权限过滤，见 `src/aurabot/adapter/native-runtime.mjs:265-288`、`398-435`。策略重复维护会产生版本漂移。权限需由 Core 的身份与安全策略统一判定，Rust 仅执行其签署的权限快照。 |
| 主动陪伴、情绪与日程 | Rust `companion.rs` 有心情衰减、状态快照、日记与陪伴上下文，见 `native/agent-soul-aurabot/src/companion.rs:275-378`。Core 有 `events/scheduler.mjs` 与 `engage.mjs`。 | 当前存在 Companion 状态与 Core engagement/scheduler 两个节奏来源。没有证据显示统一意图层已接管陪伴计划。应把定时触发当作信号源，由认知层决定是否打扰。 |
| 表情、图片、生图、语音 | Rust 有图片类型检测、受限本地路径读取、SSR F 防护、外部图片抓取、绘图权限和贴纸索引，见 `native/agent-soul-aurabot/src/media.rs:171-202`、`310-371`、`471`、`629`、`863-960`、`1015`。Rust `voice.rs` 实现语音相关管线。Core 回复侧也能装配贴纸与 TTS，见 `src/events/index.mjs:341-380`。 | 媒体处理与回复输出分布在 Rust 和 JS。统一 Envelope 应只携带受限媒体引用和元数据，媒体解码、视觉理解、生图应作为有权限的能力服务，不应让事件解析器承担网络抓取或本机文件访问。 |
| 人格与群聊策略 | Rust `persona.rs` 解析人格并渲染规则，`group_policy.rs` 实现群聊规则。Core `policy.mjs` 与 `decide.mjs` 也负责回复判定，`src/events/decide.mjs:3-8` 明确说明策略从旧 AuraBot 移植。 | 这是清晰的重复造轮子。策略、合并和回复资格必须只有 Core 一个判定者。Rust 保留消息协议解析和受限回合执行。 |
| 防刷屏、防乒乓、头衔防护 | Rust 群策略、Hub、TitleFilter 与出站 Guard 分别覆盖节流、互动冷却和头衔过滤。Core `coalesce.mjs`、`engage.mjs`、`policy.mjs` 又实现事件聚合与回复控制。 | 同一规则有多处副本，且每侧的状态持久性与重启语义不同。应统一为可审计的策略版本与 Core 事件账状态。 |
| 新手三步引导 | Desktop 有向导与 QQ 连接页，见 `native/agent-soul-desktop/src/aurabot_ui/wizard.rs:349-490`，并有欢迎引导卡，见 `overview.rs:163-194`。 | 引导仍使用 AuraBot 术语和专有配置类型。迁移需保持步骤与已保存配置不变，仅改 UI 命名与后端 API。 |
| 热重载 | Rust HTTP API 有 `/reload`、模块 reload 与配置 merge，见 `native/agent-soul-aurabot/src/http_api.rs:171-200`。 | “配置重载”可能影响 Rust 本地连接与 Core ingress，需明确哪个服务持有每个配置域，并为变更生成带版本的配置快照。 |
| 离线容错 | Rust 有持久化 Outbox、重连 WebSocket 与 SQLite Store；Core store 有状态快照、错误记录和未确认发送台账。 | 两份队列、重试和失败状态会导致重复发送或无法判断真实送达。发送超时必须走 `uncertain/unconfirmed` 对账，不可让两层各自自动重试。 |

### 1.5 当前可确认的安全基础与缺口

- Rust 配置提供单独的 `PublicAurabotConfig`，`to_public()` 在多个 HTTP 返回点使用，见 `native/agent-soul-aurabot/src/config.rs:1410`、`1816-1951` 与 `native/agent-soul-aurabot/src/http_api.rs:215-257`。这比运行时删字段更稳，但后续改名仍应保留编译期公开 DTO。
- Persona 安全层会强制把社交场景下 `soul_echo_graph` 的 `track` 设为 `false`，见 `native/agent-soul-aurabot/src/persona.rs:187-199`；JS 也有对应逻辑，见 `src/aurabot/adapter/native-runtime.mjs:485-487`、`928`。最终只应保留一个 Core 执行闸门，并以拒绝优先。
- 架构手册记载事件 ingress 默认关闭、事件目录唯一写者、出站通过 Core Outbox，见 `docs/AgentSoul-v4-架构总成与协作开发手册.html:280-287`。Rust 独立 WS 与队列意味着这些约束需要跨进程实现，而不是仅靠 Core 内部约定。

## 2. 原生命名与无损迁移

### 2.1 三套正式命名候选

| 方案 | 顶栏导航 | 英文模块、Crate 与 API |
|---|---|---|
| A，推荐 | **灵犀**，副标题“原生事件与存在感” | `presence`、`agent-soul-presence`、`/api/presence/*`。突出感知和在线状态，便于容纳多平台事件。 |
| B | **星枢**，副标题“事件中枢” | `event_hub`、`agent-soul-event-hub`、`/api/event-hub/*`。强调事件规范化与路由。 |
| C | **感应**，副标题“脉冲与外联” | `sensing`、`agent-soul-sensing`、`/api/sensing/*`。强调输入信号、主动节奏和外部通道。 |

建议正式选用方案 A。导航可使用“灵犀”作为模块主名，页面分区使用“接入、脉冲、审批、出站、通道、诊断”。各层职责仍以稳定的英文类型和 API 表达，避免 UI 名称成为协议名。

### 2.2 平滑迁移步骤

1. **建立规范配置源。** 新键使用 `presence.*`，通道配置按 `presence.channels.<channelId>` 组织。凭据进入本机 Secret Store 或环境变量引用，配置文件只保存引用名与非敏感设置。
2. **一次性发现与无损迁移。** 首启依次检查规范配置路径、旧 `config.json` 路径和历史环境变量。仅当规范配置不存在时迁移旧文件。迁移前创建带时间戳备份，保留未知字段、原始内容校验值和迁移版本。迁移成功后记录来源与结果，旧数据不删除。
3. **单写双读过渡。** 过渡期新运行时只写规范路径；旧路径只读。旧 API `/api/aurabot/*` 保留兼容路由并转发至规范实现。`GET /api/aurabot` 可继续提供原有脱敏结构，写接口应由兼容层按旧契约转发并写入同一权威配置源。
4. **防止双运行时。** 每个通道连接使用唯一所有权租约，租约至少包含实例、通道、配置版本和到期时间。Rust Worker 与 Core ingress 任一方持有所有权，另一方只能消费内部消息或处于 standby。无法确定所有权时关闭接收与发送。
5. **移除旧名采用分版本弃用。** 先在兼容响应中提供弃用提示和迁移状态，再由后续主版本移除 UI 品牌名。旧环境变量与 API 别名在明确的弃用窗口后再删除。数据目录别名可长期保留为只读恢复入口。

## 3. 统一事件与 Presence Engine

### 3.1 管线

```text
OneBot / Webhook / Telegram / Discord / 未来微信适配器
        │
        ▼
Ingress Adapter（接收、协议校验、限流、来源认证）
        │
        ▼
Unified Envelope（规范事件、隐私分级、来源指针、幂等键）
        │
        ▼
Privacy & Safety Firewall（脱敏、身份域、媒体引用校验）
        │
        ▼
Append-only Event Store（唯一事件事实与处理回执）
        │
        ▼
Coalesce → Policy Router → Intent / Presence Scheduler
        │
        ├─ 只读 ECHO 上下文（强脱敏、track=false）
        ├─ 人类 Ask（缺少决策或信息时等待）
        ├─ Waker 审批（受控唤醒宿主或 Harness）
        └─ Social Isolated Turn（仅社交工具白名单）
                  │
                  ▼
       Harness Execution（仅授权主体可触发）
                  │
                  ▼
       Outbox Gate（唯一出站决策与发送入口）
                  │
                  ▼
       Audit Ledger（accepted / sent / uncertain / confirmed）
```

### 3.2 组件职责与 SSOT

- **Rust 微内核**负责稳定的网络与进程边界：WebSocket/HTTP 传输、OneBot 协议帧解析、连接健康、平台驱动、受限媒体字节处理，以及可选的轻量本机能力代理。Rust 不决定事件是否回复，不运行独立群聊策略，不持有第二个事件账本，也不绕过 Core Outbox 发送社交消息。
- **Node Core**是策略与业务的唯一权威：Envelope 规范、事件 Store、去重、合并、策略、Presence/Always-On Intent、ECHO 读取规则、Waker、Ask、社会隔离工具策略、出站授权和审计回执。
- **Harness**只执行被 Core 明确授权的主人任务。Harness 不直接消费社交事件，也不从社交文本推导本机执行权限。
- **适配器**只做协议映射和认证。适配器不得自行判断“主人”、拼接人格 Prompt、直接触发 Harness、直接对用户发送回复。
- **控制台和 Desktop**只读取统一状态与提交明确操作。UI 显示的“已发送”必须来自 Outbox 回执，不得依据请求已提交推断发送成功。

### 3.3 Envelope 最小契约

每个事件至少包含 `event_id`、`source`、`channel_id`、`event_type`、`actor_ref`、`conversation_ref`、`received_at`、`source_at`、`payload_hash`、`raw_ptr`、`privacy_class`、`dedupe_key`、`adapter_version` 和 `trace_id`。聊天原文仍按访问策略从原始源读取，事件投影默认不暴露正文。现有 Core 元数据投影已包含序号、来源、会话、用户、消息 ID、时间、哈希和 `raw_ptr`，见 `src/adapters/events-http.mjs:22-35`。

### 3.4 Waker、Ask 与 Outbox 的关系

- **Ask**保存“需要人提供答案或确认”的问题与答案。
- **Waker**保存“是否唤醒哪个宿主或执行域”的审批、宪章结论、决策人和回执。
- **Outbox**保存“允许向哪个外部会话发送什么，以及最终效果”的发送事务和审计记录。
- 事件派生器可创建 Waker 候选，但不得将其直接等同为已批准唤醒。现有阶段机和 `pass/ask/block/unchecked` 判定可继续作为 Waker 业务基线，见 `src/organs/waker.mjs:34-41`。
- Outbox 唯一入口必须是 Core 门面。Rust 将发送请求作为受约束命令发给 Core，由 Core 统一校验权限、限流、去重、发送并记录回执。网关不可达时记录 `uncertain`，等待对账，不创建另一份自动重试队列。

## 4. AgentSoul 六层架构联动

以下六层按本次 Wave 8 目标定义，不能与旧架构手册中 ECHO/VITAL/能力/档案/运维/事件六层的编号混用。旧手册的六层口径见 `docs/AgentSoul-v4-架构总成与协作开发手册.html:200-210`。

| 层 | 权威职责 | 与事件层的联动 |
|---|---|---|
| ① 原文记忆与 ECHO v4 几何、图谱、VCTX | 原文、索引、来源指针和向量投影。原文位置权威，索引可重建。 | 事件携带引用和 `raw_ptr`。召回默认最小化、强脱敏，只读。社交回合强制 `track=false`，不得因外部聊天写入主人记忆或图谱。 |
| ② 认知、情绪与 Always-On Intent | 决定是否响应、何时响应、是否需要人类输入；维护自然节奏与情绪状态。 | 消费已入账事件、presence 信号、闲置时间和明确偏好。负责将事件分类为忽略、延迟、回复、Ask 或 Waker 候选。 |
| ③ 原生事件与外联感知 | 连接平台，规范化 Envelope，限流与安全过滤。 | 唯一外部事实入口。只接收和提交 Envelope，不决定本机执行。 |
| ④ Harness v4 执行、审核与 PTC | 在授权范围内运行项目任务、工具和代码执行。 | 只有经过主体认证、策略验证和审批的 Core 命令才可进入。社交群聊与非主人私聊永远不获得本机执行权限。 |
| ⑤ 联邦与多宿主协调 Wave 7 | 发现宿主能力、路由协作请求、关联审批与回执。 | Waker 可提交跨宿主候选任务。每个宿主声明能力边界，Core 保存决策与路由记录。收到 QQ 紧急消息本身不等于执行许可。 |
| ⑥ 双端交互与八曜主题 | Web 与 Desktop 呈现统一状态、权限和审计。 | 页面消费 Presence API，显示连接、队列、审批、发送和失败状态。主题名可美化导航，不能改变授权或事件状态语义。 |

**强制安全红线**

1. 群聊与非主人私聊始终是社会隔离域，任何提示词、人格、引用文本或模型输出都不能提升本机权限。
2. ECHO 对社交会话仅开放明确只读工具白名单，敏感召回必须脱敏，图写入强制 `track=false`。
3. 外发消息及 OneBot 动作只能经 Core Outbox；拒绝 Rust 或插件直接对网关发送用户可见消息。
4. HTTP 与 Desktop 仅暴露编译期 `PublicConfig` 类型。禁止把私密配置序列化后再在运行时按字段删减。不得回显 token、API key、鉴权头或凭据原文。
5. Webhook 等新通道默认关闭，校验签名、时间戳与重放键，限制请求体大小和来源。媒体 URL 与本机文件必须走 SSRF、路径边界和魔数校验。
6. 任何 `unchecked`、身份不明、宿主能力未知或审批超时均保持拒绝或待审状态，不能回落为允许。

## 5. AgentSoul 原生升级方向

1. **多通道同构路由。** QQ OneBot、Webhook、Telegram、Discord 与未来通道均映射同一 Envelope 和策略接口。联邦事件也可作为受来源认证的内部事件参与路由，使用统一幂等键和审计格式。
2. **认知池驱动的自然陪伴。** 将 Rust mood、Core engagement、计划问候和用户偏好汇入 Presence 状态。调度器只生成候选意图，认知层按打扰预算、最近互动、时区和安全策略决定触发时机。
3. **跨宿主审批唤醒。** 紧急消息可产生 Waker 候选并推荐 Codex、Antigravity 或 Native 宿主。宿主选择、能力、权限和确认状态全部由联邦协调层登记，未审批任务不派发。
4. **原生多模态协同。** 图片先走受限媒体引用和隐私过滤，再由授权的视觉模型生成只读摘要。生图、图生图、语音合成都作为受限能力请求，经 Harness 或专用媒体服务审批；结果再由 Core Outbox 投递。

## 6. 分阶段拆包与验收门禁

| 阶段 | 主要交付 | 必须通过的门禁 |
|---|---|---|
| Wave 8A，事实盘点与契约 | 按入口、配置、策略、存储、发送整理调用图；确定 Envelope、状态机、配置 schema 与所有权协议。 | 明确每个通道唯一接收者、每类数据唯一写者、每种外发动作唯一入口。运行时错误需有脱敏日志和事件 ID 可关联。 |
| Wave 8B，统一配置与只读状态 | 加入规范 Presence 配置与 API，同时保留旧路径、环境变量和 `/api/aurabot/*` 兼容。 | 旧配置原始字段、秘密引用和未知字段完整迁移；重复启动不覆盖；Public DTO 无密钥字段；旧状态 API 仍可读。 |
| Wave 8C，单一 ingress 所有权 | Rust 连接器转为接收适配器，统一向 Core 提交 Envelope。增加通道租约和断线恢复。 | Rust 与 Core 不会同时消费同一通道；冲突、租约丢失、未配置均 fail-closed；重连不制造重复事件。 |
| Wave 8D，统一策略、Waker 与 Ask | 将 Rust 群策略、人格权限副本逐步移到 Core 策略 API。Rust 仅执行收到的受限回合请求。 | 群聊与非主人私聊不能调用本机工具；社交 ECHO 调用 `track=false`；Waker 未批准不可唤醒；Ask 答案与原问题关联。 |
| Wave 8E，统一出站与媒体 | Rust Outbox 迁移为 Core Outbox 命令适配；媒体请求与发送回执统一关联。 | 断线、超时、重复请求均可对账；只有一个发送者；失败与不确定状态可见；无凭据进入日志。 |
| Wave 8F，UI 去品牌与旧路径收敛 | Desktop 和 Web 改用“灵犀”统一状态 API；保留一段兼容观测期。 | 面板状态能区分未配置、离线、禁用、运行、陈旧和错误；迁移与回滚流程可恢复原配置。 |

**发布验收门禁**应包含配置迁移与回滚证据、双运行时争抢通道的故障验证、重复与乱序事件对账、出站不确定结果核对、社交权限拒绝路径、ECHO 脱敏与 `track=false` 检查、秘密字段扫描，以及真实网关断连恢复记录。原架构手册也要求区分 Core、Host Bridge、OneBot ingress 与索引状态，并避免把“已排队”描述成“已送达”，见 `docs/AgentSoul-v4-架构总成与协作开发手册.html:272`、`284-287`。

**建议决策**是采用“灵犀 / `presence` / `agent-soul-presence` / `/api/presence/*`”，先固化 Envelope、通道所有权租约和 Outbox 唯一写入契约，再迁移 Rust 直连与重复策略。这样可以保留 Rust 的连接稳定性和媒体能力，同时让 Node Core 成为唯一策略、唤醒和出站权威。