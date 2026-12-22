package dev.agentsoul.mobile.ui.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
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
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.core.HuanqiSettings
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import kotlin.math.roundToInt

/** 换气设置的默认值（UI-CONTRACT §1.12，取电脑端 Core config.mjs）。「恢复推荐默认」用。 */
val HUANQI_DEFAULTS = HuanqiSettings(
    autoCompact = true,
    watermarkWarn = 0.45,
    watermarkAlert = 0.60,
    watermarkEmergency = 0.80,
    compactWatermark = 0.72,
    compactRatio = 0.50,
    keepTailFrames = 12u,
    contextMaxTokens = 40_000uL,
    turnFold = true,
    processGuard = true,
)

/** 把这张卡管的几项换成推荐默认，其余字段（FFI 17 的主动想起、步数上限、停滞检测等）不动。 */
private fun HuanqiSettings.withCardDefaults(): HuanqiSettings = copy(
    autoCompact = HUANQI_DEFAULTS.autoCompact,
    watermarkWarn = HUANQI_DEFAULTS.watermarkWarn,
    watermarkAlert = HUANQI_DEFAULTS.watermarkAlert,
    watermarkEmergency = HUANQI_DEFAULTS.watermarkEmergency,
    compactWatermark = HUANQI_DEFAULTS.compactWatermark,
    compactRatio = HUANQI_DEFAULTS.compactRatio,
    keepTailFrames = HUANQI_DEFAULTS.keepTailFrames,
    contextMaxTokens = HUANQI_DEFAULTS.contextMaxTokens,
    turnFold = HUANQI_DEFAULTS.turnFold,
    processGuard = HUANQI_DEFAULTS.processGuard,
    watchdogEnabled = HUANQI_DEFAULTS.watchdogEnabled,
)

/**
 * 「灵魂机制 · 换气与上下文压缩」卡（电脑端 settings_panel.rs:4672-4845 里手机适用的部分）。
 * 常用开关直接给；水位线和比例在「高级微调」里。整包保存，下一步生效；越界时错误落到对应那一项。
 * 电脑端的 stallThreshold、退化守门、echoLive 等不适用，没有放（契约末尾有清单）。
 */
@Composable
fun HuanqiCard(saved: HuanqiSettings, fieldError: Pair<String, String>?, onSave: (HuanqiSettings) -> Unit) {
    var s by remember(saved) { mutableStateOf(saved) }
    var advanced by rememberSaveable { mutableStateOf(false) }
    fun fe(field: String) = fieldError?.takeIf { it.first == field }?.second
    val p = Soul.palette
    SoulCard(Modifier.fillMaxWidth().padding(horizontal = SoulSpacing.gutter, vertical = 5.dp).testTag("huanqi_card")) {
        CardTitle("换气与上下文压缩")
        Toggle("回合中自动换气", "水位到了自动压缩，上下文超长时自愈", s.autoCompact, "huanqi_auto") { s = s.copy(autoCompact = it) }
        Toggle("过往回合工具结果折叠", "旧回合的工具结果只给模型摘要和门牌，要原文时它会自己回读；对话记录不变", s.turnFold, "huanqi_fold") { s = s.copy(turnFold = it) }
        Toggle("过程熔断", "思考里出现大段复读时当场掐断这一步", s.processGuard, "huanqi_guard") { s = s.copy(processGuard = it) }
        // 行为监督（H-01，FFI 19 §1.19 C）：阈值用内核默认，不开放
        Toggle("行为监督", "反复出错或一直没有进展时，提醒模型换个做法；提醒次数有上限", s.watchdogEnabled, "huanqi_watchdog") { s = s.copy(watchdogEnabled = it) }
        NumIn("上下文上限（token，2000～1000000）", s.contextMaxTokens.toString(), fe("contextMaxTokens"), "huanqi_max") { t -> t.toULongOrNull()?.let { s = s.copy(contextMaxTokens = it) } }
        TextButton(onClick = { advanced = !advanced }, modifier = Modifier.testTag("huanqi_advanced")) { Text(if (advanced) "收起高级微调" else "高级微调") }
        if (advanced) {
            Ratio("温和水位", s.watermarkWarn, 0.10..1.50, fe("watermarkWarn")) { s = s.copy(watermarkWarn = it) }
            Ratio("预警水位", s.watermarkAlert, 0.10..1.50, fe("watermarkAlert")) { s = s.copy(watermarkAlert = it) }
            Ratio("紧急水位", s.watermarkEmergency, 0.10..1.50, fe("watermarkEmergency")) { s = s.copy(watermarkEmergency = it) }
            Text("三档水位后一档要比前一档至少高 5%。", style = Soul.type.micro)
            Ratio("自动压缩触发线（估算 ÷ 每步预算）", s.compactWatermark, 0.30..0.98, fe("compactWatermark")) { s = s.copy(compactWatermark = it) }
            Ratio("每次压掉的比例", s.compactRatio, 0.20..0.85, fe("compactRatio")) { s = s.copy(compactRatio = it) }
            NumIn("压缩时原样保留的最近帧数（2～60）", s.keepTailFrames.toString(), fe("keepTailFrames"), "huanqi_tail") { t -> t.toUIntOrNull()?.let { s = s.copy(keepTailFrames = it) } }
        }
        fieldError?.let { (f, d) -> Text("$f：$d", style = Soul.type.caption.copy(color = p.err), modifier = Modifier.testTag("huanqi_field_error")) }
        Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
            Button(onClick = { onSave(s) }, enabled = s != saved, modifier = Modifier.testTag("huanqi_save")) { Text("保存生效") }
            // 只恢复这张卡上的项；主动想起、步数上限这些别处管的设置保持原样
            val defaults = s.withCardDefaults()
            OutlinedButton(onClick = { s = defaults }, enabled = s != defaults) { Text("恢复推荐默认") }
        }
    }
}

@Composable
private fun Toggle(title: String, sub: String, v: Boolean, tag: String, onChange: (Boolean) -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(title, style = Soul.type.body)
            Text(sub, style = Soul.type.caption)
        }
        Switch(checked = v, onCheckedChange = onChange, modifier = Modifier.testTag(tag))
    }
}

@Composable
private fun Ratio(label: String, v: Double, range: ClosedFloatingPointRange<Double>, error: String?, onChange: (Double) -> Unit) {
    Column {
        Text("$label：${(v * 100).roundToInt()}%", style = Soul.type.caption.copy(color = if (error != null) Soul.palette.err else Soul.palette.textSecondary))
        Slider(
            value = v.toFloat(),
            onValueChange = { onChange((it * 100).roundToInt() / 100.0) },
            valueRange = range.start.toFloat()..range.endInclusive.toFloat(),
        )
        error?.let { Text(it, style = Soul.type.micro.copy(color = Soul.palette.err)) }
    }
}

@Composable
private fun NumIn(label: String, value: String, error: String?, tag: String, onChange: (String) -> Unit) {
    var text by remember(value) { mutableStateOf(value) }
    OutlinedTextField(
        value = text,
        onValueChange = { t ->
            text = t.filter { it.isDigit() }.take(9)
            onChange(text)
        },
        label = { Text(label) },
        isError = error != null,
        supportingText = error?.let { { Text(it) } },
        singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
        modifier = Modifier.fillMaxWidth().testTag(tag),
    )
}
