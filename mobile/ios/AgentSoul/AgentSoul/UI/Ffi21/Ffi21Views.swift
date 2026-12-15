import SwiftUI

/*
 * FFI 21（UI-CONTRACT §1.21）的 iOS 界面，照安卓 feat/ffi21-ui：
 * - HygieneView（A）：记忆页第四个分段「整理」，扫描 → 确认后隔离 → 已隔离的逐条 / 全部恢复；
 * - PersonalitySection（B）：灵境页「性格」，五档气质预设和当前情绪；舞台底色在 Stage/Logic/EmotionTint.swift；
 * - 审批原因（C）在 ChatScreen 的审批提示里。检索结果的「别再用这条」在 EchoSearchScreen。
 */

enum Ffi21Text {
    static func hygieneKind(_ k: String) -> String {
        switch k {
        case "injection": return "系统注入"
        case "secondhand_transcript": return "二手转录"
        case "duplicate_ledger": return "重复的旧记录"
        case "manual": return "手动隔离"
        default: return k
        }
    }

    /// 净化以后核对：实际新隔离的和扫描时看到的不一样，给一句说明；一样给 nil。
    static func purifyMismatch(expected: Int, added: Int) -> String? {
        if added == expected { return nil }
        if added < expected { return "扫描时看到 \(expected) 条，这次实际隔离了 \(added) 条：有的已经隔离过，或者扫描以后又有变化。" }
        return "扫描时看到 \(expected) 条，这次实际隔离了 \(added) 条：扫描以后又多了一些。"
    }
}

// MARK: - A 整理记忆

@MainActor
struct HygieneView: View {
    @Environment(\.palette) private var p
    let engine: EngineApi
    @State private var scan: HygieneScanInfo? = nil
    @State private var entries: [HygieneEntryItem] = []
    @State private var scanning = false
    @State private var confirm = false
    @State private var note: String? = nil

    var body: some View {
        List {
            Section {
                Text("把检索里的杂音收起来：系统注入的文字、从别处转来的聊天记录、账本里重复的旧副本。只是检索不再用它们，原话一个字不删，随时能恢复。")
                    .font(.footnote).foregroundColor(p.textSecondary)
                Button(scanning ? "扫描中…" : "扫描") { Task { await runScan() } }
                    .disabled(scanning)
                    .accessibilityIdentifier("hygiene_scan")
                if let n = note { Text(n).font(.footnote).foregroundColor(p.textSecondary) }
            }
            if let s = scan {
                Section("这次扫出来的（看了 \(s.scannedUnits) 条）") {
                    Text("系统注入 \(s.findings.injection) · 二手转录 \(s.findings.secondhandTranscript) · 重复的旧记录 \(s.findings.duplicateLedger)")
                        .accessibilityIdentifier("hygiene_findings")
                    if s.nextCursor != nil { Text("还没扫完：这一页先看到这么多。").font(.caption2).foregroundColor(p.textMuted) }
                    ForEach(Array(s.samples.enumerated()), id: \.element.id) { i, x in
                        VStack(alignment: .leading, spacing: 2) {
                            Text("\(Ffi21Text.hygieneKind(x.kind)) · \(x.pointer)").font(.caption2).foregroundColor(p.warn)
                            Text(x.preview).font(.caption)
                            Text(x.reason).font(.caption2).foregroundColor(p.textMuted)
                        }
                        .accessibilityIdentifier("hygiene_sample_\(i)")
                    }
                    if s.findings.scanned > 0 {
                        Button("隔离这 \(s.findings.scanned) 条") { confirm = true }
                            .accessibilityIdentifier("hygiene_purify")
                    } else {
                        Text("没有要整理的。").font(.footnote).foregroundColor(p.textMuted)
                    }
                }
            }
            Section {
                if entries.isEmpty { Text("还没有隔离的条目。").font(.footnote).foregroundColor(p.textMuted) }
                ForEach(Array(entries.enumerated()), id: \.element.id) { i, x in
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("\(Ffi21Text.hygieneKind(x.kind)) · \(x.pointer)").font(.caption2).foregroundColor(p.textSecondary)
                            Text(x.reason).font(.caption2).foregroundColor(p.textMuted)
                        }
                        Spacer(minLength: 4)
                        Button("恢复") { Task { await restore([x.pointer], all: false) } }
                            .buttonStyle(.borderless)
                            .accessibilityIdentifier("hygiene_restore_\(i)")
                    }
                    .accessibilityIdentifier("hygiene_entry_\(i)")
                }
            } header: {
                HStack {
                    Text("已隔离（\(entries.count)）")
                    Spacer()
                    if !entries.isEmpty {
                        Button("全部恢复") { Task { await restore([], all: true) } }
                            .font(.caption)
                            .accessibilityIdentifier("hygiene_restore_all")
                    }
                }
            }
        }
        .task { entries = await engine.hygieneQuarantined(limit: 100) }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("hygiene_page")
        .alert("隔离这 \(scan?.findings.scanned ?? 0) 条？", isPresented: $confirm) {
            Button("隔离") { Task { await purify() } }
                .accessibilityIdentifier("hygiene_purify_ok")
            Button("算了", role: .cancel) {}
        } message: {
            Text("只是检索、主动想起、模型查资料时不再用它们；原话一个字不删。隔离以后在下面的列表里随时能恢复。")
        }
    }

    private func runScan() async {
        scanning = true
        scan = await engine.hygieneScan(limit: 5000)
        entries = await engine.hygieneQuarantined(limit: 100)
        scanning = false
    }

    private func purify() async {
        let expected = scan?.findings.scanned ?? 0
        do {
            let added = Int(try await engine.hygienePurify(limit: 500))
            note = Ffi21Text.purifyMismatch(expected: expected, added: added) ?? "已隔离 \(added) 条，原话都还在，随时可以恢复"
        } catch {
            note = describeError(error)
        }
        await runScan()
    }

    private func restore(_ pointers: [String], all: Bool) async {
        do {
            let n = try await engine.hygieneRestore(pointers: pointers, all: all)
            note = "恢复了 \(n) 条"
        } catch {
            note = describeError(error)
        }
        entries = await engine.hygieneQuarantined(limit: 100)
    }
}

// MARK: - B 性格

@MainActor
struct PersonalitySection: View {
    @Environment(\.palette) private var p
    let engine: EngineApi
    @State private var emotion: EmotionInfo? = nil
    @State private var presets: [EmotionPresetItem] = []

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("性格").font(.headline).foregroundColor(p.textPrimary)
            if let e = emotion {
                Text("现在：\(e.dominantLabel) · 愉悦 \(String(format: "%.2f", e.valence)) · 激活 \(String(format: "%.2f", e.arousal))")
                    .font(.caption).foregroundColor(p.textSecondary)
            }
            HStack(spacing: 8) {
                ForEach(presets) { pr in
                    Button(pr.label) { Task { await pick(pr.code) } }
                        .buttonStyle(.bordered)
                        .tint(pr.current ? p.accentPrimary : p.textMuted)
                        .accessibilityIdentifier("stage_preset_\(pr.code)")
                }
            }
            if let cur = presets.first(where: { $0.current }) {
                Text(cur.description).font(.caption2).foregroundColor(p.textMuted)
            }
            Text("性格决定它的情绪起伏多快、多明显；灵境的笑意和红晕会带上一点当前情绪的底色。")
                .font(.caption2).foregroundColor(p.textMuted)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .background(RoundedRectangle(cornerRadius: p.cardRadius).fill(p.surface1))
        .task { await reload() }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("stage_personality")
    }

    /// 打开灵境页时拉一次（不轮询），顺手更新舞台底色。
    private func reload() async {
        emotion = await engine.emotionState()
        presets = await engine.emotionPresets()
        if let e = emotion { StageMood.setEmotion(EmotionTint(valence: e.valence, arousal: e.arousal, dominant: e.dominant)) }
    }

    private func pick(_ code: String) async {
        try? await engine.setEmotionPreset(code)
        await reload()
    }
}
