import SwiftUI

/// 账本的一种条目类型和一句说明。
struct LedgerEntryKind: Identifiable, Equatable {
    var code: String
    var hint: String
    var id: String { code }
}

/// 账本的八种类型（同 Rust soul-core ledger::TYPES），每种一句说明（照书房模板 authority/01-echo.md 的分类表）。
/// 下拉里按常用程度排：事实、得、失、搁置在前，要过闸门的主导、承诺在后。
let ledgerEntryKinds: [LedgerEntryKind] = [
    LedgerEntryKind(code: "fact", hint: "已核实的事实、做过的决定"),
    LedgerEntryKind(code: "gain", hint: "做成了什么、学到了什么，一句话加证据"),
    LedgerEntryKind(code: "loss", hint: "做错了什么、丢了什么，一句话加证据"),
    LedgerEntryKind(code: "shelved", hint: "想做但没做的事，附上原因（未结的活记在这里）"),
    LedgerEntryKind(code: "persona", hint: "它对自己的自述：是谁、怎么说话做事"),
    LedgerEntryKind(code: "container", hint: "容器登记：在哪台设备、哪个版本上，做了什么、产物在哪"),
    LedgerEntryKind(code: "lead", hint: "谁是当前主导：要写明「第 N 代」，并引用一行"),
    LedgerEntryKind(code: "promise", hint: "对你做出的承诺：只有当前主导的会话能写"),
]

/// 引用框的输入转成门牌：只填行号（如 12）就写成「墨:12」，别的原样交给引擎（同安卓 refFromInput）。空着是 nil。
func ledgerRefFromInput(_ raw: String) -> String? {
    let s = raw.trimmingCharacters(in: .whitespaces)
    if s.isEmpty { return nil }
    if s.allSatisfy({ $0.isASCII && $0.isNumber }) {
        let n = s.drop(while: { $0 == "0" })
        return "墨:" + (n.isEmpty ? "0" : String(n))
    }
    return s
}

/// 底栏「记忆」：账本列表（最近 100 行，新的在上）。账本只追加、不能改；长文折叠，可以展开全文。
/// 上面有「写一条」（G08，同安卓 Pages.kt LedgerScreen）：从界面写的算本人操作，promise 的人签由引擎置位；闸门都在引擎里。
@MainActor
final class LedgerModel: ObservableObject {
    let engine: EngineApi
    @Published var rows: [LedgerRow] = []
    @Published var total: UInt64 = 0
    @Published var name = defaultLedgerName
    @Published var error: String?
    @Published var loading = false
    /// 写入者可选的会话，最近活动的在前。
    @Published var sessions: [SessionItem] = []
    /// 写成功后的提示（「已写入第 N 行」）。
    @Published var notice: String? = nil
    @Published var writing = false

    init(engine: EngineApi) {
        self.engine = engine
    }

    func refresh() async {
        loading = true
        do {
            let head = try await engine.ledgerPage(afterRow: 0, limit: 1)
            total = head.total
            name = head.name
            let after: UInt64 = head.total > 100 ? head.total - 100 : 0
            let page = try await engine.ledgerPage(afterRow: after, limit: 100)
            rows = Array(page.rows.reversed())
        } catch {
            self.error = describeError(error)
        }
        await reloadSessions()
        loading = false
    }

    func reloadSessions() async {
        if let list = try? await engine.listSessions() {
            sessions = list.sorted { $0.updatedAt > $1.updatedAt }
        }
    }

    /// 写一条。成功返回 true（表单清空）；被闸门拦下返回 false，原文留着改了再交。
    func append(_ note: LedgerNote) async -> Bool {
        error = nil
        notice = nil
        writing = true
        defer { writing = false }
        var draft = note
        if draft.actor.isEmpty {
            // 进页面时对话页可能还没建好会话：交之前再找一次最近的
            await reloadSessions()
            guard let first = sessions.first else {
                error = "还没有会话：先去对话页开一个，账本要记是哪个会话写的"
                return false
            }
            draft.actor = first.id
        }
        do {
            let r = try await engine.ledgerAppend(draft)
            notice = "已写入第 \(r.rowId) 行（\(ledgerTypeLabel(r.entryType))）"
            await refresh()
            return true
        } catch {
            self.error = describeError(error)
            return false
        }
    }
}

@MainActor
struct MemoryScreen: View {
    @EnvironmentObject private var app: AppModel

    var body: some View {
        LedgerContent(engine: app.engine)
    }
}

@MainActor
struct LedgerContent: View {
    @StateObject private var model: LedgerModel
    @ObservedObject private var bus = EngineBus.shared
    @ObservedObject private var titles = SessionTitles.shared
    @Environment(\.palette) private var p
    @State private var type = "fact"
    @State private var text = ""
    @State private var ref = ""
    @State private var feel = ""
    /// 写入者会话 id；空 = 还没选，用最近活动的会话。
    @State private var actor = ""

    init(engine: EngineApi) {
        _model = StateObject(wrappedValue: LedgerModel(engine: engine))
    }

    /// 整体只读、账本只读都写不了账本。
    private var readOnly: ReadOnlyInfo? { bus.readOnly }

    private var canAppend: Bool {
        readOnly == nil && !model.writing && !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func hint(_ code: String) -> String {
        ledgerEntryKinds.first(where: { $0.code == code })?.hint ?? ""
    }

    /// 选中的会话被删了、或者还没选：落回最近活动的那个。
    private func syncActor() {
        if actor.isEmpty || !model.sessions.contains(where: { $0.id == actor }) {
            actor = model.sessions.first?.id ?? ""
        }
    }

    private func submit() {
        let trimmedFeel = feel.trimmingCharacters(in: .whitespacesAndNewlines)
        let note = LedgerNote(
            entryType: type,
            text: text,
            ledgerRef: ledgerRefFromInput(ref),
            feel: trimmedFeel.isEmpty ? nil : trimmedFeel,
            actor: actor
        )
        Task {
            if await model.append(note) {
                // 写成功才清空；被闸门拦下时原文留着，改了再交
                text = ""
                ref = ""
                feel = ""
                syncActor()
            }
        }
    }

    @ViewBuilder
    private var form: some View {
        if let ro = readOnly {
            Text((ro.scope == .whole ? "整体只读" : "账本只读") + "：现在不能写账本（\(ro.reason)）")
                .font(.footnote)
                .foregroundStyle(ro.scope == .whole ? p.err : p.warn)
                .accessibilityIdentifier("ledger_readonly")
        }
        Group {
            Picker("类型", selection: $type) {
                ForEach(ledgerEntryKinds) { k in
                    Text("\(ledgerTypeLabel(k.code))（\(k.code)）").tag(k.code)
                }
            }
            .pickerStyle(.menu)
            .accessibilityIdentifier("ledger_type")
            Text(hint(type))
                .font(.caption)
                .foregroundStyle(p.textMuted)
            if type == "promise" {
                Text("承诺：从这里写算你本人签字。它必须由当前主导（lead）的会话写，否则闸门会拦下。")
                    .font(.caption)
                    .foregroundStyle(p.warn)
                    .accessibilityIdentifier("ledger_promise_hint")
            }
            if type == "lead" {
                Text("主导要写明「第 N 代」，并引用一行（下面填行号，如 1）。")
                    .font(.caption)
                    .foregroundStyle(p.warn)
            }
            TextField("正文", text: $text, axis: .vertical)
                .lineLimit(1...6)
                .accessibilityIdentifier("ledger_text")
            TextField("引用（可选）：填行号，如 1；也可以填别的门牌", text: $ref)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .accessibilityIdentifier("ledger_ref")
            TextField("感受（可空）：这件事有感觉就写，没有就空着", text: $feel, axis: .vertical)
                .lineLimit(1...3)
                .accessibilityIdentifier("ledger_feel")
            if model.sessions.isEmpty {
                Text("还没有会话：先去对话页开一个（写入者要记是哪个会话）")
                    .font(.caption)
                    .foregroundStyle(p.textMuted)
            } else {
                Picker("写入者", selection: $actor) {
                    ForEach(model.sessions) { s in
                        Text(titles.title(s)).tag(s.id)
                    }
                }
                .pickerStyle(.menu)
                .accessibilityIdentifier("ledger_actor")
                Text("写入者用这个会话的身份；默认是最近活动的会话")
                    .font(.caption)
                    .foregroundStyle(p.textMuted)
            }
            Button(model.writing ? "正在写…" : "追加") { submit() }
                .disabled(!canAppend)
                .accessibilityIdentifier("ledger_append")
        }
        .disabled(readOnly != nil)
        if let n = model.notice {
            Text(n)
                .font(.caption)
                .foregroundStyle(p.ok)
                .accessibilityIdentifier("ledger_notice")
        }
        if model.error != nil {
            ErrorLine(text: model.error) { model.error = nil }
        }
    }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    form
                } header: {
                    Text("写一条")
                }
                Section {
                    if model.rows.isEmpty && !model.loading {
                        Text("账本还是空的")
                            .foregroundStyle(p.textMuted)
                            .listRowBackground(Color.clear)
                    }
                    ForEach(model.rows) { r in
                        LedgerRowView(row: r, ledgerName: model.name)
                            .listRowBackground(Color.clear)
                    }
                } header: {
                    Text("\(model.name) · 共 \(model.total) 行 · 只追加、不能改")
                        .accessibilityIdentifier("ledger_title")
                }
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .scrollDismissesKeyboard(.interactively)
            .background(p.surface0)
            .navigationTitle(model.name)
            .navigationBarTitleDisplayMode(.inline)
            .refreshable { await model.refresh() }
            .task {
                await model.refresh()
                syncActor()
            }
            .onChange(of: model.sessions) { _ in syncActor() }
            .accessibilityIdentifier("ledger_list")
        }
    }
}

struct LedgerRowView: View {
    @Environment(\.palette) private var p
    let row: LedgerRow
    let ledgerName: String

    /// 「#行号 · 类型 · 时间」，同步进来的写「来自 <电脑名>（电脑端第 N 行）」，本人签的写「人签」。
    private var meta: String {
        var s = "#\(row.rowId) · \(ledgerTypeLabel(row.entryType)) · \(row.t)"
        if row.imported {
            s += " · " + (row.origin ?? "导入")
            if let line = row.legacyLine { s += "（电脑端第 \(line) 行）" }
        }
        if row.byUser { s += " · 人签" }
        return s
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(meta)
                .font(.caption2)
                .foregroundStyle(p.textMuted)
            ExpandableText(text: row.text)
            if let r = row.ledgerRef {
                Text("引用：" + displayRef(r, ledgerName: ledgerName))
                    .font(.caption2)
                    .foregroundStyle(p.textSecondary)
            }
        }
        .padding(.vertical, 4)
        .accessibilityIdentifier("ledger_row_\(row.rowId)")
    }
}
