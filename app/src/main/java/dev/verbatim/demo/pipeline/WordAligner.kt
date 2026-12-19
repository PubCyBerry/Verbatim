package dev.verbatim.demo.pipeline

import android.util.Log
import dev.verbatim.demo.engine.AsrEngine
import dev.verbatim.demo.engine.Word
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

/**
 * 단어 타임스탬프를 내지 못하는 모델의 전사 결과에 단어별 시각을 붙인다.
 *
 * 정렬 모델(Cohere Transcribe 2 계열)의 encoder로 같은 음성을 다시 읽고, 다른 모델이 쓴 글을 그 출력에 맞춰 정렬한다.
 * 전사와 다른 스레드에서 실행하므로 전사 결과는 정렬을 기다리지 않고 먼저 전달된다.
 *
 * @param engine 정렬 모델. 이 객체가 소유하며 [close]에서 닫는다.
 */
class WordAligner(private val engine: AsrEngine, private val listener: Listener) : AutoCloseable {

    fun interface Listener {
        /** [words]가 비어 있으면 정렬하지 못한 것이다. */
        fun onWords(segmentId: Int, words: List<Word>)
    }

    private val executor = Executors.newSingleThreadExecutor { Thread(it, "verbatim-align") }

    /** [cancelAll]이 호출될 때마다 올라간다. 그 전에 넣은 작업의 결과는 전달하지 않는다. */
    private val generation = AtomicInteger()

    fun submit(segmentId: Int, pcm: FloatArray, language: String?, text: String) {
        val submitted = generation.get()
        executor.execute {
            if (submitted != generation.get()) return@execute
            val words = try {
                engine.align(pcm, pcm.size, language, text)
            } catch (t: Throwable) {
                Log.e(TAG, "align failed", t)
                emptyList()
            }
            if (submitted == generation.get()) listener.onWords(segmentId, words)
        }
    }

    /** 기다리는 작업을 버린다. 실행 중인 작업은 끝까지 실행되지만 결과는 전달하지 않는다. */
    fun cancelAll() {
        generation.incrementAndGet()
    }

    /** 실행 중인 작업이 끝날 때까지 기다린 뒤 정렬 모델을 닫는다. */
    override fun close() {
        cancelAll()
        executor.shutdown()
        executor.awaitTermination(30, TimeUnit.SECONDS)
        engine.close()
    }

    private companion object {
        const val TAG = "Verbatim"
    }
}
