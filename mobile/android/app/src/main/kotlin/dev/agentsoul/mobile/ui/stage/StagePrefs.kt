package dev.agentsoul.mobile.ui.stage

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/**
 * 灵境的本机偏好：只存手机本地（SharedPreferences），不和电脑端同步（同 ThemePrefs、SessionPrefs）。
 * - [companionInChat]：对话页显示伴随灵境，默认开。入口在「外观」页（[CompanionSettingCard]）。
 * - [companionExpanded]：伴随条展开成小舞台，默认收起。电脑端右翼舞台默认是展开的
 *   （`workspace/mod.rs:843` 的 `companion_pip_expanded: true`，窗口 ≥ 1160px 时开箱即见）；
 *   手机竖屏放不下，默认收成一行，用户展开过就记住。
 */
data class StageUiPrefs(
    val companionInChat: Boolean = true,
    val companionExpanded: Boolean = false,
)

class StagePrefs private constructor(context: Context) {
    private val sp = context.getSharedPreferences(FILE, Context.MODE_PRIVATE)
    private val _state = MutableStateFlow(load())
    val state: StateFlow<StageUiPrefs> = _state.asStateFlow()

    private fun load() = StageUiPrefs(
        companionInChat = sp.getBoolean(K_IN_CHAT, true),
        companionExpanded = sp.getBoolean(K_EXPANDED, false),
    )

    fun setCompanionInChat(on: Boolean) {
        sp.edit().putBoolean(K_IN_CHAT, on).apply()
        _state.update { it.copy(companionInChat = on) }
    }

    fun setCompanionExpanded(on: Boolean) {
        sp.edit().putBoolean(K_EXPANDED, on).apply()
        _state.update { it.copy(companionExpanded = on) }
    }

    companion object {
        private const val FILE = "stage"
        private const val K_IN_CHAT = "companion_in_chat"
        private const val K_EXPANDED = "companion_expanded"

        @Volatile
        private var instance: StagePrefs? = null

        fun get(context: Context): StagePrefs =
            instance ?: synchronized(this) { instance ?: StagePrefs(context.applicationContext).also { instance = it } }
    }
}
