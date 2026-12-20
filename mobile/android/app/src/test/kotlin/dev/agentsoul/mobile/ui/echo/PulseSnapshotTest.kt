package dev.agentsoul.mobile.ui.echo

import org.junit.Assert.*
import org.junit.Test

class PulseSnapshotTest {
    @Test fun distinguishUnknownAndMissing() {
        val keys="地点，开场时间，雨天方案，地点"
        val text="地点是北厅。开场时间还没定。"
        val incomplete=checkDraft(keys,text,false)
        assertEquals(listOf("地点"),incomplete.found)
        assertEquals(listOf("开场时间","雨天方案"),incomplete.unclear)
        val complete=checkDraft(keys,text,true)
        assertEquals(listOf("雨天方案"),complete.missing)
        assertEquals(listOf("开场时间"),complete.unclear)
        assertEquals(listOf("地点"),checkDraft("地点","是否有地点？",true).unclear)
        assertTrue(checkDraft(keys,"",true).missing.isEmpty())
    }
    @Test fun onlyShareEligibleRowsAndPreserveRevision() {
        val data="""{"schema":"echo-pulse/4.4","ok":true,"items":[
            {"id":"private","shared":false},
            {"id":"b","rev":5,"title":"新版","scope":"发布","checks":["版本"],"state":"later","until":200,"shared":true},
            {"id":"a","rev":9,"title":"别再提","scope":"归档","checks":["时间"],"state":"stopped","shared":true}
        ],"cold":["a"]}"""
        val result=PulseSnapshot.read(data)
        assertEquals(2,result.items.size)
        assertEquals("stopped",result.items.first().state)
        assertEquals(9,result.items.first().revision)
        assertEquals(200L,result.items.last().until)
        assertThrows(IllegalArgumentException::class.java) { PulseSnapshot.read("""{"ok":true,"schema":"old","items":[]}""") }
    }
}
