package chat.commy.tv

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

object StreamWords {
    fun waiting(watch: Watch, waitedLong: Boolean): String {
        val what = if (watch.feed == Feed.Screen) "screen" else "camera"
        return if (waitedLong) "${watch.name}'s $what isn't sending a picture yet." else "Waiting for ${watch.name}'s $what"
    }
}

@Composable
fun StreamScreen(watch: Watch) {
    val model = LocalModel.current
    val scope = rememberCoroutineScope()
    var waitedLong by remember(watch) { mutableStateOf(false) }
    val catcher = remember { FocusRequester() }
    LaunchedEffect(watch) {
        runCatching { catcher.requestFocus() }
        delay(10_000)
        waitedLong = true
    }
    DisposableEffect(watch) {
        model.sounds.overVideo(true)
        onDispose { model.sounds.overVideo(false) }
    }
    BackHandler { scope.launch { model.stopWatching(watch) } }
    Box(
        Modifier.fillMaxSize().background(Color.Black).focusProperties { onExit = { cancelFocusChange() } }.focusGroup(),
        contentAlignment = Alignment.Center,
    ) {
        Box(Modifier.fillMaxSize().focusRequester(catcher).focusable())
        val frame = model.frame
        val problem = model.watchProblem
        when {
            frame != null -> Image(frame, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
            problem != null -> Words(problem, 32, color = Tone.muted)
            else -> Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(24.dp)) {
                Spinner()
                Words(StreamWords.waiting(watch, waitedLong), 32, color = Tone.muted)
            }
        }
        Row(
            Modifier.align(Alignment.TopStart).padding(48.dp).height(64.dp).background(Tone.night.copy(alpha = 0.7f), CircleShape).padding(horizontal = 24.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            Glyph(if (watch.feed == Feed.Screen) "screen" else "video", 28, Tone.header)
            Words(watch.name, 28, weight = FontWeight.SemiBold, color = Tone.header)
        }
    }
}
