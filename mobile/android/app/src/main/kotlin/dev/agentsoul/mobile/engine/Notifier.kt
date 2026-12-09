package dev.agentsoul.mobile.engine

import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import android.media.AudioAttributes
import android.media.MediaDataSource
import android.media.MediaPlayer
import android.os.Bundle
import android.os.SystemClock
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.util.Log
import dev.agentsoul.mobile.core.NotifyCue
import dev.agentsoul.mobile.core.NotifyKind
import dev.agentsoul.mobile.core.SoulEngine
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.core.TtsEngine
import dev.agentsoul.mobile.core.TurnOrigin
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.util.Locale
import java.util.concurrent.ConcurrentHashMap
import kotlin.coroutines.resume

/**
 * 提示音与语音播报的播放端（对应电脑端 `src/notify/` 的原生播放器）。
 *
 * - **该不该响由 Rust 判**（`notifyTurnEnded` / `notifyAttention`：开关、回合时长、冷却、去重都在核心里，有单测）；
 *   这里只把事实交进去（回合从开始到结束的时长用 `elapsedRealtime` 自己计），拿到 [NotifyCue] 就放。
 * - **怎么放**：没有文字 → 默认提示音（Rust 现算的 WAV）；`Local` 引擎 → 系统 TextToSpeech；
 *   在线引擎 → `notifySynthesize` 拿音频。合成失败、超时、TextToSpeech 起不来，一律退回默认提示音。
 * - **手机端的规矩**：勿扰模式（中断过滤不是「全部」）时不出声；音频走 `USAGE_NOTIFICATION`，跟系统通知音量走；
 *   同一时刻只放一条（串行），新的一条等上一条放完。
 * - 任何异常都在这里吞掉、只记类名，提示音坏了不许影响回合。
 */
class Notifier(
    private val context: Context,
    private val scope: CoroutineScope,
    private val engine: suspend () -> SoulEngine,
    /** App 是否在前台：在后台时，回合结束的提示另发一条系统通知（静音，声音由这里放）。 */
    private val visible: () -> Boolean,
) {
    private data class Started(val at: Long, val origin: TurnOrigin, val sessionId: String)

    private val started = ConcurrentHashMap<String, Started>()
    private val playLock = Mutex()
    private var tts: TextToSpeech? = null
    private var ttsReady: Boolean? = null

    fun onTurnStarted(turnId: String, origin: TurnOrigin, sessionId: String) {
        started[turnId] = Started(SystemClock.elapsedRealtime(), origin, sessionId)
    }

    fun onTurnFinished(turnId: String, outcome: dev.agentsoul.mobile.core.TurnOutcome) {
        val s = started.remove(turnId) ?: return
        val duration = (SystemClock.elapsedRealtime() - s.at).coerceAtLeast(0)
        scope.launch(Dispatchers.IO) {
            guard("turnEnded") {
                engine().notifyTurnEnded(outcome, s.origin, s.sessionId, duration.toULong(), 0u)?.let { cue ->
                    if (!visible()) postSystemNotification(cue)
                    play(cue)
                }
            }
        }
    }

    fun onAttention(item: dev.agentsoul.mobile.core.AttentionItem) {
        scope.launch(Dispatchers.IO) {
            guard("attention") { engine().notifyAttention(item)?.let { play(it) } }
        }
    }

    /** 设置页的「测试」：不受总开关、冷却约束（Rust 侧标了 test）。勿扰模式下照样不响。 */
    fun test(kind: NotifyKind) {
        scope.launch(Dispatchers.IO) { guard("test") { play(engine().notifyTest(kind)) } }
    }

    /** 设置页的「立即试听」：用当前引擎念一句。返回 null 表示成功，否则是给人看的失败原因。 */
    suspend fun preview(text: String): String? = withContext(Dispatchers.IO) {
        val e = engine()
        val s = e.notifySettings()
        try {
            if (s.tts.engine == TtsEngine.LOCAL) {
                if (speakLocal(text, s.tts.local.voice, s.tts.local.rate, s.tts.local.volume.toInt())) null else "系统语音不可用（没有装语音引擎，或者不支持这种语言）"
            } else {
                playBytes(e.notifySynthesize(text), s.volume.toInt())
                null
            }
        } catch (x: SoulException) {
            x.message ?: x.javaClass.simpleName
        }
    }

    /** 后台时回合结束的系统通知：做完走 `done` 渠道，停在半路走 `attention` 渠道；都静音（声音由 [play] 放）。 */
    private fun postSystemNotification(cue: NotifyCue) {
        val channel = if (cue.kind == NotifyKind.DONE) CHANNEL_DONE else TurnService.CHANNEL_ATTENTION
        val n = androidx.core.app.NotificationCompat.Builder(context, channel)
            .setSmallIcon(android.R.drawable.ic_dialog_info)
            .setContentTitle(cue.title)
            .setContentText(cue.text)
            .setSilent(true)
            .setAutoCancel(true)
            .setContentIntent(TurnService.openPendingIntentFor(context))
            .build()
        try {
            androidx.core.app.NotificationManagerCompat.from(context).notify(DONE_NOTIFICATION_ID, n)
        } catch (e: SecurityException) {
            Log.w(TAG, "没有通知权限，完成提醒没发出去")
        }
    }

    private fun quietNow(): Boolean {
        val nm = context.getSystemService(NotificationManager::class.java) ?: return false
        return nm.currentInterruptionFilter != NotificationManager.INTERRUPTION_FILTER_ALL &&
            nm.currentInterruptionFilter != NotificationManager.INTERRUPTION_FILTER_UNKNOWN
    }

    private suspend fun play(cue: NotifyCue) = playLock.withLock {
        if (quietNow()) return@withLock
        val e = engine()
        val volume = cue.volume.toInt()
        val text = cue.speak
        val spoken = if (text == null) {
            false
        } else if (cue.engine == TtsEngine.LOCAL) {
            val l = e.notifySettings().tts.local
            speakLocal(text, l.voice, l.rate, l.volume.toInt() * volume / 100)
        } else {
            try {
                // 合成最多等 20 秒（同电脑端），超了就放默认提示音
                val bytes = withTimeoutOrNull(20_000) { e.notifySynthesize(text) }
                if (bytes != null) playBytes(bytes, volume)
                bytes != null
            } catch (x: SoulException) {
                Log.w(TAG, "语音合成失败，改用默认提示音：${x.javaClass.simpleName}")
                false
            }
        }
        if (!spoken) playBytes(e.notifyChimeWav(cue.kind), volume)
    }

    /** 放一段音频（WAV / MP3 / OGG / FLAC 字节），放完才返回。 */
    private suspend fun playBytes(bytes: ByteArray, volume: Int) {
        if (bytes.isEmpty()) return
        val v = (volume.coerceIn(0, 100) / 100f)
        withContext(Dispatchers.Main) {
            suspendCancellableCoroutine { cont ->
                val mp = MediaPlayer()
                fun done() {
                    runCatching { mp.release() }
                    if (cont.isActive) cont.resume(Unit)
                }
                try {
                    mp.setAudioAttributes(
                        AudioAttributes.Builder()
                            .setUsage(AudioAttributes.USAGE_NOTIFICATION)
                            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                            .build(),
                    )
                    mp.setDataSource(ByteSource(bytes))
                    mp.setVolume(v, v)
                    mp.setOnCompletionListener { done() }
                    mp.setOnErrorListener { _, _, _ -> done(); true }
                    mp.setOnPreparedListener { it.start() }
                    mp.prepareAsync()
                } catch (t: Throwable) {
                    Log.w(TAG, "提示音放不了：${t.javaClass.simpleName}")
                    done()
                }
                cont.invokeOnCancellation { runCatching { mp.release() } }
            }
        }
    }

    /** 系统 TextToSpeech 念一句，念完才返回。起不来或不支持返回 false。rate：-10..10，volume：0..100。 */
    private suspend fun speakLocal(text: String, voice: String, rate: Int, volume: Int): Boolean {
        val t = ensureTts() ?: return false
        if (voice.isNotBlank()) {
            t.voices?.firstOrNull { it.name == voice }?.let { t.voice = it }
        } else {
            val r = t.setLanguage(Locale.getDefault())
            if (r == TextToSpeech.LANG_MISSING_DATA || r == TextToSpeech.LANG_NOT_SUPPORTED) return false
        }
        // 电脑端 SAPI 的 -10..10：正数每档 +10%，负数每档 -5%（最慢 0.5 倍，最快 2 倍）
        t.setSpeechRate(if (rate >= 0) 1f + rate / 10f else 1f + rate / 20f)
        t.setAudioAttributes(
            AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_NOTIFICATION).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build(),
        )
        val id = "notify-" + SystemClock.elapsedRealtimeNanos()
        val params = Bundle().apply { putFloat(TextToSpeech.Engine.KEY_PARAM_VOLUME, volume.coerceIn(0, 100) / 100f) }
        val finished = withTimeoutOrNull(60_000) {
            suspendCancellableCoroutine { cont ->
                t.setOnUtteranceProgressListener(object : UtteranceProgressListener() {
                    override fun onStart(utteranceId: String?) = Unit

                    override fun onDone(utteranceId: String?) {
                        if (utteranceId == id && cont.isActive) cont.resume(true)
                    }

                    @Deprecated("API 21 起由带错误码的重载代替；两个都要实现")
                    override fun onError(utteranceId: String?) {
                        if (utteranceId == id && cont.isActive) cont.resume(false)
                    }

                    override fun onError(utteranceId: String?, errorCode: Int) {
                        if (utteranceId == id && cont.isActive) cont.resume(false)
                    }
                })
                if (t.speak(text, TextToSpeech.QUEUE_ADD, params, id) != TextToSpeech.SUCCESS && cont.isActive) cont.resume(false)
                cont.invokeOnCancellation { runCatching { t.stop() } }
            }
        }
        return finished == true
    }

    /** 第一次用时初始化 TextToSpeech（最多等 5 秒）；起不来记住，进程内不再试。 */
    private suspend fun ensureTts(): TextToSpeech? {
        if (ttsReady == false) return null
        tts?.let { if (ttsReady == true) return it }
        val ok = withContext(Dispatchers.Main) {
            withTimeoutOrNull(5_000) {
                suspendCancellableCoroutine { cont ->
                    tts = TextToSpeech(context.applicationContext) { status ->
                        if (cont.isActive) cont.resume(status == TextToSpeech.SUCCESS)
                    }
                }
            }
        }
        ttsReady = ok == true
        if (ttsReady != true) {
            runCatching { tts?.shutdown() }
            tts = null
        }
        return tts
    }

    /** 本机有哪些语音（设置页的下拉用）：名字 → 语言标签。 */
    suspend fun localVoices(): List<Pair<String, String>> {
        val t = ensureTts() ?: return emptyList()
        return t.voices.orEmpty().filter { !it.isNetworkConnectionRequired }.map { it.name to it.locale.toLanguageTag() }.sortedBy { it.second }
    }

    private inline fun guard(what: String, block: () -> Unit) {
        try {
            block()
        } catch (t: Throwable) {
            if (t is kotlinx.coroutines.CancellationException) throw t
            Log.w(TAG, "提示音（$what）出错：${t.javaClass.simpleName}")
        }
    }

    private class ByteSource(private val data: ByteArray) : MediaDataSource() {
        override fun readAt(position: Long, buffer: ByteArray, offset: Int, size: Int): Int {
            if (position >= data.size) return -1
            val n = minOf(size.toLong(), data.size - position).toInt()
            System.arraycopy(data, position.toInt(), buffer, offset, n)
            return n
        }

        override fun getSize(): Long = data.size.toLong()

        override fun close() = Unit
    }

    companion object {
        private const val TAG = "AgentSoul"

        /** 后台时「任务完成」的系统通知走这个渠道（声音由我们自己放，渠道本身静音）。 */
        const val CHANNEL_DONE = "done"
        const val DONE_NOTIFICATION_ID = 43

        fun ensureChannel(context: Context) {
            val nm = context.getSystemService(NotificationManager::class.java) ?: return
            nm.createNotificationChannel(
                NotificationChannel(CHANNEL_DONE, "任务完成", NotificationManager.IMPORTANCE_DEFAULT).apply {
                    description = "回合在后台做完时的提醒（提示音由 App 按「提示与语音」设置播放）"
                    setSound(null, null)
                },
            )
        }
    }
}
