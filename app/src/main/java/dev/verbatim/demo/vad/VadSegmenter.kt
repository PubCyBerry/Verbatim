package dev.verbatim.demo.vad

/**
 * 구간 분할 설정. 시간 단위는 ms.
 *
 * Cohere Transcribe 2는 한 번에 35초까지 한 조각으로 처리하므로 [maxSpeechMs]는 그보다 짧게 둔다.
 */
data class VadConfig(
    val sampleRate: Int = 16_000,
    val frameSamples: Int = 512,
    /** 이 확률 이상인 프레임에서 발화가 시작된다. */
    val threshold: Float = 0.5f,
    /** 발화 중 이 확률 미만인 프레임을 침묵으로 센다. */
    val negThreshold: Float = 0.35f,
    /** 이보다 짧은 발화는 버린다. */
    val minSpeechMs: Int = 250,
    /** 침묵이 이만큼 이어지면 구간을 닫는다. */
    val minSilenceMs: Int = 600,
    /** 발화 시작점 앞에 붙이는 오디오 길이. */
    val preRollMs: Int = 250,
    /** 마지막 발화 프레임 뒤에 붙이는 오디오 길이. */
    val postRollMs: Int = 200,
    /**
     * 구간이 이 길이를 넘으면 구간을 닫는 데 필요한 침묵 길이를 줄이기 시작한다.
     * [maxSpeechMs]에 가까워질수록 짧은 쉼에서도 닫히고, [maxSpeechMs]에서는 [softMaxSilenceMs]만 있으면 닫힌다.
     */
    val softMaxSpeechMs: Int = 15_000,
    val softMaxSilenceMs: Int = 150,
    /** 쉼이 없어도 이 길이에서 구간을 강제로 나눈다. */
    val maxSpeechMs: Int = 30_000,
) {
    init {
        require(negThreshold <= threshold) { "negThreshold must not exceed threshold" }
        require(softMaxSpeechMs < maxSpeechMs) { "softMaxSpeechMs must be shorter than maxSpeechMs" }
    }

    fun msToSamples(ms: Int): Long = ms.toLong() * sampleRate / 1000
}

sealed interface VadEvent {
    val segmentId: Int

    /** 발화가 시작됐다. [startSample]은 pre-roll을 포함한 구간 시작 위치. */
    data class SpeechStart(override val segmentId: Int, val startSample: Long) : VadEvent

    /** 구간이 닫혔다. 오디오 범위는 [startSample, endSample). [forced]는 최대 길이 때문에 나뉜 경우. */
    data class SpeechEnd(
        override val segmentId: Int,
        val startSample: Long,
        val endSample: Long,
        val forced: Boolean,
    ) : VadEvent

    /** [VadConfig.minSpeechMs]보다 짧아서 버려졌다. */
    data class SpeechDiscard(override val segmentId: Int) : VadEvent
}

/**
 * 프레임별 음성 확률을 받아 발화 구간을 만든다. Silero의 `get_speech_timestamps`와 같은
 * 히스테리시스(threshold / negThreshold) 규칙을 스트리밍으로 적용하고, 받아쓰기에 맞게
 * pre-roll과 최대 길이 분할을 더했다.
 *
 * 샘플 위치는 스트림 시작부터 센 절대 위치이며, n번째 프레임은 [n * frameSamples, (n+1) * frameSamples)를 덮는다.
 * 스레드 안전하지 않다.
 */
class VadSegmenter(private val config: VadConfig, private val onEvent: (VadEvent) -> Unit) {

    private val frameSamples = config.frameSamples.toLong()
    private val minSpeech = config.msToSamples(config.minSpeechMs)
    private val minSilence = config.msToSamples(config.minSilenceMs)
    private val preRoll = config.msToSamples(config.preRollMs)
    private val postRoll = config.msToSamples(config.postRollMs)
    private val softMax = config.msToSamples(config.softMaxSpeechMs)
    private val softMaxSilence = minOf(config.msToSamples(config.softMaxSilenceMs), minSilence)
    private val hardMax = config.msToSamples(config.maxSpeechMs)

    private var frameIndex = 0L
    private var nextSegmentId = 0

    var inSpeech = false
        private set
    var segmentId = -1
        private set

    /** 현재 구간의 시작 위치(pre-roll 포함). [inSpeech]일 때만 의미가 있다. */
    var segmentStart = 0L
        private set

    private var speechOnset = 0L
    private var silenceStart = -1L
    private var lastSegmentEnd = 0L

    /** 지금까지 처리한 샘플 수. */
    val processedSamples: Long get() = frameIndex * frameSamples

    fun accept(prob: Float) {
        val frameStart = frameIndex * frameSamples
        val frameEnd = frameStart + frameSamples
        frameIndex++

        if (!inSpeech) {
            if (prob >= config.threshold) {
                open(onset = frameStart, start = maxOf(frameStart - preRoll, lastSegmentEnd, 0L))
            }
            return
        }

        if (prob >= config.threshold) {
            silenceStart = -1L
        } else if (prob < config.negThreshold && silenceStart < 0) {
            silenceStart = frameStart
        }

        val length = frameEnd - segmentStart
        if (silenceStart >= 0) {
            if (frameEnd - silenceStart >= requiredSilence(length)) {
                close(speechEnd = silenceStart, now = frameEnd, forced = false)
                return
            }
        }
        if (length >= hardMax) {
            if (silenceStart >= 0) {
                // 짧은 쉼 한가운데라면 그 쉼에서 닫는다.
                close(speechEnd = silenceStart, now = frameEnd, forced = true)
            } else {
                // 쉼 없이 말이 이어지는 경우: 여기서 자르고 바로 다음 구간을 연다.
                onEvent(VadEvent.SpeechEnd(segmentId, segmentStart, frameEnd, forced = true))
                lastSegmentEnd = frameEnd
                inSpeech = false
                open(onset = frameEnd, start = frameEnd)
            }
        }
    }

    /** 길이가 [length]인 구간을 닫는 데 필요한 침묵 길이. 긴 구간일수록 짧아진다. */
    private fun requiredSilence(length: Long): Long {
        if (length <= softMax) return minSilence
        val over = (length - softMax).coerceAtMost(hardMax - softMax)
        return minSilence - (minSilence - softMaxSilence) * over / (hardMax - softMax)
    }

    /** 입력이 끝났을 때 호출한다. 열려 있는 구간이 있으면 [totalSamples]에서 닫는다. */
    fun flush(totalSamples: Long = processedSamples) {
        if (!inSpeech) return
        val end = if (silenceStart >= 0) silenceStart else totalSamples
        close(speechEnd = end, now = maxOf(totalSamples, end), forced = false)
    }

    fun reset() {
        frameIndex = 0L
        inSpeech = false
        segmentId = -1
        segmentStart = 0L
        speechOnset = 0L
        silenceStart = -1L
        lastSegmentEnd = 0L
    }

    private fun open(onset: Long, start: Long) {
        inSpeech = true
        segmentId = nextSegmentId++
        speechOnset = onset
        segmentStart = start
        silenceStart = -1L
        onEvent(VadEvent.SpeechStart(segmentId, segmentStart))
    }

    private fun close(speechEnd: Long, now: Long, forced: Boolean) {
        inSpeech = false
        silenceStart = -1L
        if (speechEnd - speechOnset < minSpeech) {
            onEvent(VadEvent.SpeechDiscard(segmentId))
            return
        }
        val end = minOf(speechEnd + postRoll, now)
        lastSegmentEnd = end
        onEvent(VadEvent.SpeechEnd(segmentId, segmentStart, end, forced))
    }
}
