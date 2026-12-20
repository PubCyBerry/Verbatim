package dev.verbatim.demo.ui

import android.app.Application
import android.os.Build
import android.os.PowerManager
import android.os.SystemClock
import android.system.Os
import android.util.Log
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import dev.verbatim.demo.audio.AudioSource
import dev.verbatim.demo.audio.MicSource
import dev.verbatim.demo.audio.WavAssetSource
import dev.verbatim.demo.audio.decodeWav
import dev.verbatim.demo.engine.AsrEngine
import dev.verbatim.demo.engine.AsrResult
import dev.verbatim.demo.engine.Clip
import dev.verbatim.demo.engine.ComputeDevice
import dev.verbatim.demo.engine.ComputeDevices
import dev.verbatim.demo.engine.DeviceCheck
import dev.verbatim.demo.engine.DeviceCheckStore
import dev.verbatim.demo.engine.DiarEngine
import dev.verbatim.demo.engine.NativeGuard
import dev.verbatim.demo.engine.PowerSampler
import dev.verbatim.demo.engine.VadEngine
import dev.verbatim.demo.model.DownloadState
import dev.verbatim.demo.model.ModelCatalog
import dev.verbatim.demo.model.ModelSpec
import dev.verbatim.demo.model.ModelStore
import dev.verbatim.demo.model.NpuSpec
import dev.verbatim.demo.pipeline.AsrOptions
import dev.verbatim.demo.pipeline.AsrWorker
import dev.verbatim.demo.pipeline.AudioFrame
import dev.verbatim.demo.pipeline.DictationOptions
import dev.verbatim.demo.pipeline.DictationSession
import dev.verbatim.demo.pipeline.SpeakerLabeler
import dev.verbatim.demo.pipeline.WordAligner
import dev.verbatim.demo.text.SpeakerRuns
import dev.verbatim.demo.text.TranscriptBuilder
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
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
import java.io.File
import java.util.Locale
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

class MainViewModel(app: Application) : AndroidViewModel(app) {

    /** @param aligner 전사 모델이 단어 타임스탬프를 내지 못할 때 대신 구하는 정렬 모델. 쓰지 않으면 null. */
    private class Engine(val asr: AsrEngine, val vad: VadEngine, val worker: AsrWorker, val aligner: WordAligner?) {
        fun close() {
            worker.close()
            aligner?.close()
            asr.close()
            vad.close()
        }
    }

    private val store = ModelStore(app)
    private val settingsStore = SettingsStore(app)
    private val guard = NativeGuard(app)
    private val checks = DeviceCheckStore(app, app.packageManager.getPackageInfo(app.packageName, 0).longVersionCode.toInt())

    /** GPU나 NPU가 올바른 결과를 내는지 확인할 때 전사하는 음성과 그 내용. */
    private val checkClips: List<Pair<FloatArray, String>> by lazy { DeviceCheck.CLIPS.map { cut(it) to it.reference } }

    /** 성능 측정에서 되풀이해 전사하는 음성. */
    private val benchClips: List<FloatArray> by lazy { BENCH_CLIPS.map(::cut) }

    private fun cut(clip: Clip): FloatArray {
        val audio = decodeWav(getApplication<Application>().assets.open(clip.asset).use { it.readBytes() })
        val perMs = AsrEngine.SAMPLE_RATE / 1000
        return audio.copyOfRange(clip.startMs * perMs, minOf(audio.size, clip.endMs * perMs))
    }

    /** VAD와 구간 분할을 순서대로 처리하는 직렬 dispatcher. */
    private val pipeline = Dispatchers.Default.limitedParallelism(1)

    private val _state = MutableStateFlow(UiState(settings = settingsStore.load(), modelsDir = store.modelsDir.path))
    val state: StateFlow<UiState> = _state.asStateFlow()

    private val _meter = MutableStateFlow(MeterUi())
    /** 입력 크기와 VAD 상태. 오디오 조각마다 바뀌므로 [state]와 따로 둔다. */
    val meter: StateFlow<MeterUi> = _meter.asStateFlow()

    private val segmentIds = AtomicInteger(0)

    /** 모델을 실행할 수 있는 GPU 장치와 NPU. [backendsJob]이 끝난 뒤에 읽는다. */
    @Volatile
    private var devices: List<ComputeDevice> = emptyList()

    @Volatile
    private var engine: Engine? = null

    // 아래 세 개는 main 스레드에서만 접근한다.
    private var engineJob: Job? = null
    private var recordJob: Job? = null

    /**
     * 화자 구분 모델. 전사 모델을 바꿔도 화자 번호가 이어지도록 [engine]과 따로 열고 닫는다.
     * 전사 스레드가 읽는다.
     */
    @Volatile
    private var labeler: SpeakerLabeler? = null
    private var labelerJob: Job? = null
    private val transfers = HashMap<String, Job>()

    /** 연산 백엔드 등록. 다른 네이티브 호출보다 먼저 끝나야 하므로 엔진을 열기 전에 기다린다. */
    private val backendsJob: Job = viewModelScope.launch(Dispatchers.IO) { initBackends() }

    init {
        refreshModels()
        reloadEngine()
        syncLabeler()
    }

    // ---------------------------------------------------------------- 연산 장치

    private fun initBackends() {
        // OpenCL 백엔드는 컴파일한 kernel을 이 폴더에 두고 다음 실행에서 다시 쓴다.
        val kernelCache = File(getApplication<Application>().cacheDir, "opencl-kernels").apply { mkdirs() }
        runCatching { Os.setenv("GGML_OPENCL_KERNEL_CACHE_DIR", kernelCache.path, true) }

        // 지난 실행이 GPU나 NPU의 드라이버 코드 안에서 끝났다면 같은 일을 되풀이하지 않는다.
        val unfinished = guard.takeUnfinished()
        if (unfinished != null) Log.w(TAG, "previous run ended during native phase $unfinished")
        when (unfinished?.phase) {
            null -> Unit
            NativeGuard.PROBE -> {
                val blocked = guard.blockNext().joinToString(", ") { ComputeDevice.backendLabel(it) }
                showMessage("GPU 장치를 확인하던 중 앱이 종료되어 $blocked 백엔드를 끕니다")
            }
            NativeGuard.PROBE_NPU -> {
                guard.blockNpu()
                showMessage("NPU를 확인하던 중 앱이 종료되어 NPU를 끕니다")
            }
            else -> {
                if (unfinished.modelId != null && unfinished.deviceId != null) {
                    checks.putFailure(unfinished.modelId, unfinished.deviceId, "실행 중 앱이 종료됨")
                }
                useCpu()
                val label = if (unfinished.deviceId?.startsWith(ComputeDevice.NPU) == true) "NPU" else "GPU"
                showMessage("${label}로 실행하던 중 앱이 종료되어 실행 장치를 CPU로 되돌렸습니다")
            }
        }
        val blocked = guard.blockedBackends
        val gpus = runCatching {
            if (blocked.containsAll(NativeGuard.GPU_BACKENDS)) {
                ComputeDevices.init(blocked)
            } else {
                guard.enter(NativeGuard.PROBE)
                try {
                    ComputeDevices.init(blocked)
                } finally {
                    guard.exit()
                }
            }
        }.onFailure { Log.e(TAG, "backend init failed", it) }.getOrDefault(emptyList())
        val found = gpus + listOfNotNull(if (ComputeDevice.NPU in blocked) null else probeNpu())
        for (device in found) Log.i(TAG, "compute device: ${device.id} (${device.description}), ${device.memoryBytes shr 20} MB")
        devices = found
        _state.update { it.copy(devices = found, blockedBackends = blocked) }
    }

    /** NPU를 쓸 수 있는 기기면 그 장치를 돌려준다. QNN 라이브러리가 없는 ABI이거나 Snapdragon이 아니면 null. */
    private fun probeNpu(): ComputeDevice? {
        guard.enter(NativeGuard.PROBE_NPU)
        return try {
            ComputeDevices.probeNpu(getApplication<Application>().applicationInfo.nativeLibraryDir)
        } catch (e: IllegalStateException) {
            Log.i(TAG, "no NPU: ${e.message}")
            null
        } finally {
            guard.exit()
        }
    }

    /** 실행 장치 설정을 CPU로 바꿔 저장한다. 엔진은 다시 열지 않는다. */
    private fun useCpu() {
        val reverted = _state.updateAndGet { it.copy(settings = it.settings.copy(device = ComputeDevice.CPU_ID)) }.settings
        settingsStore.save(reverted)
    }

    /** 장치 확인을 막아 둔 상태를 푼다. 백엔드는 프로세스에서 한 번만 등록되므로 앱을 다시 시작해야 적용된다. */
    fun retryDeviceProbe() {
        guard.blockedBackends = emptySet()
        _state.update { it.copy(blockedBackends = emptySet()) }
        showMessage("앱을 다시 시작하면 실행 장치를 다시 확인합니다")
    }

    /** 저장해 둔 확인 결과를 지운다. 그 장치를 쓰도록 설정돼 있으면 모델을 다시 열면서 다시 확인한다. */
    fun recheckDevice(device: ComputeDevice) {
        val settings = _state.value.settings
        checks.remove(settings.modelId, device)
        _state.update { it.copy(deviceChecks = it.deviceChecks - device.id) }
        if (settings.device == device.id) reloadEngine()
    }

    private fun deviceChecks(spec: ModelSpec): Map<String, DeviceCheck> =
        devices.mapNotNull { device -> checks.get(spec.id, device)?.let { device.id to it } }.toMap()

    /** GPU나 NPU로 연 모델로 내용을 아는 음성을 전사해 보고 결과를 저장한다. */
    private fun checkDevice(asr: AsrEngine, spec: ModelSpec, device: ComputeDevice): DeviceCheck {
        val check = runCatching { DeviceCheck.run(asr, checkClips) }
            .getOrElse { DeviceCheck(passed = false, reason = "실행 오류 (${it.message})", audioMs = 0, wallMs = 0) }
        checks.put(spec.id, device, check)
        Log.i(TAG, String.format(Locale.US, "device check: model=%s device=%s passed=%b audio=%.2fs wall=%.2fs %s",
            spec.id, device.id, check.passed, check.audioMs / 1000f, check.wallMs / 1000f, check.reason))
        return check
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
            val loadedSpec = spec
            _state.update { it.copy(engine = EngineUi.Loading(loadedSpec.title), deviceChecks = deviceChecks(loadedSpec)) }

            // 목록에 없는 장치(GPU를 꺼 둔 상태 등)가 설정에 남아 있으면 CPU로 연다.
            val device = devices.firstOrNull { it.id == settings.device }
            if (device == null && settings.device != ComputeDevice.CPU_ID) useCpu()
            // 이 모델을 올바르게 실행하지 못한 것으로 확인된 장치에는 올리지 않는다.
            val knownBad = device != null && checks.get(spec.id, device)?.passed == false
            // NPU는 모델마다 encoder를 변환한 파일이 있어야 쓴다. 장치 설정은 그대로 두고 이 모델만 CPU로 연다.
            val npuDir = spec.npu?.takeIf { device?.isNpu == true && store.isNpuInstalled(it) }?.let { store.npuDir(it).path }
            val npuMissing = device?.isNpu == true && npuDir == null
            var notice: String? = when {
                device == null -> null
                knownBad -> "${device.backendLabel} 검증에 실패한 모델이라 CPU로 열었습니다"
                npuMissing && spec.npu == null -> "NPU 실행을 지원하지 않는 모델이라 CPU로 열었습니다"
                npuMissing -> "NPU용 encoder 파일이 없어 CPU로 열었습니다"
                else -> null
            }
            var gpuFailure = false
            var loadMs = 0L
            // 네이티브 로드는 중간에 멈출 수 없으므로 끝까지 실행한 뒤 취소 여부를 확인한다.
            val loaded = withContext(Dispatchers.IO + NonCancellable) {
                runCatching {
                    val vadFile = store.installAsset(VAD_ASSET)
                    val modelFile = store.fileFor(spec)
                    var t0 = SystemClock.elapsedRealtime()
                    // 가중치는 mmap으로 열려서 처음 쓰이는 순간에 저장소에서 읽힌다. 첫 발화가 느려지지 않도록
                    // 파일을 한 번 끝까지 읽어 page cache에 올려 둔다.
                    store.preload(modelFile)
                    var asr = if (device == null || knownBad || npuMissing) {
                        AsrEngine.open(modelFile.path, settings.threads)
                    } else {
                        openOnDevice(spec, modelFile.path, settings.threads, device, npuDir) { gpuFailure = true }
                    }
                    loadMs = SystemClock.elapsedRealtime() - t0
                    try {
                        if (device != null && asr.accelerated && checks.get(spec.id, device) == null) {
                            _state.update { it.copy(engine = EngineUi.Loading(loadedSpec.title, checking = true)) }
                            if (!checkDevice(asr, spec, device).passed) {
                                asr.close()
                                t0 = SystemClock.elapsedRealtime()
                                asr = AsrEngine.open(modelFile.path, settings.threads)
                                loadMs = SystemClock.elapsedRealtime() - t0
                                notice = "${device.backendLabel}가 올바른 결과를 내지 못해 CPU로 열었습니다"
                            }
                        }
                        val vad = VadEngine.open(vadFile.path)
                        val worker = AsrWorker(asr, workerListener, spec.fixedCost)
                        // 걸리는 시간이 고정된 모델은 GPU 결과 검증에서 잰 시간으로 첫 구간의 중간 결과 여부를 정한다.
                        if (spec.fixedCost && device != null && asr.accelerated) {
                            checks.get(spec.id, device)?.takeIf { it.passed }?.let { worker.seed(it.audioMs, it.wallMs) }
                        }
                        Engine(asr, vad, worker, openAligner(asr, settings))
                    } catch (t: Throwable) {
                        asr.close()
                        throw t
                    }
                }
            }
            if (!isActive) {
                loaded.getOrNull()?.close()
                return@launch
            }
            if (gpuFailure && device != null) {
                useCpu()
                showMessage("${device.backendLabel}로 모델을 열지 못해 CPU로 열었습니다")
            } else {
                notice?.let(::showMessage)
            }
            loaded.onSuccess { e ->
                engine = e
                Log.i(TAG, "engine ready: ${e.asr.description}, threads=${settings.threads}, load=${loadMs}ms, rss=${ProcessMemory.rssBytes() shr 20}MB")
                // 런타임은 백엔드를 장치 이름("CPU", "Vulkan0")으로 알려 준다.
                val backend = when {
                    e.asr.onNpu -> ComputeDevice.backendLabel(ComputeDevice.NPU)
                    !e.asr.onGpu -> ComputeDevice.backendLabel(ComputeDevice.CPU_ID)
                    else -> devices.firstOrNull { it.name == e.asr.backend }?.backendLabel ?: e.asr.backend
                }
                _state.update {
                    it.copy(
                        engine = EngineUi.Ready(
                            spec, e.asr.description, backend, e.asr.accelerated, loadMs, settings.threads, e.asr.supportsStyle,
                            wordSource(settings, e),
                        ),
                        deviceChecks = deviceChecks(loadedSpec),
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
     * 모델을 GPU에 올리거나, [npuDir]을 주면 encoder를 NPU에서 실행하도록 연다.
     * 장치가 초기화되지 않으면 [onFailure]를 부르고 CPU로 연다.
     * 드라이버 안에서 앱이 죽는 경우는 [NativeGuard]가 다음 실행에서 처리한다.
     */
    private fun openOnDevice(
        spec: ModelSpec,
        path: String,
        threads: Int,
        device: ComputeDevice,
        npuDir: String?,
        onFailure: () -> Unit,
    ): AsrEngine {
        guard.enter(NativeGuard.LOAD, spec.id, device.id)
        try {
            val asr = AsrEngine.open(path, threads, device, npuDir)
            asr.firstRunGuard = object : AsrEngine.RunGuard {
                override fun enter() = guard.enter(NativeGuard.RUN, spec.id, device.id)
                override fun exit() = guard.exit()
            }
            return asr
        } catch (e: IllegalStateException) {
            Log.w(TAG, "could not load on ${device.id}, falling back to CPU", e)
            onFailure()
        } finally {
            guard.exit()
        }
        return AsrEngine.open(path, threads)
    }

    /**
     * 전사 모델이 단어 타임스탬프를 내지 못하면 정렬 모델을 연다. 정렬은 전사 뒤에 따로 실행하므로 CPU에 올린다.
     * 필요하지 않거나 정렬 모델 파일이 기기에 없으면 null.
     */
    private fun openAligner(asr: AsrEngine, settings: Settings): WordAligner? {
        if (!settings.wordTimestamps || asr.supportsWords || !store.isInstalled(ModelCatalog.ALIGNER)) return null
        // 정렬은 다음 구간의 전사와 겹쳐 실행될 수 있으므로 스레드를 절반만 쓴다.
        val threads = (settings.threads / 2).coerceAtLeast(1)
        return runCatching {
            WordAligner(AsrEngine.open(store.fileFor(ModelCatalog.ALIGNER).path, threads), alignListener)
        }.onFailure { Log.e(TAG, "could not open the aligner", it) }.getOrNull()
    }

    private fun wordSource(settings: Settings, e: Engine): WordSource = when {
        !settings.wordTimestamps -> WordSource.OFF
        e.asr.supportsWords -> WordSource.MODEL
        e.aligner != null -> WordSource.ALIGNER
        else -> WordSource.ALIGNER_MISSING
    }

    private suspend fun closeEngine() {
        val e = engine ?: return
        engine = null
        withContext(Dispatchers.IO + NonCancellable) { e.close() }
        // 닫힌 정렬 모델은 기다리던 결과를 전달하지 않는다.
        _state.update { s ->
            if (s.segments.none { it.aligning }) s else s.copy(segments = s.segments.map { it.copy(aligning = false) })
        }
    }

    override fun onCleared() {
        val e = engine
        val l = labeler
        engine = null
        labeler = null
        if (e == null && l == null) return
        val recording = recordJob
        // viewModelScope는 이미 취소됐으므로 별도 스레드에서 닫는다. VAD를 쓰는 녹음 코루틴이 끝난 뒤에 닫아야 한다.
        thread(name = "verbatim-close") {
            runBlocking { recording?.join() }
            e?.close()
            l?.close()
        }
    }

    // ---------------------------------------------------------------- 화자 구분

    /**
     * 설정과 모델 파일에 맞춰 화자 구분 모델을 열거나 닫는다.
     *
     * @param reopen true면 열려 있어도 닫았다가 다시 연다. 이때 화자 번호는 처음부터 다시 매겨진다.
     */
    private fun syncLabeler(reopen: Boolean = false) {
        val previous = labelerJob
        labelerJob = viewModelScope.launch {
            previous?.join()
            backendsJob.join()
            val settings = _state.value.settings
            val wanted = settings.diarize && store.isInstalled(ModelCatalog.DIARIZER)
            if (!wanted || reopen) closeLabeler()
            if (!wanted || labeler != null) return@launch
            // 화자 구분은 다음 구간의 전사와 겹쳐 실행될 수 있으므로 스레드를 절반만 쓴다.
            val threads = (settings.threads / 2).coerceAtLeast(1)
            val t0 = SystemClock.elapsedRealtime()
            withContext(Dispatchers.IO) {
                runCatching { SpeakerLabeler(DiarEngine.open(store.fileFor(ModelCatalog.DIARIZER).path, threads), speakerListener) }
            }.onSuccess {
                labeler = it
                Log.i(TAG, "diarizer ready: threads=$threads maxSpeakers=${it.maxSpeakers} loadMs=${SystemClock.elapsedRealtime() - t0}")
            }.onFailure {
                Log.e(TAG, "could not open the diarizer", it)
                showMessage("화자 구분 모델을 열지 못했습니다")
            }
        }
    }

    private suspend fun closeLabeler() {
        val l = labeler ?: return
        labeler = null
        withContext(Dispatchers.IO + NonCancellable) { l.close() }
        // 닫힌 화자 구분 모델은 기다리던 결과를 전달하지 않는다.
        _state.update { s ->
            if (s.segments.none { it.labeling }) s else s.copy(segments = s.segments.map { it.copy(labeling = false) })
        }
    }

    private val speakerListener = SpeakerLabeler.Listener { segmentId, turns, wallMs ->
        Log.i(
            TAG,
            "speakers #$segmentId wall=${wallMs}ms " +
                turns.joinToString(" ") { String.format(Locale.US, "S%d@%.2f-%.2f", it.speaker, it.startMs / 1000f, it.endMs / 1000f) },
        )
        _state.update { s ->
            s.copy(
                segments = s.segments.map {
                    if (it.id == segmentId) it.copy(turns = turns, labeling = false, speakerUnknown = turns.isEmpty()) else it
                },
            )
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
        WavAssetSource(getApplication(), sample.asset, realtime, sample.file, gainDb, noiseDb, stereoDelay),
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

        override fun onFinal(segmentId: Int, result: AsrResult, pcm: FloatArray) {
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
            // 모델이 단어 타임스탬프를 내지 않았으면 정렬 모델에 맡긴다. 글은 지금 보여 주고 단어 시각은 나중에 채운다.
            val settings = _state.value.settings
            val aligner = engine?.aligner?.takeIf { state == SegmentState.DONE && settings.wordTimestamps && words.isEmpty() }
            // 글이 나온 구간만 화자 구분 모델에 넣는다. 전사는 구간 순서대로 끝나므로 넣는 순서도 말한 순서와 같다.
            val labeler = labeler?.takeIf { state == SegmentState.DONE && settings.diarize }
            val memory = ProcessMemory.rssBytes()
            _state.update { s ->
                s.copy(
                    segments = s.segments.upsert(segmentId) {
                        it.copy(
                            state = state, text = result.text, audioMs = result.audioMs, wallMs = result.wallMs,
                            note = note, words = words, aligning = aligner != null, labeling = labeler != null,
                        )
                    },
                    totalAudioMs = s.totalAudioMs + result.audioMs,
                    totalWallMs = s.totalWallMs + result.wallMs,
                    memoryBytes = memory,
                )
            }
            aligner?.submit(segmentId, pcm, settings.language, result.text)
            labeler?.submit(segmentId, pcm)
        }

        override fun onQueueChanged() {
            // 두 스레드가 동시에 갱신해도 마지막 값이 맞도록 update 블록 안에서 개수를 읽는다.
            _state.update { it.copy(pendingFinals = engine?.worker?.pendingFinals ?: 0) }
        }
    }

    private val alignListener = WordAligner.Listener { segmentId, words ->
        Log.i(TAG, "aligned #$segmentId words=${words.size}")
        val aligned = words.map { WordUi(it.text, it.startMs, it.endMs) }
        _state.update { s ->
            s.copy(segments = s.segments.map { if (it.id == segmentId) it.copy(words = aligned, aligning = false) else it })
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

    /** 메시지를 모두 지운다. 전사를 기다리던 구간도 버리고 화자 번호도 처음부터 다시 매긴다. */
    fun clear() {
        engine?.worker?.cancelAll()
        engine?.aligner?.cancelAll()
        labeler?.reset()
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
        if (after.diarize != before.diarize || after.threads != before.threads) syncLabeler(reopen = after.threads != before.threads)
        val e = engine
        when {
            after.modelId != before.modelId || after.threads != before.threads || after.device != before.device -> reloadEngine()
            after.wordTimestamps == before.wordTimestamps || e == null -> Unit
            // 정렬 모델을 열거나 닫아야 한다.
            !e.asr.supportsWords -> reloadEngine()
            else -> _state.update { s ->
                val ready = s.engine as? EngineUi.Ready ?: return@update s
                s.copy(engine = ready.copy(words = wordSource(after, e)))
            }
        }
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
                    val previous = s.models.firstOrNull { it.spec.id == spec.id }
                    ModelUi(
                        spec = spec,
                        installed = store.isInstalled(spec),
                        partialBytes = store.partialBytes(spec),
                        transfer = previous?.transfer,
                        npu = spec.npu?.let { NpuUi(store.isNpuInstalled(it), store.npuPartialBytes(it), previous?.npu?.transfer) },
                    )
                },
                diarizer = s.diarizer.copy(
                    installed = store.isInstalled(ModelCatalog.DIARIZER),
                    partialBytes = store.partialBytes(ModelCatalog.DIARIZER),
                ),
            )
        }
    }

    fun download(spec: ModelSpec) {
        val partial = store.partialBytes(spec)
        if (!hasSpace(spec.sizeBytes - partial)) return
        transfer(spec.id, spec.sizeBytes, partial, store.download(spec), { setTransfer(spec, it) }) {
            val current = _state.value.engine
            when {
                spec.id == ModelCatalog.DIARIZER.id -> syncLabeler()
                // 정렬 모델을 기다리던 상태였다면 모델을 다시 열면서 정렬 모델도 연다.
                spec.id == ModelCatalog.ALIGNER.id && (current as? EngineUi.Ready)?.words == WordSource.ALIGNER_MISSING -> reloadEngine()
                // 쓸 수 있는 모델이 없던 상태였다면 방금 받은 모델을 바로 연다.
                current !is EngineUi.Ready && current !is EngineUi.Loading -> selectModel(spec)
            }
        }
    }

    fun cancelTransfer(spec: ModelSpec) {
        transfers[spec.id]?.cancel()
    }

    /** [spec]의 encoder를 NPU에서 실행하는 파일을 받는다. */
    fun downloadNpu(spec: ModelSpec) {
        val npu = spec.npu ?: return
        val source = npu.download ?: return
        val partial = store.npuPartialBytes(npu)
        // 압축된 파일을 다 받은 뒤에 풀기 때문에 두 파일이 함께 있는 동안의 공간이 필요하다.
        if (!hasSpace(source.compressedBytes - partial + source.sizeBytes)) return
        transfer(npuKey(npu), source.compressedBytes, partial, store.downloadNpu(npu), { setNpuTransfer(npu, it) }) {
            if (usesNpu(npu)) reloadEngine()
        }
    }

    fun cancelNpuTransfer(spec: ModelSpec) {
        spec.npu?.let { transfers[npuKey(it)]?.cancel() }
    }

    fun deleteNpu(spec: ModelSpec) {
        val npu = spec.npu ?: return
        viewModelScope.launch {
            val active = engine?.asr?.onNpu == true && usesNpu(npu)
            if (active) {
                engineJob?.join()
                recordJob?.cancelAndJoin()
                closeEngine()
            }
            withContext(Dispatchers.IO) { store.deleteNpu(npu) }
            refreshModels()
            if (active) reloadEngine()
        }
    }

    /** 지금 설정이 [npu]의 파일로 NPU를 쓰는 구성인지 여부. */
    private fun usesNpu(npu: NpuSpec): Boolean {
        val settings = _state.value.settings
        return ModelCatalog.byId(settings.modelId)?.npu == npu && devices.any { it.isNpu && it.id == settings.device }
    }

    private fun npuKey(npu: NpuSpec) = "npu:${npu.dirName}"

    private fun hasSpace(bytes: Long): Boolean {
        if (store.modelsDir.usableSpace >= bytes + FREE_SPACE_MARGIN) return true
        showMessage("저장 공간이 부족합니다. ${formatBytes(bytes)}가 더 필요합니다")
        return false
    }

    /**
     * [flow]로 파일을 받으면서 진행 상황을 [show]로 화면에 알린다. 다 받으면 [onInstalled]를 부른다.
     *
     * @param key 같은 파일을 두 번 받지 않도록 구분하는 이름
     */
    private fun transfer(
        key: String,
        totalBytes: Long,
        partialBytes: Long,
        flow: Flow<DownloadState>,
        show: (TransferUi?) -> Unit,
        onInstalled: () -> Unit,
    ) {
        if (transfers[key]?.isActive == true) return
        show(TransferUi(partialBytes, totalBytes, 0, verifying = false))
        transfers[key] = viewModelScope.launch {
            var installed = false
            try {
                flow.collect { st ->
                    when (st) {
                        is DownloadState.Progress -> show(TransferUi(st.doneBytes, st.totalBytes, st.bytesPerSec, verifying = false))
                        DownloadState.Verifying -> show(TransferUi(totalBytes, totalBytes, 0, verifying = true))
                        DownloadState.Done -> installed = true
                    }
                }
            } catch (c: CancellationException) {
                throw c
            } catch (t: Throwable) {
                Log.e(TAG, "model transfer failed", t)
                showMessage(t.message ?: "모델을 받지 못했습니다")
            } finally {
                show(null)
                refreshModels()
            }
            if (installed) onInstalled()
        }
    }

    private fun setTransfer(spec: ModelSpec, transfer: TransferUi?) {
        _state.update { s ->
            if (spec.id == s.diarizer.spec.id) {
                s.copy(diarizer = s.diarizer.copy(transfer = transfer))
            } else {
                s.copy(models = s.models.map { if (it.spec.id == spec.id) it.copy(transfer = transfer) else it })
            }
        }
    }

    /** 같은 NPU 파일을 쓰는 모델에 모두 표시한다. */
    private fun setNpuTransfer(npu: NpuSpec, transfer: TransferUi?) {
        _state.update { s ->
            s.copy(models = s.models.map { if (it.spec.npu == npu) it.copy(npu = it.npu?.copy(transfer = transfer)) else it })
        }
    }

    fun selectModel(spec: ModelSpec) {
        if (_state.value.settings.modelId == spec.id) reloadEngine() else updateSettings { it.copy(modelId = spec.id) }
    }

    fun deleteModel(spec: ModelSpec) {
        viewModelScope.launch {
            if (spec.id == ModelCatalog.DIARIZER.id) {
                // 열려 있는 파일을 닫은 뒤에 지운다.
                labelerJob?.join()
                closeLabeler()
                withContext(Dispatchers.IO) { store.delete(spec) }
                refreshModels()
                return@launch
            }
            // 정렬 모델로 열려 있는 파일도 닫은 뒤에 지운다.
            val active = _state.value.settings.modelId == spec.id || (spec.id == ModelCatalog.ALIGNER.id && engine?.aligner != null)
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
     * @param sampleKey [Samples]의 key. `file:<이름>`이면 앱 전용 외부 저장소의 `autotest` 폴더에 넣어 둔 WAV 파일을 읽는다.
     * @param gainDb 샘플의 크기를 바꾸는 값(dB)
     * @param noiseDb 더할 백색 잡음의 크기(dBFS). null이면 더하지 않는다.
     * @param stereoDelay null이 아니면 한 채널이 이 샘플 수만큼 늦은 스테레오 입력을 흉내 낸다.
     * @param device 실행 장치. "cpu", 장치 id, 또는 백엔드 종류("vulkan", "opencl", "npu"). null이면 설정을 그대로 쓴다.
     * @param keep true면 화면에 있던 메시지를 지우지 않고 그 뒤에 이어 붙인다. 결과 줄에는 앞선 메시지도 함께 집계된다.
     * @param partialBudget false면 느린 중간 결과를 건너뛰는 규칙([AsrWorker.partialFits])을 끈다.
     * @param recheck true면 이 모델과 실행 장치에 저장해 둔 확인 결과를 지우고 다시 확인한다.
     */
    fun runAutotest(
        sampleKey: String,
        realtime: Boolean,
        gainDb: Float,
        noiseDb: Float?,
        stereoDelay: Int?,
        device: String?,
        keep: Boolean,
        partialBudget: Boolean,
        recheck: Boolean,
        overrides: (Settings) -> Settings,
    ) {
        viewModelScope.launch {
            val sample = Samples.byKey(sampleKey) ?: autotestFile(sampleKey)
            if (sample == null) {
                Log.e(TAG, "AUTOTEST_FAIL unknown sample '$sampleKey' (${Samples.all.joinToString { it.key }})")
                return@launch
            }
            val ready = autotestEngine(device, recheck, overrides) ?: return@launch
            if (!keep) clear()
            val worker = engine?.worker
            worker?.skipSlowPartials = partialBudget
            val settings = _state.value.settings
            _state.value.deviceChecks[settings.device]?.let { check ->
                Log.i(TAG, String.format(Locale.US, "AUTOTEST_DEVICE_CHECK device=%s passed=%b rtf=%.2f %s",
                    settings.device, check.passed, check.rtf, check.reason))
            }
            Log.i(TAG, "AUTOTEST_BEGIN sample=${sample.key} realtime=$realtime model=${ready.spec.title} backend=${ready.backend} " +
                "threads=${ready.threads} language=${settings.language ?: "auto"} clean=${settings.clean} partials=${settings.partials} " +
                "loadMs=${ready.loadMs} gainDb=$gainDb noiseDb=$noiseDb stereoDelay=$stereoDelay autoGain=${settings.autoGain} " +
                "vadThreshold=${settings.vadThreshold} words=${ready.words} partialBudget=$partialBudget " +
                "diarize=${labeler != null}")
            val t0 = SystemClock.elapsedRealtime()
            if (!playSample(sample, realtime, gainDb, noiseDb, stereoDelay)) {
                Log.e(TAG, "AUTOTEST_FAIL could not start")
                return@launch
            }
            recordJob?.join()
            _state.first { it.pendingFinals == 0 && it.segments.none { seg -> seg.aligning || seg.labeling } }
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
                if (seg.turns.isNotEmpty()) {
                    val runs = SpeakerRuns.split(seg.text, seg.words.map { SpeakerRuns.Word(it.text, it.startMs, it.endMs) }, seg.turns)
                    Log.i(TAG, "AUTOTEST_SPEAKERS #${seg.id} " + runs.joinToString(" | ") { "[화자 ${it.speaker}] ${it.text}" })
                }
            }
            val transcript = TranscriptBuilder()
            for (seg in s.segments) if (seg.state == SegmentState.DONE) transcript.appendText(seg.text)
            Log.i(TAG, String.format(Locale.US, "AUTOTEST_RESULT segments=%d audio=%.2fs wall=%.2fs rtf=%.2f elapsed=%.2fs rss=%dMB peakRss=%dMB " +
                "partialRuns=%d maxFinalLatency=%.2fs",
                s.segments.size, s.totalAudioMs / 1000f, s.totalWallMs / 1000f, rtf, (SystemClock.elapsedRealtime() - t0) / 1000f,
                ProcessMemory.rssBytes() shr 20, ProcessMemory.peakRssBytes() shr 20,
                worker?.partialRuns ?: 0, (worker?.maxFinalLatencyMs ?: 0) / 1000f))
            Log.i(TAG, "AUTOTEST_TEXT ${transcript.text().replace("\n", "\\n")}")
        }
    }

    /** 자동 시험에 쓸 모델을 [device]에 연다. 열지 못하면 이유를 logcat에 남기고 null을 돌려준다. */
    private suspend fun autotestEngine(device: String?, recheck: Boolean, overrides: (Settings) -> Settings): EngineUi.Ready? {
        recordJob?.cancelAndJoin()
        backendsJob.join()
        val deviceId = when (device) {
            null -> null
            ComputeDevice.CPU_ID -> ComputeDevice.CPU_ID
            else -> devices.firstOrNull { it.id == device || it.backend == device }?.id
        }
        if (device != null && deviceId == null) {
            Log.e(TAG, "AUTOTEST_FAIL unknown device '$device' (${devices.joinToString { it.id }})")
            return null
        }
        if (recheck) {
            devices.firstOrNull { it.id == deviceId }?.let { checks.remove(overrides(_state.value.settings).modelId, it) }
        }
        updateSettings { overrides(it).copy(device = deviceId ?: it.device) }
        engineJob?.join()
        labelerJob?.join()
        val ready = _state.value.engine as? EngineUi.Ready
        if (ready == null) Log.e(TAG, "AUTOTEST_FAIL engine not ready: ${_state.value.engine}")
        return ready
    }

    /**
     * adb로 실행하는 성능 측정. 내장 샘플에서 잘라 낸 짧은 음성과 긴 음성을 쉬지 않고 번갈아 전사하면서
     * 걸린 시간과 배터리 전력을 잰다. VAD와 화면 갱신은 거치지 않는다. 결과는 logcat(tag Verbatim)과
     * 앱 전용 외부 저장소의 `bench/last.txt`에 남긴다.
     *
     * `adb shell am start -n dev.verbatim.demo/.MainActivity --ei bench 60 --es model nano-q8_0 --es device npu`
     *
     * @param minSec 전사를 되풀이하는 최소 시간(초). 이 시간이 지난 뒤 음성 묶음을 끝까지 전사하면 멈춘다.
     * @param idleSec 전사를 시작하기 전에 아무것도 하지 않으면서 전력을 재는 시간(초)
     * @param device [runAutotest]와 같다. 모델이 그 장치에 올라가지 않으면 측정하지 않는다.
     */
    fun runBench(minSec: Int, idleSec: Int, device: String?, recheck: Boolean, overrides: (Settings) -> Settings) {
        viewModelScope.launch {
            // 모델을 여는 동안 화면이 꺼지면 화면이 꺼진 채로 전력을 재게 되므로 처음부터 화면을 켜 둔다.
            _state.update { it.copy(benchmarking = true) }
            try {
                bench(minSec, idleSec, device, recheck, overrides)
            } finally {
                _state.update { it.copy(benchmarking = false) }
            }
        }
    }

    private suspend fun bench(minSec: Int, idleSec: Int, device: String?, recheck: Boolean, overrides: (Settings) -> Settings) {
        val ready = autotestEngine(device, recheck, overrides) ?: return
        val asr = engine?.asr ?: return
        val settings = _state.value.settings
        if (device != null && device != ComputeDevice.CPU_ID && !asr.accelerated) {
            Log.e(TAG, "AUTOTEST_FAIL model=${ready.spec.id} opened on CPU instead of $device " +
                _state.value.deviceChecks.values.firstOrNull { !it.passed }?.reason.orEmpty())
            return
        }
        val app = getApplication<Application>()
        val power = app.getSystemService(PowerManager::class.java)
        // 기기가 발열 때문에 성능을 낮춘 정도. 0이면 낮추지 않은 상태다.
        fun thermal(): Int = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) power.currentThermalStatus else -1
        val report = StringBuilder()
        fun out(line: String) {
            Log.i(TAG, line)
            report.appendLine(line)
        }
        val clips = benchClips
        val sampler = PowerSampler(app)
        out("BENCH_BEGIN model=${ready.spec.id} backend=${ready.backend} threads=${ready.threads} loadMs=${ready.loadMs} " +
            "language=${settings.language ?: "auto"} clean=${settings.clean} minSec=$minSec idleSec=$idleSec " +
            "plugged=${sampler.plugged} thermal=${thermal()} " +
            "clips=" + clips.joinToString(",") { String.format(Locale.US, "%.2f", it.size.toFloat() / AsrEngine.SAMPLE_RATE) })
        try {
            sampler.start()
            val idleStart = SystemClock.elapsedRealtime()
            delay(idleSec * 1000L)
            val workStart = SystemClock.elapsedRealtime()
            var rounds = 0
            var audioMs = 0L
            var wallMs = 0L
            val completed = withContext(Dispatchers.Default) {
                while (true) {
                    for ((index, pcm) in clips.withIndex()) {
                        val r = asr.transcribe(pcm, pcm.size, settings.language, settings.clean)
                        out(String.format(Locale.US, "BENCH_RUN round=%d clip=%d status=%d audio=%.2fs wall=%.3fs mel=%.0f enc=%.0f dec=%.0f text=%s",
                            rounds, index, r.status, r.audioMs / 1000f, r.wallMs / 1000f, r.melMs, r.encodeMs, r.decodeMs, r.text))
                        if (!r.usable) return@withContext false
                        audioMs += r.audioMs
                        wallMs += r.wallMs
                    }
                    rounds++
                    if (SystemClock.elapsedRealtime() - workStart >= minSec * 1000L || rounds >= BENCH_MAX_ROUNDS) break
                }
                true
            }
            val workEnd = SystemClock.elapsedRealtime()
            val samples = sampler.stop()
            if (!completed) {
                Log.e(TAG, "AUTOTEST_FAIL transcription failed")
                return
            }
            // 시각은 측정을 시작한 때부터 센 ms로 적는다.
            PowerSampler.changes(samples).chunked(80).forEach { chunk ->
                out("BENCH_SAMPLES " + chunk.joinToString(";") { "${it.timeMs - idleStart},${it.microAmps},${it.milliVolts},${it.microAmpHours}" })
            }
            out(String.format(Locale.US, "BENCH_END rounds=%d audio=%.2fs wall=%.2fs rtf=%.3f idleMs=%d workMs=%d bootMs=%d " +
                "samples=%d idleMw=%.0f workMw=%.0f plugged=%b thermal=%d peakRss=%dMB",
                rounds, audioMs / 1000f, wallMs / 1000f, if (audioMs > 0) wallMs.toFloat() / audioMs else 0f,
                workStart - idleStart, workEnd - workStart, idleStart, samples.size,
                PowerSampler.meanMilliWatts(samples, idleStart, workStart), PowerSampler.meanMilliWatts(samples, workStart, workEnd),
                sampler.plugged, thermal(), ProcessMemory.peakRssBytes() shr 20))
            withContext(Dispatchers.IO) {
                runCatching {
                    File(app.getExternalFilesDir(null), "bench").apply { mkdirs() }.resolve("last.txt").writeText(report.toString())
                }.onFailure { Log.w(TAG, "could not write the bench report", it) }
            }
        } finally {
            sampler.stop()
        }
    }

    /** `file:<이름>` 형식의 key가 가리키는 WAV 파일. 형식이 다르거나 파일이 없으면 null. */
    private fun autotestFile(key: String): Sample? {
        val name = key.removePrefix(AUTOTEST_FILE_PREFIX)
        if (name == key || name.isEmpty() || name.any { it == '/' || it == '\\' }) return null
        val file = File(getApplication<Application>().getExternalFilesDir(null), "autotest/$name")
        return if (file.isFile) Sample(key, name, asset = "", language = "", file = file) else null
    }

    companion object {
        const val TAG = "Verbatim"
        private const val AUTOTEST_FILE_PREFIX = "file:"
        private const val BENCH_MAX_ROUNDS = 500

        /** 성능 측정에 쓰는 음성. 한국어 10초 샘플과 26초 샘플에서 말소리가 있는 부분이다. */
        private val BENCH_CLIPS = listOf(
            DeviceCheck.CLIPS[0],
            Clip(
                "samples/ko_26s.wav", startMs = 1800, endMs = 23300,
                reference = "미국 지질조사국 천문지질학팀 및 아리조나주 플래그스태프의 노던 아리조나 대학 소속인 글렌 쿠싱은 " +
                    "이러한 열적 거동은 일정한 온도를 유지하는 지구의 큰 동굴만큼 안정적이지는 않지만 지표면의 깊은 구멍에 일치한다고 말했습니다",
            ),
        )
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
