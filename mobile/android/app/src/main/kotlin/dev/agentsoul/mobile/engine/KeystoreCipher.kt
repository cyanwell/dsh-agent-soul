package dev.agentsoul.mobile.engine

import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.security.keystore.StrongBoxUnavailableException
import android.util.Log
import androidx.annotation.RequiresApi
import dev.agentsoul.mobile.core.CipherException
import dev.agentsoul.mobile.core.SecretCipher
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.ProviderException
import java.security.UnrecoverableEntryException
import java.security.UnrecoverableKeyException
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Android Keystore 实现的 [SecretCipher]（DESIGN.md v0.2 §6.5）。
 *
 * - AES-256-GCM，密钥存在 AndroidKeyStore，不可导出；不要求用户解锁（后台心跳也要用）。
 * - 密文格式：`0x01 | iv(12 字节) | 密文和 16 字节认证标签`。
 * - 线程安全：加密和解密用同一把锁串行执行（对话、心跳、自检可能同时调用）。
 * - 生成密钥时优先 StrongBox（API 28+）；遇到 StrongBoxUnavailableException / ProviderException
 *   稳定回退普通 Keystore，并记下回退结果，本进程内不再尝试 StrongBox。
 * - 绝不记录明文；日志里只出现异常类名。
 */
class KeystoreCipher : SecretCipher {

    private val lock = Any()

    @Volatile
    private var strongBoxUnavailable = false

    /** 尝试过几次 StrongBox（测试用：回退一次以后，后续生成密钥不应再尝试）。 */
    @Volatile
    var strongBoxAttempts = 0
        private set

    /** 这个实例是否已经退回普通 Keystore。 */
    val strongBoxFellBack: Boolean get() = strongBoxUnavailable

    override fun encrypt(alias: String, plaintext: ByteArray): ByteArray = synchronized(lock) {
        try {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.ENCRYPT_MODE, keyFor(alias))
            val iv = cipher.iv
            if (iv.size != IV_LEN) throw CipherException.Failed("意外的 IV 长度：${iv.size}")
            val sealed = cipher.doFinal(plaintext)
            ByteArray(1 + IV_LEN + sealed.size).also { out ->
                out[0] = FORMAT_VERSION
                System.arraycopy(iv, 0, out, 1, IV_LEN)
                System.arraycopy(sealed, 0, out, 1 + IV_LEN, sealed.size)
            }
        } catch (e: CipherException) {
            throw e
        } catch (e: KeyPermanentlyInvalidatedException) {
            throw CipherException.KeyUnavailable("密钥已永久失效：${e.javaClass.simpleName}")
        } catch (e: GeneralSecurityException) {
            throw CipherException.Failed("加密失败：${e.javaClass.simpleName}")
        } catch (e: ProviderException) {
            throw CipherException.Failed("Keystore 加密失败：${e.javaClass.simpleName}")
        }
    }

    override fun decrypt(alias: String, ciphertext: ByteArray): ByteArray = synchronized(lock) {
        if (ciphertext.size < 1 + IV_LEN + TAG_BYTES || ciphertext[0] != FORMAT_VERSION) {
            throw CipherException.Failed("密文格式不对（长度 ${ciphertext.size}）")
        }
        try {
            // 查密钥也放在 try 里：Keystore 被清空、换机后，取条目本身就可能抛异常
            val key = existingKey(alias) ?: throw CipherException.KeyUnavailable("Keystore 里没有这个别名的密钥")
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(TAG_BYTES * 8, ciphertext, 1, IV_LEN))
            cipher.doFinal(ciphertext, 1 + IV_LEN, ciphertext.size - 1 - IV_LEN)
        } catch (e: CipherException) {
            throw e
        } catch (e: AEADBadTagException) {
            throw CipherException.Failed("认证失败：密文被改动，或者密钥已经换过")
        } catch (e: KeyPermanentlyInvalidatedException) {
            throw CipherException.KeyUnavailable("密钥已永久失效：${e.javaClass.simpleName}")
        } catch (e: UnrecoverableKeyException) {
            throw CipherException.KeyUnavailable("密钥无法恢复：${e.javaClass.simpleName}")
        } catch (e: UnrecoverableEntryException) {
            throw CipherException.KeyUnavailable("Keystore 条目无法恢复：${e.javaClass.simpleName}")
        } catch (e: GeneralSecurityException) {
            throw CipherException.Failed("解密失败：${e.javaClass.simpleName}")
        } catch (e: ProviderException) {
            throw CipherException.Failed("Keystore 解密失败：${e.javaClass.simpleName}")
        }
    }

    private fun keyStore(): KeyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }

    private fun existingKey(alias: String): SecretKey? =
        (keyStore().getEntry(alias, null) as? KeyStore.SecretKeyEntry)?.secretKey

    private fun keyFor(alias: String): SecretKey = existingKey(alias) ?: generate(alias)

    private fun generate(alias: String): SecretKey {
        if (!strongBoxUnavailable && Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            tryStrongBox(alias)?.let { return it }
        }
        return generate(alias, strongBox = false)
    }

    @RequiresApi(Build.VERSION_CODES.P)
    private fun tryStrongBox(alias: String): SecretKey? =
        try {
            strongBoxAttempts++
            generate(alias, strongBox = true)
        } catch (e: StrongBoxUnavailableException) {
            strongBoxUnavailable = true
            Log.i(TAG, "这台设备没有 StrongBox，退回普通 Keystore")
            null
        } catch (e: ProviderException) {
            strongBoxUnavailable = true
            Log.i(TAG, "StrongBox 生成密钥失败（${e.javaClass.simpleName}），退回普通 Keystore")
            null
        }

    private fun generate(alias: String, strongBox: Boolean): SecretKey {
        val builder = KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setRandomizedEncryptionRequired(true)
        if (strongBox && Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            builder.setIsStrongBoxBacked(true)
        }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        generator.init(builder.build())
        return generator.generateKey()
    }

    private companion object {
        const val TAG = "AgentSoul"
        const val ANDROID_KEYSTORE = "AndroidKeyStore"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val FORMAT_VERSION: Byte = 0x01
        const val IV_LEN = 12
        const val TAG_BYTES = 16
    }
}
