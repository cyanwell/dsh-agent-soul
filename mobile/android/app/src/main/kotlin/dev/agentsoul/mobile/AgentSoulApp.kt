package dev.agentsoul.mobile

import android.app.Application
import android.os.StrictMode
import dev.agentsoul.mobile.engine.EngineHolder

/**
 * 进程里唯一的引擎由这里持有（DESIGN.md v0.2 §5.1、§5.6）。
 * Activity、ForegroundService、Worker 都用这同一个实例；整个 App 不声明任何 android:process。
 */
class AgentSoulApp : Application() {

    lateinit var engineHolder: EngineHolder
        private set

    override fun onCreate() {
        super.onCreate()
        engineHolder = EngineHolder(this)
        if (BuildConfig.DEBUG) {
            // debug 构建开 StrictMode：引擎一律在 IO 线程上调用，主线程上的磁盘/网络访问会被记下来
            StrictMode.setThreadPolicy(
                StrictMode.ThreadPolicy.Builder().detectDiskReads().detectDiskWrites().detectNetwork().penaltyLog().build(),
            )
        }
    }
}
