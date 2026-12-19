package dev.verbatim.demo.audio

import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.ln
import kotlin.math.log10
import kotlin.math.pow
import kotlin.math.sqrt

/** 샘플 조각의 크기를 재는 함수 모음. dB 값은 full scale(1.0) 기준이다. */
object AudioLevel {
    /** 이보다 작은 값은 모두 이 값으로 적는다. */
    const val FLOOR_DB = -90f

    fun peak(pcm: FloatArray): Float {
        var peak = 0f
        for (v in pcm) {
            val a = abs(v)
            if (a > peak) peak = a
        }
        return peak
    }

    fun rms(pcm: FloatArray): Float {
        if (pcm.isEmpty()) return 0f
        var sum = 0.0
        for (v in pcm) sum += v.toDouble() * v
        return sqrt(sum / pcm.size).toFloat()
    }

    fun toDb(amplitude: Float): Float =
        if (amplitude <= 0f) FLOOR_DB else (20f * log10(amplitude)).coerceAtLeast(FLOOR_DB)

    fun fromDb(db: Float): Float = 10f.pow(db / 20f)
}

/**
 * 작은 입력을 키우는 자동 증폭.
 *
 * 휴대폰의 음성 인식용 마이크 입력은 증폭 없이 들어와서, 조용히 말하면 peak가 -50 dBFS 아래로 내려간다.
 * Silero VAD는 이 크기에서 음성을 놓치므로 VAD와 전사 모델에 넣기 전에 크기를 맞춘다.
 *
 * 최근 입력의 peak를 따라가는 envelope를 두고, envelope가 [targetPeak]이 되도록 gain을 정한다.
 * envelope는 큰 소리에는 바로 올라가고 조용해지면 [halfLifeMs]마다 절반으로 내려간다.
 * gain은 1배(줄이지는 않음)와 [maxGainDb] 사이로 제한하므로 침묵 구간의 잡음이 음성 크기까지 커지지는 않는다.
 *
 * 처음에는 gain을 최대로 두고 시작한다. 그래야 첫 발화의 첫 조각에서 gain이 그 발화의 크기에 맞게 정해지고,
 * 발화가 이어지는 동안에는 거의 바뀌지 않는다. gain이 발화 도중에 계속 바뀌면 전사 결과가 달라진다.
 */
class AutoGain(
    private val sampleRate: Int = SAMPLE_RATE,
    private val targetPeak: Float = 0.5f,
    maxGainDb: Float = DEFAULT_MAX_GAIN_DB,
    halfLifeMs: Int = 3_000,
) {
    private val maxGain = AudioLevel.fromDb(maxGainDb)
    private val minEnvelope = targetPeak / maxGain
    private val halfLifeSamples = halfLifeMs.toDouble() * sampleRate / 1000.0

    private var envelope = minEnvelope

    /** 직전 조각의 끝에서 쓰인 gain(배율). */
    var gain = maxGain
        private set

    fun reset() {
        envelope = minEnvelope
        gain = maxGain
    }

    /** [chunk]를 증폭한 새 배열을 돌려준다. [chunk]는 바꾸지 않는다. */
    fun process(chunk: FloatArray): FloatArray {
        val n = chunk.size
        if (n == 0) return chunk
        val peak = AudioLevel.peak(chunk)
        val decay = exp(-ln(2.0) * n / halfLifeSamples).toFloat()
        envelope = maxOf(peak, envelope * decay, minEnvelope)
        val next = (targetPeak / envelope).coerceIn(1f, maxGain)

        var start = gain
        if (next < start && peak > 0f) {
            // 조용하다가 큰 소리가 들어온 조각. 이전 gain에서 출발하면 잘리므로 이 조각이 잘리지 않는 값에서 출발한다.
            start = maxOf(next, minOf(start, CEILING / peak))
        }
        val out = FloatArray(n)
        val step = (next - start) / n
        for (i in 0 until n) {
            out[i] = (chunk[i] * (start + step * i)).coerceIn(-1f, 1f)
        }
        gain = next
        return out
    }

    companion object {
        const val DEFAULT_MAX_GAIN_DB = 30f
        private const val CEILING = 0.99f
    }
}
