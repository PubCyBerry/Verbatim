package dev.verbatim.demo.audio

import kotlin.math.abs

/**
 * 마이크 두 개로 받은 스테레오 입력을 mono로 합친다.
 *
 * 두 마이크는 떨어져 있어서 같은 소리가 서로 다른 시각에 도착한다. 그대로 평균하면 그 시간차의 두 배가
 * 한 주기인 주파수부터 상쇄된다(마이크 간격 15 cm면 약 1.1 kHz). 그래서 두 채널의 시간차를 추정해
 * 맞춘 다음 평균한다. 시간차는 두 채널의 상호상관이 가장 큰 지점이며, 조각마다 다시 추정한다.
 *
 * 출력은 입력보다 [maxLag] 샘플 늦다. 스레드 안전하지 않다.
 *
 * @param maxLag 찾을 시간차의 최댓값(샘플). 16 kHz에서 8 샘플은 음파가 17 cm를 가는 시간이다.
 */
class StereoDownmix(private val maxLag: Int = DEFAULT_MAX_LAG) {

    /** 오른쪽 채널이 왼쪽 채널보다 늦는 샘플 수. 음수면 왼쪽이 늦다. */
    var lag = 0
        private set

    /** 마지막 조각의 채널별 peak. */
    var peakLeft = 0f
        private set
    var peakRight = 0f
        private set

    /** 앞 조각의 끝부분을 이만큼 남겨 둔다. 양쪽 방향의 시간차를 모두 맞추려면 [maxLag]의 두 배가 필요하다. */
    private val history = 2 * maxLag

    // 아래 네 배열은 [앞 조각의 끝 history개][이번 조각] 순서로 담는다.
    private var left = FloatArray(history)
    private var right = FloatArray(history)
    private var edgeLeft = FloatArray(history)
    private var edgeRight = FloatArray(history)
    private var lastLeft = 0f
    private var lastRight = 0f

    /** 시간차 후보별 상호상관. 최근 조각일수록 크게 반영한 누적값이다. */
    private val score = FloatArray(2 * maxLag + 1)

    /**
     * @param interleaved 왼쪽, 오른쪽 순서로 번갈아 담긴 샘플
     * @param frames 채널당 샘플 수
     * @return 길이가 [frames]인 mono 샘플
     */
    fun process(interleaved: FloatArray, frames: Int): FloatArray {
        if (frames <= 0) return FloatArray(0)
        require(interleaved.size >= frames * 2) { "interleaved buffer is shorter than $frames frames" }
        val size = history + frames
        if (left.size < size) {
            left = left.copyOf(size)
            right = right.copyOf(size)
            edgeLeft = edgeLeft.copyOf(size)
            edgeRight = edgeRight.copyOf(size)
        }

        var peakL = 0f
        var peakR = 0f
        for (i in 0 until frames) {
            val l = interleaved[2 * i]
            val r = interleaved[2 * i + 1]
            left[history + i] = l
            right[history + i] = r
            // 저음이 강한 음성은 상호상관의 봉우리가 완만해서 시간차가 흐려진다. 고음을 키운 신호로 상관을 구한다.
            edgeLeft[history + i] = l - PRE_EMPHASIS * lastLeft
            edgeRight[history + i] = r - PRE_EMPHASIS * lastRight
            lastLeft = l
            lastRight = r
            if (abs(l) > peakL) peakL = abs(l)
            if (abs(r) > peakR) peakR = abs(r)
        }
        peakLeft = peakL
        peakRight = peakR

        val previousLag = lag
        lag = estimateLag(frames)

        val out = FloatArray(frames)
        for (i in 0 until frames) {
            // 왼쪽의 maxLag + i번째 샘플과, 그보다 lag만큼 뒤에 있는 오른쪽 샘플이 같은 소리다.
            val a = maxLag + i
            val mixed = 0.5f * (left[a] + right[a + lag])
            out[i] = if (lag == previousLag) {
                mixed
            } else {
                // 시간차가 바뀐 조각에서는 앞의 값에서 새 값으로 서서히 넘어가 끊기는 소리를 막는다.
                val w = (i + 1f) / frames
                (1f - w) * 0.5f * (left[a] + right[a + previousLag]) + w * mixed
            }
        }

        System.arraycopy(left, frames, left, 0, history)
        System.arraycopy(right, frames, right, 0, history)
        System.arraycopy(edgeLeft, frames, edgeLeft, 0, history)
        System.arraycopy(edgeRight, frames, edgeRight, 0, history)
        return out
    }

    private fun estimateLag(frames: Int): Int {
        for (k in -maxLag..maxLag) {
            var sum = 0f
            for (i in 0 until frames) sum += edgeLeft[maxLag + i] * edgeRight[maxLag + i + k]
            score[k + maxLag] = DECAY * score[k + maxLag] + sum
        }
        var best = lag
        for (k in -maxLag..maxLag) {
            if (score[k + maxLag] > score[best + maxLag]) best = k
        }
        val bestScore = score[best + maxLag]
        val currentScore = score[lag + maxLag]
        // 비슷한 후보 사이를 오가지 않도록, 지금 값보다 뚜렷하게 나을 때만 바꾼다.
        return if (bestScore > 0f && bestScore > maxOf(currentScore, 0f) * SWITCH_RATIO) best else lag
    }

    companion object {
        const val DEFAULT_MAX_LAG = 8

        private const val PRE_EMPHASIS = 0.9f

        /** 조각(32 ms) 하나가 지날 때마다 누적값에 곱하는 값. 약 0.3초 동안의 입력이 시간차를 정한다. */
        private const val DECAY = 0.9f
        private const val SWITCH_RATIO = 1.15f
    }
}
