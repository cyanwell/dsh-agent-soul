package dev.agentsoul.mobile.ui.ledger

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.core.LedgerEntryView
import dev.agentsoul.mobile.core.LedgerStats
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.components.SoulIcons
import dev.agentsoul.mobile.ui.displayRef
import dev.agentsoul.mobile.ui.ledgerTypeLabel
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import dev.agentsoul.mobile.ui.theme.badgeShape
import dev.agentsoul.mobile.ui.theme.mix

// —— 类型 ——

/**
 * 写表单下拉里的类型：内核 ledger::TYPES 的八种全在。原来七种的顺序不动，容器放最后——
 * 首装时引擎已经自动登记过一条，平时很少手写（模型用的 soul_ledger_append 工具也不让写容器）。
 */
val LEDGER_WRITE_TYPES = listOf("fact", "gain", "loss", "shelved", "persona", "lead", "promise", "container")

/** 筛选条里的类型顺序（同电脑端《墨》账本管理）：承诺、搁置带未结数，排前面。 */
val LEDGER_FILTER_TYPES = listOf("fact", "promise", "shelved", "gain", "loss", "lead", "persona", "container")

/** 每种类型一句话说明（类型代码是协议，照旧）。 */
fun ledgerTypeHint(type: String): String = when (type) {
    "fact" -> "事实：确认过的事，记下来以后照着用。"
    "gain" -> "得：做成了什么、学到了什么。"
    "loss" -> "失：做砸了什么、丢了什么，留个教训。"
    "shelved" -> "搁置：先放下、以后要回来处理的事，算进未结台账。"
    "persona" -> "人格：它是谁、怎么说话做事的约定。"
    "lead" -> "主导：这个会话接任主导，正文写明「第 N 代」，还要引用一行。"
    "promise" -> "承诺：答应要做的事，要你本人签字、由当前主导的会话写，算进未结台账。"
    "container" -> "容器：登记它住在哪台设备、什么环境里。首装时自动写过一条，换机或换环境时再补记。"
    else -> type
}

/** ISO 时间只留到分钟：`2026-10-01T10:02:00+08:00` 显示成 `2026-10-01 10:02`。认不出的原样。 */
fun shortTime(iso: String): String = if (iso.length >= 16 && iso[10] == 'T') iso.substring(0, 16).replace('T', ' ') else iso

// —— 门牌 ——

/**
 * 正文里认得出的门牌：`墨:<行号>`、会话帧 `v4log:` / `log:<会话>#seq=<n>`（或 `<a>-<b>`）、书房 `file:<路径>:<行>`。
 * 和 ECHO 打开门牌认的几种一致（UI-CONTRACT §1.17 A）。
 */
private val REF_IN_TEXT = Regex(
    "墨:[1-9][0-9]{0,11}" +
        "|(?<![A-Za-z0-9_])(?:v4log|log):[A-Za-z0-9._~-]{1,128}#seq=[0-9]{1,15}(?:-[0-9]{1,15})?" +
        "|(?<![A-Za-z0-9_])file:[^\\s:：，。；、（）()]+:[1-9][0-9]{0,9}(?:-[1-9][0-9]{0,9})?",
)

/** 门牌的样子：等宽字、强调色、淡底，一眼看得出是门牌。 */
@Composable
private fun refSpanStyle(): SpanStyle {
    val p = Soul.palette
    return SpanStyle(
        color = p.accentSecondary,
        background = mix(p.surface2, p.accentSecondary, if (p.isLight) 0.12f else 0.18f),
        fontFamily = FontFamily.Monospace,
    )
}

/** 把正文里的门牌标出来；给了 [onOpenRef] 就做成能点的。 */
fun annotateRefs(text: String, style: SpanStyle, onOpenRef: ((String) -> Unit)?): AnnotatedString = buildAnnotatedString {
    var last = 0
    for (m in REF_IN_TEXT.findAll(text)) {
        append(text, last, m.range.first)
        val ref = m.value
        if (onOpenRef != null) {
            withLink(LinkAnnotation.Clickable(tag = ref, styles = TextLinkStyles(style), linkInteractionListener = { onOpenRef(ref) })) { append(ref) }
        } else {
            withStyle(style) { append(ref) }
        }
        last = m.range.last + 1
    }
    append(text, last, text.length)
}

/**
 * 门牌小标签（条目的「引用」、当前主导那一行）。[label] 是给人看的（`墨:12` 显示成「<账本名> 第 12 行」），
 * 点的时候交出去的是门牌原文 [ref]。[onOpen] 为 null 时只显示、不能点。
 */
@Composable
fun RefTag(ref: String, label: String, onOpen: ((String) -> Unit)?, modifier: Modifier = Modifier) {
    val p = Soul.palette
    val shape = p.badgeShape()
    var m = modifier
        .clip(shape)
        .background(mix(p.surface2, p.accentSecondary, if (p.isLight) 0.12f else 0.18f), shape)
        .border(p.borderWidth.dp, mix(p.hairline, p.accentSecondary, 0.45f), shape)
    if (onOpen != null) m = m.clickable(onClickLabel = "打开门牌", role = Role.Button) { onOpen(ref) }
    Text(
        label,
        style = Soul.type.caption.copy(color = p.accentSecondary, fontFamily = FontFamily.Monospace),
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
        modifier = m.padding(horizontal = 6.dp, vertical = 1.dp).testTag("ledger_ref_tag"),
    )
}

/** 条目正文：和 ExpandableText 一样（长了折叠成 4 行，给「展开全文 / 收起」），多了门牌高亮。 */
@Composable
fun LedgerBodyText(text: String, onOpenRef: ((String) -> Unit)?, modifier: Modifier = Modifier, collapsedLines: Int = 4) {
    val refStyle = refSpanStyle()
    val shown = remember(text, refStyle, onOpenRef) { annotateRefs(text, refStyle, onOpenRef) }
    var expanded by rememberSaveable(text) { mutableStateOf(false) }
    var overflows by remember(text) { mutableStateOf(false) }
    Column(modifier) {
        Text(
            shown,
            style = MaterialTheme.typography.bodyMedium,
            softWrap = true,
            maxLines = if (expanded) Int.MAX_VALUE else collapsedLines,
            overflow = TextOverflow.Ellipsis,
            onTextLayout = { if (!expanded) overflows = it.hasVisualOverflow },
        )
        if (overflows || expanded) {
            TextButton(onClick = { expanded = !expanded }, modifier = Modifier.testTag("expand_toggle")) {
                Text(if (expanded) "收起" else "展开全文")
            }
        }
    }
}

// —— 统计头 ——

/**
 * 账本概况（ledgerStats）：总数、本机 / 同步导入、最早最新、当前主导，和未结台账（同电脑端活体页「未结的活」：
 * 承诺 + 搁置；放了 7 天以上还没结的算陈账，用警示色）。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun LedgerStatsCard(stats: LedgerStats?, ledgerName: String, onOpenRef: ((String) -> Unit)?, modifier: Modifier = Modifier) {
    val p = Soul.palette
    val t = Soul.type
    SoulCard(modifier.testTag("ledger_stats"), padding = SoulSpacing.gutter) {
        CardTitle("账本概况")
        if (stats == null) {
            Text("读取中…", style = t.caption)
        } else {
            Text(
                "共 ${stats.total} 行 · 本机写的 ${stats.local} · 同步导入的 ${stats.imported}",
                style = t.caption,
                modifier = Modifier.testTag("ledger_stats_total"),
            )
            val span = listOfNotNull(stats.firstT?.let { "最早 ${shortTime(it)}" }, stats.lastT?.let { "最新 ${shortTime(it)}" })
            if (span.isNotEmpty()) Text(span.joinToString(" · "), style = t.caption, modifier = Modifier.testTag("ledger_stats_span"))
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.testTag("ledger_stats_lead")) {
                Text("当前主导：", style = t.caption)
                val lead = stats.currentLeadRow
                if (lead != null) {
                    val ref = "墨:$lead"
                    RefTag(ref, displayRef(ref, ledgerName), onOpenRef)
                } else {
                    Text("还没有（先写一条「主导」）", style = t.caption.copy(color = p.textMuted))
                }
            }
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s),
                verticalArrangement = Arrangement.spacedBy(SoulSpacing.xs),
                modifier = Modifier.testTag("ledger_stats_open"),
            ) {
                Text("未结台账", style = t.caption)
                SemanticBadge("承诺 ${stats.openPromises}", if (stats.openPromises > 0u) p.info else p.textMuted, Modifier.testTag("ledger_open_promises"))
                SemanticBadge("搁置 ${stats.openShelved}", if (stats.openShelved > 0u) p.info else p.textMuted, Modifier.testTag("ledger_open_shelved"))
                if (stats.staleOpen > 0u) {
                    SemanticBadge("陈账 ${stats.staleOpen}（超过 7 天没结）", p.warn, Modifier.testTag("ledger_open_stale"))
                } else {
                    SemanticBadge("没有陈账", p.ok, Modifier.testTag("ledger_open_stale"))
                }
            }
        }
    }
}

// —— 筛选和检索 ——

/**
 * 一排带计数的类型 chip（点了按类型筛，再点取消）和关键字检索框。两样可以叠加。
 * [query] 是框里正在打的字，去抖之后才交给 ViewModel（见 LedgerPage）。
 */
@Composable
fun LedgerFilterBar(
    stats: LedgerStats?,
    filter: LedgerFilter,
    onType: (String?) -> Unit,
    query: String,
    onQuery: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val counts: Map<String, Long> = stats?.byType?.associate { it.entryType to it.count.toLong() } ?: emptyMap()
    // 以后内核多出来的类型也列上（排最后），不至于筛不到
    val types = LEDGER_FILTER_TYPES + counts.keys.filter { it !in LEDGER_FILTER_TYPES }.sorted()
    Column(modifier, verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).testTag("ledger_filters"),
            horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s),
        ) {
            SoulChip(
                if (stats != null) "全部 ${stats.total}" else "全部",
                selected = filter.entryType == null,
                onClick = { onType(null) },
                modifier = Modifier.testTag("ledger_filter_all"),
            )
            types.forEach { type ->
                val n = counts[type] ?: 0L
                val open = when (type) {
                    "promise" -> stats?.openPromises
                    "shelved" -> stats?.openShelved
                    else -> null
                }
                val selected = filter.entryType == type
                SoulChip(
                    "${ledgerTypeLabel(type)} $n" + (open?.let { " · 未结 $it" } ?: ""),
                    selected = selected,
                    onClick = { onType(if (selected) null else type) },
                    enabled = selected || n > 0L,
                    modifier = Modifier.testTag("ledger_filter_$type"),
                )
            }
        }
        if (filter.entryType == "promise" || filter.entryType == "shelved") {
            Text(
                "内核只给未结的数量，分不出是哪几条没结：这里列的是这一类的全部条目。",
                style = Soul.type.micro,
                modifier = Modifier.testTag("ledger_filter_note"),
            )
        }
        OutlinedTextField(
            value = query,
            onValueChange = onQuery,
            singleLine = true,
            label = { Text("检索") },
            placeholder = { Text("正文、感受、引用、写入者，不分大小写", maxLines = 1, overflow = TextOverflow.Ellipsis) },
            leadingIcon = { Icon(SoulIcons.Search, contentDescription = null) },
            trailingIcon = if (query.isEmpty()) {
                null
            } else {
                { TextButton(onClick = { onQuery("") }, modifier = Modifier.testTag("ledger_search_clear")) { Text("清空") } }
            },
            modifier = Modifier.fillMaxWidth().testTag("ledger_search"),
        )
    }
}

// —— 写入者 ——

fun writerLabel(w: LedgerWriter): String = "会话「${w.title}」" + if (w.isLead) "（当前主导）" else ""

/** 以哪个会话的身份写：默认是最近活动的会话（列表第一个），可以改。没有会话时提示先去开一个。 */
@Composable
fun WriterPicker(writers: List<LedgerWriter>, current: LedgerWriter?, onPick: (String) -> Unit, modifier: Modifier = Modifier) {
    if (current == null) {
        Text("还没有会话：先去对话页开一个", style = MaterialTheme.typography.labelSmall, modifier = modifier)
        return
    }
    var open by remember { mutableStateOf(false) }
    Row(modifier, verticalAlignment = Alignment.CenterVertically) {
        Text("写入者：", style = MaterialTheme.typography.labelSmall)
        Box {
            SoulChip(writerLabel(current) + " ▾", selected = false, onClick = { open = true }, modifier = Modifier.widthIn(max = 280.dp).testTag("ledger_writer"))
            DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                writers.forEachIndexed { i, w ->
                    val marks = listOfNotNull(if (i == 0) "最近活动" else null, if (w.isLead) "当前主导" else null)
                    DropdownMenuItem(
                        text = {
                            Text(
                                "会话「${w.title}」" + if (marks.isEmpty()) "" else "（${marks.joinToString("，")}）",
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        },
                        onClick = {
                            onPick(w.sessionId)
                            open = false
                        },
                        modifier = Modifier.testTag("ledger_writer_${w.sessionId}"),
                    )
                }
            }
        }
    }
}

/**
 * 写承诺前的提醒：闸门只放当前主导的会话写承诺（MO_NO_LEAD / MO_NOT_CURRENT_LEAD）。
 * 只是提醒，「追加」照样能点，拦不拦由引擎定。[hasLead] 为 null 表示统计还没读到，先不说。
 */
@Composable
fun PromiseWriterCheck(writers: List<LedgerWriter>, current: LedgerWriter?, hasLead: Boolean?, onPick: (String) -> Unit) {
    if (current == null || current.isLead) return
    val style = MaterialTheme.typography.bodySmall.copy(color = Soul.palette.warn)
    val lead = writers.firstOrNull { it.isLead }
    when {
        lead != null -> Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.testTag("ledger_promise_writer")) {
            Text("「${current.title}」不是当前主导，写承诺会被拦下。", style = style, modifier = Modifier.weight(1f))
            TextButton(onClick = { onPick(lead.sessionId) }, modifier = Modifier.testTag("ledger_writer_use_lead")) {
                Text("改用「${lead.title}」", maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        hasLead == false -> Text("现在还没有主导：先写一条「主导」（lead），承诺才写得进去。", style = style, modifier = Modifier.testTag("ledger_promise_writer"))
        hasLead == true -> Text("当前主导的会话不在活动会话里（可能已归档），从这里写承诺会被拦下。", style = style, modifier = Modifier.testTag("ledger_promise_writer"))
        else -> Unit
    }
}

// —— 一行 ——

/**
 * 账本的一行。[writerTitle] 是写入者对应的本机活动会话名（找不到就显示账本里记的 8 位短号）；
 * [isCurrentLead] 为真时标「当前主导」。
 */
@Composable
fun LedgerRow(
    e: LedgerEntryView,
    ledgerName: String,
    writerTitle: String?,
    isCurrentLead: Boolean,
    onOpenRef: ((String) -> Unit)?,
) {
    val p = Soul.palette
    Column(
        Modifier.fillMaxWidth().padding(horizontal = SoulSpacing.gutter, vertical = SoulSpacing.s).testTag("ledger_row_${e.rowId}"),
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Text(
            "#${e.rowId} · ${ledgerTypeLabel(e.entryType)} · ${e.t}" +
                // 来源标记（UI-CONTRACT §1.15）：从电脑同步进来的写「来自 <电脑名>」和电脑端原始行号，不当成本机自己写的
                (if (e.imported) " · " + (e.origin ?: "导入") + (e.legacyLine?.let { "（电脑端第 $it 行）" } ?: "") else "") +
                (if (e.byUser) " · 人签" else "") +
                // 关键字也匹配写入者，所以写出来，免得搜到了却看不出为什么
                " · 写入者 " + (writerTitle?.let { "「$it」" } ?: e.by),
            style = MaterialTheme.typography.labelSmall,
        )
        if (isCurrentLead) SemanticBadge("当前主导", p.accentPrimary, Modifier.testTag("ledger_row_current_lead"))
        LedgerBodyText(e.text, onOpenRef)
        e.feel?.takeIf { it.isNotBlank() }?.let {
            Text(
                "感受：$it",
                style = MaterialTheme.typography.bodySmall.copy(fontStyle = FontStyle.Italic, color = p.textSecondary),
                modifier = Modifier.testTag("ledger_row_feel"),
            )
        }
        e.ledgerRef?.let { r ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("引用：", style = MaterialTheme.typography.labelSmall)
                RefTag(r, displayRef(r, ledgerName), onOpenRef)
            }
        }
    }
}
