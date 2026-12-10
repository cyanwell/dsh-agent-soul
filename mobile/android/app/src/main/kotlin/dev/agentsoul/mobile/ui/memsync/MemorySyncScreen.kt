package dev.agentsoul.mobile.ui.memsync

import android.app.Application
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.components.Toasts
import dev.agentsoul.mobile.ui.desktop.DesktopLinkState
import dev.agentsoul.mobile.ui.desktop.LinkStatus
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

/** 每次「确认同步」每个方向最多走几页（契约 1..=50）。没追平就让用户再点一次。 */
private const val PAGES_PER_RUN = 10

class MemorySyncVm(app: Application) : AndroidViewModel(app) {
    private val _status = MutableStateFlow<SyncStatusView?>(null)
    val status: StateFlow<SyncStatusView?> = _status.asStateFlow()
    private val _preview = MutableStateFlow<SyncPreviewView?>(null)
    /** 当前模式下的预览；改了模式就作废。没有预览不能「确认同步」。 */
    val preview: StateFlow<SyncPreviewView?> = _preview.asStateFlow()
    private val _report = MutableStateFlow<SyncReportView?>(null)
    val report: StateFlow<SyncReportView?> = _report.asStateFlow()
    private val _busy = MutableStateFlow(false)
    val busy: StateFlow<Boolean> = _busy.asStateFlow()
    private val _error = MutableStateFlow<MemorySyncException?>(null)
    val error: StateFlow<MemorySyncException?> = _error.asStateFlow()

    private fun run(block: suspend (MemorySyncApi) -> Unit) {
        viewModelScope.launch(Dispatchers.IO) {
            _busy.value = true
            try {
                block(MemorySyncState.api)
            } catch (e: CancellationException) {
                throw e
            } catch (e: MemorySyncException) {
                _error.value = e
            } catch (e: Exception) {
                _error.value = MemorySyncException(e.message ?: e.javaClass.simpleName)
            } finally {
                _busy.value = false
            }
        }
    }

    fun dismissError() {
        _error.value = null
    }

    /** 进页面时连带刷新「连接电脑」的状态：别处（或测试）直接改了配对，这里不能拿旧状态判断能不能预览。 */
    fun refresh() = run { api ->
        runCatching { DesktopLinkState.publish(DesktopLinkState.api.status()) }
        _status.value = api.status()
    }

    fun setMode(m: SyncMode) = run { api ->
        _status.value = api.setMode(m)
        _preview.value = null
        _report.value = null
    }

    /** 预演：什么都不写。 */
    fun preview() = run { api ->
        _error.value = null
        _report.value = null
        _preview.value = api.preview()
    }

    /** 电脑那边变了，用户确认「从头对一遍」后调。 */
    fun resetPeer() = run { api ->
        _status.value = api.resetPeer()
        _preview.value = null
        _report.value = null
        Toasts.show("已清掉旧电脑的记录，下次从头对一遍")
    }

    /** 用户看过预览、点了确认才调。账本只追加，同步进来的撤不掉。 */
    fun confirmRun() = run { api ->
        if (_preview.value == null) return@run
        _error.value = null
        val r = api.run(PAGES_PER_RUN)
        _report.value = r
        _preview.value = null
        _status.value = api.status()
        Toasts.show("同步完成：拉进 ${r.pulled} 条，发出 ${r.pushed} 条")
    }
}

/**
 * 设置 → 记忆同步（UI-CONTRACT §1.15）。手机和电脑各是一个灵魂，只交换账本里本机写的事实、得、失、搁置。
 * 先预览（条数、样例、跳过原因），用户确认后才真正同步。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun MemorySyncScreen(onOpenLink: () -> Unit = {}, vm: MemorySyncVm = viewModel()) {
    val status by vm.status.collectAsStateWithLifecycle()
    val preview by vm.preview.collectAsStateWithLifecycle()
    val report by vm.report.collectAsStateWithLifecycle()
    val busy by vm.busy.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    val link by DesktopLinkState.status.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { vm.refresh() }
    val p = Soul.palette
    val paired = link is LinkStatus.Paired
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(SoulSpacing.l).testTag("memsync_page"),
        verticalArrangement = Arrangement.spacedBy(SoulSpacing.gutter),
    ) {
        // 两边各是一个灵魂：同步什么、不同步什么，写清楚
        SoulCard(Modifier.fillMaxWidth(), accentBar = p.accentSecondary) {
            CardTitle("两边各是一个灵魂")
            Text("只交换账本里本机自己写的四类条目：事实、得、失、搁置。", style = Soul.type.body)
            Text(
                "自我层、人格、设置、密钥、会话原文都不同步；主导、承诺、人格、容器这几类条目也不同步。" +
                    "从对方同步进来的条目不会再传回去。",
                style = Soul.type.caption,
            )
            Text("账本只能追加：同步进来的条目撤不掉。所以每次都先给你看预览，你确认了才真的同步。", style = Soul.type.caption.copy(color = p.warn))
        }

        if (!paired) {
            SoulCard(Modifier.fillMaxWidth(), accentBar = p.warn) {
                Text("记忆同步走「连接电脑」的配对通道，要先连上电脑。", style = Soul.type.body)
                Button(onClick = onOpenLink, modifier = Modifier.testTag("memsync_open_link")) { Text("去连接电脑") }
            }
        }

        SoulCard(Modifier.fillMaxWidth()) {
            CardTitle("同步方向")
            FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m), verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
                SyncMode.entries.forEach { m ->
                    SoulChip(
                        "${m.label}（${m.hint}）",
                        selected = status?.mode == m,
                        onClick = { vm.setMode(m) },
                        enabled = !busy && status != null,
                        modifier = Modifier.testTag("memsync_mode_${m.name}"),
                    )
                }
            }
            status?.let { s ->
                Text(
                    "本机累计：拉进 ${s.pulledTotal} 条 · 发出 ${s.pushedTotal} 条" + (s.peerLabel?.let { " · 对方：$it" } ?: ""),
                    style = Soul.type.caption,
                    modifier = Modifier.testTag("memsync_totals"),
                )
                s.lastRunAt?.let { Text("上次同步：$it", style = Soul.type.caption) }
                s.lastError?.let { Text("上次出错：$it", style = Soul.type.caption.copy(color = p.warn)) }
                Text("本机实例：${s.instanceId.take(8)}…", style = Soul.type.micro)
            }
            Text(
                "电脑端也要打开记忆同步并允许对应的方向：用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（/pairing），在「记忆同步」里设置（桌面版的设置里没有这个开关）。",
                style = Soul.type.micro,
            )
        }

        SoulCard(Modifier.fillMaxWidth()) {
            CardTitle("同步")
            Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
                OutlinedButton(
                    onClick = { vm.preview() },
                    enabled = !busy && paired && status?.mode != null && status?.mode != SyncMode.OFF,
                    modifier = Modifier.testTag("memsync_preview"),
                ) { Text(if (busy && preview == null) "预览中…" else "先预览") }
                Button(
                    onClick = { vm.confirmRun() },
                    // 预览里一个要走的方向都没有（比如电脑端没允许）时，确认也没有意义
                    enabled = !busy && preview.let { it != null && (it.pull != null || it.push != null) },
                    modifier = Modifier.testTag("memsync_run"),
                ) { Text("确认同步") }
            }
            if (status?.mode == SyncMode.OFF) Text("先选一个同步方向。", style = Soul.type.caption)
            preview?.let { pv -> PreviewView(pv, status?.mode ?: SyncMode.OFF) }
            report?.let { r -> ReportView(r) }
        }
    }

    err?.let { e ->
        AlertDialog(
            onDismissRequest = { vm.dismissError() },
            title = {
                Text(
                    when {
                        e.originChanged -> "电脑那边变了"
                        e.desktopEpoch -> "电脑认为这台手机变了"
                        else -> "没能同步"
                    },
                )
            },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
                    Text(e.message ?: "", modifier = Modifier.testTag("memsync_error"))
                    if (e.originChanged) {
                        Text("这次什么都没写，不会自动重试。", style = Soul.type.caption)
                        Text(
                            "如果确实是电脑重装过、或者从备份还原过，可以「从头对一遍」：清掉手机记下的旧电脑记录，下次从头拉，" +
                                "已经有的内容会自动跳过，不会重复。",
                            style = Soul.type.caption,
                        )
                    }
                    if (e.desktopEpoch) {
                        // 推送时电脑端拦下的：只能在电脑上确认，手机上的「从头对一遍」管不到
                        Text("这次没有推送任何东西，不会自动重试。", style = Soul.type.caption)
                        Text(
                            "请用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（/pairing），在「记忆同步」里点「重置这台手机的同步纪元」，再回来同步。",
                            style = Soul.type.caption,
                            modifier = Modifier.testTag("memsync_desktop_epoch_hint"),
                        )
                    }
                }
            },
            dismissButton = if (e.originChanged) ({ TextButton(onClick = { vm.dismissError() }) { Text("先不") } }) else null,
            confirmButton = {
                if (e.originChanged) {
                    TextButton(onClick = { vm.dismissError(); vm.resetPeer() }, modifier = Modifier.testTag("memsync_reset_peer")) { Text("从头对一遍") }
                } else if (e.needsLink) {
                    TextButton(onClick = { vm.dismissError(); onOpenLink() }) { Text("去连接电脑") }
                } else {
                    TextButton(onClick = { vm.dismissError() }) { Text("知道了") }
                }
            },
        )
    }
}

@Composable
private fun PreviewView(pv: SyncPreviewView, mode: SyncMode) {
    val p = Soul.palette
    Column(Modifier.testTag("memsync_preview_card"), verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
            Text("预览（什么都还没写）", style = Soul.type.subtitle)
            SemanticBadge("电脑端允许：${pv.desktopAccept.label}", if (pv.desktopAccept == SyncMode.OFF) p.warn else p.ok)
        }
        val wantsPull = mode == SyncMode.PULL || mode == SyncMode.BOTH
        val wantsPush = mode == SyncMode.PUSH || mode == SyncMode.BOTH
        val accPull = pv.desktopAccept == SyncMode.PULL || pv.desktopAccept == SyncMode.BOTH
        val accPush = pv.desktopAccept == SyncMode.PUSH || pv.desktopAccept == SyncMode.BOTH
        if ((wantsPull && !accPull) || (wantsPush && !accPush)) {
            Text(
                "电脑端没允许你选的全部方向：用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（/pairing），在「记忆同步」里打开。",
                style = Soul.type.caption.copy(color = p.warn),
            )
        }
        pv.pull?.let { SideView("电脑 → 手机：能拉进", it) }
        pv.push?.let { SideView("手机 → 电脑：能发出", it) }
        if (pv.pull == null && pv.push == null) Text("这次没有要走的方向。", style = Soul.type.caption)
    }
}

@Composable
private fun SideView(title: String, s: SyncSideView) {
    val p = Soul.palette
    Column(verticalArrangement = Arrangement.spacedBy(SoulSpacing.xs)) {
        Text("$title ${s.rows} 条" + (if (s.hasMore) "（还有更多，会分页走）" else "") + (if (s.filtered > 0) " · 不在同步范围的 ${s.filtered} 条" else ""), style = Soul.type.body)
        s.samples.forEach { x ->
            Text("· [${syncTypeLabel(x.entryType)}] ${x.text}", style = Soul.type.caption, maxLines = 3)
        }
        if (s.skipped.isNotEmpty()) {
            Text(
                "会跳过 ${s.skipped.size} 条：" + s.skipped.groupBy { it.reason }.entries.joinToString("；") { (r, v) -> "${skipReasonLabel(r)} ${v.size}" },
                style = Soul.type.caption.copy(color = p.textMuted),
            )
        }
    }
}

@Composable
private fun ReportView(r: SyncReportView) {
    val p = Soul.palette
    Column(Modifier.testTag("memsync_report"), verticalArrangement = Arrangement.spacedBy(SoulSpacing.xs)) {
        Text("这次拉进 ${r.pulled} 条，发出 ${r.pushed} 条", style = Soul.type.subtitle)
        if (r.skipped.isNotEmpty()) {
            Text("跳过：" + r.skipped.groupBy { it.reason }.entries.joinToString("；") { (k, v) -> "${skipReasonLabel(k)} ${v.size}" }, style = Soul.type.caption)
        }
        if (!r.pullDone || !r.pushDone) {
            Text("还没追平，可以再预览、再同步一次（会从上次的位置接着走）。", style = Soul.type.caption.copy(color = p.warn))
        } else {
            Text("两边已经追平。", style = Soul.type.caption.copy(color = p.ok))
        }
    }
}
