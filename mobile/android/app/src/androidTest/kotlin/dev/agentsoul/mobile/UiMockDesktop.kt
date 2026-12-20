package dev.agentsoul.mobile

import org.json.JSONArray
import org.json.JSONObject
import java.io.Closeable
import java.io.IOException
import java.io.InputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.ConcurrentLinkedQueue
import kotlin.concurrent.thread

/**
 * 本机假扮的电脑端「手机通道」（端点形状照电脑端 src/chat/mobile.mjs，任务2 的 Rust fixture
 * soul-ffi/tests/p8_link.rs 的 desktop() 同款），给「连接电脑」的 UiFlowTest 用。走 127.0.0.1（debug 构建收回环地址）。
 *
 * - POST /api/pair：码对了回 200 和 Set-Cookie: as_chat=<凭证>（凭证只在 Set-Cookie 里）；不对回 403 PAIRING_FAILED。
 * - GET /api/status：带对的 X-Chat-Token 回 paired=true，否则 false。
 * - GET /api/recent：没凭证或被撤销回 401 PAIRING_REQUIRED；否则回 [items]。
 * - POST /api/send：存进 [items]；[queued] 为真时回 turn=queued；[queueFull] 为真时回 429。
 * - 记忆同步 GET /api/memory/status、GET /api/memory/export、POST /api/memory/import：报文照
 *   `android-port/parity/记忆同步协议.md`（agent-soul-memsync/v1）和电脑端 src/chat/memsync*.mjs，见下面「记忆同步」一段。
 * [revoke] 之后一律 401（模拟电脑端撤销了这台手机）。
 */
class UiMockDesktop(
    val code: String = "123456",
    /** 电脑的实例 ID（32 位小写十六进制）。 */
    instanceId: String = "0123456789abcdef0123456789abcdef",
    /** 这一台模拟电脑的记号（6 个小写字母）：账本内容都带上它，同一台手机上反复跑也不会被当成已有的内容。 */
    val tag: String = (1..6).map { ('a'..'z').random() }.joinToString(""),
) : Closeable {
    private val server = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    val port: Int = server.localPort
    val address: String get() = "127.0.0.1:$port"
    @Volatile private var pulseDone = false

    /** 假凭证：带 FAKE / test 字样。 */
    val token = "FAKE-test-device-token-0123456789"

    @Volatile var revoked = false
    @Volatile var queued = false
    @Volatile var queueFull = false

    /** 电脑上的会话（null 表示还没有会话）。 */
    @Volatile var session: String? = "s_desktop0001"
    val items = ConcurrentLinkedQueue<JSONObject>()
    val sent = ConcurrentLinkedQueue<String>()
    private var nextSeq = 41L

    @Synchronized
    fun addItem(type: String, text: String, mine: Boolean = false): Long {
        val seq = nextSeq++
        val o = JSONObject().put("seq", seq).put("t", 1796700000000L + seq * 1000).put("type", type).put("text", text).put("truncated", false)
        if (mine) o.put("mine", true)
        items.add(o)
        return seq
    }

    // —— 记忆同步（agent-soul-memsync/v1）——
    // 电脑端的账本在 [memRows]；手机推来的行收在 [memReceived]（导入行，不再出站）。
    // 导出照协议第 3 节过滤：只出 fact / gain / loss / shelved，受众 self / owner / public 且场景 direct / system；
    // 带密钥的行（[MemRow.secret]）只在 skipped 里报 SECRET，不发原文。导入照第 4 节逐行校验 hash，
    // 按 (来源, row) 和 (type, text) 去重；纪元（首行指纹）对不上回 409 MEMSYNC_ORIGIN_CHANGED。
    // 来源带纪元（协议修订）：sync:<实例 ID>#<首行指纹前 12 位>。同一实例换了账本就是另一个来源，
    // 行号相同不再算重复；跨纪元的真重复交给 DUP_CONTENT。

    /** 电脑端 memorySync.accept：off / pull / push / both，默认 off（同电脑端）。pull = 手机从电脑拉，push = 手机推给电脑。 */
    @Volatile var memAccept = "off"

    /** 电脑名（origin.label）：手机上显示成「来自 测试电脑」。 */
    val memLabel = "测试电脑"

    /** 电脑的实例 ID（32 位小写十六进制）。[reinstall] 会换掉，[replaceLedger] 不换。 */
    @Volatile var memInstanceId = instanceId
        private set

    /**
     * 电脑账本里本机写的一行。
     * - [secret]：这一行带密钥，导出时只报 SECRET。
     * - [seed]：首装种子（写入者是种子会话、正文以「《墨》账本 SQLite（mo_ledger）初始化完成」开头的那条 fact）。
     *   导出时不出站，计入 filtered（协议第 3 节，12-10 补）；首行指纹照样按它算。
     */
    data class MemRow(
        val row: Long,
        val t: String,
        val type: String,
        val text: String,
        val audience: String = "self",
        val scene: String = "direct",
        val ref: String? = null,
        val feel: String? = null,
        val by: String? = "d1e2f3a4",
        val secret: Boolean = false,
        val seed: Boolean = false,
    )

    @Volatile var memRows: List<MemRow> = listOf(
        MemRow(1, "2026-12-09T09:00:00+08:00", "fact", "电脑上记下的事实：周三之前交周报（$tag）"),
        MemRow(2, "2026-12-09T09:05:00+08:00", "lead", "电脑上的主导：先把报告写完（$tag）"), // 类型不在同步范围
        MemRow(3, "2026-12-09T09:10:00+08:00", "gain", "电脑上的得：报告提前一天写完了（$tag）", ref = "墨:1", feel = "踏实"),
        MemRow(4, "2026-12-09T09:15:00+08:00", "fact", "电脑上一条带密钥的记录（$tag）", secret = true), // 只报 SECRET
        MemRow(5, "2026-12-09T09:20:00+08:00", "fact", "群里说过的一句（$tag）", scene = "group"), // 场景不在白名单
    )
        private set

    /** 电脑收下的、手机推来的一行。[source]：`<实例 ID>#<首行指纹前 12 位>`（带纪元的来源）。 */
    data class Received(val instanceId: String, val source: String, val row: Long, val type: String, val text: String, val kind: String, val label: String?)

    val memReceived = ConcurrentLinkedQueue<Received>()

    /** 推来的行里 hash 对不上的 row（两端 canonical 不一致时这里会有东西）。 */
    val memHashMismatch = ConcurrentLinkedQueue<Long>()

    /** 记忆同步各路由按到达顺序记下「方法 路径」（测试用来确认预览没有发出 import）。 */
    val memCalls = ConcurrentLinkedQueue<String>()

    /** 电脑端账本只读（只读部署或 ledger.readonly）：import 回 403 MEMSYNC_READONLY，status / export 照常。 */
    @Volatile var memReadonly = false

    /** 电脑端账本正被别的写入占着：import 回 503 MEMSYNC_BUSY（手机端映射成可重试的 Busy）。 */
    @Volatile var memBusy = false

    private val memPagesSeen = HashSet<String>()
    private val memEpochs = HashMap<String, String>() // 手机实例 → 记下的纪元（首行指纹；空串 = 还没有纪元）
    private val memLastRow = HashMap<String, Long>() // 带纪元的来源 → 收到的最大行号
    private var memBound: String? = null // 这台配对设备第一次推送用的手机实例

    // 放在所有字段之后：监听线程启动前，上面的字段都已经初始化好
    init {
        addItem("user", "电脑上的我：今天先把报告写完", mine = true)
        addItem("assistant", "好，我在电脑上陪你写。")
        thread(isDaemon = true, name = "mock-desktop") {
            while (!server.isClosed) {
                val s = try {
                    server.accept()
                } catch (e: IOException) {
                    break
                }
                thread(isDaemon = true) { serve(s) }
            }
        }
    }

    /**
     * 模拟电脑从备份还原：实例 ID 不变（实例 ID 不进方舟），账本换成 [rows]，首行指纹跟着变。
     * 电脑端收到过的推送记录保留。
     */
    @Synchronized
    fun replaceLedger(rows: List<MemRow>) {
        memRows = rows
    }

    /**
     * 电脑端「重置这台手机的同步纪元」（7310 管理口）：纪元清掉、这个来源的推送进度清零，
     * status 的 received 变成 {lastRow:0, rows:0, firstRowHash:null}，手机下次从 0 推。
     */
    @Synchronized
    fun resetEpoch(phoneInstanceId: String) {
        memEpochs[phoneInstanceId] = ""
        memLastRow.remove(sourceOf(phoneInstanceId, ""))
    }

    /**
     * 模拟电脑记下的这台手机的纪元和手机现在的对不上（比如手机从备份还原过）：之后这台手机推来的页回 409
     * MEMSYNC_ORIGIN_CHANGED（手机端报 MEMSYNC_DESKTOP_EPOCH），直到 [resetEpoch]。
     */
    @Synchronized
    fun forgePhoneEpoch(phoneInstanceId: String, firstRowHash: String = "e".repeat(64)) {
        memEpochs[phoneInstanceId] = firstRowHash
    }

    /** 模拟电脑重装：实例 ID 换了，账本也换了（第一行不同，第 3 行内容和以前一样），收到过的记录都没了。 */
    @Synchronized
    fun reinstall(firstText: String = "重装后电脑上的第一条事实：周四上午开会（$tag）") {
        memInstanceId = "fedcba9876543210fedcba9876543210"
        memRows = memRows.map { if (it.row == 1L) it.copy(t = "2026-12-09T11:00:00+08:00", text = firstText) else it }
        memReceived.clear()
        memPagesSeen.clear()
        memEpochs.clear()
        memLastRow.clear()
        memBound = null
    }

    private fun accepts(dir: String) = memAccept == "both" || memAccept == dir

    private fun memFail(code: Int, error: String, hint: String) = code to JSONObject().put("ok", false).put("error", error).put("hint", hint)

    private fun firstRowHash(): String = memRows.minByOrNull { it.row }?.let { sha256Hex("${it.t}\n${it.type}\n${it.text}".toByteArray(Charsets.UTF_8)) } ?: ""

    private fun originJson() = JSONObject().put("instanceId", memInstanceId).put("kind", "desktop").put("label", memLabel).put("firstRowHash", firstRowHash())

    /** 带纪元的来源：`<实例 ID>#<首行指纹前 12 位>`。 */
    private fun sourceOf(instanceId: String, firstRowHash: String) = "$instanceId#${firstRowHash.take(12)}"

    @Synchronized
    private fun memStatus(instance: String?): Pair<Int, JSONObject> {
        val id = instance.orEmpty()
        // 推送游标按纪元：只算当前纪元收到的
        val received: Any = memEpochs[id]?.let { epoch ->
            val source = sourceOf(id, epoch)
            val got = memReceived.filter { it.source == source }
            JSONObject().put("lastRow", maxOf(memLastRow[source] ?: 0L, got.maxOfOrNull { it.row } ?: 0L)).put("rows", got.size)
                .put("firstRowHash", epoch.ifEmpty { null } ?: JSONObject.NULL)
        } ?: JSONObject.NULL
        return 200 to JSONObject().put("ok", true).put("format", MEMSYNC_FORMAT).put("instanceId", memInstanceId).put("label", memLabel)
            .put("accept", memAccept).put("firstRowHash", firstRowHash()).put("received", received)
    }

    @Synchronized
    private fun memExport(q: Map<String, String>): Pair<Int, JSONObject> {
        if (!accepts("pull")) return memFail(403, "MEMSYNC_DISABLED", "电脑端没开「手机从电脑拉」。在电脑上打开 AgentSoul → 设置 → 手机配对 → 记忆同步，选 pull 或 both。")
        val after = q["after"]?.takeIf { it.isNotBlank() }?.let { it.toLongOrNull() ?: -1L } ?: 0L
        if (after < 0) return memFail(400, "MEMSYNC_BAD_REQUEST", "after 必须是非负整数")
        val limit = (q["limit"]?.toIntOrNull() ?: 200).coerceIn(1, 500)
        val scanned = memRows.filter { it.row > after }.sortedBy { it.row }.take(limit)
        val rows = JSONArray()
        val skipped = JSONArray()
        var filtered = 0
        var next = after
        var rowsBytes = 0
        for (r in scanned) {
            if (r.seed || r.type !in SYNC_TYPES || r.audience !in SYNC_AUDIENCES || r.scene !in SYNC_SCENES) {
                filtered++
                next = r.row
                continue
            }
            if (r.secret) {
                skipped.put(JSONObject().put("row", r.row).put("reason", "SECRET"))
                next = r.row
                continue
            }
            val ref = r.ref?.takeIf { MO_REF.matches(it) }
            val o = JSONObject().put("row", r.row).put("t", r.t).put("type", r.type).put("text", r.text)
                .put("ref", ref ?: JSONObject.NULL).put("feel", r.feel ?: JSONObject.NULL).put("by", r.by ?: JSONObject.NULL)
                .put("audience", r.audience).put("scene", r.scene).put("hash", rowHash(r.audience, r.feel, ref, r.scene, r.t, r.text, r.type))
            val bytes = o.toString().toByteArray(Charsets.UTF_8).size + 1
            if (PAGE_SKELETON_RESERVE + rowsBytes + bytes > PAGE_MAX_BYTES) {
                // 整页不超过 48 KB：这一页还一行都没放、这一行自己就超了，列 TOO_LARGE 越过它；否则这一页到此为止
                if (rows.length() == 0) {
                    skipped.put(JSONObject().put("row", r.row).put("reason", "TOO_LARGE"))
                    next = r.row
                    continue
                }
                break
            }
            rows.put(o)
            rowsBytes += bytes
            next = r.row
        }
        return 200 to JSONObject().put("format", MEMSYNC_FORMAT).put("origin", originJson()).put("after", after).put("next", next)
            .put("hasMore", memRows.any { it.row > next }).put("rows", rows).put("skipped", skipped).put("filtered", filtered)
    }

    @Synchronized
    private fun memImport(raw: ByteArray): Pair<Int, JSONObject> {
        if (!accepts("push")) return memFail(403, "MEMSYNC_DISABLED", "电脑端没开「手机推给电脑」。在电脑上打开 AgentSoul → 设置 → 手机配对 → 记忆同步，选 push 或 both。")
        if (raw.size > 64 * 1024) return memFail(413, "BODY_TOO_LARGE", "一页最多 65536 字节")
        val bad = { hint: String -> memFail(400, "MEMSYNC_BAD_PAGE", hint) }
        val page = runCatching { JSONObject(String(raw, Charsets.UTF_8)) }.getOrNull() ?: return bad("请求体不是合法 JSON")
        if (page.optString("format") != MEMSYNC_FORMAT) return bad("format 必须是 $MEMSYNC_FORMAT")
        val origin = page.optJSONObject("origin") ?: return bad("缺 origin")
        val id = origin.optString("instanceId")
        if (!INSTANCE_ID.matches(id)) return bad("origin.instanceId 必须是 32 位小写十六进制")
        val rows = page.optJSONArray("rows") ?: return bad("rows 必须是数组")
        if (rows.length() > 500) return bad("一页最多 500 行")
        val frh = if (origin.isNull("firstRowHash")) "" else (origin.opt("firstRowHash") as? String ?: return bad("origin.firstRowHash 必须是字符串"))
        if (frh.isNotEmpty() && !HASH64.matches(frh)) return bad("origin.firstRowHash 必须是空串或 64 位小写十六进制")
        if (frh.isEmpty() && rows.length() > 0) return bad("有行时 origin.firstRowHash 不能是空串")
        for (i in 0 until rows.length()) {
            // 单行结构坏了整页报 BAD_PAGE（发送方实现有毛病，不是内容问题）
            val r = rows.optJSONObject(i) ?: return bad("rows 里有非对象")
            val n = r.opt("row")
            if (n !is Int && n !is Long || (n as Number).toLong() < 1) return bad("row 必须是正整数")
            for (k in listOf("t", "type", "text", "hash")) if (r.opt(k) !is String) return bad("第 $n 行的 $k 必须是字符串")
        }
        if (id == memInstanceId) return memFail(409, "MEMSYNC_SELF_LOOP", "这一页来自本机自己，拒收。")
        val bound = memBound
        if (bound != null && bound != id) return memFail(403, "MEMSYNC_INSTANCE_MISMATCH", "这台已配对设备之前推送用的是另一个实例 ID。")
        // 纪元：记下的非空指纹之后对不上才算变（这次是空串也算：账本被清空）；记下的为空或没有，见到非空就补记
        val prev = memEpochs[id]
        if (!prev.isNullOrEmpty() && prev != frh) {
            return memFail(409, "MEMSYNC_ORIGIN_CHANGED", "手机的账本像是被替换过（首行指纹变了），没有写入任何东西。")
        }
        memBound = id
        if (memReadonly) return memFail(403, "MEMSYNC_READONLY", "电脑端账本是只读的（只读部署或 ledger.readonly），不收推送。")
        if (memBusy) return memFail(503, "MEMSYNC_BUSY", "账本正被别的写入占着，稍后重试。")
        val source = sourceOf(id, frh)
        val list = (0 until rows.length()).map { rows.getJSONObject(it) }.sortedBy { it.optLong("row") }
        val maxRow = list.maxOfOrNull { it.optLong("row") } ?: 0L
        val lastRow = if (maxRow > 0) maxRow else page.optLong("next")
        if (!memPagesSeen.add(sha256Hex(raw))) {
            return 200 to JSONObject().put("ok", true).put("imported", 0).put("skipped", JSONArray()).put("lastRow", lastRow).put("replayed", true)
        }
        val skipped = JSONArray()
        var imported = 0
        for (r in list) {
            val row = r.optLong("row")
            val type = r.optString("type")
            val text = r.optString("text")
            val audience = strOrNull(r, "audience") ?: "self"
            val scene = strOrNull(r, "scene") ?: "direct"
            val reason = when {
                type !in SYNC_TYPES -> "TYPE"
                audience !in SYNC_AUDIENCES || scene !in SYNC_SCENES -> "AUDIENCE"
                rowHash(audience, strOrNull(r, "feel"), strOrNull(r, "ref"), scene, r.optString("t"), text, type) != r.optString("hash").lowercase() -> {
                    memHashMismatch.add(row)
                    "HASH_MISMATCH"
                }
                text.isBlank() -> "EMPTY"
                memReceived.any { it.source == source && it.row == row } -> "DUP"
                memReceived.any { it.type == type && it.text == text } -> "DUP_CONTENT"
                else -> null
            }
            if (reason != null) {
                skipped.put(JSONObject().put("row", row).put("reason", reason))
            } else {
                memReceived.add(Received(id, source, row, type, text, strOrNull(origin, "kind") ?: "mobile", strOrNull(origin, "label")))
                imported++
            }
        }
        if (memEpochs[id].isNullOrEmpty()) memEpochs[id] = frh
        memLastRow[source] = maxOf(memLastRow[source] ?: 0L, lastRow, page.optLong("next"))
        return 200 to JSONObject().put("ok", true).put("imported", imported).put("skipped", skipped).put("lastRow", lastRow).put("replayed", false)
    }

    private class Req(val method: String, val path: String, val query: Map<String, String>, val headers: Map<String, String>, val raw: ByteArray) {
        val body: String get() = String(raw, Charsets.UTF_8)
    }

    private fun readExactly(input: InputStream, len: Int): ByteArray {
        val buf = ByteArray(len)
        var off = 0
        while (off < len) {
            val n = input.read(buf, off, len - off)
            if (n < 0) break
            off += n
        }
        return if (off == len) buf else buf.copyOf(off)
    }

    private fun readLine(input: InputStream): String {
        val sb = StringBuilder()
        while (true) {
            val b = input.read()
            if (b < 0 || b == '\n'.code) break
            if (b != '\r'.code) sb.append(b.toChar())
        }
        return sb.toString()
    }

    private fun read(input: InputStream): Req? {
        val head = StringBuilder()
        var last4 = 0
        while (true) {
            val b = input.read()
            if (b < 0) return null
            head.append(b.toChar())
            last4 = (last4 shl 8) or b
            if (last4 == 0x0d0a0d0a) break
        }
        val lines = head.toString().split("\r\n")
        val (method, target) = lines.first().split(" ").let { it[0] to it.getOrElse(1) { "/" } }
        val headers = lines.drop(1).filter { it.contains(':') }.associate { it.substringBefore(':').trim().lowercase() to it.substringAfter(':').trim() }
        val raw = if (headers["transfer-encoding"]?.contains("chunked", ignoreCase = true) == true) {
            // 分块传输：逐块读到 0 长度块为止
            val out = java.io.ByteArrayOutputStream()
            while (true) {
                val size = readLine(input).substringBefore(';').trim().toIntOrNull(16) ?: 0
                if (size <= 0) break
                out.write(readExactly(input, size))
                readLine(input)
            }
            out.toByteArray()
        } else {
            readExactly(input, headers["content-length"]?.toIntOrNull() ?: 0)
        }
        val path = target.substringBefore('?')
        val query = target.substringAfter('?', "").split('&').filter { it.contains('=') }
            .associate { java.net.URLDecoder.decode(it.substringBefore('='), "UTF-8") to java.net.URLDecoder.decode(it.substringAfter('='), "UTF-8") }
        return Req(method, path, query, headers, raw)
    }

    private fun authed(r: Req) = !revoked && r.headers["x-chat-token"] == token

    private fun serve(s: Socket) {
        try {
            s.use { sock ->
                val r = read(sock.getInputStream()) ?: return@use
                val out = sock.getOutputStream()
                fun reply(code: Int, body: JSONObject, extra: String = "") {
                    val bytes = body.toString().toByteArray(Charsets.UTF_8)
                    out.write("HTTP/1.1 $code X\r\nContent-Type: application/json\r\nContent-Length: ${bytes.size}\r\n${extra}Connection: close\r\n\r\n".toByteArray())
                    out.write(bytes)
                    out.flush()
                }
                val unpaired = JSONObject().put("ok", false).put("error", "PAIRING_REQUIRED").put("hint", "这台设备还没配对。在电脑上打开 AgentSoul → 设置 → 手机配对，生成 6 位配对码，再在手机上打开本页输入。")
                when {
                    r.method == "POST" && r.path == "/api/pair" -> {
                        val c = runCatching { JSONObject(r.body).optString("code") }.getOrDefault("")
                        if (c == code && !revoked) {
                            val label = runCatching { JSONObject(r.body).optString("label") }.getOrDefault("手机")
                            reply(
                                200,
                                JSONObject().put("ok", true).put("device", JSONObject().put("id", "a1b2c3d4e5f6").put("label", label).put("createdAt", "2026-12-09T00:00:00Z")),
                                "Set-Cookie: as_chat=$token; Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000\r\n",
                            )
                        } else {
                            reply(403, JSONObject().put("ok", false).put("error", "PAIRING_FAILED").put("hint", "配对失败：配对码不对、已过期或已用过。请在电脑上（设置 → 手机配对）重新生成后再试。"))
                        }
                    }
                    r.method == "GET" && r.path == "/api/status" ->
                        reply(
                            200,
                            JSONObject().put("ok", true).put("service", "agent-soul mobile chat").put("auth", JSONObject().put("mode", "pairing").put("paired", authed(r)))
                                .put("routes", JSONArray(ROUTES)).put("memorySync", JSONObject().put("accept", memAccept).put("ledgerAttached", true)),
                        )
                    r.path.startsWith("/api/memory/") -> {
                        memCalls.add("${r.method} ${r.path}")
                        val (code, body) = when {
                            !authed(r) -> 401 to unpaired
                            r.path == "/api/memory/pulse" -> {
                                if (r.method == "POST" && JSONObject(String(r.raw, Charsets.UTF_8)).optString("action")=="done") pulseDone=true
                                val row=JSONObject().put("shared",true).put("id","fixture-pulse")
                                    .put("rev",if(pulseDone) 2 else 1).put("scope","海岸音乐节")
                                    .put("state",if(pulseDone) "done" else "open")
                                    .put("checks",JSONArray(listOf("开演时间","地址","雨天方案")))
                                    .put("title","校对音乐节信息")
                                200 to JSONObject().put("ok",true).put("schema","echo-pulse/4.4").put("items",JSONArray().put(row))
                            }
                            r.method == "GET" && r.path == "/api/memory/status" -> memStatus(r.query["instance"])
                            r.method == "GET" && r.path == "/api/memory/export" -> memExport(r.query)
                            r.method == "POST" && r.path == "/api/memory/import" -> memImport(r.raw)
                            else -> 404 to JSONObject().put("ok", false).put("error", "NOT_FOUND")
                        }
                        reply(code, body)
                    }
                    r.path == "/api/recent" || r.path == "/api/send" -> if (!authed(r)) {
                        reply(401, unpaired)
                    } else if (r.path == "/api/recent") {
                        val sess = session
                        if (sess == null) {
                            reply(200, JSONObject().put("ok", true).put("session", JSONObject.NULL).put("items", JSONArray()).put("hasMore", false).put("hint", "还没有任何会话……"))
                        } else {
                            val after = r.query["after"]?.toLongOrNull()
                            val before = r.query["before"]?.toLongOrNull()
                            val limit = r.query["limit"]?.toIntOrNull() ?: 20
                            val all = items.toList().filter { o -> (after == null || o.getLong("seq") > after) && (before == null || o.getLong("seq") < before) }
                            val page = all.takeLast(limit)
                            reply(
                                200,
                                JSONObject().put("ok", true).put("session", sess).put("via", "recent").put("count", page.size).put("hasMore", all.size > page.size)
                                    .put("items", JSONArray(page)).put("tail", JSONObject().put("truncatedHead", false).put("badLines", 0).put("bytes", 1024)),
                            )
                        }
                    } else {
                        val text = runCatching { JSONObject(r.body).optString("text") }.getOrDefault("")
                        when {
                            queueFull -> reply(429, JSONObject().put("ok", false).put("error", "QUEUE_FULL").put("pending", 8).put("limit", 8).put("hint", "电脑上排队满了，这条没有存"))
                            session == null -> reply(409, JSONObject().put("ok", false).put("error", "NO_SESSION").put("hint", "电脑上还没有会话"))
                            else -> {
                                sent.add(text)
                                val seq = addItem("user", text, mine = true)
                                val body = JSONObject().put("ok", true).put("stored", true).put("turned", true).put("turn", if (queued) "queued" else "started")
                                    .put("pending", if (queued) 2 else 1).put("seq", seq).put("session", session)
                                if (queued) body.put("hint", "电脑上一轮还在跑，排在后面") else addItem("assistant", "电脑上的灵魂收到了：$text")
                                reply(200, body)
                            }
                        }
                    }
                    else -> reply(404, JSONObject().put("ok", false).put("error", "NOT_FOUND"))
                }
            }
        } catch (e: IOException) {
            // 客户端断开：正常
        }
    }

    override fun close() {
        server.close()
    }

    companion object {
        const val MEMSYNC_FORMAT = "agent-soul-memsync/v1"
        val SYNC_TYPES = setOf("fact", "gain", "loss", "shelved")
        val SYNC_AUDIENCES = setOf("self", "owner", "public")
        val SYNC_SCENES = setOf("direct", "system")
        val INSTANCE_ID = Regex("^[0-9a-f]{32}$")
        val HASH64 = Regex("^[0-9a-f]{64}$")

        /** 序列化后的整页上限（电脑端手机通道的请求体上限是 64 KB）。 */
        const val PAGE_MAX_BYTES = 48 * 1024

        /** 页骨架（format、origin、游标、skipped 等）预留的字节数。 */
        const val PAGE_SKELETON_RESERVE = 2048
        val MO_REF = Regex("^墨:\\d+$")
        val ROUTES = listOf(
            "GET /", "POST /api/pair", "GET /api/recent", "POST /api/send", "GET /api/status",
            "GET /api/memory/status", "GET /api/memory/export", "POST /api/memory/import",
        )

        fun sha256Hex(b: ByteArray): String =
            java.security.MessageDigest.getInstance("SHA-256").digest(b).joinToString("") { "%02x".format(it.toInt() and 0xff) }

        /** JSON 字符串，转义规则与 serde_json / JSON.stringify 逐字节一致（非 ASCII 原样，控制字符写 \u00xx 小写）。 */
        fun jsonStr(s: String?): String {
            if (s == null) return "null"
            val sb = StringBuilder("\"")
            for (c in s) {
                when (c) {
                    '"' -> sb.append("\\\"")
                    '\\' -> sb.append("\\\\")
                    '\n' -> sb.append("\\n")
                    '\r' -> sb.append("\\r")
                    '\t' -> sb.append("\\t")
                    '\b' -> sb.append("\\b")
                    '\u000c' -> sb.append("\\f")
                    else -> if (c < ' ') sb.append("\\u%04x".format(c.code)) else sb.append(c)
                }
            }
            return sb.append('"').toString()
        }

        /** 协议第 2 节的 canonical：键按字母序、不带空格，只含这七个键；feel / ref 为空写 null。 */
        fun canonical(audience: String, feel: String?, ref: String?, scene: String, t: String, text: String, type: String): String =
            "{\"audience\":${jsonStr(audience)},\"feel\":${jsonStr(feel?.ifEmpty { null })},\"ref\":${jsonStr(ref?.ifEmpty { null })}," +
                "\"scene\":${jsonStr(scene)},\"t\":${jsonStr(t)},\"text\":${jsonStr(text)},\"type\":${jsonStr(type)}}"

        fun rowHash(audience: String, feel: String?, ref: String?, scene: String, t: String, text: String, type: String): String =
            sha256Hex(canonical(audience, feel, ref, scene, t, text, type).toByteArray(Charsets.UTF_8))

        /** org.json 的 optString 遇到 null 会返回字符串 "null"：这里把 null / 缺省 / 空串都当 null。 */
        fun strOrNull(o: JSONObject, k: String): String? = if (!o.has(k) || o.isNull(k)) null else o.optString(k).ifEmpty { null }
    }
}
