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

/// 账本页的状态：统计、筛选、列表（新的在上，往前一段一段翻）、写一条的草稿。
/// 账本只追加、不能改；写一条（G08）从界面写的算本人操作，promise 的人签由引擎置位；闸门都在引擎里。
/// 统计和筛选（F10 / F14，§1.17 F）照安卓 ui/ledger/LedgerVm.kt。
@MainActor
final class LedgerModel: ObservableObject {
    /// 第一段往前翻多少行：不筛选时正好是原来的「最近 100 行」。
    private static let firstWindow: UInt64 = 100
    /// 一段最多翻多少行（ledgerPage 的 limit 上限是 500）。
    private static let maxWindow: UInt64 = 500
    /// 一页凑够这么多条就停。
    private static let pageRows = 100
    /// 一次最多往前翻这么多行：关键字很偏的时候不至于一口气把整本翻完，剩下的点「再往前翻」接着翻。
    private static let maxScanRows: UInt64 = 20_000

    let engine: EngineApi
    /// 已列出的行，新的在上。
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
    /// 账本统计（ledgerStats）；nil = 还没读到。
    @Published private(set) var stats: LedgerSummary? = nil
    /// 按类型筛（nil = 全部）。
    @Published private(set) var filterType: String? = nil
    /// 生效中的关键字（去抖之后的；空 = 不检索）。
    @Published private(set) var keyword = ""
    /// 往前还有多少行没翻（还没翻过的最大行号）；0 表示已经翻到第 1 行。
    @Published private(set) var remaining: UInt64 = 0
    /// 读过一次列表了（列表上方那句话用：没读过时写「读取中…」）。
    @Published private(set) var loaded = false

    // 写一条的草稿、检索框里正在打的字：放在这里，切到「检索」页签再回来还在
    @Published var draftType = "fact"
    @Published var draftText = ""
    @Published var draftRef = ""
    @Published var draftFeel = ""
    /// 写入者会话 id；空 = 还没选，用最近活动的会话。
    @Published var draftActor = ""
    @Published var query = ""

    /// 下一次往前翻从这一行（含）往前翻。
    private var cursor: UInt64 = 0
    /// 每次重读列表加一：筛选连着改几次、重读和「再往前翻」交错时，只认最新的那次。
    private var listSeq = 0
    /// 看到过的引擎代数。
    private var seenGeneration: Int

    init(engine: EngineApi) {
        self.engine = engine
        seenGeneration = EngineBus.shared.generation
    }

    /// 筛选生效中（类型或关键字）。
    var filtering: Bool { filterType != nil || !keyword.isEmpty }

    /// 进账本页、下拉刷新、写入成功、引擎重启后调：写入者候选、统计和列表一起重取。
    func refresh() async {
        seenGeneration = EngineBus.shared.generation
        await reloadSessions()
        await reloadList()
    }

    /// 引擎代数变了（重启过）就整页重取。
    func syncGeneration(_ g: Int) async {
        guard g != seenGeneration else { return }
        await refresh()
    }

    func reloadSessions() async {
        if let list = try? await engine.listSessions() {
            sessions = list.sorted { $0.updatedAt > $1.updatedAt }
        }
    }

    /// 按类型筛选；再点一次同一类（传 nil）就是取消。
    func setType(_ type: String?) async {
        guard filterType != type else { return }
        filterType = type
        await reloadList()
    }

    /// 关键字检索（界面上已经去抖过）。前后空白不算。
    func setKeyword(_ raw: String) async {
        let k = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard keyword != k else { return }
        keyword = k
        await reloadList()
    }

    /// 统计和列表一起重取：列表从最新一行往前翻第一页。
    func reloadList() async {
        listSeq += 1
        let seq = listSeq
        let type = filterType
        let word: String? = keyword.isEmpty ? nil : keyword
        loading = true
        let st = await engine.ledgerStats()
        guard seq == listSeq else { return }
        stats = st
        total = st.total
        do {
            // 账本名和整本的行数：取最后一行之后的空页（不带回正文）
            let head = try await engine.ledgerPage(afterRow: st.total, limit: 1, entryType: nil, keyword: nil)
            guard seq == listSeq else { return }
            name = head.name
            total = max(head.total, st.total)
            let (found, next) = try await scan(from: total, type: type, keyword: word)
            guard seq == listSeq else { return }
            rows = found
            cursor = next
            remaining = next
        } catch {
            guard seq == listSeq else { return }
            // 筛选条件可能已经换了：旧条件下列出的行不留，免得和新条件的下一页拼在一起
            rows = []
            cursor = 0
            remaining = 0
            self.error = describeError(error)
        }
        loaded = true
        loading = false
    }

    /// 接着往前翻一页。
    func loadOlder() async {
        guard cursor > 0, !loading else { return }
        let seq = listSeq
        let type = filterType
        let word: String? = keyword.isEmpty ? nil : keyword
        loading = true
        do {
            let (older, next) = try await scan(from: cursor, type: type, keyword: word)
            guard seq == listSeq else { return }
            rows += older
            cursor = next
            remaining = next
        } catch {
            guard seq == listSeq else { return }
            self.error = describeError(error)
        }
        loading = false
    }

    /// 从 start 这一行（含）往前一段一段地翻，凑够一页、翻到第 1 行、或者这一次翻的行数到了上限就停。
    /// 返回翻到的行（新的在前）和翻完之后的游标。
    ///
    /// 每段 (from, upto] 用 afterRow = from 往后取：afterRow 是账本行号，limit 按匹配的行算，
    /// 所以 limit 取这段的行数就能把这段里匹配的全部取回；万一没取完（hasMore 且最后一行还没到 upto），
    /// 就把 afterRow 挪到最后一行接着取。超过 upto 的（上一段已经列过）丢掉。
    /// 没有匹配的段会越翻越大，最大 500 行一段。不筛选时第一段就是最近 100 行。
    private func scan(from start: UInt64, type: String?, keyword: String?) async throws -> ([LedgerRow], UInt64) {
        var out: [LedgerRow] = []
        var upto = start
        var window = Self.firstWindow
        var scanned: UInt64 = 0
        while upto > 0 && out.count < Self.pageRows && scanned < Self.maxScanRows {
            let from = upto > window ? upto - window : 0
            var after = from
            var chunk: [LedgerRow] = []
            while after < upto {
                let page = try await engine.ledgerPage(afterRow: after, limit: UInt32(upto - after), entryType: type, keyword: keyword)
                chunk += page.rows.filter { $0.rowId > from && $0.rowId <= upto }
                guard page.hasMore, let last = page.rows.last, last.rowId < upto, last.rowId > after else { break }
                after = last.rowId
            }
            out += chunk.sorted { $0.rowId > $1.rowId }
            scanned += upto - from
            upto = from
            window = min(window * 2, Self.maxWindow)
        }
        return (out, upto)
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
            // 写了主导会换掉「当前主导」，统计和列表一起重取
            await refresh()
            return true
        } catch {
            self.error = describeError(error)
            return false
        }
    }
}

/// 记忆页的两个页签：账本、检索（同安卓 MemoryScreen 的页签；体检、体征在设置里）。
enum MemoryTab: Hashable {
    /// blindspots：我不确定的事（K-14 盲区，FFI 20 §1.20 B）。
    /// hygiene：整理记忆（K-15 可逆自净，FFI 21 §1.21 A）。
    case ledger, echo, blindspots, hygiene
}

/// 底栏「记忆」：账本（统计、筛选、写一条、列表）和检索（会话、账本、书房）。
@MainActor
struct MemoryScreen: View {
    @EnvironmentObject private var app: AppModel

    var body: some View {
        MemoryContent(engine: app.engine)
    }
}

@MainActor
struct MemoryContent: View {
    @EnvironmentObject private var app: AppModel
    @StateObject private var ledger: LedgerModel
    @StateObject private var echo: EchoSearchModel
    @State private var tab: MemoryTab = .ledger

    init(engine: EngineApi) {
        _ledger = StateObject(wrappedValue: LedgerModel(engine: engine))
        _echo = StateObject(wrappedValue: EchoSearchModel(engine: engine))
    }

    /// 抽屉里「到对话里看」：切到对话页，打开这个会话并跳到门牌指的那一帧（对话页建的 ChatSessionJump）。
    private func openSession(_ sessionId: String, _ seq: UInt64?) {
        ChatSessionJump.shared.open(sessionId: sessionId, seq: seq, app: app)
    }

    var body: some View {
        NavigationStack {
            Group {
                switch tab {
                case .ledger:
                    LedgerContent(model: ledger, onOpenSession: openSession)
                case .echo:
                    EchoSearchPanel(model: echo, ledgerName: ledger.name, onOpenSession: openSession)
                case .blindspots:
                    BlindspotsView(engine: app.engine, ledgerName: ledger.name)
                case .hygiene:
                    HygieneView(engine: app.engine)
                }
            }
            .navigationTitle(ledger.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .principal) {
                    Picker("记忆", selection: $tab) {
                        Text(ledger.name).tag(MemoryTab.ledger)
                        Text("检索").tag(MemoryTab.echo)
                        Text("盲区").tag(MemoryTab.blindspots)
                        Text("整理").tag(MemoryTab.hygiene)
                    }
                    .pickerStyle(.segmented)
                    .frame(maxWidth: 340)
                    .accessibilityIdentifier("memory_tabs")
                }
            }
        }
    }
}

@MainActor
struct LedgerContent: View {
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var model: LedgerModel
    @ObservedObject private var bus = EngineBus.shared
    @ObservedObject private var titles = SessionTitles.shared
    @Environment(\.palette) private var p
    @State private var opened: MemEchoTarget? = nil
    private let onOpenSession: ((_ sessionId: String, _ seq: UInt64?) -> Void)?

    /// 写成功后滚到的位置：提示和新写的那一行。
    private static let noticeAnchor = "ledger_notice_anchor"

    init(model: LedgerModel, onOpenSession: ((_ sessionId: String, _ seq: UInt64?) -> Void)? = nil) {
        _model = ObservedObject(wrappedValue: model)
        self.onOpenSession = onOpenSession
    }

    /// 整体只读、账本只读都写不了账本。
    private var readOnly: ReadOnlyInfo? { bus.readOnly }

    private var canAppend: Bool {
        readOnly == nil && !model.writing && !model.draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func hint(_ code: String) -> String {
        ledgerEntryKinds.first(where: { $0.code == code })?.hint ?? ""
    }

    /// 选中的会话被删了、或者还没选：落回最近活动的那个。
    private func syncActor() {
        if model.draftActor.isEmpty || !model.sessions.contains(where: { $0.id == model.draftActor }) {
            model.draftActor = model.sessions.first?.id ?? ""
        }
    }

    /// 抽屉里「到对话里看」：先收起抽屉，再交给宿主跳转。
    private var jump: ((_ sessionId: String, _ seq: UInt64?) -> Void)? {
        guard let f = onOpenSession else { return nil }
        return { sid, seq in
            opened = nil
            f(sid, seq)
        }
    }

    private func openRef(_ ptr: String) {
        opened = MemEchoTarget(ptr: ptr)
    }

    private func submit(_ proxy: ScrollViewProxy) {
        let trimmedFeel = model.draftFeel.trimmingCharacters(in: .whitespacesAndNewlines)
        let note = LedgerNote(
            entryType: model.draftType,
            text: model.draftText,
            ledgerRef: ledgerRefFromInput(model.draftRef),
            feel: trimmedFeel.isEmpty ? nil : trimmedFeel,
            actor: model.draftActor
        )
        Task {
            if await model.append(note) {
                // 写成功才清空；被闸门拦下时原文留着，改了再交
                model.draftText = ""
                model.draftRef = ""
                model.draftFeel = ""
                syncActor()
                // 滚到「已写入第 N 行」和新写的那一行（中间隔着概况和筛选，不滚可能看不到）
                DispatchQueue.main.async {
                    withAnimation { proxy.scrollTo(Self.noticeAnchor, anchor: .top) }
                }
            }
        }
    }

    @ViewBuilder
    private func form(_ proxy: ScrollViewProxy) -> some View {
        if let ro = readOnly {
            Text((ro.scope == .whole ? "整体只读" : "账本只读") + "：现在不能写账本（\(ro.reason)）")
                .font(.footnote)
                .foregroundStyle(ro.scope == .whole ? p.err : p.warn)
                .accessibilityIdentifier("ledger_readonly")
        }
        Group {
            Picker("类型", selection: $model.draftType) {
                ForEach(ledgerEntryKinds) { k in
                    Text("\(ledgerTypeLabel(k.code))（\(k.code)）").tag(k.code)
                }
            }
            .pickerStyle(.menu)
            .accessibilityIdentifier("ledger_type")
            Text(hint(model.draftType))
                .font(.caption)
                .foregroundStyle(p.textMuted)
            if model.draftType == "promise" {
                Text("承诺：从这里写算你本人签字。它必须由当前主导（lead）的会话写，否则闸门会拦下。")
                    .font(.caption)
                    .foregroundStyle(p.warn)
                    .accessibilityIdentifier("ledger_promise_hint")
            }
            if model.draftType == "lead" {
                Text("主导要写明「第 N 代」，并引用一行（下面填行号，如 1）。")
                    .font(.caption)
                    .foregroundStyle(p.warn)
            }
            TextField("正文", text: $model.draftText, axis: .vertical)
                .lineLimit(1...6)
                .accessibilityIdentifier("ledger_text")
            TextField("引用（可选）：填行号，如 1；也可以填别的门牌", text: $model.draftRef)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .accessibilityIdentifier("ledger_ref")
            TextField("感受（可空）：这件事有感觉就写，没有就空着", text: $model.draftFeel, axis: .vertical)
                .lineLimit(1...3)
                .accessibilityIdentifier("ledger_feel")
            if model.sessions.isEmpty {
                Text("还没有会话：先去对话页开一个（写入者要记是哪个会话）")
                    .font(.caption)
                    .foregroundStyle(p.textMuted)
            } else {
                Picker("写入者", selection: $model.draftActor) {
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
            Button(model.writing ? "正在写…" : "追加") { submit(proxy) }
                .disabled(!canAppend)
                .accessibilityIdentifier("ledger_append")
        }
        .disabled(readOnly != nil)
        if model.error != nil {
            ErrorLine(text: model.error) { model.error = nil }
        }
    }

    /// 列表上方一句话：在翻、没找到、按什么条件列出了几条、往前还剩多少。不筛选、有行时不占地方。
    private var listHead: String? {
        var conds: [String] = []
        if let t = model.filterType { conds.append("「\(ledgerTypeLabel(t))」") }
        if !model.keyword.isEmpty { conds.append("含「\(model.keyword)」") }
        let cond = conds.joined(separator: "、")
        if !model.loaded || (model.loading && model.rows.isEmpty) { return "读取中…" }
        if model.rows.isEmpty && model.filtering {
            return model.remaining > 0 ? "筛选 \(cond)：往前翻了一段还没找到，可以接着往前翻" : "筛选 \(cond)：没找到"
        }
        if model.rows.isEmpty { return "账本还是空的" }
        if model.filtering {
            return "筛选 \(cond)：列出 \(model.rows.count) 条" + (model.remaining > 0 ? "（往前还有 \(model.remaining) 行没翻）" : "（已经翻到第 1 行）")
        }
        return nil
    }

    var body: some View {
        ScrollViewReader { proxy in
            List {
                Section {
                    form(proxy)
                } header: {
                    Text("写一条")
                }
                Section {
                    LedgerStatsCard(stats: model.stats, ledgerName: model.name, onOpenRef: openRef)
                    LedgerTypeFilter(stats: model.stats, selected: model.filterType) { t in
                        Task { await model.setType(t) }
                    }
                    if model.filterType == "promise" || model.filterType == "shelved" {
                        Text("内核只给未结的数量，分不出是哪几条没结：这里列的是这一类的全部条目。")
                            .font(.caption2)
                            .foregroundStyle(p.textMuted)
                            .accessibilityIdentifier("ledger_filter_note")
                    }
                    LedgerSearchField(query: $model.query)
                } header: {
                    Text("账本概况")
                }
                Section {
                    if let n = model.notice {
                        Text(n)
                            .font(.caption)
                            .foregroundStyle(p.ok)
                            .accessibilityIdentifier("ledger_notice")
                            .listRowBackground(Color.clear)
                            .id(Self.noticeAnchor)
                    }
                    if let head = listHead {
                        Text(head)
                            .font(.caption)
                            .foregroundStyle(p.textMuted)
                            .listRowBackground(Color.clear)
                            .accessibilityIdentifier("ledger_list_head")
                    }
                    ForEach(model.rows) { r in
                        LedgerRowView(
                            row: r,
                            ledgerName: model.name,
                            isCurrentLead: model.stats?.currentLeadRow == r.rowId,
                            onOpenRef: openRef
                        )
                        .listRowBackground(Color.clear)
                    }
                    if model.remaining > 0 {
                        Button("再往前翻（还有 \(model.remaining) 行没翻）") {
                            Task { await model.loadOlder() }
                        }
                        .disabled(model.loading)
                        .accessibilityIdentifier("ledger_more")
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
            .refreshable { await model.refresh() }
            .accessibilityIdentifier("ledger_list")
        }
        .task {
            await model.refresh()
            syncActor()
        }
        // 去抖：停手 400 毫秒才查；清空时马上回到不检索
        .task(id: model.query) {
            if !model.query.trimmingCharacters(in: .whitespaces).isEmpty {
                try? await Task.sleep(nanoseconds: 400_000_000)
                if Task.isCancelled { return }
            }
            await model.setKeyword(model.query)
        }
        .onChange(of: model.sessions) { _ in syncActor() }
        // 引擎重启（方舟导回导出包之后）：账本、会话都换了，整页重取
        .onChange(of: bus.generation) { g in
            opened = nil
            Task { await model.syncGeneration(g) }
        }
        .sheet(item: $opened) { target in
            EchoOpenSheet(pointer: target.ptr, onOpenSession: jump)
                .environmentObject(app)
                .soulThemed()
        }
    }
}
