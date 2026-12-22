package dev.agentsoul.mobile.ui.settings

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.components.Toasts
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulThemeId
import dev.agentsoul.mobile.ui.theme.ThemePrefs
import dev.agentsoul.mobile.ui.theme.community.CommunityTheme
import dev.agentsoul.mobile.ui.theme.community.CommunityThemes
import dev.agentsoul.mobile.ui.theme.community.SoulthemeAudit
import dev.agentsoul.mobile.ui.theme.community.SoulthemeReport
import dev.agentsoul.mobile.ui.theme.community.ThemeSlots
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/*
 * 外观页「社区主题」卡（U-14）：导入 .soultheme 包或 manifest.json → 本地审核 → 通过了存下来、可以应用和删除。
 * - 审核报告分三块：拦下（有就不能导入）、提醒、已忽略（手机不加载的背景图、字体等）；包的完整性（sha256）一律写「未校验」。
 * - 和旗舰主题重名的直接拒（审核里报 R2_BUILTIN_ID_COLLISION）；和已导入的重名，问一句要不要覆盖。最多存 8 套。
 * - 调试包多一个「从内置样本导入」（UI 测试用，不用选文件）。
 * 测试标签：community_card、community_import、community_sample、community_report、community_report_ok、
 * community_overwrite、community_item_<id>、community_apply_<id>、community_delete_<id>。
 */

/** 内置样本（调试包「从内置样本导入」用）：一套能过审的浅色主题。 */
internal const val SAMPLE_SOULTHEME = """{
  "schema": "agentsoul.soultheme/v1",
  "manifest": {
    "schema": "agentsoul.theme/v1",
    "id": "sample-paper",
    "name": "样本纸页 · Sample Paper",
    "shortLabel": "纸页",
    "author": "agentsoul-sample",
    "version": "1.0.0",
    "colorScheme": "light",
    "tokens": {
      "surface": { "void": "#F4F1EA", "canvas": "#F4F1EA", "card": "#FFFFFF", "elevated": "#FFFFFF", "input": "#FFFFFF", "code": "#F7F3EB" },
      "text": { "primary": "#1D232C", "secondary": "#3B4656", "muted": "#5D6878", "code": "#1D232C" },
      "accent": { "primary": "#00557A", "secondary": "#6A3E8C", "highlight": "#00557A", "warm": "#8A4B12" },
      "semantic": { "ok": "#1E6B3A", "warn": "#8A5A00", "err": "#A12B2B", "info": "#2B5A8A" },
      "border": { "subtle": "#C9CFD8", "default": "#8C97A6" }
    },
    "surface": { "style": "paper", "radiusPx": 10, "borderWidthPx": 1 },
    "backdrop": { "mode": "minimal", "image": null }
  },
  "assets": {},
  "sha256": "0000000000000000000000000000000000000000000000000000000000000000"
}"""

/** 选文件时读多少字节：多读 1 字节，超过 256 KB 的直接按「太大」处理，不把大文件整个读进内存。 */
private const val READ_LIMIT = SoulthemeAudit.MAX_BYTES + 1

@Composable
fun CommunityThemeCard() {
    val ctx = LocalContext.current
    val store = remember { CommunityThemes.get(ctx) }
    val prefsStore = remember { ThemePrefs.get(ctx) }
    val prefs by prefsStore.state.collectAsState()
    val list by store.list.collectAsState()
    val scope = rememberCoroutineScope()
    var report by remember { mutableStateOf<SoulthemeReport?>(null) }
    var overwrite by remember { mutableStateOf<CommunityTheme?>(null) }
    val builtin = remember { SoulThemeId.entries.map { it.slug }.toSet() }

    fun runAudit(raw: String) {
        scope.launch {
            report = withContext(Dispatchers.Default) { SoulthemeAudit.audit(raw, builtin) }
        }
    }

    fun save(t: CommunityTheme) {
        if (store.save(t)) {
            Toasts.show("已导入「${t.name}」")
        } else {
            Toasts.show("社区主题最多存 ${CommunityThemes.MAX} 套：先删掉一套再导入", ok = false)
        }
    }

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            val raw = withContext(Dispatchers.IO) {
                try {
                    ctx.contentResolver.openInputStream(uri)?.use { input ->
                        val buf = ByteArray(READ_LIMIT)
                        var n = 0
                        while (n < READ_LIMIT) {
                            val r = input.read(buf, n, READ_LIMIT - n)
                            if (r < 0) break
                            n += r
                        }
                        String(buf, 0, n, Charsets.UTF_8)
                    }
                } catch (e: Exception) {
                    null
                }
            }
            if (raw == null) Toasts.show("读不出这个文件", ok = false) else runAudit(raw)
        }
    }

    SoulCard(Modifier.fillMaxWidth().testTag("community_card")) {
        CardTitle("社区主题") { Text("${list.size} / ${CommunityThemes.MAX}", style = Soul.type.caption) }
        Text(
            "导入别人做的主题包（.soultheme 或 manifest.json）。导入前在本机审核文字对比度和结构，过了才能用；" +
                "手机只用色板和圆角，背景图、字体、立绘不加载。",
            style = Soul.type.caption,
        )
        list.forEach { t -> CommunityRow(t, applied = prefs.communityId == t.id, onApply = {
            prefsStore.setCommunity(t.id)
            Toasts.show("已应用「${t.name}」")
        }, onDelete = {
            if (prefs.communityId == t.id) prefsStore.setCommunity(null)
            store.delete(t.id)
            Toasts.show("已删除「${t.name}」")
        }) }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(onClick = { picker.launch(arrayOf("application/json", "application/octet-stream", "*/*")) }, modifier = Modifier.testTag("community_import")) {
                Text("导入主题包…")
            }
            if (dev.agentsoul.mobile.BuildConfig.DEBUG) {
                TextButton(onClick = { runAudit(SAMPLE_SOULTHEME) }, modifier = Modifier.testTag("community_sample")) { Text("从内置样本导入") }
            }
        }
    }

    report?.let { r ->
        AlertDialog(
            onDismissRequest = { report = null },
            title = { Text(if (r.ok) "审核通过" else "没有通过审核") },
            text = { ReportBody(r) },
            confirmButton = {
                if (r.ok && r.theme != null) {
                    TextButton(onClick = {
                        report = null
                        // 上面 if 里已经判过 r.theme 不是 null
                        val t = r.theme
                        if (store.exists(t.id)) overwrite = t else save(t)
                    }, modifier = Modifier.testTag("community_report_ok")) { Text("导入") }
                } else {
                    TextButton(onClick = { report = null }) { Text("知道了") }
                }
            },
            dismissButton = { if (r.ok) TextButton(onClick = { report = null }) { Text("算了") } },
            modifier = Modifier.testTag("community_report"),
        )
    }

    overwrite?.let { t ->
        AlertDialog(
            onDismissRequest = { overwrite = null },
            title = { Text("覆盖已导入的主题？") },
            text = { Text("已经有一套 id 为「${t.id}」的社区主题。覆盖后用新导入的色板，原来那套不保留。") },
            confirmButton = {
                TextButton(onClick = {
                    overwrite = null
                    save(t)
                }, modifier = Modifier.testTag("community_overwrite")) { Text("覆盖") }
            },
            dismissButton = { TextButton(onClick = { overwrite = null }) { Text("算了") } },
        )
    }
}

@Composable
private fun CommunityRow(t: CommunityTheme, applied: Boolean, onApply: () -> Unit, onDelete: () -> Unit) {
    val p = Soul.palette
    val pal = remember(t) { CommunityThemes.palette(t) }
    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(pal.surface1)
            .padding(10.dp)
            .testTag("community_item_${t.id}"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        // 色板小样：画布、卡片、强调色、主文字
        Row(horizontalArrangement = Arrangement.spacedBy(3.dp)) {
            listOf(ThemeSlots.CANVAS, ThemeSlots.CARD, ThemeSlots.ACCENT_PRIMARY, ThemeSlots.TEXT_PRIMARY).forEach { s ->
                Box(Modifier.size(12.dp).clip(CircleShape).background(t.colors[s]?.let { Color(it.toInt()) } ?: Color.Transparent))
            }
        }
        Column(Modifier.weight(1f)) {
            Text(t.name, style = Soul.type.body.copy(color = pal.textPrimary, fontWeight = if (applied) FontWeight.Bold else FontWeight.Normal))
            Text(
                listOf(if (t.isLight) "浅色" else "深色", t.author, t.version).filter { it.isNotBlank() }.joinToString(" · "),
                style = Soul.type.micro.copy(color = pal.textSecondary),
            )
        }
        SemanticBadge("社区", p.accentSecondary)
        if (applied) {
            SemanticBadge("使用中", p.ok)
        } else {
            TextButton(onClick = onApply, modifier = Modifier.testTag("community_apply_${t.id}")) { Text("应用") }
        }
        TextButton(onClick = onDelete, modifier = Modifier.testTag("community_delete_${t.id}")) { Text("删除", color = p.err) }
    }
}

@Composable
private fun ReportBody(r: SoulthemeReport) {
    val p = Soul.palette
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        r.theme?.let { t -> Text("「${t.name}」 · ${if (t.isLight) "浅色" else "深色"}" + (t.author.takeIf { it.isNotBlank() }?.let { " · $it" } ?: ""), style = Soul.type.body) }
        if (r.blockers.isNotEmpty()) {
            Text("拦下（${r.blockers.size}）", style = Soul.type.caption.copy(color = p.err, fontWeight = FontWeight.Bold))
            r.blockers.take(12).forEach { Text("· ${it.message}（${it.code}）", style = Soul.type.micro.copy(color = p.err)) }
        }
        if (r.advisories.isNotEmpty()) {
            Text("提醒（${r.advisories.size}）", style = Soul.type.caption.copy(color = p.warn, fontWeight = FontWeight.Bold))
            r.advisories.take(8).forEach { Text("· ${it.message}", style = Soul.type.micro) }
        }
        if (r.ignored.isNotEmpty()) {
            Text("已忽略（手机不加载）", style = Soul.type.caption.copy(fontWeight = FontWeight.Bold))
            Text(r.ignored.joinToString("、"), style = Soul.type.micro)
        }
        if (r.isPackage) Text("未校验完整性：这一版不核对主题包的 sha256。", style = Soul.type.micro.copy(color = p.textMuted))
    }
}
