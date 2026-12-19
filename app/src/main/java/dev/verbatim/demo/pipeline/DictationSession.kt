package dev.verbatim.demo.pipeline

import dev.verbatim.demo.audio.AudioBuffer
import dev.verbatim.demo.audio.AudioChunk
import dev.verbatim.demo.audio.AudioLevel
import dev.verbatim.demo.audio.AutoGain
import dev.verbatim.demo.engine.VadEngine
import dev.verbatim.demo.vad.VadConfig
import dev.verbatim.demo.vad.VadEvent
import dev.verbatim.demo.vad.VadSegmenter

/** 전사 요청마다 읽는 설정. 녹음 도중에 바꾸면 다음 요청부터 적용된다. */
data class AsrOptions(
    /** 언어 코드. null이면 모델이 자동 감지한다. */
    val language: String?,
    /** true면 clean 모드, false면 verbatim 모드. */
    val clean: Boolean,
    /** 말하는 도중에 중간 결과를 보여 줄지 여부. */
    val partials: Boolean,
    /** 확정된 구간에서 단어 타임스탬프도 구할지 여부. */
    val words: Boolean,
)

data class DictationOptions(
    val vad: VadConfig,
    val asr: () -> AsrOptions,
    /** 작은 입력을 [AutoGain]으로 키울지 여부. */
    val autoGain: Boolean = true,
    /** 중간 결과를 다시 뽑는 최소 간격. */
    val partialIntervalMs: Int = DEFAULT_PARTIAL_INTERVAL_MS,
    /** 구간이 이만큼 쌓인 뒤부터 중간 결과를 뽑는다. */
    val partialMinAudioMs: Int = 800,
) {
    companion object {
        const val DEFAULT_PARTIAL_INTERVAL_MS = 600
    }
}

/** 입력 조각 하나를 처리한 뒤의 상태. 화면의 입력 크기 표시에 쓴다. */
data class AudioFrame(
    /** 증폭하기 전 입력의 peak (dBFS). */
    val inputDb: Float,
    /** 이 조각에 적용한 증폭량 (dB). 증폭하지 않으면 0. */
    val gainDb: Float,
    /** VAD가 마지막으로 낸 음성 확률. */
    val prob: Float,
    val inSpeech: Boolean,
    /** 스테레오 입력일 때 왼쪽, 오른쪽 채널의 peak (dBFS). mono 입력이면 null. */
    val channelDb: FloatArray? = null,
)

/**
 * 녹음 한 번(시작부터 정지까지)의 스트리밍 처리.
 *
 * 오디오 조각을 받을 때마다 VAD로 프레임 확률을 구하고, [VadSegmenter]가 구간을 닫으면
 * 그 구간을 [AsrWorker]에 final로 넘긴다. 구간이 열려 있는 동안에는 그 구간의 시작부터
 * 현재까지 쌓인 오디오를 partial로 넘겨 중간 결과를 얻는다. 이미 닫힌 구간은 다시 넘기지 않는다.
 *
 * 모든 메서드는 같은 스레드(또는 직렬 dispatcher)에서 호출한다.
 */
class DictationSession(
    private val vad: VadEngine,
    private val worker: AsrWorker,
    private val options: DictationOptions,
    /** 이 세션의 첫 구간에 붙일 id. 구간 id는 세션을 넘어 앱 전체에서 겹치지 않게 한다. */
    private val firstSegmentId: Int,
    private val listener: Listener,
) {
    interface Listener {
        fun onAudioFrame(frame: AudioFrame)
        fun onSegmentStart(segmentId: Int)
        /** VAD가 구간을 닫아 전사 대기열에 넣었다. */
        fun onSegmentClosed(segmentId: Int, audioMs: Long)
        fun onSegmentDiscarded(segmentId: Int)
    }

    private val config = options.vad.copy(frameSamples = vad.frameSamples)
    private val buffer = AudioBuffer()
    private val segmenter = VadSegmenter(config, ::onVadEvent)
    private val autoGain = if (options.autoGain) AutoGain(config.sampleRate) else null
    private val idleKeep = config.msToSamples(config.preRollMs) + 2L * config.frameSamples
    private val partialInterval = config.msToSamples(options.partialIntervalMs)
    private val partialMinAudio = config.msToSamples(options.partialMinAudioMs)
    private var lastPartialAt = 0L
    private var lastProb = 0f

    /** 이 세션이 지금까지 연 구간 수. 다음 세션의 [firstSegmentId]를 정할 때 쓴다. */
    var segmentsOpened = 0
        private set

    init {
        vad.reset()
    }

    fun onAudio(chunk: AudioChunk) {
        val inputDb = AudioLevel.toDb(AudioLevel.peak(chunk.samples))
        // VAD와 전사 모델에는 같은 (증폭한) 오디오가 들어간다.
        val audio = autoGain?.process(chunk.samples) ?: chunk.samples
        buffer.append(audio)
        for (prob in vad.feed(audio)) {
            segmenter.accept(prob)
            lastProb = prob
        }
        listener.onAudioFrame(
            AudioFrame(
                inputDb = inputDb,
                gainDb = AudioLevel.toDb(autoGain?.gain ?: 1f),
                prob = lastProb,
                inSpeech = segmenter.inSpeech,
                channelDb = chunk.channelPeaks?.let { peaks -> FloatArray(peaks.size) { AudioLevel.toDb(peaks[it]) } },
            ),
        )
        if (segmenter.inSpeech) {
            maybeOfferPartial()
        } else {
            buffer.dropBefore(buffer.endSample - idleKeep)
        }
    }

    /** 입력이 끝났을 때(정지 또는 파일 끝) 호출한다. 열려 있는 구간을 닫아 전사 대기열에 넣는다. */
    fun finish() {
        segmenter.flush(buffer.endSample)
    }

    private fun globalId(localId: Int) = firstSegmentId + localId

    private fun onVadEvent(event: VadEvent) {
        when (event) {
            is VadEvent.SpeechStart -> {
                segmentsOpened++
                lastPartialAt = event.startSample
                listener.onSegmentStart(globalId(event.segmentId))
            }
            is VadEvent.SpeechEnd -> {
                val pcm = buffer.copyRange(event.startSample, event.endSample)
                buffer.dropBefore(event.endSample)
                val id = globalId(event.segmentId)
                val asr = options.asr()
                listener.onSegmentClosed(id, pcm.size * 1000L / config.sampleRate)
                worker.submitFinal(id, pcm, asr.language, asr.clean, asr.words)
            }
            is VadEvent.SpeechDiscard -> listener.onSegmentDiscarded(globalId(event.segmentId))
        }
    }

    private fun maybeOfferPartial() {
        val now = buffer.endSample
        val start = segmenter.segmentStart
        if (now - start < partialMinAudio || now - lastPartialAt < partialInterval) return
        val asr = options.asr()
        if (!asr.partials || !worker.isIdle) return
        if (!worker.partialFits((now - start) * 1000L / config.sampleRate)) return
        val pcm = buffer.copyRange(start, now)
        if (worker.offerPartial(globalId(segmenter.segmentId), pcm, asr.language, asr.clean)) {
            lastPartialAt = now
        }
    }
}
