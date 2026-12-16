package dev.agentsoul.mobile.engine

import android.content.Context
import android.util.Log
import androidx.work.CoroutineWorker
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import dev.agentsoul.mobile.AgentSoulApp
import dev.agentsoul.mobile.core.AutoPushReport
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

/**
 * 自动上行同步状态快照（供顶栏胶囊、对话拇指快捷栏与记忆同步页订阅）。
 * 策略：以电脑端记忆为主，手机增量静默单向上行 push，绝不从电脑全量拉取覆盖手机。
 */
data class AutoSyncSnapshot(
    val status: String = "idle",
    val pushedCount: Int = 0,
    val skippedCount: Int = 0,
    val syncedAt: String? = null,
    val detail: String? = null,
    val running: Boolean = false,
) {
    val isEpochChanged: Boolean get() = status == "epoch_changed"

    fun shortLabel(): String = when {
        running -> "同步中…"
        status == "pushed" -> "已上行 $pushedCount 条"
        status == "no_changes" -> "已对齐"
        status == "epoch_changed" -> "需重置纪元"
        status == "desktop_disabled" -> "电脑未开推送"
        status == "offline" -> "离线独立"
        status == "not_paired" -> "未配对"
        else -> "同步上行"
    }
}

/** 进程级自动上行同步状态流与 15 秒回合防抖调度器。 */
object AutoSyncState {
    /** 本机对话回合结束后的防抖延迟：15 秒，合并连续多轮产生的增量条目。 */
    const val TURN_END_DEBOUNCE_MS: Long = 15_000L
    private const val AUTO_PUSH_MAX_PAGES: UInt = 10u

    private val _snapshot = MutableStateFlow(AutoSyncSnapshot())
    val snapshot: StateFlow<AutoSyncSnapshot> = _snapshot.asStateFlow()

    @Volatile
    private var debounceJob: Job? = null

    fun publish(report: AutoPushReport) {
        _snapshot.value = AutoSyncSnapshot(
            status = report.status,
            pushedCount = report.pushed.toInt(),
            skippedCount = report.skipped.toInt(),
            syncedAt = report.syncedAt ?: _snapshot.value.syncedAt,
            detail = report.detail,
            running = false,
        )
    }

    /** 立即执行一次静默单向上行同步（不抛异常、离线优雅退回）。 */
    suspend fun runOnce(app: AgentSoulApp): AutoPushReport? {
        _snapshot.value = _snapshot.value.copy(running = true)
        return try {
            val engine = app.engineHolder.engine()
            val report = engine.memorySyncAutoPush(AUTO_PUSH_MAX_PAGES)
            publish(report)
            report
        } catch (e: CancellationException) {
            _snapshot.value = _snapshot.value.copy(running = false)
            throw e
        } catch (t: Throwable) {
            Log.w("AgentSoul", "自动上行同步出错：${t.javaClass.simpleName}")
            _snapshot.value = _snapshot.value.copy(
                status = "offline",
                detail = t.message ?: t.javaClass.simpleName,
                running = false,
            )
            null
        }
    }

    /** 本机对话回合结束时调用：15 秒防抖后静默单向上行至电脑主库。 */
    fun scheduleDebouncedPush(app: AgentSoulApp, delayMs: Long = TURN_END_DEBOUNCE_MS) {
        debounceJob?.cancel()
        debounceJob = app.appScope.launch(Dispatchers.IO) {
            delay(delayMs)
            runOnce(app)
        }
    }
}

/**
 * 定时静默上行同步 Worker（唯一周期任务 `soul-memsync-autopush`，默认每 30 分钟，联网 + 电量不低时运行）。
 * 始终返回 `Result.success`，由下次周期自然接力，不引发后台重试风暴。
 */
class MemorySyncWorker(ctx: Context, params: WorkerParameters) : CoroutineWorker(ctx, params) {
    override suspend fun doWork(): Result {
        return try {
            val app = applicationContext.applicationContext as AgentSoulApp
            val report = AutoSyncState.runOnce(app)
            Result.success(
                workDataOf(
                    "status" to (report?.status ?: "offline"),
                    "pushed" to (report?.pushed?.toInt() ?: 0),
                    "skipped" to (report?.skipped?.toInt() ?: 0),
                ),
            )
        } catch (t: Throwable) {
            Log.w("AgentSoul", "定时上行同步任务出错：${t.javaClass.simpleName}")
            Result.success()
        }
    }
}
