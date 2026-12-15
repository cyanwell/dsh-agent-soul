package dev.agentsoul.mobile.ui.harness

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** 编译清单堆叠条（K-05，FFI 20 §1.20 D）的比例。 */
class CompileManifestsTest {

    @Test
    fun fractionsUseBudgetUnlessOver() {
        // 没超预算：按预算分，剩下的留白
        val f = compileFractions(listOf(100L, 0L, 200L, 300L, 400L), 2000L)
        assertEquals(listOf(0.05f, 0f, 0.1f, 0.15f, 0.2f), f)
        // 超了预算：按合计分，整条铺满
        val over = compileFractions(listOf(1000L, 0L, 0L, 1000L, 0L), 1000L)
        assertEquals(1f, over.sum(), 1e-6f)
        assertTrue(compileFractions(listOf(0L, 0L, 0L, 0L, 0L), 0L).isEmpty())
        assertEquals(5, COMPILE_SEGMENTS.size)
    }
}
