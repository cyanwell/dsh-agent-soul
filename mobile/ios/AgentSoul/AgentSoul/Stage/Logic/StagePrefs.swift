import Combine
import Foundation

/*
 * 灵境的本机偏好：照安卓 ui/stage/StagePrefs.kt 翻译。只存手机本地，不和电脑端同步。
 * - companionInChat：对话页显示伴随灵境，默认开。入口在「外观」页（CompanionSettingCard）。
 * - companionExpanded：伴随条展开成小舞台，默认收起；用户展开过就记住。
 *
 * 和 Kotlin 不一样的地方：
 * - 存储：安卓 SharedPreferences（文件 "stage"）；这里用 UserDefaults.standard，键名和安卓一致：
 *   companion_in_chat、companion_expanded。
 * - StateFlow<StageUiPrefs> → ObservableObject 的 @Published state；StagePrefs.get(context) → StagePrefs.get() / StagePrefs.shared。
 * - 带 -ui-testing 启动参数时（UI 测试）改用单独的 suite（同 SessionTitles），每次启动清掉这两个键，从默认值开始。
 * - 只在主线程用（SwiftUI 直接 @ObservedObject StagePrefs.shared）。
 */

/// 灵境的本机偏好值。
struct StageUiPrefs: Equatable {
    var companionInChat: Bool
    var companionExpanded: Bool

    init(companionInChat: Bool = true, companionExpanded: Bool = false) {
        self.companionInChat = companionInChat
        self.companionExpanded = companionExpanded
    }
}

final class StagePrefs: ObservableObject {
    static let shared = StagePrefs()

    /// 同安卓 StagePrefs.get(context)。
    static func get() -> StagePrefs { shared }

    private static let kInChat = "companion_in_chat"
    private static let kExpanded = "companion_expanded"

    @Published private(set) var state: StageUiPrefs

    private let defaults: UserDefaults

    private convenience init() {
        let d: UserDefaults
        if ProcessInfo.processInfo.arguments.contains("-ui-testing") {
            d = UserDefaults(suiteName: "dev.agentsoul.uitesting") ?? .standard
            d.removeObject(forKey: StagePrefs.kInChat)
            d.removeObject(forKey: StagePrefs.kExpanded)
        } else {
            d = .standard
        }
        self.init(defaults: d)
    }

    /// 单元测试可以传自己的 UserDefaults。
    init(defaults: UserDefaults) {
        self.defaults = defaults
        state = StageUiPrefs(
            companionInChat: defaults.object(forKey: StagePrefs.kInChat) as? Bool ?? true,
            companionExpanded: defaults.object(forKey: StagePrefs.kExpanded) as? Bool ?? false
        )
    }

    func setCompanionInChat(_ on: Bool) {
        defaults.set(on, forKey: StagePrefs.kInChat)
        state.companionInChat = on
    }

    func setCompanionExpanded(_ on: Bool) {
        defaults.set(on, forKey: StagePrefs.kExpanded)
        state.companionExpanded = on
    }
}
