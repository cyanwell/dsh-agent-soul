package dev.agentsoul.mobile

import android.app.Application
import android.os.StrictMode
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import dev.agentsoul.mobile.core.AttentionItem
import dev.agentsoul.mobile.core.TurnBrief
import dev.agentsoul.mobile.core.TurnOrigin
import dev.agentsoul.mobile.engine.EngineEventsBridge
import dev.agentsoul.mobile.engine.EngineHolder
import dev.agentsoul.mobile.engine.TurnService

/**
 * 进程里唯一的引擎由这里持有（DESIGN.md v0.2 §5.1、§5.6）。
 * Activity、ForegroundService、Worker 都用这同一个实例；整个 App 不声明任何 android:process。
 */
class AgentSoulApp : Application() {

    lateinit var engineHolder: EngineHolder
        private set

    /** App 是否在前台（ProcessLifecycleOwner 的 ON_START / ON_STOP）。只在前台才启动回合的前台服务（§6.3）。 */
    @Volatile
    var appVisible: Boolean = false
        private set

    override fun onCreate() {
        super.onCreate()
        engineHolder = EngineHolder(this)
        TurnService.ensureChannels(this)
        ProcessLifecycleOwner.get().lifecycle.addObserver(
            object : DefaultLifecycleObserver {
                override fun onStart(owner: LifecycleOwner) {
                    appVisible = true
                }

                override fun onStop(owner: LifecycleOwner) {
                    appVisible = false
                }
            },
        )
        engineHolder.events.hooks = object : EngineEventsBridge.Hooks {
            override fun turnStarted(brief: TurnBrief) {
                // 后台发起的回合（自主）不启动：Android 12 起不允许从后台启动前台服务
                if (appVisible && brief.origin != TurnOrigin.AUTONOMY) TurnService.start(this@AgentSoulApp)
            }

            override fun attention(item: AttentionItem) {
                if (!appVisible) TurnService.notifyAttention(this@AgentSoulApp, item)
            }
        }
        if (BuildConfig.DEBUG) {
            // debug 构建开 StrictMode：引擎一律在 IO 线程上调用，主线程上的磁盘/网络访问会被记下来
            StrictMode.setThreadPolicy(
                StrictMode.ThreadPolicy.Builder().detectDiskReads().detectDiskWrites().detectNetwork().penaltyLog().build(),
            )
        }
    }
}
