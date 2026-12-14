package dev.agentsoul.mobile.ui.providers

import dev.agentsoul.mobile.ui.theme.SoulSpacing

import android.app.Application
import androidx.compose.foundation.clickable
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.heightIn
import androidx.compose.ui.draw.clip
import dev.agentsoul.mobile.ui.theme.widgetShape
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.core.KeyState
import dev.agentsoul.mobile.core.LlmReadiness
import dev.agentsoul.mobile.core.ModelSelection
import dev.agentsoul.mobile.core.ModelOverride
import dev.agentsoul.mobile.core.ModelProfileView
import dev.agentsoul.mobile.core.ProbeInput
import dev.agentsoul.mobile.core.ProviderInput
import dev.agentsoul.mobile.core.ProviderView
import dev.agentsoul.mobile.core.SoulEngine
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.ui.EngineVm
import dev.agentsoul.mobile.ui.ErrorLine
import dev.agentsoul.mobile.ui.components.SoulChip
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withContext

/** 供应商页的状态（绝不含密钥原文）。 */
data class ProvidersUi(
    val providers: List<ProviderView> = emptyList(),
    val readiness: LlmReadiness? = null,
    /** 下面「当前选中」那张卡片看的是哪个供应商（不等于正在使用的那个）。 */
    val selected: String? = null,
    val probed: List<String> = emptyList(),
    val probedFor: String? = null,
    val notice: String? = null,
    val working: Boolean = false,
)

/** 自定义供应商表单。不含 key：key 只在输入框里待到保存为止。 */
data class CustomDraft(
    val editing: Boolean = false,
    val id: String = "",
    val name: String = "",
    /** openai / anthropic / gemini，默认 openai 兼容。 */
    val protocol: String = "openai",
    val baseUrl: String = "",
    val model: String = "",
    /** 用户自己改过标识就不再自动生成。 */
    val idTouched: Boolean = false,
) {
    companion object {
        fun of(p: ProviderView) = CustomDraft(
            editing = true,
            id = p.id,
            name = p.name,
            protocol = p.protocol.trim().lowercase().ifEmpty { "openai" },
            baseUrl = p.baseUrl,
            model = p.defaultModel,
            idTouched = true,
        )
    }
}

/** 自定义供应商能选的协议（soul-llm 三种都实现了）：引擎认的写法 → 表单上的名字。 */
private val CUSTOM_PROTOCOLS = listOf("openai" to "OpenAI 兼容", "anthropic" to "Anthropic Messages", "gemini" to "Gemini")

/** 协议的显示名；不认识的原样显示。 */
internal fun protocolLabel(protocol: String): String = when (protocol.trim().lowercase()) {
    "", "openai" -> "OpenAI 兼容"
    "anthropic" -> "Anthropic"
    "gemini" -> "Gemini"
    else -> protocol
}

/** 思考挡位的中文（引擎认的仍是 off / low / medium / high / max）。 */
internal fun effortLabel(effort: String): String = when (effort) {
    "off" -> "关"
    "low" -> "低"
    "medium" -> "中"
    "high" -> "高"
    "max" -> "最高"
    else -> effort
}

/**
 * 选模型时带的思考强度（A31）：模型不支持思考（或能力查不到）就不发，传 null；
 * 支持时沿用当前已选的挡位（这个模型也有这一挡才行），否则用它的默认挡。
 */
internal fun pickEffort(profile: ModelProfileView?, current: String?): String? = when {
    profile == null || !profile.supportsReasoning -> null
    current != null && (current == "off" || current in profile.reasoningEfforts) -> current
    else -> profile.defaultReasoningEffort
}

/** 内置预设的别名（与 soul-llm 预设表一致）：自定义供应商不能占用。撞了引擎也会拦，这里只是提前避开。 */
private val PRESET_ALIASES = setOf("deepseek", "google", "google-gemini", "claude", "qwen", "kimi", "lm-studio")

private val ID_RULE = Regex("^[a-z0-9][a-z0-9_-]{0,47}$")

/** 从名称（其次是 Base URL 的主机名）生成标识：英文小写、数字、连字符，重名就加序号。 */
internal fun deriveProviderId(name: String, baseUrl: String, taken: Set<String>): String {
    val fromName = name.lowercase().replace(Regex("[^a-z0-9]+"), "-").trim('-')
    val host = Regex("^https?://([^/:?#]+)").find(baseUrl.trim().lowercase())?.groupValues?.get(1).orEmpty()
    val fromHost = host.removePrefix("www.").replace(Regex("[^a-z0-9]+"), "-").trim('-')
    val base = fromName.ifEmpty { fromHost }.ifEmpty { "custom" }.take(40).trim('-').ifEmpty { "custom" }
    val used = taken + PRESET_ALIASES
    var id = base
    var i = 2
    while (id in used) {
        id = "$base-$i"
        i++
    }
    return id
}

class ProvidersVm(app: Application) : EngineVm(app) {
    private val _ui = MutableStateFlow(ProvidersUi())
    val ui: StateFlow<ProvidersUi> = _ui.asStateFlow()

    // —— 逐模型能力（UI-CONTRACT §1.10）——
    // 放在 init 前面：init 里的 refresh() 在 IO 线程上就会用到它们
    private val _profiles = MutableStateFlow<Map<String, ModelProfileView>>(emptyMap())
    val profiles: StateFlow<Map<String, ModelProfileView>> = _profiles.asStateFlow()
    private val _fieldError = MutableStateFlow<Pair<String, String>?>(null)
    /** 覆写被 Rust 拒绝时点名的字段（camelCase）和原因。 */
    val fieldError: StateFlow<Pair<String, String>?> = _fieldError.asStateFlow()

    init {
        refresh()
    }

    fun refresh() = io { e -> load(e, null) }

    private fun load(e: SoulEngine, select: String?) {
        val list = e.providers()
        val r = e.status().llm
        _ui.update { u ->
            val want = select ?: u.selected ?: r.provider
            u.copy(providers = list, readiness = r, selected = if (list.any { it.id == want }) want else r.provider)
        }
        // 正在用的模型的能力：思考挡位那一排要用；取不到就不显示那一排，不报错
        if (r.model.isNotBlank()) runCatching { e.modelProfile(r.provider, r.model) }.getOrNull()?.let(::put)
    }

    /** 做一件事：先显示进度，成功显示结果；失败时清掉进度，错误由 [error] 显示。 */
    private fun act(progress: String?, block: suspend (SoulEngine) -> String?) = io { e ->
        _ui.update { it.copy(notice = progress, working = true) }
        try {
            val msg = block(e)
            _ui.update { it.copy(notice = msg) }
        } catch (x: SoulException) {
            _ui.update { it.copy(notice = null) }
            throw x
        } finally {
            _ui.update { it.copy(working = false) }
        }
    }

    fun choose(id: String) {
        dismissError()
        _ui.update { it.copy(selected = id, probed = emptyList(), probedFor = null, notice = null) }
    }

    fun saveKey(id: String, key: String) = act(null) { e ->
        e.setApiKey(id, key)
        load(e, id)
        "key 已加密保存（只存 Keystore 加密后的密文）"
    }

    fun clearKey(id: String) = act(null) { e ->
        e.clearApiKey(id)
        load(e, id)
        "已清除 key"
    }

    fun test(id: String) = act("正在测试连接……") { e ->
        val c = e.testProvider(id)
        "连接正常：${c.model} 回复「${c.replyPreview.trim()}」，用时 ${c.latencyMs} 毫秒"
    }

    fun probe(id: String) = act("正在探测模型……") { e ->
        val p = e.providers().firstOrNull { it.id == id } ?: return@act "找不到这个供应商"
        val r = e.probeModels(ProbeInput(protocol = p.protocol, baseUrl = p.baseUrl, apiKey = null, provider = id))
        if (r.ok) {
            _ui.update { it.copy(probed = r.models, probedFor = id) }
            "探测到 ${r.models.size} 个模型，点一个就会选用"
        } else {
            "探测没成功：${r.error ?: "原因不明"}" + (r.hint?.let { "（$it）" } ?: "")
        }
    }

    /** 点一个模型就选用，思考强度按 [pickEffort] 带上（先查这个模型的能力，同步调用，在 IO 线程上）。 */
    fun select(id: String, model: String) = act(null) { e ->
        val prof = runCatching { e.modelProfile(id, model) }.getOrNull()
        prof?.let(::put)
        val effort = pickEffort(prof, e.status().llm.reasoningEffort)
        val r = e.selectModel(ModelSelection(provider = id, model = model, reasoningEffort = effort))
        load(e, id)
        val name = _ui.value.providers.firstOrNull { it.id == id }?.name ?: id
        val think = r.reasoningEffort?.let { " · 思考 ${effortLabel(it)}" } ?: ""
        if (r.ready) "已选用：$name / ${r.model}$think" else "已选用，但还不能用：${r.reason}"
    }

    /** 给正在用的模型换思考挡位（A31 前一半；会话级覆写等 FFI 17）。 */
    fun setEffort(id: String, model: String, effort: String) = act(null) { e ->
        val r = e.selectModel(ModelSelection(provider = id, model = model, reasoningEffort = effort))
        load(e, id)
        "思考强度：${effortLabel(r.reasoningEffort ?: effort)}，下一步起生效"
    }

    /** 保存自定义供应商（协议可选 OpenAI 兼容 / Anthropic Messages / Gemini）；成功后关掉表单，并把它选进下面的卡片。 */
    fun saveCustom(d: CustomDraft, key: String, onSaved: () -> Unit) = act(null) { e ->
        val v = e.saveProvider(
            ProviderInput(
                id = d.id.trim(),
                name = d.name.trim(),
                protocol = d.protocol,
                baseUrl = d.baseUrl.trim(),
                model = d.model.trim().ifEmpty { null },
                models = null,
                apiKey = key.ifBlank { null },
            ),
        )
        load(e, v.id)
        _ui.update { it.copy(probed = emptyList(), probedFor = null) }
        withContext(Dispatchers.Main) { onSaved() }
        "已保存「${v.name}」。下一步：测试连接，或者探测模型后点一个选用"
    }

    private fun put(v: ModelProfileView) = _profiles.update { it + ("${v.provider}/${v.model}" to v) }

    fun loadProfile(id: String, model: String) = io { e -> put(e.modelProfile(id, model)) }

    fun saveOverride(o: ModelOverride) = act(null) { e ->
        _fieldError.value = null
        val v = try {
            e.setModelOverride(o)
        } catch (x: SoulException.Invalid) {
            _fieldError.value = x.field to x.detail
            throw x
        }
        put(v)
        // 覆写里的默认挡位优先于选模型时的挡位：生效的挡位可能变了，重读一次
        _ui.update { it.copy(readiness = e.status().llm) }
        "已保存「${v.name}」的模型配置，下一步起生效"
    }

    fun clearOverride(id: String, model: String) = act(null) { e ->
        _fieldError.value = null
        put(e.clearModelOverride(id, model))
        _ui.update { it.copy(readiness = e.status().llm) }
        "已恢复默认"
    }

    fun removeCustom(id: String) = act(null) { e ->
        e.removeProvider(id)
        _ui.update { if (it.selected == id) it.copy(selected = null) else it }
        load(e, null)
        "已删除（它保存的 key 一起删了）"
    }
}

private fun keyLabel(p: ProviderView): String = when (p.keyState) {
    KeyState.MISSING -> "还没有 key"
    KeyState.STORED -> "key 已加密保存"
    KeyState.NEEDS_REENTRY -> "key 需要重新输入"
    KeyState.NOT_NEEDED -> "免 key"
}

@Composable
private fun SectionCard(title: String, content: @Composable () -> Unit) {
    dev.agentsoul.mobile.ui.components.SoulCard(Modifier.fillMaxWidth(), padding = 0.dp) {
        Column(Modifier.padding(SoulSpacing.gutter), verticalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
            Text(title, style = MaterialTheme.typography.titleSmall)
            content()
        }
    }
}

/** 供应商与密钥：内置供应商用下拉选，自定义供应商（中转站 / 自建服务）用表单加；选中的那个可以存 key、测试连接、探测模型、选用。 */
@Composable
fun ProvidersScreen(vm: ProvidersVm = viewModel()) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    var draft by remember { mutableStateOf<CustomDraft?>(null) }
    var confirmDelete by remember { mutableStateOf<ProviderView?>(null) }
    val builtins = ui.providers.filter { it.preset }
    val customs = ui.providers.filter { !it.preset }
    val current = ui.providers.firstOrNull { it.id == ui.selected }

    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = SoulSpacing.gutter, vertical = SoulSpacing.m),
        verticalArrangement = Arrangement.spacedBy(SoulSpacing.itemX),
    ) {
        Text("供应商与密钥", style = MaterialTheme.typography.titleLarge)
        ReadinessLine(ui)
        if (draft == null) ErrorLine(err) { vm.dismissError() }
        ui.notice?.let { Text(it, style = MaterialTheme.typography.bodySmall, modifier = Modifier.testTag("providers_notice")) }

        // 供应商快速选型网格（电脑端 settings_panel.rs:3326-3375）：预设在前、自定义在后，手机上 2 列（宽屏 3 列）
        SectionCard("模型供应商快速选型") {
            Text(
                "点一张卡片看详情、存 key、探测模型。OpenAI 兼容、Anthropic、Gemini 三种协议手机上都能用；" +
                    "中转站、自建服务请加「自定义供应商」，并选对它用的协议。",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            ProviderGrid(
                list = builtins + customs,
                selected = ui.selected,
                onPick = vm::choose,
                onEdit = { p ->
                    vm.dismissError()
                    draft = CustomDraft.of(p)
                },
                onDelete = { confirmDelete = it },
            )
            if (customs.isEmpty()) {
                Text("还没有自定义供应商。中转站或自建服务的 Base URL 一般形如 https://relay.example.com/v1。", style = MaterialTheme.typography.bodySmall)
            }
            OutlinedButton(
                onClick = {
                    vm.dismissError()
                    draft = CustomDraft()
                },
                modifier = Modifier.testTag("custom_add"),
            ) { Text("＋ 添加自定义供应商") }
        }

        current?.let { p -> ProviderDetail(p, ui, vm) }
    }

    draft?.let { d ->
        CustomDialog(
            initial = d,
            taken = ui.providers.map { it.id }.toSet(),
            err = err,
            working = ui.working,
            onDismissError = { vm.dismissError() },
            onDismiss = {
                draft = null
                vm.dismissError()
            },
            onSave = { nd, key -> vm.saveCustom(nd, key) { draft = null } },
        )
    }
    confirmDelete?.let { p ->
        AlertDialog(
            onDismissRequest = { confirmDelete = null },
            title = { Text("删除「${p.name}」？") },
            text = { Text("它保存的 key 也会一起删掉。正在使用它的话，会回到默认供应商。") },
            confirmButton = {
                TextButton(onClick = {
                    vm.removeCustom(p.id)
                    confirmDelete = null
                }, modifier = Modifier.testTag("custom_delete_confirm")) { Text("删除", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { confirmDelete = null }) { Text("取消") } },
        )
    }
}

@Composable
private fun ReadinessLine(ui: ProvidersUi) {
    val r = ui.readiness ?: return
    val name = ui.providers.firstOrNull { it.id == r.provider }?.name ?: r.provider
    val think = r.reasoningEffort?.let { " · 思考 ${effortLabel(it)}" } ?: ""
    Text(
        if (r.ready) "正在使用：$name / ${r.model}$think · 可以对话" else "正在使用：$name / ${r.model}$think · 还不能用：${r.reason ?: "没配好"}",
        style = MaterialTheme.typography.bodyMedium,
        color = if (r.ready) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error,
        modifier = Modifier.testTag("providers_readiness"),
    )
}

/** 供应商卡片网格：每张卡显示名称、标识、key 状态或「协议还没做」，正在用的带标记；自定义的卡片右下有编辑、删除。 */
@Composable
private fun ProviderGrid(
    list: List<ProviderView>,
    selected: String?,
    onPick: (String) -> Unit,
    onEdit: (ProviderView) -> Unit,
    onDelete: (ProviderView) -> Unit,
) {
    androidx.compose.foundation.layout.BoxWithConstraints(Modifier.fillMaxWidth().testTag("providers_grid")) {
        val cols = if (maxWidth >= 560.dp) 3 else 2
        Column(verticalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
            list.chunked(cols).forEach { row ->
                Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
                    row.forEach { p ->
                        ProviderCard(p, selected = p.id == selected, onPick = onPick, onEdit = onEdit, onDelete = onDelete, modifier = Modifier.weight(1f))
                    }
                    repeat(cols - row.size) { Box(Modifier.weight(1f)) }
                }
            }
        }
    }
}

@Composable
private fun ProviderCard(
    p: ProviderView,
    selected: Boolean,
    onPick: (String) -> Unit,
    onEdit: (ProviderView) -> Unit,
    onDelete: (ProviderView) -> Unit,
    modifier: Modifier = Modifier,
) {
    val pal = dev.agentsoul.mobile.ui.theme.Soul.palette
    val t = dev.agentsoul.mobile.ui.theme.Soul.type
    val shape = pal.widgetShape()
    val enabled = p.protocolSupported
    val accent = if (p.active) pal.ok else pal.accentPrimary
    Column(
        modifier
            .heightIn(min = 76.dp)
            .clip(shape)
            .background(if (selected) dev.agentsoul.mobile.ui.theme.mix(pal.surface2, accent, 0.16f) else pal.surface2)
            .border(if (selected) 1.5.dp else pal.borderWidth.dp, if (selected) accent else pal.hairline, shape)
            .clickable(enabled = enabled) { onPick(p.id) }
            .padding(SoulSpacing.itemX)
            .testTag(if (p.preset) "builtin_item_${p.id}" else "custom_item_${p.id}"),
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Text(p.name, style = t.body.copy(fontWeight = androidx.compose.ui.text.font.FontWeight.Bold, color = if (enabled) pal.textPrimary else pal.textMuted), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(p.id, style = t.micro.copy(fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace), maxLines = 1, overflow = TextOverflow.Ellipsis)
        val state = when {
            !p.protocolSupported -> "协议还没做"
            p.active -> "使用中 · " + keyLabel(p)
            else -> keyLabel(p)
        }
        Text(
            state,
            style = t.micro.copy(
                color = when {
                    !enabled -> pal.textMuted
                    p.active -> pal.ok
                    p.keyState == KeyState.NEEDS_REENTRY -> pal.err
                    else -> pal.textSecondary
                },
            ),
        )
        if (p.custom) {
            Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.xs)) {
                TextButton(onClick = { onEdit(p) }) { Text("编辑", style = t.caption) }
                TextButton(onClick = { onDelete(p) }, modifier = Modifier.testTag("custom_delete_${p.id}")) { Text("删除", style = t.caption.copy(color = pal.err)) }
            }
        }
    }
}
@Composable
private fun ProviderDetail(p: ProviderView, ui: ProvidersUi, vm: ProvidersVm) {
    // 明文 key 只在这个输入框里待到点「保存 key」为止，提交后立刻清空；用 remember，不进可保存的界面状态
    val key = remember(p.id) { TextFieldState() }
    var filter by rememberSaveable(p.id) { mutableStateOf("") }
    SectionCard("当前选中：${p.name}") {
        Text("地址：${p.baseUrl}", style = MaterialTheme.typography.bodySmall, modifier = Modifier.testTag("provider_base_url"))
        Text(
            "协议：" + (if (p.protocolSupported) protocolLabel(p.protocol) else "${p.protocol}（手机端还没实现）") + " · " + keyLabel(p),
            style = MaterialTheme.typography.bodySmall,
            color = if (p.keyState == KeyState.NEEDS_REENTRY) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
        )
        // 本机免 key 的预设（Ollama 之类）不用填；自定义的总能填（中转站要 key，本机自建可以不填）
        if (p.keyState != KeyState.NOT_NEEDED || p.custom) {
            OutlinedSecureTextField(
                state = key,
                label = { Text(if (p.keyState == KeyState.STORED) "API Key（已保存；重新填会覆盖）" else "API Key（只存加密后的密文）") },
                modifier = Modifier.fillMaxWidth().testTag("provider_key"),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
                Button(
                    onClick = {
                        vm.saveKey(p.id, key.text.toString())
                        key.clearText()
                    },
                    enabled = !ui.working,
                    modifier = Modifier.testTag("provider_save_key"),
                ) { Text("保存 key") }
                if (p.keyState == KeyState.STORED || p.keyState == KeyState.NEEDS_REENTRY) {
                    OutlinedButton(onClick = { vm.clearKey(p.id) }, enabled = !ui.working) { Text("清除 key") }
                }
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
            Button(onClick = { vm.test(p.id) }, enabled = p.protocolSupported && !ui.working, modifier = Modifier.testTag("provider_test")) { Text("测试连接") }
            OutlinedButton(onClick = { vm.probe(p.id) }, enabled = p.protocolSupported && !ui.working, modifier = Modifier.testTag("provider_probe")) { Text("探测模型") }
        }
        // 模型：探测到的在前，其次是预设或表单里填的
        val probed = if (ui.probedFor == p.id) ui.probed else emptyList()
        val models = (probed + p.models + listOf(p.defaultModel)).filter { it.isNotBlank() }.distinct()
        if (models.size > 8) {
            OutlinedTextField(
                value = filter,
                onValueChange = { filter = it },
                label = { Text("筛选模型") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
        }
        val shown = models.filter { filter.isBlank() || it.contains(filter.trim(), ignoreCase = true) }.take(40)
        if (shown.isNotEmpty()) Text("点一个模型就选用：", style = MaterialTheme.typography.labelMedium)
        val profiles by vm.profiles.collectAsStateWithLifecycle()
        val fieldError by vm.fieldError.collectAsStateWithLifecycle()
        var editing by rememberSaveable(p.id) { mutableStateOf<String?>(null) }
        shown.forEach { m ->
            val using = ui.readiness?.let { it.provider == p.id && it.model == m } == true
            Row(verticalAlignment = Alignment.CenterVertically) {
                Row(
                    Modifier.weight(1f).clickable(enabled = p.protocolSupported && !ui.working) { vm.select(p.id, m) }.padding(vertical = SoulSpacing.s).testTag("provider_model_$m"),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(if (using) "● " else "○ ", color = if (using) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant)
                    Text(m + if (using) "（正在使用）" else "", style = MaterialTheme.typography.bodyMedium)
                }
                // 逐模型能力（电脑端 settings_panel.rs:4186-4310 每行的「配置」）
                TextButton(
                    onClick = {
                        editing = if (editing == m) null else m
                        if (editing == m) vm.loadProfile(p.id, m)
                    },
                    modifier = Modifier.testTag("provider_model_cfg_$m"),
                ) { Text(if (editing == m) "收起" else "配置") }
            }
            // 思考强度（A31）：只给正在用、而且支持思考的模型显示；不支持思考的不显示，选用时也不发挡位
            if (using) {
                profiles["${p.id}/$m"]?.takeIf { it.supportsReasoning }?.let { prof ->
                    // using 为真时 readiness 一定不为空（编译器据此智能转换）
                    EffortRow(prof, current = ui.readiness.reasoningEffort, working = ui.working) { vm.setEffort(p.id, m, it) }
                }
            }
            if (editing == m) {
                profiles["${p.id}/$m"]?.let { prof ->
                    dev.agentsoul.mobile.ui.harness.ProfileBadges(prof)
                    dev.agentsoul.mobile.ui.harness.ModelHarnessEditor(
                        v = prof,
                        working = ui.working,
                        fieldError = fieldError,
                        onSave = { vm.saveOverride(it) },
                        onReset = { vm.clearOverride(p.id, m) },
                    )
                } ?: Text("读取中……", style = MaterialTheme.typography.bodySmall)
            }
        }
        if (models.size > shown.size) Text("还有 ${models.size - shown.size} 个，输入关键字筛选", style = MaterialTheme.typography.labelSmall)
    }
}

/**
 * 思考强度一排：「关」+ 这个模型支持的挡位。选中的是当前挡位，还没指定时按模型的默认挡。
 * 这个模型的「配置」里定了默认挡位时，请求按那一挡发（UI-CONTRACT §1.10），这里置灰并说明。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun EffortRow(prof: ModelProfileView, current: String?, working: Boolean, onPick: (String) -> Unit) {
    val pinned = !prof.userOverride?.defaultReasoningEffort.isNullOrBlank()
    val chosen = current ?: prof.defaultReasoningEffort
    Column(
        Modifier.fillMaxWidth().padding(start = SoulSpacing.l, bottom = SoulSpacing.s).testTag("provider_effort_row"),
        verticalArrangement = Arrangement.spacedBy(SoulSpacing.xs),
    ) {
        Text("思考强度", style = MaterialTheme.typography.labelMedium)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            (listOf("off") + prof.reasoningEfforts).distinct().forEach { e ->
                SoulChip(
                    effortLabel(e),
                    selected = chosen == e,
                    onClick = { if (current != e) onPick(e) },
                    enabled = !working && !pinned,
                    modifier = Modifier.testTag("provider_effort_$e"),
                )
            }
        }
        when {
            pinned -> Text("这个模型的「配置」里定了默认挡位，请求按那一挡发；要换挡请到「配置」里改。", style = MaterialTheme.typography.bodySmall)
            current == null -> Text("还没指定挡位：现在请求里不带思考参数，由服务商按它的默认来。点一挡就按那一挡发。", style = MaterialTheme.typography.bodySmall)
        }
    }
}

/** 表单里随协议变的说明、地址示例和模型示例。局域网 Ollama 免 key 只认 openai 协议（soul-llm is_keyless），所以只在 openai 下提。 */
private fun protocolHints(protocol: String): Triple<String, String, String> = when (protocol) {
    "anthropic" -> Triple(
        "Anthropic Messages 接口：Claude 官方，或者提供这种接口的中转站。",
        "https://api.anthropic.com",
        "如 claude-sonnet-4-5",
    )
    "gemini" -> Triple(
        "Gemini generateContent 接口：Gemini 官方，或者提供这种接口的中转站。",
        "https://generativelanguage.googleapis.com/v1beta",
        "如 gemini-2.5-flash",
    )
    else -> Triple(
        "任何 OpenAI 兼容的地址都行：中转站、公司网关、局域网里的 Ollama。",
        "https://relay.example.com/v1",
        "如 deepseek-v4.1-flash",
    )
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun CustomDialog(
    initial: CustomDraft,
    taken: Set<String>,
    err: String?,
    working: Boolean,
    onDismissError: () -> Unit,
    onDismiss: () -> Unit,
    onSave: (CustomDraft, String) -> Unit,
) {
    var d by remember { mutableStateOf(initial) }
    // key 只在这个输入框里待到保存成功、表单关掉为止
    val key = remember { TextFieldState() }
    val id = if (d.editing || d.idTouched) d.id else deriveProviderId(d.name, d.baseUrl, taken)
    val url = d.baseUrl.trim()
    val urlOk = url.startsWith("http://") || url.startsWith("https://")
    val idOk = ID_RULE.matches(id)
    val canSave = d.name.isNotBlank() && urlOk && d.model.isNotBlank() && idOk && !working
    val (intro, urlExample, modelExample) = protocolHints(d.protocol)
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(if (d.editing) "编辑自定义供应商" else "添加自定义供应商") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
                Text("协议", style = MaterialTheme.typography.labelMedium)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    CUSTOM_PROTOCOLS.forEach { (value, label) ->
                        SoulChip(
                            label,
                            selected = d.protocol == value,
                            onClick = { d = d.copy(protocol = value) },
                            modifier = Modifier.testTag("custom_protocol_$value"),
                        )
                    }
                }
                Text(intro, style = MaterialTheme.typography.bodySmall, modifier = Modifier.testTag("custom_protocol_hint"))
                OutlinedTextField(
                    value = d.name,
                    onValueChange = { d = d.copy(name = it) },
                    label = { Text("名称") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth().testTag("custom_name"),
                )
                OutlinedTextField(
                    value = d.baseUrl,
                    onValueChange = { d = d.copy(baseUrl = it) },
                    label = { Text("Base URL") },
                    placeholder = { Text(urlExample) },
                    singleLine = true,
                    isError = url.isNotEmpty() && !urlOk,
                    supportingText = { if (url.isNotEmpty() && !urlOk) Text("要以 http:// 或 https:// 开头") },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                    modifier = Modifier.fillMaxWidth().testTag("custom_base_url"),
                )
                OutlinedTextField(
                    value = d.model,
                    onValueChange = { d = d.copy(model = it) },
                    label = { Text("默认模型") },
                    placeholder = { Text(modelExample) },
                    supportingText = { Text("保存后也能探测模型再选") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth().testTag("custom_model"),
                )
                OutlinedSecureTextField(
                    state = key,
                    label = { Text(if (d.editing) "API Key（留空不改）" else "API Key（本机地址可以不填）") },
                    modifier = Modifier.fillMaxWidth().testTag("custom_key"),
                )
                OutlinedTextField(
                    value = id,
                    onValueChange = { d = d.copy(id = it.trim().lowercase(), idTouched = true) },
                    label = { Text("标识（英文小写，自动生成）") },
                    singleLine = true,
                    enabled = !d.editing,
                    isError = !idOk,
                    supportingText = { if (!idOk) Text("小写字母或数字开头，只含小写字母、数字、_、-，最多 48 位") },
                    modifier = Modifier.fillMaxWidth().testTag("custom_id"),
                )
                ErrorLine(err, onDismissError)
            }
        },
        confirmButton = {
            Button(onClick = {
                onSave(d.copy(id = id), key.text.toString())
                // key 明文只待到提交为止：保存失败也清掉（UI-CONTRACT §3.1 第 4 条），失败时请重新填
                key.clearText()
            }, enabled = canSave, modifier = Modifier.testTag("custom_save")) { Text("保存") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("取消") } },
    )
}
