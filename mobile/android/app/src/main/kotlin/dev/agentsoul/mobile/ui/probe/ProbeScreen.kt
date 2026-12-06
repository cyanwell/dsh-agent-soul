package dev.agentsoul.mobile.ui.probe

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.BuildConfig
import dev.agentsoul.mobile.core.CheckStatus
import dev.agentsoul.mobile.core.DoctorReport
import dev.agentsoul.mobile.core.EngineInfo
import dev.agentsoul.mobile.core.KeyState
import dev.agentsoul.mobile.core.ReadOnlyLevel
import dev.agentsoul.mobile.engine.TurnUiState
import dev.agentsoul.mobile.ui.ExpandableText

@Composable
fun ProbeScreen(vm: ProbeViewModel = viewModel()) {
    val info by vm.info.collectAsStateWithLifecycle()
    val log by vm.log.collectAsStateWithLifecycle()
    val turn by vm.turn.collectAsStateWithLifecycle()
    val readOnly by vm.readOnly.collectAsStateWithLifecycle()
    val ledger by vm.ledger.collectAsStateWithLifecycle()
    val doctor by vm.doctor.collectAsStateWithLifecycle()
    val providers by vm.providers.collectAsStateWithLifecycle()
    var input by rememberSaveable { mutableStateOf("") }

    Scaffold { padding ->
        LazyColumn(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding)
                .consumeWindowInsets(padding)
                .imePadding(),
            contentPadding = PaddingValues(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            item {
                Text("开发者工具：Rust → UniFFI → Kotlin/Compose", style = MaterialTheme.typography.titleLarge)
                readOnly?.let { ro ->
                    val what = if (ro.level == ReadOnlyLevel.WHOLE) "引擎整体只读" else "账本只读"
                    Text("$what（${ro.code}）：${ro.reason}", color = MaterialTheme.colorScheme.error)
                }
            }
            item { InfoCard(info) }
            item {
                LedgerCard(
                    ui = ledger,
                    doctor = doctor,
                    onCheck = vm::quickCheck,
                    onAppend = { vm.appendFact(input) },
                    onStress = vm::stress,
                )
            }
            item { ProviderCard(ui = providers, vm = vm) }
            item { DemoTurnCard(turn, onStart = vm::startDemo, onCancel = vm::cancelDemo) }
            item {
                ButtonRow("同步 ping" to vm::ping, "异步 ping" to vm::pingAsync)
                ButtonRow("密钥往返" to vm::cipherRoundtrip, "TLS 自检" to vm::tlsSelftest)
                ButtonRow("只读错误" to { vm.fail("READONLY") }, "闸门错误" to { vm.fail("GATE") })
                ButtonRow("发出后断网" to { vm.fail("NETWORK_AFTER_SEND") }, "故意 panic" to vm::panic)
            }
            item {
                OutlinedTextField(
                    value = input,
                    onValueChange = { input = it },
                    label = { Text("中文输入测试（「写一条 fact」会把这里的字写进账本）") },
                    modifier = Modifier.fillMaxWidth(),
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                    keyboardActions = KeyboardActions(onSend = { vm.echo(input) }),
                )
            }
            item { Text("日志（最新在上）", style = MaterialTheme.typography.titleSmall) }
            items(log) { line ->
                SelectionContainer { Text(line, style = MaterialTheme.typography.bodySmall) }
            }
        }
    }
}

@Composable
private fun InfoCard(info: EngineInfo?) {
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            if (info == null) {
                Text("引擎打开中……")
                return@Column
            }
            Text("core ${info.coreVersion} · ffi v${info.ffiApiVersion} · uniffi ${info.uniffiVersion}")
            Text("构建 ${info.buildProfile} · git ${info.gitRev}", style = MaterialTheme.typography.bodySmall)
            Text("实际在用的实现（验身份）：", style = MaterialTheme.typography.labelMedium)
            info.components.forEach { c ->
                Text("· ${c.slot} = ${c.implementation}", style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

@Composable
private fun LedgerCard(
    ui: LedgerUi,
    doctor: DoctorReport?,
    onCheck: () -> Unit,
    onAppend: () -> Unit,
    onStress: () -> Unit,
) {
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text("账本与快检（P1）", style = MaterialTheme.typography.titleMedium)
            val s = ui.status
            if (s == null) {
                Text("账本打开中……")
            } else {
                val lead = s.currentLead?.let { "第 ${it.rowId} 行" } ?: "还没有"
                Text("${s.ledgerName}共 ${s.ledgerRows} 行 · 当前主导：$lead")
            }
            ui.bootstrap?.let { b ->
                val seed = if (b.seededRows.isEmpty()) "已有，未重写" else "第 ${b.seededRows.joinToString("、")} 行"
                Text(
                    "首装：新建 ${b.created.size} 项 · 已有 ${b.skipped.size} 项 · 种子 $seed" +
                        (b.seedError?.let { " · 种子没写成：$it" } ?: ""),
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            ButtonRow("快检" to onCheck, "写一条 fact" to onAppend, "压力写 50 条" to onStress)
            if (doctor != null) {
                Text(
                    "引擎推来的体检（${doctor.mode}）：${doctor.overall} · ok ${doctor.counts.ok} · warn ${doctor.counts.warn}" +
                        " · error ${doctor.counts.error} · 未实现 ${doctor.counts.pending} · ${doctor.ms} 毫秒",
                    style = MaterialTheme.typography.labelMedium,
                )
                doctor.checks.filter { it.status != CheckStatus.PENDING }.forEach { c ->
                    Text("· ${c.label}：${c.status} ${c.detail}", style = MaterialTheme.typography.bodySmall)
                }
            }
            if (ui.recent.isNotEmpty()) {
                Text("最近几行（新的在上）：", style = MaterialTheme.typography.labelMedium)
                ui.recent.forEach { e ->
                    // 长文本不再截断：默认折叠两行，点「展开全文」看完整的
                    Text("#${e.rowId} ${e.entryType}", style = MaterialTheme.typography.labelSmall)
                    ExpandableText(e.text, collapsedLines = 2, style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}

private fun KeyState.label(): String = when (this) {
    KeyState.MISSING -> "没有 key"
    KeyState.STORED -> "key 已加密保存"
    KeyState.NEEDS_REENTRY -> "需要重新输入"
    KeyState.NOT_NEEDED -> "免 key"
}

@Composable
private fun ProviderCard(ui: ProviderUi, vm: ProbeViewModel) {
    var provider by rememberSaveable { mutableStateOf("deepseek-official") }
    // 明文 key 只在这个输入框里待到点「保存 key」为止，提交后立刻清空；用 remember，不进可保存的界面状态
    val key = remember { TextFieldState() }
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text("供应商与密钥（P2）", style = MaterialTheme.typography.titleMedium)
            ui.readiness?.let { r ->
                val state = if (r.ready) "可以用" else "还不能用：${r.reason}"
                Text(
                    "当前：${r.provider} / ${r.model} · $state",
                    color = if (r.ready) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.error,
                )
            }
            OutlinedTextField(
                value = provider,
                onValueChange = { provider = it },
                label = { Text("供应商 id") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedSecureTextField(
                state = key,
                label = { Text("API Key（加密存进 Keystore，明文不落盘）") },
                modifier = Modifier.fillMaxWidth(),
            )
            ButtonRow(
                "保存 key" to {
                    vm.saveKey(provider, key.text.toString())
                    key.clearText()
                },
                "清除 key" to { vm.clearKey(provider) },
            )
            ButtonRow("测试连接" to { vm.testProvider(provider) }, "探测模型" to { vm.probeModels(provider) })
            if (BuildConfig.DEBUG) {
                ButtonRow("调试：让密钥失效" to vm::debugInvalidateKey)
            }
            if (ui.probed.isNotEmpty()) {
                Text("${ui.probedFor} 上的模型（点一下选用）：", style = MaterialTheme.typography.labelMedium)
                ui.probed.take(12).forEach { m ->
                    TextButton(onClick = { vm.selectModel(ui.probedFor ?: provider, m) }) { Text(m) }
                }
            }
            Text("供应商：", style = MaterialTheme.typography.labelMedium)
            ui.providers.forEach { p ->
                val proto = if (p.protocolSupported) p.protocol else "${p.protocol}（还没实现）"
                Text(
                    "${if (p.active) "▶ " else "· "}${p.id} · $proto · ${p.keyState.label()}",
                    style = MaterialTheme.typography.bodySmall,
                    color = if (p.keyState == KeyState.NEEDS_REENTRY) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
                )
            }
        }
    }
}

@Composable
private fun DemoTurnCard(turn: TurnUiState, onStart: () -> Unit, onCancel: () -> Unit) {
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("演示回合（流式回调）", style = MaterialTheme.typography.titleMedium)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onClick = onStart) { Text("开始") }
                OutlinedButton(onClick = onCancel) { Text("取消") }
            }
            val status = when {
                turn.finished != null -> "结束：${turn.finished.outcome}"
                turn.state != null -> "状态：${turn.state}"
                else -> "未开始"
            }
            Text(
                "$status · 批次 ${turn.chunks} · seq ${if (turn.outOfOrder) "乱序！" else "连续"} · 结束后回调 ${turn.callbacksAfterFinish}",
                style = MaterialTheme.typography.bodySmall,
            )
            SelectionContainer { Text(turn.text.ifEmpty { "（这里会逐批出现来自 Rust 的文字）" }) }
        }
    }
}

@Composable
private fun ButtonRow(vararg buttons: Pair<String, () -> Unit>) {
    Row(
        modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        buttons.forEach { (label, action) ->
            OutlinedButton(onClick = action, modifier = Modifier.weight(1f)) { Text(label) }
        }
    }
}
