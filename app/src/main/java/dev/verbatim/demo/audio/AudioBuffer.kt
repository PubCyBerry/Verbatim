package dev.verbatim.demo.audio

/**
 * 스트림 시작부터 센 절대 샘플 위치로 읽는 오디오 버퍼.
 * 뒤에 계속 붙이고([append]) 앞쪽은 필요 없어지면 버린다([dropBefore]). 스레드 안전하지 않다.
 */
class AudioBuffer(initialCapacity: Int = 16_000 * 8) {

    private var data = FloatArray(initialCapacity)
    private var size = 0

    /** 버퍼가 가지고 있는 첫 샘플의 절대 위치. */
    var startSample = 0L
        private set

    /** 마지막 샘플 다음 위치. 지금까지 받은 전체 샘플 수와 같다. */
    val endSample: Long get() = startSample + size

    fun append(src: FloatArray, n: Int = src.size) {
        if (n <= 0) return
        if (size + n > data.size) {
            var capacity = data.size
            while (capacity < size + n) capacity *= 2
            data = data.copyOf(capacity)
        }
        System.arraycopy(src, 0, data, size, n)
        size += n
    }

    /** [from, to) 범위를 복사한다. 버퍼에 없는 부분은 잘라 낸다. */
    fun copyRange(from: Long, to: Long): FloatArray {
        val a = from.coerceIn(startSample, endSample)
        val b = to.coerceIn(a, endSample)
        val offset = (a - startSample).toInt()
        return data.copyOfRange(offset, offset + (b - a).toInt())
    }

    /** [sample] 이전 샘플을 버린다. */
    fun dropBefore(sample: Long) {
        val drop = (sample.coerceAtMost(endSample) - startSample).toInt()
        if (drop <= 0) return
        System.arraycopy(data, drop, data, 0, size - drop)
        size -= drop
        startSample += drop
    }

    fun clear() {
        size = 0
        startSample = 0L
    }
}
