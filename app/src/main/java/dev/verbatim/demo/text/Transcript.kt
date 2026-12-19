package dev.verbatim.demo.text

/** 확정된 구간들을 이어 붙여 본문을 만든다. */
class TranscriptBuilder {

    private val pieces = ArrayList<String>()

    val isEmpty: Boolean get() = pieces.isEmpty()

    fun appendText(text: String) {
        val t = text.trim()
        if (t.isNotEmpty()) pieces += t
    }

    fun clear() = pieces.clear()

    fun text(): String = buildString {
        for (piece in pieces) {
            if (isNotEmpty() && needsSpace(last(), piece.first())) append(' ')
            append(piece)
        }
    }

    /** 중국어와 일본어는 띄어 쓰지 않는다. */
    private fun needsSpace(prev: Char, next: Char): Boolean = !(isUnspacedScript(prev) && isUnspacedScript(next))

    private fun isUnspacedScript(ch: Char): Boolean = when (Character.UnicodeScript.of(ch.code)) {
        Character.UnicodeScript.HAN, Character.UnicodeScript.HIRAGANA, Character.UnicodeScript.KATAKANA -> true
        else -> ch in '\u3000'..'\u303F' || ch in '\uFF00'..'\uFFEF'
    }
}
