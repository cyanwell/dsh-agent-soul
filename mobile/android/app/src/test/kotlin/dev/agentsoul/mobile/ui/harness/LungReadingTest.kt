package dev.agentsoul.mobile.ui.harness

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class LungReadingTest {
    @Test fun zeroAndMissingRemainDifferent() {
        assertNull(lungReading(0uL, 0uL))
        assertEquals("0%", lungReading(0uL, 900uL)?.label)
    }

    @Test fun clampOnlyThePaintedBar() {
        val over = requireNotNull(lungReading(1750uL, 1000uL))
        assertEquals("175%", over.label)
        assertEquals(1f, over.fill, 0.0f)
        assertEquals("超出预算", lungReading(1001uL, 1000uL)?.label)
        assertEquals("<100%", lungReading(999uL, 1000uL)?.label)
        assertEquals("100%", lungReading(1000uL, 1000uL)?.label)
    }
}
