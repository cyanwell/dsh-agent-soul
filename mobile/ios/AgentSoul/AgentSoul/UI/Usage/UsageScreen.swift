import SwiftUI

// 设置 → 用量与花费（E35，§1.17 D；同安卓 ui/usage/UsageScreen.kt）。
// 区间预设、分组页签、汇总（请求、失败、各项 token、花费）、分组列表，再加最近的请求明细（按时间倒序，用 before 往前翻）。
// 花费只在有统一币种时显示；有没价目的请求时写清楚、引导去「模型价格」。不记提示词和回复正文。

/// 一次概览的结果，连同它对应的区间和分组一起存：页签切得快时，界面不会拿旧数据配新标题。
struct UsageShown: Equatable {
    var preset: UsageRangePreset
    var group: UsageGrouping
    var since: Date
    var until: Date
    var data: UsageReport
}

@MainActor
final class UsageModel: ObservableObject {
    /// 请求明细每页多少条（RequestFilter.limit ≤ 500）。
    static let eventsPage: UInt32 = 100

    let engine: EngineApi
    @Published private(set) var preset: UsageRangePreset = .last7
    @Published private(set) var group: UsageGrouping = .day
    @Published private(set) var shown: UsageShown? = nil
    @Published private(set) var events: [RequestLog] = []
    @Published private(set) var failedOnly = false
    /// 再往前已经没有了。
    @Published private(set) var eventsEnd = false
    @Published private(set) var eventsLoading = false
    @Published var error: String? = nil

    // 每发一次请求加一；结果回来时号码对不上就丢掉（用户已经切到别的区间或开关了）
    private var overviewSeq = 0
    private var eventsSeq = 0
    private var seenGeneration: Int

    init(engine: EngineApi) {
        self.engine = engine
        seenGeneration = EngineBus.shared.generation
    }

    /// 用量的错误说法：Invalid 写清楚是哪个日期。
    private static func describe(_ error: Error) -> String {
        guard let e = error as? EngineError, let field = e.field else { return describeError(error) }
        switch field {
        case "since": return "开始日期（since）不对：\(e.message)"
        case "until": return "结束日期（until）不对：\(e.message)"
        case "before": return "翻页的时间点（before）不对：\(e.message)"
        default: return "条件不对（\(field)）：\(e.message)"
        }
    }

    /// 换区间：chip 马上变，概览在后台重取。
    func setPreset(_ p: UsageRangePreset) {
        guard p != preset else { return }
        preset = p
        Task { await self.loadOverview() }
    }

    /// 换分组：页签马上变，概览在后台重取。
    func setGroup(_ g: UsageGrouping) {
        guard g != group else { return }
        group = g
        Task { await self.loadOverview() }
    }

    func loadOverview() async {
        overviewSeq += 1
        let seq = overviewSeq
        let pr = preset
        let g = group
        let span = pr.span()
        do {
            let r = try await engine.usageOverview(UsageWindow(since: UsageFmt.day(span.since), until: UsageFmt.day(span.until), groupBy: g))
            guard seq == overviewSeq else { return }
            shown = UsageShown(preset: pr, group: g, since: span.since, until: span.until, data: r)
        } catch {
            guard seq == overviewSeq else { return }
            self.error = Self.describe(error)
        }
    }

    /// 只看失败：开关马上变，明细从最新的一条重取。
    func setFailedOnly(_ on: Bool) {
        guard on != failedOnly else { return }
        failedOnly = on
        Task { await self.reloadEvents() }
    }

    /// 从最新的一条重新取。
    func reloadEvents() async {
        eventsSeq += 1
        events = []
        eventsEnd = false
        eventsLoading = false
        await loadMoreEvents()
    }

    /// 再往前取一页：before 填已经拿到的最早一条的时间。
    func loadMoreEvents() async {
        guard !eventsLoading, !eventsEnd else { return }
        eventsLoading = true
        let seq = eventsSeq
        let before = events.last?.t
        do {
            let page = try await engine.requestEvents(RequestFilter(limit: Self.eventsPage, sessionId: nil, failedOnly: failedOnly, before: before))
            guard seq == eventsSeq else { return }
            // 边界上同一时刻的请求可能两页都带上，去一下重
            var seen = Set(events.map(\.id))
            for e in page where !seen.contains(e.id) {
                events.append(e)
                seen.insert(e.id)
            }
            if page.count < Int(Self.eventsPage) { eventsEnd = true }
        } catch {
            guard seq == eventsSeq else { return }
            self.error = Self.describe(error)
            // 出错就先停在这里，免得翻到底时一直重试；下拉刷新或换开关会重来
            eventsEnd = true
        }
        eventsLoading = false
    }

    /// 进页面时：概览每次都重读（从价格页回来，花费可能变了）；明细已经有了就不重取，免得翻过的页丢掉。
    func enter() async {
        if EngineBus.shared.generation != seenGeneration {
            seenGeneration = EngineBus.shared.generation
            await reloadAll()
            return
        }
        await loadOverview()
        if events.isEmpty && !eventsEnd { await reloadEvents() }
    }

    /// 汇总和明细都重取（下拉刷新、引擎重启后）。
    func reloadAll() async {
        seenGeneration = EngineBus.shared.generation
        error = nil
        await loadOverview()
        await reloadEvents()
    }
}

/// 设置 → 用量与花费。设置页的入口直接 `UsageScreen()`；环境里要有 AppModel。
@MainActor
struct UsageScreen: View {
    @EnvironmentObject private var app: AppModel

    init() {}

    var body: some View {
        UsageContent(engine: app.engine)
    }
}

@MainActor
private struct UsageContent: View {
    /// 分组列表默认先列多少行，多了点「全部」。
    private static let rowsPreview = 20

    @StateObject private var model: UsageModel
    @ObservedObject private var bus = EngineBus.shared
    @Environment(\.palette) private var p
    @State private var showAllRows = false

    init(engine: EngineApi) {
        _model = StateObject(wrappedValue: UsageModel(engine: engine))
    }

    var body: some View {
        List {
            Section { filters }
            if model.error != nil {
                Section {
                    ErrorLine(text: model.error) { model.error = nil }
                }
            }
            Section {
                overview
            } header: {
                if let s = model.shown {
                    Text(s.preset.label + " · " + spanText(s))
                }
            }
            if let s = model.shown {
                Section {
                    groupRows(s)
                } header: {
                    Text(s.group == .day ? "逐日明细" : "按" + UsageFmt.groupLabel(s.group))
                }
            }
            Section {
                eventsSection
            } header: {
                Text("请求明细")
            }
        }
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(p.surface0)
        .navigationTitle("用量与花费")
        .navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("usage_page")
        .refreshable { await model.reloadAll() }
        .task { await model.enter() }
        // 引擎重启：用量记录跟着数据根走，汇总和明细都重取
        .onChange(of: bus.generation) { _ in
            Task { await model.reloadAll() }
        }
    }

    private func spanText(_ s: UsageShown) -> String {
        let a = UsageFmt.day(s.since)
        let b = UsageFmt.day(s.until)
        return a == b ? a : "\(a) 至 \(b)"
    }

    // —— 区间、分组、去价格页 ——

    @ViewBuilder
    private var filters: some View {
        VStack(alignment: .leading, spacing: 6) {
            MemCaption(text: "时间")
            MemFlowLayout {
                ForEach(UsageRangePreset.allCases, id: \.self) { pr in
                    MemChip(title: pr.label, selected: model.preset == pr, id: "usage_range_\(pr.key)") {
                        showAllRows = false
                        model.setPreset(pr)
                    }
                }
            }
        }
        .accessibilityElement(children: .contain)
        VStack(alignment: .leading, spacing: 6) {
            MemCaption(text: "分组")
            MemFlowLayout {
                ForEach(UsageGrouping.allCases, id: \.self) { g in
                    MemChip(title: UsageFmt.groupLabel(g), selected: model.group == g, accent: p.accentSecondary, id: "usage_group_\(UsageFmt.groupKey(g))") {
                        showAllRows = false
                        model.setGroup(g)
                    }
                }
            }
        }
        .accessibilityElement(children: .contain)
        NavigationLink {
            PricingScreen()
        } label: {
            EntryLabel(title: "模型价格", detail: "按每百万 token 填单价，花费才算得出来")
        }
        .accessibilityIdentifier("usage_open_pricing")
    }

    // —— 汇总 ——

    private func kpi(_ label: String, _ value: String, _ id: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label)
                .font(.caption2)
                .foregroundStyle(p.textMuted)
            Text(value)
                .font(.headline)
                .foregroundStyle(p.textPrimary)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier(id)
    }

    private func failuresText(_ t: UsageSum) -> String {
        guard t.requests > 0, t.failures > 0 else { return String(t.failures) }
        return "\(t.failures)（\(t.failures * 100 / t.requests)%）"
    }

    @ViewBuilder
    private var overview: some View {
        if let s = model.shown {
            let t = s.data.totals
            let cur = s.data.currency
            VStack(alignment: .leading, spacing: 10) {
                Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 10) {
                    GridRow {
                        kpi("请求", String(t.requests), "usage_kpi_requests")
                        kpi("失败", failuresText(t), "usage_kpi_failures")
                    }
                    GridRow {
                        kpi("输入 token", UsageFmt.tokens(t.promptTokens), "usage_kpi_prompt")
                        kpi("输出 token", UsageFmt.tokens(t.completionTokens), "usage_kpi_completion")
                    }
                    GridRow {
                        kpi("缓存命中", UsageFmt.tokens(t.cachedTokens), "usage_kpi_cached")
                        kpi("缓存写入", UsageFmt.tokens(t.cacheWriteTokens), "usage_kpi_cache_write")
                    }
                    GridRow {
                        kpi("思考 token", UsageFmt.tokens(t.reasoningTokens), "usage_kpi_reasoning")
                        kpi("花费", UsageFmt.money(t.cost, cur), "usage_kpi_cost")
                    }
                }
                if s.data.unpricedRequests > 0 {
                    Text("有 \(s.data.unpricedRequests) 次请求没有价目，花费未计入。到「模型价格」从用过的模型添加、填上单价就能算。")
                        .font(.caption)
                        .foregroundStyle(p.warn)
                        .accessibilityIdentifier("usage_unpriced")
                    NavigationLink {
                        PricingScreen()
                    } label: {
                        Text("去「模型价格」")
                            .font(.footnote)
                    }
                    .accessibilityIdentifier("usage_unpriced_go")
                } else if cur == nil && t.requests > 0 && UsageFmt.tokenSum(t) > 0 {
                    Text("花费显示「—」：这段时间的价目混了不同币种，没法加在一起。")
                        .font(.caption)
                        .foregroundStyle(p.textMuted)
                        .accessibilityIdentifier("usage_mixed_currency")
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("usage_overview")
        } else {
            HStack {
                Spacer()
                ProgressView()
                Spacer()
            }
        }
    }

    // —— 分组列表 ——

    private func rowName(_ s: UsageShown, _ r: UsageLine) -> String {
        if s.group == .origin { return UsageFmt.originKeyLabel(key: r.key, label: r.label) }
        return r.label.isEmpty ? r.key : r.label
    }

    private func rowDetail(_ t: UsageSum) -> String {
        var s = "请求 \(t.requests)"
        if t.failures > 0 { s += " · 失败 \(t.failures)" }
        s += " · 输入 \(UsageFmt.tokens(t.promptTokens)) · 输出 \(UsageFmt.tokens(t.completionTokens))"
        s += " · 缓存命中 \(UsageFmt.tokens(t.cachedTokens))"
        if t.cacheWriteTokens > 0 { s += " · 缓存写入 \(UsageFmt.tokens(t.cacheWriteTokens))" }
        if t.reasoningTokens > 0 { s += " · 思考 \(UsageFmt.tokens(t.reasoningTokens))" }
        return s
    }

    @ViewBuilder
    private func groupRows(_ s: UsageShown) -> some View {
        // 按天时最近的在上面
        let rows = s.group == .day ? s.data.rows.sorted { $0.key > $1.key } : s.data.rows
        if rows.isEmpty {
            Text("这段时间没有请求。")
                .font(.caption)
                .foregroundStyle(p.textMuted)
                .accessibilityIdentifier("usage_rows_empty")
        }
        ForEach(showAllRows ? rows : Array(rows.prefix(Self.rowsPreview))) { r in
            VStack(alignment: .leading, spacing: 2) {
                HStack {
                    Text(rowName(s, r))
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(p.textPrimary)
                        .lineLimit(1)
                    Spacer(minLength: 8)
                    Text(UsageFmt.money(r.totals.cost, s.data.currency))
                        .font(.subheadline)
                        .foregroundStyle(p.textSecondary)
                }
                Text(rowDetail(r.totals))
                    .font(.caption)
                    .foregroundStyle(p.textMuted)
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("usage_row")
        }
        if rows.count > Self.rowsPreview {
            Button(showAllRows ? "收起" : "全部 \(rows.count) 行") { showAllRows.toggle() }
                .accessibilityIdentifier("usage_rows_all")
        }
    }

    // —— 请求明细 ——

    private var failedOnly: Binding<Bool> {
        Binding(
            get: { model.failedOnly },
            set: { on in model.setFailedOnly(on) }
        )
    }

    @ViewBuilder
    private var eventsSection: some View {
        SettingToggleRow(
            title: "只看失败",
            detail: "最近的在上面，一页 \(UsageModel.eventsPage) 条，翻到底接着取更早的。只记用量，不记提示词和回复正文。",
            isOn: failedOnly,
            id: "usage_failed_only"
        )
        ForEach(model.events) { ev in
            eventRow(ev, currency: model.shown?.data.currency)
        }
        HStack {
            Spacer()
            if model.eventsLoading {
                ProgressView()
                    .accessibilityIdentifier("usage_events_loading")
            } else if model.eventsEnd && model.events.isEmpty {
                Text(model.failedOnly ? "没有失败的请求。" : "还没有请求记录。")
                    .font(.caption)
                    .foregroundStyle(p.textMuted)
                    .accessibilityIdentifier("usage_events_empty")
            } else if model.eventsEnd {
                Text("再往前没有了。")
                    .font(.caption)
                    .foregroundStyle(p.textMuted)
                    .accessibilityIdentifier("usage_events_end")
            } else {
                Button("取更早的") { Task { await model.loadMoreEvents() } }
                    .accessibilityIdentifier("usage_events_more")
                    // 翻到底自动取下一页
                    .onAppear {
                        if !model.events.isEmpty { Task { await model.loadMoreEvents() } }
                    }
            }
            Spacer()
        }
    }

    /// 请求明细的一条：时间、发起方、模型、成败和错误码；token、耗时、花费。
    /// 明细本身不带币种：概览有统一币种时借它的符号，没有就只写数。
    private func eventRow(_ ev: RequestLog, currency: String?) -> some View {
        var detail = ev.provider.isEmpty ? "" : ev.provider + " · "
        detail += "输入 \(UsageFmt.tokens(ev.promptTokens)) · 输出 \(UsageFmt.tokens(ev.completionTokens))"
        if ev.cachedTokens > 0 { detail += " · 缓存命中 \(UsageFmt.tokens(ev.cachedTokens))" }
        if ev.cacheWriteTokens > 0 { detail += " · 缓存写入 \(UsageFmt.tokens(ev.cacheWriteTokens))" }
        if ev.reasoningTokens > 0 { detail += " · 思考 \(UsageFmt.tokens(ev.reasoningTokens))" }
        detail += " · " + UsageFmt.latency(ev.latencyMs)
        detail += " · 花费 " + UsageFmt.money(ev.cost, currency ?? "")
        let status = ev.ok ? "成功" : "失败" + (ev.errorCode.map { " · \($0)" } ?? "")
        return VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 6) {
                Text(UsageFmt.time(ev.t))
                    .font(.caption)
                    .foregroundStyle(p.textSecondary)
                MemBadge(text: UsageFmt.originLabel(ev.origin), color: p.accentSecondary)
                Text(ev.model.isEmpty ? "—" : ev.model)
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(p.textPrimary)
                    .lineLimit(1)
                Spacer(minLength: 4)
                MemBadge(text: status, color: ev.ok ? p.ok : p.err)
            }
            Text(detail)
                .font(.caption)
                .foregroundStyle(p.textMuted)
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("usage_event")
    }
}
