import SwiftUI

/// 低功耗（U-05，照电脑端 3.1.0 纯白极简低功耗；安卓 ThemePrefs.lowPower、鸿蒙 LOW_POWER_KEY 是同一件事）。
/// iOS 没有背景图，也没有 App 自己的动效档，所以低功耗在这里就是：灵境和伴随条按「减弱动态效果」处理
/// （静态立绘、光丝和头像描边不呼吸、展开收起不做动画），界面不再空转刷新。
/// 只是盖在上面的一层：关掉后回到跟随系统「减弱动态效果」。
enum LowPowerPrefs {
    /// UserDefaults 键（@AppStorage 用）。默认关。
    static let key = "soul.lowPower"
}

private struct SoulStillKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    /// 灵境该不该静止：系统「减弱动态效果」或者 App 的低功耗，开了一个就算。灵境相关视图读它，不直接读 accessibilityReduceMotion。
    var soulStill: Bool {
        get { self[SoulStillKey.self] }
        set { self[SoulStillKey.self] = newValue }
    }
}

/// 外观里的开关「低功耗」（默认关）。
struct LowPowerSettingRow: View {
    @AppStorage(LowPowerPrefs.key) private var lowPower = false

    var body: some View {
        SettingToggleRow(
            title: "低功耗",
            detail: "打开后灵境和伴随条停在静止姿态、不再呼吸和刷新，省电也更安静。关掉后回到跟随系统「减弱动态效果」。",
            isOn: $lowPower,
            id: "appearance_low_power"
        )
    }
}

/// 把 soulStill 注入下去（soulThemed() 里带上，sheet / fullScreenCover 里再套 soulThemed() 时也有）。
struct SoulStillInjector: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @AppStorage(LowPowerPrefs.key) private var lowPower = false

    func body(content: Content) -> some View {
        content.environment(\.soulStill, reduceMotion || lowPower)
    }
}
