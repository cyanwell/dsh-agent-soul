package dev.agentsoul.mobile.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

// P0 的占位配色：深色接近 Obsidian、浅色接近 CeladonLight。P5 按仓库 theme.rs / onyx.css 的令牌补全。
private val Dark = darkColorScheme(
    primary = Color(0xFF7DD3FC),
    onPrimary = Color(0xFF0B1220),
    secondary = Color(0xFFA78BFA),
    background = Color(0xFF0E1116),
    onBackground = Color(0xFFE5E7EB),
    surface = Color(0xFF0E1116),
    onSurface = Color(0xFFE5E7EB),
    surfaceVariant = Color(0xFF1A1F27),
    onSurfaceVariant = Color(0xFFB6BDC8),
    error = Color(0xFFF87171),
)

private val Light = lightColorScheme(
    primary = Color(0xFF0F766E),
    onPrimary = Color(0xFFFFFFFF),
    secondary = Color(0xFF4F46E5),
    background = Color(0xFFF4F7F5),
    onBackground = Color(0xFF14201C),
    surface = Color(0xFFF4F7F5),
    onSurface = Color(0xFF14201C),
    surfaceVariant = Color(0xFFE3EBE7),
    onSurfaceVariant = Color(0xFF3B4A44),
    error = Color(0xFFB91C1C),
)

@Composable
fun AgentSoulTheme(darkTheme: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    // 字体用 MaterialTheme 默认（FontFamily.Default，即系统中文字体），不内嵌任何字体（§6.4）
    MaterialTheme(colorScheme = if (darkTheme) Dark else Light, content = content)
}
