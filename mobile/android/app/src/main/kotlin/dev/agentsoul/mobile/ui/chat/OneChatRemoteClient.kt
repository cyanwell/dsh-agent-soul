package dev.agentsoul.mobile.ui.chat

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder

/** Async 6-state honest representation for Core /api/onechat synchronization. */
internal enum class OneChatCoreSyncState {
    /** Not paired to a desktop Core instance; using local topics only. */
    Unpaired,
    /** Refreshing snapshot from paired Core /api/onechat. */
    Syncing,
    /** Connected and synced with paired Core /api/onechat. */
    Synced,
    /** Paired Core unreachable or timed out; showing local read-only fallback. */
    OfflineFallback,
    /** Core returned 401/403 (token missing, expired, or revoked). */
    AuthDenied,
    /** Unexpected HTTP or protocol error. */
    Error,
}

internal data class OneChatCoreTopic(
    val id: String,
    val title: String,
    val sessionId: String? = null,
    val status: String? = null,
)

internal data class OneChatCoreSnapshotResult(
    val state: OneChatCoreSyncState,
    val topics: List<OneChatCoreTopic> = emptyList(),
    val error: String? = null,
)

/**
 * Lightweight zero-dependency client for Core LAN `/api/onechat`.
 * Never puts auth tokens in query parameters and never logs credentials.
 */
internal object OneChatRemoteClient {
    private const val CONNECT_TIMEOUT_MS = 4000
    private const val READ_TIMEOUT_MS = 8000

    /**
     * Optional Keystore-backed credential supplier wired by host / Phase C FFI bridge.
     * Never persisted in SharedPreferences or exposed in LinkStatus / UI state.
     */
    @Volatile
    var tokenProvider: (() -> String?)? = null

    fun normalizeBaseUrl(rawAddress: String, scheme: String = "http"): String? {
        val trimmed = rawAddress.trim().removeSuffix("/")
        if (trimmed.isEmpty() || trimmed.contains(' ') || trimmed.contains('?')) return null
        return if (trimmed.startsWith("http://") || trimmed.startsWith("https://")) {
            trimmed
        } else {
            "$scheme://$trimmed"
        }
    }

    suspend fun fetchSnapshot(
        baseUrl: String,
        deviceToken: String?,
        topicId: String? = null,
    ): OneChatCoreSnapshotResult = withContext(Dispatchers.IO) {
        val cleanBase = normalizeBaseUrl(baseUrl)
            ?: return@withContext OneChatCoreSnapshotResult(
                state = OneChatCoreSyncState.Error,
                error = "Core 地址格式无效",
            )
        val token = deviceToken?.trim().orEmpty()
        if (token.isEmpty()) {
            return@withContext OneChatCoreSnapshotResult(
                state = OneChatCoreSyncState.AuthDenied,
                error = "缺少已配对设备凭证，已回退本机只读视图",
            )
        }
        val query = if (!topicId.isNullOrBlank()) {
            "?topic=" + URLEncoder.encode(topicId, "UTF-8")
        } else {
            ""
        }
        var conn: HttpURLConnection? = null
        try {
            val url = URL("$cleanBase/api/onechat$query")
            conn = (url.openConnection() as HttpURLConnection).apply {
                requestMethod = "GET"
                connectTimeout = CONNECT_TIMEOUT_MS
                readTimeout = READ_TIMEOUT_MS
                useCaches = false
                instanceFollowRedirects = false
                setRequestProperty("Accept", "application/json")
                setRequestProperty("Authorization", "Bearer $token")
            }
            val code = conn.responseCode
            val stream = if (code in 200..299) conn.inputStream else conn.errorStream
            val body = stream?.use { s ->
                BufferedReader(InputStreamReader(s, Charsets.UTF_8)).readText()
            }.orEmpty()
            when {
                code == 401 || code == 403 -> OneChatCoreSnapshotResult(
                    state = OneChatCoreSyncState.AuthDenied,
                    error = "Core 拒绝访问（HTTP $code），请检查设备配对状态",
                )
                code !in 200..299 -> OneChatCoreSnapshotResult(
                    state = OneChatCoreSyncState.OfflineFallback,
                    error = "Core /api/onechat 暂不可用（HTTP $code），已切换离线只读回退",
                )
                else -> {
                    val json = JSONObject(body)
                    if (!json.optBoolean("ok", false)) {
                        OneChatCoreSnapshotResult(
                            state = OneChatCoreSyncState.Error,
                            error = json.optString("code", "ONECHAT_UNAVAILABLE"),
                        )
                    } else {
                        val list = parseTopics(json.optJSONArray("topics"))
                        OneChatCoreSnapshotResult(
                            state = OneChatCoreSyncState.Synced,
                            topics = list,
                        )
                    }
                }
            }
        } catch (_: java.net.SocketTimeoutException) {
            OneChatCoreSnapshotResult(
                state = OneChatCoreSyncState.OfflineFallback,
                error = "连接 Core 超时，已切换本机离线只读视图",
            )
        } catch (_: java.io.IOException) {
            OneChatCoreSnapshotResult(
                state = OneChatCoreSyncState.OfflineFallback,
                error = "无法连通 Core 局域网地址，已切换本机离线只读视图",
            )
        } catch (e: Exception) {
            OneChatCoreSnapshotResult(
                state = OneChatCoreSyncState.Error,
                error = "解析 Core 快照失败：${e.javaClass.simpleName}",
            )
        } finally {
            conn?.disconnect()
        }
    }

    private fun parseTopics(arr: JSONArray?): List<OneChatCoreTopic> {
        if (arr == null) return emptyList()
        val out = ArrayList<OneChatCoreTopic>(arr.length())
        for (i in 0 until arr.length()) {
            val obj = arr.optJSONObject(i) ?: continue
            val id = obj.optString("id").trim()
            val title = obj.optString("title").trim()
            if (id.isEmpty() || title.isEmpty()) continue
            val run = obj.optJSONObject("run")
            out.add(
                OneChatCoreTopic(
                    id = id,
                    title = title,
                    sessionId = obj.optString("sessionId").takeIf { it.isNotBlank() },
                    status = run?.optString("status")?.takeIf { it.isNotBlank() },
                )
            )
        }
        return out
    }
}
