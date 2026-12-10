package dev.agentsoul.mobile.ui.usage

import android.app.Application
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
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
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.core.ModelPrice
import dev.agentsoul.mobile.core.PriceSource
import dev.agentsoul.mobile.core.RequestQuery
import dev.agentsoul.mobile.core.SoulEngine
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.core.UsageGroup
import dev.agentsoul.mobile.core.UsageRange
import dev.agentsoul.mobile.core.UsageRow
import dev.agentsoul.mobile.ui.EngineVm
import dev.agentsoul.mobile.ui.ErrorLine
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.Hairline
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.components.SoulIcons
import dev.agentsoul.mobile.ui.components.Toasts
import dev.agentsoul.mobile.ui.components.leftBar
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import java.util.Locale
import java.util.concurrent.atomic.AtomicLong

/** 价目里能选的币种（契约 §1.17 D：`CNY` / `USD`）。 */
private val CURRENCIES = listOf("CNY" to "人民币", "USD" to "美元")

/** 一条自定义价目的编辑稿。单价先按字符串存，保存时才读成数，免得输到一半被改写。 */
data class PriceDraft(
    /** 只在界面里用的编号，删改时认行。 */
    val id: Long,
    val provider: String,
    val model: String,
    val currency: String,
    val input: String,
    val output: String,
    val cachedInput: String,
    val cacheWrite: String,
)

/** 用过、但还没有价目的模型。[provider] 认不出时为空，要用户自己填。 */
data class SeenModel(val provider: String, val model: String, val requests: Long)

/** 保存没通过：[draftId] 是哪一条（认不出为 null），[field] 是内核点名的字段。 */
data class PriceFieldError(val draftId: Long?, val index: Int?, val field: String, val detail: String)

/** 本地读数没通过时用的，带着要标红的那一格。 */
private class DraftUnreadable(val err: PriceFieldError) : Exception(err.detail)

/** 单价写回字符串：去掉多余的 0（2.0 → 2，0.50 → 0.5）。 */
private fun fmtPrice(v: Double): String = try {
    v.toBigDecimal().stripTrailingZeros().toPlainString()
} catch (e: NumberFormatException) {
    v.toString()
}

/** 字段名统一成小写、去掉下划线，内核用 camelCase 还是 snake_case 都认得。 */
private fun normField(f: String): String = f.substringAfterLast('.').lowercase(Locale.ROOT).filter { it.isLetterOrDigit() }

class PricingVm(app: Application) : EngineVm(app) {
    private val _presets = MutableStateFlow<List<ModelPrice>>(emptyList())
    /** 内置价目，只读。 */
    val presets: StateFlow<List<ModelPrice>> = _presets.asStateFlow()
    private val _drafts = MutableStateFlow<List<PriceDraft>>(emptyList())
    /** 用户自己填的，保存时整表交给 `setPricing`。 */
    val drafts: StateFlow<List<PriceDraft>> = _drafts.asStateFlow()
    private val _dirty = MutableStateFlow(false)
    val dirty: StateFlow<Boolean> = _dirty.asStateFlow()
    private val _loaded = MutableStateFlow(false)
    val loaded: StateFlow<Boolean> = _loaded.asStateFlow()
    private val _fieldError = MutableStateFlow<PriceFieldError?>(null)
    val fieldError: StateFlow<PriceFieldError?> = _fieldError.asStateFlow()
    private val _seen = MutableStateFlow<List<SeenModel>?>(null)
    /** null = 还没查。 */
    val seen: StateFlow<List<SeenModel>?> = _seen.asStateFlow()
    private val _providers = MutableStateFlow<List<String>>(emptyList())
    /** 本机配过的供应商 id，填价目时给个下拉。 */
    val providers: StateFlow<List<String>> = _providers.asStateFlow()

    private val nextId = AtomicLong(1)

    init {
        // 引擎重开（换了数据根）：价目表跟着数据根走，重读（没保存的改动作废，本来就写不进旧引擎了）
        onEngineRestart { if (_loaded.value) load() }
    }

    private fun ModelPrice.toDraft() = PriceDraft(
        id = nextId.getAndIncrement(),
        provider = provider,
        model = model,
        currency = currency,
        input = fmtPrice(inputPerM),
        output = fmtPrice(outputPerM),
        cachedInput = cachedInputPerM?.let { fmtPrice(it) } ?: "",
        cacheWrite = cacheWritePerM?.let { fmtPrice(it) } ?: "",
    )

    private fun reload(e: SoulEngine) {
        val all = e.pricing()
        _presets.value = all.filter { it.source == PriceSource.PRESET }
        _drafts.value = all.filter { it.source == PriceSource.USER }.map { it.toDraft() }
        _providers.value = e.providers().map { it.id }
        _dirty.value = false
        _fieldError.value = null
        _loaded.value = true
    }

    /** 读价目表。会丢掉没保存的改动，所以只在进页面还没读过、或用户要求时调。 */
    fun load() = io { e -> reload(e) }

    fun edit(id: Long, f: (PriceDraft) -> PriceDraft) {
        _drafts.update { list -> list.map { if (it.id == id) f(it) else it } }
        _dirty.value = true
        if (_fieldError.value?.draftId == id) _fieldError.value = null
    }

    fun add(provider: String = "", model: String = "", currency: String = "CNY") {
        _drafts.update { it + PriceDraft(nextId.getAndIncrement(), provider, model, currency, "", "", "", "") }
        _dirty.value = true
    }

    /** 内置的删不掉，只能复制一条到自定义里改（同一个供应商和模型，自定义的优先）。 */
    fun override(p: ModelPrice) {
        _drafts.update { it + p.toDraft() }
        _dirty.value = true
    }

    fun remove(id: Long) {
        _drafts.update { list -> list.filterNot { it.id == id } }
        _dirty.value = true
        if (_fieldError.value?.draftId == id) _fieldError.value = null
    }

    /**
     * 「从用过的模型添加」：按模型汇总全部用量，花费算不出来（cost 为 null）的就是没有价目的。
     * 行里不一定带供应商，所以再看最近 500 条请求明细，同名模型最近一次走的哪个供应商就先填哪个。
     */
    fun findSeen() = io { e ->
        val o = e.usageOverview(UsageRange(since = null, until = null, groupBy = UsageGroup.MODEL))
        val providerOf = HashMap<String, String>()
        e.requestEvents(RequestQuery(limit = 500u, sessionId = null, failedOnly = false, before = null))
            .forEach { ev -> if (ev.provider.isNotBlank()) providerOf.putIfAbsent(ev.model.lowercase(Locale.ROOT), ev.provider) }
        val ids = _providers.value.toSet()
        _seen.value = o.rows
            .filter { it.totals.cost == null && it.totals.requests.toLong() > 0 }
            .map { seenOf(it, ids, providerOf) }
    }

    private fun seenOf(r: UsageRow, providerIds: Set<String>, providerOf: Map<String, String>): SeenModel {
        var model = r.label.ifBlank { r.key }
        var provider = providerOf[model.lowercase(Locale.ROOT)]
        if (provider == null) {
            // key 可能写成「供应商/模型」或「供应商:模型」：前缀是本机认识的供应商才拆开
            for (sep in charArrayOf('/', ':')) {
                val i = r.key.indexOf(sep)
                if (i > 0 && r.key.substring(0, i) in providerIds) {
                    provider = r.key.substring(0, i)
                    if (model == r.key) model = r.key.substring(i + 1)
                    break
                }
            }
        }
        return SeenModel(provider ?: "", model, r.totals.requests.toLong())
    }

    private fun PriceDraft.toPrice(index: Int): ModelPrice {
        fun num(raw: String, field: String, required: Boolean): Double? {
            val s = raw.trim()
            if (s.isEmpty()) {
                if (required) throw DraftUnreadable(PriceFieldError(id, index, field, "要填一个数"))
                return null
            }
            return s.toDoubleOrNull() ?: throw DraftUnreadable(PriceFieldError(id, index, field, "「$s」不是数"))
        }
        return ModelPrice(
            provider = provider.trim(),
            model = model.trim(),
            currency = currency,
            inputPerM = num(input, "inputPerM", true)!!,
            outputPerM = num(output, "outputPerM", true)!!,
            cachedInputPerM = num(cachedInput, "cachedInputPerM", false),
            cacheWritePerM = num(cacheWrite, "cacheWritePerM", false),
            // setPricing 时内核忽略这一项
            source = PriceSource.USER,
        )
    }

    /** 整表替换用户自定义的价目。数读不出来的先在本地拦下；其余的对不对由内核判，没过就标出 `Invalid.field`。 */
    fun save() {
        val drafts = _drafts.value
        val prices = try {
            drafts.mapIndexed { i, d -> d.toPrice(i) }
        } catch (x: DraftUnreadable) {
            _fieldError.value = x.err
            return
        }
        _fieldError.value = null
        io { e ->
            try {
                e.setPricing(prices)
                reload(e)
                Toasts.show("价目已保存，花费按新价目重算")
            } catch (x: SoulException.Invalid) {
                val index = Regex("""\[(\d+)]""").find(x.field)?.groupValues?.get(1)?.toIntOrNull()
                _fieldError.value = PriceFieldError(index?.let { drafts.getOrNull(it)?.id }, index, x.field, x.detail)
            }
        }
    }
}

/**
 * 设置 → 模型价格（完整性审计 E40，UI-CONTRACT §1.17 D）。
 * 内置价目只读，可以「覆盖」成自己的；自己填的可以改、删、加，保存时整表替换。
 */
@Composable
fun PricingScreen(vm: PricingVm = viewModel()) {
    val presets by vm.presets.collectAsStateWithLifecycle()
    val drafts by vm.drafts.collectAsStateWithLifecycle()
    val dirty by vm.dirty.collectAsStateWithLifecycle()
    val loaded by vm.loaded.collectAsStateWithLifecycle()
    val fieldError by vm.fieldError.collectAsStateWithLifecycle()
    val seen by vm.seen.collectAsStateWithLifecycle()
    val providers by vm.providers.collectAsStateWithLifecycle()
    val busy by vm.busy.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    // 转屏时 ViewModel 还在：读过就不再读，免得冲掉没保存的改动
    LaunchedEffect(Unit) { if (!vm.loaded.value) vm.load() }
    val p = Soul.palette
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(SoulSpacing.gutter).testTag("pricing_page"),
        verticalArrangement = Arrangement.spacedBy(SoulSpacing.m),
    ) {
        SoulCard(Modifier.fillMaxWidth(), accentBar = p.accentSecondary) {
            CardTitle("单价按每百万 token 算")
            Text("价目只用来估算花费，不影响调用。没有价目的模型，花费显示「—」，别的统计照常。", style = Soul.type.caption)
            Text(
                "模型名末尾加 * 表示前缀匹配：比如 deepseek-* 管所有 deepseek- 开头的模型。同一个供应商和模型，你填的比内置的优先。",
                style = Soul.type.caption,
            )
            Text("内置价目删不掉，只能「覆盖」成你自己的再改。请照服务商官网填。", style = Soul.type.caption)
        }
        ErrorLine(err) { vm.dismissError() }
        fieldError?.let { fe ->
            val which = fe.index?.let { i -> drafts.getOrNull(i)?.let { d -> "第 ${i + 1} 条（${d.provider.ifBlank { "没填供应商" }} / ${d.model.ifBlank { "没填模型" }}）" } }
            Text(
                (which?.let { "$it 没通过：" } ?: "没能保存：") + fe.detail + "（字段 ${fe.field}）",
                style = Soul.type.caption.copy(color = p.err),
                modifier = Modifier.padding(horizontal = SoulSpacing.xs).testTag("pricing_invalid"),
            )
        }

        SoulCard(Modifier.fillMaxWidth().testTag("pricing_seen")) {
            CardTitle("从用过的模型添加")
            Text("列出用过、但还没有价目的模型。点「加一条」放进下面你自己填的价目里，再填单价、保存。", style = Soul.type.caption)
            OutlinedButton(onClick = { vm.findSeen() }, enabled = !busy && loaded, modifier = Modifier.testTag("pricing_find_seen")) {
                Text(if (seen == null) "查一下" else "再查一次")
            }
            seen?.let { list ->
                // 已经在编辑稿里的就不再列
                val pending = list.filter { s -> drafts.none { d -> d.model.equals(s.model, ignoreCase = true) && (s.provider.isBlank() || d.provider == s.provider) } }
                if (pending.isEmpty()) {
                    Text(if (list.isEmpty()) "用过的模型都有价目了。" else "都已经加到下面了，填好单价记得保存。", style = Soul.type.caption)
                }
                pending.forEach { s ->
                    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.testTag("pricing_seen_row")) {
                        Column(Modifier.weight(1f)) {
                            Text(s.model, style = Soul.type.body, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text((if (s.provider.isBlank()) "供应商没认出来，加了以后自己填" else s.provider) + " · 用过 ${s.requests} 次", style = Soul.type.micro)
                        }
                        TextButton(onClick = { vm.add(s.provider, s.model) }, modifier = Modifier.testTag("pricing_seen_add")) { Text("加一条") }
                    }
                }
                if (pending.size > 1) {
                    TextButton(onClick = { pending.forEach { vm.add(it.provider, it.model) } }, modifier = Modifier.testTag("pricing_seen_add_all")) {
                        Text("全部加上（${pending.size} 条）")
                    }
                }
            }
        }

        SoulCard(Modifier.fillMaxWidth().testTag("pricing_user")) {
            CardTitle("你自己填的（${drafts.size} 条）")
            if (drafts.isEmpty()) Text("还没有。可以从上面用过的模型加，也可以手动加一条，或者覆盖一条内置的。", style = Soul.type.caption)
            drafts.forEachIndexed { i, d ->
                if (i > 0) Hairline()
                DraftEditor(
                    d = d,
                    index = i,
                    err = fieldError?.takeIf { it.draftId == d.id },
                    providers = providers,
                    onChange = { f -> vm.edit(d.id, f) },
                    onRemove = { vm.remove(d.id) },
                )
            }
            Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m), verticalAlignment = Alignment.CenterVertically) {
                OutlinedButton(onClick = { vm.add() }, modifier = Modifier.testTag("pricing_add")) { Text("手动加一条") }
                Button(onClick = { vm.save() }, enabled = dirty && !busy, modifier = Modifier.testTag("pricing_save")) { Text("保存") }
                if (dirty) TextButton(onClick = { vm.load() }, enabled = !busy, modifier = Modifier.testTag("pricing_revert")) { Text("放弃改动") }
            }
            if (dirty) {
                Text("改了还没保存。保存是整表替换：这里删掉的，保存后就没了。", style = Soul.type.caption.copy(color = p.warn))
            }
        }

        PresetsCard(presets, drafts, onOverride = { vm.override(it) })
    }
}

/** 一条自定义价目的编辑区。[err] 是落在这一条上的校验错误。 */
@Composable
private fun DraftEditor(
    d: PriceDraft,
    index: Int,
    err: PriceFieldError?,
    providers: List<String>,
    onChange: ((PriceDraft) -> PriceDraft) -> Unit,
    onRemove: () -> Unit,
) {
    val p = Soul.palette
    val badField = err?.let { normField(it.field) }
    fun bad(name: String) = badField == normField(name)
    Column(
        Modifier
            .fillMaxWidth()
            .leftBar(if (err != null) p.err else null)
            .padding(start = if (err != null) 8.dp else 0.dp)
            .testTag("pricing_draft_$index"),
        verticalArrangement = Arrangement.spacedBy(SoulSpacing.xs),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) {
                var open by remember { mutableStateOf(false) }
                OutlinedTextField(
                    value = d.provider,
                    onValueChange = { v -> onChange { it.copy(provider = v) } },
                    label = { Text("供应商") },
                    placeholder = { Text("供应商 id") },
                    singleLine = true,
                    isError = bad("provider"),
                    trailingIcon = if (providers.isEmpty()) null else {
                        { IconButton(onClick = { open = true }) { Icon(SoulIcons.ChevronDown, contentDescription = "从本机的供应商里选") } }
                    },
                    modifier = Modifier.fillMaxWidth().testTag("pricing_provider"),
                )
                DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                    providers.forEach { id ->
                        DropdownMenuItem(text = { Text(id) }, onClick = {
                            onChange { it.copy(provider = id) }
                            open = false
                        })
                    }
                }
            }
            TextButton(onClick = onRemove, modifier = Modifier.testTag("pricing_remove")) { Text("删掉") }
        }
        OutlinedTextField(
            value = d.model,
            onValueChange = { v -> onChange { it.copy(model = v) } },
            label = { Text("模型") },
            supportingText = { Text("末尾加 * 表示前缀匹配，如 deepseek-*") },
            singleLine = true,
            isError = bad("model"),
            modifier = Modifier.fillMaxWidth().testTag("pricing_model"),
        )
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
            Text("币种", style = Soul.type.caption.copy(color = if (bad("currency")) p.err else p.textSecondary))
            CURRENCIES.forEach { (code, name) ->
                SoulChip(
                    "$code $name",
                    selected = d.currency.equals(code, ignoreCase = true),
                    onClick = { onChange { it.copy(currency = code) } },
                    modifier = Modifier.testTag("pricing_currency_$code"),
                )
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
            PriceField("输入", d.input, bad("inputPerM"), "pricing_input", Modifier.weight(1f)) { v -> onChange { it.copy(input = v) } }
            PriceField("输出", d.output, bad("outputPerM"), "pricing_output", Modifier.weight(1f)) { v -> onChange { it.copy(output = v) } }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
            PriceField("缓存输入（可空）", d.cachedInput, bad("cachedInputPerM"), "pricing_cached_input", Modifier.weight(1f)) { v -> onChange { it.copy(cachedInput = v) } }
            PriceField("缓存写入（可空）", d.cacheWrite, bad("cacheWritePerM"), "pricing_cache_write", Modifier.weight(1f)) { v -> onChange { it.copy(cacheWrite = v) } }
        }
        err?.let { Text(it.detail, style = Soul.type.caption.copy(color = p.err)) }
    }
}

/** 一格单价：数字键盘，单位写在下面。 */
@Composable
private fun PriceField(label: String, value: String, isError: Boolean, tag: String, modifier: Modifier, onChange: (String) -> Unit) {
    OutlinedTextField(
        value = value,
        onValueChange = onChange,
        label = { Text(label) },
        supportingText = { Text("每百万 token") },
        singleLine = true,
        isError = isError,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
        modifier = modifier.testTag(tag),
    )
}

/** 内置价目：默认收起。每条可以「覆盖」成自己的。 */
@Composable
private fun PresetsCard(presets: List<ModelPrice>, drafts: List<PriceDraft>, onOverride: (ModelPrice) -> Unit) {
    var open by rememberSaveable { mutableStateOf(false) }
    val p = Soul.palette
    SoulCard(Modifier.fillMaxWidth().testTag("pricing_presets")) {
        CardTitle("内置价目（${presets.size} 条）") {
            TextButton(onClick = { open = !open }, modifier = Modifier.testTag("pricing_presets_toggle")) { Text(if (open) "收起" else "展开") }
        }
        if (!open) return@SoulCard
        if (presets.isEmpty()) Text("没有内置价目。", style = Soul.type.caption)
        presets.forEachIndexed { i, pr ->
            if (i > 0) Hairline()
            val overridden = drafts.any { it.provider == pr.provider && it.model == pr.model }
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.testTag("pricing_preset_row")) {
                Column(Modifier.weight(1f)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
                        Text(
                            "${pr.provider} / ${pr.model}",
                            style = Soul.type.body.copy(fontWeight = FontWeight.Medium),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f, fill = false),
                        )
                        SemanticBadge("内置", p.textMuted)
                        if (overridden) SemanticBadge("已被你填的覆盖", p.accentPrimary)
                    }
                    val sym = currencySymbol(pr.currency)
                    Text(
                        "输入 $sym${fmtPrice(pr.inputPerM)} · 输出 $sym${fmtPrice(pr.outputPerM)}" +
                            (pr.cachedInputPerM?.let { " · 缓存输入 $sym${fmtPrice(it)}" } ?: "") +
                            (pr.cacheWritePerM?.let { " · 缓存写入 $sym${fmtPrice(it)}" } ?: "") +
                            "（每百万 token）",
                        style = Soul.type.caption,
                    )
                }
                if (!overridden) TextButton(onClick = { onOverride(pr) }, modifier = Modifier.testTag("pricing_override")) { Text("覆盖") }
            }
        }
    }
}
