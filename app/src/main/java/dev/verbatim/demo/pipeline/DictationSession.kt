package dev.verbatim.demo.pipeline

import dev.verbatim.demo.audio.AudioBuffer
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
)

data class DictationOptions(
    val vad: VadConfig,
    val asr: () -> AsrOptions,
    /** 중간 결과를 다시 뽑는 최소 간격. */
    val partialIntervalMs: Int = 600,
    /** 구간이 이만큼 쌓인 뒤부터 중간 결과를 뽑는다. */
    val partialMinAudioMs: Int = 800,
)

/**
 * 녹음 한 번(시작부터 정지까지)의 스트리밍 처리.
 *
 * 오디오 조각을 받을 때마다 VAD로 프레임 확률을 구하고, [VadSegmenter]가 구간을 닫으면
 * 그 구간을 [AsrWorker]에 final로 넘긴다. 구간이 열려 있는 동안에는 지금까지 쌓인 오디오를
 * partial로 넘겨 중간 결과를 얻는다.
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
        fun onVadFrame(prob: Float, inSpeech: Boolean)
        fun onSegmentStart(segmentId: Int)
        /** VAD가 구간을 닫아 전사 대기열에 넣었다. */
        fun onSegmentClosed(segmentId: Int, audioMs: Long)
        fun onSegmentDiscarded(segmentId: Int)
    }

    private val config = options.vad.copy(frameSamples = vad.frameSamples)
    private val buffer = AudioBuffer()
    private val segmenter = VadSegmenter(config, ::onVadEvent)
    private val idleKeep = config.msToSamples(config.preRollMs) + 2L * config.frameSamples
    private val partialInterval = config.msToSamples(options.partialIntervalMs)
    private val partialMinAudio = config.msToSamples(options.partialMinAudioMs)
    private var lastPartialAt = 0L

    /** 이 세션이 지금까지 연 구간 수. 다음 세션의 [firstSegmentId]를 정할 때 쓴다. */
    var segmentsOpened = 0
        private set

    init {
        vad.reset()
    }

    fun onAudio(chunk: FloatArray) {
        buffer.append(chunk)
        for (prob in vad.feed(chunk)) {
            segmenter.accept(prob)
            listener.onVadFrame(prob, segmenter.inSpeech)
        }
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
                worker.submitFinal(id, pcm, asr.language, asr.clean)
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
        val pcm = buffer.copyRange(start, now)
        if (worker.offerPartial(globalId(segmenter.segmentId), pcm, asr.language, asr.clean)) {
            lastPartialAt = now
        }
    }
}
