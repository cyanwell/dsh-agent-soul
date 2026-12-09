package dev.agentsoul.mobile.ui

import dev.agentsoul.mobile.ui.theme.SoulSpacing

import android.app.Application
import androidx.compose.foundation.clickable
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.core.CheckItem
import dev.agentsoul.mobile.core.CheckStatus
import dev.agentsoul.mobile.core.Diagnosis
import dev.agentsoul.mobile.core.DoctorMode
import dev.agentsoul.mobile.core.DoctorReport
import dev.agentsoul.mobile.core.HeartbeatOutcome
import dev.agentsoul.mobile.core.HeartbeatTrigger
import dev.agentsoul.mobile.core.InboxFilter
import dev.agentsoul.mobile.core.InboxItem
import dev.agentsoul.mobile.core.InboxStatus
import dev.agentsoul.mobile.core.LedgerDraft
import dev.agentsoul.mobile.core.LedgerEntryView
import dev.agentsoul.mobile.core.LedgerQuery
import dev.agentsoul.mobile.core.OnboardingAnswers
import dev.agentsoul.mobile.core.SessionFilter
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.withContext

@Composable
fun ErrorLine(text: String?, onDismiss: () -> Unit) {
    if (text == null) return
    Row(Modifier.fillMaxWidth().padding(horizontal = SoulSpacing.gutter), verticalAlignment = Alignment.CenterVertically) {
        Text(text, color = MaterialTheme.colorScheme.error, modifier = Modifier.weight(1f).testTag("error_text"), style = MaterialTheme.typography.bodySmall)
        TextButton(onClick = onDismiss) { Text("知道了") }
    }
}

/** 长文本：默认折叠成几行，超出时给「展开全文 / 收起」；短的原样换行显示，不截断。 */
@Composable
fun ExpandableText(
    text: String,
    modifier: Modifier = Modifier,
    collapsedLines: Int = 4,
    style: TextStyle = MaterialTheme.typography.bodyMedium,
) {
    var expanded by rememberSaveable(text) { mutableStateOf(false) }
    var overflows by remember(text) { mutableStateOf(false) }
    Column(modifier) {
        Text(
            text,
            style = style,
            softWrap = true,
            maxLines = if (expanded) Int.MAX_VALUE else collapsedLines,
            overflow = TextOverflow.Ellipsis,
            onTextLayout = { if (!expanded) overflows = it.hasVisualOverflow },
        )
        if (overflows || expanded) {
            TextButton(onClick = { expanded = !expanded }, modifier = Modifier.testTag("expand_toggle")) {
                Text(if (expanded) "收起" else "展开全文")
            }
        }
    }
}

private val MO_REF = Regex("^墨:([1-9][0-9]*)$")

/** 门牌给人看：`墨:12` 显示成「<账本名> 第 12 行」，别的门牌原样。门牌本身（协议）不变。 */
fun displayRef(ref: String, ledgerName: String): String =
    MO_REF.find(ref.trim())?.let { "$ledgerName 第 ${it.groupValues[1]} 行" } ?: ref

/** 界面上填的引用：只填行号就按门牌 `墨:<行号>` 写（和电脑端通用），别的原样交给引擎校验。 */
fun refFromInput(raw: String): String? {
    val s = raw.trim()
    if (s.isEmpty()) return null
    return if (s.all { it.isDigit() }) "墨:${s.trimStart('0').ifEmpty { "0" }}" else s
}

/** 账本条目类型的中文名（类型代码是协议，照旧）。 */
fun ledgerTypeLabel(type: String): String = when (type) {
    "fact" -> "事实"
    "gain" -> "得"
    "loss" -> "失"
    "promise" -> "承诺"
    "lead" -> "主导"
    "shelved" -> "搁置"
    "persona" -> "人格"
    "container" -> "容器"
    else -> type
}

// —— 首启向导 ——

class OnboardingVm(app: Application) : EngineVm(app) {
    private val _defaults = MutableStateFlow<OnboardingAnswers?>(null)
    val defaults: StateFlow<OnboardingAnswers?> = _defaults.asStateFlow()
    private val _llm = MutableStateFlow<dev.agentsoul.mobile.core.LlmReadiness?>(null)
    val llm: StateFlow<dev.agentsoul.mobile.core.LlmReadiness?> = _llm.asStateFlow()

    init {
        io { _defaults.value = it.onboardingDefaults() }
    }

    fun refreshLlm() = io { e -> _llm.value = e.status().llm }

    fun finish(name: String, call: String, ledger: String, done: () -> Unit) = io { e ->
        e.completeOnboarding(OnboardingAnswers(name, call, ledger.trim().ifEmpty { null }))
        done()
    }
}

/**
 * 首启三步（电脑端「首启 3 步引导」settings_panel.rs:6221-6792）：① 认识 → ② 配置模型 → ③ 启程。
 * 电脑端第 2 步是「宿主一键接入」，手机上不适用，换成手机原有的「认识」一步放在最前。
 * 模型那一步可以跳过（以后在设置里配）。
 */
@Composable
fun OnboardingScreen(onDone: () -> Unit, vm: OnboardingVm = viewModel()) {
    val d by vm.defaults.collectAsStateWithLifecycle()
    val llm by vm.llm.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    var step by rememberSaveable { mutableStateOf(0) }
    var name by rememberSaveable { mutableStateOf("") }
    var call by rememberSaveable { mutableStateOf("") }
    var ledger by rememberSaveable { mutableStateOf("") }
    LaunchedEffect(d) {
        d?.let {
            if (name.isEmpty()) name = it.assistantName
            if (call.isEmpty()) call = it.userCall
        }
    }
    LaunchedEffect(step) { if (step == 2) vm.refreshLlm() }
    val p = dev.agentsoul.mobile.ui.theme.Soul.palette
    val t = dev.agentsoul.mobile.ui.theme.Soul.type
    Column(Modifier.fillMaxSize().padding(top = SoulSpacing.l)) {
        Text("AgentSoul 首启 3 步引导", style = t.title, modifier = Modifier.padding(horizontal = SoulSpacing.xl))
        Stepper(step, listOf("1 认识", "2 配置模型", "3 启程"))
        Box(Modifier.weight(1f).fillMaxWidth()) {
            when (step) {
                0 -> Column(Modifier.fillMaxSize().padding(horizontal = SoulSpacing.xl).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(SoulSpacing.gutter)) {
                    Text("第一次见面", style = MaterialTheme.typography.headlineSmall)
                    Text("给这个住在手机里的灵魂起个名字，再告诉它怎么称呼你。以后都可以在书房里改（hub/SELF.src.md）。", style = MaterialTheme.typography.bodyMedium)
                    OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text("它叫什么") }, modifier = Modifier.fillMaxWidth().testTag("onboarding_name"))
                    OutlinedTextField(value = call, onValueChange = { call = it }, label = { Text("它怎么称呼你") }, modifier = Modifier.fillMaxWidth().testTag("onboarding_call"))
                    OutlinedTextField(
                        value = ledger,
                        onValueChange = { ledger = it },
                        label = { Text("它的账本叫什么（可不填）") },
                        placeholder = { Text("不填就叫「$DEFAULT_LEDGER_NAME」") },
                        supportingText = { Text("账本只追加、不能改，记着承诺、事实、得失。名字随时能在设置里改。") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth().testTag("onboarding_ledger"),
                    )
                }
                1 -> dev.agentsoul.mobile.ui.providers.ProvidersScreen()
                else -> Column(Modifier.fillMaxSize().padding(horizontal = SoulSpacing.xl).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(SoulSpacing.itemX)) {
                    Text("一切准备就绪，即将启程", style = t.title)
                    dev.agentsoul.mobile.ui.components.SoulCard {
                        Text("它叫：$name", style = t.body)
                        Text("它称呼你：$call", style = t.body)
                        Text("账本：" + ledger.trim().ifEmpty { DEFAULT_LEDGER_NAME }, style = t.body)
                        val r = llm
                        Text(
                            when {
                                r == null -> "对话模型：读取中…"
                                r.ready -> "对话模型：${r.provider} / ${r.model} · 可以对话"
                                else -> "对话模型：还不能用（${r.reason ?: "没配好"}），以后在「设置 → 模型与供应商」配"
                            },
                            style = t.body.copy(color = if (r?.ready == true) p.ok else p.warn),
                            modifier = Modifier.testTag("onboarding_llm"),
                        )
                    }
                }
            }
        }
        ErrorLine(err) { vm.dismissError() }
        Row(Modifier.fillMaxWidth().padding(horizontal = SoulSpacing.xl, vertical = SoulSpacing.gutter), horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
            if (step > 0) OutlinedButton(onClick = { step-- }, modifier = Modifier.testTag("onboarding_back")) { Text("上一步") }
            Spacer(Modifier.weight(1f))
            when (step) {
                0 -> Button(onClick = { step = 1 }, enabled = name.isNotBlank() && call.isNotBlank(), modifier = Modifier.testTag("onboarding_next")) { Text("下一步") }
                1 -> Button(onClick = { step = 2 }, modifier = Modifier.testTag("onboarding_next_model")) { Text("下一步") }
                else -> Button(onClick = { vm.finish(name, call, ledger, onDone) }, enabled = name.isNotBlank() && call.isNotBlank(), modifier = Modifier.testTag("onboarding_done")) { Text("完成并启程") }
            }
        }
    }
}

/** 三节点进度条（电脑端 render_wizard_stepper）。 */
@Composable
private fun Stepper(step: Int, labels: List<String>) {
    val p = dev.agentsoul.mobile.ui.theme.Soul.palette
    Row(Modifier.fillMaxWidth().padding(horizontal = SoulSpacing.xl, vertical = SoulSpacing.gutter), verticalAlignment = Alignment.CenterVertically) {
        labels.forEachIndexed { i, l ->
            val c = if (i <= step) p.accentPrimary else p.textMuted
            dev.agentsoul.mobile.ui.components.Dot(c, size = 10.dp)
            Text(" $l", style = dev.agentsoul.mobile.ui.theme.Soul.type.caption.copy(color = c))
            if (i < labels.lastIndex) Box(Modifier.weight(1f).padding(horizontal = SoulSpacing.s).height(1.dp).background(if (i < step) p.accentPrimary else p.hairline))
        }
    }
}

// —— 收件箱 ——

class InboxVm(app: Application) : EngineVm(app) {
    private val _items = MutableStateFlow<List<InboxItem>>(emptyList())
    val items: StateFlow<List<InboxItem>> = _items.asStateFlow()

    fun refresh() = io { _items.value = it.inbox(InboxFilter(includeDone = true)) }

    fun ack(id: String) = io { e ->
        e.inboxAck(id)
        _items.value = e.inbox(InboxFilter(includeDone = true))
    }

    fun reply(id: String?, text: String) = io { e ->
        e.inboxReply(id, text)
        _items.value = e.inbox(InboxFilter(includeDone = true))
    }

    fun heartbeat() = io { e ->
        e.heartbeat(HeartbeatTrigger.MANUAL, null)
        _items.value = e.inbox(InboxFilter(includeDone = true))
    }
}

@Composable
fun InboxScreen(vm: InboxVm = viewModel()) {
    val items by vm.items.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    var replyTo by remember { mutableStateOf<InboxItem?>(null) }
    LaunchedEffect(Unit) { vm.refresh() }
    Column(Modifier.fillMaxSize()) {
        dev.agentsoul.mobile.ui.components.PageHeader("事件", "收件箱：分身的上报经心跳读进来、过宪章闸后放在这里")
        Row(Modifier.fillMaxWidth().padding(SoulSpacing.m), horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
            OutlinedButton(onClick = { vm.refresh() }) { Text("刷新") }
            OutlinedButton(onClick = { vm.heartbeat() }) { Text("立即心跳（读上报）") }
        }
        ErrorLine(err) { vm.dismissError() }
        if (items.isEmpty()) Text("收件箱是空的。分身的上报经心跳读进来、过宪章闸后放在这里。", modifier = Modifier.padding(SoulSpacing.l))
        LazyColumn(Modifier.fillMaxSize().testTag("inbox_list")) {
            items(items, key = { it.id }) { item ->
                dev.agentsoul.mobile.ui.components.SoulCard(Modifier.fillMaxWidth().padding(horizontal = SoulSpacing.m, vertical = SoulSpacing.xs), padding = 0.dp) {
                    Column(Modifier.padding(SoulSpacing.gutter)) {
                        val badge = when (item.status) {
                            InboxStatus.PENDING -> "未读"
                            InboxStatus.SEEN -> "已读"
                            InboxStatus.REPLIED -> "已回复"
                            InboxStatus.BLOCKED -> "宪章拦下"
                        }
                        Text("【$badge】${item.title}", style = MaterialTheme.typography.titleSmall)
                        if (item.facts.isNotBlank()) Text(item.facts, style = MaterialTheme.typography.bodySmall)
                        if (item.why.isNotBlank()) Text("理由：${item.why}", style = MaterialTheme.typography.bodySmall)
                        if (item.overdue) Text("审计超时，等你看", color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.labelSmall)
                        item.charter?.let { Text("宪章：$it", style = MaterialTheme.typography.labelSmall) }
                        if (item.status != InboxStatus.BLOCKED) {
                            Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
                                if (item.status == InboxStatus.PENDING) TextButton(onClick = { vm.ack(item.id) }) { Text("已读") }
                                TextButton(onClick = { replyTo = item }) { Text("回复") }
                            }
                        }
                    }
                }
            }
        }
    }
    replyTo?.let { item ->
        var text by remember(item.id) { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { replyTo = null },
            title = { Text("回复：${item.title}") },
            text = { OutlinedTextField(value = text, onValueChange = { text = it }, modifier = Modifier.testTag("inbox_reply_text")) },
            confirmButton = { Button(onClick = { vm.reply(item.id, text); replyTo = null }, enabled = text.isNotBlank()) { Text("发出") } },
            dismissButton = { TextButton(onClick = { replyTo = null }) { Text("取消") } },
        )
    }
}

// —— 账本 ——

class LedgerVm(app: Application) : EngineVm(app) {
    private val _rows = MutableStateFlow<List<LedgerEntryView>>(emptyList())
    val rows: StateFlow<List<LedgerEntryView>> = _rows.asStateFlow()
    private val _sessions = MutableStateFlow<List<Pair<String, String>>>(emptyList())
    val sessions: StateFlow<List<Pair<String, String>>> = _sessions.asStateFlow()
    private val _notice = MutableStateFlow<String?>(null)
    val notice: StateFlow<String?> = _notice.asStateFlow()
    private val _ledgerName = MutableStateFlow(DEFAULT_LEDGER_NAME)
    val ledgerName: StateFlow<String> = _ledgerName.asStateFlow()
    private val _total = MutableStateFlow(0uL)
    val total: StateFlow<ULong> = _total.asStateFlow()

    fun refresh() = io { e ->
        _ledgerName.value = e.ledgerName()
        val total = e.ledgerPage(LedgerQuery(0u, 1u)).total
        _total.value = total
        val after = if (total > 100u) total - 100u else 0u
        _rows.value = e.ledgerPage(LedgerQuery(after, 100u)).entries.reversed()
        _sessions.value = e.listSessions(SessionFilter(archived = false)).map { it.sessionId to (it.title ?: it.sessionId.takeLast(6)) }
    }

    /** 界面上写一条：从 UniFFI 进来算本人操作（promise 由引擎置人签）。写入者是选中会话的 actorUuid。引用只填行号时按门牌 `墨:<行号>` 写。 */
    fun append(type: String, text: String, ref: String, sessionId: String, onDone: () -> Unit) = io { e ->
        val r = e.ledgerAppend(LedgerDraft(type, text, refFromInput(ref), null, sessionId, null, null))
        _notice.value = "已写入第 ${r.rowId} 行（${ledgerTypeLabel(r.entryType)}）"
        withContext(Dispatchers.Main) { onDone() }
        refresh()
    }
}

@Composable
fun LedgerScreen(vm: LedgerVm = viewModel()) {
    val rows by vm.rows.collectAsStateWithLifecycle()
    val sessions by vm.sessions.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    val notice by vm.notice.collectAsStateWithLifecycle()
    val ledgerName by vm.ledgerName.collectAsStateWithLifecycle()
    val total by vm.total.collectAsStateWithLifecycle()
    var type by rememberSaveable { mutableStateOf("fact") }
    var text by rememberSaveable { mutableStateOf("") }
    var ref by rememberSaveable { mutableStateOf("") }
    var menu by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { vm.refresh() }
    // 整页一个列表：标题、写一条、各行一起滚。小屏或键盘弹出时，列表不会被表单挤没
    LazyColumn(Modifier.fillMaxSize().testTag("ledger_list")) {
        item(key = "title") {
            Text(
                "$ledgerName · 共 $total 行 · 只追加、不能改",
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.padding(start = SoulSpacing.gutter, end = SoulSpacing.gutter, top = SoulSpacing.m).testTag("ledger_title"),
            )
        }
        item(key = "form") {
            dev.agentsoul.mobile.ui.components.SoulCard(Modifier.fillMaxWidth().padding(SoulSpacing.m), padding = 0.dp) {
                Column(Modifier.padding(SoulSpacing.gutter), verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("写一条：", style = MaterialTheme.typography.titleSmall)
                        OutlinedButton(onClick = { menu = true }, modifier = Modifier.testTag("ledger_type")) { Text("${ledgerTypeLabel(type)}（$type）") }
                        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                            listOf("fact", "gain", "loss", "shelved", "persona", "lead", "promise").forEach { t ->
                                DropdownMenuItem(text = { Text("${ledgerTypeLabel(t)}（$t）") }, onClick = { type = t; menu = false }, modifier = Modifier.testTag("ledger_type_$t"))
                            }
                        }
                    }
                    if (type == "promise") Text("承诺：从这里写算你本人签字。它必须由当前主导（lead）的会话写，否则闸门会拦下。", style = MaterialTheme.typography.bodySmall)
                    if (type == "lead") Text("主导要写明「第 N 代」，并引用一行（下面填行号，如 1）。", style = MaterialTheme.typography.bodySmall)
                    // 最多显示 6 行、超出在框内滚动：写长了也不会把「追加」按钮挤出屏幕
                    OutlinedTextField(value = text, onValueChange = { text = it }, label = { Text("正文") }, maxLines = 6, modifier = Modifier.fillMaxWidth().testTag("ledger_text"))
                    OutlinedTextField(
                        value = ref,
                        onValueChange = { ref = it },
                        label = { Text("引用（可选）") },
                        placeholder = { Text("填行号，如 1；也可以填别的门牌") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth().testTag("ledger_ref"),
                    )
                    val sid = sessions.firstOrNull()?.first
                    Text(if (sid == null) "还没有会话：先去对话页开一个" else "写入者：会话「${sessions.first().second}」的身份", style = MaterialTheme.typography.labelSmall)
                    Button(
                        onClick = {
                            if (sid != null) {
                                vm.append(type, text, ref, sid) {
                                    // 写成功才清空；被闸门拦下时原文留着，改了再交
                                    text = ""
                                    ref = ""
                                }
                            }
                        },
                        enabled = text.isNotBlank() && sid != null,
                        modifier = Modifier.testTag("ledger_append"),
                    ) { Text("追加") }
                    ErrorLine(err) { vm.dismissError() }
                    notice?.let { Text(it, style = MaterialTheme.typography.labelSmall) }
                }
            }
        }
        items(rows, key = { it.rowId.toLong() }) { e ->
            Column(Modifier.fillMaxWidth().padding(horizontal = SoulSpacing.gutter, vertical = SoulSpacing.s).testTag("ledger_row_${e.rowId}")) {
                Text(
                    "#${e.rowId} · ${ledgerTypeLabel(e.entryType)} · ${e.t}" +
                        // 来源标记（UI-CONTRACT §1.15）：从电脑同步进来的写「来自 <电脑名>」和电脑端原始行号，不当成本机自己写的
                        (if (e.imported) " · " + (e.origin ?: "导入") + (e.legacyLine?.let { "（电脑端第 $it 行）" } ?: "") else "") +
                        (if (e.byUser) " · 人签" else ""),
                    style = MaterialTheme.typography.labelSmall,
                )
                ExpandableText(e.text)
                e.ledgerRef?.let { Text("引用：${displayRef(it, ledgerName)}", style = MaterialTheme.typography.labelSmall) }
            }
        }
    }
}

// —— 体检 ——

class DoctorVm(app: Application) : EngineVm(app) {
    private val _report = MutableStateFlow<DoctorReport?>(null)
    val report: StateFlow<DoctorReport?> = _report.asStateFlow()
    private val _diag = MutableStateFlow<Diagnosis?>(null)
    val diag: StateFlow<Diagnosis?> = _diag.asStateFlow()
    private val _beat = MutableStateFlow<HeartbeatOutcome?>(null)
    val beat: StateFlow<HeartbeatOutcome?> = _beat.asStateFlow()

    fun run(mode: DoctorMode) = io { _report.value = it.runDoctor(mode) }

    fun diagnose(id: String) = io { e -> _diag.value = e.diagnose(listOf(id)).firstOrNull() }

    fun closeDiag() {
        _diag.value = null
    }

    fun heartbeat() = io { e ->
        _beat.value = e.heartbeat(HeartbeatTrigger.MANUAL, null)
        _report.value = e.runDoctor(DoctorMode.FAST)
    }
}

/** 体检状态色：用主题的语义色（电脑端 semantic_ok / warn / err / info）。 */
@Composable
private fun color(s: CheckStatus): Color {
    val p = dev.agentsoul.mobile.ui.theme.Soul.palette
    return when (s) {
        CheckStatus.OK -> p.ok
        CheckStatus.WARN -> p.warn
        CheckStatus.ERROR -> p.err
        CheckStatus.PENDING -> p.textMuted
        CheckStatus.INFO -> p.info
    }
}

@Composable
fun DoctorScreen(vm: DoctorVm = viewModel()) {
    val r by vm.report.collectAsStateWithLifecycle()
    val d by vm.diag.collectAsStateWithLifecycle()
    val beat by vm.beat.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { vm.run(DoctorMode.FAST) }
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(SoulSpacing.m), horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
            Button(onClick = { vm.run(DoctorMode.FAST) }, modifier = Modifier.testTag("doctor_fast")) { Text("快检") }
            OutlinedButton(onClick = { vm.run(DoctorMode.DEEP) }) { Text("深检") }
            OutlinedButton(onClick = { vm.heartbeat() }, modifier = Modifier.testTag("heartbeat_now")) { Text("立即心跳") }
        }
        ErrorLine(err) { vm.dismissError() }
        beat?.let { b ->
            Text(
                if (b.ran) "心跳：" + b.steps.joinToString("，") { "${it.step} ${it.status.name.lowercase()}" } else "心跳跳过：${b.skipped}",
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.padding(horizontal = SoulSpacing.gutter),
            )
        }
        r?.let { rep ->
            Text(
                "整体 ${rep.overall.name.lowercase()} · ok ${rep.counts.ok} / warn ${rep.counts.warn} / error ${rep.counts.error} / 跳过 ${rep.counts.pending}（跳过不等于通过）",
                style = MaterialTheme.typography.titleSmall,
                modifier = Modifier.padding(horizontal = SoulSpacing.gutter).testTag("doctor_overall"),
            )
            LazyColumn(Modifier.fillMaxSize()) {
                items(rep.checks, key = { it.id }) { c: CheckItem ->
                    Row(
                        Modifier.fillMaxWidth().clickable(enabled = c.status == CheckStatus.WARN || c.status == CheckStatus.ERROR) { vm.diagnose(c.id) }.padding(horizontal = SoulSpacing.gutter, vertical = SoulSpacing.s),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("●", color = color(c.status))
                        Column(Modifier.padding(start = SoulSpacing.m)) {
                            Text("${c.label}（${c.id}）", style = MaterialTheme.typography.bodyMedium)
                            Text(c.detail, style = MaterialTheme.typography.bodySmall)
                        }
                    }
                }
            }
        }
    }
    d?.let { x ->
        AlertDialog(
            onDismissRequest = { vm.closeDiag() },
            title = { Text("诊断：${x.checkId}") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
                    Text("说了什么：${x.says}")
                    Text("意味着什么：${x.means}")
                    if (x.locations.isNotEmpty()) Text("在哪里：\n" + x.locations.joinToString("\n"))
                    Text("怎么修：${x.fix}")
                    Text("去看：${x.lookAt}", style = MaterialTheme.typography.bodySmall)
                }
            },
            confirmButton = { TextButton(onClick = { vm.closeDiag() }) { Text("好") } },
        )
    }
}

@Composable
fun SessionChip(title: String, selected: Boolean, onClick: () -> Unit) {
    FilterChip(selected = selected, onClick = onClick, label = { Text(title) })
}
