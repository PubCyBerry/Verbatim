package dev.verbatim.demo.engine

import android.os.SystemClock

data class AsrResult(
    val text: String,
    /** transcribe_status 값. [Status.OK]가 아니어도 text가 채워져 있을 수 있다. */
    val status: Int,
    val audioMs: Long,
    val wallMs: Long,
    val melMs: Float,
    val encodeMs: Float,
    val decodeMs: Float,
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
class AsrEngine private constructor(private var handle: Long, val threads: Int) : AutoCloseable {

    val description: String = Native.asrDescribe(handle)

    /** clean과 verbatim 모드를 고를 수 있는 모델인지 여부. Cohere Transcribe 2만 해당한다. */
    val supportsStyle: Boolean = Native.asrSupportsStyle(handle)

    /**
     * @param language 언어 코드, null이면 자동 감지
     * @param clean true면 간투어와 반복을 제거한 clean 모드, false면 verbatim 모드. [supportsStyle]이 false면 무시된다.
     */
    fun transcribe(pcm: FloatArray, nSamples: Int, language: String?, clean: Boolean): AsrResult {
        check(handle != 0L) { "AsrEngine is closed" }
        val t0 = SystemClock.elapsedRealtime()
        val status = Native.asrRun(handle, pcm, nSamples, language, clean)
        val wall = SystemClock.elapsedRealtime() - t0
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
        )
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

    companion object {
        const val SAMPLE_RATE = 16_000

        /** @throws IllegalStateException 모델 파일을 열 수 없을 때 */
        fun open(modelPath: String, threads: Int): AsrEngine = AsrEngine(Native.asrOpen(modelPath, threads), threads)

        fun statusString(status: Int): String = Native.statusString(status)

        val runtimeVersion: String get() = Native.version()
    }
}
