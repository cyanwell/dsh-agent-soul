package dev.agentsoul.mobile.ui.theme

import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.shape.CutCornerShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.State
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.pow

// —— 颜色工具（电脑端 theme.rs:1556-1586、1694-1720）——

/** WCAG 2.1 相对亮度（sRGB 线性化），与电脑端 wcag_relative_luminance 同一算法。 */
fun wcagLuminance(c: Color): Double {
    fun lin(v: Float): Double {
        val s = (v * 255f).toInt().coerceIn(0, 255) / 255.0
        return if (s <= 0.03928) s / 12.92 else ((s + 0.055) / 1.055).pow(2.4)
    }
    return 0.2126 * lin(c.red) + 0.7152 * lin(c.green) + 0.0722 * lin(c.blue)
}

/** WCAG 2.1 对比度（1..21）。 */
fun wcagContrast(fg: Color, bg: Color): Double {
    val a = wcagLuminance(fg)
    val b = wcagLuminance(bg)
    val hi = maxOf(a, b)
    val lo = minOf(a, b)
    return (hi + 0.05) / (lo + 0.05)
}

private val DARK_INK = Color(0xFF0B1012)
private val LIGHT_INK = Color(0xFFF8FAFC)

/** 实心填充背景上的文字色：深墨或浅墨，取对比度高的一侧（电脑端 contrast_on）。 */
fun contrastOn(bg: Color): Color = if (wcagContrast(DARK_INK, bg) >= wcagContrast(LIGHT_INK, bg)) DARK_INK else LIGHT_INK

/** 两色混合，t 是 b 的占比（电脑端 mix_color）。 */
fun mix(a: Color, b: Color, t: Float): Color = lerp(a, b, t.coerceIn(0f, 1f))

// —— 字号档（电脑端 theme.rs:32-39、64-115）——

object TypeScale {
    const val MICRO = 11f
    const val CAPTION = 12.5f
    const val BODY = 14f
    const val SUBTITLE = 16f
    const val TITLE = 20f
    const val HERO = 26f
    const val MONO = 12f
}

/** 用户字号倍率的范围（电脑端 font_scale 夹到 0.85..1.35）。系统字体缩放另外由 sp 叠加。 */
const val FONT_SCALE_MIN = 0.85f
const val FONT_SCALE_MAX = 1.35f

@Immutable
data class SoulType(
    val micro: TextStyle,
    val caption: TextStyle,
    val body: TextStyle,
    val subtitle: TextStyle,
    val title: TextStyle,
    val hero: TextStyle,
    val mono: TextStyle,
) {
    companion object {
        /** 标题在浅色主题用衬线、深色主题用粗体（电脑端 theme.rs:101-108）；不内嵌字体，用系统字体族。 */
        fun of(palette: SoulPalette, fontScale: Float): SoulType {
            val k = fontScale.coerceIn(FONT_SCALE_MIN, FONT_SCALE_MAX)
            fun px(base: Float) = (base * k).coerceIn(9.5f, 42f).sp
            val ink = palette.textPrimary
            return SoulType(
                micro = TextStyle(fontSize = px(TypeScale.MICRO), lineHeight = px(TypeScale.MICRO * 1.4f), color = palette.textMuted),
                caption = TextStyle(fontSize = px(TypeScale.CAPTION), lineHeight = px(TypeScale.CAPTION * 1.45f), color = palette.textSecondary),
                body = TextStyle(fontSize = px(TypeScale.BODY), lineHeight = px(TypeScale.BODY * 1.55f), color = ink),
                subtitle = TextStyle(fontSize = px(TypeScale.SUBTITLE), lineHeight = px(TypeScale.SUBTITLE * 1.4f), fontWeight = FontWeight.Bold, color = ink),
                title = TextStyle(
                    fontSize = px(TypeScale.TITLE),
                    lineHeight = px(TypeScale.TITLE * 1.3f),
                    fontWeight = FontWeight.Bold,
                    fontFamily = if (palette.isLight) FontFamily.Serif else FontFamily.Default,
                    color = ink,
                ),
                hero = TextStyle(fontSize = px(TypeScale.HERO), lineHeight = px(TypeScale.HERO * 1.25f), fontWeight = FontWeight.Bold, color = ink),
                mono = TextStyle(fontSize = px(TypeScale.MONO), lineHeight = px(TypeScale.MONO * 1.5f), fontFamily = FontFamily.Monospace, color = palette.codeText),
            )
        }
    }
}

// —— 间距（电脑端 theme.rs:2009-2017、2178；ui_kit.rs:660）——

object SoulSpacing {
    // 间距阶梯（页面和列表统一用这几档，不再写零散的 dp）
    val xs = 4.dp
    val s = 6.dp
    val m = 8.dp
    /** 列表、卡片离屏幕左右边的距离。 */
    val gutter = 12.dp
    val l = 16.dp
    val xl = 24.dp
    val itemX = 10.dp
    val itemY = 8.dp
    val cardPadding = 15.dp
    val blockPadding = 14.dp
    val pageMargin = 16.dp
    val chipPadX = 9.dp
    val chipPadY = 3.dp
    /** Android 触控目标下限（有意不照搬电脑端 26 高）。 */
    val touchMin = 48.dp
}

// —— 形状 ——

/** 卡片形状：切角主题用 CutCornerShape，其余圆角。 */
fun SoulPalette.cardShape(): Shape = chamfer?.let { CutCornerShape(it.topStart.dp, it.topEnd.dp, it.bottomEnd.dp, it.bottomStart.dp) }
    ?: RoundedCornerShape(cardRadius.dp)

/** 气泡、输入框之类的大块：编辑类主题 4～5，切角主题 0，其余给定半径（电脑端 composer.rs、workspace/mod.rs 的规则）。 */
fun SoulPalette.blockShape(radius: Float): Shape = when {
    chamfer != null -> CutCornerShape(4.dp)
    isEditorial -> RoundedCornerShape(5.dp)
    else -> RoundedCornerShape(radius.dp)
}

fun SoulPalette.chipShape(): Shape = RoundedCornerShape(chipRadius.dp)
fun SoulPalette.badgeShape(): Shape = RoundedCornerShape(badgeRadius.dp)
fun SoulPalette.widgetShape(): Shape = RoundedCornerShape(widgetRadius.dp)

// —— 动效档（电脑端 theme.rs:1144-1149、ui_motion.rs）——

enum class MotionMode(val label: String) {
    Full("全动效"),
    Reduced("减弱动效"),
    Off("关闭动效"),
}

/** 动画通道：几何量（位置、大小）在 Reduced 档直接到位；透明度和颜色在 Reduced 档 90ms 线性淡化。 */
enum class MotionChannel { Spatial, OpacityOrColor }

/** 弹簧参数（电脑端 ui_motion.rs:78-117）。Compose 的 spring 与之同一套单位，可以 1:1 用。 */
@Immutable
data class SoulSpring(val stiffness: Float, val dampingRatio: Float) {
    companion object {
        val SnappyTab = SoulSpring(420f, 1.0f)
        val ModalPop = SoulSpring(380f, 0.90f)
        val ModalClose = SoulSpring(520f, 1.0f)
        val DrawerSlide = SoulSpring(260f, 1.0f)
        val HeroMorph = SoulSpring(210f, 0.94f)
        val ThemeCrossfade = SoulSpring(220f, 1.0f)
        val MicroHover = SoulSpring(520f, 1.0f)
    }
}

/** Reduced 档的淡化时长（电脑端 REDUCED_FADE_SEC = 0.09）。 */
const val REDUCED_FADE_MS = 90

/** 按当前动效档给出动画规格。 */
@Composable
fun <T> soulSpec(s: SoulSpring = SoulSpring.DrawerSlide, channel: MotionChannel = MotionChannel.Spatial): FiniteAnimationSpec<T> =
    motionSpec(LocalMotionMode.current, s, channel)

fun <T> motionSpec(mode: MotionMode, s: SoulSpring, channel: MotionChannel): FiniteAnimationSpec<T> = when (mode) {
    MotionMode.Full -> spring(dampingRatio = s.dampingRatio, stiffness = s.stiffness)
    MotionMode.Reduced -> if (channel == MotionChannel.OpacityOrColor) tween(REDUCED_FADE_MS, easing = LinearEasing) else snap()
    MotionMode.Off -> snap()
}

/** 固定时长的过渡（电脑端 animate_bool）：Full 用给定时长，Reduced 90ms，Off 直接到位。 */
fun <T> motionTween(mode: MotionMode, fullMs: Int): FiniteAnimationSpec<T> = when (mode) {
    MotionMode.Full -> tween(fullMs)
    MotionMode.Reduced -> tween(REDUCED_FADE_MS, easing = LinearEasing)
    MotionMode.Off -> snap()
}

/**
 * 呼吸脉冲 0..1（电脑端 motion_pulse）：Full 正常，Reduced 降到 0.25 倍速，Off 恒定 0.68 且不起动画。
 * [speed] 与电脑端同义（弧度每秒）。
 */
@Composable
fun motionPulse(speed: Float): State<Float> {
    val mode = LocalMotionMode.current
    if (mode == MotionMode.Off) return remember { mutableFloatStateOf(0.68f) }
    val k = if (mode == MotionMode.Reduced) 0.25f else 1f
    val periodMs = (2 * Math.PI / (speed * k) * 1000).toInt().coerceAtLeast(200)
    val t = rememberInfiniteTransition(label = "pulse")
    return t.animateFloat(
        initialValue = 0f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(tween(periodMs / 2, easing = androidx.compose.animation.core.FastOutSlowInEasing), RepeatMode.Reverse),
        label = "pulse",
    )
}

// —— CompositionLocal ——

val LocalSoulPalette = staticCompositionLocalOf { SoulPalettes.of(SoulThemeId.DEFAULT) }
val LocalSoulType = staticCompositionLocalOf { SoulType.of(SoulPalettes.of(SoulThemeId.DEFAULT), 1f) }
val LocalMotionMode = staticCompositionLocalOf { MotionMode.Full }
val LocalUiPreset = staticCompositionLocalOf { UiPreset.IonStarTide }

/** 简写：`Soul.palette`、`Soul.type`、`Soul.motion`。 */
object Soul {
    val palette: SoulPalette @Composable get() = LocalSoulPalette.current
    val type: SoulType @Composable get() = LocalSoulType.current
    val motion: MotionMode @Composable get() = LocalMotionMode.current
    val preset: UiPreset @Composable get() = LocalUiPreset.current
    val components: ComponentStyle @Composable get() = preset.styleFor(palette.id.slug)
}

// —— 映射给 Material3（让系统控件不跑色）——

fun SoulPalette.toColorScheme(): ColorScheme {
    val primaryContainer = mix(surface2, accentPrimary, if (isLight) 0.16f else 0.22f)
    val secondaryContainer = mix(surface2, accentSecondary, if (isLight) 0.14f else 0.20f)
    val tertiaryContainer = mix(surface2, accentHighlight, if (isLight) 0.14f else 0.20f)
    val errorContainer = mix(surface2, err, if (isLight) 0.14f else 0.22f)
    return if (isLight) {
        lightColorScheme(
            primary = accentPrimary, onPrimary = contrastOn(accentPrimary),
            primaryContainer = primaryContainer, onPrimaryContainer = textPrimary,
            secondary = accentSecondary, onSecondary = contrastOn(accentSecondary),
            secondaryContainer = secondaryContainer, onSecondaryContainer = textPrimary,
            tertiary = accentHighlight, onTertiary = contrastOn(accentHighlight),
            tertiaryContainer = tertiaryContainer, onTertiaryContainer = textPrimary,
            background = surface0, onBackground = textPrimary,
            surface = surface0, onSurface = textPrimary,
            surfaceVariant = surface2, onSurfaceVariant = textSecondary,
            surfaceContainerLowest = surface4, surfaceContainerLow = surface1, surfaceContainer = surface1,
            surfaceContainerHigh = surface2, surfaceContainerHighest = surface3,
            surfaceBright = surface4, surfaceDim = surface3,
            inverseSurface = textPrimary, inverseOnSurface = surface0, inversePrimary = mix(accentPrimary, surface4, 0.4f),
            outline = textMuted, outlineVariant = hairline,
            error = err, onError = contrastOn(err), errorContainer = errorContainer, onErrorContainer = textPrimary,
            scrim = Color.Black,
        )
    } else {
        darkColorScheme(
            primary = accentPrimary, onPrimary = contrastOn(accentPrimary),
            primaryContainer = primaryContainer, onPrimaryContainer = textPrimary,
            secondary = accentSecondary, onSecondary = contrastOn(accentSecondary),
            secondaryContainer = secondaryContainer, onSecondaryContainer = textPrimary,
            tertiary = accentHighlight, onTertiary = contrastOn(accentHighlight),
            tertiaryContainer = tertiaryContainer, onTertiaryContainer = textPrimary,
            background = surface0, onBackground = textPrimary,
            surface = surface0, onSurface = textPrimary,
            surfaceVariant = surface2, onSurfaceVariant = textSecondary,
            surfaceContainerLowest = bgDeep, surfaceContainerLow = surface1, surfaceContainer = surface1,
            surfaceContainerHigh = surface2, surfaceContainerHighest = surface3,
            surfaceBright = surface4, surfaceDim = bgDeep,
            inverseSurface = textPrimary, inverseOnSurface = surface0, inversePrimary = mix(accentPrimary, surface0, 0.4f),
            outline = textMuted, outlineVariant = hairline,
            error = err, onError = contrastOn(err), errorContainer = errorContainer, onErrorContainer = textPrimary,
            scrim = Color.Black,
        )
    }
}
