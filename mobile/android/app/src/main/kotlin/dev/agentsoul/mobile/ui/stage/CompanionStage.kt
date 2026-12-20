package dev.agentsoul.mobile.ui.stage

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Matrix
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.agentsoul.mobile.ui.StageSlot
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.components.SoulIcons
import dev.agentsoul.mobile.ui.theme.MotionChannel
import dev.agentsoul.mobile.ui.theme.MotionMode
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulPalette
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import dev.agentsoul.mobile.ui.theme.SoulSpring
import dev.agentsoul.mobile.ui.theme.badgeShape
import dev.agentsoul.mobile.ui.theme.cardShape
import dev.agentsoul.mobile.ui.theme.chipShape
import dev.agentsoul.mobile.ui.theme.mix
import dev.agentsoul.mobile.ui.theme.motionPulse
import dev.agentsoul.mobile.ui.theme.motionSpec
import dev.agentsoul.mobile.ui.theme.motionTween
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong
import kotlin.math.roundToInt

/**
 * 对话页伴随灵境（D17）：对话页消息列表上方的一条，收起 / 展开 / 全屏三种形态。
 *
 * 对应电脑端（v2.6.1，native/agent-soul-desktop/src）：
 * - 对话右翼的陪伴舞台 `workspace/mod.rs:3454-3594`：宽屏时中栏右侧约 30% 宽的无框落地舞台，Ctrl+\ 收起；
 *   `workspace/mod.rs:3224-3226` 的 `companion_pip_expanded` 记右翼开没开，默认开（`workspace/mod.rs:843`）。
 * - 右翼里画的检查器舞台 `workspace/right_inspector.rs:1102-1450`：演员三级渲染 1180-1246、语音播报光丝 1248-1264、
 *   底部悬停微控条（试声 / 悬浮 / 摸头）1266-1410、点立绘互动 1412-1449。
 * - 轻语：导演指令带的轻语以静默气泡显示 4.4 秒（`main.rs:8213-8222`），回复轻语 5.2 秒（`main.rs:8251-8255`），
 *   文字按 `workspace/mod.rs:225-252` 清洗（见 [CompanionPolicy.cleanWhisper]）。
 * - 推镜：灵境 ↔ 对话右翼的共享坐标镜头推移（`main.rs:525-750`、`main.rs:2032-2060`）：HERO_MORPH 弹簧；
 *   Reduced 几何直接到位、只留 90ms 淡入；Off 瞬切。这里展开 / 收起用同一套规则（[motionSpec] + [SoulSpring.HeroMorph]）。
 * - `workspace/mod.rs:170-223` 的 `detect_reply_emotion_motion`（按回复关键词挑动作）在电脑端已是
 *   `#[allow(dead_code)]` 的「向后兼容工具函数」；情绪统一由 [StageMood]（D16）给，这里只读，不搬这个函数。
 *
 * 三种形态：
 * - **收起（默认）**：一行 48dp。左边圆形头像（立绘上部的头脸，静态）、当前情绪（[AffectiveState.labelZh]）、
 *   最近一句轻语（单行省略，6～8 秒后淡出），右边「展开」「全屏」。点这一行的空白处也是展开。
 * - **展开**：小舞台，高约 200dp、不超过屏高 30%，画 [SoulStage]（动效档换算同 StageSlot，Off 只画静态立绘）。
 *   推镜到上半身（[CompanionPolicy.BUST_ZOOM]）。情绪徽章在左上，「收起」「全屏」在右上（和收起时差不多同一位置，
 *   来回点不用找），轻语在底部，播报（[AffectiveState.Speaking]）时顶上有一道光丝。
 * - **全屏**：Material3 底部弹层里放完整的 [StageSlot]（以后自带轻语气泡和点按互动），「收起」或下滑关掉。
 *
 * 和电脑端有意不同的地方：
 * - 位置：手机竖屏放不下右翼，改成消息列表上方一条，默认收起（电脑端默认展开）。
 * - 构图：电脑端右翼画全身；手机小舞台只有约 200dp，改成半身（理由见 [CompanionPolicy.BUST_ZOOM]）。
 *   小舞台也不铺主题背景大图（电脑端 right_inspector.rs:1121-1178 会铺）：对话页底下已经有主题背景，再铺一层太花，
 *   和灵境页 StageSlot 一样只用淡淡的强调色底。
 * - 控件：电脑端悬停才出现的底部微控条（试声 / 悬浮 / 摸头）手机上没有悬停，改成常驻的「展开 / 收起」「全屏」两个按钮；
 *   「全屏」对应电脑端的「悬浮」。摸头和点立绘互动在 StageSlot 里（D08），全屏弹层里能用；试声属于「提示与语音」，这里不放。
 * - 口型：电脑端按 TTS / 流式正文能量驱动口型（`main.rs:8206-8209`）。手机上鲸歌主题走 MicroRig，有口型（StageRig.kt 的
 *   StageLipSync）；其余主题是单图、没有嘴部图层，都另外用播报光丝（照 right_inspector.rs:1248-1264）和头像描边呼吸来表示「正在说」。
 * - 轻语：朗读时、全屏弹层开着时这一行不冒导演的轻语（后者由弹层里 StageSlot 的气泡说，免得同一句出现两次）；
 *   展开的小舞台上点按出的轻语也进这一行。
 * - 视线：电脑端打字时眼睛也追着鼠标（right_inspector.rs:1111-1119）；手机没有悬停，沿用 SoulStage 的长按跟手。
 * - 键盘：电脑端没有软键盘。手机上键盘弹出时展开态临时收成一行（偏好不改，收起键盘后恢复）；
 *   剩下的高度不够时整条先藏起来（[CompanionPolicy.form]），保证输入框不被挤没。收起态点「展开」会先收键盘。
 *
 * 开关：「外观 → 对话页显示伴随灵境」（[StagePrefs]，[CompanionSettingCard]），关掉时这里什么都不画。
 * testTag：整条 `companion_stage`，展开按钮 `companion_toggle`，全屏按钮 `companion_fullscreen`；
 * 另有 `companion_mood`、`companion_whisper`、`companion_avatar`、`companion_expanded`、`companion_sheet`、`companion_sheet_close`。
 */
@Composable
fun CompanionStage(modifier: Modifier = Modifier) {
    val ctx = LocalContext.current
    val store = remember(ctx) { StagePrefs.get(ctx) }
    val prefs by store.state.collectAsStateWithLifecycle()
    if (!prefs.companionInChat) return

    val p = Soul.palette
    val motion = Soul.motion
    // 静谧跟着动效档走（同灵境页 StageSlot）：对话页是导演最忙的地方，不能等进了灵境页才同步
    LaunchedEffect(motion) { StageMood.setZen(motion == MotionMode.Off) }
    val mood by StageMood.state.collectAsStateWithLifecycle()
    val screenH = LocalConfiguration.current.screenHeightDp
    val density = LocalDensity.current
    val ime = WindowInsets.ime
    val expandedPref = prefs.companionExpanded
    // 键盘动画每帧都在变：只在「形态」真的变了时才重组
    val form by remember(ime, density, screenH, expandedPref) {
        derivedStateOf { CompanionPolicy.form(expandedPref, with(density) { ime.getBottom(density).toDp().value }, screenH) }
    }
    val imeUp by remember(ime, density) { derivedStateOf { ime.getBottom(density) > 0 } }
    val keyboard = LocalSoftwareKeyboardController.current
    val focus = LocalFocusManager.current
    val onToggle: () -> Unit = {
        if (form == CompanionForm.Expanded) {
            store.setCompanionExpanded(false)
        } else {
            // 键盘开着时点「展开」：先收键盘（键盘收下去以后小舞台才放得下）
            if (imeUp) {
                keyboard?.hide()
                focus.clearFocus()
            }
            store.setCompanionExpanded(true)
        }
    }

    var full by rememberSaveable { mutableStateOf(false) }

    // 轻语：只收导演指令里非空的那句；每句单独计时，新的一句顶掉旧的（同 ToastHost 的写法）
    var whisper by remember { mutableStateOf<CompanionWhisper?>(null) }
    var whisperOn by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        StageMood.cues.collect { cue ->
            // 朗读时不冒（电脑端导演轻语、回复轻语只在没有语音播放时显示，main.rs:8218-8221、8251-8255）；
            // 全屏弹层开着时由弹层里 StageSlot 的气泡说，这一行不重复同一句
            if (StageMood.ttsSpeaking.value || full) return@collect
            whisper = CompanionPolicy.nextWhisper(whisper, cue)
        }
    }
    LaunchedEffect(whisper?.seq) {
        val w = whisper ?: return@LaunchedEffect
        whisperOn = true
        delay(CompanionPolicy.whisperHoldMs(w.text))
        whisperOn = false
    }
    // 打开全屏时把这一行正在显示的收掉，关上以后也不再冒出旧的那句
    LaunchedEffect(full) { if (full) whisperOn = false }
    // 展开的小舞台上点按出的轻语：seq 用负数，和导演指令的 seq 错开
    val tapSeq = remember { AtomicLong(-1L) }
    val onTapWhisper: (String) -> Unit = { text ->
        CompanionPolicy.tapWhisper(tapSeq.getAndDecrement(), text)?.let { whisper = it }
    }

    val themeId = p.id.slug
    val shape = p.cardShape()
    val geo = motionSpec<IntSize>(motion, SoulSpring.HeroMorph, MotionChannel.Spatial)
    val fade = motionSpec<Float>(motion, SoulSpring.HeroMorph, MotionChannel.OpacityOrColor)

    AnimatedVisibility(
        visible = form != CompanionForm.Hidden,
        modifier = modifier.fillMaxWidth(),
        enter = expandVertically(geo) + fadeIn(fade),
        exit = shrinkVertically(geo) + fadeOut(fade),
    ) {
        AnimatedContent(
            targetState = form == CompanionForm.Expanded,
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = SoulSpacing.gutter, vertical = SoulSpacing.xs)
                .clip(shape)
                .background(mix(p.surface1, p.accentPrimary, 0.04f))
                .border(p.borderWidth.dp, p.hairline, shape)
                .testTag("companion_stage"),
            transitionSpec = { fadeIn(fade) togetherWith fadeOut(fade) using SizeTransform(clip = true) { _, _ -> geo } },
            contentAlignment = Alignment.TopCenter,
            label = "companion",
        ) { open ->
            if (open) {
                CompanionExpanded(
                    themeId = themeId,
                    heightDp = CompanionPolicy.expandedHeightDp(screenH),
                    // 全屏弹层盖着时，后面这个小舞台停在静止姿态（看不见，不必和弹层里的舞台一起逐帧画）
                    motionScale = if (full) 0f else CompanionPolicy.motionScale(motion),
                    mood = mood,
                    whisper = whisper,
                    whisperOn = whisperOn && !full,
                    onToggle = onToggle,
                    onFullscreen = { full = true },
                    onTapWhisper = onTapWhisper,
                )
            } else {
                CompanionCollapsed(
                    themeId = themeId,
                    mood = mood,
                    whisper = whisper,
                    whisperOn = whisperOn && !full,
                    canExpand = CompanionPolicy.canExpand(screenH),
                    onToggle = onToggle,
                    onFullscreen = { full = true },
                )
            }
        }
    }

    if (full) CompanionFullSheet(mood, onClose = { full = false })
}

/** 收起：一行（头像、情绪、轻语、展开、全屏）。 */
@Composable
private fun CompanionCollapsed(
    themeId: String,
    mood: AffectiveState,
    whisper: CompanionWhisper?,
    whisperOn: Boolean,
    canExpand: Boolean,
    onToggle: () -> Unit,
    onFullscreen: () -> Unit,
) {
    Row(
        Modifier
            .fillMaxWidth()
            .height(CompanionPolicy.COLLAPSED_HEIGHT_DP.dp)
            .clickable(enabled = canExpand, onClickLabel = "展开灵境", role = Role.Button, onClick = onToggle)
            .padding(start = SoulSpacing.s),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        CompanionAvatar(themeId, mood, Modifier.size(AVATAR_DP.dp))
        Spacer(Modifier.width(SoulSpacing.m))
        CompanionMoodBadge(mood)
        Spacer(Modifier.width(SoulSpacing.m))
        Box(Modifier.weight(1f)) { CompanionWhisperText(whisper, whisperOn, maxLines = 1) }
        CompanionIconButton(SoulIcons.ChevronDown, "展开灵境", "companion_toggle", onToggle, enabled = canExpand)
        CompanionIconButton(FullscreenIcon, "全屏灵境", "companion_fullscreen", onFullscreen)
    }
}

/** 展开：半身小舞台，情绪左上、按钮右上、轻语底部，播报时顶上一道光丝。 */
@Composable
private fun CompanionExpanded(
    themeId: String,
    heightDp: Float,
    motionScale: Float,
    mood: AffectiveState,
    whisper: CompanionWhisper?,
    whisperOn: Boolean,
    onToggle: () -> Unit,
    onFullscreen: () -> Unit,
    onTapWhisper: (String) -> Unit,
) {
    Box(Modifier.fillMaxWidth().height(heightDp.dp).testTag("companion_expanded")) {
        if (themeId == dev.agentsoul.mobile.ui.theme.SoulThemeId.IonTide.slug) {
            dev.agentsoul.mobile.ui.theme.IonStageSky(Modifier.fillMaxSize())
        }
        // 点按出的轻语进底部那条（导演指令的轻语伴随条自己收，舞台这里不再往外交，免得重复）
        SoulStage(
            Modifier.fillMaxSize().bustFraming(CompanionPolicy.BUST_ZOOM),
            themeId = themeId,
            motionScale = motionScale,
            onWhisper = { text, _ -> onTapWhisper(text) },
            cueWhispers = false,
        )
        if (mood == AffectiveState.Speaking) CompanionSpeakingStrip(Modifier.align(Alignment.TopCenter))
        CompanionMoodBadge(mood, Modifier.align(Alignment.TopStart).padding(SoulSpacing.m), glass = true)
        Row(Modifier.align(Alignment.TopEnd)) {
            CompanionIconButton(SoulIcons.ChevronDown, "收起灵境", "companion_toggle", onToggle, glass = true, flipped = true)
            CompanionIconButton(FullscreenIcon, "全屏灵境", "companion_fullscreen", onFullscreen, glass = true)
        }
        CompanionWhisperText(
            whisper,
            whisperOn,
            maxLines = 2,
            pill = true,
            modifier = Modifier.align(Alignment.BottomCenter).padding(horizontal = SoulSpacing.gutter, vertical = SoulSpacing.m),
        )
    }
}

/** 全屏：底部弹层里放完整的灵境舞台（[StageSlot]）。 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CompanionFullSheet(mood: AffectiveState, onClose: () -> Unit) {
    val p = Soul.palette
    val motion = Soul.motion
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    val cfg = LocalConfiguration.current
    val stageH = CompanionPolicy.sheetStageHeightDp(cfg.screenWidthDp, cfg.screenHeightDp)
    ModalBottomSheet(onDismissRequest = onClose, sheetState = sheet, containerColor = p.surface1) {
        Column(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = SoulSpacing.pageMargin)
                .padding(bottom = SoulSpacing.l)
                .testTag("companion_sheet"),
            verticalArrangement = Arrangement.spacedBy(SoulSpacing.gutter),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
                Text("灵境", style = Soul.type.title)
                SemanticBadge(mood.labelZh, companionTint(mood, p))
                Spacer(Modifier.weight(1f))
                TextButton(
                    onClick = {
                        // 走弹层自己的下滑收起；动效关闭时直接撤掉
                        if (motion == MotionMode.Off) onClose() else scope.launch { sheet.hide() }.invokeOnCompletion { onClose() }
                    },
                    modifier = Modifier.testTag("companion_sheet_close"),
                ) { Text("收起") }
            }
            StageSlot(Modifier.fillMaxWidth().height(stageH.dp), p)
        }
    }
}

/**
 * 外观页里的开关「对话页显示伴随灵境」（默认开）。写成一个组件放在这里，外观页只加一行调用，方便和别的分支合并。
 */
@Composable
fun CompanionSettingCard(modifier: Modifier = Modifier) {
    val ctx = LocalContext.current
    val store = remember(ctx) { StagePrefs.get(ctx) }
    val prefs by store.state.collectAsStateWithLifecycle()
    SoulCard(modifier.fillMaxWidth()) {
        CardTitle("对话页显示伴随灵境") {
            Switch(checked = prefs.companionInChat, onCheckedChange = { store.setCompanionInChat(it) }, modifier = Modifier.testTag("appearance_companion"))
        }
        Text(
            "对话页消息上方的一条：立绘头像、当前情绪、最近一句轻语；能展开成小舞台，或点「全屏」看完整灵境。关掉只影响对话页，灵境页照常。",
            style = Soul.type.caption,
        )
    }
}

/** 圆形头像：立绘上部的头脸（静态）；描边是情绪色，播报时描边跟着呼吸。 */
@Composable
private fun CompanionAvatar(themeId: String, mood: AffectiveState, modifier: Modifier = Modifier) {
    val p = Soul.palette
    val ctx = LocalContext.current
    // 鲸歌主题台上是 MicroRig 的主立绘，头像从同一张画里裁（见 stageAvatarAssetFor）
    val asset = stageAvatarAssetFor(themeId)
    // 换主题时 asset 变了要重读；读之前先看缓存，切页回来不闪
    val img by produceState(initialValue = AVATARS[asset], asset) {
        value = AVATARS[asset] ?: withContext(Dispatchers.IO) { loadAvatar(ctx, asset) }
    }
    val tint = companionTint(mood, p)
    Box(modifier.testTag("companion_avatar")) {
        Box(Modifier.fillMaxSize().clip(CircleShape).background(p.surface2)) {
            img?.let { Image(it, contentDescription = "灵境角色头像", contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize()) }
        }
        if (mood == AffectiveState.Speaking) {
            val pulse by motionPulse(5.2f)
            // 在绘制阶段读脉冲：只重画，不重组
            Box(
                Modifier.matchParentSize().drawBehind {
                    val w = 1.6.dp.toPx()
                    drawCircle(tint.copy(alpha = 0.45f + 0.55f * pulse), radius = size.minDimension / 2f - w / 2f, style = Stroke(w))
                },
            )
        } else {
            Box(Modifier.matchParentSize().border(1.2.dp, tint.copy(alpha = 0.55f), CircleShape))
        }
    }
}

/** 当前情绪的徽章；[glass] 为 true 时垫一层玻璃底（叠在立绘上也看得清）。 */
@Composable
private fun CompanionMoodBadge(mood: AffectiveState, modifier: Modifier = Modifier, glass: Boolean = false) {
    val p = Soul.palette
    val motion = Soul.motion
    Box(if (glass) modifier.clip(p.badgeShape()).background(p.bgGlassStrong.copy(alpha = 0.82f)) else modifier) {
        Crossfade(targetState = mood, animationSpec = motionTween(motion, 180), label = "companion_mood") { m ->
            SemanticBadge(m.labelZh, companionTint(m, p), Modifier.testTag("companion_mood"))
        }
    }
}

/** 轻语：到了淡入，停一会儿淡出（淡出时还显示原来的字）。[pill] 为 true 时是叠在立绘上的玻璃条。 */
@Composable
private fun CompanionWhisperText(
    line: CompanionWhisper?,
    on: Boolean,
    maxLines: Int,
    modifier: Modifier = Modifier,
    pill: Boolean = false,
) {
    val p = Soul.palette
    val motion = Soul.motion
    AnimatedVisibility(
        visible = on && line != null,
        modifier = modifier,
        enter = fadeIn(motionTween(motion, 160)),
        exit = fadeOut(motionTween(motion, CompanionPolicy.WHISPER_FADE_MS)),
    ) {
        val base = Modifier.testTag("companion_whisper")
        Text(
            line?.text.orEmpty(),
            style = Soul.type.caption.copy(color = p.textPrimary),
            maxLines = maxLines,
            overflow = TextOverflow.Ellipsis,
            modifier = if (!pill) base else base
                .widthIn(max = 520.dp)
                .clip(p.chipShape())
                .background(p.bgGlassStrong.copy(alpha = 0.86f))
                .border(p.borderWidth.dp, p.hairline, p.chipShape())
                .padding(horizontal = SoulSpacing.gutter, vertical = SoulSpacing.s),
        )
    }
}

/** 伴随条上的小图标按钮（48dp 触控区，图标 20dp）。[glass] 为 true 时垫圆形玻璃底；[flipped] 把箭头倒过来。 */
@Composable
private fun CompanionIconButton(
    icon: ImageVector,
    description: String,
    tag: String,
    onClick: () -> Unit,
    enabled: Boolean = true,
    glass: Boolean = false,
    flipped: Boolean = false,
) {
    val p = Soul.palette
    IconButton(onClick = onClick, enabled = enabled, modifier = Modifier.testTag(tag)) {
        Box(
            if (glass) Modifier.size(34.dp).clip(CircleShape).background(p.bgGlassStrong.copy(alpha = 0.78f)) else Modifier.size(34.dp),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                icon,
                contentDescription = description,
                tint = if (enabled) p.textSecondary else p.textMuted.copy(alpha = 0.5f),
                modifier = (if (flipped) Modifier.rotate(180f) else Modifier).size(20.dp),
            )
        }
    }
}

/**
 * 播报光丝（电脑端 right_inspector.rs:1248-1264）：舞台顶上居中一道 2.2 高的强调色细条，
 * 宽度在 45%～80% 之间呼吸（motion_pulse 5.2），透明度跟着变。动效关闭时 [motionPulse] 恒定，光丝静止。
 */
@Composable
private fun CompanionSpeakingStrip(modifier: Modifier = Modifier) {
    val p = Soul.palette
    val pulse by motionPulse(5.2f)
    Box(
        modifier.fillMaxWidth().height(4.dp).drawBehind {
            val w = size.width * (0.45f + 0.35f * pulse)
            val h = 2.2.dp.toPx()
            drawRoundRect(
                color = p.accentPrimary.copy(alpha = (155f + 95f * pulse) / 255f),
                topLeft = Offset((size.width - w) / 2f, 1.5.dp.toPx() - h / 2f),
                size = Size(w, h),
                cornerRadius = CornerRadius(1.dp.toPx()),
            )
        },
    )
}

/** 情绪的点缀色（徽章、头像描边）。电脑端没有专门的情绪配色，这里按语义从主题色里取。 */
private fun companionTint(m: AffectiveState, p: SoulPalette): Color = when (m) {
    AffectiveState.Idle -> p.textMuted
    AffectiveState.Reasoning -> p.accentSecondary
    AffectiveState.ToolWorking -> p.info
    AffectiveState.Speaking -> p.accentPrimary
    AffectiveState.Success -> p.ok
    AffectiveState.Affection -> p.accentWarm
    AffectiveState.NeedsApproval -> p.warn
}

/**
 * 推镜到上半身：子布局按容器高的 [zoom] 倍量，宽度至少是自身高的 0.8 倍（立绘按高度撑满，不会因为宽度不够被缩小），
 * 水平居中、顶端对齐；多出来的部分（腿脚）由外层的 clip 裁掉。对外报告的尺寸仍是容器大小。
 * SoulStage 自己是「等比放进画布、脚底贴底」，画布比立绘宽时立绘正好撑满画布的高，所以顶端对齐 = 从头顶开始露。
 */
private fun Modifier.bustFraming(zoom: Float): Modifier = layout { measurable, constraints ->
    if (!constraints.hasBoundedWidth || !constraints.hasBoundedHeight) {
        val pl = measurable.measure(constraints)
        return@layout layout(pl.width, pl.height) { pl.place(0, 0) }
    }
    val boxW = constraints.maxWidth
    val boxH = constraints.maxHeight
    val h = (boxH * zoom).roundToInt()
    val w = maxOf(boxW, (h * 0.8f).roundToInt())
    val pl = measurable.measure(Constraints.fixed(w, h))
    layout(boxW, boxH) { pl.place((boxW - w) / 2, 0) }
}

private const val AVATAR_DP = 36

/** 头像位图的最大边长（像素）：36dp 在 4x 屏上是 144。 */
private const val AVATAR_PX = 160

/** 头像缓存（按立绘资源名；就两三张、每张不到 100KB）：换主题、切页回来不用再解一次整张立绘。 */
private val AVATARS = ConcurrentHashMap<String, ImageBitmap>()

/** 读立绘（[loadStageBitmap]，调用方放在 IO 线程），裁出头脸那一块（[CompanionPolicy.avatarCrop]），缩到最多 [AVATAR_PX] 见方。 */
private fun loadAvatar(context: Context, asset: String): ImageBitmap? {
    AVATARS[asset]?.let { return it }
    val src = loadStageBitmap(context, asset) ?: return null
    val c = CompanionPolicy.avatarCrop(asset, src.width, src.height)
    if (c.size <= 0) return null
    val k = minOf(1f, AVATAR_PX.toFloat() / c.size)
    val m = Matrix().apply { setScale(k, k) }
    val out = runCatching { Bitmap.createBitmap(src, c.x, c.y, c.size, c.size, m, true) }.getOrNull() ?: return null
    return out.asImageBitmap().also { AVATARS[asset] = it }
}

/** 「全屏」图标：四角向外。画法同 SoulIcons（24 视口、2 宽圆头描边）；只在这里用，不往 SoulIcons 里加，免得和别的分支冲突。 */
private val FullscreenIcon: ImageVector = ImageVector.Builder("companion_fullscreen", 24.dp, 24.dp, 24f, 24f).apply {
    listOf("M4,9V4h5", "M15,4h5v5", "M20,15v5h-5", "M9,20H4v-5").forEach { d ->
        addPath(
            pathData = addPathNodes(d),
            stroke = SolidColor(Color.Black),
            strokeLineWidth = 2f,
            strokeLineCap = StrokeCap.Round,
            strokeLineJoin = StrokeJoin.Round,
        )
    }
}.build()
