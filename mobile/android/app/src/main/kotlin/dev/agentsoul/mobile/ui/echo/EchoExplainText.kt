package dev.agentsoul.mobile.ui.echo

import java.util.Locale

/** 命中的内容面（FFI 20 §1.20 C）：dialogue 不打标签，injection「系统注入」，secondhand_transcript「转录」，认不出的原样。 */
fun contentClassLabel(c: String): String? = when (c) {
    "dialogue", "" -> null
    "injection" -> "系统注入"
    "secondhand_transcript" -> "转录"
    else -> c
}

/**
 * 检索白盒归因（U-20，UI-CONTRACT §1.19 B）的纯文字规则。界面和单测共用；iOS EchoExplainText.swift、鸿蒙 EchoExplainText.ets 是同一套。
 * 手机的检索只有一路：n-gram 词面，加上时间加分。没有向量、精排、2-hop，抽屉里不造这几路的数。
 */
object EchoExplainText {
    /** 分数保留两位。 */
    fun score(x: Double): String = String.format(Locale.ROOT, "%.2f", x)

    /** 匹配方式：phrase 整串命中、terms 按词命中（命中 m / 共 n 个词）。 */
    fun matchLine(matchKind: String, matched: Long, total: Long): String = when (matchKind) {
        "phrase" -> "整串命中"
        "terms" -> "按词命中：$matched / $total 个词"
        else -> "$matchKind：$matched / $total"
    }

    /** 最终分的算式：「词面 0.67 + 时间 0.10 = 0.77」；没有时间加分时只写词面。 */
    fun formula(lexical: Double, temporal: Double, total: Double): String =
        if (temporal == 0.0) "词面 ${score(lexical)} = ${score(total)}"
        else "词面 ${score(lexical)} + 时间 ${score(temporal)} = ${score(total)}"

    /** 时间加分的原因；null 表示查询里没有时间意图（不显示这一行）。 */
    fun temporalReason(r: String?): String? = when (r) {
        null -> null
        "in_window" -> "在查询的时间范围内，加分"
        "outside_window" -> "不在查询的时间范围内"
        "no_time" -> "这条没有时间，不加分"
        else -> r
    }

    /** 走了哪几路：ngram → 词面，temporal → 时间。 */
    fun channels(list: List<String>): String = list.joinToString(" + ") {
        when (it) {
            "ngram" -> "词面（n-gram）"
            "temporal" -> "时间加分"
            else -> it
        }
    }.ifEmpty { "词面（n-gram）" }

    /** 没命中的词有几个（内核只给命中的词表，没中的只算个数）。 */
    fun missed(matched: Long, total: Long): Long = (total - matched).coerceAtLeast(0)

    /** CRAG 裁决的说法；这一版内核恒为 null。 */
    fun verdictLabel(v: String?): String? = when (v) {
        null -> null
        "correct" -> "结果可信"
        "ambiguous" -> "结果存疑，建议换个说法再查"
        "incorrect" -> "结果不相关"
        else -> v
    }

    /** 解析出的时间窗：「时间窗：12-01 ～ 12-08（上周）」；起止都没有时返回 null。 */
    fun temporalWindow(startMs: Long?, endMs: Long?, phrases: List<String>, zone: java.time.ZoneId = java.time.ZoneId.systemDefault()): String? {
        if (startMs == null && endMs == null) return null
        val f = java.time.format.DateTimeFormatter.ofPattern("MM-dd HH:mm")
        fun d(ms: Long) = java.time.Instant.ofEpochMilli(ms).atZone(zone).format(f)
        val range = "${startMs?.let(::d) ?: "不限"} ～ ${endMs?.let(::d) ?: "现在"}"
        val ph = phrases.filter { it.isNotBlank() }.joinToString("、")
        return "时间窗：$range" + if (ph.isNotEmpty()) "（$ph）" else ""
    }
}
