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

/// 只读告警横幅（G02，同安卓 SoulComponents.ReadOnlyBanner）：常驻顶部。整体只读用错误色，账本只读用警示色。
/// 文案照安卓「整体只读：现在不能写任何东西（code）reason」，下面加一句怎么办。nil 不显示。
struct AppReadOnlyBanner: View {
    @Environment(\.palette) private var p
    let info: ReadOnlyInfo?

    private static func headline(_ i: ReadOnlyInfo) -> String {
        (i.scope == .whole ? "整体只读：现在不能写任何东西" : "账本只读：现在不能写账本") + "（\(i.code)）\(i.reason)"
    }

    private static func advice(_ i: ReadOnlyInfo) -> String {
        switch i.scope {
        case .whole:
            return "怎么办：能看不能改，对话、账本、设置都存不下来。多半是数据目录被另一个打开者占着：彻底关掉 AgentSoul（在多任务界面上滑划掉）再打开；还不行就重启手机。数据都还在。"
        case .ledgerOnly:
            return "怎么办：对话照常，只是写不进账本。存储不够时先腾出空间；账本校验没通过时别急着删数据，先到「设置 → 灵魂方舟」导出一份，再彻底关掉 App 重开。"
        }
    }

    var body: some View {
        if let i = info {
            let color = i.scope == .whole ? p.err : p.warn
            HStack(alignment: .top, spacing: 8) {
                Circle()
                    .fill(color)
                    .frame(width: 8, height: 8)
                    .padding(.top, 5)
                VStack(alignment: .leading, spacing: 2) {
                    Text(Self.headline(i))
                        .font(.caption)
                        .foregroundStyle(p.textPrimary)
                    Text(Self.advice(i))
                        .font(.caption2)
                        .foregroundStyle(p.textSecondary)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
            .background(ZStack { p.surface1; color.opacity(p.isLight ? 0.12 : 0.18) })
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("readonly_banner")
        }
    }
}

/// 设置页的一行开关：左边标题（可带一行说明），右边开关。开关单独作为一个无障碍元素，UI 测试点得准。
struct SettingToggleRow: View {
    @Environment(\.palette) private var p
    let title: String
    var detail: String? = nil
    @Binding var isOn: Bool
    let id: String

    var body: some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.body)
                    .foregroundStyle(p.textPrimary)
                if let d = detail {
                    Text(d)
                        .font(.caption)
                        .foregroundStyle(p.textMuted)
                }
            }
            Spacer()
            Toggle(title, isOn: $isOn)
                .labelsHidden()
                .accessibilityIdentifier(id)
        }
    }
}

/// 设置页的一行整数输入（同安卓 NotifyScreen.NumField）：只收数字，最多 6 位；空着不改原值。error 是引擎点名的原因。
struct SettingNumberRow: View {
    @Environment(\.palette) private var p
    let title: String
    @Binding var value: UInt32
    let id: String
    var error: String? = nil
    @State private var text = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(title)
                    .font(.subheadline)
                    .foregroundStyle(p.textSecondary)
                Spacer()
                TextField("0", text: $text)
                    .keyboardType(.numberPad)
                    .multilineTextAlignment(.trailing)
                    .textFieldStyle(.roundedBorder)
                    .frame(maxWidth: 100)
                    .accessibilityIdentifier(id)
            }
            if let e = error {
                Text(e)
                    .font(.caption)
                    .foregroundStyle(p.err)
            }
        }
        .onAppear { text = String(value) }
        .onChange(of: text) { t in
            let digits = String(t.filter { $0.isASCII && $0.isNumber }.prefix(6))
            if digits != t {
                text = digits
                return
            }
            if let v = UInt32(digits), v != value { value = v }
        }
        .onChange(of: value) { v in
            if UInt32(text) != v { text = String(v) }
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
