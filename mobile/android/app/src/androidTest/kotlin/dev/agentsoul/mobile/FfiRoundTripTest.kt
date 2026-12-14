package dev.agentsoul.mobile

import android.os.Build
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.agentsoul.mobile.core.EngineConfig
import dev.agentsoul.mobile.core.InternalException
import dev.agentsoul.mobile.core.SendPhase
import dev.agentsoul.mobile.core.SoulEngine
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.core.TurnOutcome
import dev.agentsoul.mobile.engine.EngineEventsBridge
import dev.agentsoul.mobile.engine.KeystoreCipher
import dev.agentsoul.mobile.engine.TurnSession
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/**
 * P0 仪器测试（DESIGN.md v0.2 §8 P0）：在真机或模拟器上逐项验证 FFI 往返。
 * 每个用例在 cacheDir 下的独立临时数据根上打开引擎，结束后删除。
 */
@RunWith(AndroidJUnit4::class)
class FfiRoundTripTest {

    private val ctx = InstrumentationRegistry.getInstrumentation().targetContext
    private lateinit var root: File
    private lateinit var engine: SoulEngine

    private fun config() = EngineConfig(
        dataRoot = File(root, "data").absolutePath,
        cacheDir = File(root, "cache").absolutePath,
        appVersion = "p0-test",
        deviceModel = Build.MODEL ?: "unknown",
        androidApi = Build.VERSION.SDK_INT.toUInt(),
        locale = "zh-CN",
        debugTools = true,
    )

    @Before
    fun setUp() {
        root = File(ctx.cacheDir, "ffi-test-${System.nanoTime()}")
        engine = SoulEngine.open(config(), KeystoreCipher(), EngineEventsBridge())
    }

    @After
    fun tearDown() {
        engine.close()
        root.deleteRecursively()
    }

    @Test
    fun syncCallInfoAndInstallMarker() {
        assertTrue(engine.debugPing().startsWith("pong"))
        val info = engine.info()
        assertEquals(18u, info.ffiApiVersion)
        assertEquals("0.33.0", info.uniffiVersion)
        assertTrue(info.components.any { it.slot == "atomic-write" && it.implementation.endsWith("atomic_write") })
        assertTrue(info.components.any { it.slot == "tls" && it.implementation.endsWith("tls_selftest") })
        assertTrue("install.json 应已写入", File(root, "data/install.json").isFile)
    }

    @Test
    fun suspendCallRunsOnEngineRuntime() = runBlocking {
        val s = engine.debugPingAsync(50uL)
        assertTrue(s, s.contains("soul-rt"))
    }

    @Test
    fun demoTurnStreamsInOrderAndFinishesExactlyOnce() = runBlocking {
        val session = TurnSession()
        val handle = engine.debugDemoTurn(session)
        withTimeout(15_000) { session.ui.first { it.finished != null } }
        delay(300)
        val s = session.ui.value
        assertEquals(TurnOutcome.COMPLETED, s.finished!!.outcome)
        assertTrue(s.text, s.text.startsWith("你好，灵魂。") && s.text.endsWith("再归约进 Compose 的状态。"))
        assertTrue("应分多批推送，实际 ${s.chunks}", s.chunks >= 2)
        assertFalse("文本批次 seq 不连续", s.outOfOrder)
        assertEquals("on_finished 之后不应再有回调", 0, s.callbacksAfterFinish)
        assertTrue(handle.isFinished())
        handle.close()
    }

    @Test
    fun cancelIsIdempotent() = runBlocking {
        val session = TurnSession()
        val handle = engine.debugDemoTurn(session)
        delay(120)
        handle.cancel()
        handle.cancel()
        withTimeout(15_000) { session.ui.first { it.finished != null } }
        delay(300)
        handle.cancel()
        val s = session.ui.value
        assertEquals(TurnOutcome.CANCELLED, s.finished!!.outcome)
        assertEquals(0, s.callbacksAfterFinish)
        handle.close()
    }

    /** §6.5：KeystoreCipher 加锁串行化，并发往返全部一致。 */
    @Test
    fun keystoreRoundtripConcurrent() = runBlocking {
        val results = (1..8).map { i ->
            async(Dispatchers.IO) { engine.debugCipherRoundtrip("sk-并发-$i-${System.nanoTime()}") }
        }.awaitAll()
        assertTrue(results.toString(), results.all { it })
    }

    @Test
    fun tlsSelftestOnDevice() {
        val s = engine.debugTlsSelftest()
        assertTrue(s, s.contains("provider=ring") && s.contains("random=ok") && s.contains("client=ok"))
    }

    @Test
    fun errorsMapToTypedExceptions() {
        val ro = assertThrows(SoulException.ReadOnly::class.java) { engine.debugFail("READONLY") }
        assertEquals("SOUL_READONLY", ro.code)
        val gate = assertThrows(SoulException.Gate::class.java) { engine.debugFail("GATE") }
        assertEquals("MO_NOT_CURRENT_LEAD", gate.code)
        val net = assertThrows(SoulException.Network::class.java) { engine.debugFail("NETWORK_AFTER_SEND") }
        assertEquals(SendPhase.AFTER_SEND, net.phase)
        val http = assertThrows(SoulException.Http::class.java) { engine.debugFail("HTTP_429") }
        assertEquals(429.toUShort(), http.status)
    }

    @Test
    fun panicBecomesInternalExceptionAndEngineSurvives() {
        assertThrows(InternalException::class.java) { engine.debugPanic() }
        assertTrue(engine.debugPing().startsWith("pong"))
    }

    @Test
    fun secondOpenOnSameRootIsBusy() {
        val busy = assertThrows(SoulException.Busy::class.java) {
            SoulEngine.open(config(), KeystoreCipher(), EngineEventsBridge())
        }
        assertEquals("ENGINE_OPEN", busy.code)
    }
}
