package dev.agentsoul.mobile.ui.remote

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import dev.agentsoul.mobile.core.ElicitationAction
import dev.agentsoul.mobile.core.RemoteElicitation
import dev.agentsoul.mobile.core.RemotePermission
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.components.Toasts
import dev.agentsoul.mobile.ui.components.leftBar
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.mix
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.net.IDN
import java.net.URI
import java.time.LocalDate
import java.time.OffsetDateTime
import java.util.Locale
import kotlin.math.abs

/*
 * 远程回合的审批卡和提问卡（UI-CONTRACT §1.18 E）。
 * - 审批：只有「允许一次」「拒绝」，不给「总是允许 / 总是拒绝」（那会改电脑端的策略，只能在电脑上点）。
 * - 提问：form 模式按平铺的受限 JSON Schema 画表单，先在本地校验（必填、范围、枚举、格式）再交给引擎，
 *   引擎还会再校验一遍；url 模式先给用户看主机名和完整网址，同意并二次确认后才用系统浏览器打开，
 *   不用 App 内 WebView，也不预取（Gradle 里没有 androidx.browser，所以不用 Custom Tabs，走 ACTION_VIEW）。
 */

private const val MODE_FORM = "form"
private const val MODE_URL = "url"

// —— 审批卡 ——

/**
 * 远程审批卡。点了任一按钮就先把两个按钮都置灰（防连点），卡片由状态中心收起。
 * @param onAnswer true = 允许一次；false = 拒绝（对方没给「拒绝一次」时，引擎改走「停下这一轮」）。
 * @param onLocate 有 toolKey 且时间线里找得到那一项时给：滚到那个工具调用。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun RemotePermissionCard(
    request: RemotePermission,
    onAnswer: (allow: Boolean) -> Unit,
    modifier: Modifier = Modifier,
    onLocate: (() -> Unit)? = null,
) {
    val p = Soul.palette
    val high = request.level == "L3"
    val accent = if (high) p.err else p.warn
    val shape = RoundedCornerShape(if (p.chamfer != null) 2.dp else 10.dp)
    var answered by remember(request.requestKey) { mutableStateOf(false) }
    Column(
        modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 4.dp)
            .clip(shape)
            .background(mix(p.surface1, accent, if (high) 0.14f else if (p.isLight) 0.06f else 0.09f))
            .then(if (high) Modifier.border(1.5.dp, accent, shape) else Modifier)
            .leftBar(accent, if (high) 4.dp else 3.dp)
            .padding(start = 15.dp, end = 12.dp, top = 10.dp, bottom = 10.dp)
            .testTag("remote_permission"),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            SemanticBadge("电脑上的灵魂要你批准", accent)
            // 第三方 agent 不给等级（level = null）：照常显示，只是没有这个徽章
            request.level?.let { LevelBadge(it) }
            request.toolKind?.let { SemanticBadge(toolKindLabel(it), p.accentSecondary, Modifier.testTag("remote_permission_kind")) }
        }
        Text(
            request.title,
            style = Soul.type.body.copy(fontWeight = FontWeight.Bold),
            modifier = Modifier.testTag("remote_permission_title"),
        )
        if (high) Text("L3：高风险操作，看清楚再批。", style = Soul.type.caption.copy(color = p.err, fontWeight = FontWeight.Bold))
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Button(
                onClick = {
                    answered = true
                    onAnswer(true)
                },
                enabled = request.canAllow && !answered,
                modifier = Modifier.testTag("remote_allow"),
            ) { Text("允许一次") }
            OutlinedButton(
                onClick = {
                    answered = true
                    onAnswer(false)
                },
                enabled = !answered,
                modifier = Modifier.testTag("remote_reject"),
            ) { if (request.canReject) Text("拒绝") else Text("拒绝并停下这一轮", color = if (answered) p.textMuted else p.err) }
            if (onLocate != null) {
                TextButton(onClick = onLocate, modifier = Modifier.testTag("remote_locate_tool")) { Text("看是哪一步") }
            }
        }
        if (!request.canAllow) {
            Text("对方没给「允许一次」选项：只能拒绝，或者到电脑上处理。", style = Soul.type.micro, modifier = Modifier.testTag("remote_allow_note"))
        }
        if (!request.canReject) {
            Text(
                "对方没给「拒绝一次」选项：在这里拒绝会停下这一轮（和点「停止」一样）。",
                style = Soul.type.micro.copy(color = p.warn),
                modifier = Modifier.testTag("remote_reject_note"),
            )
        }
        Text("「总是允许 / 总是拒绝」会改电脑端的策略，只能在电脑上点。", style = Soul.type.micro)
    }
}

@Composable
private fun LevelBadge(level: String) {
    val p = Soul.palette
    val m = Modifier.testTag("remote_permission_level")
    when (level) {
        "L3" -> SemanticBadge("L3 高风险", p.err, m)
        "L2" -> SemanticBadge("L2", p.warn, m)
        "L1" -> SemanticBadge("L1", p.accentSecondary, m)
        else -> SemanticBadge(level, p.textMuted, m)
    }
}

// —— 提问卡 ——

/**
 * 远程提问卡（form / url 两种模式）。
 * @param onAnswer 用户点了提交 / 同意并打开（Accept）、拒绝（Decline）、取消（Cancel）。表单模式 Accept 时带 contentJson。
 * @param error 上一次答复失败的说明（比如引擎报 REMOTE_FORM_INVALID）：卡片留着，写在按钮上面，改好可以再交。
 * @param busy 答复正在送出：按钮置灰，防连点。
 * @param form 表单的填写状态。页面可以按 requestKey 留着它（卡片在列表里滚出屏幕再滚回来，填的东西不丢）。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun RemoteElicitationCard(
    request: RemoteElicitation,
    onAnswer: (action: ElicitationAction, contentJson: String?) -> Unit,
    modifier: Modifier = Modifier,
    error: String? = null,
    busy: Boolean = false,
    form: RemoteFormState = rememberRemoteFormState(request),
) {
    val p = Soul.palette
    val ctx = LocalContext.current
    val isForm = request.mode == MODE_FORM
    val isUrl = request.mode == MODE_URL
    val link = remember(request.url) { parseElicitUrl(request.url) }
    // url 模式的二次确认框
    var consent by remember(request.requestKey) { mutableStateOf(false) }
    Column(
        modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 4.dp)
            .clip(RoundedCornerShape(if (p.chamfer != null) 2.dp else 10.dp))
            .background(mix(p.surface1, p.accentPrimary, if (p.isLight) 0.05f else 0.08f))
            .leftBar(p.accentPrimary, 3.dp)
            .padding(start = 15.dp, end = 12.dp, top = 10.dp, bottom = 10.dp)
            .testTag("remote_elicitation"),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        SemanticBadge(if (isUrl) "电脑上的灵魂想让你打开一个网页" else "电脑上的灵魂在问你", p.accentPrimary)
        if (request.message.isNotBlank()) Text(request.message, style = Soul.type.body, modifier = Modifier.testTag("remote_elicit_message"))
        when {
            isForm -> FormBody(form, enabled = !busy)
            isUrl -> UrlBody(link)
            else -> Text("手机看不懂这种提问（${request.mode}）：只能拒绝或取消，或者到电脑上答。", style = Soul.type.caption.copy(color = p.warn))
        }
        error?.let { Text(it, style = Soul.type.caption.copy(color = p.err), modifier = Modifier.testTag("remote_elicit_error")) }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            if (isForm) {
                Button(
                    // 本地先校验，不合格就不发，错误挂到各字段上
                    onClick = { form.submit()?.let { onAnswer(ElicitationAction.ACCEPT, it) } },
                    enabled = !busy && form.schema != null,
                    modifier = Modifier.testTag("remote_elicit_accept"),
                ) { Text("提交") }
            }
            if (isUrl) {
                Button(
                    onClick = { consent = true },
                    enabled = !busy && link.openable,
                    modifier = Modifier.testTag("remote_url_consent"),
                ) { Text("同意并打开") }
            }
            OutlinedButton(
                onClick = { onAnswer(ElicitationAction.DECLINE, null) },
                enabled = !busy,
                modifier = Modifier.testTag("remote_elicit_decline"),
            ) { Text("拒绝") }
            TextButton(
                onClick = { onAnswer(ElicitationAction.CANCEL, null) },
                enabled = !busy,
                modifier = Modifier.testTag("remote_elicit_cancel"),
            ) { Text("取消") }
        }
        Text("拒绝＝明确不给；取消＝这次先不答。", style = Soul.type.micro)
    }

    if (consent && link.openable) {
        val host = link.host.orEmpty()
        AlertDialog(
            onDismissRequest = { consent = false },
            title = { Text("用浏览器打开 $host？") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("会用系统浏览器打开这个主机：", style = Soul.type.body)
                    Text(host, style = Soul.type.subtitle)
                    Text(link.url, style = Soul.type.mono)
                    Text("不在 App 里打开。网页那边办完以后，电脑会自己收到结果。", style = Soul.type.caption)
                }
            },
            confirmButton = {
                Button(
                    onClick = {
                        consent = false
                        // 打开了才算同意；没有能打开网址的应用就不答，卡片留着
                        if (openInBrowser(ctx, link.url)) onAnswer(ElicitationAction.ACCEPT, null)
                        else Toasts.show("没找到能打开网址的浏览器", ok = false)
                    },
                    modifier = Modifier.testTag("remote_url_open"),
                ) { Text("打开") }
            },
            dismissButton = { TextButton(onClick = { consent = false }, modifier = Modifier.testTag("remote_url_back")) { Text("算了") } },
        )
    }
}

/** url 模式：主机名醒目、完整网址照原样；不是 http(s) 的不给打开。只是文字，不预取。 */
@Composable
private fun UrlBody(link: ElicitUrl) {
    val p = Soul.palette
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text("要打开的网站", style = Soul.type.micro)
        Text(
            link.host ?: "（看不出主机名）",
            style = Soul.type.title.copy(color = if (link.openable) p.textPrimary else p.err),
            modifier = Modifier.testTag("remote_url_host"),
        )
        // 国际化域名：给出编码后的样子，提防长得像的仿冒网站
        link.asciiHost?.takeIf { it != link.host }?.let {
            Text("主机名里有非英文字符，编码后是 $it，留意长得像的仿冒网站。", style = Soul.type.caption.copy(color = p.warn))
        }
        if (link.hasUserInfo) {
            Text("网址里带了「@」前面的一段：真正打开的是上面这个主机。", style = Soul.type.caption.copy(color = p.warn))
        }
        Text(link.url.ifEmpty { "（没给网址）" }, style = Soul.type.mono, modifier = Modifier.testTag("remote_url_full"))
        when {
            !link.openable -> Text("这不是 http(s) 网页地址，手机不打开。", style = Soul.type.caption.copy(color = p.err))
            !link.secure -> Text("不是 https：传输不加密。", style = Soul.type.caption.copy(color = p.warn))
        }
        Text("同意后用系统浏览器打开，不在 App 里打开，也不会预先加载。", style = Soul.type.micro)
    }
}

/** 用系统浏览器打开（只给 BROWSABLE 的应用）。没有能处理的应用返回 false。 */
private fun openInBrowser(context: Context, url: String): Boolean = try {
    context.startActivity(
        Intent(Intent.ACTION_VIEW, url.toUri())
            .addCategory(Intent.CATEGORY_BROWSABLE)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
    )
    true
} catch (e: ActivityNotFoundException) {
    false
}

/** url 提问里的网址拆开来给用户看。 */
internal data class ElicitUrl(val url: String, val host: String?, val asciiHost: String?, val scheme: String?, val hasUserInfo: Boolean) {
    val openable: Boolean get() = (scheme == "https" || scheme == "http") && !host.isNullOrBlank()
    val secure: Boolean get() = scheme == "https"
}

internal fun parseElicitUrl(raw: String?): ElicitUrl {
    val url = raw?.trim().orEmpty()
    if (url.isEmpty()) return ElicitUrl(url, null, null, null, false)
    val u = url.toUri()
    val host = u.host?.takeIf { it.isNotBlank() }
    val ascii = host?.let { h ->
        try {
            IDN.toASCII(h)
        } catch (e: IllegalArgumentException) {
            null
        }
    }
    return ElicitUrl(url, host, ascii, u.scheme?.lowercase(Locale.ROOT), !u.userInfo.isNullOrEmpty())
}

// —— 表单（受限 JSON Schema）——

/** 表单字段的种类：字符串、带枚举的字符串、数字、整数、布尔、字符串多选；别的手机上填不了。 */
internal enum class FieldType { TEXT, CHOICE, NUMBER, INTEGER, BOOLEAN, MULTI, UNSUPPORTED }

/** 一个枚举选项：值和显示名（enumNames / oneOf 的 title，没有就用值）。 */
internal data class FormChoice(val value: String, val label: String)

internal data class FormField(
    val name: String,
    val label: String,
    val description: String?,
    val type: FieldType,
    val required: Boolean,
    val choices: List<FormChoice> = emptyList(),
    /** 字符串的 format：email / uri / date / date-time。 */
    val format: String? = null,
    val min: Double? = null,
    val max: Double? = null,
    val minLength: Int? = null,
    val maxLength: Int? = null,
    val minItems: Int? = null,
    val maxItems: Int? = null,
    /** 字符串、枚举、数字的默认值（数字也按文字存，提交时再解析）。 */
    val defaultText: String? = null,
    val defaultBool: Boolean? = null,
    val defaultMulti: List<String>? = null,
)

internal data class FormSchema(val title: String?, val description: String?, val fields: List<FormField>)

/**
 * 解析平铺的受限 JSON Schema（type = object，properties 里每个字段是基本类型）。字段顺序照原文。
 * 整体解析不了返回 null（卡片只给拒绝、取消）。
 */
internal fun parseFormSchema(json: String?): FormSchema? {
    if (json.isNullOrBlank()) return null
    val root = try {
        JSONObject(json)
    } catch (e: JSONException) {
        return null
    }
    val required = root.optJSONArray("required")?.let { a -> (0 until a.length()).map { i -> a.optString(i) }.toSet() }.orEmpty()
    val props = root.optJSONObject("properties")
    val fields = if (props == null) {
        emptyList()
    } else {
        props.keys().asSequence().mapNotNull { k -> props.optJSONObject(k)?.let { o -> parseField(k, o, k in required) } }.toList()
    }
    return FormSchema(root.strOf("title"), root.strOf("description"), fields)
}

private fun parseField(name: String, o: JSONObject, required: Boolean): FormField {
    val base = FormField(name, o.strOf("title") ?: name, o.strOf("description"), FieldType.UNSUPPORTED, required)
    val def = o.opt("default")
    return when (val type = o.strOf("type")) {
        "string" -> {
            val choices = parseChoices(o)
            if (choices != null) {
                base.copy(type = FieldType.CHOICE, choices = choices, defaultText = (def as? String)?.takeIf { d -> choices.any { c -> c.value == d } })
            } else {
                base.copy(type = FieldType.TEXT, format = o.strOf("format"), minLength = o.intOf("minLength"), maxLength = o.intOf("maxLength"), defaultText = def as? String)
            }
        }
        "number", "integer" -> base.copy(
            type = if (type == "integer") FieldType.INTEGER else FieldType.NUMBER,
            min = o.numOf("minimum"),
            max = o.numOf("maximum"),
            defaultText = (def as? Number)?.let { fmtNum(it.toDouble()) },
        )
        "boolean" -> base.copy(type = FieldType.BOOLEAN, defaultBool = def as? Boolean)
        "array" -> {
            val choices = o.optJSONObject("items")?.let { parseChoices(it) }
            if (choices == null) {
                base
            } else {
                val picked = (def as? JSONArray)?.let { a -> (0 until a.length()).map { i -> a.opt(i).toString() } }
                base.copy(
                    type = FieldType.MULTI,
                    choices = choices,
                    minItems = o.intOf("minItems"),
                    maxItems = o.intOf("maxItems"),
                    defaultMulti = picked?.filter { v -> choices.any { c -> c.value == v } },
                )
            }
        }
        // 没写 type、但给了枚举的，按单选处理
        else -> parseChoices(o)?.let { choices -> base.copy(type = FieldType.CHOICE, choices = choices) } ?: base
    }
}

/** 枚举选项：`enum`（可带 `enumNames` 做显示名），或者 `oneOf` / `anyOf` 里的 `{const, title}`。都没有返回 null。 */
private fun parseChoices(o: JSONObject): List<FormChoice>? {
    o.optJSONArray("enum")?.let { arr ->
        val names = o.optJSONArray("enumNames")
        return (0 until arr.length()).map { i ->
            val v = arr.opt(i).toString()
            FormChoice(v, names?.optString(i)?.takeIf { it.isNotBlank() } ?: v)
        }
    }
    val alt = o.optJSONArray("oneOf") ?: o.optJSONArray("anyOf") ?: return null
    val list = (0 until alt.length()).mapNotNull { i ->
        alt.optJSONObject(i)?.takeIf { c -> c.has("const") }?.let { c ->
            val v = c.optString("const")
            FormChoice(v, c.strOf("title") ?: v)
        }
    }
    return list.takeIf { it.isNotEmpty() }
}

private fun JSONObject.strOf(key: String): String? = if (has(key) && !isNull(key)) optString(key).takeIf { it.isNotBlank() } else null

private fun JSONObject.numOf(key: String): Double? = if (has(key) && !isNull(key)) optDouble(key).takeIf { !it.isNaN() } else null

private fun JSONObject.intOf(key: String): Int? = numOf(key)?.toInt()

/** 数字的显示：整数不带小数点。 */
private fun fmtNum(d: Double): String = if (d % 1.0 == 0.0 && abs(d) < 1e15) d.toLong().toString() else d.toString()

private val EMAIL = Regex("^[^@\\s]+@[^@\\s]+\\.[^@\\s]+$")

private fun formatHint(format: String?): String? = when (format) {
    "email" -> "邮箱，例如 name@example.com"
    "uri" -> "完整网址，例如 https://example.com"
    "date" -> "日期，例如 2026-12-10"
    "date-time" -> "带时区的日期时间，例如 2026-12-10T14:30:00+08:00"
    else -> null
}

private fun rangeHint(f: FormField): String? = when (f.type) {
    FieldType.NUMBER, FieldType.INTEGER -> {
        val range = when {
            f.min != null && f.max != null -> "范围 ${fmtNum(f.min)}～${fmtNum(f.max)}"
            f.min != null -> "不小于 ${fmtNum(f.min)}"
            f.max != null -> "不大于 ${fmtNum(f.max)}"
            else -> null
        }
        listOfNotNull(if (f.type == FieldType.INTEGER) "整数" else null, range).joinToString("，").ifEmpty { null }
    }
    FieldType.TEXT -> when {
        f.minLength != null && f.maxLength != null -> "${f.minLength}～${f.maxLength} 个字"
        f.minLength != null -> "至少 ${f.minLength} 个字"
        f.maxLength != null -> "最多 ${f.maxLength} 个字"
        else -> null
    }
    FieldType.MULTI -> when {
        f.minItems != null && f.maxItems != null -> "选 ${f.minItems}～${f.maxItems} 项"
        f.minItems != null -> "至少选 ${f.minItems} 项"
        f.maxItems != null -> "最多选 ${f.maxItems} 项"
        else -> "可以多选"
    }
    else -> null
}

/** 输入框下面的小字：说明、格式、范围。 */
private fun fieldHint(f: FormField): String? = listOfNotNull(f.description, formatHint(f.format), rangeHint(f)).joinToString(" · ").ifEmpty { null }

private fun textError(f: FormField, v: String): String? {
    val len = v.codePointCount(0, v.length)
    f.minLength?.let { if (len < it) return "至少 $it 个字" }
    f.maxLength?.let { if (len > it) return "最多 $it 个字" }
    val ok = when (f.format) {
        "email" -> EMAIL.matches(v)
        "uri" -> runCatching { URI(v).scheme != null }.getOrDefault(false)
        "date" -> runCatching { LocalDate.parse(v) }.isSuccess
        "date-time" -> runCatching { OffsetDateTime.parse(v) }.isSuccess
        else -> true
    }
    return if (ok) null else "格式不对：要" + (formatHint(f.format) ?: f.format)
}

/**
 * 本地校验并组出 contentJson：一个对象，值只能是字符串、数字、布尔或字符串数组，键都在 schema 里。
 * 返回（各字段的错误，合格时的 JSON）。有错误时 JSON 为 null，什么都不发。
 * 选填、没填的不放进去；布尔按用户眼前看到的开关值放。
 */
internal fun buildFormContent(
    schema: FormSchema,
    texts: Map<String, String>,
    bools: Map<String, Boolean>,
    multis: Map<String, List<String>>,
): Pair<Map<String, String>, String?> {
    val errs = LinkedHashMap<String, String>()
    val out = JSONObject()
    for (f in schema.fields) {
        when (f.type) {
            FieldType.TEXT -> {
                val raw = texts[f.name].orEmpty()
                if (raw.isBlank()) {
                    if (f.required) errs[f.name] = "必填"
                    continue
                }
                // 有格式要求的去掉首尾空白再校验、再发；普通文字照原样
                val v = if (f.format != null) raw.trim() else raw
                val e = textError(f, v)
                if (e != null) errs[f.name] = e else out.put(f.name, v)
            }
            FieldType.CHOICE -> {
                val v = texts[f.name]
                when {
                    v.isNullOrEmpty() -> if (f.required) errs[f.name] = "必选"
                    f.choices.none { it.value == v } -> errs[f.name] = "要从选项里选"
                    else -> out.put(f.name, v)
                }
            }
            FieldType.NUMBER, FieldType.INTEGER -> {
                val s = texts[f.name].orEmpty().trim()
                if (s.isEmpty()) {
                    if (f.required) errs[f.name] = "必填"
                    continue
                }
                val n: Number? = if (f.type == FieldType.INTEGER) s.toLongOrNull() else s.toDoubleOrNull()?.takeIf { it.isFinite() }
                when {
                    n == null -> errs[f.name] = if (f.type == FieldType.INTEGER) "要填整数" else "要填数字"
                    f.min != null && n.toDouble() < f.min -> errs[f.name] = "不能小于 ${fmtNum(f.min)}"
                    f.max != null && n.toDouble() > f.max -> errs[f.name] = "不能大于 ${fmtNum(f.max)}"
                    else -> out.put(f.name, n)
                }
            }
            FieldType.BOOLEAN -> out.put(f.name, bools[f.name] ?: f.defaultBool ?: false)
            FieldType.MULTI -> {
                val picked = multis[f.name].orEmpty().filter { v -> f.choices.any { it.value == v } }
                when {
                    picked.isEmpty() && f.required -> errs[f.name] = "至少选一项"
                    // 选填、一项没选：不放进去
                    picked.isEmpty() -> Unit
                    f.minItems != null && picked.size < f.minItems -> errs[f.name] = "至少选 ${f.minItems} 项"
                    f.maxItems != null && picked.size > f.maxItems -> errs[f.name] = "最多选 ${f.maxItems} 项"
                    else -> out.put(f.name, JSONArray(picked))
                }
            }
            FieldType.UNSUPPORTED -> if (f.required) errs[f.name] = "这一项手机上填不了"
        }
    }
    return errs to if (errs.isEmpty()) out.toString() else null
}

/** 一张表单的填写状态。字段按 schema 的默认值预填；用户改了某一项，那一项的错误先消掉。 */
@Stable
class RemoteFormState internal constructor(internal val schema: FormSchema?) {
    internal val texts = mutableStateMapOf<String, String>()
    internal val bools = mutableStateMapOf<String, Boolean>()
    internal val multis = mutableStateMapOf<String, List<String>>()

    /** 上一次「提交」时本地校验出的错误：字段名 → 说明。 */
    internal var errors by mutableStateOf<Map<String, String>>(emptyMap())
        private set

    init {
        schema?.fields?.forEach { f ->
            f.defaultText?.let { texts[f.name] = it }
            if (f.type == FieldType.BOOLEAN) bools[f.name] = f.defaultBool ?: false
            f.defaultMulti?.let { multis[f.name] = it }
        }
    }

    /** 本地校验：合格返回 contentJson；不合格把错误挂到各字段上，返回 null。 */
    internal fun submit(): String? {
        val s = schema ?: return null
        val (errs, json) = buildFormContent(s, texts, bools, multis)
        errors = errs
        return json
    }

    internal fun clearError(name: String) {
        if (name in errors) errors = errors - name
    }

    /** 点了一个选项：单选再点一次已选的（选填时）就取消；多选按 schema 里的顺序增删。 */
    internal fun pick(f: FormField, value: String) {
        if (f.type == FieldType.MULTI) {
            val cur = multis[f.name].orEmpty()
            val next = if (value in cur) cur - value else cur + value
            multis[f.name] = f.choices.map { it.value }.filter { it in next }
        } else if (texts[f.name] == value && !f.required) {
            texts.remove(f.name)
        } else {
            texts[f.name] = value
        }
        clearError(f.name)
    }

    companion object {
        /** 按提问建一份（form 模式解析 schema；别的模式 schema 为空）。 */
        fun of(request: RemoteElicitation): RemoteFormState =
            RemoteFormState(if (request.mode == MODE_FORM) parseFormSchema(request.schemaJson) else null)
    }
}

@Composable
fun rememberRemoteFormState(request: RemoteElicitation): RemoteFormState = remember(request.requestKey) { RemoteFormState.of(request) }

@Composable
private fun FormBody(form: RemoteFormState, enabled: Boolean) {
    val p = Soul.palette
    val schema = form.schema
    if (schema == null) {
        Text("表单格式看不懂：只能拒绝或取消，或者到电脑上答。", style = Soul.type.caption.copy(color = p.err), modifier = Modifier.testTag("remote_form_unreadable"))
        return
    }
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        schema.title?.let { Text(it, style = Soul.type.subtitle) }
        schema.description?.let { Text(it, style = Soul.type.caption) }
        if (schema.fields.isEmpty()) Text("这张表没有要填的项，点「提交」就是同意。", style = Soul.type.caption)
        schema.fields.forEach { f -> FormFieldView(f, form, enabled) }
        if (schema.fields.any { it.required }) Text("带 * 的是必填项。看一遍、改好再提交。", style = Soul.type.micro)
        if (form.errors.isNotEmpty()) {
            Text(
                "有 ${form.errors.size} 项要改，改好再提交（没有发出去）。",
                style = Soul.type.caption.copy(color = p.err),
                modifier = Modifier.testTag("remote_form_errors"),
            )
        }
    }
}

/** 表单的一项。输入控件的 testTag 是 `remote_field_<字段名>`；选项是 `remote_field_<字段名>_<值>`。 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun FormFieldView(f: FormField, form: RemoteFormState, enabled: Boolean) {
    val p = Soul.palette
    val err = form.errors[f.name]
    val tag = "remote_field_${f.name}"
    when (f.type) {
        FieldType.TEXT, FieldType.NUMBER, FieldType.INTEGER -> {
            // 普通文字可以多行；有格式要求的、数字都是单行
            val multi = f.type == FieldType.TEXT && f.format == null
            val hint = err ?: fieldHint(f)
            OutlinedTextField(
                value = form.texts[f.name].orEmpty(),
                onValueChange = {
                    form.texts[f.name] = it
                    form.clearError(f.name)
                },
                label = { Text(if (f.required) "${f.label} *" else f.label) },
                isError = err != null,
                supportingText = if (hint != null) {
                    { Text(hint) }
                } else {
                    null
                },
                singleLine = !multi,
                maxLines = if (multi) 5 else 1,
                enabled = enabled,
                keyboardOptions = KeyboardOptions(keyboardType = keyboardFor(f)),
                modifier = Modifier.fillMaxWidth().testTag(tag),
            )
        }
        FieldType.CHOICE, FieldType.MULTI -> Column(Modifier.fillMaxWidth().testTag(tag), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            FieldLabel(f)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                f.choices.forEach { c ->
                    val picked = if (f.type == FieldType.MULTI) c.value in form.multis[f.name].orEmpty() else form.texts[f.name] == c.value
                    SoulChip(
                        c.label,
                        selected = picked,
                        onClick = { form.pick(f, c.value) },
                        enabled = enabled,
                        modifier = Modifier.testTag("${tag}_${c.value}"),
                    )
                }
            }
            val note = err ?: if (f.type == FieldType.MULTI) rangeHint(f) else null
            note?.let { Text(it, style = Soul.type.micro.copy(color = if (err != null) p.err else p.textMuted)) }
        }
        FieldType.BOOLEAN -> Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) { FieldLabel(f) }
            Switch(
                checked = form.bools[f.name] ?: false,
                onCheckedChange = { form.bools[f.name] = it },
                enabled = enabled,
                modifier = Modifier.testTag(tag),
            )
        }
        FieldType.UNSUPPORTED -> Column(Modifier.fillMaxWidth().testTag(tag), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            FieldLabel(f)
            Text(
                "这一项的类型手机上填不了" + if (f.required) "（必填：只能拒绝、取消，或者到电脑上答）" else "（选填，不填就是）",
                style = Soul.type.caption.copy(color = p.warn),
            )
            err?.let { Text(it, style = Soul.type.micro.copy(color = p.err)) }
        }
    }
}

/** 字段名（必填带红色 *）和说明。 */
@Composable
private fun FieldLabel(f: FormField) {
    val p = Soul.palette
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(f.label, style = Soul.type.body.copy(fontWeight = FontWeight.Medium))
        if (f.required) Text("*", style = Soul.type.body.copy(color = p.err, fontWeight = FontWeight.Bold))
    }
    f.description?.let { Text(it, style = Soul.type.micro) }
}

private fun keyboardFor(f: FormField): KeyboardType = when {
    f.type == FieldType.INTEGER -> KeyboardType.Number
    f.type == FieldType.NUMBER -> KeyboardType.Decimal
    f.format == "email" -> KeyboardType.Email
    f.format == "uri" -> KeyboardType.Uri
    else -> KeyboardType.Text
}
