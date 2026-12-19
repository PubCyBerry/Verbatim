package dev.verbatim.demo.engine

/**
 * Silero VAD 스트리밍 세션. 16 kHz mono float 샘플을 임의 크기로 넣으면
 * 완성된 프레임(512 샘플, 32 ms)마다 음성 확률을 하나씩 돌려준다.
 */
class VadEngine private constructor(private var handle: Long) : AutoCloseable {

    /** 프레임 하나의 샘플 수. */
    val frameSamples: Int = Native.vadFrameSamples(handle)

    /** 이번 호출로 완성된 프레임들의 음성 확률. 완성된 프레임이 없으면 빈 배열. */
    fun feed(pcm: FloatArray, nSamples: Int = pcm.size): FloatArray {
        check(handle != 0L) { "VadEngine is closed" }
        return Native.vadFeed(handle, pcm, nSamples)
    }

    /** 스트림 상태와 프레임 번호를 초기화한다. */
    fun reset() {
        if (handle != 0L) Native.vadReset(handle)
    }

    override fun close() {
        val h = handle
        handle = 0L
        if (h != 0L) Native.vadClose(h)
    }

    companion object {
        /** @throws IllegalStateException 모델 파일을 열 수 없을 때 */
        fun open(modelPath: String): VadEngine = VadEngine(Native.vadOpen(modelPath))
    }
}
