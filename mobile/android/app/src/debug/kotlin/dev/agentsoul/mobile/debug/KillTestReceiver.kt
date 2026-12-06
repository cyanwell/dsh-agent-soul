package dev.agentsoul.mobile.debug

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import dev.agentsoul.mobile.AgentSoulApp
import dev.agentsoul.mobile.core.CheckStatus
import dev.agentsoul.mobile.core.DoctorMode
import dev.agentsoul.mobile.core.LedgerQuery
import kotlinx.coroutines.launch

/**
 * kill-test 的设备端入口（只在 debug 构建里，DESIGN.md v0.2 §8 P6）。由 `cargo xtask kill-test` 经
 * `am broadcast` 调用，结果放进有序广播的 resultData，`am broadcast` 会原样打印出来。
 *
 * - `op=stress`：一条一条压力写账本（每条都走完整的闸门、哈希链和刷盘），直到写完或进程被杀。
 * - `op=doctor`：跑一次体检（`deep=true` 时深检），回报 `mo` 项、整体结论、账本行数和报 error 的项。
 *
 * 回报里只有状态和计数，不带任何正文。
 */
class KillTestReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as AgentSoulApp
        val pending = goAsync()
        val op = intent.getStringExtra("op") ?: "doctor"
        app.appScope.launch {
            val result = try {
                val e = app.engineHolder.engine()
                when (op) {
                    "stress" -> {
                        val count = intent.getIntExtra("count", 400).coerceIn(1, 20_000)
                        var written = 0
                        repeat(count) {
                            e.debugStressLedger(1u)
                            written++
                        }
                        "written=$written"
                    }
                    "doctor" -> {
                        val mode = if (intent.getBooleanExtra("deep", false)) DoctorMode.DEEP else DoctorMode.FAST
                        val r = e.runDoctor(mode)
                        val mo = r.checks.firstOrNull { it.id == "mo" }?.status?.name?.lowercase() ?: "missing"
                        val rows = e.ledgerPage(LedgerQuery(0u, 1u)).total
                        val errors = r.checks.filter { it.status == CheckStatus.ERROR }.joinToString(",") { it.id }
                        "mo=$mo overall=${r.overall.name.lowercase()} rows=$rows errors=$errors"
                    }
                    else -> "error=unknown-op"
                }
            } catch (t: Throwable) {
                "error=${t.javaClass.simpleName}"
            }
            pending.resultCode = 1
            pending.resultData = result
            pending.finish()
        }
    }
}
