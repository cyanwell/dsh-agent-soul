import Foundation

/*
 * 远程提问卡的「表单」和「网址」两块纯逻辑（UI-CONTRACT §1.18 E，照安卓 RemoteCards.kt 的下半部分）：
 * - form：解析平铺的受限 JSON Schema（字符串、数字、布尔、字符串多选），本地先校验（必填、范围、枚举、格式）再交给引擎，
 *   引擎还会再校验一遍；
 * - url：把网址拆成主机名和完整网址给用户看（国际化域名给出编码后的样子），不预取。
 * 字段顺序要照 schema 原文：Foundation 的 JSONSerialization 不保字典顺序，所以这里带一个保序的小 JSON 解析器。
 */

// —— 保序 JSON ——

/// 对象的一项（键、值）。
struct RemoteJSONMember {
    let key: String
    let value: RemoteJSON
}

/// 解析出来的 JSON 值；对象保留原文的键顺序。
enum RemoteJSON {
    case object([RemoteJSONMember])
    case array([RemoteJSON])
    case string(String)
    case number(Double)
    case bool(Bool)
    case null

    /// 对象里的一项（同名取第一个）；不是对象时为 nil。
    subscript(key: String) -> RemoteJSON? {
        guard case let .object(members) = self else { return nil }
        return members.first(where: { $0.key == key })?.value
    }

    /// 非空白字符串。
    func str(_ key: String) -> String? {
        guard case let .string(s)? = self[key], !s.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
        return s
    }

    /// 数字。
    func num(_ key: String) -> Double? {
        guard case let .number(d)? = self[key], d.isFinite else { return nil }
        return d
    }

    /// 整数（超出范围的当没写）。
    func int(_ key: String) -> Int? {
        guard let d = num(key), abs(d) < 1e15 else { return nil }
        return Int(d)
    }

    /// 标量照原文转成字符串（枚举值、const 用）：字符串原样，数字整数不带小数点，布尔 true / false。
    var scalarText: String {
        switch self {
        case let .string(s): return s
        case let .number(d): return remoteFormatNumber(d)
        case let .bool(b): return b ? "true" : "false"
        case .null: return "null"
        case .object, .array: return ""
        }
    }
}

/// 保序的 JSON 解析器（只给提问卡的 schema 用）。整体解析不了返回 nil。
struct RemoteJSONParser {
    private let s: [Unicode.Scalar]
    private var i = 0

    private init(_ text: String) {
        s = Array(text.unicodeScalars)
    }

    static func parse(_ text: String) -> RemoteJSON? {
        var p = RemoteJSONParser(text)
        guard let v = p.value() else { return nil }
        p.skipSpace()
        return p.i == p.s.count ? v : nil
    }

    private mutating func skipSpace() {
        while i < s.count, s[i] == " " || s[i] == "\n" || s[i] == "\r" || s[i] == "\t" {
            i += 1
        }
    }

    private mutating func value() -> RemoteJSON? {
        skipSpace()
        guard i < s.count else { return nil }
        switch s[i] {
        case "{": return object()
        case "[": return array()
        case "\"": return string().map { RemoteJSON.string($0) }
        case "t": return literal("true", .bool(true))
        case "f": return literal("false", .bool(false))
        case "n": return literal("null", .null)
        default: return number()
        }
    }

    private mutating func literal(_ word: String, _ v: RemoteJSON) -> RemoteJSON? {
        for c in word.unicodeScalars {
            guard i < s.count, s[i] == c else { return nil }
            i += 1
        }
        return v
    }

    private mutating func object() -> RemoteJSON? {
        i += 1
        var members: [RemoteJSONMember] = []
        skipSpace()
        if i < s.count, s[i] == "}" {
            i += 1
            return .object(members)
        }
        while true {
            skipSpace()
            guard i < s.count, s[i] == "\"", let key = string() else { return nil }
            skipSpace()
            guard i < s.count, s[i] == ":" else { return nil }
            i += 1
            guard let v = value() else { return nil }
            members.append(RemoteJSONMember(key: key, value: v))
            skipSpace()
            guard i < s.count else { return nil }
            if s[i] == "," {
                i += 1
                continue
            }
            if s[i] == "}" {
                i += 1
                return .object(members)
            }
            return nil
        }
    }

    private mutating func array() -> RemoteJSON? {
        i += 1
        var items: [RemoteJSON] = []
        skipSpace()
        if i < s.count, s[i] == "]" {
            i += 1
            return .array(items)
        }
        while true {
            guard let v = value() else { return nil }
            items.append(v)
            skipSpace()
            guard i < s.count else { return nil }
            if s[i] == "," {
                i += 1
                continue
            }
            if s[i] == "]" {
                i += 1
                return .array(items)
            }
            return nil
        }
    }

    /// 读 4 位十六进制（\u 转义）。
    private mutating func hex4() -> UInt32? {
        guard i + 4 <= s.count else { return nil }
        var text = ""
        text.unicodeScalars.append(contentsOf: s[i..<(i + 4)])
        guard let v = UInt32(text, radix: 16) else { return nil }
        i += 4
        return v
    }

    private mutating func string() -> String? {
        i += 1
        var out = String.UnicodeScalarView()
        while i < s.count {
            let c = s[i]
            i += 1
            if c == "\"" { return String(out) }
            if c != "\\" {
                out.append(c)
                continue
            }
            guard i < s.count else { return nil }
            let e = s[i]
            i += 1
            switch e {
            case "\"": out.append("\"")
            case "\\": out.append("\\")
            case "/": out.append("/")
            case "b": out.append("\u{8}")
            case "f": out.append("\u{C}")
            case "n": out.append("\n")
            case "r": out.append("\r")
            case "t": out.append("\t")
            case "u":
                guard var code = hex4() else { return nil }
                // 代理对：高位后面跟着 \u 低位时拼成一个字符
                if (0xD800...0xDBFF).contains(code), i + 1 < s.count, s[i] == "\\", s[i + 1] == "u" {
                    i += 2
                    guard let low = hex4() else { return nil }
                    if (0xDC00...0xDFFF).contains(low) {
                        code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00)
                    }
                }
                out.append(Unicode.Scalar(code) ?? "\u{FFFD}")
            default:
                return nil
            }
        }
        return nil
    }

    private mutating func number() -> RemoteJSON? {
        let start = i
        while i < s.count, "+-.eE0123456789".unicodeScalars.contains(s[i]) {
            i += 1
        }
        guard i > start else { return nil }
        var text = ""
        text.unicodeScalars.append(contentsOf: s[start..<i])
        guard let d = Double(text), d.isFinite else { return nil }
        return .number(d)
    }
}

/// 数字的显示：整数不带小数点。
func remoteFormatNumber(_ d: Double) -> String {
    if d.truncatingRemainder(dividingBy: 1) == 0 && abs(d) < 1e15 {
        return String(Int64(d))
    }
    return String(d)
}

// —— 表单（受限 JSON Schema）——

/// 表单字段的种类：字符串、带枚举的字符串、数字、整数、布尔、字符串多选；别的手机上填不了。
enum RemoteFieldType: Equatable {
    case text, choice, number, integer, boolean, multi, unsupported
}

/// 一个枚举选项：值和显示名（enumNames / oneOf 的 title，没有就用值）。
struct RemoteFormChoice: Equatable {
    var value: String
    var label: String
}

struct RemoteFormField: Equatable {
    var name: String
    var label: String
    var description: String?
    var type: RemoteFieldType
    var required: Bool
    var choices: [RemoteFormChoice] = []
    /// 字符串的 format：email / uri / date / date-time。
    var format: String? = nil
    var min: Double? = nil
    var max: Double? = nil
    var minLength: Int? = nil
    var maxLength: Int? = nil
    var minItems: Int? = nil
    var maxItems: Int? = nil
    /// 字符串、枚举、数字的默认值（数字也按文字存，提交时再解析）。
    var defaultText: String? = nil
    var defaultBool: Bool? = nil
    var defaultMulti: [String]? = nil
}

struct RemoteFormSchema: Equatable {
    var title: String?
    var description: String?
    var fields: [RemoteFormField]
}

/// 解析平铺的受限 JSON Schema（type = object，properties 里每个字段是基本类型）。字段顺序照原文。
/// 整体解析不了返回 nil（卡片只给拒绝、取消）。
func remoteParseFormSchema(_ json: String?) -> RemoteFormSchema? {
    guard let text = json, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
          let root = RemoteJSONParser.parse(text), case .object = root else { return nil }
    var required = Set<String>()
    if case let .array(list)? = root["required"] {
        for v in list {
            if case let .string(name) = v { required.insert(name) }
        }
    }
    var fields: [RemoteFormField] = []
    if case let .object(props)? = root["properties"] {
        for m in props {
            if case .object = m.value {
                fields.append(remoteParseField(m.key, m.value, required: required.contains(m.key)))
            }
        }
    }
    return RemoteFormSchema(title: root.str("title"), description: root.str("description"), fields: fields)
}

private func remoteParseField(_ name: String, _ o: RemoteJSON, required: Bool) -> RemoteFormField {
    var f = RemoteFormField(name: name, label: o.str("title") ?? name, description: o.str("description"), type: .unsupported, required: required)
    let def = o["default"]
    switch o.str("type") ?? "" {
    case "string":
        if let choices = remoteParseChoices(o) {
            f.type = .choice
            f.choices = choices
            if case let .string(d)? = def, choices.contains(where: { $0.value == d }) { f.defaultText = d }
        } else {
            f.type = .text
            f.format = o.str("format")
            f.minLength = o.int("minLength")
            f.maxLength = o.int("maxLength")
            if case let .string(d)? = def { f.defaultText = d }
        }
    case "number", "integer":
        f.type = o.str("type") == "integer" ? .integer : .number
        f.min = o.num("minimum")
        f.max = o.num("maximum")
        if case let .number(d)? = def { f.defaultText = remoteFormatNumber(d) }
    case "boolean":
        f.type = .boolean
        if case let .bool(b)? = def { f.defaultBool = b }
    case "array":
        if let items = o["items"], let choices = remoteParseChoices(items) {
            f.type = .multi
            f.choices = choices
            f.minItems = o.int("minItems")
            f.maxItems = o.int("maxItems")
            if case let .array(list)? = def {
                f.defaultMulti = list.map { $0.scalarText }.filter { v in choices.contains(where: { $0.value == v }) }
            }
        }
    default:
        // 没写 type、但给了枚举的，按单选处理
        if let choices = remoteParseChoices(o) {
            f.type = .choice
            f.choices = choices
        }
    }
    return f
}

/// 枚举选项：enum（可带 enumNames 做显示名），或者 oneOf / anyOf 里的 {const, title}。都没有返回 nil。
private func remoteParseChoices(_ o: RemoteJSON) -> [RemoteFormChoice]? {
    if case let .array(values)? = o["enum"] {
        var names: [RemoteJSON] = []
        if case let .array(n)? = o["enumNames"] { names = n }
        var choices: [RemoteFormChoice] = []
        for (idx, v) in values.enumerated() {
            let value = v.scalarText
            var label = value
            if idx < names.count, case let .string(n) = names[idx], !n.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                label = n
            }
            choices.append(RemoteFormChoice(value: value, label: label))
        }
        return choices
    }
    var alt: [RemoteJSON]? = nil
    if case let .array(a)? = o["oneOf"] {
        alt = a
    } else if case let .array(a)? = o["anyOf"] {
        alt = a
    }
    guard let options = alt else { return nil }
    let list: [RemoteFormChoice] = options.compactMap { c -> RemoteFormChoice? in
        guard let constant = c["const"] else { return nil }
        let v = constant.scalarText
        return RemoteFormChoice(value: v, label: c.str("title") ?? v)
    }
    return list.isEmpty ? nil : list
}

func remoteFormatHint(_ format: String?) -> String? {
    switch format ?? "" {
    case "email": return "邮箱，例如 name@example.com"
    case "uri": return "完整网址，例如 https://example.com"
    case "date": return "日期，例如 2026-12-10"
    case "date-time": return "带时区的日期时间，例如 2026-12-10T14:30:00+08:00"
    default: return nil
    }
}

func remoteRangeHint(_ f: RemoteFormField) -> String? {
    switch f.type {
    case .number, .integer:
        var range: String? = nil
        if let lo = f.min, let hi = f.max {
            range = "范围 \(remoteFormatNumber(lo))～\(remoteFormatNumber(hi))"
        } else if let lo = f.min {
            range = "不小于 \(remoteFormatNumber(lo))"
        } else if let hi = f.max {
            range = "不大于 \(remoteFormatNumber(hi))"
        }
        let parts = [f.type == .integer ? "整数" : nil, range].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: "，")
    case .text:
        if let lo = f.minLength, let hi = f.maxLength { return "\(lo)～\(hi) 个字" }
        if let lo = f.minLength { return "至少 \(lo) 个字" }
        if let hi = f.maxLength { return "最多 \(hi) 个字" }
        return nil
    case .multi:
        if let lo = f.minItems, let hi = f.maxItems { return "选 \(lo)～\(hi) 项" }
        if let lo = f.minItems { return "至少选 \(lo) 项" }
        if let hi = f.maxItems { return "最多选 \(hi) 项" }
        return "可以多选"
    case .choice, .boolean, .unsupported:
        return nil
    }
}

/// 输入框下面的小字：说明、格式、范围。
func remoteFieldHint(_ f: RemoteFormField) -> String? {
    let parts = [f.description, remoteFormatHint(f.format), remoteRangeHint(f)].compactMap { $0 }
    return parts.isEmpty ? nil : parts.joined(separator: " · ")
}

private let remoteDayFormatter: DateFormatter = {
    let f = DateFormatter()
    f.locale = Locale(identifier: "en_US_POSIX")
    f.calendar = Calendar(identifier: .gregorian)
    f.timeZone = TimeZone(secondsFromGMT: 0)
    f.dateFormat = "yyyy-MM-dd"
    f.isLenient = false
    return f
}()

private func remoteIsDate(_ v: String) -> Bool {
    guard v.range(of: "^[0-9]{4}-[0-9]{2}-[0-9]{2}$", options: .regularExpression) != nil else { return false }
    return remoteDayFormatter.date(from: v) != nil
}

private func remoteIsDateTime(_ v: String) -> Bool {
    let plain = ISO8601DateFormatter()
    plain.formatOptions = [.withInternetDateTime]
    if plain.date(from: v) != nil { return true }
    let fractional = ISO8601DateFormatter()
    fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
    return fractional.date(from: v) != nil
}

private func remoteTextError(_ f: RemoteFormField, _ v: String) -> String? {
    let len = v.unicodeScalars.count
    if let lo = f.minLength, len < lo { return "至少 \(lo) 个字" }
    if let hi = f.maxLength, len > hi { return "最多 \(hi) 个字" }
    let ok: Bool
    switch f.format ?? "" {
    case "email": ok = v.range(of: "^[^@\\s]+@[^@\\s]+\\.[^@\\s]+$", options: .regularExpression) != nil
    case "uri": ok = URLComponents(string: v)?.scheme != nil
    case "date": ok = remoteIsDate(v)
    case "date-time": ok = remoteIsDateTime(v)
    default: ok = true
    }
    return ok ? nil : "格式不对：要" + (remoteFormatHint(f.format) ?? (f.format ?? ""))
}

/// 本地校验并组出 contentJson：一个对象，值只能是字符串、数字、布尔或字符串数组，键都在 schema 里。
/// 返回（各字段的错误，合格时的 JSON）。有错误时 JSON 为 nil，什么都不发。
/// 选填、没填的不放进去；布尔按用户眼前看到的开关值放。
func remoteBuildFormContent(
    _ schema: RemoteFormSchema,
    texts: [String: String],
    bools: [String: Bool],
    multis: [String: [String]]
) -> (errors: [String: String], json: String?) {
    var errs: [String: String] = [:]
    var out: [String: Any] = [:]
    for f in schema.fields {
        switch f.type {
        case .text:
            let raw = texts[f.name] ?? ""
            if raw.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                if f.required { errs[f.name] = "必填" }
                continue
            }
            // 有格式要求的去掉首尾空白再校验、再发；普通文字照原样
            let v = f.format != nil ? raw.trimmingCharacters(in: .whitespacesAndNewlines) : raw
            if let e = remoteTextError(f, v) {
                errs[f.name] = e
            } else {
                out[f.name] = v
            }
        case .choice:
            let v = texts[f.name] ?? ""
            if v.isEmpty {
                if f.required { errs[f.name] = "必选" }
            } else if !f.choices.contains(where: { $0.value == v }) {
                errs[f.name] = "要从选项里选"
            } else {
                out[f.name] = v
            }
        case .number, .integer:
            let s = (texts[f.name] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if s.isEmpty {
                if f.required { errs[f.name] = "必填" }
                continue
            }
            var value: Any? = nil
            var asDouble: Double = 0
            if f.type == .integer {
                if let n = Int64(s) {
                    value = NSNumber(value: n)
                    asDouble = Double(n)
                }
            } else if let d = Double(s), d.isFinite {
                value = NSNumber(value: d)
                asDouble = d
            }
            if value == nil {
                errs[f.name] = f.type == .integer ? "要填整数" : "要填数字"
            } else if let lo = f.min, asDouble < lo {
                errs[f.name] = "不能小于 \(remoteFormatNumber(lo))"
            } else if let hi = f.max, asDouble > hi {
                errs[f.name] = "不能大于 \(remoteFormatNumber(hi))"
            } else {
                out[f.name] = value
            }
        case .boolean:
            out[f.name] = NSNumber(value: bools[f.name] ?? f.defaultBool ?? false)
        case .multi:
            let picked = (multis[f.name] ?? []).filter { v in f.choices.contains(where: { $0.value == v }) }
            if picked.isEmpty {
                // 选填、一项没选：不放进去
                if f.required { errs[f.name] = "至少选一项" }
            } else if let lo = f.minItems, picked.count < lo {
                errs[f.name] = "至少选 \(lo) 项"
            } else if let hi = f.maxItems, picked.count > hi {
                errs[f.name] = "最多选 \(hi) 项"
            } else {
                out[f.name] = picked
            }
        case .unsupported:
            if f.required { errs[f.name] = "这一项手机上填不了" }
        }
    }
    guard errs.isEmpty else { return (errs, nil) }
    guard let data = try? JSONSerialization.data(withJSONObject: out, options: []),
          let json = String(data: data, encoding: .utf8) else { return (["": "表单没法组成 JSON"], nil) }
    return (errs, json)
}

/// 一张表单的填写状态。字段按 schema 的默认值预填；用户改了某一项，那一项的错误先消掉。
@MainActor
final class RemoteFormState: ObservableObject {
    let schema: RemoteFormSchema?
    @Published var texts: [String: String] = [:]
    @Published var bools: [String: Bool] = [:]
    @Published var multis: [String: [String]] = [:]
    /// 上一次「提交」时本地校验出的错误：字段名 → 说明。
    @Published private(set) var errors: [String: String] = [:]

    init(schema: RemoteFormSchema?) {
        self.schema = schema
        var t: [String: String] = [:]
        var b: [String: Bool] = [:]
        var m: [String: [String]] = [:]
        for f in schema?.fields ?? [] {
            if let d = f.defaultText { t[f.name] = d }
            if f.type == .boolean { b[f.name] = f.defaultBool ?? false }
            if let d = f.defaultMulti { m[f.name] = d }
        }
        texts = t
        bools = b
        multis = m
    }

    /// 按提问建一份（form 模式解析 schema；别的模式 schema 为空）。
    static func of(_ request: RemoteQuestion) -> RemoteFormState {
        RemoteFormState(schema: request.mode == "form" ? remoteParseFormSchema(request.schemaJson) : nil)
    }

    /// 本地校验：合格返回 contentJson；不合格把错误挂到各字段上，返回 nil。
    func submit() -> String? {
        guard let s = schema else { return nil }
        let r = remoteBuildFormContent(s, texts: texts, bools: bools, multis: multis)
        errors = r.errors
        return r.json
    }

    func clearError(_ name: String) {
        if errors[name] != nil { errors[name] = nil }
    }

    func setText(_ name: String, _ value: String) {
        texts[name] = value
        clearError(name)
    }

    /// 点了一个选项：单选再点一次已选的（选填时）就取消；多选按 schema 里的顺序增删。
    func pick(_ f: RemoteFormField, _ value: String) {
        if f.type == .multi {
            var cur = multis[f.name] ?? []
            if let i = cur.firstIndex(of: value) {
                cur.remove(at: i)
            } else {
                cur.append(value)
            }
            multis[f.name] = f.choices.map { $0.value }.filter { cur.contains($0) }
        } else if texts[f.name] == value && !f.required {
            texts[f.name] = nil
        } else {
            texts[f.name] = value
        }
        clearError(f.name)
    }
}

/// 页面上按 requestKey 留着各张表单：卡片在列表里滚出屏幕再滚回来，填的东西不丢；卡片收起后丢掉。
@MainActor
final class RemoteFormBank: ObservableObject {
    private var forms: [String: RemoteFormState] = [:]

    func form(for request: RemoteQuestion) -> RemoteFormState {
        if let f = forms[request.requestKey] { return f }
        let f = RemoteFormState.of(request)
        forms[request.requestKey] = f
        return f
    }

    func retain(_ keys: Set<String>) {
        forms = forms.filter { keys.contains($0.key) }
    }
}

// —— url 提问里的网址 ——

/// url 提问里的网址拆开来给用户看。
struct RemoteElicitUrl: Equatable {
    var url: String
    var host: String?
    /// 主机名编码成 ASCII 以后的样子（国际化域名用 punycode）；编码不了是 nil。
    var asciiHost: String?
    var scheme: String?
    var hasUserInfo: Bool

    var openable: Bool { (scheme == "https" || scheme == "http") && !(host ?? "").trimmingCharacters(in: .whitespaces).isEmpty }
    var secure: Bool { scheme == "https" }

    /// 交给系统浏览器的网址。主机名里有非英文字符时（iOS 16 的 URL 不收），换成编码后的主机名、其余非 ASCII 字符百分号编码。
    var launchURL: URL? {
        guard openable else { return nil }
        if let u = URL(string: url) { return u }
        var s = url
        if let h = host, let a = asciiHost, h != a, let sep = s.range(of: "://"), let r = s.range(of: h, range: sep.upperBound..<s.endIndex) {
            s.replaceSubrange(r, with: a)
        }
        let allowed = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-._~:/?#[]@!$&'()*+,;=%")
        guard let encoded = s.addingPercentEncoding(withAllowedCharacters: allowed) else { return nil }
        return URL(string: encoded)
    }
}

/// 拆网址：只做字面上的拆分，不联网、不预取。
func remoteParseElicitUrl(_ raw: String?) -> RemoteElicitUrl {
    let url = (raw ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    guard !url.isEmpty else { return RemoteElicitUrl(url: url, host: nil, asciiHost: nil, scheme: nil, hasUserInfo: false) }
    guard let sep = url.range(of: "://") else {
        // 没有「://」的（mailto: 之类）：只认出协议，没有主机名，手机不打开
        let scheme = url.range(of: ":").map { String(url[..<$0.lowerBound]).lowercased() }
        return RemoteElicitUrl(url: url, host: nil, asciiHost: nil, scheme: scheme, hasUserInfo: false)
    }
    let scheme = String(url[..<sep.lowerBound]).lowercased()
    let rest = url[sep.upperBound...]
    let authorityEnd = rest.firstIndex(where: { $0 == "/" || $0 == "?" || $0 == "#" }) ?? rest.endIndex
    let authority = rest[..<authorityEnd]
    var hostPort = authority
    var hasUserInfo = false
    if let at = authority.lastIndex(of: "@") {
        hasUserInfo = at > authority.startIndex
        hostPort = authority[authority.index(after: at)...]
    }
    var host: String
    if hostPort.hasPrefix("[") {
        // IPv6：[地址]:端口
        if let close = hostPort.firstIndex(of: "]") {
            host = String(hostPort[...close])
        } else {
            host = String(hostPort)
        }
    } else if let colon = hostPort.firstIndex(of: ":") {
        host = String(hostPort[..<colon])
    } else {
        host = String(hostPort)
    }
    host = host.trimmingCharacters(in: .whitespaces)
    let h: String? = host.isEmpty ? nil : host
    return RemoteElicitUrl(url: url, host: h, asciiHost: h.flatMap(remoteAsciiHost), scheme: scheme, hasUserInfo: hasUserInfo)
}

/// 主机名转 ASCII（IDNA 的简化版：全角句点当分隔，非 ASCII 的段小写后用 punycode 编码，加 xn-- 前缀）。
func remoteAsciiHost(_ host: String) -> String? {
    let normalized = host
        .replacingOccurrences(of: "。", with: ".")
        .replacingOccurrences(of: "．", with: ".")
        .replacingOccurrences(of: "｡", with: ".")
    var labels: [String] = []
    for label in normalized.split(separator: ".", omittingEmptySubsequences: false) {
        let l = String(label)
        if l.unicodeScalars.allSatisfy({ $0.isASCII }) {
            labels.append(l)
        } else {
            guard let p = remotePunycode(l.lowercased()) else { return nil }
            labels.append("xn--" + p)
        }
    }
    return labels.joined(separator: ".")
}

/// Punycode 编码（RFC 3492）。
func remotePunycode(_ input: String) -> String? {
    let base = 36, tMin = 1, tMax = 26, skew = 38, damp = 700
    let codes = input.unicodeScalars.map { Int($0.value) }
    var output = String(String.UnicodeScalarView(input.unicodeScalars.filter { $0.isASCII }))
    let basic = output.unicodeScalars.count
    var handled = basic
    if basic > 0 { output.append("-") }
    var n = 128
    var delta = 0
    var bias = 72

    func digit(_ d: Int) -> Character {
        let v = d < 26 ? 97 + d : 22 + d
        return Character(Unicode.Scalar(UInt8(v)))
    }

    func adapt(_ deltaIn: Int, _ points: Int, _ first: Bool) -> Int {
        var d = first ? deltaIn / damp : deltaIn / 2
        d += d / points
        var k = 0
        while d > ((base - tMin) * tMax) / 2 {
            d /= base - tMin
            k += base
        }
        return k + (base - tMin + 1) * d / (d + skew)
    }

    while handled < codes.count {
        guard let m = codes.filter({ $0 >= n }).min() else { return nil }
        let (step, overflow) = (m - n).multipliedReportingOverflow(by: handled + 1)
        if overflow { return nil }
        delta += step
        n = m
        for c in codes {
            if c < n { delta += 1 }
            if c == n {
                var q = delta
                var k = base
                while true {
                    let t = k <= bias ? tMin : (k >= bias + tMax ? tMax : k - bias)
                    if q < t { break }
                    output.append(digit(t + (q - t) % (base - t)))
                    q = (q - t) / (base - t)
                    k += base
                }
                output.append(digit(q))
                bias = adapt(delta, handled + 1, handled == basic)
                delta = 0
                handled += 1
            }
        }
        delta += 1
        n += 1
    }
    return output
}
