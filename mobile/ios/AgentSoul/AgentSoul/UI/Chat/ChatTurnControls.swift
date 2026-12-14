import SwiftUI

// 回合控制，照安卓 ui/chat/TurnControls.kt：
// - 本轮步数上限（输入区的「步数」选择，发新消息时填 startTurn 的 maxSteps）；
// - 步数到顶横幅（回合以 stepLimit 结束：「继续执行（+80 步）」调 continueTurn）；
// - 会话级模型（这个会话单独用的供应商、模型、思考强度，或者「跟随全局」）。

// —— 本轮步数上限 ——

/// 输入区「步数」的几个选项。steps 是发送时填给 startTurn 的 maxSteps：
/// nil = 跟随设置里的 maxSteps；0（StepLimits.unlimited）= 不封顶，内核仍有 500 步的安全上限。
enum ChatStepCap: String, CaseIterable, Identifiable {
    case follow
    case s120 = "120"
    case s300 = "300"
    case unlimited

    var id: String { rawValue }

    var steps: UInt32? {
        switch self {
        case .follow: return nil
        case .s120: return 120
        case .s300: return 300
        case .unlimited: return StepLimits.unlimited
        }
    }

    /// 输入区小按钮上的短字。
    var short: String {
        switch self {
        case .follow: return "跟随"
        case .s120: return "120"
        case .s300: return "300"
        case .unlimited: return "∞"
        }
    }

    /// 菜单里的说法。
    var label: String {
        switch self {
        case .follow: return "跟随设置（用设置里的步数上限）"
        case .s120: return "120 步"
        case .s300: return "300 步"
        case .unlimited: return "不封顶（防失控安全上限 500 步）"
        }
    }

    /// 选了以后的一句提示。
    var pickedNotice: String {
        switch self {
        case .follow: return "本轮步数改回跟随设置"
        case .s120, .s300: return "本轮步数上限设为 \(rawValue) 步"
        case .unlimited: return "本轮步数不封顶（防失控安全上限 500 步）"
        }
    }

    private static let key = "chat_step_cap"

    /// 选了记在本机（同安卓 SessionPrefs.stepCap）。UI 测试里不读不存，每次都从「跟随」开始。
    static func load() -> ChatStepCap {
        if ProcessInfo.processInfo.arguments.contains("-ui-testing") { return .follow }
        return UserDefaults.standard.string(forKey: key).flatMap(ChatStepCap.init(rawValue:)) ?? .follow
    }

    static func save(_ cap: ChatStepCap) {
        if ProcessInfo.processInfo.arguments.contains("-ui-testing") { return }
        UserDefaults.standard.set(cap.rawValue, forKey: key)
    }
}

/// 输入区的小选择：本轮步数上限。之后每次发新消息都按它（插话不受影响）。
struct ChatStepCapMenu: View {
    @Environment(\.palette) private var p
    let cap: ChatStepCap
    let onPick: (ChatStepCap) -> Void

    var body: some View {
        Menu {
            Section("本轮步数上限（发新消息时生效）") {
                ForEach(ChatStepCap.allCases) { c in
                    Button {
                        if c != cap { onPick(c) }
                    } label: {
                        if c == cap {
                            Label(c.label, systemImage: "checkmark")
                        } else {
                            Text(c.label)
                        }
                    }
                    .accessibilityIdentifier("chat_step_cap_\(c.rawValue)")
                }
            }
        } label: {
            ChatChipLabel(
                text: "步数 " + cap.short,
                color: cap == .unlimited ? p.warn : (cap == .follow ? p.textSecondary : p.accentSecondary)
            )
        }
        .accessibilityLabel("本轮步数上限：\(cap.label)")
        .accessibilityIdentifier("chat_step_cap")
    }
}

/// 输入区下面一排的小胶囊（模型、步数）。
struct ChatChipLabel: View {
    @Environment(\.palette) private var p
    let text: String
    let color: Color

    var body: some View {
        Text(text)
            .font(.caption)
            .foregroundStyle(color)
            .lineLimit(1)
            .truncationMode(.middle)
            .padding(.horizontal, 10)
            .padding(.vertical, 4)
            .background(Capsule().fill(p.surface2))
            .overlay(Capsule().stroke(color.opacity(0.6), lineWidth: 1))
    }
}

// —— 步数到顶、继续执行 ——

/// 上一轮步数到顶。steps 从 EngineBus.turnEnded 里取（结束事件本身不带步数），还没到时是 0。
struct ChatStepLimit: Equatable {
    let sessionId: String
    let turnId: String
    var steps: UInt32
}

/// 步数到顶横幅（同安卓 StepLimitBanner）：「继续执行（+80 步）」「继续执行（不封顶）」「不用了」。
/// 发了新消息、换了会话、点了继续或「不用了」就不再显示（由 ChatModel 清掉）。换气进行中先不让点（会报正忙）。
struct ChatStepLimitBanner: View {
    @Environment(\.palette) private var p
    let hit: ChatStepLimit
    let enabled: Bool
    /// nil = +80 步（StepLimits.continueDefault），0 = 不封顶。
    let onContinue: (UInt32?) -> Void
    let onDismiss: () -> Void

    private var detail: String {
        if hit.steps > 0 {
            return "这一轮走了 \(hit.steps) 步，到了本轮上限，阶段成果已经保存。要接着做吗？"
        }
        return "这一轮走到了本轮的步数上限，阶段成果已经保存。要接着做吗？"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline) {
                Text("步数到了本轮上限")
                    .font(.subheadline.bold())
                    .foregroundStyle(p.warn)
                Spacer()
                Button("不用了", action: onDismiss)
                    .font(.footnote)
                    .accessibilityIdentifier("turn_continue_dismiss")
            }
            Text(detail)
                .font(.footnote)
                .foregroundStyle(p.textPrimary)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("step_limit_detail")
            HStack(spacing: 8) {
                // 不填步数就是 StepLimits.continueDefault（80）
                Button("继续执行（+80 步）") { onContinue(nil) }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
                    .disabled(!enabled)
                    .accessibilityIdentifier("turn_continue")
                Button("继续执行（不封顶）") { onContinue(StepLimits.unlimited) }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .disabled(!enabled)
                    .accessibilityIdentifier("turn_continue_unlimited")
            }
            if !enabled {
                Text("正在换气，等它做完再继续。")
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.vertical, 10)
        .padding(.leading, 14)
        .padding(.trailing, 10)
        .background(p.surface2)
        .overlay(alignment: .leading) {
            Rectangle().fill(p.warn).frame(width: 3)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("step_limit_banner")
    }
}

// —— 会话级模型 ——

enum ChatModelText {
    /// 思考挡位的后缀「 · 思考 高」；没有就是空串。
    static func think(_ effort: String?) -> String {
        guard let e = effort, !e.isEmpty else { return "" }
        return " · 思考 " + reasoningEffortLabel(e)
    }

    /// 供应商能不能给会话单独用：手机端实现了协议，而且配好了 key 或者免 key。
    static func usable(_ p: ProviderItem) -> Bool {
        p.protocolSupported && (p.keyStatus == .stored || p.keyStatus == .notNeeded)
    }
}

/// 这个会话「跟随全局」，或者单独用一个供应商 + 模型 + 思考挡位（同安卓 SessionModelSheet）。
/// 供应商只列配好 key 或免 key 的；模型取供应商的默认模型和它已知的模型列表；挡位规则和供应商页一样。
/// 回合在跑时整块置灰。底下留「去供应商页管理」。
@MainActor
struct ChatSessionModelSheet: View {
    @Environment(\.palette) private var p
    @Environment(\.dismiss) private var dismiss
    @ObservedObject var model: ChatModel
    @ObservedObject private var bus = EngineBus.shared
    let sessionId: String
    /// 去「设置」管理供应商。
    let onManage: () -> Void

    @State private var providers: [ProviderItem]? = nil
    @State private var loadError: String? = nil
    @State private var pickedProvider: String? = nil
    @State private var pickedModel: String? = nil
    @State private var effort: String? = nil
    @State private var profile: ModelProfile? = nil
    @State private var profileLoaded = false
    @State private var filter = ""
    @State private var working = false
    @State private var err: String? = nil
    @State private var seeded = false

    /// 这个会话现在单独用的；nil = 跟随全局。
    private var current: ModelChoice? { model.sessionModel }
    private var running: Bool { model.live != nil }
    private var locked: Bool { running || working }
    private var all: [ProviderItem] { providers ?? [] }
    private var usable: [ProviderItem] { all.filter { ChatModelText.usable($0) } }

    private func nameOf(_ id: String) -> String {
        all.first(where: { $0.id == id })?.name ?? id
    }

    private var currentText: String {
        if let c = current {
            return "现在：这个会话单独用 \(nameOf(c.provider)) / \(c.model)\(ChatModelText.think(c.reasoningEffort))"
        }
        if let g = model.readiness, !g.model.isEmpty {
            return "现在：跟随全局（\(nameOf(g.provider)) / \(g.model)\(ChatModelText.think(g.reasoningEffort))）"
        }
        return "现在：跟随全局"
    }

    private var selection: ModelChoice? {
        guard let pv = pickedProvider, let m = pickedModel, usable.contains(where: { $0.id == pv }) else { return nil }
        return ModelChoice(provider: pv, model: m, reasoningEffort: effort)
    }

    /// 模型：会话原来用的在前，其次是供应商的默认模型和它已知的模型。
    private func models(_ pv: ProviderItem) -> [String] {
        var seed: [String] = []
        if let c = current, c.provider == pv.id { seed.append(c.model) }
        seed.append(pv.defaultModel)
        var out: [String] = []
        for m in seed + pv.models {
            let t = m.trimmingCharacters(in: .whitespacesAndNewlines)
            if !t.isEmpty && !out.contains(t) { out.append(t) }
        }
        return out
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Text(currentText)
                        .font(.footnote)
                        .foregroundStyle(p.textPrimary)
                        .accessibilityIdentifier("session_model_current")
                    if running {
                        Text("这一轮还在跑，先不能换模型；等它结束再来。")
                            .font(.footnote)
                            .foregroundStyle(p.warn)
                            .accessibilityIdentifier("session_model_busy")
                    }
                }
                Section {
                    choiceRow(
                        "跟随全局",
                        detail: "用「设置 → 模型与供应商」里选的模型，那边换了这里跟着换。",
                        on: current == nil,
                        enabled: !locked && current != nil,
                        id: "session_model_follow"
                    ) {
                        save(nil)
                    }
                }
                providerSection
                if let pv = usable.first(where: { $0.id == pickedProvider }) {
                    modelSection(pv)
                    if pickedModel != nil {
                        effortSection
                    }
                }
                Section {
                    Button(working ? "正在保存……" : "这个会话用它") {
                        if let s = selection { save(s) }
                    }
                    .disabled(selection == nil || selection == current || !profileLoaded || locked)
                    .accessibilityIdentifier("session_model_apply")
                    if let e = err {
                        Text(e)
                            .font(.footnote)
                            .foregroundStyle(p.err)
                            .accessibilityIdentifier("session_model_error")
                    }
                    Button("去供应商页管理（填 key、探测模型、改全局）") {
                        dismiss()
                        onManage()
                    }
                    .font(.footnote)
                    .accessibilityIdentifier("session_model_manage")
                }
            }
            .navigationTitle("这个会话用哪个模型")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("关闭") { dismiss() }
                        .accessibilityIdentifier("session_model_close")
                }
            }
            .task(id: bus.generation) { await load() }
            // 换了模型就查它的能力，挡位按供应商页的规则重挑
            .task(id: "\(pickedProvider ?? "")|\(pickedModel ?? "")") { await loadProfile() }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("session_model_sheet")
    }

    @ViewBuilder
    private var providerSection: some View {
        Section {
            if providers == nil {
                Text("读取中……")
                    .font(.footnote)
                    .foregroundStyle(p.textMuted)
            } else if usable.isEmpty {
                Text("还没有配好 key 的供应商，也没有免 key 的本机服务。先到供应商页填 key。")
                    .font(.footnote)
                    .foregroundStyle(p.textMuted)
            }
            ForEach(usable) { pv in
                choiceRow(
                    pv.name,
                    detail: protocolLabel(pv.proto),
                    on: pickedProvider == pv.id,
                    enabled: !locked,
                    id: "session_model_provider_\(pv.id)"
                ) {
                    guard pickedProvider != pv.id else { return }
                    pickedProvider = pv.id
                    let keep = current.flatMap { $0.provider == pv.id ? $0.model : nil }
                    let fallback = pv.defaultModel.trimmingCharacters(in: .whitespacesAndNewlines)
                    pickedModel = keep ?? (fallback.isEmpty ? pv.models.first : fallback)
                    filter = ""
                    err = nil
                }
            }
        } header: {
            Text("或者这个会话单独用")
        } footer: {
            VStack(alignment: .leading, spacing: 4) {
                if let e = loadError {
                    Text("供应商列表没读出来：\(e)")
                        .foregroundStyle(p.err)
                }
                if providers != nil && all.count > usable.count {
                    Text("另有 \(all.count - usable.count) 个供应商还没填 key（或者协议手机端还没做），没有列出来。")
                }
                // 会话原来选的供应商后来没了 key：说一声，免得以为还在用
                if providers != nil, let c = current, !usable.contains(where: { $0.id == c.provider }) {
                    Text("这个会话选的「\(nameOf(c.provider))」现在没有可用的 key，这个会话发消息会报错。换一个，或者改回跟随全局。")
                        .foregroundStyle(p.err)
                        .accessibilityIdentifier("session_model_stale")
                }
            }
        }
    }

    @ViewBuilder
    private func modelSection(_ pv: ProviderItem) -> some View {
        let list = models(pv)
        let key = filter.trimmingCharacters(in: .whitespacesAndNewlines)
        let matched = key.isEmpty ? list : list.filter { $0.localizedCaseInsensitiveContains(key) }
        let shown = Array(matched.prefix(40))
        Section {
            if list.count > 8 {
                TextField("筛选模型", text: $filter)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .accessibilityIdentifier("session_model_filter")
            }
            if list.isEmpty {
                Text("这个供应商还没有已知的模型。到供应商页「探测模型」选一个，再回来。")
                    .font(.footnote)
                    .foregroundStyle(p.textMuted)
            }
            ForEach(shown, id: \.self) { m in
                choiceRow(
                    m + (m == pv.defaultModel ? "（默认）" : ""),
                    detail: nil,
                    on: pickedModel == m,
                    enabled: !locked,
                    id: "session_model_model_\(m)"
                ) {
                    pickedModel = m
                    err = nil
                }
            }
            if matched.count > shown.count {
                Text("还有 \(matched.count - shown.count) 个，输入关键字筛选")
                    .font(.caption)
                    .foregroundStyle(p.textMuted)
            }
        } header: {
            Text("\(pv.name)（\(protocolLabel(pv.proto))）的模型")
        }
    }

    /// 思考挡位：只给支持思考的模型显示；「配置」里定了默认挡位的，请求按那一挡发，这里置灰。
    @ViewBuilder
    private var effortSection: some View {
        if let prof = profile, prof.supportsReasoning, !prof.effortChoices.isEmpty {
            let pinned = !(prof.customization?.defaultReasoningEffort ?? "").isEmpty
            let picked = effort ?? prof.defaultReasoningEffort
            Section {
                HStack(spacing: 6) {
                    ForEach(prof.effortChoices, id: \.self) { e in
                        Button(reasoningEffortLabel(e)) { effort = e }
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                            .tint(picked == e ? p.accentPrimary : p.textMuted)
                            .disabled(locked || pinned)
                            .accessibilityIdentifier("session_model_effort_\(e)")
                            .accessibilityAddTraits(picked == e ? .isSelected : [])
                    }
                }
                if pinned {
                    Text("这个模型的「配置」里定了默认挡位，请求按那一挡发；要换挡请到供应商页的「配置」里改。")
                        .font(.caption)
                        .foregroundStyle(p.textMuted)
                }
                if !prof.supportsVision {
                    Text("这个模型没开图片识别：这个会话贴图会被拦下。")
                        .font(.caption)
                        .foregroundStyle(p.textMuted)
                }
            } header: {
                Text("思考强度")
            }
        } else if profileLoaded {
            Section {
                Text("这个模型没有思考挡位（或者读不到它的能力），不带思考参数。")
                    .font(.caption)
                    .foregroundStyle(p.textMuted)
                if profile?.supportsVision == false {
                    Text("这个模型没开图片识别：这个会话贴图会被拦下。")
                        .font(.caption)
                        .foregroundStyle(p.textMuted)
                }
            }
        }
    }

    /// 单选的一行：圆点、标题、一行说明。
    private func choiceRow(
        _ title: String,
        detail: String?,
        on: Bool,
        enabled: Bool,
        id: String,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 10) {
                Image(systemName: on ? "largecircle.fill.circle" : "circle")
                    .foregroundStyle(on ? p.accentPrimary : p.textMuted)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.body)
                        .foregroundStyle(enabled || on ? p.textPrimary : p.textMuted)
                        .lineLimit(1)
                        .truncationMode(.middle)
                    if let d = detail {
                        Text(d)
                            .font(.caption)
                            .foregroundStyle(p.textMuted)
                    }
                }
                Spacer(minLength: 0)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .accessibilityAddTraits(on ? .isSelected : [])
        .accessibilityIdentifier(id)
    }

    /// 读供应商列表；第一次打开时把选择预填成会话现在用的。
    private func load() async {
        if !seeded {
            seeded = true
            pickedProvider = current?.provider
            pickedModel = current?.model
            effort = current?.reasoningEffort ?? model.readiness?.reasoningEffort
        }
        do {
            providers = try await model.engine.providers()
            loadError = nil
        } catch {
            providers = []
            loadError = describeError(error)
        }
    }

    /// 查选中模型的能力（思考挡位、看图）；查不到当作不知道，不报错（同安卓 profileOf）。
    private func loadProfile() async {
        profile = nil
        profileLoaded = false
        guard let pv = pickedProvider, let m = pickedModel else { return }
        let prof = try? await model.engine.modelProfile(provider: pv, model: m)
        guard pickedProvider == pv, pickedModel == m else { return }
        profile = prof
        effort = Self.pickEffort(prof, want: effort)
        profileLoaded = true
    }

    /// 挡位按供应商页的规则挑：配置里定了默认挡位就用它；这个模型也有想要的这一挡就沿用；否则用它的默认挡；不支持思考就不发。
    private static func pickEffort(_ prof: ModelProfile?, want: String?) -> String? {
        guard let p = prof, p.supportsReasoning, !p.effortChoices.isEmpty else { return nil }
        if let pinned = p.customization?.defaultReasoningEffort, !pinned.isEmpty { return pinned }
        if let w = want, p.effortChoices.contains(w) { return w }
        return p.effortChoices.contains(p.defaultReasoningEffort) ? p.defaultReasoningEffort : p.effortChoices.first
    }

    private func save(_ choice: ModelChoice?) {
        working = true
        err = nil
        let name = choice.map { nameOf($0.provider) }
        Task {
            let failure = await model.setSessionModel(sessionId, choice, providerName: name)
            working = false
            if let f = failure {
                err = f
            } else {
                dismiss()
            }
        }
    }
}
