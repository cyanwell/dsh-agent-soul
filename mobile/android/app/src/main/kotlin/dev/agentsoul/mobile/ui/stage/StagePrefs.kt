package dev.agentsoul.mobile.ui.stage

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/**
 * 鐏靛鐨勬湰鏈哄亸濂斤細鍙瓨鎵嬫満鏈湴锛圫haredPreferences锛夛紝涓嶅拰鐢佃剳绔悓姝ワ紙鍚?ThemePrefs銆丼essionPrefs锛夈€?
 * - [companionInChat]锛氬璇濋〉鏄剧ず浼撮殢鐏靛锛岄粯璁ゅ紑銆傚叆鍙ｅ湪銆屽瑙傘€嶉〉锛圼CompanionSettingCard]锛夈€?
 * - [companionExpanded]锛氫即闅忔潯灞曞紑鎴愬皬鑸炲彴锛岄粯璁ゆ敹璧枫€傜數鑴戠鍙崇考鑸炲彴榛樿鏄睍寮€鐨?
 *   锛坄workspace/mod.rs:843` 鐨?`companion_pip_expanded: true`锛岀獥鍙?鈮?1160px 鏃跺紑绠卞嵆瑙侊級锛?
 *   鎵嬫満绔栧睆鏀句笉涓嬶紝榛樿鏀舵垚涓€琛岋紝鐢ㄦ埛灞曞紑杩囧氨璁颁綇銆?
 */
data class StageUiPrefs(
    val companionInChat: Boolean = false,
    val companionExpanded: Boolean = false,
)

class StagePrefs private constructor(context: Context) {
    private val sp = context.getSharedPreferences(FILE, Context.MODE_PRIVATE)
    private val _state = MutableStateFlow(load())
    val state: StateFlow<StageUiPrefs> = _state.asStateFlow()

    private fun load() = StageUiPrefs(
        companionInChat = sp.getBoolean(K_IN_CHAT, false),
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
