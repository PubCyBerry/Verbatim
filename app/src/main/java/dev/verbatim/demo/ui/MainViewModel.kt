package dev.verbatim.demo.ui

import android.app.Application
import android.os.SystemClock
import android.util.Log
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import dev.verbatim.demo.audio.AudioSource
import dev.verbatim.demo.audio.MicSource
import dev.verbatim.demo.audio.WavAssetSource
import dev.verbatim.demo.engine.AsrEngine
import dev.verbatim.demo.engine.AsrResult
import dev.verbatim.demo.engine.ComputeDevice
import dev.verbatim.demo.engine.ComputeDevices
import dev.verbatim.demo.engine.NativeGuard
import dev.verbatim.demo.engine.VadEngine
import dev.verbatim.demo.model.DownloadState
import dev.verbatim.demo.model.ModelCatalog
import dev.verbatim.demo.model.ModelSpec
import dev.verbatim.demo.model.ModelStore
import dev.verbatim.demo.pipeline.AsrOptions
import dev.verbatim.demo.pipeline.AsrWorker
import dev.verbatim.demo.pipeline.AudioFrame
import dev.verbatim.demo.pipeline.DictationOptions
import dev.verbatim.demo.pipeline.DictationSession
import dev.verbatim.demo.text.TranscriptBuilder
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.updateAndGet
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import java.util.Locale
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

class MainViewModel(app: Application) : AndroidViewModel(app) {

    private class Engine(val asr: AsrEngine, val vad: VadEngine, val worker: AsrWorker) {
        fun close() {
            worker.close()
            asr.close()
            vad.close()
        }
    }

    private val store = ModelStore(app)
    private val settingsStore = SettingsStore(app)
    private val guard = NativeGuard(app)

    /** VAD와 구간 분할을 순서대로 처리하는 직렬 dispatcher. */
    private val pipeline = Dispatchers.Default.limitedParallelism(1)

    private val _state = MutableStateFlow(UiState(settings = settingsStore.load(), modelsDir = store.modelsDir.path))
    val state: StateFlow<UiState> = _state.asStateFlow()

    private val _meter = MutableStateFlow(MeterUi())
    /** 입력 크기와 VAD 상태. 오디오 조각마다 바뀌므로 [state]와 따로 둔다. */
    val meter: StateFlow<MeterUi> = _meter.asStateFlow()

    private val segmentIds = AtomicInteger(0)

    /** 모델을 올릴 수 있는 GPU 장치. [backendsJob]이 끝난 뒤에 읽는다. */
    @Volatile
    private var devices: List<ComputeDevice> = emptyList()

    @Volatile
    private var engine: Engine? = null

    // 아래 세 개는 main 스레드에서만 접근한다.
    private var engineJob: Job? = null
    private var recordJob: Job? = null
    private val transfers = HashMap<String, Job>()

    /** 연산 백엔드 등록. 다른 네이티브 호출보다 먼저 끝나야 하므로 엔진을 열기 전에 기다린다. */
    private val backendsJob: Job = viewModelScope.launch(Dispatchers.IO) { initBackends() }

    init {
        refreshModels()
        reloadEngine()
    }

    // ---------------------------------------------------------------- 연산 장치

    private fun initBackends() {
        // 지난 실행이 GPU 드라이버 코드 안에서 끝났다면 같은 일을 되풀이하지 않는다.
        val unfinished = guard.takeUnfinished()
        if (unfinished != null) Log.w(TAG, "previous run ended during native phase '$unfinished'")
        when (unfinished) {
            null -> Unit
            NativeGuard.PROBE -> {
                guard.gpuBlocked = true
                showMessage("GPU 장치를 확인하던 중 앱이 종료되어 GPU를 끕니다")
            }
            else -> {
                useCpu()
                showMessage("GPU로 실행하던 중 앱이 종료되어 실행 장치를 CPU로 되돌렸습니다")
            }
        }
        val blocked = guard.gpuBlocked
        val found = runCatching {
            if (blocked) {
                ComputeDevices.init(allowGpu = false)
            } else {
                guard.enter(NativeGuard.PROBE)
                try {
                    ComputeDevices.init(allowGpu = true)
                } finally {
                    guard.exit()
                }
            }
        }.onFailure { Log.e(TAG, "backend init failed", it) }.getOrDefault(emptyList())
        for (device in found) Log.i(TAG, "compute device: ${device.id} (${device.description}), ${device.memoryBytes shr 20} MB")
        devices = found
        _state.update { it.copy(devices = found, gpuBlocked = blocked) }
    }

    /** 실행 장치 설정을 CPU로 바꿔 저장한다. 엔진은 다시 열지 않는다. */
    private fun useCpu() {
        val reverted = _state.updateAndGet { it.copy(settings = it.settings.copy(device = ComputeDevice.CPU_ID)) }.settings
        settingsStore.save(reverted)
    }

    /** GPU 장치 확인을 막아 둔 상태를 푼다. 백엔드는 프로세스에서 한 번만 등록되므로 앱을 다시 시작해야 적용된다. */
    fun retryGpuProbe() {
        guard.gpuBlocked = false
        _state.update { it.copy(gpuBlocked = false) }
        showMessage("앱을 다시 시작하면 GPU 장치를 다시 확인합니다")
    }

    // ---------------------------------------------------------------- 엔진

    /** 현재 설정의 모델과 스레드 수로 엔진을 다시 연다. 녹음 중이면 먼저 멈춘다. */
    private fun reloadEngine() {
        val previous = engineJob
        engineJob = viewModelScope.launch {
            previous?.join()
            recordJob?.cancelAndJoin()
            closeEngine()
            backendsJob.join()

            var settings = _state.value.settings
            var spec = ModelCatalog.byId(settings.modelId) ?: ModelCatalog.default
            if (!store.isInstalled(spec)) {
                // 선택한 모델 파일이 없으면 기기에 있는 다른 모델로 바꾼다.
                val installed = ModelCatalog.all.firstOrNull { store.isInstalled(it) }
                if (installed == null) {
                    _state.update { it.copy(engine = EngineUi.NoModel) }
                    return@launch
                }
                spec = installed
                settings = settings.copy(modelId = installed.id)
                val selected = settings
                _state.update { it.copy(settings = selected) }
                settingsStore.save(selected)
            }
            _state.update { it.copy(engine = EngineUi.Loading(spec.title)) }

            // 목록에 없는 장치(GPU를 꺼 둔 상태 등)가 설정에 남아 있으면 CPU로 연다.
            val device = devices.firstOrNull { it.id == settings.device }
            if (device == null && settings.device != ComputeDevice.CPU_ID) useCpu()
            var gpuFailure: String? = null
            var loadMs = 0L
            // 네이티브 로드는 중간에 멈출 수 없으므로 끝까지 실행한 뒤 취소 여부를 확인한다.
            val loaded = withContext(Dispatchers.IO + NonCancellable) {
                runCatching {
                    val vadFile = store.installAsset(VAD_ASSET)
                    val modelFile = store.fileFor(spec)
                    val t0 = SystemClock.elapsedRealtime()
                    // 가중치는 mmap으로 열려서 처음 쓰이는 순간에 저장소에서 읽힌다. 첫 발화가 느려지지 않도록
                    // 파일을 한 번 끝까지 읽어 page cache에 올려 둔다.
                    store.preload(modelFile)
                    val asr = if (device == null) {
                        AsrEngine.open(modelFile.path, settings.threads)
                    } else {
                        openOnGpu(modelFile.path, settings.threads, device) { gpuFailure = it }
                    }
                    val vad = try {
                        VadEngine.open(vadFile.path)
                    } catch (t: Throwable) {
                        asr.close()
                        throw t
                    }
                    loadMs = SystemClock.elapsedRealtime() - t0
                    Engine(asr, vad, AsrWorker(asr, workerListener))
                }
            }
            if (!isActive) {
                loaded.getOrNull()?.close()
                return@launch
            }
            if (gpuFailure != null && device != null) {
                useCpu()
                showMessage("${device.backendLabel}로 모델을 열지 못해 CPU로 열었습니다")
            }
            loaded.onSuccess { e ->
                engine = e
                Log.i(TAG, "engine ready: ${e.asr.description}, threads=${settings.threads}, load=${loadMs}ms, rss=${ProcessMemory.rssBytes() shr 20}MB")
                // 런타임은 백엔드를 장치 이름("CPU", "Vulkan0")으로 알려 준다.
                val gpu = !e.asr.backend.equals(ComputeDevice.CPU_ID, ignoreCase = true)
                val backend = when {
                    !gpu -> ComputeDevice.backendLabel(ComputeDevice.CPU_ID)
                    else -> devices.firstOrNull { it.name == e.asr.backend }?.backendLabel ?: e.asr.backend
                }
                _state.update {
                    it.copy(
                        engine = EngineUi.Ready(
                            spec, e.asr.description, backend, gpu, loadMs, settings.threads, e.asr.supportsStyle,
                        ),
                        // 가중치는 처음 전사할 때 메모리에 올라오므로 그 전의 값은 보여 주지 않는다.
                        memoryBytes = 0,
                        totalAudioMs = 0,
                        totalWallMs = 0,
                    )
                }
            }.onFailure { t ->
                Log.e(TAG, "engine load failed", t)
                _state.update { it.copy(engine = EngineUi.Failed(t.message ?: "모델을 열지 못했습니다")) }
            }
        }
    }

    /**
     * 모델을 GPU에 올린다. GPU가 초기화되지 않으면 [onFailure]에 이유를 넘기고 CPU로 연다.
     * 드라이버 안에서 앱이 죽는 경우는 [NativeGuard]가 다음 실행에서 처리한다.
     */
    private fun openOnGpu(path: String, threads: Int, device: ComputeDevice, onFailure: (String) -> Unit): AsrEngine {
        guard.enter(NativeGuard.LOAD)
        try {
            val asr = AsrEngine.open(path, threads, device)
            asr.firstRunGuard = object : AsrEngine.RunGuard {
                override fun enter() = guard.enter(NativeGuard.RUN)
                override fun exit() = guard.exit()
            }
            return asr
        } catch (e: IllegalStateException) {
            Log.w(TAG, "could not load on ${device.id}, falling back to CPU", e)
            onFailure(e.message ?: "unknown")
        } finally {
            guard.exit()
        }
        return AsrEngine.open(path, threads)
    }

    private suspend fun closeEngine() {
        val e = engine ?: return
        engine = null
        withContext(Dispatchers.IO + NonCancellable) { e.close() }
    }

    override fun onCleared() {
        val e = engine ?: return
        engine = null
        val recording = recordJob
        // viewModelScope는 이미 취소됐으므로 별도 스레드에서 닫는다. VAD를 쓰는 녹음 코루틴이 끝난 뒤에 닫아야 한다.
        thread(name = "verbatim-close") {
            runBlocking { recording?.join() }
            e.close()
        }
    }

    // ---------------------------------------------------------------- 녹음

    /** 마이크 받아쓰기를 시작한다. RECORD_AUDIO 권한은 호출하는 쪽에서 확인한다. 시작했으면 true. */
    fun startMic(): Boolean =
        start(MicSource(stereo = _state.value.settings.stereo, onNotice = ::showMessage), sampleTitle = null)

    /**
     * 내장 샘플 음성을 마이크 입력 대신 흘려보낸다.
     *
     * @param gainDb 샘플의 크기를 바꾸는 값. 작게 말한 상황을 시험할 때 음수를 준다.
     * @param noiseDb 더할 백색 잡음의 크기(dBFS). null이면 더하지 않는다.
     * @param stereoDelay null이 아니면 한 채널이 이 샘플 수만큼 늦은 스테레오 입력을 흉내 낸다.
     */
    fun playSample(
        sample: Sample,
        realtime: Boolean = true,
        gainDb: Float = 0f,
        noiseDb: Float? = null,
        stereoDelay: Int? = null,
    ): Boolean = start(
        WavAssetSource(getApplication(), sample.asset, realtime, gainDb, noiseDb, stereoDelay),
        sampleTitle = sample.title,
    )

    fun stop() {
        recordJob?.cancel()
    }

    /** 화면이 가려졌을 때 호출한다. 마이크 입력만 멈춘다. */
    fun onBackground() {
        if (_state.value.recording && _state.value.sampleTitle == null) stop()
    }

    private fun start(source: AudioSource, sampleTitle: String?): Boolean {
        val e = engine
        if (e == null) {
            showMessage("모델이 준비되지 않았습니다")
            return false
        }
        if (recordJob?.isActive == true) return false

        val settings = _state.value.settings
        val options = DictationOptions(
            vad = settings.vadConfig(),
            asr = { _state.value.settings.let { AsrOptions(it.language, it.clean, it.partials, it.wordTimestamps) } },
            autoGain = settings.autoGain,
        )
        _state.update { it.copy(recording = true, sampleTitle = sampleTitle) }
        val job = viewModelScope.launch(pipeline) {
            val session = DictationSession(e.vad, e.worker, options, segmentIds.get(), sessionListener(LevelHistory()))
            try {
                source.chunks().collect { session.onAudio(it) }
            } catch (c: CancellationException) {
                throw c
            } catch (t: Throwable) {
                Log.e(TAG, "audio input failed", t)
                showMessage(t.message ?: "오디오 입력 오류")
            } finally {
                // 말하는 중에 멈췄다면 그때까지의 음성을 마지막 구간으로 전사한다.
                session.finish()
                segmentIds.addAndGet(session.segmentsOpened)
            }
        }
        // 코루틴이 시작되기 전에 취소돼도 화면 상태가 녹음 중으로 남지 않게 한다.
        job.invokeOnCompletion {
            _meter.value = MeterUi()
            _state.update { it.copy(recording = false, sampleTitle = null) }
        }
        recordJob = job
        return true
    }

    /** 최근 입력 크기를 [MeterUi.HISTORY]개까지 기억한다. 녹음 코루틴에서만 쓴다. */
    private class LevelHistory {
        private val levels = FloatArray(MeterUi.HISTORY)
        private val speech = BooleanArray(MeterUi.HISTORY)
        private var count = 0

        fun add(level: Float, inSpeech: Boolean) {
            if (count == levels.size) {
                levels.copyInto(levels, 0, 1, count)
                speech.copyInto(speech, 0, 1, count)
                count--
            }
            levels[count] = level
            speech[count] = inSpeech
            count++
        }

        fun levels(): FloatArray = levels.copyOf(count)
        fun speech(): BooleanArray = speech.copyOf(count)
    }

    private fun sessionListener(history: LevelHistory) = object : DictationSession.Listener {
        override fun onAudioFrame(frame: AudioFrame) {
            history.add(MeterUi.normalize(frame.inputDb), frame.inSpeech)
            _meter.value = MeterUi(
                frame.prob, frame.inSpeech, frame.inputDb, frame.gainDb, frame.channelDb, history.levels(), history.speech(),
            )
        }

        override fun onSegmentStart(segmentId: Int) {
            val now = System.currentTimeMillis()
            updateSegment(segmentId) { it.copy(startedAt = now) }
        }

        override fun onSegmentClosed(segmentId: Int, audioMs: Long) =
            updateSegment(segmentId) { it.copy(state = SegmentState.QUEUED, audioMs = audioMs) }

        override fun onSegmentDiscarded(segmentId: Int) {
            _state.update { s -> s.copy(segments = s.segments.filterNot { it.id == segmentId }) }
        }
    }

    private val workerListener = object : AsrWorker.Listener {
        override fun onPartial(segmentId: Int, result: AsrResult) {
            Log.d(
                TAG,
                String.format(
                    Locale.US, "partial #%d audio=%.2fs wall=%.2fs text=%s",
                    segmentId, result.audioMs / 1000f, result.wallMs / 1000f, result.text,
                ),
            )
            // 말이 끝나지 않은 음성에도 모델이 마침표를 붙이므로 중간 결과에서는 뗀다.
            val text = result.text.trimEnd('.', '。')
            _state.update { s ->
                // 이미 확정된 구간의 늦은 중간 결과는 버린다.
                s.copy(segments = s.segments.map { if (it.id == segmentId && it.pending) it.copy(text = text) else it })
            }
        }

        override fun onFinal(segmentId: Int, result: AsrResult) {
            Log.i(
                TAG,
                String.format(
                    Locale.US, "segment #%d status=%d audio=%.2fs wall=%.2fs rtf=%.2f (mel %.0f, enc %.0f, dec %.0f ms) text=%s",
                    segmentId, result.status, result.audioMs / 1000f, result.wallMs / 1000f, result.rtf,
                    result.melMs, result.encodeMs, result.decodeMs, result.text,
                ),
            )
            val state: SegmentState
            var note: String? = null
            when {
                !result.usable -> {
                    state = SegmentState.FAILED
                    note = if (result.status == AsrWorker.STATUS_EXCEPTION) "전사 오류" else AsrEngine.statusString(result.status)
                }
                result.text.isEmpty() -> state = SegmentState.EMPTY
                else -> {
                    state = SegmentState.DONE
                    if (result.truncated) note = "출력이 중간에 끊김"
                }
            }
            val words = result.words.map { WordUi(it.text, it.startMs, it.endMs) }
            val memory = ProcessMemory.rssBytes()
            _state.update { s ->
                s.copy(
                    segments = s.segments.upsert(segmentId) {
                        it.copy(
                            state = state, text = result.text, audioMs = result.audioMs, wallMs = result.wallMs,
                            note = note, words = words,
                        )
                    },
                    totalAudioMs = s.totalAudioMs + result.audioMs,
                    totalWallMs = s.totalWallMs + result.wallMs,
                    memoryBytes = memory,
                )
            }
        }

        override fun onQueueChanged() {
            // 두 스레드가 동시에 갱신해도 마지막 값이 맞도록 update 블록 안에서 개수를 읽는다.
            _state.update { it.copy(pendingFinals = engine?.worker?.pendingFinals ?: 0) }
        }
    }

    private fun updateSegment(id: Int, transform: (SegmentUi) -> SegmentUi) {
        _state.update { s -> s.copy(segments = s.segments.upsert(id, transform)) }
    }

    private fun List<SegmentUi>.upsert(id: Int, transform: (SegmentUi) -> SegmentUi): List<SegmentUi> {
        val index = indexOfFirst { it.id == id }
        val updated = if (index >= 0) {
            toMutableList().also { it[index] = transform(it[index]) }
        } else {
            this + transform(SegmentUi(id, SegmentState.LISTENING))
        }
        return if (updated.size > MAX_SEGMENTS) updated.takeLast(MAX_SEGMENTS) else updated
    }

    /** 메시지를 모두 지운다. 전사를 기다리던 구간도 버린다. */
    fun clear() {
        engine?.worker?.cancelAll()
        _state.update {
            it.copy(segments = it.segments.filter { seg -> seg.state == SegmentState.LISTENING }, totalAudioMs = 0, totalWallMs = 0)
        }
    }

    // ---------------------------------------------------------------- 설정

    /** 바로 적용되는 설정(언어, 모드, 중간 결과)과 다음 녹음부터 적용되는 입력 설정(VAD, 증폭, 스테레오)을 바꾼다. */
    fun updateSettings(transform: (Settings) -> Settings) {
        val before = _state.value.settings
        val after = transform(before)
        if (after == before) return
        _state.update { it.copy(settings = after) }
        settingsStore.save(after)
        if (after.modelId != before.modelId || after.threads != before.threads || after.device != before.device) reloadEngine()
    }

    fun messageShown() {
        _state.update { it.copy(message = null) }
    }

    fun showMessage(text: String) {
        _state.update { it.copy(message = text) }
    }

    // ---------------------------------------------------------------- 모델 파일

    private fun refreshModels() {
        _state.update { s ->
            s.copy(
                models = ModelCatalog.all.map { spec ->
                    ModelUi(
                        spec = spec,
                        installed = store.isInstalled(spec),
                        partialBytes = store.partialBytes(spec),
                        transfer = s.models.firstOrNull { it.spec.id == spec.id }?.transfer,
                    )
                },
            )
        }
    }

    fun download(spec: ModelSpec) {
        val missing = spec.sizeBytes - store.partialBytes(spec)
        if (store.modelsDir.usableSpace < missing + FREE_SPACE_MARGIN) {
            showMessage("저장 공간이 부족합니다. ${formatBytes(missing)}가 더 필요합니다")
            return
        }
        transfer(spec, store.download(spec))
    }

    fun cancelTransfer(spec: ModelSpec) {
        transfers[spec.id]?.cancel()
    }

    private fun transfer(spec: ModelSpec, flow: Flow<DownloadState>) {
        if (transfers[spec.id]?.isActive == true) return
        setTransfer(spec, TransferUi(store.partialBytes(spec), spec.sizeBytes, 0, verifying = false))
        transfers[spec.id] = viewModelScope.launch {
            var installed = false
            try {
                flow.collect { st ->
                    when (st) {
                        is DownloadState.Progress ->
                            setTransfer(spec, TransferUi(st.doneBytes, st.totalBytes, st.bytesPerSec, verifying = false))
                        DownloadState.Verifying ->
                            setTransfer(spec, TransferUi(spec.sizeBytes, spec.sizeBytes, 0, verifying = true))
                        DownloadState.Done -> installed = true
                    }
                }
            } catch (c: CancellationException) {
                throw c
            } catch (t: Throwable) {
                Log.e(TAG, "model transfer failed", t)
                showMessage(t.message ?: "모델을 받지 못했습니다")
            } finally {
                setTransfer(spec, null)
                refreshModels()
            }
            if (installed) {
                val current = _state.value
                // 쓸 수 있는 모델이 없던 상태였다면 방금 받은 모델을 바로 연다.
                if (current.engine !is EngineUi.Ready && current.engine !is EngineUi.Loading) selectModel(spec)
            }
        }
    }

    private fun setTransfer(spec: ModelSpec, transfer: TransferUi?) {
        _state.update { s ->
            s.copy(models = s.models.map { if (it.spec.id == spec.id) it.copy(transfer = transfer) else it })
        }
    }

    fun selectModel(spec: ModelSpec) {
        if (_state.value.settings.modelId == spec.id) reloadEngine() else updateSettings { it.copy(modelId = spec.id) }
    }

    fun deleteModel(spec: ModelSpec) {
        viewModelScope.launch {
            val active = _state.value.settings.modelId == spec.id
            if (active) {
                engineJob?.join()
                recordJob?.cancelAndJoin()
                closeEngine()
            }
            withContext(Dispatchers.IO) { store.delete(spec) }
            refreshModels()
            if (active) reloadEngine()
        }
    }

    // ---------------------------------------------------------------- 자동 시험

    /**
     * adb로 실행하는 시험. 샘플 음성을 받아쓰기 파이프라인에 넣고 결과를 logcat(tag Verbatim)에 남긴다.
     *
     * `adb shell am start -n dev.verbatim.demo/.MainActivity --es autotest ko-26s`
     *
     * @param gainDb 샘플의 크기를 바꾸는 값(dB)
     * @param noiseDb 더할 백색 잡음의 크기(dBFS). null이면 더하지 않는다.
     * @param stereoDelay null이 아니면 한 채널이 이 샘플 수만큼 늦은 스테레오 입력을 흉내 낸다.
     * @param device 실행 장치. "cpu", 장치 id, 또는 백엔드 종류("vulkan"). null이면 설정을 그대로 쓴다.
     * @param keep true면 화면에 있던 메시지를 지우지 않고 그 뒤에 이어 붙인다. 결과 줄에는 앞선 메시지도 함께 집계된다.
     */
    fun runAutotest(
        sampleKey: String,
        realtime: Boolean,
        gainDb: Float,
        noiseDb: Float?,
        stereoDelay: Int?,
        device: String?,
        keep: Boolean,
        overrides: (Settings) -> Settings,
    ) {
        viewModelScope.launch {
            val sample = Samples.byKey(sampleKey)
            if (sample == null) {
                Log.e(TAG, "AUTOTEST_FAIL unknown sample '$sampleKey' (${Samples.all.joinToString { it.key }})")
                return@launch
            }
            recordJob?.cancelAndJoin()
            backendsJob.join()
            val deviceId = when (device) {
                null -> null
                ComputeDevice.CPU_ID -> ComputeDevice.CPU_ID
                else -> devices.firstOrNull { it.id == device || it.kind == device }?.id
            }
            if (device != null && deviceId == null) {
                Log.e(TAG, "AUTOTEST_FAIL unknown device '$device' (${devices.joinToString { it.id }})")
                return@launch
            }
            updateSettings { overrides(it).copy(device = deviceId ?: it.device) }
            engineJob?.join()
            val ready = _state.value.engine as? EngineUi.Ready
            if (ready == null) {
                Log.e(TAG, "AUTOTEST_FAIL engine not ready: ${_state.value.engine}")
                return@launch
            }
            if (!keep) clear()
            val settings = _state.value.settings
            Log.i(TAG, "AUTOTEST_BEGIN sample=${sample.key} realtime=$realtime model=${ready.spec.title} backend=${ready.backend} " +
                "threads=${ready.threads} language=${settings.language ?: "auto"} clean=${settings.clean} partials=${settings.partials} " +
                "loadMs=${ready.loadMs} gainDb=$gainDb noiseDb=$noiseDb stereoDelay=$stereoDelay autoGain=${settings.autoGain} " +
                "vadThreshold=${settings.vadThreshold} words=${settings.wordTimestamps}")
            val t0 = SystemClock.elapsedRealtime()
            if (!playSample(sample, realtime, gainDb, noiseDb, stereoDelay)) {
                Log.e(TAG, "AUTOTEST_FAIL could not start")
                return@launch
            }
            recordJob?.join()
            _state.first { it.pendingFinals == 0 }
            val s = _state.value
            val rtf = if (s.totalAudioMs > 0) s.totalWallMs.toFloat() / s.totalAudioMs else 0f
            for (seg in s.segments) {
                Log.i(TAG, String.format(Locale.US, "AUTOTEST_SEGMENT #%d %s audio=%.2fs wall=%.2fs rtf=%.2f text=%s",
                    seg.id, seg.state, seg.audioMs / 1000f, seg.wallMs / 1000f, seg.rtf, seg.text))
                if (seg.words.isNotEmpty()) {
                    val words = seg.words.joinToString(" ") {
                        String.format(Locale.US, "%s@%.2f-%.2f", it.text, it.startMs / 1000f, it.endMs / 1000f)
                    }
                    Log.i(TAG, "AUTOTEST_WORDS #${seg.id} n=${seg.words.size} $words")
                }
            }
            val transcript = TranscriptBuilder()
            for (seg in s.segments) if (seg.state == SegmentState.DONE) transcript.appendText(seg.text)
            Log.i(TAG, String.format(Locale.US, "AUTOTEST_RESULT segments=%d audio=%.2fs wall=%.2fs rtf=%.2f elapsed=%.2fs rss=%dMB peakRss=%dMB",
                s.segments.size, s.totalAudioMs / 1000f, s.totalWallMs / 1000f, rtf, (SystemClock.elapsedRealtime() - t0) / 1000f,
                ProcessMemory.rssBytes() shr 20, ProcessMemory.peakRssBytes() shr 20))
            Log.i(TAG, "AUTOTEST_TEXT ${transcript.text().replace("\n", "\\n")}")
        }
    }

    companion object {
        const val TAG = "Verbatim"
        private const val VAD_ASSET = "silero-vad-v6.2-F32.gguf"
        private const val MAX_SEGMENTS = 200
        private const val FREE_SPACE_MARGIN = 64L shl 20

        /** Hugging Face의 표기와 같게 10진 단위로 적는다. */
        fun formatBytes(bytes: Long): String = when {
            bytes >= 1_000_000_000L -> String.format(Locale.US, "%.2f GB", bytes / 1e9)
            else -> String.format(Locale.US, "%.0f MB", bytes / 1e6)
        }
    }
}
