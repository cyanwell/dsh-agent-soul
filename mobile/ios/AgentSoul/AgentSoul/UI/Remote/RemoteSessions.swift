import SwiftUI

/// 电脑上的会话（UI-CONTRACT §1.18 B、H，照安卓 RemoteSessions.kt）：底部抽屉（sheet）。和手机本机的会话分开列，每项标「来自 <电脑名>」。
/// - 打开时取第一页，「加载更多」按 nextCursor 往下取；对方不支持 session/list 时给说明，仍然可以新建；
/// - 新建先不填 cwd；对方没给默认目录（REMOTE_CWD_REQUIRED）时请用户填，或者从列表里某个会话的 cwd 选；
/// - 点某个会话（或新建成功）调 onOpen，载入由调用方做（RemoteSoulStore.openFromSheet）。
@MainActor
struct RemoteSessionsSheet: View {
    @Environment(\.palette) private var p
    @Environment(\.dismiss) private var dismiss
    @ObservedObject private var store = RemoteSoulStore.shared
    let onOpen: (String) -> Void
    /// 点了「新建会话」、还没有结果。
    @State private var creating = false
    /// 对方没给默认工作目录：请用户填一个。
    @State private var askCwd = false
    @State private var cwd = ""

    var body: some View {
        let st = store.state
        let info = st.info
        let connected = st.connected
        // 握手时就知道对方支不支持 session/list；还没握手过（info 为空）时先试着取
        let canList = info?.listSessions ?? true
        // 对方既不能载入历史也不能接回：只能看本次连接里开的会话
        let cannotLoad = info.map { !$0.loadSession && !$0.resume } ?? false
        let from = st.desktopName ?? "电脑"
        // 当前会话：App 自己记的（open / newSession 立刻写）优先；status 里的只在 connection 信号时更新，可能是旧的
        let current = store.prefs.lastSessionId ?? st.status?.currentSessionId
        // 按 sessionId 去重：对方一页里给了重复的 id 时，ForEach 的 id 重复会出问题
        let sessions = remoteDistinctSessions(st.sessions)
        NavigationStack {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 8) {
                    HStack(alignment: .center, spacing: 12) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("电脑上的会话")
                                .font(.title3.bold())
                                .foregroundStyle(p.textPrimary)
                            Text("和手机本机的会话分开列")
                                .font(.footnote)
                                .foregroundStyle(p.textSecondary)
                        }
                        Spacer(minLength: 4)
                        Button(creating ? "新建中…" : "+ 新建会话") { create(nil) }
                            .buttonStyle(.borderedProminent)
                            .disabled(!connected || creating)
                            .accessibilityIdentifier("remote_new_session")
                    }
                    if !connected {
                        Text("还没连上电脑：连上以后才能列出、新建会话。")
                            .font(.footnote)
                            .foregroundStyle(p.warn)
                            .accessibilityIdentifier("remote_sessions_offline")
                    }
                    if !canList {
                        Text("「\(from)」上的 agent 不支持列出会话（session/list）：看不到电脑上已有的会话，这里只有这次连接里新开的；仍然可以新建。")
                            .font(.footnote)
                            .foregroundStyle(p.warn)
                            .accessibilityIdentifier("remote_sessions_unsupported")
                    }
                    if cannotLoad {
                        Text("「\(from)」上的 agent 不能载入历史、也不能接回会话：只能看这次连接里开的会话。")
                            .font(.footnote)
                            .foregroundStyle(p.warn)
                    }
                    if askCwd {
                        cwdForm(st, from: from)
                    }
                    if let e = store.error {
                        HStack(alignment: .top) {
                            Text(e)
                                .font(.footnote)
                                .foregroundStyle(p.err)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .accessibilityIdentifier("remote_sessions_error")
                            Button("知道了") { store.dismissError() }
                                .font(.footnote)
                        }
                    }
                    ForEach(Array(sessions.enumerated()), id: \.element.sessionId) { i, s in
                        RemoteSessionRow(
                            index: i,
                            session: s,
                            from: from,
                            selected: s.sessionId == current,
                            // 不能载入的对方：只有本次连接里开过（内存里有）的才点得开
                            enabled: !cannotLoad || st.timeline(s.sessionId).loaded
                        ) {
                            onOpen(s.sessionId)
                        }
                    }
                    if let t = emptyText(st, connected: connected, canList: canList) {
                        Text(t)
                            .font(.footnote)
                            .foregroundStyle(p.textSecondary)
                            .accessibilityIdentifier("remote_sessions_empty")
                    }
                    if st.nextCursor != nil {
                        Button("加载更多") { store.loadSessions(more: true) }
                            .buttonStyle(.borderless)
                            .disabled(!connected || store.busy)
                            .accessibilityIdentifier("remote_sessions_more")
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
            }
            .background(p.surface1.ignoresSafeArea())
            .navigationTitle("电脑上的会话")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("关闭") { dismiss() }
                        .accessibilityIdentifier("remote_sessions_close")
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("remote_sessions")
        }
        // 打开抽屉、连上以后取第一页（每次打开都重取，列表跟着电脑走）
        .task(id: connected && canList) {
            if connected && canList { store.loadSessions() }
        }
        // 新建失败：对方没给默认工作目录（REMOTE_CWD_REQUIRED）就请用户填，别的错照常显示
        .onChange(of: store.error) { e in
            guard e != nil, creating else { return }
            creating = false
            if store.errorCode == "REMOTE_CWD_REQUIRED" {
                store.dismissError()
                askCwd = true
            }
        }
    }

    private func create(_ dir: String?) {
        store.dismissError()
        creating = true
        store.newSession(cwd: dir) { id in
            creating = false
            onOpen(id)
        }
    }

    private func emptyText(_ st: RemoteUiState, connected: Bool, canList: Bool) -> String? {
        if !st.sessions.isEmpty || !connected || !canList { return nil }
        if st.sessionsLoaded { return "电脑上还没有会话，点「新建会话」开一个。" }
        if store.busy { return "读取中……" }
        return nil
    }

    /// 新会话开在电脑上哪个目录（安卓是对话框；这里放在抽屉里一块）。
    /// 可选的目录：列表里各会话的 cwd（§1.18 B：界面可以拿 remoteSessions 里某个会话的 cwd 来填）。
    private func cwdForm(_ st: RemoteUiState, from: String) -> some View {
        var picks: [String] = []
        for s in st.sessions where !s.cwd.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !picks.contains(s.cwd) {
            picks.append(s.cwd)
        }
        let shown = Array(picks.prefix(6))
        return VStack(alignment: .leading, spacing: 8) {
            Text("新会话开在电脑上哪个目录")
                .font(.headline)
                .foregroundStyle(p.textPrimary)
            Text("「\(from)」没给默认工作目录。填一个电脑上的目录，或者从已有会话用过的目录里选一个。")
                .font(.footnote)
                .foregroundStyle(p.textSecondary)
            LabeledField(title: "工作目录（电脑上的完整路径）", text: $cwd, id: "remote_cwd_input")
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            if !shown.isEmpty {
                Text("已有会话用过的目录")
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
                ForEach(Array(shown.enumerated()), id: \.offset) { i, c in
                    RemoteChip(label: c, selected: c == cwd) { cwd = c }
                        .accessibilityIdentifier("remote_cwd_pick_\(i)")
                }
            }
            HStack(spacing: 12) {
                Button("新建") {
                    askCwd = false
                    create(cwd.trimmingCharacters(in: .whitespacesAndNewlines))
                }
                .buttonStyle(.borderedProminent)
                .disabled(cwd.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                .accessibilityIdentifier("remote_cwd_confirm")
                Button("算了") { askCwd = false }
                    .buttonStyle(.borderless)
            }
        }
        .padding(12)
        .background(RoundedRectangle(cornerRadius: 10).fill(p.surface2))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("remote_cwd_dialog")
    }
}

/// 按 sessionId 去重，保持先后。
func remoteDistinctSessions(_ list: [RemoteSessionEntry]) -> [RemoteSessionEntry] {
    var seen = Set<String>()
    var out: [RemoteSessionEntry] = []
    for s in list where !seen.contains(s.sessionId) {
        seen.insert(s.sessionId)
        out.append(s)
    }
    return out
}

/// 一行远程会话：标题、cwd、更新时间，标「来自 <电脑名>」；当前会话高亮。
struct RemoteSessionRow: View {
    @Environment(\.palette) private var p
    let index: Int
    let session: RemoteSessionEntry
    let from: String
    let selected: Bool
    let enabled: Bool
    let onClick: () -> Void

    var body: some View {
        let title = (session.title?.trimmingCharacters(in: .whitespacesAndNewlines)).flatMap { $0.isEmpty ? nil : $0 }
            ?? "未命名会话 · \(String(session.sessionId.suffix(8)))"
        Button(action: onClick) {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.body.weight(selected ? .bold : .regular))
                        .foregroundStyle(enabled ? p.textPrimary : p.textMuted)
                        .lineLimit(2)
                        .multilineTextAlignment(.leading)
                    if !session.cwd.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        Text(session.cwd)
                            .font(.caption2.monospaced())
                            .foregroundStyle(p.textMuted)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                    HStack(spacing: 8) {
                        RemoteBadge(text: "来自 \(from)", color: p.accentHighlight)
                        if let u = session.updatedAt {
                            Text(remoteUpdatedText(u))
                                .font(.caption2)
                                .foregroundStyle(p.textMuted)
                                .lineLimit(1)
                        }
                        if !enabled {
                            Text("打不开")
                                .font(.caption2)
                                .foregroundStyle(p.warn)
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                if selected {
                    RemoteBadge(text: "当前", color: p.accentPrimary)
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .frame(minHeight: 56)
            .background(RoundedRectangle(cornerRadius: 10).fill(selected ? p.accentPrimary.opacity(0.14) : p.surface2))
            .overlay(alignment: .leading) {
                if selected {
                    Rectangle().fill(p.accentPrimary).frame(width: 3)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("remote_session_\(index)")
    }
}

/// updatedAt 是电脑端给的 ISO 8601 原文：换成本地时间；解析不了就原样显示。
func remoteUpdatedText(_ raw: String) -> String {
    let plain = ISO8601DateFormatter()
    plain.formatOptions = [.withInternetDateTime]
    let fractional = ISO8601DateFormatter()
    fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
    guard let d = fractional.date(from: raw) ?? plain.date(from: raw) else { return "更新于 \(raw)" }
    let cal = Calendar.current
    let f = DateFormatter()
    f.locale = Locale(identifier: "zh_CN")
    f.dateFormat = cal.component(.year, from: d) == cal.component(.year, from: Date()) ? "M月d日 HH:mm" : "yyyy年M月d日 HH:mm"
    return "更新于 " + f.string(from: d)
}
