import SwiftUI

/*
 * 远程对话页的时间线项（UI-CONTRACT §1.18 F，照安卓 RemoteTimelineItems.kt）：用户消息、回复、思考、工具调用，
 * 外加门牌和附件个数；以及计划卡、上下文用量。时间线由 RemoteSoulStore 按 key upsert，这里只管怎么画。
 * 用户气泡、回复（Markdown）、思考块直接复用本机对话页的组件（ChatScreen.swift），两边看起来一样。
 * 文件开头是远程几页共用的小部件（徽章、圆点、胶囊、提示卡、自动换行排布）。
 */

// —— 共用小部件 ——

/// 语义徽章（同安卓 SemanticBadge）：淡底、描边、同色字。
struct RemoteBadge: View {
    let text: String
    let color: Color

    var body: some View {
        Text(text)
            .font(.caption2.weight(.semibold))
            .foregroundStyle(color)
            .lineLimit(1)
            .padding(.horizontal, 7)
            .padding(.vertical, 2)
            .background(Capsule().fill(color.opacity(0.14)))
            .overlay(Capsule().stroke(color.opacity(0.45), lineWidth: 1))
    }
}

/// 状态圆点。
struct RemoteDot: View {
    let color: Color
    var size: CGFloat = 7

    var body: some View {
        Circle()
            .fill(color)
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

/// 胶囊按钮（同安卓 SoulChip）：选中时强调色淡底。
struct RemoteChip: View {
    @Environment(\.palette) private var p
    let label: String
    var selected: Bool = false
    var enabled: Bool = true
    var accent: Color? = nil
    let action: () -> Void

    var body: some View {
        let a = accent ?? p.accentPrimary
        Button(action: action) {
            Text(label)
                .font(.footnote.weight(selected ? .semibold : .regular))
                .foregroundStyle(enabled ? (selected ? p.textPrimary : p.textSecondary) : p.textMuted)
                .multilineTextAlignment(.leading)
                .padding(.horizontal, 12)
                .padding(.vertical, 7)
                .frame(minHeight: 34)
                .background(Capsule().fill(selected ? a.opacity(p.isLight ? 0.16 : 0.22) : p.surface2))
                .overlay(Capsule().stroke(selected ? a : p.hairline, lineWidth: 1))
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// 提示卡（同安卓 NoticeCard）：左侧色条、标题、说明，下面可以放按钮。
struct RemoteNotice<Actions: View>: View {
    @Environment(\.palette) private var p
    let title: String
    let detail: String
    let color: Color
    let id: String
    @ViewBuilder var actions: () -> Actions

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title)
                .font(.footnote.bold())
                .foregroundStyle(color)
            if !detail.isEmpty {
                Text(detail)
                    .font(.footnote)
                    .foregroundStyle(p.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            actions()
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(10)
        .background(RoundedRectangle(cornerRadius: 10).fill(color.opacity(p.isLight ? 0.08 : 0.12)))
        .overlay(alignment: .leading) {
            Rectangle().fill(color).frame(width: 3)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 3)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(id)
    }
}

/// 自动换行的横排（同安卓 FlowRow）。外面包一层普通 View，调用处照常写 RemoteFlow { … }。
struct RemoteFlow<Content: View>: View {
    var spacing: CGFloat = 6
    var lineSpacing: CGFloat = 4
    @ViewBuilder var content: () -> Content

    var body: some View {
        RemoteFlowLayout(spacing: spacing, lineSpacing: lineSpacing).callAsFunction(content)
    }
}

/// RemoteFlow 的排布（iOS 16 的 Layout 协议）。放不下的长项按整行宽度换行显示。
struct RemoteFlowLayout: Layout {
    var spacing: CGFloat = 6
    var lineSpacing: CGFloat = 4

    private struct Placement {
        var origin: CGPoint
        var size: CGSize
    }

    private func arrange(_ maxWidth: CGFloat, _ subviews: Subviews) -> (items: [Placement], size: CGSize) {
        var items: [Placement] = []
        var x: CGFloat = 0
        var y: CGFloat = 0
        var lineHeight: CGFloat = 0
        var widest: CGFloat = 0
        for v in subviews {
            let ideal = v.sizeThatFits(.unspecified)
            let size = ideal.width > maxWidth ? v.sizeThatFits(ProposedViewSize(width: maxWidth, height: nil)) : ideal
            if x > 0 && x + size.width > maxWidth {
                x = 0
                y += lineHeight + lineSpacing
                lineHeight = 0
            }
            items.append(Placement(origin: CGPoint(x: x, y: y), size: size))
            x += size.width + spacing
            lineHeight = max(lineHeight, size.height)
            widest = max(widest, x - spacing)
        }
        return (items, CGSize(width: widest, height: y + lineHeight))
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        arrange(proposal.width ?? .infinity, subviews).size
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let r = arrange(bounds.width, subviews)
        for (i, v) in subviews.enumerated() where i < r.items.count {
            let p = r.items[i]
            v.place(at: CGPoint(x: bounds.minX + p.origin.x, y: bounds.minY + p.origin.y), proposal: ProposedViewSize(p.size))
        }
    }
}

// —— 时间线项 ——

/// 时间线项的无障碍标识：remote_item_<kind 小写>。
func remoteItemTag(_ kind: RemoteEntryKind) -> String {
    switch kind {
    case .user: return "remote_item_user"
    case .agent: return "remote_item_agent"
    case .thought: return "remote_item_thought"
    case .tool: return "remote_item_tool"
    }
}

/// 时间线的一项。
/// - agentName：回复上写的名字（电脑名）。
/// - streaming：这一项可能还在长：这台手机发的回合还没收尾、它又是最后一项。
/// - highlighted：有审批或提问挂在这个工具调用上（toolKey 对上了），醒目标出来。
struct RemoteTimelineItemView: View {
    @Environment(\.palette) private var p
    let item: RemoteTimelineEntry
    let agentName: String
    let streaming: Bool
    let highlighted: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            switch item.kind {
            case .user:
                // 用户消息：靠右气泡，门牌和附件个数写在气泡下面
                VStack(alignment: .trailing, spacing: 4) {
                    UserBubble(text: item.text)
                    RemoteItemExtras(item: item)
                }
                .frame(maxWidth: .infinity, alignment: .trailing)
            case .agent:
                Text(agentName)
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
                    .lineLimit(1)
                AssistantText(text: item.text, streaming: streaming)
                RemoteItemExtras(item: item)
                    .padding(.horizontal, 4)
            case .thought:
                // 思考：默认折叠的「深度思考 · 推理过程（N 字）」，同本机对话页
                ReasoningBlock(text: item.text, live: streaming)
                RemoteItemExtras(item: item)
                    .padding(.horizontal, 4)
            case .tool:
                RemoteToolItem(item: item, highlighted: highlighted)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(remoteItemTag(item.kind))
    }
}

/// 工具调用：标题、种类、状态徽章；输出文字默认折叠（最多 16000 字，引擎已经截好）。
/// 挂着审批或提问时整块换警示色、加描边，并写一句「电脑在等你答复」。
struct RemoteToolItem: View {
    @Environment(\.palette) private var p
    let item: RemoteTimelineEntry
    let highlighted: Bool
    @State private var open = false

    var body: some View {
        let status = remoteToolStatusColor(item.toolStatus, p)
        let edge = highlighted ? p.warn : status
        let hasText = !item.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        let title = (item.toolTitle?.trimmingCharacters(in: .whitespacesAndNewlines)).flatMap { $0.isEmpty ? nil : $0 } ?? "工具调用"
        VStack(alignment: .leading, spacing: 6) {
            Button {
                if hasText { open.toggle() }
            } label: {
                HStack(spacing: 6) {
                    if hasText {
                        Image(systemName: "chevron.right")
                            .font(.caption2)
                            .foregroundStyle(p.textMuted)
                            .rotationEffect(.degrees(open ? 90 : 0))
                            .accessibilityLabel(open ? "收起输出" : "展开输出")
                    }
                    RemoteDot(color: status)
                    Text(title)
                        .font(.footnote.bold())
                        .foregroundStyle(p.textPrimary)
                        .lineLimit(2)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    if let k = item.toolKind {
                        RemoteBadge(text: remoteToolKindLabel(k), color: p.accentSecondary)
                    }
                    RemoteBadge(text: remoteToolStatusLabel(item.toolStatus), color: status)
                        .accessibilityIdentifier("remote_tool_status")
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("remote_tool_toggle")
            if highlighted {
                Text("电脑在等你答复：见下面的卡片")
                    .font(.caption2.weight(.medium))
                    .foregroundStyle(p.warn)
                    .accessibilityIdentifier("remote_tool_highlight")
            }
            if hasText {
                if open {
                    ScrollView {
                        Text(item.text)
                            .font(.caption.monospaced())
                            .foregroundStyle(p.textSecondary)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .frame(maxHeight: 360)
                    .accessibilityIdentifier("remote_tool_output")
                } else {
                    Text("输出 \(item.text.count) 字，点标题展开")
                        .font(.caption2.monospaced())
                        .foregroundStyle(p.textMuted)
                }
            }
            RemoteItemExtras(item: item)
        }
        .padding(.leading, 12)
        .padding(.trailing, 10)
        .padding(.vertical, 8)
        .background(RoundedRectangle(cornerRadius: 10).fill(edge.opacity(highlighted ? 0.12 : (p.isLight ? 0.03 : 0.055))))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(highlighted ? edge : Color.clear, lineWidth: 1.5))
        .overlay(alignment: .leading) {
            Rectangle().fill(edge).frame(width: 3)
        }
        .accessibilityElement(children: .contain)
    }
}

/// 门牌和附件：门牌只显示成不能点的小标签（远程门牌在电脑上，手机打不开）；
/// 图片等非文字块这一期不传内容，只写个数。两样都没有就什么都不画。
struct RemoteItemExtras: View {
    @Environment(\.palette) private var p
    let item: RemoteTimelineEntry

    var body: some View {
        if !item.pointers.isEmpty || item.attachments > 0 {
            VStack(alignment: .leading, spacing: 4) {
                if !item.pointers.isEmpty {
                    RemoteFlow {
                        Text("门牌（在电脑上，手机打不开）")
                            .font(.caption2)
                            .foregroundStyle(p.textMuted)
                        ForEach(Array(item.pointers.enumerated()), id: \.offset) { _, ptr in
                            RemoteBadge(text: ptr, color: p.textMuted)
                        }
                    }
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier("remote_pointers")
                }
                if item.attachments > 0 {
                    Text("含 \(item.attachments) 个附件（这一期不显示）")
                        .font(.caption2)
                        .foregroundStyle(p.textMuted)
                        .accessibilityIdentifier("remote_attachments")
                }
            }
        }
    }
}

/// 工具种类（ACP ToolKind）的中文名；不认识的原样给。
func remoteToolKindLabel(_ kind: String) -> String {
    switch kind {
    case "read": return "读取"
    case "edit": return "编辑"
    case "delete": return "删除"
    case "move": return "移动"
    case "search": return "搜索"
    case "execute": return "执行"
    case "think": return "思考"
    case "fetch": return "联网获取"
    case "other": return "其他"
    default: return kind
    }
}

/// 工具状态的中文名：pending / in_progress / completed / failed，以后新增的原样给。
func remoteToolStatusLabel(_ status: String?) -> String {
    guard let s = status else { return "状态未知" }
    switch s {
    case "pending": return "等待中"
    case "in_progress": return "运行中"
    case "completed": return "已完成"
    case "failed": return "失败"
    default: return s
    }
}

func remoteToolStatusColor(_ status: String?, _ p: SoulPalette) -> Color {
    switch status ?? "" {
    case "pending": return p.accentSecondary
    case "in_progress": return p.warn
    case "completed": return p.ok
    case "failed": return p.err
    default: return p.textMuted
    }
}

// —— 计划卡、用量 ——

/// 计划卡（plan，整份替换）：默认折叠，标题写完成了几项、正在做哪一项；展开逐条看。
/// status 取 pending / in_progress / completed，priority 取 high / medium / low（ACP PlanEntry）。
struct RemotePlanCard: View {
    @Environment(\.palette) private var p
    let entries: [RemotePlanStep]
    @State private var open = false

    var body: some View {
        if !entries.isEmpty {
            let done = entries.filter { $0.status == "completed" }.count
            let current = entries.first { $0.status == "in_progress" }
            VStack(alignment: .leading, spacing: 6) {
                Button {
                    open.toggle()
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "chevron.right")
                            .font(.caption2)
                            .foregroundStyle(p.textMuted)
                            .rotationEffect(.degrees(open ? 90 : 0))
                            .accessibilityLabel(open ? "收起计划" : "展开计划")
                        Text("计划 · 完成 \(done)/\(entries.count)")
                            .font(.footnote.bold())
                            .foregroundStyle(p.textPrimary)
                        if let c = current {
                            Text(c.content)
                                .font(.caption2)
                                .foregroundStyle(p.textMuted)
                                .lineLimit(1)
                        }
                        Spacer(minLength: 0)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                if open {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 4) {
                            ForEach(Array(entries.enumerated()), id: \.offset) { _, e in
                                planRow(e)
                            }
                        }
                    }
                    .frame(maxHeight: 280)
                }
            }
            .padding(.leading, 12)
            .padding(.trailing, 10)
            .padding(.vertical, 8)
            .background(RoundedRectangle(cornerRadius: 10).fill(p.accentSecondary.opacity(p.isLight ? 0.05 : 0.08)))
            .overlay(alignment: .leading) {
                Rectangle().fill(p.accentSecondary).frame(width: 3)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 4)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("remote_plan")
        }
    }

    private func planRow(_ e: RemotePlanStep) -> some View {
        let finished = e.status == "completed"
        let mark: String
        switch e.status {
        case "completed": mark = "✓"
        case "in_progress": mark = "▶"
        case "pending": mark = "○"
        default: mark = "·"
        }
        return HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(mark)
                .font(.footnote)
                .foregroundStyle(e.status == "in_progress" ? p.warn : (finished ? p.ok : p.textMuted))
            Text(e.content)
                .strikethrough(finished)
                .font(.footnote)
                .foregroundStyle(finished ? p.textMuted : p.textPrimary)
                .frame(maxWidth: .infinity, alignment: .leading)
            if e.priority == "high" {
                RemoteBadge(text: "优先", color: p.warn)
            }
        }
    }
}

/// 上下文用量一行：「上下文 1.2 万 / 20.0 万（6%）· 花费 ¥0.42」。没有价目时不写花费。
func remoteUsageText(_ u: RemoteContextUsage) -> String {
    let ctx: String
    if u.size > 0 {
        let pct = Int((Double(u.used) * 100 / Double(u.size)).rounded(.down))
        ctx = "上下文 \(UsageFmt.tokens(u.used)) / \(UsageFmt.tokens(u.size))（\(pct)%）"
    } else {
        ctx = "上下文 \(UsageFmt.tokens(u.used))"
    }
    // 币种不明时只写数（money 收空串）
    guard let cost = u.costAmount else { return ctx }
    return ctx + " · 花费 " + UsageFmt.money(cost, u.costCurrency ?? "")
}

struct RemoteUsageLine: View {
    @Environment(\.palette) private var p
    let usage: RemoteContextUsage

    var body: some View {
        Text(remoteUsageText(usage))
            .font(.caption2.monospaced())
            .foregroundStyle(p.textMuted)
            .lineLimit(1)
            .truncationMode(.middle)
            .accessibilityIdentifier("remote_usage")
    }
}
