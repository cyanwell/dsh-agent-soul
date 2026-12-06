package dev.agentsoul.mobile.ui.chat

import android.Manifest
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.core.AskAnswer
import dev.agentsoul.mobile.core.FrameView
import dev.agentsoul.mobile.core.InterruptAction
import dev.agentsoul.mobile.core.InterruptKind
import dev.agentsoul.mobile.core.ToolEvent
import dev.agentsoul.mobile.core.ToolPhase
import dev.agentsoul.mobile.core.TurnState
import dev.agentsoul.mobile.engine.TurnUiState

@Composable
fun ChatScreen(modifier: Modifier = Modifier, vm: ChatViewModel = viewModel()) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val turn by vm.turn.collectAsStateWithLifecycle()
    var input by rememberSaveable { mutableStateOf("") }
    var askedNotif by rememberSaveable { mutableStateOf(false) }
    val notifLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { }
    val running = turn?.let { it.finished == null } == true

    Column(modifier.fillMaxSize().imePadding()) {
        // 会话条
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 8.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            OutlinedButton(onClick = { vm.newSession() }, modifier = Modifier.testTag("chat_new_session")) { Text("新会话") }
            ui.sessions.forEach { s ->
                FilterChip(
                    selected = s.sessionId == ui.current,
                    onClick = { vm.select(s.sessionId) },
                    label = { Text(s.title ?: s.sessionId.takeLast(6)) },
                )
            }
        }
        ui.readiness?.let { r ->
            if (!r.ready) {
                Text(
                    "还不能对话：${r.reason ?: "模型没配好"}。到「探针」页填 Key，或选本机 Ollama 之类免 key 的服务。",
                    color = MaterialTheme.colorScheme.error,
                    style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.padding(horizontal = 12.dp),
                )
            }
        }
        ui.pending?.let { p ->
            Card(Modifier.fillMaxWidth().padding(8.dp).testTag("resume_banner")) {
                Column(Modifier.padding(12.dp)) {
                    Text(
                        if (p.kind == InterruptKind.UNCONFIRMED) "上一次请求发出后结果不明（不会自动重发）" else "上一个回合被中断了（不会自动重发）",
                        style = MaterialTheme.typography.titleSmall,
                    )
                    Text(p.detail, style = MaterialTheme.typography.bodySmall)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = { vm.resolve(InterruptAction.RESUME) }, modifier = Modifier.testTag("resume_button")) { Text("续跑") }
                        OutlinedButton(onClick = { vm.resolve(InterruptAction.ABANDON) }, modifier = Modifier.testTag("abandon_button")) { Text("放弃") }
                    }
                }
            }
        }

        val listState = rememberLazyListState()
        val visible = ui.frames.filter { shown(it) }
        LaunchedEffect(visible.size, turn?.text?.length, turn?.tools?.size) {
            val n = visible.size + (if (turn != null) 1 else 0)
            if (n > 0) listState.animateScrollToItem(n - 1)
        }
        LazyColumn(Modifier.weight(1f).fillMaxWidth().testTag("chat_list"), state = listState) {
            items(visible, key = { it.seq.toLong() }) { f -> FrameRow(f) }
            turn?.let { t -> if (t.finished == null) item(key = "live") { LiveTurn(t) } }
        }

        ui.error?.let { e ->
            Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(e, color = MaterialTheme.colorScheme.error, modifier = Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
                TextButton(onClick = { vm.dismissError() }) { Text("知道了") }
            }
        }
        Row(Modifier.fillMaxWidth().padding(8.dp), verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(
                value = input,
                onValueChange = { input = it },
                modifier = Modifier.weight(1f).testTag("chat_input"),
                placeholder = { Text(if (running) "插话纠偏……" else "说点什么") },
                maxLines = 5,
            )
            if (running) {
                TextButton(onClick = { vm.stop() }, modifier = Modifier.testTag("chat_stop")) { Text("停止") }
            }
            Button(
                onClick = {
                    if (!askedNotif && Build.VERSION.SDK_INT >= 33) {
                        // 第一次发起回合时申请通知权限；拒绝也不影响回合，只是通知栏看不到
                        askedNotif = true
                        notifLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                    }
                    vm.send(input)
                    input = ""
                },
                enabled = input.isNotBlank(),
                modifier = Modifier.testTag("chat_send"),
            ) { Text(if (running) "插话" else "发送") }
        }
    }

    turn?.pendingAsk?.let { ask ->
        var free by remember(ask.askId) { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { vm.answer(ask.askId, AskAnswer.Dismissed) },
            title = { Text("灵魂问你") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(ask.question)
                    ask.options.forEachIndexed { i, o ->
                        OutlinedButton(
                            onClick = { vm.answer(ask.askId, AskAnswer.Choice(i.toUInt())) },
                            modifier = Modifier.fillMaxWidth().testTag("ask_option_$i"),
                        ) { Text(o) }
                    }
                    if (ask.allowFreeText) {
                        OutlinedTextField(value = free, onValueChange = { free = it }, modifier = Modifier.testTag("ask_free_text"))
                    }
                }
            },
            confirmButton = {
                if (ask.allowFreeText) {
                    TextButton(onClick = { vm.answer(ask.askId, AskAnswer.Text(free)) }, enabled = free.isNotBlank()) { Text("回答") }
                }
            },
            dismissButton = { TextButton(onClick = { vm.answer(ask.askId, AskAnswer.Dismissed) }) { Text("不回答") } },
        )
    }

    turn?.pendingApproval?.let { req ->
        AlertDialog(
            onDismissRequest = { },
            title = { Text("需要你批准（${req.level.name}）") },
            text = {
                Column {
                    Text("工具：${req.tool}")
                    Text(req.argsPreview, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall)
                    Text("${req.expiresInSec} 秒内有效；批准一次只对这一次调用有效。", style = MaterialTheme.typography.bodySmall)
                }
            },
            confirmButton = { Button(onClick = { vm.approve(req.requestId, true) }, modifier = Modifier.testTag("approve_button")) { Text("批准") } },
            dismissButton = { OutlinedButton(onClick = { vm.approve(req.requestId, false) }, modifier = Modifier.testTag("deny_button")) { Text("拒绝") } },
        )
    }
}

private fun shown(f: FrameView): Boolean = when (f.kind) {
    "user", "assistant", "tool_call", "tool_result", "error" -> !(f.kind == "assistant" && f.text.isBlank())
    "event" -> f.subKind == "step-limit" || f.subKind == "loop-repeat-break"
    else -> false
}

@Composable
private fun Bubble(text: String, mine: Boolean, tint: Boolean = false) {
    Box(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 3.dp), contentAlignment = if (mine) Alignment.CenterEnd else Alignment.CenterStart) {
        Text(
            text,
            modifier = Modifier
                .widthIn(max = 320.dp)
                .background(
                    when {
                        tint -> MaterialTheme.colorScheme.errorContainer
                        mine -> MaterialTheme.colorScheme.primaryContainer
                        else -> MaterialTheme.colorScheme.surfaceVariant
                    },
                    RoundedCornerShape(12.dp),
                )
                .padding(10.dp),
        )
    }
}

@Composable
private fun FrameRow(f: FrameView) {
    when (f.kind) {
        "user" -> Bubble(if (f.steer) "（插话）${f.text}" else f.text, mine = true)
        "assistant" -> Bubble(f.text, mine = false)
        "tool_call" -> ToolLine("🔧 ${f.toolName ?: "?"}", f.text)
        "tool_result" -> ToolLine("↳ ${f.toolName ?: "?"}", f.text.take(300))
        "error" -> Bubble("出错了：${f.text}", mine = false, tint = true)
        else -> Text(f.text, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 12.dp))
    }
}

@Composable
private fun ToolLine(title: String, body: String) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 2.dp)) {
        Text(title, style = MaterialTheme.typography.labelMedium)
        if (body.isNotBlank()) Text(body, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace, maxLines = 4)
    }
}

@Composable
private fun ToolCard(e: ToolEvent) {
    val mark = when (e.phase) {
        ToolPhase.STARTED -> "…"
        ToolPhase.SUCCEEDED -> "✓"
        ToolPhase.FAILED -> "✗"
        ToolPhase.DENIED -> "⛔"
    }
    ToolLine("$mark ${e.name}（${e.level.name}）", e.resultPreview ?: e.argsPreview)
}

@Composable
private fun LiveTurn(t: TurnUiState) {
    Column(Modifier.fillMaxWidth().testTag("live_turn")) {
        t.tools.forEach { ToolCard(it) }
        if (t.text.isNotEmpty()) Bubble(t.text, mine = false)
        val label = when (val s = t.state) {
            is TurnState.Requesting -> "第 ${s.step} 步：请求中"
            is TurnState.Streaming -> "第 ${s.step} 步：输出中"
            is TurnState.RunningTool -> "第 ${s.step} 步：执行 ${s.tool}"
            is TurnState.WaitingUser -> "等你回答"
            is TurnState.WaitingApproval -> "等你批准"
            TurnState.Finishing -> "收尾"
            TurnState.Queued, null -> "排队"
        }
        Text(label, style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(horizontal = 12.dp))
    }
}
