package dev.agentsoul.mobile.ui.ark

import android.app.Application
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.AnnotatedString
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.AgentSoulApp
import dev.agentsoul.mobile.core.ArkRestoreReport
import dev.agentsoul.mobile.core.ArkVerifyReport
import dev.agentsoul.mobile.core.BundleKind
import dev.agentsoul.mobile.core.ReadOnlyLevel
import dev.agentsoul.mobile.core.SoulEngine
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.ui.EngineVm
import dev.agentsoul.mobile.ui.ErrorLine
import dev.agentsoul.mobile.ui.describe
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.Hairline
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.components.Toasts
import dev.agentsoul.mobile.ui.displayRef
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import dev.agentsoul.mobile.ui.usage.fmtBytes
import dev.agentsoul.mobile.ui.usage.fmtDateTime
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import java.io.File
import java.io.IOException

/** 复制进度：每复制这么多字节刷新一次界面。 */
private const val PROGRESS_STEP = 512L * 1024

/** 正在把选中的文件复制进 App 的缓存目录。[total] 是系统报的大小，拿不到时为 null。 */
data class ArkCopying(val name: String, val copied: Long, val total: Long?)

/** 引擎只读时的说明（契约 §1.17 E：整体只读时还原报 ReadOnly）。 */
private fun readOnlyText(code: String, detail: String): String =
    "引擎现在是只读的（$code：$detail），不让写任何东西，所以不能还原。" +
        "只读一般是数据目录出了问题，原因见页面顶部的只读横幅。照它处理好，再把 App 彻底关掉再打开；只读解除了再来还原。"

/** 种类的中文名。 */
internal fun bundleKindLabel(k: BundleKind): String = when (k) {
    BundleKind.MOBILE_EXPORT -> "手机导出包"
    BundleKind.DESKTOP_LEDGER_JSONL -> "电脑端账本文件（mo-ledger.jsonl）"
    BundleKind.UNKNOWN -> "认不出来"
}

/** 认得出来、校验也过了，才给还原按钮。 */
private fun restorable(r: ArkVerifyReport): Boolean = r.kind != BundleKind.UNKNOWN && r.ok

/** 手机导出包还原后重启引擎（EngineHolder.restartEngine）的进度。 */
sealed interface ArkRestart {
    object Running : ArkRestart
    /** [note] 是新引擎打开时的换根说明（BootstrapReport.restoreNote），可能为空。 */
    data class Done(val note: String?) : ArkRestart
    data class Failed(val message: String) : ArkRestart
}

class ArkRestoreVm(app: Application) : EngineVm(app) {
    private val _restart = MutableStateFlow<ArkRestart?>(null)
    val restart: StateFlow<ArkRestart?> = _restart.asStateFlow()
    private val _copying = MutableStateFlow<ArkCopying?>(null)
    val copying: StateFlow<ArkCopying?> = _copying.asStateFlow()
    private val _picked = MutableStateFlow<String?>(null)
    /** 选中文件的显示名。 */
    val picked: StateFlow<String?> = _picked.asStateFlow()
    private val _verify = MutableStateFlow<ArkVerifyReport?>(null)
    val verify: StateFlow<ArkVerifyReport?> = _verify.asStateFlow()
    private val _dryRun = MutableStateFlow<ArkRestoreReport?>(null)
    val dryRun: StateFlow<ArkRestoreReport?> = _dryRun.asStateFlow()
    private val _result = MutableStateFlow<ArkRestoreReport?>(null)
    val result: StateFlow<ArkRestoreReport?> = _result.asStateFlow()
    private val _readOnly = MutableStateFlow<String?>(null)
    /** 只读说明：校验时查到整体只读，或者还原时撞上 ReadOnly。非空时不给还原。 */
    val readOnly: StateFlow<String?> = _readOnly.asStateFlow()

    /** 复制进缓存的那份。用完（还原成功、校验不过、换文件、离开页面）就删。 */
    @Volatile
    private var staged: File? = null

    /** 放在引擎的缓存根（cacheDir/agentsoul）下面，契约要求 path 是 App 复制进缓存目录的文件。 */
    private fun importDir() = File(getApplication<Application>().cacheDir, "agentsoul/ark-import")

    private fun dropStaged() {
        staged?.delete()
        staged = null
    }

    private fun clearReports() {
        _verify.value = null
        _dryRun.value = null
        _result.value = null
        _readOnly.value = null
        _picked.value = null
        _restart.value = null
    }

    private fun checkReadOnly(e: SoulEngine) {
        val ro = e.readOnlyState()
        _readOnly.value = if (ro != null && ro.level == ReadOnlyLevel.WHOLE) readOnlyText(ro.code, ro.reason) else null
    }

    /** 选好文件：复制进缓存（IO 线程，流式，大文件也不占内存）→ `arkVerify` 只读检查。 */
    fun pick(uri: Uri) = io { e ->
        dismissError()
        dropStaged()
        clearReports()
        val resolver = getApplication<Application>().contentResolver
        var name: String? = null
        var size: Long? = null
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
            if (c.moveToFirst()) {
                val ni = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (ni >= 0 && !c.isNull(ni)) name = c.getString(ni)
                val si = c.getColumnIndex(OpenableColumns.SIZE)
                if (si >= 0 && !c.isNull(si)) size = c.getLong(si)
            }
        }
        val shown = name ?: uri.lastPathSegment ?: "选中的文件"
        _picked.value = shown
        // 上次没删干净的（比如复制到一半 App 被杀）一并清掉
        val dir = importDir()
        dir.deleteRecursively()
        dir.mkdirs()
        // 文件名只留安全字符，保留扩展名（.tar / .jsonl）
        val safe = shown.replace(Regex("[^A-Za-z0-9._-]"), "_").trim('.', '_').takeLast(80)
        val dest = File(dir, "import-" + safe.ifEmpty { "file" })
        _copying.value = ArkCopying(shown, 0, size)
        try {
            val input = resolver.openInputStream(uri) ?: throw IOException("系统没给出这个文件的内容")
            input.use { ins ->
                dest.outputStream().use { out ->
                    val buf = ByteArray(64 * 1024)
                    var copied = 0L
                    var shownAt = 0L
                    while (true) {
                        val n = ins.read(buf)
                        if (n < 0) break
                        out.write(buf, 0, n)
                        copied += n
                        if (copied - shownAt >= PROGRESS_STEP) {
                            shownAt = copied
                            _copying.value = ArkCopying(shown, copied, size)
                            // 离开页面就停下来
                            currentCoroutineContext().ensureActive()
                        }
                    }
                }
            }
        } catch (x: IOException) {
            dest.delete()
            throw IOException("没能把文件复制进来：${x.message ?: x.javaClass.simpleName}")
        } catch (x: Throwable) {
            dest.delete()
            throw x
        } finally {
            _copying.value = null
        }
        staged = dest
        val report = try {
            e.arkVerify(dest.absolutePath)
        } catch (x: Throwable) {
            dropStaged()
            throw x
        }
        _verify.value = report
        checkReadOnly(e)
        // 认不出来或者校验没过：不给还原，复制的那份也就用不上了
        if (!restorable(report)) dropStaged()
    }

    /** 演练：只校验、只统计，一个字节都不写。 */
    fun dryRun() = io { e ->
        val f = staged ?: return@io
        _dryRun.value = null
        try {
            _dryRun.value = e.arkRestore(f.absolutePath, true)
        } catch (x: SoulException.ReadOnly) {
            _readOnly.value = readOnlyText(x.code, x.detail)
        }
    }

    /** 真的还原（用户在确认框里点了确认才调）。成功后删掉缓存里那份；失败了留着，处理好可以再试。 */
    fun restore() = io { e ->
        val f = staged ?: return@io
        try {
            val r = e.arkRestore(f.absolutePath, false)
            _result.value = r
            dropStaged()
            if (r.restartRequired) {
                Toasts.show("还原已备好，正在重启引擎")
                restartNow()
            } else {
                Toasts.show("已并进 ${r.importedRows} 行")
            }
        } catch (x: SoulException.ReadOnly) {
            _readOnly.value = readOnlyText(x.code, x.detail)
        }
    }

    /**
     * 关掉引擎再打开（UI-CONTRACT §1.17 H）：新引擎打开时才把现在的数据挪去备份、换上包里的。
     * 在跑的回合会被取消；别的页面收到引擎代数变化会自己整页重载。
     */
    private suspend fun restartNow() {
        _restart.value = ArkRestart.Running
        _restart.value = try {
            holder.restartEngine()
            ArkRestart.Done(holder.lastRestoreNote)
        } catch (x: kotlinx.coroutines.CancellationException) {
            throw x
        } catch (x: Exception) {
            ArkRestart.Failed(if (x is SoulException) describe(x) else x.message ?: x.javaClass.simpleName)
        }
    }

    /** 重启没成功时再试一次。 */
    fun retryRestart() = io { _ -> restartNow() }

    private val _backupDeleted = MutableStateFlow(false)
    /** 还原前挪出去的旧数据已经删掉了。 */
    val backupDeleted: StateFlow<Boolean> = _backupDeleted.asStateFlow()

    /**
     * 删掉还原前挪出去的旧数据（用户在确认框里点了才调）。手机上用户看不到 filesDir，不给这个按钮就删不掉，空间一直占着。
     * 三道保护：引擎已经用新数据重开；目录名带 `.before-restore-`；目录就在数据根旁边（filesDir 下一层），别处的一概不删。
     */
    fun deleteBackup(path: String) = io { _ ->
        if (_restart.value !is ArkRestart.Done) {
            Toasts.show("引擎还没用新数据重开，先不删")
            return@io
        }
        val done = deleteRestoreBackup(path, getApplication<Application>().filesDir)
        _backupDeleted.value = done
        Toasts.show(if (done) "旧数据的备份已删掉" else "没删：这不是还原留下的备份目录，或者没删干净")
    }

    /** 不还原了：删掉复制的那份，清掉报告。 */
    fun clear() = io { _ ->
        dropStaged()
        clearReports()
    }

    override fun onCleared() {
        val f = staged
        staged = null
        // onCleared 在主线程上：删文件放到后台
        if (f != null) (getApplication<Application>() as AgentSoulApp).appScope.launch { f.delete() }
        super.onCleared()
    }
}

/**
 * 灵魂方舟 → 从文件还原（完整性审计 C22，UI-CONTRACT §1.17 E）。
 * SAF 选文件 → 复制进缓存 → `arkVerify` 显示报告 → 演练 → 确认框 → `arkRestore`。
 * 认得两种文件：本 App 导出的包（MobileExport）、电脑端方舟里的 mo-ledger.jsonl（DesktopLedgerJsonl）。
 */
@Composable
fun ArkRestoreSection(ledgerName: String, modifier: Modifier = Modifier, vm: ArkRestoreVm = viewModel()) {
    val copying by vm.copying.collectAsStateWithLifecycle()
    val picked by vm.picked.collectAsStateWithLifecycle()
    val verify by vm.verify.collectAsStateWithLifecycle()
    val dryRun by vm.dryRun.collectAsStateWithLifecycle()
    val result by vm.result.collectAsStateWithLifecycle()
    val restart by vm.restart.collectAsStateWithLifecycle()
    val readOnly by vm.readOnly.collectAsStateWithLifecycle()
    val busy by vm.busy.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    var confirm by rememberSaveable { mutableStateOf(false) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri -> if (uri != null) vm.pick(uri) }
    val p = Soul.palette
    SoulCard(modifier.fillMaxWidth().testTag("ark_restore")) {
        CardTitle("从文件还原")
        Text(
            "认得两种文件：本 App 导出的方舟包；电脑端方舟里的账本文件 mo-ledger.jsonl。先只读检查，再演练一遍看会写什么，你确认了才真的写。",
            style = Soul.type.caption,
        )
        Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m), verticalAlignment = Alignment.CenterVertically) {
            Button(
                onClick = { picker.launch(arrayOf("*/*")) },
                enabled = !busy && copying == null,
                modifier = Modifier.testTag("ark_pick"),
            ) { Text(if (verify == null && result == null) "选文件" else "换一个文件") }
            if (verify != null || result != null) {
                TextButton(onClick = { vm.clear() }, enabled = !busy, modifier = Modifier.testTag("ark_clear")) { Text("不还原了") }
            }
        }
        copying?.let { c ->
            Column(Modifier.testTag("ark_copying"), verticalArrangement = Arrangement.spacedBy(SoulSpacing.xs)) {
                val total = c.total
                Text(
                    "正在把「${c.name}」复制进 App：${fmtBytes(c.copied)}" + (total?.let { " / ${fmtBytes(it)}" } ?: ""),
                    style = Soul.type.caption,
                )
                if (total != null && total > 0) {
                    LinearProgressIndicator(progress = { (c.copied.toFloat() / total).coerceIn(0f, 1f) }, modifier = Modifier.fillMaxWidth())
                } else {
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                }
            }
        }
        ErrorLine(err) { vm.dismissError() }
        readOnly?.let { Text(it, style = Soul.type.caption.copy(color = p.err), modifier = Modifier.testTag("ark_readonly")) }

        verify?.let { r -> VerifyView(r, picked, ledgerName) }

        val v = verify
        if (v != null && restorable(v) && result == null) {
            Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
                OutlinedButton(onClick = { vm.dryRun() }, enabled = !busy, modifier = Modifier.testTag("ark_dry_run")) { Text("先演练一遍") }
                Button(
                    onClick = { confirm = true },
                    // 先演练、看过会写什么，才能确认；只读时不给
                    enabled = !busy && dryRun != null && readOnly == null,
                    modifier = Modifier.testTag("ark_restore_button"),
                ) { Text("确认还原") }
            }
            if (dryRun == null) Text("先演练一遍，看过会写什么，才能确认还原。", style = Soul.type.micro)
        }
        dryRun?.let { d -> if (result == null) DryRunView(d) }
        val backupDeleted by vm.backupDeleted.collectAsStateWithLifecycle()
        result?.let { r -> ResultView(r, restart, backupDeleted, onRetryRestart = vm::retryRestart, onDeleteBackup = vm::deleteBackup) }
    }

    val v = verify
    if (confirm && v != null) {
        val mobile = v.kind == BundleKind.MOBILE_EXPORT
        AlertDialog(
            onDismissRequest = { confirm = false },
            title = { Text(if (mobile) "用这个包换掉现在的数据？" else "把电脑端账本并进来？") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(SoulSpacing.s), modifier = Modifier.testTag("ark_confirm_text")) {
                    if (mobile) {
                        Text("· 现在这台手机上的数据（书房、账本、会话等）会整个挪到一个备份目录，再换上包里的。备份目录在哪，还原后会写出来。", style = Soul.type.body)
                        Text("· 本机的供应商、密钥、连接电脑这些设置保留，不跟着包走。", style = Soul.type.body)
                        Text("· 包要是从别的手机导出的，里面不带 API Key：还原后要在这台手机上重新输入。", style = Soul.type.body)
                        Text(
                            "· 确认后会自动重启引擎（几秒钟），正在跑的回合会被取消；重启时现在的数据整个进备份，再换上包里的。",
                            style = Soul.type.body.copy(color = p.warn),
                        )
                    } else {
                        Text("· 只追加：按导入批次并进本机账本，原有的条目一条不动。", style = Soul.type.body)
                        Text("· 同一个文件导第二次什么都不写。", style = Soul.type.body)
                        Text("· 导进来的行不参与主导和承诺的判定。", style = Soul.type.body)
                        Text("· 账本只能追加，导进来的撤不掉。不用重启，当场生效。", style = Soul.type.body.copy(color = p.warn))
                    }
                }
            },
            dismissButton = { TextButton(onClick = { confirm = false }, modifier = Modifier.testTag("ark_confirm_cancel")) { Text("先不") } },
            confirmButton = {
                TextButton(onClick = {
                    confirm = false
                    vm.restore()
                }, modifier = Modifier.testTag("ark_confirm_ok")) { Text("确认还原") }
            },
        )
    }
}

/** 一行「名目：值」。 */
@Composable
private fun Field(label: String, value: String) {
    Row {
        Text("$label：", style = Soul.type.caption)
        Text(value, style = Soul.type.caption.copy(color = Soul.palette.textPrimary))
    }
}

/** `arkVerify` 的报告。 */
@Composable
private fun VerifyView(r: ArkVerifyReport, picked: String?, ledgerName: String) {
    val p = Soul.palette
    Column(Modifier.fillMaxWidth().testTag("ark_verify"), verticalArrangement = Arrangement.spacedBy(SoulSpacing.xs)) {
        Hairline()
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
            Text("检查结果", style = Soul.type.subtitle)
            if (restorable(r)) SemanticBadge("可以还原", p.ok) else SemanticBadge("不能还原", p.err)
        }
        picked?.let { Field("文件", it) }
        Field("种类", bundleKindLabel(r.kind))
        if (r.kind == BundleKind.UNKNOWN) {
            Text("认不出这个文件。只认本 App 导出的方舟包，和电脑端方舟里的 mo-ledger.jsonl。", style = Soul.type.caption.copy(color = p.err))
        }
        Field("备注", r.label?.takeIf { it.isNotBlank() } ?: "（没写）")
        Field("创建时间", r.createdAt?.let { fmtDateTime(it) } ?: "—")
        Field("大小", fmtBytes(r.bytes.toLong()) + "，${r.files} 个文件")
        Field("账本", "${r.ledgerRows} 行")
        if (r.kind != BundleKind.DESKTOP_LEDGER_JSONL) Field("会话", "${r.sessions} 个")
        Field(
            "清单",
            when (r.manifestOk) {
                null -> "没有清单"
                true -> "每个文件的 sha256 都对得上"
                false -> "对不上：包可能坏了或被改过"
            },
        )
        if (r.problems.isNotEmpty()) {
            Text("问题（${r.problems.size}）：", style = Soul.type.caption.copy(color = p.err))
            r.problems.take(20).forEach { Text("· $it", style = Soul.type.caption.copy(color = p.err)) }
            if (r.problems.size > 20) Text("……还有 ${r.problems.size - 20} 条", style = Soul.type.caption)
        }
        if (r.blocked.isNotEmpty()) {
            Text(
                "扫到 ${r.blocked.size} 处疑似密钥，整个拦下：\n" +
                    r.blocked.take(8).joinToString("\n") { "· ${displayRef(it.location, ledgerName)}（${it.kind}）" },
                style = Soul.type.caption.copy(color = p.err),
                modifier = Modifier.testTag("ark_verify_blocked"),
            )
        }
    }
}

/** 演练结果：会写什么，一个字节都还没写。 */
@Composable
private fun DryRunView(d: ArkRestoreReport) {
    val p = Soul.palette
    Column(Modifier.fillMaxWidth().testTag("ark_dry_run_report"), verticalArrangement = Arrangement.spacedBy(SoulSpacing.xs)) {
        Hairline()
        Text("演练结果（什么都还没写）", style = Soul.type.subtitle)
        when (d.kind) {
            BundleKind.DESKTOP_LEDGER_JSONL -> {
                Text("会并进 ${d.importedRows} 行，跳过 ${d.skippedRows} 行（本机已经有的）。", style = Soul.type.body)
                if (d.importedRows.toLong() == 0L) Text("没有新东西：这个文件之前导过了，再导一次什么都不会写。", style = Soul.type.caption)
            }
            else -> {
                Text("会换上包里的 ${d.restoredFiles} 个文件，账本 ${d.importedRows} 行" + (if (d.skippedRows.toLong() > 0) "，跳过 ${d.skippedRows} 行" else "") + "。", style = Soul.type.body)
                if (d.restartRequired) Text("还原后要重启引擎才生效。", style = Soul.type.caption.copy(color = p.warn))
            }
        }
        d.problems.take(20).forEach { Text("· $it", style = Soul.type.caption.copy(color = p.warn)) }
    }
}

/** 真还原之后的结果。要重启时写清楚怎么做、备份在哪。 */
@Composable
private fun ResultView(
    r: ArkRestoreReport,
    restart: ArkRestart?,
    backupDeleted: Boolean,
    onRetryRestart: () -> Unit,
    onDeleteBackup: (String) -> Unit,
) {
    val p = Soul.palette
    val clipboard = LocalClipboardManager.current
    var askDelete by rememberSaveable { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth().testTag("ark_result"), verticalArrangement = Arrangement.spacedBy(SoulSpacing.xs)) {
        Hairline()
        if (r.restartRequired) {
            when (restart) {
                null, ArkRestart.Running -> Text(
                    "还原已经备好，正在重启引擎（几秒钟）……",
                    style = Soul.type.subtitle,
                    modifier = Modifier.testTag("ark_restarting"),
                )
                is ArkRestart.Done -> {
                    Text("引擎已经重开，换上了包里的数据。", style = Soul.type.subtitle.copy(color = p.ok), modifier = Modifier.testTag("ark_restarted"))
                    restart.note?.takeIf { it.isNotBlank() }?.let { Text(it, style = Soul.type.caption) }
                }
                is ArkRestart.Failed -> {
                    Text(
                        "引擎没能重开：${restart.message}。可以再试一次；还不行就把 App 彻底关掉再打开（从最近任务里划掉），打开时会换上包里的数据。",
                        style = Soul.type.body.copy(color = p.warn),
                        modifier = Modifier.testTag("ark_restart_hint"),
                    )
                    TextButton(onClick = onRetryRestart, modifier = Modifier.testTag("ark_restart_retry")) { Text("再试一次") }
                }
            }
            Text("换了手机还原的话，API Key 要在「模型与供应商」里重新输入。", style = Soul.type.caption)
        } else {
            Text("已并进 ${r.importedRows} 行，跳过 ${r.skippedRows} 行。不用重启。", style = Soul.type.subtitle.copy(color = p.ok))
        }
        r.backupPath?.takeIf { it.isNotBlank() }?.let { path ->
            if (backupDeleted) {
                Text("旧数据的备份已经删掉了。", style = Soul.type.caption, modifier = Modifier.testTag("ark_backup_deleted"))
            } else {
                Text("旧数据的备份目录（不会自动删）：", style = Soul.type.caption)
                SelectionContainer { Text(path, style = Soul.type.mono, modifier = Modifier.testTag("ark_backup_path")) }
                Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
                    TextButton(onClick = {
                        clipboard.setText(AnnotatedString(path))
                        Toasts.show("已复制备份目录")
                    }) { Text("复制") }
                    // 只在引擎已经用新数据重开以后给：确认没问题了再删
                    if (restart is ArkRestart.Done) {
                        TextButton(onClick = { askDelete = true }, modifier = Modifier.testTag("ark_backup_delete")) {
                            Text("删掉这份备份", color = p.err)
                        }
                    }
                }
            }
            if (askDelete) {
                AlertDialog(
                    onDismissRequest = { askDelete = false },
                    title = { Text("删掉还原前的旧数据？") },
                    text = {
                        Text(
                            "这份备份是还原前手机上的书房、账本和会话。删了就找不回来；先在对话、记忆里看看还原来的数据对不对，确认没问题再删。",
                            style = Soul.type.body,
                        )
                    },
                    dismissButton = { TextButton(onClick = { askDelete = false }) { Text("先留着") } },
                    confirmButton = {
                        TextButton(onClick = {
                            askDelete = false
                            onDeleteBackup(path)
                        }, modifier = Modifier.testTag("ark_backup_confirm_ok")) { Text("删掉", color = p.err) }
                    },
                )
            }
        }
        r.problems.take(20).forEach { Text("· $it", style = Soul.type.caption.copy(color = p.warn)) }
    }
}

/** 还原前的旧数据挪去的目录名里带的标记（内核 restore.rs 的 BACKUP_INFIX，目录名是「<数据根>.before-restore-<时间>」）。 */
private const val BACKUP_MARK = ".before-restore-"

/**
 * 删掉方舟还原前挪出去的旧数据目录：只删 [home] 下一层、名字带 `.before-restore-` 的目录，别的一概拒绝。
 * 删成了返回 true；拒绝或者没删干净返回 false。方舟页传 filesDir（数据根 filesDir/agentsoul 的上一层），
 * 而且只在引擎用新数据重开以后才调；EngineRestartTest 直接调它验证这几条规则。
 */
internal fun deleteRestoreBackup(path: String, home: File): Boolean {
    val dir = File(path).canonicalFile
    if (!dir.isDirectory || !dir.name.contains(BACKUP_MARK) || dir.parentFile != home.canonicalFile) return false
    return dir.deleteRecursively()
}
