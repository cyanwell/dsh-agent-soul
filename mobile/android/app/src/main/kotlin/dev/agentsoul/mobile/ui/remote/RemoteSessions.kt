package dev.agentsoul.mobile.ui.remote

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.agentsoul.mobile.core.RemoteSessionInfo
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.components.leftBar
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import dev.agentsoul.mobile.ui.theme.mix
import kotlinx.coroutines.launch
import java.time.OffsetDateTime
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter

/** REMOTE_CWD_REQUIRED 的人话开头：store.newSession 失败只给人话，靠它认出「要填目录」。 */
private val CWD_REQUIRED_TEXT = remoteCodeText("REMOTE_CWD_REQUIRED", null)

/**
 * 会话抽屉里选中（或刚新建）一个会话后由 AppRoot 调：一般就是 [RemoteSoulStore.open]（载入，成为「当前会话」）。
 * 两种情况不再载入，只把它记成当前会话：
 * - 刚新建的：newSession 已经把它设成当前会话、标了已载入，再 load 一次是白跑，对方不支持 load 时还会报错；
 * - 对方既不能载入也不能接回（§1.18 B）：本次连接里开过、内存里已有的会话，直接看内存里的。
 */
fun RemoteSoulStore.openFromSheet(sessionId: String) {
    val s = state.value
    val inMemory = s.timeline(sessionId).loaded
    val cannotLoad = s.info?.let { !it.loadSession && !it.resume } == true
    if (inMemory && (prefs.lastSessionId == sessionId || cannotLoad)) prefs.lastSessionId = sessionId else open(sessionId)
}

/**
 * 电脑上的会话（UI-CONTRACT §1.18 B、H）：底部抽屉。和手机本机的会话分开列，每项标「来自 <电脑名>」。
 * - 打开时取第一页，「加载更多」按 nextCursor 往下取；对方不支持 session/list 时给说明，仍然可以新建；
 * - 新建先不填 cwd；对方没给默认目录（REMOTE_CWD_REQUIRED）时请用户填，或者从列表里某个会话的 cwd 选；
 * - 点某个会话（或新建成功）调 [onOpen]，载入由 AppRoot 做（见 [openFromSheet]）。
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RemoteSessionsSheet(onOpen: (String) -> Unit, onDismiss: () -> Unit) {
    val ctx = LocalContext.current
    val store = remember(ctx) { RemoteSoulStore.get(ctx) }
    val st by store.state.collectAsStateWithLifecycle()
    val err by store.error.collectAsStateWithLifecycle()
    val busy by store.busy.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val p = Soul.palette
    val info = st.info
    val connected = st.connected
    // 握手时就知道对方支不支持 session/list；还没握手过（info 为空）时先试着取
    val canList = info?.listSessions != false
    // 对方既不能载入历史也不能接回：只能看本次连接里开的会话
    val cannotLoad = info != null && !info.loadSession && !info.resume
    val from = st.desktopName ?: "电脑"
    // 当前会话：App 自己记的（open / newSession 立刻写）优先；status 里的只在 onConnection 时更新，可能是旧的
    val current = store.prefs.lastSessionId ?: st.status?.currentSessionId
    // 点了「新建会话」、还没有结果
    var creating by remember { mutableStateOf(false) }
    var askCwd by remember { mutableStateOf(false) }

    // 打开抽屉、连上以后取第一页（每次打开都重取，列表跟着电脑走）
    LaunchedEffect(connected, canList) { if (connected && canList) store.loadSessions() }

    // 新建失败：对方没给默认工作目录（REMOTE_CWD_REQUIRED）就请用户填，别的错照常显示
    LaunchedEffect(err) {
        val e = err ?: return@LaunchedEffect
        if (!creating) return@LaunchedEffect
        creating = false
        if (e.startsWith(CWD_REQUIRED_TEXT)) {
            store.dismissError()
            askCwd = true
        }
    }

    val create: (String?) -> Unit = { cwd ->
        store.dismissError()
        creating = true
        // 回调在 IO 线程上，回到主线程再通知
        store.newSession(cwd) { id ->
            scope.launch {
                creating = false
                onOpen(id)
            }
        }
    }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheet, containerColor = p.surface1) {
        LazyColumn(
            Modifier.fillMaxWidth().padding(horizontal = SoulSpacing.l).testTag("remote_sessions"),
            verticalArrangement = Arrangement.spacedBy(SoulSpacing.s),
            contentPadding = PaddingValues(bottom = SoulSpacing.xl),
        ) {
            item(key = "head") {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
                    Column(Modifier.weight(1f)) {
                        Text("电脑上的会话", style = Soul.type.title)
                        Text("和手机本机的会话分开列", style = Soul.type.caption)
                    }
                    Button(
                        onClick = { create(null) },
                        enabled = connected && !creating,
                        modifier = Modifier.testTag("remote_new_session"),
                    ) { Text(if (creating) "新建中…" else "+ 新建会话") }
                }
            }
            if (!connected) {
                item(key = "offline") {
                    Text(
                        "还没连上电脑：连上以后才能列出、新建会话。",
                        style = Soul.type.caption.copy(color = p.warn),
                        modifier = Modifier.testTag("remote_sessions_offline"),
                    )
                }
            }
            if (!canList) {
                item(key = "unsupported") {
                    Text(
                        "「$from」上的 agent 不支持列出会话（session/list）：看不到电脑上已有的会话，这里只有这次连接里新开的；仍然可以新建。",
                        style = Soul.type.caption.copy(color = p.warn),
                        modifier = Modifier.testTag("remote_sessions_unsupported"),
                    )
                }
            }
            if (cannotLoad) {
                item(key = "no-load") {
                    Text("「$from」上的 agent 不能载入历史、也不能接回会话：只能看这次连接里开的会话。", style = Soul.type.caption.copy(color = p.warn))
                }
            }
            err?.let { e ->
                item(key = "error") {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(e, style = Soul.type.caption.copy(color = p.err), modifier = Modifier.weight(1f).testTag("remote_sessions_error"))
                        TextButton(onClick = { store.dismissError() }) { Text("知道了") }
                    }
                }
            }
            // 按 sessionId 去重：对方一页里给了重复的 id 时，LazyColumn 的 key 重复会直接崩
            itemsIndexed(st.sessions.distinctBy { it.sessionId }, key = { _, s -> s.sessionId }) { i, s ->
                RemoteSessionRow(
                    index = i,
                    s = s,
                    from = from,
                    selected = s.sessionId == current,
                    // 不能载入的对方：只有本次连接里开过（内存里有）的才点得开
                    enabled = !cannotLoad || st.timeline(s.sessionId).loaded,
                    onClick = { onOpen(s.sessionId) },
                )
            }
            val emptyText = when {
                st.sessions.isNotEmpty() || !connected || !canList -> null
                st.sessionsLoaded -> "电脑上还没有会话，点「新建会话」开一个。"
                busy -> "读取中……"
                else -> null
            }
            emptyText?.let { t ->
                item(key = "empty") { Text(t, style = Soul.type.caption, modifier = Modifier.testTag("remote_sessions_empty")) }
            }
            if (st.nextCursor != null) {
                item(key = "more") {
                    TextButton(
                        onClick = { store.loadSessions(more = true) },
                        enabled = connected && !busy,
                        modifier = Modifier.testTag("remote_sessions_more"),
                    ) { Text("加载更多") }
                }
            }
        }
    }

    if (askCwd) {
        // 可选的目录：列表里各会话的 cwd（§1.18 B：界面可以拿 remoteSessions 里某个会话的 cwd 来填）
        val picks = st.sessions.map { it.cwd }.filter { it.isNotBlank() }.distinct().take(6)
        var cwd by remember { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { askCwd = false },
            title = { Text("新会话开在电脑上哪个目录") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(SoulSpacing.s), modifier = Modifier.testTag("remote_cwd_dialog")) {
                    Text("「$from」没给默认工作目录。填一个电脑上的目录，或者从已有会话用过的目录里选一个。", style = Soul.type.caption)
                    OutlinedTextField(
                        value = cwd,
                        onValueChange = { cwd = it },
                        label = { Text("工作目录（电脑上的完整路径）") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth().testTag("remote_cwd_input"),
                    )
                    if (picks.isNotEmpty()) {
                        Text("已有会话用过的目录", style = Soul.type.micro)
                        picks.forEachIndexed { i, c ->
                            SoulChip(c, selected = c == cwd, onClick = { cwd = c }, modifier = Modifier.fillMaxWidth().testTag("remote_cwd_pick_$i"))
                        }
                    }
                }
            },
            confirmButton = {
                Button(
                    onClick = {
                        askCwd = false
                        create(cwd.trim())
                    },
                    enabled = cwd.isNotBlank(),
                    modifier = Modifier.testTag("remote_cwd_confirm"),
                ) { Text("新建") }
            },
            dismissButton = { TextButton(onClick = { askCwd = false }) { Text("算了") } },
        )
    }
}

/** 一行远程会话：标题、cwd、更新时间，标「来自 <电脑名>」；当前会话高亮。 */
@Composable
private fun RemoteSessionRow(index: Int, s: RemoteSessionInfo, from: String, selected: Boolean, enabled: Boolean, onClick: () -> Unit) {
    val p = Soul.palette
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 56.dp)
            .clip(RoundedCornerShape(if (p.chamfer != null) 2.dp else 10.dp))
            .background(if (selected) mix(p.surface2, p.accentPrimary, 0.14f) else p.surface2)
            .clickable(enabled = enabled, onClick = onClick)
            .testTag("remote_session_$index")
            .leftBar(if (selected) p.accentPrimary else null, 3.dp)
            .padding(horizontal = 12.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m),
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                s.title?.takeIf { it.isNotBlank() } ?: "未命名会话 · ${s.sessionId.takeLast(8)}",
                style = Soul.type.body.copy(
                    color = if (enabled) p.textPrimary else p.textMuted,
                    fontWeight = if (selected) FontWeight.Bold else FontWeight.Normal,
                ),
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            if (s.cwd.isNotBlank()) {
                Text(s.cwd, style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
                SemanticBadge("来自 $from", p.accentWarm)
                s.updatedAt?.let { Text(updatedText(it), style = Soul.type.micro, maxLines = 1) }
                if (!enabled) Text("打不开", style = Soul.type.micro.copy(color = p.warn))
            }
        }
        if (selected) SemanticBadge("当前", p.accentPrimary)
    }
}

/** updatedAt 是电脑端给的 ISO 8601 原文：换成本地时间；解析不了就原样显示。 */
private fun updatedText(raw: String): String = runCatching {
    val t = OffsetDateTime.parse(raw).atZoneSameInstant(ZoneId.systemDefault())
    val pattern = if (t.year == ZonedDateTime.now().year) "M月d日 HH:mm" else "yyyy年M月d日 HH:mm"
    "更新于 " + t.format(DateTimeFormatter.ofPattern(pattern))
}.getOrElse { "更新于 $raw" }
