# AgentSoul iOS 应用（SwiftUI）

手机端 AgentSoul 的 iOS 版，界面照安卓版的 MVP 做，文案照抄安卓版。Rust 内核经 `../SoulCore`（UniFFI 生成的 Swift 绑定 + XCFramework）接入。分工和完成标准见 `android-port/PLATFORMS-PLAN.md`。

## 目录

| 路径 | 内容 |
|---|---|
| `project.yml` | XcodeGen 工程描述。`.xcodeproj` 不提交，用 `xcodegen generate` 生成 |
| `AgentSoul/App/` | 入口 `AgentSoulApp`、`AppDelegate`（登记后台任务、接通知代理）、全局状态 `AppModel`（选引擎，进程里唯一一份 `AppModel.shared`）、`RootView`（只读横幅 + 向导 / 底栏四页）、预览 |
| `AgentSoul/Platform/` | 平台能力：`Notifier`（提示音与语音播报）、`LocalAlerts`（后台本地通知、点通知回来）、`HeartbeatScheduler`（系统周期心跳） |
| `AgentSoul/Engine/EngineApi.swift` | **界面唯一依赖的接口**，类型都是 App 自己的，不 import SoulCore |
| `AgentSoul/Engine/LiveEngine.swift` | 真引擎适配层：SoulCore 绑定 → EngineApi；整个文件包在 `#if canImport(SoulCore)` 里 |
| `AgentSoul/Engine/FakeEngine.swift` | 假引擎：内存数据、定时吐字。用于预览、UI 测试和没链 SoulCore 的时候 |
| `AgentSoul/Engine/ChatGrouping.swift` | 纯逻辑：帧分组、工具组标题、状态和类型的中文（照安卓 ChatItems.kt） |
| `AgentSoul/UI/` | 各个屏幕：首启向导、对话、会话列表、账本（含写一条）、事件（收件箱）、设置、模型与供应商、心跳、提示与语音、灵魂方舟、关于 |
| `AgentSoulUITests/` | XCUITest：`SmokeTests`（启动看到向导第一步；假引擎下发一句话能看到流式回复）、`AppFlowTests`（只读横幅、收件箱、账本写一条、导出被拦、立即心跳、提示与语音） |

## MVP 屏幕

- **首启三步**：认识（它叫什么、怎么称呼你、账本名）→ 配置模型（就是「模型与供应商」页）→ 启程。
- **对话**：
  - 流式显示，可以停止；
  - 回合进行中再发就是插话；
  - 思考过程和工具调用默认折叠；
  - 能回答 ask_user，能批准或拒绝工具调用；
  - 结果不明、被中断时只提示，**不自动重发**。
- **会话列表**：新建、切换、重命名（只改本机显示名，同安卓）、删除（要输入会话名确认）。
- **只读告警横幅**：常驻最顶上，绑 `EngineBus.readOnly`。整体只读用错误色、账本只读用警示色，文案照安卓，下面一句「怎么办」。
- **记忆 → 账本**：最近 100 行，新的在上；长文折叠；同步进来的行标「来自 <电脑名>」。
  - 上面有「写一条」：类型（八种全集，含 container，每种一句说明）、正文、引用（只填行号就写成门牌 `墨:<行号>`）、感受（可空）、写入者会话（默认最近活动的会话）。
  - promise / lead 的闸门提示照安卓；闸门本身在引擎里，被拦下时原文留着。账本只读时整块置灰并说明。
- **事件 → 收件箱**：底栏角标是 `EngineBus.unreadInbox`。列出层级、标题、事实、理由、状态、审核截止和超时标记、宪章结论；能标已读、回复某一条，顶上能不针对哪一条给灵魂留一句话，还有「立即心跳（读上报）」。
- **设置**：
  - 模型与供应商：内置和自定义（openai 兼容）供应商、存 / 清 key、测试连接、探测模型、点一个模型选用；
  - 心跳：「立即心跳」（manual）显示每一步的结果；定时心跳的排期、系统周期任务排上没有、为什么没排上；
  - 提示与语音：照安卓 NotifyScreen。总开关、音量、冷却、两类事件（开关 / 最短回合时长 / 提示音或念一句话 / 文案）、自主回合也响；朗读引擎（本机 / BreezeBlue / 在线 API）及参数、一键模板；语音密钥只存不显，「需要重新输入」会标出来；测试、试听；
  - 灵魂方舟：导出。被拦时列出扫到密钥的位置和类型；没被拦就用系统「存储到文件」保存，显示文件数和大小，存完（或取消）删掉缓存那份；
  - 外观：先用默认主题，跟随系统明暗，深色「深海鲸歌」，浅色「天青宋韵」；
  - 关于与诊断。

## 平台能力

- **提示音与语音播报（`Platform/Notifier.swift`）**：订阅 `EngineBus` 的 `turnEnded` / `attention`，该不该响交给引擎判（`notifyTurnEnded` / `notifyAttention`）。
  - 提示音放 `notifyChimeWav` 的 WAV，在线朗读放 `notifySynthesize` 的音频，都用 `AVAudioPlayer(data:)`；本机朗读用 `AVSpeechSynthesizer`。合成失败、超过 20 秒、放不出来，一律退回默认提示音。同一时刻只放一条。
  - 音频会话用 `.ambient`：和别的 App 混音，不打断正在放的音乐；跟随静音开关，静音时不出声（对应安卓「勿扰模式下不出声」）。
  - iOS 放不了 OGG，在线语音的格式请选 wav 或 mp3。
- **后台提醒（`Platform/LocalAlerts.swift`）**：App 不在前台时，「AgentSoul 在等你回答」「AgentSoul 需要你批准」、收件箱过期、回合结束各发一条本地通知。
  - App 在后台放不出声音（没开 audio 后台模式），所以后台发的通知在引擎说该响时带系统提示音；前台不发通知，只由 Notifier 放，不会响两声。
  - 通知权限在第一次发消息时才问，结果用 `reportPlatform` 报给引擎；UI 测试里不问。
  - 点通知：收件箱类切到「事件」页；对话类切到对话页，并把会话 id 放在 `AppModel.chatSessionRequest`，由对话页切过去。
- **系统周期心跳（`Platform/HeartbeatScheduler.swift`）**：两个 `BGAppRefreshTask`。
  - `dev.agentsoul.mobile.heartbeat` 跑 S1–S7（periodic）；`dev.agentsoul.mobile.autonomy` 只跑 S8（autonomyPeriodic），只在引擎说自主打开时排。
  - 在 `AppDelegate` 里登记（必须在启动完成之前）；冷启动、每次被叫醒时按 `heartbeatPolicy()` 排下一次；切到后台时没排着就补排。排上后 `reportPlatform(periodicScheduled: true)`。
  - 每次传 25 秒的截止时间，到点停在步骤边界上；系统提前收回时先交差，不等 Rust。
  - 冷启动心跳（`coldStart`）和回前台心跳（`foreground`，第一次 active 不补）沿用第一阶段的接法，没有重复。
  - Info.plist 的 `UIBackgroundModes: [fetch]` 和 `BGTaskSchedulerPermittedIdentifiers` 由 `project.yml` 的 `info:` 生成，见那里的注释。

### 周期心跳的限制（K1）和做不到的

- **系统不保证准时**：`earliestBeginDate` 只是「最早不早于」，实际可能晚几个小时；开着低电量模式、关了「后台 App 刷新」、很久没打开 App、或者用户在多任务界面把 App 划掉了，可能整天都不跑。没有「错过」这回事，不追补；回前台的心跳（10 分钟去抖由引擎判）兜底。
- **每次只有约 30 秒**：S1–S7 一般够；自主（S8）要联网跑一轮模型，30 秒里经常跑不完，会在截止时间停下，下次再说。安卓的自主任务有 9 分钟，iOS 做不到。
- **自主开关**：iOS 版现在没有「自主」设置页（`EngineApi` 里没有 autonomySettings / setAutonomy），所以自主默认关着、只排定时心跳；引擎那边打开了自主才会排自主任务。
- 模拟器上 `BGTaskScheduler` 不可用，设置 → 心跳会显示「没排上」和原因；真机上才会排。

## 引擎怎么选

`AppModel.boot()` 按下面的顺序选：

1. 启动参数 `-ui-testing`：用假引擎，从首启开始。再加 `-onboarded`，就跳过首启，并预先选好免 key 的「本机模拟」供应商。
2. 链了 SoulCore：用真引擎。数据根是 `Application Support/AgentSoul`，缓存是 `Caches/AgentSoul`，加密器是 `KeychainCipher()`。打不开就显示原因，**不会悄悄换成假数据**。
3. 没链 SoulCore：用假引擎，顶部常驻「演示模式」横幅。

## 生成与测试（只能在 macOS 上做）

本机是 Windows，没有 Xcode，编译和测试都在 CI（GitHub Actions macOS 运行器）上跑，工作流由主会话维护。

```sh
# 1. 先按 ../SoulCore/README.md 用 xtask 生成 XCFramework 和 Swift 绑定
# 2. 生成工程
brew install xcodegen
cd mobile/ios/AgentSoul
xcodegen generate
# 3. 编译 + UI 测试（模拟器）
xcodebuild test -project AgentSoul.xcodeproj -scheme AgentSoul \
  -destination 'platform=iOS Simulator,name=iPhone 15' CODE_SIGNING_ALLOWED=NO
```

SoulCore 还没准备好时，可以删掉 `project.yml` 里的 `packages` 和 `dependencies` 两段，只编界面。这时 App 用假引擎，演示模式。

## 红线（同安卓）

- key 明文只在输入框里待到提交，提交后立刻清空；不进日志，不进 UserDefaults。
- 能力等级、审批、账本闸门、导出拦截都由 Rust 决定，界面不替它做判断。
- 结果不明永不自动重发；一个会话同时只有一个回合。
- 界面文件不 import SoulCore，只认 `EngineApi`。
