package dev.agentsoul.mobile.ui.theme

import android.content.Context
import android.provider.Settings
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * 外观偏好：只存手机本地（SharedPreferences），不和电脑端同步（PARITY-PLAN 拍板 3）。
 * - 首启使用 ION。主动选择跟随系统时，[themeId] 为 null，偏好持久化为 follow-system。
 * - [motion] 为 null：用户没选过，跟随系统「移除动画」（动画缩放为 0 → Off，否则 Full）（拍板 1）。
 */
data class AppearancePrefs(
    val themeId: SoulThemeId? = SoulThemeId.DEFAULT,
    val motion: MotionMode? = null,
    val fontScale: Float = 1f,
    /** 主题背景图（默认开；电脑端 BackdropMode::Image 是默认）。 */
    val backdrop: Boolean = true,
    /** 阅读场景自动降暗背景（2.6 reading_dim_backdrop，默认开）：对话、记忆、事件页背景图不透明度不高于 0.20，灵境和设置保持全画幅。 */
    val readingDim: Boolean = true,
    /**
     * 低功耗（U-05，照电脑端 3.1.0 纯白极简低功耗）：开着时动效按「关闭」、不画背景图、灵境和伴随条静止，0 帧空转。
     * 只是盖在上面的一层：不改 [motion]、[backdrop] 本身，关掉后各项自动回到原来的设置。默认关。
     */
    val lowPower: Boolean = false,
    /**
     * 正在用的社区主题（U-14，导入的 .soultheme）的 id；null = 用旗舰主题（[themeId]）。
     * 社区主题被删掉了或读不出来时，按 [themeId] 走（themeId 也是 null 就跟随系统）。
     */
    val communityId: String? = null,
    val uiPreset: UiPreset = UiPreset.IonStarTide,
    val wallpapers: Map<UiPreset,SoulThemeId> = emptyMap(),
) {
    val wallpaper: SoulThemeId? get() = wallpapers[uiPreset]
    fun withWallpaper(id: SoulThemeId?): AppearancePrefs =
        copy(wallpapers = if (id == null) wallpapers - uiPreset else wallpapers + (uiPreset to id))
}

class ThemePrefs private constructor(context: Context) {
    private val sp = context.getSharedPreferences(FILE, Context.MODE_PRIVATE)
    private val _state = MutableStateFlow(load())
    val state: StateFlow<AppearancePrefs> = _state.asStateFlow()

    private fun load() = AppearancePrefs(
        themeId = readTheme(sp.getString(K_THEME, null)),
        motion = sp.getString(K_MOTION, null)?.let { v -> MotionMode.entries.firstOrNull { it.name == v } },
        fontScale = sp.getFloat(K_FONT, 1f).takeIf { it.isFinite() }?.coerceIn(FONT_SCALE_MIN, FONT_SCALE_MAX) ?: 1f,
        backdrop = sp.getBoolean(K_BACKDROP, true),
        readingDim = sp.getBoolean(K_READING_DIM, true),
        lowPower = sp.getBoolean(K_LOW_POWER, false),
        communityId = sp.getString(K_COMMUNITY, null),
        uiPreset = UiPreset.resolve(sp.getString(K_PRESET, null)),
        wallpapers = UiPreset.entries.mapNotNull { preset ->
            SoulThemeId.fromSlug(sp.getString(K_WALL+ preset.id,null))?.let { preset to it }
        }.toMap(),
    )

    /** 用一套社区主题（U-14）；null = 不用社区主题，回到旗舰主题那一项。 */
    fun setCommunity(id: String?) {
        sp.edit().apply { if (id == null) remove(K_COMMUNITY) else putString(K_COMMUNITY, id) }.apply()
        _state.value = _state.value.copy(communityId = id)
    }

    fun setPreset(preset: UiPreset) {
        sp.edit().putString(K_PRESET, preset.id).apply()
        _state.value = _state.value.copy(uiPreset = preset)
    }

    fun setWallpaper(id: SoulThemeId?) {
        val before = _state.value
        val key = K_WALL + before.uiPreset.id
        sp.edit().apply { if (id == null) remove(key) else putString(key, id.slug) }.apply()
        _state.value = before.withWallpaper(id)
    }

    fun setLowPower(on: Boolean) {
        sp.edit().putBoolean(K_LOW_POWER, on).apply()
        _state.value = _state.value.copy(lowPower = on)
    }

    fun setReadingDim(on: Boolean) {
        sp.edit().putBoolean(K_READING_DIM, on).apply()
        _state.value = _state.value.copy(readingDim = on)
    }

    fun setBackdrop(on: Boolean) {
        sp.edit().putBoolean(K_BACKDROP, on).apply()
        _state.value = _state.value.copy(backdrop = on)
    }

    /** 选旗舰主题（或跟随系统）：同时不再用社区主题。 */
    fun setTheme(id: SoulThemeId?) {
        sp.edit().apply {
            putString(K_THEME, id?.slug ?: FOLLOW_SYSTEM)
            remove(K_COMMUNITY)
        }.apply()
        _state.value = _state.value.copy(themeId = id, communityId = null)
    }

    fun setMotion(m: MotionMode?) {
        sp.edit().apply { if (m == null) remove(K_MOTION) else putString(K_MOTION, m.name) }.apply()
        _state.value = _state.value.copy(motion = m)
    }

    fun setFontScale(k: Float) {
        val v = k.coerceIn(FONT_SCALE_MIN, FONT_SCALE_MAX)
        sp.edit().putFloat(K_FONT, v).apply()
        _state.value = _state.value.copy(fontScale = v)
    }

    companion object {
        private const val FILE = "appearance"
        private const val K_PRESET = "ui_preset"
        private const val K_WALL = "wallpaper."
        private const val K_THEME = "theme"
        private const val FOLLOW_SYSTEM = "follow-system"
        internal fun readTheme(value: String?): SoulThemeId? =
            if (value == FOLLOW_SYSTEM) null else SoulThemeId.fromSlug(value) ?: SoulThemeId.DEFAULT
        private const val K_MOTION = "motion"
        private const val K_FONT = "font_scale"
        private const val K_BACKDROP = "backdrop"
        private const val K_READING_DIM = "reading_dim"
        private const val K_LOW_POWER = "low_power"
        private const val K_COMMUNITY = "community_theme"

        /** 阅读页背景不透明度上限（电脑端 effective_backdrop_opacity，theme.rs:1495-1506 @5dad624）。 */
        const val READING_DIM_MAX = 0.20f

        /** 生效的背景图不透明度：阅读页且开着降暗时 min(1, 0.20)，否则 1（手机上没有单独的背景不透明度设置，底数恒为 1）。 */
        fun effectiveBackdropAlpha(p: AppearancePrefs, readingSurface: Boolean): Float =
            if (readingSurface && p.readingDim) READING_DIM_MAX else 1f

        @Volatile
        private var instance: ThemePrefs? = null

        fun get(context: Context): ThemePrefs =
            instance ?: synchronized(this) { instance ?: ThemePrefs(context.applicationContext).also { instance = it } }

        /** 系统「移除动画」：开发者选项或无障碍里把动画缩放设成 0。 */
        fun systemAnimationsOff(context: Context): Boolean =
            Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f

        /** 实际生效的动效档：开着低功耗时一律关闭；否则用户选过的优先，再否则跟随系统。 */
        fun effectiveMotion(p: AppearancePrefs, systemOff: Boolean): MotionMode =
            if (p.lowPower) MotionMode.Off else p.motion ?: if (systemOff) MotionMode.Off else MotionMode.Full

        /** 社区主题不解码外来图。用户明确选择内置壁纸时可以显示，低功耗一律关闭。 */
        fun effectiveBackdrop(p: AppearancePrefs): Boolean = p.backdrop && !p.lowPower && (p.communityId == null || p.wallpaper != null)

        /** 实际生效的主题：用户选过的优先，否则跟随系统明暗。 */
        fun effectiveTheme(p: AppearancePrefs, systemDark: Boolean): SoulThemeId =
            p.themeId ?: if (systemDark) SoulThemeId.Abyssal else SoulThemeId.Celadon
    }
}
