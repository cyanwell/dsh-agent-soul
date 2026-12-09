package dev.agentsoul.mobile.ui.components

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Snackbar
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.chipShape
import dev.agentsoul.mobile.ui.theme.mix
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.asSharedFlow

/** 一条短提示。[ok] 为 false 时用错误色。 */
data class Toast(val text: String, val ok: Boolean = true)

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

/** 放在根布局最上层，靠下居中；新提示顶掉旧提示。 */
@Composable
fun ToastHost(modifier: Modifier = Modifier) {
    val host = remember { SnackbarHostState() }
    var ok by remember { mutableStateOf(true) }
    LaunchedEffect(Unit) {
        Toasts.flow.collect { t ->
            host.currentSnackbarData?.dismiss()
            ok = t.ok
            host.showSnackbar(t.text, duration = SnackbarDuration.Short)
        }
    }
    val p = Soul.palette
    Box(modifier.fillMaxSize(), contentAlignment = Alignment.BottomCenter) {
        SnackbarHost(host, modifier = Modifier.padding(start = 16.dp, end = 16.dp, bottom = 96.dp)) { data ->
            Snackbar(
                modifier = Modifier.testTag("toast"),
                shape = p.chipShape(),
                containerColor = mix(p.surface3, if (ok) p.ok else p.err, 0.16f),
                contentColor = p.textPrimary,
            ) { Text((if (ok) "✓ " else "✗ ") + data.visuals.message, style = Soul.type.caption.copy(color = p.textPrimary)) }
        }
    }
}
