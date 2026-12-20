package dev.verbatim.demo.ui

import android.Manifest
import android.content.pm.PackageManager
import android.os.SystemClock
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.StartOffset
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.AssistChip
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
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
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.verbatim.demo.R
import dev.verbatim.demo.model.Languages
import dev.verbatim.demo.text.SpeakerRun
import dev.verbatim.demo.text.SpeakerRuns
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlinx.coroutines.launch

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
    val keepScreenOn = state.recording || state.pendingFinals > 0 || state.transferring || state.benchmarking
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
            MessageList(state.segments, Modifier.weight(1f))
            BottomPanel(state = state, viewModel = viewModel, onStartMic = ::startMic)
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
            is EngineUi.Loading -> ModelCardMessage(if (engine.checking) "${engine.title} GPU 검증 중" else "${engine.title} 여는 중") {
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
                        Spacer(Modifier.width(4.dp))
                        Tag(engine.backend, highlighted = engine.accelerated)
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

/** 구간 하나를 메시지 하나로 보여 주는 목록. 가장 새 메시지가 아래에 온다. */
@Composable
private fun MessageList(segments: List<SegmentUi>, modifier: Modifier = Modifier) {
    val listState = rememberLazyListState()
    val scope = rememberCoroutineScope()
    var expandedId by rememberSaveable { mutableStateOf<Int?>(null) }

    // 목록은 맨 앞 항목의 key를 기준으로 위치를 지키므로 새 메시지가 화면 밖에 붙는다.
    // 맨 아래를 보고 있었을 때만 새 메시지로 따라가고, 지난 메시지를 읽는 중이면 그대로 둔다.
    val newestId = segments.lastOrNull()?.id
    val followed = remember { object { var id: Int? = newestId } }
    SideEffect {
        if (followed.id != newestId) {
            followed.id = newestId
            if (listState.firstVisibleItemIndex == 0 && listState.firstVisibleItemScrollOffset == 0) {
                listState.requestScrollToItem(0)
            }
        }
    }

    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = RoundedCornerShape(16.dp),
        modifier = modifier.fillMaxWidth(),
    ) {
        LazyColumn(
            state = listState,
            reverseLayout = true,
            contentPadding = PaddingValues(12.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
            modifier = Modifier.fillMaxSize(),
        ) {
            itemsIndexed(segments.asReversed(), key = { _, segment -> segment.id }) { index, segment ->
                when (segment.state) {
                    SegmentState.EMPTY -> NoticeLine(
                        listOfNotNull(clock(segment.startedAt), "음성 ${seconds(segment.audioMs)}", "인식된 말 없음").joinToString(", "),
                    )
                    SegmentState.FAILED -> NoticeLine("전사 실패" + (segment.note?.let { ": $it" } ?: ""), error = true)
                    else -> MessageBubble(
                        segment = segment,
                        expanded = expandedId == segment.id,
                        onToggle = {
                            val expand = expandedId != segment.id
                            expandedId = if (expand) segment.id else null
                            // 펼친 메시지는 위쪽으로 길어지므로, 메시지의 아래 끝을 목록의 아래 끝에 맞춰 화면에 들어오게 한다.
                            if (expand) scope.launch { listState.animateScrollToItem(index) }
                        },
                    )
                }
            }
        }
    }
}

private val BubbleShape = RoundedCornerShape(topStart = 18.dp, topEnd = 18.dp, bottomStart = 18.dp, bottomEnd = 4.dp)

/** 전사 한 번의 결과. 단어 타임스탬프가 있으면 누를 때 단어별 시각을 펼치고, 화자를 구했으면 화자별로 글을 나눈다. */
@Composable
private fun MessageBubble(segment: SegmentUi, expanded: Boolean, onToggle: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val pending = segment.pending
    val hasWords = segment.words.isNotEmpty()
    val runs = remember(segment.text, segment.words, segment.turns) {
        SpeakerRuns.split(segment.text, segment.words.map { SpeakerRuns.Word(it.text, it.startMs, it.endMs) }, segment.turns)
    }
    Column(
        Modifier
            .fillMaxWidth()
            .padding(start = 40.dp),
        horizontalAlignment = Alignment.End,
    ) {
        Surface(
            // 확정되지 않은 중간 결과는 색을 달리한다.
            color = if (pending) scheme.surfaceContainerHighest else scheme.primaryContainer,
            contentColor = if (pending) scheme.onSurfaceVariant else scheme.onPrimaryContainer,
            shape = BubbleShape,
            modifier = Modifier
                .clip(BubbleShape)
                .clickable(enabled = hasWords, onClickLabel = "단어별 시각 보기", onClick = onToggle),
        ) {
            Column(Modifier.padding(horizontal = 14.dp, vertical = 10.dp)) {
                when {
                    segment.text.isEmpty() -> TypingDots()
                    pending -> Text(segment.text, style = MaterialTheme.typography.bodyLarge)
                    runs.isNotEmpty() -> SelectionContainer { SpeakerText(runs) }
                    else -> SelectionContainer { Text(segment.text, style = MaterialTheme.typography.bodyLarge) }
                }
                if (expanded && hasWords) WordTimes(segment.words)
            }
        }
        Spacer(Modifier.height(2.dp))
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (hasWords) {
                Row(
                    Modifier
                        .clip(RoundedCornerShape(6.dp))
                        .clickable(role = Role.Button, onClick = onToggle)
                        .padding(horizontal = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("단어 ${segment.words.size}개", style = MaterialTheme.typography.labelSmall, color = scheme.primary)
                    Icon(
                        painterResource(R.drawable.ic_expand_more),
                        contentDescription = if (expanded) "단어별 시각 접기" else "단어별 시각 펼치기",
                        tint = scheme.primary,
                        modifier = Modifier
                            .size(16.dp)
                            .rotate(if (expanded) 180f else 0f),
                    )
                }
                Spacer(Modifier.width(4.dp))
            }
            Text(
                messageMeta(segment),
                style = MaterialTheme.typography.labelSmall,
                color = scheme.onSurfaceVariant,
                maxLines = 1,
            )
        }
    }
}

private fun messageMeta(segment: SegmentUi): String = buildList {
    clock(segment.startedAt)?.let(::add)
    when (segment.state) {
        SegmentState.LISTENING -> add("말하는 중")
        SegmentState.QUEUED -> {
            add("음성 ${seconds(segment.audioMs)}")
            add("전사 중")
        }
        else -> {
            add("음성 ${seconds(segment.audioMs)}")
            add("RTF ${rtf(segment.wallMs, segment.audioMs)}")
            if (segment.aligning) add("단어 정렬 중")
            if (segment.labeling) add("화자 구분 중")
            if (segment.speakerUnknown) add("화자 미확인")
            segment.note?.let(::add)
        }
    }
}.joinToString(", ")

/** 화자 번호를 구별하는 색. 번호가 색의 수를 넘으면 처음 색부터 다시 쓴다. 색각 이상에서도 구별되는 Okabe-Ito 색이다. */
private val SpeakerColors = listOf(
    Color(0xFFE69F00), Color(0xFF56B4E9), Color(0xFF009E73), Color(0xFFF0E442),
    Color(0xFF0072B2), Color(0xFFD55E00), Color(0xFFCC79A7), Color(0xFF999999),
)

/** 화자가 바뀔 때마다 화자 번호를 붙여 나눈 글. */
@Composable
private fun SpeakerText(runs: List<SpeakerRun>) {
    val content = LocalContentColor.current
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for (run in runs) {
            Column {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Box(
                        Modifier
                            .size(8.dp)
                            .background(SpeakerColors[(run.speaker - 1).mod(SpeakerColors.size)], CircleShape)
                            // 배경과 밝기가 비슷한 색도 보이도록 테두리를 두른다.
                            .border(1.dp, content.copy(alpha = 0.35f), CircleShape),
                    )
                    Spacer(Modifier.width(6.dp))
                    Text("화자 ${run.speaker}", style = MaterialTheme.typography.labelMedium, color = content.copy(alpha = 0.75f))
                }
                Text(run.text, style = MaterialTheme.typography.bodyLarge)
            }
        }
    }
}

/** 단어마다 발화가 시작한 시각과 끝난 시각. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun WordTimes(words: List<WordUi>) {
    val scheme = MaterialTheme.colorScheme
    Column(Modifier.padding(top = 10.dp)) {
        Text(
            "단어가 발화된 시각 (구간의 시작부터 센 초)",
            style = MaterialTheme.typography.labelSmall,
            color = LocalContentColor.current.copy(alpha = 0.75f),
        )
        Spacer(Modifier.height(6.dp))
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            for (word in words) {
                Surface(color = scheme.surface, contentColor = scheme.onSurface, shape = RoundedCornerShape(8.dp)) {
                    Column(Modifier.padding(horizontal = 8.dp, vertical = 4.dp)) {
                        Text(word.text, style = MaterialTheme.typography.bodyMedium)
                        Text(
                            String.format(Locale.US, "%.2f~%.2f", word.startMs / 1000f, word.endMs / 1000f),
                            style = MaterialTheme.typography.labelSmall,
                            color = scheme.onSurfaceVariant,
                        )
                    }
                }
            }
        }
    }
}

/** 아직 글자가 없는 메시지 자리에 두는 점 세 개. */
@Composable
private fun TypingDots() {
    val transition = rememberInfiniteTransition(label = "typing")
    val color = LocalContentColor.current
    Row(
        Modifier.height(24.dp),
        horizontalArrangement = Arrangement.spacedBy(4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        for (i in 0 until 3) {
            val alpha by transition.animateFloat(
                initialValue = 0.25f,
                targetValue = 1f,
                animationSpec = infiniteRepeatable(tween(600), RepeatMode.Reverse, StartOffset(i * 200)),
                label = "dot$i",
            )
            Box(
                Modifier
                    .size(6.dp)
                    .graphicsLayer { this.alpha = alpha }
                    .background(color, CircleShape),
            )
        }
    }
}

/** 글자가 없는 결과나 실패를 알리는 가운데 정렬 줄. */
@Composable
private fun NoticeLine(text: String, error: Boolean = false) {
    Text(
        text,
        style = MaterialTheme.typography.labelMedium,
        color = if (error) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.outline,
        textAlign = TextAlign.Center,
        modifier = Modifier.fillMaxWidth(),
    )
}

/** 입력 크기 표시와 조작 버튼. 입력 크기는 오디오 조각마다 바뀌므로 여기서만 구독한다. */
@Composable
private fun BottomPanel(
    state: UiState,
    viewModel: MainViewModel,
    onStartMic: () -> Boolean,
) {
    val meter by viewModel.meter.collectAsStateWithLifecycle()

    Column(
        Modifier
            .fillMaxWidth()
            .padding(top = 8.dp, bottom = 12.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        InputMeter(state, meter)
        Spacer(Modifier.height(12.dp))
        // 마이크 버튼은 가운데에, 지우기 버튼은 그 왼쪽 칸의 가운데에 둔다.
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
                IconButton(onClick = { viewModel.clear() }, enabled = state.segments.isNotEmpty()) {
                    Icon(painterResource(R.drawable.ic_delete), contentDescription = "지우기")
                }
            }
            MicButton(
                recording = state.recording,
                enabled = state.ready,
                inSpeech = meter.inSpeech,
                onStart = onStartMic,
                onStop = viewModel::stop,
            )
            Spacer(Modifier.weight(1f))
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
            )
            if (state.recording) {
                Text(
                    buildString {
                        val channels = meter.channelDb
                        if (channels != null && channels.size >= 2) {
                            append(String.format(Locale.US, "L %.0f, R %.0f dB", channels[0], channels[1]))
                        } else {
                            append(String.format(Locale.US, "입력 %.0f dB", meter.inputDb))
                        }
                        if (meter.gainDb >= 0.5f) append(String.format(Locale.US, ", 증폭 +%.0f dB", meter.gainDb))
                        append(String.format(Locale.US, ", 음성 확률 %.2f", meter.prob))
                    },
                    style = MaterialTheme.typography.labelMedium,
                    color = scheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    textAlign = TextAlign.End,
                    modifier = Modifier
                        .weight(1f)
                        .padding(start = 8.dp),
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

private val ClockFormat: DateTimeFormatter = DateTimeFormatter.ofPattern("HH:mm:ss").withZone(ZoneId.systemDefault())

/** epoch ms를 시:분:초로 적는다. 시각을 모르면(0 이하) null. */
private fun clock(epochMs: Long): String? = if (epochMs > 0) ClockFormat.format(Instant.ofEpochMilli(epochMs)) else null

internal fun seconds(ms: Long): String = String.format(Locale.US, "%.1f초", ms / 1000f)

internal fun rtf(wallMs: Long, audioMs: Long): String =
    if (audioMs > 0) String.format(Locale.US, "%.2f", wallMs.toFloat() / audioMs) else "0"
