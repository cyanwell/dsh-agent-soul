package dev.agentsoul.mobile.ui

import android.app.Application
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.core.SessionFilter
import dev.agentsoul.mobile.core.VitalsView
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.Dot
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.harness.LungBar
import dev.agentsoul.mobile.ui.harness.compactTokens
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlin.math.roundToInt

class VitalsVm(app: Application) : EngineVm(app) {
    private val _v = MutableStateFlow<VitalsView?>(null)
    val vitals: StateFlow<VitalsView?> = _v.asStateFlow()

    /** 最近会话的编译清单（FFI 20 §1.20 D），最新的在前；读不到给空。 */
    private val _manifests = MutableStateFlow<List<dev.agentsoul.mobile.core.CompileManifestView>>(emptyList())
    val manifests: StateFlow<List<dev.agentsoul.mobile.core.CompileManifestView>> = _manifests.asStateFlow()

    /** 取一次（不轮询）。带上最近更新的那个活动会话，好显示它的水位。 */
    fun refresh() = io { e ->
        val sid = e.listSessions(SessionFilter(archived = false)).maxByOrNull { it.updatedAt }?.sessionId
        _v.value = e.vitals(sid)
        _manifests.value = sid?.let { s ->
            try {
                e.compileManifests(s, 20u)
            } catch (x: dev.agentsoul.mobile.core.SoulException) {
                emptyList()
            }
        } ?: emptyList()
    }
}

/**
 * 体征（电脑端「体征与多宿主监测台」vital_panel.rs 里手机适用的部分，UI-CONTRACT §1.12 的 VitalsView）：
 * 引擎运行时长、会话和回合、最近会话的水位、换气设置摘要、本进程的压缩和熔断次数、自主、最近一次体检。
 * 电脑端的「5 大宿主全景」不适用。
 */
@Composable
fun VitalsScreen(vm: VitalsVm = viewModel()) {
    val v by vm.vitals.collectAsStateWithLifecycle()
    val manifests by vm.manifests.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { vm.refresh() }
    val p = Soul.palette
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(SoulSpacing.gutter).testTag("vitals_page"),
        verticalArrangement = Arrangement.spacedBy(SoulSpacing.gutter),
    ) {
        ErrorLine(err) { vm.dismissError() }
        OutlinedButton(onClick = { vm.refresh() }) { Text("刷新") }
        val x = v ?: return@Column
        SoulCard(Modifier.fillMaxWidth()) {
            CardTitle("引擎")
            Line("运行时长", duration(x.uptimeSecs), p.ok)
            Line("会话", "${x.sessions} 个活动 · ${x.archivedSessions} 个归档", p.accentSecondary)
            Line("正在跑的回合", "${x.activeTurns}", if (x.activeTurns > 0u) p.ok else p.textMuted)
            Line("自主思考", if (x.autonomyEnabled) "已打开" else "关闭", if (x.autonomyEnabled) p.ok else p.textMuted)
        }
        x.context?.let { c ->
            SoulCard(Modifier.fillMaxWidth()) {
                CardTitle("最近会话的肺活量")
                // 这里只看，不放换气按钮（按钮在对话页）
                LungBar(c, compacting = false, busy = true, onCompact = {})
                Text("估算 ${compactTokens(c.estimatedTokens)} / 窗口 ${compactTokens(c.windowTokens)} · 每步预算 ${compactTokens(c.budgetTokens)}", style = Soul.type.caption)
            }
        }
        // 这一步的上下文怎么拼的（K-05，FFI 20 §1.20 D）
        dev.agentsoul.mobile.ui.harness.CompileManifestCard(manifests)
        SoulCard(Modifier.fillMaxWidth().testTag("vitals_huanqi")) {
            CardTitle("换气与熔断（本次打开以来）")
            Line("自动压缩", "${x.autoCompactions} 次", p.accentPrimary)
            Line("手动换气", "${x.manualCompactions} 次", p.accentSecondary)
            Line("过程熔断", "${x.guardBreaks} 次", if (x.guardBreaks > 0uL) p.warn else p.textMuted)
            val h = x.huanqi
            Text(
                "设置：自动换气 ${onOff(h.autoCompact)} · 工具结果折叠 ${onOff(h.turnFold)} · 过程熔断 ${onOff(h.processGuard)} · " +
                    "触发线 ${(h.compactWatermark * 100).roundToInt()}% · 上限 ${compactTokens(h.contextMaxTokens)}",
                style = Soul.type.caption,
            )
        }
        SoulCard(Modifier.fillMaxWidth()) {
            CardTitle("最近一次体检")
            if (x.lastDoctorAt == null) {
                Text("还没体检过。到「记忆 → 体检」跑一次。", style = Soul.type.caption)
            } else {
                Line("时间", x.lastDoctorAt ?: "", p.textMuted)
                Line("结果", "error ${x.doctorFailed} · warn ${x.doctorWarned} · 跳过 ${x.doctorPending}", if (x.doctorFailed > 0u) p.err else if (x.doctorWarned > 0u) p.warn else p.ok)
            }
        }
    }
}

private fun onOff(b: Boolean) = if (b) "开" else "关"

private fun duration(secs: ULong): String {
    val s = secs.toLong()
    return when {
        s < 60 -> "$s 秒"
        s < 3600 -> "${s / 60} 分钟"
        s < 86400 -> "${s / 3600} 小时 ${s % 3600 / 60} 分"
        else -> "${s / 86400} 天 ${s % 86400 / 3600} 小时"
    }
}

@Composable
private fun Line(label: String, value: String, color: Color) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
        Dot(color)
        Text(label, style = Soul.type.caption, modifier = Modifier.weight(0.38f))
        Text(value, style = Soul.type.body, modifier = Modifier.weight(0.62f))
    }
}
