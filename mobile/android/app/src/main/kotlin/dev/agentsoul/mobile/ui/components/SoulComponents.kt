package dev.agentsoul.mobile.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.core.ReadOnlyLevel
import dev.agentsoul.mobile.core.ReadOnlyState
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulPalette
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import dev.agentsoul.mobile.ui.theme.badgeShape
import dev.agentsoul.mobile.ui.theme.cardShape
import dev.agentsoul.mobile.ui.theme.chipShape
import dev.agentsoul.mobile.ui.theme.mix

/** 玻璃卡的底色：bg_glass_strong 加竖向渐变（深色主题顶部略亮并混一点强调色），近似电脑端 soul_gfx/mod.rs:144-164。 */
fun SoulPalette.glassBrush(accent: Color = accentPrimary): Brush {
    val top = if (isLight) bgGlassStrong else mix(mix(bgGlassStrong, Color.White, 0.025f), accent, 0.045f)
    val bottom = if (isLight) mix(bgGlassStrong, surface2, 0.35f) else mix(bgGlassStrong, Color.Black, 0.012f)
    return Brush.verticalGradient(listOf(top, bottom))
}

/**
 * 主题卡片：圆角或切角、玻璃底、发丝线描边，可选左侧 3dp 色条（电脑端 glass_card_frame / soul_gfx 卡片）。
 */
@Composable
fun SoulCard(
    modifier: Modifier = Modifier,
    accentBar: Color? = null,
    padding: Dp = SoulSpacing.cardPadding,
    onClick: (() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val p = Soul.palette
    val profile = Soul.components
    val shape = when (Soul.preset) {
        dev.agentsoul.mobile.ui.theme.UiPreset.Classic ->
            androidx.compose.foundation.shape.RoundedCornerShape(profile.radius.dp)
        dev.agentsoul.mobile.ui.theme.UiPreset.TideArc ->
            androidx.compose.foundation.shape.RoundedCornerShape(topStart = 3.dp, topEnd = profile.radius.dp,
                bottomStart = profile.radius.dp, bottomEnd = 3.dp)
        dev.agentsoul.mobile.ui.theme.UiPreset.IonStarTide ->
            if (p.chamfer != null) p.cardShape() else androidx.compose.foundation.shape.RoundedCornerShape(profile.radius.dp)
    }
    var m = modifier
        .clip(shape)
        .background(p.glassBrush(accentBar ?: p.accentPrimary), shape)
        .border(p.borderWidth.dp, p.hairline, shape)
    if (onClick != null) m = m.clickable(role = Role.Button, onClick = onClick)
    // 左侧色条用 drawBehind 画，不用 height(IntrinsicSize.Min)：卡片里有 BoxWithConstraints / lazy 列表时
    // 求固有高度会直接崩（「Asking for intrinsic measurements of SubcomposeLayout layouts is not supported」）
    Column(
        m.leftBar(accentBar).padding(start = if (accentBar != null) 3.dp else 0.dp).padding(padding),
        verticalArrangement = Arrangement.spacedBy((profile.gap - 2).dp),
        content = content,
    )
}

/** 在左边画一条竖色条（高度跟着内容走）；[color] 为 null 不画。代替「Row + 固有高度 + fillMaxHeight」的写法。 */
fun Modifier.leftBar(color: Color?, width: Dp = 3.dp): Modifier =
    if (color == null) this else this.drawBehind { drawRect(color, size = androidx.compose.ui.geometry.Size(width.toPx(), size.height)) }

/** 卡片标题行：粗体小标题 + 可选右侧内容。 */
@Composable
fun CardTitle(title: String, trailing: @Composable (() -> Unit)? = null) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(title, style = Soul.type.subtitle, modifier = Modifier.weight(1f))
        trailing?.invoke()
    }
}

/** 语义徽章：彩色小字 + 同色淡底（电脑端 semantic_badge，ui_kit.rs:717）。 */
@Composable
fun SemanticBadge(text: String, color: Color, modifier: Modifier = Modifier) {
    val p = Soul.palette
    Text(
        text,
        style = Soul.type.micro.copy(color = color, fontWeight = FontWeight.Medium),
        maxLines = 1,
        modifier = modifier
            .clip(p.badgeShape())
            .background(color.copy(alpha = if (p.isLight) 0.12f else 0.16f))
            .padding(horizontal = 8.dp, vertical = 2.dp),
    )
}

/** 可点的 chip（电脑端 interactive_chip）：选中时强调色淡底和描边。高度不小于触控下限的一半，外面再留点击余量。 */
@Composable
fun SoulChip(
    text: String,
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    accent: Color = Soul.palette.accentPrimary,
    enabled: Boolean = true,
) {
    val p = Soul.palette
    val shape = p.chipShape()
    val bg = if (selected) mix(p.surface2, accent, if (p.isLight) 0.14f else 0.2f) else p.surface2
    val fg = when {
        !enabled -> p.textMuted
        selected -> if (p.isLight) p.textPrimary else accent
        else -> p.textSecondary
    }
    Box(
        modifier
            .heightIn(min = 36.dp)
            .clip(shape)
            .background(bg, shape)
            .border(if (selected) 1.dp else p.borderWidth.dp, if (selected) accent else p.hairline, shape)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 6.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(text, style = Soul.type.caption.copy(color = fg, fontWeight = if (selected) FontWeight.Bold else FontWeight.Normal), maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** 页头：标题 + 副标题（电脑端 page header，ui_kit.rs:810-838）。 */
@Composable
fun PageHeader(title: String, subtitle: String? = null, modifier: Modifier = Modifier, trailing: @Composable (() -> Unit)? = null) {
    Row(modifier.fillMaxWidth().padding(horizontal = SoulSpacing.pageMargin, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, style = Soul.type.title)
            subtitle?.let { Text(it, style = Soul.type.caption) }
        }
        trailing?.invoke()
    }
}

/** 一个小圆点（状态指示）。 */
@Composable
fun Dot(color: Color, size: Dp = 8.dp, modifier: Modifier = Modifier) {
    Box(modifier.size(size).clip(androidx.compose.foundation.shape.CircleShape).background(color))
}

/**
 * 只读告警横幅：常驻顶部（UI-CONTRACT §3.2）。此时写操作会报 ReadOnly。
 */
@Composable
fun ReadOnlyBanner(state: ReadOnlyState?, modifier: Modifier = Modifier) {
    if (state == null) return
    val p = Soul.palette
    val whole = state.level == ReadOnlyLevel.WHOLE
    val color = if (whole) p.err else p.warn
    Row(
        modifier
            .fillMaxWidth()
            .background(mix(p.surface1, color, if (p.isLight) 0.12f else 0.18f))
            .padding(horizontal = SoulSpacing.pageMargin, vertical = 8.dp)
            .testTag("readonly_banner"),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Dot(color)
        Spacer(Modifier.width(8.dp))
        Text(
            (if (whole) "整体只读：现在不能写任何东西" else "账本只读：现在不能写账本") + "（${state.code}）${state.reason}",
            style = Soul.type.caption.copy(color = p.textPrimary),
        )
    }
}

/** 细分隔线（发丝线）。 */
@Composable
fun Hairline(modifier: Modifier = Modifier) {
    val p = Soul.palette
    Box(modifier.fillMaxWidth().height(p.borderWidth.dp).background(p.hairline))
}
