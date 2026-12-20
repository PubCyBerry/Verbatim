package dev.verbatim.demo.text

import dev.verbatim.demo.engine.SpeakerTurn

/** 한 화자가 이어서 말한 글. */
data class SpeakerRun(val speaker: Int, val text: String)

/** 구간의 글을 화자별로 나눈다. */
object SpeakerRuns {

    /** 단어가 어느 화자의 발화 시간과도 겹치지 않을 때, 이 거리 안에 있는 가장 가까운 발화의 화자를 쓴다. */
    const val NEAREST_MS = 300L

    /** 단어 하나의 글과 발화 시각. 시각은 구간의 시작을 0으로 센다. */
    data class Word(val text: String, val startMs: Long, val endMs: Long)

    /** 구간에서 가장 오래 말한 화자. [turns]가 비어 있으면 null. */
    fun dominant(turns: List<SpeakerTurn>): Int? =
        turns.groupBy { it.speaker }
            .mapValues { (_, own) -> own.sumOf { it.endMs - it.startMs } }
            .entries
            // 길이가 같으면 먼저 말한 화자.
            .maxWithOrNull(compareBy<Map.Entry<Int, Long>> { it.value }.thenByDescending { e -> turns.first { it.speaker == e.key }.startMs })
            ?.key

    /**
     * [text]를 화자가 바뀌는 곳에서 나눈다.
     *
     * 단어 타임스탬프가 있으면 단어마다 발화 시간이 가장 많이 겹치는 화자를 고르고, 같은 화자가 이어진 단어를 한 덩어리로 묶는다.
     * 단어 타임스탬프가 없으면 가장 오래 말한 화자 한 명의 글로 본다. [turns]가 비어 있으면 빈 목록.
     */
    fun split(text: String, words: List<Word>, turns: List<SpeakerTurn>): List<SpeakerRun> {
        val main = dominant(turns) ?: return emptyList()
        if (words.isEmpty()) return listOf(SpeakerRun(main, text))

        val speakers = IntArray(words.size)
        var previous: Int? = null
        for ((i, word) in words.withIndex()) {
            // 화자를 알 수 없는 단어는 앞 단어의 화자를 따른다.
            previous = speakerAt(word.startMs, word.endMs, turns) ?: previous
            speakers[i] = previous ?: 0
        }
        // 맨 앞의 알 수 없는 단어는 뒤에 처음 나오는 화자를 따른다.
        val firstKnown = speakers.firstOrNull { it != 0 } ?: main
        for (i in speakers.indices) if (speakers[i] == 0) speakers[i] = firstKnown else break

        // 원문의 띄어쓰기와 문장 부호를 지키려고 단어가 글의 어디에 있는지 찾는다. 찾지 못하면 단어를 공백으로 잇는다.
        val offsets = IntArray(words.size)
        var cursor = 0
        var located = true
        for ((i, word) in words.withIndex()) {
            val token = word.text.trim()
            val at = if (token.isEmpty()) -1 else text.indexOf(token, cursor)
            if (at < 0) {
                located = false
                break
            }
            offsets[i] = at
            cursor = at + token.length
        }

        val runs = ArrayList<SpeakerRun>()
        var first = 0
        for (i in 1..words.size) {
            if (i < words.size && speakers[i] == speakers[first]) continue
            val piece = if (located) {
                text.substring(if (first == 0) 0 else offsets[first], if (i < words.size) offsets[i] else text.length).trim()
            } else {
                words.subList(first, i).joinToString(" ") { it.text.trim() }
            }
            if (piece.isNotEmpty()) runs += SpeakerRun(speakers[first], piece)
            first = i
        }
        return runs
    }

    /** [startMs]부터 [endMs]까지와 가장 많이 겹치는 화자. 겹치는 화자가 없으면 [NEAREST_MS] 안의 가장 가까운 화자, 그것도 없으면 null. */
    private fun speakerAt(startMs: Long, endMs: Long, turns: List<SpeakerTurn>): Int? {
        val end = maxOf(endMs, startMs + 1)
        val overlap = HashMap<Int, Long>()
        for (turn in turns) {
            val shared = minOf(end, turn.endMs) - maxOf(startMs, turn.startMs)
            if (shared > 0) overlap.merge(turn.speaker, shared, Long::plus)
        }
        overlap.maxByOrNull { it.value }?.let { return it.key }
        val nearest = turns.minByOrNull { gap(startMs, end, it) } ?: return null
        return nearest.speaker.takeIf { gap(startMs, end, nearest) <= NEAREST_MS }
    }

    private fun gap(startMs: Long, endMs: Long, turn: SpeakerTurn): Long =
        maxOf(turn.startMs - endMs, startMs - turn.endMs, 0)
}
