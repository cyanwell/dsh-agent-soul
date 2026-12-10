# AgentSoul iOS 应用（SwiftUI）

手机端 AgentSoul 的 iOS 版，界面照安卓版的 MVP 做，文案照抄安卓版。Rust 内核经 `../SoulCore`（UniFFI 生成的 Swift 绑定 + XCFramework）接入。分工和完成标准见 `android-port/PLATFORMS-PLAN.md`。

## 目录

| 路径 | 内容 |
|---|---|
| `project.yml` | XcodeGen 工程描述。`.xcodeproj` 不提交，用 `xcodegen generate` 生成 |
| `AgentSoul/App/` | 入口 `AgentSoulApp`、全局状态 `AppModel`（选引擎）、`RootView`（向导 / 底栏三页）、预览 |
| `AgentSoul/Engine/EngineApi.swift` | **界面唯一依赖的接口**，类型都是 App 自己的，不 import SoulCore |
| `AgentSoul/Engine/LiveEngine.swift` | 真引擎适配层：SoulCore 绑定 → EngineApi；整个文件包在 `#if canImport(SoulCore)` 里 |
| `AgentSoul/Engine/FakeEngine.swift` | 假引擎：内存数据、定时吐字。用于预览、UI 测试和没链 SoulCore 的时候 |
| `AgentSoul/Engine/ChatGrouping.swift` | 纯逻辑：帧分组、工具组标题、状态和类型的中文（照安卓 ChatItems.kt） |
| `AgentSoul/UI/` | 各个屏幕：首启向导、对话、会话列表、账本、设置、模型与供应商、关于 |
| `AgentSoulUITests/` | XCUITest：启动看到向导第一步；假引擎下发一句话能看到流式回复 |

## MVP 屏幕

- **首启三步**：认识（它叫什么、怎么称呼你、账本名）→ 配置模型（就是「模型与供应商」页）→ 启程。
- **对话**：
  - 流式显示，可以停止；
  - 回合进行中再发就是插话；
  - 思考过程和工具调用默认折叠；
  - 能回答 ask_user，能批准或拒绝工具调用；
  - 结果不明、被中断时只提示，**不自动重发**。
- **会话列表**：新建、切换、重命名（只改本机显示名，同安卓）、删除（要输入会话名确认）。
- **记忆 → 账本**：最近 100 行，新的在上；长文折叠；同步进来的行标「来自 <电脑名>」。
- **设置**：
  - 模型与供应商：内置和自定义（openai 兼容）供应商、存 / 清 key、测试连接、探测模型、点一个模型选用；
  - 外观：先用默认主题，跟随系统明暗，深色「深海鲸歌」，浅色「天青宋韵」；
  - 关于与诊断。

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
