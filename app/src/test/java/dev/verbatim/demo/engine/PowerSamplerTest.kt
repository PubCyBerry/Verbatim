package dev.verbatim.demo.engine

import dev.verbatim.demo.engine.PowerSampler.Sample
import org.junit.Assert.assertEquals
import org.junit.Test

class PowerSamplerTest {

    @Test
    fun `mean power is current times voltage`() {
        val samples = listOf(Sample(0, -1_000_000, 4000, 0), Sample(100, -2_000_000, 3800, 0))
        // 1 A x 4.0 V = 4000 mW, 2 A x 3.8 V = 7600 mW
        assertEquals(5800f, PowerSampler.meanMilliWatts(samples, 0, 100), 0.5f)
    }

    @Test
    fun `only samples inside the window count`() {
        val samples = listOf(Sample(0, -500_000, 4000, 0), Sample(100, -1_000_000, 4000, 0), Sample(200, -3_000_000, 4000, 0))
        assertEquals(4000f, PowerSampler.meanMilliWatts(samples, 50, 150), 0.5f)
    }

    @Test
    fun `the sign of the current does not matter`() {
        val discharge = listOf(Sample(0, -1_500_000, 3900, 0))
        val positive = listOf(Sample(0, 1_500_000, 3900, 0))
        assertEquals(PowerSampler.meanMilliWatts(discharge, 0, 0), PowerSampler.meanMilliWatts(positive, 0, 0), 0f)
    }

    @Test
    fun `an empty window gives zero`() {
        assertEquals(0f, PowerSampler.meanMilliWatts(emptyList(), 0, 100), 0f)
        assertEquals(0f, PowerSampler.meanMilliWatts(listOf(Sample(500, -1, 4000, 0)), 0, 100), 0f)
    }

    @Test
    fun `changes keeps the first, the last and every change`() {
        val samples = listOf(
            Sample(0, -100, 4000, 9), Sample(100, -100, 4000, 9), Sample(200, -300, 4000, 9),
            Sample(300, -300, 4000, 9), Sample(400, -300, 3990, 9), Sample(500, -300, 3990, 9),
        )
        assertEquals(listOf(0L, 200L, 400L, 500L), PowerSampler.changes(samples).map { it.timeMs })
    }
}
