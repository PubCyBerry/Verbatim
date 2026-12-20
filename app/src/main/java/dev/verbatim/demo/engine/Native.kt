package dev.verbatim.demo.engine

/** libverbatim_jni.so(transcribe.cpp)에 대한 JNI 선언. 구현은 app/src/main/cpp/verbatim_jni.cpp. */
internal object Native {
    init {
        System.loadLibrary("verbatim_jni")
    }

    external fun version(): String
    external fun statusString(status: Int): String

    external fun initBackends(allowVulkan: Boolean, allowOpenCl: Boolean): Int
    external fun devices(): Array<String?>

    /** NPU를 쓸 수 있으면 그 설명을 돌려주고, 쓸 수 없으면 이유를 담은 IllegalStateException을 던진다. */
    external fun npuProbe(libraryDir: String): String

    /** @param npuDir 모델의 encoder를 NPU에서 실행하는 파일이 있는 폴더. null이면 [deviceIndex]의 장치에 모델 전체를 올린다. */
    external fun asrOpen(path: String, threads: Int, deviceIndex: Int, npuDir: String?): Long
    external fun asrDescribe(handle: Long): String
    external fun asrBackend(handle: Long): String
    external fun asrSupportsStyle(handle: Long): Boolean
    external fun asrSupportsWords(handle: Long): Boolean
    external fun asrRun(handle: Long, pcm: FloatArray, nSamples: Int, language: String?, clean: Boolean, words: Boolean): Int
    external fun asrCanAlign(handle: Long): Boolean
    external fun asrAlign(handle: Long, pcm: FloatArray, nSamples: Int, language: String?, text: ByteArray): Int
    external fun asrText(handle: Long): ByteArray
    external fun asrWordTimes(handle: Long): LongArray
    external fun asrWordTexts(handle: Long): ByteArray
    external fun asrTimings(handle: Long): FloatArray
    external fun asrSetAbort(handle: Long, abort: Boolean)
    external fun asrClose(handle: Long)

    external fun vadOpen(path: String): Long
    external fun vadFrameSamples(handle: Long): Int
    external fun vadFeed(handle: Long, pcm: FloatArray, nSamples: Int): FloatArray
    external fun vadReset(handle: Long)
    external fun vadClose(handle: Long)

    /** 화자 구분 모델을 CPU에 올리고 스트림을 시작한다. */
    external fun diarOpen(path: String, threads: Int): Long
    external fun diarMaxSpeakers(handle: Long): Int

    /**
     * 구간 하나를 스트림에 넣고 그 구간에서 누가 말했는지 돌려준다.
     * [시작 ms, 끝 ms, 화자 번호]가 되풀이되는 배열이고 시각은 구간의 시작부터 센다.
     */
    external fun diarSegment(handle: Long, pcm: FloatArray, nSamples: Int): LongArray

    /** 지금까지의 화자를 잊는다. 다음에 처음 말하는 화자가 다시 1번이 된다. */
    external fun diarReset(handle: Long)
    external fun diarClose(handle: Long)
}

/** transcribe.h의 transcribe_status 중 앱이 구분해서 처리하는 값. */
internal object Status {
    const val OK = 0
    const val ABORTED = 13
    const val OUTPUT_TRUNCATED = 18
    const val OUTPUT_REPETITION = 19
}
