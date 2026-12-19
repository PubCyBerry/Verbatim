package dev.verbatim.demo.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import dev.verbatim.demo.R
import dev.verbatim.demo.audio.AutoGain
import dev.verbatim.demo.engine.AsrEngine
import dev.verbatim.demo.model.ModelSpec
import dev.verbatim.demo.pipeline.DictationOptions
import dev.verbatim.demo.vad.VadConfig
import java.util.Locale
import kotlin.math.roundToInt

// ---------------------------------------------------------------------------
// 모델 목록
// ---------------------------------------------------------------------------

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ModelSheet(state: UiState, viewModel: MainViewModel, onDismiss: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp)
                .padding(bottom = 24.dp),
        ) {
            Text("모델", style = MaterialTheme.typography.titleLarge)
            Spacer(Modifier.height(4.dp))
            Text(
                "모델 저장 위치: ${state.modelsDir}",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            for (model in state.models) {
                Spacer(Modifier.height(12.dp))
                ModelCatalogCard(
                    model = model,
                    active = model.installed && (state.engine as? EngineUi.Ready)?.spec?.id == model.spec.id,
                    viewModel = viewModel,
                )
            }
        }
    }
}

/** 모델 하나의 사양과 받기, 사용, 삭제 동작. */
@Composable
private fun ModelCatalogCard(model: ModelUi, active: Boolean, viewModel: MainViewModel) {
    val spec = model.spec
    val scheme = MaterialTheme.colorScheme
    Surface(
        color = scheme.surfaceContainerHigh,
        shape = RoundedCornerShape(16.dp),
        border = if (active) BorderStroke(1.dp, scheme.primary) else null,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(16.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(spec.name, style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                when {
                    active -> Tag("사용 중", highlighted = true)
                    model.installed -> Tag("받음")
                }
            }
            Spacer(Modifier.height(12.dp))
            Row {
                Metric("모델 크기", formatParams(spec.params), Modifier.weight(1f))
                Metric("모델 용량", MainViewModel.formatBytes(spec.sizeBytes), Modifier.weight(1f))
                Metric("메모리 사용량", MainViewModel.formatBytes(spec.memoryBytes), Modifier.weight(1f))
            }
            Spacer(Modifier.height(10.dp))
            Row {
                Metric("파일 포맷", spec.format, Modifier.weight(1f))
                Metric("양자화 수준", spec.quant, Modifier.weight(1f))
                ModelCardLink(spec, Modifier.weight(1f))
            }
            Spacer(Modifier.height(12.dp))
            ModelActions(model, active, viewModel)
        }
    }
}

/** 원본 모델의 모델 카드를 브라우저로 여는 링크. */
@Composable
private fun ModelCardLink(spec: ModelSpec, modifier: Modifier = Modifier) {
    val uriHandler = LocalUriHandler.current
    val scheme = MaterialTheme.colorScheme
    Column(modifier) {
        Text("모델 정보", style = MaterialTheme.typography.labelSmall, color = scheme.onSurfaceVariant)
        Row(
            Modifier.clickable(role = Role.Button, onClickLabel = "${spec.name} 모델 카드 열기") {
                runCatching { uriHandler.openUri(spec.cardUrl) }
            },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                "모델 카드",
                style = MaterialTheme.typography.bodyMedium,
                color = scheme.primary,
                textDecoration = TextDecoration.Underline,
            )
            Spacer(Modifier.width(2.dp))
            Icon(
                painterResource(R.drawable.ic_open_in_new),
                contentDescription = null,
                tint = scheme.primary,
                modifier = Modifier.size(14.dp),
            )
        }
    }
}

@Composable
private fun ModelActions(model: ModelUi, active: Boolean, viewModel: MainViewModel) {
    val spec = model.spec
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
        model.installed -> Row(verticalAlignment = Alignment.CenterVertically) {
            if (!active) Button(onClick = { viewModel.selectModel(spec) }) { Text("사용") }
            Spacer(Modifier.weight(1f))
            OutlinedButton(onClick = { viewModel.deleteModel(spec) }) { Text("삭제") }
        }
        else -> Button(onClick = { viewModel.download(spec) }, modifier = Modifier.fillMaxWidth()) {
            Text(
                if (model.partialBytes > 0) {
                    "이어 받기 (${MainViewModel.formatBytes(spec.sizeBytes - model.partialBytes)} 남음)"
                } else {
                    "받기"
                },
            )
        }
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

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsSheet(state: UiState, viewModel: MainViewModel, onDismiss: () -> Unit) {
    val settings = state.settings
    val frameMs = remember { VadConfig().let { it.frameSamples * 1000 / it.sampleRate } }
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
                description = String.format(
                    Locale.US,
                    "말하는 중인 구간 하나를 그 구간의 처음부터 지금까지 약 %.1f초마다 다시 전사해 미리 보여 줍니다. " +
                        "침묵으로 닫혀 확정된 앞 구간들은 다시 전사하지 않습니다.",
                    DictationOptions.DEFAULT_PARTIAL_INTERVAL_MS / 1000f,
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
            SliderRow(
                title = "CPU 스레드 수",
                description = "전사 연산을 나눠 맡는 CPU 코어 수입니다. 늘리면 전사가 빨라지지만 " +
                    "코어를 모두 쓰면 오디오 입력과 화면 처리가 밀릴 수 있습니다.",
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
