package dev.agentsoul.mobile.ui.theme.community

import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow

/*
 * 导入社区主题包的本地审核（U-14，照电脑端 v4.2.4 src/web/theme-audit.mjs 的三红线，手机只做其中一部分）。
 * 纯逻辑、不碰 Android，JVM 单测直接跑；iOS SoulthemeAudit.swift、鸿蒙 SoulthemeAudit.ets 是同一套。
 *
 * 认两种文件：
 * - .soultheme 包：{ schema: agentsoul.soultheme/v1 或 v1.1, manifest: {...}, assets: {...}, sha256 }；
 * - 单独的清单 manifest.json：{ schema: agentsoul.theme/v1 或 v1.1, id, name, colorScheme, tokens, surface, ... }。
 *
 * 做的（拦下 = blocker，提醒 = advisory）：
 * - 解析：严格 JSON，重复键直接拒（同电脑端 parseJsonRejectDuplicateKeys）；文件不超过 256 KB；
 * - R2 的清单头部：危险键（__proto__ / constructor / prototype）、schema、id 格式、保留 id、和手机 12 套旗舰重名、
 *   包和清单的 schema 配对；colorScheme 写了就必须是 dark 或 light，没写按画布亮度自动判断（U-39，照电脑端 v4.2.5 运行时）；
 * - R1：核心色值齐全；正文 / 次要文字 / 强调色在画布和卡片上 ≥ 4.5（主文字 < 7 提醒）；代码文字 ≥ 4.5；
 *   边框 ≥ 1.65；输入框、浮层上的主文字 ≥ 4.5；弱化文字 ≥ 3（< 4.5 提醒）。不查 tokens.controls（手机不用这组）；
 * - R3：名称 1..80 字、短标签 ≤ 16 字（> 8 提醒）、surface.style、圆角 / 模糊 / 边框宽 / 切角等的范围、切角四个数。
 * 不做（照「已忽略」列给用户看）：背景图、环境光和渐变、字体、SVG、外部资源、包里的资源、伴随立绘、动效覆盖、
 *   v1.2 的界面壳声明 shell_profile（U-38，手机没有壳层）。
 * 不校验包的 sha256（RFC 8785 规范化在三端很难做到逐字节一致），报告里写「未校验完整性」。
 *
 * 标准答案：用电脑端 theme-audit.mjs 跑 21 份仓库清单和 20 个自造坏样本生成（src/test/resources/soultheme/fixtures.json），
 * 单测逐条比对「拦下」和「提醒」的代码。
 */

/** 一条审核结果。 */
data class AuditIssue(val code: String, val path: String, val message: String)

/** 审核报告。ok = 没有拦截项；theme 在 ok 时才有。 */
data class SoulthemeReport(
    val blockers: List<AuditIssue>,
    val advisories: List<AuditIssue>,
    /** 手机上不加载、直接忽略的部分（给人看的一句话）。 */
    val ignored: List<String>,
    /** 是 .soultheme 包（不是单独的清单）。包的完整性（sha256）一律没校验。 */
    val isPackage: Boolean,
    val theme: CommunityTheme?,
) {
    val ok: Boolean get() = blockers.isEmpty()
}

/** 审核通过、要存下来的主题：色值都已经解析成 ARGB。 */
data class CommunityTheme(
    val id: String,
    val name: String,
    val shortLabel: String,
    val isLight: Boolean,
    val author: String,
    val version: String,
    /** 槽位 → ARGB（0xAARRGGBB）。槽位名见 [ThemeSlots]。 */
    val colors: Map<String, Long>,
    val radiusPx: Float,
    val borderWidthPx: Float,
)

object ThemeSlots {
    const val VOID = "surface.void"
    const val CANVAS = "surface.canvas"
    const val CARD = "surface.card"
    const val ELEVATED = "surface.elevated"
    const val INPUT = "surface.input"
    const val CODE_BG = "surface.code"
    const val GLASS = "surface.glass"
    const val GLASS_STRONG = "surface.glassStrong"
    const val TEXT_PRIMARY = "text.primary"
    const val TEXT_SECONDARY = "text.secondary"
    const val TEXT_MUTED = "text.muted"
    const val TEXT_CODE = "text.code"
    const val ACCENT_PRIMARY = "accent.primary"
    const val ACCENT_SECONDARY = "accent.secondary"
    const val ACCENT_HIGHLIGHT = "accent.highlight"
    const val ACCENT_WARM = "accent.warm"
    const val OK = "semantic.ok"
    const val WARN = "semantic.warn"
    const val ERR = "semantic.err"
    const val INFO = "semantic.info"
    const val BORDER_SUBTLE = "border.subtle"
    const val BORDER_DEFAULT = "border.default"
    const val BORDER_GLOW = "border.glow"
    const val SEAL = "decor.seal"

    /** 要存下来的槽位（都是纯色或带透明度的颜色；渐变、光晕这类 CSS 不收）。 */
    val ALL = listOf(
        VOID, CANVAS, CARD, ELEVATED, INPUT, CODE_BG, GLASS, GLASS_STRONG,
        TEXT_PRIMARY, TEXT_SECONDARY, TEXT_MUTED, TEXT_CODE,
        ACCENT_PRIMARY, ACCENT_SECONDARY, ACCENT_HIGHLIGHT, ACCENT_WARM,
        OK, WARN, ERR, INFO, BORDER_SUBTLE, BORDER_DEFAULT, BORDER_GLOW, SEAL,
    )
}

object SoulthemeAudit {
    const val MAX_BYTES = 256 * 1024
    const val TEXT_MIN = 4.5
    const val FLAGSHIP_ADVISORY = 7.0
    const val BORDER_MIN = 1.65
    const val MUTED_MIN = 3.0

    private const val THEME_V1 = "agentsoul.theme/v1"
    private const val THEME_V11 = "agentsoul.theme/v1.1"
    private const val PKG_V1 = "agentsoul.soultheme/v1"
    private const val PKG_V11 = "agentsoul.soultheme/v1.1"
    private val ID_RE = Regex("^[a-z0-9][a-z0-9_-]{0,63}$")
    private val FORBIDDEN_KEYS = setOf("__proto__", "constructor", "prototype")
    private val RESERVED_IDS = setOf(
        "exports", "pr-submissions", "_exports", "_pr-submissions", "_internal", "backups", "staging", "tmp", "cache", "store", "runtime",
    )
    private val SURFACE_STYLES = setOf("glass", "liquid-glass", "paper", "chamfer", "bookmark", "double-rim", "solid")
    private val GEOMETRY = listOf(
        Triple("radiusPx", 0.0, 36.0),
        Triple("glassBlurPx", 0.0, 48.0),
        Triple("borderWidthPx", 0.5, 4.0),
        Triple("chamferPx", 0.0, 24.0),
        Triple("doubleRimInsetPx", 0.0, 12.0),
        Triple("noiseAmount", 0.0, 0.2),
    )

    /** 审核一份文件的原文。builtinIds：手机旗舰主题的 id（重名一律拒）。 */
    fun audit(raw: String, builtinIds: Set<String>): SoulthemeReport {
        val blockers = mutableListOf<AuditIssue>()
        val advisories = mutableListOf<AuditIssue>()
        val ignored = mutableListOf<String>()
        fun block(code: String, path: String, msg: String) {
            blockers += AuditIssue(code, path, msg)
        }

        val text = raw.removePrefix("\uFEFF")
        if (text.toByteArray(Charsets.UTF_8).size > MAX_BYTES) {
            block("R2_MANIFEST_OVERSIZED", "/", "文件超过 256 KB")
            return SoulthemeReport(blockers, advisories, ignored, false, null)
        }
        val root = try {
            StrictJson.parse(text)
        } catch (e: StrictJson.ParseError) {
            block("JSON_INVALID", "/", "不是合法的 JSON：${e.message}")
            return SoulthemeReport(blockers, advisories, ignored, false, null)
        }
        @Suppress("UNCHECKED_CAST")
        val top = root as? Map<String, Any?> ?: run {
            block("R2_MANIFEST_NOT_OBJECT", "/", "文件内容必须是一个 JSON 对象")
            return SoulthemeReport(blockers, advisories, ignored, false, null)
        }
        if (hasDangerousKey(top, 0)) block("R2_DANGEROUS_KEYS", "/", "含有 __proto__ / constructor / prototype 这类危险键")

        // .soultheme 包：拆出 manifest，资源一律忽略
        val pkgSchema = top["schema"] as? String
        val isPackage = pkgSchema?.startsWith("agentsoul.soultheme/") == true
        @Suppress("UNCHECKED_CAST")
        val manifest: Map<String, Any?> = if (isPackage) {
            if (pkgSchema != PKG_V1 && pkgSchema != PKG_V11) block("UNSUPPORTED_PACKAGE_SCHEMA", "/schema", "不认识的主题包版本：$pkgSchema")
            val m = top["manifest"] as? Map<String, Any?>
            if (m == null) {
                block("PACKAGE_MANIFEST_MISSING", "/manifest", "主题包里没有清单（manifest）")
                return SoulthemeReport(blockers, advisories, ignored, true, null)
            }
            if (pkgSchema == PKG_V1 && m["schema"] != THEME_V1) block("R2_SCHEMA_PAIR_MISMATCH", "/manifest/schema", "v1 的包要配 v1 的清单")
            if (pkgSchema == PKG_V11 && m["schema"] != THEME_V11) block("R2_SCHEMA_PAIR_MISMATCH", "/manifest/schema", "v1.1 的包要配 v1.1 的清单")
            (top["assets"] as? Map<*, *>)?.takeIf { it.isNotEmpty() }?.let { ignored += "包里的资源（${it.size} 个：图片、字体等）" }
            m
        } else {
            top
        }

        val schema = manifest["schema"]
        if (schema != THEME_V1 && schema != THEME_V11) block("UNSUPPORTED_THEME_SCHEMA", "/schema", "不认识的主题清单版本：$schema")

        val id = (manifest["id"] as? String)?.trim().orEmpty()
        when {
            !ID_RE.matches(id) || id in FORBIDDEN_KEYS -> block("R2_INVALID_THEME_ID", "/id", "主题 id「$id」不合规：只能用小写字母、数字、- 和 _，最长 64 个字")
            id.lowercase() in RESERVED_IDS -> block("R2_RESERVED_THEME_ID", "/id", "主题 id「$id」是保留字")
            id in builtinIds -> block("R2_BUILTIN_ID_COLLISION", "/id", "主题 id「$id」和内置旗舰主题重名")
        }

        // 明暗：写了就要是 dark / light（不分大小写），没写（顶层和 meta 里都没有）按画布亮度判断，同电脑端运行时
        @Suppress("UNCHECKED_CAST")
        val meta = manifest["meta"] as? Map<String, Any?>
        val schemeDeclared = manifest.containsKey("colorScheme") || meta?.containsKey("colorScheme") == true
        val scheme = (if (manifest.containsKey("colorScheme")) manifest["colorScheme"] else meta?.get("colorScheme"))
            .let { (it as? String)?.trim()?.lowercase() }
        if (schemeDeclared && scheme != "dark" && scheme != "light") {
            block("MOBILE_COLOR_SCHEME_INVALID", "/colorScheme", "colorScheme 要写 dark 或 light；不写的话按画布亮度自动判断")
        }

        @Suppress("UNCHECKED_CAST")
        val tokens = manifest["tokens"] as? Map<String, Any?> ?: emptyMap()
        val colors = redline1(tokens, blockers, advisories)
        redline3(manifest, blockers, advisories)

        // 手机不加载的部分
        @Suppress("UNCHECKED_CAST")
        val backdrop = manifest["backdrop"] as? Map<String, Any?>
        if (backdrop != null && (backdrop["image"] != null || backdrop["fallbackAsset"] != null)) ignored += "背景图"
        if (backdrop != null && (backdrop["ambient"] != null || backdrop["scrim"] != null)) ignored += "环境光和遮罩渐变"
        if (manifest["fonts"] != null || manifest["typography"] != null) ignored += "字体"
        (manifest["externalAssets"] as? Map<*, *>)?.takeIf { it.isNotEmpty() }?.let { ignored += "外部资源（${it.size} 个）" }
        if (manifest["companion"] != null || manifest["sceneSlots"] != null) ignored += "伴随立绘和场景"
        if (manifest["motion"] != null) ignored += "动效设置（手机按自己的动效档）"
        if (manifest["preview"] != null) ignored += "预览图"
        if (manifest["shell_profile"] != null || manifest["shellProfile"] != null) ignored += "界面壳声明（shell_profile，手机没有壳层）"
        if (tokens["controls"] != null) ignored += "控件配色（tokens.controls，手机控件跟主色走）"
        if ((tokens["accent"] as? Map<*, *>)?.let { it["gradient"] != null || it["glow"] != null } == true) ignored += "强调色渐变和光晕"

        val theme = if (blockers.isEmpty() && colors != null) {
            @Suppress("UNCHECKED_CAST")
            val surf = manifest["surface"] as? Map<String, Any?> ?: emptyMap()
            CommunityTheme(
                id = id,
                name = (manifest["name"] as? String)?.trim().orEmpty(),
                shortLabel = (manifest["shortLabel"] as? String)?.trim().orEmpty(),
                isLight = if (schemeDeclared) scheme == "light" else inferLight(tokens),
                author = (manifest["author"] as? String)?.trim().orEmpty().take(80),
                version = (manifest["version"] as? String)?.trim().orEmpty().take(32),
                colors = colors,
                radiusPx = num(surf["radiusPx"])?.toFloat() ?: 12f,
                borderWidthPx = num(surf["borderWidthPx"])?.toFloat() ?: 1f,
            )
        } else {
            null
        }
        return SoulthemeReport(blockers, advisories, ignored, isPackage, theme)
    }

    /** R1：返回各槽位解析好的颜色（核心色缺了返回 null）。 */
    private fun redline1(tokens: Map<String, Any?>, blockers: MutableList<AuditIssue>, advisories: MutableList<AuditIssue>): Map<String, Long>? {
        fun group(name: String): Map<*, *> = tokens[name] as? Map<*, *> ?: emptyMap<String, Any?>()
        val surface = group("surface")
        val text = group("text")
        val accent = group("accent")
        val border = group("border")
        val canvasRaw = parseColor(surface["canvas"])
        val cardRaw = parseColor(surface["card"])
        val primaryRaw = parseColor(text["primary"])
        val secondaryRaw = parseColor(text["secondary"])
        val accentRaw = parseColor(accent["primary"])
        if (canvasRaw == null || cardRaw == null || primaryRaw == null || secondaryRaw == null || accentRaw == null) {
            blockers += AuditIssue("R1_CORE_TOKENS_MISSING", "/tokens", "缺少核心色值（surface.canvas、surface.card、text.primary、text.secondary、accent.primary）")
            return null
        }
        val black = Rgba(0.0, 0.0, 0.0, 1.0)
        val canvas = if (canvasRaw.a < 1) compositeOver(canvasRaw, black) else canvasRaw
        val card = if (cardRaw.a < 1) compositeOver(cardRaw, canvas) else cardRaw
        val pairs = listOf(
            Triple("/tokens/text/primary", primaryRaw, canvas) to true,
            Triple("/tokens/text/primary", primaryRaw, card) to true,
            Triple("/tokens/text/secondary", secondaryRaw, canvas) to false,
            Triple("/tokens/text/secondary", secondaryRaw, card) to false,
            Triple("/tokens/accent/primary", accentRaw, canvas) to false,
            Triple("/tokens/accent/primary", accentRaw, card) to false,
        )
        for ((p, isPrimary) in pairs) {
            val r = contrastRatio(p.second, p.third)
            if (r < TEXT_MIN) {
                blockers += AuditIssue("R1_TEXT_CONTRAST", p.first, "对比度 ${fmt(r)}:1，低于 $TEXT_MIN:1")
            } else if (r < FLAGSHIP_ADVISORY && isPrimary) {
                advisories += AuditIssue("R1_FLAGSHIP_CONTRAST_ADVISORY", p.first, "对比度 ${fmt(r)}:1，旗舰标准建议 ≥ 7:1")
            }
        }
        val codeText = parseColor(text["code"]) ?: primaryRaw
        val codeBgRaw = parseColor(surface["code"]) ?: canvas
        val codeBg = if (codeBgRaw.a < 1) compositeOver(codeBgRaw, canvas) else codeBgRaw
        val codeRatio = contrastRatio(codeText, codeBg)
        if (codeRatio < TEXT_MIN) {
            blockers += AuditIssue("R1_CODE_TEXT_CONTRAST", "/tokens/text/code", "代码文字对比度 ${fmt(codeRatio)}:1，低于 $TEXT_MIN:1")
        } else if (codeRatio < FLAGSHIP_ADVISORY) {
            advisories += AuditIssue("R1_FLAGSHIP_CODE_CONTRAST_ADVISORY", "/tokens/text/code", "代码文字对比度 ${fmt(codeRatio)}:1，旗舰标准建议 ≥ 7:1")
        }
        val borderRaw = parseColor(border["default"])
        if (borderRaw == null) {
            blockers += AuditIssue("R1_BORDER_DEFAULT_MISSING", "/tokens/border/default", "缺少 border.default")
        } else {
            val onCanvas = contrastRatio(borderRaw, canvas)
            val onCard = contrastRatio(borderRaw, card)
            if (onCanvas < BORDER_MIN) blockers += AuditIssue("R1_BORDER_CONTRAST", "/tokens/border/default", "边框在画布上对比度 ${fmt(onCanvas)}:1，低于 $BORDER_MIN:1")
            if (onCard < BORDER_MIN) blockers += AuditIssue("R1_BORDER_CONTRAST", "/tokens/border/default", "边框在卡片上对比度 ${fmt(onCard)}:1，低于 $BORDER_MIN:1")
        }
        val inputRaw = parseColor(surface["input"]) ?: canvas
        val input = if (inputRaw.a < 1) compositeOver(inputRaw, canvas) else inputRaw
        val elevatedRaw = parseColor(surface["elevated"]) ?: card
        val elevated = if (elevatedRaw.a < 1) compositeOver(elevatedRaw, card) else elevatedRaw
        val muted = parseColor(text["muted"]) ?: secondaryRaw
        val onInput = contrastRatio(primaryRaw, input)
        val onElevated = contrastRatio(primaryRaw, elevated)
        val mutedOnCard = contrastRatio(muted, card)
        val mutedOnInput = contrastRatio(muted, input)
        if (onInput < TEXT_MIN) blockers += AuditIssue("R1_INPUT_TEXT_CONTRAST", "/tokens/surface/input", "输入框上主文字对比度 ${fmt(onInput)}:1，低于 $TEXT_MIN:1")
        if (onElevated < TEXT_MIN) blockers += AuditIssue("R1_ELEVATED_TEXT_CONTRAST", "/tokens/surface/elevated", "浮层上主文字对比度 ${fmt(onElevated)}:1，低于 $TEXT_MIN:1")
        if (mutedOnCard < MUTED_MIN) {
            blockers += AuditIssue("R1_MUTED_TEXT_CONTRAST", "/tokens/text/muted", "弱化文字在卡片上对比度 ${fmt(mutedOnCard)}:1，低于 $MUTED_MIN:1")
        } else if (mutedOnCard < TEXT_MIN) {
            advisories += AuditIssue("R1_MUTED_TEXT_ADVISORY", "/tokens/text/muted", "弱化文字在卡片上对比度 ${fmt(mutedOnCard)}:1，正文建议 ≥ $TEXT_MIN:1")
        }
        if (mutedOnInput < MUTED_MIN) blockers += AuditIssue("R1_MUTED_INPUT_CONTRAST", "/tokens/text/muted", "弱化文字在输入框上对比度 ${fmt(mutedOnInput)}:1，低于 $MUTED_MIN:1")

        // 存下来的颜色：能解析的槽位都收（不能解析的、渐变之类不收，映射时用兜底）
        val out = linkedMapOf<String, Long>()
        for (slot in ThemeSlots.ALL) {
            val (g, k) = slot.split('.', limit = 2)
            parseColor((tokens[g] as? Map<*, *>)?.get(k))?.let { out[slot] = it.toArgb() }
        }
        return out
    }

    private fun redline3(manifest: Map<String, Any?>, blockers: MutableList<AuditIssue>, advisories: MutableList<AuditIssue>) {
        val name = (manifest["name"] as? String)?.trim().orEmpty()
        if (name.isEmpty() || name.length > 80) blockers += AuditIssue("R3_NAME_LENGTH", "/name", "名称要 1 到 80 个字（现在 ${name.length} 个）")
        val short = (manifest["shortLabel"] as? String)?.trim().orEmpty()
        if (short.isNotEmpty()) {
            if (short.length > 16 || short.any { it == '\r' || it == '\n' || it == '\t' }) {
                blockers += AuditIssue("R3_SHORT_LABEL_TOO_LONG", "/shortLabel", "短标签最多 16 个字（现在 ${short.length} 个）")
            } else if (short.length > 8) {
                advisories += AuditIssue("R3_SHORT_LABEL_RECOMMENDED_LENGTH", "/shortLabel", "短标签超过 8 个字，窄的地方会被截断")
            }
        }
        val surf = manifest["surface"] as? Map<*, *> ?: emptyMap<String, Any?>()
        surf["style"]?.let { s -> if (s.toString() !in SURFACE_STYLES) blockers += AuditIssue("R3_SURFACE_STYLE_UNSUPPORTED", "/surface/style", "不认识的 surface.style：$s") }
        for ((field, lo, hi) in GEOMETRY) {
            val v = surf[field] ?: continue
            val n = num(v)
            if (n == null || n < lo || n > hi) blockers += AuditIssue("R3_GEOMETRY_OUT_OF_RANGE", "/surface/$field", "surface.$field 要在 $lo 到 $hi 之间（现在 $v）")
        }
        surf["chamferCorners"]?.let { c ->
            val list = c as? List<*>
            if (list == null || list.size != 4 || list.any { x -> num(x)?.let { it < 0 || it > 24 } ?: true }) {
                blockers += AuditIssue("R3_CHAMFER_CORNERS_INVALID", "/surface/chamferCorners", "surface.chamferCorners 要是 4 个 0 到 24 之间的数")
            }
        }
    }

    private fun hasDangerousKey(v: Any?, depth: Int): Boolean {
        if (depth > 12) return false
        return when (v) {
            is Map<*, *> -> v.entries.any { (k, x) -> k in FORBIDDEN_KEYS || hasDangerousKey(x, depth + 1) }
            is List<*> -> v.any { hasDangerousKey(it, depth + 1) }
            else -> false
        }
    }

    /** JSON 里的数（Long / Double）或数字字符串 → Double；JS 的 Number(x) 只对这几种给有限值。 */
    private fun num(v: Any?): Double? = when (v) {
        is Number -> v.toDouble().takeIf { it.isFinite() }
        is String -> v.trim().toDoubleOrNull()?.takeIf { it.isFinite() }
        else -> null
    }

    private fun fmt(r: Double): String = String.format(java.util.Locale.ROOT, "%.2f", r)

    // —— 颜色（同电脑端 parseColor / compositeOver / relativeLuminance / contrastRatio）——

    data class Rgba(val r: Double, val g: Double, val b: Double, val a: Double) {
        fun toArgb(): Long {
            fun c(x: Double) = x.coerceIn(0.0, 255.0).let { Math.round(it) }
            val alpha = Math.round(a.coerceIn(0.0, 1.0) * 255)
            return (alpha shl 24) or (c(r) shl 16) or (c(g) shl 8) or c(b)
        }
    }

    private val RGB_RE = Regex("""^rgba?\(\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)(?:\s*,\s*([+-]?\d*(?:\.\d+)?))?\s*\)$""", RegexOption.IGNORE_CASE)
    private val HEX_RE = Regex("^[0-9a-fA-F]+$")

    fun parseColor(input: Any?): Rgba? {
        val s = (input as? String)?.trim() ?: return null
        if (s.isEmpty()) return null
        if (s.startsWith("#")) {
            val h = s.substring(1)
            if (!HEX_RE.matches(h)) return null
            fun x(i: Int, len: Int): Double = h.substring(i, i + len).let { if (len == 1) "$it$it" else it }.toInt(16).toDouble()
            return when (h.length) {
                3 -> Rgba(x(0, 1), x(1, 1), x(2, 1), 1.0)
                4 -> Rgba(x(0, 1), x(1, 1), x(2, 1), x(3, 1) / 255)
                6 -> Rgba(x(0, 2), x(2, 2), x(4, 2), 1.0)
                8 -> Rgba(x(0, 2), x(2, 2), x(4, 2), x(6, 2) / 255)
                else -> null
            }
        }
        val m = RGB_RE.matchEntire(s) ?: return null
        val r = m.groupValues[1].toDoubleOrNull() ?: return null
        val g = m.groupValues[2].toDoubleOrNull() ?: return null
        val b = m.groupValues[3].toDoubleOrNull() ?: return null
        val aText = m.groups[4]?.value
        // JS 的 Number('') 是 0：rgba(1,2,3,) 这种写法电脑端当透明度 0
        val a = if (aText == null) 1.0 else if (aText.isEmpty()) 0.0 else aText.toDoubleOrNull() ?: return null
        if (r !in 0.0..255.0 || g !in 0.0..255.0 || b !in 0.0..255.0 || a !in 0.0..1.0) return null
        return Rgba(r, g, b, a)
    }

    fun compositeOver(fg: Rgba, bg: Rgba): Rgba {
        val alpha = fg.a.coerceIn(0.0, 1.0)
        if (alpha >= 0.999) return fg.copy(a = 1.0)
        val inv = 1 - alpha
        return Rgba(fg.r * alpha + bg.r * inv, fg.g * alpha + bg.g * inv, fg.b * alpha + bg.b * inv, 1.0)
    }

    /** 没写 colorScheme 时判断明暗：画布（没有就用 surface.void）的相对亮度 ≥ 0.5 算浅色；都没有按深色（电脑端缺省深海）。 */
    fun inferLight(tokens: Map<String, Any?>): Boolean {
        val surface = tokens["surface"] as? Map<*, *> ?: return false
        val bg = parseColor(surface["canvas"]) ?: parseColor(surface["void"]) ?: return false
        return luminance(bg) >= 0.5
    }

    private fun luminance(c: Rgba): Double {
        fun lin(v: Double): Double {
            val s = v.coerceIn(0.0, 255.0) / 255
            return if (s <= 0.04045) s / 12.92 else ((s + 0.055) / 1.055).pow(2.4)
        }
        return 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
    }

    fun contrastRatio(fgIn: Rgba, bgIn: Rgba): Double {
        val bg = if (bgIn.a < 1) compositeOver(bgIn, Rgba(0.0, 0.0, 0.0, 1.0)) else bgIn
        val fg = if (fgIn.a < 1) compositeOver(fgIn, bg) else fgIn
        val l1 = luminance(fg)
        val l2 = luminance(bg)
        return (max(l1, l2) + 0.05) / (min(l1, l2) + 0.05)
    }
}

/**
 * 严格的 JSON 解析：同一个对象里重复的键直接报错（电脑端 parseJsonRejectDuplicateKeys），嵌套最多 64 层。
 * 对象 → LinkedHashMap，数组 → List，数 → Long（整数）或 Double，字符串、true / false、null 照原样。
 */
object StrictJson {
    class ParseError(msg: String) : Exception(msg)

    fun parse(text: String): Any? {
        val p = Parser(text)
        p.ws()
        val v = p.value(0)
        p.ws()
        if (p.i != text.length) throw ParseError("第 ${p.i} 个字符后面还有多余的内容")
        return v
    }

    private class Parser(val s: String) {
        var i = 0

        fun ws() {
            while (i < s.length && (s[i] == ' ' || s[i] == '\n' || s[i] == '\r' || s[i] == '\t')) i++
        }

        fun value(depth: Int): Any? {
            if (depth > 64) throw ParseError("嵌套太深")
            if (i >= s.length) throw ParseError("意外的结尾")
            return when (val c = s[i]) {
                '{' -> obj(depth)
                '[' -> arr(depth)
                '"' -> str()
                't' -> lit("true", true)
                'f' -> lit("false", false)
                'n' -> lit("null", null)
                else -> if (c == '-' || c in '0'..'9') number() else throw ParseError("第 $i 个字符不认识：$c")
            }
        }

        fun lit(word: String, v: Any?): Any? {
            if (!s.startsWith(word, i)) throw ParseError("第 $i 个字符附近不认识")
            i += word.length
            return v
        }

        fun obj(depth: Int): Map<String, Any?> {
            i++
            val m = LinkedHashMap<String, Any?>()
            ws()
            if (i < s.length && s[i] == '}') {
                i++
                return m
            }
            while (true) {
                ws()
                if (i >= s.length || s[i] != '"') throw ParseError("第 $i 个字符处要一个键名")
                val k = str()
                if (m.containsKey(k)) throw ParseError("重复的键：$k")
                ws()
                if (i >= s.length || s[i] != ':') throw ParseError("第 $i 个字符处缺冒号")
                i++
                ws()
                m[k] = value(depth + 1)
                ws()
                if (i < s.length && s[i] == ',') {
                    i++
                    continue
                }
                if (i < s.length && s[i] == '}') {
                    i++
                    return m
                }
                throw ParseError("第 $i 个字符处要逗号或右花括号")
            }
        }

        fun arr(depth: Int): List<Any?> {
            i++
            val out = ArrayList<Any?>()
            ws()
            if (i < s.length && s[i] == ']') {
                i++
                return out
            }
            while (true) {
                ws()
                out += value(depth + 1)
                ws()
                if (i < s.length && s[i] == ',') {
                    i++
                    continue
                }
                if (i < s.length && s[i] == ']') {
                    i++
                    return out
                }
                throw ParseError("第 $i 个字符处要逗号或右方括号")
            }
        }

        fun str(): String {
            i++
            val b = StringBuilder()
            while (true) {
                if (i >= s.length) throw ParseError("字符串没有结尾")
                val c = s[i++]
                when {
                    c == '"' -> return b.toString()
                    c == '\\' -> {
                        if (i >= s.length) throw ParseError("字符串没有结尾")
                        when (val e = s[i++]) {
                            '"' -> b.append('"')
                            '\\' -> b.append('\\')
                            '/' -> b.append('/')
                            'b' -> b.append('\b')
                            'f' -> b.append('\u000C')
                            'n' -> b.append('\n')
                            'r' -> b.append('\r')
                            't' -> b.append('\t')
                            'u' -> {
                                if (i + 4 > s.length) throw ParseError("\\u 转义不完整")
                                val h = s.substring(i, i + 4)
                                b.append(h.toIntOrNull(16)?.toChar() ?: throw ParseError("\\u 转义不对：$h"))
                                i += 4
                            }
                            else -> throw ParseError("不认识的转义：\\$e")
                        }
                    }
                    c < ' ' -> throw ParseError("字符串里有控制字符")
                    else -> b.append(c)
                }
            }
        }

        fun number(): Any {
            val start = i
            if (s[i] == '-') i++
            while (i < s.length && s[i] in '0'..'9') i++
            var frac = false
            if (i < s.length && s[i] == '.') {
                frac = true
                i++
                while (i < s.length && s[i] in '0'..'9') i++
            }
            if (i < s.length && (s[i] == 'e' || s[i] == 'E')) {
                frac = true
                i++
                if (i < s.length && (s[i] == '+' || s[i] == '-')) i++
                while (i < s.length && s[i] in '0'..'9') i++
            }
            val t = s.substring(start, i)
            if (t == "-" || t.isEmpty()) throw ParseError("第 $start 个字符处数字不对")
            return if (frac) t.toDoubleOrNull() ?: throw ParseError("数字不对：$t") else t.toLongOrNull() ?: t.toDouble()
        }
    }
}
