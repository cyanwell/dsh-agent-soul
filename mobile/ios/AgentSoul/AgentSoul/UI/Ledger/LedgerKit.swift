import SwiftUI

// 账本页的统计卡、筛选条、一行（F10 / F14；同安卓 ui/ledger/LedgerKit.kt）。
// 列表的状态和翻页在 MemoryScreen.swift 的 LedgerModel 里。

enum MemLedger {
    /// 筛选条里的类型顺序（同电脑端《墨》账本管理）：承诺、搁置带未结数，排前面。
    static let filterTypes = ["fact", "promise", "shelved", "gain", "loss", "lead", "persona", "container"]

    /// ISO 时间只留到分钟：2026-10-01T10:02:00+08:00 显示成 2026-10-01 10:02。认不出的原样。
    static func shortTime(_ iso: String) -> String {
        let chars = Array(iso)
        guard chars.count >= 16, chars[10] == "T" else { return iso }
        return String(chars[0..<10]) + " " + String(chars[11..<16])
    }
}

/// 账本概况（ledgerStats）：总数、本机 / 同步导入、各类型条数、最早最新、当前主导，
/// 和未结台账（同电脑端活体页「未结的活」：承诺 + 搁置；放了 7 天以上还没结的算陈账，用警示色）。
struct LedgerStatsCard: View {
    @Environment(\.palette) private var p
    let stats: LedgerSummary?
    let ledgerName: String
    /// 点「当前主导」那一行：交出去的是门牌原文（墨:<行>）。
    var onOpenRef: ((String) -> Void)? = nil

    private func typesLine(_ s: LedgerSummary) -> String {
        let parts = s.byType.filter { $0.count > 0 }.map { "\(ledgerTypeLabel($0.entryType)) \($0.count)" }
        return parts.isEmpty ? "还没有条目" : parts.joined(separator: " · ")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let s = stats {
                Text("共 \(s.total) 行 · 本机写的 \(s.local) · 同步导入的 \(s.imported)")
                    .foregroundStyle(p.textPrimary)
                    .accessibilityIdentifier("ledger_stats_total")
                Text("按类型：" + typesLine(s))
                    .foregroundStyle(p.textSecondary)
                    .accessibilityIdentifier("ledger_stats_types")
                let span = [s.firstT.map { "最早 " + MemLedger.shortTime($0) }, s.lastT.map { "最新 " + MemLedger.shortTime($0) }].compactMap { $0 }
                if !span.isEmpty {
                    Text(span.joined(separator: " · "))
                        .foregroundStyle(p.textSecondary)
                        .accessibilityIdentifier("ledger_stats_span")
                }
                HStack(spacing: 4) {
                    Text("当前主导：")
                        .foregroundStyle(p.textSecondary)
                    if let lead = s.currentLeadRow {
                        let ref = "墨:\(lead)"
                        if let open = onOpenRef {
                            Button(displayRef(ref, ledgerName: ledgerName)) { open(ref) }
                                .buttonStyle(.borderless)
                        } else {
                            Text(displayRef(ref, ledgerName: ledgerName))
                                .foregroundStyle(p.accentSecondary)
                        }
                    } else {
                        Text("还没有（先写一条「主导」）")
                            .foregroundStyle(p.textMuted)
                    }
                }
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("ledger_stats_lead")
                MemFlowLayout {
                    Text("未结台账")
                        .foregroundStyle(p.textSecondary)
                    MemBadge(text: "承诺 \(s.openPromises)", color: s.openPromises > 0 ? p.info : p.textMuted)
                        .accessibilityIdentifier("ledger_open_promises")
                    MemBadge(text: "搁置 \(s.openShelved)", color: s.openShelved > 0 ? p.info : p.textMuted)
                        .accessibilityIdentifier("ledger_open_shelved")
                    if s.staleOpen > 0 {
                        MemBadge(text: "陈账 \(s.staleOpen)（放了 7 天以上没结）", color: p.warn)
                            .accessibilityIdentifier("ledger_open_stale")
                    } else {
                        MemBadge(text: "没有陈账", color: p.ok)
                            .accessibilityIdentifier("ledger_open_stale")
                    }
                }
                .accessibilityElement(children: .contain)
            } else {
                Text("读取中…")
                    .foregroundStyle(p.textMuted)
            }
        }
        .font(.caption)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("ledger_stats")
    }
}

/// 一排带计数的类型 chip（点了按类型筛，再点取消）。和下面的关键字检索可以叠加。
struct LedgerTypeFilter: View {
    @Environment(\.palette) private var p
    let stats: LedgerSummary?
    let selected: String?
    let onType: (String?) -> Void

    private var types: [String] {
        // 以后内核多出来的类型也列上（排最后），不至于筛不到
        let extra = (stats?.byType ?? []).map(\.entryType).filter { !MemLedger.filterTypes.contains($0) }.sorted()
        return MemLedger.filterTypes + extra
    }

    private func count(_ type: String) -> UInt64 {
        stats?.byType.first(where: { $0.entryType == type })?.count ?? 0
    }

    private func title(_ type: String) -> String {
        var s = "\(ledgerTypeLabel(type)) \(count(type))"
        if let st = stats {
            if type == "promise" { s += " · 未结 \(st.openPromises)" }
            if type == "shelved" { s += " · 未结 \(st.openShelved)" }
        }
        return s
    }

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                MemChip(title: stats.map { "全部 \($0.total)" } ?? "全部", selected: selected == nil, id: "ledger_filter_all") {
                    onType(nil)
                }
                ForEach(types, id: \.self) { t in
                    let on = selected == t
                    MemChip(title: title(t), selected: on, enabled: on || count(t) > 0, id: "ledger_filter_\(t)") {
                        onType(on ? nil : t)
                    }
                }
            }
            .padding(.vertical, 2)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("ledger_filters")
    }
}

/// 关键字检索框：正文、感受、引用、写入者，不分大小写。去抖在页面里做。
struct LedgerSearchField: View {
    @Environment(\.palette) private var p
    @Binding var query: String

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(p.textMuted)
            TextField("检索：正文、感受、引用、写入者，不分大小写", text: $query)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.search)
                .accessibilityIdentifier("ledger_search")
            if !query.isEmpty {
                Button("清空") { query = "" }
                    .buttonStyle(.borderless)
                    .font(.footnote)
                    .accessibilityIdentifier("ledger_search_clear")
            }
        }
    }
}

/// 账本的一行。同步进来的写「来自 <电脑名>」和电脑端原始行号；本人签的写「人签」；当前主导那一行标出来。
/// 引用是门牌：给了 onOpenRef 就能点开原文。
struct LedgerRowView: View {
    @Environment(\.palette) private var p
    let row: LedgerRow
    let ledgerName: String
    var isCurrentLead: Bool = false
    var onOpenRef: ((String) -> Void)? = nil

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
            if isCurrentLead {
                MemBadge(text: "当前主导", color: p.accentPrimary)
                    .accessibilityIdentifier("ledger_row_current_lead")
            }
            ExpandableText(text: row.text)
            if let r = row.ledgerRef {
                HStack(spacing: 4) {
                    Text("引用：")
                        .font(.caption2)
                        .foregroundStyle(p.textSecondary)
                    if let open = onOpenRef {
                        Button(displayRef(r, ledgerName: ledgerName)) { open(r) }
                            .font(.caption2)
                            .lineLimit(1)
                            .accessibilityIdentifier("ledger_ref_tag")
                    } else {
                        Text(displayRef(r, ledgerName: ledgerName))
                            .font(.caption2)
                            .foregroundStyle(p.textSecondary)
                    }
                }
            }
        }
        .padding(.vertical, 4)
        // 一行里有「展开全文」和引用两个按钮：borderless 才能各点各的，不会点一下两个都触发
        .buttonStyle(.borderless)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("ledger_row_\(row.rowId)")
    }
}
