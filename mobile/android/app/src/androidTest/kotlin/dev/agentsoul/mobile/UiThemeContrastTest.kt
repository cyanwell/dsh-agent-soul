package dev.agentsoul.mobile

import androidx.test.ext.junit.runners.AndroidJUnit4
import dev.agentsoul.mobile.ui.theme.AppearancePrefs
import dev.agentsoul.mobile.ui.theme.MotionMode
import dev.agentsoul.mobile.ui.theme.SoulPalettes
import dev.agentsoul.mobile.ui.theme.SoulThemeId
import dev.agentsoul.mobile.ui.theme.ThemePrefs
import dev.agentsoul.mobile.ui.theme.toColorScheme
import dev.agentsoul.mobile.ui.theme.wcagContrast
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * 13 套主题的对比度门禁：照搬电脑端 theme.rs 的 verify_all_themes_wcag_compliance（同一组前景、背景、阈值），
 * 再加上手机端映射给 Material3 的 on* 色必须够用。纯计算，不碰引擎。
 */
@RunWith(AndroidJUnit4::class)
class UiThemeContrastTest {

    @Test
    fun builtInThemesMatchMobilePaletteRegistry() {
        // Verify every mobile entry. Desktop-only themes keep separate IDs.
        assertEquals(
            listOf(
                "abyssal-biolume", "obsidian-prism", "spatial-astral-study", "neo-celadon-editorial", "sunlit-conservatory", "astrolabe-lattice", "golden-dusk-study", "gemini-starcat",
                "p3r-reload", "horizon-porcelain", "horizon-void", "tide-letter-r2", "agentsoul-ion",
            ),
            SoulThemeId.entries.map { it.slug },
        )
        assertEquals(listOf(SoulThemeId.Celadon, SoulThemeId.Sunlit, SoulThemeId.HorizonPorcelain, SoulThemeId.TideLetterR2), SoulPalettes.all.filter { it.isLight }.map { it.id })
    }

    @Test
    fun wcagSameRulesAsDesktop() {
        val bad = mutableListOf<String>()
        for (p in SoulPalettes.all) {
            val surfaces = listOf("surface_0" to p.surface0, "surface_1" to p.surface1, "surface_2" to p.surface2, "surface_3" to p.surface3, "surface_4" to p.surface4)
            val fgs = listOf(
                Triple("text_primary", p.textPrimary, 7.0),
                Triple("text_secondary", p.textSecondary, 4.5),
                Triple("text_muted", p.textMuted, 4.5),
                Triple("accent_primary", p.accentPrimary, 4.5),
                Triple("accent_secondary", p.accentSecondary, 4.5),
                Triple("semantic_ok", p.ok, 4.5),
                Triple("semantic_warn", p.warn, 4.5),
                Triple("semantic_err", p.err, 4.5),
                Triple("semantic_info", p.info, 4.5),
                Triple("seal_red", p.sealRed, 4.5),
            )
            for ((sn, bg) in surfaces) for ((fn, fg, min) in fgs) {
                val r = wcagContrast(fg, bg)
                if (r < min) bad += "${p.id} $fn on $sn: %.2f < %.1f".format(r, min)
            }
            val code = wcagContrast(p.codeText, p.codeBg)
            if (code < 7.0) bad += "${p.id} code_text on code_bg: %.2f".format(code)
            val hair = wcagContrast(p.hairline, p.surface1)
            if (hair < 1.65) bad += "${p.id} hairline on surface_1: %.2f".format(hair)
        }
        assertTrue(bad.joinToString("\n"), bad.isEmpty())
    }

    @Test
    fun materialOnColorsReadable() {
        val bad = mutableListOf<String>()
        for (p in SoulPalettes.all) {
            val cs = p.toColorScheme()
            listOf(
                Triple("onPrimary/primary", cs.onPrimary, cs.primary),
                Triple("onSecondary/secondary", cs.onSecondary, cs.secondary),
                Triple("onError/error", cs.onError, cs.error),
                Triple("onPrimaryContainer/primaryContainer", cs.onPrimaryContainer, cs.primaryContainer),
                Triple("onSurface/surfaceContainerHigh", cs.onSurface, cs.surfaceContainerHigh),
                Triple("onErrorContainer/errorContainer", cs.onErrorContainer, cs.errorContainer),
            ).forEach { (name, fg, bg) ->
                val r = wcagContrast(fg, bg)
                if (r < 4.5) bad += "${p.id} $name: %.2f".format(r)
            }
        }
        assertTrue(bad.joinToString("\n"), bad.isEmpty())
    }

    @Test
    fun motionAndThemeDefaults() {
        val none = AppearancePrefs()
        // 首次安装采用 ION。仅在用户主动选择跟随系统时根据系统明暗切换。
        assertEquals(MotionMode.Off, ThemePrefs.effectiveMotion(none, systemOff = true))
        assertEquals(MotionMode.Full, ThemePrefs.effectiveMotion(none, systemOff = false))
        assertEquals(SoulThemeId.IonTide, ThemePrefs.effectiveTheme(none, systemDark = true))
        assertEquals(SoulThemeId.IonTide, ThemePrefs.effectiveTheme(none, systemDark = false))
        val follow = none.copy(themeId = null)
        assertEquals(SoulThemeId.Abyssal, ThemePrefs.effectiveTheme(follow, systemDark = true))
        assertEquals(SoulThemeId.Celadon, ThemePrefs.effectiveTheme(follow, systemDark = false))
        assertEquals(SoulThemeId.entries.toSet(), SoulPalettes.all.map { it.id }.toSet())
        // 用户明确选过的优先
        val chosen = AppearancePrefs(themeId = SoulThemeId.Starcat, motion = MotionMode.Reduced)
        assertEquals(MotionMode.Reduced, ThemePrefs.effectiveMotion(chosen, systemOff = true))
        assertEquals(SoulThemeId.Starcat, ThemePrefs.effectiveTheme(chosen, systemDark = false))
    }

    /** U-05 低功耗：盖一层，动效一律关、背景图不画；底下的选择不动，关掉低功耗就回原样。 */
    @Test
    fun lowPowerOverridesMotionAndBackdrop() {
        val off = AppearancePrefs(motion = MotionMode.Full, backdrop = true)
        assertFalse("默认不开低功耗", off.lowPower)
        assertEquals(MotionMode.Full, ThemePrefs.effectiveMotion(off, systemOff = false))
        assertTrue(ThemePrefs.effectiveBackdrop(off))
        val on = off.copy(lowPower = true)
        assertEquals(MotionMode.Off, ThemePrefs.effectiveMotion(on, systemOff = false))
        assertFalse(ThemePrefs.effectiveBackdrop(on))
        assertEquals(MotionMode.Full, on.motion)
        assertTrue(on.backdrop)
    }

    /** 2.6 阅读场景自动降暗：阅读页 min(1, 0.20)，灵境和设置全画幅；关掉开关全页统一（电脑端 effective_backdrop_opacity）。 */
    @Test
    fun readingDimBackdrop() {
        val on = AppearancePrefs()
        assertTrue("默认开着阅读降暗", on.readingDim)
        assertEquals(0.20f, ThemePrefs.effectiveBackdropAlpha(on, readingSurface = true), 1e-6f)
        assertEquals(1f, ThemePrefs.effectiveBackdropAlpha(on, readingSurface = false), 1e-6f)
        val off = on.copy(readingDim = false)
        assertEquals(1f, ThemePrefs.effectiveBackdropAlpha(off, readingSurface = true), 1e-6f)
        // 哪些页算阅读页
        listOf("chat", "chat/desktop", "memory", "events").forEach { assertTrue(it, dev.agentsoul.mobile.ui.isReadingRoute(it)) }
        listOf("stage", "settings", "settings/appearance", "settings/desktop").forEach { assertTrue(it, !dev.agentsoul.mobile.ui.isReadingRoute(it)) }
    }
}