package dev.agentsoul.mobile.ui

import android.app.Application
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.core.BlindspotOverview
import dev.agentsoul.mobile.core.BlindspotView
import dev.agentsoul.mobile.core.LedgerDraft
import dev.agentsoul.mobile.core.SessionFilter
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.components.Toasts
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/*
 * 记忆页「我不确定的事」（K-14 盲区，FFI 20 §1.20 B）：检索时 AI 弃权（找不到、拿不准）的话题，没解盲的在前、次数多的在前。
 * 每条：话题、被问到几次、最近一次的原因（内核给的中文句子，原样显示）、最多 3 条脱敏样例。
 * 解盲两种：
 * - 「补一条记忆」：写一条账本 fact（写入者用最近的会话），拿到门牌 墨:<行> 再 resolveBlindspot(topic, sourcePtr)，记进 resolvedByPtr；
 * - 「已经说过了」：不写账本，直接标为已解。
 * 测试标签：blindspots_page、blindspots_counts、blindspot_<i>、blindspot_teach_<i>、blindspot_resolve_<i>、blindspot_note、blindspot_save。
 */

class BlindspotsVm(app: Application) : EngineVm(app) {
    private val _o = MutableStateFlow<BlindspotOverview?>(null)
    val overview: StateFlow<BlindspotOverview?> = _o.asStateFlow()

    fun refresh() = io { e -> _o.value = e.blindspots(50u) }

    /** 直接标为已解；teach 非空时先写一条账本 fact，再带上它的门牌。 */
    fun resolve(topic: String, teach: String?) = io { e ->
        val ptr = teach?.trim()?.takeIf { it.isNotEmpty() }?.let { text ->
            val writer = e.listSessions(SessionFilter(archived = false)).maxByOrNull { it.updatedAt }?.sessionId
                ?: e.createSession(null).sessionId
            val row = e.ledgerAppend(LedgerDraft(entryType = "fact", text = text, ledgerRef = null, feel = null, actorUuid = writer, audience = null, scene = null))
            "墨:${row.rowId}"
        }
        val r = e.resolveBlindspot(topic, ptr)
        Toasts.show(if (r == null) "这个话题已经不在列表里了" else if (ptr != null) "记下了，以后问到「$topic」就能找到" else "已标为解决")
        _o.value = e.blindspots(50u)
    }
}

@Composable
fun BlindspotsScreen(vm: BlindspotsVm = viewModel()) {
    val o by vm.overview.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { vm.refresh() }
    var teaching by remember { mutableStateOf<BlindspotView?>(null) }
    val p = Soul.palette
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(SoulSpacing.gutter).testTag("blindspots_page"),
        verticalArrangement = Arrangement.spacedBy(SoulSpacing.gutter),
    ) {
        ErrorLine(err) { vm.dismissError() }
        Text("检索时拿不准、找不到的话题。告诉它一次（补一条记忆），以后再问到就能答上。", style = Soul.type.caption)
        OutlinedButton(onClick = { vm.refresh() }) { Text("刷新") }
        val x = o ?: return@Column
        Text("还没解决 ${x.openCount} 个 · 已解决 ${x.resolvedCount} 个 · 共 ${x.totalCount} 个", style = Soul.type.body, modifier = Modifier.testTag("blindspots_counts"))
        if (x.items.isEmpty()) Text("目前没有拿不准的话题。", style = Soul.type.caption)
        x.items.forEachIndexed { i, b ->
            val open = b.status == "open"
            SoulCard(Modifier.fillMaxWidth().testTag("blindspot_$i"), accentBar = if (open) p.warn else p.ok) {
                CardTitle(b.topic) { SemanticBadge(if (open) "没解决" else "已解决", if (open) p.warn else p.ok) }
                Text("问到 ${b.abstainCount} 次 · 最近 ${b.lastAbstainAt.replace('T', ' ').take(16)}", style = Soul.type.micro)
                if (b.lastReason.isNotBlank()) Text(b.lastReason, style = Soul.type.caption)
                b.samples.forEach { s -> Text("「$s」", style = Soul.type.micro) }
                if (open) {
                    Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m), verticalAlignment = Alignment.CenterVertically) {
                        OutlinedButton(onClick = { teaching = b }, modifier = Modifier.testTag("blindspot_teach_$i")) { Text("补一条记忆") }
                        TextButton(onClick = { vm.resolve(b.topic, null) }, modifier = Modifier.testTag("blindspot_resolve_$i")) { Text("已经说过了") }
                    }
                } else {
                    b.resolvedAt?.let { Text("解决于 ${it.replace('T', ' ').take(16)}" + (b.resolvedByPtr?.let { r -> " · 来自 ${displayRef(r, DEFAULT_LEDGER_NAME)}" } ?: ""), style = Soul.type.micro) }
                }
            }
        }
    }

    teaching?.let { b ->
        var text by remember(b.topic) { mutableStateOf("关于「${b.topic}」：") }
        AlertDialog(
            onDismissRequest = { teaching = null },
            title = { Text("补一条记忆") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("写进账本（事实），这个话题就标为解决，以后检索能找到它。", style = Soul.type.caption)
                    OutlinedTextField(value = text, onValueChange = { text = it.take(2000) }, modifier = Modifier.fillMaxWidth().testTag("blindspot_note"))
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    teaching = null
                    vm.resolve(b.topic, text)
                }, enabled = text.isNotBlank(), modifier = Modifier.testTag("blindspot_save")) { Text("写入并解决") }
            },
            dismissButton = { TextButton(onClick = { teaching = null }) { Text("算了") } },
        )
    }
}

