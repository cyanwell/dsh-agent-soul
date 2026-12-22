package dev.agentsoul.mobile.ui.theme.community

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * 导入主题包的本地审核（U-14）。标准答案 resources/soultheme/fixtures.json 是用电脑端 v4.2.4 theme-audit.mjs 跑出来的：
 * 21 份仓库清单（旗舰 + 模板）和 20 个自造坏样本，每条记着电脑端在手机子集里报的「拦下」和「提醒」代码。
 * 比对时不传旗舰 id（电脑端默认也不查和内置主题重名），手机独有的检查另有用例。
 */
class SoulthemeAuditTest {

    private data class Case(val name: String, val text: String, val blockers: Set<String>, val advisories: Set<String>)

    private fun fixtures(): List<Case> {
        val raw = javaClass.classLoader!!.getResource("soultheme/fixtures.json")!!.readText()
        @Suppress("UNCHECKED_CAST")
        val list = StrictJson.parse(raw) as List<Map<String, Any?>>
        return list.map { m ->
            Case(
                m["name"] as String,
                m["text"] as String,
                (m["blockers"] as List<*>).map { it as String }.toSet(),
                (m["advisories"] as List<*>).map { it as String }.toSet(),
            )
        }
    }

    @Test
    fun matchesDesktopAuditOnFixtures() {
        val cases = fixtures()
        assertTrue("标准答案至少 40 条", cases.size >= 40)
        val bad = cases.mapNotNull { c ->
            val r = SoulthemeAudit.audit(c.text, emptySet())
            val b = r.blockers.map { it.code }.toSet()
            val a = r.advisories.map { it.code }.toSet()
            if (b == c.blockers && a == c.advisories) null else "${c.name}: 拦下 $b（应为 ${c.blockers}），提醒 $a（应为 ${c.advisories}）"
        }
        assertTrue(bad.joinToString("\n"), bad.isEmpty())
    }

    @Test
    fun flagshipIdsAreRejectedOnMobile() {
        val abyssal = fixtures().first { it.name == "abyssal-biolume" }
        val r = SoulthemeAudit.audit(abyssal.text, setOf("abyssal-biolume"))
        assertEquals(listOf("R2_BUILTIN_ID_COLLISION"), r.blockers.map { it.code })
        assertNull(r.theme)
    }

    @Test
    fun passingThemeIsMapped() {
        val light = fixtures().first { it.name == "light-ok" }
        val r = SoulthemeAudit.audit(light.text, emptySet())
        assertTrue(r.ok)
        val t = r.theme
        assertNotNull(t)
        t!!
        assertEquals("paper-light", t.id)
        assertTrue(t.isLight)
        assertEquals(0xFFF4F1EA, t.colors[ThemeSlots.CANVAS])
        assertEquals(0xFF00557A, t.colors[ThemeSlots.ACCENT_PRIMARY])
        // rgba(255,255,255,0.8) → 透明度 204
        assertEquals(0xCCFFFFFF, t.colors[ThemeSlots.GLASS])
        assertFalse(r.isPackage)
        assertTrue("渐变和光晕列为已忽略：${r.ignored}", r.ignored.any { it.contains("渐变") })
    }

    @Test
    fun packageIsUnwrappedAndAssetsIgnored() {
        val pkg = fixtures().first { it.name == "package-v1" }
        val r = SoulthemeAudit.audit(pkg.text, emptySet())
        assertTrue(r.isPackage)
        assertEquals(setOf("R1_BORDER_CONTRAST"), r.blockers.map { it.code }.toSet())
    }

    @Test
    fun colorSchemeInvalidIsRejectedButMissingIsInferred() {
        val src = fixtures().first { it.name == "light-ok" }.text
        // 写了但不是 dark / light：拦下
        val auto = src.replace("\"colorScheme\": \"light\"", "\"colorScheme\": \"auto\"")
        assertEquals(listOf("MOBILE_COLOR_SCHEME_INVALID"), SoulthemeAudit.audit(auto, emptySet()).blockers.map { it.code })
        // 大小写不同照样认（U-39，同电脑端运行时）
        assertTrue(SoulthemeAudit.audit(src.replace("\"colorScheme\": \"light\"", "\"colorScheme\": \" Light \""), emptySet()).theme!!.isLight)
        // 没写：按画布亮度判断，浅米色画布是浅色
        val missing = src.replace("\"colorScheme\": \"light\",", "")
        assertFalse(missing.contains("colorScheme"))
        val r = SoulthemeAudit.audit(missing, emptySet())
        assertTrue(r.blockers.toString(), r.ok)
        assertTrue(r.theme!!.isLight)
        // 深色画布推断成深色
        val dark = fixtures().first { it.name == "abyssal-biolume" }.text
        assertFalse(SoulthemeAudit.audit(dark.replace(Regex("\"colorScheme\":\\s*\"dark\",?"), ""), emptySet()).theme!!.isLight)
    }

    @Test
    fun shellProfileIsAcceptedAndListedAsIgnored() {
        val src = fixtures().first { it.name == "light-ok" }.text
        val v12 = src.replaceFirst("{", "{\"shell_profile\": \"tide-arc\", ")
        val r = SoulthemeAudit.audit(v12, emptySet())
        assertTrue(r.blockers.toString(), r.ok)
        assertTrue(r.ignored.toString(), r.ignored.any { it.contains("shell_profile") })
    }

    @Test
    fun storedFormatRoundTrips() {
        val t = SoulthemeAudit.audit(fixtures().first { it.name == "light-ok" }.text, emptySet()).theme!!
        val back = CommunityThemes.decode(CommunityThemes.encode(t.copy(name = "带\"引号\\和\n换行")))
        assertEquals(t.copy(name = "带\"引号\\和\n换行"), back)
    }

    @Test
    fun builtInSamplePasses() {
        val r = SoulthemeAudit.audit(dev.agentsoul.mobile.ui.settings.SAMPLE_SOULTHEME, setOf("abyssal-biolume"))
        assertTrue("内置样本要能过审：${r.blockers}", r.ok)
        assertTrue(r.isPackage)
        assertEquals("sample-paper", r.theme?.id)
    }

    @Test
    fun strictJson() {
        assertEquals(mapOf("a" to 1L, "b" to listOf(true, null, 2.5, "x")), StrictJson.parse("""{"a":1,"b":[true,null,2.5,"x"]}"""))
        assertEquals("中\n", StrictJson.parse("\"\\u4e2d\\n\""))
        for (bad in listOf("""{"a":1,"a":2}""", "{", "[1,]", """{"a":1} x""", "tru", "\"a")) {
            assertTrue("应当报错：$bad", runCatching { StrictJson.parse(bad) }.isFailure)
        }
    }

    @Test
    fun colors() {
        assertEquals(SoulthemeAudit.Rgba(17.0, 34.0, 51.0, 1.0), SoulthemeAudit.parseColor("#123"))
        assertEquals(SoulthemeAudit.Rgba(1.0, 2.0, 3.0, 0.5), SoulthemeAudit.parseColor("rgba(1, 2, 3, 0.5)"))
        assertNull(SoulthemeAudit.parseColor("hsl(0, 0%, 0%)"))
        assertNull(SoulthemeAudit.parseColor("rgb(300, 0, 0)"))
        val white = SoulthemeAudit.parseColor("#FFFFFF")!!
        val black = SoulthemeAudit.parseColor("#000")!!
        assertEquals(21.0, SoulthemeAudit.contrastRatio(white, black), 1e-9)
    }
}
