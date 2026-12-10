import SwiftUI

/// 底栏「记忆」：账本列表（最近 100 行，新的在上）。账本只追加、不能改；长文折叠，可以展开全文。
@MainActor
final class LedgerModel: ObservableObject {
    let engine: EngineApi
    @Published var rows: [LedgerRow] = []
    @Published var total: UInt64 = 0
    @Published var name = defaultLedgerName
    @Published var error: String?
    @Published var loading = false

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
        loading = false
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
    @Environment(\.palette) private var p

    init(engine: EngineApi) {
        _model = StateObject(wrappedValue: LedgerModel(engine: engine))
    }

    var body: some View {
        NavigationStack {
            List {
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
                if let e = model.error {
                    Section {
                        ErrorLine(text: e) { model.error = nil }
                    }
                }
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .background(p.surface0)
            .navigationTitle(model.name)
            .navigationBarTitleDisplayMode(.inline)
            .refreshable { await model.refresh() }
            .task { await model.refresh() }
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
