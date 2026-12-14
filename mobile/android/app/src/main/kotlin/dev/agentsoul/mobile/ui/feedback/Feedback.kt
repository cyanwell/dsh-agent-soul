package dev.agentsoul.mobile.ui.feedback

import android.app.Application
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.components.Toasts
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulPalette
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

// 「反馈 / 提 Issue」（对应电脑端底栏入口 github_feedback_ui.rs @5dad624）。手机上没有 gh，只走
// 「分类 → 本地生成脱敏诊断快照 → 预览 → 浏览器打开预填好的 GitHub new issue 链接」这一条路。
// 脱敏、URL 编码、截短全部在 Rust 侧做（UI-CONTRACT §1.14 feedbackDraft，FFI 14）；界面不自己写规则。

/** 分类，照电脑端 IssueCategory（github_feedback_ui.rs:62-112）。 */
enum class FeedbackKind(val label: String, val prefix: String) {
    BUG("Bug 反馈", "[Bug]"),
    FEATURE("功能许愿", "[Feature]"),
    THEME("主题建议", "[Theme]"),
    QUESTION("使用疑问", "[Question]"),
}

data class FeedbackRequest(val kind: FeedbackKind, val title: String, val body: String, val includeDiagnostics: Boolean)

/**
 * 核心层给回来的草稿（全部已脱敏）。[prefillUrl] 为 null：没通过隐私复核（verifiedClean = false），只给预览、不让打开。
 * [truncated]：链接超长（上限 7000 字符），诊断或正文被截短了，正文末尾已注明。
 */
data class FeedbackPreview(
    val title: String,
    val body: String,
    val diagnosticsMarkdown: String?,
    val labels: List<String>,
    val blockedSecrets: Int,
    val redactedPrivacy: Int,
    val verifiedClean: Boolean,
    val prefillUrl: String?,
    val truncated: Boolean,
)

interface FeedbackApi {
    suspend fun draft(req: FeedbackRequest): FeedbackPreview
}

/** 核心接口到之前的占位：一律报「还没做好」，不造假数据。 */
object FeedbackNotReady : FeedbackApi {
    override suspend fun draft(req: FeedbackRequest): FeedbackPreview = throw IllegalStateException("反馈的脱敏接口还在做，做好后这里就能用")
}

object FeedbackState {
    @Volatile
    var api: FeedbackApi = FeedbackNotReady
}

class FeedbackVm(app: Application) : AndroidViewModel(app) {
    private val _preview = MutableStateFlow<FeedbackPreview?>(null)
    val preview: StateFlow<FeedbackPreview?> = _preview.asStateFlow()
    private val _busy = MutableStateFlow(false)
    val busy: StateFlow<Boolean> = _busy.asStateFlow()
    private val _error = MutableStateFlow<String?>(null)
    val error: StateFlow<String?> = _error.asStateFlow()

    /** 生成脱敏预览（读盘，放 IO 线程）。 */
    fun draft(req: FeedbackRequest) {
        viewModelScope.launch(Dispatchers.IO) {
            _busy.value = true
            _error.value = null
            try {
                _preview.value = FeedbackState.api.draft(req)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                _preview.value = null
                _error.value = e.message ?: e.javaClass.simpleName
            } finally {
                _busy.value = false
            }
        }
    }

    /** 改了内容就作废旧预览（预览必须和要提交的内容一致）。 */
    fun invalidate() {
        _preview.value = null
    }
}

private fun kindColor(k: FeedbackKind, p: SoulPalette) = when (k) {
    FeedbackKind.BUG -> p.err
    FeedbackKind.FEATURE -> p.accentPrimary
    FeedbackKind.THEME -> p.accentHighlight
    FeedbackKind.QUESTION -> p.accentSecondary
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun FeedbackScreen(vm: FeedbackVm = viewModel()) {
    val preview by vm.preview.collectAsStateWithLifecycle()
    val busy by vm.busy.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    val p = Soul.palette
    val ctx = LocalContext.current
    var kind by rememberSaveable { mutableStateOf(FeedbackKind.BUG) }
    var title by rememberSaveable { mutableStateOf("") }
    var body by rememberSaveable { mutableStateOf("") }
    var diag by rememberSaveable { mutableStateOf(true) }
    var showDiag by rememberSaveable { mutableStateOf(false) }
    val clipboard = androidx.compose.ui.platform.LocalClipboardManager.current
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(SoulSpacing.l).testTag("feedback_page"),
        verticalArrangement = Arrangement.spacedBy(SoulSpacing.gutter),
    ) {
        Text(
            "反馈会在浏览器里打开 GitHub 的新建 Issue 页，内容已预填好，你确认后自己点提交。" +
                "提交前会先在本机脱敏：密钥、Token、本机路径、QQ 号、邮箱都会被擦掉，下面能看到实际要发出去的内容。",
            style = Soul.type.caption,
        )
        SoulCard(Modifier.fillMaxWidth()) {
            CardTitle("反馈分类")
            FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m), verticalArrangement = Arrangement.spacedBy(SoulSpacing.s)) {
                FeedbackKind.entries.forEach { k ->
                    SoulChip(k.label, selected = kind == k, onClick = { kind = k; vm.invalidate() }, accent = kindColor(k, p), modifier = Modifier.testTag("feedback_kind_${k.name}"))
                }
            }
            OutlinedTextField(
                value = title,
                onValueChange = { title = it.take(200); vm.invalidate() },
                label = { Text("反馈标题（会自动加 ${kind.prefix} 前缀）") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth().testTag("feedback_title"),
            )
            OutlinedTextField(
                value = body,
                onValueChange = { body = it.take(20_000); vm.invalidate() },
                label = { Text("问题描述与复现步骤") },
                minLines = 4,
                maxLines = 12,
                modifier = Modifier.fillMaxWidth().testTag("feedback_body"),
            )
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("附带脱敏系统诊断快照", style = Soul.type.body)
                    Text("版本、机型、体检概要、最近的错误码；不含会话原文和任何地址", style = Soul.type.caption)
                }
                Switch(checked = diag, onCheckedChange = { diag = it; vm.invalidate() }, modifier = Modifier.testTag("feedback_diag"))
            }
            Button(
                onClick = { vm.draft(FeedbackRequest(kind, title.trim(), body, diag)) },
                enabled = !busy && title.isNotBlank(),
                modifier = Modifier.testTag("feedback_preview"),
            ) { Text(if (busy) "生成中…" else "生成脱敏预览") }
            err?.let { Text(it, style = Soul.type.caption.copy(color = p.err), modifier = Modifier.testTag("feedback_error")) }
        }

        preview?.let { d ->
            SoulCard(Modifier.fillMaxWidth().testTag("feedback_preview_card"), accentBar = if (d.verifiedClean) p.ok else p.warn) {
                CardTitle("将要提交的内容") {
                    SemanticBadge(if (d.verifiedClean) "隐私门禁已核验" else "隐私门禁待复核", if (d.verifiedClean) p.ok else p.warn, Modifier.testTag("feedback_clean"))
                }
                Text("拦下凭据 ${d.blockedSecrets} 处 · 擦除隐私 ${d.redactedPrivacy} 处" + if (d.labels.isNotEmpty()) " · 标签 ${d.labels.joinToString(", ")}" else "", style = Soul.type.caption)
                if (d.truncated) Text("内容太长，已经截短（链接上限 7000 字符），正文末尾有说明。", style = Soul.type.caption.copy(color = p.warn))
                Text(d.title, style = Soul.type.subtitle, modifier = Modifier.testTag("feedback_preview_title"))
                Text(
                    d.body,
                    style = Soul.type.mono.copy(color = p.textSecondary),
                    modifier = Modifier.heightIn(max = 320.dp).verticalScroll(rememberScrollState()).testTag("feedback_preview_body"),
                )
                d.diagnosticsMarkdown?.let { md ->
                    TextButton(onClick = { showDiag = !showDiag }) { Text(if (showDiag) "收起脱敏诊断预览" else "展开脱敏诊断预览") }
                    if (showDiag) Text(md, style = Soul.type.mono.copy(color = p.textMuted), modifier = Modifier.heightIn(max = 280.dp).verticalScroll(rememberScrollState()))
                }
                val url = d.prefillUrl
                if (url == null) {
                    Text("这份内容没通过隐私复核，不能直接打开提交页。请按上面的预览删掉相关内容后重新生成。", style = Soul.type.caption.copy(color = p.warn))
                } else {
                    Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
                        Button(onClick = {
                            runCatching { ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
                                .onFailure { Toasts.show("没有能打开链接的浏览器", ok = false) }
                        }, modifier = Modifier.testTag("feedback_open")) { Text("用浏览器打开提交页") }
                        OutlinedButton(onClick = {
                            clipboard.setText(androidx.compose.ui.text.AnnotatedString(url))
                            Toasts.show("已复制提交链接（已脱敏）")
                        }) { Text("复制链接") }
                    }
                }
            }
        }
    }
}
