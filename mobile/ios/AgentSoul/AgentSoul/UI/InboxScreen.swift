import SwiftUI

// 底栏「事件」：收件箱（G10，同安卓 Pages.kt InboxScreen；UI-CONTRACT §1.7）。
// 分身的上报经心跳读进来、过宪章闸后放在这里。可以标已读、回复某一条，也可以不针对哪一条给灵魂留一句话。
// 未读数看 EngineBus.unreadInbox（底栏角标也是它），标已读 / 回复后引擎会推 inboxChanged。

@MainActor
final class InboxModel: ObservableObject {
    let engine: EngineApi
    @Published var items: [InboxEntry] = []
    /// 连已读、已回复的一起列（安卓固定是 true）。
    @Published var includeDone = true
    @Published var error: String? = nil
    @Published var notice: String? = nil
    @Published var working = false
    @Published var loaded = false

    init(engine: EngineApi) {
        self.engine = engine
    }

    func refresh() async {
        items = await engine.inbox(includeDone: includeDone)
        loaded = true
    }

    func ack(_ id: String) {
        run {
            try await self.engine.inboxAck(id: id)
            return "已标为已读"
        }
    }

    /// 回复某一条（id 非 nil）或给灵魂留一句话（id 为 nil）。发出去返回 true。
    func reply(_ id: String?, _ text: String) async -> Bool {
        error = nil
        notice = nil
        working = true
        defer { working = false }
        do {
            try await engine.inboxReply(id: id, text: text)
            notice = id == nil ? "已留言" : "已回复"
            await refresh()
            return true
        } catch {
            self.error = describeError(error)
            return false
        }
    }

    /// 立即心跳（读上报）：分身的上报要经心跳才进收件箱。
    func heartbeat() {
        run {
            let r = await self.engine.heartbeat(.manual, deadlineMs: nil)
            return r.ran ? "心跳跑完了，收件箱已刷新" : "心跳跳过：\(r.skipped ?? "原因不明")"
        }
    }

    private func run(_ body: @escaping () async throws -> String?) {
        error = nil
        notice = nil
        working = true
        Task {
            do {
                notice = try await body()
            } catch {
                self.error = describeError(error)
            }
            await refresh()
            working = false
        }
    }
}

@MainActor
struct InboxScreen: View {
    @EnvironmentObject private var app: AppModel

    var body: some View {
        InboxContent(engine: app.engine)
    }
}

@MainActor
struct InboxContent: View {
    @StateObject private var model: InboxModel
    @ObservedObject private var bus = EngineBus.shared
    @Environment(\.palette) private var p
    @State private var replyTo: InboxEntry? = nil
    @State private var note = ""

    init(engine: EngineApi) {
        _model = StateObject(wrappedValue: InboxModel(engine: engine))
    }

    /// 整体只读时不能标已读、不能回复（账本只读不影响收件箱）。
    private var canWrite: Bool { bus.readOnly?.scope != .whole }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Text("未读 \(bus.unreadInbox) 条")
                        .font(.subheadline.bold())
                        .foregroundStyle(bus.unreadInbox > 0 ? p.accentPrimary : p.textSecondary)
                        .accessibilityIdentifier("inbox_unread")
                    Text("分身的上报经心跳读进来、过宪章闸后放在这里。")
                        .font(.caption)
                        .foregroundStyle(p.textMuted)
                    Toggle("连已读、已回复的一起看", isOn: $model.includeDone)
                        .accessibilityIdentifier("inbox_include_done")
                    Button("立即心跳（读上报）") { model.heartbeat() }
                        .disabled(model.working)
                        .accessibilityIdentifier("inbox_heartbeat")
                    if let n = model.notice {
                        Text(n)
                            .font(.caption)
                            .foregroundStyle(p.textSecondary)
                            .accessibilityIdentifier("inbox_notice")
                    }
                    if model.error != nil {
                        ErrorLine(text: model.error) { model.error = nil }
                    }
                }
                Section {
                    TextField("想对它说什么（不针对哪一条）", text: $note, axis: .vertical)
                        .lineLimit(1...4)
                        .accessibilityIdentifier("inbox_note_text")
                    Button("留言") {
                        let t = note
                        Task {
                            if await model.reply(nil, t) { note = "" }
                        }
                    }
                    .disabled(!canWrite || model.working || note.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .accessibilityIdentifier("inbox_note_send")
                } header: {
                    Text("给灵魂留一句话")
                } footer: {
                    if !canWrite {
                        Text("整体只读：现在不能标已读，也不能回复")
                    }
                }
                Section {
                    if model.items.isEmpty && model.loaded {
                        Text("收件箱是空的。分身的上报经心跳读进来、过宪章闸后放在这里。")
                            .font(.footnote)
                            .foregroundStyle(p.textMuted)
                    }
                    ForEach(model.items) { item in
                        InboxEntryRow(
                            item: item,
                            canWrite: canWrite && !model.working,
                            onAck: { model.ack(item.id) },
                            onReply: { replyTo = item }
                        )
                    }
                } header: {
                    Text("收件箱")
                }
            }
            .scrollContentBackground(.hidden)
            .scrollDismissesKeyboard(.interactively)
            .background(p.surface0)
            .navigationTitle("事件")
            .navigationBarTitleDisplayMode(.inline)
            .refreshable { await model.refresh() }
            .task { await model.refresh() }
            // 未读数变了（心跳读进新上报、别处标了已读）：重读列表
            .onChange(of: bus.unreadInbox) { _ in
                Task { await model.refresh() }
            }
            .onChange(of: model.includeDone) { _ in
                Task { await model.refresh() }
            }
            .sheet(item: $replyTo) { item in
                InboxReplySheet(target: item) { text in
                    await model.reply(item.id, text)
                }
                .soulThemed()
            }
        }
    }
}

/// 收件箱的一条：状态、标题、层级、事实、为什么、审核截止和超时、宪章；待处理的可以标已读，没被拦下的可以回复。
struct InboxEntryRow: View {
    @Environment(\.palette) private var p
    let item: InboxEntry
    let canWrite: Bool
    var onAck: () -> Void
    var onReply: () -> Void

    private var statusLabel: String {
        switch item.status {
        case .pending: return "未读"
        case .seen: return "已读"
        case .replied: return "已回复"
        case .blocked: return "宪章拦下"
        }
    }

    private var statusColor: Color {
        switch item.status {
        case .pending: return p.accentPrimary
        case .seen, .replied: return p.textMuted
        case .blocked: return p.err
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text("【\(statusLabel)】")
                    .font(.subheadline.bold())
                    .foregroundStyle(statusColor)
                Text(item.title)
                    .font(.subheadline.bold())
                    .foregroundStyle(p.textPrimary)
            }
            Text("层级：\(inboxTierLabel(item.tier)) · \(item.at)")
                .font(.caption2)
                .foregroundStyle(p.textMuted)
            if !item.facts.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                Text(item.facts)
                    .font(.footnote)
                    .foregroundStyle(p.textPrimary)
                    .textSelection(.enabled)
            }
            if !item.why.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                Text("理由：\(item.why)")
                    .font(.footnote)
                    .foregroundStyle(p.textSecondary)
            }
            if let d = item.auditDeadline, !d.isEmpty {
                Text("审核截止：\(d)")
                    .font(.caption)
                    .foregroundStyle(item.overdue ? p.err : p.textMuted)
            }
            if item.overdue {
                Text("审计超时，等你看")
                    .font(.caption.bold())
                    .foregroundStyle(p.err)
                    .accessibilityIdentifier("inbox_overdue_\(item.id)")
            }
            if let c = item.charter, !c.isEmpty {
                Text("宪章：\(inboxCharterLabel(c))")
                    .font(.caption)
                    .foregroundStyle(c == "block" ? p.err : p.textMuted)
            }
            if item.status != .blocked {
                HStack(spacing: 20) {
                    if item.status == .pending {
                        Button("标已读", action: onAck)
                            .accessibilityIdentifier("inbox_ack_\(item.id)")
                    }
                    Button("回复", action: onReply)
                        .accessibilityIdentifier("inbox_reply_\(item.id)")
                }
                // 一行里有两个按钮：borderless 才能各点各的，不会整行一起触发
                .buttonStyle(.borderless)
                .font(.footnote)
                .disabled(!canWrite)
                .padding(.top, 2)
            }
        }
        .padding(.vertical, 4)
    }
}

/// 回复某一条收件箱条目。
@MainActor
struct InboxReplySheet: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.palette) private var p
    let target: InboxEntry
    /// 发出去返回 true（关掉）；失败返回 false（原文留着，错误显示在收件箱页上）。
    var onSend: (String) async -> Bool
    @State private var text = ""
    @State private var sending = false

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Text(target.title)
                        .font(.subheadline)
                    if !target.facts.isEmpty {
                        Text(target.facts)
                            .font(.caption)
                            .foregroundStyle(p.textMuted)
                    }
                }
                Section {
                    TextField("想对它说什么", text: $text, axis: .vertical)
                        .lineLimit(3...8)
                        .accessibilityIdentifier("inbox_reply_text")
                }
            }
            .navigationTitle("回复")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("取消") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("发出") {
                        sending = true
                        let t = text
                        Task {
                            let ok = await onSend(t)
                            sending = false
                            if ok { dismiss() }
                        }
                    }
                    .disabled(sending || text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .accessibilityIdentifier("inbox_reply_send")
                }
            }
        }
    }
}

/// 上报层级的中文（不认识的原样显示）。
func inboxTierLabel(_ tier: String) -> String {
    switch tier {
    case "act": return "行动"
    case "report": return "上报"
    case "ask": return "请示"
    case "notice": return "通知"
    case "note": return "留言"
    case "": return "未标"
    default: return tier
    }
}

/// 宪章闸的结论（pass / ask / unchecked / block）。
func inboxCharterLabel(_ c: String) -> String {
    switch c {
    case "pass": return "通过（pass）"
    case "ask": return "要问你（ask）"
    case "unchecked": return "没过闸（unchecked）"
    case "block": return "拦下（block）"
    default: return c
    }
}
