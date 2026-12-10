# SoulCore（iOS）

AgentSoul 的 Rust 内核（soul-core / soul-llm / soul-ffi）在 iOS 上的 SwiftPM 包。和安卓共用同一个内核，接口契约见 `mobile/UI-CONTRACT.md`（FFI 16）。

`TurnStream` / `EngineEventsHub` 推出的事件，用的是生成的 `TurnEvent` / `EngineEvent` 枚举（§1.16）。这和鸿蒙拉取队列用的是同一套枚举。iOS 上回调能直接跨线程，所以照旧用回调；想用 `TurnEventQueue` 拉取也可以。

## 目录

```
mobile/ios/SoulCore/
├── Package.swift                     iOS 15+；SoulFFI（binaryTarget）→ SoulCore → SoulCoreTests
├── Artifacts/SoulFFI.xcframework     xtask 生成，不提交
├── Sources/SoulCore/
│   ├── Generated/soul_ffi.swift      xtask 生成，不提交
│   └── Platform/                     平台层（手写）
│       ├── KeychainCipher.swift      SecretCipher：Keychain 存 AES-256 密钥 + CryptoKit AES-GCM
│       ├── TurnStream.swift          TurnObserver → AsyncStream<TurnEvent> + TurnSnapshot
│       ├── EngineEventsHub.swift     EngineEvents → 多订阅的 AsyncStream<EngineEvent> + 当前状态
│       └── SoulHost.swift            开引擎的便利入口：SoulPaths（Application Support/AgentSoul）、EngineConfig
└── Tests/SoulCoreTests/              XCTest，在 iOS 模拟器上跑
```

## 生成物：`cargo xtask ios` 要产出的东西

两样东西必须出自同一次构建：UniFFI 的契约校验和要和 .a 里的符号对得上，否则启动时会报 `apiChecksumMismatch`。

1. `Artifacts/SoulFFI.xcframework`
   - 三个切片：`ios-arm64`（`aarch64-apple-ios`）和 `ios-arm64_x86_64-simulator`（`aarch64-apple-ios-sim` 与 `x86_64-apple-ios` 用 lipo 合并）。
   - 每个切片放 `libsoul_ffi.a`，`Headers/` 里放 `soul_ffiFFI.h` 和 **`module.modulemap`**。注意：uniffi-bindgen 生成的文件名是 `soul_ffiFFI.modulemap`，要改名成 `module.modulemap`。
   - Clang 模块名必须是 `soul_ffiFFI`：生成的 Swift 里写的是 `#if canImport(soul_ffiFFI) import soul_ffiFFI`。
2. `Sources/SoulCore/Generated/soul_ffi.swift`：UniFFI 库模式生成的 Swift 绑定。

链接：Rust 侧需要 `Security`（getrandom 的随机数）和 `CoreFoundation`（iana-time-zone 读时区），已经写在 `Package.swift` 的 `linkerSettings` 里。

## 测试

```sh
cargo xtask ios          # 先产出上面两样东西
cd mobile/ios/SoulCore
xcodebuild test -scheme SoulCore -destination 'platform=iOS Simulator,name=iPhone 15'
```

- `FfiRoundTripTests` 对应安卓的 `FfiRoundTripTest`，覆盖以下内容：
  - FFI 版本 16、UniFFI 0.33.0；
  - 用 Keychain 加密器开引擎，API Key 不落明文、重开能解开、密钥没了要求重新输入；
  - 建会话、账本写读；
  - 不联网的流式回合（`debugDemoTurn`）：按顺序、恰好结束一次、可取消；
  - 错误类型映射、panic 后引擎还活着、同一数据根第二次打开报 `Busy`。
- `PlatformTests` 不开引擎，单测 KeychainCipher、TurnStream 和 EngineEventsHub。
- 全程不联网，不碰真 key。测试里的假 key 都带 `fake-EXAMPLE` 字样。
- 每个用例用独立的临时数据根和独立的 Keychain service，收尾时删掉。
- 已知风险：模拟器上没有 host App 的测试包，访问 Keychain 可能报 `errSecMissingEntitlement`（-34018）。KeychainCipher 会把这个状态码原样写进错误信息。真遇到了，就给测试 target 配一个 host App。

## 给 App 用

```swift
import SoulCore

let host = try SoulHost.open(debugTools: isDebugBuild)   // 默认：SoulPaths.standard() + KeychainCipher() + EngineEventsHub()
let session = try host.engine.createSession(title: nil)
let stream = TurnStream()
let handle = try host.engine.startTurn(sessionId: session.sessionId, input: input, observer: stream)
for await event in stream.events { /* .text / .tool / .askUser / .approval / .finished … */ }
```

- 数据根：`Application Support/AgentSoul`，缓存：`Caches/AgentSoul`。
  - iOS 的文件系统区分大小写，App 和测试都用 `SoulPaths.directoryName`。
  - Application Support 会进备份。API Key 是用本机 Keychain 里的密钥加密的（`ThisDeviceOnly`），恢复到别的设备上解不开，引擎会提示重新输入；账本和会话会跟着备份走。
- 回调都在 Rust 的派发线程上到达。要更新界面，自己切到主线程。
- Swift 没有 `close()`：`SoulEngine` 最后一个引用释放时，Rust 侧的引擎跟着释放，单写锁也一起放掉。
