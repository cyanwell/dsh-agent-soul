package dev.agentsoul.mobile.ui

import android.app.Application
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.core.CheckStatus
import dev.agentsoul.mobile.core.DoctorReport
import dev.agentsoul.mobile.core.EngineStatus
import dev.agentsoul.mobile.core.SessionFilter
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.Dot
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.stage.SoulStage
import dev.agentsoul.mobile.ui.theme.LocalMotionMode
import dev.agentsoul.mobile.ui.theme.MotionMode
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulPalette
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import dev.agentsoul.mobile.ui.theme.cardShape
import dev.agentsoul.mobile.ui.theme.mix
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** 灵境页的遥测数据（对应电脑端灵境的状态读数，main.rs:7631-7744；只取手机引擎有的）。 */
data class StageTelemetry(
    val status: EngineStatus,
    val sessions: Int,
    val archived: Int,
    val coreVersion: String,
)

class StageVm(app: Application) : EngineVm(app) {
    private val _t = MutableStateFlow<StageTelemetry?>(null)
    val telemetry: StateFlow<StageTelemetry?> = _t.asStateFlow()
    val lastDoctor: StateFlow<DoctorReport?> = holder.events.lastDoctor

    fun refresh() = io { e ->
        _t.value = StageTelemetry(
            status = e.status(),
            sessions = e.listSessions(SessionFilter(archived = false)).size,
            archived = e.listSessions(SessionFilter(archived = true)).size,
            coreVersion = e.info().coreVersion,
        )
    }
}

/**
 * 灵境：上面是舞台（主会话在 ui/stage 目录下提供 `SoulStage(modifier, palette)`，合并时接到 [StageSlot]），
 * 下面是遥测卡。
 */
@Composable
fun StageScreen(vm: StageVm = viewModel()) {
    val t by vm.telemetry.collectAsStateWithLifecycle()
    val doctor by vm.lastDoctor.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { vm.refresh() }
    val p = Soul.palette
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(SoulSpacing.pageMargin),
        verticalArrangement = Arrangement.spacedBy(SoulSpacing.gutter),
    ) {
        // 舞台高度：竖屏按 3:4，但不超过可视高度的 60%（横屏时屏高只有 400 多 dp，原来 520dp 比屏幕还高，
        // 人物只露一截、一滑就从头跳到脚）。用屏幕尺寸算，不用 BoxWithConstraints，免得碰上固有尺寸测量的问题。
        val cfg = androidx.compose.ui.platform.LocalConfiguration.current
        val stageH = minOf((cfg.screenWidthDp - 32) * 4f / 3f, cfg.screenHeightDp * 0.6f, 520f).coerceAtLeast(160f)
        StageSlot(Modifier.fillMaxWidth().height(stageH.dp), p)
        ErrorLine(err) { vm.dismissError() }
        t?.let { tel -> Telemetry(tel, doctor) }
    }
}

/** 舞台：单图微动立绘（`ui/stage/SoulStage.kt`），动效档换算成电脑端的 motion_scale（1 / 0.35 / 0）。 */
@Composable
fun StageSlot(modifier: Modifier, palette: SoulPalette) {
    Box(
        modifier
            .clip(palette.cardShape())
            .background(mix(palette.surface1, palette.accentPrimary, 0.04f))
            .testTag("stage_slot"),
        contentAlignment = Alignment.Center,
    ) {
        val scale = when (LocalMotionMode.current) {
            MotionMode.Full -> 1f
            MotionMode.Reduced -> 0.35f
            MotionMode.Off -> 0f
        }
        SoulStage(Modifier.fillMaxSize(), themeId = palette.id.slug, motionScale = scale)
    }
}

@Composable
private fun Telemetry(t: StageTelemetry, doctor: DoctorReport?) {
    val p = Soul.palette
    val s = t.status
    SoulCard(Modifier.fillMaxWidth().testTag("stage_telemetry"), accentBar = if (s.readOnly != null) p.err else p.accentPrimary) {
        CardTitle("灵魂遥测")
        Reading("Core", "在线 · v${t.coreVersion}", p.ok)
        Reading(
            "模型",
            if (s.llm.ready) "${s.llm.provider} / ${s.llm.model}" else "还不能对话：${s.llm.reason ?: "没配好"}",
            if (s.llm.ready) p.ok else p.warn,
        )
        Reading("会话", "${t.sessions} 个活动" + (if (t.archived > 0) " · ${t.archived} 个归档" else ""), p.accentSecondary)
        Reading("正在跑的回合", "${s.activeTurns}" + (if (s.pendingResolutions > 0u) " · 待续跑 ${s.pendingResolutions}" else ""), if (s.activeTurns > 0u) p.ok else p.textMuted)
        Reading(s.ledgerName, "${s.ledgerRows} 行" + (s.currentLead?.let { " · 主导 #${it.rowId}" } ?: ""), p.accentHighlight)
        Reading("收件箱", if (s.unreadInbox > 0u) "${s.unreadInbox} 条未读" else "没有未读", if (s.unreadInbox > 0u) p.warn else p.textMuted)
        doctor?.let { d ->
            Reading(
                "体检",
                "ok ${d.counts.ok} / warn ${d.counts.warn} / error ${d.counts.error}（${d.at}）",
                when (d.overall) {
                    CheckStatus.OK -> p.ok
                    CheckStatus.WARN -> p.warn
                    CheckStatus.ERROR -> p.err
                    else -> p.textMuted
                },
            )
        }
        s.readOnly?.let { Reading("只读", "${it.code}：${it.reason}", p.err) }
    }
}

@Composable
private fun Reading(label: String, value: String, color: Color) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
        Dot(color)
        Text(label, style = Soul.type.caption, modifier = Modifier.weight(0.38f))
        Text(value, style = Soul.type.body, modifier = Modifier.weight(0.62f))
    }
}
