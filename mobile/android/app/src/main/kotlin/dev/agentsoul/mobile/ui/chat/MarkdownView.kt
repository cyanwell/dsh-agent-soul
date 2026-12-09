package dev.agentsoul.mobile.ui.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.ui.components.Hairline
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulPalette
import dev.agentsoul.mobile.ui.theme.mix
import kotlinx.coroutines.delay

/**
 * Markdown 渲染（电脑端 workspace/markdown.rs 的样式语义）。[text] 是助手回复全文，流式途中也可以直接给。
 * 解析结果按文本缓存，流式时每批文字到达只重解析一次。
 */
@Composable
fun MarkdownText(text: String, modifier: Modifier = Modifier) {
    val blocks = remember(text) { parseMarkdown(text) }
    SelectionContainer(modifier.testTag("md")) {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            blocks.forEach { b -> MdBlockView(b) }
        }
    }
}

@Composable
private fun MdBlockView(b: MdBlock) {
    val p = Soul.palette
    val t = Soul.type
    when (b) {
        is MdBlock.Heading -> Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            val style = when (b.level) {
                1 -> t.title
                2, 3 -> t.subtitle
                else -> t.body.copy(fontWeight = FontWeight.Bold)
            }.let { if (p.isEditorial && b.level <= 2) it.copy(fontFamily = FontFamily.Serif) else it }
            Text(inline(b.text, p), style = style)
            if (b.level == 1) Hairline()
        }
        is MdBlock.Paragraph -> Text(inline(b.text, p), style = t.body)
        is MdBlock.Code -> CodeBlock(b)
        is MdBlock.Table -> MdTable(b)
        is MdBlock.Quote -> Row(
            Modifier
                .fillMaxWidth()
                .height(IntrinsicSize.Min)
                .clip(RoundedCornerShape(if (p.isLight) 4.dp else 8.dp))
                .background(mix(p.surface1, p.accentSecondary, 0.07f)),
        ) {
            Box(Modifier.width(3.dp).fillMaxHeight().background(p.accentSecondary))
            Text(inline(b.text, p), style = t.body.copy(color = p.textSecondary, fontSize = t.body.fontSize * 0.96f), modifier = Modifier.padding(start = 12.dp, end = 10.dp, top = 8.dp, bottom = 8.dp))
        }
        is MdBlock.ListItem -> Row(Modifier.padding(start = (b.indent * 14).dp)) {
            if (b.ordered) {
                Text(b.marker, style = t.mono.copy(color = p.accentPrimary), modifier = Modifier.widthIn(min = 22.dp).padding(top = 2.dp))
            } else {
                Box(Modifier.width(22.dp).padding(top = 9.dp), contentAlignment = Alignment.TopStart) {
                    Box(Modifier.size(5.dp).clip(CircleShape).background(p.accentPrimary))
                }
            }
            Text(inline(b.text, p), style = t.body)
        }
        MdBlock.Rule -> Hairline(Modifier.padding(vertical = 4.dp))
    }
}

/** 行内样式转 AnnotatedString：行内代码用 accent_secondary 加淡底，粗体、斜体偏 accent_highlight、删除线 text_muted、链接 accent_primary 下划线。 */
fun inline(text: String, p: SoulPalette): AnnotatedString = buildAnnotatedString {
    for (s in parseInline(text)) {
        val style = when {
            s.code -> SpanStyle(fontFamily = FontFamily.Monospace, color = p.accentSecondary, background = mix(p.surface2, p.accentSecondary, 0.10f))
            else -> SpanStyle(
                fontWeight = if (s.bold) FontWeight.Bold else null,
                fontStyle = if (s.italic) FontStyle.Italic else null,
                color = when {
                    s.strike -> p.textMuted
                    s.italic -> mix(p.textPrimary, p.accentHighlight, 0.35f)
                    else -> androidx.compose.ui.graphics.Color.Unspecified
                },
                textDecoration = if (s.strike) TextDecoration.LineThrough else null,
            )
        }
        val url = s.link
        if (url != null && (url.startsWith("http://") || url.startsWith("https://"))) {
            withLink(LinkAnnotation.Url(url, TextLinkStyles(SpanStyle(color = p.accentPrimary, fontWeight = FontWeight.Bold, textDecoration = TextDecoration.Underline)))) {
                append(s.text)
            }
        } else if (url != null) {
            // 非 http(s) 链接不让点（电脑端是复制）；原样显示地址
            withStyle(SpanStyle(color = p.accentPrimary, textDecoration = TextDecoration.Underline)) { append(s.text) }
            withStyle(SpanStyle(color = p.textMuted)) { append("（$url）") }
        } else {
            withStyle(style) { append(s.text) }
        }
    }
}

/** 围栏代码块：语言徽章、行数、「复制代码」；行号栏；横向滚动；简单高亮（电脑端 markdown.rs:887-1067）。 */
@Composable
private fun CodeBlock(b: MdBlock.Code) {
    val p = Soul.palette
    val t = Soul.type
    val clipboard = LocalClipboardManager.current
    var copied by remember { mutableStateOf(false) }
    LaunchedEffect(copied) {
        if (copied) {
            delay(1600)
            copied = false
        }
    }
    val lines = remember(b.code) { b.code.split('\n') }
    val shape = RoundedCornerShape(if (p.chamfer != null) 2.dp else 10.dp)
    Column(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(p.codeBg)
            .border(p.borderWidth.dp, p.hairline, shape)
            .testTag("md_code_block"),
    ) {
        Row(
            Modifier.fillMaxWidth().background(mix(p.codeBg, p.surface3, 0.5f)).padding(start = 10.dp, end = 2.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            SemanticBadge(b.lang.ifBlank { "text" }, p.accentSecondary)
            Text("${lines.size} 行" + if (!b.closed) " · 输出中" else "", style = t.micro)
            Spacer(Modifier.weight(1f))
            TextButton(onClick = {
                clipboard.setText(AnnotatedString(b.code))
                copied = true
            }, modifier = Modifier.testTag("md_copy_code")) {
                Text(if (copied) "已复制" else "复制代码", style = t.caption.copy(color = if (copied) p.ok else p.accentPrimary))
            }
        }
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(vertical = 8.dp)) {
            Column(Modifier.padding(horizontal = 8.dp)) {
                lines.indices.forEach { i ->
                    Text("${i + 1}", style = t.mono.copy(color = p.textMuted, textAlign = TextAlign.End), modifier = Modifier.widthIn(min = 18.dp))
                }
            }
            Column(Modifier.padding(end = 12.dp)) {
                lines.forEach { line -> Text(highlight(line, b.lang, p, t.mono), style = t.mono, softWrap = false) }
            }
        }
    }
}

private fun highlight(line: String, lang: String, p: SoulPalette, base: TextStyle): AnnotatedString = buildAnnotatedString {
    for (tok in highlightLine(line, lang)) {
        val st = when (tok.kind) {
            TokKind.Keyword -> SpanStyle(color = p.accentPrimary, fontWeight = FontWeight.Bold)
            TokKind.Str -> SpanStyle(color = p.ok)
            TokKind.Comment -> SpanStyle(color = p.textMuted, fontStyle = FontStyle.Italic)
            TokKind.Number -> SpanStyle(color = p.warn)
            TokKind.Type -> SpanStyle(color = p.accentHighlight)
            TokKind.Plain -> SpanStyle(color = base.color)
        }
        withStyle(st) { append(tok.text) }
    }
}

/** GFM 表格：横向滚动、表头淡底加粗、奇数行条纹（电脑端 markdown.rs:1069-1183）。 */
@Composable
private fun MdTable(b: MdBlock.Table) {
    val p = Soul.palette
    val t = Soul.type
    // 每列宽度按最长内容估算（夹在 64～240dp）
    val widths = remember(b) {
        b.header.indices.map { c ->
            val maxLen = (listOf(b.header[c]) + b.rows.map { it[c] }).maxOf { s -> s.sumOf { ch -> if (ch.code > 0x2E80) 2 else 1 } }
            (maxLen * 7 + 20).coerceIn(64, 240)
        }
    }
    val shape = RoundedCornerShape(if (p.chamfer != null) 2.dp else 9.dp)
    Box(Modifier.clip(shape).border(p.borderWidth.dp, p.hairline, shape).horizontalScroll(rememberScrollState()).testTag("md_table")) {
        Column {
            Row(Modifier.background(mix(p.surface2, p.accentPrimary, 0.08f))) {
                b.header.forEachIndexed { c, h -> Cell(h, widths[c], b.aligns[c], t.caption.copy(fontWeight = FontWeight.Bold, color = p.textPrimary), p) }
            }
            b.rows.forEachIndexed { r, row ->
                Row(Modifier.background(if (r % 2 == 1) mix(p.surface1, p.surface2, 0.6f) else p.surface1)) {
                    row.forEachIndexed { c, v -> Cell(v, widths[c], b.aligns[c], t.caption, p) }
                }
            }
        }
    }
}

@Composable
private fun Cell(text: String, width: Int, align: MdAlign, style: TextStyle, p: SoulPalette) {
    Text(
        inline(text, p),
        style = style.copy(
            textAlign = when (align) {
                MdAlign.Left -> TextAlign.Start
                MdAlign.Center -> TextAlign.Center
                MdAlign.Right -> TextAlign.End
            },
        ),
        modifier = Modifier.width(width.dp).padding(horizontal = 8.dp, vertical = 6.dp),
    )
}
