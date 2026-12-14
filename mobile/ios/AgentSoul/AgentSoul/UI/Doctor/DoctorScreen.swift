import SwiftUI

// 设置 → 体检（G09；同安卓 Pages.kt DoctorScreen，加上 FFI 17 的六层和会话回看；UI-CONTRACT §1.7、§1.17 F）。
// - 进页先显示 lastDoctorReport()（心跳里也会体检；还没体检过或刚重启过是 nil）；快检 / 深检调 runDoctor。
// - 总判定、各状态计数（跳过不等于通过），每一项的状态、说明、证据。
// - 点 warn / error 的项调 diagnose(checkIds:)：说了什么、意味着什么、在哪、怎么修、去哪看。
// - 六层：layersStatus()，取自最近一次体检，体检完重读。
// - 会话回看：sessionDiagnose，默认最近更新的会话，可以按类型（绕圈 / 空转 / 重复 / 重影）筛；
//   点一条用 EchoOpenSheet 打开范围门牌（门牌原文照传）。
// - 体检和回看都只读，不写任何东西。引擎重启（EngineBus.generation 变了）整页重读。

/// 体检页弹出的抽屉：一项的诊断说明，或者会话回看的一段原文。
enum DoctorRoute: Identifiable {
    case diagnosis(CheckDiagnosis)
    case passage(String)

    var id: String {
        switch self {
        case let .diagnosis(d): return "diag|" + d.checkId
        case let .passage(ptr): return "ptr|" + ptr
        }
    }
}

@MainActor
final class DoctorModel: ObservableObject {
    let engine: EngineApi
    @Published var sheet: DoctorSheet? = nil
    /// 读过一次了（区分「还在读」和「还没体检过」）。
    @Published var loaded = false
    /// 正在跑的体检深度。
    @Published var running: DoctorDepth? = nil
    @Published var layers: [LayerHealth] = []
    /// 正在取诊断说明的体检项 id。
    @Published var diagnosingId: String? = nil
    @Published var route: DoctorRoute? = nil
    @Published var error: String? = nil

    // —— 会话回看 ——
    @Published var sessions: [SessionItem] = []
    /// nil = 最近更新的会话（交给引擎挑）。
    @Published var reviewSession: String? = nil
    /// nil = 全部类型。
    @Published var reviewKind: DiagnoseKind? = nil
    /// nil = 还没回看过（或者出错了）。
    @Published var findings: [SessionFinding]? = nil
    @Published var reviewing = false
    @Published var reviewError: String? = nil
    private var reviewTask: Task<Void, Never>? = nil

    init(engine: EngineApi) {
        self.engine = engine
    }

    /// 整页重读（进页、引擎重启后）。
    func load() async {
        sheet = await engine.lastDoctorReport()
        layers = await engine.layersStatus()
        loaded = true
        do {
            sessions = try await engine.listSessions().sorted { $0.updatedAt > $1.updatedAt }
        } catch {
            sessions = []
            self.error = describeError(error)
        }
        // 选中的会话没了（删了、换根了）就回到「最近更新的」
        if let s = reviewSession, !sessions.contains(where: { $0.id == s }) {
            reviewSession = nil
        }
        review()
    }

    /// 跑一次体检，跑完重读六层（六层取自最近一次体检）。
    func run(_ mode: DoctorDepth) {
        guard running == nil else { return }
        running = mode
        error = nil
        Task {
            sheet = await engine.runDoctor(mode)
            layers = await engine.layersStatus()
            running = nil
        }
    }

    /// 点 warn / error 的项：取诊断说明，弹抽屉。
    func diagnose(_ c: DoctorCheck) {
        guard diagnosingId == nil else { return }
        diagnosingId = c.id
        error = nil
        Task {
            let list = await engine.diagnose(checkIds: [c.id])
            if let d = list.first(where: { $0.checkId == c.id }) ?? list.first {
                route = .diagnosis(d)
            } else {
                error = "「\(c.label)」这一项没有诊断说明"
            }
            diagnosingId = nil
        }
    }

    /// 会话回看（换会话、换类型时重跑；上一趟没回来的作废）。
    func review() {
        reviewTask?.cancel()
        reviewError = nil
        guard !sessions.isEmpty else {
            findings = nil
            reviewing = false
            return
        }
        let sid = reviewSession
        let kind = reviewKind
        reviewing = true
        reviewTask = Task {
            do {
                let list = try await engine.sessionDiagnose(sessionId: sid, kind: kind, limit: 50)
                if Task.isCancelled { return }
                findings = list
            } catch {
                if Task.isCancelled { return }
                findings = nil
                reviewError = describeError(error)
            }
            reviewing = false
        }
    }

    func openFinding(_ f: SessionFinding) {
        route = .passage(f.ptr)
    }
}

/// 会话在选择器里的名字：标题（没有标题用 id 前 8 位），归档的标出来。
func doctorSessionName(_ s: SessionItem) -> String {
    let title = (s.title?.isEmpty == false ? s.title : nil) ?? "未命名会话 · \(s.id.prefix(8))"
    return s.archived ? title + "（归档）" : title
}

@MainActor
struct DoctorScreen: View {
    @EnvironmentObject private var app: AppModel
    @StateObject private var model: DoctorModel
    @ObservedObject private var bus = EngineBus.shared
    @Environment(\.palette) private var p

    init(engine: EngineApi) {
        _model = StateObject(wrappedValue: DoctorModel(engine: engine))
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                controls
                ErrorLine(text: model.error) { model.error = nil }
                reportCard
                layersCard
                reviewCard
            }
            .padding(16)
        }
        .background(p.surface0)
        .navigationTitle("体检")
        .navigationBarTitleDisplayMode(.inline)
        // 进页读一次；引擎重启（代数变了）整页重读
        .task(id: bus.generation) { await model.load() }
        .onChange(of: model.reviewSession) { _ in model.review() }
        .onChange(of: model.reviewKind) { _ in model.review() }
        .sheet(item: $model.route) { route in
            switch route {
            case let .diagnosis(d):
                DoctorDiagnosisSheet(diagnosis: d)
                    .soulThemed()
            case let .passage(ptr):
                EchoOpenSheet(pointer: ptr, onOpenSession: { sessionId, seq in
                    // 「到对话里看」：抽屉自己先收起；这里切到对话页，打开那个会话并跳到门牌指的那一帧
                    model.route = nil
                    ChatSessionJump.shared.open(sessionId: sessionId, seq: seq, app: app)
                })
                .environmentObject(app)
                .soulThemed()
            }
        }
    }

    // —— 快检 / 深检 ——

    private var controls: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 12) {
                Button(model.running == .fast ? "正在快检…" : "快检") { model.run(.fast) }
                    .buttonStyle(.borderedProminent)
                    .disabled(model.running != nil)
                    .accessibilityIdentifier("doctor_fast")
                Button(model.running == .deep ? "正在深检…" : "深检") { model.run(.deep) }
                    .buttonStyle(.bordered)
                    .disabled(model.running != nil)
                    .accessibilityIdentifier("doctor_deep")
            }
            Text("深检多几项抽样回取，慢一些。体检只读，不改任何东西。")
                .font(.caption)
                .foregroundStyle(p.textMuted)
        }
    }

    // —— 报告 ——

    private var reportCard: some View {
        SoulCard(accent: model.sheet.map { sysStatusColor($0.overall, p) }) {
            SysCardTitle(text: "体检报告")
            if let s = model.sheet {
                reportHeader(s)
                ForEach(s.checks) { c in
                    checkRow(c)
                }
            } else if model.loaded {
                Text("还没体检过（引擎刚打开或刚重启过）。点「快检」跑一次。")
                    .font(.footnote)
                    .foregroundStyle(p.textSecondary)
                    .accessibilityIdentifier("doctor_empty")
            } else {
                ProgressView()
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("doctor_report")
    }

    @ViewBuilder
    private func reportHeader(_ s: DoctorSheet) -> some View {
        Text("整体：\(sysStatusLabel(s.overall)) · \(s.mode == .deep ? "深检" : "快检") · \(s.ms) 毫秒")
            .font(.headline)
            .foregroundStyle(sysStatusColor(s.overall, p))
            .accessibilityIdentifier("doctor_overall")
        Text("通过 \(s.ok) · 注意 \(s.warn) · 出错 \(s.error) · 跳过 \(s.pending) · 信息 \(s.info)（跳过不等于通过）")
            .font(.caption)
            .foregroundStyle(p.textSecondary)
            .accessibilityIdentifier("doctor_counts")
        Text("体检时间：\(SysTime.text(s.at))")
            .font(.caption2)
            .foregroundStyle(p.textMuted)
        if s.warn + s.error > 0 {
            Text("点「注意」「出错」的项看诊断说明。")
                .font(.caption2)
                .foregroundStyle(p.textMuted)
        }
        Divider()
    }

    /// 一项体检：状态点、名字（id）、状态、说明、证据；warn / error 可以点开诊断。
    @ViewBuilder
    private func checkRow(_ c: DoctorCheck) -> some View {
        let tappable = c.status == "warn" || c.status == "error"
        if tappable {
            Button { model.diagnose(c) } label: {
                checkBody(c, tappable: true)
            }
            .buttonStyle(.plain)
            .disabled(model.diagnosingId != nil)
            .accessibilityIdentifier("doctor_check_\(c.id)")
        } else {
            checkBody(c, tappable: false)
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("doctor_check_\(c.id)")
        }
    }

    private func checkBody(_ c: DoctorCheck, tappable: Bool) -> some View {
        let color = sysStatusColor(c.status, p)
        return HStack(alignment: .top, spacing: 10) {
            Circle()
                .fill(color)
                .frame(width: 8, height: 8)
                .padding(.top, 6)
            VStack(alignment: .leading, spacing: 2) {
                HStack(alignment: .firstTextBaseline) {
                    Text("\(c.label)（\(c.id)）")
                        .font(.subheadline)
                        .foregroundStyle(p.textPrimary)
                    if c.deep {
                        SysBadge(text: "深检项", color: p.info)
                    }
                    Spacer(minLength: 4)
                    Text(sysStatusLabel(c.status))
                        .font(.caption)
                        .foregroundStyle(color)
                }
                if !c.detail.isEmpty {
                    Text(c.detail)
                        .font(.caption)
                        .foregroundStyle(p.textSecondary)
                }
                ForEach(Array(c.evidence.enumerated()), id: \.offset) { _, e in
                    Text("· " + e)
                        .font(.caption2)
                        .foregroundStyle(p.textMuted)
                }
                if tappable {
                    Text(model.diagnosingId == c.id ? "正在取诊断说明…" : "看诊断说明 ›")
                        .font(.caption)
                        .foregroundStyle(p.accentPrimary)
                }
            }
        }
        .padding(.vertical, 4)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }

    // —— 六层 ——

    private var layersCard: some View {
        SoulCard {
            SysCardTitle(text: "六层")
            Text("每一层管一种稀缺资源。健康状况取自最近一次体检，一层里取最差的那项；没体检过是「跳过」。")
                .font(.caption)
                .foregroundStyle(p.textMuted)
            if model.layers.isEmpty && model.loaded {
                Text("还没有六层的数据。")
                    .font(.caption)
                    .foregroundStyle(p.textSecondary)
            }
            ForEach(model.layers) { l in
                layerRow(l)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("doctor_layers")
    }

    private func layerRow(_ l: LayerHealth) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(alignment: .firstTextBaseline) {
                Text(l.name)
                    .font(.subheadline)
                    .foregroundStyle(p.textPrimary)
                Spacer(minLength: 4)
                SysBadge(text: sysStatusLabel(l.health), color: sysStatusColor(l.health, p))
            }
            Text(l.summary)
                .font(.caption)
                .foregroundStyle(p.textSecondary)
            if !l.checks.isEmpty {
                Text("体检项：" + l.checks.joined(separator: "、"))
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
            }
            if !l.authority.isEmpty {
                Text("权威源：" + l.authority.joined(separator: "、"))
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
            }
        }
        .padding(.vertical, 3)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("doctor_layer_\(l.id)")
    }

    // —— 会话回看 ——

    private var reviewCard: some View {
        SoulCard {
            SysCardTitle(text: "会话回看")
            Text("找绕圈、空转、重复、重影。找出来的是「值得看一眼的段落」，不是判决；只读，不改任何东西。")
                .font(.caption)
                .foregroundStyle(p.textMuted)
            if model.sessions.isEmpty {
                if model.loaded {
                    Text("还没有会话可以回看。")
                        .font(.footnote)
                        .foregroundStyle(p.textSecondary)
                        .accessibilityIdentifier("doctor_review_none")
                }
            } else {
                reviewFilters
                reviewResults
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("doctor_review")
    }

    @ViewBuilder
    private var reviewFilters: some View {
        HStack {
            Text("会话")
                .font(.subheadline)
                .foregroundStyle(p.textSecondary)
            Spacer()
            Picker("会话", selection: $model.reviewSession) {
                Text("最近更新的会话").tag(String?.none)
                ForEach(model.sessions) { s in
                    Text(doctorSessionName(s)).tag(Optional(s.id))
                }
            }
            .pickerStyle(.menu)
            .accessibilityIdentifier("doctor_review_session")
        }
        Picker("类型", selection: $model.reviewKind) {
            Text("全部").tag(DiagnoseKind?.none)
            ForEach(DiagnoseKind.allCases, id: \.self) { k in
                Text(k.label).tag(Optional(k))
            }
        }
        .pickerStyle(.segmented)
        .accessibilityIdentifier("doctor_review_kind")
    }

    @ViewBuilder
    private var reviewResults: some View {
        if model.reviewing {
            HStack(spacing: 8) {
                ProgressView()
                Text("正在回看…")
                    .font(.caption)
                    .foregroundStyle(p.textSecondary)
            }
        }
        if let e = model.reviewError {
            Text(e)
                .font(.caption)
                .foregroundStyle(p.err)
                .accessibilityIdentifier("doctor_review_error")
        }
        if let list = model.findings, !model.reviewing {
            if list.isEmpty {
                Text(model.reviewKind == nil ? "没找到可疑的段落。" : "没找到「\(model.reviewKind?.label ?? "")」这一类的段落。")
                    .font(.footnote)
                    .foregroundStyle(p.textSecondary)
                    .accessibilityIdentifier("doctor_findings_empty")
            } else {
                Text("找到 \(list.count) 处，按影响大小排；点开看原文。")
                    .font(.caption)
                    .foregroundStyle(p.textSecondary)
                    .accessibilityIdentifier("doctor_findings_count")
                ForEach(Array(list.enumerated()), id: \.element.id) { i, f in
                    findingRow(f, index: i)
                }
            }
        }
    }

    private func findingRow(_ f: SessionFinding, index: Int) -> some View {
        Button { model.openFinding(f) } label: {
            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    SysBadge(text: f.kind.label, color: f.alive == true ? p.err : p.warn)
                    Text("第 \(f.fromSeq)–\(f.toSeq) 帧 · 涉及 \(f.count) 次")
                        .font(.caption)
                        .foregroundStyle(p.textSecondary)
                    Spacer(minLength: 0)
                }
                Text(f.summary)
                    .font(.footnote)
                    .foregroundStyle(p.textPrimary)
                if let s = f.sample, !s.isEmpty {
                    Text(s)
                        .font(.caption.monospaced())
                        .foregroundStyle(p.textMuted)
                        .lineLimit(2)
                }
                if f.alive == true {
                    Text("最近 30 分钟内还在发生")
                        .font(.caption)
                        .foregroundStyle(p.err)
                }
                Text("看原文 ›")
                    .font(.caption)
                    .foregroundStyle(p.accentPrimary)
            }
            .padding(.vertical, 4)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("doctor_finding_\(index)")
    }
}

/// 一项体检的诊断说明（同安卓 DoctorScreen 的诊断框）：说了什么、意味着什么、在哪、怎么修、去哪看。
struct DoctorDiagnosisSheet: View {
    let diagnosis: CheckDiagnosis
    @Environment(\.dismiss) private var dismiss
    @Environment(\.palette) private var p

    private func block(_ title: String, _ text: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title)
                .font(.subheadline.bold())
                .foregroundStyle(p.textSecondary)
            Text(text)
                .font(.body)
                .foregroundStyle(p.textPrimary)
                .textSelection(.enabled)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    block("说了什么", diagnosis.says)
                    block("意味着什么", diagnosis.means)
                    if !diagnosis.locations.isEmpty {
                        block("在哪里", diagnosis.locations.joined(separator: "\n"))
                    }
                    block("怎么修", diagnosis.fix)
                    block("去哪看", diagnosis.lookAt)
                }
                .padding(16)
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("doctor_diagnosis")
            }
            .background(p.surface0)
            .navigationTitle("诊断：\(diagnosis.checkId)")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("好") { dismiss() }
                        .accessibilityIdentifier("doctor_diagnosis_done")
                }
            }
        }
        .presentationDetents([.medium, .large])
    }
}
