import SwiftUI
import UIKit

// Markdown 渲染（照安卓 ui/chat/MarkdownView.kt，样式语义同电脑端 workspace/markdown.rs）。
// 块级：标题、段落、有序 / 无序列表、引用、代码块（等宽、横向滚动、「复制代码」）、表格（横向滚动）、分隔线。
// 行内：粗体、斜体、行内代码、链接、删除线，交给 AttributedString(markdown:) 解析，再给行内代码和链接上色。

/// 一组块，从上往下排。
struct MarkdownBody: View {
    let blocks: [MdBlock]

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                MdBlockView(block: block)
            }
        }
    }
}

/// 一个块。
struct MdBlockView: View {
    @Environment(\.palette) private var p
    let block: MdBlock

    var body: some View {
        switch block {
        case let .heading(level, text):
            MdHeadingView(level: level, text: text)
        case let .paragraph(text):
            Text(MdInline.attributed(text, palette: p))
                .font(.body)
                .foregroundStyle(p.textPrimary)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
        case let .code(lang, code, closed):
            MdCodeBlockView(lang: lang, code: code, closed: closed)
        case let .table(header, aligns, rows):
            MdTableView(header: header, aligns: aligns, rows: rows)
        case let .quote(text):
            MdQuoteView(text: text)
        case let .listItem(ordered, marker, text, indent):
            MdListItemView(ordered: ordered, marker: marker, text: text, indent: indent)
        case .rule:
            Rectangle()
                .fill(p.hairline)
                .frame(height: 1)
                .padding(.vertical, 4)
        }
    }
}

private struct MdHeadingView: View {
    @Environment(\.palette) private var p
    let level: Int
    let text: String

    private var headingFont: Font {
        switch level {
        case 1: return .title3.bold()
        case 2, 3: return .headline
        default: return .body.bold()
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(MdInline.attributed(text, palette: p))
                .font(headingFont)
                .foregroundStyle(p.textPrimary)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
            if level == 1 {
                Rectangle()
                    .fill(p.hairline)
                    .frame(height: 1)
            }
        }
        .padding(.top, level <= 2 ? 2 : 0)
    }
}

private struct MdQuoteView: View {
    @Environment(\.palette) private var p
    let text: String

    var body: some View {
        Text(MdInline.attributed(text, palette: p))
            .font(.callout)
            .foregroundStyle(p.textSecondary)
            .textSelection(.enabled)
            .padding(.leading, 12)
            .padding(.trailing, 10)
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: p.isLight ? 4 : 8).fill(p.accentSecondary.opacity(0.07)))
            .overlay(alignment: .leading) {
                Rectangle().fill(p.accentSecondary).frame(width: 3)
            }
    }
}

private struct MdListItemView: View {
    @Environment(\.palette) private var p
    let ordered: Bool
    let marker: String
    let text: String
    let indent: Int

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(marker)
                .font(ordered ? .body.monospacedDigit() : .body.bold())
                .foregroundStyle(p.accentPrimary)
                .frame(minWidth: 18, alignment: .leading)
            Text(MdInline.attributed(text, palette: p))
                .font(.body)
                .foregroundStyle(p.textPrimary)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.leading, CGFloat(min(indent, 6)) * 14)
    }
}

/// 围栏代码块：语言、行数、「复制代码」；行号栏；横向滚动；收齐了才上色（流式途中只显示原文，免得每来一批字都重算高亮）。
struct MdCodeBlockView: View {
    @Environment(\.palette) private var p
    let lang: String
    let code: String
    let closed: Bool
    @State private var copied = false

    private var lineCount: Int {
        code.reduce(1) { $1 == "\n" ? $0 + 1 : $0 }
    }

    private var lineNumbers: String {
        (1...max(1, lineCount)).map { String($0) }.joined(separator: "\n")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                Text(lang.isEmpty ? "text" : lang)
                    .font(.caption2.monospaced())
                    .foregroundStyle(p.accentSecondary)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(Capsule().fill(p.accentSecondary.opacity(0.15)))
                Text("\(lineCount) 行" + (closed ? "" : " · 输出中"))
                    .font(.caption2)
                    .foregroundStyle(p.textMuted)
                Spacer(minLength: 4)
                Button(copied ? "已复制" : "复制代码") {
                    UIPasteboard.general.string = code
                    copied = true
                    Task {
                        try? await Task.sleep(nanoseconds: 1_600_000_000)
                        copied = false
                    }
                }
                .font(.caption)
                .foregroundStyle(copied ? p.ok : p.accentPrimary)
                .buttonStyle(.borderless)
                .accessibilityIdentifier("md_copy_code")
            }
            .padding(.leading, 10)
            .padding(.trailing, 8)
            .padding(.vertical, 4)
            .background(p.surface2.opacity(0.6))
            ScrollView(.horizontal, showsIndicators: true) {
                HStack(alignment: .top, spacing: 10) {
                    Text(lineNumbers)
                        .multilineTextAlignment(.trailing)
                        .foregroundStyle(p.textMuted)
                    Text(MdInline.code(code, lang: lang, highlight: closed, palette: p))
                        .foregroundStyle(p.codeText)
                        .fixedSize(horizontal: true, vertical: false)
                        .textSelection(.enabled)
                }
                .font(.system(.footnote, design: .monospaced))
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
            }
        }
        .background(RoundedRectangle(cornerRadius: 10).fill(p.codeBg))
        .overlay {
            RoundedRectangle(cornerRadius: 10).stroke(p.hairline, lineWidth: 1)
        }
        .clipShape(RoundedRectangle(cornerRadius: 10))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("md_code_block")
    }
}

/// GFM 表格：横向滚动、表头淡底加粗、隔行条纹；每列宽度按最长内容估（夹在 64～240）。
struct MdTableView: View {
    @Environment(\.palette) private var p
    let header: [String]
    let aligns: [MdAlign]
    let rows: [[String]]

    /// 估一格的宽度单位：中日韩字符算 2，其余算 1（同安卓）。
    private static func units(_ s: String) -> Int {
        var n = 0
        for ch in s {
            let v = ch.unicodeScalars.first?.value ?? 0
            n += v > 0x2E80 ? 2 : 1
        }
        return n
    }

    private var widths: [CGFloat] {
        var out: [CGFloat] = []
        for c in header.indices {
            var longest = Self.units(header[c])
            for r in rows where c < r.count {
                longest = max(longest, Self.units(r[c]))
            }
            out.append(CGFloat(min(240, max(64, longest * 7 + 20))))
        }
        return out
    }

    private func alignment(_ c: Int) -> Alignment {
        switch c < aligns.count ? aligns[c] : .left {
        case .left: return .leading
        case .center: return .center
        case .right: return .trailing
        }
    }

    private func textAlignment(_ c: Int) -> TextAlignment {
        switch c < aligns.count ? aligns[c] : .left {
        case .left: return .leading
        case .center: return .center
        case .right: return .trailing
        }
    }

    private func row(_ cells: [String], widths: [CGFloat], bold: Bool) -> some View {
        HStack(alignment: .top, spacing: 0) {
            ForEach(0..<widths.count, id: \.self) { c in
                Text(MdInline.attributed(c < cells.count ? cells[c] : "", palette: p))
                    .font(bold ? .caption.bold() : .caption)
                    .foregroundStyle(p.textPrimary)
                    .multilineTextAlignment(textAlignment(c))
                    .padding(.horizontal, 8)
                    .padding(.vertical, 6)
                    .frame(width: widths[c], alignment: alignment(c))
            }
        }
    }

    var body: some View {
        let w = widths
        ScrollView(.horizontal, showsIndicators: true) {
            VStack(alignment: .leading, spacing: 0) {
                row(header, widths: w, bold: true)
                    .background(p.accentPrimary.opacity(0.08))
                ForEach(Array(rows.enumerated()), id: \.offset) { r, cells in
                    row(cells, widths: w, bold: false)
                        .background(r % 2 == 1 ? p.surface2.opacity(0.6) : p.surface1)
                }
            }
        }
        .overlay {
            RoundedRectangle(cornerRadius: 8).stroke(p.hairline, lineWidth: 1)
        }
        .clipShape(RoundedRectangle(cornerRadius: 8))
        // 同代码块：先声明成「包含子元素」的容器再挂标识，标识才不会被并进子元素或父视图
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("md_table")
    }
}

/// NSCache 只收对象，AttributedString 套一层。
final class MdAttributedBox {
    let value: AttributedString
    init(_ value: AttributedString) { self.value = value }
}

/// 行内样式和代码高亮，按「主题 + 原文」缓存。
enum MdInline {
    private static let inlineCache: NSCache<NSString, MdAttributedBox> = {
        let c = NSCache<NSString, MdAttributedBox>()
        c.countLimit = 800
        return c
    }()

    private static let codeCache: NSCache<NSString, MdAttributedBox> = {
        let c = NSCache<NSString, MdAttributedBox>()
        c.countLimit = 120
        return c
    }()

    /// 行内 Markdown：行内代码用 accent_secondary 加淡底，链接用 accent_primary（同安卓）。解析不了就原样显示。
    static func attributed(_ text: String, palette p: SoulPalette) -> AttributedString {
        let key = "\(p.name)\u{1}\(text)" as NSString
        if let hit = inlineCache.object(forKey: key) { return hit.value }
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        var a = (try? AttributedString(markdown: text, options: options)) ?? AttributedString(text)
        let codeColor: Color = p.accentSecondary
        let codeBack: Color = p.accentSecondary.opacity(0.12)
        let linkColor: Color = p.accentPrimary
        for run in a.runs {
            if let intent = run.inlinePresentationIntent, intent.contains(.code) {
                a[run.range].foregroundColor = codeColor
                a[run.range].backgroundColor = codeBack
            } else if run.link != nil {
                a[run.range].foregroundColor = linkColor
            }
        }
        inlineCache.setObject(MdAttributedBox(a), forKey: key)
        return a
    }

    /// 代码块正文。highlight = false（流式途中、围栏还没闭合）时不上色，只给原文。
    static func code(_ code: String, lang: String, highlight: Bool, palette p: SoulPalette) -> AttributedString {
        guard highlight else { return AttributedString(code) }
        let key = "\(p.name)\u{1}\(lang)\u{1}\(code)" as NSString
        if let hit = codeCache.object(forKey: key) { return hit.value }
        var out = AttributedString()
        let lines = code.components(separatedBy: "\n")
        for (n, line) in lines.enumerated() {
            if n > 0 { out.append(AttributedString("\n")) }
            for tok in highlightLine(line, lang: lang) {
                var piece = AttributedString(tok.text)
                let color: Color
                switch tok.kind {
                case .keyword: color = p.accentPrimary
                case .string: color = p.ok
                case .comment: color = p.textMuted
                case .number: color = p.warn
                case .type: color = p.accentHighlight
                case .plain: color = p.codeText
                }
                piece.foregroundColor = color
                out.append(piece)
            }
        }
        codeCache.setObject(MdAttributedBox(out), forKey: key)
        return out
    }
}
