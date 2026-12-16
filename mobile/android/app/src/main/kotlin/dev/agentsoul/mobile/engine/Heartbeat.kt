package dev.agentsoul.mobile.engine

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.util.Log
import androidx.core.content.ContextCompat
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import dev.agentsoul.mobile.AgentSoulApp
import dev.agentsoul.mobile.core.HeartbeatOutcome
import dev.agentsoul.mobile.core.HeartbeatTrigger
import dev.agentsoul.mobile.core.PlatformStatus
import dev.agentsoul.mobile.core.SoulEngine
import java.util.concurrent.TimeUnit

/** WorkManager 给一次任务约 10 分钟：传 9 分钟的截止时间给 Rust，到点就从容停在步骤边界上（§6.2）。 */
const val WORKER_DEADLINE_MS: Long = 9 * 60 * 1000L

private fun outcomeData(o: HeartbeatOutcome) = workDataOf(
    "runId" to o.runId,
    "ran" to o.ran,
    "resumed" to o.resumed,
    "skipped" to o.skipped,
    "steps" to o.steps.filter { it.step.startsWith("S") }.joinToString(",") { it.step },
    "autonomyPhase" to o.autonomy?.phase,
    "autonomyActed" to (o.autonomy?.acted ?: false),
)

/**
 * 定时心跳（唯一周期任务 `soul-heartbeat`）：只跑 S1–S7。
 * **一律返回 success，不用 retry**——心跳不是闹钟，没有错过这回事，重试就成了追补（§6.2）。
 */
class HeartbeatWorker(ctx: Context, params: WorkerParameters) : CoroutineWorker(ctx, params) {
    override suspend fun doWork(): Result {
        return try {
            val engine = (applicationContext.applicationContext as AgentSoulApp).engineHolder.engine()
            val o = engine.heartbeat(HeartbeatTrigger.PERIODIC, WORKER_DEADLINE_MS.toULong())
            Result.success(outcomeData(o))
        } catch (t: Throwable) {
            Log.w("AgentSoul", "定时心跳出错：${t.javaClass.simpleName}")
            Result.success()
        }
    }
}

/**
 * 自主（唯一周期任务 `soul-autonomy`，要求联网，只在开关打开时排期）：只跑 S8。
 * 后台不能启动前台服务，所以 S8 的回合不挂 TurnService。
 */
class AutonomyWorker(ctx: Context, params: WorkerParameters) : CoroutineWorker(ctx, params) {
    override suspend fun doWork(): Result {
        return try {
            val engine = (applicationContext.applicationContext as AgentSoulApp).engineHolder.engine()
            val o = engine.heartbeat(HeartbeatTrigger.AUTONOMY_PERIODIC, WORKER_DEADLINE_MS.toULong())
            Result.success(outcomeData(o))
        } catch (t: Throwable) {
            Log.w("AgentSoul", "自主任务出错：${t.javaClass.simpleName}")
            Result.success()
        }
    }
}

/** 按引擎给的策略排期周期任务（`ExistingPeriodicWorkPolicy.UPDATE`）。 */
object WorkScheduler {
    const val HEARTBEAT = "soul-heartbeat"
    const val AUTONOMY = "soul-autonomy"
    const val MEMSYNC_AUTOPUSH = "soul-memsync-autopush"
    const val MEMSYNC_AUTOPUSH_MINUTES = 30L

    fun schedule(context: Context, engine: SoulEngine) {
        val policy = engine.heartbeatPolicy()
        val wm = WorkManager.getInstance(context)
        val beat = PeriodicWorkRequestBuilder<HeartbeatWorker>(
            policy.periodicMinutes.toLong(), TimeUnit.MINUTES,
            policy.flexMinutes.toLong(), TimeUnit.MINUTES,
        ).setConstraints(Constraints.Builder().setRequiresBatteryNotLow(true).setRequiresStorageNotLow(true).build()).build()
        wm.enqueueUniquePeriodicWork(HEARTBEAT, ExistingPeriodicWorkPolicy.UPDATE, beat)
        // v4.3 定时静默上行同步：联网且电量不低时每 30 分钟增量推向电脑主库（未配对/无新增在 Rust 内快速短路）
        val memsyncPush = PeriodicWorkRequestBuilder<MemorySyncWorker>(MEMSYNC_AUTOPUSH_MINUTES, TimeUnit.MINUTES)
            .setConstraints(
                Constraints.Builder()
                    .setRequiredNetworkType(NetworkType.CONNECTED)
                    .setRequiresBatteryNotLow(true)
                    .build(),
            )
            .build()
        wm.enqueueUniquePeriodicWork(MEMSYNC_AUTOPUSH, ExistingPeriodicWorkPolicy.UPDATE, memsyncPush)
        if (policy.autonomyEnabled) {
            val auto = PeriodicWorkRequestBuilder<AutonomyWorker>(policy.autonomyPeriodicMinutes.toLong(), TimeUnit.MINUTES)
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                .build()
            wm.enqueueUniquePeriodicWork(AUTONOMY, ExistingPeriodicWorkPolicy.UPDATE, auto)
        } else {
            wm.cancelUniqueWork(AUTONOMY)
        }
        val notif = Build.VERSION.SDK_INT < 33 ||
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
        engine.reportPlatform(PlatformStatus(notificationsGranted = notif, foregroundServiceOk = true, periodicScheduled = true))
    }
}
