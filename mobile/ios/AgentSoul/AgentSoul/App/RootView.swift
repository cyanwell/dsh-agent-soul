import SwiftUI

/// 首启没做 → 向导；做了 → 底栏三页（对话 / 记忆 / 设置）。引擎打不开 → 说明原因。
@MainActor
struct RootView: View {
    @EnvironmentObject private var app: AppModel
    @Environment(\.palette) private var p

    var body: some View {
        Group {
            if let err = app.startupError {
                StartupErrorView(message: err)
            } else if let s = app.status {
                if s.onboardingDone {
                    MainTabs()
                } else {
                    OnboardingView()
                }
            } else {
                ProgressView("启动中…")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(p.surface0.ignoresSafeArea())
            }
        }
        .task { await app.refresh() }
    }
}

@MainActor
struct MainTabs: View {
    @EnvironmentObject private var app: AppModel

    var body: some View {
        VStack(spacing: 0) {
            if app.isDemo {
                DemoBanner()
            }
            TabView(selection: $app.tab) {
                ChatScreen()
                    .tabItem { Label("对话", systemImage: "bubble.left.and.bubble.right") }
                    .tag(AppTab.chat)
                MemoryScreen()
                    .tabItem { Label("记忆", systemImage: "book.closed") }
                    .tag(AppTab.memory)
                SettingsScreen()
                    .tabItem { Label("设置", systemImage: "gearshape") }
                    .tag(AppTab.settings)
            }
        }
    }
}

/// 没接上真引擎时常驻提示，免得把假数据当真。
struct DemoBanner: View {
    @Environment(\.palette) private var p

    var body: some View {
        Text("演示模式：没接上引擎，下面的数据都是假的")
            .font(.caption)
            .foregroundStyle(p.warn)
            .frame(maxWidth: .infinity)
            .padding(.vertical, 4)
            .background(p.surface2)
            .accessibilityIdentifier("demo_banner")
    }
}

struct StartupErrorView: View {
    @Environment(\.palette) private var p
    let message: String

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("AgentSoul 没能启动")
                .font(.title2.bold())
                .foregroundStyle(p.textPrimary)
            Text(message)
                .font(.body)
                .foregroundStyle(p.err)
                .textSelection(.enabled)
            Text("数据都还在本机，没有删。可以把上面这句话反馈给我们。")
                .font(.footnote)
                .foregroundStyle(p.textMuted)
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(p.surface0.ignoresSafeArea())
        .accessibilityIdentifier("startup_error")
    }
}
