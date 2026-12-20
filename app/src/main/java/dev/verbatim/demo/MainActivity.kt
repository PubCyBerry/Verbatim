package dev.verbatim.demo

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import dev.verbatim.demo.model.ModelCatalog
import dev.verbatim.demo.ui.MainScreen
import dev.verbatim.demo.ui.MainViewModel
import dev.verbatim.demo.ui.Settings
import dev.verbatim.demo.ui.VerbatimTheme

class MainActivity : ComponentActivity() {

    private val viewModel: MainViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            VerbatimTheme { MainScreen(viewModel) }
        }
        if (savedInstanceState == null) handleAutotest(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handleAutotest(intent)
    }

    override fun onStop() {
        super.onStop()
        if (!isChangingConfigurations) viewModel.onBackground()
    }

    /**
     * adb로 넘긴 extra를 읽어 샘플 음성 시험을 실행한다. 결과는 logcat의 Verbatim 태그에 남는다.
     *
     * ```
     * adb shell am start -n dev.verbatim.demo/.MainActivity --es autotest ko-26s \
     *     [--es model 2b-q8_0] [--es language ko|auto] [--ei threads 6] \
     *     [--ez clean true] [--ez partials true] [--ez realtime true] \
     *     [--ef gainDb -30] [--ef noiseDb -75] [--ez autoGain true] [--ef vadThreshold 0.4] \
     *     [--ei stereoDelay 5] [--es device cpu|vulkan|opencl|npu] [--ez words true] [--ez keep true]
     * ```
     *
     * gainDb는 샘플의 크기를 바꾸고 noiseDb는 그 크기의 백색 잡음을 더한다. 작게 말한 상황을 시험할 때 쓴다.
     * stereoDelay는 한 채널이 그 샘플 수만큼 늦은 스테레오 입력을 흉내 낸다. device는 모델을 올릴 장치를 고른다.
     * keep을 주면 화면에 있던 메시지 뒤에 이어 붙인다. recheck를 주면 저장해 둔 장치 확인 결과를 지우고 다시 확인한다.
     *
     * autotest 대신 `--ei bench 60 [--ei benchIdle 15]`를 주면 성능 측정을 실행한다. 내장 음성을 60초 이상 쉬지 않고
     * 전사하면서 걸린 시간과 배터리 전력을 잰다. model, device, threads, language, clean, recheck를 함께 줄 수 있다.
     */
    private fun handleAutotest(intent: Intent) {
        val benchSec = intent.getIntExtra("bench", 0)
        val sample = intent.getStringExtra("autotest")
        if (benchSec <= 0 && sample == null) return
        val model = intent.getStringExtra("model")?.takeIf { ModelCatalog.byId(it) != null }
        val language = intent.getStringExtra("language")
        val threads = intent.getIntExtra("threads", 0)
        val vadThreshold = intent.getFloatExtra("vadThreshold", Float.NaN)
        val device = intent.getStringExtra("device")
        val recheck = intent.getBooleanExtra("recheck", false)
        val overrides: (Settings) -> Settings = { s ->
            s.copy(
                modelId = model ?: s.modelId,
                language = when (language) {
                    null -> s.language
                    "auto" -> null
                    else -> language
                },
                threads = if (threads > 0) threads.coerceIn(1, Settings.maxThreads) else s.threads,
                clean = intent.getBooleanExtra("clean", s.clean),
                partials = intent.getBooleanExtra("partials", s.partials),
                autoGain = intent.getBooleanExtra("autoGain", s.autoGain),
                wordTimestamps = intent.getBooleanExtra("words", s.wordTimestamps),
                diarize = intent.getBooleanExtra("diarize", s.diarize),
                vadThreshold = if (vadThreshold.isNaN()) s.vadThreshold else vadThreshold.coerceIn(0.05f, 0.95f),
            )
        }
        if (sample == null) {
            viewModel.runBench(benchSec, intent.getIntExtra("benchIdle", 15).coerceAtLeast(0), device, recheck, overrides)
            return
        }
        viewModel.runAutotest(
            sampleKey = sample,
            realtime = intent.getBooleanExtra("realtime", true),
            gainDb = intent.getFloatExtra("gainDb", 0f),
            noiseDb = intent.getFloatExtra("noiseDb", Float.NaN).takeUnless { it.isNaN() },
            stereoDelay = intent.getIntExtra("stereoDelay", Int.MIN_VALUE).takeUnless { it == Int.MIN_VALUE },
            device = device,
            keep = intent.getBooleanExtra("keep", false),
            partialBudget = intent.getBooleanExtra("partialBudget", true),
            recheck = recheck,
            overrides = overrides,
        )
    }
}
