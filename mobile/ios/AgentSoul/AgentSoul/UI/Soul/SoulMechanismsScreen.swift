import SwiftUI

// 设置 → 灵魂机制（同安卓 Settings.kt SoulMechanismsScreen 和 settings/HuanqiCard.kt；UI-CONTRACT §1.7、§1.12、§1.17 B / C / F）。
// - 自主思考（G11）：整包 setAutonomy，存完重排系统周期任务（HeartbeatScheduler.shared.schedule()），再报一次平台事实；
//   下面显示 autonomyStatus()：判定码对应的人话（不认识的码照原样显示 reason）、今天跑了几次 / 预算、最近一次尝试和成功。
// - 主动想起（FFI 17 recallEnabled）：开关点了就整包 setHuanqiSettings（当前设置只改 recallEnabled），下一轮生效。
// - 换气与上下文压缩：整包保存，下一步生效；越界时引擎点名字段，错误落到那一项。「恢复推荐默认」只恢复卡上的项，
//   不动 FFI 17 的新字段（主动想起、步数上限、停滞检测等）。
// - 引擎重启（EngineBus.generation 变了）整页重读。

/// 保存被拒时引擎点名的字段和原因。
struct SoulFieldProblem: Equatable {
    var field: String
    var message: String
}

/// 把换气卡上的 10 项换成推荐默认，其余字段（FFI 17 的主动想起、步数上限、停滞检测等）不动（同安卓 withCardDefaults）。
func soulHuanqiCardDefaults(_ s: HuanqiPrefs) -> HuanqiPrefs {
    let d = HuanqiPrefs.defaults
    var out = s
    out.autoCompact = d.autoCompact
    out.watermarkWarn = d.watermarkWarn
    out.watermarkAlert = d.watermarkAlert
    out.watermarkEmergency = d.watermarkEmergency
    out.compactWatermark = d.compactWatermark
    out.compactRatio = d.compactRatio
    out.keepTailFrames = d.keepTailFrames
    out.contextMaxTokens = d.contextMaxTokens
    out.turnFold = d.turnFold
    out.processGuard = d.processGuard
    out.watchdogEnabled = d.watchdogEnabled
    return out
}

/// 自主判定码的人话（契约 §1.17 F）。不认识的码返回 nil，界面照原样显示 reason。
func soulAutonomyDecisionText(_ code: String) -> String? {
    switch code {
    case "READY": return "条件都满足：下一次后台被叫醒时会主动找你"
    case "DISABLED": return "自主没打开"
    case "NO_CHANNEL": return "供应商还没配好，没法主动找你"
    case "NO_TARGET": return "还没有可以接着聊的会话"
    case "NO_ACTIVITY": return "拿不到目标会话最近的活动时间，先不动"
    case "USER_PRESENT": return "你还在：静默还没到设定的时长，先不打扰"
    case "WARMUP": return "刚打开，还在预热"
    case "BUDGET_EXHAUSTED": return "今天的次数用完了，明天再说"
    case "QUIET_HOURS": return "在安静时段里，不打扰你"
    case "BACKOFF": return "上次没成功，等一会儿再试"
    case "READ_ONLY": return "引擎只读，不会主动找你"
    case "TARGET_BUSY": return "目标会话有回合在跑，等它跑完"
    default: return nil
    }
}

@MainActor
final class SoulMechanismsModel: ObservableObject {
    let engine: EngineApi

    // —— 自主 ——
    @Published var autoSaved: AutonomyPrefs? = nil
    @Published var autoDraft = AutonomyPrefs(enabled: false, idleThresholdMinutes: 120, warmupMinutes: 30, maxRunsPerDay: 4)
    @Published var autoStatus: AutonomyState? = nil
    @Published var autoSaving = false
    @Published var autoNotice: String? = nil
    @Published var autoError: String? = nil
    @Published var autoField: SoulFieldProblem? = nil

    // —— 换气（含主动想起）——
    @Published var huanqiSaved: HuanqiPrefs? = nil
    @Published var huanqiDraft = HuanqiPrefs.defaults
    @Published var huanqiSaving = false
    @Published var huanqiNotice: String? = nil
    @Published var huanqiError: String? = nil
    @Published var huanqiField: SoulFieldProblem? = nil

    // —— 主动想起 ——
    /// 正在保存的开关值（保存期间开关先跟手，存完以引擎返回的为准）。
    @Published var recallPending: Bool? = nil
    @Published var recallNotice: String? = nil
    @Published var recallError: String? = nil

    init(engine: EngineApi) {
        self.engine = engine
    }

    /// 整页重读（进页、引擎重启后）。没保存的改动丢掉。
    func load() async {
        let a = await engine.autonomySettings()
        autoSaved = a
        autoDraft = a
        autoField = nil
        autoStatus = await engine.autonomyStatus()
        let h = await engine.huanqiSettings()
        huanqiSaved = h
        huanqiDraft = h
        huanqiField = nil
    }

    // —— 自主 ——

    var autoDirty: Bool { autoSaved != nil && autoDraft != autoSaved }

    func autoProblem(_ field: String) -> String? {
        autoField?.field == field ? autoField?.message : nil
    }

    func saveAutonomy() {
        let d = autoDraft
        autoSaving = true
        autoNotice = nil
        autoError = nil
        autoField = nil
        Task {
            do {
                try await engine.setAutonomy(d)
                // 存完重排系统周期任务（自主打开才排自主任务），再把排上没有报给引擎
                await HeartbeatScheduler.shared.schedule()
                await engine.reportPlatform(await HeartbeatScheduler.platformFacts())
                let a = await engine.autonomySettings()
                autoSaved = a
                autoDraft = a
                autoNotice = a.enabled
                    ? "自主已打开：你静默满 \(a.idleThresholdMinutes) 分钟后，App 在后台被系统叫醒时会看一眼要不要主动找你（iOS 由系统决定什么时候叫醒，不保证准时）"
                    : "自主已关闭"
            } catch {
                if let e = error as? EngineError, let f = e.field {
                    autoField = SoulFieldProblem(field: f, message: e.message)
                } else {
                    autoError = describeError(error)
                }
            }
            autoStatus = await engine.autonomyStatus()
            autoSaving = false
        }
    }

    // —— 主动想起 ——

    var recallOn: Bool { recallPending ?? huanqiSaved?.recallEnabled ?? true }

    /// 开关点了就整包保存：拿引擎里存着的那份，只改 recallEnabled（不带换气卡上没保存的改动）。
    func setRecall(_ on: Bool) {
        guard var base = huanqiSaved, recallPending == nil else { return }
        base.recallEnabled = on
        recallPending = on
        recallNotice = nil
        recallError = nil
        Task {
            do {
                let s = try await engine.setHuanqiSettings(base)
                huanqiSaved = s
                huanqiDraft.recallEnabled = s.recallEnabled
                recallNotice = s.recallEnabled ? "主动想起已打开，下一轮生效" : "主动想起已关闭"
            } catch {
                recallError = describeError(error)
            }
            recallPending = nil
        }
    }

    // —— 换气 ——

    var huanqiDirty: Bool { huanqiSaved != nil && huanqiDraft != huanqiSaved }

    func huanqiProblem(_ field: String) -> String? {
        huanqiField?.field == field ? huanqiField?.message : nil
    }

    func saveHuanqi() {
        let d = huanqiDraft
        huanqiSaving = true
        huanqiNotice = nil
        huanqiError = nil
        huanqiField = nil
        Task {
            do {
                let s = try await engine.setHuanqiSettings(d)
                huanqiSaved = s
                huanqiDraft = s
                huanqiNotice = "换气设置已保存，下一步生效"
            } catch {
                if let e = error as? EngineError, let f = e.field {
                    huanqiField = SoulFieldProblem(field: f, message: e.message)
                } else {
                    huanqiError = describeError(error)
                }
            }
            huanqiSaving = false
        }
    }

    /// 只恢复卡上的项（还要点「保存生效」才写进去）。
    func restoreCardDefaults() {
        huanqiDraft = soulHuanqiCardDefaults(huanqiDraft)
        huanqiField = nil
    }

    var cardAtDefaults: Bool { soulHuanqiCardDefaults(huanqiDraft) == huanqiDraft }
}

@MainActor
struct SoulMechanismsScreen: View {
    @StateObject private var model: SoulMechanismsModel
    @ObservedObject private var bus = EngineBus.shared
    @Environment(\.palette) private var p
    @State private var advanced = false

    init(engine: EngineApi) {
        _model = StateObject(wrappedValue: SoulMechanismsModel(engine: engine))
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                autonomyCard
                recallCard
                huanqiCard
            }
            .padding(16)
        }
        .scrollDismissesKeyboard(.interactively)
        .background(p.surface0)
        .navigationTitle("灵魂机制")
        .navigationBarTitleDisplayMode(.inline)
        // 进页读一次；引擎重启（代数变了）整页重读
        .task(id: bus.generation) { await model.load() }
    }

    // —— 自主思考 ——

    private var idleBinding: Binding<UInt64> {
        Binding(
            get: { UInt64(model.autoDraft.idleThresholdMinutes) },
            set: { model.autoDraft.idleThresholdMinutes = UInt32(clamping: $0) }
        )
    }

    private var maxRunsBinding: Binding<UInt64> {
        Binding(
            get: { UInt64(model.autoDraft.maxRunsPerDay) },
            set: { model.autoDraft.maxRunsPerDay = UInt32(clamping: $0) }
        )
    }

    private var quietOn: Binding<Bool> {
        Binding(
            get: { model.autoDraft.quietHours != nil },
            set: { on in
                model.autoDraft.quietHours = on ? (model.autoSaved?.quietHours ?? QuietWindow(start: 23, end: 7)) : nil
            }
        )
    }

    private var quietStart: Binding<UInt8> {
        Binding(
            get: { model.autoDraft.quietHours?.start ?? 23 },
            set: { v in model.autoDraft.quietHours?.start = v }
        )
    }

    private var quietEnd: Binding<UInt8> {
        Binding(
            get: { model.autoDraft.quietHours?.end ?? 7 },
            set: { v in model.autoDraft.quietHours?.end = v }
        )
    }

    private func hourPicker(_ title: String, _ selection: Binding<UInt8>, id: String) -> some View {
        Picker(title, selection: selection) {
            ForEach(0..<24, id: \.self) { h in
                Text("\(h) 点").tag(UInt8(h))
            }
        }
        .pickerStyle(.menu)
        .accessibilityIdentifier(id)
    }

    private var autonomyCard: some View {
        SoulCard {
            SysCardTitle(text: "自主思考（后台定时，默认关闭）")
            if model.autoSaved == nil {
                ProgressView()
            } else {
                SettingToggleRow(
                    title: "打开",
                    detail: "你走开一阵以后，它自己想一想，需要时主动找你",
                    isOn: $model.autoDraft.enabled,
                    id: "autonomy_switch"
                )
                SysNumberRow(
                    title: "静默多少分钟算人不在",
                    value: idleBinding,
                    id: "autonomy_idle",
                    maxDigits: 4,
                    hint: "1～1440；刚打开时先等 \(model.autoDraft.warmupMinutes) 分钟预热",
                    error: model.autoProblem("idleThresholdMinutes")
                )
                SysNumberRow(
                    title: "每天最多自己动几次",
                    value: maxRunsBinding,
                    id: "autonomy_max_runs",
                    maxDigits: 2,
                    hint: "1～96",
                    error: model.autoProblem("maxRunsPerDay")
                )
                quietRows
                autonomyActions
                autonomyStatusView
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("autonomy_card")
    }

    @ViewBuilder
    private var quietRows: some View {
        SettingToggleRow(
            title: "安静时段",
            detail: "这段时间里不主动找你；可以跨午夜（如 23 点到 7 点）",
            isOn: quietOn,
            id: "autonomy_quiet"
        )
        if model.autoDraft.quietHours != nil {
            HStack(spacing: 8) {
                Text("从")
                    .font(.subheadline)
                    .foregroundStyle(p.textSecondary)
                hourPicker("开始", quietStart, id: "autonomy_quiet_start")
                Text("到")
                    .font(.subheadline)
                    .foregroundStyle(p.textSecondary)
                hourPicker("结束", quietEnd, id: "autonomy_quiet_end")
                Spacer()
            }
        }
        if let e = model.autoProblem("quietHours") {
            Text(e)
                .font(.caption)
                .foregroundStyle(p.err)
        }
    }

    @ViewBuilder
    private var autonomyActions: some View {
        Button(model.autoSaving ? "正在保存…" : "保存") { model.saveAutonomy() }
            .buttonStyle(.borderedProminent)
            .disabled(!model.autoDirty || model.autoSaving)
            .accessibilityIdentifier("autonomy_save")
        if let n = model.autoNotice {
            Text(n)
                .font(.caption)
                .foregroundStyle(p.textSecondary)
                .accessibilityIdentifier("autonomy_notice")
        }
        if let f = model.autoField, f.field != "idleThresholdMinutes", f.field != "maxRunsPerDay", f.field != "quietHours" {
            Text("\(f.field)：\(f.message)")
                .font(.caption)
                .foregroundStyle(p.err)
        }
        ErrorLine(text: model.autoError) { model.autoError = nil }
    }

    /// 现在会不会主动找你、为什么。
    @ViewBuilder
    private var autonomyStatusView: some View {
        if let st = model.autoStatus {
            VStack(alignment: .leading, spacing: 3) {
                Divider()
                Text("现在会不会主动找你")
                    .font(.subheadline.bold())
                    .foregroundStyle(p.textPrimary)
                if let human = soulAutonomyDecisionText(st.decision) {
                    Text(human)
                        .font(.footnote)
                        .foregroundStyle(st.decision == "READY" ? p.ok : p.textPrimary)
                        .accessibilityIdentifier("autonomy_status")
                    if !st.reason.isEmpty && st.reason != human {
                        Text(st.reason)
                            .font(.caption)
                            .foregroundStyle(p.textMuted)
                    }
                } else {
                    Text(st.reason)
                        .font(.footnote)
                        .foregroundStyle(p.textPrimary)
                        .accessibilityIdentifier("autonomy_status")
                }
                Text("今天动了 \(st.runsToday) 次，每天最多 \(st.dailyBudget) 次")
                    .font(.caption)
                    .foregroundStyle(p.textSecondary)
                    .accessibilityIdentifier("autonomy_runs")
                Text("最近一次尝试：" + (st.lastAttemptAt.map { SysTime.text($0) } ?? "还没有"))
                    .font(.caption)
                    .foregroundStyle(p.textSecondary)
                Text("最近一次成功：" + (st.lastSuccessAt.map { SysTime.text($0) } ?? "还没有"))
                    .font(.caption)
                    .foregroundStyle(p.textSecondary)
                Text("iOS 上自主靠系统的后台刷新：只能给一个「最早不早于」的时间，实际可能晚几个小时；每次只有约 30 秒，一轮跑不完会停下，下次再说。")
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
            }
        }
    }

    // —— 主动想起 ——

    private var recallBinding: Binding<Bool> {
        Binding(
            get: { model.recallOn },
            set: { model.setRecall($0) }
        )
    }

    private var recallCard: some View {
        SoulCard {
            SysCardTitle(text: "主动想起")
            if let h = model.huanqiSaved {
                HStack(alignment: .top, spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("聊着聊着想起旧事")
                            .font(.body)
                            .foregroundStyle(p.textPrimary)
                        Text("你每说一句，先拿这句话查一遍记忆。同一个话题聊满 \(h.recallDwellTurns) 轮、又找到足够贴近的一条，就把它带进这一轮的上下文；对话页上会出现一条线索，点开能看原文。每轮最多想起一条，同一条 \(h.recallCooldownTurns) 轮内不再提。")
                            .font(.caption)
                            .foregroundStyle(p.textMuted)
                    }
                    Spacer(minLength: 0)
                    Toggle("主动想起", isOn: recallBinding)
                        .labelsHidden()
                        .disabled(model.recallPending != nil || model.huanqiSaving)
                        .accessibilityIdentifier("recall_switch")
                }
                Text("想起的那条会随这一轮一起发给模型服务。")
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
                if let n = model.recallNotice {
                    Text(n)
                        .font(.caption)
                        .foregroundStyle(p.textSecondary)
                        .accessibilityIdentifier("recall_notice")
                }
                ErrorLine(text: model.recallError) { model.recallError = nil }
            } else {
                ProgressView()
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("recall_card")
    }

    // —— 换气与上下文压缩 ——

    private var contextMaxBinding: Binding<UInt64> {
        Binding(
            get: { model.huanqiDraft.contextMaxTokens },
            set: { model.huanqiDraft.contextMaxTokens = $0 }
        )
    }

    private var keepTailBinding: Binding<UInt64> {
        Binding(
            get: { UInt64(model.huanqiDraft.keepTailFrames) },
            set: { model.huanqiDraft.keepTailFrames = UInt32(clamping: $0) }
        )
    }

    /// 比例滑块：显示百分比，步长 1%（同安卓 HuanqiCard.Ratio）。
    private func ratioRow(_ label: String, _ value: Binding<Double>, _ range: ClosedRange<Double>, field: String) -> some View {
        let problem = model.huanqiProblem(field)
        return VStack(alignment: .leading, spacing: 2) {
            Text("\(label)：\(Int((value.wrappedValue * 100).rounded()))%")
                .font(.caption)
                .foregroundStyle(problem == nil ? p.textSecondary : p.err)
            Slider(
                value: Binding(
                    get: { value.wrappedValue },
                    set: { value.wrappedValue = ($0 * 100).rounded() / 100 }
                ),
                in: range
            )
            .accessibilityIdentifier("huanqi_\(field)")
            if let e = problem {
                Text(e)
                    .font(.caption2)
                    .foregroundStyle(p.err)
            }
        }
    }

    private var huanqiCard: some View {
        SoulCard {
            SysCardTitle(text: "换气与上下文压缩")
            if model.huanqiSaved == nil {
                ProgressView()
            } else {
                huanqiBasics
                Button(advanced ? "收起高级微调" : "高级微调") { advanced.toggle() }
                    .font(.footnote)
                    .accessibilityIdentifier("huanqi_advanced")
                if advanced {
                    huanqiAdvanced
                }
                huanqiActions
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("huanqi_card")
    }

    @ViewBuilder
    private var huanqiBasics: some View {
        SettingToggleRow(
            title: "回合中自动换气",
            detail: "水位到了自动压缩，上下文超长时自愈",
            isOn: $model.huanqiDraft.autoCompact,
            id: "huanqi_auto"
        )
        SettingToggleRow(
            title: "过往回合工具结果折叠",
            detail: "旧回合的工具结果只给模型摘要和门牌，要原文时它会自己回读；对话记录不变",
            isOn: $model.huanqiDraft.turnFold,
            id: "huanqi_fold"
        )
        SettingToggleRow(
            title: "过程熔断",
            detail: "思考里出现大段复读时当场掐断这一步",
            isOn: $model.huanqiDraft.processGuard,
            id: "huanqi_guard"
        )
        // 行为监督（H-01，FFI 19 §1.19 C）：阈值用内核默认，不开放
        SettingToggleRow(
            title: "行为监督",
            detail: "反复出错或一直没有进展时，提醒模型换个做法；提醒次数有上限",
            isOn: $model.huanqiDraft.watchdogEnabled,
            id: "huanqi_watchdog"
        )
        SysNumberRow(
            title: "上下文上限（token）",
            value: contextMaxBinding,
            id: "huanqi_max",
            maxDigits: 7,
            hint: "2000～1000000；填 0 只按模型窗口算",
            error: model.huanqiProblem("contextMaxTokens")
        )
    }

    @ViewBuilder
    private var huanqiAdvanced: some View {
        ratioRow("温和水位", $model.huanqiDraft.watermarkWarn, 0.10...1.50, field: "watermarkWarn")
        ratioRow("预警水位", $model.huanqiDraft.watermarkAlert, 0.10...1.50, field: "watermarkAlert")
        ratioRow("紧急水位", $model.huanqiDraft.watermarkEmergency, 0.10...1.50, field: "watermarkEmergency")
        Text("三档水位后一档要比前一档至少高 5%。")
            .font(.caption2)
            .foregroundStyle(p.textMuted)
        ratioRow("自动压缩触发线（估算 ÷ 每步预算）", $model.huanqiDraft.compactWatermark, 0.30...0.98, field: "compactWatermark")
        ratioRow("每次压掉的比例", $model.huanqiDraft.compactRatio, 0.20...0.85, field: "compactRatio")
        SysNumberRow(
            title: "压缩时原样保留的最近帧数",
            value: keepTailBinding,
            id: "huanqi_tail",
            maxDigits: 2,
            hint: "2～60",
            error: model.huanqiProblem("keepTailFrames")
        )
    }

    /// 「高级微调」里的字段：展开时错误落在那一项下面。
    private static let advancedFields: Set<String> = [
        "watermarkWarn", "watermarkAlert", "watermarkEmergency",
        "compactWatermark", "compactRatio", "keepTailFrames",
    ]

    /// 引擎点名的字段这会儿没有在对应那一项下面显示（高级微调收着，或者是卡上管不到的字段）：在按钮上面说一声。
    private var unshownHuanqiProblem: SoulFieldProblem? {
        guard let f = model.huanqiField else { return nil }
        if f.field == "contextMaxTokens" { return nil }
        if advanced && Self.advancedFields.contains(f.field) { return nil }
        return f
    }

    @ViewBuilder
    private var huanqiActions: some View {
        if let f = unshownHuanqiProblem {
            Text("\(f.field)：\(f.message)")
                .font(.caption)
                .foregroundStyle(p.err)
                .accessibilityIdentifier("huanqi_field_error")
        }
        HStack(spacing: 12) {
            Button(model.huanqiSaving ? "正在保存…" : "保存生效") { model.saveHuanqi() }
                .buttonStyle(.borderedProminent)
                .disabled(!model.huanqiDirty || model.huanqiSaving || model.recallPending != nil)
                .accessibilityIdentifier("huanqi_save")
            Button("恢复推荐默认") { model.restoreCardDefaults() }
                .buttonStyle(.bordered)
                .disabled(model.cardAtDefaults)
                .accessibilityIdentifier("huanqi_defaults")
        }
        if let n = model.huanqiNotice {
            Text(n)
                .font(.caption)
                .foregroundStyle(p.textSecondary)
                .accessibilityIdentifier("huanqi_notice")
        }
        ErrorLine(text: model.huanqiError) { model.huanqiError = nil }
    }
}
