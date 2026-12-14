package dev.agentsoul.mobile.ui.ledger

import android.app.Application
import dev.agentsoul.mobile.core.LedgerDraft
import dev.agentsoul.mobile.core.LedgerEntryView
import dev.agentsoul.mobile.core.LedgerQuery
import dev.agentsoul.mobile.core.LedgerStats
import dev.agentsoul.mobile.core.SessionFilter
import dev.agentsoul.mobile.core.SoulEngine
import dev.agentsoul.mobile.ui.DEFAULT_LEDGER_NAME
import dev.agentsoul.mobile.ui.EngineVm
import dev.agentsoul.mobile.ui.ledgerTypeLabel
import dev.agentsoul.mobile.ui.refFromInput
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** 列表的筛选条件：类型（null 是全部）和关键字（空是不检索），两样可以叠加。 */
data class LedgerFilter(val entryType: String? = null, val keyword: String = "") {
    val active: Boolean get() = entryType != null || keyword.isNotEmpty()
}

/**
 * 写入者候选：一个活动会话。账本里记的是它的 actorUuid；写的时候传会话 id（`s_…`），由引擎换成这个会话的 actorUuid。
 */
data class LedgerWriter(
    val sessionId: String,
    val actorUuid: String,
    val title: String,
    /** 这个会话的写入者是当前主导：承诺只能由它写。 */
    val isLead: Boolean,
)

/** 已列出的行（新的在前），和往前还有多少行没翻过。 */
data class LedgerList(
    val rows: List<LedgerEntryView> = emptyList(),
    /** 还没翻过的最大行号，也就是往前还剩多少行；0 表示已经翻到第 1 行。 */
    val remaining: ULong = 0u,
    val loading: Boolean = false,
)

/** 写入者身份的比较键：去掉 `session-` 前缀、转小写（账本里的 actorSession 就是这么存的）。 */
fun actorKey(uuid: String): String = uuid.trim().removePrefix("session-").lowercase()

/** 第一段往前翻多少行：不筛选时正好是原来的「最近 100 行」。 */
private const val FIRST_WINDOW: ULong = 100u
/** 一段最多翻多少行（引擎 ledgerPage 的 limit 上限是 500）。 */
private const val MAX_WINDOW: ULong = 500u
/** 一页凑够这么多条就停。 */
private const val PAGE_ROWS = 100
/** 一次最多往前翻这么多行：关键字很偏的时候不至于一口气把整本翻完，剩下的点「再往前翻」接着翻。 */
private const val MAX_SCAN_ROWS: ULong = 20_000u

class LedgerVm(app: Application) : EngineVm(app) {
    private val _list = MutableStateFlow(LedgerList())
    val list: StateFlow<LedgerList> = _list.asStateFlow()
    private val _stats = MutableStateFlow<LedgerStats?>(null)
    val stats: StateFlow<LedgerStats?> = _stats.asStateFlow()
    private val _filter = MutableStateFlow(LedgerFilter())
    val filter: StateFlow<LedgerFilter> = _filter.asStateFlow()
    private val _writers = MutableStateFlow<List<LedgerWriter>>(emptyList())
    val writers: StateFlow<List<LedgerWriter>> = _writers.asStateFlow()
    /** 用户选的写入者（会话 id）；null 或者这个会话已经不在列表里时，用最近活动的会话。 */
    private val _writerId = MutableStateFlow<String?>(null)
    val writerId: StateFlow<String?> = _writerId.asStateFlow()
    private val _notice = MutableStateFlow<String?>(null)
    val notice: StateFlow<String?> = _notice.asStateFlow()
    private val _ledgerName = MutableStateFlow(DEFAULT_LEDGER_NAME)
    val ledgerName: StateFlow<String> = _ledgerName.asStateFlow()

    // 翻页都在这把锁里串行做：筛选连着改几次、「再往前翻」连点几下，游标都不会被交错改乱
    private val listLock = Mutex()
    /** 下一次往前翻从这一行（含）往前翻。只在 [listLock] 里读写。 */
    private var cursor: ULong = 0u

    init {
        // 引擎重开（换了数据根）：账本、会话都换了，整页重取
        onEngineRestart { refresh() }
    }

    /** 进账本页时调：账本名、写入者候选、统计和列表一起重取。 */
    fun refresh() = io { e -> reloadAll(e) }

    /** 按类型筛选；再点一次同一类（传 null）就是取消。 */
    fun setType(type: String?) {
        if (_filter.value.entryType == type) return
        _filter.value = _filter.value.copy(entryType = type)
        io { e -> reload(e) }
    }

    /** 关键字检索（界面上已经去抖过）。前后空白不算。 */
    fun setKeyword(raw: String) {
        val k = raw.trim()
        if (_filter.value.keyword == k) return
        _filter.value = _filter.value.copy(keyword = k)
        io { e -> reload(e) }
    }

    fun pickWriter(sessionId: String) {
        _writerId.value = sessionId
    }

    /** 接着往前翻一页。 */
    fun loadOlder() = io { e -> listLock.withLock { olderLocked(e) } }

    /**
     * 界面上写一条：从 UniFFI 进来算本人操作（promise 由引擎置人签）。[sessionId] 是选中的写入者会话，
     * 引擎按它换成这个会话的 actorUuid。引用只填行号时按门牌 `墨:<行号>` 写；感受不填就不带。
     */
    fun append(type: String, text: String, ref: String, feel: String, sessionId: String, onDone: () -> Unit) = io { e ->
        val r = e.ledgerAppend(
            LedgerDraft(
                entryType = type,
                text = text,
                ledgerRef = refFromInput(ref),
                feel = feel.trim().ifEmpty { null },
                actorUuid = sessionId,
                audience = null,
                scene = null,
            ),
        )
        _notice.value = "已写入第 ${r.rowId} 行（${ledgerTypeLabel(r.entryType)}）"
        withContext(Dispatchers.Main) { onDone() }
        // 写了主导（lead）会换掉「谁是当前主导」，写入者候选也一起重取
        reloadAll(e)
    }

    private suspend fun reloadAll(e: SoulEngine) {
        _ledgerName.value = e.ledgerName()
        // 会话列表本来就是最近更新的在前：第一个就是默认的写入者
        _writers.value = e.listSessions(SessionFilter(archived = false)).map {
            LedgerWriter(
                sessionId = it.sessionId,
                actorUuid = it.actorUuid,
                title = it.title?.takeIf { t -> t.isNotBlank() } ?: it.sessionId.takeLast(6),
                isLead = it.isLead,
            )
        }
        reload(e)
    }

    /** 统计和列表一起重取：总行数以统计为准，列表从最新一行往前翻第一页。 */
    private suspend fun reload(e: SoulEngine) {
        listLock.withLock { reloadLocked(e) }
    }

    // 下面两个只在 listLock 里调。引擎报错时由 io 显示错误
    private fun reloadLocked(e: SoulEngine) {
        _list.value = _list.value.copy(loading = true)
        try {
            val st = e.ledgerStats()
            _stats.value = st
            val (rows, next) = scan(e, st.total)
            cursor = next
            _list.value = LedgerList(rows = rows, remaining = next)
        } catch (t: Throwable) {
            // 筛选条件可能已经换了：旧条件下列出的行不能留着，免得和新条件的下一页拼在一起
            cursor = 0u
            _list.value = LedgerList()
            throw t
        }
    }

    private fun olderLocked(e: SoulEngine) {
        if (cursor == 0uL) return
        _list.value = _list.value.copy(loading = true)
        try {
            val (older, next) = scan(e, cursor)
            cursor = next
            _list.value = LedgerList(rows = _list.value.rows + older, remaining = next)
        } finally {
            if (_list.value.loading) _list.value = _list.value.copy(loading = false)
        }
    }

    /**
     * 从 [start] 这一行（含）往前一段一段地翻，凑够一页、翻到第 1 行、或者这一次翻的行数到了上限就停。
     * 返回翻到的行（新的在前）和翻完之后的游标。
     *
     * 每段用 `afterRow = 这段的起点`、`limit = 这段的行数` 去查：一段里最多也就 limit 行，
     * 不管引擎是「先取行再筛」还是「边筛边取」，这一段里符合类型和关键字的都会全部给回来，一条不漏；
     * 超过这段终点的（上一段已经列过）丢掉。没有匹配的段会越翻越大，最大 500 行一段。
     * 不筛选时第一段就是最近 100 行，和原来一样。
     */
    private fun scan(e: SoulEngine, start: ULong): Pair<List<LedgerEntryView>, ULong> {
        val f = _filter.value
        val out = ArrayList<LedgerEntryView>()
        var upto = start
        var window = FIRST_WINDOW
        var scanned: ULong = 0u
        while (upto > 0uL && out.size < PAGE_ROWS && scanned < MAX_SCAN_ROWS) {
            val from = if (upto > window) upto - window else 0uL
            val page = e.ledgerPage(
                LedgerQuery(
                    afterRow = from,
                    limit = (upto - from).toUInt(),
                    entryType = f.entryType,
                    keyword = f.keyword.ifEmpty { null },
                ),
            )
            val end = upto
            out.addAll(page.entries.filter { it.rowId > from && it.rowId <= end }.sortedByDescending { it.rowId })
            scanned += upto - from
            upto = from
            window = minOf(window * 2u, MAX_WINDOW)
        }
        return out to upto
    }
}
