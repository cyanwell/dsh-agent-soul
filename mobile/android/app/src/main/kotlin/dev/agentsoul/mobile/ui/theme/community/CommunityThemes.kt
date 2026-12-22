package dev.agentsoul.mobile.ui.theme.community

import android.content.Context
import androidx.compose.ui.graphics.Color
import dev.agentsoul.mobile.ui.theme.SoulPalette
import dev.agentsoul.mobile.ui.theme.SoulPalettes
import dev.agentsoul.mobile.ui.theme.SoulThemeId
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.io.File

/**
 * 导入的社区主题（U-14）：存在本机 files/community-themes/<id>.json（审核通过后的色值和几样元数据，不存原文件），最多 [MAX] 套。
 * 主题列表里排在 12 套旗舰后面，带「社区」徽章；应用时 ThemePrefs 记 communityId。
 * 手机不加载背景图、字体、立绘：社区主题一律没有背景图，灵境立绘跟着底子主题（深色用深海鲸歌、浅色用视界瓷白）。
 */
class CommunityThemes private constructor(context: Context) {
    private val dir = File(context.filesDir, "community-themes").apply { mkdirs() }
    private val _list = MutableStateFlow(load())
    val list: StateFlow<List<CommunityTheme>> = _list.asStateFlow()

    fun find(id: String?): CommunityTheme? = id?.let { k -> _list.value.firstOrNull { it.id == k } }

    /** 已经有同 id 的（要问用户覆盖不覆盖）。 */
    fun exists(id: String): Boolean = find(id) != null

    /** 存一套（同 id 覆盖）。已经满了而且不是覆盖，返回 false。 */
    fun save(t: CommunityTheme): Boolean {
        val replacing = exists(t.id)
        if (!replacing && _list.value.size >= MAX) return false
        File(dir, "${t.id}.json").writeText(encode(t))
        _list.value = (_list.value.filter { it.id != t.id } + t).sortedBy { it.name }
        return true
    }

    fun delete(id: String) {
        File(dir, "$id.json").delete()
        _list.value = _list.value.filter { it.id != id }
    }

    private fun load(): List<CommunityTheme> =
        (dir.listFiles { f -> f.isFile && f.name.endsWith(".json") } ?: emptyArray())
            .mapNotNull { f ->
                try {
                    decode(f.readText())
                } catch (e: Exception) {
                    // 坏了的文件（手改过、写到一半断电）：跳过，不让整页打不开
                    null
                }
            }
            .take(MAX)
            .sortedBy { it.name }

    companion object {
        /** 最多存几套（同 U-14 方案）。 */
        const val MAX = 8

        @Volatile
        private var instance: CommunityThemes? = null

        fun get(context: Context): CommunityThemes =
            instance ?: synchronized(this) { instance ?: CommunityThemes(context.applicationContext).also { instance = it } }

        /** 社区主题的底子：深色用深海鲸歌、浅色用视界瓷白（视界瓷白不是编辑类版式，助手消息照常有气泡）。 */
        fun baseOf(t: CommunityTheme): SoulThemeId = if (t.isLight) SoulThemeId.HorizonPorcelain else SoulThemeId.Abyssal

        /** 社区主题 → 色板：有的槽位用主题包的颜色，没有的用底子主题的。 */
        fun palette(t: CommunityTheme): SoulPalette {
            val b = SoulPalettes.of(baseOf(t))
            fun c(slot: String, fallback: Color): Color = t.colors[slot]?.let { Color(it.toInt()) } ?: fallback
            val canvas = c(ThemeSlots.CANVAS, b.surface1)
            val card = c(ThemeSlots.CARD, b.surface2)
            val primary = c(ThemeSlots.ACCENT_PRIMARY, b.accentPrimary)
            val textPrimary = c(ThemeSlots.TEXT_PRIMARY, b.textPrimary)
            val border = c(ThemeSlots.BORDER_DEFAULT, b.borderGlass)
            return b.copy(
                isLight = t.isLight,
                surface0 = c(ThemeSlots.VOID, canvas),
                surface1 = canvas,
                surface2 = card,
                surface3 = c(ThemeSlots.ELEVATED, card),
                surface4 = c(ThemeSlots.INPUT, card),
                bgDeep = c(ThemeSlots.VOID, canvas),
                bgInput = c(ThemeSlots.INPUT, card),
                bgGlass = c(ThemeSlots.GLASS, card),
                bgGlassStrong = c(ThemeSlots.GLASS_STRONG, c(ThemeSlots.GLASS, card)),
                hairline = c(ThemeSlots.BORDER_SUBTLE, border),
                borderGlass = border,
                borderGlow = c(ThemeSlots.BORDER_GLOW, primary),
                accentPrimary = primary,
                accentSecondary = c(ThemeSlots.ACCENT_SECONDARY, primary),
                accentHighlight = c(ThemeSlots.ACCENT_HIGHLIGHT, primary),
                accentWarm = c(ThemeSlots.ACCENT_WARM, b.accentWarm),
                ok = c(ThemeSlots.OK, b.ok),
                warn = c(ThemeSlots.WARN, b.warn),
                err = c(ThemeSlots.ERR, b.err),
                info = c(ThemeSlots.INFO, b.info),
                sealRed = c(ThemeSlots.SEAL, c(ThemeSlots.ERR, b.sealRed)),
                codeBg = c(ThemeSlots.CODE_BG, card),
                codeText = c(ThemeSlots.TEXT_CODE, textPrimary),
                textPrimary = textPrimary,
                textSecondary = c(ThemeSlots.TEXT_SECONDARY, b.textSecondary),
                textMuted = c(ThemeSlots.TEXT_MUTED, b.textMuted),
                cardRadius = t.radiusPx.coerceIn(0f, 36f),
                borderWidth = t.borderWidthPx.coerceIn(0.5f, 4f),
                // 切角、双框、玻璃折射这几样手机社区主题不做
                chamfer = null,
                doubleBorderInset = 0f,
                glassRefraction = 0f,
            )
        }

        // —— 存盘格式：一个小 JSON（审核通过后的值），读回时用 StrictJson ——

        internal fun encode(t: CommunityTheme): String {
            fun q(s: String) = buildString {
                append('"')
                for (ch in s) {
                    when {
                        ch == '"' -> append("\\\"")
                        ch == '\\' -> append("\\\\")
                        ch < ' ' -> append(String.format(java.util.Locale.ROOT, "\\u%04x", ch.code))
                        else -> append(ch)
                    }
                }
                append('"')
            }
            val colors = t.colors.entries.joinToString(",") { (k, v) -> "${q(k)}:$v" }
            return "{\"v\":1,\"id\":${q(t.id)},\"name\":${q(t.name)},\"shortLabel\":${q(t.shortLabel)},\"isLight\":${t.isLight}," +
                "\"author\":${q(t.author)},\"version\":${q(t.version)},\"radiusPx\":${t.radiusPx},\"borderWidthPx\":${t.borderWidthPx}," +
                "\"colors\":{$colors}}"
        }

        internal fun decode(s: String): CommunityTheme? {
            @Suppress("UNCHECKED_CAST")
            val m = StrictJson.parse(s) as? Map<String, Any?> ?: return null
            val colors = (m["colors"] as? Map<*, *>)?.entries
                ?.mapNotNull { (k, v) -> (k as? String)?.let { key -> (v as? Number)?.let { key to it.toLong() } } }
                ?.toMap() ?: return null
            return CommunityTheme(
                id = m["id"] as? String ?: return null,
                name = m["name"] as? String ?: return null,
                shortLabel = m["shortLabel"] as? String ?: "",
                isLight = m["isLight"] as? Boolean ?: false,
                author = m["author"] as? String ?: "",
                version = m["version"] as? String ?: "",
                colors = colors,
                radiusPx = (m["radiusPx"] as? Number)?.toFloat() ?: 12f,
                borderWidthPx = (m["borderWidthPx"] as? Number)?.toFloat() ?: 1f,
            )
        }
    }
}
