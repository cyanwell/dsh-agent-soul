package dev.agentsoul.mobile.ui.chat

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.ui.theme.Soul
import java.util.Locale

internal const val ADVICE_DELIMITER = "\n\n【万我建议】"
internal fun localAdvisor(text: String): List<AdvisorCard> {
    val query = text.substringBefore(ADVICE_DELIMITER).take(8000).lowercase(Locale.ROOT)
    if (query.isBlank()) return emptyList()
    return advisorCards.map { card -> card to card.keys.count { query.contains(it) } }
        .filter { it.second > 0 && !text.contains(it.first.check) }
        .sortedByDescending { it.second }.take(3).map { it.first }
}

@Composable
internal fun LocalAdvisor(
    owner: String?,
    draft: String,
    prior: String?,
    setDraft: (String) -> Unit,
) {
    var backup by remember(owner) { mutableStateOf<Pair<String,String>?>(null) }
    var open by remember(owner) { mutableStateOf(false) }
    val raw = if (draft.isBlank()) prior.orEmpty() else draft
    val suggestions = remember(raw) { localAdvisor(raw) }
    val undo = backup?.takeIf { it.second == draft }
    LaunchedEffect(owner,draft) { if (backup?.second != draft) backup=null }
    if (suggestions.isEmpty() && undo==null) return
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).testTag("local_advisor"),
        horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        if (suggestions.isNotEmpty()) TextButton(onClick = { open = !open }) {
            Text(if (open) "收起智库" else if (draft.isBlank()) "万我智库 · 下一句" else "万我智库 · 补充草稿")
        }
        if (undo!=null) TextButton(onClick = { setDraft(undo.first);backup=null;open=false }) { Text("撤回原稿") }
    }
    if (open) {
        for (suggestion in suggestions) {
            TextButton(onClick = {
                val changed = when {
                    draft.isBlank() -> suggestion.check
                    ADVICE_DELIMITER in draft -> draft + "\n" + suggestion.check
                    else -> draft + ADVICE_DELIMITER + "\n" + suggestion.check
                }
                if (changed.length <= 24000) {
                    backup=(undo?.first ?: draft) to changed
                    setDraft(changed)
                }
                open=false
            }) {
                Text(suggestion.label + " · " + suggestion.check,style=Soul.type.caption)
            }
        }
    }
}
