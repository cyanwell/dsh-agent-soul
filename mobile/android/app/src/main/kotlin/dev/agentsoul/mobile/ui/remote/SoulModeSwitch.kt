package dev.agentsoul.mobile.ui.remote

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.agentsoul.mobile.core.RemoteState
import dev.agentsoul.mobile.ui.components.Dot
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.chipShape
import dev.agentsoul.mobile.ui.theme.mix

/**
 * 去「设置 → 连接 → 远程灵魂」的入口，由 AppRoot 在对话页这条路由里提供。
 * 没提供时（比如测试里单独摆这个开关），切到远程只改模式，由远程对话页给「去连接」。
 */
val LocalOpenRemoteConnect = staticCompositionLocalOf<(() -> Unit)?> { null }

/**
 * 「本机灵魂 / 远程灵魂」的显式切换（UI-CONTRACT §1.18 H），读写 [RemoteSoulPrefs.remoteMode]。
 * - 切到远程：还没配过地址 → 去远程灵魂页（[LocalOpenRemoteConnect]）；配过地址但没连上 → 用记下的地址连。
 * - 切回本机：不断开远程连接（连不连由用户在远程灵魂页管）。
 * - 电脑离线时这里只显示圆点状态，绝不自动切回本机。
 */
@Composable
fun SoulModeSwitch(modifier: Modifier = Modifier) {
    val ctx = LocalContext.current
    val store = remember(ctx) { RemoteSoulStore.get(ctx) }
    val remote by store.prefs.remoteMode.collectAsStateWithLifecycle()
    val st by store.state.collectAsStateWithLifecycle()
    val openConnect = LocalOpenRemoteConnect.current
    // 进来读一次连接状态（不联网）：圆点和「要不要连」都按它判断
    LaunchedEffect(store) { store.refreshStatus() }
    val p = Soul.palette
    val status = st.status
    val state = status?.state
    val name = st.desktopName ?: status?.agentName
    val dot = when (state) {
        RemoteState.CONNECTED -> p.ok
        RemoteState.CONNECTING, RemoteState.RECONNECTING -> p.warn
        RemoteState.PAUSED, RemoteState.DISCONNECTED, null -> if (status?.errorCode != null) p.err else p.textMuted
    }
    val shape = p.chipShape()
    Row(
        modifier
            .clip(shape)
            .background(p.surface2, shape)
            .border(p.borderWidth.dp, p.hairline, shape)
            .selectableGroup()
            .testTag("soul_mode_switch"),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        ModeSegment(
            selected = !remote,
            tag = "soul_mode_local",
            onClick = { if (remote) store.prefs.setRemoteMode(false) },
        ) {
            Text("本机灵魂", style = segmentStyle(!remote), maxLines = 1)
        }
        ModeSegment(
            selected = remote,
            tag = "soul_mode_remote",
            // 电脑名长时只压这一段，自己省略
            modifier = Modifier.weight(1f, fill = false),
            onClick = {
                store.prefs.setRemoteMode(true)
                val ep = store.prefs.endpoint
                when {
                    ep == null -> openConnect?.invoke()
                    // 连着、在连、在重连的不动；暂停的回到前台引擎自己会重连
                    state == null || state == RemoteState.DISCONNECTED -> store.connect(ep)
                }
            },
        ) {
            Dot(dot, size = 7.dp)
            Text(
                name?.let { "远程灵魂（$it）" } ?: "远程灵魂",
                style = segmentStyle(remote),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun segmentStyle(selected: Boolean) = Soul.type.caption.copy(
    color = if (selected) Soul.palette.textPrimary else Soul.palette.textSecondary,
    fontWeight = if (selected) FontWeight.Bold else FontWeight.Normal,
)

/** 分段按钮的一段：选中时强调色淡底。高度同 SoulChip（36dp）。 */
@Composable
private fun ModeSegment(
    selected: Boolean,
    tag: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable RowScope.() -> Unit,
) {
    val p = Soul.palette
    val shape = p.chipShape()
    Row(
        modifier
            .heightIn(min = 36.dp)
            .clip(shape)
            .background(if (selected) mix(p.surface2, p.accentPrimary, if (p.isLight) 0.16f else 0.22f) else Color.Transparent, shape)
            .selectable(selected = selected, role = Role.Tab, onClick = onClick)
            .testTag(tag)
            .padding(horizontal = 12.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        content = content,
    )
}
