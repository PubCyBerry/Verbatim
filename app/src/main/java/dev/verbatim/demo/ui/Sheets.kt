package dev.verbatim.demo.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Slider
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
import androidx.compose.ui.unit.dp
import dev.verbatim.demo.engine.AsrEngine
import dev.verbatim.demo.model.ModelSpec
import java.util.Locale
import kotlin.math.roundToInt

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ModelSheet(state: UiState, viewModel: MainViewModel, onDismiss: () -> Unit) {
    var importTarget by remember { mutableStateOf<ModelSpec?>(null) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        val spec = importTarget
        importTarget = null
        if (uri != null && spec != null) viewModel.importModel(spec, uri)
    }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 20.dp)
                .padding(bottom = 24.dp),
        ) {
            Text("모델", style = MaterialTheme.typography.titleLarge)
            Spacer(Modifier.height(4.dp))
            Text(
                "Hugging Face의 handy-computer 저장소에서 GGUF 파일을 받습니다. " +
                    "PC에서 받은 파일은 '파일에서 가져오기'로 넣거나 adb push로 아래 폴더에 복사합니다.\n${state.modelsDir}",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            for (model in state.models) {
                Spacer(Modifier.height(12.dp))
                HorizontalDivider()
                Spacer(Modifier.height(12.dp))
                ModelRow(
                    model = model,
                    active = model.installed && state.settings.modelId == model.spec.id && state.ready,
                    viewModel = viewModel,
                    onImport = {
                        importTarget = model.spec
                        picker.launch(arrayOf("*/*"))
                    },
                )
            }
        }
    }
}

@Composable
private fun ModelRow(model: ModelUi, active: Boolean, viewModel: MainViewModel, onImport: () -> Unit) {
    val spec = model.spec
    Text(spec.title, style = MaterialTheme.typography.titleMedium)
    Text(spec.note, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    Spacer(Modifier.height(8.dp))

    val transfer = model.transfer
    when {
        transfer != null -> {
            val fraction = if (transfer.totalBytes > 0) transfer.doneBytes.toFloat() / transfer.totalBytes else 0f
            if (transfer.verifying) {
                LinearProgressIndicator(Modifier.fillMaxWidth())
            } else {
                LinearProgressIndicator(progress = { fraction }, modifier = Modifier.fillMaxWidth())
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    if (transfer.verifying) {
                        "파일 검증 중 (SHA-256)"
                    } else {
                        "${MainViewModel.formatBytes(transfer.doneBytes)} / ${MainViewModel.formatBytes(transfer.totalBytes)}" +
                            if (transfer.bytesPerSec > 0) ", ${MainViewModel.formatBytes(transfer.bytesPerSec)}/s" else ""
                    },
                    style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.weight(1f),
                )
                TextButton(onClick = { viewModel.cancelTransfer(spec) }, enabled = !transfer.verifying) { Text("취소") }
            }
        }
        model.installed -> Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            if (active) {
                Text("사용 중", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
            } else {
                Button(onClick = { viewModel.selectModel(spec) }) { Text("사용") }
            }
            Spacer(Modifier.weight(1f))
            TextButton(onClick = { viewModel.deleteModel(spec) }) { Text("삭제") }
        }
        else -> Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Button(onClick = { viewModel.download(spec) }) {
                Text(
                    if (model.partialBytes > 0) {
                        "이어 받기 (${MainViewModel.formatBytes(spec.sizeBytes - model.partialBytes)} 남음)"
                    } else {
                        "받기 (${MainViewModel.formatBytes(spec.sizeBytes)})"
                    },
                )
            }
            OutlinedButton(onClick = onImport) { Text("파일에서 가져오기") }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsSheet(state: UiState, viewModel: MainViewModel, onDismiss: () -> Unit) {
    val settings = state.settings
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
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
                description = "말하는 도중에도 지금까지의 음성을 다시 전사해 보여 줍니다. 끄면 구간이 끝날 때만 전사합니다.",
                checked = settings.partials,
                onChange = { on -> viewModel.updateSettings { it.copy(partials = on) } },
            )
            SwitchRow(
                title = "음성 명령",
                description = "'줄바꿈', '새 문단', '방금 거 지워'만 따로 말하면 글자로 적지 않고 편집 동작으로 처리합니다.",
                checked = settings.voiceCommands,
                onChange = { on -> viewModel.updateSettings { it.copy(voiceCommands = on) } },
            )

            HorizontalDivider(Modifier.padding(vertical = 12.dp))
            Text("VAD 구간 분할", style = MaterialTheme.typography.titleMedium)
            Text(
                "다음 받아쓰기를 시작할 때부터 적용됩니다.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            SliderRow(
                title = "음성 판정 임계값",
                value = settings.vadThreshold,
                range = 0.2f..0.9f,
                steps = 13,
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
            SliderRow(
                title = "CPU 스레드 수 (바꾸면 모델을 다시 엽니다)",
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

@Composable
private fun SwitchRow(title: String, description: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(Modifier.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyLarge)
            Text(description, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Switch(checked = checked, onCheckedChange = onChange, modifier = Modifier.padding(start = 12.dp))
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
) {
    var draft by remember(value) { mutableFloatStateOf(value) }
    Column(Modifier.padding(top = 8.dp)) {
        Row {
            Text(title, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
            Text(label(draft), style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.primary)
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
