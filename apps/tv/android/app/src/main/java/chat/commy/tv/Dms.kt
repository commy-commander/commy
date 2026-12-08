package chat.commy.tv

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

@Composable
fun DmScreen(thread: DmThread, onBack: () -> Unit) {
    val model = LocalModel.current
    val scope = rememberCoroutineScope()
    var draft by remember(thread.user) { mutableStateOf("") }
    var problem by remember(thread.user) { mutableStateOf<String?>(null) }
    val target = ReportTarget(thread.user, thread.name, ReportTarget.Place.Dm)
    val list = rememberLazyListState()
    val messages = model.dmMessages
    LaunchedEffect(thread.user) { model.openDm(thread) }
    DisposableEffect(thread.user) { onDispose { model.closeDm(thread) } }
    LaunchedEffect(messages.lastOrNull()?.id) {
        if (messages.isNotEmpty()) {
            list.scrollToItem(messages.size - 1)
            delay(400)
            list.scrollToItem(messages.size - 1)
        }
    }
    BackHandler { onBack() }
    Box(Modifier.fillMaxSize()) {
        HomeSky()
        Column(
            Modifier
                .fillMaxSize()
                .padding(horizontal = 200.dp, vertical = 60.dp)
                .background(Tone.pane, RoundedCornerShape(28.dp))
                .padding(horizontal = 48.dp, vertical = 40.dp),
            verticalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(22.dp)) {
                Face(thread.user, thread.name, 72)
                Words(thread.name, 38, weight = FontWeight.Bold, color = Tone.header, lines = 1, modifier = Modifier.weight(1f))
                Key("Report or block", "hand") { model.askAbout(target) }
            }
            Box(Modifier.weight(1f).fillMaxWidth()) {
                LazyColumn(state = list, verticalArrangement = Arrangement.spacedBy(12.dp), contentPadding = PaddingValues(top = 12.dp, bottom = 36.dp)) {
                    items(messages, key = { it.id }) { message -> MessageRow(message, model.me, target) }
                }
                if (messages.isEmpty()) Words("No messages yet", 30, color = Tone.muted, modifier = Modifier.align(Alignment.Center))
            }
            problem?.let { Words(it, 26, color = Tone.muted) }
            WordsField("Message ${thread.name}", draft, { draft = it }) {
                val words = draft
                draft = ""
                scope.launch { problem = model.say(words, thread) }
            }
        }
        SafetyFlow(ReportTarget.Place.Dm)
    }
}
