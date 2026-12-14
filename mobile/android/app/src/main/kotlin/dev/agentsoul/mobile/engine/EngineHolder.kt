package dev.agentsoul.mobile.engine

import android.app.Application
import android.os.Build
import android.util.Log
import dev.agentsoul.mobile.BuildConfig
import dev.agentsoul.mobile.core.EngineConfig
import dev.agentsoul.mobile.core.ShutdownReport
import dev.agentsoul.mobile.core.SoulEngine
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File
import java.util.Locale

/**
 * Application 级的引擎持有者（DESIGN.md v0.2 §5.6）：第一次用到时在 IO 线程上打开引擎，之后一直复用。
 * 数据根 = filesDir/agentsoul，缓存根 = cacheDir/agentsoul（§3.2）。Kotlin 侧不直接读写数据根。
 *
 * 只有 [restartEngine] 会换掉引擎（方舟导回手机导出包之后要关掉再打开才换根）；换掉以后 [generation] +1。
 */
class EngineHolder(private val app: Application) {

    val events = EngineEventsBridge()

    private val mutex = Mutex()

    @Volatile
    private var engine: SoulEngine? = null

    private val _generation = MutableStateFlow(0)

    /**
     * 引擎代数：每次 [restartEngine] 换上新引擎就 +1。
     * 页面收到变化要整页重载：旧引擎上拿到的句柄（TurnHandle 等）、列表、正在跟的回合都作废；
     * 旧引擎对象上的调用一律报 `SoulException.Busy`（code = `ENGINE_CLOSED`）。
     */
    val generation: StateFlow<Int> = _generation.asStateFlow()

    /** 最近一次打开引擎时的换根说明（只在方舟导回手机导出包之后的那次打开才有，`BootstrapReport.restoreNote`）。 */
    @Volatile
    var lastRestoreNote: String? = null
        private set

    /**
     * 新引擎换上之后要做的事（由 [dev.agentsoul.mobile.AgentSoulApp] 设：补一次冷启动心跳、重排周期任务）。
     * 在 [restartEngine] 里同步调用，不能阻塞：里面要做的事自己 launch 出去。
     */
    @Volatile
    var onReopened: ((SoulEngine) -> Unit)? = null

    suspend fun engine(): SoulEngine =
        engine ?: mutex.withLock {
            engine ?: withContext(Dispatchers.IO) { open() }.also { engine = it }
        }

    /**
     * 关掉引擎、用原来的配置重新打开（UI-CONTRACT §1.17 H）。用于方舟导回手机导出包之后（`restartRequired = true`）：
     * 新引擎打开时才换数据根，结果见 [lastRestoreNote]。
     *
     * 顺序：
     * 1. 拿着 [mutex] 挡住新调用：这期间 [engine] 的调用排队，等新引擎；
     * 2. 旧引擎 `shutdown`：在跑的回合被取消（observer 收到 onFinished(Cancelled)，前台服务随回合清空自己停下），
     *    返回前放掉单写锁，所以紧接着能在同一个数据根上 `open`；
     * 3. `open` 新引擎（换根在这一步）；
     * 4. [onReopened]（冷启动心跳、周期任务），[generation] +1。
     *
     * 旧引擎对象不 close：还拿着它的调用方会得到明确的 `ENGINE_CLOSED`，而不是 Kotlin 侧的「对象已销毁」；
     * 原生内存由 UniFFI 的 Cleaner 在对象不可达后回收。
     * 最多阻塞 timeoutMs 多一点：只在协程里调（内部切 IO），不要在引擎回调线程上调。
     */
    suspend fun restartEngine(timeoutMs: UInt = 3000u): ShutdownReport {
        val (report, fresh) = mutex.withLock {
            withContext(Dispatchers.IO) {
                val old = engine
                engine = null
                val r = old?.shutdown(timeoutMs) ?: ShutdownReport(cancelledTurns = 0u, forced = false)
                val e = open()
                engine = e
                r to e
            }
        }
        Log.i("AgentSoul", "引擎已重开：取消回合 ${report.cancelledTurns} 个" + (if (report.forced) "，有任务超时被放下" else ""))
        runCatching { onReopened?.invoke(fresh) }
        _generation.update { it + 1 }
        return report
    }

    private fun open(): SoulEngine {
        val config = EngineConfig(
            dataRoot = File(app.filesDir, "agentsoul").absolutePath,
            cacheDir = File(app.cacheDir, "agentsoul").absolutePath,
            appVersion = BuildConfig.VERSION_NAME,
            deviceModel = Build.MODEL ?: "unknown",
            androidApi = Build.VERSION.SDK_INT.toUInt(),
            locale = Locale.getDefault().toLanguageTag(),
            debugTools = BuildConfig.DEBUG,
        )
        return SoulEngine.open(config, KeystoreCipher(), events).also { e ->
            lastRestoreNote = runCatching { e.bootstrapReport().restoreNote }.getOrNull()
        }
    }
}
