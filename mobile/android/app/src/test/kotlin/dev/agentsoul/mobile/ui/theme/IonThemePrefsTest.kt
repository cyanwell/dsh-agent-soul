package dev.agentsoul.mobile.ui.theme

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class IonThemePrefsTest {
    @Test fun cleanInstallAndExplicitSystemChoiceAreDistinct() {
        assertEquals(SoulThemeId.IonTide, ThemePrefs.readTheme(null))
        assertEquals("agentsoul-ion", SoulThemeId.DEFAULT.slug)
        assertEquals(SoulThemeId.IonTide, ThemePrefs.readTheme("not-a-theme"))
        for (dark in listOf(false, true)) {
            assertEquals(SoulThemeId.IonTide, ThemePrefs.effectiveTheme(AppearancePrefs(), dark))
        }
        val system = ThemePrefs.readTheme("follow-system")
        assertNull(system)
        assertEquals(SoulThemeId.Celadon, ThemePrefs.effectiveTheme(AppearancePrefs(themeId = system), false))
        assertEquals(SoulThemeId.Abyssal, ThemePrefs.effectiveTheme(AppearancePrefs(themeId = system), true))
    }

    @Test fun keepsUserChoiceForEveryShippedTheme() {
        for (id in SoulThemeId.entries) {
            assertEquals(id, ThemePrefs.readTheme(id.slug))
        }
        assertEquals(SoulThemeId.entries.size, SoulThemeId.entries.distinctBy { it.slug }.size)
    }
}
