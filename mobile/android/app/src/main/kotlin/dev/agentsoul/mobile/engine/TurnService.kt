package dev.agentsoul.mobile.engine

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.PowerManager
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.LifecycleService
import androidx.lifecycle.lifecycleScope
import dev.agentsoul.mobile.AgentSoulApp
import dev.agentsoul.mobile.MainActivity
import dev.agentsoul.mobile.core.AttentionItem
import dev.agentsoul.mobile.core.SoulException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

/**
 * 回合保活（DESIGN.md v0.2 §6.3）：dataSync 类型的前台服务，回合开始时（App 在前台）启动，没有在跑的回合时停止。
 *
 * - `onStartCommand` **先无条件调用一次 `startForeground()`**，再看还有没有回合、该不该停——
 *   很短的回合可能在服务起来之前就结束了，不先进前台系统会判超时让 App 崩溃（使用者 2026-12-06 补充）；
 * - 启动时捕获 `ForegroundServiceStartNotAllowedException`（点「发送」的一瞬间 App 正好切到后台）：降级为不挂服务，回合照常跑；
 * - 常驻通知走低重要性渠道 `turns`，带「停止」「打开」两个按钮；ask_user / 审批在后台等着时走高优先级渠道 `attention`；
 * - 回合期间持有 PARTIAL_WAKE_LOCK（最多 30 分钟）；Android 15 的 dataSync 时长用完（`onTimeout`）就取消回合。
 */
class TurnService : LifecycleService() {

    companion object {
        const val ACTION_SYNC = "dev.agentsoul.mobile.action.TURN_SYNC"
        const val ACTION_STOP = "dev.agentsoul.mobile.action.TURN_STOP"
        const val CHANNEL_TURNS = "turns"
        const val CHANNEL_ATTENTION = "attention"
        const val NOTIFICATION_ID = 41
        const val ATTENTION_NOTIFICATION_ID = 42
        private const val WAKE_LOCK_TIMEOUT_MS = 30 * 60 * 1000L
        private const val TAG = "AgentSoul"

        private val _running = MutableStateFlow(false)

        /** 服务是否在运行（测试和界面用）。 */
        val running: StateFlow<Boolean> = _running.asStateFlow()

        private val _foreground = MutableStateFlow(false)

        /** 服务是否已经进入前台。 */
        val foreground: StateFlow<Boolean> = _foreground.asStateFlow()

        /** `onStartCommand` 被调了几次（测试用：很短的回合也要先进前台再停）。 */
        val startCount = java.util.concurrent.atomic.AtomicInteger()

        /** 回合开始时调用（只在 App 前台时调）。被系统拒绝时降级为不挂服务，返回 false，回合照常执行。 */
        fun start(context: Context): Boolean {
            val intent = Intent(context, TurnService::class.java).setAction(ACTION_SYNC)
            return try {
                ContextCompat.startForegroundService(context, intent)
                true
            } catch (e: IllegalStateException) {
                // Android 12 起是 ForegroundServiceStartNotAllowedException（IllegalStateException 的子类）
                Log.w(TAG, "前台服务没能启动，降级为不挂服务：${e.javaClass.simpleName}")
                false
            }
        }

        /** 通知上的「停止」：取消全部在跑的回合（服务自己也会随之停下）。 */
        fun stopPendingIntent(context: Context): PendingIntent =
            PendingIntent.getForegroundService(
                context,
                1,
                Intent(context, TurnService::class.java).setAction(ACTION_STOP),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )

        /** 点通知回到 App（[Notifier] 的完成提醒也用它）。 */
        fun openPendingIntentFor(context: Context): PendingIntent = openPendingIntent(context)

        private fun openPendingIntent(context: Context): PendingIntent =
            PendingIntent.getActivity(
                context,
                0,
                Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )

        fun ensureChannels(context: Context) {
            val nm = context.getSystemService(NotificationManager::class.java) ?: return
            nm.createNotificationChannel(
                NotificationChannel(CHANNEL_TURNS, "回合进行中", NotificationManager.IMPORTANCE_LOW).apply {
                    description = "灵魂正在回答时的常驻通知，可以从这里停止"
                    setSound(null, null)
                    setShowBadge(false)
                },
            )
            nm.createNotificationChannel(
                NotificationChannel(CHANNEL_ATTENTION, "需要你回应", NotificationManager.IMPORTANCE_HIGH).apply {
                    description = "灵魂在等你回答问题或批准操作"
                },
            )
        }

        private fun canNotify(context: Context): Boolean =
            Build.VERSION.SDK_INT < 33 ||
                ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

        /**
         * ask_user / 审批在后台等着：发一条高优先级通知，点开回到 App（Kotlin 只负责发，不做判断）。
         * 通知本身静音：提示音由 [Notifier] 按「提示与语音」设置放（开关、冷却、念文字都在那边），免得响两声。
         */
        fun notifyAttention(context: Context, item: AttentionItem) {
            if (!canNotify(context)) return
            val n = NotificationCompat.Builder(context, CHANNEL_ATTENTION)
                .setSmallIcon(android.R.drawable.ic_dialog_info)
                .setContentTitle(item.title)
                .setContentText(item.body)
                .setStyle(NotificationCompat.BigTextStyle().bigText(item.body))
                .setSilent(true)
                .setPriority(NotificationCompat.PRIORITY_HIGH)
                .setCategory(NotificationCompat.CATEGORY_REMINDER)
                .setAutoCancel(true)
                .setContentIntent(openPendingIntent(context))
                .build()
            try {
                NotificationManagerCompat.from(context).notify(ATTENTION_NOTIFICATION_ID, n)
            } catch (e: SecurityException) {
                Log.w(TAG, "没有通知权限，提醒没发出去")
            }
        }
    }

    private val holder get() = (application as AgentSoulApp).engineHolder
    private var wakeLock: PowerManager.WakeLock? = null
    private var watching = false

    override fun onCreate() {
        super.onCreate()
        _running.value = true
        ensureChannels(this)
        wakeLock = (getSystemService(POWER_SERVICE) as PowerManager)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "AgentSoul:turn")
            .apply {
                setReferenceCounted(false)
                acquire(WAKE_LOCK_TIMEOUT_MS)
            }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        super.onStartCommand(intent, flags, startId)
        startCount.incrementAndGet()
        // ① 先无条件进前台
        if (!enterForeground(holder.events.activeTurns.value.size)) {
            stopNow()
            return START_NOT_STICKY
        }
        if (intent?.action == ACTION_STOP) cancelAll()
        // ② 再看要不要停：跟着活动回合表走，空了就停（第一次收集立刻拿到当前值）
        if (!watching) {
            watching = true
            lifecycleScope.launch {
                holder.events.activeTurns.collect { ids ->
                    if (ids.isEmpty()) stopNow() else updateNotification(ids.size)
                }
            }
        }
        return START_NOT_STICKY
    }

    private fun buildNotification(count: Int): Notification =
        NotificationCompat.Builder(this, CHANNEL_TURNS)
            .setSmallIcon(android.R.drawable.stat_notify_sync)
            .setContentTitle("灵魂正在回答")
            .setContentText(if (count > 1) "$count 个回合在进行；可以切到别的 App" else "回合在进行；可以切到别的 App")
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .setContentIntent(openPendingIntent(this))
            .addAction(0, "停止", stopPendingIntent(this))
            .addAction(0, "打开", openPendingIntent(this))
            .build()

    /** 进前台；系统不让（例如 Android 15 的 dataSync 时长用完）就返回 false。 */
    private fun enterForeground(count: Int): Boolean =
        try {
            val type = if (Build.VERSION.SDK_INT >= 29) ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC else 0
            ServiceCompat.startForeground(this, NOTIFICATION_ID, buildNotification(count), type)
            _foreground.value = true
            true
        } catch (e: IllegalStateException) {
            Log.w(TAG, "进不了前台：${e.javaClass.simpleName}")
            false
        } catch (e: SecurityException) {
            Log.w(TAG, "进不了前台（权限）：${e.javaClass.simpleName}")
            false
        }

    private fun updateNotification(count: Int) {
        if (!canNotify(this)) return
        try {
            NotificationManagerCompat.from(this).notify(NOTIFICATION_ID, buildNotification(count))
        } catch (e: SecurityException) {
            Log.w(TAG, "没有通知权限，常驻通知没更新")
        }
    }

    private fun cancelAll() {
        lifecycleScope.launch(Dispatchers.IO) {
            val engine = holder.engine()
            for (t in engine.activeTurns()) {
                try {
                    engine.cancelTurn(t.turnId)
                } catch (e: SoulException) {
                    // 刚好已经结束：不用管
                }
            }
        }
    }

    private fun stopNow() {
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        _foreground.value = false
        stopSelf()
    }

    /** Android 15 起 dataSync 24 小时内累计最多 6 小时：到点了就取消回合、停服务（回合记为取消）。 */
    override fun onTimeout(startId: Int, fgsType: Int) {
        Log.w(TAG, "dataSync 前台服务时长用完，取消回合")
        cancelAll()
        stopNow()
    }

    override fun onDestroy() {
        wakeLock?.let { if (it.isHeld) it.release() }
        wakeLock = null
        _running.value = false
        _foreground.value = false
        super.onDestroy()
    }
}
