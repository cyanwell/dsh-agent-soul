package dev.agentsoul.mobile

import android.os.Build
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.agentsoul.mobile.core.CheckStatus
import dev.agentsoul.mobile.core.DoctorMode
import dev.agentsoul.mobile.core.EngineConfig
import dev.agentsoul.mobile.core.KeyState
import dev.agentsoul.mobile.core.SecretCipher
import dev.agentsoul.mobile.core.SoulEngine
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.engine.EngineEventsBridge
import dev.agentsoul.mobile.engine.KeystoreCipher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.security.KeyStore
import java.util.Base64

/**
 * P2 仪器测试 KeystoreSecretsTest（DESIGN.md v0.2 §8 P2、§6.5）：
 * - 设置 key 之后，扫描整个数据根（和缓存目录、App 的 files 目录）找不到 key 的明文；
 * - 密钥失效后，引擎进入「需要重新输入」状态，体检报 error，测试连接报 Cipher；重新输入就恢复；
 * - KeystoreCipher 加解密并发加锁：多线程同时往返全部一致，同一个别名只生成一把密钥；
 * - StrongBox 回退：回退一次以后，后续生成密钥不再尝试 StrongBox。
 *
 * 用独立的 Keystore 别名（把引擎给的别名换掉），不碰 App 自己的密钥。
 */
@RunWith(AndroidJUnit4::class)
class KeystoreSecretsTest {

    private val ctx = InstrumentationRegistry.getInstrumentation().targetContext
    private lateinit var root: File
    private lateinit var alias: String
    private lateinit var keystore: KeystoreCipher

    /** 把引擎传来的别名换成测试专用的别名。 */
    private inner class TestAliasCipher : SecretCipher {
        override fun encrypt(alias: String, plaintext: ByteArray) = keystore.encrypt(this@KeystoreSecretsTest.alias, plaintext)
        override fun decrypt(alias: String, ciphertext: ByteArray) = keystore.decrypt(this@KeystoreSecretsTest.alias, ciphertext)
    }

    private fun config() = EngineConfig(
        dataRoot = File(root, "data").absolutePath,
        cacheDir = File(root, "cache").absolutePath,
        appVersion = "p2-test",
        deviceModel = Build.MODEL ?: "unknown",
        androidApi = Build.VERSION.SDK_INT.toUInt(),
        locale = "zh-CN",
        debugTools = true,
    )

    private fun open() = SoulEngine.open(config(), TestAliasCipher(), EngineEventsBridge())

    private fun deleteAlias(a: String) {
        KeyStore.getInstance("AndroidKeyStore").apply { load(null) }.deleteEntry(a)
    }

    @Before
    fun setUp() {
        root = File(ctx.cacheDir, "keystore-test-${System.nanoTime()}")
        alias = "agentsoul.test.${System.nanoTime()}"
        keystore = KeystoreCipher()
    }

    @After
    fun tearDown() {
        root.deleteRecursively()
        deleteAlias(alias)
    }

    private fun ByteArray.contains(needle: ByteArray): Boolean =
        needle.isNotEmpty() && (0..size - needle.size).any { i -> needle.indices.all { this[i + it] == needle[it] } }

    /** 在这些目录下所有文件里找 key 的明文（UTF-8）和它的 base64。 */
    private fun plaintextHits(key: String, vararg dirs: File): List<String> {
        val raw = key.toByteArray(Charsets.UTF_8)
        val b64 = Base64.getEncoder().encodeToString(raw).toByteArray(Charsets.US_ASCII)
        return dirs.flatMap { d -> d.walkTopDown().filter { it.isFile }.toList() }
            .filter { f -> runCatching { f.readBytes() }.getOrNull()?.let { it.contains(raw) || it.contains(b64) } == true }
            .map { it.path.substringAfter(ctx.packageName) }
    }

    @Test
    fun apiKeyNeverLandsInPlaintext() {
        val key = "sk-test-device-plaintext-${System.nanoTime()}"
        open().use { e ->
            e.setApiKey("deepseek-official", key)
            val llm = e.status().llm
            assertTrue(llm.toString(), llm.ready)
            assertEquals("keystore", llm.keySource)
            assertEquals(KeyState.STORED, e.providers().first { it.id == "deepseek-official" }.keyState)
            assertFalse("供应商列表里不能有 key", e.providers().toString().contains(key))
        }
        val hits = plaintextHits(key, root, ctx.filesDir, ctx.cacheDir)
        assertTrue("明文出现在：$hits", hits.isEmpty())
        val providersJson = File(root, "data/config/providers.json").readText()
        assertTrue(providersJson, providersJson.contains("keystore:deepseek-official"))
        // 重开：用真的 Keystore 解得开
        open().use { e -> assertTrue(e.status().llm.ready) }
    }

    @Test
    fun keystoreInvalidationNeedsReentry() = runBlocking {
        val key = "sk-test-device-reentry-${System.nanoTime()}"
        open().use { e -> e.setApiKey("deepseek-official", key) }
        // 模拟换机、恢复出厂、Keystore 被清空：把这个别名的密钥删掉
        deleteAlias(alias)
        open().use { e ->
            val llm = e.status().llm
            assertFalse(llm.ready)
            assertEquals("密钥需要重新输入", llm.reason)
            assertEquals(KeyState.NEEDS_REENTRY, e.providers().first { it.id == "deepseek-official" }.keyState)
            val report = e.runDoctor(DoctorMode.FAST)
            val secrets = report.checks.first { it.id == "secrets" }
            assertEquals(CheckStatus.ERROR, secrets.status)
            assertEquals(listOf("槽位 deepseek-official"), secrets.evidence)
            try {
                e.testProvider("deepseek-official")
                fail("密钥解不开时测试连接应报 Cipher")
            } catch (ex: SoulException.Cipher) {
                // 预期：不发请求
            }
            // 重新输入：生成新密钥加密，状态恢复
            e.setApiKey("deepseek-official", key)
            assertTrue(e.status().llm.ready)
        }
        assertTrue(plaintextHits(key, root).isEmpty())
    }

    /** §6.5：加密和解密用同一把锁串行，多线程同时往返全部一致；第一次生成密钥也不会被并发生成两次。 */
    @Test
    fun concurrentRoundtripsShareOneLock() = runBlocking {
        val results = (1..16).map { i ->
            async(Dispatchers.IO) {
                val plain = "sk-并发-$i-${System.nanoTime()}".toByteArray()
                val sealed = keystore.encrypt(alias, plain)
                assertFalse(sealed.contains(plain))
                plain to keystore.decrypt(alias, sealed)
            }
        }.awaitAll()
        results.forEach { (plain, opened) -> assertArrayEquals(plain, opened) }
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        assertTrue("别名下应只有一把密钥", ks.containsAlias(alias))
        assertTrue("StrongBox 最多尝试一次（第一次生成时），实际 ${keystore.strongBoxAttempts}", keystore.strongBoxAttempts <= 1)
    }

    /** §6.5：回退一次以后，后续生成密钥不再尝试 StrongBox。没有 StrongBox 的设备（如 MuMu）走回退分支。 */
    @Test
    fun strongBoxFallbackIsRemembered() {
        val second = "$alias.second"
        try {
            keystore.encrypt(alias, "a".toByteArray())
            val afterFirst = keystore.strongBoxAttempts
            keystore.encrypt(second, "b".toByteArray())
            if (keystore.strongBoxFellBack) {
                assertEquals("回退后第二把密钥不应再尝试 StrongBox", afterFirst, keystore.strongBoxAttempts)
            }
            assertArrayEquals("b".toByteArray(), keystore.decrypt(second, keystore.encrypt(second, "b".toByteArray())))
        } finally {
            deleteAlias(second)
        }
    }
}
