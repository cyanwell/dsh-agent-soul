package dev.agentsoul.mobile.ui

import dev.agentsoul.mobile.ui.theme.SoulSpacing

import android.app.Application
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.core.AutonomySettings
import dev.agentsoul.mobile.core.CapabilityReport
import dev.agentsoul.mobile.core.ContinuityArm
import dev.agentsoul.mobile.core.ContinuityMode
import dev.agentsoul.mobile.core.ContinuityStatus
import dev.agentsoul.mobile.core.ExportReport
import dev.agentsoul.mobile.core.HeartbeatPolicy
import dev.agentsoul.mobile.core.QuietHours
import dev.agentsoul.mobile.engine.WorkScheduler
import androidx.compose.material3.Icon
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.widthIn
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.platform.LocalContext
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.PageHeader
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.components.SoulIcons
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.ThemePrefs
import kotlin.math.roundToInt
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.io.File

/** 设置首页顶部的外观摘要条（电脑端 settings_panel.rs:7003-7026「当前外观 · 主题 · 字号 · 动效」）。 */
@Composable
private fun AppearanceSummary(onOpen: () -> Unit) {
    val ctx = LocalContext.current
    val prefs by ThemePrefs.get(ctx).state.collectAsStateWithLifecycle()
    val p = Soul.palette
    SoulCard(
        Modifier.fillMaxWidth().padding(horizontal = SoulSpacing.gutter, vertical = 5.dp).testTag("open_appearance"),
        accentBar = p.accentPrimary,
        onClick = onOpen,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("当前外观 · ${p.id.displayName}", style = Soul.type.subtitle)
                Text(
                    "字号 ${(prefs.fontScale * 100).roundToInt()}% · ${Soul.motion.label}" + (if (prefs.themeId == null) " · 跟随系统明暗" else ""),
                    style = Soul.type.caption,
                )
            }
            Icon(SoulIcons.ChevronRight, contentDescription = "打开外观", tint = p.textMuted)
        }
    }
}

class SettingsVm(app: Application) : EngineVm(app) {
    // —— 换气设置（UI-CONTRACT §1.12）——
    private val _huanqi = MutableStateFlow<dev.agentsoul.mobile.core.HuanqiSettings?>(null)
    val huanqi: StateFlow<dev.agentsoul.mobile.core.HuanqiSettings?> = _huanqi.asStateFlow()
    private val _huanqiError = MutableStateFlow<Pair<String, String>?>(null)
    /** 保存被拒时 Rust 点名的字段和原因。 */
    val huanqiError: StateFlow<Pair<String, String>?> = _huanqiError.asStateFlow()

    fun loadHuanqi() = io { e -> _huanqi.value = e.huanqiSettings() }

    /** 整包写入，下一步生效；越界整包拒绝。[toast] 是保存成功后的提示（主动想起的开关用自己的说法）。 */
    fun saveHuanqi(s: dev.agentsoul.mobile.core.HuanqiSettings, toast: String = "换气设置已保存，下一步生效") = io { e ->
        _huanqiError.value = null
        try {
            _huanqi.value = e.setHuanqiSettings(s)
            dev.agentsoul.mobile.ui.components.Toasts.show(toast)
        } catch (x: dev.agentsoul.mobile.core.SoulException.Invalid) {
            _huanqiError.value = x.field to x.detail
            throw x
        }
    }
    private val _auto = MutableStateFlow<AutonomySettings?>(null)
    val auto: StateFlow<AutonomySettings?> = _auto.asStateFlow()
    private val _cont = MutableStateFlow<ContinuityStatus?>(null)
    val cont: StateFlow<ContinuityStatus?> = _cont.asStateFlow()
    private val _policy = MutableStateFlow<HeartbeatPolicy?>(null)
    val policy: StateFlow<HeartbeatPolicy?> = _policy.asStateFlow()
    private val _caps = MutableStateFlow<CapabilityReport?>(null)
    val caps: StateFlow<CapabilityReport?> = _caps.asStateFlow()
    private val _export = MutableStateFlow<ExportReport?>(null)
    val export: StateFlow<ExportReport?> = _export.asStateFlow()
    private val _notice = MutableStateFlow<String?>(null)
    val notice: StateFlow<String?> = _notice.asStateFlow()
    private val _ledgerName = MutableStateFlow(DEFAULT_LEDGER_NAME)
    val ledgerName: StateFlow<String> = _ledgerName.asStateFlow()

    fun refresh() = io { e ->
        _auto.value = e.autonomySettings()
        _cont.value = e.continuityStatus()
        _policy.value = e.heartbeatPolicy()
        _caps.value = e.capabilities()
        _ledgerName.value = e.ledgerName()
    }

    /** 改账本的展示名（空着就回到「记忆账本」）。只改叫法，底层文件和门牌不变。 */
    fun renameLedger(name: String, done: () -> Unit) = io { e ->
        val now = e.setLedgerName(name)
        _ledgerName.value = now
        _notice.value = "账本现在叫「$now」"
        dev.agentsoul.mobile.ui.components.Toasts.show("账本现在叫「$now」")
        done()
    }

    fun saveAutonomy(s: AutonomySettings) = io { e ->
        e.setAutonomy(s)
        WorkScheduler.schedule(getApplication(), e)
        _notice.value = if (s.enabled) "自主已打开：后台每 30 分钟看一次，人离开 20 分钟以上才动" else "自主已关闭"
        dev.agentsoul.mobile.ui.components.Toasts.show(if (s.enabled) "自主已打开" else "自主已关闭")
        refresh()
    }

    fun armRecent() = io { e ->
        _cont.value = e.continuityArm(ContinuityArm(ContinuityMode.RecentTail, 4u, 2400u, 30u, null))
    }

    fun disarm() = io { e ->
        e.continuityDisarm()
        _cont.value = e.continuityStatus()
    }

    /** 上一次导出成功的摘要（文件数、清单的 sha256），导出完留在页面上给人核对、复制。 */
    data class ExportDone(val files: UInt, val manifestSha256: String, val label: String?)

    private val _exported = MutableStateFlow<ExportDone?>(null)
    val exported: StateFlow<ExportDone?> = _exported.asStateFlow()

    /** 这次导出填的备注，导出成功后跟 sha256 一起显示。 */
    private var exportLabel: String? = null

    /**
     * 先导出到缓存目录；扫到密钥就整个拦下（[ExportReport.blocked] 非空）。
     * [label] 是可选的备注（FFI 17 `exportBundle(label)`），空着就不带。
     */
    fun export(label: String = "") {
        val l = label.trim().ifEmpty { null }
        exportLabel = l
        io { e ->
            exportLaunched = false
            _exported.value = null
            _export.value = e.exportBundle(l)
        }
    }

    /** 系统保存对话框已经弹过了（转屏后不再弹第二次）。存在 ViewModel 里，转屏不丢。 */
    var exportLaunched = false
        private set

    fun markExportLaunched() {
        exportLaunched = true
    }

    /** 用户在保存对话框里取消了：删掉缓存里的导出包。 */
    fun cancelExport() = io { _ ->
        _export.value?.path?.takeIf { it.isNotEmpty() }?.let { File(it).delete() }
        _export.value = null
        exportLaunched = false
    }

    /** SAF 选好位置后复制过去，再删掉缓存里的那份。 */
    fun copyTo(uri: Uri) = io { _ ->
        val path = _export.value?.path?.takeIf { it.isNotEmpty() } ?: return@io
        val src = File(path)
        getApplication<Application>().contentResolver.openOutputStream(uri)?.use { out -> src.inputStream().use { it.copyTo(out) } }
        src.delete()
        _notice.value = "已导出 ${_export.value?.files} 个文件"
        dev.agentsoul.mobile.ui.components.Toasts.show("已导出 ${_export.value?.files} 个文件")
        _export.value?.let { r -> _exported.value = ExportDone(r.files, r.manifestSha256, exportLabel) }
        _export.value = null
    }
}


@Composable
private fun Section(title: String, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    SoulCard(modifier.fillMaxWidth().padding(horizontal = SoulSpacing.gutter, vertical = 5.dp), padding = if (title.isBlank()) 6.dp else dev.agentsoul.mobile.ui.theme.SoulSpacing.cardPadding) {
        if (title.isNotBlank()) CardTitle(title)
        content()
    }
}

/** 设置首页的一行入口（电脑端是子页签 pill，settings_panel.rs:3136-3270；手机上做成分组列表，点进二级页）。 */
@Composable
private fun EntryRow(title: String, subtitle: String, tag: String, onClick: () -> Unit) {
    val p = Soul.palette
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 56.dp)
            .clickable(onClick = onClick)
            .padding(horizontal = SoulSpacing.xs, vertical = SoulSpacing.m)
            .testTag(tag),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = Soul.type.body.copy(fontWeight = FontWeight.Medium))
            Text(subtitle, style = Soul.type.caption)
        }
        Icon(SoulIcons.ChevronRight, contentDescription = null, tint = p.textMuted)
    }
}

/** 「用量与花费」入口：右边挂花费胶囊（E33），点哪儿都进用量页。 */
@Composable
private fun UsageEntryRow(onClick: () -> Unit) {
    val p = Soul.palette
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 56.dp)
            .clickable(onClick = onClick)
            .padding(horizontal = SoulSpacing.xs, vertical = SoulSpacing.m)
            .testTag("open_usage"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s),
    ) {
        Column(Modifier.weight(1f)) {
            Text("用量与花费", style = Soul.type.body.copy(fontWeight = FontWeight.Medium))
            Text("每次请求的 token、耗时和花费；按天、模型、供应商看", style = Soul.type.caption)
        }
        // 限宽：字多时胶囊自己省略，不挤标题
        dev.agentsoul.mobile.ui.usage.SpendCapsule(modifier = Modifier.widthIn(max = 200.dp), onClick = onClick)
        Icon(SoulIcons.ChevronRight, contentDescription = null, tint = p.textMuted)
    }
}

@Composable
private fun GroupLabel(text: String) {
    Text(text, style = Soul.type.micro.copy(color = Soul.palette.accentPrimary, fontWeight = FontWeight.Bold), modifier = Modifier.padding(start = 20.dp, top = SoulSpacing.gutter, bottom = 2.dp))
}

/**
 * 设置首页：外观摘要条 + 分组入口（模型 / 灵魂 / 数据 / 关于）。账本名称就地改。
 * 电脑端还有「5 大平台宿主接入」「手机配对」两页，手机上不适用（见 android-port/parity/UI差距.md 第五节）。
 */
@Composable
fun SettingsScreen(
    onOpenProviders: () -> Unit,
    onOpenAppearance: () -> Unit = {},
    onOpenSoul: () -> Unit = {},
    onOpenNotify: () -> Unit = {},
    onOpenDesktop: () -> Unit = {},
    onOpenFeedback: () -> Unit = {},
    onOpenMemSync: () -> Unit = {},
    onOpenArk: () -> Unit = {},
    onOpenAbout: () -> Unit = {},
    onOpenDevTools: (() -> Unit)? = null,
    onLedgerRenamed: () -> Unit = {},
    onOpenUsage: () -> Unit = {},
    onOpenPricing: () -> Unit = {},
    onOpenRemote: () -> Unit = {},
    vm: SettingsVm = viewModel(),
) {
    val ledgerName by vm.ledgerName.collectAsStateWithLifecycle()
    val auto by vm.auto.collectAsStateWithLifecycle()
    val notice by vm.notice.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { vm.refresh() }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = SoulSpacing.l)) {
        PageHeader("设置", "模型、外观、灵魂机制与导出")
        AppearanceSummary(onOpenAppearance)
        ErrorLine(err) { vm.dismissError() }
        notice?.let { Text(it, style = Soul.type.caption, modifier = Modifier.padding(horizontal = SoulSpacing.l, vertical = SoulSpacing.s)) }

        GroupLabel("模型")
        Section("") {
            EntryRow("模型与供应商", "内置供应商、中转站和自建服务；Key 只存 Keystore 加密后的密文", "open_providers", onOpenProviders)
            EntryRow("模型价格", "每百万 token 的单价，花费按它估算；内置的可以覆盖", "open_pricing", onOpenPricing)
        }

        GroupLabel("灵魂")
        Section("") {
            EntryRow(
                "灵魂机制",
                "自主思考" + (auto?.let { if (it.enabled) "（已打开）" else "（关闭）" } ?: "") + "、换气、主动想起、心跳、既视感续接",
                "open_soul",
                onOpenSoul,
            )
            EntryRow("提示与语音", "需要你操作、任务完成时的提示音和语音播报", "open_notify", onOpenNotify)
        }
        Section("账本名称") {
            var name by rememberSaveable(ledgerName) { mutableStateOf(ledgerName) }
            OutlinedTextField(
                value = name,
                onValueChange = { name = it },
                label = { Text("账本叫什么") },
                placeholder = { Text(DEFAULT_LEDGER_NAME) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth().testTag("ledger_name_field"),
            )
            Button(onClick = { vm.renameLedger(name, onLedgerRenamed) }, enabled = name.trim() != ledgerName, modifier = Modifier.testTag("ledger_name_save")) { Text("保存名称") }
            Text(
                "只改界面上的叫法；空着就叫「$DEFAULT_LEDGER_NAME」。底层文件（ledger/02-墨）和门牌写法（墨:<行号>）不变，和电脑端照常互通。",
                style = Soul.type.caption,
            )
        }

        GroupLabel("连接")
        Section("") {
            EntryRow("连接电脑", "局域网配对电脑端，在手机上看电脑当前会话、给它发消息", "open_desktop", onOpenDesktop)
            EntryRow("远程灵魂", "连电脑上的 soul，手机只当界面（ACP）", "open_remote", onOpenRemote)
            EntryRow("记忆同步", "和电脑交换账本里的事实、得、失、搁置；两边各是一个灵魂", "open_memsync", onOpenMemSync)
        }

        GroupLabel("数据")
        Section("") {
            UsageEntryRow(onOpenUsage)
            EntryRow("灵魂方舟", "导出、校验、还原书房、账本、会话；扫到密钥整个拦下", "open_ark", onOpenArk)
        }

        GroupLabel("关于")
        Section("") {
            EntryRow("关于与诊断", "版本、能力清单", "open_about", onOpenAbout)
            EntryRow("反馈 / 提 Issue", "Bug、功能许愿、主题建议、使用疑问；本机脱敏后用浏览器提交", "open_feedback", onOpenFeedback)
            onOpenDevTools?.let { EntryRow("开发者工具（只在调试版里有）", "引擎身份、调试错误、压力写入、让密钥失效等", "open_devtools", it) }
        }
    }
}

/** 灵魂机制（电脑端「灵魂机制 · 换气与自治」四张卡，settings_panel.rs:4611-5186）。手机端现在有：自主、心跳、换气与上下文压缩、主动想起（FFI 17 recallEnabled）、既视感续接。 */
@Composable
fun SoulMechanismsScreen(vm: SettingsVm = viewModel()) {
    val auto by vm.auto.collectAsStateWithLifecycle()
    val cont by vm.cont.collectAsStateWithLifecycle()
    val policy by vm.policy.collectAsStateWithLifecycle()
    val notice by vm.notice.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    val huanqi by vm.huanqi.collectAsStateWithLifecycle()
    val huanqiError by vm.huanqiError.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) {
        vm.refresh()
        vm.loadHuanqi()
    }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(vertical = SoulSpacing.m).testTag("soul_page")) {
        ErrorLine(err) { vm.dismissError() }
        notice?.let { Text(it, style = Soul.type.caption, modifier = Modifier.padding(horizontal = SoulSpacing.l, vertical = SoulSpacing.s)) }
        auto?.let { a ->
            Section("自主思考（后台定时，默认关闭）") {
                var enabled by rememberSaveable(a.enabled) { mutableStateOf(a.enabled) }
                var idle by rememberSaveable(a.idleThresholdMinutes) { mutableStateOf(a.idleThresholdMinutes.toString()) }
                var maxRuns by rememberSaveable(a.maxRunsPerDay) { mutableStateOf(a.maxRunsPerDay.toString()) }
                var quiet by rememberSaveable(a.quietHours) { mutableStateOf(a.quietHours?.let { "${it.start}-${it.end}" } ?: "") }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("打开", modifier = Modifier.weight(1f))
                    Switch(checked = enabled, onCheckedChange = { enabled = it }, modifier = Modifier.testTag("autonomy_switch"))
                }
                OutlinedTextField(value = idle, onValueChange = { idle = it }, label = { Text("静默多少分钟算人不在（另加 5 分钟预热）") })
                OutlinedTextField(value = maxRuns, onValueChange = { maxRuns = it }, label = { Text("每天最多自己动几次") })
                OutlinedTextField(value = quiet, onValueChange = { quiet = it }, label = { Text("安静时段，如 22-7（留空不设）") })
                Button(onClick = {
                    val q = quiet.split("-").mapNotNull { it.trim().toIntOrNull() }.takeIf { it.size == 2 }?.let { QuietHours(it[0].toUByte(), it[1].toUByte()) }
                    vm.saveAutonomy(
                        AutonomySettings(enabled, idle.toUIntOrNull() ?: 15u, a.warmupMinutes, maxRuns.toUIntOrNull() ?: 8u, q, a.targetSession),
                    )
                }) { Text("保存") }
            }
        }
        policy?.let { p ->
            Section("心跳") {
                Text("定时心跳每 ${p.periodicMinutes} 分钟（弹性 ${p.flexMinutes} 分钟），回到前台时距上次超过 10 分钟会补做一次；没有「错过」这回事，不追补。", style = Soul.type.caption)
            }
        }
        huanqi?.let { h -> dev.agentsoul.mobile.ui.settings.HuanqiCard(h, huanqiError) { vm.saveHuanqi(it) } }
        huanqi?.let { h ->
            Section("主动想起") {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("聊着聊着想起旧事", style = Soul.type.body)
                        Text(
                            "你每说一句，先拿这句话查一遍记忆。同一个话题聊满 ${h.recallDwellTurns} 轮、又找到足够贴近的一条，" +
                                "就把它带进这一轮的上下文；对话页上会出现一条线索，点开能看原文。" +
                                "每轮最多想起一条，同一条 ${h.recallCooldownTurns} 轮内不再提。",
                            style = Soul.type.caption,
                        )
                    }
                    Switch(
                        checked = h.recallEnabled,
                        onCheckedChange = { on -> vm.saveHuanqi(h.copy(recallEnabled = on), if (on) "主动想起已打开，下一轮生效" else "主动想起已关闭") },
                        modifier = Modifier.testTag("recall_switch"),
                    )
                }
                Text("想起的那条会随这一轮一起发给模型服务。", style = Soul.type.micro)
            }
        }
        // 语音输入（H-12）：本机开关，默认关
        Section("语音输入") { dev.agentsoul.mobile.ui.voice.VoiceSettingContent() }
        Section("既视感续接") {
            val c = cont
            if (c != null && c.armed) {
                Text("已装填（${c.mode}）：${c.sourceSummary}，${c.chars} 字${c.remainingSec?.let { "，还有 ${it / 60u} 分钟过期" } ?: "，不过期"}", style = Soul.type.caption)
                c.preview?.let { Text(it, style = Soul.type.caption) }
                OutlinedButton(onClick = { vm.disarm() }) { Text("撤回") }
            } else {
                Text("下一个新会话开头，会带上最近一个会话末尾几轮的原文（只注入一次）。", style = Soul.type.caption)
                Button(onClick = { vm.armRecent() }, modifier = Modifier.testTag("continuity_arm")) { Text("装填最近会话的尾巴") }
            }
        }
    }
}

/** 灵魂方舟：导出（电脑端 settings_panel.rs:7082-7246），加上校验和还原（FFI 17，UI-CONTRACT §1.17 E）。 */
@Composable
fun ArkScreen(vm: SettingsVm = viewModel()) {
    val ledgerName by vm.ledgerName.collectAsStateWithLifecycle()
    val export by vm.export.collectAsStateWithLifecycle()
    val exported by vm.exported.collectAsStateWithLifecycle()
    val notice by vm.notice.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    val clipboard = androidx.compose.ui.platform.LocalClipboardManager.current
    val saf = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/x-tar")) { uri -> if (uri != null) vm.copyTo(uri) else vm.cancelExport() }
    LaunchedEffect(Unit) { vm.refresh() }
    LaunchedEffect(export) {
        val r = export
        if (r != null && r.blocked.isEmpty() && r.path.isNotEmpty() && !vm.exportLaunched) {
            vm.markExportLaunched()
            saf.launch(File(r.path).name)
        }
    }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(vertical = SoulSpacing.m).testTag("ark_page")) {
        ErrorLine(err) { vm.dismissError() }
        notice?.let { Text(it, style = Soul.type.caption, modifier = Modifier.padding(horizontal = SoulSpacing.l, vertical = SoulSpacing.s)) }
        Section("导出（经系统文件选择器保存）") {
            Text("只打包书房、账本、会话、hub、事件层；config/（密钥）永不出包。扫到任何密钥会整个拦下。", style = Soul.type.caption)
            var label by rememberSaveable { mutableStateOf("") }
            OutlinedTextField(
                value = label,
                onValueChange = { label = it },
                label = { Text("备注（可不填）") },
                placeholder = { Text("比如：换机前") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth().testTag("export_label"),
            )
            Button(onClick = { vm.export(label) }, modifier = Modifier.testTag("export_button")) { Text("导出") }
            exported?.let { d ->
                Text(
                    "已导出 ${d.files} 个文件" + (d.label?.let { "，备注「$it」" } ?: "") + "。",
                    style = Soul.type.caption.copy(color = Soul.palette.ok),
                )
                if (d.manifestSha256.isNotBlank()) {
                    Text("清单 manifest.json 的 sha256（还原时用它核对包有没有被改过）：", style = Soul.type.caption)
                    androidx.compose.foundation.text.selection.SelectionContainer {
                        Text(d.manifestSha256, style = Soul.type.mono, modifier = Modifier.testTag("export_manifest_sha"))
                    }
                    androidx.compose.material3.TextButton(
                        onClick = {
                            clipboard.setText(androidx.compose.ui.text.AnnotatedString(d.manifestSha256))
                            dev.agentsoul.mobile.ui.components.Toasts.show("已复制 sha256")
                        },
                        modifier = Modifier.testTag("export_sha_copy"),
                    ) { Text("复制") }
                }
            }
            export?.let { r ->
                if (r.blocked.isNotEmpty()) {
                    Text(
                        "导出被拦下：在 ${r.blocked.size} 处发现疑似密钥，一个字节都没写。\n" +
                            r.blocked.take(8).joinToString("\n") { "· ${displayRef(it.location, ledgerName)}（${it.kind}）" },
                        style = Soul.type.caption.copy(color = Soul.palette.err),
                        modifier = Modifier.testTag("export_blocked"),
                    )
                }
            }
        }
        // 校验和还原（C22）：选文件 → 复制进缓存 → arkVerify → 演练 → 确认 → arkRestore
        dev.agentsoul.mobile.ui.ark.ArkRestoreSection(
            ledgerName = ledgerName,
            modifier = Modifier.padding(horizontal = SoulSpacing.gutter, vertical = 5.dp),
        )
    }
}

/** 关于与诊断：版本和能力清单。 */
@Composable
fun AboutScreen(vm: SettingsVm = viewModel()) {
    val caps by vm.caps.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { vm.refresh() }
    val p = Soul.palette
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(vertical = SoulSpacing.m).testTag("about_page")) {
        Section("版本") {
            Text("AgentSoul 手机端 ${dev.agentsoul.mobile.BuildConfig.VERSION_NAME}" + if (dev.agentsoul.mobile.BuildConfig.DEBUG) "（调试版）" else "", style = Soul.type.body)
        }
        caps?.let { c ->
            Section("能力清单") {
                c.items.forEach { cap ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        dev.agentsoul.mobile.ui.components.Dot(if (cap.available) p.ok else p.textMuted)
                        Text(" " + cap.name + (cap.why?.let { "：$it" } ?: ""), style = Soul.type.caption)
                    }
                }
            }
        }
    }
}