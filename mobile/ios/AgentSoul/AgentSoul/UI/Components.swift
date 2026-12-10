import SwiftUI

/// 卡片：底色 surface1、发丝线描边，可选左侧强调条（同安卓 SoulCard）。
struct SoulCard<Content: View>: View {
    @Environment(\.palette) private var p
    var accent: Color? = nil
    @ViewBuilder var content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            content()
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: p.cardRadius).fill(p.surface1))
        .overlay(RoundedRectangle(cornerRadius: p.cardRadius).stroke(p.hairline, lineWidth: 1))
        .overlay(alignment: .leading) {
            if let a = accent {
                Rectangle().fill(a).frame(width: 3).padding(.vertical, 6)
            }
        }
    }
}

/// 一行错误提示，带「知道了」。
struct ErrorLine: View {
    @Environment(\.palette) private var p
    let text: String?
    var onDismiss: () -> Void

    var body: some View {
        if let t = text {
            HStack(alignment: .top, spacing: 8) {
                Text(t)
                    .font(.footnote)
                    .foregroundStyle(p.err)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityIdentifier("error_text")
                Button("知道了", action: onDismiss)
                    .font(.footnote)
            }
            .padding(.vertical, 6)
        }
    }
}

/// 带标题的输入框（安卓 OutlinedTextField 的 label / placeholder / supportingText）。
struct LabeledField: View {
    @Environment(\.palette) private var p
    let title: String
    @Binding var text: String
    var id: String
    var placeholder: String = ""
    var hint: String? = nil

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title)
                .font(.subheadline)
                .foregroundStyle(p.textSecondary)
            TextField(placeholder, text: $text)
                .textFieldStyle(.roundedBorder)
                .accessibilityIdentifier(id)
            if let h = hint {
                Text(h)
                    .font(.caption)
                    .foregroundStyle(p.textMuted)
            }
        }
    }
}

/// 设置页的入口行：标题 + 一行说明。
struct EntryLabel: View {
    @Environment(\.palette) private var p
    let title: String
    let detail: String

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title)
                .font(.body)
                .foregroundStyle(p.textPrimary)
            Text(detail)
                .font(.caption)
                .foregroundStyle(p.textMuted)
        }
        .padding(.vertical, 2)
    }
}

/// 可折叠的长文本：超过 [limit] 行先折起来，点「展开全文」看全部（同安卓 ExpandableText，不截断原文）。
struct ExpandableText: View {
    @Environment(\.palette) private var p
    let text: String
    var limit: Int = 6
    @State private var expanded = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(text)
                .font(.body)
                .foregroundStyle(p.textPrimary)
                .lineLimit(expanded ? nil : limit)
                .textSelection(.enabled)
            if text.count > 120 || text.filter({ $0 == "\n" }).count >= limit {
                Button(expanded ? "收起" : "展开全文") { expanded.toggle() }
                    .font(.caption)
                    .accessibilityIdentifier("expand_toggle")
            }
        }
    }
}

/// 行内 Markdown（粗体、斜体、行内代码、链接）；解析不了就原样显示。块级（标题、列表、代码块）以后再做。
func markdownText(_ s: String) -> AttributedString {
    let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
    if let a = try? AttributedString(markdown: s, options: options) {
        return a
    }
    return AttributedString(s)
}
