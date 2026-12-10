package dev.agentsoul.mobile.ui.echo

import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withStyle
import dev.agentsoul.mobile.core.EchoOpenKind
import dev.agentsoul.mobile.core.EchoSurface
import dev.agentsoul.mobile.ui.ledgerTypeLabel
import dev.agentsoul.mobile.ui.theme.Soul
import java.time.Instant
import java.time.LocalDateTime
import java.time.OffsetDateTime
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit

/*
 * ECHO 检索和门牌抽屉共用的小工具：面的叫法和颜色、类型的中文名、时间、关键词高亮、门牌拆解。
 * 门牌格式见 UI-CONTRACT §1.17 A：`v4log:<会话>#seq=<n>`、`v4log:<会话>#seq=<a>-<b>`、`墨:<行>`、`file:soul/<路径>:<行>`。
 */

/** 面的中文名。 */
fun surfaceLabel(s: EchoSurface): String = when (s) {
    EchoSurface.SESSIONS -> "会话"
    EchoSurface.LEDGER -> "账本"
    EchoSurface.DOCS -> "书房"
}

/** 面的颜色：会话用主强调色，账本用暖色，书房用次强调色。 */
@Composable
fun surfaceColor(s: EchoSurface): Color {
    val p = Soul.palette
    return when (s) {
        EchoSurface.SESSIONS -> p.accentPrimary
        EchoSurface.LEDGER -> p.accentWarm
        EchoSurface.DOCS -> p.accentSecondary
    }
}

/** 门牌回取的种类对应到面（抽屉里的徽章和颜色跟检索结果一致）。 */
fun surfaceOf(kind: EchoOpenKind): EchoSurface = when (kind) {
    EchoOpenKind.FRAMES -> EchoSurface.SESSIONS
    EchoOpenKind.LEDGER -> EchoSurface.LEDGER
    EchoOpenKind.FILE -> EchoSurface.DOCS
}

/** 命中的类型：账本用账本类型的中文名，会话帧用帧类型的中文名；认不得的原样显示。 */
fun echoKindLabel(surface: EchoSurface, kind: String): String = when (surface) {
    EchoSurface.LEDGER -> ledgerTypeLabel(kind)
    else -> when (kind) {
        "user" -> "你"
        "assistant" -> "回复"
        "summary" -> "摘要"
        "tool_call" -> "工具调用"
        "tool_result" -> "工具结果"
        "event" -> "事件"
        "error" -> "出错"
        "doc" -> "书房"
        else -> kind
    }
}

/** ISO 时间换成本地的短时间：今年的写「12-09 10:22」，别的年份带上年。解析不了就原样给。 */
fun echoTime(iso: String?): String? {
    if (iso.isNullOrBlank()) return null
    val zone = ZoneId.systemDefault()
    val t: ZonedDateTime = runCatching { OffsetDateTime.parse(iso).atZoneSameInstant(zone) }.getOrNull()
        ?: runCatching { Instant.parse(iso).atZone(zone) }.getOrNull()
        ?: runCatching { LocalDateTime.parse(iso).atZone(zone) }.getOrNull()
        ?: return iso
    val pattern = if (t.year == ZonedDateTime.now(zone).year) "MM-dd HH:mm" else "yyyy-MM-dd HH:mm"
    return t.format(DateTimeFormatter.ofPattern(pattern))
}

/** 「最近 N 天」的起点，ISO 8601 带时区、到秒（传给 EchoQuery.since）。 */
fun sinceDaysAgo(days: Long): String =
    OffsetDateTime.now().minusDays(days).truncatedTo(ChronoUnit.SECONDS).format(DateTimeFormatter.ISO_OFFSET_DATE_TIME)

/** 会话门牌拆成会话 id 和起始 seq（范围门牌取起点）；不是会话门牌返回 null。 */
fun sessionOfPtr(ptr: String): Pair<String, ULong?>? {
    val p = ptr.trim()
    if (!p.startsWith("v4log:")) return null
    val rest = p.removePrefix("v4log:")
    val sid = rest.substringBefore("#seq=").trim()
    if (sid.isEmpty()) return null
    val seq = rest.substringAfter("#seq=", "").substringBefore('-').trim().toULongOrNull()
    return sid to seq
}

/** 账本门牌 `墨:<行>` 的行号；不是账本门牌返回 null。 */
fun ledgerRowOfPtr(ptr: String): ULong? {
    val p = ptr.trim()
    if (!p.startsWith("墨:")) return null
    return p.removePrefix("墨:").trim().toULongOrNull()
}

/** 书房门牌 `file:<路径>:<行>` 拆成路径和行号（`file:<路径>` 是整个文件，行号为 null）；不是书房门牌返回 null。 */
fun docOfPtr(ptr: String): Pair<String, Int?>? {
    val p = ptr.trim()
    if (!p.startsWith("file:")) return null
    val rest = p.removePrefix("file:")
    val cut = rest.lastIndexOf(':')
    val line = if (cut > 0) rest.substring(cut + 1).toIntOrNull() else null
    val path = if (line != null) rest.substring(0, cut) else rest
    return path to line
}

/** 书房路径给人看：去掉开头的 `soul/`。 */
fun docDisplayPath(path: String): String = path.removePrefix("soul/")

/** 是不是中日韩文字（这类词引擎按两字一组切，高亮也按两字一组补）。 */
private fun isCjk(c: Char): Boolean = c.code in 0x2E80..0x9FFF || c.code in 0xF900..0xFAFF || c.code in 0xFF00..0xFFEF

/**
 * 在片段里把关键词标出来。按空白和标点切词，不分大小写；某个中文词整串没出现时，按两字一组补标
 * （引擎就是两字一组算命中的，部分命中的结果里常常只有其中几组）。
 */
fun highlightSnippet(text: String, query: String, style: SpanStyle): AnnotatedString {
    val terms = query.split(Regex("[\\s\\p{P}\\p{S}]+")).map { it.trim() }.filter { it.isNotEmpty() }.distinct().take(12)
    if (terms.isEmpty() || text.isEmpty()) return AnnotatedString(text)
    val marks = BooleanArray(text.length)
    fun mark(t: String): Boolean {
        var found = false
        var i = text.indexOf(t, 0, ignoreCase = true)
        while (i >= 0) {
            found = true
            for (k in i until minOf(i + t.length, text.length)) marks[k] = true
            i = text.indexOf(t, i + t.length, ignoreCase = true)
        }
        return found
    }
    for (t in terms) {
        if (!mark(t) && t.length >= 3 && t.any(::isCjk)) {
            t.windowed(2).filter { w -> w.all(::isCjk) }.distinct().forEach { mark(it) }
        }
    }
    if (marks.none { it }) return AnnotatedString(text)
    return buildAnnotatedString {
        var i = 0
        while (i < text.length) {
            val on = marks[i]
            var j = i
            while (j < text.length && marks[j] == on) j++
            val part = text.substring(i, j)
            if (on) withStyle(style) { append(part) } else append(part)
            i = j
        }
    }
}
