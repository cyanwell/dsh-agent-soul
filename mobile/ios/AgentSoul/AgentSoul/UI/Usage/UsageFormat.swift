import Foundation

// 用量、价格页和花费胶囊共用的小工具（§1.17 D；同安卓 ui/usage/UsageFormat.kt）。只管怎么显示，怎么算由内核定。
// 都收在 UsageFmt 里，免得和别的页重名。

enum UsageFmt {
    /// 输入 + 输出。缓存命中、思考是不是已经含在里面由服务商的口径决定，这里不再加，免得重复算。
    static func tokenSum(_ t: UsageSum) -> UInt64 {
        t.promptTokens &+ t.completionTokens
    }

    /// 币种符号。nil 或空串表示币种不明，只写数不写符号。
    static func currencySymbol(_ currency: String?) -> String {
        switch (currency ?? "").uppercased() {
        case "": return ""
        case "CNY": return "¥"
        case "USD": return "$"
        default: return (currency ?? "") + " "
        }
    }

    private static func number(_ v: Double, digits: Int, grouping: Bool = false) -> String {
        let f = NumberFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.numberStyle = .decimal
        f.usesGroupingSeparator = grouping
        f.groupingSeparator = ","
        f.minimumFractionDigits = digits
        f.maximumFractionDigits = digits
        return f.string(from: NSNumber(value: v)) ?? String(v)
    }

    /// 花费：¥0.42；不到一分写四位小数，再小写 <¥0.0001；没有价目（cost 或币种为 nil）写「—」。
    /// currency 传空串表示币种不明，只写数。
    static func money(_ cost: Double?, _ currency: String?) -> String {
        guard let c = cost, let cur = currency else { return "—" }
        let s = currencySymbol(cur)
        if c <= 0 { return s + "0" }
        if c < 0.0001 { return "<" + s + "0.0001" }
        if c < 0.01 { return s + number(c, digits: 4) }
        if c < 10_000 { return s + number(c, digits: 2) }
        return s + number(c, digits: 0, grouping: true)
    }

    /// token 数：一万以内原样，往上写「1.2 万」「3.45 亿」。
    static func tokens(_ n: UInt64) -> String {
        if n < 10_000 { return String(n) }
        if n < 100_000_000 { return number(Double(n) / 10_000, digits: 1) + " 万" }
        return number(Double(n) / 100_000_000, digits: 2) + " 亿"
    }

    /// 耗时：一秒以内写毫秒，往上写秒。
    static func latency(_ ms: UInt64) -> String {
        ms < 1000 ? "\(ms) 毫秒" : number(Double(ms) / 1000, digits: 1) + " 秒"
    }

    /// 单价写回字符串：去掉多余的 0（2.0 → 2，0.50 → 0.5）。
    static func price(_ v: Double) -> String {
        let f = NumberFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.numberStyle = .decimal
        f.usesGroupingSeparator = false
        f.minimumFractionDigits = 0
        f.maximumFractionDigits = 6
        return f.string(from: NSNumber(value: v)) ?? String(v)
    }

    /// 读一个单价：去掉空白，全角、逗号小数点都认。读不出来是 nil。
    static func parsePrice(_ raw: String) -> Double? {
        let s = raw.trimmingCharacters(in: .whitespaces)
            .replacingOccurrences(of: "，", with: ".")
            .replacingOccurrences(of: ",", with: ".")
            .replacingOccurrences(of: "．", with: ".")
        guard !s.isEmpty, let v = Double(s), v.isFinite else { return nil }
        return v
    }

    private static func isoParser(fractional: Bool) -> ISO8601DateFormatter {
        let f = ISO8601DateFormatter()
        f.formatOptions = fractional ? [.withInternetDateTime, .withFractionalSeconds] : [.withInternetDateTime]
        return f
    }

    private static let isoFractional = isoParser(fractional: true)
    private static let isoPlain = isoParser(fractional: false)

    private static func formatter(_ format: String) -> DateFormatter {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.calendar = Calendar(identifier: .gregorian)
        f.timeZone = TimeZone.current
        f.dateFormat = format
        return f
    }

    private static let timeFormat = formatter("MM-dd HH:mm:ss")
    private static let dayFormat = formatter("yyyy-MM-dd")

    /// ISO 时间换成本机时区的「12-09 14:03:27」；解析不了就原样给。
    static func time(_ iso: String) -> String {
        guard let d = isoFractional.date(from: iso) ?? isoPlain.date(from: iso) else { return iso }
        return timeFormat.string(from: d)
    }

    /// 本地日期 YYYY-MM-DD（UsageWindow 的 since / until）。
    static func day(_ d: Date) -> String {
        dayFormat.string(from: d)
    }

    /// 发起方的中文名。
    static func originLabel(_ o: TurnSource) -> String {
        switch o {
        case .user: return "对话"
        case .resume: return "续跑"
        case .autonomy: return "自主"
        }
    }

    /// 按发起方分组时，行的 key 是协议里的英文代码，换成中文；认不出的照内核给的 label。
    static func originKeyLabel(key: String, label: String) -> String {
        switch key.lowercased() {
        case "user": return "对话"
        case "resume": return "续跑"
        case "autonomy": return "自主"
        default: return label.isEmpty ? key : label
        }
    }

    /// 分组的叫法（页签上的字）。
    static func groupLabel(_ g: UsageGrouping) -> String {
        switch g {
        case .day: return "按天"
        case .model: return "模型"
        case .provider: return "供应商"
        case .session: return "会话"
        case .origin: return "发起方"
        }
    }

    /// 标识里用的名字（usage_group_DAY 等，同安卓 testTag 用的枚举名）。
    static func groupKey(_ g: UsageGrouping) -> String {
        switch g {
        case .day: return "DAY"
        case .model: return "MODEL"
        case .provider: return "PROVIDER"
        case .session: return "SESSION"
        case .origin: return "ORIGIN"
        }
    }
}

/// 用量的区间预设。since / until 是本地日期，闭区间（§1.17 D）。
enum UsageRangePreset: Hashable, CaseIterable {
    case today, last7, last30, thisMonth

    var label: String {
        switch self {
        case .today: return "今天"
        case .last7: return "近 7 天"
        case .last30: return "近 30 天"
        case .thisMonth: return "本月"
        }
    }

    /// 标识里用的名字（usage_range_TODAY 等，同安卓 testTag 用的枚举名）。
    var key: String {
        switch self {
        case .today: return "TODAY"
        case .last7: return "LAST_7"
        case .last30: return "LAST_30"
        case .thisMonth: return "THIS_MONTH"
        }
    }

    /// 起止两天（本地日期，含首尾）。
    func span(today now: Date = Date()) -> (since: Date, until: Date) {
        let cal = Calendar.current
        let today = cal.startOfDay(for: now)
        switch self {
        case .today:
            return (today, today)
        case .last7:
            return (cal.date(byAdding: .day, value: -6, to: today) ?? today, today)
        case .last30:
            return (cal.date(byAdding: .day, value: -29, to: today) ?? today, today)
        case .thisMonth:
            let first = cal.date(from: cal.dateComponents([.year, .month], from: today)) ?? today
            return (first, today)
        }
    }
}
