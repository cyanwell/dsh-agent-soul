package dev.agentsoul.mobile.ui.chat

import android.content.Context
import dev.agentsoul.mobile.core.SessionSummary
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * 会话的置顶、星标、改名：只存手机本地（SharedPreferences），不改引擎里的会话标题，和电脑端一样
 * （电脑端 left_rail.rs:39-41、351-374 也只存本地）。
 */
data class SessionMeta(
    val pinned: Set<String> = emptySet(),
    val starred: Set<String> = emptySet(),
    val titles: Map<String, String> = emptyMap(),
) {
    /** 界面上显示的标题：改过名的用改的，否则用引擎里的标题，都没有就「会话 + id 尾巴」。 */
    fun title(s: SessionSummary): String = titles[s.sessionId] ?: s.title ?: "会话 ${s.sessionId.takeLast(10)}"
}

class SessionPrefs private constructor(context: Context) {
    private val sp = context.getSharedPreferences("sessions_local", Context.MODE_PRIVATE)
    private val _state = MutableStateFlow(load())
    val state: StateFlow<SessionMeta> = _state.asStateFlow()

    /**
     * 本轮步数上限（A32 / F05）：输入区那个小选择，全局一份、所有会话共用，存手机本地。
     * 和电脑端一样（shell.html 的 `agentsoul.chat.maxSteps` 存在浏览器本地，也不分会话）。
     */
    private val _stepCap = MutableStateFlow(StepCap.entries.firstOrNull { it.key == sp.getString(K_STEPS, null) } ?: StepCap.FOLLOW)
    val stepCap: StateFlow<StepCap> = _stepCap.asStateFlow()

    fun setStepCap(c: StepCap) {
        sp.edit().putString(K_STEPS, c.key).apply()
        _stepCap.value = c
    }

    private fun load(): SessionMeta {
        val titles = sp.all.filterKeys { it.startsWith(T) }.mapNotNull { (k, v) -> (v as? String)?.let { k.removePrefix(T) to it } }.toMap()
        return SessionMeta(
            pinned = sp.getStringSet(K_PIN, emptySet()).orEmpty().toSet(),
            starred = sp.getStringSet(K_STAR, emptySet()).orEmpty().toSet(),
            titles = titles,
        )
    }

    fun togglePin(sid: String) {
        val now = _state.value.pinned.let { if (sid in it) it - sid else it + sid }
        sp.edit().putStringSet(K_PIN, now).apply()
        _state.value = _state.value.copy(pinned = now)
    }

    fun toggleStar(sid: String) {
        val now = _state.value.starred.let { if (sid in it) it - sid else it + sid }
        sp.edit().putStringSet(K_STAR, now).apply()
        _state.value = _state.value.copy(starred = now)
    }

    /** 空串 = 恢复原标题。最多 40 字、去掉换行。 */
    fun rename(sid: String, title: String) {
        val t = title.replace('\n', ' ').trim().take(40)
        val e = sp.edit()
        if (t.isEmpty()) e.remove(T + sid) else e.putString(T + sid, t)
        e.apply()
        _state.value = _state.value.copy(titles = if (t.isEmpty()) _state.value.titles - sid else _state.value.titles + (sid to t))
    }

    /** 会话被删掉时把本地记录一起清掉。 */
    fun forget(sid: String) {
        sp.edit().remove(T + sid).putStringSet(K_PIN, _state.value.pinned - sid).putStringSet(K_STAR, _state.value.starred - sid).apply()
        _state.value = SessionMeta(_state.value.pinned - sid, _state.value.starred - sid, _state.value.titles - sid)
    }

    companion object {
        private const val K_PIN = "pinned"
        private const val K_STAR = "starred"
        private const val T = "title:"
        private const val K_STEPS = "step_cap"

        @Volatile
        private var instance: SessionPrefs? = null

        fun get(context: Context): SessionPrefs =
            instance ?: synchronized(this) { instance ?: SessionPrefs(context.applicationContext).also { instance = it } }

        /** 排序：置顶在前，其次星标，其余按最近更新在前（电脑端 left_rail.rs:274-296）。 */
        fun order(list: List<SessionSummary>, meta: SessionMeta): List<SessionSummary> =
            list.sortedWith(
                compareBy<SessionSummary>({ if (it.sessionId in meta.pinned) 0 else 1 }, { if (it.sessionId in meta.starred) 0 else 1 })
                    .thenByDescending { it.updatedAt },
            )
    }
}
