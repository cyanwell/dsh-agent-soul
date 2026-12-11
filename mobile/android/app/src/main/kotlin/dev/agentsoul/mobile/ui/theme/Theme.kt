package dev.agentsoul.mobile.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

// 配色取自仓库桌面端 native/agent-soul-desktop/src/theme.rs：
// 深色「墨曜蝶影 · Obsidian」（YanqingObsidian），浅色「月白青釉 · 浅色宣纸」（CeladonLight）。

/** 墨曜蝶影 · Obsidian：冰蓝渐紫、墨曜书房。 */
private val Obsidian = darkColorScheme(
    primary = Color(0xFFA78BFA),          // VIOLET（accent_primary）
    onPrimary = Color(0xFF080B12),
    primaryContainer = Color(0xFF2A2350),
    onPrimaryContainer = Color(0xFFEEF3FF),
    secondary = Color(0xFF76A9FA),        // ICE_BLUE
    onSecondary = Color(0xFF080B12),
    secondaryContainer = Color(0xFF1B2A44),
    onSecondaryContainer = Color(0xFFEEF3FF),
    tertiary = Color(0xFF3DD9B3),         // NEON_CYAN（accent_highlight）
    onTertiary = Color(0xFF05070D),
    background = Color(0xFF080B12),       // BG_VOID
    onBackground = Color(0xFFEEF3FF),     // TEXT_PRIMARY
    surface = Color(0xFF0F1420),          // BG_CARD
    onSurface = Color(0xFFEEF3FF),
    surfaceVariant = Color(0xFF141B2C),   // BG_ELEVATED
    onSurfaceVariant = Color(0xFFA6B4D0), // TEXT_SECONDARY
    surfaceContainer = Color(0xFF0F1420),
    surfaceContainerHigh = Color(0xFF141B2C),
    outline = Color(0xFF6C7C9D),          // TEXT_MUTED
    error = Color(0xFFF87171),
    errorContainer = Color(0xFF4A1C24),
    onErrorContainer = Color(0xFFFFDAD6),
)

/** 月白青釉 · 浅色宣纸：温润月白、宋青瓷翠与靛石板点缀、高对比墨韵。 */
private val CeladonLight = lightColorScheme(
    primary = Color(0xFF1E7A6E),          // accent_primary
    onPrimary = Color(0xFFFFFFFF),
    primaryContainer = Color(0xFFD3E9E2),
    onPrimaryContainer = Color(0xFF122226),
    secondary = Color(0xFF2B5E87),        // accent_secondary
    onSecondary = Color(0xFFFFFFFF),
    secondaryContainer = Color(0xFFDCE7F1),
    onSecondaryContainer = Color(0xFF122226),
    tertiary = Color(0xFF0E7490),         // accent_highlight
    onTertiary = Color(0xFFFFFFFF),
    background = Color(0xFFF3F7F4),       // bg_void
    onBackground = Color(0xFF122226),     // text_primary
    surface = Color(0xFFFAFCFB),          // bg_card
    onSurface = Color(0xFF122226),
    surfaceVariant = Color(0xFFE1EBE6),   // bg_deep
    onSurfaceVariant = Color(0xFF31494E), // text_secondary
    surfaceContainer = Color(0xFFECF3F0), // bg_elevated
    surfaceContainerHigh = Color(0xFFE1EBE6),
    outline = Color(0xFF556D72),          // text_muted
    error = Color(0xFFB91C1C),
    errorContainer = Color(0xFFFDE2E1),
    onErrorContainer = Color(0xFF410002),
)

@Composable
fun AgentSoulTheme(darkTheme: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    // 字体用 MaterialTheme 默认（系统中文字体），不内嵌任何字体（§6.4）；字号跟随系统缩放
    MaterialTheme(colorScheme = if (darkTheme) Obsidian else CeladonLight, content = content)
}
