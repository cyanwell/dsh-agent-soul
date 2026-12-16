package dev.agentsoul.mobile.ui.desktop

import dev.agentsoul.mobile.core.LinkKind
import dev.agentsoul.mobile.core.LinkTarget
import dev.agentsoul.mobile.core.SendPhase
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.engine.EngineHolder
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * 「连接电脑」接到核心层（UI-CONTRACT §1.13，FFI 13）。界面只认 [DesktopLinkApi]；这里把引擎的记录翻成界面模型，
 * 把错误码翻成给人看的话（地址 / 配对码出错时带上 field，界面标红对应输入框）。
 * 凭证只在核心层的 Keystore 里，这里拿不到也不碰。
 */
class EngineDesktopLink(private val holder: EngineHolder) : DesktopLinkApi {

    override suspend fun status(): LinkStatus = guard { map(holder.engine().linkStatus()) }

    override suspend fun pair(mode: LinkMode, address: String, code: String): LinkStatus = guard {
        val target = if (mode == LinkMode.LAN) {
            LinkTarget(kind = LinkKind.LAN, address = address)
        } else {
            LinkTarget(kind = LinkKind.REMOTE, address = "", url = address)
        }
        map(holder.engine().linkPair(target, code))
    }

    override suspend fun unpair() = guard { holder.engine().linkUnpair() }

    override suspend fun recent(after: ULong?, before: ULong?, limit: Int): DesktopPage = guard {
        val r = holder.engine().linkRecent(after, before, limit.coerceIn(1, 200).toUInt())
        DesktopPage(
            session = r.session,
            items = r.items.map { DesktopMsg(it.seq, it.kind, it.text, at = time(it.t), mine = it.mine, truncated = it.truncated) },
            hasMore = r.hasMore,
            hint = r.hint ?: if (r.truncatedHead) "电脑端只给了最近的一段" else null,
        )
    }

    override suspend fun send(text: String): DesktopSendOutcome = guard {
        val r = holder.engine().linkSend(text)
        DesktopSendOutcome(stored = r.stored, turned = r.turned, queued = r.turn == "queued", hint = r.hint)
    }

    override suspend fun check(): String = guard {
        val c = holder.engine().linkCheck()
        when {
            !c.reachable -> "连不上电脑"
            !c.paired -> "连得上，但电脑已经不认这台手机了，请重新配对"
            else -> "连接正常" + (c.service?.let { "（$it）" } ?: "")
        }
    }

    override suspend fun parsePairingQr(payload: String): ParsedQrPayload = guard {
        val qr = holder.engine().parsePairingQr(payload)
        ParsedQrPayload(
            version = qr.version.toInt(),
            code = qr.code,
            urls = qr.urls,
            lanAddress = qr.lanAddress,
            remoteUrl = qr.remoteUrl,
            wsPath = qr.wsPath,
            recallPath = qr.recallPath,
            memsyncPath = qr.memsyncPath,
            syncRole = qr.syncRole,
            expiresAt = qr.expiresAt,
        )
    }

    override suspend fun federatedRecallEnabled(): Boolean = guard {
        holder.engine().federatedRecallEnabled()
    }

    override suspend fun setFederatedRecallEnabled(enabled: Boolean): Boolean = guard {
        holder.engine().setFederatedRecallEnabled(enabled)
    }

    override suspend fun probeTriState(): ConnectionTriState {
        return try {
            val e = holder.engine()
            val st = e.linkStatus()
            if (!st.paired || st.needsRepair) {
                ConnectionTriState.OFFLINE_LOCAL
            } else {
                val chk = runCatching { e.linkCheck() }.getOrNull()
                if (chk != null && chk.reachable && chk.paired) {
                    if (st.kind == LinkKind.REMOTE) ConnectionTriState.TUNNEL_ONLINE else ConnectionTriState.LAN_ONLINE
                } else {
                    // 局域网不可达时，检查远程 ACP/隧道是否在线
                    val rStatus = runCatching { e.remoteStatus() }.getOrNull()
                    if (rStatus != null && rStatus.state == dev.agentsoul.mobile.core.RemoteState.CONNECTED) {
                        ConnectionTriState.TUNNEL_ONLINE
                    } else {
                        ConnectionTriState.OFFLINE_LOCAL
                    }
                }
            }
        } catch (_: Throwable) {
            ConnectionTriState.OFFLINE_LOCAL
        }
    }

    private fun map(s: dev.agentsoul.mobile.core.LinkStatus): LinkStatus = when {
        s.needsRepair -> LinkStatus.NeedsRepair(s.address ?: "", s.lastError ?: "电脑那边取消了这台手机，或者凭证解不开了")
        s.paired -> LinkStatus.Paired(
            address = s.address ?: "",
            deviceName = s.deviceLabel,
            pairedAt = s.pairedAt,
            plaintext = s.plaintext,
            lastOkAt = s.lastOkAt,
            lastError = s.lastError,
        )
        else -> LinkStatus.Unpaired
    }

    private inline fun <T> guard(block: () -> T): T = try {
        block()
    } catch (e: SoulException) {
        throw translate(e)
    }

    companion object {
        private val FMT = ThreadLocal.withInitial { SimpleDateFormat("MM-dd HH:mm", Locale.getDefault()) }
        fun time(ms: ULong): String? = if (ms == 0uL) null else FMT.get()!!.format(Date(ms.toLong()))

        /** 错误码 → 给人看的话（契约 §1.13 的错误码表）。 */
        fun translate(e: SoulException): DesktopLinkException = when (e) {
            is SoulException.Invalid -> when (e.code) {
                "LINK_ADDRESS_INVALID" -> DesktopLinkException("地址格式不对：只填 IP:端口，IPv6 写 [地址]:端口", field = "address")
                "LINK_ADDRESS_NOT_LAN" -> DesktopLinkException("只能连局域网地址（10.x、172.16–31.x、192.168.x）", field = "address")
                "LINK_URL_INVALID" -> DesktopLinkException("公网隧道地址格式不对：请填写 https:// 或 wss:// 开头且不含查询串的地址", field = "address")
                "INVALID_QR_PAYLOAD" -> DesktopLinkException("无法解析配对二维码 JSON：${e.detail}")
                "LINK_REMOTE_NOT_IMPLEMENTED" -> DesktopLinkException("请填写公网隧道地址（https:// 或 wss://）后再配对", field = "address")
                else -> if (e.field == "code") DesktopLinkException("配对码要是 6 位数字", field = "code") else DesktopLinkException(e.detail, field = e.field)
            }
            is SoulException.NotConfigured -> if (e.code == "LINK_NOT_PAIRED") DesktopLinkException("还没和电脑配对") else DesktopLinkException(e.detail)
            is SoulException.Gate -> when (e.code) {
                "PAIRING_FAILED" -> DesktopLinkException("配对失败：配对码不对、过期、已用过，或者试太多次了。请在电脑上（设置 → 手机配对）重新生成配对码再试", field = "code")
                "LINK_UNPAIRED" -> DesktopLinkException("电脑那边已经取消了这台手机的配对，请重新配对")
                "LINK_HOST_REJECTED" -> DesktopLinkException("电脑拒绝了这个地址：请填电脑本机网卡的局域网 IP", field = "address")
                "LINK_NO_SESSION" -> DesktopLinkException("电脑上还没有会话")
                "LINK_QUEUE_FULL" -> DesktopLinkException("电脑上排队满了，这条没有存")
                "LINK_PERSIST_FAILED" -> DesktopLinkException("电脑端写不进设备记录，请看看电脑那边")
                else -> DesktopLinkException(e.detail)
            }
            is SoulException.Network -> if (e.phase == SendPhase.AFTER_SEND) {
                DesktopLinkException("发出去后没收到回音，结果不明：${e.detail}", uncertain = true)
            } else {
                DesktopLinkException("连不上电脑：${e.detail}。检查地址、电脑是否开着、是否在同一个局域网")
            }
            is SoulException.Http -> DesktopLinkException("电脑返回 ${e.status}：${e.detail}")
            is SoulException.ReadOnly -> DesktopLinkException("现在是只读状态：${e.detail}")
            else -> DesktopLinkException(e.message ?: e.javaClass.simpleName)
        }
    }
}
