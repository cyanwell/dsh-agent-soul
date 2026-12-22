import Foundation

/*
 * 导入社区主题包的本地审核（U-14），照安卓 ui/theme/community/SoulthemeAudit.kt 逐条移植（规则、代码、文案都一样）。
 * 规则出处是电脑端 v4.2.4 src/web/theme-audit.mjs 的三红线，手机只做其中一部分：
 * - 解析：严格 JSON（重复键直接拒），文件不超过 256 KB；
 * - R2 清单头部：危险键、schema、id 格式、保留 id、和手机 12 套旗舰重名、包和清单的 schema 配对；colorScheme 写了就必须是 dark / light，没写按画布亮度推断（U-39）；v1.2 的 shell_profile 列为已忽略（U-38）；
 * - R1：核心色值、正文 / 次要文字 / 强调色、代码文字、边框、输入框和浮层上的主文字、弱化文字的对比度（不查 tokens.controls）；
 * - R3：名称、短标签、surface.style、几何范围、切角四个数。
 * 背景图、字体、SVG、外部资源、包里的资源、伴随立绘、动效覆盖一律忽略并列给用户看；不校验包的 sha256。
 * 字数按 UTF-16 算（同 JS 的 length），不按字形簇。
 * 单测：AgentSoulTests/Theme/SoulthemeAuditTests 用同一份标准答案（电脑端 theme-audit.mjs 跑出来的 fixtures.json）。
 */

struct AuditIssue: Equatable {
    var code: String
    var path: String
    var message: String
}

/// 审核通过、要存下来的主题：色值都已经解析成 ARGB。
struct CommunityTheme: Equatable, Codable, Identifiable {
    var id: String
    var name: String
    var shortLabel: String
    var isLight: Bool
    var author: String
    var version: String
    /// 槽位 → ARGB（0xAARRGGBB）。槽位名见 ThemeSlots。
    var colors: [String: UInt32]
    var radiusPx: Double
    var borderWidthPx: Double
}

struct SoulthemeReport: Equatable {
    var blockers: [AuditIssue]
    var advisories: [AuditIssue]
    var ignored: [String]
    var isPackage: Bool
    var theme: CommunityTheme?
    var ok: Bool { blockers.isEmpty }
}

enum ThemeSlots {
    static let void = "surface.void"
    static let canvas = "surface.canvas"
    static let card = "surface.card"
    static let elevated = "surface.elevated"
    static let input = "surface.input"
    static let codeBg = "surface.code"
    static let glass = "surface.glass"
    static let glassStrong = "surface.glassStrong"
    static let textPrimary = "text.primary"
    static let textSecondary = "text.secondary"
    static let textMuted = "text.muted"
    static let textCode = "text.code"
    static let accentPrimary = "accent.primary"
    static let accentSecondary = "accent.secondary"
    static let accentHighlight = "accent.highlight"
    static let accentWarm = "accent.warm"
    static let ok = "semantic.ok"
    static let warn = "semantic.warn"
    static let err = "semantic.err"
    static let info = "semantic.info"
    static let borderSubtle = "border.subtle"
    static let borderDefault = "border.default"
    static let borderGlow = "border.glow"
    static let seal = "decor.seal"

    static let all: [String] = [
        void, canvas, card, elevated, input, codeBg, glass, glassStrong,
        textPrimary, textSecondary, textMuted, textCode,
        accentPrimary, accentSecondary, accentHighlight, accentWarm,
        ok, warn, err, info, borderSubtle, borderDefault, borderGlow, seal,
    ]
}

enum SoulthemeAudit {
    static let maxBytes = 256 * 1024
    static let textMin = 4.5
    static let flagshipAdvisory = 7.0
    static let borderMin = 1.65
    static let mutedMin = 3.0

    private static let themeV1 = "agentsoul.theme/v1"
    private static let themeV11 = "agentsoul.theme/v1.1"
    private static let pkgV1 = "agentsoul.soultheme/v1"
    private static let pkgV11 = "agentsoul.soultheme/v1.1"
    private static let forbiddenKeys: Set<String> = ["__proto__", "constructor", "prototype"]
    private static let reservedIds: Set<String> = [
        "exports", "pr-submissions", "_exports", "_pr-submissions", "_internal", "backups", "staging", "tmp", "cache", "store", "runtime",
    ]
    private static let surfaceStyles: Set<String> = ["glass", "liquid-glass", "paper", "chamfer", "bookmark", "double-rim", "solid"]
    private static let geometry: [(String, Double, Double)] = [
        ("radiusPx", 0, 36), ("glassBlurPx", 0, 48), ("borderWidthPx", 0.5, 4),
        ("chamferPx", 0, 24), ("doubleRimInsetPx", 0, 12), ("noiseAmount", 0, 0.2),
    ]

    /// id 规则：^[a-z0-9][a-z0-9_-]{0,63}$
    static func validId(_ id: String) -> Bool {
        let u = Array(id.unicodeScalars)
        guard !u.isEmpty, u.count <= 64 else { return false }
        func ok(_ c: Unicode.Scalar, first: Bool) -> Bool {
            if ("a"..."z").contains(c) || ("0"..."9").contains(c) { return true }
            return !first && (c == "_" || c == "-")
        }
        for (i, c) in u.enumerated() where !ok(c, first: i == 0) { return false }
        return true
    }

    private static func len(_ s: String) -> Int { s.utf16.count }

    private static func fmt(_ r: Double) -> String { String(format: "%.2f", r) }

    /// 审核一份文件的原文。builtinIds：手机旗舰主题的 id（重名一律拒）。
    static func audit(_ raw: String, builtinIds: Set<String>) -> SoulthemeReport {
        var blockers: [AuditIssue] = []
        var advisories: [AuditIssue] = []
        var ignored: [String] = []
        func block(_ code: String, _ path: String, _ msg: String) { blockers.append(AuditIssue(code: code, path: path, message: msg)) }

        let text = raw.hasPrefix("\u{FEFF}") ? String(raw.dropFirst()) : raw
        if text.utf8.count > maxBytes {
            block("R2_MANIFEST_OVERSIZED", "/", "文件超过 256 KB")
            return SoulthemeReport(blockers: blockers, advisories: advisories, ignored: ignored, isPackage: false, theme: nil)
        }
        let root: Any?
        do {
            root = try StrictJson.parse(text)
        } catch {
            block("JSON_INVALID", "/", "不是合法的 JSON：\((error as? StrictJson.ParseError)?.message ?? "\(error)")")
            return SoulthemeReport(blockers: blockers, advisories: advisories, ignored: ignored, isPackage: false, theme: nil)
        }
        guard let top = root as? [String: Any?] else {
            block("R2_MANIFEST_NOT_OBJECT", "/", "文件内容必须是一个 JSON 对象")
            return SoulthemeReport(blockers: blockers, advisories: advisories, ignored: ignored, isPackage: false, theme: nil)
        }
        if hasDangerousKey(top, 0) { block("R2_DANGEROUS_KEYS", "/", "含有 __proto__ / constructor / prototype 这类危险键") }

        let pkgSchema = top["schema"] as? String
        let isPackage = pkgSchema?.hasPrefix("agentsoul.soultheme/") == true
        let manifest: [String: Any?]
        if isPackage {
            if pkgSchema != pkgV1 && pkgSchema != pkgV11 { block("UNSUPPORTED_PACKAGE_SCHEMA", "/schema", "不认识的主题包版本：\(pkgSchema ?? "")") }
            guard let m = top["manifest"] as? [String: Any?] else {
                block("PACKAGE_MANIFEST_MISSING", "/manifest", "主题包里没有清单（manifest）")
                return SoulthemeReport(blockers: blockers, advisories: advisories, ignored: ignored, isPackage: true, theme: nil)
            }
            let ms = m["schema"] as? String
            if pkgSchema == pkgV1 && ms != themeV1 { block("R2_SCHEMA_PAIR_MISMATCH", "/manifest/schema", "v1 的包要配 v1 的清单") }
            if pkgSchema == pkgV11 && ms != themeV11 { block("R2_SCHEMA_PAIR_MISMATCH", "/manifest/schema", "v1.1 的包要配 v1.1 的清单") }
            if let a = top["assets"] as? [String: Any?], !a.isEmpty { ignored.append("包里的资源（\(a.count) 个：图片、字体等）") }
            manifest = m
        } else {
            manifest = top
        }

        let schema = manifest["schema"] as? String
        if schema != themeV1 && schema != themeV11 { block("UNSUPPORTED_THEME_SCHEMA", "/schema", "不认识的主题清单版本：\(schema ?? "")") }

        let id = ((manifest["id"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if !validId(id) || forbiddenKeys.contains(id) {
            block("R2_INVALID_THEME_ID", "/id", "主题 id「\(id)」不合规：只能用小写字母、数字、- 和 _，最长 64 个字")
        } else if reservedIds.contains(id.lowercased()) {
            block("R2_RESERVED_THEME_ID", "/id", "主题 id「\(id)」是保留字")
        } else if builtinIds.contains(id) {
            block("R2_BUILTIN_ID_COLLISION", "/id", "主题 id「\(id)」和内置旗舰主题重名")
        }

        // 明暗：写了就要是 dark / light（不分大小写），没写（顶层和 meta 里都没有）按画布亮度判断，同电脑端运行时
        let meta = manifest["meta"] as? [String: Any?]
        let topHasScheme = manifest.keys.contains("colorScheme")
        let schemeDeclared = topHasScheme || (meta?.keys.contains("colorScheme") ?? false)
        let schemeRaw: Any?? = topHasScheme ? manifest["colorScheme"] : meta?["colorScheme"]
        let scheme = ((schemeRaw ?? nil) as? String)?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if schemeDeclared && scheme != "dark" && scheme != "light" {
            block("MOBILE_COLOR_SCHEME_INVALID", "/colorScheme", "colorScheme 要写 dark 或 light；不写的话按画布亮度自动判断")
        }

        let tokens = (manifest["tokens"] as? [String: Any?]) ?? [:]
        let colors = redline1(tokens, &blockers, &advisories)
        redline3(manifest, &blockers, &advisories)

        if let backdrop = manifest["backdrop"] as? [String: Any?] {
            if isPresent(backdrop["image"]) || isPresent(backdrop["fallbackAsset"]) { ignored.append("背景图") }
            if isPresent(backdrop["ambient"]) || isPresent(backdrop["scrim"]) { ignored.append("环境光和遮罩渐变") }
        }
        if isPresent(manifest["fonts"]) || isPresent(manifest["typography"]) { ignored.append("字体") }
        if let ea = manifest["externalAssets"] as? [String: Any?], !ea.isEmpty { ignored.append("外部资源（\(ea.count) 个）") }
        if isPresent(manifest["companion"]) || isPresent(manifest["sceneSlots"]) { ignored.append("伴随立绘和场景") }
        if isPresent(manifest["motion"]) { ignored.append("动效设置（手机按自己的动效档）") }
        if isPresent(manifest["preview"]) { ignored.append("预览图") }
        if isPresent(manifest["shell_profile"]) || isPresent(manifest["shellProfile"]) { ignored.append("界面壳声明（shell_profile，手机没有壳层）") }
        if isPresent(tokens["controls"]) { ignored.append("控件配色（tokens.controls，手机控件跟主色走）") }
        if let acc = tokens["accent"] as? [String: Any?], isPresent(acc["gradient"]) || isPresent(acc["glow"]) { ignored.append("强调色渐变和光晕") }

        var theme: CommunityTheme? = nil
        if blockers.isEmpty, let c = colors {
            let surf = (manifest["surface"] as? [String: Any?]) ?? [:]
            func s(_ k: String) -> String { ((manifest[k] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines) }
            theme = CommunityTheme(
                id: id, name: s("name"), shortLabel: s("shortLabel"), isLight: schemeDeclared ? scheme == "light" : inferLight(tokens),
                author: String(s("author").prefix(80)), version: String(s("version").prefix(32)),
                colors: c, radiusPx: num(surf["radiusPx"] ?? nil) ?? 12, borderWidthPx: num(surf["borderWidthPx"] ?? nil) ?? 1
            )
        }
        return SoulthemeReport(blockers: blockers, advisories: advisories, ignored: ignored, isPackage: isPackage, theme: theme)
    }

    /// JSON 里写了（不是缺失也不是 null）。
    private static func isPresent(_ v: Any??) -> Bool {
        guard let inner = v, let x = inner else { return false }
        return !(x is NSNull)
    }

    private static func redline1(_ tokens: [String: Any?], _ blockers: inout [AuditIssue], _ advisories: inout [AuditIssue]) -> [String: UInt32]? {
        func group(_ n: String) -> [String: Any?] { (tokens[n] as? [String: Any?]) ?? [:] }
        let surface = group("surface"), text = group("text"), accent = group("accent"), border = group("border")
        func col(_ g: [String: Any?], _ k: String) -> Rgba? { parseColor(g[k] ?? nil) }
        guard let canvasRaw = col(surface, "canvas"), let cardRaw = col(surface, "card"), let primaryRaw = col(text, "primary"),
              let secondaryRaw = col(text, "secondary"), let accentRaw = col(accent, "primary") else {
            blockers.append(AuditIssue(code: "R1_CORE_TOKENS_MISSING", path: "/tokens", message: "缺少核心色值（surface.canvas、surface.card、text.primary、text.secondary、accent.primary）"))
            return nil
        }
        let black = Rgba(r: 0, g: 0, b: 0, a: 1)
        let canvas = canvasRaw.a < 1 ? compositeOver(canvasRaw, black) : canvasRaw
        let card = cardRaw.a < 1 ? compositeOver(cardRaw, canvas) : cardRaw
        let pairs: [(String, Rgba, Rgba, Bool)] = [
            ("/tokens/text/primary", primaryRaw, canvas, true), ("/tokens/text/primary", primaryRaw, card, true),
            ("/tokens/text/secondary", secondaryRaw, canvas, false), ("/tokens/text/secondary", secondaryRaw, card, false),
            ("/tokens/accent/primary", accentRaw, canvas, false), ("/tokens/accent/primary", accentRaw, card, false),
        ]
        for (path, fg, bg, isPrimary) in pairs {
            let r = contrastRatio(fg, bg)
            if r < textMin {
                blockers.append(AuditIssue(code: "R1_TEXT_CONTRAST", path: path, message: "对比度 \(fmt(r)):1，低于 \(textMin):1"))
            } else if r < flagshipAdvisory && isPrimary {
                advisories.append(AuditIssue(code: "R1_FLAGSHIP_CONTRAST_ADVISORY", path: path, message: "对比度 \(fmt(r)):1，旗舰标准建议 ≥ 7:1"))
            }
        }
        let codeText = col(text, "code") ?? primaryRaw
        let codeBgRaw = col(surface, "code") ?? canvas
        let codeBg = codeBgRaw.a < 1 ? compositeOver(codeBgRaw, canvas) : codeBgRaw
        let codeRatio = contrastRatio(codeText, codeBg)
        if codeRatio < textMin {
            blockers.append(AuditIssue(code: "R1_CODE_TEXT_CONTRAST", path: "/tokens/text/code", message: "代码文字对比度 \(fmt(codeRatio)):1，低于 \(textMin):1"))
        } else if codeRatio < flagshipAdvisory {
            advisories.append(AuditIssue(code: "R1_FLAGSHIP_CODE_CONTRAST_ADVISORY", path: "/tokens/text/code", message: "代码文字对比度 \(fmt(codeRatio)):1，旗舰标准建议 ≥ 7:1"))
        }
        if let b = col(border, "default") {
            let onCanvas = contrastRatio(b, canvas), onCard = contrastRatio(b, card)
            if onCanvas < borderMin { blockers.append(AuditIssue(code: "R1_BORDER_CONTRAST", path: "/tokens/border/default", message: "边框在画布上对比度 \(fmt(onCanvas)):1，低于 \(borderMin):1")) }
            if onCard < borderMin { blockers.append(AuditIssue(code: "R1_BORDER_CONTRAST", path: "/tokens/border/default", message: "边框在卡片上对比度 \(fmt(onCard)):1，低于 \(borderMin):1")) }
        } else {
            blockers.append(AuditIssue(code: "R1_BORDER_DEFAULT_MISSING", path: "/tokens/border/default", message: "缺少 border.default"))
        }
        let inputRaw = col(surface, "input") ?? canvas
        let input = inputRaw.a < 1 ? compositeOver(inputRaw, canvas) : inputRaw
        let elevatedRaw = col(surface, "elevated") ?? card
        let elevated = elevatedRaw.a < 1 ? compositeOver(elevatedRaw, card) : elevatedRaw
        let muted = col(text, "muted") ?? secondaryRaw
        let onInput = contrastRatio(primaryRaw, input), onElevated = contrastRatio(primaryRaw, elevated)
        let mutedOnCard = contrastRatio(muted, card), mutedOnInput = contrastRatio(muted, input)
        if onInput < textMin { blockers.append(AuditIssue(code: "R1_INPUT_TEXT_CONTRAST", path: "/tokens/surface/input", message: "输入框上主文字对比度 \(fmt(onInput)):1，低于 \(textMin):1")) }
        if onElevated < textMin { blockers.append(AuditIssue(code: "R1_ELEVATED_TEXT_CONTRAST", path: "/tokens/surface/elevated", message: "浮层上主文字对比度 \(fmt(onElevated)):1，低于 \(textMin):1")) }
        if mutedOnCard < mutedMin {
            blockers.append(AuditIssue(code: "R1_MUTED_TEXT_CONTRAST", path: "/tokens/text/muted", message: "弱化文字在卡片上对比度 \(fmt(mutedOnCard)):1，低于 \(mutedMin):1"))
        } else if mutedOnCard < textMin {
            advisories.append(AuditIssue(code: "R1_MUTED_TEXT_ADVISORY", path: "/tokens/text/muted", message: "弱化文字在卡片上对比度 \(fmt(mutedOnCard)):1，正文建议 ≥ \(textMin):1"))
        }
        if mutedOnInput < mutedMin { blockers.append(AuditIssue(code: "R1_MUTED_INPUT_CONTRAST", path: "/tokens/text/muted", message: "弱化文字在输入框上对比度 \(fmt(mutedOnInput)):1，低于 \(mutedMin):1")) }

        var out: [String: UInt32] = [:]
        for slot in ThemeSlots.all {
            let parts = slot.split(separator: ".", maxSplits: 1).map(String.init)
            if let c = col(group(parts[0]), parts[1]) { out[slot] = c.argb }
        }
        return out
    }

    private static func redline3(_ manifest: [String: Any?], _ blockers: inout [AuditIssue], _ advisories: inout [AuditIssue]) {
        let name = ((manifest["name"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if name.isEmpty || len(name) > 80 { blockers.append(AuditIssue(code: "R3_NAME_LENGTH", path: "/name", message: "名称要 1 到 80 个字（现在 \(len(name)) 个）")) }
        let short = ((manifest["shortLabel"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if !short.isEmpty {
            if len(short) > 16 || short.contains(where: { $0 == "\r" || $0 == "\n" || $0 == "\t" }) {
                blockers.append(AuditIssue(code: "R3_SHORT_LABEL_TOO_LONG", path: "/shortLabel", message: "短标签最多 16 个字（现在 \(len(short)) 个）"))
            } else if len(short) > 8 {
                advisories.append(AuditIssue(code: "R3_SHORT_LABEL_RECOMMENDED_LENGTH", path: "/shortLabel", message: "短标签超过 8 个字，窄的地方会被截断"))
            }
        }
        let surf = (manifest["surface"] as? [String: Any?]) ?? [:]
        if let st = surf["style"] ?? nil, !(st is NSNull) {
            let s = (st as? String) ?? "\(st)"
            if !surfaceStyles.contains(s) { blockers.append(AuditIssue(code: "R3_SURFACE_STYLE_UNSUPPORTED", path: "/surface/style", message: "不认识的 surface.style：\(s)")) }
        }
        for (field, lo, hi) in geometry {
            guard let v = surf[field] ?? nil, !(v is NSNull) else { continue }
            if let n = num(v), n >= lo, n <= hi { continue }
            blockers.append(AuditIssue(code: "R3_GEOMETRY_OUT_OF_RANGE", path: "/surface/\(field)", message: "surface.\(field) 要在 \(lo) 到 \(hi) 之间"))
        }
        if let c = surf["chamferCorners"] ?? nil, !(c is NSNull) {
            let list = c as? [Any?]
            let bad = list == nil || list!.count != 4 || list!.contains(where: { x in num(x).map { $0 < 0 || $0 > 24 } ?? true })
            if bad { blockers.append(AuditIssue(code: "R3_CHAMFER_CORNERS_INVALID", path: "/surface/chamferCorners", message: "surface.chamferCorners 要是 4 个 0 到 24 之间的数")) }
        }
    }

    private static func hasDangerousKey(_ v: Any?, _ depth: Int) -> Bool {
        if depth > 12 { return false }
        if let m = v as? [String: Any?] { return m.contains { forbiddenKeys.contains($0.key) || hasDangerousKey($0.value, depth + 1) } }
        if let a = v as? [Any?] { return a.contains { hasDangerousKey($0, depth + 1) } }
        return false
    }

    /// JSON 里的数或数字字符串 → Double（同 JS 的 Number(x) 对这两种给的有限值）。
    static func num(_ v: Any?) -> Double? {
        if let d = v as? Double { return d.isFinite ? d : nil }
        if let i = v as? Int64 { return Double(i) }
        if let s = v as? String { return Double(s.trimmingCharacters(in: .whitespaces)).flatMap { $0.isFinite ? $0 : nil } }
        return nil
    }

    // —— 颜色（同电脑端 parseColor / compositeOver / relativeLuminance / contrastRatio）——

    struct Rgba: Equatable {
        var r: Double, g: Double, b: Double, a: Double
        var argb: UInt32 {
            func c(_ x: Double) -> UInt32 { UInt32(min(255, max(0, x)).rounded()) }
            let alpha = UInt32((min(1, max(0, a)) * 255).rounded())
            return (alpha << 24) | (c(r) << 16) | (c(g) << 8) | c(b)
        }
    }

    static func parseColor(_ input: Any?) -> Rgba? {
        guard let raw = input as? String else { return nil }
        let s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if s.isEmpty { return nil }
        if s.hasPrefix("#") {
            let h = Array(s.dropFirst())
            guard h.allSatisfy({ $0.isHexDigit }) else { return nil }
            func x(_ i: Int, _ n: Int) -> Double {
                let t = n == 1 ? String([h[i], h[i]]) : String(h[i..<(i + n)])
                return Double(Int(t, radix: 16) ?? 0)
            }
            switch h.count {
            case 3: return Rgba(r: x(0, 1), g: x(1, 1), b: x(2, 1), a: 1)
            case 4: return Rgba(r: x(0, 1), g: x(1, 1), b: x(2, 1), a: x(3, 1) / 255)
            case 6: return Rgba(r: x(0, 2), g: x(2, 2), b: x(4, 2), a: 1)
            case 8: return Rgba(r: x(0, 2), g: x(2, 2), b: x(4, 2), a: x(6, 2) / 255)
            default: return nil
            }
        }
        let pattern = #"^rgba?\(\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)(?:\s*,\s*([+-]?\d*(?:\.\d+)?))?\s*\)$"#
        guard let re = try? NSRegularExpression(pattern: pattern, options: [.caseInsensitive]),
              let m = re.firstMatch(in: s, range: NSRange(s.startIndex..., in: s)) else { return nil }
        func g(_ i: Int) -> String? { Range(m.range(at: i), in: s).map { String(s[$0]) } }
        guard let r = g(1).flatMap(Double.init), let gg = g(2).flatMap(Double.init), let b = g(3).flatMap(Double.init) else { return nil }
        let aText = g(4)
        // JS 的 Number('') 是 0：rgba(1,2,3,) 这种写法电脑端当透明度 0
        let a: Double
        if let t = aText { if t.isEmpty { a = 0 } else if let v = Double(t) { a = v } else { return nil } } else { a = 1 }
        guard (0...255).contains(r), (0...255).contains(gg), (0...255).contains(b), (0...1).contains(a) else { return nil }
        return Rgba(r: r, g: gg, b: b, a: a)
    }

    static func compositeOver(_ fg: Rgba, _ bg: Rgba) -> Rgba {
        let alpha = min(1, max(0, fg.a))
        if alpha >= 0.999 { return Rgba(r: fg.r, g: fg.g, b: fg.b, a: 1) }
        let inv = 1 - alpha
        return Rgba(r: fg.r * alpha + bg.r * inv, g: fg.g * alpha + bg.g * inv, b: fg.b * alpha + bg.b * inv, a: 1)
    }

    /// 没写 colorScheme 时判断明暗：画布（没有就用 surface.void）的相对亮度 ≥ 0.5 算浅色；都没有按深色。
    static func inferLight(_ tokens: [String: Any?]) -> Bool {
        guard let surface = tokens["surface"] as? [String: Any?],
              let bg = parseColor(surface["canvas"] ?? nil) ?? parseColor(surface["void"] ?? nil) else { return false }
        return luminance(bg) >= 0.5
    }

    private static func luminance(_ c: Rgba) -> Double {
        func lin(_ v: Double) -> Double {
            let s = min(255, max(0, v)) / 255
            return s <= 0.04045 ? s / 12.92 : pow((s + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
    }

    static func contrastRatio(_ fgIn: Rgba, _ bgIn: Rgba) -> Double {
        let bg = bgIn.a < 1 ? compositeOver(bgIn, Rgba(r: 0, g: 0, b: 0, a: 1)) : bgIn
        let fg = fgIn.a < 1 ? compositeOver(fgIn, bg) : fgIn
        let l1 = luminance(fg), l2 = luminance(bg)
        return (max(l1, l2) + 0.05) / (min(l1, l2) + 0.05)
    }
}

/// 严格的 JSON 解析：同一个对象里重复的键直接报错，嵌套最多 64 层。
/// 对象 → [String: Any?]，数组 → [Any?]，整数 → Int64，其余数 → Double，null → NSNull。
enum StrictJson {
    struct ParseError: Error { var message: String }

    static func parse(_ text: String) throws -> Any? {
        var p = Parser(s: Array(text.utf16))
        p.ws()
        let v = try p.value(0)
        p.ws()
        if p.i != p.s.count { throw ParseError(message: "第 \(p.i) 个字符后面还有多余的内容") }
        return v
    }

    private struct Parser {
        let s: [UInt16]
        var i = 0

        init(s: [UInt16]) { self.s = s }

        mutating func ws() {
            while i < s.count, s[i] == 0x20 || s[i] == 0x0A || s[i] == 0x0D || s[i] == 0x09 { i += 1 }
        }

        mutating func value(_ depth: Int) throws -> Any? {
            if depth > 64 { throw ParseError(message: "嵌套太深") }
            guard i < s.count else { throw ParseError(message: "意外的结尾") }
            switch s[i] {
            case 0x7B: return try obj(depth)
            case 0x5B: return try arr(depth)
            case 0x22: return try str()
            case 0x74: return try lit("true", true)
            case 0x66: return try lit("false", false)
            case 0x6E: return try lit("null", NSNull())
            default:
                if s[i] == 0x2D || (0x30...0x39).contains(s[i]) { return try number() }
                throw ParseError(message: "第 \(i) 个字符不认识")
            }
        }

        mutating func lit(_ word: String, _ v: Any) throws -> Any {
            let w = Array(word.utf16)
            guard i + w.count <= s.count, Array(s[i..<(i + w.count)]) == w else { throw ParseError(message: "第 \(i) 个字符附近不认识") }
            i += w.count
            return v
        }

        mutating func obj(_ depth: Int) throws -> [String: Any?] {
            i += 1
            var m: [String: Any?] = [:]
            ws()
            if i < s.count, s[i] == 0x7D { i += 1; return m }
            while true {
                ws()
                guard i < s.count, s[i] == 0x22 else { throw ParseError(message: "第 \(i) 个字符处要一个键名") }
                let k = try str()
                if m.keys.contains(k) { throw ParseError(message: "重复的键：\(k)") }
                ws()
                guard i < s.count, s[i] == 0x3A else { throw ParseError(message: "第 \(i) 个字符处缺冒号") }
                i += 1
                ws()
                m[k] = try value(depth + 1)
                ws()
                if i < s.count, s[i] == 0x2C { i += 1; continue }
                if i < s.count, s[i] == 0x7D { i += 1; return m }
                throw ParseError(message: "第 \(i) 个字符处要逗号或右花括号")
            }
        }

        mutating func arr(_ depth: Int) throws -> [Any?] {
            i += 1
            var out: [Any?] = []
            ws()
            if i < s.count, s[i] == 0x5D { i += 1; return out }
            while true {
                ws()
                out.append(try value(depth + 1))
                ws()
                if i < s.count, s[i] == 0x2C { i += 1; continue }
                if i < s.count, s[i] == 0x5D { i += 1; return out }
                throw ParseError(message: "第 \(i) 个字符处要逗号或右方括号")
            }
        }

        mutating func str() throws -> String {
            i += 1
            var b: [UInt16] = []
            while true {
                guard i < s.count else { throw ParseError(message: "字符串没有结尾") }
                let c = s[i]
                i += 1
                if c == 0x22 { return String(decoding: b, as: UTF16.self) }
                if c == 0x5C {
                    guard i < s.count else { throw ParseError(message: "字符串没有结尾") }
                    let e = s[i]
                    i += 1
                    switch e {
                    case 0x22: b.append(0x22)
                    case 0x5C: b.append(0x5C)
                    case 0x2F: b.append(0x2F)
                    case 0x62: b.append(0x08)
                    case 0x66: b.append(0x0C)
                    case 0x6E: b.append(0x0A)
                    case 0x72: b.append(0x0D)
                    case 0x74: b.append(0x09)
                    case 0x75:
                        guard i + 4 <= s.count, let v = UInt16(String(decoding: s[i..<(i + 4)], as: UTF16.self), radix: 16) else {
                            throw ParseError(message: "\\u 转义不对")
                        }
                        b.append(v)
                        i += 4
                    default: throw ParseError(message: "不认识的转义")
                    }
                } else if c < 0x20 {
                    throw ParseError(message: "字符串里有控制字符")
                } else {
                    b.append(c)
                }
            }
        }

        mutating func number() throws -> Any {
            let start = i
            if s[i] == 0x2D { i += 1 }
            while i < s.count, (0x30...0x39).contains(s[i]) { i += 1 }
            var frac = false
            if i < s.count, s[i] == 0x2E {
                frac = true
                i += 1
                while i < s.count, (0x30...0x39).contains(s[i]) { i += 1 }
            }
            if i < s.count, s[i] == 0x65 || s[i] == 0x45 {
                frac = true
                i += 1
                if i < s.count, s[i] == 0x2B || s[i] == 0x2D { i += 1 }
                while i < s.count, (0x30...0x39).contains(s[i]) { i += 1 }
            }
            let t = String(decoding: s[start..<i], as: UTF16.self)
            if t == "-" || t.isEmpty { throw ParseError(message: "第 \(start) 个字符处数字不对") }
            if !frac, let n = Int64(t) { return n }
            guard let d = Double(t) else { throw ParseError(message: "数字不对：\(t)") }
            return d
        }
    }
}
