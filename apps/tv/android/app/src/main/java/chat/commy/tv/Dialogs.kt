package chat.commy.tv

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

data class Choice(val label: String, val danger: Boolean = false, val act: () -> Unit)

@Composable
fun Sheet(
    title: String,
    onClose: () -> Unit,
    choices: List<Choice>,
    message: String? = null,
    cancel: String? = "Cancel",
) {
    val sounds = LocalModel.current.sounds
    DisposableEffect(Unit) {
        sounds.panel(true)
        onDispose { sounds.panel(false) }
    }
    BackHandler { onClose() }
    val first = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.62f)), contentAlignment = Alignment.Center) {
        Column(
            Modifier
                .width(820.dp)
                .background(Tone.pane, RoundedCornerShape(40.dp))
                .padding(horizontal = 56.dp, vertical = 52.dp)
                .focusProperties { onExit = { cancelFocusChange() } }
                .focusGroup(),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(18.dp),
        ) {
            if (title.isNotEmpty()) Words(title, 38, weight = FontWeight.Bold, color = Tone.header, align = TextAlign.Center)
            if (message != null) Words(message, 27, color = Tone.muted, align = TextAlign.Center)
            Box(Modifier.height(12.dp))
            choices.forEachIndexed { at, choice ->
                SheetButton(choice.label, choice.danger, if (at == 0) Modifier.focusRequester(first) else Modifier) {
                    onClose()
                    choice.act()
                }
            }
            if (cancel != null) {
                SheetButton(cancel, false, if (choices.isEmpty()) Modifier.focusRequester(first) else Modifier) { onClose() }
            }
        }
    }
}

@Composable
private fun SheetButton(label: String, danger: Boolean, modifier: Modifier, onClick: () -> Unit) {
    Pressable(
        onClick = onClick,
        modifier = modifier.fillMaxWidth().height(84.dp),
        shape = RoundedCornerShape(24.dp),
        still = Tone.raised,
        gradient = !danger,
        lit = Color(0xFF8A3A4A),
        scale = 1.03f,
    ) { focused ->
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            val ink = when {
                focused -> Color.White
                danger -> Tone.danger
                else -> Tone.header
            }
            Words(label, 30, weight = FontWeight.SemiBold, color = ink, lines = 1)
        }
    }
}

@Composable
fun SafetyFlow(place: ReportTarget.Place) {
    val model = LocalModel.current
    val step = model.safety ?: return
    if (step.target.place != place) return
    val target = step.target
    val blocked = model.blocked.contains(target.user)
    when (step) {
        is SafetyStep.Menu -> Sheet(
            title = target.name,
            message = if (blocked) "You blocked ${target.name}." else null,
            onClose = { model.dropSafety() },
            choices = SafetyChoices.menu(target, blocked).map { pick ->
                Choice(pick.label, pick.danger) {
                    when (pick) {
                        is SafetyChoices.Pick.Message -> model.scope.launch { model.message(target.user) }
                        is SafetyChoices.Pick.Report -> model.step(SafetyStep.Reasons(target))
                        is SafetyChoices.Pick.Block -> if (pick.on) model.step(SafetyStep.ConfirmBlock(target)) else model.scope.launch { model.setBlocked(target, false) }
                    }
                }
            },
        )
        is SafetyStep.Reasons -> Sheet(
            title = "Why are you reporting this?",
            message = "Reports go privately to the server's owner and moderators and to the people who run its sync server.",
            onClose = { model.dropSafety() },
            choices = ReportReason.entries.map { reason ->
                Choice(reason.words) { model.scope.launch { model.report(target, reason) } }
            },
        )
        is SafetyStep.ConfirmBlock -> Sheet(
            title = BlockWords.title(target.name),
            message = BlockWords.BODY,
            onClose = { model.dropSafety() },
            choices = listOf(Choice("Block", danger = true) { model.scope.launch { model.setBlocked(target, true) } }),
        )
        is SafetyStep.Done -> Sheet(
            title = step.words,
            onClose = { model.dropSafety() },
            choices = if (step.offerBlock && !blocked) {
                listOf(Choice("Also block ${target.name}", danger = true) { model.step(SafetyStep.ConfirmBlock(target)) })
            } else {
                emptyList()
            },
            cancel = "Done",
        )
    }
}

object SafetyChoices {
    sealed class Pick(val label: String, val danger: Boolean) {
        class Message(name: String) : Pick("Message $name", false)
        class Report(label: String) : Pick(label, true)
        class Block(name: String, val on: Boolean) : Pick(if (on) "Block $name" else "Unblock $name", on)
    }

    fun menu(target: ReportTarget, blocked: Boolean): List<Pick> = buildList {
        if (target.canMessage && !blocked) add(Pick.Message(target.name))
        add(Pick.Report(if (target.messageId == null) "Report ${target.name}" else "Report message"))
        add(Pick.Block(target.name, !blocked))
    }
}
