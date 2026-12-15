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
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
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
import dev.agentsoul.mobile.core.HygieneCounts
import dev.agentsoul.mobile.core.HygieneEntry
import dev.agentsoul.mobile.core.HygieneScan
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
 * 记忆页「整理记忆」（K-15 可逆自净，FFI 21 §1.21 A）：
 * - 扫描：列出三类数字（系统注入、二手转录、账本里重复的旧副本）和样例；
 * - 净化：确认后把扫出来的记进隔离，零删除（原话一个字不动，只是检索不再用它们）；拿 added 和扫描时的数核对，对不上就说明；
 * - 已隔离：逐条恢复，或者全部恢复。
 * 测试标签：hygiene_page、hygiene_scan、hygiene_findings、hygiene_sample_<i>、hygiene_purify、hygiene_purify_ok、
 * hygiene_entry_<i>、hygiene_restore_<i>、hygiene_restore_all。
 */

/** 类别的说法。 */
internal fun hygieneKindLabel(kind: String): String = when (kind) {
    "injection" -> "系统注入"
    "secondhand_transcript" -> "二手转录"
    "duplicate_ledger" -> "重复的旧记录"
    "manual" -> "手动隔离"
    else -> kind
}

/** 三类合计（手动隔离不在扫描结果里）。 */
internal fun hygieneTotal(c: HygieneCounts): Long = c.injection.toLong() + c.secondhandTranscript.toLong() + c.duplicateLedger.toLong()

/** 净化以后核对：实际新隔离的和扫描时看到的不一样，给一句说明；一样给 null。 */
internal fun purifyMismatch(expected: Long, added: Long): String? = when {
    added == expected -> null
    added < expected -> "扫描时看到 $expected 条，这次实际隔离了 $added 条：有的已经隔离过，或者扫描以后又有变化。"
    else -> "扫描时看到 $expected 条，这次实际隔离了 $added 条：扫描以后又多了一些。"
}

class HygieneVm(app: Application) : EngineVm(app) {
    private val _scan = MutableStateFlow<HygieneScan?>(null)
    val scan: StateFlow<HygieneScan?> = _scan.asStateFlow()
    private val _entries = MutableStateFlow<List<HygieneEntry>>(emptyList())
    val entries: StateFlow<List<HygieneEntry>> = _entries.asStateFlow()
    private val _scanning = MutableStateFlow(false)
    val scanning: StateFlow<Boolean> = _scanning.asStateFlow()

    fun load() = io { e -> _entries.value = e.hygieneQuarantined(100u) }

    fun runScan() = io { e ->
        _scanning.value = true
        try {
            _scan.value = e.hygieneScan(5000u, null)
            _entries.value = e.hygieneQuarantined(100u)
        } finally {
            _scanning.value = false
        }
    }

    fun purify(expected: Long) = io { e ->
        val r = e.hygienePurify(false, 500u)
        Toasts.show(purifyMismatch(expected, r.added.toLong()) ?: "已隔离 ${r.added} 条，原话都还在，随时可以恢复")
        _scan.value = e.hygieneScan(5000u, null)
        _entries.value = e.hygieneQuarantined(100u)
    }

    fun restore(pointer: String?) = io { e ->
        val r = if (pointer == null) e.hygieneRestore(emptyList(), true) else e.hygieneRestore(listOf(pointer), false)
        Toasts.show("恢复了 ${r.restored} 条")
        _entries.value = e.hygieneQuarantined(100u)
    }
}

@Composable
fun HygieneScreen(vm: HygieneVm = viewModel()) {
    val scan by vm.scan.collectAsStateWithLifecycle()
    val entries by vm.entries.collectAsStateWithLifecycle()
    val scanning by vm.scanning.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { vm.load() }
    var confirm by remember { mutableStateOf(false) }
    val p = Soul.palette
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(SoulSpacing.gutter).testTag("hygiene_page"),
        verticalArrangement = Arrangement.spacedBy(SoulSpacing.gutter),
    ) {
        ErrorLine(err) { vm.dismissError() }
        Text(
            "把检索里的杂音收起来：系统注入的文字、从别处转来的聊天记录、账本里重复的旧副本。只是检索不再用它们，原话一个字不删，随时能恢复。",
            style = Soul.type.caption,
        )
        Button(onClick = { vm.runScan() }, enabled = !scanning, modifier = Modifier.testTag("hygiene_scan")) { Text(if (scanning) "扫描中…" else "扫描") }
        scan?.let { s ->
            SoulCard(Modifier.fillMaxWidth().testTag("hygiene_findings")) {
                CardTitle("这次扫出来的") { Text("看了 ${s.scannedUnits} 条", style = Soul.type.caption) }
                Text("系统注入 ${s.findings.injection} · 二手转录 ${s.findings.secondhandTranscript} · 重复的旧记录 ${s.findings.duplicateLedger}", style = Soul.type.body)
                if (s.nextCursor != null) Text("还没扫完：这一页先看到这么多。", style = Soul.type.micro)
                s.samples.forEachIndexed { i, x ->
                    Column(Modifier.fillMaxWidth().testTag("hygiene_sample_$i")) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            SemanticBadge(hygieneKindLabel(x.kind), p.warn)
                            Text(displayRef(x.pointer, DEFAULT_LEDGER_NAME), style = Soul.type.micro)
                        }
                        Text(x.preview, style = Soul.type.caption)
                        Text(x.reason, style = Soul.type.micro)
                    }
                }
                val total = hygieneTotal(s.findings)
                if (total > 0) {
                    OutlinedButton(onClick = { confirm = true }, modifier = Modifier.testTag("hygiene_purify")) { Text("隔离这 $total 条") }
                } else {
                    Text("没有要整理的。", style = Soul.type.caption)
                }
            }
        }
        SoulCard(Modifier.fillMaxWidth()) {
            CardTitle("已隔离（${entries.size}）") {
                if (entries.isNotEmpty()) TextButton(onClick = { vm.restore(null) }, modifier = Modifier.testTag("hygiene_restore_all")) { Text("全部恢复") }
            }
            if (entries.isEmpty()) Text("还没有隔离的条目。", style = Soul.type.caption)
            entries.forEachIndexed { i, x ->
                Row(Modifier.fillMaxWidth().testTag("hygiene_entry_$i"), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Column(Modifier.weight(1f)) {
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                            SemanticBadge(hygieneKindLabel(x.kind), p.textMuted)
                            Text(displayRef(x.pointer, DEFAULT_LEDGER_NAME), style = Soul.type.micro)
                        }
                        Text(x.reason, style = Soul.type.micro)
                        Text(x.quarantinedAt.replace('T', ' ').take(16), style = Soul.type.micro)
                    }
                    TextButton(onClick = { vm.restore(x.pointer) }, modifier = Modifier.testTag("hygiene_restore_$i")) { Text("恢复") }
                }
            }
        }
    }

    if (confirm) {
        val total = scan?.let { hygieneTotal(it.findings) } ?: 0L
        AlertDialog(
            onDismissRequest = { confirm = false },
            title = { Text("隔离这 $total 条？") },
            text = { Text("只是检索、主动想起、模型查资料时不再用它们；原话一个字不删。隔离以后在下面的列表里随时能恢复。") },
            confirmButton = {
                TextButton(onClick = {
                    confirm = false
                    vm.purify(total)
                }, modifier = Modifier.testTag("hygiene_purify_ok")) { Text("隔离") }
            },
            dismissButton = { TextButton(onClick = { confirm = false }) { Text("算了") } },
        )
    }
}

