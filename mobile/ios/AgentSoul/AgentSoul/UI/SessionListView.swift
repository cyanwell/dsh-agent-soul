import SwiftUI

/// 会话列表：新建、切换、重命名（只改本机显示名）、删除（要输入会话名确认，删了找不回来）。
/// 搜索框（同安卓会话抽屉）：先按标题、ID 筛；输入 2 个字起，下面再列「正文里提到的」（FFI 17 searchSessions，停 400ms 再查）。
/// 点正文命中：打开那个会话，往前翻到命中的那一帧并滚过去。
/// 超过 10 条时其余收进「展开更多（N）」，每行右侧有相对时间（U-07，规则在 SessionListRules）。
@MainActor
struct SessionListView: View {
    @ObservedObject var model: ChatModel
    @ObservedObject private var titles = SessionTitles.shared
    @ObservedObject private var bus = EngineBus.shared
    @Environment(\.palette) private var p
    @Environment(\.dismiss) private var dismiss
    @State private var renaming: SessionItem? = nil
    @State private var renameText = ""
    @State private var showRename = false
    @State private var deleting: SessionItem? = nil
    @State private var deleteText = ""
    @State private var showDelete = false
    @State private var deleteError: String? = nil
    @State private var showDeleteError = false
    @State private var query = ""
    /// 超过 10 条时是否全部展开（默认折叠，U-07）。
    @State private var showAll = false
    /// 正文检索的结果；nil = 还在查（或者没到字数）。
    @State private var bodyResult: ChatBodySearch? = nil

    /// 输入几个字起查正文。中文两个字就是一个词，所以 2 个字就查。
    private static let bodyMinChars = 2

    private var trimmedQuery: String {
        query.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var bodyOn: Bool {
        trimmedQuery.count >= Self.bodyMinChars
    }

    /// 标题、ID 里能对上的会话。
    private var matched: [SessionItem] {
        let q = trimmedQuery
        guard !q.isEmpty else { return model.sessions }
        return model.sessions.filter {
            titles.title($0).localizedCaseInsensitiveContains(q) || $0.id.localizedCaseInsensitiveContains(q)
        }
    }

    private var deleteTitle: String {
        guard let s = deleting else { return "删除会话？" }
        return "删除「\(titles.title(s))」？"
    }

    private var deleteMessage: String {
        guard let s = deleting else { return "" }
        return "删掉就找不回来了。请输入会话名「\(titles.title(s))」确认。"
    }

    /// 命中的会话标题：改过名的用本机的名字，找不到就用内核给的标题，再不行用 id 尾巴。
    private func hitTitle(_ h: EchoSearchHit) -> String {
        if let s = model.sessions.first(where: { $0.id == h.sessionId }) { return titles.title(s) }
        if let t = h.sessionTitle, !t.isEmpty { return t }
        return "会话 " + String((h.sessionId ?? "").suffix(10))
    }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Button("+ 新会话") {
                        Task { await model.newSession() }
                        dismiss()
                    }
                    // 回合在跑也能新开：只停止跟随，回合照常跑，回来能接回（G05）
                    .accessibilityIdentifier("sessions_new")
                }
                Section {
                    let list = matched
                    let searching = !trimmedQuery.isEmpty
                    if list.isEmpty {
                        Text(emptyText)
                            .font(.footnote)
                            .foregroundStyle(p.textMuted)
                    }
                    let shown = SessionListRules.visibleCount(total: list.count, showAll: showAll, searching: searching)
                    ForEach(list.prefix(shown)) { s in
                        Button {
                            Task { await model.open(s.id) }
                            dismiss()
                        } label: {
                            SessionRow(session: s, title: titles.title(s), current: s.id == model.currentId)
                        }
                        // 回合在跑也能切走：只停止跟随，回合照常跑，切回来接回（G05）
                        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                            Button("删除…", role: .destructive) { beginDelete(s) }
                            Button("重命名…") { beginRename(s) }
                                .tint(p.accentSecondary)
                        }
                        .contextMenu {
                            Button("重命名…") { beginRename(s) }
                            Button("删除会话…", role: .destructive) { beginDelete(s) }
                        }
                        .accessibilityIdentifier("session_row_\(s.id)")
                    }
                    // 超过 10 条：其余收进「展开更多」（U-07，同电脑端左栏）；搜索时全部列出
                    if SessionListRules.hasFoldToggle(total: list.count, searching: searching) {
                        Button(SessionListRules.foldLabel(total: list.count, showAll: showAll)) {
                            showAll.toggle()
                        }
                        .font(.footnote)
                        .foregroundStyle(p.accentPrimary)
                        .accessibilityIdentifier("sessions_fold")
                    }
                } header: {
                    Text(trimmedQuery.isEmpty ? "最近会话" : "标题、ID 里对上的")
                } footer: {
                    Text("左滑或长按会话行：重命名 / 删除")
                }
                if bodyOn {
                    bodySection
                }
            }
            .searchable(
                text: $query,
                placement: .navigationBarDrawer(displayMode: .always),
                prompt: "检索会话标题、ID 或正文…"
            )
            // 停 400ms 再查正文；换了关键字（或者引擎重启过）就丢掉上一次的结果
            .task(id: "\(bus.generation)|\(trimmedQuery)") {
                await runBodySearch(trimmedQuery)
            }
            .navigationTitle("会话列表")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("关闭") { dismiss() }
                }
            }
            .alert("重命名会话", isPresented: $showRename) {
                TextField("会话名", text: $renameText)
                    .accessibilityIdentifier("rename_field")
                Button("保存") {
                    if let s = renaming { titles.rename(s.id, renameText) }
                    renaming = nil
                }
                Button("取消", role: .cancel) { renaming = nil }
            } message: {
                Text("只改这台手机上的显示名（最多 40 字），不改会话本身；清空就恢复原标题。")
            }
            .alert(deleteTitle, isPresented: $showDelete) {
                TextField("会话名", text: $deleteText)
                    .accessibilityIdentifier("delete_confirm_field")
                Button("删除", role: .destructive) { confirmDelete() }
                Button("算了", role: .cancel) { deleting = nil }
            } message: {
                Text(deleteMessage)
            }
            .alert("没有删除", isPresented: $showDeleteError) {
                Button("知道了", role: .cancel) {}
            } message: {
                Text(deleteError ?? "")
            }
        }
    }

    private var emptyText: String {
        if bodyOn { return "标题和 ID 里没有匹配的会话" }
        if !trimmedQuery.isEmpty { return "暂无匹配会话" }
        return "暂无匹配会话，点「+ 新会话」开启对话"
    }

    /// 标题匹配下面：正文里提到的（检索中、条数、失败时一行说明，不弹窗）。
    @ViewBuilder
    private var bodySection: some View {
        Section {
            if let r = bodyResult {
                if let e = r.error {
                    Text(e)
                        .font(.footnote)
                        .foregroundStyle(p.err)
                        .accessibilityIdentifier("session_body_error")
                } else if r.hits.isEmpty {
                    Text("正文里也没找到。")
                        .font(.footnote)
                        .foregroundStyle(p.textMuted)
                }
                ForEach(Array(r.hits.enumerated()), id: \.offset) { i, h in
                    Button {
                        openHit(h)
                    } label: {
                        SessionBodyHitRow(hit: h, title: hitTitle(h), query: trimmedQuery)
                    }
                    .accessibilityIdentifier("session_hit_\(i)")
                }
            } else {
                HStack(spacing: 6) {
                    ProgressView()
                        .controlSize(.small)
                    Text("检索中…")
                        .font(.footnote)
                        .foregroundStyle(p.textMuted)
                }
            }
        } header: {
            Text(bodyHeader)
                .accessibilityIdentifier("session_body_header")
        }
    }

    private var bodyHeader: String {
        guard let r = bodyResult else { return "正文里提到的 · 检索中…" }
        if r.error != nil { return "正文里提到的" }
        return "正文里提到的（\(r.hits.count) 条）"
    }

    private func runBodySearch(_ q: String) async {
        bodyResult = nil
        guard q.count >= Self.bodyMinChars else { return }
        try? await Task.sleep(nanoseconds: 400_000_000)
        if Task.isCancelled { return }
        let r = await model.searchBody(q)
        if Task.isCancelled { return }
        bodyResult = r
    }

    /// 点了一条正文命中：打开那个会话并滚到这一帧。
    private func openHit(_ h: EchoSearchHit) {
        guard let sid = h.sessionId else { return }
        let seq = h.seq
        Task { await model.openAt(sid, seq: seq) }
        dismiss()
    }

    private func beginRename(_ s: SessionItem) {
        renaming = s
        renameText = titles.title(s)
        showRename = true
    }

    private func beginDelete(_ s: SessionItem) {
        deleting = s
        deleteText = ""
        showDelete = true
    }

    private func confirmDelete() {
        guard let s = deleting else { return }
        deleting = nil
        if deleteText.trimmingCharacters(in: .whitespacesAndNewlines) == titles.title(s) {
            Task { await model.delete(s) }
        } else {
            deleteError = "输入的会话名对不上，没有删。"
            showDeleteError = true
        }
    }
}

struct SessionRow: View {
    @Environment(\.palette) private var p
    let session: SessionItem
    let title: String
    let current: Bool

    private var subtitle: String {
        let when = Date(timeIntervalSince1970: Double(session.updatedAt) / 1000).formatted(date: .numeric, time: .shortened)
        let state = session.activeTurn != nil ? "生成中" : when
        var s = "\(session.frames) 帧 · " + state
        // 会话单独选了模型（FFI 17）
        if let m = session.model {
            s += " · 单独用 " + m.model
        }
        return s
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 8) {
                Text(title)
                    .font(.body)
                    .foregroundStyle(current ? p.accentPrimary : p.textPrimary)
                    .lineLimit(1)
                Spacer(minLength: 0)
                // 低饱和相对时间（U-07）：刚刚 / 5m / 7h / 2d
                Text(SessionListRules.relativeTime(session.updatedAt, nowMs: SessionListRules.nowMs()))
                    .font(.caption.monospaced())
                    .foregroundStyle(p.textMuted)
                    .accessibilityIdentifier("session_when_\(session.id)")
            }
            Text(subtitle)
                .font(.caption)
                .foregroundStyle(p.textMuted)
                .lineLimit(1)
        }
        .padding(.vertical, 2)
    }
}

/// 一条正文命中：会话标题、归档标记、时间；命中片段（检索词加粗高亮）；帧号和帧类型。
struct SessionBodyHitRow: View {
    @Environment(\.palette) private var p
    let hit: EchoSearchHit
    let title: String
    let query: String

    private var footer: String {
        var parts: [String] = []
        if let seq = hit.seq { parts.append("第 \(seq) 帧") }
        parts.append(ChatEcho.frameKindLabel(hit.kind))
        return parts.joined(separator: " · ")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 6) {
                Text(title)
                    .font(.subheadline.bold())
                    .foregroundStyle(p.textPrimary)
                    .lineLimit(1)
                if hit.archived {
                    ChatEchoBadge(text: "归档", color: p.warn)
                }
                Spacer(minLength: 0)
                if let t = ChatEcho.time(hit.t) {
                    Text(t)
                        .font(.caption2.monospaced())
                        .foregroundStyle(p.textMuted)
                }
            }
            Text(ChatEcho.highlight(hit.snippet.replacingOccurrences(of: "\n", with: " "), query: query, color: p.accentPrimary))
                .font(.footnote)
                .foregroundStyle(p.textSecondary)
                .lineLimit(3)
            Text(footer)
                .font(.caption2.monospaced())
                .foregroundStyle(p.textMuted)
        }
        .padding(.vertical, 2)
        .contentShape(Rectangle())
    }
}
