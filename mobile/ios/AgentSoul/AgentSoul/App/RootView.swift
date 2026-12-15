import SwiftUI

/// 首启没做 → 向导；做了 → 底栏五页（对话 / 灵境 / 记忆 / 事件 / 设置）。引擎打不开 → 说明原因。
/// 只读告警横幅常驻最顶上（G02，同安卓 AppRoot）。只看 EngineBus.readOnly：它接上引擎时就读一遍 readOnlyState()，
/// 之后跟着推送变；不再拿 status() 里的兜底，免得恢复可写后还挂着旧横幅。
/// 下面是换根说明（FFI 17，EngineBus.lastRestoreNote）：冷启动接着换完了上次的还原、或者方舟还原后重启了引擎时有一句，
/// 用户点「知道了」才收起（dismissRestoreNote）。
@MainActor
struct RootView: View {
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var bus = EngineBus.shared
    @Environment(\.palette) private var p

    var body: some View {
        VStack(spacing: 0) {
            if app.startupError == nil {
                AppReadOnlyBanner(info: bus.readOnly)
                if let note = bus.lastRestoreNote, !note.isEmpty {
                    SysRestoreNoteBanner(note: note) { bus.dismissRestoreNote() }
                }
            }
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
            .frame(maxHeight: .infinity)
        }
        .task { await app.refresh() }
    }
}

@MainActor
struct MainTabs: View {
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var bus = EngineBus.shared

    var body: some View {
        VStack(spacing: 0) {
            if app.isDemo {
                DemoBanner()
            }
            TabView(selection: $app.tab) {
                ChatScreen()
                    .tabItem { Label("对话", systemImage: "bubble.left.and.bubble.right") }
                    .tag(AppTab.chat)
                // 灵境（安卓 AppRoot 的 Routes.STAGE / tab_stage）：舞台和遥测，Stage/View/StageScreen.swift
                StageScreen()
                    .tabItem {
                        Label("灵境", systemImage: "sparkles")
                            .accessibilityIdentifier("tab_stage")
                    }
                    .tag(AppTab.stage)
                MemoryScreen()
                    .tabItem { Label("记忆", systemImage: "book.closed") }
                    .tag(AppTab.memory)
                InboxScreen()
                    .tabItem { Label("事件", systemImage: "tray") }
                    // 收件箱未读角标（0 不显示）
                    .badge(Int(bus.unreadInbox))
                    .tag(AppTab.inbox)
                SettingsScreen()
                    .tabItem { Label("设置", systemImage: "gearshape") }
                    .tag(AppTab.settings)
            }
        }
    }
}

/// 换根说明横幅：方舟还原换上了包里的数据（或者换根暂缓、失败）时，引擎打开时给的那句话。能关掉。
/// 容器用 .contain：「知道了」按钮单独作为一个无障碍元素，UI 测试点得到。
struct SysRestoreNoteBanner: View {
    @Environment(\.palette) private var p
    let note: String
    var onDismiss: () -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            Circle()
                .fill(p.info)
                .frame(width: 8, height: 8)
                .padding(.top, 5)
            VStack(alignment: .leading, spacing: 2) {
                Text("灵魂方舟 · 换根说明")
                    .font(.caption.bold())
                    .foregroundStyle(p.textPrimary)
                Text(note)
                    .font(.caption2)
                    .foregroundStyle(p.textSecondary)
                    .textSelection(.enabled)
                    .accessibilityIdentifier("restore_note_text")
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Button("知道了", action: onDismiss)
                .font(.caption)
                .accessibilityIdentifier("restore_note_dismiss")
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .background(ZStack { p.surface1; p.info.opacity(p.isLight ? 0.10 : 0.16) })
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("restore_note")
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
