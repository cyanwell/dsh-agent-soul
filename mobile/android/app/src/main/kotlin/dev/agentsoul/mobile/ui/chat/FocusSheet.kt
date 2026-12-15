package dev.agentsoul.mobile.ui.chat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.core.FocusPinInput
import dev.agentsoul.mobile.core.FocusPinKind
import dev.agentsoul.mobile.core.FocusStateView
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.theme.Soul
import kotlinx.coroutines.launch

/*
 * 聚焦（K-04 FocusState 置顶，FFI 20 §1.20 A）：肺活量条展开后点「聚焦 · 目标和约束」，底部弹层。
 * 内核在包尾最前面放一段「聚焦态」（目标、硬约束、活跃文件、当前步、便签），这里能看、能置顶：
 * - 目标：显示当前目标和来源（自动 / 手动），「置顶当前目标」「改写目标」（160 字），已置顶的可以取消；
 * - 约束：每条一个置顶开关，「新增约束」（140 字，手写约束直接置顶）；
 * - 文件：每个活跃文件一个置顶开关（手机没有文件浏览器，不提供手动输入路径）；
 * - 便签：加一条（200 字，最多 8 条），可以删；
 * - 底部：下一步这一段约多少 token、有没有没置顶的项被挤掉；从下一步起生效，正在跑的回合不受影响。
 * 测试标签：focus_sheet、focus_goal、focus_goal_pin、focus_goal_edit、focus_goal_save、focus_constraint_<i>、
 * focus_constraint_new、focus_constraint_add、focus_file_<i>、focus_note_<i>、focus_note_new、focus_note_add、focus_note_del_<i>、focus_error。
 */

/** 便签最多几条（内核 FOCUS_PIN_LIMIT）。 */
private const val NOTE_MAX = 8

/** 置顶失败的说法（§1.20 A 的错误码）。 */
internal fun focusError(e: SoulException): String = when {
    e is SoulException.Invalid && e.code == "FOCUS_PIN_LIMIT" -> "便签最多 $NOTE_MAX 条：先删掉一条"
    e is SoulException.Invalid && e.code == "FOCUS_PIN_BUDGET" -> "置顶的内容合计超过 600 token 了：先取消一些置顶，或者写短一点"
    e is SoulException.Invalid && e.field == "path" -> "这个文件路径不能置顶"
    e is SoulException.Invalid && e.field == "text" -> "还没有目标：先写一个目标再置顶"
    e is SoulException.ReadOnly -> "现在是只读状态：能看，不能置顶"
    e is SoulException.NotFound -> "这个会话已经不在了"
    else -> dev.agentsoul.mobile.ui.describe(e)
}

/** 来源的说法。 */
internal fun focusSourceLabel(s: String): String = when (s) {
    "auto" -> "自动"
    "manual" -> "手写"
    "hard_constraint" -> "硬约束"
    "high_surprise" -> "意外发现"
    else -> s
}

/** 当前步状态的说法。 */
internal fun focusStepLabel(s: String): String = when (s) {
    "pending" -> "还没开始"
    "running" -> "进行中"
    "done" -> "完成了"
    else -> s
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FocusSheet(sessionId: String, vm: ChatViewModel, onDismiss: () -> Unit) {
    val p = Soul.palette
    val scope = rememberCoroutineScope()
    var state by remember { mutableStateOf<FocusStateView?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var goalText by remember { mutableStateOf("") }
    var editingGoal by remember { mutableStateOf(false) }
    var newConstraint by remember { mutableStateOf("") }
    var newNote by remember { mutableStateOf("") }

    fun act(block: suspend () -> TtResult<FocusStateView>) {
        scope.launch {
            val r = block()
            if (r.value != null) {
                state = r.value
                error = null
            } else {
                error = r.error
            }
        }
    }

    LaunchedEffect(sessionId) { act { vm.focusState(sessionId) } }

    ModalBottomSheet(onDismissRequest = onDismiss, containerColor = p.surface1) {
        Column(
            Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(start = 16.dp, end = 16.dp, bottom = 24.dp)
                .testTag("focus_sheet"),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("聚焦 · 目标和约束", style = Soul.type.title, modifier = Modifier.weight(1f))
                TextButton(onClick = onDismiss) { Text("关闭") }
            }
            Text("这一段放在每一步上下文的最前面，帮它记住在做什么、有什么不能碰。置顶的不会被挤掉。", style = Soul.type.caption)
            error?.let { Text(it, style = Soul.type.caption.copy(color = p.err), modifier = Modifier.testTag("focus_error")) }
            val s = state
            if (s == null) {
                Text("读取中…", style = Soul.type.caption)
                return@Column
            }

            // —— 目标 ——
            Text("目标", style = Soul.type.subtitle)
            val g = s.goal
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp), modifier = Modifier.testTag("focus_goal")) {
                Text(g?.text ?: "还没有目标", style = Soul.type.body, modifier = Modifier.weight(1f))
                g?.let { SemanticBadge(focusSourceLabel(it.source), p.accentSecondary) }
                if (g?.pinned == true) SemanticBadge("已置顶", p.ok)
            }
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                if (g != null && !g.pinned) {
                    TextButton(onClick = { act { vm.focusPin(sessionId, FocusPinInput(FocusPinKind.GOAL)) } }, modifier = Modifier.testTag("focus_goal_pin")) { Text("置顶当前目标") }
                }
                if (g?.pinned == true) {
                    TextButton(onClick = { act { vm.focusUnpin(sessionId, g.pinId) } }) { Text("取消置顶") }
                }
                TextButton(onClick = {
                    editingGoal = !editingGoal
                    goalText = g?.text.orEmpty()
                }, modifier = Modifier.testTag("focus_goal_edit")) { Text(if (editingGoal) "不改了" else "改写目标") }
            }
            if (editingGoal) {
                OutlinedTextField(value = goalText, onValueChange = { goalText = it.take(160) }, label = { Text("目标（160 字以内）") }, modifier = Modifier.fillMaxWidth())
                TextButton(onClick = {
                    val t = goalText.trim()
                    editingGoal = false
                    act { vm.focusPin(sessionId, FocusPinInput(FocusPinKind.GOAL, text = t)) }
                }, enabled = goalText.isNotBlank(), modifier = Modifier.testTag("focus_goal_save")) { Text("改写并置顶") }
            }
            s.currentStep?.let { st ->
                Text("当前步：${st.title} · ${focusStepLabel(st.status)}（${st.completed}/${st.total}）", style = Soul.type.caption)
            }

            // —— 约束 ——
            Text("约束", style = Soul.type.subtitle)
            if (s.constraints.isEmpty()) Text("还没有约束。", style = Soul.type.caption)
            s.constraints.forEachIndexed { i, c ->
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Column(Modifier.weight(1f)) {
                        Text(c.text, style = Soul.type.body, maxLines = 3, overflow = TextOverflow.Ellipsis)
                        Text(focusSourceLabel(c.source) + (c.reference?.let { " · 出处 $it" } ?: ""), style = Soul.type.micro)
                    }
                    Switch(
                        checked = c.pinned,
                        onCheckedChange = { on -> act { if (on) vm.focusPin(sessionId, FocusPinInput(FocusPinKind.CONSTRAINT, id = c.pinId)) else vm.focusUnpin(sessionId, c.pinId) } },
                        modifier = Modifier.testTag("focus_constraint_$i"),
                    )
                }
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                OutlinedTextField(value = newConstraint, onValueChange = { newConstraint = it.take(140) }, placeholder = { Text("新增一条约束") }, singleLine = true, modifier = Modifier.weight(1f).testTag("focus_constraint_new"))
                TextButton(onClick = {
                    val t = newConstraint.trim()
                    newConstraint = ""
                    act { vm.focusPin(sessionId, FocusPinInput(FocusPinKind.CONSTRAINT, text = t)) }
                }, enabled = newConstraint.isNotBlank(), modifier = Modifier.testTag("focus_constraint_add")) { Text("加上") }
            }

            // —— 文件 ——
            if (s.activeFiles.isNotEmpty()) {
                Text("活跃文件", style = Soul.type.subtitle)
                s.activeFiles.forEachIndexed { i, f ->
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(f.path, style = Soul.type.body, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                        SemanticBadge(if (f.op == "write") "改过" else "读过", if (f.op == "write") p.warn else p.textMuted)
                        Switch(
                            checked = f.pinned,
                            onCheckedChange = { on -> act { if (on) vm.focusPin(sessionId, FocusPinInput(FocusPinKind.FILE, path = f.path)) else vm.focusUnpin(sessionId, f.pinId) } },
                            modifier = Modifier.testTag("focus_file_$i"),
                        )
                    }
                }
            }

            // —— 便签 ——
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("便签", style = Soul.type.subtitle, modifier = Modifier.weight(1f))
                Text("已用 ${s.notes.size} / $NOTE_MAX", style = Soul.type.caption)
            }
            s.notes.forEachIndexed { i, n ->
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.testTag("focus_note_$i")) {
                    Text(n.text, style = Soul.type.body, modifier = Modifier.weight(1f))
                    TextButton(onClick = { act { vm.focusUnpin(sessionId, n.pinId) } }, modifier = Modifier.testTag("focus_note_del_$i")) { Text("删除", color = p.err) }
                }
            }
            if (s.notes.size < NOTE_MAX) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    OutlinedTextField(value = newNote, onValueChange = { newNote = it.take(200) }, placeholder = { Text("加一条便签（200 字以内）") }, modifier = Modifier.weight(1f).testTag("focus_note_new"))
                    TextButton(onClick = {
                        val t = newNote.trim()
                        newNote = ""
                        act { vm.focusPin(sessionId, FocusPinInput(FocusPinKind.NOTE, text = t)) }
                    }, enabled = newNote.isNotBlank(), modifier = Modifier.testTag("focus_note_add")) { Text("加上") }
                }
            }

            // —— 底部说明 ——
            Text(
                (if (s.renderTokens > 0u) "下一步这一段约 ${s.renderTokens} token。" else "下一步不放这一段（内容都是空的）。") +
                    (if (s.truncated) "有没置顶的项因为预算被挤掉了。" else ""),
                style = Soul.type.caption.copy(fontWeight = FontWeight.Medium),
            )
            Text("改动从下一步起生效，正在跑的回合不受影响。", style = Soul.type.micro)
        }
    }
}
