import SwiftUI

// 记忆 → 检索（FFI 17 §1.17 A；B02 / B04 / F11；同安卓 ui/echo/EchoSearch.kt）。
// 查会话、账本、书房三个面：关键词、查哪几个面、全部词命中还是部分命中、时间范围（本地日期）、可选按类型筛。
// 结果点开是门牌原文抽屉 EchoOpenSheet（对话页子代理建，这里按固定签名用）。电脑端的星图、HMM、向量检索手机上不做。

// —— 小工具（收在 MemEcho 里，免得和门牌抽屉那边的同名函数撞上）——

enum MemEcho {
    /// 一次默认取多少条（契约默认 50）。
    static let defaultLimit: UInt32 = 50
    /// 「多取一些」时取多少条（契约上限 200）。
    static let maxLimit: UInt32 = 200

    /// 会话帧里能筛的类型。
    static let sessionKinds = ["user", "assistant"]
    /// 账本里能筛的类型（顺序同账本筛选条）。
    static let ledgerKinds = ["fact", "promise", "shelved", "gain", "loss", "lead", "persona", "container"]

    static func surfaceLabel(_ s: EchoScope) -> String {
        switch s {
        case .sessions: return "会话"
        case .ledger: return "账本"
        case .docs: return "书房"
        }
    }

    /// 标识里用的英文名（echo_surface_sessions 等，同安卓 testTag）。
    static func surfaceKey(_ s: EchoScope) -> String {
        switch s {
        case .sessions: return "sessions"
        case .ledger: return "ledger"
        case .docs: return "docs"
        }
    }

    /// 面的颜色：会话用主强调色，账本用暖色，书房用次强调色（同安卓 surfaceColor）。
    static func surfaceColor(_ s: EchoScope, _ p: SoulPalette) -> Color {
        switch s {
        case .sessions: return p.accentPrimary
        case .ledger: return p.warn
        case .docs: return p.accentSecondary
        }
    }

    /// 命中的类型：账本用账本类型的中文名，会话帧用帧类型的中文名；认不得的原样显示。
    static func kindLabel(_ surface: EchoScope, _ kind: String) -> String {
        switch surface {
        case .ledger:
            return ledgerTypeLabel(kind)
        case .sessions, .docs:
            return frameKindLabel(kind)
        }
    }

    static func frameKindLabel(_ kind: String) -> String {
        switch kind {
        case "user": return "你说的"
        case "assistant": return "回复"
        case "summary": return "摘要"
        case "tool_call": return "工具调用"
        case "tool_result": return "工具结果"
        case "event": return "事件"
        case "error": return "出错"
        case "doc": return "书房"
        default: return kind
        }
    }

    /// 类型筛选 chip 上的字。
    static func kindChipLabel(_ kind: String) -> String {
        if sessionKinds.contains(kind) { return "会话 · " + frameKindLabel(kind) }
        return "账本 · " + ledgerTypeLabel(kind)
    }

    private static func isoParser(fractional: Bool) -> ISO8601DateFormatter {
        let f = ISO8601DateFormatter()
        f.formatOptions = fractional ? [.withInternetDateTime, .withFractionalSeconds] : [.withInternetDateTime]
        return f
    }

    private static let isoFractional = isoParser(fractional: true)
    private static let isoPlain = isoParser(fractional: false)

    /// 解析 RFC 3339（带不带毫秒都行）。
    static func parseISO(_ s: String) -> Date? {
        isoFractional.date(from: s) ?? isoPlain.date(from: s)
    }

    private static func formatter(_ format: String) -> DateFormatter {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.calendar = Calendar(identifier: .gregorian)
        f.timeZone = TimeZone.current
        f.dateFormat = format
        return f
    }

    private static let shortThisYear = formatter("MM-dd HH:mm")
    private static let shortOtherYear = formatter("yyyy-MM-dd HH:mm")
    private static let dayFormat = formatter("yyyy-MM-dd")

    /// ISO 时间换成本地的短时间：今年的写「12-09 10:22」，别的年份带上年。解析不了就原样给。
    static func time(_ iso: String?) -> String? {
        guard let s = iso?.trimmingCharacters(in: .whitespaces), !s.isEmpty else { return nil }
        guard let d = parseISO(s) else { return s }
        let cal = Calendar.current
        let sameYear = cal.component(.year, from: d) == cal.component(.year, from: Date())
        return (sameYear ? shortThisYear : shortOtherYear).string(from: d)
    }

    /// 本地日期 YYYY-MM-DD（EchoQuery 的 since / until 用纯日期：since 取当天本地 0 点，until 取当天本地 24 点）。
    static func localDay(_ d: Date) -> String {
        dayFormat.string(from: d)
    }

    /// 书房门牌 file:<路径>:<行> 拆成路径和行号；不是书房门牌返回 nil。
    static func docOfPtr(_ ptr: String) -> (path: String, line: Int?)? {
        let p = ptr.trimmingCharacters(in: .whitespaces)
        let prefix = "file:"
        guard p.hasPrefix(prefix) else { return nil }
        let rest = String(p.dropFirst(prefix.count))
        if let colon = rest.lastIndex(of: ":"), colon > rest.startIndex,
           let line = Int(rest[rest.index(after: colon)...]) {
            return (String(rest[..<colon]), line)
        }
        return (rest, nil)
    }

    /// 书房路径给人看：去掉开头的 soul/。
    static func docDisplayPath(_ path: String) -> String {
        path.hasPrefix("soul/") ? String(path.dropFirst(5)) : path
    }

    /// 是不是中日韩文字（引擎按两字一组切这类词，高亮也按两字一组补）。
    private static func isCjk(_ c: Character) -> Bool {
        guard let v = c.unicodeScalars.first?.value else { return false }
        return (0x2E80...0x9FFF).contains(v) || (0xF900...0xFAFF).contains(v) || (0xFF00...0xFFEF).contains(v)
    }

    private static func sameLetter(_ a: Character, _ b: Character) -> Bool {
        a == b || String(a).lowercased() == String(b).lowercased()
    }

    /// 查询串切成词：按空白、标点、符号切，去重，最多 12 个（同安卓 highlightSnippet）。
    static func terms(_ query: String) -> [String] {
        var out: [String] = []
        var cur = ""
        for c in query {
            if c.isWhitespace || c.isPunctuation || c.isSymbol {
                if !cur.isEmpty, !out.contains(cur) { out.append(cur) }
                cur = ""
            } else {
                cur.append(c)
            }
        }
        if !cur.isEmpty, !out.contains(cur) { out.append(cur) }
        return Array(out.prefix(12))
    }

    /// 在片段里把关键词标出来，不分大小写；某个中文词整串没出现时，按两字一组补标
    /// （引擎就是两字一组算命中的，部分命中的结果里常常只有其中几组）。
    static func highlight(_ text: String, query: String, color: Color, isLight: Bool) -> AttributedString {
        let words = terms(query)
        let chars = Array(text)
        guard !words.isEmpty, !chars.isEmpty else { return AttributedString(text) }
        var marks = [Bool](repeating: false, count: chars.count)

        func mark(_ word: [Character]) -> Bool {
            guard !word.isEmpty, word.count <= chars.count else { return false }
            var found = false
            var i = 0
            while i + word.count <= chars.count {
                var ok = true
                for k in 0..<word.count where !sameLetter(chars[i + k], word[k]) {
                    ok = false
                    break
                }
                if ok {
                    found = true
                    for k in i..<(i + word.count) { marks[k] = true }
                    i += word.count
                } else {
                    i += 1
                }
            }
            return found
        }

        for w in words {
            let wc = Array(w)
            if !mark(wc) && wc.count >= 3 && wc.contains(where: isCjk) {
                for i in 0..<(wc.count - 1) where isCjk(wc[i]) && isCjk(wc[i + 1]) {
                    _ = mark([wc[i], wc[i + 1]])
                }
            }
        }
        guard marks.contains(true) else { return AttributedString(text) }

        var out = AttributedString()
        var i = 0
        while i < chars.count {
            let on = marks[i]
            var j = i
            while j < chars.count && marks[j] == on { j += 1 }
            var part = AttributedString(String(chars[i..<j]))
            if on {
                part.backgroundColor = color.opacity(isLight ? 0.22 : 0.30)
                part.font = Font.callout.bold()
            }
            out.append(part)
            i = j
        }
        return out
    }

    /// 检索失败的说法：Invalid 写清楚是哪个条件（since / until / query），别的照引擎的话。
    static func describeFailure(_ error: Error) -> String {
        if let local = error as? MemEchoLocalError { return local.message }
        guard let e = error as? EngineError else { return describeError(error) }
        guard let field = e.field else { return e.message }
        switch field {
        case "since": return "开始日期（since）不对：\(e.message)"
        case "until": return "结束日期（until）不对：\(e.message)"
        case "query": return "要查的词不对（query）：\(e.message)"
        default: return "检索条件不对（\(field)）：\(e.message)"
        }
    }
}

/// 本地先拦下的检索条件问题（不发请求）。
struct MemEchoLocalError: Error {
    let message: String
}

/// 时间范围：只管会话和账本，书房没有时间，不受影响。
enum MemEchoRange: Hashable, CaseIterable {
    case any, week, month, custom

    var label: String {
        switch self {
        case .any: return "不限时间"
        case .week: return "最近 7 天"
        case .month: return "最近 30 天"
        case .custom: return "自己选日期"
        }
    }

    var key: String {
        switch self {
        case .any: return "any"
        case .week: return "week"
        case .month: return "month"
        case .custom: return "custom"
        }
    }
}

/// 检索条件（关键词以外的部分）。surfaces 为空 = 三个面都查；kinds 为空 = 不按类型筛。
struct MemEchoForm: Equatable {
    var surfaces: [EchoScope] = []
    var mode: EchoMatch = .allTerms
    var range: MemEchoRange = .any
    /// 也查注入面 / 二手转录（FFI 20 §1.20 C），默认不查。
    var includeInjected = false
    var includeTranscripts = false
    /// 「自己选日期」的起止（本地日期，含首尾两天）；nil = 这一头不限。
    var since: Date? = nil
    var until: Date? = nil
    var kinds: [String] = []
}

/// 发出去的一次检索：重试、换条件重查、多取一些都从它来。
struct MemEchoAsk: Equatable {
    var text: String
    var form: MemEchoForm
    var limit: UInt32

    /// 拼成引擎的检索条件。起止颠倒在本地就拦下（不发请求），说法同引擎的 Invalid。
    func request(now: Date = Date()) throws -> EchoSearchRequest {
        let cal = Calendar.current
        let today = cal.startOfDay(for: now)
        var since: String? = nil
        var until: String? = nil
        switch form.range {
        case .any:
            break
        case .week:
            since = cal.date(byAdding: .day, value: -6, to: today).map(MemEcho.localDay)
        case .month:
            since = cal.date(byAdding: .day, value: -29, to: today).map(MemEcho.localDay)
        case .custom:
            if let s = form.since, let u = form.until, cal.startOfDay(for: u) < cal.startOfDay(for: s) {
                throw MemEchoLocalError(message: "结束日期（until）早于开始日期（since）：把「到」改晚一点，或者把「从」改早一点。")
            }
            since = form.since.map(MemEcho.localDay)
            until = form.until.map(MemEcho.localDay)
        }
        let order = EchoScope.allCases
        return EchoSearchRequest(
            query: text,
            surfaces: order.filter { form.surfaces.contains($0) },
            sessionId: nil,
            mode: form.mode,
            since: since,
            until: until,
            kinds: form.kinds,
            limit: limit,
            fresh: true,
            // 白盒归因（U-20，§1.19 B）：每条命中带上 explain，「为什么命中」抽屉用
            explain: true,
            includeInjected: form.includeInjected,
            includeTranscripts: form.includeTranscripts
        )
    }
}

/// 检索区的状态。放在 ObservableObject 里：切到账本页签再回来，输入的字、条件和结果都还在。
@MainActor
final class EchoSearchModel: ObservableObject {
    let engine: EngineApi
    /// 输入框里的字。
    @Published var text = ""
    @Published private(set) var form = MemEchoForm()
    @Published private(set) var running = false
    /// 最近发出的一次（结果、失败都对应它）。
    @Published private(set) var ask: MemEchoAsk? = nil
    @Published private(set) var result: EchoSearchResult? = nil
    /// 界面自己量的耗时（毫秒）。
    @Published private(set) var elapsedMs: Int? = nil
    /// 失败时给人看的一句话；有它就显示失败卡。
    @Published private(set) var failure: String? = nil
    /// 最近一次知道的索引规模（重查的时候也留着，顶部一直有）。
    @Published private(set) var indexUnits: UInt64? = nil
    @Published private(set) var indexUpdatedAt: String? = nil

    private var job: Task<Void, Never>? = nil
    private var seq = 0
    /// 看到过的引擎代数：变了说明重启过，旧结果的门牌可能已经不在了。
    private var seenGeneration: Int

    init(engine: EngineApi) {
        self.engine = engine
        seenGeneration = EngineBus.shared.generation
    }

    /// 用输入框里的字查。空查询不发请求。
    func search() {
        let q = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return }
        launch(MemEchoAsk(text: q, form: form, limit: MemEcho.defaultLimit))
    }

    /// 改条件；已经查过的话，用上次的关键词按新条件重查。
    func update(_ change: (inout MemEchoForm) -> Void) {
        var f = form
        change(&f)
        guard f != form else { return }
        form = f
        guard let last = ask else { return }
        launch(MemEchoAsk(text: last.text, form: f, limit: MemEcho.defaultLimit))
    }

    func retry() {
        if let a = ask { launch(a) }
    }

    /// 结果条数到顶时多取一些（最多 200 条）。
    func more() {
        guard var a = ask else { return }
        a.limit = MemEcho.maxLimit
        launch(a)
    }

    /// 页面出现、引擎代数变化时调：重启过就按原条件重查一遍。
    func syncGeneration(_ g: Int) {
        guard g != seenGeneration else { return }
        seenGeneration = g
        retry()
    }

    private func launch(_ a: MemEchoAsk) {
        job?.cancel()
        seq += 1
        let mine = seq
        ask = a
        failure = nil
        let request: EchoSearchRequest
        do {
            request = try a.request()
        } catch {
            running = false
            result = nil
            elapsedMs = nil
            failure = MemEcho.describeFailure(error)
            return
        }
        running = true
        let engine = self.engine
        job = Task { [weak self] in
            let started = Date()
            do {
                let r = try await engine.echoSearch(request)
                guard let self = self, self.seq == mine else { return }
                self.result = r
                self.indexUnits = r.indexedUnits
                self.indexUpdatedAt = r.indexUpdatedAt
                self.elapsedMs = Int(Date().timeIntervalSince(started) * 1000)
                self.failure = nil
                self.running = false
            } catch {
                // 只认最新发出的那一次：旧请求晚回来（或被取消）不盖掉新的
                guard let self = self, self.seq == mine else { return }
                self.result = nil
                self.elapsedMs = nil
                self.failure = MemEcho.describeFailure(error)
                self.running = false
            }
        }
    }
}

/// 单独用的检索页（自己带状态）。记忆页里用的是 EchoSearchPanel，状态由记忆页持有，切页签不丢。
/// onOpenSession：抽屉里「到对话里看」；跳不了就不传。
@MainActor
struct EchoSearchScreen: View {
    @EnvironmentObject private var app: AppModel
    private let onOpenSession: ((_ sessionId: String, _ seq: UInt64?) -> Void)?

    init(onOpenSession: ((_ sessionId: String, _ seq: UInt64?) -> Void)? = nil) {
        self.onOpenSession = onOpenSession
    }

    var body: some View {
        EchoSearchHost(engine: app.engine, ledgerName: app.status?.ledgerName ?? defaultLedgerName, onOpenSession: onOpenSession)
    }
}

@MainActor
private struct EchoSearchHost: View {
    @StateObject private var model: EchoSearchModel
    let ledgerName: String
    let onOpenSession: ((_ sessionId: String, _ seq: UInt64?) -> Void)?

    init(engine: EngineApi, ledgerName: String, onOpenSession: ((_ sessionId: String, _ seq: UInt64?) -> Void)?) {
        _model = StateObject(wrappedValue: EchoSearchModel(engine: engine))
        self.ledgerName = ledgerName
        self.onOpenSession = onOpenSession
    }

    var body: some View {
        EchoSearchPanel(model: model, ledgerName: ledgerName, onOpenSession: onOpenSession)
            .navigationTitle("检索")
            .navigationBarTitleDisplayMode(.inline)
    }
}

/// 检索区：条件、状态（索引规模 / 失败卡 / 空结果建议）、结果列表。点结果打开门牌原文抽屉。
@MainActor
struct EchoSearchPanel: View {
    @EnvironmentObject private var app: AppModel
    @ObservedObject var model: EchoSearchModel
    let ledgerName: String
    let onOpenSession: ((_ sessionId: String, _ seq: UInt64?) -> Void)?
    @ObservedObject private var bus = EngineBus.shared
    @ObservedObject private var titles = SessionTitles.shared
    @Environment(\.palette) private var p
    @FocusState private var queryFocused: Bool
    @State private var opened: MemEchoTarget? = nil
    @State private var showKinds = false
    /// 展开了归因抽屉的命中（按名次下标，U-20）。
    @State private var whyOpen: Set<Int> = []
    /// 「别再用这条」要确认的那一条（FFI 21 手动隔离）。
    @State private var quarantineTarget: EchoSearchHit? = nil
    @State private var showQuarantine = false

    init(model: EchoSearchModel, ledgerName: String, onOpenSession: ((_ sessionId: String, _ seq: UInt64?) -> Void)? = nil) {
        _model = ObservedObject(wrappedValue: model)
        self.ledgerName = ledgerName
        self.onOpenSession = onOpenSession
    }

    private var hits: [EchoSearchHit] { model.result?.hits ?? [] }

    private var blank: Bool {
        model.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func go() {
        queryFocused = false
        model.search()
    }

    /// 抽屉里「到对话里看」：先收起抽屉，再交给宿主跳转。宿主没给就不传，抽屉里不出这个按钮。
    private var jump: ((_ sessionId: String, _ seq: UInt64?) -> Void)? {
        guard let f = onOpenSession else { return nil }
        return { sid, seq in
            opened = nil
            f(sid, seq)
        }
    }

    /// 换了一次查询（关键词或排第一的结果变了）：结果出来后把第一条滚进屏幕。「多取一些」不算。
    private var resultKey: String {
        "\(model.ask?.text ?? "")|\(hits.first?.ptr ?? "")"
    }

    var body: some View {
        ScrollViewReader { proxy in
            list
                .onChange(of: resultKey) { _ in
                    // 表单（查哪里、时间、也查这些……）比一屏还高时结果在屏幕下面，查完了看不到：滚到第一条，
                    // 放在屏幕中间，上面的索引状态也还在屏幕上
                    guard !hits.isEmpty else { return }
                    Task { @MainActor in
                        try? await Task.sleep(nanoseconds: 50_000_000)
                        withAnimation { proxy.scrollTo("echo_hit_row_0", anchor: .center) }
                    }
                }
        }
    }

    private var list: some View {
        List {
            Section { formRows }
            Section { statusRows }
            if showEmpty {
                Section { emptyCard }
            }
            if !hits.isEmpty {
                Section {
                    ForEach(Array(hits.enumerated()), id: \.offset) { pair in
                        hitRow(pair.offset, pair.element)
                            .id("echo_hit_row_\(pair.offset)")
                    }
                    if canMore {
                        Button("只取了前 \(model.ask?.limit ?? MemEcho.defaultLimit) 条 · 多取一些（最多 \(MemEcho.maxLimit) 条）") {
                            model.more()
                        }
                        .accessibilityIdentifier("echo_more")
                    }
                } header: {
                    Text("结果")
                }
            }
        }
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .scrollDismissesKeyboard(.interactively)
        .background(p.surface0)
        .accessibilityIdentifier("echo_page")
        .alert("别再用这条？", isPresented: $showQuarantine, presenting: quarantineTarget) { h in
            Button("别再用") {
                Task {
                    let added = (try? await app.engine.hygieneQuarantine(pointers: [h.ptr])) ?? 0
                    _ = added
                    model.retry()
                }
            }
            .accessibilityIdentifier("echo_quarantine_ok")
            Button("算了", role: .cancel) {}
        } message: { _ in
            Text("以后检索、主动想起、模型查资料都跳过它。原话不删，到「记忆 → 整理」随时能恢复。")
        }
        .sheet(item: $opened) { target in
            EchoOpenSheet(pointer: target.ptr, onOpenSession: jump)
                .environmentObject(app)
                .soulThemed()
        }
        .onAppear { model.syncGeneration(bus.generation) }
        .onChange(of: bus.generation) { g in
            // 引擎重启了：抽屉里的门牌可能已经不在了，收起来，按原条件重查
            opened = nil
            model.syncGeneration(g)
        }
    }

    // —— 条件 ——

    @ViewBuilder
    private var formRows: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(p.textMuted)
            TextField("查会话、账本、书房里说过的话", text: $model.text)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.search)
                .focused($queryFocused)
                .onSubmit { go() }
                .accessibilityIdentifier("echo_query")
            // 查的时候也能再点：新的一次会取消上一次
            Button("检索") { go() }
                .buttonStyle(.borderless)
                .disabled(blank)
                .accessibilityIdentifier("echo_search")
        }

        VStack(alignment: .leading, spacing: 6) {
            MemCaption(text: "查哪里")
            MemFlowLayout {
                MemChip(title: "全部", selected: model.form.surfaces.isEmpty, id: "echo_surface_all") {
                    model.update { $0.surfaces = [] }
                }
                ForEach(EchoScope.allCases, id: \.self) { s in
                    MemChip(
                        title: MemEcho.surfaceLabel(s),
                        selected: model.form.surfaces.contains(s),
                        id: "echo_surface_\(MemEcho.surfaceKey(s))"
                    ) {
                        model.update { f in
                            if let i = f.surfaces.firstIndex(of: s) {
                                f.surfaces.remove(at: i)
                            } else {
                                f.surfaces.append(s)
                            }
                            // 三个都选上等于全部
                            if f.surfaces.count == EchoScope.allCases.count { f.surfaces = [] }
                        }
                    }
                }
            }
        }
        .accessibilityElement(children: .contain)

        VStack(alignment: .leading, spacing: 6) {
            MemCaption(text: "怎么算命中")
            MemFlowLayout {
                MemChip(title: "每个词都要中", selected: model.form.mode == .allTerms, id: "echo_mode_all") {
                    model.update { $0.mode = .allTerms }
                }
                MemChip(title: "部分命中也算", selected: model.form.mode == .anyTerm, id: "echo_mode_any") {
                    model.update { $0.mode = .anyTerm }
                }
            }
        }
        .accessibilityElement(children: .contain)

        // 内容面（FFI 20 §1.20 C）：默认屏蔽注入块和二手转录，免得检索被系统文字、别处转来的聊天淹没
        VStack(alignment: .leading, spacing: 6) {
            MemCaption(text: "也查这些")
            MemFlowLayout {
                MemChip(title: "系统注入", selected: model.form.includeInjected, id: "echo_include_injected") {
                    model.update { $0.includeInjected.toggle() }
                }
                MemChip(title: "二手转录", selected: model.form.includeTranscripts, id: "echo_include_transcripts") {
                    model.update { $0.includeTranscripts.toggle() }
                }
            }
        }
        .accessibilityElement(children: .contain)

        VStack(alignment: .leading, spacing: 6) {
            MemCaption(text: "时间（按本地日期）")
            MemFlowLayout {
                ForEach(MemEchoRange.allCases, id: \.self) { r in
                    MemChip(title: r.label, selected: model.form.range == r, id: "echo_range_\(r.key)") {
                        model.update { f in
                            f.range = r
                            if r == .custom && f.since == nil && f.until == nil {
                                // 第一次选「自己选日期」：先给最近 7 天，用户再改
                                let today = Calendar.current.startOfDay(for: Date())
                                f.since = Calendar.current.date(byAdding: .day, value: -6, to: today)
                            }
                        }
                    }
                }
            }
            if model.form.range != .any {
                Text("书房里的文件没有时间，不受时间范围影响。")
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
            }
        }
        .accessibilityElement(children: .contain)

        if model.form.range == .custom {
            dateRow(title: "从这天起", on: sinceOn, date: sinceDate, id: "echo_since")
            dateRow(title: "到这天为止", on: untilOn, date: untilDate, id: "echo_until")
        }

        DisclosureGroup(isExpanded: $showKinds) {
            VStack(alignment: .leading, spacing: 6) {
                MemFlowLayout {
                    MemChip(title: "不限类型", selected: model.form.kinds.isEmpty, id: "echo_kind_all") {
                        model.update { $0.kinds = [] }
                    }
                    ForEach(MemEcho.sessionKinds + MemEcho.ledgerKinds, id: \.self) { k in
                        MemChip(title: MemEcho.kindChipLabel(k), selected: model.form.kinds.contains(k), id: "echo_kind_\(k)") {
                            model.update { f in
                                if let i = f.kinds.firstIndex(of: k) {
                                    f.kinds.remove(at: i)
                                } else {
                                    f.kinds.append(k)
                                }
                            }
                        }
                    }
                }
                Text("选了类型就只列这些类型的会话帧和账本行。")
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
            }
            .accessibilityElement(children: .contain)
        } label: {
            Text(model.form.kinds.isEmpty ? "按类型筛（可选）" : "按类型筛：已选 \(model.form.kinds.count) 种")
                .font(.subheadline)
                .foregroundStyle(p.textSecondary)
        }
        .accessibilityIdentifier("echo_kinds")
    }

    private func dateRow(title: String, on: Binding<Bool>, date: Binding<Date>, id: String) -> some View {
        HStack {
            Toggle(title, isOn: on)
                .font(.subheadline)
                .fixedSize()
                .accessibilityIdentifier(id + "_on")
            Spacer()
            if on.wrappedValue {
                DatePicker(title, selection: date, displayedComponents: .date)
                    .labelsHidden()
                    .accessibilityIdentifier(id)
            } else {
                Text("不限")
                    .font(.footnote)
                    .foregroundStyle(p.textMuted)
            }
        }
    }

    private var sinceOn: Binding<Bool> {
        Binding(
            get: { model.form.since != nil },
            set: { on in
                model.update { f in
                    let today = Calendar.current.startOfDay(for: Date())
                    f.since = on ? (f.since ?? Calendar.current.date(byAdding: .day, value: -6, to: today)) : nil
                }
            }
        )
    }

    private var untilOn: Binding<Bool> {
        Binding(
            get: { model.form.until != nil },
            set: { on in
                model.update { f in f.until = on ? (f.until ?? Date()) : nil }
            }
        )
    }

    private var sinceDate: Binding<Date> {
        Binding(
            get: { model.form.since ?? Date() },
            set: { d in model.update { $0.since = d } }
        )
    }

    private var untilDate: Binding<Date> {
        Binding(
            get: { model.form.until ?? Date() },
            set: { d in model.update { $0.until = d } }
        )
    }

    // —— 状态：索引规模、检索中、失败卡、开场说明 ——

    private var indexLine: String? {
        guard let units = model.indexUnits else { return nil }
        if units == 0 { return "索引还是空的" }
        var s = "索引 \(units) 条"
        if let t = MemEcho.time(model.indexUpdatedAt) { s += "（更新于 \(t)）" }
        return s
    }

    @ViewBuilder
    private var statusRows: some View {
        if let line = indexLine {
            Text(line)
                .font(.caption)
                .foregroundStyle(p.textSecondary)
                .accessibilityIdentifier("echo_index")
        }
        if let f = model.failure {
            VStack(alignment: .leading, spacing: 6) {
                Text("没查成")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(p.err)
                Text(f)
                    .font(.callout)
                    .foregroundStyle(p.textPrimary)
                    .accessibilityIdentifier("echo_failure_text")
                Text("账本和会话原文都没动，重试不会写任何东西。")
                    .font(.caption)
                    .foregroundStyle(p.textMuted)
                if !(model.ask?.text.isEmpty ?? true) {
                    Button("重试") { model.retry() }
                        .buttonStyle(.borderless)
                        .disabled(model.running)
                        .accessibilityIdentifier("echo_retry")
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("echo_failure")
        } else if model.running {
            HStack(spacing: 8) {
                ProgressView()
                Text("正在查「\(model.ask?.text ?? "")」…")
                    .font(.caption)
                    .foregroundStyle(p.textSecondary)
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("echo_running")
        } else if let r = model.result {
            Text(statsLine(r))
                .font(.caption)
                .foregroundStyle(p.textSecondary)
                .accessibilityIdentifier("echo_stats")
            // 白盒（U-20）：查询里解析出的时间窗；CRAG 裁决（这一版内核恒为 nil，有了才显示）
            if let w = r.temporal, let line = EchoExplainText.temporalWindow(startMs: w.startMs, endMs: w.endMs, phrases: w.phrases) {
                Text(line)
                    .font(.caption)
                    .foregroundStyle(p.accentSecondary)
                    .accessibilityIdentifier("echo_temporal")
            }
            if let v = EchoExplainText.verdictLabel(r.verdict) {
                Text("裁决：" + v + (r.verdictReason.map { "：" + $0 } ?? ""))
                    .font(.caption)
                    .foregroundStyle(r.verdict == "correct" ? p.ok : (r.verdict == "incorrect" ? p.err : p.warn))
                    .accessibilityIdentifier("echo_verdict")
            }
        } else {
            VStack(alignment: .leading, spacing: 4) {
                Text("输入几个关键词，查会话原文、账本和书房。点结果能看门牌指的原文和前后文。")
                    .font(.callout)
                    .foregroundStyle(p.textPrimary)
                Text("「每个词都要中」只要每个词都出现的；「部分命中也算」会把沾边的也找出来，结果更多但更杂。")
                    .font(.caption)
                    .foregroundStyle(p.textMuted)
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("echo_intro")
        }
    }

    private func statsLine(_ r: EchoSearchResult) -> String {
        let n = r.hits.count
        let limit = model.ask?.limit ?? MemEcho.defaultLimit
        var s = "命中 \(n) 条"
        if n >= Int(limit) { s += "（只取了前 \(limit) 条）" }
        if let ms = model.elapsedMs { s += " · 用时 \(ms) 毫秒" }
        return s
    }

    private var canMore: Bool {
        guard let a = model.ask, !model.running else { return false }
        return hits.count >= Int(a.limit) && a.limit < MemEcho.maxLimit
    }

    // —— 空结果：说清楚可能的原因，给能直接点的放宽办法 ——

    private var showEmpty: Bool {
        model.result != nil && hits.isEmpty && !model.running && model.failure == nil && model.ask != nil
    }

    @ViewBuilder
    private var emptyCard: some View {
        if let a = model.ask {
            let canAny = a.form.mode == .allTerms && a.text.filter({ !$0.isWhitespace }).count > 2
            VStack(alignment: .leading, spacing: 6) {
                Text("没找到「\(a.text)」")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(p.textPrimary)
                Text("可以换个说法，或者只留一两个最关键的词（中文至少两个字）。")
                    .font(.callout)
                    .foregroundStyle(p.textSecondary)
                if model.indexUnits == 0 {
                    Text("索引里还没有内容：刚装好或刚还原时，要等引擎把会话和账本收进索引。最新的几句对话不进索引也能查到。")
                        .font(.caption)
                        .foregroundStyle(p.textMuted)
                }
                MemFlowLayout {
                    if canAny {
                        MemChip(title: "改成部分命中", selected: false, id: "echo_try_any") {
                            model.update { $0.mode = .anyTerm }
                        }
                    }
                    if a.form.range != .any {
                        MemChip(title: "不限时间", selected: false, id: "echo_widen_range") {
                            model.update { $0.range = .any }
                        }
                    }
                    if !a.form.surfaces.isEmpty {
                        MemChip(title: "三个面都查", selected: false, id: "echo_all_surfaces") {
                            model.update { $0.surfaces = [] }
                        }
                    }
                    if !a.form.kinds.isEmpty {
                        MemChip(title: "不限类型", selected: false, id: "echo_all_kinds") {
                            model.update { $0.kinds = [] }
                        }
                    }
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("echo_empty")
        }
    }

    // —— 一条命中 ——

    /// 结果的标题：会话标题（本机改过名的用改的）、账本第几行、书房文件。
    private func hitTitle(_ h: EchoSearchHit) -> String {
        switch h.surface {
        case .sessions:
            if let sid = h.sessionId {
                if let local = titles.titles[sid] { return local }
                if let t = h.sessionTitle?.trimmingCharacters(in: .whitespaces), !t.isEmpty { return t }
                return "会话 \(String(sid.suffix(10)))"
            }
            return "会话"
        case .ledger:
            if let row = h.row { return "\(ledgerName) 第 \(row) 行" }
            return ledgerName
        case .docs:
            if let doc = MemEcho.docOfPtr(h.ptr) {
                return MemEcho.docDisplayPath(doc.path) + (doc.line.map { " 第 \($0) 行" } ?? "")
            }
            return h.ptr
        }
    }

    /// 第几帧、类型、时间。
    private func hitMeta(_ h: EchoSearchHit) -> String {
        var parts: [String] = []
        if h.surface == .sessions, let seq = h.seq { parts.append("第 \(seq) 帧") }
        if h.surface != .docs && !h.kind.isEmpty { parts.append(MemEcho.kindLabel(h.surface, h.kind)) }
        if let t = MemEcho.time(h.t) { parts.append(t) }
        return parts.joined(separator: " · ")
    }

    private func hitRow(_ i: Int, _ h: EchoSearchHit) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            hitButton(i, h)
            // 白盒归因抽屉（U-20）：为什么命中、各项分数怎么加出来的
            if let e = h.explain {
                Button(whyOpen.contains(i) ? "收起归因" : "为什么命中") {
                    if whyOpen.contains(i) { whyOpen.remove(i) } else { whyOpen.insert(i) }
                }
                .font(.caption)
                .buttonStyle(.borderless)
                .accessibilityIdentifier("echo_why_\(i)")
                // 别再用这条（FFI 21 §1.21 A 手动隔离）：只对会话帧和账本，书房文件不行；先确认
                if h.surface != .docs {
                    Button("别再用这条") {
                        quarantineTarget = h
                        showQuarantine = true
                    }
                    .font(.caption)
                    .buttonStyle(.borderless)
                    .foregroundColor(p.textMuted)
                    .accessibilityIdentifier("echo_quarantine_\(i)")
                }
                if whyOpen.contains(i) {
                    explainDrawer(i, e, score: h.score, color: MemEcho.surfaceColor(h.surface, p))
                }
            }
        }
    }

    /// 白盒归因抽屉：名次和匹配方式、命中的词和没中的个数、分数算式、时间加分的原因、检索路数。
    private func explainDrawer(_ i: Int, _ e: EchoWhy, score: Double, color: Color) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("第 \(e.rank) 名 · " + EchoExplainText.matchLine(kind: e.matchKind, matched: Int64(e.matchedTerms), total: Int64(e.totalTerms)))
                .font(.caption)
                .foregroundStyle(p.textPrimary)
            if !e.matchedTermList.isEmpty {
                HStack(spacing: 4) {
                    ForEach(Array(e.matchedTermList.enumerated()), id: \.offset) { _, term in
                        MemBadge(text: term, color: p.ok)
                    }
                    let miss = EchoExplainText.missed(matched: Int64(e.matchedTerms), total: Int64(e.totalTerms))
                    if miss > 0 { MemBadge(text: "没中 \(miss) 个", color: p.textMuted) }
                }
            }
            Text(EchoExplainText.formula(lexical: e.lexicalScore, temporal: e.temporalBoost, total: score))
                .font(.caption.monospaced())
                .accessibilityIdentifier("echo_formula_\(i)")
            if let r = EchoExplainText.temporalReason(e.temporalReason) {
                Text("时间：" + r).font(.caption)
            }
            Text("检索路数：" + EchoExplainText.channels(e.channels) + "（手机只有词面一路，没有向量和精排）")
                .font(.caption2)
                .foregroundStyle(p.textMuted)
        }
        .foregroundStyle(p.textSecondary)
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 8).fill(color.opacity(p.isLight ? 0.06 : 0.10)))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("echo_explain_\(i)")
    }

    private func hitButton(_ i: Int, _ h: EchoSearchHit) -> some View {
        let color = MemEcho.surfaceColor(h.surface, p)
        let meta = hitMeta(h)
        return Button {
            queryFocused = false
            opened = MemEchoTarget(ptr: h.ptr)
        } label: {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    MemBadge(text: MemEcho.surfaceLabel(h.surface), color: color)
                    Text(hitTitle(h))
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(p.textPrimary)
                        .lineLimit(1)
                    Spacer(minLength: 4)
                    Text("分值 " + String(format: "%.2f", h.score))
                        .font(.caption2)
                        .foregroundStyle(p.textMuted)
                }
                if !meta.isEmpty {
                    Text(meta)
                        .font(.caption2)
                        .foregroundStyle(p.textMuted)
                }
                // 有归因时按内核切的词高亮（§1.19 B：不要自己再切一遍）
                Text(MemEcho.highlight(h.snippet, query: h.explain.map { $0.matchedTermList.joined(separator: " ") }.flatMap { $0.isEmpty ? nil : $0 } ?? (model.ask?.text ?? ""), color: color, isLight: p.isLight))
                    .font(.callout)
                    .foregroundStyle(p.textPrimary)
                    .lineLimit(6)
                    .multilineTextAlignment(.leading)
                if h.archived || h.origin != nil || EchoExplainText.contentClassLabel(h.contentClass) != nil {
                    HStack(spacing: 6) {
                        if h.archived { MemBadge(text: "已归档", color: p.textSecondary) }
                        // 记忆同步进来的条目：引擎已经写成「来自 <电脑名>」
                        if let o = h.origin { MemBadge(text: o, color: p.info) }
                        // 内容面（FFI 20）：开了「也查这些」才会出现
                        if let c = EchoExplainText.contentClassLabel(h.contentClass) { MemBadge(text: c, color: p.info) }
                    }
                }
            }
            .padding(.vertical, 4)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("echo_hit_\(i)")
    }
}
