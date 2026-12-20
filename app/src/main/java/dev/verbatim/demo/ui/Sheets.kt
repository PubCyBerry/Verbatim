package dev.verbatim.demo.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.verbatim.demo.R
import dev.verbatim.demo.audio.AutoGain
import dev.verbatim.demo.engine.AsrEngine
import dev.verbatim.demo.engine.ComputeDevice
import dev.verbatim.demo.engine.DeviceCheck
import dev.verbatim.demo.model.ModelCatalog
import dev.verbatim.demo.model.ModelSpec
import dev.verbatim.demo.pipeline.AsrWorker
import dev.verbatim.demo.pipeline.DictationOptions
import dev.verbatim.demo.vad.VadConfig
import java.util.Locale
import kotlin.math.roundToInt

/**
 * 아래에서 올라오는 패널.
 *
 * Material3의 기본 설정은 sheet가 상태 표시줄 영역에 들어가면 content에 위쪽 여백을 넣는다. 그러면 sheet의 높이가
 * 위치에 따라 달라지고, 높이가 달라질 때마다 sheet를 제자리로 보내는 애니메이션이 처음에 던진 속도로 다시 시작한다.
 * 그 결과 sheet를 위로 던지면 계속 떨린다. sheet가 상태 표시줄 아래에서 멈추게 하고 content에는 아래쪽 여백만 넣어
 * 높이가 위치와 무관하게 한다.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AppSheet(onDismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        modifier = Modifier.statusBarsPadding(),
        contentWindowInsets = { BottomSheetDefaults.windowInsets.only(WindowInsetsSides.Bottom) },
        content = content,
    )
}

// ---------------------------------------------------------------------------
// 모델 목록
// ---------------------------------------------------------------------------

@Composable
fun ModelSheet(state: UiState, viewModel: MainViewModel, onDismiss: () -> Unit) {
    var deleting by remember { mutableStateOf<ModelSpec?>(null) }
    var deletingNpu by remember { mutableStateOf<ModelSpec?>(null) }
    // NPU가 없는 기기에서는 NPU용 encoder 파일을 보여 주지 않는다.
    val npuAvailable = state.devices.any { it.isNpu }
    AppSheet(onDismiss) {
        Column(
            Modifier
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 12.dp)
                .padding(bottom = 16.dp),
        ) {
            Text("모델", style = MaterialTheme.typography.titleLarge, modifier = Modifier.padding(horizontal = 4.dp))
            val wordModels = remember(state.models) {
                state.models.filter { it.spec.wordTimestamps }.map { it.spec.name }.distinct().joinToString(", ")
            }
            Text(
                "모델 저장 위치: ${state.modelsDir}" +
                    if (wordModels.isNotEmpty()) {
                        "\n단어 타임스탬프를 직접 내는 모델: $wordModels. 다른 모델은 ${ModelCatalog.ALIGNER.name}를 정렬 모델로 씁니다."
                    } else {
                        ""
                    },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 4.dp, vertical = 4.dp),
            )
            for (model in state.models) {
                Spacer(Modifier.height(8.dp))
                ModelRow(
                    model = model,
                    selected = model.installed && state.settings.modelId == model.spec.id,
                    npuAvailable = npuAvailable,
                    viewModel = viewModel,
                    onDelete = { deleting = model.spec },
                    onDeleteNpu = { deletingNpu = model.spec },
                )
            }
        }

        deleting?.let { spec ->
            AlertDialog(
                onDismissRequest = { deleting = null },
                title = { Text("모델 삭제") },
                text = { Text("${spec.title} 파일(${MainViewModel.formatBytes(spec.sizeBytes)})을 기기에서 삭제합니다.") },
                confirmButton = {
                    TextButton(
                        onClick = {
                            viewModel.deleteModel(spec)
                            deleting = null
                        },
                    ) { Text("삭제") }
                },
                dismissButton = { TextButton(onClick = { deleting = null }) { Text("취소") } },
            )
        }
        deletingNpu?.let { spec ->
            AlertDialog(
                onDismissRequest = { deletingNpu = null },
                title = { Text("NPU용 encoder 삭제") },
                text = { Text("${spec.name}의 NPU용 encoder 파일을 기기에서 삭제합니다.") },
                confirmButton = {
                    TextButton(
                        onClick = {
                            viewModel.deleteNpu(spec)
                            deletingNpu = null
                        },
                    ) { Text("삭제") }
                },
                dismissButton = { TextButton(onClick = { deletingNpu = null }) { Text("취소") } },
            )
        }
    }
}

private val ModelRowShape = RoundedCornerShape(14.dp)

/** 왼쪽 끝 조작 칸의 너비. 둘째 줄은 이만큼 들여 써서 모델 이름과 줄을 맞춘다. */
private val LeadingWidth = 44.dp

/**
 * 모델 하나. 첫 줄에 조작(받기, 선택, 취소)과 이름, 둘째 줄에 사양과 모델 카드 링크, 삭제를 둔다.
 * 받은 모델은 줄 전체를 눌러 선택한다. NPU가 있는 기기에서는 NPU용 encoder 파일의 상태를 셋째 줄에 둔다.
 */
@Composable
private fun ModelRow(
    model: ModelUi,
    selected: Boolean,
    npuAvailable: Boolean,
    viewModel: MainViewModel,
    onDelete: () -> Unit,
    onDeleteNpu: () -> Unit,
) {
    val spec = model.spec
    val transfer = model.transfer
    val scheme = MaterialTheme.colorScheme
    val uriHandler = LocalUriHandler.current
    val selectable = model.installed && transfer == null
    Surface(
        color = scheme.surfaceContainerHigh,
        shape = ModelRowShape,
        border = if (selected) BorderStroke(1.dp, scheme.primary) else null,
        modifier = Modifier
            .fillMaxWidth()
            .clip(ModelRowShape)
            .selectable(
                selected = selected,
                enabled = selectable,
                role = Role.RadioButton,
                onClick = { if (!selected) viewModel.selectModel(spec) },
            ),
    ) {
        Column(Modifier.padding(start = 4.dp, end = 4.dp, top = 2.dp, bottom = 8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(LeadingWidth), contentAlignment = Alignment.Center) {
                    when {
                        transfer != null -> IconButton(onClick = { viewModel.cancelTransfer(spec) }, enabled = !transfer.verifying) {
                            Icon(painterResource(R.drawable.ic_close), contentDescription = "${spec.title} 받기 취소")
                        }
                        model.installed -> RadioButton(selected = selected, onClick = null)
                        else -> FilledTonalIconButton(onClick = { viewModel.download(spec) }, modifier = Modifier.size(36.dp)) {
                            Icon(
                                painterResource(R.drawable.ic_download),
                                contentDescription = if (model.partialBytes > 0) "${spec.title} 이어 받기" else "${spec.title} 받기",
                                modifier = Modifier.size(20.dp),
                            )
                        }
                    }
                }
                Text(
                    spec.name,
                    style = MaterialTheme.typography.titleSmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                Spacer(Modifier.width(8.dp))
                Tag(spec.quant)
                Spacer(Modifier.width(4.dp))
                Tag(spec.format)
                Spacer(Modifier.width(8.dp))
            }
            Row(Modifier.padding(start = LeadingWidth), verticalAlignment = Alignment.CenterVertically) {
                Metric("모델 크기", formatParams(spec.params), Modifier.width(62.dp))
                Metric("모델 용량", MainViewModel.formatBytes(spec.sizeBytes), Modifier.width(68.dp))
                Metric("메모리 사용량", MainViewModel.formatBytes(spec.memoryBytes), Modifier.weight(1f))
                IconButton(onClick = { runCatching { uriHandler.openUri(spec.cardUrl) } }, modifier = Modifier.size(40.dp)) {
                    Icon(
                        painterResource(R.drawable.ic_open_in_new),
                        contentDescription = "${spec.name} 모델 카드 열기",
                        tint = scheme.primary,
                        modifier = Modifier.size(20.dp),
                    )
                }
                if (selectable) {
                    IconButton(onClick = onDelete, modifier = Modifier.size(40.dp)) {
                        Icon(
                            painterResource(R.drawable.ic_delete),
                            contentDescription = "${spec.title} 삭제",
                            tint = scheme.onSurfaceVariant,
                            modifier = Modifier.size(20.dp),
                        )
                    }
                } else {
                    Spacer(Modifier.width(40.dp))
                }
            }
            when {
                transfer != null -> TransferProgress(transfer)
                !model.installed && model.partialBytes > 0 -> Text(
                    "받다 만 파일이 있습니다. ${MainViewModel.formatBytes(spec.sizeBytes - model.partialBytes)} 남음",
                    style = MaterialTheme.typography.bodySmall,
                    color = scheme.onSurfaceVariant,
                    modifier = Modifier.padding(start = LeadingWidth, top = 4.dp),
                )
            }
            val npu = model.npu
            if (npu != null && npuAvailable) NpuRow(spec, npu, viewModel, onDeleteNpu)
        }
    }
}

/** 모델의 encoder를 NPU에서 실행하는 파일의 상태와 조작(받기, 취소, 삭제). */
@Composable
private fun NpuRow(spec: ModelSpec, npu: NpuUi, viewModel: MainViewModel, onDelete: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val uriHandler = LocalUriHandler.current
    val source = spec.npu?.download
    val transfer = npu.transfer
    Row(Modifier.padding(start = LeadingWidth).heightIn(min = 40.dp), verticalAlignment = Alignment.CenterVertically) {
        Tag("NPU", highlighted = npu.installed)
        Spacer(Modifier.width(8.dp))
        Text(
            when {
                npu.installed -> "NPU용 encoder 있음"
                transfer != null -> "NPU용 encoder 받는 중"
                source == null -> "NPU용 encoder 없음"
                npu.partialBytes > 0 -> "NPU용 encoder ${MainViewModel.formatBytes(source.compressedBytes - npu.partialBytes)} 남음"
                else -> "NPU용 encoder ${MainViewModel.formatBytes(source.compressedBytes)}"
            },
            style = MaterialTheme.typography.bodySmall,
            color = scheme.onSurfaceVariant,
            modifier = Modifier.weight(1f),
        )
        when {
            transfer != null -> IconButton(
                onClick = { viewModel.cancelNpuTransfer(spec) },
                enabled = !transfer.verifying,
                modifier = Modifier.size(40.dp),
            ) {
                Icon(
                    painterResource(R.drawable.ic_close),
                    contentDescription = "${spec.name} NPU용 encoder 받기 취소",
                    modifier = Modifier.size(20.dp),
                )
            }
            npu.installed -> IconButton(onClick = onDelete, modifier = Modifier.size(40.dp)) {
                Icon(
                    painterResource(R.drawable.ic_delete),
                    contentDescription = "${spec.name} NPU용 encoder 삭제",
                    tint = scheme.onSurfaceVariant,
                    modifier = Modifier.size(20.dp),
                )
            }
            source != null -> TextButton(onClick = { viewModel.downloadNpu(spec) }) {
                Text(if (npu.partialBytes > 0) "이어 받기" else "받기")
            }
            else -> TextButton(onClick = { runCatching { uriHandler.openUri(NPU_GUIDE_URL) } }) { Text("변환 방법") }
        }
    }
    if (transfer != null) TransferProgress(transfer, verifyingText = "압축을 풀고 파일 검증 중 (SHA-256)")
}

/** PC에서 모델의 encoder를 NPU용으로 변환해 기기에 넣는 방법을 적은 문서. */
private const val NPU_GUIDE_URL = "https://github.com/PubCyBerry/Verbatim/blob/main/tools/npu/README.md"

@Composable
private fun TransferProgress(transfer: TransferUi, verifyingText: String = "파일 검증 중 (SHA-256)") {
    Column(Modifier.padding(start = LeadingWidth, end = 8.dp, top = 6.dp)) {
        if (transfer.verifying) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
        } else {
            val fraction = if (transfer.totalBytes > 0) transfer.doneBytes.toFloat() / transfer.totalBytes else 0f
            LinearProgressIndicator(progress = { fraction }, modifier = Modifier.fillMaxWidth())
        }
        Spacer(Modifier.height(4.dp))
        Text(
            if (transfer.verifying) {
                verifyingText
            } else {
                "${MainViewModel.formatBytes(transfer.doneBytes)} / ${MainViewModel.formatBytes(transfer.totalBytes)}" +
                    if (transfer.bytesPerSec > 0) ", ${MainViewModel.formatBytes(transfer.bytesPerSec)}/s" else ""
            },
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

/** 파라미터 수를 B(10억) 또는 M(100만) 단위로 적는다. */
private fun formatParams(params: Long): String = when {
    params >= 1_000_000_000L -> String.format(Locale.US, "%.2fB", params / 1e9)
    else -> String.format(Locale.US, "%.0fM", params / 1e6)
}

// ---------------------------------------------------------------------------
// 설정
// ---------------------------------------------------------------------------

@Composable
fun SettingsSheet(state: UiState, viewModel: MainViewModel, onDismiss: () -> Unit) {
    val settings = state.settings
    val frameMs = remember { VadConfig().let { it.frameSamples * 1000 / it.sampleRate } }
    AppSheet(onDismiss) {
        Column(
            Modifier
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 20.dp)
                .padding(bottom = 24.dp),
        ) {
            Text("설정", style = MaterialTheme.typography.titleLarge)
            Spacer(Modifier.height(12.dp))

            SwitchRow(
                title = "중간 결과 표시",
                description = String.format(
                    Locale.US,
                    "말하는 중인 구간 하나를 그 구간의 처음부터 지금까지 약 %.1f초마다 다시 전사해 미리 보여 줍니다. " +
                        "침묵으로 닫혀 확정된 앞 구간들은 다시 전사하지 않습니다. " +
                        "전사 한 번이 %.1f초보다 오래 걸리고 음성 길이의 절반도 넘으면 최종 결과가 늦어지므로 건너뜁니다.",
                    DictationOptions.DEFAULT_PARTIAL_INTERVAL_MS / 1000f,
                    AsrWorker.PARTIAL_BUDGET_MS / 1000f,
                ),
                checked = settings.partials,
                onChange = { on -> viewModel.updateSettings { it.copy(partials = on) } },
            )
            SwitchRow(
                title = "작은 소리 증폭",
                description = String.format(
                    Locale.US,
                    "입력이 작으면 최대 %.0f dB까지 키운 뒤 음성 판정과 전사에 넣습니다.",
                    AutoGain.DEFAULT_MAX_GAIN_DB,
                ),
                checked = settings.autoGain,
                onChange = { on -> viewModel.updateSettings { it.copy(autoGain = on) } },
            )
            SwitchRow(
                title = "스테레오 마이크 입력",
                description = "마이크 두 개로 녹음하고, 두 마이크에 소리가 닿는 시간차를 맞춰 더한 뒤 음성 판정과 전사에 넣습니다.",
                checked = settings.stereo,
                onChange = { on -> viewModel.updateSettings { it.copy(stereo = on) } },
            )
            SwitchRow(
                title = "단어 타임스탬프",
                description = "확정된 구간의 단어마다 발화가 시작한 시각과 끝난 시각을 구합니다. " +
                    "메시지를 누르면 펼쳐집니다. Cohere Transcribe 2 계열이 아닌 모델에서는 정렬 모델" +
                    "(${ModelCatalog.ALIGNER.name})이 전사 결과를 음성에 맞춰 단어 시각을 구합니다.",
                checked = settings.wordTimestamps,
                onChange = { on -> viewModel.updateSettings { it.copy(wordTimestamps = on) } },
            )
            if ((state.engine as? EngineUi.Ready)?.words == WordSource.ALIGNER_MISSING) AlignerMissing(state, viewModel)
            SwitchRow(
                title = "화자 구분",
                description = "확정된 구간마다 누가 말했는지 구해 메시지에 화자 번호를 붙입니다. " +
                    "번호는 처음 말한 순서대로 붙고, 메시지를 모두 지우면 1번부터 다시 시작합니다. " +
                    "단어 타임스탬프가 있으면 메시지 안에서 화자가 바뀌는 곳도 나눕니다. " +
                    "화자 구분 모델(${ModelCatalog.DIARIZER.name})은 ${ModelCatalog.DIARIZER_MAX_SPEAKERS}명까지 구분합니다.",
                checked = settings.diarize,
                onChange = { on -> viewModel.updateSettings { it.copy(diarize = on) } },
            )
            if (settings.diarize || state.diarizer.installed || state.diarizer.transfer != null) DiarizerFile(state.diarizer, viewModel)

            HorizontalDivider(Modifier.padding(vertical = 12.dp))
            Text("VAD 구간 분할", style = MaterialTheme.typography.titleMedium)
            SliderRow(
                title = "음성 판정 임계값",
                description = "VAD가 ${frameMs} ms마다 계산하는 음성 확률(0~1, 단위 없음)이 이 값 이상이면 음성으로 판정합니다.",
                value = settings.vadThreshold,
                range = 0.1f..0.9f,
                steps = 15,
                label = { String.format(Locale.US, "%.2f", it) },
                onCommit = { v -> viewModel.updateSettings { it.copy(vadThreshold = (v * 20).roundToInt() / 20f) } },
            )
            SliderRow(
                title = "구간을 닫는 침묵 길이",
                value = settings.minSilenceMs.toFloat(),
                range = 200f..1500f,
                steps = 12,
                label = { "${it.roundToInt()} ms" },
                onCommit = { v -> viewModel.updateSettings { it.copy(minSilenceMs = (v / 100).roundToInt() * 100) } },
            )

            HorizontalDivider(Modifier.padding(vertical = 12.dp))
            Text("추론", style = MaterialTheme.typography.titleMedium)
            DeviceChooser(state, viewModel)
            SliderRow(
                title = "CPU 스레드 수",
                description = "전사 연산을 나눠 맡는 CPU 코어 수입니다. 늘리면 전사가 빨라집니다.",
                value = settings.threads.toFloat(),
                range = 1f..Settings.maxThreads.toFloat(),
                steps = (Settings.maxThreads - 2).coerceAtLeast(0),
                label = { "${it.roundToInt()}" },
                onCommit = { v -> viewModel.updateSettings { it.copy(threads = v.roundToInt()) } },
            )

            Spacer(Modifier.height(12.dp))
            val description = (state.engine as? EngineUi.Ready)?.description
            Text(
                "런타임: transcribe.cpp ${AsrEngine.runtimeVersion}" + if (description != null) "\n모델: $description" else "",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

/** 정렬 모델이 기기에 없을 때 받도록 안내한다. */
@Composable
private fun AlignerMissing(state: UiState, viewModel: MainViewModel) {
    val aligner = ModelCatalog.ALIGNER
    val transfer = state.models.firstOrNull { it.spec.id == aligner.id }?.transfer
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(
            when {
                transfer == null -> "지금 고른 모델은 정렬 모델이 있어야 단어 타임스탬프를 구합니다. " +
                    "${aligner.title} (${MainViewModel.formatBytes(aligner.sizeBytes)})"
                transfer.verifying -> "정렬 모델 파일 검증 중"
                else -> "정렬 모델 받는 중: ${MainViewModel.formatBytes(transfer.doneBytes)} / ${MainViewModel.formatBytes(transfer.totalBytes)}"
            },
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.primary,
            modifier = Modifier.weight(1f),
        )
        if (transfer == null) TextButton(onClick = { viewModel.download(aligner) }) { Text("받기") }
    }
}

/** 화자 구분 모델 파일의 상태와 조작(받기, 취소, 삭제). */
@Composable
private fun DiarizerFile(model: ModelUi, viewModel: MainViewModel) {
    val spec = model.spec
    val transfer = model.transfer
    val size = MainViewModel.formatBytes(spec.sizeBytes)
    var deleting by remember { mutableStateOf(false) }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(
            when {
                transfer == null && model.installed -> "화자 구분 모델: ${spec.title} ($size)"
                transfer == null && model.partialBytes > 0 ->
                    "화자 구분 모델을 받다 만 파일이 있습니다. ${MainViewModel.formatBytes(spec.sizeBytes - model.partialBytes)} 남음"
                transfer == null -> "화자 구분 모델을 받아야 화자를 구분합니다. ${spec.title} ($size)"
                transfer.verifying -> "화자 구분 모델 파일 검증 중"
                else -> "화자 구분 모델 받는 중: ${MainViewModel.formatBytes(transfer.doneBytes)} / ${MainViewModel.formatBytes(transfer.totalBytes)}"
            },
            style = MaterialTheme.typography.bodySmall,
            color = if (model.installed) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.primary,
            modifier = Modifier.weight(1f),
        )
        when {
            transfer != null -> TextButton(onClick = { viewModel.cancelTransfer(spec) }, enabled = !transfer.verifying) { Text("취소") }
            model.installed -> TextButton(onClick = { deleting = true }) { Text("삭제") }
            else -> TextButton(onClick = { viewModel.download(spec) }) { Text(if (model.partialBytes > 0) "이어 받기" else "받기") }
        }
    }
    if (deleting) {
        AlertDialog(
            onDismissRequest = { deleting = false },
            title = { Text("화자 구분 모델 삭제") },
            text = { Text("${spec.title} 파일($size)을 기기에서 삭제합니다.") },
            confirmButton = {
                TextButton(
                    onClick = {
                        viewModel.deleteModel(spec)
                        deleting = false
                    },
                ) { Text("삭제") }
            },
            dismissButton = { TextButton(onClick = { deleting = false }) { Text("취소") } },
        )
    }
}

/** 모델을 실행할 장치를 고른다. CPU는 항상 있고, GPU와 NPU는 이 기기에서 찾은 것만 보인다. */
@Composable
private fun DeviceChooser(state: UiState, viewModel: MainViewModel) {
    val selected = state.settings.device
    val scheme = MaterialTheme.colorScheme
    Column(Modifier.padding(top = 8.dp)) {
        Text("실행 장치", style = MaterialTheme.typography.bodyLarge)
        Text(
            "모델의 연산을 실행할 장치입니다. GPU나 NPU로 모델을 처음 열 때 내용을 아는 음성을 전사해 결과가 맞는지 검증하고, " +
                "틀리거나 모델을 열지 못하면 CPU로 엽니다.",
            style = MaterialTheme.typography.bodySmall,
            color = scheme.onSurfaceVariant,
        )
        DeviceOption("CPU", detail = null, warning = null, check = null, selected = selected == ComputeDevice.CPU_ID, onRecheck = {}) {
            viewModel.updateSettings { it.copy(device = ComputeDevice.CPU_ID) }
        }
        val model = state.models.firstOrNull { it.spec.id == state.settings.modelId }
        for (device in state.devices) {
            val memory = if (device.memoryBytes > 0) ", 메모리 ${MainViewModel.formatBytes(device.memoryBytes)}" else ""
            DeviceOption(
                title = device.title,
                detail = if (device.isNpu) {
                    "${device.description}. 모델의 encoder를 NPU가 실행하고 나머지 연산은 CPU가 실행합니다."
                } else {
                    device.description + memory
                },
                warning = when {
                    !device.isNpu || model == null -> null
                    model.npu == null -> "지금 고른 모델은 NPU 실행을 지원하지 않아 CPU로 엽니다."
                    !model.npu.installed -> "지금 고른 모델의 NPU용 encoder 파일이 없어 CPU로 엽니다. 모델 목록에서 준비합니다."
                    else -> null
                },
                check = state.deviceChecks[device.id],
                selected = selected == device.id,
                onRecheck = { viewModel.recheckDevice(device) },
            ) {
                viewModel.updateSettings { it.copy(device = device.id) }
            }
        }
        when {
            state.blockedBackends.isNotEmpty() -> Row(verticalAlignment = Alignment.CenterVertically) {
                val blocked = state.blockedBackends.sorted().joinToString(", ") { ComputeDevice.backendLabel(it) }
                Text(
                    "실행 장치를 확인하던 중 앱이 종료된 적이 있어 $blocked 백엔드를 쓰지 않습니다.",
                    style = MaterialTheme.typography.bodySmall,
                    color = scheme.error,
                    modifier = Modifier.weight(1f),
                )
                TextButton(onClick = viewModel::retryDeviceProbe) { Text("다시 확인") }
            }
            state.devices.isEmpty() -> Text(
                "이 기기에서 쓸 수 있는 GPU 장치와 NPU를 찾지 못했습니다.",
                style = MaterialTheme.typography.bodySmall,
                color = scheme.onSurfaceVariant,
            )
        }
    }
}

/**
 * @param warning 지금 고른 모델로는 이 장치를 쓰지 못하는 이유. 쓸 수 있으면 null.
 * @param check 지금 고른 모델을 이 장치가 올바르게 실행하는지 검증한 결과. 아직 검증하지 않았으면 null.
 */
@Composable
private fun DeviceOption(
    title: String,
    detail: String?,
    warning: String?,
    check: DeviceCheck?,
    selected: Boolean,
    onRecheck: () -> Unit,
    onSelect: () -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(8.dp))
            .selectable(selected = selected, role = Role.RadioButton, onClick = onSelect)
            .padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        RadioButton(selected = selected, onClick = null)
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyLarge)
            if (detail != null) {
                Text(detail, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
            }
            if (warning != null) {
                Text(warning, style = MaterialTheme.typography.bodySmall, color = scheme.error)
            }
            when {
                check == null -> Unit
                // 처음 실행한 시간이라 shader나 kernel을 준비하는 시간이 들어 있다. 평소 속도는 화면 위의 RTF로 본다.
                check.passed -> Text(
                    String.format(
                        Locale.US, "검증 통과: 음성 %.1f초를 첫 실행에서 %.1f초에 전사",
                        check.audioMs / 1000f, check.wallMs / 1000f,
                    ),
                    style = MaterialTheme.typography.bodySmall,
                    color = scheme.primary,
                )
                else -> Text(
                    "검증 실패: ${check.reason}. 이 모델은 CPU로 엽니다.",
                    style = MaterialTheme.typography.bodySmall,
                    color = scheme.error,
                )
            }
        }
        if (check != null && !check.passed) TextButton(onClick = onRecheck) { Text("다시 검증") }
    }
}

@Composable
private fun SwitchRow(title: String, description: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    // 스위치만이 아니라 줄 전체를 눌러 켜고 끈다.
    Row(
        Modifier
            .clip(RoundedCornerShape(8.dp))
            .toggleable(value = checked, role = Role.Switch, onValueChange = onChange)
            .padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyLarge)
            Text(description, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Switch(checked = checked, onCheckedChange = null, modifier = Modifier.padding(start = 12.dp))
    }
}

/** 손을 뗄 때 [onCommit]을 한 번만 호출하는 슬라이더. */
@Composable
private fun SliderRow(
    title: String,
    value: Float,
    range: ClosedFloatingPointRange<Float>,
    steps: Int,
    label: (Float) -> String,
    onCommit: (Float) -> Unit,
    description: String? = null,
) {
    var draft by remember(value) { mutableFloatStateOf(value) }
    Column(Modifier.padding(top = 8.dp)) {
        Row {
            Text(title, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
            Text(label(draft), style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.primary)
        }
        if (description != null) {
            Text(description, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Slider(
            value = draft,
            onValueChange = { draft = it },
            onValueChangeFinished = { onCommit(draft) },
            valueRange = range,
            steps = steps,
        )
    }
}
