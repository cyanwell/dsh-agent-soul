package dev.agentsoul.mobile.ui.theme

import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import dev.agentsoul.mobile.R
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

// 主题背景图：取自原生桌面 native/agent-soul-desktop/assets/v22/themes/<slug>/backdrop-2k.webp（2048×1152），
// 原样放在 res/drawable-nodpi/backdrop_<slug>.webp。电脑端 ThemeId::backdrop_filename（theme.rs:573-585）。

fun SoulThemeId.backdropRes(): Int = when (this) {
    SoulThemeId.Abyssal -> R.drawable.backdrop_abyssal_biolume
    SoulThemeId.Prism -> R.drawable.backdrop_obsidian_prism
    SoulThemeId.Astral -> R.drawable.backdrop_spatial_astral_study
    SoulThemeId.Celadon -> R.drawable.backdrop_neo_celadon_editorial
    SoulThemeId.Sunlit -> R.drawable.backdrop_sunlit_conservatory
    SoulThemeId.Astrolabe -> R.drawable.backdrop_astrolabe_lattice
    SoulThemeId.Dusk -> R.drawable.backdrop_golden_dusk_study
    SoulThemeId.Starcat -> R.drawable.backdrop_gemini_starcat
    // 2.6：P3R 用自带的 themes/p3r-reload/backdrop.webp；两套 Horizon 的 manifest 是 ambient、没带图，
    // 照电脑端 v22_shared_backdrop_candidates（theme.rs:703-738 @5dad624）的同族回退：瓷白 → 天青那张，事件视界 → 星穹那张
    SoulThemeId.P3rReload -> R.drawable.backdrop_p3r_reload
    SoulThemeId.HorizonPorcelain -> R.drawable.backdrop_neo_celadon_editorial
    SoulThemeId.HorizonVoid -> R.drawable.backdrop_spatial_astral_study
    // Tide R2 电脑端也没有专属背景（backdrop_filename 为空），走 v22 共享回退里天青那张（theme.rs:764-771 @v4.2.4-preview.1）
    SoulThemeId.TideLetterR2 -> R.drawable.backdrop_neo_celadon_editorial
    SoulThemeId.IonTide -> R.drawable.backdrop_agentsoul_ion
}

/**
 * 整页背景：主题背景图（按屏幕采样解码，不整张 2048 宽进内存）＋ 一层从上到下渐深的遮罩，
 * 保证上面的文字对比度（同 manifest 的 scrim 思路：深色主题 0.55→0.85，浅色主题 0.62→0.88）。
 * 用户在「外观」里关掉背景图时只铺纯色 surface_0。
 */
@Composable
fun ThemeBackdrop(enabled: Boolean, modifier: Modifier = Modifier, imageAlpha: Float = 1f, wallpaper: SoulThemeId? = null) {
    val p = Soul.palette
    if (!enabled) {
        Box(modifier.fillMaxSize().background(p.surface0))
        return
    }
    val ctx = LocalContext.current
    val widthPx = with(androidx.compose.ui.platform.LocalDensity.current) { LocalConfiguration.current.screenWidthDp * density }.toInt()
    val res = (wallpaper ?: p.id).backdropRes()
    var bmp by remember(res) { mutableStateOf<ImageBitmap?>(null) }
    LaunchedEffect(res, widthPx) {
        bmp = withContext(Dispatchers.IO) {
            val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeResource(ctx.resources, res, o)
            var s = 1
            // 屏幕是竖的：按高度裁切，宽度留到屏宽的 2 倍就够
            while (o.outWidth / (s * 2) >= maxOf(widthPx * 2 / 3, 720)) s *= 2
            BitmapFactory.decodeResource(ctx.resources, res, BitmapFactory.Options().apply { inSampleSize = s })?.asImageBitmap()
        }
    }
    Box(modifier.fillMaxSize().background(p.surface0).testTag("theme_backdrop")) {
        // 阅读页降暗：背景图本身压到 <= 0.20（透明度通道，Reduced 档 90ms 淡化，Off 档直接到位）
        val a by androidx.compose.animation.core.animateFloatAsState(imageAlpha, soulSpec(SoulSpring.ThemeCrossfade, MotionChannel.OpacityOrColor), label = "backdrop_alpha")
        bmp?.let { Image(bitmap = it, contentDescription = null, contentScale = ContentScale.Crop, alpha = a, modifier = Modifier.fillMaxSize().testTag("theme_backdrop_image")) }
        val (top, bottom) = if (p.isLight) 0.62f to 0.88f else 0.55f to 0.85f
        Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(p.surface0.copy(alpha = top), p.surface0.copy(alpha = bottom)))))
    }
}
