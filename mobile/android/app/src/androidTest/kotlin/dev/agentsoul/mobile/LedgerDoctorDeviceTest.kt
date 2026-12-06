package dev.agentsoul.mobile

import android.os.Build
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.agentsoul.mobile.core.CheckStatus
import dev.agentsoul.mobile.core.DoctorMode
import dev.agentsoul.mobile.core.EngineConfig
import dev.agentsoul.mobile.core.LedgerDraft
import dev.agentsoul.mobile.core.LedgerQuery
import dev.agentsoul.mobile.core.ReadOnlyLevel
import dev.agentsoul.mobile.core.SoulEngine
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.engine.EngineEventsBridge
import dev.agentsoul.mobile.engine.KeystoreCipher
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/**
 * P1 仪器测试（DESIGN.md v0.2 §8 P1）：账本、首装、快检在真机或模拟器的文件系统上跑一遍。
 * 每个用例在 cacheDir 下的独立临时数据根上打开引擎，结束后删除，不碰 App 自己的数据根。
 */
@RunWith(AndroidJUnit4::class)
class LedgerDoctorDeviceTest {

    private val ctx = InstrumentationRegistry.getInstrumentation().targetContext
    private lateinit var root: File

    private fun config() = EngineConfig(
        dataRoot = File(root, "data").absolutePath,
        cacheDir = File(root, "cache").absolutePath,
        appVersion = "p1-test",
        deviceModel = Build.MODEL ?: "unknown",
        androidApi = Build.VERSION.SDK_INT.toUInt(),
        locale = "zh-CN",
        debugTools = true,
    )

    private fun open(events: EngineEventsBridge = EngineEventsBridge()) =
        SoulEngine.open(config(), KeystoreCipher(), events)

    private fun fact(text: String) = LedgerDraft(
        entryType = "fact",
        text = text,
        ledgerRef = null,
        feel = null,
        actorUuid = ACTOR,
        audience = null,
        scene = null,
    )

    @Before
    fun setUp() {
        root = File(ctx.cacheDir, "p1-test-${System.nanoTime()}")
    }

    @After
    fun tearDown() {
        root.deleteRecursively()
    }

    @Test
    fun bootstrapSeedsOnceAndSurvivesReopen() {
        open().use { e ->
            val b = e.bootstrapReport()
            assertTrue(b.created.toString(), b.created.contains("soul/00-书房地图.md"))
            assertEquals(listOf(1uL, 2uL), b.seededRows)
            assertNull(b.seedError)
            assertEquals(2uL, e.status().ledgerRows)
            assertTrue(File(root, "data/soul/10-宪章/01-我是谁.md").isFile)
        }
        open().use { e ->
            val b = e.bootstrapReport()
            assertTrue("第二次打开不应再建任何东西：${b.created}", b.created.isEmpty())
            assertTrue(b.seededRows.isEmpty())
            assertEquals(2uL, e.status().ledgerRows)
        }
    }

    @Test
    fun chineseTextRoundTripsThroughLedger() {
        open().use { e ->
            val text = "中文写进账本：你好，灵魂 😀"
            val v = e.ledgerAppend(fact(text))
            assertEquals(3uL, v.rowId)
            assertEquals(text, v.text)
            assertTrue(v.byUser)
            assertEquals("self", v.audience)
            val page = e.ledgerPage(LedgerQuery(afterRow = 2uL, limit = 10u))
            assertEquals(text, page.entries.single().text)
        }
        open().use { e -> assertEquals("中文写进账本：你好，灵魂 😀", e.ledgerPage(LedgerQuery(2uL, 1u)).entries.single().text) }
    }

    @Test
    fun gatesMapToTypedExceptions() {
        open().use { e ->
            val noLead = assertThrows(SoulException.Gate::class.java) {
                e.ledgerAppend(fact("答应你").copy(entryType = "promise"))
            }
            assertEquals("MO_NO_LEAD", noLead.code)
            val badType = assertThrows(SoulException.Gate::class.java) { e.ledgerAppend(fact("x").copy(entryType = "nope")) }
            assertEquals("BAD_TYPE", badType.code)
            val badRef = assertThrows(SoulException.Gate::class.java) { e.ledgerAppend(fact("x").copy(ledgerRef = "idx:cmp_1")) }
            assertEquals("INVALID_REF", badRef.code)
        }
    }

    /** 400 条大约 100KB，会越过 64KB 的封存线；重开后每一行都在，哈希链完整。 */
    @Test
    fun stressAcrossSealThenReopenKeepsEveryRow() {
        open().use { e -> assertEquals(400u, e.debugStressLedger(400u)) }
        open().use { e ->
            assertNull(e.readOnlyState())
            assertEquals(402uL, e.status().ledgerRows)
            var after = 0uL
            var seen = 0
            while (true) {
                val page = e.ledgerPage(LedgerQuery(afterRow = after, limit = 500u))
                seen += page.entries.size
                if (!page.hasMore) break
                after = page.entries.last().rowId
            }
            assertEquals(402, seen)
        }
        val segments = File(root, "data/ledger/02-墨").listFiles { f -> f.name.startsWith("seg-") }!!.size
        assertTrue("应已封存出至少两个分段，实际 $segments", segments >= 2)
    }

    @Test
    fun quickCheckIsCleanAndPushed() = runBlocking {
        val events = EngineEventsBridge()
        open(events).use { e ->
            val r = e.runDoctor(DoctorMode.FAST)
            assertEquals(r.checks.toString(), CheckStatus.OK, r.overall)
            assertEquals(CheckStatus.OK, r.checks.first { it.id == "mo" }.status)
            // 真机上 statvfs 可用：存储空间是真查的，不是 info
            assertEquals(CheckStatus.OK, r.checks.first { it.id == "storage" }.status)
            assertTrue("没实现的检查项必须是 pending", r.counts.pending > 0u)
            val pushed = withTimeout(5_000) { events.lastDoctor.first { it != null } }
            assertEquals("推给界面的和返回的是同一份", r, pushed)
        }
    }

    /** 判据 ④ 的设备部分（不含回合）：在 App 私有目录的临时数据根上整体打开引擎，深检全部干净。 */
    @Test
    fun deepDoctorIsCleanOnFreshRoot() = runBlocking {
        open().use { e ->
            val r = e.runDoctor(DoctorMode.DEEP)
            // net（LLM 连通）不计入总判定：全新数据根上还没填 key，它报 warn 是如实的
            val bad = r.checks.filter { it.id != "net" && (it.status == CheckStatus.ERROR || it.status == CheckStatus.WARN) }
            assertTrue(bad.toString(), bad.isEmpty())
            assertEquals(CheckStatus.OK, r.overall)
        }
    }

    @Test
    fun tamperedLedgerOpensLedgerOnlyReadOnly() = runBlocking {
        open().use { e -> e.ledgerAppend(fact("第一条")) }
        val seg = File(root, "data/ledger/02-墨/seg-000001.jsonl")
        seg.writeText(seg.readText().replaceFirst("第一条", "第二条"))
        val events = EngineEventsBridge()
        open(events).use { e ->
            val state = e.readOnlyState()
            assertNotNull(state)
            assertEquals(ReadOnlyLevel.LEDGER_ONLY, state!!.level)
            val pushed = withTimeout(5_000) { events.readOnly.first { it != null } }
            assertEquals("打开时就推给界面", ReadOnlyLevel.LEDGER_ONLY, pushed?.level)
            val ro = assertThrows(SoulException.ReadOnly::class.java) { e.ledgerAppend(fact("x")) }
            assertEquals("READONLY", ro.code)
            // 只读时照样能读，但只给校验通过的前缀：被改过的第 3 行不会被当真
            val page = e.ledgerPage(LedgerQuery(0uL, 10u))
            assertEquals(listOf(1uL, 2uL), page.entries.map { it.rowId })
            assertTrue(page.entries.none { it.text.contains("第二条") })
        }
        val copies = File(root, "data/ledger/02-墨").listFiles { f -> f.name.contains(".corrupt-") }!!.size
        assertEquals("应另存一份损坏副本", 1, copies)
    }

    private companion object {
        const val ACTOR = "11111111-1111-4111-8111-111111111111"
    }
}
