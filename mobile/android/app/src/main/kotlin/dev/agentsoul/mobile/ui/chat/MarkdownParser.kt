package dev.agentsoul.mobile.ui.chat

// 轻量 Markdown 解析（不引第三方库）。覆盖面对齐电脑端 workspace/markdown.rs：
// 标题 h1–h6、围栏代码块、GFM 表格（左/中/右对齐）、引用（相邻行合并）、有序/无序列表（平铺）、分割线、段落；
// 行内：`代码`、**粗体**、*斜体* / _斜体_、~~删除线~~、[文字](链接)。不支持数学公式（电脑端也不支持）。
// 流式输出途中：没闭合的代码围栏按「到末尾为止」当代码块；没闭合的行内标记按原文显示。

enum class MdAlign { Left, Center, Right }

sealed interface MdBlock {
    data class Heading(val level: Int, val text: String) : MdBlock
    data class Paragraph(val text: String) : MdBlock
    data class Code(val lang: String, val code: String, val closed: Boolean) : MdBlock
    data class Table(val header: List<String>, val aligns: List<MdAlign>, val rows: List<List<String>>) : MdBlock
    data class Quote(val text: String) : MdBlock
    data class ListItem(val ordered: Boolean, val marker: String, val text: String, val indent: Int) : MdBlock
    data object Rule : MdBlock
}

private val FENCE = Regex("^\\s{0,3}(```+|~~~+)\\s*([^`\\s]*)?.*$")
private val HEADING = Regex("^\\s{0,3}(#{1,6})\\s+(.*?)\\s*#*\\s*$")
private val RULE = Regex("^\\s{0,3}([-*_])(\\s*\\1){2,}\\s*$")
private val ULIST = Regex("^(\\s*)[-*+]\\s+(.*)$")
private val OLIST = Regex("^(\\s*)(\\d{1,9})[.)]\\s+(.*)$")
private val QUOTE = Regex("^\\s{0,3}>\\s?(.*)$")
private val TABLE_SEP = Regex("^\\s*\\|?\\s*:?-{1,}:?\\s*(\\|\\s*:?-{1,}:?\\s*)*\\|?\\s*$")

fun parseMarkdown(src: String): List<MdBlock> {
    val lines = src.replace("\r\n", "\n").split('\n')
    val out = mutableListOf<MdBlock>()
    val para = StringBuilder()
    fun flushPara() {
        if (para.isNotBlank()) out += MdBlock.Paragraph(para.toString().trim())
        para.clear()
    }
    var i = 0
    while (i < lines.size) {
        val line = lines[i]
        val fence = FENCE.matchEntire(line)
        if (fence != null) {
            flushPara()
            val mark = fence.groupValues[1]
            val lang = fence.groupValues.getOrNull(2).orEmpty()
            val body = mutableListOf<String>()
            var j = i + 1
            var closed = false
            while (j < lines.size) {
                val l = lines[j]
                if (l.trimStart().startsWith(mark.substring(0, 3)) && l.trim().all { it == mark[0] } && l.trim().length >= mark.length) {
                    closed = true
                    break
                }
                body += l
                j++
            }
            out += MdBlock.Code(lang, body.joinToString("\n"), closed)
            i = if (closed) j + 1 else j
            continue
        }
        if (line.isBlank()) {
            flushPara()
            i++
            continue
        }
        val heading = HEADING.matchEntire(line)
        if (heading != null) {
            flushPara()
            out += MdBlock.Heading(heading.groupValues[1].length, heading.groupValues[2])
            i++
            continue
        }
        if (RULE.matches(line)) {
            flushPara()
            out += MdBlock.Rule
            i++
            continue
        }
        // 表格：本行有 |，下一行是分隔行
        // 分隔行要带 |（或者表头行以 | 开头），免得「a | b」下面一行 --- 被当成表格
        if (line.contains('|') && i + 1 < lines.size && TABLE_SEP.matches(lines[i + 1]) && lines[i + 1].contains('-') &&
            (lines[i + 1].contains('|') || line.trimStart().startsWith("|"))
        ) {
            flushPara()
            val header = splitRow(line)
            val aligns = splitRow(lines[i + 1]).map { c ->
                val t = c.trim()
                when {
                    t.startsWith(":") && t.endsWith(":") -> MdAlign.Center
                    t.endsWith(":") -> MdAlign.Right
                    else -> MdAlign.Left
                }
            }
            val rows = mutableListOf<List<String>>()
            var j = i + 2
            while (j < lines.size && lines[j].contains('|') && lines[j].isNotBlank()) {
                rows += splitRow(lines[j])
                j++
            }
            val n = header.size
            out += MdBlock.Table(header, List(n) { aligns.getOrElse(it) { MdAlign.Left } }, rows.map { r -> List(n) { r.getOrElse(it) { "" } } })
            i = j
            continue
        }
        val q = QUOTE.matchEntire(line)
        if (q != null) {
            flushPara()
            val buf = mutableListOf(q.groupValues[1])
            var j = i + 1
            while (j < lines.size) {
                val m = QUOTE.matchEntire(lines[j]) ?: break
                buf += m.groupValues[1]
                j++
            }
            out += MdBlock.Quote(buf.joinToString("\n").trim())
            i = j
            continue
        }
        val ol = OLIST.matchEntire(line)
        if (ol != null) {
            flushPara()
            out += MdBlock.ListItem(true, ol.groupValues[2] + ".", ol.groupValues[3], ol.groupValues[1].length / 2)
            i++
            continue
        }
        val ul = ULIST.matchEntire(line)
        if (ul != null) {
            flushPara()
            out += MdBlock.ListItem(false, "•", ul.groupValues[2], ul.groupValues[1].length / 2)
            i++
            continue
        }
        // 列表项的续行：缩进的普通行接到上一个列表项
        val last = out.lastOrNull()
        if (para.isEmpty() && last is MdBlock.ListItem && line.startsWith("  ")) {
            out[out.lastIndex] = last.copy(text = last.text + "\n" + line.trim())
            i++
            continue
        }
        if (para.isNotEmpty()) para.append('\n')
        para.append(line.trimEnd())
        i++
    }
    flushPara()
    return out
}

private fun splitRow(line: String): List<String> {
    var s = line.trim()
    if (s.startsWith("|")) s = s.substring(1)
    if (s.endsWith("|") && !s.endsWith("\\|")) s = s.dropLast(1)
    val cells = mutableListOf<String>()
    val cur = StringBuilder()
    var k = 0
    var inCode = false
    while (k < s.length) {
        val c = s[k]
        when {
            c == '\\' && k + 1 < s.length && s[k + 1] == '|' -> { cur.append('|'); k++ }
            c == '`' -> { inCode = !inCode; cur.append(c) }
            c == '|' && !inCode -> { cells += cur.toString().trim(); cur.clear() }
            else -> cur.append(c)
        }
        k++
    }
    cells += cur.toString().trim()
    return cells
}

// —— 行内 ——

/** 一段行内文字及其样式。[link] 非空表示链接。 */
data class MdSpan(
    val text: String,
    val bold: Boolean = false,
    val italic: Boolean = false,
    val strike: Boolean = false,
    val code: Boolean = false,
    val link: String? = null,
)

private val LINK = Regex("^\\[([^\\]\\n]+)]\\(([^)\\s]+)(?:\\s+\"[^\"]*\")?\\)")

/** 行内解析。标记没闭合就按原文显示（流式输出途中常见）。 */
fun parseInline(text: String): List<MdSpan> {
    val out = mutableListOf<MdSpan>()
    val buf = StringBuilder()
    fun flush(bold: Boolean, italic: Boolean, strike: Boolean) {
        if (buf.isNotEmpty()) out += MdSpan(buf.toString(), bold = bold, italic = italic, strike = strike)
        buf.clear()
    }
    parseInto(text, false, false, false, out, buf, ::flush)
    flush(false, false, false)
    return mergeAdjacent(out)
}

private fun parseInto(
    s: String,
    bold: Boolean,
    italic: Boolean,
    strike: Boolean,
    out: MutableList<MdSpan>,
    buf: StringBuilder,
    flush: (Boolean, Boolean, Boolean) -> Unit,
) {
    var i = 0
    while (i < s.length) {
        val c = s[i]
        // 转义
        if (c == '\\' && i + 1 < s.length && s[i + 1] in "\\`*_~[]()#|>-") {
            buf.append(s[i + 1]); i += 2; continue
        }
        if (c == '`') {
            val end = s.indexOf('`', i + 1)
            if (end > i) {
                flush(bold, italic, strike)
                out += MdSpan(s.substring(i + 1, end), code = true)
                i = end + 1
                continue
            }
        }
        if (c == '[') {
            val m = LINK.find(s.substring(i))
            if (m != null) {
                flush(bold, italic, strike)
                out += MdSpan(m.groupValues[1], bold = bold, italic = italic, strike = strike, link = m.groupValues[2])
                i += m.value.length
                continue
            }
        }
        val two = if (i + 1 < s.length) s.substring(i, i + 2) else ""
        if (two == "**" || two == "__" || two == "~~") {
            val end = s.indexOf(two, i + 2)
            if (end > i + 2) {
                flush(bold, italic, strike)
                val inner = s.substring(i + 2, end)
                if (two == "~~") parseInto(inner, bold, italic, true, out, buf, flush) else parseInto(inner, true, italic, strike, out, buf, flush)
                flush(if (two == "~~") bold else true, italic, two == "~~" || strike)
                i = end + 2
                continue
            }
        }
        if ((c == '*' || c == '_') && i + 1 < s.length && !s[i + 1].isWhitespace()) {
            // _ 在词中间（如 snake_case）不算斜体
            val wordInside = c == '_' && i > 0 && s[i - 1].isLetterOrDigit()
            val end = s.indexOf(c, i + 1)
            if (!wordInside && end > i + 1 && !s[end - 1].isWhitespace() && !(c == '_' && end + 1 < s.length && s[end + 1].isLetterOrDigit())) {
                flush(bold, italic, strike)
                parseInto(s.substring(i + 1, end), bold, true, strike, out, buf, flush)
                flush(bold, true, strike)
                i = end + 1
                continue
            }
        }
        buf.append(c)
        i++
    }
    flush(bold, italic, strike)
}

private fun mergeAdjacent(list: List<MdSpan>): List<MdSpan> {
    val out = mutableListOf<MdSpan>()
    for (s in list) {
        val last = out.lastOrNull()
        if (last != null && last.link == null && s.link == null && !last.code && !s.code &&
            last.bold == s.bold && last.italic == s.italic && last.strike == s.strike
        ) {
            out[out.lastIndex] = last.copy(text = last.text + s.text)
        } else {
            out += s
        }
    }
    return out
}

// —— 代码高亮（电脑端 markdown.rs:479-490 的配色语义）——

enum class TokKind { Plain, Keyword, Str, Comment, Number, Type }

data class CodeTok(val text: String, val kind: TokKind)

private val KEYWORDS = setOf(
    // rust
    "fn", "let", "mut", "pub", "struct", "enum", "impl", "trait", "use", "mod", "match", "if", "else", "for", "while", "loop",
    "return", "break", "continue", "as", "in", "where", "self", "Self", "crate", "super", "async", "await", "move", "ref", "const", "static", "type", "dyn", "unsafe",
    // js / ts / kotlin / python / sql / shell 常见
    "function", "var", "class", "interface", "extends", "implements", "new", "this", "import", "export", "from", "default", "try", "catch", "finally",
    "throw", "typeof", "instanceof", "null", "undefined", "true", "false", "val", "fun", "object", "when", "is", "data", "sealed", "override", "private", "public", "protected",
    "def", "lambda", "None", "True", "False", "and", "or", "not", "elif", "with", "yield", "pass", "raise", "except",
    "select", "from", "where", "insert", "update", "delete", "create", "table", "join", "on", "group", "by", "order", "limit", "values", "into",
    "SELECT", "FROM", "WHERE", "INSERT", "UPDATE", "DELETE", "CREATE", "TABLE", "JOIN", "ON", "GROUP", "BY", "ORDER", "LIMIT", "VALUES", "INTO",
    "echo", "fi", "then", "do", "done", "export", "case", "esac",
)

/** 按行切词；不做完整语法分析，只给关键字、字符串、注释、数字、类型名上色。 */
fun highlightLine(line: String, lang: String): List<CodeTok> {
    val hashComment = lang.lowercase() in setOf("python", "py", "sh", "bash", "shell", "zsh", "toml", "yaml", "yml", "ps1", "powershell")
    val dashComment = lang.lowercase() == "sql"
    val out = mutableListOf<CodeTok>()
    var i = 0
    val plain = StringBuilder()
    fun flushPlain() {
        if (plain.isNotEmpty()) out += CodeTok(plain.toString(), TokKind.Plain)
        plain.clear()
    }
    while (i < line.length) {
        val c = line[i]
        val rest = line.substring(i)
        if (rest.startsWith("//") && !hashComment || (hashComment && c == '#') || (dashComment && rest.startsWith("--"))) {
            flushPlain(); out += CodeTok(rest, TokKind.Comment); return out
        }
        if (c == '"' || c == '\'' || c == '`') {
            var j = i + 1
            while (j < line.length && line[j] != c) { if (line[j] == '\\') j++; j++ }
            val end = minOf(j + 1, line.length)
            flushPlain(); out += CodeTok(line.substring(i, end), TokKind.Str); i = end; continue
        }
        if (c.isDigit() && (i == 0 || !line[i - 1].isLetterOrDigit())) {
            var j = i
            while (j < line.length && (line[j].isLetterOrDigit() || line[j] == '.' || line[j] == '_')) j++
            flushPlain(); out += CodeTok(line.substring(i, j), TokKind.Number); i = j; continue
        }
        if (c.isLetter() || c == '_') {
            var j = i
            while (j < line.length && (line[j].isLetterOrDigit() || line[j] == '_')) j++
            val w = line.substring(i, j)
            val kind = when {
                w in KEYWORDS -> TokKind.Keyword
                w[0].isUpperCase() && w.length > 1 -> TokKind.Type
                j < line.length && line[j] == '!' -> TokKind.Type // rust 宏
                else -> TokKind.Plain
            }
            if (kind == TokKind.Plain) plain.append(w) else { flushPlain(); out += CodeTok(w, kind) }
            i = j
            continue
        }
        plain.append(c)
        i++
    }
    flushPlain()
    return out
}
