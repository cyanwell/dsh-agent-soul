package dev.agentsoul.mobile

import androidx.test.ext.junit.runners.AndroidJUnit4
import dev.agentsoul.mobile.ui.desktop.normalizeAddress
import dev.agentsoul.mobile.ui.desktop.validPairCode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** 「连接电脑」的输入校验（UI-CONTRACT §1.13：只收 IP，不收主机名；IPv6 要方括号；默认端口 8898）。纯逻辑。 */
@RunWith(AndroidJUnit4::class)
class UiDesktopLinkTest {

    @Test
    fun addresses() {
        assertEquals("192.168.1.20:8898", normalizeAddress("192.168.1.20"))
        assertEquals("192.168.1.20:9000", normalizeAddress(" 192.168.1.20:9000 "))
        assertEquals("10.0.2.2:8898", normalizeAddress("http://10.0.2.2/"))
        assertEquals("[fd00::1]:8898", normalizeAddress("[fd00::1]"))
        assertEquals("[fd00::1]:8899", normalizeAddress("[fd00::1]:8899"))
        // 不收主机名、不带方括号的 IPv6、越界端口和网段
        assertNull(normalizeAddress("my-pc.local"))
        assertNull(normalizeAddress("fd00::1"))
        assertNull(normalizeAddress("192.168.1.300"))
        assertNull(normalizeAddress("192.168.1.20:70000"))
        assertNull(normalizeAddress("192.168.1.20:abc"))
        assertNull(normalizeAddress(""))
        assertNull(normalizeAddress("192.168.1.20/path"))
    }

    @Test
    fun pairCodes() {
        assertTrue(validPairCode("012345"))
        assertTrue(validPairCode(" 987654 "))
        assertFalse(validPairCode("12345"))
        assertFalse(validPairCode("1234567"))
        assertFalse(validPairCode("12a456"))
    }
}
