package dev.agentsoul.mobile.ui.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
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
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.theme.FONT_SCALE_MAX
import dev.agentsoul.mobile.ui.theme.FONT_SCALE_MIN
import dev.agentsoul.mobile.ui.theme.IonSignature
import dev.agentsoul.mobile.ui.theme.ThemeBackdrop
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
 * 「外观」：主题、动效、字号（电脑端主题中心 theme_center.rs 的「主题 + 动效节奏 + 字号缩放」三项）。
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
    val dirty = target != prefs.themeId
    val systemOff = remember { ThemePrefs.systemAnimationsOff(ctx) }
    val motion = ThemePrefs.effectiveMotion(prefs, systemOff)

    SoulTheme(palette = SoulPalettes.of(previewTheme), motion = motion, fontScale = prefs.fontScale) {
        Surface(modifier.fillMaxSize()) {
            Column(
                Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(SoulSpacing.pageMargin).testTag("appearance_page"),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Row(Modifier.fillMaxWidth(),verticalAlignment = Alignment.CenterVertically) {
                    Text("外观", style = Soul.type.title, modifier = Modifier.weight(1f))
                    if (previewTheme == SoulThemeId.IonTide) IonSignature(Modifier.width(106.dp).height(34.dp))
                }
                Text("当前：${SoulPalettes.of(applied).id.displayName} · 字号 ${(prefs.fontScale * 100).roundToInt()}% · ${motion.label}", style = Soul.type.caption)

                SoulCard {
                    val all = remember { SoulPalettes.all.sortedBy { if (it.id == SoulThemeId.DEFAULT) 0 else 1 } }
                    CardTitle("主题") {
                        if (dirty) SemanticBadge("预览中", Soul.palette.warn)
                        else Text("左右滑动 · ${all.size} 款", style = Soul.type.caption)
                    }
                    if (prefs.backdrop) {
                        Box(Modifier.fillMaxWidth().height(170.dp).clip(Soul.palette.cardShape()).testTag("appearance_live_preview")) {
                            ThemeBackdrop(enabled = true, preview = true)
                            Text(previewTheme.displayName, style = Soul.type.body, color = Soul.palette.textPrimary,
                                modifier = Modifier.align(Alignment.BottomStart).padding(12.dp))
                        }
                    }
                    FollowSystemRow(selected = previewSlug == FOLLOW, systemTheme = ThemePrefs.effectiveTheme(prefs.copy(themeId = null), systemDark)) { previewSlug = FOLLOW }
                    // Keep the live preview, selection and apply controls in
                    // one viewport. Compose all tiles so accessibility traversal
                    // and direct navigation to an off-screen theme still work.
                    val strip = rememberScrollState()
                    Row(
                        Modifier.fillMaxWidth().horizontalScroll(strip).testTag("appearance_strip"),
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        all.forEach { p ->
                            ThemeTile(
                                p,
                                selected = previewSlug == p.id.slug,
                                applied = prefs.themeId == p.id,
                                modifier = Modifier.width(142.dp),
                            ) { previewSlug = p.id.slug }
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(
                            onClick = {
                                store.setTheme(target)
                                dev.agentsoul.mobile.ui.components.Toasts.show("已应用「" + (target?.displayName ?: "跟随系统明暗") + "」")
                            },
                            enabled = dirty,
                            modifier = Modifier.weight(1f).testTag("appearance_apply"),
                        ) { Text(if (dirty) "应用主题" else "已应用") }
                        OutlinedButton(onClick = { previewSlug = prefs.themeId?.slug ?: FOLLOW }, enabled = dirty) { Text("还原") }
                    }
                }

                SoulCard {
                    CardTitle("主题背景图") {
                        androidx.compose.material3.Switch(checked = prefs.backdrop, onCheckedChange = { store.setBackdrop(it) }, modifier = Modifier.testTag("appearance_backdrop"))
                    }
                    Text("页面使用主题壁纸，灵境为人物单独铺景。关闭后，阅读页改用纯色背景。", style = Soul.type.caption)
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
                    Text("对话、记忆和事件页的壁纸亮度降到 20% 以内，减少阅读干扰。", style = Soul.type.caption)
                }

                SoulCard {
                    CardTitle("动效节奏")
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
    val chosen = selected
    Column(
        modifier
            .semantics { this.selected = chosen }
            .clip(shape)
            .background(p.surface1, shape)
            .border(if (selected) 2.dp else 1.dp, ring, shape)
            .clickable(role = Role.Button, onClick = onClick)
            .testTag("appearance_theme_${p.id.slug}")
            .padding(10.dp),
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
        Text(if (p.isLight) "浅色" else "深色", style = Soul.type.micro.copy(color = p.textMuted))
    }
}
