package com.fivekd.app

import org.junit.Assert.assertEquals
import org.junit.Test

class EffectiveSliceSecsTest {

    @Test
    fun `end beyond stream duration is clamped like the Rust probe`() {
        // start=100s, end=5000s, full=200s -> the reachable slice is 100s, not 4900s.
        assertEquals(100.0, computeEffectiveSliceSecs(200.0, "00:01:40", "01:23:20").first!!, 0.0)
    }

    @Test
    fun `end inside stream duration is untouched`() {
        assertEquals(50.0, computeEffectiveSliceSecs(200.0, "00:01:40", "00:02:30").first!!, 0.0)
    }

    @Test
    fun `unknown duration keeps the requested end`() {
        assertEquals(200.0, computeEffectiveSliceSecs(null, "00:01:40", "00:05:00").first!!, 0.0)
    }
}
