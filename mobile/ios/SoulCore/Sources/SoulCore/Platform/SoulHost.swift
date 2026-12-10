import Foundation

/// 引擎的数据根和缓存根。
public struct SoulPaths: Sendable, Equatable {
    /// 数据根：会话、账本、配置、加密后的密钥都在这里。标准位置是 `Application Support/AgentSoul`。
    public var dataRoot: URL
    /// 缓存根：可以随时被系统清掉的东西。标准位置是 `Caches/AgentSoul`。
    public var cacheDir: URL

    public init(dataRoot: URL, cacheDir: URL) {
        self.dataRoot = dataRoot
        self.cacheDir = cacheDir
    }

    /// 目录名。iOS 的文件系统区分大小写，App 和测试都要用这一个名字。
    public static let directoryName = "AgentSoul"

    /// 标准位置：`Application Support/AgentSoul` 和 `Caches/AgentSoul`。
    /// Application Support 会进 iCloud / 电脑备份；里面的 API Key 是用本机 Keychain 的密钥加密的，
    /// 恢复到别的设备上解不开，引擎会提示重新输入，账本和会话则跟着备份走。
    public static func standard(fileManager: FileManager = .default) throws -> SoulPaths {
        let support = try fileManager.url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
        let caches = try fileManager.url(for: .cachesDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
        return SoulPaths(
            dataRoot: support.appendingPathComponent(directoryName, isDirectory: true),
            cacheDir: caches.appendingPathComponent(directoryName, isDirectory: true)
        )
    }

    /// 建好两个目录（已存在不算错）。
    public func createDirectories(fileManager: FileManager = .default) throws {
        try fileManager.createDirectory(at: dataRoot, withIntermediateDirectories: true)
        try fileManager.createDirectory(at: cacheDir, withIntermediateDirectories: true)
    }
}

/// 帮界面开引擎的便利入口：建目录、组 `EngineConfig`、配上 Keychain 加密器和事件中心。
///
/// ```swift
/// let host = try SoulHost.open(debugTools: isDebugBuild)
/// let sessions = host.engine.listSessions(filter: SessionFilter(archived: false))
/// for await event in host.events.subscribe() { ... }
/// ```
///
/// 同一个数据根同一时刻只能有一个引擎（第二个会报 `SoulError.Busy(code: "ENGINE_OPEN")`）。
/// `SoulHost` 释放时 Rust 侧的引擎跟着释放，单写锁也一起放掉。
public final class SoulHost: @unchecked Sendable {
    public let engine: SoulEngine
    public let events: EngineEventsHub
    public let cipher: SecretCipher
    public let paths: SoulPaths
    public let config: EngineConfig

    private init(engine: SoulEngine, events: EngineEventsHub, cipher: SecretCipher, paths: SoulPaths, config: EngineConfig) {
        self.engine = engine
        self.events = events
        self.cipher = cipher
        self.paths = paths
        self.config = config
    }

    /// 打开引擎。
    /// - Parameters:
    ///   - paths: 默认 `SoulPaths.standard()`。
    ///   - cipher: 默认 `KeychainCipher()`。
    ///   - events: 默认新建一个 `EngineEventsHub`。
    ///   - appVersion: 默认取 Info.plist 的 `CFBundleShortVersionString`。
    ///   - debugTools: 只有 debug 构建才填 true；为 false 时所有 `debug*` 接口都会拒绝执行。
    ///   - locale: 默认取系统当前语言，写成 `zh-CN` 这种形式。
    public static func open(
        paths: SoulPaths? = nil,
        cipher: SecretCipher = KeychainCipher(),
        events: EngineEventsHub = EngineEventsHub(),
        appVersion: String = SoulHost.bundleVersion,
        debugTools: Bool = false,
        locale: String = SoulHost.currentLocaleTag
    ) throws -> SoulHost {
        let p = try paths ?? SoulPaths.standard()
        try p.createDirectories()
        let config = engineConfig(paths: p, appVersion: appVersion, debugTools: debugTools, locale: locale)
        let engine = try SoulEngine.open(config: config, cipher: cipher, events: events)
        return SoulHost(engine: engine, events: events, cipher: cipher, paths: p, config: config)
    }

    /// 关掉引擎再用原来的配置、加密器和事件中心重新打开（FFI 17 `shutdown`，UI-CONTRACT §1.17 H），返回新的 `SoulHost`。
    ///
    /// - 方舟还原（`arkRestore`）返回 `restartRequired = true` 之后调它：新引擎打开时会换上暂存的还原，
    ///   结果写在新引擎的 `bootstrapReport().restoreNote`。
    /// - 在跑的回合会被取消，观察者照常收到 `onFinished`；事件中心沿用，订阅者不用重新订阅。
    /// - 之后不要再用旧的 `SoulHost`：它的引擎调用会报 `SoulError.Busy(code: "ENGINE_CLOSED")`。
    /// - 同步，最多阻塞 `timeoutMs` 再加打开引擎的时间，不要在主线程上调（放进后台 Task）。
    public func restart(timeoutMs: UInt32 = 3000) throws -> SoulHost {
        _ = engine.shutdown(timeoutMs: timeoutMs)
        let next = try SoulEngine.open(config: config, cipher: cipher, events: events)
        return SoulHost(engine: next, events: events, cipher: cipher, paths: paths, config: config)
    }

    /// 组 `EngineConfig`。`androidApi` 在 iOS 上填 0；内核据此在展示用的文字里改写成 iOS 的平台名。
    public static func engineConfig(paths: SoulPaths, appVersion: String = SoulHost.bundleVersion, debugTools: Bool = false, locale: String = SoulHost.currentLocaleTag) -> EngineConfig {
        EngineConfig(
            dataRoot: paths.dataRoot.path,
            cacheDir: paths.cacheDir.path,
            appVersion: appVersion,
            deviceModel: deviceModel,
            androidApi: 0,
            locale: locale,
            debugTools: debugTools
        )
    }

    /// Info.plist 里的版本号；拿不到（例如在测试包里）是 `0.0.0`。
    public static var bundleVersion: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.0.0"
    }

    /// 当前语言，`zh-CN` 这种形式（安卓传的是 `Locale.toLanguageTag()`）。
    public static var currentLocaleTag: String {
        Locale.current.identifier.replacingOccurrences(of: "_", with: "-")
    }

    /// 机型标识，例如 `iPhone15,2`；模拟器上取它模拟的机型。
    public static var deviceModel: String {
        if let sim = ProcessInfo.processInfo.environment["SIMULATOR_MODEL_IDENTIFIER"], !sim.isEmpty {
            return sim + " (Simulator)"
        }
        var info = utsname()
        uname(&info)
        let machine = withUnsafeBytes(of: &info.machine) { raw -> String in
            let bytes = raw.prefix { $0 != 0 }
            return String(decoding: bytes, as: UTF8.self)
        }
        return machine.isEmpty ? "unknown" : machine
    }
}
