package dev.agentsoul.mobile.ui.chat

import java.text.Normalizer
import java.util.Locale

/** App-owned labels are deliberately separate from the text of a conversation.
 * A choice never combines two histories or changes the session's model. */
internal data class TopicRef(val sid: String, val actor: String, val created: ULong, val label: String) {
    val key: String get() = "$sid/$actor/$created"
}

internal sealed interface Destination {
    data class Resume(val topic: TopicRef) : Destination
    data class Choose(val topics: List<TopicRef>) : Destination
    object Create : Destination
}

internal object TopicRouting {
    private val ignore = setOf("我们", "咱们", "继续", "上次", "刚才", "一下", "确认", "问题", "事情", "关于", "帮我")
    private fun clean(text: String) = Normalizer.normalize(text, Normalizer.Form.NFKC).lowercase(Locale.ROOT).trim()
    private fun cues(text: String): Set<String> {
        val terms = mutableSetOf<String>()
        for (word in Regex("[\\p{IsHan}]+|[a-z0-9][a-z0-9._-]+").findAll(clean(text.take(1000)))) {
            val w = word.value
            if (w.first() in '\u3400'..'\u9fff') terms.addAll(w.windowed(2).filterNot { it in ignore })
            else terms.add(w)
        }
        return terms
    }

    fun route(draft: String, topics: List<TopicRef>, pin: String? = null): Destination {
        if (pin != null) return topics.singleOrNull { it.key == pin }?.let { Destination.Resume(it) }
            ?: Destination.Choose(emptyList())
        val input = clean(draft.substringBefore(ADVICE_DELIMITER))
        if (input.isBlank()) return Destination.Choose(emptyList())
        if (newTopicPattern.containsMatchIn(input)) return Destination.Create
        if (pauseRoutingPattern.containsMatchIn(input)) return Destination.Choose(emptyList())
        val direct = topics.filter { clean(it.label).let { title -> title.length >= 2 && input.contains(title) } }
        for (topic in direct) {
            val title = clean(topic.label)
            var from = input.indexOf(title)
            var mentions = 0
            while (from >= 0) {
                val prefix = input.substring(maxOf(0,from-96),from)
                if (++mentions > 4 || excludedTitlePrefix.containsMatchIn(prefix)) return Destination.Choose(emptyList())
                from = input.indexOf(title,from + title.length)
            }
        }
        if (direct.size == 1) return Destination.Resume(direct.first())
        if (direct.size > 1) return Destination.Choose(direct)
        val query = cues(input)
        val matches = topics.map { entry -> entry to cues(entry.label).count { it in query } }
            .filter { it.second > 0 }.sortedByDescending { it.second }
        // Weak overlaps are visible hints only. A recent screen is not evidence.
        if (matches.isNotEmpty()) return Destination.Choose(matches.map { it.first })
        if (topics.isNotEmpty() && Regex("^(继续|接着|上次|刚才|再来|continue|resume)").containsMatchIn(input)) {
            return Destination.Choose(topics)
        }
        return Destination.Create
    }
}

/** Only the specific FFI step-limit result can open another bounded round.
 * Invalidations and all other terminal outcomes clear the lease. */
internal data class TopicLease(
    val key: String, val turn: String, val round: Int, val endsAt: Long,
    val lastResult: String = "",
) {
    fun next(activeKey: String?, finished: String, now: Long, atStepLimit: Boolean, guarded: Boolean, result: String): TopicLease? {
        if (key != activeKey || turn.isBlank() || turn != finished || !atStepLimit || guarded || now >= endsAt || round !in 1..2) return null
        if (lastResult.isNotEmpty() && lastResult == result) return null
        return copy(round = round + 1, lastResult = result)
    }
}
