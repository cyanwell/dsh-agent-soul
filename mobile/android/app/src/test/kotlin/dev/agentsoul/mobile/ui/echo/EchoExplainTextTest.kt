package dev.agentsoul.mobile.ui.echo

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.time.ZoneOffset

/** 检索白盒归因的文字规则（U-20）。iOS EchoExplainTextTests、鸿蒙 EchoExplainText.test 是同一组用例。 */
class EchoExplainTextTest {

    @Test
    fun matchAndFormula() {
        assertEquals("整串命中", EchoExplainText.matchLine("phrase", 1, 1))
        assertEquals("按词命中：2 / 3 个词", EchoExplainText.matchLine("terms", 2, 3))
        assertEquals("词面 0.67 = 0.67", EchoExplainText.formula(0.6667, 0.0, 0.6667))
        assertEquals("词面 0.67 + 时间 0.10 = 0.77", EchoExplainText.formula(0.6667, 0.1, 0.7667))
        assertEquals(1L, EchoExplainText.missed(2, 3))
        assertEquals(0L, EchoExplainText.missed(3, 2))
    }

    @Test
    fun reasonsChannelsVerdict() {
        assertNull(EchoExplainText.temporalReason(null))
        assertEquals("在查询的时间范围内，加分", EchoExplainText.temporalReason("in_window"))
        assertEquals("词面（n-gram） + 时间加分", EchoExplainText.channels(listOf("ngram", "temporal")))
        assertEquals("词面（n-gram）", EchoExplainText.channels(emptyList()))
        assertNull(EchoExplainText.verdictLabel(null))
        assertEquals("结果存疑，建议换个说法再查", EchoExplainText.verdictLabel("ambiguous"))
    }

    @Test
    fun contentClass() {
        assertNull(contentClassLabel("dialogue"))
        assertEquals("系统注入", contentClassLabel("injection"))
        assertEquals("转录", contentClassLabel("secondhand_transcript"))
        assertEquals("future", contentClassLabel("future"))
    }

    @Test
    fun temporalWindow() {
        assertNull(EchoExplainText.temporalWindow(null, null, listOf("上周")))
        // 2026-12-01 00:00 UTC、2026-12-08 00:00 UTC
        assertEquals(
            "时间窗：12-01 00:00 ～ 12-08 00:00（上周）",
            EchoExplainText.temporalWindow(1_796_083_200_000, 1_796_688_000_000, listOf("上周"), ZoneOffset.UTC),
        )
        assertEquals("时间窗：不限 ～ 12-08 00:00", EchoExplainText.temporalWindow(null, 1_796_688_000_000, emptyList(), ZoneOffset.UTC))
    }
}
