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

#Preview("收件箱") {
    InboxContent(engine: FakeEngine(onboarded: true, options: FakeOptions(inbox: true)))
        .soulThemed()
}

#Preview("灵魂方舟（被拦）") {
    NavigationStack {
        ArkScreen(engine: FakeEngine(onboarded: true, options: FakeOptions(exportBlocked: true)))
    }
    .soulThemed()
}

#Preview("只读横幅") {
    AppReadOnlyBanner(info: ReadOnlyInfo(scope: .ledgerOnly, code: "READONLY", reason: "演示：存储空间不足"))
        .soulThemed()
}
#endif
