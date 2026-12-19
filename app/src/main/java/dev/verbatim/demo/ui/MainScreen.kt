package dev.verbatim.demo.ui

import android.Manifest
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.SystemClock
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AssistChip
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.verbatim.demo.R
import dev.verbatim.demo.model.Languages
import java.util.Locale

/** 이보다 오래 누르고 있으면 push-to-talk로 보고 손을 떼는 순간 멈춘다. */
private const val HOLD_MS = 400L

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MainScreen(viewModel: MainViewModel) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val snackbar = remember { SnackbarHostState() }
    var showModels by rememberSaveable { mutableStateOf(false) }
    var showSettings by rememberSaveable { mutableStateOf(false) }

    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) viewModel.startMic() else viewModel.showMessage("마이크 권한이 없어 받아쓰기를 시작할 수 없습니다")
    }

    LaunchedEffect(state.message) {
        val message = state.message ?: return@LaunchedEffect
        snackbar.showSnackbar(message)
        viewModel.messageShown()
    }

    // 녹음하거나 모델을 받는 동안에는 화면이 꺼지지 않게 한다.
    val view = LocalView.current
    val keepScreenOn = state.recording || state.pendingFinals > 0 || state.transferring
    DisposableEffect(view, keepScreenOn) {
        view.keepScreenOn = keepScreenOn
        onDispose { view.keepScreenOn = false }
    }

    fun startMic(): Boolean {
        val granted = ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) ==
            PackageManager.PERMISSION_GRANTED
        if (!granted) {
            permission.launch(Manifest.permission.RECORD_AUDIO)
            return false
        }
        return viewModel.startMic()
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Verbatim") },
                actions = {
                    IconButton(onClick = { showSettings = true }) {
                        Icon(painterResource(R.drawable.ic_tune), contentDescription = "설정")
                    }
                },
            )
        },
        snackbarHost = { SnackbarHost(snackbar) },
    ) { padding ->
        Column(
            Modifier
                .padding(padding)
                .fillMaxSize()
                .padding(horizontal = 16.dp),
        ) {
            ModelCard(state, onOpenModels = { showModels = true })
            Spacer(Modifier.height(8.dp))
            OptionsRow(state, viewModel)
            Spacer(Modifier.height(8.dp))
            TranscriptCard(state, Modifier.weight(1f))
            Spacer(Modifier.height(8.dp))
            SegmentList(state)
            BottomPanel(
                state = state,
                viewModel = viewModel,
                onStartMic = ::startMic,
                onCopy = {
                    val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                    clipboard.setPrimaryClip(ClipData.newPlainText("받아쓰기", state.transcript))
                },
                onShare = {
                    val send = Intent(Intent.ACTION_SEND)
                        .setType("text/plain")
                        .putExtra(Intent.EXTRA_TEXT, state.transcript)
                    context.startActivity(Intent.createChooser(send, null))
                },
            )
        }
    }

    if (showModels) ModelSheet(state, viewModel, onDismiss = { showModels = false })
    if (showSettings) SettingsSheet(state, viewModel, onDismiss = { showSettings = false })
}

/** 사용 중인 모델과 그 모델의 측정값. 누르면 모델 목록이 열린다. */
@Composable
private fun ModelCard(state: UiState, onOpenModels: () -> Unit) {
    Surface(
        onClick = onOpenModels,
        color = MaterialTheme.colorScheme.surfaceContainer,
        shape = RoundedCornerShape(16.dp),
        modifier = Modifier.fillMaxWidth(),
    ) {
        when (val engine = state.engine) {
            EngineUi.NoModel -> ModelCardMessage("받은 모델이 없습니다") { Text("모델 받기", color = MaterialTheme.colorScheme.primary) }
            is EngineUi.Loading -> ModelCardMessage("${engine.title} 여는 중") {
                CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
            }
            is EngineUi.Failed -> ModelCardMessage("모델을 열지 못했습니다: ${engine.message}", error = true) { Chevron() }
            is EngineUi.Ready -> Column(Modifier.padding(start = 16.dp, end = 8.dp, top = 12.dp, bottom = 12.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
                        Text(
                            engine.spec.name,
                            style = MaterialTheme.typography.titleMedium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f, fill = false),
                        )
                        Spacer(Modifier.width(8.dp))
                        Tag(engine.spec.quant)
                    }
                    Chevron()
                }
                Spacer(Modifier.height(10.dp))
                Row {
                    Metric("로드", seconds(engine.loadMs), Modifier.weight(1f))
                    Metric(
                        "평균 RTF",
                        if (state.totalAudioMs > 0) rtf(state.totalWallMs, state.totalAudioMs) else "측정 전",
                        Modifier.weight(1f),
                    )
                    Metric(
                        "메모리",
                        if (state.memoryBytes > 0) MainViewModel.formatBytes(state.memoryBytes) else "측정 전",
                        Modifier.weight(1f),
                    )
                }
            }
        }
    }
}

@Composable
private fun ModelCardMessage(text: String, error: Boolean = false, trailing: @Composable () -> Unit) {
    Row(
        Modifier.padding(start = 16.dp, end = 12.dp, top = 14.dp, bottom = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text,
            style = MaterialTheme.typography.bodyMedium,
            color = if (error) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
            modifier = Modifier.weight(1f),
        )
        Spacer(Modifier.width(12.dp))
        trailing()
    }
}

@Composable
private fun Chevron() {
    Icon(
        painterResource(R.drawable.ic_chevron_right),
        contentDescription = "모델 목록",
        tint = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

/** 이름표 위에 값을 두는 측정값 한 칸. */
@Composable
internal fun Metric(label: String, value: String, modifier: Modifier = Modifier) {
    Column(modifier) {
        Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(value, style = MaterialTheme.typography.bodyMedium, maxLines = 1)
    }
}

/** 양자화 수준이나 상태를 적는 작은 표지. */
@Composable
internal fun Tag(text: String, highlighted: Boolean = false) {
    val scheme = MaterialTheme.colorScheme
    Surface(
        color = if (highlighted) scheme.primaryContainer else scheme.surfaceContainerHighest,
        contentColor = if (highlighted) scheme.onPrimaryContainer else scheme.onSurfaceVariant,
        shape = RoundedCornerShape(6.dp),
    ) {
        Text(text, style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp))
    }
}

@Composable
private fun OptionsRow(state: UiState, viewModel: MainViewModel) {
    val settings = state.settings
    var languageMenu by remember { mutableStateOf(false) }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Box {
            AssistChip(
                onClick = { languageMenu = true },
                label = { Text(Languages.byCode(settings.language).label) },
            )
            DropdownMenu(expanded = languageMenu, onDismissRequest = { languageMenu = false }) {
                for (language in Languages.all) {
                    DropdownMenuItem(
                        text = { Text(language.label) },
                        onClick = {
                            languageMenu = false
                            viewModel.updateSettings { it.copy(language = language.code) }
                        },
                    )
                }
            }
        }
        // 전사 모드는 Cohere Transcribe 2에만 있다.
        if ((state.engine as? EngineUi.Ready)?.supportsStyle == true) {
            FilterChip(
                selected = settings.clean,
                onClick = { viewModel.updateSettings { it.copy(clean = true) } },
                label = { Text("clean") },
            )
            FilterChip(
                selected = !settings.clean,
                onClick = { viewModel.updateSettings { it.copy(clean = false) } },
                label = { Text("verbatim") },
            )
        }
    }
}

@Composable
private fun TranscriptCard(state: UiState, modifier: Modifier = Modifier) {
    val pendingColor = MaterialTheme.colorScheme.primary
    val text = remember(state.transcript, state.segments, pendingColor) {
        buildAnnotatedString {
            append(state.transcript)
            var empty = state.transcript.isEmpty()
            // 아직 확정되지 않은 구간의 중간 결과는 색을 달리해 본문 뒤에 붙인다.
            for (segment in state.segments) {
                if (!segment.pending || segment.text.isEmpty()) continue
                if (!empty) append(' ')
                withStyle(SpanStyle(color = pendingColor)) { append(segment.text) }
                empty = false
            }
        }
    }
    val scroll = rememberScrollState()
    LaunchedEffect(text.length) { scroll.animateScrollTo(scroll.maxValue) }

    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = RoundedCornerShape(16.dp),
        modifier = modifier.fillMaxWidth(),
    ) {
        SelectionContainer {
            Text(
                text,
                style = MaterialTheme.typography.bodyLarge,
                modifier = Modifier
                    .fillMaxSize()
                    .verticalScroll(scroll)
                    .padding(16.dp),
            )
        }
    }
}

@Composable
private fun SegmentList(state: UiState) {
    val segments = state.segments.asReversed()
    if (segments.isEmpty()) return
    LazyColumn(
        Modifier
            .fillMaxWidth()
            .heightIn(max = 96.dp),
    ) {
        items(segments, key = { it.id }) { segment -> SegmentRow(segment) }
    }
}

@Composable
private fun SegmentRow(segment: SegmentUi) {
    val status = when (segment.state) {
        SegmentState.LISTENING -> "말하는 중"
        SegmentState.QUEUED -> "음성 ${seconds(segment.audioMs)}, 전사 중"
        SegmentState.DONE, SegmentState.EMPTY ->
            "음성 ${seconds(segment.audioMs)}, 처리 ${seconds(segment.wallMs)}, RTF ${rtf(segment.wallMs, segment.audioMs)}"
        SegmentState.FAILED -> "실패"
    }
    val detail = when (segment.state) {
        SegmentState.EMPTY -> "(빈 결과)"
        SegmentState.FAILED -> segment.note ?: ""
        else -> segment.note ?: segment.text
    }
    Row(Modifier.padding(vertical = 2.dp)) {
        Text(
            "#${segment.id + 1}  $status",
            style = MaterialTheme.typography.labelMedium,
            color = if (segment.state == SegmentState.FAILED) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(Modifier.width(8.dp))
        Text(
            detail,
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.outline,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
    }
}

/** 입력 크기 표시와 조작 버튼. 입력 크기는 오디오 조각마다 바뀌므로 여기서만 구독한다. */
@Composable
private fun BottomPanel(
    state: UiState,
    viewModel: MainViewModel,
    onStartMic: () -> Boolean,
    onCopy: () -> Unit,
    onShare: () -> Unit,
) {
    val meter by viewModel.meter.collectAsStateWithLifecycle()
    var sampleMenu by remember { mutableStateOf(false) }

    Column(
        Modifier
            .fillMaxWidth()
            .padding(top = 8.dp, bottom = 12.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        InputMeter(state, meter)
        Spacer(Modifier.height(12.dp))
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceEvenly,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box {
                IconButton(onClick = { sampleMenu = true }, enabled = state.ready && !state.recording) {
                    Icon(painterResource(R.drawable.ic_play), contentDescription = "샘플 음성으로 시험")
                }
                DropdownMenu(expanded = sampleMenu, onDismissRequest = { sampleMenu = false }) {
                    for (sample in Samples.all) {
                        DropdownMenuItem(
                            text = { Text("샘플: ${sample.title}") },
                            onClick = {
                                sampleMenu = false
                                viewModel.updateSettings { it.copy(language = sample.language) }
                                viewModel.playSample(sample)
                            },
                        )
                    }
                }
            }
            IconButton(onClick = { viewModel.clear() }, enabled = state.transcript.isNotEmpty() || state.segments.isNotEmpty()) {
                Icon(painterResource(R.drawable.ic_delete), contentDescription = "지우기")
            }
            MicButton(
                recording = state.recording,
                enabled = state.ready,
                inSpeech = meter.inSpeech,
                onStart = onStartMic,
                onStop = viewModel::stop,
            )
            IconButton(onClick = onCopy, enabled = state.transcript.isNotEmpty()) {
                Icon(painterResource(R.drawable.ic_copy), contentDescription = "복사")
            }
            IconButton(onClick = onShare, enabled = state.transcript.isNotEmpty()) {
                Icon(painterResource(R.drawable.ic_share), contentDescription = "다른 앱으로 보내기")
            }
        }
    }
}

/** 듣는 동안 입력 크기를 수치와 막대로 보여 준다. */
@Composable
private fun InputMeter(state: UiState, meter: MeterUi) {
    val scheme = MaterialTheme.colorScheme
    Column(Modifier.fillMaxWidth()) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                when {
                    state.sampleTitle != null -> "샘플 재생 중"
                    state.recording && meter.inSpeech -> "음성 감지"
                    state.recording -> "듣는 중"
                    state.pendingFinals > 0 -> "전사 중 (${state.pendingFinals})"
                    else -> "대기"
                },
                style = MaterialTheme.typography.labelMedium,
                color = if (state.recording && meter.inSpeech) scheme.primary else scheme.onSurfaceVariant,
                maxLines = 1,
                modifier = Modifier.weight(1f),
            )
            if (state.recording) {
                Text(
                    buildString {
                        append(String.format(Locale.US, "입력 %.0f dB", meter.inputDb))
                        if (meter.gainDb >= 0.5f) append(String.format(Locale.US, ", 증폭 +%.0f dB", meter.gainDb))
                        append(String.format(Locale.US, ", 음성 확률 %.2f", meter.prob))
                    },
                    style = MaterialTheme.typography.labelMedium,
                    color = scheme.onSurfaceVariant,
                    maxLines = 1,
                )
            }
        }
        Spacer(Modifier.height(6.dp))
        LevelBars(
            meter = meter,
            speechColor = scheme.primary,
            idleColor = scheme.outline,
            trackColor = scheme.surfaceContainerHighest,
            modifier = Modifier
                .fillMaxWidth()
                .height(44.dp)
                .semantics { contentDescription = "입력 크기" },
        )
    }
}

/**
 * 최근 입력 크기를 시간 순서대로 그린 막대. 오른쪽 끝이 지금이다.
 * 막대 높이는 -70 dB에서 0, 0 dB에서 전체 높이이고, VAD가 음성으로 본 구간은 [speechColor]로 칠한다.
 */
@Composable
private fun LevelBars(meter: MeterUi, speechColor: Color, idleColor: Color, trackColor: Color, modifier: Modifier = Modifier) {
    Canvas(modifier) {
        val slots = MeterUi.HISTORY
        val pitch = size.width / slots
        val barWidth = pitch * 0.6f
        val minHeight = 2.dp.toPx()
        val center = size.height / 2
        val corner = CornerRadius(barWidth / 2)
        val offset = slots - meter.levels.size
        for (slot in 0 until slots) {
            val index = slot - offset
            val level = if (index >= 0) meter.levels[index] else 0f
            val height = maxOf(minHeight, level * size.height)
            val color = when {
                index < 0 -> trackColor
                meter.speech[index] -> speechColor
                else -> idleColor
            }
            drawRoundRect(
                color = color,
                topLeft = Offset(slot * pitch + (pitch - barWidth) / 2, center - height / 2),
                size = Size(barWidth, height),
                cornerRadius = corner,
            )
        }
    }
}

/**
 * 짧게 누르면 계속 듣기(다시 누르면 멈춤), 길게 누르면 누르는 동안만 듣기.
 */
@Composable
private fun MicButton(
    recording: Boolean,
    enabled: Boolean,
    inSpeech: Boolean,
    onStart: () -> Boolean,
    onStop: () -> Unit,
) {
    val currentRecording by rememberUpdatedState(recording)
    val currentEnabled by rememberUpdatedState(enabled)
    val currentOnStart by rememberUpdatedState(onStart)
    val currentOnStop by rememberUpdatedState(onStop)

    val scheme = MaterialTheme.colorScheme
    val container by animateColorAsState(
        when {
            !enabled -> scheme.surfaceVariant
            recording -> scheme.error
            else -> scheme.primary
        },
        label = "mic-container",
    )
    val ring by animateColorAsState(
        if (recording && inSpeech) scheme.error.copy(alpha = 0.35f) else scheme.surface.copy(alpha = 0f),
        label = "mic-ring",
    )
    val content = when {
        !enabled -> scheme.onSurfaceVariant
        recording -> scheme.onError
        else -> scheme.onPrimary
    }

    Box(
        Modifier
            .size(88.dp)
            .border(6.dp, ring, CircleShape)
            .padding(8.dp)
            .clip(CircleShape)
            .background(container)
            .semantics {
                role = Role.Button
                contentDescription = if (recording) "받아쓰기 멈춤" else "받아쓰기 시작"
                onClick {
                    if (currentRecording) currentOnStop() else currentOnStart()
                    true
                }
            }
            .pointerInput(Unit) {
                awaitEachGesture {
                    awaitFirstDown()
                    if (!currentEnabled) {
                        waitForUpOrCancellation()
                        return@awaitEachGesture
                    }
                    val wasRecording = currentRecording
                    val downAt = SystemClock.uptimeMillis()
                    val started = !wasRecording && currentOnStart()
                    val up = waitForUpOrCancellation()
                    val held = SystemClock.uptimeMillis() - downAt
                    when {
                        wasRecording -> if (up != null) currentOnStop()
                        started && (up == null || held >= HOLD_MS) -> currentOnStop()
                    }
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            painterResource(if (recording) R.drawable.ic_stop else R.drawable.ic_mic),
            contentDescription = null,
            tint = content,
            modifier = Modifier.size(34.dp),
        )
    }
}

internal fun seconds(ms: Long): String = String.format(Locale.US, "%.1f초", ms / 1000f)

internal fun rtf(wallMs: Long, audioMs: Long): String =
    if (audioMs > 0) String.format(Locale.US, "%.2f", wallMs.toFloat() / audioMs) else "0"
