package dev.agentsoul.mobile.ui.echo

import android.app.Application
import android.os.SystemClock
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.core.EchoHit
import dev.agentsoul.mobile.core.EchoQuery
import dev.agentsoul.mobile.core.EchoResult
import dev.agentsoul.mobile.core.EchoSurface
import dev.agentsoul.mobile.core.SearchMode
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.ui.DEFAULT_LEDGER_NAME
import dev.agentsoul.mobile.ui.EngineVm
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.components.SoulIcons
import dev.agentsoul.mobile.ui.describe
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import java.util.Locale

/** 一次默认取多少条（契约默认 50）。 */
private const val DEFAULT_LIMIT: UInt = 50u

/** 「多取一些」时取多少条（契约上限 200）。 */
private const val MAX_LIMIT: UInt = 200u

/** 时间范围：只管会话和账本，书房没有时间，不受影响。 */
enum class EchoRange(val label: String, val days: Long?) {
    ANY("不限时间", null),
    WEEK("最近 7 天", 7),
    MONTH("最近 30 天", 30),
}

/** 检索条件（关键词以外的部分）。[surfaces] 为空表示三个面都查。 */
data class EchoForm(
    val surfaces: Set<EchoSurface> = emptySet(),
    val mode: SearchMode = SearchMode.ALL,
    val range: EchoRange = EchoRange.ANY,
    /** 只查当前会话（宿主页面给了当前会话才有这一项）。 */
    val onlySession: Boolean = false,
    /** 也查注入面（续接、继续执行、自主唤醒、系统注入块），FFI 20 §1.20 C；默认不查。 */
    val includeInjected: Boolean = false,
    /** 也查二手转录（跨会话群聊、私聊的合帧转录）；默认不查。 */
    val includeTranscripts: Boolean = false,
)

/** 发出去的一次检索：关键词、条件、限定的会话、条数。重试、换条件重查都从它来。 */
data class EchoRequest(val text: String, val form: EchoForm, val sessionId: String?, val limit: UInt)

/** 检索区的状态。 */
data class EchoSearchUi(
    val running: Boolean = false,
    val request: EchoRequest? = null,
    val result: EchoResult? = null,
    /** 界面自己量的耗时：从发出请求到拿到结果，毫秒。 */
    val elapsedMs: Long? = null,
    /** 失败时给人看的一句话；有它就显示失败卡。 */
    val failure: String? = null,
)

/** 检索失败的说法。 */
private fun searchFailure(e: Throwable): String = when (e) {
    is SoulException.Invalid -> "检索条件不对（${e.field}）：${e.detail}"
    is SoulException -> describe(e)
    else -> "出错了：${e.message ?: e.javaClass.simpleName}"
}

private fun EchoRequest.toQuery(): EchoQuery = EchoQuery(
    query = text,
    surfaces = form.surfaces.sortedBy { it.ordinal },
    sessionId = sessionId,
    mode = form.mode,
    since = form.range.days?.let(::sinceDaysAgo),
    until = null,
    kinds = emptyList(),
    limit = limit,
    fresh = true,
    // 白盒归因（U-20，§1.19 B）：每条命中带上 explain，「为什么命中」抽屉用
    explain = true,
    // 内容面（FFI 20 §1.20 C）：高级里的两个勾选项
    includeInjected = form.includeInjected,
    includeTranscripts = form.includeTranscripts,
)

/**
 * ECHO 检索（UI-CONTRACT §1.17 A 的 `echoSearch`）。引擎在 IO 线程上调用；新的检索发出时取消上一条。
 * 失败不弹窗，归到 [EchoSearchUi.failure]，界面给失败卡和「重试」。
 */
class EchoSearchVm(app: Application) : EngineVm(app) {
    /** 输入框里的字。放在 ViewModel 里：切到别的页签再回来还在。 */
    var text by mutableStateOf("")

    private val _form = MutableStateFlow(EchoForm())
    val form: StateFlow<EchoForm> = _form.asStateFlow()

    private val _ui = MutableStateFlow(EchoSearchUi())
    val ui: StateFlow<EchoSearchUi> = _ui.asStateFlow()

    private var job: Job? = null

    init {
        // 引擎重开（换了数据根）：旧结果的门牌可能已经不在了，按原条件重查一遍
        onEngineRestart { retry() }
    }

    private fun sessionFor(form: EchoForm, currentSessionId: String?): String? = if (form.onlySession) currentSessionId else null

    /** 用输入框里的字查。 */
    fun search(currentSessionId: String?) {
        val q = text.trim()
        if (q.isEmpty()) return
        val f = _form.value
        launchSearch(EchoRequest(q, f, sessionFor(f, currentSessionId), DEFAULT_LIMIT))
    }

    /** 改条件；已经查过的话，用上次的关键词按新条件重查。 */
    fun updateForm(currentSessionId: String?, change: (EchoForm) -> EchoForm) {
        _form.update(change)
        val last = _ui.value.request ?: return
        val f = _form.value
        launchSearch(EchoRequest(last.text, f, sessionFor(f, currentSessionId), DEFAULT_LIMIT))
    }

    fun retry() {
        _ui.value.request?.let { launchSearch(it) }
    }

    /** 手动隔离一条（FFI 21 §1.21 A，手机独有）：以后检索、主动想起、模型查资料都不再用它；隔离后重查一遍。 */
    fun quarantine(ptr: String) = io { e ->
        val r = e.hygieneQuarantine(listOf(ptr), null)
        dev.agentsoul.mobile.ui.components.Toasts.show(if (r.added > 0u) "这条不再用了，到「记忆 → 整理」能恢复" else "这条早就隔离过了")
        retry()
    }

    /** 结果条数到顶时多取一些（最多 200 条）。 */
    fun more() {
        _ui.value.request?.let { launchSearch(it.copy(limit = MAX_LIMIT)) }
    }

    private fun launchSearch(req: EchoRequest) {
        job?.cancel()
        _ui.update { it.copy(running = true, request = req, failure = null) }
        job = viewModelScope.launch(Dispatchers.IO) {
            val next = try {
                val engine = holder.engine()
                val started = SystemClock.elapsedRealtime()
                val r = engine.echoSearch(req.toQuery())
                EchoSearchUi(request = req, result = r, elapsedMs = SystemClock.elapsedRealtime() - started)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                EchoSearchUi(request = req, failure = searchFailure(e))
            }
            // 只认最新发出的那一次：旧请求晚回来不盖掉新的
            _ui.update { cur -> if (cur.request == req) next else cur }
        }
    }
}

/**
 * ECHO 检索区：关键词、查哪些面、全部词命中还是部分命中、时间范围，可选只查当前会话。
 * 结果点开是门牌原文抽屉（[EchoOpenSheet]）。电脑端的星图、HMM、向量检索手机上不做。
 *
 * @param currentSessionId 宿主页面的当前会话；给了才出现「只查当前会话」。记忆页拿不到当前会话，传 null。
 * @param onOpenSession 抽屉里「到对话里看」：跳到对话页的这个会话（seq 是门牌指的那一帧，可能为 null）。为 null 时不显示这个按钮。
 * @param onOpenLedgerRow 抽屉里「到账本看」：跳到账本的这一行。为 null 时不显示这个按钮。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun EchoSearchPanel(
    modifier: Modifier = Modifier,
    ledgerName: String = DEFAULT_LEDGER_NAME,
    currentSessionId: String? = null,
    currentSessionTitle: String? = null,
    onOpenSession: ((sessionId: String, seq: ULong?) -> Unit)? = null,
    onOpenLedgerRow: ((row: ULong) -> Unit)? = null,
    vm: EchoSearchVm = viewModel(),
) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val form by vm.form.collectAsStateWithLifecycle()
    // 点开的门牌和它的标题（会话标题等，抽屉里显示用）
    var openPtr by rememberSaveable { mutableStateOf<String?>(null) }
    var openTitle by rememberSaveable { mutableStateOf<String?>(null) }
    val keyboard = LocalSoftwareKeyboardController.current
    val go = {
        keyboard?.hide()
        vm.search(currentSessionId)
    }
    val change: ((EchoForm) -> EchoForm) -> Unit = { vm.updateForm(currentSessionId, it) }
    val p = Soul.palette
    val hits = ui.result?.hits.orEmpty()
    val req = ui.request

    LazyColumn(
        modifier.fillMaxSize().testTag("echo_page"),
        contentPadding = PaddingValues(SoulSpacing.gutter),
        verticalArrangement = Arrangement.spacedBy(SoulSpacing.gutter),
    ) {
        item(key = "form") {
            SoulCard(Modifier.fillMaxWidth()) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
                    OutlinedTextField(
                        value = vm.text,
                        onValueChange = { vm.text = it },
                        placeholder = { Text("查会话、账本、书房里说过的话") },
                        singleLine = true,
                        leadingIcon = { Icon(SoulIcons.Search, contentDescription = null) },
                        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                        keyboardActions = KeyboardActions(onSearch = { go() }),
                        modifier = Modifier.weight(1f).testTag("echo_query"),
                    )
                    // 查的时候也能再点：新的一次会取消上一次
                    Button(
                        onClick = { go() },
                        enabled = vm.text.isNotBlank(),
                        modifier = Modifier.testTag("echo_search"),
                    ) { Text("检索") }
                }

                val onlySession = form.onlySession && currentSessionId != null
                Text("查哪里", style = Soul.type.caption)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m), verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
                    SoulChip(
                        "全部",
                        selected = form.surfaces.isEmpty(),
                        onClick = { change { it.copy(surfaces = emptySet()) } },
                        enabled = !onlySession,
                        modifier = Modifier.testTag("echo_surface_all"),
                    )
                    listOf(EchoSurface.SESSIONS, EchoSurface.LEDGER, EchoSurface.DOCS).forEach { s ->
                        SoulChip(
                            surfaceLabel(s),
                            selected = s in form.surfaces,
                            onClick = {
                                change { f ->
                                    val now = if (s in f.surfaces) f.surfaces - s else f.surfaces + s
                                    // 三个都选上等于全部
                                    f.copy(surfaces = if (now.size == 3) emptySet() else now)
                                }
                            },
                            enabled = !onlySession,
                            modifier = Modifier.testTag("echo_surface_${s.name.lowercase()}"),
                        )
                    }
                }
                if (currentSessionId != null) {
                    SoulChip(
                        "只查当前会话" + (currentSessionTitle?.let { "：$it" } ?: ""),
                        selected = form.onlySession,
                        onClick = { change { it.copy(onlySession = !it.onlySession) } },
                        modifier = Modifier.testTag("echo_only_session"),
                    )
                    if (onlySession) Text("只查当前会话时，「查哪里」不起作用。", style = Soul.type.micro)
                }

                Text("怎么算命中", style = Soul.type.caption)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m), verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
                    SoulChip(
                        "全部词都命中",
                        selected = form.mode == SearchMode.ALL,
                        onClick = { change { it.copy(mode = SearchMode.ALL) } },
                        modifier = Modifier.testTag("echo_mode_all"),
                    )
                    SoulChip(
                        "部分命中也算",
                        selected = form.mode == SearchMode.ANY,
                        onClick = { change { it.copy(mode = SearchMode.ANY) } },
                        modifier = Modifier.testTag("echo_mode_any"),
                    )
                }

                Text("时间", style = Soul.type.caption)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m), verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
                    EchoRange.entries.forEach { r ->
                        SoulChip(
                            r.label,
                            selected = form.range == r,
                            onClick = { change { it.copy(range = r) } },
                            modifier = Modifier.testTag("echo_range_${r.name.lowercase()}"),
                        )
                    }
                }
                if (form.range != EchoRange.ANY) Text("书房里的文件没有时间，不受时间范围影响。", style = Soul.type.micro)

                // 内容面（FFI 20 §1.20 C）：默认屏蔽注入块和二手转录，免得检索被系统文字、别处转来的聊天淹没
                Text("也查这些", style = Soul.type.caption)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m), verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
                    SoulChip(
                        "系统注入",
                        selected = form.includeInjected,
                        onClick = { change { it.copy(includeInjected = !it.includeInjected) } },
                        modifier = Modifier.testTag("echo_include_injected"),
                    )
                    SoulChip(
                        "二手转录",
                        selected = form.includeTranscripts,
                        onClick = { change { it.copy(includeTranscripts = !it.includeTranscripts) } },
                        modifier = Modifier.testTag("echo_include_transcripts"),
                    )
                }
                Text("系统注入：续接、继续执行、自主唤醒这类不是谁说的话；二手转录：从别的群聊、私聊合帧转进来的记录。默认都不查。", style = Soul.type.micro)
            }
        }

        // 状态：检索中 / 失败卡 / 命中数、耗时、索引规模
        item(key = "status") {
            when {
                ui.failure != null -> SoulCard(Modifier.fillMaxWidth().testTag("echo_failure"), accentBar = p.err) {
                    CardTitle("没查成")
                    Text(ui.failure ?: "", style = Soul.type.body)
                    Text("账本和会话原文都没动，重试不会写任何东西。", style = Soul.type.caption)
                    OutlinedButton(onClick = { vm.retry() }, enabled = !ui.running, modifier = Modifier.testTag("echo_retry")) { Text("重试") }
                }
                ui.running -> Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
                    CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                    Text("正在查「${req?.text.orEmpty()}」…", style = Soul.type.caption)
                }
                ui.result != null -> StatsLine(ui)
                else -> SoulCard(Modifier.fillMaxWidth().testTag("echo_intro"), accentBar = p.accentSecondary) {
                    Text("输入几个关键词，查会话原文、账本和书房。点结果能看门牌指的原文和前后文。", style = Soul.type.body)
                    Text("「全部词都命中」只要每个词都出现的；「部分命中也算」会把沾边的也找出来，结果更多但更杂。", style = Soul.type.caption)
                }
            }
        }

        // 空结果：给几条能直接点的建议
        val result = ui.result
        if (result != null && req != null && hits.isEmpty() && !ui.running && ui.failure == null) {
            item(key = "empty") {
                EmptyCard(req, result.indexedUnits, onRelax = change)
            }
        }

        itemsIndexed(hits, key = { i, h -> "$i|${h.ptr}" }) { i, h ->
            HitCard(i, h, query = req?.text.orEmpty(), ledgerName = ledgerName, onOpen = {
                openTitle = hitTitle(h, ledgerName)
                openPtr = h.ptr
            }, onQuarantine = if (h.surface == EchoSurface.DOCS) null else ({ vm.quarantine(h.ptr) }))
        }

        if (req != null && hits.isNotEmpty() && hits.size.toUInt() >= req.limit && req.limit < MAX_LIMIT && !ui.running) {
            item(key = "more") {
                OutlinedButton(onClick = { vm.more() }, modifier = Modifier.fillMaxWidth().testTag("echo_more")) {
                    Text("只取了前 ${req.limit} 条 · 多取一些（最多 $MAX_LIMIT 条）")
                }
            }
        }
    }

    openPtr?.let { ptr ->
        EchoOpenSheet(
            ptr = ptr,
            onDismiss = {
                openPtr = null
                openTitle = null
            },
            title = openTitle,
            ledgerName = ledgerName,
            onOpenSession = onOpenSession,
            onOpenLedgerRow = onOpenLedgerRow,
        )
    }
}

/** 命中数、耗时、索引规模。 */
@Composable
private fun StatsLine(ui: EchoSearchUi) {
    val r = ui.result ?: return
    val req = ui.request
    val n = r.hits.size
    val capped = req != null && n.toUInt() >= req.limit
    val index = if (r.indexedUnits == 0uL) {
        "索引还是空的"
    } else {
        "索引 ${String.format(Locale.ROOT, "%,d", r.indexedUnits.toLong())} 条" +
            (echoTime(r.indexUpdatedAt)?.let { "（更新于 $it）" } ?: "")
    }
    Text(
        "命中 $n 条" + (if (capped) "（只取了前 ${req.limit} 条）" else "") +
            (ui.elapsedMs?.let { " · 用时 $it 毫秒" } ?: "") + " · " + index,
        style = Soul.type.caption,
        modifier = Modifier.testTag("echo_stats"),
    )
    // 白盒（U-20）：查询里解析出的时间窗；CRAG 裁决（这一版内核恒为 null，有了才显示）
    r.temporal?.let { t ->
        EchoExplainText.temporalWindow(t.startMs, t.endMs, t.phrases)?.let {
            Text(it, style = Soul.type.caption.copy(color = Soul.palette.accentSecondary), modifier = Modifier.testTag("echo_temporal"))
        }
    }
    EchoExplainText.verdictLabel(r.verdict)?.let { v ->
        val p = Soul.palette
        val c = when (r.verdict) {
            "correct" -> p.ok
            "incorrect" -> p.err
            else -> p.warn
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s), modifier = Modifier.testTag("echo_verdict")) {
            SemanticBadge("裁决", c)
            Text(v + (r.verdictReason?.takeIf { it.isNotBlank() }?.let { "：$it" } ?: ""), style = Soul.type.caption)
        }
    }
}

/** 空结果：说清楚可能的原因，给能直接点的放宽办法。 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun EmptyCard(req: EchoRequest, indexedUnits: ULong, onRelax: ((EchoForm) -> EchoForm) -> Unit) {
    val p = Soul.palette
    SoulCard(Modifier.fillMaxWidth().testTag("echo_empty"), accentBar = p.textMuted) {
        CardTitle("没找到「${req.text}」")
        Text("可以换个说法，或者只留一两个最关键的词（中文至少两个字）。", style = Soul.type.body)
        if (indexedUnits == 0uL) {
            Text("索引里还没有内容：刚装好或刚还原时，要等引擎把会话和账本收进索引。最新的几句对话不进索引也能查到。", style = Soul.type.caption)
        }
        // 「全部词都命中」时，中文按两字一组算词，一句话里只要有一组没出现就查不到
        val canAny = req.form.mode == SearchMode.ALL && req.text.count { !it.isWhitespace() } > 2
        val buttons = canAny || req.form.range != EchoRange.ANY || req.form.surfaces.isNotEmpty() || req.sessionId != null
        if (buttons) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m), verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
                if (canAny) {
                    OutlinedButton(onClick = { onRelax { it.copy(mode = SearchMode.ANY) } }, modifier = Modifier.testTag("echo_try_any")) { Text("改成部分命中") }
                }
                if (req.form.range != EchoRange.ANY) {
                    OutlinedButton(onClick = { onRelax { it.copy(range = EchoRange.ANY) } }, modifier = Modifier.testTag("echo_widen_range")) { Text("不限时间") }
                }
                if (req.form.surfaces.isNotEmpty()) {
                    OutlinedButton(onClick = { onRelax { it.copy(surfaces = emptySet()) } }, modifier = Modifier.testTag("echo_all_surfaces")) { Text("三个面都查") }
                }
                if (req.sessionId != null) {
                    OutlinedButton(onClick = { onRelax { it.copy(onlySession = false) } }, modifier = Modifier.testTag("echo_all_sessions")) { Text("查全部会话") }
                }
            }
        }
    }
}

/** 结果的标题：会话标题、账本第几行、书房文件。 */
private fun hitTitle(h: EchoHit, ledgerName: String): String = when (h.surface) {
    EchoSurface.SESSIONS -> h.sessionTitle?.takeIf { it.isNotBlank() } ?: h.sessionId?.let { "会话 ${it.takeLast(10)}" } ?: "会话"
    EchoSurface.LEDGER -> h.row?.let { "$ledgerName 第 $it 行" } ?: ledgerName
    EchoSurface.DOCS -> docOfPtr(h.ptr)?.let { (path, line) -> docDisplayPath(path) + (line?.let { " 第 $it 行" } ?: "") } ?: h.ptr
}

/** 一条命中：面、标题、分值；第几帧、类型、时间；片段（关键词高亮）；归档、来源。点开看原文。 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun HitCard(i: Int, h: EchoHit, query: String, ledgerName: String, onOpen: () -> Unit, onQuarantine: (() -> Unit)? = null) {
    val p = Soul.palette
    val color = surfaceColor(h.surface)
    SoulCard(
        Modifier.fillMaxWidth().testTag("echo_hit_$i"),
        accentBar = if (h.archived) p.textMuted else color,
        onClick = onOpen,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
            SemanticBadge(surfaceLabel(h.surface), color)
            Text(
                hitTitle(h, ledgerName),
                style = Soul.type.body.copy(fontWeight = FontWeight.Medium),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Text("分值 " + String.format(Locale.ROOT, "%.2f", h.score), style = Soul.type.micro)
        }
        val meta = listOfNotNull(
            h.seq?.takeIf { h.surface == EchoSurface.SESSIONS }?.let { "第 $it 帧" },
            h.kind.takeIf { it.isNotBlank() && h.surface != EchoSurface.DOCS }?.let { echoKindLabel(h.surface, it) },
            echoTime(h.t),
        )
        if (meta.isNotEmpty()) Text(meta.joinToString(" · "), style = Soul.type.micro)
        Text(
            highlightSnippet(
                h.snippet,
                // 有归因时按内核切的词高亮（§1.19 B：不要自己再切一遍）
                h.explain?.matchedTermList?.takeIf { it.isNotEmpty() }?.joinToString(" ") ?: query,
                SpanStyle(color = p.textPrimary, background = color.copy(alpha = if (p.isLight) 0.22f else 0.30f), fontWeight = FontWeight.Bold),
            ),
            style = Soul.type.body,
            maxLines = 6,
            overflow = TextOverflow.Ellipsis,
        )
        if (h.archived || h.origin != null || contentClassLabel(h.contentClass) != null) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s), verticalArrangement = Arrangement.spacedBy(SoulSpacing.xs)) {
                if (h.archived) SemanticBadge("已归档", p.warn)
                // 内容面（FFI 20）：开了「也查这些」才会出现
                contentClassLabel(h.contentClass)?.let { SemanticBadge(it, p.info, modifier = Modifier.testTag("echo_class_$i")) }
                // 记忆同步进来的条目：引擎已经写成「来自 <电脑名>」
                h.origin?.let { SemanticBadge(it, p.info) }
            }
        }
        // 白盒归因抽屉（U-20）：为什么命中、各项分数怎么加出来的
        h.explain?.let { e ->
            var why by rememberSaveable("why$i") { mutableStateOf(false) }
            TextButton(onClick = { why = !why }, modifier = Modifier.testTag("echo_why_$i")) { Text(if (why) "收起归因" else "为什么命中") }
            // 别再用这条（FFI 21 手动隔离）：只对会话帧和账本，书房文件不行；先确认
            onQuarantine?.let { q ->
                var ask by rememberSaveable("q$i") { mutableStateOf(false) }
                TextButton(onClick = { ask = true }, modifier = Modifier.testTag("echo_quarantine_$i")) { Text("别再用这条", color = p.textMuted) }
                if (ask) {
                    androidx.compose.material3.AlertDialog(
                        onDismissRequest = { ask = false },
                        title = { Text("别再用这条？") },
                        text = { Text("以后检索、主动想起、模型查资料都跳过它。原话不删，到「记忆 → 整理」随时能恢复。") },
                        confirmButton = { TextButton(onClick = { ask = false; q() }, modifier = Modifier.testTag("echo_quarantine_ok")) { Text("别再用") } },
                        dismissButton = { TextButton(onClick = { ask = false }) { Text("算了") } },
                    )
                }
            }
            if (why) ExplainDrawer(i, e, h.score, color)
        }
    }
}

/** 白盒归因抽屉：匹配方式、命中 / 没中的词、分数算式、时间加分的原因、名次和走了哪几路。 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ExplainDrawer(i: Int, e: dev.agentsoul.mobile.core.EchoExplain, score: Double, color: androidx.compose.ui.graphics.Color) {
    val p = Soul.palette
    val t = Soul.type.caption
    Column(
        Modifier
            .fillMaxWidth()
            .background(color.copy(alpha = if (p.isLight) 0.06f else 0.10f))
            .padding(SoulSpacing.m)
            .testTag("echo_explain_$i"),
        verticalArrangement = Arrangement.spacedBy(SoulSpacing.xs),
    ) {
        Text("第 ${e.rank} 名 · ${EchoExplainText.matchLine(e.matchKind, e.matchedTerms.toLong(), e.totalTerms.toLong())}", style = t.copy(color = p.textPrimary))
        if (e.matchedTermList.isNotEmpty()) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.xs), verticalArrangement = Arrangement.spacedBy(SoulSpacing.xs)) {
                e.matchedTermList.forEach { SemanticBadge(it, p.ok) }
                val miss = EchoExplainText.missed(e.matchedTerms.toLong(), e.totalTerms.toLong())
                if (miss > 0) SemanticBadge("没中 $miss 个", p.textMuted)
            }
        }
        Text(EchoExplainText.formula(e.lexicalScore, e.temporalBoost, score), style = t.copy(fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace), modifier = Modifier.testTag("echo_formula_$i"))
        EchoExplainText.temporalReason(e.temporalReason)?.let { Text("时间：$it", style = t) }
        Text("检索路数：${EchoExplainText.channels(e.channels)}（手机只有词面一路，没有向量和精排）", style = Soul.type.micro)
    }
}
