import Foundation

/// 检索白盒归因（U-20，UI-CONTRACT §1.19 B）的纯文字规则；照安卓 ui/echo/EchoExplainText.kt，单测用例相同。
/// 手机的检索只有一路：n-gram 词面，加上时间加分。没有向量、精排、2-hop，抽屉里不造这几路的数。
enum EchoExplainText {
    /// 命中的内容面（FFI 20 §1.20 C）：dialogue 不打标签，injection「系统注入」，secondhand_transcript「转录」，认不出的原样。
    static func contentClassLabel(_ c: String) -> String? {
        switch c {
        case "", "dialogue": return nil
        case "injection": return "系统注入"
        case "secondhand_transcript": return "转录"
        default: return c
        }
    }

    /// 分数保留两位。
    static func score(_ x: Double) -> String { String(format: "%.2f", x) }

    /// 匹配方式：phrase 整串命中、terms 按词命中。
    static func matchLine(kind: String, matched: Int64, total: Int64) -> String {
        switch kind {
        case "phrase": return "整串命中"
        case "terms": return "按词命中：\(matched) / \(total) 个词"
        default: return "\(kind)：\(matched) / \(total)"
        }
    }

    /// 最终分的算式：「词面 0.67 + 时间 0.10 = 0.77」；没有时间加分时只写词面。
    static func formula(lexical: Double, temporal: Double, total: Double) -> String {
        temporal == 0
            ? "词面 \(score(lexical)) = \(score(total))"
            : "词面 \(score(lexical)) + 时间 \(score(temporal)) = \(score(total))"
    }

    /// 时间加分的原因；nil 表示查询里没有时间意图（不显示这一行）。
    static func temporalReason(_ r: String?) -> String? {
        switch r {
        case nil: return nil
        case "in_window"?: return "在查询的时间范围内，加分"
        case "outside_window"?: return "不在查询的时间范围内"
        case "no_time"?: return "这条没有时间，不加分"
        default: return r
        }
    }

    /// 走了哪几路。
    static func channels(_ list: [String]) -> String {
        let s = list.map { c -> String in
            switch c {
            case "ngram": return "词面（n-gram）"
            case "temporal": return "时间加分"
            default: return c
            }
        }.joined(separator: " + ")
        return s.isEmpty ? "词面（n-gram）" : s
    }

    /// 没命中的词有几个。
    static func missed(matched: Int64, total: Int64) -> Int64 { max(0, total - matched) }

    /// CRAG 裁决的说法；这一版内核恒为 nil。
    static func verdictLabel(_ v: String?) -> String? {
        switch v {
        case nil: return nil
        case "correct"?: return "结果可信"
        case "ambiguous"?: return "结果存疑，建议换个说法再查"
        case "incorrect"?: return "结果不相关"
        default: return v
        }
    }

    /// 解析出的时间窗：「时间窗：12-01 00:00 ～ 12-08 00:00（上周）」；起止都没有时 nil。
    static func temporalWindow(startMs: Int64?, endMs: Int64?, phrases: [String], timeZone: TimeZone = .current) -> String? {
        if startMs == nil && endMs == nil { return nil }
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = timeZone
        f.dateFormat = "MM-dd HH:mm"
        func d(_ ms: Int64) -> String { f.string(from: Date(timeIntervalSince1970: Double(ms) / 1000)) }
        let range = "\(startMs.map(d) ?? "不限") ～ \(endMs.map(d) ?? "现在")"
        let ph = phrases.filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty }.joined(separator: "、")
        return "时间窗：\(range)" + (ph.isEmpty ? "" : "（\(ph)）")
    }
}
