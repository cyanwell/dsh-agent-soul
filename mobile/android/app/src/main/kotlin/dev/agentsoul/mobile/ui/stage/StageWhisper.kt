package dev.agentsoul.mobile.ui.stage

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.ui.theme.MotionMode
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.blockShape
import dev.agentsoul.mobile.ui.theme.mix
import dev.agentsoul.mobile.ui.theme.motionTween
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/*
 * 灵境轻语气泡（D08）：舞台上方显示最近一条轻语，来源是情绪指令或点按。
 * 对应电脑端 live2d.rs:6299-6369 draw_speech_bubble：0.24 秒缓动淡入并微微上浮，到点前 0.35 秒淡出；
 * 毛玻璃底、主题色描边、左侧一道强调条，字用主文字色。
 * 有意和电脑端不同：电脑端每处写死停留 3.2–4.4 秒、只显示一行；手机按字数停留 2.5–4 秒，最多两行。
 */

/** 一条轻语。[seq] 单调递增：同一句话再说一次也要重新淡入、重新计时。 */
data class StageWhisper(val seq: Long, val text: String, val holdMs: Long)

/** 轻语停留时长：按字数 2.5–4 秒（1.6 秒打底，每个字 0.08 秒）。 */
fun stageWhisperHoldMs(text: String): Long {
    val n = text.codePointCount(0, text.length)
    return (1600L + 80L * n).coerceIn(2500L, 4000L)
}

/** 气泡的状态：舞台（SoulStage 的 onWhisper）往里塞，[StageWhisperBubble] 显示。只在主线程用。 */
@Stable
class StageWhisperState {
    var current: StageWhisper? by mutableStateOf(null)
        private set
    private var seq = 0L

    /** 换成这一句（新的一句顶掉旧的，和电脑端 speak() 一样）；空白不显示。 */
    fun show(text: String, holdMs: Long = stageWhisperHoldMs(text)) {
        val t = text.trim()
        if (t.isEmpty()) return
        seq += 1
        current = StageWhisper(seq, t, holdMs)
    }

    /** 这一句播完了：还是它就收起（中途换了新的一句就不动）。 */
    fun dismiss(seq: Long) {
        if (current?.seq == seq) current = null
    }
}

@Composable
fun rememberStageWhisperState(): StageWhisperState = remember { StageWhisperState() }

/**
 * 轻语气泡。放在舞台上方（StageSlot 里 TopCenter）；不接收触摸，点按穿过它落到立绘上。
 * 动效档：Full 淡入 + 上浮；Reduced 90 毫秒线性淡入淡出、不上浮；Off 直接出现、直接消失。
 * 文字带 liveRegion = Polite，读屏会在不打断的时机念出新的一句。
 */
@Composable
fun StageWhisperBubble(state: StageWhisperState, modifier: Modifier = Modifier) {
    val w = state.current ?: return
    val p = Soul.palette
    val mode = Soul.motion
    val fade = remember { Animatable(0f) }
    val lift = remember { Animatable(0f) }
    LaunchedEffect(w.seq) {
        // 新的一句从头淡入（电脑端 speak() 也是把 speech_shown_at 拨回当下，重新走 0.24 秒入场）
        fade.snapTo(0f)
        lift.snapTo(if (mode == MotionMode.Full) 1f else 0f)
        coroutineScope {
            launch { fade.animateTo(1f, motionTween(mode, ENTER_MS)) }
            if (mode == MotionMode.Full) launch { lift.animateTo(0f, tween(ENTER_MS)) }
        }
        delay(w.holdMs)
        fade.animateTo(0f, motionTween(mode, EXIT_MS))
        state.dismiss(w.seq)
    }
    val shape = p.blockShape(14f)
    val accent = p.accentPrimary
    Text(
        w.text,
        style = Soul.type.caption.copy(color = p.textPrimary),
        maxLines = 2,
        overflow = TextOverflow.Ellipsis,
        modifier = modifier
            .graphicsLayer {
                alpha = fade.value
                translationY = lift.value * LIFT_DP.dp.toPx()
            }
            .widthIn(max = 320.dp)
            .clip(shape)
            .background(p.bgGlassStrong)
            // 左侧强调条（电脑端 left_bar）
            .drawBehind { drawRect(accent, size = Size(3.dp.toPx(), size.height)) }
            .border(1.dp, mix(p.hairline, accent, 0.45f), shape)
            .padding(start = 14.dp, end = 12.dp, top = 7.dp, bottom = 7.dp)
            .semantics { liveRegion = LiveRegionMode.Polite }
            .testTag("stage_whisper"),
    )
}

private const val ENTER_MS = 240
private const val EXIT_MS = 350
private const val LIFT_DP = 6f
