package dev.agentsoul.mobile.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.currentStateAsState

// 配色、字号、动效档都来自电脑端原生桌面 theme.rs / ui_motion.rs（2.5.0），见 SoulPalette.kt、SoulTokens.kt。
// 字体用系统字体（不内嵌，§6.4）；字号在系统缩放之上再乘用户在「外观」里选的倍率。

@Composable
fun AgentSoulTheme(darkTheme: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    val ctx = LocalContext.current
    val prefs by ThemePrefs.get(ctx).state.collectAsState()
    // 回到前台时重读系统「移除动画」设置（用户可能刚在系统设置里改过）
    val lifecycle by LocalLifecycleOwner.current.lifecycle.currentStateAsState()
    val systemOff = remember(lifecycle.isAtLeast(Lifecycle.State.RESUMED)) { ThemePrefs.systemAnimationsOff(ctx) }
    // 导入的社区主题（U-14）：选了而且还在就用它的色板，否则按旗舰主题 / 跟随系统
    val community by dev.agentsoul.mobile.ui.theme.community.CommunityThemes.get(ctx).list.collectAsState()
    val picked = prefs.communityId?.let { id -> community.firstOrNull { it.id == id } }
    val palette = remember(picked, prefs.themeId, darkTheme) {
        picked?.let { dev.agentsoul.mobile.ui.theme.community.CommunityThemes.palette(it) } ?: SoulPalettes.of(ThemePrefs.effectiveTheme(prefs, darkTheme))
    }
    CompositionLocalProvider(LocalUiPreset provides prefs.uiPreset) {
        SoulTheme(
            palette = palette,
            motion = ThemePrefs.effectiveMotion(prefs, systemOff),
            fontScale = prefs.fontScale,
            content = content,
        )
    }
}

/** 指定色板、动效档和字号倍率的主题（预览、测试、主题卡里的小样都用它）。 */
@Composable
fun SoulTheme(palette: SoulPalette, motion: MotionMode = MotionMode.Full, fontScale: Float = 1f, content: @Composable () -> Unit) {
    val type = remember(palette, fontScale) { SoulType.of(palette, fontScale) }
    val typography = remember(type) { materialTypography(type) }
    CompositionLocalProvider(
        LocalSoulPalette provides palette,
        LocalSoulType provides type,
        LocalMotionMode provides motion,
    ) {
        MaterialTheme(colorScheme = remember(palette) { palette.toColorScheme() }, typography = typography, content = content)
    }
}

/** Material 的字号槽映射到电脑端的六档，让 Material 控件和自绘组件字号一致。颜色交给 colorScheme。 */
private fun materialTypography(t: SoulType): Typography {
    fun s(x: androidx.compose.ui.text.TextStyle) = x.copy(color = androidx.compose.ui.graphics.Color.Unspecified)
    val base = Typography()
    return base.copy(
        displaySmall = s(t.hero),
        headlineLarge = s(t.hero),
        headlineMedium = s(t.hero),
        headlineSmall = s(t.title),
        titleLarge = s(t.title),
        titleMedium = s(t.subtitle),
        titleSmall = s(t.subtitle).copy(fontSize = t.body.fontSize, lineHeight = t.body.lineHeight),
        bodyLarge = s(t.body).copy(fontSize = t.subtitle.fontSize),
        bodyMedium = s(t.body),
        bodySmall = s(t.caption),
        labelLarge = s(t.body).copy(fontWeight = androidx.compose.ui.text.font.FontWeight.Medium),
        labelMedium = s(t.caption).copy(fontWeight = androidx.compose.ui.text.font.FontWeight.Medium),
        labelSmall = s(t.micro),
    )
}
