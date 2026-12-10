import SwiftUI

// 设置 → 模型与供应商（同安卓 ui/providers/ProvidersScreen.kt）：内置供应商、自定义供应商（OpenAI 兼容 / Anthropic / Gemini）、
// 存 / 清 key、测试连接、探测模型、点一个模型选用（能思考的模型再选思考挡位）。key 只在输入框里待到提交，提交后立刻清空，不留存。

@MainActor
final class ProvidersModel: ObservableObject {
    let engine: EngineApi
    @Published var providers: [ProviderItem] = []
    @Published var readiness: Readiness?
    @Published var notice: String?
    @Published var error: String?
    @Published var working = false
    @Published var probed: [String] = []
    @Published var probedFor: String?
    /// 正在使用的模型的能力（详情页的思考挡位用）；和 profileKey（「供应商/模型」）配对。
    @Published var profile: ModelProfile? = nil
    @Published var profileKey: String? = nil

    init(engine: EngineApi) {
        self.engine = engine
    }

    /// 重新读供应商和当前模型（不动提示语）。
    func reload() {
        Task {
            do {
                try await load()
            } catch {
                self.error = describeError(error)
            }
        }
    }

    private func load() async throws {
        providers = try await engine.providers()
        readiness = try await engine.status().llm
    }

    /// 做一件事：先显示进度，成功显示结果；失败清掉进度、显示错误。
    private func run(_ progress: String?, _ body: @escaping () async throws -> String?) {
        notice = progress
        error = nil
        working = true
        Task {
            do {
                notice = try await body()
            } catch {
                notice = nil
                self.error = describeError(error)
            }
            working = false
        }
    }

    func saveKey(_ id: String, _ key: String) {
        run(nil) {
            try await self.engine.setApiKey(provider: id, key: key)
            try await self.load()
            return "key 已加密保存（只存钥匙串加密后的密文）"
        }
    }

    func clearKey(_ id: String) {
        run(nil) {
            try await self.engine.clearApiKey(provider: id)
            try await self.load()
            return "已清除 key"
        }
    }

    func test(_ id: String) {
        run("正在测试连接……") {
            let c = try await self.engine.testProvider(id: id)
            let reply = c.replyPreview.trimmingCharacters(in: .whitespacesAndNewlines)
            return "连接正常：\(c.model) 回复「\(reply)」，用时 \(c.latencyMs) 毫秒"
        }
    }

    func probe(_ p: ProviderItem) {
        run("正在探测模型……") {
            let r = try await self.engine.probeModels(provider: p)
            if r.ok {
                self.probed = r.models
                self.probedFor = p.id
                return "探测到 \(r.models.count) 个模型，点一个就会选用"
            }
            let hint = r.hint.map { "（\($0)）" } ?? ""
            return "探测没成功：\(r.error ?? "原因不明")" + hint
        }
    }

    /// 点一个模型选用：模型支持思考就带上挡位（还是这个模型就沿用当前挡位，否则用它的默认挡位），不支持传 nil。
    func select(_ id: String, _ model: String) {
        run(nil) {
            let prof = try? await self.engine.modelProfile(provider: id, model: model)
            let effort = ProvidersModel.effort(for: prof, current: self.readiness, provider: id, model: model)
            let r = try await self.engine.selectModel(provider: id, model: model, reasoningEffort: effort)
            try await self.load()
            self.profile = prof
            self.profileKey = "\(id)/\(model)"
            let name = self.providers.first(where: { $0.id == id })?.name ?? id
            let thinking = effort.map { "（思考：\(reasoningEffortLabel($0))）" } ?? ""
            if r.ready { return "已选用：\(name) / \(r.model)\(thinking)" }
            return "已选用，但还不能用：\(r.reason ?? "没配好")"
        }
    }

    /// 换思考挡位（还是同一个模型）。
    func setEffort(_ id: String, _ model: String, _ effort: String) {
        run(nil) {
            _ = try await self.engine.selectModel(provider: id, model: model, reasoningEffort: effort)
            try await self.load()
            return "思考挡位：\(reasoningEffortLabel(effort))"
        }
    }

    /// 详情页：正在使用这个供应商时，读一下当前模型的能力（决定显不显示思考挡位）。读不到就不显示。
    func refreshProfile(for pv: ProviderItem) async {
        guard pv.active, let r = readiness, r.provider == pv.id else { return }
        let key = "\(pv.id)/\(r.model)"
        if profileKey == key && profile != nil { return }
        let prof = try? await engine.modelProfile(provider: pv.id, model: r.model)
        profile = prof
        profileKey = key
    }

    /// 要传给 selectModel 的挡位：不支持思考是 nil；还是当前这个模型且挡位在可选范围里就沿用，否则用默认挡位。
    static func effort(for prof: ModelProfile?, current: Readiness?, provider: String, model: String) -> String? {
        guard let p = prof, p.supportsReasoning else { return nil }
        if let r = current, r.provider == provider, r.model == model, let e = r.reasoningEffort, p.effortChoices.contains(e) {
            return e
        }
        return p.effortChoices.contains(p.defaultReasoningEffort) ? p.defaultReasoningEffort : p.effortChoices.first
    }

    func saveCustom(_ draft: ProviderDraft, onSaved: @escaping () -> Void) {
        run(nil) {
            let v = try await self.engine.saveProvider(draft)
            try await self.load()
            self.probed = []
            self.probedFor = nil
            onSaved()
            return "已保存「\(v.name)」。下一步：测试连接，或者探测模型后点一个选用"
        }
    }

    func remove(_ id: String) {
        run(nil) {
            try await self.engine.removeProvider(id: id)
            try await self.load()
            return "已删除（它保存的 key 一起删了）"
        }
    }
}

/// 协议的显示名：openai → OpenAI 兼容、anthropic → Anthropic、gemini → Gemini；别的原样。
func protocolLabel(_ proto: String) -> String {
    switch proto.lowercased() {
    case "", "openai": return "OpenAI 兼容"
    case "anthropic": return "Anthropic"
    case "gemini": return "Gemini"
    default: return proto
    }
}

/// 自定义供应商表单里可选的协议（顺序即显示顺序）。
let customProtocols = ["openai", "anthropic", "gemini"]

/// 各协议的 Base URL 示例。
func baseUrlExample(_ proto: String) -> String {
    switch proto {
    case "anthropic": return "如 https://api.anthropic.com"
    case "gemini": return "如 https://generativelanguage.googleapis.com/v1beta"
    default: return "如 https://relay.example.com/v1"
    }
}

/// 各协议的默认模型示例。
func modelExample(_ proto: String) -> String {
    switch proto {
    case "anthropic": return "如 claude-sonnet-4-5"
    case "gemini": return "如 gemini-2.5-flash"
    default: return "如 deepseek-v4.1-flash"
    }
}

func keyLabel(_ k: KeyStatus) -> String {
    switch k {
    case .missing: return "还没有 key"
    case .stored: return "key 已加密保存"
    case .needsReentry: return "key 需要重新输入"
    case .notNeeded: return "免 key"
    }
}

/// 内置预设的别名（与 soul-llm 预设表一致）：自定义供应商不能占用。撞了引擎也会拦，这里只是提前避开。
private let presetAliases: Set<String> = ["deepseek", "google", "google-gemini", "claude", "qwen", "kimi", "lm-studio"]

/// 标识规则：小写字母或数字开头，只含小写字母、数字、_、-，最多 48 位。
func validProviderId(_ id: String) -> Bool {
    guard let first = id.first, id.count <= 48 else { return false }
    func ok(_ c: Character, allowMarks: Bool) -> Bool {
        if c.isASCII && (c.isLowercase || c.isNumber) { return true }
        return allowMarks && (c == "_" || c == "-")
    }
    return ok(first, allowMarks: false) && id.allSatisfy { ok($0, allowMarks: true) }
}

/// 从名称（其次是 Base URL 的主机名）生成标识：英文小写、数字、连字符，重名就加序号（同安卓 deriveProviderId）。
func deriveProviderId(name: String, baseUrl: String, taken: Set<String>) -> String {
    func slug(_ s: String) -> String {
        var out = ""
        var dash = false
        for c in s.lowercased() {
            if c.isASCII && (c.isLetter || c.isNumber) {
                out.append(c)
                dash = false
            } else if !dash && !out.isEmpty {
                out.append("-")
                dash = true
            }
        }
        while out.hasSuffix("-") { out.removeLast() }
        return out
    }
    let lower = baseUrl.trimmingCharacters(in: .whitespaces).lowercased()
    var host = ""
    if let r = lower.range(of: "://") {
        host = String(lower[r.upperBound...].prefix { $0 != "/" && $0 != ":" && $0 != "?" && $0 != "#" })
    }
    if host.hasPrefix("www.") { host.removeFirst(4) }
    var base = slug(name)
    if base.isEmpty { base = slug(host) }
    if base.isEmpty { base = "custom" }
    base = String(base.prefix(40))
    while base.hasSuffix("-") { base.removeLast() }
    if base.isEmpty { base = "custom" }
    let used = taken.union(presetAliases)
    var id = base
    var i = 2
    while used.contains(id) {
        id = "\(base)-\(i)"
        i += 1
    }
    return id
}

@MainActor
struct ProvidersScreen: View {
    @StateObject private var model: ProvidersModel
    @Environment(\.palette) private var p
    @State private var showAdd = false

    init(engine: EngineApi) {
        _model = StateObject(wrappedValue: ProvidersModel(engine: engine))
    }

    private var presets: [ProviderItem] { model.providers.filter { !$0.custom } }
    private var customs: [ProviderItem] { model.providers.filter { $0.custom } }

    var body: some View {
        List {
            Section {
                Text("点一张卡片看详情、存 key、探测模型。OpenAI 兼容、Anthropic、Gemini 三种协议都能用；中转站、自建服务请加「自定义供应商」，并选对它的协议。")
                    .font(.footnote)
                    .foregroundStyle(p.textSecondary)
                ReadinessLine(readiness: model.readiness, providers: model.providers)
            } header: {
                Text("模型供应商快速选型")
            }
            Section {
                ForEach(presets) { pv in
                    NavigationLink {
                        ProviderDetailView(model: model, providerId: pv.id)
                    } label: {
                        ProviderRow(item: pv)
                    }
                    .accessibilityIdentifier("provider_\(pv.id)")
                }
            } header: {
                Text("内置供应商")
            }
            Section {
                if customs.isEmpty {
                    Text("还没有自定义供应商。中转站或自建服务的 Base URL 一般形如 https://relay.example.com/v1。")
                        .font(.footnote)
                        .foregroundStyle(p.textMuted)
                }
                ForEach(customs) { pv in
                    NavigationLink {
                        ProviderDetailView(model: model, providerId: pv.id)
                    } label: {
                        ProviderRow(item: pv)
                    }
                    .accessibilityIdentifier("provider_\(pv.id)")
                }
                Button("＋ 添加自定义供应商") { showAdd = true }
                    .accessibilityIdentifier("custom_add")
            } header: {
                Text("自定义供应商")
            }
            if model.notice != nil || model.error != nil {
                Section {
                    if let n = model.notice {
                        Text(n)
                            .font(.footnote)
                            .foregroundStyle(p.textSecondary)
                            .accessibilityIdentifier("providers_notice")
                    }
                    ErrorLine(text: model.error) { model.error = nil }
                }
            }
        }
        .navigationTitle("模型与供应商")
        .scrollContentBackground(.hidden)
        .background(p.surface0)
        .sheet(isPresented: $showAdd) {
            CustomProviderForm(model: model, editing: nil)
                .soulThemed()
        }
        .onAppear { model.reload() }
        .accessibilityIdentifier("providers_page")
    }
}

struct ReadinessLine: View {
    @Environment(\.palette) private var p
    let readiness: Readiness?
    let providers: [ProviderItem]

    private var line: String? {
        guard let r = readiness else { return nil }
        let name = providers.first(where: { $0.id == r.provider })?.name ?? r.provider
        if r.ready { return "正在使用：\(name) / \(r.model) · 可以对话" }
        return "正在使用：\(name) / \(r.model) · 还不能用：\(r.reason ?? "没配好")"
    }

    var body: some View {
        if let s = line {
            Text(s)
                .font(.footnote)
                .foregroundStyle(readiness?.ready == true ? p.ok : p.warn)
                .accessibilityIdentifier("providers_readiness")
        }
    }
}

struct ProviderRow: View {
    @Environment(\.palette) private var p
    let item: ProviderItem

    private var subtitle: String {
        if !item.protocolSupported { return "协议还没做" }
        let using = item.active ? "使用中 · " : ""
        let model = item.defaultModel.isEmpty ? "" : " · \(item.defaultModel)"
        return using + keyLabel(item.keyStatus) + model
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(item.name)
                .font(.body)
                .foregroundStyle(item.protocolSupported ? p.textPrimary : p.textMuted)
            Text(subtitle)
                .font(.caption)
                .foregroundStyle(item.active ? p.ok : p.textMuted)
        }
        .padding(.vertical, 2)
    }
}

@MainActor
struct ProviderDetailView: View {
    @ObservedObject var model: ProvidersModel
    let providerId: String
    @Environment(\.palette) private var p
    @Environment(\.dismiss) private var dismiss
    @State private var key = ""
    @State private var filter = ""
    @State private var showEdit = false
    @State private var confirmDelete = false

    private var item: ProviderItem? { model.providers.first(where: { $0.id == providerId }) }

    var body: some View {
        Group {
            if let pv = item {
                detail(pv)
            } else {
                Text("找不到这个供应商")
                    .foregroundStyle(p.textMuted)
            }
        }
        .navigationTitle(item?.name ?? "供应商")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func protocolLine(_ pv: ProviderItem) -> String {
        "协议：" + (pv.protocolSupported ? protocolLabel(pv.proto) : "\(pv.proto)（手机端还没实现）")
    }

    /// 思考挡位当前选中哪个：正在用的挡位在可选范围里就是它，否则是模型的默认挡位。
    private func currentEffort(_ prof: ModelProfile) -> String {
        if let e = model.readiness?.reasoningEffort, prof.effortChoices.contains(e) { return e }
        return prof.effortChoices.contains(prof.defaultReasoningEffort) ? prof.defaultReasoningEffort : (prof.effortChoices.first ?? "off")
    }

    /// 正在使用的模型能思考时，给一排挡位（关 / 低 / 中 / 高 / 最高，按模型支持的来）。
    @ViewBuilder
    private func effortSection(_ pv: ProviderItem) -> some View {
        if pv.active, let r = model.readiness, let prof = model.profile,
           model.profileKey == "\(pv.id)/\(r.model)", prof.supportsReasoning, !prof.effortChoices.isEmpty {
            Section {
                Picker("思考挡位", selection: Binding(
                    get: { currentEffort(prof) },
                    set: { model.setEffort(pv.id, r.model, $0) }
                )) {
                    ForEach(prof.effortChoices, id: \.self) { e in
                        Text(reasoningEffortLabel(e)).tag(e)
                    }
                }
                .pickerStyle(.segmented)
                .disabled(model.working)
                .accessibilityIdentifier("provider_effort")
            } header: {
                Text("思考挡位（\(r.model)）")
            } footer: {
                Text("挡位越高想得越久、越费 token；「关」就是不让它先想。")
            }
        }
    }

    private func models(_ pv: ProviderItem) -> [String] {
        (model.probedFor == pv.id && !model.probed.isEmpty) ? model.probed : pv.models
    }

    private func shown(_ all: [String]) -> [String] {
        let f = filter.trimmingCharacters(in: .whitespaces).lowercased()
        let hit = f.isEmpty ? all : all.filter { $0.lowercased().contains(f) }
        return Array(hit.prefix(40))
    }

    private func hiddenCount(_ all: [String]) -> Int {
        let f = filter.trimmingCharacters(in: .whitespaces).lowercased()
        let hit = f.isEmpty ? all.count : all.filter { $0.lowercased().contains(f) }.count
        return max(0, hit - 40)
    }

    private func detail(_ pv: ProviderItem) -> some View {
        List {
            Section {
                Text("当前选中：\(pv.name)")
                Text("地址：\(pv.baseUrl)")
                    .font(.footnote)
                    .textSelection(.enabled)
                    .accessibilityIdentifier("provider_url")
                Text(protocolLine(pv))
                    .font(.footnote)
                Text(keyLabel(pv.keyStatus))
                    .font(.footnote)
                    .foregroundStyle(pv.keyStatus == .needsReentry ? p.warn : p.textSecondary)
            }
            if pv.keyStatus != .notNeeded {
                Section {
                    SecureField(pv.keyStatus == .stored ? "API Key（已保存；重新填会覆盖）" : "API Key（只存加密后的密文）", text: $key)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("provider_key")
                    Button("保存 key") {
                        // key 只在输入框里待到提交：交出去就清空
                        let k = key
                        key = ""
                        model.saveKey(pv.id, k)
                    }
                    .disabled(key.isEmpty || model.working)
                    .accessibilityIdentifier("provider_save_key")
                    if pv.keyStatus == .stored || pv.keyStatus == .needsReentry {
                        Button("清除 key", role: .destructive) { model.clearKey(pv.id) }
                            .disabled(model.working)
                    }
                } header: {
                    Text("API Key")
                }
            }
            Section {
                Button("测试连接") { model.test(pv.id) }
                    .disabled(!pv.protocolSupported || model.working)
                    .accessibilityIdentifier("provider_test")
                Button("探测模型") { model.probe(pv) }
                    .disabled(!pv.protocolSupported || model.working)
                    .accessibilityIdentifier("provider_probe")
            }
            if !models(pv).isEmpty {
                Section {
                    if models(pv).count > 8 {
                        TextField("筛选模型", text: $filter)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                    }
                    ForEach(shown(models(pv)), id: \.self) { m in
                        Button {
                            model.select(pv.id, m)
                        } label: {
                            HStack {
                                Text(m)
                                    .foregroundStyle(p.textPrimary)
                                Spacer()
                                if pv.active && model.readiness?.model == m {
                                    Text("（正在使用）")
                                        .font(.caption)
                                        .foregroundStyle(p.ok)
                                }
                            }
                        }
                        .disabled(!pv.protocolSupported || model.working)
                        .accessibilityIdentifier("model_\(m)")
                    }
                    if hiddenCount(models(pv)) > 0 {
                        Text("还有 \(hiddenCount(models(pv))) 个，输入关键字筛选")
                            .font(.caption)
                            .foregroundStyle(p.textMuted)
                    }
                } header: {
                    Text("点一个模型就选用：")
                }
            }
            effortSection(pv)
            if model.notice != nil || model.error != nil {
                Section {
                    if let n = model.notice {
                        Text(n)
                            .font(.footnote)
                            .foregroundStyle(p.textSecondary)
                            .accessibilityIdentifier("providers_notice")
                    }
                    ErrorLine(text: model.error) { model.error = nil }
                }
            }
            if pv.custom {
                Section {
                    Button("编辑") { showEdit = true }
                    Button("删除", role: .destructive) { confirmDelete = true }
                        .accessibilityIdentifier("provider_delete")
                }
            }
        }
        .scrollContentBackground(.hidden)
        .background(p.surface0)
        .task(id: "\(pv.id)|\(pv.active)|\(model.readiness?.model ?? "")") {
            await model.refreshProfile(for: pv)
        }
        .sheet(isPresented: $showEdit) {
            CustomProviderForm(model: model, editing: pv)
                .soulThemed()
        }
        .alert("删除「\(pv.name)」？", isPresented: $confirmDelete) {
            Button("删除", role: .destructive) {
                model.remove(pv.id)
                dismiss()
            }
            Button("取消", role: .cancel) {}
        } message: {
            Text("它保存的 key 也会一起删掉。正在使用它的话，会回到默认供应商。")
        }
    }
}

/// 添加 / 编辑自定义供应商：协议可选 OpenAI 兼容（默认）/ Anthropic / Gemini。
@MainActor
struct CustomProviderForm: View {
    @ObservedObject var model: ProvidersModel
    let editing: ProviderItem?
    @Environment(\.dismiss) private var dismiss
    @Environment(\.palette) private var p
    @State private var name = ""
    @State private var proto = "openai"
    @State private var baseUrl = ""
    @State private var defaultModel = ""
    @State private var key = ""
    @State private var id = ""
    @State private var idTouched = false
    @State private var loaded = false

    private var effectiveId: String {
        if idTouched || editing != nil { return id }
        return deriveProviderId(name: name, baseUrl: baseUrl, taken: Set(model.providers.map { $0.id }))
    }

    private var idBinding: Binding<String> {
        Binding(
            get: { effectiveId },
            set: { v in
                id = v
                idTouched = true
            }
        )
    }

    private var urlOk: Bool {
        let t = baseUrl.trimmingCharacters(in: .whitespaces).lowercased()
        return t.hasPrefix("http://") || t.hasPrefix("https://")
    }

    private var canSave: Bool {
        !name.trimmingCharacters(in: .whitespaces).isEmpty && urlOk && validProviderId(effectiveId) && !model.working
    }

    /// 表单顶上的说明，随协议变；「局域网 Ollama 免 key」只在 OpenAI 兼容下出现。
    private var protocolHint: String {
        switch proto {
        case "anthropic":
            return "Anthropic Messages 协议：Claude 官方（https://api.anthropic.com），或者提供 Anthropic 接口的中转站。"
        case "gemini":
            return "Gemini 协议：Google 官方（https://generativelanguage.googleapis.com/v1beta），或者提供 Gemini 接口的中转站。"
        default:
            return "任何 OpenAI 兼容的地址都行：中转站、公司网关、局域网里的 Ollama（本机和局域网的 Ollama 免 key）。"
        }
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker("协议", selection: $proto) {
                        ForEach(customProtocols, id: \.self) { pr in
                            Text(protocolLabel(pr)).tag(pr)
                        }
                    }
                    .pickerStyle(.segmented)
                    .accessibilityIdentifier("custom_protocol")
                    Text(protocolHint)
                        .font(.footnote)
                        .foregroundStyle(p.textSecondary)
                } header: {
                    Text("协议")
                }
                Section {
                    TextField("名称", text: $name)
                        .accessibilityIdentifier("custom_name")
                    TextField("Base URL", text: $baseUrl, prompt: Text(baseUrlExample(proto)))
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("custom_url")
                    if !baseUrl.isEmpty && !urlOk {
                        Text("要以 http:// 或 https:// 开头")
                            .font(.caption)
                            .foregroundStyle(p.err)
                    }
                    TextField("默认模型", text: $defaultModel, prompt: Text(modelExample(proto)))
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("custom_model")
                    Text("保存后也能探测模型再选")
                        .font(.caption)
                        .foregroundStyle(p.textMuted)
                    SecureField(keyPrompt, text: $key)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("custom_key")
                }
                Section {
                    TextField("标识（英文小写，自动生成）", text: idBinding)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .disabled(editing != nil)
                        .accessibilityIdentifier("custom_id")
                    if !validProviderId(effectiveId) {
                        Text("小写字母或数字开头，只含小写字母、数字、_、-，最多 48 位")
                            .font(.caption)
                            .foregroundStyle(p.err)
                    }
                }
                if let e = model.error {
                    Section {
                        Text(e)
                            .font(.footnote)
                            .foregroundStyle(p.err)
                    }
                }
            }
            .navigationTitle(editing == nil ? "添加自定义供应商" : "编辑自定义供应商")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("取消") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("保存") { save() }
                        .disabled(!canSave)
                        .accessibilityIdentifier("custom_save")
                }
            }
            .onAppear {
                guard !loaded else { return }
                loaded = true
                if let e = editing {
                    name = e.name
                    proto = customProtocols.contains(e.proto) ? e.proto : "openai"
                    baseUrl = e.baseUrl
                    defaultModel = e.defaultModel
                    id = e.id
                    idTouched = true
                }
            }
        }
    }

    /// API Key 输入框的提示：编辑时留空不改；新建时 OpenAI 兼容的本机地址可以不填。
    private var keyPrompt: String {
        if editing != nil { return "API Key（留空不改）" }
        return proto == "openai" ? "API Key（本机地址可以不填）" : "API Key"
    }

    private func save() {
        // key 只在输入框里待到提交：交出去就清空
        let k = key
        key = ""
        let draft = ProviderDraft(
            id: effectiveId.trimmingCharacters(in: .whitespaces),
            name: name.trimmingCharacters(in: .whitespaces),
            proto: proto,
            baseUrl: baseUrl.trimmingCharacters(in: .whitespaces),
            model: defaultModel.trimmingCharacters(in: .whitespaces),
            apiKey: k.isEmpty ? nil : k
        )
        model.saveCustom(draft) {
            dismiss()
        }
    }
}
