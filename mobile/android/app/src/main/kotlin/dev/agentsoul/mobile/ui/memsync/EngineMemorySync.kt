package dev.agentsoul.mobile.ui.memsync

import dev.agentsoul.mobile.core.MemorySyncMode
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.engine.EngineHolder

/**
 * 「记忆同步」接到核心层（UI-CONTRACT §1.15，FFI 15）。拉取 / 推送、去重、游标、来源标记都在 Rust；
 * 这里只做类型转换，把错误码翻成给人看的话。
 */
class EngineMemorySync(private val holder: EngineHolder) : MemorySyncApi {

    override suspend fun status(): SyncStatusView = guard { map(holder.engine().memorySyncStatus()) }

    override suspend fun setMode(mode: SyncMode): SyncStatusView = guard { map(holder.engine().setMemorySyncMode(toCore(mode))) }

    override suspend fun preview(): SyncPreviewView = guard {
        val p = holder.engine().memorySyncPreview()
        SyncPreviewView(fromCore(p.desktopAccept), p.pull?.let(::side), p.push?.let(::side))
    }

    override suspend fun run(maxPages: Int): SyncReportView = guard {
        val r = holder.engine().memorySyncRun(maxPages.coerceIn(1, 50).toUInt())
        SyncReportView(
            pulled = r.pulled.toInt(),
            pushed = r.pushed.toInt(),
            skipped = r.skipped.map { SyncSkipView(it.row, it.reason) },
            pullDone = r.pullDone,
            pushDone = r.pushDone,
            desktopAccept = fromCore(r.desktopAccept),
        )
    }

    override suspend fun resetPeer(): SyncStatusView = guard { map(holder.engine().memorySyncResetPeer()) }

    private fun side(s: dev.agentsoul.mobile.core.SyncSide) = SyncSideView(
        rows = s.rows.toInt(),
        samples = s.samples.map { SyncSampleView(it.row, it.entryType, it.text, it.t) },
        skipped = s.skipped.map { SyncSkipView(it.row, it.reason) },
        filtered = s.filtered.toInt(),
        hasMore = s.hasMore,
    )

    private fun map(s: dev.agentsoul.mobile.core.MemorySyncStatus) = SyncStatusView(
        mode = fromCore(s.mode),
        instanceId = s.instanceId,
        peerInstanceId = s.peerInstanceId,
        peerLabel = s.peerLabel,
        pullAfter = s.pullAfter,
        pulledTotal = s.pulledTotal,
        pushedTotal = s.pushedTotal,
        lastRunAt = s.lastRunAt,
        lastError = s.lastError,
    )

    private inline fun <T> guard(block: () -> T): T = try {
        block()
    } catch (e: SoulException) {
        throw translate(e)
    }

    companion object {
        fun toCore(m: SyncMode): MemorySyncMode = when (m) {
            SyncMode.OFF -> MemorySyncMode.OFF
            SyncMode.PULL -> MemorySyncMode.PULL
            SyncMode.PUSH -> MemorySyncMode.PUSH
            SyncMode.BOTH -> MemorySyncMode.BOTH
        }

        fun fromCore(m: MemorySyncMode): SyncMode = when (m) {
            MemorySyncMode.OFF -> SyncMode.OFF
            MemorySyncMode.PULL -> SyncMode.PULL
            MemorySyncMode.PUSH -> SyncMode.PUSH
            MemorySyncMode.BOTH -> SyncMode.BOTH
        }

        /** 电脑端不带记忆同步（老版本，比如官方 2.6.0）时给人看的话。 */
        const val DESKTOP_UNSUPPORTED =
            "这台电脑上的 AgentSoul 还不支持记忆同步（官方 2.6.0 没有这个功能，要等带记忆同步的电脑端版本）。连接电脑聊天不受影响。"

        /** 错误码 → 给人看的话（契约 §1.15 的错误码表；其余同 §1.13）。 */
        fun translate(e: SoulException): MemorySyncException = when {
            e is SoulException.Gate && e.code == "MEMSYNC_DISABLED" -> MemorySyncException("记忆同步是关着的：先选一个同步方向")
            e is SoulException.Gate && e.code == "MEMSYNC_DESKTOP_DISABLED" ->
                MemorySyncException(
                    "电脑端没有打开记忆同步，或不允许这个方向：用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（/pairing），在「记忆同步」里打开（桌面版的设置里没有这个开关）",
                    needsDesktopSetting = true,
                )
            e is SoulException.Gate && e.code == "MEMSYNC_ORIGIN_CHANGED" ->
                MemorySyncException("电脑那边变了：可能重装过，或者从备份还原过。", originChanged = true)
            e is SoulException.Gate && e.code == "MEMSYNC_DESKTOP_EPOCH" ->
                MemorySyncException("电脑认为这台手机的账本换了（手机重装或还原过？），这次推过去的内容电脑没收。", desktopEpoch = true)
            e is SoulException.Gate && e.code == "MEMSYNC_SELF_LOOP" -> MemorySyncException("收到的是这台手机自己发出去的内容，已经忽略")
            e is SoulException.Gate && e.code == "MEMSYNC_INSTANCE_MISMATCH" ->
                MemorySyncException("电脑认出这台手机换了身份（重装过 App？）：用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（/pairing）处理")
            e is SoulException.Gate && e.code == "MEMSYNC_BAD_PAGE" -> MemorySyncException("电脑发来的内容格式不对，这次没有写入")
            e is SoulException.Gate && e.code == "MEMSYNC_READONLY" ->
                MemorySyncException("电脑端的账本是只读的（只读部署），不收手机推过去的内容。拉取不受影响")
            e is SoulException.Gate && e.code == "MEMSYNC_NO_INSTANCE" ->
                MemorySyncException("电脑端还没有自己的实例 ID（可能数据目录写不进去），请先在电脑上检查")
            e is SoulException.Busy && e.code == "MEMSYNC_BUSY" -> MemorySyncException("电脑端正忙，或者这台手机上已经有一次同步在跑：稍后再试")
            e is SoulException.Invalid && e.code == "BODY_TOO_LARGE" -> MemorySyncException("这一页太大，电脑端没收（正常不会出现）：这次没有写入")
            e is SoulException.NotConfigured && e.code == "LINK_NOT_PAIRED" -> MemorySyncException("还没连接电脑", needsLink = true)
            e is SoulException.Gate && e.code == "LINK_UNPAIRED" -> MemorySyncException("电脑那边已经取消了这台手机的配对，请重新配对", needsLink = true)
            // 电脑端没有 /api/memory/* 路由：官方 2.6.0 的手机通道一律回 404 NO_ROUTE（src/chat/mobile.mjs），核心层报 Http(404)。
            // 这里只有记忆同步的调用会走到，404 就是电脑端版本不带这个功能；不是开关没开，不引导去电脑上开。
            e is SoulException.Http && e.status.toInt() == 404 -> MemorySyncException(DESKTOP_UNSUPPORTED)
            else -> MemorySyncException(dev.agentsoul.mobile.ui.desktop.EngineDesktopLink.translate(e).message ?: (e.message ?: e.javaClass.simpleName))
        }
    }
}
