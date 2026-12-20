package dev.verbatim.demo.engine

/** 화자 한 명이 이어서 말한 시간. 시각은 구간의 시작을 0으로 센다. */
data class SpeakerTurn(val speaker: Int, val startMs: Long, val endMs: Long)

/**
 * 화자 구분 모델 하나와 그 스트림.
 *
 * 구간을 말한 순서대로 넣으면 모델이 앞선 구간의 화자를 기억해 같은 사람에게 같은 번호를 준다.
 * 번호는 처음 말한 순서대로 1부터 붙는다. 한 번에 한 스레드에서만 쓴다.
 */
class DiarEngine private constructor(private var handle: Long) : AutoCloseable {

    /** 모델이 구분할 수 있는 화자 수. */
    val maxSpeakers: Int = Native.diarMaxSpeakers(handle)

    /**
     * 구간 하나에서 누가 말했는지 구한다. 결과는 시작 시각 순서이고, 모델이 화자를 확신하지 못한 구간에서는 비어 있다.
     *
     * @throws IllegalStateException 모델 실행에 실패했을 때. 이때 화자 번호는 처음부터 다시 매겨진다.
     */
    fun label(pcm: FloatArray, nSamples: Int = pcm.size): List<SpeakerTurn> {
        check(handle != 0L) { "DiarEngine is closed" }
        return SpeakerTurns.fromSegments(Native.diarSegment(handle, pcm, nSamples))
    }

    /** 지금까지의 화자를 잊는다. 다음에 처음 말하는 화자가 다시 1번이 된다. */
    fun reset() {
        if (handle != 0L) Native.diarReset(handle)
    }

    override fun close() {
        val h = handle
        handle = 0L
        if (h != 0L) Native.diarClose(h)
    }

    companion object {
        /** @throws IllegalStateException 모델 파일을 열 수 없을 때 */
        fun open(modelPath: String, threads: Int): DiarEngine = DiarEngine(Native.diarOpen(modelPath, threads))
    }
}
