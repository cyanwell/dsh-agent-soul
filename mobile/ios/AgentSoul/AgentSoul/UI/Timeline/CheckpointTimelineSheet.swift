import SwiftUI

/*
 * 换气时间轴 · 检查点时间旅行（U-24，UI-CONTRACT §1.19 A），照安卓 ui/chat/CheckpointTimeline.kt。
 * 从肺活量条展开后的「换气时间轴 · 书签和回溯」进来：
 * - 顶上：刷新、关闭、打书签（可以写一句说明，最多 180 字）；
 * - 列表：按时间升序，每条一个种类徽章、标题、时间、原因、帧数和 token；当前那一条高亮；
 * - 每条「和现在比」（checkpointDiff(id, "current")）和「回溯到这里」（先预览拿令牌，确认后执行）；
 * - 回溯成功后关掉弹层，对话页底部出「撤销」条（ChatModel.rewound）。令牌作废时当场重新预览、再问一次。
 * 无障碍标识：timeline_sheet、timeline_refresh、timeline_close、timeline_bookmark、timeline_label、timeline_row_<id>、
 * timeline_current、timeline_diff_<id>、timeline_rewind_<id>、timeline_diff、rewind_confirm_ok。
 */

/// 列表一次最多显示多少条（超过的折叠成「更早的 N 个」）。
private let timelineVisible = 30

struct CheckpointTimelineSheet: View {
    @Environment(\.palette) private var p
    @Environment(\.dismiss) private var dismiss
    let engine: EngineApi
    let sessionId: String
    /// 有回合在跑或正在换气：打书签和回溯置灰（内核也会报 Busy）。
    let busy: Bool
    /// 回溯成功：标题、结果、跳过的帧数。
    let onRewound: (String, RewindOutcome, UInt32) -> Void

    @State private var list: [CheckpointEntry]? = nil
    @State private var error: String? = nil
    @State private var label = ""
    @State private var working = false
    @State private var diff: (CheckpointEntry, CheckpointCompare)? = nil
    @State private var confirm: (CheckpointEntry, RewindTicket)? = nil
    @State private var confirmNote: String? = nil
    @State private var showConfirm = false
    @State private var showAll = false

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Text("书签和回溯都只追加记录，原话一帧不删：回溯只是让之后的对话从那里接着往下，跳过的部分照样能检索、导出，也能再回溯回去。")
                        .font(.footnote)
                        .foregroundStyle(p.textSecondary)
                    HStack(spacing: 8) {
                        TextField("书签说明（可不填）", text: $label)
                            .textFieldStyle(.roundedBorder)
                            .onChange(of: label) { v in if v.count > 180 { label = String(v.prefix(180)) } }
                            .accessibilityIdentifier("timeline_label")
                        Button("打书签") { bookmark() }
                            .buttonStyle(.borderedProminent)
                            .disabled(busy || working)
                            .accessibilityIdentifier("timeline_bookmark")
                    }
                    if busy {
                        Text("有回合在跑或正在换气：等它结束再打书签、回溯。")
                            .font(.footnote)
                            .foregroundStyle(p.warn)
                    }
                    if let e = error {
                        Text(e)
                            .font(.footnote)
                            .foregroundStyle(p.err)
                            .accessibilityIdentifier("timeline_error")
                    }
                }
                Section {
                    if let all = list {
                        if all.isEmpty {
                            Text("还没有检查点。").font(.footnote).foregroundStyle(p.textMuted)
                        }
                        let hidden = showAll ? 0 : max(0, all.count - timelineVisible)
                        if hidden > 0 {
                            Button("更早的 \(hidden) 个检查点") { showAll = true }
                                .accessibilityIdentifier("timeline_more")
                        }
                        ForEach(all.dropFirst(hidden)) { cp in
                            row(cp)
                            if let d = diff, d.0.checkpointId == cp.checkpointId {
                                diffCard(d.1)
                            }
                        }
                    } else {
                        HStack(spacing: 6) {
                            ProgressView().controlSize(.small)
                            Text("读取中…").font(.footnote).foregroundStyle(p.textMuted)
                        }
                    }
                }
            }
            .navigationTitle("换气时间轴 · 检查点")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("关闭") { dismiss() }
                        .accessibilityIdentifier("timeline_close")
                }
                ToolbarItem(placement: .primaryAction) {
                    Button("刷新") { Task { await reload() } }
                        .accessibilityIdentifier("timeline_refresh")
                }
            }
            .task { await reload() }
            .alert("回溯到这个检查点？", isPresented: $showConfirm, presenting: confirm.map { $0 }) { pair in
                Button("回溯", role: .destructive) { Task { await rewind(pair.0, pair.1) } }
                    .accessibilityIdentifier("rewind_confirm_ok")
                Button("算了", role: .cancel) {}
            } message: { pair in
                let title = TimelineText.title(kind: pair.0.kind, label: pair.0.label)
                Text((confirmNote.map { $0 + "\n" } ?? "") + TimelineText.rewindConfirm(
                    title: title, hiddenFrames: Int64(pair.1.hiddenFrames), hiddenTokens: Int64(pair.1.hiddenTokens)
                ))
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("timeline_sheet")
    }

    private func tint(_ kind: String) -> Color {
        switch kind {
        case "bookmark": return p.accentPrimary
        case "safety": return p.warn
        case "compaction": return p.accentHighlight
        default: return p.textMuted
        }
    }

    @ViewBuilder
    private func row(_ cp: CheckpointEntry) -> some View {
        let color = tint(cp.kind)
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Text(TimelineText.kindLabel(cp.kind))
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(color)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(Capsule().fill(color.opacity(0.14)))
                Text(TimelineText.title(kind: cp.kind, label: cp.label))
                    .font(.subheadline.weight(cp.current ? .bold : .regular))
                    .foregroundStyle(p.textPrimary)
                    .lineLimit(2)
                Spacer(minLength: 0)
                if cp.current {
                    Text("当前")
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(p.ok)
                        .accessibilityIdentifier("timeline_current")
                }
            }
            Text(metaLine(cp))
                .font(.caption2.monospaced())
                .foregroundStyle(p.textMuted)
            HStack(spacing: 16) {
                Button("和现在比") { Task { await compare(cp) } }
                    .font(.caption)
                    .buttonStyle(.borderless)
                    .accessibilityIdentifier("timeline_diff_\(cp.checkpointId)")
                // 「当前」只是活跃分支上最近的检查点，它之后可能还有新说的话，照样能回溯
                Button("回溯到这里") { Task { await preview(cp, note: nil) } }
                    .font(.caption)
                    .buttonStyle(.borderless)
                    .tint(p.warn)
                    .disabled(busy || working)
                    .accessibilityIdentifier("timeline_rewind_\(cp.checkpointId)")
            }
        }
        .padding(.vertical, 2)
        .listRowBackground(cp.current ? p.accentPrimary.opacity(0.10) : nil)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("timeline_row_\(cp.checkpointId)")
    }

    private func metaLine(_ cp: CheckpointEntry) -> String {
        let time = String(cp.createdAt.replacingOccurrences(of: "T", with: " ").prefix(16))
        return [time, TimelineText.reasonLabel(cp.reason), TimelineText.statLine(frames: Int64(cp.frameCount), tokens: Int64(cp.estimatedTokens))]
            .filter { !$0.isEmpty }
            .joined(separator: " · ")
    }

    @ViewBuilder
    private func diffCard(_ d: CheckpointCompare) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text("这个检查点 → 现在").font(.caption.bold()).foregroundStyle(p.textPrimary)
                Spacer()
                Button("收起") { diff = nil }.font(.caption).buttonStyle(.borderless)
            }
            Text(
                "帧 \(d.fromFrames) → \(d.toFrames)（\(TimelineText.signed(d.deltaFrames))）· token \(TimelineText.compactNum(Int64(d.fromTokens))) → \(TimelineText.compactNum(Int64(d.toTokens)))（\(TimelineText.signed(d.deltaTokens))）"
            )
            .font(.caption.monospaced())
            Text("多出来的：" + TimelineText.kindsLine(d.addedKinds.mapValues { Int64($0) })).font(.caption)
            if d.removedKinds.values.contains(where: { $0 > 0 }) {
                Text("不在了的：" + TimelineText.kindsLine(d.removedKinds.mapValues { Int64($0) })).font(.caption)
            }
            ForEach(d.addedPreviews) { pv in
                Text("#\(pv.seq) \(TimelineText.frameKindLabel(pv.kind))：\(pv.preview)")
                    .font(.caption2)
                    .lineLimit(2)
            }
        }
        .foregroundStyle(p.textSecondary)
        .padding(8)
        .background(RoundedRectangle(cornerRadius: 8).fill(p.accentSecondary.opacity(0.08)))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("timeline_diff")
    }

    // —— 动作 ——

    private func reload() async {
        do {
            list = try await engine.checkpoints(sessionId: sessionId)
            error = nil
        } catch {
            self.error = TimelineText.describe(error)
        }
    }

    private func bookmark() {
        let l = label.trimmingCharacters(in: .whitespacesAndNewlines)
        working = true
        Task {
            defer { working = false }
            do {
                let cp = try await engine.createCheckpoint(sessionId: sessionId, label: l.isEmpty ? nil : l)
                label = ""
                error = nil
                // 提示放在列表上方的说明行里：弹层盖着对话页的短提示
                confirmNote = nil
                await reload()
                if list?.contains(where: { $0.checkpointId == cp.checkpointId }) == false {
                    list = (list ?? []) + [cp]
                }
            } catch {
                self.error = TimelineText.describe(error)
            }
        }
    }

    private func compare(_ cp: CheckpointEntry) async {
        do {
            let d = try await engine.checkpointDiff(sessionId: sessionId, fromId: cp.checkpointId, toId: "current")
            diff = (cp, d)
        } catch {
            self.error = TimelineText.describe(error)
        }
    }

    private func preview(_ cp: CheckpointEntry, note: String?) async {
        working = true
        defer { working = false }
        do {
            let t = try await engine.rewindPreview(sessionId: sessionId, checkpointId: cp.checkpointId)
            confirmNote = note
            confirm = (cp, t)
            showConfirm = true
        } catch {
            self.error = TimelineText.describe(error)
        }
    }

    private func rewind(_ cp: CheckpointEntry, _ t: RewindTicket) async {
        working = true
        do {
            let r = try await engine.rewindToCheckpoint(sessionId: sessionId, checkpointId: t.checkpointId, confirmToken: t.confirmToken)
            working = false
            onRewound(TimelineText.title(kind: cp.kind, label: cp.label), r, t.hiddenFrames)
            dismiss()
        } catch {
            working = false
            if TimelineText.isStale(error) {
                // 令牌作废：当场重新预览，再问一次（不自动执行）
                await preview(cp, note: TimelineText.describe(error))
            } else {
                self.error = TimelineText.describe(error)
            }
        }
    }
}

/// 对话里的回溯分隔线：「回溯到 <label>（跳过 N 帧）」（kind = "rewind" 的控制帧）。
struct RewindDivider: View {
    @Environment(\.palette) private var p
    let label: String
    let hiddenFrames: UInt32

    var body: some View {
        HStack(spacing: 8) {
            Rectangle().fill(p.warn.opacity(0.5)).frame(height: 1)
            Text(TimelineText.rewindDivider(label: label, hiddenFrames: Int64(hiddenFrames)))
                .font(.caption2)
                .foregroundStyle(p.warn)
                .fixedSize()
            Rectangle().fill(p.warn.opacity(0.5)).frame(height: 1)
        }
        .padding(.vertical, 6)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("rewind_divider")
    }
}

/// 对话页底部：刚回溯过，给「撤销」。
struct RewoundStrip: View {
    @Environment(\.palette) private var p
    let done: RewindDone
    let onUndo: () -> Void
    let onDismiss: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Text("已回溯到「\(done.title)」，跳过 \(done.hiddenFrames) 帧（原话还在）")
                .font(.footnote)
                .foregroundStyle(p.textPrimary)
                .lineLimit(2)
            Spacer(minLength: 0)
            Button("撤销", action: onUndo)
                .buttonStyle(.bordered)
                .controlSize(.small)
                .accessibilityIdentifier("rewind_undo")
            Button("知道了", action: onDismiss)
                .font(.footnote)
                .buttonStyle(.borderless)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .background(p.warn.opacity(0.10))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("rewound_strip")
    }
}
