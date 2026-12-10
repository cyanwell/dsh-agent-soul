package dev.agentsoul.mobile.ui.usage

import dev.agentsoul.mobile.core.TurnOrigin
import dev.agentsoul.mobile.core.UsageGroup
import dev.agentsoul.mobile.core.UsageTotals
import java.time.LocalDate
import java.time.OffsetDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

// 用量与价格页共用的小工具（UI-CONTRACT §1.17 D）。只管怎么显示，怎么算由内核定。

/** 输入 + 输出。缓存命中、思考是不是已经含在里面由服务商的口径决定，这里不再加，免得重复算。 */
internal fun UsageTotals.tokens(): Long = promptTokens.toLong() + completionTokens.toLong()

/** 币种符号。空串表示币种不明，只写数不写符号。 */
internal fun currencySymbol(currency: String?): String = when (currency?.uppercase(Locale.ROOT)) {
    null, "" -> ""
    "CNY" -> "¥"
    "USD" -> "$"
    else -> "$currency "
}

/**
 * 花费：`¥0.42`；不到一分写四位小数，再小写 `<¥0.0001`；没有价目（cost 或币种为 null）写「—」。
 * [currency] 传空串表示币种不明，只写数。
 */
internal fun fmtMoney(cost: Double?, currency: String?): String {
    if (cost == null || currency == null) return "—"
    val s = currencySymbol(currency)
    return when {
        cost <= 0.0 -> "${s}0"
        cost < 0.0001 -> "<${s}0.0001"
        cost < 0.01 -> s + String.format(Locale.ROOT, "%.4f", cost)
        cost < 10_000 -> s + String.format(Locale.ROOT, "%.2f", cost)
        else -> s + String.format(Locale.ROOT, "%,.0f", cost)
    }
}

/** token 数：一万以内原样，往上写「1.2 万」「3.45 亿」。 */
internal fun fmtTokens(n: Long): String = when {
    n < 10_000 -> n.toString()
    n < 100_000_000 -> String.format(Locale.ROOT, "%.1f 万", n / 10_000.0)
    else -> String.format(Locale.ROOT, "%.2f 亿", n / 100_000_000.0)
}

/** 耗时：一秒以内写毫秒，往上写秒。 */
internal fun fmtLatency(ms: Long): String = if (ms < 1000) "$ms 毫秒" else String.format(Locale.ROOT, "%.1f 秒", ms / 1000.0)

/** 文件大小。 */
internal fun fmtBytes(n: Long): String = when {
    n < 1024 -> "$n B"
    n < 1024 * 1024 -> String.format(Locale.ROOT, "%.1f KB", n / 1024.0)
    n < 1024L * 1024 * 1024 -> String.format(Locale.ROOT, "%.1f MB", n / 1024.0 / 1024.0)
    else -> String.format(Locale.ROOT, "%.2f GB", n / 1024.0 / 1024.0 / 1024.0)
}

private val TIME_FMT = DateTimeFormatter.ofPattern("MM-dd HH:mm:ss")
private val DATE_TIME_FMT = DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm")
internal val DAY_FMT: DateTimeFormatter = DateTimeFormatter.ofPattern("MM-dd")

/** ISO 时间换成本机时区的「12-09 14:03:27」；解析不了就原样给。 */
internal fun fmtTime(iso: String): String = try {
    OffsetDateTime.parse(iso).atZoneSameInstant(ZoneId.systemDefault()).format(TIME_FMT)
} catch (e: Exception) {
    iso
}

/** ISO 时间换成本机时区的「2026-12-09 14:03」；解析不了就原样给。 */
internal fun fmtDateTime(iso: String): String = try {
    OffsetDateTime.parse(iso).atZoneSameInstant(ZoneId.systemDefault()).format(DATE_TIME_FMT)
} catch (e: Exception) {
    iso
}

/** 发起方的中文名。 */
internal fun originLabel(o: TurnOrigin): String = when (o) {
    TurnOrigin.USER -> "对话"
    TurnOrigin.RESUME -> "续跑"
    TurnOrigin.AUTONOMY -> "自主"
    else -> o.name.lowercase(Locale.ROOT)
}

/** 按发起方分组时，行的 key 是协议里的英文代码，换成中文；认不出的照内核给的 label。 */
internal fun originKeyLabel(key: String, label: String): String = when (key.lowercase(Locale.ROOT)) {
    "user" -> "对话"
    "resume" -> "续跑"
    "autonomy" -> "自主"
    else -> label.ifBlank { key }
}

/** 区间预设。`since` / `until` 是本地日期，闭区间（契约 §1.17 D）。 */
enum class UsagePreset(val label: String) {
    TODAY("今天"),
    LAST_7("近 7 天"),
    LAST_30("近 30 天"),
    THIS_MONTH("本月"),
    ;

    fun span(today: LocalDate): Pair<LocalDate, LocalDate> = when (this) {
        TODAY -> today to today
        LAST_7 -> today.minusDays(6) to today
        LAST_30 -> today.minusDays(29) to today
        THIS_MONTH -> today.withDayOfMonth(1) to today
    }
}

/** 分组页签。 */
internal val GROUP_TABS: List<Pair<UsageGroup, String>> = listOf(
    UsageGroup.DAY to "按天",
    UsageGroup.MODEL to "模型",
    UsageGroup.PROVIDER to "供应商",
    UsageGroup.SESSION to "会话",
    UsageGroup.ORIGIN to "发起方",
)
