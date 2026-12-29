package dev.agentsoul.mobile.ui.harness

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.core.ContextLevel
import dev.agentsoul.mobile.core.ContextStats
import dev.agentsoul.mobile.core.ContextVitals
import dev.agentsoul.mobile.core.ModelOverride
import dev.agentsoul.mobile.core.ModelProfileView
import dev.agentsoul.mobile.core.WindowSource
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulPalette
import dev.agentsoul.mobile.ui.theme.mix
import dev.agentsoul.mobile.ui.theme.motionPulse
import dev.agentsoul.mobile.ui.theme.motionTween
import kotlin.math.roundToInt

// —— 肺活量微条（电脑端 workspace/composer.rs:774-868）——

/** 档位 → 颜色、脉冲速度、中文（电脑端 composer.rs:785-791）。 */
private fun levelLook(level: ContextLevel, p: SoulPalette): Triple<Color, Float, String> = when (level) {
    ContextLevel.EMERGENCY -> Triple(p.err, 3.8f, "紧急")
    ContextLevel.ALERT -> Triple(p.warn, 2.4f, "预警")
    ContextLevel.WARN -> Triple(p.info, 1.5f, "温和")
    ContextLevel.OK -> Triple(p.accentPrimary, 0.9f, "充沛")
}

private fun windowSourceLabel(s: WindowSource): String = when (s) {
    WindowSource.USER -> "手动覆写"
    WindowSource.UPSTREAM -> "上游探测"
    WindowSource.PRESET -> "预设"
    WindowSource.DEFAULT -> "默认"
}

/** The FFI limits its scheduling ratio to 1.5. The display retains the
 * actual excess, and clamps only the length of the drawn bar. */
internal data class LungReading(val ratio: Double, val label: String) {
    val fill: Float get() = ratio.coerceIn(0.0, 1.0).toFloat()
}
internal fun lungReading(used: ULong, budget: ULong): LungReading? {
    if (budget == 0uL) return null
    val ratio = used.toDouble() / budget.toDouble()
    val label = when {
        used > budget && ratio < 1.01 -> "超出预算"
        ratio > 99.99 -> ">9999%"
        used < budget && ratio > 0.995 -> "<100%"
        else -> (ratio * 100).roundToInt().toString() + "%"
    }
    return LungReading(ratio, label)
}

/** 1234567 → 1.23M；45678 → 45.7K。 */
fun compactTokens(n: ULong): String {
    val v = n.toDouble()
    return when {
        v >= 1_000_000 -> String.format(java.util.Locale.ROOT, "%.2fM", v / 1_000_000)
        v >= 1_000 -> String.format(java.util.Locale.ROOT, "%.1fK", v / 1_000)
        else -> n.toString()
    }
}

/**
 * 肺活量：输入框正上方一条 3.5dp 的细条，填充 = usageRatio（夹到 0..1），在预警水位处画刻度；
 * 右侧「肺活量 N%」。点一下展开明细（估算 / 窗口、来源、帧数、水位线、每步预算）。
 * 右侧「换气」（期 B，UI-CONTRACT §1.11）：点一下是纯规则版（不联网、毫秒级）；长按是「用模型提炼检查点」
 * （要联网，最长约 25 秒）。到了预警水位（canCompact）按钮高亮。换气中按钮显示「换气中…」。
 */
@OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)
@Composable
fun LungBar(
    v: ContextVitals,
    compacting: Boolean,
    busy: Boolean,
    onCompact: (useModel: Boolean) -> Unit,
    modifier: Modifier = Modifier,
    /** 最近一次请求的上下文统计（FFI 17 contextStats）：有六槽数据时，填充分成三段，并显示缓存命中（U-01，电脑端 3.0 的三段式肺活量）。 */
    stats: ContextStats? = null,
    /** 展开后的「换气时间轴」入口（U-24）；null 不显示。 */
    onTimeline: (() -> Unit)? = null,
    /** 展开后的「聚焦 · 目标和约束」入口（FFI 20 §1.20 A）；null 不显示。 */
    onFocus: (() -> Unit)? = null,
) {
    val p = Soul.palette
    val reading = lungReading(v.estimatedTokens, v.budgetTokens)
    val (levelColor, speed, label) = levelLook(v.level, p)
    val color = if (reading == null) p.textMuted else if (reading.ratio > 1.0) p.err else levelColor
    val pulse = if (reading != null && v.level == ContextLevel.EMERGENCY) motionPulse(speed).value else 0.8f
    var open by rememberSaveable(v.sessionId) { mutableStateOf(false) }
    val ratio = key(v.sessionId, reading != null) {
        animateFloatAsState(
            targetValue = reading?.fill ?: 0f, animationSpec = motionTween(Soul.motion, 180),
            label = "ion_context_usage",
        ).value
    }
    val displayed = reading?.label ?: "待检测"
    val parts = stats?.let { lungParts(it) }
    Column(modifier.fillMaxWidth().padding(horizontal = 14.dp).testTag("lung_bar")) {
        // 点这一行展开 / 收起明细（标签 lung_toggle，同 iOS、鸿蒙）
        Row(Modifier.fillMaxWidth().semantics {
            stateDescription = "上下文占用 " + displayed + if (open) "，已展开" else "，已收起"
        }.clickable { open = !open }.padding(vertical = 6.dp).testTag("lung_toggle"), verticalAlignment = Alignment.CenterVertically) {
            BoxWithConstraints(Modifier.weight(1f).height(8.dp)) {
                val w = maxWidth
                // 轨道
                Box(Modifier.align(Alignment.CenterStart).fillMaxWidth().height(3.5.dp).clip(RoundedCornerShape(2.dp)).background(p.surface3.copy(alpha = 0.82f)))
                // 填充（> 0.2% 时至少 3dp）。有六槽数据时分三段：固定前缀（人格、手册、索引、工具，可吃前缀缓存）/ 正文 / 包尾
                if (ratio > 0.002f) {
                    val fillW = maxOf(w * ratio, 3.dp)
                    val alpha = (205 + 45 * pulse) / 255f
                    if (parts == null) {
                        Box(
                            Modifier
                                .align(Alignment.CenterStart)
                                .width(fillW)
                                .height(3.5.dp)
                                .clip(RoundedCornerShape(2.dp))
                                .background(color.copy(alpha = alpha)),
                        )
                    } else {
                        Row(Modifier.align(Alignment.CenterStart).width(fillW).height(3.5.dp).clip(RoundedCornerShape(2.dp)).testTag("lung_segments")) {
                            if (parts.prefix > 0f) Box(Modifier.weight(parts.prefix).height(3.5.dp).background(p.accentSecondary.copy(alpha = alpha)))
                            if (parts.body > 0f) Box(Modifier.weight(parts.body).height(3.5.dp).background(color.copy(alpha = alpha)))
                            if (parts.tail > 0f) Box(Modifier.weight(parts.tail).height(3.5.dp).background(p.accentHighlight.copy(alpha = alpha)))
                        }
                    }
                }
                // 刻度：预警水位（到这里 canCompact 为真）
                val mark = v.watermarkAlert.toFloat().coerceIn(0f, 1f)
                Box(Modifier.align(Alignment.CenterStart).offset(x = w * mark).width(1.dp).height(8.dp).background(p.textMuted))
            }
            Text(
                "  肺活量 $displayed",
                style = Soul.type.micro.copy(color = color, fontFamily = FontFamily.Monospace),
                modifier = Modifier.testTag("lung_pct"),
            )
            // 缓存护盾：上一轮请求的前缀缓存命中率
            stats?.cacheHitRatio?.takeIf { it.isFinite() && it.toDouble() in 0.0..1.0 }?.let { hit ->
                Text(
                    " · 缓存 ${(hit * 100).roundToInt()}%",
                    style = Soul.type.micro.copy(color = p.ok, fontFamily = FontFamily.Monospace),
                    modifier = Modifier.testTag("lung_cache"),
                )
            }
            val hot = v.canCompact && !compacting
            val enabled = !compacting && !busy
            Text(
                if (compacting) "换气中…" else "换气",
                style = Soul.type.micro.copy(color = if (!enabled) p.textMuted else if (hot) contrastPill(color) else p.textSecondary),
                modifier = Modifier
                    .padding(start = 8.dp)
                    .clip(RoundedCornerShape(8.dp))
                    .background(if (hot && enabled) color else p.surface3)
                    .combinedClickable(enabled = enabled, onClick = { onCompact(false) }, onLongClick = { onCompact(true) })
                    .padding(horizontal = 10.dp, vertical = 4.dp)
                    .testTag("lung_compact"),
            )
        }
        val motion = Soul.motion
        AnimatedVisibility(open, enter = expandVertically(motionTween(motion, 160)), exit = shrinkVertically(motionTween(motion, 160))) {
            Column(Modifier.padding(bottom = 6.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                val t = Soul.type.micro
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    SemanticBadge(if (reading == null) "待检测" else label, color)
                    Text("${v.provider} / ${v.model}", style = t)
                }
                Text("估算 ${compactTokens(v.estimatedTokens)} / 有效预算 ${reading?.let { compactTokens(v.budgetTokens) } ?: "—"} · 窗口 ${compactTokens(v.windowTokens)}（${windowSourceLabel(v.windowSource)}）· ${v.frameCount} 帧" + if (v.calibrated) " · 已按真实用量校准" else " · 未校准", style = t)
                parts?.let { s ->
                    Text(
                        "三段：前缀 ${compactTokens(s.prefixTokens)}（人格、手册、索引、工具）· 正文 ${compactTokens(s.bodyTokens)} · 包尾 ${compactTokens(s.tailTokens)}" +
                            (stats.cacheReadTokens?.let { " · 缓存读 ${compactTokens(it)}" } ?: ""),
                        style = t,
                        modifier = Modifier.testTag("lung_parts"),
                    )
                }
                // FFI 19 体征（U-23，§1.19 C）：前缀缓存锁死区、步级遮蔽、行为监督；没有数据的一项不显示
                stats?.prefixCacheBoundary?.let { Text("前缀缓存锁到第 $it 条消息（开头的系统提示和检查点块）", style = t, modifier = Modifier.testTag("lung_cache_boundary")) }
                stats?.takeIf { it.stepMaskedResults > 0u }?.let { s ->
                    Text("步级遮蔽：上一次请求遮了 ${s.stepMaskedResults} 条旧工具结果，省下约 ${compactTokens(s.stepMaskSavedTokens)}", style = t, modifier = Modifier.testTag("lung_step_mask"))
                }
                stats?.watchdog?.let { w -> Text(watchdogLine(w), style = t.copy(color = if (w.lastSignal != null) p.warn else t.color), modifier = Modifier.testTag("lung_watchdog")) }
                Text("点「换气」按规则整理（不联网）；长按「换气」用模型提炼检查点（要联网，最长约 25 秒）。", style = t)
                // 换气时间轴 · 检查点时间旅行（U-24）
                onTimeline?.let { go ->
                    androidx.compose.material3.TextButton(onClick = go, modifier = Modifier.testTag("lung_timeline")) { Text("换气时间轴 · 书签和回溯") }
                }
                // 聚焦态置顶（K-04，FFI 20 §1.20 A）
                onFocus?.let { go ->
                    androidx.compose.material3.TextButton(onClick = go, modifier = Modifier.testTag("lung_focus")) { Text("聚焦 · 目标和约束") }
                }
                Text(
                    "水位线：温和 ${(v.watermarkWarn * 100).roundToInt()}% · 预警 ${(v.watermarkAlert * 100).roundToInt()}% · 紧急 ${(v.watermarkEmergency * 100).roundToInt()}% · 每步预算 ${compactTokens(v.budgetTokens)}",
                    style = t,
                )
            }
        }
    }
}

/** 行为监督一行（H-01，§1.19 C）：开关、提醒次数、无进展步数、最近的信号和摘要。 */
internal fun watchdogLine(w: dev.agentsoul.mobile.core.WatchdogVitals): String {
    if (!w.enabled) return "行为监督：关着"
    val signal = when (w.lastSignal) {
        "error_loop" -> "反复出错"
        "no_progress" -> "没有进展"
        null -> null
        else -> w.lastSignal
    }
    return "行为监督：已提醒 ${w.nudgeCount}/${w.maxNudges} 次 · 无进展 ${w.noProgressSteps} 步" +
        (signal?.let { " · 最近信号：$it" } ?: "") +
        (w.lastSummary?.takeIf { it.isNotBlank() }?.let { "（$it）" } ?: "")
}

/** 肺活量三段的权重（按 token）：固定前缀 = 人格 + 手册 + 索引 + 工具，正文，包尾。六槽一项都没有时返回 null。 */
internal data class LungParts(val prefixTokens: ULong, val bodyTokens: ULong, val tailTokens: ULong) {
    private val total: Float get() = (prefixTokens + bodyTokens + tailTokens).toFloat()
    val prefix: Float get() = if (total > 0f) prefixTokens.toFloat() / total else 0f
    val body: Float get() = if (total > 0f) bodyTokens.toFloat() / total else 0f
    val tail: Float get() = if (total > 0f) tailTokens.toFloat() / total else 0f
}

internal fun lungParts(s: ContextStats): LungParts? {
    val prefix = (s.personaTokens ?: 0uL) + (s.manualTokens ?: 0uL) + (s.indexTokens ?: 0uL) + (s.toolsTokens ?: 0uL)
    val body = s.bodyTokens ?: 0uL
    val tail = s.tailTokens ?: 0uL
    return if (prefix + body + tail == 0uL) null else LungParts(prefix, body, tail)
}

// —— 视觉门禁条（电脑端 composer.rs:358-400）——

@Composable
fun VisionGateStrip(model: String, onOpenSettings: () -> Unit, modifier: Modifier = Modifier) {
    val p = Soul.palette
    Row(
        modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 4.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(mix(p.surface1, p.warn, if (p.isLight) 0.08f else 0.12f))
            .padding(horizontal = 10.dp, vertical = 4.dp)
            .testTag("vision_gate"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        SemanticBadge("视觉门禁", p.warn)
        Text("$model 没开图片识别，不能发图。", style = Soul.type.caption.copy(color = p.textPrimary), modifier = Modifier.weight(1f))
        TextButton(onClick = onOpenSettings, modifier = Modifier.testTag("vision_gate_open")) { Text("去模型设置开启图片识别") }
    }
}

// —— 逐模型能力编辑器（电脑端 settings_panel.rs:4139-4574）——

private val WINDOW_PRESETS = listOf("64K" to 65_536uL, "128K" to 131_072uL, "256K" to 262_144uL, "512K" to 524_288uL, "1M" to 1_048_576uL)
private val OUTPUT_PRESETS = listOf("4K" to 4_096u, "8K" to 8_192u, "16K" to 16_384u, "32K" to 32_768u, "64K" to 65_536u)
private val EFFORTS = listOf("low", "medium", "high", "max")
private val DEFAULT_EFFORTS = listOf("off", "low", "medium", "high", "max")

/** 每个模型一行的徽章：视觉 / 窗口 / 输出 / 思考。 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ProfileBadges(v: ModelProfileView) {
    val p = Soul.palette
    FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        SemanticBadge(if (v.supportsVision) "视觉" else "纯文本", if (v.supportsVision) p.accentSecondary else p.textMuted)
        SemanticBadge("窗口 ${compactTokens(v.contextWindow)}", p.accentPrimary)
        SemanticBadge("输出 ${compactTokens(v.maxOutputTokens.toULong())}", p.accentHighlight)
        SemanticBadge(if (v.supportsReasoning) "思考 ${v.defaultReasoningEffort}" else "不思考", if (v.supportsReasoning) p.warn else p.textMuted)
        if (v.userOverride != null) SemanticBadge("已覆写", p.sealRed)
    }
}

/**
 * 编辑器：图片识别、上下文窗口（预设 + 手填 + 来源）、最大输出（预设 + 手填，上限取 maxOutputLimit）、
 * 思考（是否支持、可选挡位多选、默认挡、关思考兼容）。只把用户动过的项写进覆写（null = 不覆写）。
 * 越界由 Rust 整包拒绝，[fieldError] 是它点名的字段（点分字段名）和原因。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ModelHarnessEditor(
    v: ModelProfileView,
    working: Boolean,
    fieldError: Pair<String, String>?,
    onSave: (ModelOverride) -> Unit,
    onReset: () -> Unit,
) {
    val p = Soul.palette
    val base = v.userOverride
    var vision by remember(v) { mutableStateOf(base?.supportsVision) }
    var window by remember(v) { mutableStateOf(base?.contextWindow?.toString() ?: "") }
    var output by remember(v) { mutableStateOf(base?.maxOutputTokens?.toString() ?: "") }
    var reasoning by remember(v) { mutableStateOf(base?.supportsReasoning) }
    var efforts by remember(v) { mutableStateOf(base?.reasoningEfforts) }
    var defEffort by remember(v) { mutableStateOf(base?.defaultReasoningEffort) }
    var compat by remember(v) { mutableStateOf(base?.disableThinkingCompat) }
    fun err(field: String) = fieldError?.takeIf { it.first.endsWith(field) }?.second

    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp).testTag("harness_editor_${v.model}"), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        // 图片识别
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("多模态图片识别", style = Soul.type.body)
                Text(if (vision ?: v.supportsVision) "文字 + 图片" else "纯文本（发图会被拦下）", style = Soul.type.caption)
            }
            Switch(checked = vision ?: v.supportsVision, onCheckedChange = { vision = it }, modifier = Modifier.testTag("harness_vision"))
        }
        err("supportsVision")?.let { ErrText(it) }

        // 上下文窗口
        Text("上下文窗口 · 现在 ${compactTokens(v.contextWindow)}（${windowSourceLabel(v.windowSource)}）", style = Soul.type.body)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            WINDOW_PRESETS.forEach { (l, n) -> SoulChip(l, selected = window == n.toString(), onClick = { window = n.toString() }) }
        }
        OutlinedTextField(
            value = window,
            onValueChange = { s -> window = s.filter { it.isDigit() } },
            label = { Text("手填 token 数（2048～10,000,000，留空不覆写）") },
            singleLine = true,
            isError = err("contextWindow") != null,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
            modifier = Modifier.fillMaxWidth().testTag("harness_window"),
        )
        err("contextWindow")?.let { ErrText(it) }

        // 最大输出
        Text("最大输出 · 现在 ${v.maxOutputTokens}" + (v.maxOutputLimit?.let { " · 上限 $it" } ?: ""), style = Soul.type.body)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            OUTPUT_PRESETS.filter { (_, n) -> v.maxOutputLimit?.let { n <= it } ?: true }.forEach { (l, n) ->
                SoulChip(l, selected = output == n.toString(), onClick = { output = n.toString() })
            }
        }
        OutlinedTextField(
            value = output,
            onValueChange = { s -> output = s.filter { it.isDigit() } },
            label = { Text("手填（256～1,048,576，留空不覆写）") },
            singleLine = true,
            isError = err("maxOutputTokens") != null,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
            modifier = Modifier.fillMaxWidth().testTag("harness_output"),
        )
        err("maxOutputTokens")?.let { ErrText(it) }

        // 思考
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("支持思考强度挡位", style = Soul.type.body, modifier = Modifier.weight(1f))
            Switch(checked = reasoning ?: v.supportsReasoning, onCheckedChange = { reasoning = it }, modifier = Modifier.testTag("harness_reasoning"))
        }
        if (reasoning ?: v.supportsReasoning) {
            Text("可选挡位（多选）", style = Soul.type.caption)
            val cur = efforts ?: v.reasoningEfforts
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                EFFORTS.forEach { e ->
                    SoulChip(e, selected = e in cur, onClick = { efforts = if (e in cur) cur - e else EFFORTS.filter { it in cur || it == e } }, modifier = Modifier.testTag("harness_effort_$e"))
                }
            }
            err("reasoningEfforts")?.let { ErrText(it) }
            Text("默认挡位", style = Soul.type.caption)
            val d = defEffort ?: v.defaultReasoningEffort
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                DEFAULT_EFFORTS.forEach { e -> SoulChip(e, selected = d == e, onClick = { defEffort = e }, accent = p.warn) }
            }
            err("defaultReasoningEffort")?.let { ErrText(it) }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("跨上游关思考兼容", style = Soul.type.body)
                Text("现在只保存，期 C 起生效", style = Soul.type.caption)
            }
            Switch(checked = compat ?: v.disableThinkingCompat, onCheckedChange = { compat = it })
        }
        Text("每步可用上下文预算：${compactTokens(v.budgetTokens)}（Rust 按窗口和输出算）", style = Soul.type.caption)
        fieldError?.takeIf { f -> listOf("supportsVision", "contextWindow", "maxOutputTokens", "reasoningEfforts", "defaultReasoningEffort").none { f.first.endsWith(it) } }?.let { ErrText("${it.first}：${it.second}") }

        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(
                onClick = {
                    onSave(
                        ModelOverride(
                            provider = v.provider,
                            model = v.model,
                            contextWindow = window.toULongOrNull(),
                            maxOutputTokens = output.toUIntOrNull(),
                            supportsVision = vision,
                            supportsReasoning = reasoning,
                            reasoningEfforts = efforts,
                            defaultReasoningEffort = defEffort,
                            disableThinkingCompat = compat,
                        ),
                    )
                },
                enabled = !working,
                modifier = Modifier.testTag("harness_save"),
            ) { Text("保存模型配置") }
            OutlinedButton(onClick = onReset, enabled = !working && v.userOverride != null, modifier = Modifier.testTag("harness_reset")) { Text("恢复默认") }
        }
    }
}

@Composable
private fun ErrText(s: String) {
    Text(s, style = Soul.type.caption.copy(color = Soul.palette.err), modifier = Modifier.testTag("harness_field_error"))
}

private fun contrastPill(c: Color): Color = dev.agentsoul.mobile.ui.theme.contrastOn(c)
