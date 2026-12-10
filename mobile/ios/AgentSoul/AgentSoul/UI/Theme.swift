import SwiftUI

// 默认主题：跟随系统明暗——深色用「深海鲸歌 · Abyssal」，浅色用「天青宋韵 · Celadon」（同安卓 ThemePrefs.effectiveTheme）。
// 色值照安卓 ui/theme/SoulPalette.kt（源自电脑端 theme.rs）。换主题以后再做。

struct SoulPalette {
    let name: String
    let isLight: Bool
    let surface0: Color
    let surface1: Color
    let surface2: Color
    let bgInput: Color
    let hairline: Color
    let accentPrimary: Color
    let accentSecondary: Color
    let accentHighlight: Color
    let ok: Color
    let warn: Color
    let err: Color
    let info: Color
    let codeBg: Color
    let codeText: Color
    let textPrimary: Color
    let textSecondary: Color
    let textMuted: Color
    let cardRadius: CGFloat

    /// theme.rs:674-725
    static let abyssal = SoulPalette(
        name: "深海鲸歌 · Abyssal", isLight: false,
        surface0: Color(hex: 0x040D16), surface1: Color(hex: 0x081726), surface2: Color(hex: 0x0E2238),
        bgInput: Color(hex: 0x061220), hairline: Color(hex: 0x214569),
        accentPrimary: Color(hex: 0x2CE6D8), accentSecondary: Color(hex: 0x54ACFF), accentHighlight: Color(hex: 0x5CEBDF),
        ok: Color(hex: 0x36E5BA), warn: Color(hex: 0xF2C15E), err: Color(hex: 0xFF8288), info: Color(hex: 0x5AB0FF),
        codeBg: Color(hex: 0x05101C), codeText: Color(hex: 0xE0F2FF),
        textPrimary: Color(hex: 0xEFF7FF), textSecondary: Color(hex: 0xA4C6E4), textMuted: Color(hex: 0x8CB2D6),
        cardRadius: 16
    )

    /// 天青宋韵（浅色）
    static let celadon = SoulPalette(
        name: "天青宋韵 · Celadon", isLight: true,
        surface0: Color(hex: 0xF4F1EA), surface1: Color(hex: 0xFAF8F3), surface2: Color(hex: 0xEBE8DF),
        bgInput: Color(hex: 0xFFFEFB), hairline: Color(hex: 0xBCBFB4),
        accentPrimary: Color(hex: 0x20625B), accentSecondary: Color(hex: 0x2F5070), accentHighlight: Color(hex: 0x1B5E58),
        ok: Color(hex: 0x196348), warn: Color(hex: 0x874908), err: Color(hex: 0x9C2B21), info: Color(hex: 0x244D75),
        codeBg: Color(hex: 0xEAE7DE), codeText: Color(hex: 0x1B2220),
        textPrimary: Color(hex: 0x1E2421), textSecondary: Color(hex: 0x3B4643), textMuted: Color(hex: 0x54605C),
        cardRadius: 6
    )

    static func forScheme(_ scheme: ColorScheme) -> SoulPalette {
        scheme == .dark ? .abyssal : .celadon
    }
}

extension Color {
    init(hex: UInt32, alpha: Double = 1) {
        self.init(
            .sRGB,
            red: Double((hex >> 16) & 0xFF) / 255,
            green: Double((hex >> 8) & 0xFF) / 255,
            blue: Double(hex & 0xFF) / 255,
            opacity: alpha
        )
    }
}

private struct PaletteKey: EnvironmentKey {
    static let defaultValue = SoulPalette.abyssal
}

extension EnvironmentValues {
    var palette: SoulPalette {
        get { self[PaletteKey.self] }
        set { self[PaletteKey.self] = newValue }
    }
}

/// 按系统明暗注入调色板，强调色作为 tint。
private struct SoulThemed: ViewModifier {
    @Environment(\.colorScheme) private var scheme

    func body(content: Content) -> some View {
        let p = SoulPalette.forScheme(scheme)
        return content
            .environment(\.palette, p)
            .tint(p.accentPrimary)
    }
}

extension View {
    func soulThemed() -> some View {
        modifier(SoulThemed())
    }
}
