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
 * [revoke] 之后一律 401（模拟电脑端撤销了这台手机）。
 */
class UiMockDesktop(val code: String = "123456") : Closeable {
    private val server = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    val port: Int = server.localPort
    val address: String get() = "127.0.0.1:$port"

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

    @Synchronized
    fun addItem(type: String, text: String, mine: Boolean = false): Long {
        val seq = nextSeq++
        val o = JSONObject().put("seq", seq).put("t", 1796700000000L + seq * 1000).put("type", type).put("text", text).put("truncated", false)
        if (mine) o.put("mine", true)
        items.add(o)
        return seq
    }

    private class Req(val method: String, val path: String, val query: Map<String, String>, val headers: Map<String, String>, val body: String)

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
        val len = headers["content-length"]?.toIntOrNull() ?: 0
        val buf = ByteArray(len)
        var off = 0
        while (off < len) {
            val n = input.read(buf, off, len - off)
            if (n < 0) break
            off += n
        }
        val path = target.substringBefore('?')
        val query = target.substringAfter('?', "").split('&').filter { it.contains('=') }.associate { it.substringBefore('=') to it.substringAfter('=') }
        return Req(method, path, query, headers, String(buf, 0, off, Charsets.UTF_8))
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
                        reply(200, JSONObject().put("ok", true).put("service", "agent-soul mobile chat").put("auth", JSONObject().put("mode", "pairing").put("paired", authed(r))))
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
}
