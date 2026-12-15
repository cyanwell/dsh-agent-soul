import SwiftUI

/*
 * FFI 20（UI-CONTRACT §1.20）的 iOS 界面，照安卓 f56054d5 和聚焦弹层：
 * - FocusSheet（A）：肺活量条展开后「聚焦 · 目标和约束」；
 * - BlindspotsView（B）：记忆页第三个分段「盲区」，我不确定的事；
 * - CompileManifestsSheet（D）：肺活量条展开后「这一步怎么拼的」（iOS 没有单独的体征页）；
 * - RemoteSyncIntervalSection（E）：远程连接页高级区「定时同步」。
 * 文字规则在 Ffi20Text，单测 AgentSoulTests/Ffi20/Ffi20TextTests。
 */

enum Ffi20Text {
    static func focusSource(_ s: String) -> String {
        switch s {
        case "auto": return "自动"
        case "manual": return "手写"
        case "hard_constraint": return "硬约束"
        case "high_surprise": return "意外发现"
        default: return s
        }
    }

    static func focusStep(_ s: String) -> String {
        switch s {
        case "pending": return "还没开始"
        case "running": return "进行中"
        case "done": return "完成了"
        default: return s
        }
    }

    /// 置顶失败的说法（§1.20 A 的错误码）。
    static func focusError(_ error: Error) -> String {
        if let e = error as? EngineError {
            switch e.code {
            case "FOCUS_PIN_LIMIT": return "便签最多 8 条：先删掉一条"
            case "FOCUS_PIN_BUDGET": return "置顶的内容合计超过 600 token 了：先取消一些置顶，或者写短一点"
            default:
                if e.field == "path" { return "这个文件路径不能置顶" }
                if e.field == "text" { return "还没有目标：先写一个目标再置顶" }
                return e.message
            }
        }
        return describeError(error)
    }

    /// 定时同步：0 或 10..3600 才合法；不合法返回 nil（不悄悄夹值）。
    static func parseSyncSecs(_ raw: String) -> UInt32? {
        guard let n = UInt32(raw.trimmingCharacters(in: .whitespaces)) else { return nil }
        return n == 0 || (10...3600).contains(n) ? n : nil
    }

    static func syncLabel(_ secs: UInt32) -> String {
        if secs == 0 { return "关掉了（只在连上、切会话时同步）" }
        if secs >= 60 && secs % 60 == 0 { return "每 \(secs / 60) 分钟" }
        return "每 \(secs) 秒"
    }

    /// 编译清单堆叠条每段的比例：分母取预算和合计里大的那个；全 0 给空。
    static func fractions(_ segs: [UInt64], budget: UInt64) -> [Double] {
        let total = segs.reduce(0, +)
        let denom = max(total, budget)
        if denom == 0 { return [] }
        return segs.map { Double($0) / Double(denom) }
    }

    static let segmentNames = ["固定核心", "聚焦态", "编译记忆", "热对话", "当前输入"]

    static func segments(_ m: CompileStep) -> [UInt64] {
        [m.staticCore, m.focusState, m.compiledMemory, m.hotDialog, m.currentInput]
    }

    /// 按回合分组：anchorSeq 相同的连在一起；没有 anchorSeq 的各自一组。
    static func groupByTurn(_ list: [CompileStep]) -> [[CompileStep]] {
        var out: [[CompileStep]] = []
        for m in list {
            if let a = m.anchorSeq, let last = out.last, last.first?.anchorSeq == a {
                out[out.count - 1].append(m)
            } else {
                out.append([m])
            }
        }
        return out
    }

    static func tokens(_ n: UInt64) -> String { TimelineText.compactNum(Int64(clamping: n)) }
}

// MARK: - A 聚焦

@MainActor
struct FocusSheet: View {
    @Environment(\.palette) private var p
    @Environment(\.dismiss) private var dismiss
    let engine: EngineApi
    let sessionId: String
    @State private var state: FocusInfo? = nil
    @State private var error: String? = nil
    @State private var goalText = ""
    @State private var editingGoal = false
    @State private var newConstraint = ""
    @State private var newNote = ""

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Text("这一段放在每一步上下文的最前面，帮它记住在做什么、有什么不能碰。置顶的不会被挤掉。")
                        .font(.footnote).foregroundColor(p.textSecondary)
                    if let e = error {
                        Text(e).font(.footnote).foregroundColor(p.err).accessibilityIdentifier("focus_error")
                    }
                }
                if let s = state {
                    goalSection(s)
                    constraintSection(s)
                    if !s.activeFiles.isEmpty { fileSection(s) }
                    noteSection(s)
                    Section {
                        Text((s.renderTokens > 0 ? "下一步这一段约 \(s.renderTokens) token。" : "下一步不放这一段（内容都是空的）。")
                            + (s.truncated ? "有没置顶的项因为预算被挤掉了。" : ""))
                            .font(.footnote.weight(.medium))
                        Text("改动从下一步起生效，正在跑的回合不受影响。").font(.caption2).foregroundColor(p.textMuted)
                    }
                } else {
                    Text("读取中…").font(.footnote).foregroundColor(p.textMuted)
                }
            }
            .navigationTitle("聚焦 · 目标和约束")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("关闭") { dismiss() } }
            }
            .task { await act { try await engine.focusState(sessionId: sessionId) } }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("focus_sheet")
    }

    private func act(_ block: () async throws -> FocusInfo) async {
        do {
            state = try await block()
            error = nil
        } catch {
            self.error = Ffi20Text.focusError(error)
        }
    }

    private func pin(_ r: FocusPinRequest) { Task { await act { try await engine.focusPin(sessionId: sessionId, r) } } }
    private func unpin(_ id: String) { Task { await act { try await engine.focusUnpin(sessionId: sessionId, pinId: id) } } }

    @ViewBuilder
    private func goalSection(_ s: FocusInfo) -> some View {
        Section("目标") {
            HStack {
                Text(s.goal?.text ?? "还没有目标")
                Spacer(minLength: 4)
                if let g = s.goal {
                    Text(Ffi20Text.focusSource(g.source) + (g.pinned ? " · 已置顶" : "")).font(.caption).foregroundColor(g.pinned ? p.ok : p.textMuted)
                }
            }
            .accessibilityIdentifier("focus_goal")
            if let g = s.goal, !g.pinned {
                Button("置顶当前目标") { pin(FocusPinRequest(kind: .goal)) }.accessibilityIdentifier("focus_goal_pin")
            }
            if let g = s.goal, g.pinned {
                Button("取消置顶") { unpin(g.pinId) }
            }
            Button(editingGoal ? "不改了" : "改写目标") {
                editingGoal.toggle()
                goalText = s.goal?.text ?? ""
            }
            .accessibilityIdentifier("focus_goal_edit")
            if editingGoal {
                TextField("目标（160 字以内）", text: $goalText)
                    .onChange(of: goalText) { v in if v.count > 160 { goalText = String(v.prefix(160)) } }
                Button("改写并置顶") {
                    editingGoal = false
                    pin(FocusPinRequest(kind: .goal, text: goalText.trimmingCharacters(in: .whitespacesAndNewlines)))
                }
                .disabled(goalText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                .accessibilityIdentifier("focus_goal_save")
            }
            if let st = s.currentStep {
                Text("当前步：\(st.title) · \(Ffi20Text.focusStep(st.status))（\(st.completed)/\(st.total)）").font(.caption).foregroundColor(p.textSecondary)
            }
        }
    }

    @ViewBuilder
    private func constraintSection(_ s: FocusInfo) -> some View {
        Section("约束") {
            if s.constraints.isEmpty { Text("还没有约束。").font(.footnote).foregroundColor(p.textMuted) }
            ForEach(Array(s.constraints.enumerated()), id: \.element.id) { i, c in
                Toggle(isOn: Binding(get: { c.pinned }, set: { on in
                    if on { pin(FocusPinRequest(kind: .constraint, id: c.pinId)) } else { unpin(c.pinId) }
                })) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(c.text).lineLimit(3)
                        Text(Ffi20Text.focusSource(c.source) + (c.reference.map { " · 出处 \($0)" } ?? "")).font(.caption2).foregroundColor(p.textMuted)
                    }
                }
                .accessibilityIdentifier("focus_constraint_\(i)")
            }
            HStack {
                TextField("新增一条约束", text: $newConstraint)
                    .onChange(of: newConstraint) { v in if v.count > 140 { newConstraint = String(v.prefix(140)) } }
                    .accessibilityIdentifier("focus_constraint_new")
                Button("加上") {
                    let t = newConstraint.trimmingCharacters(in: .whitespacesAndNewlines)
                    newConstraint = ""
                    pin(FocusPinRequest(kind: .constraint, text: t))
                }
                .disabled(newConstraint.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                .accessibilityIdentifier("focus_constraint_add")
            }
        }
    }

    @ViewBuilder
    private func fileSection(_ s: FocusInfo) -> some View {
        Section("活跃文件") {
            ForEach(Array(s.activeFiles.enumerated()), id: \.element.id) { i, f in
                Toggle(isOn: Binding(get: { f.pinned }, set: { on in
                    if on { pin(FocusPinRequest(kind: .file, path: f.path)) } else { unpin(f.pinId) }
                })) {
                    HStack {
                        Text(f.path).lineLimit(1).truncationMode(.middle)
                        Text(f.op == "write" ? "改过" : "读过").font(.caption2).foregroundColor(f.op == "write" ? p.warn : p.textMuted)
                    }
                }
                .accessibilityIdentifier("focus_file_\(i)")
            }
        }
    }

    @ViewBuilder
    private func noteSection(_ s: FocusInfo) -> some View {
        Section {
            ForEach(Array(s.notes.enumerated()), id: \.element.id) { i, n in
                HStack {
                    Text(n.text)
                    Spacer(minLength: 4)
                    Button("删除", role: .destructive) { unpin(n.pinId) }
                        .buttonStyle(.borderless)
                        .accessibilityIdentifier("focus_note_del_\(i)")
                }
                .accessibilityIdentifier("focus_note_\(i)")
            }
            if s.notes.count < 8 {
                HStack {
                    TextField("加一条便签（200 字以内）", text: $newNote)
                        .onChange(of: newNote) { v in if v.count > 200 { newNote = String(v.prefix(200)) } }
                        .accessibilityIdentifier("focus_note_new")
                    Button("加上") {
                        let t = newNote.trimmingCharacters(in: .whitespacesAndNewlines)
                        newNote = ""
                        pin(FocusPinRequest(kind: .note, text: t))
                    }
                    .disabled(newNote.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .accessibilityIdentifier("focus_note_add")
                }
            }
        } header: {
            Text("便签（已用 \(s.notes.count) / 8）")
        }
    }
}

// MARK: - B 盲区

@MainActor
struct BlindspotsView: View {
    @Environment(\.palette) private var p
    let engine: EngineApi
    let ledgerName: String
    @State private var summary: BlindspotSummary? = nil
    @State private var teaching: BlindspotItem? = nil
    @State private var teachText = ""
    @State private var showTeach = false
    @State private var note: String? = nil

    var body: some View {
        List {
            Section {
                Text("检索时拿不准、找不到的话题。告诉它一次（补一条记忆），以后再问到就能答上。")
                    .font(.footnote).foregroundColor(p.textSecondary)
                if let s = summary {
                    Text("还没解决 \(s.openCount) 个 · 已解决 \(s.resolvedCount) 个 · 共 \(s.totalCount) 个")
                        .accessibilityIdentifier("blindspots_counts")
                }
                if let n = note { Text(n).font(.footnote).foregroundColor(p.textSecondary) }
            }
            if let s = summary {
                if s.items.isEmpty { Text("目前没有拿不准的话题。").font(.footnote).foregroundColor(p.textMuted) }
                ForEach(Array(s.items.enumerated()), id: \.element.id) { i, b in
                    row(i, b)
                }
            }
        }
        .refreshable { await reload() }
        .task { await reload() }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("blindspots_page")
        .alert("补一条记忆", isPresented: $showTeach, presenting: teaching) { b in
            TextField("记下来的内容", text: $teachText).accessibilityIdentifier("blindspot_note")
            Button("写入并解决") { Task { await resolve(b.topic, teach: teachText) } }
                .accessibilityIdentifier("blindspot_save")
            Button("算了", role: .cancel) {}
        } message: { _ in
            Text("写进\(ledgerName)（事实），这个话题就标为解决，以后检索能找到它。")
        }
    }

    private func row(_ i: Int, _ b: BlindspotItem) -> some View {
        let open = b.status == "open"
        return VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(b.topic).font(.subheadline.weight(.semibold))
                Spacer(minLength: 4)
                Text(open ? "没解决" : "已解决").font(.caption).foregroundColor(open ? p.warn : p.ok)
            }
            Text("问到 \(b.abstainCount) 次 · 最近 \(String(b.lastAbstainAt.replacingOccurrences(of: "T", with: " ").prefix(16)))")
                .font(.caption2).foregroundColor(p.textMuted)
            if !b.lastReason.isEmpty { Text(b.lastReason).font(.caption).foregroundColor(p.textSecondary) }
            ForEach(b.samples, id: \.self) { s in Text("「\(s)」").font(.caption2).foregroundColor(p.textMuted) }
            if open {
                HStack(spacing: 16) {
                    Button("补一条记忆") {
                        teaching = b
                        teachText = "关于「\(b.topic)」："
                        showTeach = true
                    }
                    .buttonStyle(.borderless)
                    .accessibilityIdentifier("blindspot_teach_\(i)")
                    Button("已经说过了") { Task { await resolve(b.topic, teach: nil) } }
                        .buttonStyle(.borderless)
                        .accessibilityIdentifier("blindspot_resolve_\(i)")
                }
                .font(.footnote)
            } else if let at = b.resolvedAt {
                Text("解决于 \(String(at.replacingOccurrences(of: "T", with: " ").prefix(16)))" + (b.resolvedByPtr.map { " · 来自 \($0)" } ?? ""))
                    .font(.caption2).foregroundColor(p.textMuted)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("blindspot_\(i)")
    }

    private func reload() async {
        summary = await engine.blindspots(limit: 50)
    }

    /// teach 非空时先写一条账本 fact（写入者用最近的会话），拿门牌再解盲。
    private func resolve(_ topic: String, teach: String?) async {
        do {
            var ptr: String? = nil
            if let t = teach?.trimmingCharacters(in: .whitespacesAndNewlines), !t.isEmpty {
                // 写入者：最近更新的会话，没有就新建一个
                var writer = try await engine.listSessions().max(by: { $0.updatedAt < $1.updatedAt })?.id
                if writer == nil { writer = try await engine.createSession(title: nil).id }
                let row = try await engine.ledgerAppend(LedgerNote(entryType: "fact", text: t, actor: writer ?? ""))
                ptr = "墨:\(row.rowId)"
            }
            let r = try await engine.resolveBlindspot(topic: topic, sourcePtr: ptr)
            note = r == nil ? "这个话题已经不在列表里了" : (ptr != nil ? "记下了，以后问到「\(topic)」就能找到" : "已标为解决")
        } catch {
            note = describeError(error)
        }
        await reload()
    }
}

// MARK: - D 编译清单

@MainActor
struct CompileManifestsSheet: View {
    @Environment(\.palette) private var p
    @Environment(\.dismiss) private var dismiss
    let engine: EngineApi
    let sessionId: String
    @State private var list: [CompileStep]? = nil
    @State private var error: String? = nil

    private var colors: [Color] { [p.accentSecondary, p.accentHighlight, p.info, p.accentPrimary, p.warn] }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    HStack(spacing: 8) {
                        ForEach(0..<5, id: \.self) { i in
                            HStack(spacing: 3) {
                                RoundedRectangle(cornerRadius: 2).fill(colors[i]).frame(width: 8, height: 8)
                                Text(Ffi20Text.segmentNames[i]).font(.caption2)
                            }
                        }
                    }
                    if let e = error { Text(e).font(.footnote).foregroundColor(p.err) }
                }
                if let l = list {
                    if l.isEmpty { Text("这个会话还没有编译清单（说过话才有）。").font(.footnote).foregroundColor(p.textMuted) }
                    ForEach(Array(Ffi20Text.groupByTurn(l).enumerated()), id: \.offset) { _, turn in
                        Section(turn.first?.anchorSeq.map { "回合 · 从第 \($0) 帧起" } ?? "回合") {
                            ForEach(turn) { m in stepRow(m) }
                        }
                    }
                }
            }
            .navigationTitle("这一步的上下文怎么拼的")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("关闭") { dismiss() } } }
            .task {
                do {
                    list = try await engine.compileManifests(sessionId: sessionId, limit: 20)
                } catch {
                    self.error = describeError(error)
                    list = []
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("compile_card")
    }

    private func stepRow(_ m: CompileStep) -> some View {
        let fr = Ffi20Text.fractions(Ffi20Text.segments(m), budget: m.budget)
        return VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text("第 \(m.step) 步").font(.caption.weight(.semibold))
                Text("\(m.model) · \(Ffi20Text.tokens(m.total)) / \(Ffi20Text.tokens(m.budget))").font(.caption2.monospaced())
                Spacer(minLength: 4)
                if m.prefixStable {
                    Text("前缀稳定 \(Int(m.prefixMatchRatio * 100))%").font(.caption2).foregroundColor(p.ok)
                } else {
                    Text("前缀断开：" + (m.breakReason.map(ChatLungBar.breakLabel) ?? "原因不明")).font(.caption2).foregroundColor(p.warn)
                        .accessibilityIdentifier("compile_break_\(m.manifestId)")
                }
            }
            GeometryReader { geo in
                HStack(spacing: 0) {
                    ForEach(Array(fr.enumerated()), id: \.offset) { i, f in
                        colors[i].frame(width: geo.size.width * CGFloat(f))
                    }
                    Spacer(minLength: 0)
                }
            }
            .frame(height: 6)
            .background(p.surface2)
            .clipShape(Capsule())
            Text(extraLine(m)).font(.caption2).foregroundColor(p.textMuted)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("compile_step_\(m.manifestId)")
    }

    private func extraLine(_ m: CompileStep) -> String {
        var parts = ["缓存读 \(Ffi20Text.tokens(m.cacheReadTokens)) · 写 \(Ffi20Text.tokens(m.cacheWriteTokens))"]
        if m.trimmedRounds > 0 || m.trimmedMaterials > 0 { parts.append("裁掉 \(m.trimmedRounds) 轮、\(m.trimmedMaterials) 份材料") }
        if m.stepMaskedResults > 0 { parts.append("遮蔽 \(m.stepMaskedResults) 条，省 \(Ffi20Text.tokens(m.stepMaskSavedTokens))") }
        return parts.joined(separator: " · ")
    }
}

// MARK: - E 远程定时同步

@MainActor
struct RemoteSyncIntervalSection: View {
    @Environment(\.palette) private var p
    let engine: EngineApi
    @State private var current: UInt32? = nil
    @State private var custom = ""
    @State private var note: String? = nil

    private static let presets: [(UInt32, String)] = [(0, "关"), (30, "30 秒"), (60, "1 分钟"), (300, "5 分钟")]

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("定时同步").font(.subheadline.weight(.semibold))
            Text(current.map { "现在：\(Ffi20Text.syncLabel($0))" } ?? "读取中…").font(.caption).foregroundColor(p.textSecondary)
            HStack(spacing: 8) {
                ForEach(Self.presets, id: \.0) { secs, label in
                    Button(label) { set(secs) }
                        .buttonStyle(.bordered)
                        .tint(current == secs ? p.accentPrimary : p.textMuted)
                        .accessibilityIdentifier("remote_sync_\(secs)")
                }
            }
            HStack {
                TextField("自定义（秒，0 或 10～3600）", text: $custom)
                    .keyboardType(.numberPad)
                    .accessibilityIdentifier("remote_sync_custom")
                Button("用这个间隔") { if let s = Ffi20Text.parseSyncSecs(custom) { set(s) } }
                    .disabled(Ffi20Text.parseSyncSecs(custom) == nil)
                    .accessibilityIdentifier("remote_sync_save")
            }
            if let n = note { Text(n).font(.caption).foregroundColor(p.textSecondary) }
            Text("连着电脑时，每隔这么久补拉一次电脑那边的新消息；关掉就只在连上、切会话时同步。已连着时马上按新间隔重新计时。")
                .font(.caption2).foregroundColor(p.textMuted)
        }
        .task { current = await engine.remoteSyncInterval() }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("remote_sync")
    }

    private func set(_ secs: UInt32) {
        Task {
            do {
                try await engine.setRemoteSyncInterval(secs)
                current = secs
                custom = ""
                note = "定时同步：\(Ffi20Text.syncLabel(secs))"
            } catch {
                note = describeError(error)
            }
        }
    }
}
