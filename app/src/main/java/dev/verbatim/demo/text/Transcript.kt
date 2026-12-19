package dev.verbatim.demo.text

/** 구간 하나가 통째로 명령어일 때 실행하는 편집 동작. */
enum class VoiceCommand { NEW_LINE, NEW_PARAGRAPH, DELETE_LAST }

object VoiceCommands {

    private val phrases: Map<String, VoiceCommand> = buildMap {
        listOf("줄바꿈", "줄바꿔", "줄바꿔줘", "새줄", "다음줄", "newline", "nextline")
            .forEach { put(it, VoiceCommand.NEW_LINE) }
        listOf("새문단", "문단바꿈", "문단바꿔", "문단바꿔줘", "다음문단", "newparagraph", "nextparagraph")
            .forEach { put(it, VoiceCommand.NEW_PARAGRAPH) }
        listOf("방금거지워", "방금거지워줘", "방금것지워", "방금것지워줘", "마지막문장지워", "마지막문장지워줘", "scratchthat", "deletethat")
            .forEach { put(it, VoiceCommand.DELETE_LAST) }
    }

    /** 구간 전체가 명령어 문구와 일치하면 그 명령을 돌려준다. 공백, 문장 부호, 대소문자는 무시한다. */
    fun parse(text: String): VoiceCommand? {
        val key = buildString {
            for (ch in text) if (ch.isLetterOrDigit()) append(ch.lowercaseChar())
        }
        return phrases[key]
    }
}

/** 확정된 구간들을 이어 붙여 본문을 만든다. */
class TranscriptBuilder {

    private val pieces = ArrayList<String>()

    val isEmpty: Boolean get() = pieces.isEmpty()

    fun appendText(text: String) {
        val t = text.trim()
        if (t.isNotEmpty()) pieces += t
    }

    fun newLine() {
        if (pieces.isNotEmpty()) pieces += "\n"
    }

    fun newParagraph() {
        if (pieces.isNotEmpty()) pieces += "\n\n"
    }

    /** 마지막 문장 조각을 지운다. 그 뒤에 붙어 있던 줄바꿈도 함께 지운다. */
    fun deleteLast() {
        while (pieces.isNotEmpty() && pieces.last().isBlank()) pieces.removeAt(pieces.lastIndex)
        if (pieces.isNotEmpty()) pieces.removeAt(pieces.lastIndex)
    }

    fun clear() = pieces.clear()

    fun text(): String = buildString {
        for (piece in pieces) {
            if (isNotEmpty() && !piece.isBlank() && needsSpace(last(), piece.first())) append(' ')
            append(piece)
        }
    }

    private fun needsSpace(prev: Char, next: Char): Boolean {
        if (prev == '\n') return false
        // 중국어와 일본어는 띄어 쓰지 않는다.
        return !(isUnspacedScript(prev) && isUnspacedScript(next))
    }

    private fun isUnspacedScript(ch: Char): Boolean = when (Character.UnicodeScript.of(ch.code)) {
        Character.UnicodeScript.HAN, Character.UnicodeScript.HIRAGANA, Character.UnicodeScript.KATAKANA -> true
        else -> ch in '\u3000'..'\u303F' || ch in '\uFF00'..'\uFFEF'
    }
}
