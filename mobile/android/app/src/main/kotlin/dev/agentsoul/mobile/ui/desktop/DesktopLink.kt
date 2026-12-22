package dev.agentsoul.mobile.ui.desktop

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

// 「连接电脑」的界面侧模型。真正的配对和收发由核心层做（任务2，FFI 13，契约写进 UI-CONTRACT）。
// 契约到之前，界面只依赖下面这个接口；默认实现 [DesktopLinkNotReady] 一律报「还没做好」，不造假数据。

/** 连接方式：先只有局域网；远程是预留的（界面上显示成灰的「以后支持」）。 */
enum class LinkMode { LAN, REMOTE }

sealed interface LinkStatus {
    /** 没配对。 */
    data object Unpaired : LinkStatus

    /**
     * 已配对：[address] 是电脑地址（IP:端口），[deviceName] 是电脑端记下的这台手机的名字。
     * [plaintext] 为真时界面必须提示「局域网明文传输」（UI-CONTRACT §1.13，局域网恒为真）。
     */
    data class Paired(
        val address: String,
        val deviceName: String?,
        val pairedAt: String?,
        val plaintext: Boolean = true,
        val lastOkAt: String? = null,
        val lastError: String? = null,
    ) : LinkStatus

    /** 配过，但凭证失效了（电脑端撤销了、换了密钥），要重新配对。 */
    data class NeedsRepair(val address: String, val reason: String) : LinkStatus
}

/**
 * 电脑当前会话里的一条消息（只读展示）。[kind] 是 user / assistant / error；
 * [mine] 是 user 帧（注意：电脑上本人打的字也算）；[truncated] 表示正文被电脑端截短了。
 */
data class DesktopMsg(val seq: ULong, val kind: String, val text: String, val at: String?, val mine: Boolean, val truncated: Boolean = false) {
    val id: String get() = seq.toString()
}

/** 一页消息。[session] 为 null 表示电脑上还没有会话，[hint] 写原因。 */
data class DesktopPage(val session: String?, val items: List<DesktopMsg>, val hasMore: Boolean, val hint: String?)

/** 发送结果：[stored] 真的写进了电脑上的会话；[turned] 为假表示只存了、没人会回答；[queued] 表示电脑上一轮还在跑，排在后面。 */
data class DesktopSendOutcome(val stored: Boolean, val turned: Boolean, val queued: Boolean, val hint: String?)

/**
 * 给人看的失败原因（连不上、配对码错、凭证失效……）。
 * [uncertain] 为真：请求发出去了但结果不明（Network AfterSend），**不要自动重发**（UI-CONTRACT §3.1 第 3 条）。
 * [field] 是出错的输入项（address / code），界面据此标红对应输入框。
 */
class DesktopLinkException(message: String, val uncertain: Boolean = false, val field: String? = null) : Exception(message)

interface DesktopLinkApi {
    suspend fun status(): LinkStatus
    suspend fun pair(mode: LinkMode, address: String, code: String): LinkStatus
    suspend fun unpair()
    /** [after] 增量取新的，[before] 往上翻；limit 1..=200。 */
    suspend fun recent(after: ULong?, before: ULong?, limit: Int): DesktopPage
    suspend fun send(text: String): DesktopSendOutcome
    /** 访问一次电脑端，看连不连得上、配对还有没有效；返回给人看的一句话。 */
    suspend fun check(): String
}

/** 核心层接口到之前的占位：状态是「没配对」，其余操作报「还没做好」。 */
object DesktopLinkNotReady : DesktopLinkApi {
    private const val WHY = "连接电脑的核心接口还在做，做好后这里就能用"
    override suspend fun status(): LinkStatus = LinkStatus.Unpaired
    override suspend fun pair(mode: LinkMode, address: String, code: String): LinkStatus = throw DesktopLinkException(WHY)
    override suspend fun unpair() = Unit
    override suspend fun recent(after: ULong?, before: ULong?, limit: Int): DesktopPage = throw DesktopLinkException(WHY)
    override suspend fun send(text: String): DesktopSendOutcome = throw DesktopLinkException(WHY)
    override suspend fun check(): String = throw DesktopLinkException(WHY)
}

/** 全局的连接状态（设置页和会话抽屉共用：配对后抽屉里才出现「电脑上的灵魂」）。 */
object DesktopLinkState {
    @Volatile
    var api: DesktopLinkApi = DesktopLinkNotReady

    private val _status = MutableStateFlow<LinkStatus>(LinkStatus.Unpaired)
    val status: StateFlow<LinkStatus> = _status.asStateFlow()

    fun publish(s: LinkStatus) {
        _status.value = s
    }
}

/** 默认端口（电脑端「手机通道」）。 */
const val DEFAULT_DESKTOP_PORT = 8898

/**
 * 地址校验（只做格式，是不是局域网地址由核心层判）：只收 IP，不收主机名（UI-CONTRACT §1.13：不做 DNS）。
 * IPv4 写 `a.b.c.d[:端口]`，IPv6 写 `[地址][:端口]`；不带端口补默认端口 8898。不合规返回 null。
 */
fun normalizeAddress(raw: String): String? {
    val s = raw.trim().removePrefix("http://").trimEnd('/')
    if (s.isEmpty() || s.contains(' ') || s.contains('/')) return null
    val host: String
    val portText: String
    if (s.startsWith("[")) {
        val end = s.indexOf(']')
        if (end < 0) return null
        host = s.substring(1, end)
        val rest = s.substring(end + 1)
        portText = when {
            rest.isEmpty() -> ""
            rest.startsWith(":") -> rest.substring(1)
            else -> return null
        }
        if (host.isEmpty() || !host.contains(':') || !Regex("^[0-9A-Fa-f:.]+$").matches(host)) return null
    } else {
        if (s.count { it == ':' } > 1) return null // 不带方括号的 IPv6 端口有歧义
        host = s.substringBefore(':')
        portText = s.substringAfter(':', "")
        val ipv4 = Regex("^(\\d{1,3})\\.(\\d{1,3})\\.(\\d{1,3})\\.(\\d{1,3})$").matchEntire(host) ?: return null
        if (ipv4.groupValues.drop(1).any { it.toInt() > 255 }) return null
    }
    val p = portText.ifEmpty { DEFAULT_DESKTOP_PORT.toString() }.toIntOrNull() ?: return null
    if (p !in 1..65535) return null
    return if (host.contains(':')) "[$host]:$p" else "$host:$p"
}

/** 配对码：6 位数字。 */
fun validPairCode(code: String): Boolean = Regex("^\\d{6}$").matches(code.trim())
