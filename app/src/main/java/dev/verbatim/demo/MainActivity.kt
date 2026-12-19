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
     *     [--ez clean true] [--ez partials true] [--ez realtime true]
     * ```
     */
    private fun handleAutotest(intent: Intent) {
        val sample = intent.getStringExtra("autotest") ?: return
        val model = intent.getStringExtra("model")?.takeIf { ModelCatalog.byId(it) != null }
        val language = intent.getStringExtra("language")
        val threads = intent.getIntExtra("threads", 0)
        viewModel.runAutotest(sample, realtime = intent.getBooleanExtra("realtime", true)) { s ->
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
            )
        }
    }
}
