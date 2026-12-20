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
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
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
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import dev.agentsoul.mobile.ui.stage.microrig.MESH_COLS
import dev.agentsoul.mobile.ui.stage.microrig.MESH_ROWS
import dev.agentsoul.mobile.ui.stage.microrig.MicroRig
import dev.agentsoul.mobile.ui.stage.microrig.MicroRigActor
import dev.agentsoul.mobile.ui.stage.microrig.MicroRigInput
import dev.agentsoul.mobile.ui.stage.microrig.SPRING_MESH_COLS
import dev.agentsoul.mobile.ui.stage.microrig.SPRING_MESH_ROWS
import dev.agentsoul.mobile.ui.theme.SoulThemeId
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.lang.ref.WeakReference
import kotlin.math.PI
import kotlin.math.exp

/**
 * 灵境舞台。两种演员（电脑端 main.rs:9947-9976 `sync_stage_controller_for_theme` 按主题挑）：
 * - **鲸歌主题：分层微动 MicroRig**（`.microrig`，电脑端 `ActorKind::MicroRig`）：眨眼、口型、笑眼、红晕贴片、弹簧挂件
 *   都由演员（ui/stage/microrig/）算，舞台只喂情绪、口型、手指，再按「身后挂件 → 立绘 → 身前挂件 → 底部羽化」画。
 *   加载失败就退回下面的单图。
 * - **其余主题：单图微动立绘**（电脑端 `ActorKind::SinglePortraitMicro`）：星语猫娘用自己的立绘；P3R 用 Web 头像
 *   deepseek-whale；其余 8 套兜底到鲸歌立绘（ui_assets.rs:1259-1336 `resolve_theme_stage_mascot`；P3R 的 avatar_id 见
 *   theme.rs:653-665）。12×16 网格（`Canvas.drawBitmapMesh`），形变公式在 [StageMesh.displace]：非对称胸廓呼吸（周期 3.8 秒，
 *   峰值在 v = 0.34）、头部轻随、底边 v ∈ [0.86, 1] 平滑钉死不漂移、四周边缘衰减；情绪点头、腮红圆点、按动作 id 演的小动作
 *   （[StageMotions]）叠在网格上。笑眼单图做不出来，忽略。
 *
 * 两种共用：
 * - **视线**：电脑端的鼠标视差换成**手指长按后拖动**（松手回正；一开始就滑动的当作翻页面，不转向）；情绪导演的视线偏置
 *   叠在目标上，跟手时以手指为准。
 * - **情绪**（D16）：每帧推进 [StageMood]，调制目标用 approach 平滑；同时收 cues（动作、台词）和 state（回到待机时收掉）。
 * - **点按**（D08）：长按判定前松手、没滑出触摸阈值就算单击。鲸歌先问演员自己的热点，其余先查 [StageTaps] 的热点表，
 *   都没中再退到旧热点。轻语交给 [onWhisper]（StageSlot 把它接到舞台上方的气泡），[cueWhispers] 为 false 时导演指令的台词
 *   不往外交（对话页伴随条自己收指令里的轻语）。
 * - **动效档**：[motionScale] 1 = Full，0.35 = Reduced，0 = Off（电脑端同样乘这个系数）。Off 时不逐帧重画，也不演动作、
 *   不脸红，单击只出轻语；鲸歌停在基础姿态。
 * - **省电**：最多 30 帧/秒；Compose 不在前台时不会出帧，自然停下。
 */
@Composable
fun SoulStage(
    modifier: Modifier = Modifier,
    themeId: String,
    motionScale: Float = 1f,
    onWhisper: ((text: String, holdMs: Long) -> Unit)? = null,
    cueWhispers: Boolean = true,
) {
    val context = LocalContext.current
    val theme = StageTaps.themeOf(themeId)
    val art by produceState<StageArt?>(initialValue = null, theme) {
        value = loadStageArt(context, theme)
    }

    val scale = motionScale.coerceIn(0f, 1f)
    // 单图：小动作和红晕（点按和情绪指令共用一套）
    val player = remember { StageMotionPlayer() }
    // 鲸歌：情绪 → 演员输入（姿态、平滑后的调制、口型）
    val driver = remember { StageRigDriver() }
    // 点按计数跟着主题走（电脑端换主题会换舞台演员，热点计数从头来）
    val taps = remember(theme) { StageTapState() }
    val rigArt = art as? StageArt.Rig
    val actor = remember(rigArt) { rigArt?.let { MicroRigActor(it.rig) } }
    DisposableEffect(actor) { onDispose { actor?.release() } }
    // 演员每推进一次加一：它的网格、贴片不是 Compose 状态，画布读这个数来重画（只在非负数里转，见 bumpRigFrame）
    var rigFrame by remember { mutableIntStateOf(0) }

    fun bumpRigFrame() {
        rigFrame = (rigFrame + 1) and Int.MAX_VALUE
    }

    val scope = rememberCoroutineScope()
    val lineJob = remember { JobSlot() }
    val latestScale = rememberUpdatedState(scale)
    val latestTheme = rememberUpdatedState(theme)
    val latestTaps = rememberUpdatedState(taps)
    val latestActor = rememberUpdatedState(actor)
    val latestArt = rememberUpdatedState(art)
    val latestWhisper = rememberUpdatedState(onWhisper)
    val latestCueWhispers = rememberUpdatedState(cueWhispers)

    /** 动效 Off 时演员被点按 / 指令改了状态：马上退回基础姿态（Off 不逐帧推进；电脑端 Off 也是静止的）。 */
    fun settleRigIfOff() {
        val a = latestActor.value ?: return
        if (latestScale.value > 0f) return
        a.step(REST_DT, MicroRigInput(motionScale = 0f))
        bumpRigFrame()
    }

    /** 说一句：交给气泡；[voiced] 的让嘴跟着动（只有鲸歌有嘴，电脑端 speak() 推高 talk_until）。 */
    fun say(text: String, holdMs: Long, voiced: Boolean) {
        val sink = latestWhisper.value ?: return
        sink(text, holdMs)
        if (voiced && latestScale.value > 0f) driver.lip.talk(holdMs / 1000f)
    }

    /** 说一句或一串（摸头连击是三句接着出）；新的顶掉没说完的旧串，和电脑端 speak() 覆盖上一句一样。 */
    fun speak(lines: List<StageTapLine>) {
        lineJob.cancel()
        if (latestWhisper.value == null || lines.isEmpty()) return
        if (lines.size == 1 && lines[0].atSec <= 0f) {
            say(lines[0].text, stageWhisperHoldMs(lines[0].text), voiced = true)
            return
        }
        lineJob.job = scope.launch {
            var at = 0f
            for (l in lines) {
                if (l.atSec > at) {
                    delay(((l.atSec - at) * 1000f).toLong())
                    at = l.atSec
                }
                say(l.text, stageWhisperHoldMs(l.text), voiced = true)
            }
        }
    }

    /** 单击立绘归一化坐标 ([nx], [ny])（电脑端 live2d.rs:2973-3042）。动效关闭时只说话。 */
    fun react(nx: Float, ny: Float) {
        val a = latestActor.value
        val r = (
            if (a != null) {
                latestTaps.value.tapWithActor(nx, ny, latestTheme.value) { x, y -> a.interact(x, y) }
            } else {
                latestTaps.value.tap(nx, ny, latestTheme.value)
            }
            ) ?: return
        if (a != null) {
            // 旧热点的动作交给演员演；演员热点那种它在 interact 里已经演了（反应里不带动作）
            for (m in r.motions) a.triggerMotion(m)
            settleRigIfOff()
        } else if (latestScale.value > 0f) {
            for (m in r.motions) player.play(m, r.dir)
            player.blush(r.blushSec)
        }
        speak(r.lines)
    }

    // 情绪指令：演动作、说一句（电脑端 main.rs:8213-8223：set_action 说这个姿态的 7 态台词，指令带轻语时改说轻语）。
    // 没有回放：舞台不在时发的指令收不到，也不需要补。
    LaunchedEffect(Unit) {
        StageMood.cues.collect { cue ->
            // 电脑端 set_action 会停掉正在跑的编舞（live2d.rs:1011-1016）：摸头连击说到一半也停
            lineJob.cancel()
            val rigMotion = driver.onCue(cue)
            if (latestScale.value > 0f) {
                val a = latestActor.value
                if (a != null) {
                    // 鲸歌：动作交给演员（笑眼、红晕贴片、挂件它自己演），不再叠网格层的小动作，免得双重晃动
                    rigMotion?.let { a.triggerMotion(it) }
                } else {
                    player.play(cue.motion, fromCue = true)
                    if (cue.action == StageAction.Alert) player.play(StageMotionKind.Shake, fromCue = true)
                }
            }
            if (latestCueWhispers.value) {
                StageLines.forCue(cue, latestTheme.value, StageMood.ttsSpeaking.value)?.let { say(it.text, it.holdMs, it.voiced) }
            }
        }
    }
    // 开始朗读、回到待机只改 state、不发指令：回到待机时情绪带来的小动作、红晕、姿态自然收掉（点按的反应照常演完）
    LaunchedEffect(Unit) {
        StageMood.state.collect { s ->
            driver.onState(s)
            if (s == AffectiveState.Idle) player.settle()
        }
    }
    // 动效关成 Off：正在演的全清掉，鲸歌回到基础姿态；之后不逐帧推进
    LaunchedEffect(scale, actor) {
        if (scale == 0f) {
            player.clear()
            driver.lip.reset()
            actor?.let {
                it.step(REST_DT, MicroRigInput(motionScale = 0f))
                bumpRigFrame()
            }
        }
    }

    val current = art ?: return

    var breathPhase by remember { mutableFloatStateOf(0f) }
    // 长按跟手时的视线目标（-1..1，+y 向上）；null 表示没在跟手
    var finger by remember { mutableStateOf<Offset?>(null) }
    var gaze by remember { mutableStateOf(Offset.Zero) }
    var overlay by remember { mutableStateOf(StageMeshOverlay.ZERO) }
    var blush by remember { mutableFloatStateOf(0f) }

    if (scale > 0f) {
        LaunchedEffect(scale, actor) {
            var last = 0L
            while (true) {
                // 无限动画专用的取帧：Compose 测试框架会按 InfiniteAnimationPolicy 把它停掉，不会让界面测试一直「不空闲」
                withInfiniteAnimationFrameNanos { now ->
                    if (last == 0L) last = now
                    val dt = ((now - last) / 1e9f).coerceIn(0f, 0.1f)
                    if (dt >= FRAME_MIN_DT) {
                        last = now
                        StageMood.tick()
                        val target = StageMood.modulation()
                        val a = actor
                        if (a != null) {
                            // 鲸歌：情绪、口型、手指交给演员；视线平滑、网格、贴片、挂件都是它自己算
                            val f = finger
                            a.step(dt, driver.frame(dt, target, StageMood.state.value, StageMood.ttsSpeaking.value, f?.x, f?.y, scale))
                            bumpRigFrame()
                        } else {
                            breathPhase = ((breathPhase + (2f * PI.toFloat() / StageMesh.BREATH_PERIOD_SEC) * dt) % (2f * PI.toFloat()))
                            val b = (latestArt.value as? StageArt.Portrait)?.bitmap
                            val f = player.step(dt, target, (b?.width ?: 1).toFloat(), (b?.height ?: 1).toFloat(), scale)
                            // 视线目标：跟手时以手指为准；否则是情绪导演的视线偏置加小动作的视线（电脑端 gaze_xy + gaze_bias，micro_motion.rs:2468-2471）
                            val goal = finger ?: Offset(f.gazeX.coerceIn(-1f, 1f), f.gazeY.coerceIn(-1f, 1f))
                            // 追视点指数平滑（电脑端 gaze_smooth 同一思路）
                            val k = 1f - exp(-6f * dt)
                            gaze = gaze + (goal - gaze) * k
                            overlay = f.overlay
                            blush = f.blush
                        }
                    }
                }
            }
        }
    }

    val verts = remember { FloatArray((StageMesh.GRID_COLS + 1) * (StageMesh.GRID_ROWS + 1) * 2) }
    val paint = remember { Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG) }

    Canvas(
        modifier = modifier
            .semantics {
                contentDescription = "灵境角色立绘，轻点头部或脸颊互动"
                // 读屏时点不准头部：双击舞台就当摸头
                onClick(label = "摸摸头") {
                    val head = latestActor.value?.let { StageTaps.headCenter(it.hitRegions) } ?: StageTaps.headCenter(latestTheme.value)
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
                        // 换回立绘显示区里的 0..1 坐标（鲸歌按清单画布 896×1200，单图按位图；网格当下的位移忽略）
                        val (w, h) = latestArt.value?.canvasSize() ?: return@let
                        StageTaps.toPortraitUv(p.x, p.y, size.width.toFloat(), size.height.toFloat(), w, h)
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
        when (current) {
            is StageArt.Rig -> {
                val a = actor ?: return@Canvas
                // 读一下帧号，演员推进后才会重画（恒为真）
                if (rigFrame >= 0) drawRig(a, paint)
            }
            is StageArt.Portrait -> drawPortrait(
                bmp = current.bitmap,
                verts = verts,
                paint = paint,
                phase = breathPhase,
                g = gaze,
                scale = scale,
                ov = if (scale > 0f) overlay else StageMeshOverlay.ZERO,
                level = if (scale > 0f) blush else 0f,
                cheeks = cheeksFor(current.asset),
            )
        }
    }
}

/** 单图：网格形变 + 腮红 + 底部羽化。网格这段和重构前逐位相同（StageMeshTest）。 */
private fun DrawScope.drawPortrait(
    bmp: Bitmap,
    verts: FloatArray,
    paint: Paint,
    phase: Float,
    g: Offset,
    scale: Float,
    ov: StageMeshOverlay,
    level: Float,
    cheeks: CheekSpots?,
) {
    val cw = bmp.width.toFloat()
    val ch = bmp.height.toFloat()
    // 等比放进画布、脚底贴底（电脑端 compute_grounded_contain_rect）
    val fit = StageMesh.fit(size.width, size.height, cw, ch)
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
    drawFeather(fit)
}

/**
 * 鲸歌：画布先平移、缩放到「清单画布像素 → 舞台」，再按电脑端组批次的顺序画（micro_motion.rs:2683-2821）：
 * 身后的挂件（z_order < 0）→ 立绘（底图 + 当前贴片，含红晕贴片）→ 身前的挂件；最后叠底部羽化。
 * 合成图每帧都要重新取（[MicroRigActor.composite]），只在贴片有变化时它才局部重画。
 */
private fun DrawScope.drawRig(actor: MicroRigActor, paint: Paint) {
    val fit = StageMesh.fit(size.width, size.height, actor.canvasWidth.toFloat(), actor.canvasHeight.toFloat())
    drawIntoCanvas { c ->
        val nc = c.nativeCanvas
        nc.save()
        nc.translate(fit.left, fit.top)
        nc.scale(fit.scale, fit.scale)
        for (s in actor.springs) {
            if (s.behind) nc.drawBitmapMesh(s.bitmap, SPRING_MESH_COLS, SPRING_MESH_ROWS, s.mesh, 0, null, 0, paint)
        }
        nc.drawBitmapMesh(actor.composite(), MESH_COLS, MESH_ROWS, actor.masterMesh, 0, null, 0, paint)
        for (s in actor.springs) {
            if (!s.behind) nc.drawBitmapMesh(s.bitmap, SPRING_MESH_COLS, SPRING_MESH_ROWS, s.mesh, 0, null, 0, paint)
        }
        nc.restore()
    }
    drawFeather(fit)
}

/** 底部羽化：立绘最下面 8.5% 渐隐（电脑端 feather_uv 0.085）。 */
private fun DrawScope.drawFeather(fit: StagePortraitFit) {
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

/** 台上画什么：鲸歌分层微动，或单图立绘。 */
private sealed interface StageArt {
    /** 立绘显示区的尺寸（像素）：点按换算、摆放都按它。 */
    fun canvasSize(): Pair<Float, Float>

    class Rig(val rig: MicroRig) : StageArt {
        override fun canvasSize() = rig.canvasWidth.toFloat() to rig.canvasHeight.toFloat()
    }

    class Portrait(val bitmap: Bitmap, val asset: String) : StageArt {
        override fun canvasSize() = bitmap.width.toFloat() to bitmap.height.toFloat()
    }
}

/** 鲸歌主题先试 MicroRig，加载失败（或不是鲸歌）用单图。 */
private suspend fun loadStageArt(context: Context, theme: SoulThemeId): StageArt? {
    if (theme == SoulThemeId.Abyssal) StageRigCache.get(context)?.let { return StageArt.Rig(it) }
    val asset = stageAssetFor(theme)
    return withContext(Dispatchers.IO) { loadStageBitmap(context, asset) }?.let { StageArt.Portrait(it, asset) }
}

/**
 * 解好的鲸歌分层微动，进程内共用：对话页伴随条和全屏弹层可能同时在台上，MicroRig 只读，可以给几个演员共用
 * （每个演员只多一张合成图）。弱引用：没有舞台在用时可以回收，下次再解。
 */
private object StageRigCache {
    private val mutex = Mutex()
    private var cached: WeakReference<MicroRig>? = null

    suspend fun get(context: Context): MicroRig? = mutex.withLock {
        cached?.get() ?: MicroRig.load(context.applicationContext, RIG_ASSET)?.also { cached = WeakReference(it) }
    }
}

/** 主题 id → 单图立绘资源（assets/stage/ 下）。鲸歌主题台上优先是 MicroRig，加载失败才用这张。 */
fun stageAssetFor(themeId: String): String = stageAssetFor(StageTaps.themeOf(themeId))

/** 同上，按主题。 */
fun stageAssetFor(theme: SoulThemeId): String = when (theme) {
    SoulThemeId.IonTide -> ION_ASSET
    SoulThemeId.Starcat -> STARCAT_ASSET
    // P3R：电脑端找不到专属立绘，落到 Web 头像 avatars/deepseek-whale/base.png（ui_assets.rs:1316-1325，avatar_id 见 theme.rs:655）
    SoulThemeId.P3rReload -> P3R_ASSET
    else -> ABYSSAL_ASSET
}

/**
 * 头像（对话页伴随条）从哪张图里裁：鲸歌主题台上是 MicroRig，它的主立绘和 Web 头像 deepseek-whale（P3R 用的那张）
 * 是同一张画（构图、脸一样，只是尾巴、发绺拆成了挂件），头像跟着用它，免得头像和台上不是同一个表情。其余主题同 [stageAssetFor]。
 */
fun stageAvatarAssetFor(themeId: String): String = when (val t = StageTaps.themeOf(themeId)) {
    SoulThemeId.Abyssal -> P3R_ASSET
    else -> stageAssetFor(t)
}

private const val ION_ASSET = "stage/agentsoul-ion.webp"
private const val ABYSSAL_ASSET = "stage/abyssal-biolume.png"
private const val STARCAT_ASSET = "stage/gemini-starcat.png"
private const val P3R_ASSET = "stage/p3r-deepseek-whale.png"
private const val RIG_ASSET = "stage/abyssal-biolume.microrig"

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
    // 941 × 1672 透明月蝶礼裙立绘，左颊和右颊处于不同高度。
    ION_ASSET -> CheekSpots(0.451f, 0.113f, 0.522f, 0.101f, 0.018f)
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

/** 让鲸歌退回基础姿态时推进的那一小步（动效系数 0，时长不影响结果）。 */
private const val REST_DT = 1f / 60f

/** 腮红颜色（电脑端 live2d.rs:2609 的 (251, 113, 133)）。 */
private val BLUSH_COLOR = Color(251, 113, 133)

/** 腮红中心的不透明度上限（电脑端实心圆是 96/255 ≈ 0.38；这里是渐变，中心略浓一点）。 */
private const val BLUSH_PEAK_ALPHA = 0.45f

/** 腮红竖向压扁到 0.62，成横向的椭圆。 */
private const val BLUSH_SQUASH = 0.62f
