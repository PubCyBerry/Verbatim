package dev.verbatim.demo.audio

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.sin

class AutoGainTest {

    private val frame = 512

    /** peak가 [amplitude]인 440 Hz 사인파 한 조각. */
    private fun tone(amplitude: Float, index: Int = 0): FloatArray =
        FloatArray(frame) { amplitude * sin(2 * PI * 440 * (index * frame + it) / SAMPLE_RATE).toFloat() }

    private fun feed(gain: AutoGain, amplitude: Float, frames: Int): FloatArray {
        var last = FloatArray(0)
        repeat(frames) { last = gain.process(tone(amplitude, it)) }
        return last
    }

    @Test
    fun `level helpers convert between amplitude and dB`() {
        assertEquals(0f, AudioLevel.toDb(1f), 1e-4f)
        assertEquals(-20f, AudioLevel.toDb(0.1f), 1e-3f)
        assertEquals(AudioLevel.FLOOR_DB, AudioLevel.toDb(0f), 0f)
        assertEquals(0.1f, AudioLevel.fromDb(-20f), 1e-6f)
        assertEquals(0.5f, AudioLevel.peak(floatArrayOf(0.1f, -0.5f, 0.3f)), 0f)
        assertEquals(0.5f, AudioLevel.rms(floatArrayOf(0.5f, -0.5f, 0.5f, -0.5f)), 1e-6f)
    }

    @Test
    fun `loud input passes through unchanged`() {
        val gain = AutoGain()
        // 첫 조각에서 gain이 1로 내려오고 그다음 조각부터는 입력 그대로 나간다.
        gain.process(tone(0.8f))
        assertEquals(1f, gain.gain, 0f)
        val input = tone(0.8f, index = 1)
        assertArrayEquals(input, gain.process(input), 0f)
    }

    @Test
    fun `quiet input is raised to the target peak from the first chunk`() {
        val gain = AutoGain(targetPeak = 0.5f, maxGainDb = 30f, halfLifeMs = 3_000)
        // peak 0.05 (-26 dBFS)를 0.5로 올리려면 10배.
        gain.process(tone(0.05f))
        assertEquals(10f, gain.gain, 0.01f)
        val out = gain.process(tone(0.05f, index = 1))
        assertEquals(0.5f, AudioLevel.peak(out), 0.01f)
    }

    @Test
    fun `gain stays put while speech continues at the same level`() {
        val gain = AutoGain(targetPeak = 0.5f, maxGainDb = 30f, halfLifeMs = 3_000)
        gain.process(tone(0.05f))
        val first = gain.gain
        feed(gain, 0.05f, frames = 20 * SAMPLE_RATE / frame)
        assertEquals(first, gain.gain, 0.02f)
    }

    @Test
    fun `gain never exceeds the maximum`() {
        val gain = AutoGain(targetPeak = 0.5f, maxGainDb = 30f, halfLifeMs = 3_000)
        // 60초 동안 아주 작은 잡음만 들어온다.
        val out = feed(gain, 0.0005f, frames = 60 * SAMPLE_RATE / frame)
        assertEquals(30f, AudioLevel.toDb(gain.gain), 0.01f)
        assertEquals(0.0005f * AudioLevel.fromDb(30f), AudioLevel.peak(out), 1e-4f)
    }

    @Test
    fun `sudden loud input after silence is not clipped`() {
        val gain = AutoGain(targetPeak = 0.5f, maxGainDb = 30f, halfLifeMs = 3_000)
        feed(gain, 0.0005f, frames = 60 * SAMPLE_RATE / frame)
        val loud = tone(0.6f)
        val out = gain.process(loud)
        assertTrue("peak ${AudioLevel.peak(out)}", AudioLevel.peak(out) <= 0.99f + 1e-4f)
        // 잘리지 않았다면 모든 샘플이 입력에 양수 배율을 곱한 값이다.
        for (i in loud.indices) {
            if (abs(loud[i]) > 1e-3f) assertTrue(out[i] / loud[i] in 1f..(0.99f / 0.6f + 1e-3f))
        }
        assertEquals(1f, gain.gain, 0f)
    }

    @Test
    fun `gain changes smoothly inside a chunk`() {
        val gain = AutoGain(targetPeak = 0.5f, maxGainDb = 30f, halfLifeMs = 100)
        gain.process(tone(0.5f))
        assertEquals(1f, gain.gain, 0f)
        // 반감기가 짧아 조각 하나 사이에 gain이 크게 오른다. 조각 안에서는 직선으로 이어져야 한다.
        val input = FloatArray(frame) { 0.01f }
        val out = gain.process(input)
        val first = out[0] / input[0]
        val last = out[frame - 1] / input[frame - 1]
        assertEquals(1f, first, 1e-3f)
        assertTrue(last > first)
        for (i in 1 until frame) assertTrue(out[i] >= out[i - 1])
    }

    @Test
    fun `input array is not modified`() {
        val gain = AutoGain()
        feed(gain, 0.001f, frames = 300)
        val input = tone(0.01f)
        val copy = input.copyOf()
        gain.process(input)
        assertArrayEquals(copy, input, 0f)
    }

    @Test
    fun `reset returns to the initial maximum gain`() {
        val gain = AutoGain(maxGainDb = 30f)
        gain.process(tone(0.8f))
        assertEquals(1f, gain.gain, 0f)
        gain.reset()
        assertEquals(30f, AudioLevel.toDb(gain.gain), 0.01f)
    }
}
