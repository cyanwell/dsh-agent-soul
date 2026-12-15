package dev.agentsoul.mobile

import android.os.Build
import android.os.SystemClock
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.agentsoul.mobile.core.EngineConfig
import dev.agentsoul.mobile.core.ModelSelection
import dev.agentsoul.mobile.core.ProviderInput
import dev.agentsoul.mobile.core.SessionFilter
import dev.agentsoul.mobile.core.SoulEngine
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.core.TurnOutcome
import dev.agentsoul.mobile.core.UserInput
import dev.agentsoul.mobile.engine.EngineEventsBridge
import dev.agentsoul.mobile.engine.KeystoreCipher
import dev.agentsoul.mobile.engine.TurnSession
import dev.agentsoul.mobile.ui.ark.deleteRestoreBackup
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/**
 * [dev.agentsoul.mobile.engine.EngineHolder.restartEngine]（UI-CONTRACT §1.17 H；方舟导回手机导出包后换根用）：
 * 关掉引擎、用原配置在同一个数据根上重新打开。
 *
 * 用本机模拟 SSE（[LoopbackSse]，不联网、不碰任何真实密钥）跑一个长回合：重开时它要被取消，
 * 旧对象报 `ENGINE_CLOSED`，新引擎拿到单写锁（不是只读）、数据还在、代数 +1。
 */
@RunWith(AndroidJUnit4::class)
class EngineRestartTest {

    private val ctx = InstrumentationRegistry.getInstrumentation().targetContext
    private val app get() = ctx.applicationContext as AgentSoulApp
    private lateinit var server: LoopbackSse

    private fun waitUntil(what: String, timeoutMs: Long = 15_000, cond: () -> Boolean) {
        val deadline = SystemClock.uptimeMillis() + timeoutMs
        while (!cond()) {
            assertTrue("超时：$what", SystemClock.uptimeMillis() < deadline)
            SystemClock.sleep(50)
        }
    }

    @Before
    fun setUp() {
        // 80 段、每段 100ms：回合至少跑 8 秒，重开时一定还在跑
        server = LoopbackSse(chunks = List(80) { "第${it}段，" }, delayMs = 100)
    }

    @After
    fun tearDown() {
        server.close()
    }

    @Test
    fun restartCancelsRunningTurnAndReopensSameRoot() = runBlocking {
        val holder = app.engineHolder
        val old = holder.engine()
        old.saveProvider(ProviderInput("mock-local", "本机模拟", "openai", "http://127.0.0.1:${server.port}/v1", "mock-model", null, null))
        assertTrue("本机地址应免 key", old.selectModel(ModelSelection("mock-local", "mock-model", null)).ready)
        val sid = old.createSession("EngineRestartTest").sessionId
        val session = TurnSession()
        old.startTurn(sid, UserInput("讲一个长故事", emptyList()), session)
        waitUntil("回合开始吐字") { session.ui.value.chunks > 0 }
        val gen0 = holder.generation.value

        val report = holder.restartEngine()

        assertEquals("代数 +1", gen0 + 1, holder.generation.value)
        assertTrue("至少取消了这个在跑的回合：$report", report.cancelledTurns >= 1u)
        waitUntil("旧回合收到 onFinished") { session.ui.value.finished != null }
        assertEquals(TurnOutcome.CANCELLED, session.ui.value.finished!!.outcome)

        val fresh = holder.engine()
        assertNotSame("换上了新引擎", old, fresh)
        assertTrue("同一个数据根：重开前建的会话还在", fresh.listSessions(SessionFilter(archived = false)).any { it.sessionId == sid })
        assertNull("新引擎拿到了单写锁（不是只读）", fresh.status().readOnly)
        fresh.createSession("重开后能写")
        assertNull("没有待换的根时没有换根说明", holder.lastRestoreNote)

        // 旧对象：会报错的方法一律 Busy(ENGINE_CLOSED)
        val err = runCatching { old.createSession("旧对象不该能写") }.exceptionOrNull()
        assertTrue("旧对象应报 Busy(ENGINE_CLOSED)：$err", err is SoulException.Busy && err.code == "ENGINE_CLOSED")
    }

    /**
     * 方舟还原手机导出包 → 关掉再打开（换根）→ 数据根旁边留下 `<数据根>.before-restore-<时间>` → 方舟页的
     * [deleteRestoreBackup] 删得掉它，别的目录一律拒绝。
     *
     * 换根会把整个数据根挪走，所以不碰 App 自己的数据：在 cacheDir 下的独立临时根上开一个引擎，
     * 关闭和重开照 restartEngine 的做法（shutdown → 同一配置 open），用完整个删掉。
     */
    @Test
    fun restoreLeavesBackupThatOnlyTheBackupRuleCanDelete() = runBlocking {
        val home = File(ctx.cacheDir, "restore-backup-test-${System.nanoTime()}").apply { mkdirs() }
        val config = EngineConfig(
            dataRoot = File(home, "data").absolutePath,
            cacheDir = File(home, "cache").absolutePath,
            appVersion = "restore-backup-test",
            deviceModel = Build.MODEL ?: "unknown",
            androidApi = Build.VERSION.SDK_INT.toUInt(),
            locale = "zh-CN",
            debugTools = true,
        )
        var engine: SoulEngine? = null
        try {
            val first = SoulEngine.open(config, KeystoreCipher(), EngineEventsBridge())
            engine = first
            val sid = first.createSession("删备份用例").sessionId
            val export = first.exportBundle("EngineRestartTest")
            assertTrue("导出不该被密钥扫描拦下：${export.blocked}", export.blocked.isEmpty())
            val staged = File(home, "ark-import/test-export.tar").apply { parentFile?.mkdirs() }
            File(export.path).copyTo(staged, overwrite = true)

            val dry = first.arkRestore(staged.absolutePath, true)
            // 演练只认包、不动数据，也不要求重启（内核契约：soul-ffi tests/p15_ark.rs 断言 dry_run 时 restart_required = false）
            assertEquals("演练应认出手机导出包：$dry", dev.agentsoul.mobile.core.BundleKind.MOBILE_EXPORT, dry.kind)
            assertTrue("应是演练：$dry", dry.dryRun)
            assertTrue("演练应报出会还原多少文件：$dry", dry.restoredFiles > 0u)
            assertNull("演练不该挪出备份：$dry", dry.backupPath)
            assertEquals("还没还原，不该有备份", emptyList<File>(), backups(home))
            val r = first.arkRestore(staged.absolutePath, false)
            assertTrue("还原应要求重启：$r", r.restartRequired)

            // 关掉再打开：打开时把现在的数据根挪去备份，再换上暂存区
            first.shutdown(3000u)
            val second = SoulEngine.open(config, KeystoreCipher(), EngineEventsBridge())
            engine = second
            assertNotNull("换了根就有换根说明", second.bootstrapReport().restoreNote)
            assertTrue("包里的会话还在", second.listSessions(SessionFilter(archived = false)).any { it.sessionId == sid })
            val made = backups(home)
            assertEquals("数据根旁边多了一个 .before-restore- 目录：$made", 1, made.size)
            val backup = made.single()

            // 名字不带标记的同级目录：拒绝
            val decoy = File(home, "data-decoy").apply { mkdirs() }
            File(decoy, "keep.txt").writeText("留着")
            assertFalse("不带 .before-restore- 的同级目录不该删", deleteRestoreBackup(decoy.absolutePath, home))
            assertTrue("拒绝后它还在", File(decoy, "keep.txt").isFile)
            // 名字带标记、但不在数据根旁边（多了一层）：拒绝
            val nested = File(decoy, "data.before-restore-nested").apply { mkdirs() }
            assertFalse("不在数据根旁边的不该删", deleteRestoreBackup(nested.absolutePath, home))
            assertTrue("拒绝后它还在", nested.isDirectory)
            // 正在用的数据根：名字不带标记，拒绝
            assertFalse("正在用的数据根不该删", deleteRestoreBackup(config.dataRoot, home))
            assertTrue(File(config.dataRoot).isDirectory)

            assertTrue("备份目录应删得掉", deleteRestoreBackup(backup.absolutePath, home))
            assertFalse("备份目录没了", backup.exists())
            assertTrue("删完新引擎照常能写", second.createSession("删备份以后").sessionId.isNotEmpty())
        } finally {
            engine?.shutdown(3000u)
            home.deleteRecursively()
        }
    }

    /** [home] 下一层、名字带 `.before-restore-` 的目录。 */
    private fun backups(home: File): List<File> =
        home.listFiles { f -> f.isDirectory && f.name.contains(".before-restore-") }?.toList() ?: emptyList()
}
