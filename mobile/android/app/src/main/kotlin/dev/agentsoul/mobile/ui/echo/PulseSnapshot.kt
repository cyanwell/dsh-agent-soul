package dev.agentsoul.mobile.ui.echo

import org.json.JSONObject
import java.text.Normalizer

internal data class PulseItem(
    val id: String, val revision: Int, val title: String, val scope: String,
    val checks: List<String>, val state: String, val feedback: String, val until: Long
)

internal data class PulseSnapshot(
    val items: List<PulseItem> = emptyList(), val readOnly: Boolean = false,
    val cold: Set<String> = emptySet()
) {
    companion object {
        fun read(raw: String): PulseSnapshot {
            val obj = JSONObject(raw)
            require(obj.getBoolean("ok") && obj.getString("schema") == "echo-pulse/4.4")
            val data = obj.getJSONArray("items")
            val cold = obj.optJSONArray("cold")
            val selected = (0 until (cold?.length() ?: 0)).mapNotNull { cold?.optString(it) }.toSet()
            val list = buildList {
                for (i in 0 until data.length()) {
                    val row = data.getJSONObject(i)
                    if (!row.optBoolean("shared",false)) continue
                    val words = row.getJSONArray("checks")
                    add(PulseItem(row.getString("id"),row.getInt("rev"),row.getString("title"),
                        row.getString("scope"), List(words.length()) { words.getString(it) },
                        row.getString("state"),row.optString("feedback",""),row.optLong("until",0L)))
                }
            }
            return PulseSnapshot(list.sortedByDescending { it.id in selected }, obj.optBoolean("readOnly"),selected)
        }
    }
}

internal data class PulseCheck(val found: List<String>,val missing: List<String>,val unclear: List<String>)

private fun normal(s: String) = Normalizer.normalize(s.trim(), Normalizer.Form.NFKC).lowercase()
private val uncertain = Regex("未添加|未写|取消|撤回|没有|缺失|缺少|不含|不包含|待补|待定|计划补|尚未|还没|missing|todo|not yet|[?？]")

internal fun checkDraft(keys: String, draft: String, complete: Boolean): PulseCheck {
    val labels = keys.split('、',',','，',';','；','\n').map { it.trim() }.filter { it.isNotEmpty() }.distinct()
    val lines = normal(draft).split('。',';','\n','!')
    val found = mutableListOf<String>()
    val missing = mutableListOf<String>()
    val unclear = mutableListOf<String>()
    for (key in labels) {
        val hits = lines.filter { normal(key) in it }
        when {
            hits.isEmpty() && complete && draft.isNotBlank() -> missing.add(key)
            hits.isEmpty() || hits.any { uncertain.containsMatchIn(it) } -> unclear.add(key)
            else -> found.add(key)
        }
    }
    return PulseCheck(found, missing, unclear)
}
