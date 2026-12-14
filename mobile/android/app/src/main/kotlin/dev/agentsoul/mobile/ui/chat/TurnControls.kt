package dev.agentsoul.mobile.ui.chat

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.core.LlmReadiness
import dev.agentsoul.mobile.core.ModelProfileView
import dev.agentsoul.mobile.core.ModelSelection
import dev.agentsoul.mobile.core.ProviderView
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.components.Toasts
import dev.agentsoul.mobile.ui.providers.effortLabel
import dev.agentsoul.mobile.ui.providers.pickEffort
import dev.agentsoul.mobile.ui.providers.protocolLabel
import dev.agentsoul.mobile.ui.theme.Soul
import kotlinx.coroutines.launch

// —— 本轮步数上限（A32 / F05，电脑端 shell.html:1007-1012 输入区「步数」那一组）——

/**
 * 输入区「步数」的几个选项。[steps] 是发送时填给 `UserInput.maxSteps` 的值：
 * null = 跟随设置里的 maxSteps；[UNLIMITED_STEPS]（0）= 不封顶，内核仍有 500 步的安全上限。
 * [key] 是存在本机的写法，[short] 是 chip 上的短字。
 */
enum class StepCap(val key: String, val steps: UInt?, val short: String, val label: String) {
    FOLLOW("follow", null, "跟随", "跟随设置（用设置里的步数上限）"),
    S120("120", 120u, "120", "120 步"),
    S300("300", 300u, "300", "300 步"),
    UNLIMITED("unlimited", UNLIMITED_STEPS, "∞", "不封顶（防失控安全上限 500 步）"),
}

/** 输入区的小选择：本轮步数上限。选了记在本机，之后每次发新消息都按它（插话不受影响）。 */
@Composable
fun StepCapPicker(cap: StepCap, onPick: (StepCap) -> Unit, modifier: Modifier = Modifier) {
    val p = Soul.palette
    var open by remember { mutableStateOf(false) }
    Box(modifier) {
        SoulChip(
            "步数 " + cap.short,
            selected = cap != StepCap.FOLLOW,
            onClick = { open = true },
            accent = if (cap == StepCap.UNLIMITED) p.warn else p.accentSecondary,
            modifier = Modifier.testTag("chat_step_cap"),
        )
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            Text("本轮步数上限（发新消息时生效）", style = Soul.type.micro, modifier = Modifier.padding(horizontal = 12.dp, vertical = 4.dp))
            StepCap.entries.forEach { c ->
                DropdownMenuItem(
                    text = { Text((if (c == cap) "● " else "○ ") + c.label) },
                    onClick = {
                        open = false
                        if (c != cap) {
                            onPick(c)
                            Toasts.show(
                                when (c) {
                                    StepCap.FOLLOW -> "本轮步数改回跟随设置"
                                    StepCap.UNLIMITED -> "本轮步数不封顶（防失控安全上限 500 步）"
                                    else -> "本轮步数上限设为 ${c.steps} 步"
                                },
                            )
                        }
                    },
                    modifier = Modifier.testTag("chat_step_cap_${c.key}"),
                )
            }
        }
    }
}

// —— 到顶续跑（A33，电脑端 shell.html appendContinueCard）——

/**
 * 步数到顶横幅：放在对话末尾。「继续执行（+80 步）」「继续执行（不封顶）」「不用了」。
 * 发了新消息、换了会话就不再显示（由 [ChatViewModel] 清掉）。换气进行中先不让点（会报 Busy）。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun StepLimitBanner(hit: StepLimitHit, enabled: Boolean, onContinue: (UInt) -> Unit, onDismiss: () -> Unit) {
    NoticeCard(
        "步数到了本轮上限",
        "这一轮走了 ${hit.steps} 步，到了上限，阶段成果已经保存。要接着做吗？",
        NoticeKind.Warn,
        Modifier.testTag("step_limit_banner"),
    ) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Button(onClick = { onContinue(CONTINUE_STEPS) }, enabled = enabled, modifier = Modifier.testTag("step_continue_80")) { Text("继续执行（+80 步）") }
            OutlinedButton(onClick = { onContinue(UNLIMITED_STEPS) }, enabled = enabled, modifier = Modifier.testTag("step_continue_unlimited")) { Text("继续执行（不封顶）") }
            TextButton(onClick = onDismiss, modifier = Modifier.testTag("step_continue_dismiss")) { Text("不用了") }
        }
        if (!enabled) Text("正在换气，等它做完再继续。", style = Soul.type.micro)
    }
}

// —— 会话级模型（A31，FFI 17 setSessionModel / sessionModel）——

/** 思考挡位的后缀「 · 思考 高」；没有就是空串。 */
private fun thinkSuffix(effort: String?): String = effort?.let { " · 思考 ${effortLabel(it)}" } ?: ""

/**
 * 点输入框下面的模型 chip 弹出来的底部弹层：这个会话「跟随全局」，或者单独用一个供应商 + 模型 + 思考挡位。
 * 供应商只列配好 key 或免 key 的（`ProviderView.configured`）；模型取供应商的默认模型和它已知的模型列表。
 * 挡位规则和供应商页一样（[pickEffort]）。回合在跑时整块置灰。底下留「去供应商页管理」。
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun SessionModelSheet(
    sid: String,
    /** 这个会话现在单独用的；null = 跟随全局。 */
    current: ModelSelection?,
    global: LlmReadiness?,
    running: Boolean,
    vm: ChatViewModel,
    onManage: () -> Unit,
    onDismiss: () -> Unit,
) {
    val p = Soul.palette
    val scope = rememberCoroutineScope()
    var providers by remember { mutableStateOf<List<ProviderView>?>(null) }
    LaunchedEffect(Unit) { providers = vm.modelChoices() }
    var pickedProvider by remember(sid) { mutableStateOf(current?.provider) }
    var pickedModel by remember(sid) { mutableStateOf(current?.model) }
    var effort by remember(sid) { mutableStateOf(current?.reasoningEffort ?: global?.reasoningEffort) }
    var profile by remember { mutableStateOf<ModelProfileView?>(null) }
    var profileLoaded by remember { mutableStateOf(false) }
    var filter by remember { mutableStateOf("") }
    var working by remember { mutableStateOf(false) }
    var err by remember { mutableStateOf<String?>(null) }
    // 换了模型就查它的能力，挡位按供应商页的规则重挑（这个模型也有这一挡就沿用，否则用它的默认挡；不支持思考就不发）
    LaunchedEffect(pickedProvider, pickedModel) {
        profile = null
        profileLoaded = false
        val pv = pickedProvider
        val m = pickedModel
        if (pv != null && m != null) {
            val prof = vm.profileOf(pv, m)
            profile = prof
            effort = pickEffort(prof, effort)
            profileLoaded = true
        }
    }
    val all = providers.orEmpty()
    val usable = all.filter { it.configured }
    val nameOf = { id: String -> all.firstOrNull { it.id == id }?.name ?: id }
    val locked = running || working

    fun save(sel: ModelSelection?) {
        working = true
        err = null
        scope.launch {
            val e = vm.setSessionModel(sid, sel, sel?.let { nameOf(it.provider) })
            working = false
            if (e == null) {
                Toasts.show(if (sel == null) "这个会话改回跟随全局" else "这个会话改用 ${nameOf(sel.provider)} / ${sel.model}${thinkSuffix(sel.reasoningEffort)}，下一轮起生效")
                onDismiss()
            } else {
                err = e
            }
        }
    }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = p.surface1) {
        Column(
            Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(start = 16.dp, end = 16.dp, bottom = 24.dp)
                .testTag("session_model_sheet"),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text("这个会话用哪个模型", style = Soul.type.title)
            Text(
                if (current != null) {
                    "现在：这个会话单独用 ${nameOf(current.provider)} / ${current.model}${thinkSuffix(current.reasoningEffort)}"
                } else {
                    "现在：跟随全局" + (global?.let { "（${nameOf(it.provider)} / ${it.model}${thinkSuffix(it.reasoningEffort)}）" } ?: "")
                },
                style = Soul.type.caption.copy(color = p.textPrimary),
                modifier = Modifier.testTag("session_model_current"),
            )
            if (running) {
                NoticeCard("回合进行中", "这一轮还在跑，先不能换模型；等它结束再来。", NoticeKind.Warn, Modifier.testTag("session_model_busy"))
            }

            // 跟随全局
            Row(
                Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(if (p.chamfer != null) 2.dp else 10.dp))
                    .clickable(enabled = !locked && current != null) { save(null) }
                    .padding(vertical = 8.dp)
                    .testTag("session_model_follow"),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(if (current == null) "● " else "○ ", color = if (current == null) p.accentPrimary else p.textMuted)
                Column(Modifier.weight(1f)) {
                    Text("跟随全局", style = Soul.type.body.copy(fontWeight = FontWeight.Bold, color = if (locked) p.textMuted else p.textPrimary))
                    Text("用「设置 → 供应商与密钥」里选的模型，那边换了这里跟着换。", style = Soul.type.caption)
                }
            }

            Text("或者这个会话单独用：", style = Soul.type.caption.copy(color = p.textPrimary))
            val list = providers
            when {
                list == null -> Text("读取中……", style = Soul.type.caption)
                usable.isEmpty() -> Text("还没有配好 key 的供应商，也没有免 key 的本机服务。先到供应商页填 key。", style = Soul.type.caption)
                else -> FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    usable.forEach { pv ->
                        SoulChip(
                            pv.name,
                            selected = pickedProvider == pv.id,
                            onClick = {
                                if (pickedProvider != pv.id) {
                                    pickedProvider = pv.id
                                    pickedModel = (current?.takeIf { it.provider == pv.id }?.model ?: pv.defaultModel).ifBlank { null }
                                    filter = ""
                                    err = null
                                }
                            },
                            enabled = !locked,
                            modifier = Modifier.testTag("session_model_provider_${pv.id}"),
                        )
                    }
                }
            }
            if (list != null && all.size > usable.size) {
                Text("另有 ${all.size - usable.size} 个供应商还没填 key（或者协议手机端还没做），没有列出来。", style = Soul.type.micro)
            }
            // 会话原来选的供应商后来没了 key：说一声，免得以为还在用
            if (list != null && current != null && usable.none { it.id == current.provider }) {
                Text(
                    "这个会话选的「${nameOf(current.provider)}」现在没有可用的 key，这个会话发消息会报错。换一个，或者改回跟随全局。",
                    style = Soul.type.caption.copy(color = p.err),
                    modifier = Modifier.testTag("session_model_stale"),
                )
            }

            usable.firstOrNull { it.id == pickedProvider }?.let { pv ->
                // 模型：会话原来用的在前，其次是供应商的默认模型和它已知的模型
                val models = (listOfNotNull(current?.takeIf { it.provider == pv.id }?.model) + pv.defaultModel + pv.models)
                    .filter { it.isNotBlank() }
                    .distinct()
                Text("${pv.name}（${protocolLabel(pv.protocol)}）的模型：", style = Soul.type.caption.copy(color = p.textPrimary))
                if (models.size > 8) {
                    OutlinedTextField(
                        value = filter,
                        onValueChange = { filter = it },
                        label = { Text("筛选模型") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth().testTag("session_model_filter"),
                    )
                }
                val shown = models.filter { filter.isBlank() || it.contains(filter.trim(), ignoreCase = true) }.take(40)
                if (models.isEmpty()) Text("这个供应商还没有已知的模型。到供应商页「探测模型」选一个，再回来。", style = Soul.type.caption)
                shown.forEach { m ->
                    val on = pickedModel == m
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .clickable(enabled = !locked) {
                                pickedModel = m
                                err = null
                            }
                            .padding(vertical = 6.dp)
                            .testTag("session_model_model_$m"),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(if (on) "● " else "○ ", color = if (on) p.accentPrimary else p.textMuted)
                        Text(
                            m + if (m == pv.defaultModel) "（默认）" else "",
                            style = Soul.type.body.copy(color = if (locked) p.textMuted else p.textPrimary),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
                if (models.size > shown.size) Text("还有 ${models.size - shown.size} 个，输入关键字筛选", style = Soul.type.micro)

                // 思考挡位：只给支持思考的模型显示；「配置」里定了默认挡位的，请求按那一挡发，这里置灰
                val prof = profile
                if (pickedModel != null && prof != null && prof.supportsReasoning) {
                    val pinned = !prof.userOverride?.defaultReasoningEffort.isNullOrBlank()
                    Text("思考强度", style = Soul.type.caption.copy(color = p.textPrimary))
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        (listOf("off") + prof.reasoningEfforts).distinct().forEach { e ->
                            SoulChip(
                                effortLabel(e),
                                selected = (effort ?: prof.defaultReasoningEffort) == e,
                                onClick = { effort = e },
                                enabled = !locked && !pinned,
                                modifier = Modifier.testTag("session_model_effort_$e"),
                            )
                        }
                    }
                    if (pinned) Text("这个模型的「配置」里定了默认挡位，请求按那一挡发；要换挡请到供应商页的「配置」里改。", style = Soul.type.micro)
                } else if (pickedModel != null && profileLoaded) {
                    Text("这个模型没有思考挡位（或者读不到它的能力），不带思考参数。", style = Soul.type.micro)
                }
                if (prof?.supportsVision == false) Text("这个模型没开图片识别：这个会话贴图会被拦下。", style = Soul.type.micro)
            }

            val pv = pickedProvider
            val pm = pickedModel
            val sel = if (pv != null && pm != null && usable.any { it.id == pv }) ModelSelection(provider = pv, model = pm, reasoningEffort = effort) else null
            Button(
                onClick = { sel?.let { save(it) } },
                enabled = sel != null && sel != current && profileLoaded && !locked,
                modifier = Modifier.fillMaxWidth().testTag("session_model_apply"),
            ) { Text(if (working) "正在保存……" else "这个会话用它") }
            err?.let { Text(it, style = Soul.type.caption.copy(color = p.err), modifier = Modifier.testTag("session_model_error")) }
            TextButton(
                onClick = {
                    onDismiss()
                    onManage()
                },
                modifier = Modifier.testTag("session_model_manage"),
            ) { Text("去供应商页管理（填 key、探测模型、改全局）") }
        }
    }
}
