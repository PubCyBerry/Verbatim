package dev.verbatim.demo.ui

import java.io.File

/** 앱 프로세스의 메모리 사용량. `/proc/self/status`에서 읽는다. */
internal object ProcessMemory {

    /** 지금 물리 메모리에 올라와 있는 크기(RSS). mmap으로 연 모델 가중치 중 읽힌 부분도 포함된다. 읽지 못하면 0. */
    fun rssBytes(): Long = read("VmRSS:")

    /** 프로세스가 시작된 뒤 RSS의 최댓값. 읽지 못하면 0. */
    fun peakRssBytes(): Long = read("VmHWM:")

    private fun read(key: String): Long = runCatching {
        File("/proc/self/status").useLines { lines ->
            val line = lines.firstOrNull { it.startsWith(key) } ?: return@useLines 0L
            // "VmRSS:    123456 kB"
            line.substring(key.length).trim().substringBefore(' ').toLong() * 1024
        }
    }.getOrDefault(0L)
}
