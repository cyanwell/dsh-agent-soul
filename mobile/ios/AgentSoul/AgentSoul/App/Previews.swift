#if DEBUG
import SwiftUI

// SwiftUI 预览：一律用假引擎，不等 SoulCore。

#Preview("首启") {
    RootView()
        .environmentObject(AppModel(engine: FakeEngine(onboarded: false), uiTesting: true))
        .soulThemed()
}

#Preview("对话") {
    RootView()
        .environmentObject(AppModel(engine: FakeEngine(onboarded: true), uiTesting: true))
        .soulThemed()
}

#Preview("供应商") {
    NavigationStack {
        ProvidersScreen(engine: FakeEngine(onboarded: true))
    }
    .soulThemed()
}
#endif
