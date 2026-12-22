import SwiftUI

// 对话页顶部和输入框上方的几条横幅：续跑 / 放弃（G01）、肺活量 / 换气（G07）、视觉门禁（G06）、短提示。

/// 待处理的中断回合（同安卓 ChatScreen 的「续跑 / 放弃」横幅）。永不自动重发：只有用户点了才动。
struct ChatPendingBanner: View {
    @Environment(\.palette) private var p
    let pending: PendingTurn
    /// 正在续跑 / 放弃：按钮置灰。
    let busy: Bool
    let onResume: () -> Void
    let onAbandon: () -> Void

    private var unconfirmed: Bool { pending.kind == .unconfirmed }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(unconfirmed ? "上一次请求发出后结果不明（不会自动重发）" : "上一个回合被中断了（不会自动重发）")
                .font(.subheadline.bold())
                .foregroundStyle(p.warn)
            if unconfirmed {
                Text("上一次请求发出后结果不明，续跑可能重复执行。确认没问题再续跑，不想重来就放弃。")
                    .font(.footnote)
                    .foregroundStyle(p.textPrimary)
            }
            if let q = pending.userPreview, !q.isEmpty {
                Text("那一句：「\(q)」")
                    .font(.footnote)
                    .foregroundStyle(p.textSecondary)
                    .lineLimit(2)
            }
            if !pending.detail.isEmpty {
                Text(pending.detail)
                    .font(.caption)
                    .foregroundStyle(p.textMuted)
            }
            HStack(spacing: 8) {
                Button("续跑", action: onResume)
                    .buttonStyle(.borderedProminent)
                    .disabled(busy)
                    .accessibilityIdentifier("resume_button")
                Button("放弃", action: onAbandon)
                    .buttonStyle(.bordered)
                    .disabled(busy)
                    .accessibilityIdentifier("abandon_button")
                if busy {
                    ProgressView()
                        .controlSize(.small)
                }
            }
            .padding(.top, 2)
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
        .accessibilityIdentifier("resume_banner")
    }
}

/// 肺活量：一条细的水位条（填充 = 水位比例，在预警水位处画刻度）+「肺活量 N%」+「换气」。
/// 点水位条展开明细（估算 / 窗口、来源、帧数、水位线、每步预算）。
/// 「换气」先确认再做，两种方式（同安卓 LungBar 的点按 / 长按）：按规则整理（不联网、毫秒级），或用模型提炼检查点（要联网，最长约 25 秒）。
/// 到了预警水位（canCompact）按钮高亮；低于预警也能手动换气（§1.11）。
struct ChatLungBar: View {
    @Environment(\.palette) private var p
    let vitals: ContextUsage
    let compacting: Bool
    /// 有回合在跑：这时换气会报正忙，按钮置灰。
    let busy: Bool
    let onCompact: (Bool) -> Void
    /// 上一轮的上下文统计：有六槽数据时填充分三段（固定前缀 / 正文 / 包尾），并显示缓存命中（U-01、U-23）。
    var stats: ContextSlots? = nil
    /// 展开后的「换气时间轴」入口（U-24）；nil 不显示。
    var onTimeline: (() -> Void)? = nil
    /// 展开后的「聚焦 · 目标和约束」「这一步怎么拼的」入口（FFI 20 §1.20 A、D）；nil 不显示。
    var onFocus: (() -> Void)? = nil
    var onCompile: (() -> Void)? = nil
    @State private var expanded = false
    @State private var confirming = false

    /// 行为监督一行（H-01，§1.19 C），同安卓 watchdogLine。
    static func watchdogLine(_ w: WatchdogInfo) -> String {
        if !w.enabled { return "行为监督：关着" }
        let signal: String?
        switch w.lastSignal {
        case "error_loop"?: signal = "反复出错"
        case "no_progress"?: signal = "没有进展"
        default: signal = w.lastSignal
        }
        var s = "行为监督：已提醒 \(w.nudgeCount)/\(w.maxNudges) 次 · 无进展 \(w.noProgressSteps) 步"
        if let sig = signal { s += " · 最近信号：\(sig)" }
        if let sum = w.lastSummary, !sum.isEmpty { s += "（\(sum)）" }
        return s
    }

    private var levelColor: Color {
        switch vitals.level {
        case .emergency: return p.err
        case .alert: return p.warn
        case .warn: return p.info
        case .ok: return p.accentPrimary
        }
    }

    private var levelLabel: String {
        switch vitals.level {
        case .emergency: return "紧急"
        case .alert: return "预警"
        case .warn: return "温和"
        case .ok: return "充沛"
        }
    }

    private var sourceLabel: String {
        switch vitals.windowSource {
        case .user: return "手动覆写"
        case .upstream: return "上游探测"
        case .preset: return "预设"
        case .fallback: return "默认"
        }
    }

    private static func percent(_ x: Double) -> Int {
        Int((x * 100).rounded())
    }

    /// 1234567 → 1.23M；45678 → 45.7K（同安卓 compactTokens）。
    private static func tokens(_ n: UInt64) -> String {
        let v = Double(n)
        if v >= 1_000_000 { return String(format: "%.2fM", v / 1_000_000) }
        if v >= 1_000 { return String(format: "%.1fK", v / 1_000) }
        return String(n)
    }

    private var percentLabel: String {
        "肺活量 \(Self.percent(vitals.usageRatio))%"
    }

    private var detailModel: String {
        "\(levelLabel) · \(vitals.provider) / \(vitals.model)"
    }

    private var detailEstimate: String {
        let head = "估算 \(Self.tokens(vitals.estimatedTokens)) / 窗口 \(Self.tokens(vitals.windowTokens))（\(sourceLabel)）· \(vitals.frameCount) 帧"
        return head + (vitals.calibrated ? " · 已按真实用量校准" : " · 未校准")
    }

    private var detailWatermarks: String {
        let warn = Self.percent(vitals.watermarkWarn)
        let alert = Self.percent(vitals.watermarkAlert)
        let emergency = Self.percent(vitals.watermarkEmergency)
        return "水位线：温和 \(warn)% · 预警 \(alert)% · 紧急 \(emergency)% · 每步预算 \(Self.tokens(vitals.budgetTokens))"
    }

    /// 六槽一行：人格 / 手册 / 索引 / 工具 / 正文 / 包尾，外加缓存读写（U-23）。
    private func slotsLine(_ s: ContextSlots) -> String {
        func n(_ v: UInt64?) -> String { v.map { Self.tokens($0) } ?? "-" }
        var line = "六槽：人格 \(n(s.persona)) · 手册 \(n(s.manual)) · 索引 \(n(s.index)) · 工具 \(n(s.tools)) · 正文 \(n(s.body)) · 包尾 \(n(s.tail))"
        if let r = s.cacheReadTokens { line += " · 缓存读 \(Self.tokens(r))" }
        if let w = s.cacheWriteTokens { line += " · 缓存写 \(Self.tokens(w))" }
        return line
    }

    /// 前缀缓存断开的原因（UI-CONTRACT §1.17 C），同安卓 cacheBreakLabel；认不出的原样显示。
    static func breakLabel(_ code: String) -> String {
        switch code {
        case "model-switch": return "换了模型"
        case "tools-changed": return "工具列表变了"
        case "compact": return "刚换过气"
        case "persona-changed": return "人格变了"
        case "manual-changed": return "手册变了"
        case "index-changed": return "索引变了"
        case "window-slide": return "窗口往前滑了"
        case "trimmed": return "裁掉了旧材料"
        case "turn-fold": return "旧回合折叠了"
        default: return code
        }
    }

    var body: some View {
        let ratio = CGFloat(min(1, max(0, vitals.usageRatio)))
        let mark = CGFloat(min(1, max(0, vitals.watermarkAlert)))
        let color = levelColor
        let hot = vitals.canCompact && !compacting
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 8) {
                Button {
                    withAnimation(.easeInOut(duration: 0.16)) { expanded.toggle() }
                } label: {
                    HStack(spacing: 8) {
                        GeometryReader { geo in
                            let w = geo.size.width
                            ZStack(alignment: .leading) {
                                Capsule()
                                    .fill(p.surface2)
                                    .frame(height: 3.5)
                                if ratio > 0.002 {
                                    let fillW = max(w * ratio, 3)
                                    if let s = stats, s.hasSlots {
                                        // 三段：固定前缀（人格、手册、索引、工具）/ 正文 / 包尾，按 token 比例分
                                        let total = Double(s.prefixTokens + (s.body ?? 0) + (s.tail ?? 0))
                                        HStack(spacing: 0) {
                                            p.accentSecondary.frame(width: fillW * CGFloat(Double(s.prefixTokens) / total))
                                            color.frame(width: fillW * CGFloat(Double(s.body ?? 0) / total))
                                            p.accentHighlight.frame(width: fillW * CGFloat(Double(s.tail ?? 0) / total))
                                        }
                                        .frame(width: fillW, height: 3.5)
                                        .clipShape(Capsule())
                                        .accessibilityIdentifier("lung_segments")
                                    } else {
                                        Capsule()
                                            .fill(color)
                                            .frame(width: fillW, height: 3.5)
                                    }
                                }
                                Rectangle()
                                    .fill(p.textMuted)
                                    .frame(width: 1, height: 8)
                                    .offset(x: w * mark)
                            }
                            .frame(height: 8)
                        }
                        .frame(height: 8)
                        Text(verbatim: percentLabel)
                            .font(.caption2.monospaced())
                            .foregroundStyle(color)
                            .accessibilityIdentifier("lung_pct")
                        if let hit = stats?.cacheHitRatio {
                            Text(verbatim: "缓存 \(Self.percent(hit))%")
                                .font(.caption2.monospaced())
                                .foregroundStyle(p.ok)
                                .accessibilityIdentifier("lung_cache")
                        }
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Text(verbatim: percentLabel + "，点开看明细"))
                .accessibilityIdentifier("lung_toggle")
                Button(compacting ? "换气中…" : "换气") {
                    confirming = true
                }
                .font(.caption)
                .buttonStyle(.bordered)
                .controlSize(.small)
                .tint(hot ? color : p.textMuted)
                .disabled(compacting || busy)
                .accessibilityIdentifier("lung_compact")
            }
            if expanded {
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: detailModel)
                    Text(verbatim: detailEstimate)
                    Text(verbatim: detailWatermarks)
                    if let s = stats, s.hasSlots {
                        Text(verbatim: slotsLine(s))
                            .accessibilityIdentifier("lung_parts")
                        Text(verbatim: s.breakReason.map { "前缀缓存这一轮断开了：\(Self.breakLabel($0))" } ?? "前缀缓存没有断开")
                            .accessibilityIdentifier("six_slots_break")
                    }
                    // FFI 19 体征（U-23，§1.19 C）：前缀缓存锁死区、步级遮蔽、行为监督；没有数据的一项不显示
                    if let b = stats?.prefixCacheBoundary {
                        Text(verbatim: "前缀缓存锁到第 \(b) 条消息（开头的系统提示和检查点块）")
                            .accessibilityIdentifier("lung_cache_boundary")
                    }
                    if let s = stats, s.stepMaskedResults > 0 {
                        Text(verbatim: "步级遮蔽：上一次请求遮了 \(s.stepMaskedResults) 条旧工具结果，省下约 \(Self.tokens(s.stepMaskSavedTokens))")
                            .accessibilityIdentifier("lung_step_mask")
                    }
                    if let w = stats?.watchdog {
                        Text(verbatim: Self.watchdogLine(w))
                            .foregroundStyle(w.lastSignal != nil ? p.warn : p.textSecondary)
                            .accessibilityIdentifier("lung_watchdog")
                    }
                    Text("「换气」可以按规则整理（不联网），也可以用模型提炼检查点（要联网，最长约 25 秒）。")
                    // 换气时间轴 · 检查点时间旅行（U-24）
                    if let go = onTimeline {
                        Button("换气时间轴 · 书签和回溯", action: go)
                            .font(.caption)
                            .accessibilityIdentifier("lung_timeline")
                    }
                    if let go = onFocus {
                        Button("聚焦 · 目标和约束", action: go)
                            .font(.caption)
                            .accessibilityIdentifier("lung_focus")
                    }
                    if let go = onCompile {
                        Button("这一步的上下文怎么拼的", action: go)
                            .font(.caption)
                            .accessibilityIdentifier("lung_compile")
                    }
                }
                .font(.caption2)
                .foregroundStyle(p.textSecondary)
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("lung_detail")
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 4)
        .background(p.surface1)
        .confirmationDialog("换气", isPresented: $confirming, titleVisibility: .visible) {
            Button("按规则整理（不联网）") { onCompact(false) }
            Button("用模型提炼检查点（要联网）") { onCompact(true) }
            Button("算了", role: .cancel) {}
        } message: {
            Text("把较早的对话整理成一个检查点，原文还在，可以凭门牌回取。按规则整理不联网、毫秒级；用模型提炼最长约 25 秒，没成功会退回规则版。")
        }
    }
}

/// 视觉门禁（§1.10）：当前模型不收图片时，点了附件入口或手里有图就显示，给去设置的入口。
struct ChatVisionGate: View {
    @Environment(\.palette) private var p
    let modelName: String
    let onOpenSettings: () -> Void
    let onClose: () -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                Text("这个模型不收图片：到 设置 → 模型 里换一个，或在模型配置里打开图片识别")
                    .font(.footnote)
                    .foregroundStyle(p.textPrimary)
                Text("当前模型：\(modelName)")
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            VStack(alignment: .trailing, spacing: 4) {
                Button("去设置", action: onOpenSettings)
                    .font(.footnote)
                    .accessibilityIdentifier("chat_vision_gate_open")
                Button("知道了", action: onClose)
                    .font(.footnote)
            }
        }
        .padding(10)
        .background(RoundedRectangle(cornerRadius: 8).fill(p.warn.opacity(p.isLight ? 0.10 : 0.14)))
        .padding(.horizontal, 12)
        .padding(.vertical, 4)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("chat_vision_gate")
    }
}

/// 一句短提示（换气完成之类），由 ChatModel 定时收起。
struct ChatNoticeLine: View {
    @Environment(\.palette) private var p
    let text: String?

    var body: some View {
        if let t = text {
            Text(t)
                .font(.footnote)
                .foregroundStyle(p.ok)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 12)
                .padding(.vertical, 4)
                .accessibilityIdentifier("chat_notice")
        }
    }
}
