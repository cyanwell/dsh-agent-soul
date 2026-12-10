package dev.agentsoul.mobile.ui.memsync

// 「记忆同步与独立」的界面侧模型（UI-CONTRACT §1.15，FFI 15）。真正的拉取 / 推送、去重、游标都在核心层。
// 契约实现到之前界面只依赖 [MemorySyncApi]；默认实现 [MemorySyncNotReady] 一律报「还没做好」，不造假数据。

/** 同步方向。默认 OFF。 */
enum class SyncMode(val label: String, val hint: String) {
    OFF("关闭", "不同步"),
    PULL("只拉取", "电脑 → 手机"),
    PUSH("只推送", "手机 → 电脑"),
    BOTH("双向", "电脑 ⇄ 手机"),
}

data class SyncStatusView(
    val mode: SyncMode,
    val instanceId: String,
    val peerInstanceId: String?,
    val peerLabel: String?,
    val pullAfter: ULong?,
    val pulledTotal: ULong,
    val pushedTotal: ULong,
    val lastRunAt: String?,
    val lastError: String?,
)

data class SyncSampleView(val row: ULong, val entryType: String, val text: String, val t: String)
data class SyncSkipView(val row: ULong, val reason: String)

/** 某个方向这一页的预览：能导入 / 能发出多少条、最多 5 条样例、被跳过的和原因。 */
data class SyncSideView(val rows: Int, val samples: List<SyncSampleView>, val skipped: List<SyncSkipView>, val filtered: Int, val hasMore: Boolean)

/** 预演结果：**什么都没写**。[desktopAccept] 是电脑端允许的方向。 */
data class SyncPreviewView(val desktopAccept: SyncMode, val pull: SyncSideView?, val push: SyncSideView?)

data class SyncReportView(
    val pulled: Int,
    val pushed: Int,
    val skipped: List<SyncSkipView>,
    val pullDone: Boolean,
    val pushDone: Boolean,
    val desktopAccept: SyncMode,
)

/**
 * 给人看的失败原因。
 * - [originChanged]：拉取时手机发现电脑重装过或账本被换了（MEMSYNC_ORIGIN_CHANGED）。这次什么都没写，**不自动重试**；
 *   用户确认后在手机上「从头对一遍」。
 * - [desktopEpoch]：推送时电脑认为这台手机的账本换了（MEMSYNC_DESKTOP_EPOCH）。手机上没法替电脑确认，
 *   要用户用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（/pairing），在「记忆同步」里重置这台手机的同步纪元
 *   （原生桌面版的设置里没有这个开关）；手机上的「从头对一遍」对它没用。
 * - [needsDesktopSetting]：电脑端没开记忆同步或不允许这个方向。
 * - [needsLink]：还没连接电脑。
 */
class MemorySyncException(
    message: String,
    val originChanged: Boolean = false,
    val needsDesktopSetting: Boolean = false,
    val needsLink: Boolean = false,
    val desktopEpoch: Boolean = false,
) : Exception(message)

interface MemorySyncApi {
    suspend fun status(): SyncStatusView
    suspend fun setMode(mode: SyncMode): SyncStatusView
    suspend fun preview(): SyncPreviewView
    suspend fun run(maxPages: Int): SyncReportView
    /** 电脑那边变了（重装、账本被换）、用户确认后：清掉记下的电脑实例、首行指纹和拉取游标，下次从头拉（重复的会被跳过）。 */
    suspend fun resetPeer(): SyncStatusView
}

object MemorySyncNotReady : MemorySyncApi {
    private const val WHY = "记忆同步的核心接口还在做，做好后这里就能用"
    override suspend fun status(): SyncStatusView = throw MemorySyncException(WHY)
    override suspend fun setMode(mode: SyncMode): SyncStatusView = throw MemorySyncException(WHY)
    override suspend fun preview(): SyncPreviewView = throw MemorySyncException(WHY)
    override suspend fun run(maxPages: Int): SyncReportView = throw MemorySyncException(WHY)
    override suspend fun resetPeer(): SyncStatusView = throw MemorySyncException(WHY)
}

object MemorySyncState {
    @Volatile
    var api: MemorySyncApi = MemorySyncNotReady
}

/** 条目类型的中文（同步的只有这四类）。 */
fun syncTypeLabel(t: String): String = when (t) {
    "fact" -> "事实"
    "gain" -> "得"
    "loss" -> "失"
    "shelved" -> "搁置"
    else -> t
}

/** 跳过原因的中文（契约 §1.15 的取值）。 */
fun skipReasonLabel(r: String): String = when (r) {
    "SECRET" -> "里面像有密钥，拦下了"
    "DUP" -> "已经同步过"
    "DUP_CONTENT" -> "内容和已有的一样"
    "HASH_MISMATCH" -> "校验对不上"
    "TYPE" -> "这一类不同步"
    "AUDIENCE" -> "受众不对外，不同步"
    "EMPTY" -> "正文是空的"
    "TOO_LARGE" -> "单条太长（超过 48KB），没有发出"
    else -> r
}
