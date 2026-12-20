package dev.agentsoul.mobile.ui.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.agentsoul.mobile.core.EchoSurface
import dev.agentsoul.mobile.core.FrameView
import dev.agentsoul.mobile.core.MemoryRecall
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.displayRef
import dev.agentsoul.mobile.ui.echo.docDisplayPath
import dev.agentsoul.mobile.ui.echo.docOfPtr
import dev.agentsoul.mobile.ui.echo.echoTime
import dev.agentsoul.mobile.ui.echo.sessionOfPtr
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import dev.agentsoul.mobile.ui.theme.mix
import java.util.Locale

/*
 * 主动想起（FFI 17 `TurnObserver.onMemoryRecall`，UI-CONTRACT §1.17 C）在对话页上的线索卡。
 *
 * 照电脑端的「HMM 图脉冲线索」做（workspace/mod.rs:2669-2685 事件来时插一条、5029-5074 画）：
 * 一张小卡，左边强调色徽章，后面等宽小字的门牌和分值，下面一行正文片段；底色是表面色混 8% 强调色，强调色描边。
 * 手机上没有 HMM 图，也没有「话题跃迁」，所以没有那个警示色徽章。
 *
 * 线索不落帧：回合结束、重读历史后引擎里就没有了（电脑端也只在实时事件里插入）。
 * 所以由 ChatViewModel 按会话留在内存里，挂在这一轮的用户消息下面；切会话再切回来还在，App 重启就没了。
 */

/**
 * 徽章上的字。用「想起了」不用「记忆线索」：
 * 设置里这项叫「主动想起」，引擎放进包尾的那段也叫「主动想起」，用同一个说法用户才对得上；
 * 三个字在窄屏上和门牌、分值挤一行也放得下；「线索」容易和会话检索、ECHO 检索的结果混在一起。
 */
const val RECALL_BADGE = "想起了"

/** 正文片段最多显示多少字（同电脑端 `truncate_chars(snippet, 160)`）。 */
const val RECALL_SNIPPET_MAX = 160

/**
 * 一条线索和它挂在哪一轮下面。
 * @param turnId 推这条线索的回合。
 * @param anchor 这一轮用户消息的帧号；还没对上号时为 null，先显示在进行中的回合最上面。
 */
data class RecallMark(val turnId: String?, val anchor: ULong?, val recall: MemoryRecall)

/**
 * 线索卡摆在哪。
 * @param under 按用户帧的帧号挂在那条消息下面。
 * @param live 摆在进行中回合的最上面（这一轮的用户帧还没对上号，或者还没刷出来）。
 */
data class RecallPlacement(val under: Map<ULong, List<RecallMark>>, val live: List<RecallMark>)

/** 这一页里最后一条用户发的消息的帧号（插话不算）。想起只在用户回合第 1 步推，这时它就是这一轮的那条。 */
fun lastUserSeq(frames: List<FrameView>): ULong? = frames.lastOrNull { it.kind == "user" && !it.steer }?.seq

/**
 * 把线索分到各条用户消息下面。挂的那条用户消息不在已加载的页里（更早的历史）就先不显示，往前翻到了自然出来；
 * 进行中的回合的线索还没对上号时，放到进行中回合的最上面，也就是这一轮用户消息下面、回复上面。
 */
fun placeRecalls(marks: List<RecallMark>, frames: List<FrameView>, liveTurnId: String?): RecallPlacement {
    if (marks.isEmpty()) return RecallPlacement(emptyMap(), emptyList())
    val users = frames.asSequence().filter { it.kind == "user" }.map { it.seq }.toHashSet()
    val under = marks.mapNotNull { m -> m.anchor?.takeIf { it in users }?.let { it to m } }
        .groupBy({ it.first }, { it.second })
    val live = if (liveTurnId == null) {
        emptyList()
    } else {
        marks.filter { m -> m.turnId == liveTurnId && (m.anchor == null || m.anchor !in users) }
    }
    return RecallPlacement(under, live)
}

/** 正文片段：空白和换行压成一个空格，最多 [max] 个字（按字符算，不把表情劈成两半），超出加「…」。 */
fun recallSnippet(text: String, max: Int = RECALL_SNIPPET_MAX): String {
    val t = text.replace(Regex("\\s+"), " ").trim()
    if (t.codePointCount(0, t.length) <= max) return t
    return t.substring(0, t.offsetByCodePoints(0, max)).trimEnd() + "…"
}

/** 分值，两位小数。 */
fun recallScore(score: Double): String = String.format(Locale.ROOT, "%.2f", score)

/** 线索属于哪个面（契约里 `MemoryRecall.surface` 是 `EchoSurface`）。只在这里取，别处都经它。 */
private fun recallSurface(r: MemoryRecall): EchoSurface = r.surface

/**
 * 线索从哪来：会话写会话标题（[sessionTitle] 是本机改过的名字，没有就用引擎给的）、账本写「<账本名> 第 N 行」、书房写文件路径。
 */
fun recallSource(r: MemoryRecall, ledgerName: String, sessionTitle: String? = null): String = when (recallSurface(r)) {
    EchoSurface.SESSIONS -> {
        val title = sessionTitle?.takeIf { it.isNotBlank() } ?: r.sessionTitle?.takeIf { it.isNotBlank() }
        if (title != null) {
            "会话「$title」"
        } else {
            "会话 " + (r.sessionId ?: sessionOfPtr(r.ptr)?.first).orEmpty().takeLast(10)
        }
    }
    // 门牌 `墨:12` 照账本页的写法说成「<账本名> 第 12 行」
    EchoSurface.LEDGER -> displayRef(r.ptr, ledgerName).takeIf { it != r.ptr } ?: ledgerName
    EchoSurface.DOCS -> docOfPtr(r.ptr)?.let { (path, line) -> "书房 · " + docDisplayPath(path) + (line?.let { " 第 $it 行" } ?: "") } ?: "书房"
}

/** 来源、谁同步来的、时间（换成本机时间；书房没有时间）连成一行。 */
fun recallMeta(r: MemoryRecall, ledgerName: String, sessionTitle: String? = null): String = listOfNotNull(
    recallSource(r, ledgerName, sessionTitle),
    // 引擎已经写成「来自 <电脑名>」；万一只给了电脑名，补上「来自」
    r.origin?.trim()?.takeIf { it.isNotEmpty() }?.let { if (it.startsWith("来自")) it else "来自 $it" },
    echoTime(r.t),
).joinToString(" · ")

/** 点开线索时门牌抽屉的标题：会话线索给会话标题，账本、书房的抽屉自己会写来源。 */
fun recallSheetTitle(r: MemoryRecall, sessionTitle: String? = null): String? =
    if (recallSurface(r) == EchoSurface.SESSIONS) sessionTitle?.takeIf { it.isNotBlank() } ?: r.sessionTitle?.takeIf { it.isNotBlank() } else null

/**
 * 线索卡：徽章「想起了」、等宽门牌、分值；来源、时间；正文片段（最多 160 字）。整张卡可点，点开看门牌原文。
 * 门牌原样显示（这就是模型看到、能拿去回取的写法），账本行另在来源里说成「<账本名> 第 N 行」。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun RecallCard(
    r: MemoryRecall,
    ledgerName: String,
    onOpen: () -> Unit,
    modifier: Modifier = Modifier,
    sessionTitle: String? = null,
) {
    val p = Soul.palette
    val accent = p.accentPrimary
    val shape = RoundedCornerShape(if (p.chamfer != null) 2.dp else 10.dp)
    val mono = Soul.type.micro.copy(fontFamily = FontFamily.Monospace, color = p.textSecondary)
    Column(
        modifier
            .fillMaxWidth()
            .padding(horizontal = SoulSpacing.gutter, vertical = 3.dp)
            .clip(shape)
            .background(mix(p.surface2, accent, 0.08f))
            .border(maxOf(p.borderWidth, 1f).dp, accent, shape)
            .clickable(role = Role.Button, onClickLabel = "看原文", onClick = onOpen)
            // 内边距照电脑端：左 14、右 11、上下 7
            .padding(start = 14.dp, end = 11.dp, top = 7.dp, bottom = 7.dp)
            .testTag("recall_card"),
        verticalArrangement = Arrangement.spacedBy(3.dp),
    ) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            SemanticBadge(RECALL_BADGE, accent, Modifier.testTag("recall_card_badge"))
            Text(r.ptr, style = mono, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.testTag("recall_card_ptr"))
            Text("分值 " + recallScore(r.score), style = mono, maxLines = 1, modifier = Modifier.testTag("recall_card_score"))
        }
        Text(
            recallMeta(r, ledgerName, sessionTitle),
            style = Soul.type.micro,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.testTag("recall_card_source"),
        )
        val snippet = recallSnippet(r.snippet)
        if (snippet.isNotEmpty()) {
            Text(snippet, style = Soul.type.caption.copy(color = p.textPrimary), modifier = Modifier.testTag("recall_card_snippet"))
            Text(
                "分值只表示话题相关度。点开原文，核对人物、时间和条件。",
                style = Soul.type.micro.copy(color = p.textSecondary),
                modifier = Modifier.testTag("recall_card_evidence_note"),
            )
        }
    }
}
