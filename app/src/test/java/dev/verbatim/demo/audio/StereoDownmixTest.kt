package dev.verbatim.demo.audio

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Random
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.sin
import kotlin.math.sqrt

class StereoDownmixTest {

    private val chunk = 512
    private val maxLag = StereoDownmix.DEFAULT_MAX_LAG

    /** 음성처럼 저음이 강한 잡음. */
    private fun voiceLike(n: Int, seed: Long = 1): FloatArray {
        val random = Random(seed)
        var state = 0f
        return FloatArray(n) {
            state = 0.9f * state + 0.1f * random.nextGaussian().toFloat()
            state
        }
    }

    private fun delayed(x: FloatArray, delay: Int, gain: Float = 1f) =
        FloatArray(x.size) { i -> if (i >= delay) x[i - delay] * gain else 0f }

    /** 두 채널을 조각 단위로 넣고 출력 전체를 이어 붙여 돌려준다. */
    private fun run(downmix: StereoDownmix, left: FloatArray, right: FloatArray): FloatArray {
        val out = FloatArray(left.size)
        var pos = 0
        while (pos < left.size) {
            val n = minOf(chunk, left.size - pos)
            val interleaved = FloatArray(n * 2) { if (it % 2 == 0) left[pos + it / 2] else right[pos + it / 2] }
            downmix.process(interleaved, n).copyInto(out, pos)
            pos += n
        }
        return out
    }

    private fun rms(x: FloatArray, from: Int, to: Int): Float {
        var sum = 0.0
        for (i in from until to) sum += x[i] * x[i]
        return sqrt(sum / (to - from)).toFloat()
    }

    @Test
    fun `identical channels come out unchanged after the fixed delay`() {
        val x = voiceLike(chunk * 8)
        val downmix = StereoDownmix()
        val out = run(downmix, x, x)
        assertEquals(0, downmix.lag)
        for (i in maxLag until x.size) assertEquals(x[i - maxLag], out[i], 1e-6f)
    }

    @Test
    fun `finds the delay of the right channel and lines it up`() {
        val x = voiceLike(chunk * 20)
        val downmix = StereoDownmix()
        val out = run(downmix, x, delayed(x, 5, gain = 0.7f))
        assertEquals(5, downmix.lag)
        // 시간차를 맞추면 두 채널이 같은 파형이 되므로 출력은 0.5 * (1 + 0.7) 배의 원래 신호다.
        for (i in chunk * 10 until x.size) assertEquals(0.85f * x[i - maxLag], out[i], 1e-5f)
    }

    @Test
    fun `finds the delay of the left channel`() {
        val x = voiceLike(chunk * 20, seed = 7)
        val downmix = StereoDownmix()
        val out = run(downmix, delayed(x, 3), x)
        assertEquals(-3, downmix.lag)
        // 기준인 왼쪽 채널이 3 샘플 늦은 신호이므로 출력도 그만큼 더 늦다.
        for (i in chunk * 10 until x.size) assertEquals(x[i - maxLag - 3], out[i], 1e-5f)
    }

    @Test
    fun `keeps a tone that a plain average would cancel`() {
        // 1 kHz는 16 kHz에서 한 주기가 16 샘플이다. 8 샘플 늦은 채널은 위상이 반대라서 그대로 평균하면 0이 된다.
        val x = FloatArray(chunk * 20) { sin(2 * PI * 1000 * it / 16000).toFloat() * 0.5f }
        val right = delayed(x, 8)
        val plain = FloatArray(x.size) { 0.5f * (x[it] + right[it]) }
        val out = run(StereoDownmix(), x, right)
        val from = chunk * 10
        assertTrue(rms(plain, from, x.size) < 1e-3f)
        assertEquals(rms(x, from, x.size), rms(out, from, x.size), 0.01f)
    }

    @Test
    fun `follows a delay that changes without a jump in the output`() {
        val x = voiceLike(chunk * 40, seed = 3)
        val right = FloatArray(x.size) { i ->
            val delay = if (i < chunk * 20) 2 else 6
            if (i >= delay) x[i - delay] else 0f
        }
        val downmix = StereoDownmix()
        val out = run(downmix, x, right)
        assertEquals(6, downmix.lag)
        // 입력에서 이웃한 샘플의 차이보다 출력의 차이가 크게 벌어지는 곳이 없어야 한다.
        var maxInputStep = 0f
        var maxOutputStep = 0f
        for (i in chunk * 15 + 1 until x.size) {
            maxInputStep = maxOf(maxInputStep, abs(x[i] - x[i - 1]))
            maxOutputStep = maxOf(maxOutputStep, abs(out[i] - out[i - 1]))
        }
        assertTrue("output step $maxOutputStep, input step $maxInputStep", maxOutputStep <= maxInputStep * 1.5f)
    }

    @Test
    fun `silence does not move the delay`() {
        val x = voiceLike(chunk * 20)
        val downmix = StereoDownmix()
        run(downmix, x, delayed(x, 4))
        assertEquals(4, downmix.lag)
        run(downmix, FloatArray(chunk * 40), FloatArray(chunk * 40))
        assertEquals(4, downmix.lag)
    }

    @Test
    fun `reports the peak of each channel`() {
        val downmix = StereoDownmix()
        downmix.process(floatArrayOf(0.1f, -0.4f, -0.3f, 0.2f), 2)
        assertEquals(0.3f, downmix.peakLeft, 1e-6f)
        assertEquals(0.4f, downmix.peakRight, 1e-6f)
    }
}
