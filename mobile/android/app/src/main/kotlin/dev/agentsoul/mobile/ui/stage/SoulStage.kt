package dev.agentsoul.mobile.ui.stage

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Paint
import androidx.compose.animation.core.withInfiniteAnimationFrameNanos
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlin.math.PI
import kotlin.math.exp
import kotlin.math.hypot
import kotlin.math.min
import kotlin.math.sin
import kotlin.math.sqrt

/**
 * 灵境舞台：单图微动立绘（对应电脑端 `stage/micro_motion.rs` 的 `ActorKind::SinglePortraitMicro`）。
 *
 * - **立绘**：星语猫娘主题用自己的立绘，其余主题一律用深海鲸歌的开源立绘——和电脑端
 *   `ui_assets.rs` 的 `resolve_theme_stage_mascot` 落到的结果一致（其余主题的专属立绘不在公开仓库里）。
 * - **动起来的方式**：12×16 网格（`Canvas.drawBitmapMesh`）。照电脑端的公式做非对称胸廓呼吸（周期 3.8 秒，
 *   峰值在 v = 0.34）、头部轻随、底边 v ∈ [0.86, 1] 平滑钉死不漂移、四周边缘衰减；电脑端的鼠标视差在手机上换成
 *   **手指长按后拖动**（松手回正；一开始就滑动的当作翻页面，不转向），底部 8.5% 羽化淡出。
 * - **动效档**：[motionScale] 1 = Full，0.35 = Reduced，0 = Off（电脑端同样乘这个系数；Off 时不再逐帧重画）。
 * - **省电**：最多 30 帧/秒；Compose 不在前台时不会出帧，自然停下。
 */
@Composable
fun SoulStage(modifier: Modifier = Modifier, themeId: String, motionScale: Float = 1f) {
    val context = LocalContext.current
    val asset = stageAssetFor(themeId)
    val bitmap by produceState<Bitmap?>(initialValue = null, asset) {
        value = withContext(Dispatchers.IO) { loadStageBitmap(context, asset) }
    }
    val bmp = bitmap ?: return

    val scale = motionScale.coerceIn(0f, 1f)
    var breathPhase by remember { mutableFloatStateOf(0f) }
    var gazeTarget by remember { mutableStateOf(Offset.Zero) }
    var gaze by remember { mutableStateOf(Offset.Zero) }

    if (scale > 0f) {
        LaunchedEffect(scale) {
            var last = 0L
            while (true) {
                // 无限动画专用的取帧：Compose 测试框架会按 InfiniteAnimationPolicy 把它停掉，不会让界面测试一直「不空闲」
                withInfiniteAnimationFrameNanos { now ->
                    if (last == 0L) last = now
                    val dt = ((now - last) / 1e9f).coerceIn(0f, 0.1f)
                    if (dt >= FRAME_MIN_DT) {
                        last = now
                        breathPhase = ((breathPhase + (2f * PI.toFloat() / BREATH_PERIOD_SEC) * dt) % (2f * PI.toFloat()))
                        // 追视点指数平滑（电脑端 gaze_smooth 同一思路）
                        val k = 1f - exp(-6f * dt)
                        gaze = gaze + (gazeTarget - gaze) * k
                    }
                }
            }
        }
    }

    val verts = remember(bmp) { FloatArray((GRID_COLS + 1) * (GRID_ROWS + 1) * 2) }
    val paint = remember { Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG) }

    Canvas(
        modifier = modifier
            .semantics { contentDescription = "灵境角色立绘" }
            .graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen)
            .pointerInput(scale) {
                if (scale <= 0f) return@pointerInput
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    fun aim(p: Offset) {
                        gazeTarget = Offset(
                            ((p.x / size.width) * 2f - 1f).coerceIn(-1f, 1f),
                            -((p.y / size.height) * 2f - 1f).coerceIn(-1f, 1f),
                        )
                    }
                    // 按住才转向：手指先在原地停一会儿（超过长按判定前不动），
                    // 一旦像是在滑动页面（移动超过触摸阈值，或被上层的滚动消费掉）就放弃，并回正——
                    // 否则滑页面时画布在手指下移动，人物会跟着来回扭（使用者反馈的「抽搐」之一）
                    val slop = viewConfiguration.touchSlop
                    // 长按判定期内：松手或滑出阈值 → 不是在跟手（返回 true 表示放弃）
                    val gaveUp = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                        var quit = false
                        while (!quit) {
                            val ch = awaitPointerEvent().changes.firstOrNull { it.id == down.id }
                            quit = ch == null || !ch.pressed || ch.isConsumed || (ch.position - down.position).getDistance() > slop
                        }
                        true
                    }
                    if (gaveUp == null) {
                        // 按住不动过了长按时间：开始跟手，直到松手
                        aim(down.position)
                        while (true) {
                            val ch = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                            if (!ch.pressed) break
                            aim(ch.position)
                            ch.consume()
                        }
                    }
                    gazeTarget = Offset.Zero
                }
            },
    ) {
        val cw = bmp.width.toFloat()
        val ch = bmp.height.toFloat()
        // 等比放进画布、脚底贴底（电脑端 compute_grounded_contain_rect）
        val fit = min(size.width / cw, size.height / ch)
        val dw = cw * fit
        val dh = ch * fit
        val left = (size.width - dw) / 2f
        val top = size.height - dh

        val raw = sin(breathPhase - 0.24f * sin(breathPhase))
        val breath = raw * scale
        val pxX = PARALLAX_PX_X * scale
        val pxY = PARALLAX_PX_Y * scale
        var i = 0
        for (r in 0..GRID_ROWS) {
            val v = r.toFloat() / GRID_ROWS
            val pinBottom = 1f - smoothstep(0.86f, 1f, v)
            val dvChest = (v - 0.34f) / 0.19f
            val chestVEnv = exp(-dvChest * dvChest)
            val headEnv = 1f - smoothstep(0.10f, 0.36f, v)
            for (c in 0..GRID_COLS) {
                val u = c.toFloat() / GRID_COLS
                val duChest = (u - 0.49f) / 0.28f
                val chestW = chestVEnv * exp(-duChest * duChest)
                val borderSoft = 0.45f + 0.55f * sqrt((4f * u * (1f - u)).coerceIn(0f, 1f))
                val dxBreath = (u - 0.49f) * cw * BREATH_AMP_X * chestW * breath
                val dyBreath = -ch * BREATH_AMP_Y * (0.78f * chestW + 0.32f * headEnv) * breath
                val depthFocus = (0.35f + 0.65f * (1f - min(hypot(u - 0.5f, (v - 0.28f) * 0.8f), 1f))) * borderSoft
                val dxPar = gaze.x * 0.65f * pxX * depthFocus
                val dyPar = -gaze.y * 0.65f * pxY * depthFocus
                val headTilt = maxOf(0.34f - v, 0f) * gaze.x * (cw * 0.008f) * borderSoft * scale
                val fx = u * cw + (dxBreath + dxPar + headTilt) * pinBottom
                val fy = v * ch + (dyBreath + dyPar) * pinBottom
                verts[i++] = left + fx * fit
                verts[i++] = top + fy * fit
            }
        }
        drawIntoCanvas { it.nativeCanvas.drawBitmapMesh(bmp, GRID_COLS, GRID_ROWS, verts, 0, null, 0, paint) }
        // 底部羽化：最下面 8.5% 渐隐（电脑端 feather_uv 0.085）
        drawRect(
            brush = Brush.verticalGradient(
                0f to Color.Black,
                (1f - FEATHER_UV) to Color.Black,
                1f to Color.Transparent,
                startY = top,
                endY = top + dh,
            ),
            blendMode = BlendMode.DstIn,
        )
    }
}

/** 主题 id → 立绘资源（assets/stage/ 下）。 */
fun stageAssetFor(themeId: String): String =
    if (themeId.trim().lowercase() in STARCAT_IDS) "stage/gemini-starcat.png" else "stage/abyssal-biolume.png"

private val STARCAT_IDS = setOf("gemini-starcat", "gemini_starcat", "starcat")

/** 读立绘：高超过 1024 像素就按 2 的幂缩小解码，省内存。读不到返回 null（不显示角色，不报错）。 */
fun loadStageBitmap(context: Context, asset: String): Bitmap? = runCatching {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    context.assets.open(asset).use { BitmapFactory.decodeStream(it, null, bounds) }
    var sample = 1
    while (bounds.outHeight / (sample * 2) >= MAX_DECODE_HEIGHT) sample *= 2
    val opts = BitmapFactory.Options().apply { inSampleSize = sample }
    context.assets.open(asset).use { BitmapFactory.decodeStream(it, null, opts) }
}.getOrNull()

private fun smoothstep(e0: Float, e1: Float, x: Float): Float {
    val t = ((x - e0) / (e1 - e0)).coerceIn(0f, 1f)
    return t * t * (3f - 2f * t)
}

// 下面的常数都照电脑端 micro_motion.rs 的默认值
private const val GRID_COLS = 12
private const val GRID_ROWS = 16
private const val BREATH_AMP_Y = 0.0052f
private const val BREATH_AMP_X = 0.0065f
private const val BREATH_PERIOD_SEC = 3.8f
private const val PARALLAX_PX_X = 13.5f
private const val PARALLAX_PX_Y = 8.5f
private const val FEATHER_UV = 0.085f
private const val MAX_DECODE_HEIGHT = 1024
/** 两次推进之间至少隔多久（约 30 帧/秒）。故意比 1/30 秒略小：60Hz 屏上两帧间隔约 33.3ms，卡在门槛上会时而 2 帧、时而 3 帧才推进一次，呼吸一顿一顿的。 */
private const val FRAME_MIN_DT = 0.030f
