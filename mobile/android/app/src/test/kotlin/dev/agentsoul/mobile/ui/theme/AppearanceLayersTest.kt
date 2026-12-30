package dev.agentsoul.mobile.ui.theme

import org.junit.Assert.*
import org.junit.Test

class AppearanceLayersTest {
    @Test fun userWallpaperCannotChangePresetThemeMotionOrPower() {
        assertEquals(UiPreset.IonStarTide, UiPreset.resolve(null))
        assertEquals(UiPreset.IonStarTide, UiPreset.resolve("astral-island"))
        assertEquals(UiPreset.TideArc, UiPreset.resolve("tide-r2"))
        for (layout in UiPreset.entries) for (theme in SoulThemeId.entries) {
            val start = AppearancePrefs(themeId = theme, uiPreset = layout, motion = MotionMode.Reduced)
            val next = start.withWallpaper(SoulThemeId.Dusk)
            assertEquals(theme, ThemePrefs.effectiveTheme(next, false))
            assertEquals(layout, next.uiPreset)
            assertEquals(SoulThemeId.Dusk, next.wallpaper)
            assertEquals(MotionMode.Reduced, ThemePrefs.effectiveMotion(next, false))
            assertEquals(start, next.withWallpaper(null))
            assertFalse(ThemePrefs.effectiveBackdrop(next.copy(lowPower = true)))
            assertEquals(MotionMode.Off, ThemePrefs.effectiveMotion(next.copy(lowPower = true), false))
            assertTrue(layout.styleFor(theme.slug).radius <= layout.radius)
            assertTrue(layout.styleFor(theme.slug).motionMs in 1..220)
        }
    }

    @Test fun wallpapersRememberTheirOwningPresetAndFallbackDoesNotDecodeCommunityAssets() {
        val a = AppearancePrefs(uiPreset = UiPreset.Classic).withWallpaper(SoulThemeId.Astral)
        val b = a.copy(uiPreset = UiPreset.TideArc)
        assertNull(b.wallpaper)
        assertFalse(ThemePrefs.effectiveBackdrop(b.copy(communityId = "x")))
        val c = b.withWallpaper(SoulThemeId.Dusk).copy(uiPreset = UiPreset.Classic)
        assertEquals(SoulThemeId.Astral, c.wallpaper)
        assertEquals(SoulThemeId.Dusk, c.copy(uiPreset = UiPreset.TideArc).wallpaper)
    }
}
