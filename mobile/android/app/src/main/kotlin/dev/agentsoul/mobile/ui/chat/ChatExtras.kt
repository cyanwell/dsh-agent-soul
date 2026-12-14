package dev.agentsoul.mobile.ui.chat

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.core.ContextStats
import dev.agentsoul.mobile.core.FrameView
import dev.agentsoul.mobile.core.TurnState
import dev.agentsoul.mobile.core.UsageView
import dev.agentsoul.mobile.engine.TurnUiState
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.Dot
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.theme.MotionMode
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.mix
import dev.agentsoul.mobile.ui.theme.motionPulse
import dev.agentsoul.mobile.ui.theme.motionTween
import kotlin.math.roundToInt

// —— 焦点胶囊（电脑端 workspace/focus_capsule.rs）——

/** 胶囊标签（电脑端 focus_capsule.rs:344-358 的说法，按手机端的回合状态取）。 */
fun capsuleLabel(s: TurnState?): String = when (s) {
    is TurnState.Requesting -> "正在连接模型与推理中… · 第 ${s.step} 步"
    is TurnState.Streaming -> "思考与推进中 · 第 ${s.step} 步"
    is TurnState.RunningTool -> "执行 ${s.tool} · 第 ${s.step} 步"
    is TurnState.WaitingUser -> "等你拍板"
    is TurnState.WaitingApproval -> "等你批准"
    TurnState.Finishing -> "收尾中"
    TurnState.Queued, null -> "排队中"
}

/**
 * 输入框上方居中的「Live Focus」胶囊：状态球、会换的标签（上滑淡出 180ms，受动效档控制）、右侧「步骤 d/t」。
 * 有步骤时点一下向上展开「Live Steps 执行清单」（这一轮的工具调用）。
 */
@Composable
fun FocusCapsule(t: TurnUiState, modifier: Modifier = Modifier) {
    val p = Soul.palette
    val calls = liveCalls(t.tools)
    val done = calls.count { it.status != ToolStatus.Running }
    val failed = calls.any { it.status == ToolStatus.Err || it.status == ToolStatus.Denied }
    val accent = if (t.finished == null) p.accentPrimary else if (failed) p.err else p.ok
    var open by rememberSaveable(t.turnId) { mutableStateOf(false) }
    val pulse by motionPulse(3f)
    val motion = Soul.motion
    BoxWithConstraints(modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 2.dp), contentAlignment = Alignment.Center) {
        val w = maxWidth.coerceIn(220.dp, 540.dp)
        Column(Modifier.width(w)) {
            AnimatedVisibility(open && calls.isNotEmpty(), enter = expandVertically(motionTween(motion, 180)) + fadeIn(motionTween(motion, 180)), exit = shrinkVertically(motionTween(motion, 180)) + fadeOut(motionTween(motion, 120))) {
                Column(
                    Modifier
                        .fillMaxWidth()
                        .padding(bottom = 4.dp)
                        .clip(RoundedCornerShape(if (p.isLight) 4.dp else 12.dp))
                        .background(mix(p.surface2, accent, 0.08f))
                        .heightIn(max = 160.dp)
                        .verticalScroll(rememberScrollState())
                        .padding(10.dp)
                        .testTag("focus_steps"),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("Live Steps 执行清单", style = Soul.type.caption.copy(color = p.textPrimary), modifier = Modifier.weight(1f))
                        SemanticBadge("$done / ${calls.size}", accent)
                    }
                    calls.forEach { c ->
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            when (c.status) {
                                ToolStatus.Running -> Dot(p.warn.copy(alpha = 0.4f + 0.6f * pulse), size = 7.dp)
                                ToolStatus.Err, ToolStatus.Denied -> Dot(p.err, size = 7.dp)
                                else -> Text("✓", style = Soul.type.micro.copy(color = p.ok))
                            }
                            Text(c.name, style = Soul.type.caption, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }
            Row(
                Modifier
                    .fillMaxWidth()
                    .height(32.dp)
                    .clip(RoundedCornerShape(if (p.isLight) 4.dp else 16.dp))
                    .background(mix(p.surface2, accent, 0.14f))
                    .border(1.dp, accent.copy(alpha = 0.35f), RoundedCornerShape(if (p.isLight) 4.dp else 16.dp))
                    .clickable(enabled = calls.isNotEmpty()) { open = !open }
                    .padding(horizontal = 10.dp)
                    .testTag("focus_capsule"),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Box(Modifier.size(9.dp).clip(CircleShape).background(accent).alpha(if (t.finished == null) 0.45f + 0.55f * pulse else 1f))
                val label = capsuleLabel(t.state)
                AnimatedContent(
                    targetState = label,
                    transitionSpec = {
                        if (motion == MotionMode.Full) {
                            (slideInVertically(motionTween(motion, 180)) { it / 2 } + fadeIn(motionTween(motion, 180))) togetherWith
                                (slideOutVertically(motionTween(motion, 180)) { -it / 2 } + fadeOut(motionTween(motion, 180)))
                        } else {
                            fadeIn(motionTween(motion, 90)) togetherWith fadeOut(motionTween(motion, 90))
                        }
                    },
                    modifier = Modifier.weight(1f),
                    label = "capsule",
                ) { l -> Text(l, style = Soul.type.caption.copy(color = p.textPrimary), maxLines = 1, overflow = TextOverflow.Ellipsis) }
                if (calls.isNotEmpty()) Text("步骤 $done/${calls.size}", style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace))
            }
        }
    }
}

// —— 检查器（电脑端 workspace/right_inspector.rs，手机上是底部弹层）——

/** 会话里带图的帧（媒体页签）。 */
fun framesWithImages(frames: List<FrameView>): List<FrameView> = frames.filter { it.images > 0u }

/**
 * 检查器内容：媒体（这个会话发过的图，点开看原图）和遥测（上下文统计、最近一轮用量）。
 * 产物、Diff 要任务2 的接口，没做。
 */
@Composable
fun InspectorContent(
    frames: List<FrameView>,
    stats: ContextStats?,
    usage: UsageView?,
    onImage: (FrameView, Int) -> Unit,
) {
    val p = Soul.palette
    var tab by rememberSaveable { mutableIntStateOf(0) }
    Column(Modifier.fillMaxWidth().padding(bottom = 24.dp).testTag("inspector")) {
        PrimaryTabRow(selectedTabIndex = tab, containerColor = p.surface1) {
            Tab(selected = tab == 0, onClick = { tab = 0 }, text = { Text("媒体") }, modifier = Modifier.testTag("inspector_media"))
            Tab(selected = tab == 1, onClick = { tab = 1 }, text = { Text("遥测") }, modifier = Modifier.testTag("inspector_telemetry"))
        }
        when (tab) {
            0 -> {
                val withImages = framesWithImages(frames)
                if (withImages.isEmpty()) {
                    Text("这个会话还没有发过图片。", style = Soul.type.caption, modifier = Modifier.padding(16.dp))
                }
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    withImages.forEach { f ->
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text("#${f.seq} · ${hm(f.t)}", style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace), modifier = Modifier.widthIn(min = 84.dp))
                            repeat(f.images.toInt()) { i -> SoulChip("图 ${i + 1}", selected = false, onClick = { onImage(f, i) }) }
                        }
                    }
                }
            }
            else -> Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                SoulCard {
                    CardTitle("前缀缓存遥测")
                    if (stats == null) {
                        Text("等待首轮对话完成缓存遥测采样…", style = Soul.type.caption)
                    } else {
                        Meter("前缀复用率", stats.prefixRatio, p.accentPrimary)
                        Meter("缓存命中率", stats.cacheHitRatio, p.ok)
                        Text(
                            "正文 ${stats.bodyTokens ?: "-"} · 尾部 ${stats.tailTokens ?: "-"} token · 裁掉材料 ${stats.trimmedMaterial ?: 0} · 裁掉轮次 ${stats.trimmedRounds ?: 0}",
                            style = Soul.type.caption,
                        )
                    }
                }
                stats?.let { s -> SixSlotCard(s) }
                SoulCard {
                    CardTitle("最近一轮用量")
                    if (usage == null) {
                        Text("还没有用量数据。", style = Soul.type.caption)
                    } else {
                        Text("输入 ${usage.promptTokens} · 输出 ${usage.completionTokens} · 缓存 ${usage.cachedTokens} · 思考 ${usage.reasoningTokens} · ${usage.calls} 次请求", style = Soul.type.caption)
                    }
                }
            }
        }
    }
}

/**
 * 上下文六槽透视（U-23，电脑端 4.2.0 右翼检查器的「六槽 / dSB / Watchdog 实时透视条」，workspace/mod.rs:171、right_inspector.rs:1958）。
 * 手机先用 FFI 17 ContextStats 已有的：六槽 token、缓存读 / 写、前缀缓存断开的原因；dSB 选择和 Watchdog 状态等内核接口。
 */
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
private fun SixSlotCard(s: ContextStats) {
    val p = Soul.palette
    val slots = listOf(
        Triple("人格", s.personaTokens, p.accentSecondary),
        Triple("手册", s.manualTokens, p.info),
        Triple("索引", s.indexTokens, p.accentHighlight),
        Triple("工具", s.toolsTokens, p.warn),
        Triple("正文", s.bodyTokens, p.accentPrimary),
        Triple("包尾", s.tailTokens, p.ok),
    )
    val known = slots.filter { (it.second ?: 0uL) > 0uL }
    val total = known.sumOf { (it.second ?: 0uL).toLong() }
    SoulCard(Modifier.testTag("six_slots")) {
        CardTitle("上下文六槽")
        if (total <= 0L) {
            Text("这一轮还没有六槽数据（老版本内核，或者还没跑过一轮）。", style = Soul.type.caption)
            return@SoulCard
        }
        // 一条按 token 比例分段的条
        Row(Modifier.fillMaxWidth().height(8.dp).clip(RoundedCornerShape(4.dp)).background(p.surface3)) {
            known.forEach { (_, n, c) -> Box(Modifier.weight((n ?: 0uL).toFloat()).height(8.dp).background(c)) }
        }
        androidx.compose.foundation.layout.FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            slots.forEach { (name, n, c) ->
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    Box(Modifier.size(8.dp).clip(RoundedCornerShape(2.dp)).background(c))
                    Text("$name ${n?.let { dev.agentsoul.mobile.ui.harness.compactTokens(it) } ?: "-"}", style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace))
                }
            }
        }
        val cache = listOfNotNull(
            s.cacheReadTokens?.let { "缓存读 ${dev.agentsoul.mobile.ui.harness.compactTokens(it)}" },
            s.cacheWriteTokens?.let { "缓存写 ${dev.agentsoul.mobile.ui.harness.compactTokens(it)}" },
        )
        if (cache.isNotEmpty()) Text(cache.joinToString(" · "), style = Soul.type.caption)
        Text(
            s.breakReason?.let { "前缀缓存这一轮断开了：${cacheBreakLabel(it)}" } ?: "前缀缓存没有断开",
            style = Soul.type.caption.copy(color = if (s.breakReason != null) p.warn else p.textSecondary),
            modifier = Modifier.testTag("six_slots_break"),
        )
        Text("dSB 选择和 Watchdog 状态等内核接口，接上后显示在这里。", style = Soul.type.micro)
    }
}

/** 前缀缓存断开的原因（UI-CONTRACT §1.17 C ContextStats.breakReason）。认不出的原样显示。 */
internal fun cacheBreakLabel(code: String): String = when (code) {
    "model-switch" -> "换了模型"
    "tools-changed" -> "工具列表变了"
    "compact" -> "刚换过气"
    "persona-changed" -> "人格变了"
    "manual-changed" -> "手册变了"
    "index-changed" -> "索引变了"
    "window-slide" -> "窗口往前滑了"
    "trimmed" -> "裁掉了旧材料"
    "turn-fold" -> "旧回合折叠了"
    else -> code
}

@Composable
private fun Meter(label: String, v: Double?, color: androidx.compose.ui.graphics.Color) {
    val p = Soul.palette
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(label, style = Soul.type.caption, modifier = Modifier.width(80.dp))
        BoxWithConstraints(Modifier.weight(1f).height(6.dp).clip(RoundedCornerShape(3.dp)).background(p.surface3)) {
            val r = (v ?: 0.0).toFloat().coerceIn(0f, 1f)
            Box(Modifier.width(maxWidth * r).height(6.dp).background(color))
        }
        Text(v?.let { "${(it * 100).roundToInt()}%" } ?: "-", style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace), modifier = Modifier.width(40.dp))
    }
}

// —— 空会话欢迎页（电脑端 workspace/mod.rs:4233-4463）——

/** 快速开始卡：点一下直接把这句话发出去。 */
private val QUICK_STARTS = listOf(
    Triple("体征与记忆巡检", "看看最近的体检和账本", "帮我做一次巡检：最近的体检结果怎么样，账本最近几条记了什么，有没有需要我处理的事。"),
    Triple("今日节奏梳理", "排一排今天要做的事", "帮我梳理一下今天的节奏：先问我今天有哪些事，再帮我排优先级。"),
    Triple("接着上次聊", "从上一个会话的尾巴继续", "我们接着上次的话题聊。你还记得我们上次聊到哪儿了吗？"),
)

@Composable
fun EmptyHero(themeName: String, ready: Boolean, onQuick: (String) -> Unit) {
    val p = Soul.palette
    Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 28.dp).testTag("empty_hero"), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        SemanticBadge(themeName, p.accentPrimary)
        Text("随时展开一段深度对话", style = Soul.type.hero)
        Text(if (ready) "在下面说点什么，或者点一张卡片开始。左上角可以打开其他会话。" else "先到「设置 → 模型与供应商」把模型配好。", style = Soul.type.caption)
        QUICK_STARTS.forEachIndexed { i, (title, sub, prompt) ->
            SoulCard(Modifier.fillMaxWidth().testTag("quick_start_$i"), accentBar = listOf(p.accentPrimary, p.accentSecondary, p.accentHighlight)[i], onClick = { if (ready) onQuick(prompt) }) {
                Text(title, style = Soul.type.subtitle)
                Text(sub, style = Soul.type.caption)
            }
        }
    }
}

// —— 归档会话只读（电脑端 workspace/mod.rs:3745-3798、composer.rs:533-538）——

@Composable
fun ArchivedBanner(onRestore: () -> Unit) {
    NoticeCard("只读归档会话", "这个会话已经归档：能看，不能再发消息。恢复后才能接着聊。", NoticeKind.Warn, Modifier.testTag("archived_banner")) {
        Button(onClick = onRestore, modifier = Modifier.testTag("archived_restore")) { Text("一键恢复会话") }
    }
}
