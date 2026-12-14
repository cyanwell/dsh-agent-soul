import SwiftUI

// 对话页（线索卡、会话检索）和门牌原文抽屉共用的小工具，照安卓 ui/echo/EchoText.kt：
// 面的叫法和颜色、时间、门牌拆解、帧类型的说法、关键词高亮。
// 都放在 ChatEcho 命名空间里，免得和「记忆与数据」那边的检索页起了同名的全局函数。
// 门牌格式见 UI-CONTRACT §1.17 A：v4log:<会话>#seq=<n>、v4log:<会话>#seq=<a>-<b>、墨:<行>、file:soul/<路径>:<行>。

enum ChatEcho {
    /// 面的中文名。
    static func surfaceLabel(_ s: EchoScope) -> String {
        switch s {
        case .sessions: return "会话"
        case .ledger: return "账本"
        case .docs: return "书房"
        }
    }

    /// 面的颜色：会话用主强调色，账本用暖色（这套调色板没有 accentWarm，用 warn），书房用次强调色。
    static func surfaceColor(_ s: EchoScope, _ p: SoulPalette) -> Color {
        switch s {
        case .sessions: return p.accentPrimary
        case .ledger: return p.warn
        case .docs: return p.accentSecondary
        }
    }

    /// 门牌打开的种类对应到面（抽屉里的徽章和颜色跟检索结果一致）。
    static func scope(of kind: EchoPassageKind) -> EchoScope {
        switch kind {
        case .frames: return .sessions
        case .ledger: return .ledger
        case .file: return .docs
        }
    }

    /// 会话帧类型的说法（会话检索的命中行用）。
    static func frameKindLabel(_ kind: String) -> String {
        switch kind {
        case "user": return "你说的"
        case "assistant": return "回复"
        case "tool_call": return "工具调用"
        case "tool_result": return "工具结果"
        case "summary": return "检查点"
        case "event": return "事件"
        case "error": return "出错"
        default: return kind
        }
    }

    // —— 时间 ——

    private static let isoFractional: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f
    }()

    private static let isoPlain: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime]
        return f
    }()

    /// 没带时区的本地时间（引擎偶尔这样给），按本机时区读。
    private static let localParser: DateFormatter = {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = .current
        return f
    }()

    private static let localFormats = ["yyyy-MM-dd'T'HH:mm:ss.SSS", "yyyy-MM-dd'T'HH:mm:ss", "yyyy-MM-dd HH:mm:ss", "yyyy-MM-dd"]

    private static let shortFormatter: DateFormatter = {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "MM-dd HH:mm"
        return f
    }()

    private static let longFormatter: DateFormatter = {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "yyyy-MM-dd HH:mm"
        return f
    }()

    /// 认 RFC 3339（带不带毫秒都行）和不带时区的本地时间；认不出来是 nil。
    static func date(_ raw: String) -> Date? {
        if let d = isoFractional.date(from: raw) { return d }
        if let d = isoPlain.date(from: raw) { return d }
        for fmt in localFormats {
            localParser.dateFormat = fmt
            if let d = localParser.date(from: raw) { return d }
        }
        return nil
    }

    /// ISO 时间换成本机的短时间：今年的写「12-09 10:22」，别的年份带上年。空的是 nil；解析不了就原样给。
    static func time(_ iso: String?) -> String? {
        guard let raw = iso?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else { return nil }
        guard let d = date(raw) else { return raw }
        let cal = Calendar.current
        let sameYear = cal.component(.year, from: d) == cal.component(.year, from: Date())
        return (sameYear ? shortFormatter : longFormatter).string(from: d)
    }

    // —— 门牌拆解 ——

    /// 会话门牌拆成会话 id 和起始 seq（范围门牌取起点）；不是会话门牌返回 nil。
    static func sessionOfPtr(_ ptr: String) -> (sessionId: String, seq: UInt64?)? {
        let p = ptr.trimmingCharacters(in: .whitespacesAndNewlines)
        let prefix = "v4log:"
        guard p.hasPrefix(prefix) else { return nil }
        let rest = String(p.dropFirst(prefix.count))
        var sid = rest
        var seq: UInt64? = nil
        if let mark = rest.range(of: "#seq=") {
            sid = String(rest[..<mark.lowerBound])
            let tail = String(rest[mark.upperBound...])
            let first = tail.split(separator: "-", maxSplits: 1, omittingEmptySubsequences: false).first.map(String.init) ?? ""
            seq = UInt64(first.trimmingCharacters(in: .whitespaces))
        }
        sid = sid.trimmingCharacters(in: .whitespaces)
        guard !sid.isEmpty else { return nil }
        return (sid, seq)
    }

    /// 账本门牌 `墨:<行>` 的行号；不是账本门牌返回 nil。
    static func ledgerRowOfPtr(_ ptr: String) -> UInt64? {
        let p = ptr.trimmingCharacters(in: .whitespacesAndNewlines)
        let prefix = "墨:"
        guard p.hasPrefix(prefix) else { return nil }
        return UInt64(p.dropFirst(prefix.count).trimmingCharacters(in: .whitespaces))
    }

    /// 书房门牌 `file:<路径>:<行>` 拆成路径和行号（`file:<路径>` 是整个文件，行号为 nil）；不是书房门牌返回 nil。
    static func docOfPtr(_ ptr: String) -> (path: String, line: Int?)? {
        let p = ptr.trimmingCharacters(in: .whitespacesAndNewlines)
        let prefix = "file:"
        guard p.hasPrefix(prefix) else { return nil }
        let rest = String(p.dropFirst(prefix.count))
        if let cut = rest.lastIndex(of: ":"), cut > rest.startIndex,
           let line = Int(rest[rest.index(after: cut)...]) {
            return (String(rest[..<cut]), line)
        }
        return (rest, nil)
    }

    /// 书房路径给人看：去掉开头的 `soul/`。
    static func docDisplayPath(_ path: String) -> String {
        path.hasPrefix("soul/") ? String(path.dropFirst("soul/".count)) : path
    }

    // —— 高亮 ——

    /// 把片段里的检索词标出来（多个词用空白分开，不分大小写，每处都标）：加粗、换强调色。
    static func highlight(_ text: String, query: String, color: Color) -> AttributedString {
        var out = AttributedString(text)
        let terms = Set(query.split(whereSeparator: { $0.isWhitespace }).map(String.init).filter { !$0.isEmpty })
        for term in terms {
            var from = out.startIndex
            while from < out.endIndex, let r = out[from...].range(of: term, options: .caseInsensitive) {
                if r.isEmpty { break }
                out[r].foregroundColor = color
                out[r].inlinePresentationIntent = .stronglyEmphasized
                from = r.upperBound
            }
        }
        return out
    }
}

/// 一个小徽章：彩色细框加同色小字（同安卓 SemanticBadge）。
struct ChatEchoBadge: View {
    let text: String
    let color: Color

    var body: some View {
        Text(text)
            .font(.caption2.bold())
            .foregroundStyle(color)
            .lineLimit(1)
            .padding(.horizontal, 6)
            .padding(.vertical, 1)
            .overlay(RoundedRectangle(cornerRadius: 4).stroke(color, lineWidth: 1))
    }
}
