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
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import dev.agentsoul.mobile.ui.theme.SoulThemeId
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.PI
import kotlin.math.exp

/**
 * 灵境舞台：单图微动立绘（对应电脑端 `stage/micro_motion.rs` 的 `ActorKind::SinglePortraitMicro`）。
 *
 * - **立绘**：星语猫娘用自己的立绘；P3R 用 Web 头像 deepseek-whale；其余主题一律用深海鲸歌的开源立绘。
 *   和电脑端 main.rs:9947-9976 `sync_stage_controller_for_theme` → ui_assets.rs:1259-1336 `resolve_theme_stage_mascot`
 *   落到的图一致（P3R 的 avatar_id 是 deepseek-whale，theme.rs:653-665；其余 8 套的专属立绘不在公开仓库里，兜底到鲸歌）。
 * - **动起来的方式**：12×16 网格（`Canvas.drawBitmapMesh`），形变公式在 [StageMesh.displace]：非对称胸廓呼吸（周期 3.8 秒，
 *   峰值在 v = 0.34）、头部轻随、底边 v ∈ [0.86, 1] 平滑钉死不漂移、四周边缘衰减；电脑端的鼠标视差在手机上换成
 *   **手指长按后拖动**（松手回正；一开始就滑动的当作翻页面，不转向），底部 8.5% 羽化淡出。
 * - **情绪表现**（D16）：每帧推进 [StageMood] 并读调制——视线偏置叠到视线目标上（跟手时以手指为准）、诉说时头部按说话节奏
 *   点头、两颊画腮红；笑眼单图做不出来（要换眼部贴片，见 MicroRig），忽略。情绪指令按动作 id 演近似的小动作（[StageMotions]）。
 * - **点按互动**（D08）：长按判定前松手、没滑出触摸阈值就算单击，按电脑端热点做小动作、红晕、轻语（[StageTaps]）。
 *   轻语交给 [onWhisper]（StageSlot 把它接到舞台上方的气泡）。
 * - **动效档**：[motionScale] 1 = Full，0.35 = Reduced，0 = Off（电脑端同样乘这个系数；小动作、点头也乘它；
 *   Off 时不逐帧重画，也不演动作、不脸红，单击只出轻语）。
 * - **省电**：最多 30 帧/秒；Compose 不在前台时不会出帧，自然停下。
 */
@Composable
fun SoulStage(
    modifier: Modifier = Modifier,
    themeId: String,
    motionScale: Float = 1f,
    onWhisper: ((String) -> Unit)? = null,
) {
    val context = LocalContext.current
    val asset = stageAssetFor(themeId)
    val bitmap by produceState<Bitmap?>(initialValue = null, asset) {
        value = withContext(Dispatchers.IO) { loadStageBitmap(context, asset) }
    }

    val scale = motionScale.coerceIn(0f, 1f)
    val theme = StageTaps.themeOf(themeId)
    // 小动作和红晕：点按和情绪指令共用一套（只在主线程碰）
    val player = remember { StageMotionPlayer() }
    // 点按计数跟着主题走（电脑端换主题会换舞台演员，热点计数从头来）
    val taps = remember(theme) { StageTapState() }
    val scope = rememberCoroutineScope()
    val lineJob = remember { JobSlot() }
    val latestScale = rememberUpdatedState(scale)
    val latestTheme = rememberUpdatedState(theme)
    val latestTaps = rememberUpdatedState(taps)
    val latestWhisper = rememberUpdatedState(onWhisper)

    /** 说一句或一串（摸头连击是三句接着出）；新的顶掉没说完的旧串，和电脑端 speak() 覆盖上一句一样。 */
    fun speak(lines: List<StageTapLine>) {
        lineJob.cancel()
        if (latestWhisper.value == null || lines.isEmpty()) return
        if (lines.size == 1 && lines[0].atSec <= 0f) {
            latestWhisper.value?.invoke(lines[0].text)
            return
        }
        lineJob.job = scope.launch {
            var at = 0f
            for (l in lines) {
                if (l.atSec > at) {
                    delay(((l.atSec - at) * 1000f).toLong())
                    at = l.atSec
                }
                latestWhisper.value?.invoke(l.text)
            }
        }
    }

    /** 单击立绘归一化坐标 ([nx], [ny])：小动作、红晕、轻语（电脑端 live2d.rs:2973-3042）。动效关闭时只说话。 */
    fun react(nx: Float, ny: Float) {
        val r = latestTaps.value.tap(nx, ny, latestTheme.value) ?: return
        if (latestScale.value > 0f) {
            for (m in r.motions) player.play(m, r.dir)
            player.blush(r.blushSec)
        }
        speak(r.lines)
    }

    // 情绪指令：演小动作、说一句。电脑端 main.rs:8213-8223：set_action 会说这个姿态的 7 态台词，指令带轻语时改说轻语。
    // 没有回放：舞台不在时发的指令收不到，也不需要补。
    LaunchedEffect(Unit) {
        StageMood.cues.collect { cue ->
            if (latestScale.value > 0f) {
                player.play(cue.motion, fromCue = true)
                if (cue.action == StageAction.Alert) player.play(StageMotionKind.Shake, fromCue = true)
            }
            val text = cue.whisper?.takeIf { it.isNotBlank() } ?: StageLines.action(cue.action, latestTheme.value)
            speak(listOf(StageTapLine(0f, text)))
        }
    }
    // 回到待机只改 state、不发指令：情绪带来的小动作和红晕自然收掉（点按的反应照常演完）
    LaunchedEffect(Unit) {
        StageMood.state.collect { s -> if (s == AffectiveState.Idle) player.settle() }
    }
    // 动效关成 Off：正在演的全清掉，回到 Full / Reduced 时不接着演半截
    LaunchedEffect(scale) { if (scale == 0f) player.clear() }

    val bmp = bitmap ?: return
    val latestBmp = rememberUpdatedState(bmp)

    var breathPhase by remember { mutableFloatStateOf(0f) }
    // 长按跟手时的视线目标；null 表示没在跟手
    var finger by remember { mutableStateOf<Offset?>(null) }
    var gaze by remember { mutableStateOf(Offset.Zero) }
    var overlay by remember { mutableStateOf(StageMeshOverlay.ZERO) }
    var blush by remember { mutableFloatStateOf(0f) }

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
                        breathPhase = ((breathPhase + (2f * PI.toFloat() / StageMesh.BREATH_PERIOD_SEC) * dt) % (2f * PI.toFloat()))
                        StageMood.tick()
                        val b = latestBmp.value
                        val f = player.step(dt, StageMood.modulation(), b.width.toFloat(), b.height.toFloat(), scale)
                        // 视线目标：跟手时以手指为准；否则是情绪导演的视线偏置加小动作的视线（电脑端 gaze_xy + gaze_bias，micro_motion.rs:2468-2471）
                        val target = finger ?: Offset(f.gazeX.coerceIn(-1f, 1f), f.gazeY.coerceIn(-1f, 1f))
                        // 追视点指数平滑（电脑端 gaze_smooth 同一思路）
                        val k = 1f - exp(-6f * dt)
                        gaze = gaze + (target - gaze) * k
                        overlay = f.overlay
                        blush = f.blush
                    }
                }
            }
        }
    }

    val verts = remember(bmp) { FloatArray((StageMesh.GRID_COLS + 1) * (StageMesh.GRID_ROWS + 1) * 2) }
    val paint = remember { Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG) }
    val cheeks = cheeksFor(asset)

    Canvas(
        modifier = modifier
            .semantics {
                contentDescription = "灵境角色立绘，轻点头部或脸颊互动"
                // 读屏时点不准头部：双击舞台就当摸头
                onClick(label = "摸摸头") {
                    val head = StageTaps.headCenter(latestTheme.value)
                    react(head.x, head.y)
                    true
                }
            }
            .graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen)
            .pointerInput(scale) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    fun aim(p: Offset) {
                        finger = Offset(
                            ((p.x / size.width) * 2f - 1f).coerceIn(-1f, 1f),
                            -((p.y / size.height) * 2f - 1f).coerceIn(-1f, 1f),
                        )
                    }
                    // 按住才转向：手指先在原地停一会儿（超过长按判定前不动），
                    // 一旦像是在滑动页面（移动超过触摸阈值，或被上层的滚动消费掉）就放弃，并回正——
                    // 否则滑页面时画布在手指下移动，人物会跟着来回扭（使用者反馈的「抽搐」之一）
                    val slop = viewConfiguration.touchSlop
                    // 单击：长按判定前松手、没被上层消费、也没滑出触摸阈值。只记下位置，下面放弃跟手的条件一点没改
                    var tapAt: Offset? = null
                    // 长按判定期内：松手或滑出阈值 → 不是在跟手（返回 true 表示放弃）
                    val gaveUp = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                        var quit = false
                        while (!quit) {
                            val ch = awaitPointerEvent().changes.firstOrNull { it.id == down.id }
                            quit = ch == null || !ch.pressed || ch.isConsumed || (ch.position - down.position).getDistance() > slop
                            if (ch != null && !ch.pressed && !ch.isConsumed && (ch.position - down.position).getDistance() <= slop) {
                                tapAt = ch.position
                            }
                        }
                        true
                    }
                    tapAt?.let { p ->
                        val b = latestBmp.value
                        StageTaps.toPortraitUv(p.x, p.y, size.width.toFloat(), size.height.toFloat(), b.width.toFloat(), b.height.toFloat())
                            ?.let { uv -> react(uv.x, uv.y) }
                    }
                    // 动效关闭时不跟手（原来 Off 档整段不处理手势；现在只多认一个单击，不消费任何事件）
                    if (gaveUp == null && scale > 0f) {
                        // 按住不动过了长按时间：开始跟手，直到松手
                        aim(down.position)
                        while (true) {
                            val ch = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                            if (!ch.pressed) break
                            aim(ch.position)
                            ch.consume()
                        }
                    }
                    finger = null
                }
            },
    ) {
        val cw = bmp.width.toFloat()
        val ch = bmp.height.toFloat()
        // 等比放进画布、脚底贴底（电脑端 compute_grounded_contain_rect）
        val fit = StageMesh.fit(size.width, size.height, cw, ch)
        val phase = breathPhase
        val g = gaze
        val ov = if (scale > 0f) overlay else StageMeshOverlay.ZERO
        var i = 0
        for (r in 0..StageMesh.GRID_ROWS) {
            val v = r.toFloat() / StageMesh.GRID_ROWS
            for (c in 0..StageMesh.GRID_COLS) {
                val u = c.toFloat() / StageMesh.GRID_COLS
                val d = StageMesh.displace(u, v, cw, ch, phase, g.x, g.y, scale, ov)
                verts[i++] = fit.left + (u * cw + d.x) * fit.scale
                verts[i++] = fit.top + (v * ch + d.y) * fit.scale
            }
        }
        drawIntoCanvas { it.nativeCanvas.drawBitmapMesh(bmp, StageMesh.GRID_COLS, StageMesh.GRID_ROWS, verts, 0, null, 0, paint) }
        // 两颊红晕：柔和的径向渐变圆点，横向压扁；位置跟着网格走（电脑端 live2d.rs:2601-2614 画两个半透明圆，
        // 颜色 (251, 113, 133)、alpha = blush × 96，按 sample_center_offset 跟头部位移）
        val level = if (scale > 0f) blush else 0f
        if (level > 0.01f && cheeks != null) {
            val radius = cheeks.radius * cw * fit.scale
            val a = (BLUSH_PEAK_ALPHA * level).coerceIn(0f, 1f)
            for (k in 0..1) {
                val u = if (k == 0) cheeks.lu else cheeks.ru
                val v = if (k == 0) cheeks.lv else cheeks.rv
                val d = StageMesh.displace(u, v, cw, ch, phase, g.x, g.y, scale, ov)
                val center = Offset(fit.left + (u * cw + d.x) * fit.scale, fit.top + (v * ch + d.y) * fit.scale)
                val brush = Brush.radialGradient(
                    0f to BLUSH_COLOR.copy(alpha = a),
                    0.55f to BLUSH_COLOR.copy(alpha = a * 0.55f),
                    1f to BLUSH_COLOR.copy(alpha = 0f),
                    center = center,
                    radius = radius,
                )
                withTransform({ this.scale(1f, BLUSH_SQUASH, center) }) { drawCircle(brush, radius = radius, center = center) }
            }
        }
        // 底部羽化：最下面 8.5% 渐隐（电脑端 feather_uv 0.085）
        drawRect(
            brush = Brush.verticalGradient(
                0f to Color.Black,
                (1f - StageMesh.FEATHER_UV) to Color.Black,
                1f to Color.Transparent,
                startY = fit.top,
                endY = fit.top + fit.height,
            ),
            blendMode = BlendMode.DstIn,
        )
    }
}

/** 主题 id → 立绘资源（assets/stage/ 下）。 */
fun stageAssetFor(themeId: String): String = when (StageTaps.themeOf(themeId)) {
    SoulThemeId.Starcat -> STARCAT_ASSET
    // P3R：电脑端找不到专属立绘，落到 Web 头像 avatars/deepseek-whale/base.png（ui_assets.rs:1316-1325，avatar_id 见 theme.rs:655）
    SoulThemeId.P3rReload -> P3R_ASSET
    else -> ABYSSAL_ASSET
}

private const val ABYSSAL_ASSET = "stage/abyssal-biolume.png"
private const val STARCAT_ASSET = "stage/gemini-starcat.png"
private const val P3R_ASSET = "stage/p3r-deepseek-whale.png"

/** 读立绘：高超过 1024 像素就按 2 的幂缩小解码，省内存。读不到返回 null（不显示角色，不报错）。 */
fun loadStageBitmap(context: Context, asset: String): Bitmap? = runCatching {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    context.assets.open(asset).use { BitmapFactory.decodeStream(it, null, bounds) }
    var sample = 1
    while (bounds.outHeight / (sample * 2) >= MAX_DECODE_HEIGHT) sample *= 2
    val opts = BitmapFactory.Options().apply { inSampleSize = sample }
    context.assets.open(asset).use { BitmapFactory.decodeStream(it, null, opts) }
}.getOrNull()

/** 两颊红晕：左右脸颊中心（立绘归一化坐标）和半径（占立绘宽度）。对着三张立绘放大看出来的，各行注释是像素位置。 */
private class CheekSpots(val lu: Float, val lv: Float, val ru: Float, val rv: Float, val radius: Float)

private fun cheeksFor(asset: String): CheekSpots? = when (asset) {
    // 768×1024：左颊 (336, 171)、右颊 (389, 157)；头往右上歪，两颊不等高
    ABYSSAL_ASSET -> CheekSpots(0.437f, 0.167f, 0.507f, 0.153f, 0.020f)
    // 583×1280：左颊 (250, 212)、右颊 (325, 212)
    STARCAT_ASSET -> CheekSpots(0.429f, 0.166f, 0.557f, 0.166f, 0.030f)
    // 896×1200：左颊 (366, 236)、右颊 (434, 216)
    P3R_ASSET -> CheekSpots(0.408f, 0.197f, 0.484f, 0.180f, 0.018f)
    else -> null
}

/** 手里只攥一个协程：新的顶掉旧的。 */
private class JobSlot {
    var job: Job? = null

    fun cancel() {
        job?.cancel()
        job = null
    }
}

private const val MAX_DECODE_HEIGHT = 1024

/** 两次推进之间至少隔多久（约 30 帧/秒）。故意比 1/30 秒略小：60Hz 屏上两帧间隔约 33.3ms，卡在门槛上会时而 2 帧、时而 3 帧才推进一次，呼吸一顿一顿的。 */
private const val FRAME_MIN_DT = 0.030f

/** 腮红颜色（电脑端 live2d.rs:2609 的 (251, 113, 133)）。 */
private val BLUSH_COLOR = Color(251, 113, 133)

/** 腮红中心的不透明度上限（电脑端实心圆是 96/255 ≈ 0.38；这里是渐变，中心略浓一点）。 */
private const val BLUSH_PEAK_ALPHA = 0.45f

/** 腮红竖向压扁到 0.62，成横向的椭圆。 */
private const val BLUSH_SQUASH = 0.62f
