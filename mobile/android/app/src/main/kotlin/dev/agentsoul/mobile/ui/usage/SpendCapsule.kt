package dev.agentsoul.mobile.ui.usage

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.AgentSoulApp
import dev.agentsoul.mobile.core.SpendSummary
import dev.agentsoul.mobile.core.UsageTotals
import dev.agentsoul.mobile.engine.EngineEvent
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.chipShape
import dev.agentsoul.mobile.ui.theme.mix
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** 胶囊上的一句话：有币种写钱，没有价目或混了币种写 token 数。 */
internal fun spendText(s: SpendSummary): String {
    val cur = s.currency
    fun part(t: UsageTotals): String {
        val cost = t.cost
        return if (cur != null && cost != null) fmtMoney(cost, cur) else fmtTokens(t.tokens()) + " token"
    }
    return "今天 ${part(s.today)} · 本月 ${part(s.month)}"
}

/**
 * 花费胶囊（完整性审计 E33）：「今天 ¥x · 本月 ¥y」。点一下进用量页。
 * 进页面时读一次 `spendSummary()`，之后每个回合结束再读一次。读不到就一直显示上一次的数，不报错：它只是个摘要。
 * 设置页「用量与花费」入口上先用着，以后对话页顶栏也放它，参数别改。
 */
@Composable
fun SpendCapsule(modifier: Modifier = Modifier, onClick: () -> Unit) {
    val app = LocalContext.current.applicationContext as? AgentSoulApp
    val summary by produceState<SpendSummary?>(initialValue = null, app) {
        val holder = app?.engineHolder ?: return@produceState
        suspend fun load() {
            try {
                value = withContext(Dispatchers.IO) { holder.engine().spendSummary() }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                // 读不到就保持原样
            }
        }
        load()
        // 引擎重开（换了数据根）：用量跟着数据根走，重读一次
        launch { holder.generation.drop(1).collect { load() } }
        holder.events.events.collect { if (it is EngineEvent.TurnFinished) load() }
    }
    val p = Soul.palette
    val shape = p.chipShape()
    Box(
        modifier
            .heightIn(min = 32.dp)
            .clip(shape)
            .background(mix(p.surface2, p.accentPrimary, if (p.isLight) 0.10f else 0.16f), shape)
            .border(p.borderWidth.dp, p.hairline, shape)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 5.dp)
            .testTag("spend_capsule"),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            summary?.let { spendText(it) } ?: "用量读取中…",
            style = Soul.type.caption.copy(color = p.textPrimary, fontWeight = FontWeight.Medium),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}
