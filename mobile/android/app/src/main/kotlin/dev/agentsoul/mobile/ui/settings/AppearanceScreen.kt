package dev.agentsoul.mobile.ui.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.ui.theme.backdropRes
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.theme.FONT_SCALE_MAX
import dev.agentsoul.mobile.ui.theme.FONT_SCALE_MIN
import dev.agentsoul.mobile.ui.theme.MotionMode
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulPalette
import dev.agentsoul.mobile.ui.theme.SoulPalettes
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import dev.agentsoul.mobile.ui.theme.SoulTheme
import dev.agentsoul.mobile.ui.theme.SoulThemeId
import dev.agentsoul.mobile.ui.theme.ThemePrefs
import dev.agentsoul.mobile.ui.theme.cardShape
import kotlin.math.roundToInt

/**
 * 「外观」：主题、动效、字号（电脑端主题中心 theme_center.rs 的「8 套主题 + 动效节奏 + 字号缩放」三项）。
 * 点主题卡先预览（整页换成那套色），点「应用」才保存；不应用就离开等于没改（电脑端 Preview / Apply / 回退）。
 * 动效和字号改了立即生效并保存。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun AppearanceScreen(modifier: Modifier = Modifier) {
    val ctx = LocalContext.current
    val store = remember { ThemePrefs.get(ctx) }
    val prefs by store.state.collectAsState()
    val systemDark = isSystemInDarkTheme()
    val applied = ThemePrefs.effectiveTheme(prefs, systemDark)
    // 预览：null 表示「跟随系统」那一项
    var previewSlug by rememberSaveable { mutableStateOf<String?>(prefs.themeId?.slug ?: FOLLOW) }
    val previewId: SoulThemeId? = SoulThemeId.fromSlug(previewSlug)
    val previewTheme = previewId ?: ThemePrefs.effectiveTheme(prefs.copy(themeId = null), systemDark)
    // 要保存的值：「跟随系统」存 null
    val target: SoulThemeId? = if (previewSlug == FOLLOW) null else previewId
    // 用着社区主题（U-14）时，点回任何一套旗舰（包括原来那套）都算改动
    val dirty = target != prefs.themeId || prefs.communityId != null
    val communityName = dev.agentsoul.mobile.ui.theme.community.CommunityThemes.get(ctx).find(prefs.communityId)?.name
    val systemOff = remember { ThemePrefs.systemAnimationsOff(ctx) }
    val motion = ThemePrefs.effectiveMotion(prefs, systemOff)

    SoulTheme(palette = SoulPalettes.of(previewTheme), motion = motion, fontScale = prefs.fontScale) {
        Surface(modifier.fillMaxSize()) {
            Column(
                Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(SoulSpacing.pageMargin).testTag("appearance_page"),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text("外观", style = Soul.type.title)
                Text("当前：${communityName?.let { "社区主题「$it」" } ?: SoulPalettes.of(applied).id.displayName} · 字号 ${(prefs.fontScale * 100).roundToInt()}% · ${motion.label}", style = Soul.type.caption)

                SoulCard {
                    CardTitle("01  界面预设")
                    Text("选择工作方式，保留当前主题。宽屏潮汐采用侧栏，手机保留易触达的导航。", style = Soul.type.caption)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        dev.agentsoul.mobile.ui.theme.UiPreset.entries.forEach { preset ->
                            SoulChip(preset.displayName, selected = prefs.uiPreset == preset,
                                onClick = { store.setPreset(preset) }, modifier = Modifier.testTag("preset_" + preset.id))
                        }
                    }
                }
                SoulCard {
                    CardTitle("02  主题") {
                        if (dirty) SemanticBadge("预览中", Soul.palette.warn)
                    }
                    FollowSystemRow(selected = previewSlug == FOLLOW, systemTheme = ThemePrefs.effectiveTheme(prefs.copy(themeId = null), systemDark)) { previewSlug = FOLLOW }
                    val all = SoulPalettes.all.sortedBy { if (it.id == SoulThemeId.DEFAULT) 0 else 1 }
                    all.chunked(2).forEach { row ->
                        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            row.forEach { p ->
                                ThemeTile(p, selected = previewSlug == p.id.slug, applied = prefs.themeId == p.id, modifier = Modifier.weight(1f)) { previewSlug = p.id.slug }
                            }
                            if (row.size == 1) Box(Modifier.weight(1f))
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(
                            onClick = {
                                store.setTheme(target)
                                dev.agentsoul.mobile.ui.components.Toasts.show("已应用「" + (target?.displayName ?: "跟随系统明暗") + "」")
                            },
                            enabled = dirty,
                            modifier = Modifier.testTag("appearance_apply"),
                        ) { Text("应用") }
                        OutlinedButton(onClick = { previewSlug = prefs.themeId?.slug ?: FOLLOW }, enabled = dirty) { Text("还原") }
                    }
                }

                // 社区主题（U-14）：导入 .soultheme、本地审核、应用和删除；用着社区主题时上面的旗舰主题只是预览
                CommunityThemeCard()

                // 低功耗（U-05，电脑端 3.1.0 纯白极简低功耗）：一键关掉动效、背景图、灵境动画；只盖一层，不改下面各项
                SoulCard {
                    CardTitle("低功耗") {
                        androidx.compose.material3.Switch(checked = prefs.lowPower, onCheckedChange = { store.setLowPower(it) }, modifier = Modifier.testTag("appearance_low_power"))
                    }
                    Text(
                        "打开后动效按「关闭」、不画主题背景图、灵境和伴随条停在静止姿态，界面不再空转刷新，省电也更安静。" +
                            "下面的背景图和动效设置照旧保存，关掉低功耗就回到原来的样子。",
                        style = Soul.type.caption,
                    )
                }

                SoulCard {
                    CardTitle("03  壁纸") {
                        if (prefs.lowPower) SemanticBadge("低功耗中", Soul.palette.warn)
                        androidx.compose.material3.Switch(checked = prefs.backdrop, onCheckedChange = { store.setBackdrop(it) }, modifier = Modifier.testTag("appearance_backdrop"))
                    }
                    Text("只改背景，每个预设独立保存。低功耗和灵境互动人物优先使用纯净背景。", style = Soul.type.caption)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        SoulChip("随主题", selected = prefs.wallpaper == null, onClick = { store.setWallpaper(null) },
                            modifier = Modifier.testTag("wallpaper_auto"))
                        SoulThemeId.entries.distinctBy { it.backdropRes() }.forEach { bg ->
                            SoulChip(bg.shortLabel, selected = prefs.wallpaper == bg,
                                onClick = { store.setWallpaper(bg) }, modifier = Modifier.testTag("wallpaper_" + bg.slug))
                        }
                    }
                    if (prefs.backdrop && !prefs.lowPower && prefs.wallpaper != null) {
                        dev.agentsoul.mobile.ui.theme.ThemeBackdrop(
                            enabled = true, wallpaper = prefs.wallpaper,
                            modifier = Modifier.fillMaxWidth().height(136.dp).testTag("appearance_background_preview"),
                        )
                    }
                    // 2.6：阅读场景自动降暗（电脑端 theme_center.rs:2926-2960 @5dad624 的开关 1）
                    androidx.compose.foundation.layout.Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text("阅读场景自动降暗背景", style = Soul.type.body, modifier = Modifier.weight(1f))
                        SemanticBadge(if (prefs.readingDim) "阅读页 ≤ 20%" else "全页统一", if (prefs.readingDim) Soul.palette.ok else Soul.palette.textMuted)
                        androidx.compose.material3.Switch(
                            checked = prefs.readingDim,
                            onCheckedChange = { store.setReadingDim(it) },
                            enabled = prefs.backdrop,
                            modifier = Modifier.testTag("appearance_reading_dim"),
                        )
                    }
                    Text("对话、记忆、事件页把背景图压到 20% 以下，看字不累；灵境和设置保持全画幅。", style = Soul.type.caption)
                }

                SoulCard {
                    CardTitle("动效节奏") {
                        if (prefs.lowPower) SemanticBadge("低功耗中", Soul.palette.warn)
                    }
                    Text(
                        "全动效：弹簧过渡；减弱：位置直接到位、只留 0.09 秒淡入淡出；关闭：全部瞬时。" +
                            "没选过时跟随系统的「移除动画」" + (if (systemOff) "（系统现在关着动画）" else "") + "。",
                        style = Soul.type.caption,
                    )
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        SoulChip("跟随系统", selected = prefs.motion == null, onClick = { store.setMotion(null) }, modifier = Modifier.testTag("motion_follow"))
                        MotionMode.entries.forEach { m ->
                            SoulChip(m.label, selected = prefs.motion == m, onClick = { store.setMotion(m) }, modifier = Modifier.testTag("motion_${m.name}"))
                        }
                    }
                }

                // 对话页显示伴随灵境（D17）：开关组件在 ui/stage/CompanionStage.kt
                dev.agentsoul.mobile.ui.stage.CompanionSettingCard()

                SoulCard {
                    CardTitle("字号缩放") { Text("${(prefs.fontScale * 100).roundToInt()}%", style = Soul.type.caption) }
                    var k by remember(prefs.fontScale) { mutableFloatStateOf(prefs.fontScale) }
                    Slider(
                        value = k,
                        onValueChange = { k = it },
                        onValueChangeFinished = { store.setFontScale(k) },
                        valueRange = FONT_SCALE_MIN..FONT_SCALE_MAX,
                        steps = 9,
                        modifier = Modifier.testTag("font_scale_slider"),
                    )
                    Text("在系统字体大小之上再放大或缩小（85%～135%）。", style = Soul.type.caption)
                    OutlinedButton(onClick = { store.setFontScale(1f) }, enabled = prefs.fontScale != 1f) { Text("恢复 100%") }
                }
            }
        }
    }
}

private const val FOLLOW = "follow-system"

@Composable
private fun FollowSystemRow(selected: Boolean, systemTheme: SoulThemeId, onClick: () -> Unit) {
    SoulChip(
        "跟随系统明暗（现在是 ${systemTheme.shortLabel}）",
        selected = selected,
        onClick = onClick,
        modifier = Modifier.testTag("appearance_theme_follow"),
    )
}

/** 主题卡：用那套色画一张小样（底色、标题、两行字、5 个色块）。 */
@Composable
private fun ThemeTile(p: SoulPalette, selected: Boolean, applied: Boolean, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val shape = p.cardShape()
    val ring = if (selected) Soul.palette.accentPrimary else Soul.palette.hairline
    Column(
        modifier
            .clip(shape)
            .background(p.surface1, shape)
            .border(if (selected) 2.dp else 1.dp, ring, shape)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(10.dp)
            .testTag("appearance_theme_${p.id.slug}"),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(p.id.shortLabel, style = Soul.type.subtitle.copy(color = p.textPrimary), modifier = Modifier.weight(1f), maxLines = 1)
            if (applied) Text("使用中", style = Soul.type.micro.copy(color = p.accentPrimary))
        }
        Text(p.id.displayName, style = Soul.type.micro.copy(color = p.textSecondary), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            listOf(p.surface2, p.accentPrimary, p.accentSecondary, p.accentHighlight, p.accentWarm).forEach { c ->
                Box(Modifier.size(16.dp).clip(p.cardShape()).background(c))
            }
        }
        Box(Modifier.fillMaxWidth().height(3.dp).background(p.hairline))
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(if (p.isLight) "浅色" else "深色", style = Soul.type.micro.copy(color = p.textMuted))
            if (p.id == SoulThemeId.IonTide) {
                dev.agentsoul.mobile.ui.theme.IonSignature(Modifier.width(68.dp).height(19.dp))
            }
        }
    }
}
