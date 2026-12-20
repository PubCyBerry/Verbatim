package dev.verbatim.demo.engine

import android.os.SystemClock

/** 단어 하나와 그 단어가 발화된 시각. 시각은 전사한 오디오의 시작을 0으로 센다. */
data class Word(val text: String, val startMs: Long, val endMs: Long)

data class AsrResult(
    val text: String,
    /** transcribe_status 값. [Status.OK]가 아니어도 text가 채워져 있을 수 있다. */
    val status: Int,
    val audioMs: Long,
    val wallMs: Long,
    val melMs: Float,
    val encodeMs: Float,
    val decodeMs: Float,
    /** 단어 타임스탬프. 요청하지 않았거나 모델이 제공하지 않으면 비어 있다. */
    val words: List<Word> = emptyList(),
) {
    val aborted: Boolean get() = status == Status.ABORTED
    val ok: Boolean get() = status == Status.OK
    /** 출력 토큰 한도나 반복 감지로 중간에 끊겼지만 text는 유효한 경우. */
    val truncated: Boolean get() = status == Status.OUTPUT_TRUNCATED || status == Status.OUTPUT_REPETITION
    val usable: Boolean get() = ok || truncated
    /** 처리 시간 / 음성 길이. 1보다 작으면 실시간보다 빠르다. */
    val rtf: Float get() = if (audioMs > 0) wallMs.toFloat() / audioMs else 0f
}

/**
 * transcribe.cpp로 연 음성 인식 GGUF 모델 하나와 세션 하나.
 *
 * [transcribe]는 한 번에 한 스레드에서만 호출한다. [abort]만 다른 스레드에서 호출할 수 있다.
 */
class AsrEngine private constructor(
    private var handle: Long,
    val threads: Int,
    /** encoder를 NPU에서 실행하는지 여부. 나머지 연산은 [backend]가 실행한다. */
    val onNpu: Boolean,
) : AutoCloseable {

    val description: String = Native.asrDescribe(handle)

    /** 모델이 실제로 올라간 장치의 이름. "CPU", "Vulkan0", "GPUOpenCL" 등. */
    val backend: String = Native.asrBackend(handle)

    /** 모델이 GPU에 올라갔는지 여부. */
    val onGpu: Boolean get() = !backend.equals(ComputeDevice.CPU_ID, ignoreCase = true)

    /** GPU나 NPU를 쓰는지 여부. */
    val accelerated: Boolean get() = onGpu || onNpu

    /** clean과 verbatim 모드를 고를 수 있는 모델인지 여부. Cohere Transcribe 2만 해당한다. */
    val supportsStyle: Boolean = Native.asrSupportsStyle(handle)

    /** 단어 타임스탬프를 내는 모델인지 여부. */
    val supportsWords: Boolean = Native.asrSupportsWords(handle)

    /** 다른 모델이 쓴 글에 단어 타임스탬프를 붙일 수 있는 모델인지 여부. Cohere Transcribe 2 계열만 해당한다. */
    val canAlign: Boolean = Native.asrCanAlign(handle)

    /**
     * 첫 전사의 앞뒤에 호출된다. GPU에서는 첫 전사 때 shader가 컴파일되고 NPU에서는 그래프가 처음 실행되므로,
     * 그 도중에 앱이 종료되는 경우를 다음 실행에서 알아낼 수 있도록 기록하는 데 쓴다.
     */
    var firstRunGuard: RunGuard? = null

    /**
     * @param language 언어 코드, null이면 자동 감지
     * @param clean true면 간투어와 반복을 제거한 clean 모드, false면 verbatim 모드. [supportsStyle]이 false면 무시된다.
     * @param words true면 단어 타임스탬프도 구한다. [supportsWords]가 false면 무시된다.
     */
    fun transcribe(pcm: FloatArray, nSamples: Int, language: String?, clean: Boolean, words: Boolean = false): AsrResult {
        check(handle != 0L) { "AsrEngine is closed" }
        val guard = firstRunGuard
        guard?.enter()
        val t0 = SystemClock.elapsedRealtime()
        val status = Native.asrRun(handle, pcm, nSamples, language, clean, words)
        val wall = SystemClock.elapsedRealtime() - t0
        if (guard != null) {
            guard.exit()
            // 중단된 전사는 모델을 끝까지 실행하지 않았으므로 다음 전사에서 다시 기록한다.
            if (status != Status.ABORTED) firstRunGuard = null
        }
        val text = String(Native.asrText(handle), Charsets.UTF_8).trim()
        val t = Native.asrTimings(handle)
        return AsrResult(
            text = text,
            status = status,
            audioMs = nSamples * 1000L / SAMPLE_RATE,
            wallMs = wall,
            melMs = t[1],
            encodeMs = t[2],
            decodeMs = t[3],
            words = if (words && supportsWords) readWords() else emptyList(),
        )
    }

    /**
     * [text]를 [pcm]에 맞춰 정렬해 단어 타임스탬프를 구한다. 전사는 하지 않고 encoder만 실행한다.
     *
     * @param language 언어 코드, null이면 글자 종류를 보고 정한다
     * @return 정렬하지 못하면 빈 목록. [canAlign]이 false이거나 오디오가 encoder 한 번에 들어가지 않는 경우다.
     */
    fun align(pcm: FloatArray, nSamples: Int, language: String?, text: String): List<Word> {
        check(handle != 0L) { "AsrEngine is closed" }
        if (!canAlign || text.isBlank()) return emptyList()
        val status = Native.asrAlign(handle, pcm, nSamples, language, text.toByteArray(Charsets.UTF_8))
        return if (status == Status.OK) readWords() else emptyList()
    }

    private fun readWords(): List<Word> {
        val times = Native.asrWordTimes(handle)
        val texts = String(Native.asrWordTexts(handle), Charsets.UTF_8).split('\n')
        val n = minOf(times.size / 2, texts.size)
        return List(n) { i -> Word(texts[i], times[2 * i], times[2 * i + 1]) }
    }

    /** 진행 중인 [transcribe]를 중단시키거나(true) 중단 요청을 해제한다(false). */
    fun abort(value: Boolean) {
        val h = handle
        if (h != 0L) Native.asrSetAbort(h, value)
    }

    override fun close() {
        val h = handle
        handle = 0L
        if (h != 0L) Native.asrClose(h)
    }

    interface RunGuard {
        fun enter()
        fun exit()
    }

    companion object {
        const val SAMPLE_RATE = 16_000

        /**
         * @param device 모델을 올릴 GPU. null이면 CPU만 쓴다.
         * @param npuDir 모델의 encoder를 NPU에서 실행하는 파일이 있는 폴더. 주면 [device]는 무시하고 나머지 연산을 CPU에서 실행한다.
         * @throws IllegalStateException 모델 파일을 열 수 없거나 장치를 초기화하지 못했을 때
         */
        fun open(modelPath: String, threads: Int, device: ComputeDevice? = null, npuDir: String? = null): AsrEngine {
            val index = if (npuDir != null) -1 else device?.index ?: -1
            return AsrEngine(Native.asrOpen(modelPath, threads, index, npuDir), threads, onNpu = npuDir != null)
        }

        fun statusString(status: Int): String = Native.statusString(status)

        val runtimeVersion: String get() = Native.version()
    }
}
