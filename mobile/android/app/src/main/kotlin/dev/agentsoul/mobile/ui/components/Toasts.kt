package dev.agentsoul.mobile.ui.components

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.chipShape
import dev.agentsoul.mobile.ui.theme.mix
import dev.agentsoul.mobile.ui.theme.motionTween
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.asSharedFlow

/** 一条短提示。[ok] 为 false 时用错误色。 */
data class Toast(val text: String, val ok: Boolean = true, val id: Long = System.nanoTime())

/**
 * 全局短提示（电脑端底栏 toast：一条、绿勾或红叉、4 秒，main.rs:1498-1504、4438-4450）。
 * 用在「复制了」「已加入队列」「已应用主题」这类一闪而过的确认；要一直看得到的状态（能不能对话、进度、
 * 字段错误、导出被拦）仍然写在页面里。
 */
object Toasts {
    private val _flow = MutableSharedFlow<Toast>(extraBufferCapacity = 8, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    val flow = _flow.asSharedFlow()

    fun show(text: String, ok: Boolean = true) {
        _flow.tryEmit(Toast(text, ok))
    }
}

/** 显示时长（同电脑端 4 秒）。 */
private const val TOAST_MS = 4_000L

/**
 * 放在根布局最上层，**靠上**居中；新提示顶掉旧提示。
 *
 * 不用 Material 的 Snackbar：它的 Surface 会吃掉点按，原来放在底部时正好盖住输入框的「发送」和底栏，
 * 提示还在的那 4 秒里点发送没反应（设备测试 l 第 4 轮的原因）。这里只画一个不接收触摸的胶囊，
 * 位置在顶栏下面，不挡任何可点的东西。
 */
@Composable
fun ToastHost(modifier: Modifier = Modifier) {
    var current by remember { mutableStateOf<Toast?>(null) }
    LaunchedEffect(Unit) {
        Toasts.flow.collect { t -> current = t }
    }
    // 每条提示各自计时：新提示来了就重新计时
    LaunchedEffect(current?.id) {
        val shown = current ?: return@LaunchedEffect
        delay(TOAST_MS)
        if (current?.id == shown.id) current = null
    }
    val p = Soul.palette
    val motion = Soul.motion
    Box(modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
        AnimatedVisibility(
            visible = current != null,
            enter = fadeIn(motionTween(motion, 160)),
            exit = fadeOut(motionTween(motion, 200)),
            modifier = Modifier.padding(top = 72.dp, start = 24.dp, end = 24.dp),
        ) {
            val t = current ?: return@AnimatedVisibility
            val c = if (t.ok) p.ok else p.err
            Text(
                (if (t.ok) "✓ " else "✗ ") + t.text,
                style = Soul.type.caption.copy(color = p.textPrimary),
                modifier = Modifier
                    .widthIn(max = 520.dp)
                    .clip(p.chipShape())
                    .background(mix(p.surface3, c, 0.18f))
                    .border(1.dp, c.copy(alpha = 0.45f), p.chipShape())
                    .padding(horizontal = 14.dp, vertical = 9.dp)
                    .testTag("toast"),
            )
        }
    }
}
