package dev.agentsoul.mobile.ui.theme

import android.content.Context
import android.provider.Settings
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * 外观偏好：只存手机本地（SharedPreferences），不和电脑端同步（PARITY-PLAN 拍板 3）。
 * - [themeId] 为 null：用户没选过，跟随系统明暗（暗 → 深海鲸歌，亮 → 天青宋韵）。
 * - [motion] 为 null：用户没选过，跟随系统「移除动画」（动画缩放为 0 → Off，否则 Full）（拍板 1）。
 */
data class AppearancePrefs(
    val themeId: SoulThemeId? = null,
    val motion: MotionMode? = null,
    val fontScale: Float = 1f,
    /** 主题背景图（默认开；电脑端 BackdropMode::Image 是默认）。 */
    val backdrop: Boolean = true,
)

class ThemePrefs private constructor(context: Context) {
    private val sp = context.getSharedPreferences(FILE, Context.MODE_PRIVATE)
    private val _state = MutableStateFlow(load())
    val state: StateFlow<AppearancePrefs> = _state.asStateFlow()

    private fun load() = AppearancePrefs(
        themeId = SoulThemeId.fromSlug(sp.getString(K_THEME, null)),
        motion = sp.getString(K_MOTION, null)?.let { v -> MotionMode.entries.firstOrNull { it.name == v } },
        fontScale = sp.getFloat(K_FONT, 1f).takeIf { it.isFinite() }?.coerceIn(FONT_SCALE_MIN, FONT_SCALE_MAX) ?: 1f,
        backdrop = sp.getBoolean(K_BACKDROP, true),
    )

    fun setBackdrop(on: Boolean) {
        sp.edit().putBoolean(K_BACKDROP, on).apply()
        _state.value = _state.value.copy(backdrop = on)
    }

    fun setTheme(id: SoulThemeId?) {
        sp.edit().apply { if (id == null) remove(K_THEME) else putString(K_THEME, id.slug) }.apply()
        _state.value = _state.value.copy(themeId = id)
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
        private const val K_THEME = "theme"
        private const val K_MOTION = "motion"
        private const val K_FONT = "font_scale"
        private const val K_BACKDROP = "backdrop"

        @Volatile
        private var instance: ThemePrefs? = null

        fun get(context: Context): ThemePrefs =
            instance ?: synchronized(this) { instance ?: ThemePrefs(context.applicationContext).also { instance = it } }

        /** 系统「移除动画」：开发者选项或无障碍里把动画缩放设成 0。 */
        fun systemAnimationsOff(context: Context): Boolean =
            Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f

        /** 实际生效的动效档：用户选过的优先，否则跟随系统。 */
        fun effectiveMotion(p: AppearancePrefs, systemOff: Boolean): MotionMode = p.motion ?: if (systemOff) MotionMode.Off else MotionMode.Full

        /** 实际生效的主题：用户选过的优先，否则跟随系统明暗。 */
        fun effectiveTheme(p: AppearancePrefs, systemDark: Boolean): SoulThemeId =
            p.themeId ?: if (systemDark) SoulThemeId.Abyssal else SoulThemeId.Celadon
    }
}
