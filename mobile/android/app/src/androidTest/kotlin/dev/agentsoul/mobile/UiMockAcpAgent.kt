package dev.agentsoul.mobile

import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import org.json.JSONTokener
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.ByteArrayOutputStream
import java.io.Closeable
import java.io.EOFException
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.security.MessageDigest
import java.util.Base64
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

/**
 * 设备上、进程内跑的假 ACP agent（Agent Client Protocol v1，UI-CONTRACT §1.18），给 [UiRemoteSoulTest] 用。
 * 照 `mobile/tools/acp-fake-agent.mjs`（dshgo 的 Node 版，已按电脑端适配器要求的 6 条实现）改写；报文结构照
 * `_ref/acp-spec/docs/protocol/v1/`。不引新依赖：HTTP 升级、WebSocket 分帧都自己写，JSON 用 Android 自带的 org.json。
 *
 * 【传输】
 * - 监听 `ws://127.0.0.1:<随机端口>/acp`（debug 构建收回环地址，规则同 §1.13）。一个文本帧一条 JSON-RPC 消息；
 *   客户端帧必须带掩码（解掩码后再读）；二进制帧忽略；Ping 回 Pong；对方发关闭帧就回关闭帧再关；分片消息照拼。
 * - 升级请求原样记进 [upgrades]（含全部请求头，测试据此断言「没有 Origin」「没带凭证头」「重连带回了 cookie」）。
 *   路径不是 /acp 回 404；不是升级回 426；[requiredToken] 不为空而 `Authorization: Bearer <凭证>` 对不上回 401（§1.18 A 的默认鉴权）
 *   `{"ok":false,"code":"PAIRING_REQUIRED"}`；[holdReconnect] 为真时回 503（模拟电脑暂时连不上，引擎停在「重连中」）。
 * - 101 应答带 `Acp-Connection-Id` 和 `Set-Cookie: [COOKIE]`（RFD：客户端要在重连时带回）。
 *
 * 【方法】
 * - `initialize`：protocolVersion 1；agentCapabilities 声明 loadSession、sessionCapabilities.list / resume；
 *   `agentCapabilities._meta["dev.agentsoul/ext"]` 声明扩展；默认目录 [DEFAULT_CWD] 同时写在结果 `_meta`、
 *   `agentCapabilities._meta` 和扩展声明的 `defaultCwd` 里（引擎从哪一处读都能拿到）；agentInfo 的 title 是 [DESKTOP_TITLE]。
 * - `session/list`：按创建顺序（3 个种子会话在前），每页 [PAGE_SIZE] 条，游标 `page:<偏移>`，还有下一页才给 nextCursor。
 * - `session/new`：id 是 `sess_<tag>_new_<n>`（[tag] 每个实例随机，换一个假 agent 不会和状态中心里上一个用例的会话撞），
 *   回 configOptions：一个 category = model 的 select（[CONFIG_MODEL]）、一个 category = thought_level 的 select（[CONFIG_EFFORT]）。
 * - `session/load`：逐条回放历史，每一片 `_meta["dev.agentsoul/seq"]` 带帧号；认 `_meta["dev.agentsoul/afterSeq"]`；
 *   手机发过的用户消息回放成两片，第一片的 `_meta` 带回 `dev.agentsoul/requestId`。回完以后把还挂着的请求换新 id 重发。
 * - `session/resume`：不回放，只接回会话（同样换新 id 重发挂着的请求）。
 * - `session/prompt`：取一段脚本（[enqueue] 排的，没有就用 [defaultScript]）在单独的线程上跑，见 [Turn]、[Scripts]。
 *   实时推的分片不带 seq，但都记进历史（带 seq），之后 load 能回放出来。usage_update 不进历史。
 * - `session/cancel`：在跑的回合收到取消；等挂着的审批 / 提问被答掉（最多 [SETTLE_MS]），以 cancelled 收尾。
 *   `$/cancel_request` 针对 prompt 的：回 -32800。
 * - `session/set_config_option`：值不在列表里回 -32602；设好回整份 configOptions，再推一条 config_option_update。
 * - agent → 手机：`session/request_permission`、`elicitation/create`（form / url）、通知 `elicitation/complete`（[completeUrl]）、
 *   扩展通知 `_dev.agentsoul/affect`（每轮开头一条）。
 *
 * 【断线】[dropConnections] 直接关 TCP（不发关闭帧，模拟断网）。回合不跟着连接走：挂着的审批照样等，
 * 手机重连后一 load / resume 这个会话，就把还没答的请求换一个新的 JSON-RPC id 重发（[resent] 里记着新旧 id）。
 * prompt 的结果回给发 prompt 的那条连接，它已经断了就丢掉（[turnEnds] 里 delivered = false）。
 *
 * 【记录】收到的每条消息（请求、通知、答复）按到达顺序记在 [inbound]（index 就是先后），agent 发出的请求在 [sentRequests]，
 * 手机的答复在 [answers]（能直接看审批答了哪个 optionId 还是 cancelled、提问答了什么、表单内容合不合 schema）。
 */
class UiMockAcpAgent(
    /** 不为空时，升级请求的 `Authorization` 头必须是 `Bearer <它>`，否则 401。只用带 FAKE 的假值（[FAKE_TOKEN]）。 */
    val requiredToken: String? = null,
) : Closeable {

    private val server = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    val port: Int = server.localPort
    val url: String get() = "ws://127.0.0.1:$port$PATH"

    /** 这个实例的记号（6 个小写字母），拼进会话 id。 */
    val tag: String = (1..6).map { ('a'..'z').random() }.joinToString("")

    /** 为真时升级请求一律回 503：电脑暂时连不上，引擎停在「重连中」。[allowReconnect] 放开。 */
    @Volatile var holdReconnect = false

    /** 没有排脚本时，prompt 用这一段。 */
    @Volatile var defaultScript: Script = Scripts.ECHO

    // —— 记录（测试断言用）——

    /** 每一次升级请求（含被拒的），按到达顺序。 */
    val upgrades = CopyOnWriteArrayList<Upgrade>()

    /** 收到的每一条消息，按到达顺序；[Inbound.index] 就是先后次序。 */
    val inbound = CopyOnWriteArrayList<Inbound>()

    /** agent 发出的请求（含断线后换新 id 重发的）。 */
    val sentRequests = CopyOnWriteArrayList<AgentRequest>()

    /** 手机对 agent 请求的答复（含回合结束后才到的，[Answer.late] 为真）。 */
    val answers = CopyOnWriteArrayList<Answer>()

    /** 每一轮怎么收尾的。 */
    val turnEnds = CopyOnWriteArrayList<TurnEnd>()

    /** session/new 建出来的会话 id，按先后。 */
    val createdSessions = CopyOnWriteArrayList<String>()

    /** 回完了几次 session/load（回放分片已经发完、结果已经回了）。 */
    val servedLoads = AtomicInteger()

    /** 收到过几个 Ping。 */
    val pings = AtomicInteger()

    // —— 内部状态 ——

    private val closed = AtomicBoolean(false)
    private val lock = Any()
    private val logLock = Any()
    private val conns = CopyOnWriteArrayList<Conn>()
    private val connSeq = AtomicInteger()
    private val requestSeq = AtomicInteger()
    private val sessions = LinkedHashMap<String, Session>() // lock
    private var newSessionCount = 0 // lock
    private val pendingById = ConcurrentHashMap<String, Pending>()
    private val urlPending = ConcurrentHashMap<String, Pending>()
    private val scripts = ConcurrentLinkedQueue<Script>()
    private val released: MutableSet<String> = ConcurrentHashMap.newKeySet()

    // 放在所有字段之后：监听线程启动前，上面的字段都已经初始化好
    init {
        val seed = Session("sess_${tag}_seed_1", DEFAULT_CWD, "种子会话一（FAKE）")
        recordHistory(seed, textChunk("user_message_chunk", "你好", "m_${tag}_seed_u1"))
        recordHistory(seed, textChunk("agent_message_chunk", "你好，我在。", "m_${tag}_seed_a1"))
        sessions[seed.id] = seed
        sessions["sess_${tag}_seed_2"] = Session("sess_${tag}_seed_2", DEFAULT_CWD, "种子会话二（FAKE）")
        sessions["sess_${tag}_seed_3"] = Session("sess_${tag}_seed_3", DEFAULT_CWD, null)
        thread(isDaemon = true, name = "fake-acp-accept") { acceptLoop() }
    }

    // —— 记录的样子 ——

    /** 一次升级请求。[headers] 的键都是小写。[status] 是我们回的状态码（101 = 升级成功）。 */
    data class Upgrade(val method: String, val path: String, val query: String, val headers: Map<String, String>, val status: Int) {
        fun header(name: String): String? = headers[name.lowercase()]
    }

    /** 收到的一条消息。[conn] 是第几条连接（从 1 数）。 */
    data class Inbound(val index: Int, val conn: Int, val msg: JSONObject) {
        val method: String? get() = msg.acpStr("method")
        val isNotification: Boolean get() = method != null && !msg.has("id")
        val params: JSONObject? get() = msg.optJSONObject("params")
        val sessionId: String? get() = params?.acpStr("sessionId")
    }

    /** agent 发出的一个请求。[resentFrom] 不为空表示这是断线后换新 id 重发的，值是旧 id。 */
    data class AgentRequest(val id: String, val method: String, val params: JSONObject, val conn: Int, val resentFrom: String?)

    /** 手机的一个答复。[index] 是它在 [inbound] 里的位置；[request] 是它答的那个请求（不认识的 id 为空）。 */
    data class Answer(val index: Int, val request: AgentRequest?, val msg: JSONObject, val late: Boolean) {
        val result: JSONObject? get() = msg.optJSONObject("result")

        /** 审批：`selected` / `cancelled`。 */
        val outcome: String? get() = result?.optJSONObject("outcome")?.acpStr("outcome")

        /** 审批选了哪个 optionId。 */
        val optionId: String? get() = result?.optJSONObject("outcome")?.acpStr("optionId")

        /** 提问：`accept` / `decline` / `cancel`。 */
        val action: String? get() = result?.acpStr("action")
        val content: JSONObject? get() = result?.optJSONObject("content")

        /** 表单内容对照提问时给的 schema 校验出的问题；空表示合规。 */
        val problems: List<String>
            get() {
                val schema = request?.params?.optJSONObject("requestedSchema") ?: return listOf("这不是表单提问的答复")
                return validateForm(schema, result?.opt("content"))
            }
    }

    /** 一轮的收尾。[delivered] = prompt 的结果送到了发它的那条连接（断线后为 false）。 */
    data class TurnEnd(val sessionId: String, val n: Int, val stopReason: String?, val errorCode: Int?, val delivered: Boolean)

    data class PermissionOption(val optionId: String, val name: String, val kind: String)

    data class PlanEntry(val content: String, val priority: String, val status: String)

    sealed interface PermissionAnswer {
        data class Selected(val optionId: String) : PermissionAnswer
        data object Cancelled : PermissionAnswer
        data class Failed(val raw: JSONObject) : PermissionAnswer
    }

    /** 提问的答复。[problems] 是表单内容对照 schema 的问题（只在 accept 时校验）。 */
    data class ElicitAnswer(val action: String, val content: JSONObject?, val problems: List<String>)

    /** url 提问的结局：手机怎么答的（可能没答），以及网页那边有没有完成（[completeUrl]）。 */
    data class UrlOutcome(val answer: ElicitAnswer?, val completed: Boolean)

    /** 回合被取消（session/cancel、$/cancel_request、等太久、假 agent 关了）。脚本不用接，交给回合收尾。 */
    class TurnCancelled internal constructor(val kind: String) : RuntimeException("回合被取消：$kind")

    /** 一段回合脚本：在回合自己的线程上跑，可以阻塞等手机答复。正常返回就以 end_turn 收尾。 */
    fun interface Script {
        fun run(t: Turn)
    }

    // —— 测试用的开关和查询 ——

    /** 给接下来的 prompt 排脚本，一轮用一段。 */
    fun enqueue(vararg s: Script) {
        s.forEach { scripts.add(it) }
    }

    /** 放行脚本里的检查点（[Turn.checkpoint]）。先放行后到达也算。 */
    fun release(name: String) {
        released.add(name)
        liveTurns().forEach { it.wake() }
    }

    /** 模拟断网：关掉所有连接（不发关闭帧）。[hold] 为真时之后的重连一律回 503，直到 [allowReconnect]。 */
    fun dropConnections(hold: Boolean = false) {
        holdReconnect = hold
        conns.forEach { it.drop() }
    }

    fun allowReconnect() {
        holdReconnect = false
    }

    /** 网页那边完成了：对挂着它的会话发 `elicitation/complete`，回合接着往下走。没有这个提问返回 false。 */
    fun completeUrl(elicitationId: String): Boolean {
        val p = urlPending.remove(elicitationId) ?: return false
        p.turn.session.conn?.send(rpcNotification("elicitation/complete", JSONObject().put("elicitationId", elicitationId)))
        p.turn.completedUrls.add(elicitationId)
        if (p.answer == null) {
            p.abandoned = true
            pendingById.remove(p.id)
        }
        p.turn.wake()
        return true
    }

    /** 现在开着的连接数。 */
    val openConnections: Int get() = conns.count { it.open }

    /** 最近一次 initialize 的参数（看客户端声明了什么能力）。 */
    fun initializeParams(): JSONObject? = received("initialize").lastOrNull()?.params

    /** 收到的某个方法的请求或通知。 */
    fun received(method: String): List<Inbound> = inbound.filter { it.method == method }

    /** 某个会话收到的 session/prompt 参数。 */
    fun prompts(sessionId: String): List<JSONObject> =
        received("session/prompt").mapNotNull { it.params }.filter { it.acpStr("sessionId") == sessionId }

    fun permissionAnswers(): List<Answer> = answers.filter { it.request?.method == "session/request_permission" }

    fun elicitationAnswers(): List<Answer> = answers.filter { it.request?.method == "elicitation/create" }

    /** 断线后换新 id 重发的请求。 */
    fun resent(): List<AgentRequest> = sentRequests.filter { it.resentFrom != null }

    /** 失败信息里带上的一句现场。 */
    fun describe(): String {
        val recent = inbound.toList().takeLast(14).joinToString(" ") { it.method ?: "答复(${it.msg.opt("id")})" }
        val ends = turnEnds.joinToString(",") { "${it.sessionId.substringAfterLast('_')}#${it.n}:${it.stopReason ?: it.errorCode}" }
        return "升级=${upgrades.map { it.status }} 开着的连接=$openConnections 最近收到=[$recent] 收尾=[$ends] 重发=${resent().size}"
    }

    override fun close() {
        if (!closed.compareAndSet(false, true)) return
        try { server.close() } catch (ignored: Exception) { }
        conns.forEach { it.drop() }
        liveTurns().forEach { it.wake() }
    }

    // —— 连接 ——

    private fun acceptLoop() {
        while (!server.isClosed) {
            val s = try {
                server.accept()
            } catch (e: IOException) {
                break
            }
            thread(isDaemon = true, name = "fake-acp-conn") { serve(s) }
        }
    }

    private fun serve(sock: Socket) {
        var conn: Conn? = null
        try {
            sock.tcpNoDelay = true
            val input = BufferedInputStream(sock.getInputStream())
            val out = BufferedOutputStream(sock.getOutputStream())
            val head = readHead(input) ?: return
            val up = parseUpgrade(head)
            val accept = up.header("sec-websocket-key")?.let { acceptKey(it) }
            val status = decide(up, accept != null)
            upgrades.add(up.copy(status = status))
            if (status != 101 || accept == null) {
                writeRejection(out, status)
                return
            }
            val c = Conn(connSeq.incrementAndGet(), sock, out)
            conn = c
            c.handshake(accept)
            conns.add(c)
            try {
                readLoop(c, input)
            } catch (e: ProtocolError) {
                c.fail(e.code)
            }
        } catch (e: IOException) {
            // 对端断开，或者我们自己关掉了：正常
        } finally {
            conn?.open = false
            try { sock.close() } catch (ignored: Exception) { }
        }
    }

    private fun parseUpgrade(head: String): Upgrade {
        val lines = head.split("\r\n")
        val first = lines.first().split(" ")
        val target = first.getOrElse(1) { "/" }
        val headers = LinkedHashMap<String, String>()
        for (l in lines.drop(1)) {
            val i = l.indexOf(':')
            if (i <= 0) continue
            val k = l.substring(0, i).trim().lowercase()
            val v = l.substring(i + 1).trim()
            headers[k] = headers[k]?.let { "$it, $v" } ?: v
        }
        return Upgrade(first.getOrElse(0) { "" }, target.substringBefore('?'), target.substringAfter('?', ""), headers, 0)
    }

    private fun decide(up: Upgrade, hasKey: Boolean): Int {
        val wantsUpgrade = up.header("upgrade").equals("websocket", ignoreCase = true) &&
            up.header("connection").orEmpty().split(',').any { it.trim().equals("upgrade", ignoreCase = true) }
        return when {
            up.path != PATH -> 404
            !wantsUpgrade -> 426
            up.method != "GET" || !hasKey || up.header("sec-websocket-version") != "13" -> 400
            requiredToken != null && up.header("authorization") != "Bearer $requiredToken" -> 401
            holdReconnect || closed.get() -> 503
            else -> 101
        }
    }

    private fun writeRejection(out: OutputStream, status: Int) {
        val (reason, code) = when (status) {
            401 -> "Unauthorized" to "PAIRING_REQUIRED"
            404 -> "Not Found" to "NOT_FOUND"
            426 -> "Upgrade Required" to "UPGRADE_REQUIRED"
            503 -> "Service Unavailable" to "BUSY"
            else -> "Bad Request" to "BAD_UPGRADE"
        }
        val body = JSONObject().put("ok", false).put("code", code).put("hint", "测试用假 agent（FAKE）").toString().toByteArray(Charsets.UTF_8)
        out.write("HTTP/1.1 $status $reason\r\nContent-Type: application/json\r\nContent-Length: ${body.size}\r\nConnection: close\r\n\r\n".toByteArray(Charsets.US_ASCII))
        out.write(body)
        out.flush()
    }

    /** 一条升级好的 WebSocket。写帧加锁；[drop] 模拟断网。 */
    internal inner class Conn(val id: Int, private val sock: Socket, private val out: BufferedOutputStream) {
        @Volatile var open = true

        fun handshake(accept: String) {
            val text = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n" +
                "Sec-WebSocket-Accept: $accept\r\nAcp-Connection-Id: ${UUID.randomUUID()}\r\n" +
                "Set-Cookie: $COOKIE; Path=/; HttpOnly\r\n\r\n"
            synchronized(this) {
                out.write(text.toByteArray(Charsets.US_ASCII))
                out.flush()
            }
        }

        fun send(msg: JSONObject): Boolean = sendFrame(OP_TEXT, msg.toString().toByteArray(Charsets.UTF_8))

        fun sendFrame(op: Int, payload: ByteArray): Boolean {
            synchronized(this) {
                if (!open) return false
                return try {
                    writeFrame(out, op, payload)
                    true
                } catch (e: IOException) {
                    open = false
                    false
                }
            }
        }

        /** 不发关闭帧，直接关 TCP。 */
        fun drop() {
            open = false
            try { sock.close() } catch (ignored: Exception) { }
        }

        /** 协议错误：发关闭帧（带码）再关。 */
        fun fail(code: Int) {
            sendFrame(OP_CLOSE, closePayload(code))
            drop()
        }

        /** 对方发了关闭帧：回同样的码再关。 */
        fun closeReply(payload: ByteArray) {
            sendFrame(OP_CLOSE, payload.copyOf(minOf(2, payload.size)))
            drop()
        }
    }

    private class Frame(val fin: Boolean, val op: Int, val payload: ByteArray)

    private class ProtocolError(val code: Int, why: String) : IOException(why)

    private fun readLoop(c: Conn, input: InputStream) {
        var fragOp = 0
        val frag = ByteArrayOutputStream()
        while (c.open && !closed.get()) {
            val f = readFrame(input) ?: return
            when {
                f.op >= 0x8 -> {
                    if (!f.fin || f.payload.size > 125) throw ProtocolError(1002, "控制帧不能分片、不能超过 125 字节")
                    when (f.op) {
                        OP_CLOSE -> {
                            c.closeReply(f.payload)
                            return
                        }
                        OP_PING -> {
                            pings.incrementAndGet()
                            c.sendFrame(OP_PONG, f.payload)
                        }
                        OP_PONG -> Unit
                        else -> throw ProtocolError(1002, "不认识的控制帧 ${f.op}")
                    }
                }
                f.op == OP_CONT -> {
                    if (fragOp == 0) throw ProtocolError(1002, "没有开头的续帧")
                    frag.write(f.payload)
                    if (frag.size() > MAX_MESSAGE) throw ProtocolError(1009, "消息太大")
                    if (f.fin) {
                        val op = fragOp
                        fragOp = 0
                        val all = frag.toByteArray()
                        frag.reset()
                        if (op == OP_TEXT) onText(c, all)
                    }
                }
                f.op == OP_TEXT || f.op == OP_BINARY -> {
                    if (fragOp != 0) throw ProtocolError(1002, "上一条分片消息还没完")
                    if (f.fin) {
                        // 二进制帧按 RFD 忽略
                        if (f.op == OP_TEXT) onText(c, f.payload)
                    } else {
                        fragOp = f.op
                        frag.reset()
                        frag.write(f.payload)
                    }
                }
                else -> throw ProtocolError(1002, "不认识的数据帧 ${f.op}")
            }
        }
    }

    private fun readFrame(input: InputStream): Frame? {
        val b0 = input.read()
        if (b0 < 0) return null
        val b1 = input.read()
        if (b1 < 0) return null
        if ((b0 and 0x70) != 0) throw ProtocolError(1002, "没协商扩展却置了 RSV 位")
        if ((b1 and 0x80) == 0) throw ProtocolError(1002, "客户端的帧必须带掩码")
        var len = (b1 and 0x7f).toLong()
        if (len == 126L) len = readUnsigned(input, 2) else if (len == 127L) len = readUnsigned(input, 8)
        if (len < 0 || len > MAX_MESSAGE) throw ProtocolError(1009, "消息太大")
        val mask = readExactly(input, 4)
        val payload = readExactly(input, len.toInt())
        for (i in payload.indices) payload[i] = (payload[i].toInt() xor mask[i and 3].toInt()).toByte()
        return Frame((b0 and 0x80) != 0, b0 and 0x0f, payload)
    }

    // —— 消息分发 ——

    private fun onText(c: Conn, bytes: ByteArray) {
        val parsed = try {
            JSONTokener(String(bytes, Charsets.UTF_8)).nextValue()
        } catch (e: JSONException) {
            null
        }
        if (parsed !is JSONObject) {
            // ACP 不用 JSON 数组批量：数组和别的值都算 Invalid request
            respond(c, if (parsed == null) rpcError(JSONObject.NULL, -32700, "Parse error") else rpcError(JSONObject.NULL, -32600, "Invalid request"))
            return
        }
        val index = log(c, parsed)
        val method = parsed.acpStr("method")
        val hasId = parsed.has("id")
        when {
            method != null && hasId -> handleRequest(c, parsed.get("id"), method, parsed.optJSONObject("params"))
            method != null -> handleNotification(method, parsed.optJSONObject("params"))
            hasId && (parsed.has("result") || parsed.has("error")) -> handleResponse(parsed, index)
            else -> respond(c, rpcError(parsed.opt("id") ?: JSONObject.NULL, -32600, "Invalid request"))
        }
    }

    private fun log(c: Conn, msg: JSONObject): Int = synchronized(logLock) {
        val i = inbound.size
        inbound.add(Inbound(i, c.id, msg))
        i
    }

    private fun handleRequest(c: Conn, id: Any, method: String, p: JSONObject?) {
        when (method) {
            "initialize" -> respond(c, rpcResult(id, initializeResult()))
            "session/list" -> onList(c, id, p ?: JSONObject())
            "session/new" -> onNew(c, id, p)
            "session/load" -> onLoad(c, id, p)
            "session/resume" -> onResume(c, id, p)
            "session/prompt" -> onPrompt(c, id, p)
            "session/set_config_option" -> onSetConfig(c, id, p)
            EXT_LEDGER_STATS -> respond(c, rpcResult(id, JSONObject().put("rows", 3)))
            else -> respond(c, rpcError(id, -32601, "Method not found"))
        }
    }

    private fun handleNotification(method: String, p: JSONObject?) {
        when (method) {
            "session/cancel" -> {
                val sid = p?.acpStr("sessionId") ?: return
                session(sid)?.let { s -> synchronized(lock) { s.turn } }?.cancel(CANCEL_SESSION)
            }
            CANCEL_REQUEST -> {
                val rid = p?.opt("requestId")?.toString() ?: return
                liveTurns().firstOrNull { it.promptId.toString() == rid }?.cancel(CANCEL_PROMPT_REQUEST)
            }
            // 其余通知（含扩展通知）记下就好
        }
    }

    private fun handleResponse(msg: JSONObject, index: Int) {
        val id = msg.opt("id")?.toString().orEmpty()
        val req = sentRequests.lastOrNull { it.id == id }
        val p = pendingById.remove(id)
        val live = p != null && !p.abandoned && p.answer == null
        answers.add(Answer(index, req, msg, late = !live))
        if (p != null && live) {
            p.answer = msg
            p.turn.wake()
        }
    }

    private fun initializeResult(): JSONObject {
        val ext = JSONObject().put("version", 1)
            .put("methods", JSONArray().put(EXT_LEDGER_STATS))
            .put("notifications", JSONArray().put(EXT_AFFECT))
            .put("defaultCwd", DEFAULT_CWD)
        return JSONObject()
            .put("protocolVersion", 1)
            .put(
                "agentCapabilities",
                JSONObject()
                    .put("loadSession", true)
                    .put("promptCapabilities", JSONObject().put("image", false).put("audio", false).put("embeddedContext", false))
                    .put("mcpCapabilities", JSONObject().put("http", false).put("sse", false))
                    .put("sessionCapabilities", JSONObject().put("list", JSONObject()).put("resume", JSONObject()))
                    .put("_meta", JSONObject().put(META_EXT, ext).put(META_DEFAULT_CWD, DEFAULT_CWD)),
            )
            .put("authMethods", JSONArray())
            .put("agentInfo", JSONObject().put("name", AGENT_NAME).put("title", DESKTOP_TITLE).put("version", AGENT_VERSION))
            .put("_meta", JSONObject().put(META_DEFAULT_CWD, DEFAULT_CWD))
    }

    private fun onList(c: Conn, id: Any, p: JSONObject) {
        val cursor = p.acpStr("cursor")
        val cwd = p.acpStr("cwd")
        val offset = if (cursor == null) 0 else Regex("^page:(\\d+)$").matchEntire(cursor)?.groupValues?.get(1)?.toIntOrNull() ?: return invalid(c, id)
        val all = synchronized(lock) { sessions.values.filter { cwd == null || it.cwd == cwd } }
        val arr = JSONArray()
        for (s in all.drop(offset).take(PAGE_SIZE)) {
            arr.put(JSONObject().put("sessionId", s.id).put("cwd", s.cwd).put("title", s.title ?: JSONObject.NULL).put("updatedAt", UPDATED_AT))
        }
        val r = JSONObject().put("sessions", arr)
        if (offset + PAGE_SIZE < all.size) r.put("nextCursor", "page:${offset + PAGE_SIZE}")
        respond(c, rpcResult(id, r))
    }

    private fun onNew(c: Conn, id: Any, p: JSONObject?) {
        if (p == null) return invalid(c, id)
        val cwd = p.acpStr("cwd") ?: return invalid(c, id)
        val s = synchronized(lock) {
            newSessionCount += 1
            Session("sess_${tag}_new_$newSessionCount", cwd, null).also {
                it.conn = c
                sessions[it.id] = it
            }
        }
        createdSessions.add(s.id)
        respond(c, rpcResult(id, JSONObject().put("sessionId", s.id).put("configOptions", configOptions(s))))
    }

    private fun onLoad(c: Conn, id: Any, p: JSONObject?) {
        if (p == null) return invalid(c, id)
        val s = p.acpStr("sessionId")?.let { session(it) } ?: return notFound(c, id)
        val after = (p.optJSONObject("_meta")?.opt(META_AFTER_SEQ) as? Number)?.toLong()
        val replay = synchronized(lock) {
            s.history.filter { after == null || (it.optJSONObject("_meta")?.optLong(META_SEQ) ?: 0L) > after }.map { JSONObject(it.toString()) }
        }
        for (u in replay) c.send(rpcNotification("session/update", JSONObject().put("sessionId", s.id).put("update", u)))
        respond(c, rpcResult(id, JSONObject().put("configOptions", configOptions(s))))
        servedLoads.incrementAndGet()
        attach(s, c)
    }

    private fun onResume(c: Conn, id: Any, p: JSONObject?) {
        if (p == null) return invalid(c, id)
        val s = p.acpStr("sessionId")?.let { session(it) } ?: return notFound(c, id)
        respond(c, rpcResult(id, JSONObject().put("configOptions", configOptions(s))))
        attach(s, c)
    }

    private fun onPrompt(c: Conn, id: Any, p: JSONObject?) {
        if (p == null) return invalid(c, id)
        val sid = p.acpStr("sessionId") ?: return invalid(c, id)
        val blocks = p.optJSONArray("prompt") ?: return invalid(c, id)
        val text = StringBuilder()
        for (i in 0 until blocks.length()) {
            val b = blocks.optJSONObject(i)
            if (b != null && b.acpStr("type") == "text") text.append(b.acpStr("text").orEmpty())
        }
        val requestId = p.optJSONObject("_meta")?.acpStr(META_REQUEST_ID)
        val turn = synchronized(lock) {
            val s = sessions[sid] ?: return notFound(c, id)
            // 同一会话同时只跑一轮（规范没规定并发 prompt 怎么办，同 Node 版直接拒）
            if (s.turn != null) return respond(c, rpcError(id, -32602, "这个会话上一轮还没结束"))
            s.turns += 1
            Turn(s, c, id, text.toString(), requestId, s.turns).also {
                s.turn = it
                s.conn = c
                recordUser(s, it)
            }
        }
        turn.start(scripts.poll() ?: defaultScript)
    }

    private fun onSetConfig(c: Conn, id: Any, p: JSONObject?) {
        if (p == null) return invalid(c, id)
        val s = p.acpStr("sessionId")?.let { session(it) } ?: return notFound(c, id)
        val configId = p.acpStr("configId")
        // 绝不收列表外的值（规范：select 的值必须在 options 里）
        val value = p.opt("value") as? String ?: return invalid(c, id)
        val ok = synchronized(lock) {
            when {
                configId == CONFIG_MODEL && MODELS.any { it.first == value } -> {
                    s.model = value
                    true
                }
                configId == CONFIG_EFFORT && EFFORTS.any { it.first == value } -> {
                    s.effort = value
                    true
                }
                else -> false
            }
        }
        if (!ok) return invalid(c, id)
        respond(c, rpcResult(id, JSONObject().put("configOptions", configOptions(s))))
        val push = JSONObject().put("sessionUpdate", "config_option_update").put("configOptions", configOptions(s))
        (s.conn ?: c).send(rpcNotification("session/update", JSONObject().put("sessionId", s.id).put("update", push)))
    }

    // —— 会话 ——

    internal class Session(val id: String, val cwd: String, val title: String?) {
        /** 历史：session/update 的 update 原样（`_meta` 里加了 seq），load 时按序回放。 */
        val history = mutableListOf<JSONObject>()
        var turns = 0
        var turn: Turn? = null

        /** 最近一次挂上这个会话的连接：流式更新和 agent 请求都发给它。 */
        @Volatile var conn: Conn? = null
        @Volatile var model = "fake-model-a"
        @Volatile var effort = "medium"
    }

    /** agent 发出、还在等答复的一个请求。断线重发时 [id] 会换。 */
    internal class Pending(val turn: Turn, val method: String, val params: JSONObject) {
        @Volatile var id: String = ""
        @Volatile var sentTo: Conn? = null
        @Volatile var answer: JSONObject? = null
        @Volatile var abandoned = false
    }

    private fun session(sid: String): Session? = synchronized(lock) { sessions[sid] }

    private fun liveTurns(): List<Turn> = synchronized(lock) { sessions.values.mapNotNull { it.turn } }

    private fun nextRequestId(): String = "agent-${requestSeq.incrementAndGet()}"

    /** 把会话挂到这条连接上；还没答的 agent 请求当初发给的是别的连接的，换一个新 id 重发。 */
    private fun attach(s: Session, c: Conn) {
        val resend = synchronized(lock) {
            s.conn = c
            s.turn?.pending?.filter { it.answer == null && !it.abandoned && it.sentTo !== c }.orEmpty()
        }
        for (p in resend) {
            val old = p.id
            val nid = nextRequestId()
            pendingById.remove(old)
            p.id = nid
            p.sentTo = c
            pendingById[nid] = p
            sentRequests.add(AgentRequest(nid, p.method, p.params, c.id, old))
            c.send(rpcRequest(nid, p.method, p.params))
        }
    }

    /** 记进历史（带 seq）。传进来的对象不动，存一份拷贝。 */
    private fun recordHistory(s: Session, u: JSONObject) {
        synchronized(lock) {
            val copy = JSONObject(u.toString())
            val meta = copy.optJSONObject("_meta") ?: JSONObject().also { copy.put("_meta", it) }
            meta.put(META_SEQ, s.history.size + 1)
            s.history.add(copy)
        }
    }

    /** 手机发来的用户消息记进历史：回放时分两片，第一片的 `_meta` 带回 requestId（电脑端适配器要求第 3 条）。 */
    private fun recordUser(s: Session, t: Turn) {
        splitCodePoints(t.text, 2).forEachIndexed { i, part ->
            val u = textChunk("user_message_chunk", part, "m_${s.id}_${t.n}_u")
            if (i == 0 && t.requestId != null) u.put("_meta", JSONObject().put(META_REQUEST_ID, t.requestId))
            recordHistory(s, u)
        }
    }

    private fun configOptions(s: Session): JSONArray {
        val models = JSONArray()
        MODELS.forEach { (v, n) -> models.put(JSONObject().put("value", v).put("name", n)) }
        val efforts = JSONArray()
        EFFORTS.forEach { (v, n) -> efforts.put(JSONObject().put("value", v).put("name", n)) }
        return JSONArray()
            .put(JSONObject().put("id", CONFIG_MODEL).put("name", "模型").put("category", "model").put("type", "select").put("currentValue", s.model).put("options", models))
            .put(JSONObject().put("id", CONFIG_EFFORT).put("name", "思考档位").put("category", "thought_level").put("type", "select").put("currentValue", s.effort).put("options", efforts))
    }

    // —— 回合 ——

    /**
     * 一次 session/prompt。脚本在它自己的线程上跑；要等手机答复时阻塞，取消（session/cancel、$/cancel_request）
     * 会让阻塞的地方抛 [TurnCancelled]，由回合收尾：等挂着的请求被答掉，没收尾的工具调用记失败，回 cancelled（或 -32800）。
     */
    inner class Turn internal constructor(
        internal val session: Session,
        /** 发 prompt 的连接：结果回给它。 */
        internal val conn: Conn,
        internal val promptId: Any,
        /** prompt 里 text 块拼起来的文字。 */
        val text: String,
        /** prompt 的 `_meta["dev.agentsoul/requestId"]`。 */
        val requestId: String?,
        /** 这个会话的第几轮（从 1 数）。 */
        val n: Int,
    ) {
        val sessionId: String get() = session.id
        internal val pending = CopyOnWriteArrayList<Pending>()
        internal val completedUrls: MutableSet<String> = ConcurrentHashMap.newKeySet()
        private val wakeups = LinkedBlockingQueue<Unit>()
        private val openTools = LinkedHashSet<String>()
        private val ended = AtomicBoolean(false)
        private var segment = 1
        @Volatile private var cancelKind: String? = null

        internal fun wake() {
            wakeups.offer(Unit)
        }

        internal fun cancel(kind: String) {
            if (cancelKind == null) cancelKind = kind
            wake()
        }

        internal fun start(script: Script) {
            thread(isDaemon = true, name = "fake-acp-turn-$n") { runScript(script) }
        }

        // —— 脚本能用的步骤 ——

        fun thought(text: String) {
            update(textChunk("agent_thought_chunk", text, messageId("t")))
        }

        /** 一段回复。[chunks] > 1 时拆成几片流式推，片间隔 [delayMs]。 */
        fun say(text: String, chunks: Int = 1, delayMs: Long = 0) {
            splitCodePoints(text, chunks).forEachIndexed { i, part ->
                if (i > 0 && delayMs > 0) pause(delayMs)
                update(textChunk("agent_message_chunk", part, messageId("a")))
            }
        }

        /** 开始一个工具调用。之后的回复算新的一段（新的 messageId）。 */
        fun toolCall(id: String, title: String, kind: String, status: String = "pending", rawInput: JSONObject? = null) {
            val u = JSONObject().put("sessionUpdate", "tool_call").put("toolCallId", id).put("title", title).put("kind", kind).put("status", status)
            if (rawInput != null) u.put("rawInput", rawInput)
            update(u)
            openTools.add(id)
            segment += 1
        }

        fun toolUpdate(id: String, status: String, text: String? = null, pointers: List<String> = emptyList()) {
            update(toolUpdateJson(id, status, text, pointers))
            if (status == "completed" || status == "failed") openTools.remove(id)
        }

        fun plan(vararg entries: PlanEntry) {
            val arr = JSONArray()
            entries.forEach { e -> arr.put(JSONObject().put("content", e.content).put("priority", e.priority).put("status", e.status)) }
            update(JSONObject().put("sessionUpdate", "plan").put("entries", arr))
        }

        fun usage(used: Long, size: Long, costAmount: Double? = null, costCurrency: String? = null) {
            val u = JSONObject().put("sessionUpdate", "usage_update").put("used", used).put("size", size)
            if (costAmount != null && costCurrency != null) u.put("cost", JSONObject().put("amount", costAmount).put("currency", costCurrency))
            update(u, record = false)
        }

        /** 扩展通知（`_dev.agentsoul/…`），不进历史。 */
        fun ext(method: String, params: JSONObject) {
            checkCancel()
            session.conn?.send(rpcNotification(method, params))
        }

        /** 发审批并等手机答。 */
        fun permission(toolCallId: String, title: String, kind: String, options: List<PermissionOption>, level: String? = null): PermissionAnswer {
            val opts = JSONArray()
            options.forEach { o -> opts.put(JSONObject().put("optionId", o.optionId).put("name", o.name).put("kind", o.kind)) }
            val params = JSONObject().put("sessionId", session.id)
                .put("toolCall", JSONObject().put("toolCallId", toolCallId).put("title", title).put("kind", kind).put("status", "pending"))
                .put("options", opts)
            if (level != null) params.put("_meta", JSONObject().put(META_LEVEL, level))
            val p = request("session/request_permission", params)
            await("审批答复") { p.answer != null }
            val outcome = p.answer?.optJSONObject("result")?.optJSONObject("outcome")
            return when (outcome?.acpStr("outcome")) {
                "selected" -> PermissionAnswer.Selected(outcome.acpStr("optionId").orEmpty())
                "cancelled" -> PermissionAnswer.Cancelled
                else -> PermissionAnswer.Failed(p.answer ?: JSONObject())
            }
        }

        /** 表单提问（form 模式），等手机答。accept 时顺手按 schema 校验内容。 */
        fun elicitForm(message: String, schema: JSONObject, toolCallId: String? = null): ElicitAnswer {
            val params = JSONObject().put("sessionId", session.id).put("mode", "form").put("message", message).put("requestedSchema", schema)
            if (toolCallId != null) params.put("toolCallId", toolCallId)
            val p = request("elicitation/create", params)
            await("提问答复") { p.answer != null }
            return parseElicit(p.answer, schema)
        }

        /**
         * 网址提问（url 模式）。等到手机答复或者网页那边完成（[completeUrl]）；手机答了 accept 的，再等网页那边完成
         * （accept 只表示同意打开，不表示办完了）。
         */
        fun elicitUrl(message: String, url: String, elicitationId: String): UrlOutcome {
            val params = JSONObject().put("sessionId", session.id).put("mode", "url").put("elicitationId", elicitationId).put("url", url).put("message", message)
            val p = request("elicitation/create", params)
            urlPending[elicitationId] = p
            await("网址提问答复或完成") { p.answer != null || elicitationId in completedUrls }
            val answer = p.answer?.let { parseElicit(it, null) }
            if (answer?.action == "accept") await("网页那边完成") { elicitationId in completedUrls }
            return UrlOutcome(answer, elicitationId in completedUrls)
        }

        /** 停在这里，等测试 [release] 同名检查点（等不到 [timeoutMs] 就接着走）。取消照样生效。 */
        fun checkpoint(name: String, timeoutMs: Long = 60_000) {
            val deadline = System.currentTimeMillis() + timeoutMs
            while (name !in released) {
                checkCancel()
                val left = deadline - System.currentTimeMillis()
                if (left <= 0) return
                wakeups.poll(minOf(left, POLL_MS), TimeUnit.MILLISECONDS)
            }
        }

        /** 以 [stopReason] 收尾（只生效一次；脚本正常返回时自动 end_turn）。 */
        fun end(stopReason: String) {
            finish(stopReason, null, null)
        }

        // —— 内部 ——

        private fun messageId(kind: String) = "m_${session.id}_${n}_$kind$segment"

        private fun update(u: JSONObject, record: Boolean = true) {
            checkCancel()
            emit(u, record)
        }

        private fun emit(u: JSONObject, record: Boolean) {
            if (record) recordHistory(session, u)
            session.conn?.send(rpcNotification("session/update", JSONObject().put("sessionId", session.id).put("update", u)))
        }

        private fun request(method: String, params: JSONObject): Pending {
            checkCancel()
            val p = Pending(this, method, params)
            val c = session.conn
            p.id = nextRequestId()
            p.sentTo = c
            pending.add(p)
            pendingById[p.id] = p
            sentRequests.add(AgentRequest(p.id, method, params, c?.id ?: 0, null))
            c?.send(rpcRequest(p.id, method, params))
            return p
        }

        private fun checkCancel() {
            cancelKind?.let { throw TurnCancelled(it) }
            if (closed.get()) throw TurnCancelled("closed")
        }

        private fun await(what: String, cond: () -> Boolean) {
            val deadline = System.currentTimeMillis() + BLOCK_MS
            while (!cond()) {
                checkCancel()
                val left = deadline - System.currentTimeMillis()
                if (left <= 0) throw TurnCancelled("等$what 超时")
                wakeups.poll(minOf(left, POLL_MS), TimeUnit.MILLISECONDS)
            }
        }

        private fun pause(ms: Long) {
            val deadline = System.currentTimeMillis() + ms
            while (true) {
                checkCancel()
                val left = deadline - System.currentTimeMillis()
                if (left <= 0) return
                wakeups.poll(minOf(left, POLL_MS), TimeUnit.MILLISECONDS)
            }
        }

        private fun runScript(script: Script) {
            try {
                ext(EXT_AFFECT, JSONObject().put("sessionId", session.id).put("mood", "calm"))
                script.run(this)
                end("end_turn")
            } catch (e: TurnCancelled) {
                settle(e.kind)
            } catch (e: Exception) {
                finish(null, -32603, "假 agent 脚本出错：${e.message}")
            }
        }

        /** 取消以后：等挂着的请求被答掉（手机发 session/cancel 时要把它们答成 cancelled），没收尾的工具记失败，再收尾。 */
        private fun settle(kind: String) {
            val deadline = System.currentTimeMillis() + SETTLE_MS
            while (pending.any { it.answer == null && !it.abandoned } && System.currentTimeMillis() < deadline && !closed.get()) {
                wakeups.poll(POLL_MS, TimeUnit.MILLISECONDS)
            }
            openTools.toList().forEach { emit(toolUpdateJson(it, "failed", null, emptyList()), record = true) }
            openTools.clear()
            if (kind == CANCEL_PROMPT_REQUEST) finish(null, -32800, "Request cancelled") else end("cancelled")
        }

        private fun finish(stopReason: String?, errorCode: Int?, errorMessage: String?) {
            if (!ended.compareAndSet(false, true)) return
            synchronized(lock) { if (session.turn === this) session.turn = null }
            for (p in pending) {
                if (p.answer == null) {
                    p.abandoned = true
                    pendingById.remove(p.id)
                }
            }
            urlPending.values.removeIf { it.turn === this }
            val msg = if (stopReason != null) {
                rpcResult(promptId, JSONObject().put("stopReason", stopReason))
            } else {
                rpcError(promptId, errorCode ?: -32603, errorMessage ?: "Internal error")
            }
            val delivered = conn.send(msg)
            turnEnds.add(TurnEnd(session.id, n, stopReason, errorCode, delivered))
        }
    }

    /**
     * 现成的脚本。测试按文字断言，所以文字都是 companion 里的常量。
     * - [ECHO]：默认。思考「想一想」、回复「收到：<原话>」、用量。
     * - [FULL]：完整一轮：思考 → 第一段回复 → 停在检查点 [CHECKPOINT_MID] → 工具调用（pending → in_progress → completed，带门牌）
     *   → 计划 → 第二段回复（分 3 片流式）→ 用量（带花费）。
     * - [permission]：编辑类工具调用 + 审批（L2）。[OPTIONS_WITH_REJECT_ONCE] 四个选项全给；[OPTIONS_WITHOUT_REJECT_ONCE] 没有 reject_once。
     *   选「允许一次」→ 工具完成、回 [PERM_DONE]；选「拒绝一次」→ 工具失败、回 [PERM_REJECTED]；答 cancelled / 回合取消 → cancelled 收尾。
     * - [FORM]：表单提问（[formSchema]：必填的称呼、整数年龄、单选饮品、开关、多选标签），accept 且合规回「好的，<称呼>。」，否则 [FORM_DECLINED]。
     * - [URL]：网址提问（[URL_TARGET]），等网页那边完成（[completeUrl]）回 [URL_DONE]，否则 [URL_ABORTED]。
     * - [SLOW]：说一句 [SLOW_TEXT] 然后一直等，只能被取消。
     */
    object Scripts {
        val ECHO: Script = Script { t ->
            t.thought("想一想")
            t.say("收到：${t.text}")
            t.usage(100L * t.n, 1000)
        }

        val FULL: Script = Script { t ->
            t.thought(FULL_THOUGHT)
            t.say(FULL_PART1)
            t.checkpoint(CHECKPOINT_MID)
            val call = "call_${t.n}"
            t.toolCall(call, TOOL_TITLE, "read", rawInput = JSONObject().put("limit", 3))
            t.toolUpdate(call, "in_progress")
            t.toolUpdate(call, "completed", text = TOOL_OUTPUT, pointers = listOf("墨:12"))
            t.plan(PlanEntry(PLAN_STEP, "high", "completed"), PlanEntry("回答", "medium", "in_progress"))
            t.say(FULL_PART2, chunks = 3, delayMs = 80)
            t.usage(1200, 200_000, 0.0123, "USD")
        }

        fun permission(rejectOnce: Boolean): Script = Script { t ->
            t.thought("这一步要改账本备注，先问一声")
            t.say("要改账本备注，先问你一声。")
            val call = "call_${t.n}"
            t.toolCall(call, PERM_TITLE, "edit", rawInput = JSONObject().put("note", "FAKE 备注"))
            val options = if (rejectOnce) OPTIONS_WITH_REJECT_ONCE else OPTIONS_WITHOUT_REJECT_ONCE
            val a = t.permission(call, PERM_TITLE, "edit", options, level = "L2")
            if (a is PermissionAnswer.Selected && a.optionId == OPT_ALLOW_ONCE) {
                t.toolUpdate(call, "in_progress")
                t.toolUpdate(call, "completed", text = "备注已改")
                t.say(PERM_DONE)
            } else if (a is PermissionAnswer.Selected && a.optionId == OPT_REJECT_ONCE) {
                t.toolUpdate(call, "failed")
                t.say(PERM_REJECTED)
            } else if (a is PermissionAnswer.Selected) {
                // 「总是允许 / 总是拒绝」手机不该发：照不做处理，测试从 answers 里看得出来
                t.toolUpdate(call, "failed")
                t.say("收到了手机不该发的选项 ${a.optionId}")
            } else {
                t.toolUpdate(call, "failed")
                t.end("cancelled")
            }
        }

        val FORM: Script = Script { t ->
            t.say("先问你一件事。")
            val a = t.elicitForm(FORM_MESSAGE, formSchema())
            val name = a.content?.acpStr("name")
            t.say(if (a.action == "accept" && a.problems.isEmpty() && name != null) "好的，$name。" else FORM_DECLINED)
        }

        val URL: Script = Script { t ->
            t.say("要先在浏览器里授权。")
            val o = t.elicitUrl(URL_MESSAGE, URL_TARGET, ELICITATION_ID)
            t.say(if (o.completed) URL_DONE else URL_ABORTED)
        }

        val SLOW: Script = Script { t ->
            t.say(SLOW_TEXT)
            t.checkpoint("never", timeoutMs = 120_000)
        }
    }

    companion object {
        const val PATH = "/acp"
        const val AGENT_NAME = "agentsoul-ui-fake"
        /** 电脑名（agentInfo.title）：界面上「来自 <电脑名>」。 */
        const val DESKTOP_TITLE = "测试电脑 FAKE"
        const val AGENT_VERSION = "0.1.0-test"
        /** 电脑上的默认工作目录（假的路径）。 */
        const val DEFAULT_CWD = "/fake/soul"
        /** 101 应答里设的 cookie（假值），重连时客户端要带回。 */
        const val COOKIE = "acp_affinity=FAKE-test-affinity"
        /** 测 401 用的假凭证。 */
        const val FAKE_TOKEN = "FAKE-test-acp-token-0123456789"
        const val PAGE_SIZE = 2
        const val UPDATED_AT = "2026-12-10T00:00:00Z"

        const val META_EXT = "dev.agentsoul/ext"
        const val META_DEFAULT_CWD = "dev.agentsoul/defaultCwd"
        const val META_SEQ = "dev.agentsoul/seq"
        const val META_AFTER_SEQ = "dev.agentsoul/afterSeq"
        const val META_REQUEST_ID = "dev.agentsoul/requestId"
        const val META_LEVEL = "dev.agentsoul/level"
        const val META_POINTERS = "dev.agentsoul/pointers"
        const val EXT_AFFECT = "_dev.agentsoul/affect"
        const val EXT_LEDGER_STATS = "_dev.agentsoul/ledger/stats"
        const val CANCEL_REQUEST = "\$/cancel_request"

        const val CONFIG_MODEL = "model"
        const val CONFIG_EFFORT = "effort"
        const val MODEL_A_NAME = "测试模型 A"
        const val MODEL_B_NAME = "测试模型 B"
        val MODELS = listOf("fake-model-a" to MODEL_A_NAME, "fake-model-b" to MODEL_B_NAME)
        val EFFORTS = listOf("low" to "低", "medium" to "中", "high" to "高")

        // —— 脚本里的文字和 id（测试据此断言）——
        const val CHECKPOINT_MID = "mid"
        const val FULL_THOUGHT = "先想想账本里有什么"
        const val FULL_PART1 = "我先看一下账本"
        const val FULL_PART2 = "账本里有三条记录，都和周报有关。"
        const val TOOL_TITLE = "读账本"
        const val TOOL_OUTPUT = "三条记录"
        const val PLAN_STEP = "读一下账本"
        const val PERM_TITLE = "改账本备注"
        const val PERM_DONE = "备注改好了。"
        const val PERM_REJECTED = "好的，不改了。"
        const val OPT_ALLOW_ONCE = "perm-allow-once"
        const val OPT_ALLOW_ALWAYS = "perm-allow-always"
        const val OPT_REJECT_ONCE = "perm-reject-once"
        const val OPT_REJECT_ALWAYS = "perm-reject-always"
        const val FORM_MESSAGE = "想怎么称呼你？"
        const val FORM_DECLINED = "那就不问了。"
        const val URL_HOST = "auth.example.com"
        const val ELICITATION_ID = "el-url-FAKE-1"
        const val URL_TARGET = "https://auth.example.com/connect?elicitationId=el-url-FAKE-1"
        const val URL_MESSAGE = "请在浏览器里授权测试服务（FAKE）"
        const val URL_DONE = "授权完成。"
        const val URL_ABORTED = "那就先不授权。"
        const val SLOW_TEXT = "我想想……"

        /** 四种都给：手机只能选 allow_once / reject_once。 */
        val OPTIONS_WITH_REJECT_ONCE = listOf(
            PermissionOption(OPT_ALLOW_ONCE, "允许一次", "allow_once"),
            PermissionOption(OPT_ALLOW_ALWAYS, "总是允许", "allow_always"),
            PermissionOption(OPT_REJECT_ONCE, "拒绝一次", "reject_once"),
            PermissionOption(OPT_REJECT_ALWAYS, "总是拒绝", "reject_always"),
        )

        /** 没有 reject_once（有 reject_always）：手机的「拒绝」要走「停下这一轮」，不能拿「总是拒绝」代选。 */
        val OPTIONS_WITHOUT_REJECT_ONCE = listOf(
            PermissionOption(OPT_ALLOW_ONCE, "允许一次", "allow_once"),
            PermissionOption(OPT_ALLOW_ALWAYS, "总是允许", "allow_always"),
            PermissionOption(OPT_REJECT_ALWAYS, "总是拒绝", "reject_always"),
        )

        /** 表单提问的受限 schema：必填的称呼（1～20 字）、整数年龄（0～150）、单选饮品（默认茶）、开关、多选标签。 */
        fun formSchema(): JSONObject = JSONObject()
            .put("type", "object")
            .put(
                "properties",
                JSONObject()
                    .put("name", JSONObject().put("type", "string").put("title", "称呼").put("minLength", 1).put("maxLength", 20))
                    .put("age", JSONObject().put("type", "integer").put("title", "年龄").put("minimum", 0).put("maximum", 150))
                    .put("drink", JSONObject().put("type", "string").put("title", "饮品").put("enum", JSONArray().put("茶").put("咖啡")).put("default", "茶"))
                    .put("remind", JSONObject().put("type", "boolean").put("title", "提醒我").put("default", false))
                    .put("tags", JSONObject().put("type", "array").put("title", "标签").put("items", JSONObject().put("type", "string").put("enum", JSONArray().put("工作").put("生活")))),
            )
            .put("required", JSONArray().put("name"))

        /** 按平铺的受限 schema 校验表单内容：键都在 properties 里、类型对、枚举和范围对、必填项齐。返回问题列表，空表示合规。 */
        fun validateForm(schema: JSONObject, value: Any?): List<String> {
            val content = value as? JSONObject ?: return listOf("content 不是 JSON 对象：$value")
            val props = schema.optJSONObject("properties") ?: JSONObject()
            val out = mutableListOf<String>()
            val required = schema.optJSONArray("required")
            if (required != null) {
                for (i in 0 until required.length()) {
                    val k = required.optString(i)
                    if (!content.has(k) || content.isNull(k)) out += "缺必填项 $k"
                }
            }
            for (k in content.keys()) {
                val p = props.optJSONObject(k)
                if (p == null) {
                    out += "schema 里没有 $k"
                    continue
                }
                out += checkValue(k, p, content.opt(k))
            }
            return out
        }

        private fun checkValue(k: String, p: JSONObject, v: Any?): List<String> {
            val out = mutableListOf<String>()
            when (p.acpStr("type")) {
                "string" -> if (v !is String) {
                    out += "$k 要是字符串：$v"
                } else {
                    val e = p.optJSONArray("enum")
                    if (e != null && (0 until e.length()).none { e.optString(it) == v }) out += "$k 不在枚举里：$v"
                    val len = v.codePointCount(0, v.length)
                    if (p.has("minLength") && len < p.optInt("minLength")) out += "$k 太短"
                    if (p.has("maxLength") && len > p.optInt("maxLength")) out += "$k 太长"
                }
                "number", "integer" -> if (v !is Number) {
                    out += "$k 要是数字：$v"
                } else {
                    val d = v.toDouble()
                    if (p.acpStr("type") == "integer" && d % 1.0 != 0.0) out += "$k 要是整数：$v"
                    if (p.has("minimum") && d < p.optDouble("minimum")) out += "$k 小于下限：$v"
                    if (p.has("maximum") && d > p.optDouble("maximum")) out += "$k 大于上限：$v"
                }
                "boolean" -> if (v !is Boolean) out += "$k 要是布尔：$v"
                "array" -> if (v !is JSONArray) {
                    out += "$k 要是数组：$v"
                } else {
                    val allowed = p.optJSONObject("items")?.optJSONArray("enum")
                    for (i in 0 until v.length()) {
                        val x = v.opt(i)
                        if (x !is String) {
                            out += "$k[$i] 要是字符串：$x"
                        } else if (allowed != null && (0 until allowed.length()).none { allowed.optString(it) == x }) {
                            out += "$k[$i] 不在枚举里：$x"
                        }
                    }
                    if (p.has("minItems") && v.length() < p.optInt("minItems")) out += "$k 选得太少"
                    if (p.has("maxItems") && v.length() > p.optInt("maxItems")) out += "$k 选得太多"
                }
                else -> out += "$k 的 schema 类型不认识"
            }
            return out
        }

        /** 按码点均分成最多 [n] 片（不劈开表情）。 */
        fun splitCodePoints(text: String, n: Int): List<String> {
            val cps = text.codePointCount(0, text.length)
            if (n <= 1 || cps <= 1) return listOf(text)
            val k = minOf(n, cps)
            val out = ArrayList<String>(k)
            var start = 0
            for (i in 1..k) {
                val end = text.offsetByCodePoints(0, cps * i / k)
                out += text.substring(start, end)
                start = end
            }
            return out
        }

        private const val WS_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
        private const val MAX_HEAD = 16 * 1024
        private const val MAX_MESSAGE = 16 * 1024 * 1024
        private const val OP_CONT = 0x0
        private const val OP_TEXT = 0x1
        private const val OP_BINARY = 0x2
        private const val OP_CLOSE = 0x8
        private const val OP_PING = 0x9
        private const val OP_PONG = 0xA
        private const val POLL_MS = 100L
        /** 回合里等手机答复最多多久（之后按取消收尾，免得线程一直挂着）。 */
        private const val BLOCK_MS = 120_000L
        /** 取消以后等挂着的请求被答掉最多多久。 */
        private const val SETTLE_MS = 3_000L
        private const val CANCEL_SESSION = "session/cancel"
        private const val CANCEL_PROMPT_REQUEST = "\$/cancel_request"

        private fun textChunk(kind: String, text: String, messageId: String): JSONObject =
            JSONObject().put("sessionUpdate", kind).put("content", JSONObject().put("type", "text").put("text", text)).put("messageId", messageId)

        private fun toolUpdateJson(id: String, status: String, text: String?, pointers: List<String>): JSONObject {
            val u = JSONObject().put("sessionUpdate", "tool_call_update").put("toolCallId", id).put("status", status)
            if (text != null) {
                u.put("content", JSONArray().put(JSONObject().put("type", "content").put("content", JSONObject().put("type", "text").put("text", text))))
            }
            if (pointers.isNotEmpty()) u.put("_meta", JSONObject().put(META_POINTERS, JSONArray(pointers)))
            return u
        }

        private fun parseElicit(msg: JSONObject?, schema: JSONObject?): ElicitAnswer {
            val r = msg?.optJSONObject("result") ?: return ElicitAnswer("error", null, emptyList())
            val action = r.acpStr("action") ?: "error"
            val problems = if (action == "accept" && schema != null) validateForm(schema, r.opt("content")) else emptyList()
            return ElicitAnswer(action, r.optJSONObject("content"), problems)
        }

        private fun rpcResult(id: Any, result: JSONObject): JSONObject = JSONObject().put("jsonrpc", "2.0").put("id", id).put("result", result)

        private fun rpcError(id: Any, code: Int, message: String): JSONObject =
            JSONObject().put("jsonrpc", "2.0").put("id", id).put("error", JSONObject().put("code", code).put("message", message))

        private fun rpcRequest(id: String, method: String, params: JSONObject): JSONObject =
            JSONObject().put("jsonrpc", "2.0").put("id", id).put("method", method).put("params", params)

        private fun rpcNotification(method: String, params: JSONObject): JSONObject = JSONObject().put("jsonrpc", "2.0").put("method", method).put("params", params)

        private fun respond(c: Conn, msg: JSONObject) {
            c.send(msg)
        }

        private fun invalid(c: Conn, id: Any) = respond(c, rpcError(id, -32602, "Invalid params"))

        private fun notFound(c: Conn, id: Any) = respond(c, rpcError(id, -32002, "Resource not found"))

        private fun acceptKey(key: String): String =
            Base64.getEncoder().encodeToString(MessageDigest.getInstance("SHA-1").digest((key + WS_GUID).toByteArray(Charsets.US_ASCII)))

        private fun closePayload(code: Int) = byteArrayOf((code ushr 8).toByte(), (code and 0xff).toByte())

        private fun writeFrame(out: OutputStream, op: Int, payload: ByteArray) {
            out.write(0x80 or op)
            val n = payload.size
            when {
                n < 126 -> out.write(n)
                n < 65536 -> {
                    out.write(126)
                    out.write((n ushr 8) and 0xff)
                    out.write(n and 0xff)
                }
                else -> {
                    out.write(127)
                    for (i in 7 downTo 0) out.write(((n.toLong() ushr (8 * i)) and 0xff).toInt())
                }
            }
            out.write(payload)
            out.flush()
        }

        private fun readHead(input: InputStream): String? {
            val buf = ByteArrayOutputStream()
            var last4 = 0
            while (buf.size() < MAX_HEAD) {
                val b = input.read()
                if (b < 0) return null
                buf.write(b)
                last4 = (last4 shl 8) or b
                if (last4 == 0x0d0a0d0a) return String(buf.toByteArray(), Charsets.UTF_8).removeSuffix("\r\n\r\n")
            }
            return null
        }

        private fun readExactly(input: InputStream, n: Int): ByteArray {
            val buf = ByteArray(n)
            var off = 0
            while (off < n) {
                val r = input.read(buf, off, n - off)
                if (r < 0) throw EOFException("对端断开")
                off += r
            }
            return buf
        }

        private fun readUnsigned(input: InputStream, bytes: Int): Long {
            var v = 0L
            for (b in readExactly(input, bytes)) v = (v shl 8) or (b.toLong() and 0xff)
            return v
        }
    }
}

/** org.json 的 optString 遇到 null 会返回字符串 "null"：这里只认真的字符串，null / 缺省 / 别的类型都当 null。 */
internal fun JSONObject.acpStr(key: String): String? = if (has(key) && !isNull(key)) opt(key) as? String else null
