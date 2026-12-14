import SwiftUI

// 设置 → 模型价格（E40，§1.17 D；同安卓 ui/usage/PricingScreen.kt）。
// - 列出内置和用户自己填的价目，用户的在前、优先；内置表目前是空的（同电脑端 pricing.mjs），不编造价格。
// - 「从用过的模型添加」：按模型汇总全部用量，花费算不出来的就是没有价目的；供应商取 key 里第一个 / 前面那段，
//   取不到再看最近 500 条请求明细里同名模型走的哪个供应商。
// - 自己填的可以改、删、加；保存时整表 setPricing。Invalid 的 prices[i].字段 落到第 i 条的那一格上。

/// 价目能选的币种（§1.17 D：只有 CNY / USD）。
struct PricingCurrency: Identifiable {
    let code: String
    let name: String
    var id: String { code }

    static let all = [PricingCurrency(code: "CNY", name: "人民币"), PricingCurrency(code: "USD", name: "美元")]
}

/// 一条自定义价目的编辑稿。单价先按字符串存，保存时才读成数，免得输到一半被改写。
struct PricingDraft: Identifiable, Equatable {
    /// 只在界面里用的编号，删改时认行。
    let id: Int
    var provider: String
    var model: String
    var currency: String
    var input: String
    var output: String
    var cachedInput: String
    var cacheWrite: String
}

/// 用过、但还没有价目的模型。provider 认不出时为空，要用户自己填。
struct PricingSeenModel: Identifiable, Equatable {
    var provider: String
    var model: String
    var requests: UInt64
    var id: String { provider + "/" + model }
}

/// 保存没通过：draftId 是哪一条（认不出为 nil），field 是引擎点名的字段（不带 prices[i]. 前缀）。
struct PricingFieldError: Error, Equatable {
    var draftId: Int?
    var index: Int?
    var field: String
    var detail: String
}

enum PricingKit {
    /// 字段名统一成小写、去掉下划线：引擎用 camelCase 还是 snake_case 都认得。
    static func normField(_ f: String) -> String {
        let last = f.split(separator: ".").last.map(String.init) ?? f
        return String(last.lowercased().filter { $0.isLetter || $0.isNumber })
    }

    /// 拆 prices[<下标>].<字段>；不是这个样子返回 nil。
    static func parseField(_ f: String) -> (index: Int, name: String)? {
        let prefix = "prices["
        guard f.hasPrefix(prefix), let close = f.firstIndex(of: "]") else { return nil }
        let start = f.index(f.startIndex, offsetBy: prefix.count)
        guard start <= close, let i = Int(f[start..<close]) else { return nil }
        var rest = f[f.index(after: close)...]
        if rest.hasPrefix(".") { rest = rest.dropFirst() }
        return (i, String(rest))
    }

    /// 字段给人看的叫法。
    static func fieldLabel(_ name: String) -> String {
        switch normField(name) {
        case "provider": return "供应商"
        case "model": return "模型"
        case "currency": return "币种"
        case "inputperm": return "输入单价"
        case "outputperm": return "输出单价"
        case "cachedinputperm": return "缓存命中单价"
        case "cachewriteperm": return "缓存写入单价"
        default: return name
        }
    }
}

@MainActor
final class PricingModel: ObservableObject {
    let engine: EngineApi
    /// 内置价目，只读。
    @Published private(set) var presets: [PriceEntry] = []
    /// 用户自己填的，保存时整表交给 setPricing。
    @Published private(set) var drafts: [PricingDraft] = []
    @Published private(set) var dirty = false
    @Published private(set) var loaded = false
    @Published private(set) var fieldError: PricingFieldError? = nil
    /// 用过、还没价目的模型；nil = 还没查。
    @Published private(set) var seen: [PricingSeenModel]? = nil
    @Published private(set) var seenLoading = false
    /// 本机配过的供应商 id，填价目时给个下拉。
    @Published private(set) var providers: [String] = []
    @Published private(set) var busy = false
    @Published var error: String? = nil
    @Published var notice: String? = nil

    private var nextId = 1
    private var seenGeneration: Int

    init(engine: EngineApi) {
        self.engine = engine
        seenGeneration = EngineBus.shared.generation
    }

    private func toDraft(_ p: PriceEntry) -> PricingDraft {
        defer { nextId += 1 }
        return PricingDraft(
            id: nextId,
            provider: p.provider,
            model: p.model,
            currency: p.currency,
            input: UsageFmt.price(p.inputPerM),
            output: UsageFmt.price(p.outputPerM),
            cachedInput: p.cachedInputPerM.map(UsageFmt.price) ?? "",
            cacheWrite: p.cacheWritePerM.map(UsageFmt.price) ?? ""
        )
    }

    /// 读价目表。会丢掉没保存的改动，所以只在进页面还没读过、引擎重启、用户点「放弃改动」时调。
    func load() async {
        seenGeneration = EngineBus.shared.generation
        let all = await engine.pricing()
        presets = all.filter { $0.source == .preset }
        drafts = all.filter { $0.source == .user }.map { self.toDraft($0) }
        // 供应商列表只是填表时的下拉，读不到不影响价目，不报错
        if let list = try? await engine.providers() {
            providers = list.map(\.id)
        }
        dirty = false
        fieldError = nil
        loaded = true
    }

    /// 进页面：读过就不再读（免得冲掉没保存的改动）；引擎重启过就重读。
    func enter() async {
        if !loaded || EngineBus.shared.generation != seenGeneration {
            await load()
        }
    }

    func edit(_ id: Int, _ change: (inout PricingDraft) -> Void) {
        guard let i = drafts.firstIndex(where: { $0.id == id }) else { return }
        change(&drafts[i])
        dirty = true
        notice = nil
        if fieldError?.draftId == id { fieldError = nil }
    }

    func add(provider: String = "", model: String = "", currency: String = "CNY") {
        drafts.append(PricingDraft(id: nextId, provider: provider, model: model, currency: currency, input: "", output: "", cachedInput: "", cacheWrite: ""))
        nextId += 1
        dirty = true
        notice = nil
    }

    /// 内置的删不掉，只能复制一条到自定义里改（同一个供应商和模型，自定义的优先）。
    func override(_ p: PriceEntry) {
        drafts.append(toDraft(p))
        dirty = true
        notice = nil
    }

    func remove(_ id: Int) {
        drafts.removeAll { $0.id == id }
        dirty = true
        notice = nil
        if fieldError?.draftId == id { fieldError = nil }
    }

    /// 「从用过的模型添加」：按模型汇总全部用量，有请求、花费算不出来（cost 为 nil）的就是没有价目的。
    func findSeen() async {
        seenLoading = true
        defer { seenLoading = false }
        do {
            let o = try await engine.usageOverview(UsageWindow(since: nil, until: nil, groupBy: .model))
            let events = try await engine.requestEvents(RequestFilter(limit: 500, sessionId: nil, failedOnly: false, before: nil))
            var providerOf: [String: String] = [:]
            for ev in events where !ev.provider.isEmpty {
                let k = ev.model.lowercased()
                if providerOf[k] == nil { providerOf[k] = ev.provider }
            }
            seen = o.rows
                .filter { $0.totals.cost == nil && $0.totals.requests > 0 }
                .map { Self.seenOf($0, providerOf: providerOf) }
        } catch {
            self.error = describeError(error)
        }
    }

    /// key 是「<供应商 id>/<模型>」，按第一个 / 拆（供应商 id 里没有 /，模型名里可能有）；label 是模型名。
    private static func seenOf(_ r: UsageLine, providerOf: [String: String]) -> PricingSeenModel {
        var provider = ""
        var model = r.label.isEmpty ? r.key : r.label
        if let slash = r.key.firstIndex(of: "/") {
            provider = String(r.key[..<slash])
            let rest = String(r.key[r.key.index(after: slash)...])
            if !rest.isEmpty { model = rest }
        }
        if provider.isEmpty { provider = providerOf[model.lowercased()] ?? "" }
        return PricingSeenModel(provider: provider, model: model, requests: r.totals.requests)
    }

    /// 编辑稿读成价目。数读不出来、供应商或模型空着的先在本地拦下，指到那一格。
    private static func toPrice(_ d: PricingDraft, index: Int) throws -> PriceEntry {
        func fail(_ field: String, _ detail: String) -> PricingFieldError {
            PricingFieldError(draftId: d.id, index: index, field: field, detail: detail)
        }
        func num(_ raw: String, _ field: String, required: Bool) throws -> Double? {
            let s = raw.trimmingCharacters(in: .whitespaces)
            if s.isEmpty {
                if required { throw fail(field, "要填一个数（每百万 token 多少钱）") }
                return nil
            }
            guard let v = UsageFmt.parsePrice(s) else { throw fail(field, "「\(s)」不是数") }
            return v
        }
        let provider = d.provider.trimmingCharacters(in: .whitespaces)
        let model = d.model.trimmingCharacters(in: .whitespaces)
        if provider.isEmpty { throw fail("provider", "供应商不能空着") }
        if model.isEmpty { throw fail("model", "模型不能空着") }
        let input = try num(d.input, "inputPerM", required: true) ?? 0
        let output = try num(d.output, "outputPerM", required: true) ?? 0
        let cached = try num(d.cachedInput, "cachedInputPerM", required: false)
        let write = try num(d.cacheWrite, "cacheWritePerM", required: false)
        return PriceEntry(
            provider: provider,
            model: model,
            currency: d.currency,
            inputPerM: input,
            outputPerM: output,
            cachedInputPerM: cached,
            cacheWritePerM: write,
            // setPricing 时引擎忽略这一项
            source: .user
        )
    }

    /// 整表替换用户自定义的价目。对不对由引擎判，没过就标出 Invalid.field 指的那一条那一格。
    func save() async {
        notice = nil
        error = nil
        let snapshot = drafts
        var prices: [PriceEntry] = []
        do {
            for (i, d) in snapshot.enumerated() {
                prices.append(try Self.toPrice(d, index: i))
            }
        } catch {
            fieldError = error as? PricingFieldError
            if fieldError == nil { self.error = describeError(error) }
            return
        }
        fieldError = nil
        busy = true
        defer { busy = false }
        do {
            try await engine.setPricing(prices)
            await load()
            notice = "价目已保存，花费按新价目重算"
        } catch let e as EngineError where e.field != nil {
            let f = e.field ?? ""
            if let parsed = PricingKit.parseField(f) {
                let id = parsed.index < snapshot.count ? snapshot[parsed.index].id : nil
                fieldError = PricingFieldError(draftId: id, index: parsed.index, field: parsed.name, detail: e.message)
            } else if f == "prices" {
                self.error = "价目条数超了：\(e.message)"
            } else {
                self.error = "没能保存（\(f)）：\(e.message)"
            }
        } catch {
            self.error = describeError(error)
        }
    }
}

/// 设置 → 模型价格。设置页的入口直接 `PricingScreen()`；环境里要有 AppModel。
@MainActor
struct PricingScreen: View {
    @EnvironmentObject private var app: AppModel

    init() {}

    var body: some View {
        PricingContent(engine: app.engine)
    }
}

@MainActor
private struct PricingContent: View {
    @StateObject private var model: PricingModel
    @ObservedObject private var bus = EngineBus.shared
    @Environment(\.palette) private var p
    @State private var presetsOpen = false

    init(engine: EngineApi) {
        _model = StateObject(wrappedValue: PricingModel(engine: engine))
    }

    var body: some View {
        List {
            Section { intro }
            Section {
                seenSection
            } header: {
                Text("从用过的模型添加")
            }
            Section {
                draftsSection
            } header: {
                Text("你自己填的（\(model.drafts.count) 条）")
                    .accessibilityIdentifier("pricing_user_title")
            }
            Section {
                presetsSection
            } header: {
                Text("内置价目（\(model.presets.count) 条）")
            }
        }
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .scrollDismissesKeyboard(.interactively)
        .background(p.surface0)
        .navigationTitle("模型价格")
        .navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("pricing_page")
        // 提示、错误、没保存的提醒放在列表外面的顶条上：滚到哪、键盘开没开都看得见
        .safeAreaInset(edge: .top, spacing: 0) { statusStrip }
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                Button("保存") { Task { await model.save() } }
                    .disabled(!model.dirty || model.busy)
                    .accessibilityIdentifier("pricing_save")
            }
        }
        .task { await model.enter() }
        // 引擎重启：价目表跟着数据根走，重读（没保存的改动本来也写不进旧引擎了）
        .onChange(of: bus.generation) { _ in
            Task { await model.load() }
        }
    }

    // —— 顶条 ——

    private var fieldErrorLine: String? {
        guard let fe = model.fieldError else { return nil }
        var which: String? = nil
        if let i = fe.index, i < model.drafts.count {
            let d = model.drafts[i]
            which = "第 \(i + 1) 条（\(d.provider.isEmpty ? "没填供应商" : d.provider) / \(d.model.isEmpty ? "没填模型" : d.model)）"
        }
        return (which.map { "\($0)的\(PricingKit.fieldLabel(fe.field))没通过：" } ?? "没能保存：") + fe.detail
    }

    @ViewBuilder
    private var statusStrip: some View {
        let showDirty = model.dirty && model.fieldError == nil && model.error == nil
        if model.notice != nil || model.error != nil || model.fieldError != nil || showDirty {
            VStack(alignment: .leading, spacing: 4) {
                if let n = model.notice {
                    Text(n)
                        .font(.caption)
                        .foregroundStyle(p.ok)
                        .accessibilityIdentifier("pricing_notice")
                }
                if let line = fieldErrorLine {
                    Text(line)
                        .font(.caption)
                        .foregroundStyle(p.err)
                        .accessibilityIdentifier("pricing_invalid")
                }
                if model.error != nil {
                    ErrorLine(text: model.error) { model.error = nil }
                }
                if showDirty {
                    Text("改了还没保存（右上角「保存」）。保存是整表替换：这里删掉的，保存后就没了。")
                        .font(.caption)
                        .foregroundStyle(p.warn)
                        .accessibilityIdentifier("pricing_dirty")
                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(p.surface1)
            .overlay(alignment: .bottom) { Rectangle().fill(p.hairline).frame(height: 1) }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("pricing_status")
        }
    }

    // —— 说明 ——

    @ViewBuilder
    private var intro: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("单价按每百万 token 算")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(p.textPrimary)
            Text("价目只用来估算花费，不影响调用。没有价目的模型，花费显示「—」，别的统计照常。")
            Text("模型名末尾加 * 表示前缀匹配：比如 deepseek-* 管所有 deepseek- 开头的模型。同一个供应商和模型，你填的比内置的优先。")
            Text("币种只有人民币（CNY）和美元（USD）。内置价目删不掉，只能「覆盖」成你自己的再改。请照服务商官网填。")
        }
        .font(.caption)
        .foregroundStyle(p.textSecondary)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("pricing_intro")
    }

    // —— 从用过的模型添加 ——

    /// 已经在编辑稿里的就不再列。
    private func pending(_ list: [PricingSeenModel]) -> [PricingSeenModel] {
        list.filter { s in
            !model.drafts.contains { d in
                d.model.caseInsensitiveCompare(s.model) == .orderedSame && (s.provider.isEmpty || d.provider == s.provider)
            }
        }
    }

    @ViewBuilder
    private var seenSection: some View {
        Text("列出用过、但还没有价目的模型。点「加一条」放进下面你自己填的价目里，再填单价、保存。")
            .font(.caption)
            .foregroundStyle(p.textMuted)
        Button(model.seenLoading ? "正在查…" : (model.seen == nil ? "查一下" : "再查一次")) {
            Task { await model.findSeen() }
        }
        .disabled(model.seenLoading || model.busy || !model.loaded)
        .accessibilityIdentifier("pricing_find_seen")
        if let list = model.seen {
            let rest = pending(list)
            if rest.isEmpty {
                Text(list.isEmpty ? "用过的模型都有价目了。" : "都已经加到下面了，填好单价记得保存。")
                    .font(.caption)
                    .foregroundStyle(p.textMuted)
                    .accessibilityIdentifier("pricing_seen_none")
            }
            ForEach(Array(rest.enumerated()), id: \.element.id) { pair in
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(pair.element.model)
                            .font(.subheadline)
                            .foregroundStyle(p.textPrimary)
                            .lineLimit(1)
                        Text((pair.element.provider.isEmpty ? "供应商没认出来，加了以后自己填" : pair.element.provider) + " · 用过 \(pair.element.requests) 次")
                            .font(.caption2)
                            .foregroundStyle(p.textMuted)
                    }
                    Spacer()
                    Button("加一条") { model.add(provider: pair.element.provider, model: pair.element.model) }
                        .buttonStyle(.borderless)
                        .accessibilityIdentifier("pricing_seen_add_\(pair.offset)")
                }
                .accessibilityElement(children: .contain)
            }
            if rest.count > 1 {
                Button("全部加上（\(rest.count) 条）") {
                    for s in rest { model.add(provider: s.provider, model: s.model) }
                }
                .accessibilityIdentifier("pricing_seen_add_all")
            }
        }
    }

    // —— 你自己填的 ——

    private func text(_ id: Int, _ key: WritableKeyPath<PricingDraft, String>) -> Binding<String> {
        Binding(
            get: { model.drafts.first(where: { $0.id == id })?[keyPath: key] ?? "" },
            set: { v in model.edit(id) { $0[keyPath: key] = v } }
        )
    }

    /// 这一格是不是引擎（或本地）点名的那一格。
    private func bad(_ d: PricingDraft, _ name: String) -> Bool {
        guard let fe = model.fieldError, fe.draftId == d.id else { return false }
        return PricingKit.normField(fe.field) == PricingKit.normField(name)
    }

    private func priceField(_ label: String, _ d: PricingDraft, _ key: WritableKeyPath<PricingDraft, String>, field: String, id: String) -> some View {
        let isBad = bad(d, field)
        return VStack(alignment: .leading, spacing: 2) {
            Text(label)
                .font(.caption2)
                .foregroundStyle(isBad ? p.err : p.textSecondary)
            TextField("每百万 token", text: text(d.id, key))
                .keyboardType(.decimalPad)
                .textFieldStyle(.roundedBorder)
                .overlay(RoundedRectangle(cornerRadius: 6).stroke(isBad ? p.err : Color.clear, lineWidth: 1))
                .accessibilityIdentifier(id)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func draftEditor(_ i: Int, _ d: PricingDraft) -> some View {
        let err = model.fieldError?.draftId == d.id ? model.fieldError : nil
        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("供应商")
                        .font(.caption2)
                        .foregroundStyle(bad(d, "provider") ? p.err : p.textSecondary)
                    HStack(spacing: 4) {
                        TextField("供应商 id，如 deepseek", text: text(d.id, \.provider))
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .textFieldStyle(.roundedBorder)
                            .accessibilityIdentifier("pricing_provider_\(i)")
                        if !model.providers.isEmpty {
                            Menu {
                                ForEach(model.providers, id: \.self) { pid in
                                    Button(pid) { model.edit(d.id) { $0.provider = pid } }
                                }
                            } label: {
                                Image(systemName: "chevron.down.circle")
                            }
                            .accessibilityLabel("从本机的供应商里选")
                            .accessibilityIdentifier("pricing_provider_menu_\(i)")
                        }
                    }
                }
                Button("删掉", role: .destructive) { model.remove(d.id) }
                    .accessibilityIdentifier("pricing_remove_\(i)")
            }
            VStack(alignment: .leading, spacing: 2) {
                Text("模型")
                    .font(.caption2)
                    .foregroundStyle(bad(d, "model") ? p.err : p.textSecondary)
                TextField("模型名，如 deepseek-chat", text: text(d.id, \.model))
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .textFieldStyle(.roundedBorder)
                    .accessibilityIdentifier("pricing_model_\(i)")
                Text("末尾加 * 表示前缀匹配，如 deepseek-* 管所有 deepseek- 开头的模型")
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
            }
            Picker("币种", selection: text(d.id, \.currency)) {
                ForEach(PricingCurrency.all) { c in
                    Text("\(c.code) \(c.name)").tag(c.code)
                }
            }
            .pickerStyle(.segmented)
            .accessibilityIdentifier("pricing_currency_\(i)")
            HStack(alignment: .top, spacing: 8) {
                priceField("输入", d, \.input, field: "inputPerM", id: "pricing_input_\(i)")
                priceField("输出", d, \.output, field: "outputPerM", id: "pricing_output_\(i)")
            }
            HStack(alignment: .top, spacing: 8) {
                priceField("缓存命中（可空）", d, \.cachedInput, field: "cachedInputPerM", id: "pricing_cached_input_\(i)")
                priceField("缓存写入（可空）", d, \.cacheWrite, field: "cacheWritePerM", id: "pricing_cache_write_\(i)")
            }
            Text("单价都是每百万 token；缓存两项空着按输入单价算。")
                .font(.caption2)
                .foregroundStyle(p.textMuted)
            if let e = err {
                Text(PricingKit.fieldLabel(e.field) + "：" + e.detail)
                    .font(.caption)
                    .foregroundStyle(p.err)
                    .accessibilityIdentifier("pricing_draft_error_\(i)")
            }
        }
        .padding(.vertical, 4)
        // 一行里有好几个按钮和输入框：borderless 才能各点各的
        .buttonStyle(.borderless)
        .overlay(alignment: .leading) {
            if err != nil {
                Rectangle().fill(p.err).frame(width: 3).offset(x: -12)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("pricing_draft_\(i)")
    }

    @ViewBuilder
    private var draftsSection: some View {
        if model.drafts.isEmpty {
            Text(model.loaded ? "还没有。可以从上面用过的模型加，也可以手动加一条，或者覆盖一条内置的。" : "读取中…")
                .font(.caption)
                .foregroundStyle(p.textMuted)
                .accessibilityIdentifier("pricing_drafts_empty")
        }
        ForEach(Array(model.drafts.enumerated()), id: \.element.id) { pair in
            draftEditor(pair.offset, pair.element)
        }
        HStack(spacing: 16) {
            Button("手动加一条") { model.add() }
                .disabled(!model.loaded)
                .accessibilityIdentifier("pricing_add")
            if model.dirty {
                Button("放弃改动") { Task { await model.load() } }
                    .disabled(model.busy)
                    .accessibilityIdentifier("pricing_revert")
            }
            Spacer()
        }
        .buttonStyle(.borderless)
    }

    // —— 内置价目 ——

    @ViewBuilder
    private var presetsSection: some View {
        if model.presets.isEmpty {
            Text("内置价目表目前是空的：不编造价格。请照服务商官网填，或者从上面用过的模型添加。")
                .font(.caption)
                .foregroundStyle(p.textMuted)
                .accessibilityIdentifier("pricing_presets_empty")
        } else {
            DisclosureGroup(isExpanded: $presetsOpen) {
                ForEach(Array(model.presets.enumerated()), id: \.element.id) { pair in
                    presetRow(pair.offset, pair.element)
                }
            } label: {
                Text(presetsOpen ? "收起" : "展开看内置的 \(model.presets.count) 条")
                    .font(.subheadline)
                    .foregroundStyle(p.textSecondary)
            }
            .accessibilityIdentifier("pricing_presets_toggle")
        }
    }

    private func presetRow(_ i: Int, _ pr: PriceEntry) -> some View {
        let overridden = model.drafts.contains { $0.provider == pr.provider && $0.model == pr.model }
        let sym = UsageFmt.currencySymbol(pr.currency)
        var detail = "输入 \(sym)\(UsageFmt.price(pr.inputPerM)) · 输出 \(sym)\(UsageFmt.price(pr.outputPerM))"
        if let c = pr.cachedInputPerM { detail += " · 缓存命中 \(sym)\(UsageFmt.price(c))" }
        if let w = pr.cacheWritePerM { detail += " · 缓存写入 \(sym)\(UsageFmt.price(w))" }
        detail += "（每百万 token）"
        return HStack {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text("\(pr.provider) / \(pr.model)")
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(p.textPrimary)
                        .lineLimit(1)
                    MemBadge(text: "内置", color: p.textMuted)
                    if overridden { MemBadge(text: "已被你填的覆盖", color: p.accentPrimary) }
                }
                Text(detail)
                    .font(.caption)
                    .foregroundStyle(p.textMuted)
            }
            Spacer()
            if !overridden {
                Button("覆盖") { model.override(pr) }
                    .buttonStyle(.borderless)
                    .accessibilityIdentifier("pricing_override_\(i)")
            }
        }
        .accessibilityElement(children: .contain)
    }
}
