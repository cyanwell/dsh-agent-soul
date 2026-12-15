package dev.agentsoul.mobile.ui.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.core.CheckpointDiff
import dev.agentsoul.mobile.core.CheckpointInfo
import dev.agentsoul.mobile.core.RewindPreview
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.Toasts
import dev.agentsoul.mobile.ui.components.leftBar
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.mix
import kotlinx.coroutines.launch

/*
 * 换气时间轴 · 检查点时间旅行（U-24，UI-CONTRACT §1.19 A，照电脑端 v4.2.1 right_inspector.rs 的「换气时间轴」）。
 * 从肺活量条展开后的「时间轴」进来，底部弹层：
 * - 顶上：刷新、打书签（可以写一句说明，最多 180 字）；
 * - 列表：按时间升序，每条一个种类徽章（书签 / 保护点 / 换气 / 会话开头）、标题、时间、帧数和 token；当前所在的那一条高亮；
 * - 每条两个动作：「和现在比」（checkpointDiff(id, "current")）、「回溯到这里」（两步：先预览拿令牌，确认后执行）；
 * - 回溯成功后关掉弹层，对话页底部出「撤销」条（ChatUi.rewound）。令牌作废（中间又说了话、过期）时当场重新预览、再问一次。
 * 全忆永不删：回溯只移动活跃视图，原话不删；文案里讲清楚。
 * 测试标签：timeline_sheet、timeline_refresh、timeline_close、timeline_bookmark、timeline_label、timeline_row_<id>、timeline_current、
 * timeline_diff_<id>、timeline_rewind_<id>、timeline_diff、rewind_confirm、rewind_confirm_ok。
 */

/** 列表上一次最多显示多少条（长会话换气多次也不至于太长；超过的折叠成「更早的 N 个」）。 */
private const val TIMELINE_VISIBLE = 30

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CheckpointTimelineSheet(
    sessionId: String,
    vm: ChatViewModel,
    /** 有回合在跑或正在换气：打书签和回溯置灰（内核也会报 Busy）。 */
    busy: Boolean,
    onDismiss: () -> Unit,
) {
    val p = Soul.palette
    val scope = rememberCoroutineScope()
    var list by remember { mutableStateOf<List<CheckpointInfo>?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var label by remember { mutableStateOf("") }
    var working by remember { mutableStateOf(false) }
    var diff by remember { mutableStateOf<Pair<CheckpointInfo, CheckpointDiff>?>(null) }
    var confirm by remember { mutableStateOf<Pair<CheckpointInfo, RewindPreview>?>(null) }
    var confirmNote by remember { mutableStateOf<String?>(null) }
    var showAll by remember { mutableStateOf(false) }

    fun reload() {
        scope.launch {
            val r = vm.checkpoints(sessionId)
            list = r.value ?: list
            error = r.error
        }
    }

    fun preview(cp: CheckpointInfo, note: String?) {
        scope.launch {
            working = true
            val r = vm.rewindPreview(sessionId, cp.checkpointId)
            working = false
            val pv = r.value
            if (pv == null) {
                error = r.error
                return@launch
            }
            confirmNote = note
            confirm = cp to pv
        }
    }

    LaunchedEffect(sessionId) { reload() }

    ModalBottomSheet(onDismissRequest = onDismiss, containerColor = p.surface1) {
        Column(
            Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(start = 16.dp, end = 16.dp, bottom = 24.dp)
                .testTag("timeline_sheet"),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("换气时间轴 · 检查点", style = Soul.type.title, modifier = Modifier.weight(1f))
                TextButton(onClick = { reload() }, modifier = Modifier.testTag("timeline_refresh")) { Text("刷新") }
                TextButton(onClick = onDismiss, modifier = Modifier.testTag("timeline_close")) { Text("关闭") }
            }
            Text(
                "书签和回溯都只追加记录，原话一帧不删：回溯只是让之后的对话从那里接着往下，跳过的部分照样能检索、导出，也能再回溯回去。",
                style = Soul.type.caption,
            )
            // 打书签
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = label,
                    onValueChange = { label = it.take(180) },
                    placeholder = { Text("书签说明（可不填）") },
                    singleLine = true,
                    modifier = Modifier.weight(1f).testTag("timeline_label"),
                )
                Button(
                    onClick = {
                        scope.launch {
                            working = true
                            val r = vm.createCheckpoint(sessionId, label)
                            working = false
                            if (r.value != null) {
                                label = ""
                                Toasts.show("已打书签「${TimelineText.title(r.value.kind, r.value.label)}」")
                                reload()
                            } else {
                                error = r.error
                            }
                        }
                    },
                    enabled = !busy && !working,
                    modifier = Modifier.testTag("timeline_bookmark"),
                ) { Text("打书签") }
            }
            if (busy) Text("有回合在跑或正在换气：等它结束再打书签、回溯。", style = Soul.type.caption.copy(color = p.warn))
            error?.let { Text(it, style = Soul.type.caption.copy(color = p.err), modifier = Modifier.testTag("timeline_error")) }

            val all = list
            when {
                all == null -> Text("读取中…", style = Soul.type.caption)
                all.isEmpty() -> Text("还没有检查点。", style = Soul.type.caption)
                else -> {
                    // 新的在下面（升序），太长时只列最近 30 条
                    val hidden = if (showAll) 0 else (all.size - TIMELINE_VISIBLE).coerceAtLeast(0)
                    if (hidden > 0) {
                        TextButton(onClick = { showAll = true }, modifier = Modifier.testTag("timeline_more")) { Text("更早的 $hidden 个检查点") }
                    }
                    all.drop(hidden).forEach { cp ->
                        TimelineRow(
                            cp = cp,
                            enabled = !busy && !working,
                            onDiff = {
                                scope.launch {
                                    val r = vm.checkpointDiff(sessionId, cp.checkpointId, "current")
                                    if (r.value != null) diff = cp to r.value else error = r.error
                                }
                            },
                            onRewind = { preview(cp, null) },
                        )
                        if (diff?.first?.checkpointId == cp.checkpointId) {
                            diff?.second?.let { DiffCard(it) { diff = null } }
                        }
                    }
                }
            }
        }
    }

    confirm?.let { (cp, pv) ->
        val title = TimelineText.title(cp.kind, cp.label)
        AlertDialog(
            onDismissRequest = { confirm = null },
            title = { Text("回溯到这个检查点？") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    confirmNote?.let { Text(it, style = Soul.type.caption.copy(color = p.warn)) }
                    Text(TimelineText.rewindConfirm(title, pv.hiddenFrames.toLong(), pv.hiddenTokens.toLong()), style = Soul.type.body)
                }
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        confirm = null
                        scope.launch {
                            working = true
                            val r = vm.rewind(sessionId, pv, title)
                            working = false
                            when {
                                r.value != null -> {
                                    Toasts.show("已回溯到「$title」，跳过 ${pv.hiddenFrames} 帧")
                                    onDismiss()
                                }
                                // 令牌作废：当场重新预览，再问一次（不自动执行）
                                r.stale -> preview(cp, r.error)
                                else -> error = r.error
                            }
                        }
                    },
                    modifier = Modifier.testTag("rewind_confirm_ok"),
                ) { Text("回溯", color = p.warn) }
            },
            dismissButton = { TextButton(onClick = { confirm = null }) { Text("算了") } },
            modifier = Modifier.testTag("rewind_confirm"),
        )
    }
}

@Composable
private fun TimelineRow(cp: CheckpointInfo, enabled: Boolean, onDiff: () -> Unit, onRewind: () -> Unit) {
    val p = Soul.palette
    val tint = when (cp.kind) {
        "bookmark" -> p.accentPrimary
        "safety" -> p.warn
        "compaction" -> p.accentHighlight
        else -> p.textMuted
    }
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(if (p.chamfer != null) 2.dp else 10.dp))
            .background(if (cp.current) mix(p.surface2, p.accentPrimary, 0.14f) else p.surface2)
            .leftBar(if (cp.current) p.accentPrimary else tint.copy(alpha = 0.5f), 3.dp)
            .padding(start = 12.dp, end = 8.dp, top = 8.dp, bottom = 4.dp)
            .testTag("timeline_row_${cp.checkpointId}"),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            SemanticBadge(TimelineText.kindLabel(cp.kind), tint)
            Text(
                TimelineText.title(cp.kind, cp.label),
                style = Soul.type.body.copy(fontWeight = if (cp.current) FontWeight.Bold else FontWeight.Normal),
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            if (cp.current) SemanticBadge("当前", p.ok, modifier = Modifier.testTag("timeline_current"))
        }
        val reason = TimelineText.reasonLabel(cp.reason)
        Text(
            listOf(cp.createdAt.replace('T', ' ').take(16), reason, TimelineText.statLine(cp.frameCount.toLong(), cp.estimatedTokens.toLong()))
                .filter { it.isNotBlank() }.joinToString(" · "),
            style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace),
        )
        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            TextButton(onClick = onDiff, modifier = Modifier.testTag("timeline_diff_${cp.checkpointId}")) { Text("和现在比") }
            // 「当前」只是活跃分支上最近的检查点，它之后可能还有新说的话，所以照样能回溯（预览里会说跳过几帧）
            TextButton(onClick = onRewind, enabled = enabled, modifier = Modifier.testTag("timeline_rewind_${cp.checkpointId}")) {
                Text("回溯到这里", color = if (enabled) p.warn else p.textMuted)
            }
        }
    }
}

/** 对比结果：帧数、token 的增减，多了 / 少了哪些帧类型，新增内容的预览（最多 20 条，内核已脱敏）。 */
@Composable
private fun DiffCard(d: CheckpointDiff, onClose: () -> Unit) {
    val p = Soul.palette
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(if (p.chamfer != null) 2.dp else 10.dp))
            .background(mix(p.surface1, p.accentSecondary, 0.06f))
            .padding(10.dp)
            .testTag("timeline_diff"),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("这个检查点 → 现在", style = Soul.type.caption.copy(color = p.textPrimary, fontWeight = FontWeight.Bold), modifier = Modifier.weight(1f))
            TextButton(onClick = onClose) { Text("收起") }
        }
        Text(
            "帧 ${d.from.frameCount} → ${d.to.frameCount}（${TimelineText.signed(d.deltaFrames)}）· " +
                "token ${TimelineText.compactNum(d.from.estimatedTokens.toLong())} → ${TimelineText.compactNum(d.to.estimatedTokens.toLong())}（${TimelineText.signed(d.deltaTokens)}）",
            style = Soul.type.caption.copy(fontFamily = FontFamily.Monospace),
        )
        Text("多出来的：${TimelineText.kindsLine(d.addedKinds.mapValues { it.value.toLong() })}", style = Soul.type.caption)
        if (d.removedKinds.values.any { it > 0u }) {
            Text("不在了的：${TimelineText.kindsLine(d.removedKinds.mapValues { it.value.toLong() })}", style = Soul.type.caption)
        }
        d.addedPreviews.forEach { pv ->
            Text(
                "#${pv.seq} ${TimelineText.frameKindLabel(pv.kind)}：${pv.preview}",
                style = Soul.type.micro,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** 对话里的回溯分隔线：「回溯到 <label>（跳过 N 帧）」（kind = "rewind" 的控制帧）。 */
@Composable
fun RewindDivider(label: String, hiddenFrames: Long) {
    val p = Soul.palette
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp).testTag("rewind_divider"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Box(Modifier.weight(1f).height(1.dp).background(p.warn.copy(alpha = 0.5f)))
        Text(TimelineText.rewindDivider(label, hiddenFrames), style = Soul.type.micro.copy(color = p.warn))
        Box(Modifier.weight(1f).height(1.dp).background(p.warn.copy(alpha = 0.5f)))
    }
}

/** 对话页底部：刚回溯过，给「撤销」。 */
@Composable
fun RewoundStrip(done: RewindDone, onUndo: () -> Unit, onDismiss: () -> Unit) {
    val p = Soul.palette
    Row(
        Modifier
            .fillMaxWidth()
            .background(mix(p.surface2, p.warn, 0.10f))
            .padding(horizontal = 12.dp, vertical = 4.dp)
            .testTag("rewound_strip"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(
            "已回溯到「${done.title}」，跳过 ${done.hiddenFrames} 帧（原话还在）",
            style = Soul.type.caption,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        OutlinedButton(onClick = onUndo, modifier = Modifier.testTag("rewind_undo")) { Text("撤销") }
        TextButton(onClick = onDismiss) { Text("知道了") }
    }
}
