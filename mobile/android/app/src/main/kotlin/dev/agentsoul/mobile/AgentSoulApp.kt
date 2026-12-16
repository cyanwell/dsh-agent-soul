package dev.agentsoul.mobile

import android.app.Application
import android.os.StrictMode
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import dev.agentsoul.mobile.core.AttentionItem
import dev.agentsoul.mobile.core.HeartbeatTrigger
import dev.agentsoul.mobile.core.TurnBrief
import dev.agentsoul.mobile.core.TurnOrigin
import dev.agentsoul.mobile.core.TurnOutcome
import dev.agentsoul.mobile.engine.AutoSyncState
import dev.agentsoul.mobile.engine.EngineEventsBridge
import dev.agentsoul.mobile.engine.EngineHolder
import dev.agentsoul.mobile.engine.Notifier
import dev.agentsoul.mobile.engine.TurnService
import dev.agentsoul.mobile.engine.WorkScheduler
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/**
 * 进程里唯一的引擎由这里持有（DESIGN.md v0.2 §5.1、§5.6）。
 * Activity、ForegroundService、Worker 都用这同一个实例；整个 App 不声明任何 android:process。
 */
class AgentSoulApp : Application() {

    lateinit var engineHolder: EngineHolder
        private set

    /** 提示音与语音播报（设置页的「测试」「试听」也用它）。 */
    lateinit var notifier: Notifier
        private set

    /** App 是否在前台（ProcessLifecycleOwner 的 ON_START / ON_STOP）。只在前台才启动回合的前台服务（§6.3）。 */
    @Volatile
    var appVisible: Boolean = false
        private set

    /** 进程级的协程作用域：引擎一律在 IO 线程上调用；出错只记类名，不让进程崩。 */
    val appScope = CoroutineScope(
        SupervisorJob() + Dispatchers.IO + CoroutineExceptionHandler { _, t -> android.util.Log.w("AgentSoul", "后台任务出错：${t.javaClass.simpleName}") },
    )

    override fun onCreate() {
        super.onCreate()
        engineHolder = EngineHolder(this)
        TurnService.ensureChannels(this)
        Notifier.ensureChannel(this)
        notifier = Notifier(this, appScope, { engineHolder.engine() }, { appVisible })
        ProcessLifecycleOwner.get().lifecycle.addObserver(
            object : DefaultLifecycleObserver {
                override fun onStart(owner: LifecycleOwner) {
                    appVisible = true
                    // 回到前台：告诉引擎人在场，再判断要不要补做一次心跳（10 分钟去抖由 Rust 判）
                    appScope.launch {
                        val e = engineHolder.engine()
                        e.setAppVisible(true)
                        e.heartbeat(HeartbeatTrigger.FOREGROUND, null)
                    }
                }

                override fun onStop(owner: LifecycleOwner) {
                    appVisible = false
                    appScope.launch { engineHolder.engine().setAppVisible(false) }
                }
            },
        )
        // 冷启动：先续跑上次断掉的心跳，再排期周期任务
        appScope.launch {
            val e = engineHolder.engine()
            e.heartbeat(HeartbeatTrigger.COLD_START, null)
            WorkScheduler.schedule(this@AgentSoulApp, e)
        }
        // 引擎重开（方舟导回之后，EngineHolder.restartEngine）：新引擎上同样补一次冷启动心跳、重排周期任务，并告诉它人在不在场
        engineHolder.onReopened = { e ->
            appScope.launch {
                e.setAppVisible(appVisible)
                e.heartbeat(HeartbeatTrigger.COLD_START, null)
                WorkScheduler.schedule(this@AgentSoulApp, e)
            }
        }
        engineHolder.events.hooks = object : EngineEventsBridge.Hooks {
            override fun turnStarted(brief: TurnBrief) {
                notifier.onTurnStarted(brief.turnId, brief.origin, brief.sessionId)
                // 后台发起的回合（自主）不启动：Android 12 起不允许从后台启动前台服务
                if (appVisible && brief.origin != TurnOrigin.AUTONOMY) TurnService.start(this@AgentSoulApp)
            }

            override fun turnFinished(turnId: String, outcome: TurnOutcome) {
                notifier.onTurnFinished(turnId, outcome)
                // 本机回合结束后 15 秒防抖静默上行新增记忆至电脑主库（离线/未配对自动短路）
                if (outcome == TurnOutcome.COMPLETED) {
                    AutoSyncState.scheduleDebouncedPush(this@AgentSoulApp)
                }
            }

            override fun attention(item: AttentionItem) {
                if (!appVisible) TurnService.notifyAttention(this@AgentSoulApp, item)
                notifier.onAttention(item)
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
