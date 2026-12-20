package dev.verbatim.demo.model

import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest
import java.util.zip.DataFormatException
import java.util.zip.Inflater

/**
 * zip 안에 deflate로 압축돼 있던 데이터를 [input]에서 읽어 풀어서 [output]에 쓴다.
 *
 * @param maxBytes 푼 데이터가 이 크기를 넘으면 중단한다.
 * @param onProgress 버퍼 하나를 처리할 때마다 호출된다. 취소 여부를 확인하는 데 쓴다.
 * @return 푼 데이터의 SHA-256 (소문자 16진수)
 * @throws IOException 데이터가 손상됐거나 중간에 끝났거나 [maxBytes]를 넘었을 때
 */
internal fun inflateRaw(input: InputStream, output: OutputStream, maxBytes: Long, onProgress: () -> Unit = {}): String {
    // zip의 항목에는 zlib header가 없다(nowrap).
    val inflater = Inflater(true)
    val digest = MessageDigest.getInstance("SHA-256")
    try {
        val compressed = ByteArray(1 shl 16)
        val plain = ByteArray(1 shl 16)
        var written = 0L
        var padded = false
        while (!inflater.finished()) {
            if (inflater.needsInput()) {
                val n = input.read(compressed)
                when {
                    n > 0 -> inflater.setInput(compressed, 0, n)
                    n == 0 -> continue
                    padded -> throw IOException("압축된 데이터가 중간에 끝났습니다")
                    else -> {
                        // header 없이 풀 때 zlib이 마지막에 한 바이트를 더 읽으려는 경우가 있다.
                        padded = true
                        inflater.setInput(byteArrayOf(0), 0, 1)
                    }
                }
            }
            val n = try {
                inflater.inflate(plain)
            } catch (e: DataFormatException) {
                throw IOException("압축된 데이터가 손상됐습니다", e)
            }
            if (n == 0 && inflater.needsDictionary()) throw IOException("압축된 데이터가 손상됐습니다")
            written += n
            if (written > maxBytes) throw IOException("압축을 푼 크기가 예상보다 큽니다")
            output.write(plain, 0, n)
            digest.update(plain, 0, n)
            onProgress()
        }
    } finally {
        inflater.end()
    }
    return digest.digest().joinToString("") { "%02x".format(it) }
}
