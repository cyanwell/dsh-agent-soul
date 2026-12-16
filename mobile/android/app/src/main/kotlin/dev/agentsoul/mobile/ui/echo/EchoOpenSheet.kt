package dev.agentsoul.mobile.ui.echo

import android.app.Application
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.core.EchoOpenKind
import dev.agentsoul.mobile.core.EchoOpened
import dev.agentsoul.mobile.core.EchoSegment
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.ui.DEFAULT_LEDGER_NAME
import dev.agentsoul.mobile.ui.EngineVm
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.Hairline
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.components.Toasts
import dev.agentsoul.mobile.ui.components.leftBar
import dev.agentsoul.mobile.ui.describe
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import dev.agentsoul.mobile.ui.theme.mix
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** 打开门牌时默认前后各取几帧 / 几行。 */
const val ECHO_CONTEXT_DEFAULT: UInt = 3u

/** 「前后多看一些」的档位；契约上限 20。 */
private val CONTEXT_STEPS: List<UInt> = listOf(ECHO_CONTEXT_DEFAULT, 10u, 20u)

/** 门牌打不开时给人看的说明。[retryable] 为 false 的（门牌不对、东西不在了）重试也没用，不给重试。 */
data class EchoOpenFailure(val title: String, val detail: String, val retryable: Boolean)

/** 抽屉的状态。[ptr] 是这份状态属于哪个门牌（界面只认和自己门牌对得上的）。 */
data class EchoOpenUi(
    val ptr: String = "",
    val isRemote: Boolean = false,
    val context: UInt = ECHO_CONTEXT_DEFAULT,
    val loading: Boolean = false,
    val opened: EchoOpened? = null,
    val failure: EchoOpenFailure? = null,
)

/** 门牌打不开的说法：`Invalid(PTR_INVALID)` 和 `NotFound` 单独讲清楚（UI-CONTRACT §1.17 A）。 */
fun echoOpenFailure(e: Throwable): EchoOpenFailure = when (e) {
    is SoulException.Invalid ->
        if (e.code == "PTR_INVALID") {
            EchoOpenFailure(
                "这个门牌打不开",
                "门牌格式不对，或者指向书房以外的地方。能打开的门牌有三种：" +
                    "v4log:<会话>#seq=<n>（对话里的一帧）、墨:<行号>（账本的一行）、file:soul/<路径>:<行>（书房文件的一行）。" +
                    (e.detail.takeIf { it.isNotBlank() }?.let { "\n引擎的说法：$it" } ?: ""),
                retryable = false,
            )
        } else {
            EchoOpenFailure("这个门牌打不开", e.detail, retryable = false)
        }
    is SoulException.NotFound -> EchoOpenFailure(
        "原文已经不在了",
        "门牌格式没错，但它指的东西找不到：会话可能已经删掉了，或者账本、文件里没有这一行。（${e.what}）",
        retryable = false,
    )
    is SoulException -> EchoOpenFailure("没打开", describe(e), retryable = true)
    else -> EchoOpenFailure("没打开", "出错了：${e.message ?: e.javaClass.simpleName}", retryable = true)
}

/**
 * 门牌回取（UI-CONTRACT §1.17 A 的 `echoOpen`，同步方法，放到 IO 线程上调）。
 * 一个页面共用一个（见 [EchoOpenSheet] 的 key）；换门牌时旧结果晚回来不会盖掉新的。
 */
class EchoOpenVm(app: Application) : EngineVm(app) {
    private val _ui = MutableStateFlow(EchoOpenUi())
    val ui: StateFlow<EchoOpenUi> = _ui.asStateFlow()

    private var job: Job? = null

    init {
        // 引擎重开（换了数据根）：正开着的门牌重取一次，取不到就显示原因
        onEngineRestart { retry() }
    }

    /** 抽屉出现时调：还没打开过这个门牌才去取（转屏重建抽屉时不重取，也不丢「多看一些」）。 */
    fun ensure(ptr: String, isRemote: Boolean = false) {
        if (_ui.value.ptr != ptr || _ui.value.isRemote != isRemote) open(ptr, ECHO_CONTEXT_DEFAULT, isRemote)
    }

    /** 取一次。同一个门牌加大前后文时，先留着已经显示的内容，取回来再换，不闪成空白。 */
    fun open(ptr: String, context: UInt, isRemote: Boolean = _ui.value.isRemote) {
        job?.cancel()
        val keep = _ui.value.takeIf { it.ptr == ptr && it.isRemote == isRemote }?.opened
        _ui.value = EchoOpenUi(ptr = ptr, isRemote = isRemote, context = context, loading = true, opened = keep)
        job = viewModelScope.launch(Dispatchers.IO) {
            val next = try {
                val e = holder.engine()
                val o = if (isRemote) e.remotePointerOpen(ptr, context) else e.echoOpen(ptr, context)
                EchoOpenUi(ptr = ptr, isRemote = isRemote, context = context, opened = o)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                EchoOpenUi(ptr = ptr, isRemote = isRemote, context = context, opened = keep, failure = echoOpenFailure(e))
            }
            _ui.update { cur -> if (cur.ptr == ptr && cur.context == context && cur.isRemote == isRemote) next else cur }
        }
    }

    fun retry() {
        val cur = _ui.value
        if (cur.ptr.isNotEmpty()) open(cur.ptr, cur.context, cur.isRemote)
    }

    /** 抽屉关掉时清空，下次打开同一个门牌重新取（原文可能变了，比如会话被归档）。 */
    fun reset() {
        job?.cancel()
        _ui.value = EchoOpenUi()
    }
}

/**
 * 门牌原文抽屉：给一个门牌，从底部弹出它指的原文和前后文。检索结果、对话页的工具卡、账本引用都可以用。
 *
 * - 按段显示，门牌本身指的那段高亮；内容被截断时提示；显示来源和是否归档。
 * - 操作：复制门牌、复制这段正文、前后多看一些（3 → 10 → 20）、到对话里看（会话门牌）、到账本看（`墨:` 门牌）。
 * - 「到对话里看」「到账本看」靠宿主传回调，传 null 就不显示，只能复制。
 *
 * @param ptr 门牌原文，如 `v4log:<会话>#seq=12`、`墨:34`、`file:soul/10-宪章/01-我是谁.md:3`。
 * @param title 可选的标题（比如检索结果里的会话标题），抽屉里显示在门牌上面。
 * @param onOpenSession 跳到对话页的这个会话；seq 是门牌指的第一帧。
 * @param onOpenLedgerRow 跳到账本的这一行。
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun EchoOpenSheet(
    ptr: String,
    onDismiss: () -> Unit,
    title: String? = null,
    ledgerName: String = DEFAULT_LEDGER_NAME,
    isRemote: Boolean = false,
    onOpenSession: ((sessionId: String, seq: ULong?) -> Unit)? = null,
    onOpenLedgerRow: ((row: ULong) -> Unit)? = null,
    vm: EchoOpenVm = viewModel(key = "echo_open_sheet"),
) {
    LaunchedEffect(ptr, isRemote) { vm.ensure(ptr, isRemote) }
    val state by vm.ui.collectAsStateWithLifecycle()
    // 状态还属于上一个门牌时（刚换门牌的那一帧）当作加载中
    val ui = state.takeIf { it.ptr == ptr && it.isRemote == isRemote } ?: EchoOpenUi(ptr = ptr, isRemote = isRemote, loading = true)
    val close = {
        vm.reset()
        onDismiss()
    }
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ModalBottomSheet(onDismissRequest = close, sheetState = sheet, containerColor = Soul.palette.surface1) {
        EchoOpenContent(
            ptr = ptr,
            ui = ui,
            title = title,
            ledgerName = ledgerName,
            onMore = { vm.open(ptr, it, isRemote) },
            onRetry = { vm.retry() },
            onOpenSession = if (isRemote) null else onOpenSession?.let { go -> { sid: String, seq: ULong? -> close(); go(sid, seq) } },
            onOpenLedgerRow = if (isRemote) null else onOpenLedgerRow?.let { go -> { row: ULong -> close(); go(row) } },
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun EchoOpenContent(
    ptr: String,
    ui: EchoOpenUi,
    title: String?,
    ledgerName: String,
    onMore: (UInt) -> Unit,
    onRetry: () -> Unit,
    onOpenSession: ((String, ULong?) -> Unit)?,
    onOpenLedgerRow: ((ULong) -> Unit)?,
) {
    val p = Soul.palette
    val clipboard = LocalClipboardManager.current
    val o = ui.opened
    val listState = rememberLazyListState()
    // 打开或加大前后文后，滚到门牌指的那段（上面留一段前文）
    LaunchedEffect(o?.ptr, o?.segments?.size) {
        val i = o?.segments?.indexOfFirst { it.focus } ?: -1
        if (i >= 0) listState.scrollToItem((i - 1).coerceAtLeast(0))
    }
    Column(
        Modifier.fillMaxWidth().padding(horizontal = SoulSpacing.l).testTag("echo_sheet"),
        verticalArrangement = Arrangement.spacedBy(SoulSpacing.s),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
            Text(if (ui.isRemote) "电脑主库门牌原文（只读）" else "门牌原文", style = Soul.type.subtitle, modifier = Modifier.weight(1f))
            if (ui.isRemote) SemanticBadge("电脑主库", p.accentWarm)
            if (ui.loading) CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
        }
        title?.takeIf { it.isNotBlank() }?.let { Text(it, style = Soul.type.body) }
        // 门牌可以长按选中复制一部分；整条复制用下面的按钮
        SelectionContainer {
            Text(o?.ptr ?: ptr, style = Soul.type.mono, modifier = Modifier.testTag("echo_sheet_ptr"))
        }

        if (o != null) {
            val surface = surfaceOf(o.kind)
            val unit = if (o.kind == EchoOpenKind.FRAMES) "帧" else "行"
            FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s), verticalArrangement = Arrangement.spacedBy(SoulSpacing.xs)) {
                SemanticBadge(surfaceLabel(surface), surfaceColor(surface))
                SemanticBadge(sourceLabel(o, title, ledgerName), p.textSecondary, Modifier.testTag("echo_sheet_source"))
                if (o.archived) SemanticBadge("会话在归档里", p.warn, Modifier.testTag("echo_sheet_archived"))
                SemanticBadge("前后各 ${ui.context} $unit", p.textMuted)
            }
            if (o.truncated) {
                Text(
                    "太长了，只显示了一部分。（门牌指的这段最多 12000 字，前后文每段最多 1500 字，合计最多 40000 字；一次最多 50 帧。）",
                    style = Soul.type.caption.copy(color = p.warn),
                    modifier = Modifier.testTag("echo_sheet_truncated"),
                )
            }
        }

        ui.failure?.let { f ->
            SoulCard(Modifier.fillMaxWidth().testTag("echo_sheet_error"), accentBar = p.err) {
                CardTitle(f.title)
                Text(f.detail, style = Soul.type.body)
                if (f.retryable) {
                    OutlinedButton(onClick = onRetry, enabled = !ui.loading, modifier = Modifier.testTag("echo_sheet_retry")) { Text("重试") }
                }
            }
        }

        // 操作
        FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m), verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
            OutlinedButton(onClick = {
                clipboard.setText(AnnotatedString(o?.ptr ?: ptr))
                Toasts.show("已复制门牌")
            }, modifier = Modifier.testTag("echo_copy_ptr")) { Text("复制门牌") }
            val focusText = o?.segments?.filter { it.focus }?.joinToString("\n\n") { it.text }.orEmpty()
            if (focusText.isNotEmpty()) {
                OutlinedButton(onClick = {
                    clipboard.setText(AnnotatedString(focusText))
                    Toasts.show("已复制这段正文")
                }, modifier = Modifier.testTag("echo_copy_text")) { Text("复制这段正文") }
            }
            // 整个书房文件（门牌没带行号）没有前后文可加
            val wholeFile = o != null && o.kind == EchoOpenKind.FILE && docOfPtr(o.ptr)?.second == null
            val next = CONTEXT_STEPS.firstOrNull { it > ui.context }
            if (o != null && !wholeFile && next != null) {
                OutlinedButton(
                    onClick = { onMore(next) },
                    enabled = !ui.loading,
                    modifier = Modifier.testTag("echo_more_context"),
                ) { Text("前后多看一些") }
            }
            if (o != null && o.kind == EchoOpenKind.FRAMES && onOpenSession != null) {
                val (sid, seq) = sessionOfPtr(o.ptr) ?: (o.source to null)
                OutlinedButton(onClick = { onOpenSession(sid, seq) }, modifier = Modifier.testTag("echo_goto_chat")) { Text("到对话里看") }
            }
            if (o != null && o.kind == EchoOpenKind.LEDGER && onOpenLedgerRow != null) {
                val row = ledgerRowOfPtr(o.ptr) ?: o.source.toULongOrNull()
                if (row != null) {
                    OutlinedButton(onClick = { onOpenLedgerRow(row) }, modifier = Modifier.testTag("echo_goto_ledger")) { Text("到账本看") }
                }
            }
        }
        if (o != null && CONTEXT_STEPS.none { it > ui.context }) {
            Text("前后文已经是最多的了（各 ${ui.context} 条）。", style = Soul.type.micro)
        }
        Hairline()

        if (o == null && ui.loading) {
            Text("正在取原文…", style = Soul.type.caption, modifier = Modifier.padding(vertical = SoulSpacing.m))
        }
        if (o != null && o.segments.isEmpty()) {
            Text("这个门牌下面没有正文。", style = Soul.type.caption, modifier = Modifier.padding(vertical = SoulSpacing.m))
        }
        if (o != null && o.segments.isNotEmpty()) {
            LazyColumn(
                Modifier.fillMaxWidth().testTag("echo_segments"),
                state = listState,
                contentPadding = PaddingValues(bottom = SoulSpacing.xl),
                verticalArrangement = Arrangement.spacedBy(SoulSpacing.s),
            ) {
                itemsIndexed(o.segments, key = { i, s -> "$i|${s.ptr}" }) { i, s -> SegmentBlock(i, s) }
            }
        } else {
            Spacer(Modifier.height(SoulSpacing.xl))
        }
    }
}

/** 来源：会话标题（或会话 id 尾巴）、账本第几行、书房文件路径。 */
private fun sourceLabel(o: EchoOpened, title: String?, ledgerName: String): String = when (o.kind) {
    EchoOpenKind.FRAMES -> title?.takeIf { it.isNotBlank() } ?: "会话 ${o.source.takeLast(10)}"
    EchoOpenKind.LEDGER -> "$ledgerName 第 ${o.source} 行"
    EchoOpenKind.FILE -> docDisplayPath(o.source)
}

/** 一段原文：标签（如「#12 · user」）加正文；门牌指的那段左边加色条、底色略亮。正文可以长按选中复制。 */
@Composable
private fun SegmentBlock(i: Int, s: EchoSegment) {
    val p = Soul.palette
    val bg = if (s.focus) mix(p.surface2, p.accentPrimary, if (p.isLight) 0.10f else 0.16f) else Color.Transparent
    Column(
        Modifier
            .fillMaxWidth()
            .background(bg)
            .leftBar(if (s.focus) p.accentPrimary else p.hairline)
            .padding(start = 11.dp, end = SoulSpacing.m, top = SoulSpacing.s, bottom = SoulSpacing.s)
            .testTag("echo_seg_$i"),
        verticalArrangement = Arrangement.spacedBy(SoulSpacing.xs),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
            Text(s.label, style = Soul.type.micro, modifier = Modifier.weight(1f, fill = false))
            if (s.focus) SemanticBadge("门牌指的这段", p.accentPrimary, Modifier.testTag("echo_focus_badge"))
        }
        SelectionContainer {
            Text(
                s.text,
                style = if (s.focus) Soul.type.body else Soul.type.caption,
            )
        }
    }
}
