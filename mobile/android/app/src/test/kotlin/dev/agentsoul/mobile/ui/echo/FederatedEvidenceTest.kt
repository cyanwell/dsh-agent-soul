package dev.agentsoul.mobile.ui.echo

import dev.agentsoul.mobile.core.EchoSurface
import java.time.Instant
import org.junit.Assert.*
import org.junit.Test

class FederatedEvidenceTest {
    private fun item(i: Int, pc: Boolean, score: Double = 0.0) = UnifiedEchoHit(
        ptr = "v4log:demo#seq=$i", surface = EchoSurface.SESSIONS, score = score,
        snippet = "测试条目 $i", isRemote = pc,
    )

    @Test fun independentScalesKeepTheTopOfEachIndexAndCapTheResult() {
        val local = listOf(item(1,false,99.0), item(2,false,70.0))
        val pc = listOf(item(1,true,.01), item(1,true,.9), item(4,true,.005))
        assertEquals(listOf(pc[0],local[0],pc[2]), mergeEvidence(local,pc,3u))
        assertEquals(listOf(local[0],local[1]),mergeEvidence(local, emptyList(),200u))
        assertEquals(emptyList<UnifiedEchoHit>(),mergeEvidence(local,pc,0u))
        assertEquals(50,mergeEvidence(List(50){item(it,false)},List(20){item(it,true)},50u).size)
    }

    @Test fun datesRespectInstantAndMissingDataDoesNotPassTheFilter() {
        val since = Instant.parse("2026-12-01T20:00:00Z")
        val form = EchoForm(scope = EchoScope.ALL, range = EchoRange.WEEK)
        val pc = item(1,true)
        assertFalse(desktopEvidenceInRange(pc,form,since))
        assertTrue(desktopEvidenceInRange(pc.copy(t="2026-12-02T04:00:00+08:00"),form,since))
        assertFalse(desktopEvidenceInRange(pc.copy(t="2026-12-02T03:59:59+08:00"),form,since))
        assertFalse(desktopEvidenceInRange(pc.copy(t="not-a-time"),form,since))
        assertFalse(desktopEvidenceInRange(pc,form.copy(surfaces=setOf(EchoSurface.LEDGER)),null))
        assertTrue(desktopEvidenceInRange(pc,form,null))
    }

    @Test fun currentSessionAndRemoteOnlyCannotSilentlyDisableEachOther() {
        val selected = EchoForm(scope=EchoScope.PC).selectSession()
        assertEquals(EchoScope.LOCAL,selected.scope)
        assertTrue(selected.onlySession)
        assertFalse(selected.selectScope(EchoScope.ALL).onlySession)
        assertFalse(selected.selectScope(EchoScope.PC).onlySession)
        assertFalse(desktopEvidenceInRange(item(1,true),selected,null))
        assertFalse(EchoSurface.DOCS in EchoForm(surfaces=setOf(EchoSurface.DOCS)).selectScope(EchoScope.PC).surfaces)
    }

    @Test fun pcOnlyAndPartialOutageAreDistinguished() {
        assertNull(pcStatusNote(EchoScope.LOCAL,false,null,null))
        assertTrue(pcStatusNote(EchoScope.PC,false,null,null)!!.contains("没有查询本机"))
        assertTrue(pcStatusNote(EchoScope.ALL,true,"timeout",null)!!.contains("超时"))
        assertNull(pcStatusNote(EchoScope.ALL,true,"hybrid",null))
    }
}
