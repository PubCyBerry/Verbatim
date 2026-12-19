package dev.verbatim.demo.model

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException
import java.io.RandomAccessFile
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

sealed interface DownloadState {
    data class Progress(val doneBytes: Long, val totalBytes: Long, val bytesPerSec: Long) : DownloadState
    data object Verifying : DownloadState
    data object Done : DownloadState
}

/** 기기 안의 모델 파일 위치를 관리하고 내려받는다. */
class ModelStore(private val context: Context) {

    /** `/sdcard/Android/data/dev.verbatim.demo/files/models`. adb push로 직접 넣을 수도 있다. */
    val modelsDir: File by lazy {
        val base = context.getExternalFilesDir(null) ?: context.filesDir
        File(base, "models").apply { mkdirs() }
    }

    fun fileFor(spec: ModelSpec): File = File(modelsDir, spec.fileName)

    fun isInstalled(spec: ModelSpec): Boolean = fileFor(spec).let { it.isFile && it.length() == spec.sizeBytes }

    /** 받다 만 파일의 크기. 없으면 0. */
    fun partialBytes(spec: ModelSpec): Long = partFile(spec).let { if (it.isFile) it.length() else 0L }

    fun delete(spec: ModelSpec) {
        fileFor(spec).delete()
        partFile(spec).delete()
    }

    private fun partFile(spec: ModelSpec) = File(modelsDir, spec.fileName + ".part")

    /** APK에 들어 있는 asset을 mmap할 수 있도록 앱 내부 저장소로 복사한다. 이미 있으면 그대로 쓴다. */
    suspend fun installAsset(assetName: String): File = withContext(Dispatchers.IO) {
        val out = File(context.filesDir, assetName)
        val expected = context.assets.openFd(assetName).use { it.length }
        if (!out.isFile || out.length() != expected) {
            val tmp = File(context.filesDir, "$assetName.tmp")
            context.assets.open(assetName).use { input -> tmp.outputStream().use { input.copyTo(it) } }
            if (!tmp.renameTo(out)) throw IOException("$assetName 복사에 실패했습니다")
        }
        out
    }

    /**
     * [spec]을 내려받는다. 중간에 끊기면 다음 호출에서 이어 받는다.
     * 끝나면 SHA-256을 확인하고, 다르면 파일을 지우고 [IOException]을 던진다.
     */
    fun download(spec: ModelSpec): Flow<DownloadState> = flow {
        val part = partFile(spec)
        val target = fileFor(spec)
        if (part.length() > spec.sizeBytes) part.delete()
        var offset = if (part.isFile) part.length() else 0L

        if (offset < spec.sizeBytes) {
            val conn = (URL(spec.url).openConnection() as HttpURLConnection).apply {
                connectTimeout = 20_000
                readTimeout = 30_000
                instanceFollowRedirects = true
                if (offset > 0) setRequestProperty("Range", "bytes=$offset-")
            }
            try {
                when (val code = conn.responseCode) {
                    HttpURLConnection.HTTP_PARTIAL -> Unit
                    HttpURLConnection.HTTP_OK -> offset = 0L // 서버가 Range를 무시했으므로 처음부터 받는다.
                    else -> throw IOException("다운로드 서버 응답 오류 (HTTP $code)")
                }
                RandomAccessFile(part, "rw").use { raf ->
                    raf.setLength(offset)
                    raf.seek(offset)
                    conn.inputStream.use { input ->
                        val buf = ByteArray(1 shl 16)
                        var done = offset
                        var windowStart = System.nanoTime()
                        var windowBytes = 0L
                        var speed = 0L
                        emit(DownloadState.Progress(done, spec.sizeBytes, 0))
                        while (true) {
                            currentCoroutineContext().ensureActive()
                            val n = input.read(buf)
                            if (n < 0) break
                            raf.write(buf, 0, n)
                            done += n
                            windowBytes += n
                            val elapsed = System.nanoTime() - windowStart
                            if (elapsed >= 500_000_000L) {
                                speed = windowBytes * 1_000_000_000L / elapsed
                                windowStart = System.nanoTime()
                                windowBytes = 0
                                emit(DownloadState.Progress(done, spec.sizeBytes, speed))
                            }
                        }
                        emit(DownloadState.Progress(done, spec.sizeBytes, speed))
                    }
                }
            } finally {
                conn.disconnect()
            }
        }

        if (part.length() != spec.sizeBytes) {
            throw IOException("받은 크기가 다릅니다 (${part.length()} / ${spec.sizeBytes}바이트). 다시 시도하면 이어 받습니다")
        }
        emit(DownloadState.Verifying)
        val actual = sha256(part)
        if (!actual.equals(spec.sha256, ignoreCase = true)) {
            part.delete()
            throw IOException("파일 검증(SHA-256)에 실패해 받은 파일을 지웠습니다")
        }
        target.delete()
        if (!part.renameTo(target)) throw IOException("모델 파일을 저장하지 못했습니다")
        emit(DownloadState.Done)
    }.flowOn(Dispatchers.IO)

    /**
     * 사용자가 고른 GGUF 파일을 [spec]의 자리로 복사한다. PC에서 받은 파일을 옮겨 넣을 때 쓴다.
     * 크기와 SHA-256이 [spec]과 같아야 한다.
     */
    fun import(spec: ModelSpec, uri: Uri): Flow<DownloadState> = flow {
        val size = context.contentResolver.query(uri, arrayOf(OpenableColumns.SIZE), null, null, null)?.use { c ->
            if (c.moveToFirst() && !c.isNull(0)) c.getLong(0) else -1L
        } ?: -1L
        if (size >= 0 && size != spec.sizeBytes) {
            throw IOException("${spec.fileName}과 크기가 다른 파일입니다")
        }
        val part = partFile(spec)
        val input = context.contentResolver.openInputStream(uri) ?: throw IOException("파일을 열 수 없습니다")
        input.use { src ->
            part.outputStream().use { dst ->
                val buf = ByteArray(1 shl 20)
                var done = 0L
                var lastEmit = 0L
                while (true) {
                    currentCoroutineContext().ensureActive()
                    val n = src.read(buf)
                    if (n < 0) break
                    dst.write(buf, 0, n)
                    done += n
                    if (done - lastEmit >= 32L shl 20) {
                        lastEmit = done
                        emit(DownloadState.Progress(done, spec.sizeBytes, 0))
                    }
                }
            }
        }
        if (part.length() != spec.sizeBytes) {
            part.delete()
            throw IOException("${spec.fileName}과 크기가 다른 파일입니다")
        }
        emit(DownloadState.Verifying)
        if (!sha256(part).equals(spec.sha256, ignoreCase = true)) {
            part.delete()
            throw IOException("파일 검증(SHA-256)에 실패했습니다. ${spec.fileName}이 맞는지 확인하세요")
        }
        val target = fileFor(spec)
        target.delete()
        if (!part.renameTo(target)) throw IOException("모델 파일을 저장하지 못했습니다")
        emit(DownloadState.Done)
    }.flowOn(Dispatchers.IO)

    private suspend fun sha256(file: File): String {
        val digest = MessageDigest.getInstance("SHA-256")
        file.inputStream().use { input ->
            val buf = ByteArray(1 shl 20)
            while (true) {
                currentCoroutineContext().ensureActive()
                val n = input.read(buf)
                if (n < 0) break
                digest.update(buf, 0, n)
            }
        }
        return digest.digest().joinToString("") { "%02x".format(it) }
    }
}
