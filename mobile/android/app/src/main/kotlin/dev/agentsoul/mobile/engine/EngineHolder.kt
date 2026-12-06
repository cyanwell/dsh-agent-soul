package dev.agentsoul.mobile.engine

import android.app.Application
import android.os.Build
import dev.agentsoul.mobile.BuildConfig
import dev.agentsoul.mobile.core.EngineConfig
import dev.agentsoul.mobile.core.SoulEngine
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File
import java.util.Locale

/**
 * Application 级的引擎持有者（DESIGN.md v0.2 §5.6）：第一次用到时在 IO 线程上打开引擎，之后一直复用。
 * 数据根 = filesDir/agentsoul，缓存根 = cacheDir/agentsoul（§3.2）。Kotlin 侧不直接读写数据根。
 */
class EngineHolder(private val app: Application) {

    val events = EngineEventsBridge()

    private val mutex = Mutex()

    @Volatile
    private var engine: SoulEngine? = null

    suspend fun engine(): SoulEngine =
        engine ?: mutex.withLock {
            engine ?: withContext(Dispatchers.IO) { open() }.also { engine = it }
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
        return SoulEngine.open(config, KeystoreCipher(), events)
    }
}
