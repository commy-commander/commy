package chat.commy.tv

import android.Manifest
import android.content.pm.PackageManager
import android.os.Bundle
import android.view.KeyEvent
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CompletableDeferred

class MainActivity : ComponentActivity() {
    private lateinit var model: TvModel
    private var micAnswer: CompletableDeferred<Boolean>? = null
    private val micAsk = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        micAnswer?.complete(granted)
        micAnswer = null
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        model = shared ?: TvModel(applicationContext).also { shared = it }
        model.askMicPermission = ::askMic
        setContent {
            CompositionLocalProvider(LocalModel provides model) {
                TvScale {
                    LaunchedEffect(Unit) { model.start() }
                    RootView()
                }
            }
        }
    }

    private suspend fun askMic(): Boolean {
        if (ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) return true
        val answer = CompletableDeferred<Boolean>()
        micAnswer?.complete(false)
        micAnswer = answer
        micAsk.launch(Manifest.permission.RECORD_AUDIO)
        return answer.await()
    }

    override fun onStart() {
        super.onStart()
        model.sounds.shown(true)
    }

    override fun onStop() {
        model.sounds.shown(false)
        super.onStop()
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        model.sounds.key(event)
        if (event.action == KeyEvent.ACTION_DOWN) model.noteActivity()
        return super.dispatchKeyEvent(event)
    }

    override fun onDestroy() {
        if (isFinishing) {
            model.shutDown()
            shared = null
        }
        super.onDestroy()
    }

    companion object {
        private var shared: TvModel? = null
    }
}
