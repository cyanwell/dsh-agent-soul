package dev.agentsoul.mobile.ui.harness

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.core.CompileManifestView
import dev.agentsoul.mobile.ui.chat.cacheBreakLabel
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.theme.Soul

/*
 * 体征页「这一步的上下文怎么拼的」（K-05，FFI 20 §1.20 D）：最近会话的编译清单，最新的在前，按回合（anchorSeq）分组。
 * 每一步一条堆叠条：固定核心 / 聚焦态 / 编译记忆 / 热对话 / 当前输入，宽度按占预算的比例；
 * 前缀断开的步标出原因（同肺活量条的 cacheBreakLabel），再列缓存读写、裁剪和遮蔽。清单零正文，这里只有数。
 * 测试标签：compile_card、compile_step_<manifestId>、compile_break_<manifestId>。
 */

/** 五段的名字（界面和单测共用）。 */
internal val COMPILE_SEGMENTS = listOf("固定核心", "聚焦态", "编译记忆", "热对话", "当前输入")

/** 一步的五段 token；顺序同 [COMPILE_SEGMENTS]。 */
internal fun compileSegments(m: CompileManifestView): List<Long> =
    listOf(m.staticCore, m.focusState, m.compiledMemory, m.hotDialog, m.currentInput).map { it.toLong() }

/** 堆叠条每段占整条的比例：分母取预算和合计里大的那个（超预算时整条铺满）。全 0 时给空表。 */
internal fun compileFractions(segments: List<Long>, budget: Long): List<Float> {
    val total = segments.sum()
    val denom = maxOf(total, budget)
    if (denom <= 0L) return emptyList()
    return segments.map { it.toFloat() / denom }
}

/** 按回合分组：anchorSeq 相同的连在一起（列表本来就是最新的在前）；FFI 20 之前写的行没有 anchorSeq，各自一组。 */
internal fun groupByTurn(list: List<CompileManifestView>): List<List<CompileManifestView>> {
    val out = mutableListOf<MutableList<CompileManifestView>>()
    for (m in list) {
        val last = out.lastOrNull()
        if (last != null && m.anchorSeq != null && last.first().anchorSeq == m.anchorSeq) last += m else out += mutableListOf(m)
    }
    return out
}

@Composable
fun CompileManifestCard(list: List<CompileManifestView>) {
    val p = Soul.palette
    val colors = listOf(p.accentSecondary, p.accentHighlight, p.info, p.accentPrimary, p.warn)
    SoulCard(Modifier.fillMaxWidth().testTag("compile_card")) {
        CardTitle("这一步的上下文怎么拼的")
        if (list.isEmpty()) {
            Text("这个会话还没有编译清单（说过话才有）。", style = Soul.type.caption)
            return@SoulCard
        }
        // 图例
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            COMPILE_SEGMENTS.forEachIndexed { i, name ->
                Box(Modifier.size(8.dp).clip(RoundedCornerShape(2.dp)).background(colors[i]))
                Text(name, style = Soul.type.micro)
            }
        }
        groupByTurn(list).forEach { turn ->
            val anchor = turn.first().anchorSeq
            Text(anchor?.let { "回合 · 从第 $it 帧起" } ?: "回合", style = Soul.type.caption.copy(color = p.textPrimary), modifier = Modifier.padding(top = 6.dp))
            turn.forEach { m -> StepRow(m, colors) }
        }
    }
}

@Composable
private fun StepRow(m: CompileManifestView, colors: List<Color>) {
    val p = Soul.palette
    val segs = compileSegments(m)
    val fr = compileFractions(segs, m.budget.toLong())
    Column(Modifier.fillMaxWidth().testTag("compile_step_${m.manifestId}"), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("第 ${m.step} 步", style = Soul.type.micro.copy(color = p.textPrimary))
            Text("${m.model} · ${compactTokens(m.total)} / ${compactTokens(m.budget)}", style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace), modifier = Modifier.weight(1f))
            if (m.prefixStable) {
                SemanticBadge("前缀稳定 ${(m.prefixMatchRatio * 100).toInt()}%", p.ok)
            } else {
                SemanticBadge("前缀断开：" + (m.breakReason?.let { cacheBreakLabel(it) } ?: "原因不明"), p.warn, modifier = Modifier.testTag("compile_break_${m.manifestId}"))
            }
        }
        Row(Modifier.fillMaxWidth().height(6.dp).clip(RoundedCornerShape(3.dp)).background(p.surface3)) {
            fr.forEachIndexed { i, f -> if (f > 0f) Box(Modifier.weight(f).height(6.dp).background(colors[i])) }
            val rest = 1f - fr.sum()
            if (rest > 0.001f) Box(Modifier.weight(rest).height(6.dp))
        }
        val extra = buildList {
            add("缓存读 ${compactTokens(m.cacheReadTokens)} · 写 ${compactTokens(m.cacheWriteTokens)}")
            if (m.trimmedRounds > 0u || m.trimmedMaterials > 0u) add("裁掉 ${m.trimmedRounds} 轮、${m.trimmedMaterials} 份材料")
            if (m.stepMaskedResults > 0u) add("遮蔽 ${m.stepMaskedResults} 条，省 ${compactTokens(m.stepMaskSavedTokens)}")
        }
        Text(extra.joinToString(" · "), style = Soul.type.micro)
    }
}
