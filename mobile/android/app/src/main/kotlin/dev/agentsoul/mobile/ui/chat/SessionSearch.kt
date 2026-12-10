package dev.agentsoul.mobile.ui.chat

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.core.EchoHit
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.theme.Soul

// —— 会话正文检索（F02，FFI 17 searchSessions）：会话抽屉里标题匹配下面的「正文里提到的」——

/** 输入几个字起查正文。中文两个字就是一个词，所以 2 个字就查。 */
const val BODY_MIN_CHARS = 2

/** 输入停下多久再查（毫秒）。 */
const val BODY_DEBOUNCE_MS = 400L

/** 把片段里的检索词标出来：不分大小写，多个词用空格分开，每处都标。 */
fun highlightTerms(text: String, query: String, style: SpanStyle): AnnotatedString {
    val terms = query.trim().split(Regex("\\s+")).filter { it.isNotBlank() }.distinct()
    if (terms.isEmpty()) return AnnotatedString(text)
    return buildAnnotatedString {
        append(text)
        terms.forEach { t ->
            var i = text.indexOf(t, ignoreCase = true)
            while (i >= 0) {
                addStyle(style, i, i + t.length)
                i = text.indexOf(t, i + t.length, ignoreCase = true)
            }
        }
    }
}

private val HIT_TIME = java.time.format.DateTimeFormatter.ofPattern("MM-dd HH:mm")

/** 命中时间（ISO 8601）换成本机时区的「月-日 时:分」；认不出来就截前 16 个字原样给。 */
fun hitTime(t: String?): String {
    if (t.isNullOrBlank()) return ""
    return try {
        java.time.OffsetDateTime.parse(t).atZoneSameInstant(java.time.ZoneId.systemDefault()).format(HIT_TIME)
    } catch (e: java.time.format.DateTimeParseException) {
        try {
            java.time.LocalDateTime.parse(t).format(HIT_TIME)
        } catch (e2: java.time.format.DateTimeParseException) {
            t.take(16)
        }
    }
}

/** 命中帧类型的说法。 */
private fun hitKind(kind: String): String = when (kind) {
    "user" -> "你说的"
    "assistant" -> "回复"
    "tool_call" -> "工具调用"
    "tool_result" -> "工具结果"
    "summary" -> "检查点"
    "event" -> "事件"
    else -> kind
}

/** 「正文里提到的」段头：检索中、条数、失败时一行说明（不弹窗）。 */
@Composable
fun BodySearchHeader(body: BodySearch?) {
    val p = Soul.palette
    Column(Modifier.fillMaxWidth().padding(start = 6.dp, top = 10.dp, bottom = 2.dp).testTag("drawer_body_header"), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(
            when {
                body == null -> "正文里提到的 · 检索中…"
                body.error != null -> "正文里提到的"
                else -> "正文里提到的（${body.hits.size} 条）"
            },
            style = Soul.type.micro.copy(color = p.accentPrimary),
        )
        body?.error?.let { Text(it, style = Soul.type.caption.copy(color = p.err), modifier = Modifier.testTag("drawer_body_error")) }
        if (body != null && body.error == null && body.hits.isEmpty()) Text("正文里也没找到。", style = Soul.type.caption)
    }
}

/** 一条正文命中：会话标题、时间、命中片段（检索词加粗高亮）、帧号。点了打开那个会话并滚到这一帧。 */
@Composable
fun BodyHitRow(index: Int, hit: EchoHit, title: String, query: String, onOpen: () -> Unit) {
    val p = Soul.palette
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(if (p.chamfer != null) 2.dp else 10.dp))
            .clickable(onClick = onOpen)
            .padding(horizontal = 10.dp, vertical = 6.dp)
            .testTag("drawer_hit_$index"),
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(
                title,
                style = Soul.type.body.copy(color = p.textPrimary, fontWeight = FontWeight.Bold),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            if (hit.archived) SemanticBadge("归档", p.warn)
            Text(hitTime(hit.t), style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace))
        }
        Text(
            highlightTerms(
                hit.snippet.replace('\n', ' '),
                query,
                SpanStyle(fontWeight = FontWeight.Bold, color = p.accentPrimary, background = p.accentPrimary.copy(alpha = 0.14f)),
            ),
            style = Soul.type.caption.copy(color = p.textSecondary),
            maxLines = 3,
            overflow = TextOverflow.Ellipsis,
        )
        Text(
            listOfNotNull(hit.seq?.let { "第 $it 帧" }, hitKind(hit.kind)).joinToString(" · "),
            style = Soul.type.micro.copy(fontFamily = FontFamily.Monospace),
        )
    }
}
