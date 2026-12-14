package dev.agentsoul.mobile.ui.remote

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.core.RemoteItem
import dev.agentsoul.mobile.core.RemoteItemKind
import dev.agentsoul.mobile.core.RemotePlanEntry
import dev.agentsoul.mobile.core.RemoteUsage
import dev.agentsoul.mobile.ui.chat.AssistantBlock
import dev.agentsoul.mobile.ui.chat.ReasoningBlock
import dev.agentsoul.mobile.ui.chat.UserBubble
import dev.agentsoul.mobile.ui.components.Dot
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulIcons
import dev.agentsoul.mobile.ui.components.leftBar
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulPalette
import dev.agentsoul.mobile.ui.theme.SoulSpring
import dev.agentsoul.mobile.ui.theme.mix
import dev.agentsoul.mobile.ui.theme.motionTween
import dev.agentsoul.mobile.ui.theme.soulSpec
import dev.agentsoul.mobile.ui.usage.fmtMoney
import dev.agentsoul.mobile.ui.usage.fmtTokens

/*
 * 远程对话页的时间线项（UI-CONTRACT §1.18 F）：用户消息、回复、思考、工具调用，外加门牌和附件个数；
 * 以及计划卡、上下文用量。时间线由 [RemoteSoulStore] 按 item.key upsert，这里只管怎么画。
 * 用户气泡、回复（Markdown）、思考块直接复用本机对话页的组件（ui/chat/ChatItems.kt），两边看起来一样。
 */

/** 时间线项的 testTag：`remote_item_<kind 小写>`。 */
internal fun remoteItemTag(kind: RemoteItemKind): String = when (kind) {
    RemoteItemKind.USER -> "remote_item_user"
    RemoteItemKind.AGENT -> "remote_item_agent"
    RemoteItemKind.THOUGHT -> "remote_item_thought"
    RemoteItemKind.TOOL -> "remote_item_tool"
}

/**
 * 时间线的一项。
 * @param agentName 回复上写的名字（电脑名）。
 * @param streaming 这一项可能还在长：这台手机发的回合还没收尾、它又是最后一项。
 * @param highlighted 有审批或提问挂在这个工具调用上（toolKey 对上了），醒目标出来。
 */
@Composable
fun RemoteTimelineItem(item: RemoteItem, agentName: String, streaming: Boolean, highlighted: Boolean, modifier: Modifier = Modifier) {
    Column(modifier.fillMaxWidth().testTag(remoteItemTag(item.kind))) {
        when (item.kind) {
            // 用户消息：靠右气泡，门牌和附件个数写在气泡里
            RemoteItemKind.USER -> UserBubble(item.text, steer = false, time = null) { ItemExtras(item) }
            RemoteItemKind.AGENT -> {
                AssistantBlock(text = item.text, streaming = streaming, time = null, name = agentName)
                ItemExtras(item, Modifier.padding(horizontal = 16.dp))
            }
            // 思考：默认折叠的「深度思考 · 推理过程（N 字）」，同本机对话页
            RemoteItemKind.THOUGHT -> {
                Box(Modifier.padding(horizontal = 12.dp, vertical = 4.dp)) { ReasoningBlock(item.text, streaming = streaming) }
                ItemExtras(item, Modifier.padding(horizontal = 16.dp))
            }
            RemoteItemKind.TOOL -> RemoteToolItem(item, highlighted)
        }
    }
}

/**
 * 工具调用：标题、种类、状态徽章；输出文字默认折叠（最多 16000 字，引擎已经截好）。
 * 挂着审批或提问时整块换警示色、加描边，并写一句「电脑在等你答复」。
 */
@Composable
private fun RemoteToolItem(item: RemoteItem, highlighted: Boolean) {
    val p = Soul.palette
    var open by rememberSaveable { mutableStateOf(false) }
    val status = toolStatusColor(item.toolStatus, p)
    val edge = if (highlighted) p.warn else status
    val shape = RoundedCornerShape(if (p.chamfer != null) 2.dp else 10.dp)
    val hasText = item.text.isNotBlank()
    val rot by animateFloatAsState(if (open) 90f else 0f, soulSpec(SoulSpring.SnappyTab), label = "chev")
    Column(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 3.dp)
            .clip(shape)
            .background(mix(p.surface1, edge, if (highlighted) 0.12f else if (p.isLight) 0.03f else 0.055f))
            .then(if (highlighted) Modifier.border(1.5.dp, edge, shape) else Modifier)
            .leftBar(edge, 3.dp),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .clickable(enabled = hasText) { open = !open }
                .padding(start = 12.dp, end = 10.dp, top = 8.dp, bottom = 8.dp)
                .testTag("remote_tool_toggle"),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            if (hasText) {
                Icon(SoulIcons.ChevronRight, contentDescription = if (open) "收起输出" else "展开输出", tint = p.textMuted, modifier = Modifier.size(16.dp).rotate(rot))
            }
            Dot(status)
            Text(
                item.toolTitle?.takeIf { it.isNotBlank() } ?: "工具调用",
                style = Soul.type.caption.copy(color = p.textPrimary, fontWeight = FontWeight.Bold),
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            item.toolKind?.let { SemanticBadge(toolKindLabel(it), p.accentSecondary) }
            SemanticBadge(toolStatusLabel(item.toolStatus), status, Modifier.testTag("remote_tool_status"))
        }
        if (highlighted) {
            Text(
                "电脑在等你答复：见下面的卡片",
                style = Soul.type.micro.copy(color = p.warn, fontWeight = FontWeight.Medium),
                modifier = Modifier.padding(start = 12.dp, end = 10.dp, bottom = 6.dp).testTag("remote_tool_highlight"),
            )
        }
        if (hasText) {
            val motion = Soul.motion
            AnimatedVisibility(
                visible = open,
                enter = expandVertically(motionTween(motion, 160)) + fadeIn(motionTween(motion, 160)),
                exit = shrinkVertically(motionTween(motion, 160)) + fadeOut(motionTween(motion, 120)),
            ) {
                Text(
                    item.text,
                    style = Soul.type.mono.copy(color = p.textSecondary),
                    modifier = Modifier
                        .padding(start = 12.dp, end = 10.dp, bottom = 8.dp)
                        .heightIn(max = 360.dp)
                        .verticalScroll(rememberScrollState())
                        .testTag("remote_tool_output"),
                )
            }
            if (!open) {
                Text(
                    "输出 ${item.text.length} 字，点标题展开",
                    style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace),
                    modifier = Modifier.padding(start = 12.dp, end = 10.dp, bottom = 6.dp),
                )
            }
        }
        ItemExtras(item, Modifier.padding(start = 12.dp, end = 10.dp, bottom = 6.dp))
    }
}

/**
 * 门牌和附件：门牌只显示成不能点的小标签（远程门牌在电脑上，手机打不开）；
 * 图片等非文字块这一期不传内容，只写个数。两样都没有就什么都不画。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ItemExtras(item: RemoteItem, modifier: Modifier = Modifier) {
    if (item.pointers.isEmpty() && item.attachments == 0u) return
    val p = Soul.palette
    Column(modifier, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        if (item.pointers.isNotEmpty()) {
            FlowRow(
                Modifier.testTag("remote_pointers"),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Text("门牌（在电脑上，手机打不开）", style = Soul.type.micro)
                item.pointers.forEach { SemanticBadge(it, p.textMuted) }
            }
        }
        if (item.attachments > 0u) {
            Text("含 ${item.attachments} 个附件（这一期不显示）", style = Soul.type.micro, modifier = Modifier.testTag("remote_attachments"))
        }
    }
}

/** 工具种类（ACP ToolKind）的中文名；不认识的原样给。 */
internal fun toolKindLabel(kind: String): String = when (kind) {
    "read" -> "读取"
    "edit" -> "编辑"
    "delete" -> "删除"
    "move" -> "移动"
    "search" -> "搜索"
    "execute" -> "执行"
    "think" -> "思考"
    "fetch" -> "联网获取"
    "other" -> "其他"
    else -> kind
}

/** 工具状态的中文名：pending / in_progress / completed / failed，以后新增的原样给。 */
internal fun toolStatusLabel(status: String?): String = when (status) {
    "pending" -> "等待中"
    "in_progress" -> "运行中"
    "completed" -> "已完成"
    "failed" -> "失败"
    null -> "状态未知"
    else -> status
}

private fun toolStatusColor(status: String?, p: SoulPalette): Color = when (status) {
    "pending" -> p.accentSecondary
    "in_progress" -> p.warn
    "completed" -> p.ok
    "failed" -> p.err
    else -> p.textMuted
}

/**
 * 计划卡（onPlan，整份替换）：默认折叠，标题写完成了几项、正在做哪一项；展开逐条看。
 * status 取 pending / in_progress / completed，priority 取 high / medium / low（ACP PlanEntry）。
 */
@Composable
fun RemotePlanCard(entries: List<RemotePlanEntry>, modifier: Modifier = Modifier) {
    if (entries.isEmpty()) return
    val p = Soul.palette
    var open by rememberSaveable { mutableStateOf(false) }
    val done = entries.count { it.status == "completed" }
    val current = entries.firstOrNull { it.status == "in_progress" }
    val rot by animateFloatAsState(if (open) 90f else 0f, soulSpec(SoulSpring.SnappyTab), label = "chev")
    Column(
        modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 4.dp)
            .clip(RoundedCornerShape(if (p.chamfer != null) 2.dp else 10.dp))
            .background(mix(p.surface1, p.accentSecondary, if (p.isLight) 0.05f else 0.08f))
            .leftBar(p.accentSecondary, 3.dp)
            .testTag("remote_plan"),
    ) {
        Row(
            Modifier.fillMaxWidth().clickable { open = !open }.padding(start = 12.dp, end = 10.dp, top = 8.dp, bottom = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Icon(SoulIcons.ChevronRight, contentDescription = if (open) "收起计划" else "展开计划", tint = p.textMuted, modifier = Modifier.size(16.dp).rotate(rot))
            Text("计划 · 完成 $done/${entries.size}", style = Soul.type.caption.copy(color = p.textPrimary, fontWeight = FontWeight.Bold))
            current?.let {
                Text(it.content, style = Soul.type.micro, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            }
        }
        val motion = Soul.motion
        AnimatedVisibility(
            visible = open,
            enter = expandVertically(motionTween(motion, 160)) + fadeIn(motionTween(motion, 160)),
            exit = shrinkVertically(motionTween(motion, 160)) + fadeOut(motionTween(motion, 120)),
        ) {
            Column(
                Modifier.padding(start = 14.dp, end = 10.dp, bottom = 10.dp).heightIn(max = 280.dp).verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                entries.forEach { e ->
                    val finished = e.status == "completed"
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(
                            when (e.status) {
                                "completed" -> "✓"
                                "in_progress" -> "▶"
                                "pending" -> "○"
                                else -> "·"
                            },
                            style = Soul.type.caption.copy(color = if (e.status == "in_progress") p.warn else if (finished) p.ok else p.textMuted),
                        )
                        Text(
                            e.content,
                            style = Soul.type.caption.copy(
                                color = if (finished) p.textMuted else p.textPrimary,
                                textDecoration = if (finished) TextDecoration.LineThrough else null,
                            ),
                            modifier = Modifier.weight(1f),
                        )
                        if (e.priority == "high") SemanticBadge("优先", p.warn)
                    }
                }
            }
        }
    }
}

/** 上下文用量一行：「上下文 1.2 万 / 20.0 万（6%）· 花费 ¥0.42」。没有价目时不写花费。 */
internal fun remoteUsageText(u: RemoteUsage): String {
    val used = u.used.toLong()
    val size = u.size.toLong()
    val ctx = if (size > 0) "上下文 ${fmtTokens(used)} / ${fmtTokens(size)}（${used * 100 / size}%）" else "上下文 ${fmtTokens(used)}"
    // 币种不明时只写数（fmtMoney 收空串）
    val cost = u.costAmount?.let { " · 花费 " + fmtMoney(it, u.costCurrency ?: "") }.orEmpty()
    return ctx + cost
}

@Composable
fun RemoteUsageLine(usage: RemoteUsage, modifier: Modifier = Modifier) {
    Text(
        remoteUsageText(usage),
        style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace),
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
        modifier = modifier.testTag("remote_usage"),
    )
}
