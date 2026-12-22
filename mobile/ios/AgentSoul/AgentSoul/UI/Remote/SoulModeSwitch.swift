import SwiftUI

/// 「本机灵魂 / 远程灵魂」的显式切换（UI-CONTRACT §1.18 H，照安卓 SoulModeSwitch.kt），读写 RemoteSoulPrefs.remoteMode。
/// - 切到远程：还没配过地址 → 调 onOpenConnect（打开远程灵魂页；没给时只改模式，由远程对话页给「去设置」）；
///   配过地址但没连上 → 用记下的地址连。
/// - 切回本机：不断开远程连接（连不连由用户在远程灵魂页管）。
/// - 电脑离线时这里只显示圆点状态，绝不自动切回本机。
@MainActor
struct SoulModeSwitch: View {
    @Environment(\.palette) private var p
    @ObservedObject private var store = RemoteSoulStore.shared
    var onOpenConnect: (() -> Void)? = nil

    var body: some View {
        let remote = store.prefs.remoteMode
        let status = store.state.status
        let name = store.state.desktopName ?? status?.agentName
        HStack(spacing: 0) {
            segment(selected: !remote, id: "soul_mode_local") {
                if remote { store.prefs.setRemoteMode(false) }
            } label: {
                Text("本机灵魂")
                    .lineLimit(1)
            }
            .fixedSize()
            segment(selected: remote, id: "soul_mode_remote") {
                store.prefs.setRemoteMode(true)
                if let ep = store.prefs.endpoint {
                    // 连着、在连、在重连的不动；暂停的回到前台引擎自己会重连
                    if status == nil || status?.state == .disconnected { store.connect(ep) }
                } else {
                    onOpenConnect?()
                }
            } label: {
                HStack(spacing: 6) {
                    RemoteDot(color: dotColor(status))
                    // 电脑名长时只压这一段，自己省略
                    Text(name.map { "远程灵魂（\($0)）" } ?? "远程灵魂")
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
            }
        }
        .background(Capsule().fill(p.surface2))
        .overlay(Capsule().stroke(p.hairline, lineWidth: 1))
        .clipShape(Capsule())
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("soul_mode_switch")
        // 进来读一次连接状态（不联网）：圆点和「要不要连」都按它判断
        .task { store.refreshStatus() }
    }

    private func dotColor(_ status: RemoteLinkStatus?) -> Color {
        guard let s = status else { return p.textMuted }
        switch s.state {
        case .connected: return p.ok
        case .connecting, .reconnecting: return p.warn
        case .paused, .disconnected: return s.errorCode != nil ? p.err : p.textMuted
        }
    }

    /// 分段按钮的一段：选中时强调色淡底。高度同胶囊按钮（36）。
    private func segment<SegmentLabel: View>(selected: Bool, id: String, action: @escaping () -> Void, @ViewBuilder label: () -> SegmentLabel) -> some View {
        Button(action: action) {
            label()
                .font(.footnote.weight(selected ? .bold : .regular))
                .foregroundStyle(selected ? p.textPrimary : p.textSecondary)
                .padding(.horizontal, 12)
                .padding(.vertical, 4)
                .frame(minHeight: 36)
                .background(Capsule().fill(selected ? p.accentPrimary.opacity(p.isLight ? 0.16 : 0.22) : Color.clear))
                .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier(id)
    }
}

/// 本机对话页顶上的一窄条，放 SoulModeSwitch（同安卓 ChatScreen 里那一行）。
/// 只在记过远程地址（连上过一次）或已在远程模式时出现：没用过远程灵魂的人不需要它，也不占对话页的高度。
/// 用 @AppStorage 看模式和地址，本机对话页不跟着远程状态重画。
@MainActor
struct SoulModeStrip: View {
    @Environment(\.palette) private var p
    @AppStorage(RemoteSoulPrefs.Keys.mode) private var remoteMode = false
    @AppStorage(RemoteSoulPrefs.Keys.url) private var remoteUrl = ""

    var body: some View {
        if remoteMode || !remoteUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            HStack {
                SoulModeSwitch()
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 4)
            .background(p.surface1)
        }
    }
}
