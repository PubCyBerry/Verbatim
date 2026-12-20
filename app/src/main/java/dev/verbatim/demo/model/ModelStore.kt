package dev.verbatim.demo.model

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.FlowCollector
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

    /** `/sdcard/Android/data/dev.verbatim.demo/files/models` */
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

    /** [npu]의 파일을 두는 폴더. PC에서 변환한 파일도 여기에 복사한다. */
    fun npuDir(npu: NpuSpec): File = File(modelsDir, npu.dirName)

    fun isNpuInstalled(npu: NpuSpec): Boolean = File(npuDir(npu), npu.fileName).let {
        it.isFile && it.length() > 0 && (npu.download == null || it.length() == npu.download.sizeBytes)
    }

    /** 받다 만 압축 파일의 크기. 없으면 0. */
    fun npuPartialBytes(npu: NpuSpec): Long = npuPartFile(npu).let { if (it.isFile) it.length() else 0L }

    fun deleteNpu(npu: NpuSpec) {
        npuDir(npu).deleteRecursively()
    }

    private fun npuPartFile(npu: NpuSpec) = File(npuDir(npu), npu.fileName + ".deflate.part")

    /** [file]을 처음부터 끝까지 읽어 운영체제의 page cache에 올린다. 읽은 내용은 버린다. */
    fun preload(file: File) {
        file.inputStream().use { input ->
            val buf = ByteArray(1 shl 20)
            while (input.read(buf) >= 0) Unit
        }
    }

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
        fetch(spec.url, start = 0, total = spec.sizeBytes, part = part)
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
     * [npu]의 파일을 내려받는다. zip 안의 압축된 범위만 받고, 다 받은 뒤에 압축을 풀면서 SHA-256을 확인한다.
     * 중간에 끊기면 다음 호출에서 이어 받는다. 진행 상황의 크기는 압축된 크기다.
     */
    fun downloadNpu(npu: NpuSpec): Flow<DownloadState> = flow {
        val source = npu.download ?: throw IOException("앱에서 받을 수 없는 파일입니다")
        val dir = npuDir(npu).apply { mkdirs() }
        val part = npuPartFile(npu)
        val target = File(dir, npu.fileName)
        fetch(source.url, start = source.offset, total = source.compressedBytes, part = part)
        emit(DownloadState.Verifying)
        val unpacked = File(dir, npu.fileName + ".tmp")
        val context = currentCoroutineContext()
        try {
            val actual = part.inputStream().use { input ->
                unpacked.outputStream().use { output -> inflateRaw(input, output, source.sizeBytes) { context.ensureActive() } }
            }
            if (unpacked.length() != source.sizeBytes || !actual.equals(source.sha256, ignoreCase = true)) {
                part.delete()
                throw IOException("파일 검증(SHA-256)에 실패해 받은 파일을 지웠습니다")
            }
            target.delete()
            if (!unpacked.renameTo(target)) throw IOException("NPU용 encoder 파일을 저장하지 못했습니다")
            part.delete()
        } finally {
            unpacked.delete()
        }
        emit(DownloadState.Done)
    }.flowOn(Dispatchers.IO)

    /**
     * [url]의 [start]번째 바이트부터 [total]바이트를 [part]에 받는다. [part]에 이미 받은 만큼은 건너뛴다.
     *
     * @throws IOException 서버가 요청을 거절했거나 받은 크기가 [total]과 다를 때
     */
    private suspend fun FlowCollector<DownloadState>.fetch(url: String, start: Long, total: Long, part: File) {
        if (part.length() > total) part.delete()
        var offset = if (part.isFile) part.length() else 0L

        if (offset < total) {
            // 파일 전체를 받을 때는 서버가 Range를 무시해도 처음부터 받으면 된다. 파일의 일부를 받을 때는 그럴 수 없다.
            val wholeFile = start == 0L
            val conn = (URL(url).openConnection() as HttpURLConnection).apply {
                connectTimeout = 20_000
                readTimeout = 30_000
                instanceFollowRedirects = true
                when {
                    !wholeFile -> setRequestProperty("Range", "bytes=${start + offset}-${start + total - 1}")
                    offset > 0 -> setRequestProperty("Range", "bytes=$offset-")
                }
            }
            try {
                when (val code = conn.responseCode) {
                    HttpURLConnection.HTTP_PARTIAL -> Unit
                    HttpURLConnection.HTTP_OK ->
                        if (wholeFile) offset = 0L else throw IOException("다운로드 서버가 파일의 일부만 받는 요청을 지원하지 않습니다")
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
                        emit(DownloadState.Progress(done, total, 0))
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
                                emit(DownloadState.Progress(done, total, speed))
                            }
                        }
                        emit(DownloadState.Progress(done, total, speed))
                    }
                }
            } finally {
                conn.disconnect()
            }
        }

        if (part.length() != total) {
            throw IOException("받은 크기가 다릅니다 (${part.length()} / ${total}바이트). 다시 시도하면 이어 받습니다")
        }
    }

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
