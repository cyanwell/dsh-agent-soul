# 手机端 UI 对接契约（基线 `mobile-core-v1`）

重写 Compose 界面时，只对接本文列出的东西。灵魂语义都在 Rust 里，Kotlin 只负责展示和调度。

- 接口版本：soul-ffi `FFI_API_VERSION = 21`（运行时用 `info().ffiApiVersion` 核对），UniFFI `0.33.0`。
  - 8 新增：§1.7a 提示音与语音播报（主会话）。
  - 9 新增：§1.10 模型能力与上下文水位，`startTurn` 的图片门禁（核心层期 A）。
  - 10 新增：§1.11 换气检查点压缩 `compactSession`（核心层期 B）。
  - 11 新增：§1.12 换气设置、过程熔断、工具结果折叠、VITAL（核心层期 D）。
  - 12 新增：`NotifyStatus.apiKeyNeedsReentry` / `breezeblueKeyNeedsReentry`（§1.7a，主会话，交叉审查 L6）。
  - 13 新增：§1.13 连接电脑（局域网配对，预留远程）。
  - 14 新增：§1.14 反馈 / 提 Issue（脱敏后的预填链接）。
  - 15 新增：§1.15 记忆同步与独立，`LedgerEntryView.origin`。
  - 16 新增：§1.16 拉取式事件队列（`TurnEventQueue`、`EngineEventQueue`）与内存密钥加密器 `memoryKeyCipher`，给鸿蒙 NEXT 用。
  - 17 新增：§1.17 检索与门牌、回合控制与会话级模型、用量与价格、导出与还原、账本与洞察；`TurnObserver.onMemoryRecall`（破坏性，三端观察者都要补）。
  - 18 新增：§1.18 远程灵魂（ACP）：`remote*` 方法、`RemoteObserver`、`RemoteEventQueue`；`LinkTarget` 加 `url`、`pin`（带默认值，不破坏旧代码）。
  - 19 新增：§1.19 检查点时间旅行、检索白盒、上下文体征、会话权限档、窗口设置、远程切档；`WindowSource.Upstream` 开始真的出现（这个值 FFI 8 起就在枚举里，不是破坏性变化）。
  - 20 新增：§1.20 FocusState 读取与置顶、盲区总览与人工解盲、检索内容面开关、编译清单读取、远程同步间隔；没有破坏性变化（鸿蒙要给 `EchoQuery` 补两个字段，见 §1.20）。
  - 21 新增：§1.21 可逆自净（治理页）、情绪状态、审批原因；`TurnSummary.emotion`、`ApprovalRequest.reasonCode` / `reason`（都带默认值）；没有破坏性变化。
  - 和别的分支并行加接口时，谁先合进集成分支谁先占号，后合的一方顺延，并重算下一行的方法数。
- 绑定包名：`dev.agentsoul.mobile.core`。
- 方法表从生成的绑定里机械提取：`SoulEngine` 89 个（58 + 提示音 10 + 期 A 4 + 期 B 1 + 期 D 4 + 连接电脑 6 + 反馈 1 + 记忆同步 5）、`TurnHandle` 8 个；
  FFI 16 起另有顶层函数 `memoryKeyCipher`，`TurnEventQueue` 和 `EngineEventQueue` 各 4 个方法加构造函数。
  FFI 17 起 `SoulEngine` 共 116 个（再加 §1.17 的 27 个，含 H 节的 `shutdown`；`exportBundle` 只是加了带默认值的参数，不算新方法）；`TurnObserver` 9 个。
  FFI 18 起 `SoulEngine` 共 130 个（再加 §1.18 的 14 个）；FFI 19 起共 144 个（再加 §1.19 的 14 个），`TurnHandle` 9 个；FFI 20 起共 152 个（再加 §1.20 的 8 个）；FFI 21 起共 162 个（再加 §1.21 的 10 个）；另有 `RemoteObserver` 11 个，`RemoteEventQueue` 3 个方法加构造函数。

## 0. 通用约定

- **线程**
  - 同步方法会读写磁盘，一律在 `Dispatchers.IO` 上调。debug 构建开着 StrictMode，在主线程调会被记下。
  - `suspend` 方法在引擎自己的运行时上跑。`probeModels`、`testProvider` 的调用方协程被取消时，Rust 那边的请求也跟着停。
- **错误**
  - 只有下表里标「抛」的方法会抛 `SoulException`。没标的从不抛，失败写在返回值里。
  - Rust 侧的 panic 会变成 UniFFI 的 `InternalException`，引擎照常可用。
- **对象**
  - `TurnHandle` 带原生句柄，用完要 `close()`。
  - `SoulEngine` 一个进程只开一次，由 `EngineHolder` 持有，界面不要开，也不要关。
- **打开**
  - `SoulEngine.open(EngineConfig, SecretCipher, EngineEvents)`：同步，会抛。
  - 同一个数据根第二次打开返回 `Busy`。

### `SoulException`（13 种）

| 变体 | 字段 | 典型场景 |
|---|---|---|
| `ReadOnly` | code, detail | 整体只读或账本只读时写入 |
| `Busy` | code, detail | `TURN_ACTIVE`：会话里已有回合或 S8 在跑 |
| `Gate` | code, detail | 账本闸门，如 `MO_NO_LEAD`、`MO_NOT_CURRENT_LEAD`、`PROMISE_HUMAN_REQUIRED` |
| `NotConfigured` | code, detail | `PROVIDER_UNCONFIGURED`：没有 key，或者协议还没实现 |
| `Invalid` | code, field, detail | 参数不合规，如 `INVALID_INPUT`、`PROTOCOL_NOT_IMPLEMENTED`、`DEBUG_TOOLS_DISABLED`；图片超限、账本名超长也报这个；当前模型不收图片时报 `MODEL_NO_VISION`（见 §1.10） |
| `NotFound` | what | 会话、回合或供应商不存在 |
| `Io` | detail | 磁盘读写失败 |
| `Network` | phase（`BeforeSend` / `AfterSend`）, detail | 发出前失败可以重试；发出后失败 = 结果不明 |
| `Http` | status, detail | 服务商返回非 2xx |
| `Tls` | detail | 证书校验失败 |
| `Cipher` | detail | Keystore 解不开，要重新输入 key |
| `Cancelled` | — | 调用被取消 |
| `Internal` | detail | 引擎内部错误 |

## 1. UniFFI 调用表

### 1.1 引擎与平台

| 方法 | 方式 | 抛 | 说明 |
|---|---|---|---|
| `info(): EngineInfo` | 同步 | | 版本、接口版本、实际在用的组件（验身份） |
| `status(): EngineStatus` | 同步 | | 包含：只读状态、账本行数、当前主导、`onboardingDone`、`ledgerName`、`llm: LlmReadiness`、回合数、待处理中断数、收件箱未读数 |
| `readOnlyState(): ReadOnlyState?` | 同步 | | 整体只读（`Whole`）优先，其次账本只读（`LedgerOnly`） |
| `bootstrapReport(): BootstrapReport` | 同步 | | 首装报告 |
| `capabilities(): CapabilityReport` | 同步 | | 能力清单，全部由探测推出，不可用时带原因。18 项：电脑端的 12 个 id，加手机端 6 项（keystore、notifications、background-turns、periodic-heartbeat、desktop-link、memory-sync，后两项按配对状态和同步模式推出）。界面按 id 取，遇到不认识的 id 照样显示名字和原因 |
| `setAppVisible(visible)` | 同步 | | 前后台切换，由 `AgentSoulApp` 调 |
| `noteUserActivity(sessionId)` | 同步 | | 用户在场信号（发消息时引擎自己会记） |
| `reportPlatform(PlatformStatus)` | 同步 | | 通知权限、前台服务、周期任务是否排上，由 `WorkScheduler` 调 |

### 1.2 首启与账本展示名

| 方法 | 方式 | 抛 | 说明 |
|---|---|---|---|
| `onboardingDefaults(): OnboardingAnswers` | 同步 | | 默认的名字和称呼；账本名不预填 |
| `completeOnboarding(OnboardingAnswers): BootstrapReport` | 同步 | 抛 | 填自我层占位符、记首启完成，可以顺带给账本名 |
| `ledgerName(): String` | 同步 | | 账本展示名，默认「记忆账本」 |
| `setLedgerName(name): String` | 同步 | 抛 | 空串回到默认；最多 20 字、不能有换行。只改叫法，底层文件、门牌、体检项 id 都不变 |

### 1.3 供应商与密钥

| 方法 | 方式 | 抛 | 说明 |
|---|---|---|---|
| `providers(): List<ProviderView>` | 同步 | | 预设在前，自定义按创建时间排在后面；绝不含 key 原文 |
| `saveProvider(ProviderInput): ProviderView` | 同步 | 抛 | 保存自定义供应商，协议可以是 openai / anthropic / gemini（期 C 起；不认识的协议报 `Invalid(PROTOCOL_NOT_IMPLEMENTED 或 INVALID_INPUT, protocol)`）。`apiKey` 为空表示不改 key |
| `removeProvider(id)` | 同步 | 抛 | 只能删自定义的，连同它的 key |
| `setApiKey(provider, apiKey)` / `clearApiKey(provider)` | 同步 | 抛 | key 明文只经过这一次调用，进 Keystore 加密后就丢掉 |
| `selectModel(ModelSelection): LlmReadiness` | 同步 | 抛 | 供应商没配好就报 `NotConfigured`，不做空切换 |
| `probeModels(ProbeInput): ProbeResult` | suspend | 抛 | 连不上、鉴权没过写在结果里（`ok = false`）；只有参数错才抛 |
| `testProvider(provider): ProviderCheck` | suspend | 抛 | 发一条很短的消息，不重试 |

### 1.4 会话

| 方法 | 方式 | 抛 | 说明 |
|---|---|---|---|
| `listSessions(SessionFilter): List<SessionSummary>` | 同步 | | 按 `archived` 区分活动区和归档区。`SessionSummary.title`：建会话时给了标题就用它；没给的话，取第一条推得出标题的用户消息做自动标题（照电脑端 dev b5117e1：去掉代码、链接、开头的礼貌话，最多 22 字加「…」），读的时候推导，不写盘，老会话也有。用户发出第一句后刷新一次列表，就能看到标题；界面本地改的名字仍然优先 |
| `createSession(title?): SessionSummary` | 同步 | 抛 | |
| `frames(sessionId, beforeSeq?, limit): FramePage` | 同步 | 抛 | 翻页只读索引，不解码图片 |
| `frameImage(sessionId, seq, index): FrameImage` | 同步 | 抛 | 按需取一张原图 |
| `contextStats(sessionId): ContextStats` | 同步 | | 上下文统计，含前缀复用率 |
| `archiveSession(sessionId)` / `restoreSession(sessionId)` | 同步 | 抛 | 回合或 S8 在跑时报 `Busy` |
| `deleteSession(sessionId, DeleteConfirm)` | 同步 | 抛 | `DeleteConfirm.sessionId` 要和 `sessionId` 一致 |

### 1.5 回合

| 方法 | 方式 | 抛 | 说明 |
|---|---|---|---|
| `startTurn(sessionId, UserInput, TurnObserver): TurnHandle` | 同步 | 抛 | 每个会话同时只能有一个回合（否则 `Busy`）。图片最多 6 张，单张 4MB，合计 12MB；当前模型不收图片时报 `Invalid(MODEL_NO_VISION, images)`，见 §1.10 |
| `activeTurns(): List<TurnBrief>` | 同步 | | |
| `turnHandle(turnId): TurnHandle?` | 同步 | | 界面重建后拿回句柄 |
| `attachObserver(turnId, TurnObserver)` | 同步 | 抛 | 先补发当前状态和挂起的 ask、审批；回合已结束时报 `NotFound` |
| `cancelTurn(turnId)` | 同步 | 抛 | 通知上的「停止」用（那时界面可能已经不在） |
| `pendingResolutions(): List<InterruptedTurn>` | 同步 | | 待处理的中断（`kind`：`Interrupted` / `Unconfirmed`） |
| `resolveInterrupted(sessionId, InterruptAction): TurnHandle?` | 同步 | 抛 | `Resume` 返回续跑的句柄，`Abandon` 返回 null |

`TurnHandle` 的方法：

| 方法 | 方式 | 抛 | 说明 |
|---|---|---|---|
| `steer(text)` | 同步 | 抛 | 回合中插话纠偏。回合已经在收尾（最后一次取插话时一条都没有）时报 `Busy(TURN_FINISHING)`：这条插话**没有进去**，界面要把原文还回输入框，或者等回合结束后作为新消息发。回合已经结束报 `NotFound`。返回 Ok 的插话一定会进回合，不会被悄悄丢掉 |
| `answer(askId, AskAnswer)` | 同步 | 抛 | `Choice` / `Text` / `Dismissed` |
| `approve(requestId, ApprovalDecision)` | 同步 | 抛 | `Approve` 时由引擎签一次性票据；也可以 `Deny` |
| `cancel()` | 同步 | | 幂等 |
| `isFinished()` / `state()` / `sessionId()` / `turnId()` | 同步 | | |

枚举值：
- `TurnState`：`Queued` / `Requesting` / `Streaming` / `RunningTool` / `WaitingUser` / `WaitingApproval` / `Finishing`
- `TurnOutcome`：`Completed` / `Cancelled` / `Failed` / `Interrupted` / `Unconfirmed` / `StepLimit` / `LoopFused`
- `TurnOrigin`：`User` / `Resume` / `Autonomy`

### 1.6 账本

| 方法 | 方式 | 抛 | 说明 |
|---|---|---|---|
| `ledgerPage(LedgerQuery): LedgerPage` | 同步 | 抛 | 按 `afterRow` 往后翻，给出全文 |
| `ledgerAppend(LedgerDraft): LedgerEntryView` | 同步 | 抛 | 从界面写的算本人操作，promise 的人签由引擎置位。引用写门牌，如 `墨:12` |

### 1.7 收件箱、续接、体检、心跳、自主、导出

| 方法 | 方式 | 抛 | 说明 |
|---|---|---|---|
| `inbox(InboxFilter): List<InboxItem>` | 同步 | | |
| `inboxAck(itemId)` / `inboxReply(itemId?, text)` | 同步 | 抛 | |
| `continuityStatus(): ContinuityStatus` | 同步 | | |
| `continuityArm(ContinuityArm): ContinuityStatus` / `continuityDisarm()` | 同步 | 抛 | 装填只注入一次 |
| `runDoctor(DoctorMode): DoctorReport` | suspend | | 结果同时经 `onDoctorReport` 推送。`Pending` 表示跳过，不等于通过 |
| `diagnose(checkIds): List<Diagnosis>` | 同步 | | 传空列表 = 诊断全部不正常的项 |
| `heartbeat(HeartbeatTrigger, deadlineMs?): HeartbeatOutcome` | suspend | | 界面只用 `Manual`，其余触发由 App 和 WorkManager 发 |
| `heartbeatPolicy(): HeartbeatPolicy` | 同步 | | 给 `WorkScheduler` 排期用 |
| `autonomySettings(): AutonomySettings` | 同步 | | 默认关闭 |
| `setAutonomy(AutonomySettings)` | 同步 | 抛 | 改完要调 `WorkScheduler.schedule` |
| `exportBundle(): ExportReport` | suspend | 抛 | 扫到密钥时 `blocked` 非空、`path` 为空；否则由界面经 SAF 复制出去，再删掉缓存里那份 |

### 1.7a 提示音与语音播报（FFI 8，主会话）

对应电脑端「提示音与语音播报」面板（`src/notify/`）。该不该响由 Rust 判；播放由 `AgentSoulApp.notifier`（`engine/Notifier.kt`）做，界面不直接放声音。

| 方法 | 方式 | 抛 | 说明 |
|---|---|---|---|
| `notifySettings(): NotifySettings` | 同步 | | 没配过就是默认值（同电脑端：音量 70、冷却 3 秒、需要操作 ≥3 秒、完成 ≥5 秒、默认提示音、引擎 `LOCAL`） |
| `setNotifySettings(NotifySettings): NotifySettings` | 同步 | 抛 | 整份保存；有一项不合规报 `Invalid`，`field` 是点分字段名（如 `tts.api.baseUrl`、`done.text`），一项都不改。返回规整后的值（去空白、BreezeBlue 地址空了补默认、0..1 的数保留两位） |
| `notifyStatus(): NotifyStatus` | 同步 | | `apiHasKey`、`breezeblueHasKey`；`apiKeyNeedsReentry`、`breezeblueKeyNeedsReentry`（FFI 12：存过但解不开，界面要显示「需要重新输入」而不是「没有密钥」），以及 `presets`（五种在线协议的一键模板） |
| `setTtsKey(TtsEngine, key)` / `clearTtsKey(TtsEngine)` | 同步 | 抛 | 密钥进密钥柜（槽位 `tts:api`、`tts:breezeblue`），不进设置文件；`LOCAL` 报 `Invalid`。规则同 API Key：**不回显明文** |
| `notifyTest(NotifyKind): NotifyCue` | 同步 | | 设置页「测试」。界面拿到后调 `notifier.test(kind)` 更省事（它自己会调这个再播放） |
| `notifyChimeWav(NotifyKind): ByteArray` | 同步 | | 默认提示音（Rust 现算的 WAV） |
| `notifySynthesize(text): ByteArray` | suspend | 抛 | 用当前的在线引擎合成一句（WAV / MP3 / OGG / FLAC）。`LOCAL` 报 `NotConfigured(TTS_LOCAL)`。设置页「立即试听」请用 `notifier.preview(text)`，它会按引擎分流并返回失败原因 |
| `notifyTurnEnded(...)` / `notifyAttention(item)` | 同步 | | **只由 `Notifier` 调**，界面不要调 |

- 枚举：`NotifyKind { ATTENTION, DONE }`、`SoundMode { CHIME, TTS }`、`TtsEngine { LOCAL, BREEZEBLUE, API }`、`TtsApiProvider { OPENAI, FISH, COSYVOICE, GPTSOVITS, DOUBAO }`、`TtsAudioFormat { WAV, MP3, AUTO }`。
- `NotifySettings`：`enabled`、`volume`(0..100)、`cooldownSec`(0..3600)、`attention` / `done`（`NotifyEventSettings`：`enabled`、`minTurnSec`(0..86400)、`mode`、`text`(≤500 字；`mode = TTS` 时不能空)）、`includeAutonomy`（自主回合做完也响，默认关）、`tts`（`engine`、`local{voice, rate -10..10, volume 0..100}`、`breezeblue{baseUrl, voiceId, voiceIdEn, voiceIdJa, stability 0..1, similarityBoost 0..1, cleanMarkdown}`、`api{provider, baseUrl, model, voice, format}`）。
- `notifier.localVoices(): List<Pair<名字, 语言标签>>`（suspend）给「本机语音」下拉用；空名字 = 系统默认。
- **和电脑端有意不同**：没有 Edge 引擎（走非官方 WebSocket，先跳过）、没有常用语音库（phrase）、没有播放端选择（只有本机）、没有磁盘缓存；勿扰模式下不出声；ask_user / 审批的系统通知本身静音，声音只由 `Notifier` 放，免得响两声。

### 1.10 模型能力与上下文水位（FFI 9）

对齐电脑端 2.5.0 的「逐模型自定义」和对话区的「肺活量」微条。这一节是正式界面接口，所以放在 §1.8 调试接口前面；编号按新增顺序取 1.10。

| 方法 | 方式 | 抛 | 说明 |
|---|---|---|---|
| `modelProfile(provider, model): ModelProfileView` | 同步 | 抛 | 某个模型生效后的能力和预算。供应商不存在报 `NotFound`；模型名为空、超过 160 字或含换行报 `Invalid` |
| `setModelOverride(ModelOverride): ModelProfileView` | 同步 | 抛 | 写入这个模型的覆写，返回生效后的视图。字段为 `null` 表示这一项不覆写。任一项越界就整包拒绝，报 `Invalid`，`field` 点名是哪一项；整体只读时报 `ReadOnly` |
| `clearModelOverride(provider, model): ModelProfileView` | 同步 | 抛 | 删掉这个模型的全部覆写，返回恢复后的视图；本来就没有覆写也不报错 |
| `contextVitals(sessionId): ContextVitals` | 同步 | 抛 | 会话的上下文水位，按当前选中的模型算。只有会话不存在时报 `NotFound`；归档会话也能查 |

**`ModelOverride`**（可空字段 = 不覆写）

| 字段 | 类型 | 取值 |
|---|---|---|
| `provider` / `model` | String | 必填 |
| `contextWindow` | ULong? | 2048..=10_000_000 |
| `maxOutputTokens` | UInt? | 256..=1_048_576，就是请求里的 `max_tokens` |
| `supportsVision` | Boolean? | 图片识别 |
| `supportsReasoning` | Boolean? | 不填时：给了 `reasoningEfforts` 就按「非空即支持」算 |
| `reasoningEfforts` | List<String>? | 只能是 `low` / `medium` / `high` / `max`，去重后保留原顺序 |
| `defaultReasoningEffort` | String? | `off` / `low` / `medium` / `high` / `max` |
| `disableThinkingCompat` | Boolean? | 关思考兼容（期 C 起生效）：思考挡位为 off 时，在几种「关思考」写法之间试探，并按「地址 + 模型」记住实测可用的那种 |

**`ModelProfileView`**

| 字段 | 说明 |
|---|---|
| `provider`、`model`、`name` | `name` 是显示名，取自预设，没有就用模型名 |
| `contextWindow`、`windowSource` | 窗口和来源（`WindowSource`：`User` / `Upstream` / `Preset` / `Default`），见下面「窗口解析」。`Upstream` 从 FFI 19 起出现（探测记下的上游窗口，§1.19 F） |
| `maxOutputTokens` | 实际发出的 `max_tokens`：有覆写用覆写，否则 4096 |
| `maxOutputLimit` | UInt?：预设或推断给出的模型输出上限，给滑块定上界用；不知道就是 `null` |
| `supportsVision` | 能不能收图片 |
| `supportsReasoning`、`reasoningEfforts`、`defaultReasoningEffort` | 不支持思考时：挡位列表为空，默认挡是 `off` |
| `disableThinkingCompat` | |
| `budgetTokens` | 这个模型每一步实际可用的上下文预算，见下面「有效预算」 |
| `userOverride` | ModelOverride?：用户写过的覆写，编辑器回显用；没写过是 `null` |

**`ContextVitals`**

| 字段 | 说明 |
|---|---|
| `sessionId`、`provider`、`model` | 按哪个模型算的 |
| `estimatedTokens` | 估算出的 token 数，口径见下面「水位口径」 |
| `windowTokens`、`windowSource` | |
| `budgetTokens` | 同 `ModelProfileView.budgetTokens` |
| `usageRatio` | Double：`estimatedTokens / budgetTokens`，上限 1.5。分母是这一步的预算，不是窗口，和回合里触发压缩的水位同一把尺子（FFI 17 起，内核#A-03）；`level`、`canCompact` 都按它判 |
| `level` | `ContextLevel`：`Ok` / `Warn` / `Alert` / `Emergency` |
| `watermarkWarn`、`watermarkAlert`、`watermarkEmergency` | 默认 0.45 / 0.60 / 0.80，期 D 起可以在设置里改 |
| `frameCount` | 参与估算的帧数 |
| `lastCheckpointSeq` | ULong?：最近一个压缩检查点的 seq，没有就是 `null` |
| `calibrated` | 估算有没有用真实 usage 校准过。期 A 恒为 `false`，期 B 起才有 |
| `canCompact` | `level` 到了 `Alert` 及以上。一键「换气」（`compactSession`）期 B 才提供：期 A 只画微条，按钮不显示或置灰 |

**语义（Rust 决定，界面只展示）**

- **窗口解析**：先看用户覆写，再看上游探测到的值（预留），再看内置预设，都没有就按默认 1,048,576。合法范围 2048..=10,000,000。和电脑端 `resolveEffectiveContextWindow` 相同。
- **有效预算**：每一步按当前模型重算。
  - 先算窗口预算：`窗口 × 比例 − 输出预留 − 安全余量`，结果不低于 `min(窗口 × 50%, 4096)`。各项：
    - 比例：默认 0.90，设置里的 `budgetRatio` 可改；
    - 输出预留：`min(窗口 × 15%, maxOutputTokens, 16384)`，窗口 ≥ 512000 时把 16384 换成 32768；报不出 maxOutputTokens 时取 `min(窗口 × 15%, 4096)`；
    - 安全余量：`min(窗口 × 20%, 4096)`。
  - 再和上下文上限取较小值，得到 `budgetTokens`。上限默认 40,000；设置里的 `contextMaxTokens` 可以调高，填 0 就取消上限，只按窗口算。
  - 所以默认配置下，窗口不小于 64K 的模型，`budgetTokens` 都是 40,000；只有小窗口的本地模型才会更低。
  - FFI 17 后对齐电脑端 v2.6.1（使用者 12-10 拍板折中）：比例从 0.80 改成 0.90，输出预留从「窗口 35%」改成上面的封顶规则，这两项和电脑端一致；40,000 的默认上限手机端**保留**，电脑端已经改成默认不封顶。手机用户按 token 付费，默认不封顶风险太大。
  - 老用户的 `config/harness.json`：比例和上限都还是旧默认（0.80 / 40000）时，按没改过处理，比例迁到 0.90，上限不动；和旧默认不一样的，照原样保留。新版本保存设置时会写上 `budgetRev: 2`，之后不再迁移。
- **思考强度**：请求时依次取覆写的 `defaultReasoningEffort`、`selectModel` 选的挡位，和电脑端一致。
- **图片门禁**：由 Rust 判定。
  - `supportsVision` 的来源依次是：覆写；预设声明收 image；按模型名推断（gpt-4o / 4.1 / 5、claude-3 / 4、gemini、qwen-vl、glm-4v）。都不满足就是否。
  - `startTurn` 带了图片而当前模型不支持时，报 `Invalid(code = MODEL_NO_VISION, field = images)`，回合不会开始。
  - 界面要提前用 `modelProfile(当前供应商, 当前模型).supportsVision` 把附件入口置灰，并给出「到模型设置里打开图片识别」的入口。不能只靠捕获异常。
- **轮内思考回传**：
  - 同一回合里，带工具调用的那一步的思考内容，会随后续每一步一起发回给模型：openai 协议写作 `reasoning_content`；anthropic 回传带签名的思考块，gemini 回传 thoughtSignature（期 C 起），没有签名的不回传、不伪造。
  - 换了供应商、模型或思考挡位就清空；新回合不带。
  - 只存在内存里，不落盘，不进导出。界面不用处理。
- **水位口径**（同电脑端 `GET /api/context/vitals`）：从会话里最后一个 summary 帧起，到最后一帧，累加各帧 `text`、`args`、`content`、`message` 的估算 token。估算规则是 UTF-16 长度 ÷ 2.2，向上取整；期 B 换成分段估算加 usage 校准。
  - FFI 17 起（对齐电脑端 v2.6.1 的修复）：分子再加上系统前缀，即人格、手册、索引三块，估算方法同回合的六槽位；分母从窗口改成 `budgetTokens`。
  - 改之前除以窗口：1M 模型在回合里已经压缩了，肺活量只显示约 3%，「换气」按钮基本点不了。改了以后，肺活量和回合用同一把尺子：回合在 `compactWatermark`（默认 0.72）压缩，`Alert` 档（默认 0.60）就能手动换气。
  - 每次现算，手动换气或改设置以后马上反映出来。
  - 电脑端另外多给的 `source`、`historyTokens`、`systemPrefixTokens` 要加字段，列为 FFI 18 候选。
- **刷新时机**：
  - 以下几个时间点各取一次：回合的 `onFinished` 之后、`selectModel` 之后、`setModelOverride` 和 `clearModelOverride` 之后、切换会话时。
  - 回合进行中可以在 `onUsage` 时取。它是同步方法，要在 IO 线程上调。
  - 不要轮询。

### 1.11 换气：检查点压缩（FFI 10）

对齐电脑端 2.5.0 的「线索 × 时间」两段式检查点压缩：
- 第一段由代码按线索和时间切出骨架；
- 第二段可选，由当前模型填写语义，经严格校验后才采用，失败就退回规则版；
- 落盘是 append-only：只追加一个 summary 帧和一个 event 帧，原帧一个字节都不改，可以凭门牌 `v4log:` 回取原文。

| 方法 | 方式 | 抛 | 说明 |
|---|---|---|---|
| `compactSession(sessionId, useModel): CompactReport` | suspend | 抛 | 手动换气，即肺活量微条上的按钮。会话不存在报 `NotFound`；这个会话有回合或 S8 在跑报 `Busy(TURN_ACTIVE)`；整体只读报 `ReadOnly`；调用方协程被取消报 `Cancelled`，什么都不写。帧太少、没有安全切点不算错误，`compacted = false` 并写明原因 |

- `useModel = false`：对应电脑端 `POST /api/context/huanqi` 的纯规则版，原因记为 `manual-lung-huanqi`。不联网，毫秒级。
- `useModel = true`：对应电脑端 `POST /api/harness/compact` 的两段式，原因记为 `manual-compact`。
  - 用当前模型填写，硬超时 25 秒。
  - 超时、失败、输出不合格都退回规则版，并在 `degradeReason` 里写明原因；压缩本身照样完成。
- 两种都是强制压缩：帧不多时也会尽量切。热尾默认保留 12 帧，被压掉的比例按 0.5。

**`CompactReport`**

| 字段 | 说明 |
|---|---|
| `compacted` | 是否真的写了检查点 |
| `reason` | 写了：触发原因（`manual-lung-huanqi` / `manual-compact` / `watermark` / `model-switch` / `overflow-400`）。没写：跳过原因（`below-min-frames` / `no-safe-cut-point`） |
| `summarySeq` | ULong?：检查点（summary 帧）的 seq |
| `coveredFromSeq`、`coveredToSeq` | ULong?：被压缩的范围 |
| `tailStartSeq` | ULong?：原样保留的热尾从哪一帧开始 |
| `compactedFrames`、`keptTailFrames` | UInt |
| `beforeTokens`、`afterTokens`、`savedTokens` | ULong，分段估算口径 |
| `usedModel` | 模型填写有没有被采用 |
| `degradeReason` | String?：想用模型但退回了规则版的原因，如 `timeout`、`invalid-json`、`llm-unavailable` |

**引擎自己会压缩的时候（界面不用调）**
- 回合进行中每一步都会检查水位：校准后的估算 token ÷ 本步预算 ≥ 0.72，或者回合中途换了窗口更小的模型，都会先用两段式压缩，再发请求。原因记为 `watermark` / `model-switch`。
- 服务商回「上下文超长」的 400/413/422 时，强制压缩一次后只重发一次。原因记为 `overflow-400`。重发还失败，就按普通失败结束回合。
- 压缩成功后，轮内思考回传会清空（同 §1.10）。

**界面怎么看到压缩结果**
- 不新增回调。压缩写出的两个帧会出现在 `frames()` 里：
  - `kind = summary`、`subKind = native-checkpoint`：检查点正文，Markdown 风格的纯文本，几百到几千字。建议渲染成可折叠的「检查点」卡片。
  - `kind = event`、`subKind = huanqi-native-compact`：一行说明，例如「[换气检查点压缩] reason=… 压缩 N 帧 …，节省约 M tokens，检查点 seq=K」。
- 压缩之后 `contextVitals` 的 `lastCheckpointSeq` 会变，`estimatedTokens` 会下降。
- 回合 `onFinished` 之后照 §1.10 的时机取一次即可。

**`ContextVitals` 的变化**
- 字段不变。期 B 起 `calibrated` 可能为 `true`：本进程里这个模型已经用真实 usage 校准过估算。
- `canCompact` 的含义不变，表示到了 `Alert` 档，「换气」按钮从这一期开始可以显示。
- 低于 `Alert` 时也允许手动换气；只是电脑端的按钮在这个时候是灰的，建议照做。

### 1.12 换气设置、过程熔断、工具结果折叠、VITAL（FFI 11）

对齐电脑端 2.5.0「灵魂机制 · 换气与自治」设置窗里手机上适用的部分，以及 Harness 的工具摘要和过往回合折叠。

| 方法 | 方式 | 抛 | 说明 |
|---|---|---|---|
| `huanqiSettings(): HuanqiSettings` | 同步 | | 当前设置；没改过时是默认值 |
| `setHuanqiSettings(HuanqiSettings): HuanqiSettings` | 同步 | 抛 | 整包写入，下一步生效，不用重启。任一项越界就整包拒绝，报 `Invalid`，`field` 点名是哪一项；整体只读报 `ReadOnly` |
| `vitals(sessionId?): VitalsView` | 同步 | | VITAL 聚合页。给了会话就带上它的 `ContextVitals`；会话不存在时 `context` 为 `null`，不抛 |
| `toolLogSlice(sessionId, seq, offset, maxChars): ToolLogSlice` | 同步 | 抛 | 按页读一条 `tool_call` / `tool_result` 帧的完整原文，给工具卡片的「展开全文」用。`maxChars` 夹在 1..=16000；会话或帧不存在报 `NotFound`；帧不是工具帧报 `Invalid` |

**`HuanqiSettings`**（括号里是默认值和合法范围；默认值取电脑端 Core `src/config.mjs`，不取桌面设置窗里写的那套，见《功能差距》§4.1）

| 字段 | 说明 |
|---|---|
| `autoCompact` | 回合中水位到了自动压缩、上下文超长时自愈（true） |
| `watermarkWarn` / `watermarkAlert` / `watermarkEmergency` | 肺活量三档水位线（0.45 / 0.60 / 0.80）。每档在 0.10..=1.50 之间，后一档比前一档至少大 0.05 |
| `compactWatermark` | 自动压缩的触发线，按「估算 ÷ 本步预算」算（0.72，0.30..=0.98） |
| `compactRatio` | 每次压掉活跃窗口的比例（0.50，0.20..=0.85）。自动压缩和手动换气都用这个值 |
| `keepTailFrames` | 压缩时原样保留的热尾帧数（12，2..=60） |
| `contextMaxTokens` | 上下文上限，每一步的预算是 `min(它, 按模型窗口算的预算)`（40000，2000..=1000000；FFI 17 起填 0 表示取消上限、只按窗口算）。设置页取消上限或调高时，文案要写清楚：每次请求发出的上下文会变多，流量和费用会跟着上去，回复也可能变慢 |
| `turnFold` | 过往回合的工具结果只留摘要和门牌，当前回合给原文（true） |
| `processGuard` | 过程熔断：思考流里出现大段复读时当场掐断这一步（true） |

**过程熔断**（同电脑端 `process-guard.mjs`）
- 回合流式输出思考时，每多 200 字检查一次最近 800 字的复读程度，超过阈值就当场停止这次请求。
- 停止后落一个 `kind = event`、`subKind = huanqi-break` 的帧。
- 如果开着 `autoCompact`，再用规则版做一次压缩，隔离被污染的这一段。
- 回合以 `TurnOutcome.LoopFused` 结束，不新增枚举值。
- 界面可以把 `LoopFused`、加上最近一帧是 `huanqi-break` 的情况，显示成「已触发换气熔断」。

**工具结果折叠**（`turnFold`）
- 只影响发给模型的内容。帧和 `frames()` 一个字节都不变。
- 过往回合里的工具结果，在报文里换成一行摘要加门牌 `v4log:<会话>#seq=<n>`。模型需要原文时，可以调新工具 `tool_log_read` 取回。
- 当前回合的工具结果照旧给原文；超过 32000 字时照旧保留头尾、中间换成门牌。

**新增给模型用的工具**（界面不用调，会出现在工具卡片里）
- `patch_file`：按「旧片段 → 新片段」改文件，要审批，等级同 `edit_file`。
- `tool_log_read`：按门牌回读工具原文，支持 slice、grep、args 三种方式；单次最多 200 行或 16KB。只读。
- `soul_echo_search`：在手机端的 ECHO 2-gram 索引里搜过往对话。只读。

**`VitalsView`**

| 字段 | 说明 |
|---|---|
| `uptimeSecs` | 引擎打开了多久 |
| `sessions`、`archivedSessions`、`activeTurns` | |
| `context` | ContextVitals?：只有传了 `sessionId`、而且这个会话存在时才有 |
| `huanqi` | HuanqiSettings：当前设置 |
| `autoCompactions`、`manualCompactions`、`guardBreaks` | ULong：本进程里回合中自动压缩、手动换气、过程熔断各成功了几次；进程重启从 0 开始 |
| `autonomyEnabled` | |
| `lastDoctorAt` | String?：最近一次体检的时间（ISO 8601） |
| `doctorFailed`、`doctorWarned`、`doctorPending` | 最近一次体检的计数；没体检过都是 0 |

**`ToolLogSlice`**（偏移和长度都按字符计，不按字节）

| 字段 | 说明 |
|---|---|
| `sessionId`、`seq` | |
| `kind` | `tool_call`（读的是参数 JSON）或 `tool_result`（读的是结果原文） |
| `toolName` | String? |
| `offset` | 这一页从第几个字符开始（超出总长时夹到总长） |
| `text` | 这一页的原文 |
| `totalChars` | ULong：原文总字符数 |
| `nextOffset` | ULong?：下一页从哪里开始；读完了是 `null` |

**类型补充**：`HuanqiSettings` 的 `keepTailFrames` 是 UInt，`contextMaxTokens` 是 ULong，其余比例和水位都是 Double，开关是 Boolean。`VitalsView` 里的 `sessions`、`archivedSessions`、`activeTurns` 和三个体检计数是 UInt，`uptimeSecs` 是 ULong。

**设置窗里不适用、没有放出来的项**
- 退化守门的五项：电脑端用它们监视外部的 DSH 宿主，手机端没有外部宿主（内核#H-30，K5）。
- 更正：`stallThreshold`、`containmentMin` 原来也列在这一条里，判错了。电脑端的换气停滞检测挂在原生回合循环上，不是只看外部宿主（内核#H-14）。FFI 17 起放进设置，见 §1.17 B。
- `autoPatrolMinutes`：在手机上由心跳承担。
- `echoLive.*`、`index.*`、`hmm.*`、`ledger.enabled`、`aurabot.engine`：依赖桌面常驻进程或 QQ 通道。
- 理由见《功能差距》§8。

### 1.13 连接电脑：局域网配对与「电脑上的灵魂」（FFI 13）

App 作为电脑端「手机通道」的客户端。电脑端在 2.5.0 的 `src/chat/mobile.mjs`、`pairing.mjs`、`README.md` 里定义了这条通道，dev 分支上的同名文件和它逐字节相同。

- 电脑上打开「设置 → 手机配对」生成 6 位配对码。
- 手机填上电脑的局域网地址和配对码，换到一个设备凭证。
- 之后就能读电脑上当前会话的最近消息，也能往里发消息；发出的消息会叫醒电脑上的灵魂。

传输层抽象成 `LinkKind`：本节的方法只实现 `Lan`，传 `Remote` 时报明确的错误码。FFI 18 起，`Remote` 是远程灵魂的 ACP 通道，只给 `remoteConnect` 用，见 §1.18。

| 方法 | 方式 | 抛 | 说明 |
|---|---|---|---|
| `linkStatus(): LinkStatus` | 同步 | | 本地记录的配对状态，不联网 |
| `linkPair(LinkTarget, code): LinkStatus` | suspend | 抛 | 配对。成功后凭证进 Keystore，地址和设备信息记在 `config/link.json`（不含凭证）。已经配过的会被替换掉 |
| `linkCheck(): LinkCheck` | suspend | 抛 | 访问一次电脑端的 `/api/status`，看连不连得上、配对还有没有效。没配对时报 `NotConfigured(LINK_NOT_PAIRED)` |
| `linkRecent(after?, before?, limit): LinkRecent` | suspend | 抛 | 读电脑上当前会话的最近消息。`after` 用于增量取新的，`before` 用于往上翻；`limit` 取 1..=200 |
| `linkSend(text): LinkSendResult` | suspend | 抛 | 往电脑上的当前会话发一条消息。`text` 去掉首尾空白后不能为空，最多 8000 字 |
| `linkUnpair()` | 同步 | 抛 | 取消配对：删掉 Keystore 里的凭证和 `config/link.json`。**电脑端那台设备的记录不会自动撤销**，界面要提示「也可以在电脑上 设置 → 手机配对 里撤销这台手机」。整体只读时报 `ReadOnly` |

**记录**

- `LinkKind`：`Lan` / `Remote`。
- `LinkTarget { kind: LinkKind, address: String, url: String? = null, pin: String? = null }`：`url`、`pin` 是 FFI 18 加的，只给 §1.18 用
  - `address` 写成 `IP:端口`，IPv6 写成 `[地址]:端口`，例如 `192.168.1.20:8898`。
  - 只收 IP，不收主机名：不做 DNS，也就没有 DNS 重绑定。
- `LinkStatus`

  | 字段 | 说明 |
  |---|---|
  | `paired: Boolean` | |
  | `kind: LinkKind?` | |
  | `address: String?` | |
  | `deviceId: String?`、`deviceLabel: String?` | 电脑端给这台手机记的 id 和名字 |
  | `pairedAt: String?` | |
  | `needsRepair: Boolean` | 电脑端撤销了这台设备，或者凭证失效、Keystore 解不开。这时要重新配对 |
  | `plaintext: Boolean` | 局域网通道是明文 http，`Lan` 时恒为 `true`。界面必须提示「局域网明文传输，只在自己信得过的网络里用」 |
  | `lastOkAt: String?`、`lastError: String?` | 本进程里最近一次成功的时间、最近一次失败的原因 |

- `LinkCheck { reachable, service: String?, paired: Boolean }`：`paired` 是电脑端当下认不认这个凭证。
- `LinkRecent { session: String?, items: List<LinkItem>, hasMore: Boolean, truncatedHead: Boolean, hint: String? }`
  - `session` 为 `null` 表示电脑上还没有会话，`hint` 里写了原因。
- `LinkItem { seq: ULong, t: ULong, kind: String, text: String, truncated: Boolean, mine: Boolean }`
  - `kind` 是 `user` / `assistant` / `error`。
  - `mine = true` 表示 user 帧。注意：电脑上本人打的字也算 user 帧。
- `LinkSendResult { stored: Boolean, turned: Boolean, turn: String?, seq: ULong?, session: String?, pending: UInt?, hint: String? }`
  - `stored` 表示消息真的写进了电脑上的会话。
  - `turned = false` 表示只存了、没有人会回答，`hint` 里写了原因。
  - `turn` 是 `started` 或 `queued`；`queued` 表示电脑上一轮还在跑，排在后面。

**错误码**（都通过 `SoulException` 报出来）

| 情况 | 异常 | `code` |
|---|---|---|
| 地址写错 | `Invalid(field = address)` | `LINK_ADDRESS_INVALID` |
| 地址不是局域网私有地址（release 构建只收 10/8、172.16/12、192.168/16、IPv6 ULA fc00::/7） | `Invalid(field = address)` | `LINK_ADDRESS_NOT_LAN` |
| 配对码不是 6 位数字 | `Invalid(field = code)` | `INVALID_INPUT` |
| 选了 `Remote` | `Invalid(field = kind)` | `LINK_REMOTE_NOT_IMPLEMENTED` |
| 还没配对 | `NotConfigured` | `LINK_NOT_PAIRED` |
| 电脑端回 `PAIRING_FAILED`（码不对、过期、已用过、试太多次。电脑端故意不分这几种） | `Gate` | `PAIRING_FAILED` |
| 电脑端回 401 `PAIRING_REQUIRED`（这台设备被撤销了）；`linkStatus().needsRepair` 随之变成 `true` | `Gate` | `LINK_UNPAIRED` |
| 电脑端回 421：Host 不在白名单里（地址不是这台电脑本机的网卡地址） | `Gate` | `LINK_HOST_REJECTED` |
| 电脑上没有会话 | `Gate` | `LINK_NO_SESSION` |
| 电脑上排队满了，这条没存 | `Gate` | `LINK_QUEUE_FULL` |
| 电脑端设备文件写不进去 | `Gate` | `LINK_PERSIST_FAILED` |
| 其他非 2xx | `Http(status)` | |
| 连不上或超时 | `Network(phase)` | `AfterSend` 时结果不明。`linkSend` 遇到它**不要自动重发**，同 §3.1 第 3 条 |

**安全约束**（Rust 决定，界面只展示）
- 凭证只在 Keystore 里，不落明文，不进日志、错误文本、导出包，也绝不返回给界面。
- 请求时用 `X-Chat-Token` 头携带凭证，不带 `Origin`，这和电脑端 README 里写的「脚本调用」方式一致。
- debug 构建额外允许回环地址（`127.0.0.0/8`、`::1`），给模拟器转发和测试用；release 构建不收。安卓模拟器访问宿主机的 `10.0.2.2` 本身就是私有地址。
- 只读：`linkPair` 和 `linkUnpair` 要写本地文件，整体只读时报 `ReadOnly`；`linkRecent`、`linkSend`、`linkCheck` 不写本地，照常可用。

### 1.14 反馈 / 提 Issue（FFI 14）

对齐电脑端 2.6 的「反馈 / 提 Issue」（`native/.../github_feedback_ui.rs`、Core 的 `POST /api/github/diagnostics`，见 `src/web/github-collab-http.mjs`）。

手机上没有 `gh`，所以只走一条路：在 Rust 里生成**脱敏后**的预填 Issue 链接，交给浏览器打开，由用户在 GitHub 页面上确认提交。引擎本身不联网，也不替用户提交。

| 方法 | 方式 | 抛 | 说明 |
|---|---|---|---|
| `feedbackDraft(FeedbackInput): FeedbackDraft` | 同步 | 抛 | 生成预览和预填链接。会读盘（最近的体检结果、引擎状态），所以要在 IO 线程上调。标题为空，或标题、正文超长，报 `Invalid` |

**`FeedbackInput`**
- `category: FeedbackCategory`：取值为 `Bug` / `Feature` / `Theme` / `Question`。
- `title: String`：去掉首尾空白后不能为空，最多 200 字。
- `body: String`：最多 20000 字。
- `includeDiagnostics: Boolean`。

**`FeedbackDraft`**

| 字段 | 说明 |
|---|---|
| `title` | 加了前缀的标题，前缀同电脑端：`[Bug]` / `[Feature]` / `[Theme]` / `[Question]`。已脱敏 |
| `body` | 用户写的正文，已脱敏。`includeDiagnostics` 时后面接一段「诊断信息」 |
| `diagnosticsMarkdown` | String?：脱敏后的诊断快照，单独给出来，供界面折叠预览；没勾选时为 `null` |
| `labels` | 同电脑端：bug → `bug, community-report`，feature → `enhancement, community-report`，theme → `theme, community-report`，question → `question, community-report` |
| `blockedSecrets` | UInt：抹掉的密钥条数 |
| `redactedPrivacy` | UInt：抹掉的隐私条数（路径、QQ 号、邮箱等） |
| `verifiedClean` | Boolean：脱敏之后再扫一遍，确认零命中才为 `true` |
| `prefillUrl` | String?：`https://github.com/cyanwell/dsh-agent-soul/issues/new?title=…&body=…&labels=…`（URL 编码在 Rust 里做）。**`verifiedClean = false` 时为 `null`**，界面只给预览，不给打开 |
| `truncated` | Boolean：链接超过长度上限，诊断被截短了；截短时正文末尾会注明「诊断已截短」 |

**脱敏规则**（Rust 决定）
- 密钥：
  - 密钥柜里每一个明文都按字面值匹配，包括供应商 key、TTS key、连接电脑的设备凭证；
  - 加上电脑端 `github-collab-http.mjs` 里的模式：`sk-…`、`AKIA…`、`AIza…`、`xox?-…`、`Bearer …`、`api_key=` / `password:` 这类写成键值的字面量；
  - 命中的一律换成 `[REDACTED_SECRET]`（`Bearer` 这类保留前缀）。
- 隐私：
  - 本机路径，包括数据根、`/data/user/…`、`/storage/emulated/…`、`content://…`，以及电脑端的 `C:\Users\<名字>` 和 `/home/<名字>`；
  - QQ 号，规则同电脑端 `EXTRA_QQ_SCRUBBERS`：`QQ号:`、`群号:`、`[CQ:at,qq=`、`group:` / `private:`、`user_id=` 等；
  - 邮箱。
- 诊断快照里只有这些：
  - App 版本、核心版本、FFI 版本、构建类型；
  - 机型和 Android API、语言。不是安卓（`EngineConfig.androidApi` 为 0，iOS、鸿蒙 NEXT）时，写系统和架构，例如 `系统 ios/aarch64`；
  - 当前供应商 id、协议、模型名，**不含地址和 key**；
  - 整体只读状态码；
  - 最近一次体检的时间、计数和不通过的项 id；
  - 连接电脑的状态（是否配对、最近的错误码，**不含地址**）；
  - 各组件的实现名。
  - **不含任何会话原文、账本内容、自我层。**
- 长度：整条链接最多 7000 个字符（GitHub 新建 Issue 的链接长度有上限）。超了先截诊断，还不够再截用户正文，截过的都在末尾注明。

### 1.15 记忆同步与独立（FFI 15）

手机和电脑**各是一个灵魂**，只交换账本里本机写的 `fact` / `gain` / `loss` / `shelved` 条目。范围是受众为 `self` / `owner` / `public`、场景为 `direct` / `system` 的条目。

SELF、人格、设置、密钥、会话原文、`lead` / `promise` / `persona` / `container` 类条目都不同步；导入进来的条目也不再外传，防止回声。

协议见 `android-port/parity/记忆同步协议.md`（`agent-soul-memsync/v1`）。传输走 §1.13 的配对通道，所以要先连上电脑。

| 方法 | 方式 | 抛 | 说明 |
|---|---|---|---|
| `memorySyncStatus(): MemorySyncStatus` | 同步 | | 本地记录，不联网 |
| `setMemorySyncMode(MemorySyncMode): MemorySyncStatus` | 同步 | 抛 | 默认 `Off`。整体只读时报 `ReadOnly` |
| `memorySyncPreview(): MemorySyncPreview` | suspend | 抛 | 预演一次，**不写入任何东西**。拉取方向只取电脑端的第一页、不落库；推送方向只生成本机的第一页、不发送 |
| `memorySyncRun(maxPages): MemorySyncReport` | suspend | 抛 | 真正执行。每个方向最多走 `maxPages` 页（1..=50）；每拉一页先落库，再推进游标，所以可以断点续传。账本只能追加，同步进来的条目撤不掉，**界面要先展示预览，用户确认后再调用** |
| `memorySyncResetPeer(): MemorySyncStatus` | 同步 | 抛 | 遇到 `MEMSYNC_ORIGIN_CHANGED`，用户在界面上确认「从头对一遍」后调用。它会清掉记下的电脑实例 ID、首行指纹和拉取游标，下次从头拉，重复的行自动跳过（`DUP_CONTENT` 跨来源比较）。整体只读时报 `ReadOnly` |

**记录与枚举**

- `MemorySyncMode`：`Off` / `Pull` / `Push` / `Both`。
- `MemorySyncStatus`

  | 字段 | 说明 |
  |---|---|
  | `mode` | |
  | `instanceId` | 本机实例 ID：32 位十六进制，只读 |
  | `peerInstanceId`、`peerLabel` | String?：拉取过的那台电脑 |
  | `pullAfter` | ULong?：拉取游标，即电脑端的 row |
  | `pulledTotal`、`pushedTotal` | ULong：本机累计 |
  | `lastRunAt`、`lastError` | String? |

- `MemorySyncPreview`
  - `desktopAccept: MemorySyncMode`：电脑端允许的方向。
  - `pull: SyncSide?`、`push: SyncSide?`：本次会走的方向才有。
- `SyncSide`
  - `rows: UInt`：这一页能导入或能发出的条数。
  - `samples: List<SyncSample>`：最多 5 条样例。`SyncSample` 有 `row: ULong`、`entryType: String`、`text: String`（截到 200 字）、`t: String`。
  - `skipped: List<SyncSkip>`：`SyncSkip` 有 `row: ULong`、`reason: String`。
  - `filtered: UInt`、`hasMore: Boolean`。
- `MemorySyncReport`
  - `pulled: UInt`、`pushed: UInt`。
  - `skipped: List<SyncSkip>`：`reason` 的取值有 `SECRET`、`DUP`、`DUP_CONTENT`、`HASH_MISMATCH`、`TYPE`、`AUDIENCE`，以及极少见的 `TOO_LARGE`（单行序列化后超过 48 KB，发送方越过它，免得分页卡死）、`EMPTY`（收到的正文为空）。
  - `pullDone: Boolean`、`pushDone: Boolean`：这个方向是否已经追平。没追平就再调一次。
  - `desktopAccept: MemorySyncMode`。

**错误码**

| 情况 | 异常 | `code` |
|---|---|---|
| 本机模式是 `Off` | `Gate` | `MEMSYNC_DISABLED` |
| 电脑端没开、或者不允许这个方向（`memorySync.accept`，默认关）。开关只在电脑端**网页面板**上，界面提示统一用这句：「用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（/pairing），在「记忆同步」里打开（桌面版的设置里没有这个开关）」 | `Gate` | `MEMSYNC_DESKTOP_DISABLED` |
| 还没连接电脑 | `NotConfigured` | `LINK_NOT_PAIRED` |
| **拉取时**手机发现电脑的实例 ID 或账本首行变了（重装、还原）。不写入任何东西；用户确认后调 `memorySyncResetPeer()`（界面上的「从头对一遍」只对这一种情况有效） | `Gate` | `MEMSYNC_ORIGIN_CHANGED` |
| **推送时**电脑端认为这台手机的账本换了（电脑端回 409 `MEMSYNC_ORIGIN_CHANGED`，手机端改报这个 code 以示区分）。手机上调 `memorySyncResetPeer()` 没用。界面提示统一用这句：「用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（/pairing），在「记忆同步」里点「重置这台手机的同步纪元」，手机上「从头对一遍」没用」 | `Gate` | `MEMSYNC_DESKTOP_EPOCH` |
| 收到的是自己发出的页 | `Gate` | `MEMSYNC_SELF_LOOP` |
| 电脑端发现这台手机换了实例 ID | `Gate` | `MEMSYNC_INSTANCE_MISMATCH` |
| 电脑端的页格式不对 | `Gate` | `MEMSYNC_BAD_PAGE` |
| 电脑端是只读部署，不收推送（403） | `Gate` | `MEMSYNC_READONLY` |
| 电脑端还没有实例 ID（503） | `Gate` | `MEMSYNC_NO_INSTANCE` |
| 电脑端正忙（503），或本机已有一次预演 / 执行在跑。可以稍后重试 | `Busy` | `MEMSYNC_BUSY` |
| 推送的一页超过电脑端的请求体上限（413）。正常不会出现：手机端每页不超过 48 KB | `Invalid(field = page)` | `BODY_TOO_LARGE` |
| 其余 | 同 §1.13 | `LINK_UNPAIRED`、`Network` 等 |

**来源标记**（界面必须展示）

- 同步进来的条目在 `LedgerEntryView` 里 `imported = true`。新增字段 `origin: String?`，值为「来自 <电脑名>」，`legacyLine` 是电脑端的原始行号。
- 灵魂检索过往记忆（`soul_echo_search`）命中这类条目时，结果里也带「来自 <电脑名>」和原始门牌 `墨@<电脑名>:<row>`，不会被当成本机自己写的。

### 1.16 拉取式事件队列与内存密钥加密器（FFI 16）

**为什么要有**：鸿蒙 NEXT 的 ArkTS 只有一个 JS 线程。Rust 在 tokio 线程上同步调 JS 实现的回调（`TurnObserver`、`EngineEvents`，回合里读 key 时的 `SecretCipher`）会直接失败。这一节的三样东西都是 **Rust 实现的**，交给引擎时不经过 JS，App 改成主动拉取。它们和平台无关，iOS、安卓也能用；那两端照旧用回调也可以。

**内存密钥加密器**

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `memoryKeyCipher(dataKey: ByteArray): SecretCipher`（顶层函数） | 同步 | 抛 | 返回一个 Rust 实现的 `SecretCipher`，直接交给 `SoulEngine.open`。`dataKey` 必须正好 32 字节，否则报 `Invalid(code = CIPHER_KEY_LENGTH, field = dataKey)` |

- 算法是 AES-256-GCM（ring）。密文格式和安卓、iOS 的加密器一样：`0x01 | nonce(12 字节) | 密文 | 认证标签(16 字节)`。
- `alias` 作为附加认证数据：用一个别名加密的密文，换个别名解不开。
- 解不开（数据密钥换过、密文被改动、格式不对）报 `CipherError.Failed`。引擎据此把 key 标成「需要重新输入」，和别的平台一致。
- 密钥只在内存里，释放时清零。App 负责保管：首次运行随机生成 32 字节，用 HUKS 包好存起来，每次启动解开后传进来。

**回合事件队列 `TurnEventQueue`**：一个回合一个队列。

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `TurnEventQueue()` | 同步 | — | 新建一个空队列 |
| `observer(): TurnObserver` | 同步 | — | 交给 `startTurn` / `attachObserver` / `resolveInterrupted` / `debugDemoTurn`。返回的观察者把每个回调按到达顺序放进这个队列 |
| `nextBatch(maxItems: UInt, waitMs: ULong): List<TurnEvent>` | 挂起 | — | 队列里有事件就立即取走最多 `maxItems` 条（取值 1..=256，传 0 按 1）；没有就等，直到有事件或 `waitMs` 到了（上限 60000），超时返回空列表。回合已经结束而且全部取完时，立即返回空列表 |
| `isFinished(): Boolean` | 同步 | — | 已经收到 `Finished`（不管取没取走） |
| `droppedAfterFinish(): ULong` | 同步 | — | `Finished` 之后又来、被丢掉的事件数。合同要求恒为 0，用来自检 |

- `TurnEvent` 的 8 个变体和 `TurnObserver` 的 8 个方法一一对应，字段就是方法参数：
  - `State(turnId, state: TurnState)`
  - `Text(turnId, chunk: TextChunk)`
  - `Reasoning(turnId, chunk: TextChunk)`
  - `Tool(turnId, event: ToolEvent)`
  - `AskUser(turnId, request: AskUserRequest)`
  - `Approval(turnId, request: ApprovalRequest)`
  - `Usage(turnId, usage: UsageView)`
  - `Finished(turnId, summary: TurnSummary)`
- 保证：
  - 事件按到达顺序排队，不丢，不限容量（一个回合是有限的）；
  - `Finished` 一定是最后一条，之后再来的事件直接丢掉并计数；
  - 几个调用方同时 `nextBatch` 时，各自拿到的事件不重复。
- 用法：循环调 `nextBatch(64, 1000)`，处理完拿到的事件，直到某一批里出现 `Finished`。`waitMs` 用来让拉取循环定期醒来检查「用户离开了页面」这类条件，不是回合的超时。

**引擎事件队列 `EngineEventQueue`**：一个引擎一个队列。

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `EngineEventQueue()` | 同步 | — | 新建一个空队列 |
| `events(): EngineEvents` | 同步 | — | 传给 `SoulEngine.open(config, cipher, events)` |
| `nextBatch(maxItems: UInt, waitMs: ULong): List<EngineEvent>` | 挂起 | — | 同上。引擎事件没有结束，空列表只表示这段时间里没有事件 |
| `dropped(): ULong` | 同步 | — | 因为队列满而丢掉的事件数 |

- `EngineEvent` 的 7 个变体和 `EngineEvents` 的 7 个方法一一对应：
  - `TurnStarted(brief: TurnBrief)`
  - `TurnFinished(turnId, outcome: TurnOutcome)`
  - `Doctor(report: DoctorReport)`
  - `Heartbeat(outcome: HeartbeatOutcome)`
  - `InboxChanged(unread: UInt)`
  - `ReadOnly(state: ReadOnlyState?)`
  - `Attention(item: AttentionItem)`
  - 变体名用 `Doctor` 而不是 `DoctorReport`：Kotlin 的 sealed class 里，同名的嵌套类会遮住同名的记录类型。
- 容量 256，满了丢最旧的，和安卓 `EngineEventsBridge` 的 `DROP_OLDEST` 同一个思路。界面要的「当前状态」（只读、在跑的回合）以对应的同步方法为准：`readOnlyState()`、`activeTurns()`。

### 1.17 检索、回合控制、用量、还原与洞察（FFI 17）

来源：`android-port/parity/完整性-内核.md` 的 P1 项，加上 `完整性-界面.md` §5 里界面要的接口。

**兼容规则（三端都要遵守）**
- 已有记录新加的字段一律带默认值（`#[uniffi(default)]`），Kotlin / Swift 里原来构造这些记录的代码不用改。
- 例外：**枚举类型的字段写不了默认值**。UniFFI 0.33 只支持数字、字符串、布尔、空列表、`null` 作默认值；枚举字段要写默认值，Kotlin 绑定会生成 `SearchMode()` 这种不合法的代码。所以本节里写成「`= All`」「`= Day`」的枚举字段，构造时都要显式传，等号后面的只是建议值。目前涉及 `EchoQuery.mode`、`UsageRange.groupBy`。
- 已有方法加参数也带默认值。
- 唯一的破坏性变化：`TurnObserver` 新增 `onMemoryRecall`。三端自己实现的观察者都要补上这个方法，用拉取队列的（鸿蒙）多一个 `TurnEvent` 变体。

#### A. 检索与门牌

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `echoSearch(query: EchoQuery): EchoResult` | 挂起 | 抛 | 查会话、账本、书房三个面 |
| `searchSessions(query: String, limit: UInt): EchoResult` | 挂起 | 抛 | 会话正文全文检索。等于 `echoSearch(surfaces = [Sessions], mode = All, fresh = true)` |
| `echoOpen(pointer: String, context: UInt): EchoOpened` | 同步 | 抛 | 打开一个门牌，取回原文和前后文。模型工具 `soul_frame` / `soul_echo_open` 用的是同一套。参数不能叫 `ptr`：UniFFI 生成的底层声明里对象句柄就叫 `ptr`，同名会编译失败（`p17_ffi_names` 守卫测试） |

- `EchoQuery`：
  - `query: String`；
  - `surfaces: List<EchoSurface> = []`，取值 `Sessions` / `Ledger` / `Docs`，空表示全部；
  - `sessionId: String? = null`，给了就只查这个会话；
  - `mode: SearchMode = All`。`All` 要求每个词都命中，`Any` 是部分命中（≥ 0.34）也算；
  - `since: String? = null`、`until: String? = null`：RFC 3339，可以带时区偏移或写 `Z`，例如 `2026-12-02T10:22:33+08:00`，比较前统一换算成 UTC；也认纯日期 `YYYY-MM-DD`，`since` 取当天本地 0 点，`until` 取当天本地 24 点，不含 24 点本身。解析不了报 `Invalid`，`field` 是 `since` 或 `until`。书房没有时间，不受过滤；
  - `kinds: List<String> = []`，按帧类型或账本类型过滤，如 `user`、`assistant`、`fact`；
  - `limit: UInt = 50`，取值 1..=200；
  - `fresh: Boolean = true`，也查还没进索引的最新几帧。
- `EchoResult { hits: List<EchoHit>, indexedUnits: ULong, indexUpdatedAt: String? }`。
- `EchoHit`：
  - `ptr`、`surface`；
  - `sessionId: String?`、`sessionTitle: String?`、`seq: ULong?`、`row: ULong?`；
  - `kind`、`t: String?`（ISO；书房为空）；
  - `snippet: String`：命中处前后截出来，不超过 300 字；
  - `score: Double`、`archived: Boolean`；
  - `origin: String?`：记忆同步来的条目写「来自 <电脑名>」。
- `EchoOpened { ptr, kind: EchoOpenKind, source, archived, segments: List<EchoSegment>, truncated }`：
  - `EchoOpenKind` 取 `Frames` / `Ledger` / `File`；
  - `EchoSegment { ptr, label, text, focus }`，`focus` 为真的是门牌本身指的那一段。
  - 门牌支持 `v4log:<会话>#seq=<n>`、`v4log:<会话>#seq=<a>-<b>`（最多 50 帧）、`墨:<行>`、`file:soul/<路径>:<行>`。
  - `file:` 只能打开书房（`soul/` 下）。
  - `context` 是前后各取几帧或几行，最多 20。截断上限：单段 12000 字、前后文 1500 字、合计 40000 字。
- 错误：门牌格式不对或指向书房以外，报 `Invalid(code = PTR_INVALID, field = ptr)`；不存在报 `NotFound`。
- 删除的会话一律搜不到、打不开。

#### B. 回合控制与设置

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `continueTurn(sessionId: String, maxSteps: UInt? = null): TurnHandle` | 同步 | 抛 | 步数到顶后「继续执行」。见下 |
| `setSessionModel(sessionId: String, selection: ModelSelection?)` | 同步 | 抛 | 这个会话单独用的供应商、模型、思考强度；传 null 恢复跟随全局 |
| `sessionModel(sessionId: String): ModelSelection?` | 同步 | 抛 | |
| `systemPromptPreview(sessionId: String): PromptPreview` | 同步 | 抛 | 现在开回合的话，系统提示会是什么样，不发请求 |
| `huanqiHistory(limit: UInt): List<HuanqiRecord>` | 挂起 | — | 最近的换气 / 压缩 / 熔断记录，跨会话按时间倒序 |

- `UserInput` 加 `maxSteps: UInt? = null`：本回合的步数上限，不填就用设置里的 `maxSteps`。
  - 取值 0..=500。0 表示不封顶，安全上限 500，和设置里的 0 一样，也就是电脑端的「∞ 无限」；大于 500 报 `Invalid(field = maxSteps)`。
- `continueTurn`：
  - 在会话末尾落一条用户帧「请继续完成上一轮没做完的工作。」，带 `continue: true`，再开一个用户回合；
  - 步数上限不传时是 80，同电脑端的「继续执行（+80 步）」；传值时取值规则同 `UserInput.maxSteps`，0 表示不封顶；
  - 会话里有回合在跑报 `Busy(TURN_ACTIVE)`。
- 会话级模型：
  - 存在会话目录里，跟着会话归档、删除；
  - 这个会话的回合（包括自主回合）都用它，窗口和看图门禁也按它算；
  - 供应商没有 key（而且不是免 key 的）报 `NotConfigured(PROVIDER_UNCONFIGURED)`；
  - `SessionSummary` 加 `model: ModelSelection? = null`。
- `HuanqiSettings` 新增字段（括号里是默认值和取值范围，超出范围报 `Invalid`，`field` 是字段名）：
  - `maxSteps`（120；0..=500，0 表示不封顶，但安全上限 500）、`loopRepeatLimit`（4，同现在内核的默认值；2..=50）、`parallelReadOnly`（true）；
  - `budgetRatio`（0.90；0.40..=0.95。对齐电脑端 v2.6.1，以前是 0.80，老配置的迁移见 §1.10「有效预算」）；`contextMaxTokens` 允许填 0，表示只按模型窗口算；
  - `checkpointModelFill`（true）、`checkpointKeepRelational`（true）：检查点让模型提炼；检查点保留陪伴 / 情绪事件，这些事件会随对话发给模型服务；
  - `stallDetect`（true）、`stallThreshold`（3；1..=50）、`containmentMin`（0.85；0.50..=0.99）：换气停滞检测。一步只有推理没有正文，或者推理在复述上一步，算一次停滞；连续到阈值就中断回合。回合要自然结束时这一步还停滞，判「废轮」，自动再走一步，不留空回复；
  - `recallEnabled`（true）、`recallMinScore`（0.60；0.34..=1.0）、`recallDwellTurns`（2；1..=10）、`recallCooldownTurns`（4；0..=50）：主动想起。每个用户回合的第 1 步，拿用户这句话查索引；话题连续停留够 `recallDwellTurns` 轮、最好的一条分数够 `recallMinScore`，就把这一条带门牌放进包尾。同一条在冷却轮数内不重复放。
- `PromptPreview { persona: String, manual: String, index: String, tail: String, approxTokens: ULong }`。
- `HuanqiRecord { sessionId, seq: ULong, t: String, kind: String, detail: String }`。`kind` 取 `auto` / `manual` / `overflow` / `model-switch` / `guard-break` / `stall` / `stall-retry` / `decl`。

#### C. 回合事件

- `TurnObserver` 新增 `onMemoryRecall(turnId: String, recall: MemoryRecall)`：主动想起把一条记忆放进包尾时推一次，在 `onFinished` 之前。
  - `MemoryRecall { ptr, snippet（≤200 字）, score: Double, surface: EchoSurface, origin: String?, sessionId: String?, sessionTitle: String?, t: String? }`：`sessionId`、`sessionTitle` 在命中会话帧时给；`t` 是本地时区 RFC 3339，书房条目为空。界面靠这些在对话页直接显示一条线索，点 `ptr` 用 `echoOpen` 打开。
  - 「主动想起」是 P0（内核#R-27，作者确认电脑端默认会推），默认开启。每个用户回合最多推 1 次，只在第 1 步；自主回合不推。
  - `TurnEvent` 加变体 `MemoryRecall(turnId, recall)`。
- `ToolEvent` 加 `batch: UInt = 0`：同一批并发执行的只读工具共用一个非零批次号；0 表示单独执行。
- `ContextStats` 新加字段，都是可空，默认 null：
  - 六槽位里另外四个：`personaTokens`、`manualTokens`、`indexTokens`、`toolsTokens`（正文、包尾原来就有）；
  - `cacheReadTokens`、`cacheWriteTokens`；
  - `breakReason: String?`：前缀缓存断开的原因，取 `model-switch`、`tools-changed`、`compact`、`persona-changed`、`manual-changed`、`index-changed`、`window-slide`、`trimmed`、`turn-fold`。没断开、第一次请求或判断不了时为 null。
- `UsageView` 加 `cacheWriteTokens: ULong = 0`、`cacheMissTokens: ULong = 0`。
- `FrameView` 加 `reasoning: String? = null`：历史 assistant 帧里存了思考内容就给出来，最多 16000 字。

#### D. 用量与价格

内核把每一次模型请求记一行，存在 `hub/usage/requests-<年-月>.jsonl`。字段：时间、会话、回合、发起方、供应商、模型、各项 token、耗时、成败、错误码。不记提示词和回复正文。

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `usageOverview(range: UsageRange): UsageOverview` | 挂起 | 抛 | 按天 / 模型 / 供应商 / 会话 / 发起方汇总 |
| `requestEvents(query: RequestQuery): List<RequestEvent>` | 挂起 | 抛 | 最近的请求明细，按时间倒序 |
| `pricing(): List<ModelPrice>` | 同步 | — | 内置价目加用户自定义，用户的优先。内置价目目前是空表，和电脑端 `pricing.mjs` 一样，不编造价格；界面要引导用户从用过的模型添加 |
| `setPricing(prices: List<ModelPrice>)` | 同步 | 抛 | 整表替换用户自定义的价目（内置的删不掉，只能覆盖） |
| `spendSummary(): SpendSummary` | 挂起 | — | 今天、本月 |

- `UsageRange { since: String? = null, until: String? = null, groupBy: UsageGroup = Day }`：
  - `since` / `until` 是本地日期 `YYYY-MM-DD`，闭区间；
  - `UsageGroup` 取 `Day` / `Model` / `Provider` / `Session` / `Origin`。
- `UsageOverview { totals: UsageTotals, rows: List<UsageRow>, currency: String?, unpricedRequests: ULong }`：
  - `currency` 混了币种或没有价目时为 null；
  - `UsageRow { key, label, totals }`。`key` 和 `label` 按分组：
    - `Day`：都是 `YYYY-MM-DD`；
    - `Model`：`key` 是 `<供应商 id>/<模型>`，按第一个 `/` 拆（供应商 id 里没有 `/`，模型名里可能有）；`label` 是模型名；
    - `Provider`：`key` 是供应商 id，`label` 是显示名；
    - `Session`：`key` 是会话 id，`label` 是标题，没有标题时用 id 前 8 位；
    - `Origin`：`key` 是发起方代码，`label` 是中文；
  - `UsageTotals { requests, failures, promptTokens, completionTokens, cachedTokens, cacheWriteTokens, reasoningTokens, cost: Double? }`。
- `RequestQuery { limit: UInt = 100（≤500）, sessionId: String? = null, failedOnly: Boolean = false, before: String? = null }`。`before` 表示严格早于（`t < before`），翻页时传上一页最后一条的 `t`。
- `RequestEvent`：`t, sessionId, turnId, origin: TurnOrigin, provider, model, promptTokens, completionTokens, cachedTokens, cacheWriteTokens, reasoningTokens, latencyMs: ULong, ok: Boolean, errorCode: String?, cost: Double?`。`t` 是 RFC 3339，精确到毫秒。
- `setPricing` 报 `Invalid` 时，`field` 写成 `prices[<下标>].<字段>`，下标从 0 开始，例如 `prices[2].inputPerM`。
- `ModelPrice`：
  - `provider`、`model`（末尾可以带 `*` 表示前缀匹配）、`currency`（`CNY` / `USD`）；
  - `inputPerM`、`outputPerM`、`cachedInputPerM: Double? = null`、`cacheWritePerM: Double? = null`：都是每百万 token 的价格；
  - `source: PriceSource`，取 `Preset` / `User`，`setPricing` 时忽略。
- `SpendSummary { today: UsageTotals, month: UsageTotals, currency: String? }`。

#### E. 导出与还原

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `exportBundle(label: String? = null): ExportReport` | 挂起 | 抛 | 原有方法加参数。包里多一份 `manifest.json`，列出每个文件的 sha256 |
| `arkVerify(path: String): ArkVerifyReport` | 挂起 | 抛 | 只读检查一个待还原的文件 |
| `arkRestore(path: String, dryRun: Boolean): ArkRestoreReport` | 挂起 | 抛 | 还原，见下 |

- `path` 是 App 复制进缓存目录的文件，安卓走 SAF，iOS 走文件选择器。约定放在 `<cacheDir>/agentsoul/ark-import/`，保留原扩展名；内核不限定目录，也不删这个文件，由 App 清理。
- `BundleKind` 只按内容判断，不看扩展名。本 App 的导出包是 tar，按 ustar 头认；方舟文件按「每行都能解析成账本条目的 JSONL」认。
- `ExportReport` 加 `manifestSha256: String = ""`。
- 认得两种文件（`BundleKind`）：
  - `MobileExport`：本 App 导出的包；
  - `DesktopLedgerJsonl`：电脑端方舟里的 `mo-ledger.jsonl`；
  - 其余一律是 `Unknown`。
- `ArkVerifyReport { kind, ok, label: String?, createdAt: String?, files: UInt, bytes: ULong, ledgerRows: ULong, sessions: UInt, manifestOk: Boolean?, problems: List<String>, blocked: List<SecretFinding> }`。
- `ArkRestoreReport { kind, dryRun, importedRows: ULong, skippedRows: ULong, restoredFiles: UInt, restartRequired: Boolean, backupPath: String?, problems: List<String> }`。
- 还原规则：
  - **`DesktopLedgerJsonl`**：当场按导入批次并进账本，只追加，同一个文件导第二次什么都不写。导入行不参与主导和承诺的判定。不用重启。
  - **`MobileExport`**：先校验（清单、路径、密钥扫描），再解到暂存区，返回 `restartRequired = true`。App 关掉引擎再打开，打开时先把现有数据根整个挪到备份目录（`backupPath`），再换上暂存区。
    - 本机的 `config/` 整个保留：供应商、密钥、实例 ID、连接电脑都跟设备走，不跟包走。
    - 换机还原后，API Key 要重新输入。
    - 账本是整个换掉，不是逐行导入，所以 `importedRows` 恒为 0，看 `restoredFiles`。
    - 暂存区在数据根旁边的 `<数据根>.restore-pending/`，解包时逐个文件核对 sha256，写完才放完成标记。换根中途出错会退回旧根；进程被杀，下次打开会接着换完。
    - 打开引擎时换根的结果写在 `BootstrapReport.restoreNote: String? = null`（FFI 17 新字段）。换了根，或者暂缓、失败，这里都有一句给人看的话；没有待换的就是 null。
    - 旧数据挪进备份目录（`backupPath`）后不会自动清理，界面可以提示用户确认没问题后删掉。
  - `dryRun = true` 只校验、只统计，一个字节都不写。
  - 整体只读时报 `ReadOnly`。

#### F. 账本与洞察

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `ledgerStats(): LedgerStats` | 同步 | — | 账本统计和未结事项 |
| `diaryList(): List<DiaryEntry>` | 同步 | — | 书房 `50-日记/` 下的日记 |
| `diaryRead(name: String): String` | 同步 | 抛 | 只收纯文件名加 `.md`，别的报 `Invalid(field = name)` |
| `continuityPreview(arm: ContinuityArm): ContinuityPreview` | 同步 | 抛 | 装填前先看看会续上什么，不装填 |
| `continuityHistory(limit: UInt): List<ContinuityRecord>` | 同步 | — | 装填、消费、撤销的记录 |
| `autonomyStatus(): AutonomyStatus` | 同步 | — | 现在会不会主动找你、为什么 |
| `todos(sessionId: String): List<TodoItem>` | 同步 | 抛 | 这个会话的待办清单（模型用 `todo_write` 写的） |
| `layersStatus(): List<LayerStatus>` | 同步 | — | 六层的健康状况 |
| `selfBudget(): SelfBudget` | 同步 | — | SELF 各块用了多少字节 |
| `storageUsage(): StorageUsage` | 挂起 | — | 数据目录各部分占用 |
| `sessionDiagnose(sessionId: String?, kind: DiagKind?, limit: UInt): List<DiagFinding>` | 挂起 | 抛 | 回看会话，找绕圈、空转、重复、重影 |

- `LedgerQuery` 加 `entryType: String? = null`、`keyword: String? = null`。关键字不分大小写，匹配正文、感受、引用和写入者。
  - 过滤时 `afterRow` 仍然是账本行号，不是过滤结果里的偏移量：只返回行号大于 `afterRow` 的匹配行，按行号升序；
  - `limit` 按匹配行算；
  - `LedgerPage.total` 仍是整本账本的行数，不受过滤影响；`hasMore` 表示最后一条之后还有没有匹配行。
- `LedgerStats { total, local, imported, byType: List<TypeCount>, firstT: String?, lastT: String?, openPromises: UInt, openShelved: UInt, staleOpen: UInt, currentLeadRow: ULong? }`：
  - `TypeCount { entryType, count }`；
  - `staleOpen` 是放了 7 天以上还没结的承诺和搁置。
- `DiaryEntry { name, title, modifiedAt: String, bytes: ULong }`。
- `ContinuityPreview { mode, sessionId: String?, text: String, chars: UInt }`。
- `ContinuityRecord { at, action, mode: String?, sessionId: String?, chars: UInt }`。`action` 取 `armed` / `consumed` / `disarmed` / `expired`。装填（`armed`）时还不知道会被哪个会话消费，`sessionId` 为 null。
- `AutonomyStatus { enabled, decision: String, reason: String, runsToday: UInt, dailyBudget: UInt, lastAttemptAt: String?, lastSuccessAt: String?, targetSession: String? }`：
  - `decision` 是判定码，取 `READY`、`DISABLED`、`NO_CHANNEL`（供应商没配好）、`NO_TARGET`、`NO_ACTIVITY`（拿不到目标会话的活动时间）、`USER_PRESENT`（人还在，静默不到阈值）、`WARMUP`、`BUDGET_EXHAUSTED`、`QUIET_HOURS`、`BACKOFF`、`READ_ONLY`、`TARGET_BUSY`（目标会话有回合在跑）。界面遇到不认识的码，就照原样显示 `reason`；
  - 不看 App 在不在前台：前台时心跳本来就不触发自主，界面自己知道在不在前台；
  - `reason` 是给人看的一句话。
- `TodoItem { content, status, activeForm: String? }`。
- `LayerStatus { id, name, health: CheckStatus, summary: String, checks: List<String>, authority: List<String> }`。`health` 取自最近一次体检，没体检过是 `Pending`；一层里取最差的那项，`Pending` 和 `Info` 不往下拉。
- `SelfBudget { limitBytes: ULong, totalBytes: ULong, over: Boolean, parts: List<BudgetPart> }`，`BudgetPart { name, bytes }`。
- `StorageUsage { totalBytes, freeBytes: ULong?, parts: List<StoragePart> }`：
  - `StoragePart { name, bytes, files, complete }`。除了数据目录的各个子目录，还有 `workspace`（工作区）和 `other`（没归类的）两部分；
  - 每部分最多数 20 万个文件，超了 `complete = false`。
- `DiagKind` 取 `Spin` / `Empty` / `Repeat` / `Dup`。
- `DiagFinding { sessionId, kind, fromSeq, toSeq, ptr, summary, score, count: UInt, sample: String?, alive: Boolean? }`：
  - `ptr` 是范围门牌，用 `echoOpen` 打开；
  - `count` 是涉及几次（绕圈、空转、重复的条数，重影多写的帧数）；
  - `sample` 是样本：绕圈给调用指纹，重复给文本指纹，其他类型为 null；
  - `alive` 只有 `Dup` 有，表示最近 30 分钟内还在发生，其他类型一律为 null。
- `sessionDiagnose` 的 `sessionId`：为空时取最近更新的会话；给了就先按完整 id 找（活动区、归档区都行），再按片段找，片段只认能唯一对上的一个。找不到报 `NotFound`。`limit` 夹在 1..=100。只读，不写任何东西。和模型工具 `soul_diagnose` 用同一套判据（dshgo 移植的 `soul_core::diagnose`）。
- `VitalsView` 加 `indexUnits: ULong = 0`、`indexUpdatedAt: String? = null`、`stallBreaks: ULong = 0`、`recallPushes: ULong = 0`。

#### G. 供应商

- `ProviderInput` 加：
  - `temperature: Double? = null`，取值 0..=2，不填用 0.7；
  - `authStyle: String? = null`，取值 `auto` / `bearer` / `x-api-key` / `both` / `api-key` / `query` / `none`，不填按协议默认。gemini 协议下选 `bearer` / `x-api-key` / `both` 时，仍按 gemini 的规矩发 `x-goog-api-key`。`query` 方式出错时，报错文本里不带 key。
- `ProviderView` 加 `temperature: Double?`、`authStyle: String`。

#### H. 引擎生命周期

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `shutdown(timeoutMs: UInt = 3000): ShutdownReport` | 同步，最多阻塞 `timeoutMs` 再加一点 | — | 可靠地关掉引擎。方舟还原以后 `restartRequired = true`，App 就是靠它关掉引擎再重新打开 |

- 用途：只调 `close()`（或者丢掉引用）的话，心跳、回合、记忆同步、连接电脑、压缩守卫这些后台任务各自还持有引擎，要等它们都结束，数据根才会放开。在那之前再 `open` 同一个数据根，会报 `Busy(ENGINE_OPEN)`，什么时候能打开说不准。
- 语义：
  - **幂等**：第二次及以后直接返回，`ShutdownReport` 全是零值。
  - **调用后旧对象作废**：旧对象上除 `shutdown` 以外的方法，会抛错的一律报 `Busy(code = ENGINE_CLOSED)`。
    - 不抛错的方法分两种。只读的（列表、设置、状态之类）照常返回关闭那一刻盘上的内容，不写任何东西。有副作用的不再动手：`heartbeat` 返回 `skipped`（「引擎已经关闭」），`noteUserActivity` 不再落盘。
    - 旧的 `TurnHandle`：它的回合在关闭时已经结束，所以 `steer` / `answer` 之类报 `NotFound`（回合已结束）。
    - `TurnEventQueue`、`EngineEventQueue`：里面剩下的事件还能取完，之后不会再有新事件。
  - **在跑的回合一律取消**，用户回合和自主回合都算。observer 照常收到 `onFinished`，`outcome` 为取消，回合帧照常收尾。心跳、记忆同步、连接电脑、手动换气一并取消。
  - **派发线程**先把已经排队的回调发完（含上面那些 `onFinished`），再停下。之后 `EngineEvents` 不再回调。
  - 在 `timeoutMs` 内等后台任务收尾。超时就强行放下，`forced = true`，没写完的那一步按「中断」处理，下次打开会出现在待续跑里。
  - **返回前同步做完**：放掉单写锁，把数据根从本进程的已打开表里撤掉。`shutdown` 一返回，同一个数据根就能立刻 `open` 成功。
  - 方舟暂存区换根照原设计，留在下一次 `open` 里做。
- `ShutdownReport { cancelledTurns: UInt, forced: Boolean }`。
  - 关的时候会冻结会话和账本的写入，之后漏网的后台写一律失败，不会和新打开的引擎抢着写。
  - `forced` 是估计值：时限内回合没收尾、派发队列没发完，或者关运行时用满了剩余时间，都算 `true`。
- 不要在主线程上调用。Kotlin 放在 `Dispatchers.IO`，Swift 放在后台 Task。鸿蒙只有一个 JS 线程，会阻塞最多 `timeoutMs`，重启流程里先显示等待界面。
- 包装层：SoulCore 的 `SoulHost.restart()` 先 `shutdown`，再用原来的配置 `open`；安卓的 `EngineHolder.restartEngine()` 由主会话写。

#### 这一版不做的（来自界面 §5）

- 主题商店：社区主题做不做、大资源怎么分发，要使用者定（K9）。
- `inboxDecide`：收件箱的判定语义要使用者先定。
- 远程 MCP：等使用者定。
- `onTodo` 回调：`todos(sessionId)` 够用，回合结束后拉一次即可。
- `HuanqiSettings.maxFrames` / `windowTokens`：电脑端这两个只是砚台面板估算用的参数，手机按实际模型窗口算，不需要。

### 1.18 远程灵魂（ACP）（FFI 18）

来源：dshgo 的 `android-port/parity/ACP-契约草案.md`，以及 `ACP与Agents-Anywhere解析.md` §6（审批）、§7（两种模式）。内核在 `soul_llm::acp`。

App 作为 ACP（Agent Client Protocol v1）客户端，经 WebSocket 连到电脑上的 soul，手机只当界面。灵魂、模型、费用、工具都在电脑那边。这一期能做到：
- 列出电脑上的会话、开新会话、载入历史；
- 发回合、收流式更新、答审批和提问、取消；
- 读、改会话的配置项（模型、思考档位）。

**和 §1.13 的关系**：只加不改。

- `linkPair` / `linkRecent` / `linkSend` 照旧，留给还没有 ACP 端点的电脑端。
- 配对照旧走 `Lan`：远程灵魂复用 `linkPair` 换来的设备凭证，自己不配对。
- `LinkKind.Remote` 从「预留」改成 **ACP 通道**，只给 `remoteConnect` 用。`link*` 方法传 `Remote` 仍然报 `LINK_REMOTE_NOT_IMPLEMENTED`，意思是「这个方法不走 ACP 通道」。

**兼容规则**：新加的记录字段都带默认值，`LinkTarget` 原来的构造代码不用改。唯一要三端补的，是自己实现 `RemoteObserver` 的那一端（新接口，不影响旧代码）。

#### A. 连接

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `remoteConnect(target: LinkTarget, observer: RemoteObserver, auth: RemoteAuth? = null): RemoteInfo` | 挂起 | 抛 | 连上并握手（`initialize`，协议 v1）。已连着或正在连的，先断开旧的，旧观察者之后不再收到回调。成功后引擎负责断线重连，见 F 节。`auth` 见下，不填用默认 |
| `remoteDisconnect()` | 同步 | — | 断开，并停掉自动重连。幂等。电脑上在跑的回合照常跑完，下次连上后用 `remoteLoad` 看结果 |
| `remoteStatus(): RemoteStatus` | 同步 | — | 当前连接状态，不联网 |
| `remoteForget()` | 同步 | — | 忘掉记下的远程地址：`config/link.json` 里的地址、`pin`、`auth` 三项。连着的先断开。幂等，不抛错。不动配对、设备凭证，也不动 `remoteSetToken` 存的凭证；整体只读时只清内存里的，什么都不写。`linkUnpair` 照旧会连同清掉 |
| `remoteSetToken(token: String?)` | 同步 | 抛 | 存一个 ACP 专用凭证，给 `auth.source = "acp-token"` 用；传 null 清掉。明文只经过这一次调用，同 `setApiKey`。整体只读时报 `ReadOnly` |

- `LinkTarget` 加两个字段：
  - `url: String? = null`：`Remote` 必填，`address` 这时不用（传空串）。
    - 局域网写 `ws://IP:端口/api/acp/ws`：主机只收局域网私有 IP，规则同 §1.13 的 `address`。
    - 隧道写 `wss://主机名/api/acp/ws`。
    - 路径照电脑端的端点写。电脑端适配器默认是 `/api/acp/ws`，界面拼地址时默认用它，用户可以改。
    - 不许带用户名密码、查询串、片段，凭证绝不进 URL。`http(s)://`（Streamable HTTP）这一期还不支持。
  - `pin: String? = null`：服务器证书公钥（SPKI）的 SHA-256，base64 编码，可以带 `sha256/` 前缀。`ws` 时必须为空。
    - 给了 `pin`：只认这个公钥，不再信系统根证书；
    - 没给：照常校验证书链（内置的公共根证书）和主机名。
    - `wss` 不强制 `pin`：Cloudflare Tunnel、Tailscale 这类隧道用公共 CA 签的证书，还会定期换，强制钉住的话一换证书就连不上。自签证书过不了公共根，自然只能给 `pin`。
- 鉴权 `RemoteAuth`：凭证只放在 WebSocket 升级请求的一个头里。电脑端适配器的方向是 Bearer Token，细节还可能变，所以头名、前缀和取值来源都做成可配置，不写死：
  - `header: String = "Authorization"`：头名。不能是 `Host`、`Origin`、`Connection`、`Upgrade`、`Content-Length`，也不能以 `Sec-WebSocket-` 开头。
  - `prefix: String = "Bearer "`：放在凭证前面的前缀。最多 32 个字符，只能是可见 ASCII 和空格。
  - 备选：电脑端要是沿用手机通道的做法，传 `header = "X-Chat-Token"`、`prefix = ""`。
  - `source: String = "device-token"`：凭证从哪来。
    - `device-token`：`linkPair` 换来的设备凭证，和 §1.13 一样；
    - `acp-token`：`remoteSetToken` 存的专用凭证；
    - `none`：不带凭证，只用于 debug 构建连本机测试。
  - 不合规报 `Invalid(REMOTE_AUTH_INVALID, header / prefix / source)`。选了 `acp-token` 但没存过，报 `NotConfigured(REMOTE_TOKEN_MISSING)`；`release` 构建选 `none` 报 `Invalid(REMOTE_AUTH_INVALID, source)`。
  - 凭证绝不放进 URL 查询串，免得进日志。
  - 连上后，`auth` 的三个字段跟地址一起记下（不含凭证），重连时照用。
  - 电脑端的格式定了以后，界面只需要改传进来的 `auth`，接口不变。
- 握手时手机不声明 `fs`、`terminal` 能力，所以电脑上的 agent 读不了手机的文件，也开不了手机的终端；声明支持 `form`、`url` 两种提问。
- 传输（照 ACP 传输 RFD）：
  - 只发文本帧，一帧一条消息，不发 JSON 数组批量。
  - 升级请求不带 `Origin`。
  - 服务器设的 cookie 收下、在本次连接里回传，只放内存，断开就清，隧道和负载均衡靠它做粘性会话。
  - 每 20 秒发一次 WS ping，连续两次没回音就当断线（隧道后面常见半开连接）。
- 成功后，`url`、`pin` 和 `auth` 的三个字段记进 `config/link.json`（不含凭证），`remoteStatus().url` 下次还能拿到。整体只读时不记，连接照常建立。
- `RemoteInfo`：
  - `agentName: String`、`agentTitle: String?`、`agentVersion: String`、`protocolVersion: UShort`；
  - `loadSession: Boolean`、`listSessions: Boolean`、`resume: Boolean`、`images: Boolean`：对方声明的能力。`resume`（`session/resume`，v1 已稳定）只接回会话、不回放；
  - `ext: RemoteExt?`：对方在 `agentCapabilities._meta["dev.agentsoul/ext"]` 里声明的自家扩展。为空表示第三方 agent 或旧版电脑端，F 节的增量补拉也就用不了。
- `RemoteExt { version: UInt, methods: List<String>, notifications: List<String> }`。
- `RemoteStatus`：

  | 字段 | 说明 |
  |---|---|
  | `state: RemoteState` | `Disconnected` / `Connecting` / `Connected` / `Reconnecting` / `Paused`（切到后台断开了，回前台会自动重连） |
  | `url: String?` | 最近一次成功连上的地址 |
  | `plaintext: Boolean` | `ws://` 为 `true`。界面照 §1.13 提示「局域网明文传输，只在自己信得过的网络里用」 |
  | `protection: RemoteProtection?` | 当前地址的保护等级，没有地址时为 null。界面要常驻标清楚：`Plaintext`（ws，只限局域网，明文）/ `PublicCa`（wss，公共证书）/ `Pinned`（wss，已钉证书） |
  | `agentName: String?`、`agentVersion: String?` | 连上时才有 |
  | `lastOkAt: String?` | 本进程里最近一次连上的时间 |
  | `errorCode: String?`、`errorDetail: String?` | 最近一次断开或失败的原因，码见 G 节；连上后清空 |
  | `retryInMs: ULong?` | `Reconnecting` 时，下一次重试还要等多久 |
  | `currentSessionId: String?` | 「当前会话」（F 节），重连后引擎恢复的就是它 |

#### B. 会话

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `remoteSessions(cursor: String? = null): RemoteSessionPage` | 挂起 | 抛 | 电脑上的会话（`session/list`），一页多少由电脑端定。对方没声明 `list` 时报 `Gate(ACP_UNSUPPORTED)` |
| `remoteNewSession(cwd: String? = null): RemoteSessionInfo` | 挂起 | 抛 | 开新会话（`session/new`），它也就成了「当前会话」（见 F 节）。`cwd` 不填时用对方握手时在扩展声明里给的 `agentCapabilities._meta["dev.agentsoul/ext"].defaultCwd`；对方也没给的话，报 `Invalid(REMOTE_CWD_REQUIRED, cwd)`，界面可以拿 `remoteSessions` 里某个会话的 `cwd` 来填 |
| `remoteLoad(sessionId: String, afterSeq: ULong? = null): RemoteLoadResult` | 挂起 | 抛 | 载入历史（`session/load`），它也就成了「当前会话」。回放的历史先经 `onItem` 到达，全部到齐后才返回。见下 |

- `RemoteSessionPage { items: List<RemoteSessionInfo>, nextCursor: String? }`。
- `RemoteSessionInfo { sessionId, cwd: String, title: String?, updatedAt: String? }`：`updatedAt` 是电脑端给的 ISO 8601 原文。
- `remoteLoad`：
  - `afterSeq`：只要电脑端会话里这一帧之后的。界面有缓存时，传缓存里最大的 `RemoteItem.seq`。
  - 只有对方声明了扩展（`RemoteInfo.ext != null`）时才按 `afterSeq` 增量回放。否则（第三方 agent、旧版电脑端）对方会整份回放，引擎就先发 `onReset(sessionId)`，界面清空这个会话的时间线，再接收回放。
  - 不传 `afterSeq` 也会先发 `onReset`。
  - `RemoteLoadResult { reset: Boolean, items: UInt }`：`reset` 表示这次发过 `onReset`，`items` 是这次回放触到的时间线项数。
  - 对方没声明 `loadSession`、但声明了 `resume`：改发 `session/resume`，只接回会话、不回放历史，返回 `items = 0`。两个都没声明时报 `Gate(ACP_UNSUPPORTED)`：这样的 agent 只能看本次连接里开的会话。
  - 会话不存在报 `NotFound`。同一个会话已经有一次载入在进行，报 `Busy(REMOTE_BUSY)`。
  - 规范要求载入时带 `cwd`：引擎用这次连接里 `remoteSessions`、`remoteNewSession` 见过的这个会话的 `cwd`，没见过就用 `defaultCwd`，都没有报 `Invalid(REMOTE_CWD_REQUIRED, sessionId)`，界面先调一次 `remoteSessions` 再载入。

#### C. 回合

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `remotePrompt(sessionId: String, input: UserInput, requestId: String)` | 挂起 | 抛 | 发一轮（`session/prompt`），**发出即返回**。过程和结果都走观察者，最后以 `onTurnEnded` 收尾。这个会话也成了「当前会话」 |
| `remoteCancel(sessionId: String)` | 挂起 | 抛 | 停下这个会话的回合（`session/cancel`），这个会话挂着的审批、提问一并按「取消」答掉，界面收到 `onRequestWithdrawn`。之后照旧等 `onTurnEnded`，`stopReason = cancelled` |
| `remoteAnswerPermission(requestKey: String, allow: Boolean): Boolean` | 同步 | — | 答审批，见 E 节 |
| `remoteAnswerElicitation(requestKey: String, action: ElicitationAction, contentJson: String? = null): Boolean` | 同步 | 抛 | 答提问，见 E 节 |

- `remotePrompt`：
  - `input.text` 去掉首尾空白后不能为空，否则报 `Invalid(INVALID_INPUT, text)`。
  - 这一期只发文字。`input.images` 不为空时报 `Invalid(REMOTE_NO_IMAGES, images)`。`input.maxSteps` 不用，步数由电脑端定。
  - `requestId`：由 App 生成，1..=64 个字符，只能是字母、数字、`-`、`_`，否则报 `Invalid(INVALID_INPUT, requestId)`。
    - 它放在 `_meta["dev.agentsoul/requestId"]` 里，电脑端据此去重（v1 没有幂等键）。
    - 用户手动「重发」同一条消息时，用同一个 `requestId`。
    - 对方没声明扩展（`RemoteInfo.ext == null`）时，电脑端不一定认 `requestId`。这时手动重发前，界面要先提示「可能会重复发送」。
  - **发出后结果不明（断线、超时）时绝不自动重发**，同 §3.1 第 3 条。
  - 引擎先在时间线里插一条用户消息（`onItem`，`kind = User`），再发出去。电脑端回放这条消息时会带上同一个 `requestId`，引擎把两者认作同一项，不会出现两条。
  - 同一个会话里，这台手机发出的上一轮还没收尾时，报 `Busy(TURN_ACTIVE)`。电脑本机发起的回合引擎不知道，不拦，由电脑端决定排队还是拒绝。
  - 没连上报 `Gate(ACP_CLOSED)`：**不会**落回本机灵魂去回答（H 节）。
- `onTurnEnded` 收到 `RemoteTurnEnd`：
  - `sessionId`、`requestId`；
  - `stopReason: String?`：`end_turn` / `max_tokens` / `max_turn_requests` / `refusal` / `cancelled`，以后新增的原样给；
  - `error: ErrorView?`：码见 G 节；
  - `unconfirmed: Boolean`：请求已经发出，但连接断了或超时，结果不明。回合可能还在电脑上跑，界面提示「已发出，结果不明，重连后看结果」，不要自动重发。

#### D. 配置项（模型、思考档位）

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `remoteConfig(sessionId: String): RemoteConfig?` | 同步 | — | 这个会话最新的配置项。来自开新会话、载入的结果和电脑端的推送，按收到的先后合并。还不知道时为 null |
| `remoteSetConfig(sessionId: String, configId: String, value: String): RemoteConfig` | 挂起 | 抛 | 设一个配置项，返回设完以后的整份配置 |

- `RemoteConfig`：
  - `options: List<RemoteConfigOption>`；
  - `modelOptionId: String?`：哪一项是模型，没有为 null；
  - `thoughtLevelOptionId: String?`：哪一项是思考档位，没有为 null；
  - `mode: String?`：电脑端会话的当前模式名。FFI 19 起可以用 `remoteSetMode` 切，规则见 §1.19 D。
- `RemoteConfigOption { id, name, description: String?, category: String?, kind: String, current: String, choices: List<RemoteChoice> }`：
  - `kind` 取 `select` 或 `boolean`；
  - `boolean` 时，`current` 是 `"true"` / `"false"`，`choices` 为空。
- `RemoteChoice { value, name, description: String?, group: String? }`：`group` 是分组名，选项没分组时为 null。
- 设值**绝不发列表外的值**：值不在 `choices` 里、类型对不上、不认识 `configId`，都报 `Invalid(ACP_INVALID, value 或 configId)`，什么都不发。
- 电脑端推来新配置时，观察者收到 `onConfig(sessionId, config)`。

#### E. 远程回合的审批与提问（解析 §6）

审批卡片：`onPermission(sessionId, request: RemotePermission)`。

- `RemotePermission`：
  - `requestKey: String`：界面原样带回，不要解析；
  - `title: String`：要做的动作，来自工具调用的标题；
  - `toolKind: String?`：`read` / `edit` / `delete` / `move` / `search` / `execute` / `think` / `fetch` / `other`；
  - `toolKey: String?`：对应时间线里那一项工具调用的 `key`，界面可以据此高亮；
  - `level: String?`：`L1` / `L2` / `L3`，来自 `_meta["dev.agentsoul/level"]`，第三方 agent 不给；
  - `canAllow: Boolean`：对方给了「允许一次」（`allow_once`）才为 true；
  - `canReject: Boolean`：对方给了「拒绝一次」（`reject_once`）才为 true。
- `remoteAnswerPermission(requestKey, allow)`：
  - **手机只给「允许一次 / 拒绝」**：`allow = true` 选对方的「允许一次」，`allow = false` 选「拒绝一次」。
  - 对方没给「拒绝一次」（`canReject = false`）时，`allow = false` 走 `remoteCancel` 的路子：先发 `session/cancel`，再把这个会话挂着的审批、提问都按 `cancelled` 答掉（规范只在客户端取消回合时才用 `cancelled`），之后照常等 `onTurnEnded(stopReason = cancelled)`。界面这时把按钮写成「拒绝并停下这一轮」。
  - 「总是允许」「总是拒绝」会改电脑端的策略，引擎从不发送，也不会拿它们来代选，只能在电脑上点。
  - 返回 `false` 表示没送出去：已经答过（电脑上先答了、回合取消了、对方撤回了），连接已经断了，或者 `allow = true` 但 `canAllow = false`。界面收起卡片即可。
- 同一个工具调用（`toolKey` 相同）只保留最新的一张卡：电脑端重发审批时 `requestKey` 会变，引擎先对旧卡发 `onRequestWithdrawn`，再发新卡。
- 不答的后果：
  - 电脑端超时按拒绝。
  - 断线时，旧连接已经没了，手机发不出任何答复：引擎只在本地收起卡片（`onRequestWithdrawn`），什么都不发。
  - 重连后，电脑端把还挂着的审批换个新 id 重新发来。这一条要电脑端适配器实现（见 H 节末尾），假 agent 已经照做。
  - 先答者生效，不管是手机先答还是电脑本机先答。
- 审计（哪台设备、什么时间、批了什么）、远程回合在电脑上标「来自手机」，都由电脑端做。
- **后续项（这一期不做）**：`level = L3` 的审批，手机上批准前要过本机生物识别。届时 `RemotePermission` 加 `needsBiometric`，答复方法加验证参数。

提问卡片：`onElicitation(sessionId: String?, request: RemoteElicitation)`。

- 握手时 `form`、`url` 两种提问模式都显式声明（规范要求：没声明的模式 agent 不许发）。
- `RemoteElicitation { requestKey, message: String, mode: String, schemaJson: String?, url: String?, toolKey: String? }`：
  - `mode = form`：`schemaJson` 是平铺的受限 JSON Schema（字符串、数字、布尔、字符串多选），界面据此画表单。用户要能检查、修改后再发，要有明确的拒绝和取消按钮。
  - `mode = url`：只给网址。规范的硬要求：
    - 先把主机名和完整网址给用户看，用户同意后才打开；
    - 不预取；
    - 在安全的环境里打开：安卓用系统浏览器或 Custom Tabs，iOS 用 `SFSafariViewController` 或系统浏览器，不用 App 内的 WebView。
    - 引擎不会自己打开。
  - `toolKey`：提问挂在某个工具调用上时，给出那一项的 `key`。
- `remoteAnswerElicitation(requestKey, action, contentJson)`：
  - `ElicitationAction` 取 `Accept` / `Decline` / `Cancel`。
  - `Accept` 时，表单模式要带 `contentJson`：一个 JSON 对象，值只能是字符串、数字、布尔或字符串数组，必填项要齐，键要在 schema 里。不合规报 `Invalid(REMOTE_FORM_INVALID, contentJson)`，什么都不发。
  - 返回 `false` 的含义同审批。
- url 模式在网页那边完成后，对方会发 `elicitation/complete`，引擎转成 `onRequestWithdrawn`，界面收起卡片。

`onRequestWithdrawn(sessionId: String?, requestKey)`：对方撤回、url 提问已完成、回合取消、断线、同一工具调用来了新卡时，收起对应的卡片。

#### F. 观察者、断线与后台

**`RemoteObserver`**（App 实现，11 个方法；回调在 `soul-ui-dispatch` 线程上，约定同 §1.9）：

| 回调 | 说明 |
|---|---|
| `onConnection(status: RemoteStatus)` | 连接状态变了 |
| `onItem(sessionId, item: RemoteItem, inserted: Boolean)` | 时间线的一项新增或变了。**界面按 `item.key` upsert**，`inserted` 只用来决定要不要做进场动画 |
| `onReset(sessionId)` | 清空这个会话的时间线，接下来整份重放 |
| `onPlan(sessionId, entries: List<RemotePlanEntry>)` | 整份替换 |
| `onUsage(sessionId, usage: RemoteUsage)` | 上下文用量 |
| `onConfig(sessionId, config: RemoteConfig)` | 配置项变了 |
| `onPermission(sessionId, request: RemotePermission)` | 审批卡片 |
| `onElicitation(sessionId: String?, request: RemoteElicitation)` | 提问卡片 |
| `onRequestWithdrawn(sessionId: String?, requestKey: String)` | 收起卡片 |
| `onTurnEnded(end: RemoteTurnEnd)` | 这台手机发起的回合收尾，每次 `remotePrompt` 恰好一次 |
| `onExt(method: String, paramsJson: String)` | 电脑端的自家扩展通知（`_dev.agentsoul/` 开头，比如情绪），原样转交；不认识的忽略 |

- `RemoteItem`：
  - `key: String`：在一个会话里唯一，界面不要解析。对方给了消息 id、工具调用 id 时，重连、重新载入以后 key 不变；对方没给时，key 只在两次 `onReset` 之间有效。
    - 手机发出的用户消息：引擎先插一条，key 在回放到来之前就定了。回放出来的用户消息只要有一个分片的 `_meta` 带同一个 `requestId`，引擎就把它的消息 id 记成这个 key 的别名，key 不换，界面不会出现删一条、加一条。
  - `kind: RemoteItemKind`：`User` / `Agent` / `Thought` / `Tool`。
  - `text: String`：消息是拼好的全文；工具调用是输出里的文字，最多 16000 字，超出截断并加「…」。
  - `seq: ULong?`：它在电脑端会话里的帧号，来自 `_meta["dev.agentsoul/seq"]`，实时到达的为 null，断线补拉靠它。
  - `attachments: UInt`：图片等非文字块的个数，这一期不传内容。
  - `pointers: List<String>`：门牌（`_meta["dev.agentsoul/pointers"]`），这一期只显示。远程门牌在电脑上，`echoOpen` 打不开。
  - `toolTitle: String?`、`toolKind: String?`、`toolStatus: String?`：只有 `Tool` 有。`toolStatus` 取 `pending` / `in_progress` / `completed` / `failed`。
- 同一项在很短时间内的连续变化，引擎可能合并成一次 `onItem`，但最终状态一定会送到。
- `RemotePlanEntry { content, priority, status }`、`RemoteUsage { used: ULong, size: ULong, costAmount: Double?, costCurrency: String? }`。

**拉取式队列 `RemoteEventQueue`**（鸿蒙用，iOS、安卓也可以用；照 §1.16）：

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `RemoteEventQueue()` | 同步 | — | 新建 |
| `observer(): RemoteObserver` | 同步 | — | 交给 `remoteConnect` |
| `nextBatch(maxItems: UInt, waitMs: ULong): List<RemoteEvent>` | 挂起 | — | 同 §1.16 |
| `dropped(): ULong` | 同步 | — | 因为队列满而丢掉的事件数 |

- `RemoteEvent` 的 11 个变体和观察者的 11 个方法一一对应：`Connection`、`Item`、`Reset`、`Plan`、`Usage`、`Config`、`Permission`、`Elicitation`、`Withdrawn`、`TurnEnded`、`Ext`。
- 队列里还没取走的事件，如果是同一会话、同一 `key` 的 `Item`，只留最新一份，位置取第一次进队的位置。所以流式输出不会把队列撑大。
- 容量 4096，满了丢最旧的。`dropped()` 变大以后，界面对当前会话调一次 `remoteLoad(sessionId)` 重新对齐。

**断线与重连**（引擎负责，界面只看 `onConnection`）：

- 连着的时候意外断开：状态变成 `Reconnecting`，按 1、2、4、8、16、30 秒退避重试，之后每 30 秒一次，直到连上或 `remoteDisconnect`。
- 以下情况重试也没用，直接停在 `Disconnected`，`errorCode` 写明原因：
  - 凭证被撤销（401，`LINK_UNPAIRED`）；
  - 403、电脑端没开端点（404，`REMOTE_NOT_AVAILABLE`）、Host 被拒（421，`LINK_HOST_REJECTED`）；
  - 证书或钉子对不上（`LINK_TLS`）；
  - 协议版本不对（`ACP_VERSION`）。
- 断开的那一刻：
  - 挂着的审批和提问只在本地收起（`onRequestWithdrawn`），什么都不发：旧连接已经没了；
  - 这台手机发起、还没收尾的回合收到 `onTurnEnded(unconfirmed = true)`。
- 重新连上后，引擎自动恢复「当前会话」（`RemoteStatus.currentSessionId`），也就是最近一次 `remoteNewSession`、`remoteLoad` 或 `remotePrompt` 的那个会话：
  - 对方声明了扩展，而且已经见过带 `seq` 的项：按见过的最大 `seq` 增量补拉；
  - 否则对方支持 `loadSession`：先 `onReset`，再整份载入；
  - 否则对方只支持 `resume`：只接回会话，断线期间的内容看不到（v1 传输不重放）。界面按 `RemoteInfo` 判断出这种情况时，提示一句「断线期间的内容要到电脑上看」。
  - 别的会话，界面打开时自己调 `remoteLoad(sessionId, afterSeq)`。
- 切到后台（`setAppVisible(false)`）超过 30 秒就断开，状态变成 `Paused`（K1：后台不保持连接）。回到前台自动重连，并恢复当前会话。回合在电脑上照常跑，手机被杀也不影响。
- `shutdown` 时断开连接，之后不再回调。

#### G. 错误码

方法抛出的异常：

| 情况 | 异常 | `code` |
|---|---|---|
| `url` 写错，或者带了用户名密码、查询串、片段 | `Invalid(field = url)` | `LINK_URL_INVALID` |
| `ws://` 的主机不是局域网私有 IP | `Invalid(field = url)` | `LINK_ADDRESS_NOT_LAN` |
| `pin` 不是 base64 的 32 字节，或者 `ws://` 也给了 `pin` | `Invalid(field = pin)` | `LINK_PIN_INVALID` |
| `auth` 不合规 | `Invalid(field = header / prefix / source)` | `REMOTE_AUTH_INVALID` |
| `auth.source = "acp-token"` 但没存过 | `NotConfigured` | `REMOTE_TOKEN_MISSING` |
| `target.kind` 不是 `Remote` | `Invalid(field = kind)` | `LINK_KIND_MISMATCH` |
| 还没配对 / 凭证没有或解不开 | `NotConfigured` / `Gate` | `LINK_NOT_PAIRED` / `LINK_UNPAIRED`（同 §1.13） |
| 升级请求被拒：401 | `Gate` | `LINK_UNPAIRED`，`linkStatus().needsRepair` 随之变成 `true` |
| 升级请求被拒：404（电脑端没开 ACP 端点） | `NotConfigured` | `REMOTE_NOT_AVAILABLE` |
| 升级请求被拒：403 | `Gate` | `LINK_FORBIDDEN` |
| 升级请求被拒：421 | `Gate` | `LINK_HOST_REJECTED` |
| 升级请求被拒：其他非 101 | `Http(status)` | |
| 证书不对、钉子对不上 | `Tls` | |
| 连不上 | `Network(BeforeSend)` | |
| 没连上、已断开，请求没发出去 | `Gate` | `ACP_CLOSED` |
| 请求发出后断线或超时（已发 `$/cancel_request`） | `Network(AfterSend)` | 结果不明 |
| 对方回了 JSON-RPC 错误 | `Gate` | `ACP_RPC`，`detail` 带错误码和原文。-32002（会话不存在）改报 `NotFound`；-32000（要先登录）报 `Gate(ACP_AUTH_REQUIRED)`，界面提示「先在电脑上登录这个后端」 |
| 对方回的东西和规范对不上 | `Gate` | `ACP_DECODE` |
| 对方只支持别的协议版本 | `Gate` | `ACP_VERSION` |
| 对方没声明支持这个方法 | `Gate` | `ACP_UNSUPPORTED` |
| 参数不合规（配置值不在列表里等） | `Invalid` | `ACP_INVALID` |
| 调用被取消 | `Cancelled` | |

回调里（`RemoteStatus.errorCode`、`RemoteTurnEnd.error.code`）用同一套码；那里没有异常类型，`Tls` 写成 `LINK_TLS`，连不上写成 `LINK_UNREACHABLE`。

#### H. 本机灵魂和远程灵魂共存（解析 §7）

- **会话分开列**：`listSessions` 只有本机会话，`remoteSessions` 只有电脑上的会话，两边从不混。界面上远程会话标「来自 <电脑名>」，电脑名取 `RemoteInfo.agentTitle`，没有就用 `agentName`。注意 `linkStatus().deviceLabel` 是电脑给这台手机起的名字，不是电脑名。
- **显式切换，不自动降级**：远程模式下电脑离线时，界面显示断开和重连状态，引擎也不会把消息转给本机灵魂。用户要用本机灵魂，自己切回去。
- **远程模式不写手机的账本和会话**：`remote*` 方法只写两样东西，`config/link.json` 里的地址，以及 `remoteSetToken` 存进 Keystore 的凭证。远程对话产生的记忆落在电脑账本里，下次记忆同步时照 §1.15 拉回手机，来源标电脑名。
- 引擎不把远程会话的内容落盘。界面要缓存的话，只放 App 私有目录，并且随「取消配对」一起清掉。
- 人格、模型、费用、提示音都在电脑那边，手机的供应商设置不参与远程回合。
- 本机的能力闸和审批规则（§3.1 第 1 条）管的是本机回合；远程回合的审批规则见 E 节。
- **对方不是新版 soul 时的降级**（第三方 agent、电脑端适配器还没配合到位），这些都要能跑通：
  - 没声明 `dev.agentsoul/ext`：界面不显示扩展功能，`onExt` 不会来；
  - 没有 `seq`、不认 `afterSeq`：先 `onReset`，再整份载入；
  - 不认 `requestId`：手动重发前提示「可能会重复发送」（C 节）；
  - 401 不带 JSON 的 `code`：照样按状态码报 `LINK_UNPAIRED`；
  - 不给审批等级：`RemotePermission.level` 为 null，照常显示。
- **要电脑端 ACP 适配器配合的**（主会话转给适配器的开发者；假 agent 都照做了）：
  1. 握手结果的 `agentCapabilities._meta` 声明 `dev.agentsoul/ext`，并在里面给出 `defaultCwd`（`{"version": 1, "methods": [...], "notifications": [...], "defaultCwd": "..."}`）；
  2. 回放的每一片带 `_meta["dev.agentsoul/seq"]`，`session/load` 认 `_meta["dev.agentsoul/afterSeq"]`；
  3. 手机发起的回合，回放用户消息时，至少第一个分片的 `_meta` 带回 `dev.agentsoul/requestId`；
  4. **连接断了不等于用户答了 `cancelled`**：审批挂起，换新的 JSON-RPC id 发给重连上来的客户端，超时再按拒绝；回合和连接解耦，断线不清掉回合（传输 RFD 说断开时清理关联会话，照字面实现会把回合一起清掉）；
  5. 401 时回 JSON `{"code": "PAIRING_REQUIRED"}`；没开端点回 404；
  6. 以后做 Origin 校验时，放行不带 `Origin` 的原生客户端。
- 只读：整体只读时 `remote*` 照常可用，只是不记地址；`remoteSetToken` 报 `ReadOnly`。
- `linkUnpair` 同时清掉 `remoteSetToken` 存的凭证和记下的远程地址，并断开远程连接。

#### I. 这一期不做的（后续项）

- L3 审批过本机生物识别（E 节）。
- 4 档会话权限（上游 B-03）：本机灵魂的会话档位，另起一期。
- 切换电脑端会话的模式：FFI 19 已做（§1.19 D）。切到 `auto` 仍然只能在电脑上做，放宽策略和「总是允许」一样。
- 发图片、显示图片内容。
- 自家扩展方法（账本、ECHO、体检，`ACP-契约草案.md` §3.3），以及把 `onExt` 接到主动想起和情绪导演。
- ACP v2 的 `replayFrom` 增量回放（`session/resume` 本身 v1 已经稳定，但不回放）：出来以后 `remoteLoad(afterSeq)` 改用它，对界面透明。
- 电脑本机发起的回合「在不在跑」：v1 没有这类通知（v2 才有），这一期手机只能从 `onItem` 推测。以后电脑端扩展加 `_dev.agentsoul/turn_state`，引擎转成 `onSessionState(sessionId, running)`；第三方 agent 不显示。
- 能力清单加 `remote-soul` 一项。

### 1.19 检查点时间旅行、检索白盒、上下文体征、会话权限档、窗口设置、远程收尾（FFI 19）

来源：电脑端 v4.2.4-preview.1 对齐（`android-port/parity/v4.2.4-对齐/`），差距编号 K-03、U-20、U-23、H-01、H-02、H-09、H-13。主会话 12-14 同意。兼容规则同 §1.17：已有记录新加的字段都带默认值；加枚举值的地方单独标出来。
#### A. 检查点时间旅行（K-03 / U-24，照电脑端 v4.2.1 `src/agent/checkpoint-timeline.mjs`）

全忆永不删：书签、回溯都是**只追加**的控制帧，原始对话帧一帧不删、不改。回溯只是移动「活跃视图」：之后的回合从回溯点接着往下走，被跳过的那段仍然在盘上，检索、门牌、导出都照旧能找到。

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `checkpoints(sessionId): List<CheckpointInfo>` | 同步 | 抛 | 时间轴，按时间升序。只给元数据和脱敏后的摘要，不给正文 |
| `createCheckpoint(sessionId, label: String? = null): CheckpointInfo` | 同步 | 抛 | 在当前活跃头打一个书签 |
| `checkpointDiff(sessionId, fromId, toId): CheckpointDiff` | 同步 | 抛 | 比较两个检查点，或者一个检查点和当前（`toId = "current"`） |
| `rewindPreview(sessionId, checkpointId): RewindPreview` | 同步 | 抛 | 回溯第一步：告诉界面会跳过多少帧，给一个确认令牌 |
| `rewindToCheckpoint(sessionId, checkpointId, confirmToken: String): RewindResult` | 同步 | 抛 | 回溯第二步：先自动打一个 `pre-rewind-safety` 保护书签，再落回溯控制帧 |

- `CheckpointInfo`：
  - `checkpointId: String`：`cp_…` 是书签；`compact:<seq>` 是换气压缩出来的检查点；`base` 是会话开头（会话里一个书签都没有时才有这一条）；
  - `seq: ULong`：这个检查点对应的帧号；
  - `createdAt: String`（ISO）；
  - `kind: String`：`bookmark` / `safety` / `compaction` / `base`；
  - `reason: String`：`manual` / `pre-rewind-safety` / 压缩的原因（`watermark`、`manual` …）；
  - `label: String`：最多 180 字，脱敏；
  - `frameCount: UInt`、`estimatedTokens: ULong`：在这个检查点的活跃视图里，有多少帧、多少 token；
  - `current: Boolean`：时间轴上要高亮的那一个，也就是当前活跃视图所在分支上最近的检查点。整条时间轴恰好一个为 true。
- `CheckpointDiff { fromId, toId, from: CheckpointStat, to: CheckpointStat, deltaFrames: Long, deltaTokens: Long, addedKinds: Map<String, UInt>, removedKinds: Map<String, UInt>, addedPreviews: List<DiffPreview> }`：
  - `CheckpointStat { frameCount: UInt, estimatedTokens: ULong }`；
  - `DiffPreview { seq: ULong, kind: String, preview: String }`：最多 20 条，每条最多 160 字，过脱敏（`sk-`、Bearer、`token=` 一类）。
- `RewindPreview { checkpointId, targetSeq: ULong, hiddenFrames: UInt, hiddenTokens: ULong, confirmToken: String, expiresInSec: UInt }`：
  - 令牌 120 秒有效、只能用一次，绑定会话、目标检查点和当前活跃头。
  - 活跃头变了（中间又说了话）就作废，第二步报 `Gate(REWIND_STALE)`，界面重新预览。
- `RewindResult { safetyCheckpointId: String, activeFrameCount: UInt }`。
- 回溯以后：
  - 模型看到的上下文从回溯点接着往下（`select_active_window` 照控制帧过滤）；
  - `frames()` 照旧能翻到被跳过的帧，`FrameView` 加 `rewoundAway: Boolean = false`，界面可以画灰；
  - `frames()` 也返回回溯控制帧本身，`kind = "rewind"`，`FrameView` 加 `rewind: RewindMark? = null`：`RewindMark { targetCheckpointId, label: String, hiddenFrames: UInt, safetyCheckpointId: String }`。界面据此在对话里画分隔线「回溯到 <label>（跳过 N 帧）」。书签控制帧不出现在 `frames()` 里，只在时间轴里；
  - `SessionSummary.frames` 仍是总帧数。
- **撤销回溯**：
  - 对回溯时自动打的保护书签（`RewindResult.safetyCheckpointId`）再走一遍 `rewindPreview` → `rewindToCheckpoint`，就回到回溯前的活跃视图，被跳过的那段重新变成活跃。界面在回溯成功的提示里放「撤销」按钮，调的就是这个。
  - 撤销本身也会先打一个保护书签，所以撤销也能再撤销。
  - 回溯以后新说的话，撤销以后会被跳过；同样不删，还能再回溯回去。
- 规则：
  - 会话里有回合在跑、或者正在手动换气，报 `Busy(TURN_ACTIVE)`；
  - 整体只读时 `createCheckpoint`、`rewind*` 报 `ReadOnly`，`checkpoints`、`checkpointDiff` 照常可用；
  - 检查点不存在报 `NotFound`；令牌不对报 `Invalid(REWIND_TOKEN_INVALID, confirmToken)`。
- 归档、删除会话时，控制帧跟着会话走；导出包照常含控制帧。

#### B. 检索白盒归因（U-20，对应电脑端 v4.2.0 的「白盒归因」抽屉）

手机的检索只有一路：n-gram 词面，加上 K-12 的时间加分。没有向量、精排、2-hop，所以归因字段照手机的实际情况给，电脑端那几路一律不造假数。

- `EchoQuery` 加 `explain: Boolean = false`。为 true 时每条命中带上 `explain`。
- `EchoHit` 加 `explain: EchoExplain? = null`：
  - `matchKind: String`：`phrase`（整串命中）/ `terms`（按词命中）/ `symbol`（查询里的错误码、标识符、版本号这类精确符号给的分，跨命名规范等价，内核 K-16 起出现；界面不认识的值按 `terms` 显示）；
  - `matchedTerms: UInt`、`totalTerms: UInt`；`matchedTermList: List<String>`：命中了哪几个词（内核切的词，界面列「命中 / 没中」和高亮都用它，不要自己再切一遍）；
  - `lexicalScore: Double`：词面分；
  - `temporalBoost: Double`：时间加分；
  - `temporalReason: String?`：`in_window` / `outside_window` / `no_time` / null（查询没有时间意图）；
  - `rank: UInt`：最终名次（从 1 数）；
  - `channels: List<String>`：恒有 `"ngram"`；加上时间加分时多一个 `"temporal"`；查询里的精确符号命中了多一个 `"symbol"`（内核 K-16 起）。
  - 最终分：**`EchoHit.score = lexicalScore + temporalBoost`**，抽屉可以直接把加号写出来。
    - `lexicalScore` 取两种算法里高的：用原文算，和用去掉时间片段以后的查询算。
    - `phrase` 整串命中记 1；`terms` 是命中词数 ÷ 总词数。
- `EchoResult` 加：
  - `temporal: EchoTemporal? = null`：解析出的时间窗 `{ startMs: Long?, endMs: Long?, direction: String?, phrases: List<String> }`；
  - `verdict: String? = null`：CRAG 三态裁决，取值同电脑端：`high`（证据够）/ `ambiguous`（弱相关，建议核实）/ `abstain`（证据不够，宁缺毋滥）。内核 K-13 起填写；没有命中时为 null。
    - 界面检索照样列出全部命中，只附上裁决：`abstain` 时提示「没有找到足够可靠的记忆」，`ambiguous` 时提示「相关度一般，建议打开原文核实」。
    - 模型用的检索工具（`soul_echo_search`、`soul_recall`）和主动想起在 `abstain` 时不给结果（同电脑端）。
    - 草案里写的 `correct` / `incorrect` 不用，跟电脑端的名字走。界面不认识的值按 null 处理；
  - `verdictReason: String? = null`：弃权的原因，或待核实的提示；`high` 时为 null。

#### C. 上下文体征（U-23 / H-01）

`ContextStats` 新加字段，都带默认值：

1. 六槽：已有 persona、manual、index、tools、body、tail 的 token 数。加 `prefixCacheBoundary: UInt? = null`：前缀缓存锁死到第几条消息（开头 system 加检查点块算锁死区）。
2. 步级遮蔽（K-02）：`stepMaskedResults: UInt = 0`、`stepMaskSavedTokens: ULong = 0`，最近一次请求的。
3. 行为监督（H-01，形状照 dshgo）：`watchdog: WatchdogVitals? = null`，最近一个回合的。
   - `WatchdogVitals { enabled: Boolean, nudgeCount: UInt, maxNudges: UInt, noProgressSteps: UInt, lastSignal: String?, lastSummary: String? }`；
   - `lastSignal` 取 `error_loop` / `no_progress`。
4. dSB：手机没有 dSB 打包器（K-06，P2），**这一版不加字段**。界面的 dSB 条在手机上不显示。

设置：`HuanqiSettings` 加 `watchdogEnabled: Boolean = true`；阈值保持内核默认，不开放。

#### D. ACP 收尾（H-09）

- **电脑端 JSON-RPC 错误的 `data.code`**（dshgo `RpcError::data_code()`）映射成具体错误：
  - `SESSION_BUSY` → `Busy(REMOTE_SESSION_BUSY)`；
  - `RUNTIME_UNAVAILABLE` → `NotConfigured(REMOTE_RUNTIME_UNAVAILABLE)`，界面提示「电脑上的灵魂还没就绪」；
  - `METHOD_NOT_FOUND` → `Gate(ACP_UNSUPPORTED)`；
  - 其余 → 照旧 `Gate(ACP_RPC)`，`detail` 带上 data.code。
  - 回调里（`RemoteTurnEnd.error.code`）用同样的码。
- **断线重连的临时办法**：电脑端回放和实时用的 messageId 规则不一样，作者改好之前这样处理：
  - 断线时，这台手机发起的回合如果还没收尾，重连恢复当前会话时**先 `onReset`，再整份载入**，不做 afterSeq 增量补拉；
  - 没有未收尾回合的，照旧增量。
  - 这是实现细节，接口不变，§1.18 F 节加一句说明。
- **定时同步**（作者方针「电脑端定期统一维护，手机定时同步」，卡点 B-01）：
  - 引擎自己用 afterSeq 补拉当前会话，不加 FFI 方法。时机：
    - 空闲时每隔一段时间一次；空闲指这台手机没有在跑的回合，这段时间里也没收到这个会话的实时更新；
    - 这台手机发起的回合收尾后一次；
    - 切后台、断开、重连中不补拉。
  - 补拉到的先攒着不推：
    - 和本地对得上，就照常经 `onItem` 推出去；
    - 对不上就丢掉，先 `onReset` 再整份载入，界面不会出现重复。对不上指两种：回放为同一段内容换了 id（重新建了项，本地实时拼的那项没被碰到）；或者回放里出现 `seq <= afterSeq`。seq 跳号不算，电脑端本来就不回放没内容的帧。
  - 重连恢复当前会话时的增量补拉，也按这个规则对账。
  - 补拉期间界面对同一个会话调 `remoteLoad`，会等补拉做完再载入，不报 `REMOTE_BUSY`。
  - 间隔放在 `config/link.json` 的 `remote.syncIntervalSecs`：不写是 60 秒；`0` 关掉定时补拉，回合收尾后那次照做；1–9 按 10 秒算；最长 3600 秒。每次 `remoteConnect` 时读，界面不用管。
- **远程档位**（主会话 12-14 已定）：
  - `remoteSetMode(sessionId, modeId, confirmWiden: Boolean = false)`：挂起，会抛。只发对方 `availableModes` 里有的值，不在列表里报 `Invalid(ACP_INVALID, modeId)`。
  - 由引擎把关，界面只展示（同 §3.1 第 1 条）：
    - **手机上不能切到 `auto`**：报 `Gate(REMOTE_MODE_DESKTOP_ONLY)`，界面把这一档置灰，提示「要放开全部权限，请到电脑上切」。理由同「总是允许只能在电脑上点」：从手机放宽电脑端的策略。
    - 宽严顺序是 `plan` < `default` < `accept-edits`。往严了切直接生效；往宽了切，要先让用户二次确认，再带 `confirmWiden = true` 调，否则报 `Gate(REMOTE_MODE_CONFIRM_REQUIRED)`。
    - 不认识的模式 id（第三方 agent 自定义的）一律按往宽了切处理，要二次确认；当前模式不认识时同样处理。
  - `RemoteConfig` 加 `modeId: String? = null`、`modes: List<RemoteChoice> = []`。`RemoteChoice` 加 `selectable: Boolean = true`（`auto` 为 false）。
  - §1.18 I 节「电脑端会话模式只显示」那一条随之改掉。

#### E. 会话权限档（H-02，内核 c7473ee4 已就绪）

| 方法 / 类型 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `enum PermissionMode { Default, AcceptEdits, Auto, Plan }` | | | |
| `permissionModes(): List<PermissionModeInfo>` | 同步 | — | `{ mode, id, label, shortLabel, description }`，文字由内核给 |
| `sessionPermission(sessionId): SessionPermission` | 同步 | 抛 | `{ mode, explicit: Boolean, grants: List<String> }`，grants 取 `edit` / `execute` |
| `setSessionPermissionMode(sessionId, mode: PermissionMode?)` | 同步 | 抛 | null 表示回到默认档；换档时清空同类许可 |
| `clearSessionGrants(sessionId)` | 同步 | 抛 | |
| `defaultPermissionMode(): PermissionMode` / `setDefaultPermissionMode(mode)` | 同步 | 后者抛 | 新会话的默认档，默认 `AcceptEdits`（主会话已定：和电脑端的 `default` 有意不同） |
| `TurnHandle.approveForSession(requestId)` | 同步 | 抛 | 「本会话允许同类」：照常核销票据，再记许可。**建议只对 L2 开放**，L3 报 `Invalid(APPROVAL_NOT_GRANTABLE)`，见下 |

- `ApprovalRequest` 加：
  - `sessionGrantable: Boolean = false`：交互回合、等级是 L2 时为 true（`plan` 档的改动直接拒，不会弹审批）；
  - `category: String? = null`：`edit` / `execute`，界面据此写「本会话允许改动」「本会话允许特权操作」。
- **和 dshgo 草案的差别**：
  - 「本会话允许」做成 `TurnHandle` 上的新方法，**不往 `ApprovalDecision` 里加枚举值**。Kotlin 的 `when`、Swift 的 `switch` 都按穷举写，加值会让三端已有代码编不过（同上游审计 B-dev §4.3 的结论）。
  - 全局默认档做成两个方法，不放进 `HuanqiSettings`：枚举字段写不了默认值。
- 持久化（主会话让任务2 定）：
  - 会话档位存会话目录里的侧车 `permission.json`，写法同 `model.json`，跟着会话归档、删除；
  - 全局默认单独存 `config/permission.json`（实现时从 `harness.json` 挪出来：存换气设置会整份重写 `harness.json`，放一起会被冲掉）；
  - 同类许可只在内存里，重启就没了（同电脑端）。
  - 开会话、开回合前，由 FFI 把档位设回内核。
- **L3 不给「本会话允许」**（和电脑端不同，请主会话、dshgo 确认）：手机的 L3 主要是写 promise 这类「人签」动作，账本闸门要求每次人签（`PROMISE_HUMAN_REQUIRED`）。一次授权放行整个会话的 L3，会绕开这条红线。电脑端的 execute 类（shell 等）手机本来就没有。
- `plan` 档拒绝时，工具结果里是 `PERMISSION_PLAN_READONLY：…`，不是异常。
- 自主回合不看档位，照旧只放行 L1。

#### F. 上下文窗设置（H-13，形状照 dshgo §2，内核由 dshgo 在 soul-llm 做）

- `ProbeResult` 加 `contextWindows: List<ProbedWindow> = []`，`ProbedWindow { model: String, contextWindow: ULong }`：探测时顺带取上游的窗口（草案写的 `ProbedModel` 在 FFI 里没有，探测结果的模型列表是 `List<String>`，所以另列一张表）。
  - 探测成功就由引擎记下，界面不用另存：带了 `provider` 且地址和它存的一致，直接记到它名下；没带（新建供应商时），先放在内存里，随后 `saveProvider` 保存同一地址时记到新供应商名下。整体只读时不记。
  - 删供应商时连同它的上游窗口一起删。
- **`WindowSource.Upstream` 开始出现**。这个值 FFI 8 起就在枚举里（当时预留），三端的穷举本来就有这一支，不是破坏性变化；界面要给它一个说法，比如「上游给的」。
  - 优先级：用户覆盖 > 只写模型名的覆盖 > 供应商级 > 上游 > 预设 > 默认。
  - dshgo 草案里写的是「用户 > 上游 > 预设」，加上另外两项以后排成上面这样，dshgo 已按这个顺序实现（`soul-llm/src/model_profile.rs` 模块说明）。不合法的窗口逐级落下。
- `ProviderInput` 加 `contextWindow: ULong? = null`；`ProviderView` 加 `contextWindow: ULong? = null`。
  - 范围同模型覆写的窗口，越界报 `Invalid(field = contextWindow)`；改供应商时不填就是清掉（同 `temperature`）。
  - `saveProvider` 只管自定义供应商，所以供应商级窗口只有自定义供应商能设；预设供应商用模型覆写。
  - 窗口来源记 `User`。
- 只写模型名的覆盖：
  - `globalModelOverrides(): List<ModelOverride>`：按模型名排序，每项的 `provider` 是空串；
  - `setGlobalModelOverride(model: String, value: ModelOverride? = null)`：传 null 或全部字段为空就删除；`value` 里的 `provider`、`model` 不看，以参数 `model` 为准；
  - 实现时没有另立 `GlobalModelOverride` 记录：参数名 `override` 在 Rust 里是保留字，直接复用 `ModelOverride` 更省；
  - 校验沿用 `validate_override`；窗口来源记 `User`。
- 除窗口外的字段（思考挡位、输出上限等），「供应商 + 模型」和「只写模型名」两层覆写逐字段合并，请求和界面用同一个结果。
- 电脑端的全局 `llm.contextWindow` 不做：和 `context.maxTokens` 重复。

#### 版本与数量

- `FFI_API_VERSION = 19`。
- SoulEngine 新增：
  - A 节 5 个；
  - D 节 1 个（`remoteSetMode`）；
  - E 节 6 个（`permissionModes`、`sessionPermission`、`setSessionPermissionMode`、`clearSessionGrants`、`defaultPermissionMode`、`setDefaultPermissionMode`）；
  - F 节 2 个（`globalModelOverrides`、`setGlobalModelOverride`）。
  - 合计 14 个。
- TurnHandle 新增 1 个（`approveForSession`）。
- 没有破坏性变化：都是只加字段（带默认值）和只加方法。`WindowSource.Upstream` FFI 8 起就在枚举里，F 节只是让它开始出现。

### 1.20 FocusState 置顶、盲区、检索内容面、编译清单、远程同步间隔（FFI 20）

草案和各方意见见 `android-port/parity/v4.2.4-对齐/FFI20-契约草案.md`。

**兼容规则**：
- 只加东西：新方法、新记录、新枚举，以及已有记录上带默认值的新字段。不往已有枚举里加值，不改已有方法的签名。
- 安卓、iOS 已有代码不用动。
- **鸿蒙**：ArkTS 绑定里带默认值的字段也必填。这一版界面会构造的已有记录只有 `EchoQuery` 加了字段，`LiveEngine.echoQueryOf` 要补 `includeInjected: false`、`includeTranscripts: false`。

#### A. FocusState 读取与置顶（K-04）

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `focusState(sessionId): FocusStateView` | 同步 | 抛 | 没有 `focus.json` 给空的；会话不存在报 `NotFound` |
| `focusPin(sessionId, input: FocusPinInput): FocusStateView` | 同步 | 抛 | 置顶一项，从下一步起生效 |
| `focusUnpin(sessionId, pinId): FocusStateView` | 同步 | 抛 | 取消置顶；便签是删除。找不到原样返回 |

- `enum FocusPinKind { Goal, Constraint, File, Note }`。
- `FocusPinInput { kind, id: String? = null, text: String? = null, path: String? = null }`：
  - `Goal`：给 `text` 就改写目标（来源 `manual`，≤ 160 字）；不给就置顶当前目标，没有目标时报 `Invalid(field = text)`。
  - `Constraint`：给 `id` 置顶已有的一条（没有这条报 `Invalid(field = id)`）；给 `text` 新加一条手写约束（≤ 140 字）。
  - `File`：给 `path`。带 `..` 的报 `Invalid(field = path)`；绝对路径只留最后两段。
  - `Note`：给 `text`。每条 ≤ 200 字、最多 8 条，超出报 `Invalid(FOCUS_PIN_LIMIT)`。
- 置顶内容合计（含段头）不超过 600 token，超了报 `Invalid(FOCUS_PIN_BUDGET)`，不写入。
- 置顶项永不被包尾预算裁剪，也不被 6 条约束、8 个文件的上限挤出；没置顶的项照旧在 400 token 里排。
- `FocusStateView`：
  - `goal: FocusGoal?`、`constraints`、`activeFiles`、`currentStep: FocusStep?`、`notes`；
  - `updatedAt: String?`；
  - `renderTokens: UInt`：下一步包尾里这一段的估算，0 表示不渲染；
  - `truncated: Boolean`：有没置顶的项被挤掉了。
- 每类条目都带 `pinId`，界面原样传回 `focusUnpin`：目标是 `goal`；约束、便签用自己的 id；文件是 `file:<path>`。
  - `FocusGoal { pinId, text, source, pinned }`：`source` 取 `auto` / `manual`。
  - `FocusConstraint { pinId, text, source, reference: String?, pinned }`：`source` 取 `hard_constraint` / `high_surprise` / `manual`；`reference` 是出处门牌。草案里叫 `ref`，Rust 保留字，改名了。
  - `FocusFile { pinId, path, op, pinned, touchedAt }`：`op` 取 `read` / `write`，`touchedAt` 是毫秒时间戳。
  - `FocusStep { title, status, completed, total }`：`status` 取 `pending` / `running` / `done`，不能置顶。
  - `FocusNote { pinId, text }`。
- 整体只读：两个写方法报 `ReadOnly`。

#### B. 盲区总览与人工解盲（K-14）

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `blindspots(limit: UInt = 50): BlindspotOverview` | 同步 | — | 没解盲的在前、次数多的在前、再按最近；`limit` 夹到 1..=200 |
| `resolveBlindspot(topic, sourcePtr: String? = null): BlindspotView?` | 同步 | 抛 | 人工解盲。`topic` 可以给原样主题，也可以给一句话；`sourcePtr` 记进 `resolvedByPtr`（参数不能叫 `ptr`：UniFFI 保留名）。找不到返回 null；整体只读报 `ReadOnly` |

- `BlindspotOverview { openCount, resolvedCount, totalCount, items }`。
- `BlindspotView`：
  - `topic`；`status`：`open` / `resolved`；`abstainCount`；
  - `lastReason`：内核给的中文句子，原样显示；
  - `firstSeenAt`、`lastAbstainAt`；`resolvedAt?`、`resolvedByPtr?`；
  - `samples`：已脱敏，≤ 3 条，每条 ≤ 96 字。

#### C. echoSearch 的内容面开关（K-08）

- `EchoQuery` 加 `includeInjected: Boolean = false`、`includeTranscripts: Boolean = false`。
- `EchoHit` 加 `contentClass: String = "dialogue"`：取值 `dialogue` / `injection` / `secondhand_transcript`。
- 模型用的检索工具不受影响，照旧屏蔽这两类。

#### D. 编译清单读取（K-05）

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `compileManifests(sessionId, limit: UInt = 20): List<CompileManifestView>` | 同步 | 抛 | 最新的在前，`limit` 夹到 1..=200；没有清单给空列表；会话不存在报 `NotFound` |

`CompileManifestView` 是一张扁平记录，零正文：
- 标识：
  - `manifestId`；
  - `step`：回合内第几步，从 1 数；
  - `anchorSeq: ULong?`：回合锚点 user 帧，按它分回合、跳转；
  - `lastSeq: ULong?`；
  - `at`、`provider`、`model`、`protocol`、`status`。
- 各段：`staticCore`、`focusState`、`compiledMemory`、`hotDialog`、`currentInput`、`total`、`budget`。
- 缓存：`prefixStable`、`prefixMatchRatio`、`prefixCacheBoundary?`、`breakReason?`、`inputTokens?`、`outputTokens?`、`cacheReadTokens`、`cacheWriteTokens`。
- 裁剪与遮蔽：`trimmedRounds`、`trimmedMaterials`、`stepMaskedResults`、`stepMaskSavedTokens`。
- `systemPrefixHash`。
- FFI 20 之前写的行没有 `anchorSeq` / `lastSeq`，为 null。

#### E. 远程定时同步的间隔（§1.18 / §1.19 D，dshgo）

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `remoteSyncInterval(): UInt` | 同步 | — | 当前生效的间隔（秒），0 表示关掉，默认 60 |
| `setRemoteSyncInterval(secs: UInt)` | 同步 | 抛 | 合法值是 0 或 10..=3600，其余报 `Invalid(field = secs)`，不悄悄夹值；整体只读报 `ReadOnly` |

- 存在 `config/link.json` 顶层的 `remoteSyncIntervalSecs`。
  - 读的时候兼容旧的 `remote.syncIntervalSecs`；
  - 连之前就能设，`remoteForget` 也不会丢；
  - link.json 里不认识的键都保住。
- 已连着时立即生效：正在等的那一轮按新间隔重新计时。没连时，下次 `remoteConnect` 照新的来。

#### 版本与数量

- `FFI_API_VERSION = 20`。
- `SoulEngine` 新增 8 个（A 3、B 2、D 1、E 2），共 152 个；`TurnHandle` 不变，9 个。
- 新增枚举 1 个、记录 10 个。没有破坏性变化（鸿蒙见上面的兼容规则）。
### 1.21 可逆自净（治理页）、情绪状态、审批原因（FFI 21）

草案和各方意见见 `android-port/parity/v4.2.4-对齐/FFI21-契约草案.md`。

**兼容规则**：只加东西。不往已有枚举里加值，不改已有方法签名，不给回调接口加方法。`TurnSummary`、`ApprovalRequest` 是输出记录，加的字段都带默认值；鸿蒙 App 层不构造它们，不用补字段。

#### A. 可逆自净（K-15）

- **零删除**：会话帧、账本一个字不动，隔离只记在旁路 `hub/echo-hygiene.jsonl`（只追加）。
- **可逆**：恢复只追加一笔，隔离记录留痕。
- 检索的所有路径都跳过隔离的门牌：界面检索、模型工具、主动想起。
- 扫描三类：
  - 注入面、二手转录（K-08 的分类）；
  - 《墨》正文重复的旧副本：保留最新一行，归一化是小写、去空白标点、数字归成 #。

| 方法 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `hygieneScan(limit: UInt = 5000, cursor: String? = null): HygieneScan` | 挂起 | — | 只读扫描一页（会话单元按索引顺序，账本重复只在第一页）；`limit` 夹到 1..=20000 |
| `hygienePurify(dryRun: Boolean = false, limit: UInt = 500): HygienePurifyResult` | 挂起 | 抛 | 把扫出来的记进隔离，最多 `limit` 条，夹到 1..=5000。`added` 是**实际**新隔离的条数。整体只读报 `ReadOnly` |
| `hygieneQuarantined(limit: UInt = 100): List<HygieneEntry>` | 同步 | — | 当前隔离的条目，新的在前 |
| `hygieneQuarantine(pointers: List<String>, reason: String? = null): HygienePurifyResult` | 同步 | 抛 | **手机独有，电脑端没有**：手动隔离。检索结果上长按「别再用这条」 |
| `hygieneRestore(pointers: List<String>, all: Boolean = false): HygieneRestoreResult` | 同步 | 抛 | 按门牌或全量恢复；整体只读报 `ReadOnly` |

- `hygieneQuarantine` 的细节：
  - 只收会话帧（`v4log:`）和账本（`墨:`）的门牌，书房文件报 `Invalid(field = pointers)`；
  - `kind` 记 `manual`；`reason` 不给时记「用户手动隔离」；
  - 可以恢复。
- 参数一律叫 `pointers`：UniFFI 保留名守卫不让叫 `ptr`。
- 记录：
  - `HygieneCounts { injection, secondhandTranscript, duplicateLedger, manual }`；
  - `HygieneSample { pointer, kind, reason, preview }`：`preview` 已脱敏，≤ 120 字；
  - `HygieneScan { scannedUnits, findings, quarantined, samples, nextCursor }`：`samples` 每类 ≤ 8 条、合计 ≤ 24；`nextCursor` 为 null 表示扫完了；
  - `HygienePurifyResult { dryRun, added, quarantined }`；
  - `HygieneEntry { pointer, kind, reason, quarantinedAt }`；
  - `HygieneRestoreResult { restored, quarantined }`。
- 界面：记忆页「整理记忆」。先扫描，列三类数字和样例；确认后净化，拿 `added` 和扫描时的数核对；已隔离的可以逐条恢复，也可以全部恢复。

#### B. 情绪状态（K-21，按 MORPH Affect V4 对齐）

设计文档：`android-port/parity/v4.2.4-对齐/情绪-MORPH-Affect-V4.md`，是使用者给的最新预览版设计。状态存 `hub/emotion-state.json`。

**六维心境状态机**：
- 维度：
  - Valence（效价，-1..1）；
  - Arousal（唤醒度）；
  - Dominance（支配度）；
  - Affection（依恋度）；
  - Tension（认知张力）；
  - Desire（高阶亲密张力，私密维）。
  - 后五维都在 0..1。
- 冲击：每个用户回合按用户这句话生成冲击向量 ΔS，S = clamp(S + ΔS)。手机不调模型，全用规则和词表：
  - V / A 照电脑端 always-on-intent 的词表和锚点牵引，10 种情绪；
  - 支配度：被肯定 ↑，被质疑、被否定 ↓；
  - 依恋度：感谢、关心、亲近 ↑，敌意、驱赶 ↓；
  - 认知张力：催促、报错、出事 ↑，「不急、慢慢来」↓；
  - 亲密张力：「想你、贴贴」之类 ↑；
  - 另补一条「难过、委屈」让效价 ↓：电脑端词表没有悲伤一类。
  - 单维单轮增量夹在 ±0.3 以内。
  - 规则表见 `soul-core/src/emotion.rs` 的 `DIM_RULES`。
- 回归：离开基线时按 S = 基线 + (S − 基线)·e^(−Δt/τ) 回归。
  - 基线：V 0、A 0.15、Dominance 0.5、Affection 0.5、Tension 0.2、Desire 0；
  - τ：V / A 随气质预设，同电脑端；Dominance 120 秒、Tension 90 秒、Desire 30 分钟、Affection 6 小时。
- 后台余韵（Echo Tick）：每次心跳把衰减落实到状态里，长时间没交互的余热自然平复，下次唤醒不会断层跳变。
- 冲激：强度是这一轮六维增量的范数。类别按优先级判：敌意 → 质疑 → 急迫 → 低落 → 亲近 → 欣喜 → 轻微。

**分级注入**：
- **严禁裸数值**，只给自然语言。
- 使用者定「全注入」；电脑端普通对话不注入，这里是有意不同。
- 各级：
  - **L0 潜意识底色**：**每轮都带**。六维坐标映射成一句心境侧写，比如「（当前状态侧写：精神平稳，心情不错，从容自信。）」。
  - **久别重逢**（距上个用户回合 ≥ 12 小时）：加一句「先自然地打个招呼，接上上次的话头」。
  - **L1 瞬时冲激**：这一句冲激强（强度 ≥ 0.25，且不是「轻微」）时，加应对姿态，不给台词。例如质疑时：「（冲激引导：面对质疑或意见分歧，保持自信理性的从容阐述，不必急于退让迎合，也无须对抗。）」
  - **L2 表达门控**，三种情况：
    - Tension ≥ 0.6，或 Arousal ≤ 0.10 → 精炼字数、少铺垫；
    - Affection ≥ 0.65 且 Arousal ≥ 0.55 → 多一点打趣和主动分享；
    - 冲激过载（强度 ≥ 0.45），或 Tension ≥ 0.8 → 先想清楚再开口，意图不明时先确认，不急着抢答。
  - 护栏一句一直带着：「遇代码、核查或排障时，情绪只留在称呼与收尾留白，绝不稀释事实与结论密度。」
- **自主回合**（对应电脑端的主动搭话）：侧写，加上这次挑中的情绪姿态（兜底池 + 灵敏度 + 双轴反复抑制，同电脑端，只给自然语言），再加门控和护栏。
- **瞬态**：只拼进这一轮发给模型的请求，不写进 frames，不进会话历史、检索索引和导出；下一轮重新算、重新拼；一轮里每一步都用同一段。
- 位置：包尾里的「情绪姿态」一段，在 FocusState 之后、记忆段之前，不进 system 前缀。
- **上限**：普通回合 200 token，自主回合 320 token。超了先去掉门控，再去掉重逢、冲激两行；侧写和护栏一直在。
- **开关**：`setEmotionInject`，默认开。关掉以后照样演化、照样给灵境当底色，只是不注入。
- 换了气质预设，下一轮就跟着变。
- 群主的「六维情绪动力学（2+2+2，慢层底流加瞬时波澜）」上游还没发布，等发布后再对齐；这一版的六维取自 MORPH Affect V4。

**公私分域（Safe-Projection）**：
- 手机本机灵魂只有机主一个人，按「私密受控场景」处理，Desire 照常演化。
- 留一个「公开场景」标志 `setEmotionPublicScene(true)`，以后接群聊或远程共享时用。打开以后：
  - Desire 置 0，也不再演化；
  - 对外的 Affection 降级为泛用社交信赖（≤ 0.5）；
  - 侧写不再提亲近、想靠近；
  - `emotionState()` 给的也是对外投影。

| 方法 / 字段 | 同步/挂起 | 抛 | 说明 |
|---|---|---|---|
| `emotionState(): EmotionStateView` | 同步 | — | 读的时候按时间衰减；公开场景下给对外投影 |
| `emotionPresets(): List<EmotionPresetInfo>` | 同步 | — | 5 档：`balanced` / `lively` / `gentle` / `tsundere` / `calm`，文字由内核给 |
| `setEmotionPreset(code: String)` | 同步 | 抛 | 立即生效；不认识的报 `Invalid(field = code)`；整体只读报 `ReadOnly` |
| `setEmotionInject(enabled: Boolean)` | 同步 | 抛 | 情绪进提示词的开关，默认开；整体只读报 `ReadOnly` |
| `setEmotionPublicScene(enabled: Boolean)` | 同步 | 抛 | 公开场景标志，默认关；整体只读报 `ReadOnly`。参数原来叫 `public`，是 ArkTS 保留字、鸿蒙绑定编不过，已改名 |
| `TurnSummary.emotion: EmotionStateView? = null` | | | 用户回合结束时附上；自主、续跑回合为 null |

- `EmotionStateView`：
  - `valence`（-1..1）、`arousal`、`intensity`；
  - **`dominance = 0.5`、`affection = 0.5`、`tension = 0.2`、`desire = 0.0`**（0..1，带默认值）；
  - `dominant`：10 种之一；`dominantLabel`：中文；
  - `preset`；`updatedAt?`；
  - `timeline`：≤ 24 个点；
  - `injectEnabled = true`；`publicScene = false`。
- `EmotionPoint { at, valence, arousal, dominant }`；`EmotionPresetInfo { code, label, description, current }`。
- 界面（调研已同意）：灵境的 D16 导演保留，情绪只当底色叠加；静谧时底色归零；「性格」五档放在灵境设置里。新加的四维怎么上底色，由调研定。
#### C. 审批原因（dshgo H-08）

- `ApprovalRequest` 加 `reasonCode: String? = null`、`reason: String? = null`。
  - 这一版只有 `EXEC_DUPLICATE_SUSPECT`：续跑时，同工具同参数的写操作上次结果不明，再执行要用户确认。
  - `reason` 是内核写好的中文说明，界面原样显示在审批卡标题下面。
- 有 `reasonCode` 时 `sessionGrantable` 恒为 false：这张卡要确认的是「会不会重复」，不顺手放宽同类权限。内核也兜了底：回了 `approveForSession` 也只当允许一次。

#### 版本与数量

- `FFI_API_VERSION = 21`。
- `SoulEngine` 新增 10 个（A 5、B 5），共 162 个；`TurnHandle` 不变，9 个。
- 新记录 9 个：`HygieneCounts`、`HygieneSample`、`HygieneScan`、`HygienePurifyResult`、`HygieneEntry`、`HygieneRestoreResult`、`EmotionStateView`、`EmotionPoint`、`EmotionPresetInfo`。
- 已有输出记录加字段：`TurnSummary` 1 个，`ApprovalRequest` 2 个，都带默认值。
- 没有破坏性变化。
### 1.8 调试接口

`debugPing`、`debugPingAsync`（suspend）、`debugDemoTurn`、`debugCipherRoundtrip`、`debugTlsSelftest`、`debugFail`、`debugPanic`、`debugStressLedger`。

只有 `EngineConfig.debugTools = true`（debug 构建）时可用；否则报 `Invalid(DEBUG_TOOLS_DISABLED)`。正式界面不要调。

### 1.9 回调接口（Kotlin 实现，Rust 调用）

- `EngineEvents`（7 个）：`onTurnStarted`、`onTurnFinished`、`onDoctorReport`、`onHeartbeat`、`onInboxChanged`、`onReadOnly`、`onAttention`
- `TurnObserver`（9 个）：`onState`、`onText`、`onReasoning`、`onTool`、`onAskUser`、`onApproval`、`onUsage`、`onMemoryRecall`（FFI 17）、`onFinished`
- `SecretCipher`（2 个）：`encrypt`、`decrypt`（由 `KeystoreCipher` 实现）
- `RemoteObserver`（11 个，FFI 18）：见 §1.18 F 节。拉取式的 Rust 实现是 `RemoteEventQueue.observer()`
- FFI 16 起，这三个接口也有 Rust 实现：`memoryKeyCipher`、`TurnEventQueue.observer()`、`EngineEventQueue.events()`，见 §1.16。

回调约定：
- 回调都在引擎专用的分发线程 `soul-ui-dispatch` 上按先后顺序执行。
- 回调里不许阻塞，不许同步调用引擎；出错要吞掉，不许抛回 Rust。
- 每个回合的 `onFinished` 恰好一次，之后不再有回调。
- 文本批次的 `seq` 连续（约 64 字或 50ms 一批）。

## 2. 状态流与回调桥（Kotlin 侧）

| 位置 | 暴露的东西 | 说明 |
|---|---|---|
| `AgentSoulApp.engineHolder` | `suspend engine(): SoulEngine` | 第一次用到时在 IO 线程打开，之后一直复用。数据根是 `filesDir/agentsoul`，缓存是 `cacheDir/agentsoul` |
| `EngineHolder.events`（`EngineEventsBridge`） | `events: SharedFlow<EngineEvent>` | 包括 `TurnStarted`、`TurnFinished`、`Doctor`、`Heartbeat`、`InboxChanged`、`ReadOnly`、`Attention`。缓冲 64 条，满了丢最旧的 |
| | `readOnly: StateFlow<ReadOnlyState?>` | 只读告警，界面要常驻显示 |
| | `lastDoctor: StateFlow<DoctorReport?>` | 最近一次推送的体检报告 |
| | `activeTurns: StateFlow<Set<String>>` | 正在跑的回合 id，`TurnService` 据此启停 |
| | `hooks: Hooks?` | `turnStarted`、`attention` 两个钩子，由 `AgentSoulApp` 挂上 |
| `TurnSession`（每个回合一个，实现 `TurnObserver`） | `ui: StateFlow<TurnUiState>` | `turnId`、`state`、`text`、`reasoning`、`tools`（按 `callId` 合并）、`usage`、`finished`、`pendingAsk`、`pendingApproval`、`chunks` / `lastSeq` / `outOfOrder`、`callbacksAfterFinish` |
| `AgentSoulApp` | `appVisible`、`appScope` | 回到前台：`setAppVisible(true)` 并发一次 `heartbeat(Foreground)`；切到后台：`setAppVisible(false)`；冷启动：`heartbeat(ColdStart)`，再 `WorkScheduler.schedule` |

协作边界：

- **`TurnService`**（dataSync 前台服务）
  - App 在前台、回合开始时，由 `hooks.turnStarted` 启动；自主回合不启动。
  - `onStartCommand` 先无条件 `startForeground`，再看 `activeTurns`，为空就停。
  - 常驻通知上的「停止」调 `cancelTurn`；`onTimeout` 时取消回合；回合期间持有 PARTIAL_WAKE_LOCK，最多 30 分钟。
  - 界面**不要**自己启停这个服务，也不要靠页面存活来保活回合：ViewModel 销毁时只 `close()` 句柄，不取消回合。
- **WorkManager**
  - `soul-heartbeat`（`HeartbeatWorker`）只跑 S1–S7。
    - 其中 S2h 是记忆自净定期扫描（K-15，★ 手机独有，电脑端只能手动扫），排在 S2 之后。
    - 只在 `Periodic` / `Manual` 触发时跑；隔 24 小时以上才扫；剩余截止时间不到 3 秒就留到下次。
    - 只读全量扫，数出还没隔离的候选，写进 `hub/echo-hygiene-hint.json`；绝不自动隔离，也不进提示词和收件箱。
    - 结果先在 `HeartbeatOutcome.steps` 里 S2h 一步的 `note` 带出来；下一版 FFI 加 `hygieneHint()` 读这个文件，给治理页上角标。
  - `soul-autonomy`（`AutonomyWorker`）只跑 S8，要求联网，只在自主开关打开时排期。
  - 每次的截止时间是 9 分钟，一律返回 success，不追补。
  - 界面**不要**自己排周期任务；改了自主设置后调 `WorkScheduler.schedule(context, engine)`。
- **后台提醒**：ask_user 或审批在后台等着时，引擎发 `onAttention` → `hooks.attention` → `TurnService.notifyAttention`，走高优先级渠道 `attention`。

## 3. 新版 UI 必须遵守的红线与待接状态

### 3.1 不可放进 UI 层的判断

下面这些都由 Rust 决定，界面只展示结果。

1. **能力等级与审批**：哪些动作要批准、能不能执行，由能力闸判定。界面不许自动批准，也不许绕过。
2. **账本闸门**：promise 和 lead 的规则、谁是当前主导、引用格式的校验，都在引擎里。界面只把 `code` 和 `detail` 给人看。
3. **中断与结果不明**：永不自动重发。只有用户选了「续跑」或「放弃」才动。
4. **密钥**：key 明文只在输入框里待到提交，提交后立刻清空。不进 `rememberSaveable`，不进日志和剪贴板。界面拿不到 key，也不该缓存 key。
5. **导出拦截**：拦不拦由引擎的扫描决定；被拦时一个字节都不写，界面只列出位置。
6. **心跳、自主、续接**：时机和预算都在引擎里。界面只负责开关和看结果。
7. **门牌**：账本引用的底层写法固定是 `墨:<行号>`，和电脑端通用。界面可以显示成「<账本名> 第 N 行」，但交给引擎的永远是门牌原文。
8. **一个会话同时只有一个回合**：回合进行中再发消息是插话（`steer`），不是开新回合。

### 3.2 必须处理的交互状态

| 状态 | 来源 | 界面要做的 |
|---|---|---|
| 结果不明（Unconfirmed） | `TurnOutcome.Unconfirmed`、`InterruptedTurn.kind = Unconfirmed`、`Network(AfterSend)` | 明确告诉用户「请求已发出、结果不明」；给出「续跑」和「放弃」；不自动重发 |
| 中断续跑 | `pendingResolutions()` | 横幅给出「续跑」和「放弃」，选了调 `resolveInterrupted`。用户直接发新消息 = 放弃 |
| 等用户回答（`WaitingUser`） | `TurnState.WaitingUser` + `onAskUser` | 弹窗。界面重建后用 `attachObserver` 重放挂起的问题，再 `answer(askId, …)` |
| 等批准（`WaitingApproval`） | `TurnState.WaitingApproval` + `onApproval` | 弹窗写明动作和等级，给出批准和拒绝；重建后同样会重放 |
| 回合在跑时界面重建 | `activeTurns()` + `turnHandle` + `attachObserver` | 接回流式输出和挂起的弹窗 |
| 只读告警 | `readOnly` 状态流、`status().readOnly`（`Whole` / `LedgerOnly`）、`onReadOnly` | 常驻提示；此时写操作会报 `ReadOnly` |
| 账本长文 | `LedgerEntryView.text`（全文） | 折叠显示，可以展开全文，不截断 |
| 对话 Markdown 渲染 | 助手回复的文本 | **待办**：现在按纯文本显示。新界面要渲染 Markdown（标题、列表、代码块、复制代码），还要照顾流式输出途中不完整的语法 |
| 密钥失效 | `KeyState.NeedsReentry`、`Cipher` | 提示重新输入 key |
| 首启没做完 | `status().onboardingDone = false` | 先走首启 |
| 远程灵魂断开 / 重连中 | `onConnection`、`remoteStatus().state` | 常驻显示状态和 `errorCode` 对应的说明；`Reconnecting` 显示倒计时。**不要**自动切回本机灵魂（§1.18 H） |
| 远程回合结果不明 | `RemoteTurnEnd.unconfirmed = true` | 提示「已发出，结果不明，重连后看结果」，不自动重发。用户手动重发时用原来的 `requestId` |
| 远程审批、提问 | `onPermission`、`onElicitation`、`onRequestWithdrawn` | 审批只给「允许一次」「拒绝」两个按钮：`canAllow = false` 时不显示允许；`canReject = false` 时拒绝按钮写成「拒绝并停下这一轮」。url 提问先给用户看主机名和完整网址，同意后在系统浏览器里打开。收到撤回就收起卡片 |
| 通知权限 | Android 13 起的 `POST_NOTIFICATIONS` | 第一次发消息时申请；用户拒了也照常能用 |
