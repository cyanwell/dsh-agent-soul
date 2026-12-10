import SwiftUI

enum AppTab: Hashable {
    case chat, memory, settings
}

/// App 级状态：用哪个引擎、首启做没做、当前底栏页。
@MainActor
final class AppModel: ObservableObject {
    let engine: EngineApi
    /// UI 测试（启动参数 -ui-testing）用假引擎，界面不标「演示模式」。
    let uiTesting: Bool
    @Published var status: AppStatus?
    @Published var startupError: String?
    @Published var tab: AppTab = .chat

    init(engine: EngineApi, uiTesting: Bool = false) {
        self.engine = engine
        self.uiTesting = uiTesting
    }

    /// 选引擎：
    /// - 启动参数 `-ui-testing`：假引擎，从首启开始；再加 `-onboarded` 就跳过首启、能直接对话；
    /// - 链了 SoulCore：真引擎，打不开就报错，不悄悄换成假数据；
    /// - 没链 SoulCore：假引擎（演示模式）。
    static func boot() -> AppModel {
        let args = ProcessInfo.processInfo.arguments
        if args.contains("-ui-testing") {
            return AppModel(engine: FakeEngine(onboarded: args.contains("-onboarded")), uiTesting: true)
        }
        // 当单元测试的宿主（SoulCoreHostedTests）时不开真引擎：测试自己在临时目录里开引擎，宿主别去碰真数据目录
        if ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil {
            return AppModel(engine: FakeEngine(onboarded: true), uiTesting: true)
        }
        #if canImport(SoulCore)
        do {
            return AppModel(engine: try LiveEngine.open())
        } catch {
            let m = AppModel(engine: FakeEngine(onboarded: false))
            m.startupError = "引擎没能启动：" + describeError(error)
            return m
        }
        #else
        return AppModel(engine: FakeEngine(onboarded: false))
        #endif
    }

    /// 演示模式：没接上真引擎，数据是假的。
    var isDemo: Bool { engine.kind == "fake" && !uiTesting }

    func refresh() async {
        do {
            status = try await engine.status()
        } catch {
            startupError = describeError(error)
        }
    }
}
