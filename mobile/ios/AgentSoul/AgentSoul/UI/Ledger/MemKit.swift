import SwiftUI

// 「记忆与数据」几页（检索、账本、用量、价格、花费胶囊）共用的小组件。
// 名字都带 Mem 前缀，免得和对话页、设置页同时新建的组件重名。

/// 自动换行的横排（iOS 16 的 Layout）：一排 chip 放不下就折到下一行（同安卓 FlowRow）。
struct MemFlowLayout: Layout {
    var spacing: CGFloat = 6
    var lineSpacing: CGFloat = 6

    /// 子视图的尺寸：给定宽度时按宽度折行（文字太长的 chip 也不会撑出屏幕）。
    private func size(of view: LayoutSubview, maxWidth: CGFloat) -> CGSize {
        view.sizeThatFits(ProposedViewSize(width: maxWidth.isFinite ? maxWidth : nil, height: nil))
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let maxWidth = proposal.width ?? .infinity
        var x: CGFloat = 0
        var y: CGFloat = 0
        var lineHeight: CGFloat = 0
        var widest: CGFloat = 0
        for v in subviews {
            let s = size(of: v, maxWidth: maxWidth)
            if x > 0 && x + s.width > maxWidth {
                y += lineHeight + lineSpacing
                x = 0
                lineHeight = 0
            }
            widest = max(widest, x + s.width)
            x += s.width + spacing
            lineHeight = max(lineHeight, s.height)
        }
        let width = maxWidth.isFinite ? maxWidth : widest
        return CGSize(width: width, height: y + lineHeight)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX
        var y = bounds.minY
        var lineHeight: CGFloat = 0
        for v in subviews {
            let s = size(of: v, maxWidth: bounds.width)
            if x > bounds.minX && x + s.width > bounds.maxX {
                y += lineHeight + lineSpacing
                x = bounds.minX
                lineHeight = 0
            }
            v.place(at: CGPoint(x: x, y: y), anchor: .topLeading, proposal: ProposedViewSize(s))
            x += s.width + spacing
            lineHeight = max(lineHeight, s.height)
        }
    }
}

/// 小徽章：彩色淡底 + 彩色字（同安卓 SemanticBadge）。
struct MemBadge: View {
    @Environment(\.palette) private var p
    let text: String
    let color: Color

    var body: some View {
        Text(text)
            .font(.caption2)
            .foregroundStyle(color)
            .lineLimit(1)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(Capsule().fill(color.opacity(p.isLight ? 0.12 : 0.18)))
            .overlay(Capsule().stroke(color.opacity(0.45), lineWidth: 0.5))
    }
}

/// 可选中的 chip（筛选条件，同安卓 SoulChip）。选中时强调色描边加淡底。
/// 用 borderless：放在 List 的一行里时，点 chip 只算点这一个，不会把整行（和同一行的别的按钮）一起点了。
struct MemChip: View {
    @Environment(\.palette) private var p
    let title: String
    let selected: Bool
    var enabled: Bool = true
    var accent: Color? = nil
    let id: String
    let action: () -> Void

    var body: some View {
        let c = accent ?? p.accentPrimary
        Button(action: action) {
            Text(title)
                .font(.footnote)
                .lineLimit(1)
                .foregroundStyle(selected ? c : (enabled ? p.textSecondary : p.textMuted))
                .padding(.horizontal, 10)
                .padding(.vertical, 5)
                .background(Capsule().fill(selected ? c.opacity(p.isLight ? 0.14 : 0.22) : p.surface2))
                .overlay(Capsule().stroke(selected ? c : p.hairline, lineWidth: 1))
        }
        .buttonStyle(.borderless)
        .disabled(!enabled)
        .accessibilityIdentifier(id)
        .accessibilityAddTraits(selected ? AccessibilityTraits.isSelected : AccessibilityTraits())
    }
}

/// 一行小标题（「查哪里」「怎么算命中」这类）。
struct MemCaption: View {
    @Environment(\.palette) private var p
    let text: String

    var body: some View {
        Text(text)
            .font(.caption)
            .foregroundStyle(p.textSecondary)
    }
}

/// 打开门牌原文抽屉的目标（EchoOpenSheet 由对话页子代理建，这里只管传门牌原文）。
struct MemEchoTarget: Identifiable, Equatable {
    let ptr: String
    var id: String { ptr }
}
