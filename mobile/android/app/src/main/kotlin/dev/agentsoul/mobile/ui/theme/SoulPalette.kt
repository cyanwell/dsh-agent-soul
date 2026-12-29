package dev.agentsoul.mobile.ui.theme

import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color

// 旗舰主题色板，参照电脑端原生桌面 native/agent-soul-desktop/src/theme.rs 的 ThemePalette（2.5.0 的 8 套，2.6.0 加 3 套，v4.2.3 加 Tide R2）。
// 色值以 theme.rs 为准（顶层 themes/*/manifest.json 的个别值和它不一致，不用）。
// 只取手机用得上的字段；名字和 theme.rs 一一对应（snake_case → camelCase）。

/** 主题 id，顺序与电脑端 ThemeId::ALL 一致。[slug] 和电脑端 as_str() 相同，存偏好用它。 */
enum class SoulThemeId(val slug: String, val displayName: String, val shortLabel: String) {
    Abyssal("abyssal-biolume", "深海鲸歌 · Abyssal", "鲸歌"),
    Prism("obsidian-prism", "玄曜棱镜 · Prism", "棱镜"),
    Astral("spatial-astral-study", "星穹液璃 · Astral", "星穹"),
    Celadon("neo-celadon-editorial", "天青宋韵 · Celadon", "天青"),
    Sunlit("sunlit-conservatory", "白昼温室 · Sunlit", "温室"),
    Astrolabe("astrolabe-lattice", "星象仪轨 · Astrolabe", "星象"),
    Dusk("golden-dusk-study", "暖暮书斋 · Dusk", "暖暮"),
    Starcat("gemini-starcat", "Gemini 星语猫娘 · Starcat", "星语猫娘"),

    // 2.6 新增（theme.rs @5dad624 的 ThemeId::ALL 末尾三项）
    P3rReload("p3r-reload", "午夜电青 · P3R Reload", "P3R电青"),
    HorizonPorcelain("horizon-porcelain", "视界瓷白 · Horizon Porcelain", "视界瓷白"),
    HorizonVoid("horizon-void", "事件视界 · Horizon Void", "事件视界"),

    // v4.2.3–4.2.4 新增（theme.rs ThemeId::TideLetterR2，旗舰十二曜第 12 套）
    TideLetterR2("tide-letter-r2", "潮汐来信 · Tide R2", "潮汐来信"),
    IonTide("agentsoul-ion", "月蝶星潮 · ION", "月蝶星潮");

    companion object {
        /** Corresponds to the shared ION theme. Existing slugs remain stable. */
        val DEFAULT = IonTide

        fun fromSlug(s: String?): SoulThemeId? = entries.firstOrNull { it.slug == s }
    }
}

/** 切角：四个角的切边长度，按 左上、右上、右下、左下（电脑端 chamfer_corners 的顺序）。 */
@Immutable
data class Chamfer(val topStart: Float, val topEnd: Float, val bottomEnd: Float, val bottomStart: Float)

@Immutable
data class SoulPalette(
    val id: SoulThemeId,
    val isLight: Boolean,
    val surface0: Color,
    val surface1: Color,
    val surface2: Color,
    val surface3: Color,
    val surface4: Color,
    val bgDeep: Color,
    val bgInput: Color,
    val bgGlass: Color,
    val bgGlassStrong: Color,
    val hairline: Color,
    val borderGlass: Color,
    val borderGlow: Color,
    val accentPrimary: Color,
    val accentSecondary: Color,
    val accentHighlight: Color,
    val accentWarm: Color,
    val ok: Color,
    val warn: Color,
    val err: Color,
    val info: Color,
    val sealRed: Color,
    val codeBg: Color,
    val codeText: Color,
    val textPrimary: Color,
    val textSecondary: Color,
    val textMuted: Color,
    /** 卡片圆角（逻辑像素，按 dp 用）。切角主题为 0。 */
    val cardRadius: Float,
    val borderWidth: Float,
    val chamfer: Chamfer?,
    val doubleBorderInset: Float,
    val glassRefraction: Float,
) {
    /** 编辑类主题（天青、白昼；2.6 的视界瓷白不算，它是液态悬浮岛玻璃风格）：助手消息不用气泡，用菱形标记和发丝线分隔（电脑端 workspace/mod.rs:4804-4886）。 */
    val isEditorial: Boolean get() = id == SoulThemeId.Celadon || id == SoulThemeId.Sunlit

    /** chip 圆角（电脑端 theme.rs:1211-1225）。 */
    val chipRadius: Float
        get() = when {
            chamfer != null -> if (chamfer.topStart >= 5.5f) 4f else 3f
            cardRadius <= 8f -> 4f
            cardRadius <= 13f -> 6f
            else -> 10f
        }

    /** 语义徽章圆角（电脑端 theme.rs:1229-1243）。 */
    val badgeRadius: Float
        get() = when {
            chamfer != null -> if (chamfer.topStart >= 5.5f) 4f else 2f
            cardRadius <= 8f -> 3f
            cardRadius <= 13f -> 5f
            else -> 9f
        }

    /** 控件圆角：切角主题 4，其余 card_radius 夹到 4..10（电脑端 theme.rs:1746-1752）。 */
    val widgetRadius: Float get() = if (chamfer != null) 4f else cardRadius.coerceIn(4f, 10f)
}

private fun rgb(v: Long): Color = Color(0xFF000000 or v)
private fun rgba(r: Int, g: Int, b: Int, a: Int): Color = Color(r, g, b, a)

object SoulPalettes {
    fun of(id: SoulThemeId): SoulPalette = when (id) {
        SoulThemeId.Abyssal -> ABYSSAL
        SoulThemeId.Prism -> PRISM
        SoulThemeId.Astral -> ASTRAL
        SoulThemeId.Celadon -> CELADON
        SoulThemeId.Sunlit -> SUNLIT
        SoulThemeId.Astrolabe -> ASTROLABE
        SoulThemeId.Dusk -> DUSK
        SoulThemeId.Starcat -> STARCAT
        SoulThemeId.P3rReload -> P3R_RELOAD
        SoulThemeId.HorizonPorcelain -> HORIZON_PORCELAIN
        SoulThemeId.HorizonVoid -> HORIZON_VOID
        SoulThemeId.TideLetterR2 -> TIDE_LETTER_R2
        SoulThemeId.IonTide -> ION_TIDE
    }

    val all: List<SoulPalette> get() = SoulThemeId.entries.map(::of)

    // contracts/theme-tokens-ssot.json — ION
    private val ION_TIDE = SoulPalette(
        id = SoulThemeId.IonTide, isLight = false,
        surface0 = rgb(0x040D22), surface1 = rgb(0x0A1C36), surface2 = rgb(0x102949), surface3 = rgb(0x173455), surface4 = rgb(0x22426A),
        bgDeep = rgb(0x040D22), bgInput = rgb(0x06152D), bgGlass = rgba(10,28,54,224), bgGlassStrong = rgba(16,41,73,242),
        hairline = rgb(0x294766), borderGlass = rgb(0x385D7C), borderGlow = rgb(0x55C9D6),
        accentPrimary = rgb(0x55F4F1), accentSecondary = rgb(0x8FAEFF), accentHighlight = rgb(0xADFFFC), accentWarm = rgb(0xFFCC80),
        ok = rgb(0x66E6BB), warn = rgb(0xFFCC80), err = rgb(0xFF95A1), info = rgb(0x8FAEFF), sealRed = rgb(0xFF958E),
        codeBg = rgb(0x06132A), codeText = rgb(0xDCF6FF),
        textPrimary = rgb(0xEFF8FF), textSecondary = rgb(0xB5CCE5), textMuted = rgb(0xA8BACB),
        cardRadius = 18f, borderWidth = 1f, chamfer = null, doubleBorderInset = 0f, glassRefraction = 0.28f,
    )

    // theme.rs:674-725
    private val ABYSSAL = SoulPalette(
        id = SoulThemeId.Abyssal, isLight = false,
        surface0 = rgb(0x040D16), surface1 = rgb(0x081726), surface2 = rgb(0x0E2238), surface3 = rgb(0x15304D), surface4 = rgb(0x1C3E63),
        bgDeep = rgb(0x02080E), bgInput = rgb(0x061220), bgGlass = rgba(8, 23, 38, 168), bgGlassStrong = rgba(11, 28, 46, 194),
        hairline = rgb(0x214569), borderGlass = rgb(0x214569), borderGlow = rgba(44, 230, 216, 138),
        accentPrimary = rgb(0x2CE6D8), accentSecondary = rgb(0x54ACFF), accentHighlight = rgb(0x5CEBDF), accentWarm = rgb(0xEBC278),
        ok = rgb(0x36E5BA), warn = rgb(0xF2C15E), err = rgb(0xFF8288), info = rgb(0x5AB0FF), sealRed = rgb(0xFF8A80),
        codeBg = rgb(0x05101C), codeText = rgb(0xE0F2FF),
        textPrimary = rgb(0xEFF7FF), textSecondary = rgb(0xA4C6E4), textMuted = rgb(0x8CB2D6),
        cardRadius = 16f, borderWidth = 1f, chamfer = null, doubleBorderInset = 0f, glassRefraction = 0.45f,
    )

    // theme.rs:729-781
    private val PRISM = SoulPalette(
        id = SoulThemeId.Prism, isLight = false,
        surface0 = rgb(0x090C0E), surface1 = rgb(0x101418), surface2 = rgb(0x171D23), surface3 = rgb(0x202830), surface4 = rgb(0x2A343E),
        bgDeep = rgb(0x050708), bgInput = rgb(0x0C0F12), bgGlass = rgba(16, 20, 24, 204), bgGlassStrong = rgba(20, 25, 31, 222),
        hairline = rgb(0x323E4A), borderGlass = rgb(0x323E4A), borderGlow = rgba(28, 229, 168, 140),
        accentPrimary = rgb(0x1CE5A8), accentSecondary = rgb(0x69B4FF), accentHighlight = rgb(0x36EBB5), accentWarm = rgb(0xF59E3D),
        ok = rgb(0x1CE5A8), warn = rgb(0xF5A63D), err = rgb(0xFF6B78), info = rgb(0x69B4FF), sealRed = rgb(0xFF7B87),
        codeBg = rgb(0x0A0D10), codeText = rgb(0xE4EEF4),
        textPrimary = rgb(0xF2F5F8), textSecondary = rgb(0xAAB4C0), textMuted = rgb(0x929EAD),
        cardRadius = 0f, borderWidth = 1f, chamfer = Chamfer(3f, 10f, 3f, 10f), doubleBorderInset = 0f, glassRefraction = 0.24f,
    )

    // theme.rs:785-836
    private val ASTRAL = SoulPalette(
        id = SoulThemeId.Astral, isLight = false,
        surface0 = rgb(0x070B14), surface1 = rgb(0x0C1220), surface2 = rgb(0x121A2E), surface3 = rgb(0x19243E), surface4 = rgb(0x212F50),
        bgDeep = rgb(0x04070E), bgInput = rgb(0x090E1B), bgGlass = rgba(12, 18, 32, 148), bgGlassStrong = rgba(15, 22, 38, 178),
        hairline = rgb(0x2E4063), borderGlass = rgb(0x2E4063), borderGlow = rgba(107, 184, 255, 140),
        accentPrimary = rgb(0x6BB8FF), accentSecondary = rgb(0xA98CFF), accentHighlight = rgb(0x52DFC4), accentWarm = rgb(0xE6B86A),
        ok = rgb(0x4ADEB8), warn = rgb(0xF0BC5E), err = rgb(0xFF8282), info = rgb(0x6BB8FF), sealRed = rgb(0xEB766C),
        codeBg = rgb(0x080C17), codeText = rgb(0xDCEAFF),
        textPrimary = rgb(0xEEF3FF), textSecondary = rgb(0xA8B7D8), textMuted = rgb(0x8FA2C9),
        cardRadius = 20f, borderWidth = 1f, chamfer = null, doubleBorderInset = 0f, glassRefraction = 0.56f,
    )

    // theme.rs:840-891
    private val CELADON = SoulPalette(
        id = SoulThemeId.Celadon, isLight = true,
        surface0 = rgb(0xF4F1EA), surface1 = rgb(0xFAF8F3), surface2 = rgb(0xEBE8DF), surface3 = rgb(0xE1DED3), surface4 = rgb(0xFFFEFA),
        bgDeep = rgb(0xE4E0D5), bgInput = rgb(0xFFFEFB), bgGlass = rgba(250, 248, 243, 242), bgGlassStrong = rgba(253, 251, 247, 249),
        hairline = rgb(0xBCBFB4), borderGlass = rgb(0xBABEB2), borderGlow = rgba(36, 106, 99, 128),
        accentPrimary = rgb(0x20625B), accentSecondary = rgb(0x2F5070), accentHighlight = rgb(0x1B5E58), accentWarm = rgb(0x824508),
        ok = rgb(0x196348), warn = rgb(0x874908), err = rgb(0x9C2B21), info = rgb(0x244D75), sealRed = rgb(0x9C2B21),
        codeBg = rgb(0xEAE7DE), codeText = rgb(0x1B2220),
        textPrimary = rgb(0x1E2421), textSecondary = rgb(0x3B4643), textMuted = rgb(0x54605C),
        cardRadius = 6f, borderWidth = 0.65f, chamfer = null, doubleBorderInset = 0f, glassRefraction = 0.06f,
    )

    // theme.rs:896-947
    private val SUNLIT = SoulPalette(
        id = SoulThemeId.Sunlit, isLight = true,
        surface0 = rgb(0xF7F3EB), surface1 = rgb(0xFCF9F3), surface2 = rgb(0xEDE8DE), surface3 = rgb(0xE3DCCF), surface4 = rgb(0xFFFDF9),
        bgDeep = rgb(0xE8E1D3), bgInput = rgb(0xFFFDF9), bgGlass = rgba(252, 249, 243, 242), bgGlassStrong = rgba(254, 252, 248, 250),
        hairline = rgb(0xC6BBA8), borderGlass = rgb(0xC2B6A3), borderGlow = rgba(62, 117, 94, 122),
        accentPrimary = rgb(0x245F4A), accentSecondary = rgb(0x6E4726), accentHighlight = rgb(0x1E5C46), accentWarm = rgb(0x854616),
        ok = rgb(0x1F6347), warn = rgb(0x84480A), err = rgb(0x9A2D22), info = rgb(0x254F73), sealRed = rgb(0x9A2D22),
        codeBg = rgb(0xECE6DB), codeText = rgb(0x26211B),
        textPrimary = rgb(0x29241E), textSecondary = rgb(0x4E453B), textMuted = rgb(0x685D51),
        cardRadius = 12f, borderWidth = 1f, chamfer = null, doubleBorderInset = 0f, glassRefraction = 0.06f,
    )

    // theme.rs:951-1002
    private val ASTROLABE = SoulPalette(
        id = SoulThemeId.Astrolabe, isLight = false,
        surface0 = rgb(0x070A18), surface1 = rgb(0x0D1228), surface2 = rgb(0x141C3B), surface3 = rgb(0x1C2750), surface4 = rgb(0x253366),
        bgDeep = rgb(0x040610), bgInput = rgb(0x0A0E20), bgGlass = rgba(13, 18, 40, 176), bgGlassStrong = rgba(16, 23, 48, 200),
        hairline = rgb(0x3F3D5E), borderGlass = rgb(0x4A4466), borderGlow = rgba(228, 195, 128, 142),
        accentPrimary = rgb(0xE4C380), accentSecondary = rgb(0x52C7FF), accentHighlight = rgb(0x9D82FF), accentWarm = rgb(0xF0CB85),
        ok = rgb(0x4EE0BA), warn = rgb(0xF2C265), err = rgb(0xFF858E), info = rgb(0x52C7FF), sealRed = rgb(0xFF8890),
        codeBg = rgb(0x080C1D), codeText = rgb(0xEAEEFF),
        textPrimary = rgb(0xF2F4FF), textSecondary = rgb(0xAEB9DC), textMuted = rgb(0x96A4CE),
        cardRadius = 0f, borderWidth = 1f, chamfer = Chamfer(6f, 6f, 6f, 6f), doubleBorderInset = 3.5f, glassRefraction = 0.36f,
    )

    // theme.rs:1006-1057
    private val DUSK = SoulPalette(
        id = SoulThemeId.Dusk, isLight = false,
        surface0 = rgb(0x16111D), surface1 = rgb(0x1F1829), surface2 = rgb(0x292036), surface3 = rgb(0x352945), surface4 = rgb(0x413254),
        bgDeep = rgb(0x0E0A14), bgInput = rgb(0x191322), bgGlass = rgba(31, 24, 41, 182), bgGlassStrong = rgba(37, 28, 49, 198),
        hairline = rgb(0x513F64), borderGlass = rgb(0x554268), borderGlow = rgba(244, 155, 96, 138),
        accentPrimary = rgb(0xF49B60), accentSecondary = rgb(0xC4A1F5), accentHighlight = rgb(0xFFB87A), accentWarm = rgb(0xF7B26A),
        ok = rgb(0x5CE0B8), warn = rgb(0xF7BA58), err = rgb(0xFF8C8C), info = rgb(0x82BEFF), sealRed = rgb(0xFF908A),
        codeBg = rgb(0x181220), codeText = rgb(0xFBECE1),
        textPrimary = rgb(0xFDF4EC), textSecondary = rgb(0xD5C2D1), textMuted = rgb(0xB9A6BF),
        cardRadius = 16f, borderWidth = 1f, chamfer = null, doubleBorderInset = 0f, glassRefraction = 0.45f,
    )

    // theme.rs:1060-1111
    private val STARCAT = SoulPalette(
        id = SoulThemeId.Starcat, isLight = false,
        surface0 = rgb(0x060918), surface1 = rgb(0x0B1024), surface2 = rgb(0x131B3A), surface3 = rgb(0x1A244A), surface4 = rgb(0x222F5E),
        bgDeep = rgb(0x030510), bgInput = rgb(0x080D20), bgGlass = rgba(11, 16, 36, 174), bgGlassStrong = rgba(15, 22, 48, 206),
        hairline = rgb(0x313D6B), borderGlass = rgb(0x364373), borderGlow = rgba(245, 154, 194, 140),
        accentPrimary = rgb(0xF6C86E), accentSecondary = rgb(0xF59AC2), accentHighlight = rgb(0xC7A6FF), accentWarm = rgb(0xF6C86E),
        ok = rgb(0x5CE6C8), warn = rgb(0xF6C86E), err = rgb(0xFF8AA8), info = rgb(0x9BB6FF), sealRed = rgb(0xFF8AA8),
        codeBg = rgb(0x070B1C), codeText = rgb(0xE6ECFF),
        textPrimary = rgb(0xF3F5FF), textSecondary = rgb(0xB8C3E6), textMuted = rgb(0x8F9DC6),
        cardRadius = 16f, borderWidth = 1f, chamfer = null, doubleBorderInset = 3f, glassRefraction = 0.48f,
    )

    // —— 2.6 新增 ——

    // theme.rs:1218-1270 @5dad624：深钴午夜 + 冰电青 + 绯红印记，非对称战术斜切角
    private val P3R_RELOAD = SoulPalette(
        id = SoulThemeId.P3rReload, isLight = false,
        surface0 = rgb(0x050C1F), surface1 = rgb(0x081538), surface2 = rgb(0x0D1F4F), surface3 = rgb(0x132B69), surface4 = rgb(0x1A3780),
        bgDeep = rgb(0x020510), bgInput = rgb(0x061029), bgGlass = rgba(8, 21, 56, 198), bgGlassStrong = rgba(8, 21, 56, 228),
        hairline = rgb(0x2D56A3), borderGlass = rgb(0x244B94), borderGlow = rgba(73, 230, 255, 158),
        accentPrimary = rgb(0x49E6FF), accentSecondary = rgb(0xAE9DFF), accentHighlight = rgb(0x7AF0FF), accentWarm = rgb(0xFF7AA8),
        ok = rgb(0x3BE8B0), warn = rgb(0xFFBE55), err = rgb(0xFF7C9A), info = rgb(0x49E6FF), sealRed = rgb(0xFF7C9A),
        codeBg = rgb(0x040A1A), codeText = rgb(0xE6F4FF),
        textPrimary = rgb(0xF5FAFF), textSecondary = rgb(0xB6D8FA), textMuted = rgb(0x9AC0EA),
        cardRadius = 0f, borderWidth = 1.2f, chamfer = Chamfer(0f, 12f, 0f, 12f), doubleBorderInset = 0f, glassRefraction = 0.30f,
    )

    // theme.rs:1272-1324 @5dad624：浅色瓷白晴空 + 液态悬浮岛
    private val HORIZON_PORCELAIN = SoulPalette(
        id = SoulThemeId.HorizonPorcelain, isLight = true,
        surface0 = rgb(0xF3F7FD), surface1 = rgb(0xFBFDFF), surface2 = rgb(0xEAF0FA), surface3 = rgb(0xDFE9F7), surface4 = rgb(0xFFFFFF),
        bgDeep = rgb(0xD8E5F6), bgInput = rgb(0xFFFFFF), bgGlass = rgba(255, 255, 255, 198), bgGlassStrong = rgba(255, 255, 255, 232),
        hairline = rgb(0x98B3DB), borderGlass = rgb(0xB4CAEC), borderGlow = rgba(29, 91, 255, 126),
        accentPrimary = rgb(0x1646CC), accentSecondary = rgb(0x035E91), accentHighlight = rgb(0x133EB0), accentWarm = rgb(0x964406),
        ok = rgb(0x046A4C), warn = rgb(0x964406), err = rgb(0xAE1238), info = rgb(0x035E91), sealRed = rgb(0xAE1238),
        codeBg = rgb(0xEDF3FC), codeText = rgb(0x0D2356),
        textPrimary = rgb(0x0B1E46), textSecondary = rgb(0x234170), textMuted = rgb(0x3D5B88),
        cardRadius = 18f, borderWidth = 1f, chamfer = null, doubleBorderInset = 1.5f, glassRefraction = 0.56f,
    )

    // theme.rs:1429-1484 @v4.2.4-preview.1（tide_r2_palette_for）：海岸邮局纸面——版面纸底 #ECF1F3、信纸 #F5FAF6、浮层 #FFFFFF、
    // 正文 #081922、克莱因蓝 #002FA7、灰蓝 #3A5B79；2px 小圆角、不切角、不折射（电脑端单测 v423_tide_letter_r2_tokens_and_contrast_are_exact）
    private val TIDE_LETTER_R2 = SoulPalette(
        id = SoulThemeId.TideLetterR2, isLight = true,
        surface0 = rgb(0xECF1F3), surface1 = rgb(0xF5FAF6), surface2 = rgb(0xFFFFFF), surface3 = rgb(0xF5FAF6), surface4 = rgb(0xECF1F3),
        bgDeep = rgb(0xECF1F3), bgInput = rgb(0xFFFFFF), bgGlass = rgb(0xF5FAF6), bgGlassStrong = rgb(0xF5FAF6),
        hairline = rgb(0x96A9BB), borderGlass = rgb(0x96A9BB), borderGlow = rgb(0x96A9BB),
        accentPrimary = rgb(0x002FA7), accentSecondary = rgb(0x3A5B79), accentHighlight = rgb(0x002FA7), accentWarm = rgb(0x844008),
        ok = rgb(0x005E53), warn = rgb(0x844008), err = rgb(0x982623), info = rgb(0x3F5066), sealRed = rgb(0x982623),
        codeBg = rgb(0xF5FAF6), codeText = rgb(0x081922),
        textPrimary = rgb(0x081922), textSecondary = rgb(0x3F5066), textMuted = rgb(0x3F5066),
        cardRadius = 2f, borderWidth = 1f, chamfer = null, doubleBorderInset = 0f, glassRefraction = 0f,
    )
    // theme.rs:1326-1378 @5dad624：引力透镜黑洞深空（电脑端的 GLSL 黑洞着色器手机上不做，见 android-port/parity/UI-2.6评估.md）
    private val HORIZON_VOID = SoulPalette(
        id = SoulThemeId.HorizonVoid, isLight = false,
        surface0 = rgb(0x030816), surface1 = rgb(0x091634), surface2 = rgb(0x0F2149), surface3 = rgb(0x162D5E), surface4 = rgb(0x1E3A75),
        bgDeep = rgb(0x010207), bgInput = rgb(0x050E22), bgGlass = rgba(9, 22, 52, 162), bgGlassStrong = rgba(9, 22, 52, 214),
        hairline = rgb(0x2E5792), borderGlass = rgb(0x28508A), borderGlow = rgba(145, 212, 255, 146),
        accentPrimary = rgb(0x38BDF8), accentSecondary = rgb(0xAA9FFF), accentHighlight = rgb(0x6EE7B7), accentWarm = rgb(0xFBBF24),
        ok = rgb(0x6EE7B7), warn = rgb(0xFBBF24), err = rgb(0xFF8298), info = rgb(0x7DD3FC), sealRed = rgb(0xFF8298),
        codeBg = rgb(0x040C1E), codeText = rgb(0xE6F4FF),
        textPrimary = rgb(0xF4F9FF), textSecondary = rgb(0xBFD7F0), textMuted = rgb(0x98BADE),
        cardRadius = 18f, borderWidth = 1f, chamfer = null, doubleBorderInset = 1.5f, glassRefraction = 0.58f,
    )
}