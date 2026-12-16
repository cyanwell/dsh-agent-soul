package dev.agentsoul.mobile.ui.echo

import android.app.Application
import android.os.SystemClock
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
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
import dev.agentsoul.mobile.core.FederatedRecallHit
import dev.agentsoul.mobile.core.SearchMode
import dev.agentsoul.mobile.core.SoulException
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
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

/** 联邦检索范围：全部（本机 + 电脑主库融合）/ 仅电脑主库 / 仅本机。 */
enum class EchoScope(val label: String) {
    ALL("全部"),
    PC("电脑主库"),
    LOCAL("本机"),
}

/** 联邦融合后的单条命中视图：既承载本机 EchoHit，也承载电脑主库 FederatedRecallHit。 */
data class UnifiedEchoHit(
    val ptr: String,
    val surface: EchoSurface,
    val sessionId: String? = null,
    val sessionTitle: String? = null,
    val seq: ULong? = null,
    val row: ULong? = null,
    val kind: String = "",
    val t: String? = null,
    val snippet: String,
    val score: Double,
    val archived: Boolean = false,
    val origin: String? = null,
    val isRemote: Boolean = false,
    val channels: List<String> = emptyList(),
)

private fun EchoHit.toUnified(): UnifiedEchoHit = UnifiedEchoHit(
    ptr = ptr,
    surface = surface,
    sessionId = sessionId,
    sessionTitle = sessionTitle,
    seq = seq,
    row = row,
    kind = kind,
    t = t,
    snippet = snippet,
    score = score,
    archived = archived,
    origin = origin,
    isRemote = false,
)

private fun FederatedRecallHit.toUnified(): UnifiedEchoHit {
    val surf = when {
        ptr.startsWith("墨:") || source == "ledger" -> EchoSurface.LEDGER
        ptr.startsWith("file:") || source == "docs" -> EchoSurface.DOCS
        else -> EchoSurface.SESSIONS
    }
    return UnifiedEchoHit(
        ptr = ptr,
        surface = surf,
        row = ptr.removePrefix("墨:").toULongOrNull(),
        kind = source,
        t = t,
        snippet = snippet,
        score = score,
        origin = "电脑主库",
        isRemote = true,
        channels = channels,
    )
}

/** 检索条件（关键词以外的部分）。[surfaces] 为空表示三个面都查。 */
data class EchoForm(
    val scope: EchoScope = EchoScope.ALL,
    val surfaces: Set<EchoSurface> = emptySet(),
    val mode: SearchMode = SearchMode.ALL,
    val range: EchoRange = EchoRange.ANY,
    /** 只查当前会话（宿主页面给了当前会话才有这一项）。 */
    val onlySession: Boolean = false,
)

/** 发出去的一次检索：关键词、条件、限定的会话、条数。重试、换条件重查都从它来。 */
data class EchoRequest(val text: String, val form: EchoForm, val sessionId: String?, val limit: UInt)

/** 检索区的状态。 */
data class EchoSearchUi(
    val running: Boolean = false,
    val request: EchoRequest? = null,
    val result: EchoResult? = null,
    /** 联邦融合后的最终命中列表（已按 scope 过滤、按 ptr 去重、按分值降序）。 */
    val hits: List<UnifiedEchoHit> = emptyList(),
    /** 电脑主库是否在线参与了本次召回。 */
    val pcOnline: Boolean = false,
    /** 电脑主库侧的状态提示（如离线/超时降级说明）。 */
    val pcNote: String? = null,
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
                val wantLocal = req.form.scope == EchoScope.ALL || req.form.scope == EchoScope.LOCAL
                val wantPc = (req.form.scope == EchoScope.ALL || req.form.scope == EchoScope.PC) && req.sessionId == null
                val (localRes, pcRes) = coroutineScope {
                    val localDef = if (wantLocal) async { engine.echoSearch(req.toQuery()) } else null
                    val pcDef = if (wantPc) async { runCatching { engine.remoteEchoRecall(req.text, req.limit.coerceAtMost(20u)) }.getOrNull() } else null
                    localDef?.await() to pcDef?.await()
                }
                val localHits = localRes?.hits.orEmpty().map { it.toUnified() }
                val pcHits = pcRes?.items.orEmpty()
                    .map { it.toUnified() }
                    .filter { req.form.surfaces.isEmpty() || it.surface in req.form.surfaces }
                val merged = when (req.form.scope) {
                    EchoScope.LOCAL -> localHits
                    EchoScope.PC -> pcHits
                    EchoScope.ALL -> {
                        val seen = HashSet<String>()
                        (pcHits + localHits)
                            .sortedByDescending { it.score }
                            .filter { seen.add("${it.isRemote}|${it.ptr}") }
                    }
                }
                EchoSearchUi(
                    request = req,
                    result = localRes ?: EchoResult(hits = emptyList(), indexedUnits = 0uL, indexUpdatedAt = null),
                    hits = merged,
                    pcOnline = pcRes?.online == true,
                    pcNote = if (wantPc && pcRes?.online != true) (pcRes?.note ?: "电脑当前离线，已仅展示手机本地记忆") else null,
                    elapsedMs = SystemClock.elapsedRealtime() - started,
                )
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
    // 点开的门牌、标题与是否走电脑主库远端回取
    var openPtr by rememberSaveable { mutableStateOf<String?>(null) }
    var openTitle by rememberSaveable { mutableStateOf<String?>(null) }
    var openRemote by rememberSaveable { mutableStateOf(false) }
    val keyboard = LocalSoftwareKeyboardController.current
    val go = {
        keyboard?.hide()
        vm.search(currentSessionId)
    }
    val change: ((EchoForm) -> EchoForm) -> Unit = { vm.updateForm(currentSessionId, it) }
    val p = Soul.palette
    val hits = ui.hits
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

                Text("记忆来源（联邦视图）", style = Soul.type.caption)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m), verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
                    EchoScope.entries.forEach { sc ->
                        SoulChip(
                            sc.label,
                            selected = form.scope == sc,
                            onClick = { change { it.copy(scope = sc) } },
                            modifier = Modifier.testTag("echo_scope_${sc.name.lowercase()}"),
                        )
                    }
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

        itemsIndexed(hits, key = { i, h -> "$i|${h.isRemote}|${h.ptr}" }) { i, h ->
            HitCard(i, h, query = req?.text.orEmpty(), ledgerName = ledgerName, onOpen = {
                openTitle = hitTitle(h, ledgerName)
                openRemote = h.isRemote
                openPtr = h.ptr
            })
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
                openRemote = false
            },
            title = openTitle,
            ledgerName = ledgerName,
            isRemote = openRemote,
            onOpenSession = onOpenSession,
            onOpenLedgerRow = onOpenLedgerRow,
        )
    }
}

/** 命中数、耗时、索引规模与联邦状态。 */
@Composable
private fun StatsLine(ui: EchoSearchUi) {
    val r = ui.result ?: return
    val req = ui.request
    val n = ui.hits.size
    val pcCount = ui.hits.count { it.isRemote }
    val capped = req != null && n.toUInt() >= req.limit
    val index = if (r.indexedUnits == 0uL) {
        "本机索引为空"
    } else {
        "本机索引 ${String.format(Locale.ROOT, "%,d", r.indexedUnits.toLong())} 条" +
            (echoTime(r.indexUpdatedAt)?.let { "（更新于 $it）" } ?: "")
    }
    val pcTag = when {
        ui.pcOnline -> " · 电脑主库在线（命中 $pcCount 条）"
        ui.pcNote != null -> " · ${ui.pcNote}"
        else -> ""
    }
    Text(
        "命中 $n 条" + (if (capped) "（只取了前 ${req.limit} 条）" else "") +
            (ui.elapsedMs?.let { " · 用时 $it 毫秒" } ?: "") + " · " + index + pcTag,
        style = Soul.type.caption,
        modifier = Modifier.testTag("echo_stats"),
    )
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
private fun hitTitle(h: UnifiedEchoHit, ledgerName: String): String = when (h.surface) {
    EchoSurface.SESSIONS -> h.sessionTitle?.takeIf { it.isNotBlank() } ?: h.sessionId?.let { "会话 ${it.takeLast(10)}" } ?: if (h.isRemote) "电脑端过往对话" else "会话"
    EchoSurface.LEDGER -> h.row?.let { "${if (h.isRemote) "电脑账本" else ledgerName} 第 $it 行" } ?: if (h.isRemote) "电脑主库账本" else ledgerName
    EchoSurface.DOCS -> docOfPtr(h.ptr)?.let { (path, line) -> docDisplayPath(path) + (line?.let { " 第 $it 行" } ?: "") } ?: h.ptr
}

/** 一条命中：面、标题、分值；第几帧、类型、时间；片段（关键词高亮）；归档、来源（含电脑主库徽章）。点开看原文。 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun HitCard(i: Int, h: UnifiedEchoHit, query: String, ledgerName: String, onOpen: () -> Unit) {
    val p = Soul.palette
    val color = if (h.isRemote) p.accentWarm else surfaceColor(h.surface)
    SoulCard(
        Modifier.fillMaxWidth().testTag("echo_hit_$i"),
        accentBar = if (h.archived) p.textMuted else color,
        onClick = onOpen,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
            if (h.isRemote) {
                SemanticBadge("电脑主库", p.accentWarm, Modifier.testTag("echo_pc_badge_$i"))
            }
            SemanticBadge(surfaceLabel(h.surface), surfaceColor(h.surface))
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
            if (h.isRemote && h.channels.isNotEmpty()) h.channels.joinToString("+") else null,
            echoTime(h.t),
        )
        if (meta.isNotEmpty()) Text(meta.joinToString(" · "), style = Soul.type.micro)
        Text(
            highlightSnippet(
                h.snippet,
                query,
                SpanStyle(color = p.textPrimary, background = color.copy(alpha = if (p.isLight) 0.22f else 0.30f), fontWeight = FontWeight.Bold),
            ),
            style = Soul.type.body,
            maxLines = 6,
            overflow = TextOverflow.Ellipsis,
        )
        if (h.archived || h.origin != null) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s), verticalArrangement = Arrangement.spacedBy(SoulSpacing.xs)) {
                if (h.archived) SemanticBadge("已归档", p.warn)
                h.origin?.let { SemanticBadge(it, if (h.isRemote) p.accentWarm else p.info) }
            }
        }
    }
}
