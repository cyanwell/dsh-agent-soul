import Foundation

// 轻量 Markdown 解析（照安卓 ui/chat/MarkdownParser.kt，不引第三方库）。覆盖面对齐电脑端 workspace/markdown.rs：
// 标题 h1–h6、围栏代码块、GFM 表格（左 / 中 / 右对齐）、引用（相邻行合并）、有序 / 无序列表（平铺）、分割线、段落。
// 行内（粗体、斜体、行内代码、链接、删除线）交给 AttributedString(markdown:)，见 MarkdownView.swift。
// 流式输出途中：没闭合的代码围栏按「到末尾为止」当代码块；没闭合的行内标记按原文显示。
// 这里全是纯函数，不碰界面，可以在后台线程上调（流式回复就是在后台解析的）。

enum MdAlign: Equatable, Sendable {
    case left, center, right
}

enum MdBlock: Equatable, Sendable {
    case heading(level: Int, text: String)
    case paragraph(String)
    /// closed = false：围栏还没闭合（流式输出途中）。
    case code(lang: String, code: String, closed: Bool)
    /// 每一行的格数都补齐到表头的列数。
    case table(header: [String], aligns: [MdAlign], rows: [[String]])
    case quote(String)
    /// indent：前导空白数 ÷ 2（同安卓）。
    case listItem(ordered: Bool, marker: String, text: String, indent: Int)
    case rule
}

/// 把一段 Markdown 切成块。
func parseMarkdown(_ src: String) -> [MdBlock] {
    let lines = src.replacingOccurrences(of: "\r\n", with: "\n").components(separatedBy: "\n")
    var out: [MdBlock] = []
    var para: [String] = []

    func flushPara() {
        let joined = para.joined(separator: "\n")
        if !mdIsBlank(joined) {
            out.append(.paragraph(joined.trimmingCharacters(in: .whitespacesAndNewlines)))
        }
        para.removeAll()
    }

    var i = 0
    while i < lines.count {
        let line = lines[i]
        if let fence = mdMatchFence(line) {
            flushPara()
            var body: [String] = []
            var j = i + 1
            var closed = false
            while j < lines.count {
                if mdIsFenceClose(lines[j], mark: fence.mark) {
                    closed = true
                    break
                }
                body.append(lines[j])
                j += 1
            }
            out.append(.code(lang: fence.lang, code: body.joined(separator: "\n"), closed: closed))
            i = closed ? j + 1 : j
            continue
        }
        if mdIsBlank(line) {
            flushPara()
            i += 1
            continue
        }
        if let h = mdMatchHeading(line) {
            flushPara()
            out.append(.heading(level: h.level, text: h.text))
            i += 1
            continue
        }
        if mdIsRule(line) {
            flushPara()
            out.append(.rule)
            i += 1
            continue
        }
        // 表格：本行有 |，下一行是分隔行。
        // 分隔行要带 |（或者表头行以 | 开头），免得「a | b」下面一行 --- 被当成表格。
        if line.contains("|"), i + 1 < lines.count {
            let sep = lines[i + 1]
            if mdIsTableSeparator(sep), sep.contains("-"), sep.contains("|") || mdTrimStart(line).hasPrefix("|") {
                flushPara()
                let header = mdSplitRow(line)
                let rawAligns: [MdAlign] = mdSplitRow(sep).map { cell in
                    let t = cell.trimmingCharacters(in: .whitespaces)
                    if t.hasPrefix(":") && t.hasSuffix(":") { return .center }
                    if t.hasSuffix(":") { return .right }
                    return .left
                }
                var rows: [[String]] = []
                var j = i + 2
                while j < lines.count, lines[j].contains("|"), !mdIsBlank(lines[j]) {
                    rows.append(mdSplitRow(lines[j]))
                    j += 1
                }
                let n = header.count
                let aligns = (0..<n).map { $0 < rawAligns.count ? rawAligns[$0] : MdAlign.left }
                let padded = rows.map { r in (0..<n).map { $0 < r.count ? r[$0] : "" } }
                out.append(.table(header: header, aligns: aligns, rows: padded))
                i = j
                continue
            }
        }
        if let q = mdMatchQuote(line) {
            flushPara()
            var buf = [q]
            var j = i + 1
            while j < lines.count, let m = mdMatchQuote(lines[j]) {
                buf.append(m)
                j += 1
            }
            out.append(.quote(buf.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)))
            i = j
            continue
        }
        if let ol = mdMatchOrdered(line) {
            flushPara()
            out.append(.listItem(ordered: true, marker: ol.number + ".", text: ol.text, indent: ol.indent / 2))
            i += 1
            continue
        }
        if let ul = mdMatchUnordered(line) {
            flushPara()
            out.append(.listItem(ordered: false, marker: "•", text: ul.text, indent: ul.indent / 2))
            i += 1
            continue
        }
        // 列表项的续行：缩进的普通行接到上一个列表项
        if para.isEmpty, line.hasPrefix("  "), case let .listItem(ordered, marker, text, indent)? = out.last {
            out[out.count - 1] = .listItem(
                ordered: ordered,
                marker: marker,
                text: text + "\n" + line.trimmingCharacters(in: .whitespaces),
                indent: indent
            )
            i += 1
            continue
        }
        para.append(mdTrimEnd(line))
        i += 1
    }
    flushPara()
    return out
}

// —— 逐行匹配（照安卓的正则写成手工匹配，免得用 Swift 的正则字面量）——

private struct MdFence {
    let mark: String
    let lang: String
}

/// 只认空格和 Tab（安卓正则里的 \s 在一行之内就是这两种）。
private func mdIsSpace(_ c: Character) -> Bool {
    c == " " || c == "\t"
}

private func mdIsBlank<S: StringProtocol>(_ s: S) -> Bool {
    s.allSatisfy { $0.isWhitespace }
}

private func mdTrimStart(_ s: String) -> Substring {
    s.drop(while: { $0.isWhitespace })
}

private func mdTrimEnd(_ s: String) -> String {
    var end = s.endIndex
    while end > s.startIndex {
        let prev = s.index(before: end)
        if s[prev].isWhitespace {
            end = prev
        } else {
            break
        }
    }
    return String(s[s.startIndex..<end])
}

/// 围栏开头：最多 3 个前导空白，再是 3 个以上 ` 或 ~，后面跟语言名（到空白或 ` 为止）。
private func mdMatchFence(_ line: String) -> MdFence? {
    let chars = Array(line)
    var i = 0
    while i < chars.count && mdIsSpace(chars[i]) { i += 1 }
    guard i <= 3, i < chars.count else { return nil }
    let c = chars[i]
    guard c == "`" || c == "~" else { return nil }
    var run = 0
    while i < chars.count && chars[i] == c {
        run += 1
        i += 1
    }
    guard run >= 3 else { return nil }
    while i < chars.count && mdIsSpace(chars[i]) { i += 1 }
    var lang = ""
    while i < chars.count && !chars[i].isWhitespace && chars[i] != "`" {
        lang.append(chars[i])
        i += 1
    }
    return MdFence(mark: String(repeating: String(c), count: run), lang: lang)
}

/// 围栏结尾：去掉空白后全是同一种围栏字符，而且不比开头短。
private func mdIsFenceClose(_ line: String, mark: String) -> Bool {
    guard let c = mark.first else { return false }
    let t = line.trimmingCharacters(in: .whitespaces)
    guard t.count >= mark.count, t.hasPrefix(String(repeating: String(c), count: 3)) else { return false }
    return t.allSatisfy { $0 == c }
}

/// 标题：最多 3 个前导空白，1–6 个 #，至少一个空白，再是正文；收尾的 #（前面有空白时）去掉。
private func mdMatchHeading(_ line: String) -> (level: Int, text: String)? {
    let chars = Array(line)
    var i = 0
    while i < chars.count && mdIsSpace(chars[i]) { i += 1 }
    guard i <= 3 else { return nil }
    var level = 0
    while i < chars.count && chars[i] == "#" {
        level += 1
        i += 1
    }
    guard level >= 1, level <= 6, i < chars.count, mdIsSpace(chars[i]) else { return nil }
    var text = String(chars[i...]).trimmingCharacters(in: .whitespaces)
    if text.hasSuffix("#") {
        var end = text.endIndex
        while end > text.startIndex && text[text.index(before: end)] == "#" {
            end = text.index(before: end)
        }
        let before = text[text.startIndex..<end]
        if before.isEmpty || before.last.map(mdIsSpace) == true {
            text = before.trimmingCharacters(in: .whitespaces)
        }
    }
    return (level, text)
}

/// 分割线：最多 3 个前导空白，同一种 - * _ 至少 3 个，中间可以有空白。
private func mdIsRule(_ line: String) -> Bool {
    let lead = line.prefix(while: mdIsSpace).count
    guard lead <= 3 else { return false }
    let rest = line.dropFirst(lead)
    guard let c = rest.first, c == "-" || c == "*" || c == "_" else { return false }
    var count = 0
    for ch in rest {
        if ch == c {
            count += 1
        } else if !ch.isWhitespace {
            return false
        }
    }
    return count >= 3
}

/// 无序列表：前导空白、- * + 之一、至少一个空白、正文。
private func mdMatchUnordered(_ line: String) -> (indent: Int, text: String)? {
    let chars = Array(line)
    var i = 0
    while i < chars.count && chars[i].isWhitespace { i += 1 }
    guard i < chars.count, chars[i] == "-" || chars[i] == "*" || chars[i] == "+" else { return nil }
    let indent = i
    i += 1
    guard i < chars.count, chars[i].isWhitespace else { return nil }
    while i < chars.count && chars[i].isWhitespace { i += 1 }
    return (indent, String(chars[i...]))
}

/// 有序列表：前导空白、1–9 位数字、. 或 )、至少一个空白、正文。
private func mdMatchOrdered(_ line: String) -> (indent: Int, number: String, text: String)? {
    let chars = Array(line)
    var i = 0
    while i < chars.count && chars[i].isWhitespace { i += 1 }
    let indent = i
    var digits = ""
    while i < chars.count, chars[i].isASCII, chars[i].isNumber {
        digits.append(chars[i])
        i += 1
    }
    guard digits.count >= 1, digits.count <= 9, i < chars.count, chars[i] == "." || chars[i] == ")" else { return nil }
    i += 1
    guard i < chars.count, chars[i].isWhitespace else { return nil }
    while i < chars.count && chars[i].isWhitespace { i += 1 }
    return (indent, digits, String(chars[i...]))
}

/// 引用：最多 3 个前导空白、>、可选的一个空白，后面是正文。
private func mdMatchQuote(_ line: String) -> String? {
    let chars = Array(line)
    var i = 0
    while i < chars.count && mdIsSpace(chars[i]) { i += 1 }
    guard i <= 3, i < chars.count, chars[i] == ">" else { return nil }
    i += 1
    if i < chars.count && chars[i].isWhitespace { i += 1 }
    return String(chars[i...])
}

/// 表格分隔行：每一格是 :?-+:?，两头的 | 可有可无。
private func mdIsTableSeparator(_ line: String) -> Bool {
    var s = Substring(line.trimmingCharacters(in: .whitespaces))
    if s.hasPrefix("|") { s = s.dropFirst() }
    if s.hasSuffix("|") { s = s.dropLast() }
    let cells = s.split(separator: "|", omittingEmptySubsequences: false)
    guard !cells.isEmpty else { return false }
    for cell in cells {
        var t = Substring(cell.trimmingCharacters(in: .whitespaces))
        if t.hasPrefix(":") { t = t.dropFirst() }
        if t.hasSuffix(":") { t = t.dropLast() }
        guard !t.isEmpty, t.allSatisfy({ $0 == "-" }) else { return false }
    }
    return true
}

/// 拆一行表格：\| 是字面的竖线，行内代码里的 | 不拆。
private func mdSplitRow(_ line: String) -> [String] {
    var s = line.trimmingCharacters(in: .whitespaces)
    if s.hasPrefix("|") { s.removeFirst() }
    if s.hasSuffix("|") && !s.hasSuffix("\\|") { s.removeLast() }
    let chars = Array(s)
    var cells: [String] = []
    var cur = ""
    var inCode = false
    var k = 0
    while k < chars.count {
        let c = chars[k]
        if c == "\\" && k + 1 < chars.count && chars[k + 1] == "|" {
            cur.append("|")
            k += 1
        } else if c == "`" {
            inCode.toggle()
            cur.append(c)
        } else if c == "|" && !inCode {
            cells.append(cur.trimmingCharacters(in: .whitespaces))
            cur = ""
        } else {
            cur.append(c)
        }
        k += 1
    }
    cells.append(cur.trimmingCharacters(in: .whitespaces))
    return cells
}

// —— 代码高亮（电脑端 markdown.rs:479-490 的配色语义，照安卓 highlightLine）——

enum MdTokenKind: Equatable, Sendable {
    case plain, keyword, string, comment, number, type
}

struct MdCodeToken: Equatable, Sendable {
    let text: String
    let kind: MdTokenKind
}

private let mdKeywords: Set<String> = Set([
    // rust
    "fn", "let", "mut", "pub", "struct", "enum", "impl", "trait", "use", "mod", "match", "if", "else", "for", "while", "loop",
    "return", "break", "continue", "as", "in", "where", "self", "Self", "crate", "super", "async", "await", "move", "ref", "const",
    "static", "type", "dyn", "unsafe",
    // js / ts / kotlin / python / sql / shell 常见
    "function", "var", "class", "interface", "extends", "implements", "new", "this", "import", "export", "from", "default", "try",
    "catch", "finally", "throw", "typeof", "instanceof", "null", "undefined", "true", "false", "val", "fun", "object", "when", "is",
    "data", "sealed", "override", "private", "public", "protected",
    "def", "lambda", "None", "True", "False", "and", "or", "not", "elif", "with", "yield", "pass", "raise", "except",
    "select", "insert", "update", "delete", "create", "table", "join", "on", "group", "by", "order", "limit", "values", "into",
    "SELECT", "FROM", "WHERE", "INSERT", "UPDATE", "DELETE", "CREATE", "TABLE", "JOIN", "ON", "GROUP", "BY", "ORDER", "LIMIT",
    "VALUES", "INTO",
    "echo", "fi", "then", "do", "done", "case", "esac",
])

private let mdHashCommentLangs: Set<String> = ["python", "py", "sh", "bash", "shell", "zsh", "toml", "yaml", "yml", "ps1", "powershell"]

private func mdIsWordChar(_ c: Character) -> Bool {
    c.isLetter || c.isNumber
}

/// 按行切词；不做完整语法分析，只给关键字、字符串、注释、数字、类型名上色。
func highlightLine(_ line: String, lang: String) -> [MdCodeToken] {
    let l = lang.lowercased()
    let hashComment = mdHashCommentLangs.contains(l)
    let dashComment = l == "sql"
    let chars = Array(line)
    var out: [MdCodeToken] = []
    var plain = ""

    func flushPlain() {
        if !plain.isEmpty {
            out.append(MdCodeToken(text: plain, kind: .plain))
            plain = ""
        }
    }

    var i = 0
    while i < chars.count {
        let c = chars[i]
        let next: Character? = i + 1 < chars.count ? chars[i + 1] : nil
        if (!hashComment && c == "/" && next == "/") || (hashComment && c == "#") || (dashComment && c == "-" && next == "-") {
            flushPlain()
            out.append(MdCodeToken(text: String(chars[i...]), kind: .comment))
            return out
        }
        if c == "\"" || c == "'" || c == "`" {
            var j = i + 1
            while j < chars.count && chars[j] != c {
                if chars[j] == "\\" { j += 1 }
                j += 1
            }
            let end = min(j + 1, chars.count)
            flushPlain()
            out.append(MdCodeToken(text: String(chars[i..<end]), kind: .string))
            i = end
            continue
        }
        if c.isASCII && c.isNumber && (i == 0 || !mdIsWordChar(chars[i - 1])) {
            var j = i
            while j < chars.count && (mdIsWordChar(chars[j]) || chars[j] == "." || chars[j] == "_") { j += 1 }
            flushPlain()
            out.append(MdCodeToken(text: String(chars[i..<j]), kind: .number))
            i = j
            continue
        }
        if c.isLetter || c == "_" {
            var j = i
            while j < chars.count && (mdIsWordChar(chars[j]) || chars[j] == "_") { j += 1 }
            let w = String(chars[i..<j])
            let kind: MdTokenKind
            if mdKeywords.contains(w) {
                kind = .keyword
            } else if w.count > 1, let first = w.first, first.isUppercase {
                kind = .type
            } else if j < chars.count && chars[j] == "!" {
                // rust 宏
                kind = .type
            } else {
                kind = .plain
            }
            if kind == .plain {
                plain += w
            } else {
                flushPlain()
                out.append(MdCodeToken(text: w, kind: kind))
            }
            i = j
            continue
        }
        plain.append(c)
        i += 1
    }
    flushPlain()
    return out
}

// —— 缓存 ——

/// NSCache 只收对象，块列表套一层。
final class MdBlocksBox {
    let blocks: [MdBlock]
    init(_ blocks: [MdBlock]) { self.blocks = blocks }
}

/// 历史消息的解析结果按原文缓存：列表滚动、界面刷新时不重复解析。NSCache 自己是线程安全的。
enum MarkdownCache {
    private static let cache: NSCache<NSString, MdBlocksBox> = {
        let c = NSCache<NSString, MdBlocksBox>()
        c.countLimit = 300
        return c
    }()

    static func blocks(_ text: String) -> [MdBlock] {
        let key = text as NSString
        if let hit = cache.object(forKey: key) { return hit.blocks }
        let parsed = parseMarkdown(text)
        cache.setObject(MdBlocksBox(parsed), forKey: key)
        return parsed
    }
}
