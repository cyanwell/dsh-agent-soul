import SwiftUI

// 12 套旗舰主题（电脑端 theme.rs 的 ThemeId::ALL，v4.2.4-preview.1；色值照安卓 ui/theme/SoulPalette.kt 生成，逐项一致）。
// 默认跟随系统明暗：深色用「深海鲸歌 · Abyssal」，浅色用「天青宋韵 · Celadon」（同安卓 ThemePrefs.effectiveTheme）；
// 用户在「设置 → 外观」里选了某一套就一直用它（UserDefaults 的 soul.themeId，空串 = 跟随系统）。
// 切角主题（棱镜、星象、P3R）iOS 不画切角，圆角按安卓 widgetRadius 的做法给 4。
// 手写部分（重新生成色板时必须保留）：
// - 文件末尾 soulThemed() 里的 .modifier(SoulStillInjector())（U-05 低功耗，见 LowPower.swift）。
// - SoulThemed 里的 community 和 CommunityThemeStore.palette(forThemeId:)（U-14 社区主题，见 Theme/CommunityThemes.swift）。

struct SoulPalette: Identifiable {
    /// 电脑端的主题 slug，比如 abyssal-biolume、tide-letter-r2。
    let id: String
    let name: String
    let shortName: String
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

    static let abyssal = SoulPalette(
        id: "abyssal-biolume", name: "深海鲸歌 · Abyssal", shortName: "鲸歌", isLight: false,
        surface0: Color(hex: 0x040D16), surface1: Color(hex: 0x081726), surface2: Color(hex: 0x0E2238),
        bgInput: Color(hex: 0x061220), hairline: Color(hex: 0x214569),
        accentPrimary: Color(hex: 0x2CE6D8), accentSecondary: Color(hex: 0x54ACFF), accentHighlight: Color(hex: 0x5CEBDF),
        ok: Color(hex: 0x36E5BA), warn: Color(hex: 0xF2C15E), err: Color(hex: 0xFF8288), info: Color(hex: 0x5AB0FF),
        codeBg: Color(hex: 0x05101C), codeText: Color(hex: 0xE0F2FF),
        textPrimary: Color(hex: 0xEFF7FF), textSecondary: Color(hex: 0xA4C6E4), textMuted: Color(hex: 0x8CB2D6),
        cardRadius: 16
    )

    static let prism = SoulPalette(
        id: "obsidian-prism", name: "玄曜棱镜 · Prism", shortName: "棱镜", isLight: false,
        surface0: Color(hex: 0x090C0E), surface1: Color(hex: 0x101418), surface2: Color(hex: 0x171D23),
        bgInput: Color(hex: 0x0C0F12), hairline: Color(hex: 0x323E4A),
        accentPrimary: Color(hex: 0x1CE5A8), accentSecondary: Color(hex: 0x69B4FF), accentHighlight: Color(hex: 0x36EBB5),
        ok: Color(hex: 0x1CE5A8), warn: Color(hex: 0xF5A63D), err: Color(hex: 0xFF6B78), info: Color(hex: 0x69B4FF),
        codeBg: Color(hex: 0x0A0D10), codeText: Color(hex: 0xE4EEF4),
        textPrimary: Color(hex: 0xF2F5F8), textSecondary: Color(hex: 0xAAB4C0), textMuted: Color(hex: 0x929EAD),
        cardRadius: 4
    )

    static let astral = SoulPalette(
        id: "spatial-astral-study", name: "星穹液璃 · Astral", shortName: "星穹", isLight: false,
        surface0: Color(hex: 0x070B14), surface1: Color(hex: 0x0C1220), surface2: Color(hex: 0x121A2E),
        bgInput: Color(hex: 0x090E1B), hairline: Color(hex: 0x2E4063),
        accentPrimary: Color(hex: 0x6BB8FF), accentSecondary: Color(hex: 0xA98CFF), accentHighlight: Color(hex: 0x52DFC4),
        ok: Color(hex: 0x4ADEB8), warn: Color(hex: 0xF0BC5E), err: Color(hex: 0xFF8282), info: Color(hex: 0x6BB8FF),
        codeBg: Color(hex: 0x080C17), codeText: Color(hex: 0xDCEAFF),
        textPrimary: Color(hex: 0xEEF3FF), textSecondary: Color(hex: 0xA8B7D8), textMuted: Color(hex: 0x8FA2C9),
        cardRadius: 20
    )

    static let celadon = SoulPalette(
        id: "neo-celadon-editorial", name: "天青宋韵 · Celadon", shortName: "天青", isLight: true,
        surface0: Color(hex: 0xF4F1EA), surface1: Color(hex: 0xFAF8F3), surface2: Color(hex: 0xEBE8DF),
        bgInput: Color(hex: 0xFFFEFB), hairline: Color(hex: 0xBCBFB4),
        accentPrimary: Color(hex: 0x20625B), accentSecondary: Color(hex: 0x2F5070), accentHighlight: Color(hex: 0x1B5E58),
        ok: Color(hex: 0x196348), warn: Color(hex: 0x874908), err: Color(hex: 0x9C2B21), info: Color(hex: 0x244D75),
        codeBg: Color(hex: 0xEAE7DE), codeText: Color(hex: 0x1B2220),
        textPrimary: Color(hex: 0x1E2421), textSecondary: Color(hex: 0x3B4643), textMuted: Color(hex: 0x54605C),
        cardRadius: 6
    )

    static let sunlit = SoulPalette(
        id: "sunlit-conservatory", name: "白昼温室 · Sunlit", shortName: "温室", isLight: true,
        surface0: Color(hex: 0xF7F3EB), surface1: Color(hex: 0xFCF9F3), surface2: Color(hex: 0xEDE8DE),
        bgInput: Color(hex: 0xFFFDF9), hairline: Color(hex: 0xC6BBA8),
        accentPrimary: Color(hex: 0x245F4A), accentSecondary: Color(hex: 0x6E4726), accentHighlight: Color(hex: 0x1E5C46),
        ok: Color(hex: 0x1F6347), warn: Color(hex: 0x84480A), err: Color(hex: 0x9A2D22), info: Color(hex: 0x254F73),
        codeBg: Color(hex: 0xECE6DB), codeText: Color(hex: 0x26211B),
        textPrimary: Color(hex: 0x29241E), textSecondary: Color(hex: 0x4E453B), textMuted: Color(hex: 0x685D51),
        cardRadius: 12
    )

    static let astrolabe = SoulPalette(
        id: "astrolabe-lattice", name: "星象仪轨 · Astrolabe", shortName: "星象", isLight: false,
        surface0: Color(hex: 0x070A18), surface1: Color(hex: 0x0D1228), surface2: Color(hex: 0x141C3B),
        bgInput: Color(hex: 0x0A0E20), hairline: Color(hex: 0x3F3D5E),
        accentPrimary: Color(hex: 0xE4C380), accentSecondary: Color(hex: 0x52C7FF), accentHighlight: Color(hex: 0x9D82FF),
        ok: Color(hex: 0x4EE0BA), warn: Color(hex: 0xF2C265), err: Color(hex: 0xFF858E), info: Color(hex: 0x52C7FF),
        codeBg: Color(hex: 0x080C1D), codeText: Color(hex: 0xEAEEFF),
        textPrimary: Color(hex: 0xF2F4FF), textSecondary: Color(hex: 0xAEB9DC), textMuted: Color(hex: 0x96A4CE),
        cardRadius: 4
    )

    static let dusk = SoulPalette(
        id: "golden-dusk-study", name: "暖暮书斋 · Dusk", shortName: "暖暮", isLight: false,
        surface0: Color(hex: 0x16111D), surface1: Color(hex: 0x1F1829), surface2: Color(hex: 0x292036),
        bgInput: Color(hex: 0x191322), hairline: Color(hex: 0x513F64),
        accentPrimary: Color(hex: 0xF49B60), accentSecondary: Color(hex: 0xC4A1F5), accentHighlight: Color(hex: 0xFFB87A),
        ok: Color(hex: 0x5CE0B8), warn: Color(hex: 0xF7BA58), err: Color(hex: 0xFF8C8C), info: Color(hex: 0x82BEFF),
        codeBg: Color(hex: 0x181220), codeText: Color(hex: 0xFBECE1),
        textPrimary: Color(hex: 0xFDF4EC), textSecondary: Color(hex: 0xD5C2D1), textMuted: Color(hex: 0xB9A6BF),
        cardRadius: 16
    )

    static let starcat = SoulPalette(
        id: "gemini-starcat", name: "Gemini 星语猫娘 · Starcat", shortName: "星语猫娘", isLight: false,
        surface0: Color(hex: 0x060918), surface1: Color(hex: 0x0B1024), surface2: Color(hex: 0x131B3A),
        bgInput: Color(hex: 0x080D20), hairline: Color(hex: 0x313D6B),
        accentPrimary: Color(hex: 0xF6C86E), accentSecondary: Color(hex: 0xF59AC2), accentHighlight: Color(hex: 0xC7A6FF),
        ok: Color(hex: 0x5CE6C8), warn: Color(hex: 0xF6C86E), err: Color(hex: 0xFF8AA8), info: Color(hex: 0x9BB6FF),
        codeBg: Color(hex: 0x070B1C), codeText: Color(hex: 0xE6ECFF),
        textPrimary: Color(hex: 0xF3F5FF), textSecondary: Color(hex: 0xB8C3E6), textMuted: Color(hex: 0x8F9DC6),
        cardRadius: 16
    )

    static let p3rReload = SoulPalette(
        id: "p3r-reload", name: "午夜电青 · P3R Reload", shortName: "P3R电青", isLight: false,
        surface0: Color(hex: 0x050C1F), surface1: Color(hex: 0x081538), surface2: Color(hex: 0x0D1F4F),
        bgInput: Color(hex: 0x061029), hairline: Color(hex: 0x2D56A3),
        accentPrimary: Color(hex: 0x49E6FF), accentSecondary: Color(hex: 0xAE9DFF), accentHighlight: Color(hex: 0x7AF0FF),
        ok: Color(hex: 0x3BE8B0), warn: Color(hex: 0xFFBE55), err: Color(hex: 0xFF7C9A), info: Color(hex: 0x49E6FF),
        codeBg: Color(hex: 0x040A1A), codeText: Color(hex: 0xE6F4FF),
        textPrimary: Color(hex: 0xF5FAFF), textSecondary: Color(hex: 0xB6D8FA), textMuted: Color(hex: 0x9AC0EA),
        cardRadius: 4
    )

    static let horizonPorcelain = SoulPalette(
        id: "horizon-porcelain", name: "视界瓷白 · Horizon Porcelain", shortName: "视界瓷白", isLight: true,
        surface0: Color(hex: 0xF3F7FD), surface1: Color(hex: 0xFBFDFF), surface2: Color(hex: 0xEAF0FA),
        bgInput: Color(hex: 0xFFFFFF), hairline: Color(hex: 0x98B3DB),
        accentPrimary: Color(hex: 0x1646CC), accentSecondary: Color(hex: 0x035E91), accentHighlight: Color(hex: 0x133EB0),
        ok: Color(hex: 0x046A4C), warn: Color(hex: 0x964406), err: Color(hex: 0xAE1238), info: Color(hex: 0x035E91),
        codeBg: Color(hex: 0xEDF3FC), codeText: Color(hex: 0x0D2356),
        textPrimary: Color(hex: 0x0B1E46), textSecondary: Color(hex: 0x234170), textMuted: Color(hex: 0x3D5B88),
        cardRadius: 18
    )

    static let horizonVoid = SoulPalette(
        id: "horizon-void", name: "事件视界 · Horizon Void", shortName: "事件视界", isLight: false,
        surface0: Color(hex: 0x030816), surface1: Color(hex: 0x091634), surface2: Color(hex: 0x0F2149),
        bgInput: Color(hex: 0x050E22), hairline: Color(hex: 0x2E5792),
        accentPrimary: Color(hex: 0x38BDF8), accentSecondary: Color(hex: 0xAA9FFF), accentHighlight: Color(hex: 0x6EE7B7),
        ok: Color(hex: 0x6EE7B7), warn: Color(hex: 0xFBBF24), err: Color(hex: 0xFF8298), info: Color(hex: 0x7DD3FC),
        codeBg: Color(hex: 0x040C1E), codeText: Color(hex: 0xE6F4FF),
        textPrimary: Color(hex: 0xF4F9FF), textSecondary: Color(hex: 0xBFD7F0), textMuted: Color(hex: 0x98BADE),
        cardRadius: 18
    )

    static let tideLetterR2 = SoulPalette(
        id: "tide-letter-r2", name: "潮汐来信 · Tide R2", shortName: "潮汐来信", isLight: true,
        surface0: Color(hex: 0xECF1F3), surface1: Color(hex: 0xF5FAF6), surface2: Color(hex: 0xFFFFFF),
        bgInput: Color(hex: 0xFFFFFF), hairline: Color(hex: 0x96A9BB),
        accentPrimary: Color(hex: 0x002FA7), accentSecondary: Color(hex: 0x3A5B79), accentHighlight: Color(hex: 0x002FA7),
        ok: Color(hex: 0x005E53), warn: Color(hex: 0x844008), err: Color(hex: 0x982623), info: Color(hex: 0x3F5066),
        codeBg: Color(hex: 0xF5FAF6), codeText: Color(hex: 0x081922),
        textPrimary: Color(hex: 0x081922), textSecondary: Color(hex: 0x3F5066), textMuted: Color(hex: 0x3F5066),
        cardRadius: 2
    )

    /// 顺序同电脑端 ThemeId::ALL。
    static let all: [SoulPalette] = [.abyssal, .prism, .astral, .celadon, .sunlit, .astrolabe, .dusk, .starcat, .p3rReload, .horizonPorcelain, .horizonVoid, .tideLetterR2]

    static func forScheme(_ scheme: ColorScheme) -> SoulPalette {
        scheme == .dark ? .abyssal : .celadon
    }

    /// 选了主题就用它；没选（空串）或者认不出，就跟随系统明暗。
    static func effective(themeId: String, scheme: ColorScheme) -> SoulPalette {
        all.first { $0.id == themeId } ?? forScheme(scheme)
    }
}

/// 存主题选择的 UserDefaults 键（空串 = 跟随系统）。
enum SoulThemePrefs {
    static let key = "soul.themeId"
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

/// 注入调色板（选定的主题，或者跟随系统明暗），强调色作为 tint；浅色 / 深色主题同时定下 colorScheme，系统控件跟着走。
private struct SoulThemed: ViewModifier {
    @Environment(\.colorScheme) private var scheme
    @AppStorage(SoulThemePrefs.key) private var themeId = ""
    /// 导入的社区主题（U-14）：themeId 是「community:<id>」而且那套还在，就用它的色板。
    @ObservedObject private var community = CommunityThemeStore.shared

    func body(content: Content) -> some View {
        let p = community.palette(forThemeId: themeId) ?? SoulPalette.effective(themeId: themeId, scheme: scheme)
        return content
            .environment(\.palette, p)
            .tint(p.accentPrimary)
            .preferredColorScheme(themeId.isEmpty ? nil : (p.isLight ? .light : .dark))
    }
}

extension View {
    func soulThemed() -> some View {
        // 低功耗 / 减弱动态效果 → soulStill（U-05，见 LowPower.swift）
        modifier(SoulThemed()).modifier(SoulStillInjector())
    }
}