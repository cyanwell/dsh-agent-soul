package dev.agentsoul.mobile.ui.echo

import dev.agentsoul.mobile.core.EchoSurface
import java.time.Instant
import java.time.LocalDateTime
import java.time.OffsetDateTime
import java.time.ZoneId

/** Preserve each index's own ordering. Scores from different engines have different units. */
internal fun mergeEvidence(
    local: List<UnifiedEchoHit>,
    desktop: List<UnifiedEchoHit>,
    limit: UInt,
): List<UnifiedEchoHit> {
    val result = mutableListOf<UnifiedEchoHit>()
    val n = limit.coerceAtMost(200u).toInt()
    val device = local.distinctBy { it.ptr }
    val remote = desktop.distinctBy { it.ptr }
    for (i in 0 until maxOf(device.size, remote.size)) {
        if (result.size >= n) break
        remote.getOrNull(i)?.let(result::add)
        if (result.size >= n) break
        device.getOrNull(i)?.let(result::add)
    }
    return result
}

internal fun echoFilterInstant(value: String?): Instant? {
    if (value.isNullOrBlank()) return null
    return runCatching { OffsetDateTime.parse(value).toInstant() }.getOrNull()
        ?: runCatching { LocalDateTime.parse(value).atZone(ZoneId.systemDefault()).toInstant() }.getOrNull()
}

internal fun desktopEvidenceInRange(
    hit: UnifiedEchoHit,
    form: EchoForm,
    since: Instant?,
): Boolean {
    if (form.onlySession || form.scope == EchoScope.LOCAL) return false
    if (form.surfaces.isNotEmpty() && hit.surface !in form.surfaces) return false
    if (since == null || hit.surface == EchoSurface.DOCS) return true
    return echoFilterInstant(hit.t)?.let { !it.isBefore(since) } ?: false
}

internal fun EchoForm.selectScope(next: EchoScope): EchoForm =
    if (next == EchoScope.PC) copy(scope = next, onlySession = false, surfaces = surfaces - EchoSurface.DOCS)
    else copy(scope = next, onlySession = onlySession && next == EchoScope.LOCAL)

internal fun EchoForm.selectSession(): EchoForm =
    if (onlySession) copy(onlySession = false)
    else copy(onlySession = true, scope = EchoScope.LOCAL)

internal fun pcStatusNote(scope: EchoScope, online: Boolean, mode: String?, note: String?): String? {
    if (scope == EchoScope.LOCAL) return null
    if (online && mode != "timeout") return note?.takeIf(String::isNotBlank)
    val why = if (mode == "timeout") "电脑主库检索超时" else "连接不到电脑主库"
    return if (scope == EchoScope.PC) "$why。当前只查电脑，没有查询本机。" else "$why，本次只显示本机结果。"
}
