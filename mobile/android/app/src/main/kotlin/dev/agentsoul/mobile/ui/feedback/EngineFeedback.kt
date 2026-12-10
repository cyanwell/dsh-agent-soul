package dev.agentsoul.mobile.ui.feedback

import dev.agentsoul.mobile.core.FeedbackCategory
import dev.agentsoul.mobile.core.FeedbackInput
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.engine.EngineHolder

/**
 * 「反馈」接到核心层（UI-CONTRACT §1.14，FFI 14）。脱敏、复扫、URL 编码、截短全在 Rust；
 * 这里只做类型转换。feedbackDraft 要读盘，调用方（FeedbackVm）已经在 IO 线程上。
 */
class EngineFeedback(private val holder: EngineHolder) : FeedbackApi {
    override suspend fun draft(req: FeedbackRequest): FeedbackPreview {
        val category = when (req.kind) {
            FeedbackKind.BUG -> FeedbackCategory.BUG
            FeedbackKind.FEATURE -> FeedbackCategory.FEATURE
            FeedbackKind.THEME -> FeedbackCategory.THEME
            FeedbackKind.QUESTION -> FeedbackCategory.QUESTION
        }
        val d = try {
            holder.engine().feedbackDraft(FeedbackInput(category, req.title, req.body, req.includeDiagnostics))
        } catch (e: SoulException.Invalid) {
            throw IllegalArgumentException(
                when (e.field) {
                    "title" -> "标题不能为空，最多 200 字"
                    "body" -> "描述最多 20000 字"
                    else -> e.detail
                },
            )
        } catch (e: SoulException) {
            throw IllegalStateException(e.message ?: e.javaClass.simpleName)
        }
        return FeedbackPreview(
            title = d.title,
            body = d.body,
            diagnosticsMarkdown = d.diagnosticsMarkdown,
            labels = d.labels,
            blockedSecrets = d.blockedSecrets.toInt(),
            redactedPrivacy = d.redactedPrivacy.toInt(),
            verifiedClean = d.verifiedClean,
            prefillUrl = d.prefillUrl,
            truncated = d.truncated,
        )
    }
}
