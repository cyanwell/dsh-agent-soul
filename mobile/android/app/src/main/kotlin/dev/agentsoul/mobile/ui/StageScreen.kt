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
import dev.agentsoul.mobile.ui.stage.AffectiveState
import dev.agentsoul.mobile.ui.stage.SoulStage
import dev.agentsoul.mobile.ui.stage.StageMood
import dev.agentsoul.mobile.ui.stage.StageWhisperBubble
import dev.agentsoul.mobile.ui.stage.rememberStageWhisperState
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
        pullEmotion(e)
    }

    // —— 情绪（K-21，FFI 21 §1.21 B）：底色和「性格」 ——

    private val _emotion = MutableStateFlow<dev.agentsoul.mobile.core.EmotionStateView?>(null)
    val emotion: StateFlow<dev.agentsoul.mobile.core.EmotionStateView?> = _emotion.asStateFlow()
    private val _presets = MutableStateFlow<List<dev.agentsoul.mobile.core.EmotionPresetInfo>>(emptyList())
    val presets: StateFlow<List<dev.agentsoul.mobile.core.EmotionPresetInfo>> = _presets.asStateFlow()

    /** 打开灵境页、回到前台时拉一次（不轮询）；顺手更新舞台底色。 */
    private fun pullEmotion(e: dev.agentsoul.mobile.core.SoulEngine) {
        val s = e.emotionState()
        _emotion.value = s
        _presets.value = e.emotionPresets()
        StageMood.setEmotion(dev.agentsoul.mobile.ui.stage.EmotionTint(s.valence.toFloat(), s.arousal.toFloat(), s.dominant))
    }

    /** 换「性格」：立即生效，当场再拉一次。 */
    fun setPreset(code: String) = io { e ->
        e.setEmotionPreset(code)
        pullEmotion(e)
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
        val emotion by vm.emotion.collectAsStateWithLifecycle()
        val presets by vm.presets.collectAsStateWithLifecycle()
        emotion?.let { e -> PersonalityCard(e, presets) { vm.setPreset(it) } }
    }
}

/**
 * 舞台：单图微动立绘（`ui/stage/SoulStage.kt`），动效档换算成电脑端的 motion_scale（1 / 0.35 / 0）。
 * 上方叠一个轻语气泡（`ui/stage/StageWhisper.kt`），点按和情绪指令的轻语都显示在这里，所有用 StageSlot 的地方都带。
 */
@Composable
fun StageSlot(modifier: Modifier, palette: SoulPalette) {
    val whisper = rememberStageWhisperState()
    Box(
        modifier
            .clip(palette.cardShape())
            .background(mix(palette.surface1, palette.accentPrimary, 0.04f))
            .testTag("stage_slot"),
        contentAlignment = Alignment.Center,
    ) {
        if (palette.id == dev.agentsoul.mobile.ui.theme.SoulThemeId.IonTide) {
            val prefs by dev.agentsoul.mobile.ui.theme.ThemePrefs.get(
                androidx.compose.ui.platform.LocalContext.current,
            ).state.collectAsStateWithLifecycle()
            if (dev.agentsoul.mobile.ui.theme.ThemePrefs.effectiveBackdrop(prefs)) {
                dev.agentsoul.mobile.ui.theme.IonStageSky(Modifier.fillMaxSize().testTag("ion_stage_sky"))
            }
        }
        val scale = when (LocalMotionMode.current) {
            MotionMode.Full -> 1f
            MotionMode.Reduced -> 0.35f
            MotionMode.Off -> 0f
        }
        // 静谧：动效关闭时情绪导演不发动作、调制全 0（电脑端 affective.rs set_zen_mode）
        LaunchedEffect(scale) { StageMood.setZen(scale == 0f) }
        SoulStage(Modifier.fillMaxSize(), themeId = palette.id.slug, motionScale = scale, onWhisper = { text, holdMs -> whisper.show(text, holdMs) })
        StageWhisperBubble(whisper, Modifier.align(Alignment.TopCenter).padding(top = 12.dp, start = 16.dp, end = 16.dp))
    }
}

@Composable
private fun Telemetry(t: StageTelemetry, doctor: DoctorReport?) {
    val p = Soul.palette
    val s = t.status
    // 情绪导演的当前状态（D16，电脑端 affective.rs AffectiveState::label_zh）
    val mood by StageMood.state.collectAsStateWithLifecycle()
    SoulCard(Modifier.fillMaxWidth().testTag("stage_telemetry"), accentBar = if (s.readOnly != null) p.err else p.accentPrimary) {
        CardTitle("灵魂遥测")
        Reading("Core", "在线 · v${t.coreVersion}", p.ok)
        Reading(
            "模型",
            if (s.llm.ready) "${s.llm.provider} / ${s.llm.model}" else "还不能对话：${s.llm.reason ?: "没配好"}",
            if (s.llm.ready) p.ok else p.warn,
        )
        Reading("情绪", mood.labelZh, moodColor(mood, p))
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

/** 情绪读数的点色：待机灰，思索 / 专注 / 诉说用强调色，欣喜绿，温情印红，待拍板黄。 */
private fun moodColor(m: AffectiveState, p: SoulPalette): Color = when (m) {
    AffectiveState.Idle -> p.textMuted
    AffectiveState.Reasoning -> p.accentSecondary
    AffectiveState.ToolWorking -> p.info
    AffectiveState.Speaking -> p.accentPrimary
    AffectiveState.Success -> p.ok
    AffectiveState.Affection -> p.sealRed
    AffectiveState.NeedsApproval -> p.warn
}

@Composable
private fun Reading(label: String, value: String, color: Color) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
        Dot(color)
        Text(label, style = Soul.type.caption, modifier = Modifier.weight(0.38f))
        Text(value, style = Soul.type.body, modifier = Modifier.weight(0.62f))
    }
}

/** 性格（K-21 的气质预设，FFI 21 §1.21 B）：五档，文字由内核给；上面一行是当前情绪。测试标签 stage_personality、stage_preset_<code>。 */
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
private fun PersonalityCard(e: dev.agentsoul.mobile.core.EmotionStateView, presets: List<dev.agentsoul.mobile.core.EmotionPresetInfo>, onPick: (String) -> Unit) {
    val p = Soul.palette
    SoulCard(Modifier.fillMaxWidth().testTag("stage_personality")) {
        CardTitle("性格")
        Text(
            "现在：${e.dominantLabel} · 愉悦 ${"%.2f".format(java.util.Locale.ROOT, e.valence)} · 激活 ${"%.2f".format(java.util.Locale.ROOT, e.arousal)}",
            style = Soul.type.caption,
        )
        androidx.compose.foundation.layout.FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s), verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
            presets.forEach { pr ->
                dev.agentsoul.mobile.ui.components.SoulChip(pr.label, selected = pr.current, onClick = { onPick(pr.code) }, modifier = Modifier.testTag("stage_preset_${pr.code}"))
            }
        }
        presets.firstOrNull { it.current }?.let { Text(it.description, style = Soul.type.micro) }
        Text("性格决定它的情绪起伏多快、多明显；灵境的笑意和红晕会带上一点当前情绪的底色。", style = Soul.type.micro.copy(color = p.textMuted))
    }
}