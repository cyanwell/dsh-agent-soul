package dev.agentsoul.mobile

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.work.ListenableWorker
import androidx.work.testing.TestListenableWorkerBuilder
import dev.agentsoul.mobile.core.HeartbeatTrigger
import dev.agentsoul.mobile.engine.AutonomyWorker
import dev.agentsoul.mobile.engine.HeartbeatWorker
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/**
 * P4 仪器测试（DESIGN.md v0.2 §8 P4、§6.2）：用 WorkManager 的测试工具跑任务。
 * - 周期任务只跑 S1–S7（不跑 S8），一律返回 success（不用 retry，免得变成追补）；
 * - 再跑一次只是再跑一次：每次运行在日志里恰好一行，不会把错过的补做好几遍；
 * - 自主任务只跑 S8；默认关闭时不动。
 */
@RunWith(AndroidJUnit4::class)
class HeartbeatWorkerTest {

    private val ctx = InstrumentationRegistry.getInstrumentation().targetContext
    private val app get() = ctx.applicationContext as AgentSoulApp

    private fun logOf(runId: String): Int {
        val f = File(ctx.filesDir, "agentsoul/hub/heartbeat/heartbeat.log.jsonl")
        return if (f.exists()) f.readLines().count { it.contains("\"runId\":\"$runId\"") } else 0
    }

    /** App 自己的冷启动心跳先跑完（引擎里心跳是串行的）。 */
    @Before
    fun settle() = runBlocking {
        app.engineHolder.engine().heartbeat(HeartbeatTrigger.COLD_START, null)
        Unit
    }

    @Test
    fun periodicRunsS1ToS7OnlyAndNeverCatchesUp() = runBlocking {
        val r = TestListenableWorkerBuilder<HeartbeatWorker>(ctx).build().doWork()
        assertTrue("一律 success：$r", r is ListenableWorker.Result.Success)
        val out = (r as ListenableWorker.Result.Success).outputData
        assertTrue(out.getBoolean("ran", false))
        assertEquals("S1,S2,S2h,S3,S4,S5,S6,S7", out.getString("steps"))
        assertEquals(null, out.getString("autonomyPhase"))
        val run1 = out.getString("runId")
        assertNotNull(run1)
        assertEquals("这次运行在日志里恰好一行", 1, logOf(run1!!))
        // 再跑一次：又是恰好一次运行，没有补做
        val r2 = TestListenableWorkerBuilder<HeartbeatWorker>(ctx).build().doWork()
        assertTrue(r2 is ListenableWorker.Result.Success)
        val out2 = (r2 as ListenableWorker.Result.Success).outputData
        assertEquals("S1,S2,S2h,S3,S4,S5,S6,S7", out2.getString("steps"))
        val run2 = out2.getString("runId")!!
        assertNotEquals(run1, run2)
        assertEquals(1, logOf(run2))
        assertEquals(1, logOf(run1))
        assertTrue(File(ctx.filesDir, "agentsoul/hub/index/meta.json").exists())
        assertTrue(File(ctx.filesDir, "agentsoul/hub/SELF.md").exists())
    }

    @Test
    fun autonomyRunsOnlyS8AndDefaultsOff() = runBlocking {
        val r = TestListenableWorkerBuilder<AutonomyWorker>(ctx).build().doWork()
        assertTrue(r is ListenableWorker.Result.Success)
        val out = (r as ListenableWorker.Result.Success).outputData
        assertEquals("disabled", out.getString("autonomyPhase"))
        assertFalse(out.getBoolean("autonomyActed", true))
        assertEquals("自主任务不跑 S1–S7", "", out.getString("steps"))
        assertEquals(null, out.getString("runId"))
    }
}
