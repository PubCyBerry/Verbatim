package dev.verbatim.demo.engine

/** 화자 구분 모델이 낸 발화 시간을 정리한다. */
object SpeakerTurns {

    /**
     * 이보다 짧은 발화는 버린다. 단어 하나를 말하기에도 짧은 시간이다.
     *
     * 처음 나온 화자의 짧은 발화처럼 모델이 화자를 확신하지 못하는 구간에서는 확률이 기준값을 수십 ms만 넘기도 한다.
     * 그런 값으로 화자를 정하면 틀리므로 그 구간은 화자를 표시하지 않는다.
     */
    const val MIN_TURN_MS = 200L

    /**
     * @param flat [시작 ms, 끝 ms, 화자 번호]가 되풀이되는 배열
     * @return [MIN_TURN_MS] 이상인 발화 시간. 시작 시각 순서다.
     */
    fun fromSegments(flat: LongArray): List<SpeakerTurn> =
        List(flat.size / 3) { SpeakerTurn(flat[it * 3 + 2].toInt(), flat[it * 3], flat[it * 3 + 1]) }
            .filter { it.endMs - it.startMs >= MIN_TURN_MS }
            .sortedWith(compareBy({ it.startMs }, { it.speaker }))
}
