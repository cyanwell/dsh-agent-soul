package dev.agentsoul.mobile.ui.chat

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.core.FrameView
import dev.agentsoul.mobile.core.ToolEvent
import dev.agentsoul.mobile.core.ToolPhase
import dev.agentsoul.mobile.ui.components.Dot
import dev.agentsoul.mobile.ui.components.Hairline
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulIcons
import dev.agentsoul.mobile.ui.theme.MotionChannel
import dev.agentsoul.mobile.ui.components.leftBar
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulPalette
import dev.agentsoul.mobile.ui.components.ionPanel
import dev.agentsoul.mobile.ui.theme.SoulThemeId
import dev.agentsoul.mobile.ui.theme.SoulSpring
import dev.agentsoul.mobile.ui.theme.blockShape
import dev.agentsoul.mobile.ui.theme.mix
import dev.agentsoul.mobile.ui.theme.motionPulse
import dev.agentsoul.mobile.ui.theme.motionTween
import dev.agentsoul.mobile.ui.theme.soulSpec
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

// —— 分组（纯逻辑，测试见 androidTest/UiChatModelTest）——

enum class ToolStatus { Running, Ok, Err, Denied, Done }

/** 一次工具调用在界面上的样子。历史帧里拿不到成败时是 [ToolStatus.Done]。 */
data class ToolCallView(
    val name: String,
    val args: String,
    val result: String?,
    val status: ToolStatus,
    val durationMs: Long?,
    val level: String? = null,
    /** 历史帧里这次调用和结果所在的帧号（「展开全文」按帧号回读原文用）；进行中的回合没有。 */
    val callSeq: ULong? = null,
    val resultSeq: ULong? = null,
)

sealed interface ChatItem {
    val key: String

    data class Single(val frame: FrameView) : ChatItem {
        override val key get() = "f${frame.seq}"
    }

    /** 连续的工具帧合成一组（电脑端 tool_group.rs:44-98）。 */
    data class Tools(val firstSeq: ULong, val calls: List<ToolCallView>) : ChatItem {
        override val key get() = "t$firstSeq"
    }
}

/** 这一项里最大的帧号。检索跳转用：命中的那一帧本身不显示时，跳到它后面最近的一项。 */
fun ChatItem.lastSeq(): ULong = when (this) {
    is ChatItem.Single -> frame.seq
    is ChatItem.Tools -> calls.maxOfOrNull { maxOf(it.callSeq ?: 0uL, it.resultSeq ?: 0uL) }?.takeIf { it > 0uL } ?: firstSeq
}

/** 界面上要显示的帧（其余帧类型不显示）。 */
fun shownFrame(f: FrameView): Boolean = when (f.kind) {
    "user", "tool_call", "tool_result", "error" -> true
    "assistant" -> f.text.isNotBlank()
    // 换气（UI-CONTRACT §1.11）：压缩后写一个检查点 summary 帧和一行 event
    "summary" -> f.subKind == "native-checkpoint"
    "event" -> f.subKind == "step-limit" || f.subKind == "loop-repeat-break" || f.subKind == "huanqi-native-compact" || f.subKind == "huanqi-break"
    else -> false
}

/** 换气检查点卡：默认折叠，标题「检查点 · 上下文换气整理（N 字）」，展开看正文。 */
@Composable
fun CheckpointCard(f: FrameView) {
    val p = Soul.palette
    var open by rememberSaveable("cp${f.seq}") { mutableStateOf(false) }
    val rot by animateFloatAsState(if (open) 90f else 0f, soulSpec(SoulSpring.SnappyTab), label = "chev")
    Row(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 4.dp)
            .clip(RoundedCornerShape(if (p.chamfer != null) 2.dp else 10.dp))
            .background(mix(p.surface1, p.accentHighlight, if (p.isLight) 0.05f else 0.08f))
            .testTag("checkpoint_card").leftBar(p.accentHighlight, 3.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Row(
                Modifier.fillMaxWidth().clickable { open = !open }.padding(horizontal = 10.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Icon(SoulIcons.ChevronRight, contentDescription = null, tint = p.textMuted, modifier = Modifier.size(16.dp).rotate(rot))
                Text("检查点 · 上下文换气整理（${f.text.length} 字）", style = Soul.type.caption.copy(color = p.textPrimary), modifier = Modifier.weight(1f))
                Text(hm(f.t), style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace))
            }
            val motion = Soul.motion
            AnimatedVisibility(open, enter = expandVertically(motionTween(motion, 160)), exit = shrinkVertically(motionTween(motion, 160))) {
                Text(f.text, style = Soul.type.caption.copy(color = p.textSecondary), modifier = Modifier.padding(start = 12.dp, end = 12.dp, bottom = 10.dp))
            }
        }
    }
}

/**
 * 把帧序列分成「单条」和「工具组」：一串连续的 tool_call / tool_result 合成一组，结果按工具名配给最近一个还没结果的调用。
 * 历史帧的思考（FFI 17 `FrameView.reasoning`）：同一轮里各步的思考攒起来，挂到这一轮下一条显示出来的回复上，
 * 和进行中回合一样一轮一个思考块；中间只有思考、没有正文的步照旧不单独显示，工具组不会被拆开。
 */
fun groupFrames(frames: List<FrameView>): List<ChatItem> {
    val out = mutableListOf<ChatItem>()
    var calls: MutableList<ToolCallView>? = null
    var first: ULong = 0u
    var thinking = StringBuilder()
    fun close() {
        calls?.let { if (it.isNotEmpty()) out += ChatItem.Tools(first, it.toList()) }
        calls = null
    }
    for (f in frames) {
        // 用户开了新的一轮（插话不算）：上一轮没挂出去的思考丢掉
        if (f.kind == "user" && !f.steer) thinking = StringBuilder()
        if (f.kind == "assistant") {
            f.reasoning?.trim()?.takeIf { it.isNotEmpty() }?.let {
                if (thinking.isNotEmpty()) thinking.append("\n\n")
                thinking.append(it)
            }
        }
        if (!shownFrame(f)) continue
        val isTool = f.kind == "tool_call" || f.kind == "tool_result"
        if (!isTool) {
            close()
            if (f.kind == "assistant" && thinking.isNotEmpty()) {
                out += ChatItem.Single(f.copy(reasoning = thinking.toString()))
                thinking = StringBuilder()
            } else {
                out += ChatItem.Single(f)
            }
            continue
        }
        val list = calls ?: mutableListOf<ToolCallView>().also { calls = it; first = f.seq }
        val name = f.toolName ?: "?"
        if (f.kind == "tool_call") {
            list += ToolCallView(name, f.text, null, ToolStatus.Running, null, callSeq = f.seq)
        } else {
            val idx = list.indexOfLast { it.name == name && it.result == null }
            if (idx >= 0) list[idx] = list[idx].copy(result = f.text, status = ToolStatus.Done, resultSeq = f.seq)
            else list += ToolCallView(name, "", f.text, ToolStatus.Done, null, resultSeq = f.seq)
        }
    }
    close()
    // 历史里只有调用、没有结果的（回合被打断）：不算在跑
    return out.map { item ->
        if (item is ChatItem.Tools) item.copy(calls = item.calls.map { if (it.status == ToolStatus.Running) it.copy(status = ToolStatus.Done) else it }) else item
    }
}

/** 进行中回合的工具事件 → 界面上的调用。 */
fun liveCalls(events: List<ToolEvent>): List<ToolCallView> = events.map { e ->
    ToolCallView(
        name = e.name,
        args = e.argsPreview,
        result = e.resultPreview,
        status = when (e.phase) {
            ToolPhase.STARTED -> ToolStatus.Running
            ToolPhase.SUCCEEDED -> ToolStatus.Ok
            ToolPhase.FAILED -> ToolStatus.Err
            ToolPhase.DENIED -> ToolStatus.Denied
        },
        durationMs = e.durationMs?.toLong(),
        level = e.level.name,
    )
}

/** 组标题文字（电脑端 tool_group.rs:236-257）。 */
fun toolGroupSummary(calls: List<ToolCallView>): String {
    val running = calls.count { it.status == ToolStatus.Running }
    val errs = calls.count { it.status == ToolStatus.Err || it.status == ToolStatus.Denied }
    val total = calls.mapNotNull { it.durationMs }.takeIf { it.isNotEmpty() }?.sum()
    val dur = when {
        running > 0 -> "执行中"
        total == null -> "已完成"
        total >= 1000 -> String.format(Locale.ROOT, "%.1fs", total / 1000.0)
        else -> "${total}ms"
    }
    return when {
        running > 0 -> "正在执行工具 · ${calls.size} 次调用（进行中 $running）"
        errs > 0 -> "执行耗时 $dur · ${calls.size} 次工具调用（$errs 异常）"
        else -> "执行耗时 $dur · ${calls.size} 次工具调用"
    }
}

private val HM = ThreadLocal.withInitial { SimpleDateFormat("HH:mm", Locale.getDefault()) }
fun hm(ms: ULong): String = HM.get()!!.format(Date(ms.toLong()))

// —— 组件 ——

/** 用户气泡：靠右，最宽 84%，强调色淡底；插话用警示色并带「实时插话」徽章（电脑端 workspace/mod.rs:4629-4783）。 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun UserBubble(text: String, steer: Boolean, time: String?, onQuote: ((String) -> Unit)? = null, extra: @Composable () -> Unit = {}) {
    val p = Soul.palette
    val accent = if (steer) p.warn else if (p.isEditorial) p.accentWarm else p.accentPrimary
    BoxWithConstraints(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp), contentAlignment = Alignment.CenterEnd) {
        val maxW = maxOf(maxWidth * 0.84f, 220.dp)
        var menu by remember { mutableStateOf(false) }
        Column(
            Modifier
                .widthIn(max = maxW)
                .then(
                    if (p.id == SoulThemeId.IonTide) Modifier.ionPanel(
                        accent, RoundedCornerShape(19.dp, 19.dp, 6.dp, 19.dp), emphasis = .10f,
                    ) else Modifier.clip(p.blockShape(13f))
                        .background(mix(p.surface2, accent, if (p.isEditorial) 0.14f else 0.12f))
                )
                .combinedClickable(onClick = {}, onLongClick = { menu = true })
                .padding(horizontal = 13.dp, vertical = 9.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            if (steer || time != null) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    if (steer) SemanticBadge("实时插话", p.warn)
                    time?.let { Text(it, style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace)) }
                }
            }
            Text(text, style = Soul.type.body)
            extra()
            MessageMenu(menu, onDismiss = { menu = false }, text = text, onQuote = onQuote)
        }
    }
}

/** 长按菜单：复制、引用（电脑端悬停操作条 markdown.rs:1294-1341；手机没有悬停，改长按）。 */
@Composable
private fun MessageMenu(open: Boolean, onDismiss: () -> Unit, text: String, onQuote: ((String) -> Unit)?) {
    val clipboard = LocalClipboardManager.current
    DropdownMenu(expanded = open, onDismissRequest = onDismiss) {
        DropdownMenuItem(text = { Text("复制") }, onClick = {
            clipboard.setText(AnnotatedString(text))
            dev.agentsoul.mobile.ui.components.Toasts.show("已复制全文")
            onDismiss()
        }, modifier = Modifier.testTag("msg_copy"))
        if (onQuote != null) {
            DropdownMenuItem(text = { Text("引用") }, onClick = {
                onQuote(text)
                dev.agentsoul.mobile.ui.components.Toasts.show("已引用到输入框")
                onDismiss()
            }, modifier = Modifier.testTag("msg_quote"))
        }
    }
}

/**
 * 助手消息。普通主题：淡色块 + 头部（主题标记、名字、时间、生成中徽章）；
 * 编辑类主题（天青、白昼）不用气泡：菱形标记 + 衬线名字，消息之间发丝线分隔（电脑端 workspace/mod.rs:4786-5027）。
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun AssistantBlock(
    text: String,
    streaming: Boolean,
    time: String?,
    name: String = "AgentSoul",
    reasoning: String = "",
    onQuote: ((String) -> Unit)? = null,
) {
    val p = Soul.palette
    val role = if (streaming) p.ok else p.accentSecondary
    var menu by remember { mutableStateOf(false) }
    val body: @Composable () -> Unit = {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Mark(p)
            Text(
                name,
                style = Soul.type.caption.copy(
                    color = p.accentHighlight,
                    fontWeight = FontWeight.Bold,
                    fontFamily = if (p.isEditorial) FontFamily.Serif else FontFamily.Default,
                ),
            )
            if (streaming) SemanticBadge("流式生成中", p.ok)
            Spacer(Modifier.weight(1f))
            time?.let { Text(it, style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace)) }
            // 正文可以长按选字，所以复制、引用另给一个入口（电脑端是悬停操作条）
            if (!streaming) {
                Text(
                    "⋯",
                    style = Soul.type.subtitle.copy(color = p.textMuted),
                    modifier = Modifier.clip(RoundedCornerShape(6.dp)).clickable { menu = true }.padding(horizontal = 10.dp, vertical = 2.dp).testTag("msg_more"),
                )
            }
        }
        if (reasoning.isNotBlank()) ReasoningBlock(reasoning, streaming = streaming && text.isEmpty())
        when {
            text.isEmpty() && streaming -> StreamingHint("正在组织回复")
            else -> {
                MarkdownText(text)
                if (streaming) StreamingHint("生成中…")
            }
        }
        MessageMenu(menu, onDismiss = { menu = false }, text = text, onQuote = onQuote)
    }
    if (p.isEditorial) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp)) {
            Column(
                Modifier.fillMaxWidth().combinedClickable(enabled = !streaming, onClick = {}, onLongClick = { menu = true }).padding(vertical = 6.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) { body() }
            Hairline()
        }
    } else {
        Column(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 12.dp, vertical = 4.dp)
                .then(
                    if (p.id == SoulThemeId.IonTide) Modifier.ionPanel(
                        role, RoundedCornerShape(6.dp, 20.dp, 20.dp, 20.dp), focused = streaming,
                    ) else Modifier.clip(p.blockShape(13f))
                        .background(mix(p.surface1, role, if (streaming) 0.06f else 0.025f))
                )
                .combinedClickable(enabled = !streaming, onClick = {}, onLongClick = { menu = true })
                .padding(horizontal = 15.dp, vertical = 11.dp)
                .testTag(if (streaming) "assistant_streaming" else "assistant_msg"),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) { body() }
    }
}

/** 主题标记：切角主题菱形、编辑类主题菱形描边、其余圆点（电脑端按主题画六边形/环/菱形，这里简化）。 */
@Composable
private fun Mark(p: SoulPalette) {
    val size = 10.dp
    when {
        p.isEditorial || p.chamfer != null -> Box(Modifier.size(size).graphicsLayer { rotationZ = 45f }.border(1.5.dp, p.accentPrimary))
        else -> Box(Modifier.size(size).clip(RoundedCornerShape(50)).background(mix(p.accentPrimary, p.accentHighlight, 0.5f)))
    }
}

/** 「正在组织回复 ▍」：光标呼吸（Off 档恒定）。 */
@Composable
fun StreamingHint(text: String) {
    val p = Soul.palette
    val a by motionPulse(4f)
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Box(Modifier.width(3.dp).height(15.dp).alpha(0.35f + 0.65f * a).background(p.accentPrimary))
        Text(text, style = Soul.type.caption.copy(color = p.textMuted))
    }
}

/** 思考块：默认折叠，标题「深度思考 · 推理中 / 推理过程（N 字）」（电脑端 markdown.rs:1186-1283）。 */
@Composable
fun ReasoningBlock(text: String, streaming: Boolean) {
    val p = Soul.palette
    var open by rememberSaveable { mutableStateOf(false) }
    val rot by animateFloatAsState(if (open) 90f else 0f, soulSpec(SoulSpring.SnappyTab), label = "chev")
    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(if (p.isLight) 4.dp else 9.dp))
            .background(mix(p.surface1, p.accentPrimary, 0.07f)).leftBar(p.accentPrimary, 2.5.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Row(
                Modifier.fillMaxWidth().clickable { open = !open }.padding(horizontal = 10.dp, vertical = 8.dp).testTag("reasoning_toggle"),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Icon(SoulIcons.ChevronRight, contentDescription = null, tint = p.textMuted, modifier = Modifier.size(16.dp).rotate(rot))
                Text(
                    "深度思考 · " + (if (streaming) "推理中" else "推理过程") + "（${text.length} 字）",
                    style = Soul.type.caption.copy(color = p.textSecondary),
                )
            }
            val motion = Soul.motion
            AnimatedVisibility(
                visible = open,
                enter = expandVertically(motionTween(motion, 160)) + fadeIn(motionTween(motion, 160)),
                exit = shrinkVertically(motionTween(motion, 160)) + fadeOut(motionTween(motion, 120)),
            ) {
                Text(
                    text,
                    style = Soul.type.caption.copy(color = p.textSecondary),
                    modifier = Modifier.padding(start = 12.dp, end = 12.dp, bottom = 10.dp).heightIn(max = 320.dp).verticalScroll(rememberScrollState()).testTag("reasoning_text"),
                )
            }
        }
    }
}

private fun statusColor(s: ToolStatus, p: SoulPalette): Color = when (s) {
    ToolStatus.Running -> p.warn
    ToolStatus.Ok, ToolStatus.Done -> p.ok
    ToolStatus.Err, ToolStatus.Denied -> p.err
}

/** 工具组：默认折叠，标题「执行耗时 · N 次工具调用」，展开后逐行；每行可再展开看入参和摘要（电脑端 tool_group.rs）。 */
@Composable
fun ToolGroup(
    key: String,
    calls: List<ToolCallView>,
    modifier: Modifier = Modifier,
    onFullText: ((ULong) -> Unit)? = null,
    /** 外面管展开状态时传（对话页：回合收尾换 key 后接着展开）；不传就自己记。 */
    open: Boolean? = null,
    onOpenChange: ((Boolean) -> Unit)? = null,
) {
    val p = Soul.palette
    var ownOpen by rememberSaveable(key) { mutableStateOf(false) }
    val cb = onOpenChange
    val isOpen = if (open != null && cb != null) open else ownOpen
    val setOpen: (Boolean) -> Unit = { v -> if (open != null && cb != null) cb(v) else ownOpen = v }
    val running = calls.any { it.status == ToolStatus.Running }
    val errs = calls.any { it.status == ToolStatus.Err || it.status == ToolStatus.Denied }
    val color = when {
        errs -> p.err
        p.id == dev.agentsoul.mobile.ui.theme.SoulThemeId.Prism -> p.accentWarm
        running -> p.warn
        else -> p.ok
    }
    val rot by animateFloatAsState(if (isOpen) 90f else 0f, soulSpec(SoulSpring.SnappyTab), label = "chev")
    val pulse by motionPulse(5f)
    Row(
        modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 3.dp)
            .clip(RoundedCornerShape(if (p.chamfer != null) 2.dp else 10.dp))
            .background(mix(p.surface1, color, if (p.isLight) 0.03f else 0.055f))
            .testTag("tool_group").leftBar(color, 3.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Row(
                Modifier.fillMaxWidth().clickable { setOpen(!isOpen) }.padding(start = 10.dp, end = 10.dp, top = 8.dp, bottom = 8.dp).testTag("tool_group_toggle"),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Icon(SoulIcons.ChevronRight, contentDescription = null, tint = p.textMuted, modifier = Modifier.size(16.dp).rotate(rot))
                Dot(color, modifier = if (running) Modifier.alpha(0.4f + 0.6f * pulse) else Modifier)
                Text(toolGroupSummary(calls), style = Soul.type.caption.copy(color = p.textPrimary), modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(
                    calls.map { it.name }.distinct().take(3).joinToString(" · ").take(34),
                    style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace),
                    maxLines = 1,
                )
            }
            val motion = Soul.motion
            AnimatedVisibility(
                visible = isOpen,
                enter = expandVertically(motionTween(motion, 160)) + fadeIn(motionTween(motion, 160)),
                exit = shrinkVertically(motionTween(motion, 160)) + fadeOut(motionTween(motion, 120)),
            ) {
                Column(Modifier.padding(start = 10.dp, end = 10.dp, bottom = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    calls.forEachIndexed { i, c -> ToolRow("$key-$i", c, onFullText) }
                }
            }
        }
    }
}

@Composable
private fun ToolRow(key: String, c: ToolCallView, onFullText: ((ULong) -> Unit)? = null) {
    val p = Soul.palette
    var open by rememberSaveable(key) { mutableStateOf(false) }
    val color = statusColor(c.status, p)
    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(if (p.chamfer != null) 2.dp else 7.dp))
            .background(mix(p.surface2, color, 0.05f))
            .testTag("tool_row").leftBar(color, 2.5.dp),
    ) {
        Column(Modifier.weight(1f).clickable { open = !open }.padding(horizontal = 10.dp, vertical = 6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Dot(color, size = 6.dp)
                Text(c.name, style = Soul.type.caption.copy(color = p.textPrimary, fontWeight = FontWeight.Bold), modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                c.durationMs?.let { Text("${it}ms", style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace)) }
                SemanticBadge(
                    when (c.status) {
                        ToolStatus.Running -> "运行中"
                        ToolStatus.Ok -> "成功"
                        ToolStatus.Done -> "已完成"
                        ToolStatus.Err -> "异常"
                        ToolStatus.Denied -> "被拒"
                    },
                    color,
                )
            }
            if (open) {
                if (c.args.isNotBlank()) Text("入参：" + c.args, style = Soul.type.mono.copy(color = p.textSecondary))
                c.result?.takeIf { it.isNotBlank() }?.let { Text("摘要：" + it.take(1200), style = Soul.type.mono.copy(color = p.textSecondary)) }
                c.level?.let { Text("能力等级 $it", style = Soul.type.micro) }
                // 「完整输出」：按帧号分页回读原文（UI-CONTRACT §1.12 toolLogSlice）
                val seq = c.resultSeq ?: c.callSeq
                if (onFullText != null && seq != null) {
                    androidx.compose.material3.TextButton(onClick = { onFullText(seq) }, modifier = Modifier.testTag("tool_full_text")) {
                        Text(if (c.resultSeq != null) "完整输出" else "完整入参", style = Soul.type.caption.copy(color = p.accentPrimary))
                    }
                }
            } else {
                val preview = (c.result ?: c.args).replace('\n', ' ')
                if (preview.isNotBlank()) Text(preview, style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

enum class NoticeKind { Success, Warn, Error, Info }

/** 系统通知卡：按成功/警告/错误/信息分色（电脑端 workspace/mod.rs:5076-5119）。 */
@Composable
fun NoticeCard(title: String, detail: String, kind: NoticeKind, modifier: Modifier = Modifier, actions: @Composable () -> Unit = {}) {
    val p = Soul.palette
    val c = when (kind) {
        NoticeKind.Success -> p.ok
        NoticeKind.Warn -> p.warn
        NoticeKind.Error -> p.err
        NoticeKind.Info -> p.accentSecondary
    }
    Row(
        modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 4.dp)
            .clip(RoundedCornerShape(if (p.chamfer != null) 2.dp else 10.dp))
            .background(mix(p.surface1, c, if (p.isLight) 0.06f else 0.09f)).leftBar(c, 3.dp),
    ) {
        Column(Modifier.weight(1f).padding(horizontal = 12.dp, vertical = 9.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            SemanticBadge(title, c)
            if (detail.isNotBlank()) Text(detail, style = Soul.type.caption.copy(color = p.textPrimary))
            actions()
        }
    }
}
