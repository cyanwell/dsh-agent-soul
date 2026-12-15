package dev.agentsoul.mobile.ui.stage

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/** 内核情绪当底色（FFI 21 §1.21 B）：系数和静谧。 */
class EmotionTintTest {

    @Test
    fun appliesBaseOnTopOfDirector() {
        val m = AffectiveModulation.ZERO
        assertSame(m, EmotionBase.apply(m, null))
        val happy = EmotionBase.apply(m, EmotionTint(valence = 1f, arousal = 0f, dominant = "happy"))
        assertEquals(0.15f, happy.smile, 1e-6f)
        assertEquals(0.10f, happy.blush, 1e-6f)
        // 负的愉悦度不压低导演给的笑
        val sad = EmotionBase.apply(m.copy(smile = 0.5f), EmotionTint(-0.8f, 0.5f, "pout"))
        assertEquals(0.5f, sad.smile, 1e-6f)
        // 叠完夹到 1
        assertEquals(1f, EmotionBase.apply(m.copy(smile = 0.95f), EmotionTint(1f, 1f, "happy")).smile, 1e-6f)
        assertEquals(0.85f, EmotionBase.idleAmplitude(EmotionTint(0f, 0f, "neutral")), 1e-6f)
        assertEquals(1.15f, EmotionBase.idleAmplitude(EmotionTint(0f, 1f, "shock")), 1e-6f)
        assertEquals(1f, EmotionBase.idleAmplitude(null), 1e-6f)
        assertTrue(EmotionBase.sleepyEyes(EmotionTint(0f, 0f, "sleepy")))
        assertFalse(EmotionBase.sleepyEyes(null))
    }
}