package dev.agentsoul.mobile.ui.usage

import android.app.Application
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.core.RequestEvent
import dev.agentsoul.mobile.core.RequestQuery
import dev.agentsoul.mobile.core.UsageGroup
import dev.agentsoul.mobile.core.UsageOverview
import dev.agentsoul.mobile.core.UsageRange
import dev.agentsoul.mobile.core.UsageRow
import dev.agentsoul.mobile.core.UsageTotals
import dev.agentsoul.mobile.ui.EngineVm
import dev.agentsoul.mobile.ui.ErrorLine
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.Hairline
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import java.time.LocalDate
import java.time.temporal.ChronoUnit
import java.util.concurrent.atomic.AtomicInteger

/** 请求明细每页多少条（契约 `RequestQuery.limit` ≤ 500）。 */
private const val EVENTS_PAGE = 100

/** 分组列表默认先列多少行，多了点「全部」。 */
private const val ROWS_PREVIEW = 20

/** 一次概览的结果，连同它对应的区间和分组一起存：页签切得快时，界面不会拿旧数据配新标题。 */
data class OverviewShown(
    val preset: UsagePreset,
    val group: UsageGroup,
    val since: LocalDate,
    val until: LocalDate,
    val data: UsageOverview,
)

class UsageVm(app: Application) : EngineVm(app) {
    private val _preset = MutableStateFlow(UsagePreset.LAST_7)
    val preset: StateFlow<UsagePreset> = _preset.asStateFlow()
    private val _group = MutableStateFlow(UsageGroup.DAY)
    val group: StateFlow<UsageGroup> = _group.asStateFlow()
    private val _overview = MutableStateFlow<OverviewShown?>(null)
    val overview: StateFlow<OverviewShown?> = _overview.asStateFlow()

    private val _events = MutableStateFlow<List<RequestEvent>>(emptyList())
    val events: StateFlow<List<RequestEvent>> = _events.asStateFlow()
    private val _failedOnly = MutableStateFlow(false)
    val failedOnly: StateFlow<Boolean> = _failedOnly.asStateFlow()
    private val _eventsEnd = MutableStateFlow(false)
    /** 再往前已经没有了。 */
    val eventsEnd: StateFlow<Boolean> = _eventsEnd.asStateFlow()
    private val _eventsLoading = MutableStateFlow(false)
    val eventsLoading: StateFlow<Boolean> = _eventsLoading.asStateFlow()

    // 每发一次请求加一；结果回来时号码对不上就丢掉（用户已经切到别的区间或开关了）
    private val overviewSeq = AtomicInteger(0)
    private val eventsSeq = AtomicInteger(0)

    init {
        // 引擎重开（换了数据根）：用量记录跟着数据根走，汇总和明细都重取
        onEngineRestart {
            loadOverview()
            reloadEvents()
        }
    }

    fun setPreset(p: UsagePreset) {
        _preset.value = p
        loadOverview()
    }

    fun setGroup(g: UsageGroup) {
        _group.value = g
        loadOverview()
    }

    fun loadOverview() {
        val seq = overviewSeq.incrementAndGet()
        val preset = _preset.value
        val group = _group.value
        val (since, until) = preset.span(LocalDate.now())
        io { e ->
            val o = e.usageOverview(UsageRange(since = since.toString(), until = until.toString(), groupBy = group))
            if (seq == overviewSeq.get()) _overview.value = OverviewShown(preset, group, since, until, o)
        }
    }

    fun setFailedOnly(on: Boolean) {
        _failedOnly.value = on
        reloadEvents()
    }

    /** 从最新的一条重新取。 */
    fun reloadEvents() {
        eventsSeq.incrementAndGet()
        _events.value = emptyList()
        _eventsEnd.value = false
        _eventsLoading.value = false
        loadMoreEvents()
    }

    /** 再往前取一页：`before` 填已经拿到的最早一条的时间。 */
    fun loadMoreEvents() {
        if (_eventsLoading.value || _eventsEnd.value) return
        _eventsLoading.value = true
        val seq = eventsSeq.get()
        val before = _events.value.lastOrNull()?.t
        val failed = _failedOnly.value
        io { e ->
            try {
                val page = e.requestEvents(
                    RequestQuery(limit = EVENTS_PAGE.toUInt(), sessionId = null, failedOnly = failed, before = before),
                )
                if (seq == eventsSeq.get()) {
                    // 边界上同一时刻的请求可能两页都带上，去一下重
                    _events.value = (_events.value + page).distinct()
                    if (page.size < EVENTS_PAGE) _eventsEnd.value = true
                }
            } finally {
                if (seq == eventsSeq.get()) _eventsLoading.value = false
            }
        }
    }
}

/**
 * 设置 → 用量与花费（完整性审计 E35，UI-CONTRACT §1.17 D）。电脑端 powertools 的手机精简版：
 * 区间预设、分组页签、KPI、按天的柱状图、分组列表，再加最近的请求明细。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun UsageScreen(onOpenPricing: () -> Unit = {}, vm: UsageVm = viewModel()) {
    val preset by vm.preset.collectAsStateWithLifecycle()
    val group by vm.group.collectAsStateWithLifecycle()
    val shown by vm.overview.collectAsStateWithLifecycle()
    val events by vm.events.collectAsStateWithLifecycle()
    val failedOnly by vm.failedOnly.collectAsStateWithLifecycle()
    val eventsEnd by vm.eventsEnd.collectAsStateWithLifecycle()
    val eventsLoading by vm.eventsLoading.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    // 每次进来都重读概览（从价格页回来，花费可能变了）；明细已经有了就不重取，免得翻过的页丢掉
    LaunchedEffect(Unit) {
        vm.loadOverview()
        if (vm.events.value.isEmpty()) vm.reloadEvents()
    }
    val list = rememberLazyListState()
    // 翻到底自动取下一页
    LaunchedEffect(list) {
        snapshotFlow { list.layoutInfo.visibleItemsInfo.lastOrNull()?.index to list.layoutInfo.totalItemsCount }
            .distinctUntilChanged()
            .collect { (last, total) -> if (last != null && total > 0 && last >= total - 3) vm.loadMoreEvents() }
    }
    val p = Soul.palette
    LazyColumn(
        Modifier.fillMaxSize().testTag("usage_page"),
        state = list,
        contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = SoulSpacing.gutter, vertical = SoulSpacing.m),
        verticalArrangement = Arrangement.spacedBy(SoulSpacing.m),
    ) {
        item(key = "filters") {
            SoulCard(Modifier.fillMaxWidth()) {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s), verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
                    UsagePreset.entries.forEach { pr ->
                        SoulChip(pr.label, selected = preset == pr, onClick = { vm.setPreset(pr) }, modifier = Modifier.testTag("usage_range_${pr.name}"))
                    }
                }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s), verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
                    GROUP_TABS.forEach { (g, label) ->
                        SoulChip(
                            label,
                            selected = group == g,
                            onClick = { vm.setGroup(g) },
                            accent = p.accentSecondary,
                            modifier = Modifier.testTag("usage_group_${g.name}"),
                        )
                    }
                }
                TextButton(onClick = onOpenPricing, modifier = Modifier.testTag("usage_open_pricing")) { Text("模型价格表") }
            }
        }
        item(key = "error") { ErrorLine(err) { vm.dismissError() } }
        item(key = "overview") {
            val s = shown
            if (s == null) {
                Row(Modifier.fillMaxWidth().padding(SoulSpacing.l), horizontalArrangement = Arrangement.Center) { CircularProgressIndicator() }
            } else {
                OverviewCard(s, onOpenPricing)
            }
        }
        shown?.let { s ->
            if (s.group == UsageGroup.DAY && s.data.totals.requests.toLong() > 0) {
                item(key = "chart") { DailyChartCard(s) }
            }
            item(key = "rows") { RowsCard(s) }
        }
        item(key = "events_head") {
            SoulCard(Modifier.fillMaxWidth()) {
                CardTitle("请求明细") {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("只看失败", style = Soul.type.caption)
                        Switch(
                            checked = failedOnly,
                            onCheckedChange = { vm.setFailedOnly(it) },
                            modifier = Modifier.padding(start = SoulSpacing.s).testTag("usage_failed_only"),
                        )
                    }
                }
                Text("最近的在上面，一页 $EVENTS_PAGE 条，往下翻接着取更早的。只记用量，不记提示词和回复正文。", style = Soul.type.caption)
            }
        }
        // 明细本身不带币种：概览有统一币种时借它的符号，没有就只写数
        items(events) { ev -> EventRow(ev, shown?.data?.currency ?: "") }
        item(key = "events_foot") {
            Row(Modifier.fillMaxWidth().padding(vertical = SoulSpacing.s), horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
                when {
                    eventsLoading -> CircularProgressIndicator(Modifier.testTag("usage_events_loading"))
                    eventsEnd && events.isEmpty() -> Text(if (failedOnly) "没有失败的请求。" else "还没有请求记录。", style = Soul.type.caption)
                    eventsEnd -> Text("再往前没有了。", style = Soul.type.caption)
                    else -> OutlinedButton(onClick = { vm.loadMoreEvents() }, modifier = Modifier.testTag("usage_events_more")) { Text("取更早的") }
                }
            }
        }
    }
}

/** 一格 KPI：小字标题 + 数。 */
@Composable
private fun Kpi(label: String, value: String, modifier: Modifier = Modifier, tag: String? = null) {
    Column(modifier.let { if (tag != null) it.testTag(tag) else it }) {
        Text(label, style = Soul.type.micro)
        Text(value, style = Soul.type.subtitle, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun OverviewCard(s: OverviewShown, onOpenPricing: () -> Unit) {
    val p = Soul.palette
    val t = s.data.totals
    val cur = s.data.currency
    SoulCard(Modifier.fillMaxWidth().testTag("usage_overview"), accentBar = p.accentPrimary) {
        CardTitle(s.preset.label) {
            Text(if (s.since == s.until) s.since.toString() else "${s.since} 至 ${s.until}", style = Soul.type.micro)
        }
        val failures = t.failures.toLong()
        val requests = t.requests.toLong()
        val kpis = listOf(
            Triple("请求", requests.toString(), "usage_kpi_requests"),
            Triple("失败", if (requests > 0 && failures > 0) "$failures（${failures * 100 / requests}%）" else failures.toString(), "usage_kpi_failures"),
            Triple("输入 token", fmtTokens(t.promptTokens.toLong()), "usage_kpi_prompt"),
            Triple("输出 token", fmtTokens(t.completionTokens.toLong()), "usage_kpi_completion"),
            Triple("缓存命中", fmtTokens(t.cachedTokens.toLong()), "usage_kpi_cached"),
            Triple("缓存写入", fmtTokens(t.cacheWriteTokens.toLong()), "usage_kpi_cache_write"),
            Triple("思考 token", fmtTokens(t.reasoningTokens.toLong()), "usage_kpi_reasoning"),
            Triple("花费", fmtMoney(t.cost, cur), "usage_kpi_cost"),
        )
        kpis.chunked(2).forEach { pair ->
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
                pair.forEach { (label, value, tag) -> Kpi(label, value, Modifier.weight(1f), tag) }
                if (pair.size == 1) Column(Modifier.weight(1f)) {}
            }
        }
        if (cur == null && requests > 0) {
            Text("花费显示「—」：这段时间没有价目，或者混了不同币种，没法加在一起。", style = Soul.type.caption)
        }
        val unpriced = s.data.unpricedRequests.toLong()
        if (unpriced > 0) {
            Hairline()
            Text(
                "有 $unpriced 次请求没有价目，花费没算进去，去价格页补。",
                style = Soul.type.caption.copy(color = p.warn),
                modifier = Modifier.testTag("usage_unpriced"),
            )
            OutlinedButton(onClick = onOpenPricing, modifier = Modifier.testTag("usage_unpriced_go")) { Text("去价格页") }
        }
    }
}

/** 柱子的高度按哪一项算。 */
private enum class ChartMetric(val label: String) { TOKENS("Token"), REQUESTS("请求"), COST("花费") }

/** 图上的一天：横轴短标签、点开时的完整日期、当天的合计（没有请求为 null）。 */
private data class DayPoint(val short: String, val full: String, val totals: UsageTotals?)

/** 按天的行补齐成连续的日子（没请求的天画空位）；key 不是日期时就按 key 排一下原样画。 */
private fun dayPoints(rows: List<UsageRow>, since: LocalDate, until: LocalDate): List<DayPoint> {
    val parsed = rows.map { r -> (try { LocalDate.parse(r.key.take(10)) } catch (e: Exception) { null }) to r }
    if (parsed.all { it.first != null }) {
        val byDay = parsed.associate { (d, r) -> d!! to r.totals }
        val days = ChronoUnit.DAYS.between(since, until).toInt().coerceIn(0, 366)
        return (0..days).map { i ->
            val d = since.plusDays(i.toLong())
            DayPoint(d.format(DAY_FMT), d.toString(), byDay[d])
        }
    }
    return rows.sortedBy { it.key }.map { DayPoint(it.label, it.label, it.totals) }
}

/** 一天的数写成一行。 */
private fun describeTotals(t: UsageTotals?, currency: String?): String {
    if (t == null || t.requests.toLong() == 0L) return "没有请求"
    return "请求 ${t.requests} · 输入 ${fmtTokens(t.promptTokens.toLong())} · 输出 ${fmtTokens(t.completionTokens.toLong())} · 花费 ${fmtMoney(t.cost, currency)}"
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun DailyChartCard(s: OverviewShown) {
    val p = Soul.palette
    val cur = s.data.currency
    val points = remember(s) { dayPoints(s.data.rows, s.since, s.until) }
    var metricName by rememberSaveable { mutableStateOf(ChartMetric.TOKENS.name) }
    // 没有统一币种时不能按花费画
    val metric = ChartMetric.valueOf(metricName).let { if (it == ChartMetric.COST && cur == null) ChartMetric.TOKENS else it }
    var selected by remember(points) { mutableStateOf<Int?>(null) }
    val values = remember(points, metric) {
        points.map { pt ->
            val t = pt.totals
            when (metric) {
                ChartMetric.TOKENS -> t?.tokens()?.toDouble() ?: 0.0
                ChartMetric.REQUESTS -> t?.requests?.toDouble() ?: 0.0
                ChartMetric.COST -> t?.cost ?: 0.0
            }
        }
    }
    val max = values.maxOrNull() ?: 0.0
    fun fmtValue(v: Double): String = when (metric) {
        ChartMetric.TOKENS -> fmtTokens(v.toLong()) + " token"
        ChartMetric.REQUESTS -> "${v.toLong()} 次"
        ChartMetric.COST -> fmtMoney(v, cur)
    }
    SoulCard(Modifier.fillMaxWidth()) {
        CardTitle("每天") {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.xs)) {
                ChartMetric.entries.filter { it != ChartMetric.COST || cur != null }.forEach { m ->
                    SoulChip(m.label, selected = metric == m, onClick = { metricName = m.name }, modifier = Modifier.testTag("usage_chart_metric_${m.name}"))
                }
            }
        }
        val info = selected?.let { i -> points.getOrNull(i) }?.let { pt -> "${pt.full}：${describeTotals(pt.totals, cur)}" }
            ?: "最高一天 ${fmtValue(max)}。点一根柱子看那天的数。"
        Text(info, style = Soul.type.caption, modifier = Modifier.testTag("usage_chart_info"))
        val bar = p.accentPrimary
        val dim = p.accentPrimary.copy(alpha = 0.38f)
        val base = p.hairline
        Canvas(
            Modifier
                .fillMaxWidth()
                .height(140.dp)
                .testTag("usage_chart")
                .semantics { contentDescription = "每天的${metric.label}柱状图，共 ${points.size} 天，最高一天 ${fmtValue(max)}" }
                .pointerInput(points) {
                    detectTapGestures { o ->
                        val n = points.size
                        if (n > 0) {
                            val i = (o.x / (size.width.toFloat() / n)).toInt().coerceIn(0, n - 1)
                            selected = if (selected == i) null else i
                        }
                    }
                },
        ) {
            val n = values.size
            if (n == 0) return@Canvas
            val h = size.height
            val slot = size.width / n
            val gap = 2.dp.toPx()
            val w = (slot - gap).coerceIn(1f, 28.dp.toPx())
            val r = minOf(3.dp.toPx(), w / 2f)
            // 基线
            drawLine(base, Offset(0f, h - 0.5f), Offset(size.width, h - 0.5f), strokeWidth = 1.dp.toPx())
            if (max <= 0.0) return@Canvas
            val top = 4.dp.toPx()
            values.forEachIndexed { i, v ->
                if (v <= 0.0) return@forEachIndexed
                val bh = ((v / max) * (h - top)).toFloat().coerceAtLeast(2.dp.toPx())
                val x = i * slot + (slot - w) / 2f
                // 只有顶上两个角是圆的，底边贴着基线
                val path = Path().apply {
                    addRoundRect(
                        RoundRect(
                            Rect(x, h - bh, x + w, h),
                            topLeft = CornerRadius(r, r),
                            topRight = CornerRadius(r, r),
                            bottomRight = CornerRadius.Zero,
                            bottomLeft = CornerRadius.Zero,
                        ),
                    )
                }
                drawPath(path, if (selected == null || selected == i) bar else dim)
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            points.firstOrNull()?.let { Text(it.short, style = Soul.type.micro) }
            if (points.size > 1) Text(points.last().short, style = Soul.type.micro)
        }
    }
}

/** 分组列表：每行 label 加各项数。按天时最近的在上面。 */
@Composable
private fun RowsCard(s: OverviewShown) {
    val cur = s.data.currency
    var showAll by rememberSaveable(s.group, s.preset) { mutableStateOf(false) }
    val rows = remember(s) { if (s.group == UsageGroup.DAY) s.data.rows.sortedByDescending { it.key } else s.data.rows }
    val title = GROUP_TABS.firstOrNull { it.first == s.group }?.second ?: ""
    SoulCard(Modifier.fillMaxWidth().testTag("usage_rows")) {
        CardTitle(if (s.group == UsageGroup.DAY) "逐日明细" else "按$title")
        if (rows.isEmpty()) {
            Text("这段时间没有请求。", style = Soul.type.caption)
        }
        (if (showAll) rows else rows.take(ROWS_PREVIEW)).forEachIndexed { i, r ->
            if (i > 0) Hairline()
            val name = if (s.group == UsageGroup.ORIGIN) originKeyLabel(r.key, r.label) else r.label.ifBlank { r.key }
            val t = r.totals
            Column(Modifier.fillMaxWidth().testTag("usage_row")) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(name, style = Soul.type.body.copy(fontWeight = FontWeight.Medium), maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                    Text(fmtMoney(t.cost, cur), style = Soul.type.body)
                }
                Text(
                    "请求 ${t.requests}" + (if (t.failures.toLong() > 0) " · 失败 ${t.failures}" else "") +
                        " · 输入 ${fmtTokens(t.promptTokens.toLong())} · 输出 ${fmtTokens(t.completionTokens.toLong())}" +
                        " · 缓存命中 ${fmtTokens(t.cachedTokens.toLong())}" +
                        (if (t.cacheWriteTokens.toLong() > 0) " · 缓存写入 ${fmtTokens(t.cacheWriteTokens.toLong())}" else "") +
                        (if (t.reasoningTokens.toLong() > 0) " · 思考 ${fmtTokens(t.reasoningTokens.toLong())}" else ""),
                    style = Soul.type.caption,
                )
            }
        }
        if (rows.size > ROWS_PREVIEW) {
            TextButton(onClick = { showAll = !showAll }, modifier = Modifier.testTag("usage_rows_all")) {
                Text(if (showAll) "收起" else "全部 ${rows.size} 行")
            }
        }
    }
}

/** 请求明细的一条：时间、发起方、模型、token、耗时、成败、错误码、花费。 */
@Composable
private fun EventRow(ev: RequestEvent, currency: String) {
    val p = Soul.palette
    val ok = ev.ok
    SoulCard(Modifier.fillMaxWidth().testTag("usage_event"), accentBar = if (ok) null else p.err, padding = SoulSpacing.itemX) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
            Text(fmtTime(ev.t), style = Soul.type.caption)
            SemanticBadge(originLabel(ev.origin), p.accentSecondary)
            Text(
                ev.model.ifBlank { "—" },
                style = Soul.type.body.copy(fontWeight = FontWeight.Medium),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            val code = ev.errorCode
            SemanticBadge(if (ok) "成功" else "失败" + (code?.let { " · $it" } ?: ""), if (ok) p.ok else p.err)
        }
        Text(
            (if (ev.provider.isNotBlank()) ev.provider + " · " else "") +
                "输入 ${fmtTokens(ev.promptTokens.toLong())} · 输出 ${fmtTokens(ev.completionTokens.toLong())}" +
                (if (ev.cachedTokens.toLong() > 0) " · 缓存命中 ${fmtTokens(ev.cachedTokens.toLong())}" else "") +
                (if (ev.cacheWriteTokens.toLong() > 0) " · 缓存写入 ${fmtTokens(ev.cacheWriteTokens.toLong())}" else "") +
                (if (ev.reasoningTokens.toLong() > 0) " · 思考 ${fmtTokens(ev.reasoningTokens.toLong())}" else "") +
                " · ${fmtLatency(ev.latencyMs.toLong())}" +
                " · 花费 ${fmtMoney(ev.cost, currency)}",
            style = Soul.type.caption,
        )
    }
}
